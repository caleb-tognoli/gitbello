//! The Files view's file as a view of its draft ([`DiffSlot::Files`]): the
//! working copy's text, typed in like any other view's. While a draft of it
//! is held here the slot draws the draft's text and nothing reads the file
//! for it: the check of the files being edited does ([`super::disk`]). A
//! version's file has no draft.

use super::*;
use crate::runtime::files_view::sync_changes;

impl RepoState {
    /// The working copy's file the Files view shows, if it shows one.
    pub(super) fn files_path(&self) -> Option<PathBuf> {
        self.files_view()?.working_path().map(PathBuf::from)
    }

    /// Whether the Files view's file can be typed in: a text file of the
    /// working copy (a conflicted one too, markers and all), or one with
    /// unsaved edits whatever became of it on disk.
    pub(super) fn files_editable(&self) -> bool {
        let Some(files) = self.files_view() else {
            return false;
        };
        let Some(path) = files.working_path() else {
            return false;
        };
        files.takes_typing() || self.drafts.is_dirty(Path::new(path))
    }

    /// The Files slot draws its draft's text, or the file on disk again when
    /// the draft has none to show. A hidden view is left for when it shows,
    /// a file it never drew for [`sync_files_draft`].
    pub(super) fn show_files_draft(&mut self, scheduler: &JobScheduler) -> Shown {
        let changed = self.draw_files_draft(scheduler, None);
        Shown {
            changed,
            reload_git: false,
        }
    }

    fn draw_files_draft(&mut self, scheduler: &JobScheduler, generation: Option<&mut u64>) -> bool {
        let Some(files) = self.files_view.as_deref_mut() else {
            return false;
        };
        let Some(view) = self.drafts.view(DiffSlot::Files) else {
            return false;
        };
        if files.working_path().map(Path::new) != Some(view.path.as_path()) {
            return false;
        }
        let reading = view.read.is_some();
        let Some(text) = self.drafts.text_of(&view.path) else {
            // Not text any more, or gone, with nothing unsaved.
            return !reading && files.show_disk();
        };
        // The file is no text now, and nothing of it is unsaved.
        if text.has_conflict() && !text.is_dirty() {
            let released = files.show_disk();
            leave_draft(scheduler, self, DiffSlot::Files);
            return released;
        }
        let caret = view.caret.map(|(line, _)| line);
        let changed = files.show_draft(text, generation);
        if changed {
            submit_file_states(scheduler, &self.key, files.file_mut());
        }
        let shows = files.is_visible();
        shows && sync_changes(self, caret) || changed
    }
}

/// Brings the Files slot in line with the file it shows: its view of
/// another file's draft goes, and it draws the draft of a file with unsaved
/// edits. Returns whether it draws something else now.
pub(in crate::runtime) fn sync_files_draft(
    scheduler: &JobScheduler,
    generation: &mut u64,
    state: &mut RepoState,
) -> bool {
    let path = state.files_path();
    let held = state.drafts.view(DiffSlot::Files).map(|v| v.path.clone());
    if held.is_some() && held != path {
        leave_draft(scheduler, state, DiffSlot::Files);
    }
    let Some(path) = path else {
        return false;
    };
    if state.drafts.view(DiffSlot::Files).is_none() {
        if !state.drafts.holds(&path) {
            let files = state.files_view.as_deref_mut();
            return files.is_some_and(FilesView::show_disk);
        }
        state.drafts.attach(DiffSlot::Files, &path, ViewKind::Text);
        read_files_draft(scheduler, state);
    }
    let behind = state.files_view().is_some_and(FilesView::is_behind);
    behind && state.draw_files_draft(scheduler, Some(generation))
}

/// Reads the file of the Files slot's draft again. What the view shows of
/// it stands in for the first read when the file's host is out of reach.
pub(super) fn read_files_draft(scheduler: &JobScheduler, state: &mut RepoState) {
    let shown = state.files_view().and_then(FilesView::disk_text);
    let Some(view) = state.drafts.view_mut(DiffSlot::Files) else {
        return;
    };
    view.error = None;
    let path = view.path.clone();
    submit_read(scheduler, state, &path, Some(DiffSlot::Files), None, shown);
}

/// The Files slot's draft was dropped: it draws `disk`, what the file last
/// held, until it is read again.
pub(super) fn show_files_disk(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    disk: Option<&[u8]>,
) {
    let Some(files) = state.files_view.as_deref_mut() else {
        return;
    };
    let path = files.working_path().map(PathBuf::from);
    let text = path.zip(disk).and_then(|(p, d)| Draft::new(&p, d).ok());
    if files.show_last_read(text.as_ref()) {
        submit_file_states(scheduler, &state.key, files.file_mut());
    }
    sync_changes(state, None);
}

/// Finds the line states of the draft's text the Files slot draws, and a
/// Markdown file's preview, keeping the current ones until they land.
fn submit_file_states(scheduler: &JobScheduler, key: &Path, diff: Option<&mut DiffState>) {
    let Some(diff) = diff else {
        return;
    };
    if let Some((job, _)) = diff.states_job.take() {
        scheduler.cancel(job);
    }
    let path = diff.target.path.clone();
    let coloured = diff.syntax.language.is_some();
    let (Some(text), true) = (
        diff.old.clone(),
        coloured || markdown::is_markdown_path(&path),
    ) else {
        return;
    };
    let (generation, syntax) = (diff.generation, diff.syntax);
    let job = scheduler.submit(JobSpec::read(key, LINE_STATES_JOB_LABEL, move |ctx| {
        let cancel = ctx.cancel_token();
        let stop = || cancel.is_cancelled();
        let states =
            LineStates::of_text(&syntax, text.bytes(), stop).ok_or_else(cancelled_states)?;
        let markdown = markdown::file_document(&path, text.bytes());
        Ok(JobOutput::LineStates(Box::new(StatesOutput {
            target: StatesTarget::Diff(DiffSlot::Files, generation),
            old: Some(Arc::new(states)),
            new: None,
            skipped: false,
            old_file: None,
            markdown: markdown.map(Arc::new),
        })))
    }));
    diff.states_job = Some((job, generation));
}

impl Runtime {
    /// The file `slot` shows was typed in: in the Files view its preview tab
    /// stays from now on.
    pub(super) fn typed_in_files(&mut self, key: &Path, slot: DiffSlot) {
        if slot != DiffSlot::Files {
            return;
        }
        let files = self.repos.get_mut(key).and_then(|s| s.files_view.as_mut());
        if files.is_some_and(|files| files.keep_current_tab()) {
            self.pending.push(RuntimeEvent::FilesViewChanged {
                repo: key.to_path_buf(),
            });
        }
    }
}
