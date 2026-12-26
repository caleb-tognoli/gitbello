//! The Files view's open files: its tabs, and the current tab's file as
//! [`DiffSlot::Files`]. Only that file is loaded; the ones looked at before
//! stay in memory up to [`KEPT_BYTES`], so going back to a tab or a version
//! shows it at once. One of the working copy is checked for changes then,
//! and after every status refresh while it shows. One being typed in shows
//! its draft's text instead ([`OpenFiles::show_draft`]) and is not read here
//! meanwhile. [`super::marks`] compares its text with the last commit's.

use super::marks::{read_changes, sync_changes, Comparing};
use super::*;
use crate::draft::Draft;
use crate::files_view::open_file::{
    content_id, syntax_of, OpenKind, Opened, ReadOnly, Request, Stamp,
};
use crate::files_view::saved::Saved;
use crate::files_view::tabs::{tab_path, TabId, Tabs};

/// Files kept loaded beside the one shown, in bytes.
const KEPT_BYTES: usize = 64 * 1024 * 1024;

/// A file of a version (`None`: the working copy).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileKey {
    oid: Option<String>,
    pub(super) path: String,
}

/// What is known of a loaded file beside its [`DiffState`].
#[derive(Debug)]
pub(super) struct Shown {
    pub(super) key: FileKey,
    /// `None` until it was read.
    pub(super) kind: Option<OpenKind>,
    pub(super) link: bool,
    pub(super) read_only: Option<ReadOnly>,
    stamp: Option<Stamp>,
    id: Option<String>,
    /// Read whatever its size (Load anyway).
    full: bool,
    /// It may have changed since it was read.
    stale: bool,
    read: Option<Read<Result<Opened, GitError>>>,
    /// It shows its draft's text; `id` is not of what it shows then.
    pub(super) draft: Option<ShownDraft>,
    pub(super) comparing: Comparing,
}

/// What is known of the draft's text a file shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ShownDraft {
    /// The text is not the file's.
    unsaved: bool,
    /// The draft changed since, while the view was hidden.
    behind: bool,
}

#[derive(Debug)]
struct Kept {
    shown: Shown,
    diff: DiffState,
    bytes: usize,
}

/// The tabs and the files loaded for them.
#[derive(Debug, Default)]
pub(super) struct OpenFiles {
    pub(super) tabs: Tabs,
    pub(super) shown: Option<Shown>,
    /// The current tab's file, for the diff viewers.
    pub(super) diff: Option<DiffState>,
    /// Those shown before, the last one last.
    kept: Vec<Kept>,
    /// The pictures of the Markdown file shown are to be read.
    pictures: bool,
    /// Drafts' texts shown so far: names each.
    drafts: u64,
}

impl OpenFiles {
    /// Shows the current tab's file of `version`; whether it was another
    /// one before.
    pub(super) fn show_current(&mut self, version: &Version) -> bool {
        let wanted = self.tabs.current().map(|tab| FileKey {
            oid: version.oid_of(&tab.path).map(str::to_owned),
            path: tab.path.clone(),
        });
        if wanted.as_ref() == self.shown.as_ref().map(|s| &s.key) {
            return false;
        }
        // The draft keeps unsaved text itself: it shows from there again.
        let draft = self.shown.as_ref().and_then(|s| s.draft);
        let unsaved = draft.is_some_and(|d| d.unsaved || d.behind);
        self.show_disk();
        if let (Some(mut shown), Some(mut diff)) = (self.shown.take(), self.diff.take()) {
            if shown.kind.is_some() && !unsaved {
                // A read under way ends here: it is due when shown again.
                shown.stale |= shown.read.take().is_some();
                diff.images_job = None;
                shown.comparing = Comparing::default();
                diff.open_change(None);
                let bytes = diff.approx_bytes();
                self.kept.push(Kept { shown, diff, bytes });
            }
        }
        self.trim(KEPT_BYTES);
        let Some(key) = wanted else {
            return true;
        };
        if let Some(at) = self.kept.iter().position(|k| k.shown.key == key) {
            let kept = self.kept.remove(at);
            let diff = &kept.diff;
            self.pictures = !diff.markdown_images_ready();
            self.shown = Some(Shown {
                stale: kept.shown.stale || key.oid.is_none() || diff.error.is_some(),
                comparing: Comparing::default(),
                ..kept.shown
            });
            self.diff = Some(kept.diff);
            return true;
        }
        let mut diff = DiffState::new(target(&key), false);
        diff.loading = true;
        self.diff = Some(diff);
        self.shown = Some(Shown {
            key,
            kind: None,
            link: false,
            read_only: None,
            stamp: None,
            id: None,
            full: false,
            stale: true,
            read: None,
            draft: None,
            comparing: Comparing::default(),
        });
        true
    }

    /// Drops the files without a tab, then the oldest over `limit` bytes.
    fn trim(&mut self, limit: usize) {
        let tabs = &self.tabs;
        self.kept.retain(|k| tabs.has_path(&k.shown.key.path));
        let mut bytes: usize = self.kept.iter().map(|k| k.bytes).sum();
        while bytes > limit && !self.kept.is_empty() {
            bytes -= self.kept.remove(0).bytes;
        }
    }

    /// The version moved to commit `oid`: the file shown stays until that
    /// commit's is read.
    pub(super) fn follow(&mut self, oid: Option<&str>) {
        if let (Some(shown), Some(diff)) = (self.shown.as_mut(), self.diff.as_mut()) {
            shown.key.oid = oid.map(str::to_owned);
            shown.stale = true;
            shown.read = None;
            diff.target = target(&shown.key);
            self.pictures = true;
            // Looked at in that commit before: one file has one place.
            self.kept.retain(|k| k.shown.key != shown.key);
        }
    }

    /// The working copy's file that shows.
    fn working_path(&self) -> Option<&str> {
        let shown = self.shown.as_ref()?;
        shown.key.oid.is_none().then_some(shown.key.path.as_str())
    }

    /// Shows `draft`'s text as the file's; whether that changed anything. A
    /// file that did not show as text yet takes `generation` for it, and
    /// waits for one without.
    fn show_draft(&mut self, draft: &Draft, generation: Option<&mut u64>) -> bool {
        let (Some(shown), Some(state)) = (self.shown.as_mut(), self.diff.as_mut()) else {
            return false;
        };
        let text_shown = state.shown.is_some() && shown.kind == Some(OpenKind::Text) && !shown.link;
        if !text_shown && generation.is_none() {
            shown.draft = Some(ShownDraft {
                unsaved: draft.is_dirty(),
                behind: true,
            });
            return false;
        }
        shown.read = None;
        shown.stale = false;
        shown.draft = Some(ShownDraft {
            unsaved: draft.is_dirty(),
            behind: false,
        });
        let waited = std::mem::take(&mut state.loading) | state.error.take().is_some();
        let same = |old: &Arc<OldFile>| draft.is_text(old.bytes());
        if text_shown && state.old.as_ref().is_some_and(same) {
            return waited;
        }
        self.drafts += 1;
        let id = format!("draft:{}", self.drafts);
        let bytes = draft.file_bytes();
        let diff = FileDiff::whole_file(&id);
        if let (false, Some(generation)) = (text_shown, generation) {
            shown.kind = Some(OpenKind::Text);
            shown.link = false;
            shown.read_only = None;
            *generation += 1;
            state.generation = *generation;
            state.shown = Some(*generation);
            state.images = None;
            state.images_for = Some(*generation);
            state.markdown = None;
            state.folds.clear();
            state.syntax = syntax_of(&state.target.path, &bytes);
            state.states = DiffStates::default();
            state.states_status = StatesStatus::None;
            state.expansion.set_whole(true);
        }
        state.blank = bytes.is_empty();
        state.diff = Some(diff);
        state.old = Some(Arc::new(OldFile::new(id, bytes)));
        state.relayout();
        true
    }

    /// The file on disk shows again, not a draft's text, once it is read;
    /// whether a draft's text showed. Text the file holds stays without
    /// another look when the read finds it.
    fn show_disk(&mut self) -> bool {
        let (Some(shown), Some(state)) = (self.shown.as_mut(), self.diff.as_ref()) else {
            return false;
        };
        let Some(draft) = shown.draft.take() else {
            return false;
        };
        let old = state.old.as_ref().filter(|_| !draft.unsaved);
        shown.id = old.map(|old| content_id(old.bytes()));
        shown.stamp = None;
        shown.stale = true;
        true
    }

    /// The working copy may have changed. A commit's file never does, but
    /// reading it can fail.
    pub(super) fn refreshed(&mut self) {
        if let (Some(shown), Some(diff)) = (self.shown.as_mut(), self.diff.as_ref()) {
            // A draft follows its file by itself.
            let watched = shown.key.oid.is_none() && shown.draft.is_none();
            shown.stale |= watched || diff.error.is_some();
            shown.comparing.refreshed();
        }
    }

    /// The current tab's file is being read, or waits to be.
    pub(super) fn is_reading(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|s| s.stale || s.read.is_some())
    }
}

/// What a file is shown as: no diff of it is ever read.
fn target(key: &FileKey) -> DiffTarget {
    DiffTarget {
        kind: DiffKind::File,
        path: PathBuf::from(&key.path),
        original_path: None,
        commit: key.oid.clone().map(|oid| CommitSide { oid, parent: None }),
        ignore_whitespace: false,
    }
}

/// Takes in the open file once read, and reads it (again) while it shows.
pub(super) fn advance_open(
    scheduler: &JobScheduler,
    generation: &mut u64,
    state: &mut RepoState,
    out: &mut Vec<RuntimeEvent>,
) {
    let (Some(files), Some(toplevel)) = (state.files_view.as_mut(), state.toplevel.clone()) else {
        return;
    };
    let landed = land_shown(&mut files.open, generation);
    let drawn = sync_files_draft(scheduler, generation, state);
    if sync_changes(state, None) || drawn || landed {
        out.push(RuntimeEvent::DiffChanged {
            repo: state.key.clone(),
            slot: DiffSlot::Files,
        });
    }
    let Some(files) = state.files_view.as_mut() else {
        return;
    };
    if !files.visible || files.is_restoring() {
        return;
    }
    read_shown(scheduler, &state.key, &toplevel, files);
    read_changes(scheduler, &state.key, &toplevel, &mut files.open);
    let loading = files.open.diff.as_ref().is_none_or(DiffState::is_loading);
    if !loading && std::mem::take(&mut files.open.pictures) {
        submit_markdown_images(scheduler, state, DiffSlot::Files);
    }
}

/// Starts reading the current tab's file, or checking it for changes.
fn read_shown(scheduler: &JobScheduler, key: &Path, toplevel: &Path, files: &mut FilesView) {
    let listing = files.listed.then_some(&files.listing);
    let Some(shown) = files.open.shown.as_mut() else {
        return;
    };
    if !shown.stale || shown.read.is_some() || shown.draft.is_some() {
        return;
    }
    shown.stale = false;
    let request = Request {
        oid: shown.key.oid.clone(),
        path: shown.key.path.clone(),
        kind: listing.and_then(|l| l.kind_of(&shown.key.path)),
        full: shown.full,
        stamp: shown.stamp.clone(),
        id: shown.id.clone(),
    };
    let priority = if shown.kind.is_none() {
        JobPriority::Interactive
    } else {
        JobPriority::Normal
    };
    let toplevel = toplevel.to_path_buf();
    shown.read = Some(Read::submit(scheduler, key, priority, move |ctx| {
        request.read(ctx.backend(), &toplevel, ctx.cancel_token())
    }));
}

/// Takes in the current tab's file once read; whether anything it shows
/// changed.
fn land_shown(open: &mut OpenFiles, generation: &mut u64) -> bool {
    let (Some(shown), Some(state)) = (open.shown.as_mut(), open.diff.as_mut()) else {
        return false;
    };
    let result = match take(&mut shown.read) {
        None => return false,
        Some(Landed::Done(result)) => result,
        Some(_) => Err(GitError::new(
            FILES_VIEW_JOB_LABEL,
            GitErrorKind::Cancelled,
            "cancelled",
        )),
    };
    let waited = std::mem::take(&mut state.loading) || state.error.is_some();
    let opened = match result {
        Ok(opened) => opened,
        Err(err) => {
            state.error = Some(err);
            return true;
        }
    };
    state.error = None;
    shown.stamp = opened.stamp;
    let Some(file) = opened.file else {
        return waited;
    };
    if file.id.is_none() && shown.kind.as_ref() == Some(&file.kind) {
        return waited;
    }
    shown.kind = Some(file.kind.clone());
    shown.link = file.link;
    shown.read_only = file.read_only;
    shown.id.clone_from(&file.id);
    let empty = file.text.as_ref().is_some_and(|t| t.bytes().is_empty());
    *generation += 1;
    state.show_file(file, *generation);
    if shown.key.oid.is_none() && !shown.link {
        state.set_blank(empty);
    }
    open.pictures = true;
    true
}

impl FilesView {
    /// The open files.
    pub fn tabs(&self) -> &Tabs {
        &self.open.tabs
    }

    /// The current tab's file as the diff viewers show it
    /// ([`DiffSlot::Files`]).
    pub fn file(&self) -> Option<&DiffState> {
        self.open.diff.as_ref()
    }

    /// What the current tab's file is; `None` without a tab or until it is
    /// read.
    pub fn file_kind(&self) -> Option<&OpenKind> {
        self.open.shown.as_ref()?.kind.as_ref()
    }

    /// The current tab's file is a symbolic link; its text is where it
    /// points.
    pub fn file_is_link(&self) -> bool {
        self.open.shown.as_ref().is_some_and(|s| s.link)
    }

    /// Why the text of the working copy's file cannot be typed in; `None`
    /// when it can, and for what is no text or another version's.
    pub fn file_read_only(&self) -> Option<ReadOnly> {
        let shown = self.open.shown.as_ref()?;
        let text = shown.key.oid.is_none() && shown.kind == Some(OpenKind::Text);
        shown.read_only.filter(|_| text)
    }

    /// The working copy's file that shows (repository-relative).
    pub(in crate::runtime) fn working_path(&self) -> Option<&str> {
        self.open.working_path()
    }

    /// Whether the file that shows is the working copy's, read, and text
    /// that can be typed in.
    pub(in crate::runtime) fn takes_typing(&self) -> bool {
        self.open.working_path().is_some()
            && self.file_kind() == Some(&OpenKind::Text)
            && self.file_read_only().is_none()
    }

    /// The file's text as it is on disk, when that is what shows.
    pub(in crate::runtime) fn disk_text(&self) -> Option<Arc<OldFile>> {
        let shown = self.open.shown.as_ref()?;
        let old = self.open.diff.as_ref()?.old.as_ref();
        old.filter(|_| self.takes_typing() && shown.draft.is_none())
            .cloned()
    }

    /// Whether the file does not show its draft's text as it is now.
    pub(in crate::runtime) fn is_behind(&self) -> bool {
        let shown = self.open.shown.as_ref();
        self.visible && shown.is_some_and(|s| s.draft.is_none_or(|d| d.behind))
    }

    /// [`OpenFiles::show_draft`]; a hidden view takes it when it shows.
    pub(in crate::runtime) fn show_draft(
        &mut self,
        draft: &Draft,
        generation: Option<&mut u64>,
    ) -> bool {
        if self.visible {
            return self.open.show_draft(draft, generation);
        }
        if let Some(shown) = self.open.shown.as_mut() {
            shown.draft = Some(ShownDraft {
                unsaved: draft.is_dirty(),
                behind: true,
            });
        }
        false
    }

    /// Shows `text`, what the file last held, and has it read again.
    pub(in crate::runtime) fn show_last_read(&mut self, text: Option<&Draft>) -> bool {
        let changed = text.is_some_and(|text| self.open.show_draft(text, None));
        self.open.show_disk();
        changed
    }

    /// [`OpenFiles::show_disk`].
    pub(in crate::runtime) fn show_disk(&mut self) -> bool {
        self.open.show_disk()
    }

    /// The file that shows, to change.
    pub(in crate::runtime) fn file_mut(&mut self) -> Option<&mut DiffState> {
        self.open.diff.as_mut()
    }

    /// Makes the current tab stay; whether it was the preview tab.
    pub(in crate::runtime) fn keep_current_tab(&mut self) -> bool {
        let current = self.open.tabs.current().map(|tab| tab.id);
        current.is_some_and(|tab| self.open.tabs.keep(tab))
    }

    /// Whether git ignores the current tab's file, whatever rows the tree
    /// shows. While the ignored files are left out, one on disk that the
    /// listing doesn't have is ignored.
    pub fn file_is_ignored(&self) -> bool {
        let (true, Some(tab)) = (self.version.is_working_copy(), self.open.tabs.current()) else {
            return false;
        };
        let on_disk = || !matches!(self.file_kind(), None | Some(OpenKind::Missing));
        self.listed
            && self
                .listing
                .is_ignored(&tab.path)
                .unwrap_or_else(|| !self.shows_ignored && on_disk())
    }

    /// The status code of the current tab's file, whatever rows the tree
    /// shows; "" for none.
    pub fn file_code(&self) -> &str {
        let tab = self.open.tabs.current().filter(|_| self.listed);
        tab.and_then(|tab| self.marks.of_path(&tab.path))
            .map_or("", |mark| mark.code)
    }

    /// Where the current tab's file is kept.
    pub(in crate::runtime) fn file_slot(&mut self) -> &mut Option<DiffState> {
        &mut self.open.diff
    }

    /// Shows the current tab's file, once the version is known; whether it
    /// was another one before.
    pub(super) fn show_current(&mut self) -> bool {
        !self.is_restoring() && self.open.show_current(&self.version)
    }

    /// The version, tabs and open folders as one text
    /// ([`Runtime::restore_files`] takes it back).
    /// `None` when there is nothing to keep: the working copy, without a tab
    /// or an open folder.
    pub fn state_text(&self) -> Option<String> {
        let version = match &self.pending {
            Some(pending) if pending.first => &pending.spec,
            _ => self.version.spec(),
        };
        let saved = Saved {
            version: version.to_owned(),
            tabs: self.open.tabs.clone(),
            open_folders: self.tree.open_folders(),
        };
        (!saved.is_empty()).then(|| saved.to_text())
    }

    /// Ends the wait for a version: the files asked for meanwhile open, but
    /// those of a version that could not be found (`found` false).
    pub(super) fn open_waiting(&mut self, found: bool) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        for open in pending.opens {
            if found || !open.of_version {
                self.open.tabs.open(&open.path, open.keep);
            }
        }
    }
}

/// A file to open once the version asked for is known.
#[derive(Debug)]
pub(super) struct WaitingOpen {
    path: String,
    keep: bool,
    /// Asked for with the version: not opened without it.
    of_version: bool,
}

impl WaitingOpen {
    pub(super) fn of_version(&self) -> bool {
        self.of_version
    }
}

impl Runtime {
    /// Opens the file at `path` in the version shown: in its tab when it
    /// has one, else in the preview tab, or in a tab of its own that stays
    /// (`keep`). While a version is being resolved it waits for that one.
    pub fn open_in_files(&mut self, key: &Path, path: &str, keep: bool) {
        let Some(path) = tab_path(path) else {
            return;
        };
        self.edit_files_tabs(key, |files| {
            let Some(pending) = files.pending.as_mut() else {
                files.open.tabs.open(&path, keep);
                return true;
            };
            pending.opens.push(WaitingOpen {
                path,
                keep,
                of_version: false,
            });
            false
        });
    }

    /// Goes to version `spec` (as [`Runtime::set_files_version`]) with the
    /// file at `path` open, in one step: nothing of the version before is
    /// read for it, and a version that isn't there opens nothing.
    pub fn open_in_files_at(&mut self, key: &Path, spec: &str, path: &str, keep: bool) {
        let open = tab_path(path).map(|path| WaitingOpen {
            path,
            keep,
            of_version: true,
        });
        self.ask_files_version(key, spec, open);
    }

    pub fn select_files_tab(&mut self, key: &Path, tab: TabId) {
        self.edit_files_tabs(key, |files| files.open.tabs.select(tab));
    }

    /// Selects the next tab in the row, or the one before.
    pub fn step_files_tab(&mut self, key: &Path, forward: bool) {
        self.edit_files_tabs(key, |files| files.open.tabs.step(forward));
    }

    /// Makes the preview tab stay.
    pub fn keep_files_tab(&mut self, key: &Path, tab: TabId) {
        self.edit_files_tabs(key, |files| files.open.tabs.keep(tab));
    }

    /// Closes a tab; the last one looked at before it shows.
    pub fn close_files_tab(&mut self, key: &Path, tab: TabId) {
        self.edit_files_tabs(key, |files| {
            let closed = files.open.tabs.close(tab);
            files.open.trim(KEPT_BYTES);
            closed
        });
    }

    /// Moves a tab to index `to` of the row.
    pub fn move_files_tab(&mut self, key: &Path, tab: TabId, to: usize) {
        self.edit_files_tabs(key, |files| files.open.tabs.move_to(tab, to));
    }

    /// Keeps `view` (the UI's own, such as a scroll position) with a tab.
    pub fn set_files_tab_view(&mut self, key: &Path, tab: TabId, view: &str) {
        if let Some(files) = self.repos.get_mut(key).and_then(|s| s.files_view.as_mut()) {
            files.open.tabs.set_view(tab, view);
        }
    }

    /// Reads the current tab's file whatever its size.
    pub fn load_file_anyway(&mut self, key: &Path) {
        let Some(files) = self.repos.get_mut(key).and_then(|s| s.files_view.as_mut()) else {
            return;
        };
        let open = &mut files.open;
        let (Some(shown), Some(diff)) = (open.shown.as_mut(), open.diff.as_mut()) else {
            return;
        };
        if shown.full || !matches!(shown.kind, Some(OpenKind::TooLarge { .. })) {
            return;
        }
        shown.full = true;
        shown.stamp = None;
        shown.stale = true;
        shown.read = None;
        diff.loading = true;
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot: DiffSlot::Files,
        });
    }

    /// The Files view as one text, to restore it after a restart; `None`
    /// with nothing to keep (never shown, closed, or no tab, version or open
    /// folder).
    pub fn files_state(&self, key: &Path) -> Option<String> {
        self.repos.get(key)?.files_view()?.state_text()
    }

    /// Takes back a [`Runtime::files_state`]: the tabs show at once, their
    /// files once the version is known. A branch, tag or commit that is gone
    /// becomes the working copy ([`RuntimeEvent::FilesVersionLost`]).
    pub fn restore_files(&mut self, key: &Path, text: &str) {
        let (Some(state), Some(saved)) = (self.repos.get_mut(key), Saved::parse(text)) else {
            return;
        };
        let files = files_view(state);
        files.tree.set_open_folders(saved.open_folders);
        files.open = OpenFiles {
            tabs: saved.tabs,
            ..OpenFiles::default()
        };
        files.pending = Some(PendingVersion {
            spec: saved.version,
            read: None,
            restoring: true,
            first: true,
            opens: Vec::new(),
        });
        files.rebuild();
        sync_files_draft(&self.scheduler, &mut self.diff_generation, state);
        self.version_asked(key);
    }

    /// Runs `edit` on the tabs and shows the current one's file when it says
    /// something changed.
    fn edit_files_tabs(&mut self, key: &Path, edit: impl FnOnce(&mut FilesView) -> bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let files = files_view(state);
        if !edit(files) {
            return;
        }
        let repo = key.to_path_buf();
        let another = files.show_current();
        if sync_files_draft(&self.scheduler, &mut self.diff_generation, state) || another {
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: repo.clone(),
                slot: DiffSlot::Files,
            });
        }
        self.pending.push(RuntimeEvent::FilesViewChanged { repo });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(oid: &str) -> Version {
        Version::Commit {
            oid: oid.to_owned(),
            subject: String::new(),
        }
    }

    /// Opens `path` in commit `a` as if it was read.
    fn show(open: &mut OpenFiles, path: &str) {
        open.tabs.open(path, true);
        open.show_current(&commit("a"));
        open.shown.as_mut().unwrap().kind = Some(OpenKind::Text);
    }

    fn kept(open: &OpenFiles) -> Vec<&str> {
        let paths = open.kept.iter().map(|k| k.shown.key.path.as_str());
        paths.collect()
    }

    #[test]
    fn the_oldest_files_go_first_over_the_limit() {
        let mut open = OpenFiles::default();
        for path in ["a", "b", "c", "d", "e"] {
            show(&mut open, path);
        }
        assert_eq!(kept(&open), ["a", "b", "c", "d"]);
        for file in &mut open.kept {
            file.bytes = 10;
        }
        open.trim(40);
        assert_eq!(kept(&open), ["a", "b", "c", "d"]);
        open.trim(39);
        assert_eq!(kept(&open), ["b", "c", "d"]);

        // One looked at again is the newest.
        show(&mut open, "b");
        show(&mut open, "e");
        assert_eq!(kept(&open), ["c", "d", "b"]);
        for file in &mut open.kept {
            file.bytes = 10;
        }
        open.trim(20);
        assert_eq!(kept(&open), ["d", "b"]);

        // A closed tab's file goes, whatever the limit.
        let closed = open.tabs.all().iter().find(|t| t.path == "d").unwrap().id;
        assert!(open.tabs.close(closed));
        open.trim(usize::MAX);
        assert_eq!(kept(&open), ["b"]);

        // The one shown never does.
        open.trim(0);
        assert!(open.kept.is_empty());
        assert_eq!(open.shown.as_ref().unwrap().key.path, "e");
        assert!(open.diff.is_some());
    }

    #[test]
    fn a_file_followed_to_a_commit_it_was_looked_at_in_is_kept_once() {
        let mut open = OpenFiles::default();
        show(&mut open, "a");
        open.show_current(&commit("b"));
        open.shown.as_mut().unwrap().kind = Some(OpenKind::Text);
        assert_eq!(kept(&open), ["a"]);
        open.follow(Some("a"));
        assert!(open.kept.is_empty());
        show(&mut open, "other");
        assert_eq!(kept(&open), ["a"]);
        assert!(open.kept[0].shown.stale);
    }
}
