//! Fetch, pull, push and auto-fetch through the runtime, against a
//! local bare remote that a second checkout pushes to.

use crate::support;

use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gitbello_core::config::Config;
use gitbello_core::git::GitErrorKind;
use gitbello_core::metered::Metered;
use gitbello_core::ops::{PullMode, UpstreamRewrite, AUTO_FETCH_JOB_LABEL};
use gitbello_core::runtime::{JobState, Runtime, RuntimeEvent, METERED_CHECK_JOB_LABEL};
use support::rt::{finish, open, poll_until, settle, succeed, WAIT};
use support::TestRepo;

/// `main` pushed to a bare `origin`, plus a second clone of it.
fn shared() -> (TestRepo, std::path::PathBuf) {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let remote = repo.add_remote();
    let other = repo.clone_remote(&remote, "other clöne");
    (repo, other)
}

fn tracking(rt: &Runtime, key: &std::path::Path) -> (u32, u32) {
    let status = rt.repo(key).and_then(|s| s.status()).expect("status");
    (status.ahead, status.behind)
}

/// Waits until HEAD's info (which says whether the branch was rewritten)
/// matches HEAD again, then returns the rewrite state.
fn rewrite_after_settle(
    rt: &mut Runtime,
    key: &std::path::Path,
    want: Option<UpstreamRewrite>,
) -> Option<UpstreamRewrite> {
    settle(rt, key);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .expect("open repo")
            .history_tracking()
            .is_some()
            && rt.repo(key).expect("open repo").upstream_rewrite() == want
    });
    rt.repo(key).expect("open repo").upstream_rewrite()
}

/// Commits `file` in checkout `dir` on branch `branch` as `email` and pushes it.
fn push_as(repo: &TestRepo, dir: &std::path::Path, branch: &str, email: &str, file: &str) {
    let run = |args: &[&str]| {
        repo.command_in(dir)
            .env("GIT_AUTHOR_EMAIL", email)
            .args(args)
            .run()
            .unwrap_or_else(|err| panic!("git {args:?}: {err}"))
    };
    run(&["fetch", "--quiet", "origin"]);
    run(&["switch", "--quiet", branch]);
    run(&["pull", "--quiet", "--ff-only"]);
    fs::write(dir.join(file), "theirs\n").expect("write file");
    run(&["add", "--", file]);
    run(&["commit", "--quiet", "-m", "teammate"]);
    run(&["push", "--quiet", "origin", branch]);
}

#[test]
fn fetches_pulls_and_pushes_the_default_branch() {
    let (repo, other) = shared();
    repo.push_from(&other, "b.txt", "b\n", "from the other clone");
    let (mut rt, key) = open(&repo);
    assert_eq!(tracking(&rt, &key), (0, 0));
    assert!(rt.repo(&key).unwrap().can_fetch());
    assert_eq!(rt.repo(&key).unwrap().remotes(), ["origin"]);

    // Fetch reports behind; a second fetch joins the running one.
    let job = rt.fetch(&key);
    assert_eq!(rt.fetch(&key), job, "a second fetch joins the running one");
    assert!(rt.repo(&key).unwrap().is_fetching());
    succeed(&mut rt, &key, job);
    assert!(!rt.repo(&key).unwrap().is_fetching());
    assert_eq!(tracking(&rt, &key), (0, 1), "fetch");

    // Pull fast-forwards; local changes survive it (autostash).
    repo.write("a.txt", "local edit\n");
    assert!(rt.repo(&key).unwrap().can_pull());
    let job = rt.pull(&key, None);
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (0, 0), "pull");
    assert_eq!(
        fs::read_to_string(repo.path().join("b.txt")).unwrap(),
        "b\n"
    );
    assert_eq!(
        fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "local edit\n",
        "pull: autostash"
    );
    repo.git(&["checkout", "--quiet", "--", "a.txt"]);

    // Several merge refs: a bare `git pull --ff-only` fails with "Cannot
    // fast-forward to multiple branches", so the pull names the upstream.
    repo.push_from(&other, "c.txt", "c\n", "again from the other clone");
    repo.git(&["push", "--quiet", "origin", "main:extra"]);
    repo.git(&["config", "--add", "branch.main.merge", "refs/heads/extra"]);
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (0, 1), "several merge refs");
    let job = rt.pull(&key, Some(PullMode::FastForwardOnly));
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (0, 0), "several merge refs");
    assert_eq!(
        fs::read_to_string(repo.path().join("c.txt")).unwrap(),
        "c\n",
        "several merge refs"
    );
    repo.git(&["config", "--unset", "branch.main.merge", "refs/heads/extra"]);

    // Diverged: ff-only refuses, then a rebase pull.
    repo.push_from(&other, "d.txt", "d\n", "theirs");
    repo.commit("e.txt", "e\n", "ours");
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (1, 1), "diverged");
    let job = rt.pull(&key, Some(PullMode::FastForwardOnly));
    let err = finish(&mut rt, &key, job).expect("ff-only cannot pull diverged branches");
    assert_eq!(err.kind, GitErrorKind::Diverged, "diverged: {err}");
    let job = rt.pull(&key, Some(PullMode::Rebase));
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (1, 0), "rebased");
    let parents = repo.git(&["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split(' ').count(), 2, "rebased: no merge commit");

    // A merge pull from a fresh divergence makes a merge commit.
    repo.push_from(&other, "f.txt", "f\n", "theirs again");
    repo.commit("g.txt", "g\n", "ours again");
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    let job = rt.pull(&key, Some(PullMode::Merge));
    succeed(&mut rt, &key, job);
    let parents = repo.git(&["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split(' ').count(), 3, "a merge commit");
    assert_eq!(tracking(&rt, &key).1, 0, "merged");

    // Push updates the upstream.
    settle(&mut rt, &key);
    assert!(rt.repo(&key).unwrap().can_push(), "push");
    let job = rt.push(&key, None);
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (0, 0), "push");
    assert_eq!(
        repo.git(&["rev-parse", "refs/remotes/origin/main"]),
        repo.head(),
        "push"
    );

    // Rewriting the pushed default branch is a shared rewrite.
    repo.git(&["commit", "--amend", "--quiet", "-m", "merged, amended"]);
    let shared_rewrite = Some(UpstreamRewrite { shared: true });
    assert_eq!(
        rewrite_after_settle(&mut rt, &key, shared_rewrite),
        shared_rewrite,
        "default branch rewritten"
    );
    repo.git(&["reset", "--quiet", "--hard", "origin/main"]);

    // A branch without upstream is pushed under its own name and tracks it.
    repo.git(&["switch", "--quiet", "-c", "topic"]);
    repo.commit("t.txt", "t\n", "topic work");
    settle(&mut rt, &key);
    assert_eq!(rt.repo(&key).unwrap().upstream_of("topic"), None);
    let job = rt.push(&key, None);
    succeed(&mut rt, &key, job);
    assert_eq!(
        rt.repo(&key).unwrap().upstream_of("topic"),
        Some(("origin".to_owned(), "topic".to_owned())),
        "new branch pushed"
    );

    // Someone else pushed to main: our push is rejected as non-fast-forward.
    repo.git(&["switch", "--quiet", "main"]);
    repo.push_from(&other, "x.txt", "x\n", "theirs");
    repo.commit("y.txt", "y\n", "ours");
    settle(&mut rt, &key);
    let job = rt.push(&key, None);
    let err = finish(&mut rt, &key, job).expect("rejected");
    assert_eq!(err.kind, GitErrorKind::NonFastForward, "rejected: {err}");
}

#[test]
fn a_rewrite_is_an_own_commit_replaced_on_a_pushed_branch() {
    let (repo, other) = shared();
    let (mut rt, key) = open(&repo);
    // Starts branch `name` from main with a commit of its own and pushes it.
    let start = |rt: &mut Runtime, name: &str| {
        repo.git(&["switch", "--quiet", "-c", name, "main"]);
        repo.commit(&format!("{name}.txt"), "t\n", &format!("{name} work"));
        settle(rt, &key);
        let job = rt.push(&key, None);
        succeed(rt, &key, job);
    };

    // Amending a pushed commit is a rewrite, force-pushed with a lease
    // pinned to what was pushed.
    start(&mut rt, "topic");
    assert_eq!(rt.repo(&key).unwrap().upstream_rewrite(), None, "amend");
    repo.git(&["commit", "--amend", "--quiet", "-m", "topic work, amended"]);
    let own = Some(UpstreamRewrite { shared: false });
    assert_eq!(rewrite_after_settle(&mut rt, &key, own), own, "amend");
    assert_eq!(tracking(&rt, &key), (1, 1), "amend");
    let pushed = repo.git(&["rev-parse", "refs/remotes/origin/topic"]);
    let lease = rt.repo(&key).unwrap().push_lease().expect("a lease");
    assert_eq!(lease, pushed, "amend: the lease");
    let job = rt.push(&key, Some(&lease));
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (0, 0), "amend: force-pushed");
    assert_eq!(
        repo.git(&["rev-parse", "refs/remotes/origin/topic"]),
        repo.head()
    );

    // Rewritten again, but a teammate pushed on top before our (background)
    // fetch: no longer a rewrite of ours, and the lease read before the
    // fetch refuses the push although origin/topic is now current.
    repo.git(&[
        "commit",
        "--amend",
        "--quiet",
        "-m",
        "topic work, amended twice",
    ]);
    assert_eq!(rewrite_after_settle(&mut rt, &key, own), own, "amend twice");
    let lease = rt.repo(&key).unwrap().push_lease().expect("a lease");
    push_as(&repo, &other, "topic", "bob@example.com", "b.txt");
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        rewrite_after_settle(&mut rt, &key, None),
        None,
        "teammate on top"
    );
    let theirs = repo.git(&["rev-parse", "refs/remotes/origin/topic"]);
    assert_ne!(theirs, lease);
    let job = rt.push(&key, Some(&lease));
    assert!(
        finish(&mut rt, &key, job).is_some(),
        "the stale lease refuses"
    );
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        repo.git(&["rev-parse", "refs/remotes/origin/topic"]),
        theirs,
        "nothing forced"
    );

    // A teammate's commit dropped locally is not a rewrite: it was on this
    // branch (its reflog) but is not ours.
    start(&mut rt, "dropped");
    push_as(&repo, &other, "dropped", "bob@example.com", "b.txt");
    let job = rt.pull(&key, None);
    succeed(&mut rt, &key, job);
    repo.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    repo.commit("c.txt", "c\n", "ours instead");
    assert_eq!(
        rewrite_after_settle(&mut rt, &key, None),
        None,
        "teammate's commit dropped"
    );
    assert_eq!(tracking(&rt, &key), (1, 1), "teammate's commit dropped");

    // Your own push from another clone is not a rewrite: yours, but this
    // branch never pointed at it: a real divergence.
    start(&mut rt, "mine");
    push_as(&repo, &other, "mine", "ada@example.com", "b.txt");
    repo.commit("c.txt", "c\n", "here");
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(tracking(&rt, &key), (1, 1), "own push elsewhere");
    assert_eq!(
        rewrite_after_settle(&mut rt, &key, None),
        None,
        "own push elsewhere"
    );
}

#[test]
fn auto_fetch_runs_on_its_interval_and_reports_failures_once() {
    let (repo, other) = shared();
    repo.push_from(&other, "b.txt", "b\n", "theirs");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    rt.set_metered_probe(|| Metered::No);
    rt.set_auto_fetch_interval(Some(Duration::from_millis(200)));
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.status())
            .is_some_and(|s| s.behind == 1)
    });

    // Break the remote: the failure is reported once, not every interval.
    let url = repo.git(&["remote", "get-url", "origin"]);
    repo.git(&["remote", "set-url", "origin", "../no such remote.git"]);
    let failures = |events: &[RuntimeEvent]| {
        events
            .iter()
            .filter(|e| {
                matches!(e, RuntimeEvent::Job { label, state: JobState::Finished(Some(_)), .. }
                    if label == AUTO_FETCH_JOB_LABEL)
            })
            .count()
    };
    let started = |events: &[RuntimeEvent]| {
        events
            .iter()
            .filter(|e| {
                matches!(e, RuntimeEvent::Job { label, state: JobState::Started, .. }
                    if label == AUTO_FETCH_JOB_LABEL)
            })
            .count()
    };
    let events = poll_until(&mut rt, |_, ev| started(ev) >= 3);
    assert_eq!(failures(&events), 1, "{events:#?}");
    assert_eq!(rt.repo(&key).unwrap().unreachable_host(), None, "not found");

    // A host that does not resolve: never reported, the repository is
    // marked unreachable instead (once).
    let reach = |events: &[RuntimeEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, RuntimeEvent::RemoteReach { repo } if *repo == key))
            .count()
    };
    repo.git(&[
        "remote",
        "set-url",
        "origin",
        "https://gitbello.invalid/x.git",
    ]);
    let events = poll_until(&mut rt, |_, ev| started(ev) >= 3);
    assert_eq!(failures(&events), 0, "offline: {events:#?}");
    assert_eq!(reach(&events), 1, "offline");
    let host = rt.repo(&key).unwrap().unreachable_host().map(str::to_owned);
    assert_eq!(host.as_deref(), Some("gitbello.invalid"));

    // A fetch the user starts says so (auto-fetch off, so no auto-fetch
    // is running for it to replace).
    rt.set_auto_fetch_interval(None);
    poll_until(&mut rt, |rt, _| !rt.repo(&key).unwrap().is_fetching());
    let job = rt.fetch(&key);
    let err = finish(&mut rt, &key, job).expect("offline");
    assert_eq!(err.kind, GitErrorKind::Offline, "{err}");
    assert_eq!(err.remote_host().as_deref(), Some("gitbello.invalid"));

    // Reaching the remote again clears it.
    repo.git(&["remote", "set-url", "origin", &url]);
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        rt.repo(&key).unwrap().unreachable_host(),
        None,
        "reached again"
    );
}

/// When each auto-fetch of `events` started, as the poll loop saw it.
fn auto_fetch_starts(
    rt: &mut Runtime,
    window: Duration,
    mut done: impl FnMut(&[Instant]) -> bool,
) -> Vec<Instant> {
    let deadline = Instant::now() + window;
    let mut starts = Vec::new();
    while Instant::now() < deadline && !done(&starts) {
        for event in rt.poll() {
            if matches!(&event, RuntimeEvent::Job { label, state: JobState::Started, .. }
                if label == AUTO_FETCH_JOB_LABEL)
            {
                starts.push(Instant::now());
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    starts
}

/// Quitting does not wait for a read that cannot be cancelled.
#[test]
fn shutting_down_leaves_a_stuck_read_behind() {
    let (repo, _other) = shared();
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let asked = Arc::new(AtomicBool::new(false));
    rt.set_metered_probe({
        let asked = Arc::clone(&asked);
        move || {
            asked.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(20));
            Metered::No
        }
    });
    rt.set_auto_fetch_interval(Some(Duration::from_millis(50)));
    rt.open(repo.path());
    poll_until(&mut rt, |_, _| asked.load(Ordering::SeqCst));
    let started = Instant::now();
    rt.shut_down();
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn auto_fetch_waits_while_the_connection_is_metered() {
    let (repo, _other) = shared();
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let metered = Arc::new(AtomicBool::new(true));
    let asks = Arc::new(AtomicUsize::new(0));
    rt.set_metered_probe({
        let (metered, asks) = (Arc::clone(&metered), Arc::clone(&asks));
        move || {
            asks.fetch_add(1, Ordering::SeqCst);
            if metered.load(Ordering::SeqCst) {
                Metered::Yes
            } else {
                Metered::No
            }
        }
    });
    rt.set_auto_fetch_interval(Some(Duration::from_millis(150)));
    let key = rt.open(repo.path());
    let events = poll_until(&mut rt, |_, ev| {
        ev.contains(&RuntimeEvent::AutoFetchPaused { paused: true })
    });
    assert!(rt.auto_fetch_paused());
    // It asks again each interval, and never fetches meanwhile.
    let starts = auto_fetch_starts(&mut rt, Duration::from_millis(800), |_| false);
    assert!(starts.is_empty(), "fetched on a metered connection");
    assert!(
        asks.load(Ordering::SeqCst) >= 3,
        "rechecks: {}",
        asks.load(Ordering::SeqCst)
    );
    assert!(
        !events.iter().any(
            |e| matches!(e, RuntimeEvent::Job { label, .. } if label == METERED_CHECK_JOB_LABEL)
        ),
        "the check is no repository job"
    );

    // Off the hotspot: the next recheck fetches.
    metered.store(false, Ordering::SeqCst);
    let events = poll_until(&mut rt, |_, ev| {
        ev.iter().any(|e| {
            matches!(e, RuntimeEvent::Job { label, state: JobState::Started, .. }
            if label == AUTO_FETCH_JOB_LABEL)
        })
    });
    assert!(events.contains(&RuntimeEvent::AutoFetchPaused { paused: false }));
    assert!(!rt.auto_fetch_paused());
    poll_until(&mut rt, |rt, _| !rt.repo(&key).unwrap().is_fetching());

    // Metered again, with auto-fetch on metered connections turned on.
    metered.store(true, Ordering::SeqCst);
    rt.config_mut().auto_fetch_on_metered = true;
    let before = asks.load(Ordering::SeqCst);
    let starts = auto_fetch_starts(&mut rt, WAIT, |s| !s.is_empty());
    assert!(
        !starts.is_empty(),
        "fetches on a metered connection when told to"
    );
    assert_eq!(asks.load(Ordering::SeqCst), before, "nothing to ask");
    assert!(!rt.auto_fetch_paused());

    // A manual fetch never asks.
    rt.config_mut().auto_fetch_on_metered = false;
    rt.set_auto_fetch_interval(Some(Duration::from_secs(3600)));
    poll_until(&mut rt, |rt, _| !rt.repo(&key).unwrap().is_fetching());
    let before = asks.load(Ordering::SeqCst);
    let job = rt.fetch(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(asks.load(Ordering::SeqCst), before);
}

#[test]
fn auto_fetch_runs_once_per_repository_across_its_worktrees() {
    let (repo, _other) = shared();
    let worktree = repo.add_worktree("topic", "wörktree");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    rt.set_metered_probe(|| Metered::No);
    let interval = Duration::from_millis(400);
    rt.set_auto_fetch_interval(Some(interval));
    let main = rt.open(repo.path());
    let other = rt.open(&worktree);
    poll_until(&mut rt, |rt, _| {
        [&main, &other]
            .iter()
            .all(|k| rt.repo(k).is_some_and(|s| s.can_fetch()))
    });
    // One fetch moves every worktree's remote-tracking refs, so the next
    // waits a whole interval, whichever worktree runs it.
    // Each cycle is a fetch and an interval: under load four take longer than
    // WAIT, so this waits up to a minute (it ends at the fourth start).
    let starts = auto_fetch_starts(&mut rt, Duration::from_secs(60), |s| s.len() >= 4);
    assert!(starts.len() >= 4, "auto-fetches: {}", starts.len());
    for pair in starts.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap >= interval * 4 / 5, "fetched again after {gap:?}");
    }
}
