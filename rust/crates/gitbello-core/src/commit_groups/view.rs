//! Group views (docs/ARCHITECTURE.md §3.10): the Changes view of one
//! commit group, or of the lines no group holds. A view lists the files it
//! holds lines of, and shows a file it holds in part as a diff where only
//! its lines are changes: the old side is HEAD with every other change
//! applied (other groups' added lines become context, their removed lines
//! drop), so the rows are the hunks git would print between that text and
//! the working file. Ownership stays on the full diff's keys
//! ([`crate::changes::LineKey`]); a view's rows map back to them.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use super::{owners, GroupId};
use crate::changes::{line_keys, FilePick, LineKey, Selection};
use crate::diff::{parse_diff, DiffContent, DiffHeader, FileDiff, LineKind, OldFile};
use crate::draft::xdiff::{self, Change};

/// Which lines the Changes view shows while there are commit groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupView {
    /// One group's lines.
    Group(GroupId),
    /// The lines no group holds.
    Ungrouped,
}

impl GroupView {
    pub fn id(self) -> Option<GroupId> {
        match self {
            Self::Group(id) => Some(id),
            Self::Ungrouped => None,
        }
    }
}

/// Where lines moved to: a group, a new group (made for them, not
/// selected) or no group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTarget {
    Group(GroupId),
    NewGroup,
    Ungrouped,
}

/// No row (in [`ViewDiff`]'s tables).
const NONE: u32 = u32::MAX;

/// Where a line of a view's old side comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// HEAD's line (1-based).
    Head(u32),
    /// Another view's added line: the full diff's row.
    Added(u32),
}

/// A file's diff as a view shows it, with what maps its rows back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewDiff {
    /// The rows: the view's lines as changes against [`Self::old`].
    pub diff: FileDiff,
    /// The old side: HEAD with every change outside the view applied.
    pub old: Vec<u8>,
    /// A stand-in blob id for [`Self::old`] (never a real one).
    pub oid: String,
    /// Per row of `diff`: the full diff's row of a changed line, else
    /// [`NONE`].
    to_full: Vec<u32>,
    /// Per line of `old`.
    origin: Vec<Origin>,
}

/// What a row of a view's diff stands for in the full diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKey {
    /// A context row or hunk header.
    None,
    /// A changed line, by its key in the full diff (a line typed into a
    /// draft has a key no diff of git's had yet).
    Key(LineKey),
    /// Another view's added line, removed by typing: the full diff's row.
    Other(u32),
}

/// Whether `id` is a stand-in blob id of a view's old side.
pub fn is_view_oid(id: &str) -> bool {
    id.starts_with("view-")
}

/// The ends of HEAD's lines in `text` (each with its line break).
fn records(text: &[u8]) -> Vec<&[u8]> {
    xdiff::records(text)
}

/// A line's text without its `\n` (git's diff text keeps a `\r`).
fn without_newline(record: &[u8]) -> &[u8] {
    record.strip_suffix(b"\n").unwrap_or(record)
}

/// A text built line by line, each line but the last ending in `\n`.
#[derive(Default)]
struct Text {
    bytes: Vec<u8>,
    ends: Vec<usize>,
}

impl Text {
    fn push(&mut self, line: &[u8], newline: bool) {
        if self.bytes.last().is_some_and(|&b| b != b'\n') {
            self.bytes.push(b'\n');
            if let Some(end) = self.ends.last_mut() {
                *end += 1;
            }
        }
        self.bytes.extend_from_slice(line);
        if newline {
            self.bytes.push(b'\n');
        }
        self.ends.push(self.bytes.len());
    }

    fn len(&self) -> usize {
        self.ends.len()
    }

    fn records(&self) -> Vec<&[u8]> {
        let mut out = Vec::with_capacity(self.ends.len());
        let mut start = 0;
        for &end in &self.ends {
            out.push(&self.bytes[start..end]);
            start = end;
        }
        out
    }
}

/// A run of view changes being collected.
#[derive(Default)]
struct Run {
    open: Option<Change>,
    done: Vec<Change>,
}

impl Run {
    fn removed(&mut self, old: usize, new: usize) {
        self.open
            .get_or_insert(Change {
                old,
                new,
                old_count: 0,
                new_count: 0,
            })
            .old_count += 1;
    }

    fn added(&mut self, old: usize, new: usize) {
        self.open
            .get_or_insert(Change {
                old,
                new,
                old_count: 0,
                new_count: 0,
            })
            .new_count += 1;
    }

    /// A line both sides have: the run ends.
    fn both(&mut self) {
        self.done.extend(self.open.take());
    }
}

impl ViewDiff {
    /// The view of `full` (a text diff against HEAD, `head` HEAD's text)
    /// whose changed rows `in_view` marks (per row of `full`). `None` when
    /// `head` is not the diff's old side.
    pub fn build(full: &FileDiff, head: &[u8], in_view: &[bool]) -> Option<Self> {
        let head_lines = records(head);
        let mut old = Text::default();
        let mut new = Text::default();
        let mut origin: Vec<Origin> = Vec::new();
        let mut run = Run::default();
        // HEAD's next line not yet copied (1-based).
        let mut next = 1u32;
        let copy_to = |upto: u32,
                       next: &mut u32,
                       old: &mut Text,
                       new: &mut Text,
                       origin: &mut Vec<Origin>,
                       run: &mut Run|
         -> Option<()> {
            while *next <= upto {
                let line = head_lines.get(*next as usize - 1)?;
                let newline = line.ends_with(b"\n");
                old.push(without_newline(line), newline);
                new.push(without_newline(line), newline);
                origin.push(Origin::Head(*next));
                run.both();
                *next += 1;
            }
            Some(())
        };
        for (h, hunk) in full.hunks.iter().enumerate() {
            let before = if hunk.old_count == 0 {
                hunk.old_start
            } else {
                hunk.old_start.saturating_sub(1)
            };
            copy_to(before, &mut next, &mut old, &mut new, &mut origin, &mut run)?;
            let end = full.hunks.get(h + 1).map_or(full.line_count(), |n| n.line);
            for row in hunk.line + 1..end {
                let line = full.line(row)?;
                let mine = in_view.get(row).copied().unwrap_or(false);
                match line.kind {
                    LineKind::Hunk => {}
                    LineKind::Context => {
                        let n = line.old_line?;
                        copy_to(n - 1, &mut next, &mut old, &mut new, &mut origin, &mut run)?;
                        let head_line = head_lines.get(n as usize - 1)?;
                        if without_newline(head_line) != line.text {
                            return None;
                        }
                        copy_to(n, &mut next, &mut old, &mut new, &mut origin, &mut run)?;
                    }
                    LineKind::Removed => {
                        let n = line.old_line?;
                        copy_to(n - 1, &mut next, &mut old, &mut new, &mut origin, &mut run)?;
                        let head_line = head_lines.get(n as usize - 1)?;
                        if without_newline(head_line) != line.text {
                            return None;
                        }
                        if mine {
                            run.removed(old.len(), new.len());
                            old.push(line.text, head_line.ends_with(b"\n"));
                            origin.push(Origin::Head(n));
                        }
                        next = n + 1;
                    }
                    LineKind::Added => {
                        if mine {
                            run.added(old.len(), new.len());
                            new.push(line.text, !line.no_newline);
                        } else {
                            run.both();
                            old.push(line.text, !line.no_newline);
                            new.push(line.text, !line.no_newline);
                            origin.push(Origin::Added(u32::try_from(row).ok()?));
                        }
                    }
                }
            }
        }
        let last = u32::try_from(head_lines.len()).ok()?;
        copy_to(last, &mut next, &mut old, &mut new, &mut origin, &mut run)?;
        run.both();
        let (old_records, new_records) = (old.records(), new.records());
        let text = xdiff::unified_changes(
            &old_records,
            &new_records,
            &run.done,
            &xdiff::Options::default(),
        );
        let mut diff = parse_diff(&text).ok()?;
        let oid = view_oid(&old.bytes);
        diff.header = DiffHeader {
            new_file: full.header.new_file && old.bytes.is_empty(),
            old_oid: Some(oid.clone()),
            ..full.header.clone()
        };
        diff.counts = full.counts;
        let mut view = Self {
            diff,
            old: old.bytes,
            oid,
            to_full: Vec::new(),
            origin,
        };
        view.to_full = view.map_rows(full);
        Some(view)
    }

    /// Per row of the view's diff: the full diff's row of each changed line.
    fn map_rows(&self, full: &FileDiff) -> Vec<u32> {
        let mut removed: HashMap<u32, u32> = HashMap::new();
        let mut added: HashMap<u32, u32> = HashMap::new();
        for (row, line) in (0..full.line_count()).filter_map(|i| Some((i, full.line(i)?))) {
            let row = u32::try_from(row).unwrap_or(NONE);
            match line.kind {
                LineKind::Removed => {
                    removed.extend(line.old_line.map(|n| (n, row)));
                }
                LineKind::Added => {
                    added.extend(line.new_line.map(|n| (n, row)));
                }
                LineKind::Context | LineKind::Hunk => {}
            }
        }
        (0..self.diff.line_count())
            .map(|i| match self.diff.line(i) {
                Some(line) if line.kind == LineKind::Removed => line
                    .old_line
                    .and_then(|o| match self.origin.get(o as usize - 1) {
                        Some(Origin::Head(h)) => removed.get(h).copied(),
                        _ => None,
                    })
                    .unwrap_or(NONE),
                Some(line) if line.kind == LineKind::Added => line
                    .new_line
                    .and_then(|n| added.get(&n).copied())
                    .unwrap_or(NONE),
                _ => NONE,
            })
            .collect()
    }

    /// The full diff's row of view row `row`, for a changed line.
    pub fn full_row(&self, row: usize) -> Option<usize> {
        self.to_full
            .get(row)
            .filter(|&&r| r != NONE)
            .map(|&r| r as usize)
    }

    /// The full diff's rows of `rows` (rows of `shown`, the view's diff; a
    /// hunk header stands for its hunk's changed lines), in order, without
    /// repeats. A loaded view's map no longer holds the diff it shows.
    pub fn full_rows(&self, shown: &FileDiff, rows: &[usize]) -> Vec<usize> {
        let mut out: Vec<usize> = crate::changes::expand_hunks(shown, rows)
            .into_iter()
            .filter_map(|r| self.full_row(r))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The view's old-side lines as HEAD keys would anchor them: the HEAD
    /// line each sits on or follows (0 before the first).
    fn head_anchor(&self, old_line: u32, full_keys: &[Option<LineKey>]) -> u32 {
        if old_line == 0 {
            return 0;
        }
        match self.origin.get(old_line as usize - 1) {
            Some(Origin::Head(h)) => *h,
            Some(Origin::Added(row)) => full_keys
                .get(*row as usize)
                .and_then(Option::as_ref)
                .map_or(0, |k| k.old_line),
            None => 0,
        }
    }

    /// Per row of `rows`, a diff of the working file (or a draft of it)
    /// against [`Self::old`]: what it stands for in the full diff, its keys
    /// composed through the old side's origins. `full_keys` are
    /// [`line_keys`] of the full diff this view was built from.
    pub fn compose(&self, rows: &FileDiff, full_keys: &[Option<LineKey>]) -> Vec<RowKey> {
        let mut out = vec![RowKey::None; rows.line_count()];
        let mut nth: HashMap<(u32, Vec<u8>), u32> = HashMap::new();
        for (h, hunk) in rows.hunks.iter().enumerate() {
            let end = rows.hunks.get(h + 1).map_or(rows.line_count(), |n| n.line);
            // The old-side line the next added line follows.
            let mut after = if hunk.old_count == 0 {
                hunk.old_start
            } else {
                hunk.old_start.saturating_sub(1)
            };
            for (i, key) in out.iter_mut().enumerate().take(end).skip(hunk.line + 1) {
                let Some(line) = rows.line(i) else {
                    continue;
                };
                match line.kind {
                    LineKind::Context => after = line.old_line.unwrap_or(after),
                    LineKind::Removed => {
                        let o = line.old_line.unwrap_or(after);
                        after = o;
                        *key = match self.origin.get(o as usize - 1) {
                            Some(Origin::Head(h)) => RowKey::Key(LineKey {
                                added: false,
                                old_line: *h,
                                nth: 0,
                                text: line.text.into(),
                            }),
                            Some(Origin::Added(row)) => RowKey::Other(*row),
                            None => RowKey::None,
                        };
                    }
                    LineKind::Added => {
                        let anchor = self.head_anchor(after, full_keys);
                        // Other views' equal lines at the same place come
                        // first when they sit before it.
                        let mut before = 0;
                        let mut o = after;
                        while o > 0 {
                            match self.origin.get(o as usize - 1) {
                                Some(Origin::Added(row)) => {
                                    if let Some(Some(k)) = full_keys.get(*row as usize) {
                                        if k.old_line != anchor {
                                            break;
                                        }
                                        if *k.text == *line.text {
                                            before += 1;
                                        }
                                    }
                                }
                                _ => break,
                            }
                            o -= 1;
                        }
                        let n = nth.entry((anchor, line.text.to_vec())).or_insert(0);
                        *key = RowKey::Key(LineKey {
                            added: true,
                            old_line: anchor,
                            nth: before + *n,
                            text: line.text.into(),
                        });
                        *n += 1;
                    }
                    LineKind::Hunk => {}
                }
            }
        }
        out
    }
}

/// What a view of one file is built from: the view and the file's picks
/// per group (`index`: the view's group index, `None` for Ungrouped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewSpec {
    pub view: GroupView,
    pub index: Option<usize>,
    pub picks: Vec<FilePick>,
}

/// A view of a file's diff as a load built it, with what rebuilds it
/// without git when the picks change.
#[derive(Debug, PartialEq, Eq)]
pub struct LoadedView {
    pub spec: ViewSpec,
    /// The file's diff against HEAD.
    pub full: Arc<FileDiff>,
    /// HEAD's text of the file.
    pub head: Arc<Vec<u8>>,
    /// The rows' map (its diff is the one the slot shows).
    pub map: ViewDiff,
    /// The view's old side.
    pub old: Arc<OldFile>,
}

impl LoadedView {
    /// The view `spec` of `full` (HEAD's text `head`): the rows to show and
    /// what maps them, or `None` when the view shows `full` as it is (or
    /// `head` is not its old side).
    pub fn build(
        spec: ViewSpec,
        full: Arc<FileDiff>,
        head: Arc<Vec<u8>>,
    ) -> Option<(FileDiff, Self)> {
        if full.decoded.is_some()
            || full.header.renamed_from.is_some()
            || full.header.copied_from.is_some()
        {
            return None;
        }
        let rows = view_rows(&spec.picks, spec.index, &full)?;
        let mut map = ViewDiff::build(&full, &head, &rows)?;
        let diff = std::mem::take(&mut map.diff);
        let old = Arc::new(OldFile::new(map.oid.clone(), std::mem::take(&mut map.old)));
        Some((
            diff,
            Self {
                spec,
                full,
                head,
                map,
                old,
            },
        ))
    }
}

/// The stand-in blob id of a view's old side `text`.
fn view_oid(text: &[u8]) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    format!("view-{:016x}{:08x}", hasher.finish(), text.len())
}

/// Per row of `full` (a file's diff against HEAD), whether view `view`
/// holds that changed line, given the file's picks per group
/// (`view_index`: the viewed group's index, `None` for Ungrouped). `None`
/// when the view takes the whole diff as it is: every changed line is the
/// view's, or the file is not split by lines (whole, as staged).
pub(crate) fn view_rows(
    picks: &[FilePick],
    view_index: Option<usize>,
    full: &FileDiff,
) -> Option<Vec<bool>> {
    if full.content != DiffContent::Text
        || picks.contains(&FilePick::AsStaged)
        || !picks.iter().any(|p| matches!(p, FilePick::Lines(_)))
    {
        return None;
    }
    let keys = line_keys(full);
    let owner = owners(picks, keys.iter().flatten());
    let rows: Vec<bool> = keys
        .iter()
        .map(|key| {
            key.as_ref()
                .is_some_and(|k| owner.get(k).copied() == view_index)
        })
        .collect();
    let all = keys
        .iter()
        .zip(&rows)
        .all(|(key, mine)| key.is_none() || *mine);
    (!all).then_some(rows)
}

impl Selection {
    /// The index of view `view`'s group (`None` for Ungrouped), or `Err`
    /// when the group is gone.
    pub(crate) fn view_index(&self, view: GroupView) -> Result<Option<usize>, ()> {
        match view {
            GroupView::Group(id) => self.group_index(id).map(Some).ok_or(()),
            GroupView::Ungrouped => Ok(None),
        }
    }

    /// Whether view `view` holds lines of `path`: a group's view the files
    /// its group picks anything of, Ungrouped the files with lines no group
    /// holds.
    pub fn view_holds(&self, view: GroupView, path: &Path) -> bool {
        let Some(entry) = self.files.get(path) else {
            return false;
        };
        match self.view_index(view) {
            Ok(Some(index)) => entry.picks[index] != FilePick::Excluded,
            Ok(None) => {
                entry.picks.iter().all(|p| *p == FilePick::Excluded)
                    || super::partly_ungrouped(entry)
            }
            Err(()) => false,
        }
    }

    /// [`view_rows`] of `path` (`None`: the view shows its diff whole).
    pub fn view_rows(&self, view: GroupView, path: &Path, full: &FileDiff) -> Option<Vec<bool>> {
        let entry = self.files.get(path)?;
        let index = self.view_index(view).ok()?;
        view_rows(&entry.picks, index, full)
    }

    /// The picks of `path` per group, for a job that builds views.
    pub(crate) fn file_picks(&self, path: &Path) -> Option<Vec<FilePick>> {
        self.files.get(path).map(|e| e.picks.clone())
    }

    /// The keys of `path` view `view` holds when it holds part of the file
    /// (a group's line pick, or the lines no group holds of a split file);
    /// `None` when it holds the file whole or nothing of it.
    pub fn view_keys(&self, view: GroupView, path: &Path) -> Option<Vec<LineKey>> {
        let entry = self.files.get(path)?;
        match self.view_index(view).ok()? {
            Some(index) => match &entry.picks[index] {
                FilePick::Lines(keys) => Some(keys.clone()),
                _ => None,
            },
            None => {
                let known = entry.known.as_ref()?;
                if !super::partly_ungrouped(entry) {
                    return None;
                }
                let held = owners(&entry.picks, &known.keys);
                Some(
                    known
                        .keys
                        .iter()
                        .filter(|k| !held.contains_key(k))
                        .cloned()
                        .collect(),
                )
            }
        }
    }

    /// The group index `target` names, making a new group (not selected:
    /// the view and selection stay) for [`MoveTarget::NewGroup`]; `Ok(None)`
    /// for Ungrouped, `Err` when the group is gone.
    fn target_index(&mut self, target: MoveTarget) -> Result<Option<usize>, ()> {
        match target {
            MoveTarget::Group(id) => self.group_index(id).map(Some).ok_or(()),
            MoveTarget::NewGroup => {
                let selected = self.selected_group().id;
                self.new_group();
                self.select_group(selected);
                Ok(Some(self.groups.len() - 1))
            }
            MoveTarget::Ungrouped => Ok(None),
        }
    }

    /// Moves `rows` of `path` (rows of `full`, its diff against HEAD; a hunk
    /// header stands for its hunk) to `target`, taking them from whichever
    /// group held them. Returns whether anything could move.
    pub fn move_lines(
        &mut self,
        target: MoveTarget,
        path: &Path,
        full: &FileDiff,
        rows: &[usize],
    ) -> bool {
        let keys = line_keys(full);
        let changed: Vec<LineKey> = crate::changes::expand_hunks(full, rows)
            .into_iter()
            .filter_map(|i| keys.get(i).cloned().flatten())
            .collect();
        if changed.is_empty() || !self.files.contains_key(path) {
            return false;
        }
        match self.target_index(target) {
            Ok(Some(index)) => self.pick_keys(index, path, &keys, &changed, true),
            Ok(None) => self.ungroup_keys(path, &keys, &changed),
            Err(()) => false,
        }
    }

    /// Moves whole files to `target` (or, with `view`, a split file's lines
    /// that view holds). Returns whether any had an entry.
    pub fn move_files(
        &mut self,
        target: MoveTarget,
        paths: &[std::path::PathBuf],
        view: Option<GroupView>,
    ) -> bool {
        if !paths.iter().any(|p| self.files.contains_key(p)) {
            return false;
        }
        let Ok(index) = self.target_index(target) else {
            return false;
        };
        let mut any = false;
        for path in paths {
            let part = view.and_then(|v| self.view_keys(v, path));
            let Some(entry) = self.files.get_mut(path) else {
                continue;
            };
            any = true;
            let Some(keys) = part else {
                match index {
                    Some(index) => {
                        entry.picks[index] = FilePick::Included;
                        crate::changes::settle(entry, index);
                    }
                    None => {
                        entry.picks.fill(FilePick::Excluded);
                        entry.known = None;
                    }
                }
                continue;
            };
            let all: Vec<Option<LineKey>> = entry
                .known
                .as_ref()
                .map(|k| k.keys.iter().cloned().map(Some).collect())
                .unwrap_or_default();
            match index {
                Some(index) => self.pick_keys(index, path, &all, &keys, true),
                None => self.ungroup_keys(path, &all, &keys),
            };
        }
        any
    }

    /// Takes `changed` (keys of `keys`, one diff's) from every group.
    fn ungroup_keys(&mut self, path: &Path, keys: &[Option<LineKey>], changed: &[LineKey]) -> bool {
        let head = self.head.clone();
        let Some(entry) = self.files.get_mut(path) else {
            return false;
        };
        if keys.iter().flatten().next().is_none() {
            return false;
        }
        let taken: std::collections::HashSet<&LineKey> = changed.iter().collect();
        if entry.known.is_none() {
            entry.known = Some(super::Known {
                head,
                keys: keys.iter().flatten().cloned().collect(),
                stamp: None,
            });
        }
        for pick in &mut entry.picks {
            *pick = crate::changes::without_keys(pick, keys, &taken);
        }
        super::settle_known(entry);
        true
    }

    /// Marks `path` as typed in group `id`'s view and saved: the next check
    /// of its diff puts new blocks by that view's rule.
    pub fn typed_in(&mut self, path: &Path, id: GroupId) {
        if let Some(entry) = self.files.get_mut(path) {
            entry.typed = Some(id);
        }
    }

    /// Per row of `rows` (what [`ViewDiff::compose`] made of them, `full`
    /// keys of the full diff the view was built from): the group each
    /// changed row belongs to, typed rows by the view's rule (the typing
    /// group `view`'s index; `None` outside a group's view, B1's rule).
    pub fn composed_groups(
        &self,
        path: &Path,
        rows: &[RowKey],
        full: &[Option<LineKey>],
        view: Option<GroupView>,
    ) -> Vec<Option<GroupId>> {
        let Some(entry) = self.files.get(path) else {
            return vec![None; rows.len()];
        };
        let typing = view
            .and_then(GroupView::id)
            .and_then(|id| self.group_index(id));
        let new: Vec<LineKey> = rows
            .iter()
            .filter_map(|r| match r {
                RowKey::Key(k) => Some(k.clone()),
                _ => None,
            })
            .collect();
        let old: Vec<LineKey> = entry
            .known
            .as_ref()
            .map(|k| k.keys.clone())
            .unwrap_or_else(|| full.iter().flatten().cloned().collect());
        let old_owner = owners(&entry.picks, &old);
        let held = owners(&entry.picks, &new);
        let owner_of: HashMap<&LineKey, Option<usize>> = new
            .iter()
            .zip(super::edited_owners(&old, &new, &old_owner, &held, typing))
            .collect();
        let full_owner = owners(&entry.picks, full.iter().flatten());
        rows.iter()
            .map(|row| {
                let group = match row {
                    RowKey::None => None,
                    RowKey::Key(k) => owner_of.get(k).copied().flatten(),
                    RowKey::Other(r) => full
                        .get(*r as usize)
                        .and_then(Option::as_ref)
                        .and_then(|k| full_owner.get(k).copied()),
                };
                group.map(|g| self.groups[g].id)
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
