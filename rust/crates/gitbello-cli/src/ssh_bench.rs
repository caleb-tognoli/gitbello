//! `ssh-bench <repo>... [--file <path>] [--search <text>] [--runs N]
//! [--standin] [--ssh-config <file>]`: times what a tab does on each
//! repository, a local folder or an `ssh://` URL, side by side: a status
//! refresh (status and move pairing), history's first page of rows,
//! opening a file's diff (`--file`, else the first changed file) and a
//! Search for `--search`; then, with that diff open in a tab, a refresh and
//! (on a host) a poll that finds nothing new, each with its git commands.
//! Each runs N times (default 5) after one warm-up;
//! it prints the median and the slowest. `--ssh-config` passes `-F <file>`
//! to ssh. Read-only.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::config::Config;
use gitbello_core::diff::{DiffKind, DiffTarget};
use gitbello_core::git::CancelToken;
use gitbello_core::graph::{GraphLoader, LoadState};
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::repo::FileState;
use gitbello_core::runtime::{Runtime, WindowFocus};
use gitbello_core::search::{SearchLoad, SearchLoader, SearchQuery};
use gitbello_core::ssh;

/// Connects through `file` (ssh's `-F`) instead of your own `~/.ssh/config`.
pub fn use_ssh_config(file: &str) {
    ssh::configure(ssh::Settings {
        ssh: None,
        args: vec!["-F".into(), file.into()],
        env: Vec::new(),
    });
}

pub fn run(args: &[String]) -> Result<()> {
    let mut repos: Vec<PathBuf> = Vec::new();
    let mut file: Option<PathBuf> = None;
    let mut search: Option<String> = None;
    let mut runs = 5usize;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--file" => file = Some(PathBuf::from(it.next().context("--file needs a path")?)),
            "--search" => search = Some(it.next().context("--search needs a text")?.clone()),
            "--runs" => {
                runs = it
                    .next()
                    .context("--runs needs a number")?
                    .parse()
                    .context("--runs needs a number")?
            }
            "--standin" => ssh::enable_stand_in(),
            "--ssh-config" => {
                use_ssh_config(it.next().context("--ssh-config needs a file")?);
            }
            other if other.starts_with("--") => bail!("unexpected argument `{other}`"),
            other => repos.push(PathBuf::from(other)),
        }
    }
    if repos.is_empty() {
        bail!("ssh-bench needs one or more repositories (folders or ssh:// URLs)");
    }
    let runs = runs.max(1);
    let backend = CliBackend::new(crate::repo_cmds::runner()?);
    for repo in &repos {
        println!("{}", repo.display());
        bench(&backend, repo, file.as_deref(), search.as_deref(), runs)?;
    }
    Ok(())
}

fn bench(
    backend: &CliBackend,
    repo: &Path,
    file: Option<&Path>,
    search: Option<&str>,
    runs: usize,
) -> Result<()> {
    let cancel = CancelToken::new();
    // The first command opens the connection; time it on its own.
    let started = Instant::now();
    let first = backend.status(repo, &cancel)?;
    println!("  {:<30} {:>8.0} ms", "first status", ms(started.elapsed()));

    let status = timed(runs, || {
        let mut status = backend.status(repo, &cancel)?;
        backend.pair_moves(repo, &mut status, &cancel)?;
        Ok(())
    })?;
    report("status refresh", &status);

    let history = timed(runs, || {
        let loader = GraphLoader::start(backend.runner().clone(), repo.to_path_buf());
        let started = Instant::now();
        loop {
            let progress = loader.progress();
            if let Some(first) = progress.first_page {
                loader.cancel();
                return Ok(first);
            }
            match progress.state {
                LoadState::Loading => std::thread::sleep(Duration::from_millis(1)),
                LoadState::Done => return Ok(started.elapsed()),
                LoadState::Cancelled => bail!("history was cancelled"),
                LoadState::Failed(err) => return Err(err).context("history failed"),
            }
        }
    })?;
    report("history first rows", &history);

    let changed = file.map(Path::to_path_buf).or_else(|| {
        first
            .changes
            .iter()
            .find(|c| matches!(c.state, FileState::Tracked { .. } | FileState::Untracked))
            .map(|c| c.path.clone())
    });
    match &changed {
        Some(path) => {
            let kind = match first.changes.iter().find(|c| c.path == *path) {
                Some(c) if matches!(c.state, FileState::Untracked) => DiffKind::Untracked,
                Some(c) if c.is_staged() && !c.is_unstaged() => DiffKind::Staged,
                _ => DiffKind::Unstaged,
            };
            let target = DiffTarget {
                kind,
                path: path.clone(),
                original_path: None,
                commit: None,
                ignore_whitespace: false,
            };
            let diff = timed(runs, || {
                backend.diff(
                    repo,
                    &target,
                    Some(gitbello_core::diff::LARGE_DIFF_BYTES),
                    &cancel,
                )?;
                Ok(())
            })?;
            report(&format!("diff {}", path.display()), &diff);
        }
        None => println!("  diff: no changed file (pass --file)"),
    }

    if let Some(text) = search {
        let query = SearchQuery {
            text: text.to_owned(),
            names: true,
            ..SearchQuery::default()
        };
        let mut found = (0, 0);
        let times = timed(runs, || {
            let loader = SearchLoader::load(backend, repo, &query);
            let progress = loader.progress();
            match progress.state {
                SearchLoad::Done => {}
                SearchLoad::Failed(err) => return Err(err).context("search failed"),
                SearchLoad::Loading | SearchLoad::Cancelled => bail!("the search did not finish"),
            }
            found = (progress.files, progress.matches);
            Ok(())
        })?;
        report(
            &format!("search ({} files, {} matches)", found.0, found.1),
            &times,
        );
    }
    bench_tab(repo, changed.as_deref(), runs)
}

/// Times an open tab's refresh, and on a host its polls once they find
/// nothing new.
fn bench_tab(repo: &Path, changed: Option<&Path>, runs: usize) -> Result<()> {
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let runner = crate::repo_cmds::runner()?;
    let log = runner.log().clone();
    let mut rt = Runtime::with_runner(config, None, runner);
    let key = rt.open(repo);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !rt.repo(&key).is_some_and(|s| s.status().is_some()) {
        rt.poll();
        if Instant::now() > deadline {
            bail!("the tab did not open");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&mut rt);
    if let Some(path) = changed {
        rt.select_change(&key, path, false);
        settle(&mut rt);
    }
    let polled = RefreshSet::EMPTY
        .with(RefreshKind::Status)
        .with(RefreshKind::Refs)
        .with(RefreshKind::Operation);
    let mut refreshes = Vec::new();
    for _ in 0..runs {
        let since = log.latest_seq();
        let started = Instant::now();
        rt.refresh(&key, polled);
        settle(&mut rt);
        refreshes.push((started.elapsed(), log.records_since(since).len()));
    }
    report_tab("tab refresh", &refreshes);
    if !ssh::Location::is_ssh(repo) {
        return Ok(());
    }

    rt.set_foreground(Some(&key), WindowFocus::Focused);
    // The first polls still read everything (see `runtime::host_stamps`).
    let mut polls = Vec::new();
    for _ in 0..runs + 2 {
        while rt.pending_jobs() == 0 {
            rt.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        let since = log.latest_seq();
        let started = Instant::now();
        settle(&mut rt);
        polls.push((started.elapsed(), log.records_since(since).len()));
    }
    report_tab("quiet poll", &polls[2..]);
    Ok(())
}

/// Runs the tab until no job is left.
fn settle(rt: &mut Runtime) {
    loop {
        rt.poll();
        if rt.pending_jobs() == 0 {
            rt.poll();
            if rt.pending_jobs() == 0 {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn report_tab(name: &str, samples: &[(Duration, usize)]) {
    let times: Vec<Duration> = samples.iter().map(|(time, _)| *time).collect();
    let mut commands: Vec<usize> = samples.iter().map(|(_, count)| *count).collect();
    commands.sort_unstable();
    report(
        &format!("{name} ({} git)", commands[commands.len() / 2]),
        &times,
    );
}

/// One warm-up run, then `runs` timed ones. A closure that returns a
/// duration of its own (history's first page) reports that instead.
fn timed<T: Into<Sample>>(runs: usize, mut f: impl FnMut() -> Result<T>) -> Result<Vec<Duration>> {
    f()?;
    (0..runs)
        .map(|_| {
            let started = Instant::now();
            let sample = f()?.into();
            Ok(sample.0.unwrap_or_else(|| started.elapsed()))
        })
        .collect()
}

struct Sample(Option<Duration>);

impl From<()> for Sample {
    fn from(_: ()) -> Self {
        Sample(None)
    }
}

impl From<Duration> for Sample {
    fn from(d: Duration) -> Self {
        Sample(Some(d))
    }
}

fn report(name: &str, times: &[Duration]) {
    let mut sorted = times.to_vec();
    sorted.sort();
    let median = sorted[sorted.len() / 2];
    let max = sorted[sorted.len() - 1];
    println!(
        "  {name:<30} {:>8.0} ms median · {:>6.0} ms max ({} runs)",
        ms(median),
        ms(max),
        times.len()
    );
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
