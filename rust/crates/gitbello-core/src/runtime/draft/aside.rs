//! Discarding files that have unsaved edits: nothing is saved first. The
//! discard backs up the files on disk as always, and once it went through
//! their texts are set aside with their undo history. Undoing it puts both
//! back: the files on disk, then the texts as unsaved edits of them.

use super::held::DraftFile;
use super::*;

/// The texts of a discard's files.
pub(in crate::runtime) type Texts = Vec<(PathBuf, DraftFile)>;

/// What is known of the discards of one worktree besides their backups.
#[derive(Debug, Default)]
pub(in crate::runtime) struct Asides {
    /// Discards running, with their files that have unsaved edits.
    discarding: Vec<(JobId, Vec<PathBuf>)>,
    /// Texts by the discard that dropped them, newest last.
    kept: Vec<(JobId, Texts)>,
    /// Undos running: the job, the discard's and its backup, put back when
    /// it failed.
    undoing: Vec<(JobId, Option<JobId>, DiscardBackup)>,
}

fn take<T>(list: &mut Vec<T>, found: impl Fn(&T) -> bool) -> Option<T> {
    let at = list.iter().position(found)?;
    Some(list.remove(at))
}

impl RepoState {
    /// Keeps `backup` for Edit → Undo as the discard job `job` made.
    pub(in crate::runtime) fn keep_discard(&mut self, job: JobId, backup: DiscardBackup) {
        self.discards.push(backup);
        let excess = self.discards.len().saturating_sub(MAX_DISCARD_UNDO);
        self.discards.drain(..excess);
        self.undo_pushed(UndoKind::Discard, job);
    }

    /// The files undoing the newest discard writes or brings unsaved edits
    /// back to: one that had nothing but those has no backup.
    pub(in crate::runtime) fn undo_discard_files(&self) -> Vec<PathBuf> {
        let Some(backup) = self.discards.last() else {
            return Vec::new();
        };
        let made_by = self.undo_order.newest_of(UndoKind::Discard);
        let kept = self.asides.kept.iter();
        let texts = kept
            .filter(|(job, _)| Some(*job) == made_by)
            .flat_map(|(_, texts)| texts.iter().map(|(path, _)| path));
        let files = backup.files.iter().map(|f| &f.path);
        files.chain(texts).cloned().collect()
    }

    /// Discard job `job` drops the unsaved edits of `paths` too.
    pub(in crate::runtime) fn discarding_typed(&mut self, job: JobId, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.asides.discarding.push((job, paths));
        }
    }

    /// Job `job` takes back `backup`, which discard job `made_by` made.
    pub(in crate::runtime) fn undoing_discard(
        &mut self,
        job: JobId,
        made_by: Option<JobId>,
        backup: DiscardBackup,
    ) {
        self.asides.undoing.push((job, made_by, backup));
    }
}

impl Runtime {
    /// What a finished discard, or its undo, does with the unsaved edits of
    /// its files. One that failed leaves them, and can be undone (or its
    /// undo run) again.
    pub(in crate::runtime) fn discard_landed(
        &mut self,
        key: &Path,
        job: JobId,
        kind: &EventKind,
        out: &mut Vec<RuntimeEvent>,
    ) {
        let done = match kind {
            EventKind::Finished(result) => result.is_ok(),
            EventKind::Cancelled => false,
            _ => return,
        };
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if let Some((_, made_by, backup)) = take(&mut state.asides.undoing, |(j, ..)| *j == job) {
            if !done {
                state.keep_discard(made_by.unwrap_or(job), backup);
                return;
            }
            let texts = take(&mut state.asides.kept, |(j, _)| Some(*j) == made_by);
            let mut texts = texts.map(|(_, texts)| texts).unwrap_or_default();
            if let EventKind::Finished(Ok(JobOutput::DiscardUndone(undone))) = kind {
                let left = &undone.left;
                if !left.files.is_empty() {
                    // The typing on a file left alone waits for its old bytes.
                    let files: Vec<PathBuf> = left.files.iter().map(|f| f.path.clone()).collect();
                    let (waiting, back): (Texts, Texts) = texts
                        .into_iter()
                        .partition(|(path, _)| files.contains(path));
                    texts = back;
                    state.keep_left(job, left.clone(), waiting);
                    out.push(RuntimeEvent::DiscardLeft {
                        repo: key.to_path_buf(),
                        job,
                        written: undone.written,
                        files,
                    });
                }
            }
            self.put_texts(key, texts);
            return;
        }
        if let Some(texts) = state.left_restored(job, done) {
            self.put_texts(key, texts);
            return;
        }
        let Some((_, paths)) = take(&mut state.asides.discarding, |(j, _)| *j == job) else {
            return;
        };
        if !done {
            return;
        }
        let texts: Texts = paths
            .into_iter()
            .filter_map(|path| Some((path.clone(), self.discard_one(key, &path)?)))
            .collect();
        if let Some(state) = self.repos.get_mut(key) {
            let kept = &mut state.asides.kept;
            kept.push((job, texts));
            let excess = kept.len().saturating_sub(MAX_DISCARD_UNDO);
            kept.drain(..excess);
        }
    }

    /// Brings `texts` in as the unsaved edits of their files, except of one
    /// typed in meanwhile.
    pub(in crate::runtime) fn put_texts(&mut self, key: &Path, texts: Texts) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let mut ui = Ui {
            scheduler: &self.scheduler,
            generation: &mut self.diff_generation,
            repo: key,
            out: &mut self.pending,
        };
        let mut put = false;
        for (path, text) in texts {
            if state.drafts.holds(&path) {
                continue;
            }
            put = true;
            state.drafts.put(&path, text);
            views_changed(state, &mut ui, &path, false, None);
        }
        if put {
            // The files may have changed while the texts were away.
            check_drafts(&self.scheduler, state);
        }
    }

    /// The unsaved edits of the worktree of session `from` go on in session
    /// `to`: its folder was moved and found again (Locate…). `to` has to be
    /// open and read. Undo histories come along; `from` can close then.
    pub fn move_drafts(&mut self, from: &Path, to: &Path) -> bool {
        if from == to || !self.repos.get(to).is_some_and(RepoState::is_ready) {
            return false;
        }
        let Some(old) = self.repos.get_mut(from) else {
            return false;
        };
        let paths: Vec<PathBuf> = old
            .drafts
            .dirty_paths()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        let texts: Texts = paths
            .into_iter()
            .filter_map(|path| Some((path.clone(), self.discard_one(from, &path)?)))
            .collect();
        self.put_texts(to, texts);
        true
    }
}
