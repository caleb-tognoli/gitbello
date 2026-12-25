//! The one gate of everything that writes into a worktree with unsaved
//! edits in it: a call whose job can rewrite files says what it reaches
//! ([`WriteReach`]) and does nothing while one of those files is unsaved
//! ([`RuntimeEvent::UnsavedInTheWay`]). The UI asks the same question first
//! ([`Runtime::unsaved_in_reach`]) and offers to save or discard them, so a
//! refusal here only catches what was typed after it answered.
//!
//! The check counts when the job is asked for. Text typed while it runs is
//! kept: its file reads as changed on disk.

use std::path::{Path, PathBuf};

use super::{normalize, RepoState, Runtime, RuntimeEvent, UnsavedFile};
use crate::changes::PickState;
use crate::commit_groups::GroupId;
use crate::ignore::IgnoreTarget;
use crate::jobs::JobId;
use crate::library::path_key;
use crate::reset::ResetMode;
use crate::search_files::ReplaceScope;

/// What an operation can write to, as seen from the session that runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteReach {
    /// Any file of its worktree.
    Worktree,
    /// These files of its worktree, or what is in them when folders.
    Files(Vec<PathBuf>),
    /// Any file of the worktrees in these folders, gone or not.
    Worktrees(Vec<PathBuf>),
    /// Any file of the worktrees these branches are checked out in.
    Branches(Vec<String>),
    /// The worktrees of every branch in this one's stack, and its own (a
    /// conflicting branch checked out nowhere is rebased there).
    Stack(String),
    /// Any file of every worktree of the repository.
    Repository,
    /// The files of this shelf; any of its worktree while they are not read.
    Shelf(String),
    /// The files of the patch last checked.
    Patch,
    /// The files a replace of Search's results writes.
    Replace(ReplaceScope),
    /// The files Replace all writes in Changes' All files mode.
    ReplaceStream,
    /// The `.gitignore` a rule goes to, when it is one.
    IgnoreRule(IgnoreTarget),
    /// The newest undo of a discard, applied patch or restored version.
    UndoDiscard,
    /// The newest undo of a replace.
    UndoReplace,
    /// The newest undo of a conflict choice.
    UndoChoice,
    /// The newest undo of an ignore edit.
    UndoIgnore,
    /// What the undo strip takes back: nothing for one that leaves the
    /// files alone.
    UndoRebase,
    /// The worktree the newest move moved.
    UndoMove,
    /// The worktrees that fast-forward job moved.
    UndoFastForward(JobId),
    /// The worktrees that Restack job moved.
    UndoRestack(JobId),
}

/// A file with unsaved edits that an operation would write over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InTheWay {
    /// The session (its key) that has it open.
    pub repo: PathBuf,
    pub file: UnsavedFile,
}

/// The sessions reached, each with its files (`None`: any).
type Reached = Vec<(PathBuf, Option<Vec<PathBuf>>)>;

/// Whether `state` is the session of the worktree in `folder`.
fn is_worktree(key: &Path, state: &RepoState, folder: &Path) -> bool {
    let wanted = path_key(folder);
    let own = path_key(state.toplevel().unwrap_or(key));
    own == wanted || own == path_key(&normalize(folder))
}

impl Runtime {
    /// The files with unsaved edits that an operation of session `key`
    /// reaching `reach` would write over, by session, `key`'s first, then
    /// by path.
    pub fn unsaved_in_reach(&self, key: &Path, reach: &WriteReach) -> Vec<InTheWay> {
        if self.repos.values().all(|s| s.unsaved_files().is_empty()) {
            return Vec::new();
        }
        let mut reached = self.reached(key, reach);
        reached.sort_by_key(|(repo, _)| (repo != key, repo.clone()));
        reached.dedup_by(|a, b| a.0 == b.0);
        let mut found = Vec::new();
        for (repo, files) in reached {
            let Some(state) = self.repos.get(&repo) else {
                continue;
            };
            let touched = |file: &UnsavedFile| match &files {
                None => true,
                Some(files) => files.iter().any(|f| file.path.starts_with(f)),
            };
            found.extend(
                state
                    .unsaved_files()
                    .into_iter()
                    .filter(touched)
                    .map(|file| InTheWay {
                        repo: repo.clone(),
                        file,
                    }),
            );
        }
        found
    }

    /// `None`, saying so with [`RuntimeEvent::UnsavedInTheWay`], while
    /// unsaved edits stand in the way of an operation reaching `reach`. Every
    /// call that writes into an existing worktree starts with it, before it
    /// changes anything.
    pub(super) fn clear_of_unsaved(&self, key: &Path, reach: &WriteReach) -> Option<()> {
        let files = self.unsaved_in_reach(key, reach);
        if files.is_empty() {
            return Some(());
        }
        self.refused
            .borrow_mut()
            .push(RuntimeEvent::UnsavedInTheWay {
                repo: key.to_path_buf(),
                files,
            });
        None
    }

    fn worktrees_in<'a>(&self, folders: impl IntoIterator<Item = &'a Path>) -> Reached {
        let mut found = Reached::new();
        for folder in folders {
            for (key, state) in &self.repos {
                if is_worktree(key, state, folder) {
                    found.push((key.clone(), None));
                }
            }
        }
        found
    }

    /// The sessions of the worktrees that have one of `branches` checked
    /// out now, as session `key` sees them.
    fn worktrees_on(&self, key: &Path, state: &RepoState, branches: &[&str]) -> Reached {
        let on = |branch: Option<&str>| branch.is_some_and(|b| branches.contains(&b));
        let worktrees = state.worktrees().unwrap_or_default().iter();
        let folders = worktrees.filter(|w| on(w.branch_name()));
        let mut found = self.worktrees_in(folders.map(|w| w.path.as_path()));
        if on(state.current_branch()) {
            found.push((key.to_path_buf(), None));
        }
        found
    }

    fn reached(&self, key: &Path, reach: &WriteReach) -> Reached {
        let Some(state) = self.repos.get(key) else {
            return Reached::new();
        };
        let own = |files: Option<Vec<PathBuf>>| vec![(key.to_path_buf(), files)];
        match reach {
            WriteReach::Worktree => own(None),
            WriteReach::Files(files) => own(Some(files.clone())),
            WriteReach::Worktrees(folders) => {
                self.worktrees_in(folders.iter().map(PathBuf::as_path))
            }
            WriteReach::Branches(names) => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                self.worktrees_on(key, state, &names)
            }
            WriteReach::Stack(branch) => {
                let stack = state.stacks().and_then(|s| s.stack_of(branch));
                let members = stack.iter().flat_map(|s| &s.members);
                let folders = members.filter_map(|m| m.worktree.as_deref());
                let mut found = self.worktrees_in(folders);
                found.extend(own(None));
                found
            }
            WriteReach::Repository => {
                let common = state.paths.as_ref().map(|p| &p.common_dir);
                let same = |s: &RepoState| {
                    common.is_some() && s.paths.as_ref().map(|p| &p.common_dir) == common
                };
                let mut found: Reached = self
                    .repos
                    .iter()
                    .filter(|(_, s)| same(s))
                    .map(|(k, _)| (k.clone(), None))
                    .collect();
                found.extend(own(None));
                found
            }
            WriteReach::Shelf(oid) => {
                let files = state.shelf_files(oid);
                own(files.map(|files| files.iter().map(|f| f.path.clone()).collect()))
            }
            WriteReach::Patch => match state.patch_check() {
                Some(check) => own(Some(check.patch.paths())),
                None => Reached::new(),
            },
            WriteReach::Replace(scope) => own(Some(state.replaced_files(*scope))),
            WriteReach::ReplaceStream => {
                let files = state.stream_replace_files();
                own(Some(files.into_iter().map(|f| f.path).collect()))
            }
            WriteReach::IgnoreRule(IgnoreTarget::Shared { dir }) => {
                own(Some(vec![dir.join(".gitignore")]))
            }
            WriteReach::IgnoreRule(_) => Reached::new(),
            WriteReach::UndoDiscard => own(Some(state.undo_discard_files())),
            WriteReach::UndoReplace => own(Some(state.replace_undo_files())),
            WriteReach::UndoChoice => match state.conflict_undo.last() {
                Some(undo) => own(Some(vec![undo.path.clone()])),
                None => Reached::new(),
            },
            WriteReach::UndoIgnore => {
                let file = state.ignore_undo_file().and_then(|f| state.relative(f));
                own(Some(file.into_iter().collect()))
            }
            WriteReach::UndoRebase => match state.rebase_undo() {
                Some(undo) => {
                    let keeps = undo.rewrite.as_ref().is_some_and(|r| r.keep_files)
                        || undo
                            .reset
                            .as_ref()
                            .is_some_and(|r| r.mode != ResetMode::Discard);
                    if keeps {
                        Reached::new()
                    } else {
                        own(None)
                    }
                }
                None => Reached::new(),
            },
            WriteReach::UndoMove => {
                let moved = self.newest_worktree_move(key).map(|m| m.to);
                self.worktrees_in(moved.as_deref())
            }
            WriteReach::UndoFastForward(job) => {
                let moved = state.fast_forwarded(*job).map(|r| r.moved.as_slice());
                let moved = moved.unwrap_or_default().iter();
                let names: Vec<&str> = moved.map(|m| m.branch.as_str()).collect();
                self.worktrees_on(key, state, &names)
            }
            WriteReach::UndoRestack(job) => {
                let moves = state.restacked(*job).map(|r| r.moves.as_slice());
                let moves = moves.unwrap_or_default().iter();
                let names: Vec<&str> = moves.map(|m| m.branch.as_str()).collect();
                self.worktrees_on(key, state, &names)
            }
        }
    }
}

impl RepoState {
    /// The path in the worktree of absolute `file`, when it is in it.
    pub(super) fn relative(&self, file: &Path) -> Option<PathBuf> {
        let inside = file.strip_prefix(self.toplevel()?).ok()?;
        Some(inside.to_path_buf())
    }

    /// The files with unsaved edits that the next commit takes something
    /// of, in all its groups or in `group` alone: their edits would be left
    /// out of it.
    pub fn unsaved_in_commit(&self, group: Option<GroupId>) -> Vec<UnsavedFile> {
        let taken = |file: &UnsavedFile| match group {
            Some(id) => self
                .selection
                .group_pick(id, &file.path)
                .is_some_and(|pick| pick.state() != PickState::None),
            None if self.run_ready() => !self.selection.file_groups(&file.path).is_empty(),
            None => self.pick_state(&file.path) != PickState::None,
        };
        self.unsaved_files().into_iter().filter(taken).collect()
    }
}
