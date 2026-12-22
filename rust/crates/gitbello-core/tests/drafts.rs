//! Editing a working-copy file in its diff on temporary repositories: the
//! draft loads after the diff, edits wait for it, its diff equals the one git
//! prints once saved (CRLF files git converts too), saves and their undo,
//! and the file changing on disk with and without unsaved edits.

use crate::support;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use gitbello_core::diff::FileDiff;
use gitbello_core::draft::EditKind;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::merge::BlockChoice;
use gitbello_core::runtime::{DraftOp, DraftStatus, Runtime};
use support::rt::{ok, open, poll_until, succeed};
use support::TestRepo;

fn status(rt: &Runtime, key: &Path) -> DraftStatus {
    rt.repo(key).map(|s| s.draft_status()).unwrap_or_default()
}

fn shown(rt: &Runtime, key: &Path) -> FileDiff {
    rt.repo(key)
        .and_then(|s| s.diff())
        .and_then(|d| d.diff())
        .cloned()
        .expect("a diff")
}

/// Selects `file` in Changes and waits for its draft.
fn edit(rt: &mut Runtime, key: &Path, file: &str) {
    rt.select_change(key, Path::new(file), false);
    poll_until(rt, |rt, _| status(rt, key).ready);
}

fn typed(text: &str, at: (usize, usize)) -> DraftOp {
    DraftOp::Replace {
        from: at,
        to: at,
        text: text.to_owned(),
        kind: EditKind::Type,
    }
}

/// Saves and waits until git's diff of the saved file is shown.
fn save(rt: &mut Runtime, key: &Path) {
    let job = rt.save_draft(key, false);
    assert!(job.is_some(), "nothing to save");
    succeed(rt, key, job);
    poll_until(rt, |rt, _| {
        let s = status(rt, key);
        !s.saving && !s.dirty
    });
}

/// The diff git prints of the file now, as the app loads it.
fn git_diff(rt: &mut Runtime, key: &Path, file: &str) -> FileDiff {
    rt.discard_draft(key);
    rt.select_change(key, Path::new(file), false);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    shown(rt, key)
}

/// `diff` without the new side's blob id, which a draft does not know.
fn lines_of(mut diff: FileDiff) -> FileDiff {
    diff.header.new_oid = None;
    diff
}

fn code(lines: usize) -> String {
    (0..lines)
        .map(|i| match i % 9 {
            0 => format!("fn item_{i}() {{\n"),
            8 => "}\n".to_owned(),
            4 => "\n".to_owned(),
            _ => format!("    let v{i} = compute({i});\n"),
        })
        .collect()
}

#[test]
fn drafts_load_edit_save_and_follow_the_disk() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    // A `text` attribute: git stores LF and compares the file as LF.
    b.commit(".gitattributes", "win.txt text\n", "attributes");
    b.commit("win.txt", "a\nb\nc\nd\n", "win");
    b.commit("src/main.rs", &code(60), "main");
    b.commit("a.txt", "one\ntwo\n", "a");
    b.commit("b.txt", "one\n", "b");
    b.commit("c.txt", "one\n", "c");
    b.commit("bin.dat", "a\0b", "bin");
    b.finish();
    repo.write(
        "src/main.rs",
        &code(60).replace("compute(10)", "compute(10) * 2"),
    );
    repo.write("a.txt", "one\ntwo\nthree\n");
    fs::write(repo.path().join("win.txt"), "a\r\nB\r\nc\r\nd\r\n").expect("test fixture");
    repo.write("b.txt", "one\ntwo\n");
    repo.write("c.txt", "one\ntwo\n");
    fs::write(repo.path().join("bin.dat"), b"a\0c").expect("test fixture");
    repo.write("new.txt", "hello\n");
    let (mut rt, key) = open(&repo);

    // Edits made while the draft loads wait for it.
    rt.select_change(&key, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| {
        let s = status(rt, &key);
        s.loading || s.ready
    });
    let queued = !status(&rt, &key).ready;
    let caret = rt.edit_draft(&key, typed("!", (0, 3)));
    poll_until(&mut rt, |rt, _| status(rt, &key).ready);
    assert_eq!(caret.is_none(), queued, "loading");
    assert_eq!(status(&rt, &key).caret, Some((0, 4)), "loading");
    assert!(status(&rt, &key).dirty, "loading");
    let text = rt
        .repo(&key)
        .and_then(|s| s.draft())
        .map(|d| d.file_bytes());
    assert_eq!(text.as_deref(), Some(&b"one!\ntwo\nthree\n"[..]), "loading");
    rt.discard_draft(&key);

    // Edits show in the diff and save as git diffs them.
    edit(&mut rt, &key, "src/main.rs");
    let s = status(&rt, &key);
    assert!(s.matches_git && !s.dirty, "main.rs");
    // Type a line, delete a word, move it, indent it.
    let caret = rt
        .edit_draft(&key, typed("\n    extra();", (20, 28)))
        .expect("caret");
    assert_eq!(caret, (21, 12));
    rt.edit_draft(
        &key,
        DraftOp::Delete {
            caret: (40, 29),
            forward: false,
            word: true,
        },
    );
    rt.edit_draft(
        &key,
        DraftOp::MoveLines {
            first: 21,
            last: 21,
            up: true,
            caret: (21, 0),
        },
    );
    rt.edit_draft(
        &key,
        DraftOp::Indent {
            first: 20,
            last: 20,
            outdent: false,
            caret: (20, 0),
        },
    );
    assert!(status(&rt, &key).dirty);
    let draft_diff = shown(&rt, &key);
    assert!(draft_diff.hunks.len() >= 2);
    save(&mut rt, &key);
    let on_disk = fs::read_to_string(repo.path().join("src/main.rs")).expect("test fixture");
    assert!(
        on_disk.contains("        extra();\n    let v20"),
        "{on_disk}"
    );
    assert_eq!(
        lines_of(git_diff(&mut rt, &key, "src/main.rs")),
        lines_of(draft_diff),
        "main.rs"
    );
    rt.discard_draft(&key);

    // A CRLF file git converts diffs as git does.
    edit(&mut rt, &key, "win.txt");
    assert!(status(&rt, &key).matches_git, "crlf");
    // git compares the file as LF: only the edited line shows.
    assert_eq!(shown(&rt, &key).deletions, 1, "crlf");
    rt.edit_draft(&key, typed("\nnew", (2, 1)));
    let draft_diff = shown(&rt, &key);
    save(&mut rt, &key);
    let on_disk = fs::read(repo.path().join("win.txt")).expect("test fixture");
    assert_eq!(on_disk, b"a\r\nB\r\nc\r\nnew\r\nd\r\n");
    assert_eq!(
        lines_of(git_diff(&mut rt, &key, "win.txt")),
        lines_of(draft_diff),
        "crlf"
    );
    rt.discard_draft(&key);

    // Undoing a save restores the file and keeps the edits.
    edit(&mut rt, &key, "b.txt");
    rt.edit_draft(&key, typed("!", (1, 3)));
    save(&mut rt, &key);
    assert_eq!(
        fs::read(repo.path().join("b.txt")).expect("test fixture"),
        b"one\ntwo!\n"
    );
    assert_eq!(
        rt.repo(&key).and_then(|s| s.newest_undo()).map(|k| k.id()),
        Some("save")
    );
    let job = rt.undo_save(&key);
    succeed(&mut rt, &key, job);
    poll_until(&mut rt, |rt, _| status(rt, &key).dirty);
    assert_eq!(
        fs::read(repo.path().join("b.txt")).expect("test fixture"),
        b"one\ntwo\n",
        "undo save"
    );
    // Ctrl+Z still walks back the typing.
    rt.edit_draft(&key, DraftOp::Undo);
    assert!(!status(&rt, &key).dirty, "undo save");
    rt.discard_draft(&key);

    // The draft follows the disk. No unsaved edits: it takes the new text.
    edit(&mut rt, &key, "c.txt");
    repo.write("c.txt", "one\ntwo\nthree\n");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.draft())
            .is_some_and(|d| d.file_bytes() == b"one\ntwo\nthree\n")
    });
    assert!(!status(&rt, &key).dirty, "disk");
    // Unsaved edits: kept, and saving needs Overwrite.
    rt.edit_draft(&key, typed("!", (0, 3)));
    repo.write("c.txt", "outside\n");
    poll_until(&mut rt, |rt, _| status(rt, &key).conflict);
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    assert_eq!(
        fs::read(repo.path().join("c.txt")).expect("test fixture"),
        b"outside\n"
    );
    assert!(status(&rt, &key).conflict, "disk");
    let job = rt.save_draft(&key, true);
    succeed(&mut rt, &key, job);
    poll_until(&mut rt, |rt, _| {
        !status(rt, &key).conflict && !status(rt, &key).dirty
    });
    assert_eq!(
        fs::read(repo.path().join("c.txt")).expect("test fixture"),
        b"one!\ntwo\nthree\n"
    );
    // Reload drops unsaved edits; Ctrl+Z brings them back.
    rt.edit_draft(&key, typed("?", (0, 4)));
    repo.write("c.txt", "changed\n");
    poll_until(&mut rt, |rt, _| status(rt, &key).conflict);
    assert!(rt.reload_draft(&key));
    poll_until(&mut rt, |rt, _| !status(rt, &key).conflict);
    let draft = rt.repo(&key).and_then(|s| s.draft()).expect("draft");
    assert_eq!(draft.file_bytes(), b"changed\n", "reload");
    rt.edit_draft(&key, DraftOp::Undo);
    let draft = rt.repo(&key).and_then(|s| s.draft()).expect("draft");
    assert_eq!(draft.file_bytes(), b"one!?\ntwo\nthree\n", "reload");
    rt.discard_draft(&key);

    // A binary file has no draft; an untracked one edits.
    rt.select_change(&key, Path::new("bin.dat"), false);
    poll_until(&mut rt, |rt, _| status(rt, &key).error.is_some());
    assert!(!status(&rt, &key).ready, "binary");
    assert_eq!(rt.edit_draft(&key, typed("x", (0, 0))), None, "binary");
    edit(&mut rt, &key, "new.txt");
    rt.edit_draft(&key, typed(" world", (0, 5)));
    let diff = shown(&rt, &key);
    assert_eq!(diff.additions, 1, "untracked");
    save(&mut rt, &key);
    assert_eq!(
        fs::read(repo.path().join("new.txt")).expect("test fixture"),
        b"hello world\n"
    );
}

/// Lines `l0`..`l19`, with `lines` replaced as given.
fn numbered(changes: &[(usize, &str)]) -> String {
    (0..20)
        .map(|i| {
            changes
                .iter()
                .find(|(at, _)| *at == i)
                .map_or_else(|| format!("l{i}\n"), |(_, text)| format!("{text}\n"))
        })
        .collect()
}

/// Selects conflicted `file` and waits for its blocks and its draft.
fn edit_conflict(rt: &mut Runtime, key: &Path, file: &str) {
    rt.select_change(key, Path::new(file), false);
    poll_until(rt, |rt, _| {
        let loaded = rt
            .repo(key)
            .and_then(|s| s.conflict())
            .is_some_and(|c| !c.is_loading() && c.file().is_some());
        loaded && status(rt, key).ready
    });
}

/// The resolver's file: its text and its blocks' `(start, end)` lines.
fn resolver(rt: &Runtime, key: &Path) -> (String, Vec<(usize, usize)>) {
    let file = rt
        .repo(key)
        .and_then(|s| s.conflict())
        .and_then(|c| c.file())
        .expect("a conflicted file");
    let text = String::from_utf8_lossy(&file.content).replace("\r\n", "\n");
    (text, file.blocks.iter().map(|b| (b.start, b.end)).collect())
}

#[test]
fn the_resolver_edits_lines_outside_blocks_and_chosen_ones() {
    let repo = TestRepo::init();
    repo.commit("f.txt", &numbered(&[]), "base");
    repo.branch("other");
    repo.commit(
        "f.txt",
        &numbered(&[(2, "ours 2"), (15, "ours 15")]),
        "ours",
    );
    repo.checkout("other");
    repo.commit(
        "f.txt",
        &numbered(&[(2, "theirs 2"), (15, "theirs 15")]),
        "theirs",
    );
    repo.checkout("main");
    repo.try_git(&["merge", "--no-edit", "other"])
        .expect_err("merge should conflict");
    let (mut rt, key) = open(&repo);
    edit_conflict(&mut rt, &key, "f.txt");
    let (text, blocks) = resolver(&rt, &key);
    assert_eq!(blocks.len(), 2, "{text}");
    let (first, second) = (blocks[0], blocks[1]);

    // A line between the blocks takes typing; the resolver shows it at once.
    let between = first.1 + 2;
    assert!(rt.edit_draft(&key, typed("X", (between, 0))).is_some());
    assert!(status(&rt, &key).dirty);
    let (text, now) = resolver(&rt, &key);
    assert_eq!(now, blocks);
    assert!(text.contains("\nXl"), "{text}");

    // Nothing touches a block: inside it, joining onto a marker, or moving
    // a line over one.
    let refused = [
        typed("Y", (first.0 + 1, 0)),
        DraftOp::Delete {
            caret: (first.1 + 1, 0),
            forward: false,
            word: false,
        },
        DraftOp::Delete {
            caret: (first.0 - 1, 2),
            forward: true,
            word: true,
        },
        DraftOp::MoveLines {
            first: second.0 - 1,
            last: second.0 - 1,
            up: false,
            caret: (second.0 - 1, 0),
        },
        DraftOp::Replace {
            from: (first.0 - 1, 0),
            to: (first.1 + 1, 0),
            text: String::new(),
            kind: EditKind::Delete,
        },
    ];
    for op in refused {
        assert_eq!(rt.edit_draft(&key, op.clone()), None, "{op:?}");
    }
    assert_eq!(resolver(&rt, &key), (text.clone(), blocks.clone()));

    // Saved, the resolver reads the file again: the same blocks.
    save(&mut rt, &key);
    assert!(!status(&rt, &key).dirty);
    let on_disk = fs::read_to_string(repo.path().join("f.txt"))
        .expect("test fixture")
        .replace("\r\n", "\n");
    assert_eq!(on_disk, text);
    assert_eq!(resolver(&rt, &key).1, blocks);

    // A block choice: the draft follows it, and the chosen line is an
    // ordinary line now.
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("f.txt"), 0, BlockChoice::Theirs)
    });
    let (text, blocks) = resolver(&rt, &key);
    assert_eq!(blocks.len(), 1);
    assert!(!status(&rt, &key).dirty);
    assert!(text.contains("\ntheirs 2\n"), "{text}");
    assert!(rt.edit_draft(&key, typed("!", (first.0, 8))).is_some());
    let (text, _) = resolver(&rt, &key);
    assert!(text.contains("\ntheirs 2!\n"), "{text}");

    // Unsaved edits refuse a choice (the UI saves them first); Discard
    // brings the file back.
    assert_eq!(
        rt.resolve_block(&key, Path::new("f.txt"), 0, BlockChoice::Ours),
        None
    );
    rt.discard_draft(&key);
    poll_until(&mut rt, |rt, _| {
        status(rt, &key).ready && !status(rt, &key).dirty
    });
    assert!(resolver(&rt, &key).0.contains("\ntheirs 2\n"));

    // The last choice stages the file; its diff then edits as any other.
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("f.txt"), 0, BlockChoice::Ours)
    });
    let state = rt.repo(&key).expect("repo");
    assert!(state.conflict().is_none());
    assert!(state.is_resolved(Path::new("f.txt")));
}

#[test]
fn a_resolver_read_a_save_overtakes_is_read_again() {
    let repo = TestRepo::init();
    repo.commit("f.txt", &numbered(&[]), "base");
    repo.branch("other");
    repo.commit("f.txt", &numbered(&[(2, "ours 2")]), "ours");
    repo.checkout("other");
    repo.commit("f.txt", &numbered(&[(2, "theirs 2")]), "theirs");
    repo.checkout("main");
    repo.try_git(&["merge", "--no-edit", "other"])
        .expect_err("merge should conflict");
    let (mut rt, key) = open(&repo);
    edit_conflict(&mut rt, &key, "f.txt");
    let between = resolver(&rt, &key).1[0].1 + 2;
    let on_disk = || {
        fs::read_to_string(repo.path().join("f.txt"))
            .expect("test fixture")
            .replace("\r\n", "\n")
    };

    // Each round the status refresh has the resolver read its file again,
    // and typing is saved while that read runs: a read that ends after the
    // save holds the file from before it. It is read again rather than
    // shown: the resolver never loses the saved typing (a block choice made
    // then would work from the old text and be refused as stale).
    for round in 1..=20 {
        let typing = "X".repeat(round);
        assert!(rt.edit_draft(&key, typed("X", (between, 0))).is_some());
        rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
        // Saved once the read is asked for, a little later each round so
        // some saves run beside the read (a read too quick to catch just
        // makes a round without the race).
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            rt.poll();
            let reading = rt
                .repo(&key)
                .and_then(|s| s.conflict())
                .is_some_and(|c| c.is_loading());
            if reading {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(5 * (round as u64 % 5)));
        assert!(rt.save_draft(&key, false).is_some());
        poll_until(&mut rt, |rt, _| {
            // Between a read and the one after it there may be no file.
            let shown = rt
                .repo(&key)
                .and_then(|s| s.conflict())
                .and_then(|c| c.file())
                .map(|f| String::from_utf8_lossy(&f.content).replace("\r\n", "\n"));
            if let Some(shown) = shown {
                assert!(shown.contains(&typing), "round {round}: {shown}");
            }
            let read = rt
                .repo(&key)
                .and_then(|s| s.conflict())
                .is_some_and(|c| !c.is_loading() && c.file().is_some());
            read && !status(rt, &key).saving && rt.pending_jobs() == 0
        });
        let text = on_disk();
        assert!(text.contains(&typing), "round {round}: {text}");
        assert_eq!(resolver(&rt, &key).0, text, "round {round}");
        assert!(!status(&rt, &key).dirty, "round {round}");
    }

    // A block choice then works from the saved text.
    ok(&mut rt, &key, |rt| {
        rt.resolve_block(&key, Path::new("f.txt"), 0, BlockChoice::Theirs)
    });
    let text = on_disk();
    assert!(
        text.contains("\ntheirs 2\n") && text.contains(&"X".repeat(20)),
        "{text}"
    );
}
