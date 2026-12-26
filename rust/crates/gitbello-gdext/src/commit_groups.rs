//! Commit groups for GDScript (ARCHITECTURE §3.10): the chips' groups with
//! their counts, the group views, the calls that change them, the run's
//! count, block and undo strip, Commit this group only and Delete group's
//! undo. Conversion and forwarding only;
//! the groups live in the commit selection (`gitbello_core::commit_groups`).
//! Group changes arrive as `selection_changed`.

use std::path::PathBuf;

use gitbello_core::backend::CommitOptions;
use gitbello_core::changes::commit_message;
use gitbello_core::commit_groups::{
    GroupCounts, GroupId, GroupView, MoveTarget, RunBlock, SavedGroups,
};
use gitbello_core::runtime::{LineView, RepoState};
use godot::prelude::*;

use crate::convert::{gstr, to_i64};
use crate::repo_session::RepoSession;
use crate::runtime_cell;

/// What a session keeps of its groups besides the core's: whether the saved
/// groups were put back (nothing is saved before).
#[derive(Default)]
pub(crate) struct SessionGroups {
    pub(crate) restored: bool,
}

/// `move_lines_to_group` / `move_files_to_group`'s id for a new group.
const NEW_GROUP: i64 = -1;
/// Their id for no group (Ungrouped).
const UNGROUPED: i64 = -2;

#[godot_api(secondary)]
impl RepoSession {
    /// The commit groups in commit order, empty with fewer than two: each
    /// `{id, number, summary, body, files, partly, lines, selected,
    /// estimate, stopped}`. `files` counts the files it takes something of
    /// (`partly` those it takes part of); `lines` its changed lines, -1
    /// while a whole file's count is read (`estimate`: partly guessed from
    /// a size); `stopped` marks the group a stopped run waits on.
    #[func]
    fn commit_groups(&self) -> Array<VarDictionary> {
        self.with_groups_state(groups_of).unwrap_or_default()
    }

    /// The selected group, also with a single one (the commit box's
    /// message when there are no chips): `{id, summary, body}`, empty
    /// before the repository opens.
    #[func]
    fn selected_commit_group(&self) -> VarDictionary {
        self.with_groups_state(|s| {
            let group = s.selection().selected_group();
            vdict! {
                "id" => id_out(Some(group.id)),
                "summary" => &gstr(&group.summary),
                "body" => &gstr(&group.body),
            }
        })
        .unwrap_or_default()
    }

    /// The files with lines no group holds (the Ungrouped chip's count; 0
    /// with fewer than two groups).
    #[func]
    fn ungrouped_count(&self) -> i64 {
        self.with_groups_state(|s| to_i64(s.selection().ungrouped().len()))
            .unwrap_or(0)
    }

    /// What no group holds: `{files, lines, estimate}` as in
    /// `commit_groups`; empty with fewer than two groups.
    #[func]
    fn ungrouped_counts(&self) -> VarDictionary {
        self.with_groups_state(|s| {
            s.selection()
                .has_groups()
                .then(|| counts_out(s.group_counts(GroupView::Ungrouped)))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The view the Changes list and diff show: `{id, number, ungrouped}`
    /// (`id` and `number` the group's, -1 and 0 for Ungrouped), or empty
    /// without groups (and while they hide).
    #[func]
    fn commit_group_view(&self) -> VarDictionary {
        self.with_groups_state(|s| {
            let view = s.group_view()?;
            let id = view.id();
            let number = id
                .and_then(|id| s.selection().groups().iter().position(|g| g.id == id))
                .map_or(0, |i| to_i64(i + 1));
            Some(vdict! {
                "id" => id_out(id),
                "number" => number,
                "ungrouped" => id.is_none(),
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Shows group `id`'s view (selecting it), or Ungrouped's when `id` is
    /// -1 (refused while nothing is ungrouped). Returns whether the view
    /// changed.
    #[func]
    fn show_commit_group_view(&self, id: i64) -> bool {
        let view = if id < 0 {
            GroupView::Ungrouped
        } else {
            match id_in(id) {
                Some(id) => GroupView::Group(id),
                None => return false,
            }
        };
        runtime_cell::with(|rt| rt.set_group_view(self.key(), view)).unwrap_or(false)
    }

    /// Which view shows the change at line `line` (from 1) of `path`'s text,
    /// whose diff `slot` shows: `{ready, id}`; `ready` false while that diff
    /// is read, `id` (as `show_commit_group_view` takes it) only when it is
    /// another view than the one shown.
    #[func]
    fn changes_line_view(&self, slot: GString, path: GString, line: i64) -> VarDictionary {
        let slot = self.slot(&slot);
        let path = PathBuf::from(path.to_string());
        let line = u32::try_from(line).unwrap_or(1);
        match self
            .with_groups_state(|s| s.line_view(slot, &path, line))
            .unwrap_or(LineView::Shown)
        {
            LineView::Wait => vdict! { "ready" => false },
            LineView::Shown => vdict! { "ready" => true },
            LineView::In(view) => vdict! { "ready" => true, "id" => id_out(view.id()) },
        }
    }

    /// Whether the chips hide (and keep the groups): while amending, or
    /// while a merge, cherry-pick or rebase is being finished.
    #[func]
    fn commit_groups_hidden(&self) -> bool {
        self.with_groups_state(groups_hidden).unwrap_or(true)
    }

    /// Adds a commit group after the others and selects it; the first one
    /// keeps what is ticked, with the box's message, as group 1. Returns its
    /// id, or -1 when groups cannot change now.
    #[func]
    fn new_commit_group(&mut self) -> i64 {
        id_out(runtime_cell::with(|rt| rt.new_commit_group(self.key())).flatten())
    }

    /// Deletes group `id` (its lines become ungrouped); Edit → Undo (kind
    /// `delete_group`) and `undo_delete_commit_group` put it back.
    #[func]
    fn delete_commit_group(&mut self, id: i64) -> bool {
        id_in(id).is_some_and(|id| {
            runtime_cell::with(|rt| rt.delete_commit_group(self.key(), id)).unwrap_or(false)
        })
    }

    /// Whether a deleted group can be put back.
    #[func]
    fn can_undo_delete_commit_group(&self) -> bool {
        self.with_groups_state(RepoState::can_undo_delete_group)
            .unwrap_or(false)
    }

    /// Puts the newest deleted group back at its place, with its message
    /// and the lines no group took since. Returns whether it did.
    #[func]
    fn undo_delete_commit_group(&mut self) -> bool {
        runtime_cell::with(|rt| rt.undo_delete_commit_group(self.key())).unwrap_or(false)
    }

    #[func]
    fn select_commit_group(&self, id: i64) -> bool {
        id_in(id).is_some_and(|id| {
            runtime_cell::with(|rt| rt.select_commit_group(self.key(), id)).unwrap_or(false)
        })
    }

    /// Moves group `id` to position `to` (0-based) in the commit order.
    #[func]
    fn move_commit_group(&mut self, id: i64, to: i64) -> bool {
        let (Some(id), Ok(to)) = (id_in(id), usize::try_from(to)) else {
            return false;
        };
        runtime_cell::with(|rt| rt.move_commit_group(self.key(), id, to)).unwrap_or(false)
    }

    /// Sets group `id`'s message (the commit box's while it is selected).
    #[func]
    fn set_commit_group_message(&self, id: i64, summary: GString, body: GString) -> bool {
        id_in(id).is_some_and(|id| {
            runtime_cell::with(|rt| {
                rt.set_commit_group_message(self.key(), id, &summary.to_string(), &body.to_string())
            })
            .unwrap_or(false)
        })
    }

    /// Moves `lines` of the diff in `slot` (`changes` or a Changes card,
    /// as `diff_lines` gives them: a view's rows in a view) to group `id`,
    /// to a new group (not selected) when `id` is -1, or out of every group
    /// when it is -2. The view and the selected group stay. Returns whether
    /// anything moved.
    #[func]
    fn move_lines_to_group(&mut self, slot: GString, id: i64, lines: PackedInt32Array) -> bool {
        let slot = self.slot(&slot);
        let lines: Vec<usize> = lines
            .as_slice()
            .iter()
            .filter_map(|&l| usize::try_from(l).ok())
            .collect();
        let Some(target) = target_in(id) else {
            return false;
        };
        runtime_cell::with(|rt| rt.move_lines_in(self.key(), slot, target, &lines)).unwrap_or(false)
    }

    /// Moves files to group `id` as `move_lines_to_group` does (-1 a new
    /// group, -2 none); in a view, only the view's lines of them.
    #[func]
    fn move_files_to_group(&mut self, paths: PackedStringArray, id: i64) -> bool {
        let paths: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        let Some(target) = target_in(id) else {
            return false;
        };
        runtime_cell::with(|rt| rt.move_files_in(self.key(), target, &paths)).unwrap_or(false)
    }

    /// How many groups Commit would commit as a run (the button's "Commit 3
    /// groups"); 0 with fewer than two groups.
    #[func]
    fn commit_run_count(&self) -> i64 {
        self.with_groups_state(|s| to_i64(s.run_groups().len()))
            .unwrap_or(0)
    }

    /// Why the groups cannot be committed as a run, `summary` and `body`
    /// being the box's text for the selected group: `{kind, group}` with
    /// `kind` `nothing` or `no_message` (`group` the group without a
    /// summary), or empty when they can.
    #[func]
    fn commit_run_block(&self, summary: GString, body: GString) -> VarDictionary {
        let message = commit_message(&summary.to_string(), &body.to_string()).unwrap_or_default();
        let block = self
            .with_groups_state(|s| s.run_block(Some(&message)))
            .flatten();
        match block {
            Some(RunBlock::Nothing) => vdict! { "kind" => "nothing", "group" => -1 },
            Some(RunBlock::NoMessage(id)) => {
                vdict! { "kind" => "no_message", "group" => id_out(Some(id)) }
            }
            None => VarDictionary::new(),
        }
    }

    /// The run of groups the undo strip offers: `{landed, total, stopped,
    /// last}` (`stopped` the waiting group's id, -1 once all landed), or
    /// empty.
    #[func]
    fn group_run_undo(&self) -> VarDictionary {
        self.with_groups_state(|s| {
            s.group_run_undo().map(|run| {
                vdict! {
                    "landed" => to_i64(run.landed.len()),
                    "total" => to_i64(run.total),
                    "stopped" => id_out(run.stopped),
                    "last" => &gstr(&run.last),
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Commits group `id` alone (Commit this group only); `summary` and
    /// `body` are the box's text, standing for the selected group's message.
    /// Its undo is today's Undo commit. Returns the job id (label `commit`)
    /// or -1.
    #[func]
    fn commit_group_only(
        &mut self,
        id: i64,
        summary: GString,
        body: GString,
        skip_hooks: bool,
        unsigned: bool,
    ) -> i64 {
        let Some(id) = id_in(id) else {
            return -1;
        };
        let message = commit_message(&summary.to_string(), &body.to_string()).unwrap_or_default();
        let options = CommitOptions {
            skip_hooks,
            unsigned,
            ..CommitOptions::default()
        };
        job_out(
            runtime_cell::with(|rt| rt.commit_group_only(self.key(), id, &message, options))
                .flatten(),
        )
    }

    /// Takes back the run the undo strip offers (label `undo commit
    /// groups`). Returns the job id or -1.
    #[func]
    fn undo_commit_groups(&mut self) -> i64 {
        let key = self.key().to_path_buf();
        job_out(runtime_cell::with(|rt| rt.undo_commit_groups(&key)).flatten())
    }
}

impl RepoSession {
    fn with_groups_state<R>(&self, f: impl FnOnce(&RepoState) -> R) -> Option<R> {
        runtime_cell::with(|rt| rt.repo(self.key()).map(f)).flatten()
    }

    /// The groups the session saves (`None` with one group), once the saved
    /// ones were put back.
    pub(crate) fn groups_to_save(&self) -> Option<Option<SavedGroups>> {
        if !self.groups.restored {
            return None;
        }
        // A closed repository has nothing to say: its saved groups stay.
        runtime_cell::with(|rt| {
            rt.repo(self.key())
                .is_some()
                .then(|| rt.saved_commit_groups(self.key()))
        })
        .flatten()
    }

    /// Puts back `saved` once per open session, after its first status.
    /// Returns whether it is now restored (or was).
    pub(crate) fn restore_groups(&mut self, saved: Option<&SavedGroups>) -> bool {
        if self.groups.restored {
            return true;
        }
        if !self
            .with_groups_state(|s| s.status().is_some())
            .unwrap_or(false)
        {
            return false;
        }
        self.groups.restored = true;
        if let Some(saved) = saved {
            let key = self.key().to_path_buf();
            runtime_cell::with(|rt| rt.restore_commit_groups(&key, saved));
        }
        true
    }

    pub(crate) fn groups_restored(&self) -> bool {
        self.groups.restored
    }
}

fn groups_hidden(state: &RepoState) -> bool {
    state.is_amending() || state.commit_mode().locks_picks() || state.operation().is_some()
}

fn groups_of(state: &RepoState) -> Array<VarDictionary> {
    let selection = state.selection();
    let mut out = Array::new();
    if !selection.has_groups() {
        return out;
    }
    let selected = selection.selected_group().id;
    let stopped = state.group_run().and_then(|r| r.stopped);
    for (i, group) in selection.groups().iter().enumerate() {
        let summary = selection
            .group_summary(group.id, |_| true)
            .unwrap_or_default();
        let counts = state.group_counts(GroupView::Group(group.id));
        out.push(&vdict! {
            "id" => id_out(Some(group.id)),
            "number" => to_i64(i + 1),
            "summary" => &gstr(&group.summary),
            "body" => &gstr(&group.body),
            "files" => to_i64(summary.picked),
            "partly" => to_i64(summary.partly),
            "lines" => lines_out(counts),
            "estimate" => counts.estimate,
            "selected" => group.id == selected,
            "stopped" => stopped == Some(group.id),
        });
    }
    out
}

fn counts_out(counts: GroupCounts) -> VarDictionary {
    vdict! {
        "files" => to_i64(counts.files),
        "lines" => lines_out(counts),
        "estimate" => counts.estimate,
    }
}

fn lines_out(counts: GroupCounts) -> i64 {
    counts.lines.map_or(-1, i64::from)
}

/// A move's target from GDScript: a group's id, [`NEW_GROUP`] or
/// [`UNGROUPED`].
fn target_in(id: i64) -> Option<MoveTarget> {
    match id {
        NEW_GROUP => Some(MoveTarget::NewGroup),
        UNGROUPED => Some(MoveTarget::Ungrouped),
        _ => id_in(id).map(MoveTarget::Group),
    }
}

fn id_in(id: i64) -> Option<GroupId> {
    GroupId::try_from(id).ok()
}

fn id_out(id: Option<GroupId>) -> i64 {
    id.map_or(-1, |id| i64::try_from(id).unwrap_or(i64::MAX))
}

fn job_out(job: Option<u64>) -> i64 {
    job.map_or(-1, |id| i64::try_from(id).unwrap_or(i64::MAX))
}
