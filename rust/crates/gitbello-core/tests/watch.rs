//! Watcher behaviour on real temporary repositories. Timing-based: positive
//! cases wait up to a few seconds, negative cases a short quiet period.

use crate::support;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::watch::{RepoWatcher, WatchTarget};
use support::TestRepo;

const DEBOUNCE: Duration = Duration::from_millis(100);
const WAIT: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(800);

struct Harness {
    watcher: RepoWatcher,
    changes: Receiver<(PathBuf, RefreshSet)>,
}

fn watch(repo: &TestRepo, dirs: &[&Path]) -> Harness {
    let backend = Arc::new(CliBackend::new(repo.runner().clone()));
    let (tx, changes) = mpsc::channel();
    let watcher = RepoWatcher::new(backend.clone(), DEBOUNCE, move |repo, set| {
        let _ = tx.send((repo.to_path_buf(), set));
    })
    .expect("create watcher");
    for dir in dirs {
        let paths = backend
            .repo_paths(dir, &CancelToken::new())
            .expect("repo paths");
        watcher
            .watch(&WatchTarget::new(*dir, *dir, &paths))
            .expect("watch");
    }
    // Let the OS watch settle before making changes.
    std::thread::sleep(Duration::from_millis(200));
    Harness { watcher, changes }
}

impl Harness {
    /// Waits until a change for `repo` includes `kind`.
    fn expect(&self, repo: &Path, kind: RefreshKind) -> RefreshSet {
        let deadline = Instant::now() + WAIT;
        let mut seen = Vec::new();
        while let Ok((r, set)) = self
            .changes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if r == repo && set.contains(kind) {
                return set;
            }
            seen.push((r, set));
        }
        panic!("no {kind:?} change for {repo:?}; saw {seen:?}");
    }

    fn expect_quiet(&self) {
        // Drain anything from setup first.
        while self.changes.recv_timeout(Duration::from_millis(50)).is_ok() {}
    }

    fn assert_nothing(&self, what: &str) {
        if let Ok(change) = self.changes.recv_timeout(QUIET) {
            panic!("{what}: unexpected change {change:?}");
        }
    }
}

/// One watcher on a repository and its linked worktree, walked as cases:
/// a working-tree edit asks for status, a branch for refs, a stash for
/// stashes, an edit in the linked worktree for its own status, a new
/// worktree for the main one's worktree list, a merge conflict for the
/// operation state.
#[test]
fn each_change_requests_its_refresh() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let linked = repo.add_worktree("feature/x", "lïnked");
    let h = watch(&repo, &[repo.path(), &linked]);
    h.expect_quiet();

    repo.write("a.txt", "changed\n");
    h.expect(repo.path(), RefreshKind::Status);
    h.expect_quiet();
    repo.branch("feature/new");
    h.expect(repo.path(), RefreshKind::Refs);
    h.expect_quiet();
    repo.stash("a.txt", "dirty\n", "wip");
    h.expect(repo.path(), RefreshKind::Stashes);
    h.expect_quiet();

    // Linked worktrees are watched separately.
    std::fs::write(linked.join("a.txt"), "edited in linked\n").unwrap();
    h.expect(&linked, RefreshKind::Status);
    // A new worktree shows up in the worktree list of the main one.
    h.expect_quiet();
    repo.add_worktree("feature/y", "third");
    h.expect(repo.path(), RefreshKind::Worktrees);
    h.expect_quiet();

    repo.start_conflicting_merge("clash.txt");
    h.expect(repo.path(), RefreshKind::Operation);
}

/// Rewrites `path` every 20 ms until `stop` is set.
fn keep_writing(path: PathBuf, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut n = 0u32;
        while !stop.load(Ordering::Relaxed) {
            let _ = std::fs::write(&path, format!("write {n}\n"));
            n += 1;
            std::thread::sleep(Duration::from_millis(20));
        }
    })
}

/// What the watcher stays quiet about, walked as cases: an ignored file
/// and an object write report nothing; ignored output being written does
/// not hold a branch change back; a tracked file still being written waits
/// for quiet; after unwatch nothing is reported.
#[test]
fn quiet_cases_report_nothing_or_wait() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit(".gitignore", "target/\n", "ignore target");
    b.commit("a.txt", "a\n", "first");
    b.finish();
    std::fs::create_dir_all(repo.path().join("target")).unwrap();
    let h = watch(&repo, &[repo.path()]);
    h.expect_quiet();

    // Ignored files and object writes are skipped.
    repo.write("target/build output.o", "bin");
    h.assert_nothing("ignored file");
    repo.command()
        .args(["hash-object", "-w", "--stdin"])
        .stdin("loose object")
        .run()
        .unwrap();
    h.assert_nothing("object write");

    // Ignored output being written does not hold git changes back.
    let stop = Arc::new(AtomicBool::new(false));
    let writer = keep_writing(repo.path().join("target/out.o"), stop.clone());
    let started = Instant::now();
    repo.branch("feature/new");
    h.expect(repo.path(), RefreshKind::Refs);
    let waited = started.elapsed();
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    assert!(
        waited < Duration::from_secs(2),
        "ignored output: held for {waited:?}"
    );
    h.expect_quiet();

    // A tracked file still being written waits for quiet. Four quiet times
    // (400 ms) used to force a refresh mid-write.
    let stop = Arc::new(AtomicBool::new(false));
    let writer = keep_writing(repo.path().join("a.txt"), stop.clone());
    h.assert_nothing("while a tracked file is being written");
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    h.expect(repo.path(), RefreshKind::Status);
    h.expect_quiet();

    // Unwatch stops reporting.
    h.watcher.unwatch(repo.path());
    repo.write("a.txt", "changed\n");
    h.assert_nothing("after unwatch");
}

#[test]
fn an_untracked_file_written_nonstop_does_not_hold_refreshes() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let h = watch(&repo, &[repo.path()]);
    h.expect_quiet();
    let stop = Arc::new(AtomicBool::new(false));
    let writer = keep_writing(repo.path().join("server.log"), stop.clone());
    let started = Instant::now();
    repo.branch("feature/new");
    h.expect(repo.path(), RefreshKind::Refs);
    h.expect(repo.path(), RefreshKind::Status);
    let waited = started.elapsed();
    let held = h.watcher.held_file(repo.path());
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    assert!(waited < Duration::from_secs(2), "held for {waited:?}");
    assert_eq!(held, None);
}

#[test]
fn a_held_status_lets_git_dir_changes_through_and_names_the_file() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let h = watch(&repo, &[repo.path()]);
    h.expect_quiet();
    let stop = Arc::new(AtomicBool::new(false));
    let writer = keep_writing(repo.path().join("a.txt"), stop.clone());
    // Past four quiet times the burst is held on the tracked file.
    std::thread::sleep(Duration::from_millis(700));
    let held = h.watcher.held_file(repo.path());
    let started = Instant::now();
    repo.branch("feature/new");
    let early = h.expect(repo.path(), RefreshKind::Refs);
    let waited = started.elapsed();
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    assert_eq!(held, Some(PathBuf::from("a.txt")));
    assert!(!early.contains(RefreshKind::Status), "{early:?}");
    assert!(waited < Duration::from_secs(2), "refs held for {waited:?}");
    // Once the file settles, the status follows and the hold ends.
    h.expect(repo.path(), RefreshKind::Status);
    assert_eq!(h.watcher.held_file(repo.path()), None);
}

#[test]
fn tracked_lists_the_paths_the_index_has() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.commit("dir with space/ünï.txt", "u\n", "second");
    repo.write("new.txt", "n\n");
    let backend = CliBackend::new(repo.runner().clone());
    let paths: Vec<PathBuf> = ["a.txt", "dir with space/ünï.txt", "new.txt", "gone/x.txt"]
        .iter()
        .map(PathBuf::from)
        .collect();
    let mut tracked = backend
        .tracked(repo.path(), &paths, &CancelToken::new())
        .expect("tracked");
    tracked.sort();
    assert_eq!(
        tracked,
        [
            PathBuf::from("a.txt"),
            PathBuf::from("dir with space/ünï.txt")
        ]
    );
    // A tracked file deleted from the worktree is still tracked.
    std::fs::remove_file(repo.path().join("a.txt")).unwrap();
    let tracked = backend
        .tracked(repo.path(), &paths[..1], &CancelToken::new())
        .expect("tracked");
    assert_eq!(tracked, [PathBuf::from("a.txt")]);
}
