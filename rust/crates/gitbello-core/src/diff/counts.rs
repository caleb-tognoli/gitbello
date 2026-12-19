//! Change counts (docs/DIFF_VIEW.md §Counts): how many lines, words and
//! characters a diff adds and removes, for its header. Three lists of
//! `.gitignore`-style patterns (the Folded files matcher,
//! [`PatternList`]) pick which counts a file shows: lines for every file,
//! words for prose and characters for none, by default.
//!
//! Words and characters come from a diff of each change block (the block's
//! removed lines against its added lines, each line with its line break),
//! so a paragraph re-wrapped around one edit counts that edit, not its
//! lines. A word is a run of letters, digits and `_` in any script;
//! punctuation alone is no word. The block's words are diffed first; the
//! words both sides share anchor a character diff of each gap between
//! them, which counts every character added or removed, spaces and line
//! breaks included.

use std::path::Path;

use super::markdown::seq::{self, Edit};
use super::{strip_bom, DiffContent, FileDiff, LineKind};
use crate::folded::PatternList;

/// The patterns whose files show line counts by default.
pub const DEFAULT_LINES: &[&str] = &["*"];
/// The patterns whose files show word counts by default: prose.
pub const DEFAULT_WORDS: &[&str] = &["*.md", "*.markdown", "*.txt", "*.rst", "*.adoc", "*.tex"];
/// The patterns whose files show character counts by default: none.
pub const DEFAULT_CHARS: &[&str] = &[];

/// Words of a change block (both sides) past which its middle is not
/// searched: what lies between the block's common start and end counts as
/// changed, an estimate.
const MAX_BLOCK_TOKENS: usize = 20_000;

/// Characters of a gap between shared words (both sides) past which the
/// gap counts whole, an estimate.
const MAX_RUN_CHARS: usize = 4_000;

/// What a diff adds and removes in one unit; `estimate` when part of it was
/// too large to diff exactly and counts whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub added: u32,
    pub removed: u32,
    pub estimate: bool,
}

/// The counts a diff's header shows: its lines (`additions` and `deletions`
/// of the [`FileDiff`]) when `lines`, its words and characters when counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextCounts {
    pub lines: bool,
    pub words: Option<Count>,
    pub chars: Option<Count>,
}

impl Default for TextCounts {
    fn default() -> Self {
        Self {
            lines: true,
            words: None,
            chars: None,
        }
    }
}

/// The three lists, compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountRules {
    lines: PatternList,
    words: PatternList,
    chars: PatternList,
}

impl Default for CountRules {
    fn default() -> Self {
        Self::new(DEFAULT_LINES, DEFAULT_WORDS, DEFAULT_CHARS)
    }
}

impl CountRules {
    pub fn new<S: AsRef<str>>(lines: &[S], words: &[S], chars: &[S]) -> Self {
        Self {
            lines: PatternList::new(lines),
            words: PatternList::new(words),
            chars: PatternList::new(chars),
        }
    }

    /// Whether `path` shows its line counts.
    pub fn counts_lines(&self, path: &Path) -> bool {
        self.lines.matches(path)
    }

    /// The counts `diff` of the file at `path` shows. Only text diffs count
    /// words and characters.
    pub fn counts(&self, path: &Path, diff: &FileDiff) -> TextCounts {
        let text = diff.content == DiffContent::Text;
        let words = text && self.words.matches(path);
        let chars = text && self.chars.matches(path);
        let (word_count, char_count) = if words || chars {
            count(diff, chars)
        } else {
            Default::default()
        };
        TextCounts {
            lines: self.lines.matches(path),
            words: words.then_some(word_count),
            chars: chars.then_some(char_count),
        }
    }
}

/// The words and (when `chars`) characters `diff` adds and removes.
fn count(diff: &FileDiff, chars: bool) -> (Count, Count) {
    let (mut words, mut characters) = (Count::default(), Count::default());
    let (mut old, mut new) = (String::new(), String::new());
    let mut flush = |old: &mut String, new: &mut String| {
        if !old.is_empty() || !new.is_empty() {
            count_block(old, new, chars, &mut words, &mut characters);
            old.clear();
            new.clear();
        }
    };
    for line in diff.lines(0, diff.line_count()) {
        let side = match line.kind {
            LineKind::Removed => &mut old,
            LineKind::Added => &mut new,
            LineKind::Hunk | LineKind::Context => {
                flush(&mut old, &mut new);
                continue;
            }
        };
        let text = strip_bom(line.text);
        let text = text.strip_suffix(b"\r").unwrap_or(text);
        side.push_str(&String::from_utf8_lossy(text));
        if !line.no_newline {
            side.push('\n');
        }
    }
    flush(&mut old, &mut new);
    (words, characters)
}

/// Adds one change block's words and characters: `old` (its removed lines)
/// against `new` (its added lines). The words are diffed first; the words
/// they share anchor the rest, and each gap between two anchors (changed
/// words, punctuation, spaces, line breaks) is diffed character by
/// character.
fn count_block(old: &str, new: &str, chars: bool, words: &mut Count, characters: &mut Count) {
    let (a, b) = (word_spans(old), word_spans(new));
    let (a_words, b_words): (Vec<&str>, Vec<&str>) = (
        a.iter().map(|&(s, e)| &old[s..e]).collect(),
        b.iter().map(|&(s, e)| &new[s..e]).collect(),
    );
    let (edits, exact) = seq::diff_capped(&a_words, &b_words, MAX_BLOCK_TOKENS);
    if !exact {
        words.estimate = true;
        characters.estimate = true;
    }
    let mut gap = |old_gap: &str, new_gap: &str| {
        if chars && (!old_gap.is_empty() || !new_gap.is_empty()) {
            let run = count_chars(old_gap, new_gap);
            characters.removed += run.removed;
            characters.added += run.added;
            characters.estimate |= run.estimate;
        }
    };
    // Where the gap after the last shared word starts, in each side.
    let (mut at_old, mut at_new) = (0, 0);
    for edit in edits {
        match edit {
            Edit::Equal(i, j) => {
                gap(&old[at_old..a[i].0], &new[at_new..b[j].0]);
                (at_old, at_new) = (a[i].1, b[j].1);
            }
            Edit::Delete(_) => words.removed += 1,
            Edit::Insert(_) => words.added += 1,
        }
    }
    gap(&old[at_old..], &new[at_new..]);
}

/// The characters a gap between shared words removes (`old`) and adds
/// (`new`).
fn count_chars(old: &str, new: &str) -> Count {
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    if a.is_empty() || b.is_empty() || a.len() + b.len() > MAX_RUN_CHARS {
        return Count {
            removed: to_u32(a.len()),
            added: to_u32(b.len()),
            estimate: !a.is_empty() && !b.is_empty(),
        };
    }
    let (edits, exact) = seq::diff_capped(&a, &b, MAX_RUN_CHARS);
    let mut count = Count {
        estimate: !exact,
        ..Count::default()
    };
    for edit in edits {
        match edit {
            Edit::Equal(..) => {}
            Edit::Delete(_) => count.removed += 1,
            Edit::Insert(_) => count.added += 1,
        }
    }
    count
}

/// Whether `c` belongs to a word.
fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The byte ranges of `text`'s words (runs of [`word_char`]).
fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        match (word_char(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_diff;

    /// The diff of `path` turning the lines `old` into `new` (one hunk).
    fn diff_of(path: &str, old: &[&str], new: &[&str]) -> FileDiff {
        let mut out = format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,{} +1,{} @@\n",
            old.len(),
            new.len()
        );
        for line in old {
            out.push_str(&format!("-{line}\n"));
        }
        for line in new {
            out.push_str(&format!("+{line}\n"));
        }
        parse_diff(out.as_bytes()).unwrap()
    }

    fn all() -> CountRules {
        CountRules::new(&["*"], &["*"], &["*"])
    }

    /// `(added, removed)` words and characters of `old` → `new`.
    fn counts(old: &[&str], new: &[&str]) -> ((u32, u32), (u32, u32)) {
        let c = all().counts(Path::new("a.md"), &diff_of("a.md", old, new));
        let (w, ch) = (c.words.unwrap(), c.chars.unwrap());
        assert!(!w.estimate && !ch.estimate);
        ((w.added, w.removed), (ch.added, ch.removed))
    }

    #[test]
    fn counts_what_changed_in_prose() {
        // One word in a long line: +1 −1, not the line.
        let (words, chars) = counts(
            &["The quick brown fox jumps over the lazy dog."],
            &["The quick red fox jumps over the lazy dog."],
        );
        assert_eq!(words, (1, 1));
        assert_eq!(chars, (2, 4), "brown → red keeps its r");
        // A paragraph re-wrapped around nothing: only the line breaks moved.
        let (words, chars) = counts(
            &["one two three", "four five"],
            &["one two", "three four five"],
        );
        assert_eq!(words, (0, 0));
        assert_eq!(chars, (2, 2));
        // Edits at both ends of a line count alone, not the middle.
        let (words, _) = counts(&["alpha beta gamma delta"], &["ALPHA beta gamma DELTA"]);
        assert_eq!(words, (2, 2));
        // Any script; punctuation alone is no word.
        let (words, chars) = counts(&["こんにちは 世界"], &["こんにちは 地球!"]);
        assert_eq!(words, (1, 1));
        assert_eq!(chars, (3, 2));
        let (words, _) = counts(&["don't stop"], &["do not stop"]);
        assert_eq!(words, (2, 2), "don and t, then do and not");
        // Added and removed lines count whole, line breaks included.
        let (words, chars) = counts(&[], &["new line here"]);
        assert_eq!(words, (3, 0));
        assert_eq!(chars, (14, 0));
    }

    #[test]
    fn huge_blocks_are_estimated() {
        let old: Vec<String> = (0..4000).map(|i| format!("old{i} words")).collect();
        let new: Vec<String> = (0..4000).map(|i| format!("new{i} words")).collect();
        let (old, new): (Vec<&str>, Vec<&str>) = (
            old.iter().map(String::as_str).collect(),
            new.iter().map(String::as_str).collect(),
        );
        let c = all().counts(Path::new("a.txt"), &diff_of("a.txt", &old, &new));
        let words = c.words.unwrap();
        assert!(words.estimate && c.chars.unwrap().estimate);
        // Everything between the common start and end: the last "words".
        assert_eq!((words.added, words.removed), (7999, 7999));
    }

    #[test]
    fn the_lists_pick_the_counts() {
        let rules = CountRules::default();
        let md = diff_of("docs/a.md", &["a b"], &["a c"]);
        let c = rules.counts(Path::new("docs/a.md"), &md);
        assert!(c.lines && c.chars.is_none());
        assert_eq!(c.words.map(|w| (w.added, w.removed)), Some((1, 1)));
        let rs = rules.counts(Path::new("src/a.rs"), &md);
        assert_eq!(rs, TextCounts::default());
        // Negations and folders, as in Folded files.
        let rules = CountRules::new(&["*", "!*.lock"], &["docs/"], &["*.txt", "!notes.txt"]);
        assert!(!rules.counts_lines(Path::new("Cargo.lock")));
        let c = rules.counts(Path::new("docs/a.md"), &md);
        assert!(c.words.is_some() && c.chars.is_none());
        assert!(rules.counts(Path::new("a.txt"), &md).chars.is_some());
        assert!(rules.counts(Path::new("notes.txt"), &md).chars.is_none());
        // Binary diffs count no words.
        let binary = parse_diff(
            b"diff --git a/docs/x.md b/docs/x.md\nBinary files a/docs/x.md and b/docs/x.md differ\n",
        )
        .unwrap();
        assert!(rules
            .counts(Path::new("docs/x.md"), &binary)
            .words
            .is_none());
    }
}
