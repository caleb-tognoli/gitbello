//! Pushing local branches by name, checked out or not (UX.md Sync): a
//! branch's menu Push, Repository → Push ▸ and Create pull request's push
//! first. A branch ahead of its upstream is pushed to it, one without an
//! upstream (or whose remote branch is gone) is published to the default
//! remote under its own name; behind, diverged and up-to-date branches are
//! left out with why. Never a force push. One `git push --atomic` per
//! remote, as Push stack does (the plan and result are its types).

use std::path::Path;

use super::*;
use crate::backend::ProgressSink;
use crate::stack::{
    PushAction, PushSkipReason, StackPushItem, StackPushPlan, StackPushResult, StackPushSkip,
};

pub const PUSH_BRANCHES_JOB_LABEL: &str = "push branches";

/// Pushes remembered, per repository.
const MAX_BRANCH_PUSHES: usize = 20;

/// A local branch with commits its upstream lacks and none it lacks, as the
/// refs last read show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushCandidate {
    pub branch: String,
    /// `origin/main`.
    pub upstream: String,
    /// Commits to push.
    pub ahead: u32,
}

/// The local branches in `refs` only ahead of an upstream that still
/// exists, A–Z: Repository → Push ▸'s rows. Branches without an upstream
/// are not listed (publishing is asked for one branch at a time).
pub fn push_candidates(refs: &[Ref]) -> Vec<PushCandidate> {
    let mut found: Vec<PushCandidate> = refs
        .iter()
        .filter(|r| r.kind == RefKind::Branch)
        .filter(|r| r.tracking.ahead > 0 && r.tracking.behind == 0 && !r.tracking.gone)
        .filter_map(|r| {
            let upstream_ref = r.upstream.as_deref()?;
            let upstream = refs.iter().find(|u| u.name == upstream_ref)?;
            Some(PushCandidate {
                branch: r.short_name.clone(),
                upstream: upstream.short_name.clone(),
                ahead: r.tracking.ahead,
            })
        })
        .collect();
    found.sort_by(|a, b| a.branch.cmp(&b.branch));
    found
}

/// `(remote, branch on the remote)` of `upstream` (`refs/remotes/team/x/y`),
/// the longest matching remote winning (`team/x` over `team`).
fn split_tracking(upstream: &str, remotes: &[String]) -> Option<(String, String)> {
    let short = upstream.strip_prefix("refs/remotes/")?;
    let remote = remotes
        .iter()
        .filter(|r| short.len() > r.len() + 1)
        .filter(|r| short.starts_with(r.as_str()) && short[r.len()..].starts_with('/'))
        .max_by_key(|r| r.len())?;
    Some((remote.clone(), short[remote.len() + 1..].to_owned()))
}

/// What pushing local branches `names` would do, in the order given: each
/// one pushed to its upstream, published to `default_remote`, or skipped
/// with why. A name that is not a local branch is left out.
pub fn plan_branch_push(
    refs: &[Ref],
    remotes: &[String],
    default_remote: Option<&str>,
    names: &[String],
) -> StackPushPlan {
    let mut plan = StackPushPlan {
        branch: names.first().cloned().unwrap_or_default(),
        ..StackPushPlan::default()
    };
    for name in names {
        let Some(local) = refs
            .iter()
            .find(|r| r.kind == RefKind::Branch && r.short_name == *name)
        else {
            continue;
        };
        let skip = |plan: &mut StackPushPlan, reason: PushSkipReason| {
            plan.skipped.push(StackPushSkip {
                branch: name.clone(),
                reason,
            });
        };
        let Some(default_remote) = default_remote.filter(|_| !remotes.is_empty()) else {
            skip(&mut plan, PushSkipReason::NoRemote);
            continue;
        };
        let upstream = local
            .upstream
            .as_deref()
            .filter(|_| !local.tracking.gone)
            .filter(|u| refs.iter().any(|r| r.name == *u))
            .and_then(|u| split_tracking(u, remotes));
        let Some((remote, remote_branch)) = upstream else {
            plan.items.push(StackPushItem {
                branch: name.clone(),
                remote: default_remote.to_owned(),
                remote_branch: name.clone(),
                action: PushAction::Publish,
                commits: 0,
            });
            continue;
        };
        let (ahead, behind) = (local.tracking.ahead, local.tracking.behind);
        match (ahead > 0, behind > 0) {
            (false, false) => skip(&mut plan, PushSkipReason::UpToDate),
            (false, true) => skip(&mut plan, PushSkipReason::Behind),
            (true, true) => skip(&mut plan, PushSkipReason::Diverged),
            (true, false) => plan.items.push(StackPushItem {
                branch: name.clone(),
                remote,
                remote_branch,
                action: PushAction::Push,
                commits: ahead,
            }),
        }
    }
    plan
}

#[derive(Debug, Default)]
pub(super) struct PushBranchesState {
    /// Finished pushes with their job, newest last.
    done: Vec<(JobId, StackPushResult)>,
}

impl RepoState {
    /// [`push_candidates`] as the refs last read show them.
    pub fn push_candidates(&self) -> Vec<PushCandidate> {
        self.refs
            .as_deref()
            .map(push_candidates)
            .unwrap_or_default()
    }

    /// [`plan_branch_push`] for `names` as the refs last read show them.
    pub fn branch_push_plan(&self, names: &[String]) -> StackPushPlan {
        let refs = self.refs.as_deref().unwrap_or(&[]);
        let default = self.default_remote();
        plan_branch_push(refs, self.remotes(), default.as_deref(), names)
    }

    /// What push job `job` did, once it finished.
    pub fn branches_pushed(&self, job: JobId) -> Option<&StackPushResult> {
        self.push_branches
            .done
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, r)| r)
    }
}

impl Runtime {
    /// Pushes local branches `names` ([`RepoState::branch_push_plan`]), all
    /// or nothing per remote; `None` when none of them has anything to push.
    /// A branch whose worktree is mid-operation (a rebase, a merge, …) is
    /// skipped. The result is [`RepoState::branches_pushed`]. Label
    /// [`PUSH_BRANCHES_JOB_LABEL`].
    pub fn push_branches(&self, key: &Path, names: &[String]) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let plan = state.branch_push_plan(names);
        if plan.items.is_empty() {
            return None;
        }
        let refresh = RefreshSet::EMPTY
            .with(RefreshKind::Refs)
            .with(RefreshKind::Status);
        Some(self.scheduler.submit(JobSpec::write(
            key,
            PUSH_BRANCHES_JOB_LABEL,
            refresh,
            move |ctx| {
                let names: Vec<&str> = plan.items.iter().map(|i| i.branch.as_str()).collect();
                ctx.about(Object::many(ObjectKind::Branch, &names));
                let progress = || -> ProgressSink { Box::new(ctx.progress_sink()) };
                push_branches_job(
                    ctx.backend(),
                    &toplevel,
                    plan,
                    &progress,
                    ctx.cancel_token(),
                )
                .map(|r| JobOutput::BranchesPushed(Box::new(r)))
            },
        )))
    }

    /// Keeps the pushes' results for their toasts.
    pub(super) fn apply_push_branches_event(state: &mut RepoState, job: JobId, kind: &EventKind) {
        if let EventKind::Finished(Ok(JobOutput::BranchesPushed(result))) = kind {
            let done = &mut state.push_branches.done;
            done.push((job, result.as_ref().clone()));
            let excess = done.len().saturating_sub(MAX_BRANCH_PUSHES);
            done.drain(..excess);
        }
    }
}

/// The work of [`Runtime::push_branches`]: branches whose worktree is in the
/// middle of an operation move to the skipped ones, then
/// [`push_stack_job`] pushes the rest.
pub fn push_branches_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    mut plan: StackPushPlan,
    progress: &dyn Fn() -> ProgressSink,
    cancel: &CancelToken,
) -> Result<StackPushResult, GitError> {
    let mut busy: Vec<(String, crate::repo::Operation)> = Vec::new();
    for wt in backend.worktrees(toplevel, cancel)? {
        if wt.bare || wt.prunable.is_some() {
            continue;
        }
        if let Some(details) = backend.operation_details(&wt.path, cancel)? {
            if let Some(name) = details
                .head_name
                .or_else(|| wt.branch_name().map(str::to_owned))
            {
                busy.push((name, details.kind));
            }
        }
    }
    plan.items.retain(|item| {
        let Some((_, op)) = busy.iter().find(|(name, _)| *name == item.branch) else {
            return true;
        };
        plan.skipped.push(StackPushSkip {
            branch: item.branch.clone(),
            reason: PushSkipReason::Operation(*op),
        });
        false
    });
    if plan.items.is_empty() {
        return Ok(StackPushResult {
            pushed: Vec::new(),
            skipped: plan.skipped,
        });
    }
    push_stack_job(backend, toplevel, &plan, progress, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Tracking;

    fn base(name: &str, short: &str, kind: RefKind) -> Ref {
        Ref {
            name: name.to_owned(),
            kind,
            short_name: short.to_owned(),
            target: "a".repeat(40),
            peeled: None,
            upstream: None,
            tracking: Tracking::default(),
            is_head: false,
            symref_target: None,
            worktree: None,
            committed_at: None,
            checked_out_at: None,
        }
    }

    fn branch(name: &str, upstream: Option<&str>, ahead: u32, behind: u32, gone: bool) -> Ref {
        Ref {
            upstream: upstream.map(str::to_owned),
            tracking: Tracking {
                ahead,
                behind,
                gone,
            },
            ..base(&format!("refs/heads/{name}"), name, RefKind::Branch)
        }
    }

    fn remote(full: &str, remote: &str) -> Ref {
        base(
            full,
            full.trim_start_matches("refs/remotes/"),
            RefKind::RemoteBranch {
                remote: remote.to_owned(),
            },
        )
    }

    #[test]
    fn plans_pushes_publishes_and_skips() {
        let refs = vec![
            branch("ahead", Some("refs/remotes/origin/ahead"), 2, 0, false),
            branch("behind", Some("refs/remotes/origin/behind"), 0, 3, false),
            branch("both", Some("refs/remotes/origin/both"), 1, 1, false),
            branch("same", Some("refs/remotes/origin/same"), 0, 0, false),
            branch("new", None, 0, 0, false),
            branch("gone", Some("refs/remotes/origin/gone"), 0, 0, true),
            branch("team", Some("refs/remotes/team/x/topic"), 1, 0, false),
            remote("refs/remotes/origin/ahead", "origin"),
            remote("refs/remotes/origin/behind", "origin"),
            remote("refs/remotes/origin/both", "origin"),
            remote("refs/remotes/origin/same", "origin"),
            remote("refs/remotes/team/x/topic", "team/x"),
        ];
        let remotes = vec!["origin".to_owned(), "team".to_owned(), "team/x".to_owned()];
        let names: Vec<String> = [
            "ahead", "behind", "both", "same", "new", "gone", "team", "missing",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let plan = plan_branch_push(&refs, &remotes, Some("origin"), &names);
        let items: Vec<(&str, &str, &str, &PushAction, u32)> = plan
            .items
            .iter()
            .map(|i| {
                (
                    i.branch.as_str(),
                    i.remote.as_str(),
                    i.remote_branch.as_str(),
                    &i.action,
                    i.commits,
                )
            })
            .collect();
        assert_eq!(
            items,
            vec![
                ("ahead", "origin", "ahead", &PushAction::Push, 2),
                ("new", "origin", "new", &PushAction::Publish, 0),
                ("gone", "origin", "gone", &PushAction::Publish, 0),
                ("team", "team/x", "topic", &PushAction::Push, 1),
            ]
        );
        let skipped: Vec<(&str, &str)> = plan
            .skipped
            .iter()
            .map(|s| (s.branch.as_str(), s.reason.id()))
            .collect();
        assert_eq!(
            skipped,
            vec![
                ("behind", "behind"),
                ("both", "diverged"),
                ("same", "up_to_date")
            ]
        );
        let none = plan_branch_push(&refs, &[], None, &names[..1]);
        assert_eq!(none.skipped[0].reason, PushSkipReason::NoRemote);
        let candidates: Vec<(String, String, u32)> = push_candidates(&refs)
            .into_iter()
            .map(|c| (c.branch, c.upstream, c.ahead))
            .collect();
        assert_eq!(
            candidates,
            vec![
                ("ahead".to_owned(), "origin/ahead".to_owned(), 2),
                ("team".to_owned(), "team/x/topic".to_owned(), 1),
            ]
        );
    }
}
