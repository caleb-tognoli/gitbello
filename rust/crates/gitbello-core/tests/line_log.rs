//! The history of a range of lines on real repositories (`git log -L`),
//! and carrying a range through a real diff.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::diff::parse_diff;
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::line_log::{map_range, Direction, LineCommit, LineRange};
use gitbello_core::repo::Change;
use support::TestRepo;

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn range(a: u32, b: u32) -> LineRange {
    LineRange::new(a, b).expect("range")
}

fn line_log(repo: &TestRepo, start: &str, path: &str, lines: LineRange) -> Vec<LineCommit> {
    let mut commits = Vec::new();
    backend(repo)
        .line_log(
            repo.path(),
            start,
            Path::new(path),
            lines,
            &CancelToken::new(),
            &mut |commit| commits.push(commit),
        )
        .expect("line log");
    commits
}

fn subjects(commits: &[LineCommit]) -> Vec<&str> {
    commits.iter().map(|c| c.commit.subject.as_str()).collect()
}

const LOGIN: &str = "fn login() {\n    auth()\n}\n";
const RETRY: &str = "fn login() {\n    retry(auth)\n}\n";

/// `login()` is added, edited, pushed down by five unrelated lines and
/// moved to a folder with a space and a non-ASCII letter in its name.
fn moved_function() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("login.rs", &format!("a\nb\n{LOGIN}z\n"), "Add login");
    repo.commit("login.rs", &format!("a\nb\n{RETRY}z\n"), "Retry auth");
    repo.commit(
        "login.rs",
        &format!("1\n2\n3\n4\n5\na\nb\n{RETRY}z\n"),
        "Add lines above",
    );
    repo.commit("other.rs", "x\n", "Unrelated");
    repo.git(&["rm", "--quiet", "login.rs"]);
    repo.commit(
        "src è/auth login.rs",
        &format!("1\n2\n3\n4\n5\na\nB\n{RETRY}z\nend\n"),
        "Move and edit around",
    );
    repo
}

#[test]
fn follows_the_lines_through_edits_around_them_and_a_rename() {
    let repo = moved_function();
    let commits = line_log(&repo, "HEAD", "src è/auth login.rs", range(8, 10));
    assert_eq!(subjects(&commits), ["Retry auth", "Add login"]);

    let retry = &commits[0];
    let file = &retry.commit.files[0];
    assert_eq!(file.change, Change::Modified);
    assert_eq!(file.path, PathBuf::from("login.rs"));
    assert_eq!(file.stats, Some((1, 1)));
    assert_eq!(retry.range, Some(range(3, 5)));
    assert_eq!(retry.parent_range, Some(range(3, 5)));
    assert_eq!(retry.commit.author, "Ada Lövelace");
    let diff = parse_diff(&retry.patch).expect("patch");
    assert_eq!((diff.additions, diff.deletions), (1, 1));

    let added = &commits[1];
    assert_eq!(added.commit.files[0].change, Change::Added);
    assert_eq!(added.parent_range, None);
    assert_eq!(added.range, Some(range(3, 5)));
}

#[test]
fn a_commit_that_moves_the_lines_names_both_files() {
    let repo = moved_function();
    // The range takes `B`, edited by the commit that moved the file.
    let commits = line_log(&repo, "HEAD", "src è/auth login.rs", range(7, 8));
    assert_eq!(subjects(&commits), ["Move and edit around", "Add login"]);
    let file = &commits[0].commit.files[0];
    assert_eq!(file.change, Change::Renamed);
    assert_eq!(file.path, PathBuf::from("src è/auth login.rs"));
    assert_eq!(file.original_path, Some(PathBuf::from("login.rs")));
    assert_eq!(commits[0].range, Some(range(7, 8)));
    assert_eq!(commits[0].parent_range, Some(range(7, 8)));
}

#[test]
fn starts_from_any_commit() {
    let repo = moved_function();
    let commits = line_log(&repo, "HEAD~3", "login.rs", range(4, 4));
    assert_eq!(subjects(&commits), ["Retry auth", "Add login"]);
}

#[test]
fn a_branch_merged_in_lists_its_commit() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "a\nb\nc\nd\ne\n", "Add");
    repo.branch("side");
    repo.commit("f.txt", "a\nb\nc\nd\nE\n", "Main edit");
    repo.checkout("side");
    repo.commit("f.txt", "A\nb\nc\nd\ne\n", "Side edit");
    repo.checkout("main");
    repo.merge("side", "Merge side");
    let commits = line_log(&repo, "HEAD", "f.txt", range(1, 2));
    assert_eq!(subjects(&commits), ["Side edit", "Add"]);
    let commits = line_log(&repo, "HEAD", "f.txt", range(5, 5));
    assert_eq!(subjects(&commits), ["Main edit", "Add"]);
}

#[test]
fn a_merge_that_resolved_the_lines_is_listed_unread() {
    let repo = TestRepo::init();
    repo.commit(
        "f.txt", "a
b
c
", "Add",
    );
    repo.branch("side");
    repo.commit(
        "f.txt",
        "a
MAIN
c
",
        "Main edit",
    );
    repo.checkout("side");
    repo.commit(
        "f.txt",
        "a
SIDE
c
",
        "Side edit",
    );
    repo.checkout("main");
    let _ = repo.try_git(&["merge", "--no-edit", "side"]);
    repo.commit(
        "f.txt",
        "a
RESOLVED
c
",
        "Merge side",
    );
    let commits = line_log(&repo, "HEAD", "f.txt", range(2, 2));
    let mut listed = subjects(&commits);
    listed[1..3].sort_unstable();
    assert_eq!(listed, ["Merge side", "Main edit", "Side edit", "Add"]);
    assert!(commits[0].is_unread_merge());
    assert!(commits[1..].iter().all(|c| !c.is_unread_merge()));
}

#[test]
fn an_unborn_branch_has_no_history() {
    let repo = TestRepo::init();
    assert!(line_log(&repo, "HEAD", "f.txt", range(1, 1)).is_empty());
}

#[test]
fn lines_past_the_end_are_an_error() {
    let repo = moved_function();
    let err = backend(&repo)
        .line_log(
            repo.path(),
            "HEAD",
            Path::new("other.rs"),
            range(5, 9),
            &CancelToken::new(),
            &mut |_| {},
        )
        .expect_err("past the end");
    assert_ne!(err.kind, GitErrorKind::Cancelled);
}

#[test]
fn a_revision_is_never_a_flag() {
    let repo = moved_function();
    let err = backend(&repo)
        .line_log(
            repo.path(),
            "--all",
            Path::new("other.rs"),
            range(1, 1),
            &CancelToken::new(),
            &mut |_| {},
        )
        .expect_err("flag");
    assert_eq!(err.kind, GitErrorKind::UnknownRevision);
}

#[test]
fn a_cancel_stops_it() {
    let repo = moved_function();
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = backend(&repo)
        .line_log(
            repo.path(),
            "HEAD",
            Path::new("other.rs"),
            range(1, 1),
            &cancel,
            &mut |_| {},
        )
        .expect_err("cancelled");
    assert_eq!(err.kind, GitErrorKind::Cancelled);
}

#[test]
fn a_working_copy_range_maps_back_to_head() {
    let repo = moved_function();
    let path = "src è/auth login.rs";
    // Two lines added at the top, `retry(auth)` replaced, a new line at the end.
    repo.write(
        path,
        "new\nnew\n1\n2\n3\n4\n5\na\nB\nfn login() {\n    retry(auth, 3)\n}\nz\nend\nmore\n",
    );
    let out = repo.git(&["diff", "--no-color", "HEAD", "--", path]);
    let diff = parse_diff(out.as_bytes()).expect("diff");
    // The function in the working copy (10-12) is lines 8-10 of HEAD.
    assert_eq!(
        map_range(&diff, range(10, 12), Direction::Back),
        Some(range(8, 10))
    );
    // The edited line alone is the line it replaced.
    assert_eq!(
        map_range(&diff, range(11, 11), Direction::Back),
        Some(range(9, 9))
    );
    // Lines only in the working copy have no history.
    assert_eq!(map_range(&diff, range(1, 2), Direction::Back), None);
    assert_eq!(map_range(&diff, range(15, 15), Direction::Back), None);
    // And forward: HEAD's function is where the working copy has it.
    assert_eq!(
        map_range(&diff, range(8, 10), Direction::Forward),
        Some(range(10, 12))
    );
}
