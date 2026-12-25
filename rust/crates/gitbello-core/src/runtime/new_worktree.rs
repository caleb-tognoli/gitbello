//! The new-worktree flow (UX.md New task): creating a worktree for a new,
//! existing or remote branch, its setup, restoring a shelf in it (Restore in
//! new worktree), and undoing a create.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use super::{
    link_created_branch, normalize, remove_worktree, shelf_refresh, worktree_refresh, RemoteBranch,
    RepoState, Runtime, WriteReach,
};
use crate::action_log::{Object, ObjectKind};
use crate::backend::{GitBackend, ProgressSink};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::jobs::{EventKind, JobId, JobOutput, JobSpec, RefreshKind, RefreshSet};
use crate::library::{library_root, path_key};
use crate::ops::{
    NewWorktree, RefOp, SyncOp, WorktreeOp, WorktreeStart, NEW_TASK_JOB_LABEL,
    RESTORE_SHELF_IN_WORKTREE_JOB_LABEL, UNDO_NEW_WORKTREE_JOB_LABEL, WORKTREE_SETUP_JOB_LABEL,
};
use crate::repo::FileState;
use crate::ssh::{self, Location, LostRequest};
use crate::worktree_setup::{
    self, copy_entries, run_command, stop_lost, HostSetup, SetupOutcome, WorktreeSetup,
    SETUP_COMMAND,
};
use crate::worktrees::free_worktree_path;

/// How long a create waits for its base's fetch before using the remote
/// branch as last fetched.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(5);

/// Creates remembered for undo, per repository.
const MAX_CREATED: usize = 20;

/// A base the create could not fetch: it started from the remote branch
/// as last fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleBase {
    /// `origin/main`.
    pub base: String,
    /// When it was last fetched (Unix seconds), when its reflog says.
    pub fetched_at: Option<i64>,
    /// The fetch took longer than [`FETCH_TIMEOUT`].
    pub timed_out: bool,
    /// git's error, when it failed.
    pub error: String,
}

/// A worktree [`Runtime::create_worktree`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedWorktree {
    /// Where it went (the folder asked for, or `-2`, `-3`… when taken).
    pub path: PathBuf,
    pub branch: String,
    /// The create made the branch, so undo deletes it.
    pub created_branch: bool,
    /// The branch's commit once created, to tell whether it moved since.
    pub tip: String,
    pub stale: Option<StaleBase>,
    /// The shelf restored in it afterwards (Restore in new worktree), which
    /// undo stores back.
    pub restored_shelf: Option<RestoredShelf>,
}

/// A shelf [`Runtime::restore_shelf_in_new_worktree`] restored (and dropped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredShelf {
    pub oid: String,
    /// Its stash message, to store it back.
    pub subject: String,
}

/// Setups whose connection was lost while they ran, by [`path_key`] of their
/// worktree.
pub(super) type LostSetups = Arc<Mutex<HashMap<String, LostRequest>>>;

/// How long an undo waits for the setup it stopped: a host gets
/// [`crate::ssh`]'s cancel grace, and a little more.
const SETUP_STOP: Duration = Duration::from_secs(12);

#[derive(Debug, Default)]
pub(super) struct NewWorktreeState {
    /// Finished creates, newest last, with their job.
    created: Vec<(JobId, CreatedWorktree)>,
    /// Running setups by [`path_key`] of their worktree; the `Weak` ends
    /// with the job's work (or when it never starts).
    setups: HashMap<String, (JobId, Weak<()>)>,
    /// Running restores in created worktrees: the worktree's [`path_key`]
    /// and the shelf.
    restores: HashMap<JobId, (String, RestoredShelf)>,
}

impl RepoState {
    /// What create job `job` made, once it finished.
    pub fn created_worktree(&self, job: JobId) -> Option<&CreatedWorktree> {
        self.new_worktree
            .created
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, c)| c)
    }

    /// Whether the worktree at `path` came from a create that can be undone.
    pub fn can_undo_create(&self, path: &Path) -> bool {
        self.created_at(path).is_some()
    }

    /// Whether a setup runs in the worktree at `path`.
    pub fn setup_running(&self, path: &Path) -> bool {
        self.new_worktree.setups.contains_key(&path_key(path))
    }

    fn created_at(&self, path: &Path) -> Option<&CreatedWorktree> {
        let key = path_key(&normalize(path));
        self.new_worktree
            .created
            .iter()
            .rev()
            .map(|(_, c)| c)
            .find(|c| path_key(&normalize(&c.path)) == key)
    }

    /// `origin/topic` as a remote and a branch, when it names a
    /// remote-tracking branch of a configured remote (the longest remote
    /// name wins) and no local branch has that name.
    fn remote_branch(&self, short: &str) -> Option<RemoteBranch> {
        if self.branch(short).is_some() {
            return None;
        }
        let remote = self
            .remotes()
            .iter()
            .filter(|r| short.len() > r.len() + 1)
            .filter(|r| short.starts_with(r.as_str()) && short[r.len()..].starts_with('/'))
            .max_by_key(|r| r.len())?;
        Some(RemoteBranch {
            remote: remote.clone(),
            branch: short[remote.len() + 1..].to_owned(),
        })
    }

    /// The library entry this repository is listed under.
    fn library_key(&self) -> Option<PathBuf> {
        Some(library_root(
            self.toplevel.as_deref()?,
            self.paths.as_ref()?,
        ))
    }
}

impl Runtime {
    /// The new-worktree flow (UX.md New task) as one job: fetch the
    /// remote branch it starts from (falling back to the one last fetched
    /// when that fails or takes over [`FETCH_TIMEOUT`]), then add the
    /// worktree in the first free folder. A failure rolls back what was
    /// created. The result is [`RepoState::created_worktree`]; the caller
    /// shows the worktree and starts its setup. Label [`NEW_TASK_JOB_LABEL`].
    pub fn create_worktree(&self, key: &Path, request: NewWorktree) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let fetch = match &request.start {
            WorktreeStart::NewBranch { base } => state.remote_branch(base),
            WorktreeStart::Remote { upstream } => state.remote_branch(upstream),
            WorktreeStart::Existing => None,
        };
        // A new branch from a local branch sits on it (stacked branches).
        let parent = match &request.start {
            WorktreeStart::NewBranch { base } => state.created_parent(base),
            _ => None,
        };
        let timeout = self.fetch_timeout;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            NEW_TASK_JOB_LABEL,
            worktree_refresh(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, request.branch.as_str()));
                let progress = Box::new(ctx.progress_sink());
                let fetch = fetch.map(|f| (f, timeout));
                create_job(
                    ctx.backend(),
                    ctx.repo(),
                    &request,
                    fetch,
                    progress,
                    ctx.cancel_token(),
                )
                .map(|created| {
                    if let Some(parent) = parent.filter(|_| created.created_branch) {
                        let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                        link_created_branch(backend, ctx.repo(), &created.branch, &parent, cancel);
                    }
                    JobOutput::WorktreeCreated(Box::new(created))
                })
            },
        )))
    }

    /// How long creates wait for their base's fetch ([`FETCH_TIMEOUT`]).
    pub fn set_fetch_timeout(&mut self, timeout: Duration) {
        self.fetch_timeout = timeout;
    }

    /// What new worktrees of the repository at `key` get (empty when it
    /// has no setup or is not in the library).
    pub fn worktree_setup(&self, key: &Path) -> WorktreeSetup {
        self.repos
            .get(key)
            .and_then(RepoState::library_key)
            .and_then(|root| self.library.get(&root))
            .map(|entry| entry.setup.clone())
            .unwrap_or_default()
    }

    /// Sets what new worktrees of the repository at `key` get, adding it to
    /// the library if needed. Returns whether it changed.
    pub fn set_worktree_setup(&mut self, key: &Path, setup: WorktreeSetup) -> bool {
        let Some(root) = self.repos.get(key).and_then(RepoState::library_key) else {
            return false;
        };
        let added = self.library.add(&root, crate::library::now());
        let changed = self.library.set_setup(&root, setup) || added;
        self.library_changed(changed)
    }

    /// Whether commits made in the repository at `key` (any of its
    /// worktrees) are signed off.
    pub fn sign_off(&self, key: &Path) -> bool {
        self.repos
            .get(key)
            .and_then(RepoState::library_key)
            .and_then(|root| self.library.get(&root))
            .is_some_and(|entry| entry.sign_off)
    }

    /// Sets whether commits made in the repository at `key` are signed off,
    /// adding it to the library if needed. Returns whether it changed.
    pub fn set_sign_off(&mut self, key: &Path, on: bool) -> bool {
        let Some(root) = self.repos.get(key).and_then(RepoState::library_key) else {
            return false;
        };
        let added = self.library.add(&root, crate::library::now());
        let changed = self.library.set_sign_off(&root, on) || added;
        self.library_changed(changed)
    }

    /// Runs the repository's setup in new worktree `path`: the main
    /// worktree's untracked files its patterns match are copied (keeping
    /// files already there), then its command runs there. It runs beside
    /// other jobs, so a long install never holds up the repository, and
    /// [`Runtime::undo_new_worktree`] cancels it. `None` when there is no
    /// setup. Label [`WORKTREE_SETUP_JOB_LABEL`]; a failed command's error
    /// holds its output.
    pub fn run_worktree_setup(&mut self, key: &Path, path: &Path) -> Option<JobId> {
        let setup = self.worktree_setup(key);
        if setup.is_empty() {
            return None;
        }
        let state = self.repos.get_mut(key).filter(|s| s.is_ready())?;
        let main = state.main_worktree()?.to_path_buf();
        // Never copy a worktree (`.worktrees/` matched) into another.
        let worktrees: Vec<PathBuf> = state
            .worktrees
            .iter()
            .flatten()
            .filter(|wt| !wt.is_main)
            .map(|wt| normalize(&wt.path))
            .chain([normalize(path)])
            .collect();
        let target = path.to_path_buf();
        if let Some(location) = Location::parse(path) {
            // Run again on a host that just dropped connects at once.
            ssh::retry(&location.host);
        }
        let running = Arc::new(());
        let ended = Arc::downgrade(&running);
        let lost = Arc::clone(&self.lost_setups);
        let job = self.scheduler.submit(
            JobSpec::read(key, WORKTREE_SETUP_JOB_LABEL, move |ctx| {
                let _running = running;
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                setup_job(backend, &main, &target, &worktrees, &setup, &lost, cancel)
                    .map(|outcome| JobOutput::WorktreeSetupDone(Box::new(outcome)))
                    .map_err(|mut error| {
                        if !error.command.starts_with(SETUP_COMMAND) {
                            error.command = worktree_setup::label(&error.command);
                        }
                        error
                    })
            })
            .refreshing(RefreshSet::EMPTY.with(RefreshKind::WorktreeBadges))
            // Quitting stops the setup command and what it started.
            .finishing(),
        );
        state
            .new_worktree
            .setups
            .insert(path_key(path), (job, ended));
        Some(job)
    }

    /// Restores shelf `oid` in the worktree at `path`, which a create made
    /// (Restore in new worktree), and drops it on success. Undoing the create
    /// then stores the shelf back. `None` when the worktree came from no
    /// create here or the shelf is unknown. Label
    /// [`RESTORE_SHELF_IN_WORKTREE_JOB_LABEL`].
    pub fn restore_shelf_in_new_worktree(
        &mut self,
        key: &Path,
        path: &Path,
        oid: &str,
    ) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        state.created_at(path)?;
        let shelf = state.shelves.iter().find(|s| s.oid == oid)?;
        let restored = RestoredShelf {
            oid: shelf.oid.clone(),
            subject: shelf.subject.clone(),
        };
        let (target, oid) = (path.to_path_buf(), oid.to_owned());
        let job = self.scheduler.submit(JobSpec::write(
            key,
            RESTORE_SHELF_IN_WORKTREE_JOB_LABEL,
            shelf_refresh(),
            move |ctx| {
                ctx.about(crate::ops::worktree_object(&target));
                ctx.backend()
                    .restore_shelf(&target, &oid, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        ));
        let state = self.repos.get_mut(key)?;
        let entry = (path_key(&normalize(path)), restored);
        state.new_worktree.restores.insert(job, entry);
        Some(job)
    }

    /// Undoes the create of the worktree at `path`: stops its setup, then
    /// deletes the worktree (setup's untracked files included) and the
    /// branch if the create made it. Refused, with nothing deleted, once the
    /// worktree has changes to tracked files or its branch moved. A shelf
    /// restored in it goes back on the stash first; then the worktree may
    /// hold that shelf's changes, and nothing else (but other untracked
    /// files). Label
    /// [`UNDO_NEW_WORKTREE_JOB_LABEL`].
    pub fn undo_new_worktree(&mut self, key: &Path, path: &Path) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let created = state.created_at(path)?.clone();
        self.clear_of_unsaved(key, &WriteReach::Worktrees(vec![path.to_path_buf()]))?;
        let setup = state.new_worktree.setups.get(&path_key(path)).cloned();
        if let Some((job, _)) = &setup {
            self.scheduler.cancel(*job);
        }
        let lost = Arc::clone(&self.lost_setups);
        let leftovers = self.leftover_worktrees.clone();
        let gone = vec![created.path.clone()];
        let job = JobSpec::write(
            key,
            UNDO_NEW_WORKTREE_JOB_LABEL,
            worktree_refresh(),
            move |ctx| {
                let (backend, repo, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
                if let Some((_, running)) = &setup {
                    wait_for_end(running, cancel);
                }
                stop_lost_setup(&lost, &created.path)?;
                undo_job(backend, repo, &created, &leftovers, cancel)
                    .map(|()| JobOutput::WorktreeUndone(created.path.clone()))
            },
        );
        Some(self.submit_releasing(gone, job))
    }

    /// Handles the create, setup and undo jobs' results; the job events
    /// themselves still go out.
    pub(super) fn apply_new_worktree_event(
        state: &mut RepoState,
        job: JobId,
        label: &str,
        kind: &EventKind,
    ) {
        let finished = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
        match label {
            NEW_TASK_JOB_LABEL => {
                if let EventKind::Finished(Ok(JobOutput::WorktreeCreated(created))) = kind {
                    let list = &mut state.new_worktree.created;
                    list.push((job, created.as_ref().clone()));
                    let excess = list.len().saturating_sub(MAX_CREATED);
                    list.drain(..excess);
                }
            }
            WORKTREE_SETUP_JOB_LABEL if finished => {
                state.new_worktree.setups.retain(|_, (id, _)| *id != job);
            }
            RESTORE_SHELF_IN_WORKTREE_JOB_LABEL if finished => {
                let restore = state.new_worktree.restores.remove(&job);
                if let (Some((path, shelf)), EventKind::Finished(Ok(_))) = (restore, kind) {
                    let created = state
                        .new_worktree
                        .created
                        .iter_mut()
                        .rev()
                        .map(|(_, c)| c)
                        .find(|c| path_key(&normalize(&c.path)) == path);
                    if let Some(created) = created {
                        created.restored_shelf = Some(shelf);
                    }
                }
            }
            UNDO_NEW_WORKTREE_JOB_LABEL => {
                if let EventKind::Finished(Ok(JobOutput::WorktreeUndone(path))) = kind {
                    let key = path_key(&normalize(path));
                    state
                        .new_worktree
                        .created
                        .retain(|(_, c)| path_key(&normalize(&c.path)) != key);
                }
            }
            _ => {}
        }
    }
}

/// The work of [`Runtime::create_worktree`].
fn create_job(
    backend: &dyn GitBackend,
    repo: &Path,
    request: &NewWorktree,
    fetch: Option<(RemoteBranch, Duration)>,
    progress: ProgressSink,
    cancel: &CancelToken,
) -> Result<CreatedWorktree, GitError> {
    let branch = request.branch.clone();
    let branch_ref = format!("refs/heads/{branch}");
    let exists = backend.resolve(repo, &branch_ref, cancel)?.is_some();
    match (&request.start, exists) {
        (WorktreeStart::Existing, false) => {
            return Err(GitError::new(
                "worktree add",
                GitErrorKind::Other,
                format!("error: branch '{branch}' not found"),
            ))
        }
        (WorktreeStart::NewBranch { .. } | WorktreeStart::Remote { .. }, true) => {
            return Err(GitError::new(
                "worktree add",
                GitErrorKind::AlreadyExists,
                format!("a branch named '{branch}' already exists"),
            ))
        }
        _ => {}
    }
    let stale = match &fetch {
        Some((remote, timeout)) => fetch_base(backend, repo, remote, *timeout, progress, cancel)?,
        None => None,
    };
    // Never fetched and the fetch failed: nothing to start from.
    if let (Some(stale), Some((remote, _))) = (&stale, &fetch) {
        if backend
            .resolve(repo, &remote.tracking_ref(), cancel)?
            .is_none()
        {
            let error = if stale.timed_out {
                format!("error: fetching {} took too long", stale.base)
            } else {
                stale.error.clone()
            };
            return Err(GitError::new(
                "fetch",
                GitErrorKind::classify("", &error),
                error,
            ));
        }
    }
    let path = free_worktree_path(&request.path);
    let (start, upstream) = match &request.start {
        WorktreeStart::NewBranch { base } => (Some(base.clone()), None),
        WorktreeStart::Existing => (None, None),
        WorktreeStart::Remote { upstream } => (Some(upstream.clone()), Some(upstream.clone())),
    };
    let created_branch = start.is_some();
    let add = WorktreeOp::Add {
        path: path.clone(),
        branch: branch.clone(),
        start,
    };
    let added = backend.worktree_op(repo, &add, cancel).and_then(|()| {
        let Some(upstream) = upstream else {
            return Ok(());
        };
        let track = RefOp::SetUpstream {
            branch: branch.clone(),
            upstream: Some(upstream),
        };
        backend.ref_op(repo, &track, cancel)
    });
    if let Err(err) = added {
        roll_back(backend, repo, &path, &branch, created_branch);
        return Err(err);
    }
    let tip = backend
        .resolve(repo, &branch_ref, cancel)?
        .unwrap_or_default();
    Ok(CreatedWorktree {
        path,
        branch,
        created_branch,
        tip,
        stale,
        restored_shelf: None,
    })
}

/// Removes what a failed create made: the worktree if git registered it,
/// and the branch if the create made it.
fn roll_back(backend: &dyn GitBackend, repo: &Path, path: &Path, branch: &str, created: bool) {
    // Rolling back must not be cut short by a cancel.
    let restore = CancelToken::new();
    // git reports resolved paths (no symlinks or short names): compare those.
    let target = normalize(path);
    let registered = backend
        .worktrees(repo, &restore)
        .is_ok_and(|list| list.iter().any(|wt| normalize(&wt.path) == target));
    if registered {
        let remove = WorktreeOp::Remove {
            path: path.to_path_buf(),
            force: true,
        };
        let _ = backend.worktree_op(repo, &remove, &restore);
    }
    let branch_ref = format!("refs/heads/{branch}");
    if created
        && backend
            .resolve(repo, &branch_ref, &restore)
            .is_ok_and(|b| b.is_some())
    {
        let delete = RefOp::DeleteBranch {
            name: branch.to_owned(),
            force: true,
        };
        let _ = backend.ref_op(repo, &delete, &restore);
    }
}

/// Fetches the branch a create starts from. A failure, or a fetch that
/// takes longer than `timeout`, leaves the remote branch as last fetched
/// and says so; only a cancel stops the create.
fn fetch_base(
    backend: &dyn GitBackend,
    repo: &Path,
    remote: &RemoteBranch,
    timeout: Duration,
    progress: ProgressSink,
    cancel: &CancelToken,
) -> Result<Option<StaleBase>, GitError> {
    let token = CancelToken::new();
    let done = AtomicBool::new(false);
    let timed_out = AtomicBool::new(false);
    let fetch = SyncOp::FetchBranch {
        remote: remote.remote.clone(),
        branch: remote.branch.clone(),
    };
    // A sign-in the fetch asks for does not count against its time.
    let prompts = crate::askpass::current();
    let result = thread::scope(|scope| {
        scope.spawn(|| {
            let mut start = Instant::now();
            while !done.load(Ordering::Acquire) {
                if cancel.is_cancelled() {
                    token.cancel();
                    return;
                }
                if prompts
                    .as_ref()
                    .is_some_and(crate::askpass::ScopeRef::asking)
                {
                    start = Instant::now();
                }
                if start.elapsed() >= timeout {
                    timed_out.store(true, Ordering::Release);
                    token.cancel();
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        let result = backend.sync(repo, &fetch, progress, &token);
        done.store(true, Ordering::Release);
        result
    });
    let error = match result {
        Ok(()) => return Ok(None),
        Err(err) if cancel.is_cancelled() => return Err(err),
        Err(err) => err,
    };
    let timed_out = timed_out.load(Ordering::Acquire);
    let fetched_at = backend
        .ref_updated_at(repo, &remote.tracking_ref(), cancel)
        .ok()
        .flatten();
    Ok(Some(StaleBase {
        base: remote.short_name(),
        fetched_at,
        timed_out,
        error: if timed_out {
            String::new()
        } else {
            error.stderr.trim().to_owned()
        },
    }))
}

/// The work of [`Runtime::run_worktree_setup`].
fn setup_job(
    backend: &dyn GitBackend,
    main: &Path,
    target: &Path,
    worktrees: &[PathBuf],
    setup: &WorktreeSetup,
    lost: &LostSetups,
    cancel: &CancelToken,
) -> Result<SetupOutcome, GitError> {
    stop_lost_setup(lost, target)?;
    let mut entries: Vec<PathBuf> = Vec::new();
    if !setup.copy.is_empty() {
        entries = backend.untracked_by_patterns(main, &setup.copy, cancel)?;
        entries.retain(|entry| {
            let full = normalize(&main.join(entry));
            !worktrees
                .iter()
                .any(|wt| wt.starts_with(&full) || full.starts_with(wt))
        });
    }
    let mut outcome = SetupOutcome::default();
    if entries.is_empty() && setup.command.is_empty() {
        return Ok(outcome);
    }
    if let (Some(from), Some(to)) = (Location::parse(main), Location::parse(target)) {
        return on_host(&to, lost, target, cancel, |host| {
            if !entries.is_empty() {
                outcome.copied = host.copy(&from, &to, &entries, cancel)?;
            }
            if !setup.command.is_empty() {
                outcome.output = host.command(&to, &setup.command, cancel)?;
            }
            Ok(outcome)
        });
    }
    outcome.copied = copy_entries(main, target, &entries, cancel)?;
    if !setup.command.is_empty() {
        outcome.output = run_command(target, &setup.command, cancel)?;
    }
    Ok(outcome)
}

/// Runs `work` in a session of its own on the host of worktree `target`,
/// and keeps in `lost` what a dropped connection may have left running.
fn on_host<T>(
    location: &Location,
    lost: &LostSetups,
    target: &Path,
    cancel: &CancelToken,
    work: impl FnOnce(&mut HostSetup) -> Result<T, GitError>,
) -> Result<T, GitError> {
    let mut host = HostSetup::open(location, cancel)?;
    let result = work(&mut host);
    if let Some(request) = host.take_lost() {
        lost.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path_key(&normalize(target)), request);
    }
    result
}

/// Stops what an earlier setup of worktree `path` may still run on its host.
fn stop_lost_setup(lost: &LostSetups, path: &Path) -> Result<(), GitError> {
    let key = path_key(&normalize(path));
    let lock = || lost.lock().unwrap_or_else(PoisonError::into_inner);
    let request = lock().get(&key).cloned();
    if let Some(request) = request {
        stop_lost(&request)?;
        lock().remove(&key);
    }
    Ok(())
}

/// Waits for a setup that was just stopped, at most [`SETUP_STOP`].
fn wait_for_end(running: &Weak<()>, cancel: &CancelToken) {
    let started = Instant::now();
    while running.strong_count() > 0 && started.elapsed() < SETUP_STOP && !cancel.is_cancelled() {
        thread::sleep(Duration::from_millis(20));
    }
}

/// The work of [`Runtime::undo_new_worktree`].
fn undo_job(
    backend: &dyn GitBackend,
    repo: &Path,
    created: &CreatedWorktree,
    leftovers: &Mutex<HashSet<PathBuf>>,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let refuse = |kind, message: &str| GitError::new("undo new worktree", kind, message);
    if let Some(shelf) = &created.restored_shelf {
        if crate::files::exists(created.path.join(".git"))
            && !backend.worktree_holds_shelf(&created.path, &shelf.oid, cancel)?
        {
            return Err(refuse(
                GitErrorKind::LocalChanges,
                "error: the worktree changed since the shelf was restored",
            ));
        }
    } else if crate::files::exists(created.path.join(".git")) {
        let status = backend.status(&created.path, cancel)?;
        let edited = status
            .changes
            .iter()
            .any(|c| !matches!(c.state, FileState::Untracked | FileState::Ignored));
        if edited {
            return Err(refuse(
                GitErrorKind::LocalChanges,
                "error: the worktree has changes to tracked files",
            ));
        }
    }
    let branch_ref = format!("refs/heads/{}", created.branch);
    let tip = backend.resolve(repo, &branch_ref, cancel)?;
    if created.created_branch && tip.as_deref().is_some_and(|t| t != created.tip) {
        return Err(refuse(
            GitErrorKind::Other,
            &format!("error: branch '{}' has new commits", created.branch),
        ));
    }
    if let Some(shelf) = &created.restored_shelf {
        // Back on the stash before its changes go with the worktree.
        backend.store_shelf(repo, &shelf.oid, &shelf.subject, cancel)?;
    }
    // A setup just stopped may still hold files for a moment (Windows).
    let mut tries = 0;
    loop {
        match remove_worktree(backend, repo, &created.path, true, leftovers, cancel) {
            Ok(()) => break,
            Err(err) if err.kind == GitErrorKind::InUse && tries < 20 => {
                tries += 1;
                thread::sleep(Duration::from_millis(100));
            }
            // Already gone (deleted by hand): the branch can still go.
            Err(err) if err.stderr.contains("is not a working tree") => break,
            Err(err) => return Err(err),
        }
    }
    if created.created_branch && tip.is_some() {
        let delete = RefOp::DeleteBranch {
            name: created.branch.clone(),
            force: true,
        };
        backend.ref_op(repo, &delete, cancel)?;
    }
    Ok(())
}
