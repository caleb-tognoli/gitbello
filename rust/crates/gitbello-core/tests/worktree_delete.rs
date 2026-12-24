//! Deleting worktrees with their changes shelved first: alone, with the
//! branch, detached, through Clean up, and what stops a delete before or
//! after the shelf is made, on temporary repositories.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::ops::WorktreeOp;
use gitbello_core::repo::Shelf;
use gitbello_core::runtime::{BranchDelete, Runtime, WorktreeRemoval};
use support::rt::{ok, open, outcome, settle};
use support::{path_arg, TestRepo};

fn shelving(path: &Path) -> WorktreeRemoval {
    WorktreeRemoval {
        path: path.to_path_buf(),
        force: true,
        shelve: true,
    }
}

fn shelves(rt: &Runtime, key: &Path) -> Vec<Shelf> {
    rt.repo(key).expect("open").shelves().to_vec()
}

/// Edits `a.txt` (staged) and adds `new file.txt` in the worktree at `path`.
fn dirty(repo: &TestRepo, path: &Path, text: &str) {
    fs::write(path.join("a.txt"), format!("{text}\n")).expect("write a.txt");
    repo.git(&["-C", &path_arg(path), "add", "a.txt"]);
    fs::write(path.join("new file.txt"), format!("new {text}\n")).expect("write new file.txt");
}

/// The newest shelf holds what [`dirty`] wrote, on `branch`, and is the one
/// the delete of `path` reports.
fn assert_shelved(
    rt: &Runtime,
    key: &Path,
    repo: &TestRepo,
    path: &Path,
    branch: &str,
    text: &str,
) {
    let shelf = shelves(rt, key).first().expect(text).clone();
    let folder = path.file_name().expect("a folder name").to_string_lossy();
    assert_eq!(
        shelf.name,
        format!("Left when deleting {folder}"),
        "{text}: name"
    );
    assert_eq!(shelf.branch.as_deref(), Some(branch), "{text}: branch");
    assert!(shelf.auto, "{text}: automatic");
    let kept = rt.deleted_worktree_shelf(path).expect(text);
    assert_eq!((kept.oid, kept.files), (shelf.oid.clone(), 2), "{text}");
    let show = |spec: &str| repo.git(&["show", &format!("{}{spec}", shelf.oid)]);
    assert_eq!(show(":a.txt"), text, "{text}: the edit");
    assert_eq!(
        show("^3:new file.txt"),
        format!("new {text}"),
        "{text}: the new file"
    );
}

/// Alone, with its branch (and the branch's undo), detached with its commits
/// kept as a branch, without changes, and Clean up over a mix.
#[test]
fn shelves_a_worktrees_changes_before_deleting_it() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let alone = repo.add_worktree("alone", "ålone dir");
    let whole = repo.add_worktree("whole", "whole");
    let detached = repo.add_worktree("tmp", "detached");
    repo.git(&["-C", &path_arg(&detached), "switch", "--quiet", "--detach"]);
    let clean = repo.add_worktree("clean", "clean");
    let mixed = [
        repo.add_worktree("mix-shelved", "mix-shelved"),
        repo.add_worktree("mix-dropped", "mix-dropped"),
        repo.add_worktree("mix-clean", "mix-clean"),
    ];
    let (mut rt, key) = open(&repo);

    // Case: the worktree alone; its branch stays.
    dirty(&repo, &alone, "alone");
    ok(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, shelving(&alone), None)
    });
    assert!(!alone.exists(), "alone");
    assert_shelved(&rt, &key, &repo, &alone, "alone", "alone");
    assert!(rt.repo(&key).unwrap().branch("alone").is_some(), "alone");

    // Case: with its branch; undo brings the branch back under its shelf.
    dirty(&repo, &whole, "whole");
    let delete = BranchDelete {
        branch: Some("whole".into()),
        remote: None,
        worktree: Some(shelving(&whole)),
    };
    ok(&mut rt, &key, |rt| rt.delete_branch(&key, delete));
    assert!(!whole.exists(), "with its branch");
    assert!(rt.repo(&key).unwrap().branch("whole").is_none());
    assert_shelved(&rt, &key, &repo, &whole, "whole", "whole");
    ok(&mut rt, &key, |rt| rt.undo_branch_delete(&key, "whole"));
    assert!(rt.repo(&key).unwrap().branch("whole").is_some(), "undone");
    assert_eq!(shelves(&rt, &key).len(), 2, "undone: the shelf stays");

    // Case: detached, its commit kept as a branch: the shelf goes there.
    dirty(&repo, &detached, "detached");
    let head = repo.git(&["rev-parse", "main"]);
    ok(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, shelving(&detached), Some(("rescued".into(), head)))
    });
    assert_shelved(&rt, &key, &repo, &detached, "rescued", "detached");

    // Case: nothing to shelve.
    ok(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, shelving(&clean), None)
    });
    assert!(!clean.exists(), "clean");
    assert_eq!(rt.deleted_worktree_shelf(&clean), None, "clean");
    assert_eq!(shelves(&rt, &key).len(), 3, "clean");

    // Case: Clean up, one shelved, one not, one without changes.
    dirty(&repo, &mixed[0], "mixed");
    dirty(&repo, &mixed[1], "dropped");
    let items = vec![
        (shelving(&mixed[0]), "mix-shelved".to_owned()),
        (
            WorktreeRemoval::new(mixed[1].clone(), true),
            "mix-dropped".to_owned(),
        ),
        (
            WorktreeRemoval::new(mixed[2].clone(), false),
            "mix-clean".to_owned(),
        ),
    ];
    ok(&mut rt, &key, |rt| rt.cleanup(&key, items, true, false));
    assert!(mixed.iter().all(|path| !path.exists()), "clean up");
    assert_eq!(shelves(&rt, &key).len(), 4, "clean up: one shelf");
    assert_shelved(&rt, &key, &repo, &mixed[0], "mix-shelved", "mixed");
    assert_eq!(rt.deleted_worktree_shelf(&mixed[1]), None, "clean up");
}

/// Conflicts, which git can't stash; a removal git refuses; and, on
/// Windows, a program running from the folder and a file held open there.
#[test]
fn a_stopped_delete_keeps_the_changes() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let conflicted = repo.add_worktree("conflicted", "conflicted");
    let refused = repo.add_worktree("refused", "refused");
    let git_in = |path: &Path, args: &[&str]| {
        let dir = path_arg(path);
        let mut all = vec!["-C", dir.as_str()];
        all.extend_from_slice(args);
        repo.try_git(&all)
    };
    fs::write(conflicted.join("a.txt"), "theirs\n").unwrap();
    git_in(&conflicted, &["commit", "--quiet", "-am", "theirs"]).unwrap();
    repo.commit("a.txt", "ours\n", "ours");
    assert!(git_in(&conflicted, &["merge", "--quiet", "main"]).is_err());
    let (mut rt, key) = open(&repo);

    // Case: conflicts. Nothing is shelved or deleted.
    let before = fs::read_to_string(conflicted.join("a.txt")).unwrap();
    assert!(before.contains("<<<<<<<"), "conflicts: {before}");
    outcome(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, shelving(&conflicted), None)
    })
    .expect("conflicts can't be shelved");
    assert_eq!(
        fs::read_to_string(conflicted.join("a.txt")).unwrap(),
        before,
        "conflicts: untouched"
    );
    assert!(shelves(&rt, &key).is_empty(), "conflicts");

    // Case: locked, and not forced: the changes go back, staged as before.
    dirty(&repo, &refused, "refused");
    let lock = WorktreeOp::Lock {
        path: refused.clone(),
        reason: String::new(),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, lock));
    let removal = WorktreeRemoval {
        force: false,
        ..shelving(&refused)
    };
    outcome(&mut rt, &key, |rt| rt.delete_worktree(&key, removal, None)).expect("locked");
    let status = git_in(&refused, &["status", "--porcelain"]).unwrap();
    assert_eq!(
        status.stdout_text().trim_end(),
        "M  a.txt\n?? \"new file.txt\"",
        "refused: back"
    );
    settle(&mut rt, &key);
    assert_eq!(repo.git(&["stash", "list"]), "", "refused: no shelf");
    assert_eq!(rt.deleted_worktree_shelf(&refused), None, "refused");

    #[cfg(windows)]
    {
        use gitbello_core::git::GitErrorKind;
        use std::os::windows::fs::OpenOptionsExt;

        // Case: a program runs from the folder: stopped before the shelf.
        let mut child = support::run_from(&refused);
        let err = outcome(&mut rt, &key, |rt| {
            rt.delete_worktree(&key, shelving(&refused), None)
        })
        .expect("in use");
        assert_eq!(err.kind, GitErrorKind::InUse, "in use: {err}");
        assert_eq!(repo.git(&["stash", "list"]), "", "in use: no shelf");
        child.kill().unwrap();
        child.wait().unwrap();

        // Case: a file held open leaves part of the folder: the shelf is
        // made, and trying again finishes with the same one.
        let left = repo.add_worktree("left", "left");
        fs::create_dir_all(left.join("sub")).unwrap();
        fs::write(left.join("sub").join("held.txt"), "x\n").unwrap();
        git_in(&left, &["add", "sub"]).unwrap();
        git_in(&left, &["commit", "--quiet", "-m", "held"]).unwrap();
        dirty(&repo, &left, "left");
        settle(&mut rt, &key);
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(left.join("sub").join("held.txt"))
            .unwrap();
        let err = outcome(&mut rt, &key, |rt| {
            rt.delete_worktree(&key, shelving(&left), None)
        })
        .expect("left");
        assert_eq!(err.kind, GitErrorKind::FolderLeft, "left: {err}");
        assert_shelved(&rt, &key, &repo, &left, "left", "left");
        drop(held);
        ok(&mut rt, &key, |rt| {
            rt.delete_worktree(&key, shelving(&left), None)
        });
        assert!(!left.exists(), "left: finished");
        assert_shelved(&rt, &key, &repo, &left, "left", "left");
    }
}
