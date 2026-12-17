//! Restack on temporary repositories: across worktrees, what blocks it (a
//! dirty or busy worktree, never touched), a squash-merged parent, a base
//! that moved (local and on the remote), an amended lower branch, a fork,
//! conflicts (Continue, a second conflict, a branch checked out nowhere,
//! Skip, Abort), undo (and undo refused after another move), a stale check,
//! the single-branch scope, kept authors, dropped empty commits and
//! `rebase.updateRefs`. Tests that share a setup walk their cases in turn,
//! each case a labelled block whose asserts name it.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::ops::RefOp;
use gitbello_core::repo::Operation;
use gitbello_core::restack::{BlockReason, RestackCheck, RestackScope, Restacked, RowState};
use gitbello_core::runtime::{
    check_restack, continue_restack, read_restack_state, read_stacks, record_stack_links,
    restack_job, undo_restack_job,
};
use support::rt::{open, poll_until, settle, succeed};
use support::{path_arg, TestRepo};

const REBASE: Operation = Operation::Rebase { interactive: false };

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn cancel() -> CancelToken {
    CancelToken::new()
}

fn oid(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev])
}

/// The commits `revs` name, in order, read with one git call.
fn tips(repo: &TestRepo, revs: &[&str]) -> Vec<String> {
    let mut args = vec!["rev-parse"];
    args.extend_from_slice(revs);
    repo.git(&args).lines().map(str::to_owned).collect()
}

const CHAIN: [&str; 3] = ["feat-a", "feat-b", "feat-c"];

fn is_ancestor(repo: &TestRepo, ancestor: &str, of: &str) -> bool {
    repo.try_git(&["merge-base", "--is-ancestor", ancestor, of])
        .is_ok()
}

fn config(repo: &TestRepo, key: &str) -> Option<String> {
    repo.try_git(&["config", "--local", "--get", key])
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// Reads the stacks and records the links they inferred.
fn record(repo: &TestRepo) {
    let stacks = read_stacks(&backend(repo), repo.path(), &cancel()).expect("read");
    record_stack_links(&backend(repo), repo.path(), &stacks.pending, &cancel()).expect("record");
}

/// `main` (base.txt) → feat-a (a.txt) → feat-b (b.txt) → feat-c (c.txt),
/// links recorded, `main` checked out.
fn chain() -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("base.txt", "base\n", "base");
    b.switch_new("feat-a");
    b.commit("a.txt", "a\n", "a1");
    b.switch_new("feat-b");
    b.commit("b.txt", "b\n", "b1");
    b.switch_new("feat-c");
    b.commit("c.txt", "c\n", "c1");
    b.switch("main");
    b.finish();
    record(&repo);
    repo
}

/// `git worktree add <sibling> <branch>` of an existing branch.
fn worktree(repo: &TestRepo, branch: &str, dir: &str) -> PathBuf {
    let path = repo.sibling(dir);
    repo.git(&["worktree", "add", "--quiet", &path_arg(&path), branch]);
    path
}

fn git_in(repo: &TestRepo, dir: &Path, args: &[&str]) -> String {
    let out = repo
        .command_in(dir)
        .args(args)
        .run()
        .unwrap_or_else(|e| panic!("git {args:?} in {}: {e}", dir.display()));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Commits `file` with `content` in the worktree at `dir`.
fn commit_in(repo: &TestRepo, dir: &Path, file: &str, content: &str, message: &str) {
    fs::write(dir.join(file), content).expect("write");
    git_in(repo, dir, &["add", file]);
    git_in(repo, dir, &["commit", "--quiet", "-m", message]);
}

fn check(repo: &TestRepo, branch: &str) -> RestackCheck {
    check_in(repo, repo.path(), branch, RestackScope::Stack)
}

fn check_in(repo: &TestRepo, dir: &Path, branch: &str, scope: RestackScope) -> RestackCheck {
    check_restack(&backend(repo), dir, branch, scope, &cancel()).expect("check")
}

fn apply_in(repo: &TestRepo, dir: &Path, check: &RestackCheck) -> Restacked {
    restack_job(&backend(repo), dir, check, &cancel()).expect("restack")
}

fn undo(repo: &TestRepo, done: &Restacked) {
    undo_restack_job(&backend(repo), repo.path(), done, &cancel()).expect("undo");
}

fn row_state<'a>(check: &'a RestackCheck, branch: &str) -> &'a RowState {
    &check
        .row(branch)
        .unwrap_or_else(|| panic!("no row {branch}: {check:#?}"))
        .state
}

fn moved(done: &Restacked) -> Vec<&str> {
    done.moves.iter().map(|m| m.branch.as_str()).collect()
}

/// Each branch sits on the one below: main ⊂ a ⊂ b ⊂ c.
fn assert_stacked(repo: &TestRepo, chain: &[&str]) {
    for pair in chain.windows(2) {
        assert!(
            is_ancestor(repo, pair[0], pair[1]),
            "{} is not in {}",
            pair[0],
            pair[1]
        );
    }
}

fn paused_state(repo: &TestRepo) -> bool {
    read_restack_state(&backend(repo), repo.path(), &cancel())
        .expect("state")
        .is_some()
}

/// Moves `main` on with a commit (from the main worktree, on main).
fn move_main(repo: &TestRepo, file: &str, content: &str) -> String {
    repo.commit(file, content, &format!("main {file}"))
}

/// A chain that is up to date, then blocked by a worktree with local
/// changes and by one in the middle of a cherry-pick: nothing moves, and the
/// blocking worktree is never touched.
#[test]
fn an_up_to_date_or_blocked_chain_moves_nothing() {
    let repo = chain();
    let wb = worktree(&repo, "feat-b", "wt b");

    // Case: up to date.
    let check = self::check(&repo, "feat-b");
    assert!(check.up_to_date(), "up to date: {check:#?}");
    assert!(!check.can_apply(), "up to date: nothing to apply");

    // Case: local changes in wt b block the check and the job.
    fs::write(wb.join("b.txt"), "edited\n").unwrap();
    move_main(&repo, "m.txt", "m\n");
    let before = tips(&repo, &CHAIN);
    let check = self::check(&repo, "feat-a");
    assert_eq!(check.blockers.len(), 1, "local changes: {check:#?}");
    let blocker = &check.blockers[0];
    assert_eq!(blocker.branch, "feat-b", "local changes: the blocker");
    assert_eq!(blocker.reason, BlockReason::LocalChanges, "local changes");
    assert!(!check.can_apply(), "local changes: greyed");
    let err = restack_job(&backend(&repo), repo.path(), &check, &cancel()).unwrap_err();
    assert_eq!(err.kind, GitErrorKind::LocalChanges, "local changes: {err}");
    assert!(err.stderr.contains("wt b has local changes"), "{err}");
    assert_eq!(tips(&repo, &CHAIN), before, "local changes: nothing moved");
    assert_eq!(fs::read_to_string(wb.join("b.txt")).unwrap(), "edited\n");
    assert!(!wb.join("m.txt").exists(), "local changes: wt b untouched");

    // Case: a cherry-pick stopped in wt b blocks. A commit adding b.txt
    // differently, made in a detached worktree, conflicts there.
    git_in(&repo, &wb, &["checkout", "--", "b.txt"]);
    let other = repo.sibling("other");
    repo.git(&[
        "worktree",
        "add",
        "--quiet",
        "--detach",
        &path_arg(&other),
        "feat-a",
    ]);
    commit_in(&repo, &other, "b.txt", "other\n", "other b");
    let pick = git_in(&repo, &other, &["rev-parse", "HEAD"]);
    assert!(repo
        .command_in(&wb)
        .args(["cherry-pick", &pick])
        .run()
        .is_err());
    let check = self::check(&repo, "feat-a");
    let blocker = check
        .blockers
        .iter()
        .find(|b| b.branch == "feat-b")
        .unwrap_or_else(|| panic!("operation: {check:#?}"));
    assert_eq!(
        blocker.reason,
        BlockReason::Operation(Operation::CherryPick),
        "operation"
    );
}

/// Restacks a chain across worktrees (their files follow), then refuses an
/// undo once a branch moved since, and a check that went stale.
#[test]
fn restacks_across_worktrees_then_refuses_a_stale_undo_or_check() {
    let repo = chain();
    let wa = worktree(&repo, "feat-a", "wt a");
    let wb = worktree(&repo, "feat-b", "wt b");

    // Case: across worktrees. Untracked files alone don't block.
    fs::write(wa.join("notes.txt"), "mine\n").unwrap();
    let main_tip = move_main(&repo, "m.txt", "m\n");
    let check = self::check(&repo, "feat-b");
    assert!(check.blockers.is_empty(), "across: {check:#?}");
    assert!(check.conflict.is_none(), "across: no conflict");
    for b in CHAIN {
        assert_eq!(*row_state(&check, b), RowState::Moves, "across: {b}");
        assert_eq!(check.row(b).unwrap().commits, 1, "across: {b}");
    }
    assert_eq!(check.row("feat-a").unwrap().onto, "main");
    assert_eq!(check.row("feat-b").unwrap().onto, "feat-a");
    assert_eq!(check.worktrees_moving().len(), 2, "across: worktrees");
    assert!(check.can_apply());
    assert!(
        !is_ancestor(&repo, &main_tip, "feat-a"),
        "across: the check moved nothing"
    );
    let done = apply_in(&repo, repo.path(), &check);
    assert_eq!(moved(&done), CHAIN, "across: moved");
    assert!(done.paused.is_none());
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert_eq!(repo.git(&["rev-list", "--count", "main..feat-c"]), "3");
    // The worktrees' files moved with their branch; the untracked file stays.
    assert!(wa.join("m.txt").exists(), "across: wt a follows");
    assert!(wb.join("m.txt").exists(), "across: wt b follows");
    assert_eq!(fs::read_to_string(wa.join("notes.txt")).unwrap(), "mine\n");
    assert_eq!(
        git_in(
            &repo,
            &wb,
            &["status", "--porcelain", "--untracked-files=no"]
        ),
        ""
    );
    // Links point at the parents' new tips.
    let new = tips(&repo, &CHAIN);
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParentTip"),
        Some(new[0].clone())
    );
    assert_eq!(
        config(&repo, "branch.feat-c.gitbelloParentTip"),
        Some(new[1].clone())
    );
    assert!(self::check(&repo, "feat-c").up_to_date(), "across: done");

    // Case: undo refused, naming a branch that moved since.
    repo.checkout("feat-c");
    repo.commit("c2.txt", "c2\n", "c2");
    repo.checkout("main");
    let err = undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).unwrap_err();
    assert_eq!(err.kind, GitErrorKind::Stale, "stale undo");
    assert!(err.stderr.contains("feat-c"), "stale undo: {err}");
    assert_eq!(
        tips(&repo, &["feat-a", "feat-b"]),
        new[..2],
        "stale undo: nothing moved"
    );

    // Case: a check that went stale (feat-b moved in its worktree since).
    move_main(&repo, "m2.txt", "m2\n");
    let check = self::check(&repo, "feat-a");
    commit_in(&repo, &wb, "b2.txt", "b2\n", "b2");
    let err = restack_job(&backend(&repo), repo.path(), &check, &cancel()).unwrap_err();
    assert_eq!(err.kind, GitErrorKind::Stale, "stale check: {err}");
}

#[test]
fn a_squash_merged_parent_sends_its_children_onto_the_base() {
    let repo = chain();
    let old_a = oid(&repo, "feat-a");
    repo.git(&["merge", "--squash", "--quiet", "feat-a"]);
    repo.git(&["commit", "--quiet", "-m", "squash a"]);

    let check = check(&repo, "feat-b");
    assert_eq!(check.merged, ["feat-a"]);
    assert!(check.row("feat-a").is_none());
    let b = check.row("feat-b").unwrap();
    assert_eq!(b.state, RowState::Moves);
    assert_eq!(b.onto, "main");
    assert_eq!(b.leaves_parent.as_deref(), Some("feat-a"));
    assert_eq!(b.commits, 1);

    let done = apply_in(&repo, repo.path(), &check);
    assert_eq!(moved(&done), ["feat-b", "feat-c"]);
    assert_eq!(done.merged, ["feat-a"]);
    assert_eq!(oid(&repo, "feat-b^"), oid(&repo, "main"));
    assert!(!is_ancestor(&repo, &old_a, "feat-b"));
    assert_stacked(&repo, &["main", "feat-b", "feat-c"]);
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParent").as_deref(),
        Some("main")
    );
    // feat-b is now a bottom on main and feat-a is no parent again.
    let stacks = read_stacks(&backend(&repo), repo.path(), &cancel()).unwrap();
    let stack = stacks.stack_of("feat-c").expect("feat-c stacked");
    assert!(stack.member("feat-a").is_none(), "{stacks:#?}");
    assert!(stack.member("feat-c").unwrap().state.up_to_date());

    // Undo puts the branches and the links back.
    undo(&repo, &done);
    assert!(is_ancestor(&repo, &old_a, "feat-b"));
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParent").as_deref(),
        Some("feat-a")
    );
}

#[test]
fn a_base_only_behind_its_remote_restacks_onto_the_remote() {
    let repo = chain();
    let remote = repo.add_remote();
    let other = repo.clone_remote(&remote, "other");
    repo.push_from(&other, "r.txt", "r\n", "remote work");
    repo.git(&["fetch", "--quiet", "origin"]);
    let main_before = oid(&repo, "main");

    let check = check(&repo, "feat-c");
    assert_eq!(check.onto, "origin/main");
    assert_eq!(*row_state(&check, "feat-a"), RowState::Moves);
    apply_in(&repo, repo.path(), &check);
    assert!(is_ancestor(&repo, "origin/main", "feat-a"));
    assert_stacked(&repo, &["origin/main", "feat-a", "feat-b", "feat-c"]);
    assert_eq!(oid(&repo, "main"), main_before);
}

/// An amended lower branch takes the branches above along; then, with
/// main holding feat-b's change, a restack keeps authors and messages and
/// drops the commit already there.
#[test]
fn an_amended_branch_takes_the_rest_along_and_restacks_keep_authors() {
    let repo = chain();

    // Case: feat-a amended.
    let old_a = oid(&repo, "feat-a");
    repo.checkout("feat-a");
    repo.write("a.txt", "a amended\n");
    repo.git(&["commit", "--quiet", "-a", "--amend", "-m", "a1 amended"]);
    repo.checkout("main");
    let check = check(&repo, "feat-a");
    assert_eq!(*row_state(&check, "feat-a"), RowState::UpToDate, "amended");
    assert_eq!(*row_state(&check, "feat-b"), RowState::Moves, "amended");
    assert_eq!(check.row("feat-b").unwrap().commits, 1, "amended");
    let done = apply_in(&repo, repo.path(), &check);
    assert_eq!(moved(&done), ["feat-b", "feat-c"], "amended: moved");
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert!(!is_ancestor(&repo, &old_a, "feat-b"), "amended: old a left");
    assert_eq!(repo.git(&["rev-list", "--count", "feat-a..feat-c"]), "2");

    // Case: main gets b1's change, so feat-b's replay is empty and dropped
    // (a bottom's duplicates are left out before replaying, as git does).
    const WHO: &str = "--format=%cn|%an|%ae|%at|%B";
    let before = repo.git(&["log", "-1", WHO, "feat-c"]);
    repo.commit("b.txt", "b\n", "same as b1");
    let check = self::check(&repo, "feat-a");
    let b = check.row("feat-b").unwrap();
    assert_eq!((b.commits, b.dropped), (1, 1), "authors: b1 dropped");
    let done = apply_in(&repo, repo.path(), &check);
    assert!(moved(&done).contains(&"feat-b"), "authors: feat-b moved");
    assert_eq!(oid(&repo, "feat-b"), oid(&repo, "feat-a"));
    let after = repo.git(&["log", "-1", WHO, "feat-c"]);
    assert_eq!(after, before, "authors kept");
    assert!(after.starts_with("Ada Lövelace|"), "authors: committer");
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
}

#[test]
fn a_fork_moves_every_tip_and_undoes_as_one() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("base.txt", "base\n", "base");
    b.switch_new("feat-a");
    b.commit("a.txt", "a\n", "a1");
    b.switch_new("feat-b");
    b.commit("b.txt", "b\n", "b1");
    b.switch_new_at("feat-c", "feat-a");
    b.commit("c.txt", "c\n", "c1");
    b.switch("main");
    b.finish();
    record(&repo);
    let before = tips(&repo, &CHAIN);
    move_main(&repo, "m.txt", "m\n");

    let check = check(&repo, "feat-b");
    let rows: Vec<&str> = check.rows.iter().map(|r| r.branch.as_str()).collect();
    assert_eq!(rows, CHAIN);
    let done = apply_in(&repo, repo.path(), &check);
    assert_stacked(&repo, &["main", "feat-a", "feat-b"]);
    assert_stacked(&repo, &["main", "feat-a", "feat-c"]);
    assert!(done.can_undo());
    undo(&repo, &done);
    assert_eq!(tips(&repo, &CHAIN), before);
}

/// A chain whose `main` adds `b.txt` (and with `c`, `c.txt`) differently,
/// so feat-b's replay (and feat-c's) conflicts.
fn conflicting(c_too: bool) -> TestRepo {
    let repo = chain();
    move_main(&repo, "b.txt", "main's b\n");
    if c_too {
        move_main(&repo, "c.txt", "main's c\n");
    }
    repo
}

/// Resolves every conflicted file in `dir` with `content` and stages it.
fn resolve(repo: &TestRepo, dir: &Path, file: &str, content: &str) {
    fs::write(dir.join(file), content).expect("write the resolution");
    git_in(repo, dir, &["add", file]);
}

fn continue_rebase(repo: &TestRepo, dir: &Path) -> Option<Restacked> {
    backend(repo)
        .continue_operation(dir, REBASE, None, false, &cancel())
        .expect("continue");
    continue_restack(&backend(repo), dir, false, &cancel()).expect("carry on")
}

/// feat-b's replay conflicts in its own worktree: the Restack pauses there.
/// Continue carries on and one undo puts everything back; then Skip carries
/// on without the commit, and Abort keeps what moved, undoable.
#[test]
fn a_conflict_pauses_in_its_worktree_then_continue_skip_or_abort() {
    let repo = conflicting(false);
    let wb = worktree(&repo, "feat-b", "wt b");
    let start = tips(&repo, &CHAIN);

    // Case: pause, Continue, one undo.
    let check = self::check(&repo, "feat-a");
    assert_eq!(*row_state(&check, "feat-a"), RowState::Moves, "pause");
    assert!(
        matches!(row_state(&check, "feat-b"), RowState::Conflict(stop) if stop.subject == "b1"),
        "pause: feat-b stops at b1"
    );
    assert_eq!(
        *row_state(&check, "feat-c"),
        RowState::Waits("feat-b".into()),
        "pause: feat-c waits"
    );
    let conflict = check.conflict.clone().unwrap();
    assert_eq!(conflict.branch, "feat-b", "pause");
    assert!(!conflict.switches, "pause: runs in wt b");
    assert!(check.blockers.is_empty(), "pause: {check:#?}");
    let done = apply_in(&repo, repo.path(), &check);
    let paused = done.paused.clone().expect("paused");
    assert_eq!(paused.branch, "feat-b", "pause");
    assert_eq!(paused.onto, "feat-a", "pause");
    assert_eq!(paused.remaining, ["feat-c"], "pause");
    assert_eq!(moved(&done), ["feat-a"], "pause");
    assert!(!done.can_undo(), "pause: no undo while paused");
    assert!(paused_state(&repo), "pause: state written");
    // A Restack meanwhile is blocked.
    let again = self::check(&repo, "feat-a");
    assert!(
        again
            .blockers
            .iter()
            .any(|b| b.reason == BlockReason::Paused),
        "pause: another Restack is blocked"
    );
    // Continue in the main worktree does nothing: it is not that rebase.
    assert!(
        continue_restack(&backend(&repo), repo.path(), false, &cancel())
            .unwrap()
            .is_none(),
        "pause: not the main worktree's rebase"
    );
    resolve(&repo, &wb, "b.txt", "both\n");
    let done = continue_rebase(&repo, &wb).expect("carried on");
    assert!(done.paused.is_none(), "continue");
    assert_eq!(moved(&done), CHAIN, "continue: moved");
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert_eq!(fs::read_to_string(wb.join("b.txt")).unwrap(), "both\n");
    assert!(!paused_state(&repo), "continue: state removed");
    let new = tips(&repo, &CHAIN);
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParentTip"),
        Some(new[0].clone()),
        "continue: feat-b's link"
    );
    assert_eq!(
        config(&repo, "branch.feat-c.gitbelloParentTip"),
        Some(new[1].clone()),
        "continue: feat-c's link"
    );
    undo(&repo, &done);
    assert_eq!(tips(&repo, &CHAIN), start, "continue: one undo");
    assert_eq!(fs::read_to_string(wb.join("b.txt")).unwrap(), "b\n");

    // Case: Skip carries on without the skipped commit.
    apply_in(&repo, repo.path(), &self::check(&repo, "feat-a"));
    backend(&repo)
        .skip_operation(&wb, REBASE, &cancel())
        .expect("skip");
    let done = continue_restack(&backend(&repo), &wb, false, &cancel())
        .unwrap()
        .expect("carried on");
    assert!(done.paused.is_none(), "skip");
    assert_eq!(oid(&repo, "feat-b"), oid(&repo, "feat-a"), "skip: b1 gone");
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert_eq!(repo.git(&["rev-list", "--count", "feat-b..feat-c"]), "1");
    undo(&repo, &done);
    assert_eq!(tips(&repo, &CHAIN), start, "skip: undone");

    // Case: Abort keeps what moved, and undo puts it back.
    apply_in(&repo, repo.path(), &self::check(&repo, "feat-a"));
    backend(&repo)
        .ref_op(&wb, &RefOp::Abort(REBASE), &cancel())
        .expect("abort");
    let done = continue_restack(&backend(&repo), &wb, true, &cancel())
        .unwrap()
        .expect("ended");
    assert!(done.aborted, "abort");
    assert_eq!(moved(&done), ["feat-a"], "abort: feat-a moved");
    let now = tips(&repo, &CHAIN);
    assert_ne!(now[0], start[0], "abort: feat-a moved");
    assert_eq!(now[1..], start[1..], "abort: the rest stayed");
    assert!(!paused_state(&repo), "abort: state removed");
    assert!(done.can_undo(), "abort: undoable");
    undo(&repo, &done);
    assert_eq!(oid(&repo, "feat-a"), start[0], "abort: undone");
}

#[test]
fn a_second_conflict_pauses_again_and_switches_back_after() {
    let repo = conflicting(true);
    let wb = worktree(&repo, "feat-b", "wt b");

    let done = apply_in(&repo, repo.path(), &check(&repo, "feat-a"));
    assert_eq!(done.paused.as_ref().unwrap().branch, "feat-b");
    resolve(&repo, &wb, "b.txt", "both b\n");
    let done = continue_rebase(&repo, &wb).expect("carried on");
    // feat-c is checked out nowhere: wt b switches to it.
    let paused = done.paused.clone().expect("second pause");
    assert_eq!(paused.branch, "feat-c");
    assert!(paused.worktree.ends_with("wt b"));
    assert!(paused.remaining.is_empty());
    assert_eq!(git_in(&repo, &wb, &["branch", "--show-current"]), "");
    resolve(&repo, &wb, "c.txt", "both c\n");
    let done = continue_rebase(&repo, &wb).expect("done");
    assert!(done.paused.is_none());
    assert!(done.stayed.is_empty());
    assert_eq!(moved(&done), CHAIN);
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    // Back on its own branch.
    assert_eq!(git_in(&repo, &wb, &["branch", "--show-current"]), "feat-b");
    assert_eq!(
        git_in(&repo, &wb, &["rev-parse", "HEAD"]),
        oid(&repo, "feat-b")
    );
    undo(&repo, &done);
    assert_eq!(repo.git(&["rev-list", "--count", "main..feat-c"]), "3");
    assert!(!is_ancestor(&repo, "main", "feat-a"));
}

/// feat-b, whose replay conflicts, is checked out nowhere: the Restack
/// runs it here, which local changes here block, and switches back after.
/// Then, with feat-b in a worktree, a rebase finished outside gitbello
/// leaves the rest out of date for the next Restack.
#[test]
fn a_conflict_checked_out_nowhere_runs_here_or_finishes_outside() {
    let repo = conflicting(false);

    // Case: runs here, blocked by local changes here.
    repo.write("base.txt", "edited\n");
    let check = self::check(&repo, "feat-c");
    assert!(check.conflict.as_ref().unwrap().switches, "blocked here");
    assert_eq!(check.blockers.len(), 1, "blocked here: {check:#?}");
    assert_eq!(check.blockers[0].branch, "main", "blocked here");
    assert_eq!(
        check.blockers[0].reason,
        BlockReason::LocalChanges,
        "blocked here"
    );
    repo.git(&["checkout", "--", "base.txt"]);

    // Case: runs here and switches back.
    let check = self::check(&repo, "feat-c");
    let conflict = check.conflict.clone().unwrap();
    assert!(conflict.switches, "runs here");
    assert_eq!(conflict.branch, "feat-b", "runs here");
    let done = apply_in(&repo, repo.path(), &check);
    assert!(done.paused.is_some(), "runs here: paused");
    assert_eq!(repo.git(&["branch", "--show-current"]), "", "runs here");
    resolve(&repo, repo.path(), "b.txt", "both\n");
    let done = continue_rebase(&repo, repo.path()).expect("done");
    assert!(done.paused.is_none(), "runs here: done");
    assert_eq!(
        repo.git(&["branch", "--show-current"]),
        "main",
        "runs here: switched back"
    );
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    undo(&repo, &done);

    // Case: finished in a terminal: nothing carries on.
    let wb = worktree(&repo, "feat-b", "wt b");
    apply_in(&repo, repo.path(), &self::check(&repo, "feat-a"));
    resolve(&repo, &wb, "b.txt", "both\n");
    repo.command_in(&wb)
        .env("GIT_EDITOR", "true")
        .args(["rebase", "--continue"])
        .run()
        .expect("terminal continue");
    let stacks = read_stacks(&backend(&repo), repo.path(), &cancel()).unwrap();
    assert!(
        stacks.member("feat-c").unwrap().state.out_of_date,
        "outside: feat-c out of date"
    );
    // The stale state no longer blocks; a Restack takes feat-c on.
    let check = self::check(&repo, "feat-c");
    assert!(check.blockers.is_empty(), "outside: {check:#?}");
    assert_eq!(*row_state(&check, "feat-c"), RowState::Moves, "outside");
    apply_in(&repo, repo.path(), &check);
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert!(!paused_state(&repo), "outside: no state left");
}

#[test]
fn scope_branch_moves_only_that_branch() {
    let repo = chain();
    move_main(&repo, "m.txt", "m\n");
    let (b, c) = (oid(&repo, "feat-b"), oid(&repo, "feat-c"));
    let check = check_in(&repo, repo.path(), "feat-a", RestackScope::Branch);
    assert_eq!(check.rows.len(), 1);
    let done = apply_in(&repo, repo.path(), &check);
    assert_eq!(moved(&done), ["feat-a"]);
    assert!(is_ancestor(&repo, "main", "feat-a"));
    assert_eq!(oid(&repo, "feat-b"), b);
    assert_eq!(oid(&repo, "feat-c"), c);
    let stacks = read_stacks(&backend(&repo), repo.path(), &cancel()).unwrap();
    assert!(stacks.member("feat-b").unwrap().state.out_of_date);

    // A middle branch: only its own commits go onto main, and it leaves.
    let check = check_in(&repo, repo.path(), "feat-b", RestackScope::Branch);
    let row = check.row("feat-b").unwrap();
    assert_eq!(row.commits, 1);
    assert_eq!(row.leaves_parent.as_deref(), Some("feat-a"));
    apply_in(&repo, repo.path(), &check);
    assert_eq!(oid(&repo, "feat-b^"), oid(&repo, "main"));
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParent").as_deref(),
        Some("main")
    );
    assert_eq!(oid(&repo, "feat-c"), c);
    let stacks = read_stacks(&backend(&repo), repo.path(), &cancel()).unwrap();
    assert!(stacks.member("feat-c").unwrap().state.out_of_date);
}

/// A rebase that cannot start (an untracked file in its way) stops and
/// keeps what moved, undoable; then, with `rebase.updateRefs` on, the
/// conflicting rebase moves no other branch.
#[test]
fn a_rebase_that_cannot_start_stops_and_update_refs_moves_nothing_else() {
    let repo = conflicting(false);
    move_main(&repo, "x.txt", "main's x\n");
    let wb = worktree(&repo, "feat-b", "wt b");

    // Case: an untracked file in the rebase's way (untracked alone doesn't
    // block the check).
    fs::write(wb.join("x.txt"), "mine\n").expect("write");
    let a = oid(&repo, "feat-a");
    let check = self::check(&repo, "feat-a");
    assert!(check.blockers.is_empty(), "cannot start: {check:#?}");
    let done = apply_in(&repo, repo.path(), &check);
    assert!(done.paused.is_none(), "cannot start: {done:#?}");
    assert_eq!(moved(&done), ["feat-a"], "cannot start: feat-a moved");
    assert!(
        matches!(&done.blocked[..], [b] if matches!(b.reason, BlockReason::Failed(_))),
        "cannot start: {done:#?}"
    );
    assert_eq!(
        fs::read_to_string(wb.join("x.txt")).expect("read"),
        "mine\n",
        "cannot start: the file stays"
    );
    assert!(!paused_state(&repo), "cannot start: nothing waits");
    undo(&repo, &done);
    assert_eq!(oid(&repo, "feat-a"), a, "cannot start: undone");
    fs::remove_file(wb.join("x.txt")).expect("remove");

    // Case: rebase.updateRefs, with a ref inside feat-b's range (feat-b
    // gets a second commit) that --update-refs would move.
    repo.git(&["config", "rebase.updateRefs", "true"]);
    let b1 = oid(&repo, "feat-b");
    repo.git(&["update-ref", "refs/heads/marker", &b1]);
    commit_in(&repo, &wb, "b2.txt", "b2\n", "b2");
    record(&repo);
    apply_in(&repo, repo.path(), &self::check(&repo, "feat-a"));
    resolve(&repo, &wb, "b.txt", "both\n");
    continue_rebase(&repo, &wb).expect("done");
    assert_eq!(oid(&repo, "marker"), b1, "update refs: marker stays");
}

#[test]
fn continue_in_the_app_carries_on_and_the_operation_log_records_it() {
    let repo = conflicting(false);
    let wb = worktree(&repo, "feat-b", "wt b");
    // Started in the app, from the main worktree.
    let (mut rt, key) = open(&repo);
    let job = rt.load_restack_check(&key, "feat-a", RestackScope::Stack);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.restack_check().is_some())
    });
    assert!(job.is_some());
    let check = rt.repo(&key).unwrap().restack_check().unwrap().clone();
    assert!(check.can_apply(), "{check:#?}");
    let job = rt.restack(&key, check);
    succeed(&mut rt, &key, job);
    let paused = rt
        .repo(&key)
        .unwrap()
        .last_restack()
        .unwrap()
        .1
        .paused
        .clone();
    assert_eq!(paused.unwrap().branch, "feat-b");
    assert_eq!(rt.restack_paused(&key).unwrap().branch, "feat-b");
    // Closed, so its watcher doesn't refresh on what follows in wt b.
    drop(rt);

    // Continue pressed in feat-b's worktree.
    let (mut rt_b, key_b) = open_at(&repo, &wb);
    resolve(&repo, &wb, "b.txt", "both\n");
    settle(&mut rt_b, &key_b);
    let job = rt_b.continue_operation(&key_b, None);
    succeed(&mut rt_b, &key_b, job);
    poll_until(&mut rt_b, |rt, _| {
        rt.repo(&key_b)
            .and_then(|s| s.last_restack())
            .is_some_and(|(_, r)| r.paused.is_none())
    });
    let (done_job, done) = rt_b.repo(&key_b).unwrap().last_restack().unwrap();
    assert_eq!(moved(done), CHAIN);
    assert!(rt_b.repo(&key_b).unwrap().can_undo_restack(done_job));
    assert!(rt_b.restack_paused(&key_b).is_none());
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);

    // The operation log names both jobs.
    let common =
        PathBuf::from(repo.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]));
    let log = fs::read_to_string(common.join("gitbello").join("oplog")).unwrap();
    assert!(log.contains("\trestack\t"), "{log}");
    assert!(log.contains("\tcontinue restack\t"), "{log}");

    let job = rt_b.undo_restack(&key_b, done_job);
    succeed(&mut rt_b, &key_b, job);
    assert!(!is_ancestor(&repo, "main", "feat-a"));
    assert!(rt_b.repo(&key_b).unwrap().last_restack().is_none());
}

/// A runtime opened on another worktree of `repo`.
fn open_at(repo: &TestRepo, dir: &Path) -> (gitbello_core::runtime::Runtime, PathBuf) {
    use gitbello_core::config::Config;
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = gitbello_core::runtime::Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(dir);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some())
    });
    (rt, key)
}
