//! Revert and Reset to here through the runtime, on temporary
//! repositories: the revert commit and its conflicts, reverting and
//! cherry-picking several commits as one undoable run, the reset check,
//! each reset mode with local changes, and undo.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::git::GitErrorKind;
use gitbello_core::merge::{FileChoice, RunDone};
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
    // Built, not committed: the merges some tests build on it need a
    // history made by builders.
    let mut b = repo.build();
    b.commit("base.txt", "base\n", "base");
    b.finish();
    repo.add_remote();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "add a");
    b.commit("b.txt", "b\n", "add b");
    b.commit("c.txt", "c\n", "add c");
    b.finish();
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
    ok(rt, key, |rt| {
        rt.reset_head(key, target, mode, "Target subject")
    });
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
    let mut b = repo.build();
    b.branch("side");
    b.switch("side");
    b.commit("m.txt", "m\n", "merged in");
    b.switch("main");
    let merge = b.merge("side", "a merge", &[]);
    b.commit("a.txt", "a2\n", "edit a");
    let built = b.finish();
    let merge = built.oid(merge);
    let (mut rt, key) = open(&repo);

    let b = oid(&repo, "HEAD~3");
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Revert { commits: vec![b] })
    });
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Revert \"add b\"");
    assert_eq!(read(&repo, "b.txt"), None);
    assert!(status(&repo).is_empty(), "{:?}", status(&repo));

    // A merge reverts against its first parent.
    ok(&mut rt, &key, |rt| {
        rt.ref_op(
            &key,
            RefOp::Revert {
                commits: vec![merge],
            },
        )
    });
    assert_eq!(read(&repo, "m.txt"), None);

    // `add a` was edited since: the revert stops at a conflict.
    let a = oid(&repo, "HEAD~6");
    let err = outcome(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Revert { commits: vec![a] })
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
    // One commit reverted is undone as a commit, not as a run.
    assert!(rt
        .repo(&key)
        .unwrap()
        .rebase_undo()
        .is_none_or(|u| u.run.is_none()));
}

/// The run's undo once it is offered.
fn run_undo(rt: &mut Runtime, key: &Path) -> Option<RunDone> {
    poll_until(rt, |rt, _| {
        rt.repo(key).and_then(|s| s.rebase_undo()).is_some()
    });
    rt.repo(key)
        .and_then(|s| s.rebase_undo())
        .and_then(|u| u.run)
}

/// The subjects of the last `n` commits, newest first.
fn subjects(repo: &TestRepo, n: usize) -> Vec<String> {
    repo.git(&["log", &format!("-{n}"), "--format=%s"])
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_run_stopped_by_a_conflict_is_undone_whole_once_committed() {
    let repo = repo();
    let mut b = repo.build();
    b.commit("x.txt", "1\n", "add x");
    b.commit("x.txt", "2\n", "edit x");
    b.commit("y.txt", "y\n", "add y");
    b.commit("x.txt", "3\n", "edit x again");
    b.finish();
    let (mut rt, key) = open(&repo);
    let before = repo.head();
    let commits = vec![oid(&repo, "HEAD~2"), oid(&repo, "HEAD~1")];

    // "add y" comes off first; "edit x" conflicts with "edit x again".
    let err = outcome(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Revert { commits })
    })
    .expect("conflict");
    assert_eq!(err.kind, GitErrorKind::Conflict, "{err}");
    assert_eq!(subjects(&repo, 1), ["Revert \"add y\""]);
    poll_until(&mut rt, |rt, _| {
        let state = rt.repo(&key).unwrap();
        state.operation() == Some(Operation::Revert)
            && state.status().is_some_and(|s| s.has_conflicts())
    });
    assert!(rt
        .repo(&key)
        .unwrap()
        .rebase_undo()
        .is_none_or(|u| u.run.is_none()));

    // The commit box commits the resolved revert, which ends the run.
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("x.txt"), FileChoice::Theirs)
    });
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.commit(&key, "Revert \"edit x\"\n".into(), false)
    });
    assert_eq!(rt.repo(&key).unwrap().operation(), None);
    let run = run_undo(&mut rt, &key).expect("the run is offered");
    assert_eq!((run.operation, run.count), (Operation::Revert, 2));

    undo(&mut rt, &key);
    assert_eq!(repo.head(), before);
    assert_eq!(read(&repo, "x.txt").as_deref(), Some("3\n"));
}

/// A `topic` branch whose "topic edits a" conflicts with `main`.
fn topic(repo: &TestRepo) {
    let mut b = repo.build();
    b.branch("topic");
    b.switch("topic");
    b.commit("t1.txt", "t1\n", "topic one");
    b.commit("a.txt", "topic a\n", "topic edits a");
    b.commit("t3.txt", "t3\n", "topic three");
    b.switch("main");
    b.commit("a.txt", "main a\n", "main edits a");
    b.finish();
}

/// Cherry-picks `revs` and waits for the run to stop on the conflict.
fn pick_to_the_conflict(rt: &mut Runtime, key: &Path, repo: &TestRepo, revs: [&str; 3]) {
    let commits: Vec<String> = revs.iter().map(|rev| oid(repo, rev)).collect();
    let err = outcome(rt, key, |rt| {
        rt.ref_op(
            key,
            RefOp::CherryPick {
                commits,
                no_commit: false,
                record_origin: false,
            },
        )
    })
    .expect("conflict");
    assert_eq!(err.kind, GitErrorKind::Conflict, "{revs:?}: {err}");
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|state| {
            state.operation() == Some(Operation::CherryPick)
                && state.status().is_some_and(|s| s.has_conflicts())
        })
    });
}

/// A cherry-pick run stopped by "topic edits a" is offered as one undo,
/// which takes every commit it made back: continued past the conflict,
/// skipping it, and ending on the skip.
#[test]
fn a_cherry_pick_run_past_a_conflict_is_undone_whole() {
    let repo = repo();
    topic(&repo);
    let (mut rt, key) = open(&repo);
    let before = repo.head();

    // Case: resolved, then Continue commits it and picks the rest.
    pick_to_the_conflict(&mut rt, &key, &repo, ["topic~2", "topic~1", "topic"]);
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("a.txt"), FileChoice::Theirs)
    });
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| rt.continue_operation(&key, None));
    assert_eq!(
        subjects(&repo, 3),
        ["topic three", "topic edits a", "topic one"],
        "continued"
    );
    let run = run_undo(&mut rt, &key).expect("the run is offered");
    assert_eq!(
        (run.operation, run.count),
        (Operation::CherryPick, 3),
        "continued"
    );
    undo(&mut rt, &key);
    assert_eq!(repo.head(), before, "continued: undone");
    assert_eq!(read(&repo, "a.txt").as_deref(), Some("main a\n"));

    // Case: Skip drops the conflicting commit and picks whatever is left,
    // in the middle of the run and at its end.
    for revs in [
        ["topic~2", "topic~1", "topic"],
        ["topic~2", "topic", "topic~1"],
    ] {
        pick_to_the_conflict(&mut rt, &key, &repo, revs);
        ok(&mut rt, &key, |rt| rt.skip_operation(&key));
        poll_until(&mut rt, |rt, _| {
            rt.repo(&key)
                .is_some_and(|state| state.operation().is_none())
        });
        assert_eq!(
            subjects(&repo, 2),
            ["topic three", "topic one"],
            "skipped: {revs:?}"
        );
        let run = run_undo(&mut rt, &key).expect("the run is offered");
        assert_eq!(
            (run.operation, run.count),
            (Operation::CherryPick, 2),
            "skipped: {revs:?}"
        );
        undo(&mut rt, &key);
        assert_eq!(repo.head(), before, "skipped: {revs:?}: undone");
        assert_eq!(read(&repo, "a.txt").as_deref(), Some("main a\n"));
        assert_eq!(read(&repo, "t1.txt"), None, "skipped: {revs:?}");
        assert_eq!(read(&repo, "t3.txt"), None, "skipped: {revs:?}");
    }
}

/// Each run or reset is undone before the next, on one repository:
/// several commits reverted newest first as one run, Reset to here
/// keeping changes and keeping them staged, and discarding them onto a
/// shelf that undo restores.
#[test]
fn reverts_and_resets_and_undoes_each() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    let before = repo.head();
    let a = oid(&repo, "HEAD~2");
    let base = oid(&repo, "HEAD~3");

    // Case: three commits reverted, oldest first as Compare lists them.
    let commits = vec![a.clone(), oid(&repo, "HEAD~1"), before.clone()];
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Revert { commits })
    });
    assert_eq!(
        subjects(&repo, 3),
        ["Revert \"add a\"", "Revert \"add b\"", "Revert \"add c\""],
        "reverts"
    );
    assert_eq!((read(&repo, "a.txt"), read(&repo, "c.txt")), (None, None));
    let run = run_undo(&mut rt, &key).expect("the run is offered");
    assert_eq!(
        (run.operation, run.count),
        (Operation::Revert, 3),
        "reverts"
    );
    undo(&mut rt, &key);
    assert_eq!(repo.head(), before, "reverts: undone");
    assert_eq!(read(&repo, "a.txt").as_deref(), Some("a\n"));
    assert!(rt.repo(&key).unwrap().rebase_undo().is_none(), "reverts");

    // Case: Keep changes: b and c become untracked, the edit stays
    // unstaged.
    repo.write("base.txt", "edited\n");
    settle(&mut rt, &key);
    reset(&mut rt, &key, &a, ResetMode::KeepChanges);
    assert_eq!(repo.head(), a, "keep changes");
    assert_eq!(
        status(&repo),
        [" M base.txt", "?? b.txt", "?? c.txt"],
        "keep changes"
    );
    // The undo is offered once HEAD's info reloads, a moment after the refs.
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    let undo_info = rt.repo(&key).unwrap().rebase_undo().cloned().unwrap();
    assert_eq!(undo_info.branch, "main", "keep changes: undo");
    assert_eq!(undo_info.before, before, "keep changes: undo");
    undo(&mut rt, &key);
    assert_eq!(repo.head(), before, "keep changes: undone");
    assert_eq!(status(&repo), [" M base.txt"], "keep changes: undone");

    // Case: Keep staged: what b and c added stays staged.
    reset(&mut rt, &key, &a, ResetMode::KeepStaged);
    assert_eq!(
        status(&repo),
        [" M base.txt", "A  b.txt", "A  c.txt"],
        "keep staged"
    );
    undo(&mut rt, &key);
    assert_eq!(repo.head(), before, "keep staged: undone");
    assert_eq!(status(&repo), [" M base.txt"], "keep staged: undone");

    // Case: Discard shelves the local changes; undo restores them.
    repo.write("new.txt", "untracked\n");
    settle(&mut rt, &key);
    reset(&mut rt, &key, &base, ResetMode::Discard);
    assert_eq!(repo.head(), base, "discard");
    assert!(status(&repo).is_empty(), "discard: {:?}", status(&repo));
    assert_eq!(read(&repo, "c.txt"), None, "discard");
    let shelf = repo.git(&["stash", "list", "--format=%s"]);
    assert!(shelf.contains("Before reset to"), "discard: {shelf}");
    undo(&mut rt, &key);
    assert_eq!(repo.head(), before, "discard: undone");
    assert_eq!(read(&repo, "base.txt").as_deref(), Some("edited\n"));
    assert_eq!(read(&repo, "new.txt").as_deref(), Some("untracked\n"));
    assert_eq!(read(&repo, "c.txt").as_deref(), Some("c\n"));
    assert_eq!(repo.git(&["stash", "list"]), "", "discard: shelf dropped");
}

/// The reset check (what a reset leaves, gains and has pushed), then a
/// detached HEAD reset, whose undo is offered until HEAD moves.
#[test]
fn checks_a_reset_and_resets_a_detached_head() {
    let repo = repo();
    repo.branch("other");
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);

    // Case: back three commits.
    let base = oid(&repo, "HEAD~3");
    let back = check(&mut rt, &key, &base).unwrap();
    assert_eq!(
        (back.leaving, back.gaining, back.pushed),
        (3, 0, 0),
        "check: back"
    );
    assert_eq!(back.oid, base, "check: back");

    // Case: back past the pushed commit.
    repo.git(&["push", "--quiet", "origin", "main"]);
    settle(&mut rt, &key);
    let head = repo.head();
    poll_until(&mut rt, |rt, _| !rt.repo(&key).unwrap().is_outgoing(&head));
    let a = oid(&repo, "HEAD~2");
    let pushed = check(&mut rt, &key, &a).unwrap();
    assert_eq!((pushed.leaving, pushed.pushed), (2, 2), "check: pushed");

    // Case: onto another line of history.
    repo.checkout("other");
    repo.git(&["reset", "--quiet", "--hard", &base]);
    let side = repo.commit("s.txt", "s\n", "side");
    repo.checkout("main");
    settle(&mut rt, &key);
    let across = check(&mut rt, &key, &side).unwrap();
    assert_eq!((across.leaving, across.gaining), (3, 1), "check: across");
    assert!(
        check(&mut rt, &key, "no-such-commit").is_none(),
        "check: no such commit"
    );

    // Case: a detached HEAD resets; the undo names no branch, and goes
    // once a new commit sits on top.
    repo.git(&["checkout", "--quiet", "--detach"]);
    settle(&mut rt, &key);
    reset(&mut rt, &key, &a, ResetMode::KeepChanges);
    assert_eq!(repo.head(), a, "detached");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    assert_eq!(
        rt.repo(&key).unwrap().rebase_undo().unwrap().branch,
        "",
        "detached: no branch"
    );
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "on top"]);
    settle(&mut rt, &key);
    assert!(
        rt.repo(&key).unwrap().rebase_undo().is_none(),
        "detached: no undo after a commit on top"
    );
}
