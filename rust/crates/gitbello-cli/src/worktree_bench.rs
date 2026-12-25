//! `worktree-bench <source repo> --work <empty dir>`: the git work one change
//! starts in a repository with many worktrees, and how long it lasts. It
//! clones the source into `<work>` (the source is only read), adds linked
//! worktrees, opens some of them as the app does and, for a commit, a staged
//! file, an edit and the window's focus, waits until every open worktree is
//! quiet again.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::git::TALLY_ENV;
use gitbello_core::runtime::{Runtime, WindowFocus};

use crate::fixture::Git;

const POLL: Duration = Duration::from_millis(5);
/// No job for this long: the change's work is over (the watcher reports a
/// change within a second).
const QUIET: Duration = Duration::from_millis(2500);
const TIMEOUT: Duration = Duration::from_secs(300);

struct Bench {
    rt: Runtime,
    tally: PathBuf,
}

/// What a step cost: until the last job ended, git processes and their time.
struct Cost {
    busy: Duration,
    processes: usize,
    git: Duration,
}

impl Bench {
    /// Polls until no job ran for [`QUIET`], then returns what ran since
    /// `started`.
    fn settle(&mut self, started: Instant) -> Result<Cost> {
        let mut last = Instant::now();
        let mut busy = Duration::ZERO;
        loop {
            self.rt.poll();
            if self.rt.pending_jobs() > 0 {
                last = Instant::now();
                busy = started.elapsed();
            } else if last.elapsed() > QUIET {
                break;
            }
            if started.elapsed() > TIMEOUT {
                bail!("the jobs never ended");
            }
            thread::sleep(POLL);
        }
        let text = fs::read_to_string(&self.tally).unwrap_or_default();
        fs::write(&self.tally, "")?;
        let micros: Vec<u64> = text
            .lines()
            .filter_map(|line| line.split('\t').next()?.parse().ok())
            .collect();
        Ok(Cost {
            busy,
            processes: micros.len(),
            git: Duration::from_micros(micros.iter().sum()),
        })
    }

    fn step(&mut self, name: &str, act: impl FnOnce(&mut Runtime) -> Result<()>) -> Result<()> {
        let started = Instant::now();
        act(&mut self.rt)?;
        let cost = self.settle(started)?;
        println!(
            "{name:<40} {:>5} git processes  {:>7.0} ms in git  quiet after {:>7.0} ms",
            cost.processes,
            cost.git.as_secs_f64() * 1e3,
            cost.busy.as_secs_f64() * 1e3
        );
        Ok(())
    }

    /// The changed files `key` shows for the worktree in folder `path`.
    fn changed(&self, key: &Path, path: &Path) -> Option<usize> {
        let state = self.rt.repo(key)?;
        let folder = path.file_name()?;
        let listed = state
            .worktrees()?
            .iter()
            .find(|wt| wt.path.file_name() == Some(folder))?;
        state.worktree_badge(&listed.path).map(|b| b.changed)
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let mut source: Option<PathBuf> = None;
    let mut work: Option<PathBuf> = None;
    let mut worktrees = 8usize;
    let mut open = usize::MAX;
    let mut rounds = 3usize;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut number = |name: &str| -> Result<usize> {
            Ok(iter
                .next()
                .with_context(|| format!("{name} needs a number"))?
                .parse()?)
        };
        match arg.as_str() {
            "--worktrees" => worktrees = number("--worktrees")?,
            "--open" => open = number("--open")?,
            "--rounds" => rounds = number("--rounds")?,
            "--work" => work = Some(PathBuf::from(iter.next().context("--work needs a folder")?)),
            other if source.is_none() => source = Some(PathBuf::from(other)),
            other => bail!("unexpected argument `{other}`"),
        }
    }
    let source = source.context("worktree-bench needs a source repository")?;
    let work = work.context("worktree-bench needs --work <empty folder>")?;
    fs::create_dir_all(&work)?;
    if fs::read_dir(&work)?.next().is_some() {
        bail!("{} is not empty", work.display());
    }

    // The bench's own git runs are not counted: its runner is made first.
    let own = crate::repo_cmds::runner()?;
    let global_config = work.join("gitconfig");
    fs::write(&global_config, "")?;
    let git = Git {
        runner: &own,
        global_config: &global_config,
        clock: std::cell::Cell::new(1_800_000_000),
    };
    let repo = work.join("repo");
    let (from, to) = (source.to_string_lossy(), repo.to_string_lossy());
    git.run(&work, &["clone", "--quiet", &from, &to], None)?;
    let mut paths = vec![repo.clone()];
    for n in 0..worktrees {
        let path = work.join(format!("wt-{n}"));
        let (branch, folder) = (format!("bench-{n}"), path.to_string_lossy());
        git.run(
            &repo,
            &["worktree", "add", "--quiet", "-b", &branch, &folder],
            None,
        )?;
        // A commit of its own: the search for merged branches has work.
        commit(&git, &path, &format!("bench-own-{n}.txt"))?;
        paths.push(path);
    }

    let tally = work.join("tally");
    fs::write(&tally, "")?;
    std::env::set_var(TALLY_ENV, &tally);
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut bench = Bench {
        rt: Runtime::with_runner(config, None, crate::repo_cmds::runner()?),
        tally,
    };
    let started = Instant::now();
    let keys: Vec<PathBuf> = paths
        .iter()
        .take(open.max(1))
        .map(|p| bench.rt.open(p))
        .collect();
    let main = keys[0].clone();
    bench.rt.set_shown(Some(&main));
    bench.rt.set_foreground(Some(&main), WindowFocus::Focused);
    let cost = bench.settle(started)?;
    println!(
        "{} worktrees, {} open: opened with {} git processes, quiet after {:.0} ms",
        paths.len(),
        keys.len(),
        cost.processes,
        cost.busy.as_secs_f64() * 1e3
    );

    let last = paths.last().context("a worktree")?.clone();
    for round in 0..rounds {
        println!("round {}", round + 1);
        bench.step("commit in the shown worktree", |_| {
            commit(&git, &repo, &format!("bench-commit-{round}.txt"))
        })?;
        let name = format!("bench-stage-{round}.txt");
        fs::write(last.join(&name), "new\n")?;
        bench.settle(Instant::now())?;
        bench.step("stage a file in the last worktree", |_| {
            git.run(&last, &["add", "--", &name], None)?;
            Ok(())
        })?;
        let before = bench.changed(&main, &last);
        bench.step("edit in the last worktree", |_| {
            fs::write(last.join(format!("bench-edit-{round}.txt")), "new\n")?;
            Ok(())
        })?;
        let after = bench.changed(&main, &last);
        println!("  its chip: {before:?} → {after:?} changed files");
        bench.step("the window regains focus", |rt| {
            rt.on_focus(&main);
            Ok(())
        })?;
    }
    for key in &keys {
        bench.rt.close(key);
    }
    Ok(())
}

fn commit(git: &Git, dir: &Path, name: &str) -> Result<()> {
    fs::write(dir.join(name), "bench\n")?;
    git.run(dir, &["add", "--", name], None)?;
    git.run(dir, &["commit", "--quiet", "-F", "-"], Some("bench commit"))?;
    Ok(())
}
