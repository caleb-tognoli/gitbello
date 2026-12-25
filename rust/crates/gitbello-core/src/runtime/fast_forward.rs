//! Fast-forwarding local branches that are only behind their upstream
//! (UX.md Sync): every such branch moves to its upstream as last fetched,
//! without checking it out. Branches checked out nowhere move in one
//! guarded ref update; a branch checked out in a worktree is fast-forwarded
//! there (`merge --ff-only`), so its files follow. Undo puts each branch
//! back while it is still where the fast-forward left it.

use std::path::{Path, PathBuf};

use super::{worktree_refresh, RepoState, Runtime, WriteReach};
use crate::backend::GitBackend;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::jobs::{EventKind, JobId, JobOutput, JobSpec, RefreshKind};
use crate::merge::MergeMode;
use crate::oplog::RefUpdate;
use crate::repo::{Operation, Ref, RefKind, Worktree};

pub const FAST_FORWARD_JOB_LABEL: &str = "fast-forward branches";
pub const UNDO_FAST_FORWARD_JOB_LABEL: &str = "undo fast-forward";

/// What the reflogs say moved the branches checked out nowhere.
const REFLOG_MESSAGE: &str = "gitbello: fast-forward";

/// Fast-forwards remembered for undo, per repository.
const MAX_FAST_FORWARDS: usize = 20;

/// A local branch that is only behind its upstream, as the refs last read
/// show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastForwardCandidate {
    /// `main`.
    pub branch: String,
    /// The upstream's full name (`refs/remotes/origin/main`).
    pub upstream_ref: String,
    /// `origin/main`.
    pub upstream: String,
    /// Commits it is behind.
    pub behind: u32,
}

/// A branch a fast-forward moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastForwarded {
    pub branch: String,
    /// `origin/main`.
    pub upstream: String,
    pub from: String,
    pub to: String,
    /// The worktree it was fast-forwarded in, when it is checked out.
    pub worktree: Option<PathBuf>,
}

/// Why a branch did not move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// It is no longer only behind its upstream (it moved, or the upstream
    /// did, since the refs were read).
    NotBehind,
    /// Its worktree is in the middle of a merge, rebase, …
    Operation(Operation),
    /// Its worktree's changes would be overwritten.
    LocalChanges,
    /// git refused; its message.
    Failed(String),
}

impl SkipReason {
    /// The id GDScript maps to its text.
    pub fn id(&self) -> &'static str {
        match self {
            Self::NotBehind => "not_behind",
            Self::Operation(_) => "operation",
            Self::LocalChanges => "local_changes",
            Self::Failed(_) => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastForwardSkip {
    pub branch: String,
    /// The worktree it is checked out in, if any.
    pub worktree: Option<PathBuf>,
    pub reason: SkipReason,
}

/// What [`Runtime::fast_forward_branches`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FastForwardResult {
    /// In the order of the candidates (branch names A–Z).
    pub moved: Vec<FastForwarded>,
    pub skipped: Vec<FastForwardSkip>,
}

/// The local branches in `refs` that are only behind their upstream
/// (ahead 0, behind more than 0, the upstream still there), A–Z.
pub fn fast_forward_candidates(refs: &[Ref]) -> Vec<FastForwardCandidate> {
    let mut found: Vec<FastForwardCandidate> = refs
        .iter()
        .filter(|r| r.kind == RefKind::Branch)
        .filter(|r| r.tracking.ahead == 0 && r.tracking.behind > 0 && !r.tracking.gone)
        .filter_map(|r| {
            let upstream_ref = r.upstream.as_deref()?;
            let upstream = refs.iter().find(|u| u.name == upstream_ref)?;
            Some(FastForwardCandidate {
                branch: r.short_name.clone(),
                upstream_ref: upstream_ref.to_owned(),
                upstream: upstream.short_name.clone(),
                behind: r.tracking.behind,
            })
        })
        .collect();
    found.sort_by(|a, b| a.branch.cmp(&b.branch));
    found
}

#[derive(Debug, Default)]
pub(super) struct FastForwardState {
    /// Finished fast-forwards that moved something, newest last, with their
    /// job; an undo that finishes removes its entry.
    done: Vec<(JobId, FastForwardResult)>,
}

impl RepoState {
    /// The local branches that are only behind their upstream
    /// ([`fast_forward_candidates`]) as the refs last read show them.
    pub fn fast_forward_candidates(&self) -> Vec<FastForwardCandidate> {
        self.refs
            .as_deref()
            .map(fast_forward_candidates)
            .unwrap_or_default()
    }

    /// What fast-forward job `job` did, once it finished (until it is
    /// undone).
    pub fn fast_forwarded(&self, job: JobId) -> Option<&FastForwardResult> {
        self.fast_forward
            .done
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, r)| r)
    }

    /// Whether fast-forward job `job` moved branches that Undo can put back.
    pub fn can_undo_fast_forward(&self, job: JobId) -> bool {
        self.fast_forwarded(job)
            .is_some_and(|r| !r.moved.is_empty())
    }
}

impl Runtime {
    /// Fast-forwards the [`RepoState::fast_forward_candidates`] branches
    /// named in `only` (every one when it is empty) to their upstream as
    /// last fetched; `None` when none of them is a candidate. The result is
    /// [`RepoState::fast_forwarded`]. Label [`FAST_FORWARD_JOB_LABEL`].
    pub fn fast_forward_branches(&self, key: &Path, only: &[String]) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let mut candidates = state.fast_forward_candidates();
        if !only.is_empty() {
            candidates.retain(|c| only.contains(&c.branch));
        }
        if candidates.is_empty() {
            return None;
        }
        let names = candidates.iter().map(|c| c.branch.clone()).collect();
        self.clear_of_unsaved(key, &WriteReach::Branches(names))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            FAST_FORWARD_JOB_LABEL,
            worktree_refresh().with(RefreshKind::Status),
            move |ctx| {
                fast_forward_job(ctx.backend(), &toplevel, &candidates, ctx.cancel_token())
                    .map(|result| JobOutput::FastForwarded(Box::new(result)))
            },
        )))
    }

    /// Puts back what fast-forward job `job` moved: each branch still where
    /// it left it goes back (checked-out ones in their worktree, as a
    /// checkout moves them, which keeps the index and refuses when changes
    /// clash); one already back is fine. Fails naming the branches that moved since. Label
    /// [`UNDO_FAST_FORWARD_JOB_LABEL`].
    pub fn undo_fast_forward(&self, key: &Path, job: JobId) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let moved = state.fast_forwarded(job)?.moved.clone();
        if moved.is_empty() {
            return None;
        }
        self.clear_of_unsaved(key, &WriteReach::UndoFastForward(job))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_FAST_FORWARD_JOB_LABEL,
            worktree_refresh().with(RefreshKind::Status),
            move |ctx| {
                undo_fast_forward_job(ctx.backend(), &toplevel, &moved, ctx.cancel_token())
                    .map(|()| JobOutput::FastForwardUndone(job))
            },
        )))
    }

    /// Keeps the fast-forwards' results for undo, and drops one once undone.
    pub(super) fn apply_fast_forward_event(state: &mut RepoState, job: JobId, kind: &EventKind) {
        let done = &mut state.fast_forward.done;
        match kind {
            EventKind::Finished(Ok(JobOutput::FastForwarded(result))) => {
                done.push((job, result.as_ref().clone()));
                let excess = done.len().saturating_sub(MAX_FAST_FORWARDS);
                done.drain(..excess);
            }
            EventKind::Finished(Ok(JobOutput::FastForwardUndone(of))) => {
                done.retain(|(id, _)| id != of);
            }
            _ => {}
        }
    }
}

/// The worktree (folder still there) that has `full` (`refs/heads/x`)
/// checked out.
pub(super) fn checked_out_in<'a>(worktrees: &'a [Worktree], full: &str) -> Option<&'a Worktree> {
    worktrees
        .iter()
        .find(|w| w.branch.as_deref() == Some(full) && w.prunable.is_none() && !w.bare)
}

/// The work of [`Runtime::fast_forward_branches`]: each candidate is
/// checked again against the refs as they are now.
pub fn fast_forward_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    candidates: &[FastForwardCandidate],
    cancel: &CancelToken,
) -> Result<FastForwardResult, GitError> {
    let worktrees = backend.worktrees(toplevel, cancel)?;
    let mut result = FastForwardResult::default();
    let mut nowhere: Vec<FastForwarded> = Vec::new();
    for candidate in candidates {
        let full = format!("refs/heads/{}", candidate.branch);
        let worktree = checked_out_in(&worktrees, &full).map(|w| w.path.clone());
        let skip = |reason: SkipReason| FastForwardSkip {
            branch: candidate.branch.clone(),
            worktree: worktree.clone(),
            reason,
        };
        let from = backend.resolve(toplevel, &full, cancel)?;
        let to = backend.resolve(toplevel, &candidate.upstream_ref, cancel)?;
        let (Some(from), Some(to)) = (from, to) else {
            result.skipped.push(skip(SkipReason::NotBehind));
            continue;
        };
        if from == to || !backend.is_ancestor(toplevel, &from, &to, cancel)? {
            result.skipped.push(skip(SkipReason::NotBehind));
            continue;
        }
        let moved = FastForwarded {
            branch: candidate.branch.clone(),
            upstream: candidate.upstream.clone(),
            from,
            to,
            worktree: worktree.clone(),
        };
        let Some(path) = worktree.as_deref() else {
            nowhere.push(moved);
            continue;
        };
        if let Some(details) = backend.operation_details(path, cancel)? {
            result
                .skipped
                .push(skip(SkipReason::Operation(details.kind)));
            continue;
        }
        match backend.merge(path, &moved.to, MergeMode::FastForwardOnly, None, cancel) {
            Ok(()) => result.moved.push(moved),
            Err(err) if err.kind == GitErrorKind::Cancelled => return Err(err),
            Err(err) if err.kind == GitErrorKind::LocalChanges => {
                result.skipped.push(skip(SkipReason::LocalChanges));
            }
            Err(err) => result
                .skipped
                .push(skip(SkipReason::Failed(first_line(&err)))),
        }
    }
    if !nowhere.is_empty() {
        let updates: Vec<RefUpdate> = nowhere
            .iter()
            .map(|m| RefUpdate::Set {
                name: format!("refs/heads/{}", m.branch),
                to: m.to.clone(),
                from: Some(m.from.clone()),
            })
            .collect();
        backend.update_refs(toplevel, &updates, REFLOG_MESSAGE, cancel)?;
        result.moved.extend(nowhere);
    }
    let order = |branch: &str| candidates.iter().position(|c| c.branch == branch);
    result.moved.sort_by_key(|m| order(&m.branch));
    result.skipped.sort_by_key(|s| order(&s.branch));
    Ok(result)
}

/// git's first line of `err`, without its `fatal: ` or `error: `.
fn first_line(err: &GitError) -> String {
    let line = err
        .stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = line
        .strip_prefix("fatal: ")
        .or_else(|| line.strip_prefix("error: "))
        .unwrap_or(line);
    if line.is_empty() {
        err.kind.to_string()
    } else {
        line.to_owned()
    }
}

/// The work of [`Runtime::undo_fast_forward`].
pub fn undo_fast_forward_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    moved: &[FastForwarded],
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let worktrees = backend.worktrees(toplevel, cancel)?;
    let mut updates: Vec<RefUpdate> = Vec::new();
    let mut refused: Vec<&str> = Vec::new();
    for m in moved {
        let full = format!("refs/heads/{}", m.branch);
        let now = backend.resolve(toplevel, &full, cancel)?;
        if now.as_deref() == Some(m.from.as_str()) {
            continue;
        }
        if now.as_deref() != Some(m.to.as_str()) {
            refused.push(&m.branch);
            continue;
        }
        match checked_out_in(&worktrees, &full) {
            Some(wt) => match backend.reset_keep(&wt.path, &m.from, cancel) {
                Ok(()) => {}
                Err(err) if err.kind == GitErrorKind::Cancelled => return Err(err),
                Err(_) => refused.push(&m.branch),
            },
            None => updates.push(RefUpdate::Set {
                name: full,
                to: m.from.clone(),
                from: Some(m.to.clone()),
            }),
        }
    }
    if !updates.is_empty() {
        backend.update_refs(toplevel, &updates, "gitbello: undo fast-forward", cancel)?;
    }
    if refused.is_empty() {
        Ok(())
    } else {
        Err(GitError::new(
            "undo fast-forward",
            GitErrorKind::Stale,
            format!(
                "Not put back, moved or changed since: {}",
                refused.join(", ")
            ),
        ))
    }
}
