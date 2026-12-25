//! The texts a worktree's files are edited in: one per file
//! ([`DraftFile`]), whatever views show it ([`DraftView`]). A view that
//! shows a diff brings what it compares with; the text, its undo history,
//! the reads and the saves are the file's.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::disk::Stamp;
use super::rows::DraftRows;
use super::typed::{TypedRun, Typing};
use super::{DraftOp, DraftStatus, UnsavedFile, Visible};
use crate::draft::{Caret, Draft, DraftBase, DraftError};
use crate::jobs::{JobId, JobScheduler};
use crate::runtime::{DiffSlot, StreamHost};

/// What a view shows of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::runtime) enum ViewKind {
    /// Its diff against a base ([`DiffSlot::Changes`] and Changes cards).
    Diff,
    /// A conflicted file in the resolver: parsed from the text, its blocks
    /// left alone by typing.
    Resolver,
    /// The text alone, never diffed (Search's preview, the Files view).
    Text,
}

/// One view of a file being edited.
#[derive(Debug)]
pub(in crate::runtime) struct DraftView {
    pub(in crate::runtime) slot: DiffSlot,
    pub(in crate::runtime) path: PathBuf,
    pub(in crate::runtime) kind: ViewKind,
    /// What its diff compares with, once read.
    pub(super) base: Option<DraftBase>,
    /// Why the file cannot be edited here.
    pub(super) error: Option<DraftError>,
    /// The read of the file (and of the base, when it changed).
    pub(super) read: Option<JobId>,
    /// Where the caret ended after the last edit made here.
    pub(super) caret: Option<Caret>,
    /// A save landed whose result git's diff has not shown yet.
    pub(super) saved_unseen: bool,
    /// The slot shows the draft's diff, not git's.
    pub(super) showing: bool,
    /// Microseconds the last re-diff took.
    pub(super) diff_us: u64,
    /// An empty file shows line 1 to type in, not its card
    /// ([`Runtime::edit_empty_file`]).
    ///
    /// [`Runtime::edit_empty_file`]: crate::runtime::Runtime::edit_empty_file
    pub(super) opened_empty: bool,
}

impl DraftView {
    fn new(slot: DiffSlot, path: PathBuf, kind: ViewKind) -> Self {
        Self {
            slot,
            path,
            kind,
            base: None,
            error: None,
            read: None,
            caret: None,
            saved_unseen: false,
            showing: false,
            diff_us: 0,
            opened_empty: false,
        }
    }
}

/// An edit made before the text arrived.
#[derive(Debug)]
pub(super) struct Queued {
    pub(super) op: DraftOp,
    pub(super) at: Instant,
    /// The view it was made in.
    pub(super) slot: DiffSlot,
}

/// A save on its way.
#[derive(Debug)]
pub(super) struct Saving {
    pub(super) job: JobId,
    /// What it writes.
    pub(super) bytes: Vec<u8>,
    /// Where that was typed.
    pub(super) typed: Vec<TypedRun>,
}

/// One file's text and what goes on with it.
#[derive(Debug, Default)]
pub(in crate::runtime) struct DraftFile {
    /// `None` until the first read lands.
    pub(super) text: Option<Draft>,
    /// Edits waiting for the text.
    pub(super) queued: Vec<Queued>,
    /// Saves running, oldest first.
    pub(super) saves: Vec<Saving>,
    /// Where its unsaved edits were typed.
    pub(super) typing: Typing,
    /// Reload asked for: the next read replaces the text.
    pub(super) reload: bool,
    /// The read whose view went before it landed, with edits waiting.
    pub(super) read: Option<JobId>,
    /// No view shows it, or none did until the read under way: a change on
    /// disk starts a text without unsaved edits again, without its history.
    pub(super) unseen: bool,
    /// Bumped by each save that landed: a read started before one may hold
    /// the bytes from before it.
    pub(super) epoch: u64,
    /// How the file looked when it was last checked ([`super::disk`]).
    pub(super) stamp: Option<Stamp>,
    /// The bytes of its text ([`Drafts::weigh`]), and, while only its undo
    /// history keeps it, all it takes.
    size: usize,
    weight: usize,
    /// Saved, and shown in Changes until this status refresh says it changed
    /// ([`super::rows`]).
    pub(super) row_until: Option<JobId>,
    /// When it was last edited or shown, in [`Drafts::clock`]'s ticks.
    pub(super) used: u64,
}

impl DraftFile {
    /// Whether it holds edits not on disk.
    pub(in crate::runtime) fn is_dirty(&self) -> bool {
        self.text.as_ref().is_some_and(Draft::is_dirty) || !self.queued.is_empty()
    }

    /// Whether edits wait for its text to be read (or read again).
    pub(super) fn waits(&self) -> bool {
        !self.queued.is_empty()
    }

    fn has_history(&self) -> bool {
        self.text
            .as_ref()
            .is_some_and(|t| t.can_undo() || t.can_redo())
    }
}

/// How much a worktree's drafts may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::runtime) struct DraftLimits {
    /// Bytes of the files kept only for their undo history: saved, and
    /// shown nowhere. The ones used longest ago go past it.
    pub(in crate::runtime) histories: usize,
    /// Bytes of unsaved text: past it, a file without unsaved edits takes
    /// none ([`DraftError::NoRoom`]). Unsaved text is never dropped.
    pub(in crate::runtime) unsaved: usize,
}

impl Default for DraftLimits {
    fn default() -> Self {
        Self {
            histories: 64 << 20,
            unsaved: 256 << 20,
        }
    }
}

/// The view [`Drafts::leave`] let go.
#[derive(Debug)]
pub(super) struct Left {
    pub(super) path: PathBuf,
    /// The slot showed the draft's diff: git's has to load again.
    pub(super) showing: bool,
}

/// A worktree's drafts.
#[derive(Debug, Default)]
pub(in crate::runtime) struct Drafts {
    pub(super) files: HashMap<PathBuf, DraftFile>,
    pub(super) views: Vec<DraftView>,
    /// The view the calls without a slot act on: the one that last took the
    /// draft.
    focus: Option<DiffSlot>,
    clock: u64,
    pub(in crate::runtime) limits: DraftLimits,
    /// The check of the files on disk under way.
    pub(super) check: Option<JobId>,
    /// Something may have changed since the last poll.
    pub(super) stirred: bool,
    /// The files the watcher was told of.
    pub(super) watched: HashSet<PathBuf>,
    /// The files with unsaved edits the UI was told of.
    pub(super) reported: Vec<UnsavedFile>,
    /// The Changes rows of files with only unsaved edits.
    pub(super) rows: DraftRows,
    /// Where the text of saved files was typed, until the commit groups
    /// have checked their lines.
    pub(super) saved_runs: HashMap<PathBuf, Vec<TypedRun>>,
}

impl Drafts {
    /// Holds a file no view shows, for tests.
    #[cfg(test)]
    pub(in crate::runtime) fn hold(&mut self, path: &Path, bytes: &[u8]) {
        let file = DraftFile {
            text: Draft::new(path, bytes).ok(),
            ..DraftFile::default()
        };
        self.files.insert(path.to_path_buf(), file);
    }

    pub(in crate::runtime) fn focus(&self) -> Option<DiffSlot> {
        self.focus
    }

    pub(super) fn set_focus(&mut self, slot: DiffSlot) {
        self.focus = Some(slot);
    }

    pub(in crate::runtime) fn view(&self, slot: DiffSlot) -> Option<&DraftView> {
        self.views.iter().find(|v| v.slot == slot)
    }

    pub(super) fn view_mut(&mut self, slot: DiffSlot) -> Option<&mut DraftView> {
        self.views.iter_mut().find(|v| v.slot == slot)
    }

    pub(in crate::runtime) fn file(&self, path: &Path) -> Option<&DraftFile> {
        self.files.get(path)
    }

    pub(super) fn file_mut(&mut self, path: &Path) -> Option<&mut DraftFile> {
        self.stirred = true;
        self.files.get_mut(path)
    }

    /// The view in `slot` with its file, to change.
    pub(super) fn both_mut(&mut self, slot: DiffSlot) -> Option<(&mut DraftView, &mut DraftFile)> {
        self.stirred = true;
        let view = self.views.iter_mut().find(|v| v.slot == slot)?;
        let file = self.files.get_mut(&view.path)?;
        Some((view, file))
    }

    /// The text `slot` edits, once read.
    pub(in crate::runtime) fn text_in(&self, slot: DiffSlot) -> Option<&Draft> {
        self.files.get(&self.view(slot)?.path)?.text.as_ref()
    }

    /// The text of the file at `path`, once read.
    pub(in crate::runtime) fn text_of(&self, path: &Path) -> Option<&Draft> {
        self.files.get(path)?.text.as_ref()
    }

    /// The views of the file at `path`, the focused one first.
    pub(in crate::runtime) fn slots_of(&self, path: &Path) -> Vec<DiffSlot> {
        let mut slots: Vec<DiffSlot> = self
            .views
            .iter()
            .filter(|v| v.path == path)
            .map(|v| v.slot)
            .collect();
        slots.sort_by_key(|&s| Some(s) != self.focus);
        slots
    }

    pub(in crate::runtime) fn is_dirty(&self, path: &Path) -> bool {
        self.files.get(path).is_some_and(DraftFile::is_dirty)
    }

    /// Whether the file at `path` shows its draft in any view of it: unsaved
    /// edits, or a save on its way.
    pub(in crate::runtime) fn holds(&self, path: &Path) -> bool {
        self.files
            .get(path)
            .is_some_and(|f| f.is_dirty() || !f.saves.is_empty())
    }

    /// The files with unsaved edits, by path.
    pub(in crate::runtime) fn dirty_paths(&self) -> Vec<&Path> {
        let mut paths: Vec<&Path> = self
            .files
            .iter()
            .filter(|(_, f)| f.is_dirty())
            .map(|(p, _)| p.as_path())
            .collect();
        paths.sort_unstable();
        paths
    }

    /// The files with unsaved edits, by path, as the UI lists them.
    pub(in crate::runtime) fn unsaved(&self) -> Vec<UnsavedFile> {
        self.dirty_paths()
            .into_iter()
            .map(|path| UnsavedFile {
                path: path.to_path_buf(),
                changed_on_disk: self.text_of(path).is_some_and(Draft::has_conflict),
            })
            .collect()
    }

    /// Whether any view shows the file at `path`.
    pub(super) fn is_viewed(&self, path: &Path) -> bool {
        self.views.iter().any(|v| v.path == path)
    }

    /// What each view of the file at `path` shows of its state.
    pub(super) fn visible(&self, path: &Path) -> Vec<(DiffSlot, Visible)> {
        self.slots_of(path)
            .into_iter()
            .map(|slot| (slot, self.status(slot).visible()))
            .collect()
    }

    /// Whether the text of `slot`'s file may be older than the file: it was
    /// out of sight, and the read that says so is under way.
    pub(super) fn is_unsure(&self, slot: DiffSlot) -> bool {
        self.view(slot).is_some_and(|view| {
            view.read.is_some()
                && self.files.get(&view.path).is_some_and(|f| {
                    f.unseen && f.text.as_ref().is_some_and(|text| !text.is_dirty())
                })
        })
    }

    /// The Changes cards with a view.
    pub(in crate::runtime) fn card_slots(&self) -> Vec<DiffSlot> {
        self.views
            .iter()
            .map(|v| v.slot)
            .filter(|s| matches!(s, DiffSlot::Stream(StreamHost::Changes, _)))
            .collect()
    }

    /// Counts the text of the file at `path` again, after it changed.
    pub(super) fn weigh(&mut self, path: &Path) {
        if let Some(file) = self.files.get_mut(path) {
            file.size = file.text.as_ref().map_or(0, Draft::text_len);
        }
    }

    /// Whether the file at `path`, without unsaved edits, can take none: the
    /// others' fill the worktree's limit.
    pub(super) fn is_full_for(&self, path: &Path) -> bool {
        let unsaved = |file: &&DraftFile| file.text.as_ref().is_some_and(Draft::is_dirty);
        let Some(file) = self.files.get(path).filter(|f| !unsaved(f)) else {
            return false;
        };
        let others: usize = self.files.values().filter(unsaved).map(|f| f.size).sum();
        others > 0 && others + file.size > self.limits.unsaved
    }

    /// Drops the files kept for their undo history that were used longest
    /// ago, past the limit.
    pub(super) fn trim_histories(&mut self) {
        let mut idle: Vec<(u64, usize, PathBuf)> = self
            .files
            .iter()
            .filter(|(path, f)| !f.is_dirty() && f.saves.is_empty() && !self.is_viewed(path))
            .map(|(path, f)| (f.used, f.weight, path.clone()))
            .collect();
        idle.sort_unstable();
        let mut total: usize = idle.iter().map(|(_, weight, _)| weight).sum();
        for (_, weight, path) in idle {
            if total <= self.limits.histories {
                break;
            }
            total -= weight;
            self.stirred = true;
            self.files.remove(&path);
        }
    }

    pub(super) fn touch(&mut self, path: &Path) {
        self.clock += 1;
        if let Some(file) = self.files.get_mut(path) {
            file.used = self.clock;
        }
    }

    /// Shows the file at `path` in `slot` as `kind`, held from now on. A
    /// view of another file there has to go first ([`Self::leave`]).
    pub(super) fn attach(&mut self, slot: DiffSlot, path: &Path, kind: ViewKind) {
        if let Some(view) = self.view_mut(slot) {
            if view.kind != kind {
                view.kind = kind;
                view.base = None;
                view.showing = false;
            }
            return;
        }
        self.files.entry(path.to_path_buf()).or_default();
        self.views
            .push(DraftView::new(slot, path.to_path_buf(), kind));
        self.touch(path);
    }

    /// The view in `slot` goes; [`Self::settle`] says whether its file does.
    pub(super) fn leave(&mut self, scheduler: &JobScheduler, slot: DiffSlot) -> Option<Left> {
        let at = self.views.iter().position(|v| v.slot == slot)?;
        self.stirred = true;
        let view = self.views.remove(at);
        self.touch(&view.path);
        if self.focus == Some(slot) {
            self.focus = None;
        }
        let shown = self.views.iter().any(|v| v.path == view.path);
        let mut read = view.read;
        if let Some(file) = self.files.get_mut(&view.path) {
            // Edits still waiting for the text need this read.
            let waited = file.text.is_none() && !file.queued.is_empty();
            if waited && file.read.is_none() {
                file.read = read.take();
            }
            file.unseen |= !shown;
        }
        if let Some(job) = read {
            scheduler.cancel(job);
        }
        Some(Left {
            showing: view.showing,
            path: view.path,
        })
    }

    /// Forgets the file at `path` unless a view shows it, a save runs, it
    /// has unsaved edits or an undo history; true when it went.
    pub(super) fn settle(&mut self, path: &Path) -> bool {
        if self.is_viewed(path) {
            return false;
        }
        let keep = self
            .files
            .get(path)
            .is_none_or(|file| !file.saves.is_empty() || file.is_dirty() || file.has_history());
        if !keep {
            self.stirred = true;
            self.files.remove(path);
        } else if let Some(file) = self.files.get_mut(path) {
            file.weight = file.text.as_ref().map_or(0, Draft::heap_bytes);
            self.trim_histories();
        }
        !keep
    }

    /// The file at `path` holds `file`'s text and history from now on, in
    /// the views it has.
    pub(super) fn put(&mut self, path: &Path, file: DraftFile) {
        self.stirred = true;
        let epoch = self.files.get(path).map_or(0, |f| f.epoch);
        let file = DraftFile {
            saves: Vec::new(),
            read: None,
            reload: false,
            unseen: !self.is_viewed(path),
            epoch: epoch.max(file.epoch) + 1,
            stamp: None,
            row_until: None,
            ..file
        };
        self.files.insert(path.to_path_buf(), file);
        self.touch(path);
    }

    /// Forgets the file at `path` with its text and history: what it was,
    /// and the views that showed it.
    pub(super) fn drop_file(
        &mut self,
        scheduler: &JobScheduler,
        path: &Path,
    ) -> (Option<DraftFile>, Vec<DraftView>) {
        self.stirred = true;
        let file = self.files.remove(path);
        if let Some(job) = file.as_ref().and_then(|f| f.read) {
            scheduler.cancel(job);
        }
        let mut gone = Vec::new();
        let mut at = 0;
        while at < self.views.len() {
            if self.views[at].path == path {
                gone.push(self.views.remove(at));
            } else {
                at += 1;
            }
        }
        for view in &gone {
            if self.focus == Some(view.slot) {
                self.focus = None;
            }
            if let Some(job) = view.read {
                scheduler.cancel(job);
            }
        }
        (file, gone)
    }

    /// The file at `path` starts again in the views it has: its text is read
    /// anew, without a history.
    pub(super) fn restart(&mut self, scheduler: &JobScheduler, path: &Path) {
        self.stirred = true;
        let Some(old) = self.files.insert(path.to_path_buf(), DraftFile::default()) else {
            return;
        };
        let reads = self.views.iter_mut().filter(|v| v.path == path).map(|v| {
            v.caret = None;
            v.read.take()
        });
        for job in reads.chain([old.read]).flatten() {
            scheduler.cancel(job);
        }
        self.touch(path);
    }

    /// The caret of the last edit no longer holds in the views of the file
    /// at `path`, `except` one.
    pub(super) fn forget_carets(&mut self, path: &Path, except: Option<DiffSlot>) {
        for view in &mut self.views {
            if view.path == path && Some(view.slot) != except {
                view.caret = None;
            }
        }
    }

    /// Says in every view of the file at `path` why it cannot be edited.
    pub(super) fn set_error(&mut self, path: &Path, error: DraftError) {
        for view in self.views.iter_mut().filter(|v| v.path == path) {
            view.error = Some(error);
        }
    }

    /// The file at `path` holds `bytes` now: a save of it landed, or was
    /// taken back.
    pub(super) fn written(&mut self, path: &Path, bytes: &[u8]) {
        self.stirred = true;
        let Some(file) = self.files.get_mut(path) else {
            return;
        };
        file.epoch += 1;
        file.stamp = None;
        if let Some(text) = file.text.as_mut() {
            text.saved(bytes);
        }
        for view in self.views.iter_mut().filter(|v| v.path == path) {
            view.saved_unseen = view.kind == ViewKind::Diff;
        }
    }

    /// The file and the view (none when it went) read job `job` is for.
    pub(super) fn reading(&self, job: JobId) -> Option<(PathBuf, Option<DiffSlot>)> {
        self.views
            .iter()
            .find(|v| v.read == Some(job))
            .map(|v| (v.path.clone(), Some(v.slot)))
            .or_else(|| {
                self.files
                    .iter()
                    .find(|(_, f)| f.read == Some(job))
                    .map(|(p, _)| (p.clone(), None))
            })
    }

    /// The files job `job` saves.
    pub(super) fn saving(&self, job: JobId) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|(_, f)| f.saves.iter().any(|s| s.job == job))
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// The state of the draft in `slot`, for the view there.
    pub(super) fn status(&self, slot: DiffSlot) -> DraftStatus {
        let Some(view) = self.view(slot) else {
            return DraftStatus::default();
        };
        let file = self.files.get(&view.path);
        let text = file.and_then(|f| f.text.as_ref());
        let based = view.kind != ViewKind::Diff || view.base.is_some();
        let sure = !self.is_unsure(slot);
        let full = || self.is_full_for(&view.path).then_some(DraftError::NoRoom);
        let error = view.error.or_else(full);
        DraftStatus {
            ready: text.is_some() && based && sure && error.is_none(),
            loading: view.read.is_some() && (text.is_none() || !based || !sure),
            dirty: file.is_some_and(DraftFile::is_dirty),
            conflict: text.is_some_and(Draft::has_conflict),
            saving: file.is_some_and(|f| !f.saves.is_empty()),
            can_undo: text.is_some_and(Draft::can_undo),
            can_redo: text.is_some_and(Draft::can_redo),
            error,
            caret: view.caret,
            diff_us: view.diff_us,
            matches_git: view.base.as_ref().is_some_and(DraftBase::matches_git),
            target: Some(slot),
            path: view.path.clone(),
        }
    }
}
