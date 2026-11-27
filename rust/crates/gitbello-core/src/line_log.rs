//! The history of a range of lines: the commits that changed some lines of
//! a file, each with what it did to them (`git log -L <a>,<b>:<path>`).
//!
//! git carries the range back through every commit's diff itself, shifting
//! it when lines are added or removed around it and following the file
//! through renames, so the range is given once, in the start commit's
//! version of the file. The git read is
//! [`crate::backend::GitBackend::line_log`]; this module holds the model,
//! the parsing of the stream and [`map_range`], which carries a range
//! through a diff the same way (a working-copy selection back to HEAD's
//! lines, an old HEAD's range on to a new HEAD's).
//!
//! A record is `\x1e` + the commit's fields (as the path log prints them,
//! [`crate::path_log`]) + NUL, then a newline and the commit's patch limited
//! to the range: `diff --git`, `--- a/<old>` (`/dev/null` when the commit
//! added the lines), `+++ b/<new>`, and the hunks. Records are cut where
//! the mark follows a newline or a NUL: a subject holds no newline and
//! every line of a patch starts with its own prefix, so neither can hold
//! one there.

use std::path::{Path, PathBuf};

use crate::blame::unquote_path;
use crate::diff::{parse_diff, FileDiff, LineKind};
use crate::path_log::{PathCommit, PathFile, FORMAT, RECORD_MARK};
use crate::repo::{Change, ParseError};

const WHAT: &str = "line log";

/// `git log` arguments before the start revision and the `-L` argument.
/// `-L` takes no other diff format than the patch; the prefixes are given
/// so `diff.noprefix` and `diff.mnemonicPrefix` can't change the headers.
pub const LINE_LOG_ARGS: &[&str] = &[
    "log",
    "-z",
    "--no-abbrev",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--no-show-signature",
    "--encoding=UTF-8",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    FORMAT,
];

/// Lines `start` to `end` of a file, numbered from 1, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
}

impl LineRange {
    /// The lines between `a` and `b` (in either order); `None` when one is 0.
    pub fn new(a: u32, b: u32) -> Option<Self> {
        (a > 0 && b > 0).then(|| Self {
            start: a.min(b),
            end: a.max(b),
        })
    }

    pub fn line_count(self) -> u32 {
        self.end - self.start + 1
    }

    pub fn contains(self, line: u32) -> bool {
        (self.start..=self.end).contains(&line)
    }

    /// `-L` as git takes it for `path`.
    pub fn log_arg(self, path: &Path) -> String {
        let path = path.to_string_lossy().replace('\\', "/");
        format!("-L{},{}:{path}", self.start, self.end)
    }

    /// The smallest range holding every line of `lines`.
    fn spanning(lines: impl IntoIterator<Item = u32>) -> Option<Self> {
        lines.into_iter().fold(None, |range: Option<Self>, line| {
            Some(match range {
                Some(r) => Self {
                    start: r.start.min(line),
                    end: r.end.max(line),
                },
                None => Self {
                    start: line,
                    end: line,
                },
            })
        })
    }
}

/// A commit that changed some of the lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineCommit {
    /// The commit, with one file: what it did to the file (its change, its
    /// name after the commit, the name before a rename, and the lines it
    /// added and removed in the range).
    pub commit: PathCommit,
    /// Where the lines are in this commit's version of the file; `None`
    /// when the commit deleted them all.
    pub range: Option<LineRange>,
    /// Where they were in its parent's; `None` when the commit added them.
    pub parent_range: Option<LineRange>,
    /// The commit's patch limited to the lines, as git prints it (a
    /// [`parse_diff`] input).
    pub patch: Vec<u8>,
}

/// A merge that changed the lines against every parent (it resolved a
/// conflict in them, or edited them while merging): git lists it without a
/// patch, so it has no file and no ranges until its first-parent diff is
/// read.
impl LineCommit {
    pub fn is_unread_merge(&self) -> bool {
        self.commit.parents.len() > 1 && self.patch.is_empty()
    }
}

impl LineCommit {
    /// Parses one record, with or without its leading mark.
    pub fn parse(record: &[u8]) -> Result<Self, ParseError> {
        let record = record.strip_prefix(&[RECORD_MARK]).unwrap_or(record);
        let Some(end) = record.iter().position(|&b| b == 0) else {
            return Err(ParseError::new(WHAT, "commit record without a patch"));
        };
        let mut commit = PathCommit::parse_fields(&record[..end])?;
        let rest = &record[end + 1..];
        let start = rest.iter().position(|&b| b != b'\n').unwrap_or(rest.len());
        let patch = rest[start..].to_vec();
        if patch.is_empty() && commit.parents.len() > 1 {
            return Ok(Self {
                commit,
                range: None,
                parent_range: None,
                patch,
            });
        }
        let diff = parse_diff(&patch).map_err(|err| ParseError::new(WHAT, err.detail))?;
        let (old, new) = patch_paths(&patch);
        let Some(path) = new.clone().or_else(|| old.clone()) else {
            return Err(ParseError::new(
                WHAT,
                format!("patch of {} names no file", commit.oid),
            ));
        };
        let change = match (&old, &new) {
            (None, _) => Change::Added,
            (_, None) => Change::Deleted,
            (Some(old), Some(new)) if old != new => Change::Renamed,
            _ => Change::Modified,
        };
        commit.files = vec![PathFile {
            change,
            path,
            original_path: if change == Change::Renamed { old } else { None },
            stats: Some((diff.additions, diff.deletions)),
        }];
        Ok(Self {
            commit,
            range: hunk_span(&diff, Side::New),
            parent_range: hunk_span(&diff, Side::Old),
            patch,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Old,
    New,
}

/// The lines the hunks cover on one side.
fn hunk_span(diff: &FileDiff, side: Side) -> Option<LineRange> {
    LineRange::spanning(diff.hunks.iter().flat_map(|h| {
        let (start, count) = match side {
            Side::Old => (h.old_start, h.old_count),
            Side::New => (h.new_start, h.new_count),
        };
        (count > 0)
            .then(|| [start, start + count - 1])
            .into_iter()
            .flatten()
    }))
}

/// The old and new names in a patch's `---` and `+++` lines (`None` for
/// `/dev/null`).
fn patch_paths(patch: &[u8]) -> (Option<PathBuf>, Option<PathBuf>) {
    let mut old = None;
    let mut new = None;
    for line in patch.split(|&b| b == b'\n') {
        if line.starts_with(b"@@") {
            break;
        }
        if let Some(name) = line.strip_prefix(b"--- ") {
            old = side_path(name, "a");
        } else if let Some(name) = line.strip_prefix(b"+++ ") {
            new = side_path(name, "b");
        }
    }
    (old, new)
}

/// A `---`/`+++` name: C-quoted when it holds a quote, a backslash or a
/// control character, followed by a tab when it holds a space.
fn side_path(name: &[u8], prefix: &str) -> Option<PathBuf> {
    let name = name.strip_suffix(b"\r").unwrap_or(name);
    let name = name.strip_suffix(b"\t").unwrap_or(name);
    if name == b"/dev/null" {
        return None;
    }
    let path = unquote_path(name);
    Some(
        path.strip_prefix(prefix)
            .map_or(path.clone(), Path::to_path_buf),
    )
}

/// Splits the stream into records, across arbitrary chunk boundaries.
#[derive(Debug, Default)]
pub struct LineLogSplitter {
    pending: Vec<u8>,
    /// Bytes of `pending` already searched for a boundary.
    scanned: usize,
}

impl LineLogSplitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `chunk` and hands every complete record to `sink`.
    pub fn feed<E>(
        &mut self,
        chunk: &[u8],
        mut sink: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.pending.extend_from_slice(chunk);
        let mut start = 0;
        let mut at = self.scanned.max(1);
        while at < self.pending.len() {
            if self.pending[at] == RECORD_MARK && matches!(self.pending[at - 1], b'\n' | 0) {
                sink(&self.pending[start..at])?;
                start = at;
            }
            at += 1;
        }
        self.pending.drain(..start);
        self.scanned = self.pending.len();
        Ok(())
    }

    /// Hands over the last record, once the stream ended.
    pub fn finish<E>(self, mut sink: impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        if self.pending.iter().any(|&b| b != b'\n') {
            sink(&self.pending)?;
        }
        Ok(())
    }
}

/// Which way [`map_range`] carries a range through a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// From the diff's old side to its new side (an old HEAD's range to the
    /// new HEAD's).
    Forward,
    /// From the new side back to the old (a working-copy selection to
    /// HEAD's lines).
    Back,
}

/// Carries `range`, lines of one side of `diff`, to the other side, the
/// way `git log -L` follows lines through a commit: unchanged lines move
/// with what was added or removed above them, and lines that were replaced
/// become what replaced them. `None` when nothing of the range is on the
/// other side: its lines were all deleted (forward) or are all new (back).
pub fn map_range(diff: &FileDiff, range: LineRange, direction: Direction) -> Option<LineRange> {
    // `from` is the side the range is on, `to` the other.
    let (from_side, to_side) = match direction {
        Direction::Forward => (Side::Old, Side::New),
        Direction::Back => (Side::New, Side::Old),
    };
    let span = |h: &crate::diff::Hunk, side: Side| match side {
        Side::Old => (h.old_start, h.old_count),
        Side::New => (h.new_start, h.new_count),
    };
    let mut lines: Vec<u32> = Vec::new();
    // Lines between hunks: `to = from + delta`, delta being what the hunks
    // above added minus what they removed.
    let mut delta: i64 = 0;
    let mut next_from: u32 = 1;
    let gap = |from_start: u32, from_end: u32, delta: i64, lines: &mut Vec<u32>| {
        let start = from_start.max(range.start);
        let end = from_end.min(range.end);
        if start <= end {
            for line in [start, end] {
                if let Ok(to) = u32::try_from(i64::from(line) + delta) {
                    lines.push(to);
                }
            }
        }
    };
    let line_count = diff.line_count();
    for (index, hunk) in diff.hunks.iter().enumerate() {
        let (from_start, from_count) = span(hunk, from_side);
        let (_, to_count) = span(hunk, to_side);
        // A hunk with no lines on this side sits after its start line.
        let first_inside = if from_count == 0 {
            from_start + 1
        } else {
            from_start
        };
        if first_inside > next_from {
            gap(next_from, first_inside - 1, delta, &mut lines);
        }
        let end = diff.hunks.get(index + 1).map_or(line_count, |h| h.line);
        walk_hunk(diff, hunk.line + 1, end, from_side, range, &mut lines);
        delta += i64::from(to_count) - i64::from(from_count);
        next_from = first_inside + from_count;
    }
    gap(next_from, u32::MAX, delta, &mut lines);
    LineRange::spanning(lines)
}

/// The other side's lines that `range` becomes inside one hunk (lines
/// `start..end` of `diff`): context lines in the range, and the lines of a
/// change that replaced some of the range's lines.
fn walk_hunk(
    diff: &FileDiff,
    start: usize,
    end: usize,
    from_side: Side,
    range: LineRange,
    lines: &mut Vec<u32>,
) {
    // The current run of changed lines: whether it took lines of the range,
    // and the other side's lines it holds.
    let mut took = false;
    let mut run: Vec<u32> = Vec::new();
    let flush = |took: &mut bool, run: &mut Vec<u32>, lines: &mut Vec<u32>| {
        if *took {
            lines.append(run);
        }
        run.clear();
        *took = false;
    };
    for line in diff.lines(start, end.saturating_sub(start)) {
        let (from, to) = match from_side {
            Side::Old => (line.old_line, line.new_line),
            Side::New => (line.new_line, line.old_line),
        };
        match (line.kind, from, to) {
            (LineKind::Context, Some(from), Some(to)) => {
                flush(&mut took, &mut run, lines);
                if range.contains(from) {
                    lines.push(to);
                }
            }
            (LineKind::Added | LineKind::Removed, Some(from), None) => {
                took |= range.contains(from);
            }
            (LineKind::Added | LineKind::Removed, None, Some(to)) => run.push(to),
            _ => {}
        }
    }
    flush(&mut took, &mut run, lines);
}

/// Context lines kept around each change by [`hunks_touching`], as git's.
const CONTEXT_LINES: usize = 3;

/// The changes of `diff` that touch lines `range` of its old side (an edit
/// of them, or lines added between two of them), each with up to three
/// lines of context: what the working copy does to a range of HEAD's
/// lines. Other changes in the same hunks are left out. Empty when none
/// touches them.
pub fn hunks_touching(diff: &FileDiff, range: LineRange) -> FileDiff {
    let mut patch: Vec<u8> = b"diff --git a/f b/f\n".to_vec();
    if let Some(mode) = diff
        .header
        .new_mode
        .as_deref()
        .filter(|_| diff.header.new_file)
    {
        patch.extend_from_slice(format!("new file mode {mode}\n").as_bytes());
    }
    patch.extend_from_slice(b"--- a/f\n+++ b/f\n");
    let line_count = diff.line_count();
    let mut kept_any = false;
    for (index, hunk) in diff.hunks.iter().enumerate() {
        let end = diff.hunks.get(index + 1).map_or(line_count, |h| h.line);
        // The hunk's lines after its header.
        let lines: Vec<_> = diff.lines(hunk.line + 1, end - hunk.line - 1).collect();
        let keep = touching_lines(&lines, hunk.old_start.saturating_sub(1), range);
        let (mut old_before, mut new_before) = (
            hunk.old_start.saturating_sub(1),
            hunk.new_start.saturating_sub(1),
        );
        let mut at = 0;
        while at < lines.len() {
            if !keep[at] {
                old_before = lines[at].old_line.unwrap_or(old_before);
                new_before = lines[at].new_line.unwrap_or(new_before);
                at += 1;
                continue;
            }
            let segment_end = (at..lines.len()).find(|&i| !keep[i]).unwrap_or(lines.len());
            let segment = &lines[at..segment_end];
            let old_count = segment.iter().filter(|l| l.old_line.is_some()).count();
            let new_count = segment.iter().filter(|l| l.new_line.is_some()).count();
            let old_start = segment
                .iter()
                .find_map(|l| l.old_line)
                .unwrap_or(old_before);
            let new_start = segment
                .iter()
                .find_map(|l| l.new_line)
                .unwrap_or(new_before);
            patch.extend_from_slice(
                format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@\n").as_bytes(),
            );
            for line in segment {
                let prefix: &[u8] = match line.kind {
                    LineKind::Context => b" ",
                    LineKind::Removed => b"-",
                    LineKind::Added => b"+",
                    LineKind::Hunk => continue,
                };
                patch.extend_from_slice(prefix);
                patch.extend_from_slice(line.text);
                patch.push(b'\n');
                if line.no_newline {
                    patch.extend_from_slice(b"\\ No newline at end of file\n");
                }
                old_before = line.old_line.unwrap_or(old_before);
                new_before = line.new_line.unwrap_or(new_before);
            }
            kept_any = true;
            at = segment_end;
        }
    }
    if !kept_any {
        return FileDiff::default();
    }
    parse_diff(&patch).unwrap_or_default()
}

/// Which of a hunk's lines (after its header) [`hunks_touching`] keeps:
/// the runs of changed lines that touch `range`, and up to
/// [`CONTEXT_LINES`] context lines on each side of them. `before` is the
/// old line before the hunk's first.
fn touching_lines(lines: &[crate::diff::DiffLine<'_>], before: u32, range: LineRange) -> Vec<bool> {
    let mut keep = vec![false; lines.len()];
    let mut after = before;
    let mut at = 0;
    while at < lines.len() {
        if lines[at].kind == LineKind::Context {
            after = lines[at].old_line.unwrap_or(after);
            at += 1;
            continue;
        }
        // A run of changed lines, following old line `run_after`.
        let run_after = after;
        let start = at;
        let mut removed_any = false;
        let mut touches = false;
        while at < lines.len() && lines[at].kind != LineKind::Context {
            if let (LineKind::Removed, Some(old)) = (lines[at].kind, lines[at].old_line) {
                removed_any = true;
                touches |= range.contains(old);
                after = old;
            }
            at += 1;
        }
        // Lines only added touch the range when they land inside it.
        touches |= !removed_any && range.start <= run_after && run_after < range.end;
        if !touches {
            continue;
        }
        keep[start..at].iter_mut().for_each(|k| *k = true);
        let context = |i: &usize| lines[*i].kind == LineKind::Context;
        for i in (0..start).rev().take_while(context).take(CONTEXT_LINES) {
            keep[i] = true;
        }
        for i in (at..lines.len()).take_while(context).take(CONTEXT_LINES) {
            keep[i] = true;
        }
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const C: &str = "cccccccccccccccccccccccccccccccccccccccc";

    fn record(oid: &str, parents: &str, subject: &str, patch: &str) -> Vec<u8> {
        let mut out = vec![RECORD_MARK];
        let fields = [
            oid,
            parents,
            "Ann",
            "ann@example.com",
            "1700000000",
            "",
            subject,
        ];
        out.extend_from_slice(fields.join("\x1f").as_bytes());
        out.push(0);
        out.push(b'\n');
        out.extend_from_slice(patch.as_bytes());
        out
    }

    const EDIT: &str = "diff --git a/src/login.rs b/src/login.rs\n\
        --- a/src/login.rs\n\
        +++ b/src/login.rs\n\
        @@ -40,3 +40,4 @@\n \
        fn login() {\n\
        -    auth()\n\
        +    retry(auth)\n\
        +    log()\n \
        }\n";

    const ADD: &str = "diff --git a/src/auth.rs b/src/auth.rs\n\
        --- /dev/null\n\
        +++ b/src/auth.rs\n\
        @@ -0,0 +3,3 @@\n\
        +fn login() {\n\
        +    auth()\n\
        +}\n";

    fn parse_all(stream: &[u8], chunk: usize) -> Vec<LineCommit> {
        let mut commits = Vec::new();
        let mut splitter = LineLogSplitter::new();
        let mut push = |record: &[u8]| {
            commits.push(LineCommit::parse(record)?);
            Ok::<(), ParseError>(())
        };
        for part in stream.chunks(chunk) {
            splitter.feed(part, &mut push).expect("feed");
        }
        splitter.finish(&mut push).expect("finish");
        commits
    }

    #[test]
    fn parses_an_edit_with_its_ranges_and_counts() {
        let commit = LineCommit::parse(&record(A, B, "Retry", EDIT)).expect("parse");
        assert_eq!(commit.commit.oid, A);
        assert_eq!(commit.commit.subject, "Retry");
        let file = &commit.commit.files[0];
        assert_eq!(file.change, Change::Modified);
        assert_eq!(file.path, PathBuf::from("src/login.rs"));
        assert_eq!(file.original_path, None);
        assert_eq!(file.stats, Some((2, 1)));
        assert_eq!(commit.range, LineRange::new(40, 43));
        assert_eq!(commit.parent_range, LineRange::new(40, 42));
        assert!(commit.patch.starts_with(b"diff --git"));
        assert_eq!(parse_diff(&commit.patch).expect("diff").additions, 2);
    }

    #[test]
    fn the_commit_that_added_the_lines_has_no_parent_range() {
        let commit = LineCommit::parse(&record(C, "", "Add auth", ADD)).expect("parse");
        assert_eq!(commit.commit.files[0].change, Change::Added);
        assert_eq!(commit.commit.files[0].path, PathBuf::from("src/auth.rs"));
        assert_eq!(commit.range, LineRange::new(3, 5));
        assert_eq!(commit.parent_range, None);
    }

    #[test]
    fn a_rename_names_both_files() {
        let patch = "diff --git a/old name.rs b/new.rs\n\
            --- a/old name.rs\t\n\
            +++ b/new.rs\n\
            @@ -2,1 +2,1 @@\n\
            -a\n\
            +b\n";
        let commit = LineCommit::parse(&record(A, B, "Move", patch)).expect("parse");
        let file = &commit.commit.files[0];
        assert_eq!(file.change, Change::Renamed);
        assert_eq!(file.path, PathBuf::from("new.rs"));
        assert_eq!(file.original_path, Some(PathBuf::from("old name.rs")));
    }

    #[test]
    fn quoted_names_are_unquoted() {
        let patch = "diff --git \"a/q\\\"x.rs\" \"b/q\\\"x.rs\"\n\
            --- \"a/q\\\"x.rs\"\n\
            +++ \"b/q\\\"x.rs\"\n\
            @@ -1 +1 @@\n\
            -a\n\
            +b\n";
        let commit = LineCommit::parse(&record(A, B, "Quote", patch)).expect("parse");
        assert_eq!(commit.commit.files[0].path, PathBuf::from("q\"x.rs"));
        assert_eq!(commit.commit.files[0].change, Change::Modified);
    }

    #[test]
    fn splits_records_across_any_chunk_boundary() {
        let mut stream = record(A, B, "Retry \u{1e} subject", EDIT);
        stream.extend(record(C, "", "Add auth", ADD));
        for chunk in [1, 2, 7, 64, 4096] {
            let commits = parse_all(&stream, chunk);
            let oids: Vec<&str> = commits.iter().map(|c| c.commit.oid.as_str()).collect();
            assert_eq!(oids, [A, C], "chunk {chunk}");
            assert_eq!(commits[0].commit.subject, "Retry \u{1e} subject");
        }
    }

    #[test]
    fn a_merge_without_a_patch_is_kept_unread() {
        let parents = format!("{B} {C}");
        let mut bytes = record(A, &parents, "Merge side", "");
        bytes.extend(record(B, C, "Retry", EDIT));
        let commits = parse_all(&bytes, 5);
        assert_eq!(commits.len(), 2);
        assert!(commits[0].is_unread_merge());
        assert!(commits[0].commit.files.is_empty());
        assert!(!commits[1].is_unread_merge());
        let single = LineCommit::parse(&record(A, B, "Empty", ""));
        assert!(single.is_err(), "a commit with one parent has a patch");
    }

    #[test]
    fn a_record_without_a_patch_is_an_error() {
        let mut bytes = vec![RECORD_MARK];
        bytes.extend_from_slice(A.as_bytes());
        assert!(LineCommit::parse(&bytes).is_err());
    }

    fn diff_of(patch: &str) -> FileDiff {
        parse_diff(patch.as_bytes()).expect("diff")
    }

    // Lines 1 to 10 numbered by their text: 3 and 4 replaced by three
    // lines, one added after 8.
    const CHANGES: &str = "diff --git a/f b/f\n\
        --- a/f\n\
        +++ b/f\n\
        @@ -2,5 +2,6 @@\n \
        2\n\
        -3\n\
        -4\n\
        +3a\n\
        +3b\n\
        +3c\n \
        5\n \
        6\n\
        @@ -8,2 +9,3 @@\n \
        8\n\
        +8a\n \
        9\n";

    fn map(range: (u32, u32), direction: Direction) -> Option<(u32, u32)> {
        map_range(
            &diff_of(CHANGES),
            LineRange::new(range.0, range.1)?,
            direction,
        )
        .map(|r| (r.start, r.end))
    }

    #[test]
    fn lines_above_every_change_stay() {
        assert_eq!(map((1, 1), Direction::Forward), Some((1, 1)));
    }

    #[test]
    fn lines_below_a_change_move_by_what_it_added() {
        // 6 → 7 (one more line above), 10 → 12 (two more).
        assert_eq!(map((6, 6), Direction::Forward), Some((7, 7)));
        assert_eq!(map((10, 10), Direction::Forward), Some((12, 12)));
        assert_eq!(map((12, 12), Direction::Back), Some((10, 10)));
    }

    #[test]
    fn replaced_lines_become_what_replaced_them() {
        assert_eq!(map((3, 4), Direction::Forward), Some((3, 5)));
        assert_eq!(map((4, 4), Direction::Forward), Some((3, 5)));
        assert_eq!(map((3, 5), Direction::Back), Some((3, 4)));
    }

    #[test]
    fn a_range_across_changes_spans_them() {
        assert_eq!(map((2, 9), Direction::Forward), Some((2, 11)));
        assert_eq!(map((1, 12), Direction::Back), Some((1, 10)));
    }

    #[test]
    fn lines_added_at_the_edge_stay_out() {
        // 8a was added after 8: a range ending at 8 doesn't take it.
        assert_eq!(map((7, 8), Direction::Forward), Some((8, 9)));
    }

    #[test]
    fn new_lines_only_have_nothing_behind_them() {
        assert_eq!(map((10, 10), Direction::Back), None);
    }

    #[test]
    fn deleted_lines_have_nothing_after_them() {
        let diff = diff_of("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -2,3 +2,1 @@\n 2\n-3\n-4\n");
        let range = LineRange::new(3, 4).expect("range");
        assert_eq!(map_range(&diff, range, Direction::Forward), None);
        let below = LineRange::new(6, 7).expect("range");
        assert_eq!(
            map_range(&diff, below, Direction::Forward),
            LineRange::new(4, 5)
        );
    }

    #[test]
    fn an_insertion_at_the_top_moves_everything() {
        let diff = diff_of("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -0,0 +1,2 @@\n+x\n+y\n");
        let range = LineRange::new(1, 3).expect("range");
        assert_eq!(
            map_range(&diff, range, Direction::Forward),
            LineRange::new(3, 5)
        );
        let back = LineRange::new(1, 4).expect("range");
        assert_eq!(
            map_range(&diff, back, Direction::Back),
            LineRange::new(1, 2)
        );
    }

    #[test]
    fn an_empty_diff_keeps_the_range() {
        let range = LineRange::new(5, 9).expect("range");
        assert_eq!(
            map_range(&FileDiff::default(), range, Direction::Back),
            Some(range)
        );
    }

    #[test]
    fn hunks_touching_keeps_the_edits_of_the_range() {
        let diff = diff_of(CHANGES);
        let first = hunks_touching(&diff, LineRange::new(3, 4).expect("range"));
        assert_eq!(first.hunks.len(), 1);
        assert_eq!((first.additions, first.deletions), (3, 2));
        assert_eq!(first.hunks[0].new_start, 2);
        // 8a was added between 8 and 9.
        let second = hunks_touching(&diff, LineRange::new(8, 9).expect("range"));
        assert_eq!((second.additions, second.deletions), (1, 0));
        assert_eq!(second.hunks[0].old_start, 8);
        // Context alone doesn't count, nor an insertion at the edge.
        assert!(hunks_touching(&diff, LineRange::new(5, 6).expect("range")).is_empty());
        assert!(hunks_touching(&diff, LineRange::new(9, 10).expect("range")).is_empty());
        let both = hunks_touching(&diff, LineRange::new(1, 10).expect("range"));
        assert_eq!(both.hunks.len(), 2);
    }

    #[test]
    fn log_arg_uses_forward_slashes() {
        let range = LineRange::new(9, 4).expect("range");
        assert_eq!(range.log_arg(Path::new("src\\a b.rs")), "-L4,9:src/a b.rs");
        assert_eq!(range.line_count(), 6);
        assert_eq!(LineRange::new(0, 3), None);
    }
}
