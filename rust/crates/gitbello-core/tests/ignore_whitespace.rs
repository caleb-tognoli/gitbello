//! Read-only diffs that leave out whitespace changes (`git diff -w`).

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::config::Config;
use gitbello_core::diff::{CommitSide, DiffKind, DiffTarget, FileDiff, LineKind};
use gitbello_core::git::CancelToken;
use gitbello_core::runtime::{DiffSlot, Runtime};
use support::rt::poll_until;
use support::TestRepo;

/// Commits `files` (path, content) in one commit and returns its id.
fn commit_files(repo: &TestRepo, files: &[(&str, &str)], message: &str) -> String {
    for (path, content) in files {
        repo.write(path, content);
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "-m", message]);
    repo.head()
}

fn commit_target(repo: &TestRepo, oid: &str, path: &str, ignore_whitespace: bool) -> DiffTarget {
    let parent = repo
        .git(&["rev-parse", &format!("{oid}^")])
        .trim()
        .to_owned();
    DiffTarget {
        kind: DiffKind::Commit,
        path: PathBuf::from(path),
        original_path: None,
        commit: Some(CommitSide {
            oid: oid.to_owned(),
            parent: Some(parent),
        }),
        ignore_whitespace,
    }
}

fn diff(repo: &TestRepo, target: &DiffTarget) -> FileDiff {
    CliBackend::new(repo.app_runner())
        .diff(repo.path(), target, None, &CancelToken::new())
        .expect("the diff")
}

/// The changed lines as `-text` / `+text`.
fn changed(diff: &FileDiff) -> Vec<String> {
    diff.lines(0, usize::MAX)
        .filter_map(|line| {
            let mark = match line.kind {
                LineKind::Removed => "-",
                LineKind::Added => "+",
                _ => return None,
            };
            let text = String::from_utf8_lossy(line.text).trim_end().to_owned();
            Some(format!("{mark}{text}"))
        })
        .collect()
}

#[test]
fn a_reindent_leaves_only_the_real_change() {
    let repo = TestRepo::init();
    commit_files(
        &repo,
        &[("a.rs", "fn a() {\nx();\ny();\nz();\n}\n")],
        "First",
    );
    let oid = commit_files(
        &repo,
        &[("a.rs", "fn a() {\n    x();\n    y2();\n    z();\n}\n")],
        "Indent",
    );

    let all = diff(&repo, &commit_target(&repo, &oid, "a.rs", false));
    assert_eq!(changed(&all).len(), 6, "every indented line changed");
    assert!(!all.whitespace_only);

    let hidden = diff(&repo, &commit_target(&repo, &oid, "a.rs", true));
    assert_eq!(changed(&hidden), ["-y();", "+    y2();"]);
    assert_eq!((hidden.additions, hidden.deletions), (1, 1));
    assert!(!hidden.whitespace_only, "a real change is left");
    // Context lines come from the new side.
    let context: Vec<String> = hidden
        .lines(0, usize::MAX)
        .filter(|l| l.kind == LineKind::Context)
        .map(|l| String::from_utf8_lossy(l.text).trim_end().to_owned())
        .collect();
    assert!(context.contains(&"    x();".to_owned()), "{context:?}");
}

#[test]
fn a_file_with_only_whitespace_changes_is_whitespace_only() {
    let repo = TestRepo::init();
    commit_files(
        &repo,
        &[("a.txt", "a\nb\n"), ("old.txt", "one\ntwo\nthree\nfour\n")],
        "First",
    );
    repo.git(&["mv", "old.txt", "new.txt"]);
    let oid = commit_files(
        &repo,
        &[
            ("a.txt", "a  \n\tb\n"),
            ("new.txt", "one\ntwo \nthree\nfour\n"),
        ],
        "Spaces",
    );

    let hidden = diff(&repo, &commit_target(&repo, &oid, "a.txt", true));
    assert!(hidden.whitespace_only);
    assert!(hidden.hunks.is_empty());
    let shown = diff(&repo, &commit_target(&repo, &oid, "a.txt", false));
    assert!(!shown.whitespace_only);
    assert_eq!(changed(&shown).len(), 4);

    // A rename whose edits are whitespace: the header stays, nothing else.
    let mut rename = commit_target(&repo, &oid, "new.txt", true);
    rename.original_path = Some(PathBuf::from("old.txt"));
    let hidden = diff(&repo, &rename);
    assert!(hidden.whitespace_only, "{:?}", hidden.header);
    assert_eq!(hidden.header.original_path(), Some("old.txt"));
}

#[test]
fn a_pure_rename_is_not_whitespace_only() {
    let repo = TestRepo::init();
    commit_files(&repo, &[("old.txt", "one\ntwo\n")], "First");
    repo.git(&["mv", "old.txt", "new.txt"]);
    repo.git(&["commit", "-q", "-m", "Rename"]);
    let oid = repo.head();
    let mut target = commit_target(&repo, &oid, "new.txt", true);
    target.original_path = Some(PathBuf::from("old.txt"));
    let diff = diff(&repo, &target);
    assert!(!diff.whitespace_only);
    assert!(diff.is_empty());
}

#[test]
fn line_endings_are_not_reported_while_whitespace_is_ignored() {
    let repo = TestRepo::init();
    repo.git(&["config", "core.autocrlf", "false"]);
    commit_files(&repo, &[("a.txt", "a\r\nb\r\nc\r\n")], "CRLF");
    let oid = commit_files(&repo, &[("a.txt", "a\nB\nc\n")], "LF");

    let all = diff(&repo, &commit_target(&repo, &oid, "a.txt", false));
    assert!(all.endings().marker().is_some());

    let hidden = diff(&repo, &commit_target(&repo, &oid, "a.txt", true));
    assert_eq!(changed(&hidden), ["-b", "+B"]);
    assert_eq!(hidden.endings().marker(), None);
    assert!(!hidden.endings().only && hidden.endings().changed.is_none());
}

#[test]
fn the_changes_diff_never_ignores_whitespace() {
    let repo = TestRepo::init();
    commit_files(&repo, &[("a.txt", "a\nb\n")], "First");
    repo.write("a.txt", "  a\nb\n");
    let target = DiffTarget {
        kind: DiffKind::Unstaged,
        path: PathBuf::from("a.txt"),
        original_path: None,
        commit: None,
        ignore_whitespace: true,
    };
    let diff = diff(&repo, &target);
    assert_eq!(changed(&diff), ["-a", "+  a"]);
    assert!(!diff.whitespace_only);
}

fn wait_commit_diff(rt: &mut Runtime, key: &Path, ignore: bool) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.commit_diff())
            .is_some_and(|d| d.target().ignore_whitespace == ignore && d.diff().is_some())
    });
}

#[test]
fn the_runtime_applies_the_setting_to_read_only_diffs() {
    let repo = TestRepo::init();
    commit_files(
        &repo,
        &[
            ("a.txt", "a\nb\n"),
            ("b.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n"),
        ],
        "First",
    );
    let oid = commit_files(
        &repo,
        &[
            ("a.txt", "  a\n  b\n"),
            ("b.txt", "1\n2\n3\n4\n5\n6\n7\n8\nnine\n"),
        ],
        "Second",
    );
    repo.write("a.txt", "\ta\nb\n");

    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    config.diff_ignore_whitespace = true;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some())
    });

    // The Changes diff shows every change.
    rt.select_change(&key, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.diff().is_some())
    });
    let changes = rt.repo(&key).unwrap().diff().unwrap();
    assert!(!changes.target().ignore_whitespace);
    assert_eq!(changes.diff().unwrap().additions, 2);

    // History's file diff leaves whitespace out.
    rt.load_commit(&key, &oid);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.commit())
            .is_some_and(|c| c.oid == oid)
    });
    rt.select_commit_file(&key, Some(Path::new("a.txt")), false);
    wait_commit_diff(&mut rt, &key, true);
    assert!(
        rt.repo(&key)
            .unwrap()
            .commit_diff()
            .unwrap()
            .diff()
            .unwrap()
            .whitespace_only
    );

    // Show changes on its card: this file only, for the session.
    rt.show_whitespace(&key, DiffSlot::Commit);
    wait_commit_diff(&mut rt, &key, false);
    assert_eq!(
        rt.repo(&key)
            .unwrap()
            .commit_diff()
            .unwrap()
            .diff()
            .unwrap()
            .additions,
        2
    );
    rt.select_commit_file(&key, Some(Path::new("b.txt")), false);
    wait_commit_diff(&mut rt, &key, true);
    rt.select_commit_file(&key, Some(Path::new("a.txt")), false);
    wait_commit_diff(&mut rt, &key, false);

    // Turning it off reloads the diff shown and keeps Show whole file.
    rt.select_commit_file(&key, Some(Path::new("b.txt")), false);
    wait_commit_diff(&mut rt, &key, true);
    rt.show_whole_diff(&key, DiffSlot::Commit, true);
    rt.set_diff_ignore_whitespace(false).unwrap();
    assert!(!rt.config().diff_ignore_whitespace);
    wait_commit_diff(&mut rt, &key, false);
    let diff = rt.repo(&key).unwrap().commit_diff().unwrap();
    assert!(diff.expansion().is_whole(), "Show whole file carries over");
}
