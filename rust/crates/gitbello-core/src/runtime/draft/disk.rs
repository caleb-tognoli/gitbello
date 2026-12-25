//! Drafts whose file no diff or resolver reads again: a status that may mean
//! a change on disk is followed by one job that looks at them all. The
//! watcher and an SSH host's quiet polls hear of these files too, since git
//! may say nothing of them (an ignored file, one that is not a change).

use std::collections::HashSet;
use std::time::{Duration, SystemTime};

use super::rows::advance_rows;
use super::*;

pub const DRAFT_CHECK_JOB_LABEL: &str = "check edited files";

/// A file written this recently can be written again without its time
/// showing it.
const FRESH: Duration = Duration::from_secs(2);

/// How a file looked, from which a later change shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stamp {
    Gone,
    Local { len: u64, modified: SystemTime },
    Host(files::HostFileStamp),
}

/// What a [`DRAFT_CHECK_JOB_LABEL`] job found of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedDraft {
    path: PathBuf,
    /// The file's [`DraftFile::epoch`] when the check was asked for.
    epoch: u64,
    /// `None` when it cannot tell a later change.
    stamp: Option<Stamp>,
    found: Found,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Found {
    /// As at the last check.
    Same,
    Read(Working),
}

/// How the files at `paths` look now (`None` for one that is fresh or
/// unreadable), without reading them; on a host with one request.
fn stamps(paths: &[PathBuf]) -> Result<Vec<Option<Stamp>>, GitError> {
    let failed = |err: std::io::Error| GitError::file(DRAFT_CHECK_JOB_LABEL, &err);
    if paths.iter().any(files::is_remote) {
        let read = files::host_file_stamps(paths).map_err(failed)?;
        return Ok(read.into_iter().map(|s| s.map(Stamp::Host)).collect());
    }
    let read = files::metadata_many(paths).map_err(failed)?;
    let now = SystemTime::now();
    Ok(read
        .into_iter()
        .map(|meta| {
            let meta = match meta {
                Ok(meta) => meta,
                Err(err) => {
                    return (err.kind() == std::io::ErrorKind::NotFound).then_some(Stamp::Gone)
                }
            };
            let modified = meta.modified?;
            // A time ahead of this machine's clock says nothing.
            let age = now.duration_since(modified).ok()?;
            (age > FRESH).then_some(Stamp::Local {
                len: meta.len,
                modified,
            })
        })
        .collect())
}

/// Looks at the files edited here that no diff or resolver shows. Nothing
/// to do without any.
pub(in crate::runtime) fn check_drafts(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let files: Vec<(PathBuf, u64, Option<Stamp>)> = state
        .drafts
        .unread_paths()
        .into_iter()
        .filter_map(|path| {
            let file = state.drafts.file(path)?;
            Some((path.to_path_buf(), file.epoch, file.stamp.clone()))
        })
        .collect();
    if files.is_empty() {
        return;
    }
    let job = scheduler.submit(JobSpec::read(
        &state.key,
        DRAFT_CHECK_JOB_LABEL,
        move |_ctx| {
            let at: Vec<PathBuf> = files.iter().map(|(p, ..)| toplevel.join(p)).collect();
            // Before the bytes: a write in between is read, and shows again.
            let stamps = stamps(&at)?;
            let changed: Vec<usize> = (0..files.len())
                .filter(|&i| stamps[i].is_none() || stamps[i] != files[i].2)
                .collect();
            let wanted: Vec<PathBuf> = changed.iter().map(|&i| at[i].clone()).collect();
            let mut read = read_many_working(&wanted)?.into_iter();
            let mut changed = changed.into_iter().peekable();
            let checked = files
                .into_iter()
                .zip(stamps)
                .enumerate()
                .map(|(i, ((path, epoch, _), stamp))| CheckedDraft {
                    path,
                    epoch,
                    stamp,
                    found: match changed.next_if_eq(&i).and_then(|_| read.next()) {
                        Some(working) => Found::Read(working),
                        None => Found::Same,
                    },
                })
                .collect();
            Ok(JobOutput::DraftsChecked(checked))
        },
    ));
    if let Some(old) = state.drafts.check.replace(job) {
        scheduler.cancel(old);
    }
}

fn read_many_working(paths: &[PathBuf]) -> Result<Vec<Working>, GitError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let read = files::read_many(paths, MAX_DRAFT_BYTES as u64)
        .map_err(|err| GitError::file(DRAFT_CHECK_JOB_LABEL, &err))?;
    Ok(read
        .into_iter()
        .map(|file| match file {
            Err(_) => None,
            Ok((_, true)) => Some(Err(DraftError::TooLarge)),
            Ok((bytes, false)) => Some(Ok(bytes)),
        })
        .collect())
}

/// Applies a finished check: a file that changed is followed as any other
/// read of it is ([`take_disk`]).
pub(super) fn apply_check(state: &mut RepoState, ui: &mut Ui, job: JobId, kind: &EventKind) {
    if state.drafts.check != Some(job) {
        return;
    }
    state.drafts.check = None;
    let EventKind::Finished(Ok(JobOutput::DraftsChecked(checked))) = kind else {
        return;
    };
    let now = Instant::now();
    for one in checked {
        let path = &one.path;
        let Some(file) = state.drafts.file_mut(path) else {
            continue;
        };
        if one.epoch != file.epoch || !file.saves.is_empty() {
            continue;
        }
        file.stamp.clone_from(&one.stamp);
        let Found::Read(working) = &one.found else {
            continue;
        };
        let before = state.drafts.visible(path);
        let was_dirty = state.drafts.is_dirty(path);
        take_disk(state, path, one.epoch, working, now);
        views_changed(state, ui, path, was_dirty, Some(&before));
        settle_draft(ui.scheduler, state, path);
    }
}

impl Drafts {
    /// The files with a text that no view of theirs reads again when it may
    /// have changed: those no diff or resolver shows.
    pub(in crate::runtime) fn unread_paths(&self) -> Vec<&Path> {
        self.held_paths()
            .into_iter()
            .filter(|path| {
                !self
                    .views
                    .iter()
                    .any(|v| v.path == *path && v.kind != ViewKind::Text)
            })
            .collect()
    }

    /// The files with a text, by path.
    fn held_paths(&self) -> Vec<&Path> {
        let mut paths: Vec<&Path> = self
            .files
            .iter()
            .filter(|(_, f)| f.text.is_some())
            .map(|(p, _)| p.as_path())
            .collect();
        paths.sort_unstable();
        paths
    }
}

impl Runtime {
    /// Tells the watcher which files are being edited, the Changes list which
    /// of them it shows for that alone, and the UI when the files with
    /// unsaved edits changed.
    pub(in crate::runtime) fn advance_drafts(&mut self, out: &mut Vec<RuntimeEvent>) {
        for (key, state) in &mut self.repos {
            if !std::mem::take(&mut state.drafts.stirred) {
                continue;
            }
            let held: HashSet<PathBuf> = state
                .drafts
                .held_paths()
                .into_iter()
                .map(Path::to_path_buf)
                .collect();
            if held != state.drafts.watched {
                if let Some(watcher) = &self.watcher {
                    watcher.set_edited_files(key, held.clone());
                }
                state.drafts.watched = held;
            }
            advance_rows(&self.scheduler, state, key, out);
            let unsaved = state.drafts.unsaved();
            if unsaved != state.drafts.reported {
                state.drafts.reported = unsaved;
                out.push(RuntimeEvent::UnsavedFilesChanged { repo: key.clone() });
            }
        }
    }
}
