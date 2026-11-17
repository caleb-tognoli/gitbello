//! Revert and Reset to here through the runtime, on temporary
//! repositories: the revert commit and its conflicts, the reset check,
//! each reset mode with local changes, and undo.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::git::GitErrorKind;
use gitbello_core::ops::RefOp;
use gitbello_core::repo::Operation;
use gitbello_core::reset::{ResetCheck, ResetMode};
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{ok, open, outcome, poll_until, settle};
use support::TestRepo;

/// `main` with `base` pushed to a remote, then `add a`, `add b`, `add c`
/// (one file each) not pushed.
fn repo() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    repo.add_remote();
    repo.commit("a.txt", "a\n", "add a");
    repo.commit("b.txt", "b\n", "add b");
    repo.commit("c.txt", "c\n", "add c");
    repo
}

fn oid(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev])
}

fn read(repo: &TestRepo, file: &str) -> Option<String> {
    fs::read_to_string(repo.path().join(file))
        .ok()
        .map(|t| t.replace("\r\n", "\n"))
}

/// `git status --porcelain` lines, sorted.
fn status(repo: &TestRepo) -> Vec<String> {
    let out = repo
        .try_git(&["status", "--porcelain"])
        .expect("git status");
    let mut lines: Vec<String> = out.stdout_text().lines().map(str::to_owned).collect();
    lines.sort();
    lines
}

fn check(rt: &mut Runtime, key: &Path, target: &str) -> Option<ResetCheck> {
    rt.load_reset_check(key, target).expect("the check starts");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::ResetCheckLoaded { target: t, .. } if t == target))
    });
    rt.repo(key).expect("open").reset_check().cloned()
}

fn reset(rt: &mut Runtime, key: &Path, target: &str, mode: ResetMode) {
    ok(rt, key, |rt| rt.reset_head(key, target, mode));
    settle(rt, key);
}

fn undo(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        rt.repo(key).and_then(|s| s.rebase_undo()).is_some()
    });
    ok(rt, key, |rt| rt.undo_rebase(key));
    settle(rt, key);
}

#[test]
fn reverts_commits_merges_and_stops_at_conflicts() {
    let repo = repo();
    repo.branch("side");
    repo.checkout("side");
    repo.commit("m.txt", "m\n", "merged in");
    repo.checkout("main");
    let merge = repo.merge("side", "a merge");
    repo.commit("a.txt", "a2\n", "edit a");
    let (mut rt, key) = open(&repo);

    let b = oid(&repo, "HEAD~3");
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Revert { commit: b })
    });
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Revert \"add b\"");
    assert_eq!(read(&repo, "b.txt"), None);
    assert!(status(&repo).is_empty(), "{:?}", status(&repo));

    // A merge reverts against its first parent.
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Revert { commit: merge })
    });
    assert_eq!(read(&repo, "m.txt"), None);

    // `add a` was edited since: the revert stops at a conflict.
    let a = oid(&repo, "HEAD~6");
    let err = outcome(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Revert { commit: a })
    })
    .expect("conflict");
    assert_eq!(err.kind, GitErrorKind::Conflict, "{err}");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).unwrap().operation() == Some(Operation::Revert)
    });
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Abort(Operation::Revert))
    });
    assert_eq!(rt.repo(&key).unwrap().operation(), None);
    assert_eq!(read(&repo, "a.txt").as_deref(), Some("a2\n"));
}

#[test]
fn checks_what_a_reset_leaves_gains_and_pushed() {
    let repo = repo();
    repo.branch("other");
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);

    let base = oid(&repo, "HEAD~3");
    let back = check(&mut rt, &key, &base).unwrap();
    assert_eq!((back.leaving, back.gaining, back.pushed), (3, 0, 0));
    assert_eq!(back.oid, base);

    // Back past the pushed commit.
    repo.git(&["push", "--quiet", "origin", "main"]);
    settle(&mut rt, &key);
    let head = repo.head();
    poll_until(&mut rt, |rt, _| !rt.repo(&key).unwrap().is_outgoing(&head));
    let a = oid(&repo, "HEAD~2");
    let pushed = check(&mut rt, &key, &a).unwrap();
    assert_eq!((pushed.leaving, pushed.pushed), (2, 2));

    // Onto another line of history.
    repo.checkout("other");
    repo.git(&["reset", "--quiet", "--hard", &base]);
    let side = repo.commit("s.txt", "s\n", "side");
    repo.checkout("main");
    settle(&mut rt, &key);
    let across = check(&mut rt, &key, &side).unwrap();
    assert_eq!((across.leaving, across.gaining), (3, 1));

    assert!(check(&mut rt, &key, "no-such-commit").is_none());
}

#[test]
fn resets_keeping_changes_and_undoes() {
    let repo = repo();
    repo.write("base.txt", "edited\n");
    let (mut rt, key) = open(&repo);
    let before = repo.head();
    let a = oid(&repo, "HEAD~2");

    // Keep changes: b and c become untracked, the edit stays unstaged.
    reset(&mut rt, &key, &a, ResetMode::KeepChanges);
    assert_eq!(repo.head(), a);
    assert_eq!(status(&repo), [" M base.txt", "?? b.txt", "?? c.txt"]);
    let undo_info = rt.repo(&key).unwrap().rebase_undo().cloned().unwrap();
    assert_eq!(undo_info.branch, "main");
    assert_eq!(undo_info.before, before);
    undo(&mut rt, &key);
    assert_eq!(repo.head(), before);
    assert_eq!(status(&repo), [" M base.txt"]);

    // Keep staged: what b and c added stays staged.
    reset(&mut rt, &key, &a, ResetMode::KeepStaged);
    assert_eq!(status(&repo), [" M base.txt", "A  b.txt", "A  c.txt"]);
    undo(&mut rt, &key);
    assert_eq!(repo.head(), before);
    assert_eq!(status(&repo), [" M base.txt"]);
}

#[test]
fn discarding_shelves_local_changes_and_undo_restores_them() {
    let repo = repo();
    repo.write("base.txt", "edited\n");
    repo.write("new.txt", "untracked\n");
    let (mut rt, key) = open(&repo);
    let before = repo.head();
    let base = oid(&repo, "HEAD~3");

    reset(&mut rt, &key, &base, ResetMode::Discard);
    assert_eq!(repo.head(), base);
    assert!(status(&repo).is_empty(), "{:?}", status(&repo));
    assert_eq!(read(&repo, "c.txt"), None);
    let shelf = repo.git(&["stash", "list", "--format=%s"]);
    assert!(shelf.contains("Before reset to"), "{shelf}");

    undo(&mut rt, &key);
    assert_eq!(repo.head(), before);
    assert_eq!(read(&repo, "base.txt").as_deref(), Some("edited\n"));
    assert_eq!(read(&repo, "new.txt").as_deref(), Some("untracked\n"));
    assert_eq!(read(&repo, "c.txt").as_deref(), Some("c\n"));
    assert_eq!(repo.git(&["stash", "list"]), "");
}

#[test]
fn resets_a_detached_head_and_offers_undo_until_head_moves() {
    let repo = repo();
    repo.git(&["checkout", "--quiet", "--detach"]);
    let (mut rt, key) = open(&repo);
    let a = oid(&repo, "HEAD~2");

    reset(&mut rt, &key, &a, ResetMode::KeepChanges);
    assert_eq!(repo.head(), a);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    assert_eq!(rt.repo(&key).unwrap().rebase_undo().unwrap().branch, "");

    // A new commit on top: the reset can no longer be undone.
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "on top"]);
    settle(&mut rt, &key);
    assert!(rt.repo(&key).unwrap().rebase_undo().is_none());
}
