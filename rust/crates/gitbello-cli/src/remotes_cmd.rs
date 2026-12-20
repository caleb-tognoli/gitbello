//! `remotes <root> [--fetch <name>] [--time]`: the rows of Repository →
//! Remotes…: name, `default` on the default remote, the known host, the
//! fetch URL and the push URLs when they differ. `--fetch <name>` fetches
//! that remote alone first (it moves its remote-tracking refs) and prints
//! how long it took; read-only otherwise.

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::runtime::Runtime;
use gitbello_core::web_links::WebRepo;

const POLL: Duration = Duration::from_millis(5);
const TIMEOUT: Duration = Duration::from_secs(300);

fn settle(rt: &mut Runtime, what: &str, mut done: impl FnMut(&Runtime) -> bool) -> Result<()> {
    let started = Instant::now();
    loop {
        rt.poll();
        if done(rt) {
            return Ok(());
        }
        if started.elapsed() > TIMEOUT {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let mut root: Option<PathBuf> = None;
    let mut fetch: Option<String> = None;
    let mut time = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fetch" => fetch = Some(args.next().context("--fetch needs a remote")?.clone()),
            "--time" => time = true,
            other if other.starts_with("--") => bail!("unknown option `{other}`"),
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("remotes needs a worktree root")?;
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, crate::repo_cmds::runner()?);
    let key = rt.open(&root);
    let started = Instant::now();
    settle(&mut rt, "the repository", |rt| {
        rt.repo(&key).is_some_and(|s| s.refs().is_some())
    })?;
    let read = started.elapsed();
    settle(&mut rt, "the first jobs", |rt| rt.pending_jobs() == 0)?;
    if let Some(name) = &fetch {
        let started = Instant::now();
        rt.fetch_remote(&key, name).context("cannot fetch here")?;
        settle(&mut rt, "the fetch", |rt| rt.pending_jobs() == 0)?;
        println!(
            "fetched {name} in {:.0} ms",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    let state = rt.repo(&key).context("the repository closed")?;
    let default = state.default_remote();
    for remote in state.remote_list() {
        let mark = if default.as_deref() == Some(remote.name.as_str()) {
            "default"
        } else {
            ""
        };
        let host = WebRepo::for_remote(&remote.fetch_url, remote.web_host.as_deref())
            .map_or("-", |w| w.host.name());
        let push = if remote.push_urls.iter().all(|u| *u == remote.fetch_url) {
            String::new()
        } else {
            format!("  ↑ {}", remote.push_urls.join(", "))
        };
        println!(
            "{:<16} {:<7} {:<12} {}{push}",
            remote.name, mark, host, remote.fetch_url
        );
    }
    if time {
        println!(
            "{} remotes: read {:.1} ms",
            state.remote_list().len(),
            read.as_secs_f64() * 1000.0
        );
    }
    Ok(())
}
