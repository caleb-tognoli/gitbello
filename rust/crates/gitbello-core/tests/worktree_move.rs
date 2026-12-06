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
fn moves_a_worktree_and_undoes_the_move() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "wörk old");
    let (mut rt, key) = open(&repo);

    // Into a folder that does not exist yet, two levels down.
    let wanted = repo.sibling("nëw").join("tasks").join("topic");
    let job = rt.move_worktree(&key, &old, &wanted);
    assert!(finish(&mut rt, &key, job).is_none());
    let moved = rt.moved_worktree(job.unwrap()).expect("result kept");
    assert_eq!(moved.to, wanted);
    assert!(!old.exists() && wanted.join("a.txt").exists());
    assert!(has(&mut rt, &key, &wanted));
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
    assert!(finish(&mut rt, &key, undo).is_none());
    assert!(old.join("a.txt").exists() && !wanted.exists());
    assert!(has(&mut rt, &key, &old));
    assert!(!rt.worktree_move_live(job.unwrap()));
    assert_eq!(rt.newest_undo_id(&key), None);
    assert!(
        rt.undo_worktree_move(&key).is_none(),
        "nothing left to undo"
    );
}

#[test]
fn a_taken_folder_gets_a_number() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "old");
    let taken = repo.sibling("taken");
    fs::create_dir_all(&taken).unwrap();
    fs::write(taken.join("keep.txt"), "mine").unwrap();
    let (mut rt, key) = open(&repo);

    let job = rt.move_worktree(&key, &old, &taken);
    assert!(finish(&mut rt, &key, job).is_none());
    let to = rt.moved_worktree(job.unwrap()).unwrap().to;
    assert_eq!(to, repo.sibling("taken-2"));
    assert!(taken.join("keep.txt").exists() && to.join("a.txt").exists());
}

#[test]
fn a_locked_worktree_is_not_moved() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "old");
    let (mut rt, key) = open(&repo);
    let lock = WorktreeOp::Lock {
        path: old.clone(),
        reason: String::new(),
    };
    ok(&mut rt, &key, |rt| rt.worktree_op(&key, lock));

    let to = repo.sibling("new");
    let error = outcome(&mut rt, &key, |rt| rt.move_worktree(&key, &old, &to)).expect("refused");
    assert!(error.stderr.contains("locked"), "{error}");
    assert!(old.exists() && !to.exists());
    assert_eq!(rt.newest_undo_id(&key), None, "nothing to undo");
}

#[cfg(windows)]
#[test]
fn a_program_running_from_a_worktree_stops_its_move() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "in üse");
    let (mut rt, key) = open(&repo);
    let mut child = support::run_from(&old);
    let to = repo.sibling("moved");

    let error = outcome(&mut rt, &key, |rt| rt.move_worktree(&key, &old, &to)).expect("in use");
    assert_eq!(error.kind, GitErrorKind::InUse, "{error}");
    assert!(
        error
            .stderr
            .starts_with(&format!("error: held.exe (PID {})", child.id())),
        "{error}"
    );
    assert!(error.command.contains("worktree move"), "{}", error.command);
    assert!(has(&mut rt, &key, &old), "still a worktree at its folder");
    assert!(old.join("a.txt").is_file() && !to.exists(), "nothing moved");
    assert_eq!(rt.newest_undo_id(&key), None, "nothing to undo");

    child.kill().unwrap();
    child.wait().unwrap();
    let job = rt.move_worktree(&key, &old, &to);
    assert!(finish(&mut rt, &key, job).is_none());
    assert!(!old.exists() && to.join("a.txt").is_file());
    assert!(has(&mut rt, &key, &to));
}

#[test]
fn undo_is_refused_once_the_old_folder_is_taken_and_stays_undoable() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "old");
    let (mut rt, key) = open(&repo);
    let to = repo.sibling("new");
    ok(&mut rt, &key, |rt| rt.move_worktree(&key, &old, &to));
    fs::create_dir_all(&old).unwrap();

    let error = outcome(&mut rt, &key, |rt| rt.undo_worktree_move(&key)).expect("refused");
    assert_eq!(error.kind, GitErrorKind::AlreadyExists);
    assert!(to.join("a.txt").exists());
    assert_eq!(rt.newest_undo_id(&key), Some("worktree_move"));

    fs::remove_dir(&old).unwrap();
    ok(&mut rt, &key, |rt| rt.undo_worktree_move(&key));
    assert!(old.join("a.txt").exists());
}

#[test]
fn undo_follows_the_repository_into_the_moved_worktree() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "old");
    let (mut rt, key) = open(&repo);
    let to = repo.sibling("new");
    ok(&mut rt, &key, |rt| rt.move_worktree(&key, &old, &to));

    // The moved worktree, opened at its new folder, can take it back.
    let moved_key = rt.open(&to);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&moved_key).is_some_and(|s| s.status().is_some())
    });
    assert_eq!(rt.newest_undo_id(&moved_key), Some("worktree_move"));
    rt.close(&moved_key);
    ok(&mut rt, &key, |rt| rt.undo_worktree_move(&key));
    assert!(old.join("a.txt").exists());
}

#[test]
fn the_newer_of_a_discard_and_a_move_is_undone_first() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "old");
    let (mut rt, key) = open(&repo);
    repo.write("a.txt", "changed\n");
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.discard_files(&key, vec![PathBuf::from("a.txt")])
    });
    assert_eq!(rt.newest_undo_id(&key), Some("discard"));
    ok(&mut rt, &key, |rt| {
        rt.move_worktree(&key, &old, &repo.sibling("new"))
    });
    assert_eq!(rt.newest_undo_id(&key), Some("worktree_move"));
    ok(&mut rt, &key, |rt| rt.undo_worktree_move(&key));
    assert_eq!(rt.newest_undo_id(&key), Some("discard"));
}

#[test]
fn locates_a_worktree_moved_by_hand() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let old = repo.add_worktree("topic", "old");
    let (mut rt, key) = open(&repo);
    let elsewhere = repo.sibling("moved by hand");
    fs::rename(&old, &elsewhere).unwrap();
    assert!(listed(&mut rt, &key).iter().any(|(_, missing)| *missing));

    let job = rt.locate_worktree(&key, &old, &elsewhere);
    assert!(finish(&mut rt, &key, job).is_none());
    assert_eq!(
        rt.moved_worktree(job.unwrap()).map(|m| m.to),
        Some(normalize(&elsewhere))
    );
    assert!(has(&mut rt, &key, &elsewhere));
    assert!(listed(&mut rt, &key).iter().all(|(_, missing)| !missing));
    let status = repo
        .command_in(&elsewhere)
        .args(["status", "--short"])
        .run();
    assert!(status.is_ok(), "the worktree works again: {status:?}");
    assert_eq!(rt.newest_undo_id(&key), None, "a locate is not undone");
}

#[test]
fn locate_refuses_a_folder_that_is_not_that_worktree() {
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
    fs::remove_dir_all(&old).unwrap();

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
        assert_eq!(located_error(&old, picked, &common), Some(reason));
    }
    let error =
        outcome(&mut rt, &key, |rt| rt.locate_worktree(&key, &old, &plain)).expect("refused");
    assert_eq!(error.kind, GitErrorKind::WrongWorktree);
    assert!(error.stderr.contains("not a worktree"), "{error}");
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
