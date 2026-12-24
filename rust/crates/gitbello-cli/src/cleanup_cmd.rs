//! `cleanup <root> [--time]`: the rows of Repository → Clean up…
//! (docs/CLEANUP.md), each with its parts; `*` after a part marks what
//! starts selected. `--time` prints the time of the scan and of measuring
//! the folders. Read-only.

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::runtime::{CleanupRow, RepoState, Runtime, RuntimeEvent};

const POLL: Duration = Duration::from_millis(5);
const TIMEOUT: Duration = Duration::from_secs(600);

/// Polls until `done` holds for the state and the events of a poll.
fn wait(
    rt: &mut Runtime,
    what: &str,
    mut done: impl FnMut(&Runtime, &[RuntimeEvent]) -> bool,
) -> Result<f64> {
    let started = Instant::now();
    loop {
        let events = rt.poll();
        if done(rt, &events) {
            return Ok(started.elapsed().as_secs_f64() * 1000.0);
        }
        if started.elapsed() > TIMEOUT {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
}

fn line(state: &RepoState, row: &CleanupRow) -> String {
    let mark = |on: bool| if on { "*" } else { "" };
    let mut parts = Vec::new();
    if let Some(b) = &row.branch {
        let extra = match b.not_in_base {
            0 => String::new(),
            n => format!(" ({n} not in the base)"),
        };
        parts.push(format!("{}{}{extra}", b.name, mark(b.on)));
    }
    if let Some(f) = &row.folder {
        let mut text = format!("{}{}", f.path.display(), mark(f.on));
        if let Some(bytes) = state.cleanup_size(&f.path) {
            text += &format!(" {:.1} MB", bytes as f64 / 1e6);
        }
        if f.changed > 0 {
            text += &format!(" {} changed", f.changed);
        }
        if f.conflicts > 0 {
            text += &format!(" {} conflicts", f.conflicts);
        }
        if f.locked {
            text += " locked";
        }
        parts.push(text);
    }
    if let Some(r) = &row.remote {
        let extra = match r.extra {
            0 => String::new(),
            n => format!(" ({n} more commits)"),
        };
        parts.push(format!("{}{}{extra}", r.branch.short_name(), mark(r.on)));
    }
    for s in &row.shelves {
        parts.push(format!("shelf {}{} {} files", s.name, mark(s.on), s.files));
    }
    format!("  {:<13} {}", row.why.id(), parts.join(" | "))
}

pub fn run(args: &[String]) -> Result<()> {
    let mut root: Option<PathBuf> = None;
    let mut time = false;
    for arg in args {
        match arg.as_str() {
            "--time" => time = true,
            other if other.starts_with("--") => bail!("unknown option `{other}`"),
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("cleanup needs a worktree root")?;
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, crate::repo_cmds::runner()?);
    let key = rt.open(&root);
    wait(&mut rt, "the repository", |rt, _| {
        rt.repo(&key).is_some_and(|s| s.refs().is_some()) && rt.pending_jobs() == 0
    })?;
    rt.load_cleanup(&key).context("cannot clean up here")?;
    let scan = wait(&mut rt, "the scan", |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::CleanupLoaded { .. }))
    })?;
    let sizes = wait(&mut rt, "the folder sizes", |rt, _| {
        !rt.repo(&key).is_some_and(RepoState::cleanup_measuring)
    })?;
    let state = rt.repo(&key).context("the repository closed")?;
    let rows = state.cleanup_rows().context("the scan failed")?;
    if rows.is_empty() {
        println!("Nothing to clean up");
    }
    let mut section = None;
    for row in rows {
        if section != Some(row.section) {
            section = Some(row.section);
            println!("{}", row.section.id());
        }
        println!("{}", line(state, row));
    }
    if time {
        println!(
            "{} rows: scan {scan:.0} ms, sizes {sizes:.0} ms",
            rows.len()
        );
    }
    Ok(())
}
