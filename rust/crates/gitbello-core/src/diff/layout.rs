//! The rows a diff view shows: the diff's lines plus the unchanged lines of
//! the file the user expanded between its hunks (ARCHITECTURE §3.10). Those lines
//! come from the old file, which is where git takes context lines from too.
//! Rows are kept as runs, so a large diff costs a few entries, not one per
//! line.

use super::eol::Marker;
use super::{DiffContent, FileDiff, Hunk, LineKind};

/// Lines one click on an expander shows.
pub const EXPAND_STEP: u32 = 20;

/// Context lines the diffs are loaded with (`-U3`); a last hunk that ends in
/// fewer reaches the end of the file.
pub const CONTEXT_LINES: usize = 3;

/// Which part of a gap an expander shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expand {
    /// More lines just above the next hunk.
    Up,
    /// More lines just below the previous hunk.
    Down,
    /// The whole gap.
    All,
}

impl Expand {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// The expander buttons a header (or the end row) shows for its gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expanders {
    None,
    /// Above the first hunk: more lines upwards.
    Up,
    /// Below the last hunk: more lines downwards.
    Down,
    /// A large gap: upwards from the next hunk or downwards from the previous.
    Both,
    /// A small gap: all of it at once.
    All,
}

impl Expanders {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Up => "up",
            Self::Down => "down",
            Self::Both => "both",
            Self::All => "all",
        }
    }
}

/// The old side of a diff, split into lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldFile {
    oid: String,
    text: Vec<u8>,
    /// Byte offset where each line starts.
    starts: Vec<usize>,
}

impl OldFile {
    /// About how many bytes the file holds on the heap.
    pub fn heap_bytes(&self) -> usize {
        self.text.len() + self.starts.len() * std::mem::size_of::<usize>()
    }

    pub fn new(oid: impl Into<String>, text: Vec<u8>) -> Self {
        let mut starts = Vec::new();
        if !text.is_empty() {
            starts.push(0);
        }
        for (i, &b) in text.iter().enumerate() {
            if b == b'\n' && i + 1 < text.len() {
                starts.push(i + 1);
            }
        }
        Self {
            oid: oid.into(),
            text,
            starts,
        }
    }

    /// Blob id the text was read from.
    pub fn oid(&self) -> &str {
        &self.oid
    }

    /// SPIKE #1: the whole text.
    pub fn bytes(&self) -> &[u8] {
        &self.text
    }

    pub fn line_count(&self) -> u32 {
        u32::try_from(self.starts.len()).unwrap_or(u32::MAX)
    }

    /// The line (0-based) that byte `offset` is in.
    pub(crate) fn line_at(&self, offset: usize) -> usize {
        let started = self.starts.partition_point(|&start| start <= offset);
        started.saturating_sub(1)
    }

    /// How many lines start at byte `offset` or after it.
    pub(crate) fn lines_from(&self, offset: usize) -> usize {
        self.starts.len() - self.starts.partition_point(|&start| start < offset)
    }

    /// Line `number` (1-based) without its `\n`.
    pub fn line(&self, number: u32) -> Option<&[u8]> {
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        let start = *self.starts.get(index)?;
        let end = self
            .starts
            .get(index + 1)
            .copied()
            .unwrap_or(self.text.len());
        let line = self.text.get(start..end)?;
        Some(line.strip_suffix(b"\n").unwrap_or(line))
    }
}

/// How far the user opened each gap. Gap `i` comes before hunk `i`; the
/// last gap follows the last hunk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expansion {
    /// `[below the previous hunk, above the next hunk]` per gap.
    gaps: Vec<[u32; 2]>,
    /// Every gap is open, however the hunks change.
    whole: bool,
}

impl Expansion {
    pub fn is_empty(&self) -> bool {
        !self.whole && self.gaps.iter().all(|g| *g == [0, 0])
    }

    /// The whole file is shown.
    pub fn is_whole(&self) -> bool {
        self.whole
    }

    pub fn expand(&mut self, gap: usize, how: Expand) {
        if self.gaps.len() <= gap {
            self.gaps.resize(gap + 1, [0, 0]);
        }
        if let Some(open) = self.gaps.get_mut(gap) {
            match how {
                Expand::Down => open[0] = open[0].saturating_add(EXPAND_STEP),
                Expand::Up => open[1] = open[1].saturating_add(EXPAND_STEP),
                Expand::All => *open = [u32::MAX, 0],
            }
        }
    }

    /// Opens `down` more lines below the previous hunk and `up` more above
    /// the next one in gap `gap` (to show a line found in it).
    pub fn open_more(&mut self, gap: usize, down: u32, up: u32) {
        if self.whole {
            return;
        }
        if self.gaps.len() <= gap {
            self.gaps.resize(gap + 1, [0, 0]);
        }
        if let Some(open) = self.gaps.get_mut(gap) {
            open[0] = open[0].saturating_add(down);
            open[1] = open[1].saturating_add(up);
        }
    }

    /// Opens every gap (`true`) or closes them all again.
    pub fn set_whole(&mut self, whole: bool) {
        self.gaps.clear();
        self.whole = whole;
    }

    fn get(&self, gap: usize) -> [u32; 2] {
        if self.whole {
            return [u32::MAX, 0];
        }
        self.gaps.get(gap).copied().unwrap_or([0, 0])
    }
}

/// A shown hunk header: its hunk and the range of the rows below it, up to
/// the next header (it grows as lines around it are expanded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderRow {
    pub hunk: usize,
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
}

impl HeaderRow {
    /// `@@ -a,b +c,d @@` with the original header's section text after it,
    /// while the header still starts where git put it (the section names
    /// the line before that start).
    pub fn text(&self, diff: &FileDiff) -> String {
        let hunk = diff.hunks.get(self.hunk);
        let original = hunk
            .and_then(|h| diff.line(h.line))
            .map(|l| String::from_utf8_lossy(l.text).into_owned())
            .unwrap_or_default();
        let moved =
            hunk.is_some_and(|h| h.old_start != self.old_start || h.new_start != self.new_start);
        let section = original
            .strip_prefix("@@")
            .and_then(|rest| rest.split_once("@@"))
            .filter(|_| !moved)
            .map_or("", |(_, section)| section);
        let range = |start: u32, count: u32| match count {
            1 => start.to_string(),
            _ => format!("{start},{count}"),
        };
        format!(
            "@@ -{} +{} @@{section}",
            range(self.old_start, self.old_count),
            range(self.new_start, self.new_count)
        )
    }
}

/// One row of a [`DiffLayout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutRow {
    /// Unified: line `n` of the diff. Side by side: row `n` of its table.
    Diff(usize),
    /// A hunk header, whose expanders open gap `hunk`.
    Header(HeaderRow),
    /// An unchanged line outside the hunks, by its old and new numbers.
    Hidden { old: u32, new: u32 },
    /// After the last hunk, where more of the file follows (shown once the
    /// old file says so).
    End,
    /// A note between lines: no newline at the end, line endings changed.
    Marker(Marker),
    /// Line 1 of a file without text that is typed in: neither git nor the
    /// file has it (see [`DiffLayout::add_blank_line`]).
    Blank,
    /// The row above an open change's lines, with what can be done with it
    /// (see [`DiffLayout::open_change`]).
    ChangeBar,
    /// An open change's old line, by its number in the file it was compared
    /// with.
    OldLine(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    Diff { first: usize, count: usize },
    Header(usize),
    Hidden { old: u32, new: u32, count: u32 },
    End,
    Marker(Marker),
    Blank,
    ChangeBar,
    OldLines { first: u32, count: u32 },
}

impl Run {
    fn len(&self) -> usize {
        match *self {
            Run::Diff { count, .. } => count,
            Run::Hidden { count, .. } | Run::OldLines { count, .. } => count as usize,
            Run::Header(_) | Run::End | Run::Marker(_) | Run::Blank | Run::ChangeBar => 1,
        }
    }
}

/// Rows as runs, each with the row it starts at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Runs {
    runs: Vec<(usize, Run)>,
    rows: usize,
    /// The diff runs as `(first, count, row)`, in order (their lines rise
    /// with the rows), to find a line's row.
    lines: Vec<(usize, usize, usize)>,
    /// The unchanged runs as `(old, count, row)`, in order.
    hidden: Vec<(u32, u32, usize)>,
}

impl Runs {
    fn push(&mut self, run: Run) {
        if run.len() > 0 {
            match run {
                Run::Diff { first, count } => self.lines.push((first, count, self.rows)),
                Run::Hidden { old, count, .. } => self.hidden.push((old, count, self.rows)),
                _ => {}
            }
            self.runs.push((self.rows, run));
            self.rows += run.len();
        }
    }

    /// The row of diff line (or side-by-side row) `index`.
    fn line_row(&self, index: usize) -> Option<usize> {
        let at = self.lines.partition_point(|(first, _, _)| *first <= index);
        let (first, count, row) = *self.lines.get(at.checked_sub(1)?)?;
        (index < first + count).then_some(row + index - first)
    }

    /// The row of unchanged old line `old`, when it is shown.
    fn hidden_row(&self, old: u32) -> Option<usize> {
        let at = self.hidden.partition_point(|(first, _, _)| *first <= old);
        let (first, count, row) = *self.hidden.get(at.checked_sub(1)?)?;
        (old < first + count).then(|| row + (old - first) as usize)
    }

    fn row(&self, row: usize, headers: &[HeaderRow]) -> Option<LayoutRow> {
        if row >= self.rows {
            return None;
        }
        let at = self.runs.partition_point(|(start, _)| *start <= row);
        let (start, run) = *self.runs.get(at.checked_sub(1)?)?;
        let offset = row - start;
        Some(match run {
            Run::Diff { first, .. } => LayoutRow::Diff(first + offset),
            Run::Header(i) => LayoutRow::Header(*headers.get(i)?),
            Run::Hidden { old, new, .. } => {
                let offset = u32::try_from(offset).ok()?;
                LayoutRow::Hidden {
                    old: old + offset,
                    new: new + offset,
                }
            }
            Run::End => LayoutRow::End,
            Run::Marker(marker) => LayoutRow::Marker(marker),
            Run::Blank => LayoutRow::Blank,
            Run::ChangeBar => LayoutRow::ChangeBar,
            Run::OldLines { first, .. } => LayoutRow::OldLine(first + u32::try_from(offset).ok()?),
        })
    }
}

/// What a gap leaves hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Gap {
    /// Lines still hidden; `None` after the last hunk while the old file's
    /// length is unknown.
    hidden: Option<u32>,
    /// The first of them (an old line number).
    first: u32,
}

/// Where a line of the file is in a [`DiffLayout`] (see
/// [`DiffLayout::locate_old`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Located {
    /// Shown at this row.
    Row(usize),
    /// Hidden in collapsed gap `gap`, `offset` lines into what it hides;
    /// `row` opens the gap (its hunk header, or the end row).
    Gap { gap: usize, row: usize, offset: u32 },
    /// Not in the rows (a gap without a row to open it).
    Missing,
}

/// The rows of a diff view, unified and side by side. See the module docs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffLayout {
    unified: Runs,
    split: Runs,
    headers: Vec<HeaderRow>,
    gaps: Vec<Gap>,
    max_line: u32,
}

/// First old (or new) line of a hunk, and the one after it. A hunk with no
/// lines on a side starts after the line its header names.
fn span(start: u32, count: u32) -> (u32, u32) {
    let first = if count == 0 { start + 1 } else { start };
    (first, first + count)
}

/// Adds diff lines (or side-by-side rows) `first..first + count`, with the
/// marker rows that follow any of them.
fn push_lines(runs: &mut Runs, first: usize, count: usize, markers: &[(usize, Marker)]) {
    let end = first + count;
    let mut at = first;
    let from = markers.partition_point(|(after, _)| *after < first);
    for &(after, marker) in markers[from..].iter().take_while(|(after, _)| *after < end) {
        runs.push(Run::Diff {
            first: at,
            count: after + 1 - at,
        });
        runs.push(Run::Marker(marker));
        at = after + 1;
    }
    runs.push(Run::Diff {
        first: at,
        count: end - at,
    });
}

/// Start of a range in a hunk header: the line before it when it is empty.
fn header_start(first: u32, count: u32) -> u32 {
    if count == 0 {
        first.saturating_sub(1)
    } else {
        first
    }
}

impl DiffLayout {
    /// The rows of `diff` with `expansion`'s gaps open. Gaps stay closed
    /// until `old` (the diff's old side) is given.
    pub fn build(diff: &FileDiff, expansion: &Expansion, old: Option<&OldFile>) -> Self {
        let mut layout = Self {
            max_line: diff.max_line_number(),
            ..Self::default()
        };
        if diff.hunks.is_empty() || diff.content != DiffContent::Text {
            layout.unified.push(Run::Diff {
                first: 0,
                count: diff.line_count(),
            });
            layout.split.push(Run::Diff {
                first: 0,
                count: diff.split_row_count(),
            });
            // A rename or mode change without edits: the whole file shows
            // as unchanged lines once asked for (and its old side read).
            if diff.content == DiffContent::Text && has_old_blob(diff) {
                let lines = old.map(OldFile::line_count);
                let shown = if expansion.is_whole() {
                    lines.unwrap_or(0)
                } else {
                    0
                };
                layout.hidden(1, 0, shown, None);
                layout.gaps.push(Gap {
                    hidden: lines.map(|n| n - shown),
                    first: 1 + shown,
                });
            }
            return layout;
        }
        // A byte order mark or encoding change: rows above everything.
        for marker in diff.top_markers() {
            layout.unified.push(Run::Marker(marker));
            layout.split.push(Run::Marker(marker));
        }
        // Side-by-side rows of the hunk headers.
        let mut header_rows = Vec::with_capacity(diff.hunks.len());
        for row in 0..diff.split_row_count() {
            if let Some((Some(left), _)) = diff.split_row(row) {
                if diff.line(left).is_some_and(|l| l.kind == LineKind::Hunk) {
                    header_rows.push(row);
                }
            }
        }
        let opened = |gap: usize| match old {
            Some(_) => expansion.get(gap),
            None => [0, 0],
        };
        // The header counting the rows below it, if one is shown yet.
        let mut open: Option<usize> = None;
        let mut previous: Option<&Hunk> = None;
        for (index, hunk) in diff.hunks.iter().enumerate() {
            let (old_first, old_end) = span(hunk.old_start, hunk.old_count);
            let (new_first, new_end) = span(hunk.new_start, hunk.new_count);
            let start = previous.map_or(1, |p| span(p.old_start, p.old_count).1);
            let size = old_first.saturating_sub(start);
            let [down, up] = opened(index);
            let down = down.min(size);
            let up = up.min(size - down);
            let shift = i64::from(new_first) - i64::from(old_first);
            layout.hidden(start, shift, down, open);
            let hidden = size - down - up;
            layout.gaps.push(Gap {
                hidden: Some(hidden),
                first: start + down,
            });
            if hidden > 0 || size == 0 {
                layout.headers.push(HeaderRow {
                    hunk: index,
                    old_start: old_first.saturating_sub(up),
                    old_count: 0,
                    new_start: new_first.saturating_sub(up),
                    new_count: 0,
                });
                let header = layout.headers.len() - 1;
                layout.unified.push(Run::Header(header));
                layout.split.push(Run::Header(header));
                open = Some(header);
            }
            layout.hidden(old_first.saturating_sub(up), shift, up, open);
            let line_end = diff
                .hunks
                .get(index + 1)
                .map_or(diff.line_count(), |next| next.line);
            push_lines(
                &mut layout.unified,
                hunk.line + 1,
                line_end.saturating_sub(hunk.line + 1),
                diff.markers(),
            );
            let split_first = header_rows.get(index).map_or(0, |r| r + 1);
            let split_end = header_rows
                .get(index + 1)
                .copied()
                .unwrap_or(diff.split_row_count());
            push_lines(
                &mut layout.split,
                split_first,
                split_end.saturating_sub(split_first),
                diff.split_markers(),
            );
            layout.count(open, old_end - old_first, new_end - new_first);
            previous = Some(hunk);
        }
        // After the last hunk.
        let last = previous.map_or((1, 1), |h| {
            (
                span(h.old_start, h.old_count).1,
                span(h.new_start, h.new_count).1,
            )
        });
        let size = match old {
            Some(old) => Some((old.line_count() + 1).saturating_sub(last.0)),
            None if reaches_end(diff) => Some(0),
            None => None,
        };
        let down = size.map_or(0, |size| opened(diff.hunks.len())[0].min(size));
        layout.hidden(last.0, i64::from(last.1) - i64::from(last.0), down, open);
        // The line-endings row follows the last line shown.
        if let Some(marker) = diff.endings().marker() {
            layout.unified.push(Run::Marker(marker));
            layout.split.push(Run::Marker(marker));
        }
        let hidden = size.map(|size| size - down);
        layout.gaps.push(Gap {
            hidden,
            first: last.0 + down,
        });
        if hidden.is_some_and(|hidden| hidden > 0) {
            layout.unified.push(Run::End);
            layout.split.push(Run::End);
        }
        // Header starts in git's form, once their counts are known.
        for header in &mut layout.headers {
            header.old_start = header_start(header.old_start, header.old_count);
            header.new_start = header_start(header.new_start, header.new_count);
        }
        layout
    }

    /// Ends the rows with an empty line 1, for the caret of a file typed in
    /// that has no text.
    pub fn add_blank_line(&mut self) {
        self.unified.push(Run::Blank);
        self.split.push(Run::Blank);
        self.max_line = self.max_line.max(1);
    }

    /// Opens a change of a whole file without hunks: below its line `after`
    /// a row for the change itself, then old lines `first..first + count`
    /// of the file it was compared with.
    pub fn open_change(&mut self, after: u32, first: u32, count: u32) {
        for runs in [&mut self.unified, &mut self.split] {
            let mut opened = Runs::default();
            let mut placed = false;
            let open = |runs: &mut Runs, placed: &mut bool| {
                if !std::mem::replace(placed, true) {
                    runs.push(Run::ChangeBar);
                    runs.push(Run::OldLines { first, count });
                }
            };
            for &(_, run) in &runs.runs {
                match run {
                    Run::Hidden { old, new, count } if !placed && new + count > after + 1 => {
                        let head = (after + 1).saturating_sub(new);
                        opened.push(Run::Hidden {
                            old,
                            new,
                            count: head,
                        });
                        open(&mut opened, &mut placed);
                        opened.push(Run::Hidden {
                            old: old + head,
                            new: new + head,
                            count: count - head,
                        });
                    }
                    Run::Blank => {
                        open(&mut opened, &mut placed);
                        opened.push(run);
                    }
                    _ => opened.push(run),
                }
            }
            open(&mut opened, &mut placed);
            *runs = opened;
        }
    }

    /// Adds `count` unchanged lines from old line `old` (new line `old +
    /// shift`), counted by header `open`.
    fn hidden(&mut self, old: u32, shift: i64, count: u32, open: Option<usize>) {
        if count == 0 {
            return;
        }
        let new = u32::try_from(i64::from(old) + shift).unwrap_or(0);
        let run = Run::Hidden { old, new, count };
        self.unified.push(run);
        self.split.push(run);
        self.count(open, count, count);
        self.max_line = self.max_line.max(old + count - 1).max(new + count - 1);
    }

    fn count(&mut self, open: Option<usize>, old: u32, new: u32) {
        if let Some(header) = open.and_then(|i| self.headers.get_mut(i)) {
            header.old_count += old;
            header.new_count += new;
        }
    }

    pub fn row_count(&self, split: bool) -> usize {
        self.runs(split).rows
    }

    pub fn row(&self, split: bool, row: usize) -> Option<LayoutRow> {
        self.runs(split).row(row, &self.headers)
    }

    /// Rows `start..start + count`, clamped to the layout.
    pub fn rows(
        &self,
        split: bool,
        start: usize,
        count: usize,
    ) -> impl Iterator<Item = LayoutRow> + '_ {
        let end = start.saturating_add(count).min(self.row_count(split));
        (start.min(end)..end).filter_map(move |row| self.row(split, row))
    }

    fn runs(&self, split: bool) -> &Runs {
        if split {
            &self.split
        } else {
            &self.unified
        }
    }

    /// The rows that open a gap, top down, with the gap: each hunk header
    /// (its gap is above it) and the end row.
    pub fn gap_rows(&self, split: bool) -> impl Iterator<Item = (usize, usize)> + '_ {
        let last = self.gaps.len().saturating_sub(1);
        self.runs(split)
            .runs
            .iter()
            .filter_map(move |&(row, run)| match run {
                Run::Header(i) => self.headers.get(i).map(|h| (row, h.hunk)),
                Run::End => Some((row, last)),
                _ => None,
            })
    }

    /// Number of gaps: one before each hunk and one after the last.
    pub fn gap_count(&self) -> usize {
        self.gaps.len()
    }

    /// The expanders of gap `gap` (shown on hunk `gap`'s header, or on the
    /// end row for the last gap).
    pub fn expanders(&self, gap: usize) -> Expanders {
        let Some(info) = self.gaps.get(gap) else {
            return Expanders::None;
        };
        match info.hidden {
            Some(0) => Expanders::None,
            _ if gap + 1 == self.gaps.len() => Expanders::Down,
            _ if gap == 0 => Expanders::Up,
            Some(hidden) if hidden <= EXPAND_STEP => Expanders::All,
            _ => Expanders::Both,
        }
    }

    /// Lines gap `gap` still hides; `None` after the last hunk while the old
    /// file is unread.
    pub fn hidden_lines(&self, gap: usize) -> Option<u32> {
        self.gaps.get(gap).and_then(|g| g.hidden)
    }

    /// Whether it is known how much of the file follows the last hunk.
    pub fn end_known(&self) -> bool {
        self.gaps.last().is_none_or(|g| g.hidden.is_some())
    }

    /// Some lines of the file are not shown (or may not be).
    pub fn has_hidden(&self) -> bool {
        self.gaps.iter().any(|g| g.hidden != Some(0))
    }

    /// Largest line number shown, for sizing the number gutter.
    pub fn max_line_number(&self) -> u32 {
        self.max_line
    }

    /// The row of diff line `index` (side by side: of side-by-side row
    /// `index`); `None` for hunk header lines, which show as header rows.
    pub fn line_row(&self, split: bool, index: usize) -> Option<usize> {
        self.runs(split).line_row(index)
    }

    /// Where unchanged old line `old` (outside the hunks) is: at a row, or
    /// in a collapsed gap.
    pub fn locate_old(&self, split: bool, old: u32) -> Located {
        if let Some(row) = self.runs(split).hidden_row(old) {
            return Located::Row(row);
        }
        let Some((gap, offset)) = self.gap_of(old) else {
            return Located::Missing;
        };
        match self.gap_rows(split).find(|&(_, g)| g == gap) {
            Some((row, _)) => Located::Gap { gap, row, offset },
            None => Located::Missing,
        }
    }

    /// The collapsed gap hiding old line `old`, and how far into it.
    fn gap_of(&self, old: u32) -> Option<(usize, u32)> {
        self.gaps.iter().enumerate().find_map(|(index, gap)| {
            let hidden = gap.hidden?;
            (old >= gap.first && old < gap.first + hidden).then(|| (index, old - gap.first))
        })
    }

    /// How many more lines gap `gap` opens below its previous hunk and
    /// above its next one to show `offset` lines into what it hides, with
    /// [`CONTEXT_LINES`] around it: from the nearer end (the end of the
    /// file only from above).
    pub fn reveal(&self, gap: usize, offset: u32) -> Option<(u32, u32)> {
        let hidden = self.gaps.get(gap)?.hidden?;
        if offset >= hidden {
            return None;
        }
        let context = CONTEXT_LINES as u32;
        let last = gap + 1 == self.gaps.len();
        if last || offset < hidden / 2 {
            Some((offset + 1 + context, 0))
        } else {
            Some((0, hidden - offset + context))
        }
    }
}

/// Whether `diff` names a real old blob (not the zeros of a missing side).
fn has_old_blob(diff: &FileDiff) -> bool {
    diff.header
        .old_oid
        .as_deref()
        .is_some_and(|oid| !oid.chars().all(|c| c == '0'))
}

/// Whether the last hunk ends at the end of the old file: it ends in fewer
/// than [`CONTEXT_LINES`] context lines, or at a missing final newline.
fn reaches_end(diff: &FileDiff) -> bool {
    let lines = diff.line_count();
    let mut context = 0;
    for index in (0..lines).rev() {
        match diff.line(index) {
            Some(line) if line.kind == LineKind::Context => {
                if line.no_newline {
                    return true;
                }
                context += 1;
            }
            _ => break,
        }
    }
    context < CONTEXT_LINES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_diff;

    /// Old file: lines `l1`..`l40`. New file: `l5` changed, `l30` changed.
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

    fn describe(diff: &FileDiff, layout: &DiffLayout, split: bool) -> Vec<String> {
        layout
            .rows(split, 0, usize::MAX)
            .map(|row| match row {
                LayoutRow::Diff(n) if !split => {
                    String::from_utf8_lossy(diff.line(n).map(|l| l.text).unwrap_or_default())
                        .into_owned()
                }
                LayoutRow::Diff(n) => format!("row {n}"),
                LayoutRow::Header(h) => h.text(diff),
                LayoutRow::Hidden { old, new } => format!("~{old}/{new}"),
                LayoutRow::End => "end".to_owned(),
                LayoutRow::Marker(m) => format!("{m:?}"),
                LayoutRow::Blank => "blank".to_owned(),
                LayoutRow::ChangeBar => "bar".to_owned(),
                LayoutRow::OldLine(n) => format!("old {n}"),
            })
            .collect()
    }

    #[test]
    fn an_open_change_shows_above_its_lines() {
        let text = OldFile::new("t", b"a\nb\nc\n".to_vec());
        let whole = FileDiff::whole_file("t");
        let mut expansion = Expansion::default();
        expansion.set_whole(true);
        let open = |after, count| {
            let mut layout = DiffLayout::build(&whole, &expansion, Some(&text));
            layout.open_change(after, 7, count);
            let rows = layout.rows(false, 0, 99);
            let rows = rows.map(|row| match row {
                LayoutRow::ChangeBar => "bar".to_owned(),
                LayoutRow::OldLine(n) => format!("old {n}"),
                LayoutRow::Hidden { new, .. } => new.to_string(),
                row => format!("{row:?}"),
            });
            let rows: Vec<String> = rows.collect();
            (rows.join(" "), layout.locate_old(false, 3))
        };
        assert_eq!(open(0, 1), ("bar old 7 1 2 3".into(), Located::Row(4)));
        assert_eq!(
            open(1, 2),
            ("1 bar old 7 old 8 2 3".into(), Located::Row(5))
        );
        assert_eq!(open(3, 1), ("1 2 3 bar old 7".into(), Located::Row(2)));
        assert_eq!(open(2, 0), ("1 2 bar 3".into(), Located::Row(3)));
        // A text without lines.
        let mut layout = DiffLayout::build(&whole, &expansion, Some(&OldFile::new("t", vec![])));
        layout.add_blank_line();
        layout.open_change(0, 1, 1);
        let rows: Vec<LayoutRow> = layout.rows(false, 0, 9).collect();
        assert_eq!(
            rows,
            [
                LayoutRow::ChangeBar,
                LayoutRow::OldLine(1),
                LayoutRow::Blank
            ]
        );
    }

    #[test]
    fn the_endings_row_follows_the_last_line_shown() {
        let diff = parse_diff(
            b"diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,4 +1,4 @@\n-l1\r\n+l1\n l2\n l3\n l4\n",
        )
        .unwrap();
        let old = OldFile::new("1", b"l1\r\nl2\nl3\nl4\nl5\nl6\n".to_vec());
        let endings = "LineEndings { from: Crlf, to: Lf, lines: 1 }";
        let closed = DiffLayout::build(&diff, &Expansion::default(), Some(&old));
        let rows = describe(&diff, &closed, false);
        assert_eq!(rows[rows.len() - 2..], [endings, "end"]);
        let mut whole = Expansion::default();
        whole.set_whole(true);
        let open = DiffLayout::build(&diff, &whole, Some(&old));
        let rows = describe(&diff, &open, false);
        assert_eq!(rows[rows.len() - 3..], ["~5/5", "~6/6", endings]);
        let rows = describe(&diff, &open, true);
        assert_eq!(rows.last().map(String::as_str), Some(endings));
    }

    #[test]
    fn marker_rows_follow_their_lines_in_both_layouts() {
        let diff = parse_diff(
            b"diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n-a\r\n-b\n\\ No newline at end of file\n+a\n+b\n+c\n",
        )
        .unwrap();
        let layout = DiffLayout::build(&diff, &Expansion::default(), None);
        let no_newline = "NoNewline { old: true, new: false }";
        // a's ending changed and c is an LF line in a CRLF block: two lines.
        let endings = "LineEndings { from: Crlf, to: Lf, lines: 2 }";
        assert_eq!(
            describe(&diff, &layout, false),
            [
                "@@ -1,2 +1,3 @@",
                "a\r",
                "b",
                no_newline,
                "a",
                "b",
                "c",
                endings
            ]
        );
        // Split rows: a|a, b|b (old side without newline), |c.
        assert_eq!(
            describe(&diff, &layout, true),
            [
                "@@ -1,2 +1,3 @@",
                "row 1",
                "row 2",
                no_newline,
                "row 3",
                endings
            ]
        );
    }

    #[test]
    fn closed_layout_is_the_diff_then_an_end_row_once_the_end_is_known() {
        let diff = parse_diff(DIFF).unwrap();
        let layout = DiffLayout::build(&diff, &Expansion::default(), None);
        let rows = describe(&diff, &layout, false);
        // Three context lines end the last hunk: more may follow.
        assert_eq!(rows.len(), diff.line_count());
        assert!(!layout.end_known());
        assert!(layout.has_hidden());
        assert_eq!(rows[0], "@@ -2,7 +2,7 @@ fn top");
        assert_eq!(rows[9], "@@ -27,7 +27,7 @@");
        assert_eq!(layout.expanders(0), Expanders::Up);
        assert_eq!(layout.hidden_lines(0), Some(1));
        // l9..l26: one click opens it all.
        assert_eq!(layout.expanders(1), Expanders::All);
        assert_eq!(layout.hidden_lines(1), Some(18));
        assert_eq!(layout.max_line_number(), diff.max_line_number());
        let old = old();
        let layout = DiffLayout::build(&diff, &Expansion::default(), Some(&old));
        let rows = describe(&diff, &layout, false);
        assert_eq!(rows.last().unwrap(), "end");
        assert_eq!(layout.expanders(2), Expanders::Down);
        assert_eq!(layout.hidden_lines(2), Some(7));
    }

    #[test]
    fn opens_gaps_from_the_old_file() {
        let diff = parse_diff(DIFF).unwrap();
        let old = old();
        let mut expansion = Expansion::default();
        expansion.expand(0, Expand::Up);
        expansion.expand(1, Expand::Down);
        let layout = DiffLayout::build(&diff, &expansion, Some(&old));
        let rows = describe(&diff, &layout, false);
        // Gap 0 (one line) opens fully, so its header goes.
        assert_eq!(rows[0], "~1/1");
        assert_eq!(rows[1], "l2");
        // Gap 1 (l9..l26, 18 lines) opens fully downwards too, so the second
        // header goes as well.
        assert_eq!(rows[9], "~9/9");
        assert_eq!(rows[26], "~26/26");
        assert_eq!(rows[27], "l27");
        assert!(!rows.iter().any(|r| r.starts_with("@@")));
        // Seven lines after the last hunk, behind the end row.
        assert_eq!(rows.last().unwrap(), "end");
        assert_eq!(layout.expanders(2), Expanders::Down);
        assert_eq!(layout.gap_count(), 3);
    }

    #[test]
    fn partly_open_gap_keeps_its_header_with_the_range_recounted() {
        let text: String = (1..=80).map(|n| format!("l{n}\n")).collect();
        let old = OldFile::new("1", text.into_bytes());
        let diff = parse_diff(
            b"diff --git a/f b/f
--- a/f
+++ b/f
@@ -2,3 +2,3 @@
 l2
-l3
+L3
 l4
@@ -60,3 +60,4 @@ section
 l60
+new
 l61
 l62
",
        )
        .unwrap();
        let mut expansion = Expansion::default();
        expansion.expand(1, Expand::Up);
        let layout = DiffLayout::build(&diff, &expansion, Some(&old));
        let rows = describe(&diff, &layout, false);
        // l5..l59 is 55 lines: 20 above the second hunk open.
        let header = rows.iter().position(|r| r.starts_with("@@ -40")).unwrap();
        // It no longer starts where git put it, so git's section is dropped.
        assert_eq!(rows[header], "@@ -40,23 +40,24 @@");
        assert_eq!(rows[header + 1], "~40/40");
        assert_eq!(rows[header + 20], "~59/59");
        assert_eq!(rows[header + 21], "l60");
        assert_eq!(layout.expanders(1), Expanders::Both);
        // The rest of the gap (35 lines) opens in two steps then goes away.
        expansion.expand(1, Expand::Down);
        let layout = DiffLayout::build(&diff, &expansion, Some(&old));
        assert_eq!(layout.expanders(1), Expanders::All);
        expansion.expand(1, Expand::All);
        let layout = DiffLayout::build(&diff, &expansion, Some(&old));
        assert_eq!(layout.expanders(1), Expanders::None);
        let rows = describe(&diff, &layout, false);
        assert_eq!(rows.iter().filter(|r| r.starts_with("@@")).count(), 1);
        // The end: l63..l80 below, new numbers one further.
        let mut whole = Expansion::default();
        whole.set_whole(true);
        let layout = DiffLayout::build(&diff, &whole, Some(&old));
        let rows = describe(&diff, &layout, false);
        assert_eq!(rows.last().unwrap(), "~80/81");
        // Every old line once, plus the two added lines.
        assert_eq!(rows.len(), 82);
        assert!(!layout.has_hidden());
        assert_eq!(layout.max_line_number(), 81);
        assert_eq!(rows[0], "~1/1");
    }

    #[test]
    fn split_rows_follow_the_same_runs() {
        let diff = parse_diff(DIFF).unwrap();
        let old = old();
        let mut whole = Expansion::default();
        whole.set_whole(true);
        let layout = DiffLayout::build(&diff, &whole, Some(&old));
        let rows = describe(&diff, &layout, true);
        assert_eq!(rows[0], "~1/1");
        // Hunk 1's rows skip its header row (row 0).
        assert_eq!(rows[1], "row 1");
        assert_eq!(rows.last().unwrap(), "~40/40");
        assert_eq!(layout.row_count(true), 40);
    }

    #[test]
    fn last_hunk_short_of_context_ends_the_file() {
        let diff = parse_diff(
            b"diff --git a/f b/f
--- a/f
+++ b/f
@@ -1,2 +1,2 @@
 a
-b
+B
",
        )
        .unwrap();
        let layout = DiffLayout::build(&diff, &Expansion::default(), None);
        assert!(!layout.has_hidden());
        assert_eq!(layout.row_count(false), diff.line_count());
    }

    #[test]
    fn a_rename_without_edits_shows_its_file_only_when_whole() {
        let mut diff = parse_diff(
            b"diff --git a/a.txt b/b.txt\nsimilarity index 100%\nrename from a.txt\nrename to b.txt\n",
        )
        .unwrap();
        let closed = DiffLayout::build(&diff, &Expansion::default(), None);
        assert_eq!(closed.row_count(false), 0);
        assert!(!closed.has_hidden(), "no old blob: nothing to show");
        diff.header.old_oid = Some("1111111".into());
        let unread = DiffLayout::build(&diff, &Expansion::default(), None);
        assert!(unread.has_hidden());
        assert_eq!(unread.row_count(false), 0);
        let old = old();
        let read = DiffLayout::build(&diff, &Expansion::default(), Some(&old));
        assert_eq!(read.hidden_lines(0), Some(40));
        let mut whole = Expansion::default();
        whole.set_whole(true);
        let open = DiffLayout::build(&diff, &whole, Some(&old));
        assert_eq!(open.row_count(false), 40);
        assert_eq!(open.row_count(true), 40);
        assert!(!open.has_hidden());
        assert_eq!(
            open.row(false, 0),
            Some(LayoutRow::Hidden { old: 1, new: 1 })
        );
        assert_eq!(open.max_line_number(), 40);
    }

    #[test]
    fn old_file_lines() {
        let old = OldFile::new("x", b"a\r\nb\n\nlast".to_vec());
        assert_eq!(old.line_count(), 4);
        assert_eq!(old.line(1), Some(&b"a\r"[..]));
        assert_eq!(old.line(3), Some(&b""[..]));
        assert_eq!(old.line(4), Some(&b"last"[..]));
        assert_eq!(old.line(5), None);
        assert_eq!(old.line(0), None);
        assert_eq!(OldFile::new("e", Vec::new()).line_count(), 0);
    }
}
