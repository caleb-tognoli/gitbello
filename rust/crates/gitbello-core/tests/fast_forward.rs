//! Fast-forwarding local branches that are only behind their upstream:
//! which branches qualify, moving branches checked out nowhere, here and in
//! another worktree, what is skipped and why, and undo, on temporary
//! repositories with a local bare remote.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::git::GitErrorKind;
use gitbello_core::repo::Operation;
use gitbello_core::runtime::{FastForwardResult, Runtime, SkipReason};
use support::rt::{finish, open, settle};
use support::{path_arg, TestRepo};

/// `repo` with `main`, `release`, `feature`, `diverged` and `uptodate`
/// pushed with their upstreams, `feature` checked out in worktree `wt`, and
/// another clone that pushed a commit to `main`, `release`, `feature` and
/// `diverged`; `diverged` also has a commit of its own here. Fetched.
struct Setup {
    repo: TestRepo,
    wt: PathBuf,
}

fn setup() -> Setup {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let remote = repo.add_remote();
    for branch in ["release", "feature", "diverged", "uptodate"] {
        repo.git(&["branch", branch]);
        repo.git(&["push", "--quiet", "-u", "origin", branch]);
    }
    let wt = repo.sibling("wört tree");
    repo.git(&["worktree", "add", "--quiet", &path_arg(&wt), "feature"]);
    let other = repo.clone_remote(&remote, "other");
    // The clone moves each branch on (`switch`, `pull`, `commit -am`, `push`
    // apiece: the builder's steps move the clock alike) and pushes them in
    // one go.
    let mut b = repo.build_in(&other);
    for branch in ["main", "release", "feature", "diverged"] {
        if branch == "main" {
            b.switch(branch);
        } else {
            b.switch_new_at(branch, &format!("refs/remotes/origin/{branch}"));
        }
        let content = format!("{branch} upstream\n");
        b.commit("a.txt", &content, &format!("{branch} moves"));
    }
    b.finish();
    repo.quiet_command_in(&other)
        .args([
            "push", "--quiet", "origin", "main", "release", "feature", "diverged",
        ])
        .run()
        .expect("push from the clone");
    let mut b = repo.build();
    b.commit("own.txt", "mine\n", "own commit");
    b.switch("diverged");
    b.commit("own.txt", "mine\n", "diverged's own");
    b.switch("main");
    b.finish();
    repo.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    repo.git(&["fetch", "--quiet", "origin"]);
    Setup { repo, wt }
}

fn oid(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev])
}

fn candidates(rt: &Runtime, key: &Path) -> Vec<String> {
    rt.repo(key)
        .expect("open")
        .fast_forward_candidates()
        .into_iter()
        .map(|c| c.branch)
        .collect()
}

/// Runs the fast-forward to the end; its job and result.
fn fast_forward(rt: &mut Runtime, key: &Path) -> (u64, FastForwardResult) {
    let job = rt
        .fast_forward_branches(key, &[])
        .expect("a fast-forward job");
    if let Some(err) = finish(rt, key, Some(job)) {
        panic!("fast-forward failed: {err}");
    }
    let result = rt.repo(key).expect("open").fast_forwarded(job).cloned();
    (job, result.expect("the result is kept"))
}

fn moved(result: &FastForwardResult) -> Vec<&str> {
    result.moved.iter().map(|m| m.branch.as_str()).collect()
}

/// The tips of `branches`, in order, read with one git call.
fn tips(repo: &TestRepo, branches: &[&str]) -> Vec<String> {
    let mut args = vec!["rev-parse"];
    args.extend_from_slice(branches);
    repo.git(&args).lines().map(str::to_owned).collect()
}

const BEHIND: [&str; 3] = ["main", "release", "feature"];

/// Undoes fast-forward `job` and waits for it.
fn undo(rt: &mut Runtime, key: &Path, job: u64) {
    let undo = rt.undo_fast_forward(key, job);
    assert_eq!(finish(rt, key, undo).map(|e| e.stderr), None, "undo");
    settle(rt, key);
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("read")
}

/// One setup walks the cases, each put back by undo for the next: which
/// branches qualify, only the branches named, every branch (here and in
/// another worktree) and undo, local edits keeping a worktree back, and a
/// worktree in the middle of a merge.
#[test]
fn fast_forwards_branches_only_behind_and_undoes() {
    let s = setup();
    let (mut rt, key) = open(&s.repo);
    let start = tips(&s.repo, &BEHIND);

    // Case: the candidates. `diverged` has a commit of its own, `uptodate`
    // is not behind.
    assert_eq!(candidates(&rt, &key), ["feature", "main", "release"]);
    let first = &rt.repo(&key).expect("open").fast_forward_candidates()[0];
    assert_eq!(first.upstream, "origin/feature", "candidates");
    assert_eq!(first.upstream_ref, "refs/remotes/origin/feature");
    assert_eq!(first.behind, 1, "candidates");

    // Case: only the branches named move; a name that is no candidate
    // (diverged) starts nothing on its own.
    let job = rt
        .fast_forward_branches(&key, &["release".to_owned(), "diverged".to_owned()])
        .expect("release is a candidate");
    if let Some(err) = finish(&mut rt, &key, Some(job)) {
        panic!("fast-forward failed: {err}");
    }
    let result = rt.repo(&key).expect("open").fast_forwarded(job).cloned();
    assert_eq!(moved(&result.expect("kept")), ["release"], "named");
    let now = tips(&s.repo, &["main", "release", "feature", "origin/release"]);
    assert_eq!(now[1], now[3], "named: release moved");
    assert_eq!(
        (&now[0], &now[2]),
        (&start[0], &start[2]),
        "named: the rest"
    );
    assert_eq!(
        rt.fast_forward_branches(&key, &["diverged".to_owned()]),
        None,
        "named: diverged alone"
    );
    undo(&mut rt, &key, job);

    // Case: every branch, then undo puts them back.
    let (job, result) = fast_forward(&mut rt, &key);
    assert_eq!(moved(&result), ["feature", "main", "release"], "every");
    assert!(result.skipped.is_empty(), "every: {:?}", result.skipped);
    assert_eq!(
        tips(&s.repo, &BEHIND),
        tips(
            &s.repo,
            &["origin/main", "origin/release", "origin/feature"]
        ),
        "every: on their upstreams"
    );
    // The checked-out branches' files followed: here and in the worktree.
    assert_eq!(read(&s.repo.path().join("a.txt")), "main upstream\n");
    assert_eq!(read(&s.wt.join("a.txt")), "feature upstream\n");
    let release = result
        .moved
        .iter()
        .find(|m| m.branch == "release")
        .expect("ok");
    assert_eq!(release.worktree, None, "every: release checked out nowhere");
    assert_eq!(release.from, start[1], "every");
    let feature = result
        .moved
        .iter()
        .find(|m| m.branch == "feature")
        .expect("ok");
    assert_eq!(
        feature
            .worktree
            .as_ref()
            .map(|p| p.canonicalize().expect("canonical")),
        Some(s.wt.canonicalize().expect("canonical")),
        "every: feature's worktree"
    );
    assert_eq!(s.repo.git(&["status", "--porcelain"]), "");
    assert!(candidates(&rt, &key).is_empty(), "every: none left");
    assert!(rt.repo(&key).expect("open").can_undo_fast_forward(job));
    undo(&mut rt, &key, job);
    assert_eq!(tips(&s.repo, &BEHIND), start, "every: undone");
    assert_eq!(read(&s.repo.path().join("a.txt")), "a\n", "every: undone");
    assert_eq!(read(&s.wt.join("a.txt")), "a\n", "every: undone");
    assert!(!rt.repo(&key).expect("open").can_undo_fast_forward(job));
    assert_eq!(candidates(&rt, &key), ["feature", "main", "release"]);

    // Case: edits that don't touch the incoming change ride along; ones
    // that do keep that worktree's branch where it is.
    fs::write(s.repo.path().join("notes.txt"), "kept\n").expect("ok");
    s.repo.git(&["add", "notes.txt"]);
    fs::write(s.wt.join("a.txt"), "edited\n").expect("ok");
    settle(&mut rt, &key);
    let (job, result) = fast_forward(&mut rt, &key);
    assert_eq!(moved(&result), ["main", "release"], "local edits");
    assert_eq!(result.skipped.len(), 1, "local edits");
    assert_eq!(result.skipped[0].branch, "feature", "local edits");
    assert_eq!(result.skipped[0].reason, SkipReason::LocalChanges);
    assert_eq!(oid(&s.repo, "feature"), start[2], "local edits: stayed");
    assert_eq!(read(&s.wt.join("a.txt")), "edited\n", "local edits");
    assert_eq!(s.repo.git(&["status", "--porcelain"]), "A  notes.txt");
    undo(&mut rt, &key, job);
    // Undo puts main back with `reset --keep`, which resets the index: the
    // staged new file stays, unstaged.
    assert_eq!(
        s.repo.git(&["status", "--porcelain"]),
        "?? notes.txt",
        "local edits: undone, the new file kept"
    );
    assert_eq!(
        read(&s.repo.path().join("notes.txt")),
        "kept\n",
        "local edits: undone"
    );
    fs::remove_file(s.repo.path().join("notes.txt")).expect("ok");

    // Case: a merge stopped before its commit in the worktree.
    let run = |args: &[&str]| s.repo.command_in(&s.wt).args(args).run();
    run(&["checkout", "--quiet", "--", "a.txt"]).expect("ok");
    run(&["switch", "--quiet", "-c", "side", "feature"]).expect("ok");
    fs::write(s.wt.join("side.txt"), "side\n").expect("ok");
    run(&["add", "side.txt"]).expect("ok");
    run(&["commit", "--quiet", "-m", "side"]).expect("ok");
    run(&["switch", "--quiet", "feature"]).expect("ok");
    run(&["merge", "--quiet", "--no-ff", "--no-commit", "side"]).expect("ok");
    settle(&mut rt, &key);
    let (_, result) = fast_forward(&mut rt, &key);
    assert_eq!(moved(&result), ["main", "release"], "mid-merge");
    assert_eq!(result.skipped[0].branch, "feature", "mid-merge");
    assert_eq!(
        result.skipped[0].reason,
        SkipReason::Operation(Operation::Merge),
        "mid-merge"
    );
}

/// A branch that moves after the fast-forward is left by its undo, which
/// says so (twice); one that moved after the refs were read is skipped; and
/// with nothing left behind, no job starts.
#[test]
fn branches_that_moved_since_are_left_and_named() {
    let s = setup();
    let (mut rt, key) = open(&s.repo);
    let main = oid(&s.repo, "main");

    // Case: `release` gets a commit after the fast-forward.
    let (job, _) = fast_forward(&mut rt, &key);
    s.repo.git(&["switch", "--quiet", "release"]);
    let release = s.repo.commit("own.txt", "later\n", "later");
    s.repo.git(&["switch", "--quiet", "main"]);
    settle(&mut rt, &key);
    let undo = rt.undo_fast_forward(&key, job);
    let err = finish(&mut rt, &key, undo).expect("the undo names what it left");
    assert_eq!(err.kind, GitErrorKind::Stale, "undo left");
    assert!(err.stderr.contains("release"), "undo left: {}", err.stderr);
    assert_eq!(
        tips(&s.repo, &["release", "main"]),
        [release.clone(), main.clone()],
        "undo left: release stays, main back"
    );
    // Trying again puts back nothing twice and still names `release`.
    let again = rt.undo_fast_forward(&key, job);
    let err = finish(&mut rt, &key, again).expect("still refused");
    assert!(err.stderr.contains("release"), "undo again: {}", err.stderr);
    assert_eq!(oid(&s.repo, "main"), main, "undo again");

    // Case: `main` (behind again, as are `feature`) gets a commit of its
    // own after the refs were read: it is skipped.
    settle(&mut rt, &key);
    assert_eq!(candidates(&rt, &key), ["feature", "main"], "moved since");
    let own = s.repo.commit("mine.txt", "main's own\n", "main's own");
    let job = rt.fast_forward_branches(&key, &[]).expect("job");
    assert_eq!(finish(&mut rt, &key, Some(job)).map(|e| e.stderr), None);
    let result = rt
        .repo(&key)
        .expect("open")
        .fast_forwarded(job)
        .cloned()
        .expect("ok");
    assert_eq!(moved(&result), ["feature"], "moved since");
    assert_eq!(result.skipped[0].branch, "main", "moved since");
    assert_eq!(result.skipped[0].reason, SkipReason::NotBehind);
    assert_eq!(oid(&s.repo, "main"), own, "moved since: main stays");

    // Case: nothing left behind starts no job.
    settle(&mut rt, &key);
    assert!(candidates(&rt, &key).is_empty(), "nothing left");
    assert_eq!(rt.fast_forward_branches(&key, &[]), None, "nothing left");
}
