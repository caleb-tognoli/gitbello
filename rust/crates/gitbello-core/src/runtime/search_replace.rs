//! Replace in Search's results (docs/SEARCH.md § Replace): the listed
//! matches of a working copy's search replaced on disk, all of them, a
//! file's or one line's, as a write job that re-reads each file and
//! replaces only lines that still read as listed
//! ([`crate::search_files::replace_files`]). Each replace that wrote files
//! is one Edit → Undo step ([`UndoKind::SearchReplace`]); its undo leaves
//! files edited since. The status refresh after the job runs the search
//! again, which lists what is left (a capped search's next matches).

use super::*;
use crate::search_files::{
    edits_of, replace_all_in_files, replace_files, undo_replace, ReplaceOutcome, Replacer,
    UndoFile, UndoReplaceOutcome,
};

pub use crate::search_files::ReplaceScope;

/// Label of the jobs that replace in files.
pub const SEARCH_REPLACE_JOB_LABEL: &str = "replace in files";
/// Label of the jobs that undo a replace.
pub const UNDO_SEARCH_REPLACE_JOB_LABEL: &str = "undo replace in files";

/// Replaces Edit → Undo keeps at most.
const MAX_REPLACE_UNDO: usize = 20;
/// The old bytes the kept replaces hold at most; past this the oldest go
/// (the newest always stays).
pub const MAX_REPLACE_UNDO_BYTES: usize = 256 << 20;
/// Finished replaces whose summary is kept for their toast.
const MAX_REPLACE_SUMMARIES: usize = 20;

/// What a finished replace or undo did, for its toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplaceSummary {
    Replaced {
        replaced: usize,
        files: usize,
        /// Files with lines left because they changed since the search.
        changed: Vec<PathBuf>,
        /// Files left because they are not UTF-8 text.
        not_text: Vec<PathBuf>,
        /// All files mode: matches left on removed lines (or deleted files).
        removed: usize,
        /// All files mode: matches left inside conflict blocks.
        in_blocks: usize,
        /// What stopped it before the last file (its host dropped, a file
        /// that can't be written).
        stopped: Option<GitError>,
    },
    Undone {
        restored: usize,
        /// Files edited since the replace, left as they are.
        left: Vec<PathBuf>,
    },
}

/// A repository's replace undos and the summaries of finished replaces.
#[derive(Debug, Default)]
pub(super) struct SearchReplaceState {
    /// Oldest first: the files each replace wrote.
    undo: Vec<Vec<UndoFile>>,
    /// Undos running: the job, the replace's job and its files, put back
    /// when the undo failed.
    undoing: Vec<(JobId, Option<JobId>, Vec<UndoFile>)>,
    done: Vec<(JobId, ReplaceSummary)>,
}

impl SearchReplaceState {
    pub(super) fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Keeps the newest undos within [`MAX_REPLACE_UNDO`] and
    /// [`MAX_REPLACE_UNDO_BYTES`].
    fn trim(&mut self) {
        let bytes = |undo: &[Vec<UndoFile>]| -> usize {
            undo.iter().flatten().map(|f| f.before.len()).sum()
        };
        while self.undo.len() > MAX_REPLACE_UNDO
            || (self.undo.len() > 1 && bytes(&self.undo) > MAX_REPLACE_UNDO_BYTES)
        {
            self.undo.remove(0);
        }
    }

    fn finished(&mut self, job: JobId, summary: ReplaceSummary) {
        self.done.push((job, summary));
        let excess = self.done.len().saturating_sub(MAX_REPLACE_SUMMARIES);
        self.done.drain(..excess);
    }
}

impl RepoState {
    /// What replace (or undo) job `job` did, once it finished.
    pub fn search_replaced(&self, job: JobId) -> Option<&ReplaceSummary> {
        self.search_replace
            .done
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, s)| s)
    }

    /// The files a replace of `scope` in the search's results writes.
    pub(super) fn replaced_files(&self, scope: ReplaceScope) -> Vec<PathBuf> {
        let results = self.repo_search.as_ref().and_then(|s| s.results());
        let edits = results.map(|r| edits_of(&r, scope)).unwrap_or_default();
        edits.into_iter().map(|e| e.path).collect()
    }

    /// The files undoing the newest replace writes.
    pub(super) fn replace_undo_files(&self) -> Vec<PathBuf> {
        let newest = self.search_replace.undo.last().into_iter().flatten();
        newest.map(|f| f.path.clone()).collect()
    }

    /// The old bytes the kept replace undos hold.
    pub fn search_replace_undo_bytes(&self) -> usize {
        self.search_replace
            .undo
            .iter()
            .flatten()
            .map(|f| f.before.len())
            .sum()
    }
}

impl Runtime {
    /// Replaces the listed matches `scope` names with `template` (Find in
    /// file's rules), in a working copy's search; `None` for a commit's
    /// search, without results or matches. The summary is
    /// [`RepoState::search_replaced`]. Label [`SEARCH_REPLACE_JOB_LABEL`].
    pub fn replace_search(
        &mut self,
        key: &Path,
        scope: ReplaceScope,
        template: &str,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let search = state.repo_search.as_ref()?;
        let query = search.query();
        if !search.shows_working_copy() {
            return None;
        }
        let replacer = Replacer::new(query, template).ok()?;
        let edits = edits_of(&*search.results()?, scope);
        if edits.is_empty() {
            return None;
        }
        self.clear_of_unsaved(key, &WriteReach::Replace(scope))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            SEARCH_REPLACE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                let paths: Vec<&PathBuf> = edits.iter().map(|e| &e.path).collect();
                ctx.about(Object::files(&paths));
                replace_files(&toplevel, &edits, &replacer, ctx.cancel_token())
                    .map(|outcome| JobOutput::SearchReplaced(Box::new(outcome)))
            },
        )))
    }

    /// Replace all in Changes' All files mode: every match of the stream's
    /// Find counted so far replaced with `template` in the files of its
    /// cards, on disk, as one Edit → Undo step shared with Search's
    /// replaces (the same summary, [`RepoState::search_replaced`]); lines
    /// inside a conflicted file's markers are left. `None` without a query
    /// or counted matches, or while one of the files has unsaved edits (they
    /// are saved or discarded first). Label [`SEARCH_REPLACE_JOB_LABEL`].
    pub fn replace_stream_find(&mut self, key: &Path, template: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let query = state.streams.query(StreamHost::Changes)?.clone();
        let files = state.stream_replace_files();
        if files.is_empty() {
            return None;
        }
        self.clear_of_unsaved(key, &WriteReach::ReplaceStream)?;
        let template = template.to_owned();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            SEARCH_REPLACE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                let paths: Vec<&PathBuf> = files.iter().map(|f| &f.path).collect();
                ctx.about(Object::files(&paths));
                replace_all_in_files(&toplevel, &files, &query, &template, ctx.cancel_token())
                    .map(|outcome| JobOutput::SearchReplaced(Box::new(outcome)))
            },
        )))
    }

    /// Takes back the newest replace (Edit → Undo): each file it wrote gets
    /// its bytes back unless edited since. Label
    /// [`UNDO_SEARCH_REPLACE_JOB_LABEL`].
    pub fn undo_search_replace(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.clear_of_unsaved(key, &WriteReach::UndoReplace)?;
        let state = self.repos.get_mut(key)?;
        let files = state.search_replace.undo.pop()?;
        let replaced_by = state.undo_popped(UndoKind::SearchReplace);
        let kept = files.clone();
        let job = self.scheduler.submit(JobSpec::write(
            key,
            UNDO_SEARCH_REPLACE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                let paths: Vec<&PathBuf> = files.iter().map(|f| &f.path).collect();
                ctx.about(Object::files(&paths));
                undo_replace(&toplevel, &files)
                    .map(|outcome| JobOutput::SearchReplaceUndone(Box::new(outcome)))
            },
        ));
        state.search_replace.undoing.push((job, replaced_by, kept));
        Some(job)
    }

    /// Keeps a finished replace's undo and summary, and an undo's summary.
    pub(super) fn apply_search_replace_event(state: &mut RepoState, job: JobId, kind: &EventKind) {
        if let Some(failed) = undo_failed(kind) {
            let undoing = &mut state.search_replace.undoing;
            if let Some(at) = undoing.iter().position(|(id, ..)| *id == job) {
                let (_, replaced_by, files) = undoing.remove(at);
                // One that failed halfway (its host dropped) runs again:
                // files already put back need nothing.
                if let (true, Some(replaced_by)) = (failed, replaced_by) {
                    state.search_replace.undo.push(files);
                    state.undo_pushed(UndoKind::SearchReplace, replaced_by);
                }
            }
        }
        match kind {
            EventKind::Finished(Ok(JobOutput::SearchReplaced(outcome))) => {
                let ReplaceOutcome {
                    replaced,
                    written,
                    changed,
                    not_text,
                    removed,
                    in_blocks,
                    stopped,
                    unsure,
                } = outcome.as_ref();
                state.search_replace.finished(
                    job,
                    ReplaceSummary::Replaced {
                        replaced: *replaced,
                        files: written.len(),
                        changed: changed.clone(),
                        not_text: not_text.clone(),
                        removed: *removed,
                        in_blocks: *in_blocks,
                        stopped: stopped.clone(),
                    },
                );
                if !(written.is_empty() && unsure.is_empty()) {
                    let files = written.iter().chain(unsure).cloned().collect();
                    state.search_replace.undo.push(files);
                    state.search_replace.trim();
                    state.undo_pushed(UndoKind::SearchReplace, job);
                }
            }
            EventKind::Finished(Ok(JobOutput::SearchReplaceUndone(outcome))) => {
                let UndoReplaceOutcome { restored, left } = outcome.as_ref();
                state.search_replace.finished(
                    job,
                    ReplaceSummary::Undone {
                        restored: restored.len(),
                        left: left.clone(),
                    },
                );
            }
            _ => {}
        }
    }
}
