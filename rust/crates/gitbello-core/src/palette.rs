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
    file_match(query, path, false).map(|(score, _)| score)
}

/// [`file_score`], matching letters in case when `case_sensitive`, with the
/// character indices of `path` the match took.
pub fn file_match(query: &str, path: &str, case_sensitive: bool) -> Option<(i32, Vec<usize>)> {
    let name_start = path.rfind('/').map_or(0, |i| i + 1);
    let name = &path[name_start..];
    let name_offset = path[..name_start].chars().count();
    let by_name = fuzzy::matched(query, name, case_sensitive).map(|(s, positions)| {
        let positions = positions.into_iter().map(|p| p + name_offset).collect();
        (s + NAME_BONUS, positions)
    });
    let by_path = fuzzy::matched(query, path, case_sensitive);
    let depth = i32::try_from(path.matches('/').count().min(3)).unwrap_or(3);
    let stem = name.split('.').next().unwrap_or(name);
    let typed = query.trim();
    let whole_stem = !stem.is_empty()
        && if case_sensitive {
            stem == typed
        } else {
            stem.eq_ignore_ascii_case(typed)
        };
    let bonus = if whole_stem { STEM_BONUS } else { 0 };
    let best = match (by_name, by_path) {
        (Some(name), Some(path)) => Some(if path.0 > name.0 { path } else { name }),
        (name, path) => name.or(path),
    };
    best.map(|(s, positions)| (s + bonus - depth * DEPTH_PENALTY, positions))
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

fn keep_best<K: Ord>(best: &mut Vec<(K, &str)>, limit: usize) {
    best.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.len().cmp(&b.1.len()))
            .then(a.1.cmp(b.1))
    });
    best.dedup_by(|a, b| a.1 == b.1);
    best.truncate(limit);
}

/// How [`match_names`] compares: Search's Match case and Whole word.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NameOptions {
    /// Letters must match in case.
    pub match_case: bool,
    /// The text must equal whole sections of the path (a folder, or the
    /// file's name with or without its extension), not a fuzzy subsequence.
    pub whole_word: bool,
}

/// A path matching Search's text by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameMatch {
    /// Repository-relative, with `/` separators.
    pub path: String,
    pub score: i32,
    /// The path has every typed word unbroken (or, with `whole_word`, as
    /// whole sections), not only the letters scattered through it.
    pub contains: bool,
    /// The matched characters, as `[start, end)` character offsets in `path`.
    pub ranges: Vec<(u32, u32)>,
}

/// The best `limit` of `paths` whose path matches `query` (fuzzily, as the
/// palette ranks files, or by whole sections with `whole_word`): those that
/// contain the typed words first, then those with only the letters in order,
/// each best first; ties go to the shorter path, then in path order. Nothing
/// for an empty query.
pub fn match_names<'a>(
    query: &str,
    paths: impl IntoIterator<Item = &'a str>,
    options: NameOptions,
    limit: usize,
) -> Vec<NameMatch> {
    if query.trim().is_empty() || limit == 0 {
        return Vec::new();
    }
    let ranked: Vec<((bool, i32), &str)> = if options.whole_word {
        let mut best: Vec<((bool, i32), &str)> = Vec::new();
        for path in paths {
            if let Some((score, _)) = section_match(query, path, options.match_case) {
                best.push(((true, score), path));
                if best.len() >= limit * 64 {
                    keep_best(&mut best, limit);
                }
            }
        }
        keep_best(&mut best, limit);
        best
    } else {
        let wanted: Vec<char> = query
            .chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        let mut best: Vec<((bool, i32), &str)> = Vec::new();
        for path in paths {
            if !may_match(&wanted, path) {
                continue;
            }
            if let Some((score, _)) = file_match(query, path, options.match_case) {
                let contains = contained(query, path, options.match_case).is_some();
                best.push(((contains, score), path));
                if best.len() >= limit * 64 {
                    keep_best(&mut best, limit);
                }
            }
        }
        keep_best(&mut best, limit);
        best
    };
    // Positions only for the few kept: cheaper than for every candidate.
    ranked
        .into_iter()
        .map(|((contains, score), path)| {
            let ranges = if options.whole_word {
                section_match(query, path, options.match_case)
                    .map(|(_, range)| vec![range])
                    .unwrap_or_default()
            } else {
                contained(query, path, options.match_case)
                    .or_else(|| {
                        file_match(query, path, options.match_case).map(|(_, positions)| positions)
                    })
                    .map(|positions| ranges_of(&positions))
                    .unwrap_or_default()
            };
            NameMatch {
                path: path.to_owned(),
                score,
                contains,
                ranges,
            }
        })
        .collect()
}

/// The character indices of the words of `query` in `path`, each unbroken
/// and one after the other: in the file's name when it has them all, else
/// anywhere in the path; `None` when a word is missing or broken up.
fn contained(query: &str, path: &str, case_sensitive: bool) -> Option<Vec<usize>> {
    let same =
        |a: char, b: char| a == b || (!case_sensitive && a.to_lowercase().eq(b.to_lowercase()));
    let words: Vec<Vec<char>> = query
        .split_whitespace()
        .map(|word| word.chars().collect())
        .collect();
    if words.is_empty() {
        return None;
    }
    let chars: Vec<char> = path.chars().collect();
    let find_from = |start: usize| -> Option<Vec<usize>> {
        let mut from = start;
        let mut positions = Vec::new();
        for word in &words {
            let at = chars
                .get(from..)?
                .windows(word.len())
                .position(|run| run.iter().zip(word).all(|(&a, &b)| same(a, b)))?;
            positions.extend(from + at..from + at + word.len());
            from += at + word.len();
        }
        Some(positions)
    };
    let name = chars.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
    find_from(name).or_else(|| find_from(0))
}

/// Added when a whole-section match ends at the file's name, so `player`
/// puts `src/player.gd` above `src/player/state.gd`.
const SECTION_NAME_BONUS: i32 = 10;

/// Whether `query` equals a run of whole sections of `path` (its last one
/// compared with and without the extension): the score and the run's
/// character range in `path`.
fn section_match(query: &str, path: &str, case_sensitive: bool) -> Option<(i32, (u32, u32))> {
    let wanted: Vec<&str> = query.trim().trim_matches('/').split('/').collect();
    if wanted.iter().any(|w| w.is_empty()) {
        return None;
    }
    let sections: Vec<&str> = path.split('/').collect();
    let equal = |a: &str, b: &str| {
        if case_sensitive {
            a == b
        } else {
            a.chars()
                .flat_map(char::to_lowercase)
                .eq(b.chars().flat_map(char::to_lowercase))
        }
    };
    let last = sections.len() - 1;
    let depth = i32::try_from(last.min(3)).unwrap_or(3);
    // Character offset of each section's start.
    let mut starts: Vec<usize> = Vec::with_capacity(sections.len());
    let mut offset = 0;
    for section in &sections {
        starts.push(offset);
        offset += section.chars().count() + 1;
    }
    let mut best: Option<(i32, (u32, u32))> = None;
    for start in 0..sections.len().saturating_sub(wanted.len() - 1) {
        let end = start + wanted.len() - 1;
        let mut matched_len: Option<usize> = None;
        let fits = wanted.iter().enumerate().all(|(k, w)| {
            let section = sections[start + k];
            if start + k < last {
                return equal(section, w);
            }
            // The file's name, or it without one or all of its extensions.
            let candidates = [
                Some(section),
                section.rfind('.').filter(|&i| i > 0).map(|i| &section[..i]),
                section.find('.').filter(|&i| i > 0).map(|i| &section[..i]),
            ];
            let hit = candidates.into_iter().flatten().find(|c| equal(c, w));
            matched_len = hit.map(|c| c.chars().count());
            hit.is_some()
        });
        if !fits {
            continue;
        }
        let from = starts[start];
        let to = if end == last {
            starts[end] + matched_len.unwrap_or(0)
        } else {
            starts[end] + sections[end].chars().count()
        };
        let bonus = if end == last { SECTION_NAME_BONUS } else { 0 };
        let score = 20 + bonus - depth * DEPTH_PENALTY;
        let range = (
            u32::try_from(from).unwrap_or(u32::MAX),
            u32::try_from(to).unwrap_or(u32::MAX),
        );
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, range));
        }
    }
    best
}

/// Sorted character indices as `[start, end)` runs.
fn ranges_of(positions: &[usize]) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for &p in positions {
        let p = u32::try_from(p).unwrap_or(u32::MAX);
        match ranges.last_mut() {
            Some(last) if last.1 == p => last.1 = p + 1,
            _ => ranges.push((p, p.saturating_add(1))),
        }
    }
    ranges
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

    fn names(found: &[NameMatch]) -> Vec<&str> {
        found.iter().map(|f| f.path.as_str()).collect()
    }

    #[test]
    fn name_matches_carry_their_ranges() {
        let found = match_names(
            "player",
            ["src/player.gd", "src/game.gd", "tests/player_test.gd"],
            NameOptions::default(),
            20,
        );
        assert_eq!(names(&found), ["src/player.gd", "tests/player_test.gd"]);
        assert_eq!(found[0].ranges, [(4, 10)]);
        let found = match_names("plgd", ["src/player.gd"], NameOptions::default(), 20);
        assert_eq!(found[0].ranges, [(4, 6), (11, 13)]);
        // Non-ASCII paths count characters, not bytes.
        let found = match_names("guide", ["docs/è/guide.md"], NameOptions::default(), 20);
        assert_eq!(found[0].ranges, [(7, 12)]);
    }

    #[test]
    fn names_containing_the_words_come_before_scattered_letters() {
        // "stop": `st_op.rs` scores well as letters at word starts.
        let paths = [
            "st_op.rs",
            "docs/tooltips/unstoppable.md",
            "src/stop/state.rs",
            "History.svg.import",
        ];
        let found = match_names("stop", paths, NameOptions::default(), 20);
        let contains: Vec<(&str, bool)> = found
            .iter()
            .map(|f| (f.path.as_str(), f.contains))
            .collect();
        assert_eq!(
            contains,
            [
                ("src/stop/state.rs", true),
                ("docs/tooltips/unstoppable.md", true),
                ("st_op.rs", false),
                ("History.svg.import", false)
            ]
        );
        assert_eq!(found[1].ranges, [(16, 20)], "the unbroken word");
        // They take the places there are.
        let found = match_names("stop", paths, NameOptions::default(), 2);
        assert!(found.iter().all(|f| f.contains));

        let one = |query: &str, path: &str, options: NameOptions| {
            let found = match_names(query, [path], options, 20);
            found.first().map(|f| (f.contains, f.ranges.clone()))
        };
        let any = NameOptions::default();
        // Each typed word unbroken, in order, the file's name first.
        assert_eq!(
            one("search view", "search/search_view.gd", any),
            Some((true, vec![(7, 13), (14, 18)]))
        );
        assert_eq!(
            one("src view", "src/search_view.gd", any),
            Some((true, vec![(0, 3), (11, 15)]))
        );
        assert!(!one("srch view", "src/search_view.gd", any).unwrap().0);
        // Any case, or as typed.
        assert!(one("STOP", "src/stop.rs", any).unwrap().0);
        let case = NameOptions {
            match_case: true,
            whole_word: false,
        };
        assert!(one("STOP", "src/stop.rs", case).is_none());
        // Whole word only takes whole sections: they contain it.
        let word = NameOptions {
            match_case: false,
            whole_word: true,
        };
        assert!(one("stop", "src/stop.rs", word).unwrap().0);
    }

    #[test]
    fn match_case_compares_letters_in_case() {
        let case = NameOptions {
            match_case: true,
            whole_word: false,
        };
        let found = match_names("Player", ["src/player.gd", "src/Player.gd"], case, 20);
        assert_eq!(names(&found), ["src/Player.gd"]);
        let any = match_names("Player", ["src/player.gd"], NameOptions::default(), 20);
        assert_eq!(any.len(), 1);
    }

    #[test]
    fn whole_word_takes_whole_sections() {
        let word = NameOptions {
            match_case: false,
            whole_word: true,
        };
        let paths = [
            "src/player.gd",
            "src/player/state.gd",
            "src/players.gd",
            "src/player.test.ts",
            "lib/my_player.rs",
            "Player",
        ];
        let found = match_names("player", paths, word, 20);
        assert_eq!(
            names(&found),
            [
                "Player",
                "src/player.gd",
                "src/player.test.ts",
                "src/player/state.gd"
            ],
            "names before folders, shallow first"
        );
        assert_eq!(found[1].ranges, [(4, 10)]);
        assert_eq!(found[3].ranges, [(4, 10)], "the folder");
        // With or without the extension, and runs of sections.
        assert_eq!(
            names(&match_names("player.test", paths, word, 20)),
            ["src/player.test.ts"]
        );
        assert_eq!(
            names(&match_names("player.gd", paths, word, 20)),
            ["src/player.gd"]
        );
        let run = match_names("src/player", paths, word, 20);
        assert_eq!(run[0].path, "src/player.gd");
        assert_eq!(run[0].ranges, [(0, 10)]);
        let case = NameOptions {
            match_case: true,
            whole_word: true,
        };
        assert_eq!(names(&match_names("Player", paths, case, 20)), ["Player"]);
    }

    #[test]
    fn name_matches_are_capped() {
        let paths: Vec<String> = (0..100).map(|i| format!("a/player_{i}.gd")).collect();
        let found = match_names(
            "player",
            paths.iter().map(String::as_str),
            NameOptions::default(),
            20,
        );
        assert_eq!(found.len(), 20);
        assert!(match_names(
            " ",
            paths.iter().map(String::as_str),
            NameOptions::default(),
            20
        )
        .is_empty());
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
