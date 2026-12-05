//! Which line diff the app's diffs run: the repository's `diff.algorithm`,
//! or histogram when it is unset, in Changes, History, the counts and the
//! draft alike.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, DiffAlgorithm, GitBackend};
use gitbello_core::diff::{CommitSide, DiffKind, DiffTarget, FileDiff, LineKind};
use gitbello_core::git::CancelToken;
use gitbello_core::runtime::{DraftStatus, Runtime};
use support::rt::{open, poll_until};
use support::TestRepo;

const FILE: &str = "src/lib.rs";

/// Four functions; [`NEW`] inserts `middle` before `third` and drops
/// `fourth`, whose lines look like `middle`'s. Myers pairs their stray
/// braces and blank lines into one jumble; histogram shows `middle` added
/// in one block and `fourth` removed in another.
const OLD: &str = "fn first() {\n    total\n\n}\n\nfn second() {\n    return total;\n\n}\n\nfn third() {\n    for item in items {\n    {\n}\n\nfn fourth() {\n    {\n    if done {\n    total\n    }\n    {\n    {\n    let total = 0;\n}\n\n";
const NEW: &str = "fn first() {\n    total\n\n}\n\nfn second() {\n    return total;\n\n}\n\nfn middle() {\n    let total = 0;\n\n    log(total);\n    }\n    return total;\n    return total;\n}\n\nfn third() {\n    for item in items {\n    {\n}\n\n";

/// The inserted function's lines, as History and Changes show them.
const MIDDLE: &[&str] = &[
    "fn middle() {",
    "    let total = 0;",
    "",
    "    log(total);",
    "    }",
    "    return total;",
    "    return total;",
    "}",
    "",
];

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

/// `OLD` committed and `NEW` in the working tree, with `diff.algorithm`
/// set to `algorithm` when given.
fn repo_with_config(algorithm: Option<&str>) -> TestRepo {
    let repo = TestRepo::init();
    if let Some(algorithm) = algorithm {
        repo.git(&["config", "diff.algorithm", algorithm]);
    }
    repo.commit(FILE, OLD, "old");
    repo.write(FILE, NEW);
    repo
}

fn unstaged(repo: &TestRepo) -> FileDiff {
    let target = DiffTarget {
        kind: DiffKind::Unstaged,
        path: PathBuf::from(FILE),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    };
    backend(repo)
        .diff(repo.path(), &target, None, &CancelToken::new())
        .expect("the Changes diff")
}

/// Commits the working tree's `NEW` and returns History's diff of it.
fn committed(repo: &TestRepo) -> (String, FileDiff) {
    let parent = repo.head();
    repo.git(&["commit", "-q", "-am", "new"]);
    let oid = repo.head();
    let target = DiffTarget {
        kind: DiffKind::Commit,
        path: PathBuf::from(FILE),
        original_path: None,
        commit: Some(CommitSide {
            oid: oid.clone(),
            parent: Some(parent),
        }),
        ignore_whitespace: false,
    };
    let diff = backend(repo)
        .diff(repo.path(), &target, None, &CancelToken::new())
        .expect("History's diff");
    (oid, diff)
}

/// The runs of changed lines, each as `+text` / `-text` lines.
fn blocks(diff: &FileDiff) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut open_block = false;
    for line in diff.lines(0, usize::MAX) {
        let mark = match line.kind {
            LineKind::Added => "+",
            LineKind::Removed => "-",
            _ => {
                open_block = false;
                continue;
            }
        };
        let text = format!("{mark}{}", String::from_utf8_lossy(line.text).trim_end());
        match out.last_mut() {
            Some(block) if open_block => block.push(text),
            _ => out.push(vec![text]),
        }
        open_block = true;
    }
    out
}

fn added_middle() -> Vec<String> {
    MIDDLE.iter().map(|l| format!("+{l}")).collect()
}

fn counts(diff: &FileDiff) -> (u32, u32) {
    let mut out = (0, 0);
    for line in diff.lines(0, usize::MAX) {
        match line.kind {
            LineKind::Added => out.0 += 1,
            LineKind::Removed => out.1 += 1,
            _ => {}
        }
    }
    out
}

#[test]
fn an_inserted_function_is_one_added_block_in_changes_and_history() {
    let repo = repo_with_config(None);
    let changes = unstaged(&repo);
    let changes_blocks = blocks(&changes);
    assert_eq!(changes_blocks.len(), 2, "{changes_blocks:?}");
    assert_eq!(changes_blocks[0], added_middle());
    assert!(changes_blocks[1].iter().all(|l| l.starts_with('-')));
    // The Changes list's counts are the shown hunks'.
    let numstat = backend(&repo)
        .unstaged_numstat(repo.path(), &CancelToken::new())
        .expect("numstat");
    let (added, removed) = counts(&changes);
    assert_eq!(numstat, vec![(PathBuf::from(FILE), added, removed)]);

    let (oid, history) = committed(&repo);
    assert_eq!(blocks(&history), changes_blocks);
    let details = backend(&repo)
        .commit_details(repo.path(), &oid, &CancelToken::new())
        .expect("details");
    assert_eq!((details.additions, details.deletions), (added, removed));
}

#[test]
fn a_set_diff_algorithm_is_respected_in_changes_and_history() {
    // Myers: the jumble, in History too (diff-tree ignores the config by
    // itself, so the app passes it).
    let repo = repo_with_config(Some("myers"));
    let changes = blocks(&unstaged(&repo));
    assert!(changes.len() > 2, "{changes:?}");
    assert!(!changes.contains(&added_middle()));
    let (_, history) = committed(&repo);
    assert_eq!(blocks(&history), changes);

    // Patience (no draft port) reaches History as git's own run of it.
    let repo = repo_with_config(Some("Patience"));
    let parent = repo.head();
    let (oid, history) = committed(&repo);
    let git = repo.git(&[
        "diff",
        "--diff-algorithm=patience",
        "--unified=3",
        &parent,
        &oid,
    ]);
    let git_changed: Vec<String> = git
        .lines()
        .skip_while(|l| !l.starts_with("@@"))
        .filter(|l| l.starts_with('+') || l.starts_with('-'))
        .map(|l| l.trim_end().to_owned())
        .collect();
    assert_eq!(blocks(&history).concat(), git_changed);
}

#[test]
fn an_unknown_diff_algorithm_passes_no_flag() {
    assert_eq!(DiffAlgorithm::from_config(None), DiffAlgorithm::Histogram);
    assert_eq!(
        DiffAlgorithm::from_config(Some("Default")),
        DiffAlgorithm::Myers
    );
    assert_eq!(
        DiffAlgorithm::from_config(Some("MINIMAL")),
        DiffAlgorithm::Minimal
    );
    assert_eq!(
        DiffAlgorithm::from_config(Some("fast")),
        DiffAlgorithm::Unknown
    );
    assert_eq!(DiffAlgorithm::Unknown.arg(), None);

    // git's porcelain diff refuses such a config whatever the app passes;
    // History's plumbing ignores it, and still loads without a flag.
    let repo = repo_with_config(None);
    let (_, before) = committed(&repo);
    repo.git(&["config", "diff.algorithm", "fast"]);
    let cancel = CancelToken::new();
    assert_eq!(
        backend(&repo).diff_algorithm(repo.path(), &cancel),
        DiffAlgorithm::Unknown
    );
    let oid = repo.head();
    let parent = repo.git(&["rev-parse", "HEAD^"]).trim().to_owned();
    let target = DiffTarget {
        kind: DiffKind::Commit,
        path: PathBuf::from(FILE),
        original_path: None,
        commit: Some(CommitSide {
            oid,
            parent: Some(parent),
        }),
        ignore_whitespace: false,
    };
    let history = backend(&repo)
        .diff(repo.path(), &target, None, &cancel)
        .expect("History's diff without a flag");
    // diff-tree on its own runs Myers: the jumble, not histogram's blocks.
    assert_ne!(blocks(&history), blocks(&before));
    assert!(!blocks(&history).is_empty());
}

fn draft_status(rt: &Runtime, key: &Path) -> DraftStatus {
    rt.repo(key).map(|s| s.draft_status()).unwrap_or_default()
}

/// Opens the repository, selects the file in Changes and waits for its
/// draft.
fn draft_of(repo: &TestRepo) -> DraftStatus {
    let (mut rt, key) = open(repo);
    rt.select_change(&key, Path::new(FILE), false);
    poll_until(&mut rt, |rt, _| draft_status(rt, &key).ready);
    draft_status(&rt, &key)
}

#[test]
fn a_fresh_draft_matches_git_with_the_repositorys_algorithm() {
    for (config, matches) in [
        (None, true),
        (Some("histogram"), true),
        (Some("myers"), true),
        (Some("minimal"), true),
        // Not ported: the draft cannot say it matches.
        (Some("patience"), false),
    ] {
        let status = draft_of(&repo_with_config(config));
        assert!(status.error.is_none(), "{config:?}: {:?}", status.error);
        assert_eq!(status.matches_git, matches, "{config:?}");
    }
}
