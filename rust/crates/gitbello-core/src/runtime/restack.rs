//! Restack in the runtime (see [`crate::restack`]): the check, the apply
//! (conflict-free, or bottom up to the first conflicting branch, whose
//! rebase runs in a worktree), carrying on after that rebase's Continue or
//! Skip, ending at its Abort, and the all-or-nothing undo.
//!
//! A paused Restack lives in `<common dir>/gitbello/restack`
//! ([`RestackState`]), so whichever worktree finishes the rebase carries
//! on. Only gitbello's Continue / Skip carry on: a rebase ended any other
//! way leaves the state stale (no rebase in its worktree), and the next
//! Restack drops it; the branches above then read out of date.

use std::collections::HashMap;
// The files layer: the state file of a repository on an SSH host is on the host.
use crate::files;

use super::*;
use crate::oplog::RefUpdate;
use crate::restack::{
    plan_restack, BlockReason, LinkBefore, NewBase, PlanItem, RestackBlocker, RestackCheck,
    RestackConflict, RestackMove, RestackPaused, RestackPlan, RestackRow, RestackScope,
    RestackState, Restacked, RowState, SwitchedWorktree, STATE_FILE,
};
use crate::stack::{LinkEdit, Stacks};

pub const RESTACK_CHECK_JOB_LABEL: &str = "check restack";
pub const RESTACK_JOB_LABEL: &str = "restack";
/// Carries a paused Restack on after its rebase's Continue or Skip, or
/// ends it after Abort.
pub const CONTINUE_RESTACK_JOB_LABEL: &str = "continue restack";
pub const UNDO_RESTACK_JOB_LABEL: &str = "undo restack";
/// Reads the paused Restack of a repository, if any.
pub const READ_RESTACK_JOB_LABEL: &str = "read restack";

/// What the reflogs say moved the branches.
const REFLOG_MESSAGE: &str = "gitbello: restack";
const UNDO_REFLOG_MESSAGE: &str = "gitbello: undo restack";

/// Restacks remembered for undo, per worktree.
const MAX_RESTACKS: usize = 20;

/// The job labels after which a paused Restack may carry on or end.
const OPERATION_END_LABELS: [&str; 3] = [CONTINUE_JOB_LABEL, SKIP_JOB_LABEL, "abort"];

#[derive(Default)]
pub(super) struct RestackRepoState {
    check: Option<RestackCheck>,
    check_requested: Option<(String, RestackScope)>,
    /// Finished Restacks that Undo can put back, newest last.
    done: Vec<(JobId, Restacked)>,
    /// The paused Restack of this repository as last read.
    paused: Option<RestackPaused>,
    /// An operation ended here (Abort: `true`); the state is read before a
    /// carry-on starts.
    ended: Option<bool>,
}

impl RepoState {
    /// The last [`Runtime::load_restack_check`]'s result.
    pub fn restack_check(&self) -> Option<&RestackCheck> {
        self.restack.check.as_ref()
    }

    /// What Restack job `job` did, once it finished (the apply, or the
    /// carry-on that ended it), until it is undone.
    pub fn restacked(&self, job: JobId) -> Option<&Restacked> {
        self.restack
            .done
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, r)| r)
    }

    /// The newest Restack that finished here, with its job.
    pub fn last_restack(&self) -> Option<(JobId, &Restacked)> {
        self.restack.done.last().map(|(id, r)| (*id, r))
    }

    /// Whether Undo can put back what Restack job `job` did.
    pub fn can_undo_restack(&self, job: JobId) -> bool {
        self.restacked(job).is_some_and(Restacked::can_undo)
    }
}

impl Runtime {
    /// Checks what Restack would do for the stack `branch` is in (only
    /// `branch` with [`RestackScope::Branch`]); the result is
    /// [`RepoState::restack_check`]. Label [`RESTACK_CHECK_JOB_LABEL`].
    pub fn load_restack_check(
        &mut self,
        key: &Path,
        branch: &str,
        scope: RestackScope,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        state.restack.check = None;
        state.restack.check_requested = Some((branch.to_owned(), scope));
        let branch = branch.to_owned();
        let spec = JobSpec::read(key, RESTACK_CHECK_JOB_LABEL, move |ctx| {
            check_restack(ctx.backend(), &toplevel, &branch, scope, ctx.cancel_token())
                .map(|c| JobOutput::RestackCheck(Box::new(c)))
        })
        .superseding();
        Some(self.scheduler.submit(spec))
    }

    /// Restacks as `check` found it; refused when a branch moved since the
    /// check, or something blocks. The result is [`RepoState::restacked`]
    /// (paused on a conflict: [`Restacked::paused`]). Label
    /// [`RESTACK_JOB_LABEL`].
    pub fn restack(&self, key: &Path, check: RestackCheck) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key).filter(|s| s.is_ready())?;
        if !check.can_apply() {
            return None;
        }
        let moving = check.rows.iter().filter(|r| r.moves());
        let mut folders: Vec<PathBuf> = moving.filter_map(|r| r.worktree.clone()).collect();
        if check.conflict.is_some() {
            // One checked out nowhere stops there.
            folders.push(check.worktree.clone());
        }
        self.clear_of_unsaved(key, &WriteReach::Worktrees(folders))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RESTACK_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                let moved: Vec<&str> = check
                    .rows
                    .iter()
                    .filter(|r| r.moves())
                    .map(|r| r.branch.as_str())
                    .collect();
                ctx.about(Object::many(ObjectKind::Branch, &moved));
                restack_job(ctx.backend(), &toplevel, &check, ctx.cancel_token())
                    .map(|r| JobOutput::Restacked(Box::new(r)))
            },
        )))
    }

    /// Puts back everything Restack job `job` moved, all or nothing: refused,
    /// naming them, when a branch moved since. Label
    /// [`UNDO_RESTACK_JOB_LABEL`].
    pub fn undo_restack(&self, key: &Path, job: JobId) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let done = state.restacked(job).filter(|r| r.can_undo())?.clone();
        self.clear_of_unsaved(key, &WriteReach::UndoRestack(job))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_RESTACK_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                undo_restack_job(ctx.backend(), &toplevel, &done, ctx.cancel_token())
                    .map(|()| JobOutput::RestackUndone(job))
            },
        )))
    }

    /// Reads whether a Restack of `key`'s repository is paused; the result
    /// is [`Runtime::restack_paused`]. Label [`READ_RESTACK_JOB_LABEL`].
    pub fn load_restack_paused(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let spec = JobSpec::read(key, READ_RESTACK_JOB_LABEL, move |ctx| {
            let state = read_restack_state(ctx.backend(), &toplevel, ctx.cancel_token())?;
            Ok(JobOutput::RestackPaused(
                state.map(|s| Box::new(s.paused())),
            ))
        })
        .superseding();
        Some(self.scheduler.submit(spec))
    }

    /// The paused Restack of `key`'s repository, as last read in any of its
    /// worktrees ("Restack paused at feat-b").
    pub fn restack_paused(&self, key: &Path) -> Option<&RestackPaused> {
        let common = self.repos.get(key)?.paths.as_ref()?.common_dir.clone();
        self.repos
            .values()
            .filter(|s| s.paths.as_ref().is_some_and(|p| p.common_dir == common))
            .find_map(|s| s.restack.paused.as_ref())
    }

    /// Sets the paused Restack of every worktree sharing `key`'s repository.
    fn set_restack_paused(&mut self, key: &Path, paused: Option<RestackPaused>) {
        let Some(common) = self
            .repos
            .get(key)
            .and_then(|s| s.paths.as_ref())
            .map(|p| p.common_dir.clone())
        else {
            return;
        };
        for state in self.repos.values_mut() {
            if state.paths.as_ref().is_some_and(|p| p.common_dir == common) {
                state.restack.paused.clone_from(&paused);
            }
        }
    }

    /// Keeps the Restack jobs' results, and after a Continue, Skip or Abort
    /// looks for a paused Restack to carry on or end.
    pub(super) fn apply_restack_event(
        &mut self,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
    ) {
        let EventKind::Finished(result) = kind else {
            return;
        };
        match (label, result) {
            (RESTACK_CHECK_JOB_LABEL, Ok(JobOutput::RestackCheck(check))) => {
                if let Some(state) = self.repos.get_mut(repo) {
                    let asked = (check.branch.clone(), check.scope);
                    if state.restack.check_requested.as_ref() == Some(&asked) {
                        state.restack.check = Some(check.as_ref().clone());
                    }
                }
            }
            (RESTACK_JOB_LABEL | CONTINUE_RESTACK_JOB_LABEL, Ok(JobOutput::Restacked(done))) => {
                self.set_restack_paused(repo, done.paused.clone());
                if let Some(state) = self.repos.get_mut(repo) {
                    let list = &mut state.restack.done;
                    list.push((job, done.as_ref().clone()));
                    let excess = list.len().saturating_sub(MAX_RESTACKS);
                    list.drain(..excess);
                }
            }
            (UNDO_RESTACK_JOB_LABEL, Ok(JobOutput::RestackUndone(of))) => {
                if let Some(state) = self.repos.get_mut(repo) {
                    state.restack.done.retain(|(id, _)| id != of);
                }
            }
            (READ_RESTACK_JOB_LABEL, Ok(JobOutput::RestackPaused(paused))) => {
                let paused = paused.as_deref().cloned();
                let ended = self
                    .repos
                    .get_mut(repo)
                    .and_then(|s| s.restack.ended.take());
                let here = self.toplevel_of(repo);
                let carry_on = paused
                    .as_ref()
                    .is_some_and(|p| here.as_deref().is_some_and(|h| same_path(h, &p.worktree)));
                self.set_restack_paused(repo, paused);
                if let (Some(aborted), true) = (ended, carry_on) {
                    self.submit_continue_restack(repo, aborted);
                }
            }
            (label, Ok(_)) if OPERATION_END_LABELS.contains(&label) => {
                let Some(state) = self.repos.get_mut(repo) else {
                    return;
                };
                state.restack.ended = Some(label == "abort");
                self.load_restack_paused(repo);
            }
            _ => {}
        }
    }

    fn submit_continue_restack(&mut self, key: &Path, aborted: bool) {
        let Some(toplevel) = self.toplevel_of(key) else {
            return;
        };
        self.scheduler.submit(JobSpec::write(
            key,
            CONTINUE_RESTACK_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                let done = continue_restack(ctx.backend(), &toplevel, aborted, ctx.cancel_token())?;
                Ok(done.map_or(JobOutput::Done, |d| JobOutput::Restacked(Box::new(d))))
            },
        ));
    }
}

/// Whether `a` and `b` name the same folder.
fn same_path(a: &Path, b: &Path) -> bool {
    match (files::canonicalize(a), files::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => {
            let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
            norm(a) == norm(b)
        }
    }
}

/// "wt-b has local changes", "wt-b: rebase in progress": a blocker found
/// as Restack starts (a worktree changed since the check), by its folder's
/// name.
fn blocker_text(b: &RestackBlocker) -> String {
    let name = b.worktree.file_name().map_or_else(
        || b.worktree.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match &b.reason {
        BlockReason::LocalChanges => format!("{name} has local changes"),
        BlockReason::Operation(op) => {
            let doing = match op {
                Operation::Merge => "merge",
                Operation::CherryPick => "cherry-pick",
                Operation::Revert => "revert",
                Operation::Rebase { .. } => "rebase",
                Operation::ApplyMailbox => "patch apply",
                Operation::Bisect => "bisect",
            };
            format!("{name}: {doing} in progress")
        }
        BlockReason::Paused => format!("{name}: a Restack is paused"),
        BlockReason::Failed(text) => format!("{name}: {text}"),
    }
}

fn restack_error(kind: GitErrorKind, message: impl Into<String>) -> GitError {
    GitError::new(RESTACK_JOB_LABEL, kind, message)
}

fn state_path(
    backend: &dyn GitBackend,
    toplevel: &Path,
    cancel: &CancelToken,
) -> Result<PathBuf, GitError> {
    let paths = backend.repo_paths(toplevel, cancel)?;
    Ok(paths.common_dir.join("gitbello").join(STATE_FILE))
}

/// The paused Restack of `toplevel`'s repository, if any (a stale one,
/// whose rebase is no longer in progress, included).
pub fn read_restack_state(
    backend: &dyn GitBackend,
    toplevel: &Path,
    cancel: &CancelToken,
) -> Result<Option<RestackState>, GitError> {
    let path = state_path(backend, toplevel, cancel)?;
    match files::read_to_string(&path) {
        Ok(text) => Ok(RestackState::decode(&text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(restack_error(GitErrorKind::Io, err.to_string())),
    }
}

fn write_state(path: &Path, state: &RestackState) -> Result<(), GitError> {
    let io = |err: std::io::Error| restack_error(GitErrorKind::Io, err.to_string());
    if let Some(dir) = path.parent() {
        files::create_dir_all(dir).map_err(io)?;
    }
    files::write(path, state.encode()).map_err(io)
}

fn remove_state(path: &Path) {
    let _ = files::remove_file(path);
}

/// Whether the paused state's rebase is still in progress.
fn state_is_live(
    backend: &dyn GitBackend,
    state: &RestackState,
    cancel: &CancelToken,
) -> Result<bool, GitError> {
    // A host that can't be reached is an error, not a Restack gone stale.
    let there = files::absent_as_none(files::metadata(&state.worktree))
        .map_err(|err| restack_error(GitErrorKind::Io, err.to_string()))?;
    if !there.is_some_and(|m| m.is_folder()) {
        return Ok(false);
    }
    Ok(backend
        .operation_details(&state.worktree, cancel)?
        .is_some())
}

/// Reads the stacks with the squash check done, so merged parents are known.
fn stacks_checked(
    backend: &dyn GitBackend,
    toplevel: &Path,
    cancel: &CancelToken,
) -> Result<Stacks, GitError> {
    let mut stacks = read_stacks(backend, toplevel, cancel)?;
    check_stacks_merged(backend, toplevel, &mut stacks, cancel)?;
    Ok(stacks)
}

fn plan_for(stacks: &Stacks, branch: &str, scope: RestackScope) -> Result<RestackPlan, GitError> {
    stacks
        .stack_of(branch)
        .and_then(|s| plan_restack(s, branch, scope))
        .ok_or_else(|| restack_error(GitErrorKind::Other, format!("{branch} is not in a stack")))
}

/// The worktree (folder still there) that has branch `name` checked out.
fn checked_out<'a>(worktrees: &'a [Worktree], name: &str) -> Option<&'a Worktree> {
    worktrees.iter().find(|w| {
        w.branch_name() == Some(name)
            && w.prunable.is_none()
            && !w.bare
            && files::metadata(&w.path).is_ok_and(|m| m.is_folder())
    })
}

/// The worktree entry of `toplevel`.
fn worktree_at<'a>(worktrees: &'a [Worktree], toplevel: &Path) -> Option<&'a Worktree> {
    worktrees.iter().find(|w| same_path(&w.path, toplevel))
}

/// What a walk over the plan found (or, for real, made).
#[derive(Default)]
struct Walked {
    rows: Vec<RestackRow>,
    /// Each moving branch's new tip.
    new_tips: HashMap<String, String>,
    /// The first conflicting branch and where it stops.
    conflict: Option<(String, crate::merge::RebaseStop)>,
}

/// Replays the plan bottom up (`real`: for keeps). A branch whose parent
/// conflicts or waits, and any later conflicting branch, waits for the
/// first conflict.
fn walk(
    backend: &dyn GitBackend,
    toplevel: &Path,
    plan: &RestackPlan,
    real: bool,
    cancel: &CancelToken,
) -> Result<Walked, GitError> {
    let mut walked = Walked::default();
    let mut waiting: Vec<String> = Vec::new();
    let tips: HashMap<&str, &str> = plan
        .tips
        .iter()
        .map(|(b, t)| (b.as_str(), t.as_str()))
        .collect();
    for item in &plan.items {
        let shown_onto = match &item.new_base {
            NewBase::Onto => plan.onto.clone(),
            NewBase::Branch(parent) => parent.clone(),
        };
        let mut row = RestackRow {
            branch: item.branch.clone(),
            worktree: item.worktree.clone(),
            onto: shown_onto,
            state: RowState::UpToDate,
            commits: 0,
            dropped: 0,
            pushed: 0,
            leaves_parent: None,
        };
        let parent_waits = matches!(&item.new_base, NewBase::Branch(p) if waiting.contains(p));
        if parent_waits {
            let first = walked
                .conflict
                .as_ref()
                .map(|(b, _)| b.clone())
                .unwrap_or_default();
            row.state = RowState::Waits(first);
            waiting.push(item.branch.clone());
            walked.rows.push(row);
            continue;
        }
        let base_oid = match &item.new_base {
            NewBase::Onto => plan.onto_oid.clone(),
            NewBase::Branch(parent) => walked
                .new_tips
                .get(parent)
                .cloned()
                .or_else(|| tips.get(parent.as_str()).map(|t| (*t).to_owned()))
                .unwrap_or_default(),
        };
        if base_oid.is_empty() || backend.is_ancestor(toplevel, &base_oid, &item.tip, cancel)? {
            walked.rows.push(row);
            continue;
        }
        let picks = backend.restack_picks(
            toplevel,
            &item.tip,
            item.old_base.as_deref(),
            &base_oid,
            cancel,
        )?;
        let replay = backend.restack_replay(toplevel, &base_oid, &picks, real, cancel)?;
        row.dropped = replay.dropped;
        if !real {
            row.pushed = pushed_count(backend, toplevel, item, &base_oid, cancel)?;
        }
        match replay.stop {
            Some(stop) => {
                row.commits = replay.replayed + replay.dropped + 1;
                if let Some((first, _)) = &walked.conflict {
                    row.state = RowState::Waits(first.clone());
                    row.commits = picks.len();
                } else {
                    row.state = RowState::Conflict(stop.clone());
                    walked.conflict = Some((item.branch.clone(), stop));
                }
                waiting.push(item.branch.clone());
            }
            None => {
                row.commits = replay.replayed + replay.dropped;
                row.state = RowState::Moves;
                walked.new_tips.insert(item.branch.clone(), replay.tip);
            }
        }
        walked.rows.push(row);
    }
    Ok(walked)
}

/// Commits of `item` that its upstream has (rewriting them needs a force
/// push).
fn pushed_count(
    backend: &dyn GitBackend,
    toplevel: &Path,
    item: &PlanItem,
    base_oid: &str,
    cancel: &CancelToken,
) -> Result<u32, GitError> {
    let Some(upstream) = item.upstream.as_deref() else {
        return Ok(0);
    };
    let Some(upstream) = backend.resolve(toplevel, upstream, cancel)? else {
        return Ok(0);
    };
    let Some(met) = backend.stack_merge_base(toplevel, &item.tip, &upstream, cancel)? else {
        return Ok(0);
    };
    let mut bases = vec![base_oid.to_owned()];
    if let Some(old) = &item.old_base {
        bases.push(old.clone());
    }
    backend.count_commits(toplevel, &bases, &met, cancel)
}

/// The worktrees that keep the walked rows from moving, named.
fn blockers(
    backend: &dyn GitBackend,
    toplevel: &Path,
    worktrees: &[Worktree],
    walked: &Walked,
    cancel: &CancelToken,
) -> Result<(Vec<RestackBlocker>, Option<RestackConflict>), GitError> {
    let mut checked: Vec<PathBuf> = Vec::new();
    let mut out = Vec::new();
    let mut look = |wt: &Worktree, out: &mut Vec<RestackBlocker>| -> Result<(), GitError> {
        if checked.iter().any(|c| same_path(c, &wt.path)) {
            return Ok(());
        }
        checked.push(wt.path.clone());
        let branch = wt.branch_name().unwrap_or("").to_owned();
        if let Some(details) = backend.operation_details(&wt.path, cancel)? {
            out.push(RestackBlocker {
                worktree: wt.path.clone(),
                branch,
                reason: BlockReason::Operation(details.kind),
            });
        } else if backend.has_tracked_changes(&wt.path, cancel)? {
            out.push(RestackBlocker {
                worktree: wt.path.clone(),
                branch,
                reason: BlockReason::LocalChanges,
            });
        }
        Ok(())
    };
    for row in walked.rows.iter().filter(|r| r.moves()) {
        if let Some(wt) = checked_out(worktrees, &row.branch) {
            look(wt, &mut out)?;
        }
    }
    let conflict = match &walked.conflict {
        Some((branch, stop)) => {
            let (worktree, switches) = match checked_out(worktrees, branch) {
                Some(wt) => (wt.path.clone(), false),
                None => {
                    if let Some(here) = worktree_at(worktrees, toplevel) {
                        look(here, &mut out)?;
                    }
                    (toplevel.to_path_buf(), true)
                }
            };
            Some(RestackConflict {
                branch: branch.clone(),
                oid: stop.oid.clone(),
                subject: stop.subject.clone(),
                worktree,
                switches,
            })
        }
        None => None,
    };
    Ok((out, conflict))
}

/// What Restack would do for the stack `branch` is in (the check dialog).
/// Read-only: the replayed commits are throwaway.
pub fn check_restack(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: &str,
    scope: RestackScope,
    cancel: &CancelToken,
) -> Result<RestackCheck, GitError> {
    let stacks = stacks_checked(backend, toplevel, cancel)?;
    let plan = plan_for(&stacks, branch, scope)?;
    let worktrees = backend.worktrees(toplevel, cancel)?;
    let mut plan = plan;
    // Where each branch is checked out now.
    for item in &mut plan.items {
        item.worktree = checked_out(&worktrees, &item.branch).map(|w| w.path.clone());
    }
    let walked = walk(backend, toplevel, &plan, false, cancel)?;
    let (mut found, conflict) = blockers(backend, toplevel, &worktrees, &walked, cancel)?;
    if let Some(state) = read_restack_state(backend, toplevel, cancel)? {
        if state_is_live(backend, &state, cancel)? {
            found.insert(
                0,
                RestackBlocker {
                    worktree: state.worktree.clone(),
                    branch: state.rebasing.clone(),
                    reason: BlockReason::Paused,
                },
            );
        }
    }
    let mut rows = walked.rows;
    fill_leaves(&plan, &stacks, &mut rows);
    Ok(RestackCheck {
        branch: branch.to_owned(),
        scope,
        base: plan.base.clone(),
        onto: plan.onto.clone(),
        onto_oid: plan.onto_oid.clone(),
        rows,
        merged: plan.merged.clone(),
        conflict,
        blockers: found,
        worktree: toplevel.to_path_buf(),
        tips: plan.tips.clone(),
    })
}

/// Names the parent each relinked row leaves.
fn fill_leaves(plan: &RestackPlan, stacks: &Stacks, rows: &mut [RestackRow]) {
    for row in rows.iter_mut() {
        let Some(item) = plan.item(&row.branch) else {
            continue;
        };
        if !item.relink_to_base {
            continue;
        }
        row.leaves_parent = stacks
            .member(&row.branch)
            .and_then(|m| m.parent.name())
            .map(str::to_owned);
    }
}

/// An operation in flight: what moved so far and what to put back.
struct Run {
    scope: RestackScope,
    branch: String,
    base: String,
    onto: String,
    started_in: PathBuf,
    moves: Vec<RestackMove>,
    links_before: Vec<LinkBefore>,
    merged: Vec<String>,
    switched: Vec<SwitchedWorktree>,
    blocked: Vec<RestackBlocker>,
}

impl Run {
    fn from_state(state: &RestackState) -> Self {
        Self {
            scope: state.scope,
            branch: state.branch.clone(),
            base: state.base.clone(),
            onto: state.onto.clone(),
            started_in: state.started_in.clone(),
            moves: state.moves.clone(),
            links_before: state.links_before.clone(),
            merged: state.merged.clone(),
            switched: state.switched.clone(),
            blocked: Vec::new(),
        }
    }

    fn finish(
        self,
        paused: Option<RestackPaused>,
        aborted: bool,
        stayed: Vec<(PathBuf, String)>,
    ) -> Restacked {
        Restacked {
            branch: self.branch,
            scope: self.scope,
            base: self.base,
            onto: self.onto,
            moves: self.moves,
            links_before: self.links_before,
            merged: self.merged,
            paused,
            aborted,
            blocked: self.blocked,
            stayed,
        }
    }

    /// Writes `edits`, keeping each branch's link as it was first.
    fn edit_links(
        &mut self,
        backend: &dyn GitBackend,
        toplevel: &Path,
        edits: &[LinkEdit],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if edits.is_empty() {
            return Ok(());
        }
        let stored = backend.stack_links(toplevel, cancel)?;
        for edit in edits {
            let branch = edit.branch();
            if self.links_before.iter().any(|l| l.branch == branch) {
                continue;
            }
            let link = stored.iter().find(|l| l.branch == branch);
            self.links_before.push(LinkBefore {
                branch: branch.to_owned(),
                parent: link.and_then(|l| l.parent.clone()),
                tip: link.and_then(|l| l.tip.clone()),
            });
        }
        backend.write_stack_links(toplevel, edits, cancel)
    }
}

/// The link edit for `item` once it sits on its new base at `parent_tip`.
fn link_edit(plan: &RestackPlan, item: &PlanItem, parent_tip: Option<&str>) -> Option<LinkEdit> {
    if item.relink_to_base {
        return Some(LinkEdit::Set {
            branch: item.branch.clone(),
            parent: plan.base.clone(),
            tip: plan.onto_oid.clone(),
        });
    }
    match (&item.new_base, parent_tip) {
        (NewBase::Branch(_), Some(tip)) => Some(LinkEdit::Tip {
            branch: item.branch.clone(),
            tip: tip.to_owned(),
        }),
        _ => None,
    }
}

/// Moves `moves` (branch, from, to): `GitBackend::reset_keep` where checked
/// out (a failure puts back the ones done), one guarded ref update for the
/// rest.
fn move_branches(
    backend: &dyn GitBackend,
    toplevel: &Path,
    worktrees: &[Worktree],
    moves: &[(String, String, String)],
    message: &str,
    cancel: &CancelToken,
) -> Result<Vec<RestackMove>, GitError> {
    let mut done: Vec<RestackMove> = Vec::new();
    let mut updates: Vec<RefUpdate> = Vec::new();
    let mut nowhere: Vec<RestackMove> = Vec::new();
    for (branch, from, to) in moves {
        let Some(wt) = checked_out(worktrees, branch) else {
            updates.push(RefUpdate::Set {
                name: format!("refs/heads/{branch}"),
                to: to.clone(),
                from: Some(from.clone()),
            });
            nowhere.push(RestackMove {
                branch: branch.clone(),
                from: from.clone(),
                to: to.clone(),
                worktree: None,
            });
            continue;
        };
        if let Err(err) = backend.reset_keep(&wt.path, to, cancel) {
            put_back(backend, &done);
            return Err(GitError::new(
                message,
                err.kind,
                format!("{} ({branch}): {}", wt.path.display(), err.stderr.trim()),
            ));
        }
        done.push(RestackMove {
            branch: branch.clone(),
            from: from.clone(),
            to: to.clone(),
            worktree: Some(wt.path.clone()),
        });
    }
    if !updates.is_empty() {
        if let Err(err) = backend.update_refs(toplevel, &updates, message, cancel) {
            put_back(backend, &done);
            return Err(err);
        }
    }
    done.extend(nowhere);
    Ok(done)
}

/// Puts the worktree resets of `done` back (best effort: they were just
/// made).
fn put_back(backend: &dyn GitBackend, done: &[RestackMove]) {
    let cancel = CancelToken::new();
    for m in done.iter().rev() {
        if let Some(wt) = &m.worktree {
            let _ = backend.reset_keep(wt, &m.from, &cancel);
        }
    }
}

/// Moves what the plan can move now, then starts the first conflicting
/// branch's rebase (`Some`: paused there). `here` is the worktree the job
/// runs in (a conflicting branch checked out nowhere is rebased there).
fn advance(
    backend: &dyn GitBackend,
    here: &Path,
    state_file: &Path,
    plan: &RestackPlan,
    run: &mut Run,
    cancel: &CancelToken,
) -> Result<Option<RestackPaused>, GitError> {
    let worktrees = backend.worktrees(here, cancel)?;
    let walked = walk(backend, here, plan, true, cancel)?;
    let (found, conflict) = blockers(backend, here, &worktrees, &walked, cancel)?;
    if !found.is_empty() {
        if run.moves.is_empty() {
            let names: Vec<String> = found.iter().map(blocker_text).collect();
            return Err(restack_error(
                GitErrorKind::LocalChanges,
                format!("Nothing moved: {}", names.join(", ")),
            ));
        }
        run.blocked = found;
        return Ok(None);
    }
    let moves: Vec<(String, String, String)> = walked
        .rows
        .iter()
        .filter(|r| r.state == RowState::Moves)
        .filter_map(|r| {
            let item = plan.item(&r.branch)?;
            let to = walked.new_tips.get(&r.branch)?;
            Some((r.branch.clone(), item.tip.clone(), to.clone()))
        })
        .collect();
    let moved = move_branches(backend, here, &worktrees, &moves, REFLOG_MESSAGE, cancel)?;
    run.moves.extend(moved);
    // Links: new parent tips, and the base for those leaving a merged parent.
    let mut edits = Vec::new();
    for row in &walked.rows {
        if !matches!(row.state, RowState::Moves | RowState::UpToDate) {
            continue;
        }
        let Some(item) = plan.item(&row.branch) else {
            continue;
        };
        let parent_tip = match &item.new_base {
            NewBase::Branch(p) => walked.new_tips.get(p).map(String::as_str).or_else(|| {
                plan.tips
                    .iter()
                    .find(|(b, _)| b == p)
                    .map(|(_, t)| t.as_str())
            }),
            NewBase::Onto => None,
        };
        let moved = row.state == RowState::Moves;
        let edit = match link_edit(plan, item, parent_tip) {
            Some(LinkEdit::Tip { .. }) if !moved => None,
            other => other,
        };
        edits.extend(edit);
    }
    run.edit_links(backend, here, &edits, cancel)?;

    let (Some(conflict), Some((_, stop))) = (conflict, walked.conflict.as_ref()) else {
        return Ok(None);
    };
    let item = plan
        .item(&conflict.branch)
        .ok_or_else(|| restack_error(GitErrorKind::Other, "lost the conflicting branch"))?;
    let base_oid = match &item.new_base {
        NewBase::Onto => plan.onto_oid.clone(),
        NewBase::Branch(p) => walked
            .new_tips
            .get(p)
            .cloned()
            .or_else(|| {
                plan.tips
                    .iter()
                    .find(|(b, _)| b == p)
                    .map(|(_, t)| t.clone())
            })
            .unwrap_or_default(),
    };
    if conflict.switches && !run.switched.iter().any(|s| same_path(&s.worktree, here)) {
        let at = worktree_at(&worktrees, here);
        let oid = backend.resolve(here, "HEAD", cancel)?.unwrap_or_default();
        run.switched.push(SwitchedWorktree {
            worktree: here.to_path_buf(),
            branch: at.and_then(|w| w.branch_name()).map(str::to_owned),
            oid,
        });
    }
    let remaining: Vec<String> = walked
        .rows
        .iter()
        .filter(|r| matches!(r.state, RowState::Waits(_)))
        .map(|r| r.branch.clone())
        .collect();
    let state = RestackState {
        scope: run.scope,
        branch: run.branch.clone(),
        base: run.base.clone(),
        onto: run.onto.clone(),
        started_in: run.started_in.clone(),
        rebasing: item.branch.clone(),
        worktree: conflict.worktree.clone(),
        rebasing_from: item.tip.clone(),
        stop_oid: stop.oid.clone(),
        stop_subject: stop.subject.clone(),
        rebasing_parent: match &item.new_base {
            NewBase::Branch(p) => Some(p.clone()),
            NewBase::Onto => None,
        },
        rebasing_relink: item.relink_to_base,
        remaining,
        moves: run.moves.clone(),
        links_before: run.links_before.clone(),
        merged: run.merged.clone(),
        switched: run.switched.clone(),
    };
    write_state(state_file, &state)?;
    match backend.restack_rebase(
        &conflict.worktree,
        &base_oid,
        item.old_base.as_deref(),
        &item.branch,
        cancel,
    ) {
        Err(err) if err.kind == GitErrorKind::Conflict => Ok(Some(state.paused())),
        Err(err) => {
            // It did not start (a file in the way, …): nothing waits.
            remove_state(state_file);
            if run.moves.is_empty() || err.kind == GitErrorKind::Cancelled {
                return Err(err);
            }
            // What moved stays, and Undo covers it.
            run.blocked.push(RestackBlocker {
                worktree: conflict.worktree.clone(),
                branch: item.branch.clone(),
                reason: BlockReason::Failed(err.stderr.trim().to_owned()),
            });
            Ok(None)
        }
        // git replayed it after all: carry on at once.
        Ok(()) => {
            finish_rebased(backend, here, &state, run, cancel)?;
            carry_on(backend, here, state_file, &state, run, cancel)
        }
    }
}

/// The conflicting branch's rebase is done: records its move and link.
fn finish_rebased(
    backend: &dyn GitBackend,
    here: &Path,
    state: &RestackState,
    run: &mut Run,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let full = format!("refs/heads/{}", state.rebasing);
    let to = backend.resolve(here, &full, cancel)?.unwrap_or_default();
    if !to.is_empty() && to != state.rebasing_from {
        run.moves.push(RestackMove {
            branch: state.rebasing.clone(),
            from: state.rebasing_from.clone(),
            to,
            worktree: Some(state.worktree.clone()),
        });
    }
    let edit = if state.rebasing_relink {
        let onto = backend
            .resolve(here, &state.onto, cancel)?
            .unwrap_or_default();
        Some(LinkEdit::Set {
            branch: state.rebasing.clone(),
            parent: state.base.clone(),
            tip: onto,
        })
    } else if let Some(parent) = &state.rebasing_parent {
        backend
            .resolve(here, &format!("refs/heads/{parent}"), cancel)?
            .map(|tip| LinkEdit::Tip {
                branch: state.rebasing.clone(),
                tip,
            })
    } else {
        None
    };
    if let Some(edit) = edit {
        run.edit_links(backend, here, &[edit], cancel)?;
    }
    Ok(())
}

/// Restacks the members still waiting after a finished rebase.
fn carry_on(
    backend: &dyn GitBackend,
    here: &Path,
    state_file: &Path,
    state: &RestackState,
    run: &mut Run,
    cancel: &CancelToken,
) -> Result<Option<RestackPaused>, GitError> {
    if state.remaining.is_empty() {
        return Ok(None);
    }
    let stacks = stacks_checked(backend, here, cancel)?;
    let Some(stack) = stacks
        .stack_of(&state.rebasing)
        .or_else(|| state.remaining.iter().find_map(|b| stacks.stack_of(b)))
    else {
        return Ok(None);
    };
    let anchor = stack
        .member(&state.rebasing)
        .map_or_else(|| state.remaining[0].clone(), |m| m.branch.clone());
    let Some(mut plan) = plan_restack(stack, &anchor, RestackScope::Stack) else {
        return Ok(None);
    };
    plan.retain(&state.remaining);
    advance(backend, here, state_file, &plan, run, cancel)
}

/// Switches each worktree Restack switched back to what it was on; one
/// with changes left stays (listed with the branch it is on).
fn switch_back(
    backend: &dyn GitBackend,
    switched: &[SwitchedWorktree],
    cancel: &CancelToken,
) -> Result<Vec<(PathBuf, String)>, GitError> {
    let mut stayed = Vec::new();
    for s in switched {
        if !files::metadata(&s.worktree).is_ok_and(|m| m.is_folder()) {
            continue;
        }
        let busy = backend.operation_details(&s.worktree, cancel)?.is_some()
            || backend.has_tracked_changes(&s.worktree, cancel)?;
        let back = !busy
            && backend
                .restack_switch(&s.worktree, s.branch.as_deref(), &s.oid, cancel)
                .is_ok();
        if !back {
            let on = backend
                .worktrees(&s.worktree, cancel)?
                .iter()
                .find(|w| same_path(&w.path, &s.worktree))
                .and_then(|w| w.branch_name().map(str::to_owned))
                .unwrap_or_default();
            stayed.push((s.worktree.clone(), on));
        }
    }
    Ok(stayed)
}

/// The work of [`Runtime::restack`]: refused when a member moved since
/// `check`, a worktree blocks, or a Restack is paused.
pub fn restack_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    check: &RestackCheck,
    cancel: &CancelToken,
) -> Result<Restacked, GitError> {
    let state_file = state_path(backend, toplevel, cancel)?;
    if let Some(state) = read_restack_state(backend, toplevel, cancel)? {
        if state_is_live(backend, &state, cancel)? {
            return Err(restack_error(
                GitErrorKind::Other,
                format!("A Restack is paused at {}", state.rebasing),
            ));
        }
        // Its rebase ended outside gitbello: the branches above read out
        // of date, and this Restack takes them on.
        remove_state(&state_file);
    }
    let stacks = stacks_checked(backend, toplevel, cancel)?;
    let plan = plan_for(&stacks, &check.branch, check.scope)?;
    let mut now = plan.tips.clone();
    let mut then = check.tips.clone();
    now.sort();
    then.sort();
    if now != then || plan.onto_oid != check.onto_oid {
        return Err(restack_error(
            GitErrorKind::Stale,
            "The stack changed since the check; check again",
        ));
    }
    let mut run = Run {
        scope: plan.scope,
        branch: plan.branch.clone(),
        base: plan.base.clone(),
        onto: plan.onto.clone(),
        started_in: toplevel.to_path_buf(),
        moves: Vec::new(),
        links_before: Vec::new(),
        merged: plan.merged.clone(),
        switched: Vec::new(),
        blocked: Vec::new(),
    };
    let paused = advance(backend, toplevel, &state_file, &plan, &mut run, cancel)?;
    if paused.is_some() {
        return Ok(run.finish(paused, false, Vec::new()));
    }
    remove_state(&state_file);
    let stayed = switch_back(backend, &run.switched, cancel)?;
    Ok(run.finish(None, false, stayed))
}

/// After a Continue or Skip (`aborted`: an Abort) in `toplevel`: carries
/// the paused Restack on once its rebase is done (another conflict pauses
/// it again), or ends it after an Abort. `None` when no Restack waits on
/// this worktree's rebase, or it still runs.
pub fn continue_restack(
    backend: &dyn GitBackend,
    toplevel: &Path,
    aborted: bool,
    cancel: &CancelToken,
) -> Result<Option<Restacked>, GitError> {
    let Some(state) = read_restack_state(backend, toplevel, cancel)? else {
        return Ok(None);
    };
    if !same_path(&state.worktree, toplevel) || state_is_live(backend, &state, cancel)? {
        return Ok(None);
    }
    let state_file = state_path(backend, toplevel, cancel)?;
    let mut run = Run::from_state(&state);
    // Nothing above it moves: what moved stays, Undo covers it.
    let head_branch = backend
        .worktrees(toplevel, cancel)?
        .iter()
        .find(|w| same_path(&w.path, toplevel))
        .and_then(|w| w.branch_name().map(str::to_owned));
    if aborted || head_branch.as_deref() != Some(state.rebasing.as_str()) {
        remove_state(&state_file);
        let stayed = switch_back(backend, &run.switched, cancel)?;
        return Ok(Some(run.finish(None, true, stayed)));
    }
    finish_rebased(backend, toplevel, &state, &mut run, cancel)?;
    let paused = carry_on(backend, toplevel, &state_file, &state, &mut run, cancel)?;
    if paused.is_some() {
        return Ok(Some(run.finish(paused, false, Vec::new())));
    }
    remove_state(&state_file);
    let stayed = switch_back(backend, &run.switched, cancel)?;
    Ok(Some(run.finish(None, false, stayed)))
}

/// The work of [`Runtime::undo_restack`]: all or nothing.
pub fn undo_restack_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    done: &Restacked,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let label = UNDO_RESTACK_JOB_LABEL;
    let mut refused: Vec<&str> = Vec::new();
    for m in &done.moves {
        let now = backend.resolve(toplevel, &format!("refs/heads/{}", m.branch), cancel)?;
        if now.as_deref() != Some(m.to.as_str()) {
            refused.push(&m.branch);
        }
    }
    if !refused.is_empty() {
        return Err(GitError::new(
            label,
            GitErrorKind::Stale,
            format!("Moved since the restack: {}", refused.join(", ")),
        ));
    }
    let worktrees = backend.worktrees(toplevel, cancel)?;
    let back: Vec<(String, String, String)> = done
        .moves
        .iter()
        .rev()
        .map(|m| (m.branch.clone(), m.to.clone(), m.from.clone()))
        .collect();
    move_branches(
        backend,
        toplevel,
        &worktrees,
        &back,
        UNDO_REFLOG_MESSAGE,
        cancel,
    )
    .map_err(|e| GitError::new(label, e.kind, e.stderr))?;
    let edits: Vec<LinkEdit> = done.links_before.iter().map(LinkBefore::restore).collect();
    if !edits.is_empty() {
        backend.write_stack_links(toplevel, &edits, cancel)?;
    }
    Ok(())
}
