//! History's "only matches": while it is on (the config's
//! `history_only_matches`) and there is a search, History shows a
//! [`FilteredGraph`] of the search's matches instead of the whole graph.
//!
//! The filtered history is built by a read job once the search can tell
//! every row (its index scan is done and so is its path pass), and again
//! whenever its matches change after that (the message pass adds rows, the
//! graph reloads). Until the first build lands, History keeps what it shows;
//! each swap is reported as [`RuntimeEvent::GraphReset`], so the UI reads the
//! rows again and keeps its selection by commit.
//!
//! History's path field completes from the tracked paths (`git ls-files`,
//! with their folders), listed on demand and kept for a while.

use std::collections::BTreeSet;
use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError, RwLockReadGuard};
use std::time::{Duration, Instant};

use super::*;
use crate::graph::{FilteredGraph, GraphIndex, GraphReader, LoadProgress};
use crate::palette;

/// Label of the job that builds a filtered history.
pub const FILTER_JOB_LABEL: &str = "filter history";

/// Label of the job that lists the tracked paths for path completion.
pub const TRACKED_PATHS_JOB_LABEL: &str = "list tracked paths";

/// How long a list of tracked paths serves before it is listed again.
const TRACKED_PATHS_TTL: Duration = Duration::from_secs(15);

/// What History lists: the whole graph or the search's matches alone.
#[derive(Debug, Default)]
pub(super) struct HistoryFilterState {
    /// The filtered history shown.
    shown: Option<Arc<FilteredGraph>>,
    /// The search version `shown` (or the build running) was made from.
    built_from: Option<u64>,
    /// A build running: where it leaves its result.
    building: Option<Arc<Mutex<Option<FilteredGraph>>>>,
    /// The tracked files and folders (folders end in `/`), sorted.
    tracked: Vec<String>,
    tracked_at: Option<Instant>,
    /// A listing running: where it leaves its result.
    listing: Option<Arc<Mutex<Option<Vec<String>>>>>,
}

/// The rows History lists; derefs to their index.
pub enum HistoryIndex<'a> {
    Full(RwLockReadGuard<'a, GraphIndex>),
    Filtered(&'a FilteredGraph),
}

impl Deref for HistoryIndex<'_> {
    type Target = GraphIndex;

    fn deref(&self) -> &GraphIndex {
        match self {
            Self::Full(index) => index,
            Self::Filtered(graph) => graph.index(),
        }
    }
}

impl HistoryIndex<'_> {
    /// Whether `row`'s commit is a merge (a filtered row keeps the count of
    /// its parents in the whole history).
    pub fn is_merge(&self, row: usize) -> bool {
        match self {
            Self::Full(index) => index.commit(row).is_some_and(|c| c.parent_count > 1),
            Self::Filtered(graph) => graph.is_merge(row),
        }
    }
}

impl RepoState {
    /// The filtered history History shows, if it shows only matches.
    pub fn history_filter(&self) -> Option<&FilteredGraph> {
        self.history_filter.shown.as_deref()
    }

    /// The rows History lists: the filtered history when it shows only
    /// matches, else the graph.
    pub fn history_index(&self) -> Option<HistoryIndex<'_>> {
        match self.history_filter() {
            Some(graph) => Some(HistoryIndex::Filtered(graph)),
            None => self.graph().map(|g| HistoryIndex::Full(g.index())),
        }
    }

    /// Rows History lists and how loading stands.
    pub fn history_progress(&self) -> Option<(usize, LoadProgress)> {
        if let Some(graph) = self.history_filter() {
            let rows = graph.row_count();
            return Some((
                rows,
                LoadProgress {
                    rows,
                    state: LoadState::Done,
                    first_page: None,
                    total: None,
                },
            ));
        }
        self.graph().map(|g| (g.row_count(), g.progress()))
    }

    /// Whether History row `row` matches the search (every row of a
    /// filtered history does).
    pub fn history_is_match(&self, row: usize) -> bool {
        match self.history_filter() {
            Some(graph) => row < graph.row_count(),
            None => self.search().is_some_and(|s| s.is_match(row)),
        }
    }

    /// Position of History row `row` among the matches.
    pub fn history_match_index(&self, row: usize) -> Option<usize> {
        match self.history_filter() {
            Some(graph) => (row < graph.row_count()).then_some(row),
            None => self.search()?.match_index(row),
        }
    }

    /// The next matching row after `row` (before it when not `forward`),
    /// wrapping, among the first `limit` rows.
    pub fn history_next_match(&self, row: usize, forward: bool, limit: usize) -> Option<usize> {
        if let Some(graph) = self.history_filter() {
            let rows = graph.row_count().min(limit);
            if rows == 0 {
                return None;
            }
            return Some(match (forward, row.min(rows)) {
                (true, at) if at + 1 < rows => at + 1,
                (true, _) => 0,
                (false, 0) => rows - 1,
                (false, at) => at - 1,
            });
        }
        let search = self.search()?;
        // Matches past `limit` are not listed yet.
        search
            .next_match(row, forward)
            .filter(|&found| found < limit)
            .or_else(|| {
                let wrapped = if forward {
                    search.matches(0, 1).first().copied()
                } else {
                    search.next_match(limit, false)
                };
                wrapped.filter(|&found| found < limit)
            })
    }

    /// Where the matches are among the first `rows` rows, in `buckets`
    /// slices; nothing for a filtered history (every row matches).
    pub fn history_match_overview(&self, rows: usize, buckets: usize) -> Vec<u8> {
        if self.history_filter().is_some() {
            return Vec::new();
        }
        self.search()
            .map(|s| s.overview(rows, buckets))
            .unwrap_or_default()
    }
}

impl HistoryFilterState {
    /// Whether the search at `version` needs a new build.
    fn wants_build(&self, version: Option<u64>) -> bool {
        self.built_from != version
    }
}

impl Runtime {
    /// Whether History's search shows only the matching commits.
    pub fn history_only_matches(&self) -> bool {
        self.config.history_only_matches
    }

    /// Whether History of repository `key` is about to show only matches
    /// (or show new ones): it shows only matches and the list shown is
    /// older than the search. Never while it shows every commit, which
    /// builds no list.
    pub fn history_filter_pending(&self, key: &Path) -> bool {
        if !self.config.history_only_matches {
            return false;
        }
        let Some(state) = self.repo(key) else {
            return false;
        };
        let filter = &state.history_filter;
        let wanted = state.search.as_ref().map(CommitSearch::version);
        filter.building.is_some() || (wanted.is_some() && filter.wants_build(wanted))
    }

    /// Shows only the matching commits, or highlights them among the rest
    /// (saved in the config; false when saving failed).
    pub fn set_history_only_matches(&mut self, value: bool) -> bool {
        if self.config.history_only_matches == value {
            return true;
        }
        self.config.history_only_matches = value;
        self.save_config().is_ok()
    }

    /// Starts, lands and drops filtered histories as the search and the
    /// setting change.
    pub(super) fn advance_history_filters(&mut self, out: &mut Vec<RuntimeEvent>) {
        let only_matches = self.config.history_only_matches;
        for state in self.repos.values_mut() {
            let filter = &mut state.history_filter;
            let search = state.search.as_ref().filter(|_| only_matches);
            if let Some(slot) = &filter.listing {
                let listed = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
                if let Some(listed) = listed {
                    filter.tracked = listed;
                    filter.listing = None;
                    out.push(RuntimeEvent::SearchChanged {
                        repo: state.key.clone(),
                    });
                }
            }
            let Some(search) = search else {
                let shown = filter.shown.take().is_some();
                filter.built_from = None;
                filter.building = None;
                if shown {
                    out.push(RuntimeEvent::GraphReset {
                        repo: state.key.clone(),
                    });
                }
                continue;
            };
            if let Some(slot) = &filter.building {
                let built = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
                let Some(built) = built else {
                    continue;
                };
                filter.building = None;
                filter.shown = Some(Arc::new(built));
                out.push(RuntimeEvent::GraphReset {
                    repo: state.key.clone(),
                });
            }
            let version = search.version();
            if !search.is_filterable() || !filter.wants_build(Some(version)) {
                continue;
            }
            let Some(graph) = state.graph.as_ref() else {
                continue;
            };
            let slot = Arc::new(Mutex::new(None));
            filter.building = Some(Arc::clone(&slot));
            filter.built_from = Some(version);
            let (reader, rows) = (graph.reader(), search.match_rows());
            let spec = JobSpec::read(state.key.clone(), FILTER_JOB_LABEL, move |_| {
                let built = build(&reader, &rows);
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(built);
                Ok(JobOutput::Done)
            });
            self.scheduler.submit(spec);
        }
    }
}

impl RepoState {
    /// Tracked paths (folders end in `/`) for History's path field: `typed`
    /// itself when it is one (so Tab on a whole folder takes the folder),
    /// those starting with it (any case), then those with a folder or name
    /// starting with it; at most `limit`, shortest first in each group.
    pub fn history_path_completions(&self, typed: &str, limit: usize) -> Vec<String> {
        complete(&self.history_filter.tracked, typed, limit)
    }

    /// At most `limit` completions for the word typed in History's field:
    /// qualifier keys and values (authors of the loaded commits, branches
    /// and tags, dates) and tracked paths ([`crate::graph::filter_completions`]).
    pub fn history_filter_completions(
        &self,
        typed: &str,
        limit: usize,
    ) -> Vec<crate::graph::FilterCompletion> {
        self.filter_completions(typed, &crate::graph::FILTER_KEYS, limit)
    }

    /// At most `limit` completions for the word typed in Search's field:
    /// `path:` and `-path:` with the tracked paths.
    pub fn search_filter_completions(
        &self,
        typed: &str,
        limit: usize,
    ) -> Vec<crate::graph::FilterCompletion> {
        self.filter_completions(typed, &crate::graph::PATH_KEYS, limit)
    }

    fn filter_completions(
        &self,
        typed: &str,
        keys: &[&'static str],
        limit: usize,
    ) -> Vec<crate::graph::FilterCompletion> {
        let index = self.graph().map(|graph| graph.index());
        let paths =
            |typed: &str, limit: usize| complete(&self.history_filter.tracked, typed, limit);
        let source = crate::graph::CompletionSource {
            index: index.as_deref(),
            refs: self.refs().unwrap_or_default(),
            paths: &paths,
        };
        crate::graph::filter_completions(typed, keys, &source, limit)
    }

    /// The best `limit` files for the command palette's `query`, among the
    /// tracked files (once listed: [`Runtime::load_history_paths`]) and the
    /// changed ones, untracked included.
    pub fn palette_files(&self, query: &str, limit: usize) -> Vec<palette::PaletteFile> {
        let changed = self.palette_changed_paths();
        let tracked = self.tracked_files();
        palette::rank_files(
            query,
            changed.iter().map(String::as_str).chain(tracked),
            limit,
        )
    }

    /// Those of `paths` that are tracked or changed now (a tracked path
    /// counts only once the tracked files are listed).
    pub fn palette_paths_present(&self, paths: &[String]) -> Vec<String> {
        let changed = self.palette_changed_paths();
        let tracked = &self.history_filter.tracked;
        paths
            .iter()
            .filter(|p| !p.ends_with('/'))
            .filter(|p| changed.contains(*p) || tracked.binary_search(*p).is_ok())
            .cloned()
            .collect()
    }

    fn tracked_files(&self) -> impl Iterator<Item = &str> {
        self.history_filter
            .tracked
            .iter()
            .filter(|p| !p.ends_with('/'))
            .map(String::as_str)
    }

    /// Changed files as `/`-separated paths (ignored ones left out).
    fn palette_changed_paths(&self) -> BTreeSet<String> {
        self.changes_status()
            .map(|status| {
                status
                    .changes
                    .iter()
                    .filter(|c| c.state != crate::repo::FileState::Ignored)
                    .map(|c| c.path.to_string_lossy().replace('\\', "/"))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Runtime {
    /// Lists the tracked paths for History's path completion, unless a
    /// recent list serves; [`RuntimeEvent::SearchChanged`] says when it lands.
    pub fn load_history_paths(&mut self, key: &Path) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let filter = &mut state.history_filter;
        let fresh = filter
            .tracked_at
            .is_some_and(|at| at.elapsed() < TRACKED_PATHS_TTL);
        let Some(toplevel) = state.toplevel.clone() else {
            return;
        };
        if fresh || filter.listing.is_some() {
            return;
        }
        let slot = Arc::new(Mutex::new(None));
        filter.listing = Some(Arc::clone(&slot));
        filter.tracked_at = Some(Instant::now());
        let runner = self.runner.clone();
        let spec = JobSpec::read(key.to_path_buf(), TRACKED_PATHS_JOB_LABEL, move |ctx| {
            let output = runner
                .read(&toplevel)
                .args(["ls-files", "-z"])
                .cancel_token(ctx.cancel_token())
                .run()?;
            let listed = tracked_paths(&output.stdout);
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(listed);
            Ok(JobOutput::Done)
        });
        self.scheduler.submit(spec);
    }
}

/// [`RepoState::history_path_completions`] over `tracked`.
fn complete(tracked: &[String], typed: &str, limit: usize) -> Vec<String> {
    let typed = typed.trim().replace('\\', "/").to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let mut exact = Vec::new();
    let mut starts = Vec::new();
    let mut inside = Vec::new();
    for path in tracked {
        let lower = path.to_lowercase();
        if lower == typed {
            exact.push(path);
        } else if lower.starts_with(&typed) {
            starts.push(path);
        } else if lower.contains(&format!("/{typed}")) {
            inside.push(path);
        }
    }
    let rank = |p: &&String| (p.trim_end_matches('/').matches('/').count(), p.len());
    starts.sort_by_key(rank);
    inside.sort_by_key(rank);
    exact
        .into_iter()
        .chain(starts)
        .chain(inside)
        .take(limit)
        .cloned()
        .collect()
}

/// `git ls-files -z` output as sorted files and their folders (ending in `/`).
fn tracked_paths(stdout: &[u8]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for file in stdout.split(|&b| b == 0).filter(|f| !f.is_empty()) {
        let file = String::from_utf8_lossy(file);
        for (at, _) in file.match_indices('/') {
            out.insert(format!("{}/", &file[..at]));
        }
        out.insert(file.into_owned());
    }
    out.into_iter().collect()
}

fn build(graph: &GraphReader, rows: &[u32]) -> FilteredGraph {
    FilteredGraph::build(&graph.index(), rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completions_put_the_typed_path_first() {
        let tracked = tracked_paths(b"docs/guide.md docs/panel.md src/docs/x.md README.md ");
        assert_eq!(
            complete(&tracked, "docs/", 8),
            [
                "docs/",
                "docs/guide.md",
                "docs/panel.md",
                "src/docs/",
                "src/docs/x.md"
            ]
        );
        assert_eq!(complete(&tracked, "readme", 8), ["README.md"]);
        assert_eq!(complete(&tracked, "D", 2), ["docs/", "docs/guide.md"]);
        assert!(complete(&tracked, " ", 8).is_empty());
    }

    #[test]
    fn tracked_paths_add_their_folders() {
        let listed = tracked_paths(b"src/app/main.gd\0src/lib.rs\0README.md\0");
        assert_eq!(
            listed,
            [
                "README.md",
                "src/",
                "src/app/",
                "src/app/main.gd",
                "src/lib.rs"
            ]
        );
    }
}
