//! Per-file shelf edits on real throwaway repositories.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::repo::{Shelf, ShelfFile};
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{open, outcome, poll_until, settle, succeed};
use support::TestRepo;

fn shelf(rt: &Runtime, key: &Path) -> Shelf {
    rt.repo(key)
        .expect("open repository")
        .shelves()
        .first()
        .expect("shelf")
        .clone()
}

fn files(rt: &mut Runtime, key: &Path, oid: &str) -> Vec<ShelfFile> {
    rt.load_shelf_files(key, oid).expect("load");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::ShelfLoaded { oid: id, .. } if id == oid))
    });
    rt.repo(key)
        .expect("open repository")
        .shelf_files(oid)
        .expect("loaded files")
        .to_vec()
}

fn create(rt: &mut Runtime, key: &Path) -> Shelf {
    // Match the UI, which sends explicit worktree-relative paths.
    let paths = rt
        .repo(key)
        .expect("open")
        .status()
        .expect("status")
        .changes
        .iter()
        .map(|c| c.path.clone())
        .collect();
    let job = rt.shelve(key, paths, "mixed work");
    succeed(rt, key, job);
    shelf(rt, key)
}

#[test]
fn restore_one_preserves_staging_unrelated_local_edits_and_the_remainder() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a base\n", "base");
    repo.commit("b.txt", "b base\n", "base b");
    repo.commit("local.txt", "local base\n", "base local");
    repo.write("a.txt", "a staged\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "a working\n");
    repo.write("b.txt", "b saved\n");
    repo.write("new ünï.txt", "new saved\n");
    let (mut rt, key) = open(&repo);
    let original = create(&mut rt, &key);
    assert!(
        !repo.path().join("new ünï.txt").exists(),
        "untracked file was shelved; status: {}; stored: {}",
        repo.git(&["status", "--porcelain"]),
        repo.git(&[
            "stash",
            "show",
            "--only-untracked",
            "--name-only",
            &original.oid
        ])
    );
    repo.write("local.txt", "unrelated staged\n");
    repo.git(&["add", "local.txt"]);
    let job = rt.restore_shelf_files(&key, &original.oid, &[PathBuf::from("a.txt")]);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "a working\n"
    );
    assert_eq!(repo.git(&["show", ":a.txt"]), "a staged");
    assert_eq!(repo.git(&["show", ":local.txt"]), "unrelated staged");
    assert_eq!(
        fs::read_to_string(repo.path().join("b.txt")).unwrap(),
        "b base\n"
    );
    assert!(!repo.path().join("new ünï.txt").exists());
    let remainder = shelf(&rt, &key);
    assert_ne!(remainder.oid, original.oid);
    assert_eq!(
        remainder.time, original.time,
        "the shelf keeps its original date"
    );
    assert_eq!(
        (remainder.name, remainder.branch, remainder.auto),
        (original.name, original.branch, original.auto)
    );
    let listed = files(&mut rt, &key, &remainder.oid);
    assert_eq!(
        listed.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
        [PathBuf::from("b.txt"), PathBuf::from("new ünï.txt")]
    );
    let job = rt.restore_shelf_files(&key, &remainder.oid, &[PathBuf::from("new ünï.txt")]);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read_to_string(repo.path().join("new ünï.txt")).unwrap(),
        "new saved\n"
    );
    assert_eq!(repo.git(&["show", ":a.txt"]), "a staged");
    assert_eq!(repo.git(&["show", ":local.txt"]), "unrelated staged");
    let remainder = shelf(&rt, &key);
    let job = rt.restore_shelf_files(&key, &remainder.oid, &[PathBuf::from("b.txt")]);
    succeed(&mut rt, &key, job);
    assert!(rt.repo(&key).unwrap().shelves().is_empty());
    assert_eq!(
        fs::read_to_string(repo.path().join("b.txt")).unwrap(),
        "b saved\n"
    );
    assert!(repo
        .git(&["for-each-ref", "refs/gitbello/shelf-backup/"])
        .is_empty());
}

fn named(rt: &Runtime, key: &Path, name: &str) -> Shelf {
    let all = rt.repo(key).expect("open repository").shelves();
    all.iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no shelf {name}: {all:?}"))
        .clone()
}

fn listed(rt: &mut Runtime, key: &Path, oid: &str) -> Vec<PathBuf> {
    files(rt, key, oid).into_iter().map(|f| f.path).collect()
}

fn read(repo: &TestRepo, file: &str) -> String {
    fs::read_to_string(repo.path().join(file)).expect("read")
}

fn no_backup_refs(repo: &TestRepo) -> bool {
    repo.git(&["for-each-ref", "refs/gitbello/shelf-backup/"])
        .is_empty()
}

/// Discarding files from a shelf leaves a remainder and touches no working
/// file; Undo puts the shelf back. Cases: one file (another worktree
/// follows), several files (an older shelf's neighbour untouched), a
/// folder's files restored in one rewrite, the last file (the shelf goes),
/// then an Undo refused once the remainder was renamed or dropped.
#[test]
fn discarding_files_leaves_a_remainder_and_undo_puts_the_shelf_back() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("src/a.txt", "a base\n", "base");
    b.commit("keep.txt", "keep base\n", "base keep");
    b.finish();
    let other_dir = repo.add_worktree("other", "other");
    repo.write("src/a.txt", "a saved\n");
    repo.write("src/new.txt", "new saved\n");
    repo.write("keep.txt", "keep saved\n");
    let (mut rt, key) = open(&repo);
    let original = create(&mut rt, &key);
    let other_key = rt.open(&other_dir);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&other_key).is_some_and(|s| !s.shelves().is_empty())
    });

    // One file: the remainder replaces the shelf here and in the other
    // worktree; working files stay as they are.
    repo.write("local.txt", "keep me\n");
    let before = repo.git(&["status", "--porcelain"]);
    let job = rt
        .discard_shelf_files(&key, &original.oid, &[PathBuf::from("src/new.txt")])
        .unwrap();
    let events = poll_until(&mut rt, |rt, events| {
        support::rt::result(events, job).is_some()
            && rt
                .repo(&other_key)
                .is_some_and(|s| s.shelves().first().is_some_and(|s| s.oid != original.oid))
    });
    assert!(
        events.iter().any(|e| matches!(e, RuntimeEvent::ShelfReplaced { repo, old_oid, new_oid: Some(_) } if repo == &other_key && old_oid == &original.oid)),
        "one: the other worktree hears of the replacement"
    );
    settle(&mut rt, &key);
    let remainder = shelf(&rt, &key);
    assert_eq!(
        remainder.oid,
        shelf(&rt, &other_key).oid,
        "one: same shelf in both"
    );
    assert_eq!(
        files(&mut rt, &key, &remainder.oid).len(),
        2,
        "one: two files left"
    );
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        before,
        "one: working files untouched"
    );
    assert!(
        rt.repo(&key).unwrap().can_undo_shelf_discard(),
        "one: undoable"
    );
    let job = rt.undo_shelf_discard(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        shelf(&rt, &key).oid,
        original.oid,
        "one: undo brings the shelf back"
    );
    assert_eq!(
        rt.repo(&key).unwrap().shelves().len(),
        1,
        "one: not duplicated"
    );
    assert_eq!(
        files(&mut rt, &key, &original.oid).len(),
        3,
        "one: every file back"
    );
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        before,
        "one: undo touches no working file"
    );
    assert!(no_backup_refs(&repo), "one: no backup refs left");
    assert!(
        !rt.repo(&key).unwrap().can_undo_shelf_discard(),
        "one: undo is used up"
    );

    // Several files of the older of two shelves: one undo; the newer shelf
    // stays as it was.
    repo.write("other.txt", "other saved\n");
    repo.write("other2.txt", "other2 saved\n");
    let job = rt.shelve(
        &key,
        vec![PathBuf::from("other.txt"), PathBuf::from("other2.txt")],
        "other",
    );
    succeed(&mut rt, &key, job);
    let other = named(&rt, &key, "other");
    let before = repo.git(&["status", "--porcelain"]);
    let job = rt.discard_shelf_files(
        &key,
        &original.oid,
        &[PathBuf::from("src/a.txt"), PathBuf::from("src/new.txt")],
    );
    succeed(&mut rt, &key, job);
    let remainder = named(&rt, &key, "mixed work");
    assert_eq!(
        listed(&mut rt, &key, &remainder.oid),
        [PathBuf::from("keep.txt")],
        "several: the rest stays"
    );
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        before,
        "several: working files untouched"
    );
    let all = rt.repo(&key).unwrap().shelves();
    assert!(
        all.len() == 2 && all.contains(&other),
        "several: the newer shelf is untouched"
    );
    let job = rt.undo_shelf_discard(&key);
    succeed(&mut rt, &key, job);
    let all = rt.repo(&key).unwrap().shelves();
    assert!(
        all.len() == 2 && all.contains(&other),
        "several undo: the newer shelf is untouched"
    );
    assert!(
        all.iter().any(|s| s.oid == original.oid),
        "several undo: the shelf is back"
    );
    assert_eq!(
        files(&mut rt, &key, &original.oid).len(),
        3,
        "several undo: every file back"
    );

    // A folder's files restored in one go: modified and untracked come back
    // together, the file outside stays shelved.
    let folder = [PathBuf::from("src/a.txt"), PathBuf::from("src/new.txt")];
    let job = rt.restore_shelf_files(&key, &original.oid, &folder);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "src/a.txt"), "a saved\n", "folder");
    assert_eq!(read(&repo, "src/new.txt"), "new saved\n", "folder");
    assert_eq!(
        read(&repo, "keep.txt"),
        "keep base\n",
        "folder: the file outside stays"
    );
    let remainder = named(&rt, &key, "mixed work");
    assert_eq!(
        listed(&mut rt, &key, &remainder.oid),
        [PathBuf::from("keep.txt")],
        "folder: the rest stays shelved"
    );
    assert!(
        rt.restore_shelf_files(&key, &remainder.oid, &[]).is_none(),
        "folder: no files, no job"
    );

    // The last file: the shelf goes, and Undo brings it back.
    let job = rt.discard_shelf_files(&key, &remainder.oid, &[PathBuf::from("keep.txt")]);
    succeed(&mut rt, &key, job);
    assert_eq!(
        rt.repo(&key).unwrap().shelves(),
        std::slice::from_ref(&other),
        "last file: the shelf goes"
    );
    let job = rt.undo_shelf_discard(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        named(&rt, &key, "mixed work").oid,
        remainder.oid,
        "last file: undo"
    );

    // Undo is refused, and stays offered, once the remainder was renamed,
    // then once it is gone.
    let job = rt.discard_shelf_files(&key, &other.oid, &[PathBuf::from("other2.txt")]);
    succeed(&mut rt, &key, job);
    let other_left = named(&rt, &key, "other");
    let job = rt.rename_shelf(&key, &other_left.oid, "changed name");
    succeed(&mut rt, &key, job);
    for case in ["renamed", "dropped"] {
        if case == "dropped" {
            let at = repo
                .git(&["stash", "list", "--format=%H"])
                .lines()
                .position(|oid| oid == other_left.oid)
                .expect("the renamed remainder is a stash");
            repo.git(&["stash", "drop", "-q", &format!("stash@{{{at}}}")]);
        }
        assert!(
            outcome(&mut rt, &key, |rt| rt.undo_shelf_discard(&key)).is_some(),
            "{case}: undo is refused"
        );
        assert!(
            rt.repo(&key).unwrap().can_undo_shelf_discard(),
            "{case}: and still offered"
        );
        assert_eq!(
            repo.git(&["stash", "list", "--format=%H"])
                .lines()
                .any(|oid| oid == other_left.oid),
            case == "renamed",
            "{case}: the remainder is left as it is"
        );
    }
}

/// The kinds of shelved file, with their paths.
const KINDS: [(&str, &str); 4] = [
    ("added", "new ü file.txt"),
    ("deleted", "deleted.txt"),
    ("renamed", "renamed ü file.txt"),
    ("binary", "bin.dat"),
];

/// A shelf holding each kind of file (an added, a deleted, a renamed and a
/// binary one) beside a modified one, opened: the repository, the runtime,
/// its key, the shelf and its files, sorted.
fn each_kind() -> (TestRepo, Runtime, PathBuf, Shelf, Vec<PathBuf>) {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("original.txt", "original content\n", "base");
    b.commit("deleted.txt", "deleted content\n", "base deleted");
    b.commit("bin.dat", "text for now\n", "base bin");
    b.commit("keep.txt", "keep base\n", "base keep");
    b.finish();
    repo.write("new ü file.txt", "added\n");
    repo.git(&["add", "new ü file.txt"]);
    fs::remove_file(repo.path().join("deleted.txt")).expect("delete");
    repo.git(&["mv", "original.txt", "renamed ü file.txt"]);
    fs::write(repo.path().join("bin.dat"), [0, 255, 1, 0]).expect("write");
    repo.write("keep.txt", "keep saved\n");
    // The source of a staged rename no longer matches an explicit stash
    // pathspec, so build this fixture using git's all-files mode.
    repo.git(&[
        "stash",
        "push",
        "--include-untracked",
        "-q",
        "-m",
        "mixed work",
    ]);
    let (mut rt, key) = open(&repo);
    let original = shelf(&rt, &key);
    assert!(
        repo.git(&["status", "--porcelain"]).is_empty(),
        "shelving left local changes: {}",
        repo.git(&["status", "--porcelain"])
    );
    let mut every: Vec<PathBuf> = listed(&mut rt, &key, &original.oid);
    every.sort();
    assert_eq!(every.len(), 5, "{every:?}");
    (repo, rt, key, original, every)
}

/// Each kind of shelved file discarded on its own, then undone.
#[test]
fn discard_each_kind_of_file_and_undo() {
    let (repo, mut rt, key, original, every) = each_kind();
    for (kind, path) in KINDS {
        let job = rt.discard_shelf_files(&key, &original.oid, &[PathBuf::from(path)]);
        succeed(&mut rt, &key, job);
        let remainder = shelf(&rt, &key);
        let mut left = listed(&mut rt, &key, &remainder.oid);
        left.sort();
        let want: Vec<PathBuf> = every
            .iter()
            .filter(|p| *p != Path::new(path))
            .cloned()
            .collect();
        assert_eq!(left, want, "discard {kind}: the rest stays shelved");
        assert!(
            repo.git(&["status", "--porcelain"]).is_empty(),
            "discard {kind}: no working file changes"
        );
        let job = rt.undo_shelf_discard(&key);
        succeed(&mut rt, &key, job);
        assert_eq!(shelf(&rt, &key).oid, original.oid, "discard {kind}: undo");
    }
}

/// Each kind of shelved file restored on its own; the modified file beside
/// them stays shelved.
#[test]
fn restore_each_kind_of_file() {
    let (repo, mut rt, key, original, every) = each_kind();
    let mut left = every.clone();
    let mut oid = original.oid.clone();
    for (kind, path) in KINDS {
        let job = rt.restore_shelf_files(&key, &oid, &[PathBuf::from(path)]);
        succeed(&mut rt, &key, job);
        left.retain(|p| p != Path::new(path));
        oid = shelf(&rt, &key).oid;
        let mut list = listed(&mut rt, &key, &oid);
        list.sort();
        assert_eq!(list, left, "restore {kind}: the rest stays shelved");
        assert_eq!(read(&repo, "keep.txt"), "keep base\n", "restore {kind}");
        match kind {
            "added" => assert_eq!(read(&repo, path), "added\n", "{kind}"),
            "deleted" => assert!(!repo.path().join(path).exists(), "{kind}"),
            "renamed" => {
                assert!(!repo.path().join("original.txt").exists(), "{kind}");
                assert_eq!(read(&repo, path), "original content\n", "{kind}");
            }
            "binary" => assert_eq!(
                fs::read(repo.path().join(path)).expect("read"),
                [0, 255, 1, 0],
                "{kind}"
            ),
            _ => unreachable!(),
        }
    }
    assert_eq!(left, [PathBuf::from("keep.txt")]);
}

/// Restores that cannot go through keep the shelf and local edits: a path
/// the shelf lacks or outside the repository, a file with local edits, an
/// existing ignored file the shelf would overwrite, a discard from a shelf
/// that is gone, and a file whose branch moved on (a real index conflict).
#[test]
fn refused_restores_keep_the_shelf_and_local_edits() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "base\n", "base");
    b.commit("b.txt", "base b\n", "base b");
    b.finish();
    repo.write("a.txt", "saved\n");
    repo.write("b.txt", "saved b\n");
    repo.write("new.txt", "shelved addition\n");
    repo.git(&["add", "new.txt"]);
    repo.git(&["stash", "push", "-q", "-m", "original"]);
    repo.commit("a.txt", "other branch\n", "diverged");
    repo.write(".gitignore", "new.txt\n");
    repo.write("new.txt", "local ignored file\n");
    repo.write("a.txt", "local edit\n");
    let (mut rt, key) = open(&repo);
    let original = shelf(&rt, &key);

    for path in ["missing.txt", "../a.txt", "a.txt"] {
        let error = outcome(&mut rt, &key, |rt| {
            rt.restore_shelf_files(&key, &original.oid, &[PathBuf::from(path)])
        });
        assert!(error.is_some(), "{path} must fail");
        assert_eq!(
            shelf(&rt, &key).oid,
            original.oid,
            "{path}: the shelf stays"
        );
        assert_eq!(
            read(&repo, "a.txt"),
            "local edit\n",
            "{path}: local edit kept"
        );
        assert_eq!(
            read(&repo, "b.txt"),
            "base b\n",
            "{path}: nothing else restored"
        );
    }

    // The ignored file: never overwritten.
    assert!(
        outcome(&mut rt, &key, |rt| rt.restore_shelf_files(
            &key,
            &original.oid,
            &[PathBuf::from("new.txt")]
        ))
        .is_some(),
        "ignored: refused"
    );
    assert_eq!(
        read(&repo, "new.txt"),
        "local ignored file\n",
        "ignored: kept"
    );
    assert_eq!(
        shelf(&rt, &key).oid,
        original.oid,
        "ignored: the shelf stays"
    );

    assert!(
        outcome(&mut rt, &key, |rt| rt.discard_shelf_files(
            &key,
            "deadbeef",
            &[PathBuf::from("a.txt")]
        ))
        .is_some(),
        "a missing shelf: refused"
    );

    // The branch moved on: a real conflict, staged in the index.
    repo.write("a.txt", "other branch\n");
    let error = outcome(&mut rt, &key, |rt| {
        rt.restore_shelf_files(&key, &original.oid, &[PathBuf::from("a.txt")])
    })
    .expect("conflict");
    assert_eq!(
        error.kind,
        gitbello_core::git::GitErrorKind::Conflict,
        "diverged"
    );
    assert_eq!(
        shelf(&rt, &key).oid,
        original.oid,
        "diverged: the shelf stays"
    );
    assert!(
        repo.git(&["ls-files", "--unmerged", "--", "a.txt"])
            .contains(" 3\t"),
        "diverged: the index has the conflict"
    );
    assert_eq!(
        read(&repo, "b.txt"),
        "base b\n",
        "diverged: nothing else restored"
    );
}

#[test]
fn index_only_remainders_stay_visible_and_restore_staged_and_working_versions() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "base a\n", "base");
    repo.commit("b.txt", "base b\n", "base b");
    repo.write("a.txt", "staged a\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "base a\n");
    repo.write("b.txt", "saved b\n");
    repo.git(&["stash", "push", "-q", "-m", "index only"]);
    let (mut rt, key) = open(&repo);
    let original = shelf(&rt, &key);
    let job = rt.restore_shelf_files(&key, &original.oid, &[PathBuf::from("b.txt")]);
    succeed(&mut rt, &key, job);
    let remainder = shelf(&rt, &key);
    let list = files(&mut rt, &key, &remainder.oid);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].path, Path::new("a.txt"));
    rt.select_shelf_file(&key, &remainder.oid, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    assert!(rt
        .repo(&key)
        .unwrap()
        .diff()
        .unwrap()
        .diff()
        .unwrap()
        .lines(0, 20)
        .any(|line| line.text == b"staged a"));
    let job = rt.restore_shelf_files(&key, &remainder.oid, &[PathBuf::from("a.txt")]);
    succeed(&mut rt, &key, job);
    assert_eq!(repo.git(&["show", ":a.txt"]), "staged a");
    assert_eq!(
        fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "base a\n"
    );
    assert!(rt.repo(&key).unwrap().shelves().is_empty());
}
