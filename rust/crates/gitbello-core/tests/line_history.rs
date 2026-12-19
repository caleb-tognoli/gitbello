//! Line history on a real repository: the commits that changed some
//! lines (merges and skipped commits left out), the uncommitted changes
//! to them from the working copy and the index, and the runtime's read.

use crate::support;

use std::path::PathBuf;

use gitbello_core::backend::CliBackend;
use gitbello_core::blame_skips;
use gitbello_core::git::CancelToken;
use gitbello_core::line_log::{
    read_line_history, LineHistory, LineHistoryRequest, LineRange, LineSource,
};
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

/// A row's change as `-text` / `+text` lines.
fn change(history: &LineHistory, row: usize) -> Vec<String> {
    history.entries[row]
        .change
        .iter()
        .map(|c| format!("{}{}", if c.added { '+' } else { '-' }, c.text))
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
    assert_eq!(change(&history, 0), ["-fn login() {", "+pub fn login() {"]);
    let added = &history.entries[3];
    assert_eq!(added.path, PathBuf::from("f.rs"));
    assert_eq!(added.lines, Some(range(3, 5)));
    assert_eq!(change(&history, 3), ["+fn login() {", "+    auth()", "+}"]);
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
        change(&working, 0),
        ["-    retry( auth )", "+    retry( auth, 3 )"]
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
        change(&staged, 0),
        ["-    retry( auth )", "+    retry( auth, 3 )"]
    );
    assert_eq!(staged.entries.len(), 5);

    // A file added since HEAD: only its uncommitted lines.
    repo.write("new.txt", "one\ntwo\n");
    repo.git(&["add", "--", "new.txt"]);
    let new_file = read(&repo, "new.txt", LineSource::Working, range(1, 2), false);
    assert_eq!(subjects(&new_file), ["(uncommitted)"]);
    assert_eq!(change(&new_file, 0), ["+one", "+two"]);

    // The runtime reads it as a job, keeps the same request, and closes it.
    let (mut rt, key) = open(&repo);
    let job = rt.open_line_history(
        &key,
        PathBuf::from(MOVED),
        LineSource::Commit(head),
        range(5, 7),
    );
    assert!(job.is_some());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.line_history())
            .is_some_and(|h| !h.is_loading())
    });
    let state = rt.repo(&key).and_then(|s| s.line_history()).expect("open");
    assert!(state.error().is_none());
    assert_eq!(state.history().map(|h| h.entries.len()), Some(4));
    let request = state.request().clone();
    assert_eq!(
        rt.open_line_history(&key, request.path, request.source, request.range),
        None,
        "the same lines read again"
    );
    rt.close_line_history(&key);
    assert!(rt.repo(&key).is_some_and(|s| s.line_history().is_none()));
}
