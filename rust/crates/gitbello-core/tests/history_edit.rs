//! History editing through the runtime, on temporary repositories: which
//! commits can be edited, each one-shot action, local changes, conflicts
//! and undo.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::git::GitErrorKind;
use gitbello_core::history_edit::{
    Arrange, ArrangeCheck, ArrangePlace, RewriteAction, RewriteBlock, RewriteKind, RewriteStop,
};
use gitbello_core::repo::Operation;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{ok, open, outcome, poll_until, settle};
use support::TestRepo;

/// `main` with `base` pushed to a remote; `feat` adds `a`, `b` and `c`
/// (one file each) and is checked out.
fn branch() -> TestRepo {
    let repo = TestRepo::init();
    // Built, not committed: the merges some tests build on it need a
    // history made by builders.
    let mut b = repo.build();
    b.commit("base.txt", "base\n", "base");
    b.finish();
    repo.add_remote();
    let mut b = repo.build();
    b.branch("feat");
    b.switch("feat");
    b.commit("a.txt", "a\n", "add a");
    b.commit("b.txt", "b\n", "add b");
    b.commit("c.txt", "c\n", "add c");
    b.finish();
    repo
}

/// Subjects from HEAD back to (not including) `base`.
fn subjects(repo: &TestRepo) -> Vec<String> {
    repo.git(&["log", "--format=%s", "main..HEAD"])
        .lines()
        .map(str::to_owned)
        .collect()
}

fn oid(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev]).trim().to_owned()
}

/// Waits until the rewritable commits are read for the current HEAD.
fn ready(rt: &mut Runtime, key: &Path, repo: &TestRepo) {
    let head = repo.head();
    settle(rt, key);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.rewritable())
            .is_some_and(|l| l.head == head)
    });
}

fn edit(rt: &mut Runtime, key: &Path, repo: &TestRepo, rev: &str, action: RewriteAction) {
    ready(rt, key, repo);
    let oid = oid(repo, rev);
    ok(rt, key, |rt| rt.rewrite_history(key, &oid, action));
    settle(rt, key);
}

fn arrange(oids: &[&str], place: ArrangePlace) -> Arrange {
    Arrange {
        oids: oids.iter().map(|&o| o.to_owned()).collect(),
        place,
    }
}

/// The loaded check of `arrange`.
fn check(rt: &mut Runtime, key: &Path, arrange: &Arrange) -> ArrangeCheck {
    rt.load_arrange_check(key, arrange.clone())
        .expect("the check starts");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::ArrangeCheckLoaded { .. }))
    });
    rt.repo(key)
        .and_then(|s| s.arrange_check(arrange))
        .cloned()
        .expect("the check arrived")
}

fn read(repo: &TestRepo, file: &str) -> Option<String> {
    fs::read_to_string(repo.path().join(file))
        .ok()
        .map(|t| t.replace("\r\n", "\n"))
}

/// Back to `before` with nothing left over, for the next case.
fn reset_to(rt: &mut Runtime, key: &Path, repo: &TestRepo, before: &str) {
    repo.git(&["reset", "--quiet", "--hard", before]);
    settle(rt, key);
}

/// The branch's own commits and what each action reaches; Reword and its
/// undo; Move up and down; and a Drop that conflicts, left for the banner.
#[test]
fn lists_rewords_moves_and_leaves_conflicts_for_the_banner() {
    let repo = branch();
    let before = repo.head();
    let (mut rt, key) = open(&repo);

    // Case: the list and what each action reaches.
    ready(&mut rt, &key, &repo);
    let state = rt.repo(&key).unwrap();
    let list = state.rewritable().unwrap();
    let listed: Vec<&str> = list.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(listed, ["add c", "add b", "add a"], "list");
    assert_eq!(list.stop, RewriteStop::Base, "list");
    assert!(list.commits.iter().all(|c| !c.pushed), "list: none pushed");
    let base = oid(&repo, "main");
    assert_eq!(
        state.rewrite_reach(&base, &RewriteAction::Drop),
        Err(RewriteBlock::OnBase),
        "list: the base"
    );
    let a = oid(&repo, "HEAD~2");
    assert_eq!(
        state.rewrite_reach(&a, &RewriteAction::Drop),
        Ok((3, 0)),
        "list"
    );
    assert_eq!(
        state.rewrite_reach(&a, &RewriteAction::Fixup),
        Err(RewriteBlock::NoParent),
        "list: no parent to fix up"
    );

    // Case: Reword, and its undo.
    edit(
        &mut rt,
        &key,
        &repo,
        "HEAD~1",
        RewriteAction::Reword("Add b, reworded\n\nWith a body".into()),
    );
    assert_eq!(
        subjects(&repo),
        ["add c", "Add b, reworded", "add a"],
        "reword"
    );
    assert_eq!(
        repo.git(&["log", "-1", "--format=%b", "HEAD~1"]).trim(),
        "With a body",
        "reword"
    );
    assert_eq!(read(&repo, "c.txt").as_deref(), Some("c\n"), "reword");
    // The undo strip offers the edit.
    let after = repo.head();
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    let undo = rt.repo(&key).unwrap().rebase_undo().cloned().unwrap();
    assert_eq!(
        (undo.before.as_str(), undo.after.as_str()),
        (before.as_str(), after.as_str()),
        "reword: undo"
    );
    let done = undo.rewrite.expect("a history edit");
    assert_eq!(done.kind, RewriteKind::Reword, "reword: undo");
    assert_eq!(done.subject, "Add b, reworded", "reword: undo");
    // The reworded commit, still one below HEAD, for History to select.
    assert_eq!(done.oid, Some(oid(&repo, "HEAD~1")), "reword: undo");
    ok(&mut rt, &key, |rt| rt.undo_rebase(&key));
    assert_eq!(repo.head(), before, "reword: undone");
    assert!(!repo.path().join(".git/gitbello-rewrite").exists());

    // Case: Move up, Move down, and none past HEAD.
    edit(&mut rt, &key, &repo, "HEAD~2", RewriteAction::MoveUp);
    assert_eq!(subjects(&repo), ["add c", "add a", "add b"], "move up");
    edit(&mut rt, &key, &repo, "HEAD", RewriteAction::MoveDown);
    assert_eq!(subjects(&repo), ["add a", "add c", "add b"], "move down");
    ready(&mut rt, &key, &repo);
    let head = repo.head();
    assert_eq!(
        rt.repo(&key)
            .unwrap()
            .rewrite_reach(&head, &RewriteAction::MoveUp),
        Err(RewriteBlock::AtHead),
        "move: at HEAD"
    );

    // Case: without "add a", "change a" has nothing to change: the drop
    // conflicts and the rebase waits for the banner.
    reset_to(&mut rt, &key, &repo, &before);
    repo.commit("a.txt", "a\nmore\n", "change a");
    ready(&mut rt, &key, &repo);
    let add_a = oid(&repo, "HEAD~3");
    let err = outcome(&mut rt, &key, |rt| {
        rt.rewrite_history(&key, &add_a, RewriteAction::Drop)
    })
    .expect("conflicts");
    assert_eq!(err.kind, GitErrorKind::Conflict, "conflict: {err}");
    settle(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert!(
        matches!(
            state.operation(),
            Some(Operation::Rebase { interactive: true })
        ),
        "conflict: the rebase waits"
    );
    assert!(state.rebase_undo().is_none(), "conflict: no undo");
    assert!(
        state.rewritable().is_none(),
        "no edits while one is in progress"
    );
    repo.git(&["rebase", "--abort"]);
}

/// A Drop keeps local changes; then Squash, Fixup and Drop in turn.
#[test]
fn keeps_local_changes_squashes_fixes_up_and_drops() {
    let repo = branch();
    let before = repo.head();
    repo.write("c.txt", "c\nlocal\n");
    repo.write("new.txt", "untracked\n");
    let (mut rt, key) = open(&repo);

    // Case: local changes kept around a Drop.
    edit(&mut rt, &key, &repo, "HEAD~2", RewriteAction::Drop);
    assert_eq!(subjects(&repo), ["add c", "add b"], "local changes");
    assert_eq!(read(&repo, "c.txt").as_deref(), Some("c\nlocal\n"));
    assert_eq!(read(&repo, "new.txt").as_deref(), Some("untracked\n"));
    assert!(
        repo.git(&["stash", "list"]).trim().is_empty(),
        "local changes: no shelf left"
    );
    fs::remove_file(repo.path().join("new.txt")).expect("remove");
    reset_to(&mut rt, &key, &repo, &before);

    // Case: Squash.
    edit(
        &mut rt,
        &key,
        &repo,
        "HEAD~1",
        RewriteAction::Squash("Add a and b".into()),
    );
    assert_eq!(subjects(&repo), ["add c", "Add a and b"], "squash");
    assert_eq!(
        repo.git(&["show", "--format=", "--name-only", "HEAD~1"])
            .trim(),
        "a.txt\nb.txt",
        "squash"
    );

    // Case: Fixup.
    edit(&mut rt, &key, &repo, "HEAD", RewriteAction::Fixup);
    assert_eq!(subjects(&repo), ["Add a and b"], "fixup");
    assert_eq!(read(&repo, "c.txt").as_deref(), Some("c\n"), "fixup");

    // Case: Drop.
    repo.commit("d.txt", "d\n", "add d");
    edit(&mut rt, &key, &repo, "HEAD~1", RewriteAction::Drop);
    assert_eq!(subjects(&repo), ["add d"], "drop");
    assert_eq!(read(&repo, "a.txt"), None, "drop");
    assert_eq!(read(&repo, "d.txt").as_deref(), Some("d\n"), "drop");
}

/// Commits moved to any place and squashed into any other: what the check
/// says and leaves alone, the result with local changes kept, one undo; a
/// conflict, a commit and its revert, a commit left without changes, and
/// the root.
#[test]
fn arranges_commits_anywhere() {
    let repo = branch();
    let before = repo.head();
    repo.write("c.txt", "c\nlocal\n");
    let (mut rt, key) = open(&repo);

    // Case: the oldest and the newest moved together, with local changes.
    ready(&mut rt, &key, &repo);
    let (a, b, c) = (
        oid(&repo, "HEAD~2"),
        oid(&repo, "HEAD~1"),
        oid(&repo, "HEAD"),
    );
    let over = arrange(&[&c, &a], ArrangePlace::Below(b.clone()));
    let refs = repo.git(&["for-each-ref"]);
    let found = check(&mut rt, &key, &over);
    assert_eq!((found.stop, found.cancels_out), (None, false), "move");
    assert_eq!(repo.head(), before, "the check moves nothing");
    assert_eq!(repo.git(&["for-each-ref"]), refs, "the check adds no ref");
    assert_eq!(read(&repo, "c.txt").as_deref(), Some("c\nlocal\n"));
    ok(&mut rt, &key, |rt| rt.arrange_history(&key, &over, ""));
    assert_eq!(subjects(&repo), ["add b", "add c", "add a"], "move");
    assert_eq!(read(&repo, "c.txt").as_deref(), Some("c\nlocal\n"), "move");
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    let undo = rt.repo(&key).unwrap().rebase_undo().cloned().unwrap();
    let done = undo.rewrite.expect("a history edit");
    assert_eq!((done.kind, done.commits), (RewriteKind::Move, 2), "move");
    assert_eq!(done.oid, Some(oid(&repo, "HEAD~1")), "the newest moved");
    ok(&mut rt, &key, |rt| rt.undo_rebase(&key));
    assert_eq!(repo.head(), before, "move: undone at once");
    reset_to(&mut rt, &key, &repo, &before);

    // Case: two squashed into the oldest, then into a newer one.
    ready(&mut rt, &key, &repo);
    let into = arrange(&[&c, &b], ArrangePlace::Into(a.clone()));
    assert!(check(&mut rt, &key, &into).stop.is_none(), "squash");
    ok(&mut rt, &key, |rt| {
        rt.arrange_history(&key, &into, "All of it\n\nBody")
    });
    assert_eq!(subjects(&repo), ["All of it"], "squash");
    assert_eq!(
        repo.git(&["show", "--format=%b", "--name-only", "HEAD"])
            .split_whitespace()
            .collect::<Vec<_>>(),
        ["Body", "a.txt", "b.txt", "c.txt"],
        "squash"
    );
    reset_to(&mut rt, &key, &repo, &before);
    ready(&mut rt, &key, &repo);
    let up = arrange(&[&a], ArrangePlace::Into(c.clone()));
    ok(&mut rt, &key, |rt| rt.arrange_history(&key, &up, "C and a"));
    assert_eq!(subjects(&repo), ["C and a", "add b"], "squash up");
    reset_to(&mut rt, &key, &repo, &before);

    // Case: "change a" cannot go below "add a"; only the check says so.
    repo.commit("a.txt", "a\nmore\n", "change a");
    ready(&mut rt, &key, &repo);
    let change = repo.head();
    let under = arrange(&[&change], ArrangePlace::Below(a.clone()));
    let stop = check(&mut rt, &key, &under).stop.expect("conflicts");
    assert_eq!(stop.subject, "change a", "conflict");
    assert_eq!(stop.conflicts.len(), 1, "conflict");
    assert_eq!(repo.head(), change, "conflict: nothing ran");

    // Case: a commit squashed with its revert leaves nothing.
    repo.git(&["revert", "--no-edit", "HEAD"]);
    ready(&mut rt, &key, &repo);
    let revert = repo.head();
    let both = arrange(&[&revert], ArrangePlace::Into(change.clone()));
    let found = check(&mut rt, &key, &both);
    assert_eq!((found.stop, found.cancels_out), (None, true), "cancels out");

    // Case: "more again" repeats "change a" once the revert is above it:
    // it stays, empty, and the rebase does not stop.
    repo.commit("a.txt", "a\nmore\n", "more again");
    ready(&mut rt, &key, &repo);
    let again = repo.head();
    let late = arrange(&[&revert], ArrangePlace::Above(again));
    assert!(check(&mut rt, &key, &late).stop.is_none(), "empty");
    ok(&mut rt, &key, |rt| rt.arrange_history(&key, &late, ""));
    assert_eq!(subjects(&repo)[1..3], ["more again", "change a"], "empty");
    assert_eq!(read(&repo, "a.txt").as_deref(), Some("a\n"), "empty");

    // Case: on the default branch, down to its root commit.
    repo.git(&["checkout", "-q", "main"]);
    repo.commit("m.txt", "m\n", "on main");
    settle(&mut rt, &key);
    ready(&mut rt, &key, &repo);
    let root = arrange(&[&repo.head()], ArrangePlace::Below(oid(&repo, "HEAD~1")));
    let reach = rt.repo(&key).unwrap().arrange_reach(&root);
    assert_eq!(reach, Ok((2, 1)), "root: the pushed one counts");
    assert!(check(&mut rt, &key, &root).stop.is_none(), "root");
    ok(&mut rt, &key, |rt| rt.arrange_history(&key, &root, ""));
    let log = repo.git(&["log", "--format=%s"]);
    assert_eq!(log.lines().collect::<Vec<_>>(), ["base", "on main"], "root");
}

#[test]
fn stops_at_merges() {
    let repo = branch();
    let mut b = repo.build();
    b.switch("main");
    b.commit("m.txt", "m\n", "on main");
    b.switch("feat");
    b.merge("main", "merge main", &[]);
    b.commit("d.txt", "d\n", "add d");
    b.finish();
    let (mut rt, key) = open(&repo);
    ready(&mut rt, &key, &repo);
    let state = rt.repo(&key).unwrap();
    let list = state.rewritable().unwrap();
    assert_eq!(list.commits.len(), 1);
    assert_eq!(list.stop, RewriteStop::Merge);
    let a = oid(&repo, "HEAD~1^1~2");
    assert_eq!(
        state.rewrite_reach(&a, &RewriteAction::Drop),
        Err(RewriteBlock::PastMerge)
    );
    let head = repo.head();
    assert_eq!(
        state.rewrite_reach(&head, &RewriteAction::Fixup),
        Err(RewriteBlock::PastMerge)
    );
    assert_eq!(state.rewrite_reach(&head, &RewriteAction::Drop), Ok((1, 0)));
}

#[test]
fn edits_pushed_commits_on_the_default_branch() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "first");
    b.commit("b.txt", "b\n", "second");
    b.finish();
    repo.add_remote();
    repo.commit("c.txt", "c\n", "third");
    let (mut rt, key) = open(&repo);
    ready(&mut rt, &key, &repo);
    let state = rt.repo(&key).unwrap();
    let list = state.rewritable().unwrap();
    assert_eq!(list.commits.len(), 3);
    assert_eq!(list.stop, RewriteStop::Root);
    let pushed: Vec<bool> = list.commits.iter().map(|c| c.pushed).collect();
    assert_eq!(pushed, [false, true, true]);
    let first = oid(&repo, "HEAD~2");
    assert_eq!(
        state.rewrite_reach(&first, &RewriteAction::Drop),
        Ok((3, 2))
    );

    // Dropping a pushed root commit; undo is offered though HEAD is not new.
    let before = repo.head();
    edit(&mut rt, &key, &repo, "HEAD~2", RewriteAction::Drop);
    assert_eq!(repo.git(&["log", "--format=%s"]).trim(), "third\nsecond");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    ok(&mut rt, &key, |rt| rt.undo_rebase(&key));
    assert_eq!(repo.head(), before);

    // Dropping HEAD leaves the pushed commit: still undoable.
    edit(&mut rt, &key, &repo, "HEAD", RewriteAction::Drop);
    assert_eq!(repo.head(), oid(&repo, "origin/main"));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
}
