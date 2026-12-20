//! Whether a repository's remote can be reached: a fetch, pull or push that
//! failed as [`GitErrorKind::Offline`] marks the repository (and its other
//! worktrees, which share the remote) unreachable, naming the host; the next
//! one that reaches the remote, whatever its result, clears it. Sync's card
//! says "Can't reach <host>" meanwhile, and an auto-fetch that fails this way
//! is never reported (the caller drops its event).

use super::*;

impl RepoState {
    /// The host the last fetch, pull or push could not reach (`github.com`;
    /// "" when git named none), or `None` when it reached the remote.
    pub fn unreachable_host(&self) -> Option<&str> {
        self.unreachable.as_deref()
    }
}

impl Runtime {
    /// Records what a fetch, pull or push said about the remote, on `repo`
    /// and every worktree of the same repository, with a
    /// [`RuntimeEvent::RemoteReach`] for each one whose state changed.
    pub(super) fn apply_reach_event(
        &mut self,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) {
        if ![
            FETCH_JOB_LABEL,
            AUTO_FETCH_JOB_LABEL,
            PULL_JOB_LABEL,
            PUSH_JOB_LABEL,
        ]
        .contains(&label)
        {
            return;
        }
        let unreachable = match kind {
            EventKind::Finished(Ok(_)) => None,
            EventKind::Finished(Err(err)) if err.kind == GitErrorKind::Offline => Some(
                err.remote_host()
                    .or_else(|| self.repos.get(repo).and_then(default_remote_host))
                    .unwrap_or_default(),
            ),
            EventKind::Finished(Err(err)) if err.kind != GitErrorKind::Cancelled => None,
            _ => return,
        };
        let common = self
            .repos
            .get(repo)
            .and_then(|s| s.paths.as_ref())
            .map(|p| p.common_dir.clone());
        for (key, state) in &mut self.repos {
            let sibling = key == repo
                || (common.is_some()
                    && state.paths.as_ref().map(|p| &p.common_dir) == common.as_ref());
            if sibling && state.unreachable != unreachable {
                state.unreachable = unreachable.clone();
                out.push(RuntimeEvent::RemoteReach { repo: key.clone() });
            }
        }
    }
}

/// The host of `state`'s default remote's URL, when it has one (not a local
/// path).
fn default_remote_host(state: &RepoState) -> Option<String> {
    let name = state.default_remote()?;
    let remote = state.remote_list().iter().find(|r| r.name == name)?;
    crate::web_links::split_remote_url(&remote.fetch_url).map(|(_, host, _)| host)
}
