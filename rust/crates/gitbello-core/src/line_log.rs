//! The history of a range of lines: the commits that changed some lines of
//! a file, each with what it did to them (`git log -L <a>,<b>:<path>`),
//! as Line history's popover lists them ([`read_line_history`]).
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

use crate::backend::GitBackend;
use crate::blame::unquote_path;
use crate::blame_skips::{read_choices, BlameSkips};
use crate::diff::{parse_diff, DiffContent, DiffKind, DiffLine, DiffTarget, FileDiff, LineKind};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::path_log::{PathCommit, PathFile, FORMAT, RECORD_MARK};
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

/// Changed lines a Line history row shows at most; the rest are counted.
pub const SHOWN_CHANGE_LINES: usize = 6;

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

/// A removed or added line of a row's change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeLine {
    pub added: bool,
    pub text: String,
}

/// A row of Line history: a commit that changed the lines, or the
/// uncommitted changes to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEntry {
    /// The commit's full hash; empty for the uncommitted changes.
    pub oid: String,
    pub author: String,
    pub email: String,
    /// Author time, unix seconds (0 for the uncommitted changes).
    pub time: i64,
    pub subject: String,
    /// The file's name in this version.
    pub path: PathBuf,
    /// Where the lines are in this version; `None` when it deleted them.
    pub lines: Option<LineRange>,
    /// Its removed and added lines among them, in the patch's order, at
    /// most [`SHOWN_CHANGE_LINES`].
    pub change: Vec<ChangeLine>,
    /// The changed lines left out of `change`.
    pub more: usize,
}

impl LineEntry {
    pub fn is_uncommitted(&self) -> bool {
        self.oid.is_empty()
    }

    fn of_commit(line: LineCommit) -> Result<Self, ParseError> {
        let diff = parse_diff(&line.patch).map_err(|err| ParseError::new(WHAT, err.detail))?;
        let (change, more) = change_lines(diff.lines(0, diff.line_count()));
        let commit = line.commit;
        let path = commit
            .files
            .first()
            .map(|f| f.path.clone())
            .unwrap_or_default();
        Ok(Self {
            oid: commit.oid,
            author: commit.author,
            email: commit.email,
            time: commit.time,
            subject: commit.subject,
            path,
            lines: line.range,
            change,
            more,
        })
    }
}

/// The commits that changed some lines, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineHistory {
    pub entries: Vec<LineEntry>,
    /// Commits left out because blame skips them.
    pub skipped: usize,
}

/// The removed and added lines of `lines`, cut to [`SHOWN_CHANGE_LINES`],
/// with the count of the rest.
fn change_lines<'a>(lines: impl Iterator<Item = DiffLine<'a>>) -> (Vec<ChangeLine>, usize) {
    let mut change = Vec::new();
    let mut more = 0;
    for line in lines {
        let added = match line.kind {
            LineKind::Added => true,
            LineKind::Removed => false,
            _ => continue,
        };
        if change.len() < SHOWN_CHANGE_LINES {
            change.push(ChangeLine {
                added,
                text: String::from_utf8_lossy(line.text).into_owned(),
            });
        } else {
            more += 1;
        }
    }
    (change, more)
}

/// The lines of the runs of changes in `diff` (HEAD → working copy) that
/// touch lines `range` of the working copy: a run adds a line inside it,
/// removes a line of `head_range` (HEAD's lines the range came from), or
/// only removes lines from between two of its lines.
fn uncommitted_lines(
    diff: &FileDiff,
    range: LineRange,
    head_range: Option<LineRange>,
) -> Vec<DiffLine<'_>> {
    let mut kept = Vec::new();
    let line_count = diff.line_count();
    for (index, hunk) in diff.hunks.iter().enumerate() {
        let end = diff.hunks.get(index + 1).map_or(line_count, |h| h.line);
        // The working copy's line before the current run.
        let mut after = if hunk.new_count == 0 {
            hunk.new_start
        } else {
            hunk.new_start.saturating_sub(1)
        };
        let mut run: Vec<DiffLine<'_>> = Vec::new();
        let mut touches = false;
        let lines = diff.lines(hunk.line + 1, end.saturating_sub(hunk.line + 1));
        for line in lines.chain(std::iter::once(DiffLine {
            kind: LineKind::Context,
            old_line: None,
            new_line: None,
            text: b"",
            no_newline: false,
        })) {
            match line.kind {
                LineKind::Added => {
                    touches |= line.new_line.is_some_and(|n| range.contains(n));
                    run.push(line);
                }
                LineKind::Removed => {
                    touches |= line
                        .old_line
                        .zip(head_range)
                        .is_some_and(|(n, r)| r.contains(n));
                    run.push(line);
                }
                _ => {
                    let removed_only = run.iter().all(|l| l.kind == LineKind::Removed);
                    let inside = range.start <= after && after < range.end;
                    if touches || (!run.is_empty() && removed_only && inside) {
                        kept.append(&mut run);
                    }
                    run.clear();
                    touches = false;
                    after = line.new_line.unwrap_or(after);
                }
            }
        }
    }
    kept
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
    let target = |kind: DiffKind| DiffTarget {
        kind,
        path: request.path.clone(),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    };
    let mut history = LineHistory::default();
    let (start, range) = match &request.source {
        LineSource::Commit(oid) => (oid.clone(), Some(request.range)),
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
            let head = backend.diff(
                toplevel,
                &target(DiffKind::Head),
                Some(UNCOMMITTED_DIFF_LIMIT),
                cancel,
            )?;
            if head.content == DiffContent::Text {
                let head_range = map_range(&head, range, Direction::Back);
                let (change, more) =
                    change_lines(uncommitted_lines(&head, range, head_range).into_iter());
                if !change.is_empty() {
                    history.entries.push(LineEntry {
                        oid: String::new(),
                        author: String::new(),
                        email: String::new(),
                        time: 0,
                        subject: String::new(),
                        path: request.path.clone(),
                        lines: Some(range),
                        change,
                        more,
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

    fn uncommitted(patch: &str, range: (u32, u32)) -> Vec<String> {
        let diff = diff_of(patch);
        let range = LineRange::new(range.0, range.1).expect("range");
        let head = map_range(&diff, range, Direction::Back);
        uncommitted_lines(&diff, range, head)
            .iter()
            .map(|l| {
                let sign = if l.kind == LineKind::Added { '+' } else { '-' };
                format!("{sign}{}", String::from_utf8_lossy(l.text))
            })
            .collect()
    }

    #[test]
    fn uncommitted_lines_keep_the_runs_that_touch_the_range() {
        // Working lines: 1 2 3a 3b 3c 5 6 7 8 8a 9 10.
        assert_eq!(
            uncommitted(CHANGES, (3, 4)),
            ["-3", "-4", "+3a", "+3b", "+3c"]
        );
        // Working lines 9 to 11 are 8, 8a and 9.
        assert_eq!(uncommitted(CHANGES, (9, 11)), ["+8a"]);
        // Unchanged lines: nothing uncommitted.
        assert!(uncommitted(CHANGES, (6, 8)).is_empty());
        // Both runs.
        assert_eq!(uncommitted(CHANGES, (1, 12)).len(), 6);
        // A line added at the edge of the range is in it.
        assert_eq!(uncommitted(CHANGES, (10, 10)), ["+8a"]);
    }

    #[test]
    fn uncommitted_lines_keep_a_removal_between_two_of_the_lines() {
        // Working lines: 1 2 5 (3 and 4 removed after 2).
        let patch = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -2,4 +2,2 @@\n 2\n-3\n-4\n 5\n";
        assert_eq!(uncommitted(patch, (2, 3)), ["-3", "-4"]);
        assert!(uncommitted(patch, (3, 3)).is_empty());
        assert!(uncommitted(patch, (1, 2)).is_empty());
    }

    #[test]
    fn change_lines_are_cut_and_counted() {
        let mut patch = String::from("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,4 +1,5 @@\n");
        for n in 1..=4 {
            patch.push_str(&format!("-old {n}\n"));
        }
        for n in 1..=5 {
            patch.push_str(&format!("+new {n}\n"));
        }
        let diff = diff_of(&patch);
        let (change, more) = change_lines(diff.lines(0, diff.line_count()));
        assert_eq!(change.len(), SHOWN_CHANGE_LINES);
        assert_eq!(more, 3);
        assert!(!change[0].added);
        assert_eq!(change[0].text, "old 1");
        assert!(change[5].added);
        assert_eq!(change[5].text, "new 2");
    }

    #[test]
    fn a_commit_row_carries_its_lines_and_change() {
        let commit = LineCommit::parse(&record(A, B, "Retry", EDIT)).expect("parse");
        let entry = LineEntry::of_commit(commit).expect("entry");
        assert_eq!(entry.oid, A);
        assert_eq!(entry.subject, "Retry");
        assert_eq!(entry.path, PathBuf::from("src/login.rs"));
        assert_eq!(entry.lines, LineRange::new(40, 43));
        let shown: Vec<(bool, &str)> = entry
            .change
            .iter()
            .map(|c| (c.added, c.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (false, "    auth()"),
                (true, "    retry(auth)"),
                (true, "    log()")
            ]
        );
        assert_eq!(entry.more, 0);
        assert!(!entry.is_uncommitted());
    }

    #[test]
    fn log_arg_uses_forward_slashes() {
        let range = LineRange::new(9, 4).expect("range");
        assert_eq!(range.log_arg(Path::new("src\\a b.rs")), "-L4,9:src/a b.rs");
        assert_eq!(range.line_count(), 6);
        assert_eq!(LineRange::new(0, 3), None);
    }
}
