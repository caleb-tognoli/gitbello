//! Changed lines per commit group (a group chip's card: "3 files · 12
//! lines"). A file a group splits counts its held keys (no I/O); a file
//! held whole counts its lines from [`WholeLines`], read by the group
//! diffs job only when the file's stamp or HEAD changed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::{FileStamp, GroupView};
use crate::changes::{FilePick, LineKey, Selection};

/// What a group (or Ungrouped) holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GroupCounts {
    pub files: usize,
    /// Lines added and removed; `None` while a whole file's count is not
    /// read yet.
    pub lines: Option<u32>,
    /// Part of `lines` is guessed from a file's size.
    pub estimate: bool,
}

/// A whole file's changed lines, as read for its stamp and HEAD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WholeLines {
    pub stamp: Option<FileStamp>,
    pub head: Option<String>,
    pub lines: u32,
    /// Guessed from the size (a large new file).
    pub estimate: bool,
}

/// A file held whole whose count may be stale (see
/// [`LineCounts::checks`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WholeCheck {
    pub path: PathBuf,
    /// Its stamp when last counted (`None`: never, or under another HEAD).
    pub seen: Option<FileStamp>,
    pub untracked: bool,
}

impl WholeCheck {
    /// Whether the file needs counting again, its stamp being `now`.
    pub fn needs_count(&self, now: Option<FileStamp>) -> bool {
        self.seen.is_none() || self.seen != now
    }
}

/// The whole files' counts of one worktree.
#[derive(Debug, Clone, Default)]
pub struct LineCounts {
    files: HashMap<PathBuf, WholeLines>,
}

impl LineCounts {
    /// The files held whole (no group splits them by lines) with the stamp
    /// they were counted at under `selection`'s HEAD. Empty with one
    /// group: nothing counts.
    pub fn checks(
        &self,
        selection: &Selection,
        untracked: impl Fn(&Path) -> bool,
    ) -> Vec<WholeCheck> {
        if !selection.has_groups() {
            return Vec::new();
        }
        let mut out: Vec<WholeCheck> = selection
            .files
            .iter()
            .filter(|(_, e)| !e.picks.iter().any(|p| matches!(p, FilePick::Lines(_))))
            .map(|(path, _)| WholeCheck {
                path: path.clone(),
                seen: self
                    .files
                    .get(path)
                    .filter(|w| w.head == selection.head)
                    .and_then(|w| w.stamp),
                untracked: untracked(path),
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// Takes in counts read for `head`, and forgets files no longer
    /// changed.
    pub fn update(&mut self, read: Vec<(PathBuf, WholeLines)>, selection: &Selection) {
        self.files.extend(read);
        self.files
            .retain(|path, _| selection.files.contains_key(path));
    }

    fn lines(&self, path: &Path, head: &Option<String>) -> Option<&WholeLines> {
        self.files.get(path).filter(|w| &w.head == head)
    }
}

impl Selection {
    /// The files and changed lines `view` holds: a split file its keys, a
    /// file held whole its count from `whole`.
    pub fn group_counts(&self, view: GroupView, whole: &LineCounts) -> GroupCounts {
        let Ok(index) = self.view_index(view) else {
            return GroupCounts::default();
        };
        let mut counts = GroupCounts {
            files: 0,
            lines: Some(0),
            estimate: false,
        };
        let mut add = |n: Option<u32>, estimate: bool| {
            counts.files += 1;
            counts.lines = counts.lines.zip(n).map(|(a, b)| a.saturating_add(b));
            counts.estimate |= estimate;
        };
        for (path, entry) in &self.files {
            let split = entry.picks.iter().any(|p| matches!(p, FilePick::Lines(_)));
            let held = match index {
                Some(i) => match &entry.picks[i] {
                    FilePick::Lines(keys) => Some(Some(keys.len())),
                    FilePick::Included | FilePick::AsStaged => Some(None),
                    FilePick::Excluded => None,
                },
                None if !split => entry
                    .picks
                    .iter()
                    .all(|p| *p == FilePick::Excluded)
                    .then_some(None),
                None => {
                    let left = ungrouped_keys(
                        entry.picks.as_slice(),
                        entry.known.as_ref().map(|k| k.keys.as_slice()),
                    );
                    (left > 0).then_some(Some(left))
                }
            };
            match held {
                None => {}
                Some(Some(keys)) => add(u32::try_from(keys).ok(), false),
                Some(None) => match whole.lines(path, &self.head) {
                    Some(w) => add(Some(w.lines), w.estimate),
                    None => add(None, false),
                },
            }
        }
        counts
    }
}

/// How many of a split file's `known` keys no group holds.
fn ungrouped_keys(picks: &[FilePick], known: Option<&[LineKey]>) -> usize {
    let Some(known) = known else {
        return 0;
    };
    let held: HashSet<&LineKey> = picks
        .iter()
        .flat_map(|p| match p {
            FilePick::Lines(keys) => keys.iter().collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect();
    known.iter().filter(|k| !held.contains(k)).count()
}

/// What the group diffs job read: split files' diffs and whole files'
/// counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupReads {
    pub diffs: Vec<(PathBuf, Option<FileStamp>, crate::diff::FileDiff)>,
    /// Where the lines of the `diffs` just saved were typed.
    pub typed: Vec<crate::runtime::TypedSteps>,
    pub whole: Vec<(PathBuf, WholeLines)>,
}
