//! Repository → Remotes… (UX.md): fetching one remote, and adding a
//! remote that is fetched at once. Setting and clearing a push URL is a
//! [`RefOp::SetRemotePushUrl`]; the home page of a remote's repository is
//! [`RepoState::remote_web_page`].

use super::*;

/// Adds a remote and fetches it ([`Runtime::add_remote`]).
pub const ADD_REMOTE_JOB_LABEL: &str = "add remote";

impl Runtime {
    /// Fetches remote `name` only (with `--prune`), as [`Runtime::fetch`]
    /// does every remote: same label, refreshes and, when `name` is the
    /// default remote, its tags read after it. Returns the fetch already
    /// under way, if any.
    pub fn fetch_remote(&mut self, key: &Path, name: &str) -> Option<JobId> {
        self.submit_fetch(key, FETCH_JOB_LABEL, Some(name.to_owned()))
    }

    /// Adds remote `name` at `url`, then fetches it, in one job (label
    /// [`ADD_REMOTE_JOB_LABEL`]). The fetch's progress is reported; when it
    /// fails the job fails with its error, and the remote stays. When the
    /// new remote becomes the default one, its tags are read after the
    /// fetch, as after [`Runtime::fetch`].
    pub fn add_remote(&self, key: &Path, name: &str, url: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let becomes_default = state.default_after_adding(name);
        let add = RefOp::AddRemote {
            name: name.to_owned(),
            url: url.to_owned(),
        };
        let fetch = SyncOp::Fetch {
            remote: Some(name.to_owned()),
        };
        let name = name.to_owned();
        let refresh = [
            RefreshKind::Refs,
            RefreshKind::Status,
            RefreshKind::WorktreeBadges,
        ]
        .into_iter()
        .collect();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            ADD_REMOTE_JOB_LABEL,
            refresh,
            move |ctx| {
                ctx.about(add.object());
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                backend.ref_op(&toplevel, &add, cancel)?;
                backend.sync(&toplevel, &fetch, Box::new(ctx.progress_sink()), cancel)?;
                let tags = becomes_default
                    .then(|| backend.remote_tags(&toplevel, &name, cancel).ok())
                    .flatten();
                Ok(JobOutput::Fetched {
                    remote: Some(name),
                    tags,
                })
            },
        )))
    }
}

impl RepoState {
    /// Whether remote `name`, once added, is the default remote
    /// ([`RepoState::default_remote`]): no upstream remote of the current
    /// branch, no `origin`, and it is `origin` or sorts before the others
    /// (git lists remotes by name).
    fn default_after_adding(&self, name: &str) -> bool {
        if self
            .current_branch()
            .and_then(|b| self.upstream_of(b))
            .is_some()
        {
            return false;
        }
        let remotes = self.remotes();
        if remotes.iter().any(|r| r == "origin") {
            return false;
        }
        name == "origin" || remotes.iter().all(|r| name < r.as_str())
    }
}
