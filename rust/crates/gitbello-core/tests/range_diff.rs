//! Compare's Versions mode on real repositories: a branch rebased onto a
//! default branch that moved, with commits kept, edited, dropped and added,
//! through the backend and the runtime.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::compare::{CompareMode, CompareRequest, CompareSide, Comparison, OnlyOn};
use gitbello_core::diff::{DiffKind, LineKind};
use gitbello_core::git::CancelToken;
use gitbello_core::range_diff::{PairKind, MESSAGE_PATH};
use gitbello_core::repo::Change;
use support::rt::{open, poll_until};
use support::TestRepo;

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn versions(repo: &TestRepo, old: &str, new: &str, default_base: Option<&str>) -> Comparison {
    let request = CompareRequest {
        left: old.to_owned(),
        right: CompareSide::Rev(new.to_owned()),
        mode: Some(CompareMode::Versions),
    };
    backend(repo)
        .compare_versions(repo.path(), &request, default_base, &CancelToken::new())
        .unwrap_or_else(|err| panic!("versions {old} {new}: {err}"))
}

/// Subjects with what happened to them, in the listed order.
fn kinds(cmp: &Comparison) -> Vec<(String, PairKind)> {
    cmp.commits
        .iter()
        .zip(&cmp.pairs)
        .map(|(c, p)| (c.subject.clone(), p.kind))
        .collect()
}

/// A listed file: its change, path and line counts.
type FileRow = (Change, PathBuf, Option<(u32, u32)>);

const LONG: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n";

/// `topic` (tagged `old` before) rebased onto a `main` that moved: "Add e"
/// kept, "Add g" dropped, "Edit long" edited (its line 5 now reads `FIVE`),
/// "Add x" added.
fn rebased() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("long.txt", LONG, "Base");
    repo.branch("topic");
    repo.checkout("topic");
    let e = repo.commit("e.txt", "e\n", "Add e");
    repo.commit("g.txt", "g\n", "Add g");
    repo.commit("long.txt", &LONG.replace("5\n", "five\n"), "Edit long");
    repo.git(&["tag", "old"]);
    repo.checkout("main");
    repo.commit("main.txt", "main\n", "Main moves on");
    repo.git(&["checkout", "--quiet", "-B", "topic", "main"]);
    repo.git(&["cherry-pick", &e]);
    repo.commit("long.txt", &LONG.replace("5\n", "FIVE\n"), "Edit long");
    repo.commit("x.txt", "x\n", "Add x");
    repo
}

/// One rebased repository walks the backend's cases: the pairs, the edited
/// pair's interdiff, no default branch and the working copy refused.
#[test]
fn a_rebase_pairs_its_commits_and_diffs_an_edited_one() {
    let repo = rebased();
    // Kept, edited, dropped and added commits are paired.
    let cmp = versions(&repo, "old", "topic", Some("main"));
    assert_eq!(cmp.mode, CompareMode::Versions);
    assert!(!cmp.versions_capped);
    let mut listed = kinds(&cmp);
    // Newest first: the new version's order, the dropped commit where it was.
    assert_eq!(listed[0], ("Add x".to_owned(), PairKind::Added));
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        listed,
        vec![
            ("Add e".to_owned(), PairKind::Same),
            ("Add g".to_owned(), PairKind::Dropped),
            ("Add x".to_owned(), PairKind::Added),
            ("Edit long".to_owned(), PairKind::Edited),
        ],
        "main's own commit is not listed as added"
    );
    assert_eq!((cmp.only_left, cmp.only_right), (3, 3));
    let dropped = cmp.pairs.iter().position(|p| p.kind == PairKind::Dropped);
    let dropped = dropped.expect("a dropped pair");
    assert_eq!(cmp.commits[dropped].only, OnlyOn::Left);
    assert_eq!(cmp.pairs[dropped].new, None);
    // All changes: the two tips' exact difference.
    let files: Vec<String> = cmp
        .files
        .iter()
        .map(|f| f.path.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(files, vec!["g.txt", "long.txt", "main.txt", "x.txt"]);

    // An edited commit shows its interdiff.
    let edited = cmp
        .pairs
        .iter()
        .find(|p| p.kind == PairKind::Edited)
        .expect("an edited pair");
    let (old, new) = (edited.old.clone().unwrap(), edited.new.clone().unwrap());
    let backend = backend(&repo);
    let focus = backend
        .compare_interdiff(repo.path(), &old, &new, &CancelToken::new())
        .expect("interdiff");
    assert!(focus.interdiff);
    let files: Vec<FileRow> = focus
        .files
        .iter()
        .map(|f| (f.change, f.path.clone(), f.stats))
        .collect();
    // Same message, so only the file whose patch changed.
    assert_eq!(
        files,
        vec![(Change::Modified, PathBuf::from("long.txt"), Some((1, 1)))]
    );
    let target = focus.target(&focus.files[0]);
    assert_eq!(target.kind, DiffKind::Interdiff);
    let diff = backend
        .diff(repo.path(), &target, None, &CancelToken::new())
        .expect("diff");
    let changed: Vec<(LineKind, String)> = diff
        .lines(0, diff.line_count())
        .filter(|l| matches!(l.kind, LineKind::Added | LineKind::Removed))
        .map(|l| (l.kind, String::from_utf8_lossy(l.text).into_owned()))
        .collect();
    assert_eq!(
        changed,
        vec![
            (LineKind::Removed, "+five".to_owned()),
            (LineKind::Added, "+FIVE".to_owned()),
        ]
    );

    // Without a default branch the sides' own commits are paired.
    let cmp = versions(&repo, "old", "topic", None);
    let subjects: Vec<String> = cmp.commits.iter().map(|c| c.subject.clone()).collect();
    assert!(subjects.contains(&"Main moves on".to_owned()));
    assert!(subjects.contains(&"Add x".to_owned()));

    // The working copy is not a version.
    let request = CompareRequest {
        left: "old".to_owned(),
        right: CompareSide::WorkingCopy,
        mode: Some(CompareMode::Versions),
    };
    assert!(backend
        .compare_versions(repo.path(), &request, None, &CancelToken::new())
        .is_err());
}

#[test]
fn a_reworded_commit_lists_its_message() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "Base");
    repo.commit("b.txt", "b\n", "Add b\n\nFirst body");
    repo.branch("before");
    repo.git(&["commit", "--amend", "--quiet", "-m", "Add b\n\nSecond body"]);
    // Both versions are on main itself: the commits only on each side.
    let cmp = versions(&repo, "before", "main", Some("main"));
    let listed = kinds(&cmp);
    assert_eq!(listed, vec![("Add b".to_owned(), PairKind::Edited)]);
    let pair = &cmp.pairs[0];
    let focus = backend(&repo)
        .compare_interdiff(
            repo.path(),
            pair.old.as_deref().unwrap(),
            pair.new.as_deref().unwrap(),
            &CancelToken::new(),
        )
        .expect("interdiff");
    assert_eq!(focus.files.len(), 1);
    assert_eq!(focus.files[0].path, PathBuf::from(MESSAGE_PATH));
    let diff = backend(&repo)
        .diff(
            repo.path(),
            &focus.target(&focus.files[0]),
            None,
            &CancelToken::new(),
        )
        .expect("diff");
    let texts: Vec<String> = diff
        .lines(0, diff.line_count())
        .filter(|l| l.kind == LineKind::Added)
        .map(|l| String::from_utf8_lossy(l.text).trim().to_owned())
        .collect();
    assert_eq!(texts, vec!["Second body"]);
}

#[test]
fn runtime_focuses_an_edited_pair_and_diffs_it() {
    let repo = rebased();
    repo.git(&["remote", "add", "origin", "https://example.invalid/r.git"]);
    let (mut rt, key) = open(&repo);
    rt.open_compare(
        &key,
        CompareRequest {
            left: "old".to_owned(),
            right: CompareSide::Rev("topic".to_owned()),
            mode: Some(CompareMode::Versions),
        },
    );
    let loaded = |rt: &gitbello_core::runtime::Runtime| {
        rt.repo(&key)
            .and_then(|s| s.compare())
            .is_some_and(|c| !c.is_loading() && c.comparison().is_some())
    };
    poll_until(&mut rt, |rt, _| loaded(rt));
    let state = rt.repo(&key).unwrap().compare().unwrap();
    let cmp = state.comparison().unwrap();
    assert_eq!(cmp.pairs.len(), 4, "main is the default branch");
    let index = cmp
        .pairs
        .iter()
        .position(|p| p.kind == PairKind::Edited)
        .unwrap();
    let oid = cmp.commits[index].oid.clone();
    rt.focus_compare_commit(&key, Some(&oid));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.compare())
            .is_some_and(|c| !c.focus_loading() && c.shown_comparison().is_some())
    });
    let state = rt.repo(&key).unwrap().compare().unwrap();
    assert!(state.shown_comparison().unwrap().interdiff);
    assert_eq!(state.shown_count(), 1);
    assert!(state.focus_details().is_some());
    rt.select_compare_file(&key, Some(Path::new("long.txt")), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.compare_diff())
            .is_some_and(|d| d.diff().is_some())
    });
    let diff = rt.repo(&key).unwrap().compare_diff().unwrap();
    assert_eq!(diff.target().kind, DiffKind::Interdiff);
    assert_eq!(diff.diff().unwrap().additions, 1);
    // Restoring a patch into the working copy makes no sense.
    assert!(rt
        .restore_compare_files(&key, &[PathBuf::from("long.txt")], OnlyOn::Left)
        .is_none());
    // A kept commit shows its own files.
    let same = cmp_index(&rt, &key, PairKind::Same);
    rt.focus_compare_commit(&key, Some(&same));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.compare())
            .is_some_and(|c| !c.focus_loading() && c.shown_comparison().is_some())
    });
    let shown = rt
        .repo(&key)
        .unwrap()
        .compare()
        .unwrap()
        .shown_comparison()
        .unwrap();
    assert!(!shown.interdiff);
    assert_eq!(shown.files[0].path, PathBuf::from("e.txt"));
}

fn cmp_index(rt: &gitbello_core::runtime::Runtime, key: &Path, kind: PairKind) -> String {
    let cmp = rt
        .repo(key)
        .and_then(|s| s.compare())
        .and_then(|c| c.comparison())
        .expect("a loaded comparison");
    let index = cmp
        .pairs
        .iter()
        .position(|p| p.kind == kind)
        .expect("a pair of that kind");
    cmp.commits[index].oid.clone()
}
