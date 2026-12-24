//! Shelf operations over a branch's shelves (docs/SHELF_OPERATIONS.md):
//! shelves follow a branch renamed in gitbello (and back on its undo), a
//! shelf moves to another branch, and several are dropped in one step (for
//! Clean up, [`cleanup`]).
//!
//! Every move is Rename shelf's re-store ([`GitBackend::rename_shelf`]):
//! the stash commit stays, so the shelf keeps its date and contents, and
//! only its message changes. A re-store puts the shelf at `stash@{0}`.

use super::*;

/// The follow-up of a branch rename: the branch's shelves re-stored under
/// the new name.
pub const MOVE_SHELVES_JOB_LABEL: &str = "move shelves";
pub const MOVE_SHELF_JOB_LABEL: &str = "move shelf";
pub const UNDO_SHELF_MOVE_JOB_LABEL: &str = "undo shelf move";
pub const UNDO_RENAME_BRANCH_JOB_LABEL: &str = "undo rename branch";

/// Renames and moves remembered for undo, per repository.
pub const MAX_SHELF_OPS_UNDO: usize = 20;
/// A shelf older than this is old.
pub const OLD_SHELF_SECONDS: i64 = 90 * 24 * 60 * 60;

/// A branch renamed from `old` to `new`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchRename {
    pub old: String,
    pub new: String,
}

/// A shelf moved from branch `from` to `to`; storing it again with
/// `subject` (its message before the move) undoes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedShelf {
    pub oid: String,
    pub from: Option<String>,
    pub to: String,
    pub subject: String,
}

/// A shelf dropped by [`drop_shelves`]; storing `oid` again
/// with `subject` brings it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedShelf {
    pub oid: String,
    pub subject: String,
}

#[derive(Debug, Default)]
pub(super) struct ShelfOpsState {
    /// Renames made in gitbello, newest last, for undo.
    renames: Vec<BranchRename>,
    /// Shelf moves, newest last, for undo.
    moves: Vec<MovedShelf>,
}

impl RepoState {
    /// Whether the rename of `old` to `new` made in gitbello can be undone.
    pub fn can_undo_rename_branch(&self, old: &str, new: &str) -> bool {
        self.shelf_ops
            .renames
            .iter()
            .any(|r| r.old == old && r.new == new)
    }

    /// Whether the last move of shelf `oid` can be undone.
    pub fn can_undo_shelf_move(&self, oid: &str) -> bool {
        self.shelf_ops.moves.iter().any(|m| m.oid == oid)
    }
}

impl Runtime {
    /// Moves shelf `oid` to `branch` (its commit, date and automatic flag
    /// kept); [`Runtime::undo_shelf_move`] moves it back. `None` when the
    /// shelf is unknown or already on `branch`. Label
    /// [`MOVE_SHELF_JOB_LABEL`].
    pub fn move_shelf(&self, key: &Path, oid: &str, branch: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let shelf = self.repos.get(key)?.shelves.iter().find(|s| s.oid == oid)?;
        if branch.is_empty() || shelf.branch.as_deref() == Some(branch) {
            return None;
        }
        let (oid, to) = (oid.to_owned(), branch.to_owned());
        let shown = shelf.name.clone();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            MOVE_SHELF_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Stashes),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Shelf, shown));
                move_one_shelf(ctx.backend(), &toplevel, &oid, &to, ctx.cancel_token())
                    .map(|moved| JobOutput::ShelfMoved(Box::new(moved)))
            },
        )))
    }

    /// Moves shelf `oid` back to the branch its last move took it from;
    /// refused as stale when it has moved since or is gone. Label
    /// [`UNDO_SHELF_MOVE_JOB_LABEL`].
    pub fn undo_shelf_move(&self, key: &Path, oid: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let moved = self
            .repos
            .get(key)?
            .shelf_ops
            .moves
            .iter()
            .rev()
            .find(|m| m.oid == oid)?
            .clone();
        let shown = self
            .repos
            .get(key)?
            .logged_shelves(std::slice::from_ref(&moved.oid));
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_SHELF_MOVE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Stashes),
            move |ctx| {
                ctx.about(shown);
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let shelf = find_shelf(backend, &toplevel, &moved.oid, cancel)?;
                if shelf.branch.as_deref() != Some(moved.to.as_str()) {
                    return Err(stale(format!(
                        "the shelf “{}” is no longer on {}",
                        shelf.name, moved.to
                    )));
                }
                backend.rename_shelf(&toplevel, &moved.oid, &moved.subject, cancel)?;
                Ok(JobOutput::ShelfMoveUndone(Box::new(moved)))
            },
        )))
    }

    /// Renames branch `new` back to `old` after a rename made in gitbello;
    /// the shelves follow back. Refused when `old` exists again or `new`
    /// is gone. Label [`UNDO_RENAME_BRANCH_JOB_LABEL`].
    pub fn undo_rename_branch(&self, key: &Path, old: &str, new: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let rename = self
            .repos
            .get(key)?
            .shelf_ops
            .renames
            .iter()
            .rev()
            .find(|r| r.old == old && r.new == new)?
            .clone();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_RENAME_BRANCH_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, rename.old.as_str()));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let exists = |name: &str| {
                    backend
                        .resolve(&toplevel, &format!("refs/heads/{name}"), cancel)
                        .map(|oid| oid.is_some())
                };
                if exists(&rename.old)? {
                    return Err(stale(format!("a branch named {} exists again", rename.old)));
                }
                if !exists(&rename.new)? {
                    return Err(stale(format!("the branch {} is gone", rename.new)));
                }
                let back = RefOp::RenameBranch {
                    old: rename.new.clone(),
                    new: rename.old.clone(),
                };
                backend.ref_op(&toplevel, &back, cancel)?;
                Ok(JobOutput::BranchRenameUndone(Box::new(rename)))
            },
        )))
    }

    /// Re-stores every shelf of branch `from` under `to` (the follow-up of
    /// a rename made in gitbello and of its undo).
    fn follow_rename(&self, key: &Path, from: String, to: String) {
        let Some(toplevel) = self.toplevel_of(key) else {
            return;
        };
        self.scheduler.submit(JobSpec::write(
            key,
            MOVE_SHELVES_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Stashes),
            move |ctx| {
                move_branch_shelves(ctx.backend(), &toplevel, &from, &to, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        ));
    }

    /// Handles the results of the shelf operations and of a branch rename
    /// made in gitbello (which starts the shelves' follow-up).
    pub(super) fn apply_shelf_ops_event(&mut self, kind: &EventKind, repo: &Path) {
        let mut follow = None;
        {
            let Some(state) = self.repos.get_mut(repo) else {
                return;
            };
            let ops = &mut state.shelf_ops;
            let EventKind::Finished(Ok(output)) = kind else {
                return;
            };
            match output {
                JobOutput::BranchRenamed(rename) => {
                    remember(&mut ops.renames, rename.as_ref().clone());
                    follow = Some((rename.old.clone(), rename.new.clone()));
                }
                JobOutput::BranchRenameUndone(rename) => {
                    if let Some(at) = ops.renames.iter().rposition(|r| r == rename.as_ref()) {
                        ops.renames.remove(at);
                    }
                    follow = Some((rename.new.clone(), rename.old.clone()));
                }
                JobOutput::ShelfMoved(moved) => remember(&mut ops.moves, moved.as_ref().clone()),
                JobOutput::ShelfMoveUndone(moved) => {
                    if let Some(at) = ops.moves.iter().rposition(|m| m == moved.as_ref()) {
                        ops.moves.remove(at);
                    }
                }
                _ => {}
            }
            // Nothing to move when no known shelf is on the old branch.
            if let Some((from, _)) = &follow {
                if !state
                    .shelves
                    .iter()
                    .any(|s| s.branch.as_deref() == Some(from.as_str()))
                {
                    follow = None;
                }
            }
        }
        if let Some((from, to)) = follow {
            self.follow_rename(repo, from, to);
        }
    }
}

fn remember<T>(list: &mut Vec<T>, item: T) {
    list.push(item);
    let excess = list.len().saturating_sub(MAX_SHELF_OPS_UNDO);
    list.drain(..excess);
}

fn stale(message: String) -> GitError {
    GitError::new("shelf", GitErrorKind::Stale, message)
}

/// Shelf `oid` as the stash list has it now.
fn find_shelf(
    backend: &dyn GitBackend,
    repo: &Path,
    oid: &str,
    cancel: &CancelToken,
) -> Result<Shelf, GitError> {
    shelves(&backend.stashes(repo, cancel)?)
        .into_iter()
        .find(|s| s.oid == oid)
        .ok_or_else(|| {
            stale(format!(
                "the shelf {} is no longer in the stash list",
                oid.get(..crate::graph::SHORT_HASH_LEN).unwrap_or(oid)
            ))
        })
}

/// Re-stores shelf `oid` (looked up now) on branch `to`.
pub fn move_one_shelf(
    backend: &dyn GitBackend,
    repo: &Path,
    oid: &str,
    to: &str,
    cancel: &CancelToken,
) -> Result<MovedShelf, GitError> {
    let shelf = find_shelf(backend, repo, oid, cancel)?;
    backend.rename_shelf(repo, oid, &moved_message(&shelf, to), cancel)?;
    Ok(MovedShelf {
        oid: shelf.oid,
        from: shelf.branch,
        to: to.to_owned(),
        subject: shelf.subject,
    })
}

/// The message of `shelf` on branch `to`: a gitbello shelf's with its name
/// and automatic flag, a stash made elsewhere as git names one
/// (`On <to>: <message>`).
pub fn moved_message(shelf: &Shelf, to: &str) -> String {
    if shelf.made_here {
        shelf_message(to, &shelf.name, shelf.auto)
    } else {
        format!("On {to}: {}", shelf.name)
    }
}

/// The branch a shelf belongs to, `None` for one made on a detached HEAD
/// (`HEAD`, or git's `(no branch)`).
pub(super) fn branch_of(shelf: &Shelf) -> Option<&str> {
    shelf
        .branch
        .as_deref()
        .filter(|b| *b != "HEAD" && !b.starts_with('('))
}

/// Re-stores every shelf of branch `from` under `to`, oldest first so they
/// keep their order. All or nothing: when one fails, those moved go back.
pub fn move_branch_shelves(
    backend: &dyn GitBackend,
    repo: &Path,
    from: &str,
    to: &str,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let mut list: Vec<Shelf> = shelves(&backend.stashes(repo, cancel)?)
        .into_iter()
        .filter(|s| s.branch.as_deref() == Some(from))
        .collect();
    list.reverse();
    let mut moved: Vec<&Shelf> = Vec::new();
    for shelf in &list {
        let Err(error) = backend.rename_shelf(repo, &shelf.oid, &moved_message(shelf, to), cancel)
        else {
            moved.push(shelf);
            continue;
        };
        // Putting them back must not be cut short by a cancel.
        let finish = CancelToken::new();
        let back = moved.iter().all(|s| {
            backend
                .rename_shelf(repo, &s.oid, &s.subject, &finish)
                .is_ok()
        });
        let left = if back {
            format!("the shelves stayed on {from}")
        } else {
            format!("some shelves moved to {to}, the others stayed on {from}")
        };
        let reason = error.stderr.trim();
        return Err(GitError {
            stderr: format!("Could not move the shelves of {from}: {reason}; {left}."),
            ..error
        });
    }
    Ok(())
}

/// Drops the shelves `oids` (newest first, as the stash list has them),
/// skipping those gone; when one fails, the ones dropped are stored back.
pub fn drop_shelves(
    backend: &dyn GitBackend,
    repo: &Path,
    oids: &[String],
    cancel: &CancelToken,
) -> Result<Vec<DroppedShelf>, GitError> {
    let wanted: HashSet<&str> = oids.iter().map(String::as_str).collect();
    let list: Vec<Shelf> = shelves(&backend.stashes(repo, cancel)?)
        .into_iter()
        .filter(|s| wanted.contains(s.oid.as_str()))
        .collect();
    let mut dropped = Vec::new();
    for shelf in list {
        match backend.drop_shelf(repo, &shelf.oid, cancel) {
            Ok(()) => dropped.push(DroppedShelf {
                oid: shelf.oid,
                subject: shelf.subject,
            }),
            // Dropped meanwhile (from another worktree).
            Err(error) if error.kind == GitErrorKind::Stale => {}
            Err(error) => {
                let finish = CancelToken::new();
                for shelf in dropped.iter().rev() {
                    // Best effort: the error below says what failed.
                    let _ = backend.store_shelf(repo, &shelf.oid, &shelf.subject, &finish);
                }
                return Err(error);
            }
        }
    }
    Ok(dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(branch: Option<&str>, made_here: bool, auto: bool, time: i64) -> Shelf {
        Shelf {
            oid: "a".into(),
            branch: branch.map(str::to_owned),
            name: "work".into(),
            auto,
            made_here,
            time,
            subject: String::new(),
            files: None,
            base: String::new(),
            base_subject: String::new(),
            branch_exists: true,
        }
    }

    #[test]
    fn a_moved_message_keeps_the_name_and_the_automatic_flag() {
        let ours = shelf(Some("old"), true, true, 0);
        assert_eq!(
            moved_message(&ours, "new"),
            "gitbello-shelf (auto): new: work"
        );
        let manual = shelf(Some("old"), true, false, 0);
        assert_eq!(moved_message(&manual, "new"), "gitbello-shelf: new: work");
        let elsewhere = shelf(Some("old"), false, false, 0);
        assert_eq!(moved_message(&elsewhere, "new"), "On new: work");
        // Each message reads back on its new branch.
        for s in [ours, manual, elsewhere] {
            let entry = StashEntry {
                index: 0,
                oid: "a".into(),
                time: 0,
                message: moved_message(&s, "new"),
                branch: None,
                parents: Vec::new(),
                files: None,
                base_subject: String::new(),
            };
            let entry = match entry.message.strip_prefix("On new: ") {
                Some(rest) => StashEntry {
                    message: rest.to_owned(),
                    branch: Some("new".into()),
                    ..entry
                },
                None => entry,
            };
            let read = &shelves(&[entry])[0];
            assert_eq!(
                (read.branch.as_deref(), read.name.as_str(), read.auto),
                (Some("new"), "work", s.auto)
            );
        }
    }
}
