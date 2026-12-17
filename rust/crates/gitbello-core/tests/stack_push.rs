//! Push stack: publishing, plain and leased force pushes of every branch of
//! a stack in one atomic push per remote, a refused lease updating nothing,
//! and each reason a branch is left out (up to date, merged plainly or by a
//! squash after its remote branch was deleted, behind, diverged, mid-rebase,
//! no remote), on temporary repositories with a bare remote.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, ProgressSink};
use gitbello_core::git::CancelToken;
use gitbello_core::git::GitError;
use gitbello_core::repo::Operation;
use gitbello_core::runtime::{plan_stack_push, push_stack_job, read_stacks, record_stack_links};
use gitbello_core::stack::{
    MergeKind, PushAction, PushSkipReason, StackPushItem, StackPushPlan, StackPushResult,
};
use support::rt::{open, settle, succeed};
use support::TestRepo;

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn plan(repo: &TestRepo, branch: &str) -> StackPushPlan {
    plan_stack_push(&backend(repo), repo.path(), branch, &CancelToken::new())
        .unwrap_or_else(|err| panic!("plan for {branch}: {err}"))
}

fn push(repo: &TestRepo, plan: &StackPushPlan) -> Result<StackPushResult, GitError> {
    let progress = || -> ProgressSink { Box::new(|_| {}) };
    push_stack_job(
        &backend(repo),
        repo.path(),
        plan,
        &progress,
        &CancelToken::new(),
    )
}

/// Records the links a read finds, so the stack no longer depends on the
/// creation entries.
fn record(repo: &TestRepo) {
    let stacks = read_stacks(&backend(repo), repo.path(), &CancelToken::new()).expect("read");
    record_stack_links(
        &backend(repo),
        repo.path(),
        &stacks.pending,
        &CancelToken::new(),
    )
    .expect("record");
}

fn item<'a>(plan: &'a StackPushPlan, branch: &str) -> &'a StackPushItem {
    plan.items
        .iter()
        .find(|i| i.branch == branch)
        .unwrap_or_else(|| panic!("{branch} is not pushed: {plan:#?}"))
}

fn skipped(plan: &StackPushPlan, branch: &str) -> PushSkipReason {
    plan.skipped
        .iter()
        .find(|s| s.branch == branch)
        .unwrap_or_else(|| panic!("{branch} is not skipped: {plan:#?}"))
        .reason
        .clone()
}

/// The oid of `branch` on the bare `remote`, if it has one.
fn on_remote(repo: &TestRepo, remote: &Path, branch: &str) -> Option<String> {
    let full = format!("refs/heads/{branch}");
    repo.command_in(remote)
        .args(["rev-parse", "-q", "--verify", &full])
        .run()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// `main` pushed to a bare origin, then `feat-a` and `feat-b` stacked on it
/// (one commit each, never pushed) with their links recorded.
fn stacked() -> (TestRepo, PathBuf) {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let remote = repo.add_remote();
    repo.git(&["switch", "--quiet", "-c", "feat-a"]);
    repo.commit("a.txt", "a\n", "a1");
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    record(&repo);
    (repo, remote)
}

/// Commits `file` on `branch` in checkout `dir` as bob and pushes it.
fn push_as_bob(repo: &TestRepo, dir: &Path, branch: &str, file: &str) {
    let run = |args: &[&str]| {
        repo.command_in(dir)
            .env("GIT_AUTHOR_EMAIL", "bob@example.com")
            .args(args)
            .run()
            .unwrap_or_else(|err| panic!("git {args:?}: {err}"))
    };
    run(&["fetch", "--quiet", "origin"]);
    run(&["switch", "--quiet", branch]);
    run(&["pull", "--quiet", "--ff-only"]);
    std::fs::write(dir.join(file), "bob\n").expect("write file");
    run(&["add", "--", file]);
    run(&["commit", "--quiet", "-m", "bob's work"]);
    run(&["push", "--quiet", "origin", branch]);
}

/// The runtime plans and publishes a stack; then a commit on top is a plain
/// push, a rewrite a force push leased on where the remote branch was, and
/// a non-ASCII branch is published and pushed.
#[test]
fn publishes_pushes_and_force_pushes_a_rewrite_with_a_pinned_lease() {
    let (repo, remote) = stacked();

    // Case: the runtime plans and publishes both.
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    let job = rt.load_stack_push_plan(&key, "feat-b");
    succeed(&mut rt, &key, job);
    let first = rt
        .repo(&key)
        .and_then(|s| s.stack_push_plan())
        .cloned()
        .expect("a plan");
    assert_eq!(first.items.len(), 2, "publish: {first:#?}");
    assert_eq!(
        item(&first, "feat-a").action,
        PushAction::Publish,
        "publish"
    );
    assert_eq!(item(&first, "feat-a").remote, "origin", "publish");
    assert_eq!(
        item(&first, "feat-b").action,
        PushAction::Publish,
        "publish"
    );
    assert!(first.skipped.is_empty(), "publish: {first:#?}");
    assert!(!first.needs_confirmation(), "publish: nothing to confirm");
    let job = rt.push_stack(&key, first);
    succeed(&mut rt, &key, job);
    let pushed = rt
        .repo(&key)
        .and_then(|s| s.stack_pushed(job.expect("a push job")))
        .cloned()
        .expect("the push's result");
    assert_eq!(pushed.pushed.len(), 2, "publish");
    assert_eq!(
        on_remote(&repo, &remote, "feat-a"),
        Some(repo.git(&["rev-parse", "feat-a"])),
        "publish"
    );
    assert_eq!(on_remote(&repo, &remote, "feat-b"), Some(repo.head()));
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "feat-b@{upstream}"]),
        "origin/feat-b",
        "publish: upstream set"
    );
    assert_eq!(rt.push_stack(&key, StackPushPlan::default()), None);
    drop(rt);

    // Case: a commit on top: feat-a is up to date, feat-b a plain push.
    repo.commit("b.txt", "b\nmore\n", "b2");
    let second = plan(&repo, "feat-a");
    assert_eq!(second.branch, "feat-a", "push");
    assert_eq!(skipped(&second, "feat-a"), PushSkipReason::UpToDate, "push");
    assert_eq!(item(&second, "feat-b").action, PushAction::Push, "push");
    assert_eq!(item(&second, "feat-b").commits, 1, "push");
    push(&repo, &second).expect("push");
    assert_eq!(on_remote(&repo, &remote, "feat-b"), Some(repo.head()));

    // Case: feat-a's pushed commit amended: yours, so force pushed, leased
    // on where origin/feat-a was.
    let pushed_a = repo.git(&["rev-parse", "origin/feat-a"]);
    repo.git(&["switch", "--quiet", "feat-a"]);
    repo.git(&["commit", "--amend", "--quiet", "-m", "a1, amended"]);
    let third = plan(&repo, "feat-b");
    assert_eq!(
        item(&third, "feat-a").action,
        PushAction::Force {
            expected: pushed_a.clone()
        },
        "force"
    );
    assert_eq!(skipped(&third, "feat-b"), PushSkipReason::UpToDate, "force");
    assert!(third.needs_confirmation(), "force: asks first");
    assert_eq!(third.force_list().len(), 1, "force");
    push(&repo, &third).expect("force push");
    assert_eq!(on_remote(&repo, &remote, "feat-a"), Some(repo.head()));

    // Case: a non-ASCII branch, published then pushed.
    repo.git(&["switch", "--quiet", "-c", "fé/ü"]);
    repo.commit("u.txt", "u\n", "u1");
    record(&repo);
    let first = plan(&repo, "fé/ü");
    assert_eq!(
        item(&first, "fé/ü").action,
        PushAction::Publish,
        "non-ASCII"
    );
    push(&repo, &first).expect("publish");
    assert_eq!(on_remote(&repo, &remote, "fé/ü"), Some(repo.head()));
    repo.commit("u.txt", "u\nmore\n", "u2");
    let second = plan(&repo, "fé/ü");
    assert_eq!(item(&second, "fé/ü").action, PushAction::Push, "non-ASCII");
    push(&repo, &second).expect("push");
    assert_eq!(on_remote(&repo, &remote, "fé/ü"), Some(repo.head()));
}

/// A base has no plan; without a remote, every branch is left out.
#[test]
fn without_a_stack_or_a_remote_nothing_is_pushed() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let err = plan_stack_push(&backend(&repo), repo.path(), "main", &CancelToken::new())
        .expect_err("main is a base");
    assert!(err.to_string().contains("not in a stack"), "base: {err}");
    repo.git(&["switch", "--quiet", "-c", "feat-a"]);
    repo.commit("a.txt", "a\n", "a1");
    repo.git(&["switch", "--quiet", "-c", "feat-b"]);
    repo.commit("b.txt", "b\n", "b1");
    let plan = plan(&repo, "feat-a");
    assert!(plan.items.is_empty(), "no remote: {plan:#?}");
    assert_eq!(skipped(&plan, "feat-a"), PushSkipReason::NoRemote);
    assert_eq!(skipped(&plan, "feat-b"), PushSkipReason::NoRemote);
}

#[test]
fn a_refused_lease_pushes_nothing_and_names_the_branch() {
    let (repo, remote) = stacked();
    push(&repo, &plan(&repo, "feat-b")).expect("publish");
    let other = repo.clone_remote(&remote, "other clöne");
    let pushed_b = repo.git(&["rev-parse", "feat-b"]);

    repo.commit("b.txt", "b\nmore\n", "b2");
    repo.git(&["switch", "--quiet", "feat-a"]);
    repo.git(&["commit", "--amend", "--quiet", "-m", "a1, amended"]);
    let stale = plan(&repo, "feat-a");
    assert!(matches!(
        item(&stale, "feat-a").action,
        PushAction::Force { .. }
    ));
    assert_eq!(item(&stale, "feat-b").action, PushAction::Push);

    // Bob pushes on feat-a before we fetch: the lease refuses, and feat-b
    // is not pushed either.
    push_as_bob(&repo, &other, "feat-a", "bob.txt");
    let bobs = on_remote(&repo, &remote, "feat-a");
    let err = push(&repo, &stale).expect_err("the stale lease refuses");
    assert!(err.stderr.starts_with("Refused: feat-a"), "{}", err.stderr);
    assert!(
        !err.stderr.starts_with("Refused: feat-a, feat-b"),
        "{}",
        err.stderr
    );
    assert_eq!(on_remote(&repo, &remote, "feat-a"), bobs);
    assert_eq!(on_remote(&repo, &remote, "feat-b"), Some(pushed_b));

    // Once fetched, bob's commit makes feat-a diverged: never forced.
    repo.git(&["fetch", "--quiet", "origin"]);
    let fresh = plan(&repo, "feat-a");
    assert_eq!(skipped(&fresh, "feat-a"), PushSkipReason::Diverged);
    assert_eq!(item(&fresh, "feat-b").action, PushAction::Push);
}

#[test]
fn behind_merged_and_mid_rebase_branches_are_left_out() {
    let (repo, remote) = stacked();
    repo.git(&["switch", "--quiet", "-c", "feat-c"]);
    repo.commit("c.txt", "c\n", "c1");
    record(&repo);
    push(&repo, &plan(&repo, "feat-c")).expect("publish");
    let other = repo.clone_remote(&remote, "other clöne");

    // Bob adds to feat-b: once fetched, feat-b is only behind.
    push_as_bob(&repo, &other, "feat-b", "bob.txt");
    repo.git(&["fetch", "--quiet", "origin"]);
    let behind = plan(&repo, "feat-c");
    assert_eq!(skipped(&behind, "feat-b"), PushSkipReason::Behind);
    assert_eq!(skipped(&behind, "feat-a"), PushSkipReason::UpToDate);
    assert_eq!(skipped(&behind, "feat-c"), PushSkipReason::UpToDate);

    // feat-c stopped in a rebase on a conflict: it still points at its old
    // commits, so it is left out.
    repo.commit("c.txt", "c\nmine\n", "c2");
    repo.git(&["switch", "--quiet", "--detach", "feat-b"]);
    repo.commit("c.txt", "c\ntheirs\n", "conflicting c");
    let onto = repo.head();
    repo.git(&["switch", "--quiet", "feat-c"]);
    repo.try_git(&["rebase", "--quiet", &onto])
        .expect_err("the rebase stops on the conflict");
    let rebasing = plan(&repo, "feat-c");
    assert!(
        matches!(
            skipped(&rebasing, "feat-c"),
            PushSkipReason::Operation(Operation::Rebase { .. })
        ),
        "{rebasing:#?}"
    );
    repo.git(&["rebase", "--abort"]);

    // feat-a merged into main: nothing to send.
    repo.git(&["switch", "--quiet", "main"]);
    repo.git(&["merge", "--quiet", "--ff-only", "feat-a"]);
    let merged = plan(&repo, "feat-c");
    assert_eq!(
        skipped(&merged, "feat-a"),
        PushSkipReason::Merged(MergeKind::Plain)
    );
    assert_eq!(item(&merged, "feat-c").action, PushAction::Push);
}

#[test]
fn a_squash_merged_branch_whose_remote_branch_was_deleted_is_not_published_again() {
    let (repo, remote) = stacked();
    push(&repo, &plan(&repo, "feat-b")).expect("publish");
    repo.git(&["switch", "--quiet", "main"]);
    repo.git(&["merge", "--quiet", "--squash", "feat-a"]);
    repo.git(&["commit", "--quiet", "-m", "feat-a (squashed)"]);
    repo.git(&["push", "--quiet", "origin", "main", ":feat-a"]);
    repo.git(&["fetch", "--quiet", "--prune", "origin"]);
    assert_eq!(on_remote(&repo, &remote, "feat-a"), None);

    let after = plan(&repo, "feat-b");
    assert_eq!(
        skipped(&after, "feat-a"),
        PushSkipReason::Merged(MergeKind::Squash)
    );
    assert!(
        after.items.iter().all(|i| i.branch != "feat-a"),
        "{after:#?}"
    );
    assert_eq!(skipped(&after, "feat-b"), PushSkipReason::UpToDate);

    // Unmerged with its remote branch gone: published again.
    repo.git(&["push", "--quiet", "origin", ":feat-b"]);
    repo.git(&["fetch", "--quiet", "--prune", "origin"]);
    let gone = plan(&repo, "feat-b");
    assert_eq!(item(&gone, "feat-b").action, PushAction::Publish);
    assert_eq!(item(&gone, "feat-b").remote_branch, "feat-b");
    push(&repo, &gone).expect("publish again");
    assert_eq!(
        on_remote(&repo, &remote, "feat-b"),
        Some(repo.git(&["rev-parse", "feat-b"]))
    );
}
