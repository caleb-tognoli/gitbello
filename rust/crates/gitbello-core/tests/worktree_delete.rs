//! Deleting worktrees with their changes shelved first: alone, with the
//! branch, detached, and what stops a delete before or after the shelf is
//! made, on temporary repositories.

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
/// kept as a branch, and without changes.
#[test]
fn shelves_a_worktrees_changes_before_deleting_it() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let alone = repo.add_worktree("alone", "ålone dir");
    let whole = repo.add_worktree("whole", "whole");
    let detached = repo.add_worktree("tmp", "detached");
    repo.git(&["-C", &path_arg(&detached), "switch", "--quiet", "--detach"]);
    let clean = repo.add_worktree("clean", "clean");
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
}

/// What `git stash` and `git status` say nothing of: edits hidden with Hide
/// my edits are shelved by every delete, and go back when git refuses it; a
/// repository inside the worktree stops Shelve and delete.
#[test]
fn a_delete_keeps_the_edits_git_passes_over() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let plain = repo.add_worktree("plain", "plain");
    let both = repo.add_worktree("both", "both");
    let nested = repo.add_worktree("nested", "nested");
    let git_in = |path: &Path, args: &[&str]| {
        let dir = path_arg(path);
        let mut all = vec!["-C", dir.as_str()];
        all.extend_from_slice(args);
        repo.git(&all)
    };
    let hide = |path: &Path| {
        git_in(path, &["update-index", "--skip-worktree", "a.txt"]);
        fs::write(path.join("a.txt"), "hidden\n").unwrap();
        assert_eq!(git_in(path, &["status", "--porcelain"]), "", "looks clean");
    };
    let (mut rt, key) = open(&repo);

    // Case: not forced, with another change: git refuses and nothing moves.
    hide(&plain);
    fs::write(plain.join("new.txt"), "new\n").unwrap();
    let clean = WorktreeRemoval::new(plain.clone(), false);
    outcome(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, clean.clone(), None)
    })
    .expect("not clean");
    assert_eq!(git_in(&plain, &["ls-files", "-v"]), "S a.txt", "refused");
    assert!(shelves(&rt, &key).is_empty(), "refused");

    // Case: locked, so refused after the shelf was made: hidden again.
    fs::remove_file(plain.join("new.txt")).unwrap();
    repo.git(&["worktree", "lock", &path_arg(&plain)]);
    outcome(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, clean.clone(), None)
    })
    .expect("locked");
    assert_eq!(git_in(&plain, &["ls-files", "-v"]), "S a.txt", "locked");
    assert_eq!(
        fs::read_to_string(plain.join("a.txt")).unwrap(),
        "hidden\n",
        "locked: the edit is back"
    );
    assert_eq!(repo.git(&["stash", "list"]), "", "locked: no shelf");
    repo.git(&["worktree", "unlock", &path_arg(&plain)]);

    // Case: a worktree that looks clean: its hidden edit is shelved.
    ok(&mut rt, &key, |rt| rt.delete_worktree(&key, clean, None));
    assert!(!plain.exists(), "clean");
    let kept = rt.deleted_worktree_shelf(&plain).expect("a shelf");
    assert_eq!(kept.files, 1, "clean");
    let hidden = format!("{}:a.txt", kept.oid);
    assert_eq!(repo.git(&["show", &hidden]), "hidden", "clean");

    // Case: shelving the rest too takes both on one shelf.
    hide(&both);
    fs::write(both.join("new.txt"), "new\n").unwrap();
    ok(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, shelving(&both), None)
    });
    let kept = rt.deleted_worktree_shelf(&both).expect("a shelf");
    assert_eq!(kept.files, 2, "both");
    let hidden = format!("{}:a.txt", kept.oid);
    assert_eq!(repo.git(&["show", &hidden]), "hidden", "both");
    assert_eq!(shelves(&rt, &key).len(), 2, "both: one shelf each");

    // Case: a repository inside, which git stash leaves where it is.
    fs::write(nested.join("a.txt"), "edited\n").unwrap();
    git_in(&nested, &["init", "--quiet", "inner"]);
    fs::write(nested.join("inner").join("work.txt"), "work\n").unwrap();
    git_in(&nested.join("inner"), &["add", "."]);
    git_in(&nested.join("inner"), &["commit", "--quiet", "-m", "inner"]);
    let err = outcome(&mut rt, &key, |rt| {
        rt.delete_worktree(&key, shelving(&nested), None)
    })
    .expect("a repository can't be shelved");
    assert!(err.stderr.contains("'inner'"), "nested: {err}");
    assert!(nested.join("inner").join("work.txt").exists(), "nested");
    assert_eq!(
        fs::read_to_string(nested.join("a.txt")).unwrap(),
        "edited\n",
        "nested: untouched"
    );
    assert_eq!(shelves(&rt, &key).len(), 2, "nested: no shelf");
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
