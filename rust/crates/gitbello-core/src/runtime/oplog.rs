//! Operation log (UX.md Operation log): reading a repository's log, the
//! restore's plan, the restore and its undo. The capture itself runs in
//! the job worker ([`crate::oplog::OpLog::begin`]).

use super::*;
use crate::oplog::{OpEntry, RestorePlan, RESTORE_JOB_LABEL};

/// Reads the log (and records changes made outside gitbello).
pub const OPLOG_JOB_LABEL: &str = "read operation log";
/// Works out what a restore does.
pub const RESTORE_PLAN_JOB_LABEL: &str = "check restore";
pub use crate::oplog::RESTORE_JOB_LABEL as RESTORE_OPERATION_JOB_LABEL;
/// Takes back the newest restore (its toast's Undo).
pub const UNDO_RESTORE_JOB_LABEL: &str = "undo restore";

/// The log and the plan the Operation log dialog asked for, per worktree.
#[derive(Default)]
pub(super) struct OpLogState {
    entries: Option<Vec<OpEntry>>,
    plan_requested: Option<u64>,
    plan: Option<RestorePlan>,
}

impl RepoState {
    /// The log's entries, newest first, once [`Runtime::load_oplog`]
    /// read them.
    pub fn oplog(&self) -> Option<&[OpEntry]> {
        self.oplog.entries.as_deref()
    }

    /// The plan of the last [`Runtime::load_restore_plan`], once it arrived.
    pub fn restore_plan(&self) -> Option<&RestorePlan> {
        self.oplog.plan.as_ref()
    }
}

/// A finished job's result, unless it was cancelled (superseded).
fn finished(kind: &EventKind) -> Option<&Result<JobOutput, GitError>> {
    match kind {
        EventKind::Finished(Err(e)) if e.kind == GitErrorKind::Cancelled => None,
        EventKind::Finished(result) => Some(result),
        _ => None,
    }
}

impl Runtime {
    /// Reads `key`'s operation log in the background (recording changes
    /// made outside gitbello first). It arrives as
    /// [`RuntimeEvent::OpLogLoaded`]. Label [`OPLOG_JOB_LABEL`].
    pub fn load_oplog(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let oplog = Arc::clone(&self.oplog);
        let spec = JobSpec::read(key, OPLOG_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let mut entries = oplog.entries(backend, &toplevel, cancel)?;
            entries.reverse();
            Ok(JobOutput::OpLog(entries))
        })
        .with_priority(JobPriority::Interactive)
        .superseding();
        Some(self.scheduler.submit(spec))
    }

    /// Works out what restoring to just before entry `id` does. It arrives
    /// as [`RuntimeEvent::RestorePlanLoaded`]. Label
    /// [`RESTORE_PLAN_JOB_LABEL`].
    pub fn load_restore_plan(&mut self, key: &Path, id: u64) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        state.oplog.plan = None;
        state.oplog.plan_requested = Some(id);
        let oplog = Arc::clone(&self.oplog);
        let spec = JobSpec::read(key, RESTORE_PLAN_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let plan = oplog.plan(backend, &toplevel, id, cancel)?;
            Ok(JobOutput::RestorePlan(Box::new(plan)))
        })
        .with_priority(JobPriority::Interactive)
        .superseding();
        Some(self.scheduler.submit(spec))
    }

    /// Restores the refs to just before entry `id`, as the plan that
    /// [`Runtime::load_restore_plan`] loaded for it says (refused when they
    /// moved since). `None` without that plan, while it is blocked, or
    /// during an operation. Label [`RESTORE_OPERATION_JOB_LABEL`]; it is
    /// logged itself, so [`Runtime::undo_restore`] takes it back.
    pub fn restore_operation(&mut self, key: &Path, id: u64) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.operation.is_none())?;
        let plan = state
            .oplog
            .plan
            .clone()
            .filter(|p| p.entry == id && p.block.is_none() && !p.is_empty())?;
        self.clear_of_unsaved(key, &WriteReach::Repository)?;
        let oplog = Arc::clone(&self.oplog);
        let spec = JobSpec::write(key, RESTORE_JOB_LABEL, RefreshSet::all(), move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            oplog.restore(backend, &toplevel, &plan, cancel)?;
            Ok(JobOutput::Done)
        })
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// Takes back the newest restore (its toast's Undo): restores to just
    /// before its entry, which must still be the newest. Label
    /// [`UNDO_RESTORE_JOB_LABEL`].
    pub fn undo_restore(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key).filter(|s| s.operation.is_none())?;
        self.clear_of_unsaved(key, &WriteReach::Repository)?;
        let oplog = Arc::clone(&self.oplog);
        let spec = JobSpec::write(key, UNDO_RESTORE_JOB_LABEL, RefreshSet::all(), move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let entries = oplog.entries(backend, &toplevel, cancel)?;
            let newest = entries
                .last()
                .filter(|e| e.label == RESTORE_JOB_LABEL)
                .ok_or_else(|| {
                    GitError::new(
                        "undo restore",
                        GitErrorKind::Stale,
                        "something else changed the branches since the restore",
                    )
                })?;
            let plan = oplog.plan(backend, &toplevel, newest.id, cancel)?;
            oplog.restore(backend, &toplevel, &plan, cancel)?;
            Ok(JobOutput::Done)
        })
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// Handles the operation log's events; `true` when it took the event.
    pub(super) fn apply_oplog_event(
        &mut self,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        match label {
            OPLOG_JOB_LABEL => {
                // A read a newer one superseded can end after it: keep the newer.
                if let Some(result) = finished(kind) {
                    if let Some(state) = self.repos.get_mut(repo) {
                        state.oplog.entries = match result {
                            Ok(JobOutput::OpLog(entries)) => Some(entries.clone()),
                            // A failed read keeps what was shown.
                            _ => Some(state.oplog.entries.take().unwrap_or_default()),
                        };
                        out.push(RuntimeEvent::OpLogLoaded {
                            repo: repo.to_path_buf(),
                        });
                    }
                }
                true
            }
            RESTORE_PLAN_JOB_LABEL => {
                if let Some(result) = finished(kind) {
                    if let Some(state) = self.repos.get_mut(repo) {
                        let Some(entry) = state.oplog.plan_requested else {
                            return true;
                        };
                        state.oplog.plan = match result {
                            Ok(JobOutput::RestorePlan(plan)) if plan.entry == entry => {
                                Some(plan.as_ref().clone())
                            }
                            _ => None,
                        };
                        out.push(RuntimeEvent::RestorePlanLoaded {
                            repo: repo.to_path_buf(),
                            entry,
                        });
                    }
                }
                true
            }
            // Reported as jobs too: not taken.
            _ => false,
        }
    }
}
