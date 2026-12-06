//! Moved code: runs of removed lines that come back as added lines
//! elsewhere in the same file's diff, the same apart from their indentation
//! (as `git diff --color-moved --color-moved-ws=allow-indentation-change`
//! finds them). The diff view tints both ends and links them.

use std::collections::{HashMap, HashSet};

use super::{LineEntry, LineKind};

/// Lines a run needs to count as moved.
pub const MIN_LINES: usize = 3;

/// Letters and digits a run needs (git's floor), so runs of braces and
/// blank lines don't count.
pub const MIN_ALNUM: usize = 20;

/// Lines of one key past which no run starts there (blank lines, lone
/// braces): such lines still join runs that reach them from a neighbour.
const MAX_STARTS: usize = 64;

/// One end of a move: `count` lines from diff line `first`, all removed or
/// all added. Its k-th line is the k-th line of run `other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovedRun {
    pub first: usize,
    pub count: usize,
    /// The run at the other end, by index in [`super::FileDiff::moved_runs`].
    pub other: usize,
}

/// Finds the moved runs among `lines` (whose text is in `text`): pairs of
/// runs, one removed and one added, at least [`MIN_LINES`] lines and
/// [`MIN_ALNUM`] letters and digits long, in different change blocks, with
/// no blank line at either end. The longest are taken first and each line
/// joins one run at most. Runs come
/// in pairs: `2k` is a removed end, `2k + 1` its added end.
pub(super) fn find(lines: &[LineEntry], text: &[u8]) -> Vec<MovedRun> {
    let key = |i: usize| {
        let e = &lines[i];
        normalized(text.get(e.start..e.end).unwrap_or_default())
    };
    let removed: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].kind == LineKind::Removed)
        .collect();
    let added: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].kind == LineKind::Added)
        .collect();
    if removed.len() < MIN_LINES || added.len() < MIN_LINES {
        return Vec::new();
    }
    let blocks = change_blocks(lines);
    let removed_keys: Vec<&[u8]> = removed.iter().map(|&i| key(i)).collect();
    let added_keys: Vec<&[u8]> = added.iter().map(|&i| key(i)).collect();
    let mut by_key: HashMap<&[u8], Vec<usize>> = HashMap::new();
    for (j, k) in added_keys.iter().enumerate() {
        by_key.entry(k).or_default().push(j);
    }
    // Whether removed[i] and added[j] can sit at the same place of a run:
    // same key, and both exist.
    let same = |i: usize, j: usize| {
        i < removed.len() && j < added.len() && removed_keys[i] == added_keys[j]
    };
    // Whether removed[i + 1] / added[j + 1] follow removed[i] / added[j]
    // in the diff (one run of lines of their kind).
    let follows = |i: usize, j: usize| {
        i + 1 < removed.len()
            && j + 1 < added.len()
            && removed[i + 1] == removed[i] + 1
            && added[j + 1] == added[j] + 1
    };
    let mut starts: HashSet<(usize, usize)> = HashSet::new();
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new();
    for (i, k) in removed_keys.iter().enumerate() {
        let Some(matches) = by_key.get(k) else {
            continue;
        };
        if matches.len() > MAX_STARTS {
            continue;
        }
        for &j in matches {
            // A pair that continues the one before it is inside a run found
            // from there, unless that one could not start runs.
            let (mut i0, mut j0) = (i, j);
            if i0 > 0 && j0 > 0 && follows(i0 - 1, j0 - 1) && same(i0 - 1, j0 - 1) {
                let before = by_key.get(removed_keys[i0 - 1]).map_or(0, Vec::len);
                if before <= MAX_STARTS {
                    continue;
                }
                while i0 > 0 && j0 > 0 && follows(i0 - 1, j0 - 1) && same(i0 - 1, j0 - 1) {
                    i0 -= 1;
                    j0 -= 1;
                }
            }
            if !starts.insert((i0, j0)) {
                continue;
            }
            let mut len = 1;
            while follows(i0 + len - 1, j0 + len - 1) && same(i0 + len, j0 + len) {
                len += 1;
            }
            if len >= MIN_LINES {
                candidates.push((len, i0, j0));
            }
        }
    }
    // Longest first; ties top down, so the result does not depend on the
    // hash map's order.
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut used_removed = vec![false; removed.len()];
    let mut used_added = vec![false; added.len()];
    let mut runs = Vec::new();
    for (len, i0, j0) in candidates {
        let mut k = 0;
        while k < len {
            // A stretch of the candidate whose lines are all still free, on
            // both sides, in different change blocks.
            let free = |k: usize| {
                !used_removed[i0 + k]
                    && !used_added[j0 + k]
                    && blocks[removed[i0 + k]] != blocks[added[j0 + k]]
            };
            if !free(k) {
                k += 1;
                continue;
            }
            let mut from = k;
            while k < len && free(k) {
                k += 1;
            }
            // Blank lines at a run's ends stay plain changes.
            let mut to = k;
            while from < to && removed_keys[i0 + from].is_empty() {
                from += 1;
            }
            while to > from && removed_keys[i0 + to - 1].is_empty() {
                to -= 1;
            }
            let count = to - from;
            let alnum: usize = (from..to)
                .map(|m| {
                    removed_keys[i0 + m]
                        .iter()
                        .filter(|b| b.is_ascii_alphanumeric() || **b >= 0x80)
                        .count()
                })
                .sum();
            if count < MIN_LINES || alnum < MIN_ALNUM {
                continue;
            }
            for m in from..to {
                used_removed[i0 + m] = true;
                used_added[j0 + m] = true;
            }
            let index = runs.len();
            runs.push(MovedRun {
                first: removed[i0 + from],
                count,
                other: index + 1,
            });
            runs.push(MovedRun {
                first: added[j0 + from],
                count,
                other: index,
            });
        }
    }
    runs
}

/// A line without its leading and trailing whitespace (and `\r`).
fn normalized(line: &[u8]) -> &[u8] {
    let start = line
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(line.len());
    let end = line
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |p| p + 1);
    &line[start..end.max(start)]
}

/// Per line, the change block it belongs to: runs of removed and added
/// lines between context lines and hunk headers.
fn change_blocks(lines: &[LineEntry]) -> Vec<u32> {
    let mut block = 0u32;
    let mut in_block = false;
    lines
        .iter()
        .map(|e| {
            let changed = matches!(e.kind, LineKind::Removed | LineKind::Added);
            if changed && !in_block {
                block += 1;
            }
            in_block = changed;
            block
        })
        .collect()
}

/// The leading whitespace of a line, as bytes.
pub(super) fn indent(line: &[u8]) -> &[u8] {
    let end = line
        .iter()
        .position(|b| *b != b' ' && *b != b'\t')
        .unwrap_or(line.len());
    &line[..end]
}

#[cfg(test)]
mod tests {
    use super::super::{parse_diff, FileDiff};

    /// The diff of one hunk from its `+`/`-`/` ` lines, header counted.
    fn diff_of(body: &str) -> FileDiff {
        let old = body.lines().filter(|l| !l.starts_with('+')).count();
        let new = body.lines().filter(|l| !l.starts_with('-')).count();
        let text = format!(
            "diff --git a/f b/f
--- a/f
+++ b/f
@@ -1,{old} +1,{new} @@
{body}"
        );
        parse_diff(text.as_bytes()).unwrap()
    }

    /// Each run as `(first line's text, count, its other end's first text)`.
    fn runs(diff: &FileDiff) -> Vec<(String, usize, String)> {
        let text = |i: usize| String::from_utf8_lossy(diff.line(i).unwrap().text).into_owned();
        diff.moved_runs()
            .iter()
            .map(|r| {
                let other = diff.moved_runs()[r.other];
                (text(r.first), r.count, text(other.first))
            })
            .collect()
    }

    // `header` moved from above `render` to below it.
    const MOVED: &str = " impl Parser {
-    fn header(&self) -> Header {
-        let line = self.next_line();
-        Header::parse(line)
-    }
     fn render(&self) {
         draw(self.body());
     }
+    fn header(&self) -> Header {
+        let line = self.next_line();
+        Header::parse(line)
+    }
 }
";

    #[test]
    fn finds_a_moved_function() {
        let diff = diff_of(MOVED);
        let fn_line = "    fn header(&self) -> Header {".to_owned();
        assert_eq!(
            runs(&diff),
            vec![
                (fn_line.clone(), 4, fn_line.clone()),
                (fn_line.clone(), 4, fn_line)
            ]
        );
        // Line 2 (removed `fn header`) and line 9 (added) are the two ends.
        assert_eq!(diff.moved_counterpart(2), Some(9));
        assert_eq!(diff.moved_counterpart(10), Some(3));
        assert_eq!(diff.moved_run(6), None);
        // Moved lines pair with nothing for changed words.
        assert_eq!(diff.partner(2), None);
        assert_eq!(diff.moved_indent(2), None);
    }

    #[test]
    fn a_reindented_move_marks_its_indentation() {
        let diff = diff_of(
            "-def header(line):
-    parts = line.split(':')
-    return parts[0].strip()
 class Parser:
     def body(self):
         return self.text
+    def header(line):
+        parts = line.split(':')
+        return parts[0].strip()
",
        );
        assert_eq!(diff.moved_runs().len(), 2);
        // Removed `def header` has no indentation; its added end has four.
        assert_eq!(diff.moved_indent(1), None);
        assert_eq!(diff.moved_indent(7), Some((0, 4)));
        assert_eq!(diff.moved_indent(2), Some((0, 4)));
        assert_eq!(diff.moved_indent(8), Some((0, 8)));
    }

    #[test]
    fn an_edit_inside_splits_the_move() {
        let diff = diff_of(
            "-alpha line one
-beta line two
-gamma line three
-delta line four
-epsilon line five
-zeta line six
-eta line seven
 middle
+alpha line one
+beta line two
+gamma line three
+DELTA changed
+epsilon line five
+zeta line six
+eta line seven
",
        );
        let firsts: Vec<String> = runs(&diff)
            .into_iter()
            .map(|(t, n, _)| format!("{t}/{n}"))
            .collect();
        assert_eq!(
            firsts,
            [
                "alpha line one/3",
                "alpha line one/3",
                "epsilon line five/3",
                "epsilon line five/3"
            ]
        );
        // The edited line stays a plain change (its added line is in
        // another change block, so nothing pairs with it).
        assert_eq!(diff.moved_run(4), None);
        assert_eq!(diff.moved_run(12), None);
    }

    #[test]
    fn blank_lines_at_the_ends_stay_plain() {
        let diff = diff_of(
            "-first moved line here
-second moved line here
-third moved line here
-
 middle
+
+first moved line here
+second moved line here
+third moved line here
",
        );
        let r = runs(&diff);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].1, 3);
        assert_eq!(diff.moved_run(4), None);
        assert_eq!(diff.moved_run(6), None);
    }

    #[test]
    fn short_and_punctuation_runs_are_not_moves() {
        let diff = diff_of(
            "-  }
-}
-
-x = 1;
-y = 2;
 keep();
+}
+  }
+
+x = 1;
+y = 2;
",
        );
        // `}` `}` `` has no letters; `x = 1; y = 2;` is two lines.
        assert!(diff.moved_runs().is_empty());
    }

    #[test]
    fn a_reindent_in_place_is_not_a_move() {
        let diff = diff_of(
            "-call_first_function()
-call_second_function()
-call_third_function()
+if ready:
+    call_first_function()
+    call_second_function()
+    call_third_function()
",
        );
        assert!(diff.moved_runs().is_empty());
        assert_eq!(diff.partner(1), Some(4));
    }

    #[test]
    fn duplicates_take_the_longest_match_first() {
        // The three-line block was removed once and added twice; the
        // four-line removal matches only its own copy.
        let diff = diff_of(
            "-shared first line
-shared second line
-shared third line
-shared fourth line
 a
+shared first line
+shared second line
+shared third line
 b
+shared first line
+shared second line
+shared third line
+shared fourth line
 c
",
        );
        let r = runs(&diff);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].1, 4);
        // The removed end pairs with the second (four-line) copy.
        assert_eq!(diff.moved_counterpart(1), Some(10));
        assert_eq!(diff.moved_run(6), None);
    }

    #[test]
    fn many_moved_lines_stay_fast() {
        let mut out = String::new();
        // 2000 moved lines and 2000 lines of only braces on each side.
        let removed: Vec<String> = (0..2000)
            .flat_map(|i| [format!("    line number {i} of the block"), "}".to_owned()])
            .collect();
        out.push_str(&format!(
            "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,{} +1,{} @@\n",
            removed.len() + 1,
            removed.len() + 1
        ));
        for l in &removed {
            out.push_str(&format!("-{l}\n"));
        }
        out.push_str(" middle\n");
        for l in &removed {
            out.push_str(&format!("+{l}\n"));
        }
        let start = std::time::Instant::now();
        let diff = parse_diff(out.as_bytes()).unwrap();
        assert!(
            start.elapsed().as_millis() < 2000,
            "took {:?}",
            start.elapsed()
        );
        assert_eq!(diff.moved_runs().len(), 2);
        assert_eq!(diff.moved_runs()[0].count, 4000);
    }
}
