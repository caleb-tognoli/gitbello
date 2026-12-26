//! Search in repo: a worktree's search ([`Runtime::search_repo`]), its
//! results as rows (a row per file, then its matching lines and the context
//! lines around them unless the file is folded), the selection (a matching
//! line, or the header of a file whose name matches) and the preview of its
//! file.
//!
//! A search of the working copy runs again after every status refresh (an
//! edit, a checkout): the new results load behind the ones shown and
//! replace them once done, keeping the selected line (the nearest one of the
//! same file). A branch's or tag's runs again the same way when it moves, and
//! when it is deleted the working copy is searched instead; a commit's never
//! runs again.
//!
//! The preview of a working-copy file takes typing through the worktree's
//! draft ([`DiffSlot::Search`]): its lines are read from the draft, and its
//! file's results are found again in the draft's text after each edit (kept
//! listed with none left). While the draft has unsaved edits the preview
//! stays on its file, whatever the search finds.

use std::collections::{HashMap, HashSet};
use std::sync::RwLockReadGuard;

use super::*;
use crate::changes::{change_code, is_conflicted};
use crate::diff::minimap::StripMap;
use crate::draft::Draft;
use crate::files_view::version::Version;
use crate::search::{
    PreviewLoad, PreviewLoader, PreviewText, ResultLine, SearchLoad, SearchLoader, SearchQuery,
    SearchResults, SearchStop,
};
use crate::search_files::{file_records, query_matcher, Replacer};

pub use crate::search::{SEARCH_JOB_LABEL as REPO_SEARCH_JOB_LABEL, SEARCH_PREVIEW_JOB_LABEL};

/// A row of the results list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchRow {
    /// The header of file `index` ([`SearchResults::file`]).
    File(usize),
    /// Matching line `index` ([`SearchResults::line`]).
    Line(usize),
    /// Context line `index` ([`SearchResults::context_line`]).
    Context(usize),
}

/// How a file of a working copy's search stands in the status: its code
/// (as [`change_code`]: `M`, `A`, `?`, `R`…) and, for a rename that is not
/// committed yet, the name it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchFileChange {
    pub code: &'static str,
    pub original_path: Option<PathBuf>,
}

/// The file shown beside the results.
#[derive(Debug)]
pub struct SearchPreview {
    rev: Option<String>,
    path: PathBuf,
    loader: PreviewLoader,
    /// The same file read again (the working copy changed, or the ref
    /// searched moved), with the commit it is read from; it replaces `loader`
    /// once read, so the text shown never blanks.
    next: Option<(Option<String>, PreviewLoader)>,
    reported: u64,
    /// The find bar's matches, cleared when the text shown changes.
    found: FoundCache,
}

impl SearchPreview {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The commit the file will be read from once `next` lands.
    fn coming_rev(&self) -> Option<&str> {
        match &self.next {
            Some((rev, _)) => rev.as_deref(),
            None => self.rev(),
        }
    }

    /// The commit the file is read from; `None` for the working copy.
    pub fn rev(&self) -> Option<&str> {
        self.rev.as_deref()
    }

    pub fn load(&self) -> PreviewLoad {
        self.loader.state()
    }

    /// The text. Keep the guard short-lived.
    pub fn text(&self) -> RwLockReadGuard<'_, PreviewText> {
        self.loader.text()
    }

    pub(super) fn found(&self) -> &FoundCache {
        &self.found
    }

    /// Tells apart the texts [`Self::found`] is kept for between clears: the
    /// file as read (still coming in), and the draft's.
    pub(super) fn found_stamp(&self, draft: Option<&Draft>) -> u64 {
        self.loader.version() * 2 + u64::from(draft.is_some())
    }

    /// How many lines show: `draft`'s while the file is typed in. An empty
    /// file that can be typed in has line 1.
    fn line_count(&self, draft: Option<&Draft>, editable: bool) -> usize {
        let lines = draft.map_or_else(|| self.text().line_count(), Draft::line_count);
        let empty = editable && self.load() == PreviewLoad::Text;
        lines.max(usize::from(empty))
    }
}

/// A worktree's search and what is selected in it.
#[derive(Debug, Default)]
pub struct RepoSearch {
    /// The version searched. Its commit is the one `asked` reads.
    version: Version,
    /// The search as asked for last: `query`, but for the commit read while
    /// `next` still loads the one the version is at now.
    asked: SearchQuery,
    /// The search the results shown are of.
    query: SearchQuery,
    /// The search shown; `None` for an empty query.
    loader: Option<SearchLoader>,
    /// A run of `asked` behind `loader`; it replaces it once done.
    next: Option<SearchLoader>,
    /// Bumped when `next` replaces `loader`.
    swaps: u64,
    /// `(swaps, loader version, reloading, folds)` when last reported.
    reported: (u64, u64, bool, u64),
    /// Files whose lines are hidden, by path (kept across runs).
    folded: HashSet<PathBuf>,
    /// Bumped when `folded` changes.
    folds: u64,
    rows: Vec<SearchRow>,
    /// Per row: a line that does not follow the row before it in its file
    /// (with context lines, a gap between their groups).
    gaps: Vec<bool>,
    /// `(swaps, loader version, folds)` when `rows` was built.
    rows_stamp: Option<(u64, u64, u64)>,
    /// The selection: its file and line number, 0 for the file's name.
    selected: Option<(PathBuf, u32)>,
    /// The search made the selection, not the user: while it loads, the
    /// selection moves to the first result as files are listed above it.
    follows_first: bool,
    /// The line to select once the results list it (a search restored at
    /// launch): its file and number. The nearest line of that file is taken;
    /// without the file, the first line once the results are read.
    wanted: Option<(PathBuf, u32)>,
    preview: Option<SearchPreview>,
    /// The replacement typed while the replace row is open.
    replace: Option<String>,
    /// What each match becomes under `replace` (a working copy's search
    /// whose pattern compiles).
    replacer: Option<Replacer>,
    /// `swaps` when the drafts' files last went into the results shown.
    edited_in: Option<u64>,
    /// The files whose lines in the results shown are their drafts'.
    edited: HashSet<PathBuf>,
    /// The files that were in `edited` before the same search ran again:
    /// listed on while they have unsaved edits, whatever it finds on disk.
    kept: HashSet<PathBuf>,
}

impl RepoSearch {
    /// It reads ignored files, whose changes no status shows.
    pub(super) fn searches_ignored(&self) -> bool {
        self.query.ignored
    }

    /// What the matches become while the replace row is open: `None` when
    /// it is closed, or for a commit's search.
    pub fn replacer(&self) -> Option<&Replacer> {
        self.replacer.as_ref()
    }

    fn refresh_replacer(&mut self) {
        self.replacer = match (&self.replace, &self.query.rev) {
            (Some(template), None) => Replacer::new(&self.query, template).ok(),
            _ => None,
        };
    }

    /// The version searched: the working copy, a branch or tag followed as it
    /// moves, or a commit. The results shown may still be of the version
    /// before ([`Self::query`]).
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// The search the results shown are of.
    pub fn query(&self) -> &SearchQuery {
        &self.query
    }

    /// The results and the preview shown are the working copy's, so typing
    /// and replacing may write its files. After a deleted ref gave way to the
    /// working copy they still are of its last commit for a moment.
    pub fn shows_working_copy(&self) -> bool {
        self.query.rev.is_none() && self.preview.as_ref().is_none_or(|p| p.rev.is_none())
    }

    /// The results shown, while there is a query. Keep the guard
    /// short-lived.
    pub fn results(&self) -> Option<RwLockReadGuard<'_, SearchResults>> {
        self.loader.as_ref().map(SearchLoader::results)
    }

    /// Where the search shown stands; `None` without a query.
    pub fn load(&self) -> Option<SearchLoad> {
        self.loader.as_ref().map(SearchLoader::state)
    }

    /// A run of the same search is under way behind the results shown.
    pub fn is_reloading(&self) -> bool {
        self.next.is_some()
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Rows `start..start + count`.
    pub fn rows(&self, start: usize, count: usize) -> &[SearchRow] {
        let end = start.saturating_add(count).min(self.rows.len());
        self.rows.get(start.min(end)..end).unwrap_or_default()
    }

    /// Whether row `row` starts a group of lines apart from the row above
    /// (context lines on, the same file, not the next line).
    pub fn gap_before(&self, row: usize) -> bool {
        self.gaps.get(row).copied().unwrap_or(false)
    }

    pub fn is_folded(&self, path: &Path) -> bool {
        self.folded.contains(path)
    }

    /// The selected line's index among the results.
    pub fn selected_line(&self) -> Option<usize> {
        let (path, number) = self.selected.as_ref()?;
        let results = self.results()?;
        let file = results.file_index(path)?;
        let range = results.file(file)?.lines.clone();
        range
            .into_iter()
            .find(|&at| results.lines()[at].number == *number)
    }

    /// The file whose name is selected (its header), by index.
    pub fn selected_name(&self) -> Option<usize> {
        let (path, number) = self.selected.as_ref()?;
        if *number != 0 {
            return None;
        }
        let results = self.results()?;
        let file = results.file_index(path)?;
        results.file(file)?.named.then_some(file)
    }

    /// The row selected: a matching line's, or a file's header when its name
    /// is; `None` when hidden or none.
    pub fn selected_row(&self) -> Option<usize> {
        match self.selected_name() {
            Some(file) => self.row_of_file(file),
            None => self.row_of_line(self.selected_line()?),
        }
    }

    /// The row of line `line`, unless its file is folded.
    pub fn row_of_line(&self, line: usize) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| *row == SearchRow::Line(line))
    }

    /// The row of file `file`'s header.
    pub fn row_of_file(&self, file: usize) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| *row == SearchRow::File(file))
    }

    pub fn preview(&self) -> Option<&SearchPreview> {
        self.preview.as_ref()
    }

    /// The user took up the file previewed: the selection no longer follows
    /// the first result.
    pub(super) fn keep_selection(&mut self) {
        self.follows_first = false;
    }

    fn stamp(&self) -> (u64, u64, u64) {
        let version = self.loader.as_ref().map_or(0, SearchLoader::version);
        (self.swaps, version, self.folds)
    }

    fn refresh_rows(&mut self) {
        let stamp = self.stamp();
        if self.rows_stamp == Some(stamp) {
            return;
        }
        let mut rows = Vec::new();
        let mut gaps = Vec::new();
        let with_context = self.query.context > 0;
        if let Some(results) = self.results() {
            for (index, file) in results.listed() {
                rows.push(SearchRow::File(index));
                gaps.push(false);
                if self.folded.contains(&file.path) {
                    continue;
                }
                let mut last: Option<u32> = None;
                for line in results.file_lines(index) {
                    let number = results.number_of(line);
                    gaps.push(with_context && last.is_some() && number != last.map(|n| n + 1));
                    last = number;
                    rows.push(match line {
                        ResultLine::Match(at) => SearchRow::Line(at),
                        ResultLine::Context(at) => SearchRow::Context(at),
                    });
                }
            }
        }
        self.rows = rows;
        self.gaps = gaps;
        self.rows_stamp = Some(stamp);
    }

    /// The path and number of line `line`.
    fn line_key(&self, line: usize) -> Option<(PathBuf, u32)> {
        let results = self.results()?;
        let entry = results.line(line)?;
        let path = results.file(entry.file)?.path.clone();
        Some((path, entry.number))
    }

    /// The selection of file `file`'s name: its path and 0.
    fn name_key(&self, file: usize) -> Option<(PathBuf, u32)> {
        let results = self.results()?;
        let entry = results.file(file).filter(|f| f.named)?;
        Some((entry.path.clone(), 0))
    }

    fn stop_key(&self, stop: SearchStop) -> Option<(PathBuf, u32)> {
        match stop {
            SearchStop::Name(file) => self.name_key(file),
            SearchStop::Line(line) => self.line_key(line),
        }
    }

    /// The selection nearest to line `number` of `path` (0 for its name):
    /// its name, or the nearest matching line.
    fn nearest_key(&self, path: &Path, number: u32) -> Option<(PathBuf, u32)> {
        let results = self.results()?;
        let file = results.file_index(path)?;
        let entry = results.file(file)?;
        if number == 0 && entry.named {
            return Some((path.to_path_buf(), 0));
        }
        match results.nearest_line(file, number) {
            Some(line) => Some((path.to_path_buf(), results.lines()[line].number)),
            None if entry.named => Some((path.to_path_buf(), 0)),
            None => None,
        }
    }

    /// The line [`Self::wanted`] asks for, once the results can say: the
    /// nearest line of its file, else (all read without it) none and the
    /// wish dropped; `None` while still waiting.
    fn take_wanted(&mut self) -> Option<Option<(PathBuf, u32)>> {
        let (path, number) = self.wanted.clone()?;
        let loading = self.loader.as_ref().is_some_and(SearchLoader::is_loading);
        let found = self.nearest_key(&path, number);
        // A line asked for may come after its file's name: wait for it.
        let early_name = number != 0 && found.as_ref().is_some_and(|(_, n)| *n == 0);
        if (found.is_none() || early_name) && loading {
            return None;
        }
        self.wanted = None;
        Some(found)
    }

    /// After a run replaced the results: the nearest line of the selected
    /// file, or none.
    fn reselect(&mut self) {
        let Some((path, number)) = self.selected.clone() else {
            return;
        };
        self.selected = self.nearest_key(&path, number);
    }
}

impl RepoState {
    /// The search started with [`Runtime::search_repo`].
    pub fn repo_search(&self) -> Option<&RepoSearch> {
        self.repo_search.as_ref()
    }

    /// Whether Search's preview can be typed in: a working copy's text file
    /// (read, not too large), not conflicted (the resolver edits those).
    pub fn search_editable(&self) -> bool {
        let Some(search) = self.repo_search.as_ref() else {
            return false;
        };
        let Some(preview) = search.preview.as_ref() else {
            return false;
        };
        if !search.shows_working_copy() || preview.load() != PreviewLoad::Text {
            return false;
        }
        !self.status.as_ref().is_some_and(|status| {
            status
                .changes
                .iter()
                .any(|c| c.path == preview.path && is_conflicted(c))
        })
    }

    /// The draft of Search's preview (read), with its file.
    pub fn search_draft(&self) -> Option<(&Path, &Draft)> {
        let view = self.drafts.view(DiffSlot::Search)?;
        Some((&view.path, self.drafts.text_of(&view.path)?))
    }

    /// The file previewed, with the draft whose lines it shows once the file
    /// is typed in.
    pub fn search_preview(&self) -> Option<(&SearchPreview, Option<&Draft>)> {
        let preview = self.repo_search.as_ref()?.preview()?;
        let draft = self
            .search_draft()
            .filter(|(path, _)| *path == preview.path())
            .map(|(_, draft)| draft);
        Some((preview, draft))
    }

    /// How many lines the preview shows.
    pub fn search_preview_lines(&self) -> usize {
        self.search_preview().map_or(0, |(preview, draft)| {
            preview.line_count(draft, self.search_editable())
        })
    }

    /// Where the search's matches are in the previewed file, for the strip
    /// beside it: `buckets` equal slices of its lines, 1 where one holds a
    /// match.
    pub fn search_preview_marks(&self, buckets: usize) -> Vec<u8> {
        let mut out = vec![0; buckets];
        let strip = StripMap::of_lines(self.search_preview_lines());
        let Some(search) = self.repo_search.as_ref() else {
            return out;
        };
        let (Some(results), Some(preview)) = (search.results(), search.preview()) else {
            return out;
        };
        let file = results
            .file_index(preview.path())
            .and_then(|i| results.file(i));
        for at in file.map_or(0..0, |f| f.lines.clone()) {
            let row = f64::from(results.lines()[at].number.saturating_sub(1));
            let bucket = (strip.position(row + 0.5) * buckets as f64) as usize;
            if let Some(slot) = out.get_mut(bucket) {
                *slot = 1;
            }
        }
        out
    }

    /// The file Search's draft edits, while it has unsaved edits.
    pub fn search_draft_dirty(&self) -> Option<&Path> {
        let view = self.drafts.view(DiffSlot::Search)?;
        self.drafts.is_dirty(&view.path).then_some(&view.path)
    }

    /// How each of `paths` stands in the status, when the search is of the
    /// working copy: `None` for a file without local changes, and for every
    /// file of a commit's search.
    pub fn search_file_changes(&self, paths: &[&Path]) -> Vec<Option<SearchFileChange>> {
        let working = self
            .repo_search
            .as_ref()
            .is_some_and(|s| s.query.rev.is_none());
        let status = self.status.as_ref().filter(|_| working);
        let Some(status) = status else {
            return vec![None; paths.len()];
        };
        let wanted: HashSet<&Path> = paths.iter().copied().collect();
        let found: HashMap<&Path, SearchFileChange> = status
            .changes
            .iter()
            .filter(|c| wanted.contains(c.path.as_path()))
            .map(|c| {
                let change = SearchFileChange {
                    code: change_code(c),
                    original_path: c.original_path.clone(),
                };
                (c.path.as_path(), change)
            })
            .collect();
        paths.iter().map(|p| found.get(p).cloned()).collect()
    }
}

impl Runtime {
    /// Searches the files `query` names; results arrive as
    /// [`RuntimeEvent::RepoSearchChanged`]. Its `rev` is a version's
    /// ([`Version::spec`]): a ref by its full name (or a short one only one
    /// ref has) is followed as it moves, one that is gone gives way to the
    /// working copy ([`RuntimeEvent::RepoSearchVersionLost`]). The same query
    /// as the one asked last (that did not fail) does nothing; an empty one
    /// clears the results.
    pub fn search_repo(&mut self, key: &Path, mut query: SearchQuery) {
        let Some(state) = self.repos.get_mut(key).filter(|s| s.is_ready()) else {
            return;
        };
        let Some(toplevel) = state.toplevel.clone() else {
            return;
        };
        let spec = query.rev.take().unwrap_or_default();
        let version = search_version(&spec, state.refs.as_deref());
        if version.is_none() {
            self.pending.push(RuntimeEvent::RepoSearchVersionLost {
                repo: key.to_path_buf(),
                name: Version::name_of(&spec).to_owned(),
            });
        }
        let version = version.unwrap_or_default();
        query.rev = version.oid().map(str::to_owned);
        let search = state.repo_search.get_or_insert_with(RepoSearch::default);
        search.version = version;
        let failed = matches!(
            search.load(),
            Some(SearchLoad::Failed(_) | SearchLoad::Cancelled)
        );
        if search.asked == query && !failed && (search.loader.is_some() || query.is_empty()) {
            return;
        }
        let same_files = search.query.rev == query.rev;
        search.next = None;
        search.loader = (!query.is_empty())
            .then(|| SearchLoader::submit(&self.scheduler, key, toplevel, query.clone()).0);
        search.asked = query.clone();
        search.query = query;
        search.refresh_replacer();
        search.swaps += 1;
        search.edited.clear();
        search.kept.clear();
        search.selected = None;
        search.follows_first = false;
        search.wanted = None;
        if !same_files {
            search.preview = None;
            leave_draft(&self.scheduler, state, DiffSlot::Search);
        }
        let Some(search) = state.repo_search.as_mut() else {
            return;
        };
        search.refresh_rows();
        self.pending.push(RuntimeEvent::RepoSearchChanged {
            repo: key.to_path_buf(),
        });
    }

    /// Shows what each match becomes under `template` (the replace row is
    /// open), or stops (`None`); the rows and the preview read it.
    pub fn set_search_replace(&mut self, key: &Path, template: Option<String>) {
        let Some(search) = self.repos.get_mut(key).and_then(|s| s.repo_search.as_mut()) else {
            return;
        };
        if search.replace == template {
            return;
        }
        search.replace = template;
        search.refresh_replacer();
        self.pending.push(RuntimeEvent::RepoSearchChanged {
            repo: key.to_path_buf(),
        });
    }

    /// Ends the search; a run is cancelled.
    pub fn close_search(&mut self, key: &Path) {
        if let Some(state) = self.repos.get_mut(key) {
            state.repo_search = None;
            leave_draft(&self.scheduler, state, DiffSlot::Search);
        }
    }

    /// Selects matching line `line` (an index among the results; `None`
    /// for none) and previews its file.
    pub fn select_search_line(&mut self, key: &Path, line: Option<usize>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(search) = state.repo_search.as_mut() else {
            return;
        };
        search.follows_first = false;
        let selected = line.and_then(|line| search.line_key(line));
        if search.selected == selected {
            // A preview kept on unsaved edits catches up once they went.
            update_preview(&self.scheduler, state);
            return;
        }
        search.selected = selected;
        update_preview(&self.scheduler, state);
        self.pending.push(RuntimeEvent::RepoSearchChanged {
            repo: key.to_path_buf(),
        });
    }

    /// Selects the name of file `file` (an index among the results; `None`
    /// for none) and previews the file.
    pub fn select_search_name(&mut self, key: &Path, file: Option<usize>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(search) = state.repo_search.as_mut() else {
            return;
        };
        search.follows_first = false;
        let selected = file.and_then(|file| search.name_key(file));
        if search.selected == selected {
            // A preview kept on unsaved edits catches up once they went.
            update_preview(&self.scheduler, state);
            return;
        }
        search.selected = selected;
        update_preview(&self.scheduler, state);
        self.pending.push(RuntimeEvent::RepoSearchChanged {
            repo: key.to_path_buf(),
        });
    }

    /// Selects the matching line of `path` nearest to line `number` (1-based)
    /// once the results list that file (a search restored at launch); the
    /// first line when they never do.
    pub fn select_search_match(&mut self, key: &Path, path: PathBuf, number: u32) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(search) = state.repo_search.as_mut() else {
            return;
        };
        search.follows_first = false;
        search.wanted = Some((path, number));
        if let Some(found) = search.take_wanted() {
            if found.is_some() && search.selected != found {
                search.selected = found;
                update_preview(&self.scheduler, state);
                self.pending.push(RuntimeEvent::RepoSearchChanged {
                    repo: key.to_path_buf(),
                });
            }
        }
    }

    /// Selects the next stop after the selection (or the one before it):
    /// a matching line, or the name of a file whose name matches, in list
    /// order, wrapping; opens a line's file when folded. Returns it.
    pub fn step_search(&mut self, key: &Path, forward: bool) -> Option<SearchStop> {
        let search = self.repos.get(key)?.repo_search.as_ref()?;
        let stops = search.results()?.stops();
        let count = stops.len();
        if count == 0 {
            return None;
        }
        let current = match (search.selected_name(), search.selected_line()) {
            (Some(file), _) => stops.iter().position(|s| *s == SearchStop::Name(file)),
            (None, Some(line)) => stops.iter().position(|s| *s == SearchStop::Line(line)),
            (None, None) => None,
        };
        let at = match current {
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
            None if forward => 0,
            None => count - 1,
        };
        let stop = stops[at];
        match stop {
            SearchStop::Name(file) => self.select_search_name(key, Some(file)),
            SearchStop::Line(line) => {
                let (path, _) = search.line_key(line)?;
                if search.is_folded(&path) {
                    self.fold_search_files(key, &[path], false);
                }
                self.select_search_line(key, Some(line));
            }
        }
        Some(stop)
    }

    /// Folds or opens the files at `paths`.
    pub fn fold_search_files(&mut self, key: &Path, paths: &[PathBuf], folded: bool) {
        let Some(search) = self.repos.get_mut(key).and_then(|s| s.repo_search.as_mut()) else {
            return;
        };
        let mut changed = false;
        for path in paths {
            changed |= if folded {
                search.folded.insert(path.clone())
            } else {
                search.folded.remove(path)
            };
        }
        if changed {
            search.folds += 1;
            search.refresh_rows();
            self.pending.push(RuntimeEvent::RepoSearchChanged {
                repo: key.to_path_buf(),
            });
        }
    }

    /// Folds or opens every file of the results.
    pub fn fold_all_search_files(&mut self, key: &Path, folded: bool) {
        let Some(search) = self.repos.get(key).and_then(|s| s.repo_search.as_ref()) else {
            return;
        };
        let paths: Vec<PathBuf> = match search.results() {
            Some(results) => results.files().iter().map(|f| f.path.clone()).collect(),
            None => Vec::new(),
        };
        if !folded {
            let open: Vec<PathBuf> = search.folded.iter().cloned().collect();
            self.fold_search_files(key, &open, false);
        } else {
            self.fold_search_files(key, &paths, true);
        }
    }

    /// Swaps finished runs in, selects the first line of new results and
    /// reports searches and previews that changed.
    pub(super) fn advance_repo_searches(&mut self, out: &mut Vec<RuntimeEvent>) {
        for state in self.repos.values_mut() {
            let Some(search) = state.repo_search.as_mut() else {
                continue;
            };
            if search.next.as_ref().is_some_and(|n| !n.is_loading()) {
                let next = search.next.take();
                // A failed run (a file being written) keeps the results shown.
                if let Some(next) = next.filter(|n| n.state() == SearchLoad::Done) {
                    search.loader = Some(next);
                    if search.query != search.asked {
                        search.query = search.asked.clone();
                        search.refresh_replacer();
                    }
                    search.swaps += 1;
                    search.kept = std::mem::take(&mut search.edited);
                    search.reselect();
                    reload_preview(&self.scheduler, state);
                    // The file may have changed under the draft.
                    if state.search_draft().is_some() {
                        sync_search_draft(&self.scheduler, state);
                    }
                }
            }
            // Unsaved edits go into new results once they are read.
            put_all_search_edits(state);
            let Some(search) = state.repo_search.as_mut() else {
                continue;
            };
            // Read before the results: once it is over they are all there.
            let loading = search.loader.as_ref().is_some_and(SearchLoader::is_loading);
            search.refresh_rows();
            let first = search.results().and_then(|r| r.first_stop());
            let has_lines = first.is_some();
            if search.wanted.is_some() && has_lines {
                if let Some(found) = search.take_wanted() {
                    if let Some(found) = found.filter(|f| search.selected.as_ref() != Some(f)) {
                        search.selected = Some(found);
                        update_preview(&self.scheduler, state);
                    }
                }
            }
            let Some(search) = state.repo_search.as_mut() else {
                continue;
            };
            if search.selected.is_none() && search.wanted.is_none() && has_lines {
                search.selected = first.and_then(|stop| search.stop_key(stop));
                search.follows_first = true;
                update_preview(&self.scheduler, state);
            } else if search.follows_first {
                let first = first.and_then(|stop| search.stop_key(stop));
                if first.is_some() && search.selected != first {
                    search.selected = first;
                    update_preview(&self.scheduler, state);
                }
            }
            if let Some(search) = state.repo_search.as_mut().filter(|_| !loading) {
                search.follows_first = false;
            }
            let Some(search) = state.repo_search.as_mut() else {
                continue;
            };
            let (swaps, version, folds) = search.stamp();
            let reported = (swaps, version, search.next.is_some(), folds);
            if reported != search.reported {
                search.reported = reported;
                out.push(RuntimeEvent::RepoSearchChanged {
                    repo: state.key.clone(),
                });
            }
            if let Some(preview) = search.preview.as_mut() {
                if preview
                    .next
                    .as_ref()
                    .is_some_and(|(_, n)| n.state() != PreviewLoad::Loading)
                {
                    if let Some((rev, next)) = preview.next.take() {
                        preview.rev = rev;
                        preview.loader = next;
                        // Told even when both were read in as many steps.
                        preview.reported = u64::MAX;
                        preview.found.clear();
                    }
                }
                let version = preview.loader.version();
                if version != preview.reported {
                    preview.reported = version;
                    out.push(RuntimeEvent::RepoSearchPreviewChanged {
                        repo: state.key.clone(),
                    });
                    let path = preview.path.clone();
                    attach_search_draft(&self.scheduler, state, &path);
                }
            }
        }
    }
}

/// Previews the selected line's file, unless it shows already.
fn update_preview(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let key = state.key.clone();
    let Some(search) = state.repo_search.as_mut() else {
        return;
    };
    let Some((path, _)) = search.selected.clone() else {
        return;
    };
    let rev = search.query.rev.clone();
    if search
        .preview
        .as_ref()
        .is_some_and(|p| p.path == path && p.coming_rev() == rev.as_deref())
    {
        return;
    }
    leave_draft(scheduler, state, DiffSlot::Search);
    let Some(search) = state.repo_search.as_mut() else {
        return;
    };
    let loader = PreviewLoader::submit(scheduler, &key, toplevel, rev.clone(), path.clone());
    search.preview = Some(SearchPreview {
        rev,
        path,
        loader,
        next: None,
        reported: u64::MAX,
        found: FoundCache::default(),
    });
}

/// Reads the previewed file again as the results shown have it (the working
/// copy changed, or the ref searched moved), behind the text shown; or
/// previews the selected file when it is another one.
fn reload_preview(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let key = state.key.clone();
    let Some(search) = state.repo_search.as_mut() else {
        return;
    };
    let same = match (&search.preview, &search.selected) {
        (Some(preview), Some((path, _))) => preview.path == *path,
        _ => false,
    };
    if !same {
        update_preview(scheduler, state);
        return;
    }
    let rev = search.query.rev.clone();
    if let Some(preview) = search.preview.as_mut() {
        let path = preview.path.clone();
        let loader = PreviewLoader::submit(scheduler, &key, toplevel, rev.clone(), path);
        preview.next = Some((rev, loader));
    }
}

/// The version `spec` asks for; `None` for a ref that is gone.
fn search_version(spec: &str, refs: Option<&[Ref]>) -> Option<Version> {
    let spec = spec.trim();
    let is_ref = spec.starts_with("refs/");
    match refs {
        Some(refs) => Version::find(spec, refs).or_else(|| {
            (!is_ref).then(|| Version::Commit {
                oid: spec.to_owned(),
                subject: String::new(),
            })
        }),
        None if spec.is_empty() => Some(Version::WorkingCopy),
        // Not read yet: git finds the ref by its name until they are.
        None if is_ref => Some(Version::Ref {
            name: spec.to_owned(),
            short_name: Version::name_of(spec).to_owned(),
            oid: spec.to_owned(),
        }),
        None => Some(Version::Commit {
            oid: spec.to_owned(),
            subject: String::new(),
        }),
    }
}

/// After a status refresh: the working copy's search runs again.
pub(super) fn repo_search_after_status(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let key = state.key.clone();
    let Some(search) = state.repo_search.as_mut() else {
        return;
    };
    if search.version.is_working_copy() {
        // The run under way may have read files before they changed.
        rerun(scheduler, &key, toplevel, search);
    }
}

/// Runs the search asked for behind the results shown, which it replaces
/// once done.
fn rerun(scheduler: &JobScheduler, key: &Path, toplevel: PathBuf, search: &mut RepoSearch) {
    if search.loader.is_some() {
        let (next, _) = SearchLoader::submit(scheduler, key, toplevel, search.asked.clone());
        search.next = Some(next);
    }
}

/// After the refs changed: the search of a branch or tag that moved runs
/// again at its commit, a deleted one's searches the working copy.
pub(super) fn repo_search_after_refs(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    out: &mut Vec<RuntimeEvent>,
) {
    let (Some(search), Some(refs), Some(toplevel)) = (
        state.repo_search.as_mut(),
        state.refs.as_deref(),
        state.toplevel.clone(),
    ) else {
        return;
    };
    let followed = search.version.followed(refs);
    if followed.as_ref() == Some(&search.version) {
        return;
    }
    if followed.is_none() {
        out.push(RuntimeEvent::RepoSearchVersionLost {
            repo: state.key.clone(),
            name: search.version.display_name().to_owned(),
        });
    }
    search.version = followed.unwrap_or_default();
    search.asked.rev = search.version.oid().map(str::to_owned);
    if search.loader.is_none() {
        search.query = search.asked.clone();
    }
    rerun(scheduler, &state.key, toplevel, search);
}

/// Unsaved edits go into new results once they are read: those of every file
/// the results list, and of those listed before the same search ran again.
fn put_all_search_edits(state: &mut RepoState) {
    let Some(search) = state.repo_search.as_ref() else {
        return;
    };
    let dirty = state.drafts.dirty_paths();
    if dirty.is_empty() || search.edited_in == Some(search.swaps) || !search.shows_working_copy() {
        return;
    }
    let Some(results) = search.results() else {
        return;
    };
    let paths: Vec<PathBuf> = dirty
        .into_iter()
        .filter(|path| search.kept.contains(*path) || results.file_index(path).is_some())
        .map(Path::to_path_buf)
        .collect();
    drop(results);
    let mut all = true;
    for path in paths {
        all &= put_draft(state, &path);
    }
    let done = all
        && state
            .repo_search
            .as_ref()
            .is_some_and(|s| s.load() != Some(SearchLoad::Loading));
    if let Some(search) = state.repo_search.as_mut().filter(|_| done) {
        search.edited_in = Some(search.swaps);
    }
}

/// The text held of the file at `path` changed, whatever view it was typed
/// in: its lines in the results follow, when they list it (a new search may
/// not, while the preview still shows the file).
pub(super) fn put_search_edits(state: &mut RepoState, path: &Path) {
    let Some(search) = state.repo_search.as_ref() else {
        return;
    };
    let listed = search.shows_working_copy()
        && (search.edited.contains(path)
            || search.kept.contains(path)
            || state.drafts.is_dirty(path)
                && search
                    .results()
                    .is_some_and(|r| r.file_index(path).is_some()));
    if listed {
        put_draft(state, path);
    }
}

/// Puts the file at `path` into the results shown as its draft's text has
/// it (its lines found again, the file listed even with none); false while
/// the search runs (it goes in once read).
fn put_draft(state: &mut RepoState, path: &Path) -> bool {
    let Some(draft) = state.drafts.text_of(path) else {
        return false;
    };
    let Some(search) = state.repo_search.as_ref() else {
        return false;
    };
    let Some(loader) = search.loader.as_ref() else {
        return false;
    };
    let records = match query_matcher(&search.query) {
        Some(matcher) => {
            let slashed = path.to_string_lossy().replace('\\', "/");
            let context = search.query.context.min(crate::search::MAX_CONTEXT);
            file_records(&slashed, &draft.file_bytes(), &matcher, context)
        }
        None => Vec::new(),
    };
    let path = path.to_path_buf();
    if !loader.edit_results(|results| results.replace_file(&path, records)) {
        return false;
    }
    let Some(search) = state.repo_search.as_mut() else {
        return false;
    };
    search.edited.insert(path);
    search.refresh_rows();
    true
}

/// After Search's draft changed (an edit, a read): its file's results are
/// found again in its text, and the preview's lines coloured again.
pub(super) fn search_draft_changed(scheduler: &JobScheduler, state: &mut RepoState) {
    if let Some(path) = state.search_draft().map(|(path, _)| path.to_path_buf()) {
        put_search_edits(state, &path);
    }
    if let Some(preview) = state.repo_search.as_ref().and_then(RepoSearch::preview) {
        preview.found.clear();
    }
    let key = state.key.clone();
    let Some((path, draft)) = state.search_draft() else {
        return;
    };
    let (path, bytes) = (path.to_path_buf(), draft.file_bytes());
    let Some(preview) = state
        .repo_search
        .as_mut()
        .and_then(|s| s.preview.as_mut())
        .filter(|p| p.path == path && p.rev.is_none())
    else {
        return;
    };
    let loader = PreviewLoader::submit_text(scheduler, &key, path, bytes);
    preview.next = Some((None, loader));
}

/// After the unsaved edits of the file at `path` went: when the results show
/// them, the search and the preview read the file on disk again.
pub(super) fn search_edits_dropped(scheduler: &JobScheduler, state: &mut RepoState, path: &Path) {
    let edited = state
        .repo_search
        .as_mut()
        .is_some_and(|s| s.edited.remove(path));
    if edited {
        repo_search_after_status(scheduler, state);
        reload_preview(scheduler, state);
    }
}
