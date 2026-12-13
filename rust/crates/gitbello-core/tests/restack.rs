//! Restack on temporary repositories: across worktrees, what blocks it (a
//! dirty or busy worktree, never touched), a squash-merged parent, a base
//! that moved (local and on the remote), an amended lower branch, a fork,
//! conflicts (Continue, a second conflict, a branch checked out nowhere,
//! Skip, Abort), undo (and undo refused after another move), a stale check,
//! the single-branch scope, kept authors, dropped empty commits and
//! `rebase.updateRefs`.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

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
    repo.commit("base.txt", "base\n", "base");
    repo.git(&["switch", "--quiet", "-c", "feat-a"]);
    repo.commit("a.txt", "a\n", "a1");
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    repo.git(&["switch", "--quiet", "main"]);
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

fn check(repo: &TestRepo, branch: &str) -> RestackCheck {
    check_in(repo, repo.path(), branch, RestackScope::Stack)
}

fn check_in(repo: &TestRepo, dir: &Path, branch: &str, scope: RestackScope) -> RestackCheck {
    check_restack(&backend(repo), dir, branch, scope, &cancel()).expect("check")
}

fn apply_in(repo: &TestRepo, dir: &Path, check: &RestackCheck) -> Restacked {
    restack_job(&backend(repo), dir, check, &cancel()).expect("restack")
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

/// Moves `main` on with a commit (from the main worktree, on main).
fn move_main(repo: &TestRepo, file: &str, content: &str) -> String {
    repo.commit(file, content, &format!("main {file}"))
}

#[test]
fn restacks_across_worktrees_and_their_files_follow() {
    let repo = chain();
    let wa = worktree(&repo, "feat-a", "wt a");
    let wb = worktree(&repo, "feat-b", "wt b");
    // Untracked files alone don't block.
    fs::write(wa.join("notes.txt"), "mine\n").unwrap();
    let main_tip = move_main(&repo, "m.txt", "m\n");

    let check = check(&repo, "feat-b");
    assert!(check.blockers.is_empty(), "{check:#?}");
    assert!(check.conflict.is_none());
    for b in ["feat-a", "feat-b", "feat-c"] {
        assert_eq!(*row_state(&check, b), RowState::Moves, "{b}");
        assert_eq!(check.row(b).unwrap().commits, 1);
    }
    assert_eq!(check.row("feat-a").unwrap().onto, "main");
    assert_eq!(check.row("feat-b").unwrap().onto, "feat-a");
    assert_eq!(check.worktrees_moving().len(), 2);
    assert!(check.can_apply());
    // The check moved nothing.
    assert!(!is_ancestor(&repo, &main_tip, "feat-a"));

    let done = apply_in(&repo, repo.path(), &check);
    assert_eq!(moved(&done), ["feat-a", "feat-b", "feat-c"]);
    assert!(done.paused.is_none());
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    // One commit each, on top.
    assert_eq!(repo.git(&["rev-list", "--count", "main..feat-c"]), "3");
    // The worktrees' files moved with their branch; the untracked file stays.
    assert!(wa.join("m.txt").exists());
    assert!(wb.join("m.txt").exists());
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
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParentTip"),
        Some(oid(&repo, "feat-a"))
    );
    assert_eq!(
        config(&repo, "branch.feat-c.gitbelloParentTip"),
        Some(oid(&repo, "feat-b"))
    );
    // Up to date now.
    assert!(self::check(&repo, "feat-c").up_to_date());
}

#[test]
fn a_dirty_worktree_blocks_and_is_never_touched() {
    let repo = chain();
    let wb = worktree(&repo, "feat-b", "wt b");
    fs::write(wb.join("b.txt"), "edited\n").unwrap();
    move_main(&repo, "m.txt", "m\n");
    let tips: Vec<String> = ["feat-a", "feat-b", "feat-c"]
        .iter()
        .map(|b| oid(&repo, b))
        .collect();

    let check = check(&repo, "feat-a");
    assert_eq!(check.blockers.len(), 1, "{check:#?}");
    let blocker = &check.blockers[0];
    assert_eq!(blocker.branch, "feat-b");
    assert_eq!(blocker.reason, BlockReason::LocalChanges);
    assert!(!check.can_apply());

    let err = restack_job(&backend(&repo), repo.path(), &check, &cancel()).unwrap_err();
    assert_eq!(err.kind, GitErrorKind::LocalChanges, "{err}");
    assert!(err.stderr.contains("wt b has local changes"), "{err}");
    let now: Vec<String> = ["feat-a", "feat-b", "feat-c"]
        .iter()
        .map(|b| oid(&repo, b))
        .collect();
    assert_eq!(now, tips);
    assert_eq!(fs::read_to_string(wb.join("b.txt")).unwrap(), "edited\n");
    assert!(!wb.join("m.txt").exists());
}

#[test]
fn a_worktree_in_the_middle_of_an_operation_blocks() {
    let repo = chain();
    let wb = worktree(&repo, "feat-b", "wt b");
    // A commit adding b.txt differently, cherry-picked onto feat-b.
    let other = repo.sibling("other");
    repo.git(&[
        "worktree",
        "add",
        "--quiet",
        "--detach",
        &path_arg(&other),
        "feat-a",
    ]);
    fs::write(other.join("b.txt"), "other\n").unwrap();
    git_in(&repo, &other, &["add", "b.txt"]);
    git_in(&repo, &other, &["commit", "--quiet", "-m", "other b"]);
    let pick = git_in(&repo, &other, &["rev-parse", "HEAD"]);
    assert!(repo
        .command_in(&wb)
        .args(["cherry-pick", &pick])
        .run()
        .is_err());
    move_main(&repo, "m.txt", "m\n");

    let check = check(&repo, "feat-a");
    let blocker = check
        .blockers
        .iter()
        .find(|b| b.branch == "feat-b")
        .unwrap_or_else(|| panic!("{check:#?}"));
    assert_eq!(
        blocker.reason,
        BlockReason::Operation(Operation::CherryPick)
    );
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
    undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).expect("undo");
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

#[test]
fn an_amended_lower_branch_takes_the_branches_above_along() {
    let repo = chain();
    let old_a = oid(&repo, "feat-a");
    repo.checkout("feat-a");
    repo.write("a.txt", "a amended\n");
    repo.git(&["commit", "--quiet", "-a", "--amend", "-m", "a1 amended"]);
    repo.checkout("main");

    let check = check(&repo, "feat-a");
    assert_eq!(*row_state(&check, "feat-a"), RowState::UpToDate);
    assert_eq!(*row_state(&check, "feat-b"), RowState::Moves);
    assert_eq!(check.row("feat-b").unwrap().commits, 1);
    let done = apply_in(&repo, repo.path(), &check);
    assert_eq!(moved(&done), ["feat-b", "feat-c"]);
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert!(!is_ancestor(&repo, &old_a, "feat-b"));
    assert_eq!(repo.git(&["rev-list", "--count", "feat-a..feat-c"]), "2");
}

#[test]
fn a_fork_moves_every_tip_and_undoes_as_one() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    repo.git(&["switch", "--quiet", "-c", "feat-a"]);
    repo.commit("a.txt", "a\n", "a1");
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    repo.git(&["switch", "--quiet", "-c", "feat-c", "feat-a"]);
    repo.commit("c.txt", "c\n", "c1");
    repo.git(&["switch", "--quiet", "main"]);
    record(&repo);
    let before: Vec<String> = ["feat-a", "feat-b", "feat-c"]
        .iter()
        .map(|b| oid(&repo, b))
        .collect();
    move_main(&repo, "m.txt", "m\n");

    let check = check(&repo, "feat-b");
    let rows: Vec<&str> = check.rows.iter().map(|r| r.branch.as_str()).collect();
    assert_eq!(rows, ["feat-a", "feat-b", "feat-c"]);
    let done = apply_in(&repo, repo.path(), &check);
    assert_stacked(&repo, &["main", "feat-a", "feat-b"]);
    assert_stacked(&repo, &["main", "feat-a", "feat-c"]);
    assert!(done.can_undo());
    undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).expect("undo");
    let after: Vec<String> = ["feat-a", "feat-b", "feat-c"]
        .iter()
        .map(|b| oid(&repo, b))
        .collect();
    assert_eq!(after, before);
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

#[test]
fn a_conflict_pauses_in_its_worktree_and_continue_carries_on() {
    let repo = conflicting(false);
    let wb = worktree(&repo, "feat-b", "wt b");

    let check = check(&repo, "feat-a");
    assert_eq!(*row_state(&check, "feat-a"), RowState::Moves);
    assert!(
        matches!(row_state(&check, "feat-b"), RowState::Conflict(stop) if stop.subject == "b1")
    );
    assert_eq!(
        *row_state(&check, "feat-c"),
        RowState::Waits("feat-b".into())
    );
    let conflict = check.conflict.clone().unwrap();
    assert_eq!(conflict.branch, "feat-b");
    assert!(!conflict.switches);
    assert!(check.blockers.is_empty(), "{check:#?}");

    let done = apply_in(&repo, repo.path(), &check);
    let paused = done.paused.clone().expect("paused");
    assert_eq!(paused.branch, "feat-b");
    assert_eq!(paused.onto, "feat-a");
    assert_eq!(paused.remaining, ["feat-c"]);
    assert_eq!(moved(&done), ["feat-a"]);
    assert!(!done.can_undo());
    assert!(read_restack_state(&backend(&repo), repo.path(), &cancel())
        .unwrap()
        .is_some());
    // A Restack meanwhile is blocked.
    let again = self::check(&repo, "feat-a");
    assert!(again
        .blockers
        .iter()
        .any(|b| b.reason == BlockReason::Paused));
    // Continue in the main worktree does nothing: it is not that rebase.
    assert!(
        continue_restack(&backend(&repo), repo.path(), false, &cancel())
            .unwrap()
            .is_none()
    );

    resolve(&repo, &wb, "b.txt", "both\n");
    let done = continue_rebase(&repo, &wb).expect("carried on");
    assert!(done.paused.is_none());
    assert_eq!(moved(&done), ["feat-a", "feat-b", "feat-c"]);
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert_eq!(fs::read_to_string(wb.join("b.txt")).unwrap(), "both\n");
    assert!(read_restack_state(&backend(&repo), repo.path(), &cancel())
        .unwrap()
        .is_none());
    assert_eq!(
        config(&repo, "branch.feat-b.gitbelloParentTip"),
        Some(oid(&repo, "feat-a"))
    );
    assert_eq!(
        config(&repo, "branch.feat-c.gitbelloParentTip"),
        Some(oid(&repo, "feat-b"))
    );
    // One undo for everything.
    undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).expect("undo");
    assert!(!is_ancestor(&repo, "main", "feat-a"));
    assert_eq!(fs::read_to_string(wb.join("b.txt")).unwrap(), "b\n");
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
    assert_eq!(moved(&done), ["feat-a", "feat-b", "feat-c"]);
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    // Back on its own branch.
    assert_eq!(git_in(&repo, &wb, &["branch", "--show-current"]), "feat-b");
    assert_eq!(
        git_in(&repo, &wb, &["rev-parse", "HEAD"]),
        oid(&repo, "feat-b")
    );
    undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).expect("undo");
    assert_eq!(repo.git(&["rev-list", "--count", "main..feat-c"]), "3");
    assert!(!is_ancestor(&repo, "main", "feat-a"));
}

#[test]
fn a_conflicting_branch_checked_out_nowhere_runs_here_and_switches_back() {
    let repo = conflicting(false);
    let check = check(&repo, "feat-c");
    let conflict = check.conflict.clone().unwrap();
    assert!(conflict.switches);
    assert_eq!(conflict.branch, "feat-b");

    let done = apply_in(&repo, repo.path(), &check);
    assert!(done.paused.is_some());
    assert_eq!(repo.git(&["branch", "--show-current"]), "");
    resolve(&repo, repo.path(), "b.txt", "both\n");
    let done = continue_rebase(&repo, repo.path()).expect("done");
    assert!(done.paused.is_none());
    assert_eq!(repo.git(&["branch", "--show-current"]), "main");
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
}

#[test]
fn runs_here_is_blocked_by_local_changes_here() {
    let repo = conflicting(false);
    repo.write("base.txt", "edited\n");
    let check = check(&repo, "feat-c");
    assert!(check.conflict.as_ref().unwrap().switches);
    assert_eq!(check.blockers.len(), 1, "{check:#?}");
    assert_eq!(check.blockers[0].branch, "main");
    assert_eq!(check.blockers[0].reason, BlockReason::LocalChanges);
}

#[test]
fn skip_carries_on_without_the_skipped_commit() {
    let repo = conflicting(false);
    let wb = worktree(&repo, "feat-b", "wt b");
    apply_in(&repo, repo.path(), &check(&repo, "feat-a"));
    backend(&repo)
        .skip_operation(&wb, REBASE, &cancel())
        .expect("skip");
    let done = continue_restack(&backend(&repo), &wb, false, &cancel())
        .unwrap()
        .expect("carried on");
    assert!(done.paused.is_none());
    assert_eq!(oid(&repo, "feat-b"), oid(&repo, "feat-a"));
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert_eq!(repo.git(&["rev-list", "--count", "feat-b..feat-c"]), "1");
}

#[test]
fn abort_keeps_what_moved_and_undo_puts_it_back() {
    let repo = conflicting(false);
    let wb = worktree(&repo, "feat-b", "wt b");
    let (a, b, c) = (
        oid(&repo, "feat-a"),
        oid(&repo, "feat-b"),
        oid(&repo, "feat-c"),
    );
    apply_in(&repo, repo.path(), &check(&repo, "feat-a"));
    backend(&repo)
        .ref_op(&wb, &RefOp::Abort(REBASE), &cancel())
        .expect("abort");
    let done = continue_restack(&backend(&repo), &wb, true, &cancel())
        .unwrap()
        .expect("ended");
    assert!(done.aborted);
    assert_eq!(moved(&done), ["feat-a"]);
    assert_ne!(oid(&repo, "feat-a"), a);
    assert_eq!(oid(&repo, "feat-b"), b);
    assert_eq!(oid(&repo, "feat-c"), c);
    assert!(read_restack_state(&backend(&repo), repo.path(), &cancel())
        .unwrap()
        .is_none());
    assert!(done.can_undo());
    undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).expect("undo");
    assert_eq!(oid(&repo, "feat-a"), a);
}

#[test]
fn a_rebase_finished_outside_gitbello_leaves_the_rest_out_of_date() {
    let repo = conflicting(false);
    let wb = worktree(&repo, "feat-b", "wt b");
    apply_in(&repo, repo.path(), &check(&repo, "feat-a"));
    resolve(&repo, &wb, "b.txt", "both\n");
    // Finished in a terminal: nothing carries on.
    repo.command_in(&wb)
        .env("GIT_EDITOR", "true")
        .args(["rebase", "--continue"])
        .run()
        .expect("terminal continue");
    let stacks = read_stacks(&backend(&repo), repo.path(), &cancel()).unwrap();
    assert!(stacks.member("feat-c").unwrap().state.out_of_date);
    // The stale state no longer blocks; a Restack takes feat-c on.
    let check = check(&repo, "feat-c");
    assert!(check.blockers.is_empty(), "{check:#?}");
    assert_eq!(*row_state(&check, "feat-c"), RowState::Moves);
    apply_in(&repo, repo.path(), &check);
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
    assert!(read_restack_state(&backend(&repo), repo.path(), &cancel())
        .unwrap()
        .is_none());
}

#[test]
fn undo_is_refused_naming_a_branch_that_moved_since() {
    let repo = chain();
    move_main(&repo, "m.txt", "m\n");
    let done = apply_in(&repo, repo.path(), &check(&repo, "feat-a"));
    let (a, b) = (oid(&repo, "feat-a"), oid(&repo, "feat-b"));
    repo.checkout("feat-c");
    repo.commit("c2.txt", "c2\n", "c2");
    repo.checkout("main");
    let err = undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).unwrap_err();
    assert_eq!(err.kind, GitErrorKind::Stale);
    assert!(err.stderr.contains("feat-c"), "{err}");
    assert_eq!(oid(&repo, "feat-a"), a);
    assert_eq!(oid(&repo, "feat-b"), b);
}

#[test]
fn a_stale_check_is_refused() {
    let repo = chain();
    move_main(&repo, "m.txt", "m\n");
    let check = check(&repo, "feat-a");
    repo.checkout("feat-b");
    repo.commit("b2.txt", "b2\n", "b2");
    repo.checkout("main");
    let err = restack_job(&backend(&repo), repo.path(), &check, &cancel()).unwrap_err();
    assert_eq!(err.kind, GitErrorKind::Stale, "{err}");
}

#[test]
fn an_up_to_date_stack_has_nothing_to_do() {
    let repo = chain();
    let check = check(&repo, "feat-b");
    assert!(check.up_to_date(), "{check:#?}");
    assert!(!check.can_apply());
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

#[test]
fn keeps_authors_and_messages_and_drops_commits_already_there() {
    let repo = chain();
    let before = repo.git(&["log", "-1", "--format=%an|%ae|%at|%B", "feat-c"]);
    // main gets b1's change: feat-b's replay becomes empty and is dropped
    // (a bottom's duplicates are left out before replaying, as git does).
    repo.commit("b.txt", "b\n", "same as b1");
    let check = check(&repo, "feat-a");
    let b = check.row("feat-b").unwrap();
    assert_eq!((b.commits, b.dropped), (1, 1));
    let done = apply_in(&repo, repo.path(), &check);
    assert!(moved(&done).contains(&"feat-b"));
    assert_eq!(oid(&repo, "feat-b"), oid(&repo, "feat-a"));
    let after = repo.git(&["log", "-1", "--format=%an|%ae|%at|%B", "feat-c"]);
    assert_eq!(after, before);
    let committer = repo.git(&["log", "-1", "--format=%cn", "feat-c"]);
    assert_eq!(committer, "Ada Lövelace");
    assert_stacked(&repo, &["main", "feat-a", "feat-b", "feat-c"]);
}

#[test]
fn rebase_update_refs_moves_no_other_branch() {
    let repo = conflicting(false);
    repo.git(&["config", "rebase.updateRefs", "true"]);
    let wb = worktree(&repo, "feat-b", "wt b");
    // A ref inside feat-b's range that --update-refs would move.
    let b1 = oid(&repo, "feat-b");
    repo.git(&["update-ref", "refs/heads/marker", &b1]);
    // Give feat-b a second commit so marker sits inside its range.
    git_in(&repo, &wb, &["switch", "--quiet", "feat-b"]);
    fs::write(wb.join("b2.txt"), "b2\n").unwrap();
    git_in(&repo, &wb, &["add", "b2.txt"]);
    git_in(&repo, &wb, &["commit", "--quiet", "-m", "b2"]);
    record(&repo);

    apply_in(&repo, repo.path(), &check(&repo, "feat-a"));
    resolve(&repo, &wb, "b.txt", "both\n");
    continue_rebase(&repo, &wb).expect("done");
    assert_eq!(oid(&repo, "marker"), b1);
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
    assert_eq!(moved(done), ["feat-a", "feat-b", "feat-c"]);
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

/// Three branches of ten commits each across worktrees, base moved: the
/// check's and apply's times (printed; run with `--nocapture`).
#[test]
fn times_a_stack_of_thirty_commits() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let mut parent = "main".to_owned();
    for name in ["feat-a", "feat-b", "feat-c"] {
        repo.git(&["switch", "--quiet", "-c", name, &parent]);
        let commits: Vec<_> = (0..10)
            .map(|n| {
                (
                    format!("{name}-{n}.txt"),
                    "x\n".to_owned(),
                    format!("{name} {n}"),
                )
            })
            .collect();
        repo.commit_many(&commits);
        parent = name.to_owned();
    }
    repo.git(&["switch", "--quiet", "main"]);
    record(&repo);
    worktree(&repo, "feat-a", "wt a");
    worktree(&repo, "feat-b", "wt b");
    move_main(&repo, "m.txt", "m\n");

    let b = backend(&repo);
    let started = Instant::now();
    let mut stacks = read_stacks(&b, repo.path(), &cancel()).unwrap();
    let read = started.elapsed();
    gitbello_core::runtime::check_stacks_merged(&b, repo.path(), &mut stacks, &cancel()).unwrap();
    let squash = started.elapsed() - read;
    let started = Instant::now();
    let check = check(&repo, "feat-a");
    let checked = started.elapsed();
    let started = Instant::now();
    let done = apply_in(&repo, repo.path(), &check);
    let applied = started.elapsed();
    assert_eq!(done.moves.len(), 3);
    assert_eq!(repo.git(&["rev-list", "--count", "main..feat-c"]), "30");
    eprintln!(
        "restack timing (3×10 commits, 2 worktrees): read stacks {read:?}, squash check {squash:?}, \
check {checked:?} (includes read + squash), apply {applied:?} (includes read + squash)"
    );
}

#[test]
fn a_rebase_that_cannot_start_stops_and_keeps_what_moved_undoable() {
    let repo = conflicting(false);
    move_main(&repo, "x.txt", "main's x\n");
    let wb = worktree(&repo, "feat-b", "wt b");
    // Untracked alone doesn't block, but this one is in the rebase's way.
    fs::write(wb.join("x.txt"), "mine\n").expect("write");
    let a = oid(&repo, "feat-a");
    let check = check(&repo, "feat-a");
    assert!(check.blockers.is_empty(), "{check:#?}");
    let done = apply_in(&repo, repo.path(), &check);
    assert!(done.paused.is_none(), "{done:#?}");
    assert_eq!(moved(&done), ["feat-a"]);
    assert!(
        matches!(&done.blocked[..], [b] if matches!(b.reason, BlockReason::Failed(_))),
        "{done:#?}"
    );
    assert_eq!(
        fs::read_to_string(wb.join("x.txt")).expect("read"),
        "mine\n"
    );
    assert!(read_restack_state(&backend(&repo), repo.path(), &cancel())
        .expect("state")
        .is_none());
    undo_restack_job(&backend(&repo), repo.path(), &done, &cancel()).expect("undo");
    assert_eq!(oid(&repo, "feat-a"), a);
}
