//! The marks beside the Files view's text: what the working copy's file
//! changed since the last commit, one change open at a time, and Discard.

use crate::support;

use std::path::Path;

use gitbello_core::diff::LayoutRow;
use gitbello_core::draft::EditKind;
use gitbello_core::files_view::changes::{ChangeKind, NoMarks};
use gitbello_core::runtime::{DiffSlot, DraftOp, FilesView, Runtime};
use support::rt::{open, poll_until, settle, succeed};
use support::TestRepo;

const FILES: DiffSlot = DiffSlot::Files;

fn typed(text: &str, from: (usize, usize), to: (usize, usize)) -> DraftOp {
    DraftOp::Replace {
        from,
        to,
        text: text.to_owned(),
        kind: EditKind::Type,
    }
}

fn view<'a>(rt: &'a Runtime, key: &Path) -> &'a FilesView {
    rt.repo(key).expect("open").files_view().expect("shown")
}

fn wait(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        let state = rt.repo(key).expect("open");
        view(rt, key).is_settled() && !state.draft_status_in(FILES).loading
    });
}

fn show(rt: &mut Runtime, key: &Path, path: &str) {
    rt.open_in_files(key, path, true);
    wait(rt, key);
}

fn begin(rt: &mut Runtime, key: &Path) {
    assert!(rt.begin_draft(key, FILES));
    poll_until(rt, |rt, _| {
        rt.repo(key).expect("open").draft_status_in(FILES).ready
    });
}

/// The rows shown: a line with its mark (`+` added, `~` changed, `^` lines
/// removed above it, `_` below it), the open change's bar (`=`) and its old
/// lines (`-`).
fn rows(rt: &Runtime, key: &Path) -> String {
    let state = view(rt, key).file().expect("a file");
    let changes = state.changes();
    let text = state.old_file().expect("its text");
    let layout = state.layout();
    let show = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim_end().to_owned();
    let rows = layout.rows(false, 0, usize::MAX).map(|row| match row {
        LayoutRow::Hidden { new, .. } => {
            let marks = changes.map(|c| c.marks(new as usize - 1));
            let marks = marks.unwrap_or_default();
            let within = marks.within.and_then(|at| changes?.kind(at));
            let sign = match within {
                Some(ChangeKind::Added) => "+",
                Some(_) => "~",
                None => "",
            };
            let above = if marks.above.is_some() { "^" } else { "" };
            let below = if marks.below.is_some() { "_" } else { "" };
            format!(
                "{above}{sign}{}{below}",
                show(text.line(new).expect("a line"))
            )
        }
        LayoutRow::ChangeBar => "=".to_owned(),
        LayoutRow::OldLine(old) => format!("-{}", show(changes.expect("open").old_line(old))),
        LayoutRow::Blank => "<blank>".to_owned(),
        row => format!("{row:?}"),
    });
    rows.collect::<Vec<_>>().join("|")
}

fn no_marks(rt: &Runtime, key: &Path) -> Option<NoMarks> {
    assert!(view(rt, key).changes().is_none(), "{}", rows(rt, key));
    view(rt, key).no_marks()
}

/// The marks of files changed on disk, renamed, with other line endings,
/// typed in, saved and committed; none where nothing compares.
#[test]
fn marks_say_what_changed_since_the_last_commit() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\ntwo\nthree\nfour\nfive\nsix\n");
    repo.write("clean.rs", "/* a\nb */\nfn c() {}\n");
    repo.write("old name.txt", "one\ntwo\nthree\nfour\nfive\n");
    repo.write("crlf.txt", "one\ntwo\nthree\n");
    repo.write("pack.dat", "one\ntwo\n");
    repo.write("mine.txt", "one\ntwo\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.write("a.txt", "one\nTWO\nthree\nnew\nfour\nsix\n");
    repo.git(&["mv", "old name.txt", "new name.txt"]);
    repo.write("new name.txt", "one\ntwo\nthree\nfour\nFIVE\n");
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write("crlf.txt", "one\r\n2\r\nthree\r\n");
    repo.write(".gitattributes", "*.dat filter=pack\n");
    repo.write("pack.dat", "one\n2\n");
    repo.git(&["update-index", "--skip-worktree", "mine.txt"]);
    repo.write("mine.txt", "one\n2\n");
    repo.write("new.txt", "new\n");
    repo.write(".git/info/exclude", "*.log\n");
    repo.write("build.log", "line\n");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);

    show(&mut rt, &key, "a.txt");
    assert_eq!(rows(&rt, &key), "one|~TWO|three|+new|four|^six");
    show(&mut rt, &key, "new name.txt");
    assert_eq!(rows(&rt, &key), "one|two|three|four|~FIVE");
    show(&mut rt, &key, "crlf.txt");
    assert_eq!(rows(&rt, &key), "one|~2|three");
    for (path, why) in [
        ("new.txt", NoMarks::New),
        (".gitattributes", NoMarks::New),
        ("pack.dat", NoMarks::Incomparable),
        ("build.log", NoMarks::Incomparable),
        // Its edits are hidden.
        ("mine.txt", NoMarks::Incomparable),
    ] {
        show(&mut rt, &key, path);
        assert_eq!(no_marks(&rt, &key), Some(why), "{path}");
    }

    // Another version has none; going back shows them again.
    show(&mut rt, &key, "a.txt");
    rt.set_files_version(&key, "main");
    wait(&mut rt, &key);
    assert_eq!(no_marks(&rt, &key), None);
    rt.set_files_version(&key, "");
    wait(&mut rt, &key);
    assert_eq!(rows(&rt, &key), "one|~TWO|three|+new|four|^six");

    // A file without changes: from the first key on, without reading
    // anything; its save keeps them, and so does the read after it.
    show(&mut rt, &key, "clean.rs");
    assert!(view(&rt, &key).changes().is_none());
    assert_eq!(view(&rt, &key).no_marks(), None);
    begin(&mut rt, &key);
    rt.edit_draft(&key, typed("x", (2, 0), (2, 0)));
    assert_eq!(rows(&rt, &key), "/* a|b */|~xfn c() {}");
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    assert_eq!(rows(&rt, &key), "/* a|b */|~xfn c() {}");
    settle(&mut rt, &key);
    wait(&mut rt, &key);
    let read = |rt: &Runtime| view(rt, &key).changes().is_some_and(|c| c.base().read);
    poll_until(&mut rt, |rt, _| read(rt));
    assert_eq!(rows(&rt, &key), "/* a|b */|~xfn c() {}");
    // Its old lines are coloured as what they were: line 2 in a comment.
    rt.open_file_change(&key, Some(0));
    let changes = view(&rt, &key).changes().expect("marks");
    assert!(!changes.old_state(2).is_start() && changes.old_state(3).is_start());

    // Committed, with one more line typed meanwhile: that alone is marked.
    rt.edit_draft(&key, typed("y\n", (0, 0), (0, 0)));
    assert_eq!(rows(&rt, &key), "+y|/* a|b */|=|-fn c() {}|~xfn c() {}");
    repo.git(&["commit", "--quiet", "-m", "clean", "clean.rs"]);
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    poll_until(&mut rt, |rt, _| rows(rt, &key) == "+y|/* a|b */|xfn c() {}");
    assert!(!view(&rt, &key).is_reading_commit());
}

/// A change opens with its old lines above it, follows the typing, moves
/// along with F7 and closes with its tab; Discard is one undo step.
#[test]
fn a_change_opens_and_is_taken_back() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\ntwo\nthree\nfour\nfive\n");
    repo.write("b.txt", "bee\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.write("a.txt", "one\nTWO\nTHREE\nfour\n");
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);
    show(&mut rt, &key, "a.txt");
    assert_eq!(rows(&rt, &key), "one|~TWO|~THREE|four_");

    assert!(rt.open_file_change(&key, Some(0)));
    assert!(!rt.open_file_change(&key, Some(0)));
    assert_eq!(rows(&rt, &key), "one|=|-two|-three|~TWO|~THREE|four_");
    assert_eq!(rt.step_file_change(&key, Some(1), true), Some(1));
    assert_eq!(rows(&rt, &key), "one|~TWO|~THREE|four_|=|-five");
    assert_eq!(rt.step_file_change(&key, Some(3), true), Some(0));

    // Discard without a caret in the text yet: it waits for the text.
    assert_eq!(rt.put_back_file_change(&key, 1, (0, 0)), None);
    poll_until(&mut rt, |rt, _| {
        rows(rt, &key) == "one|=|-two|-three|~TWO|~THREE|four|five"
    });
    let caret = rt.repo(&key).expect("open").draft_status_in(FILES).caret;
    assert_eq!(caret, Some((4, 0)));

    // Typing splits the open change: the part typed at stays open.
    rt.edit_draft(&key, typed("three", (2, 0), (2, 5)));
    assert_eq!(rows(&rt, &key), "one|=|-two|~TWO|three|four|five");
    rt.edit_draft(&key, typed("two", (1, 0), (1, 3)));
    assert_eq!(rows(&rt, &key), "one|two|three|four|five");
    // Taken back: the marks are there again, none open.
    rt.edit_draft(&key, DraftOp::Undo);
    rt.edit_draft(&key, DraftOp::Undo);
    assert_eq!(rows(&rt, &key), "one|~TWO|~THREE|four|five");

    // Discard, and one step takes it back.
    rt.open_file_change(&key, Some(0));
    let caret = rt.put_back_file_change(&key, 0, (4, 2));
    assert_eq!(caret, Some((1, 0)));
    assert_eq!(rows(&rt, &key), "one|two|three|four|five");
    assert_eq!(rt.edit_draft(&key, DraftOp::Undo), Some((4, 2)));
    assert_eq!(rows(&rt, &key), "one|~TWO|~THREE|four|five");

    // Another tab closes it; so does every line going.
    rt.open_file_change(&key, Some(0));
    show(&mut rt, &key, "b.txt");
    show(&mut rt, &key, "a.txt");
    assert_eq!(rows(&rt, &key), "one|~TWO|~THREE|four|five");
    begin(&mut rt, &key);
    rt.edit_draft(&key, typed("", (0, 0), (5, 0)));
    assert_eq!(rows(&rt, &key), "<blank>");
    rt.open_file_change(&key, Some(0));
    let all = "=|-one|-two|-three|-four|-five|<blank>";
    assert_eq!(rows(&rt, &key), all);
    rt.put_back_file_change(&key, 0, (0, 0));
    assert_eq!(rows(&rt, &key), "one|two|three|four|five");
}

/// A conflicted file has no marks; in its merge, what the other branch
/// brought in is marked.
#[test]
fn a_merge_marks_what_it_brought_in() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\ntwo\nthree\n");
    repo.write("b.txt", "one\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.git(&["checkout", "--quiet", "-b", "topic"]);
    repo.write("a.txt", "one\ntwo\nTOPIC\n");
    repo.write("b.txt", "one\nmore\n");
    repo.git(&["commit", "--quiet", "-am", "topic"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("a.txt", "one\ntwo\nMAIN\n");
    repo.git(&["commit", "--quiet", "-am", "main"]);
    let _ = repo.try_git(&["merge", "topic"]);
    let (mut rt, key) = open(&repo);
    rt.set_files_visible(&key, true);
    show(&mut rt, &key, "a.txt");
    assert_eq!(no_marks(&rt, &key), Some(NoMarks::Conflicted));
    show(&mut rt, &key, "b.txt");
    assert_eq!(rows(&rt, &key), "one|+more");
}
