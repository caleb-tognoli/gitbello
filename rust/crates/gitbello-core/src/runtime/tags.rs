//! Repository → Tags… (UX.md): the local tags with their messages and
//! where the default remote stands on each, the tags only the remote has
//! (from its remembered list, [`RepoState::tag_on_remote`]'s source), and
//! fetching one tag, pushing several and deleting one on the remote only.

use super::*;
use crate::repo::TagInfo;

/// Reads the tag listing ([`Runtime::load_tags`]).
pub const TAGS_JOB_LABEL: &str = "read tags";
/// Fetches one tag from the default remote ([`Runtime::fetch_tag`]).
pub const FETCH_TAG_JOB_LABEL: &str = "fetch tag";
/// Pushes several tags in one push ([`Runtime::push_tags`]).
pub const PUSH_TAGS_JOB_LABEL: &str = "push tags";
/// Deletes a tag on the default remote only ([`Runtime::delete_remote_tag`]).
pub const DELETE_REMOTE_TAG_JOB_LABEL: &str = "delete remote tag";

/// What [`Runtime::load_tags`] read: the local tags, and the date and
/// subject of the remote-only tags' commits this repository has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagListing {
    pub tags: Vec<TagInfo>,
    pub remote_commits: HashMap<String, (i64, String)>,
}

#[derive(Default)]
pub(super) struct TagsState {
    listing: Option<TagListing>,
}

/// Where the default remote stands on a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagState {
    /// No remote, or its tags are not known (no fetch yet).
    Unknown,
    /// The remote has it at the same commit.
    Pushed,
    /// The remote lacks it.
    Local,
    /// The remote has it at another commit.
    Differs,
    /// Only the remote has it.
    RemoteOnly,
}

impl TagState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Pushed => "pushed",
            Self::Local => "local",
            Self::Differs => "differs",
            Self::RemoteOnly => "remote",
        }
    }
}

/// A row of Tags…: newest first ([`RepoState::tag_rows`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRow {
    pub name: String,
    /// The commit it names (for a remote-only tag, the remote's).
    pub commit: String,
    pub annotated: bool,
    /// Tagger or commit date; `None` when not known here.
    pub date: Option<i64>,
    /// The message's first line or the commit's subject; empty for a
    /// remote-only tag whose commit is not here.
    pub subject: String,
    pub tagger: String,
    pub state: TagState,
}

impl RepoState {
    /// The tags, newest first, once [`Runtime::load_tags`] read them:
    /// local tags with their state against the default remote, then (in
    /// the same order) the tags only that remote has. A tag without a date
    /// goes after the dated ones, newest name first.
    pub fn tag_rows(&self) -> Option<Vec<TagRow>> {
        let listing = self.tags.listing.as_ref()?;
        let known = self.known_tags();
        let mut rows: Vec<TagRow> = listing
            .tags
            .iter()
            .map(|tag| TagRow {
                name: tag.name.clone(),
                commit: tag.commit.clone(),
                annotated: tag.annotated,
                date: tag.date,
                subject: tag.subject.clone(),
                tagger: tag.tagger.clone(),
                state: match known.map(|k| k.get(&tag.name)) {
                    None => TagState::Unknown,
                    Some(None) => TagState::Local,
                    Some(Some(theirs)) if *theirs == tag.commit => TagState::Pushed,
                    Some(Some(_)) => TagState::Differs,
                },
            })
            .collect();
        if let Some(known) = known {
            let local: HashSet<&str> = listing.tags.iter().map(|t| t.name.as_str()).collect();
            for (name, commit) in known {
                if local.contains(name.as_str()) {
                    continue;
                }
                let here = listing.remote_commits.get(commit);
                rows.push(TagRow {
                    name: name.clone(),
                    commit: commit.clone(),
                    annotated: false,
                    date: here.map(|(date, _)| *date),
                    subject: here.map(|(_, s)| s.clone()).unwrap_or_default(),
                    tagger: String::new(),
                    state: TagState::RemoteOnly,
                });
            }
        }
        rows.sort_by(|a, b| match (a.date, b.date) {
            (Some(x), Some(y)) => y.cmp(&x).then_with(|| b.name.cmp(&a.name)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.name.cmp(&a.name),
        });
        Some(rows)
    }

    /// Local tag `name` as the last listing read it (its whole message for
    /// a tooltip).
    pub fn tag_info(&self, name: &str) -> Option<&TagInfo> {
        self.tags
            .listing
            .as_ref()?
            .tags
            .iter()
            .find(|t| t.name == name)
    }

    /// Whether the default remote's tags are known (a fetch read them, now
    /// or in an earlier run).
    pub fn remote_tags_known(&self) -> bool {
        self.known_tags().is_some()
    }

    /// The local tags the default remote lacks, in [`Self::tag_rows`]
    /// order; `None` while its tags are not known.
    pub fn local_only_tags(&self) -> Option<Vec<String>> {
        self.known_tags()?;
        Some(
            self.tag_rows()?
                .into_iter()
                .filter(|r| r.state == TagState::Local)
                .map(|r| r.name)
                .collect(),
        )
    }
}

impl Runtime {
    /// Reads `key`'s tags in the background; [`RuntimeEvent::TagsLoaded`]
    /// follows ([`RepoState::tag_rows`]). Label [`TAGS_JOB_LABEL`].
    pub fn load_tags(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let local: HashSet<String> = state
            .refs()
            .map(|refs| {
                refs.iter()
                    .filter(|r| r.kind == RefKind::Tag)
                    .map(|r| r.short_name.clone())
                    .collect()
            })
            .unwrap_or_default();
        // The commits of the tags only the remote has, as now known.
        let mut remote_oids: Vec<String> = state
            .known_tags()
            .map(|known| {
                known
                    .iter()
                    .filter(|(name, _)| !local.contains(name.as_str()))
                    .map(|(_, oid)| oid.clone())
                    .collect()
            })
            .unwrap_or_default();
        remote_oids.sort_unstable();
        remote_oids.dedup();
        let spec = JobSpec::read(key, TAGS_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let tags = backend.tags(&toplevel, cancel)?;
            let remote_commits = backend.commit_summaries(&toplevel, &remote_oids, cancel)?;
            Ok(JobOutput::Tags(Box::new(TagListing {
                tags,
                remote_commits,
            })))
        })
        .with_priority(JobPriority::Interactive)
        .superseding();
        Some(self.scheduler.submit(spec))
    }

    /// Fetches tag `name` (only it) from the default remote. Label
    /// [`FETCH_TAG_JOB_LABEL`].
    pub fn fetch_tag(&self, key: &Path, name: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let remote = self.repos.get(key)?.default_remote()?;
        let op = SyncOp::FetchTag {
            remote,
            name: name.to_owned(),
        };
        let refresh = RefreshSet::EMPTY.with(RefreshKind::Refs);
        Some(self.scheduler.submit(JobSpec::write(
            key,
            FETCH_TAG_JOB_LABEL,
            refresh,
            move |ctx| {
                ctx.about(op.object());
                let progress = Box::new(ctx.progress_sink());
                ctx.backend()
                    .sync(&toplevel, &op, progress, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Pushes those of `names` the default remote is known to lack, in one
    /// push; a tag it has (at the same or another commit) is skipped, never
    /// forced. `None` when none is left or the remote's tags are not
    /// known. Label [`PUSH_TAGS_JOB_LABEL`].
    pub fn push_tags(&self, key: &Path, names: &[String]) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let remote = state.default_remote()?;
        let known = state.known_tags()?;
        let names: Vec<String> = names
            .iter()
            .filter(|n| !known.contains_key(n.as_str()))
            .cloned()
            .collect();
        if names.is_empty() {
            return None;
        }
        let op = SyncOp::Push(PushSpec::tags(&remote, &names));
        let refresh = RefreshSet::EMPTY.with(RefreshKind::Refs);
        Some(self.scheduler.submit(JobSpec::write(
            key,
            PUSH_TAGS_JOB_LABEL,
            refresh,
            move |ctx| {
                ctx.about(op.object());
                let progress = Box::new(ctx.progress_sink());
                ctx.backend()
                    .sync(&toplevel, &op, progress, ctx.cancel_token())
                    .map(|()| JobOutput::TagPushed { remote, names })
            },
        )))
    }

    /// Deletes tag `name` on the default remote, leaving any local tag of
    /// that name. Label [`DELETE_REMOTE_TAG_JOB_LABEL`].
    pub fn delete_remote_tag(&self, key: &Path, name: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let remote = self.repos.get(key)?.default_remote()?;
        let refspec = format!(":refs/tags/{name}");
        let name = name.to_owned();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            DELETE_REMOTE_TAG_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Tag, name.as_str()));
                let progress = Box::new(ctx.progress_sink());
                let op = SyncOp::Push(PushSpec {
                    remote: remote.clone(),
                    refspecs: vec![refspec],
                    set_upstream: false,
                    force_with_lease: None,
                });
                ctx.backend()
                    .sync(&toplevel, &op, progress, ctx.cancel_token())
                    .map(|()| JobOutput::TagDeleted { remote, name })
            },
        )))
    }

    /// Keeps the listing [`Runtime::load_tags`] read; `true` when it took
    /// the event.
    pub(super) fn apply_tags_event(
        &mut self,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label != TAGS_JOB_LABEL {
            return false;
        }
        let finished = match kind {
            EventKind::Finished(Err(e)) if e.kind == GitErrorKind::Cancelled => None,
            EventKind::Finished(result) => Some(result),
            _ => None,
        };
        if let (Some(result), Some(state)) = (finished, self.repos.get_mut(repo)) {
            state.tags.listing = match result {
                Ok(JobOutput::Tags(listing)) => Some(listing.as_ref().clone()),
                // A failed read keeps what was shown.
                _ => Some(state.tags.listing.take().unwrap_or_default()),
            };
            out.push(RuntimeEvent::TagsLoaded {
                repo: repo.to_path_buf(),
            });
        }
        true
    }
}
