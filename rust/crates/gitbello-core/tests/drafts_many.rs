//! Several files with unsaved edits at once: each path has one draft that
//! every view of it shows, kept when no view does.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::changes::{ChangeFilter, PickState};
use gitbello_core::diff::find::FindQuery;
use gitbello_core::diff::DiffKind;
use gitbello_core::draft::{DraftError, EditKind};
use gitbello_core::runtime::{DiffSlot, DraftOp, DraftStatus, Runtime, RuntimeEvent, StreamHost};
use gitbello_core::search::{PathFilter, PreviewLoad, SearchQuery};
use support::rt::{open, poll_until, settle, succeed};
use support::TestRepo;

const CHANGES: DiffSlot = DiffSlot::Changes;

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

/// The unsaved text of `path`.
fn text(rt: &Runtime, key: &Path, path: &str) -> Option<String> {
    let draft = rt.repo(key)?.draft_of(Path::new(path))?;
    Some(String::from_utf8_lossy(&draft.file_bytes()).into_owned())
}

/// The lines `slot`'s diff shows, each with its sign.
fn shown(rt: &Runtime, key: &Path, slot: DiffSlot) -> Vec<String> {
    use gitbello_core::diff::LineKind;
    let Some(diff) = rt
        .repo(key)
        .and_then(|s| s.diff_in(slot))
        .and_then(|d| d.diff())
    else {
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

/// Selects `path` in Changes and types in it.
fn edit(rt: &mut Runtime, key: &Path, path: &str, op: DraftOp) {
    rt.select_change(key, Path::new(path), false);
    poll_until(rt, |rt, _| {
        let s = status(rt, key, CHANGES);
        s.ready && s.path == Path::new(path)
    });
    assert!(rt.edit_draft_in(key, CHANGES, op).is_some(), "{path}");
}

fn card(rt: &Runtime, key: &Path, path: &str) -> DiffSlot {
    let list = rt
        .repo(key)
        .and_then(|s| s.stream_list(StreamHost::Changes))
        .expect("the cards");
    let at = list
        .files()
        .iter()
        .position(|f| f.path == Path::new(path))
        .expect("a card");
    DiffSlot::Stream(StreamHost::Changes, u32::try_from(at).expect("few cards"))
}

/// Turns All files mode on and loads every card.
fn cards(rt: &mut Runtime, key: &Path) {
    rt.set_stream(key, StreamHost::Changes, true);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .is_some_and(|s| s.stream_entry_count(StreamHost::Changes) > 0)
    });
    let count = rt
        .repo(key)
        .map_or(0, |s| s.stream_entry_count(StreamHost::Changes));
    rt.set_stream_window(key, StreamHost::Changes, 0..count);
    poll_until(rt, |rt, _| rt.pending_jobs() == 0);
}

/// Searches `text` and waits for the preview of `path`.
fn preview(rt: &mut Runtime, key: &Path, text: &str, path: &str) {
    rt.search_repo(
        key,
        SearchQuery {
            text: text.to_owned(),
            ..SearchQuery::default()
        },
    );
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| p.path() == Path::new(path) && p.load() == PreviewLoad::Text)
    });
}

#[test]
fn two_files_hold_unsaved_text_and_every_view_shows_it() {
    let repo = TestRepo::init();
    repo.write("a.txt", "one\ntwo\n");
    repo.write("b.txt", "bee\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.write("a.txt", "one\ntwo\nthree\n");
    repo.write("b.txt", "bee\nbuzz\n");
    let (mut rt, key) = open(&repo);

    // Leaving a file keeps its text; another takes typing beside it.
    edit(&mut rt, &key, "a.txt", typed("!", (0, 3)));
    edit(&mut rt, &key, "b.txt", typed("?", (0, 3)));
    assert_eq!(
        text(&rt, &key, "a.txt").as_deref(),
        Some("one!\ntwo\nthree\n")
    );
    assert_eq!(text(&rt, &key, "b.txt").as_deref(), Some("bee?\nbuzz\n"));

    // Back on the first: its diff shows the text, and Ctrl+Z its history.
    edit(&mut rt, &key, "a.txt", typed("!", (0, 4)));
    assert!(
        shown(&rt, &key, CHANGES).contains(&"+one!!".to_owned()),
        "{:?}",
        shown(&rt, &key, CHANGES)
    );
    // One step, or two when the machine was slow between them.
    rt.edit_draft(&key, DraftOp::Undo);
    if status(&rt, &key, CHANGES).dirty {
        rt.edit_draft(&key, DraftOp::Undo);
    }
    assert!(!status(&rt, &key, CHANGES).dirty);
    rt.edit_draft(&key, typed("!", (0, 3)));

    // The cards show both texts, and typing in Search's preview of a file
    // reaches its card at once, and back.
    cards(&mut rt, &key);
    let (a, b) = (card(&rt, &key, "a.txt"), card(&rt, &key, "b.txt"));
    assert!(shown(&rt, &key, a).contains(&"+one!".to_owned()));
    assert!(shown(&rt, &key, b).contains(&"+bee?".to_owned()));
    preview(&mut rt, &key, "three", "a.txt");
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    poll_until(&mut rt, |rt, _| status(rt, &key, DiffSlot::Search).ready);
    rt.edit_draft(&key, typed(" more", (2, 5)));
    assert!(shown(&rt, &key, a).contains(&"+three more".to_owned()));
    assert!(rt.begin_draft(&key, a));
    rt.edit_draft(&key, typed("2 ", (1, 0)));
    assert_eq!(
        text(&rt, &key, "a.txt").as_deref(),
        Some("one!\n2 two\nthree more\n")
    );
    let searched = rt
        .repo(&key)
        .and_then(|s| s.draft_in(DiffSlot::Search))
        .map(|d| d.file_bytes());
    assert_eq!(searched.as_deref(), Some(&b"one!\n2 two\nthree more\n"[..]));

    // Saving one leaves the other unsaved, in every view.
    let job = rt.save_drafts(&key, &["a.txt".into()], false);
    succeed(&mut rt, &key, job);
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).expect("a.txt"),
        "one!\n2 two\nthree more\n"
    );
    assert!(!status(&rt, &key, a).dirty && !status(&rt, &key, DiffSlot::Search).dirty);
    assert!(status(&rt, &key, b).dirty);
    assert!(shown(&rt, &key, b).contains(&"+bee?".to_owned()));
}

#[test]
fn a_conflicted_file_keeps_its_blocks_and_its_unsaved_lines() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "one\ntwo\nthree\nfour\n", "base");
    repo.commit("g.txt", "gee\n", "other file");
    repo.branch("other");
    repo.commit("f.txt", "one\nours\nthree\nfour\n", "ours");
    repo.checkout("other");
    repo.commit("f.txt", "one\ntheirs\nthree\nfour\n", "theirs");
    repo.checkout("main");
    repo.try_git(&["merge", "--no-edit", "other"])
        .expect_err("a conflict");
    repo.write("g.txt", "gee\ngone\n");
    let (mut rt, key) = open(&repo);
    let block = |rt: &Runtime| {
        let state = rt.repo(&key).expect("repo");
        let file = state.conflict().and_then(|c| c.file()).expect("resolver");
        (file.blocks[0].start, file.blocks[0].end)
    };

    // A line outside the block, then another file, then back: the resolver
    // shows the line, the block as git wrote it.
    edit(&mut rt, &key, "f.txt", typed("!", (0, 3)));
    let lines = block(&rt);
    assert_eq!(rt.edit_draft(&key, typed("x", (lines.0 + 1, 0))), None);
    edit(&mut rt, &key, "g.txt", typed("?", (0, 3)));
    edit(&mut rt, &key, "f.txt", typed("!", (0, 4)));
    assert_eq!(block(&rt), lines);
    assert_eq!(rt.edit_draft(&key, typed("x", (lines.1, 0))), None);
    let state = rt.repo(&key).expect("repo");
    let file = state.conflict().and_then(|c| c.file()).expect("resolver");
    assert!(file.content.starts_with(b"one!!\n"));
    assert_eq!(text(&rt, &key, "g.txt").as_deref(), Some("gee?\ngone\n"));
}

/// Whether `path` has unsaved edits that the file on disk changed under.
fn changed_on_disk(rt: &Runtime, key: &Path, path: &str) -> bool {
    rt.repo(key).is_some_and(|s| {
        s.unsaved_files()
            .iter()
            .any(|f| f.path == Path::new(path) && f.changed_on_disk)
    })
}

/// Files edited and left are followed on disk by the watcher alone: under
/// unsaved edits, deleted, ignored by git; one saved and left keeps its
/// undo history until the file changes.
#[test]
fn files_no_view_shows_follow_the_disk() {
    let repo = TestRepo::init();
    repo.write(".gitignore", "*.log\n");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt", "z.txt"] {
        repo.write(name, "one\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    for name in ["a.txt", "b.txt", "c.txt", "d.txt", "z.txt"] {
        repo.write(name, "one\ntwo\n");
    }
    repo.write("build.log", "log\n");
    let (mut rt, key) = open(&repo);
    let filter = ChangeFilter {
        ignored: true,
        ..ChangeFilter::default()
    };
    rt.set_change_filter(&key, filter);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.changes_status())
            .is_some_and(|s| s.changes.iter().any(|c| c.path == Path::new("build.log")))
    });
    let mark = || typed("!", (0, 0));
    edit(&mut rt, &key, "a.txt", mark());
    edit(&mut rt, &key, "b.txt", mark());
    edit(&mut rt, &key, "build.log", mark());
    for name in ["c.txt", "d.txt"] {
        edit(&mut rt, &key, name, mark());
        let job = rt.save_draft(&key, false);
        succeed(&mut rt, &key, job);
    }
    rt.select_change(&key, Path::new("z.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.pending_jobs() == 0 && status(rt, &key, CHANGES).path == Path::new("z.txt")
    });

    repo.write("a.txt", "outside\n");
    let events = poll_until(&mut rt, |rt, _| changed_on_disk(rt, &key, "a.txt"));
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::UnsavedFilesChanged { repo } if *repo == key)));
    std::fs::remove_file(repo.path().join("b.txt")).expect("remove");
    poll_until(&mut rt, |rt, _| changed_on_disk(rt, &key, "b.txt"));
    // git ignores this one: its write alone is heard of.
    repo.write("build.log", "log\nmore\n");
    poll_until(&mut rt, |rt, _| changed_on_disk(rt, &key, "build.log"));
    assert_eq!(text(&rt, &key, "build.log").as_deref(), Some("!log\n"));
    assert_eq!(text(&rt, &key, "a.txt").as_deref(), Some("!one\ntwo\n"));

    // Saved and left: Ctrl+Z goes on where it was, unless the file changed.
    repo.write("d.txt", "outside\n");
    poll_until(&mut rt, |rt, _| text(rt, &key, "d.txt").is_none());
    for (name, kept) in [("c.txt", true), ("d.txt", false)] {
        rt.select_change(&key, Path::new(name), false);
        poll_until(&mut rt, |rt, _| {
            let s = status(rt, &key, CHANGES);
            s.ready && s.path == Path::new(name)
        });
        assert_eq!(status(&rt, &key, CHANGES).can_undo, kept, "{name}");
    }
    assert_eq!(text(&rt, &key, "d.txt").as_deref(), Some("outside\n"));
}

/// Within small limits: the saved files used longest ago lose their undo
/// history, unsaved text stays, and past its limit another file takes none
/// until one is saved.
#[test]
fn drafts_stay_within_their_limits() {
    let repo = TestRepo::init();
    let names = ["a.txt", "b.txt", "c.txt", "d.txt"];
    for name in names {
        repo.write(name, "base\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    for name in names {
        repo.write(name, &format!("{}\n", "x".repeat(99)).repeat(1000));
    }
    let (mut rt, key) = open(&repo);
    // Each file holds 100 kB of text, and about 240 kB with its history.
    rt.set_draft_limits(600_000, 250_000);
    for name in ["a.txt", "b.txt", "c.txt"] {
        edit(&mut rt, &key, name, typed("!", (0, 0)));
        let job = rt.save_draft(&key, false);
        succeed(&mut rt, &key, job);
    }
    edit(&mut rt, &key, "d.txt", typed("!", (0, 0)));
    let held = |rt: &Runtime| names.map(|name| text(rt, &key, name).is_some());
    assert_eq!(held(&rt), [false, true, true, true]);

    // Unsaved: b and d. A third is one too many, whatever the histories.
    edit(&mut rt, &key, "b.txt", typed("?", (0, 0)));
    rt.set_draft_limits(0, 250_000);
    rt.select_change(&key, Path::new("a.txt"), false);
    poll_until(&mut rt, |rt, _| {
        let s = status(rt, &key, CHANGES);
        s.path == Path::new("a.txt") && s.error == Some(DraftError::NoRoom)
    });
    assert_eq!(rt.edit_draft(&key, typed("!", (0, 0))), None);
    let job = rt.save_drafts(&key, &["b.txt".into()], false);
    succeed(&mut rt, &key, job);
    assert_eq!(held(&rt), [true, false, false, true]);
    assert!(status(&rt, &key, CHANGES).ready);
    assert!(rt.edit_draft(&key, typed("!", (0, 0))).is_some());
    let unsaved: Vec<_> = rt.repo(&key).expect("repo").unsaved_files();
    let unsaved: Vec<_> = unsaved.iter().map(|f| f.path.as_path()).collect();
    assert_eq!(unsaved, [Path::new("a.txt"), Path::new("d.txt")]);
}

fn on_disk(repo: &TestRepo, path: &str) -> String {
    std::fs::read_to_string(repo.path().join(path)).expect(path)
}

/// The files with unsaved edits, by path.
fn unsaved(rt: &Runtime, key: &Path) -> Vec<String> {
    let files = rt.repo(key).map(|s| s.unsaved_files()).unwrap_or_default();
    files
        .iter()
        .map(|f| f.path.to_string_lossy().into_owned())
        .collect()
}

/// Runs `job` to its end; the files it left alone.
fn left_by(rt: &mut Runtime, key: &Path, job: Option<u64>) -> Vec<(String, bool)> {
    let job = job.expect("a job");
    let events = poll_until(rt, |_, ev| support::rt::result(ev, job).is_some());
    assert_eq!(support::rt::result(&events, job), Some(None));
    settle(rt, key);
    let mut left = Vec::new();
    for event in events {
        if let RuntimeEvent::FilesLeft { undone, files, .. } = event {
            assert!(files.iter().all(|f| f.error.is_none()), "{files:?}");
            let paths = files.iter().map(|f| f.path.to_string_lossy().into_owned());
            left.extend(paths.map(|p| (p, undone)));
        }
    }
    left
}

/// Save all is one step of Edit → Undo; a file that changed on disk is left
/// and named, by the save and by its undo, and the others go through.
#[test]
fn saving_all_is_one_undo_step_and_names_what_it_left() {
    let repo = TestRepo::init();
    let names = ["a.txt", "b.txt", "c.txt", "d.txt"];
    for name in names {
        repo.write(name, "one\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    for name in names {
        repo.write(name, "one\ntwo\n");
    }
    let (mut rt, key) = open(&repo);
    for name in names {
        edit(&mut rt, &key, name, typed("!", (0, 0)));
    }
    assert_eq!(unsaved(&rt, &key), names);

    repo.write("c.txt", "outside\n");
    let paths = names[..3].iter().map(PathBuf::from).collect::<Vec<_>>();
    let job = rt.save_drafts(&key, &paths, false);
    assert_eq!(left_by(&mut rt, &key, job), [("c.txt".to_owned(), false)]);
    assert_eq!(on_disk(&repo, "a.txt"), "!one\ntwo\n");
    assert_eq!(on_disk(&repo, "b.txt"), "!one\ntwo\n");
    assert_eq!(on_disk(&repo, "c.txt"), "outside\n");
    assert_eq!(unsaved(&rt, &key), ["c.txt", "d.txt"]);
    assert!(changed_on_disk(&rt, &key, "c.txt"));

    // Taken back: the file edited since keeps what it holds, and there is
    // no second step.
    repo.write("b.txt", "later\n");
    let job = rt.undo_save(&key);
    assert_eq!(left_by(&mut rt, &key, job), [("b.txt".to_owned(), true)]);
    assert_eq!(on_disk(&repo, "a.txt"), "one\ntwo\n");
    assert_eq!(on_disk(&repo, "b.txt"), "later\n");
    assert_eq!(text(&rt, &key, "a.txt").as_deref(), Some("!one\ntwo\n"));
    assert_eq!(unsaved(&rt, &key), ["a.txt", "c.txt", "d.txt"]);
    assert_eq!(rt.repo(&key).and_then(|s| s.newest_undo()), None);
    assert_eq!(rt.undo_save(&key), None);

    // Overwrite takes the changed file too.
    let job = rt.save_drafts(&key, &["c.txt".into()], true);
    assert_eq!(left_by(&mut rt, &key, job), []);
    assert_eq!(on_disk(&repo, "c.txt"), "!one\ntwo\n");
    // Its only file changed since: left and named too, not a git error.
    repo.write("c.txt", "later\n");
    let job = rt.undo_save(&key);
    assert_eq!(left_by(&mut rt, &key, job), [("c.txt".to_owned(), true)]);
    assert_eq!(on_disk(&repo, "c.txt"), "later\n");
    assert_eq!(rt.undo_save(&key), None);

    // Discard drops one, then every one left; the shown file goes back to
    // git's diff.
    rt.discard_drafts(&key, &["a.txt".into()]);
    assert_eq!(unsaved(&rt, &key), ["d.txt"]);
    rt.discard_drafts(&key, &names.map(PathBuf::from));
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    assert_eq!(unsaved(&rt, &key), Vec::<String>::new());
    assert_eq!(shown(&rt, &key, CHANGES), [" one", "+two"]);
    assert_eq!(on_disk(&repo, "d.txt"), "one\ntwo\n");
}

/// The rows of the Changes list: each path with its code, `*` when only its
/// unsaved edits list it, and whether it is picked.
fn rows(rt: &Runtime, key: &Path) -> Vec<(String, bool)> {
    let state = rt.repo(key).expect("repo");
    let status = state.changes_status().expect("a status");
    let changes = state.changes();
    let rows = changes.indices().iter().map(|&i| &status.changes[i]);
    rows.map(|c| {
        let mark = if state.is_unsaved_only(&c.path) {
            "*"
        } else {
            ""
        };
        let code = gitbello_core::changes::change_code(c);
        let picked = state.pick_state(&c.path) != PickState::None;
        (format!("{code}{mark} {}", c.path.display()), picked)
    })
    .collect()
}

/// Types `op` in `path`, a file Changes need not list, from Search.
fn edit_found(rt: &mut Runtime, key: &Path, path: &str, op: DraftOp) {
    let query = SearchQuery {
        text: "needle".to_owned(),
        ignored: true,
        paths: vec![PathFilter {
            path: path.to_owned(),
            exclude: false,
        }],
        ..SearchQuery::default()
    };
    rt.search_repo(key, query);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| p.path() == Path::new(path) && p.load() == PreviewLoad::Text)
    });
    assert!(rt.begin_draft(key, DiffSlot::Search), "{path}");
    poll_until(rt, |rt, _| status(rt, key, DiffSlot::Search).ready);
    assert!(
        rt.edit_draft_in(key, DiffSlot::Search, op).is_some(),
        "{path}"
    );
    poll_until(rt, |rt, _| rt.pending_jobs() == 0);
}

fn row(text: &str, picked: bool) -> (String, bool) {
    (text.to_owned(), picked)
}

/// A repository with a change, two files without one and an ignored one.
fn rows_repo() -> TestRepo {
    let repo = TestRepo::init();
    repo.write(".gitignore", "*.log\n");
    for name in ["a.txt", "m.txt", "z.txt"] {
        repo.write(name, "needle\ntwo\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    repo.write("a.txt", "needle\ntwo\nthree\n");
    repo.write("build.log", "needle\ntwo\n");
    repo
}

/// A file with only unsaved edits is a row of Changes, picked as any later
/// change is and left out of commits until it is saved; an ignored one has
/// no pick.
#[test]
fn files_with_only_unsaved_edits_are_rows_of_changes() {
    let repo = rows_repo();
    let (mut rt, key) = open(&repo);
    edit_found(&mut rt, &key, "z.txt", typed("!", (0, 0)));
    edit_found(&mut rt, &key, "m.txt", typed("!", (0, 0)));
    edit_found(&mut rt, &key, "build.log", typed("!", (0, 0)));
    poll_until(&mut rt, |rt, _| rows(rt, &key).len() == 4);
    let ignored = row("!* build.log", false);
    assert_eq!(
        rows(&rt, &key),
        [
            row("M a.txt", true),
            row("M* m.txt", true),
            row("M* z.txt", true),
            ignored.clone()
        ]
    );

    // Its diff is the draft's; a commit takes nothing of it, and the row and
    // its pick outlive the commit.
    rt.select_change(&key, Path::new("z.txt"), false);
    poll_until(&mut rt, |rt, _| {
        shown(rt, &key, CHANGES) == ["-needle", "+!needle", " two"]
    });
    assert!(rt.pick_files(&key, &["z.txt".into()], false));
    let job = rt.commit(&key, "saved work".into(), false);
    succeed(&mut rt, &key, job);
    let committed = repo.git(&["show", "--format=", "--name-only", "HEAD"]);
    assert_eq!(committed.trim(), "a.txt");
    assert_eq!(
        rows(&rt, &key),
        [
            row("M* m.txt", true),
            row("M* z.txt", false),
            ignored.clone()
        ]
    );

    // Saved, they are git's changes, picked as they were; the ignored one
    // is none.
    let paths = ["build.log", "m.txt", "z.txt"].map(PathBuf::from);
    let job = rt.save_drafts(&key, &paths, false);
    succeed(&mut rt, &key, job);
    assert_eq!(
        rows(&rt, &key),
        [row("M m.txt", true), row("M z.txt", false)]
    );

    // While amending too; discarded, the row goes.
    let head = repo.head();
    let job = rt.begin_amend(&key, &head);
    succeed(&mut rt, &key, job);
    edit_found(&mut rt, &key, "build.log", typed("?", (0, 0)));
    poll_until(&mut rt, |rt, _| rows(rt, &key).contains(&ignored));
    rt.cancel_amend(&key);
    rt.discard_drafts(&key, &["build.log".into()]);
    poll_until(&mut rt, |rt, _| rows(rt, &key).len() == 2);

    // Undone back to the file on disk, the row stays while Changes shows it
    // (Redo is still there) and goes with it.
    let job = rt.commit(&key, "the rest".into(), false);
    succeed(&mut rt, &key, job);
    repo.git(&["commit", "--quiet", "-am", "clean"]);
    settle(&mut rt, &key);
    assert_eq!(rows(&rt, &key), []);
    edit_found(&mut rt, &key, "m.txt", typed("?", (0, 0)));
    rt.select_change(&key, Path::new("m.txt"), false);
    poll_until(&mut rt, |rt, _| status(rt, &key, CHANGES).ready);
    rt.edit_draft_in(&key, CHANGES, DraftOp::Undo);
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    assert_eq!(unsaved(&rt, &key), Vec::<String>::new());
    assert_eq!(rows(&rt, &key), [row("M* m.txt", true)]);
    rt.edit_draft_in(&key, CHANGES, DraftOp::Redo);
    assert_eq!(unsaved(&rt, &key), ["m.txt"]);
    rt.edit_draft_in(&key, CHANGES, DraftOp::Undo);
    rt.select_diff(&key, None, false);
    poll_until(&mut rt, |rt, _| rows(rt, &key).is_empty());
}

/// An ignored file shows as plain text with only its unsaved edits marked,
/// in One file, in its card and to Find.
#[test]
fn an_ignored_file_shows_only_its_unsaved_edits() {
    let repo = rows_repo();
    let (mut rt, key) = open(&repo);
    let filter = ChangeFilter {
        ignored: true,
        ..ChangeFilter::default()
    };
    rt.set_change_filter(&key, filter);
    poll_until(&mut rt, |rt, _| rows(rt, &key).len() == 2);
    let find = |rt: &mut Runtime| {
        cards(rt, &key);
        rt.set_stream_find(
            &key,
            StreamHost::Changes,
            FindQuery::new("two", false, false),
        );
        poll_until(rt, |rt, _| rt.pending_jobs() == 0);
        let state = rt.repo(&key).expect("repo");
        let info = state
            .stream_find_info(StreamHost::Changes)
            .expect("a count");
        let slot = card(rt, &key, "build.log");
        let kind = rt
            .repo(&key)
            .and_then(|s| s.diff_in(slot))
            .map(|d| d.target().kind);
        rt.set_stream(&key, StreamHost::Changes, false);
        (info.total, kind)
    };
    rt.select_change(&key, Path::new("build.log"), false);
    poll_until(&mut rt, |rt, _| status(rt, &key, CHANGES).ready);
    let row_count = |rt: &Runtime| {
        let diff = rt.repo(&key).and_then(|s| s.diff_in(CHANGES));
        diff.map_or(0, |d| d.layout().row_count(false))
    };
    assert_eq!(shown(&rt, &key, CHANGES), Vec::<String>::new());
    assert_eq!(row_count(&rt), 2);
    assert_eq!(find(&mut rt), (2, Some(DiffKind::File)));

    assert!(rt.begin_draft(&key, CHANGES));
    poll_until(&mut rt, |rt, _| status(rt, &key, CHANGES).ready);
    let op = typed("two ", (0, 0));
    assert!(rt.edit_draft_in(&key, CHANGES, op).is_some());
    assert_eq!(
        shown(&rt, &key, CHANGES),
        ["-needle", "+two needle", " two"]
    );
    assert_eq!(find(&mut rt), (3, Some(DiffKind::File)));

    // Saved, the file is what it is compared with; changed on disk, it shows
    // what it holds.
    assert!(rt.begin_draft(&key, CHANGES));
    let job = rt.save_drafts(&key, &["build.log".into()], false);
    succeed(&mut rt, &key, job);
    poll_until(&mut rt, |rt, _| shown(rt, &key, CHANGES).is_empty());
    assert_eq!(on_disk(&repo, "build.log"), "two needle\ntwo\n");
    repo.write("build.log", "one\n");
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| row_count(rt) == 1);
    assert_eq!(text(&rt, &key, "build.log").as_deref(), Some("one\n"));
    assert_eq!(shown(&rt, &key, CHANGES), Vec::<String>::new());
}

/// Edits made before the file's text was read can't be written yet: Save all
/// names the file, saves the others, and the edits are there once it is read.
#[test]
fn saving_all_names_a_file_still_loading() {
    let repo = rows_repo();
    let (mut rt, key) = open(&repo);
    edit(&mut rt, &key, "a.txt", typed("!", (0, 0)));
    let query = SearchQuery {
        text: "needle".to_owned(),
        paths: vec![PathFilter {
            path: "z.txt".to_owned(),
            exclude: false,
        }],
        ..SearchQuery::default()
    };
    rt.search_repo(&key, query);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.draft_editable_in(DiffSlot::Search))
    });
    // Typed before a poll can bring the text.
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    rt.edit_draft_in(&key, DiffSlot::Search, typed("?", (0, 0)));
    assert!(rt
        .repo(&key)
        .is_some_and(|s| s.draft_of(Path::new("z.txt")).is_none()));
    assert_eq!(unsaved(&rt, &key), ["a.txt", "z.txt"]);

    let left = |events: &[RuntimeEvent]| -> Vec<(PathBuf, bool)> {
        let files = events.iter().filter_map(|e| match e {
            RuntimeEvent::FilesLeft { files, .. } => Some(files.clone()),
            _ => None,
        });
        files
            .flatten()
            .map(|f| (f.path, f.error.is_some()))
            .collect()
    };
    let paths = ["a.txt", "z.txt"].map(PathBuf::from);
    assert_eq!(rt.save_drafts(&key, &paths[1..], false), None);
    let job = rt.save_drafts(&key, &paths, false);
    assert!(job.is_some());
    let named = (PathBuf::from("z.txt"), true);
    assert_eq!(left(&rt.poll()), [named.clone(), named]);
    succeed(&mut rt, &key, job);
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    assert_eq!(on_disk(&repo, "a.txt"), "!needle\ntwo\nthree\n");
    assert_eq!(on_disk(&repo, "z.txt"), "needle\ntwo\n");
    assert_eq!(unsaved(&rt, &key), ["z.txt"]);
    assert_eq!(text(&rt, &key, "z.txt").as_deref(), Some("?needle\ntwo\n"));

    let job = rt.save_drafts(&key, &paths, false);
    succeed(&mut rt, &key, job);
    assert_eq!(on_disk(&repo, "z.txt"), "?needle\ntwo\n");
}
