//! Line history on a real repository: the commits that changed some
//! lines (merges and skipped commits left out), the uncommitted changes
//! to them from the working copy and the index, and the runtime's read.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::CliBackend;
use gitbello_core::blame_skips;
use gitbello_core::diff::LineKind;
use gitbello_core::git::CancelToken;
use gitbello_core::jobs::RefreshSet;
use gitbello_core::line_log::{
    read_line_history, LineDiff, LineEntry, LineHistory, LineHistoryRequest, LineRange, LineSource,
};
use gitbello_core::runtime::Runtime;
use support::rt::{open, poll_until};
use support::TestRepo;

const MOVED: &str = "src è/login.rs";

fn range(a: u32, b: u32) -> LineRange {
    LineRange::new(a, b).expect("range")
}

fn read(
    repo: &TestRepo,
    path: &str,
    source: LineSource,
    lines: LineRange,
    skips: bool,
) -> LineHistory {
    let request = LineHistoryRequest {
        path: PathBuf::from(path),
        source,
        range: lines,
        skips_from: skips.then(|| repo.path().join(".git")),
    };
    let backend = CliBackend::new(repo.app_runner());
    read_line_history(&backend, repo.path(), &request, &CancelToken::new()).expect("line history")
}

/// Each row: its subject ("(uncommitted)" for the uncommitted changes).
fn subjects(history: &LineHistory) -> Vec<String> {
    history
        .entries
        .iter()
        .map(|e| {
            if e.is_uncommitted() {
                "(uncommitted)".to_owned()
            } else {
                e.subject.clone()
            }
        })
        .collect()
}

/// A row's change to the lines, as a patch's lines without the hunk header.
fn change(entry: &LineEntry) -> Vec<String> {
    lines(&entry.diff)
}

fn lines(diff: &LineDiff) -> Vec<String> {
    (0..diff.row_count())
        .filter_map(|row| diff.diff.line(diff.line_of_row(row)))
        .map(|l| {
            let sign = match l.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                _ => ' ',
            };
            format!("{sign}{}", String::from_utf8_lossy(l.text))
        })
        .collect()
}

/// `login()` added, edited, reformatted, made public on a branch merged
/// back (main editing another line meanwhile), then moved into a folder
/// with a space and a non-ASCII letter, two lines added above it.
fn login_repo() -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit(
        "f.rs",
        "a\nb\nfn login() {\n    auth()\n}\nz\n",
        "Add login",
    );
    b.commit(
        "f.rs",
        "a\nb\nfn login() {\n    retry(auth)\n}\nz\n",
        "Retry auth",
    );
    b.commit(
        "f.rs",
        "a\nb\nfn login() {\n    retry( auth )\n}\nz\n",
        "Reformat",
    );
    b.switch_new("side");
    b.commit(
        "f.rs",
        "a\nb\npub fn login() {\n    retry( auth )\n}\nz\n",
        "Make login public",
    );
    b.switch("main");
    b.commit(
        "f.rs",
        "a\nb\nfn login() {\n    retry( auth )\n}\nZ\n",
        "Main edit",
    );
    b.merge(
        "side",
        "Merge side",
        &[(
            "f.rs",
            Some("a\nb\npub fn login() {\n    retry( auth )\n}\nZ\n"),
        )],
    );
    b.mv("f.rs", MOVED);
    b.commit(
        MOVED,
        "1\n2\na\nb\npub fn login() {\n    retry( auth )\n}\nZ\n",
        "Move",
    );
    b.finish();
    repo
}

#[test]
fn line_history_lists_commits_uncommitted_changes_and_reads_in_the_runtime() {
    let repo = login_repo();
    let head = repo.head();

    // A commit's lines: newest first, through the rename and the merge
    // (left out: its branch's commit is listed), the Move not touching them.
    let history = read(
        &repo,
        MOVED,
        LineSource::Commit(head.clone()),
        range(5, 7),
        false,
    );
    assert_eq!(
        subjects(&history),
        ["Make login public", "Reformat", "Retry auth", "Add login"]
    );
    assert_eq!(
        change(&history.entries[0]),
        [
            "-fn login() {",
            "+pub fn login() {",
            "     retry( auth )",
            " }"
        ]
    );
    let added = &history.entries[3];
    assert_eq!(added.path, PathBuf::from("f.rs"));
    assert_eq!(added.lines, Some(range(3, 5)));
    assert_eq!(
        change(&history.entries[3]),
        ["+fn login() {", "+    auth()", "+}"]
    );
    assert_eq!(history.skipped, 0);

    // From an older version, under the name it had there.
    let retry = history.entries[2].oid.clone();
    let older = read(&repo, "f.rs", LineSource::Commit(retry), range(4, 4), false);
    assert_eq!(subjects(&older), ["Retry auth", "Add login"]);

    // A commit blame skips is left out and counted.
    let reformat = history.entries[1].oid.clone();
    blame_skips::set_skip(&repo.path().join(".git"), &reformat, true, false).expect("skip");
    let skipping = read(
        &repo,
        MOVED,
        LineSource::Commit(head.clone()),
        range(5, 7),
        true,
    );
    assert_eq!(
        subjects(&skipping),
        ["Make login public", "Retry auth", "Add login"]
    );
    assert_eq!(skipping.skipped, 1);
    blame_skips::clear(&repo.path().join(".git")).expect("clear");

    // The working copy: its edit of the lines comes first, then HEAD's
    // history of the lines it came from.
    let edited = "1\n2\na\nb\npub fn login() {\n    retry( auth, 3 )\n}\nZ\n";
    repo.write(MOVED, edited);
    let working = read(&repo, MOVED, LineSource::Working, range(5, 7), false);
    assert_eq!(
        subjects(&working),
        [
            "(uncommitted)",
            "Make login public",
            "Reformat",
            "Retry auth",
            "Add login"
        ]
    );
    assert_eq!(
        change(&working.entries[0]),
        [
            " pub fn login() {",
            "-    retry( auth )",
            "+    retry( auth, 3 )",
            " }"
        ]
    );
    assert_eq!(working.entries[0].lines, Some(range(5, 7)));
    // Lines the working copy didn't change: no uncommitted row.
    let untouched = read(&repo, MOVED, LineSource::Working, range(1, 2), false);
    assert_eq!(subjects(&untouched), ["Move"]);

    // The index: the edit staged, two lines added above it since; the
    // staged lines are carried to the working copy's first.
    repo.git(&["add", "--", MOVED]);
    repo.write(MOVED, &format!("top\ntop\n{edited}"));
    let staged = read(&repo, MOVED, LineSource::Index, range(5, 7), false);
    assert_eq!(subjects(&staged)[0], "(uncommitted)");
    assert_eq!(staged.entries[0].lines, Some(range(7, 9)));
    assert_eq!(
        change(&staged.entries[0]),
        [
            " pub fn login() {",
            "-    retry( auth )",
            "+    retry( auth, 3 )",
            " }"
        ]
    );
    assert_eq!(staged.entries.len(), 5);

    // A file added since HEAD: only its uncommitted lines.
    repo.write("new.txt", "one\ntwo\n");
    repo.git(&["add", "--", "new.txt"]);
    let new_file = read(&repo, "new.txt", LineSource::Working, range(1, 2), false);
    assert_eq!(subjects(&new_file), ["(uncommitted)"]);
    assert_eq!(change(&new_file.entries[0]), ["+one", "+two"]);

    // The runtime keeps one per view. A commit's lines are read once.
    let (mut rt, key) = open(&repo);
    let path = || PathBuf::from(MOVED);
    let source = LineSource::Commit(head);
    let job = rt.open_line_history(&key, "history", path(), source.clone(), range(5, 7));
    assert!(job.is_some());
    // The working copy's lines are the staged ones, two lines further down.
    rt.open_line_history(&key, "changes", path(), LineSource::Index, range(5, 7));
    poll_until(&mut rt, |rt, _| {
        rows(rt, &key, "history").len() == 4 && rows(rt, &key, "changes").len() == 5
    });
    assert_eq!(
        rt.open_line_history(&key, "history", path(), source, range(5, 7)),
        None,
        "the same lines read again"
    );
    let now = |rt: &Runtime| {
        let state = rt.repo(&key).and_then(|s| s.line_history("changes"));
        let state = state.expect("open");
        assert!(state.error().is_none());
        (state.request().range, state.is_gone())
    };
    assert_eq!(now(&rt), (range(7, 9), false));

    // A row's change, two rows compared, and a row that is not there.
    let oid = |rt: &Runtime, row: usize| {
        let state = rt.repo(&key).and_then(|s| s.line_history("changes"));
        state.expect("open").history().expect("read").entries[row]
            .oid
            .clone()
    };
    let (public, first) = (oid(&rt, 1), oid(&rt, 4));
    let shown = rt.show_line_change(&key, "changes", &public, None);
    assert_eq!(
        lines(&shown.expect("shown")),
        [
            "-fn login() {",
            "+pub fn login() {",
            "     retry( auth )",
            " }"
        ]
    );
    let compared = rt.show_line_change(&key, "changes", "", Some(&first));
    assert_eq!(
        lines(&compared.expect("compared")),
        [
            "-fn login() {",
            "-    auth()",
            "+pub fn login() {",
            "+    retry( auth, 3 )",
            " }"
        ]
    );
    assert!(rt
        .show_line_change(&key, "changes", "nothing", None)
        .is_none());

    // An edit above moves them; a commit turns the uncommitted row into its
    // own.
    repo.write(MOVED, &format!("top\n{edited}"));
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| now(rt).0 == range(6, 8));
    repo.git(&["commit", "-qam", "Three tries"]);
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        rows(rt, &key, "changes").first().map(String::as_str) == Some("Three tries")
    });
    assert_eq!(rows(&rt, &key, "changes").len(), 5);

    // Deleted lines keep their last rows, and are found again once back.
    // Held meanwhile, nothing is read.
    rt.hold_line_history(&key, "changes", true);
    repo.write(MOVED, "top\n1\n2\na\nb\nZ\n");
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.status())
            .is_some_and(|s| !s.changes.is_empty())
    });
    assert_eq!(now(&rt), (range(6, 8), false));
    rt.hold_line_history(&key, "changes", false);
    poll_until(&mut rt, |rt, _| now(rt).1);
    assert_eq!(rows(&rt, &key, "changes").len(), 5);
    repo.write(MOVED, &format!("top\ntop\n{edited}"));
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| now(rt) == (range(7, 9), false));

    // A commit blame skips leaves every view's rows.
    rt.set_blame_skip(&key, &reformat, true);
    poll_until(&mut rt, |rt, _| {
        rows(rt, &key, "history").len() == 3 && rows(rt, &key, "changes").len() == 4
    });

    rt.close_line_history(&key, "changes");
    let open = |view: &str| {
        rt.repo(&key)
            .is_some_and(|s| s.line_history(view).is_some())
    };
    assert!(!open("changes") && open("history"));
}

/// The rows of a view's line history in the runtime.
fn rows(rt: &Runtime, key: &Path, view: &str) -> Vec<String> {
    rt.repo(key)
        .and_then(|s| s.line_history(view)?.history())
        .map(subjects)
        .unwrap_or_default()
}
