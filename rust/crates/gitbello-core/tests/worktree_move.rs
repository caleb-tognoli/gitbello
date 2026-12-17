//! Moving a worktree's folder (Move…), its undo, finding a folder moved by
//! hand (Locate…) and repairing worktrees after the repository moved.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::config::Config;
use gitbello_core::git::GitErrorKind;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::library::FILE_NAME;
use gitbello_core::ops::WorktreeOp;
use gitbello_core::runtime::{located_error, normalize, MovedWorktree, Runtime};
use support::rt::{finish, ok, open, outcome, poll_until, settle};
use support::{path_arg, TestRepo};

/// The worktrees git lists, normalized, with whether each folder is missing.
fn listed(rt: &mut Runtime, key: &Path) -> Vec<(PathBuf, bool)> {
    rt.refresh(key, RefreshSet::EMPTY.with(RefreshKind::Worktrees));
    settle(rt, key);
    rt.repo(key)
        .and_then(|s| s.worktrees())
        .map(|list| {
            list.iter()
                .map(|wt| (normalize(&wt.path), wt.prunable.is_some()))
                .collect()
        })
        .unwrap_or_default()
}

fn has(rt: &mut Runtime, key: &Path, path: &Path) -> bool {
    let wanted = normalize(path);
    listed(rt, key)
        .iter()
        .any(|(p, missing)| *p == wanted && !missing)
}

#[test]
fn moves_a_worktree_undoes_and_refuses() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "wörk old");
    let (mut rt, key) = open(&repo);

    // Move into a folder that does not exist yet, two levels down; undo.
    let wanted = repo.sibling("nëw").join("tasks").join("topic");
    let job = rt.move_worktree(&key, &old, &wanted);
    assert!(finish(&mut rt, &key, job).is_none(), "move");
    let moved = rt.moved_worktree(job.unwrap()).expect("result kept");
    assert_eq!(moved.to, wanted, "move");
    assert!(!old.exists() && wanted.join("a.txt").exists(), "move");
    assert!(has(&mut rt, &key, &wanted), "move");
    assert!(rt.worktree_move_live(job.unwrap()));
    assert_eq!(rt.newest_undo_id(&key), Some("worktree_move"));
    assert_eq!(
        rt.newest_worktree_move(&key),
        Some(MovedWorktree {
            from: old.clone(),
            to: wanted.clone()
        })
    );
    let undo = rt.undo_worktree_move(&key);
    assert!(finish(&mut rt, &key, undo).is_none(), "undo");
    assert!(old.join("a.txt").exists() && !wanted.exists(), "undo");
    assert!(has(&mut rt, &key, &old), "undo");
    assert!(!rt.worktree_move_live(job.unwrap()), "undo");
    assert_eq!(rt.newest_undo_id(&key), None, "undo");
    assert!(
        rt.undo_worktree_move(&key).is_none(),
        "nothing left to undo"
    );

    // A taken folder gets a number; the worktree stays there from here on.
    let taken = repo.sibling("taken");
    fs::create_dir_all(&taken).unwrap();
    fs::write(taken.join("keep.txt"), "mine").unwrap();
    let job = rt.move_worktree(&key, &old, &taken);
    assert!(finish(&mut rt, &key, job).is_none(), "taken folder");
    let cur = rt.moved_worktree(job.unwrap()).unwrap().to;
    assert_eq!(cur, repo.sibling("taken-2"), "taken folder");
    assert!(
        taken.join("keep.txt").exists() && cur.join("a.txt").exists(),
        "taken folder"
    );

    // Undo is refused while the old folder is taken, and stays undoable.
    let to = repo.sibling("new");
    ok(&mut rt, &key, |rt| rt.move_worktree(&key, &cur, &to));
    fs::create_dir_all(&cur).unwrap();
    let error = outcome(&mut rt, &key, |rt| rt.undo_worktree_move(&key)).expect("refused");
    assert_eq!(error.kind, GitErrorKind::AlreadyExists, "old folder taken");
    assert!(to.join("a.txt").exists(), "old folder taken");
    assert_eq!(
        rt.newest_undo_id(&key),
        Some("worktree_move"),
        "old folder taken: still undoable"
    );
    fs::remove_dir(&cur).unwrap();
    ok(&mut rt, &key, |rt| rt.undo_worktree_move(&key));
    assert!(cur.join("a.txt").exists(), "old folder freed");

    // The moved worktree, opened at its new folder, can take it back.
    let to = repo.sibling("new 2");
    ok(&mut rt, &key, |rt| rt.move_worktree(&key, &cur, &to));
    let moved_key = rt.open(&to);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&moved_key).is_some_and(|s| s.status().is_some())
    });
    assert_eq!(
        rt.newest_undo_id(&moved_key),
        Some("worktree_move"),
        "undo from the moved worktree"
    );
    rt.close(&moved_key);
    ok(&mut rt, &key, |rt| rt.undo_worktree_move(&key));
    assert!(cur.join("a.txt").exists(), "undo from the moved worktree");

    // The newer of a discard and a move is undone first.
    repo.write("a.txt", "changed\n");
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.discard_files(&key, vec![PathBuf::from("a.txt")])
    });
    assert_eq!(rt.newest_undo_id(&key), Some("discard"), "discard first");
    ok(&mut rt, &key, |rt| {
        rt.move_worktree(&key, &cur, &repo.sibling("new 3"))
    });
    assert_eq!(rt.newest_undo_id(&key), Some("worktree_move"), "then move");
    ok(&mut rt, &key, |rt| rt.undo_worktree_move(&key));
    assert_eq!(rt.newest_undo_id(&key), Some("discard"), "move undone");

    // A locked worktree is not moved, and the refusal leaves nothing to undo.
    let newest = rt.newest_undo_id(&key);
    let lock = WorktreeOp::Lock {
        path: cur.clone(),
        reason: String::new(),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, lock));
    let to = repo.sibling("locked");
    let error = outcome(&mut rt, &key, |rt| rt.move_worktree(&key, &cur, &to)).expect("refused");
    assert!(error.stderr.contains("locked"), "locked: {error}");
    assert!(cur.exists() && !to.exists(), "locked");
    assert_eq!(rt.newest_undo_id(&key), newest, "locked: nothing to undo");
    let unlock = WorktreeOp::Unlock { path: cur.clone() };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, unlock));

    #[cfg(windows)]
    {
        // In use: a program running from the worktree stops its move.
        let mut child = support::run_from(&cur);
        let to = repo.sibling("moved");
        let error = outcome(&mut rt, &key, |rt| rt.move_worktree(&key, &cur, &to)).expect("in use");
        assert_eq!(error.kind, GitErrorKind::InUse, "in use: {error}");
        assert!(
            error
                .stderr
                .starts_with(&format!("error: held.exe (PID {})", child.id())),
            "in use: {error}"
        );
        assert!(
            error.command.contains("worktree move"),
            "in use: {}",
            error.command
        );
        assert!(has(&mut rt, &key, &cur), "in use: still at its folder");
        assert!(
            cur.join("a.txt").is_file() && !to.exists(),
            "in use: nothing moved"
        );
        assert_eq!(rt.newest_undo_id(&key), newest, "in use: nothing to undo");
        child.kill().unwrap();
        child.wait().unwrap();
        let job = rt.move_worktree(&key, &cur, &to);
        assert!(finish(&mut rt, &key, job).is_none(), "in use: ended");
        assert!(!cur.exists() && to.join("a.txt").is_file(), "in use: ended");
        assert!(has(&mut rt, &key, &to), "in use: ended");
    }
}

#[test]
fn locates_a_worktree_moved_by_hand_and_refuses_other_folders() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "old");
    let other_wt = repo.add_worktree("other", "other");
    let other_repo = TestRepo::init();
    other_repo.commit("b.txt", "b\n", "first");
    let foreign_wt = other_repo.add_worktree("foreign", "foreign");
    let plain = repo.sibling("plain");
    fs::create_dir_all(&plain).unwrap();
    let (mut rt, key) = open(&repo);

    // Moved by hand: missing, then located at its new folder.
    let elsewhere = repo.sibling("moved by hand");
    fs::rename(&old, &elsewhere).unwrap();
    assert!(
        listed(&mut rt, &key).iter().any(|(_, missing)| *missing),
        "locate: missing"
    );
    let job = rt.locate_worktree(&key, &old, &elsewhere);
    assert!(finish(&mut rt, &key, job).is_none(), "locate");
    assert_eq!(
        rt.moved_worktree(job.unwrap()).map(|m| m.to),
        Some(normalize(&elsewhere)),
        "locate"
    );
    assert!(has(&mut rt, &key, &elsewhere), "locate");
    assert!(
        listed(&mut rt, &key).iter().all(|(_, missing)| !missing),
        "locate: none missing"
    );
    let status = repo
        .command_in(&elsewhere)
        .args(["status", "--short"])
        .run();
    assert!(status.is_ok(), "the worktree works again: {status:?}");
    assert_eq!(rt.newest_undo_id(&key), None, "a locate is not undone");

    // Missing again: folders that are not that worktree are refused.
    fs::remove_dir_all(&elsewhere).unwrap();
    let common = normalize(&repo.path().join(".git"));
    let cases = [
        (plain.as_path(), "This folder is not a worktree"),
        (repo.path(), "This folder is a repository, not a worktree"),
        (
            other_wt.as_path(),
            "This folder is another worktree of this repository",
        ),
        (
            foreign_wt.as_path(),
            "This folder is a worktree of another repository",
        ),
    ];
    for (picked, reason) in cases {
        assert_eq!(located_error(&elsewhere, picked, &common), Some(reason));
    }
    let error = outcome(&mut rt, &key, |rt| {
        rt.locate_worktree(&key, &elsewhere, &plain)
    })
    .expect("refused");
    assert_eq!(error.kind, GitErrorKind::WrongWorktree, "refused");
    assert!(error.stderr.contains("not a worktree"), "refused: {error}");
}

#[test]
fn relocating_a_repository_repairs_its_worktrees() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let linked = repo.add_worktree("topic", "linked");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    assert!(rt
        .load_library(Some(repo.sibling("data").join(FILE_NAME)))
        .is_none());
    assert!(rt.library_add(repo.path()));

    let moved = repo.sibling("moved repo");
    fs::rename(repo.path(), &moved).unwrap();
    assert!(rt.library_relocate(repo.path(), &moved));
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    let pointer = fs::read_to_string(linked.join(".git")).unwrap();
    assert!(
        pointer.contains(&path_arg(&normalize(&moved))) || pointer.contains(&path_arg(&moved)),
        "the linked worktree points at the moved repository: {pointer}"
    );
}
