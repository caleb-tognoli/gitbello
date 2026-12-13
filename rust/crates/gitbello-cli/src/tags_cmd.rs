//! `tags <root> [--fetch] [--time]`: the rows of Repository → Tags…, newest
//! first: name, kind, state against the default remote (from its tags as
//! the last fetch saved them; `--fetch` fetches first), age, subject and
//! tagger. `--time` prints how long the listing took. Read-only without
//! `--fetch` (which moves remote-tracking refs).

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::runtime::{Runtime, RuntimeEvent};

const POLL: Duration = Duration::from_millis(5);
const TIMEOUT: Duration = Duration::from_secs(300);

fn until(
    rt: &mut Runtime,
    what: &str,
    mut done: impl FnMut(&Runtime, &[RuntimeEvent]) -> bool,
) -> Result<()> {
    let started = Instant::now();
    loop {
        let events = rt.poll();
        if done(rt, &events) {
            return Ok(());
        }
        if started.elapsed() > TIMEOUT {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
}

/// "3 d" from seconds.
fn age(seconds: i64) -> String {
    let (n, unit) = match seconds.max(0) {
        s if s < 3600 => (s / 60, "min"),
        s if s < 86_400 => (s / 3600, "h"),
        s if s < 86_400 * 60 => (s / 86_400, "d"),
        s if s < 86_400 * 730 => (s / (86_400 * 30), "mo"),
        s => (s / (86_400 * 365), "y"),
    };
    format!("{n} {unit}")
}

pub fn run(args: &[String]) -> Result<()> {
    let mut root: Option<PathBuf> = None;
    let (mut fetch, mut time) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--fetch" => fetch = true,
            "--time" => time = true,
            other if other.starts_with("--") => bail!("unknown option `{other}`"),
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("tags needs a worktree root")?;
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, crate::repo_cmds::runner()?);
    let key = rt.open(&root);
    until(&mut rt, "the repository", |rt, _| {
        rt.repo(&key).is_some_and(|s| s.refs().is_some())
    })?;
    // The remote's saved tags load after the first refresh.
    until(&mut rt, "the remote's saved tags", |rt, _| {
        rt.pending_jobs() == 0
    })?;
    if fetch {
        rt.fetch(&key).context("cannot fetch here")?;
        until(&mut rt, "the fetch", |rt, _| rt.pending_jobs() == 0)?;
    }
    let started = Instant::now();
    rt.load_tags(&key).context("cannot read the tags here")?;
    until(&mut rt, "the tags", |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::TagsLoaded { .. }))
    })?;
    let read = started.elapsed();
    let state = rt.repo(&key).context("the repository closed")?;
    let built = Instant::now();
    let rows = state.tag_rows().context("no tag listing")?;
    let built = built.elapsed();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    match state.default_remote() {
        Some(remote) if state.remote_tags_known() => println!("remote {remote}"),
        Some(remote) => println!("remote {remote} (tags not known: fetch first)"),
        None => println!("no remote"),
    }
    for row in &rows {
        let kind = if row.annotated { "annotated" } else { "light" };
        let when = row.date.map_or("-".to_owned(), |d| age(now - d));
        let subject = if row.subject.is_empty() {
            row.commit.chars().take(7).collect()
        } else {
            row.subject.clone()
        };
        let tagger = if row.tagger.is_empty() {
            String::new()
        } else {
            format!("  ({})", row.tagger)
        };
        println!(
            "{:<24} {:<9} {:<7} {:>6}  {subject}{tagger}",
            row.name,
            kind,
            row.state.as_str(),
            when
        );
    }
    if let Some(names) = state.local_only_tags() {
        println!("{} tags not on the remote", names.len());
    }
    if time {
        println!(
            "{} rows: read {:.1} ms, rows built {:.1} ms",
            rows.len(),
            read.as_secs_f64() * 1000.0,
            built.as_secs_f64() * 1000.0
        );
    }
    Ok(())
}
