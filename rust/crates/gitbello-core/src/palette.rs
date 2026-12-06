//! The command palette's file search and its recent picks.
//!
//! Files are ranked here so the palette never receives a repository's whole
//! file list: it asks for the best few for each query. Recent picks are an
//! app-wide list of entry keys, newest first, kept in UI state; the palette
//! shows the ones that exist where it opens.

use crate::fuzzy;

/// UI state's app-wide list holding the palette's recent picks.
pub const RECENT_KEY: &str = "palette_recent";

/// How many recent picks are kept. More than the palette shows, since a
/// branch, worktree or file pick shows only in its own repository.
pub const RECENT_CAP: usize = 50;

/// Added to a file's score when the query matches its name alone, so
/// "readme" puts `README.md` above `docs/readme-images/logo.png`.
const NAME_BONUS: i32 = 4;

/// Added when the query is the file's whole name before its extension, so
/// "main" puts `main.gd` above `mainline.md`.
const STEM_BONUS: i32 = 6;

/// Taken off a file's score per folder above it (at most three), so
/// `README.md` comes before `t/README`.
const DEPTH_PENALTY: i32 = 2;

/// A file matching the palette's query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteFile {
    /// Repository-relative, with `/` separators.
    pub path: String,
    /// Comparable with [`fuzzy::score`] of the palette's other entries.
    pub score: i32,
}

/// Score of `path` for `query`: the better of matching its file name alone
/// (with a bonus) and matching the whole path, less a little per folder;
/// `None` if neither matches.
pub fn file_score(query: &str, path: &str) -> Option<i32> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let by_name = fuzzy::score(query, name).map(|s| s + NAME_BONUS);
    let by_path = fuzzy::score(query, path);
    let depth = i32::try_from(path.matches('/').count().min(3)).unwrap_or(3);
    let stem = name.split('.').next().unwrap_or(name);
    let whole_stem = !stem.is_empty() && stem.eq_ignore_ascii_case(query.trim());
    let bonus = if whole_stem { STEM_BONUS } else { 0 };
    by_name
        .max(by_path)
        .map(|s| s + bonus - depth * DEPTH_PENALTY)
}

/// Whether every character of `query` (lowercase, no whitespace) appears in
/// `path` in order: a cheap check before scoring.
fn may_match(query: &[char], path: &str) -> bool {
    let mut next = query.iter().peekable();
    for c in path.chars().flat_map(char::to_lowercase) {
        if next.peek() == Some(&&c) {
            next.next();
        }
    }
    next.peek().is_none()
}

/// The best `limit` of `paths` for `query`, best first; ties go to the
/// shorter path, then in path order. Nothing for an empty query.
pub fn rank_files<'a>(
    query: &str,
    paths: impl IntoIterator<Item = &'a str>,
    limit: usize,
) -> Vec<PaletteFile> {
    if query.trim().is_empty() || limit == 0 {
        return Vec::new();
    }
    let wanted: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let mut best: Vec<(i32, &str)> = Vec::new();
    for path in paths {
        if !may_match(&wanted, path) {
            continue;
        }
        let Some(score) = file_score(query, path) else {
            continue;
        };
        best.push((score, path));
        // Trim now and then so a huge list never holds every match.
        if best.len() >= limit * 64 {
            keep_best(&mut best, limit);
        }
    }
    keep_best(&mut best, limit);
    best.into_iter()
        .map(|(score, path)| PaletteFile {
            path: path.to_owned(),
            score,
        })
        .collect()
}

fn keep_best(best: &mut Vec<(i32, &str)>, limit: usize) {
    best.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.len().cmp(&b.1.len()))
            .then(a.1.cmp(b.1))
    });
    best.dedup_by(|a, b| a.1 == b.1);
    best.truncate(limit);
}

/// Puts `key` first in `recent` (moving it if it is there already) and
/// keeps at most [`RECENT_CAP`] keys.
pub fn push_recent(recent: &mut Vec<String>, key: &str) {
    recent.retain(|k| k != key);
    recent.insert(0, key.to_owned());
    recent.truncate(RECENT_CAP);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_match_beats_a_longer_path_match() {
        let files = rank_files(
            "readme",
            [
                "docs/readme-images/logo.png",
                "t/README",
                "README.md",
                "src/reader/mod.rs",
            ],
            8,
        );
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            ["README.md", "t/README", "docs/readme-images/logo.png"]
        );
        assert!(files[0].score > files[1].score);
    }

    #[test]
    fn the_whole_stem_beats_a_longer_name() {
        let files = rank_files(
            "main",
            ["docs/mainline.md", "tests/main_test.gd", "src/app/main.gd"],
            8,
        );
        assert_eq!(files[0].path, "src/app/main.gd");
    }

    #[test]
    fn a_query_with_a_folder_matches_the_path() {
        let files = rank_files("app/main", ["godot/app/main/main.gd", "main.rs"], 8);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "godot/app/main/main.gd");
    }

    #[test]
    fn keeps_the_best_few_of_many() {
        let paths: Vec<String> = (0..5000).map(|i| format!("src/mod_{i}.rs")).collect();
        let mut with_best = paths.clone();
        with_best.push("mod.rs".to_owned());
        let files = rank_files("mod", with_best.iter().map(String::as_str), 3);
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].path, "mod.rs");
        assert_eq!(
            files[1].path, "src/mod_0.rs",
            "ties: shorter, then path order"
        );
    }

    #[test]
    fn nothing_for_an_empty_query_or_no_match() {
        assert!(rank_files("  ", ["a.rs"], 8).is_empty());
        assert!(rank_files("zz", ["a.rs"], 8).is_empty());
        assert!(rank_files("a", ["a.rs"], 0).is_empty());
    }

    #[test]
    fn recent_picks_move_to_the_front_and_are_capped() {
        let mut recent = vec!["action:a".to_owned(), "action:b".to_owned()];
        push_recent(&mut recent, "action:b");
        assert_eq!(recent, ["action:b", "action:a"]);
        for i in 0..RECENT_CAP + 5 {
            push_recent(&mut recent, &format!("file:r:{i}"));
        }
        assert_eq!(recent.len(), RECENT_CAP);
        assert_eq!(recent[0], format!("file:r:{}", RECENT_CAP + 4));
    }
}
