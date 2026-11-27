//! File history's range mode in the runtime: the commits that changed some
//! lines, each one's change to them, the Uncommitted changes row and
//! following the lines when HEAD moves.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::diff::{DiffKind, LineKind};
use gitbello_core::line_log::LineRange;
use gitbello_core::runtime::{DiffSlot, FileHistoryRequest, FileSelection, Runtime};
use support::rt::{open, poll_until, settle};
use support::TestRepo;

const FILE: &str = "src/lógin.rs";

fn range(a: u32, b: u32) -> LineRange {
    LineRange::new(a, b).expect("range")
}

/// `login()` (lines 3-5) is added, edited and pushed down by two lines;
/// `tail` (the last line) changes in a commit of its own.
fn repo() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit(
        FILE,
        "a\nb\nfn login() {\n    auth()\n}\ntail\n",
        "Add login",
    );
    repo.commit(
        FILE,
        "a\nb\nfn login() {\n    retry(auth)\n}\ntail\n",
        "Retry",
    );
    repo.commit(
        FILE,
        "a\nb\nfn login() {\n    retry(auth)\n}\nTAIL\n",
        "Tail",
    );
    repo.commit(
        FILE,
        "0\n1\na\nb\nfn login() {\n    retry(auth)\n}\nTAIL\n",
        "Lines above",
    );
    repo
}

fn request(lines: LineRange, from_working: bool) -> FileHistoryRequest {
    FileHistoryRequest {
        path: PathBuf::from(FILE),
        start: None,
        start_name: String::new(),
        lines: Some(lines),
        lines_from_working: from_working,
    }
}

fn wait_loaded(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.file_history())
            .is_some_and(|h| !h.is_loading())
    });
}

fn listed(rt: &Runtime, key: &Path) -> Vec<String> {
    let history = rt
        .repo(key)
        .and_then(|s| s.file_history())
        .expect("history");
    history
        .rows(0, usize::MAX)
        .into_iter()
        .map(|v| v.subject)
        .collect()
}

fn lines_of(rt: &Runtime, key: &Path) -> Option<LineRange> {
    rt.repo(key)
        .and_then(|s| s.file_history())
        .and_then(|h| h.lines())
}

/// The lines diff's added and removed texts, once it loaded.
fn wait_diff(rt: &mut Runtime, key: &Path) -> (Vec<String>, Vec<String>) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.lines_diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    let diff = rt
        .repo(key)
        .and_then(|s| s.lines_diff())
        .and_then(|d| d.diff())
        .expect("diff");
    let text = |kind: LineKind| -> Vec<String> {
        diff.lines(0, diff.line_count())
            .filter(|l| l.kind == kind)
            .map(|l| String::from_utf8_lossy(l.text).into_owned())
            .collect()
    };
    (text(LineKind::Added), text(LineKind::Removed))
}

fn select_subject(rt: &mut Runtime, key: &Path, subject: &str) {
    let history = rt
        .repo(key)
        .and_then(|s| s.file_history())
        .expect("history");
    let oid = history
        .rows(0, usize::MAX)
        .into_iter()
        .find(|v| v.subject == subject)
        .unwrap_or_else(|| panic!("no `{subject}`"))
        .oid;
    rt.select_file_version(key, Some(FileSelection::Version(oid)));
}

#[test]
fn lists_the_commits_of_the_lines_and_shows_each_ones_change_to_them() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    rt.open_file_history(&key, request(range(5, 7), false));
    wait_loaded(&mut rt, &key);
    assert_eq!(listed(&rt, &key), ["Retry", "Add login"]);
    let history = rt.repo(&key).unwrap().file_history().unwrap();
    let rows = history.rows(0, 2);
    assert_eq!(rows[0].range, Some(range(3, 5)));
    assert_eq!(rows[0].stats, Some((1, 1)));

    select_subject(&mut rt, &key, "Retry");
    let target = rt
        .repo(&key)
        .unwrap()
        .lines_diff()
        .unwrap()
        .target()
        .clone();
    assert_eq!(target.kind, DiffKind::CommitLines { start: 3, end: 5 });
    let (added, removed) = wait_diff(&mut rt, &key);
    assert_eq!(added, ["    retry(auth)"]);
    assert_eq!(removed, ["    auth()"]);
    // Open version and the details still work on the version.
    assert!(rt.repo(&key).unwrap().file_version_target().is_some());
    let _ = DiffSlot::Lines;

    rt.close_file_history(&key);
    assert!(rt.repo(&key).unwrap().lines_diff().is_none());
}

#[test]
fn the_uncommitted_row_shows_only_while_the_lines_are_edited() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    // An edit outside the lines.
    repo.write(
        FILE,
        "0\n1\na\nb\nfn login() {\n    retry(auth)\n}\nTAIL\nmore\n",
    );
    rt.open_file_history(&key, request(range(5, 7), false));
    wait_loaded(&mut rt, &key);
    settle(&mut rt, &key);
    assert!(!rt.repo(&key).unwrap().file_history_has_working());

    // An edit of one of them.
    repo.write(
        FILE,
        "0\n1\na\nb\nfn login() {\n    retry(auth, 3)\n}\nTAIL\nmore\n",
    );
    settle(&mut rt, &key);
    let working = rt.repo(&key).unwrap().file_history_working().expect("row");
    assert_eq!(working.stats, Some((1, 1)));
    rt.select_file_version(&key, Some(FileSelection::Working));
    let (added, removed) = wait_diff(&mut rt, &key);
    assert_eq!(added, ["    retry(auth, 3)"]);
    assert_eq!(removed, ["    retry(auth)"]);
}

#[test]
fn working_copy_lines_are_carried_back_to_heads() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    // Two new lines on top: the working copy's 7-9 are HEAD's 5-7.
    repo.write(
        FILE,
        "new\nnew\n0\n1\na\nb\nfn login() {\n    retry(auth)\n}\nTAIL\n",
    );
    settle(&mut rt, &key);
    rt.open_file_history(&key, request(range(7, 9), true));
    wait_loaded(&mut rt, &key);
    poll_until(&mut rt, |rt, _| lines_of(rt, &key) == Some(range(5, 7)));
    assert_eq!(listed(&rt, &key), ["Retry", "Add login"]);

    // Lines that are all new have no history.
    rt.open_file_history(&key, request(range(1, 2), true));
    wait_loaded(&mut rt, &key);
    assert!(listed(&rt, &key).is_empty());
    assert_eq!(lines_of(&rt, &key), None);
    settle(&mut rt, &key);
    let history = rt.repo(&key).unwrap().file_history().unwrap();
    assert!(history.is_line_history(), "still a history of the lines");
    assert!(
        !rt.repo(&key).unwrap().file_history_has_working(),
        "no row for the file's other edits"
    );

    // Nor do a new file's.
    repo.write("new.txt", "a\nb\n");
    settle(&mut rt, &key);
    let mut new_file = request(range(1, 2), true);
    new_file.path = PathBuf::from("new.txt");
    rt.open_file_history(&key, new_file);
    wait_loaded(&mut rt, &key);
    let history = rt.repo(&key).unwrap().file_history().unwrap();
    assert!(history.error().is_none(), "{:?}", history.error());
    assert!(listed(&rt, &key).is_empty());
    assert_eq!(lines_of(&rt, &key), None);
}

#[test]
fn the_lines_follow_head() {
    let repo = repo();
    let (mut rt, key) = open(&repo);
    rt.open_file_history(&key, request(range(5, 7), false));
    wait_loaded(&mut rt, &key);

    // A line on top and an edit of the function.
    repo.commit(
        FILE,
        "top\n0\n1\na\nb\nfn login() {\n    retry(auth, 9)\n}\nTAIL\n",
        "Nine",
    );
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| listed(rt, &key).len() == 3);
    wait_loaded(&mut rt, &key);
    assert_eq!(listed(&rt, &key), ["Nine", "Retry", "Add login"]);
    assert_eq!(lines_of(&rt, &key), Some(range(6, 8)));

    // The function deleted: the history stays, read from the old HEAD.
    let old = repo.head();
    repo.commit(FILE, "top\n0\n1\na\nb\nTAIL\n", "Delete login");
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.file_history())
            .is_some_and(|h| h.request().start.is_some())
    });
    let history = rt.repo(&key).unwrap().file_history().unwrap();
    assert_eq!(history.request().start.as_deref(), Some(old.as_str()));
    assert!(!history.request().start_name.is_empty());
    assert_eq!(listed(&rt, &key), ["Nine", "Retry", "Add login"]);
    assert!(!rt.repo(&key).unwrap().file_history_has_working());
}
