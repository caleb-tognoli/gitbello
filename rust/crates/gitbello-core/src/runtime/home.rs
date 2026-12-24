//! What Home reads after its summaries (UX.md Home): the linked worktrees of
//! each repository, and the library's missing folders for Clean up
//! repositories….
//!
//! Every main checkout waiting is read before any linked worktree: a card
//! shows as soon as its summary arrives, then its worktrees are listed and
//! read one by one. A worktree read again keeps its last badge until the new
//! one arrives.

use super::*;

use super::ssh_hosts::LaneRead;
use crate::jobs::JobContext;
use crate::library::{missing_repos, HomeWorktree, MissingRepo};

/// Label of the reads of Home's linked worktrees: a repository's list, or
/// one worktree's badge.
pub const HOME_WORKTREES_JOB_LABEL: &str = "read home worktrees";
/// Label of [`Runtime::load_missing_repos`]'s job.
pub const MISSING_REPOS_JOB_LABEL: &str = "check library folders";

/// One read of Home's worktrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HomeRead {
    /// Lists a repository's linked worktrees.
    List,
    /// Reads a linked worktree's badge.
    Badge,
}

/// The linked worktrees Home knows of a repository.
#[derive(Debug, Clone, Default)]
struct HomeRepo {
    repo: PathBuf,
    worktrees: Vec<HomeWorktree>,
}

/// Home's linked worktrees and missing folders.
#[derive(Debug, Default)]
pub(super) struct HomeReads {
    /// By [`path_key`] of the library entry.
    repos: HashMap<String, HomeRepo>,
    /// Local reads waiting (an SSH host's wait in the SSH lane).
    queue: VecDeque<(PathBuf, HomeRead)>,
    /// Home is not on screen: no worktree is read.
    hidden: bool,
    missing: Option<Vec<MissingRepo>>,
}

impl HomeReads {
    pub(super) fn next(&mut self) -> Option<(PathBuf, HomeRead)> {
        self.queue.pop_front()
    }

    pub(super) fn forget(&mut self, repo: &Path) {
        self.repos.remove(&path_key(repo));
    }
}

/// The job of one read, on a worker thread.
pub(super) fn run_home_read(read: HomeRead, ctx: &JobContext) -> Result<JobOutput, GitError> {
    let (backend, path, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
    Ok(match read {
        HomeRead::List => JobOutput::HomeWorktrees(crate::library::linked_worktrees(
            &backend.worktrees(path, cancel)?,
        )),
        HomeRead::Badge => {
            JobOutput::HomeBadge(Box::new(crate::jobs::worktree_badge(backend, path, cancel)))
        }
    })
}

impl Runtime {
    /// The linked worktrees of library entry `repo`, those that need
    /// attention first ([`HomeWorktree::rank`]), else in the repository's
    /// order. Empty until they are listed.
    pub fn home_worktrees(&self, repo: &Path) -> Vec<&HomeWorktree> {
        let mut out: Vec<&HomeWorktree> = self
            .home
            .repos
            .get(&path_key(repo))
            .map(|r| r.worktrees.iter().collect())
            .unwrap_or_default();
        out.sort_by_key(|w| w.rank());
        out
    }

    /// Home shows or hides. Hidden, the worktree reads not started yet are
    /// dropped and no new ones are queued.
    pub fn set_home_shown(&mut self, shown: bool) {
        self.home.hidden = !shown;
        if !shown {
            self.home.queue.clear();
            self.ssh_lane.drop_home_reads();
        }
    }

    /// A summary of `repo` arrived: lists its worktrees next.
    pub(super) fn queue_home_worktrees(&mut self, repo: &Path) {
        let readable = self
            .summaries
            .get(&path_key(repo))
            .is_some_and(|s| !s.missing && s.error.is_none() && s.connect_error.is_none());
        if !readable {
            self.home.forget(repo);
        } else if !self.home.hidden {
            self.queue_home_read(repo.to_path_buf(), HomeRead::List);
        }
    }

    fn queue_home_read(&mut self, path: PathBuf, read: HomeRead) {
        if crate::ssh::Location::is_ssh(&path) {
            self.ssh_lane.push(path, LaneRead::Home(read));
        } else if !self.home.queue.contains(&(path.clone(), read)) {
            self.home.queue.push_back((path, read));
        }
    }

    /// A finished worktree read of `path` (the repository listed, or the
    /// worktree read). A read that failed changes nothing.
    pub(super) fn apply_home_read(
        &mut self,
        path: &Path,
        output: &JobOutput,
        out: &mut Vec<RuntimeEvent>,
    ) {
        let key = path_key(path);
        match output {
            JobOutput::HomeWorktrees(listed) => {
                let mut worktrees = listed.clone();
                let known = self.home.repos.remove(&key).unwrap_or_default().worktrees;
                for worktree in &mut worktrees {
                    if let Some(old) = known.iter().find(|w| w.path == worktree.path) {
                        worktree.badge.clone_from(&old.badge);
                    }
                }
                if !self.home.hidden {
                    for worktree in worktrees.iter().filter(|w| !w.missing) {
                        self.queue_home_read(worktree.path.clone(), HomeRead::Badge);
                    }
                }
                let repo = path.to_path_buf();
                self.home.repos.insert(
                    key,
                    HomeRepo {
                        repo: repo.clone(),
                        worktrees,
                    },
                );
                out.push(RuntimeEvent::HomeWorktreesChanged { repo });
            }
            JobOutput::HomeBadge(badge) => {
                for home in self.home.repos.values_mut() {
                    let found = home.worktrees.iter_mut().find(|w| path_key(&w.path) == key);
                    if let Some(worktree) = found {
                        if worktree.badge != **badge {
                            worktree.badge.clone_from(badge);
                            out.push(RuntimeEvent::HomeWorktreesChanged {
                                repo: home.repo.clone(),
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Looks for library entries whose folder is gone from this computer, on
    /// a worker thread (a slow drive never holds the caller up);
    /// [`RuntimeEvent::MissingReposLoaded`] says when
    /// [`Runtime::missing_repos`] has them.
    pub fn load_missing_repos(&mut self) -> JobId {
        self.home.missing = None;
        let entries: Vec<PathBuf> = self
            .library
            .entries()
            .iter()
            .map(|e| e.path.clone())
            .collect();
        self.scheduler.submit(JobSpec::read(
            std::env::temp_dir(),
            MISSING_REPOS_JOB_LABEL,
            move |_| Ok(JobOutput::MissingRepos(missing_repos(&entries))),
        ))
    }

    /// What [`Runtime::load_missing_repos`] found, in library order; `None`
    /// while it looks.
    pub fn missing_repos(&self) -> Option<&[MissingRepo]> {
        self.home.missing.as_deref()
    }

    /// Removes the library entries `paths` in one go: one
    /// [`Runtime::library_undo_remove`] brings them all back. Returns how
    /// many it removed.
    pub fn library_remove_all(&mut self, paths: &[PathBuf]) -> usize {
        let removed = self.library.remove_all(paths);
        self.library_changed(removed > 0);
        removed
    }

    /// Handles an event of this file's local jobs; whether it was one.
    pub(super) fn apply_home_job(
        &mut self,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        let ended = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
        match label {
            HOME_WORKTREES_JOB_LABEL => {
                if ended {
                    self.summary_running = self.summary_running.saturating_sub(1);
                    if let EventKind::Finished(Ok(output)) = kind {
                        self.apply_home_read(repo, output, out);
                    }
                    self.submit_summaries();
                }
                true
            }
            MISSING_REPOS_JOB_LABEL => {
                if let EventKind::Finished(Ok(JobOutput::MissingRepos(missing))) = kind {
                    self.home.missing = Some(missing.clone());
                }
                if ended {
                    out.push(RuntimeEvent::MissingReposLoaded);
                }
                true
            }
            _ => false,
        }
    }
}
