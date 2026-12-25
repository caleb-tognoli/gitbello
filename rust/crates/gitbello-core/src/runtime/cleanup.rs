//! Repository → Clean up… (docs/CLEANUP.md): one scan lists what is left
//! over (finished branches with their worktree, remote branch and shelves,
//! idle and missing worktrees, old shelves) and what starts selected; one
//! job deletes the parts picked, with one undo for all but the folders.
//!
//! A part starts on only when nothing can be lost with it, but for the
//! shelves of a deleted branch.

use std::collections::{BTreeMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use super::branch_delete::push_deleted;
use super::finished::FIRST_PARENT_LIMIT;
use super::shelf_ops::{branch_of, drop_shelves};
use super::*;
use crate::backend::{ProgressSink, CONTENT_MERGE_LIMIT};
use crate::files;
use crate::ops::{is_shared_branch_name, AtomicPush};
use crate::worktrees::CleanupReason;

/// Finds what Clean up offers.
pub const CLEANUP_SCAN_JOB_LABEL: &str = "check clean up";
/// Measures one worktree's folder.
pub const CLEANUP_SIZE_JOB_LABEL: &str = "measure worktree";
pub const CLEANUP_JOB_LABEL: &str = "clean up";
pub const UNDO_CLEANUP_JOB_LABEL: &str = "undo clean up";

/// A worktree (or a branch without one) nobody used for this long is idle.
pub const IDLE_SECONDS: i64 = 14 * 24 * 60 * 60;
/// Clean ups remembered for undo, per repository.
pub const MAX_CLEANUP_UNDO: usize = 20;
/// Clean ups whose result is kept for their toast.
const RESULTS_KEPT: usize = 10;
/// Changed files looked at for when a worktree was last used.
const MAX_DATED_FILES: usize = 200;

/// The list a row is in, in the window's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CleanupSection {
    /// A branch whose work is done, with what belongs to it.
    Finished,
    /// A worktree nobody used lately: its folder alone.
    Idle,
    /// A worktree whose folder is gone.
    Missing,
    /// A shelf of no finished branch.
    Shelves,
}

impl CleanupSection {
    pub fn id(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Idle => "idle",
            Self::Missing => "missing",
            Self::Shelves => "shelves",
        }
    }
}

/// Why a row is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupWhy {
    Merged,
    Squashed,
    UpstreamGone,
    /// Unused for [`IDLE_SECONDS`].
    Idle,
    /// Detached, every commit on a branch or tag.
    Detached,
    Missing,
    /// The shelf's branch was deleted.
    BranchGone,
    /// A shelf older than [`OLD_SHELF_SECONDS`].
    Old,
}

impl CleanupWhy {
    pub fn id(self) -> &'static str {
        match self {
            Self::Merged => "merged",
            Self::Squashed => "squashed",
            Self::UpstreamGone => "upstream_gone",
            Self::Idle => "idle",
            Self::Detached => "detached",
            Self::Missing => "missing",
            Self::BranchGone => "branch_gone",
            Self::Old => "old",
        }
    }
}

/// `on` in every part: it starts selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupBranch {
    pub name: String,
    /// The commit it was at: a branch that moved since stays.
    pub oid: String,
    /// Its commits whose change the base lacks.
    pub not_in_base: u32,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupFolder {
    pub path: PathBuf,
    pub missing: bool,
    /// Changed files (ignored ones left out), `conflicts` of them unmerged.
    pub changed: usize,
    pub conflicts: usize,
    pub locked: bool,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupRemote {
    pub branch: RemoteBranch,
    /// Where the last fetch saw it: one that moved since stays.
    pub oid: String,
    /// Commits it has that the local branch lacks.
    pub extra: u32,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupShelf {
    pub oid: String,
    pub name: String,
    pub files: usize,
    pub auto: bool,
    pub on: bool,
}

/// One piece of work and the parts of it that can go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupRow {
    pub section: CleanupSection,
    pub why: CleanupWhy,
    pub branch: Option<CleanupBranch>,
    pub folder: Option<CleanupFolder>,
    pub remote: Option<CleanupRemote>,
    pub shelves: Vec<CleanupShelf>,
    /// When a worktree was last used or a shelf was made (Unix seconds).
    pub since: Option<i64>,
}

impl CleanupRow {
    fn new(section: CleanupSection, why: CleanupWhy) -> Self {
        Self {
            section,
            why,
            branch: None,
            folder: None,
            remote: None,
            shelves: Vec::new(),
            since: None,
        }
    }
}

/// What the scan needs to know beside the repository.
#[derive(Debug, Clone, Default)]
pub struct CleanupScope {
    /// The worktree shown: it and its branch are never offered.
    pub current: PathBuf,
    /// What branches land in (`origin/main` and its local `main`): merged
    /// into either is merged. None: no branch counts as finished.
    pub bases: Vec<String>,
    /// Remote names, to split `origin/topic`.
    pub remotes: Vec<String>,
    /// Now, in Unix seconds.
    pub now: i64,
}

/// The parts to delete, out of the last scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupPick {
    pub folders: Vec<PathBuf>,
    /// The folders whose changes the user was asked about: these go, or on a
    /// shelf with `shelve`. git refuses to delete any other with changes.
    pub changed: Vec<PathBuf>,
    pub branches: Vec<String>,
    /// Remote branches as `origin/topic`.
    pub remotes: Vec<String>,
    pub shelves: Vec<String>,
    /// Put the changes of `changed` on a shelf first (else they are lost).
    pub shelve: bool,
}

/// A local branch a clean up deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanedBranch {
    pub name: String,
    pub oid: String,
    pub upstream: Option<RemoteBranch>,
}

/// What a clean up deleted and [`Runtime::undo_cleanup`] puts back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupUndo {
    pub branches: Vec<CleanedBranch>,
    pub remotes: Vec<(RemoteBranch, String)>,
    pub shelves: Vec<DroppedShelf>,
}

impl CleanupUndo {
    pub fn is_empty(&self) -> bool {
        self.branches.is_empty() && self.remotes.is_empty() && self.shelves.is_empty()
    }
}

/// What a clean up did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanedUp {
    pub undo: CleanupUndo,
    /// The worktrees that went.
    pub folders: Vec<PathBuf>,
    /// What stayed, by name, with why.
    pub failed: Vec<(String, GitError)>,
}

#[derive(Default)]
pub(super) struct CleanupState {
    scan_job: Option<JobId>,
    rows: Option<Vec<CleanupRow>>,
    sizes: HashMap<PathBuf, u64>,
    /// The folders still to measure, one job at a time so that the reads
    /// the user waits for keep their workers.
    to_measure: VecDeque<PathBuf>,
    size_job: Option<(JobId, PathBuf)>,
    pub(super) undo: Vec<CleanupUndo>,
    results: Vec<(JobId, CleanedUp)>,
}

impl RepoState {
    /// What Clean up offers, once [`Runtime::load_cleanup`] answered.
    pub fn cleanup_rows(&self) -> Option<&[CleanupRow]> {
        self.cleanup.rows.as_deref()
    }

    /// The bytes in the worktree folder at `path`, once measured.
    pub fn cleanup_size(&self, path: &Path) -> Option<u64> {
        self.cleanup.sizes.get(path).copied()
    }

    /// Whether folders are still being measured.
    pub fn cleanup_measuring(&self) -> bool {
        self.cleanup.size_job.is_some()
    }

    /// What clean up `job` did, once it finished.
    pub fn cleaned_up(&self, job: JobId) -> Option<&CleanedUp> {
        self.cleanup
            .results
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, done)| done)
    }

    /// `None` until the refs are read: the bases come from them.
    fn cleanup_scope(&self) -> Option<CleanupScope> {
        self.refs()?;
        let base = self.default_base();
        let local = self.local_default();
        let mut bases: Vec<String> = base.iter().cloned().collect();
        bases.extend(local.filter(|b| Some(b) != base.as_ref() && self.branch(b).is_some()));
        Some(CleanupScope {
            current: self.toplevel.clone()?,
            bases,
            remotes: self.remotes().to_vec(),
            now: unix_now(),
        })
    }
}

impl Runtime {
    /// Looks for what Clean up offers; it arrives as
    /// [`RuntimeEvent::CleanupLoaded`] ([`RepoState::cleanup_rows`]), then
    /// the folders' sizes, one [`RuntimeEvent::CleanupSized`] each. `None`
    /// until the refs are read. Label [`CLEANUP_SCAN_JOB_LABEL`].
    pub fn load_cleanup(&mut self, key: &Path) -> Option<JobId> {
        self.stop_cleanup(key);
        let state = self.repos.get_mut(key).filter(|s| s.is_ready())?;
        let scope = state.cleanup_scope()?;
        let toplevel = scope.current.clone();
        state.cleanup.rows = None;
        state.cleanup.sizes.clear();
        let job = self
            .scheduler
            .submit(JobSpec::read(key, CLEANUP_SCAN_JOB_LABEL, move |ctx| {
                scan_cleanup(ctx.backend(), &toplevel, &scope, ctx.cancel_token())
                    .map(JobOutput::Cleanup)
            }));
        state.cleanup.scan_job = Some(job);
        Some(job)
    }

    /// Stops the scan and the measuring (the window closed).
    pub fn stop_cleanup(&mut self, key: &Path) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        state.cleanup.to_measure.clear();
        let running = state.cleanup.size_job.take().map(|(job, _)| job);
        for job in running.into_iter().chain(state.cleanup.scan_job.take()) {
            self.scheduler.cancel(job);
        }
    }

    /// Deletes what `pick` names out of the last scan in one step: the
    /// worktrees, the remote branches (one push per remote; a branch that
    /// moved since the last fetch is refused), the local branches, the
    /// shelves. A branch stays when its worktree or its remote branch does.
    /// Goes on past a failure: [`RepoState::cleaned_up`] says what went and
    /// what stayed. `None` while unsaved edits are in one of the worktrees,
    /// missing ones included. Label [`CLEANUP_JOB_LABEL`].
    pub fn clean_up(&mut self, key: &Path, pick: CleanupPick) -> Option<JobId> {
        self.clear_of_unsaved(key, &WriteReach::Worktrees(pick.folders.clone()))?;
        self.stop_cleanup(key);
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let toplevel = state.toplevel.clone()?;
        let plan = CleanupPlan::new(state.cleanup.rows.as_deref()?, &pick, |branch| {
            let (remote, branch) = state.upstream_of(branch)?;
            Some(RemoteBranch { remote, branch })
        });
        if plan.is_empty() {
            return None;
        }
        let removals = self.removals();
        let refresh = WorktreeRemoval::refresh();
        let shown = plan.object();
        let gone = plan.folders.iter().map(|(r, _)| r.path.clone()).collect();
        let job = JobSpec::write(key, CLEANUP_JOB_LABEL, refresh, move |ctx| {
            ctx.about(shown);
            let progress = || -> ProgressSink { Box::new(ctx.progress_sink()) };
            run_cleanup(
                ctx.backend(),
                ctx.repo(),
                &toplevel,
                &plan,
                &removals,
                &progress,
                ctx.cancel_token(),
            )
            .map(|done| JobOutput::CleanedUp(Box::new(done)))
        });
        Some(self.submit_releasing(gone, job))
    }

    /// Puts back what the newest clean up deleted: the branches at their
    /// commits, the remote branches (a plain push, which never overwrites
    /// commits pushed since), the upstreams and the shelves. The folders do
    /// not come back. Label [`UNDO_CLEANUP_JOB_LABEL`].
    pub fn undo_cleanup(&self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let undo = self.repos.get(key)?.cleanup.undo.last()?.clone();
        let refresh = RefreshSet::EMPTY
            .with(RefreshKind::Refs)
            .with(RefreshKind::Stashes);
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_CLEANUP_JOB_LABEL,
            refresh,
            move |ctx| {
                let progress = || -> ProgressSink { Box::new(ctx.progress_sink()) };
                restore_cleanup(
                    ctx.backend(),
                    &toplevel,
                    &undo,
                    &progress,
                    ctx.cancel_token(),
                )?;
                Ok(JobOutput::CleanupUndone(Box::new(undo)))
            },
        )))
    }

    /// Handles the clean up jobs' results. Returns whether `label` needs
    /// nothing else.
    pub(super) fn apply_cleanup_event(
        &mut self,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        let Some(state) = self.repos.get_mut(repo) else {
            return false;
        };
        let cleanup = &mut state.cleanup;
        match label {
            CLEANUP_SCAN_JOB_LABEL => {
                if cleanup.scan_job != Some(job) {
                    return true;
                }
                let EventKind::Finished(result) = kind else {
                    return true;
                };
                cleanup.scan_job = None;
                if let Ok(JobOutput::Cleanup(rows)) = result {
                    cleanup.to_measure = measurable(rows);
                    cleanup.rows = Some(rows.clone());
                }
                out.push(RuntimeEvent::CleanupLoaded {
                    repo: repo.to_owned(),
                });
                self.measure_next(repo);
                // A failed scan is reported as any failed job.
                result.is_ok()
            }
            CLEANUP_SIZE_JOB_LABEL => {
                let ended = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
                if ended && cleanup.size_job.as_ref().is_some_and(|(id, _)| *id == job) {
                    let path = cleanup.size_job.take().map(|(_, path)| path);
                    // A folder that could not be read shows no size.
                    if let (Some(path), EventKind::Finished(Ok(JobOutput::FolderSize(bytes)))) =
                        (path, kind)
                    {
                        cleanup.sizes.insert(path, *bytes);
                    }
                    self.measure_next(repo);
                    out.push(RuntimeEvent::CleanupSized {
                        repo: repo.to_owned(),
                    });
                }
                true
            }
            CLEANUP_JOB_LABEL => {
                if let EventKind::Finished(Ok(JobOutput::CleanedUp(done))) = kind {
                    cleanup.results.push((job, done.as_ref().clone()));
                    let excess = cleanup.results.len().saturating_sub(RESULTS_KEPT);
                    cleanup.results.drain(..excess);
                    if !done.undo.is_empty() {
                        cleanup.undo.push(done.undo.clone());
                        let excess = cleanup.undo.len().saturating_sub(MAX_CLEANUP_UNDO);
                        cleanup.undo.drain(..excess);
                        state.undo_pushed(UndoKind::Cleanup, job);
                    }
                }
                false
            }
            UNDO_CLEANUP_JOB_LABEL => {
                if let EventKind::Finished(Ok(JobOutput::CleanupUndone(undone))) = kind {
                    if cleanup.undo.last() == Some(undone.as_ref()) {
                        cleanup.undo.pop();
                        state.undo_popped(UndoKind::Cleanup);
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn measure_next(&mut self, key: &Path) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(path) = state.cleanup.to_measure.pop_front() else {
            return;
        };
        let folder = path.clone();
        let job = self
            .scheduler
            .submit(JobSpec::read(key, CLEANUP_SIZE_JOB_LABEL, move |ctx| {
                folder_size(&folder, ctx.cancel_token()).map(JobOutput::FolderSize)
            }));
        state.cleanup.size_job = Some((job, path));
    }
}

pub fn unix_now() -> i64 {
    unix_seconds(SystemTime::now()).unwrap_or(i64::MAX)
}

fn unix_seconds(time: SystemTime) -> Option<i64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

/// The folders whose size is worth reading: those here that are not gone
/// (walking one on an SSH host would take too long).
fn measurable(rows: &[CleanupRow]) -> VecDeque<PathBuf> {
    rows.iter()
        .filter_map(|r| r.folder.as_ref())
        .filter(|f| !f.missing && !files::is_remote(&f.path))
        .map(|f| f.path.clone())
        .collect()
}

/// The bytes of the files under `dir`, links not followed. What can't be
/// read counts as nothing.
pub fn folder_size(dir: &Path, cancel: &CancelToken) -> Result<u64, GitError> {
    let mut total = 0;
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if cancel.is_cancelled() {
            return Err(GitError::new(
                "measure worktree",
                GitErrorKind::Cancelled,
                String::new(),
            ));
        }
        // fs: local (`measurable` leaves SSH hosts out)
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            // fs: local (`DirEntry::metadata` follows no links nor junctions)
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            // fs: local
            if metadata.is_dir() {
                folders.push(entry.path());
                continue;
            }
            // fs: local
            if !metadata.is_symlink() {
                total += metadata.len();
            }
        }
    }
    Ok(total)
}

/// Why a local branch is finished, and its commits the bases lack.
type Finished = (CleanupReason, u32);

/// What Clean up offers for the repository at `repo`. Read-only.
pub fn scan_cleanup(
    backend: &dyn GitBackend,
    repo: &Path,
    scope: &CleanupScope,
    cancel: &CancelToken,
) -> Result<Vec<CleanupRow>, GitError> {
    let refs = backend.refs(repo, cancel)?;
    let worktrees = backend.worktrees(repo, cancel)?;
    let shelves = shelves(&backend.counted_stashes(repo, cancel)?);
    let current = normalize(&scope.current);

    // The bases of stacks stay, and a branch while one stacked on it does.
    let common = backend.repo_paths(repo, cancel)?.common_dir;
    let stacks = stack::read_stacks_from(backend, repo, &refs, &common, cancel)?;
    let mut used: HashSet<String> = HashSet::new();
    let mut children: HashMap<&str, &[String]> = HashMap::new();
    for stack in &stacks.stacks {
        used.insert(stack.base.clone());
        for member in &stack.members {
            children.insert(&member.branch, &member.children);
        }
    }

    // So do branches in use: checked out in the main worktree or the shown
    // one, or what a rebase or bisect in a worktree started from.
    let mut linked: Vec<(&Worktree, bool)> = Vec::new();
    for wt in &worktrees {
        let shown = normalize(&wt.path) == current;
        if wt.is_main || wt.bare || shown {
            used.extend(wt.branch_name().map(str::to_owned));
        }
        let mut busy = false;
        if wt.detached && wt.prunable.is_none() {
            if let Ok(Some(details)) = backend.operation_details(&wt.path, cancel) {
                used.extend(details.head_name);
                busy = true;
            }
        }
        if !(wt.is_main || wt.bare || shown) {
            linked.push((wt, busy));
        }
    }
    let checked_out: HashSet<&str> = linked
        .iter()
        .filter_map(|(wt, _)| wt.branch_name())
        .collect();

    let branches: Vec<&Ref> = refs
        .iter()
        .filter(|r| r.kind == RefKind::Branch)
        .filter(|r| !used.contains(&r.short_name))
        .filter(|r| !is_shared(r, scope, &refs))
        .collect();
    let mut finished = finished_branches(backend, repo, scope, &branches, &checked_out, cancel)?;
    keep_stack_parents(&mut finished, &children);

    let by_name: HashMap<&str, &Ref> = branches
        .iter()
        .map(|r| (r.short_name.as_str(), *r))
        .collect();
    let mut rows = Vec::new();
    for (wt, busy) in linked {
        let row = worktree_row(backend, repo, wt, busy, &finished, scope.now, cancel)?;
        let Some(mut row) = row else {
            // Not offered: its branch stays with it.
            if let Some(name) = wt.branch_name() {
                finished.remove(name);
            }
            continue;
        };
        let name = wt.branch_name().unwrap_or_default();
        if let (Some(why), Some(r)) = (finished.remove(name), by_name.get(name)) {
            add_branch(&mut row, r, why, &refs, scope);
        }
        rows.push(row);
    }
    for (name, why) in finished {
        let Some(r) = by_name.get(name.as_str()) else {
            continue;
        };
        let mut row = CleanupRow::new(CleanupSection::Finished, why_of(why.0));
        add_branch(&mut row, r, why, &refs, scope);
        rows.push(row);
    }
    add_shelves(&mut rows, shelves, &refs, scope);
    sort_rows(&mut rows);
    Ok(rows)
}

fn why_of(reason: CleanupReason) -> CleanupWhy {
    match reason {
        CleanupReason::Merged => CleanupWhy::Merged,
        CleanupReason::Squashed => CleanupWhy::Squashed,
        CleanupReason::UpstreamGone => CleanupWhy::UpstreamGone,
    }
}

/// Branches others build on: a shared-looking name, one of the bases or
/// what tracks a remote's default branch.
fn is_shared(r: &Ref, scope: &CleanupScope, refs: &[Ref]) -> bool {
    is_shared_branch_name(&r.short_name)
        || scope.bases.contains(&r.short_name)
        || r.upstream
            .as_deref()
            .and_then(|up| split_remote(up, &scope.remotes))
            .is_some_and(|up| up.branch == r.short_name && is_default(&up, refs))
}

pub(super) fn is_default(branch: &RemoteBranch, refs: &[Ref]) -> bool {
    crate::worktrees::default_base(refs, Some(&branch.remote))
        .is_some_and(|base| base == branch.short_name())
}

/// `refs/remotes/origin/topic` split at its remote (the longest that fits).
fn split_remote(full: &str, remotes: &[String]) -> Option<RemoteBranch> {
    let short = full.strip_prefix("refs/remotes/")?;
    remotes
        .iter()
        .filter_map(|remote| {
            let branch = short.strip_prefix(remote.as_str())?.strip_prefix('/')?;
            Some(RemoteBranch {
                remote: remote.clone(),
                branch: branch.to_owned(),
            })
        })
        .max_by_key(|b| b.remote.len())
}

/// The finished ones of `branches`, by name: with commits of their own that
/// a base has (merged, squashed or rebased), or whose upstream is gone. One
/// that is on a base's own line (fast-forwarded into it, or never worked on)
/// counts as merged once it has no worktree and was not used lately.
fn finished_branches(
    backend: &dyn GitBackend,
    repo: &Path,
    scope: &CleanupScope,
    branches: &[&Ref],
    checked_out: &HashSet<&str>,
    cancel: &CancelToken,
) -> Result<BTreeMap<String, Finished>, GitError> {
    let mut out = BTreeMap::new();
    if scope.bases.is_empty() || branches.is_empty() {
        return Ok(out);
    }
    let mut merged: HashSet<String> = HashSet::new();
    let mut line: HashSet<String> = HashSet::new();
    for base in &scope.bases {
        merged.extend(backend.merged_branches(repo, base, cancel)?);
        line.extend(backend.first_parent_line(repo, base, FIRST_PARENT_LIMIT, cancel)?);
    }
    let mut unmerged: Vec<&Ref> = Vec::new();
    for r in branches {
        if !merged.contains(&r.name) {
            unmerged.push(r);
            continue;
        }
        let own = !line.contains(r.commit());
        let used = r.checked_out_at.max(r.committed_at).unwrap_or(0);
        let idle = !checked_out.contains(r.short_name.as_str()) && scope.now - used > IDLE_SECONDS;
        if own || idle {
            out.insert(r.short_name.clone(), (CleanupReason::Merged, 0));
        } else if r.tracking.gone {
            out.insert(r.short_name.clone(), (CleanupReason::UpstreamGone, 0));
        }
    }
    let tips: Vec<String> = unmerged.iter().map(|r| r.name.clone()).collect();
    if tips.is_empty() {
        return Ok(out);
    }
    let content =
        backend.merged_by_content(repo, &scope.bases, &tips, CONTENT_MERGE_LIMIT, cancel)?;
    for (r, content) in unmerged.iter().zip(content) {
        if content.missing == 0 {
            out.insert(r.short_name.clone(), (CleanupReason::Squashed, 0));
        } else if r.tracking.gone {
            let why = (CleanupReason::UpstreamGone, content.missing);
            out.insert(r.short_name.clone(), why);
        }
    }
    Ok(out)
}

/// Leaves out the branches with a branch stacked on them that is not going:
/// it would lose its parent. A stack that landed whole goes whole.
fn keep_stack_parents(
    finished: &mut BTreeMap<String, Finished>,
    children: &HashMap<&str, &[String]>,
) {
    loop {
        let kept: Vec<String> = finished
            .keys()
            .filter(|name| {
                children
                    .get(name.as_str())
                    .is_some_and(|list| list.iter().any(|c| !finished.contains_key(c)))
            })
            .cloned()
            .collect();
        if kept.is_empty() {
            return;
        }
        for name in kept {
            finished.remove(&name);
        }
    }
}

/// The row of linked worktree `wt`, without its branch; `None` when it is
/// neither finished, idle nor missing, or can't be read.
fn worktree_row(
    backend: &dyn GitBackend,
    repo: &Path,
    wt: &Worktree,
    busy: bool,
    finished: &BTreeMap<String, Finished>,
    now: i64,
    cancel: &CancelToken,
) -> Result<Option<CleanupRow>, GitError> {
    let folder = CleanupFolder {
        path: wt.path.clone(),
        missing: wt.prunable.is_some(),
        changed: 0,
        conflicts: 0,
        locked: wt.locked.is_some(),
        on: false,
    };
    if folder.missing {
        let mut row = CleanupRow::new(CleanupSection::Missing, CleanupWhy::Missing);
        row.folder = Some(CleanupFolder { on: true, ..folder });
        return Ok(Some(row));
    }
    if busy {
        return Ok(None);
    }
    let status = match backend.status(&wt.path, cancel) {
        Ok(status) => status,
        Err(err) if err.kind == GitErrorKind::Cancelled => return Err(err),
        // A locked worktree on a drive that is not there, say.
        Err(_) => return Ok(None),
    };
    let changes: Vec<&FileChange> = status
        .changes
        .iter()
        .filter(|c| c.state != FileState::Ignored)
        .collect();
    let folder = CleanupFolder {
        changed: changes.len(),
        conflicts: changes
            .iter()
            .filter(|c| matches!(c.state, FileState::Unmerged(_)))
            .count(),
        ..folder
    };
    let clean = folder.changed == 0 && !folder.locked;
    if let Some((reason, missing)) = wt.branch_name().and_then(|name| finished.get(name)) {
        let mut row = CleanupRow::new(CleanupSection::Finished, why_of(*reason));
        row.folder = Some(CleanupFolder {
            on: clean && *missing == 0,
            ..folder
        });
        return Ok(Some(row));
    }
    let used = last_used(backend, &wt.path, &changes, cancel)?;
    let why = if wt.detached {
        let Some(head) = &wt.head else {
            return Ok(None);
        };
        if backend.unreferenced_count(repo, head, cancel)? > 0 {
            return Ok(None);
        }
        CleanupWhy::Detached
    } else if used.is_some_and(|used| now - used > IDLE_SECONDS) {
        CleanupWhy::Idle
    } else {
        return Ok(None);
    };
    let mut row = CleanupRow::new(CleanupSection::Idle, why);
    row.folder = Some(folder);
    row.since = used;
    Ok(Some(row))
}

/// When the worktree at `path` was last worked in: the newest of its index,
/// its HEAD's reflog and its changed files.
fn last_used(
    backend: &dyn GitBackend,
    path: &Path,
    changes: &[&FileChange],
    cancel: &CancelToken,
) -> Result<Option<i64>, GitError> {
    let git_dir = backend.repo_paths(path, cancel)?.git_dir;
    let mut paths = vec![git_dir.join("index"), git_dir.join("logs").join("HEAD")];
    paths.extend(
        changes
            .iter()
            .take(MAX_DATED_FILES)
            .map(|c| path.join(&c.path)),
    );
    let read = files::metadata_many(&paths)
        .map_err(|err| GitError::file(format!("read {}", path.display()), &err))?;
    Ok(read
        .into_iter()
        .flatten()
        .filter_map(|m| m.modified.and_then(unix_seconds))
        .max())
}

/// Adds branch `r` and its remote branch to `row`. The branch follows its
/// folder: git deletes no branch that is checked out.
fn add_branch(row: &mut CleanupRow, r: &Ref, why: Finished, refs: &[Ref], scope: &CleanupScope) {
    let not_in_base = why.1;
    let on = not_in_base == 0 && row.folder.as_ref().is_none_or(|f| f.on);
    row.branch = Some(CleanupBranch {
        name: r.short_name.clone(),
        oid: r.commit().to_owned(),
        not_in_base,
        on,
    });
    let Some(upstream) = r.upstream.as_deref().filter(|_| !r.tracking.gone) else {
        return;
    };
    // A branch made from `origin/main` tracks it: that one is not its own.
    let tracked = refs.iter().find(|t| t.name == upstream);
    let shared = |b: &RemoteBranch| is_shared_branch_name(&b.branch) || is_default(b, refs);
    let others = refs.iter().any(|o| {
        o.name != r.name && o.kind == RefKind::Branch && o.upstream.as_deref() == Some(upstream)
    });
    let split = split_remote(upstream, &scope.remotes);
    if let (Some(branch), Some(tracked), false) = (split.filter(|b| !shared(b)), tracked, others) {
        let extra = r.tracking.behind;
        row.remote = Some(CleanupRemote {
            on: on && extra == 0 && branch.branch == r.short_name,
            oid: tracked.commit().to_owned(),
            extra,
            branch,
        });
    }
}

/// Puts each shelf of a branch in `rows` there, and gives the ones whose
/// branch is deleted (on no remote either) and the old ones their own rows.
fn add_shelves(rows: &mut Vec<CleanupRow>, list: Vec<Shelf>, refs: &[Ref], scope: &CleanupScope) {
    let mut local: HashSet<&str> = HashSet::new();
    let mut remote: HashSet<String> = HashSet::new();
    for r in refs {
        match r.kind {
            RefKind::Branch => {
                local.insert(&r.short_name);
            }
            _ => remote.extend(split_remote(&r.name, &scope.remotes).map(|b| b.branch)),
        }
    }
    for shelf in list {
        let branch = branch_of(&shelf).map(str::to_owned);
        let mut part = CleanupShelf {
            oid: shelf.oid,
            name: shelf.name,
            files: shelf.files.unwrap_or(0),
            auto: shelf.auto,
            on: false,
        };
        let home = branch.as_deref().and_then(|name| {
            rows.iter_mut()
                .find(|row| row.branch.as_ref().is_some_and(|b| b.name == name))
        });
        if let Some(row) = home {
            row.shelves.push(part);
            continue;
        }
        let gone = branch
            .as_deref()
            .is_some_and(|b| !local.contains(b) && !remote.contains(b));
        let why = if gone {
            CleanupWhy::BranchGone
        } else if scope.now - shelf.time > OLD_SHELF_SECONDS {
            CleanupWhy::Old
        } else {
            continue;
        };
        part.on = gone;
        let mut row = CleanupRow::new(CleanupSection::Shelves, why);
        row.shelves.push(part);
        row.since = Some(shelf.time);
        rows.push(row);
    }
}

/// By section; branches by name, the longest unused worktree and the newest
/// shelf first.
fn sort_rows(rows: &mut [CleanupRow]) {
    rows.sort_by_cached_key(|row| {
        let name = match (&row.branch, &row.folder) {
            (Some(branch), _) => branch.name.to_lowercase(),
            (None, Some(folder)) => folder.path.to_string_lossy().to_lowercase(),
            (None, None) => String::new(),
        };
        let since = row.since.unwrap_or(0);
        let time = match row.section {
            CleanupSection::Idle => since,
            CleanupSection::Shelves => -since,
            _ => 0,
        };
        (row.section, time, name)
    });
}

/// The parts a [`CleanupPick`] names, with what the scan knew of them.
#[derive(Debug, Default)]
pub(super) struct CleanupPlan {
    pub folders: Vec<(WorktreeRemoval, Option<String>)>,
    pub branches: Vec<CleanedBranch>,
    /// With the local branch each belongs to.
    pub remotes: Vec<(RemoteBranch, String, Option<String>)>,
    shelves: Vec<String>,
    shelf_name: Option<String>,
}

impl CleanupPlan {
    fn new(
        rows: &[CleanupRow],
        pick: &CleanupPick,
        upstream: impl Fn(&str) -> Option<RemoteBranch>,
    ) -> Self {
        let mut plan = Self::default();
        for row in rows {
            let name = row.branch.as_ref().map(|b| b.name.clone());
            if let Some(f) = row
                .folder
                .as_ref()
                .filter(|f| pick.folders.contains(&f.path))
            {
                // As asked about, not as scanned: saving unsaved edits changes
                // a folder that was clean then.
                let changed = pick.changed.contains(&f.path);
                let removal = WorktreeRemoval {
                    path: f.path.clone(),
                    force: changed || f.locked,
                    shelve: pick.shelve && changed,
                };
                plan.folders.push((removal, name.clone()));
            }
            if let Some(b) = row
                .branch
                .as_ref()
                .filter(|b| pick.branches.contains(&b.name))
            {
                plan.branches.push(CleanedBranch {
                    name: b.name.clone(),
                    oid: b.oid.clone(),
                    upstream: upstream(&b.name),
                });
            }
            if let Some(r) = &row.remote {
                if pick.remotes.contains(&r.branch.short_name()) {
                    plan.remotes.push((r.branch.clone(), r.oid.clone(), name));
                }
            }
            for shelf in row.shelves.iter().filter(|s| pick.shelves.contains(&s.oid)) {
                plan.shelf_name.get_or_insert_with(|| shelf.name.clone());
                plan.shelves.push(shelf.oid.clone());
            }
        }
        plan
    }

    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
            && self.branches.is_empty()
            && self.remotes.is_empty()
            && self.shelves.is_empty()
    }

    /// What the Git log says it deletes: the branches, else the worktrees,
    /// the remote branches or the shelves.
    fn object(&self) -> Option<Object> {
        let branches: Vec<&str> = self.branches.iter().map(|b| b.name.as_str()).collect();
        let folders: Vec<String> = self
            .folders
            .iter()
            .map(|(f, _)| folder_label(&f.path))
            .collect();
        let remotes: Vec<String> = self.remotes.iter().map(|(r, ..)| r.short_name()).collect();
        Object::many(ObjectKind::Branch, &branches)
            .or_else(|| Object::many(ObjectKind::Worktree, &folders))
            .or_else(|| Object::many(ObjectKind::Branch, &remotes))
            .or_else(|| {
                Some(Object {
                    kind: ObjectKind::Shelf,
                    name: self.shelf_name.clone()?,
                    count: self.shelves.len(),
                })
            })
    }
}

fn folder_label(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

/// The work of [`Runtime::clean_up`]. Fails only when nothing went.
pub(super) fn run_cleanup(
    backend: &dyn GitBackend,
    repo: &Path,
    toplevel: &Path,
    plan: &CleanupPlan,
    removals: &Removals,
    progress: &dyn Fn() -> ProgressSink,
    cancel: &CancelToken,
) -> Result<CleanedUp, GitError> {
    let mut done = CleanedUp::default();
    // Branches whose worktree or remote branch stayed.
    let mut held: HashSet<&str> = HashSet::new();
    for (removal, branch) in &plan.folders {
        match remove_shelving(backend, repo, removal, removals, cancel) {
            Ok(()) => done.folders.push(removal.path.clone()),
            Err(err) => {
                held.extend(branch.as_deref());
                done.failed.push((folder_label(&removal.path), err));
            }
        }
    }
    let going: Vec<_> = plan
        .remotes
        .iter()
        .filter(|(_, _, local)| local.as_deref().is_none_or(|l| !held.contains(l)))
        .collect();
    let mut remotes: Vec<&str> = going.iter().map(|(r, ..)| r.remote.as_str()).collect();
    remotes.sort_unstable();
    remotes.dedup();
    for remote in remotes {
        let targets: Vec<(&RemoteBranch, &str)> = going
            .iter()
            .filter(|(r, ..)| r.remote == remote)
            .map(|(r, oid, _)| (r, oid.as_str()))
            .collect();
        for (target, result) in push_deletes(backend, toplevel, remote, &targets, progress, cancel)
        {
            match result {
                Ok(oid) => done.undo.remotes.push((target.clone(), oid.to_owned())),
                Err(err) => {
                    let local = going.iter().find(|(r, ..)| r == target);
                    held.extend(local.and_then(|(_, _, l)| l.as_deref()));
                    done.failed.push((target.short_name(), err));
                }
            }
        }
    }
    for branch in plan
        .branches
        .iter()
        .filter(|b| !held.contains(b.name.as_str()))
    {
        match delete_unmoved(backend, toplevel, branch, cancel) {
            Ok(()) => done.undo.branches.push(branch.clone()),
            Err(err) => done.failed.push((branch.name.clone(), err)),
        }
    }
    if !plan.shelves.is_empty() {
        match drop_shelves(backend, toplevel, &plan.shelves, cancel) {
            Ok(dropped) => done.undo.shelves = dropped,
            Err(err) => {
                let name = plan.shelf_name.clone().unwrap_or_default();
                done.failed.push((name, err));
            }
        }
    }
    if done.undo.is_empty() && done.folders.is_empty() {
        if let Some((_, err)) = done.failed.into_iter().next() {
            return Err(err);
        }
        return Ok(CleanedUp::default());
    }
    Ok(done)
}

/// Deletes `branch` while it is where the scan saw it.
fn delete_unmoved(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: &CleanedBranch,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let now = backend.resolve(toplevel, &format!("refs/heads/{}", branch.name), cancel)?;
    if now.as_deref() != Some(branch.oid.as_str()) {
        return Err(GitError::new(
            "delete branch",
            GitErrorKind::Stale,
            format!("error: branch '{}' changed since the check", branch.name),
        ));
    }
    let delete = RefOp::DeleteBranch {
        name: branch.name.clone(),
        force: true,
    };
    backend.ref_op(toplevel, &delete, cancel).map(drop)
}

/// Deletes `targets` (each with the commit the last fetch saw it at) on
/// `remote`: in one push, or one by one when that fails, so that one the
/// remote refuses does not keep the others.
fn push_deletes<'a>(
    backend: &dyn GitBackend,
    toplevel: &Path,
    remote: &str,
    targets: &[(&'a RemoteBranch, &'a str)],
    progress: &dyn Fn() -> ProgressSink,
    cancel: &CancelToken,
) -> Vec<(&'a RemoteBranch, Result<&'a str, GitError>)> {
    let push = |targets: &[(&RemoteBranch, &str)]| {
        let spec = AtomicPush {
            remote: remote.to_owned(),
            refspecs: targets
                .iter()
                .map(|(b, _)| format!(":refs/heads/{}", b.branch))
                .collect(),
            leases: targets
                .iter()
                .map(|(b, oid)| (format!("refs/heads/{}", b.branch), (*oid).to_owned()))
                .collect(),
            set_upstream: false,
        };
        backend.sync(toplevel, &SyncOp::PushAtomic(spec), progress(), cancel)
    };
    if targets.len() > 1 && push(targets).is_ok() {
        return targets.iter().map(|(b, oid)| (*b, Ok(*oid))).collect();
    }
    targets
        .iter()
        .map(|(b, oid)| {
            let result = push(&[(*b, *oid)]);
            (
                *b,
                push_deleted(backend, toplevel, b, result, cancel).map(|()| *oid),
            )
        })
        .collect()
}

/// The work of [`Runtime::undo_cleanup`]; what is back already is left, so
/// an undo that failed halfway can run again.
pub(super) fn restore_cleanup(
    backend: &dyn GitBackend,
    toplevel: &Path,
    undo: &CleanupUndo,
    progress: &dyn Fn() -> ProgressSink,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    for branch in &undo.branches {
        branch_delete::restore_branch(backend, toplevel, &branch.name, &branch.oid, cancel)?;
    }
    let present: HashSet<String> = if undo.shelves.is_empty() {
        HashSet::new()
    } else {
        let list = backend.stashes(toplevel, cancel)?;
        list.into_iter().map(|e| e.oid).collect()
    };
    for shelf in undo.shelves.iter().rev() {
        if !present.contains(&shelf.oid) {
            backend.store_shelf(toplevel, &shelf.oid, &shelf.subject, cancel)?;
        }
    }
    let mut remotes: Vec<&str> = undo
        .remotes
        .iter()
        .map(|(r, _)| r.remote.as_str())
        .collect();
    remotes.sort_unstable();
    remotes.dedup();
    for remote in remotes {
        let push = SyncOp::Push(PushSpec {
            remote: remote.to_owned(),
            refspecs: undo
                .remotes
                .iter()
                .filter(|(r, _)| r.remote == remote)
                .map(|(r, oid)| format!("{oid}:refs/heads/{}", r.branch))
                .collect(),
            set_upstream: false,
            force_with_lease: None,
        });
        backend.sync(toplevel, &push, progress(), cancel)?;
    }
    for branch in &undo.branches {
        if let Some(upstream) = &branch.upstream {
            branch_delete::restore_upstream(backend, toplevel, &branch.name, upstream, cancel)?;
        }
    }
    Ok(())
}
