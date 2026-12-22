//! `ignore-rules <root> [--time] [--runs N]`: every ignore file as
//! Repository → Ignore rules… shows it, each line with how many paths it
//! hides and tracked files it matches. `--time` opens the viewer, closes it
//! and opens it again, then refreshes the status five times in a row while
//! it is open, and prints how long the lines and the counts took each time
//! (medians over `--runs`, default 5), with the git processes when
//! `GITBELLO_GIT_TALLY` names a file. Read-only.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::runtime::{RepoState, Runtime, RuntimeEvent};

const POLL: Duration = Duration::from_millis(1);
const TIMEOUT: Duration = Duration::from_secs(300);
const REFRESHES: usize = 5;
const REFRESH_GAP: Duration = Duration::from_millis(100);

fn until(
    rt: &mut Runtime,
    what: &str,
    mut done: impl FnMut(&Runtime, &[RuntimeEvent]) -> bool,
) -> Result<Duration> {
    let started = Instant::now();
    loop {
        let events = rt.poll();
        if done(rt, &events) {
            return Ok(started.elapsed());
        }
        if started.elapsed() > TIMEOUT {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
}

/// Git processes so far, when the tally is on.
fn git_calls() -> Option<usize> {
    let file = std::env::var_os("GITBELLO_GIT_TALLY")?;
    let text = std::fs::read_to_string(file).unwrap_or_default();
    Some(text.lines().count())
}

/// One measured step: what it was, its times and its git processes.
#[derive(Default)]
struct Step {
    lines: Vec<Duration>,
    counts: Vec<Duration>,
    git: Vec<usize>,
}

fn median<T: Ord + Copy + Default>(values: &[T]) -> T {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied().unwrap_or_default()
}

fn ms(value: Duration) -> f64 {
    value.as_secs_f64() * 1000.0
}

fn idle(state: &RepoState) -> bool {
    !state.ignore_rules_loading()
}

/// Opens the viewer: the time until it has lines, until it has counts, and
/// until the load is over.
fn open_viewer(rt: &mut Runtime, key: &Path, step: &mut Step) -> Result<Duration> {
    let calls = git_calls();
    let started = Instant::now();
    rt.watch_ignore_rules(key, true);
    until(rt, "the lines", |rt, _| {
        rt.repo(key).is_some_and(|s| s.ignore_view().is_some())
    })?;
    step.lines.push(started.elapsed());
    until(rt, "the counts", |rt, _| rt.ignore_rules(key).is_some())?;
    step.counts.push(started.elapsed());
    until(rt, "the load", |rt, _| rt.repo(key).is_some_and(idle))?;
    let over = started.elapsed();
    if let (Some(before), Some(after)) = (calls, git_calls()) {
        step.git.push(after - before);
    }
    Ok(over)
}

fn print_step(name: &str, step: &Step) {
    let git = if step.git.is_empty() {
        String::new()
    } else {
        format!(", {} git processes", median(&step.git))
    };
    println!(
        "{name}: lines {:.1} ms, counts {:.1} ms{git}",
        ms(median(&step.lines)),
        ms(median(&step.counts))
    );
}

pub fn run(args: &[String]) -> Result<()> {
    let mut root: Option<PathBuf> = None;
    let (mut time, mut runs) = (false, 5_usize);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--time" => time = true,
            "--runs" => {
                runs = rest.next().context("--runs needs a number")?.parse()?;
            }
            other if other.starts_with("--") => bail!("unknown option `{other}`"),
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("ignore-rules needs a worktree root")?;
    if runs == 0 {
        bail!("--runs needs at least 1");
    }
    let (mut first, mut again, mut busy) = (Step::default(), Step::default(), Step::default());
    let (mut fresh, mut loads) = (Vec::new(), Vec::new());
    for run in 0..if time { runs } else { 1 } {
        let mut config = Config::default();
        config.auto_fetch_minutes = 0;
        let mut rt = Runtime::with_runner(config, None, crate::repo_cmds::runner()?);
        let key = rt.open(&root);
        until(&mut rt, "the repository", |rt, _| {
            rt.repo(&key).is_some_and(|s| s.status().is_some()) && rt.pending_jobs() == 0
        })?;
        open_viewer(&mut rt, &key, &mut first)?;
        if run == 0 {
            print_rules(&rt, &key)?;
        }
        if !time {
            return Ok(());
        }
        rt.watch_ignore_rules(&key, false);
        fresh.push(open_viewer(&mut rt, &key, &mut again)?);
        // Statuses that arrive faster than a load finishes.
        let calls = git_calls();
        let started = Instant::now();
        let mut loaded = 0;
        let mut count = |events: &[RuntimeEvent]| {
            loaded += events
                .iter()
                .filter(|e| matches!(e, RuntimeEvent::IgnoreRulesLoaded { .. }))
                .count();
        };
        for _ in 0..REFRESHES {
            rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
            let sent = Instant::now();
            until(&mut rt, "the next refresh", |_, events| {
                count(events);
                sent.elapsed() >= REFRESH_GAP
            })?;
        }
        until(&mut rt, "the last load", |rt, events| {
            count(events);
            rt.pending_jobs() == 0 && rt.repo(&key).is_some_and(idle)
        })?;
        busy.counts.push(started.elapsed());
        loads.push(loaded);
        if let (Some(before), Some(after)) = (calls, git_calls()) {
            busy.git.push(after - before);
        }
    }
    println!();
    print_step("first opening", &first);
    print_step("reopened", &again);
    println!("reopened, load over: {:.1} ms", ms(median(&fresh)));
    let git = if busy.git.is_empty() {
        String::new()
    } else {
        format!(", {} git processes", median(&busy.git))
    };
    println!(
        "{REFRESHES} refreshes {} ms apart: over after {:.1} ms, {} loads shown{git}",
        REFRESH_GAP.as_millis(),
        ms(median(&busy.counts)),
        median(&loads)
    );
    Ok(())
}

fn print_rules(rt: &Runtime, key: &Path) -> Result<()> {
    let rules = rt.ignore_rules(key).context("no rules")?;
    for source in &rules.sources {
        let hidden: usize = source.lines.iter().map(|l| l.hidden.len()).sum();
        let missing = if source.exists { "" } else { "  (missing)" };
        println!("{}  hides {hidden}{missing}", source.name);
        for line in &source.lines {
            println!(
                "  {:>4}  {:<40} {:>6} hidden {:>4} tracked",
                line.number,
                line.text,
                line.hidden.len(),
                line.tracked.len()
            );
        }
    }
    Ok(())
}
