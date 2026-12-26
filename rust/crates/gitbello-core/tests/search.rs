//! Search in repo on real repositories: what `git grep` finds through the
//! backend, the loader's table, the preview's text and the runtime's
//! search of a worktree (selection, folding, reruns).

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::CliBackend;
use gitbello_core::diff::find::FindQuery;
use gitbello_core::draft::EditKind;
use gitbello_core::git::GitErrorKind;
use gitbello_core::jobs::{JobId, RefreshKind, RefreshSet};
use gitbello_core::runtime::{
    DiffSlot, DraftOp, FindSlot, ReplaceScope, ReplaceSummary, Runtime, RuntimeEvent, SearchRow,
};
use gitbello_core::search::{
    PathFilter, PreviewLoad, PreviewLoader, ResultLine, ResultsText, SearchLoad, SearchLoader,
    SearchQuery, SearchStop, MAX_LISTED_FILES, MAX_MATCHES, MAX_NAME_MATCHES,
};
use gitbello_core::undo_order::UndoKind;
use support::rt::{open, poll_until, settle, succeed};
use support::TestRepo;

const SPACED: &str = "docs/a file è.txt";
/// Find in file over Search's preview.
const PREVIEW: FindSlot = FindSlot::Diff(DiffSlot::Search);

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
    let mut b = repo.build();
    b.commit(
        "src/main.rs",
        "fn main() {\n    let needle = 1;\n}\n",
        "Add main",
    );
    b.commit(
        SPACED,
        "Needle in a haystack\nno match\nneedles\n",
        "Add doc",
    );
    b.commit("tests/t.rs", "// needle\n", "Add test");
    b.finish();
    repo
}

/// The backend's search of one sample: matches, options and errors first,
/// then a binary commit, a commit's tree, the preview and untracked and
/// ignored files, each changing the repository a little more.
#[test]
fn the_backend_finds_lines_with_options_trees_and_untracked_files() {
    let repo = sample();

    // Every matching line with its matches.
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
    drop(results);

    // The options narrow the search.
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
        paths: PathFilter::parse_list("*.rs, !tests/"),
        ..query("needle")
    };
    assert_eq!(found(&search(&repo, &paths)), ["src/main.rs:2"]);
    // Regexes are Rust's: classes, lazy repeats, the Files filter.
    let digits = search(
        &repo,
        &SearchQuery {
            regex: true,
            ..query(r"needle = \d")
        },
    );
    assert_eq!(found(&digits), ["src/main.rs:2"]);
    assert_eq!(digits.results().lines()[0].ranges, vec![(8, 18)]);
    let lazy = search(
        &repo,
        &SearchQuery {
            regex: true,
            ..query("n.*?e")
        },
    );
    // "Needle in a haystack": the shortest, not up to the last "e".
    assert_eq!(lazy.results().lines()[0].ranges, vec![(0, 2)]);
    let paths = SearchQuery {
        regex: true,
        paths: PathFilter::parse_list("*.rs, !tests/"),
        ..query("need.e")
    };
    assert_eq!(found(&search(&repo, &paths)), ["src/main.rs:2"]);

    // A bad pattern is the matcher's one-line error, no match is none, a
    // flag is refused.
    let bad = SearchQuery {
        regex: true,
        ..query("(")
    };
    match search(&repo, &bad).state() {
        SearchLoad::Failed(err) => assert_eq!(err.stderr, "unclosed group", "{err:?}"),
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

    // Binary files are skipped.
    std::fs::write(repo.path().join("blob.bin"), b"needle\x00\x01\x02").expect("write");
    repo.git(&["add", "blob.bin"]);
    repo.git(&["commit", "-m", "Binary"]);
    assert!(!found(&search(&repo, &query("needle")))
        .iter()
        .any(|f| f.starts_with("blob.bin")));

    // A commit's tree can be searched; the working copy differs from it.
    let first = repo
        .git(&["rev-list", "--max-parents=0", "HEAD"])
        .trim()
        .to_owned();
    repo.write("src/main.rs", "fn main() {}\n");
    let old = SearchQuery {
        rev: Some(first.clone()),
        ..query("needle")
    };
    assert_eq!(found(&search(&repo, &old)), ["src/main.rs:2"]);
    assert_eq!(found(&search(&repo, &query("needle"))).len(), 3);

    // The preview reads the file as searched.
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

    // Untracked files always, ignored ones when asked.
    repo.write("new.txt", "a needle\n");
    std::fs::write(repo.path().join(".gitignore"), "ignored.txt\n").expect("write");
    repo.write("ignored.txt", "a needle\n");
    assert_eq!(found(&search(&repo, &query("a needle"))), ["new.txt:1"]);
    // A commit's tree has no untracked files.
    let head = SearchQuery {
        rev: Some(repo.head()),
        ..query("a needle")
    };
    assert!(found(&search(&repo, &head)).is_empty());
    // Include ignored: the ignored file too.
    let ignored = SearchQuery {
        ignored: true,
        ..query("a needle")
    };
    assert_eq!(
        found(&search(&repo, &ignored)),
        ["ignored.txt:1", "new.txt:1"]
    );
    // The same files with Regex.
    let untracked = SearchQuery {
        regex: true,
        ..query(r"a need\w+")
    };
    assert_eq!(found(&search(&repo, &untracked)), ["new.txt:1"]);
    let ignored = SearchQuery {
        ignored: true,
        ..untracked.clone()
    };
    assert_eq!(
        found(&search(&repo, &ignored)),
        ["ignored.txt:1", "new.txt:1"]
    );

    // Non-ASCII words, in the working copy and in a commit (no PCRE
    // prefilter for \w; one for a plain pattern with case on).
    repo.write("uni.txt", "über café\n");
    let word = SearchQuery {
        regex: true,
        ..query(r"caf\w\b")
    };
    let loader = search(&repo, &word);
    assert_eq!(found(&loader), ["uni.txt:1"]);
    assert_eq!(loader.results().lines()[0].ranges, vec![(5, 9)]);
    repo.git(&["add", "uni.txt"]);
    repo.git(&["commit", "-m", "Unicode"]);
    let head = repo.head();
    for text in [r"caf\w\b", "über", "(b|c)af"] {
        let committed = SearchQuery {
            regex: true,
            match_case: true,
            rev: Some(head.clone()),
            ..query(text)
        };
        assert_eq!(found(&search(&repo, &committed)), ["uni.txt:1"], "{text}");
    }
    let prefiltered = SearchQuery {
        regex: true,
        match_case: true,
        rev: Some(head),
        context: 1,
        ..query("let needle")
    };
    let loader = search(&repo, &prefiltered);
    assert_eq!(found(&loader), ["src/main.rs:2"]);
    assert_eq!(loader.results().context_line_count(), 2);
}

/// Context lines, from the backend and in the runtime's rows, and the caps
/// on matches and names, on one repository.
#[test]
fn context_lines_and_the_caps() {
    let repo = TestRepo::init();
    repo.commit(
        "a.txt",
        "one\nneedle 1\nthree\nfour\nfive\nsix\nneedle 2\neight\n",
        "Add a",
    );
    repo.commit("many.txt", &"x\n".repeat(MAX_MATCHES + 500), "Many");
    for i in 0..MAX_NAME_MATCHES + 5 {
        repo.write(&format!("parts/needle_{i:02}.txt"), "x\n");
    }

    // Context lines come apart from the matches.
    for rev in [None, Some(repo.head())] {
        let around = SearchQuery {
            context: 1,
            rev: rev.clone(),
            ..query("needle")
        };
        let loader = search(&repo, &around);
        assert_eq!(loader.state(), SearchLoad::Done, "{rev:?}");
        assert_eq!(found(&loader), ["a.txt:2", "a.txt:7"], "{rev:?}");
        let results = loader.results();
        assert_eq!(results.match_count(), 2);
        let numbers: Vec<(u32, bool)> = results
            .file_lines(0)
            .into_iter()
            .map(|l| {
                let match_line = matches!(l, ResultLine::Match(_));
                (results.number_of(l).expect("number"), match_line)
            })
            .collect();
        assert_eq!(
            numbers,
            [
                (1, false),
                (2, true),
                (3, false),
                (6, false),
                (7, true),
                (8, false)
            ],
            "{rev:?}"
        );
        assert_eq!(results.context_line(0).expect("context").text, "one");
        let (text, _) = results.to_text(ResultsText::Lines);
        assert!(
            text.starts_with("a.txt-1- one\na.txt:2: needle 1\n"),
            "{text}"
        );
    }

    // The search stops at the cap.
    let loader = search(&repo, &query("x"));
    assert_eq!(loader.state(), SearchLoad::Done);
    let results = loader.results();
    assert!(results.is_capped());
    assert_eq!(results.match_count(), MAX_MATCHES);
    drop(results);

    // Names are capped ("needle_" is in no file's text).
    let loader = search(&repo, &names_query("needle_"));
    assert_eq!(loader.progress().names, MAX_NAME_MATCHES);
    // Every file is listed: the parts, a.txt and many.txt.
    assert_eq!(loader.progress().names_listed, MAX_NAME_MATCHES + 5 + 2);

    // The runtime shows context rows with gaps.
    let (mut rt, key) = open(&repo);
    rt.search_repo(
        &key,
        SearchQuery {
            context: 1,
            ..query("needle")
        },
    );
    wait_search(&mut rt, &key);
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(
        search.rows(0, 8),
        [
            SearchRow::File(0),
            SearchRow::Context(0),
            SearchRow::Line(0),
            SearchRow::Context(1),
            SearchRow::Context(2),
            SearchRow::Line(1),
            SearchRow::Context(3)
        ]
    );
    // A gap before line 6, the start of the second group, only.
    let gaps: Vec<bool> = (0..7).map(|row| search.gap_before(row)).collect();
    assert_eq!(gaps, [false, false, false, false, true, false, false]);
    // Stepping walks the matches only.
    assert_eq!(rt.step_search(&key, true), Some(SearchStop::Line(1)));
    assert_eq!(rt.step_search(&key, true), Some(SearchStop::Line(0)));
    // Without context lines, no gaps between the matches.
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(search.row_count(), 3);
    assert!(!search.gap_before(2));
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

/// The runtime's search of one sample: selecting, folding and stepping, a
/// restored selection, then reruns after edits and the file rows' changes
/// (each edit changing the working copy a little more).
#[test]
fn the_runtime_selects_steps_restores_and_reruns_a_search() {
    let repo = sample();
    let (mut rt, key) = open(&repo);

    // The first line is selected, and its file previewed.
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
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
    assert_eq!(rt.step_search(&key, true), Some(SearchStop::Line(1)));
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(search.row_count(), 5);
    assert_eq!(search.row_of_line(1), Some(2));
    // Stepping back past the first line wraps to the last.
    rt.select_search_line(&key, Some(0));
    assert_eq!(rt.step_search(&key, false), Some(SearchStop::Line(3)));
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

    // A restored search selects the saved line once listed: asked before
    // any result is read, the nearest line of that file.
    rt.search_repo(&key, query("needle"));
    rt.select_search_match(&key, PathBuf::from(SPACED), 4);
    wait_search(&mut rt, &key);
    assert_eq!(selected(&rt, &key), Some((PathBuf::from(SPACED), 3)));
    // Asked once read: selected at once.
    rt.select_search_match(&key, PathBuf::from("src/main.rs"), 2);
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("src/main.rs"), 2)));
    // A file no longer listed: the first line, as a new search has.
    rt.search_repo(&key, query("needles"));
    rt.select_search_match(&key, PathBuf::from("gone.rs"), 9);
    wait_search(&mut rt, &key);
    rt.poll();
    assert_eq!(selected(&rt, &key), Some((PathBuf::from(SPACED), 3)));

    // A working copy search runs again after an edit.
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
    // The file read again is told, each time.
    for text in ["let needle = 1;\n", "// one\nlet needle = 1;\n"] {
        repo.write("src/main.rs", text);
        rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
        let seen = poll_until(&mut rt, |rt, _| {
            let search = rt.repo(&key).and_then(|s| s.repo_search());
            let preview = search.and_then(|s| s.preview()).expect("preview");
            preview.text().line_count() == text.lines().count()
        });
        let told = |e: &RuntimeEvent| matches!(e, RuntimeEvent::RepoSearchPreviewChanged { .. });
        assert!(seen.iter().any(told), "{text}");
    }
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

    // File rows know how the working copy changed them.
    repo.write("src/main.rs", "fn main() {\n    let needle = 2;\n}\n");
    repo.write("new.txt", "a needle\n");
    repo.git(&["mv", "tests/t.rs", "tests/moved.rs"]);
    settle(&mut rt, &key);
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    let state = rt.repo(&key).expect("repo");
    let paths = [
        Path::new("src/main.rs"),
        Path::new("new.txt"),
        Path::new("tests/moved.rs"),
        Path::new(SPACED),
    ];
    let changes: Vec<(String, Option<PathBuf>)> = state
        .search_file_changes(&paths)
        .into_iter()
        .map(|c| {
            c.map_or((String::new(), None), |c| {
                (c.code.to_owned(), c.original_path)
            })
        })
        .collect();
    assert_eq!(
        changes,
        [
            ("M".to_owned(), None),
            ("?".to_owned(), None),
            ("R".to_owned(), Some(PathBuf::from("tests/t.rs"))),
            (String::new(), None)
        ]
    );
    // A commit's search shows none.
    rt.search_repo(
        &key,
        SearchQuery {
            rev: Some(repo.head()),
            ..query("needle")
        },
    );
    wait_search(&mut rt, &key);
    let state = rt.repo(&key).expect("repo");
    assert!(state
        .search_file_changes(&paths)
        .iter()
        .all(Option::is_none));
}

// --- Matching files by name ----------------------------------------------

fn names_query(text: &str) -> SearchQuery {
    SearchQuery {
        names: true,
        ..query(text)
    }
}

/// Each file of the results as listed, `path` and `*` when its name matches.
fn listed(loader: &SearchLoader) -> Vec<String> {
    let results = loader.results();
    results
        .listed()
        .map(|(_, f)| {
            let path = f.path.to_string_lossy().replace('\\', "/");
            if f.name_ranges.is_empty() {
                path
            } else {
                format!("{path}*")
            }
        })
        .collect()
}

fn named() -> TestRepo {
    let repo = sample();
    let mut b = repo.build();
    b.commit("src/needle_tools.rs", "// tools\n", "Add tools");
    b.commit(
        "src/needle.rs",
        "pub const NEEDLE: u8 = 1; // needle\n",
        "Add needle",
    );
    b.finish();
    repo
}

/// Path chips without text list the files they pick, in the runtime and the
/// backend: folders, globs, left-out paths, bare names (at the top, else in
/// any folder, also with text), a commit's tree, then untracked, ignored and
/// deleted files and the cap.
#[test]
fn path_chips_without_text_list_their_files() {
    let repo = named();
    let mut b = repo.build();
    b.commit("README.md", "top\n", "Add readme");
    b.commit("tests/README.md", "needle\n", "Add tests readme");
    b.commit("tests/deep/src/x.rs", "needle\n", "Add a nested src");
    b.finish();
    let chips = |paths: &str| SearchQuery {
        paths: PathFilter::parse_list(paths),
        ..query("")
    };
    let files = |paths: &str| listed(&search(&repo, &chips(paths)));

    // The runtime selects the first file and previews it from the top.
    let (mut rt, key) = open(&repo);
    rt.search_repo(&key, chips("src/"));
    wait_search(&mut rt, &key);
    assert_eq!(selected(&rt, &key), None);
    assert_eq!(selected_name(&rt, &key), Some("src/main.rs".into()));
    wait_preview(&mut rt, &key, "src/main.rs");
    assert_eq!(
        rt.step_search(&key, true),
        Some(SearchStop::Name(1)),
        "F3 goes from file to file"
    );
    rt.search_repo(&key, chips("!src/"));
    let results = rt.repo(&key).and_then(|s| s.repo_search()?.load());
    assert_eq!(results, None, "chips that only leave out list nothing");

    let src = ["src/main.rs", "src/needle.rs", "src/needle_tools.rs"];
    let loader = search(&repo, &chips("src/"));
    assert_eq!(listed(&loader), src);
    let progress = loader.progress();
    assert_eq!(
        (progress.matches, progress.names, progress.lines),
        (3, 3, 0)
    );
    assert_eq!(
        loader.results().to_text(ResultsText::Paths).0,
        "src/main.rs\nsrc/needle.rs\nsrc/needle_tools.rs\n"
    );
    drop(loader);
    assert_eq!(files("*.rs, !src/, !tests/deep/"), ["tests/t.rs"]);
    assert!(files("!src/").is_empty());
    assert!(files("nowhere.rs").is_empty());

    // A bare name: the one at the top, else in any folder.
    assert_eq!(files("README.md"), ["README.md"]);
    assert_eq!(files("src"), src);
    assert_eq!(files("t.rs"), ["tests/t.rs"]);
    assert_eq!(files("deep"), ["tests/deep/src/x.rs"]);
    assert_eq!(files("tests/, !t.rs, !deep"), ["tests/README.md"]);
    assert_eq!(
        files("tests/, !*/deep/*"),
        ["tests/README.md", "tests/t.rs"],
        "a left-out glob counts from the top"
    );
    let with_text = SearchQuery {
        paths: PathFilter::parse_list("needle.rs"),
        ..query("needle")
    };
    assert_eq!(found(&search(&repo, &with_text)), ["src/needle.rs:1"]);

    // A commit's tree.
    let old = repo.git(&["rev-parse", "HEAD~4"]).trim().to_owned();
    let at = |paths: &str| {
        let query = SearchQuery {
            rev: Some(old.clone()),
            ..chips(paths)
        };
        listed(&search(&repo, &query))
    };
    assert_eq!(at("src/"), ["src/main.rs", "src/needle_tools.rs"]);
    assert_eq!(at("t.rs"), ["tests/t.rs"]);
    assert!(at("README.md").is_empty());

    // The working copy: untracked, ignored and deleted files, then the cap.
    repo.write(".gitignore", "build/\n");
    repo.write("src/new.rs", "x\n");
    repo.write("build/out.o", "x\n");
    std::fs::remove_file(repo.path().join("src/main.rs")).expect("delete");
    assert_eq!(
        files("src/"),
        ["src/needle.rs", "src/needle_tools.rs", "src/new.rs"]
    );
    assert!(files("build/").is_empty());
    let ignored = SearchQuery {
        ignored: true,
        ..chips("build/")
    };
    assert_eq!(listed(&search(&repo, &ignored)), ["build/out.o"]);
    for i in 0..MAX_LISTED_FILES + 3 {
        repo.write(&format!("many/{i}.txt"), "x\n");
    }
    let many = search(&repo, &chips("many/"));
    let progress = many.progress();
    assert_eq!(progress.files, MAX_LISTED_FILES);
    assert_eq!(progress.names_listed, MAX_LISTED_FILES + 3);
    assert!(progress.capped);
}

fn selected_name(rt: &Runtime, key: &Path) -> Option<PathBuf> {
    let search = rt.repo(key)?.repo_search()?;
    let file = search.selected_name()?;
    Some(search.results()?.file(file)?.path.clone())
}

/// Files matching by name in one repository: the runtime's selection and
/// steps first, then the backend's order, counts and options, a commit's
/// tree, untracked, ignored and deleted files, and files with a whole word
/// before partial matches (which change the working copy: last).
#[test]
fn files_matching_by_name_in_the_runtime_and_the_backend() {
    let repo = named();

    // The runtime selects the best name first and previews its file.
    let (mut rt, key) = open(&repo);
    rt.search_repo(&key, names_query("needle"));
    wait_search(&mut rt, &key);
    assert_eq!(
        selected_name(&rt, &key),
        Some(PathBuf::from("src/needle.rs"))
    );
    assert_eq!(selected(&rt, &key), None);
    let state = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(state.selected_row(), Some(0));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| {
                p.load() == PreviewLoad::Text && p.path() == Path::new("src/needle.rs")
            })
    });
    // F3: its line, then the next name (no line under it), then lines.
    assert!(matches!(
        rt.step_search(&key, true),
        Some(SearchStop::Line(_))
    ));
    assert_eq!(
        selected(&rt, &key),
        Some((PathBuf::from("src/needle.rs"), 1))
    );
    assert_eq!(rt.step_search(&key, true), Some(SearchStop::Name(1)));
    assert_eq!(
        selected_name(&rt, &key),
        Some(PathBuf::from("src/needle_tools.rs"))
    );
    let state = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(state.selected_row(), state.row_of_file(1));
    // Back wraps from the first stop to the last line.
    rt.select_search_name(&key, Some(0));
    assert!(matches!(
        rt.step_search(&key, false),
        Some(SearchStop::Line(_))
    ));
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("tests/t.rs"), 1)));
    // A restored selection of a name (line 0).
    rt.select_search_match(&key, PathBuf::from("src/needle_tools.rs"), 0);
    assert_eq!(
        selected_name(&rt, &key),
        Some(PathBuf::from("src/needle_tools.rs"))
    );
    drop(rt);

    // Files matching by name come first and count.
    let loader = search(&repo, &names_query("needle"));
    assert_eq!(
        listed(&loader),
        [
            "src/needle.rs*",
            "src/needle_tools.rs*",
            SPACED,
            "src/main.rs",
            "tests/t.rs"
        ],
        "the whole stem first, then the files with the word in git's order"
    );
    let results = loader.results();
    let first = results.file(0).expect("needle.rs");
    assert_eq!(first.name_ranges, [(4, 10)]);
    assert_eq!(first.lines.len(), 1, "its lines join it");
    assert_eq!(first.matches, 1 + 2, "its name and its two matches");
    let tools = results.file(1).expect("tools");
    assert!(tools.lines.is_empty());
    assert_eq!(tools.matches, 1);
    // 2 names; needle.rs 2, the doc 2, main 1, the test 1.
    assert_eq!(results.match_count(), 2 + 2 + 2 + 1 + 1);
    assert_eq!(
        &results.stops()[..3],
        [
            SearchStop::Name(0),
            SearchStop::Line(first.lines.start),
            SearchStop::Name(1)
        ]
    );
    assert_eq!(results.first_stop(), Some(SearchStop::Name(0)));
    let (paths, count) = results.to_text(ResultsText::Paths);
    assert_eq!(count, 5);
    assert!(paths.starts_with("src/needle.rs\nsrc/needle_tools.rs\n"));
    let (lines, _) = results.to_text(ResultsText::Lines);
    assert!(lines.contains("\nsrc/needle_tools.rs\n"), "{lines}");
    drop(results);
    let progress = loader.progress();
    assert_eq!(progress.names, 2);
    assert_eq!(progress.names_listed, 5);

    // Names follow the options. Off, or with a regex: contents only.
    let off = search(&repo, &query("needle"));
    assert!(listed(&off).iter().all(|p| !p.ends_with('*')));
    let regex = SearchQuery {
        regex: true,
        ..names_query("needle")
    };
    assert!(listed(&search(&repo, &regex))
        .iter()
        .all(|p| !p.ends_with('*')));
    // Fuzzy, letters in order: only when nothing else matches.
    let fuzzy = search(&repo, &names_query("ndltl"));
    assert_eq!(listed(&fuzzy), ["src/needle_tools.rs*"]);
    assert_eq!(fuzzy.progress().names_listed, 5);
    let beside_a_line = search(&repo, &names_query("let"));
    assert_eq!(
        listed(&beside_a_line),
        ["src/main.rs"],
        "needle_tools has l, e and t"
    );
    assert_eq!(beside_a_line.results().match_count(), 1);
    let beside_a_name = search(&repo, &names_query("tools"));
    assert_eq!(listed(&beside_a_name), ["src/needle_tools.rs*"]);
    // Whole word: whole sections only, the folder or the name.
    let word = SearchQuery {
        whole_word: true,
        ..names_query("needle")
    };
    let found = listed(&search(&repo, &word));
    assert_eq!(found[0], "src/needle.rs*");
    assert!(
        !found.contains(&"src/needle_tools.rs*".to_owned()),
        "needle_tools is not a whole section"
    );
    let folder = SearchQuery {
        whole_word: true,
        ..names_query("src")
    };
    assert_eq!(
        listed(&search(&repo, &folder)),
        ["src/main.rs*", "src/needle.rs*", "src/needle_tools.rs*"],
    );
    // Match case.
    let case = SearchQuery {
        match_case: true,
        ..names_query("Needle")
    };
    assert!(listed(&search(&repo, &case))
        .iter()
        .all(|p| !p.ends_with('*')));
    // The Files filter narrows names as it narrows lines.
    let filtered = SearchQuery {
        paths: PathFilter::parse_list("*.rs, !src/needle.rs"),
        ..names_query("needle")
    };
    let found = listed(&search(&repo, &filtered));
    assert_eq!(found[0], "src/needle_tools.rs*");
    assert!(!found.iter().any(|p| p.starts_with("src/needle.rs")));

    // A commit's names come from its tree.
    let before = repo.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    repo.write("src/needle_new.rs", "x\n");
    let old = SearchQuery {
        rev: Some(before.clone()),
        ..names_query("needle")
    };
    assert_eq!(
        listed(&search(&repo, &old)),
        ["src/needle_tools.rs*", SPACED, "src/main.rs", "tests/t.rs"],
        "needle.rs came later, the untracked file is not in the tree"
    );
    let filtered = SearchQuery {
        rev: Some(before),
        paths: PathFilter::parse_list("!src/"),
        ..names_query("needle")
    };
    assert!(listed(&search(&repo, &filtered))
        .iter()
        .all(|p| !p.ends_with('*')));

    // Names of untracked, ignored and deleted files.
    repo.write(".gitignore", "build/\n");
    repo.write("notes/needle list.txt", "nothing here\n");
    repo.write("build/needle.o", "object\n");
    std::fs::remove_file(repo.path().join("src/needle_tools.rs")).expect("delete");
    let found = listed(&search(&repo, &names_query("needle")));
    assert!(
        found.contains(&"notes/needle list.txt*".to_owned()),
        "{found:?}"
    );
    assert!(!found.iter().any(|p| p.starts_with("build/")), "{found:?}");
    assert!(
        !found.iter().any(|p| p.starts_with("src/needle_tools")),
        "{found:?}"
    );
    let ignored = SearchQuery {
        ignored: true,
        ..names_query("needle")
    };
    let found = listed(&search(&repo, &ignored));
    assert!(found.contains(&"build/needle.o*".to_owned()), "{found:?}");

    // A file with only part of a word goes last, though git finds it first;
    // with Regex too.
    repo.write("aaa.txt", "needles\nneedle_2\n");
    let content = [
        SPACED,
        "src/main.rs",
        "src/needle.rs",
        "tests/t.rs",
        "aaa.txt",
    ];
    assert_eq!(listed(&search(&repo, &query("needle"))), content);
    let regex = SearchQuery {
        regex: true,
        ..query("need.e")
    };
    assert_eq!(listed(&search(&repo, &regex)), content);

    // The runtime lists and selects in that order, and F3 follows it; a
    // caret left in the preview by the search before keeps nothing.
    let (mut rt, key) = open(&repo);
    rt.search_repo(&key, query("needle_"));
    wait_search(&mut rt, &key);
    wait_preview(&mut rt, &key, "aaa.txt");
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    draft_ready(&mut rt, &key);
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    assert_eq!(selected(&rt, &key), Some((PathBuf::from(SPACED), 1)));
    let state = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert_eq!(state.selected_row(), Some(1));
    rt.step_search(&key, false);
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("aaa.txt"), 2)));
    // A rerun that ranks another file first leaves the selection.
    rt.step_search(&key, true);
    repo.write("aaa.txt", "a needle\n");
    settle(&mut rt, &key);
    wait_search(&mut rt, &key);
    let state = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    let results = state.results().expect("results");
    let first = results.listed().next().map(|(_, f)| f.path.clone());
    assert_eq!(first, Some(PathBuf::from("aaa.txt")));
    drop(results);
    assert_eq!(selected(&rt, &key), Some((PathBuf::from(SPACED), 1)));
}

// --- Replace ---------------------------------------------------------------

/// Waits for replace (or undo) job `job`, then for the search it reran.
fn replace_done(rt: &mut Runtime, key: &Path, job: Option<JobId>) -> ReplaceSummary {
    let job = job.expect("a replace job");
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .is_some_and(|s| s.search_replaced(job).is_some())
    });
    settle(rt, key);
    wait_search(rt, key);
    rt.repo(key)
        .and_then(|s| s.search_replaced(job).cloned())
        .expect("summary")
}

fn read(repo: &TestRepo, path: &str) -> Vec<u8> {
    std::fs::read(repo.path().join(path)).expect("read")
}

/// The line index of `path:number` among the results shown.
fn line_index(rt: &Runtime, key: &Path, path: &str, number: u32) -> usize {
    let search = rt.repo(key).and_then(|s| s.repo_search()).expect("search");
    let results = search.results().expect("results");
    let file = results.file_index(Path::new(path)).expect("file");
    results
        .file(file)
        .expect("file")
        .lines
        .clone()
        .find(|&at| results.lines()[at].number == number)
        .expect("line")
}

fn file_index(rt: &Runtime, key: &Path, path: &str) -> usize {
    let search = rt.repo(key).and_then(|s| s.repo_search()).expect("search");
    let results = search.results().expect("results");
    results.file_index(Path::new(path)).expect("file")
}

/// Replace in one repository: a line, a file with a line changed since (CRLF
/// and a byte order mark kept), all of a capped search with a file that is
/// not UTF-8, the rest once it reran, then undo and undo after an edit.
#[test]
fn replace_in_files_line_file_all_and_undo() {
    let repo = TestRepo::init();
    let many = MAX_MATCHES + 10;
    repo.write("a.txt", "one x\ntwo x x\n");
    std::fs::write(repo.path().join("bin.txt"), b"x \xe9\n").expect("write");
    std::fs::write(repo.path().join("crlf.txt"), "\u{feff}x one\r\nx two\r\n").expect("write");
    repo.write("many.txt", &"x\n".repeat(many));
    let (mut rt, key) = open(&repo);
    let x = SearchQuery {
        match_case: true,
        ..query("x")
    };
    rt.search_repo(&key, x);
    wait_search(&mut rt, &key);

    // One line.
    let line = line_index(&rt, &key, "a.txt", 1);
    let job = rt.replace_search(&key, ReplaceScope::Line(line), "y");
    let summary = replace_done(&mut rt, &key, job);
    assert_eq!(
        summary,
        ReplaceSummary::Replaced {
            replaced: 1,
            files: 1,
            changed: Vec::new(),
            not_text: Vec::new(),
            removed: 0,
            in_blocks: 0,
            stopped: None,
        }
    );
    assert_eq!(read(&repo, "a.txt"), b"one y\ntwo x x\n");
    assert_eq!(
        rt.repo(&key).and_then(|s| s.newest_undo()),
        Some(UndoKind::SearchReplace)
    );

    // A file whose second line changed since it was listed: only the first.
    let crlf = file_index(&rt, &key, "crlf.txt");
    std::fs::write(repo.path().join("crlf.txt"), "\u{feff}x one\r\nx two!\r\n").expect("write");
    let job = rt.replace_search(&key, ReplaceScope::File(crlf), "y");
    let summary = replace_done(&mut rt, &key, job);
    assert!(
        matches!(&summary, ReplaceSummary::Replaced { replaced: 1, changed, .. } if changed == &[PathBuf::from("crlf.txt")]),
        "{summary:?}"
    );
    assert_eq!(
        read(&repo, "crlf.txt"),
        "\u{feff}y one\r\nx two!\r\n".as_bytes()
    );

    // All, capped: the listed matches only; a file that is not UTF-8 is left.
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    assert!(search.results().expect("results").is_capped());
    let job = rt.replace_search(&key, ReplaceScope::All, "y");
    let summary = replace_done(&mut rt, &key, job);
    let ReplaceSummary::Replaced {
        replaced,
        files,
        not_text,
        ..
    } = summary
    else {
        panic!("{summary:?}");
    };
    assert_eq!(not_text, [PathBuf::from("bin.txt")]);
    assert_eq!(files, 3, "a.txt, crlf.txt and many.txt");
    // Listed before many.txt: a.txt's two, bin.txt's and crlf.txt's.
    let left = MAX_MATCHES - 4;
    assert_eq!(replaced, 2 + 1 + left);
    // The search ran again: the rest of many.txt and the binary-ish file.
    let search = rt.repo(&key).and_then(|s| s.repo_search()).expect("search");
    let results = search.results().expect("results");
    assert!(!results.is_capped());
    assert_eq!(results.match_count(), 1 + (many - left));
    drop(results);
    let job = rt.replace_search(&key, ReplaceScope::All, "y");
    replace_done(&mut rt, &key, job);
    assert_eq!(read(&repo, "many.txt"), "y\n".repeat(many).into_bytes());

    // Undo puts the last replace's files back.
    let job = rt.undo_search_replace(&key);
    let summary = replace_done(&mut rt, &key, job);
    assert_eq!(
        summary,
        ReplaceSummary::Undone {
            restored: 1,
            left: Vec::new()
        }
    );
    let tail = format!("{}{}", "y\n".repeat(left), "x\n".repeat(many - left));
    assert_eq!(read(&repo, "many.txt"), tail.into_bytes());

    // A file edited since is left; the others go back.
    repo.write("many.txt", "edited\n");
    let job = rt.undo_search_replace(&key);
    let summary = replace_done(&mut rt, &key, job);
    assert_eq!(
        summary,
        ReplaceSummary::Undone {
            restored: 2,
            left: vec![PathBuf::from("many.txt")]
        }
    );
    assert_eq!(read(&repo, "a.txt"), b"one y\ntwo x x\n");
    assert_eq!(
        read(&repo, "crlf.txt"),
        "\u{feff}y one\r\nx two!\r\n".as_bytes()
    );
}

// --- Typing in the preview -----------------------------------------------

/// `(line number, match count)` of each listed line of `path`, and whether
/// the file is listed.
fn file_lines(rt: &Runtime, key: &Path, path: &str) -> Option<Vec<(u32, usize)>> {
    let search = rt.repo(key)?.repo_search()?;
    let results = search.results()?;
    let file = results.file_index(Path::new(path))?;
    let entry = results.file(file)?;
    Some(
        entry
            .lines
            .clone()
            .map(|at| (results.lines()[at].number, results.lines()[at].ranges.len()))
            .collect(),
    )
}

fn wait_preview(rt: &mut Runtime, key: &Path, path: &str) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.repo_search())
            .and_then(|s| s.preview())
            .is_some_and(|p| p.path() == Path::new(path) && p.load() == PreviewLoad::Text)
    });
}

/// The rows and columns of Find in file's matches in the preview; `None`
/// with nothing to search.
fn found_in_preview(rt: &Runtime, key: &Path) -> Option<Vec<(usize, u32, u32)>> {
    rt.repo(key)?.with_found(PREVIEW, false, |found, rows| {
        (0..found.len())
            .filter_map(|i| {
                let m = found.get(i)?;
                Some((found.locate(rows, i)?.row, m.start, m.end))
            })
            .collect()
    })
}

fn draft_ready(rt: &mut Runtime, key: &Path) {
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| {
            let status = s.draft_status();
            status.ready && status.target == Some(DiffSlot::Search) && !status.loading
        })
    });
}

fn replaced(from: (usize, usize), to: (usize, usize), text: &str) -> DraftOp {
    DraftOp::Replace {
        from,
        to,
        text: text.to_owned(),
        kind: EditKind::Type,
    }
}

/// Typing in Search's preview on one sample: the draft takes the previewed
/// working-copy file, its results follow the typing (kept listed with no
/// match left), as do Find in file's matches there and the strip's marks, another search moves on and leaves the edits, Discard and
/// Save hand back to the file on disk, and a commit's preview stays
/// read-only.
#[test]
fn typing_in_the_preview_finds_its_file_again() {
    let repo = sample();
    let (mut rt, key) = open(&repo);
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    rt.select_search_line(&key, Some(line_index(&rt, &key, "src/main.rs", 2)));
    wait_preview(&mut rt, &key, "src/main.rs");
    let state = rt.repo(&key).expect("repo");
    assert!(state.draft_editable_in(DiffSlot::Search));
    // The strip: a match on line 2 of 3. Find looks for its own text.
    assert_eq!(state.search_preview_marks(6), [0, 0, 0, 1, 0, 0]);
    assert_eq!(found_in_preview(&rt, &key), None);
    rt.set_find(&key, PREVIEW, FindQuery::new("n", true, false));
    let on_disk = [(0, 1, 2), (0, 6, 7), (1, 8, 9)];
    assert_eq!(found_in_preview(&rt, &key), Some(on_disk.to_vec()));
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    draft_ready(&mut rt, &key);

    // A typed line with two matches above the match: both listed at once.
    rt.edit_draft(&key, replaced((0, 0), (0, 0), "needle needle\n"));
    assert_eq!(
        file_lines(&rt, &key, "src/main.rs"),
        Some(vec![(1, 2), (3, 1)])
    );
    let typed = [(0, 0, 1), (0, 7, 8), (1, 1, 2), (1, 6, 7), (2, 8, 9)];
    assert_eq!(found_in_preview(&rt, &key), Some(typed.to_vec()));
    // The files after it keep their lines.
    assert_eq!(file_lines(&rt, &key, "tests/t.rs"), Some(vec![(1, 1)]));
    let state = rt.repo(&key).expect("repo");
    assert_eq!(state.search_preview_marks(4), [1, 0, 1, 0]);
    assert_eq!(state.search_draft_dirty(), Some(Path::new("src/main.rs")));
    let (_, draft) = state.search_draft().expect("draft");
    assert_eq!(draft.line_text(0), "needle needle");
    let search = state.repo_search().expect("search");
    assert_eq!(search.results().expect("results").match_count(), 3 + 1 + 2);
    // Every match typed away: the file stays listed with none.
    rt.edit_draft(&key, replaced((0, 0), (2, 19), ""));
    assert_eq!(file_lines(&rt, &key, "src/main.rs"), Some(vec![]));
    // A search that does not find it shows what it finds; the edits stay.
    rt.search_repo(&key, query("haystack"));
    wait_search(&mut rt, &key);
    wait_preview(&mut rt, &key, SPACED);
    assert_eq!(file_lines(&rt, &key, "src/main.rs"), None);
    // Find stays on, over the file previewed now.
    rt.set_find(&key, PREVIEW, FindQuery::new("haystack", true, true));
    let found = found_in_preview(&rt, &key).expect("a file");
    assert!(!found.is_empty());
    let state = rt.repo(&key).expect("repo");
    assert!(state.is_unsaved(Path::new("src/main.rs")));
    // One that finds it on disk lists it as its edits have it.
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    poll_until(&mut rt, |rt, _| {
        file_lines(rt, &key, "src/main.rs") == Some(vec![])
    });
    // Discard: the search reads the disk again.
    rt.discard_drafts(&key, &[PathBuf::from("src/main.rs")]);
    poll_until(&mut rt, |rt, _| {
        file_lines(rt, &key, "src/main.rs") == Some(vec![(2, 1)])
    });
    assert_eq!(
        read(&repo, "src/main.rs"),
        b"fn main() {\n    let needle = 1;\n}\n"
    );

    // Save writes the file; the rerun lists it from disk, the draft clean.
    rt.search_repo(&key, query("needle"));
    wait_search(&mut rt, &key);
    rt.select_search_line(&key, Some(line_index(&rt, &key, "src/main.rs", 2)));
    wait_preview(&mut rt, &key, "src/main.rs");
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    draft_ready(&mut rt, &key);
    rt.edit_draft(&key, replaced((0, 0), (0, 0), "// needle\n"));
    let job = rt.save_draft(&key, false);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    wait_search(&mut rt, &key);
    assert_eq!(
        read(&repo, "src/main.rs"),
        b"// needle\nfn main() {\n    let needle = 1;\n}\n"
    );
    assert_eq!(
        file_lines(&rt, &key, "src/main.rs"),
        Some(vec![(1, 1), (3, 1)])
    );
    let state = rt.repo(&key).expect("repo");
    assert!(state.search_draft().is_some());
    assert!(state.search_draft_dirty().is_none());

    // A commit's preview takes no typing.
    rt.search_repo(
        &key,
        SearchQuery {
            rev: Some(repo.head()),
            ..query("needle")
        },
    );
    wait_search(&mut rt, &key);
    wait_preview(&mut rt, &key, SPACED);
    let state = rt.repo(&key).expect("repo");
    assert!(state.search_draft().is_none());
    assert!(!state.draft_editable_in(DiffSlot::Search));
    // Find reads it all the same.
    rt.set_find(&key, PREVIEW, FindQuery::new("needle", true, false));
    assert!(found_in_preview(&rt, &key).is_some_and(|f| !f.is_empty()));
    rt.set_find(&key, PREVIEW, None);
    assert_eq!(found_in_preview(&rt, &key), None);
    assert!(!rt.begin_draft(&key, DiffSlot::Search));
}

/// A search's version on one sample: a branch by its full or short name, a
/// tag and a branch of one name, a branch that moves (the results and the
/// selection carried over) and is deleted (nothing can be written until the
/// working copy's results and preview are in), and refs gone before the
/// search.
#[test]
fn a_searched_branch_is_followed_until_it_is_deleted() {
    fn state<'a>(rt: &'a Runtime, key: &Path) -> &'a gitbello_core::runtime::RepoSearch {
        rt.repo(key).and_then(|s| s.repo_search()).expect("search")
    }
    fn at(rev: &str) -> SearchQuery {
        SearchQuery {
            rev: Some(rev.to_owned()),
            ..query("needle")
        }
    }
    fn first_line(rt: &Runtime, key: &Path) -> String {
        let search = state(rt, key);
        let preview = search.preview().expect("preview");
        let text = preview.text();
        if text.line_count() == 0 {
            return String::new();
        }
        String::from_utf8_lossy(text.line_text(0)).into_owned()
    }
    let repo = sample();
    let main = repo.head();
    repo.git(&["tag", "topic"]);
    repo.checkout("main");
    repo.git(&["checkout", "--quiet", "-b", "topic"]);
    let topic = repo.commit(
        "src/main.rs",
        "// topic\nfn main() {\n    let needle = 1;\n}\n",
        "Topic",
    );
    repo.checkout("main");
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);

    // A branch and a tag of one name, each by its full name.
    rt.search_repo(&key, at("refs/tags/topic"));
    assert_eq!(state(&rt, &key).version().oid(), Some(main.as_str()));
    rt.search_repo(&key, at("refs/heads/topic"));
    wait_search(&mut rt, &key);
    let search = state(&rt, &key);
    assert_eq!(search.version().spec(), "refs/heads/topic");
    assert_eq!(search.query().rev.as_deref(), Some(topic.as_str()));
    assert!(!search.shows_working_copy());
    rt.select_search_line(&key, Some(line_index(&rt, &key, "src/main.rs", 3)));
    wait_preview(&mut rt, &key, "src/main.rs");
    assert_eq!(first_line(&rt, &key), "// topic");

    // It moves: the results and the preview stay until the new run is in.
    repo.checkout("topic");
    let moved = repo.commit(
        "src/main.rs",
        "// moved\n\nfn main() {\n    let needle = 1;\n}\n",
        "Move",
    );
    repo.checkout("main");
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        let search = state(rt, &key);
        if search.query().rev.as_deref() == Some(topic.as_str()) {
            assert_eq!(first_line(rt, &key), "// topic");
            assert_eq!(selected(rt, &key), Some((PathBuf::from("src/main.rs"), 3)));
        }
        search.query().rev.as_deref() == Some(moved.as_str()) && first_line(rt, &key) == "// moved"
    });
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("src/main.rs"), 4)));
    // The same search again changes nothing.
    let rows = state(&rt, &key).row_count();
    rt.search_repo(&key, at("refs/heads/topic"));
    assert_eq!(state(&rt, &key).row_count(), rows);

    // It is deleted: the working copy takes over, never writable while the
    // branch's results or preview are still shown.
    settle(&mut rt, &key);
    repo.git(&["branch", "--quiet", "-D", "topic"]);
    rt.refresh(&key, RefreshSet::all());
    let lost = |seen: &[RuntimeEvent], name: &str| {
        seen.iter()
            .any(|e| matches!(e, RuntimeEvent::RepoSearchVersionLost { name: n, .. } if n == name))
    };
    let mut written_early = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut seen = Vec::new();
    loop {
        assert!(std::time::Instant::now() < deadline, "timed out: {seen:#?}");
        seen.extend(rt.poll());
        let editable = rt
            .repo(&key)
            .is_some_and(|s| s.draft_editable_in(DiffSlot::Search));
        let of_branch = first_line(&rt, &key) != "fn main() {";
        if of_branch {
            written_early |= editable || rt.begin_draft(&key, DiffSlot::Search);
            written_early |= rt.replace_search(&key, ReplaceScope::All, "pin").is_some();
        } else if editable {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!written_early);
    assert!(lost(&seen, "topic"));
    assert!(state(&rt, &key).version().is_working_copy());
    assert_eq!(selected(&rt, &key), Some((PathBuf::from("src/main.rs"), 2)));

    // A saved search of a ref that is gone: the working copy's at once.
    rt.search_repo(&key, at("refs/heads/topic"));
    assert!(lost(&rt.poll(), "topic"));
    assert!(state(&rt, &key).shows_working_copy());
    // By a short name only the tag has now.
    rt.search_repo(&key, at("topic"));
    assert_eq!(
        state(&rt, &key).version().ref_name(),
        Some("refs/tags/topic")
    );
    // A commit is never followed.
    rt.search_repo(&key, at(&main));
    assert_eq!(state(&rt, &key).version().spec(), main);

    // The picker's lookup: only the newest one answers.
    rt.find_revision(&key, "HEAD~1");
    let newest = rt.find_revision(&key, " topic ").expect("a job");
    let seen = poll_until(&mut rt, |_, seen| {
        seen.iter().any(
            |e| matches!(e, RuntimeEvent::RevisionFound { job, found: Ok(Some(c)), .. } if *job == newest && c.oid == main),
        )
    });
    let unknown = rt.find_revision(&key, "v9.9").expect("a job");
    poll_until(&mut rt, |_, seen| {
        seen.iter().any(
            |e| matches!(e, RuntimeEvent::RevisionFound { job, found: Ok(None), .. } if *job == unknown),
        )
    });
    let answers = seen
        .iter()
        .filter(|e| matches!(e, RuntimeEvent::RevisionFound { .. }));
    assert!(answers.count() <= 2);
}
