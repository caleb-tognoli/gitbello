//! What a working copy's text changed since the last commit, for the marks
//! beside its lines in the Files view: the text shown, unsaved typing
//! included, against the file as HEAD has it. Line endings, the final
//! newline and a byte order mark are no changes here.
//!
//! The changes follow the text in memory ([`TextChanges::update`]): only the
//! lines around an edit are compared again, so a key costs about the same
//! whatever the file's size. One change can be open: the view shows its old
//! lines above the new ones.

use std::sync::Arc;

use crate::diff::{changed_ranges, shown, OldFile};
use crate::draft::xdiff::{self, Change, Options};
use crate::draft::{Caret, Ending, PutBack};
use crate::highlight::{LineState, LineStates};

/// Unchanged lines compared on either side of an edit: a change can slide
/// among equal lines, as git places it.
const MARGIN: usize = 100;

const BOM: &[u8] = "\u{feff}".as_bytes();

/// Why a file has no marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoMarks {
    /// The last commit doesn't have it.
    New,
    Conflicted,
    /// Its text can't be typed in, or is no text.
    ReadOnly,
    /// It can't be compared with the last commit's: git converts it, that
    /// one is no text, or git was told to leave the file out.
    Incomparable,
}

impl NoMarks {
    pub fn id(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Conflicted => "conflicted",
            Self::ReadOnly => "read_only",
            Self::Incomparable => "incomparable",
        }
    }
}

/// How a change shows beside the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Changed,
    /// Only old lines: nothing of it is left in the text.
    Removed,
}

impl ChangeKind {
    fn of(change: &Change) -> Self {
        match (change.old_count, change.new_count) {
            (0, _) => Self::Added,
            (_, 0) => Self::Removed,
            _ => Self::Changed,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Changed => "changed",
            Self::Removed => "removed",
        }
    }
}

/// The changes at a line of the text, by index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineMarks {
    /// The added or changed lines it is one of.
    pub within: Option<usize>,
    /// Lines were removed just above it.
    pub above: Option<usize>,
    /// It is the last line, and lines were removed below it.
    pub below: Option<usize>,
}

impl LineMarks {
    /// The change the line stands for.
    pub fn any(self) -> Option<usize> {
        self.within.or(self.above).or(self.below)
    }
}

/// The last commit's side: the commit and the file's path in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseKey {
    pub head: String,
    pub path: String,
}

/// The file as the last commit has it.
#[derive(Debug, Clone)]
pub struct Base {
    pub key: BaseKey,
    pub file: Arc<OldFile>,
    pub states: Option<Arc<LineStates>>,
    pub options: Options,
    /// Read from the commit, not taken from a file git calls unchanged.
    pub read: bool,
}

/// The changes of a text against its [`Base`].
#[derive(Debug, Clone)]
pub struct TextChanges {
    base: Base,
    text: Arc<OldFile>,
    /// In order, at least one unchanged line apart.
    changes: Vec<Change>,
    open: Option<usize>,
    /// The change last gone to ([`TextChanges::step`]).
    at: Option<usize>,
}

/// Line `index` (0-based) of `file` as it is compared.
fn record(file: &OldFile, index: usize) -> &[u8] {
    let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
    let line = file.line(number).unwrap_or_default();
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    match index {
        0 => line.strip_prefix(BOM).unwrap_or(line),
        _ => line,
    }
}

fn lines_of(file: &OldFile) -> usize {
    file.line_count() as usize
}

/// The changes between lines `old` and lines `new` of the two files.
fn compare(
    base: &OldFile,
    old: std::ops::Range<usize>,
    text: &OldFile,
    new: std::ops::Range<usize>,
    options: &Options,
) -> Vec<Change> {
    let (from_old, from_new) = (old.start, new.start);
    let old: Vec<&[u8]> = old.map(|i| record(base, i)).collect();
    let new: Vec<&[u8]> = new.map(|i| record(text, i)).collect();
    let mut found = xdiff::changes(&old, &new, options);
    for change in &mut found {
        change.old += from_old;
        change.new += from_new;
    }
    found
}

/// Every change of `text` against `base`.
pub fn changes_of(base: &OldFile, text: &OldFile, options: &Options) -> Vec<Change> {
    compare(base, 0..lines_of(base), text, 0..lines_of(text), options)
}

/// The lines two texts differ in: the first one, and the first after them in
/// each.
fn edited(before: &OldFile, after: &OldFile) -> Option<(usize, usize, usize)> {
    let (a, b) = (before.bytes(), after.bytes());
    if a == b {
        return None;
    }
    let shorter = a.len().min(b.len());
    let same = common(&a[..shorter], &b[..shorter]);
    let tail = common_end(&a[same..], &b[same..]);
    let first = |file: &OldFile| file.line_at(same);
    // Lines that start past the common end's first byte are whole in it.
    let last = |file: &OldFile, len: usize| file.lines_from(len - tail + 1);
    let kept = last(before, a.len()).min(last(after, b.len()));
    let start = first(before).min(first(after));
    Some((start, lines_of(before) - kept, lines_of(after) - kept))
}

const CHUNK: usize = 4096;

/// Bytes `a` and `b` (as long) start with alike.
fn common(a: &[u8], b: &[u8]) -> usize {
    let chunks = a.chunks(CHUNK).zip(b.chunks(CHUNK));
    let whole = chunks.take_while(|(a, b)| a == b).count() * CHUNK;
    let at = whole.min(a.len());
    at + a[at..]
        .iter()
        .zip(&b[at..])
        .take_while(|(a, b)| a == b)
        .count()
}

/// Bytes `a` and `b` end with alike.
fn common_end(a: &[u8], b: &[u8]) -> usize {
    let chunks = a.rchunks(CHUNK).zip(b.rchunks(CHUNK));
    let whole = chunks.take_while(|(a, b)| a == b).count() * CHUNK;
    let at = whole.min(a.len()).min(b.len());
    at + a[..a.len() - at]
        .iter()
        .rev()
        .zip(b[..b.len() - at].iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
}

/// The end of a change's lines in the text.
fn new_end(change: &Change) -> usize {
    change.new + change.new_count
}

fn old_end(change: &Change) -> usize {
    change.old + change.old_count
}

/// Whether the two ranges (first, end) share a line or meet.
fn meets(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 <= b.1 && b.0 <= a.1
}

impl TextChanges {
    /// `text` against `base`; `changes` when they were found already
    /// ([`changes_of`] of the two).
    pub fn new(base: Base, text: Arc<OldFile>, changes: Option<Vec<Change>>) -> Self {
        let changes = changes.unwrap_or_else(|| changes_of(&base.file, &text, &base.options));
        Self {
            base,
            text,
            changes,
            open: None,
            at: None,
        }
    }

    pub fn base(&self) -> &Base {
        &self.base
    }

    /// The text the changes are of.
    pub fn text(&self) -> &Arc<OldFile> {
        &self.text
    }

    pub fn all(&self) -> &[Change] {
        &self.changes
    }

    pub fn get(&self, index: usize) -> Option<&Change> {
        self.changes.get(index)
    }

    pub fn kind(&self, index: usize) -> Option<ChangeKind> {
        self.get(index).map(ChangeKind::of)
    }

    /// Takes the text as it is now; whether it is another one. `caret` is
    /// the line typed at: when an edit leaves several parts of the open
    /// change, the one there stays open.
    pub fn update(&mut self, text: &Arc<OldFile>, caret: Option<usize>) -> bool {
        if Arc::ptr_eq(&self.text, text) {
            return false;
        }
        let before = std::mem::replace(&mut self.text, Arc::clone(text));
        let Some((first, end, now_end)) = edited(&before, text) else {
            return true;
        };
        let delta = now_end as isize - end as isize;
        let shifted = |line: usize| line.saturating_add_signed(delta);
        // The changes a line or more away from the edit stay as they are.
        let kept = self.changes.partition_point(|c| new_end(c) < first);
        let after = self.changes.partition_point(|c| c.new <= end).max(kept);
        let touched = &self.changes[kept..after];
        let previous = kept.checked_sub(1).and_then(|i| self.get(i));
        let next = self.get(after);
        // The lines to compare, in the text before; no change is in what is
        // added around the edit, so the base has the same lines there.
        let low = previous.map_or(0, new_end);
        let high = next.map_or(lines_of(&before), |c| c.new);
        let from = touched.first().map_or(first, |c| c.new.min(first));
        let to = touched.last().map_or(end, |c| new_end(c).max(end));
        let from = from.saturating_sub(MARGIN).max(low);
        let to = (to + MARGIN).min(high);
        let base = &self.base.file;
        let old_from = previous.map_or(0, old_end) + (from - low);
        let old_to = next.map_or(lines_of(base), |c| c.old) - (high - to);
        let found = compare(
            base,
            old_from..old_to,
            text,
            from..shifted(to),
            &self.base.options,
        );

        let open = self.open.and_then(|open| {
            if open < kept {
                return Some(open);
            }
            if open >= after {
                return Some(open - after + kept + found.len());
            }
            let change = self.get(open)?;
            let start = if change.new >= end {
                shifted(change.new)
            } else {
                change.new.min(first)
            };
            let last = match new_end(change) {
                last if last > first => shifted(last.max(end)),
                last => last,
            };
            let old = (change.old, old_end(change));
            let of_it = |c: &Change| meets((c.old, old_end(c)), old);
            let near =
                |c: &Change| meets((c.new, new_end(c)), (start, last.max(start))) || of_it(c);
            let caret = caret.unwrap_or(start);
            let away = |c: &Change| match caret {
                line if line < c.new => c.new - line,
                line => (line + 1).saturating_sub(new_end(c).max(c.new + 1)),
            };
            let parts = found.iter().enumerate().filter(|(_, c)| near(c));
            // An edit over more of the text leaves others there too.
            let part = parts.min_by_key(|(_, c)| (old.0 < old.1 && !of_it(c), away(c)));
            part.map(|(index, _)| kept + index)
        });

        let mut all = Vec::with_capacity(self.changes.len() + found.len());
        all.extend_from_slice(&self.changes[..kept]);
        all.extend(found);
        all.extend(self.changes[after..].iter().map(|c| Change {
            new: shifted(c.new),
            ..*c
        }));
        self.changes = all;
        self.at = None;
        self.open = open;
        self.join();
        true
    }

    /// Makes one of changes without a line between them.
    fn join(&mut self) {
        let mut joined: Vec<Change> = Vec::with_capacity(self.changes.len());
        let mut open = self.open;
        for (index, change) in self.changes.iter().enumerate() {
            match joined.last_mut() {
                Some(last) if old_end(last) == change.old && new_end(last) == change.new => {
                    last.old_count += change.old_count;
                    last.new_count += change.new_count;
                }
                _ => joined.push(*change),
            }
            if self.open == Some(index) {
                open = Some(joined.len() - 1);
            }
        }
        self.open = open;
        self.changes = joined;
    }

    /// Another commit's side, read for the same text: the open change stays
    /// open when it is still one.
    pub fn follow(&mut self, before: &Self) {
        let Some(open) = before.opened() else {
            return;
        };
        let range = (open.new, new_end(open));
        self.open = self
            .changes
            .iter()
            .position(|c| meets((c.new, new_end(c)), range));
    }

    /// Opens a change, or closes the open one; whether that is new.
    pub fn open(&mut self, index: Option<usize>) -> bool {
        let index = index.filter(|&i| i < self.changes.len());
        if index.is_some() {
            self.at = index;
        }
        std::mem::replace(&mut self.open, index) != index
    }

    pub fn open_index(&self) -> Option<usize> {
        self.open
    }

    /// The open change.
    pub fn opened(&self) -> Option<&Change> {
        self.get(self.open?)
    }

    /// The change last gone to or opened, until the text changes.
    pub fn current(&self) -> Option<usize> {
        self.open.or(self.at)
    }

    /// The marks of line `line` (0-based) of the text.
    pub fn marks(&self, line: usize) -> LineMarks {
        let first = self.changes.partition_point(|c| new_end(c) < line);
        let mut marks = LineMarks::default();
        let last = line + 1 >= lines_of(&self.text);
        for (index, change) in self.changes.iter().enumerate().skip(first) {
            if change.new > line + 1 {
                break;
            }
            let removed = change.new_count == 0;
            if !removed && change.new <= line && line < new_end(change) {
                marks.within = Some(index);
            } else if removed && change.new == line {
                marks.above = Some(index);
            } else if removed && last && change.new == line + 1 {
                marks.below = Some(index);
            }
        }
        marks
    }

    /// The line (0-based) a change is gone to at: its first new line, for
    /// removed lines the one after them (the last line at the text's end).
    pub fn line_of(&self, index: usize) -> Option<usize> {
        let last = lines_of(&self.text).saturating_sub(1);
        self.get(index).map(|c| c.new.min(last))
    }

    /// The change after line `from` (or before it), wrapping past either
    /// end, or after the one last gone to while the caret is still there; an
    /// open change moves along.
    pub fn step(&mut self, from: Option<usize>, forward: bool) -> Option<usize> {
        let count = self.changes.len();
        if count == 0 {
            return None;
        }
        let here = self
            .current()
            .filter(|&at| from.is_none() || self.line_of(at) == from);
        let next = match (here, from) {
            (Some(at), _) if forward => (at + 1) % count,
            (Some(at), _) => (at + count - 1) % count,
            (None, None) if forward => 0,
            (None, None) => count - 1,
            (None, Some(line)) if forward => {
                let after = self.changes.iter().position(|c| c.new > line);
                after.unwrap_or(0)
            }
            (None, Some(line)) => {
                let before = self.changes.iter().rposition(|c| c.new < line);
                before.unwrap_or(count - 1)
            }
        };
        self.at = Some(next);
        if self.open.is_some() {
            self.open = Some(next);
        }
        Some(next)
    }

    /// Line `number` (1-based) of the last commit's file.
    pub fn old_line(&self, number: u32) -> &[u8] {
        self.base.file.line(number).unwrap_or_default()
    }

    /// The state line `number` (1-based) of the last commit's file starts in.
    pub fn old_state(&self, number: u32) -> LineState {
        let at = (number as usize).saturating_sub(1);
        self.base
            .states
            .as_ref()
            .map_or_else(LineState::default, |states| states.before(at))
    }

    /// Whether line `line` (0-based) of the text is one of the open change's.
    pub fn is_open_line(&self, line: usize) -> bool {
        self.opened()
            .is_some_and(|c| c.new <= line && line < new_end(c))
    }

    /// The changed characters of the open change's old line `line` or, with
    /// `new`, of the text's line `line` (both 0-based), against the line it
    /// pairs with: the first old line with the first new one, and so on.
    pub fn open_words(&self, line: usize, new: bool) -> Option<(usize, usize)> {
        let change = self.opened()?;
        let at = line.checked_sub(if new { change.new } else { change.old })?;
        if at >= change.old_count.min(change.new_count) {
            return None;
        }
        let old = shown(record(&self.base.file, change.old + at));
        let text = shown(record(&self.text, change.new + at));
        let (before, after) = changed_ranges(&old, &text)?;
        Some(if new { after } else { before })
    }

    /// The open change's old lines, as copied: each with a line break.
    pub fn open_text(&self) -> String {
        let Some(change) = self.opened() else {
            return String::new();
        };
        let mut out = String::new();
        for line in change.old..old_end(change) {
            out.push_str(&String::from_utf8_lossy(record(&self.base.file, line)));
            out.push('\n');
        }
        out
    }

    /// What puts change `index` back to the last commit's lines, for a draft
    /// of the text.
    pub fn put_back(&self, index: usize, caret: Caret) -> Option<PutBack> {
        let change = self.get(index)?;
        let text = |file: &OldFile, line| String::from_utf8_lossy(record(file, line)).into_owned();
        let ending = |line: usize| -> Ending {
            let base = &self.base.file;
            if line + 1 == lines_of(base) && !base.bytes().ends_with(b"\n") {
                return Ending::None;
            }
            let raw = base.line(u32::try_from(line + 1).unwrap_or(u32::MAX));
            match raw {
                Some(raw) if raw.ends_with(b"\r") => Ending::CrLf,
                _ => Ending::Lf,
            }
        };
        Some(PutBack {
            first: change.new,
            found: (change.new..new_end(change))
                .map(|line| text(&self.text, line))
                .collect(),
            lines: (change.old..old_end(change))
                .map(|line| (text(&self.base.file, line), ending(line)))
                .collect(),
            before: change.old.checked_sub(1).map(ending),
            caret,
        })
    }

    pub fn heap_bytes(&self) -> usize {
        self.base.file.heap_bytes() + self.changes.len() * std::mem::size_of::<Change>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::Draft;
    use std::path::Path;
    use std::time::Instant;

    fn file(text: &str) -> Arc<OldFile> {
        Arc::new(OldFile::new("", text.as_bytes().to_vec()))
    }

    fn against(base: &str, text: &str) -> TextChanges {
        let base = Base {
            key: BaseKey {
                head: String::new(),
                path: String::new(),
            },
            file: file(base),
            states: None,
            options: Options::default(),
            read: true,
        };
        TextChanges::new(base, file(text), None)
    }

    /// Each change as `old+count>new+count`, the open one with a `*`.
    fn listed(changes: &TextChanges) -> Vec<String> {
        let open = |i| if changes.open == Some(i) { "*" } else { "" };
        let all = changes.changes.iter().enumerate();
        all.map(|(i, c)| {
            let (old, new) = (c.old_count, c.new_count);
            format!("{}+{old}>{}+{new}{}", c.old, c.new, open(i))
        })
        .collect()
    }

    fn marks(changes: &TextChanges, line: usize) -> [Option<usize>; 3] {
        let marks = changes.marks(line);
        [marks.within, marks.above, marks.below]
    }

    #[test]
    fn a_change_is_added_changed_or_removed() {
        let changes = against("a\nb\nc\nd\ne\nf\n", "a\nB\nc\nd\nnew\ne\n");
        assert_eq!(listed(&changes), ["1+1>1+1", "4+0>4+1", "5+1>6+0"]);
        let kinds: Vec<_> = (0..3).filter_map(|i| changes.kind(i)).collect();
        use ChangeKind::*;
        assert_eq!(kinds, [Changed, Added, Removed]);
        assert_eq!(marks(&changes, 0), [None; 3]);
        assert_eq!(marks(&changes, 1), [Some(0), None, None]);
        assert_eq!(marks(&changes, 4), [Some(1), None, None]);
        // Removed after the last line: marked below it.
        assert_eq!(marks(&changes, 5), [None, None, Some(2)]);

        // Removed at the top, between two lines and at the end.
        let changes = against("0\na\n1\nb\n2\n", "a\nb\n");
        assert_eq!(marks(&changes, 0), [None, Some(0), None]);
        assert_eq!(marks(&changes, 1), [None, Some(1), Some(2)]);
        // Nothing left at all.
        let changes = against("a\nb\n", "");
        assert_eq!(listed(&changes), ["0+2>0+0"]);
        assert_eq!(marks(&changes, 0), [None, Some(0), None]);
    }

    #[test]
    fn endings_and_a_byte_order_mark_are_no_changes() {
        for text in ["a\r\nb\r\n", "a\nb", "\u{feff}a\nb\n", "a\r\nb\n"] {
            assert!(against("a\nb\n", text).all().is_empty(), "{text:?}");
            assert!(against(text, "a\nb\n").all().is_empty(), "{text:?}");
        }
        let changes = against("a\r\nb\r\n", "a\nB\n");
        assert_eq!(listed(&changes), ["1+1>1+1"]);
    }

    #[test]
    fn the_open_change_follows_the_text() {
        let base = "a\nb\nc\nd\ne\nf\ng\n";
        let mut changes = against(base, "a\nB\nC\nD\ne\nf\ng\n");
        assert!(changes.open(Some(0)));
        assert!(!changes.open(Some(0)));
        // Lines above it: it moves.
        changes.update(&file("top\na\nB\nC\nD\ne\nf\ng\n"), Some(0));
        assert_eq!(listed(&changes), ["0+0>0+1", "1+3>2+3*"]);
        // Its middle line is the old one again: the part typed at stays, or
        // the nearer one.
        let mut split = changes.clone();
        split.update(&file("top\na\nB\nc\nD\ne\nf\ng\n"), Some(4));
        assert_eq!(listed(&split), ["0+0>0+1", "1+1>2+1", "3+1>4+1*"]);
        let mut split = changes.clone();
        split.update(&file("top\na\nB\nc\nD\ne\nf\ng\n"), Some(2));
        assert_eq!(listed(&split), ["0+0>0+1", "1+1>2+1*", "3+1>4+1"]);
        // Joined with the one below.
        split.update(&file("top\na\nB\nx\nD\ne\nf\ng\n"), Some(3));
        assert_eq!(listed(&split), ["0+0>0+1", "1+3>2+3*"]);
        // Another change far from it leaves it open.
        split.update(&file("top\na\nB\nx\nD\ne\nf\nG\n"), Some(7));
        assert_eq!(listed(&split), ["0+0>0+1", "1+3>2+3*", "6+1>7+1"]);
        // Gone: nothing is open, not the one near it either.
        split.update(&file("top\na\nb\nc\nd\ne\nf\nG\n"), Some(2));
        assert_eq!(listed(&split), ["0+0>0+1", "6+1>7+1"]);
        // Back again: it stays closed.
        split.update(&file("top\na\nB\nc\nd\ne\nf\nG\n"), Some(2));
        assert_eq!(listed(&split), ["0+0>0+1", "1+1>2+1", "6+1>7+1"]);
        // An edit over both ends leaves the one that was open.
        split.open(Some(2));
        split.update(&file("TOP\na\nB\nc\nd\ne\nf\nGG\n"), None);
        assert_eq!(listed(&split), ["0+0>0+1", "1+1>2+1", "6+1>7+1*"]);
    }

    #[test]
    fn stepping_wraps_and_takes_the_open_change_along() {
        let mut changes = against("a\nb\nc\nd\ne\n", "A\nb\nC\nd\n");
        assert_eq!(listed(&changes), ["0+1>0+1", "2+1>2+1", "4+1>4+0"]);
        assert_eq!(changes.step(Some(1), true), Some(1));
        assert_eq!(changes.step(Some(2), true), Some(2));
        // Lines removed at the end are gone to at the last line, and left
        // from there.
        assert_eq!(changes.line_of(2), Some(3));
        assert_eq!(changes.step(Some(3), true), Some(0));
        assert_eq!(changes.step(Some(0), false), Some(2));
        assert_eq!(changes.open_index(), None);
        changes.open(Some(1));
        assert_eq!(changes.step(Some(2), true), Some(2));
        assert_eq!(changes.open_index(), Some(2));
        // Without a caret, on from the last one.
        assert_eq!(changes.step(None, true), Some(0));
        let mut fresh = against("a\nb\nc\n", "A\nb\nC\n");
        assert_eq!(fresh.step(None, true), Some(0));
        assert_eq!(against("a\n", "a\n").step(Some(0), true), None);
    }

    #[test]
    fn changed_words_follow_the_typing() {
        let mut changes = against("let count = 1;\nend\n", "let total = 1;\nmore\nend\n");
        changes.open(Some(0));
        assert_eq!(changes.open_words(0, false), Some((4, 9)));
        assert_eq!(changes.open_words(0, true), Some((4, 9)));
        assert_eq!(changes.open_words(1, true), None);
        assert!(changes.is_open_line(1) && !changes.is_open_line(2));
        changes.update(&file("let total_count = 1;\nmore\nend\n"), Some(0));
        assert_eq!(changes.open_words(0, true), Some((4, 15)));
        assert_eq!(changes.open_text(), "let count = 1;\n");
    }

    /// Whatever is typed, the changes turn the text into the base, never
    /// touch each other and are as few lines as a whole comparison finds, or
    /// close to it.
    #[test]
    fn edits_keep_the_changes_true() {
        let mut seed: u64 = 7;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        let mut lines: Vec<String> = (0..60).map(|i| format!("line {}", i % 23)).collect();
        let text = |lines: &[String]| lines.iter().map(|l| format!("{l}\n")).collect::<String>();
        let base = text(&lines);
        let mut changes = against(&base, &base);
        for round in 0..2000 {
            let at = random(lines.len() + 1);
            match random(4) {
                0 => lines.insert(at, format!("line {}", random(23))),
                1 if at < lines.len() => drop(lines.remove(at)),
                2 if at < lines.len() => lines[at] = format!("new {round}"),
                _ => {
                    let end = (at + random(4)).min(lines.len());
                    let old: Vec<String> = base
                        .lines()
                        .skip(at)
                        .take(end - at)
                        .map(str::to_owned)
                        .collect();
                    lines.splice(at..end, old);
                }
            }
            changes.open(Some(random(changes.all().len().max(1))));
            let now = text(&lines);
            changes.update(&file(&now), Some(at));
            let mut back: Vec<&str> = now.lines().collect();
            let old: Vec<&str> = base.lines().collect();
            let mut end: Option<(usize, usize)> = None;
            for c in changes.all() {
                if let Some((old, new)) = end {
                    assert!(
                        c.old > old && c.new > new,
                        "round {round}: {:?}",
                        listed(&changes)
                    );
                    assert_eq!(c.old - old, c.new - new);
                }
                end = Some((old_end(c), new_end(c)));
            }
            for c in changes.all().iter().rev() {
                back.splice(c.new..new_end(c), old[c.old..old_end(c)].iter().copied());
            }
            assert_eq!(back, old, "round {round}");
        }
    }

    /// What Discard leaves of `text`, and what undo then gives back.
    fn put_back(base: &str, text: &str, index: usize) -> String {
        let changes = against(base, text);
        let mut draft = Draft::new(Path::new("a.txt"), text.as_bytes()).expect("text");
        let change = changes.put_back(index, (0, 0)).expect("a change");
        let caret = draft.put_back(&change, Instant::now()).expect("put back");
        assert!(caret.0 <= draft.line_count(), "{caret:?}");
        let out = String::from_utf8(draft.file_bytes()).expect("text");
        let left = against(base, &out);
        assert_eq!(left.all().len() + 1, changes.all().len(), "{out:?}");
        // One step back.
        assert!(draft.put_back(&change, Instant::now()).is_none() || change.found.is_empty());
        while draft.can_undo() {
            draft.undo();
        }
        assert_eq!(draft.file_bytes(), text.as_bytes());
        out
    }

    #[test]
    fn discard_puts_the_old_lines_back() {
        let base = "a\nb\nc\n";
        assert_eq!(put_back(base, "a\nB\nc\n", 0), base);
        assert_eq!(put_back(base, "b\nc\n", 0), base);
        assert_eq!(put_back(base, "a\nc\n", 0), base);
        assert_eq!(put_back(base, "a\nb\n", 0), base);
        assert_eq!(put_back(base, "", 0), base);
        assert_eq!(put_back(base, "a\nb\nc\nd\ne\n", 0), base);
        assert_eq!(put_back("", "a\n", 0), "");
        assert_eq!(put_back(base, "A\nb\nC\n", 1), "A\nb\nc\n");
    }

    #[test]
    fn discard_keeps_the_files_endings() {
        // One kind in the file: the lines take it.
        assert_eq!(put_back("a\nb\nc\n", "a\r\nc\r\n", 0), "a\r\nb\r\nc\r\n");
        assert_eq!(put_back("a\r\nb\r\n", "a\nx\n", 0), "a\nb\n");
        // Both kinds: they keep their own.
        assert_eq!(
            put_back("a\nb\r\nc\nd\r\n", "a\nc\nd\r\n", 0),
            "a\nb\r\nc\nd\r\n"
        );
        // None left: they keep their own, and the line before gets its own
        // back.
        assert_eq!(put_back("a\r\nb\r\n", "a", 0), "a\r\nb\r\n");
        assert_eq!(put_back("a\r\nb\r\n", "", 0), "a\r\nb\r\n");
        // The final newline comes back with the last lines, or goes.
        assert_eq!(put_back("a\nb\n", "a\nB", 0), "a\nb\n");
        assert_eq!(put_back("a\nb", "a\nB\n", 0), "a\nb");
        assert_eq!(put_back("a\nb", "a\nb\nc\n", 0), "a\nb");
        assert_eq!(put_back("a\nb\n", "a\nb\nc", 0), "a\nb\n");
        // Away from the end it is left as it is.
        assert_eq!(put_back("a\nb\nc\n", "A\nb\nc", 0), "a\nb\nc");
    }

    #[test]
    fn discard_of_another_text_does_nothing() {
        let changes = against("a\nb\n", "a\nB\n");
        let change = changes.put_back(0, (0, 0)).expect("a change");
        let mut draft = Draft::new(Path::new("a.txt"), b"a\nother\n").expect("text");
        assert!(draft.put_back(&change, Instant::now()).is_none());
        assert_eq!(draft.file_bytes(), b"a\nother\n");
    }
}
