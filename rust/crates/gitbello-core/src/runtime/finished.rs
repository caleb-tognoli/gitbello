//! Which linked worktrees' work is finished (their branch merged, squashed
//! or gone on the remote): the chips' quiet marker and the worktree list's
//! "N merged" (UX.md Worktree strip). Read again in the background, once for
//! all open worktrees of a repository (`siblings`), when the base or a branch
//! checked out in a linked worktree moved, never on a status refresh.

use std::path::Path;

use super::RepoState;
use crate::backend::CONTENT_MERGE_LIMIT;
use crate::jobs::{JobId, JobOutput, JobScheduler, JobSpec};
use crate::repo::{Ref, RefKind, Worktree};
use crate::worktrees::{finished_worktrees, FinishedWorktree, MergedInto};

pub const FINISHED_SCAN_JOB_LABEL: &str = "find finished worktrees";

/// How far back the base's own line is read: a branch made from an older
/// commit than this, with nothing of its own, would count as merged.
pub(super) const FIRST_PARENT_LIMIT: usize = 2000;

/// What decides which worktrees are finished: read again only when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FinishedInput {
    base: String,
    /// The commit the base is at.
    base_tip: Option<String>,
    worktrees: Vec<Worktree>,
    /// Of each branch checked out in a linked worktree: its name, its commit,
    /// its upstream and whether that is gone.
    branches: Vec<(String, String, Option<String>, bool)>,
}

impl FinishedInput {
    /// From the worktrees and refs `state` holds; `None` until both are read
    /// or without a base.
    pub(super) fn of(state: &RepoState) -> Option<Self> {
        let refs: &[Ref] = state.refs.as_deref()?;
        let base = state.default_base()?;
        let mut worktrees = state.worktrees.clone()?;
        worktrees.retain(|wt| !wt.is_main && wt.prunable.is_none());
        for wt in &mut worktrees {
            // The branch says where it is; the list may lag behind the refs.
            if wt.branch.is_some() {
                wt.head = None;
            }
            wt.locked = None;
        }
        let branches = worktrees
            .iter()
            .filter_map(|wt| {
                let name = wt.branch.as_deref()?;
                let r = refs
                    .iter()
                    .find(|r| r.kind == RefKind::Branch && r.name == name)?;
                Some((
                    r.name.clone(),
                    r.target.clone(),
                    r.upstream.clone(),
                    r.tracking.gone,
                ))
            })
            .collect();
        let base_tip = refs
            .iter()
            .find(|r| r.short_name == base && r.kind != RefKind::Tag)
            .map(|r| r.target.clone());
        Some(Self {
            base,
            base_tip,
            worktrees,
            branches,
        })
    }
}

/// Reads which linked worktrees are finished, against the default base, for
/// `input` ([`FinishedInput::of`] `state`). `None` without a linked worktree.
pub(super) fn submit_finished_scan(
    scheduler: &JobScheduler,
    state: &RepoState,
    input: &FinishedInput,
) -> Option<JobId> {
    if input.worktrees.is_empty() {
        return None;
    }
    let (worktrees, refs) = (state.worktrees.clone()?, state.refs.clone()?);
    let base = input.base.clone();
    Some(scheduler.submit(JobSpec::read(
        &state.key,
        FINISHED_SCAN_JOB_LABEL,
        move |ctx| {
            let (backend, repo, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
            let merged = backend.merged_branches(repo, &base, cancel)?;
            // Branches squashed or rebased into the base count too.
            let tips: Vec<String> = worktrees
                .iter()
                .filter(|wt| !wt.is_main && wt.prunable.is_none())
                .filter_map(|wt| wt.branch.clone())
                .filter(|b| !merged.contains(b))
                .collect();
            let squashed: Vec<String> = if tips.is_empty() {
                Vec::new()
            } else {
                let content = backend.merged_by_content(
                    repo,
                    std::slice::from_ref(&base),
                    &tips,
                    CONTENT_MERGE_LIMIT,
                    cancel,
                )?;
                tips.into_iter()
                    .zip(content)
                    .filter(|(_, c)| c.missing == 0)
                    .map(|(tip, _)| tip)
                    .collect()
            };
            let line = backend.first_parent_line(repo, &base, FIRST_PARENT_LIMIT, cancel)?;
            let into = MergedInto {
                base: &base,
                merged: &merged,
                squashed: &squashed,
                line: &line,
            };
            Ok(JobOutput::Finished(finished_worktrees(
                &worktrees, &refs, &into,
            )))
        },
    )))
}

impl RepoState {
    /// Why the worktree at `path` is finished, once the background read
    /// answered; `None` for a live one.
    pub fn finished_worktree(&self, path: &Path) -> Option<&FinishedWorktree> {
        let same = |a: &Path, b: &Path| a.components().eq(b.components());
        self.finished.iter().find(|f| same(&f.path, path))
    }

    /// Takes a finished read; whether the list changed.
    pub(super) fn set_finished(&mut self, list: &[FinishedWorktree]) -> bool {
        if self.finished == list {
            return false;
        }
        self.finished = list.to_vec();
        true
    }
}
