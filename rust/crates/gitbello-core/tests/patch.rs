//! Save as patch on real repositories: the patches apply (`git apply`,
//! `git am`) in a clone and recreate the changes, untracked and binary
//! files included, without touching the index; merges are refused.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::patch::{ComparePatch, PatchSource};
use support::rt::{open, outcome, poll_until, succeed};
use support::{path_arg, TestRepo};

/// Bytes no text diff can carry: a NUL, invalid UTF-8 and a CR.
const BINARY: &[u8] = &[0x89, b'P', b'N', b'G', 0, 1, 2, 0xff, 0xfe, b'\r', b'\n', 0];

fn save(repo: &TestRepo, source: &PatchSource) -> (PathBuf, Vec<u8>) {
    let out = repo.sibling("saved.patch");
    let size = CliBackend::new(repo.app_runner())
        .write_patch(repo.path(), source, &out, &CancelToken::new())
        .unwrap_or_else(|err| panic!("write_patch: {err}"));
    let text = fs::read(&out).expect("read the patch");
    assert_eq!(size, text.len() as u64, "the size is the file's");
    (out, text)
}

/// A clone of `repo` at `rev`, in a new sibling folder.
fn clone_at(repo: &TestRepo, name: &str, rev: &str) -> PathBuf {
    let dir = repo.sibling(name);
    repo.git(&["clone", "--quiet", &path_arg(repo.path()), &path_arg(&dir)]);
    repo.command_in(&dir)
        .args(["checkout", "--quiet", "--detach", rev])
        .run()
        .expect("check out the clone");
    dir
}

fn git_in(repo: &TestRepo, dir: &Path, args: &[&str]) -> String {
    let out = repo
        .command_in(dir)
        .args(args)
        .run()
        .unwrap_or_else(|err| panic!("git {args:?} in {}: {err}", dir.display()));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Diffs between commits: the whole diff keeps a rename as one and applies;
/// one file of a rename takes its old name along.
#[test]
fn diffs_between_commits_apply_with_renames() {
    let repo = TestRepo::init();
    // Setup: two files renamed (one into a folder, one edited) beside a
    // commit that changes another file.
    repo.write("a.txt", "one\ntwo\nthree\n");
    repo.git(&["add", "a.txt"]);
    let base = repo.commit("old name.txt", "one\ntwo\nthree\nfour\nfive\n", "Base");
    repo.commit("other.txt", "other\n", "Other");
    fs::create_dir_all(repo.path().join("dir")).expect("create dir");
    repo.git(&["mv", "old name.txt", "dir/néw name.txt"]);
    repo.git(&["mv", "a.txt", "b.txt"]);
    repo.write("b.txt", "one\ntwo\nthree\nfour\n");
    repo.git(&["add", "b.txt"]);
    repo.commit("edited.txt", "edited\n", "Rename and add");
    let right = repo.head();

    // Case: the whole diff.
    let source = PatchSource::Diff {
        base: base.clone(),
        right: Some(right.clone()),
        paths: Vec::new(),
    };
    let (out, text) = save(&repo, &source);
    let text = String::from_utf8_lossy(&text);
    assert!(
        text.contains("rename from old name.txt"),
        "whole: a rename stays one: {text}"
    );
    let clone = clone_at(&repo, "clone", &base);
    git_in(&repo, &clone, &["apply", "--index", &path_arg(&out)]);
    let tree = git_in(&repo, &clone, &["write-tree"]);
    assert_eq!(
        tree,
        repo.git(&["rev-parse", &format!("{right}^{{tree}}")]),
        "whole: the clone has the right side's tree"
    );

    // Case: one file of a rename.
    let source = PatchSource::Diff {
        base: base.clone(),
        right: Some(right),
        paths: vec![PathBuf::from("b.txt"), PathBuf::from("a.txt")],
    };
    let (out, text) = save(&repo, &source);
    let text = String::from_utf8_lossy(&text);
    assert!(
        text.contains("rename from a.txt") && text.contains("+four"),
        "one file: {text}"
    );
    assert!(
        !text.contains("other.txt") && !text.contains("old name"),
        "one file: only that file: {text}"
    );
    let clone = clone_at(&repo, "clone one", &base);
    git_in(&repo, &clone, &["apply", &path_arg(&out)]);
    assert_eq!(
        fs::read_to_string(clone.join("b.txt")).expect("b.txt"),
        "one\ntwo\nthree\nfour\n",
        "one file"
    );
    assert!(
        !clone.join("a.txt").exists(),
        "one file: the old name is gone"
    );
}

#[test]
fn the_working_copy_includes_untracked_and_binary_files_without_touching_the_index() {
    let repo = TestRepo::init();
    let base = repo.commit("app.txt", "one\n", "Base");
    repo.write("app.txt", "one\ntwo\n");
    repo.write("new dir/nötes.txt", "notes\n");
    fs::write(repo.path().join("picture.png"), BINARY).expect("write the picture");
    repo.git(&["add", "app.txt"]);
    repo.write("app.txt", "one\ntwo\nthree\n");
    let index_before = fs::read(repo.path().join(".git/index")).expect("read the index");
    let status_before = repo.git(&["status", "--porcelain=v1", "-uall"]);
    let source = PatchSource::Diff {
        base: base.clone(),
        right: None,
        paths: Vec::new(),
    };
    let (out, text) = save(&repo, &source);
    let shown = String::from_utf8_lossy(&text);
    assert!(
        shown.contains("GIT binary patch"),
        "the picture is in full: {shown}"
    );
    assert!(
        shown.contains("new file mode"),
        "untracked files are new files: {shown}"
    );
    assert_eq!(
        fs::read(repo.path().join(".git/index")).expect("read the index"),
        index_before,
        "the index is untouched"
    );
    assert_eq!(
        repo.git(&["status", "--porcelain=v1", "-uall"]),
        status_before,
        "so is the status"
    );
    let leftovers: Vec<String> = fs::read_dir(repo.path().join(".git"))
        .expect("list the git dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("gitbello"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "no scratch index is left: {leftovers:?}"
    );
    let clone = clone_at(&repo, "clone", &base);
    git_in(&repo, &clone, &["apply", &path_arg(&out)]);
    assert_eq!(
        fs::read_to_string(clone.join("app.txt")).expect("app.txt"),
        "one\ntwo\nthree\n",
        "staged and unstaged edits"
    );
    assert_eq!(
        fs::read_to_string(clone.join("new dir/nötes.txt")).expect("notes"),
        "notes\n"
    );
    assert_eq!(
        fs::read(clone.join("picture.png")).expect("picture"),
        BINARY,
        "the binary file is recreated"
    );

    // One untracked file alone.
    let one = PatchSource::Diff {
        base,
        right: None,
        paths: vec![PathBuf::from("picture.png")],
    };
    let (_, text) = save(&repo, &one);
    let shown = String::from_utf8_lossy(&text);
    assert!(
        shown.contains("picture.png") && !shown.contains("app.txt") && !shown.contains("nötes"),
        "{shown}"
    );
}

/// Commits are mails `git am` recreates; a merge commit and an option are
/// refused.
#[test]
fn commits_are_mails_that_am_recreates_and_merges_are_refused() {
    let repo = TestRepo::init();
    let base = repo.commit("a.txt", "a\n", "Base");
    let first = repo.commit("b.txt", "b\n", "Add b\n\nWith a body.");
    repo.commit("skipped.txt", "skipped\n", "Not picked");
    fs::write(repo.path().join("bin.dat"), BINARY).expect("write bin.dat");
    repo.git(&["add", "bin.dat"]);
    repo.command()
        .args(["commit", "--quiet", "-m", "Add binary"])
        .run()
        .expect("commit the binary");
    let second = repo.head();
    let (out, text) = save(
        &repo,
        &PatchSource::Commits(vec![first.clone(), second.clone()]),
    );
    let shown = String::from_utf8_lossy(&text);
    assert!(
        shown.contains("Subject: [PATCH] Add b") && shown.contains("Subject: [PATCH] Add binary"),
        "{shown}"
    );
    assert!(
        shown.contains("From: =?UTF-8?q?Ada") || shown.contains("From: Ada"),
        "the author: {shown}"
    );
    assert!(!shown.contains("Not picked"), "only those commits: {shown}");
    let clone = clone_at(&repo, "clone", &base);
    git_in(&repo, &clone, &["am", "--quiet", &path_arg(&out)]);
    assert_eq!(
        git_in(&repo, &clone, &["log", "--format=%s|%b|%an", "-2"]),
        repo.git(&["log", "--format=%s|%b|%an", "-1", &second])
            + "\n"
            + &repo.git(&["log", "--format=%s|%b|%an", "-1", &first]),
        "the same commits, message and author"
    );
    assert_eq!(fs::read(clone.join("bin.dat")).expect("bin.dat"), BINARY);
    assert!(
        !clone.join("skipped.txt").exists(),
        "the skipped commit stays out"
    );

    // Case: a merge commit and an option are refused.
    repo.branch("topic");
    repo.commit("main.txt", "main\n", "Main");
    repo.checkout("topic");
    repo.commit("topic.txt", "topic\n", "Topic");
    repo.checkout("main");
    let merge = repo.merge("topic", "Merge topic");
    let out = repo.sibling("merge.patch");
    let backend = CliBackend::new(repo.app_runner());
    let err = backend
        .write_patch(
            repo.path(),
            &PatchSource::Commits(vec![merge]),
            &out,
            &CancelToken::new(),
        )
        .expect_err("a merge has no patch");
    assert!(err.stderr.contains("merge commit"), "merge: {err}");
    assert!(!out.exists(), "merge: nothing is written");
    let err = backend
        .write_patch(
            repo.path(),
            &PatchSource::Commits(vec!["--output=x".to_owned()]),
            &out,
            &CancelToken::new(),
        )
        .expect_err("an option is not a revision");
    assert_eq!(err.kind, GitErrorKind::UnknownRevision, "option");
}

#[test]
fn the_runtime_saves_what_compare_shows() {
    let repo = TestRepo::init();
    repo.commit("shared.txt", "one\n", "Base");
    repo.branch("topic");
    repo.commit("main.txt", "main\n", "Main moves on");
    repo.checkout("topic");
    let topic_commit = repo.commit("topic.txt", "topic\n", "Topic adds a file");
    repo.commit("lib/one.txt", "one\n", "Topic adds lib one");
    repo.commit("lib/two.txt", "two\n", "Topic adds lib two");
    repo.checkout("main");
    let (mut rt, key) = open(&repo);
    rt.open_compare(
        &key,
        CompareRequest {
            left: "main".to_owned(),
            right: CompareSide::Rev("topic".to_owned()),
            mode: None,
        },
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.compare())
            .is_some_and(|c| !c.is_loading() && c.comparison().is_some())
    });
    let all = repo.sibling("all.patch");
    let job = rt.save_compare_patch(&key, ComparePatch::All, all.clone());
    succeed(&mut rt, &key, job);
    let text = fs::read_to_string(&all).expect("all.patch");
    assert!(
        text.contains("topic.txt") && !text.contains("main.txt"),
        "since the fork: {text}"
    );

    let file = repo.sibling("file.patch");
    let job = rt.save_compare_patch(
        &key,
        ComparePatch::Files(vec![PathBuf::from("topic.txt")]),
        file.clone(),
    );
    succeed(&mut rt, &key, job);
    assert!(fs::read_to_string(&file)
        .expect("file.patch")
        .contains("+topic"));
    let folder = repo.sibling("folder.patch");
    let job = rt.save_compare_patch(
        &key,
        ComparePatch::Files(vec![
            PathBuf::from("lib/one.txt"),
            PathBuf::from("lib/two.txt"),
        ]),
        folder.clone(),
    );
    succeed(&mut rt, &key, job);
    let text = fs::read_to_string(&folder).expect("folder.patch");
    assert!(
        text.contains("+one") && text.contains("+two") && !text.contains("+topic"),
        "a folder's files: {text}"
    );
    assert!(
        rt.save_compare_patch(
            &key,
            ComparePatch::Files(vec![PathBuf::from("nope.txt")]),
            file.clone()
        )
        .is_none(),
        "a file the comparison does not list"
    );

    let commits = repo.sibling("commits.patch");
    let job = rt.save_patch(
        &key,
        PatchSource::Commits(vec![topic_commit]),
        commits.clone(),
    );
    succeed(&mut rt, &key, job);
    assert!(fs::read_to_string(&commits)
        .expect("commits.patch")
        .contains("Subject: [PATCH] Topic adds a file"));
    assert!(
        rt.save_patch(&key, PatchSource::Commits(Vec::new()), commits)
            .is_none(),
        "no commits"
    );

    let failed = outcome(&mut rt, &key, |rt| {
        rt.save_patch(
            &key,
            PatchSource::Commits(vec!["0".repeat(40)]),
            repo.sibling("bad.patch"),
        )
    });
    assert!(failed.is_some(), "an unknown commit fails the job");
}
