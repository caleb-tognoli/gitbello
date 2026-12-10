//! `write-race --work <empty dir>`: how often another program's file writes
//! fail while git reads the same files, as a tool that regenerates many
//! tracked files one after another sees it. On Windows a file that git has
//! memory-mapped (to hash it for `git status`, or for a working-tree diff)
//! cannot be truncated or resized: the write fails with error 1224
//! (`ERROR_USER_MAPPED_FILE`). It builds a throwaway repository in `<work>`,
//! commits `--files` files of `--size` KiB, then rewrites each of them in
//! turn (same size, new content, so status has to hash them) while
//! `--reader` runs:
//!
//! - `none`: nothing (antivirus and the search indexer map files too);
//! - `status`: plain `git status` in a loop;
//! - `runtime`: the app's runtime with its watcher, a file selected.
//!
//! Each write is done in both styles tools use, alternating: truncate on
//! open (`File::create`), and open, write, then set the length (as .NET's
//! `FileStream` and many build tools do).

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::jobs::RefreshKind;
use gitbello_core::runtime::{Runtime, RuntimeEvent};

use crate::fixture::Git;

/// `ERROR_USER_MAPPED_FILE`.
const USER_MAPPED: i32 = 1224;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reader {
    None,
    Status,
    Runtime,
}

#[derive(Default)]
struct Tally {
    writes: usize,
    mapped_open: usize,
    mapped_set_len: usize,
    other: usize,
}

fn content(size: usize, round: usize, file: usize) -> Vec<u8> {
    let line = format!("round {round} file {file} ");
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
    out.truncate(size);
    out
}

fn is_mapped(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(USER_MAPPED)
}

/// Rewrites `path` with `data`, truncating on open.
fn write_truncating(path: &Path, data: &[u8], tally: &mut Tally) {
    match File::create(path).and_then(|mut f| f.write_all(data)) {
        Ok(()) => {}
        Err(err) if is_mapped(&err) => tally.mapped_open += 1,
        Err(_) => tally.other += 1,
    }
}

/// Rewrites `path` with `data` in place, then sets its length.
fn write_set_len(path: &Path, data: &[u8], tally: &mut Tally) {
    let mut file = match OpenOptions::new().write(true).open(path) {
        Ok(file) => file,
        Err(err) if is_mapped(&err) => return tally.mapped_open += 1,
        Err(_) => return tally.other += 1,
    };
    if let Err(err) = file.write_all(data).and_then(|()| file.flush()) {
        if is_mapped(&err) {
            tally.mapped_open += 1;
        } else {
            tally.other += 1;
        }
        return;
    }
    match file.set_len(data.len() as u64) {
        Ok(()) => {}
        Err(err) if is_mapped(&err) => tally.mapped_set_len += 1,
        Err(_) => tally.other += 1,
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let mut work: Option<PathBuf> = None;
    let mut files = 300usize;
    let mut size_kib = 128usize;
    let mut rounds = 3usize;
    let mut pause_ms = 0u64;
    let mut reader = Reader::Runtime;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || iter.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--work" => work = Some(PathBuf::from(value()?)),
            "--files" => files = value()?.parse()?,
            "--size" => size_kib = value()?.parse()?,
            "--rounds" => rounds = value()?.parse()?,
            "--pause" => pause_ms = value()?.parse()?,
            "--reader" => {
                reader = match value()?.as_str() {
                    "none" => Reader::None,
                    "status" => Reader::Status,
                    "runtime" => Reader::Runtime,
                    other => bail!("unknown reader `{other}` (none, status or runtime)"),
                }
            }
            other => bail!("unexpected argument `{other}`"),
        }
    }
    let work = work.context("write-race needs --work <empty folder>")?;
    fs::create_dir_all(&work)?;
    if fs::read_dir(&work)?.next().is_some() {
        bail!("{} is not empty", work.display());
    }
    let size = size_kib * 1024;

    let runner = crate::repo_cmds::runner()?;
    let global_config = work.join("gitconfig");
    fs::write(&global_config, "")?;
    let git = Git::new(&runner, &global_config);
    let repo = work.join("repo");
    fs::create_dir_all(repo.join("gen"))?;
    git.run(&repo, &["init", "--quiet", "-b", "main"], None)?;
    let names: Vec<PathBuf> = (0..files)
        .map(|n| PathBuf::from(format!("gen/file-{n:04}.txt")))
        .collect();
    for (n, name) in names.iter().enumerate() {
        fs::write(repo.join(name), content(size, 0, n))?;
    }
    git.run(&repo, &["add", "-A"], None)?;
    git.run(&repo, &["commit", "--quiet", "-m", "generated"], None)?;

    let stop = Arc::new(AtomicBool::new(false));
    let reads = Arc::new(AtomicUsize::new(0));
    let mut runtime = None;
    let reader_thread = match reader {
        Reader::None => None,
        Reader::Status => {
            let (stop, reads, runner, repo) =
                (stop.clone(), reads.clone(), runner.clone(), repo.clone());
            Some(thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = runner
                        .read(&repo)
                        .args(["status", "--porcelain=v2", "-z"])
                        .run();
                    reads.fetch_add(1, Ordering::Relaxed);
                }
            }))
        }
        Reader::Runtime => {
            let mut config = Config::default();
            config.auto_fetch_minutes = 0;
            let mut rt = Runtime::with_runner(config, None, runner.clone());
            let key = rt.open(&repo);
            let started = Instant::now();
            while rt.repo(&key).and_then(|s| s.status()).is_none() {
                rt.poll();
                if started.elapsed() > Duration::from_secs(60) {
                    bail!("timed out waiting for the first status");
                }
                thread::sleep(Duration::from_millis(5));
            }
            if let Some(err) = rt.watch_error() {
                bail!("the watcher failed: {err}");
            }
            rt.select_change(&key, &names[files / 2], false);
            runtime = Some((rt, key));
            None
        }
    };

    let writer = {
        let (repo, names, stop) = (repo.clone(), names.clone(), stop.clone());
        thread::spawn(move || {
            let mut tally = Tally::default();
            let started = Instant::now();
            for round in 1..=rounds {
                for (n, name) in names.iter().enumerate() {
                    let data = content(size, round, n);
                    let path = repo.join(name);
                    if n % 2 == 0 {
                        write_truncating(&path, &data, &mut tally);
                    } else {
                        write_set_len(&path, &data, &mut tally);
                    }
                    tally.writes += 1;
                    if pause_ms > 0 {
                        thread::sleep(Duration::from_millis(pause_ms));
                    }
                }
            }
            stop.store(true, Ordering::Relaxed);
            (tally, started.elapsed())
        })
    };

    let mut statuses = 0usize;
    if let Some((rt, _)) = runtime.as_mut() {
        while !stop.load(Ordering::Relaxed) {
            statuses += rt
                .poll()
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        RuntimeEvent::Updated {
                            kind: RefreshKind::Status,
                            ..
                        }
                    )
                })
                .count();
            thread::sleep(Duration::from_millis(5));
        }
    }
    let (tally, elapsed) = writer
        .join()
        .map_err(|_| anyhow::anyhow!("writer panicked"))?;
    if let Some(thread) = reader_thread {
        thread
            .join()
            .map_err(|_| anyhow::anyhow!("reader panicked"))?;
        statuses = reads.load(Ordering::Relaxed);
    }
    drop(runtime);
    if std::env::var_os("GITBELLO_LOG").is_some() {
        for record in runner.log().records_since(0) {
            eprintln!(
                "git {}  ({:.1} ms)",
                record.command,
                record.duration.as_secs_f64() * 1e3
            );
        }
    }

    let reader_name = match reader {
        Reader::None => "none",
        Reader::Status => "git status loop",
        Reader::Runtime => "runtime + watcher",
    };
    println!(
        "reader {reader_name}: {} writes of {size_kib} KiB over {} files in {:.1} s, {statuses} status reads",
        tally.writes,
        files,
        elapsed.as_secs_f64()
    );
    println!(
        "failed with 1224: {} on open/write, {} on set length; other failures: {}",
        tally.mapped_open, tally.mapped_set_len, tally.other
    );
    Ok(())
}
