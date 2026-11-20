//! "Open on GitHub": the web pages of a commit, a pushed branch, a
//! tag and a file at a commit, on the host of the remote they are on.
//! Commits and tags the remote is known not to have get no page: the tags
//! a remote has are read after each fetch, the commits no remote-tracking
//! branch has after each refs refresh. While that is not known yet, the
//! page is offered.

use super::*;
use crate::web_links::{WebHost, WebRepo, WebTarget};

pub const LOCAL_ONLY_JOB_LABEL: &str = "list local commits";

/// More local-only commits than this are not listed: past it, a commit
/// left out is not known to be on the remote.
const LOCAL_ONLY_LIMIT: usize = 5000;

/// What is known of the default remote's tags and commits.
#[derive(Default)]
pub(super) struct RemoteKnowledge {
    /// The tags `.0` has, with their commits, from the last fetch.
    tags: Option<(String, HashMap<String, String>)>,
    local_only: Option<LocalOnly>,
    /// The newest local-only listing submitted.
    seq: u64,
}

struct LocalOnly {
    remote: String,
    oids: HashSet<String>,
    /// Every local-only commit is listed (fewer than the limit).
    complete: bool,
}

/// Whether the default remote has a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagOnRemote {
    Missing,
    /// At the commit the local tag names.
    Same,
    /// At another commit.
    Different,
}

impl RepoState {
    /// The page of ref `full_name` (`refs/heads/x` with a live upstream,
    /// `refs/remotes/origin/x` or `refs/tags/v1`) and its host, `None` when
    /// the ref is on no remote of a known host.
    pub fn ref_web_page(&self, full_name: &str) -> Option<(WebHost, String)> {
        if let Some(branch) = full_name.strip_prefix("refs/heads/") {
            let upstream = self.live_upstream(branch)?;
            let repo = self.web_repo(&upstream.remote)?;
            return Some((repo.host, repo.url(WebTarget::Branch(&upstream.branch))));
        }
        if full_name.starts_with("refs/remotes/") {
            let found = self.refs.as_deref()?.iter().find(|r| r.name == full_name)?;
            let RefKind::RemoteBranch { remote } = &found.kind else {
                return None;
            };
            let branch = found.remote_branch_name()?;
            if branch == "HEAD" {
                return None;
            }
            let repo = self.web_repo(remote)?;
            return Some((repo.host, repo.url(WebTarget::Branch(branch))));
        }
        let tag = full_name.strip_prefix("refs/tags/")?;
        if self.tag_on_remote(tag) == Some(TagOnRemote::Missing) {
            return None;
        }
        let repo = self.web_repo(&self.default_remote()?)?;
        Some((repo.host, repo.url(WebTarget::Tag(tag))))
    }

    /// The page of commit `oid`, or of file `path` as it is at `oid`, on the
    /// default remote's host.
    pub fn commit_web_page(&self, oid: &str, path: Option<&str>) -> Option<(WebHost, String)> {
        if self.commit_on_remote(oid) == Some(false) {
            return None;
        }
        let repo = self.web_repo(&self.default_remote()?)?;
        let target = match path {
            Some(path) => WebTarget::File { commit: oid, path },
            None => WebTarget::Commit(oid),
        };
        Some((repo.host, repo.url(target)))
    }

    /// Whether the default remote has tag `name`; `None` until a fetch
    /// read its tags.
    pub fn tag_on_remote(&self, name: &str) -> Option<TagOnRemote> {
        let (remote, tags) = self.remote.tags.as_ref()?;
        if Some(remote) != self.default_remote().as_ref() {
            return None;
        }
        let Some(theirs) = tags.get(name) else {
            return Some(TagOnRemote::Missing);
        };
        let full = format!("refs/tags/{name}");
        let ours = self.refs.as_deref()?.iter().find(|r| r.name == full)?;
        let ours = ours.peeled.as_ref().unwrap_or(&ours.target);
        Some(if ours == theirs {
            TagOnRemote::Same
        } else {
            TagOnRemote::Different
        })
    }

    /// Whether a remote-tracking branch of the default remote has commit
    /// `oid` (a full or abbreviated hash); `None` when not known.
    pub fn commit_on_remote(&self, oid: &str) -> Option<bool> {
        let local = self.remote.local_only.as_ref()?;
        if Some(&local.remote) != self.default_remote().as_ref() || oid.len() < 7 {
            return None;
        }
        let listed = if oid.len() >= 40 {
            local.oids.contains(oid)
        } else {
            local.oids.iter().any(|o| o.starts_with(oid))
        };
        if listed {
            Some(false)
        } else {
            local.complete.then_some(true)
        }
    }

    fn web_repo(&self, remote: &str) -> Option<WebRepo> {
        let remote = self.remote_list().iter().find(|r| r.name == remote)?;
        WebRepo::from_remote_url(&remote.fetch_url)
    }
}

/// Lists the commits the default remote's tracking branches lack, after
/// the refs or HEAD moved. Label [`LOCAL_ONLY_JOB_LABEL`].
pub(super) fn submit_local_only(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(remote) = state.default_remote() else {
        state.remote.local_only = None;
        return;
    };
    state.remote.seq += 1;
    let seq = state.remote.seq;
    scheduler.submit(JobSpec::read(
        &state.key,
        LOCAL_ONLY_JOB_LABEL,
        move |ctx| {
            ctx.backend()
                .local_only_commits(
                    ctx.repo(),
                    &remote,
                    LOCAL_ONLY_LIMIT + 1,
                    ctx.cancel_token(),
                )
                .map(|oids| JobOutput::LocalOnly { seq, remote, oids })
        },
    ));
}

impl Runtime {
    /// Keeps what fetches, tag pushes and the local-only listing learnt of
    /// the remote. Returns whether `label`'s events end here (the listing
    /// reports nothing).
    pub(super) fn apply_remote_event(state: &mut RepoState, label: &str, kind: &EventKind) -> bool {
        let EventKind::Finished(result) = kind else {
            return label == LOCAL_ONLY_JOB_LABEL;
        };
        let known = &mut state.remote;
        match result {
            Ok(JobOutput::Fetched {
                remote: Some(remote),
                tags: Some(tags),
            }) => known.tags = Some((remote.clone(), tags.clone())),
            Ok(JobOutput::TagPushed { remote, name }) => {
                let full = format!("refs/tags/{name}");
                let oid = state
                    .refs
                    .as_deref()
                    .and_then(|refs| refs.iter().find(|r| r.name == full))
                    .map(|r| r.peeled.clone().unwrap_or_else(|| r.target.clone()));
                if let (Some((known_remote, tags)), Some(oid)) = (known.tags.as_mut(), oid) {
                    if known_remote == remote {
                        tags.insert(name.clone(), oid);
                    }
                }
            }
            Ok(JobOutput::TagDeleted { remote, name }) => {
                if let Some((known_remote, tags)) = known.tags.as_mut() {
                    if known_remote == remote {
                        tags.remove(name);
                    }
                }
            }
            Ok(JobOutput::LocalOnly { seq, remote, oids }) if *seq == known.seq => {
                known.local_only = Some(LocalOnly {
                    remote: remote.clone(),
                    complete: oids.len() <= LOCAL_ONLY_LIMIT,
                    oids: oids.iter().take(LOCAL_ONLY_LIMIT).cloned().collect(),
                });
            }
            _ => {}
        }
        label == LOCAL_ONLY_JOB_LABEL
    }
}
