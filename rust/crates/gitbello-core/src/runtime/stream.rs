//! All files mode: every file of a list, one after another, each its own
//! diff ([`DiffSlot::Stream`], by its host and its index in the stream's
//! [`StreamList`]), so each card is the same [`DiffState`] one-file mode
//! shows. A stream per host ([`StreamHost`]): History's loaded commit,
//! Compare's comparison shown, a shelf's files and Changes' local changes.
//!
//! - **Entries** come from the host's list as an explicit entry list
//!   ([`StreamList`]): files and Folded files group headers in the list's
//!   order; a closed group's files are left out until it opens.
//! - **Lazy loads:** the UI says which rows it shows ([`Runtime::set_stream_window`]);
//!   the open files there load, nearest the top first, at most
//!   [`STREAM_MAX_LOADING`] at a time. A new window cancels the loads the old
//!   one started that it no longer has.
//! - **Eviction:** past [`STREAM_MAX_FILES`] loaded files or
//!   [`STREAM_MAX_BYTES`], the loaded files farthest from the window are
//!   dropped (never one in it).
//! - **Collapse:** kept by what the stream shows (the commit, the
//!   comparison, the shelf) and path for the session; files in a Folded
//!   files group start collapsed. A collapsed file does not load.
//! - **Find** counts every file of the list, closed groups included, in
//!   background chunks of [`FIND_CHUNK_FILES`] files read with one git
//!   process each where they share a commit side; files over the size limit
//!   are skipped until Load anyway. Stepping places matches in the loaded
//!   cards.
//! - **F7** steps through each file's change blocks, then stops on every
//!   file of the list (one without changed lines is one stop).
//! - **Changes** keeps its cards' indices while the list changes: a file
//!   gets the next index when it first shows and keeps it for as long as
//!   the mode is on (a file that leaves and comes back takes its old one),
//!   so a status refresh adds and removes cards without a new generation.
//!   Its cards reload when what they read changed, and their line picks
//!   follow the commit selection ([`RepoState::line_picks`]). A background
//!   read ([`STREAM_STATS_JOB_LABEL`]) counts the tracked files' lines and
//!   sizes the new ones, for the heights of cards not loaded yet.

use super::*;
use crate::backend::{ChunkDiff, ALONE_UNMATCHED};
use crate::diff::find::{FindQuery, FindResults, FindRows};
use crate::diff::minimap::{overview, ConflictMinimap, DiffMinimap, MinimapSource, StripMap};
use crate::folded::{FoldList, FoldedRows, ListRow};
use crate::merge::{ConflictFile, ConflictKind, ConflictLayout, ConflictRowKind};
use crate::search_files::WholeFileEdit;

/// Label of a stream file's diff load.
pub const STREAM_DIFF_JOB_LABEL: &str = "load commit file diff";
/// Label of a chunk of the stream's Find count.
pub const STREAM_FIND_JOB_LABEL: &str = "find in commit files";
/// Stream diffs loading at once.
pub const STREAM_MAX_LOADING: usize = 6;
/// Loaded stream diffs kept before the farthest are dropped.
pub const STREAM_MAX_FILES: usize = 300;
/// Bytes of loaded stream diffs kept before the farthest are dropped
/// (see [`DiffState::approx_bytes`]).
pub const STREAM_MAX_BYTES: usize = 192 * 1024 * 1024;
/// Label of the Changes stream's line counts.
pub const STREAM_STATS_JOB_LABEL: &str = "count changed lines";
/// Rows a Changes card not loaded yet is guessed to have until its lines
/// are counted.
const GUESSED_ROWS: u32 = 12;
/// A Changes file's `--numstat` counts and its row estimate (a new file's,
/// from its size).
type FileStats = (Option<(u32, u32)>, Option<u32>);
/// Bytes a line of a new file is guessed to take, for its card's height.
pub(super) const BYTES_PER_LINE: u64 = 40;
/// Files a Find count job reads with one git process.
pub const FIND_CHUNK_FILES: usize = 25;
/// Bytes of one chunk's output past which its files are read alone.
const FIND_CHUNK_CAP: usize = 64 * 1024 * 1024;
/// Match positions kept per file for the strip.
const MAX_FILE_POSITIONS: usize = 4096;
/// A position on a file's strip, in millionths.
const POSITION_SCALE: f64 = 1_000_000.0;

/// Which list's files a stream shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamHost {
    /// History's loaded commit.
    Commit,
    /// Compare's comparison shown (All changes, a commit, a Versions pair).
    Compare,
    /// The shelf shown in Changes' shelves mode.
    Shelf,
    /// Changes' local changes.
    Changes,
}

/// Hosts there are.
const HOSTS: usize = 4;

impl StreamHost {
    pub const ALL: [Self; HOSTS] = [Self::Commit, Self::Compare, Self::Shelf, Self::Changes];

    const fn index(self) -> usize {
        match self {
            Self::Commit => 0,
            Self::Compare => 1,
            Self::Shelf => 2,
            Self::Changes => 3,
        }
    }

    /// Its name in slot ids and the UI's calls.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Compare => "compare",
            Self::Shelf => "shelf",
            Self::Changes => "changes",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.id() == id)
    }

    /// The Folded files list whose groups its group rows are.
    fn fold_list(self) -> Option<FoldList> {
        match self {
            Self::Commit => Some(FoldList::Commit),
            Self::Compare => Some(FoldList::Compare),
            Self::Shelf => None,
            Self::Changes => Some(FoldList::Changes),
        }
    }
}

/// One file of a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamFile {
    pub path: PathBuf,
    /// Its diff as one-file mode selects it (before the whitespace setting).
    pub target: DiffTarget,
    /// Lines added and removed, when the list knows them.
    pub stat: Option<(u32, u32)>,
    /// About how many rows its diff shows, when `stat` does not say (a new
    /// file's, from its size).
    pub rows: Option<u32>,
    /// A conflicted file (Changes): its card loads no diff.
    pub conflicted: bool,
}

impl StreamFile {
    /// A file of `target` with `stat`.
    pub fn new(target: DiffTarget, stat: Option<(u32, u32)>) -> Self {
        Self {
            path: target.path.clone(),
            target,
            stat,
            rows: None,
            conflicted: false,
        }
    }
}

/// What a stream shows: its files and its entries, in the order the host's
/// list has them. Each host builds it from its list's model, so a list
/// shown another way (a folder tree) can give its own order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamList {
    /// What it shows (a commit, a comparison, a shelf): collapsed cards
    /// are remembered by it.
    identity: String,
    files: Vec<StreamFile>,
    /// The entries: files (by index in `files`) and group headers (by
    /// index in the host's groups).
    entries: Vec<ListRow>,
    /// Each file's entry (none while its group is closed or the list
    /// leaves it out).
    entry_of: Vec<Option<usize>>,
    /// Each file's Folded files group.
    group_of: Vec<Option<usize>>,
    /// The order Find and F7 step through the files: the entries', a closed
    /// group's files where its header is.
    order: Vec<usize>,
    /// Each file's item in the host's list, where the host keeps them
    /// (Changes: its index in the status).
    items: Vec<Option<usize>>,
}

impl StreamList {
    /// `files` as one flat list, in order.
    pub fn flat(identity: String, files: Vec<StreamFile>) -> Self {
        let n = files.len();
        Self::new(
            identity,
            files,
            (0..n).map(ListRow::Item).collect(),
            vec![None; n],
            &[],
        )
    }

    /// The files of a Folded files list: `entries` its entries in order
    /// (its rows, or its tree's `ordered_entries`), whose item `i` is file
    /// `file_of(i)`; `rows` holds its groups.
    pub fn folded(
        identity: String,
        files: Vec<StreamFile>,
        entries: &[ListRow],
        rows: &FoldedRows,
        file_of: impl Fn(usize) -> Option<usize>,
    ) -> Self {
        let entries = entries
            .iter()
            .filter_map(|row| match *row {
                ListRow::Item(item) => file_of(item).map(ListRow::Item),
                ListRow::Group(g) => Some(ListRow::Group(g)),
            })
            .collect();
        let mut group_of = vec![None; files.len()];
        let mut closed = Vec::new();
        for (g, group) in rows.groups().iter().enumerate() {
            let members: Vec<usize> = group.items.iter().filter_map(|&i| file_of(i)).collect();
            for &file in &members {
                if let Some(slot) = group_of.get_mut(file) {
                    *slot = Some(g);
                }
            }
            closed.push(if group.open { Vec::new() } else { members });
        }
        Self::new(identity, files, entries, group_of, &closed)
    }

    fn new(
        identity: String,
        files: Vec<StreamFile>,
        entries: Vec<ListRow>,
        group_of: Vec<Option<usize>>,
        closed: &[Vec<usize>],
    ) -> Self {
        let mut entry_of = vec![None; files.len()];
        let mut order = Vec::with_capacity(files.len());
        for (row, entry) in entries.iter().enumerate() {
            match *entry {
                ListRow::Item(file) => {
                    if let Some(slot) = entry_of.get_mut(file) {
                        *slot = Some(row);
                    }
                    order.push(file);
                }
                ListRow::Group(g) => order.extend(closed.get(g).into_iter().flatten()),
            }
        }
        Self {
            identity,
            files,
            entries,
            entry_of,
            group_of,
            order,
            items: Vec::new(),
        }
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }

    pub fn files(&self) -> &[StreamFile] {
        &self.files
    }

    pub fn file(&self, file: usize) -> Option<&StreamFile> {
        self.files.get(file)
    }

    pub fn entries(&self) -> &[ListRow] {
        &self.entries
    }

    /// Whether `file` is in a Folded files group.
    pub fn folded_file(&self, file: usize) -> bool {
        self.group_of.get(file).copied().flatten().is_some()
    }

    /// Gives `file` an entry at row `at` (at most the end) when it has
    /// none, stepping through it after the file before it.
    fn keep(&mut self, file: usize, at: usize) {
        if self.entry_of.get(file).is_none_or(Option::is_some) {
            return;
        }
        let at = at.min(self.entries.len());
        let before = self.entries[..at].iter().rev().find_map(|row| match *row {
            ListRow::Item(f) => Some(f),
            ListRow::Group(_) => None,
        });
        self.entries.insert(at, ListRow::Item(file));
        for row in self.entry_of.iter_mut().flatten() {
            if *row >= at {
                *row += 1;
            }
        }
        self.entry_of[file] = Some(at);
        let step = before
            .and_then(|f| self.order.iter().position(|&o| o == f))
            .map_or(0, |p| p + 1);
        self.order.insert(step.min(self.order.len()), file);
    }

    fn same_files(&self, other: &Self) -> bool {
        self.identity == other.identity && self.files == other.files
    }
}

/// Every host's stream of a repository.
#[derive(Debug, Default)]
pub(super) struct Streams {
    /// Each host's stream; `None` while its All files mode is off.
    on: [Option<FileStream>; HOSTS],
    /// Cards collapsed or opened by hand, by what the stream showed and
    /// path, for the session; the rest start collapsed only in a Folded
    /// files group.
    collapsed: [HashMap<(String, PathBuf), bool>; HOSTS],
    /// Bumped whenever a stream's files are dropped (another list, the mode
    /// switched): addresses of older cards no longer apply.
    generation: [u64; HOSTS],
    /// The Changes list was built again: the Changes stream takes it.
    pub(super) changes_dirty: bool,
    /// A status refresh landed: the Changes stream's loaded cards load again
    /// when what they read changed.
    pub(super) changes_reload: bool,
    /// The status changed: the Changes stream counts its lines again.
    pub(super) changes_count: bool,
}

impl Streams {
    fn get(&self, host: StreamHost) -> Option<&FileStream> {
        self.on[host.index()].as_ref()
    }

    fn get_mut(&mut self, host: StreamHost) -> Option<&mut FileStream> {
        self.on[host.index()].as_mut()
    }

    /// The hosts whose All files mode is on.
    fn hosts(&self) -> impl Iterator<Item = StreamHost> + '_ {
        StreamHost::ALL
            .into_iter()
            .filter(|h| self.on[h.index()].is_some())
    }

    /// Where file `file` of `host`'s stream keeps its diff.
    pub(super) fn file_slot(
        &mut self,
        host: StreamHost,
        file: u32,
    ) -> Option<&mut Option<DiffState>> {
        self.get_mut(host)?.file_slot(file)
    }

    pub(super) fn file(&self, host: StreamHost, file: u32) -> Option<&DiffState> {
        self.get(host)?.file(file)
    }

    /// Every stream file with a diff kept.
    pub(super) fn loaded_slots(&self) -> Vec<DiffSlot> {
        self.hosts()
            .flat_map(|host| {
                self.get(host)
                    .into_iter()
                    .flat_map(move |s| s.loaded_files().map(move |f| DiffSlot::Stream(host, f)))
            })
            .collect()
    }

    /// Changes card `file`'s line picks (empty when its lines cannot be
    /// picked or it is not loaded).
    pub(super) fn card_picks(&self, file: u32) -> &[PickState] {
        self.get(StreamHost::Changes)
            .and_then(|s| s.picks.get(&file))
            .map_or(&[], Vec::as_slice)
    }

    /// The diffs `host`'s stream keeps.
    pub(super) fn loaded_files(&self, host: StreamHost) -> impl Iterator<Item = &DiffState> {
        self.get(host)
            .into_iter()
            .flat_map(|s| s.files.iter().flatten())
    }

    /// The query every file of `host`'s stream finds.
    pub(super) fn query(&self, host: StreamHost) -> Option<&FindQuery> {
        self.get(host)?.query.as_ref()
    }

    /// The resolver of conflicted card `file` (Changes), once its load
    /// started.
    pub(super) fn conflict(&self, host: StreamHost, file: u32) -> Option<&ConflictState> {
        self.get(host)?.conflicts.get(&file)
    }

    pub(super) fn conflict_mut(
        &mut self,
        host: StreamHost,
        file: u32,
    ) -> Option<&mut ConflictState> {
        self.get_mut(host)?.conflicts.get_mut(&file)
    }

    /// Every card with a resolver kept, by file index.
    pub(super) fn conflict_slots(&self) -> Vec<DiffSlot> {
        let mut files: Vec<u32> = self
            .get(StreamHost::Changes)
            .map(|s| s.conflicts.keys().copied().collect())
            .unwrap_or_default();
        files.sort_unstable();
        files
            .into_iter()
            .map(|f| DiffSlot::Stream(StreamHost::Changes, f))
            .collect()
    }
}

/// One host's files in All files mode.
#[derive(Debug, Default)]
pub(super) struct FileStream {
    /// What it shows; `None` while the host's list loads.
    list: Option<StreamList>,
    /// Each file's diff, by its index in the list's files.
    files: Vec<Option<DiffState>>,
    /// Files loaded with Load anyway: they load whole again.
    full: HashSet<u32>,
    /// The rows the UI shows.
    window: Option<Range<usize>>,
    /// The shelf the stream shows (the shelf host only).
    shelf: Option<String>,
    query: Option<FindQuery>,
    find: Option<StreamFind>,
    find_generation: u64,
    /// Files and bytes kept before evicting, when not the defaults.
    budget: Option<(usize, usize)>,
    /// Each loaded Changes card's line picks (see [`RepoState::line_picks`]).
    picks: HashMap<u32, Vec<PickState>>,
    /// Each conflicted Changes card's resolver, by file, once its load
    /// started (beside `files`, which holds its changed side's diff while
    /// it shows that).
    conflicts: HashMap<u32, ConflictState>,
    /// Conflicted files whose card shows the changed side's diff (Show
    /// changes), by path, kept while the mode is on (a card loaded again
    /// shows it again).
    conflict_changes: HashSet<PathBuf>,
    /// The Changes stream's line counts and row guesses by path, from the
    /// last [`STREAM_STATS_JOB_LABEL`] read.
    stats: HashMap<PathBuf, FileStats>,
    /// That read while it runs, and the generation its result must carry.
    stats_job: Option<JobId>,
    stats_generation: u64,
    /// How long the last of those reads took.
    stats_took: Option<Duration>,
}

impl FileStream {
    /// Where file `file`'s diff is kept.
    fn file_slot(&mut self, file: u32) -> Option<&mut Option<DiffState>> {
        self.files.get_mut(usize::try_from(file).ok()?)
    }

    /// File `file`'s diff, once its load started.
    fn file(&self, file: u32) -> Option<&DiffState> {
        self.files.get(usize::try_from(file).ok()?)?.as_ref()
    }

    /// The files with a diff kept (loading or loaded).
    fn loaded_files(&self) -> impl Iterator<Item = u32> + '_ {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, d)| d.is_some())
            .filter_map(|(i, _)| u32::try_from(i).ok())
    }

    /// Shows `list`'s files (or nothing), none loaded.
    fn attach(&mut self, list: Option<StreamList>, scheduler: &JobScheduler) {
        self.drop_files(scheduler);
        self.files = vec![None; list.as_ref().map_or(0, |l| l.files.len())];
        self.list = list;
    }

    /// Drops every file and the Find count, cancelling their jobs.
    fn drop_files(&mut self, scheduler: &JobScheduler) {
        for diff in self.files.iter().flatten() {
            if let Some(job) = diff.job.filter(|_| diff.loading) {
                scheduler.cancel(job);
            }
        }
        self.cancel_find(scheduler);
        if let Some(job) = self.stats_job.take() {
            scheduler.cancel(job);
        }
        self.list = None;
        self.files.clear();
        self.full.clear();
        self.picks.clear();
        self.conflicts.clear();
        self.window = None;
    }

    /// Drops file `file`'s diff (cancelling its load), its picks and its
    /// Find count.
    fn drop_file(&mut self, file: usize, scheduler: &JobScheduler) {
        if let Some(diff) = self.files.get_mut(file).and_then(Option::take) {
            if let Some(job) = diff.job.filter(|_| diff.loading) {
                scheduler.cancel(job);
            }
        }
        if let Ok(f) = u32::try_from(file) {
            self.picks.remove(&f);
            self.full.remove(&f);
            if let Some(conflict) = self.conflicts.remove(&f) {
                if let Some((job, _)) = conflict.states_job {
                    scheduler.cancel(job);
                }
            }
        }
        if let Some(found) = self.find.as_mut().and_then(|f| f.found.get_mut(file)) {
            *found = None;
        }
    }

    fn cancel_find(&mut self, scheduler: &JobScheduler) {
        if let Some(find) = self.find.take() {
            for job in find.jobs {
                scheduler.cancel(job);
            }
        }
    }
}

/// The Find count over the stream's files.
#[derive(Debug)]
struct StreamFind {
    generation: u64,
    /// Each file's matches, by its index; `None` until counted.
    found: Vec<Option<FileFound>>,
    jobs: Vec<JobId>,
    /// Files a chunk could not read, and why.
    fallbacks: Vec<(u32, &'static str)>,
    processes: usize,
    started: Instant,
    took: Option<Duration>,
}

/// One file's matches, as the count found them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFound {
    pub count: usize,
    /// Where they are on the file's whole-file strip, in millionths (at
    /// most [`MAX_FILE_POSITIONS`]).
    pub positions: Vec<u32>,
    /// Larger than the limit: not searched until Load anyway.
    pub too_large: bool,
    pub capped: bool,
}

/// The geometry of the stream's cards as laid out, for placing Find marks
/// by a card's own rows: its header's and a row's height (px), and whether
/// its lines show side by side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardRows {
    pub header: f64,
    pub row: f64,
    pub split: bool,
}

/// One file's stretch of the strip: slices `from..to`, its laid-out height.
struct StreamBand {
    file: usize,
    from: usize,
    to: usize,
    height: f64,
    collapsed: bool,
}

/// What a [`STREAM_FIND_JOB_LABEL`] job found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamFindOutput {
    generation: u64,
    found: Vec<(u32, FileFound)>,
    fallbacks: Vec<(u32, &'static str)>,
    processes: usize,
}

/// A row of the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEntry {
    /// A file, by its index in the stream's files.
    File {
        file: usize,
        collapsed: bool,
        /// In a Folded files group.
        folded: bool,
    },
    /// A Folded files group's header, by its index in the host's groups.
    Group(usize),
}

/// How far the Find count is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamFindInfo {
    /// Matches counted so far.
    pub total: usize,
    pub files: usize,
    /// Files counted so far.
    pub counted: usize,
    pub done: bool,
    /// A file had more matches than were kept.
    pub capped: bool,
    /// Files over the size limit, not searched.
    pub too_large: usize,
    /// Files a chunk read alone, and why.
    pub fallbacks: Vec<(u32, &'static str)>,
    /// git processes the count started.
    pub processes: usize,
    /// How long the count took, once done.
    pub took: Option<Duration>,
}

/// Where Find or F7 steps from in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamFrom {
    /// A row of its card (the current match's or change's).
    Row(usize),
    /// The card's top: forward takes its first, backward the file before.
    Top,
    /// Just stepped into it (and loaded it): its first, or its last
    /// backward.
    Arrive,
}

/// Where a Find step lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFindStep {
    pub file: usize,
    /// The match in the file's loaded diff; `None` while it is not loaded
    /// (reveal and load it, then step in with [`StreamFrom::Arrive`]).
    pub index: Option<usize>,
}

/// Where an F7 step lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamChange {
    pub file: usize,
    pub to: ChangeStop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeStop {
    /// The first row of a change block.
    Row(usize),
    /// The card's top (a file without changed lines).
    Top,
    /// The file is not loaded: reveal and load it, then step in with
    /// [`StreamFrom::Arrive`].
    Load,
}

/// The list `host`'s stream shows now: built from the host's list, `None`
/// while it loads.
fn build_list(state: &RepoState, host: StreamHost) -> Option<StreamList> {
    match host {
        StreamHost::Commit => {
            let commit = state.commit.as_ref().filter(|c| {
                state
                    .commit_requested
                    .as_deref()
                    .is_none_or(|r| c.oid.starts_with(r))
            })?;
            let files = commit
                .files
                .iter()
                .map(|f| StreamFile::new(commit_file_target(commit, f), f.stat))
                .collect();
            Some(StreamList::folded(
                commit.oid.clone(),
                files,
                state.commit_tree.ordered_entries(),
                &state.commit_rows,
                Some,
            ))
        }
        StreamHost::Compare => {
            let compare = state.compare.as_ref()?;
            let shown = compare.shown_comparison()?;
            let identity = format!(
                "{}..{}{}{}",
                shown.left.oid.as_deref().unwrap_or_default(),
                shown.right.oid.as_deref().unwrap_or_default(),
                if shown.right.kind == crate::compare::SideKind::WorkingCopy {
                    "+working"
                } else {
                    ""
                },
                if shown.interdiff { "~versions" } else { "" },
            );
            let files = shown
                .files
                .iter()
                .map(|f| StreamFile::new(shown.target(f), f.stats))
                .collect();
            // The tree's items are positions among the files the filter
            // shows, as the rows' are: each maps to its file once.
            let indices = compare.shown_indices();
            Some(StreamList::folded(
                identity,
                files,
                compare.tree().ordered_entries(),
                compare.rows(),
                |i| indices.get(i).copied(),
            ))
        }
        StreamHost::Shelf => {
            let oid = state.streams.get(host)?.shelf.as_deref()?;
            let files = state
                .shelf_files(oid)?
                .iter()
                .map(|f| StreamFile::new(shelf_file_target(oid, f), None))
                .collect();
            Some(match state.shelf_tree(oid) {
                Some(tree) => StreamList::folded(
                    oid.to_owned(),
                    files,
                    tree.ordered_entries(),
                    &FoldedRows::default(),
                    Some,
                ),
                None => StreamList::flat(oid.to_owned(), files),
            })
        }
        StreamHost::Changes => {
            let previous = state.streams.get(host)?.list.as_ref();
            build_changes_list(state, previous)
        }
    }
}

/// What the Changes stream shows: the Changes list's files in its order,
/// each keeping the index `previous` gave its path (a new path the next
/// one; the paths no longer listed keep theirs, without an entry).
fn build_changes_list(state: &RepoState, previous: Option<&StreamList>) -> Option<StreamList> {
    let status = state.changes_status()?;
    let stats = state.streams.get(StreamHost::Changes).map(|s| &s.stats);
    let mut files: Vec<StreamFile> = previous.map(|l| l.files.clone()).unwrap_or_default();
    let mut index: HashMap<PathBuf, usize> = files
        .iter()
        .enumerate()
        .map(|(i, f)| (f.path.clone(), i))
        .collect();
    let mut file_of: Vec<Option<usize>> = vec![None; status.changes.len()];
    let mut items: Vec<Option<usize>> = Vec::new();
    for &i in state.changes.indices() {
        let Some(change) = status.changes.get(i) else {
            continue;
        };
        let target = state.amended_target(changes::change_diff_target(Some(change), &change.path));
        let (stat, rows) = match stats.and_then(|s| s.get(&change.path)) {
            Some(&(stat, rows)) => (stat, rows),
            None => (None, Some(GUESSED_ROWS)),
        };
        let file = StreamFile {
            path: change.path.clone(),
            target,
            stat,
            rows,
            conflicted: changes::is_conflicted(change),
        };
        let at = match index.get(&change.path) {
            Some(&at) => {
                files[at] = file;
                at
            }
            None => {
                index.insert(change.path.clone(), files.len());
                files.push(file);
                files.len() - 1
            }
        };
        file_of[i] = Some(at);
        if items.len() <= at {
            items.resize(at + 1, None);
        }
        items[at] = Some(i);
    }
    items.resize(files.len(), None);
    let mut list = StreamList::folded(
        WORKING_IDENTITY.to_owned(),
        files,
        state.changes.tree().ordered_entries(),
        state.changes.rows(),
        |i| file_of.get(i).copied().flatten(),
    );
    list.items = items;
    // The card with unsaved edits stays where it was, though its file is no
    // longer listed (not a change any more, or hidden by the list).
    if let Some((file, path)) = state.dirty_draft_card() {
        let file = usize::try_from(file).unwrap_or(usize::MAX);
        if list.files.get(file).is_some_and(|f| f.path == path) {
            let at = previous
                .and_then(|p| p.entry_of.get(file).copied().flatten())
                .unwrap_or(usize::MAX);
            list.keep(file, at);
        }
    }
    Some(list)
}

/// What the Changes stream shows, for its collapsed cards.
const WORKING_IDENTITY: &str = "working";

impl RepoState {
    /// Whether `host` shows All files mode.
    pub fn stream_on(&self, host: StreamHost) -> bool {
        self.streams.get(host).is_some()
    }

    /// Bumped whenever `host`'s stream files are dropped: a card address
    /// made before names nothing now.
    pub fn stream_generation(&self, host: StreamHost) -> u64 {
        self.streams.generation[host.index()]
    }

    /// What `host`'s stream shows, once its list loaded.
    pub fn stream_list(&self, host: StreamHost) -> Option<&StreamList> {
        self.streams.get(host)?.list.as_ref()
    }

    /// The Folded files rows `host`'s group entries index into.
    pub fn stream_groups(&self, host: StreamHost) -> Option<&FoldedRows> {
        match host {
            StreamHost::Commit => Some(&self.commit_rows),
            StreamHost::Compare => self.compare.as_ref().map(CompareState::rows),
            StreamHost::Shelf => None,
            StreamHost::Changes => Some(self.changes.rows()),
        }
    }

    /// The shelf the shelf stream shows.
    pub fn stream_shelf(&self) -> Option<&str> {
        self.streams.get(StreamHost::Shelf)?.shelf.as_deref()
    }

    /// Rows of the stream: the list's entries.
    pub fn stream_entry_count(&self, host: StreamHost) -> usize {
        self.stream_list(host).map_or(0, |l| l.entries.len())
    }

    pub fn stream_entry(&self, host: StreamHost, row: usize) -> Option<StreamEntry> {
        let list = self.stream_list(host)?;
        Some(match *list.entries.get(row)? {
            ListRow::Item(file) => StreamEntry::File {
                file,
                collapsed: self.stream_collapsed(host, file),
                folded: list.folded_file(file),
            },
            ListRow::Group(group) => StreamEntry::Group(group),
        })
    }

    /// The row of file `file` (none while its group is closed).
    pub fn stream_entry_of_file(&self, host: StreamHost, file: usize) -> Option<usize> {
        self.stream_list(host)?
            .entry_of
            .get(file)
            .copied()
            .flatten()
    }

    /// Whether file `file`'s card is collapsed: as the user left it in what
    /// the stream shows, else collapsed only in a Folded files group.
    pub fn stream_collapsed(&self, host: StreamHost, file: usize) -> bool {
        let Some(list) = self.stream_list(host) else {
            return false;
        };
        let Some(path) = list.files.get(file).map(|f| &f.path) else {
            return false;
        };
        self.streams.collapsed[host.index()]
            .get(&(list.identity.clone(), path.clone()))
            .copied()
            .unwrap_or_else(|| list.folded_file(file))
    }

    /// The files in the order Find and F7 step through them: the list's, a
    /// closed group's files where its header is.
    pub fn stream_order(&self, host: StreamHost) -> Vec<usize> {
        self.stream_list(host)
            .map(|l| l.order.clone())
            .unwrap_or_default()
    }

    /// Files with a diff kept, and about how many bytes they hold.
    pub fn stream_kept(&self, host: StreamHost) -> (usize, usize) {
        let Some(stream) = self.streams.get(host) else {
            return (0, 0);
        };
        let diffs = stream
            .files
            .iter()
            .flatten()
            .fold((0, 0), |(n, b), d| (n + 1, b + d.approx_bytes()));
        // A conflicted card showing its changed side keeps both: one card.
        stream.conflicts.iter().fold(diffs, |(n, b), (file, c)| {
            let shown = stream.file(*file).is_some();
            (n + usize::from(!shown), b + c.approx_bytes())
        })
    }

    /// Stream files whose diff is loading.
    pub fn stream_loading(&self, host: StreamHost) -> usize {
        self.streams.get(host).map_or(0, |s| {
            s.files.iter().flatten().filter(|d| d.loading).count()
                + s.conflicts.values().filter(|c| c.loading).count()
        })
    }

    /// The Find count's progress (none without a query).
    pub fn stream_find_info(&self, host: StreamHost) -> Option<StreamFindInfo> {
        let stream = self.streams.get(host)?;
        let find = stream.find.as_ref()?;
        // The list's files (a Changes file no longer listed keeps its place).
        let order = stream
            .list
            .as_ref()
            .map(|l| l.order.as_slice())
            .unwrap_or_default();
        let counted = order.iter().filter_map(|&f| find.found.get(f)?.as_ref());
        // A loaded resolver counts its rows as they are now.
        let live = |f: usize| {
            self.stream_resolver(host, f)?;
            self.stream_live_count(host, f, false)
        };
        let total = order
            .iter()
            .map(|&f| {
                live(f).unwrap_or_else(|| {
                    find.found
                        .get(f)
                        .and_then(Option::as_ref)
                        .map_or(0, |c| c.count)
                })
            })
            .sum();
        let counted_files = order
            .iter()
            .filter(|&&f| find.found.get(f).is_some_and(Option::is_some) || live(f).is_some())
            .count();
        Some(StreamFindInfo {
            total,
            files: order.len(),
            counted: counted_files,
            done: find.jobs.is_empty(),
            capped: counted.clone().any(|f| f.capped),
            too_large: counted.filter(|f| f.too_large).count(),
            fallbacks: find.fallbacks.clone(),
            processes: find.processes,
            took: find.took,
        })
    }

    /// The Changes stream's files with Find matches counted (in the order
    /// Find steps through them), for Replace all: each one's path, whether
    /// it is conflicted and its count.
    pub(super) fn stream_replace_files(&self) -> Vec<WholeFileEdit> {
        let host = StreamHost::Changes;
        let Some(list) = self.stream_list(host) else {
            return Vec::new();
        };
        list.order
            .iter()
            .filter_map(|&f| {
                let counted = self.stream_file_count(host, f, false);
                let file = list.files.get(f)?;
                (counted > 0).then(|| WholeFileEdit {
                    path: file.path.clone(),
                    conflicted: file.conflicted,
                    counted,
                })
            })
            .collect()
    }

    /// File `file`'s matches as counted (none until counted).
    pub fn stream_file_found(&self, host: StreamHost, file: usize) -> Option<&FileFound> {
        self.streams
            .get(host)?
            .find
            .as_ref()?
            .found
            .get(file)?
            .as_ref()
    }

    /// The loaded diff of file `file`, when it is one to place rows in.
    fn stream_loaded(&self, host: StreamHost, file: usize) -> Option<&DiffState> {
        self.diff_in(DiffSlot::Stream(host, u32::try_from(file).ok()?))
            .filter(|d| d.diff.is_some() && !d.loading)
    }

    /// The loaded resolver of conflicted card `file`, when it shows text
    /// (its rows are what Find searches).
    fn stream_resolver(&self, host: StreamHost, file: usize) -> Option<&ConflictState> {
        self.resolver_in(DiffSlot::Stream(host, u32::try_from(file).ok()?))
            .filter(|c| !c.loading && c.file().is_some_and(|f| f.kind.is_text()))
    }

    /// Whether card `file` shows rows Find can place matches in: a loaded
    /// diff, or a loaded resolver.
    fn stream_searchable(&self, host: StreamHost, file: usize) -> bool {
        self.stream_loaded(host, file).is_some() || self.stream_resolver(host, file).is_some()
    }

    /// Matches in file `file`: a loaded resolver's (they change as blocks
    /// are chosen and lines typed), else as counted, else in its loaded
    /// diff.
    fn stream_file_count(&self, host: StreamHost, file: usize, split: bool) -> usize {
        if self.stream_resolver(host, file).is_some() {
            return self.stream_live_count(host, file, split).unwrap_or(0);
        }
        if let Some(found) = self.stream_file_found(host, file) {
            return found.count;
        }
        self.stream_live_count(host, file, split).unwrap_or(0)
    }

    fn stream_live_count(&self, host: StreamHost, file: usize, split: bool) -> Option<usize> {
        if !self.stream_searchable(host, file) {
            return None;
        }
        let slot = FindSlot::Diff(DiffSlot::Stream(host, u32::try_from(file).ok()?));
        self.with_found(slot, split, |found, _| found.len())
    }

    /// The next Find match from `from` in file `file` (`side` and `column`
    /// as [`FindResults::nearest`] takes them), or the first (last) of the
    /// next file with one, wrapping around the list.
    #[allow(clippy::too_many_arguments)]
    pub fn stream_find_step(
        &self,
        host: StreamHost,
        file: usize,
        from: StreamFrom,
        side: u8,
        column: Option<u32>,
        split: bool,
        forward: bool,
    ) -> Option<StreamFindStep> {
        self.streams.query(host)?;
        let order = self.stream_order(host);
        let pos = order.iter().position(|&f| f == file)?;
        let within = |row: Option<usize>| {
            if !self.stream_searchable(host, file) {
                return None;
            }
            let slot = FindSlot::Diff(DiffSlot::Stream(host, u32::try_from(file).ok()?));
            self.with_found(slot, split, |found, rows| {
                found.nearest_within(rows, row, side, column, forward)
            })
            .flatten()
        };
        let here = match from {
            StreamFrom::Row(row) => within(Some(row)),
            StreamFrom::Top if !forward => None,
            StreamFrom::Top | StreamFrom::Arrive => within(None),
        };
        if let Some(index) = here {
            return Some(StreamFindStep {
                file,
                index: Some(index),
            });
        }
        if from == StreamFrom::Arrive && !self.stream_searchable(host, file) {
            return Some(StreamFindStep { file, index: None });
        }
        let len = order.len();
        for k in 1..=len {
            let at = if forward {
                (pos + k) % len
            } else {
                (pos + len - k % len) % len
            };
            let next = order[at];
            if self.stream_file_count(host, next, split) == 0 {
                continue;
            }
            let index = self
                .stream_live_count(host, next, split)
                .filter(|&n| n > 0)
                .map(|n| if forward { 0 } else { n - 1 });
            return Some(StreamFindStep { file: next, index });
        }
        None
    }

    /// Match `index` of file `file` counted across the list (from 0).
    pub fn stream_find_ordinal(
        &self,
        host: StreamHost,
        file: usize,
        index: usize,
        split: bool,
    ) -> Option<usize> {
        self.streams.query(host)?;
        let order = self.stream_order(host);
        let pos = order.iter().position(|&f| f == file)?;
        let before: usize = order[..pos]
            .iter()
            .map(|&f| self.stream_file_count(host, f, split))
            .sum();
        Some(before + index)
    }

    /// The next F7 stop from `from` in file `file`: its next change block,
    /// else the next file (its first change, or its top when it has none),
    /// wrapping around the list.
    pub fn stream_change_step(
        &self,
        host: StreamHost,
        file: usize,
        from: StreamFrom,
        split: bool,
        forward: bool,
    ) -> Option<StreamChange> {
        let order = self.stream_order(host);
        let pos = order.iter().position(|&f| f == file)?;
        let blocks = |file: usize| -> Option<Vec<usize>> {
            self.stream_minimap(host, file, split, |mini| change_blocks(mini))
        };
        let edge = |blocks: &[usize]| {
            let row = if forward {
                blocks.first()
            } else {
                blocks.last()
            };
            row.map_or(ChangeStop::Top, |&r| ChangeStop::Row(r))
        };
        match from {
            StreamFrom::Row(row) => {
                if let Some(blocks) = blocks(file) {
                    let next = if forward {
                        blocks.iter().find(|&&b| b > row)
                    } else {
                        blocks.iter().rev().find(|&&b| b < row)
                    };
                    if let Some(&next) = next {
                        return Some(StreamChange {
                            file,
                            to: ChangeStop::Row(next),
                        });
                    }
                }
            }
            StreamFrom::Top if forward => {
                if let Some(first) = blocks(file).and_then(|b| b.first().copied()) {
                    return Some(StreamChange {
                        file,
                        to: ChangeStop::Row(first),
                    });
                }
            }
            StreamFrom::Top => {}
            StreamFrom::Arrive => {
                let to = match blocks(file) {
                    Some(b) => edge(&b),
                    None if self.stream_settled(host, file) => ChangeStop::Top,
                    None => ChangeStop::Load,
                };
                return Some(StreamChange { file, to });
            }
        }
        let len = order.len();
        let at = if forward {
            (pos + 1) % len
        } else {
            (pos + len - 1) % len
        };
        let next = order[at];
        let to = match blocks(next) {
            Some(b) => edge(&b),
            // Loaded without a diff to place rows in (an error): its top.
            None if self.stream_settled(host, next) => ChangeStop::Top,
            None => ChangeStop::Load,
        };
        Some(StreamChange { file: next, to })
    }

    /// F8 from conflicted card `file` (or, with `from` [`StreamFrom::Top`]
    /// or a row, from that row of it): the next (or previous) conflict
    /// block header of that card, else the first (or last) block of the
    /// next conflicted card in list order, skipping the rest and wrapping
    /// around; [`ChangeStop::Load`] for a card whose resolver is not read
    /// yet. `from` [`StreamFrom::Arrive`] stops in `file` itself. `None`
    /// when no card is conflicted.
    pub fn stream_conflict_step(
        &self,
        host: StreamHost,
        file: usize,
        from: StreamFrom,
        split: bool,
        forward: bool,
    ) -> Option<StreamChange> {
        let headers = |file: usize| -> Option<Vec<usize>> {
            let slot = DiffSlot::Stream(host, u32::try_from(file).ok()?);
            let conflict = self
                .conflict_in(slot)
                .filter(|c| !c.loading || c.file.is_some())?;
            if conflict.file.is_none() || conflict.shows_changes() {
                // Read without text (its first read failed) or showing
                // its changed side's diff: one stop, its top.
                return Some(Vec::new());
            }
            let layout = conflict.layout();
            let rows: Vec<usize> = if split {
                layout
                    .split
                    .iter()
                    .enumerate()
                    .filter(|(_, (l, _))| l.is_some_and(|r| r.kind == ConflictRowKind::Header))
                    .map(|(i, _)| i)
                    .collect()
            } else {
                layout
                    .unified
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.kind == ConflictRowKind::Header)
                    .map(|(i, _)| i)
                    .collect()
            };
            Some(rows)
        };
        let edge = |rows: &[usize]| {
            let row = if forward { rows.first() } else { rows.last() };
            row.map_or(ChangeStop::Top, |&r| ChangeStop::Row(r))
        };
        let stop_in = |file: usize| match headers(file) {
            Some(rows) => edge(&rows),
            None => ChangeStop::Load,
        };
        let order: Vec<usize> = self
            .stream_order(host)
            .into_iter()
            .filter(|&f| self.stream_conflicted(host, f) || f == file)
            .collect();
        let pos = order.iter().position(|&f| f == file);
        match from {
            StreamFrom::Arrive if self.stream_conflicted(host, file) => {
                return Some(StreamChange {
                    file,
                    to: stop_in(file),
                });
            }
            StreamFrom::Row(row) => {
                if let Some(rows) = headers(file) {
                    let next = if forward {
                        rows.iter().find(|&&r| r > row)
                    } else {
                        rows.iter().rev().find(|&&r| r < row)
                    };
                    if let Some(&next) = next {
                        return Some(StreamChange {
                            file,
                            to: ChangeStop::Row(next),
                        });
                    }
                }
            }
            StreamFrom::Top if forward => {
                if let Some(&first) = headers(file).as_deref().and_then(<[usize]>::first) {
                    return Some(StreamChange {
                        file,
                        to: ChangeStop::Row(first),
                    });
                }
            }
            StreamFrom::Top | StreamFrom::Arrive => {}
        }
        let conflicted: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&f| self.stream_conflicted(host, f))
            .collect();
        if conflicted.is_empty() {
            return None;
        }
        let next = match pos {
            Some(pos) => {
                let len = order.len();
                (1..=len)
                    .map(|k| {
                        if forward {
                            order[(pos + k) % len]
                        } else {
                            order[(pos + len - k) % len]
                        }
                    })
                    .find(|&f| self.stream_conflicted(host, f))?
            }
            None if forward => conflicted[0],
            None => *conflicted.last()?,
        };
        Some(StreamChange {
            file: next,
            to: stop_in(next),
        })
    }

    /// Runs `f` on the minimap rows of loaded card `file`: its resolver's
    /// (blocks, chosen lines) for a conflicted Changes card, else its diff's.
    fn stream_minimap<R>(
        &self,
        host: StreamHost,
        file: usize,
        split: bool,
        f: impl FnOnce(&dyn MinimapSource) -> R,
    ) -> Option<R> {
        let slot = DiffSlot::Stream(host, u32::try_from(file).ok()?);
        if let Some(conflict) = self.resolver_in(slot) {
            let conflicted = conflict.file.as_ref()?;
            return Some(f(&ConflictMinimap::new(
                conflicted,
                conflict.layout(),
                self.conflict_resolved(conflict),
                split,
                conflict.syntax(),
                conflict.line_states(),
            )));
        }
        let state = self.stream_loaded(host, file)?;
        let diff = state.diff()?;
        Some(f(&DiffMinimap::new(
            diff,
            state.layout(),
            state.old_file(),
            &[],
            split,
            state.syntax(),
            state.line_states(),
        )))
    }

    /// The status entry of Changes card `file` (none for a file no longer
    /// listed).
    pub fn stream_change(&self, file: usize) -> Option<&FileChange> {
        let list = self.stream_list(StreamHost::Changes)?;
        let item = list.items.get(file).copied().flatten()?;
        self.changes_status()?
            .changes
            .get(item)
            .filter(|c| list.files.get(file).is_some_and(|f| f.path == c.path))
    }

    /// Whether Changes card `file` shows only for its unsaved edits: the
    /// Changes list has no row for its file (no longer a change).
    pub fn stream_orphan(&self, file: usize) -> bool {
        self.stream_list(StreamHost::Changes)
            .is_some_and(|l| l.entry_of.get(file).copied().flatten().is_some())
            && self.stream_change(file).is_none()
    }

    /// How long the Changes stream's last line count took.
    pub fn stream_stats_took(&self) -> Option<Duration> {
        self.streams.get(StreamHost::Changes)?.stats_took
    }

    /// Whether file `file` is a conflicted Changes file (its card loads no
    /// diff).
    pub fn stream_conflicted(&self, host: StreamHost, file: usize) -> bool {
        self.stream_list(host)
            .and_then(|l| l.files.get(file))
            .is_some_and(|f| f.conflicted)
    }

    /// File `file` finished loading (with or without a diff; a conflicted
    /// card's resolver, read or failed).
    fn stream_settled(&self, host: StreamHost, file: usize) -> bool {
        let Ok(file) = u32::try_from(file) else {
            return false;
        };
        let slot = DiffSlot::Stream(host, file);
        if let Some(conflict) = self.resolver_in(slot) {
            return !conflict.loading;
        }
        self.diff_in(slot).is_some_and(|d| !d.loading)
    }

    /// The marks of the stream's loaded open files in `buckets` slices of a
    /// strip over the whole stream, each row taking `heights[row]` of it
    /// (the UI's card heights); see [`overview`].
    pub fn stream_overview(
        &self,
        host: StreamHost,
        heights: &[f64],
        split: bool,
        buckets: usize,
        whole_file: bool,
    ) -> Vec<u8> {
        let mut out = vec![0; buckets];
        for band in self.stream_bands(host, heights, buckets) {
            let (file, from, to) = (band.file, band.from, band.to);
            if band.collapsed {
                continue;
            }
            let Some(marks) = self.stream_minimap(host, file, split, |mini| {
                overview(mini, to - from, whole_file)
            }) else {
                continue;
            };
            for (bucket, flags) in out[from..to].iter_mut().zip(marks) {
                *bucket |= flags;
            }
        }
        out
    }

    /// The Find matches counted in the stream's files, in `buckets` slices
    /// of the strip [`Self::stream_overview`] draws: 1 where a slice holds
    /// one. A loaded open card places them by its own rows when `cards`
    /// gives their geometry (the row each match shows on, or the row that
    /// opens the gap it is in); other cards by where they are in the whole
    /// file. A collapsed card with matches marks its header.
    pub fn stream_find_overview(
        &self,
        host: StreamHost,
        heights: &[f64],
        buckets: usize,
        cards: Option<CardRows>,
    ) -> Vec<u8> {
        let mut out = vec![0; buckets];
        for band in self.stream_bands(host, heights, buckets) {
            let Some(found) = self.stream_file_found(host, band.file) else {
                continue;
            };
            let (from, to) = (band.from, band.to);
            if band.collapsed {
                if found.count > 0 {
                    out[from] = 1;
                }
                continue;
            }
            let span = (to - from) as f64;
            if let Some(cards) = cards.filter(|c| band.height > 0.0 && c.row > 0.0) {
                if self.stream_card_find_marks(host, band.file, &cards, band.height, |y| {
                    let at = from + ((y / band.height) * span) as usize;
                    if let Some(bucket) = out.get_mut(at.min(to - 1)) {
                        *bucket = 1;
                    }
                }) {
                    continue;
                }
            }
            for &p in &found.positions {
                let at = from + ((f64::from(p) / POSITION_SCALE) * span) as usize;
                if let Some(bucket) = out.get_mut(at.min(to - 1)) {
                    *bucket = 1;
                }
            }
        }
        out
    }

    /// Calls `mark` with the y (from the card's top) of each Find match of
    /// loaded card `file`; false when it is not loaded.
    fn stream_card_find_marks(
        &self,
        host: StreamHost,
        file: usize,
        cards: &CardRows,
        height: f64,
        mut mark: impl FnMut(f64),
    ) -> bool {
        if !self.stream_searchable(host, file) {
            return false;
        }
        let Ok(slot) = u32::try_from(file) else {
            return false;
        };
        let slot = FindSlot::Diff(DiffSlot::Stream(host, slot));
        self.with_found(slot, cards.split, |found, rows| {
            let mut last = usize::MAX;
            for index in 0..found.len() {
                let Some(placed) = found.locate(rows, index) else {
                    continue;
                };
                if placed.row == last {
                    continue;
                }
                last = placed.row;
                let y = cards.header + (placed.row as f64 + 0.5) * cards.row;
                mark(y.min(height - 0.5));
            }
        })
        .is_some()
    }

    /// Each file's slices of `buckets`, from the rows' `heights`.
    fn stream_bands(&self, host: StreamHost, heights: &[f64], buckets: usize) -> Vec<StreamBand> {
        let total: f64 = heights
            .iter()
            .filter(|h| h.is_finite())
            .map(|h| h.max(0.0))
            .sum();
        let mut bands = Vec::new();
        let Some(list) = self.stream_list(host) else {
            return bands;
        };
        if total <= 0.0 || buckets == 0 {
            return bands;
        }
        let mut top = 0.0;
        for (row, &height) in heights.iter().enumerate() {
            let height = if height.is_finite() {
                height.max(0.0)
            } else {
                0.0
            };
            let from = ((top / total) * buckets as f64) as usize;
            top += height;
            let to = (((top / total) * buckets as f64).ceil() as usize).clamp(from + 1, buckets);
            let from = from.min(buckets - 1);
            if let Some(&ListRow::Item(file)) = list.entries.get(row) {
                bands.push(StreamBand {
                    file,
                    from,
                    to,
                    height,
                    collapsed: self.stream_collapsed(host, file),
                });
            }
        }
        bands
    }

    /// The open files in the window, its top first.
    fn stream_wanted(&self, host: StreamHost) -> Vec<u32> {
        let Some(stream) = self.streams.get(host) else {
            return Vec::new();
        };
        let (Some(window), Some(list)) = (stream.window.clone(), stream.list.as_ref()) else {
            return Vec::new();
        };
        let end = window.end.min(list.entries.len());
        (window.start..end)
            .filter_map(|row| match *list.entries.get(row)? {
                ListRow::Item(file) if !self.stream_collapsed(host, file) => {
                    u32::try_from(file).ok()
                }
                _ => None,
            })
            .collect()
    }
}

/// The first row of each change block (a run of rows with an added,
/// removed or conflict line), as [`crate::diff::minimap::change_row`]
/// steps through them.
fn change_blocks(source: &dyn MinimapSource) -> Vec<usize> {
    let mut blocks = Vec::new();
    let mut previous = false;
    for row in 0..source.row_count() {
        let mini = source.row(row);
        if mini.left.is_none() && mini.right.is_none() {
            continue;
        }
        let changed = [mini.left, mini.right]
            .into_iter()
            .flatten()
            .any(|line| line.mark.is_change());
        if changed && !previous {
            blocks.push(row);
        }
        previous = changed;
    }
    blocks
}

/// Starts loading the window's open files that have no diff yet, at most
/// [`STREAM_MAX_LOADING`] at a time.
fn pump(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    host: StreamHost,
    generation: &mut u64,
) {
    let wanted = state.stream_wanted(host);
    let Some(stream) = state.streams.get(host) else {
        return;
    };
    let Some(list) = stream.list.as_ref() else {
        return;
    };
    let mut loading = stream.files.iter().flatten().filter(|d| d.loading).count()
        + stream.conflicts.values().filter(|c| c.loading).count();
    let mut starts = Vec::new();
    let mut conflicts = Vec::new();
    for file in wanted {
        if loading >= STREAM_MAX_LOADING {
            break;
        }
        let Some(info) = usize::try_from(file).ok().and_then(|f| list.files.get(f)) else {
            continue;
        };
        if info.conflicted {
            // Its resolver loads (see `load_card_conflict`).
            if !stream.conflicts.contains_key(&file) {
                conflicts.push((file, info.path.clone()));
                loading += 1;
            }
            continue;
        }
        if stream.file(file).is_some() {
            continue;
        }
        starts.push((file, info.target.clone(), stream.full.contains(&file)));
        loading += 1;
    }
    for (file, path) in conflicts {
        load_card_conflict(scheduler, state, file, &path, generation);
    }
    for (file, target, full) in starts {
        let target = shown_target(config, state, target);
        let slot = DiffSlot::Stream(host, file);
        let Some(current) = state.slot_mut(slot) else {
            continue;
        };
        *current = Some(DiffState::new(target, full));
        *generation += 1;
        submit_diff(scheduler, state, slot, *generation);
    }
}

/// Starts loading the resolver of conflicted Changes card `file` (its
/// `path`), showing its changed side's diff at once when the card did
/// before it was dropped.
fn load_card_conflict(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    file: u32,
    path: &Path,
    generation: &mut u64,
) {
    let Some(kind) = state.conflict_kind(path) else {
        return;
    };
    let Some(stream) = state.streams.get_mut(StreamHost::Changes) else {
        return;
    };
    let changes = stream.conflict_changes.contains(path);
    stream
        .conflicts
        .insert(file, ConflictState::new(path.to_path_buf(), kind));
    let slot = DiffSlot::Stream(StreamHost::Changes, file);
    *generation += 1;
    submit_conflict(scheduler, state, slot, *generation);
    if changes {
        show_card_changes(scheduler, state, file, true, generation);
    }
}

/// Shows the changed side's diff of conflicted card `file` (a conflict
/// without blocks) in its slot, or its card again; false when its conflict
/// has no such side.
pub(super) fn show_card_changes(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    file: u32,
    on: bool,
    generation: &mut u64,
) -> bool {
    let slot = DiffSlot::Stream(StreamHost::Changes, file);
    let Some(conflict) = state.conflict_in_mut(slot) else {
        return false;
    };
    let Some(stage) = conflict.changed_stage() else {
        return false;
    };
    conflict.changes = on;
    let path = conflict.path.clone();
    let Some(stream) = state.streams.get_mut(StreamHost::Changes) else {
        return false;
    };
    if on {
        stream.conflict_changes.insert(path.clone());
    } else {
        stream.conflict_changes.remove(&path);
    }
    let Some(current) = stream.file_slot(file) else {
        return false;
    };
    if let Some(job) = current.as_ref().and_then(|d| d.job.filter(|_| d.loading)) {
        scheduler.cancel(job);
    }
    *current = on.then(|| {
        DiffState::new(
            DiffTarget {
                kind: DiffKind::ConflictSide { stage },
                path,
                original_path: None,
                commit: None,
                ignore_whitespace: false,
            },
            false,
        )
    });
    if on {
        *generation += 1;
        submit_diff(scheduler, state, slot, *generation);
    }
    true
}

/// Drops the loaded files farthest from the window while the stream keeps
/// more than its budget; returns them.
fn evict(state: &mut RepoState, host: StreamHost) -> Vec<u32> {
    let (max_files, max_bytes) = state
        .streams
        .get(host)
        .and_then(|s| s.budget)
        .unwrap_or((STREAM_MAX_FILES, STREAM_MAX_BYTES));
    let (count, bytes) = state.stream_kept(host);
    if count <= max_files && bytes <= max_bytes {
        return Vec::new();
    }
    let mut wanted: HashSet<u32> = state.stream_wanted(host).into_iter().collect();
    // The card the draft edits keeps its diff (the draft shows in it).
    wanted.extend(state.draft_card().filter(|_| host == StreamHost::Changes));
    let Some(stream) = state.streams.get_mut(host) else {
        return Vec::new();
    };
    let rows: Vec<Option<usize>> = stream
        .list
        .as_ref()
        .map(|l| l.entry_of.clone())
        .unwrap_or_default();
    let window = stream.window.clone().unwrap_or(0..0);
    let distance = |file: usize| match rows.get(file).copied().flatten() {
        Some(row) if row < window.start => window.start - row,
        Some(row) if row >= window.end => row + 1 - window.end,
        Some(_) => 0,
        None => usize::MAX,
    };
    let mut candidates: Vec<(usize, u32, usize)> = stream
        .files
        .iter()
        .enumerate()
        .filter_map(|(i, d)| {
            let d = d.as_ref().filter(|d| !d.loading)?;
            let file = u32::try_from(i).ok().filter(|f| !wanted.contains(f))?;
            // A conflicted card's resolver goes with its side's diff.
            let conflict = stream
                .conflicts
                .get(&file)
                .map_or(0, ConflictState::approx_bytes);
            Some((distance(i), file, d.approx_bytes() + conflict))
        })
        .collect();
    candidates.extend(stream.conflicts.iter().filter_map(|(&file, c)| {
        let shown = stream.files.get(file as usize).is_some_and(Option::is_some);
        (!c.loading && !shown && !wanted.contains(&file))
            .then(|| (distance(file as usize), file, c.approx_bytes()))
    }));
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let (mut count, mut bytes) = (count, bytes);
    let mut dropped = Vec::new();
    for (_, file, size) in candidates {
        if count <= max_files && bytes <= max_bytes {
            break;
        }
        if let Some(slot) = stream.file_slot(file) {
            *slot = None;
        }
        stream.conflicts.remove(&file);
        count -= 1;
        bytes = bytes.saturating_sub(size);
        dropped.push(file);
    }
    dropped
}

/// Handles an event of a stream file's diff load: stores it, then starts
/// what follows it (sides, pictures, line states, the old file), the next
/// loads and the evictions.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_stream_diff(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    generation: &mut u64,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let Some((host, file)) = state.streams.hosts().find_map(|host| {
        let stream = state.streams.get(host)?;
        let file = stream
            .files
            .iter()
            .position(|d| d.as_ref().is_some_and(|d| d.job == Some(job)))?;
        Some((host, u32::try_from(file).ok()?))
    }) else {
        return;
    };
    let slot = DiffSlot::Stream(host, file);
    let landed = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
    apply_diff(state, slot, kind, repo, out);
    if host == StreamHost::Changes {
        if state.draft_card() == Some(file) {
            // The draft shows in its card again (or follows the file read).
            if landed {
                git_diff_shown(state, slot);
            }
            sync_draft(scheduler, state, slot);
            state.show_draft(scheduler);
            if landed && recount_draft_card(state, file) {
                out.push(RuntimeEvent::StreamFindChanged {
                    repo: repo.to_path_buf(),
                    host,
                });
            }
        }
        refresh_card_picks(state, file);
    }
    submit_image_reread(scheduler, state, slot);
    submit_markdown_images(scheduler, state, slot);
    submit_diff_states(scheduler, state, slot);
    submit_old_file(scheduler, state, slot);
    if landed {
        pump(scheduler, config, state, host, generation);
        for file in evict(state, host) {
            out.push(RuntimeEvent::DiffChanged {
                repo: repo.to_path_buf(),
                slot: DiffSlot::Stream(host, file),
            });
        }
    }
}

/// A Changes card's resolver was read: the next ones load, and the farthest
/// go past the budget.
pub(super) fn card_conflict_landed(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    generation: &mut u64,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let host = StreamHost::Changes;
    if !state.stream_on(host) {
        return;
    }
    pump(scheduler, config, state, host, generation);
    for file in evict(state, host) {
        out.push(RuntimeEvent::DiffChanged {
            repo: repo.to_path_buf(),
            slot: DiffSlot::Stream(host, file),
        });
    }
}

/// Keeps what a chunk of the Find count found, when it is still the count
/// shown.
pub(super) fn apply_stream_find(
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let output = match kind {
        EventKind::Finished(Ok(JobOutput::StreamFind(output))) => Some(output),
        EventKind::Finished(_) | EventKind::Cancelled => None,
        EventKind::Started | EventKind::Progress(_) => return,
    };
    let Some(host) = state.streams.hosts().find(|&host| {
        state
            .streams
            .get(host)
            .and_then(|s| s.find.as_ref())
            .is_some_and(|f| f.jobs.contains(&job))
    }) else {
        return;
    };
    // The card the draft edits counts its own text (see `recount_draft_card`).
    let draft = state.draft_card().filter(|_| host == StreamHost::Changes);
    let Some(find) = state.streams.get_mut(host).and_then(|s| s.find.as_mut()) else {
        return;
    };
    let Some(at) = find.jobs.iter().position(|&j| j == job) else {
        return;
    };
    find.jobs.remove(at);
    let mut recount = None;
    if let Some(output) = output.filter(|o| o.generation == find.generation) {
        for (file, found) in output.found {
            if Some(file) == draft {
                recount = draft;
                continue;
            }
            if let Some(slot) = usize::try_from(file)
                .ok()
                .and_then(|f| find.found.get_mut(f))
            {
                *slot = Some(found);
            }
        }
        find.fallbacks.extend(output.fallbacks);
        find.processes += output.processes;
    }
    if find.jobs.is_empty() && find.took.is_none() {
        find.took = Some(find.started.elapsed());
    }
    if let Some(file) = recount {
        let _ = recount_draft_card(state, file);
    }
    out.push(RuntimeEvent::StreamFindChanged {
        repo: repo.to_path_buf(),
        host,
    });
}

/// What a host's list shows may have changed (a commit requested or
/// loaded, a comparison or its filter, a shelf's files, a group opened or
/// closed, the groups' rules): each stream on takes its list again. Another
/// list (or other files) drops the cards and counts the query again; the
/// same files in another order only lay the stream out again.
pub(super) fn refresh_streams(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    generation: &mut u64,
    out: &mut Vec<RuntimeEvent>,
) {
    let hosts: Vec<StreamHost> = state.streams.hosts().collect();
    for host in hosts {
        refresh_stream(scheduler, config, state, host, generation, out);
    }
}

fn refresh_stream(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    host: StreamHost,
    generation: &mut u64,
    out: &mut Vec<RuntimeEvent>,
) {
    if host == StreamHost::Changes {
        refresh_changes_list(scheduler, config, state, generation, out);
        return;
    }
    let list = build_list(state, host);
    let Some(stream) = state.streams.get_mut(host) else {
        return;
    };
    if stream.list == list {
        return;
    }
    let reorder = matches!((&stream.list, &list), (Some(old), Some(new)) if old.same_files(new));
    if reorder {
        stream.list = list;
        pump(scheduler, config, state, host, generation);
    } else {
        stream.attach(list, scheduler);
        state.streams.generation[host.index()] += 1;
        start_find(scheduler, config, state, host);
    }
    out.push(RuntimeEvent::StreamChanged {
        repo: state.key.clone(),
        host,
    });
}

/// The Changes stream takes the Changes list again without a new
/// generation: the files no longer listed (or whose diff is another now)
/// drop their cards, new ones get theirs, and the cards on screen stay
/// whose they are.
fn refresh_changes_list(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    generation: &mut u64,
    out: &mut Vec<RuntimeEvent>,
) {
    let host = StreamHost::Changes;
    let list = build_list(state, host);
    let Some(stream) = state.streams.get_mut(host) else {
        return;
    };
    if stream.list == list {
        return;
    }
    let old = stream.list.take();
    let live: HashSet<usize> = list.iter().flat_map(|l| l.order.iter().copied()).collect();
    let mut recount = Vec::new();
    if let (Some(old), Some(new)) = (&old, &list) {
        for (i, was) in old.files.iter().enumerate() {
            let same = new
                .files
                .get(i)
                .is_some_and(|f| f.target == was.target && f.conflicted == was.conflicted);
            if !(same && live.contains(&i)) {
                stream.drop_file(i, scheduler);
                if live.contains(&i) {
                    recount.push(i);
                }
            }
        }
        if stream.find.is_some() {
            let was: HashSet<usize> = old.order.iter().copied().collect();
            recount.extend(new.order.iter().copied().filter(|f| !was.contains(f)));
            recount.sort_unstable();
            recount.dedup();
        } else {
            recount.clear();
        }
    }
    let files = list.as_ref().map_or(0, |l| l.files.len());
    stream.files.resize(files, None);
    if let Some(find) = stream.find.as_mut() {
        find.found.resize(files, None);
    }
    let fresh = old.is_none();
    stream.list = list;
    if fresh || recount.len() > FIND_CHUNK_FILES {
        start_find(scheduler, config, state, host);
    } else {
        for file in recount {
            if let Ok(file) = u32::try_from(file) {
                recount_file(scheduler, config, state, host, file);
            }
        }
    }
    pump(scheduler, config, state, host, generation);
    out.push(RuntimeEvent::StreamChanged {
        repo: state.key.clone(),
        host,
    });
}

/// The Changes stream after the Changes list was built again, a status
/// refresh landed or the status changed (see [`Streams::changes_dirty`] and
/// the others): it takes the list, loads again the cards whose file
/// changed (and counts them again for Find), and counts the lines again.
pub(super) fn advance_changes_stream(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    generation: &mut u64,
    out: &mut Vec<RuntimeEvent>,
) {
    let streams = &mut state.streams;
    let (dirty, reload, count) = (
        std::mem::take(&mut streams.changes_dirty),
        std::mem::take(&mut streams.changes_reload),
        std::mem::take(&mut streams.changes_count),
    );
    if !state.stream_on(StreamHost::Changes) {
        return;
    }
    if count {
        submit_stats(scheduler, state);
    }
    if dirty {
        refresh_changes_list(scheduler, config, state, generation, out);
    }
    if dirty || reload {
        // The status reconciles the selection.
        refresh_stream_picks(state);
    }
    if !reload {
        return;
    }
    let loaded: Vec<u32> = state
        .streams
        .get(StreamHost::Changes)
        .map(|s| s.loaded_files().collect())
        .unwrap_or_default();
    for file in loaded {
        let before = *generation;
        reload_slot_diff(
            scheduler,
            state,
            DiffSlot::Stream(StreamHost::Changes, file),
            generation,
        );
        if *generation != before {
            recount_file(scheduler, config, state, StreamHost::Changes, file);
        }
    }
}

/// What a [`STREAM_STATS_JOB_LABEL`] read found: the tracked files' lines
/// added and removed and the new files' sizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamStatsOutput {
    generation: u64,
    numstat: Vec<crate::backend::FileNumstat>,
    sizes: Vec<(PathBuf, u64)>,
    took: Duration,
}

/// Counts the Changes stream's lines in the background: one `git diff
/// --numstat` for the tracked files and each new file's size. A read still
/// running is cancelled; its result would be dropped anyway.
fn submit_stats(scheduler: &JobScheduler, state: &mut RepoState) {
    let (Some(toplevel), Some(status)) = (state.toplevel.clone(), state.changes_status()) else {
        return;
    };
    let new: Vec<PathBuf> = status
        .changes
        .iter()
        .filter(|c| matches!(c.state, FileState::Untracked | FileState::Ignored))
        .map(|c| c.path.clone())
        .collect();
    let base = state.amend_base().map(str::to_owned);
    let key = state.key.clone();
    let Some(stream) = state.streams.get_mut(StreamHost::Changes) else {
        return;
    };
    if let Some(job) = stream.stats_job.take() {
        scheduler.cancel(job);
    }
    stream.stats_generation += 1;
    let generation = stream.stats_generation;
    stream.stats_job = Some(scheduler.submit(JobSpec::read(
        &key,
        STREAM_STATS_JOB_LABEL,
        move |ctx| {
            let started = Instant::now();
            let numstat =
                ctx.backend()
                    .working_numstat(&toplevel, base.as_deref(), ctx.cancel_token())?;
            let mut sizes = Vec::with_capacity(new.len());
            if ctx.cancel_token().is_cancelled() {
                return Err(GitError::new(
                    STREAM_STATS_JOB_LABEL,
                    GitErrorKind::Cancelled,
                    "",
                ));
            }
            // One round trip on an SSH host.
            let full: Vec<PathBuf> = new.iter().map(|path| toplevel.join(path)).collect();
            let metas = crate::files::metadata_many(&full).map_err(|err| {
                GitError::new(STREAM_STATS_JOB_LABEL, GitErrorKind::Io, err.to_string())
            })?;
            for (path, meta) in new.into_iter().zip(metas) {
                if let Ok(meta) = meta {
                    sizes.push((path, meta.len));
                }
            }
            Ok(JobOutput::StreamStats(Box::new(StreamStatsOutput {
                generation,
                numstat,
                sizes,
                took: started.elapsed(),
            })))
        },
    )));
}

/// Keeps what the last [`STREAM_STATS_JOB_LABEL`] read found, when it is
/// still the last one asked for: the stream takes its list again with them.
pub(super) fn apply_stream_stats(state: &mut RepoState, job: JobId, kind: EventKind) {
    let Some(stream) = state.streams.get_mut(StreamHost::Changes) else {
        return;
    };
    if stream.stats_job != Some(job) {
        return;
    }
    let output = match kind {
        EventKind::Finished(Ok(JobOutput::StreamStats(output))) => output,
        EventKind::Finished(_) | EventKind::Cancelled => {
            stream.stats_job = None;
            return;
        }
        EventKind::Started | EventKind::Progress(_) => return,
    };
    stream.stats_job = None;
    if output.generation != stream.stats_generation {
        return;
    }
    let mut stats: HashMap<PathBuf, FileStats> =
        HashMap::with_capacity(output.numstat.len() + output.sizes.len());
    for (path, stat) in output.numstat {
        stats.insert(path, (stat, None));
    }
    for (path, size) in output.sizes {
        // A new file's diff is its lines, under one hunk header.
        let lines = u32::try_from(size.div_ceil(BYTES_PER_LINE)).unwrap_or(u32::MAX);
        stats.insert(path, (None, Some(lines.saturating_add(1))));
    }
    stream.stats = stats;
    stream.stats_took = Some(output.took);
    state.streams.changes_dirty = true;
}

/// Recomputes the line picks of Changes card `file` (none when its lines
/// cannot be picked).
pub(super) fn refresh_card_picks(state: &mut RepoState, file: u32) {
    let slot = DiffSlot::Stream(StreamHost::Changes, file);
    let picks = if !state.can_pick_lines_in(slot) {
        Vec::new()
    } else if let Some(states) = commit_groups::view_line_states(state, slot) {
        states
    } else {
        match state.diff_in(slot) {
            Some(DiffState {
                target,
                diff: Some(diff),
                ..
            }) => state.selection.line_states(&target.path, diff),
            _ => Vec::new(),
        }
    };
    if let Some(stream) = state.streams.get_mut(StreamHost::Changes) {
        if picks.is_empty() {
            stream.picks.remove(&file);
        } else {
            stream.picks.insert(file, picks);
        }
    }
}

/// Recomputes every loaded Changes card's line picks (the selection
/// changed).
pub(super) fn refresh_stream_picks(state: &mut RepoState) {
    let loaded: Vec<u32> = state
        .streams
        .get(StreamHost::Changes)
        .map(|s| s.loaded_files().collect())
        .unwrap_or_default();
    for file in loaded {
        refresh_card_picks(state, file);
    }
}

/// After a status refresh: the loaded cards of working-copy files load
/// again when their file changed.
pub(super) fn streams_after_status(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    generation: &mut u64,
) {
    let slots: Vec<DiffSlot> = state
        .streams
        .loaded_slots()
        .into_iter()
        .filter(|slot| !matches!(slot, DiffSlot::Stream(StreamHost::Changes, _)))
        .filter(|&slot| {
            state
                .diff_in(slot)
                .is_some_and(|d| matches!(d.target.kind, DiffKind::Working | DiffKind::Untracked))
        })
        .collect();
    for slot in slots {
        reload_slot_diff(scheduler, state, slot, generation);
    }
}

/// Starts the Find count of the stream's query over every file of its
/// list (none without a query).
fn start_find(scheduler: &JobScheduler, config: &Config, state: &mut RepoState, host: StreamHost) {
    let order = state.stream_order(host);
    let conflicted = conflicted_files(state, host, &order);
    let show_base = state.conflict_show_base;
    let targets: Vec<(u32, DiffTarget, bool)> = match state.streams.get(host) {
        Some(stream) => match stream.list.as_ref() {
            Some(list) => order
                .iter()
                .filter_map(|&f| {
                    let info = list.files.get(f).filter(|i| !i.conflicted)?;
                    let file = u32::try_from(f).ok()?;
                    let full = stream.full.contains(&file);
                    Some((file, shown_target(config, state, info.target.clone()), full))
                })
                .collect(),
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    let key = state.key.clone();
    let toplevel = state.toplevel.clone();
    let Some(stream) = state.streams.get_mut(host) else {
        return;
    };
    let files = stream.list.as_ref().map_or(0, |l| l.files.len());
    stream.cancel_find(scheduler);
    let (Some(query), Some(toplevel)) = (stream.query.clone(), toplevel) else {
        return;
    };
    if stream.list.is_none() {
        return;
    }
    stream.find_generation += 1;
    let generation = stream.find_generation;
    let mut find = StreamFind {
        generation,
        found: vec![None; files],
        jobs: Vec::new(),
        fallbacks: Vec::new(),
        processes: 0,
        started: Instant::now(),
        took: None,
    };
    // Whole files read alone; the rest in chunks of files one git process
    // reads together (one commit side, one whitespace setting).
    let (whole, limited): (Vec<_>, Vec<_>) = targets.into_iter().partition(|(_, _, full)| *full);
    for (file, target, _) in whole {
        find.jobs.push(submit_find(
            scheduler,
            &key,
            &toplevel,
            vec![(file, target)],
            None,
            &query,
            generation,
        ));
    }
    for group in chunk_groups(limited.into_iter().map(|(f, t, _)| (f, t)).collect()) {
        for chunk in group.chunks(FIND_CHUNK_FILES) {
            find.jobs.push(submit_find(
                scheduler,
                &key,
                &toplevel,
                chunk.to_vec(),
                Some(LARGE_DIFF_BYTES),
                &query,
                generation,
            ));
        }
    }
    if !conflicted.is_empty() {
        find.jobs.push(submit_conflict_find(
            scheduler, &key, &toplevel, conflicted, show_base, &query, generation,
        ));
    }
    if find.jobs.is_empty() {
        find.took = Some(Duration::ZERO);
    }
    stream.find = Some(find);
}

/// The conflicted files of `host`'s list among `order`, with their kind
/// and whether they are counted whole (Load anyway).
fn conflicted_files(
    state: &RepoState,
    host: StreamHost,
    order: &[usize],
) -> Vec<(u32, PathBuf, ConflictKind, bool)> {
    let Some(stream) = state.streams.get(host) else {
        return Vec::new();
    };
    let Some(list) = stream.list.as_ref() else {
        return Vec::new();
    };
    order
        .iter()
        .filter_map(|&f| {
            let info = list.files.get(f).filter(|i| i.conflicted)?;
            let file = u32::try_from(f).ok()?;
            let kind = state.conflict_kind(&info.path)?;
            Some((file, info.path.clone(), kind, stream.full.contains(&file)))
        })
        .collect()
}

/// A resolver card's rows changed (a choice, typing, a read): with a Find
/// query its count changes with them.
pub(super) fn conflict_card_changed(
    state: &RepoState,
    slot: DiffSlot,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    if let DiffSlot::Stream(host, _) = slot {
        if state.streams.query(host).is_some() {
            out.push(RuntimeEvent::StreamFindChanged {
                repo: repo.to_path_buf(),
                host,
            });
        }
    }
}

/// Counts the conflicted files of `host`'s list again (Show base changed):
/// their resolvers' rows changed.
pub(super) fn recount_conflicted(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    host: StreamHost,
) {
    let order = state.stream_order(host);
    let conflicted = conflicted_files(state, host, &order);
    let show_base = state.conflict_show_base;
    let (key, Some(toplevel)) = (state.key.clone(), state.toplevel.clone()) else {
        return;
    };
    let Some(stream) = state.streams.get_mut(host) else {
        return;
    };
    let Some(query) = stream.query.clone() else {
        return;
    };
    let Some(find) = stream.find.as_mut() else {
        return;
    };
    if conflicted.is_empty() {
        return;
    }
    for (file, ..) in &conflicted {
        if let Some(slot) = usize::try_from(*file)
            .ok()
            .and_then(|f| find.found.get_mut(f))
        {
            *slot = None;
        }
    }
    find.took = None;
    find.jobs.push(submit_conflict_find(
        scheduler,
        &key,
        &toplevel,
        conflicted,
        show_base,
        &query,
        find.generation,
    ));
}

/// Counts `query` in conflicted files as the resolver shows their rows
/// (`show_base`), read from the working copy: no git process. A file over
/// [`LARGE_DIFF_BYTES`] is too large unless counted whole.
fn submit_conflict_find(
    scheduler: &JobScheduler,
    key: &Path,
    toplevel: &Path,
    files: Vec<(u32, PathBuf, ConflictKind, bool)>,
    show_base: bool,
    query: &FindQuery,
    generation: u64,
) -> JobId {
    let (toplevel, query) = (toplevel.to_path_buf(), query.clone());
    scheduler.submit(JobSpec::read(key, STREAM_FIND_JOB_LABEL, move |ctx| {
        let mut found = Vec::with_capacity(files.len());
        for (file, path, kind, whole) in files {
            if ctx.cancel_token().is_cancelled() {
                return Err(GitError::new(
                    STREAM_FIND_JOB_LABEL,
                    GitErrorKind::Cancelled,
                    "",
                ));
            }
            let full = toplevel.join(&path);
            let large =
                crate::files::metadata(&full).is_ok_and(|m| m.len > LARGE_DIFF_BYTES as u64);
            if large && !whole {
                found.push((
                    file,
                    FileFound {
                        count: 0,
                        positions: Vec::new(),
                        too_large: true,
                        capped: false,
                    },
                ));
                continue;
            }
            let content = crate::files::read(&full).ok();
            let conflict = ConflictFile::new(path, kind, content);
            found.push((file, count_conflict(&conflict, show_base, &query)));
        }
        Ok(JobOutput::StreamFind(Box::new(StreamFindOutput {
            generation,
            found,
            fallbacks: Vec::new(),
            processes: 0,
        })))
    }))
}

/// `query`'s matches in the rows the resolver shows of `file`, with their
/// places on its whole-file strip.
fn count_conflict(file: &ConflictFile, show_base: bool, query: &FindQuery) -> FileFound {
    let mut found = FileFound {
        count: 0,
        positions: Vec::new(),
        too_large: false,
        capped: false,
    };
    if !file.kind.is_text() {
        return found;
    }
    let layout = ConflictLayout::build(file, show_base);
    let results = FindResults::in_conflict(file, &layout, false, query);
    found.count = results.len();
    found.capped = results.is_capped();
    if results.is_empty() {
        return found;
    }
    let mini = ConflictMinimap::new(file, &layout, &[], false, Syntax::plain(), None);
    let strip = StripMap::new(&mini, true);
    found.positions = (0..results.len().min(MAX_FILE_POSITIONS))
        .filter_map(|i| results.strip_position(FindRows::Lines, &strip, i))
        .map(|p| (p * POSITION_SCALE) as u32)
        .collect();
    found
}

/// `targets` split into runs one chunk read can cover: the same kind,
/// commit side and whitespace setting, in their first file's order.
fn chunk_groups(targets: Vec<(u32, DiffTarget)>) -> Vec<Vec<(u32, DiffTarget)>> {
    let mut groups: Vec<Vec<(u32, DiffTarget)>> = Vec::new();
    for (file, target) in targets {
        let together = |other: &DiffTarget| {
            other.kind == target.kind
                && other.commit == target.commit
                && other.ignore_whitespace == target.ignore_whitespace
        };
        match groups
            .iter_mut()
            .find(|g| g.first().is_some_and(|(_, t)| together(t)))
        {
            Some(group) => group.push((file, target)),
            None => groups.push(vec![(file, target)]),
        }
    }
    groups
}

/// Counts the Changes card the draft edits from the text it shows (its
/// unsaved edits included), when Find has a query and the card is loaded.
pub(super) fn recount_draft_card(state: &mut RepoState, file: u32) -> bool {
    let Some(stream) = state.streams.get(StreamHost::Changes) else {
        return false;
    };
    let (Some(query), Some(diff)) = (stream.query.as_ref(), stream.file(file)) else {
        return false;
    };
    let Some(shown) = diff.diff.as_ref().filter(|_| !diff.loading) else {
        return false;
    };
    let old = diff
        .old
        .as_deref()
        .filter(|old| shown.header.old_oid.as_deref() == Some(old.oid()));
    let found = count_diff(shown, old, query);
    let Some(find) = state
        .streams
        .get_mut(StreamHost::Changes)
        .and_then(|s| s.find.as_mut())
    else {
        return false;
    };
    match usize::try_from(file)
        .ok()
        .and_then(|f| find.found.get_mut(f))
    {
        Some(slot) if slot.as_ref() != Some(&found) => {
            *slot = Some(found);
            true
        }
        _ => false,
    }
}

/// Counts one file again (after Load anyway or Show changes), whole when
/// it was loaded whole.
pub(super) fn recount_file(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    host: StreamHost,
    file: u32,
) {
    let Some(stream) = state.streams.get(host) else {
        return;
    };
    let Some(query) = stream.query.clone() else {
        return;
    };
    let (Some(list), Some(toplevel)) = (stream.list.as_ref(), state.toplevel.clone()) else {
        return;
    };
    let Some(info) = usize::try_from(file).ok().and_then(|f| list.files.get(f)) else {
        return;
    };
    let target = shown_target(config, state, info.target.clone());
    let key = state.key.clone();
    let Some(stream) = state.streams.get_mut(host) else {
        return;
    };
    let full = stream.full.contains(&file);
    let Some(find) = stream.find.as_mut() else {
        return;
    };
    if let Some(slot) = usize::try_from(file)
        .ok()
        .and_then(|f| find.found.get_mut(f))
    {
        *slot = None;
    }
    find.took = None;
    let limit = (!full).then_some(LARGE_DIFF_BYTES);
    find.jobs.push(submit_find(
        scheduler,
        &key,
        &toplevel,
        vec![(file, target)],
        limit,
        &query,
        find.generation,
    ));
}

fn submit_find(
    scheduler: &JobScheduler,
    key: &Path,
    toplevel: &Path,
    files: Vec<(u32, DiffTarget)>,
    limit: Option<usize>,
    query: &FindQuery,
    generation: u64,
) -> JobId {
    let (toplevel, query) = (toplevel.to_path_buf(), query.clone());
    scheduler.submit(JobSpec::read(key, STREAM_FIND_JOB_LABEL, move |ctx| {
        let output = find_chunk(
            ctx.backend(),
            &toplevel,
            &files,
            limit,
            &query,
            ctx.cancel_token(),
        )?;
        Ok(JobOutput::StreamFind(Box::new(StreamFindOutput {
            generation,
            ..output
        })))
    }))
}

/// Counts `query` in `files`' diffs: read with one git process where they
/// share a commit side (each file over `limit` skipped), the ones it cannot
/// place read alone, and their old sides with one `git cat-file --batch`.
fn find_chunk(
    backend: &dyn GitBackend,
    toplevel: &Path,
    files: &[(u32, DiffTarget)],
    limit: Option<usize>,
    query: &FindQuery,
    cancel: &CancelToken,
) -> Result<StreamFindOutput, GitError> {
    let cancelled = || GitError::new(STREAM_FIND_JOB_LABEL, GitErrorKind::Cancelled, "");
    let targets: Vec<DiffTarget> = files.iter().map(|(_, t)| t.clone()).collect();
    let mut processes = 0;
    let read = match limit {
        Some(limit) => {
            let read =
                backend.commit_file_diffs(toplevel, &targets, limit, FIND_CHUNK_CAP, cancel)?;
            if read.iter().any(|r| matches!(r, ChunkDiff::Read(_))) {
                processes += 1;
            }
            read
        }
        None => vec![ChunkDiff::Alone(ALONE_UNMATCHED); targets.len()],
    };
    let mut fallbacks = Vec::new();
    let mut diffs = Vec::with_capacity(files.len());
    for ((file, target), read) in files.iter().zip(read) {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        diffs.push(match read {
            ChunkDiff::Read(diff) => *diff,
            ChunkDiff::Alone(why) => {
                if limit.is_some() {
                    fallbacks.push((*file, why));
                }
                processes += 1;
                backend.diff(toplevel, target, limit, cancel)?
            }
        });
    }
    let mut oids: Vec<String> = diffs
        .iter()
        .filter(|d| d.content == DiffContent::Text && !d.hunks.is_empty())
        .filter_map(|d| d.header.old_oid.clone())
        .filter(|oid| !oid.chars().all(|c| c == '0'))
        .collect();
    oids.sort();
    oids.dedup();
    let blobs = if oids.is_empty() {
        Vec::new()
    } else {
        processes += 1;
        backend.blobs(toplevel, &oids, OLD_FILE_LIMIT, cancel)?
    };
    let olds: HashMap<String, OldFile> = oids
        .into_iter()
        .zip(blobs)
        .filter_map(|(oid, text)| {
            let text = crate::diff::encoding::text_for_diff(text?);
            Some((oid.clone(), OldFile::new(oid, text)))
        })
        .collect();
    let mut found = Vec::with_capacity(files.len());
    for ((file, _), diff) in files.iter().zip(&diffs) {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        found.push((*file, count_file(diff, &olds, query)));
    }
    Ok(StreamFindOutput {
        generation: 0,
        found,
        fallbacks,
        processes,
    })
}

/// `query`'s matches in `diff` (and between its hunks, from its old side
/// in `olds`), with their places on its whole-file strip.
fn count_file(diff: &FileDiff, olds: &HashMap<String, OldFile>, query: &FindQuery) -> FileFound {
    let old = diff.header.old_oid.as_ref().and_then(|oid| olds.get(oid));
    count_diff(diff, old, query)
}

/// [`count_file`] with the diff's old file, when read.
fn count_diff(diff: &FileDiff, old: Option<&OldFile>, query: &FindQuery) -> FileFound {
    let mut found = FileFound {
        count: 0,
        positions: Vec::new(),
        too_large: false,
        capped: false,
    };
    match diff.content {
        DiffContent::TooLarge { .. } => {
            found.too_large = true;
            return found;
        }
        DiffContent::Text => {}
        DiffContent::Binary { .. } | DiffContent::Combined => return found,
    }
    let old = old.filter(|_| !diff.hunks.is_empty());
    let results = FindResults::in_diff(diff, old, false, query);
    found.count = results.len();
    found.capped = results.is_capped();
    if results.is_empty() {
        return found;
    }
    let layout = DiffLayout::build(diff, &Expansion::default(), old);
    let states = DiffStates::default();
    let mini = DiffMinimap::new(diff, &layout, old, &[], false, Syntax::plain(), &states);
    let strip = StripMap::new(&mini, true);
    let rows = FindRows::Diff {
        layout: &layout,
        split: false,
    };
    found.positions = (0..results.len().min(MAX_FILE_POSITIONS))
        .filter_map(|i| results.strip_position(rows, &strip, i))
        .map(|p| (p * POSITION_SCALE) as u32)
        .collect();
    found
}

impl Runtime {
    /// Switches `host`'s All files mode. On, the stream shows the host's
    /// list (History's one-file commit diff goes); off, every stream diff
    /// goes. [`RuntimeEvent::StreamChanged`] follows.
    pub fn set_stream(&mut self, key: &Path, host: StreamHost, on: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if on == state.stream_on(host) {
            return;
        }
        if host == StreamHost::Changes && state.draft_card().is_some() {
            // Its cards go (the UI asks about unsaved edits first).
            if let Some(job) = state.draft.take().and_then(|d| d.job) {
                self.scheduler.cancel(job);
            }
        }
        if on {
            state.streams.on[host.index()] = Some(FileStream::default());
            if host == StreamHost::Commit {
                state.commit_diff = None;
            }
            let list = build_list(state, host);
            if let Some(stream) = state.streams.get_mut(host) {
                stream.attach(list, &self.scheduler);
            }
            start_find(&self.scheduler, &self.config, state, host);
            if host == StreamHost::Changes {
                submit_stats(&self.scheduler, state);
            }
        } else if let Some(mut stream) = state.streams.on[host.index()].take() {
            stream.drop_files(&self.scheduler);
        }
        state.streams.generation[host.index()] += 1;
        self.pending.push(RuntimeEvent::StreamChanged {
            repo: key.to_path_buf(),
            host,
        });
    }

    /// Shows shelf `oid`'s files in the shelf stream (`None`: nothing),
    /// once they are loaded ([`Runtime::load_shelf_files`]).
    pub fn set_stream_shelf(&mut self, key: &Path, oid: Option<&str>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(stream) = state.streams.get_mut(StreamHost::Shelf) else {
            return;
        };
        if stream.shelf.as_deref() == oid {
            return;
        }
        stream.shelf = oid.map(str::to_owned);
        refresh_stream(
            &self.scheduler,
            &self.config,
            state,
            StreamHost::Shelf,
            &mut self.diff_generation,
            &mut self.pending,
        );
    }

    /// The rows the UI shows (with what it reads ahead): their open files
    /// load; loads the previous window started for files out of this one
    /// stop.
    pub fn set_stream_window(&mut self, key: &Path, host: StreamHost, rows: Range<usize>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(stream) = state.streams.get_mut(host) else {
            return;
        };
        stream.window = Some(rows);
        let wanted: HashSet<u32> = state.stream_wanted(host).into_iter().collect();
        if let Some(stream) = state.streams.get_mut(host) {
            for (i, slot) in stream.files.iter_mut().enumerate() {
                let stale = slot.as_ref().is_some_and(|d| d.loading)
                    && u32::try_from(i).is_ok_and(|f| !wanted.contains(&f));
                if stale {
                    if let Some(job) = slot.as_ref().and_then(|d| d.job) {
                        self.scheduler.cancel(job);
                    }
                    *slot = None;
                }
            }
            // Resolvers still reading that the window no longer has.
            let stale: Vec<u32> = stream
                .conflicts
                .iter()
                .filter(|(f, c)| c.loading && c.file.is_none() && !wanted.contains(f))
                .map(|(f, _)| *f)
                .collect();
            for file in stale {
                if let Some(job) = stream.conflicts.remove(&file).and_then(|c| c.job) {
                    self.scheduler.cancel(job);
                }
            }
        }
        pump(
            &self.scheduler,
            &self.config,
            state,
            host,
            &mut self.diff_generation,
        );
        for file in evict(state, host) {
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot: DiffSlot::Stream(host, file),
            });
        }
    }

    /// Sets how many loaded files and bytes the stream keeps before it drops
    /// the farthest (by default [`STREAM_MAX_FILES`] and
    /// [`STREAM_MAX_BYTES`]); for tests and benchmarks.
    pub fn set_stream_budget(&mut self, key: &Path, host: StreamHost, files: usize, bytes: usize) {
        if let Some(stream) = self
            .repos
            .get_mut(key)
            .and_then(|s| s.streams.get_mut(host))
        {
            stream.budget = Some((files, bytes));
        }
    }

    /// Load anyway on file `file`'s card: its diff loads whatever its size
    /// (and Find counts it whole).
    pub fn stream_load_full(&mut self, key: &Path, host: StreamHost, file: u32) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(target) = state.stream_list(host).and_then(|l| {
            l.files
                .get(usize::try_from(file).ok()?)
                .map(|f| f.target.clone())
        }) else {
            return;
        };
        if let Some(stream) = state.streams.get_mut(host) {
            stream.full.insert(file);
        }
        recount_file(&self.scheduler, &self.config, state, host, file);
        self.select_slot(key, DiffSlot::Stream(host, file), Some(target), true);
    }

    /// Collapses or opens file `file`'s card, remembered for what the
    /// stream shows and the path; an opened card in the window loads.
    pub fn set_stream_collapsed(
        &mut self,
        key: &Path,
        host: StreamHost,
        file: usize,
        collapsed: bool,
    ) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(path) = state
            .stream_list(host)
            .and_then(|l| Some((l.identity.clone(), l.files.get(file)?.path.clone())))
        else {
            return;
        };
        state.streams.collapsed[host.index()].insert(path, collapsed);
        pump(
            &self.scheduler,
            &self.config,
            state,
            host,
            &mut self.diff_generation,
        );
        self.pending.push(RuntimeEvent::StreamChanged {
            repo: key.to_path_buf(),
            host,
        });
    }

    /// Collapse all (every card) or Expand all (every card but the files in
    /// a Folded files group). Groups stay as they are.
    pub fn set_stream_all_collapsed(&mut self, key: &Path, host: StreamHost, collapsed: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(list) = state.stream_list(host) else {
            return;
        };
        let identity = list.identity.clone();
        let paths: Vec<PathBuf> = list
            .files
            .iter()
            .enumerate()
            .filter(|(i, _)| collapsed || !list.folded_file(*i))
            .map(|(_, f)| f.path.clone())
            .collect();
        for path in paths {
            state.streams.collapsed[host.index()].insert((identity.clone(), path), collapsed);
        }
        pump(
            &self.scheduler,
            &self.config,
            state,
            host,
            &mut self.diff_generation,
        );
        self.pending.push(RuntimeEvent::StreamChanged {
            repo: key.to_path_buf(),
            host,
        });
    }

    /// Shows file `file` for Find or F7: opens its group (in the file list
    /// too) when closed and opens its card, remembered as a hand toggle.
    pub fn stream_reveal(&mut self, key: &Path, host: StreamHost, file: usize) {
        let group = self.repos.get(key).and_then(|state| {
            let list = state.stream_list(host)?;
            if list.entry_of.get(file).copied().flatten().is_some() {
                return None;
            }
            let group = list.group_of.get(file).copied().flatten()?;
            let name = state.stream_groups(host)?.group(group)?.name.clone();
            Some((host.fold_list()?, name))
        });
        if let Some((list, name)) = group {
            self.set_fold_open(key, list, &name, true);
        }
        self.set_stream_collapsed(key, host, file, false);
    }

    /// Sets what every file of the stream finds (`None` stops finding):
    /// the count over the list's files starts
    /// ([`RuntimeEvent::StreamFindChanged`] as it goes), and the loaded
    /// cards read their old files for the lines between hunks.
    pub fn set_stream_find(&mut self, key: &Path, host: StreamHost, query: Option<FindQuery>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(stream) = state.streams.get_mut(host) else {
            return;
        };
        if stream.query == query {
            return;
        }
        stream.query = query;
        start_find(&self.scheduler, &self.config, state, host);
        let loaded: Vec<u32> = state
            .streams
            .get(host)
            .map(|s| s.loaded_files().collect())
            .unwrap_or_default();
        for file in loaded {
            submit_old_file(&self.scheduler, state, DiffSlot::Stream(host, file));
        }
        self.pending.push(RuntimeEvent::StreamFindChanged {
            repo: key.to_path_buf(),
            host,
        });
    }

    /// The whitespace setting changed (`file` `None`: every stream) or a
    /// card showed its whitespace: the count reads those files again.
    pub(super) fn stream_whitespace_changed(
        &mut self,
        key: &Path,
        file: Option<(StreamHost, u32)>,
    ) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let hosts: Vec<StreamHost> = match file {
            Some((host, _)) => vec![host],
            None => state.streams.hosts().collect(),
        };
        for host in hosts {
            if state.streams.query(host).is_none() {
                continue;
            }
            match file {
                Some((_, file)) => recount_file(&self.scheduler, &self.config, state, host, file),
                None => start_find(&self.scheduler, &self.config, state, host),
            }
            self.pending.push(RuntimeEvent::StreamFindChanged {
                repo: key.to_path_buf(),
                host,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> StreamFile {
        StreamFile::new(
            DiffTarget {
                kind: DiffKind::Commit,
                path: PathBuf::from(path),
                original_path: None,
                commit: None,
                ignore_whitespace: false,
            },
            None,
        )
    }

    #[test]
    fn a_flat_list_orders_its_files() {
        let list = StreamList::flat("s".into(), vec![file("a"), file("b")]);
        assert_eq!(list.entries(), &[ListRow::Item(0), ListRow::Item(1)]);
        assert_eq!(list.order, vec![0, 1]);
        assert_eq!(list.entry_of, vec![Some(0), Some(1)]);
        assert!(!list.folded_file(0));
    }

    #[test]
    fn chunk_groups_keep_one_side_per_group() {
        let side = |oid: &str| {
            Some(CommitSide {
                oid: oid.into(),
                parent: Some("p".into()),
            })
        };
        let mut a = file("a").target;
        a.commit = side("s");
        let mut b = file("b").target;
        b.commit = side("s^2");
        let mut c = file("c").target;
        c.commit = side("s");
        let groups = chunk_groups(vec![(0, a), (1, b), (2, c)]);
        let files: Vec<Vec<u32>> = groups
            .iter()
            .map(|g| g.iter().map(|(f, _)| *f).collect())
            .collect();
        assert_eq!(files, vec![vec![0, 2], vec![1]]);
    }
}
