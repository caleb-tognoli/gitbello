//! An unsaved edit of a working-copy file: the text typed into it, kept in
//! core ([`Draft`]) whatever views show the file. A view that shows a diff
//! has a [`DraftBase`] (the blob its diff compares with, or nothing for a
//! new file) and diffs the text against it in memory as it changes, the way
//! `git diff` would print it once saved (see [`xdiff`]).
//!
//! Lines keep their own endings, so a file with mixed endings, a BOM or no
//! final newline saves back byte for byte where it was not edited. A new
//! line break takes the file's most common ending. Positions are
//! `(line, column)`: 0-based lines and display columns, tabs expanded to
//! [`TAB_WIDTH`] as the diff view draws them.
//!
//! The text is the editor's model, a list of lines split at every line
//! break: a file ending in a newline has an empty last line, which no diff
//! row shows (git has no record for it).

mod comments;
pub mod xdiff;
mod xhistogram;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::diff::find::FindQuery;
use crate::diff::{looks_binary, parse_diff, DiffHeader, FileDiff, TAB_WIDTH};

/// Files larger than this stay read-only.
pub const MAX_DRAFT_BYTES: usize = 4 * 1024 * 1024;

/// Undo steps kept.
const MAX_UNDO: usize = 1000;

/// Typing after a pause this long starts a new undo step.
const GROUP_PAUSE: Duration = Duration::from_millis(1000);

const BOM: &str = "\u{feff}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftError {
    /// Not UTF-8, or binary.
    NotText,
    TooLarge,
    /// The file or its base could not be read.
    Unreadable,
    /// The worktree's unsaved edits are at their limit: another file takes
    /// none until some are saved or discarded.
    NoRoom,
}

impl DraftError {
    /// The reason, as the diff view shows it (an English translation key).
    pub fn message(self) -> &'static str {
        match self {
            Self::NotText => "Only UTF-8 text files can be edited here",
            Self::TooLarge => "Too large to edit here",
            Self::Unreadable => "The file could not be read",
            Self::NoRoom => "Save some files first: unsaved edits fill 256 MB",
        }
    }
}

/// A line's ending; only the last line has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Lf,
    CrLf,
    None,
}

impl Ending {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Lf => b"\n",
            Self::CrLf => b"\r\n",
            Self::None => b"",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    text: String,
    ending: Ending,
}

/// What an edit was, for grouping undo steps as VS Code does: typed
/// characters merge into one step, and so do deleted ones, until a pause,
/// a caret jump, a new line or a switch between typing and deleting;
/// everything else is a step of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    Type,
    Delete,
    Paste,
    Cut,
    Other,
}

/// A caret: `(line, display column)`.
pub type Caret = (usize, usize);

/// Lines `first..first + count` replaced by `lines`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    first: usize,
    count: usize,
    lines: Vec<Line>,
}

/// One undo step: the edits that take it back, in the order they were
/// made (undo applies them last first), and the caret before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    kind: EditKind,
    edits: Vec<Edit>,
    before: Caret,
    after: Caret,
    at: Instant,
}

/// A change of the text to take back ([`Draft::put_back`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutBack {
    /// The line it starts at.
    pub first: usize,
    /// The lines it stands for, as they were when it was found.
    pub found: Vec<String>,
    /// The lines that take their place, with their own endings.
    pub lines: Vec<(String, Ending)>,
    /// The ending the line before them has where they come from.
    pub before: Option<Ending>,
    pub caret: Caret,
}

/// What a read of the file on disk found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskChange {
    /// The file holds what the draft last read or wrote.
    Same,
    /// It changed and the draft had no unsaved edits: the draft now holds
    /// the new text (an undo step).
    Followed,
    /// It changed under unsaved edits: the draft keeps them, and saving
    /// needs Overwrite (or Reload drops them).
    Conflict,
}

/// The text of one file, unsaved edits and undo history included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    path: PathBuf,
    lines: Vec<Line>,
    bom: bool,
    /// The ending new line breaks get.
    eol: Ending,
    /// What the file held when last read or written.
    disk: Vec<u8>,
    dirty: bool,
    /// The file changed on disk under unsaved edits.
    conflict: bool,
    indent_unit: String,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The last undo step can take more typing or deleting.
    group_open: bool,
    /// Matches the last [`Draft::replace_found`] replaced.
    last_replaced: usize,
}

/// What one view diffs a [`Draft`] against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftBase {
    header: DiffHeader,
    bytes: Vec<u8>,
    /// git compares the file with CRLF endings turned into LF (autocrlf or
    /// a `text` attribute), so the diff does too.
    clean_crlf: bool,
    /// The unedited file's diff equals the diff git printed.
    matches_git: bool,
    options: xdiff::Options,
}

impl DraftBase {
    /// The base `bytes` with `header` (from the diff git printed, `git` when
    /// it is at hand: with `file`, the file git read, it tells whether git
    /// turns CRLF endings into LF before comparing), diffed by `algorithm`,
    /// the one git ran; `None` when git ran one the draft has no port of
    /// (patience), so it cannot match git and diffs with Myers.
    pub fn new(
        header: DiffHeader,
        bytes: &[u8],
        file: &Draft,
        git: Option<&FileDiff>,
        algorithm: Option<xdiff::Algorithm>,
    ) -> Result<Self, DraftError> {
        check_base(bytes)?;
        let mut base = Self {
            header,
            bytes: bytes.to_vec(),
            clean_crlf: false,
            matches_git: true,
            options: xdiff::Options {
                algorithm: algorithm.unwrap_or_default(),
                ..xdiff::Options::default()
            },
        };
        if git.is_some() && algorithm.is_none() {
            base.matches_git = false;
        } else if let Some(git) = git {
            // The counts are the runtime's, set on git's diff alone.
            let same = |base: &Self| {
                let mut diff = file.diff(base);
                diff.counts = git.counts;
                diff == *git
            };
            base.matches_git = same(&base);
            if !base.matches_git && file.lines.iter().any(|l| l.ending == Ending::CrLf) {
                base.clean_crlf = true;
                base.matches_git = same(&base);
                if !base.matches_git {
                    base.clean_crlf = false;
                }
            }
            // git before 2.54 left histogram's shifted groups alone.
            if !base.matches_git && base.options.algorithm == xdiff::Algorithm::Histogram {
                base.options.rediff_shifted = false;
                base.matches_git = same(&base);
                if !base.matches_git {
                    base.options.rediff_shifted = true;
                }
            }
        }
        Ok(base)
    }

    /// Another blob to compare with (a commit, a checkout).
    pub fn set(&mut self, header: DiffHeader, bytes: &[u8]) -> Result<(), DraftError> {
        check_base(bytes)?;
        self.header = header;
        self.bytes = bytes.to_vec();
        Ok(())
    }

    pub fn header(&self) -> &DiffHeader {
        &self.header
    }

    /// The blob's bytes (empty for a new file).
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Whether the unedited file diffed exactly as git did (false for a
    /// file with a custom diff driver or algorithm, or a clean filter).
    pub fn matches_git(&self) -> bool {
        self.matches_git
    }
}

fn check_base(bytes: &[u8]) -> Result<(), DraftError> {
    if bytes.len() > MAX_DRAFT_BYTES {
        return Err(DraftError::TooLarge);
    }
    if looks_binary(bytes) {
        return Err(DraftError::NotText);
    }
    Ok(())
}

/// The text of `bytes` as lines, with whether it starts with a BOM.
fn split(bytes: &[u8]) -> Result<(Vec<Line>, bool), DraftError> {
    let text = std::str::from_utf8(bytes).map_err(|_| DraftError::NotText)?;
    if text.contains('\0') {
        return Err(DraftError::NotText);
    }
    let bom = text.starts_with(BOM);
    let text = text.strip_prefix(BOM).unwrap_or(text);
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('\n') {
        let piece = &rest[..at];
        let (text, ending) = match piece.strip_suffix('\r') {
            Some(text) => (text, Ending::CrLf),
            None => (piece, Ending::Lf),
        };
        lines.push(Line {
            text: text.to_owned(),
            ending,
        });
        rest = &rest[at + 1..];
    }
    lines.push(Line {
        text: rest.to_owned(),
        ending: Ending::None,
    });
    Ok((lines, bom))
}

/// The more common ending of `lines` (LF on a tie).
fn common_ending(lines: &[Line]) -> Ending {
    let crlf = lines.iter().filter(|l| l.ending == Ending::CrLf).count();
    let lf = lines.iter().filter(|l| l.ending == Ending::Lf).count();
    if crlf > lf {
        Ending::CrLf
    } else {
        Ending::Lf
    }
}

/// The file's indent: a tab when more lines start with a tab than with a
/// space, else the smallest indent of space-indented lines (2 to 8, 4 when
/// none is).
fn detect_indent(lines: &[Line]) -> String {
    let tabs = lines.iter().filter(|l| l.text.starts_with('\t')).count();
    let spaced: Vec<usize> = lines
        .iter()
        .filter(|l| l.text.starts_with(' ') && !l.text.trim().is_empty())
        .map(|l| l.text.len() - l.text.trim_start_matches(' ').len())
        .collect();
    if tabs > 0 && tabs >= spaced.len() {
        return "\t".to_owned();
    }
    let width = spaced
        .iter()
        .copied()
        .filter(|&w| w >= 2)
        .min()
        .unwrap_or(4)
        .min(8);
    " ".repeat(width)
}

/// Byte index in `line` of display column `column` (tabs expanded); a
/// column inside a tab lands after it.
fn byte_at(line: &str, column: usize) -> usize {
    if is_plain(line) {
        return column.min(line.len());
    }
    let mut shown = 0;
    for (index, ch) in line.char_indices() {
        if shown >= column {
            return index;
        }
        shown += char_width(ch, shown);
    }
    line.len()
}

/// Whether every byte of `line` is a column: a minified line of megabytes is
/// placed without walking it.
fn is_plain(line: &str) -> bool {
    line.is_ascii() && !line.as_bytes().contains(&b'\t')
}

fn char_width(ch: char, shown: usize) -> usize {
    if ch == '\t' {
        TAB_WIDTH - shown % TAB_WIDTH
    } else {
        1
    }
}

fn display_width(line: &str) -> usize {
    if is_plain(line) {
        return line.len();
    }
    let mut shown = 0;
    for ch in line.chars() {
        shown += char_width(ch, shown);
    }
    shown
}

/// Bytes from the start of `text` to after its first character, or past the
/// blanks and the run of one [`class`] it starts with (`word`).
fn step_right(text: &str, word: bool) -> Option<usize> {
    let first = text.chars().next()?;
    if !word {
        return Some(first.len_utf8());
    }
    let run = text.trim_start_matches(|c| class(c) == 0);
    let kind = run.chars().next().map(class);
    let rest = run.trim_start_matches(|c| Some(class(c)) == kind);
    Some(text.len() - rest.len())
}

/// [`step_right`] from the end of `text` leftwards.
fn step_left(text: &str, word: bool) -> Option<usize> {
    let last = text.chars().next_back()?;
    if !word {
        return Some(last.len_utf8());
    }
    let run = text.trim_end_matches(|c| class(c) == 0);
    let kind = run.chars().next_back().map(class);
    let rest = run.trim_end_matches(|c| Some(class(c)) == kind);
    Some(text.len() - rest.len())
}

/// A character's class for word moves: space, word or punctuation.
fn class(ch: char) -> u8 {
    if ch.is_whitespace() {
        0
    } else if ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

impl Draft {
    /// A draft of `working` (the file's bytes).
    pub fn new(path: &Path, working: &[u8]) -> Result<Self, DraftError> {
        if working.len() > MAX_DRAFT_BYTES {
            return Err(DraftError::TooLarge);
        }
        let (lines, bom) = split(working)?;
        Ok(Self {
            path: path.to_path_buf(),
            eol: common_ending(&lines),
            indent_unit: detect_indent(&lines),
            lines,
            bom,
            disk: working.to_vec(),
            dirty: false,
            conflict: false,
            undo: Vec::new(),
            redo: Vec::new(),
            group_open: false,
            last_replaced: 0,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The file changed on disk under unsaved edits.
    pub fn has_conflict(&self) -> bool {
        self.conflict
    }

    /// Lines a diff row can show: the empty line after a final newline is
    /// not one.
    pub fn line_count(&self) -> usize {
        let n = self.lines.len();
        if n > 0 && self.lines[n - 1].text.is_empty() && !(n == 1 && self.bom) {
            n - 1
        } else {
            n
        }
    }

    pub fn line_text(&self, line: usize) -> &str {
        self.lines.get(line).map_or("", |l| l.text.as_str())
    }

    /// The text between two positions, line breaks as `\n`.
    pub fn range_text(&self, from: Caret, to: Caret) -> String {
        let (from, to) = self.order(from, to);
        if from.0 == to.0 {
            let text = self.line_text(from.0);
            return text[byte_at(text, from.1)..byte_at(text, to.1)].to_owned();
        }
        let first = self.line_text(from.0);
        let mut out = first[byte_at(first, from.1)..].to_owned();
        for line in from.0 + 1..to.0 {
            out.push('\n');
            out.push_str(self.line_text(line));
        }
        let last = self.line_text(to.0);
        out.push('\n');
        out.push_str(&last[..byte_at(last, to.1)]);
        out
    }

    /// What one indent level types: a tab or spaces, as the file indents.
    pub fn indent_unit(&self) -> &str {
        &self.indent_unit
    }

    /// The display column a caret at `column` of `line` snaps to (a column
    /// inside a tab moves past it, one past the end to the end).
    pub fn snap(&self, line: usize, column: usize) -> usize {
        let text = self.line_text(line);
        display_width(&text[..byte_at(text, column)])
    }

    /// The display width of `line`.
    pub fn line_width(&self, line: usize) -> usize {
        display_width(self.line_text(line))
    }

    /// The caret position nearest display column `column` of `line`: inside a
    /// tab, the nearer of its two ends (the left one on a tie).
    pub fn nearest(&self, line: usize, column: usize) -> usize {
        let after = self.snap(line, column);
        if after <= column {
            return after;
        }
        let before = self.char_start(line, after);
        if after - column < column - before {
            after
        } else {
            before
        }
    }

    /// The column where the character ending at display column `end` starts.
    fn char_start(&self, line: usize, end: usize) -> usize {
        let text = self.line_text(line);
        let at = byte_at(text, end);
        match text[..at].chars().next_back() {
            Some(ch) => display_width(&text[..at - ch.len_utf8()]),
            None => 0,
        }
    }

    /// Where the caret at `column` of `line` goes one character (or `word`,
    /// one word) right (`forward`) or left; `None` at the line's end or start.
    pub fn step(&self, line: usize, column: usize, forward: bool, word: bool) -> Option<usize> {
        let text = self.line_text(line);
        let at = byte_at(text, column);
        let to = if forward {
            step_right(&text[at..], word)? + at
        } else {
            at - step_left(&text[..at], word)?
        };
        Some(display_width(&text[..to]))
    }

    /// The blanks `line` starts with, up to display column `column`.
    pub fn indent_before(&self, line: usize, column: usize) -> &str {
        let text = self.line_text(line);
        let blanks = text.len() - text.trim_start_matches([' ', '\t']).len();
        &text[..byte_at(text, column).min(blanks)]
    }

    /// The bytes to write: each line with its own ending, the BOM kept.
    pub fn file_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.disk.len() + 16);
        if self.bom {
            out.extend_from_slice(BOM.as_bytes());
        }
        for line in &self.lines {
            out.extend_from_slice(line.text.as_bytes());
            out.extend_from_slice(line.ending.bytes());
        }
        out
    }

    /// What the file held when last read or written.
    pub fn disk_bytes(&self) -> &[u8] {
        &self.disk
    }

    /// The bytes of its text.
    pub fn text_len(&self) -> usize {
        let bom = if self.bom { BOM.len() } else { 0 };
        let lines = self.lines.iter();
        bom + lines
            .map(|l| l.text.len() + l.ending.bytes().len())
            .sum::<usize>()
    }

    /// About how many bytes it takes: its text, the file's and its undo
    /// history.
    pub fn heap_bytes(&self) -> usize {
        let lines = |lines: &[Line]| -> usize {
            lines
                .iter()
                .map(|l| std::mem::size_of::<Line>() + l.text.len())
                .sum()
        };
        let steps = self.undo.iter().chain(&self.redo);
        let steps: usize = steps
            .flat_map(|step| &step.edits)
            .map(|edit| std::mem::size_of::<Edit>() + lines(&edit.lines))
            .sum();
        lines(&self.lines) + self.disk.len() + steps
    }

    fn same_as_disk(&self) -> bool {
        self.is_text(&self.disk)
    }

    /// Whether it would be written as `bytes`.
    pub fn is_text(&self, bytes: &[u8]) -> bool {
        let mut rest = bytes;
        let mut take = |bytes: &[u8]| -> bool {
            match rest.strip_prefix(bytes) {
                Some(tail) => {
                    rest = tail;
                    true
                }
                None => false,
            }
        };
        if self.bom && !take(BOM.as_bytes()) {
            return false;
        }
        for line in &self.lines {
            if !take(line.text.as_bytes()) || !take(line.ending.bytes()) {
                return false;
            }
        }
        rest.is_empty()
    }

    /// The draft against `base`, as `git diff` would print it, parsed.
    pub fn diff(&self, base: &DraftBase) -> FileDiff {
        let mut new = Vec::with_capacity(self.disk.len() + 16);
        let mut ends = Vec::with_capacity(self.lines.len());
        let shown = self.line_count();
        for (i, line) in self.lines[..shown].iter().enumerate() {
            if i == 0 && self.bom {
                new.extend_from_slice(BOM.as_bytes());
            }
            new.extend_from_slice(line.text.as_bytes());
            let ending = match line.ending {
                Ending::CrLf if base.clean_crlf => Ending::Lf,
                ending => ending,
            };
            new.extend_from_slice(ending.bytes());
            ends.push(new.len());
        }
        let mut records: Vec<&[u8]> = Vec::with_capacity(ends.len());
        let mut start = 0;
        for end in ends {
            records.push(&new[start..end]);
            start = end;
        }
        let old = xdiff::records(&base.bytes);
        let text = xdiff::unified(&old, &records, &base.options);
        let mut diff = parse_diff(&text).unwrap_or_default();
        diff.header = base.header.clone();
        diff
    }

    fn order(&self, a: Caret, b: Caret) -> (Caret, Caret) {
        let last = self.lines.len() - 1;
        let clamp = |c: Caret| if c.0 > last { (last, usize::MAX) } else { c };
        let (a, b) = (clamp(a), clamp(b));
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }

    /// Replaces lines `first..=last` with `lines`; the edit that takes it
    /// back.
    fn splice(&mut self, first: usize, last: usize, lines: Vec<Line>) -> Edit {
        let count = lines.len();
        let old: Vec<Line> = self.lines.splice(first..=last, lines).collect();
        Edit {
            first,
            count,
            lines: old,
        }
    }

    fn apply(&mut self, edit: Edit) -> Edit {
        let end = (edit.first + edit.count).min(self.lines.len());
        let count = edit.lines.len();
        let old: Vec<Line> = self.lines.splice(edit.first..end, edit.lines).collect();
        if self.lines.is_empty() {
            self.lines.push(Line {
                text: String::new(),
                ending: Ending::None,
            });
        }
        Edit {
            first: edit.first,
            count,
            lines: old,
        }
    }

    fn record(
        &mut self,
        kind: EditKind,
        edit: Edit,
        before: Caret,
        after: Caret,
        now: Instant,
        newline: bool,
    ) {
        let merge = self.group_open
            && !newline
            && matches!(kind, EditKind::Type | EditKind::Delete)
            && self.undo.last().is_some_and(|last| {
                last.kind == kind
                    && last.after == before
                    && now.saturating_duration_since(last.at) < GROUP_PAUSE
            });
        if merge {
            if let Some(last) = self.undo.last_mut() {
                last.edits.push(edit);
                last.after = after;
                last.at = now;
            }
        } else {
            self.undo.push(Step {
                kind,
                edits: vec![edit],
                before,
                after,
                at: now,
            });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.group_open = matches!(kind, EditKind::Type | EditKind::Delete);
        self.redo.clear();
        self.changed();
    }

    fn changed(&mut self) {
        self.dirty = !self.same_as_disk();
    }

    /// Replaces the text from `from` to `to` with `text` (line breaks in any
    /// ending: they take the file's); returns the caret after it.
    ///
    /// Enter at the very end of a file without a final newline gives it one:
    /// the caret's new line is one the rows can show ([`Draft::line_count`]).
    pub fn replace(
        &mut self,
        from: Caret,
        to: Caret,
        text: &str,
        kind: EditKind,
        now: Instant,
    ) -> Caret {
        let before = to;
        self.edit(from, to, text, kind, now, before)
    }

    fn edit(
        &mut self,
        from: Caret,
        to: Caret,
        text: &str,
        kind: EditKind,
        now: Instant,
        before: Caret,
    ) -> Caret {
        let (from, to) = self.order(from, to);
        let head_line = &self.lines[from.0];
        let head = head_line.text[..byte_at(&head_line.text, from.1)].to_owned();
        let tail_line = &self.lines[to.0];
        let tail = tail_line.text[byte_at(&tail_line.text, to.1)..].to_owned();
        let tail_ending = tail_line.ending;
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let pieces: Vec<&str> = text.split('\n').collect();
        let last = pieces.len() - 1;
        let mut lines = Vec::with_capacity(pieces.len());
        for (i, piece) in pieces.iter().enumerate() {
            let mut line = if i == 0 { head.clone() } else { String::new() };
            line.push_str(piece);
            lines.push(Line {
                text: line,
                ending: self.eol,
            });
        }
        let after = (from.0 + last, display_width(&lines[last].text));
        lines[last].text.push_str(&tail);
        lines[last].ending = tail_ending;
        let at_end = to.0 + 1 == self.lines.len() && lines[last].text.is_empty();
        if kind == EditKind::Type && last > 0 && at_end {
            lines[last].ending = self.eol;
            lines.push(Line {
                text: String::new(),
                ending: tail_ending,
            });
        }
        if lines[..] == self.lines[from.0..=to.0] {
            return after;
        }
        let edit = self.splice(from.0, to.0, lines);
        self.record(kind, edit, before, after, now, last > 0);
        after
    }

    /// Deletes the character (or, with `word`, the word) before the caret,
    /// or after it with `forward`; at a line's end it joins the lines (a
    /// step of its own). Returns the caret.
    pub fn delete(&mut self, caret: Caret, forward: bool, word: bool, now: Instant) -> Caret {
        let line = caret.0.min(self.lines.len() - 1);
        let text = &self.lines[line].text;
        let at = byte_at(text, caret.1);
        let col = display_width(&text[..at]);
        let here = (line, col);
        if forward {
            if at == text.len() {
                if line + 1 >= self.lines.len() {
                    return here;
                }
                return self.edit(here, (line + 1, 0), "", EditKind::Other, now, here);
            }
            let end = if word {
                let mut chars = text[at..].char_indices().peekable();
                let mut end = text.len() - at;
                while let Some(&(_, ch)) = chars.peek() {
                    if class(ch) != 0 {
                        break;
                    }
                    chars.next();
                }
                if let Some(&(i, ch)) = chars.peek() {
                    let kind = class(ch);
                    end = i;
                    for (j, ch) in chars {
                        if class(ch) != kind {
                            end = j;
                            break;
                        }
                        end = j + ch.len_utf8();
                    }
                }
                at + end
            } else {
                at + text[at..].chars().next().map_or(0, char::len_utf8)
            };
            let to = (line, display_width(&text[..end]));
            let kind = if word {
                EditKind::Other
            } else {
                EditKind::Delete
            };
            return self.edit(here, to, "", kind, now, here);
        }
        if at == 0 {
            if line == 0 {
                return here;
            }
            let prev = (line - 1, self.line_width(line - 1));
            return self.edit(prev, here, "", EditKind::Other, now, here);
        }
        let start = if word {
            let mut start = at;
            let mut chars = text[..at].char_indices().rev().peekable();
            while let Some(&(i, ch)) = chars.peek() {
                if class(ch) != 0 {
                    break;
                }
                start = i;
                chars.next();
            }
            if let Some(&(_, ch)) = chars.peek() {
                let kind = class(ch);
                for (i, ch) in chars {
                    if class(ch) != kind {
                        break;
                    }
                    start = i;
                }
            }
            start
        } else {
            text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
        };
        let from = (line, display_width(&text[..start]));
        let kind = if word {
            EditKind::Other
        } else {
            EditKind::Delete
        };
        self.edit(from, here, "", kind, now, here)
    }

    /// Moves lines `first..=last` up or down by one, their endings staying
    /// where they are (so the final newline does too). Returns the moved
    /// range, or `None` at the edge.
    pub fn move_lines(
        &mut self,
        first: usize,
        last: usize,
        up: bool,
        caret: Caret,
        now: Instant,
    ) -> Option<(usize, usize)> {
        let shown = self.line_count();
        let (first, last) = (first.min(last), first.max(last));
        if last >= shown || (up && first == 0) || (!up && last + 1 >= shown) {
            return None;
        }
        let (lo, hi) = if up {
            (first - 1, last)
        } else {
            (first, last + 1)
        };
        let mut texts: Vec<String> = self.lines[lo..=hi].iter().map(|l| l.text.clone()).collect();
        if up {
            texts.rotate_left(1);
        } else {
            texts.rotate_right(1);
        }
        let lines: Vec<Line> = texts
            .into_iter()
            .zip(self.lines[lo..=hi].iter().map(|l| l.ending))
            .map(|(text, ending)| Line { text, ending })
            .collect();
        let edit = self.splice(lo, hi, lines);
        let moved = if up {
            (first - 1, last - 1)
        } else {
            (first + 1, last + 1)
        };
        let after = (if up { caret.0 - 1 } else { caret.0 + 1 }, caret.1);
        self.record(EditKind::Other, edit, caret, after, now, false);
        Some(moved)
    }

    /// Copies lines `first..=last` below themselves (Shift+Alt+Up/Down);
    /// with `up` the caret stays on the upper copy, otherwise it moves onto
    /// the lower one. Returns the caret, or `None` past the shown lines.
    pub fn duplicate_lines(
        &mut self,
        first: usize,
        last: usize,
        up: bool,
        caret: Caret,
        now: Instant,
    ) -> Option<Caret> {
        let (first, last) = (first.min(last), first.max(last));
        if last >= self.line_count() {
            return None;
        }
        let copies = self.lines[first..=last].to_vec();
        let mut lines = copies.clone();
        // The last line of a file without a final newline gets one before
        // its copy, which keeps the missing newline.
        if let Some(line) = lines.last_mut() {
            if line.ending == Ending::None {
                line.ending = self.eol;
            }
        }
        lines.extend(copies);
        let edit = self.splice(first, last, lines);
        let count = last - first + 1;
        let after = if up {
            caret
        } else {
            (caret.0 + count, caret.1)
        };
        self.record(EditKind::Other, edit, caret, after, now, false);
        Some(after)
    }

    /// Deletes lines `first..=last` whole, line breaks included
    /// (Ctrl+Shift+K). The caret stays at its column on the line that took
    /// their place, or the line above when they were the last. Returns the
    /// caret, or `None` without shown lines.
    pub fn delete_lines(
        &mut self,
        first: usize,
        last: usize,
        caret: Caret,
        now: Instant,
    ) -> Option<Caret> {
        let shown = self.line_count();
        if shown == 0 {
            return None;
        }
        let (first, last) = (
            first.min(last).min(shown - 1),
            first.max(last).min(shown - 1),
        );
        let edit = if last + 1 < self.lines.len() {
            self.splice(first, last, Vec::new())
        } else if first > 0 {
            // The file's last line, without a final newline: the line above
            // loses its newline instead.
            let mut above = self.lines[first - 1].clone();
            above.ending = Ending::None;
            self.splice(first - 1, last, vec![above])
        } else {
            self.splice(
                first,
                last,
                vec![Line {
                    text: String::new(),
                    ending: Ending::None,
                }],
            )
        };
        let line = if first >= self.line_count() {
            first.saturating_sub(1)
        } else {
            first
        };
        let after = (line, caret.1.min(self.line_width(line)));
        self.record(EditKind::Other, edit, caret, after, now, false);
        Some(after)
    }

    /// Puts a change's lines back (one undo step); the caret goes to the
    /// first of them. They take the file's ending when it has one kind, and
    /// keep their own otherwise; at the end of the file its last line ends
    /// as theirs did. `None` when the text no longer has the change.
    pub fn put_back(&mut self, change: &PutBack, now: Instant) -> Option<Caret> {
        let shown = self.line_count();
        let (first, end) = (change.first, change.first + change.found.len());
        let here = self.lines[..shown].get(first..end)?;
        if !here.iter().map(|l| &l.text).eq(&change.found) {
            return None;
        }
        let has = |ending| self.lines.iter().any(|l| l.ending == ending);
        let only = match (has(Ending::Lf), has(Ending::CrLf)) {
            (true, false) => Some(Ending::Lf),
            (false, true) => Some(Ending::CrLf),
            _ => None,
        };
        let line_break = |own: Ending| match (only, own) {
            (Some(only), _) => only,
            (None, Ending::None) => self.eol,
            (None, own) => own,
        };
        let put = change.lines.iter().map(|(text, ending)| Line {
            text: text.clone(),
            ending: line_break(*ending),
        });
        let mut lines: Vec<Line> = put.collect();
        let mut from = first;
        let mut to = end;
        if end == shown {
            to = self.lines.len();
            let last = change.lines.last().map(|(_, ending)| *ending);
            let ends = last.or(change.before).unwrap_or(Ending::None);
            if let Some(at) = first.checked_sub(1) {
                let mut above = self.lines[at].clone();
                if above.ending == Ending::None {
                    above.ending = line_break(change.before.unwrap_or(Ending::None));
                }
                lines.insert(0, above);
                from = at;
            }
            match lines.last_mut() {
                Some(line) if ends == Ending::None => line.ending = Ending::None,
                _ => lines.push(Line {
                    text: String::new(),
                    ending: Ending::None,
                }),
            }
        }
        let count = lines.len();
        let edit = Edit {
            first: from,
            count,
            lines: self.lines.splice(from..to, lines).collect(),
        };
        let after = (first.min(self.line_count().max(1) - 1), 0);
        self.record(EditKind::Other, edit, change.caret, after, now, true);
        Some(after)
    }

    /// Indents (or outdents) lines `first..=last` by one level; blank lines
    /// are left alone. Returns each line's change in display width.
    pub fn indent_lines(
        &mut self,
        first: usize,
        last: usize,
        outdent: bool,
        caret: Caret,
        now: Instant,
    ) -> Vec<isize> {
        let (first, last) = (first.min(last), first.max(last).min(self.lines.len() - 1));
        let mut lines = self.lines[first..=last].to_vec();
        let mut deltas = Vec::with_capacity(lines.len());
        let unit_width = if self.indent_unit == "\t" {
            TAB_WIDTH
        } else {
            self.indent_unit.len()
        };
        for line in &mut lines {
            let width = display_width(&line.text) as isize;
            if outdent {
                if line.text.starts_with('\t') {
                    line.text.remove(0);
                } else {
                    let spaces = line.text.len() - line.text.trim_start_matches(' ').len();
                    line.text.drain(..spaces.min(unit_width));
                }
            } else if !line.text.trim().is_empty() {
                line.text.insert_str(0, &self.indent_unit);
            }
            deltas.push(display_width(&line.text) as isize - width);
        }
        if deltas.iter().all(|&d| d == 0) {
            return deltas;
        }
        let edit = self.splice(first, last, lines);
        let shift = deltas
            .get(caret.0.saturating_sub(first))
            .copied()
            .unwrap_or(0);
        let after = (caret.0, (caret.1 as isize + shift).max(0) as usize);
        self.record(EditKind::Other, edit, caret, after, now, false);
        deltas
    }

    /// Comments lines `first..=last` in the file's language, or uncomments
    /// them when they all are comments (see [`comments::toggle`]). The caret
    /// stays on its text. `None` when nothing changes.
    pub fn toggle_comment(
        &mut self,
        first: usize,
        last: usize,
        caret: Caret,
        now: Instant,
    ) -> Option<Caret> {
        let shown = self.line_count();
        let (first, last) = (first.min(last), first.max(last).min(shown.max(1) - 1));
        if first > last {
            return None;
        }
        let top = self.lines.first().map(|l| l.text.as_str());
        let language = crate::highlight::detect(&self.path, top)?;
        let mut lines = self.lines[first..=last].to_vec();
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        let toggled = comments::toggle(&texts, language.comments())?;
        let mut after = caret;
        if let Some(line) = caret.0.checked_sub(first).and_then(|at| toggled.get(at)) {
            let byte = byte_at(&lines[caret.0 - first].text, caret.1);
            after.1 = display_width(&line.text[..line.carry(byte)]);
        }
        for (line, new) in lines.iter_mut().zip(toggled) {
            line.text = new.text;
        }
        let edit = self.splice(first, last, lines);
        self.record(EditKind::Other, edit, caret, after, now, false);
        Some(after)
    }

    /// Pastes whole lines (copied without a selection) as new lines below
    /// `caret`'s line; the caret moves onto the last pasted line, at its
    /// column where that line is long enough.
    pub fn paste_lines(&mut self, caret: Caret, text: &str, now: Instant) -> Caret {
        let text = text.replace("\r\n", "\n");
        let body = text.strip_suffix('\n').unwrap_or(&text);
        let line = caret.0.min(self.line_count().max(1) - 1);
        let end = (line, self.line_width(line));
        let added = body.matches('\n').count() + 1;
        let last = display_width(body.rsplit('\n').next().unwrap_or(""));
        let after = (line + added, caret.1.min(last));
        self.edit(end, end, &format!("\n{body}"), EditKind::Paste, now, caret);
        if let Some(step) = self.undo.last_mut() {
            step.after = after;
        }
        after
    }

    /// Replaces `query`'s matches with `template` (see
    /// [`FindQuery::replace_in`]): the one on `at`'s line between its
    /// display columns, or every one in the file's lines. One undo step;
    /// a replacement may break its line in two (`\n` in a regex's). Returns
    /// how many it replaced and the caret after the last one (`caret` when
    /// none).
    pub fn replace_found(
        &mut self,
        query: &FindQuery,
        template: &str,
        at: Option<(usize, u32, u32)>,
        caret: Caret,
        now: Instant,
    ) -> (usize, Caret) {
        self.replace_found_outside(query, template, at, caret, now, &[])
    }

    /// [`Draft::replace_found`] leaving the lines of `keep` (first and
    /// last line of each range) as they are: replacing every match skips
    /// them (a conflict's blocks).
    pub fn replace_found_outside(
        &mut self,
        query: &FindQuery,
        template: &str,
        at: Option<(usize, u32, u32)>,
        caret: Caret,
        now: Instant,
        keep: &[(usize, usize)],
    ) -> (usize, Caret) {
        let (count, after) = self.replace_matches(query, template, at, caret, now, keep);
        self.last_replaced = count;
        (count, after)
    }

    /// Matches the last [`Draft::replace_found`] replaced.
    pub fn last_replaced(&self) -> usize {
        self.last_replaced
    }

    fn replace_matches(
        &mut self,
        query: &FindQuery,
        template: &str,
        at: Option<(usize, u32, u32)>,
        caret: Caret,
        now: Instant,
        keep: &[(usize, usize)],
    ) -> (usize, Caret) {
        if let Some((line, start, end)) = at {
            let Some(text) = self.lines.get(line).map(|l| l.text.clone()) else {
                return (0, caret);
            };
            let Some(done) = query.replace_in(&text, template, Some((start, end))) else {
                return (0, caret);
            };
            let replacement = &done.text[done.first..done.last];
            let from = (line, start as usize);
            let to = (line, end as usize);
            let after = self.edit(from, to, replacement, EditKind::Other, now, caret);
            return (1, after);
        }
        let shown = self.line_count();
        let mut first = None;
        let mut last = 0;
        let mut count = 0;
        let mut changed: Vec<(usize, crate::diff::find::Replaced)> = Vec::new();
        for (index, line) in self.lines.iter().enumerate().take(shown) {
            if keep.iter().any(|&(s, e)| s <= index && index <= e) {
                continue;
            }
            if let Some(done) = query.replace_in(&line.text, template, None) {
                first.get_or_insert(index);
                last = index;
                count += done.count;
                changed.push((index, done));
            }
        }
        let Some(first) = first else {
            return (0, caret);
        };
        let mut lines = Vec::with_capacity(last - first + 1);
        let mut next = changed.iter().peekable();
        let mut after = caret;
        for index in first..=last {
            let old = &self.lines[index];
            let Some((_, done)) = next.next_if(|(i, _)| *i == index) else {
                lines.push(old.clone());
                continue;
            };
            let pieces: Vec<&str> = done.text.split('\n').collect();
            let end = pieces.len() - 1;
            // The last replacement's end, counted in the line it lands on.
            let mut at = done.last;
            let mut row = lines.len();
            for piece in &pieces[..end] {
                if at <= piece.len() {
                    break;
                }
                at -= piece.len() + 1;
                row += 1;
            }
            for (i, piece) in pieces.iter().enumerate() {
                lines.push(Line {
                    text: (*piece).to_owned(),
                    ending: if i == end { old.ending } else { self.eol },
                });
            }
            let text = &lines[row].text;
            after = (first + row, display_width(&text[..at.min(text.len())]));
        }
        let newline = lines.len() != last - first + 1;
        let edit = self.splice(first, last, lines);
        self.record(EditKind::Other, edit, caret, after, now, newline);
        (count, after)
    }

    /// Takes back the last step; the caret it leaves.
    pub fn undo(&mut self) -> Option<Caret> {
        let step = self.undo.pop()?;
        let mut redo = Vec::with_capacity(step.edits.len());
        for edit in step.edits.into_iter().rev() {
            redo.push(self.apply(edit));
        }
        redo.reverse();
        let caret = step.before;
        self.redo.push(Step {
            edits: redo,
            ..step
        });
        self.group_open = false;
        self.changed();
        Some(caret)
    }

    pub fn redo(&mut self) -> Option<Caret> {
        let step = self.redo.pop()?;
        let mut undo = Vec::with_capacity(step.edits.len());
        for edit in step.edits {
            undo.push(self.apply(edit));
        }
        let caret = step.after;
        self.undo.push(Step {
            edits: undo,
            kind: step.kind,
            before: step.before,
            after: step.after,
            at: step.at,
        });
        self.group_open = false;
        self.changed();
        Some(caret)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The draft was written to disk as `bytes` (or the file reverted to
    /// them by undoing a save).
    pub fn saved(&mut self, bytes: &[u8]) {
        self.disk = bytes.to_vec();
        self.conflict = false;
        self.group_open = false;
        self.changed();
    }

    /// The file on disk now holds `bytes`: follows it when the draft has no
    /// unsaved edits (an undo step), else keeps the edits as a conflict.
    pub fn disk_read(&mut self, bytes: &[u8], now: Instant) -> DiskChange {
        if bytes == self.disk {
            return DiskChange::Same;
        }
        if self.dirty {
            self.conflict = true;
            return DiskChange::Conflict;
        }
        match self.reload(bytes, now) {
            Ok(()) => DiskChange::Followed,
            Err(_) => {
                self.conflict = true;
                DiskChange::Conflict
            }
        }
    }

    /// Replaces the text with the file's `bytes` (Reload): an undo step.
    pub fn reload(&mut self, bytes: &[u8], now: Instant) -> Result<(), DraftError> {
        if bytes.len() > MAX_DRAFT_BYTES {
            return Err(DraftError::TooLarge);
        }
        let (lines, bom) = split(bytes)?;
        self.disk = bytes.to_vec();
        self.conflict = false;
        if bom == self.bom && lines == self.lines {
            self.changed();
            return Ok(());
        }
        self.bom = bom;
        self.eol = common_ending(&lines);
        let last = self.lines.len() - 1;
        let edit = self.splice(0, last, lines);
        self.record(EditKind::Other, edit, (0, 0), (0, 0), now, false);
        self.group_open = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::LineKind;

    fn draft(working: &str) -> Draft {
        Draft::new(Path::new("f.txt"), working.as_bytes()).unwrap()
    }

    fn base(bytes: &str, file: &Draft) -> DraftBase {
        let myers = Some(xdiff::Algorithm::Myers);
        DraftBase::new(DiffHeader::default(), bytes.as_bytes(), file, None, myers).unwrap()
    }

    fn text(d: &Draft) -> String {
        String::from_utf8(d.file_bytes()).unwrap()
    }

    fn at(ms: u64) -> Instant {
        // A fixed origin far enough back for any offset.
        static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *ORIGIN.get_or_init(Instant::now) + Duration::from_millis(ms)
    }

    #[test]
    fn the_caret_steps_and_snaps_by_shown_columns() {
        // `a`, a tab to column 4, `è1 ` and `+=b`; then a line without tabs.
        let d = draft("a\t\u{e8}1 +=b\nfoo  bar_1 x");
        // Inside the tab (columns 1 to 4): the nearer end, left on a tie.
        let near: Vec<usize> = (0..6).map(|c| d.nearest(0, c)).collect();
        assert_eq!(near, [0, 1, 1, 4, 4, 5]);
        assert_eq!((d.nearest(0, 99), d.nearest(1, 99)), (10, 12));
        assert_eq!(d.step(0, 1, true, false), Some(4));
        assert_eq!(d.step(0, 4, false, false), Some(1));
        assert_eq!(d.step(0, 4, true, false), Some(5));
        assert_eq!(d.step(0, 10, true, false), None);
        assert_eq!(d.step(0, 0, false, true), None);
        // By words: blanks, then a run of one class.
        assert_eq!(d.step(0, 1, true, true), Some(6));
        assert_eq!(d.step(0, 6, true, true), Some(9));
        assert_eq!(d.step(0, 10, false, true), Some(9));
        assert_eq!(d.step(1, 5, false, true), Some(0));
        assert_eq!(d.step(1, 3, true, true), Some(10));
        assert_eq!(d.step(1, 10, true, true), Some(12));
        let indented = draft("\t  x");
        assert_eq!(indented.indent_before(0, 99), "\t  ");
        assert_eq!(indented.indent_before(0, 4), "\t");
        assert_eq!(indented.indent_before(0, 0), "");
    }

    #[test]
    fn find_replaces_one_match_or_all_in_one_step() {
        let plain = FindQuery::new("foo", false, false).unwrap();
        let mut d = draft("foo x\n\tFoo foo\r\nbar\n");
        // One: the match between its display columns (a tab before it).
        let (n, c) = d.replace_found(&plain, "quux", Some((1, 4, 7)), (1, 4), at(0));
        assert_eq!((n, c), (1, (1, 8)));
        assert_eq!(text(&d), "foo x\n\tquux foo\r\nbar\n");
        // No match there: nothing changes.
        assert_eq!(
            d.replace_found(&plain, "z", Some((2, 0, 3)), (2, 0), at(10))
                .0,
            0
        );
        // All: every line, its ending kept, one undo step.
        let (n, c) = d.replace_found(&plain, "z", None, (0, 0), at(20));
        assert_eq!((n, c), (2, (1, 10)));
        assert_eq!(text(&d), "z x\n\tquux z\r\nbar\n");
        assert_eq!(d.last_replaced(), 2);
        assert_eq!(d.undo(), Some((0, 0)));
        assert_eq!(text(&d), "foo x\n\tquux foo\r\nbar\n");
        assert_eq!(d.replace_found(&plain, "z", None, (0, 0), at(30)).0, 2);
        assert_eq!(d.replace_found(&plain, "z", None, (0, 0), at(40)).0, 0);
    }

    #[test]
    fn regex_replacements_expand_groups_and_break_lines() {
        let re = |p: &str| FindQuery::regex(p, true, false).unwrap().unwrap();
        let mut d = draft("let a = f(1);\nlet b = f(22);\n");
        let (n, c) = d.replace_found(&re(r"f\((\d+)\)"), "g($1, $$x)", None, (0, 0), at(0));
        assert_eq!((n, c), (2, (1, 17)));
        assert_eq!(text(&d), "let a = g(1, $x);\nlet b = g(22, $x);\n");
        // `\n` breaks the line: the new line takes the file's ending, the
        // caret lands after the last replacement on its own line.
        let (n, c) = d.replace_found(&re(r"; *$"), r";\n\t// ${0}end", None, (0, 0), at(10));
        assert_eq!((n, c), (2, (3, 11)));
        assert_eq!(
            text(&d),
            "let a = g(1, $x);\n\t// ;end\nlet b = g(22, $x);\n\t// ;end\n"
        );
        assert_eq!(d.line_count(), 4);
        d.undo();
        assert_eq!(text(&d), "let a = g(1, $x);\nlet b = g(22, $x);\n");
        // Plain text is taken as typed.
        let plain = FindQuery::new("x", true, false).unwrap();
        d.replace_found(&plain, r"$1\n", None, (0, 0), at(20));
        assert_eq!(text(&d), "let a = g(1, $$1\\n);\nlet b = g(22, $$1\\n);\n");
    }

    #[test]
    fn typing_merges_until_a_pause_a_jump_or_a_newline() {
        let mut d = draft("ab\n");
        let mut c = (0, 2);
        for (i, ch) in ["x", "y", "z"].iter().enumerate() {
            c = d.replace(c, c, ch, EditKind::Type, at(i as u64 * 100));
        }
        assert_eq!(text(&d), "abxyz\n");
        // A pause starts a new step.
        c = d.replace(c, c, "1", EditKind::Type, at(2000));
        // A newline starts one too; typing after it joins it.
        c = d.replace(c, c, "\n", EditKind::Type, at(2100));
        c = d.replace(c, c, "q", EditKind::Type, at(2200));
        // A caret jump does.
        d.replace((0, 0), (0, 0), "J", EditKind::Type, at(2300));
        assert_eq!(text(&d), "Jabxyz1\nq\n");
        assert_eq!(c, (1, 1));
        assert_eq!(d.undo(), Some((0, 0)));
        assert_eq!(text(&d), "abxyz1\nq\n");
        assert_eq!(d.undo(), Some((0, 6)));
        assert_eq!(text(&d), "abxyz1\n");
        d.undo();
        assert_eq!(text(&d), "abxyz\n");
        d.undo();
        assert_eq!(text(&d), "ab\n");
        assert!(!d.is_dirty());
        assert_eq!(d.redo(), Some((0, 5)));
        assert_eq!(text(&d), "abxyz\n");
        assert!(d.is_dirty());
    }

    #[test]
    fn deleting_merges_but_not_with_typing_and_joins_stand_alone() {
        let mut d = draft("one\ntwo\n");
        let mut c = (1, 3);
        c = d.delete(c, false, false, at(0));
        c = d.delete(c, false, false, at(10));
        assert_eq!(text(&d), "one\nt\n");
        d.replace(c, c, "en", EditKind::Type, at(20));
        assert_eq!(text(&d), "one\nten\n");
        assert_eq!(d.delete((1, 0), false, false, at(30)), (0, 3));
        assert_eq!(text(&d), "oneten\n");
        d.undo();
        assert_eq!(text(&d), "one\nten\n");
        d.undo();
        assert_eq!(text(&d), "one\nt\n");
        d.undo();
        assert_eq!(text(&d), "one\ntwo\n");
    }

    #[test]
    fn word_deletes() {
        let mut d = draft("let value = compute(x);  \n");
        let c = d.delete((0, 25), false, true, at(0));
        assert_eq!(text(&d), "let value = compute(x\n");
        let c = d.delete(c, false, true, at(10));
        assert_eq!(text(&d), "let value = compute(\n");
        let c = d.delete(c, false, true, at(20));
        assert_eq!(text(&d), "let value = compute\n");
        let c = d.delete(c, false, true, at(30));
        assert_eq!(text(&d), "let value = \n");
        assert_eq!(c, (0, 12));
        d.delete((0, 3), true, true, at(40));
        assert_eq!(text(&d), "let = \n");
    }

    #[test]
    fn keeps_each_lines_ending_the_bom_and_no_final_newline() {
        let mut d = draft("\u{feff}a\r\nb\nc\r\nd");
        assert_eq!(d.line_count(), 4);
        let c = d.replace((0, 1), (0, 1), "\nnew", EditKind::Type, at(0));
        assert_eq!(c, (1, 3));
        assert_eq!(text(&d), "\u{feff}a\r\nnew\r\nb\nc\r\nd");
        d.replace((4, 1), (4, 1), "!", EditKind::Type, at(5000));
        assert_eq!(text(&d), "\u{feff}a\r\nnew\r\nb\nc\r\nd!");
        // Pasted endings take the file's.
        d.replace((2, 1), (2, 1), "x\ny\r\nz", EditKind::Paste, at(6000));
        assert_eq!(text(&d), "\u{feff}a\r\nnew\r\nbx\r\ny\r\nz\nc\r\nd!");
    }

    #[test]
    fn the_line_after_a_final_newline_is_not_shown() {
        let d = draft("a\nb\n");
        assert_eq!(d.line_count(), 2);
        let d = draft("a\nb");
        assert_eq!(d.line_count(), 2);
        let d = draft("");
        assert_eq!(d.line_count(), 0);
        let mut d = draft("a\nb\n");
        // Deleting at the end of the last row drops the final newline.
        d.delete((1, 1), true, false, at(0));
        assert_eq!(text(&d), "a\nb");
    }

    #[test]
    fn enter_at_the_end_opens_a_line_that_shows() {
        let mut d = draft("");
        assert_eq!(
            d.replace((0, 0), (0, 0), "a", EditKind::Type, at(0)),
            (0, 1)
        );
        assert_eq!(
            d.replace((0, 1), (0, 1), "\n", EditKind::Type, at(1)),
            (1, 0)
        );
        assert_eq!(d.line_count(), 2);
        d.replace((1, 0), (1, 0), "b", EditKind::Type, at(2));
        assert_eq!(text(&d), "a\nb\n");
        // With a final newline, or in the middle, a line is only a line.
        d.replace((1, 1), (1, 1), "\n", EditKind::Type, at(3));
        assert_eq!((text(&d).as_str(), d.line_count()), ("a\nb\n\n", 3));
        let mut d = draft("ab");
        d.replace((0, 1), (0, 1), "\n", EditKind::Type, at(0));
        assert_eq!(text(&d), "a\nb");
    }

    #[test]
    fn moves_lines_keeping_the_endings_in_place() {
        let mut d = draft("a\nb\nc");
        assert_eq!(d.move_lines(2, 2, true, (2, 1), at(0)), Some((1, 1)));
        assert_eq!(text(&d), "a\nc\nb");
        assert_eq!(d.move_lines(0, 1, false, (0, 0), at(10)), Some((1, 2)));
        assert_eq!(text(&d), "b\na\nc");
        assert_eq!(d.move_lines(1, 2, false, (1, 0), at(20)), None);
        assert_eq!(d.move_lines(0, 0, true, (0, 0), at(30)), None);
        d.undo();
        assert_eq!(text(&d), "a\nc\nb");
    }

    #[test]
    fn duplicates_and_deletes_whole_lines() {
        // Down: the caret goes onto the copy; up: it stays on the upper one.
        let mut d = draft("a\nbb\nc\n");
        assert_eq!(d.duplicate_lines(1, 1, false, (1, 2), at(0)), Some((2, 2)));
        assert_eq!(text(&d), "a\nbb\nbb\nc\n");
        assert_eq!(d.duplicate_lines(0, 1, true, (1, 1), at(10)), Some((1, 1)));
        assert_eq!(text(&d), "a\nbb\na\nbb\nbb\nc\n");
        // Each is one undo step, and redo brings the caret back.
        assert_eq!(d.undo(), Some((1, 1)));
        assert_eq!(text(&d), "a\nbb\nbb\nc\n");
        d.undo();
        assert_eq!(text(&d), "a\nbb\nc\n");
        assert_eq!(d.redo(), Some((2, 2)));
        // A last line without a newline keeps it missing after its copy,
        // in the file's endings.
        let mut d = draft("a\r\nb");
        assert_eq!(d.duplicate_lines(1, 1, false, (1, 1), at(0)), Some((2, 1)));
        assert_eq!(text(&d), "a\r\nb\r\nb");
        assert_eq!(d.duplicate_lines(2, 2, false, (2, 0), at(0)), Some((3, 0)));
        assert_eq!(d.line_count(), 4);
        assert_eq!(d.duplicate_lines(4, 4, false, (4, 0), at(0)), None);

        // Delete: the caret keeps its column on the line that took the
        // deleted lines' place, clamped to its width.
        let mut d = draft("one\ntwo\nx\nfour\n");
        assert_eq!(d.delete_lines(1, 1, (1, 3), at(0)), Some((1, 1)));
        assert_eq!(text(&d), "one\nx\nfour\n");
        assert_eq!(d.delete_lines(2, 0, (0, 2), at(10)), Some((0, 0)));
        assert_eq!(text(&d), "");
        assert_eq!(d.line_count(), 0);
        assert_eq!(d.delete_lines(0, 0, (0, 0), at(20)), None);
        d.undo();
        assert_eq!(text(&d), "one\nx\nfour\n");
        // The last line: the caret goes to the line above, and without a
        // final newline the line above loses its own.
        assert_eq!(d.delete_lines(2, 2, (2, 4), at(30)), Some((1, 1)));
        assert_eq!(text(&d), "one\nx\n");
        let mut d = draft("a\nbc\nd");
        assert_eq!(d.delete_lines(2, 2, (2, 1), at(0)), Some((1, 1)));
        assert_eq!(text(&d), "a\nbc");
        assert_eq!(d.delete_lines(0, 1, (0, 0), at(10)), Some((0, 0)));
        assert_eq!(text(&d), "");
        d.undo();
        assert_eq!(text(&d), "a\nbc");
    }

    #[test]
    fn indents_with_the_files_unit() {
        let mut d = draft("fn a() {\n\tx();\n\n\ty();\n}\n");
        assert_eq!(d.indent_unit(), "\t");
        let deltas = d.indent_lines(1, 3, false, (1, 4), at(0));
        assert_eq!(deltas, vec![4, 0, 4]);
        assert_eq!(text(&d), "fn a() {\n\t\tx();\n\n\t\ty();\n}\n");
        d.indent_lines(0, 4, true, (0, 0), at(10));
        assert_eq!(text(&d), "fn a() {\n\tx();\n\n\ty();\n}\n");
        let mut d = draft("a:\n  b\n    c\n");
        assert_eq!(d.indent_unit(), "  ");
        d.indent_lines(1, 2, true, (1, 0), at(0));
        assert_eq!(text(&d), "a:\nb\n  c\n");
    }

    #[test]
    fn toggles_comments_in_the_files_language() {
        let mut d = Draft::new(Path::new("a.py"), b"def a():\r\n\tb()\r\n").expect("text");
        // The caret (after the tab) stays on `b`; one undo step each.
        assert_eq!(d.toggle_comment(1, 1, (1, 4), at(0)), Some((1, 6)));
        assert_eq!(text(&d), "def a():\r\n\t# b()\r\n");
        assert_eq!(d.toggle_comment(1, 0, (1, 6), at(10)), Some((1, 6)));
        assert_eq!(text(&d), "# def a():\r\n# \t# b()\r\n");
        assert_eq!(d.undo(), Some((1, 6)));
        assert_eq!(d.toggle_comment(1, 1, (1, 6), at(20)), Some((1, 4)));
        assert_eq!(text(&d), "def a():\r\n\tb()\r\n");
        // A language by its first line, and a file without one.
        let mut d = Draft::new(Path::new("run"), b"#!/bin/sh\nls\n").expect("text");
        assert!(d.toggle_comment(1, 1, (1, 0), at(0)).is_some());
        assert_eq!(text(&d), "#!/bin/sh\n# ls\n");
        let mut d = draft("a\n");
        assert_eq!(d.toggle_comment(0, 0, (0, 0), at(0)), None);
        assert!(!d.is_dirty());
    }

    #[test]
    fn pastes_whole_lines_below_the_caret() {
        let mut d = draft("one\ntwo\n");
        let c = d.paste_lines((0, 2), "one\n", at(0));
        assert_eq!(c, (1, 2));
        assert_eq!(text(&d), "one\none\ntwo\n");
        let c = d.paste_lines((2, 3), "a\nb\n", at(0));
        assert_eq!(c, (4, 1));
        assert_eq!(text(&d), "one\none\ntwo\na\nb\n");
        d.undo();
        assert_eq!(text(&d), "one\none\ntwo\n");
    }

    #[test]
    fn follows_the_disk_unless_edited() {
        let mut d = draft("a\n");
        assert_eq!(d.disk_read(b"a\n", at(0)), DiskChange::Same);
        assert_eq!(d.disk_read(b"b\n", at(0)), DiskChange::Followed);
        assert_eq!(text(&d), "b\n");
        assert!(!d.is_dirty());
        d.replace((0, 1), (0, 1), "!", EditKind::Type, at(10));
        assert_eq!(d.disk_read(b"c\n", at(20)), DiskChange::Conflict);
        assert!(d.has_conflict());
        assert_eq!(text(&d), "b!\n");
        d.reload(b"c\n", at(30)).unwrap();
        assert!(!d.has_conflict() && !d.is_dirty());
        assert_eq!(text(&d), "c\n");
        // Undo goes back past the reload and the follow.
        d.undo();
        assert_eq!(text(&d), "b!\n");
        assert!(d.is_dirty());
        d.saved(b"b!\n");
        assert!(!d.is_dirty());
    }

    #[test]
    fn diffs_against_the_base() {
        let mut d = draft("a\nb\nc\n");
        let base = base("a\nb\nc\n", &d);
        assert_eq!(d.diff(&base).line_count(), 0);
        d.replace((1, 1), (1, 1), "!", EditKind::Type, at(0));
        let diff = d.diff(&base);
        let kinds: Vec<LineKind> = (0..diff.line_count())
            .map(|i| diff.line(i).unwrap().kind)
            .collect();
        assert_eq!(
            kinds,
            [
                LineKind::Hunk,
                LineKind::Context,
                LineKind::Removed,
                LineKind::Added,
                LineKind::Context
            ]
        );
    }

    #[test]
    fn rejects_binary_and_large_files() {
        let new = |w: &[u8]| Draft::new(Path::new("f"), w).map(|_| ());
        assert_eq!(new(b"a\0b"), Err(DraftError::NotText));
        assert_eq!(new(&[0xff, 0xfe]), Err(DraftError::NotText));
        assert_eq!(
            new(&vec![b'a'; MAX_DRAFT_BYTES + 1]),
            Err(DraftError::TooLarge)
        );
        let against = |bytes: &[u8]| {
            DraftBase::new(DiffHeader::default(), bytes, &draft(""), None, None).map(|_| ())
        };
        assert_eq!(against(b"a\0b"), Err(DraftError::NotText));
        assert_eq!(
            against(&vec![b'a'; MAX_DRAFT_BYTES + 1]),
            Err(DraftError::TooLarge)
        );
    }

    #[test]
    fn big_file_one_edit_is_fast() {
        let text: String = (0..10_000)
            .map(|i| format!("    let v{i} = f({i});\n"))
            .collect();
        let mut d = draft(&text);
        let base = base(&text, &d);
        let start = Instant::now();
        d.replace((5000, 4), (5000, 4), "x", EditKind::Type, at(0));
        let diff = d.diff(&base);
        let took = start.elapsed();
        assert_eq!(diff.hunks.len(), 1);
        assert!(took < Duration::from_millis(200), "{took:?}");
    }
}
