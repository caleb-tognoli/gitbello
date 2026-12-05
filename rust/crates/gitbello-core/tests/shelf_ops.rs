//! Shelf operations (docs/SHELF_OPERATIONS.md): shelves follow a branch
//! renamed in gitbello and back on its undo, a shelf moves to another
//! branch, Clean up shelves' classification and dropping several shelves
//! in one step, on real temporary repositories.

use crate::support;

use std::path::Path;

use gitbello_core::git::GitErrorKind;
use gitbello_core::ops::RefOp;
use gitbello_core::repo::Shelf;
use gitbello_core::runtime::{JobState, Runtime, RuntimeEvent, MOVE_SHELVES_JOB_LABEL};
use gitbello_core::undo_order::UndoKind;
use support::rt::{ok, open, outcome, poll_until, settle};
use support::TestRepo;

fn shelves(rt: &Runtime, key: &Path) -> Vec<Shelf> {
    rt.repo(key).expect("open").shelves().to_vec()
}

fn named(rt: &Runtime, key: &Path, name: &str) -> Shelf {
    shelves(rt, key)
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no shelf {name}: {:?}", shelves(rt, key)))
}

/// `(name, branch)` of every shelf, newest first.
fn listed(rt: &Runtime, key: &Path) -> Vec<(String, Option<String>)> {
    shelves(rt, key)
        .into_iter()
        .map(|s| (s.name, s.branch))
        .collect()
}

/// Stashes the change of `file` with `message`, as gitbello does
/// (`stash push -m`), on the fixture's clock (2023: an old shelf).
fn stash_old(repo: &TestRepo, file: &str, message: &str) {
    repo.write(file, &format!("{message}\n"));
    repo.git(&["stash", "push", "--quiet", "-m", message]);
}

/// Like [`stash_old`], dated now.
fn stash_new(repo: &TestRepo, file: &str, message: &str) {
    repo.write(file, &format!("{message}\n"));
    repo.app_runner()
        .write(repo.path())
        .args(["stash", "push", "--quiet", "-m", message])
        .run()
        .unwrap_or_else(|err| panic!("stash failed: {err}"));
}

fn rename(old: &str, new: &str) -> RefOp {
    RefOp::RenameBranch {
        old: old.into(),
        new: new.into(),
    }
}

/// Re-reads the stash list (changed outside the runtime) and waits for it.
fn refresh_stashes(rt: &mut Runtime, key: &Path) {
    use gitbello_core::jobs::{RefreshKind, RefreshSet};
    rt.refresh(key, RefreshSet::EMPTY.with(RefreshKind::Stashes));
    settle(rt, key);
}

#[test]
fn shelves_follow_a_renamed_branch_and_go_back_on_undo() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.git(&["switch", "--quiet", "-c", "töpic"]);
    stash_new(
        &repo,
        "a.txt",
        "gitbello-shelf (auto): töpic: Left on töpic",
    );
    stash_new(&repo, "a.txt", "gitbello-shelf: töpic: half done");
    // A stash made outside gitbello is on its branch too.
    repo.stash("a.txt", "plain\n", "plain stash");
    stash_new(&repo, "a.txt", "gitbello-shelf: main: on main");
    let (mut rt, key) = open(&repo);
    let before = shelves(&rt, &key);

    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, rename("töpic", "renamed"))
    });
    // `ok` settles: the follow-up ran too.
    assert_eq!(
        listed(&rt, &key),
        [
            ("plain stash".into(), Some("renamed".into())),
            ("half done".into(), Some("renamed".into())),
            ("Left on töpic".into(), Some("renamed".into())),
            ("on main".into(), Some("main".into())),
        ],
        "the branch's shelves moved in their order (to the top), the others stayed"
    );
    for old in &before {
        let now = shelves(&rt, &key)
            .into_iter()
            .find(|s| s.oid == old.oid)
            .expect("same commit");
        assert_eq!(
            (now.name.as_str(), now.auto, now.made_here, now.time),
            (old.name.as_str(), old.auto, old.made_here, old.time),
            "name, automatic flag, origin and date kept"
        );
    }
    assert!(repo.git(&["for-each-ref", "refs/gitbello/"]).is_empty());

    let state = rt.repo(&key).expect("open");
    assert!(state.can_undo_rename_branch("töpic", "renamed"));
    assert!(!state.can_undo_rename_branch("renamed", "töpic"));
    ok(&mut rt, &key, |rt| {
        rt.undo_rename_branch(&key, "töpic", "renamed")
    });
    assert_eq!(repo.git(&["branch", "--show-current"]), "töpic");
    let back: Vec<Option<String>> = shelves(&rt, &key).into_iter().map(|s| s.branch).collect();
    assert_eq!(
        back,
        [
            Some("töpic".into()),
            Some("töpic".into()),
            Some("töpic".into()),
            Some("main".into())
        ]
    );
    assert!(!rt
        .repo(&key)
        .expect("open")
        .can_undo_rename_branch("töpic", "renamed"));
}

#[test]
fn undoing_a_rename_is_refused_once_the_old_name_is_taken() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.branch("topic");
    let (mut rt, key) = open(&repo);
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, rename("topic", "renamed"))
    });
    repo.branch("topic");
    let error = outcome(&mut rt, &key, |rt| {
        rt.undo_rename_branch(&key, "topic", "renamed")
    })
    .expect("refused");
    assert_eq!(error.kind, GitErrorKind::Stale, "{error}");
    assert!(error.stderr.contains("topic exists again"), "{error}");
}

#[test]
fn a_failed_follow_up_leaves_every_shelf_on_the_old_name() {
    let repo = TestRepo::init();
    let base = repo.commit("a.txt", "a\n", "base");
    repo.branch("topic");
    stash_new(&repo, "a.txt", "gitbello-shelf: topic: first");
    // An entry `stash store` refuses (not a stash commit) fails the second
    // re-store, after the first moved.
    repo.git(&[
        "update-ref",
        "--create-reflog",
        "-m",
        "On topic: broken",
        "refs/stash",
        &base,
    ]);
    stash_new(&repo, "a.txt", "gitbello-shelf: topic: third");
    let (mut rt, key) = open(&repo);
    let before = listed(&rt, &key);
    assert_eq!(before.len(), 3, "{before:?}");

    let job = rt.ref_op(&key, rename("topic", "renamed"));
    let events = poll_until(&mut rt, |_, ev| {
        ev.iter().any(|e| {
            matches!(e, RuntimeEvent::Job { label, state: JobState::Finished(_), .. }
                if label == MOVE_SHELVES_JOB_LABEL)
        })
    });
    let follow = events.iter().find_map(|e| match e {
        RuntimeEvent::Job {
            label,
            state: JobState::Finished(error),
            ..
        } if label == MOVE_SHELVES_JOB_LABEL => Some(error.clone()),
        _ => None,
    });
    let error = follow.flatten().expect("the follow-up fails");
    assert!(
        error.stderr.contains("the shelves stayed on topic"),
        "{error}"
    );
    assert!(support::rt::result(&events, job.expect("job")).is_some_and(|e| e.is_none()));
    refresh_stashes(&mut rt, &key);
    let mut after = listed(&rt, &key);
    let mut want = before;
    after.sort();
    want.sort();
    assert_eq!(after, want, "every shelf is on topic again");
    assert!(repo
        .git(&["branch", "--list", "renamed"])
        .contains("renamed"));
}

#[test]
fn a_shelf_moves_to_another_branch_and_back() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.branch("other");
    stash_new(&repo, "a.txt", "gitbello-shelf (auto): main: Left on main");
    stash_new(&repo, "a.txt", "gitbello-shelf: main: newer");
    let (mut rt, key) = open(&repo);
    let shelf = named(&rt, &key, "Left on main");
    assert!(
        rt.move_shelf(&key, &shelf.oid, "main").is_none(),
        "already there"
    );

    ok(&mut rt, &key, |rt| rt.move_shelf(&key, &shelf.oid, "other"));
    let moved = named(&rt, &key, "Left on main");
    assert_eq!(
        (
            moved.oid.as_str(),
            moved.branch.as_deref(),
            moved.auto,
            moved.time
        ),
        (shelf.oid.as_str(), Some("other"), true, shelf.time)
    );
    assert_eq!(named(&rt, &key, "newer").branch.as_deref(), Some("main"));
    assert!(rt.repo(&key).expect("open").can_undo_shelf_move(&shelf.oid));

    ok(&mut rt, &key, |rt| rt.undo_shelf_move(&key, &shelf.oid));
    let back = named(&rt, &key, "Left on main");
    assert_eq!(
        (back.oid.as_str(), back.branch.as_deref(), back.auto),
        (shelf.oid.as_str(), Some("main"), true)
    );
    assert!(!rt.repo(&key).expect("open").can_undo_shelf_move(&shelf.oid));
}

#[test]
fn undoing_a_move_is_refused_once_the_shelf_moved_on() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.branch("other");
    stash_new(&repo, "a.txt", "gitbello-shelf: main: work");
    let (mut rt, key) = open(&repo);
    let shelf = named(&rt, &key, "work");
    ok(&mut rt, &key, |rt| rt.move_shelf(&key, &shelf.oid, "other"));
    // Moved again outside gitbello's undo record.
    let oid = shelf.oid.clone();
    repo.git(&["stash", "drop", "--quiet"]);
    repo.git(&["stash", "store", "-m", "gitbello-shelf: third: work", &oid]);
    refresh_stashes(&mut rt, &key);
    let error = outcome(&mut rt, &key, |rt| rt.undo_shelf_move(&key, &oid)).expect("refused");
    assert_eq!(error.kind, GitErrorKind::Stale, "{error}");
    assert_eq!(named(&rt, &key, "work").branch.as_deref(), Some("third"));
}

#[test]
fn cleanup_lists_gone_old_and_merged_shelves_with_their_reasons() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.commit("b.txt", "b\n", "second file");
    // `live` has work of its own; `merged` is merged; `squashed` was
    // cherry-picked onto main.
    repo.git(&["switch", "--quiet", "-c", "live"]);
    repo.commit("live.txt", "l\n", "live work");
    repo.git(&["switch", "--quiet", "-c", "merged", "main"]);
    repo.commit("m.txt", "m\n", "merged work");
    repo.git(&["switch", "--quiet", "-c", "squashed", "main"]);
    let squash = repo.commit("s.txt", "s\n", "squashed work");
    repo.checkout("main");
    repo.merge("merged", "Merge merged");
    repo.git(&["cherry-pick", &squash]);

    stash_new(&repo, "a.txt", "gitbello-shelf: live: fresh live");
    stash_old(&repo, "a.txt", "gitbello-shelf (auto): live: old live");
    stash_new(&repo, "a.txt", "gitbello-shelf: merged: merged work");
    stash_new(&repo, "a.txt", "gitbello-shelf: squashed: squashed work");
    // Two files: the count says so.
    repo.write("b.txt", "b2\n");
    stash_new(&repo, "a.txt", "gitbello-shelf: deleted: gone work");
    stash_old(&repo, "a.txt", "gitbello-shelf: deleted: old gone work");
    stash_new(&repo, "a.txt", "gitbello-shelf: HEAD: detached");
    stash_old(&repo, "a.txt", "gitbello-shelf: HEAD: old detached");
    stash_old(&repo, "a.txt", "gitbello-shelf: main: old main");
    let (mut rt, key) = open(&repo);

    rt.load_shelf_cleanup(&key).expect("job");
    poll_until(&mut rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::ShelfCleanupLoaded { .. }))
    });
    let found: Vec<(String, usize, bool, bool, bool)> = rt
        .repo(&key)
        .and_then(|s| s.shelf_cleanup())
        .expect("loaded")
        .iter()
        .map(|c| (c.shelf.name.clone(), c.files, c.gone, c.old, c.merged))
        .collect();
    let row = |name: &str, files, gone, old, merged| (name.to_owned(), files, gone, old, merged);
    assert_eq!(
        found,
        [
            row("old main", 1, false, true, false),
            row("old detached", 1, false, true, false),
            row("old gone work", 1, true, true, false),
            row("gone work", 2, true, false, false),
            row("squashed work", 1, false, false, true),
            row("merged work", 1, false, false, true),
            row("old live", 1, false, true, false),
        ],
        "each listed shelf once, newest first; fresh live and detached are not"
    );
}

#[test]
fn several_shelves_go_in_one_step_and_come_back_with_one_undo() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    for name in ["one", "two", "keep", "three"] {
        stash_new(&repo, "a.txt", &format!("gitbello-shelf: main: {name}"));
    }
    let (mut rt, key) = open(&repo);
    let before = shelves(&rt, &key);
    let oid = |name: &str| named(&rt, &key, name).oid;
    let picked = vec![
        oid("one"),
        oid("three"),
        oid("two"),
        // Dropped from elsewhere meanwhile: skipped.
        "0123456789abcdef0123456789abcdef01234567".to_owned(),
    ];

    ok(&mut rt, &key, |rt| rt.discard_shelves(&key, picked));
    assert_eq!(listed(&rt, &key), [("keep".into(), Some("main".into()))]);
    let state = rt.repo(&key).expect("open");
    assert!(state.can_undo_shelf_discard());
    assert_eq!(state.newest_undo(), Some(UndoKind::ShelfDiscard));

    ok(&mut rt, &key, |rt| rt.undo_shelf_discard(&key));
    let after: Vec<String> = shelves(&rt, &key).into_iter().map(|s| s.oid).collect();
    let mut want: Vec<String> = before.iter().map(|s| s.oid.clone()).collect();
    // The others came back above `keep`, in their order.
    let keep = want.remove(1);
    want.push(keep);
    assert_eq!(after, want);
    assert!(!rt.repo(&key).expect("open").can_undo_shelf_discard());
}
