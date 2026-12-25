//! Watcher behaviour on real temporary repositories. Timing-based: positive
//! cases wait up to a few seconds, negative cases a short quiet period.

use crate::support;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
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
    watch_with(repo, dirs, false)
}

/// Watches `dirs`, worktrees folder by folder or recursively.
fn watch_with(repo: &TestRepo, dirs: &[&Path], per_folder: bool) -> Harness {
    let backend = Arc::new(CliBackend::new(repo.runner().clone()));
    let (tx, changes) = mpsc::channel();
    let watcher =
        RepoWatcher::with_mode(backend.clone(), DEBOUNCE, per_folder, move |repo, set| {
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

    /// Waits until nothing has been reported for a few quiet times: what the
    /// OS still delivers of earlier changes is reported by then.
    fn settle(&self) {
        while self.changes.recv_timeout(DEBOUNCE * 4).is_ok() {}
    }

    fn assert_nothing(&self, what: &str) {
        if let Ok(change) = self.changes.recv_timeout(QUIET) {
            panic!("{what}: unexpected change {change:?}");
        }
    }

    /// Checks that nothing is reported for [`QUIET`] (past four quiet times)
    /// while `writer` keeps writing, and returns the file the status then
    /// waits on. A report after a pause of the writer's own is right: the
    /// check starts over.
    fn held_while(&self, repo: &Path, writer: &Writer) -> PathBuf {
        let deadline = Instant::now() + WAIT * 2;
        let mut since = Instant::now();
        loop {
            if let Ok(change) = self.changes.recv_timeout(Duration::from_millis(20)) {
                assert!(writer.paused(DEBOUNCE), "reported mid-write: {change:?}");
                since = Instant::now();
            }
            if since.elapsed() >= QUIET {
                if let Some(file) = self.watcher.held_file(repo) {
                    return file;
                }
            }
            assert!(Instant::now() < deadline, "the status never waited");
        }
    }
}

/// One watcher on a repository and its linked worktree, walked as cases:
/// a working-tree edit asks for status, a branch for refs, a stash for
/// stashes, an edit in the linked worktree for its own status, a new
/// worktree for the main one's worktree list, a merge conflict for the
/// operation state, and a worktree inside the main one's folder for its own
/// status once the main one closed.
#[test]
fn each_change_requests_its_refresh() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let linked = repo.add_worktree("feature/x", "lïnked");
    let inside = repo.path().join("trees/inside");
    let path = support::path_arg(&inside);
    repo.git(&["worktree", "add", "--quiet", "-b", "inside", &path]);
    let h = watch(&repo, &[repo.path(), &linked, &inside]);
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
    h.settle();

    // The main worktree closes: one inside its folder is still watched.
    h.watcher.unwatch(repo.path());
    h.settle();
    std::fs::write(inside.join("a.txt"), "edited inside\n").unwrap();
    h.expect(&inside, RefreshKind::Status);
}

/// Quitting while the watcher waits for git: the git call is cancelled.
#[test]
fn stopping_ends_the_git_call_it_waits_for() {
    let dir = support::TempDir::new("watch-stop");
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let backend = Arc::new(crate::jobs::FakeBackend::default());
    let watcher = RepoWatcher::with_mode(backend.clone(), DEBOUNCE, true, |_, _| {}).unwrap();
    let paths = backend
        .repo_paths(dir.path(), &CancelToken::new())
        .expect("repo paths");
    watcher
        .watch(&WatchTarget::new(dir.path(), dir.path(), &paths))
        .expect("watch");
    let deadline = Instant::now() + WAIT;
    while backend.ignored_calls.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "never asked git");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(watcher.stop(WAIT), "still waiting for git");
}

/// Rewrites a file every 20 ms until stopped, and measures its own pauses: a
/// busy machine can stall it for longer than a debounce, and a file left alone
/// that long has settled as far as anyone can tell.
struct Writer {
    stop: Arc<AtomicBool>,
    pauses: Arc<Mutex<Pauses>>,
    thread: std::thread::JoinHandle<()>,
}

struct Pauses {
    /// When the last finished write began.
    last: Instant,
    longest: Duration,
}

impl Writer {
    fn start(path: PathBuf) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let pauses = Arc::new(Mutex::new(Pauses {
            last: Instant::now(),
            longest: Duration::ZERO,
        }));
        let (stopped, measured) = (stop.clone(), pauses.clone());
        let thread = std::thread::spawn(move || {
            let mut n = 0u32;
            while !stopped.load(Ordering::Relaxed) {
                let began = Instant::now();
                let _ = std::fs::write(&path, format!("write {n}\n"));
                {
                    // From one write's start to the next one's end: never
                    // less than the file was left alone.
                    let mut pauses = measured.lock().expect("pauses");
                    pauses.longest = pauses.longest.max(pauses.last.elapsed());
                    pauses.last = began;
                }
                n += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Self {
            stop,
            pauses,
            thread,
        }
    }

    /// Whether the file was left alone for `debounce` since the last call.
    fn paused(&self, debounce: Duration) -> bool {
        // File times are up to a clock tick (10 ms on Linux, 16 on Windows)
        // behind.
        let tick = Duration::from_millis(20);
        let mut pauses = self.pauses.lock().expect("pauses");
        let longest = pauses.longest.max(pauses.last.elapsed());
        pauses.longest = Duration::ZERO;
        longest + tick >= debounce
    }

    fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().expect("writer");
    }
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
    let writer = Writer::start(repo.path().join("target/out.o"));
    let started = Instant::now();
    repo.branch("feature/new");
    h.expect(repo.path(), RefreshKind::Refs);
    let waited = started.elapsed();
    writer.stop();
    assert!(
        waited < Duration::from_secs(2),
        "ignored output: held for {waited:?}"
    );
    h.expect_quiet();

    // A tracked file still being written waits for quiet. Four quiet times
    // (400 ms) used to force a refresh mid-write.
    let writer = Writer::start(repo.path().join("a.txt"));
    assert_eq!(h.held_while(repo.path(), &writer), Path::new("a.txt"));
    writer.stop();
    h.expect(repo.path(), RefreshKind::Status);
    h.settle();
    assert_eq!(h.watcher.held_file(repo.path()), None);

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
    let writer = Writer::start(repo.path().join("server.log"));
    let started = Instant::now();
    repo.branch("feature/new");
    h.expect(repo.path(), RefreshKind::Refs);
    h.expect(repo.path(), RefreshKind::Status);
    let waited = started.elapsed();
    let held = h.watcher.held_file(repo.path());
    writer.stop();
    assert!(waited < Duration::from_secs(2), "held for {waited:?}");
    assert_eq!(held, None);
}

#[test]
fn a_held_status_lets_git_dir_changes_through_and_names_the_file() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let h = watch(&repo, &[repo.path()]);
    h.expect_quiet();
    let writer = Writer::start(repo.path().join("a.txt"));
    // Past four quiet times the burst is held on the tracked file.
    let held = h.held_while(repo.path(), &writer);
    let started = Instant::now();
    repo.branch("feature/new");
    let early = h.expect(repo.path(), RefreshKind::Refs);
    let waited = started.elapsed();
    let paused = writer.paused(DEBOUNCE);
    writer.stop();
    assert_eq!(held, Path::new("a.txt"));
    assert!(
        !early.contains(RefreshKind::Status) || paused,
        "a status mid-write: {early:?}"
    );
    assert!(waited < Duration::from_secs(2), "refs held for {waited:?}");
    // Once the file settles, the status follows and the hold ends.
    h.expect(repo.path(), RefreshKind::Status);
    h.settle();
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

/// Watching folder by folder (Linux's way, run here on every platform): the
/// folders git ignores get no watch, a new folder is watched before its
/// burst is reported (so a file written in it next is seen), and a burst
/// big enough to overflow the OS's event buffer asks for every refresh.
#[test]
fn folder_by_folder_skips_ignored_folders_and_follows_new_ones() {
    let repo = TestRepo::init();
    repo.commit(".gitignore", "target/\n*.tmp\n", "ignore");
    repo.write("src/deep/a.rs", "a\n");
    repo.write("target/debug/build/x.o", "x");
    let h = watch_with(&repo, &[repo.path()], true);
    let root = std::fs::canonicalize(repo.path()).unwrap();
    let folders = |extra: &[&str]| {
        let mut want: Vec<PathBuf> = ["", "src", "src/deep"]
            .iter()
            .chain(extra)
            .map(|dir| {
                if dir.is_empty() {
                    root.clone()
                } else {
                    root.join(dir)
                }
            })
            .collect();
        want.sort();
        want
    };
    let deadline = Instant::now() + WAIT;
    while h.watcher.watched_folders(repo.path()) != folders(&[]) {
        assert!(
            Instant::now() < deadline,
            "watched {:?}",
            h.watcher.watched_folders(repo.path())
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    h.expect_quiet();

    repo.write("src/deep/a.rs", "edited\n");
    h.expect(repo.path(), RefreshKind::Status);
    h.expect_quiet();

    // A new folder with one inside: both watched once the burst reports.
    std::fs::create_dir_all(root.join("new/inner")).unwrap();
    h.expect(repo.path(), RefreshKind::Status);
    assert_eq!(
        h.watcher.watched_folders(repo.path()),
        folders(&["new", "new/inner"])
    );
    h.expect_quiet();
    repo.write("new/inner/b.rs", "b\n");
    h.expect(repo.path(), RefreshKind::Status);
    // The new file's folder reports itself changed too, a burst later.
    std::thread::sleep(QUIET);
    h.expect_quiet();

    // Ignored files alone ask for nothing (at the root: on Windows a new file
    // also reports its folder as changed), unless there are enough of them to
    // overflow the buffer: then everything is refreshed.
    repo.write("a.tmp", "x");
    h.assert_nothing("an ignored file");
    for n in 0..1200 {
        std::fs::write(root.join(format!("src/deep/{n}.tmp")), "x").unwrap();
    }
    h.expect(repo.path(), RefreshKind::Stashes);
}
