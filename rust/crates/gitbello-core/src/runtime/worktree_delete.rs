//! Deleting a worktree's folder, shelving its changes first: every delete
//! (a worktree alone, with its branch, Clean up) goes through
//! [`remove_shelving`].

use super::*;

/// How a delete removes a linked worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeRemoval {
    pub path: PathBuf,
    /// Remove it with changes, a lock or an operation in progress there.
    pub force: bool,
    /// First put its changes (untracked files too, ignored ones not) on an
    /// automatic shelf; nothing is removed when that fails. Edits hidden
    /// with Hide my edits go on one either way: nothing shows them.
    pub shelve: bool,
}

impl WorktreeRemoval {
    /// Removes `path` with whatever it holds when `force`, else only clean.
    pub fn new(path: PathBuf, force: bool) -> Self {
        Self {
            path,
            force,
            shelve: false,
        }
    }

    /// What the job refreshes: a shelf made shows in the stash list.
    pub(super) fn refresh() -> RefreshSet {
        worktree_refresh().with(RefreshKind::Stashes)
    }
}

/// The shelf that keeps a deleted worktree's changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedWorktreeShelf {
    pub oid: String,
    /// Changed files on it.
    pub files: usize,
}

/// The shelves deletes made, by the worktree's normalized path. Kept apart
/// from the jobs' results: a delete that shelved and then left part of the
/// folder failed, and trying again must still name its shelf.
pub(super) type DeletedShelves = Arc<Mutex<HashMap<PathBuf, DeletedWorktreeShelf>>>;

/// What the removals of one runtime share.
#[derive(Clone)]
pub(super) struct Removals {
    pub leftovers: Arc<Mutex<HashSet<PathBuf>>>,
    pub shelves: DeletedShelves,
}

impl Runtime {
    pub(super) fn removals(&self) -> Removals {
        Removals {
            leftovers: self.leftover_worktrees.clone(),
            shelves: self.deleted_shelves.clone(),
        }
    }

    /// The shelf the last delete of the worktree at `path` made, if it
    /// shelved anything.
    pub fn deleted_worktree_shelf(&self, path: &Path) -> Option<DeletedWorktreeShelf> {
        lock(&self.deleted_shelves).get(&normalize(path)).cloned()
    }

    /// Removes a worktree as [`WorktreeOp::Remove`] does, shelving its
    /// changes first when `removal` says so. `keep` (`(name, oid)`) first
    /// keeps commit `oid` as new branch `name` (unless it already is: trying
    /// again after a failure). Label `remove worktree`.
    pub fn delete_worktree(
        &self,
        key: &Path,
        removal: WorktreeRemoval,
        keep: Option<(String, String)>,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key).filter(|s| s.is_ready())?;
        self.clear_of_unsaved(key, &WriteReach::Worktrees(vec![removal.path.clone()]))?;
        let removals = self.removals();
        let refresh = WorktreeRemoval::refresh();
        let gone = vec![removal.path.clone()];
        let job = JobSpec::write(key, REMOVE_WORKTREE_JOB_LABEL, refresh, move |ctx| {
            let (backend, repo, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
            ctx.about(crate::ops::worktree_object(&removal.path));
            let kept = keep.as_ref().map(|(name, _)| name.as_str());
            if let Some((name, oid)) = &keep {
                let full = format!("refs/heads/{name}");
                if backend.resolve(&toplevel, &full, cancel)?.as_deref() != Some(oid.as_str()) {
                    let create = RefOp::CreateBranch {
                        name: name.clone(),
                        start: oid.clone(),
                        checkout: false,
                    };
                    backend.ref_op(&toplevel, &create, cancel)?;
                }
            }
            remove_shelving(backend, repo, &removal, kept, &removals, cancel)
                .map(|()| JobOutput::Done)
        });
        Some(self.submit_releasing(gone, job))
    }
}

/// Removes `removal`'s worktree ([`remove_worktree`]), with its changes on
/// an automatic shelf first when it says so: on its branch, else `kept` (the
/// branch its commits are kept as), else the branch an operation there
/// started from. Edits hidden there are shelved whatever it says, since no
/// status counts them. A folder in use stops it before anything is shelved;
/// when git refuses the removal, the changes go back.
pub(super) fn remove_shelving(
    backend: &dyn GitBackend,
    repo: &Path,
    removal: &WorktreeRemoval,
    kept: Option<&str>,
    removals: &Removals,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let WorktreeRemoval {
        path,
        force,
        shelve,
    } = removal;
    refuse_in_use(path)?;
    let key = normalize(path);
    let leftovers = &removals.leftovers;
    // Trying again on what is left of the folder: its shelf was made then.
    if lock(leftovers).contains(&key) {
        return remove_unused_worktree(backend, repo, path, *force, leftovers, cancel);
    }
    lock(&removals.shelves).remove(&key);
    let hidden = hidden_edits(backend, removal, cancel)?;
    let shelf = if *shelve || !hidden.is_empty() {
        let shelved = shelve_worktree(backend, repo, path, *shelve, &hidden, kept, cancel);
        if shelved.is_err() {
            hide_again(backend, path, &hidden);
        }
        shelved?
    } else {
        None
    };
    let Some(shelf) = shelf else {
        let removed = remove_unused_worktree(backend, repo, path, *force, leftovers, cancel);
        if removed.is_err() {
            hide_again(backend, path, &hidden);
        }
        return removed;
    };
    // Once the changes are shelved, a cancel must not stop halfway.
    let finish = CancelToken::new();
    let removed = remove_unused_worktree(backend, repo, path, *force, leftovers, &finish);
    let refused = removed
        .as_ref()
        .is_err_and(|err| err.kind != GitErrorKind::FolderLeft);
    // The shelf stays when the changes don't go back.
    if refused && backend.restore_shelf(path, &shelf.oid, &finish).is_ok() {
        hide_again(backend, path, &hidden);
        return removed;
    }
    lock(&removals.shelves).insert(key, shelf);
    removed
}

/// The files whose edits are hidden in the worktree `removal` deletes; none
/// when git is about to refuse it for the changes that do show, or when the
/// folder can't be read (it is gone, say).
fn hidden_edits(
    backend: &dyn GitBackend,
    removal: &WorktreeRemoval,
    cancel: &CancelToken,
) -> Result<Vec<PathBuf>, GitError> {
    let path = &removal.path;
    let hidden = match backend.edits_hidden(path, cancel) {
        Ok(hidden) => hidden,
        Err(err) if err.kind == GitErrorKind::Cancelled => return Err(err),
        Err(_) => return Ok(Vec::new()),
    };
    if hidden.is_empty() || removal.force || removal.shelve {
        return Ok(hidden);
    }
    let shown = backend.status(path, cancel)?;
    let dirty = shown.changes.iter().any(|c| c.state != FileState::Ignored);
    Ok(if dirty { Vec::new() } else { hidden })
}

/// Hides the edits of `paths` again after a delete that did not happen; at
/// worst they show in Changes.
fn hide_again(backend: &dyn GitBackend, path: &Path, paths: &[PathBuf]) {
    let _ = backend.set_edits_hidden(path, paths, true, &CancelToken::new());
}

/// Shelves the changes in the worktree at `path`: `all`, or those of its
/// `hidden` files alone (shown again first: git shelves no hidden edit).
/// `None` when there are none.
fn shelve_worktree(
    backend: &dyn GitBackend,
    repo: &Path,
    path: &Path,
    all: bool,
    hidden: &[PathBuf],
    kept: Option<&str>,
    cancel: &CancelToken,
) -> Result<Option<DeletedWorktreeShelf>, GitError> {
    backend.set_edits_hidden(path, hidden, false, cancel)?;
    let status = backend.status(path, cancel)?;
    let files = status
        .changes
        .iter()
        .filter(|c| c.state != FileState::Ignored)
        .filter(|c| all || hidden.contains(&c.path))
        .count();
    if files == 0 {
        return Ok(None);
    }
    // git leaves these where they are without a word: the delete would then
    // take them. An untracked folder listed whole is a repository.
    let left_out = |c: &&FileChange| {
        c.submodule || (c.state == FileState::Untracked && c.path.to_string_lossy().ends_with('/'))
    };
    if let Some(change) = status.changes.iter().filter(|_| all).find(left_out) {
        return Err(GitError::new(
            "shelve",
            GitErrorKind::Other,
            format!(
                "error: '{}' is a repository of its own, and its changes can't be shelved",
                change.path.to_string_lossy().trim_end_matches('/')
            ),
        ));
    }
    // git's own refusal ("could not write index") does not say why.
    if status
        .changes
        .iter()
        .any(|c| matches!(c.state, FileState::Unmerged(_)))
    {
        return Err(GitError::new(
            "shelve",
            GitErrorKind::Conflict,
            "error: changes with conflicts can't be shelved",
        ));
    }
    let key = normalize(path);
    let checked_out = backend
        .worktrees(repo, cancel)?
        .iter()
        .find(|wt| normalize(&wt.path) == key)
        .and_then(|wt| wt.branch_name().map(str::to_owned));
    let branch = match checked_out.or_else(|| kept.map(str::to_owned)) {
        Some(branch) => Some(branch),
        None => backend
            .operation_details(path, cancel)?
            .and_then(|details| details.head_name),
    };
    let folder = path
        .file_name()
        .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
    let message = shelf_message(
        branch.as_deref().unwrap_or("HEAD"),
        &format!("Left when deleting {folder}"),
        true,
    );
    let shelf = if all {
        backend.stash_push(path, &message, cancel)?
    } else {
        backend.shelve(path, hidden, &message, cancel)?
    };
    match shelf {
        Some(oid) => Ok(Some(DeletedWorktreeShelf { oid, files })),
        // Changes git did not take must not go with the folder.
        None => Err(GitError::new(
            "shelve",
            GitErrorKind::Other,
            "error: git shelved nothing, so the worktree stays",
        )),
    }
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
