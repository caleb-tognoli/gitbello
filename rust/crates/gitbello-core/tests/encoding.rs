//! Encodings in diffs on temporary repositories: a UTF-8 byte order mark
//! added or removed (its summary, its row, Restore BOM with its undo) and
//! UTF-16 files diffed as decoded text, read-only, in Changes and in a
//! commit, with the encoding row and the encoding-only case.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::diff::encoding::{BomChange, Encoding};
use gitbello_core::diff::eol::Marker;
use gitbello_core::diff::{DiffContent, FileDiff, LayoutRow};
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{open, poll_until, succeed};
use support::TestRepo;

const BOM: &[u8] = b"\xEF\xBB\xBF";

fn utf16le(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn utf16be(text: &str) -> Vec<u8> {
    let mut out = vec![0xFE, 0xFF];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    out
}

fn with_bom(text: &str) -> Vec<u8> {
    [BOM, text.as_bytes()].concat()
}

fn put(repo: &TestRepo, file: &str, bytes: &[u8]) {
    let target = repo.path().join(file);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(target, bytes).expect("write");
}

fn commit_bytes(repo: &TestRepo, file: &str, bytes: &[u8], message: &str) -> String {
    put(repo, file, bytes);
    repo.git(&["add", "--", file]);
    repo.git(&["commit", "--quiet", "-m", message]);
    repo.head()
}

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
            .is_some_and(|d| !d.is_loading() && (d.diff().is_some() || d.error().is_some()))
    });
    let state = rt.repo(key).and_then(|s| s.diff()).expect("state");
    assert!(state.error().is_none(), "{:?}", state.error());
    state.diff().cloned().expect("the diff")
}

/// The marker rows of the Changes diff's layout, unified.
fn changes_markers(rt: &Runtime, key: &Path) -> Vec<LayoutRow> {
    rt.repo(key)
        .and_then(|s| s.diff())
        .expect("state")
        .layout()
        .rows(false, 0, usize::MAX)
        .filter(|r| matches!(r, LayoutRow::Marker(_)))
        .collect()
}

/// Shows `file` of commit `oid` in History and waits for its diff.
fn commit_diff(rt: &mut Runtime, key: &Path, oid: &str, file: &str) -> FileDiff {
    rt.load_commit(key, oid);
    poll_until(rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::CommitLoaded { .. }))
    });
    rt.select_commit_file(key, Some(Path::new(file)), false);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.commit_diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.commit_diff())
        .and_then(|d| d.diff())
        .cloned()
        .expect("the diff")
}

/// One repository walks every read: a BOM added alone and one removed with
/// edits, UTF-16 files (changed, resaved from UTF-8, new, untracked, the
/// whole file's old side), a binary that stays binary and a commit that
/// only changed the encoding.
#[test]
fn boms_and_utf16_files_diff_in_changes_and_commits() {
    let repo = TestRepo::init();
    let rc = "BEGIN\r\n  CAPTION \"Old\"\r\n  STYLE 1\r\nEND\r\n";
    let big: String = (1..=30).map(|n| format!("line {n}\r\n")).collect();
    put(&repo, "Program.cs", b"using System;\nclass P {}\n");
    put(&repo, "notes.txt", &with_bom("one\r\ntwo\r\n"));
    put(&repo, "app.rc", &utf16le(rc));
    put(&repo, "script.ps1", b"Write-Host 'a'\nWrite-Host 'b'\n");
    put(&repo, "big.rc", &utf16le(&big));
    put(&repo, "res.reg", b"Windows Registry Editor\r\n[HKEY]\r\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    let reg = commit_bytes(
        &repo,
        "res.reg",
        &utf16le("Windows Registry Editor\r\n[HKEY]\r\n"),
        "to UTF-16",
    );
    let added_oid = commit_bytes(&repo, "added.rc", &utf16le("one\r\ntwo\r\n"), "add");
    put(
        &repo,
        "Program.cs",
        &with_bom("using System;\nclass P {}\n"),
    );
    repo.write("notes.txt", "one\r\nTWO\r\n");
    put(
        &repo,
        "app.rc",
        &utf16le("BEGIN\r\n  CAPTION \"Nüovo 😀\"\r\n  STYLE 1\r\nEND\r\n"),
    );
    put(
        &repo,
        "script.ps1",
        &utf16be("Write-Host 'a'\nWrite-Host 'c'\n"),
    );
    put(
        &repo,
        "big.rc",
        &utf16le(&big.replace("line 20\r\n", "LINE 20\r\n")),
    );
    put(&repo, "untracked.rc", &utf16le("u\r\n"));
    put(&repo, "blob.bin", b"\xFF\xFE\x00\xD8 not text");
    let (mut rt, key) = open(&repo);

    // A BOM added alone shows the card and its row.
    let diff = changes_diff(&mut rt, &key, "Program.cs");
    assert_eq!(diff.bom().change, Some(BomChange::Added));
    assert!(diff.bom().only && diff.marks_only());
    assert!(!diff.endings().only);
    // The row comes first, above the hunk header.
    let first = rt
        .repo(&key)
        .and_then(|s| s.diff())
        .expect("state")
        .layout()
        .rows(false, 0, 1)
        .next();
    assert_eq!(
        first,
        Some(LayoutRow::Marker(Marker::Bom(BomChange::Added)))
    );
    let state = rt.repo(&key).expect("state");
    assert!(state.can_restore_bom(&paths(&["Program.cs"])));
    assert!(state.can_pick_lines(), "a UTF-8 file stays pickable");

    // A BOM removed with other edits keeps the diff, with a row.
    let diff = changes_diff(&mut rt, &key, "notes.txt");
    assert_eq!(diff.bom().change, Some(BomChange::Removed));
    assert!(!diff.marks_only());
    assert_eq!(
        changes_markers(&rt, &key),
        [LayoutRow::Marker(Marker::Bom(BomChange::Removed))]
    );

    // A UTF-16 file diffs as read-only text.
    let diff = changes_diff(&mut rt, &key, "app.rc");
    assert_eq!(diff.content, DiffContent::Text);
    let decoded = diff.decoded.expect("decoded");
    assert_eq!(decoded.old, Some(Encoding::Utf16Le));
    assert_eq!(decoded.change(), None);
    assert_eq!((diff.additions, diff.deletions), (1, 1));
    let changed: Vec<String> = diff
        .lines(0, diff.line_count())
        .filter(|l| l.new_line.is_some() && l.old_line.is_none())
        .map(|l| String::from_utf8_lossy(l.text).into_owned())
        .collect();
    assert_eq!(changed, ["  CAPTION \"Nüovo 😀\"\r"]);
    // No row when the encoding stayed the same; read-only.
    assert!(changes_markers(&rt, &key).is_empty());
    let state = rt.repo(&key).expect("state");
    assert!(!state.can_pick_lines());
    assert!(!state.draft_status().ready);

    // A file resaved as UTF-16 shows its encoding change.
    let diff = changes_diff(&mut rt, &key, "script.ps1");
    assert_eq!(
        diff.decoded.and_then(|d| d.change()),
        Some((Encoding::Utf8, Encoding::Utf16Be))
    );
    assert!(!diff.marks_only());
    assert_eq!(
        changes_markers(&rt, &key),
        [LayoutRow::Marker(Marker::Encoding {
            from: Encoding::Utf8,
            to: Encoding::Utf16Be
        })]
    );

    // Untracked UTF-16 files are text; binaries stay binary.
    let untracked = changes_diff(&mut rt, &key, "untracked.rc");
    assert_eq!(untracked.content, DiffContent::Text);
    assert_eq!(
        untracked.decoded.map(|d| d.new),
        Some(Some(Encoding::Utf16Le))
    );
    let binary = changes_diff(&mut rt, &key, "blob.bin");
    assert!(matches!(binary.content, DiffContent::Binary { .. }));

    // Commits: only the encoding changed, and a new UTF-16 file is text.
    let diff = commit_diff(&mut rt, &key, &reg, "res.reg");
    assert!(diff.encoding_only() && diff.marks_only());
    assert!(!diff.is_empty());
    assert_eq!(diff.line_count(), 0);
    let added = commit_diff(&mut rt, &key, &added_oid, "added.rc");
    assert_eq!(added.content, DiffContent::Text);
    assert_eq!(added.additions, 2);
    assert!(added.header.new_file);

    // The whole file of a UTF-16 diff reads its old side decoded.
    changes_diff(&mut rt, &key, "big.rc");
    rt.show_whole_diff(&key, gitbello_core::runtime::DiffSlot::Changes, true);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.old_file().is_some())
    });
    let state = rt.repo(&key).and_then(|s| s.diff()).expect("state");
    let old = state.old_file().expect("old file");
    assert_eq!(old.line_count(), 30);
    assert_eq!(old.line(1), Some(&b"line 1\r"[..]));
    let hidden = state
        .layout()
        .rows(false, 0, usize::MAX)
        .filter(|r| matches!(r, LayoutRow::Hidden { .. }))
        .count();
    assert_eq!(hidden, 30 - 7, "every line outside the hunk shows");
}

#[test]
fn restoring_the_bom_keeps_the_rest_and_can_be_undone() {
    let repo = TestRepo::init();
    repo.commit("added.cs", "a\r\nb\r\n", "added");
    commit_bytes(&repo, "removed é.txt", &with_bom("x\n"), "removed");
    repo.commit("staged.txt", "s\n", "staged");
    put(&repo, "added.cs", &with_bom("a\r\nB\r\n"));
    repo.write("removed é.txt", "x\ny\n");
    put(&repo, "staged.txt", &with_bom("s\n"));
    repo.git(&["add", "staged.txt"]);
    put(&repo, "new.txt", &with_bom("n\n"));
    let (mut rt, key) = open(&repo);
    // A BOM only staged leaves nothing to restore: no job.
    assert_eq!(rt.restore_bom(&key, paths(&["staged.txt"])), None);
    let files = ["added.cs", "removed é.txt", "staged.txt", "new.txt"];
    let job = rt.restore_bom(&key, paths(&files));
    succeed(&mut rt, &key, job);
    assert_eq!(bytes(&repo, "added.cs"), b"a\r\nB\r\n", "B stays");
    assert_eq!(bytes(&repo, "removed é.txt"), with_bom("x\ny\n"));
    assert_eq!(bytes(&repo, "staged.txt"), with_bom("s\n"), "staged only");
    assert_eq!(bytes(&repo, "new.txt"), with_bom("n\n"), "untracked");

    let job = rt.undo_discard(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(bytes(&repo, "added.cs"), with_bom("a\r\nB\r\n"));
    assert_eq!(bytes(&repo, "removed é.txt"), b"x\ny\n");
}
