//! Shelving lines (UX.md Shelves): "Shelve selected…" with line ticks,
//! "Shelve lines…" from the Changes diff, and restoring onto local edits,
//! through the runtime on real temporary repositories.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::changes::{FilePick, PickState};
use gitbello_core::diff::{FileDiff, LineKind};
use gitbello_core::git::GitErrorKind;
use gitbello_core::repo::Shelf;
use gitbello_core::runtime::Runtime;
use support::rt::{open, outcome, poll_until, settle, succeed};
use support::TestRepo;

const BASE: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
/// Line 2 and line 9 changed: two hunks.
const EDITED: &str = "1\ntwo\n3\n4\n5\n6\n7\n8\nnine\n10\n";

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

fn read(repo: &TestRepo, file: &str) -> Option<String> {
    fs::read_to_string(repo.path().join(file)).ok()
}

fn shelves(rt: &Runtime, key: &Path) -> Vec<Shelf> {
    rt.repo(key).expect("open").shelves().to_vec()
}

fn named(rt: &Runtime, key: &Path, name: &str) -> Shelf {
    shelves(rt, key)
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no shelf {name}: {:?}", shelves(rt, key)))
}

fn pick(rt: &Runtime, key: &Path, path: &str) -> Option<FilePick> {
    rt.repo(key)?.selection().pick(Path::new(path)).cloned()
}

fn state(rt: &Runtime, key: &Path, path: &str) -> PickState {
    rt.repo(key)
        .expect("open")
        .selection()
        .state(Path::new(path))
}

/// Selects `path` in the Changes view and waits for its diff.
fn show(rt: &mut Runtime, key: &Path, path: &str) -> FileDiff {
    rt.select_change(key, Path::new(path), false);
    let wanted = PathBuf::from(path);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.target().path == wanted && !d.is_loading() && d.diff().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.diff())
        .and_then(|d| d.diff())
        .cloned()
        .expect("diff")
}

/// The changed lines of `diff` whose text is `text` (removed and added).
fn lines_of(diff: &FileDiff, texts: &[&str]) -> Vec<usize> {
    let found: Vec<usize> = (0..diff.line_count())
        .filter(|&i| {
            diff.line(i).is_some_and(|l| {
                matches!(l.kind, LineKind::Added | LineKind::Removed)
                    && texts.iter().any(|t| l.text == t.as_bytes())
            })
        })
        .collect();
    assert!(!found.is_empty(), "no lines {texts:?}");
    found
}

/// What shelf `oid` changes in `file` (its working side against its base).
fn shelved(repo: &TestRepo, oid: &str, file: &str) -> String {
    repo.git(&["diff", &format!("{oid}^1"), oid, "--", file])
}

fn index_matches_head(repo: &TestRepo, file: &str) -> bool {
    repo.git(&["diff", "--cached", "--name-only", "--", file])
        .is_empty()
}

#[test]
fn shelve_selected_takes_only_the_ticked_lines() {
    let repo = TestRepo::init();
    let file = "dir ü/f ñ.txt";
    repo.commit(file, BASE, "base");
    repo.commit("g.txt", "g\n", "more");
    repo.write(file, EDITED);
    repo.write("g.txt", "g2\n");
    repo.write("left.txt", "not ticked\n");
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, file);
    rt.pick_lines(&key, &lines_of(&diff, &["9", "nine"]), false);
    rt.pick_files(&key, &paths(&["left.txt"]), false);
    assert_eq!(state(&rt, &key, file), PickState::Partial);

    let job = rt.shelve_picked(&key, paths(&[file, "g.txt"]), "part");
    succeed(&mut rt, &key, job);

    assert_eq!(
        read(&repo, file).as_deref(),
        Some("1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n"),
        "only the ticked line left the file"
    );
    assert_eq!(
        read(&repo, "g.txt").as_deref(),
        Some("g\n"),
        "g.txt went whole"
    );
    assert_eq!(read(&repo, "left.txt").as_deref(), Some("not ticked\n"));
    let shelf = named(&rt, &key, "part");
    assert_eq!(shelf.branch.as_deref(), Some("main"));
    let part = shelved(&repo, &shelf.oid, file);
    assert!(part.contains("+two") && !part.contains("nine"), "{part}");
    assert!(shelved(&repo, &shelf.oid, "g.txt").contains("+g2"));
    assert!(index_matches_head(&repo, file));
    assert_eq!(
        state(&rt, &key, file),
        PickState::None,
        "what is left was not ticked and stays so"
    );

    // Restore onto the line still there: the patch fallback.
    let job = rt.restore_shelf(&key, &shelf.oid);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, file).as_deref(), Some(EDITED));
    assert_eq!(read(&repo, "g.txt").as_deref(), Some("g2\n"));
    assert!(shelves(&rt, &key).is_empty());
}

#[test]
fn shelve_lines_keeps_the_other_lines_ticks() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.write("f.txt", EDITED);
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    assert!(rt.repo(&key).unwrap().can_shelve_lines());

    let job = rt.shelve_lines(&key, &lines_of(&diff, &["2", "two"]), "line two");
    succeed(&mut rt, &key, job);
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n")
    );
    assert_eq!(
        pick(&rt, &key, "f.txt"),
        Some(FilePick::Included),
        "the line left was ticked"
    );
    let shelf = named(&rt, &key, "line two");
    let part = shelved(&repo, &shelf.oid, "f.txt");
    assert!(part.contains("+two") && !part.contains("nine"), "{part}");

    // A hunk header takes its hunk; unticked lines stay unticked.
    repo.write("f.txt", "1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\neleven\n");
    settle(&mut rt, &key);
    let diff = show(&mut rt, &key, "f.txt");
    rt.pick_lines(&key, &lines_of(&diff, &["eleven"]), false);
    let header = diff.hunks.first().map(|h| h.line).expect("a hunk");
    let job = rt.shelve_lines(&key, &[header], "nine");
    succeed(&mut rt, &key, job);
    assert_eq!(state(&rt, &key, "f.txt"), PickState::None);
}

#[test]
fn every_line_shelves_the_file_whole() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.write("f.txt", EDITED);
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    let job = rt.shelve_lines(&key, &lines_of(&diff, &["2", "two", "9", "nine"]), "all");
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "f.txt").as_deref(), Some(BASE));
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn ticked_lines_staged_elsewhere_leave_the_index() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    // Line 2 staged outside gitbello, line 9 only in the working copy.
    repo.write("f.txt", "1\ntwo\n3\n4\n5\n6\n7\n8\n9\n10\n");
    repo.git(&["add", "f.txt"]);
    repo.write("f.txt", EDITED);
    let (mut rt, key) = open(&repo);
    show(&mut rt, &key, "f.txt");
    poll_until(&mut rt, |rt, _| {
        matches!(pick(rt, &key, "f.txt"), Some(FilePick::Lines(_)))
    });

    let job = rt.shelve_picked(&key, paths(&["f.txt"]), "staged line");
    succeed(&mut rt, &key, job);
    assert!(
        index_matches_head(&repo, "f.txt"),
        "{}",
        repo.git(&["diff", "--cached"])
    );
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n")
    );
    settle(&mut rt, &key);
    assert_eq!(
        state(&rt, &key, "f.txt"),
        PickState::None,
        "the index change does not tick the rest"
    );
}

#[test]
fn a_new_file_ticked_in_part_goes_whole() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.write("new.txt", "one\ntwo\n");
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "new.txt");
    rt.pick_lines(&key, &lines_of(&diff, &["two"]), false);
    assert_eq!(state(&rt, &key, "new.txt"), PickState::Partial);
    assert!(!rt.repo(&key).unwrap().can_shelve_lines());

    let job = rt.shelve_picked(&key, paths(&["new.txt"]), "new");
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "new.txt"), None);
    let job = rt.restore_shelf(&key, &named(&rt, &key, "new").oid);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "new.txt").as_deref(), Some("one\ntwo\n"));
}

#[test]
fn untracked_files_and_lines_share_a_shelf() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.write("f.txt", EDITED);
    repo.write("new file.txt", "n\n");
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    rt.pick_lines(&key, &lines_of(&diff, &["9", "nine"]), false);

    let job = rt.shelve_picked(&key, paths(&["f.txt", "new file.txt"]), "mixed");
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "new file.txt"), None);
    let shelf = named(&rt, &key, "mixed");
    assert!(repo.git(&["rev-parse", &format!("{}^3", shelf.oid)]).len() >= 40);

    // The list shows both files; Restore file puts the line back onto the
    // line still in the working copy and leaves the other file shelved.
    let job = rt.restore_shelf_files(&key, &shelf.oid, &[PathBuf::from("f.txt")]);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "f.txt").as_deref(), Some(EDITED));
    assert_eq!(read(&repo, "new file.txt"), None);
    let left = shelves(&rt, &key);
    assert_eq!(left.len(), 1, "{left:?}");
    let job = rt.restore_shelf(&key, &left[0].oid);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "new file.txt").as_deref(), Some("n\n"));
}

#[test]
fn a_restore_that_clashes_with_local_edits_touches_nothing() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.commit("g.txt", "g\n", "more");
    repo.write("f.txt", EDITED);
    repo.write("g.txt", "g2\n");
    let (mut rt, key) = open(&repo);
    let job = rt.shelve(&key, paths(&["f.txt", "g.txt"]), "clash");
    succeed(&mut rt, &key, job);
    let shelf = named(&rt, &key, "clash");
    repo.write("f.txt", "1\nTWO\n3\n4\n5\n6\n7\n8\n9\n10\n");
    settle(&mut rt, &key);

    let err = outcome(&mut rt, &key, |rt| rt.restore_shelf(&key, &shelf.oid)).expect("refused");
    assert_eq!(err.kind, GitErrorKind::LocalChanges, "{err:?}");
    assert!(err.stderr.contains("f.txt"), "{}", err.stderr);
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\nTWO\n3\n4\n5\n6\n7\n8\n9\n10\n")
    );
    assert_eq!(
        read(&repo, "g.txt").as_deref(),
        Some("g\n"),
        "nothing applied"
    );
    assert_eq!(named(&rt, &key, "clash").oid, shelf.oid, "the shelf stays");

    // Restore file refuses the same way.
    let err = outcome(&mut rt, &key, |rt| {
        rt.restore_shelf_files(&key, &shelf.oid, &[PathBuf::from("f.txt")])
    })
    .expect("refused");
    assert_eq!(err.kind, GitErrorKind::LocalChanges, "{err:?}");
    assert_eq!(named(&rt, &key, "clash").oid, shelf.oid);
}

#[test]
fn a_whole_shelf_restores_onto_edits_elsewhere_in_its_files() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.write("f.txt", "1\ntwo\n3\n4\n5\n6\n7\n8\n9\n10\n");
    let (mut rt, key) = open(&repo);
    let job = rt.shelve(&key, Vec::new(), "two");
    succeed(&mut rt, &key, job);
    repo.write("f.txt", "1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n");
    settle(&mut rt, &key);
    let job = rt.restore_shelf(&key, &named(&rt, &key, "two").oid);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "f.txt").as_deref(), Some(EDITED));
}

#[test]
fn lines_changed_since_they_were_ticked_shelve_nothing() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.write("f.txt", EDITED);
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    rt.pick_lines(&key, &lines_of(&diff, &["9", "nine"]), false);
    // The ticked line changes before the shelve job reads the file.
    repo.write("f.txt", "1\nTWO\n3\n4\n5\n6\n7\n8\nnine\n10\n");

    let err = outcome(&mut rt, &key, |rt| {
        rt.shelve_picked(&key, paths(&["f.txt"]), "stale")
    })
    .expect("stale");
    assert_eq!(err.kind, GitErrorKind::Stale, "{err:?}");
    assert!(shelves(&rt, &key).is_empty());
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\nTWO\n3\n4\n5\n6\n7\n8\nnine\n10\n")
    );
}

#[test]
fn amending_shelves_whole_files() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.write("f.txt", EDITED);
    let (mut rt, key) = open(&repo);
    let head = repo.head();
    let job = rt.begin_amend(&key, &head);
    succeed(&mut rt, &key, job);
    show(&mut rt, &key, "f.txt");
    assert!(!rt.repo(&key).unwrap().can_shelve_lines());
}
