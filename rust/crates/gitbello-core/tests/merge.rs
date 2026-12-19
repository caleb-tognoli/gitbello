//! Merge workflows through the runtime, on temporary repositories:
//! previews, merges, the conflict resolver, finishing operations and the
//! undo strip.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::changes::PickState;
use gitbello_core::git::GitErrorKind;
use gitbello_core::merge::{BlockChoice, ConflictKind, FileChoice, MergeMode, UndoMode};
use gitbello_core::ops::RefOp;
use gitbello_core::repo::Operation;
use gitbello_core::runtime::{CommitMode, DiffSlot, Runtime, RuntimeEvent};
use support::rt::{finish, ok, open, outcome, poll_until, settle};
use support::TestRepo;

/// `main` and `feat` both change line 2 of `f.txt`; `feat` also adds
/// `new.txt`. Leaves `main` checked out.
fn diverged() -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("f.txt", "a\nb\nc\n", "base");
    b.branch("feat");
    b.commit("f.txt", "a\nB1\nc\n", "main change");
    b.switch("feat");
    b.commit("f.txt", "a\nB2\nc\n", "feat change");
    b.commit("new.txt", "new\n", "feat adds a file");
    b.switch("main");
    b.finish();
    repo
}

fn preview(rt: &mut Runtime, key: &Path, target: &str) -> gitbello_core::merge::MergePreview {
    rt.load_merge_preview(key, target).expect("preview starts");
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| s.merge_preview().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.merge_preview())
        .cloned()
        .expect("preview arrived")
}

fn read(repo: &TestRepo, file: &str) -> String {
    fs::read_to_string(repo.path().join(file))
        .expect("file exists")
        .replace("\r\n", "\n")
}

fn subject(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["log", "-1", "--format=%s", rev])
        .trim()
        .to_owned()
}

/// Selects conflicted `path` and waits for its conflicts to load.
fn show_conflict(rt: &mut Runtime, key: &Path, path: &str) {
    rt.select_change(key, Path::new(path), false);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.conflict())
            .is_some_and(|c| !c.is_loading() && c.file().is_some())
    });
}

fn conflicted(rt: &Runtime, key: &Path) -> usize {
    rt.repo(key).map_or(0, |s| s.conflict_counts().0)
}

/// Which commits HEAD lacks, then the merge previews: clean with a
/// conflict, already in HEAD, and a fast-forward over a local edit.
#[test]
fn previews_clean_conflicting_and_fast_forward_merges() {
    let repo = diverged();
    repo.branch("ahead");
    let (mut rt, key) = open(&repo);

    // Case: HEAD lacks feat's commits, not its own.
    let feat = repo.git(&["rev-parse", "feat"]);
    let main = repo.head();
    poll_until(&mut rt, |rt, _| !rt.repo(&key).unwrap().in_head(&feat));
    assert!(rt.repo(&key).unwrap().in_head(&main), "in HEAD: main");

    let p = preview(&mut rt, &key, "feat");
    assert!(!p.up_to_date && !p.can_ff);
    assert_eq!(p.commit_count, 2);
    assert_eq!(p.commits[0].subject, "feat adds a file");
    assert_eq!(p.conflicts.len(), 1);
    assert_eq!(p.conflicts[0].path, PathBuf::from("f.txt"));
    assert_eq!(p.conflicts[0].kind, "contents");
    assert!(p.files.contains(&PathBuf::from("new.txt")));
    assert_eq!(p.message, "Merge branch 'feat'");
    assert!(p.overlap.is_empty());

    // Already in HEAD.
    let p = preview(&mut rt, &key, "ahead");
    assert!(p.up_to_date);

    // Fast-forward: main is behind `feat2`, which only adds commits.
    repo.branch("feat2");
    repo.checkout("feat2");
    repo.commit("g.txt", "g\n", "g");
    repo.checkout("main");
    repo.write("g.txt", "local edit\n");
    settle(&mut rt, &key);
    let p = preview(&mut rt, &key, "feat2");
    assert!(p.can_ff && p.conflicts.is_empty());
    assert_eq!(p.files, [PathBuf::from("g.txt")]);
    assert_eq!(p.overlap, [PathBuf::from("g.txt")]);
}

#[test]
fn merges_in_each_mode() {
    let repo = diverged();
    repo.commit("f.txt", "a\nB2\nc\n", "main agrees with feat");
    let (mut rt, key) = open(&repo);

    // ff-only refuses diverged branches.
    let err = outcome(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::FastForwardOnly, None, false)
    })
    .expect("refused");
    assert_ne!(err.kind, GitErrorKind::Conflict, "{err}");

    // Squash stages the result and leaves no operation.
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Squash, None, false)
    });
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.operation(), None);
    assert!(state
        .status()
        .unwrap()
        .changes
        .iter()
        .any(|c| c.path == Path::new("new.txt") && c.is_staged()));
    repo.git(&["reset", "-q", "--hard"]);
    settle(&mut rt, &key);

    // A merge commit with our message.
    let message = Some("Bring in feat\n\nWith a body".to_owned());
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::NoFastForward, message, false)
    });
    assert_eq!(subject(&repo, "HEAD"), "Bring in feat");
    assert_eq!(
        repo.git(&["rev-list", "--parents", "-n1", "HEAD"])
            .split_whitespace()
            .count(),
        3
    );

    // Default fast-forwards when it can.
    repo.branch("later");
    repo.checkout("later");
    let tip = repo.commit("h.txt", "h\n", "later");
    repo.checkout("main");
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "later", MergeMode::Default, None, false)
    });
    assert_eq!(repo.head(), tip);
}

#[test]
fn shelves_local_changes_around_a_merge() {
    let repo = diverged();
    let agreed = repo.commit("f.txt", "a\nB2\nc\n", "main agrees with feat");
    repo.write("new.txt", "my own new.txt\n");
    let (mut rt, key) = open(&repo);
    let p = preview(&mut rt, &key, "feat");
    assert_eq!(p.overlap, [PathBuf::from("new.txt")], "overlap");

    // Case: without shelving, git refuses to overwrite the untracked file.
    let err = outcome(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Default, None, false)
    });
    assert!(err.is_some(), "unshelved: refused");
    assert_eq!(read(&repo, "new.txt"), "my own new.txt\n");

    // Case: shelved, the merge goes through and the change comes back (as a
    // conflicting restore, since new.txt now exists: the shelf stays).
    let job = rt.merge(&key, "feat", MergeMode::Default, None, true);
    let err = finish(&mut rt, &key, job);
    assert!(
        repo.git(&["log", "--format=%s"])
            .contains("feat adds a file"),
        "shelved: merged"
    );
    if err.is_some() {
        assert_eq!(rt.repo(&key).unwrap().shelves().len(), 1, "shelved");
    }

    // Case: a clean shelve-and-merge restores the changes and drops the
    // shelf (back before the merge, without the shelf left above).
    repo.git(&["reset", "--quiet", "--hard", &agreed]);
    repo.git(&["stash", "clear"]);
    repo.write("f.txt", "a\nB2\nc\nlocal\n");
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::NoFastForward, None, true)
    });
    assert_eq!(read(&repo, "f.txt"), "a\nB2\nc\nlocal\n", "clean: restored");
    assert!(
        rt.repo(&key).unwrap().shelves().is_empty(),
        "clean: dropped"
    );
}

/// A shelve-and-merge that conflicts keeps the shelf; so does a
/// shelve-and-rebase that conflicts, which offers no rebase undo.
#[test]
fn conflicting_shelve_and_merge_or_rebase_keeps_the_shelf() {
    let repo = diverged();
    repo.write("other.txt", "local\n");
    repo.git(&["add", "other.txt"]);
    let (mut rt, key) = open(&repo);

    // Case: merge.
    let err = outcome(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Default, None, true)
    })
    .expect("conflicts");
    assert_eq!(err.kind, GitErrorKind::Conflict, "merge");
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.operation(), Some(Operation::Merge), "merge");
    assert_eq!(state.shelves().len(), 1, "merge: the shelf stays");
    assert!(state.shelves()[0].auto, "merge: automatic shelf");
    assert!(!repo.path().join("other.txt").exists(), "merge: shelved");

    // Case: rebase, from feat (the merge aborted, its shelf dropped).
    repo.git(&["merge", "--abort"]);
    repo.git(&["stash", "clear"]);
    repo.checkout("feat");
    repo.write("other.txt", "local\n");
    settle(&mut rt, &key);
    let err = outcome(&mut rt, &key, |rt| rt.rebase(&key, "main", true)).expect("conflicts");
    assert_eq!(err.kind, GitErrorKind::Conflict, "rebase");
    settle(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert!(
        matches!(state.operation(), Some(Operation::Rebase { .. })),
        "rebase"
    );
    assert_eq!(state.shelves().len(), 1, "rebase: the shelf stays");
    assert!(state.shelves()[0].auto, "rebase: automatic shelf");
    assert!(state.rebase_undo().is_none(), "rebase: no undo");
}

#[test]
fn resolves_blocks_and_commits_the_merge_without_other_local_changes() {
    let repo = diverged();
    repo.commit("notes.txt", "notes\n", "notes");
    repo.write("notes.txt", "my local notes\n");
    let (mut rt, key) = open(&repo);
    let err = outcome(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Default, None, false)
    });
    assert_eq!(err.map(|e| e.kind), Some(GitErrorKind::Conflict));
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.commit_mode(), CommitMode::Merge);
    let details = state.operation_details().unwrap();
    assert_eq!(details.other_name.as_deref(), Some("feat"));
    assert!(details.message.starts_with("Merge branch 'feat'"));
    assert_eq!(
        state.commit_block_reason(false),
        Some("Resolve conflicts first")
    );
    // Locked checkboxes: the merged file is in, the local edit is out.
    assert_eq!(state.pick_state(Path::new("new.txt")), PickState::All);
    assert_eq!(state.pick_state(Path::new("notes.txt")), PickState::None);
    assert!(!rt.pick_files(&key, &[PathBuf::from("notes.txt")], true));

    show_conflict(&mut rt, &key, "f.txt");
    let conflict = rt.repo(&key).unwrap().conflict().unwrap();
    let file = conflict.file().unwrap();
    assert_eq!(conflict.kind(), ConflictKind::Content);
    assert_eq!(file.blocks.len(), 1);
    assert!(file.has_base(), "merges write zdiff3 markers");

    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("f.txt"), 0, BlockChoice::OursThenTheirs)
    });
    assert_eq!(read(&repo, "f.txt"), "a\nB1\nB2\nc\n");
    let state = rt.repo(&key).unwrap();
    assert_eq!(conflicted(&rt, &key), 0, "staged once no block is left");
    assert!(state.is_resolved(Path::new("f.txt")));
    assert_eq!(state.conflict_counts(), (0, 1));
    assert!(state.conflict().is_none(), "resolved files show as diffs");
    assert!(state.diff().is_some());

    // Undo brings the conflict back, then pick theirs instead.
    ok(&mut rt, &key, |rt| rt.undo_block_choice(&key));
    assert_eq!(conflicted(&rt, &key), 1);
    assert!(read(&repo, "f.txt").contains("<<<<<<<"));
    show_conflict(&mut rt, &key, "f.txt");
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("f.txt"), FileChoice::Theirs)
    });
    assert_eq!(read(&repo, "f.txt"), "a\nB2\nc\n");

    let state = rt.repo(&key).unwrap();
    assert_eq!(state.commit_block_reason(false), None);
    assert_eq!(
        state.commit_block_reason(true),
        Some("Commit the merge first")
    );
    ok(&mut rt, &key, |rt| {
        rt.commit(&key, "Merge feat by hand\n".into(), false)
    });
    assert_eq!(subject(&repo, "HEAD"), "Merge feat by hand");
    assert_eq!(rt.repo(&key).unwrap().operation(), None);
    let committed = repo.git(&["show", "--name-only", "--format=", "HEAD"]);
    assert!(!committed.contains("notes.txt"), "{committed}");
    assert_eq!(read(&repo, "notes.txt"), "my local notes\n");
}

#[test]
fn stages_files_edited_outside_and_reopens_conflicts() {
    let repo = TestRepo::init();
    repo.start_conflicting_merge("c.txt");
    let (mut rt, key) = open(&repo);
    show_conflict(&mut rt, &key, "c.txt");
    let file = rt
        .repo(&key)
        .unwrap()
        .conflict()
        .unwrap()
        .file()
        .unwrap()
        .clone();
    assert!(
        !file.has_base(),
        "a merge made outside has no base in its markers"
    );

    // Recreate with the base.
    ok(&mut rt, &key, |rt| {
        rt.reopen_conflicts(&key, Path::new("c.txt"), true)
    });
    show_conflict(&mut rt, &key, "c.txt");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.conflict())
            .and_then(|c| c.file())
            .is_some_and(|f| f.has_base())
    });
    assert!(rt.repo(&key).unwrap().conflict_shows_base());

    // An editor removes the markers: the file gets staged.
    repo.write("c.txt", "merged by hand\n");
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| conflicted(rt, &key) == 0);
    settle(&mut rt, &key);
    assert!(rt.repo(&key).unwrap().is_resolved(Path::new("c.txt")));

    // Reopen brings the conflict back.
    ok(&mut rt, &key, |rt| {
        rt.reopen_conflicts(&key, Path::new("c.txt"), false)
    });
    assert_eq!(conflicted(&rt, &key), 1);

    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, RefOp::Abort(Operation::Merge))
    });
    assert_eq!(rt.repo(&key).unwrap().operation(), None);
}

#[test]
fn resolves_modify_delete_and_binary_conflicts() {
    let repo = TestRepo::init();
    repo.commit("gone.txt", "base\n", "base");
    fs::write(repo.path().join("pic.bin"), b"\0\x01base").unwrap();
    repo.git(&["add", "pic.bin"]);
    repo.git(&["commit", "-q", "-m", "binary"]);
    repo.branch("feat");
    repo.git(&["rm", "-q", "gone.txt"]);
    fs::write(repo.path().join("pic.bin"), b"\0\x01ours").unwrap();
    repo.git(&["commit", "-q", "-am", "main deletes, edits binary"]);
    repo.checkout("feat");
    repo.commit("gone.txt", "changed\n", "feat edits");
    fs::write(repo.path().join("pic.bin"), b"\0\x01theirs!").unwrap();
    repo.git(&["commit", "-q", "-am", "feat edits binary"]);
    repo.checkout("main");
    let (mut rt, key) = open(&repo);
    let p = preview(&mut rt, &key, "feat");
    let kinds: Vec<&str> = p.conflicts.iter().map(|c| c.kind.as_str()).collect();
    assert!(kinds.contains(&"modify/delete"), "{kinds:?}");

    let err = outcome(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Default, None, false)
    });
    assert_eq!(err.map(|e| e.kind), Some(GitErrorKind::Conflict));
    assert_eq!(conflicted(&rt, &key), 2);

    show_conflict(&mut rt, &key, "gone.txt");
    assert_eq!(
        rt.repo(&key).unwrap().conflict().unwrap().kind(),
        ConflictKind::ModifyDelete {
            deleted_by_us: true
        }
    );
    show_conflict(&mut rt, &key, "pic.bin");
    let conflict = rt.repo(&key).unwrap().conflict().unwrap();
    assert_eq!(conflict.kind(), ConflictKind::Binary);
    assert_eq!(conflict.file().unwrap().theirs_size, Some(9));

    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("gone.txt"), FileChoice::Keep)
    });
    assert_eq!(read(&repo, "gone.txt"), "changed\n");
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("pic.bin"), FileChoice::Theirs)
    });
    assert_eq!(
        fs::read(repo.path().join("pic.bin")).unwrap(),
        b"\0\x01theirs!"
    );
    assert_eq!(conflicted(&rt, &key), 0);

    // Deleting works too: reopen gone.txt and delete it.
    ok(&mut rt, &key, |rt| {
        rt.reopen_conflicts(&key, Path::new("gone.txt"), false)
    });
    assert_eq!(conflicted(&rt, &key), 1);
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("gone.txt"), FileChoice::Delete)
    });
    assert!(!repo.path().join("gone.txt").exists());
    ok(&mut rt, &key, |rt| rt.continue_operation(&key, None));
    assert_eq!(subject(&repo, "HEAD"), "Merge branch 'feat'");
}

#[test]
fn commits_a_cherry_pick_with_its_author() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("f.txt", "base\n", "base");
    b.branch("other");
    b.commit("f.txt", "ours\n", "ours");
    b.switch("other");
    b.finish();
    fs::write(repo.path().join("f.txt"), "theirs\n").unwrap();
    repo.git(&[
        "commit",
        "-q",
        "--author=Zed <zed@example.com>",
        "-am",
        "zed's change",
    ]);
    let picked = repo.head();
    repo.checkout("main");
    let (mut rt, key) = open(&repo);
    let err = outcome(&mut rt, &key, |rt| {
        rt.ref_op(
            &key,
            RefOp::CherryPick {
                commits: vec![picked.clone()],
                no_commit: false,
                record_origin: false,
            },
        )
    });
    assert!(err.is_some());
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.commit_mode(), CommitMode::CherryPick);
    let details = state.operation_details().unwrap();
    assert_eq!(details.other_oid.as_deref(), Some(picked.as_str()));
    assert_eq!(details.other_name.as_deref(), Some("zed's change"));

    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("f.txt"), FileChoice::Theirs)
    });
    ok(&mut rt, &key, |rt| {
        rt.commit(&key, "Pick zed's change\n".into(), false)
    });
    assert_eq!(
        repo.git(&["log", "-1", "--format=%an|%s"]).trim(),
        "Zed|Pick zed's change"
    );
    assert_eq!(rt.repo(&key).unwrap().operation(), None);
}

#[test]
fn continues_and_skips_a_rebase() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("f.txt", "base\n", "base");
    b.branch("topic");
    b.commit("f.txt", "main\n", "main");
    b.switch("topic");
    b.commit("f.txt", "topic 1\n", "topic 1");
    b.commit("f.txt", "topic 2\n", "topic 2");
    b.finish();
    let (mut rt, key) = open(&repo);
    let error = repo
        .try_git(&["rebase", "main"])
        .expect_err("rebase stops on the conflicting first commit");
    assert_eq!(error.kind, GitErrorKind::Conflict);
    settle(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.commit_mode(), CommitMode::Rebase);
    assert_eq!(
        state.commit_block_reason(false),
        Some("Use Continue in the banner")
    );
    let details = state.operation_details().unwrap();
    assert_eq!(details.head_name.as_deref(), Some("topic"));
    assert_eq!(details.step, Some((1, 2)));
    assert!(
        rt.continue_operation(&key, None).is_none(),
        "conflicts left"
    );

    // Skip the first commit; the second conflicts too: resolve and continue.
    let _ = outcome(&mut rt, &key, |rt| rt.skip_operation(&key));
    settle(&mut rt, &key);
    assert_eq!(
        rt.repo(&key).unwrap().operation_details().unwrap().step,
        Some((2, 2))
    );
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("f.txt"), FileChoice::Theirs)
    });
    ok(&mut rt, &key, |rt| rt.continue_operation(&key, None));
    assert_eq!(rt.repo(&key).unwrap().operation(), None);
    assert_eq!(subject(&repo, "HEAD"), "topic 2");
    assert_eq!(subject(&repo, "HEAD~1"), "main");
}

fn wait_undoable(rt: &mut Runtime, key: &Path, oid: &str) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.undoable_commit())
            .is_some_and(|c| c.oid == oid)
    });
}

#[test]
fn undoes_commits_into_local_changes() {
    let repo = TestRepo::init();
    let first = repo.commit("a.txt", "one\n", "first");
    let remote = repo.add_remote();
    let _ = remote;
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    repo.commit("a.txt", "two\n", "second\n\nbody text");
    let third = repo.commit("b.txt", "b\n", "third");
    let (mut rt, key) = open(&repo);
    wait_undoable(&mut rt, &key, &third);

    let job = rt.undo_commit(&key, &third, UndoMode::KeepChanges).unwrap();
    let events = poll_until(&mut rt, |_, ev| support::rt::result(ev, job).is_some());
    assert_eq!(support::rt::result(&events, job), Some(None));
    settle(&mut rt, &key);
    let message = events.iter().find_map(|e| match e {
        RuntimeEvent::CommitUndone { message, .. } => Some(message.clone()),
        _ => None,
    });
    assert_eq!(message.as_deref().map(str::trim), Some("third"));
    let second = repo.head();
    wait_undoable(&mut rt, &key, &second);
    assert_eq!(
        rt.repo(&key).unwrap().undoable_commit().unwrap().body,
        "body text"
    );

    // A second undo in a row: both commits' changes are local now.
    ok(&mut rt, &key, |rt| {
        rt.undo_commit(&key, &second, UndoMode::KeepChanges)
    });
    assert_eq!(repo.head(), first);
    assert_eq!(read(&repo, "a.txt"), "two\n");
    assert_eq!(read(&repo, "b.txt"), "b\n");
    // The pushed commit is not offered.
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    assert!(rt.repo(&key).unwrap().undoable_commit().is_none());
    assert!(rt
        .undo_commit(&key, &first, UndoMode::KeepChanges)
        .is_none());
}

#[test]
fn undoes_the_first_commit() {
    let repo = TestRepo::init();
    let only = repo.commit("a.txt", "a\n", "only");
    let (mut rt, key) = open(&repo);
    wait_undoable(&mut rt, &key, &only);
    ok(&mut rt, &key, |rt| {
        rt.undo_commit(&key, &only, UndoMode::KeepChanges)
    });
    assert!(repo
        .try_git(&["rev-parse", "-q", "--verify", "HEAD"])
        .is_err());
    assert_eq!(read(&repo, "a.txt"), "a\n");
    assert_eq!(rt.repo(&key).unwrap().status().unwrap().oid, None);
}

#[test]
fn undoes_a_merge_commit_either_way() {
    let repo = diverged();
    let before = repo.commit("f.txt", "a\nB2\nc\n", "main agrees with feat");
    repo.write("local.txt", "local\n");
    let (mut rt, key) = open(&repo);
    for mode in [UndoMode::KeepChanges, UndoMode::RemoveMerge] {
        // Each mode starts before the merge, with local.txt untracked (the
        // first undo may leave feat's new.txt behind).
        if mode == UndoMode::RemoveMerge {
            repo.git(&["reset", "--quiet", "--hard", &before]);
            let _ = fs::remove_file(repo.path().join("new.txt"));
            settle(&mut rt, &key);
        }
        ok(&mut rt, &key, |rt| {
            rt.merge(&key, "feat", MergeMode::NoFastForward, None, false)
        });
        let merge = repo.head();
        wait_undoable(&mut rt, &key, &merge);
        assert!(rt.repo(&key).unwrap().undoable_commit().unwrap().is_merge());
        if mode == UndoMode::RemoveMerge {
            // Staged before Remove merge: it stays staged.
            repo.git(&["add", "local.txt"]);
        }
        ok(&mut rt, &key, |rt| rt.undo_commit(&key, &merge, mode));
        assert_eq!(repo.head(), before);
        assert_eq!(read(&repo, "local.txt"), "local\n");
        let merged_file = repo.path().join("new.txt").exists();
        assert_eq!(merged_file, mode == UndoMode::KeepChanges, "{mode:?}");
        if mode == UndoMode::RemoveMerge {
            assert_eq!(
                repo.git(&["status", "--porcelain", "--", "local.txt"]),
                "A  local.txt",
                "remove merge keeps what is staged"
            );
        }
    }
}

fn rebase_check(rt: &mut Runtime, key: &Path, target: &str) -> gitbello_core::merge::RebaseCheck {
    rt.load_rebase_check(key, target).expect("check starts");
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| s.rebase_check().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.rebase_check())
        .cloned()
        .expect("check arrived")
}

#[test]
fn previews_what_a_rebase_replays() {
    let repo = diverged();
    repo.add_remote();
    repo.checkout("feat");
    repo.git(&["push", "--quiet", "origin", "feat~1:refs/heads/feat"]);
    repo.git(&["branch", "--quiet", "--set-upstream-to=origin/feat"]);
    let (mut rt, key) = open(&repo);

    // feat's two commits, the first already on its upstream.
    let p = preview(&mut rt, &key, "main");
    assert!(p.can_rebase());
    assert_eq!(p.own_count, 2);
    assert_eq!(p.own_commits[0].subject, "feat adds a file");
    assert_eq!(p.own_merges, 0);
    assert_eq!(p.own_pushed, 1);

    // A merge on feat is counted apart and left out of the replayed list.
    repo.branch("part");
    repo.checkout("part");
    repo.commit("part.txt", "part\n", "part of feat");
    repo.checkout("feat");
    repo.commit("feat2.txt", "feat2\n", "feat moves on");
    repo.merge("part", "Merge part into feat");
    settle(&mut rt, &key);
    let p = preview(&mut rt, &key, "main");
    assert!(p.can_rebase());
    assert_eq!((p.own_count, p.own_merges), (4, 1));
    assert!(p
        .own_commits
        .iter()
        .all(|c| !c.subject.starts_with("Merge")));
    assert_eq!(p.own_commits.len(), 4);

    // A fast-forward is no rebase.
    repo.checkout("main");
    repo.branch("behind");
    repo.git(&["branch", "-f", "behind", "main~1"]);
    repo.checkout("behind");
    settle(&mut rt, &key);
    let p = preview(&mut rt, &key, "main");
    assert!(p.can_ff && !p.can_rebase());
    assert_eq!(p.own_count, 0);
}

#[test]
fn checks_a_rebase_commit_by_commit() {
    let repo = diverged();
    repo.checkout("feat");
    let (mut rt, key) = open(&repo);

    // The first commit stops on f.txt; nothing after it is checked.
    let check = rebase_check(&mut rt, &key, "main");
    assert_eq!(check.total, 2);
    assert_eq!(check.checked, 0);
    assert!(!check.is_partial());
    let stop = check.stop.expect("stops");
    assert_eq!(stop.subject, "feat change");
    assert_eq!(stop.conflicts.len(), 1);
    assert_eq!(stop.conflicts[0].path, PathBuf::from("f.txt"));

    // Main agrees with feat's change and picked its new file: git leaves
    // that commit out, and the other replays cleanly (as nothing).
    repo.checkout("main");
    repo.commit("f.txt", "a\nB2\nc\n", "main agrees with feat");
    repo.git(&["cherry-pick", "feat"]);
    repo.checkout("feat");
    settle(&mut rt, &key);
    let check = rebase_check(&mut rt, &key, "main");
    assert_eq!(check.stop, None);
    assert_eq!((check.checked, check.total), (1, 1));
    assert_eq!(read(&repo, "f.txt"), "a\nB2\nc\n", "nothing was touched");
}

#[test]
fn rebases_and_undoes_the_rebase() {
    let repo = diverged();
    repo.checkout("main");
    repo.commit("f.txt", "a\nB2\nc\n", "main agrees with feat");
    repo.checkout("feat");
    let before = repo.head();
    repo.write("new.txt", "new\nlocal\n");
    let (mut rt, key) = open(&repo);

    // Local changes are shelved around it and come back.
    ok(&mut rt, &key, |rt| rt.rebase(&key, "main", true));
    assert_eq!(subject(&repo, "HEAD"), "feat adds a file");
    assert_eq!(subject(&repo, "HEAD~1"), "main agrees with feat");
    assert_eq!(read(&repo, "new.txt"), "new\nlocal\n");
    assert!(rt.repo(&key).unwrap().shelves().is_empty());
    let after = repo.head();
    wait_undoable(&mut rt, &key, &after);
    let undo = rt
        .repo(&key)
        .unwrap()
        .rebase_undo()
        .cloned()
        .expect("undo offered");
    assert_eq!((undo.branch.as_str(), undo.onto.as_str()), ("feat", "main"));
    assert_eq!(
        (undo.before.as_str(), undo.after.as_str()),
        (before.as_str(), after.as_str())
    );

    // The local edit, staged before the undo, stays staged.
    repo.git(&["add", "new.txt"]);
    ok(&mut rt, &key, |rt| rt.undo_rebase(&key));
    assert_eq!(repo.head(), before);
    assert_eq!(read(&repo, "new.txt"), "new\nlocal\n");
    assert_eq!(
        repo.git(&["status", "--porcelain", "--", "new.txt"]),
        "M  new.txt",
        "undo rebase keeps what is staged"
    );
    settle(&mut rt, &key);
    assert!(rt.repo(&key).unwrap().rebase_undo().is_none());
}

/// The diff state of the Changes view once it has loaded.
fn loaded_diff(rt: &mut Runtime, key: &Path) -> gitbello_core::diff::FileDiff {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.diff())
        .and_then(|d| d.diff())
        .cloned()
        .expect("diff")
}

#[test]
fn a_conflict_without_blocks_shows_the_changed_side_on_request() {
    let repo = TestRepo::init();
    repo.commit("gone.txt", "one\ntwo\nthree\n", "base");
    repo.commit("moved.txt", "a\nb\n", "base 2");
    repo.branch("feat");
    repo.git(&["rm", "-q", "gone.txt"]);
    repo.git(&["mv", "moved.txt", "ours.txt"]);
    repo.git(&["commit", "-q", "-m", "main deletes and renames"]);
    repo.checkout("feat");
    repo.commit("gone.txt", "one\nTWO\nthree\n", "feat edits");
    repo.git(&["mv", "moved.txt", "theirs.txt"]);
    repo.git(&["commit", "-q", "-m", "feat renames"]);
    repo.checkout("main");
    let (mut rt, key) = open(&repo);
    let err = outcome(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Default, None, false)
    });
    assert_eq!(err.map(|e| e.kind), Some(GitErrorKind::Conflict));

    // We deleted it, they changed it: their side against the base.
    show_conflict(&mut rt, &key, "gone.txt");
    rt.show_conflict_changes(&key, DiffSlot::Changes, true);
    let diff = loaded_diff(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert!(
        state.conflict().is_none(),
        "the diff shows instead of the card"
    );
    assert_eq!(
        state.conflict_bar().map(|c| c.path().to_path_buf()),
        Some(PathBuf::from("gone.txt"))
    );
    assert!(!state.can_pick_lines(), "read-only");
    assert_eq!((diff.additions, diff.deletions), (1, 1));
    assert!(!diff.header.new_file && !diff.header.deleted_file);

    // Back to the card.
    rt.show_conflict_changes(&key, DiffSlot::Changes, false);
    let state = rt.repo(&key).unwrap();
    assert!(state.conflict().is_some() && state.conflict_bar().is_none());
    assert!(state.diff().is_none());

    // Only we have it: the whole file, added.
    show_conflict(&mut rt, &key, "ours.txt");
    assert_eq!(
        rt.repo(&key).unwrap().conflict().unwrap().kind(),
        ConflictKind::AddedByOne { by_us: true }
    );
    rt.show_conflict_changes(&key, DiffSlot::Changes, true);
    let diff = loaded_diff(&mut rt, &key);
    assert!(diff.header.new_file);
    assert_eq!(diff.additions, 2);

    // Keeping it from the bar resolves it; the file then shows as a diff.
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("ours.txt"), FileChoice::Keep)
    });
    let state = rt.repo(&key).unwrap();
    assert!(state.conflict_bar().is_none());
    assert_eq!(read(&repo, "ours.txt"), "a\nb\n");
}

fn pick_check(rt: &mut Runtime, key: &Path, commits: &[&str]) -> gitbello_core::merge::PickCheck {
    let commits = commits.iter().map(|c| (*c).to_owned()).collect();
    rt.load_pick_check(key, commits).expect("check starts");
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| s.pick_check().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.pick_check())
        .cloned()
        .expect("check arrived")
}

#[test]
fn checks_a_cherry_pick_commit_by_commit() {
    let repo = diverged();
    let change = repo.git(&["rev-parse", "feat~1"]);
    let adds = repo.git(&["rev-parse", "feat"]);
    let (mut rt, key) = open(&repo);

    // A clean pick: its file and author, nothing in the way.
    let check = pick_check(&mut rt, &key, &[&adds]);
    assert_eq!(check.stop, None);
    assert_eq!(check.checked, 1);
    assert_eq!(check.rows.len(), 1);
    assert_eq!(check.rows[0].commit.subject, "feat adds a file");
    assert!(!check.rows[0].applied);
    assert_eq!(check.files, [PathBuf::from("new.txt")]);
    assert!(!check.merge);
    assert_eq!(check.to_pick(), std::slice::from_ref(&adds));

    // Oldest first: feat's change to line 2 stops the pick on f.txt.
    let check = pick_check(&mut rt, &key, &[&change, &adds]);
    assert_eq!(check.checked, 0);
    let subjects: Vec<&str> = check
        .rows
        .iter()
        .map(|r| r.commit.subject.as_str())
        .collect();
    assert_eq!(subjects, ["feat change", "feat adds a file"]);
    assert_eq!(check.rows[1].commit.oid, adds);
    let stop = check.stop.clone().expect("stops");
    assert_eq!(stop.oid, change);
    assert_eq!(stop.subject, "feat change");
    assert_eq!(stop.conflicts[0].path, PathBuf::from("f.txt"));
    assert_eq!(
        check.files,
        [PathBuf::from("f.txt"), PathBuf::from("new.txt")]
    );

    // A commit whose change main has (picked before) is left out.
    repo.git(&["cherry-pick", &adds]);
    settle(&mut rt, &key);
    let check = pick_check(&mut rt, &key, &[&adds]);
    assert_eq!(check.stop, None);
    assert!(check.rows[0].applied);
    assert!(check.to_pick().is_empty());

    // A commit HEAD has is there already, even though a later commit
    // changed its file (replaying it would conflict).
    let base = repo.git(&["rev-parse", "main~2"]);
    let check = pick_check(&mut rt, &key, &[&base, &adds]);
    assert!(check.rows[0].applied && check.rows[1].applied);
    assert_eq!(check.stop, None);
    assert!(check.to_pick().is_empty());

    // Local edits to a picked file overlap; the check touches nothing.
    repo.write("f.txt", "local\n");
    settle(&mut rt, &key);
    let check = pick_check(&mut rt, &key, &[&change]);
    assert_eq!(check.overlap, [PathBuf::from("f.txt")]);
    assert_eq!(read(&repo, "f.txt"), "local\n");

    // A merge commit alone, against its first parent, with its body.
    repo.git(&["checkout", "--quiet", "--", "f.txt"]);
    repo.checkout("feat");
    repo.branch("part");
    repo.checkout("part");
    repo.commit("part.txt", "part\n", "part of feat");
    repo.checkout("feat");
    let merge = repo.merge("part", "Merge part into feat\n\nWhy it was merged.");
    repo.checkout("main");
    settle(&mut rt, &key);
    let check = pick_check(&mut rt, &key, &[&merge]);
    assert!(check.merge);
    assert_eq!(check.stop, None);
    assert_eq!(check.files, [PathBuf::from("part.txt")]);
    assert_eq!(check.body, "Why it was merged.");

    // Case: picking feat's conflicting change into Changes leaves the
    // conflict in the files but no operation.
    let err = outcome(&mut rt, &key, |rt| {
        rt.cherry_pick(&key, vec![change.clone()], true, false)
    })
    .expect("conflict");
    assert_eq!(err.kind, GitErrorKind::Conflict, "into changes: {err}");
    settle(&mut rt, &key);
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.operation(), None, "into changes: no operation");
    assert!(
        state.status().is_some_and(|s| s.has_conflicts()),
        "into changes: conflicts"
    );
}

/// `main` with `f.txt` and a `tweak` branch whose commit adds a line at its
/// end; leaves `main` checked out with line 1 edited locally.
fn tweaked() -> (TestRepo, String) {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("f.txt", "a\nb\nc\n", "base");
    b.branch("tweak");
    b.switch("tweak");
    let tweak = b.commit("f.txt", "a\nb\nc\nd\n", "tweak adds d");
    b.switch("main");
    let built = b.finish();
    let tweak = built.oid(tweak);
    repo.write("f.txt", "A\nb\nc\n");
    (repo, tweak)
}

#[test]
fn cherry_picks_as_commits_or_into_changes() {
    // Case: as a commit, with the origin noted: the local edit is shelved
    // and put back after the clean pick.
    let (repo, tweak) = tweaked();
    let head = repo.head();
    let (mut rt, key) = open(&repo);
    rt.config_mut().cherry_pick_record_origin = true;
    ok(&mut rt, &key, |rt| {
        rt.cherry_pick(&key, vec![tweak.clone()], false, true)
    });
    assert_eq!(subject(&repo, "HEAD"), "tweak adds d", "as a commit");
    let message = repo.git(&["log", "-1", "--format=%B"]);
    assert!(
        message.contains(&format!("(cherry picked from commit {tweak})")),
        "as a commit: {message}"
    );
    assert_eq!(read(&repo, "f.txt"), "A\nb\nc\nd\n", "as a commit");
    assert_eq!(repo.git(&["stash", "list"]), "", "as a commit: no shelf");

    // Case: Leave in Changes (from the same start): HEAD stays, the change
    // is staged, and the shelf with the local edit waits.
    rt.config_mut().cherry_pick_record_origin = false;
    repo.git(&["reset", "--quiet", "--hard", &head]);
    repo.write("f.txt", "A\nb\nc\n");
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.cherry_pick(&key, vec![tweak.clone()], true, true)
    });
    assert_eq!(repo.head(), head, "into changes: HEAD stays");
    assert_eq!(read(&repo, "f.txt"), "a\nb\nc\nd\n", "into changes");
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  f.txt");
    assert!(
        repo.git(&["stash", "list"])
            .contains("Left when cherry-picking"),
        "into changes: the shelf waits"
    );
    assert_eq!(rt.repo(&key).unwrap().operation(), None, "into changes");

    // Case: several commits as commits undo as one run.
    repo.git(&["reset", "--quiet", "--hard", &head]);
    repo.git(&["stash", "clear"]);
    repo.checkout("tweak");
    let one = repo.commit("one.txt", "1\n", "topic one");
    let two = repo.commit("two.txt", "2\n", "topic two");
    repo.checkout("main");
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.cherry_pick(&key, vec![one.clone(), two.clone()], false, false)
    });
    assert_eq!(subject(&repo, "HEAD"), "topic two", "a run");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    let run = rt
        .repo(&key)
        .and_then(|s| s.rebase_undo())
        .and_then(|u| u.run);
    assert_eq!(
        run.map(|r| (r.operation, r.count)),
        Some((Operation::CherryPick, 2))
    );
}
