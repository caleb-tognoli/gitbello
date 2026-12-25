//! The branch a merge into the default branch just brought in, which the
//! undo strip offers to delete (UX.md Merge). A merge commit names it by its
//! second parent, whoever made it; a fast-forward or a squash commit leaves
//! no trace in git, so [`Runtime::merge`] remembers what it ran.

use std::path::Path;

use super::{normalize, RepoState, Runtime};
use crate::merge::MergeMode;
use crate::repo::RefKind;

/// What gitbello's last merge in a repository ran, for
/// [`Runtime::merged_branch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MergeRun {
    /// The local branch merged (`feature`).
    pub branch: String,
    pub mode: MergeMode,
    /// HEAD before the merge.
    pub head_before: String,
}

/// The branch a merge into the default branch just brought in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedBranch {
    /// The local branch (`feature`).
    pub branch: String,
    /// The branch it went into, checked out here (`main`).
    pub into: String,
    /// It was a fast-forward: HEAD is the branch's tip, with no commit of
    /// its own (the undo strip may have nothing to undo).
    pub fast_forward: bool,
}

impl RepoState {
    /// Remembers that a merge of `target` (a full ref name) is starting, if
    /// it is a local branch.
    pub(super) fn note_merge(&mut self, target: &str, mode: MergeMode) {
        self.merge_run = target.strip_prefix("refs/heads/").and_then(|branch| {
            let head = self.status.as_ref()?.oid.clone()?;
            Some(MergeRun {
                branch: branch.to_owned(),
                mode,
                head_before: head,
            })
        });
    }
}

impl Runtime {
    /// The local branch the merge that made HEAD brought into the default
    /// branch, while that merge is unpushed and nothing else was committed
    /// on top: a merge commit's second parent, or what gitbello's last merge
    /// fast-forwarded to or squashed. The merge of a land that stopped here
    /// counts into any branch. `None` when the current branch is not the
    /// default branch, during an operation, for the default branch itself
    /// and for a branch checked out in the main worktree.
    pub fn merged_branch(&self, key: &Path) -> Option<MergedBranch> {
        let state = self.repos.get(key)?;
        if state.operation.is_some() {
            return None;
        }
        let current = state.current_branch()?;
        let refs = state.refs()?;
        let default = crate::stack::default_base(
            refs,
            state.default_base().as_deref(),
            Some(self.default_branch()),
        )
        .local;
        let on_default = default.as_deref() == Some(current);
        let landing = normalize(state.toplevel().unwrap_or(key));
        let land = self.land_runs.get(&landing).filter(|l| l.into == current);
        if !on_default && land.is_none() {
            return None;
        }
        let head = state.status.as_ref()?.oid.as_deref()?;
        let tip = |name: &str| {
            refs.iter()
                .find(|r| r.kind == RefKind::Branch && r.short_name == name)
                .map(|r| r.target.as_str())
        };
        let run = land.map(|l| &l.run).or(state.merge_run.as_ref());
        let kept = |name: &str| name == current || default.as_deref() == Some(name);
        let (branch, fast_forward) = match state.undoable_commit() {
            Some(commit) if commit.is_merge() => {
                let second = commit.parents.get(1)?;
                let at = |name: &str| !kept(name) && tip(name) == Some(second.as_str());
                let branch = run
                    .map(|r| r.branch.as_str())
                    .filter(|b| at(b))
                    .or_else(|| {
                        refs.iter()
                            .filter(|r| r.kind == RefKind::Branch)
                            .map(|r| r.short_name.as_str())
                            .find(|name| on_default && at(name))
                    })?;
                (branch.to_owned(), false)
            }
            commit => {
                let run = run?;
                let squashed = run.mode == MergeMode::Squash
                    && commit.is_some_and(|c| c.parents.first() == Some(&run.head_before));
                let forwarded = matches!(run.mode, MergeMode::Default | MergeMode::FastForwardOnly)
                    && head != run.head_before
                    && tip(&run.branch) == Some(head)
                    && (commit.is_some() || state.is_outgoing(head));
                if !squashed && !forwarded {
                    return None;
                }
                (run.branch.clone(), forwarded)
            }
        };
        if kept(&branch) || tip(&branch).is_none() {
            return None;
        }
        let full = format!("refs/heads/{branch}");
        let in_main = state.worktrees().is_some_and(|wts| {
            wts.iter()
                .any(|w| w.is_main && w.branch.as_deref() == Some(full.as_str()))
        });
        (!in_main).then_some(MergedBranch {
            branch,
            into: current.to_owned(),
            fast_forward,
        })
    }
}
