//! What the worktrees of one repository share (`runtime/siblings.rs`): the
//! badges of the ones that are not open, watched or polled, and the reads
//! the open ones do once for all of them.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gitbello_core::config::Config;
use gitbello_core::ops::WorktreeOp;
use gitbello_core::runtime::{
    normalize, JobState, PollIntervals, Runtime, RuntimeEvent, WatchMode, FINISHED_SCAN_JOB_LABEL,
};
use gitbello_core::sidebar::Badge;
use support::rt::{ok, open, poll_until, settle};
use support::TestRepo;

const HOUR: Duration = Duration::from_secs(3600);

/// Long enough for a watched change to be read, were it to be.
const QUIET: Duration = Duration::from_millis(1500);

fn set_cooldown(rt: &mut Runtime, badge_cooldown: Duration) {
    rt.set_poll_intervals(PollIntervals {
        badge_cooldown,
        ..PollIntervals::default()
    });
}

/// The badge worktree `key` shows for the worktree at `path`.
fn badge(rt: &Runtime, key: &Path, path: &Path) -> Option<Badge> {
    let state = rt.repo(key)?;
    let list = state.worktrees()?;
    let listed = list
        .iter()
        .find(|wt| normalize(&wt.path) == normalize(path))?;
    state.worktree_badge(&listed.path).cloned()
}

fn changed(rt: &Runtime, key: &Path, path: &Path) -> Option<usize> {
    badge(rt, key, path).map(|b| b.changed)
}

fn poll_for(rt: &mut Runtime, time: Duration) -> Vec<RuntimeEvent> {
    let end = Instant::now() + time;
    let mut seen = Vec::new();
    while Instant::now() < end {
        seen.extend(rt.poll());
        std::thread::sleep(Duration::from_millis(10));
    }
    seen
}

/// The git commands after `seq` that hold `text`: the worktree of each.
fn commands(repo: &TestRepo, seq: u64, text: &str) -> Vec<PathBuf> {
    let records = repo.runner().log().records_since(seq);
    let with_text = records.iter().filter(|r| r.command.contains(text));
    with_text.map(|r| normalize(&r.repo)).collect()
}

/// One worktree open, three not: an edit in one of those reaches its badge
/// by itself, the next one after the cooldown, a commit at once, an ignored
/// file never; opening and closing one keeps it current, and being watched
/// keeps none from being deleted, here or from a terminal.
#[test]
fn a_worktree_that_is_not_open_keeps_its_badge_current() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit(".gitignore", "*.log\n", "ignore logs");
    b.commit("a.txt", "a\n", "first");
    b.finish();
    let edited = repo.add_worktree("edited", "edïted");
    let committed = repo.add_worktree("committed", "wt committed");
    let opened = repo.add_worktree("opened", "opened");
    let (mut rt, key) = open(&repo);
    let cooldown = Duration::from_secs(3);
    set_cooldown(&mut rt, cooldown);
    let all = [&edited, &committed, &opened];
    poll_until(&mut rt, |rt, _| {
        all.iter().all(|wt| changed(rt, &key, wt) == Some(0))
    });
    settle(&mut rt, &key);

    // The first edit shows at once, the next one after the cooldown.
    fs::write(edited.join("one.txt"), "1\n").unwrap();
    poll_until(&mut rt, |rt, _| changed(rt, &key, &edited) == Some(1));
    let shown = Instant::now();
    fs::write(edited.join("two.txt"), "2\n").unwrap();
    poll_until(&mut rt, |rt, _| changed(rt, &key, &edited) == Some(2));
    let waited = shown.elapsed();
    assert!(waited > cooldown / 2, "cooldown: read after {waited:?}");

    // A commit does not wait for it.
    set_cooldown(&mut rt, HOUR);
    fs::write(committed.join("new.txt"), "new\n").unwrap();
    poll_until(&mut rt, |rt, _| changed(rt, &key, &committed) == Some(1));
    let commit = |args: &[&str]| repo.command_in(&committed).args(args).run().unwrap();
    commit(&["add", "new.txt"]);
    commit(&["commit", "--quiet", "-m", "new"]);
    poll_until(&mut rt, |rt, _| changed(rt, &key, &committed) == Some(0));

    // An ignored file is not worth a status.
    settle(&mut rt, &key);
    let seq = repo.runner().log().latest_seq();
    fs::write(opened.join("build.log"), "log\n").unwrap();
    poll_for(&mut rt, QUIET);
    let read = commands(&repo, seq, "status");
    assert!(!read.contains(&normalize(&opened)), "ignored: {read:?}");

    // Opened, its own status gives the badge; closed, it is watched again.
    let opened_key = rt.open(&opened);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&opened_key).is_some_and(|s| s.status().is_some())
    });
    fs::write(opened.join("one.txt"), "1\n").unwrap();
    poll_until(&mut rt, |rt, _| changed(rt, &key, &opened) == Some(1));
    rt.close(&opened_key);
    assert_eq!(changed(&rt, &key, &opened), Some(1), "closed: kept");
    // Its first read is over once it is watched.
    let seq = repo.runner().log().latest_seq();
    poll_until(&mut rt, |rt, _| {
        rt.pending_jobs() == 0 && commands(&repo, seq, "status").contains(&normalize(&opened))
    });
    fs::write(opened.join("two.txt"), "2\n").unwrap();
    poll_until(&mut rt, |rt, _| changed(rt, &key, &opened) == Some(2));

    // Deleted here.
    ok(&mut rt, &key, |rt| {
        let path = edited.clone();
        rt.worktree_op(&key, WorktreeOp::Remove { path, force: true })
    });
    assert!(!edited.exists(), "deleted here: the folder is left");
    // Deleted from a terminal, while it is watched.
    let path = support::path_arg(&committed);
    repo.git(&["worktree", "remove", "--force", &path]);
    assert!(!committed.exists(), "deleted outside: the folder is left");
    poll_until(&mut rt, |rt, _| {
        let list = rt.repo(&key).and_then(|s| s.worktrees());
        list.is_some_and(|l| l.len() == 2)
    });
    assert_eq!(badge(&rt, &key, &committed), None);
}

/// Without file events the badges are read every [`PollIntervals::background`].
#[test]
fn a_worktree_that_cannot_be_watched_is_polled() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let linked = repo.add_worktree("linked", "linked");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    rt.force_watch_mode(Some(WatchMode::Unavailable));
    rt.set_poll_intervals(PollIntervals {
        background: Duration::from_millis(300),
        ..PollIntervals::default()
    });
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| changed(rt, &key, &linked) == Some(0));
    fs::write(linked.join("a.txt"), "edited\n").unwrap();
    poll_until(&mut rt, |rt, _| changed(rt, &key, &linked) == Some(1));
}

/// Three worktrees open: a file staged in one starts no status in the
/// others and shows on its badge in each, a commit starts one look for
/// finished worktrees and at most one read of the list, and every one of
/// them shows what that look found.
#[test]
fn open_worktrees_read_what_they_share_once() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.add_remote();
    let merged = repo.add_worktree("merged", "merged");
    let other = repo.add_worktree("other", "other");
    let run = |dir: &Path, args: &[&str]| {
        repo.command_in(dir).args(args).run().unwrap();
    };
    run(
        &merged,
        &["commit", "--quiet", "--allow-empty", "-m", "own"],
    );
    let (mut rt, main) = open(&repo);
    let keys = [main.clone(), rt.open(&merged), rt.open(&other)];
    let settle_all = |rt: &mut Runtime| {
        for key in &keys {
            settle(rt, key);
        }
        // What the watcher still had to say of the setup.
        poll_for(rt, QUIET);
        poll_until(rt, |rt, _| rt.pending_jobs() == 0);
    };
    poll_until(&mut rt, |rt, _| {
        keys.iter().all(|key| {
            [repo.path(), &merged, &other]
                .iter()
                .all(|wt| changed(rt, key, wt) == Some(0))
        })
    });
    settle_all(&mut rt);

    // Staged.
    let seq = repo.runner().log().latest_seq();
    fs::write(other.join("a.txt"), "edited\n").unwrap();
    run(&other, &["add", "a.txt"]);
    poll_until(&mut rt, |rt, _| {
        keys.iter().all(|key| changed(rt, key, &other) == Some(1))
    });
    poll_for(&mut rt, QUIET);
    let read = commands(&repo, seq, "status");
    assert!(
        !read.is_empty() && read.iter().all(|dir| *dir == normalize(&other)),
        "staged: {read:?}"
    );
    assert_eq!(commands(&repo, seq, "worktree list").len(), 0, "staged");

    // Committed.
    let seq = repo.runner().log().latest_seq();
    run(&other, &["commit", "--quiet", "-m", "edit"]);
    let mut events = poll_until(&mut rt, |rt, _| {
        keys.iter().all(|key| changed(rt, key, &other) == Some(0))
    });
    events.extend(poll_for(&mut rt, QUIET));
    let scans = events.iter().filter(|e| {
        matches!(e, RuntimeEvent::Job { label, state: JobState::Started, .. }
            if label == FINISHED_SCAN_JOB_LABEL)
    });
    assert!(scans.count() <= 1, "committed: {events:#?}");
    let lists = commands(&repo, seq, "worktree list");
    assert!(lists.len() <= 1, "committed: {lists:?}");

    // Merged: every open worktree says so.
    repo.git(&["merge", "--quiet", "--no-ff", "-m", "Merge", "merged"]);
    repo.git(&["push", "--quiet", "origin", "main"]);
    poll_until(&mut rt, |rt, _| {
        keys.iter().all(|key| {
            let state = rt.repo(key).unwrap();
            let list = state.worktrees().unwrap_or_default();
            list.iter()
                .filter(|wt| normalize(&wt.path) == normalize(&merged))
                .any(|wt| state.finished_worktree(&wt.path).is_some())
        })
    });
}
