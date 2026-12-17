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

/// Shelve selected… with line ticks: only the ticked lines go (a file
/// whole when every line is ticked), and the patch fallback restores them
/// onto the line left; then a new file ticked in part goes whole.
#[test]
fn shelve_selected_takes_only_the_ticked_lines() {
    let repo = TestRepo::init();
    let file = "dir ü/f ñ.txt";
    let mut b = repo.build();
    b.commit(file, BASE, "base");
    b.commit("g.txt", "g\n", "more");
    b.finish();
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

    // A new file ticked in part goes whole.
    repo.write("new.txt", "one\ntwo\n");
    settle(&mut rt, &key);
    let diff = show(&mut rt, &key, "new.txt");
    rt.pick_lines(&key, &lines_of(&diff, &["two"]), false);
    assert_eq!(state(&rt, &key, "new.txt"), PickState::Partial, "new file");
    assert!(
        !rt.repo(&key).unwrap().can_shelve_lines(),
        "new file: no Shelve lines"
    );
    let job = rt.shelve_picked(&key, paths(&["new.txt"]), "new");
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "new.txt"), None, "new file: shelved whole");
    let job = rt.restore_shelf(&key, &named(&rt, &key, "new").oid);
    succeed(&mut rt, &key, job);
    assert_eq!(
        read(&repo, "new.txt").as_deref(),
        Some("one\ntwo\n"),
        "new file"
    );
}

/// Lines of one file walked as cases: ticked lines staged outside leave the
/// index, lines changed since they were ticked shelve nothing, Shelve
/// lines… keeps the other lines' ticks (a hunk header takes its hunk),
/// every line shelves the file whole, a whole shelf restores onto edits
/// elsewhere in its file, and amending shelves whole files only.
#[test]
fn shelving_lines_of_one_file() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    // Line 2 staged outside gitbello, line 9 only in the working copy.
    repo.write("f.txt", "1\ntwo\n3\n4\n5\n6\n7\n8\n9\n10\n");
    repo.git(&["add", "f.txt"]);
    repo.write("f.txt", EDITED);
    let (mut rt, key) = open(&repo);

    // Staged elsewhere: the ticked line leaves the index too.
    show(&mut rt, &key, "f.txt");
    poll_until(&mut rt, |rt, _| {
        matches!(pick(rt, &key, "f.txt"), Some(FilePick::Lines(_)))
    });
    let job = rt.shelve_picked(&key, paths(&["f.txt"]), "staged line");
    succeed(&mut rt, &key, job);
    assert!(
        index_matches_head(&repo, "f.txt"),
        "staged: {}",
        repo.git(&["diff", "--cached"])
    );
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n"),
        "staged"
    );
    settle(&mut rt, &key);
    assert_eq!(
        state(&rt, &key, "f.txt"),
        PickState::None,
        "staged: the index change does not tick the rest"
    );

    // Stale: the ticked line changes before the shelve job reads the file.
    repo.write("f.txt", EDITED);
    settle(&mut rt, &key);
    rt.pick_files(&key, &paths(&["f.txt"]), true);
    let diff = show(&mut rt, &key, "f.txt");
    rt.pick_lines(&key, &lines_of(&diff, &["9", "nine"]), false);
    repo.write("f.txt", "1\nTWO\n3\n4\n5\n6\n7\n8\nnine\n10\n");
    let err = outcome(&mut rt, &key, |rt| {
        rt.shelve_picked(&key, paths(&["f.txt"]), "stale")
    })
    .expect("stale");
    assert_eq!(err.kind, GitErrorKind::Stale, "stale: {err:?}");
    assert_eq!(shelves(&rt, &key).len(), 1, "stale: nothing shelved");
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\nTWO\n3\n4\n5\n6\n7\n8\nnine\n10\n"),
        "stale"
    );

    // Shelve lines…: the line left keeps its tick.
    repo.write("f.txt", EDITED);
    settle(&mut rt, &key);
    rt.pick_files(&key, &paths(&["f.txt"]), true);
    let diff = show(&mut rt, &key, "f.txt");
    assert!(rt.repo(&key).unwrap().can_shelve_lines(), "lines");
    let job = rt.shelve_lines(&key, &lines_of(&diff, &["2", "two"]), "line two");
    succeed(&mut rt, &key, job);
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n"),
        "lines"
    );
    assert_eq!(
        pick(&rt, &key, "f.txt"),
        Some(FilePick::Included),
        "lines: the line left was ticked"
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
    assert_eq!(state(&rt, &key, "f.txt"), PickState::None, "hunk header");

    // Every line: the file goes whole.
    repo.write("f.txt", EDITED);
    settle(&mut rt, &key);
    let diff = show(&mut rt, &key, "f.txt");
    let job = rt.shelve_lines(&key, &lines_of(&diff, &["2", "two", "9", "nine"]), "all");
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "f.txt").as_deref(), Some(BASE), "every line");
    assert_eq!(repo.git(&["status", "--porcelain"]), "", "every line");

    // A whole shelf restores onto edits elsewhere in its files.
    repo.write("f.txt", "1\ntwo\n3\n4\n5\n6\n7\n8\n9\n10\n");
    settle(&mut rt, &key);
    let job = rt.shelve(&key, Vec::new(), "two");
    succeed(&mut rt, &key, job);
    repo.write("f.txt", "1\n2\n3\n4\n5\n6\n7\n8\nnine\n10\n");
    settle(&mut rt, &key);
    let job = rt.restore_shelf(&key, &named(&rt, &key, "two").oid);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "f.txt").as_deref(), Some(EDITED), "whole shelf");

    // Amending: whole files only.
    let head = repo.head();
    let job = rt.begin_amend(&key, &head);
    succeed(&mut rt, &key, job);
    show(&mut rt, &key, "f.txt");
    assert!(!rt.repo(&key).unwrap().can_shelve_lines(), "amending");
}

/// Untracked files and lines share a shelf (Restore file puts a line back
/// and leaves the other file shelved); then a restore that clashes with
/// local edits touches nothing, whole or per file.
#[test]
fn untracked_files_and_lines_share_a_shelf_and_clashes_touch_nothing() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("f.txt", BASE, "base");
    b.commit("g.txt", "g\n", "more");
    b.finish();
    repo.write("f.txt", EDITED);
    repo.write("new file.txt", "n\n");
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    rt.pick_lines(&key, &lines_of(&diff, &["9", "nine"]), false);

    let job = rt.shelve_picked(&key, paths(&["f.txt", "new file.txt"]), "mixed");
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "new file.txt"), None, "mixed");
    let shelf = named(&rt, &key, "mixed");
    assert!(
        repo.git(&["rev-parse", &format!("{}^3", shelf.oid)]).len() >= 40,
        "mixed: the untracked file is in the shelf"
    );
    // The list shows both files; Restore file puts the line back onto the
    // line still in the working copy and leaves the other file shelved.
    let job = rt.restore_shelf_files(&key, &shelf.oid, &[PathBuf::from("f.txt")]);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "f.txt").as_deref(), Some(EDITED), "mixed");
    assert_eq!(read(&repo, "new file.txt"), None, "mixed");
    let left = shelves(&rt, &key);
    assert_eq!(left.len(), 1, "{left:?}");
    let job = rt.restore_shelf(&key, &left[0].oid);
    succeed(&mut rt, &key, job);
    assert_eq!(read(&repo, "new file.txt").as_deref(), Some("n\n"), "mixed");

    // A clash with local edits: nothing applied, the shelf stays.
    repo.write("g.txt", "g2\n");
    settle(&mut rt, &key);
    let job = rt.shelve(&key, paths(&["f.txt", "g.txt"]), "clash");
    succeed(&mut rt, &key, job);
    let shelf = named(&rt, &key, "clash");
    repo.write("f.txt", "1\nTWO\n3\n4\n5\n6\n7\n8\n9\n10\n");
    settle(&mut rt, &key);
    let err = outcome(&mut rt, &key, |rt| rt.restore_shelf(&key, &shelf.oid)).expect("refused");
    assert_eq!(err.kind, GitErrorKind::LocalChanges, "clash: {err:?}");
    assert!(err.stderr.contains("f.txt"), "{}", err.stderr);
    assert_eq!(
        read(&repo, "f.txt").as_deref(),
        Some("1\nTWO\n3\n4\n5\n6\n7\n8\n9\n10\n"),
        "clash"
    );
    assert_eq!(
        read(&repo, "g.txt").as_deref(),
        Some("g\n"),
        "clash: nothing applied"
    );
    assert_eq!(
        named(&rt, &key, "clash").oid,
        shelf.oid,
        "clash: the shelf stays"
    );
    // Restore file refuses the same way.
    let err = outcome(&mut rt, &key, |rt| {
        rt.restore_shelf_files(&key, &shelf.oid, &[PathBuf::from("f.txt")])
    })
    .expect("refused");
    assert_eq!(err.kind, GitErrorKind::LocalChanges, "clash file: {err:?}");
    assert_eq!(named(&rt, &key, "clash").oid, shelf.oid, "clash file");
}
