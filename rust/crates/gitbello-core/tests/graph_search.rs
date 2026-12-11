//! History search over real graph loads: following a load in
//! progress, cancelling, whole messages and paths through git, and through
//! the runtime (new queries, graph reloads, only the matches).

use crate::support;

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use gitbello_core::graph::{
    CommitMatcher, CommitSearch, GraphLoader, HistoryFilter, HistoryQuery, HistoryScope,
    SegmentKind, SEARCH_CHUNK_ROWS,
};
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{open, poll_until};
use support::TestRepo;

/// A fast-import stream of `commits` linear commits, "Change N", by three
/// authors in turn.
fn linear_history(commits: usize) -> String {
    let mut out = String::new();
    for i in 1..=commits {
        let time = 1_700_000_000 + i as i64 * 60;
        let author = [
            "Ada <ada@example.com>",
            "Grace <grace@navy.mil>",
            "Linus <linus@kernel.org>",
        ][i % 3];
        _ = writeln!(out, "commit refs/heads/main\nmark :{i}");
        _ = writeln!(out, "author {author} {time} +0000");
        _ = writeln!(out, "committer {author} {time} +0000");
        let msg = format!("Change {i}");
        _ = writeln!(out, "data {}\n{msg}", msg.len());
        if i > 1 {
            _ = writeln!(out, "from :{}", i - 1);
        }
        _ = writeln!(
            out,
            "M 644 inline f.txt\ndata {}\n{i}\n",
            i.to_string().len() + 1
        );
    }
    out
}

/// A text search over `loader`'s graph.
fn text_search(query: &str, loader: &GraphLoader) -> Option<CommitSearch> {
    CommitSearch::new(&HistoryQuery::text(query), loader.reader())
}

/// Runs `search` to the end on this thread, following the load, with its
/// git passes in `repo`.
fn finish(search: &CommitSearch, repo: &TestRepo) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !search.is_done() {
        search.run_now(Some((repo.runner(), repo.path())));
        assert!(Instant::now() < deadline, "search did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn search_follows_a_load_in_progress_and_matches_a_full_scan() {
    let repo = TestRepo::init();
    let commits = 2 * SEARCH_CHUNK_ROWS + 300;
    repo.fast_import(&linear_history(commits));
    let loader = GraphLoader::start(repo.runner().clone(), repo.path().to_path_buf());
    // Started right away, so (on most runs) rows are still arriving.
    let search = text_search("change 1", &loader).expect("a query");
    finish(&search, &repo);
    assert_eq!(search.searched(), commits);

    let mut expected = Vec::new();
    let index = loader.index();
    CommitMatcher::new("change 1")
        .expect("a query")
        .scan(&index, 0..commits, &mut expected);
    let expected: Vec<usize> = expected.iter().map(|&row| row as usize).collect();
    assert_eq!(search.match_count(), expected.len());
    assert_eq!(search.matches(0, usize::MAX), expected);
    // Newest first: "Change 8492" ... down to "Change 1".
    assert_eq!(
        index
            .commit(*expected.last().expect("matches"))
            .map(|c| c.subject),
        Some("Change 1")
    );

    // Stepping wraps around and works from rows that are not matches.
    let first = expected[0];
    let last = *expected.last().expect("matches");
    assert_eq!(search.next_match(last, true), Some(first));
    assert_eq!(search.next_match(first, false), Some(last));
    assert_eq!(search.next_match(first, true), Some(expected[1]));
    assert_eq!(search.next_match(first + 1, false), Some(first));
    assert_eq!(search.match_index(expected[1]), Some(1));
    assert!(search.is_match(first));
    assert!(!search.is_match(first + 1) || expected.contains(&(first + 1)));

    // Authors and hash prefixes.
    let grace = text_search("NAVY.MIL", &loader).expect("a query");
    finish(&grace, &repo);
    assert_eq!(
        grace.match_count(),
        (1..=commits).filter(|i| i % 3 == 1).count()
    );
    let hash = index.commit(5).expect("row 5").hash_hex();
    let by_hash = text_search(&hash[..8], &loader).expect("a query");
    finish(&by_hash, &repo);
    assert_eq!(by_hash.matches(0, 10), [5]);
}

#[test]
fn a_cancelled_search_stops() {
    let repo = TestRepo::init();
    repo.fast_import(&linear_history(50));
    let loader = GraphLoader::start(repo.runner().clone(), repo.path().to_path_buf());
    let search = text_search("change", &loader).expect("a query");
    search.cancel();
    search.run_now(None);
    assert_eq!(search.searched(), 0);
    assert_eq!(search.match_count(), 0);
    assert!(text_search("  ", &loader).is_none());
}

fn search_changed(events: &[RuntimeEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::SearchChanged { .. }))
}

#[test]
fn runtime_searches_reruns_after_a_reload_and_clears() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "1\n", "Add parser");
    repo.commit("a.txt", "2\n", "Fix typo");
    repo.commit("a.txt", "3\n", "Parser: handle tabs");
    let (mut rt, key) = open(&repo);
    let done = |rt: &gitbello_core::runtime::Runtime| {
        rt.repo(&key)
            .and_then(|s| s.search())
            .is_some_and(CommitSearch::is_done)
    };

    rt.search_commits(&key, "PARSER");
    let events = poll_until(&mut rt, |rt, _| done(rt));
    assert!(search_changed(&events));
    let search = rt.repo(&key).and_then(|s| s.search()).expect("a search");
    assert_eq!(search.matches(0, 10), [0, 2]);
    assert_eq!(rt.repo(&key).map(|s| s.search_query()), Some("PARSER"));

    // A new commit reloads the graph; the search runs again on it.
    repo.commit("a.txt", "4\n", "Parser docs");
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        done(rt)
            && rt
                .repo(&key)
                .and_then(|s| s.search())
                .is_some_and(|s| s.match_count() == 3)
    });
    let search = rt.repo(&key).and_then(|s| s.search()).expect("a search");
    assert_eq!(search.matches(0, 10), [0, 1, 3]);

    // A blank query ends the search, and says so.
    rt.search_commits(&key, "");
    let events = poll_until(&mut rt, |_, ev| search_changed(ev));
    assert!(search_changed(&events));
    assert!(rt.repo(&key).and_then(|s| s.search()).is_none());
}

/// A finished load of `repo`'s current branch.
fn loaded(repo: &TestRepo) -> GraphLoader {
    let loader = GraphLoader::start(repo.runner().clone(), repo.path().to_path_buf());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !loader.progress().is_finished() {
        assert!(Instant::now() < deadline, "load did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    loader
}

fn search(repo: &TestRepo, loader: &GraphLoader, text: &str, paths: &[&str]) -> Vec<usize> {
    let query = HistoryQuery {
        text: text.to_owned(),
        paths: paths.iter().map(|p| (*p).to_owned()).collect(),
        ..Default::default()
    };
    let search = CommitSearch::new(&query, loader.reader()).expect("a query");
    finish(&search, repo);
    assert!(search.pass_error().is_none(), "{:?}", search.pass_error());
    search.matches(0, usize::MAX)
}

#[test]
fn short_hashes_match_only_when_nothing_else_does() {
    let repo = TestRepo::init();
    // Several chunks, so the rule holds across the scan.
    let commits = 2 * SEARCH_CHUNK_ROWS + 300;
    repo.fast_import(&linear_history(commits));
    let loader = loaded(&repo);
    let (hashes, subjects): (Vec<String>, Vec<String>) = {
        let index = loader.index();
        (0..index.row_count())
            .map(|row| {
                let commit = index.commit(row).expect("a row");
                let hex: String = commit.hash.iter().map(|b| format!("{b:02x}")).collect();
                (hex, commit.subject.to_lowercase())
            })
            .unzip()
    };
    let with_prefix = |prefix: &str| -> Vec<usize> {
        (0..hashes.len())
            .filter(|&row| hashes[row].starts_with(prefix))
            .collect()
    };

    // Three hex characters no subject, author or email has ("Change N" by
    // Ada, Grace and Linus): the commits whose hash starts with them, from
    // every chunk.
    let row = (SEARCH_CHUNK_ROWS + 10..hashes.len())
        .find(|&row| {
            let prefix = &hashes[row][..3];
            prefix.bytes().any(|b| b.is_ascii_alphabetic()) && !["ada", "ace"].contains(&prefix)
        })
        .expect("a hash starting with a letter");
    let prefix = hashes[row][..3].to_owned();
    let found = search(&repo, &loader, &prefix.to_uppercase(), &[]);
    assert!(found.contains(&row), "{prefix}: {found:?}");
    assert_eq!(found, with_prefix(&prefix), "{prefix}");
    // Two characters too.
    assert_eq!(
        search(&repo, &loader, &prefix[..2], &[]),
        with_prefix(&prefix[..2])
    );

    // A short hex text subjects have: only the subjects, though some
    // hashes start with it.
    let subject_rows: Vec<usize> = (0..subjects.len())
        .filter(|&row| subjects[row].contains('1'))
        .collect();
    assert!(with_prefix("1")
        .iter()
        .any(|row| !subject_rows.contains(row)));
    assert_eq!(search(&repo, &loader, "1", &[]), subject_rows);
    assert_eq!(
        search(&repo, &loader, "e", &[]),
        (0..hashes.len()).collect::<Vec<_>>(),
        "every subject has an e"
    );

    // Not hex: no hash matches.
    assert!(search(&repo, &loader, "zz", &[]).is_empty());
}

#[test]
fn the_text_matches_whole_messages() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "1\n", "Add parser\n\nIt reads the Widget format.");
    repo.commit("a.txt", "2\n", "Fix typo");
    repo.commit("a.txt", "3\n", "Widget docs");
    let loader = loaded(&repo);
    // Rows newest first: 0 "Widget docs", 1 "Fix typo", 2 "Add parser".
    assert_eq!(search(&repo, &loader, "widget", &[]), [0, 2]);
    assert_eq!(search(&repo, &loader, "WIDGET FORMAT", &[]), [2]);
    assert_eq!(
        search(&repo, &loader, "nothing like it", &[]),
        Vec::<usize>::new()
    );
}

#[test]
fn paths_match_the_commits_that_touched_them() {
    let repo = TestRepo::init();
    repo.commit("src/app/main.gd", "1\n", "Start the app");
    repo.commit("docs/guide.md", "1\n", "Write the guide");
    repo.commit("src/app/main.gd", "2\n", "Fix the app");
    repo.commit("src/core/lib.rs", "1\n", "Add the core");
    repo.git(&["rm", "--quiet", "docs/guide.md"]);
    repo.git(&["commit", "--quiet", "-m", "Drop the guide"]);
    let loader = loaded(&repo);
    // Rows: 0 Drop the guide, 1 Add the core, 2 Fix the app, 3 Write the
    // guide, 4 Start the app.
    assert_eq!(search(&repo, &loader, "", &["src/app/"]), [2, 4]);
    assert_eq!(search(&repo, &loader, "", &["src/app"]), [2, 4], "no slash");
    assert_eq!(search(&repo, &loader, "", &["src"]), [1, 2, 4]);
    assert_eq!(search(&repo, &loader, "", &["*.md"]), [0, 3], "a glob");
    assert_eq!(
        search(&repo, &loader, "", &["docs/guide.md"]),
        [0, 3],
        "a deleted file"
    );
    assert_eq!(
        search(&repo, &loader, "", &["src/core", "docs"]),
        [0, 1, 3],
        "any of several paths"
    );
    assert_eq!(
        search(&repo, &loader, "fix", &["src/app/"]),
        [2],
        "text and path"
    );
    assert_eq!(
        search(&repo, &loader, "fix", &["docs"]),
        Vec::<usize>::new()
    );
    assert_eq!(
        search(&repo, &loader, "", &["nowhere/"]),
        Vec::<usize>::new()
    );
}

#[test]
fn paths_are_read_from_the_top_of_the_worktree() {
    let repo = TestRepo::init();
    repo.commit("a b/ü.txt", "1\n", "Add a file with spaces and ü");
    repo.commit("other.txt", "1\n", "Other");
    let loader = loaded(&repo);
    assert_eq!(search(&repo, &loader, "", &["a b/ü.txt"]), [1]);
    assert_eq!(search(&repo, &loader, "", &["a b\\"]), [1], "backslashes");
}

fn only_matches_shown(rt: &Runtime, key: &std::path::Path) -> Option<Vec<String>> {
    let state = rt.repo(key)?;
    let filter = state.history_filter()?;
    let index = filter.index();
    Some(
        (0..filter.row_count())
            .map(|row| index.subject(row).to_owned())
            .collect(),
    )
}

#[test]
fn only_matches_shows_the_matches_linked_over_the_rest() {
    let repo = TestRepo::init();
    repo.commit("src/app.gd", "1\n", "Start the app");
    repo.commit("README.md", "1\n", "Readme");
    repo.commit(
        "src/app.gd",
        "2\n",
        "Fix the app\n\nAlso mentions the readme.",
    );
    let (mut rt, key) = open(&repo);
    rt.set_history_only_matches(true);
    rt.search_history(
        &key,
        HistoryQuery {
            text: String::new(),
            paths: vec!["src".into()],
            ..Default::default()
        },
    );
    let events = poll_until(&mut rt, |rt, _| only_matches_shown(rt, &key).is_some());
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::GraphReset { .. })));
    assert_eq!(
        only_matches_shown(&rt, &key),
        Some(vec!["Fix the app".into(), "Start the app".into()])
    );
    assert!(!rt.history_filter_pending(&key));
    let state = rt.repo(&key).expect("repo");
    let (rows, progress) = state.history_progress().expect("rows");
    assert_eq!((rows, progress.is_finished()), (2, true));
    let index = state.history_index().expect("index");
    let layouts = index.layouts(0, 2);
    let out = layouts[0]
        .segments
        .iter()
        .find(|s| s.kind == SegmentKind::Out)
        .expect("an edge to the parent");
    assert!(out.gap, "the edge skips Readme");
    drop(index);
    assert!(state.history_is_match(1));
    assert_eq!(state.history_match_index(1), Some(1));
    assert_eq!(state.history_next_match(1, true, 2), Some(0), "wraps");
    assert!(state.history_match_overview(2, 4).is_empty());

    // Another path: a new search, built again.
    rt.search_history(
        &key,
        HistoryQuery {
            text: String::new(),
            paths: vec!["src".into(), "README.md".into()],
            ..Default::default()
        },
    );
    poll_until(&mut rt, |rt, _| {
        only_matches_shown(rt, &key).is_some_and(|rows| rows.len() == 3)
    });

    // The message pass adds rows to a text search.
    rt.search_commits(&key, "readme");
    poll_until(&mut rt, |rt, _| {
        only_matches_shown(rt, &key) == Some(vec!["Fix the app".into(), "Readme".into()])
    });

    // Off: the whole history again.
    rt.set_history_only_matches(false);
    let events = poll_until(&mut rt, |rt, _| only_matches_shown(rt, &key).is_none());
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::GraphReset { .. })));
    // Showing every commit builds no list, so nothing is pending, search
    // or not.
    assert!(!rt.history_filter_pending(&key));
    let state = rt.repo(&key).expect("repo");
    assert!(state.search().is_some());
    assert_eq!(state.history_progress().map(|(rows, _)| rows), Some(3));
    assert!(state.history_is_match(1) && !state.history_is_match(2));

    // On again: pending until the list is built; then the search ends: the
    // whole history.
    rt.set_history_only_matches(true);
    assert!(rt.history_filter_pending(&key));
    poll_until(&mut rt, |rt, _| only_matches_shown(rt, &key).is_some());
    assert!(!rt.history_filter_pending(&key));
    rt.search_commits(&key, "");
    poll_until(&mut rt, |rt, _| only_matches_shown(rt, &key).is_none());
}

/// A finished load of `repo`'s current branch only.
fn loaded_current(repo: &TestRepo) -> GraphLoader {
    let loader = GraphLoader::start_scoped(
        repo.runner().clone(),
        repo.path().to_path_buf(),
        HistoryScope::CurrentBranch,
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !loader.progress().is_finished() {
        assert!(Instant::now() < deadline, "load did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    loader
}

/// A finished search: its rows, the commits named elsewhere and whether
/// the resolved commit is on no ref.
fn named(
    repo: &TestRepo,
    loader: &GraphLoader,
    text: &str,
    paths: &[&str],
) -> (Vec<usize>, Vec<String>, bool) {
    let query = HistoryQuery {
        text: text.to_owned(),
        paths: paths.iter().map(|p| (*p).to_owned()).collect(),
        ..Default::default()
    };
    let search = CommitSearch::new(&query, loader.reader()).expect("a query");
    finish(&search, repo);
    assert!(search.pass_error().is_none(), "{:?}", search.pass_error());
    (
        search.matches(0, usize::MAX),
        search.elsewhere(),
        search.unreachable(),
    )
}

#[test]
fn the_text_matches_revisions_links_and_ref_names() {
    let repo = TestRepo::init();
    let parser = repo.commit("a.txt", "1\n", "Add parser");
    repo.git(&["tag", "-a", "v0.8.2", "-m", "Release 0.8.2"]);
    repo.git(&["checkout", "--quiet", "-b", "feature-login"]);
    let login = repo.commit("login.txt", "1\n", "Login form");
    repo.checkout("main");
    let typo = repo.commit("a.txt", "2\n", "Fix typo");
    repo.commit("docs.txt", "1\n", "Widget docs");
    let lost = repo.commit("lost.txt", "1\n", "Lost work");
    repo.git(&["reset", "--hard", "--quiet", "HEAD~1"]);
    let current = loaded_current(&repo);
    // Rows: 0 "Widget docs", 1 "Fix typo", 2 "Add parser".
    let none: Vec<String> = Vec::new();

    // What git resolves: a tag (annotated, peeled), HEAD~1, a hash.
    assert_eq!(
        named(&repo, &current, "v0.8.2", &[]),
        (vec![2], none.clone(), false)
    );
    assert_eq!(
        named(&repo, &current, "HEAD~1", &[]),
        (vec![1], none.clone(), false)
    );
    assert_eq!(
        named(&repo, &current, &typo, &[]),
        (vec![1], none.clone(), false)
    );
    // A commit link on a host, with a query and a fragment.
    let link = format!("https://github.com/owner/repo/commit/{typo}?diff=split#top");
    assert_eq!(
        named(&repo, &current, &link, &[]),
        (vec![1], none.clone(), false)
    );
    let gitlab = format!("https://gitlab.com/g/r/-/commit/{}", &parser[..12]);
    assert_eq!(
        named(&repo, &current, &gitlab, &[]),
        (vec![2], none.clone(), false)
    );
    // Branch and tag names containing the text, any case.
    assert_eq!(
        named(&repo, &current, "V0.8", &[]),
        (vec![2], none.clone(), false)
    );
    assert_eq!(
        named(&repo, &current, "mai", &[]),
        (vec![0], none.clone(), false)
    );
    // Subjects still match beside names; text naming nothing only them.
    assert_eq!(
        named(&repo, &current, "fix", &[]),
        (vec![1], none.clone(), false)
    );
    assert_eq!(
        named(&repo, &current, "nothing", &[]),
        (vec![], none.clone(), false)
    );
    assert_eq!(
        named(&repo, &current, "--all", &[]),
        (vec![], none.clone(), false)
    );

    // Only on another branch: named, not listed.
    assert_eq!(
        named(&repo, &current, "feature-login", &[]),
        (vec![], vec![login.clone()], false)
    );
    assert_eq!(
        named(&repo, &current, "LOGIN", &[]),
        (vec![], vec![login.clone()], false)
    );
    assert_eq!(
        named(&repo, &current, &login[..10], &[]),
        (vec![], vec![login.clone()], false)
    );
    // On no branch or tag at all.
    assert_eq!(
        named(&repo, &current, "main@{1}", &[]),
        (vec![], none.clone(), true)
    );
    assert_eq!(
        named(&repo, &current, &lost, &[]),
        (vec![], none.clone(), true)
    );
    // With paths the path pass decides; nothing is reported elsewhere.
    assert_eq!(
        named(&repo, &current, "v0.8.2", &["a.txt"]),
        (vec![2], none.clone(), false)
    );
    assert_eq!(
        named(&repo, &current, "feature-login", &["a.txt"]),
        (vec![], none.clone(), false)
    );

    // Every branch: the other branch's commit is listed.
    let all = loaded(&repo);
    let (rows, elsewhere, unreachable) = named(&repo, &all, "feature-login", &[]);
    assert_eq!((rows.len(), elsewhere, unreachable), (1, none, false));
}

/// Five commits a day apart from `QUALIFIED_START`: "Add parser" (Ada),
/// "Add docs" (Grace, co-authored by Linus; tagged `v1`), "Login form"
/// (Linus, on `feature`), "Fix typo" (Ada) and "Merge feature" (Grace).
fn qualified_history() -> String {
    let commits = [
        (1, "Ada <ada@example.com>", "Add parser", "", None, None),
        (
            2,
            "Grace <grace@navy.mil>",
            "Add docs",
            "\n\nCo-authored-by: Linus <linus@kernel.org>",
            Some(1),
            None,
        ),
        (
            3,
            "Linus <linus@kernel.org>",
            "Login form",
            "",
            Some(2),
            None,
        ),
        (4, "Ada <ada@example.com>", "Fix typo", "", Some(2), None),
        (
            5,
            "Grace <grace@navy.mil>",
            "Merge feature",
            "",
            Some(4),
            Some(3),
        ),
    ];
    let mut out = String::new();
    for (mark, author, subject, trailer, from, merge) in commits {
        let branch = if mark == 3 { "feature" } else { "main" };
        let time = QUALIFIED_START + (mark - 1) * 86_400;
        let msg = format!("{subject}{trailer}");
        _ = writeln!(out, "commit refs/heads/{branch}\nmark :{mark}");
        _ = writeln!(out, "author {author} {time} +0000");
        _ = writeln!(out, "committer {author} {time} +0000");
        _ = writeln!(out, "data {}\n{msg}", msg.len());
        if let Some(from) = from {
            _ = writeln!(out, "from :{from}");
        }
        if let Some(merge) = merge {
            _ = writeln!(out, "merge :{merge}");
        }
        _ = writeln!(out, "M 644 inline f{mark}.txt\ndata 2\n{mark}\n");
    }
    out.push_str("reset refs/tags/v1\nfrom :2\n\n");
    out
}

const QUALIFIED_START: i64 = 1_700_000_000;

/// The subjects a finished search of `filters` (tokens) and `text` matches.
fn qualified(repo: &TestRepo, loader: &GraphLoader, text: &str, filters: &[&str]) -> Vec<String> {
    let filters: Vec<HistoryFilter> = filters
        .iter()
        .map(|t| HistoryFilter::parse(t).unwrap_or_else(|| panic!("{t}")))
        .collect();
    let now = QUALIFIED_START + 10 * 86_400;
    let query = HistoryQuery::with_filters(text, &filters, now, 0);
    let search = CommitSearch::new(&query, loader.reader()).expect("a query");
    finish(&search, repo);
    assert!(search.pass_error().is_none(), "{:?}", search.pass_error());
    assert!(
        search.elsewhere().is_empty(),
        "qualifiers name nothing elsewhere"
    );
    let index = loader.index();
    let mut subjects: Vec<String> = search
        .matches(0, usize::MAX)
        .into_iter()
        .map(|row| index.subject(row).to_owned())
        .collect();
    subjects.sort();
    subjects
}

#[test]
fn qualifiers_narrow_the_search() {
    let repo = TestRepo::init();
    repo.fast_import(&qualified_history());
    repo.git(&["checkout", "--quiet", "main"]);
    let loader = loaded(&repo);
    let found = |text: &str, filters: &[&str]| qualified(&repo, &loader, text, filters);

    // Authors match co-authors too; two authors widen.
    assert_eq!(found("", &["author:linus"]), ["Add docs", "Login form"]);
    assert_eq!(found("", &["author:NAVY"]), ["Add docs", "Merge feature"]);
    assert_eq!(
        found("", &["author:ada", "author:linus"]),
        ["Add docs", "Add parser", "Fix typo", "Login form"]
    );
    // Dates: a civil day, a range, a span back from now (day 11:
    // before day 3).
    assert_eq!(
        found("", &["since:2023-11-16"]),
        ["Fix typo", "Login form", "Merge feature"]
    );
    assert_eq!(
        found("", &["since:2023-11-15", "until:2023-11-16"]),
        ["Add docs", "Login form"]
    );
    assert_eq!(found("", &["until:8d"]), ["Add docs", "Add parser"]);
    // Merges.
    assert_eq!(found("", &["merges:only"]), ["Merge feature"]);
    assert_eq!(found("", &["merges:none"]).len(), 4);
    assert_eq!(found("ad", &["merges:only", "merges:none"]).len(), 3);
    // On a ref: what it reaches; two refs widen; an unknown one reaches nothing.
    assert_eq!(
        found("", &["on:feature"]),
        ["Add docs", "Add parser", "Login form"]
    );
    assert_eq!(found("", &["on:v1"]), ["Add docs", "Add parser"]);
    assert_eq!(
        found("", &["on:v1", "on:feature"]),
        ["Add docs", "Add parser", "Login form"]
    );
    assert!(found("", &["on:nope"]).is_empty());
    // Kinds narrow each other and the text; the text still reads messages.
    assert_eq!(found("", &["author:ada", "since:2023-11-16"]), ["Fix typo"]);
    assert_eq!(found("add", &["on:feature", "author:grace"]), ["Add docs"]);
    assert_eq!(found("co-authored", &["merges:none"]), ["Add docs"]);
    assert_eq!(found("typo", &["on:feature"]), Vec::<String>::new());
    assert_eq!(found("", &["path:f3.txt", "author:linus"]), ["Login form"]);
}

#[test]
fn completions_offer_keys_people_refs_and_paths() {
    let repo = TestRepo::init();
    repo.fast_import(&qualified_history());
    repo.git(&["checkout", "--quiet", "main"]);
    let (mut rt, key) = open(&repo);
    rt.load_history_paths(&key);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| {
            s.graph().is_some_and(|g| g.progress().is_finished())
                && !s.history_path_completions("f1", 1).is_empty()
        })
    });
    let state = rt.repo(&key).expect("a repository");
    let tokens = |typed: &str| -> Vec<(String, String)> {
        state
            .history_filter_completions(typed, 8)
            .into_iter()
            .map(|c| (c.token, c.detail))
            .collect()
    };
    let plain = |typed: &str| -> Vec<String> { tokens(typed).into_iter().map(|t| t.0).collect() };
    // People by commits (co-authored ones count), each with an email.
    assert_eq!(
        tokens("author:"),
        [
            ("author:Ada".to_owned(), "ada@example.com".to_owned()),
            ("author:Grace".to_owned(), "grace@navy.mil".to_owned()),
            ("author:Linus".to_owned(), "linus@kernel.org".to_owned()),
        ]
    );
    assert_eq!(plain("author:KERNEL"), ["author:Linus"]);
    // The current branch, the other branches, the tags.
    assert_eq!(plain("on:"), ["on:main", "on:feature", "on:v1"]);
    assert_eq!(plain("on:fea"), ["on:feature"]);
    let kinds: Vec<&str> = state
        .history_filter_completions("on:", 8)
        .iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(kinds, ["branch", "branch", "tag"]);
    // A key's start, then paths.
    assert_eq!(plain("on"), ["on:"]);
    assert_eq!(plain("f1"), ["path:f1.txt"]);
    assert_eq!(plain("m"), ["merges:"]);
}
