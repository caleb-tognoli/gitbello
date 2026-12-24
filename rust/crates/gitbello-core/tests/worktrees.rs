//! Worktrees through the runtime: add, lock, remove and prune,
//! creating worktrees (bases, fetch fallback, free folders, rollback, setup
//! and undo), a shelf restored in a new worktree and its undo, the cleanup
//! flow, missing folders and badges across open worktrees.
//!
//! Tests that build the same repository walk their cases in one test, each
//! case under a comment naming it and in its assert messages.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gitbello_core::config::{Config, DEFAULT_WORKTREE_TEMPLATE};
use gitbello_core::git::{GitError, GitErrorKind};
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::ops::{NewWorktree, WorktreeOp, WorktreeStart};
use gitbello_core::repo::Operation;
use gitbello_core::runtime::{
    normalize, CreatedWorktree, JobState, Runtime, RuntimeEvent, WorktreeRemoval, FETCH_TIMEOUT,
};
use gitbello_core::worktree_setup::WorktreeSetup;
use gitbello_core::worktrees::{worktree_path, CleanupReason};
use support::rt::{finish, ok, open, outcome, poll_until, settle};
use support::TestRepo;

fn worktree_paths(rt: &Runtime, key: &Path) -> Vec<PathBuf> {
    rt.repo(key)
        .and_then(|s| s.worktrees())
        .map(|list| list.iter().map(|wt| wt.path.clone()).collect())
        .unwrap_or_default()
}

/// git reports resolved paths (`/private/var` on macOS, long names on
/// Windows), so compare normalized ones.
fn listed(rt: &Runtime, key: &Path, path: &Path) -> bool {
    worktree_paths(rt, key)
        .iter()
        .any(|p| normalize(p) == normalize(path))
}

/// Waits until the worktree list (refreshed by worktree jobs) is current.
fn settle_worktrees(rt: &mut Runtime, key: &Path) {
    rt.refresh(key, RefreshSet::EMPTY.with(RefreshKind::Worktrees));
    settle(rt, key);
}

#[test]
fn adds_locks_removes_and_prunes_worktrees() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "first");
    b.branch("existing");
    b.finish();
    let (mut rt, key) = open(&repo);

    // Add: an existing branch and a new one.
    let existing = repo.sibling("existing wörktree");
    let add = WorktreeOp::Add {
        path: existing.clone(),
        branch: "existing".into(),
        start: None,
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, add));
    let fresh = repo.sibling("fresh");
    let add_new = WorktreeOp::Add {
        path: fresh.clone(),
        branch: "fresh".into(),
        start: Some("main".into()),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, add_new));
    settle_worktrees(&mut rt, &key);
    assert!(listed(&rt, &key, &existing) && listed(&rt, &key, &fresh));
    let state = rt.repo(&key).unwrap();
    assert!(state.branch("fresh").unwrap().worktree.is_some());
    assert_eq!(state.branch("fresh").unwrap().upstream, None, "no tracking");

    // Lock and unlock.
    let lock = WorktreeOp::Lock {
        path: existing.clone(),
        reason: "on a usb disk".into(),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, lock));
    let locked = |rt: &Runtime| {
        rt.repo(&key)
            .unwrap()
            .worktrees()
            .unwrap()
            .iter()
            .find(|wt| normalize(&wt.path) == normalize(&existing))
            .and_then(|wt| wt.locked.clone())
    };
    settle_worktrees(&mut rt, &key);
    assert_eq!(locked(&rt).as_deref(), Some("on a usb disk"));
    let unlock = WorktreeOp::Unlock {
        path: existing.clone(),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, unlock));
    settle_worktrees(&mut rt, &key);
    assert_eq!(locked(&rt), None);

    // Remove: a worktree with changes is only removed by force.
    fs::write(fresh.join("a.txt"), "edited\n").unwrap();
    let remove = |force| WorktreeOp::Remove {
        path: fresh.clone(),
        force,
    };
    let err = outcome(&mut rt, &key, |rt| rt.worktree_op(&key, remove(false))).expect("dirty");
    assert!(err.stderr.contains("modified or untracked"), "{err}");
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, remove(true)));
    assert!(!fresh.exists());

    // Prune: a deleted folder shows as prunable until pruned.
    fs::remove_dir_all(&existing).unwrap();
    settle_worktrees(&mut rt, &key);
    let prunable = rt
        .repo(&key)
        .unwrap()
        .worktrees()
        .unwrap()
        .iter()
        .filter(|wt| wt.prunable.is_some())
        .count();
    assert_eq!(prunable, 1, "the deleted one is prunable");
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, WorktreeOp::Prune));
    settle_worktrees(&mut rt, &key);
    assert_eq!(worktree_paths(&rt, &key).len(), 1);

    #[cfg(windows)]
    {
        // In use: a program running from a worktree stops its removal.
        let linked = repo.add_worktree("linked", "in üse");
        settle_worktrees(&mut rt, &key);
        let mut child = support::run_from(&linked);
        let remove = || WorktreeOp::Remove {
            path: linked.clone(),
            force: true,
        };
        let err = outcome(&mut rt, &key, |rt| rt.worktree_op(&key, remove())).expect("in use");
        assert_eq!(err.kind, GitErrorKind::InUse, "in use: {err}");
        assert!(
            err.stderr
                .starts_with(&format!("error: held.exe (PID {})", child.id())),
            "in use: {err}"
        );
        settle_worktrees(&mut rt, &key);
        assert!(listed(&rt, &key, &linked), "in use: still a worktree");
        assert!(linked.join("a.txt").is_file(), "in use: nothing deleted");
        child.kill().unwrap();
        child.wait().unwrap();
        ok(&mut rt, &key, |rt| rt.worktree_op(&key, remove()));
        assert!(!linked.exists(), "in use: removed once the program ends");
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Folder left: a file open without sharing, as some editors do: git
        // deletes the files before it, unregisters the worktree, and leaves
        // the rest; removing again deletes it.
        let linked = repo.add_worktree("held", "held");
        settle_worktrees(&mut rt, &key);
        fs::create_dir_all(linked.join("sub")).unwrap();
        fs::write(linked.join("sub").join("held.txt"), "x\n").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(linked.join("sub").join("held.txt"))
            .unwrap();
        let remove = || WorktreeOp::Remove {
            path: linked.clone(),
            force: true,
        };
        let err = outcome(&mut rt, &key, |rt| rt.worktree_op(&key, remove())).expect("left");
        assert_eq!(err.kind, GitErrorKind::FolderLeft, "folder left: {err}");
        assert!(
            err.stderr.contains("failed to delete"),
            "folder left: git's error too: {err}"
        );
        settle_worktrees(&mut rt, &key);
        assert!(!listed(&rt, &key, &linked), "folder left: unregistered");
        assert!(linked.join("sub").join("held.txt").exists());
        drop(held);
        ok(&mut rt, &key, |rt| rt.worktree_op(&key, remove()));
        assert!(!linked.exists(), "folder left: the rest is deleted");
        // Without a leftover to finish, an unknown folder is git's to refuse.
        fs::create_dir_all(&linked).unwrap();
        let err = outcome(&mut rt, &key, |rt| rt.worktree_op(&key, remove())).expect("unknown");
        assert!(
            err.stderr.contains("is not a working tree"),
            "folder left: {err}"
        );
        assert!(linked.exists());
    }
}

/// Starts a create and runs it to the end: its job and error, if any.
fn create(
    rt: &mut Runtime,
    key: &Path,
    branch: &str,
    start: WorktreeStart,
    path: &Path,
) -> (u64, Option<GitError>) {
    let request = NewWorktree {
        branch: branch.into(),
        start,
        path: path.to_path_buf(),
    };
    let job = rt.create_worktree(key, request).expect("the create starts");
    let error = finish(rt, key, Some(job));
    settle_worktrees(rt, key);
    (job, error)
}

/// What create `job` made; it must have succeeded.
fn created(rt: &Runtime, key: &Path, job: u64) -> CreatedWorktree {
    rt.repo(key)
        .expect("open")
        .created_worktree(job)
        .expect("created")
        .clone()
}

fn new_branch(base: &str) -> WorktreeStart {
    WorktreeStart::NewBranch { base: base.into() }
}

fn rev(repo: &TestRepo, dir: &Path, name: &str) -> String {
    repo.command_in(dir)
        .args(["rev-parse", name])
        .run()
        .expect("rev-parse")
        .stdout_text()
        .trim()
        .to_owned()
}

#[test]
fn creates_from_local_starts_rolls_back_and_undoes() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    let first = b.commit("a.txt", "a\n", "first");
    b.tag("v1");
    b.commit("a.txt", "b\n", "second");
    b.branch("existing");
    let built = b.finish();
    let first = built.oid(first);
    let (mut rt, key) = open(&repo);

    // From a tag, then from an abbreviated commit.
    let tagged = repo.sibling("from tag");
    let (job, error) = create(&mut rt, &key, "hotfix", new_branch("v1"), &tagged);
    assert!(error.is_none(), "from a tag: {error:?}");
    assert_eq!(created(&rt, &key, job).tip, first, "from a tag");
    assert_eq!(fs::read_to_string(tagged.join("a.txt")).unwrap(), "a\n");
    let at_commit = repo.sibling("from cömmit");
    let (job, error) = create(&mut rt, &key, "old", new_branch(&first[..10]), &at_commit);
    assert!(error.is_none(), "from a commit: {error:?}");
    assert_eq!(created(&rt, &key, job).tip, first, "from a commit");

    // A taken folder gets a number.
    let wanted = repo.sibling("occupied");
    fs::create_dir_all(&wanted).unwrap();
    fs::write(wanted.join("keep.txt"), "mine\n").unwrap();
    let (job, error) = create(&mut rt, &key, "task", new_branch("main"), &wanted);
    assert!(error.is_none(), "taken folder: {error:?}");
    let numbered = repo.sibling("occupied-2");
    assert_eq!(created(&rt, &key, job).path, numbered, "taken folder");
    assert!(listed(&rt, &key, &numbered), "taken folder");
    assert_eq!(
        fs::read_to_string(wanted.join("keep.txt")).unwrap(),
        "mine\n",
        "taken folder: its file is kept"
    );

    // Rollback: git creates the branch, then cannot make the folder under a
    // file.
    let count = worktree_paths(&rt, &key).len();
    let file = repo.sibling("a file");
    fs::write(&file, "x\n").unwrap();
    let doomed = file.join("sub");
    let (_, error) = create(&mut rt, &key, "doomed", new_branch("main"), &doomed);
    assert!(error.is_some(), "rollback");
    assert!(
        rt.repo(&key).unwrap().branch("doomed").is_none(),
        "rollback: branch rolled back"
    );
    assert_eq!(worktree_paths(&rt, &key).len(), count, "rollback");
    assert_eq!(fs::read_to_string(&file).unwrap(), "x\n");

    // Undo deletes what the create made, untracked files included.
    let path = repo.sibling("undone");
    let (_, error) = create(&mut rt, &key, "undone", new_branch("main"), &path);
    assert!(error.is_none(), "undo: {error:?}");
    fs::write(path.join("new.txt"), "untracked\n").unwrap();
    assert!(rt.repo(&key).unwrap().can_undo_create(&path));
    ok(&mut rt, &key, |rt| rt.undo_new_worktree(&key, &path));
    settle_worktrees(&mut rt, &key);
    assert!(!path.exists() && !listed(&rt, &key, &path), "undo");
    assert!(rt.repo(&key).unwrap().branch("undone").is_none(), "undo");
    assert!(!rt.repo(&key).unwrap().can_undo_create(&path), "undo");

    // Undo of an existing branch's worktree: the branch stays.
    let existing = repo.sibling("existing");
    let (_, error) = create(
        &mut rt,
        &key,
        "existing",
        WorktreeStart::Existing,
        &existing,
    );
    assert!(error.is_none(), "undo existing: {error:?}");
    ok(&mut rt, &key, |rt| rt.undo_new_worktree(&key, &existing));
    assert!(!existing.exists(), "undo existing");
    assert!(
        rt.repo(&key).unwrap().branch("existing").is_some(),
        "undo existing: the branch stays"
    );

    // Undo refuses once there are edits in the worktree...
    let edited = repo.sibling("edited");
    let (_, error) = create(&mut rt, &key, "edited", new_branch("main"), &edited);
    assert!(error.is_none(), "undo refused: {error:?}");
    fs::write(edited.join("a.txt"), "changed\n").unwrap();
    let error = outcome(&mut rt, &key, |rt| rt.undo_new_worktree(&key, &edited)).expect("refused");
    assert_eq!(
        error.kind,
        GitErrorKind::LocalChanges,
        "undo refused: {error}"
    );
    assert!(edited.join("a.txt").is_file());

    // ... or commits.
    let committed = repo.sibling("committed");
    let (_, error) = create(&mut rt, &key, "committed", new_branch("main"), &committed);
    assert!(error.is_none(), "undo refused, commits: {error:?}");
    repo.command_in(&committed)
        .args(["commit", "--quiet", "--allow-empty", "-m", "work"])
        .run()
        .unwrap();
    let undo = |rt: &mut Runtime| rt.undo_new_worktree(&key, &committed);
    let error = outcome(&mut rt, &key, undo).expect("refused");
    assert!(
        error.stderr.contains("new commits"),
        "undo refused, commits: {error}"
    );
    settle_worktrees(&mut rt, &key);
    assert!(listed(&rt, &key, &committed), "undo refused, commits");
    assert!(rt.repo(&key).unwrap().branch("committed").is_some());
}

#[test]
fn creates_from_the_remote_fetched_or_last_fetched() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "first");
    b.branch("existing");
    b.finish();
    let remote = repo.add_remote();
    let other = repo.clone_remote(&remote, "other");
    repo.push_from(&other, "b.txt", "b\n", "newer on the remote");
    let upstream_tip = rev(&repo, &other, "HEAD");
    let (mut rt, key) = open(&repo);

    // Fetches the base first, under the default folder template.
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.default_base().as_deref(), Some("origin/main"));
    let main = state.main_worktree().unwrap().to_path_buf();
    let path = worktree_path(DEFAULT_WORKTREE_TEMPLATE, &main, "feature/new task");
    assert_eq!(path, main.join(".worktrees").join("feature-new-task"));
    let base = new_branch("origin/main");
    let (job, error) = create(&mut rt, &key, "feature/new-task", base, &path);
    assert!(error.is_none(), "fetched base: {error:?}");
    assert!(listed(&rt, &key, &path), "fetched base");
    assert!(
        path.join("b.txt").is_file(),
        "fetched base: started from the fetched base"
    );
    let made = created(&rt, &key, job);
    assert_eq!(made.path, path);
    assert!(made.created_branch);
    assert_eq!(made.tip, upstream_tip, "fetched base");
    assert_eq!(made.stale, None, "fetched base: fetched");
    let branch = rt
        .repo(&key)
        .unwrap()
        .branch("feature/new-task")
        .unwrap()
        .clone();
    assert_eq!(branch.target, upstream_tip);
    assert_eq!(branch.upstream, None, "the new branch does not track main");
    let exclude = main.join(".git/info/exclude");
    assert!(fs::read_to_string(&exclude)
        .unwrap()
        .ends_with("/.worktrees/\n"));
    assert!(repo.git(&["status", "--porcelain"]).is_empty());
    assert!(!main.join(".gitignore").exists());

    // A second worktree under .worktrees: the exclude entry once.
    let second = main.join(".worktrees").join("second");
    let add_second = WorktreeOp::Add {
        path: second,
        branch: "second".into(),
        start: Some("main".into()),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, add_second));
    settle_worktrees(&mut rt, &key);
    assert_eq!(
        fs::read_to_string(&exclude)
            .unwrap()
            .matches("/.worktrees/")
            .count(),
        1,
        "the exclude entry is not duplicated"
    );

    // The same branch again is refused before anything is created.
    let other_path = repo.sibling("another");
    let base = new_branch("origin/main");
    let (_, error) = create(&mut rt, &key, "feature/new-task", base, &other_path);
    assert_eq!(
        error.expect("exists").kind,
        GitErrorKind::AlreadyExists,
        "same branch"
    );
    assert!(!other_path.exists(), "same branch");

    // A remote branch pushed after the last fetch: the create's fetch brings it.
    let git = |args: &[&str]| {
        repo.command_in(&other)
            .args(args)
            .run()
            .unwrap_or_else(|err| panic!("git {args:?}: {err}"));
    };
    git(&["checkout", "--quiet", "-b", "topic"]);
    fs::write(other.join("t.txt"), "t\n").unwrap();
    git(&["add", "--", "t.txt"]);
    git(&["commit", "--quiet", "-m", "topic work"]);
    git(&["push", "--quiet", "origin", "topic"]);
    let path = repo.sibling("topic wört");
    let remote_start = WorktreeStart::Remote {
        upstream: "origin/topic".into(),
    };
    let (job, error) = create(&mut rt, &key, "topic", remote_start, &path);
    assert!(error.is_none(), "remote branch: {error:?}");
    assert!(path.join("t.txt").is_file(), "remote branch: fetched");
    assert!(created(&rt, &key, job).created_branch, "remote branch");
    let branch = rt.repo(&key).unwrap().branch("topic").unwrap().clone();
    assert_eq!(
        branch.upstream.as_deref(),
        Some("refs/remotes/origin/topic"),
        "remote branch: tracks it"
    );

    // An existing local branch, and one that does not exist.
    let existing = repo.sibling("existing");
    let (job, error) = create(
        &mut rt,
        &key,
        "existing",
        WorktreeStart::Existing,
        &existing,
    );
    assert!(error.is_none(), "existing branch: {error:?}");
    assert!(!created(&rt, &key, job).created_branch, "existing branch");
    assert!(listed(&rt, &key, &existing), "existing branch");
    let unknown = repo.sibling("unknown");
    let (_, error) = create(&mut rt, &key, "nope", WorktreeStart::Existing, &unknown);
    assert!(
        error.expect("unknown").stderr.contains("not found"),
        "unknown branch"
    );

    // A slow fetch falls back to the base last fetched after the timeout.
    let last_fetched = rev(&repo, repo.path(), "origin/main");
    rt.set_fetch_timeout(Duration::ZERO);
    let path = repo.sibling("slow");
    let (job, error) = create(&mut rt, &key, "slow", new_branch("origin/main"), &path);
    assert!(error.is_none(), "slow fetch: {error:?}");
    let made = created(&rt, &key, job);
    assert_eq!(made.tip, last_fetched, "slow fetch");
    assert!(made.stale.is_some_and(|s| s.timed_out), "slow fetch");
    rt.set_fetch_timeout(FETCH_TIMEOUT);
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);

    // Offline: the remote goes away; the create starts from the base last
    // fetched and says so.
    fs::rename(&remote, repo.sibling("gone.git")).unwrap();
    let path = repo.sibling("offline");
    let (job, error) = create(&mut rt, &key, "offline", new_branch("origin/main"), &path);
    assert!(error.is_none(), "offline: {error:?}");
    let made = created(&rt, &key, job);
    assert_eq!(made.tip, last_fetched, "offline");
    let stale = made.stale.expect("not fetched");
    assert_eq!(stale.base, "origin/main");
    assert!(
        !stale.timed_out && !stale.error.is_empty(),
        "offline: {stale:?}"
    );
    assert!(
        stale.fetched_at.is_some_and(|t| t > 0),
        "offline: {stale:?}"
    );

    // A remote branch never fetched cannot be checked out offline.
    let never = WorktreeStart::Remote {
        upstream: "origin/never".into(),
    };
    let (_, error) = create(&mut rt, &key, "never", never, &repo.sibling("never"));
    let error = error.expect("nothing to start from");
    assert_eq!(error.command, "fetch", "offline, never fetched: {error}");
    assert!(rt.repo(&key).unwrap().branch("never").is_none());
}

/// A setup command that writes `file` in its folder (in both shells).
fn write_command(file: &str) -> String {
    format!("echo done> {file}")
}

#[test]
fn setups_copy_files_run_fail_and_stop_on_undo() {
    let repo = TestRepo::init();
    repo.commit(".gitignore", ".env*\nnode_modules/\n", "ignore");
    let main = repo.path().to_path_buf();
    fs::write(main.join(".env"), "SECRET=1\n").unwrap();
    fs::write(main.join(".env.local"), "LOCAL=1\n").unwrap();
    fs::create_dir_all(main.join(".vscode")).unwrap();
    fs::write(main.join(".vscode").join("settings.json"), "{}\n").unwrap();
    fs::create_dir_all(main.join("node_modules").join("x")).unwrap();
    fs::write(main.join("node_modules").join("x").join("i.js"), "1\n").unwrap();
    let (mut rt, key) = open(&repo);

    // Copies: the patterns' untracked files are copied, then the command runs.
    assert!(rt.worktree_setup(&key).is_empty());
    let patterns = [".env*".into(), ".vscode/".into(), ".worktrees/".into()];
    let setup = WorktreeSetup::cleaned(&patterns, &write_command("setup.txt"));
    assert!(rt.set_worktree_setup(&key, setup.clone()));
    assert_eq!(rt.worktree_setup(&key), setup);
    let path = main.join(".worktrees").join("task");
    let (_, error) = create(&mut rt, &key, "task", new_branch("main"), &path);
    assert!(error.is_none(), "copies: {error:?}");
    // A file already there is kept.
    fs::write(path.join(".env.local"), "MINE=1\n").unwrap();
    let job = rt.run_worktree_setup(&key, &path).expect("a setup");
    assert!(rt.repo(&key).unwrap().setup_running(&path));
    let error = finish(&mut rt, &key, Some(job));
    assert!(error.is_none(), "copies: {error:?}");
    assert!(!rt.repo(&key).unwrap().setup_running(&path));
    assert_eq!(fs::read_to_string(path.join(".env")).unwrap(), "SECRET=1\n");
    assert_eq!(
        fs::read_to_string(path.join(".env.local")).unwrap(),
        "MINE=1\n",
        "copies: a file already there is kept"
    );
    assert!(path.join(".vscode").join("settings.json").is_file());
    assert!(!path.join("node_modules").exists(), "not in the patterns");
    assert!(
        !path.join(".worktrees").exists(),
        "never a worktree into another"
    );
    assert!(path.join("setup.txt").is_file(), "the command ran there");

    // Failed: the worktree and the command's output are kept.
    rt.set_worktree_setup(&key, WorktreeSetup::cleaned(&[], "echo oops&& exit 3"));
    let path = repo.sibling("failing");
    let (_, error) = create(&mut rt, &key, "failing", new_branch("main"), &path);
    assert!(error.is_none(), "failed setup: {error:?}");
    let job = rt.run_worktree_setup(&key, &path);
    let error = finish(&mut rt, &key, job).expect("the command fails");
    assert_eq!(error.exit_code, Some(3), "failed setup: {error}");
    assert!(error.stderr.contains("oops"), "failed setup: {error}");
    assert!(listed(&rt, &key, &path), "failed setup: kept");

    // Undo stops a running setup. Longer than the tests wait for anything.
    let slow = if cfg!(windows) {
        "ping -n 60 127.0.0.1 > nul"
    } else {
        "sleep 60"
    };
    rt.set_worktree_setup(&key, WorktreeSetup::cleaned(&[], slow));
    let path = repo.sibling("slow setup");
    let (_, error) = create(&mut rt, &key, "slow", new_branch("main"), &path);
    assert!(error.is_none(), "undo stops setup: {error:?}");
    rt.run_worktree_setup(&key, &path).expect("a setup");
    std::thread::sleep(Duration::from_millis(300));
    ok(&mut rt, &key, |rt| rt.undo_new_worktree(&key, &path));
    assert!(!path.exists(), "undo stops setup");
    poll_until(&mut rt, |rt, _| {
        !rt.repo(&key).unwrap().setup_running(&path)
    });
    assert!(
        rt.repo(&key).unwrap().branch("slow").is_none(),
        "undo stops setup"
    );
}

#[test]
fn a_shelf_restored_in_a_new_worktree_goes_back_on_undo_unless_changed() {
    // A repository with one shelf on `main` holding a tracked edit, a staged
    // new file and an untracked file.
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let base = rev(&repo, repo.path(), "HEAD");
    repo.write("a.txt", "shelved\n");
    repo.write("staged.txt", "staged\n");
    repo.git(&["add", "staged.txt"]);
    repo.write("loose.txt", "untracked\n");
    repo.git(&[
        "stash",
        "push",
        "--quiet",
        "--include-untracked",
        "-m",
        "gitbello-shelf: main: wip",
    ]);
    let (mut rt, key) = open(&repo);
    let before = rt.repo(&key).expect("open").shelves()[0].clone();

    // Restored in a new worktree: the shelf's changes, the staged part staged.
    let path = repo.sibling("wip");
    let (_, error) = create(&mut rt, &key, "wip", new_branch(&base), &path);
    assert!(error.is_none(), "restore: {error:?}");
    ok(&mut rt, &key, |rt| {
        rt.restore_shelf_in_new_worktree(&key, &path, &before.oid)
    });
    let read = |file: &str| fs::read_to_string(path.join(file)).unwrap();
    assert_eq!(read("a.txt"), "shelved\n");
    assert_eq!(read("loose.txt"), "untracked\n");
    let staged = repo
        .command_in(&path)
        .args(["diff", "--cached", "--name-only"])
        .run()
        .unwrap();
    assert_eq!(
        staged.stdout_text().trim(),
        "staged.txt",
        "the staged part comes back staged"
    );
    assert!(
        rt.repo(&key).unwrap().shelves().is_empty(),
        "restored, so dropped"
    );

    // Changed since: the undo refuses and stores nothing back.
    let write = |file: &str, text: &str| fs::write(path.join(file), text).unwrap();
    let refused = |rt: &mut Runtime, case: &str| {
        let error = outcome(rt, &key, |rt| rt.undo_new_worktree(&key, &path)).expect("refused");
        assert_eq!(error.kind, GitErrorKind::LocalChanges, "{case}: {error}");
        assert!(path.join("a.txt").is_file(), "{case}");
        assert!(
            rt.repo(&key).unwrap().shelves().is_empty(),
            "{case}: nothing stored back"
        );
    };
    write("a.txt", "edited after\n");
    refused(&mut rt, "a tracked file edited");
    write("a.txt", "shelved\n");
    write("loose.txt", "edited after\n");
    refused(&mut rt, "a file only the shelf had, edited");
    fs::remove_file(path.join("loose.txt")).unwrap();
    refused(&mut rt, "a file only the shelf had, deleted");
    write("loose.txt", "untracked\n");
    let git = |args: &[&str]| repo.command_in(&path).args(args).run().unwrap();
    git(&["reset", "--quiet"]);
    refused(&mut rt, "the staged part unstaged");
    git(&["add", "staged.txt"]);

    // Unchanged again (a setup's copies are not the shelf's changes): the
    // undo deletes the worktree and the same shelf is back.
    fs::write(path.join(".env"), "copied\n").unwrap();
    ok(&mut rt, &key, |rt| rt.undo_new_worktree(&key, &path));
    settle_worktrees(&mut rt, &key);
    assert!(!path.exists() && !listed(&rt, &key, &path), "undone");
    assert!(rt.repo(&key).unwrap().branch("wip").is_none(), "undone");
    // The stash list is read again after the undo's job ends.
    poll_until(&mut rt, |rt, _| rt.repo(&key).unwrap().shelves().len() == 1);
    let shelves = rt.repo(&key).unwrap().shelves().to_vec();
    let after = &shelves[0];
    assert_eq!(
        (&after.oid, &after.name, &after.branch, after.time),
        (&before.oid, &before.name, &before.branch, before.time),
        "the same shelf is back, on its branch, with its date"
    );
}

/// Commits in the worktree at `path` (branch `branch`), merges that into
/// main with a merge commit and pushes main.
fn merge_own_commit(repo: &TestRepo, path: &Path, branch: &str) {
    repo.command_in(path)
        .args(["commit", "--quiet", "--allow-empty", "-m", "own work"])
        .run()
        .expect("own commit");
    repo.git(&["merge", "--quiet", "--no-ff", "-m", "Merge", branch]);
    repo.git(&["push", "--quiet", "origin", "main"]);
}

/// The finished worktrees (the chips' quiet marker) are read in the
/// background after the refs or the worktree list change, never after a
/// status refresh alone; Clean up lists and removes them.
#[test]
fn finished_worktrees_follow_the_refs_and_cleanup_removes_them() {
    use gitbello_core::runtime::FINISHED_SCAN_JOB_LABEL;

    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.add_remote();
    // merged: a commit of its own, merged into main. gone: pushed, then
    // deleted on the remote. active: its own commit. dirty: merged but with a
    // local change. fresh: made from main, nothing of its own yet.
    let merged = repo.add_worktree("merged", "wt merged");
    merge_own_commit(&repo, &merged, "merged");
    let gone = repo.add_worktree("gone", "wt gone");
    repo.command_in(&gone)
        .args(["commit", "--quiet", "--allow-empty", "-m", "elsewhere"])
        .run()
        .unwrap();
    repo.git(&["push", "--quiet", "-u", "origin", "gone"]);
    repo.git(&["push", "--quiet", "origin", "--delete", "gone"]);
    repo.git(&["fetch", "--quiet", "--prune", "origin"]);
    let active = repo.add_worktree("active", "wt active");
    repo.command_in(&active)
        .args(["commit", "--quiet", "--allow-empty", "-m", "work"])
        .run()
        .unwrap();
    let dirty = repo.add_worktree("dirty", "wt dirty");
    merge_own_commit(&repo, &dirty, "dirty");
    fs::write(dirty.join("a.txt"), "changed\n").unwrap();
    let fresh = repo.add_worktree("fresh", "wt fresh");
    let (mut rt, key) = open(&repo);
    settle_worktrees(&mut rt, &key);

    // Finished: merged and gone, not active, fresh or the main worktree.
    let reason = |rt: &Runtime, path: &Path| {
        rt.repo(&key)
            .unwrap()
            .finished_worktree(&normalize(path))
            .or_else(|| rt.repo(&key).unwrap().finished_worktree(path))
            .map(|f| (f.reason, f.into.clone()))
    };
    poll_until(&mut rt, |rt, _| reason(rt, &merged).is_some());
    settle(&mut rt, &key);
    let base = rt.repo(&key).unwrap().default_base().expect("a base");
    assert_eq!(
        reason(&rt, &merged),
        Some((CleanupReason::Merged, base.clone())),
        "finished: merged"
    );
    assert_eq!(
        reason(&rt, &gone),
        Some((CleanupReason::UpstreamGone, "origin".to_owned())),
        "finished: gone"
    );
    assert_eq!(reason(&rt, &active), None, "finished: active");
    assert_eq!(reason(&rt, &fresh), None, "nothing of its own yet");
    assert_eq!(reason(&rt, repo.path()), None, "never the main worktree");

    // An edit refreshes the status only: no scan.
    fs::write(repo.path().join("a.txt"), "edited\n").unwrap();
    rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
    let mut scans = 0;
    poll_until(&mut rt, |rt, events| {
        scans += events
            .iter()
            .filter(|e| matches!(e, RuntimeEvent::Job { label, .. } if label == FINISHED_SCAN_JOB_LABEL))
            .count();
        rt.repo(&key)
            .unwrap()
            .status()
            .is_some_and(|s| !s.is_clean())
    });
    settle(&mut rt, &key);
    assert_eq!(scans, 0, "a status refresh reads no finished worktrees");

    // Clean up lists merged and gone worktrees, the dirty one included.
    rt.load_cleanup(&key).expect("scan starts");
    poll_until(&mut rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::CleanupLoaded { .. }))
    });
    let mut found: Vec<(String, CleanupReason)> = rt
        .repo(&key)
        .unwrap()
        .cleanup()
        .unwrap()
        .iter()
        .map(|c| (c.branch.clone(), c.reason))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        found,
        [
            ("dirty".to_owned(), CleanupReason::Merged),
            ("gone".to_owned(), CleanupReason::UpstreamGone),
            ("merged".to_owned(), CleanupReason::Merged),
        ],
        "cleanup: candidates"
    );

    // Without force the dirty one fails; the others still go.
    let items = vec![
        (
            WorktreeRemoval::new(merged.clone(), false),
            "merged".to_owned(),
        ),
        (WorktreeRemoval::new(gone.clone(), false), "gone".to_owned()),
        (
            WorktreeRemoval::new(dirty.clone(), false),
            "dirty".to_owned(),
        ),
    ];
    let err =
        outcome(&mut rt, &key, |rt| rt.cleanup(&key, items, true, false)).expect("dirty refuses");
    assert!(
        err.stderr.contains("modified or untracked"),
        "cleanup: {err}"
    );
    settle_worktrees(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert!(
        !merged.exists() && !gone.exists() && dirty.exists(),
        "cleanup"
    );
    assert!(state.branch("merged").is_none() && state.branch("gone").is_none());
    assert!(state.branch("dirty").is_some() && state.branch("active").is_some());

    // Merging the active branch makes it finished once the refs move.
    repo.git(&["merge", "--quiet", "--no-ff", "-m", "Merge", "active"]);
    repo.git(&["push", "--quiet", "origin", "main"]);
    rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Refs));
    poll_until(&mut rt, |rt, _| reason(rt, &active).is_some());
    assert_eq!(
        reason(&rt, &active),
        Some((CleanupReason::Merged, base)),
        "finished once merged"
    );
}

#[test]
fn a_missing_worktree_folder_is_reported_once() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let linked = repo.add_worktree("linked", "lïnked");
    let left = repo.add_worktree("left", "left");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let open_linked = |rt: &mut Runtime, path: &Path| {
        let key = rt.open(path);
        poll_until(rt, |rt, _| rt.repo(&key).and_then(|s| s.status()).is_some());
        key
    };
    // Missing events for `key`, and whether a failure was reported for it.
    let reports = |events: &[RuntimeEvent], key: &Path| {
        let missing = events
            .iter()
            .filter(|e| matches!(e, RuntimeEvent::Missing { repo } if repo == key))
            .count();
        let failed = events.iter().any(|e| match e {
            RuntimeEvent::RefreshFailed { repo, .. } => repo == key,
            RuntimeEvent::Job {
                repo,
                state: JobState::Finished(Some(_)),
                ..
            } => repo == key,
            _ => false,
        });
        (missing, failed)
    };

    // Deleted: the folder is gone.
    let key = open_linked(&mut rt, &linked);
    assert_eq!(rt.repo(&key).unwrap().display_name(), "wörk tree/lïnked");
    // On Windows a refresh running in the folder (started by the deletion
    // itself) briefly blocks removing it, as it would for Explorer: retry.
    // A failed attempt may already have removed `.git`, so the events
    // polled meanwhile can hold the one Missing: keep them.
    let mut events = Vec::new();
    for attempt in 0.. {
        match fs::remove_dir_all(&linked) {
            Ok(()) => break,
            Err(err) if attempt < 100 => {
                let _ = err;
                events.extend(rt.poll());
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(err) => panic!("cannot delete the worktree folder: {err}"),
        }
    }
    rt.on_focus(&key);
    events.extend(poll_until(&mut rt, |rt, _| {
        rt.repo(&key).unwrap().is_missing()
    }));
    // Later refreshes are not tried; the ones already queued fail quietly.
    rt.on_focus(&key);
    events.extend(poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0));
    events.extend(rt.poll());
    assert_eq!(reports(&events, &key), (1, false), "deleted: {events:#?}");

    // Left by a deletion: Windows keeps a folder another program has open
    // until it lets go: its files are gone (`.git` among them) but the
    // folder is still there.
    let key = open_linked(&mut rt, &left);
    fs::remove_file(left.join(".git")).unwrap();
    fs::remove_file(left.join("a.txt")).unwrap();
    rt.on_focus(&key);
    let mut events = poll_until(&mut rt, |rt, _| rt.repo(&key).unwrap().is_missing());
    events.extend(poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0));
    events.extend(rt.poll());
    assert_eq!(reports(&events, &key), (1, false), "left: {events:#?}");
}

#[test]
fn badges_follow_other_open_worktrees_changes_and_operations() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "one\n", "first");
    let linked = repo.add_worktree("linked", "linked");
    let merging = repo.add_worktree("merging", "merging");
    fs::write(merging.join("a.txt"), "merging\n").unwrap();
    repo.command_in(&merging)
        .args(["commit", "--quiet", "-am", "merging change"])
        .run()
        .expect("commit");
    repo.commit("a.txt", "main\n", "main change");
    // A conflict: the merge stops in the `merging` worktree.
    let _ = repo
        .command_in(&merging)
        .args(["merge", "--quiet", "main"])
        .run();
    let (mut rt, main_key) = open(&repo);
    let linked_key = rt.open(&linked);
    let badge_of = |rt: &Runtime, path: &Path| {
        let main = rt.repo(&main_key).unwrap();
        let wt = main
            .worktrees()?
            .iter()
            .find(|w| normalize(&w.path) == normalize(path))?
            .path
            .clone();
        main.worktree_badge(&wt).cloned()
    };

    // Operation: a linked worktree's badge names its merge; the main one's
    // names none.
    poll_until(&mut rt, |rt, _| {
        badge_of(rt, &merging).is_some_and(|b| b.operation == Some(Operation::Merge))
    });
    assert_eq!(
        badge_of(&rt, repo.path()).and_then(|b| b.operation),
        None,
        "operation: not on the main worktree"
    );

    // Changes made in another open worktree reach its badge.
    poll_until(&mut rt, |rt, _| {
        rt.repo(&linked_key).and_then(|s| s.status()).is_some()
    });
    fs::write(linked.join("new.txt"), "x\n").unwrap();
    rt.on_focus(&linked_key);
    poll_until(&mut rt, |rt, _| {
        badge_of(rt, &linked).is_some_and(|b| b.changed == 1)
    });
}
