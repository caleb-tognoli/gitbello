//! Quiet polls of a repository on an SSH host (docs/SSH.md): a status that
//! found nothing new is followed by one cheap request for the times of the
//! files it lists. When those are the same too, what a status is followed by
//! (the open diff, blame, Search, …) is not read again.

use std::path::PathBuf;

use super::files_view::files_after_quiet_poll;
use super::repo_search::repo_search_after_status;
use super::{after_same_status, amend, ignore, RepoState, RuntimeEvent};
use crate::files::{self, HostStamp};
use crate::git::GitError;
use crate::jobs::{EventKind, JobId, JobOutput, JobScheduler, JobSpec};

pub const HOST_STAMP_JOB_LABEL: &str = "check changed files";

/// With more changed files than this, every poll reads everything.
const MAX_FILES: usize = 1000;

/// What is known of an SSH worktree's files between polls.
#[derive(Debug, Default)]
pub(super) struct HostStamps {
    /// The files' times when what follows a status was last read; `None`
    /// when the next status must be followed by those reads.
    seen: Option<HostStamp>,
    job: Option<JobId>,
}

impl HostStamps {
    /// The next status is followed by every read, whatever the files say.
    pub(super) fn forget(&mut self) {
        self.seen = None;
        self.job = None;
    }
}

/// What the reads after a status depend on beside the status itself: the
/// changed files, those with hidden edits, those edited here that no diff
/// shows, and the repository's settings.
/// `None` when that is too much to check.
fn stamped_files(state: &RepoState) -> Option<Vec<PathBuf>> {
    let toplevel = state.toplevel.as_ref()?;
    let common = &state.paths.as_ref()?.common_dir;
    let status = state.status.as_ref()?;
    if status.changes.len() + status.edits_hidden.len() > MAX_FILES {
        return None;
    }
    let mut out: Vec<PathBuf> = ["config", "info/exclude", "info/attributes"]
        .iter()
        .map(|name| common.join(name))
        .collect();
    for change in &status.changes {
        out.push(toplevel.join(&change.path));
        out.extend(change.original_path.as_ref().map(|p| toplevel.join(p)));
    }
    out.extend(status.edits_hidden.iter().map(|p| toplevel.join(p)));
    for path in state.drafts.unread_paths() {
        if !status.changes.iter().any(|c| c.path == path) {
            out.push(toplevel.join(path));
        }
    }
    Some(out)
}

/// After a status that found nothing new: asks the host for the files'
/// times; what follows the status waits for them ([`apply_host_stamp`]).
/// False when it can't wait: not on a host, or too many files.
pub(super) fn submit_host_stamp(scheduler: &JobScheduler, state: &mut RepoState) -> bool {
    if !files::is_remote(&state.key) {
        return false;
    }
    let Some(paths) = stamped_files(state) else {
        state.host_stamps.forget();
        return false;
    };
    // One under way decides for this status too; what changes after it, the
    // next poll sees.
    if state.host_stamps.job.is_none() {
        let job = scheduler.submit(JobSpec::read(&state.key, HOST_STAMP_JOB_LABEL, move |_| {
            files::host_stamp(&paths)
                .map(JobOutput::HostStamp)
                .map_err(|err| GitError::file(HOST_STAMP_JOB_LABEL, &err))
        }));
        state.host_stamps.job = Some(job);
    }
    true
}

/// The files' times came: the same as before, only what they can't vouch
/// for is read again (ignored files, an open amend); otherwise everything.
pub(super) fn apply_host_stamp(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    generation: &mut u64,
    out: &mut Vec<RuntimeEvent>,
) {
    let stamp = match kind {
        EventKind::Started | EventKind::Progress(_) => return,
        EventKind::Finished(Ok(JobOutput::HostStamp(stamp))) => stamp,
        EventKind::Finished(_) | EventKind::Cancelled => None,
    };
    if state.host_stamps.job != Some(job) {
        return;
    }
    state.host_stamps.job = None;
    let same = stamp.is_some() && stamp == state.host_stamps.seen;
    state.host_stamps.seen = stamp;
    if !same {
        after_same_status(scheduler, state, generation, out);
        return;
    }
    amend::refresh_amend(scheduler, state);
    ignore::reload_ignore_rules(scheduler, state);
    files_after_quiet_poll(state);
    if state
        .repo_search
        .as_ref()
        .is_some_and(|s| s.searches_ignored())
    {
        repo_search_after_status(scheduler, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::{RepoPaths, RepoStatus};

    /// A quiet poll asks for one more file per file edited out of sight, and
    /// for none more without any.
    #[test]
    fn only_files_edited_out_of_sight_join_a_poll() {
        let mut state = RepoState::new(PathBuf::from("repo"));
        state.toplevel = Some(PathBuf::from("repo"));
        state.paths = Some(RepoPaths {
            git_dir: PathBuf::from("repo/.git"),
            common_dir: PathBuf::from("repo/.git"),
            bare: false,
        });
        state.status = Some(RepoStatus {
            edits_hidden: vec!["hidden.txt".into()],
            ..RepoStatus::default()
        });
        let plain = stamped_files(&state).expect("few files");
        assert_eq!(plain.len(), 4);

        state.drafts.hold("notes/build.log".as_ref(), b"text\n");
        let held = stamped_files(&state).expect("few files");
        assert_eq!(held[..4], plain);
        assert_eq!(held[4..], [PathBuf::from("repo/notes/build.log")]);
    }
}
