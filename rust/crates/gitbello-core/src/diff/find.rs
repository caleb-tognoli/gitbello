//! Find in file: the matches of a text in a diff or a blamed file, over the
//! whole file and not only the rows shown (docs/DIFF_VIEW.md § Find).
//!
//! Matches are found in the text as the view shows it ([`display_text`]:
//! tabs expanded, long lines cut), so their columns are the view's. A diff's
//! matches cover its lines and, once the old file is read, the unchanged
//! lines its collapsed gaps hide; they are listed in the order of the whole
//! file and placed in the rows shown with [`FindResults::locate`].

use std::cmp::Ordering;

use super::layout::{DiffLayout, Expansion, LayoutRow, Located, OldFile};
use super::minimap::StripMap;
use super::{display_text, FileDiff, LineKind};

/// Matches kept at most; past this the count says "more".
pub const MAX_MATCHES: usize = 100_000;

/// What to find: the text, and whether case and word ends matter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindQuery {
    text: String,
    match_case: bool,
    whole_word: bool,
    /// The text's characters, folded as lines are compared.
    folded: Vec<char>,
    /// Bytes every raw line with a match contains (`None`: no quick test).
    probe: Option<Vec<u8>>,
}

impl FindQuery {
    /// `None` for an empty text.
    pub fn new(text: &str, match_case: bool, whole_word: bool) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let folded: Vec<char> = text.chars().map(|c| fold(c, match_case)).collect();
        // Tabs show as spaces: a text with a space may match a tab, so it
        // has no quick test; nor has a non-ASCII text when case is ignored.
        let probe = if text.contains(' ') || (!match_case && !text.is_ascii()) {
            None
        } else if match_case {
            Some(text.as_bytes().to_vec())
        } else {
            Some(text.to_ascii_lowercase().into_bytes())
        };
        Some(Self {
            text: text.to_owned(),
            match_case,
            whole_word,
            folded,
            probe,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn match_case(&self) -> bool {
        self.match_case
    }

    pub fn whole_word(&self) -> bool {
        self.whole_word
    }

    /// The matches `[start, end)` in characters of `line` as shown, left to
    /// right, not overlapping.
    pub fn ranges(&self, line: &str) -> Vec<(u32, u32)> {
        let chars: Vec<char> = line.chars().map(|c| fold(c, self.match_case)).collect();
        let n = self.folded.len();
        let mut out = Vec::new();
        if n == 0 || chars.len() < n {
            return out;
        }
        let first_word = self.folded.first().is_some_and(|c| is_word(*c));
        let last_word = self.folded.last().is_some_and(|c| is_word(*c));
        let mut at = 0;
        while at + n <= chars.len() {
            let hit = chars[at..at + n] == self.folded[..]
                && !(self.whole_word
                    && ((first_word && at > 0 && is_word(chars[at - 1]))
                        || (last_word && chars.get(at + n).is_some_and(|c| is_word(*c)))));
            if hit {
                out.push((to_u32(at), to_u32(at + n)));
                at += n;
            } else {
                at += 1;
            }
        }
        out
    }

    /// The matches in raw line bytes, in columns of the line as shown.
    pub fn line_ranges(&self, raw: &[u8]) -> Vec<(u32, u32)> {
        if !self.might_match(raw) {
            return Vec::new();
        }
        self.ranges(&display_text(raw))
    }

    /// Whether `raw` can hold a match (false only when it surely cannot).
    fn might_match(&self, raw: &[u8]) -> bool {
        let Some(probe) = &self.probe else {
            return true;
        };
        if raw.len() < probe.len() {
            return false;
        }
        if self.match_case {
            raw.windows(probe.len()).any(|w| w == probe.as_slice())
        } else {
            raw.windows(probe.len())
                .any(|w| w.eq_ignore_ascii_case(probe))
        }
    }
}

fn fold(c: char, match_case: bool) -> char {
    if match_case {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Where a match's line is in the whole file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindAnchor {
    /// Line `n`: of a unified diff (an index into its lines) or of a
    /// blamed file.
    Line(usize),
    /// Side-by-side row `n` of a diff.
    Split(usize),
    /// An unchanged old line outside the hunks, by its number.
    Old(u32),
}

/// One match: its line, side (0 unified or left, 1 right) and columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindMatch {
    pub anchor: FindAnchor,
    pub side: u8,
    pub start: u32,
    pub end: u32,
}

/// A match placed in the rows shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// The row showing it, or the row opening the collapsed gap it is in.
    pub row: usize,
    /// The collapsed gap it is in, and how far into what the gap hides.
    pub gap: Option<(usize, u32)>,
}

impl Placed {
    /// Orders placed matches top down: a gap's lines sit at the row that
    /// opens it, before that row's own text.
    fn key(&self, side: u8, start: u32) -> (usize, u8, u32, u8, u32) {
        match self.gap {
            Some((_, offset)) => (self.row, 0, offset, 0, 0),
            None => (self.row, 1, 0, side, start),
        }
    }
}

/// The rows the matches are placed in: a diff's layout, or a blamed file's
/// lines (a row each).
#[derive(Clone, Copy)]
pub enum FindRows<'a> {
    Diff { layout: &'a DiffLayout, split: bool },
    Lines,
}

impl FindRows<'_> {
    /// Lines collapsed gap `gap` hides.
    fn hidden(&self, gap: usize) -> u32 {
        match self {
            FindRows::Diff { layout, .. } => layout.hidden_lines(gap).unwrap_or(0),
            FindRows::Lines => 0,
        }
    }

    fn place(&self, anchor: FindAnchor) -> Option<Placed> {
        let row = |row| Placed { row, gap: None };
        match (self, anchor) {
            (FindRows::Lines, FindAnchor::Line(line)) => Some(row(line)),
            (
                FindRows::Diff { layout, split },
                FindAnchor::Line(index) | FindAnchor::Split(index),
            ) => layout.line_row(*split, index).map(row),
            (FindRows::Diff { layout, split }, FindAnchor::Old(old)) => {
                match layout.locate_old(*split, old) {
                    Located::Row(r) => Some(row(r)),
                    Located::Gap { gap, row, offset } => Some(Placed {
                        row,
                        gap: Some((gap, offset)),
                    }),
                    Located::Missing => None,
                }
            }
            _ => None,
        }
    }
}

/// The matches of a query in a file, in its order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindResults {
    matches: Vec<FindMatch>,
    /// Lines the rows do not show yet were not searched (the old file is
    /// still unread).
    partial: bool,
    /// More matches than [`MAX_MATCHES`].
    capped: bool,
}

impl FindResults {
    /// The matches of `query` in `diff`, its collapsed gaps included when
    /// `old` (the old file) is given; `split` lists them side by side.
    pub fn in_diff(diff: &FileDiff, old: Option<&OldFile>, split: bool, query: &FindQuery) -> Self {
        let mut whole = Expansion::default();
        whole.set_whole(true);
        let full = DiffLayout::build(diff, &whole, old);
        let mut out = Self {
            partial: old.is_none() && full.has_hidden(),
            ..Self::default()
        };
        let text_of = |index: usize| {
            diff.line(index)
                .filter(|l| l.kind != LineKind::Hunk)
                .map(|l| l.text)
        };
        for row in full.rows(split, 0, full.row_count(split)) {
            if out.capped {
                break;
            }
            match row {
                LayoutRow::Diff(index) if split => {
                    let (left, right) = diff.split_row(index).unwrap_or((None, None));
                    // An unchanged line shows on both sides: found once, on
                    // the right (the side typing edits).
                    if left != right {
                        if let Some(text) = left.and_then(text_of) {
                            out.push(FindAnchor::Split(index), 0, query.line_ranges(text));
                        }
                    }
                    if let Some(text) = right.and_then(text_of) {
                        out.push(FindAnchor::Split(index), 1, query.line_ranges(text));
                    }
                }
                LayoutRow::Diff(index) => {
                    if let Some(text) = text_of(index) {
                        out.push(FindAnchor::Line(index), 0, query.line_ranges(text));
                    }
                }
                LayoutRow::Hidden { old: number, .. } => {
                    if let Some(text) = old.and_then(|o| o.line(number)) {
                        let side = u8::from(split);
                        out.push(FindAnchor::Old(number), side, query.line_ranges(text));
                    }
                }
                LayoutRow::Header(_) | LayoutRow::End | LayoutRow::Marker(_) => {}
            }
        }
        out
    }

    /// The matches of `query` in `count` lines, `line(n)` giving each one's
    /// raw text (a blamed file).
    pub fn in_lines<'a>(count: usize, line: impl Fn(usize) -> &'a [u8], query: &FindQuery) -> Self {
        let mut out = Self::default();
        for index in 0..count {
            if out.capped {
                break;
            }
            out.push(FindAnchor::Line(index), 0, query.line_ranges(line(index)));
        }
        out
    }

    fn push(&mut self, anchor: FindAnchor, side: u8, ranges: Vec<(u32, u32)>) {
        for (start, end) in ranges {
            if self.matches.len() >= MAX_MATCHES {
                self.capped = true;
                return;
            }
            self.matches.push(FindMatch {
                anchor,
                side,
                start,
                end,
            });
        }
    }

    pub fn len(&self) -> usize {
        self.matches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&FindMatch> {
        self.matches.get(index)
    }

    /// Lines not shown yet were left out: the count may grow.
    pub fn is_partial(&self) -> bool {
        self.partial
    }

    pub fn is_capped(&self) -> bool {
        self.capped
    }

    /// Where match `index` is in `rows`.
    pub fn locate(&self, rows: FindRows<'_>, index: usize) -> Option<Placed> {
        rows.place(self.matches.get(index)?.anchor)
    }

    /// The first match at or after column `column` of `row`'s `side`
    /// (`forward`), or the last one before it, wrapping past either end.
    /// Without a column, from the row's start: the lines of a collapsed gap
    /// it opens included.
    pub fn nearest(
        &self,
        rows: FindRows<'_>,
        row: usize,
        side: u8,
        column: Option<u32>,
        forward: bool,
    ) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let target = column.map_or((row, 0, 0, 0, 0), |column| (row, 1, 0, side, column));
        let key = |m: &FindMatch| rows.place(m.anchor).map(|p| p.key(m.side, m.start));
        // Matches the rows cannot place (none, in practice) count as last.
        let before = |m: &FindMatch| key(m).is_some_and(|k| k.cmp(&target) == Ordering::Less);
        let at = self.matches.partition_point(before);
        if forward {
            Some(if at < self.matches.len() { at } else { 0 })
        } else {
            Some(at.checked_sub(1).unwrap_or(self.matches.len() - 1))
        }
    }

    /// Like [`Self::nearest`] without wrapping: `None` when no match comes
    /// after (`forward`) or before the point. Without a row, from before
    /// the first row (forward) or past the last (backward).
    pub fn nearest_within(
        &self,
        rows: FindRows<'_>,
        row: Option<usize>,
        side: u8,
        column: Option<u32>,
        forward: bool,
    ) -> Option<usize> {
        let Some(row) = row else {
            return match forward {
                true => (!self.matches.is_empty()).then_some(0),
                false => self.matches.len().checked_sub(1),
            };
        };
        let target = column.map_or((row, 0, 0, 0, 0), |column| (row, 1, 0, side, column));
        let key = |m: &FindMatch| rows.place(m.anchor).map(|p| p.key(m.side, m.start));
        let before = |m: &FindMatch| key(m).is_some_and(|k| k.cmp(&target) == Ordering::Less);
        let at = self.matches.partition_point(before);
        if forward {
            (at < self.matches.len()).then_some(at)
        } else {
            at.checked_sub(1)
        }
    }

    /// The matches in `buckets` equal slices of `strip` (the rows' strip),
    /// top down: 1 where a slice holds one. A match in a collapsed gap sits
    /// among the lines the gap takes on the strip.
    pub fn overview(&self, rows: FindRows<'_>, strip: &StripMap, buckets: usize) -> Vec<u8> {
        let mut out = vec![0; buckets];
        if buckets == 0 {
            return out;
        }
        for m in &self.matches {
            let Some(placed) = rows.place(m.anchor) else {
                continue;
            };
            let fraction = position(strip, &placed, rows);
            let bucket = ((fraction * buckets as f64) as usize).min(buckets - 1);
            out[bucket] = 1;
        }
        out
    }

    /// Where match `index` is on `strip`, `0..=1` (see [`Self::overview`]).
    pub fn strip_position(
        &self,
        rows: FindRows<'_>,
        strip: &StripMap,
        index: usize,
    ) -> Option<f64> {
        let placed = self.locate(rows, index)?;
        Some(position(strip, &placed, rows))
    }
}

fn position(strip: &StripMap, placed: &Placed, rows: FindRows<'_>) -> f64 {
    let total = strip.total();
    if total == 0 {
        return 0.0;
    }
    let units = match placed.gap {
        // The gap's lines take room just above the row that opens it.
        Some((gap, offset)) => {
            strip.units(placed.row as f64) - f64::from(rows.hidden(gap)) + f64::from(offset) + 0.5
        }
        None => strip.units(placed.row as f64) + 0.5,
    };
    (units / total as f64).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_diff;

    fn query(text: &str) -> FindQuery {
        FindQuery::new(text, false, false).unwrap()
    }

    #[test]
    fn an_empty_text_finds_nothing() {
        assert!(FindQuery::new("", false, false).is_none());
    }

    #[test]
    fn matches_ignore_case_unless_asked() {
        assert_eq!(query("ab").ranges("xAbyab"), [(1, 3), (4, 6)]);
        let exact = FindQuery::new("ab", true, false).unwrap();
        assert_eq!(exact.ranges("xAbyab"), [(4, 6)]);
    }

    #[test]
    fn a_byte_order_mark_is_not_a_column() {
        // Line 1 of a file saved with a BOM: columns count from after it.
        assert_eq!(
            query("using").line_ranges(b"\xEF\xBB\xBFusing x;"),
            [(0, 5)]
        );
    }

    #[test]
    fn matches_do_not_overlap() {
        assert_eq!(query("aa").ranges("aaaa"), [(0, 2), (2, 4)]);
    }

    #[test]
    fn whole_words_need_word_ends() {
        let word = FindQuery::new("name", false, true).unwrap();
        assert_eq!(
            word.ranges("name names rename name_x (name)"),
            [(0, 4), (26, 30)]
        );
        // A text ending in a non-word character needs no end after it.
        let call = FindQuery::new("f(", false, true).unwrap();
        assert_eq!(call.ranges("f(x) gf(y)"), [(0, 2)]);
    }

    #[test]
    fn columns_count_characters_as_shown() {
        // Non-ASCII before the match, and a tab shown as spaces.
        assert_eq!(query("café").line_ranges("ça café".as_bytes()), [(3, 7)]);
        assert_eq!(query("Ü").line_ranges("aüb".as_bytes()), [(1, 2)]);
        assert_eq!(query("x").line_ranges(b"\tx"), [(4, 5)]);
        // "a" then a tab to column 4.
        assert_eq!(query("a   b").line_ranges(b"a\tb"), [(0, 5)]);
    }

    #[test]
    fn a_long_line_is_searched_as_far_as_it_shows() {
        let mut line = "a".repeat(crate::diff::MAX_DISPLAY_CHARS + 10);
        line.push('z');
        assert!(query("z").line_ranges(line.as_bytes()).is_empty());
        assert_eq!(
            query("a").line_ranges(line.as_bytes()).len(),
            crate::diff::MAX_DISPLAY_CHARS
        );
    }

    /// Old file `l1`..`l40`; `l5` and `l30` changed.
    const DIFF: &[u8] = b"diff --git a/f b/f
index 1111111..2222222 100644
--- a/f
+++ b/f
@@ -2,7 +2,7 @@ fn top
 l2
 l3
 l4
-l5
+L5
 l6
 l7
 l8
@@ -27,7 +27,7 @@
 l27
 l28
 l29
-l30
+L30
 l31
 l32
 l33
";

    fn old() -> OldFile {
        let text: String = (1..=40).map(|n| format!("l{n}\n")).collect();
        OldFile::new("1111111", text.into_bytes())
    }

    fn anchors(results: &FindResults) -> Vec<FindAnchor> {
        results.matches.iter().map(|m| m.anchor).collect()
    }

    #[test]
    fn the_whole_file_is_searched_once_the_old_file_is_read() {
        let diff = parse_diff(DIFF).unwrap();
        // `l1` matches l1 and l10..l19; the hunk header (`fn top`) never.
        let shown = FindResults::in_diff(&diff, None, false, &query("l1"));
        assert!(shown.is_partial());
        assert!(shown.is_empty());
        let old = old();
        let all = FindResults::in_diff(&diff, Some(&old), false, &query("l1"));
        assert!(!all.is_partial());
        assert_eq!(all.len(), 11);
        assert_eq!(anchors(&all)[0], FindAnchor::Old(1));
        // `l3` is l3 (a diff line) then l30 (removed), L30 (added), l31..l33,
        // l39: whole-file order.
        let l3 = FindResults::in_diff(&diff, Some(&old), false, &query("l3"));
        let lines: Vec<FindAnchor> = anchors(&l3);
        assert_eq!(lines[0], FindAnchor::Line(2));
        assert_eq!(lines.len(), 1 + 2 + 3 + 6);
        assert_eq!(*lines.last().unwrap(), FindAnchor::Old(39));
    }

    #[test]
    fn side_by_side_an_unchanged_line_counts_once_on_the_right() {
        let diff = parse_diff(DIFF).unwrap();
        let old = old();
        let unified = FindResults::in_diff(&diff, Some(&old), false, &query("l"));
        let split = FindResults::in_diff(&diff, Some(&old), true, &query("l"));
        assert_eq!(unified.len(), split.len());
        let sides: Vec<u8> = split.matches.iter().map(|m| m.side).collect();
        // The removed l5 is the only match on the left.
        assert_eq!(sides.iter().filter(|s| **s == 0).count(), 2);
    }

    #[test]
    fn a_match_in_a_collapsed_gap_is_placed_at_the_row_opening_it() {
        let diff = parse_diff(DIFF).unwrap();
        let old = old();
        let layout = DiffLayout::build(&diff, &Expansion::default(), Some(&old));
        let rows = FindRows::Diff {
            layout: &layout,
            split: false,
        };
        let found = FindResults::in_diff(&diff, Some(&old), false, &query("l20"));
        assert_eq!(found.len(), 1);
        let placed = found.locate(rows, 0).unwrap();
        // l20 is 11 lines into the gap l9..l26, which the second header
        // (row 9 of the closed layout) opens.
        assert_eq!(
            placed,
            Placed {
                row: 9,
                gap: Some((1, 11))
            }
        );
        let (down, up) = layout.reveal(1, 11).unwrap();
        let mut expansion = Expansion::default();
        expansion.open_more(1, down, up);
        let opened = DiffLayout::build(&diff, &expansion, Some(&old));
        let rows = FindRows::Diff {
            layout: &opened,
            split: false,
        };
        let placed = found.locate(rows, 0).unwrap();
        assert!(placed.gap.is_none());
        assert!(matches!(
            opened.row(false, placed.row),
            Some(LayoutRow::Hidden { old: 20, .. })
        ));
    }

    #[test]
    fn nearest_steps_from_a_position_and_wraps() {
        let diff = parse_diff(DIFF).unwrap();
        let old = old();
        let layout = DiffLayout::build(&diff, &Expansion::default(), Some(&old));
        let rows = FindRows::Diff {
            layout: &layout,
            split: false,
        };
        // `l2` matches l2 (row 1), l20..l29 (gap before the second hunk,
        // l27..l29 are its context rows).
        let found = FindResults::in_diff(&diff, Some(&old), false, &query("l2"));
        assert_eq!(found.len(), 11);
        assert_eq!(found.nearest(rows, 0, 0, Some(0), true), Some(0));
        assert_eq!(found.nearest(rows, 1, 0, Some(1), true), Some(1));
        assert_eq!(found.nearest(rows, 1, 0, Some(0), false), Some(10));
        // From the second hunk's header row: its gap (l20..l26) first.
        // (row 9, as in `a_match_in_a_collapsed_gap_is_placed_at_the_row_opening_it`), not its
        // shown lines after it.
        assert_eq!(found.nearest(rows, 9, 0, None, true), Some(1));
        assert_eq!(found.nearest(rows, 9, 0, Some(0), true), Some(8));
        // After the last match: wraps to the first.
        assert_eq!(found.nearest(rows, 30, 0, Some(0), true), Some(0));
    }

    #[test]
    fn lines_are_searched_in_order() {
        let lines: [&[u8]; 3] = [b"one two", b"three", b"two two"];
        let found = FindResults::in_lines(3, |i| lines[i], &query("two"));
        assert_eq!(
            anchors(&found),
            [
                FindAnchor::Line(0),
                FindAnchor::Line(2),
                FindAnchor::Line(2)
            ]
        );
        assert_eq!(found.nearest(FindRows::Lines, 1, 0, None, true), Some(1));
    }

    #[test]
    fn matches_past_the_cap_are_left_out() {
        let line = vec![b'a'; 1000];
        let found = FindResults::in_lines(200, |_| &line, &query("a"));
        assert_eq!(found.len(), MAX_MATCHES);
        assert!(found.is_capped());
    }
}
