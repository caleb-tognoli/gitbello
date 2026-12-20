//! A run of commit groups (ARCHITECTURE §3.10): the groups committed one
//! after another in chip order, each commit's tree the run's start plus
//! groups 1 to k. What is planned before the first commit lives here; the
//! job is `runtime/commit_groups.rs`.

use std::collections::HashMap;
use std::path::PathBuf;

use super::GroupId;
use crate::backend::IndexWrite;
use crate::changes::{commit_message, lines_patch, CommitPlan, IndexEntry, Selection};
use crate::diff::{DiffTarget, FileDiff};
use crate::git::GitError;
use crate::repo::RepoStatus;

/// What a run's job did: the groups that landed with their commits, in
/// order, and the group it stopped at with why (a hook's rejection, stale
/// lines, HEAD moved, cancelled).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// HEAD when the run started (`None`: an unborn branch).
    pub start: Option<String>,
    pub landed: Vec<(GroupId, String)>,
    pub stopped: Option<(GroupId, GitError)>,
    /// One group committed alone ("Commit this group only").
    pub only: bool,
    /// The groups the job set out to commit.
    pub steps: usize,
}

/// Why the groups cannot be committed as a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunBlock {
    /// No group holds anything to commit.
    Nothing,
    /// Group `id` holds changes but has no summary.
    NoMessage(GroupId),
}

/// One commit of a run, planned: the group, its message and what its
/// commit's tree takes (groups 1 to k together).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunStep {
    pub id: GroupId,
    pub message: String,
    pub plan: CommitPlan,
}

impl Selection {
    /// The groups a run commits, in chip order: those holding something
    /// (empty groups are skipped and stay).
    pub fn run_groups(&self, status: &RepoStatus) -> Vec<GroupId> {
        self.groups
            .iter()
            .filter(|g| self.group_plan(g.id, status).is_some_and(|p| !p.is_empty()))
            .map(|g| g.id)
            .collect()
    }

    /// Why the groups cannot be committed as a run, or `None`. `selected`
    /// is the selected group's message as typed (the commit box's), which
    /// stands for the one it holds.
    pub fn run_block(&self, status: &RepoStatus, selected: Option<&str>) -> Option<RunBlock> {
        let ids = self.run_groups(status);
        if ids.is_empty() {
            return Some(RunBlock::Nothing);
        }
        ids.into_iter()
            .find(|&id| self.group_message(id, selected).is_none())
            .map(RunBlock::NoMessage)
    }

    /// Group `id`'s commit message: `selected` for the selected group when
    /// given, else its summary and body; `None` without a summary.
    pub(crate) fn group_message(&self, id: GroupId, selected: Option<&str>) -> Option<String> {
        if id == self.selected_group().id {
            if let Some(message) = selected {
                return (!message.trim().is_empty()).then(|| message.to_owned());
            }
        }
        let group = self.groups.iter().find(|g| g.id == id)?;
        commit_message(&group.summary, &group.body)
    }

    /// The run's commits in order, each with its cumulative plan: groups 1
    /// to k of the chips, against the HEAD the keys anchor to. `None` when
    /// the run is blocked ([`Self::run_block`]).
    pub fn run_steps(&self, status: &RepoStatus, selected: Option<&str>) -> Option<Vec<RunStep>> {
        if self.run_block(status, selected).is_some() {
            return None;
        }
        let ids = self.run_groups(status);
        Some(
            ids.into_iter()
                .map(|id| {
                    let count = self.group_index(id).map_or(0, |i| i + 1);
                    RunStep {
                        id,
                        message: self.group_message(id, selected).unwrap_or_default(),
                        plan: self.groups_plan(count, status),
                    }
                })
                .collect(),
        )
    }

    /// Group `id` committed alone, as a one-step run. `None` when it holds
    /// nothing or has no message.
    pub fn only_step(
        &self,
        id: GroupId,
        status: &RepoStatus,
        selected: Option<&str>,
    ) -> Option<RunStep> {
        let plan = self.group_plan(id, status).filter(|p| !p.is_empty())?;
        Some(RunStep {
            id,
            message: self.group_message(id, selected)?,
            plan,
        })
    }
}

/// What a run reads before its first commit: the files its plans take
/// whole and the diffs its line picks are cut from (both of the last step,
/// which holds every earlier one's).
pub fn run_inputs(steps: &[RunStep]) -> (Vec<PathBuf>, Vec<DiffTarget>) {
    let mut whole = Vec::new();
    let mut targets: Vec<DiffTarget> = Vec::new();
    for step in steps {
        whole.extend(step.plan.whole.iter().cloned());
        for (target, _) in &step.plan.lines {
            if !targets.iter().any(|t| t.path == target.path) {
                targets.push(target.clone());
            }
        }
    }
    whole.sort();
    whole.dedup();
    (whole, targets)
}

/// The run's index writes, one per step, all from one snapshot: `files`
/// (the whole files hashed before the first commit, by path) and `diffs`
/// (read before it too). Each starts from `base` (the start's tree, or
/// `--empty`). `Err` names the first step whose lines no longer cut from
/// their file's diff (stale) and that file, before anything is committed.
pub fn run_writes(
    steps: &[RunStep],
    base: &str,
    files: &HashMap<PathBuf, IndexEntry>,
    diffs: &HashMap<PathBuf, FileDiff>,
) -> Result<Vec<IndexWrite>, (GroupId, PathBuf)> {
    steps
        .iter()
        .map(|step| {
            let plan = &step.plan;
            let mut staged: Vec<IndexEntry> = plan
                .whole
                .iter()
                .filter_map(|path| files.get(path).cloned())
                .collect();
            staged.extend(plan.staged.iter().cloned());
            let mut patches = Vec::with_capacity(plan.lines.len());
            for (target, keys) in &plan.lines {
                let stale = || (step.id, target.path.clone());
                let diff = diffs.get(&target.path).ok_or_else(stale)?;
                let git_path = target.path.to_string_lossy().replace('\\', "/");
                patches.push(lines_patch(diff, &git_path, keys).ok_or_else(stale)?);
            }
            Ok(IndexWrite {
                base: Some(base.to_owned()),
                staged,
                patches,
                paths: plan.paths(),
                ..IndexWrite::default()
            })
        })
        .collect()
}
