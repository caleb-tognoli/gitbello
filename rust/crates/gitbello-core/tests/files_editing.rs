//! Typing in the Files view's file: a view of the same draft the other views
//! of that file show, kept through tabs, versions and a deleted file.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::changes::change_code;
use gitbello_core::diff::find::FindQuery;
use gitbello_core::diff::LineKind;
use gitbello_core::draft::EditKind;
use gitbello_core::files_view::open_file::{OpenKind, ReadOnly};
use gitbello_core::runtime::{
    DiffSlot, DraftOp, DraftStatus, FilesView, Runtime, RuntimeEvent, StreamHost,
};
use gitbello_core::search::{PreviewLoad, SearchQuery};
use support::rt::{open, poll_until, settle, succeed};
use support::TestRepo;

const CHANGES: DiffSlot = DiffSlot::Changes;
const FILES: DiffSlot = DiffSlot::Files;

fn typed(text: &str, at: (usize, usize)) -> DraftOp {
    DraftOp::Replace {
        from: at,
        to: at,
        text: text.to_owned(),
        kind: EditKind::Type,
    }
}

fn status(rt: &Runtime, key: &Path, slot: DiffSlot) -> DraftStatus {
    rt.repo(key)
        .map(|s| s.draft_status_in(slot))
        .unwrap_or_default()
}

fn view<'a>(rt: &'a Runtime, key: &Path) -> &'a FilesView {
    rt.repo(key).expect("open").files_view().expect("shown")
}

fn wait(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        view(rt, key).is_settled() && !status(rt, key, FILES).loading
    });
}

fn open_file(rt: &mut Runtime, key: &Path, path: &str, keep: bool) {
    rt.open_in_files(key, path, keep);
    wait(rt, key);
}

/// Opens `path` in Files with its draft ready to type in.
fn begin(rt: &mut Runtime, key: &Path, path: &str, keep: bool) {
    open_file(rt, key, path, keep);
    assert!(rt.begin_draft(key, FILES), "{path}");
    poll_until(rt, |rt, _| status(rt, key, FILES).ready);
}

/// The current tab's file, its lines joined; its kind when it is no text.
fn file(rt: &Runtime, key: &Path) -> String {
    let files = view(rt, key);
    let state = files.file().expect("a file");
    if files.file_kind() != Some(&OpenKind::Text) {
        return format!("<{}>", files.file_kind().map_or("", OpenKind::id));
    }
    let old = state.old_file().expect("its text");
    let lines = (1..=old.line_count()).filter_map(|n| old.line(n));
    let lines: Vec<_> = lines.map(String::from_utf8_lossy).collect();
    // An empty file has its line 1 to type in.
    assert_eq!(state.layout().row_count(false), lines.len().max(1));
    lines.join("|")
}

/// The lines `slot`'s diff shows, each with its sign.
fn diff(rt: &Runtime, key: &Path, slot: DiffSlot) -> Vec<String> {
    let state = rt.repo(key).and_then(|s| s.diff_in(slot));
    let Some(diff) = state.and_then(|d| d.diff()) else {
        return Vec::new();
    };
    diff.lines(0, diff.line_count())
        .filter_map(|l| {
            let sign = match l.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                LineKind::Context => ' ',
                _ => return None,
            };
            Some(format!("{sign}{}", String::from_utf8_lossy(l.text)))
        })
        .collect()
}

fn select(rt: &mut Runtime, key: &Path, path: &str) {
    rt.select_change(key, Path::new(path), false);
    poll_until(rt, |rt, _| {
        let s = status(rt, key, CHANGES);
        s.ready && s.path == Path::new(path)
    });
}

/// The rows of the Changes list, those only unsaved edits list with a `*`.
fn listed(rt: &Runtime, key: &Path) -> Vec<String> {
    let state = rt.repo(key).expect("repo");
    let status = state.changes_status().expect("a status");
    let rows = state.changes().indices().iter();
    rows.map(|&i| {
        let change = &status.changes[i];
        let mark = if state.is_unsaved_only(&change.path) {
            "*"
        } else {
            ""
        };
        format!("{}{mark} {}", change_code(change), change.path.display())
    })
    .collect()
}

fn on_disk(repo: &TestRepo, path: &str) -> String {
    let text = std::fs::read_to_string(repo.path().join(path)).expect(path);
    text.replace("\r\n", "\n")
}

fn preview_tabs(rt: &Runtime, key: &Path) -> Vec<String> {
    let tabs = view(rt, key).tabs().all().iter();
    tabs.filter(|t| t.preview).map(|t| t.path.clone()).collect()
}

fn search(rt: &mut Runtime, key: &Path, text: &str, path: &str) {
    let query = SearchQuery {
        text: text.to_owned(),
        ..SearchQuery::default()
    };
    rt.search_repo(key, query);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| p.path() == Path::new(path) && p.load() == PreviewLoad::Text)
    });
}

/// Typing in Files reaches Changes and Search, and theirs Files; the caret
/// alone leaves the preview tab, the first edit keeps it; the text stays
/// through other tabs and versions, saves, comes back with the save's undo
/// and goes with Discard.
#[test]
fn a_file_typed_in_files_is_the_same_everywhere() {
    let repo = TestRepo::init();
    repo.write("a.rs", "fn one() {}\nfn two() {}\n");
    repo.write("b.txt", "bee\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.write("b.txt", "bee\nbuzz\n");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);

    // A click's caret alone changes nothing.
    begin(&mut rt, &key, "a.rs", false);
    assert_eq!(preview_tabs(&rt, &key), ["a.rs"]);
    assert_eq!(listed(&rt, &key), ["M b.txt"]);
    rt.edit_draft(&key, typed("// ", (0, 0))).expect("typed");
    assert!(preview_tabs(&rt, &key).is_empty(), "the tab stays");
    assert_eq!(file(&rt, &key), "// fn one() {}|fn two() {}");
    poll_until(&mut rt, |rt, _| listed(rt, &key) == ["M* a.rs", "M b.txt"]);
    // Its colours follow the text: line 2 is in a comment now.
    rt.edit_draft(&key, typed("/* ", (0, 0))).expect("typed");
    poll_until(&mut rt, |rt, _| {
        let shown = view(rt, &key).file();
        shown.is_some_and(|f| !f.state_before(false, Some(2), Some(2)).is_start())
    });
    rt.edit_draft(&key, DraftOp::Undo).expect("undone");
    assert_eq!(file(&rt, &key), "// fn one() {}|fn two() {}");

    // Changes shows it and types in it too, and Search's preview.
    select(&mut rt, &key, "a.rs");
    assert!(diff(&rt, &key, CHANGES).contains(&"+// fn one() {}".to_owned()));
    rt.edit_draft_in(&key, CHANGES, typed("pub ", (1, 0)))
        .expect("typed");
    assert_eq!(file(&rt, &key), "// fn one() {}|pub fn two() {}");
    search(&mut rt, &key, "two", "a.rs");
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    poll_until(&mut rt, |rt, _| status(rt, &key, DiffSlot::Search).ready);
    rt.edit_draft(&key, typed("!", (1, 15))).expect("typed");
    let whole = "// fn one() {}|pub fn two() {}!";
    assert_eq!(file(&rt, &key), whole);

    // Another tab, the last commit's version, and back: nothing is lost,
    // and the version shows its own text, which takes no typing.
    begin(&mut rt, &key, "b.txt", true);
    rt.edit_draft(&key, typed("?", (0, 3))).expect("typed");
    open_file(&mut rt, &key, "a.rs", true);
    assert_eq!(file(&rt, &key), whole);
    rt.set_files_version(&key, "main");
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), "fn one() {}|fn two() {}");
    assert!(!rt.begin_draft(&key, FILES));
    assert!(view(&rt, &key).file_read_only().is_none());
    rt.set_files_version(&key, "");
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), whole);
    assert!(status(&rt, &key, FILES).dirty);

    // Closing the tab and the view keep it: only the UI's question drops it.
    let tab = view(&rt, &key).tabs().current().expect("a tab").id;
    rt.close_files_tab(&key, tab);
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), "bee?|buzz");
    rt.set_files_visible(&key, false);
    select(&mut rt, &key, "a.rs");
    rt.edit_draft_in(&key, CHANGES, typed("\n", (0, 0)))
        .expect("typed");
    rt.set_files_visible(&key, true);
    begin(&mut rt, &key, "a.rs", true);
    assert_eq!(file(&rt, &key), format!("|{whole}"));
    rt.edit_draft(&key, DraftOp::Undo).expect("undone");
    assert_eq!(file(&rt, &key), whole);

    // Saved from Files, taken back, and discarded.
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(on_disk(&repo, "a.rs"), "// fn one() {}\npub fn two() {}!\n");
    assert!(!status(&rt, &key, FILES).dirty);
    assert_eq!(file(&rt, &key), whole);
    let job = rt.undo_save(&key);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(on_disk(&repo, "a.rs"), "fn one() {}\nfn two() {}\n");
    assert!(status(&rt, &key, FILES).dirty);
    assert_eq!(file(&rt, &key), whole);
    rt.discard_drafts(&key, &["a.rs".into()]);
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), "fn one() {}|fn two() {}");
    assert_eq!(listed(&rt, &key), ["M b.txt"]);
    // Typing goes on from the file.
    assert!(rt.begin_draft(&key, FILES));
    poll_until(&mut rt, |rt, _| status(rt, &key, FILES).ready);
    rt.edit_draft(&key, typed("x", (0, 0))).expect("typed");
    assert_eq!(file(&rt, &key), "xfn one() {}|fn two() {}");
}

/// A file changed or deleted on disk under unsaved edits shows them, with
/// the conflict; a save written meanwhile never brings back older text.
#[test]
fn files_shows_the_unsaved_text_whatever_happens_on_disk() {
    let repo = TestRepo::init();
    for name in ["a.txt", "b.txt"] {
        repo.write(name, "one\ntwo\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.write("new.txt", "new\n");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);

    // Clean: it follows the disk, the undo history too.
    begin(&mut rt, &key, "a.txt", true);
    repo.write("a.txt", "outside\n");
    poll_until(&mut rt, |rt, _| file(rt, &key) == "outside");
    rt.edit_draft(&key, typed("!", (0, 7))).expect("typed");
    repo.write("a.txt", "again\n");
    poll_until(&mut rt, |rt, _| status(rt, &key, FILES).conflict);
    assert_eq!(file(&rt, &key), "outside!");
    // Reload takes the disk's, Overwrite writes over it.
    assert!(rt.reload_draft(&key));
    poll_until(&mut rt, |rt, _| {
        file(rt, &key) == "again" && !status(rt, &key, FILES).conflict
    });
    rt.edit_draft(&key, DraftOp::Undo).expect("undone");
    assert_eq!(file(&rt, &key), "outside!");

    // Deleted: the text, not a card, also after a version without it.
    begin(&mut rt, &key, "new.txt", true);
    rt.edit_draft(&key, typed("!", (0, 3))).expect("typed");
    std::fs::remove_file(repo.path().join("new.txt")).expect("remove");
    poll_until(&mut rt, |rt, _| status(rt, &key, FILES).conflict);
    assert_eq!(file(&rt, &key), "new!");
    rt.set_files_version(&key, "main");
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), "<missing>");
    rt.set_files_version(&key, "");
    wait(&mut rt, &key);
    assert_eq!(file(&rt, &key), "new!");
    assert!(rt.begin_draft(&key, FILES));
    rt.edit_draft(&key, typed("?", (0, 4))).expect("typed");
    // Overwrite makes the file again; without one, Discard leaves the card.
    let job = rt.save_draft(&key, true);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(on_disk(&repo, "new.txt"), "new!?\n");
    rt.edit_draft(&key, typed("x", (0, 0))).expect("typed");
    std::fs::remove_file(repo.path().join("new.txt")).expect("remove");
    poll_until(&mut rt, |rt, _| status(rt, &key, FILES).conflict);
    rt.discard_drafts(&key, &["new.txt".into()]);
    poll_until(&mut rt, |rt, _| file(rt, &key) == "<missing>");
    assert!(!rt.begin_draft(&key, FILES));

    // Clean and turned binary: its card, which takes no typing.
    begin(&mut rt, &key, "b.txt", true);
    std::fs::write(repo.path().join("b.txt"), b"a\0b").expect("write");
    poll_until(&mut rt, |rt, _| file(rt, &key) == "<binary>");
    assert!(!rt.repo(&key).is_some_and(|s| s.draft_editable_in(FILES)));
    assert!(!rt.begin_draft(&key, FILES));

    // Saves with refreshes between: a read that ends after a save holds the
    // file from before it, and is never shown.
    repo.write("b.txt", "one\ntwo\n");
    poll_until(&mut rt, |rt, _| file(rt, &key) == "one|two");
    begin(&mut rt, &key, "b.txt", true);
    for round in 1..=10usize {
        rt.edit_draft(&key, typed("x", (0, 0))).expect("typed");
        let expected = format!("{}one|two", "x".repeat(round));
        rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
        std::thread::sleep(std::time::Duration::from_millis(3 * (round as u64 % 4)));
        assert!(rt.save_draft(&key, false).is_some());
        poll_until(&mut rt, |rt, _| {
            assert_eq!(file(rt, &key), expected);
            let s = status(rt, &key, FILES);
            !s.dirty && !s.saving && rt.pending_jobs() == 0
        });
    }
}

/// A conflicted file is typed in whole, its markers included: the resolver
/// draws the blocks the text has, and saved without markers it is staged.
#[test]
fn a_conflicted_file_is_typed_in_with_its_markers() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "one\ntwo\nthree\n", "base");
    repo.branch("other");
    repo.commit("f.txt", "one\nours\nthree\n", "ours");
    repo.checkout("other");
    repo.commit("f.txt", "one\ntheirs\nthree\n", "theirs");
    repo.checkout("main");
    repo.try_git(&["merge", "--no-edit", "other"])
        .expect_err("a conflict");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);
    rt.select_change(&key, Path::new("f.txt"), false);
    poll_until(&mut rt, |rt, _| {
        let conflict = rt.repo(&key).and_then(|s| s.conflict());
        conflict.is_some_and(|c| c.file().is_some())
    });
    let blocks = |rt: &Runtime| {
        let conflict = rt.repo(&key).and_then(|s| s.conflict());
        conflict.and_then(|c| c.file()).map(|f| f.blocks.len())
    };
    assert_eq!(blocks(&rt), Some(1));
    begin(&mut rt, &key, "f.txt", true);
    let line = |rt: &Runtime, start: &str| {
        let text = file(rt, &key);
        let at = text.split('|').position(|l| l.starts_with(start));
        at.expect("the line")
    };

    // Inside a side: still one block, with the text typed.
    let ours = line(&rt, "ours");
    rt.edit_draft(&key, typed("!", (ours, 4))).expect("typed");
    assert_eq!(blocks(&rt), Some(1));
    // The opening marker goes: no block is left, whatever of it stays.
    let first = line(&rt, "<<<<<<<");
    let whole = DraftOp::DeleteLines {
        first,
        last: first,
        caret: (first, 0),
    };
    rt.edit_draft(&key, whole).expect("deleted");
    assert_eq!(blocks(&rt), Some(0));
    rt.edit_draft(&key, DraftOp::Undo).expect("undone");
    assert_eq!(blocks(&rt), Some(1));

    // Saved with its markers it stays conflicted.
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(blocks(&rt), Some(1));
    // Ours alone, and saved: resolved and staged.
    let (first, ours) = (line(&rt, "<<<<<<<"), line(&rt, "ours!"));
    let (from, to) = (line(&rt, "======="), line(&rt, ">>>>>>>"));
    for (first, last) in [(from, to), (first, ours - 1)] {
        let op = DraftOp::DeleteLines {
            first,
            last,
            caret: (first, 0),
        };
        rt.edit_draft(&key, op).expect("deleted");
    }
    assert_eq!(file(&rt, &key), "one|ours!|three");
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(repo.git(&["diff", "--name-only", "--diff-filter=U"]), "");
    assert_eq!(
        repo.git(&["show", ":f.txt"]).replace("\r\n", "\n"),
        "one\nours!\nthree"
    );
}

/// An empty file has a line 1 to type in: in Files and Search as it opens,
/// in Changes once asked for (`edit_empty_file`), its card before.
#[test]
fn an_empty_file_takes_the_first_line() {
    let repo = TestRepo::init();
    repo.write("committed.txt", "");
    repo.commit("a.txt", "a\n", "base");
    repo.write("empty.txt", "");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);
    begin(&mut rt, &key, "committed.txt", true);
    assert_eq!(file(&rt, &key), "");
    let rows = |rt: &Runtime, slot| {
        let diff = rt.repo(&key).and_then(|s| s.diff_in(slot)).expect("a diff");
        (
            diff.layout().row_count(false),
            diff.layout().row_count(true),
        )
    };
    let after = rt.edit_draft(&key, typed("a", (0, 0)));
    assert_eq!(after, Some((0, 1)));
    let after = rt.edit_draft(&key, typed("\n", (0, 1)));
    assert_eq!(after, Some((1, 0)));
    rt.edit_draft(&key, typed("b", (1, 0))).expect("typed");
    assert_eq!(file(&rt, &key), "a|b");
    while status(&rt, &key, FILES).can_undo {
        rt.edit_draft(&key, DraftOp::Undo);
    }
    assert_eq!(file(&rt, &key), "");
    assert!(!status(&rt, &key, FILES).dirty);
    // Another version's has nothing to type in.
    rt.set_files_version(&key, "main");
    wait(&mut rt, &key);
    assert_eq!(rows(&rt, FILES), (0, 0));

    // Changes: its card, then line 1, and typing in it.
    rt.select_change(&key, Path::new("empty.txt"), false);
    poll_until(&mut rt, |rt, _| {
        let diff = rt.repo(&key).and_then(|s| s.diff());
        diff.is_some_and(|d| !d.is_loading() && d.diff().is_some())
    });
    assert_eq!(rows(&rt, CHANGES), (0, 0));
    assert!(rt.edit_empty_file(&key, CHANGES));
    poll_until(&mut rt, |rt, _| rows(rt, CHANGES) == (1, 1));
    rt.edit_draft(&key, typed("x", (0, 0))).expect("typed");
    assert_eq!(diff(&rt, &key, CHANGES), ["+x"]);
    rt.edit_draft(&key, DraftOp::Undo).expect("undone");
    assert_eq!(rows(&rt, CHANGES), (1, 1));
    // The card again after another file.
    select(&mut rt, &key, "empty.txt");
    rt.set_stream(&key, StreamHost::Changes, true);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.stream_entry_count(StreamHost::Changes) > 0)
    });
    rt.set_stream_window(&key, StreamHost::Changes, 0..1);
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    let card = DiffSlot::Stream(StreamHost::Changes, 0);
    assert_eq!(rows(&rt, card), (0, 0));
    assert!(rt.edit_empty_file(&key, card));
    poll_until(&mut rt, |rt, _| rows(rt, card) == (1, 1));
    rt.set_stream(&key, StreamHost::Changes, false);

    // A file emptied by typing keeps a line for the caret under the removed
    // ones.
    repo.write("a.txt", "b\n");
    settle(&mut rt, &key);
    select(&mut rt, &key, "a.txt");
    let all = DraftOp::Replace {
        from: (0, 0),
        to: (0, 1),
        text: String::new(),
        kind: EditKind::Delete,
    };
    rt.edit_draft_in(&key, CHANGES, all).expect("emptied");
    assert!(rows(&rt, CHANGES).0 >= 2, "{:?}", diff(&rt, &key, CHANGES));

    // Search shows it by its name.
    rt.search_repo(
        &key,
        SearchQuery {
            text: "empty.txt".into(),
            names: true,
            ..SearchQuery::default()
        },
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| p.load() == PreviewLoad::Text)
    });
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    poll_until(&mut rt, |rt, _| status(rt, &key, DiffSlot::Search).ready);
    rt.edit_draft(&key, typed("s", (0, 0))).expect("typed");
}

/// What of the working copy can't be typed in says why; other versions and
/// what is no text don't.
#[test]
fn what_cannot_be_typed_in_says_why() {
    let repo = TestRepo::init();
    let bytes = |path: &str, bytes: &[u8]| {
        std::fs::write(repo.path().join(path), bytes).expect("write");
    };
    bytes("large.txt", &b"line\n".repeat(850_000));
    bytes("utf16.txt", b"\xFF\xFEh\0i\0\n\0");
    bytes("latin.txt", b"caf\xE9\n");
    bytes("data.bin", b"a\0b");
    repo.commit("a.txt", "a\n", "base");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);
    for (path, reason) in [
        ("a.txt", None),
        ("large.txt", Some(ReadOnly::TooLarge)),
        ("utf16.txt", Some(ReadOnly::Utf16)),
        ("latin.txt", Some(ReadOnly::NotUtf8)),
        ("data.bin", None),
    ] {
        rt.set_files_version(&key, "");
        open_file(&mut rt, &key, path, false);
        assert_eq!(view(&rt, &key).file_read_only(), reason, "{path}");
        assert_eq!(rt.begin_draft(&key, FILES), path == "a.txt", "{path}");
        rt.set_files_version(&key, "main");
        wait(&mut rt, &key);
        assert_eq!(view(&rt, &key).file_read_only(), None, "{path}");
        assert!(!rt.begin_draft(&key, FILES), "{path}");
    }
}

/// The Markdown preview is of the unsaved text, in Files and in Changes.
#[test]
fn the_markdown_preview_shows_unsaved_text() {
    let repo = TestRepo::init();
    repo.commit("doc.md", "# Title\n\nfirst\n\nlast\n", "base");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);
    begin(&mut rt, &key, "doc.md", true);
    rt.edit_draft(&key, typed(" typed", (2, 5))).expect("typed");
    let shows = |rt: &Runtime, slot: DiffSlot| {
        let state = rt.repo(&key).and_then(|s| s.diff_in(slot));
        let blocks = state.and_then(|d| d.markdown());
        blocks.is_some_and(|m| {
            m.blocks
                .iter()
                .any(|b| format!("{:?}", b.block).contains("typed"))
        })
    };
    poll_until(&mut rt, |rt, _| shows(rt, FILES));
    select(&mut rt, &key, "doc.md");
    poll_until(&mut rt, |rt, _| shows(rt, CHANGES));
    let state = rt.repo(&key).and_then(|s| s.diff()).expect("a diff");
    assert_eq!(state.markdown().expect("a preview").changes().len(), 1);
    // A refresh meanwhile leaves it.
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    settle(&mut rt, &key);
    assert!(shows(&rt, CHANGES) && shows(&rt, FILES));
    rt.discard_drafts(&key, &[PathBuf::from("doc.md")]);
    poll_until(&mut rt, |rt, _| !shows(rt, FILES));
}

/// Replace in Files' file replaces in the draft, and says so once.
#[test]
fn replace_all_works_in_files() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "one\ntwo one\n", "base");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);
    begin(&mut rt, &key, "a.txt", false);
    let query = FindQuery::new("one", false, false).expect("a query");
    let op = DraftOp::ReplaceFound {
        query,
        template: "1".into(),
        at: None,
        caret: (0, 0),
    };
    rt.edit_draft(&key, op).expect("replaced");
    assert_eq!(file(&rt, &key), "1|two 1");
    let events = rt.poll();
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::FilesViewChanged { .. })));
    assert!(preview_tabs(&rt, &key).is_empty());
}
