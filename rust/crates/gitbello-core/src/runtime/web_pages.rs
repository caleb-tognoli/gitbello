//! "Open on GitHub": the web pages of a commit, a pushed branch, a
//! tag and a file at a commit, on the host of the remote they are on.
//! Commits and tags the remote is known not to have get no page: the tags
//! a remote has are read after each fetch (and kept in the cache folder for
//! the next run), the commits that neither a remote-tracking branch nor one
//! of those tags has after each refs refresh. While that is not known yet,
//! the page is offered.

use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use super::*;
use crate::stack::{Parent, PushSkipReason, StackPushPlan, StackPushSkip};
use crate::web_links::{SavedRemoteTags, WebHost, WebRepo, WebTarget};

pub const LOCAL_ONLY_JOB_LABEL: &str = "list local commits";
pub const LOAD_REMOTE_TAGS_JOB_LABEL: &str = "read saved remote tags";
pub const SAVE_REMOTE_TAGS_JOB_LABEL: &str = "save remote tags";

/// More local-only commits than this are not listed: past it, a commit
/// left out is not known to be on the remote.
const LOCAL_ONLY_LIMIT: usize = 5000;

/// What is known of the default remote's tags and commits.
#[derive(Default)]
pub(super) struct RemoteKnowledge {
    /// The tags `.0` has, with their commits, from the last fetch.
    tags: Option<(String, HashMap<String, String>)>,
    /// The tags an earlier run saved, until a fetch reads them again.
    saved: Option<SavedRemoteTags>,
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

/// Create pull request for a local branch: the host's new-PR page and
/// what has to be pushed before it shows the branch as it is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub host: WebHost,
    pub url: String,
    /// The branch name on the host the request goes into.
    pub base: String,
    /// Pushed first, as one push: a stack parent (or Compare's base) the
    /// remote lacks or is behind, then the branch itself. No skips listed.
    pub push: StackPushPlan,
    /// Why the branch cannot be pushed first (behind or diverged from its
    /// upstream): the request would miss what it has here.
    pub blocked: Option<StackPushSkip>,
}

/// The remote a fork's pull requests go to.
const UPSTREAM_REMOTE: &str = "upstream";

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
        let tags = self.known_tags()?;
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

    /// Whether a remote-tracking branch or a tag of the default remote has
    /// commit `oid` (a full or abbreviated hash); `None` when not known.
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

    /// The default remote's tags with their commits: from this run's last
    /// fetch, else as an earlier run saved them while the remote's URL is
    /// the same.
    pub(super) fn known_tags(&self) -> Option<&HashMap<String, String>> {
        let remote = self.default_remote()?;
        if let Some((known, tags)) = &self.remote.tags {
            return (*known == remote).then_some(tags);
        }
        let saved = self.remote.saved.as_ref().filter(|s| s.remote == remote)?;
        let url = &self
            .remote_list()
            .iter()
            .find(|r| r.name == remote)?
            .fetch_url;
        (saved.url == *url).then_some(&saved.tags)
    }

    /// The commits of [`Self::known_tags`], sorted, without repeats.
    fn tag_commits(&self) -> Vec<String> {
        let mut oids: Vec<String> = self
            .known_tags()
            .map(|tags| tags.values().cloned().collect())
            .unwrap_or_default();
        oids.sort_unstable();
        oids.dedup();
        oids
    }

    /// Takes the saved tags as this run's, before a push or a delete edits
    /// them.
    fn adopt_saved_tags(&mut self) {
        if self.remote.tags.is_some() {
            return;
        }
        let Some(tags) = self.known_tags().cloned() else {
            return;
        };
        if let Some(saved) = self.remote.saved.take() {
            self.remote.tags = Some((saved.remote, tags));
        }
    }

    /// The home page of remote `name`'s repository and its host, `None`
    /// for a remote on no known host (a local path, a self-hosted server
    /// whose kind is neither set nor in its name).
    pub fn remote_web_page(&self, name: &str) -> Option<(WebHost, String)> {
        let repo = self.web_repo(name)?;
        Some((repo.host, repo.base))
    }

    /// Create pull request for branch `branch` (local, or remote-tracking
    /// such as `origin/topic`) into `base` (a local
    /// branch, or a remote-tracking one such as `origin/main`: Compare's
    /// left side), by default its stack parent, else its remote's default
    /// branch. With an `upstream` remote on the same GitHub or Gitea server
    /// (a fork), the page is upstream's, into its default branch. `None`
    /// when the remote is on no known host, the base is unknown or is the
    /// branch itself.
    pub fn pull_request(&self, branch: &str, base: Option<&str>) -> Option<PullRequest> {
        let own = self.branch_push_plan(&[branch.to_owned()]);
        let (head_remote, head) = match own.items.first() {
            Some(item) => (item.remote.clone(), item.remote_branch.clone()),
            None if self.branch(branch).is_some() => {
                let up = self.live_upstream(branch)?;
                (up.remote, up.branch)
            }
            // A remote-tracking branch (`origin/topic`): already there.
            None => {
                let tracking = self.refs.as_deref()?.iter().find(|r| {
                    matches!(r.kind, RefKind::RemoteBranch { .. }) && r.short_name == branch
                })?;
                let RefKind::RemoteBranch { remote } = &tracking.kind else {
                    return None;
                };
                let name = tracking.remote_branch_name().filter(|n| *n != "HEAD")?;
                (remote.clone(), name.to_owned())
            }
        };
        let blocked = own
            .skipped
            .first()
            .filter(|s| matches!(s.reason, PushSkipReason::Behind | PushSkipReason::Diverged))
            .cloned();
        let head_repo = self.web_repo(&head_remote)?;
        let fork = (base.is_none() && head_remote != UPSTREAM_REMOTE)
            .then(|| self.web_repo(UPSTREAM_REMOTE))
            .flatten()
            .filter(|up| {
                matches!(
                    up.host,
                    WebHost::GitHub | WebHost::Gitea | WebHost::Codeberg
                )
            })
            .filter(|up| up.same_server(&head_repo) && up.base != head_repo.base);
        let mut push = StackPushPlan {
            branch: branch.to_owned(),
            ..StackPushPlan::default()
        };
        let (page, into, owner) = if let Some(up) = fork {
            let into = self.remote_default_branch(UPSTREAM_REMOTE)?;
            let owner = head_repo.owner().map(str::to_owned);
            (up, into, owner)
        } else {
            let wanted = base
                .map(str::to_owned)
                .or_else(|| self.stack_parent(branch));
            let into = match wanted {
                Some(name) => self.base_on_remote(&name, &mut push)?,
                None => self.remote_default_branch(&head_remote)?,
            };
            (head_repo, into, None)
        };
        if into == head && owner.is_none() {
            return None;
        }
        push.items.extend(own.items);
        let url = page.url(WebTarget::NewPullRequest {
            base: &into,
            head: &head,
            head_owner: owner.as_deref(),
        });
        Some(PullRequest {
            host: page.host,
            url,
            base: into,
            push,
            blocked,
        })
    }

    /// The parent of `branch` when it sits on another branch of its stack.
    fn stack_parent(&self, branch: &str) -> Option<String> {
        match &self.stacks()?.member(branch)?.parent {
            Parent::Branch(parent) => Some(parent.clone()),
            Parent::Base | Parent::Gone(_) => None,
        }
    }

    /// The name on its remote of base `name` (a local branch or a
    /// remote-tracking `origin/main`); a local one its remote lacks or is
    /// behind joins `push`. `None` for anything else (a tag, a commit).
    fn base_on_remote(&self, name: &str, push: &mut StackPushPlan) -> Option<String> {
        if self.branch(name).is_some() {
            let plan = self.branch_push_plan(&[name.to_owned()]);
            if let Some(item) = plan.items.first() {
                let on_remote = item.remote_branch.clone();
                push.items.extend(plan.items);
                return Some(on_remote);
            }
            return Some(
                self.live_upstream(name)
                    .map_or_else(|| name.to_owned(), |up| up.branch),
            );
        }
        let tracking = self
            .refs
            .as_deref()?
            .iter()
            .find(|r| matches!(r.kind, RefKind::RemoteBranch { .. }) && r.short_name == name)?;
        tracking.remote_branch_name().map(str::to_owned)
    }

    /// The default branch of `remote` as last fetched (`origin/HEAD`, else
    /// its `main` or `master`), without the remote's name.
    fn remote_default_branch(&self, remote: &str) -> Option<String> {
        let short = crate::worktrees::default_base(self.refs.as_deref()?, Some(remote))?;
        short
            .strip_prefix(remote)
            .and_then(|b| b.strip_prefix('/'))
            .map(str::to_owned)
    }

    /// The default remote's repository on a known host: where a commit
    /// message's `#12` points.
    pub fn default_web_repo(&self) -> Option<WebRepo> {
        self.web_repo(&self.default_remote()?)
    }

    pub(super) fn web_repo(&self, remote: &str) -> Option<WebRepo> {
        let remote = self.remote_list().iter().find(|r| r.name == remote)?;
        WebRepo::for_remote(&remote.fetch_url, remote.web_host.as_deref())
    }
}

/// Lists the commits the default remote's tracking branches and known tags
/// lack, after the refs, HEAD or those tags moved. Label
/// [`LOCAL_ONLY_JOB_LABEL`].
pub(super) fn submit_local_only(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(remote) = state.default_remote() else {
        state.remote.local_only = None;
        return;
    };
    let on_remote = state.tag_commits();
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
                    &on_remote,
                    LOCAL_ONLY_LIMIT + 1,
                    ctx.cancel_token(),
                )
                .map(|oids| JobOutput::LocalOnly { seq, remote, oids })
        },
    ));
}

/// The file in `dir` that keeps the remote's tags of the repository whose
/// common git dir is `common_dir` (its worktrees share it).
pub(super) fn saved_tags_file(dir: &Path, common_dir: &Path) -> PathBuf {
    let key = normalize(common_dir);
    let digest = Sha256::digest(key.to_string_lossy().as_bytes());
    let name: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    dir.join(name)
}

/// Reads the tags an earlier run saved for the repository, once it opened.
/// Label [`LOAD_REMOTE_TAGS_JOB_LABEL`].
pub(super) fn submit_load_remote_tags(
    scheduler: &JobScheduler,
    state: &RepoState,
    dir: Option<&Path>,
) {
    let (Some(dir), Some(paths)) = (dir, state.paths.as_ref()) else {
        return;
    };
    let (dir, common_dir) = (dir.to_path_buf(), paths.common_dir.clone());
    scheduler.submit(JobSpec::read(
        &state.key,
        LOAD_REMOTE_TAGS_JOB_LABEL,
        move |_| {
            let saved = fs::read_to_string(saved_tags_file(&dir, &common_dir))
                .ok()
                .and_then(|text| SavedRemoteTags::parse(&text));
            Ok(JobOutput::SavedRemoteTags(saved.map(Box::new)))
        },
    ));
}

/// Keeps this run's tags of the remote for the next run, with the remote's
/// URL. Label [`SAVE_REMOTE_TAGS_JOB_LABEL`].
/// Saves the default remote's tags; `renamed_from` is the remote's name
/// before a rename the remote list has not caught up with yet.
fn submit_save_remote_tags(
    scheduler: &JobScheduler,
    state: &RepoState,
    dir: Option<&Path>,
    renamed_from: Option<&str>,
) {
    let (Some(dir), Some(paths), Some((remote, tags))) =
        (dir, state.paths.as_ref(), state.remote.tags.as_ref())
    else {
        return;
    };
    let listed = |name: &str| state.remote_list().iter().find(|r| r.name == name);
    let Some(url) = listed(remote).or_else(|| renamed_from.and_then(listed)) else {
        return;
    };
    let saved = SavedRemoteTags {
        remote: remote.clone(),
        url: url.fetch_url.clone(),
        tags: tags.clone(),
    };
    let Some(text) = saved.to_text() else {
        return;
    };
    let (dir, common_dir) = (dir.to_path_buf(), paths.common_dir.clone());
    scheduler.submit(
        JobSpec::read(&state.key, SAVE_REMOTE_TAGS_JOB_LABEL, move |_| {
            // Best effort: without the file the next run waits for a fetch.
            let _ = write_replacing(&saved_tags_file(&dir, &common_dir), &text);
            Ok(JobOutput::Done)
        })
        .finishing(),
    );
}

/// Writes `text` to `file` through a temporary file beside it, so a reader
/// never sees half of it (worktrees of one repository share the file).
pub(super) fn write_replacing(file: &Path, text: &str) -> std::io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = file.with_extension(format!("{}-{seq}.tmp", std::process::id()));
    fs::write(&temp, text)?;
    fs::rename(&temp, file).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

impl Runtime {
    /// Gives `repo`'s tags of its default remote to the repository's other
    /// open worktrees on that remote (they share the remote-tracking refs
    /// and the saved file, not this run's list), and lists their local-only
    /// commits again where the tags' commits changed.
    pub(super) fn share_remote_tags(&mut self, repo: &Path) {
        let Some(state) = self.repos.get(repo) else {
            return;
        };
        let (Some(paths), Some(tags)) = (state.paths.as_ref(), state.remote.tags.as_ref()) else {
            return;
        };
        let (common, tags) = (paths.common_dir.clone(), tags.clone());
        for (key, sibling) in self.repos.iter_mut() {
            let same_repo = sibling.paths.as_ref().map(|p| &p.common_dir) == Some(&common);
            if key == repo || !same_repo || sibling.default_remote().as_deref() != Some(&tags.0) {
                continue;
            }
            if sibling.remote.tags.as_ref() == Some(&tags) {
                continue;
            }
            let before = sibling.tag_commits();
            sibling.remote.tags = Some(tags.clone());
            sibling.remote.saved = None;
            if sibling.tag_commits() != before {
                submit_local_only(&self.scheduler, sibling);
            }
        }
    }

    /// Keeps what fetches, tag pushes and the local-only listing learnt of
    /// the remote, saves the tags to `tags_dir` and lists the local-only
    /// commits again when the tags' commits changed. Returns whether
    /// `label`'s events end here (these jobs report nothing).
    pub(super) fn apply_remote_event(
        scheduler: &JobScheduler,
        state: &mut RepoState,
        tags_dir: Option<&Path>,
        label: &str,
        kind: &EventKind,
    ) -> bool {
        let ours = [
            LOCAL_ONLY_JOB_LABEL,
            LOAD_REMOTE_TAGS_JOB_LABEL,
            SAVE_REMOTE_TAGS_JOB_LABEL,
        ]
        .contains(&label);
        let EventKind::Finished(result) = kind else {
            return ours;
        };
        let before = state.tag_commits();
        if matches!(
            result,
            Ok(JobOutput::TagPushed { .. } | JobOutput::TagDeleted { .. })
        ) {
            state.adopt_saved_tags();
        }
        let mut save = false;
        let mut renamed_from = None;
        let current_url = |name: &str| {
            state
                .remote_list()
                .iter()
                .find(|r| r.name == name)
                .map(|r| r.fetch_url.clone())
        };
        let renamed_url = match result {
            Ok(JobOutput::RemoteRenamed { old, .. }) => current_url(old),
            _ => None,
        };
        let known = &mut state.remote;
        match result {
            // What is known of a renamed remote follows it, saved tags
            // included (taken as this run's, so they are saved again under
            // the new name).
            Ok(JobOutput::RemoteRenamed { old, new }) => {
                let saved_matches = known
                    .saved
                    .as_ref()
                    .is_some_and(|s| s.remote == *old && Some(&s.url) == renamed_url.as_ref());
                if known.tags.is_none() && saved_matches {
                    if let Some(saved) = known.saved.take() {
                        known.tags = Some((saved.remote, saved.tags));
                    }
                }
                if let Some((remote, _)) = known.tags.as_mut().filter(|(r, _)| r == old) {
                    *remote = new.clone();
                    save = true;
                    renamed_from = Some(old.as_str());
                }
            }
            Ok(JobOutput::Fetched {
                remote: Some(remote),
                tags: Some(tags),
            }) => {
                known.tags = Some((remote.clone(), tags.clone()));
                known.saved = None;
                save = true;
            }
            Ok(JobOutput::SavedRemoteTags(saved)) => {
                known.saved = saved.as_deref().cloned();
            }
            Ok(JobOutput::TagPushed { remote, names }) => {
                for name in names {
                    let full = format!("refs/tags/{name}");
                    let oid = state
                        .refs
                        .as_deref()
                        .and_then(|refs| refs.iter().find(|r| r.name == full))
                        .map(|r| r.peeled.clone().unwrap_or_else(|| r.target.clone()));
                    if let (Some((known_remote, tags)), Some(oid)) = (known.tags.as_mut(), oid) {
                        if known_remote == remote {
                            tags.insert(name.clone(), oid);
                            save = true;
                        }
                    }
                }
            }
            Ok(JobOutput::TagDeleted { remote, name }) => {
                if let Some((known_remote, tags)) = known.tags.as_mut() {
                    if known_remote == remote {
                        save |= tags.remove(name).is_some();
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
        if save {
            submit_save_remote_tags(scheduler, state, tags_dir, renamed_from);
        }
        if state.tag_commits() != before {
            submit_local_only(scheduler, state);
        }
        ours
    }
}
