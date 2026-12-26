//! The Files view of a worktree (docs/FILES_VIEW.md): the version of the
//! repository it reads, the tree of that version's files and the open ones
//! ([`open`]).
//!
//! Everything is read by jobs whose results [`Runtime::poll`] takes in
//! ([`Read`]); the tree's rows are cut on the calling thread, from the open
//! folders alone. While the view shows, the working copy's files are listed
//! again after every status refresh, the ignored ones apart: git walks every
//! folder for those, so they never hold the rest back, run one at a time and
//! rest in between ([`Pace`]).

use std::collections::HashSet;
use std::io;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use self::open::{advance_open, OpenFiles, WaitingOpen};
use super::*;
use crate::files::{self, FileKind};
use crate::files_view::listing::{
    folder_of, slashed, sort_nodes, working_entries, Entry, EntryKind, Listing, Mark, Marks, Node,
};
use crate::files_view::tree::{FilesTree, FolderRead, Row};
use crate::files_view::version::{ShelvedNew, Version};
use crate::jobs::JobContext;

mod marks;
mod open;

pub(super) use marks::sync_changes;

/// Label of the Files view's jobs, which report through
/// [`RuntimeEvent::FilesTreeChanged`], [`RuntimeEvent::FilesViewChanged`] and
/// [`RuntimeEvent::DiffChanged`] of [`DiffSlot::Files`].
pub const FILES_VIEW_JOB_LABEL: &str = "read files view";

/// Paths stat'ed in one go (one command on an SSH host).
const STAT_BATCH: usize = 1000;

/// A read handed to a job. Dropping it cancels the job.
#[derive(Debug)]
struct Read<T> {
    result: Receiver<T>,
    cancel: CancelToken,
}

#[derive(Debug)]
enum Landed<T> {
    Waiting,
    Done(T),
    /// The job was cancelled before it ran.
    Lost,
}

impl<T: Send + 'static> Read<T> {
    fn submit(
        scheduler: &JobScheduler,
        key: &Path,
        priority: JobPriority,
        run: impl FnOnce(&JobContext) -> T + Send + 'static,
    ) -> Self {
        let (sender, result) = channel();
        let cancel = CancelToken::new();
        let spec = JobSpec::read(key, FILES_VIEW_JOB_LABEL, move |ctx| {
            // Nobody waits for a dropped read.
            let _ = sender.send(run(ctx));
            Ok(JobOutput::Done)
        })
        .with_priority(priority)
        .with_cancel(cancel.clone());
        scheduler.submit(spec);
        Self { result, cancel }
    }
}

impl<T> Read<T> {
    fn poll(&self) -> Landed<T> {
        match self.result.try_recv() {
            Ok(value) => Landed::Done(value),
            Err(TryRecvError::Empty) => Landed::Waiting,
            Err(TryRecvError::Disconnected) => Landed::Lost,
        }
    }
}

impl<T> Drop for Read<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Takes the result of `slot`'s read once it landed; the slot is then free.
fn take<T>(slot: &mut Option<Read<T>>) -> Option<Landed<T>> {
    match slot.as_ref()?.poll() {
        Landed::Waiting => None,
        landed => {
            *slot = None;
            Some(landed)
        }
    }
}

/// Keeps a read that runs after every refresh from taking more than a third
/// of the time: after one it rests twice as long as it took.
#[derive(Debug, Default)]
struct Pace {
    rests_until: Option<Instant>,
}

impl Pace {
    fn ran(&mut self, took: Duration) {
        self.rests_until = Instant::now().checked_add(took * 2);
    }

    fn is_ready(&self) -> bool {
        self.rests_until.is_none_or(|at| Instant::now() >= at)
    }
}

/// What a listing job read.
#[derive(Debug)]
struct Listed {
    /// The working copy's files but the ignored ones; `None` for a commit.
    base: Option<Arc<Vec<Entry>>>,
    /// `None`: as before.
    listing: Option<Arc<Listing>>,
    marks: Option<Arc<Marks>>,
    /// The version of the ignored files it was built with.
    ignored: u64,
}

#[derive(Debug)]
struct Ignored {
    entries: Vec<Entry>,
    took: Duration,
}

/// Contents of ignored folders, read together.
#[derive(Debug)]
struct FolderReads {
    paths: Vec<String>,
    read: Read<(Vec<FolderRead>, Duration)>,
    /// Read again after a refresh.
    again: bool,
}

/// A version asked for, until git has resolved it.
#[derive(Debug)]
struct PendingVersion {
    spec: String,
    /// `None` until the refs are known.
    read: Option<Read<Result<Option<Version>, GitError>>>,
    /// A saved state's: when it is gone the view reads the working copy
    /// instead ([`RuntimeEvent::FilesVersionLost`]).
    restoring: bool,
    /// No version was shown since the state was restored: nothing is read
    /// before this one is known.
    first: bool,
    /// Files opened meanwhile.
    opens: Vec<WaitingOpen>,
}

/// The Files view of a worktree ([`RepoState::files_view`]).
#[derive(Debug, Default)]
pub struct FilesView {
    visible: bool,
    version: Version,
    pending: Option<PendingVersion>,
    /// As typed.
    filter: String,
    tree: FilesTree,
    listing: Arc<Listing>,
    marks: Arc<Marks>,
    base: Option<Arc<Vec<Entry>>>,
    /// The listing is of `version` (else still of the one before).
    listed: bool,
    error: Option<GitError>,
    list_read: Option<Read<Result<Listed, GitError>>>,
    /// The files may have changed since they were last listed.
    list_stale: bool,
    ignored: Arc<Vec<Entry>>,
    /// Bumped when `ignored` changes.
    ignored_version: u64,
    /// `ignored_version` the listing has.
    ignored_listed: u64,
    ignored_read: Option<Read<Result<Ignored, GitError>>>,
    ignored_stale: bool,
    ignored_pace: Pace,
    /// The setting `ignored` was read with.
    shows_ignored: bool,
    /// The rows were cut since the ignored folders among them were last
    /// looked over.
    recut: bool,
    folder_reads: Vec<FolderReads>,
    folders_stale: bool,
    folders_pace: Pace,
    open: OpenFiles,
}

impl FilesView {
    fn new() -> Self {
        Self {
            list_stale: true,
            ignored_stale: true,
            ..Self::default()
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The version read.
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// The version asked for that git has not resolved yet, as asked.
    pub fn pending_version(&self) -> Option<&str> {
        self.pending.as_ref().map(|p| p.spec.as_str())
    }

    /// The version a restored state waits for, as it was saved; `None` once
    /// one is shown.
    pub fn restoring_version(&self) -> Option<&str> {
        let pending = self.pending.as_ref()?;
        (pending.first && pending.restoring).then_some(pending.spec.as_str())
    }

    /// Whether the view shows what `spec` asks for ([`Version::is`]), or
    /// will once a restored state's version is known; false while another
    /// one is being resolved.
    pub fn shows(&self, spec: &str) -> bool {
        match (&self.pending, self.restoring_version()) {
            (None, _) => self.version.is(spec),
            (_, Some(saved)) => saved == spec.trim(),
            _ => false,
        }
    }

    /// The tree's rows. While [`Self::is_tree_loading`] they are still those
    /// of the version before.
    pub fn rows(&self) -> &[Row] {
        self.tree.rows()
    }

    /// Whether the version shown has the folder `path` (as last listed).
    pub fn has_folder(&self, path: &str) -> bool {
        self.listing.kind_of(path.trim_end_matches('/')) == Some(EntryKind::Folder)
    }

    pub fn row_of(&self, path: &str) -> Option<usize> {
        self.tree.row_of(path)
    }

    /// The row that stands for the file or folder `path`
    /// ([`FilesTree::row_showing`]).
    pub fn row_showing(&self, path: &str) -> Option<usize> {
        self.tree.row_showing(path)
    }

    /// The folder row that row `row` is in.
    pub fn parent_row(&self, row: usize) -> Option<usize> {
        self.tree.parent_row(row)
    }

    /// How a file stands in the working copy's status.
    pub fn mark(&self, row: &Row) -> Option<&Mark> {
        self.marks.of_path(&row.path)
    }

    /// How many changed files are in a folder, deleted ones included.
    pub fn changed_in(&self, row: &Row) -> usize {
        match row.kind {
            // A joined row stands for all its folders, but a filter also
            // joins ones with other files.
            EntryKind::Folder if self.tree.is_filtering() => self.marks.changed_under(&row.path),
            EntryKind::Folder => self.marks.changed_under(row.top()),
            _ => 0,
        }
    }

    /// The version's files are not listed yet.
    pub fn is_tree_loading(&self) -> bool {
        self.pending.is_some() || (!self.listed && self.error.is_none())
    }

    /// Why the files could not be listed (again).
    pub fn tree_error(&self) -> Option<&GitError> {
        self.error.as_ref()
    }

    /// The files of the version; ignored folders' contents are not counted.
    pub fn file_count(&self) -> usize {
        self.listing.file_count()
    }

    /// As typed.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// The files the filter shows.
    pub fn match_count(&self) -> usize {
        self.tree.matches()
    }

    /// The files are being listed (again).
    pub fn is_listing(&self) -> bool {
        self.list_stale || self.list_read.is_some()
    }

    /// Whether the version has no file at `path`; false while its files are
    /// being listed, and for one that may be ignored: in an ignored folder,
    /// or not listed while the ignored files are hidden or being read.
    pub fn lacks(&self, path: &str) -> bool {
        let may_be_ignored = self.version.is_working_copy()
            && (!self.shows_ignored
                || self.ignored_read.is_some()
                || self.ignored_listed != self.ignored_version);
        !self.is_tree_loading()
            && !self.is_listing()
            && !may_be_ignored
            && self.listing.kind_of(path).is_none()
            && self.listing.is_ignored(path) != Some(true)
    }

    /// While the view shows: nothing is being read or waits to be, so the
    /// rows are those of the last refresh.
    pub fn is_settled(&self) -> bool {
        let ignored = self.ignored_stale
            || self.ignored_read.is_some()
            || self.ignored_listed != self.ignored_version
            || self.folders_stale
            || self.recut;
        self.pending.is_none()
            && !self.open.is_reading()
            && !self.is_comparing()
            && !self.is_listing()
            && self.folder_reads.is_empty()
            && !(self.version.is_working_copy() && ignored)
    }

    /// Nothing is shown yet: a restored state's version is being resolved.
    fn is_restoring(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.first)
    }

    fn rebuild(&mut self) {
        self.tree.rebuild(&self.listing);
        self.recut = true;
    }

    fn set_version(&mut self, version: Version) {
        if self.version == version {
            return;
        }
        // A ref that moved keeps its files shown until the new ones land.
        let moved = version.ref_name().is_some() && version.ref_name() == self.version.ref_name();
        self.version = version;
        if moved {
            self.open.follow(self.version.oid());
        }
        self.listed &= moved;
        self.error = None;
        self.list_read = None;
        self.list_stale = true;
        self.folder_reads.clear();
        self.tree.forget_read();
        if self.version.is_working_copy() {
            self.ignored_stale = true;
        } else {
            self.ignored_read = None;
        }
    }

    fn refreshed(&mut self) {
        self.open.refreshed();
        if self.version.is_working_copy() {
            self.list_stale = true;
            self.ignored_stale = true;
            self.folders_stale = true;
        }
        // A commit's files never change, but listing them can fail (a host
        // out of reach).
        self.list_stale |= self.error.is_some() && !self.listed;
    }

    /// A host's poll found the status and the changed files as before: only
    /// ignored files, which neither tells of, may have changed.
    fn polled_quietly(&mut self) {
        if !self.version.is_working_copy() || self.error.is_some() {
            self.refreshed();
            return;
        }
        self.ignored_stale = true;
        self.folders_stale = true;
        if self.file_is_ignored() {
            self.open.refreshed();
        }
    }
}

impl RepoState {
    /// The Files view, once shown with [`Runtime::set_files_visible`].
    pub fn files_view(&self) -> Option<&FilesView> {
        self.files_view.as_deref()
    }
}

impl Runtime {
    /// The Files view of `key` started or stopped showing. It is only read
    /// (again) while it shows.
    pub fn set_files_visible(&mut self, key: &Path, visible: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if visible {
            files_view(state).visible = true;
            // What was typed elsewhere meanwhile.
            if sync_files_draft(&self.scheduler, &mut self.diff_generation, state) {
                self.pending.push(RuntimeEvent::DiffChanged {
                    repo: key.to_path_buf(),
                    slot: DiffSlot::Files,
                });
            }
        } else if let Some(files) = state.files_view.as_mut() {
            files.visible = false;
        }
    }

    /// Forgets the Files view: its version, its tree and its open files.
    /// Unsaved edits stay, as when any view of them goes.
    pub fn close_files(&mut self, key: &Path) {
        if let Some(state) = self.repos.get_mut(key) {
            state.files_view = None;
            sync_files_draft(&self.scheduler, &mut self.diff_generation, state);
        }
    }

    /// Reads the files of version `spec`: empty for the working copy, a
    /// ref (followed as it moves) or anything git resolves to a commit. A
    /// version git can't find is reported
    /// ([`RuntimeEvent::FilesVersionFailed`]) and changes nothing.
    pub fn set_files_version(&mut self, key: &Path, spec: &str) {
        self.ask_files_version(key, spec, None);
    }

    /// [`Self::set_files_version`] with a file to open once it is known.
    fn ask_files_version(&mut self, key: &Path, spec: &str, open: Option<WaitingOpen>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let files = files_view(state);
        // Takes the place of a version still being resolved.
        let first = files.is_restoring();
        let mut opens = files.pending.take().map_or_else(Vec::new, |p| p.opens);
        opens.retain(|o| !o.of_version());
        opens.extend(open);
        files.pending = Some(PendingVersion {
            spec: spec.trim().to_owned(),
            read: None,
            restoring: false,
            first,
            opens,
        });
        self.version_asked(key);
    }

    /// Resolves the version just asked for, unless that takes a job.
    fn version_asked(&mut self, key: &Path) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let mut out = Vec::new();
        advance_version(&self.scheduler, state, &mut out);
        if out.is_empty() {
            out.push(RuntimeEvent::FilesViewChanged {
                repo: key.to_path_buf(),
            });
        }
        self.pending.append(&mut out);
    }

    /// Shows only the files whose path holds `text`, ignoring case, with
    /// their folders open; empty for every file.
    pub fn set_files_filter(&mut self, key: &Path, text: &str) {
        self.edit_files_tree(key, |files| {
            if files.filter == text {
                return false;
            }
            files.filter = text.to_owned();
            files.tree.set_filter(text)
        });
    }

    /// Opens or closes the folder row `path`.
    pub fn open_files_folder(&mut self, key: &Path, path: &str, open: bool) {
        self.edit_files_tree(key, |files| {
            files.tree.set_open(path, open);
            true
        });
    }

    /// Opens every folder but the ignored ones.
    pub fn open_every_files_folder(&mut self, key: &Path) {
        self.edit_files_tree(key, |files| {
            files.tree.open_all(&files.listing);
            true
        });
    }

    pub fn close_files_folders(&mut self, key: &Path) {
        self.edit_files_tree(key, |files| {
            files.tree.close_all();
            true
        });
    }

    /// Opens the folders holding `path`.
    pub fn reveal_in_files(&mut self, key: &Path, path: &str) {
        self.edit_files_tree(key, |files| files.tree.reveal(path));
    }

    /// Cuts the rows again when `edit` changed what they show.
    fn edit_files_tree(&mut self, key: &Path, edit: impl FnOnce(&mut FilesView) -> bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let files = files_view(state);
        if edit(files) {
            files.rebuild();
            self.pending.push(RuntimeEvent::FilesTreeChanged {
                repo: key.to_path_buf(),
            });
        }
    }

    /// Takes in what the Files views' jobs read and starts the next ones.
    pub(super) fn advance_files_views(&mut self, out: &mut Vec<RuntimeEvent>) {
        let shows_ignored = self.config.files_show_ignored;
        for state in self.repos.values_mut() {
            if state.files_view.is_none() {
                continue;
            }
            advance_version(&self.scheduler, state, out);
            advance_tree(&self.scheduler, shows_ignored, state, out);
            advance_open(&self.scheduler, &mut self.diff_generation, state, out);
        }
    }
}

fn files_view(state: &mut RepoState) -> &mut FilesView {
    state
        .files_view
        .get_or_insert_with(|| Box::new(FilesView::new()))
}

/// After a status refresh: the files may have changed, whatever it found
/// (ignored files, or a tracked file's contents).
pub(super) fn files_after_status(state: &mut RepoState) {
    if let Some(files) = state.files_view.as_mut() {
        files.refreshed();
    }
}

/// After a host's poll that found nothing new ([`super::host_stamps`]).
pub(super) fn files_after_quiet_poll(state: &mut RepoState) {
    if let Some(files) = state.files_view.as_mut() {
        files.polled_quietly();
    }
}

/// After the refs were read: the version follows its ref, or goes back to
/// the working copy when that is gone.
pub(super) fn files_after_refs(state: &mut RepoState, out: &mut Vec<RuntimeEvent>) {
    let (Some(files), Some(refs)) = (state.files_view.as_mut(), state.refs.as_deref()) else {
        return;
    };
    let followed = files.version.followed(refs);
    if followed.as_ref() == Some(&files.version) {
        return;
    }
    let repo = state.key.clone();
    if followed.is_none() {
        out.push(RuntimeEvent::FilesVersionLost {
            repo: repo.clone(),
            name: files.version.display_name().to_owned(),
        });
    }
    files.set_version(followed.unwrap_or_default());
    files.show_current();
    // Its commit is another one, even while its content stays.
    out.push(RuntimeEvent::DiffChanged {
        repo: repo.clone(),
        slot: DiffSlot::Files,
    });
    out.push(RuntimeEvent::FilesViewChanged { repo });
}

/// Finds the version asked for: among the refs, else git resolves it.
fn advance_version(scheduler: &JobScheduler, state: &mut RepoState, out: &mut Vec<RuntimeEvent>) {
    let Some(files) = state.files_view.as_mut() else {
        return;
    };
    let Some(pending) = files.pending.as_mut() else {
        return;
    };
    let repo = state.key.clone();
    let found = if pending.spec.is_empty() {
        Ok(Version::WorkingCopy)
    } else if pending.read.is_none() {
        let (Some(refs), Some(toplevel)) = (state.refs.as_deref(), state.toplevel.clone()) else {
            return; // the repository is still opening
        };
        match Version::find(&pending.spec, refs) {
            Some(version) => Ok(version),
            // A deleted branch is not looked for among other names.
            None if pending.restoring && pending.spec.starts_with("refs/") => Err(None),
            None => {
                let spec = pending.spec.clone();
                // The shelf's own name; its stash's subject once it is gone
                // from the list.
                let shelf = Version::shelf_of(&spec).map(|oid| {
                    let known = state.shelves.iter().find(|s| s.oid == oid);
                    known.map(|s| s.name.clone())
                });
                pending.read = Some(Read::submit(
                    scheduler,
                    &repo,
                    JobPriority::Interactive,
                    move |ctx| match shelf {
                        Some(name) => find_shelf(ctx, &toplevel, &spec, name),
                        None => find_version(ctx, &toplevel, &spec),
                    },
                ));
                return;
            }
        }
    } else {
        match take(&mut pending.read) {
            None => return,
            Some(Landed::Done(Ok(Some(found)))) => Ok(found),
            Some(Landed::Done(Ok(None))) => Err(None),
            Some(Landed::Done(Err(err))) => Err(Some(err)),
            Some(_) => Err(None),
        }
    };
    let (spec, restoring) = (std::mem::take(&mut pending.spec), pending.restoring);
    files.open_waiting(found.is_ok());
    match found {
        Ok(version) => files.set_version(version),
        Err(None) if restoring => out.push(RuntimeEvent::FilesVersionLost {
            repo: repo.clone(),
            name: Version::name_of(&spec).to_owned(),
        }),
        Err(error) => out.push(RuntimeEvent::FilesVersionFailed {
            repo: repo.clone(),
            spec,
            error,
        }),
    }
    if files.show_current() {
        out.push(RuntimeEvent::DiffChanged {
            repo: repo.clone(),
            slot: DiffSlot::Files,
        });
    }
    out.push(RuntimeEvent::FilesViewChanged { repo });
}

/// The commit `spec` names.
fn find_version(
    ctx: &JobContext,
    toplevel: &Path,
    spec: &str,
) -> Result<Option<Version>, GitError> {
    let found = ctx
        .backend()
        .find_commit(toplevel, spec, ctx.cancel_token())?;
    Ok(found.map(|found| Version::Commit {
        oid: found.oid,
        subject: found.subject,
    }))
}

/// The shelf `spec` asks for, with its new files' paths.
fn find_shelf(
    ctx: &JobContext,
    toplevel: &Path,
    spec: &str,
    name: Option<String>,
) -> Result<Option<Version>, GitError> {
    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
    let oid = Version::shelf_of(spec).unwrap_or(spec);
    let Some(found) = backend.find_commit(toplevel, oid, cancel)? else {
        return Ok(None);
    };
    let new = match backend.find_commit(toplevel, &format!("{}^3", found.oid), cancel)? {
        Some(new) => Some(ShelvedNew {
            paths: backend
                .commit_files(toplevel, &new.oid, cancel)?
                .into_iter()
                .map(|entry| entry.path)
                .collect(),
            oid: new.oid,
        }),
        None => None,
    };
    let name = name.unwrap_or(found.subject);
    Ok(Some(Version::shelf(found.oid, name, new)))
}

fn advance_tree(
    scheduler: &JobScheduler,
    shows_ignored: bool,
    state: &mut RepoState,
    out: &mut Vec<RuntimeEvent>,
) {
    let (Some(files), Some(toplevel)) = (state.files_view.as_mut(), state.toplevel.as_ref()) else {
        return;
    };
    let key = &state.key;
    let working = files.version.is_working_copy();
    let mut changed = false;
    let mut cut = false;

    if files.shows_ignored != shows_ignored {
        files.shows_ignored = shows_ignored;
        files.ignored_read = None;
        files.ignored_stale = true;
        files.ignored_pace = Pace::default();
        if !shows_ignored && !files.ignored.is_empty() {
            files.ignored = Arc::default();
            files.ignored_version += 1;
        }
    }
    files.ignored_stale &= shows_ignored;
    match take(&mut files.ignored_read) {
        Some(Landed::Done(Ok(read))) => {
            files.ignored_pace.ran(read.took);
            if *files.ignored != read.entries {
                files.ignored = Arc::new(read.entries);
                files.ignored_version += 1;
            }
        }
        Some(Landed::Done(Err(err))) => {
            // The rows without them stay.
            files.error = Some(err);
            changed = true;
        }
        _ => {}
    }
    match take(&mut files.list_read) {
        Some(Landed::Done(Ok(listed))) => {
            changed |= files.error.is_some();
            cut = !files.listed;
            files.listed = true;
            files.error = None;
            files.ignored_listed = listed.ignored;
            files.base = listed.base;
            if let Some(listing) = listed.listing {
                files.listing = listing;
                cut = true;
            }
            if let Some(marks) = listed.marks {
                files.marks = marks;
                changed = true;
            }
        }
        Some(Landed::Done(Err(err))) => {
            files.error = Some(err);
            changed = true;
        }
        Some(_) => {
            files.error = Some(GitError::new(
                FILES_VIEW_JOB_LABEL,
                GitErrorKind::Cancelled,
                "cancelled",
            ));
            changed = true;
        }
        None => {}
    }
    let mut landed = Vec::new();
    files.folder_reads.retain(|reads| match reads.read.poll() {
        Landed::Waiting => true,
        Landed::Done((read, took)) => {
            landed.push((reads.paths.clone(), read, reads.again.then_some(took)));
            false
        }
        Landed::Lost => false,
    });
    for (paths, read, again) in landed {
        if let Some(took) = again {
            files.folders_pace.ran(took);
        }
        for (path, read) in paths.into_iter().zip(read) {
            // Closed meanwhile: it is read when opened again.
            if files.tree.folder_read(&path).is_some_and(|r| *r != read) {
                files.tree.set_read(path, read);
                cut = true;
            }
        }
    }

    if cut {
        files.rebuild();
        changed = true;
    }
    if changed {
        out.push(RuntimeEvent::FilesTreeChanged { repo: key.clone() });
    }
    if !files.visible || files.is_restoring() {
        return;
    }

    if files.list_read.is_none() {
        let source = match (files.version.oid(), &state.status, &files.base) {
            (Some(_), ..) if files.list_stale => Some(Source::Commit(files.version.clone())),
            (None, Some(status), _) if files.list_stale => {
                Some(Source::WorkingCopy(Box::new(status.clone())))
            }
            // Only the ignored files changed.
            (None, _, Some(base)) if files.ignored_listed != files.ignored_version => {
                Some(Source::Listed(Arc::clone(base)))
            }
            _ => None,
        };
        if let Some(source) = source {
            files.list_stale &= matches!(source, Source::Listed(_));
            let list = List {
                toplevel: toplevel.clone(),
                source,
                ignored: Arc::clone(&files.ignored),
                ignored_version: files.ignored_version,
                before: Arc::clone(&files.listing),
                marks: Arc::clone(&files.marks),
            };
            let priority = if files.listed {
                JobPriority::Normal
            } else {
                JobPriority::Interactive
            };
            files.list_read = Some(Read::submit(scheduler, key, priority, |ctx| list.run(ctx)));
        }
    }
    if !working {
        return;
    }
    if files.ignored_stale && files.ignored_read.is_none() && files.ignored_pace.is_ready() {
        files.ignored_stale = false;
        let toplevel = toplevel.clone();
        files.ignored_read = Some(Read::submit(
            scheduler,
            key,
            JobPriority::Normal,
            move |ctx| read_ignored(ctx, &toplevel),
        ));
    }
    if !files.listed {
        return;
    }
    // The ignored folders shown open and not read yet, one job each: a large
    // one doesn't hold up the others.
    let recut = std::mem::take(&mut files.recut);
    let unread = if recut {
        files.tree.ignored_open(true)
    } else {
        Vec::new()
    };
    for path in &unread {
        files.tree.set_read(path.clone(), FolderRead::Loading);
        let paths = vec![path.clone()];
        files.folder_reads.push(FolderReads {
            read: read_folders(scheduler, key, toplevel, &paths, JobPriority::Interactive),
            paths,
            again: false,
        });
    }
    if files.folders_stale
        && files.folders_pace.is_ready()
        && !files.folder_reads.iter().any(|r| r.again)
    {
        files.folders_stale = false;
        let mut paths = files.tree.ignored_open(false);
        paths.retain(|p| files.tree.folder_read(p) != Some(&FolderRead::Loading));
        if !paths.is_empty() {
            files.folder_reads.push(FolderReads {
                read: read_folders(scheduler, key, toplevel, &paths, JobPriority::Normal),
                paths,
                again: true,
            });
        }
    }
}

enum Source {
    WorkingCopy(Box<RepoStatus>),
    /// The working copy's files as last listed.
    Listed(Arc<Vec<Entry>>),
    Commit(Version),
}

/// A listing job.
struct List {
    toplevel: PathBuf,
    source: Source,
    ignored: Arc<Vec<Entry>>,
    ignored_version: u64,
    before: Arc<Listing>,
    marks: Arc<Marks>,
}

impl List {
    fn run(self, ctx: &JobContext) -> Result<Listed, GitError> {
        let cancel = ctx.cancel_token();
        let (base, marks) = match self.source {
            Source::Listed(base) => (Some(base), None),
            Source::WorkingCopy(status) => {
                let (index, skipped) = ctx.backend().index_files(&self.toplevel, cancel)?;
                let gone = gone(&self.toplevel, &status, skipped).map_err(|err| {
                    GitError::new("read files", GitErrorKind::Io, err.to_string())
                })?;
                let entries = working_entries(index, &status, &gone);
                (Some(Arc::new(entries)), Some(Marks::of(&status)))
            }
            Source::Commit(version) => {
                let read = |oid: &str| ctx.backend().commit_files(&self.toplevel, oid, cancel);
                let mut entries = read(version.oid().unwrap_or_default())?;
                let mut marks = Marks::default();
                if let Some(new) = version.shelved_new() {
                    entries.extend(read(&new.oid)?);
                    marks = Marks::of_new(&new.paths);
                }
                return Ok(Listed {
                    base: None,
                    listing: changed(Listing::build(&entries, &[]), &self.before),
                    marks: changed(marks, &self.marks),
                    ignored: self.ignored_version,
                });
            }
        };
        let entries = base.as_deref().map_or(&[][..], |b| &b[..]);
        Ok(Listed {
            listing: changed(Listing::build(entries, &self.ignored), &self.before),
            marks: marks.and_then(|m| changed(m, &self.marks)),
            ignored: self.ignored_version,
            base,
        })
    }
}

fn changed<T: PartialEq>(new: T, before: &T) -> Option<Arc<T>> {
    (new != *before).then(|| Arc::new(new))
}

/// The index's paths that are not on disk though the status doesn't say so:
/// conflicted ones, and among those git skips (`skipped`) the ones a sparse
/// checkout leaves out. The latter are not looked for on an SSH host.
fn gone(
    toplevel: &Path,
    status: &RepoStatus,
    skipped: HashSet<String>,
) -> io::Result<HashSet<String>> {
    let conflicted: Vec<String> = status
        .changes
        .iter()
        .filter(|c| matches!(c.state, FileState::Unmerged(_)))
        .map(|c| slashed(&c.path))
        .collect();
    let mut gone = HashSet::new();
    let mut check = |paths: Vec<String>| -> io::Result<()> {
        for batch in paths.chunks(STAT_BATCH) {
            let on_disk: Vec<PathBuf> = batch.iter().map(|p| toplevel.join(p)).collect();
            for ((path, full), meta) in batch
                .iter()
                .zip(&on_disk)
                .zip(files::metadata_many(&on_disk)?)
            {
                // A link to nothing is there all the same.
                if files::absent_as_none(meta)?.is_none() && files::link_target(full).is_err() {
                    gone.insert(path.clone());
                }
            }
        }
        Ok(())
    };
    check(conflicted)?;
    if !files::is_remote(toplevel) {
        // A folder left out leaves out all it holds: one look for them all.
        let mut folders: HashMap<String, bool> = HashMap::new();
        let (in_folders, left_out): (Vec<String>, Vec<String>) = skipped
            .into_iter()
            .partition(|p| has_folder(toplevel, folder_of(p), &mut folders));
        check(in_folders)?;
        gone.extend(left_out);
    }
    Ok(gone)
}

/// Whether the folder `path` is on disk, remembered in `known`.
fn has_folder(toplevel: &Path, path: &str, known: &mut HashMap<String, bool>) -> bool {
    if path.is_empty() {
        return true;
    }
    if let Some(&found) = known.get(path) {
        return found;
    }
    let found = has_folder(toplevel, folder_of(path), known)
        && files::metadata(toplevel.join(path)).is_ok_and(|m| m.is_folder());
    known.insert(path.to_owned(), found);
    found
}

/// The working copy's ignored files, folders holding nothing else as one.
fn read_ignored(ctx: &JobContext, toplevel: &Path) -> Result<Ignored, GitError> {
    let started = Instant::now();
    let paths = ctx
        .backend()
        .ignored_entries(toplevel, ctx.cancel_token())?;
    let mut entries: Vec<Entry> = paths
        .iter()
        .map(|path| {
            let path = slashed(path);
            match path.strip_suffix('/') {
                Some(folder) => Entry::new(folder, EntryKind::Folder),
                None => Entry::new(path, EntryKind::File),
            }
        })
        .collect();
    let folders: Vec<&mut Entry> = entries
        .iter_mut()
        .filter(|e| e.kind == EntryKind::Folder)
        .collect();
    name_folders(toplevel, folders)
        .map_err(|err| GitError::new("read ignored folders", GitErrorKind::Io, err.to_string()))?;
    Ok(Ignored {
        entries,
        took: started.elapsed(),
    })
}

/// Tells links to folders and repositories from the plain folders.
fn name_folders(toplevel: &Path, mut folders: Vec<&mut Entry>) -> io::Result<()> {
    for batch in folders.chunks_mut(STAT_BATCH / 2) {
        let paths: Vec<PathBuf> = batch
            .iter()
            .flat_map(|e| {
                let folder = toplevel.join(&e.path);
                let git = folder.join(".git");
                [folder, git]
            })
            .collect();
        let found = files::metadata_many(&paths)?;
        for (entry, found) in batch.iter_mut().zip(found.chunks(2)) {
            entry.kind = match found {
                [Ok(folder), _] if folder.symlink => EntryKind::Link,
                [_, Ok(_)] => EntryKind::Repository,
                _ => EntryKind::Folder,
            };
        }
    }
    Ok(())
}

fn read_folders(
    scheduler: &JobScheduler,
    key: &Path,
    toplevel: &Path,
    paths: &[String],
    priority: JobPriority,
) -> Read<(Vec<FolderRead>, Duration)> {
    let toplevel = toplevel.to_path_buf();
    let paths = paths.to_vec();
    Read::submit(scheduler, key, priority, move |ctx| {
        let started = Instant::now();
        let read = paths
            .iter()
            .take_while(|_| !ctx.is_cancelled())
            .map(|path| match read_folder(&toplevel, path) {
                Ok(nodes) => FolderRead::Read(nodes),
                Err(err) => FolderRead::Failed(err.to_string()),
            })
            .collect();
        (read, started.elapsed())
    })
}

/// What the ignored folder `path` holds: one level. Links are listed, never
/// followed, so nothing outside the repository is read and no loop is.
fn read_folder(toplevel: &Path, path: &str) -> io::Result<Vec<Node>> {
    let folder = toplevel.join(path);
    if files::metadata(&folder)?.symlink {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a link"));
    }
    let mut entries: Vec<Entry> = files::read_dir(&folder)?
        .into_iter()
        .filter(|e| e.name != ".git")
        .map(|e| {
            let kind = match e.kind {
                _ if e.symlink => EntryKind::Link,
                FileKind::Dir => EntryKind::Folder,
                FileKind::File | FileKind::Other => EntryKind::File,
            };
            Entry::new(format!("{path}/{}", e.name), kind)
        })
        .collect();
    let folders = entries
        .iter_mut()
        .filter(|e| e.kind == EntryKind::Folder)
        .collect();
    name_folders(toplevel, folders)?;
    let mut nodes: Vec<Node> = entries
        .into_iter()
        .map(|e| Node::new(e.path, e.kind, true))
        .collect();
    sort_nodes(&mut nodes);
    Ok(nodes)
}
