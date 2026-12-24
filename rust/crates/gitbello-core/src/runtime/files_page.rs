//! The page a Folded files group's header or a folder of a file list shows
//! in place of a diff: its files with their line counts (docs/UX.md, "File
//! lists as a tree"). A commit's and a comparison's files carry their
//! counts; Changes' and a shelf's are counted in the background
//! ([`PAGE_COUNTS_JOB_LABEL`]) while their page shows.

use std::borrow::Cow;

use super::*;
use crate::compare::{count_untracked_lines, UNTRACKED_COUNT_LIMIT};
use crate::file_tree::{TreeBlock, TreeList};
use crate::folded::ListRow;

/// Job label of the line counts read for a page.
pub const PAGE_COUNTS_JOB_LABEL: &str = "count listed files' lines";

/// New files read together: at most this many, and about this many bytes.
const READ_FILES: usize = 500;
const READ_BYTES: u64 = 16 * 1024 * 1024;

/// Lines added and removed by file; a file without an entry (or `None`: a
/// binary or large one) has no count.
type Counts = HashMap<PathBuf, Option<(u32, u32)>>;

/// What a page lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageOf {
    /// The files of a Folded files group.
    Group(String),
    /// The files under a folder of a list shown as a tree.
    Folder(TreeBlock, String),
    /// Every changed file under a folder, whether the list shows as a tree
    /// or not: those of Folded files groups and conflicted ones too, not the
    /// ignored ones.
    Under(String),
}

/// The counts read last for Changes and for a shelf.
#[derive(Debug, Default)]
pub(super) struct PageCounts {
    changes: Counts,
    /// The shelf's object name with its counts (a shelf never changes).
    shelf: Option<(String, Counts)>,
}

/// What a [`PAGE_COUNTS_JOB_LABEL`] read found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageCountsOutput {
    /// The shelf counted, `None` for Changes.
    shelf: Option<String>,
    counts: Vec<(PathBuf, Option<(u32, u32)>)>,
}

impl RepoState {
    /// The files `of` holds in `list` (for a shelf, of shelf `shelf`), as
    /// indices into the list's own files, in its order; open or not.
    pub fn page_items(&self, list: TreeList, shelf: Option<&str>, of: &PageOf) -> Cow<'_, [usize]> {
        let items = match of {
            PageOf::Group(name) => self
                .folded_rows(list)
                .and_then(|rows| rows.groups().iter().find(|g| &g.name == name))
                .map(|g| g.items.as_slice()),
            PageOf::Folder(block, path) => self
                .file_tree(list, shelf)
                .and_then(|tree| tree.folder_at(block, path))
                .map(|(_, folder)| folder.items.as_slice()),
            PageOf::Under(folder) => return Cow::Owned(self.items_under(list, shelf, folder)),
        };
        Cow::Borrowed(items.unwrap_or_default())
    }

    /// The items of `list` under `folder`, in the list's order with every
    /// group open.
    fn items_under(&self, list: TreeList, shelf: Option<&str>, folder: &str) -> Vec<usize> {
        let folder = Path::new(folder.trim_end_matches('/'));
        let under = |item: &usize| {
            self.tree_item_path(list, shelf, *item)
                .is_some_and(|path| path != folder && path.starts_with(folder))
        };
        let Some(rows) = self.folded_rows(list) else {
            let count = shelf.and_then(|oid| self.shelf_files(oid));
            return (0..count.map_or(0, <[ShelfFile]>::len))
                .filter(under)
                .collect();
        };
        let (_, tail) = rows.bounds();
        let shown = rows.rows().len().saturating_sub(tail);
        let loose = rows.rows()[..shown].iter().filter_map(|row| match row {
            ListRow::Item(item) => Some(*item),
            ListRow::Group(_) => None,
        });
        let folded = rows.groups().iter().flat_map(|g| g.items.iter().copied());
        let mut seen = HashSet::new();
        loose
            .chain(folded)
            .filter(under)
            .filter(|&item| seen.insert(item))
            .collect()
    }

    /// Lines added and removed in `list`'s item `item`; `None` for a binary
    /// file, or one not counted (yet).
    pub fn page_count(
        &self,
        list: TreeList,
        shelf: Option<&str>,
        item: usize,
    ) -> Option<(u32, u32)> {
        match list {
            TreeList::Commit => self.commit()?.files.get(item)?.stat,
            TreeList::Compare => self.compare.as_ref()?.shown_file(item)?.stats,
            TreeList::Changes => {
                let path = self.tree_item_path(list, shelf, item)?;
                self.page_counts.changes.get(path).copied().flatten()
            }
            TreeList::Shelf => {
                let (oid, counts) = self.page_counts.shelf.as_ref()?;
                if oid != shelf? {
                    return None;
                }
                let path = self.tree_item_path(list, shelf, item)?;
                counts.get(path).copied().flatten()
            }
        }
    }

    /// Lines added and removed in all of `of`'s files together; `None` when
    /// none of them has a count.
    pub fn page_totals(
        &self,
        list: TreeList,
        shelf: Option<&str>,
        of: &PageOf,
    ) -> Option<(u64, u64)> {
        self.page_items(list, shelf, of)
            .iter()
            .filter_map(|&item| self.page_count(list, shelf, item))
            .fold(None, |sum, (added, removed)| {
                let (a, r) = sum.unwrap_or((0, 0));
                Some((a + u64::from(added), r + u64::from(removed)))
            })
    }
}

impl Runtime {
    /// Counts the lines of `of`'s files in the background when `list` does
    /// not carry its counts: Changes' (again on each call, its files
    /// change) and a shelf's (once). [`RuntimeEvent::PageCounted`] follows.
    pub fn load_page_counts(
        &self,
        key: &Path,
        list: TreeList,
        shelf: Option<&str>,
        of: &PageOf,
    ) -> Option<JobId> {
        let state = self.repos.get(key)?;
        let toplevel = state.toplevel.clone()?;
        match list {
            TreeList::Commit | TreeList::Compare => None,
            TreeList::Changes => {
                let status = state.changes_status()?;
                let new: Vec<PathBuf> = state
                    .page_items(list, shelf, of)
                    .iter()
                    .filter_map(|&item| status.changes.get(item))
                    .filter(|c| c.state == FileState::Untracked)
                    .map(|c| c.path.clone())
                    .collect();
                let base = state.amend_base().map(str::to_owned);
                Some(
                    self.scheduler
                        .submit(JobSpec::read(key, PAGE_COUNTS_JOB_LABEL, move |ctx| {
                            let cancel = ctx.cancel_token();
                            let mut counts = ctx.backend().working_numstat(
                                &toplevel,
                                base.as_deref(),
                                cancel,
                            )?;
                            counts.extend(count_new_files(&toplevel, new, cancel)?);
                            Ok(JobOutput::PageCounts(PageCountsOutput {
                                shelf: None,
                                counts,
                            }))
                        })),
                )
            }
            TreeList::Shelf => {
                let oid = shelf?.to_owned();
                if matches!(&state.page_counts.shelf, Some((known, _)) if *known == oid) {
                    return None;
                }
                let untracked = state.shelf_files(&oid)?.iter().any(|f| f.untracked);
                Some(
                    self.scheduler
                        .submit(JobSpec::read(key, PAGE_COUNTS_JOB_LABEL, move |ctx| {
                            let counts = ctx.backend().shelf_numstat(
                                &toplevel,
                                &oid,
                                untracked,
                                ctx.cancel_token(),
                            )?;
                            Ok(JobOutput::PageCounts(PageCountsOutput {
                                shelf: Some(oid),
                                counts,
                            }))
                        })),
                )
            }
        }
    }
}

/// The lines of the new files `paths`, all added. On an SSH host their sizes
/// take one round trip and their text one per chunk.
fn count_new_files(
    toplevel: &Path,
    paths: Vec<PathBuf>,
    cancel: &CancelToken,
) -> Result<Counts, GitError> {
    let failed = |err: std::io::Error| GitError::file(PAGE_COUNTS_JOB_LABEL, &err);
    let full: Vec<PathBuf> = paths.iter().map(|path| toplevel.join(path)).collect();
    let mut counts = Counts::with_capacity(paths.len());
    let mut chunk: Vec<usize> = Vec::new();
    let mut bytes = 0;
    let mut read = |chunk: &mut Vec<usize>| -> Result<(), GitError> {
        if cancel.is_cancelled() {
            return Err(GitError::new(
                PAGE_COUNTS_JOB_LABEL,
                GitErrorKind::Cancelled,
                "",
            ));
        }
        let files: Vec<PathBuf> = chunk.iter().map(|&i| full[i].clone()).collect();
        let texts = crate::files::read_many(&files, UNTRACKED_COUNT_LIMIT).map_err(failed)?;
        for (i, text) in chunk.drain(..).zip(texts) {
            // A file grown past the limit since has no count, like a large one.
            let lines = match text {
                Ok((text, false)) => count_untracked_lines(&text),
                _ => None,
            };
            counts.insert(paths[i].clone(), lines.map(|n| (n, 0)));
        }
        Ok(())
    };
    let sizes = crate::files::metadata_many(&full).map_err(failed)?;
    for (i, meta) in sizes.into_iter().enumerate() {
        let Ok(meta) = meta else { continue };
        if meta.len > UNTRACKED_COUNT_LIMIT {
            continue;
        }
        if chunk.len() >= READ_FILES || bytes + meta.len > READ_BYTES {
            read(&mut chunk)?;
            bytes = 0;
        }
        chunk.push(i);
        bytes += meta.len;
    }
    if !chunk.is_empty() {
        read(&mut chunk)?;
    }
    Ok(counts)
}

/// Keeps the counts a [`PAGE_COUNTS_JOB_LABEL`] read found.
pub(super) fn apply_page_counts(
    state: &mut RepoState,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let EventKind::Finished(Ok(JobOutput::PageCounts(output))) = kind else {
        return;
    };
    let counts: Counts = output.counts.into_iter().collect();
    let list = match output.shelf {
        Some(oid) => {
            state.page_counts.shelf = Some((oid, counts));
            TreeList::Shelf
        }
        None => {
            state.page_counts.changes = counts;
            TreeList::Changes
        }
    };
    out.push(RuntimeEvent::PageCounted {
        repo: repo.to_path_buf(),
        list,
    });
}
