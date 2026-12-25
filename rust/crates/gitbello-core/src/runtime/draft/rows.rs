//! Files whose only changes are unsaved edits, as rows of the Changes list.
//! git's status says nothing of them, so what the index has of each is looked up once: a
//! tracked file is a modified one, picked as any later change is; an ignored
//! file (or one whose edits git was told to hide) cannot be committed and
//! has no pick.

use std::borrow::Cow;

use super::*;

pub const DRAFT_ROWS_JOB_LABEL: &str = "look up edited files";

/// What a [`DRAFT_ROWS_JOB_LABEL`] job found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedDrafts {
    /// HEAD when it was asked for.
    head: Option<String>,
    /// Each file's blob in the index, when it has one.
    found: Vec<(PathBuf, Option<String>)>,
}

/// What the index has of a file, as of `head`: a file that is no change
/// gets another blob only with another HEAD.
#[derive(Debug)]
struct Indexed {
    head: Option<String>,
    oid: Option<String>,
}

/// What the rows of files with only unsaved edits are made of.
#[derive(Debug, Default)]
pub(super) struct DraftRows {
    indexed: HashMap<PathBuf, Indexed>,
    job: Option<JobId>,
    /// The files the rows were last made for, and whether anything else they
    /// are made of may have changed since.
    paths: Vec<PathBuf>,
    stale: bool,
    /// The rows the selection and the UI were told of.
    told: Vec<FileChange>,
}

impl Drafts {
    /// The files that show in Changes whatever git says of them, by path:
    /// those with unsaved edits, those just saved (until a status says they
    /// changed) and those Undo just took back to the file on disk, while
    /// Changes shows them.
    fn row_paths(&self) -> Vec<&Path> {
        let in_changes = |path: &Path| {
            self.views.iter().any(|v| {
                v.path == path
                    && matches!(
                        v.slot,
                        DiffSlot::Changes | DiffSlot::Stream(StreamHost::Changes, _)
                    )
            })
        };
        let mut paths: Vec<&Path> = self
            .files
            .iter()
            .filter(|(path, file)| {
                file.is_dirty()
                    || file.row_until.is_some()
                    || file.text.as_ref().is_some_and(Draft::can_redo) && in_changes(path)
            })
            .map(|(path, _)| path.as_path())
            .collect();
        paths.sort_unstable();
        paths
    }

    /// Whether the file at `path` shows in Changes only for its unsaved
    /// edits.
    pub(super) fn has_row(&self, path: &Path) -> bool {
        self.rows.told.iter().any(|row| row.path == path)
    }

    /// The files at `paths` were saved: their rows stay until status
    /// refresh `until`, or a later one, lands.
    pub(super) fn keep_rows(&mut self, paths: &[PathBuf], until: JobId) {
        for path in paths {
            if let Some(file) = self.file_mut(path) {
                file.row_until = Some(until);
            }
        }
    }

    /// Something beside the drafts that the rows depend on may have changed.
    pub(in crate::runtime) fn recheck_rows(&mut self) {
        self.rows.stale = true;
        self.stirred = true;
    }

    /// Job `job` read which files changed.
    pub(in crate::runtime) fn status_read(&mut self, job: JobId) {
        self.recheck_rows();
        for file in self.files.values_mut() {
            file.row_until = file.row_until.filter(|&until| job < until);
        }
    }
}

/// The rows of the files `status` does not list (see [`DraftRows`]). One not
/// looked up yet has a row only when `selection` holds it: it was a change a
/// moment ago, and keeps its pick.
pub(in crate::runtime) fn unsaved_rows(
    drafts: &Drafts,
    selection: &Selection,
    status: &RepoStatus,
) -> Vec<FileChange> {
    let paths = drafts.row_paths();
    if paths.is_empty() {
        return Vec::new();
    }
    let changed: HashSet<&Path> = status.changes.iter().map(|c| c.path.as_path()).collect();
    paths
        .into_iter()
        .filter(|path| !changed.contains(path))
        .filter_map(|path| {
            let oid = match drafts.rows.indexed.get(path) {
                Some(indexed) => indexed
                    .oid
                    .clone()
                    .filter(|_| !status.edits_hidden.iter().any(|p| p == path))
                    .map(Some),
                None => Some(selection.files.get(path)?.seen_index.clone()),
            };
            let state = match oid {
                Some(_) => FileState::Tracked {
                    index: Change::Unmodified,
                    worktree: Change::Modified,
                },
                None => FileState::Ignored,
            };
            Some(FileChange {
                path: path.to_path_buf(),
                original_path: None,
                state,
                score: None,
                submodule: false,
                index_mode: None,
                index_oid: oid.flatten(),
            })
        })
        .collect()
}

/// `status` with [`unsaved_rows`], for `selection` to follow.
pub(in crate::runtime) fn with_unsaved<'a>(
    drafts: &Drafts,
    selection: &Selection,
    status: &'a RepoStatus,
) -> Cow<'a, RepoStatus> {
    let rows = unsaved_rows(drafts, selection, status);
    if rows.is_empty() {
        return Cow::Borrowed(status);
    }
    let mut with = status.clone();
    with.changes.extend(rows);
    Cow::Owned(with)
}

impl RepoState {
    /// Whether the file at `path` shows in Changes only for its unsaved
    /// edits: git has nothing to commit of it until it is saved.
    pub fn is_unsaved_only(&self, path: &Path) -> bool {
        self.drafts.has_row(path)
    }
}

/// Brings the rows up to date: looks up what the index has of the files it
/// is not known of, and has the selection and the list follow when a row
/// came, went or changed.
pub(super) fn advance_rows(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let wanted: Vec<PathBuf> = state
        .drafts
        .row_paths()
        .into_iter()
        .map(Path::to_path_buf)
        .collect();
    // Each edit comes through here: nothing to do when it changed no row.
    if state.status.is_none() || !state.drafts.rows.stale && state.drafts.rows.paths == wanted {
        return;
    }
    let Some(base) = state.base_status() else {
        return;
    };
    let rows = unsaved_rows(&state.drafts, &state.selection, base);
    let head = base.oid.clone();
    let unknown: Vec<PathBuf> = wanted
        .iter()
        .filter(|path| !base.changes.iter().any(|c| c.path == **path))
        .filter(|path| {
            let indexed = state.drafts.rows.indexed.get(*path);
            indexed.is_none_or(|i| i.head != head)
        })
        .cloned()
        .collect();
    let with = (rows != state.drafts.rows.told)
        .then(|| with_unsaved(&state.drafts, &state.selection, base).into_owned());
    let known = &mut state.drafts.rows;
    known.indexed.retain(|path, _| wanted.contains(path));
    (known.paths, known.stale) = (wanted, false);
    if !unknown.is_empty() && known.job.is_none() {
        state.drafts.rows.job = submit_lookup(scheduler, state, head, unknown);
    }
    let Some(with) = with else {
        return;
    };
    state.drafts.rows.told = rows;
    state.selection.reconcile(&with);
    state.rebuild_changes();
    refresh_diff_picks(state);
    refresh_stream_picks(state);
    out.push(RuntimeEvent::SelectionChanged {
        repo: repo.to_path_buf(),
    });
    out.push(RuntimeEvent::Updated {
        repo: repo.to_path_buf(),
        kind: RefreshKind::Status,
    });
}

fn submit_lookup(
    scheduler: &JobScheduler,
    state: &RepoState,
    head: Option<String>,
    paths: Vec<PathBuf>,
) -> Option<JobId> {
    let toplevel = state.toplevel.clone()?;
    Some(scheduler.submit(JobSpec::read(
        &state.key,
        DRAFT_ROWS_JOB_LABEL,
        move |ctx| {
            let mut found = Vec::with_capacity(paths.len());
            for path in paths {
                let slashed = path.to_string_lossy().replace('\\', "/");
                let entry =
                    ctx.backend()
                        .entry_at(&toplevel, None, &slashed, ctx.cancel_token())?;
                found.push((path, entry.map(|(_, oid)| oid)));
            }
            Ok(JobOutput::DraftsIndexed(IndexedDrafts { head, found }))
        },
    )))
}

/// Keeps what a finished lookup found; the next poll makes the rows.
pub(super) fn apply_lookup(state: &mut RepoState, job: JobId, kind: &EventKind) {
    let rows = &mut state.drafts.rows;
    if rows.job != Some(job) {
        return;
    }
    rows.job = None;
    let EventKind::Finished(Ok(JobOutput::DraftsIndexed(output))) = kind else {
        return;
    };
    for (path, oid) in &output.found {
        let indexed = Indexed {
            head: output.head.clone(),
            oid: oid.clone(),
        };
        rows.indexed.insert(path.clone(), indexed);
    }
    state.drafts.recheck_rows();
}
