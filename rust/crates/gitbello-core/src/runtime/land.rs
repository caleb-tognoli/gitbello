//! Landing a worktree (docs/UX.md, Land): one job merges the branch of a
//! linked worktree into another local branch, then deletes the folder, the
//! branch and its pushed copy as picked, with one undo for all but the
//! folder.
//!
//! The merge runs in the worktree that has the target checked out; when
//! none has, the landing worktree switches to it first. A conflict or a
//! squash stops there: nothing is deleted, and the undo strip offers the
//! branch once the merge is committed ([`Runtime::merged_branch`]).

use super::cleanup::{is_default, restore_cleanup, run_cleanup, CleanupPlan};
use super::fast_forward::checked_out_in;
use super::merged_branch::MergeRun;
use super::*;
use crate::backend::ProgressSink;
use crate::oplog::RefUpdate;
use crate::ops::is_shared_branch_name;
use crate::stack::Parent;
use crate::worktrees::{CleanupReason, FinishedWorktree};

pub const LAND_JOB_LABEL: &str = "land";
pub const UNDO_LAND_JOB_LABEL: &str = "undo land";

/// Lands remembered for undo, per repository.
pub const MAX_LAND_UNDO: usize = 20;
/// Lands whose result is kept for their toast.
const RESULTS_KEPT: usize = 10;

/// Why a worktree can't be landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandBlock {
    /// Not a linked worktree of the repository, or not read yet.
    NotLinked,
    /// Its folder is gone.
    Missing,
    /// No branch checked out.
    Detached,
    /// An operation is in progress there.
    Operation,
    /// The default branch has its work already.
    Merged,
    /// There is no other local branch.
    NoTarget,
}

impl LandBlock {
    pub fn id(self) -> &'static str {
        match self {
            Self::NotLinked => "not_linked",
            Self::Missing => "missing",
            Self::Detached => "detached",
            Self::Operation => "operation",
            Self::Merged => "merged",
            Self::NoTarget => "no_target",
        }
    }
}

/// What the Land form starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandInfo {
    pub worktree: PathBuf,
    pub branch: String,
    /// Where it lands unless picked otherwise: the branch below it in its
    /// stack, else the default branch.
    pub target: String,
    /// Its pushed copy, when that is its own (not `origin/main`).
    pub remote: Option<RemoteBranch>,
    /// Branches stacked right on it.
    pub stacked: usize,
    /// Files not committed there, as last read.
    pub changed: usize,
    pub locked: bool,
}

/// One land ([`Runtime::land`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandSpec {
    /// The linked worktree whose branch lands.
    pub worktree: PathBuf,
    /// The local branch it lands on.
    pub target: String,
    pub mode: MergeMode,
    /// The merge commit's message (git's when `None`).
    pub message: Option<String>,
    /// Shelve the local changes where the merge runs first, and restore
    /// them after it (a conflict keeps the shelf).
    pub shelve: bool,
    /// Then delete the folder, its changes on a shelf.
    pub folder: bool,
    /// Then delete the branch (only with its folder: git deletes no branch
    /// that is checked out).
    pub branch: bool,
    /// Then delete its pushed copy.
    pub remote: bool,
}

/// Where a land stopped before deleting anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandStop {
    Conflict,
    /// The squashed changes are staged, to be committed.
    Squash,
}

impl LandStop {
    pub fn id(self) -> &'static str {
        match self {
            Self::Conflict => "conflict",
            Self::Squash => "squash",
        }
    }
}

/// What a land did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    pub branch: String,
    pub target: String,
    /// The worktree the merge ran in.
    pub site: PathBuf,
    pub mode: MergeMode,
    /// The target's commit before the merge.
    pub before: String,
    pub stopped: Option<LandStop>,
    /// What went after the merge, and what stayed with why.
    pub cleaned: CleanedUp,
    pub undo: Option<LandUndo>,
}

/// What [`Runtime::undo_land`] takes back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandUndo {
    pub branch: String,
    pub target: String,
    /// The target's commits before and after the merge.
    pub before: String,
    pub after: String,
    /// The landing worktree, when it switched to the target and stayed.
    pub switched: Option<PathBuf>,
    pub cleanup: CleanupUndo,
}

/// The land records of one repository.
#[derive(Default)]
pub(super) struct LandState {
    pub(super) undo: Vec<LandUndo>,
    results: Vec<(JobId, Landed)>,
}

/// A land that stopped in a worktree: what its next commit brings in.
#[derive(Debug, Clone)]
pub(super) struct LandRun {
    pub into: String,
    pub run: MergeRun,
}

/// A [`LandSpec`] with what the state knows of its parts.
struct LandPlan {
    spec: LandSpec,
    branch: String,
    /// What git calls the branch in conflict markers.
    shown: String,
    message: String,
    upstream: Option<RemoteBranch>,
    /// The pushed copy to delete, at the commit last fetched.
    remote: Option<(RemoteBranch, String)>,
    locked: bool,
}

fn full(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

fn refused(kind: GitErrorKind, why: String) -> GitError {
    GitError::new(LAND_JOB_LABEL, kind, format!("error: {why}"))
}

impl RepoState {
    /// What landing the linked worktree at `path` starts from, or why it
    /// can't be landed.
    pub fn land_info(&self, path: &Path) -> Result<LandInfo, LandBlock> {
        let wanted = normalize(path);
        let wt = self
            .worktrees()
            .unwrap_or_default()
            .iter()
            .find(|w| normalize(&w.path) == wanted && !w.is_main && !w.bare)
            .ok_or(LandBlock::NotLinked)?;
        if wt.prunable.is_some() {
            return Err(LandBlock::Missing);
        }
        let here = self.toplevel().is_some_and(|t| normalize(t) == wanted);
        let badge = if here {
            Some(self.badge())
        } else {
            self.worktree_badge(&wt.path).cloned()
        };
        if badge.as_ref().is_some_and(|b| b.operation.is_some()) {
            return Err(LandBlock::Operation);
        }
        let branch = wt.branch_name().ok_or(LandBlock::Detached)?;
        let merged = |f: &FinishedWorktree| f.reason != CleanupReason::UpstreamGone;
        if self.finished_worktree(&wt.path).is_some_and(merged) {
            return Err(LandBlock::Merged);
        }
        let member = self.stacks().and_then(|s| s.member(branch));
        let target = self
            .land_target(branch, member.map(|m| &m.parent))
            .ok_or(LandBlock::NoTarget)?;
        Ok(LandInfo {
            worktree: wt.path.clone(),
            branch: branch.to_owned(),
            target,
            remote: self.own_remote_branch(branch),
            stacked: member.map_or(0, |m| m.children.len()),
            changed: badge.map_or(0, |b| b.changed),
            locked: wt.locked.is_some(),
        })
    }

    /// The branch below `branch` in its stack, else its stack's base, the
    /// default branch or any other local branch.
    fn land_target(&self, branch: &str, parent: Option<&Parent>) -> Option<String> {
        let below = match parent {
            Some(Parent::Branch(name)) => Some(name.clone()),
            Some(_) => self
                .stacks()
                .and_then(|s| s.stack_of(branch))
                .map(|s| s.base.clone()),
            None => None,
        };
        let usable = |name: &String| name != branch && self.branch(name).is_some();
        below
            .filter(usable)
            .or_else(|| self.local_default().filter(usable))
            .or_else(|| {
                let refs = self.refs()?.iter();
                let mut names = refs
                    .filter(|r| r.kind == RefKind::Branch)
                    .map(|r| r.short_name.clone());
                names.find(usable)
            })
    }

    /// `branch`'s upstream while it is the branch's own: not one others
    /// build on or push to, as for a branch made from `origin/main`.
    fn own_remote_branch(&self, branch: &str) -> Option<RemoteBranch> {
        let refs = self.refs()?;
        let remote = self.live_upstream(branch)?;
        let tracking = remote.tracking_ref();
        let others = refs.iter().any(|r| {
            r.kind == RefKind::Branch
                && r.short_name != branch
                && r.upstream.as_deref() == Some(tracking.as_str())
        });
        let shared = is_shared_branch_name(&remote.branch) || is_default(&remote, refs);
        (!others && !shared).then_some(remote)
    }

    /// What land `job` did, once it finished.
    pub fn landed(&self, job: JobId) -> Option<&Landed> {
        let mut results = self.land.results.iter();
        results.find(|(id, _)| *id == job).map(|(_, done)| done)
    }
}

impl Runtime {
    /// Works out what landing the worktree at `worktree` on local branch
    /// `target` would do, like [`Runtime::load_merge_preview`] (the same
    /// event and [`RepoState::merge_preview`]; its `target` is the landing
    /// branch, its `into` the branch landed on). The overlap is with the
    /// files not committed where the merge would run; when no worktree has
    /// the target, the landing one switches, and all of its files count.
    pub fn load_land_preview(
        &mut self,
        key: &Path,
        worktree: &Path,
        target: &str,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let info = state.land_info(worktree).ok()?;
        let (branch, into) = (full(&info.branch), full(target));
        let target = target.to_owned();
        state.merge_preview = None;
        state.merge_preview_requested = Some((branch.clone(), target.clone()));
        let job = JobSpec::read(key, MERGE_PREVIEW_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let mut preview =
                backend.merge_preview(&toplevel, &branch, &into, Some(&target), cancel)?;
            preview.into = target;
            if !preview.up_to_date {
                let worktrees = backend.worktrees(&toplevel, cancel)?;
                let site = checked_out_in(&worktrees, &into);
                let folder = site.map_or(&info.worktree, |w| &w.path);
                let touched = |path: &PathBuf| site.is_none() || preview.files.contains(path);
                let status = backend.status(folder, cancel)?;
                let overlap = status
                    .changes
                    .iter()
                    .filter(|c| c.state != FileState::Ignored && touched(&c.path))
                    .map(|c| c.path.clone())
                    .collect();
                preview.overlap = overlap;
            }
            Ok(JobOutput::MergePreview(Box::new(preview)))
        });
        Some(self.scheduler.submit(job))
    }

    /// Lands a worktree as `spec` says; [`RepoState::landed`] has the
    /// result, also of one that stopped at a conflict or a squash. A part
    /// that can't be deleted stays, and the merge with it. Run it from
    /// another worktree than one whose folder goes. `None` while it can't
    /// be landed, or unsaved edits are in a worktree it writes to. Label
    /// [`LAND_JOB_LABEL`].
    pub fn land(&self, key: &Path, spec: LandSpec) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let info = state.land_info(&spec.worktree).ok()?;
        if spec.target == info.branch || state.branch(&spec.target).is_none() {
            return None;
        }
        let gone = normalize(&info.worktree);
        if spec.folder && normalize(&toplevel) == gone {
            return None;
        }
        let site = checked_out_in(state.worktrees()?, &full(&spec.target))
            .map_or_else(|| info.worktree.clone(), |w| w.path.clone());
        let mut written = vec![site];
        if spec.folder {
            written.push(info.worktree.clone());
        }
        self.clear_of_unsaved(key, &WriteReach::Worktrees(written))?;
        let name = full(&info.branch);
        let remote = info.remote.filter(|_| spec.remote).and_then(|r| {
            let tracking = r.tracking_ref();
            let found = state.refs()?.iter().find(|x| x.name == tracking)?;
            Some((r, found.commit().to_owned()))
        });
        let upstream = state
            .upstream_of(&info.branch)
            .map(|(remote, branch)| RemoteBranch { remote, branch });
        let message = spec
            .message
            .clone()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| merge::default_merge_message(&name, Some(&spec.target)));
        let going = if spec.folder {
            vec![info.worktree.clone()]
        } else {
            Vec::new()
        };
        let plan = LandPlan {
            shown: state.unique_short_name(&name).unwrap_or(name),
            branch: info.branch,
            message,
            upstream,
            remote,
            locked: info.locked,
            spec,
        };
        let removals = self.removals();
        let job = JobSpec::write(key, LAND_JOB_LABEL, RefreshSet::all(), move |ctx| {
            ctx.about(Object::one(ObjectKind::Branch, plan.branch.as_str()));
            let progress = || -> ProgressSink { Box::new(ctx.progress_sink()) };
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            land_job(
                backend,
                ctx.repo(),
                &toplevel,
                &plan,
                &removals,
                &progress,
                cancel,
            )
            .map(|done| JobOutput::Landed(Box::new(done)))
        });
        Some(self.submit_releasing(going, job))
    }

    /// Takes back the newest land: the target goes back to its commit from
    /// before (refused once it moved or was pushed), then the branch, its
    /// upstream and its pushed copy come back. The folder does not. Label
    /// [`UNDO_LAND_JOB_LABEL`].
    pub fn undo_land(&self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let undo = self.repos.get(key)?.land.undo.last()?.clone();
        self.clear_of_unsaved(key, &WriteReach::Branches(vec![undo.target.clone()]))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_LAND_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, undo.branch.as_str()));
                let progress = || -> ProgressSink { Box::new(ctx.progress_sink()) };
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                undo_land_job(backend, &toplevel, &undo, &progress, cancel)?;
                Ok(JobOutput::LandUndone(Box::new(undo)))
            },
        )))
    }

    /// Keeps the lands' results and undo entries, and what a stopped one
    /// leaves to commit.
    pub(super) fn apply_land_event(&mut self, job: JobId, kind: &EventKind, repo: &Path) {
        let EventKind::Finished(Ok(output)) = kind else {
            return;
        };
        let Some(state) = self.repos.get_mut(repo) else {
            return;
        };
        match output {
            JobOutput::Landed(done) => {
                let results = &mut state.land.results;
                results.push((job, done.as_ref().clone()));
                results.drain(..results.len().saturating_sub(RESULTS_KEPT));
                if let Some(undo) = &done.undo {
                    let kept = &mut state.land.undo;
                    kept.push(undo.clone());
                    kept.drain(..kept.len().saturating_sub(MAX_LAND_UNDO));
                    state.undo_pushed(UndoKind::Land, job);
                }
                if done.stopped.is_some() {
                    let run = LandRun {
                        into: done.target.clone(),
                        run: MergeRun {
                            branch: done.branch.clone(),
                            mode: done.mode,
                            head_before: done.before.clone(),
                        },
                    };
                    self.land_runs.insert(normalize(&done.site), run);
                }
            }
            JobOutput::LandUndone(undone) if state.land.undo.last() == Some(undone.as_ref()) => {
                state.land.undo.pop();
                state.undo_popped(UndoKind::Land);
            }
            _ => {}
        }
    }
}

/// The work of [`Runtime::land`].
fn land_job(
    backend: &dyn GitBackend,
    repo: &Path,
    toplevel: &Path,
    plan: &LandPlan,
    removals: &Removals,
    progress: &dyn Fn() -> ProgressSink,
    cancel: &CancelToken,
) -> Result<Landed, GitError> {
    let LandPlan { spec, branch, .. } = plan;
    let commit_of = |name: &str| -> Result<String, GitError> {
        backend
            .resolve(toplevel, &full(name), cancel)?
            .ok_or_else(|| refused(GitErrorKind::Other, format!("branch '{name}' not found")))
    };
    let tip = commit_of(branch)?;
    let before = commit_of(&spec.target)?;
    let worktrees = backend.worktrees(repo, cancel)?;
    let landing = normalize(&spec.worktree);
    let on_branch = worktrees
        .iter()
        .any(|w| normalize(&w.path) == landing && w.branch_name() == Some(branch.as_str()));
    if !on_branch {
        let why = format!("{} is not on '{branch}' any more", spec.worktree.display());
        return Err(refused(GitErrorKind::Stale, why));
    }
    let holder = checked_out_in(&worktrees, &full(&spec.target)).map(|w| w.path.clone());
    let switches = holder.is_none();
    let site = holder.unwrap_or_else(|| spec.worktree.clone());
    let mut busy = vec![&site];
    if !switches {
        busy.push(&spec.worktree);
    }
    for path in busy {
        if backend.operation_details(path, cancel)?.is_some() {
            let why = format!("an operation is in progress in {}", path.display());
            return Err(refused(GitErrorKind::Other, why));
        }
    }

    let shelf = if spec.shelve {
        let on = if switches { branch } else { &spec.target };
        let message = shelf_message(on, &format!("Left when merging {branch}"), true);
        backend.stash_push(&site, &message, cancel)?
    } else {
        None
    };
    // Putting things back must not be cut short by a cancel.
    let finish = CancelToken::new();
    let unshelve = || match &shelf {
        Some(oid) => backend.restore_shelf(&site, oid, &finish),
        None => Ok(()),
    };
    let switch = |to: &str, cancel: &CancelToken| {
        let to = RefOp::Checkout(CheckoutTarget::Branch(to.to_owned()));
        backend.ref_op(&site, &to, cancel)
    };
    if switches {
        if let Err(err) = switch(&spec.target, cancel) {
            unshelve()?;
            return Err(err);
        }
    }
    let mut done = Landed {
        branch: branch.clone(),
        target: spec.target.clone(),
        site: site.clone(),
        mode: spec.mode,
        before: before.clone(),
        stopped: None,
        cleaned: CleanedUp::default(),
        undo: None,
    };
    match backend.merge(&site, &plan.shown, spec.mode, Some(&plan.message), cancel) {
        Ok(()) => {}
        // The shelf is kept until the merge is finished.
        Err(err) if err.kind == GitErrorKind::Conflict => {
            done.stopped = Some(LandStop::Conflict);
            return Ok(done);
        }
        Err(err) => {
            if switches {
                switch(branch, &finish)?;
            }
            unshelve()?;
            return Err(err);
        }
    }
    let unshelved = unshelve();
    if spec.mode == MergeMode::Squash {
        unshelved?;
        done.stopped = Some(LandStop::Squash);
        return Ok(done);
    }
    let after = backend.resolve(toplevel, &full(&spec.target), &finish)?;
    let folder = spec.worktree.file_name().map_or_else(
        || spec.worktree.to_string_lossy(),
        |name| name.to_string_lossy(),
    );
    match unshelved {
        // Changes that did not go back stay on their shelf, and nothing is
        // deleted.
        Err(err) => done.cleaned.failed.push((folder.into_owned(), err)),
        Ok(()) => {
            let parts = parts_to_delete(plan, tip);
            let cleaned = if parts.is_empty() {
                Ok(CleanedUp::default())
            } else {
                run_cleanup(backend, repo, toplevel, &parts, removals, progress, cancel)
            };
            match cleaned {
                Ok(cleaned) => done.cleaned = cleaned,
                Err(err) => done.cleaned.failed.push((folder.into_owned(), err)),
            }
        }
    }
    let folder_went = !done.cleaned.folders.is_empty();
    done.undo = after.filter(|a| *a != before).map(|after| LandUndo {
        branch: branch.clone(),
        target: spec.target.clone(),
        before,
        after,
        switched: (switches && !folder_went).then(|| site.clone()),
        cleanup: done.cleaned.undo.clone(),
    });
    Ok(done)
}

/// What goes once `plan`'s branch, at `tip`, is merged. The folder's
/// changes always go on a shelf, and git refuses what came since.
fn parts_to_delete(plan: &LandPlan, tip: String) -> CleanupPlan {
    let LandPlan { spec, branch, .. } = plan;
    let mut parts = CleanupPlan::default();
    if spec.folder {
        let removal = WorktreeRemoval {
            path: spec.worktree.clone(),
            force: plan.locked,
            shelve: true,
        };
        parts.folders.push((removal, Some(branch.clone())));
        if spec.branch {
            parts.branches.push(CleanedBranch {
                name: branch.clone(),
                oid: tip,
                upstream: plan.upstream.clone(),
            });
        }
    }
    if let Some((remote, oid)) = &plan.remote {
        parts
            .remotes
            .push((remote.clone(), oid.clone(), Some(branch.clone())));
    }
    parts
}

/// The work of [`Runtime::undo_land`]. The target goes first: when that is
/// refused nothing changed. What is back already is left, so an undo that
/// failed halfway can run again.
fn undo_land_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    undo: &LandUndo,
    progress: &dyn Fn() -> ProgressSink,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let stale = |why: String| {
        GitError::new(
            UNDO_LAND_JOB_LABEL,
            GitErrorKind::Stale,
            format!("error: {why}"),
        )
    };
    let target = full(&undo.target);
    let refs = backend.refs(toplevel, cancel)?;
    let found = refs.iter().find(|r| r.name == target);
    let now = found.map(|r| r.commit().to_owned());
    let site =
        checked_out_in(&backend.worktrees(toplevel, cancel)?, &target).map(|w| w.path.clone());
    if now.as_deref() != Some(undo.before.as_str()) {
        if now.as_deref() != Some(undo.after.as_str()) {
            return Err(stale(format!("'{}' moved since", undo.target)));
        }
        let upstream = found.and_then(|r| r.upstream.as_deref());
        if let Some(pushed) = refs.iter().find(|r| Some(r.name.as_str()) == upstream) {
            if backend.is_ancestor(toplevel, &undo.after, pushed.commit(), cancel)? {
                return Err(stale(format!("'{}' was pushed since", undo.target)));
            }
        }
        match &site {
            Some(path) => backend.reset_keep(path, &undo.before, cancel)?,
            None => {
                let back = RefUpdate::Set {
                    name: target,
                    to: undo.before.clone(),
                    from: Some(undo.after.clone()),
                };
                backend.update_refs(toplevel, &[back], "gitbello: undo land", cancel)?;
            }
        }
    }
    restore_cleanup(backend, toplevel, &undo.cleanup, progress, cancel)?;
    // The landing worktree switched to the target: back to its branch.
    if let Some(path) = undo.switched.as_ref().filter(|p| site.as_ref() == Some(p)) {
        let back = RefOp::Checkout(CheckoutTarget::Branch(undo.branch.clone()));
        backend.ref_op(path, &back, cancel)?;
    }
    Ok(())
}
