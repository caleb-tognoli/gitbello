//! Line endings in diffs on temporary repositories: a converted
//! file's marker rows and summary in Changes and in a commit, none of it
//! where `.gitattributes` normalizes endings, Restore line endings with its
//! undo, and the scan that finds the files whose only changes are endings.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::changes::ChangeFilter;
use gitbello_core::diff::eol::{Endings, Marker};
use gitbello_core::diff::{FileDiff, LayoutRow};
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{open, poll_until, succeed};
use support::TestRepo;

fn bytes(repo: &TestRepo, file: &str) -> Vec<u8> {
    fs::read(repo.path().join(file)).expect("read")
}

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

/// Selects `file` in Changes and waits for its diff.
fn changes_diff(rt: &mut Runtime, key: &Path, file: &str) -> FileDiff {
    rt.select_change(key, Path::new(file), false);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.diff())
        .and_then(|d| d.diff())
        .cloned()
        .expect("the diff")
}

/// One repository walks the reads and the scan: a converted file's marker
/// row, a commit that converts a file and drops its final newline, the scan
/// of the files whose only changes are endings and its filter, then
/// restoring them all.
#[test]
fn converted_files_show_their_endings_and_the_scan_finds_them() {
    let repo = TestRepo::init();
    repo.commit("crlf.txt", "a\r\nb\r\nc\r\n", "base");
    repo.commit("nonl.txt", "one\ntwo", "nonl");
    repo.commit("both.txt", "p\r\nq", "both");
    repo.commit("real.txt", "r\ns\n", "real");
    repo.commit("notes.txt", "one\ntwo\n", "notes");
    let converted = repo.commit("notes.txt", "one\r\ntwo", "convert");
    repo.write("crlf.txt", "a\nb\nc\n");
    repo.write("nonl.txt", "one\ntwo\n");
    repo.write("both.txt", "p\nq\n");
    repo.write("real.txt", "r\r\nS\r\n");
    let (mut rt, key) = open(&repo);

    // A converted file shows only its endings changed.
    let diff = changes_diff(&mut rt, &key, "crlf.txt");
    let summary = diff.endings();
    assert_eq!(summary.changed, Some((Endings::Crlf, Endings::Lf)));
    assert_eq!(summary.lines, 3);
    assert!(summary.only);
    // One row after the last line, in the layout the view shows.
    let layout = rt
        .repo(&key)
        .and_then(|s| s.diff())
        .expect("state")
        .layout()
        .clone();
    let markers: Vec<LayoutRow> = layout
        .rows(false, 0, usize::MAX)
        .filter(|r| matches!(r, LayoutRow::Marker(_)))
        .collect();
    assert_eq!(
        markers,
        [LayoutRow::Marker(Marker::LineEndings {
            from: Endings::Crlf,
            to: Endings::Lf,
            lines: 3
        })]
    );

    // A commit that converts a file and drops its final newline.
    rt.load_commit(&key, &converted);
    poll_until(&mut rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::CommitLoaded { .. }))
    });
    rt.select_commit_file(&key, Some(Path::new("notes.txt")), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.commit_diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    let state = rt.repo(&key).and_then(|s| s.commit_diff()).expect("state");
    let summary = state.diff().expect("diff").endings();
    // The last line lost its newline, so only "one" counts as converted.
    assert_eq!(summary.changed, Some((Endings::Lf, Endings::Crlf)));
    assert_eq!(summary.lines, 1);
    assert_eq!(summary.final_newline.map(|f| f.id()), Some("removed"));
    assert!(summary.only);

    // The scan finds the files whose only changes are endings.
    let wanted = ["both.txt", "crlf.txt", "nonl.txt"];
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| wanted.iter().all(|p| s.is_endings_only(Path::new(p))))
    });
    let state = rt.repo(&key).expect("state");
    assert!(!state.is_endings_only(Path::new("real.txt")));
    assert!(state.can_restore_endings(&paths(&["crlf.txt"])));
    assert!(
        !state.can_restore_endings(&paths(&["real.txt"])),
        "not shown, not endings only"
    );

    // The other kinds hidden: only the line-endings kind shows.
    let filter = ChangeFilter {
        hide_new: true,
        hide_modified: true,
        hide_deleted: true,
        ..ChangeFilter::default()
    };
    rt.set_change_filter(&key, filter);
    let state = rt.repo(&key).expect("state");
    let status = state.status().expect("status");
    let shown: Vec<String> = state
        .changes()
        .indices()
        .iter()
        .map(|&i| status.changes[i].path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(shown, wanted);
    let filter = ChangeFilter {
        hide_endings: true,
        ..ChangeFilter::default()
    };
    rt.set_change_filter(&key, filter);
    let state = rt.repo(&key).expect("state");
    let status = state.status().expect("status");
    let shown: Vec<String> = state
        .changes()
        .indices()
        .iter()
        .map(|&i| status.changes[i].path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(shown, ["real.txt"], "the line-endings kind hidden");
    rt.set_change_filter(&key, ChangeFilter::default());

    // Restoring them all leaves no changes.
    let job = rt.restore_line_endings(&key, paths(&wanted));
    succeed(&mut rt, &key, job);
    assert_eq!(repo.git(&["status", "--porcelain"]), "M real.txt");
}

/// `.gitattributes` on one repository: `text=auto` normalizes a file's
/// endings before comparing, and `text` set after a CRLF commit makes the
/// same bytes differ from the index in endings alone.
#[test]
fn attributes_normalize_endings_or_make_a_conversion_without_an_edit() {
    let repo = TestRepo::init();
    repo.commit("crlf.txt", "a\r\nb\r\n", "base");
    repo.commit("plain.txt", "p\r\n", "plain");
    repo.commit(
        ".gitattributes",
        "crlf.txt text\nf.txt text=auto\n",
        "normalize",
    );
    repo.commit("f.txt", "a\nb\n", "f");
    repo.write("crlf.txt", "a\r\nb\r\n");
    repo.write("plain.txt", "P\r\n");
    // git converts CRLF to LF before comparing: only b → B shows.
    repo.write("f.txt", "a\r\nB\r\n");
    let (mut rt, key) = open(&repo);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.is_endings_only(Path::new("crlf.txt")))
    });
    let state = rt.repo(&key).expect("state");
    assert!(!state.is_endings_only(Path::new("plain.txt")));

    let diff = changes_diff(&mut rt, &key, "f.txt");
    assert_eq!((diff.additions, diff.deletions), (1, 1));
    assert!(diff.markers().is_empty());
    assert_eq!(diff.endings().changed, None);
    assert!(!diff.endings().only);
}

#[test]
fn restoring_line_endings_keeps_the_text_and_can_be_undone() {
    let repo = TestRepo::init();
    repo.commit("crlf.txt", "a\r\nb\r\nc\r\n", "base");
    repo.commit("edit.txt", "x\ny\n", "edit");
    repo.commit("dossier é/notes ü.txt", "1\r\n2\r\n", "unicode");
    repo.commit("staged.txt", "a\r\n", "staged");
    repo.write("crlf.txt", "a\nb\nc\n");
    repo.write("edit.txt", "x\r\nY\r\n");
    repo.write("dossier é/notes ü.txt", "1\n2");
    repo.write("new.txt", "n\r\n");
    repo.write("staged.txt", "a\n");
    repo.git(&["add", "staged.txt"]);
    let (mut rt, key) = open(&repo);
    // Staged only: the working copy matches the index, no job.
    assert_eq!(rt.restore_line_endings(&key, paths(&["staged.txt"])), None);
    assert_eq!(bytes(&repo, "staged.txt"), b"a\n");
    let files = ["crlf.txt", "edit.txt", "dossier é/notes ü.txt", "new.txt"];
    let job = rt.restore_line_endings(&key, paths(&files));
    succeed(&mut rt, &key, job);
    assert_eq!(bytes(&repo, "crlf.txt"), b"a\r\nb\r\nc\r\n");
    assert_eq!(bytes(&repo, "edit.txt"), b"x\nY\n", "Y stays");
    assert_eq!(bytes(&repo, "dossier é/notes ü.txt"), b"1\r\n2\r\n");
    assert_eq!(
        bytes(&repo, "new.txt"),
        b"n\r\n",
        "untracked files are left alone"
    );
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        "M edit.txt\nM  staged.txt\n?? new.txt"
    );

    let job = rt.undo_discard(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(bytes(&repo, "crlf.txt"), b"a\nb\nc\n");
    assert_eq!(bytes(&repo, "edit.txt"), b"x\r\nY\r\n");
    assert_eq!(bytes(&repo, "dossier é/notes ü.txt"), b"1\n2");
}

#[cfg(unix)]
#[test]
fn a_mode_change_alone_is_not_an_endings_change() {
    use std::os::unix::fs::PermissionsExt;
    let repo = TestRepo::init();
    repo.commit("run.sh", "echo\r\n", "base");
    repo.commit("crlf.txt", "a\r\n", "crlf");
    let script = repo.path().join("run.sh");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    repo.write("crlf.txt", "a\n");
    let (mut rt, key) = open(&repo);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.is_endings_only(Path::new("crlf.txt")))
    });
    let state = rt.repo(&key).expect("state");
    assert!(!state.is_endings_only(Path::new("run.sh")));
}
