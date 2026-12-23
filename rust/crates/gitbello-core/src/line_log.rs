//! The history of a range of lines: the commits that changed some lines of
//! a file, each with what it did to them (`git log -L <a>,<b>:<path>`),
//! as Line history's panel lists them ([`read_line_history`]).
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
//! [`crate::path_log`], then the message's body) + NUL, then a newline and the commit's patch limited
//! to the range: `diff --git`, `--- a/<old>` (`/dev/null` when the commit
//! added the lines), `+++ b/<new>`, and the hunks. Records are cut where
//! the mark follows a newline or a NUL: a subject
//! holds no newline, every line of a patch starts with its own prefix, and a
//! body with such a line is not a message anyone writes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::backend::GitBackend;
use crate::blame::unquote_path;
use crate::blame_skips::{read_choices, BlameSkips};
use crate::diff::{parse_diff, DiffContent, DiffKind, DiffLine, DiffTarget, FileDiff, LineKind};
use crate::draft::xdiff;
use crate::files;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::highlight::detect;
use crate::highlight::hints::{Syntax, HINT_LINES};
use crate::highlight::lexer::LineState;
use crate::highlight::states::{DiffStates, LineStates};
use crate::path_log::{PathCommit, PathFile, FIELD_SEP, RECORD_MARK};
use crate::repo::{Change, ParseError};

const WHAT: &str = "line log";

/// `git log` arguments before the start revision and the `-L` argument.
/// `-L` takes no other diff format than the patch; the prefixes are given
/// so `diff.noprefix` and `diff.mnemonicPrefix` can't change the headers.
/// Merges are left out: git still follows the lines through them, and the
/// branch commit that changed the lines is listed instead.
pub const LINE_LOG_ARGS: &[&str] = &[
    "log",
    "-z",
    "--no-merges",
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

/// The path log's fields ([`crate::path_log`]), then the message's body.
const FORMAT: &str = "--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%(trailers:key=Co-authored-by,valueonly,unfold,separator=%x1d)%x1f%s%x1f%b";

/// Fields of a record before the body.
const COMMIT_FIELDS: usize = 7;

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
    /// Its message after the subject.
    pub body: String,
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
        let mut separators = record[..end]
            .iter()
            .enumerate()
            .filter(|(_, &b)| b == FIELD_SEP)
            .map(|(at, _)| at);
        let fields = separators.nth(COMMIT_FIELDS - 1).unwrap_or(end);
        let body = record.get(fields + 1..end).unwrap_or_default();
        let body = String::from_utf8_lossy(body).trim().to_owned();
        let mut commit = PathCommit::parse_fields(&record[..fields])?;
        let rest = &record[end + 1..];
        let start = rest.iter().position(|&b| b != b'\n').unwrap_or(rest.len());
        let patch = rest[start..].to_vec();
        if patch.is_empty() && commit.parents.len() > 1 {
            return Ok(Self {
                commit,
                body,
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
            body,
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

impl Side {
    /// The number `line` has on this side.
    fn number(self, line: &DiffLine<'_>) -> Option<u32> {
        match self {
            Self::Old => line.old_line,
            Self::New => line.new_line,
        }
    }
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

/// Diffs larger than this read as too large for the uncommitted row.
const UNCOMMITTED_DIFF_LIMIT: usize = 8 * 1024 * 1024;

/// The version of the file a Line history's lines are numbered in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LineSource {
    /// The working copy: an Uncommitted changes row when the lines have
    /// uncommitted edits, then the commits HEAD reaches.
    Working,
    /// The index (lines of a staged change): carried to the working copy's
    /// lines first, then as [`Self::Working`].
    Index,
    /// A commit's version, by full hash.
    Commit(String),
}

/// What Line history reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LineHistoryRequest {
    /// The file's name in the source's version, relative to the worktree
    /// root.
    pub path: PathBuf,
    pub source: LineSource,
    pub range: LineRange,
    /// The repository's common dir: the commits blame skips are left out
    /// ([`crate::blame_skips`]). `None` leaves none out.
    pub skips_from: Option<PathBuf>,
}

/// A change to the lines, ready to draw: the lines on both sides (the
/// unchanged ones too), how they are coloured and the state each starts in.
/// The states come from the lines alone, so a comment that opened above
/// them is not known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineDiff {
    pub diff: FileDiff,
    pub syntax: Syntax,
    pub states: DiffStates,
}

impl LineDiff {
    pub fn new(diff: FileDiff, path: &Path) -> Self {
        let hints: Vec<String> = diff
            .lines(0, diff.line_count())
            .filter(|l| l.kind != LineKind::Hunk)
            .take(HINT_LINES)
            .map(|l| String::from_utf8_lossy(l.text).into_owned())
            .collect();
        let syntax = Syntax::new(detect::by_name(path), &hints);
        let states = DiffStates {
            old: Some(Arc::new(side_states(&diff, Side::Old, &syntax))),
            new: Some(Arc::new(side_states(&diff, Side::New, &syntax))),
        };
        Self {
            diff,
            syntax,
            states,
        }
    }

    /// The diff line of the first row: a lone hunk's header says nothing
    /// the lines' numbers don't.
    fn first_line(&self) -> usize {
        usize::from(self.diff.hunks.len() == 1)
    }

    pub fn row_count(&self) -> usize {
        self.diff.line_count().saturating_sub(self.first_line())
    }

    /// The diff line row `row` shows.
    pub fn line_of_row(&self, row: usize) -> usize {
        row + self.first_line()
    }

    fn is_changed(&self, row: usize) -> bool {
        self.diff
            .line(self.line_of_row(row))
            .is_some_and(|l| matches!(l.kind, LineKind::Added | LineKind::Removed))
    }

    /// The first row of the next block of changes after row `from` (`None`:
    /// from the top), or before it, wrapping; `None` without changes.
    pub fn change_row(&self, from: Option<usize>, forward: bool) -> Option<usize> {
        let starts: Vec<usize> = (0..self.row_count())
            .filter(|&row| self.is_changed(row) && (row == 0 || !self.is_changed(row - 1)))
            .collect();
        let Some(from) = from else {
            return if forward {
                starts.first()
            } else {
                starts.last()
            }
            .copied();
        };
        let next = if forward {
            starts.iter().find(|&&s| s > from).or(starts.first())
        } else {
            let before = starts.iter().rev().find(|&&s| s < from);
            before.or(starts.last())
        };
        next.copied()
    }

    /// The lines as one side has them, with the first one's number.
    fn side(&self, side: Side) -> (u32, Vec<&[u8]>) {
        let mut first = 0;
        let mut lines = Vec::new();
        for line in self.diff.lines(0, self.diff.line_count()) {
            if let Some(number) = side.number(&line) {
                if lines.is_empty() {
                    first = number;
                }
                lines.push(line.text);
            }
        }
        (first, lines)
    }
}

/// The states of one side's lines, lexed from the first of them; the lines
/// of the file before it (and between hunks) start in the start state.
fn side_states(diff: &FileDiff, side: Side, syntax: &Syntax) -> LineStates {
    let mut out = LineStates::default();
    let mut state = LineState::default();
    for line in diff.lines(0, diff.line_count()) {
        let Some(number) = side.number(&line) else {
            continue;
        };
        let index = number.saturating_sub(1) as usize;
        if index != out.line_count() {
            state = LineState::default();
        }
        while out.line_count() < index {
            out.push(LineState::default());
        }
        out.push(state);
        state = syntax.next_state(line.text, state);
    }
    out
}

/// A row of Line history: a commit that changed the lines, or the
/// uncommitted changes to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEntry {
    /// The commit's full hash; empty for the uncommitted changes.
    pub oid: String,
    pub author: String,
    pub email: String,
    /// `Co-authored-by` identities (name, email), without the author.
    pub coauthors: Vec<(String, String)>,
    /// Author time, unix seconds (0 for the uncommitted changes).
    pub time: i64,
    pub subject: String,
    /// The message after the subject.
    pub body: String,
    /// The file's name in this version.
    pub path: PathBuf,
    /// Its name before, when the commit renamed it.
    pub original_path: Option<PathBuf>,
    /// What the commit did to the file.
    pub change: Change,
    /// Where the lines are in this version; `None` when it deleted them.
    pub lines: Option<LineRange>,
    /// The whole change to the lines.
    pub diff: Arc<LineDiff>,
}

impl LineEntry {
    pub fn is_uncommitted(&self) -> bool {
        self.oid.is_empty()
    }

    fn of_commit(line: LineCommit) -> Result<Self, ParseError> {
        let diff = parse_diff(&line.patch).map_err(|err| ParseError::new(WHAT, err.detail))?;
        let commit = line.commit;
        let file = commit.files.into_iter().next();
        let change = file.as_ref().map_or(Change::Modified, |f| f.change);
        let (path, original_path) = file.map(|f| (f.path, f.original_path)).unwrap_or_default();
        Ok(Self {
            oid: commit.oid,
            author: commit.author,
            email: commit.email,
            coauthors: commit.coauthors,
            time: commit.time,
            subject: commit.subject,
            body: line.body,
            diff: Arc::new(LineDiff::new(diff, &path)),
            path,
            original_path,
            change,
            lines: line.range,
        })
    }
}

/// The commits that changed some lines, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineHistory {
    pub entries: Vec<LineEntry>,
    /// Commits left out because blame skips them.
    pub skipped: usize,
    /// Where the lines are now in the version they were asked in (the
    /// working copy for the index); `None` when they are gone from it.
    pub range: Option<LineRange>,
    /// The working copy's file as it was read, to carry the lines to a
    /// later version of it ([`carry_range`]); `None` for a commit's lines.
    pub working: Option<Arc<Vec<u8>>>,
}

/// How the lines changed from `older`'s version to `newer`'s, the unchanged
/// ones included.
pub fn compare_entries(newer: &LineEntry, older: &LineEntry) -> LineDiff {
    let (old_start, old) = older.diff.side(Side::New);
    let (new_start, new) = newer.diff.side(Side::New);
    let mut rows = PatchRows::new(old_start.max(1), new_start.max(1));
    let mut at = 0;
    for change in line_changes(&old, &new) {
        for text in &new[at..change.new] {
            rows.push(LineKind::Context, text, false);
        }
        rows.push_change(&old, &new, &change);
        at = change.new + change.new_count;
    }
    for text in &new[at..] {
        rows.push(LineKind::Context, text, false);
    }
    LineDiff::new(rows.diff(), &newer.path)
}

/// Carries `range`, lines of `old`, to where they are in `new`, another
/// version of the file (an edit, a commit checked out); `None` when they
/// were all deleted.
pub fn carry_range(old: &[u8], new: &[u8], range: LineRange) -> Option<LineRange> {
    if old == new {
        return Some(range);
    }
    let (old, new) = (file_lines(old), file_lines(new));
    let mut rows = PatchRows::new(1, 1);
    for change in line_changes(&old, &new) {
        rows.jump(line_number(change.old), line_number(change.new));
        rows.push_change(&old, &new, &change);
    }
    map_range(&rows.diff(), range, Direction::Forward)
}

/// The changes between two lists of lines; a line whose ending alone
/// changed is the same line.
fn line_changes(old: &[&[u8]], new: &[&[u8]]) -> Vec<xdiff::Change> {
    let options = xdiff::Options {
        algorithm: xdiff::Algorithm::Histogram,
        ..xdiff::Options::default()
    };
    let plain = |lines: &[&'_ [u8]]| -> Vec<Vec<u8>> {
        lines.iter().map(|l| without_cr(l).to_vec()).collect()
    };
    let (old, new) = (plain(old), plain(new));
    let old: Vec<&[u8]> = old.iter().map(Vec::as_slice).collect();
    let new: Vec<&[u8]> = new.iter().map(Vec::as_slice).collect();
    xdiff::changes(&old, &new, &options)
}

fn without_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// The lines of `text`, without their `\n`.
fn file_lines(text: &[u8]) -> Vec<&[u8]> {
    let text = text.strip_suffix(b"\n").unwrap_or(text);
    if text.is_empty() {
        return Vec::new();
    }
    text.split(|&b| b == b'\n').collect()
}

fn line_number(index: usize) -> u32 {
    u32::try_from(index + 1).unwrap_or(u32::MAX)
}

/// Builds a patch line by line: each row knows the next line of both sides,
/// so a jump starts a hunk of its own.
struct PatchRows<'a> {
    /// The next line of each side.
    old: u32,
    new: u32,
    /// Finished hunks, then the one being built.
    out: Vec<u8>,
    hunk: Vec<(LineKind, &'a [u8], bool)>,
    hunk_at: (u32, u32),
}

impl<'a> PatchRows<'a> {
    fn new(old: u32, new: u32) -> Self {
        Self {
            old,
            new,
            out: Vec::new(),
            hunk: Vec::new(),
            hunk_at: (old, new),
        }
    }

    /// Moves to line `old` and `new`, ending the hunk unless it goes on there.
    fn jump(&mut self, old: u32, new: u32) {
        if (old, new) != (self.old, self.new) {
            self.end_hunk();
            (self.old, self.new) = (old, new);
        }
    }

    fn push(&mut self, kind: LineKind, text: &'a [u8], no_newline: bool) {
        if self.hunk.is_empty() {
            self.hunk_at = (self.old, self.new);
        }
        self.hunk.push((kind, text, no_newline));
        self.old += u32::from(kind != LineKind::Added);
        self.new += u32::from(kind != LineKind::Removed);
    }

    fn push_change(&mut self, old: &[&'a [u8]], new: &[&'a [u8]], change: &xdiff::Change) {
        for text in &old[change.old..change.old + change.old_count] {
            self.push(LineKind::Removed, text, false);
        }
        for text in &new[change.new..change.new + change.new_count] {
            self.push(LineKind::Added, text, false);
        }
    }

    fn end_hunk(&mut self) {
        if self.hunk.is_empty() {
            return;
        }
        let count = |other: LineKind| self.hunk.iter().filter(|(k, ..)| *k != other).count();
        let (old_count, new_count) = (count(LineKind::Added), count(LineKind::Removed));
        // A side without lines is named by the line before it.
        let start = |at: u32, count: usize| if count == 0 { at.saturating_sub(1) } else { at };
        let header = format!(
            "@@ -{},{old_count} +{},{new_count} @@\n",
            start(self.hunk_at.0, old_count),
            start(self.hunk_at.1, new_count),
        );
        self.out.extend_from_slice(header.as_bytes());
        for (kind, text, no_newline) in self.hunk.drain(..) {
            self.out.push(match kind {
                LineKind::Added => b'+',
                LineKind::Removed => b'-',
                _ => b' ',
            });
            self.out.extend_from_slice(text);
            self.out.push(b'\n');
            if no_newline {
                self.out
                    .extend_from_slice(b"\\ No newline at end of file\n");
            }
        }
    }

    fn diff(mut self) -> FileDiff {
        self.end_hunk();
        parse_diff(&self.out).unwrap_or_default()
    }
}

/// `diff` (HEAD → working copy) limited to lines `range` of the working
/// copy, as `git log -L` limits a commit's: the unchanged lines among them,
/// and the runs of changes that touch them, whole. A run touches them when
/// it adds a line inside the range, removes a line of `head_range` (HEAD's
/// lines the range came from), or only removes lines from between two of
/// its lines. `working` is the file, for the unchanged lines the diff leaves
/// out (without it, they are left out here too).
fn uncommitted_change<'a>(
    diff: &'a FileDiff,
    range: LineRange,
    head_range: Option<LineRange>,
    working: Option<&'a [u8]>,
) -> FileDiff {
    let file = working.map(file_lines).unwrap_or_default();
    let line_count = diff.line_count();
    // Lines git converted (`core.autocrlf`) have no `\r` in the diff.
    let keeps_cr = diff
        .lines(0, line_count)
        .any(|l| l.kind != LineKind::Hunk && l.text.ends_with(b"\r"));
    let mut rows = PatchRows::new(1, 1);
    // The next line of each side the walk has not passed.
    let (mut old_at, mut new_at) = (1u32, 1u32);
    // The unchanged lines the diff leaves out, `count` from there.
    let gap = |rows: &mut PatchRows<'a>, old_at: u32, new_at: u32, end: u32| {
        for new in new_at.max(range.start)..end.min(range.end.saturating_add(1)) {
            let Some(text) = file.get(new as usize - 1) else {
                break;
            };
            rows.jump(old_at + (new - new_at), new);
            let text = if keeps_cr { text } else { without_cr(text) };
            rows.push(LineKind::Context, text, false);
        }
    };
    for (index, hunk) in diff.hunks.iter().enumerate() {
        // A side without lines is named by the line before it.
        let first = |start: u32, count: u32| start + u32::from(count == 0);
        let new_start = first(hunk.new_start, hunk.new_count);
        gap(&mut rows, old_at, new_at, new_start);
        (old_at, new_at) = (first(hunk.old_start, hunk.old_count), new_start);
        let end = diff.hunks.get(index + 1).map_or(line_count, |h| h.line);
        let mut run: Vec<DiffLine<'_>> = Vec::new();
        for line in diff.lines(hunk.line + 1, end.saturating_sub(hunk.line + 1)) {
            if line.kind != LineKind::Context {
                run.push(line);
                continue;
            }
            take_run(
                &mut rows,
                &mut run,
                (&mut old_at, &mut new_at),
                range,
                head_range,
            );
            if range.contains(new_at) {
                rows.jump(old_at, new_at);
                rows.push(line.kind, line.text, line.no_newline);
            }
            old_at += 1;
            new_at += 1;
        }
        take_run(
            &mut rows,
            &mut run,
            (&mut old_at, &mut new_at),
            range,
            head_range,
        );
    }
    gap(&mut rows, old_at, new_at, u32::MAX);
    rows.diff()
}

/// Ends a run of changed lines that starts at line `at` of both sides:
/// adds it to `rows` when it touches the range ([`uncommitted_change`]).
fn take_run<'a>(
    rows: &mut PatchRows<'a>,
    run: &mut Vec<DiffLine<'a>>,
    (old_at, new_at): (&mut u32, &mut u32),
    range: LineRange,
    head_range: Option<LineRange>,
) {
    if run.is_empty() {
        return;
    }
    let inside = |line: &DiffLine<'_>| match line.kind {
        LineKind::Added => line.new_line.is_some_and(|n| range.contains(n)),
        _ => (line.old_line.zip(head_range)).is_some_and(|(n, r)| r.contains(n)),
    };
    let removed_only = run.iter().all(|l| l.kind == LineKind::Removed);
    let between = range.start < *new_at && *new_at <= range.end;
    let touches = run.iter().any(inside) || (removed_only && between);
    if touches {
        rows.jump(*old_at, *new_at);
    }
    for line in run.drain(..) {
        if touches {
            rows.push(line.kind, line.text, line.no_newline);
        }
        *old_at += u32::from(line.kind == LineKind::Removed);
        *new_at += u32::from(line.kind == LineKind::Added);
    }
}

/// The working copy's file (empty when it is gone), unless it is too large
/// to diff.
fn read_working(path: &Path) -> Option<Arc<Vec<u8>>> {
    let (bytes, longer) =
        files::read_limited(path, UNCOMMITTED_DIFF_LIMIT as u64).unwrap_or_default();
    (!longer).then(|| Arc::new(bytes))
}

/// Line history: the commits that changed lines `request.range` of the
/// file, newest first (merges and the commits blame skips left out),
/// after the uncommitted changes to them when the source is the working
/// copy or the index.
pub fn read_line_history(
    backend: &dyn GitBackend,
    toplevel: &Path,
    request: &LineHistoryRequest,
    cancel: &CancelToken,
) -> Result<LineHistory, GitError> {
    // Read before the diffs: an edit meanwhile is found by the next refresh,
    // which compares with what was read here.
    let working = match request.source {
        LineSource::Commit(_) => None,
        LineSource::Working | LineSource::Index => read_working(&toplevel.join(&request.path)),
    };
    read_from(backend, toplevel, request, working, cancel)
}

/// Reads `last`, the history [`read_line_history`] read for `request`,
/// again: the lines are carried to where edits, commits and checkouts moved
/// them in the working copy. Lines that are gone from it have no rows and
/// no range; keep `last` to find them once an undo brings them back.
pub fn reread_line_history(
    backend: &dyn GitBackend,
    toplevel: &Path,
    request: &LineHistoryRequest,
    last: &LineHistory,
    cancel: &CancelToken,
) -> Result<LineHistory, GitError> {
    let (LineSource::Working | LineSource::Index, Some(range)) = (&request.source, last.range)
    else {
        return read_line_history(backend, toplevel, request, cancel);
    };
    let working = read_working(&toplevel.join(&request.path));
    let range = match (&last.working, &working) {
        (Some(old), Some(new)) => carry_range(old, new, range),
        _ => Some(range),
    };
    let Some(range) = range else {
        return Ok(LineHistory {
            working,
            ..LineHistory::default()
        });
    };
    let request = LineHistoryRequest {
        source: LineSource::Working,
        range,
        ..request.clone()
    };
    read_from(backend, toplevel, &request, working, cancel)
}

fn read_from(
    backend: &dyn GitBackend,
    toplevel: &Path,
    request: &LineHistoryRequest,
    working: Option<Arc<Vec<u8>>>,
    cancel: &CancelToken,
) -> Result<LineHistory, GitError> {
    let target = |kind: DiffKind| DiffTarget {
        kind,
        path: request.path.clone(),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    };
    let mut history = LineHistory {
        working,
        ..LineHistory::default()
    };
    let (start, range) = match &request.source {
        LineSource::Commit(oid) => {
            history.range = Some(request.range);
            (oid.clone(), Some(request.range))
        }
        LineSource::Working | LineSource::Index => {
            let range = if request.source == LineSource::Index {
                let unstaged = backend.diff(
                    toplevel,
                    &target(DiffKind::Unstaged),
                    Some(UNCOMMITTED_DIFF_LIMIT),
                    cancel,
                )?;
                if unstaged.content == DiffContent::Text {
                    map_range(&unstaged, request.range, Direction::Forward)
                } else {
                    Some(request.range)
                }
            } else {
                Some(request.range)
            };
            // Staged lines the working copy deleted since have nothing
            // left to follow.
            let Some(range) = range else {
                return Ok(history);
            };
            history.range = Some(range);
            let head = backend.diff(
                toplevel,
                &target(DiffKind::Head),
                Some(UNCOMMITTED_DIFF_LIMIT),
                cancel,
            )?;
            if head.content == DiffContent::Text {
                let head_range = map_range(&head, range, Direction::Back);
                let working = history.working.as_deref().map(Vec::as_slice);
                let change = uncommitted_change(&head, range, head_range, working);
                if change.additions + change.deletions > 0 {
                    history.entries.push(LineEntry {
                        oid: String::new(),
                        author: String::new(),
                        email: String::new(),
                        coauthors: Vec::new(),
                        time: 0,
                        subject: String::new(),
                        body: String::new(),
                        path: request.path.clone(),
                        original_path: None,
                        change: if head.header.new_file {
                            Change::Added
                        } else {
                            Change::Modified
                        },
                        lines: Some(range),
                        diff: Arc::new(LineDiff::new(change, &request.path)),
                    });
                }
                // A file added since HEAD has no history behind it.
                let in_head = !head.header.new_file;
                ("HEAD".to_owned(), head_range.filter(|_| in_head))
            } else {
                ("HEAD".to_owned(), Some(range))
            }
        }
    };
    let Some(range) = range else {
        return Ok(history);
    };
    let skips = match &request.skips_from {
        Some(common_dir) => BlameSkips::new(
            backend.blame_ignore_revs(toplevel, cancel)?,
            &read_choices(common_dir)?,
        ),
        None => BlameSkips::default(),
    };
    let mut commits = Vec::new();
    backend.line_log(toplevel, &start, &request.path, range, cancel, &mut |c| {
        commits.push(c)
    })?;
    for commit in commits {
        if commit.is_unread_merge() {
            continue;
        }
        if skips.contains(&commit.commit.oid) {
            history.skipped += 1;
            continue;
        }
        let entry = LineEntry::of_commit(commit)
            .map_err(|err| GitError::new("log -L", GitErrorKind::UnexpectedOutput, err.detail))?;
        history.entries.push(entry);
    }
    Ok(history)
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
            "Why it retries.\n\nRefs: 3\n",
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
        assert_eq!(commit.body, "Why it retries.\n\nRefs: 3");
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

    fn rows(diff: &FileDiff) -> Vec<String> {
        diff.lines(0, diff.line_count())
            .map(|l| {
                let text = String::from_utf8_lossy(l.text);
                match l.kind {
                    LineKind::Added => format!("+{text}"),
                    LineKind::Removed => format!("-{text}"),
                    LineKind::Hunk => text.into_owned(),
                    _ => format!(" {text}"),
                }
            })
            .collect()
    }

    /// The working copy of [`CHANGES`].
    const WORKING: &[u8] = b"1\n2\n3a\n3b\n3c\n5\n6\n7\n8\n8a\n9\n10\n";

    fn uncommitted(patch: &str, range: (u32, u32), working: Option<&[u8]>) -> Vec<String> {
        let diff = diff_of(patch);
        let range = LineRange::new(range.0, range.1).expect("range");
        let head = map_range(&diff, range, Direction::Back);
        rows(&uncommitted_change(&diff, range, head, working))
    }

    #[test]
    fn the_uncommitted_change_keeps_the_runs_that_touch_the_range() {
        let change = |a: u32, b: u32| uncommitted(CHANGES, (a, b), Some(WORKING));
        // One line of a run brings the whole run.
        assert_eq!(
            change(3, 3),
            ["@@ -3,2 +3,3 @@", "-3", "-4", "+3a", "+3b", "+3c"]
        );
        // Unchanged lines among them stay, also those between the hunks.
        assert_eq!(
            change(5, 11),
            [
                "@@ -3,7 +3,9 @@",
                "-3",
                "-4",
                "+3a",
                "+3b",
                "+3c",
                " 5",
                " 6",
                " 7",
                " 8",
                "+8a",
                " 9"
            ]
        );
        assert_eq!(change(10, 12)[1..], ["+8a", " 9", " 10"]);
        // Unchanged lines only: nothing uncommitted.
        assert_eq!(change(6, 8), ["@@ -5,3 +6,3 @@", " 5", " 6", " 7"]);
        // Without the file, the line between the hunks splits them.
        let split = uncommitted(CHANGES, (6, 10), None);
        assert_eq!(
            split,
            [
                "@@ -5,2 +6,2 @@",
                " 5",
                " 6",
                "@@ -8,1 +9,2 @@",
                " 8",
                "+8a"
            ]
        );
        // Line endings git converts are not in the diff.
        let crlf = String::from_utf8_lossy(WORKING).replace('\n', "\r\n");
        let converted = uncommitted(CHANGES, (8, 10), Some(crlf.as_bytes()));
        assert_eq!(converted[1..], [" 7", " 8", "+8a"]);
    }

    #[test]
    fn the_uncommitted_change_keeps_a_removal_between_two_of_the_lines() {
        // Working lines: 1 2 5 (3 and 4 removed after 2).
        let patch = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -2,4 +2,2 @@\n 2\n-3\n-4\n 5\n";
        assert_eq!(
            uncommitted(patch, (2, 3), None),
            ["@@ -2,4 +2,2 @@", " 2", "-3", "-4", " 5"]
        );
        assert_eq!(uncommitted(patch, (3, 3), None)[1..], [" 5"]);
        assert_eq!(uncommitted(patch, (1, 2), None)[1..], [" 2"]);
    }

    #[test]
    fn lines_are_carried_to_a_later_version() {
        let carry = |old: &str, new: &str, range: (u32, u32)| {
            let range = LineRange::new(range.0, range.1).expect("range");
            carry_range(old.as_bytes(), new.as_bytes(), range).map(|r| (r.start, r.end))
        };
        let old = "a\nb\nc\nd\n";
        assert_eq!(carry(old, old, (2, 3)), Some((2, 3)));
        assert_eq!(carry(old, "x\ny\na\nb\nc\nd\n", (2, 3)), Some((4, 5)));
        assert_eq!(carry(old, "a\nb\nb2\nc\nd\n", (2, 3)), Some((2, 4)));
        assert_eq!(carry(old, "a\nB\nC\nC2\nd\n", (2, 3)), Some((2, 4)));
        assert_eq!(carry(old, "a\nd\n", (2, 3)), None);
        assert_eq!(carry(old, "", (2, 3)), None);
        // Other line endings are no change.
        assert_eq!(carry(old, "x\r\na\r\nb\r\nc\r\nd", (2, 4)), Some((3, 5)));
    }

    #[test]
    fn a_commit_row_carries_its_lines_and_change() {
        let commit = LineCommit::parse(&record(A, B, "Retry", EDIT)).expect("parse");
        let entry = LineEntry::of_commit(commit).expect("entry");
        assert_eq!(entry.oid, A);
        assert_eq!(entry.subject, "Retry");
        assert_eq!(entry.path, PathBuf::from("src/login.rs"));
        assert_eq!(entry.change, Change::Modified);
        assert_eq!(entry.lines, LineRange::new(40, 43));
        assert!(!entry.is_uncommitted());
        // The lone hunk's header is no row.
        assert_eq!(entry.diff.row_count(), 5);
        assert_eq!(entry.diff.line_of_row(0), 1);
        assert_eq!(entry.diff.change_row(None, true), Some(1));
        assert_eq!(entry.diff.change_row(Some(1), false), Some(1), "wraps");
        assert_eq!(entry.diff.syntax.language, detect::by_name(&entry.path));
        assert!(entry.diff.syntax.language.is_some());
    }

    #[test]
    fn two_rows_compare_as_the_lines_were_in_each() {
        let entry = |oid: &str, patch: &str| {
            let commit = LineCommit::parse(&record(oid, B, "s", patch)).expect("parse");
            LineEntry::of_commit(commit).expect("entry")
        };
        let (newer, older) = (entry(A, EDIT), entry(C, ADD));
        let diff = compare_entries(&newer, &older);
        assert_eq!(
            rows(&diff.diff),
            [
                "@@ -3,3 +40,4 @@",
                " fn login() {",
                "-    auth()",
                "+    retry(auth)",
                "+    log()",
                " }"
            ]
        );
        let same = compare_entries(&newer, &newer);
        assert_eq!((same.diff.additions, same.diff.deletions), (0, 0));
        assert_eq!(same.row_count(), 4);
    }

    #[test]
    fn lines_inside_a_comment_opened_among_them_start_in_it() {
        let patch = "diff --git a/f.rs b/f.rs\n--- a/f.rs\n+++ b/f.rs\n\
            @@ -7,3 +7,3 @@\n /* one\n-two\n+2\n three */\n";
        let commit = LineCommit::parse(&record(A, B, "s", patch)).expect("parse");
        let entry = LineEntry::of_commit(commit).expect("entry");
        let before = |removed, old, new| entry.diff.states.before(removed, old, new);
        assert!(before(false, Some(7), Some(7)).is_start());
        assert!(!before(true, Some(8), None).is_start());
        assert!(!before(false, None, Some(8)).is_start());
        assert!(!before(false, Some(9), Some(9)).is_start());
    }

    #[test]
    fn log_arg_uses_forward_slashes() {
        let range = LineRange::new(9, 4).expect("range");
        assert_eq!(range.log_arg(Path::new("src\\a b.rs")), "-L4,9:src/a b.rs");
        assert_eq!(range.line_count(), 6);
        assert_eq!(LineRange::new(0, 3), None);
    }
}
