//! Commit groups in the Changes view (ARCHITECTURE §3.10; the model is
//! [`crate::commit_groups`]): the calls that change them, and the read job
//! that checks split files against their fresh diffs after each status.

use super::draft::{TypedRun, TypedSteps};
use super::*;
use std::collections::HashMap;

use crate::backend::{ChunkDiff, IndexWrite};
use crate::changes::IndexEntry;
use crate::commit_groups::{
    run_inputs, run_writes, DeletedGroup, FileStamp, GroupCounts, GroupId, GroupReads, GroupView,
    LineCounts, LoadedView, MoveTarget, RunBlock, RunOutcome, RunStep, SavedGroups, SplitCheck,
    ViewSpec, WholeLines,
};
use crate::compare::{count_untracked_lines, UNTRACKED_COUNT_LIMIT};

pub(super) const GROUP_DIFFS_JOB_LABEL: &str = "commit group diffs";

/// Most bytes of one split file's diff the job reads.
const GROUP_DIFF_LIMIT: usize = 16 << 20;
/// Most bytes of the job's one `git diff HEAD` before it reads files alone.
const GROUP_DIFFS_CAP: usize = 64 << 20;

impl Runtime {
    /// The selection of `key` when its groups may change: not while
    /// amending or while the check boxes are locked.
    fn groups_of(&mut self, key: &Path) -> Option<&mut Selection> {
        self.repos
            .get_mut(key)
            .filter(|s| s.amend.is_none() && !s.commit_mode().locks_picks())
            .map(|s| &mut s.selection)
    }

    fn groups_changed(&mut self, key: &Path, changed: bool) -> bool {
        if changed {
            if let Some(state) = self.repos.get_mut(key) {
                submit_group_diffs(&self.scheduler, state);
            }
        }
        self.selection_changed(key, changed)
    }

    /// Adds a commit group after the others and selects it; the first one
    /// keeps what is ticked as group 1 ([`Selection::new_group`]).
    pub fn new_commit_group(&mut self, key: &Path) -> Option<GroupId> {
        let id = self.groups_of(key)?.new_group();
        self.groups_changed(key, true);
        Some(id)
    }

    /// Deletes group `id`; its lines become ungrouped. Edit → Undo
    /// ([`Self::undo_delete_commit_group`]) puts it back.
    pub fn delete_commit_group(&mut self, key: &Path, id: GroupId) -> bool {
        let Some(deleted) = self.groups_of(key).and_then(|s| s.delete_group_kept(id)) else {
            return false;
        };
        let job = self.scheduler.reserve_id();
        if let Some(state) = self.repos.get_mut(key) {
            state.group_views.deleted.push(deleted);
            state.undo_pushed(UndoKind::DeleteGroup, job);
            state.rebuild_changes();
        }
        self.groups_changed(key, true)
    }

    /// Puts the newest deleted group back at its place, with its message
    /// and those of its lines no group holds now (Edit → Undo, kind
    /// `delete_group`).
    pub fn undo_delete_commit_group(&mut self, key: &Path) -> bool {
        let Some(state) = self
            .repos
            .get_mut(key)
            .filter(|s| s.amend.is_none() && !s.commit_mode().locks_picks())
        else {
            return false;
        };
        let Some(deleted) = state.group_views.deleted.pop() else {
            return false;
        };
        state.undo_popped(UndoKind::DeleteGroup);
        let restored = state.selection.restore_group(deleted);
        if restored {
            state.rebuild_changes();
        }
        self.groups_changed(key, restored)
    }

    /// Selects group `id` (and shows its view, leaving Ungrouped's).
    pub fn select_commit_group(&mut self, key: &Path, id: GroupId) -> bool {
        let Some(state) = self
            .repos
            .get_mut(key)
            .filter(|s| s.amend.is_none() && !s.commit_mode().locks_picks())
        else {
            return false;
        };
        let left = std::mem::take(&mut state.group_views.ungrouped);
        let selected =
            state.selection.selected_group().id != id && state.selection.select_group(id);
        if left {
            state.rebuild_changes();
        }
        self.selection_changed(key, selected || left)
    }

    /// Moves group `id` to position `to` in the commit order.
    pub fn move_commit_group(&mut self, key: &Path, id: GroupId, to: usize) -> bool {
        let moved = self.groups_of(key).is_some_and(|s| s.move_group(id, to));
        self.selection_changed(key, moved)
    }

    /// Sets group `id`'s message (in memory; the UI saves the groups).
    pub fn set_commit_group_message(
        &mut self,
        key: &Path,
        id: GroupId,
        summary: &str,
        body: &str,
    ) -> bool {
        self.groups_of(key)
            .is_some_and(|s| s.set_group_message(id, summary, body))
    }

    /// Moves `lines` of the diff in `slot` (the Changes diff or a Changes
    /// card; rows shown, a view's in a view) to group `id`.
    pub fn move_lines_to_group(
        &mut self,
        key: &Path,
        slot: DiffSlot,
        id: GroupId,
        lines: &[usize],
    ) -> bool {
        self.move_lines_in(key, slot, MoveTarget::Group(id), lines)
    }

    /// Moves files to group `id` (in a view, the view's lines of them).
    pub fn move_files_to_group(&mut self, key: &Path, id: GroupId, paths: &[PathBuf]) -> bool {
        self.move_files_in(key, MoveTarget::Group(id), paths)
    }

    /// The groups to save for `key`'s worktree (`None` with one group).
    pub fn saved_commit_groups(&self, key: &Path) -> Option<SavedGroups> {
        let state = self.repos.get(key)?;
        match &state.amend {
            Some(amend) => amend.saved_selection.saved_groups(),
            None => state.selection.saved_groups(),
        }
    }

    /// Puts back the groups saved for `key`'s worktree, reconciled with its
    /// status as live edits would be. Returns whether it restored.
    pub fn restore_commit_groups(&mut self, key: &Path, saved: &SavedGroups) -> bool {
        let Some(state) = self.repos.get_mut(key).filter(|s| s.amend.is_none()) else {
            return false;
        };
        if !state.selection.restore_groups(saved) {
            return false;
        }
        state.group_views.deleted.clear();
        if let Some(status) = &state.status {
            let with = draft::with_unsaved(&state.drafts, &state.selection, status);
            state.selection.reconcile(&with);
            state.rebuild_changes();
        }
        self.groups_changed(key, true)
    }
}

/// Reads the diffs of the split files whose lines may have moved (see
/// [`Selection::stale_split_files`]): the job stats them and diffs only
/// those that changed on disk or anchor to another HEAD, tracked ones with
/// one `git diff HEAD`. It also counts the changed lines of files held
/// whole (see [`LineCounts`]) that changed: tracked ones with one
/// `git diff --numstat`, new ones by reading them. Nothing changed, no git.
pub(super) fn submit_group_diffs(scheduler: &JobScheduler, state: &mut RepoState) {
    if state.amend.is_some() || state.commit_mode().locks_picks() {
        return;
    }
    let (Some(toplevel), Some(status)) = (state.toplevel.clone(), state.status.as_ref()) else {
        return;
    };
    // The job stats the files and diffs only those that changed: a status
    // refresh with none changed runs no git.
    let targets: Vec<(SplitCheck, DiffTarget, Vec<TypedRun>)> = state
        .selection
        .split_checks()
        .into_iter()
        .map(|check| {
            let target = changes::diff_target(status, &check.path);
            let typed = state.drafts.saved_runs(&check.path);
            (check, target, typed)
        })
        .collect();
    state
        .drafts
        .retain_saved_runs(|path| targets.iter().any(|(check, ..)| check.path == path));
    let wholes = state
        .group_views
        .counts
        .checks(&state.selection, |p| changes::is_new_on_disk(status, p));
    if targets.is_empty() && wholes.is_empty() {
        return;
    }
    let head = state.selection.head.clone();
    if let Some(job) = state.group_diffs_job.take() {
        scheduler.cancel(job);
    }
    state.group_diffs_job = Some(scheduler.submit(JobSpec::read(
        &state.key,
        GROUP_DIFFS_JOB_LABEL,
        move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let mut stale = Vec::new();
            let mut typed = Vec::new();
            for (check, target, runs) in targets {
                let now = FileStamp::of(&toplevel.join(&check.path));
                if check.needs_diff(now) || !runs.is_empty() {
                    stale.push((target, now));
                    typed.push((check.path, runs));
                }
            }
            let (chunked, alone): (Vec<_>, Vec<_>) = stale
                .into_iter()
                .partition(|(t, _)| t.kind == DiffKind::Head && t.original_path.is_none());
            let mut out = Vec::new();
            let chunk_targets: Vec<DiffTarget> = chunked.iter().map(|(t, _)| t.clone()).collect();
            let read = if chunk_targets.is_empty() {
                Vec::new()
            } else {
                backend
                    .commit_file_diffs(
                        &toplevel,
                        &chunk_targets,
                        GROUP_DIFF_LIMIT,
                        GROUP_DIFFS_CAP,
                        cancel,
                    )
                    .unwrap_or_default()
            };
            let mut rest = alone;
            for (i, (target, stamp)) in chunked.into_iter().enumerate() {
                match read.get(i) {
                    Some(ChunkDiff::Read(diff)) => out.push((target.path, stamp, *diff.clone())),
                    _ => rest.push((target, stamp)),
                }
            }
            for (target, stamp) in rest {
                let diff = backend.diff(&toplevel, &target, Some(GROUP_DIFF_LIMIT), cancel)?;
                out.push((target.path, stamp, diff));
            }
            let mut steps = Vec::new();
            for (path, _, diff) in &out {
                if let Some((_, runs)) = typed.iter().find(|(p, _)| p == path) {
                    steps.extend(TypedSteps::read(ctx, path, runs, diff)?);
                }
            }
            let mut whole = Vec::new();
            let mut tracked = Vec::new();
            for check in wholes {
                let now = FileStamp::of(&toplevel.join(&check.path));
                if !check.needs_count(now) {
                    continue;
                }
                if !check.untracked {
                    tracked.push((check.path, now));
                    continue;
                }
                let (lines, estimate) = match now {
                    Some(stamp) if stamp.len > UNTRACKED_COUNT_LIMIT => (
                        u32::try_from(stamp.len / stream::BYTES_PER_LINE).unwrap_or(u32::MAX),
                        true,
                    ),
                    _ => (
                        crate::files::read(toplevel.join(&check.path))
                            .ok()
                            .and_then(|bytes| count_untracked_lines(&bytes))
                            .unwrap_or(0),
                        false,
                    ),
                };
                let lines = WholeLines {
                    stamp: now,
                    head: head.clone(),
                    lines,
                    estimate,
                };
                whole.push((check.path, lines));
            }
            if !tracked.is_empty() {
                let stats: HashMap<PathBuf, u32> = backend
                    .working_numstat(&toplevel, head.as_deref(), cancel)?
                    .into_iter()
                    .map(|(path, stats)| (path, stats.map_or(0, |(a, r)| a.saturating_add(r))))
                    .collect();
                for (path, stamp) in tracked {
                    let lines = WholeLines {
                        stamp,
                        head: head.clone(),
                        lines: stats.get(&path).copied().unwrap_or(0),
                        estimate: false,
                    };
                    whole.push((path, lines));
                }
            }
            Ok(JobOutput::GroupDiffs(Box::new(GroupReads {
                diffs: out,
                typed: steps,
                whole,
            })))
        },
    )));
}

/// Applies the group diffs job's result. Returns whether `label` was its.
pub(super) fn apply_group_diffs(
    state: &mut RepoState,
    label: &str,
    job: JobId,
    kind: &EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) -> bool {
    if label != GROUP_DIFFS_JOB_LABEL {
        return false;
    }
    if state.group_diffs_job != Some(job) {
        return true;
    }
    if !matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
        return true;
    }
    state.group_diffs_job = None;
    let EventKind::Finished(Ok(JobOutput::GroupDiffs(reads))) = kind else {
        return true;
    };
    if state.amend.is_some() {
        return true;
    }
    let counted = !reads.whole.is_empty();
    state
        .group_views
        .counts
        .update(reads.whole.clone(), &state.selection);
    let mut changed = false;
    for (path, stamp, diff) in &reads.diffs {
        let typed = reads.typed.iter().find(|t| t.path == *path);
        changed |= draft::reconcile_typed(state, path, diff, *stamp, typed);
    }
    if changed {
        refresh_diff_picks(state);
        refresh_stream_picks(state);
    }
    // Lines no group holds come and go with the files' keys, picks
    // unchanged: Ungrouped's list (and whether it is left) follows.
    let reread = !reads.diffs.is_empty() && state.group_view_changes();
    if (changed && state.change_filter.uses_picks()) || reread {
        state.rebuild_changes();
    }
    if changed || counted || reread {
        out.push(RuntimeEvent::SelectionChanged {
            repo: repo.to_path_buf(),
        });
    }
    true
}

/// Why the selected group cannot be committed when it holds nothing.
pub(super) const NOTHING_INCLUDED_REASON: &str = "Nothing included";

/// Label of the job that takes back a run of commit groups.
pub const UNDO_COMMIT_GROUPS_JOB_LABEL: &str = "undo commit groups";

/// A group of a run that landed: its commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandedGroup {
    pub id: GroupId,
    pub summary: String,
    pub oid: String,
}

/// A run of commit groups made here (the undo strip's "Committed 3
/// groups"), stopped or finished, while HEAD is still its last commit
/// ([`RepoState::group_run`]).
#[derive(Debug, Clone)]
pub struct GroupRun {
    /// The branch it committed on (`None`: a detached HEAD).
    pub branch: Option<String>,
    /// HEAD before its first commit (`None`: an unborn branch).
    pub start: Option<String>,
    /// Its last commit.
    pub last: String,
    /// The groups that landed, in order.
    pub landed: Vec<LandedGroup>,
    /// The groups it set out to commit (landed, stopped and waiting).
    pub total: usize,
    /// The group it stopped at (selected, with the commit job's error);
    /// `None` once every group landed.
    pub stopped: Option<GroupId>,
    /// The selection before its first commit, put back by its undo.
    snapshot: Selection,
}

/// What [`Runtime::commit_group_only`]'s undo (today's Undo commit) puts
/// back.
#[derive(Debug, Clone)]
struct OnlyUndo {
    /// The group's commit.
    after: String,
    snapshot: Selection,
    id: GroupId,
}

/// The commit runs of one worktree (see [`RepoState::group_run`]).
#[derive(Debug, Clone, Default)]
pub(super) struct GroupRuns {
    run: Option<GroupRun>,
    only: Option<OnlyUndo>,
    undo_job: Option<JobId>,
}

impl RepoState {
    /// The run of commit groups made here, while HEAD is still its last
    /// commit on the same branch with no operation in progress: a stopped
    /// run goes on from it (Commit, Commit anyway, Commit unsigned).
    pub fn group_run(&self) -> Option<&GroupRun> {
        let run = self.group_runs.run.as_ref()?;
        let head = self.status.as_ref()?.oid.as_deref()?;
        (self.operation.is_none()
            && head == run.last
            && self.current_branch() == run.branch.as_deref())
        .then_some(run)
    }

    /// [`Self::group_run`] while its last commit is unpushed: what the
    /// undo strip offers ([`Runtime::undo_commit_groups`]).
    pub fn group_run_undo(&self) -> Option<&GroupRun> {
        let run = self.group_run()?;
        self.undoable_commit()
            .is_some_and(|c| c.oid == run.last)
            .then_some(run)
    }

    /// The groups Commit would commit as a run, in order (empty ones
    /// skipped): the commit button's count. Empty with fewer than two
    /// groups.
    pub fn run_groups(&self) -> Vec<GroupId> {
        match self.base_status() {
            Some(status) if self.selection.has_groups() => self.selection.run_groups(status),
            _ => Vec::new(),
        }
    }

    /// Why the groups cannot be committed as a run (besides
    /// [`Self::commit_block_reason`]'s reasons), with `message` the commit
    /// box's text for the selected group.
    pub fn run_block(&self, message: Option<&str>) -> Option<RunBlock> {
        let status = self.base_status()?;
        self.selection.run_block(status, message)
    }

    /// Whether the groups' run can start: two or more groups (or one left
    /// by a run stopped on its last group, which goes on from it, so the
    /// run's undo covers every commit), not while amending or with the
    /// check boxes locked, and nothing but the selected group being empty
    /// in the way.
    pub(super) fn run_ready(&self) -> bool {
        let stopped = self.group_run().is_some_and(|r| r.stopped.is_some());
        (self.selection.has_groups() || stopped)
            && self.amend.is_none()
            && !self.commit_mode().locks_picks()
            && matches!(
                self.commit_block_reason(false),
                None | Some(NOTHING_INCLUDED_REASON)
            )
    }
}

impl Runtime {
    /// Commits the groups in chip order as one run, each commit's tree the
    /// start plus groups 1 to k, each with the repository's hooks; `message`
    /// is the selected group's (the commit box's). A stopped run that HEAD
    /// still ends goes on from its stopped group; `skip_hooks` applies to
    /// the first group committed only, `unsigned` to all of them. The job
    /// (label [`COMMIT_JOB_LABEL`]) fails with the error of the group it
    /// stopped at, which is then selected; the groups that landed leave.
    /// `None` when it cannot run ([`RepoState::run_block`]).
    pub fn commit_groups(
        &self,
        key: &Path,
        message: &str,
        options: CommitOptions,
    ) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.run_ready())?;
        let status = state.base_status()?;
        let steps = state.selection.run_steps(status, Some(message))?;
        self.submit_run(key, steps, status.oid.clone(), options, false)
    }

    /// Commits group `id` alone (Commit this group only); the other groups
    /// are matched onto the new HEAD afterwards. Its undo is today's Undo
    /// commit, which puts the group back. `message` stands for the selected
    /// group's.
    pub fn commit_group_only(
        &self,
        key: &Path,
        id: GroupId,
        message: &str,
        options: CommitOptions,
    ) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.run_ready())?;
        let status = state.base_status()?;
        let step = state.selection.only_step(id, status, Some(message))?;
        self.submit_run(key, vec![step], status.oid.clone(), options, true)
    }

    fn submit_run(
        &self,
        key: &Path,
        steps: Vec<RunStep>,
        start: Option<String>,
        options: CommitOptions,
        only: bool,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let options = CommitOptions {
            sign_off: self.sign_off(key),
            ..options
        };
        let refresh = RefreshSet::EMPTY
            .with(RefreshKind::Status)
            .with(RefreshKind::Refs);
        Some(
            self.scheduler
                .submit(JobSpec::write(key, COMMIT_JOB_LABEL, refresh, move |ctx| {
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    ctx.about(match steps.as_slice() {
                        [step] => Object::subject(&step.message),
                        steps => Some(Object {
                            kind: ObjectKind::Commit,
                            name: String::new(),
                            count: steps.len(),
                        }),
                    });
                    let outcome = run_commits(backend, &toplevel, steps, start, options, cancel);
                    Ok(JobOutput::CommitRun(Box::new(RunOutcome {
                        only,
                        ..outcome
                    })))
                })),
        )
    }

    /// Takes back the run the undo strip offers ([`RepoState::group_run_undo`]):
    /// back to its start with its commits' changes left as local changes,
    /// and every group as it was before the run. Label
    /// [`UNDO_COMMIT_GROUPS_JOB_LABEL`].
    pub fn undo_commit_groups(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let run = state.group_run_undo()?;
        let (last, start) = (run.last.clone(), run.start.clone());
        let job = self.scheduler.submit(JobSpec::write(
            key,
            UNDO_COMMIT_GROUPS_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.backend()
                    .undo_commit_run(&toplevel, &last, start.as_deref(), ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        ));
        state.group_runs.undo_job = Some(job);
        Some(job)
    }
}

/// The run's job: everything read before the first commit (the whole
/// files hashed, the split files' diffs), then the commits chained.
fn run_commits(
    backend: &dyn GitBackend,
    toplevel: &Path,
    steps: Vec<RunStep>,
    start: Option<String>,
    options: CommitOptions,
    cancel: &CancelToken,
) -> RunOutcome {
    let mut outcome = RunOutcome {
        start: start.clone(),
        landed: Vec::new(),
        stopped: None,
        only: false,
        steps: steps.len(),
    };
    let Some(first) = steps.first().map(|s| s.id) else {
        return outcome;
    };
    let writes = match run_snapshot(backend, toplevel, &steps, start.as_deref(), cancel) {
        Ok(Ok(writes)) => writes,
        Ok(Err((id, path))) => {
            outcome.stopped = Some((id, picks_stale(&path)));
            return outcome;
        }
        Err(error) => {
            outcome.stopped = Some((first, error));
            return outcome;
        }
    };
    let mut expected = start;
    for (i, (step, write)) in steps.iter().zip(&writes).enumerate() {
        if i > 0 && cancel.is_cancelled() {
            let error = GitError::new(COMMIT_JOB_LABEL, GitErrorKind::Cancelled, "");
            outcome.stopped = Some((step.id, error));
            break;
        }
        let options = CommitOptions {
            amend: false,
            skip_hooks: options.skip_hooks && i == 0,
            empty: false,
            ..options
        };
        let committed = backend.commit_selection(toplevel, write, &step.message, options, cancel);
        // Where the branch is now, whatever the commit said: a commit cut
        // short by Cancel may still have landed.
        let head = backend.resolve(toplevel, "HEAD", &CancelToken::new());
        match (committed, head) {
            (Ok(()), Ok(Some(head))) => {
                outcome.landed.push((step.id, head.clone()));
                expected = Some(head);
            }
            (Err(error), Ok(Some(head)))
                if error.kind == GitErrorKind::Cancelled && Some(&head) != expected.as_ref() =>
            {
                outcome.landed.push((step.id, head));
                if let Some(next) = steps.get(i + 1) {
                    outcome.stopped = Some((next.id, error));
                }
                break;
            }
            (Err(error), _) | (Ok(()), Err(error)) => {
                outcome.stopped = Some((step.id, error));
                break;
            }
            (Ok(()), Ok(None)) => {
                let error = GitError::new(
                    COMMIT_JOB_LABEL,
                    GitErrorKind::Other,
                    "no HEAD after commit",
                );
                outcome.stopped = Some((step.id, error));
                break;
            }
        }
    }
    outcome
}

/// Checks HEAD is still `start`, then reads what the run's commits take:
/// the whole files (hashed in a scratch index) and the split files' diffs.
/// The inner `Err` names the first group whose lines went stale.
#[allow(clippy::type_complexity)]
fn run_snapshot(
    backend: &dyn GitBackend,
    toplevel: &Path,
    steps: &[RunStep],
    start: Option<&str>,
    cancel: &CancelToken,
) -> Result<Result<Vec<IndexWrite>, (GroupId, PathBuf)>, GitError> {
    if backend.resolve(toplevel, "HEAD", cancel)?.as_deref() != start {
        return Err(GitError::new(
            COMMIT_JOB_LABEL,
            GitErrorKind::Stale,
            "HEAD moved since the changes were read; refresh and commit again",
        ));
    }
    let (whole, targets) = run_inputs(steps);
    let base = start.unwrap_or("--empty");
    let zero_len = start.map_or(40, str::len);
    let files: HashMap<PathBuf, IndexEntry> = backend
        .snapshot_files(toplevel, base, &whole, zero_len, cancel)?
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let mut diffs = HashMap::new();
    for target in targets {
        let diff = backend.diff(toplevel, &target, None, cancel)?;
        diffs.insert(target.path, diff);
    }
    Ok(run_writes(steps, base, &files, &diffs))
}

/// Applies a run's job and the undos of runs and of a group committed
/// alone; returns the event as the rest of the runtime reports it: a run
/// that stopped fails with its group's error.
pub(super) fn apply_commit_run(
    state: &mut RepoState,
    label: &str,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) -> EventKind {
    match label {
        COMMIT_JOB_LABEL => match kind {
            EventKind::Finished(Ok(JobOutput::CommitRun(outcome))) => {
                let stopped = run_landed(state, *outcome);
                out.push(RuntimeEvent::SelectionChanged {
                    repo: repo.to_path_buf(),
                });
                match stopped {
                    Some(error) if error.kind == GitErrorKind::Cancelled => EventKind::Cancelled,
                    Some(error) => EventKind::Finished(Err(error)),
                    None => EventKind::Finished(Ok(JobOutput::Done)),
                }
            }
            kind => kind,
        },
        UNDO_COMMIT_GROUPS_JOB_LABEL if state.group_runs.undo_job == Some(job) => {
            if matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
                state.group_runs.undo_job = None;
            }
            if let EventKind::Finished(Ok(_)) = &kind {
                if let Some(run) = state.group_runs.run.take() {
                    let landed: Vec<GroupId> = run.landed.iter().map(|g| g.id).collect();
                    restored(state, run.snapshot, &landed, repo, out);
                }
            }
            kind
        }
        UNDO_COMMIT_JOB_LABEL => match kind {
            // Today's Undo commit on a group committed alone: the status
            // read since that commit still has it as HEAD.
            EventKind::Finished(Ok(JobOutput::CommitUndone(message))) => {
                let ours = state.group_runs.only.as_ref().is_some_and(|o| {
                    state.status.as_ref().and_then(|s| s.oid.as_deref()) == Some(o.after.as_str())
                });
                match state.group_runs.only.take().filter(|_| ours) {
                    Some(only) => {
                        restored(state, only.snapshot, &[only.id], repo, out);
                        EventKind::Finished(Ok(JobOutput::CommitUndone(String::new())))
                    }
                    None => EventKind::Finished(Ok(JobOutput::CommitUndone(message))),
                }
            }
            kind => kind,
        },
        _ => kind,
    }
}

/// Takes in a run's outcome: the landed groups leave, the stopped one is
/// selected, and the run (or a group committed alone) is kept for its
/// undo. Returns the error the run stopped with.
fn run_landed(state: &mut RepoState, outcome: RunOutcome) -> Option<GitError> {
    let snapshot = state.selection.clone();
    let summaries: Vec<String> = outcome
        .landed
        .iter()
        .map(|(id, _)| {
            state
                .selection
                .groups()
                .iter()
                .find(|g| g.id == *id)
                .map(|g| g.summary.clone())
                .unwrap_or_default()
        })
        .collect();
    if let Some((id, oid)) = outcome.landed.last().filter(|_| outcome.only) {
        state.group_runs.run = None;
        state.group_runs.only = Some(OnlyUndo {
            after: oid.clone(),
            snapshot,
            id: *id,
        });
    } else if let Some((_, last)) = outcome.landed.last() {
        // A stopped run HEAD still ends goes on; anything else starts anew.
        let continued =
            state.group_runs.run.take().filter(|r| {
                r.stopped.is_some() && outcome.start.as_deref() == Some(r.last.as_str())
            });
        let mut run = continued.unwrap_or_else(|| GroupRun {
            branch: state.current_branch().map(str::to_owned),
            start: outcome.start.clone(),
            last: String::new(),
            landed: Vec::new(),
            total: 0,
            stopped: None,
            snapshot,
        });
        run.total = run.landed.len() + outcome.steps;
        run.last.clone_from(last);
        run.landed.extend(
            outcome
                .landed
                .iter()
                .zip(summaries)
                .map(|((id, oid), summary)| LandedGroup {
                    id: *id,
                    summary,
                    oid: oid.clone(),
                }),
        );
        run.stopped = outcome.stopped.as_ref().map(|(id, _)| *id);
        state.group_runs.only = None;
        state.group_runs.run = Some(run);
    } else if let (Some(run), Some((id, _)), false) =
        (&mut state.group_runs.run, &outcome.stopped, outcome.only)
    {
        // A stopped run stopped again before any commit: it still waits.
        if run.stopped.is_some() && outcome.start.as_deref() == Some(run.last.as_str()) {
            run.stopped = Some(*id);
        }
    }
    for (id, _) in &outcome.landed {
        state.selection.commit_landed(*id);
    }
    // Deleted groups do not come back into a selection a run changed.
    state.group_views.deleted.clear();
    let (stopped, error) = outcome.stopped.unzip();
    if let Some(id) = stopped {
        state.selection.select_group(id);
    }
    refresh_diff_picks(state);
    refresh_stream_picks(state);
    state.rebuild_changes();
    error
}

/// Puts `snapshot` back after an undo of its commits.
fn restored(
    state: &mut RepoState,
    snapshot: Selection,
    landed: &[GroupId],
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    state.selection.restore_snapshot(snapshot, landed);
    state.group_views.deleted.clear();
    refresh_diff_picks(state);
    refresh_stream_picks(state);
    state.rebuild_changes();
    out.push(RuntimeEvent::SelectionChanged {
        repo: repo.to_path_buf(),
    });
}

/// Commit group views of one worktree (see [`RepoState::group_view`]): not
/// saved.
#[derive(Debug, Clone, Default)]
pub(super) struct Views {
    /// Ungrouped's view is shown (else the selected group's).
    ungrouped: bool,
    /// The list was last built in a view.
    listed: bool,
    /// Whole files' changed lines, for [`RepoState::group_counts`].
    counts: LineCounts,
    /// Deleted groups, newest last, for Edit → Undo.
    deleted: Vec<DeletedGroup>,
}

impl Views {
    pub(super) fn deleted_len(&self) -> usize {
        self.deleted.len()
    }
}

/// Where Changes shows a line of a file: [`RepoState::line_view`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineView {
    /// Its diff is still being read, or not shown at all.
    Wait,
    /// In the view shown now (or there are no views).
    Shown,
    /// In another commit group's view, or Ungrouped's.
    In(GroupView),
}

impl RepoState {
    /// The commit group view the Changes view shows: `None` with fewer
    /// than two groups (and while amending or with the check boxes locked),
    /// Ungrouped while chosen and something is ungrouped, else the
    /// selected group's.
    pub fn group_view(&self) -> Option<GroupView> {
        if !self.selection.has_groups() || self.amend.is_some() || self.commit_mode().locks_picks()
        {
            return None;
        }
        Some(if self.group_views.ungrouped {
            GroupView::Ungrouped
        } else {
            GroupView::Group(self.selection.selected_group().id)
        })
    }

    /// Whether Edit → Undo can put a deleted group back.
    pub fn can_undo_delete_group(&self) -> bool {
        self.group_views.deleted_len() > 0
    }

    /// Falls back to the selected group's view when Ungrouped empties (or
    /// the groups go).
    pub(super) fn settle_group_view(&mut self) {
        if self.group_views.ungrouped
            && (!self.selection.has_groups() || self.selection.ungrouped().is_empty())
        {
            self.group_views.ungrouped = false;
        }
        self.group_views.listed = self.group_view().is_some();
    }

    /// The view that shows the change at line `line` (from 1) of `path`'s
    /// text, or the one nearest to it. Which group holds it is only known
    /// once `slot` shows the file's diff; before that, a view that shows
    /// the file.
    pub fn line_view(&self, slot: DiffSlot, path: &Path, line: u32) -> LineView {
        let shown = self.group_view();
        let view_of = |id: Option<GroupId>| id.map_or(GroupView::Ungrouped, GroupView::Group);
        if shown.is_some_and(|view| !self.selection.view_holds(view, path)) {
            return LineView::In(view_of(self.selection.file_groups(path).first().copied()));
        }
        // The old file's read can still add a row at the end, which drops
        // the selected lines.
        let settled = |d: &DiffState| {
            let reads_old = d.old_job.is_some() || d.states_read_old && d.states_job.is_some();
            !d.loading && !reads_old && d.view_spec == self.view_spec(&d.target)
        };
        let Some((state, diff)) = self
            .diff_in(slot)
            .filter(|d| d.target.path == path && settled(d))
            .and_then(|d| Some((d, d.diff.as_ref()?)))
        else {
            return LineView::Wait;
        };
        let Some(shown) = shown else {
            return LineView::Shown;
        };
        let full = match &state.view {
            Some(view) if state.view_live => view.full.as_ref(),
            // Unsaved typing: its lines join the view shown.
            Some(_) => return LineView::Shown,
            None => diff,
        };
        let Some(row) = change_near(full, line) else {
            return LineView::Shown;
        };
        let owners = self.selection.line_groups(path, full);
        match view_of(owners.get(row).copied().flatten()) {
            view if view == shown => LineView::Shown,
            view => LineView::In(view),
        }
    }

    /// The files and changed lines `view` holds (`lines` is `None` while a
    /// whole file's count is being read).
    pub fn group_counts(&self, view: GroupView) -> GroupCounts {
        self.selection.group_counts(view, &self.group_views.counts)
    }

    /// Whether a change of the selection can change the list: there are
    /// groups, or the list was built in a view.
    pub(super) fn group_view_changes(&self) -> bool {
        self.selection.has_groups() || self.group_views.listed
    }

    /// What a Changes diff of `target` is loaded as in the current view:
    /// `None` without a view, or for a diff a view never cuts (renames,
    /// staged, amend).
    pub(super) fn view_spec(&self, target: &DiffTarget) -> Option<ViewSpec> {
        let view = self.group_view()?;
        if !matches!(target.kind, DiffKind::Head | DiffKind::Untracked)
            || target.original_path.is_some()
        {
            return None;
        }
        Some(ViewSpec {
            view,
            index: self.selection.view_index(view).ok()?,
            picks: self.selection.file_picks(&target.path)?,
        })
    }

    /// The Changes diff (or card) in `slot`, its full diff (against HEAD,
    /// the same diff without a view) and `lines` (rows of the diff shown; a
    /// hunk header stands for its hunk) as rows of the full diff. `None`
    /// while a view's rows are a draft's (unsaved typing): they map back
    /// once saved.
    pub(super) fn full_lines(
        &self,
        slot: DiffSlot,
        lines: &[usize],
    ) -> Option<(&DiffState, &FileDiff, Vec<usize>)> {
        let state = self.diff_in(slot)?;
        let (full, rows) = state.full_lines(lines)?;
        Some((state, full, rows))
    }

    /// Per row of the Changes diff (or card) in `slot`: the commit group its
    /// changed line belongs to (`None` for ungrouped lines, context and
    /// hunk headers, and with fewer than two groups). Lines typed and not
    /// saved show the group they will join.
    pub fn line_groups(&self, slot: DiffSlot) -> Vec<Option<GroupId>> {
        let Some(state) = self.diff_in(slot).filter(|_| self.selection.has_groups()) else {
            return Vec::new();
        };
        let Some(shown) = state.diff.as_ref() else {
            return Vec::new();
        };
        let path = &state.target.path;
        match &state.view {
            Some(view) if state.view_live => {
                let full = self.selection.line_groups(path, &view.full);
                (0..shown.line_count())
                    .map(|row| {
                        view.map
                            .full_row(row)
                            .and_then(|r| full.get(r).copied().flatten())
                    })
                    .collect()
            }
            Some(view) => {
                let keys = changes::line_keys(&view.full);
                let rows = view.map.compose(shown, &keys);
                self.selection
                    .composed_groups(path, &rows, &keys, self.group_view())
            }
            None => self.selection.line_groups(path, shown),
        }
    }
}

/// The changed row of `diff` nearest to line `line` of the new text: an
/// added line, else removed ones, which stand before the line after them.
fn change_near(diff: &FileDiff, line: u32) -> Option<usize> {
    let mut after = u32::MAX;
    let mut nearest: Option<((u32, bool), usize)> = None;
    for row in (0..diff.line_count()).rev() {
        let Some(shown) = diff.line(row) else {
            continue;
        };
        let at = shown.new_line.unwrap_or(after);
        after = at;
        let removed = shown.kind == LineKind::Removed;
        if removed || shown.kind == LineKind::Added {
            let key = (at.abs_diff(line), removed);
            if nearest.is_none_or(|(best, _)| key <= best) {
                nearest = Some((key, row));
            }
        }
    }
    nearest.map(|(_, row)| row)
}

/// Picks of the diff in `slot` shown as a view: the full diff's line
/// states on the view's rows (hunk headers after their lines). Empty while
/// a draft's rows show.
pub(super) fn view_line_states(state: &RepoState, slot: DiffSlot) -> Option<Vec<PickState>> {
    let diff = state.diff_in(slot)?;
    let view = diff.view.as_ref()?;
    let shown = diff.diff.as_ref()?;
    if !diff.view_live {
        return Some(Vec::new());
    }
    let full = state.selection.line_states(&diff.target.path, &view.full);
    let mut states: Vec<PickState> = (0..shown.line_count())
        .map(|row| {
            view.map
                .full_row(row)
                .and_then(|r| full.get(r).copied())
                .unwrap_or(PickState::None)
        })
        .collect();
    for (h, hunk) in shown.hunks.iter().enumerate() {
        let end = shown
            .hunks
            .get(h + 1)
            .map_or(shown.line_count(), |n| n.line);
        let (mut on, mut off) = (0, 0);
        for (row, state) in states.iter().enumerate().take(end).skip(hunk.line + 1) {
            if view.map.full_row(row).is_some() {
                if *state == PickState::All {
                    on += 1;
                } else {
                    off += 1;
                }
            }
        }
        if let Some(state) = states.get_mut(hunk.line) {
            *state = match (on, off) {
                (0, _) => PickState::None,
                (_, 0) => PickState::All,
                _ => PickState::Partial,
            };
        }
    }
    Some(states)
}

/// Builds view `spec` of `full` in a load job: reads HEAD's text of the
/// file (or none for a new file). `None` when the view shows `full` as
/// it is.
pub(super) fn load_view(
    backend: &dyn GitBackend,
    toplevel: &Path,
    spec: ViewSpec,
    full: &FileDiff,
    cancel: &CancelToken,
) -> Result<Option<(FileDiff, Arc<LoadedView>)>, GitError> {
    if full.content != DiffContent::Text
        || full.decoded.is_some()
        || crate::commit_groups::view_rows(&spec.picks, spec.index, full).is_none()
    {
        return Ok(None);
    }
    let oid = full
        .header
        .old_oid
        .as_deref()
        .filter(|o| !o.is_empty() && !o.chars().all(|c| c == '0'));
    let head = match oid {
        Some(oid) if !full.header.new_file => {
            match backend.blob(toplevel, oid, OLD_FILE_LIMIT, cancel)? {
                Some(bytes) => crate::diff::encoding::text_for_diff(bytes),
                None => return Ok(None),
            }
        }
        _ => Vec::new(),
    };
    Ok(
        LoadedView::build(spec, Arc::new(full.clone()), Arc::new(head))
            .map(|(diff, view)| (diff, Arc::new(view))),
    )
}

/// Brings the Changes diff and loaded Changes cards in line with the view
/// and the picks after a change of either: a loaded view is cut again
/// without git, a diff shown whole that a view now cuts loads again.
pub(super) fn refresh_views(scheduler: &JobScheduler, state: &mut RepoState, generation: &mut u64) {
    let mut slots = vec![DiffSlot::Changes];
    slots.extend(
        state
            .streams
            .loaded_slots()
            .into_iter()
            .filter(|s| matches!(s, DiffSlot::Stream(StreamHost::Changes, _))),
    );
    for slot in slots {
        let Some(diff) = state.diff_in(slot) else {
            continue;
        };
        if !diff.loading && diff.diff.is_none() {
            continue;
        }
        let wanted = state.view_spec(&diff.target);
        if wanted == diff.view_spec {
            continue;
        }
        // A load in flight was asked for another view: it loads again.
        let cached = diff.view.clone().filter(|_| !diff.loading);
        let reload = diff.loading || wanted.is_some();
        *generation += 1;
        match cached {
            Some(cached) => {
                submit_view_rebuild(scheduler, state, slot, *generation, cached, wanted)
            }
            None if reload => submit_diff(scheduler, state, slot, *generation),
            None => {
                if let Some(diff) = state.diff_mut(slot) {
                    diff.view_spec = None;
                }
            }
        }
    }
}

/// Cuts the view of `slot`'s file again from `cached` (its full diff and
/// HEAD's text, no git): as `spec` says, or the full diff without one.
fn submit_view_rebuild(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    slot: DiffSlot,
    generation: u64,
    cached: Arc<LoadedView>,
    spec: Option<ViewSpec>,
) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let key = state.key.clone();
    let counts = Arc::clone(&state.counts);
    let Some(diff) = state.diff_mut(slot) else {
        return;
    };
    diff.generation = generation;
    diff.loading = true;
    diff.rerun = false;
    diff.rebuilding = true;
    diff.view_spec = spec.clone();
    let target = diff.target.clone();
    let syntax = diff.syntax;
    diff.job = Some(
        scheduler.submit(JobSpec::read(&key, slot.label(), move |ctx| {
            let built = spec.and_then(|spec| {
                LoadedView::build(spec, Arc::clone(&cached.full), Arc::clone(&cached.head))
            });
            let (mut shown, view) = match built {
                Some((shown, view)) => (shown, Some(Arc::new(view))),
                None => ((*cached.full).clone(), None),
            };
            shown.counts = counts.counts(&target.path, &shown);
            let markdown = match &view {
                Some(view) => {
                    markdown::read_sides_over(&toplevel, &target, &shown, Some(view.old.bytes()))?
                }
                None => markdown::read_sides(
                    ctx.backend(),
                    &toplevel,
                    &target,
                    &shown,
                    ctx.cancel_token(),
                )?,
            };
            Ok(JobOutput::Diff {
                generation,
                diff: Box::new(shown),
                staged: None,
                markdown,
                syntax,
                view,
                fingerprint: None,
            })
        })),
    );
}

impl DiffState {
    /// [`RepoState::full_lines`] of this diff.
    pub(super) fn full_lines(&self, lines: &[usize]) -> Option<(&FileDiff, Vec<usize>)> {
        let shown = self.diff.as_ref()?;
        match &self.view {
            Some(view) if self.view_live => {
                Some((view.full.as_ref(), view.map.full_rows(shown, lines)))
            }
            Some(_) => None,
            None => Some((shown, lines.to_vec())),
        }
    }
}

impl Runtime {
    /// Shows commit group view `view`: a group's view selects that group,
    /// Ungrouped's keeps the selected group (refused while nothing is
    /// ungrouped). Returns whether the view changed.
    pub fn set_group_view(&mut self, key: &Path, view: GroupView) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        if state.group_view().is_none() || state.group_view() == Some(view) {
            return false;
        }
        match view {
            GroupView::Group(id) => {
                if !state.selection.select_group(id) {
                    return false;
                }
                state.group_views.ungrouped = false;
            }
            GroupView::Ungrouped => {
                if state.selection.ungrouped().is_empty() {
                    return false;
                }
                state.group_views.ungrouped = true;
            }
        }
        state.rebuild_changes();
        self.selection_changed(key, true)
    }

    /// Moves `lines` of the Changes diff or card in `slot` (rows shown: a
    /// view's rows; a hunk header takes its hunk) to `target`. The view
    /// and the selected group stay.
    pub fn move_lines_in(
        &mut self,
        key: &Path,
        slot: DiffSlot,
        target: MoveTarget,
        lines: &[usize],
    ) -> bool {
        let Some(state) = self.repos.get_mut(key).filter(|s| {
            s.amend.is_none() && s.can_pick_lines_in(slot) && !s.commit_mode().locks_picks()
        }) else {
            return false;
        };
        let diff = draft::target_diff_ref(&state.diff, &state.streams, slot);
        let moved = match diff.and_then(|d| Some((d, d.full_lines(lines)?))) {
            Some((diff, (full, rows))) => {
                state
                    .selection
                    .move_lines(target, &diff.target.path, full, &rows)
            }
            None => false,
        };
        self.groups_changed(key, moved)
    }

    /// Moves files to `target`; in a view, a file the view holds part of
    /// moves only its lines the view holds. The view and the selected
    /// group stay.
    pub fn move_files_in(&mut self, key: &Path, target: MoveTarget, paths: &[PathBuf]) -> bool {
        let Some(state) = self
            .repos
            .get_mut(key)
            .filter(|s| s.amend.is_none() && !s.commit_mode().locks_picks())
        else {
            return false;
        };
        let view = state.group_view();
        let moved = state.selection.move_files(target, paths, view);
        self.groups_changed(key, moved)
    }
}
