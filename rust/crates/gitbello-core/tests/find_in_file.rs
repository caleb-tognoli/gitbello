//! Find in file (docs/DIFF_VIEW.md § Find) through the runtime on real
//! temporary repositories: the whole file is searched once the old file is
//! read, a match in a collapsed gap opens it, and the blame is searched too.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::blame::{BlameLoad, BlameOptions};
use gitbello_core::diff::find::{FindQuery, Placed};
use gitbello_core::diff::LayoutRow;
use gitbello_core::runtime::{
    DiffSlot, FileHistoryRequest, FileSelection, FindSlot, Runtime, RuntimeEvent,
};
use support::rt::{open, poll_until};
use support::TestRepo;

const CHANGES: FindSlot = FindSlot::Diff(DiffSlot::Changes);

/// `l1`..`l{count}`, one per line, with `changed` lines upper-cased.
fn lines(count: u32, changed: &[u32]) -> String {
    (1..=count)
        .map(|n| match changed.contains(&n) {
            true => format!("L{n}\n"),
            false => format!("l{n}\n"),
        })
        .collect()
}

fn query(text: &str) -> Option<FindQuery> {
    FindQuery::new(text, true, true)
}

/// `(count, partial)` of the Changes diff's matches.
fn count(rt: &Runtime, key: &Path, split: bool) -> (usize, bool) {
    rt.repo(key)
        .and_then(|s| s.with_found(CHANGES, split, |found, _| (found.len(), found.is_partial())))
        .expect("a query and a diff")
}

fn placed(rt: &Runtime, key: &Path, index: usize) -> Placed {
    rt.repo(key)
        .and_then(|s| s.with_found(CHANGES, false, |found, rows| found.locate(rows, index)))
        .flatten()
        .expect("placed")
}

/// A Changes diff of 100 lines with lines 10 and 60 changed, once loaded.
fn changed_file() -> (TestRepo, Runtime, PathBuf) {
    let repo = TestRepo::init();
    repo.commit("f.txt", &lines(100, &[]), "base");
    repo.write("f.txt", &lines(100, &[10, 60]));
    let (mut rt, key) = open(&repo);
    rt.select_change(&key, Path::new("f.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some() && d.old_file().is_some())
    });
    (repo, rt, key)
}

#[test]
fn the_whole_file_is_searched_and_a_hidden_match_opens_its_gap() {
    let (_repo, mut rt, key) = changed_file();
    // No query, nothing found.
    assert!(rt
        .repo(&key)
        .and_then(|s| s.with_found(CHANGES, false, |f, _| f.len()))
        .is_none());

    rt.set_find(&key, CHANGES, query("l35"));
    // l35 is far from both hunks (7..13 and 57..63): only the old file has it.
    assert_eq!(count(&rt, &key, false), (1, false));
    assert_eq!(count(&rt, &key, true), (1, false));
    let hidden = placed(&rt, &key, 0);
    let (gap, offset) = hidden.gap.expect("in a collapsed gap");
    assert_eq!(gap, 1);
    let header = rt
        .repo(&key)
        .and_then(|s| s.diff())
        .and_then(|d| d.layout().row(false, hidden.row));
    assert!(matches!(header, Some(LayoutRow::Header(_))));

    rt.reveal_found_line(&key, DiffSlot::Changes, gap, offset);
    poll_until(&mut rt, |_, events| {
        events.iter().any(|e| {
            matches!(
                e,
                RuntimeEvent::DiffChanged {
                    slot: DiffSlot::Changes,
                    ..
                }
            )
        })
    });
    let shown = placed(&rt, &key, 0);
    assert!(shown.gap.is_none());
    let row = rt
        .repo(&key)
        .and_then(|s| s.diff())
        .and_then(|d| d.layout().row(false, shown.row));
    assert!(matches!(row, Some(LayoutRow::Hidden { old: 35, .. })));

    // Whole word, match case: `L10` only matches the changed line.
    rt.set_find(&key, CHANGES, query("L10"));
    assert_eq!(count(&rt, &key, false), (1, false));
    rt.set_find(&key, CHANGES, FindQuery::new("l1", false, false));
    // l1, l10 (old and new), l11..l19, l100.
    assert_eq!(count(&rt, &key, false).0, 1 + 2 + 9 + 1);

    rt.set_find(&key, CHANGES, None);
    assert!(rt
        .repo(&key)
        .and_then(|s| s.with_found(CHANGES, false, |f, _| f.len()))
        .is_none());
}

#[test]
fn the_matches_follow_an_edit_of_the_file() {
    let (repo, mut rt, key) = changed_file();
    rt.set_find(&key, CHANGES, query("l35"));
    assert_eq!(count(&rt, &key, false), (1, false));
    // Asked again, the kept matches answer.
    assert_eq!(count(&rt, &key, false), (1, false));
    let mut text = lines(100, &[10, 60]);
    text.push_str("l35\n");
    repo.write("f.txt", &text);
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.diff().is_some_and(|f| f.hunks.len() == 3))
    });
    assert_eq!(count(&rt, &key, false), (2, false));

    // Replace edits the draft: the match on line 35 (index 34), then every
    // regex match in the file's lines, the removed lines' left and counted.
    // The draft is read again with the diff: wait for the 101-line file.
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| {
            s.draft_status().ready && s.draft().is_some_and(|d| d.line_count() == 101)
        })
    });
    let one = rt.replace_found(&key, "m35", Some((34, 0, 3)), (34, 0));
    assert_eq!(one.map(|o| (o.replaced, o.caret)), Some((1, Some((34, 3)))));
    rt.set_find(
        &key,
        CHANGES,
        FindQuery::regex(r"^l([16]0)$", false, false).unwrap(),
    );
    let all = rt
        .replace_found(&key, "x$1", None, (0, 0))
        .expect("replaced");
    assert_eq!((all.replaced, all.skipped), (2, 2));
    let job = rt.save_draft(&key, false);
    support::rt::succeed(&mut rt, &key, job);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| {
            let status = s.draft_status();
            !status.saving && !status.dirty
        })
    });
    let saved = std::fs::read_to_string(repo.path().join("f.txt")).expect("saved");
    let saved: Vec<&str> = saved.lines().collect();
    assert_eq!(
        (saved[9], saved[34], saved[59], saved[100]),
        ("x10", "m35", "x60", "l35")
    );
}

#[test]
fn a_query_reads_the_old_file_of_the_next_diff() {
    let repo = TestRepo::init();
    // Two files whose last hunk reaches the end: their old file is not
    // needed to show them.
    repo.commit("a.txt", &lines(40, &[]), "base");
    repo.commit("b.txt", &lines(40, &[]), "base b");
    repo.write("a.txt", &lines(40, &[40]));
    repo.write("b.txt", &lines(40, &[40]));
    let (mut rt, key) = open(&repo);
    rt.set_find(&key, CHANGES, query("l5"));
    rt.select_change(&key, Path::new("b.txt"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.old_file().is_some())
    });
    // l5 sits above the hunk (37..40), in the gap only the old file shows.
    assert_eq!(count(&rt, &key, false), (1, false));
}

#[test]
fn the_blame_is_searched_line_by_line() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "alpha\nbeta alpha\ngamma\n", "Add");
    let (mut rt, key) = open(&repo);
    rt.open_file_history(
        &key,
        FileHistoryRequest {
            path: PathBuf::from("f.txt"),
            start: None,
            start_name: String::new(),
        },
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.file_history())
            .is_some_and(|h| !h.is_loading())
    });
    rt.blame_file_version(&key, &FileSelection::Working, BlameOptions::default());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.blame())
            .is_some_and(|b| b.load() != BlameLoad::Loading)
    });
    rt.set_find(&key, FindSlot::Blame, FindQuery::new("ALPHA", false, false));
    let rows: Vec<usize> = rt
        .repo(&key)
        .and_then(|s| {
            s.with_found(FindSlot::Blame, false, |found, rows| {
                (0..found.len())
                    .filter_map(|i| found.locate(rows, i).map(|p| p.row))
                    .collect()
            })
        })
        .expect("blame found");
    assert_eq!(rows, [0, 1]);
}
