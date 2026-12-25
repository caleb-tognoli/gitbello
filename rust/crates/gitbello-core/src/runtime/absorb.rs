//! Absorb and Fold in changes (UX.md History editing): the preview's check
//! and the edits, undone through the undo strip like any history edit
//! ([`RepoState::rebase_undo`]).

use super::*;
use crate::absorb::{AbsorbSource, Absorption};
use crate::backend::AbsorbInput;
use crate::history_edit::{RewriteBlock, RewriteDone, RewriteKind};

pub const ABSORB_CHECK_JOB_LABEL: &str = "check absorb";
pub const FOLD_IN_CHECK_JOB_LABEL: &str = "check fold in";

/// Why Absorb waits while the branch's commits are read
/// ([`RewriteBlock::Loading`]).
const HISTORY_LOADING: &str = "History still loading";

/// The automatic shelf that holds the working copy's tracked changes while
/// an absorb or fold-in of them runs.
const ABSORB_SHELF_NAME: &str = "Kept while absorbing changes";

/// The check the preview asked for, per repository.
#[derive(Default)]
pub(super) struct AbsorbState {
    requested: Option<AbsorbSource>,
    check: Option<(AbsorbSource, Absorption)>,
    error: Option<String>,
    /// Fold in's check: the commit asked about, and once it arrived
    /// `(target, HEAD, conflicting commits)`.
    fold_requested: Option<String>,
    fold_check: Option<(String, String, Vec<String>)>,
}

impl RepoState {
    /// The last [`Runtime::load_absorb_check`], once it arrived and while
    /// HEAD is still where it was read.
    pub fn absorb_check(&self) -> Option<(&AbsorbSource, &Absorption)> {
        let (source, check) = self.absorb.check.as_ref()?;
        let list = self.rewritable()?;
        (list.head == check.head).then_some((source, check))
    }

    /// The commits (newest first) folding the ticked changes into `oid`
    /// would conflict with, once [`Runtime::load_fold_in_check`] arrived and
    /// while HEAD is still where it was read; `Some(empty)` when it applies.
    pub fn fold_in_check(&self, oid: &str) -> Option<&[String]> {
        let (target, head, conflicts) = self.absorb.fold_check.as_ref()?;
        let list = self.rewritable()?;
        (target == oid && list.head == *head).then_some(conflicts.as_slice())
    }

    /// Why the last check failed, if it did.
    pub fn absorb_check_error(&self) -> Option<&str> {
        self.absorb.error.as_deref()
    }

    /// Why the ticked changes cannot be absorbed or folded in now, or `None`.
    pub fn absorb_block_reason(&self) -> Option<&'static str> {
        if self.amend.is_some() {
            return Some("Finish or cancel amend first");
        }
        let Some(status) = self.status.as_ref() else {
            return Some("No repository");
        };
        if self.operation.is_some() {
            return Some("Finish the operation in progress first");
        }
        if status.has_conflicts() {
            return Some("Resolve conflicts first");
        }
        match self.rewritable_or_block() {
            Err(RewriteBlock::Loading) => return Some(HISTORY_LOADING),
            Ok(list) if !list.commits.is_empty() => {}
            _ => return Some("No branch checked out"),
        }
        (self.selection.picked_count() == 0).then_some("Nothing included")
    }

    /// The selection as the backend writes it, for a job.
    fn picked_plan(&self) -> Option<crate::changes::CommitPlan> {
        Some(self.selection.plan(self.base_status()?))
    }
}

/// `source` ready for the backend (the ticked lines read in the job).
fn absorb_input(
    backend: &dyn GitBackend,
    toplevel: &Path,
    source: &AbsorbSource,
    plan: Option<crate::changes::CommitPlan>,
    cancel: &CancelToken,
) -> Result<AbsorbInput, GitError> {
    match (source, plan) {
        (AbsorbSource::Commit(oid), _) => Ok(AbsorbInput::Commit(oid.clone())),
        (AbsorbSource::Working, Some(plan)) => Ok(AbsorbInput::Working(selection_write(
            backend, toplevel, plan, cancel,
        )?)),
        (AbsorbSource::Working, None) => Err(GitError::new(
            "absorb",
            GitErrorKind::Stale,
            "Reading the changes",
        )),
    }
}

impl Runtime {
    /// Works out where the changes of `source` would go; it arrives as
    /// [`RuntimeEvent::AbsorbCheckLoaded`]. Label [`ABSORB_CHECK_JOB_LABEL`].
    pub fn load_absorb_check(&mut self, key: &Path, source: AbsorbSource) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let list = state.rewritable()?.clone();
        let plan = match source {
            AbsorbSource::Working => Some(state.picked_plan()?),
            AbsorbSource::Commit(_) => None,
        };
        state.absorb.check = None;
        state.absorb.error = None;
        state.absorb.requested = Some(source.clone());
        Some(
            self.scheduler
                .submit(JobSpec::read(key, ABSORB_CHECK_JOB_LABEL, move |ctx| {
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    let input = absorb_input(backend, &toplevel, &source, plan, cancel)?;
                    let check = backend.absorb_check(&toplevel, &input, &list, cancel)?;
                    Ok(JobOutput::AbsorbCheck(Box::new((source, check))))
                })),
        )
    }

    /// Works out which later commits folding the ticked changes into `oid`
    /// would conflict with; it arrives as [`RuntimeEvent::FoldInCheckLoaded`].
    /// Label [`FOLD_IN_CHECK_JOB_LABEL`].
    pub fn load_fold_in_check(&mut self, key: &Path, oid: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        if state.absorb_block_reason().is_some() {
            return None;
        }
        let list = state.rewritable()?.clone();
        let target = list.index(oid)?;
        let plan = state.picked_plan()?;
        state.absorb.fold_check = None;
        state.absorb.fold_requested = Some(oid.to_owned());
        let oid = oid.to_owned();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, FOLD_IN_CHECK_JOB_LABEL, move |ctx| {
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    let write = selection_write(backend, &toplevel, plan, cancel)?;
                    let conflicts =
                        backend.fold_in_check(&toplevel, &write, &list, target, cancel)?;
                    Ok(JobOutput::FoldInCheck(Box::new((
                        oid, list.head, conflicts,
                    ))))
                })),
        )
    }

    /// Folds the changes of `source` into the commits that last touched
    /// their lines, pushed ones only with `include_pushed`, as one history
    /// edit, leaving out the `(owner oid, path)` changes in `skipped`. The
    /// working copy keeps every file. `None` when it cannot run. Label
    /// [`EDIT_HISTORY_JOB_LABEL`].
    pub fn absorb(
        &self,
        key: &Path,
        source: AbsorbSource,
        include_pushed: bool,
        skipped: Vec<(String, String)>,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let list = state.rewritable()?.clone();
        let branch = state.current_branch()?.to_owned();
        let (plan, subject) = match &source {
            AbsorbSource::Working => {
                if state.absorb_block_reason().is_some() {
                    return None;
                }
                (Some(state.picked_plan()?), String::new())
            }
            AbsorbSource::Commit(oid) => (None, list.commit(oid)?.subject.clone()),
        };
        let upstream = state.head_info.upstream_oid.clone();
        let shelf = shelf_message(&branch, ABSORB_SHELF_NAME, true);
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            EDIT_HISTORY_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let input = absorb_input(backend, &toplevel, &source, plan, cancel)?;
                let done = backend.absorb(
                    &toplevel,
                    &input,
                    &list,
                    include_pushed,
                    &skipped,
                    &shelf,
                    cancel,
                )?;
                let after = backend
                    .resolve(&toplevel, "HEAD", &CancelToken::new())?
                    .unwrap_or_default();
                let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
                Ok(JobOutput::Rebased(Box::new(RebaseUndo {
                    branch,
                    // Shown nowhere; marks a history edit for the undo strip.
                    onto: list.head.chars().take(7).collect(),
                    before: list.head.clone(),
                    after,
                    rewrite: Some(RewriteDone {
                        kind: RewriteKind::Absorb,
                        subject,
                        upstream,
                        changes: count(done.changes(include_pushed)),
                        commits: count(done.taken(include_pushed).count()),
                        keep_files: source == AbsorbSource::Working,
                        oid: None,
                    }),
                    reset: None,
                    run: None,
                })))
            },
        )))
    }

    /// Folds the ticked changes into commit `oid` of the current branch as
    /// a fixup. A later commit may conflict: the rebase stops for the
    /// banner and the changes wait on an automatic shelf. `None` when it
    /// cannot run. Label [`EDIT_HISTORY_JOB_LABEL`].
    pub fn fold_in(&self, key: &Path, oid: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        if state.absorb_block_reason().is_some() {
            return None;
        }
        let list = state.rewritable()?.clone();
        let target = list.index(oid)?;
        let branch = state.current_branch()?.to_owned();
        let plan = state.picked_plan()?;
        let subject = list.commits[target].subject.clone();
        let upstream = state.head_info.upstream_oid.clone();
        let shelf = shelf_message(&branch, ABSORB_SHELF_NAME, true);
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            EDIT_HISTORY_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::subject(&subject));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let write = selection_write(backend, &toplevel, plan, cancel)?;
                backend.fold_in(&toplevel, &write, &list, target, &shelf, cancel)?;
                let after = backend
                    .resolve(&toplevel, "HEAD", &CancelToken::new())?
                    .unwrap_or_default();
                Ok(JobOutput::Rebased(Box::new(RebaseUndo {
                    branch,
                    // Shown nowhere; marks a history edit for the undo strip.
                    onto: list.head.chars().take(7).collect(),
                    before: list.head.clone(),
                    after,
                    rewrite: Some(RewriteDone {
                        kind: RewriteKind::FoldIn,
                        subject,
                        upstream,
                        changes: 0,
                        commits: 1,
                        keep_files: true,
                        oid: None,
                    }),
                    reset: None,
                    run: None,
                })))
            },
        )))
    }

    /// Handles the absorb check's result. Returns whether `label` was it.
    pub(super) fn apply_absorb_event(
        state: &mut RepoState,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label == FOLD_IN_CHECK_JOB_LABEL {
            let Some(requested) = state.absorb.fold_requested.clone() else {
                return true;
            };
            match kind {
                EventKind::Finished(Ok(JobOutput::FoldInCheck(check))) => {
                    if check.0 != requested {
                        return true;
                    }
                    state.absorb.fold_check = Some(check.as_ref().clone());
                }
                EventKind::Finished(Err(_)) => state.absorb.fold_check = None,
                _ => return true,
            }
            state.absorb.fold_requested = None;
            out.push(RuntimeEvent::FoldInCheckLoaded {
                repo: repo.to_owned(),
            });
            return true;
        }
        if label != ABSORB_CHECK_JOB_LABEL {
            return false;
        }
        let Some(requested) = state.absorb.requested.clone() else {
            return true;
        };
        match kind {
            EventKind::Finished(Ok(JobOutput::AbsorbCheck(check))) => {
                if check.0 != requested {
                    return true;
                }
                state.absorb.check = Some(check.as_ref().clone());
            }
            EventKind::Finished(Err(err)) => state.absorb.error = Some(err.to_string()),
            _ => return true,
        }
        state.absorb.requested = None;
        out.push(RuntimeEvent::AbsorbCheckLoaded {
            repo: repo.to_owned(),
        });
        true
    }
}
