//! Apply patch on real repositories: plain diffs into the working copy
//! (cleanly, or 3-way with conflicts), mailboxes as commits (one undo for
//! the run, the banner's step and subject when `git am` stops), Undo of a
//! working-copy apply (files and index), and the checks that refuse.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::apply_patch::{ApplyHow, CommitsBlock, PatchFailure, PatchFormat};
use gitbello_core::merge::RebaseUndo;
use gitbello_core::repo::Operation;
use gitbello_core::runtime::{is_patch_file, Runtime};
use support::rt::{ok, open, poll_until, settle};
use support::{path_arg, TestRepo};

/// A repository with `f.txt` on main and branch `topic` two commits ahead
/// (one changing `f.txt`, one adding `g.txt`), checked out on main.
fn repo_with_topic() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("f.txt", "a\nb\nc\n", "Base");
    repo.branch("topic");
    repo.checkout("topic");
    repo.commit("f.txt", "a\nB\nc\n", "Change b");
    repo.commit("g.txt", "new\n", "Add g");
    repo.checkout("main");
    repo
}

/// `git format-patch` of main..topic into one mailbox file.
fn mailbox(repo: &TestRepo, name: &str) -> PathBuf {
    let text = repo.git(&["format-patch", "--stdout", "main..topic"]);
    let out = repo.sibling(name);
    fs::write(&out, format!("{text}\n")).expect("write the mailbox");
    out
}

/// `git diff main topic` into a file.
fn plain_diff(repo: &TestRepo, name: &str) -> PathBuf {
    let text = repo.git(&["diff", "main", "topic"]);
    let out = repo.sibling(name);
    fs::write(&out, format!("{text}\n")).expect("write the diff");
    out
}

/// Starts the check of `files` and waits for it.
fn check(rt: &mut Runtime, key: &Path, files: &[PathBuf]) {
    rt.load_patch_check(key, files.to_vec())
        .expect("the check starts");
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .is_some_and(|s| s.patch_check().is_some() || s.patch_check_error().is_some())
    });
}

/// The undo strip's run, once HEAD's info caught up with the commits.
fn wait_run_undo(rt: &mut Runtime, key: &Path) -> RebaseUndo {
    poll_until(rt, |rt, _| {
        rt.repo(key).and_then(|s| s.rebase_undo()).is_some()
    });
    rt.repo(key)
        .and_then(|s| s.rebase_undo())
        .cloned()
        .expect("the run's undo")
}

fn read(repo: &TestRepo, file: &str) -> String {
    fs::read_to_string(repo.path().join(file)).unwrap_or_default()
}

/// A plain diff applies to the working copy and undoes; a file that is not
/// a patch and a patch that does not fit are refused.
#[test]
fn a_plain_diff_applies_and_undoes_and_misfits_are_refused() {
    let repo = repo_with_topic();
    let patch = plain_diff(&repo, "topic.diff");
    let (mut rt, key) = open(&repo);
    check(&mut rt, &key, &[patch]);
    let state = rt.repo(&key).expect("the repository");
    let checked = state.patch_check().expect("the check");
    assert_eq!(checked.patch.format, PatchFormat::Diff);
    assert!(checked.check.is_clean(), "{:?}", checked.check);
    let paths: Vec<&Path> = checked
        .patch
        .files
        .iter()
        .map(|f| f.path.as_path())
        .collect();
    assert_eq!(paths, [Path::new("f.txt"), Path::new("g.txt")]);
    assert_eq!(state.patch_commits_block(), None);

    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Changes)
    });
    assert_eq!(read(&repo, "f.txt"), "a\nB\nc\n");
    assert_eq!(read(&repo, "g.txt"), "new\n");
    assert_eq!(
        repo.git(&["status", "--porcelain=v1", "-uall"]),
        "M f.txt\n?? g.txt",
        "unstaged, nothing committed"
    );
    let state = rt.repo(&key).expect("the repository");
    assert!(state.can_undo_discard());
    assert!(state.newest_discard_is_patch());
    assert!(state.patch_check().is_none(), "the check is spent");

    ok(&mut rt, &key, |rt| rt.undo_discard(&key));
    assert_eq!(read(&repo, "f.txt"), "a\nb\nc\n");
    assert!(
        !repo.path().join("g.txt").exists(),
        "the added file is gone"
    );
    assert_eq!(repo.git(&["status", "--porcelain=v1", "-uall"]), "");

    // Case: not a patch.
    let notes = repo.sibling("notes.txt");
    fs::write(&notes, "just text\n").expect("write");
    assert!(!is_patch_file(&notes), "not a patch");
    assert!(!is_patch_file(&repo.sibling("missing.patch")), "missing");
    check(&mut rt, &key, &[notes]);
    let state = rt.repo(&key).expect("the repository");
    assert_eq!(
        state.patch_check_error(),
        Some("Not a patch"),
        "not a patch"
    );
    assert!(state.patch_check().is_none(), "not a patch");

    // Case: a patch from elsewhere that does not fit.
    let other = repo.sibling("other.diff");
    fs::write(
        &other,
        "diff --git a/f.txt b/f.txt\nindex 1234567..89abcde 100644\n--- a/f.txt\n+++ b/f.txt\n\
@@ -1,2 +1,2 @@\n-uno\n+UNO\n dos\n",
    )
    .expect("write");
    check(&mut rt, &key, &[other]);
    let checked = rt
        .repo(&key)
        .and_then(|s| s.patch_check())
        .expect("the check");
    assert!(!checked.check.applies(), "elsewhere: {:?}", checked.check);
    assert_eq!(
        rt.apply_patch_file(&key, ApplyHow::Changes),
        None,
        "elsewhere"
    );
}

/// A mailbox: blocked by uncommitted changes, applied as changes only,
/// as commits undone as one run, and as a folder of files in name order.
#[test]
fn a_mailbox_applies_as_changes_or_as_commits_in_name_order() {
    let repo = repo_with_topic();
    let patch = mailbox(&repo, "series.mbox");
    let before = repo.head();
    let (mut rt, key) = open(&repo);

    // Case: uncommitted changes block commits.
    repo.write("f.txt", "a\nb\nc\nlocal\n");
    settle(&mut rt, &key);
    check(&mut rt, &key, std::slice::from_ref(&patch));
    let state = rt.repo(&key).expect("the repository");
    assert_eq!(
        state.patch_commits_block(),
        Some(CommitsBlock::EditedFiles(vec![PathBuf::from("f.txt")])),
        "edited"
    );
    assert_eq!(rt.apply_patch_file(&key, ApplyHow::Commits), None, "edited");
    repo.git(&["checkout", "--", "f.txt"]);
    repo.write("other.txt", "staged\n");
    repo.git(&["add", "other.txt"]);
    settle(&mut rt, &key);
    assert_eq!(
        rt.repo(&key).and_then(|s| s.patch_commits_block()),
        Some(CommitsBlock::StagedChanges),
        "staged"
    );
    repo.git(&["reset", "--hard", "--quiet"]);
    settle(&mut rt, &key);

    // Case: changes only.
    check(&mut rt, &key, std::slice::from_ref(&patch));
    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Changes)
    });
    assert_eq!(repo.head(), before, "changes: no commit");
    assert_eq!(read(&repo, "f.txt"), "a\nB\nc\n", "changes");
    assert_eq!(read(&repo, "g.txt"), "new\n", "changes");
    repo.git(&["reset", "--hard", "--quiet"]);
    repo.git(&["clean", "-fdq"]);
    settle(&mut rt, &key);

    // Case: commits, undone as one run.
    check(&mut rt, &key, &[patch]);
    let checked = rt
        .repo(&key)
        .and_then(|s| s.patch_check())
        .expect("the check");
    assert_eq!(checked.patch.format, PatchFormat::Mailbox, "commits");
    let subjects: Vec<&str> = checked
        .patch
        .commits
        .iter()
        .map(|c| c.subject.as_str())
        .collect();
    assert_eq!(subjects, ["Change b", "Add g"], "commits");
    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Commits)
    });
    assert_eq!(
        repo.git(&["log", "--format=%s", "-2"]),
        "Add g\nChange b",
        "commits: both, in order"
    );
    assert_eq!(repo.git(&["status", "--porcelain=v1"]), "", "commits");
    let undo = wait_run_undo(&mut rt, &key);
    let run = undo.run.expect("a run");
    assert_eq!(
        (run.operation, run.count),
        (Operation::ApplyMailbox, 2),
        "commits"
    );
    assert_eq!(undo.before, before, "commits");
    ok(&mut rt, &key, |rt| rt.undo_rebase(&key));
    assert_eq!(repo.head(), before, "commits: undone");

    // Case: several files apply in name order.
    let dir = repo.sibling("series");
    fs::create_dir_all(&dir).expect("create the folder");
    repo.git(&[
        "format-patch",
        "--quiet",
        "-o",
        &path_arg(&dir),
        "main..topic",
    ]);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("list")
        .map(|e| e.expect("entry").path())
        .collect();
    files.reverse();
    assert_eq!(files.len(), 2, "series");
    assert!(files.iter().all(|f| is_patch_file(f)), "series");
    check(&mut rt, &key, &files);
    let checked = rt
        .repo(&key)
        .and_then(|s| s.patch_check())
        .expect("the check");
    assert_eq!(checked.patch.commits.len(), 2, "series");
    assert_eq!(checked.patch.commits[0].subject, "Change b", "series");
    assert!(
        checked.sources[0].ends_with("0001-Change-b.patch"),
        "series"
    );
    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Commits)
    });
    assert_eq!(
        repo.git(&["log", "--format=%s", "-2"]),
        "Add g\nChange b",
        "series"
    );
}

#[test]
fn a_mismatch_applies_three_way_with_conflicts_and_undoes() {
    let repo = repo_with_topic();
    let patch = plain_diff(&repo, "topic.diff");
    repo.commit("f.txt", "a\nX\nc\n", "Change b differently");
    repo.write("staged.txt", "kept\n");
    repo.git(&["add", "staged.txt"]);
    let index_before = repo.git(&["ls-files", "-s"]);
    let (mut rt, key) = open(&repo);
    check(&mut rt, &key, &[patch]);
    let checked = rt
        .repo(&key)
        .and_then(|s| s.patch_check())
        .expect("the check");
    assert!(!checked.check.is_clean());
    assert_eq!(
        checked.check.failing,
        vec![(PathBuf::from("f.txt"), PatchFailure::DoesNotApply)]
    );
    assert_eq!(checked.check.three_way, Some(vec![PathBuf::from("f.txt")]));
    assert!(checked.check.applies());

    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Changes)
    });
    let status = repo.git(&["status", "--porcelain=v1", "-uall"]);
    assert!(status.contains("UU f.txt"), "{status}");
    assert!(status.contains("A  g.txt"), "{status}");
    assert!(read(&repo, "f.txt").contains("<<<<<<<"));

    ok(&mut rt, &key, |rt| rt.undo_discard(&key));
    // Before any `git status` here (which would refresh the index): the
    // restored entries match the files, so `--3way` still fits.
    check(&mut rt, &key, &[repo.sibling("topic.diff")]);
    let again = rt
        .repo(&key)
        .and_then(|s| s.patch_check())
        .expect("the second check");
    assert_eq!(again.check.three_way, Some(vec![PathBuf::from("f.txt")]));
    assert_eq!(read(&repo, "f.txt"), "a\nX\nc\n");
    assert!(!repo.path().join("g.txt").exists());
    assert_eq!(
        repo.git(&["ls-files", "-s"]),
        index_before,
        "the index is back"
    );
    assert_eq!(
        repo.git(&["status", "--porcelain=v1", "-uall"]),
        "A  staged.txt"
    );
}

/// `git am` stopping shows its patch and finishes as one run; then a merge
/// in progress blocks applying.
#[test]
fn git_am_stopping_finishes_as_one_run_and_an_operation_blocks_applying() {
    let repo = repo_with_topic();
    let patch = mailbox(&repo, "series.mbox");
    let diff = plain_diff(&repo, "topic.diff");
    repo.commit("f.txt", "a\nX\nc\n", "Change b differently");
    let before = repo.head();
    let (mut rt, key) = open(&repo);
    check(&mut rt, &key, &[patch]);
    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Commits)
    });
    let state = rt.repo(&key).expect("the repository");
    assert_eq!(state.operation(), Some(Operation::ApplyMailbox));
    let details = state.operation_details().expect("details");
    assert_eq!(details.step, Some((1, 2)));
    assert_eq!(details.other_name.as_deref(), Some("Change b"));

    repo.write("f.txt", "a\nB\nc\n");
    repo.git(&["add", "f.txt"]);
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| rt.continue_operation(&key, None));
    assert_eq!(rt.repo(&key).and_then(|s| s.operation()), None);
    assert_eq!(repo.git(&["log", "--format=%s", "-2"]), "Add g\nChange b");
    let undo = wait_run_undo(&mut rt, &key);
    assert_eq!(undo.run.map(|r| r.count), Some(2));
    assert_eq!(undo.before, before);

    // Case: an operation in progress blocks applying.
    repo.start_conflicting_merge("f.txt");
    settle(&mut rt, &key);
    assert!(
        rt.repo(&key).and_then(|s| s.apply_patch_block()).is_some(),
        "operation"
    );
    check(&mut rt, &key, &[diff]);
    assert_eq!(
        rt.apply_patch_file(&key, ApplyHow::Changes),
        None,
        "operation"
    );
}
