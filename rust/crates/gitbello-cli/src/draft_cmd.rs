//! `gitbello-cli draft-bench --work <empty dir> [--files N] [--size KiB]`:
//! times typing in working-copy files through the runtime on a repository it
//! builds in `<work>`: a keystroke in a ~4 MB file shown in Changes alone,
//! then in Changes and in Search's preview at once, with commit groups too,
//! then in the Files view alone and beside Changes; then N other files
//! (default 20, 1 MiB each) with unsaved edits, the process's memory before,
//! after and with a tab in Files for each, and Save all with its undo.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::commit_groups::MoveTarget;
use gitbello_core::config::Config;
use gitbello_core::draft::EditKind;
use gitbello_core::runtime::{DiffSlot, DraftOp, Runtime};
use gitbello_core::search::{PathFilter, PreviewLoad, SearchQuery};

use crate::fixture::Git;

const TIMEOUT: Duration = Duration::from_secs(120);
const BIG: &str = "big.txt";
/// Lines of the big file (~3.9 MB, under the draft's 4 MiB).
const LINES: usize = 70_000;
/// A changed line every this many.
const EVERY: usize = 500;
const KEYS: usize = 15;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn until(rt: &mut Runtime, what: &str, mut done: impl FnMut(&Runtime) -> bool) -> Result<Duration> {
    let started = Instant::now();
    loop {
        rt.poll();
        if done(rt) {
            return Ok(started.elapsed());
        }
        if started.elapsed() > TIMEOUT {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn idle(rt: &mut Runtime) -> Result<Duration> {
    until(rt, "idle", |rt| rt.pending_jobs() == 0)
}

fn text(lines: usize, changed: bool) -> String {
    (0..lines)
        .map(|i| {
            let mark = if changed && i % EVERY == EVERY / 2 {
                "CHANGED"
            } else {
                "the quick brown fox"
            };
            format!("{i:06} {mark} jumps over the lazy dog {}\n", i % 97)
        })
        .collect()
}

/// This process's memory in MB, as the system says.
fn memory() -> Option<f64> {
    let pid = std::process::id().to_string();
    if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        let out = Command::new("tasklist")
            .args(["/FI", &filter, "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        let line = String::from_utf8_lossy(&out.stdout).into_owned();
        let digits: String = line
            .rsplit("\",\"")
            .next()?
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        return Some(digits.parse::<f64>().ok()? / 1024.0);
    }
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    let kib: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(kib / 1024.0)
}

fn show(rt: &mut Runtime, key: &Path, path: &str) -> Result<()> {
    rt.select_change(key, Path::new(path), false);
    until(rt, path, |rt| {
        rt.repo(key).is_some_and(|s| {
            let status = s.draft_status_in(DiffSlot::Changes);
            status.ready && status.path == Path::new(path)
        })
    })?;
    idle(rt)?;
    Ok(())
}

/// Opens `path` in the Files view, in a tab of its own.
fn open_in_files(rt: &mut Runtime, key: &Path, path: &str) -> Result<()> {
    rt.open_in_files(key, path, true);
    until(rt, path, |rt| {
        rt.repo(key)
            .and_then(|s| s.files_view())
            .is_some_and(|f| f.is_settled() && f.file().is_some())
    })?;
    idle(rt)?;
    Ok(())
}

/// Types in `slot`: the median and the longest key.
fn keystrokes(rt: &mut Runtime, key: &Path, slot: DiffSlot) -> Result<(Duration, Duration)> {
    let mut keys = Vec::new();
    for n in 0..KEYS {
        let at = (LINES / 2 + n * 7, 3);
        let started = Instant::now();
        rt.edit_draft_in(key, slot, typed(at)).context("typed")?;
        keys.push(started.elapsed());
        idle(rt)?;
    }
    keys.sort();
    Ok((keys[KEYS / 2], keys[KEYS - 1]))
}

fn typed(at: (usize, usize)) -> DraftOp {
    DraftOp::Replace {
        from: at,
        to: at,
        text: "x".to_owned(),
        kind: EditKind::Type,
    }
}

fn report(what: &str, (median, longest): (Duration, Duration)) {
    println!(
        "keystroke, {what:<34} {:>7.2} ms median {:>7.2} ms longest",
        ms(median),
        ms(longest)
    );
}

pub fn run(args: &[String]) -> Result<()> {
    let mut work: Option<PathBuf> = None;
    let (mut files, mut size) = (20usize, 1024usize);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || iter.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--work" => work = Some(PathBuf::from(value()?)),
            "--files" => files = value()?.parse()?,
            "--size" => size = value()?.parse()?,
            other => bail!("unexpected argument `{other}`"),
        }
    }
    let work = work.context("draft-bench needs --work <empty folder>")?;
    fs::create_dir_all(&work)?;
    if fs::read_dir(&work)?.next().is_some() {
        bail!("{} is not empty", work.display());
    }
    let runner = crate::repo_cmds::runner()?;
    let global_config = work.join("gitconfig");
    fs::write(&global_config, "")?;
    let git = Git::new(&runner, &global_config);
    let repo = work.join("repo");
    fs::create_dir_all(&repo)?;
    git.run(&repo, &["init", "--quiet", "-b", "main"], None)?;
    let names: Vec<String> = (0..files).map(|n| format!("f{n:02}.txt")).collect();
    let lines = size * 1024 * LINES / text(LINES, false).len();
    for changed in [false, true] {
        fs::write(repo.join(BIG), text(LINES, changed))?;
        for name in &names {
            fs::write(repo.join(name), text(lines, changed))?;
        }
        if !changed {
            git.run(&repo, &["add", "."], None)?;
            git.run(&repo, &["commit", "--quiet", "-m", "base"], None)?;
        }
    }
    println!(
        "{BIG}: {:.1} MB, {} lines changed one by one; {files} files of {size} KiB",
        fs::metadata(repo.join(BIG))?.len() as f64 / 1e6,
        LINES / EVERY
    );

    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, runner.clone());
    let key = rt.open(&repo);
    until(&mut rt, "the status", |rt| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    })?;
    idle(&mut rt)?;

    show(&mut rt, &key, BIG)?;
    report(
        "Changes alone",
        keystrokes(&mut rt, &key, DiffSlot::Changes)?,
    );
    let query = SearchQuery {
        text: "CHANGED".to_owned(),
        paths: vec![PathFilter {
            path: BIG.to_owned(),
            exclude: false,
        }],
        ..SearchQuery::default()
    };
    rt.search_repo(&key, query);
    until(&mut rt, "Search's preview", |rt| {
        rt.repo(&key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| p.load() == PreviewLoad::Text)
    })?;
    if !rt.begin_draft(&key, DiffSlot::Search) {
        bail!("Search's preview takes no typing");
    }
    until(&mut rt, "Search's draft", |rt| {
        rt.repo(&key)
            .is_some_and(|s| s.draft_status_in(DiffSlot::Search).ready)
    })?;
    idle(&mut rt)?;
    for (what, slot) in [
        ("Changes, with Search's preview", DiffSlot::Changes),
        ("Search's preview, with Changes", DiffSlot::Search),
    ] {
        report(what, keystrokes(&mut rt, &key, slot)?);
    }
    let paths = [PathBuf::from(names.first().map_or(BIG, String::as_str))];
    rt.move_files_in(&key, MoveTarget::NewGroup, &paths);
    idle(&mut rt)?;
    report(
        "both, with commit groups",
        keystrokes(&mut rt, &key, DiffSlot::Changes)?,
    );
    rt.discard_drafts(&key, &[PathBuf::from(BIG)]);
    rt.close_search(&key);
    idle(&mut rt)?;

    show(&mut rt, &key, names.first().map_or(BIG, String::as_str))?;
    rt.set_files_visible(&key, true);
    open_in_files(&mut rt, &key, BIG)?;
    if !rt.begin_draft(&key, DiffSlot::Files) {
        bail!("Files takes no typing");
    }
    until(&mut rt, "Files' draft", |rt| {
        rt.repo(&key)
            .is_some_and(|s| s.draft_status_in(DiffSlot::Files).ready)
    })?;
    // Its change marks are compared again on every key.
    let marks = |rt: &Runtime| {
        let files = rt.repo(&key).and_then(|s| s.files_view());
        files.and_then(|f| f.changes()).map_or(0, |c| c.all().len())
    };
    until(&mut rt, "Files' change marks", |rt| marks(rt) > 0)?;
    println!("{} change marks in Files", marks(&rt));
    report("Files alone", keystrokes(&mut rt, &key, DiffSlot::Files)?);
    show(&mut rt, &key, BIG)?;
    for (what, slot) in [
        ("Changes, with Files", DiffSlot::Changes),
        ("Files, with Changes", DiffSlot::Files),
    ] {
        if !rt.begin_draft(&key, slot) {
            bail!("{what}: no typing");
        }
        report(what, keystrokes(&mut rt, &key, slot)?);
    }
    rt.discard_drafts(&key, &[PathBuf::from(BIG)]);
    rt.close_files(&key);
    idle(&mut rt)?;

    let before = memory();
    for name in &names {
        show(&mut rt, &key, name)?;
        rt.edit_draft_in(&key, DiffSlot::Changes, typed((0, 0)))
            .context("typed")?;
    }
    idle(&mut rt)?;
    let unsaved = rt.repo(&key).map(|s| s.unsaved_files()).unwrap_or_default();
    if let (Some(before), Some(after)) = (before, memory()) {
        println!(
            "memory: {before:.0} MB, {after:.0} MB with {} files unsaved",
            unsaved.len()
        );
    }
    rt.set_files_visible(&key, true);
    for name in &names {
        open_in_files(&mut rt, &key, name)?;
    }
    if let Some(with_tabs) = memory() {
        println!("memory: {with_tabs:.0} MB with their tabs open in Files too");
    }
    let paths: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
    let started = Instant::now();
    rt.save_drafts(&key, &paths, false).context("Save all")?;
    let call = started.elapsed();
    let took = idle(&mut rt)?;
    println!(
        "save all: {:.1} ms the call, {:.1} ms to idle",
        ms(call),
        ms(took)
    );
    let started = Instant::now();
    rt.undo_save(&key).context("its undo")?;
    let call = started.elapsed();
    let took = idle(&mut rt)?;
    println!(
        "its undo: {:.1} ms the call, {:.1} ms to idle",
        ms(call),
        ms(took)
    );
    Ok(())
}
