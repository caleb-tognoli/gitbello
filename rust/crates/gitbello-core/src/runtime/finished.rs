//! Which linked worktrees' work is finished (their branch merged, squashed
//! or gone on the remote): the chips' quiet marker and the worktree list's
//! "N merged" (UX.md Worktree strip). Read again in the background whenever
//! the refs or the worktree list change, never on a status refresh.

use std::path::Path;

use super::RepoState;
use crate::backend::CONTENT_MERGE_LIMIT;
use crate::jobs::{JobOutput, JobScheduler, JobSpec};
use crate::worktrees::{finished_worktrees, FinishedWorktree, MergedInto};

pub const FINISHED_SCAN_JOB_LABEL: &str = "find finished worktrees";

/// How far back the base's own line is read: a branch made from an older
/// commit than this, with nothing of its own, would count as merged.
pub(super) const FIRST_PARENT_LIMIT: usize = 2000;

/// Reads which linked worktrees are finished, against the default base,
/// from the worktrees and refs the state holds. With no linked worktree
/// (or no base yet) the list is simply empty.
pub(super) fn submit_finished_scan(scheduler: &JobScheduler, state: &mut RepoState) {
    let (Some(worktrees), Some(refs), Some(base)) = (
        state.worktrees.clone(),
        state.refs.clone(),
        state.default_base(),
    ) else {
        return;
    };
    if !worktrees
        .iter()
        .any(|wt| !wt.is_main && wt.prunable.is_none())
    {
        state.finished.clear();
        return;
    }
    scheduler.submit(JobSpec::read(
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
    ));
}

impl RepoState {
    /// Why the worktree at `path` is finished, once the background read
    /// answered; `None` for a live one.
    pub fn finished_worktree(&self, path: &Path) -> Option<&FinishedWorktree> {
        let same = |a: &Path, b: &Path| a.components().eq(b.components());
        self.finished.iter().find(|f| same(&f.path, path))
    }

    /// Takes a finished read; whether the list changed.
    pub(super) fn set_finished(&mut self, list: Vec<FinishedWorktree>) -> bool {
        if self.finished == list {
            return false;
        }
        self.finished = list;
        true
    }
}
