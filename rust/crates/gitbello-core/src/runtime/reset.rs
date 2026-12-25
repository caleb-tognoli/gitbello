//! Reset to here (UX.md Reset to here): the dialog's check and the reset,
//! undone through the undo strip like a rebase ([`RepoState::rebase_undo`]).

use super::*;
use crate::reset::{shelf_name, target_name, ResetCheck, ResetDone, ResetMode};

pub const RESET_CHECK_JOB_LABEL: &str = "check reset";
pub const RESET_JOB_LABEL: &str = "reset";

/// The check the reset dialog asked for, per repository.
#[derive(Default)]
pub(super) struct ResetState {
    requested: Option<String>,
    check: Option<ResetCheck>,
}

impl RepoState {
    /// The check of the last [`Runtime::load_reset_check`], once it arrived.
    pub fn reset_check(&self) -> Option<&ResetCheck> {
        self.reset.check.as_ref()
    }
}

impl Runtime {
    /// Works out what resetting HEAD to `target` would do: the commits it
    /// leaves (and how many of them are pushed) and gains. It arrives as
    /// [`RuntimeEvent::ResetCheckLoaded`]. Label [`RESET_CHECK_JOB_LABEL`].
    pub fn load_reset_check(&mut self, key: &Path, target: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        state.reset.check = None;
        state.reset.requested = Some(target.to_owned());
        let target = target.to_owned();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, RESET_CHECK_JOB_LABEL, move |ctx| {
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    let not_found = || {
                        GitError::new(
                            "reset",
                            GitErrorKind::Stale,
                            "the commit is gone; refresh and try again",
                        )
                    };
                    let oid = backend
                        .resolve(&toplevel, &target, cancel)?
                        .ok_or_else(not_found)?;
                    let head = backend
                        .resolve(&toplevel, "HEAD", cancel)?
                        .ok_or_else(not_found)?;
                    let leaving = backend.count_commits(
                        &toplevel,
                        std::slice::from_ref(&oid),
                        &head,
                        cancel,
                    )?;
                    let gaining = backend.count_commits(
                        &toplevel,
                        std::slice::from_ref(&head),
                        &oid,
                        cancel,
                    )?;
                    // Left commits the upstream lacks are local; the rest are pushed.
                    let pushed = match upstream(backend, &toplevel, cancel) {
                        Some(upstream) if leaving > 0 => {
                            let local = backend.count_commits(
                                &toplevel,
                                &[oid.clone(), upstream],
                                &head,
                                cancel,
                            )?;
                            leaving - local
                        }
                        _ => 0,
                    };
                    Ok(JobOutput::ResetCheck(Box::new(ResetCheck {
                        target,
                        oid,
                        leaving,
                        gaining,
                        pushed,
                    })))
                })),
        )
    }

    /// Resets HEAD (the current branch, or a detached HEAD) to `target`
    /// with `mode`. [`ResetMode::Discard`] leaves local changes, untracked
    /// files included, on a shelf first. It can be undone from the undo
    /// strip ([`RepoState::rebase_undo`]). `subject` is the target's, for the
    /// shelf's name and the undo strip (the short hash without one). `None`
    /// during an operation. Label [`RESET_JOB_LABEL`].
    pub fn reset_head(
        &self,
        key: &Path,
        target: &str,
        mode: ResetMode,
        subject: &str,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.operation.is_none())?;
        if mode == ResetMode::Discard {
            self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        }
        let branch = state.current_branch().unwrap_or_default().to_owned();
        let shelf = shelf_message(
            if branch.is_empty() { "HEAD" } else { &branch },
            &shelf_name(target, subject),
            false,
        );
        let shown = target_name(target, subject);
        let target = target.to_owned();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RESET_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Commit, shown.as_str()));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let before = backend.resolve(&toplevel, "HEAD", cancel)?;
                let upstream = upstream(backend, &toplevel, cancel);
                let stashed = match mode {
                    ResetMode::Discard => backend.stash_push(&toplevel, &shelf, cancel)?,
                    _ => None,
                };
                // Once the changes are shelved the reset must not be cut short.
                let reset = backend.reset_head(&toplevel, &target, mode, &CancelToken::new());
                if let (Err(_), Some(oid)) = (&reset, &stashed) {
                    backend.restore_shelf(&toplevel, oid, &CancelToken::new())?;
                }
                reset?;
                let after = backend.resolve(&toplevel, "HEAD", &CancelToken::new())?;
                Ok(match (before, after) {
                    (Some(before), Some(after)) if before != after => {
                        JobOutput::Rebased(Box::new(RebaseUndo {
                            branch,
                            onto: shown,
                            before,
                            after,
                            rewrite: None,
                            reset: Some(ResetDone {
                                mode,
                                shelf: stashed,
                                upstream,
                            }),
                            run: None,
                        }))
                    }
                    _ => JobOutput::Done,
                })
            },
        )))
    }

    /// Handles the reset check's result. Returns whether `label` was it.
    pub(super) fn apply_reset_event(
        state: &mut RepoState,
        _job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label != RESET_CHECK_JOB_LABEL {
            return false;
        }
        let Some(target) = state.reset.requested.clone() else {
            return true;
        };
        match kind {
            EventKind::Finished(Ok(JobOutput::ResetCheck(check))) => {
                if check.target != target {
                    return true;
                }
                state.reset.check = Some(check.as_ref().clone());
            }
            EventKind::Finished(Err(_)) => {}
            _ => return true,
        }
        state.reset.requested = None;
        out.push(RuntimeEvent::ResetCheckLoaded {
            repo: repo.to_owned(),
            target,
        });
        true
    }
}

/// The current branch's upstream commit; `None` without one (or detached).
fn upstream(backend: &dyn GitBackend, toplevel: &Path, cancel: &CancelToken) -> Option<String> {
    backend
        .resolve(toplevel, "@{upstream}", cancel)
        .ok()
        .flatten()
}
