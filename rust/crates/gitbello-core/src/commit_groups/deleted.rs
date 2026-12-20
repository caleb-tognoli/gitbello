//! A deleted commit group kept for Edit → Undo: it comes back at its
//! place with its message and those of its lines no group took since.

use std::collections::HashSet;
use std::path::PathBuf;

use super::{settle_known, Group, GroupId, Known};
use crate::changes::{from_keys, FilePick, LineKey, Selection};

/// What [`Selection::delete_group_kept`] took away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedGroup {
    group: Group,
    /// Its place in the commit order.
    position: usize,
    /// It was the selected group.
    selected: bool,
    /// What it held of each file, with the file's known keys then.
    picks: Vec<(PathBuf, FilePick, Option<Known>)>,
}

impl DeletedGroup {
    pub fn id(&self) -> GroupId {
        self.group.id
    }
}

impl Selection {
    /// Deletes group `id` (its lines become ungrouped) and returns what
    /// puts it back; `None` when it is the only group or gone.
    pub fn delete_group_kept(&mut self, id: GroupId) -> Option<DeletedGroup> {
        let index = self.group_index(id).filter(|_| self.groups.len() > 1)?;
        let mut picks: Vec<(PathBuf, FilePick, Option<Known>)> = self
            .files
            .iter()
            .filter(|(_, e)| e.picks[index] != FilePick::Excluded)
            .map(|(path, e)| (path.clone(), e.picks[index].clone(), e.known.clone()))
            .collect();
        picks.sort_by(|a, b| a.0.cmp(&b.0));
        let deleted = DeletedGroup {
            group: self.groups[index].clone(),
            position: index,
            selected: self.active == index,
            picks,
        };
        self.delete_group(id).then_some(deleted)
    }

    /// Puts `deleted` back at its place (clamped) with its message and,
    /// of what it held, only the lines no group holds now: lines moved into
    /// another group since stay there. Returns false when a group with its
    /// id is back already.
    pub fn restore_group(&mut self, deleted: DeletedGroup) -> bool {
        if self.group_index(deleted.group.id).is_some() {
            return false;
        }
        let selected = self.groups[self.active].id;
        let at = deleted.position.min(self.groups.len());
        self.next_id = self.next_id.max(deleted.group.id + 1);
        self.groups.insert(at, deleted.group);
        for entry in self.files.values_mut() {
            entry.picks.insert(at, FilePick::Excluded);
        }
        for (path, pick, known) in deleted.picks {
            let Some(entry) = self.files.get_mut(&path) else {
                continue;
            };
            let others = || entry.picks.iter().enumerate().filter(|(g, _)| *g != at);
            if others().all(|(_, p)| *p == FilePick::Excluded) {
                if matches!(pick, FilePick::Lines(_)) && entry.known.is_none() {
                    entry.known = known;
                }
                entry.picks[at] = pick;
                continue;
            }
            if others().any(|(_, p)| matches!(p, FilePick::Included | FilePick::AsStaged)) {
                continue;
            }
            // Others split the file: only its keys none of them holds.
            let Some(all) = entry
                .known
                .as_ref()
                .map(|k| k.keys.iter().cloned().collect::<HashSet<LineKey>>())
            else {
                continue;
            };
            let held: HashSet<&LineKey> = others()
                .flat_map(|(_, p)| match p {
                    FilePick::Lines(keys) => keys.iter().collect::<Vec<_>>(),
                    _ => Vec::new(),
                })
                .collect();
            let mine: HashSet<LineKey> = match &pick {
                FilePick::Lines(keys) => keys
                    .iter()
                    .filter(|k| all.contains(k) && !held.contains(k))
                    .cloned()
                    .collect(),
                _ => all.iter().filter(|k| !held.contains(k)).cloned().collect(),
            };
            entry.picks[at] = from_keys(mine, all.len());
            settle_known(entry);
        }
        self.active = if deleted.selected {
            at
        } else {
            self.group_index(selected).unwrap_or(at)
        };
        true
    }
}
