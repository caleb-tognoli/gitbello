//! The diff header's line, word and character counts (docs/DIFF_VIEW.md
//! §Counts): which files the lists pick, and the lists changed while a diff
//! shows.

use crate::support;

use std::path::Path;

use gitbello_core::config::{ChangeCounts, Config};
use gitbello_core::diff::counts::TextCounts;
use gitbello_core::runtime::Runtime;
use support::rt::poll_until;
use support::TestRepo;

/// Selects `path` in Changes and waits for its diff.
fn select(rt: &mut Runtime, key: &Path, path: &str) -> TextCounts {
    rt.select_change(key, Path::new(path), false);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.target().path == Path::new(path) && d.diff().is_some())
    });
    shown(rt, key)
}

fn shown(rt: &Runtime, key: &Path) -> TextCounts {
    rt.repo(key)
        .and_then(|s| s.diff())
        .and_then(|d| d.diff())
        .expect("a diff shows")
        .counts
}

fn words(counts: &TextCounts) -> Option<(u32, u32)> {
    counts.words.map(|c| (c.added, c.removed))
}

#[test]
fn the_lists_pick_each_files_counts() {
    let repo = TestRepo::init();
    repo.write(
        "notes.md",
        "The quick brown fox jumps\nover the lazy dog.\n\nUntouched.\n",
    );
    repo.write("main.rs", "fn main() {}\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "-m", "First"]);
    // One word changed and the paragraph re-wrapped around it.
    repo.write(
        "notes.md",
        "The quick red fox\njumps over the lazy dog.\n\nUntouched.\n",
    );
    repo.write("main.rs", "fn main() { run(); }\n");

    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    });

    // Defaults: lines everywhere, words in prose, characters nowhere.
    let md = select(&mut rt, &key, "notes.md");
    assert!(md.lines && md.chars.is_none());
    assert_eq!(
        words(&md),
        Some((1, 1)),
        "the word, not the re-wrapped lines"
    );
    let rs = select(&mut rt, &key, "main.rs");
    assert_eq!(rs, TextCounts::default());
    assert!(rt.repo(&key).unwrap().counts_lines(Path::new("main.rs")));

    // New lists count the diff shown again, without reading it again.
    let lists = ChangeCounts {
        lines: vec!["*".into(), "!*.rs".into()],
        words: vec!["*.md".into()],
        chars: vec!["*.rs".into()],
    };
    rt.set_change_counts(lists.clone()).unwrap();
    assert_eq!(rt.config().change_counts, lists);
    let rs = shown(&rt, &key);
    assert!(!rs.lines && rs.words.is_none());
    let chars = rs.chars.unwrap();
    assert_eq!((chars.added, chars.removed), (8, 0), "` run(); ` added");
    assert!(!rt.repo(&key).unwrap().counts_lines(Path::new("main.rs")));
    // And the next diff read uses them.
    let md = select(&mut rt, &key, "notes.md");
    assert!(md.lines && md.chars.is_none() && md.words.is_some());
}
