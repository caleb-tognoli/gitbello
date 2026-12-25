//! Taking back a discard, an applied patch or a restored version without
//! losing what was edited since: a file as the operation left it gets its old
//! bytes back, one edited since gets the old lines beside the newer ones
//! ([`crate::line_merge`]), and one where they clash is left alone. The files
//! left can still be put back whole ([`Runtime::restore_left`]), one more
//! step to undo.

use super::draft::Texts;
use super::*;
use crate::backend::IndexBackup;
use crate::line_merge;

/// Label of [`Runtime::restore_left`]'s job.
pub const RESTORE_LEFT_JOB_LABEL: &str = "restore discarded files";

/// A file an operation wrote over: blob ids of its bytes, empty for no file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackedFile {
    pub path: PathBuf,
    /// Before the operation.
    pub before: String,
    /// As the operation left it; `None`: it could not be read, so the file
    /// counts as edited since.
    pub after: Option<String>,
}

/// A discard's backups (or an applied patch's): the files' bytes and, after
/// a 3-way apply, their index entries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscardBackup {
    pub files: Vec<BackedFile>,
    pub index: Option<IndexBackup>,
    /// Pushed by an applied patch (Edit → Undo names it).
    pub patch: bool,
}

impl DiscardBackup {
    /// The backup of an operation that just ended: `before` is what
    /// [`GitBackend::backup`] said ahead of it. Never fails, as the files
    /// are written already.
    pub(super) fn after(
        backend: &dyn GitBackend,
        toplevel: &Path,
        before: Vec<(PathBuf, String)>,
    ) -> Self {
        let paths: Vec<PathBuf> = before.iter().map(|(path, _)| path.clone()).collect();
        // Not the job's token: cancelled now, the backup would be lost.
        let now = held(backend, toplevel, &paths, &CancelToken::new()).ok();
        let files = before
            .into_iter()
            .map(|(path, before)| {
                let after = now.as_ref().map(|now| oid_in(now, &path));
                BackedFile {
                    path,
                    before,
                    after,
                }
            })
            .collect();
        Self {
            files,
            index: None,
            patch: false,
        }
    }

    fn paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|f| f.path.clone()).collect()
    }
}

/// The blob ids of what `paths` hold now, without the missing ones.
fn held(
    backend: &dyn GitBackend,
    toplevel: &Path,
    paths: &[PathBuf],
    cancel: &CancelToken,
) -> Result<HashMap<PathBuf, String>, GitError> {
    Ok(backend
        .backup(toplevel, paths, cancel)?
        .into_iter()
        .collect())
}

/// `path`'s id in `held`, empty for no file.
fn oid_in(held: &HashMap<PathBuf, String>, path: &Path) -> String {
    held.get(path).cloned().unwrap_or_default()
}

/// What undoing a discard did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscardUndone {
    /// Files that hold their old lines again.
    pub written: usize,
    /// Those left as they are: edits made since clash with the old lines.
    pub left: DiscardBackup,
}

/// The files an undone discard left, with the unsaved edits it had dropped.
#[derive(Debug)]
pub(super) struct Left {
    /// The undo's job.
    undone: JobId,
    backup: DiscardBackup,
    texts: Texts,
    /// The job putting them back.
    restoring: Option<JobId>,
}

/// The old lines of `file` in what it holds now, the blob `now`; `None`
/// when they clash with the edits made since or it is no text.
fn merged(
    backend: &dyn GitBackend,
    toplevel: &Path,
    file: &BackedFile,
    now: &str,
    cancel: &CancelToken,
) -> Result<Option<Vec<u8>>, GitError> {
    let Some(after) = &file.after else {
        return Ok(None);
    };
    let oids = [after.clone(), now.to_owned(), file.before.clone()];
    if oids.iter().any(String::is_empty) {
        return Ok(None);
    }
    let blobs = backend.blobs(toplevel, &oids, OLD_FILE_LIMIT, cancel)?;
    let [Some(after), Some(now), Some(before)] = blobs.as_slice() else {
        return Ok(None);
    };
    if [after, now, before].iter().any(|bytes| bytes.contains(&0)) {
        return Ok(None);
    }
    Ok(line_merge::merge(after, now, before))
}

/// Puts the files of `backup` back, keeping what was edited since. All of
/// them are read first: a host that drops leaves every file as it is.
pub(super) fn put_back(
    backend: &dyn GitBackend,
    toplevel: &Path,
    backup: DiscardBackup,
    cancel: &CancelToken,
) -> Result<DiscardUndone, GitError> {
    let now = held(backend, toplevel, &backup.paths(), cancel)?;
    let mut whole = Vec::new();
    let mut mixed = Vec::new();
    let mut undone = DiscardUndone::default();
    for file in backup.files {
        let current = oid_in(&now, &file.path);
        if current == file.before {
            // Already so (an undo that failed halfway).
            undone.written += 1;
        } else if current.is_empty() || file.after.as_ref() == Some(&current) {
            // Deleted since, there is no edit to lose. A folder in its place
            // fails the job, and the undo can run again once it is gone.
            whole.push((file.path, file.before));
        } else if let Some(bytes) = merged(backend, toplevel, &file, &current, cancel)? {
            mixed.push((file.path, bytes));
        } else {
            undone.left.files.push(file);
        }
    }
    undone.written += whole.len() + mixed.len();
    undone.left.patch = backup.patch;
    backend.restore_backup(toplevel, &whole, cancel)?;
    for (path, bytes) in mixed {
        let target = toplevel.join(path);
        crate::files::write(&target, bytes).map_err(|err| GitError::file("undo discard", &err))?;
    }
    // The index last: it refreshes its entries against the files just
    // written back.
    if let Some(index) = backup.index {
        let left = |path: &PathBuf| undone.left.files.iter().any(|f| f.path == *path);
        let (left_paths, paths) = index.paths.iter().cloned().partition(left);
        let (left_entries, entries) = index.entries.into_iter().partition(|e| left(&e.path));
        backend.restore_index(toplevel, &IndexBackup { paths, entries }, cancel)?;
        undone.left.index = Some(IndexBackup {
            paths: left_paths,
            entries: left_entries,
        });
    }
    Ok(undone)
}

impl RepoState {
    /// Keeps the files that undo job `undone` left.
    pub(super) fn keep_left(&mut self, undone: JobId, backup: DiscardBackup, texts: Texts) {
        self.left.push(Left {
            undone,
            backup,
            texts,
            restoring: None,
        });
        let excess = self.left.len().saturating_sub(MAX_DISCARD_UNDO);
        self.left.drain(..excess);
    }

    /// Restore job `job` ended: the texts to bring back once it went
    /// through. One that failed can be asked for again.
    pub(super) fn left_restored(&mut self, job: JobId, done: bool) -> Option<Texts> {
        let at = self.left.iter().position(|l| l.restoring == Some(job))?;
        if done {
            return Some(self.left.remove(at).texts);
        }
        self.left[at].restoring = None;
        None
    }
}

impl Runtime {
    /// Writes the old bytes of the files undo job `undone` left alone over
    /// what was edited since, which [`Self::undo_discard`] brings back.
    /// `None` once done, while it runs, or when unsaved edits are in the way.
    /// Label [`RESTORE_LEFT_JOB_LABEL`].
    pub fn restore_left(&mut self, key: &Path, undone: JobId) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let of = |l: &&Left| l.undone == undone && l.restoring.is_none();
        let backup = self.repos.get(key)?.left.iter().find(of)?.backup.clone();
        let paths = backup.paths();
        self.clear_of_unsaved(key, &WriteReach::Files(paths.clone()))?;
        let job = self.scheduler.submit(JobSpec::write(
            key,
            RESTORE_LEFT_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&paths));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let now = held(backend, &toplevel, &paths, cancel)?;
                let current = paths.iter().map(|p| (p.clone(), oid_in(&now, p))).collect();
                let index = match &backup.index {
                    Some(index) => Some(backend.backup_index(&toplevel, &index.paths, cancel)?),
                    None => None,
                };
                let files: Vec<(PathBuf, String)> = backup
                    .files
                    .into_iter()
                    .map(|f| (f.path, f.before))
                    .collect();
                backend.restore_backup(&toplevel, &files, cancel)?;
                if let Some(index) = &backup.index {
                    backend.restore_index(&toplevel, index, cancel)?;
                }
                let mut taken = DiscardBackup::after(backend, &toplevel, current);
                taken.index = index;
                Ok(JobOutput::Discarded(Box::new(taken)))
            },
        ));
        let state = self.repos.get_mut(key)?;
        if let Some(left) = state.left.iter_mut().find(|l| l.undone == undone) {
            left.restoring = Some(job);
        }
        Some(job)
    }
}
