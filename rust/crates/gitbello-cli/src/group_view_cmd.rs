//! `gitbello-cli group-view --work <empty dir>`: times commit group views
//! through the runtime on a repository it builds in `<work>`: a ~4 MB file
//! whose changes are dealt to three groups, and whole files. It prints the
//! diff's load with one group and in a view, a view switch (a rebuild
//! without git), a keystroke in each, the line owners of a typed view, and
//! the group line counts' refresh with nothing changed and with the whole
//! files edited, with the git processes each started (from
//! `GITBELLO_GIT_TALLY`, which it sets when unset).

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::commit_groups::{GroupView, MoveTarget};
use gitbello_core::config::Config;
use gitbello_core::diff::FileDiff;
use gitbello_core::draft::EditKind;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::runtime::{DiffSlot, DraftOp, Runtime};

use crate::fixture::Git;

const POLL: Duration = Duration::from_millis(2);
const TIMEOUT: Duration = Duration::from_secs(300);
const BIG: &str = "big.txt";
/// Lines of the big file (~3.9 MB, under the draft's 4 MiB).
const LINES: usize = 70_000;
/// A changed line every this many.
const EVERY: usize = 500;
const RUNS: usize = 5;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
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
        thread::sleep(POLL);
    }
}

fn idle(rt: &mut Runtime) -> Result<Duration> {
    until(rt, "idle", |rt| rt.pending_jobs() == 0)
}

/// The big file's diff once loaded (and, with `view`, shown as one).
fn loaded(rt: &Runtime, key: &Path, view: bool) -> Option<FileDiff> {
    let d = rt.repo(key)?.diff()?;
    (d.target().path == Path::new(BIG) && !d.is_loading() && d.group_view().is_some() == view)
        .then(|| d.diff().cloned())
        .flatten()
}

/// Selects another file, then the big one: the time to its diff.
fn reload(rt: &mut Runtime, key: &Path, view: bool) -> Result<Duration> {
    rt.select_change(key, Path::new("w00.txt"), false);
    until(rt, "w00.txt", |rt| {
        rt.repo(key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.target().path == Path::new("w00.txt") && !d.is_loading())
    })?;
    idle(rt)?;
    rt.select_change(key, Path::new(BIG), false);
    until(rt, "the big diff", |rt| loaded(rt, key, view).is_some())
}

fn hunk_rows(diff: &FileDiff) -> Vec<usize> {
    diff.hunks.iter().map(|h| h.line).collect()
}

/// Lines in the tally file (git processes started so far).
fn tally(file: &Path) -> Vec<String> {
    fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn git_since(file: &Path, before: usize) -> Vec<String> {
    tally(file)
        .into_iter()
        .skip(before)
        .map(|l| {
            let command = l.split('\t').nth(1).unwrap_or(&l).to_owned();
            command.chars().take(60).collect()
        })
        .collect()
}

/// Typed keys in the big file's draft: each key's time (the draft's diff
/// and what it feeds), undone after.
fn keystrokes(rt: &mut Runtime, key: &Path) -> Result<(Duration, Duration)> {
    until(rt, "the draft", |rt| {
        rt.repo(key).is_some_and(|s| s.draft_status().ready)
    })?;
    let mut keys = Vec::new();
    let mut owners = Vec::new();
    for n in 0..RUNS {
        let at = (LINES / 2 + n * 7, 3);
        let op = DraftOp::Replace {
            from: at,
            to: at,
            text: "x".to_owned(),
            kind: EditKind::Type,
        };
        let started = Instant::now();
        rt.edit_draft(key, op).context("typed")?;
        keys.push(started.elapsed());
        let started = Instant::now();
        let groups = rt
            .repo(key)
            .map(|s| s.line_groups(DiffSlot::Changes))
            .unwrap_or_default();
        owners.push(started.elapsed());
        std::hint::black_box(groups);
    }
    rt.discard_draft(key);
    idle(rt)?;
    Ok((median(keys), median(owners)))
}

pub fn run(args: &[String]) -> Result<()> {
    let mut work: Option<PathBuf> = None;
    let mut whole = 20usize;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--work" => work = Some(PathBuf::from(iter.next().context("--work needs a folder")?)),
            "--whole" => whole = iter.next().context("--whole needs a number")?.parse()?,
            other => bail!("unexpected argument `{other}`"),
        }
    }
    let work = work.context("group-view needs --work <empty folder>")?;
    fs::create_dir_all(&work)?;
    if fs::read_dir(&work)?.next().is_some() {
        bail!("{} is not empty", work.display());
    }
    let tally_file = match std::env::var_os("GITBELLO_GIT_TALLY").filter(|v| !v.is_empty()) {
        Some(file) => PathBuf::from(file),
        None => {
            let file = work.join("tally.tsv");
            std::env::set_var("GITBELLO_GIT_TALLY", &file);
            file
        }
    };

    // The repository: big.txt, then every EVERY-th line changed; w00.. whole.
    let runner = crate::repo_cmds::runner()?;
    let global_config = work.join("gitconfig");
    fs::write(&global_config, "")?;
    let git = Git::new(&runner, &global_config);
    let repo = work.join("repo");
    fs::create_dir_all(&repo)?;
    git.run(&repo, &["init", "--quiet", "-b", "main"], None)?;
    let text = |changed: bool| -> String {
        (0..LINES)
            .map(|i| {
                let mark = if changed && i % EVERY == EVERY / 2 {
                    "CHANGED"
                } else {
                    "the quick brown fox"
                };
                format!("{i:06} {mark} jumps over the lazy dog {}\n", i % 97)
            })
            .collect()
    };
    fs::write(repo.join(BIG), text(false))?;
    let names: Vec<String> = (0..whole).map(|n| format!("w{n:02}.txt")).collect();
    for name in &names {
        fs::write(repo.join(name), "one\ntwo\nthree\n")?;
    }
    git.run(&repo, &["add", "."], None)?;
    git.run(&repo, &["commit", "--quiet", "-m", "base"], None)?;
    fs::write(repo.join(BIG), text(true))?;
    for name in &names {
        fs::write(repo.join(name), "one\nTWO\nthree\nfour\n")?;
    }
    let size = fs::metadata(repo.join(BIG))?.len();
    println!(
        "{BIG}: {:.1} MB, {} lines changed one by one; {whole} whole files",
        size as f64 / 1e6,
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

    // One group: today's load and keystroke.
    let plain: Vec<Duration> = (0..RUNS)
        .map(|_| reload(&mut rt, &key, false))
        .collect::<Result<_>>()?;
    let (plain_key, _) = keystrokes(&mut rt, &key)?;

    // Three groups: hunks dealt 1, 2, 3, 1, 2, 3, …; whole files in turn.
    let full = loaded(&rt, &key, false).context("the big diff")?;
    let rows: Vec<usize> = hunk_rows(&full).into_iter().skip(1).step_by(3).collect();
    if !rt.move_lines_in(&key, DiffSlot::Changes, MoveTarget::NewGroup, &rows) {
        bail!("could not make group 2");
    }
    until(&mut rt, "group 1's view", |rt| {
        loaded(rt, &key, true).is_some()
    })?;
    let one = loaded(&rt, &key, true).context("group 1's view")?;
    let rows: Vec<usize> = hunk_rows(&one).into_iter().skip(1).step_by(2).collect();
    if !rt.move_lines_in(&key, DiffSlot::Changes, MoveTarget::NewGroup, &rows) {
        bail!("could not make group 3");
    }
    for (n, name) in names.iter().enumerate() {
        let target = MoveTarget::Group([1, 2, 3][n % 3]);
        rt.move_files_in(&key, target, &[PathBuf::from(name)]);
    }
    idle(&mut rt)?;

    // Group 1's view: load, then a switch to group 2's (no git).
    let viewed: Vec<Duration> = (0..RUNS)
        .map(|_| reload(&mut rt, &key, true))
        .collect::<Result<_>>()?;
    let mut switches = Vec::new();
    let mut switch_git = 0;
    for view in [
        GroupView::Group(2),
        GroupView::Group(3),
        GroupView::Group(1),
    ] {
        idle(&mut rt)?;
        let before = tally(&tally_file).len();
        let started = Instant::now();
        rt.set_group_view(&key, view);
        until(&mut rt, "the view", |rt| {
            rt.repo(&key).and_then(|s| s.diff()).is_some_and(|d| {
                !d.is_loading() && d.group_view().is_some_and(|v| v.spec.view == view)
            })
        })?;
        switches.push(started.elapsed());
        idle(&mut rt)?;
        switch_git += git_since(&tally_file, before).len();
    }
    let (view_key, owners) = keystrokes(&mut rt, &key)?;

    println!(
        "load, one group      {:>8.1} ms  (git diff, counts, preview)",
        ms(median(plain))
    );
    println!(
        "load, group 1's view {:>8.1} ms  (+ HEAD blob, view cut and parse)",
        ms(median(viewed))
    );
    println!(
        "view switch          {:>8.1} ms  (rebuild without git; {} git calls over {} switches)",
        ms(median(switches.clone())),
        switch_git,
        switches.len()
    );
    println!("keystroke, one group {:>8.2} ms", ms(plain_key));
    println!("keystroke, in a view {:>8.2} ms", ms(view_key));
    println!(
        "line owners, typed   {:>8.2} ms  (composed through the view)",
        ms(owners)
    );

    // Line counts: a status refresh with nothing changed, then with the
    // whole files edited.
    let status = RefreshSet::EMPTY.with(RefreshKind::Status);
    let report = |rt: &Runtime, label: &str, took: Duration, git: Vec<String>| {
        let counts: Vec<String> = [
            GroupView::Group(1),
            GroupView::Group(2),
            GroupView::Group(3),
        ]
        .into_iter()
        .map(|v| {
            let c = rt.repo(&key).map(|s| s.group_counts(v)).unwrap_or_default();
            format!(
                "{} files {} lines",
                c.files,
                c.lines.map_or("?".into(), |l| l.to_string())
            )
        })
        .collect();
        println!(
            "{label:<20} {:>8.1} ms  {} git: {}",
            ms(took),
            git.len(),
            git.join(" | ")
        );
        println!("{:<20} {}", "", counts.join(" · "));
    };
    let before = tally(&tally_file).len();
    rt.refresh(&key, status);
    let took = idle(&mut rt)?;
    report(
        &rt,
        "counts, unchanged",
        took,
        git_since(&tally_file, before),
    );
    for name in &names {
        fs::write(repo.join(name), "one\nTWO\nthree\nfour\nfive\n")?;
    }
    let before = tally(&tally_file).len();
    rt.refresh(&key, status);
    let took = idle(&mut rt)?;
    report(
        &rt,
        &format!("counts, {whole} edited"),
        took,
        git_since(&tally_file, before),
    );
    Ok(())
}
