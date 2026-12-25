//! Moving a linked worktree's folder (Move…), finding one moved by hand
//! (Locate…, `git worktree repair`), and undoing a move (UX.md Worktrees).
//!
//! The undo entries belong to the repository, not to the worktree that ran
//! the move: moving the shown worktree reopens it at its new folder, with a
//! new session, and Edit → Undo there still takes the move back.

use std::collections::HashMap;
use std::fs; // fs: local (only on lines marked so)
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::{folder_error, normalize, worktree_refresh, Runtime, WriteReach};
use crate::git::{GitError, GitErrorKind};
use crate::in_use::processes_using;
use crate::jobs::{JobId, JobOutput, JobSpec, RefreshSet};
use crate::library::path_key;
use crate::ops::WorktreeOp;
use crate::undo_order::UndoKind;
use crate::worktrees::free_worktree_path;

pub const MOVE_WORKTREE_JOB_LABEL: &str = "move worktree";
pub const UNDO_MOVE_WORKTREE_JOB_LABEL: &str = "undo move worktree";
pub const LOCATE_WORKTREE_JOB_LABEL: &str = "locate worktree";
/// `git worktree repair` after a repository moved (Home's Change location).
pub const REPAIR_WORKTREES_JOB_LABEL: &str = "repair worktrees";

/// Moves remembered for undo, per repository, and results kept.
const MAX_MOVES: usize = 20;

/// How long a move keeps trying while the folder cannot be renamed.
const MOVE_RETRY: Duration = Duration::from_secs(2);

/// Where a worktree went: a move, its undo or a locate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedWorktree {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Debug, Default)]
pub(super) struct WorktreeMoves {
    /// Finished moves, undos and locates with their job, newest last.
    done: Vec<(JobId, MovedWorktree)>,
    /// Moves that can be undone, per repository (its common dir's key),
    /// newest last, with the job that made each.
    undo: HashMap<String, Vec<(JobId, MovedWorktree)>>,
}

impl WorktreeMoves {
    fn finished(&mut self, job: JobId, moved: &MovedWorktree) {
        self.done.push((job, moved.clone()));
        let excess = self.done.len().saturating_sub(MAX_MOVES);
        self.done.drain(..excess);
    }

    fn push_undo(&mut self, repo: &str, job: JobId, moved: MovedWorktree) {
        let list = self.undo.entry(repo.to_owned()).or_default();
        list.push((job, moved));
        let excess = list.len().saturating_sub(MAX_MOVES);
        list.drain(..excess);
    }
}

pub(super) type SharedMoves = Arc<Mutex<WorktreeMoves>>;

fn lock(moves: &SharedMoves) -> std::sync::MutexGuard<'_, WorktreeMoves> {
    moves.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Runtime {
    /// Moves linked worktree `from` to `to` (`-2`, `-3`… when `to` is
    /// taken, its parent folders made); the result is
    /// [`Runtime::moved_worktree`] and Edit → Undo can take it back
    /// ([`Runtime::undo_worktree_move`]). Run it from another worktree's
    /// session: the moved one's own session watches its folder. A program
    /// running from the folder fails it with [`GitErrorKind::InUse`]
    /// (command `worktree move <from>`), before anything moved.
    pub fn move_worktree(&self, key: &Path, from: &Path, to: &Path) -> Option<JobId> {
        let repo_key = self.repo_key(key)?;
        self.clear_of_unsaved(key, &WriteReach::Worktrees(vec![from.to_path_buf()]))?;
        let (from, to) = (from.to_path_buf(), to.to_path_buf());
        let moves = self.worktree_moves.clone();
        let gone = vec![from.clone()];
        let job = JobSpec::write(
            key,
            MOVE_WORKTREE_JOB_LABEL,
            worktree_refresh(),
            move |ctx| {
                ctx.about(crate::ops::worktree_object(&from));
                let to = free_worktree_path(&to);
                let moved = run_move(ctx.backend(), ctx.repo(), &from, &to, ctx.cancel_token())?;
                let mut moves = lock(&moves);
                moves.finished(ctx.id(), &moved);
                moves.push_undo(&repo_key, ctx.id(), moved.clone());
                Ok(JobOutput::WorktreeMoved(moved))
            },
        );
        Some(self.submit_releasing(gone, job))
    }

    /// Moves the newest move of this repository back (Edit → Undo, the
    /// toast's Undo); refused when its old folder is taken again. `None`
    /// when there is none. A refused or failed undo stays undoable.
    pub fn undo_worktree_move(&self, key: &Path) -> Option<JobId> {
        let repo_key = self.repo_key(key)?;
        let moves = self.worktree_moves.clone();
        self.clear_of_unsaved(key, &WriteReach::UndoMove)?;
        let (made_by, moved) = lock(&moves).undo.get_mut(&repo_key)?.pop()?;
        let gone = vec![moved.to.clone()];
        let job = JobSpec::write(
            key,
            UNDO_MOVE_WORKTREE_JOB_LABEL,
            worktree_refresh(),
            move |ctx| {
                let result = if crate::files::exists(&moved.from) {
                    Err(GitError::new(
                        move_command(&moved.to),
                        GitErrorKind::AlreadyExists,
                        format!("error: {} is taken", moved.from.display()),
                    ))
                } else {
                    run_move(
                        ctx.backend(),
                        ctx.repo(),
                        &moved.to,
                        &moved.from,
                        ctx.cancel_token(),
                    )
                };
                let mut moves = lock(&moves);
                match result {
                    Ok(back) => {
                        moves.finished(ctx.id(), &back);
                        Ok(JobOutput::WorktreeMoved(back))
                    }
                    Err(err) => {
                        moves.push_undo(&repo_key, made_by, moved);
                        Err(err)
                    }
                }
            },
        );
        Some(self.submit_releasing(gone, job))
    }

    /// The move Edit → Undo takes back in the repository of session `key`.
    pub fn newest_worktree_move(&self, key: &Path) -> Option<MovedWorktree> {
        self.newest_move(key).map(|(_, moved)| moved)
    }

    fn newest_move(&self, key: &Path) -> Option<(JobId, MovedWorktree)> {
        let repo_key = self.repo_key(key)?;
        lock(&self.worktree_moves)
            .undo
            .get(&repo_key)?
            .last()
            .cloned()
    }

    /// Whether the move job `job` made can still be undone (a toast's Undo).
    pub fn worktree_move_live(&self, job: JobId) -> bool {
        lock(&self.worktree_moves)
            .undo
            .values()
            .any(|list| list.iter().any(|(id, _)| *id == job))
    }

    /// Where move, undo or locate job `job` put the worktree, once it
    /// finished.
    pub fn moved_worktree(&self, job: JobId) -> Option<MovedWorktree> {
        lock(&self.worktree_moves)
            .done
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, moved)| moved.clone())
    }

    /// The newest undo of session `key` for Edit → Undo: its own stacks'
    /// ([`crate::runtime::RepoState::newest_undo`]'s ids) or
    /// `worktree_move`, whichever came last.
    pub fn newest_undo_id(&self, key: &Path) -> Option<&'static str> {
        let state = self.repos.get(key)?;
        let own = state.newest_undo_entry();
        let moved = self.newest_move(key).map(|(job, _)| job);
        match (own, moved) {
            (Some((_, Some(own_job))), Some(move_job)) if move_job > own_job => {
                Some("worktree_move")
            }
            // A discard's undo that takes back an applied patch says so.
            (Some((UndoKind::Discard, _)), _) if state.newest_discard_is_patch() => {
                Some("apply_patch")
            }
            (Some((kind, _)), _) => Some(kind.id()),
            (None, Some(_)) => Some("worktree_move"),
            (None, None) => None,
        }
    }

    /// Points missing worktree `old` at `picked`, where its folder went
    /// (`git worktree repair`), once `picked` is that worktree: else
    /// [`GitErrorKind::WrongWorktree`] says what it is. The result is
    /// [`Runtime::moved_worktree`].
    pub fn locate_worktree(&self, key: &Path, old: &Path, picked: &Path) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let common = state.paths.as_ref()?.common_dir.clone();
        let (old, picked) = (old.to_path_buf(), normalize(picked));
        let moves = self.worktree_moves.clone();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            LOCATE_WORKTREE_JOB_LABEL,
            worktree_refresh(),
            move |ctx| {
                if let Some(reason) = located_error(&old, &picked, &common) {
                    return Err(GitError::new(
                        format!("worktree repair {}", worktree_text(&picked)),
                        GitErrorKind::WrongWorktree,
                        format!("error: {reason}"),
                    ));
                }
                let repair = WorktreeOp::Repair {
                    paths: vec![picked.clone()],
                };
                ctx.backend()
                    .worktree_op(ctx.repo(), &repair, ctx.cancel_token())?;
                let moved = MovedWorktree {
                    from: old,
                    to: picked,
                };
                lock(&moves).finished(ctx.id(), &moved);
                Ok(JobOutput::WorktreeMoved(moved))
            },
        )))
    }

    /// `git worktree repair` in repository `path` (moved as a whole), so
    /// its linked worktrees find it again; failures are only logged.
    pub(super) fn repair_worktrees(&self, path: &Path) -> JobId {
        self.scheduler.submit(JobSpec::write(
            normalize(path),
            REPAIR_WORKTREES_JOB_LABEL,
            RefreshSet::EMPTY,
            |ctx| {
                let repair = WorktreeOp::Repair { paths: Vec::new() };
                ctx.backend()
                    .worktree_op(ctx.repo(), &repair, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        ))
    }

    /// The key of session `key`'s repository: its common dir.
    fn repo_key(&self, key: &Path) -> Option<String> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        Some(path_key(&state.paths.as_ref()?.common_dir))
    }
}

/// Moves worktree `from` to `to`, unless a program runs from it.
fn run_move(
    backend: &dyn crate::backend::GitBackend,
    repo: &Path,
    from: &Path,
    to: &Path,
    cancel: &crate::git::CancelToken,
) -> Result<MovedWorktree, GitError> {
    let users = processes_using(from);
    if !users.is_empty() {
        let mut err = folder_error(from, GitErrorKind::InUse, &users, None);
        err.command = move_command(from);
        return Err(err);
    }
    // An empty folder picked as the place is the worktree's folder itself
    // (git would move the worktree into it).
    if crate::files::read_dir(to).is_ok_and(|entries| entries.is_empty()) {
        let _ = crate::files::remove_dir_all(to);
    }
    if let Some(parent) = to.parent() {
        crate::files::create_dir_all(parent).map_err(|err| {
            GitError::new(
                move_command(from),
                GitErrorKind::Io,
                format!("error: {}: {err}", parent.display()),
            )
        })?;
    }
    let op = WorktreeOp::Move {
        path: from.to_path_buf(),
        to: to.to_path_buf(),
    };
    // The worktree's own session may have just let go of its folder (its
    // watcher, on Windows): a rename refused meanwhile is tried again.
    let started = Instant::now();
    loop {
        match backend.worktree_op(repo, &op, cancel) {
            Err(err)
                if err.stderr.contains("failed to move")
                    && crate::files::exists(from)
                    && !crate::files::exists(to)
                    && started.elapsed() < MOVE_RETRY
                    && !cancel.is_cancelled() =>
            {
                thread::sleep(Duration::from_millis(100));
            }
            result => break result?,
        }
    }
    Ok(MovedWorktree {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
    })
}

/// The command a failed move reports: `worktree move <from>`, which the UI
/// reads to offer Try again.
fn move_command(from: &Path) -> String {
    format!("worktree move {}", worktree_text(from))
}

fn worktree_text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Why folder `picked` is not linked worktree `old` of the repository whose
/// common dir is `common`, or `None` when it is (its `.git` file names this
/// repository's `worktrees/<id>`, whose `gitdir` names `old`).
///
/// Local only: Locate… picks a folder on this computer.
pub fn located_error(old: &Path, picked: &Path, common: &Path) -> Option<&'static str> {
    let dot_git = picked.join(".git");
    // fs: local (Locate… picks a folder on this computer)
    if dot_git.is_dir() {
        return Some("This folder is a repository, not a worktree");
    }
    // fs: local (Locate… picks a folder on this computer)
    let admin = fs::read_to_string(&dot_git).ok().and_then(|text| {
        let line = text
            .lines()
            .next()?
            .strip_prefix("gitdir:")?
            .trim()
            .to_owned();
        let admin = PathBuf::from(line);
        Some(if admin.is_absolute() {
            admin
        } else {
            picked.join(admin)
        })
    });
    let Some(admin) = admin else {
        return Some("This folder is not a worktree");
    };
    let same = |a: &Path, b: &Path| path_key(&normalize(a)) == path_key(&normalize(b));
    let in_repo = admin
        .parent()
        .filter(|dir| dir.file_name().is_some_and(|name| name == "worktrees"))
        .and_then(Path::parent)
        .is_some_and(|dir| same(dir, common));
    if !in_repo {
        return Some("This folder is a worktree of another repository");
    }
    // fs: local (Locate… picks a folder on this computer)
    let points_at = fs::read_to_string(admin.join("gitdir"))
        .ok()
        .map(|text| PathBuf::from(text.trim()));
    if points_at.is_some_and(|dot| same(&dot, &old.join(".git"))) {
        None
    } else {
        Some("This folder is another worktree of this repository")
    }
}
