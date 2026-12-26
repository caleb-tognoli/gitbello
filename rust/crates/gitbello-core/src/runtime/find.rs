//! Find in file (docs/DIFF_VIEW.md § Find): the text each diff, the blame and
//! Search's preview look for, and what finding it there takes. The matches are found from
//! the whole file (see [`crate::diff::find`]; 10 to 35 ms for 200,000
//! lines) and kept with the diff or blame ([`FoundCache`]) until it changes,
//! so asking for them again is cheap.
//!
//! A query on a diff reads the diff's old file, so the lines its collapsed
//! gaps hide are searched too; a found line in a gap is shown by opening
//! the gap around it ([`Runtime::reveal_found_line`]).

use super::*;
use crate::diff::find::{FindQuery, FindResults, FindRows};
use crate::search::PreviewLoad;

/// What a query is set on: one of the diffs (Search's preview is
/// [`DiffSlot::Search`], though no diff), or the blame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FindSlot {
    Diff(DiffSlot),
    Blame,
}

/// The last matches found in a diff or blame, for one query and side by
/// side or not. The diff clears it whenever its rows' sources change; the
/// blame's are found again when its loader's version moves.
#[derive(Debug, Default)]
pub struct FoundCache(Mutex<Option<Found>>);

#[derive(Debug, Clone)]
struct Found {
    query: FindQuery,
    split: bool,
    stamp: u64,
    results: Arc<FindResults>,
}

impl Clone for FoundCache {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.lock().clone()))
    }
}

impl FoundCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Found>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn clear(&self) {
        *self.lock() = None;
    }

    /// The matches of `query` kept for `split` and `stamp`, else `find`'s
    /// (kept in their place).
    fn get_or(
        &self,
        query: &FindQuery,
        split: bool,
        stamp: u64,
        find: impl FnOnce() -> FindResults,
    ) -> Arc<FindResults> {
        let mut kept = self.lock();
        if let Some(found) = kept
            .as_ref()
            .filter(|f| f.split == split && f.stamp == stamp && &f.query == query)
        {
            return Arc::clone(&found.results);
        }
        let results = Arc::new(find());
        *kept = Some(Found {
            query: query.clone(),
            split,
            stamp,
            results: Arc::clone(&results),
        });
        results
    }
}

/// The queries set, by slot.
#[derive(Debug, Default)]
pub struct Finds {
    queries: HashMap<FindSlot, FindQuery>,
}

impl RepoState {
    /// The query set on `slot`, if any.
    pub fn find_query(&self, slot: FindSlot) -> Option<&FindQuery> {
        match slot {
            // Every file of All files mode finds the stream's query.
            FindSlot::Diff(DiffSlot::Stream(host, _)) => self.streams.query(host),
            _ => self.finds.queries.get(&slot),
        }
    }

    /// The diff shown in `slot`.
    pub fn diff_in(&self, slot: DiffSlot) -> Option<&DiffState> {
        match slot {
            DiffSlot::Changes => self.diff.as_ref(),
            DiffSlot::Commit => self.commit_diff.as_ref(),
            DiffSlot::Compare => self.compare_diff.as_ref(),
            DiffSlot::Stream(host, file) => self.streams.file(host, file),
            DiffSlot::Files => self.files_view()?.file(),
            DiffSlot::Search => None,
        }
    }

    /// Whether the old file of `slot`'s diff is read for a query.
    pub(super) fn find_wants_old_file(&self, slot: DiffSlot) -> bool {
        match slot {
            DiffSlot::Stream(host, _) => self.streams.query(host).is_some(),
            _ => self.finds.queries.contains_key(&FindSlot::Diff(slot)),
        }
    }

    /// Calls `f` with the matches of the query on `slot` and the rows they
    /// are placed in (`split`: the diff side by side). `None` without a
    /// query, or while `slot` shows nothing to search: no diff text, or a
    /// resolver card of a conflict without text. The resolver's matches are
    /// those of the rows it shows (see [`FindResults::in_conflict`]).
    pub fn with_found<R>(
        &self,
        slot: FindSlot,
        split: bool,
        f: impl FnOnce(&FindResults, FindRows<'_>) -> R,
    ) -> Option<R> {
        let query = self.find_query(slot)?;
        match slot {
            FindSlot::Blame => {
                let blame = self.blame.as_ref()?;
                let found = blame.found().get_or(query, false, blame.version(), || {
                    let table = blame.table();
                    FindResults::in_lines(table.line_count(), |line| table.line_text(line), query)
                });
                Some(f(&found, FindRows::Lines))
            }
            FindSlot::Diff(DiffSlot::Search) => {
                let (preview, draft) = self.search_preview()?;
                if preview.load() != PreviewLoad::Text {
                    return None;
                }
                let text = preview.text();
                let found = preview.found().get_or(
                    query,
                    false,
                    preview.found_stamp(draft),
                    || match draft {
                        Some(draft) => FindResults::in_lines(
                            draft.line_count(),
                            |line| draft.line_text(line).as_bytes(),
                            query,
                        ),
                        None => {
                            FindResults::in_lines(text.line_count(), |n| text.line_text(n), query)
                        }
                    },
                );
                Some(f(&found, FindRows::Lines))
            }
            FindSlot::Diff(diff_slot) => {
                if let Some(conflict) = self.resolver_in(diff_slot) {
                    let file = conflict.file().filter(|f| f.kind.is_text())?;
                    let found = conflict.found.get_or(query, split, 0, || {
                        FindResults::in_conflict(file, conflict.layout(), split, query)
                    });
                    return Some(f(&found, FindRows::Lines));
                }
                let state = self.diff_in(diff_slot)?;
                let diff = state.diff()?;
                // Without hunks (a rename) the old file's lines show only
                // with the whole file.
                let old = state
                    .old_file()
                    .filter(|_| !diff.hunks.is_empty() || state.expansion().is_whole());
                let found = state
                    .found
                    .get_or(query, split, u64::from(old.is_some()), || {
                        FindResults::in_diff(diff, old, split, query)
                    });
                Some(f(
                    &found,
                    FindRows::Diff {
                        layout: state.layout(),
                        split,
                    },
                ))
            }
        }
    }
}

impl Runtime {
    /// Sets what `slot` finds (`None` stops finding). A query on a diff
    /// reads its old file, for the lines between the hunks.
    pub fn set_find(&mut self, key: &Path, slot: FindSlot, query: Option<FindQuery>) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if let FindSlot::Diff(DiffSlot::Stream(..)) = slot {
            // The stream's query is set with `set_stream_find`.
            return;
        }
        match query {
            Some(query) => {
                state.finds.queries.insert(slot, query);
            }
            None => {
                state.finds.queries.remove(&slot);
            }
        }
        if let FindSlot::Diff(diff_slot) = slot {
            submit_old_file(&self.scheduler, state, diff_slot);
        }
    }

    /// Opens collapsed gap `gap` of `slot`'s diff around the line `offset`
    /// lines into what it hides (a match found there);
    /// [`RuntimeEvent::DiffChanged`] follows.
    pub fn reveal_found_line(&mut self, key: &Path, slot: DiffSlot, gap: usize, offset: u32) {
        let Some((down, up)) = self
            .repos
            .get(key)
            .and_then(|state| state.diff_in(slot))
            .and_then(|diff| diff.layout().reveal(gap, offset))
        else {
            return;
        };
        self.change_expansion(key, slot, |e| e.open_more(gap, down, up));
    }
}
