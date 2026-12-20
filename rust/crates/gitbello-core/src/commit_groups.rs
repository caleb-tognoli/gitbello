//! Commit groups (docs/ARCHITECTURE.md §3.10): several planned commits in
//! the Changes view, each with its own lines and message, kept inside the
//! commit [`Selection`]. Each file's entry holds one [`FilePick`] per group;
//! a line belongs to at most one group, and what no group holds is
//! ungrouped. The selected group drives the rest of `Selection`'s API, so
//! with one group the selection is the single commit it always was.
//!
//! Rules while there are two or more groups:
//! - A file changed for the first time, or whose index blob changed outside
//!   gitbello, is ungrouped (every group leaves it).
//! - A file one group holds whole stays whole: new changes in it are that
//!   group's. A wholly ungrouped file stays ungrouped.
//! - A file split between groups (some group holds part of it) keeps the
//!   keys of its diff ([`Known`]); when its fresh diff arrives
//!   ([`Selection::reconcile_file`]), lines that went away drop, and a new
//!   line inside a block of changed lines whose grouped lines all belong to
//!   one group joins that group (blocks shared by groups and new blocks are
//!   ungrouped).
//! - After HEAD moves, a split file's lines are matched by content (an LCS
//!   of the old keys against the new diff's); lines that no longer match
//!   are ungrouped.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::changes::{
    from_keys, line_keys, settle, CommitPlan, Entry, FilePick, LineKey, PickSummary, Selection,
};
use crate::diff::FileDiff;
use crate::repo::{FileState, RepoStatus};

mod counts;
mod deleted;
mod run;
mod saved;
mod view;
pub use counts::{GroupCounts, GroupReads, LineCounts, WholeCheck, WholeLines};
pub use deleted::DeletedGroup;
pub use run::{run_inputs, run_writes, RunBlock, RunOutcome, RunStep};
pub use saved::{SavedFile, SavedGroups, SavedPick};
pub(crate) use view::view_rows;
pub use view::{is_view_oid, GroupView, LoadedView, MoveTarget, RowKey, ViewDiff, ViewSpec};

/// A group's id, stable while the selection lives (not across restarts).
pub type GroupId = u64;

/// One planned commit: its message (`summary` empty until typed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: GroupId,
    pub summary: String,
    pub body: String,
}

impl Group {
    pub(crate) fn new(id: GroupId) -> Self {
        Self {
            id,
            summary: String::new(),
            body: String::new(),
        }
    }
}

/// The keys of a split file's diff, in diff order, as they were when its
/// lines were last checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Known {
    /// HEAD the keys anchor to.
    pub(crate) head: Option<String>,
    pub(crate) keys: Vec<LineKey>,
    /// The working file as it was then (`None`: never checked on disk).
    pub(crate) stamp: Option<FileStamp>,
}

/// What a file on disk looked like: a change of either means its diff may
/// have changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

impl FileStamp {
    /// The stamp of the file at `path`, `None` when it cannot be read.
    pub fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}

/// A split file whose diff the groups need again (see
/// [`Selection::stale_split_files`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitFile {
    pub path: PathBuf,
    /// The stamp seen when it was last checked; the file needs no new diff
    /// while its stamp is the same (and HEAD has not moved).
    pub stamp: Option<FileStamp>,
}

/// A split file and what was seen of it (see [`Selection::split_checks`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitCheck {
    pub path: PathBuf,
    /// Its stamp when last checked (`None`: never).
    pub seen: Option<FileStamp>,
    /// Its keys anchor to another HEAD.
    pub moved: bool,
}

impl SplitCheck {
    /// Whether the file needs a new diff, its stamp being `now`.
    pub fn needs_diff(&self, now: Option<FileStamp>) -> bool {
        self.moved || self.seen.is_none() || self.seen != now
    }
}

/// A file with lines no group holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UngroupedFile {
    pub path: PathBuf,
    /// No group holds any of it.
    pub whole: bool,
}

impl Selection {
    /// The groups, in commit order (one while there are no commit groups).
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// Whether there are two or more groups (the chips show).
    pub fn has_groups(&self) -> bool {
        self.groups.len() > 1
    }

    /// The selected group.
    pub fn selected_group(&self) -> &Group {
        &self.groups[self.active]
    }

    pub fn group_index(&self, id: GroupId) -> Option<usize> {
        self.groups.iter().position(|g| g.id == id)
    }

    /// Selects group `id`. Returns whether it exists.
    pub fn select_group(&mut self, id: GroupId) -> bool {
        match self.group_index(id) {
            Some(index) => {
                self.active = index;
                true
            }
            None => false,
        }
    }

    /// Adds an empty group after the others and selects it. The first call
    /// keeps what is picked as group 1 (with its message), so the new group
    /// is group 2.
    pub fn new_group(&mut self) -> GroupId {
        let id = self.next_id;
        self.next_id += 1;
        self.groups.push(Group::new(id));
        for entry in self.files.values_mut() {
            entry.picks.push(FilePick::Excluded);
        }
        self.active = self.groups.len() - 1;
        id
    }

    /// Deletes group `id`: its lines become ungrouped. Down to one group,
    /// what is left is the single selection (ungrouped lines unpicked). The
    /// last group cannot be deleted. Returns whether it deleted.
    pub fn delete_group(&mut self, id: GroupId) -> bool {
        self.remove_group(id)
    }

    /// Removes group `id` after its commit landed (see
    /// [`Self::commit_landed`]) or when it is deleted.
    fn remove_group(&mut self, id: GroupId) -> bool {
        let Some(index) = self.group_index(id).filter(|_| self.groups.len() > 1) else {
            return false;
        };
        let selected = self.groups[self.active].id;
        self.groups.remove(index);
        for entry in self.files.values_mut() {
            entry.picks.remove(index);
            settle_known(entry);
        }
        self.active = self
            .group_index(selected)
            .unwrap_or_else(|| index.saturating_sub(1));
        true
    }

    /// Moves group `id` to position `to` (clamped). Returns whether it moved.
    pub fn move_group(&mut self, id: GroupId, to: usize) -> bool {
        let Some(from) = self.group_index(id) else {
            return false;
        };
        let to = to.min(self.groups.len() - 1);
        if from == to {
            return false;
        }
        let selected = self.groups[self.active].id;
        let group = self.groups.remove(from);
        self.groups.insert(to, group);
        for entry in self.files.values_mut() {
            let pick = entry.picks.remove(from);
            entry.picks.insert(to, pick);
        }
        self.active = self.group_index(selected).unwrap_or(0);
        true
    }

    /// Sets group `id`'s message. Returns whether the group exists.
    pub fn set_group_message(&mut self, id: GroupId, summary: &str, body: &str) -> bool {
        let Some(index) = self.group_index(id) else {
            return false;
        };
        let group = &mut self.groups[index];
        group.summary = summary.to_owned();
        group.body = body.to_owned();
        true
    }

    /// Moves `lines` of `path` (indices into `diff`, its diff against HEAD;
    /// a hunk header stands for its hunk) to group `id`, taking them from
    /// whichever group held them. Returns whether anything could move.
    pub fn move_lines_to(
        &mut self,
        id: GroupId,
        path: &Path,
        diff: &FileDiff,
        lines: &[usize],
    ) -> bool {
        let Some(index) = self.group_index(id) else {
            return false;
        };
        let keys = line_keys(diff);
        let changed: Vec<LineKey> = crate::changes::expand_hunks(diff, lines)
            .into_iter()
            .filter_map(|i| keys.get(i).cloned().flatten())
            .collect();
        self.pick_keys(index, path, &keys, &changed, true)
    }

    /// Moves whole files to group `id`. Returns whether any had an entry.
    pub fn move_files_to(&mut self, id: GroupId, paths: &[PathBuf]) -> bool {
        let Some(index) = self.group_index(id) else {
            return false;
        };
        let mut any = false;
        for path in paths {
            if let Some(entry) = self.files.get_mut(path) {
                entry.picks[index] = FilePick::Included;
                settle(entry, index);
                any = true;
            }
        }
        any
    }

    /// The pick of `path` in group `id`.
    pub fn group_pick(&self, id: GroupId, path: &Path) -> Option<&FilePick> {
        let index = self.group_index(id)?;
        self.files.get(path).map(|e| &e.picks[index])
    }

    /// The groups holding something of `path`, in order.
    pub fn file_groups(&self, path: &Path) -> Vec<GroupId> {
        let Some(entry) = self.files.get(path) else {
            return Vec::new();
        };
        self.groups
            .iter()
            .zip(&entry.picks)
            .filter(|(_, pick)| **pick != FilePick::Excluded)
            .map(|(group, _)| group.id)
            .collect()
    }

    /// Per line of `diff` (the file's diff against HEAD): the group holding
    /// that changed line, `None` for ungrouped lines, context and hunk
    /// headers. An as-staged file has no line owners.
    pub fn line_groups(&self, path: &Path, diff: &FileDiff) -> Vec<Option<GroupId>> {
        let keys = line_keys(diff);
        let Some(entry) = self.files.get(path) else {
            return vec![None; keys.len()];
        };
        let owners = owners(&entry.picks, keys.iter().flatten());
        keys.iter()
            .map(|key| {
                let group = owners.get(key.as_ref()?)?;
                Some(self.groups[*group].id)
            })
            .collect()
    }

    /// [`Selection::summary`] of group `id`.
    pub fn group_summary(
        &self,
        id: GroupId,
        shown: impl FnMut(&Path) -> bool,
    ) -> Option<PickSummary> {
        Some(self.summary_of(self.group_index(id)?, shown))
    }

    /// The files with lines no group holds, by path. Empty with one group
    /// (what is not picked then is simply left out).
    pub fn ungrouped(&self) -> Vec<UngroupedFile> {
        if !self.has_groups() {
            return Vec::new();
        }
        let mut out: Vec<UngroupedFile> = self
            .files
            .iter()
            .filter_map(|(path, entry)| {
                let whole = entry.picks.iter().all(|p| *p == FilePick::Excluded);
                (whole || partly_ungrouped(entry)).then(|| UngroupedFile {
                    path: path.clone(),
                    whole,
                })
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// What committing group `id` alone writes.
    pub fn group_plan(&self, id: GroupId, status: &RepoStatus) -> Option<CommitPlan> {
        let index = self.group_index(id)?;
        Some(self.plan_with(status, |entry| Some(entry.picks[index].clone())))
    }

    /// What groups 1 to `count` together write: the tree of the `count`th
    /// commit of a run made from the HEAD the keys anchor to.
    pub fn groups_plan(&self, count: usize, status: &RepoStatus) -> CommitPlan {
        let count = count.min(self.groups.len());
        self.plan_with(status, |entry| union(&entry.picks[..count]))
    }

    /// Takes back group `id` after gitbello committed it on its own (HEAD
    /// moved and the committed files' index entries were reset): the group
    /// goes, and the other groups keep their picks through the index
    /// changes that commit made (with one group left too). Their split
    /// files are matched onto the new
    /// HEAD once their diffs come in ([`Self::stale_split_files`],
    /// [`Self::reconcile_file`]). The last group left stays as the single
    /// selection, its message cleared, its committed lines going once its
    /// files are matched. Returns whether the group was there.
    pub fn commit_landed(&mut self, id: GroupId) -> bool {
        if !self.remove_group(id) {
            let Some(group) = self.groups.first_mut().filter(|g| g.id == id) else {
                return false;
            };
            group.summary.clear();
            group.body.clear();
        }
        for entry in self.files.values_mut() {
            entry.keep = true;
        }
        true
    }

    /// Puts back `snapshot`, the selection as it was before commits of its
    /// groups that were just undone: every group with its lines, the
    /// entries kept through the index change the undo made. Groups this
    /// selection still holds keep their current messages, except `landed`
    /// ones (committed, then undone).
    pub fn restore_snapshot(&mut self, mut snapshot: Selection, landed: &[GroupId]) {
        for group in &mut snapshot.groups {
            if landed.contains(&group.id) {
                continue;
            }
            if let Some(now) = self.groups.iter().find(|g| g.id == group.id) {
                group.summary.clone_from(&now.summary);
                group.body.clone_from(&now.body);
            }
        }
        for entry in snapshot.files.values_mut() {
            entry.keep = true;
        }
        snapshot.next_id = snapshot.next_id.max(self.next_id);
        *self = snapshot;
    }

    /// The status rules with two or more groups (see the module docs).
    pub(crate) fn reconcile_groups(&mut self, status: &RepoStatus) {
        let head_moved = self.seeded && self.head != status.oid;
        self.seeded = true;
        self.head = status.oid.clone();
        let count = self.groups.len();
        let mut files = HashMap::new();
        for change in &status.changes {
            if matches!(change.state, FileState::Ignored | FileState::Unmerged(_)) {
                continue;
            }
            let entry = match self.files.remove(&change.path) {
                Some(mut entry)
                    if entry.keep || head_moved || entry.seen_index == change.index_oid =>
                {
                    entry.keep = false;
                    entry.seen_index = change.index_oid.clone();
                    entry
                }
                _ => Entry::new(vec![FilePick::Excluded; count], change.index_oid.clone()),
            };
            files.insert(change.path.clone(), entry);
        }
        self.files = files;
    }

    /// The split files the groups may need fresh diffs of, each with what
    /// was seen of it: with one group, only files kept through a HEAD move
    /// gitbello made (see [`Self::commit_landed`]).
    pub fn split_checks(&self) -> Vec<SplitCheck> {
        let mut out: Vec<SplitCheck> = self
            .files
            .iter()
            .filter_map(|(path, entry)| {
                if entry.picks.contains(&FilePick::AsStaged)
                    || !entry.picks.iter().any(|p| matches!(p, FilePick::Lines(_)))
                {
                    return None;
                }
                let known = entry.known.as_ref();
                let moved = known.is_some_and(|k| k.head != self.head);
                (self.has_groups() || moved).then(|| SplitCheck {
                    path: path.clone(),
                    seen: known.and_then(|k| k.stamp),
                    moved,
                })
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// The split files whose diffs the groups need: those never checked on
    /// disk, those checked against another HEAD, and those whose file on
    /// disk changed since (`stamp` gives a path's stamp now).
    pub fn stale_split_files(
        &self,
        mut stamp: impl FnMut(&Path) -> Option<FileStamp>,
    ) -> Vec<SplitFile> {
        self.split_checks()
            .into_iter()
            .filter_map(|check| {
                let now = stamp(&check.path);
                check.needs_diff(now).then_some(SplitFile {
                    path: check.path,
                    stamp: now,
                })
            })
            .collect()
    }

    /// Brings split file `path`'s lines up to date with `diff`, its fresh
    /// diff against the current HEAD (read when its file had `stamp`).
    /// Returns whether its picks changed.
    pub fn reconcile_file(
        &mut self,
        path: &Path,
        diff: &FileDiff,
        stamp: Option<FileStamp>,
    ) -> bool {
        let head = self.head.clone();
        let Some(entry) = self.files.get_mut(path) else {
            return false;
        };
        let typed = entry.typed.take();
        if entry.picks.contains(&FilePick::AsStaged)
            || !entry.picks.iter().any(|p| matches!(p, FilePick::Lines(_)))
        {
            return false;
        }
        let line_keys = line_keys(diff);
        let new: Vec<LineKey> = line_keys.iter().flatten().cloned().collect();
        let known = entry.known.take().unwrap_or_else(|| Known {
            head: head.clone(),
            keys: new.clone(),
            stamp: None,
        });
        // Lines typed in a group's view and saved: new blocks go by the
        // view's rule (see [`edited_owners`]).
        let typed = typed.and_then(|id| self.groups.iter().position(|g| g.id == id));
        let old_owner = owners(&entry.picks, &known.keys);
        let new_owner: Vec<Option<usize>> = if known.head != head {
            matched_owners(&known.keys, &new, &old_owner)
        } else {
            let held = owners(&entry.picks, &new);
            edited_owners(&known.keys, &new, &old_owner, &held, typed)
        };
        let before = entry.picks.clone();
        let mut held: Vec<HashSet<LineKey>> = vec![HashSet::new(); entry.picks.len()];
        for (key, owner) in new.iter().zip(&new_owner) {
            if let Some(group) = owner {
                held[*group].insert(key.clone());
            }
        }
        for (pick, keys) in entry.picks.iter_mut().zip(held) {
            *pick = from_keys(keys, new.len());
        }
        entry.known = Some(Known {
            head,
            keys: new,
            stamp,
        });
        settle_known(entry);
        entry.picks != before
    }
}

/// Forgets a file's known keys once no group splits it.
fn settle_known(entry: &mut Entry) {
    if !entry.picks.iter().any(|p| matches!(p, FilePick::Lines(_))) {
        entry.known = None;
    }
}

/// Which group (by index) holds each of `keys` (one diff's), for those a
/// group holds.
fn owners<'a>(
    picks: &[FilePick],
    keys: impl IntoIterator<Item = &'a LineKey>,
) -> HashMap<&'a LineKey, usize> {
    let mut out = HashMap::new();
    for key in keys {
        let group = picks.iter().position(|pick| match pick {
            FilePick::Included => true,
            FilePick::Lines(held) => held.binary_search(key).is_ok(),
            FilePick::Excluded | FilePick::AsStaged => false,
        });
        if let Some(group) = group {
            out.insert(key, group);
        }
    }
    out
}

/// Whether some known line of a split file is in no group.
fn partly_ungrouped(entry: &Entry) -> bool {
    let Some(known) = &entry.known else {
        return false;
    };
    if entry
        .picks
        .iter()
        .any(|p| matches!(p, FilePick::Included | FilePick::AsStaged))
    {
        return false;
    }
    let held: HashSet<&LineKey> = entry
        .picks
        .iter()
        .filter_map(|p| match p {
            FilePick::Lines(keys) => Some(keys.iter()),
            _ => None,
        })
        .flatten()
        .collect();
    known.keys.iter().any(|k| !held.contains(k))
}

/// The picks of several groups together.
fn union(picks: &[FilePick]) -> Option<FilePick> {
    let mut lines: Vec<LineKey> = Vec::new();
    let mut staged = false;
    for pick in picks {
        match pick {
            FilePick::Included => return Some(FilePick::Included),
            FilePick::AsStaged => staged = true,
            FilePick::Lines(keys) => lines.extend(keys.iter().cloned()),
            FilePick::Excluded => {}
        }
    }
    if staged {
        return Some(FilePick::AsStaged);
    }
    if lines.is_empty() {
        return Some(FilePick::Excluded);
    }
    lines.sort();
    lines.dedup();
    Some(FilePick::Lines(lines))
}

/// Where a key sits in HEAD: a removed line on its line (`2n`), an added
/// line in the gap after the line it follows (`2n + 1`).
fn span_of(key: &LineKey) -> u64 {
    2 * u64::from(key.old_line) + u64::from(key.added)
}

/// The blocks of consecutive changed lines among `keys` (one diff's, in
/// diff order): each block's span in HEAD and its keys' indices. In git's
/// diffs a block's removed lines come first, then its added lines, and
/// blocks are apart by at least one unchanged line.
fn blocks(keys: &[LineKey]) -> Vec<((u64, u64), Vec<usize>)> {
    let mut out: Vec<((u64, u64), Vec<usize>)> = Vec::new();
    let mut prev: Option<&LineKey> = None;
    for (i, key) in keys.iter().enumerate() {
        let joins = prev.is_some_and(|p| match (p.added, key.added) {
            (false, false) => key.old_line == p.old_line + 1,
            (false, true) | (true, true) => key.old_line == p.old_line,
            (true, false) => false,
        });
        let span = span_of(key);
        match out.last_mut() {
            Some(((start, end), members)) if joins => {
                *start = (*start).min(span);
                *end = (*end).max(span);
                members.push(i);
            }
            _ => out.push(((span, span), vec![i])),
        }
        prev = Some(key);
    }
    out
}

/// The edit rule (same HEAD): lines still there keep their group (`held`:
/// the groups holding the new diff's keys now), lines gone drop, and a new
/// line joins the one group holding the grouped lines
/// of the old blocks its block overlaps; otherwise it is ungrouped.
/// Lines typed in group `view`'s view (its index) go by that view's rule
/// instead: a block touching only one other group's lines joins it, any
/// other new block joins `view`.
pub(crate) fn edited_owners(
    old: &[LineKey],
    new: &[LineKey],
    old_owner: &HashMap<&LineKey, usize>,
    held: &HashMap<&LineKey, usize>,
    view: Option<usize>,
) -> Vec<Option<usize>> {
    let old_blocks = blocks(old);
    let mut owners: Vec<Option<usize>> = new.iter().map(|k| held.get(k).copied()).collect();
    // A new line a group already took (picked before its diff was checked)
    // stays there.
    let known: HashSet<&LineKey> = old.iter().chain(held.keys().copied()).collect();
    for ((start, end), members) in blocks(new) {
        if members.iter().all(|&i| known.contains(&new[i])) {
            continue;
        }
        let mut groups: HashSet<usize> = HashSet::new();
        for ((s, e), old_members) in &old_blocks {
            if *s <= end && start <= *e {
                groups.extend(
                    old_members
                        .iter()
                        .filter_map(|&i| old_owner.get(&old[i]).copied()),
                );
            }
        }
        let one = (groups.len() == 1)
            .then(|| groups.iter().next().copied())
            .flatten();
        let joined = match view {
            Some(view) if groups.contains(&view) => Some(view),
            Some(view) => one.or(Some(view)),
            None => one,
        };
        for &i in &members {
            if !known.contains(&new[i]) {
                owners[i] = joined;
            }
        }
    }
    owners
}

/// Most cells the LCS of a HEAD move fills before it falls back to matching
/// in order.
const LCS_CELLS: usize = 4_000_000;

/// The HEAD move rule: `old` and `new` matched by kind and text in order
/// (their longest common subsequence); a matched line keeps its group, the
/// rest are ungrouped.
fn matched_owners(
    old: &[LineKey],
    new: &[LineKey],
    old_owner: &HashMap<&LineKey, usize>,
) -> Vec<Option<usize>> {
    let same = |a: &LineKey, b: &LineKey| a.added == b.added && a.text == b.text;
    let mut owners = vec![None; new.len()];
    for (o, n) in match_in_order(old, new, same) {
        owners[n] = old_owner.get(&old[o]).copied();
    }
    owners
}

/// Pairs `(index in a, index in b)` of a longest common subsequence of `a`
/// and `b` under `same` (the common ends trimmed first; past
/// [`LCS_CELLS`], a greedy match in order instead).
fn match_in_order<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let prefix = a.iter().zip(b).take_while(|(x, y)| same(x, y)).count();
    pairs.extend((0..prefix).map(|i| (i, i)));
    let (a_rest, b_rest) = (&a[prefix..], &b[prefix..]);
    let suffix = a_rest
        .iter()
        .rev()
        .zip(b_rest.iter().rev())
        .take_while(|(x, y)| same(x, y))
        .count();
    let (a_mid, b_mid) = (
        &a_rest[..a_rest.len() - suffix],
        &b_rest[..b_rest.len() - suffix],
    );
    let (n, m) = (a_mid.len(), b_mid.len());
    if n.saturating_mul(m) <= LCS_CELLS {
        // lengths[i][j]: the LCS of a_mid[i..] and b_mid[j..].
        let width = m + 1;
        let mut lengths = vec![0u32; (n + 1) * width];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lengths[i * width + j] = if same(&a_mid[i], &b_mid[j]) {
                    lengths[(i + 1) * width + j + 1] + 1
                } else {
                    lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if same(&a_mid[i], &b_mid[j]) {
                pairs.push((prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    } else {
        let mut i = 0;
        for (j, item) in b_mid.iter().enumerate() {
            if let Some(found) = a_mid[i..].iter().position(|x| same(x, item)) {
                pairs.push((prefix + i + found, prefix + j));
                i += found + 1;
            }
        }
    }
    let (a_end, b_end) = (prefix + n, prefix + m);
    pairs.extend((0..suffix).map(|k| (a_end + k, b_end + k)));
    pairs
}

#[cfg(test)]
mod tests;
