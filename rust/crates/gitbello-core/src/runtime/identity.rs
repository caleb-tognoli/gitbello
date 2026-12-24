//! Commit identity (UX.md Commit identity): who a worktree commits as, the
//! identities in use across Home's repositories (Commit as…) and setting
//! one for a repository or globally.

use super::*;
use crate::identity::{add_known, CommitIdentity, IdentityScope, KnownIdentity};
use crate::profiles::{ConfigTarget, HomeIdentity, IdentityScan, ProfileUndo};

/// Reads who a worktree commits as.
pub const IDENTITY_JOB_LABEL: &str = "read commit identity";
/// Sets the name and email to commit with.
pub const IDENTITY_WRITE_JOB_LABEL: &str = "set commit identity";
/// Reads the identities in use across Home's repositories.
pub const IDENTITIES_JOB_LABEL: &str = "read identities";
/// How many repositories the identities job reads at once.
const IDENTITY_READERS: usize = 4;

impl RepoState {
    /// Who this worktree commits as: `None` until read, `Some(None)` when
    /// git has no name and email.
    pub fn commit_identity(&self) -> Option<Option<&CommitIdentity>> {
        self.identity.as_ref().map(Option::as_ref)
    }

    /// git has no name and email to commit with here (read, and missing).
    pub fn identity_missing(&self) -> bool {
        matches!(self.identity, Some(None))
    }
}

/// Reads who `key` commits as (label [`IDENTITY_JOB_LABEL`]).
pub(super) fn submit_identity(scheduler: &JobScheduler, key: &Path) {
    scheduler.submit(JobSpec::read(key, IDENTITY_JOB_LABEL, |ctx| {
        let identity = ctx
            .backend()
            .commit_identity(ctx.repo(), ctx.cancel_token())?;
        Ok(JobOutput::Identity(Box::new(identity)))
    }));
}

impl Runtime {
    /// Reads again who every open worktree commits as.
    pub(super) fn reread_identities(&self) {
        for (key, state) in &self.repos {
            if state.is_ready() && !state.missing {
                submit_identity(&self.scheduler, key);
            }
        }
    }

    /// Saves `name` and `email` for `key`'s repository or globally (Edit
    /// name and email…); every open worktree reads its identity again.
    pub fn set_identity(
        &mut self,
        key: &Path,
        name: &str,
        email: &str,
        scope: IdentityScope,
    ) -> Option<JobId> {
        let (name, email) = clean(name, email)?;
        self.repos.get(key)?;
        let spec = JobSpec::write(
            key,
            IDENTITY_WRITE_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                ctx.backend()
                    .set_identity(ctx.repo(), &name, &email, scope, ctx.cancel_token())?;
                Ok(JobOutput::Done)
            },
        )
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// Commit as…: `key`'s repository commits as `name` and `email`. The
    /// global identity (`global`) removes the repository's own setting
    /// instead of copying it, unless something else (an include) still
    /// wins over it. Either way the repository's profile link goes.
    pub fn use_identity(
        &mut self,
        key: &Path,
        name: &str,
        email: &str,
        global: bool,
    ) -> Option<JobId> {
        let (name, email) = clean(name, email)?;
        self.repos.get(key)?;
        let dir = self.profiles_dir();
        let spec = JobSpec::write(
            key,
            IDENTITY_WRITE_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                let (backend, repo, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
                if let Some(dir) = &dir {
                    super::profiles::unlink(
                        backend,
                        repo,
                        dir,
                        &mut ProfileUndo::default(),
                        cancel,
                    )?;
                }
                if global {
                    backend.unset_identity(repo, cancel)?;
                    let now = backend.commit_identity(repo, cancel)?;
                    if now.is_some_and(|i| i.name == name && i.email == email) {
                        return Ok(JobOutput::Done);
                    }
                }
                backend.set_identity(repo, &name, &email, IdentityScope::Repository, cancel)?;
                Ok(JobOutput::Done)
            },
        )
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// Reads, in the background, the global identity and the identity of
    /// every Home repository, with its profile link ([`RuntimeEvent::IdentitiesLoaded`],
    /// then [`Runtime::identities`] and [`Runtime::profiles_overview`]).
    /// It replaces a read still running.
    pub fn load_identities(&mut self) -> JobId {
        let repos = self.home_repos();
        // Links and git dirs only matter to profiles: none, no extra reads.
        let links = !self.config.profiles.is_empty();
        let spec = JobSpec::read(std::env::temp_dir(), IDENTITIES_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let mut known = Vec::new();
            let mut scan = Vec::new();
            if let Some((name, email)) = backend.global_identity(cancel)? {
                add_known(
                    &mut known,
                    KnownIdentity {
                        name,
                        email,
                        global: true,
                    },
                );
            }
            for chunk in repos.chunks(IDENTITY_READERS) {
                if cancel.is_cancelled() {
                    break;
                }
                let read: Vec<Option<HomeIdentity>> = std::thread::scope(|scope| {
                    let readers: Vec<_> = chunk
                        .iter()
                        .map(|repo| {
                            scope.spawn(crate::git::carry_run(move || {
                                home_identity(backend, repo, links, cancel)
                            }))
                        })
                        .collect();
                    readers
                        .into_iter()
                        .map(|r| r.join().ok().flatten())
                        .collect()
                });
                for home in read.into_iter().flatten() {
                    if let Some(identity) = &home.identity {
                        add_known(
                            &mut known,
                            KnownIdentity {
                                name: identity.name.clone(),
                                email: identity.email.clone(),
                                global: false,
                            },
                        );
                    }
                    scan.push(home);
                }
            }
            Ok(JobOutput::Identities(Box::new(IdentityScan {
                known,
                repos: scan,
            })))
        })
        .with_priority(JobPriority::Interactive);
        let job = self.scheduler.submit(spec);
        if let Some(before) = self.profile_state.start_scan(job) {
            self.scheduler.cancel(before);
        }
        job
    }

    /// The identities [`Runtime::load_identities`] read last, the global
    /// one first.
    pub fn identities(&self) -> Option<&[KnownIdentity]> {
        self.identities.as_deref()
    }

    /// Handles the identity jobs' events; `true` when it took the event.
    pub(super) fn apply_identity_event(
        &mut self,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label == IDENTITIES_JOB_LABEL {
            // Reads run side by side: an older one, or one from before the
            // last profile change, would put the old identities back.
            if !self.profile_state.takes_scan(job) {
                return true;
            }
            if let EventKind::Finished(Ok(JobOutput::Identities(scan))) = kind {
                let mut scan = scan.as_ref().clone();
                scan.known.sort_by_key(|k| !k.global);
                self.identities = Some(scan.known.clone());
                self.profile_state.set_scan(scan);
                out.push(RuntimeEvent::IdentitiesLoaded);
            }
            return true;
        }
        if label == IDENTITY_WRITE_JOB_LABEL && matches!(kind, EventKind::Finished(Ok(_))) {
            // Reported as a job too: not taken.
            self.reread_identities();
            return false;
        }
        if label != IDENTITY_JOB_LABEL {
            return false;
        }
        if let EventKind::Finished(Ok(JobOutput::Identity(identity))) = kind {
            if let Some(state) = self.repos.get_mut(repo) {
                // Reads run side by side: one that started before a newer,
                // already applied read would put an older identity back.
                if job < state.identity_read {
                    return true;
                }
                state.identity_read = job;
                let identity = Some(identity.as_ref().clone());
                if state.identity != identity {
                    state.identity = identity;
                    out.push(RuntimeEvent::IdentityChanged {
                        repo: repo.to_path_buf(),
                    });
                }
            }
        }
        true
    }
}

/// A name and email worth saving, trimmed; `None` when either is empty.
fn clean(name: &str, email: &str) -> Option<(String, String)> {
    let (name, email) = (name.trim(), email.trim());
    (!name.is_empty() && !email.is_empty()).then(|| (name.to_owned(), email.to_owned()))
}

/// A Home repository's identity and, with `links`, its common git dir and
/// `include.path` values; `None` when it cannot be read.
fn home_identity(
    backend: &dyn GitBackend,
    repo: &Path,
    links: bool,
    cancel: &CancelToken,
) -> Option<HomeIdentity> {
    let identity = backend.commit_identity(repo, cancel).ok()?;
    if !links {
        return Some(HomeIdentity {
            repo: repo.to_path_buf(),
            git_dir: None,
            identity,
            includes: Vec::new(),
        });
    }
    let git_dir = backend.repo_paths(repo, cancel).ok().map(|p| p.common_dir);
    let includes = backend
        .config_values(
            &ConfigTarget::Repository(repo.to_path_buf()),
            "include.path",
            cancel,
        )
        .unwrap_or_default();
    Some(HomeIdentity {
        repo: repo.to_path_buf(),
        git_dir,
        identity,
        includes,
    })
}
