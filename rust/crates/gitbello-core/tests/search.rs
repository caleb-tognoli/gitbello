//! Search in repo on real repositories: what `git grep` finds through the
//! backend, the loader's table, the preview's text and the runtime's
//! search of a worktree (selection, folding, reruns).

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::CliBackend;
use gitbello_core::git::GitErrorKind;
use gitbello_core::runtime::{Runtime, RuntimeEvent, SearchRow};
use gitbello_core::search::{
    PreviewLoad, PreviewLoader, SearchLoad, SearchLoader, SearchQuery, MAX_MATCHES,
};
use support::rt::{open, poll_until, settle};
use support::TestRepo;

const SPACED: &str = "docs/a file è.txt";

fn backend(repo: &TestRepo) -> CliBackend {
    CliBackend::new(repo.app_runner())
}

fn query(text: &str) -> SearchQuery {
    SearchQuery {
        text: text.to_owned(),
        ..SearchQuery::default()
    }
}

fn search(repo: &TestRepo, query: &SearchQuery) -> SearchLoader {
    SearchLoader::load(&backend(repo), repo.path(), query)
}

/// `path:line` of every matching line.
fn found(loader: &SearchLoader) -> Vec<String> {
    let results = loader.results();
    results
        .lines()
        .iter()
        .map(|line| {
            let path = results.file(line.file).expect("file").path.clone();
            format!(
                "{}:{}",
                path.to_string_lossy().replace('\\', "/"),
                line.number
            )
        })
        .collect()
}

fn sample() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit(
        "src/main.rs",
        "fn main() {\n    let needle = 1;\n}\n",
        "Add main",
    );
    repo.commit(
        SPACED,
        "Needle in a haystack\nno match\nneedles\n",
        "Add doc",
    );
    repo.commit("tests/t.rs", "// needle\n", "Add test");
    repo
}

#[test]
fn finds_every_matching_line_with_its_matches() {
    let repo = sample();
    let loader = search(&repo, &query("needle"));
    assert_eq!(loader.state(), SearchLoad::Done);
    assert_eq!(
        found(&loader),
        [
            "docs/a file è.txt:1",
            "docs/a file è.txt:3",
            "src/main.rs:2",
            "tests/t.rs:1"
        ]
    );
    let results = loader.results();
    assert_eq!(results.files().len(), 3);
    assert_eq!(results.match_count(), 4);
    assert_eq!(results.lines()[0].text, "Needle in a haystack");
    assert_eq!(results.lines()[0].ranges, vec![(0, 6)]);
    assert_eq!(results.lines()[2].ranges, vec![(8, 14)]);
}

#[test]
fn the_options_narrow_the_search() {
    let repo = sample();
    let case = SearchQuery {
        match_case: true,
        ..query("Needle")
    };
    assert_eq!(found(&search(&repo, &case)), ["docs/a file è.txt:1"]);
    let word = SearchQuery {
        whole_word: true,
        ..query("needle")
    };
    assert_eq!(found(&search(&repo, &word)).len(), 3);
    let regex = SearchQuery {
        regex: true,
        ..query("needle[s]?$")
    };
    assert_eq!(
        found(&search(&repo, &regex)),
        ["docs/a file è.txt:3", "tests/t.rs:1"]
    );
    // A fixed string is never a pattern.
    assert!(found(&search(&repo, &query("needle[s]?$"))).is_empty());
    let paths = SearchQuery {
        paths: "*.rs, !tests/".to_owned(),
        ..query("needle")
    };
    assert_eq!(found(&search(&repo, &paths)), ["src/main.rs:2"]);
}

#[test]
fn untracked_files_only_when_asked() {
    let repo = sample();
    repo.write("new.txt", "a needle\n");
    std::fs::write(repo.path().join(".gitignore"), "ignored.txt\n").expect("write");
    repo.write("ignored.txt", "a needle\n");
    assert_eq!(
        found(&search(&repo, &query("a needle"))),
        Vec::<String>::new()
    );
    let untracked = SearchQuery {
        untracked: true,
        ..query("a needle")
    };
    assert_eq!(found(&search(&repo, &untracked)), ["new.txt:1"]);
    // Include ignored: the ignored file too, and untracked ones without
    // asking for them.
    let ignored = SearchQuery {
        ignored: true,
        ..query("a needle")
    };
    assert_eq!(
        found(&search(&repo, &ignored)),
        ["ignored.txt:1", "new.txt:1"]
    );
}

#[test]
fn binary_files_are_skipped() {
    let repo = sample();
    std::fs::write(repo.path().join("blob.bin"), b"needle\x00\x01\x02").expect("write");
    repo.git(&["add", "blob.bin"]);
    repo.git(&["commit", "-m", "Binary"]);
    assert!(!found(&search(&repo, &query("needle")))
        .iter()
        .any(|f| f.starts_with("blob.bin")));
}

#[test]
fn a_commit_s_tree_can_be_searched() {
    let repo = sample();
    let first = repo
        .git(&["rev-list", "--max-parents=0", "HEAD"])
        .trim()
        .to_owned();
    // The working copy differs from both commits.
    repo.write("src/main.rs", "fn main() {}\n");
    let old = SearchQuery {
        rev: Some(first),
        ..query("needle")
    };
    assert_eq!(found(&search(&repo, &old)), ["src/main.rs:2"]);
    assert_eq!(found(&search(&repo, &query("needle"))).len(), 3);
}

#[test]
fn a_bad_pattern_is_git_s_error_and_no_match_is_none() {
    let repo = sample();
    let bad = SearchQuery {
        regex: true,
        ..query("(")
    };
    match search(&repo, &bad).state() {
        SearchLoad::Failed(err) => assert!(err.stderr.contains('('), "{err:?}"),
        other => panic!("expected a failure, got {other:?}"),
    }
    let none = search(&repo, &query("nothing like this"));
    assert_eq!(none.state(), SearchLoad::Done);
    assert_eq!(none.results().line_count(), 0);
    let flag = SearchQuery {
        rev: Some("--output=x".to_owned()),
        ..query("needle")
    };
    match search(&repo, &flag).state() {
        SearchLoad::Failed(err) => assert_eq!(err.kind, GitErrorKind::UnknownRevision),
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn stops_at_the_cap() {
    let repo = TestRepo::init();
    let text = "x\n".repeat(MAX_MATCHES + 500);
    repo.commit("many.txt", &text, "Many");
    let loader = search(&repo, &query("x"));
    assert_eq!(loader.state(), SearchLoad::Done);
    let results = loader.results();
    assert!(results.is_capped());
    assert_eq!(results.match_count(), MAX_MATCHES);
}

#[test]
fn the_preview_reads_the_file_as_searched() {
    let repo = sample();
    let first = repo
        .git(&["rev-list", "--max-parents=0", "HEAD"])
        .trim()
        .to_owned();
    repo.write("src/main.rs", "changed\n");
    let working = PreviewLoader::load(&backend(&repo), repo.path(), None, Path::new("src/main.rs"));
    assert_eq!(working.state(), PreviewLoad::Text);
    assert_eq!(working.text().line_count(), 1);
    let old = PreviewLoader::load(
        &backend(&repo),
        repo.path(),
        Some(&first),
        Path::new("src/main.rs"),
    );
    assert_eq!(old.text().line_count(), 3);
    assert_eq!(old.text().line_text(1), b"    let needle = 1;");
    let gone = PreviewLoader::load(&backend(&repo), repo.path(), None, Path::new("gone.txt"));
    assert_eq!(gone.state(), PreviewLoad::Missing);
}

fn wait_search(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.repo_search())
            .is_some_and(|s| s.load() != Some(SearchLoad::Loading) && !s.is_reloading())
    });
}

fn selected(rt: &Runtime, key: &Path) -> Option<(PathBuf, u32)> {
    let search = rt.repo(key)?.repo_search()?;
    let line = search.selected_line()?;
    let results = search.results()?;
    let entry = results.line(line)?;
    Some((results.file(entry.file)?.path.clone(), entry.number))
}

#[test]
fn the_runtime_selects_folds_and_steps() {
    let repo = sample();
    let (mut rt, key) = open(&repo);
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    // The first line is selected, and its file previewed.
    assert_eq!(selected(&rt, &key), Some((PathBuf::from(SPACED), 1)));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| p.load() == PreviewLoad::Text)
    });
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(search.row_count(), 3 + 4);
    assert_eq!(search.rows(0, 2), [SearchRow::File(0), SearchRow::Line(0)]);
    assert_eq!(search.preview().expect("preview").text().line_count(), 3);
    // Folding hides a file's lines; stepping into it opens it.
    rt.fold_all_search_files(&key, true);
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(search.row_count(), 3);
    assert_eq!(rt.step_search(&key, true), Some(1));
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(search.row_count(), 5);
    assert_eq!(search.row_of_line(1), Some(2));
    // Stepping back past the first line wraps to the last.
    rt.select_search_line(&key, Some(0));
    assert_eq!(rt.step_search(&key, false), Some(3));
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("tests/t.rs"), 1)));
    // The same query does not run again; an empty one clears the results.
    rt.poll();
    rt.search_repo(&key, query("needle"));
    assert!(!rt
        .poll()
        .iter()
        .any(|e| matches!(e, RuntimeEvent::RepoSearchChanged { .. })));
    rt.search_repo(&key, query(""));
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(search.row_count(), 0);
    assert!(search.load().is_none());
}

#[test]
fn a_working_copy_search_runs_again_after_an_edit() {
    let repo = sample();
    let (mut rt, key) = open(&repo);
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    rt.select_search_line(&key, Some(2));
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("src/main.rs"), 2)));
    // Lines added above the match: the selection follows to the nearest
    // line of the same file.
    repo.write(
        "src/main.rs",
        "// one\n// two\nfn main() {\n    let needle = 1;\n}\n",
    );
    settle(&mut rt, &key);
    wait_search(&mut rt, &key);
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("src/main.rs"), 4)));
    // A commit's search does not run again.
    let head = repo.head();
    rt.search_repo(
        &key,
        SearchQuery {
            rev: Some(head),
            ..query("needle")
        },
    );
    wait_search(&mut rt, &key);
    repo.write("src/main.rs", "nothing\n");
    settle(&mut rt, &key);
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert!(!search.is_reloading());
    assert_eq!(search.results().expect("results").line_count(), 4);
}
