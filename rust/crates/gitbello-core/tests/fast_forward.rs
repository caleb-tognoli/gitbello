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
    for branch in ["main", "release", "feature", "diverged"] {
        advance(&repo, &other, branch, &format!("{branch} upstream\n"));
    }
    repo.commit("own.txt", "mine\n", "own commit");
    repo.git(&["switch", "--quiet", "diverged"]);
    repo.commit("own.txt", "mine\n", "diverged's own");
    repo.git(&["switch", "--quiet", "main"]);
    repo.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    repo.git(&["fetch", "--quiet", "origin"]);
    Setup { repo, wt }
}

/// Commits `a.txt` with `content` on `branch` in the clone `dir` and pushes it.
fn advance(repo: &TestRepo, dir: &Path, branch: &str, content: &str) {
    let run = |args: &[&str]| {
        repo.command_in(dir)
            .args(args)
            .run()
            .unwrap_or_else(|err| panic!("git {args:?}: {err}"));
    };
    run(&["switch", "--quiet", branch]);
    run(&["pull", "--quiet", "--ff-only"]);
    fs::write(dir.join("a.txt"), content).expect("write");
    run(&["commit", "--quiet", "-am", &format!("{branch} moves")]);
    run(&["push", "--quiet", "origin", branch]);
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

#[test]
fn candidates_are_branches_only_behind() {
    let s = setup();
    let (rt, key) = open(&s.repo);
    // `diverged` has a commit of its own, `uptodate` is not behind.
    assert_eq!(candidates(&rt, &key), ["feature", "main", "release"]);
    let first = &rt.repo(&key).expect("open").fast_forward_candidates()[0];
    assert_eq!(first.upstream, "origin/feature");
    assert_eq!(first.upstream_ref, "refs/remotes/origin/feature");
    assert_eq!(first.behind, 1);
}

#[test]
fn moves_every_branch_and_undo_puts_them_back() {
    let s = setup();
    let (mut rt, key) = open(&s.repo);
    let before: Vec<String> = ["main", "release", "feature"]
        .iter()
        .map(|b| oid(&s.repo, b))
        .collect();

    let (job, result) = fast_forward(&mut rt, &key);
    assert_eq!(moved(&result), ["feature", "main", "release"]);
    assert!(result.skipped.is_empty(), "{:?}", result.skipped);
    for branch in ["main", "release", "feature"] {
        assert_eq!(
            oid(&s.repo, branch),
            oid(&s.repo, &format!("origin/{branch}")),
            "{branch}"
        );
    }
    // The checked-out branches' files followed: here and in the worktree.
    assert_eq!(
        fs::read_to_string(s.repo.path().join("a.txt")).expect("read"),
        "main upstream\n"
    );
    assert_eq!(
        fs::read_to_string(s.wt.join("a.txt")).expect("read"),
        "feature upstream\n"
    );
    let release = result
        .moved
        .iter()
        .find(|m| m.branch == "release")
        .expect("ok");
    assert_eq!(release.worktree, None);
    assert_eq!(release.from, before[1]);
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
        Some(s.wt.canonicalize().expect("canonical"))
    );
    assert_eq!(s.repo.git(&["status", "--porcelain"]), "");
    assert!(candidates(&rt, &key).is_empty());
    assert!(rt.repo(&key).expect("open").can_undo_fast_forward(job));

    let undo = rt.undo_fast_forward(&key, job);
    assert_eq!(finish(&mut rt, &key, undo).map(|e| e.stderr), None);
    let after: Vec<String> = ["main", "release", "feature"]
        .iter()
        .map(|b| oid(&s.repo, b))
        .collect();
    assert_eq!(after, before);
    assert_eq!(
        fs::read_to_string(s.repo.path().join("a.txt")).expect("read"),
        "a\n"
    );
    assert_eq!(fs::read_to_string(s.wt.join("a.txt")).expect("read"), "a\n");
    assert!(!rt.repo(&key).expect("open").can_undo_fast_forward(job));
    assert_eq!(candidates(&rt, &key), ["feature", "main", "release"]);
}

#[test]
fn local_edits_keep_a_worktree_back_but_not_the_others() {
    let s = setup();
    // Edits that don't touch the incoming change ride along; ones that do
    // keep that worktree's branch where it is.
    fs::write(s.repo.path().join("notes.txt"), "kept\n").expect("ok");
    s.repo.git(&["add", "notes.txt"]);
    fs::write(s.wt.join("a.txt"), "edited\n").expect("ok");
    let (mut rt, key) = open(&s.repo);
    let feature = oid(&s.repo, "feature");

    let (_, result) = fast_forward(&mut rt, &key);
    assert_eq!(moved(&result), ["main", "release"]);
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].branch, "feature");
    assert_eq!(result.skipped[0].reason, SkipReason::LocalChanges);
    assert_eq!(oid(&s.repo, "feature"), feature);
    assert_eq!(
        fs::read_to_string(s.wt.join("a.txt")).expect("read"),
        "edited\n"
    );
    assert_eq!(s.repo.git(&["status", "--porcelain"]), "A  notes.txt");
}

#[test]
fn a_worktree_mid_operation_is_skipped() {
    let s = setup();
    // A merge stopped before its commit in the worktree.
    let run = |args: &[&str]| s.repo.command_in(&s.wt).args(args).run();
    run(&["switch", "--quiet", "-c", "side", "feature"]).expect("ok");
    fs::write(
        s.wt.join("side.txt"),
        "side
",
    )
    .expect("ok");
    run(&["add", "side.txt"]).expect("ok");
    run(&["commit", "--quiet", "-m", "side"]).expect("ok");
    run(&["switch", "--quiet", "feature"]).expect("ok");
    run(&["merge", "--quiet", "--no-ff", "--no-commit", "side"]).expect("ok");
    let (mut rt, key) = open(&s.repo);

    let (_, result) = fast_forward(&mut rt, &key);
    assert_eq!(moved(&result), ["main", "release"]);
    assert_eq!(result.skipped[0].branch, "feature");
    assert_eq!(
        result.skipped[0].reason,
        SkipReason::Operation(Operation::Merge)
    );
}

#[test]
fn a_branch_that_moved_since_the_refs_were_read_is_skipped() {
    let s = setup();
    let (mut rt, key) = open(&s.repo);
    // A commit of its own on `release`, made after the refs were read.
    s.repo.git(&["switch", "--quiet", "release"]);
    s.repo.commit("own.txt", "release's own\n", "release's own");
    let release = oid(&s.repo, "release");
    s.repo.git(&["switch", "--quiet", "main"]);

    let job = rt.fast_forward_branches(&key, &[]).expect("job");
    assert_eq!(finish(&mut rt, &key, Some(job)).map(|e| e.stderr), None);
    let result = rt
        .repo(&key)
        .expect("open")
        .fast_forwarded(job)
        .cloned()
        .expect("ok");
    assert_eq!(moved(&result), ["feature", "main"]);
    assert_eq!(result.skipped[0].branch, "release");
    assert_eq!(result.skipped[0].reason, SkipReason::NotBehind);
    assert_eq!(oid(&s.repo, "release"), release);
}

#[test]
fn undo_leaves_a_branch_that_moved_since_and_says_so() {
    let s = setup();
    let (mut rt, key) = open(&s.repo);
    let main = oid(&s.repo, "main");
    let (job, _) = fast_forward(&mut rt, &key);
    // `release` gets a commit after the fast-forward.
    s.repo.git(&["switch", "--quiet", "release"]);
    let release = s.repo.commit("own.txt", "later\n", "later");
    s.repo.git(&["switch", "--quiet", "main"]);
    settle(&mut rt, &key);

    let undo = rt.undo_fast_forward(&key, job);
    let err = finish(&mut rt, &key, undo).expect("the undo names what it left");
    assert_eq!(err.kind, GitErrorKind::Stale);
    assert!(err.stderr.contains("release"), "{}", err.stderr);
    assert_eq!(oid(&s.repo, "release"), release);
    assert_eq!(oid(&s.repo, "main"), main);
    // Trying again puts back nothing twice and still names `release`.
    let again = rt.undo_fast_forward(&key, job);
    let err = finish(&mut rt, &key, again).expect("still refused");
    assert!(err.stderr.contains("release"), "{}", err.stderr);
    assert_eq!(oid(&s.repo, "main"), main);
}

#[test]
fn nothing_to_fast_forward_starts_no_job() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.add_remote();
    let (rt, key) = open(&repo);
    assert!(candidates(&rt, &key).is_empty());
    assert_eq!(rt.fast_forward_branches(&key, &[]), None);
}

#[test]
fn only_the_branches_named_move() {
    let s = setup();
    let (mut rt, key) = open(&s.repo);
    let (main, feature) = (oid(&s.repo, "main"), oid(&s.repo, "feature"));
    let job = rt
        .fast_forward_branches(&key, &["release".to_owned(), "diverged".to_owned()])
        .expect("release is a candidate");
    if let Some(err) = finish(&mut rt, &key, Some(job)) {
        panic!("fast-forward failed: {err}");
    }
    let result = rt.repo(&key).expect("open").fast_forwarded(job).cloned();
    assert_eq!(moved(&result.expect("kept")), ["release"]);
    assert_eq!(oid(&s.repo, "release"), oid(&s.repo, "origin/release"));
    assert_eq!(oid(&s.repo, "main"), main);
    assert_eq!(oid(&s.repo, "feature"), feature);
    // A name that is no candidate (diverged) starts nothing on its own.
    assert_eq!(
        rt.fast_forward_branches(&key, &["diverged".to_owned()]),
        None
    );
}
