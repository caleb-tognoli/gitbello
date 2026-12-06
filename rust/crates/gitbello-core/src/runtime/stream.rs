//! History's All files mode: every file of the loaded commit, one after
//! another, each its own diff ([`DiffSlot::Stream`], by its index in
//! [`CommitDetails::files`]), so each card is the same [`DiffState`] one-file
//! mode shows.
//!
//! - **Entries** are the commit file list's rows ([`RepoState::commit_rows`]):
//!   files and Folded files group headers; a closed group's files are left
//!   out until it opens.
//! - **Lazy loads:** the UI says which rows it shows ([`Runtime::set_stream_window`]);
//!   the open files there load, nearest the top first, at most
//!   [`STREAM_MAX_LOADING`] at a time. A new window cancels the loads the old
//!   one started that it no longer has.
//! - **Eviction:** past [`STREAM_MAX_FILES`] loaded files or
//!   [`STREAM_MAX_BYTES`], the loaded files farthest from the window are
//!   dropped (never one in it).
//! - **Collapse:** kept by commit and path for the session; files in a Folded
//!   files group start collapsed. A collapsed file does not load.
//! - **Find** counts every file of the commit, closed groups included, in
//!   background chunks of [`FIND_CHUNK_FILES`] files read with one
//!   `git diff-tree` each; files over the size limit are skipped until Load
//!   anyway. Stepping places matches in the loaded cards.
//! - **F7** steps through each file's change blocks, then stops on every
//!   file of the commit (one without changed lines is one stop).

use super::*;
use crate::backend::{ChunkDiff, ALONE_UNMATCHED};
use crate::diff::find::{FindQuery, FindResults, FindRows};
use crate::diff::minimap::{overview, DiffMinimap, MinimapSource, StripMap};
use crate::folded::{FoldList, ListRow};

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
/// Files a Find count job reads with one `git diff-tree`.
pub const FIND_CHUNK_FILES: usize = 25;
/// Bytes of one chunk's output past which its files are read alone.
const FIND_CHUNK_CAP: usize = 64 * 1024 * 1024;
/// Match positions kept per file for the strip.
const MAX_FILE_POSITIONS: usize = 4096;
/// A position on a file's strip, in millionths.
const POSITION_SCALE: f64 = 1_000_000.0;

/// The loaded commit's files in All files mode.
#[derive(Debug, Default)]
pub struct CommitStream {
    /// The commit the files are of; `None` while the next one loads.
    oid: Option<String>,
    /// Each file's diff, by its index in the commit's files.
    files: Vec<Option<DiffState>>,
    /// Files loaded with Load anyway: they load whole again.
    full: HashSet<u32>,
    /// The rows the UI shows.
    window: Option<Range<usize>>,
    find: Option<StreamFind>,
    find_generation: u64,
    /// Files and bytes kept before evicting, when not the defaults.
    budget: Option<(usize, usize)>,
}

impl CommitStream {
    /// Where file `file`'s diff is kept.
    pub(super) fn file_slot(&mut self, file: u32) -> Option<&mut Option<DiffState>> {
        self.files.get_mut(usize::try_from(file).ok()?)
    }

    /// File `file`'s diff, once its load started.
    pub(super) fn file(&self, file: u32) -> Option<&DiffState> {
        self.files.get(usize::try_from(file).ok()?)?.as_ref()
    }

    /// The files with a diff kept (loading or loaded).
    pub(super) fn loaded_files(&self) -> impl Iterator<Item = u32> + '_ {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, d)| d.is_some())
            .filter_map(|(i, _)| u32::try_from(i).ok())
    }

    /// Shows `commit`'s files, none loaded.
    fn attach(&mut self, commit: &CommitDetails, scheduler: &JobScheduler) {
        self.drop_files(scheduler);
        self.oid = Some(commit.oid.clone());
        self.files = vec![None; commit.files.len()];
    }

    /// Drops every file and the Find count, cancelling their jobs.
    fn drop_files(&mut self, scheduler: &JobScheduler) {
        for diff in self.files.iter().flatten() {
            if let Some(job) = diff.job.filter(|_| diff.loading) {
                scheduler.cancel(job);
            }
        }
        self.cancel_find(scheduler);
        self.oid = None;
        self.files.clear();
        self.full.clear();
        self.window = None;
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
    /// A file, by its index in the commit's files.
    File {
        file: usize,
        collapsed: bool,
        /// In a Folded files group.
        folded: bool,
    },
    /// A Folded files group's header, by its index in the rows' groups.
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

impl RepoState {
    /// Whether History shows All files mode.
    pub fn stream_on(&self) -> bool {
        self.stream.is_some()
    }

    /// Bumped whenever the stream's files are dropped: a card address made
    /// before names nothing now.
    pub fn stream_generation(&self) -> u64 {
        self.stream_generation
    }

    /// The commit the stream shows, once loaded.
    fn stream_commit(&self) -> Option<&CommitDetails> {
        let oid = self.stream.as_ref()?.oid.as_deref()?;
        self.commit.as_ref().filter(|c| c.oid == oid)
    }

    /// Rows of the stream: the commit file list's.
    pub fn stream_entry_count(&self) -> usize {
        match self.stream_commit() {
            Some(_) => self.commit_rows.len(),
            None => 0,
        }
    }

    pub fn stream_entry(&self, row: usize) -> Option<StreamEntry> {
        self.stream_commit()?;
        Some(match self.commit_rows.row(row)? {
            ListRow::Item(file) => StreamEntry::File {
                file,
                collapsed: self.stream_collapsed(file),
                folded: self.commit_rows.group_of_item(file).is_some(),
            },
            ListRow::Group(group) => StreamEntry::Group(group),
        })
    }

    /// The row of file `file` (none while its group is closed).
    pub fn stream_entry_of_file(&self, file: usize) -> Option<usize> {
        self.stream_commit()?;
        self.commit_rows.row_of_item(file)
    }

    /// Whether file `file`'s card is collapsed: as the user left it in this
    /// commit, else collapsed only in a Folded files group.
    pub fn stream_collapsed(&self, file: usize) -> bool {
        let Some(commit) = self.stream_commit() else {
            return false;
        };
        let Some(path) = commit.files.get(file).map(|f| &f.path) else {
            return false;
        };
        self.stream_collapsed
            .get(&(commit.oid.clone(), path.clone()))
            .copied()
            .unwrap_or_else(|| self.commit_rows.group_of_item(file).is_some())
    }

    /// The commit's files in the order Find and F7 step through them: the
    /// list's, a closed group's files where its header is.
    pub fn stream_order(&self) -> Vec<usize> {
        if self.stream_commit().is_none() {
            return Vec::new();
        }
        let mut order = Vec::with_capacity(self.commit_rows.len());
        for row in self.commit_rows.rows() {
            match *row {
                ListRow::Item(file) => order.push(file),
                ListRow::Group(g) => {
                    if let Some(group) = self.commit_rows.group(g).filter(|g| !g.open) {
                        order.extend(&group.items);
                    }
                }
            }
        }
        order
    }

    /// Files with a diff kept, and about how many bytes they hold.
    pub fn stream_kept(&self) -> (usize, usize) {
        let Some(stream) = &self.stream else {
            return (0, 0);
        };
        stream
            .files
            .iter()
            .flatten()
            .fold((0, 0), |(n, b), d| (n + 1, b + d.approx_bytes()))
    }

    /// Stream files whose diff is loading.
    pub fn stream_loading(&self) -> usize {
        self.stream.as_ref().map_or(0, |s| {
            s.files.iter().flatten().filter(|d| d.loading).count()
        })
    }

    /// The Find count's progress (none without a query).
    pub fn stream_find_info(&self) -> Option<StreamFindInfo> {
        let find = self.stream.as_ref()?.find.as_ref()?;
        let counted = find.found.iter().flatten();
        Some(StreamFindInfo {
            total: counted.clone().map(|f| f.count).sum(),
            files: find.found.len(),
            counted: counted.clone().count(),
            done: find.jobs.is_empty(),
            capped: counted.clone().any(|f| f.capped),
            too_large: counted.filter(|f| f.too_large).count(),
            fallbacks: find.fallbacks.clone(),
            processes: find.processes,
            took: find.took,
        })
    }

    /// File `file`'s matches as counted (none until counted).
    pub fn stream_file_found(&self, file: usize) -> Option<&FileFound> {
        self.stream
            .as_ref()?
            .find
            .as_ref()?
            .found
            .get(file)?
            .as_ref()
    }

    /// The loaded diff of file `file`, when it is one to place rows in.
    fn stream_loaded(&self, file: usize) -> Option<&DiffState> {
        self.diff_in(DiffSlot::Stream(u32::try_from(file).ok()?))
            .filter(|d| d.diff.is_some() && !d.loading)
    }

    /// Matches in file `file`: as counted, else in its loaded diff.
    fn stream_file_count(&self, file: usize, split: bool) -> usize {
        if let Some(found) = self.stream_file_found(file) {
            return found.count;
        }
        self.stream_live_count(file, split).unwrap_or(0)
    }

    fn stream_live_count(&self, file: usize, split: bool) -> Option<usize> {
        self.stream_loaded(file)?;
        let slot = FindSlot::Diff(DiffSlot::Stream(u32::try_from(file).ok()?));
        self.with_found(slot, split, |found, _| found.len())
    }

    /// The next Find match from `from` in file `file` (`side` and `column`
    /// as [`FindResults::nearest`] takes them), or the first (last) of the
    /// next file with one, wrapping around the commit.
    pub fn stream_find_step(
        &self,
        file: usize,
        from: StreamFrom,
        side: u8,
        column: Option<u32>,
        split: bool,
        forward: bool,
    ) -> Option<StreamFindStep> {
        self.finds.stream.as_ref()?;
        let order = self.stream_order();
        let pos = order.iter().position(|&f| f == file)?;
        let within = |row: Option<usize>| {
            self.stream_loaded(file)?;
            let slot = FindSlot::Diff(DiffSlot::Stream(u32::try_from(file).ok()?));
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
        if from == StreamFrom::Arrive && self.stream_loaded(file).is_none() {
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
            if self.stream_file_count(next, split) == 0 {
                continue;
            }
            let index = self
                .stream_live_count(next, split)
                .filter(|&n| n > 0)
                .map(|n| if forward { 0 } else { n - 1 });
            return Some(StreamFindStep { file: next, index });
        }
        None
    }

    /// Match `index` of file `file` counted across the commit (from 0).
    pub fn stream_find_ordinal(&self, file: usize, index: usize, split: bool) -> Option<usize> {
        self.finds.stream.as_ref()?;
        let order = self.stream_order();
        let pos = order.iter().position(|&f| f == file)?;
        let before: usize = order[..pos]
            .iter()
            .map(|&f| self.stream_file_count(f, split))
            .sum();
        Some(before + index)
    }

    /// The next F7 stop from `from` in file `file`: its next change block,
    /// else the next file (its first change, or its top when it has none),
    /// wrapping around the commit.
    pub fn stream_change_step(
        &self,
        file: usize,
        from: StreamFrom,
        split: bool,
        forward: bool,
    ) -> Option<StreamChange> {
        let order = self.stream_order();
        let pos = order.iter().position(|&f| f == file)?;
        let blocks = |file: usize| -> Option<Vec<usize>> {
            let state = self.stream_loaded(file)?;
            let diff = state.diff()?;
            let mini = DiffMinimap::new(
                diff,
                state.layout(),
                state.old_file(),
                &[],
                split,
                state.syntax(),
                state.line_states(),
            );
            Some(change_blocks(&mini))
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
                let to = blocks(file).map_or(ChangeStop::Load, |b| edge(&b));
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
            None if self.stream_settled(next) => ChangeStop::Top,
            None => ChangeStop::Load,
        };
        Some(StreamChange { file: next, to })
    }

    /// File `file` finished loading (with or without a diff).
    fn stream_settled(&self, file: usize) -> bool {
        u32::try_from(file)
            .ok()
            .and_then(|f| self.diff_in(DiffSlot::Stream(f)))
            .is_some_and(|d| !d.loading)
    }

    /// The marks of the stream's loaded open files in `buckets` slices of a
    /// strip over the whole stream, each row taking `heights[row]` of it
    /// (the UI's card heights); see [`overview`].
    pub fn stream_overview(
        &self,
        heights: &[f64],
        split: bool,
        buckets: usize,
        whole_file: bool,
    ) -> Vec<u8> {
        let mut out = vec![0; buckets];
        for band in self.stream_bands(heights, buckets) {
            let (file, from, to) = (band.file, band.from, band.to);
            if band.collapsed {
                continue;
            }
            let Some(state) = self.stream_loaded(file) else {
                continue;
            };
            let Some(diff) = state.diff() else {
                continue;
            };
            let mini = DiffMinimap::new(
                diff,
                state.layout(),
                state.old_file(),
                &[],
                split,
                state.syntax(),
                state.line_states(),
            );
            for (bucket, flags) in
                out[from..to]
                    .iter_mut()
                    .zip(overview(&mini, to - from, whole_file))
            {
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
        heights: &[f64],
        buckets: usize,
        cards: Option<CardRows>,
    ) -> Vec<u8> {
        let mut out = vec![0; buckets];
        for band in self.stream_bands(heights, buckets) {
            let Some(found) = self.stream_file_found(band.file) else {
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
                if self.stream_card_find_marks(band.file, &cards, band.height, |y| {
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
        file: usize,
        cards: &CardRows,
        height: f64,
        mut mark: impl FnMut(f64),
    ) -> bool {
        if self.stream_loaded(file).is_none() {
            return false;
        }
        let Ok(slot) = u32::try_from(file) else {
            return false;
        };
        let slot = FindSlot::Diff(DiffSlot::Stream(slot));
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
    fn stream_bands(&self, heights: &[f64], buckets: usize) -> Vec<StreamBand> {
        let total: f64 = heights
            .iter()
            .filter(|h| h.is_finite())
            .map(|h| h.max(0.0))
            .sum();
        let mut bands = Vec::new();
        if total <= 0.0 || buckets == 0 || self.stream_commit().is_none() {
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
            if let Some(ListRow::Item(file)) = self.commit_rows.row(row) {
                bands.push(StreamBand {
                    file,
                    from,
                    to,
                    height,
                    collapsed: self.stream_collapsed(file),
                });
            }
        }
        bands
    }

    /// The open files in the window, its top first.
    fn stream_wanted(&self) -> Vec<u32> {
        let Some(window) = self.stream.as_ref().and_then(|s| s.window.clone()) else {
            return Vec::new();
        };
        if self.stream_commit().is_none() {
            return Vec::new();
        }
        let end = window.end.min(self.commit_rows.len());
        (window.start..end)
            .filter_map(|row| match self.commit_rows.row(row)? {
                ListRow::Item(file) if !self.stream_collapsed(file) => u32::try_from(file).ok(),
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
fn pump(scheduler: &JobScheduler, config: &Config, state: &mut RepoState, generation: &mut u64) {
    let wanted = state.stream_wanted();
    let Some(commit) = state.stream_commit() else {
        return;
    };
    let Some(stream) = &state.stream else {
        return;
    };
    let mut loading = stream.files.iter().flatten().filter(|d| d.loading).count();
    let mut starts = Vec::new();
    for file in wanted {
        if loading >= STREAM_MAX_LOADING {
            break;
        }
        if stream.file(file).is_some() {
            continue;
        }
        let Some(info) = usize::try_from(file).ok().and_then(|f| commit.files.get(f)) else {
            continue;
        };
        starts.push((
            file,
            commit_file_target(commit, info),
            stream.full.contains(&file),
        ));
        loading += 1;
    }
    for (file, target, full) in starts {
        let target = shown_target(config, state, target);
        let Some(slot) = state.slot_mut(DiffSlot::Stream(file)) else {
            continue;
        };
        *slot = Some(DiffState::new(target, full));
        *generation += 1;
        submit_diff(scheduler, state, DiffSlot::Stream(file), *generation);
    }
}

/// Drops the loaded files farthest from the window while the stream keeps
/// more than its budget; returns them.
fn evict(state: &mut RepoState) -> Vec<u32> {
    let (max_files, max_bytes) = state
        .stream
        .as_ref()
        .and_then(|s| s.budget)
        .unwrap_or((STREAM_MAX_FILES, STREAM_MAX_BYTES));
    let (count, bytes) = state.stream_kept();
    if count <= max_files && bytes <= max_bytes {
        return Vec::new();
    }
    let wanted: HashSet<u32> = state.stream_wanted().into_iter().collect();
    let rows: HashMap<usize, usize> = state
        .commit_rows
        .rows()
        .iter()
        .enumerate()
        .filter_map(|(row, r)| match *r {
            ListRow::Item(file) => Some((file, row)),
            ListRow::Group(_) => None,
        })
        .collect();
    let Some(stream) = state.stream.as_mut() else {
        return Vec::new();
    };
    let window = stream.window.clone().unwrap_or(0..0);
    let distance = |file: usize| match rows.get(&file) {
        Some(&row) if row < window.start => window.start - row,
        Some(&row) if row >= window.end => row + 1 - window.end,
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
            Some((distance(i), file, d.approx_bytes()))
        })
        .collect();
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
    let Some(file) = state.stream.as_ref().and_then(|s| {
        s.files
            .iter()
            .position(|d| d.as_ref().is_some_and(|d| d.job == Some(job)))
    }) else {
        return;
    };
    let Ok(file) = u32::try_from(file) else {
        return;
    };
    let slot = DiffSlot::Stream(file);
    let landed = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
    apply_diff(state, slot, kind, repo, out);
    submit_image_reread(scheduler, state, slot);
    submit_markdown_images(scheduler, state, slot);
    submit_diff_states(scheduler, state, slot);
    submit_old_file(scheduler, state, slot);
    if landed {
        pump(scheduler, config, state, generation);
        for file in evict(state) {
            out.push(RuntimeEvent::DiffChanged {
                repo: repo.to_path_buf(),
                slot: DiffSlot::Stream(file),
            });
        }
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
    let Some(find) = state.stream.as_mut().and_then(|s| s.find.as_mut()) else {
        return;
    };
    let Some(at) = find.jobs.iter().position(|&j| j == job) else {
        return;
    };
    find.jobs.remove(at);
    if let Some(output) = output.filter(|o| o.generation == find.generation) {
        for (file, found) in output.found {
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
    out.push(RuntimeEvent::StreamFindChanged {
        repo: repo.to_path_buf(),
    });
}

/// The stream's commit is being replaced: its files go.
pub(super) fn stream_commit_requested(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    pending: &mut Vec<RuntimeEvent>,
) {
    let Some(stream) = state.stream.as_mut() else {
        return;
    };
    stream.drop_files(scheduler);
    state.stream_generation += 1;
    pending.push(RuntimeEvent::StreamChanged {
        repo: state.key.clone(),
    });
}

/// The commit loaded: the stream shows its files (none loaded yet) and
/// counts the query on them.
pub(super) fn stream_commit_loaded(
    scheduler: &JobScheduler,
    config: &Config,
    state: &mut RepoState,
    out: &mut Vec<RuntimeEvent>,
) {
    let (Some(stream), Some(commit)) = (state.stream.as_mut(), state.commit.as_ref()) else {
        return;
    };
    stream.attach(commit, scheduler);
    state.stream_generation += 1;
    start_find(scheduler, config, state);
    out.push(RuntimeEvent::StreamChanged {
        repo: state.key.clone(),
    });
}

/// The rows changed (a group opened or closed, the groups' rules): the
/// UI lays the stream out again.
pub(super) fn stream_rows_changed(state: &RepoState, pending: &mut Vec<RuntimeEvent>) {
    if state.stream.is_some() {
        pending.push(RuntimeEvent::StreamChanged {
            repo: state.key.clone(),
        });
    }
}

/// Starts the Find count of the stream's query over every file of its
/// commit (none without a query).
fn start_find(scheduler: &JobScheduler, config: &Config, state: &mut RepoState) {
    let order = state.stream_order();
    let query = state.finds.stream.clone();
    let targets: Vec<(u32, DiffTarget, bool)> = match state.stream_commit() {
        Some(commit) => order
            .iter()
            .filter_map(|&f| {
                let info = commit.files.get(f)?;
                let file = u32::try_from(f).ok()?;
                let full = state.stream.as_ref()?.full.contains(&file);
                Some((file, commit_file_target(commit, info), full))
            })
            .collect(),
        None => Vec::new(),
    };
    let targets: Vec<(u32, DiffTarget, bool)> = targets
        .into_iter()
        .map(|(f, t, full)| (f, shown_target(config, state, t), full))
        .collect();
    let files = state.stream_commit().map_or(0, |c| c.files.len());
    let key = state.key.clone();
    let toplevel = state.toplevel.clone();
    let Some(stream) = state.stream.as_mut() else {
        return;
    };
    stream.cancel_find(scheduler);
    let (Some(query), Some(toplevel)) = (query, toplevel) else {
        return;
    };
    if stream.oid.is_none() {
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
    // Whole files read alone; the rest in chunks of one whitespace setting.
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
    let (hidden, shown): (Vec<_>, Vec<_>) = limited
        .into_iter()
        .map(|(f, t, _)| (f, t))
        .partition(|(_, t)| t.ignore_whitespace);
    for group in [shown, hidden] {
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
    if find.jobs.is_empty() {
        find.took = Some(Duration::ZERO);
    }
    stream.find = Some(find);
}

/// Counts one file again (after Load anyway or Show changes), whole when
/// it was loaded whole.
fn recount_file(scheduler: &JobScheduler, config: &Config, state: &mut RepoState, file: u32) {
    let Some(query) = state.finds.stream.clone() else {
        return;
    };
    let (Some(commit), Some(toplevel)) = (state.stream_commit(), state.toplevel.clone()) else {
        return;
    };
    let Some(info) = usize::try_from(file).ok().and_then(|f| commit.files.get(f)) else {
        return;
    };
    let target = shown_target(config, state, commit_file_target(commit, info));
    let key = state.key.clone();
    let Some(stream) = state.stream.as_mut() else {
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

/// Counts `query` in `files`' diffs: read with one `git diff-tree` (each
/// file over `limit` skipped), the ones it cannot place read alone, and
/// their old sides with one `git cat-file --batch`.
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
            processes += 1;
            backend.commit_file_diffs(toplevel, &targets, limit, FIND_CHUNK_CAP, cancel)?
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
    let old = if diff.hunks.is_empty() {
        None
    } else {
        diff.header.old_oid.as_ref().and_then(|oid| olds.get(oid))
    };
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
    /// Switches History's All files mode. On, the stream shows the loaded
    /// commit's files (and the one-file commit diff goes); off, every
    /// stream diff goes. [`RuntimeEvent::StreamChanged`] follows.
    pub fn set_stream(&mut self, key: &Path, on: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if on == state.stream.is_some() {
            return;
        }
        if on {
            state.stream = Some(CommitStream::default());
            state.commit_diff = None;
            let current = state.commit.as_ref().filter(|c| {
                state
                    .commit_requested
                    .as_deref()
                    .is_none_or(|r| c.oid.starts_with(r))
            });
            if let (Some(commit), Some(stream)) = (current, state.stream.as_mut()) {
                stream.attach(commit, &self.scheduler);
            }
            start_find(&self.scheduler, &self.config, state);
        } else if let Some(mut stream) = state.stream.take() {
            stream.drop_files(&self.scheduler);
            state.finds.stream = None;
        }
        state.stream_generation += 1;
        self.pending.push(RuntimeEvent::StreamChanged {
            repo: key.to_path_buf(),
        });
    }

    /// The rows the UI shows (with what it reads ahead): their open files
    /// load; loads the previous window started for files out of this one
    /// stop.
    pub fn set_stream_window(&mut self, key: &Path, rows: Range<usize>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(stream) = state.stream.as_mut() else {
            return;
        };
        stream.window = Some(rows);
        let wanted: HashSet<u32> = state.stream_wanted().into_iter().collect();
        if let Some(stream) = state.stream.as_mut() {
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
        }
        pump(
            &self.scheduler,
            &self.config,
            state,
            &mut self.diff_generation,
        );
        for file in evict(state) {
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot: DiffSlot::Stream(file),
            });
        }
    }

    /// Sets how many loaded files and bytes the stream keeps before it drops
    /// the farthest (by default [`STREAM_MAX_FILES`] and
    /// [`STREAM_MAX_BYTES`]); for tests and benchmarks.
    pub fn set_stream_budget(&mut self, key: &Path, files: usize, bytes: usize) {
        if let Some(stream) = self.repos.get_mut(key).and_then(|s| s.stream.as_mut()) {
            stream.budget = Some((files, bytes));
        }
    }

    /// Load anyway on file `file`'s card: its diff loads whatever its size
    /// (and Find counts it whole).
    pub fn stream_load_full(&mut self, key: &Path, file: u32) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(target) = state.stream_commit().and_then(|c| {
            let info = c.files.get(usize::try_from(file).ok()?)?;
            Some(commit_file_target(c, info))
        }) else {
            return;
        };
        if let Some(stream) = state.stream.as_mut() {
            stream.full.insert(file);
        }
        recount_file(&self.scheduler, &self.config, state, file);
        self.select_slot(key, DiffSlot::Stream(file), Some(target), true);
    }

    /// Collapses or opens file `file`'s card, remembered for this commit
    /// and path; an opened card in the window loads.
    pub fn set_stream_collapsed(&mut self, key: &Path, file: usize, collapsed: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(path) = state
            .stream_commit()
            .and_then(|c| Some((c.oid.clone(), c.files.get(file)?.path.clone())))
        else {
            return;
        };
        state.stream_collapsed.insert(path, collapsed);
        pump(
            &self.scheduler,
            &self.config,
            state,
            &mut self.diff_generation,
        );
        self.pending.push(RuntimeEvent::StreamChanged {
            repo: key.to_path_buf(),
        });
    }

    /// Collapse all (every card) or Expand all (every card but the files in
    /// a Folded files group). Groups stay as they are.
    pub fn set_stream_all_collapsed(&mut self, key: &Path, collapsed: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(commit) = state.stream_commit() else {
            return;
        };
        let oid = commit.oid.clone();
        let paths: Vec<PathBuf> = commit
            .files
            .iter()
            .enumerate()
            .filter(|(i, _)| collapsed || state.commit_rows.group_of_item(*i).is_none())
            .map(|(_, f)| f.path.clone())
            .collect();
        for path in paths {
            state
                .stream_collapsed
                .insert((oid.clone(), path), collapsed);
        }
        pump(
            &self.scheduler,
            &self.config,
            state,
            &mut self.diff_generation,
        );
        self.pending.push(RuntimeEvent::StreamChanged {
            repo: key.to_path_buf(),
        });
    }

    /// Shows file `file` for Find or F7: opens its group (in the file list
    /// too) when closed and opens its card, remembered as a hand toggle.
    pub fn stream_reveal(&mut self, key: &Path, file: usize) {
        let group = self.repos.get(key).and_then(|state| {
            state.stream_commit()?;
            if state.commit_rows.row_of_item(file).is_some() {
                return None;
            }
            state
                .commit_rows
                .group_of_item(file)
                .map(|g| g.name.clone())
        });
        if let Some(name) = group {
            self.set_fold_open(key, FoldList::Commit, &name, true);
        }
        self.set_stream_collapsed(key, file, false);
    }

    /// Sets what every file of the stream finds (`None` stops finding):
    /// the count over the commit's files starts
    /// ([`RuntimeEvent::StreamFindChanged`] as it goes), and the loaded
    /// cards read their old files for the lines between hunks.
    pub fn set_stream_find(&mut self, key: &Path, query: Option<FindQuery>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if state.stream.is_none() || state.finds.stream == query {
            return;
        }
        state.finds.stream = query;
        start_find(&self.scheduler, &self.config, state);
        let loaded: Vec<u32> = state
            .stream
            .as_ref()
            .map(|s| s.loaded_files().collect())
            .unwrap_or_default();
        for file in loaded {
            submit_old_file(&self.scheduler, state, DiffSlot::Stream(file));
        }
        self.pending.push(RuntimeEvent::StreamFindChanged {
            repo: key.to_path_buf(),
        });
    }

    /// The whitespace setting changed or a card showed its whitespace: the
    /// count reads those files again.
    pub(super) fn stream_whitespace_changed(&mut self, key: &Path, file: Option<u32>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if state.finds.stream.is_none() {
            return;
        }
        match file {
            Some(file) => recount_file(&self.scheduler, &self.config, state, file),
            None => start_find(&self.scheduler, &self.config, state),
        }
        self.pending.push(RuntimeEvent::StreamFindChanged {
            repo: key.to_path_buf(),
        });
    }
}
