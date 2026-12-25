//! Writing drafts to their files: one, or several as one step of Edit →
//! Undo, and taking a save back. Both are write jobs, so git work asked for
//! after them runs after them.

use super::held::Saving;
use super::*;

pub const SAVE_DRAFT_JOB_LABEL: &str = "save file";
pub const UNDO_SAVE_JOB_LABEL: &str = "undo save";

/// Saves kept for Edit → Undo.
const MAX_SAVE_UNDO: usize = 20;

/// Why a file whose edits wait for its text is not saved.
const STILL_LOADING: &str = "The file is still loading: save it again once it shows";

/// A saved file: what it held before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SavedFile {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
}

/// A save Edit → Undo can take back, of every file it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::runtime) struct SaveUndo {
    files: Vec<SavedFile>,
}

/// The saves Edit → Undo can take back.
#[derive(Debug, Default)]
pub(in crate::runtime) struct SaveUndos {
    /// Newest last.
    kept: Vec<SaveUndo>,
    /// Undos running: the job, the save's job and the undo, put back when
    /// it could not reach its files.
    running: Vec<(JobId, Option<JobId>, SaveUndo)>,
}

impl SaveUndos {
    pub(in crate::runtime) fn len(&self) -> usize {
        self.kept.len()
    }
}

/// What a [`SAVE_DRAFT_JOB_LABEL`] or [`UNDO_SAVE_JOB_LABEL`] job did with
/// one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Wrote `after` over `before` (`before` empty for a missing file).
    Saved {
        path: PathBuf,
        before: Vec<u8>,
        after: Vec<u8>,
    },
    /// The file changed on disk since the draft read it: nothing written.
    Changed { path: PathBuf, current: Vec<u8> },
    /// It could not be read or written, though others of the job were.
    Failed { path: PathBuf, error: GitError },
    /// An undone save: the file holds `restored` again.
    Restored { path: PathBuf, restored: Vec<u8> },
    /// An undone save left the file alone: it changed since.
    Left { path: PathBuf },
}

impl SaveOutcome {
    pub fn path(&self) -> &Path {
        match self {
            Self::Saved { path, .. }
            | Self::Changed { path, .. }
            | Self::Failed { path, .. }
            | Self::Restored { path, .. }
            | Self::Left { path } => path,
        }
    }
}

/// The file's bytes before a write (empty for a missing file). A file that
/// can't be read is an error: taken for empty, it would look changed on
/// disk, and an undo would empty it.
fn read_before(file: &Path, what: &str) -> Result<Vec<u8>, GitError> {
    files::absent_as_none(files::read(file))
        .map(Option::unwrap_or_default)
        .map_err(|err| GitError::file(what, &err))
}

/// A file to write: over `expected`, or whatever it holds with `None`.
struct ToSave {
    path: PathBuf,
    expected: Option<Vec<u8>>,
    bytes: Vec<u8>,
}

fn save_one(toplevel: &Path, file: ToSave) -> Result<SaveOutcome, (PathBuf, GitError)> {
    let at = toplevel.join(&file.path);
    let ToSave {
        path,
        expected,
        bytes,
    } = file;
    let current = match read_before(&at, "save file") {
        Ok(current) => current,
        Err(error) => return Err((path, error)),
    };
    if expected.is_some_and(|expected| expected != current) {
        return Ok(SaveOutcome::Changed { path, current });
    }
    match files::write(&at, &bytes) {
        Ok(()) => Ok(SaveOutcome::Saved {
            path,
            before: current,
            after: bytes,
        }),
        Err(err) => Err((path, GitError::file("save file", &err))),
    }
}

/// The outcomes of a job over several files; the first error when nothing
/// went through.
fn outcomes(results: Vec<Result<SaveOutcome, (PathBuf, GitError)>>) -> Result<JobOutput, GitError> {
    if results.iter().all(Result::is_err) {
        if let Some(Err((_, error))) = results.into_iter().next() {
            return Err(error);
        }
        return Ok(JobOutput::Saved(Vec::new()));
    }
    let outcomes = results
        .into_iter()
        .map(|r| r.unwrap_or_else(|(path, error)| SaveOutcome::Failed { path, error }))
        .collect();
    Ok(JobOutput::Saved(outcomes))
}

/// A file that a save, or an undone one, left as it is on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftFile {
    pub path: PathBuf,
    /// Why it could not be read or written; `None`: it changed on disk
    /// since.
    pub error: Option<GitError>,
}

impl LeftFile {
    fn of(outcome: &SaveOutcome) -> Option<Self> {
        let error = match outcome {
            SaveOutcome::Changed { .. } | SaveOutcome::Left { .. } => None,
            SaveOutcome::Failed { error, .. } => Some(error.clone()),
            SaveOutcome::Saved { .. } | SaveOutcome::Restored { .. } => return None,
        };
        Some(Self {
            path: outcome.path().to_path_buf(),
            error,
        })
    }
}

/// Applies a finished save or undone save.
pub(super) fn apply_save(state: &mut RepoState, ui: &mut Ui, job: JobId, kind: &EventKind) {
    let now = Instant::now();
    let running = state.drafts.saving(job);
    let mut touched: Vec<(PathBuf, bool)> = running
        .iter()
        .map(|p| (p.clone(), state.drafts.is_dirty(p)))
        .collect();
    let mut typed = HashMap::new();
    for path in &running {
        let saves = state.drafts.file_mut(path).map(|f| &mut f.saves);
        if let Some(saves) = saves {
            if let Some(at) = saves.iter().position(|s| s.job == job) {
                typed.insert(path.clone(), saves.remove(at).typed);
            }
        }
    }
    let undone = state
        .save_undos
        .running
        .iter()
        .position(|(j, ..)| *j == job)
        .map(|at| state.save_undos.running.remove(at));
    let mut left_to_undo = Vec::new();
    if let EventKind::Finished(Ok(JobOutput::Saved(outcomes))) = kind {
        let mut saved = Vec::new();
        let mut rows = Vec::new();
        for outcome in outcomes {
            let path = outcome.path();
            if !touched.iter().any(|(p, _)| p == path) {
                touched.push((path.to_path_buf(), state.drafts.is_dirty(path)));
            }
            match outcome {
                SaveOutcome::Saved {
                    path,
                    before,
                    after,
                } => {
                    state.drafts.written(path, after);
                    if let Some(runs) = typed.remove(path).filter(|r| !r.is_empty()) {
                        let saved = &mut state.drafts.saved_runs;
                        saved.entry(path.clone()).or_default().extend(runs);
                    }
                    if state.drafts.has_row(path) {
                        rows.push(path.clone());
                    }
                    if before != after {
                        saved.push(SavedFile {
                            path: path.clone(),
                            before: before.clone(),
                            after: after.clone(),
                        });
                    }
                }
                SaveOutcome::Changed { path, current } => {
                    if let Some(text) = state.drafts.file_mut(path).and_then(|f| f.text.as_mut()) {
                        text.disk_read(current, now);
                    }
                }
                SaveOutcome::Restored { path, restored } => state.drafts.written(path, restored),
                SaveOutcome::Failed { path, .. } => left_to_undo.push(path.clone()),
                SaveOutcome::Left { .. } => {}
            }
        }
        let left: Vec<LeftFile> = outcomes.iter().filter_map(LeftFile::of).collect();
        if !left.is_empty() {
            ui.out.push(RuntimeEvent::FilesLeft {
                repo: ui.repo.to_path_buf(),
                undone: undone.is_some(),
                written: outcomes.len() - left.len(),
                files: left,
            });
        }
        if !rows.is_empty() {
            // The save's own refresh, or one more when it already runs.
            let status = RefreshSet::EMPTY.with(RefreshKind::Status);
            if let Some(&until) = ui.scheduler.request_refresh(ui.repo, status).first() {
                state.drafts.keep_rows(&rows, until);
            }
        }
        if !saved.is_empty() {
            state.save_undos.kept.push(SaveUndo { files: saved });
            let excess = state.save_undos.kept.len().saturating_sub(MAX_SAVE_UNDO);
            state.save_undos.kept.drain(..excess);
            state.undo_pushed(UndoKind::Save, job);
        }
    }
    let mut unsaved = false;
    for (path, runs) in typed {
        unsaved = true;
        if let Some(file) = state.drafts.file_mut(&path) {
            match file.saves.first_mut() {
                Some(next) => drop(next.typed.splice(..0, runs)),
                None => file.typing.put_back(runs),
            }
        }
    }
    if unsaved && state.selection.has_groups() {
        // A check of the groups' lines that ran meanwhile was set aside
        // ([`Drafts::outran`]), and only a save that worked brings another.
        let status = RefreshSet::EMPTY.with(RefreshKind::Status);
        ui.scheduler.request_refresh(ui.repo, status);
    }
    // An undo that could not read or write a file (its host dropped) stays
    // to try again, of the files it did not reach.
    if let Some((_, Some(saved_by), mut undo)) = undone {
        let again = match kind {
            EventKind::Finished(Err(_)) => true,
            EventKind::Finished(Ok(_)) => {
                undo.files.retain(|f| left_to_undo.contains(&f.path));
                !undo.files.is_empty()
            }
            _ => false,
        };
        if again {
            state.save_undos.kept.push(undo);
            state.undo_pushed(UndoKind::Save, saved_by);
        }
    }
    let mut said = false;
    for (path, was_dirty) in touched {
        said |= !state.drafts.slots_of(&path).is_empty();
        views_changed(state, ui, &path, was_dirty, None);
        settle_draft(ui.scheduler, state, &path);
    }
    if !said {
        ui.changed(state.drafts.focus().unwrap_or(DiffSlot::Changes));
    }
}

impl Runtime {
    /// Writes the draft to its file (a write job, so it runs before any
    /// git work asked for after it). Refuses, reporting a conflict, when the
    /// file changed on disk since the draft read it, unless `force`
    /// (Overwrite). `None` when there is nothing to save.
    pub fn save_draft(&mut self, key: &Path, force: bool) -> Option<JobId> {
        let drafts = &self.repos.get(key)?.drafts;
        let path = drafts.view(drafts.focus()?)?.path.clone();
        self.save_drafts(key, &[path], force)
    }

    /// Writes the drafts of the files at `paths` that have unsaved edits,
    /// as one step of Edit → Undo. Each file is written or left on its own:
    /// one that changed on disk since its draft read it is left (its draft
    /// has a conflict then) unless `force`, one that cannot be written is
    /// reported ([`SaveOutcome`]) and the others are saved. One typed in
    /// before its text was read keeps its edits and is named at once in a
    /// [`RuntimeEvent::FilesLeft`] of its own: what they make of the file is
    /// known only then. `None` when there is nothing to write: no file has
    /// unsaved edits, or only such ones. Label [`SAVE_DRAFT_JOB_LABEL`].
    pub fn save_drafts(&mut self, key: &Path, paths: &[PathBuf], force: bool) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let mut to_save = Vec::new();
        let mut loading = Vec::new();
        for path in paths {
            let Some(file) = state.drafts.file(path) else {
                continue;
            };
            if file.waits() {
                let error = GitError::new("save file", GitErrorKind::Io, STILL_LOADING);
                loading.push(LeftFile {
                    path: path.clone(),
                    error: Some(error),
                });
                continue;
            }
            let Some(text) = file.text.as_ref().filter(|t| t.is_dirty() || force) else {
                continue;
            };
            // A save on its way leaves its own bytes.
            let expected = match file.saves.last() {
                Some(save) => save.bytes.clone(),
                None => text.disk_bytes().to_vec(),
            };
            to_save.push(ToSave {
                path: path.clone(),
                expected: (!force).then_some(expected),
                bytes: text.file_bytes(),
            });
        }
        if !loading.is_empty() {
            self.pending.push(RuntimeEvent::FilesLeft {
                repo: key.to_path_buf(),
                undone: false,
                written: 0,
                files: loading,
            });
        }
        if to_save.is_empty() {
            return None;
        }
        let written: Vec<(PathBuf, Vec<u8>)> = to_save
            .iter()
            .map(|f| (f.path.clone(), f.bytes.clone()))
            .collect();
        let job = self.scheduler.submit(JobSpec::write(
            key,
            SAVE_DRAFT_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                let paths: Vec<&PathBuf> = to_save.iter().map(|f| &f.path).collect();
                ctx.about(Object::files(&paths));
                let results = to_save
                    .into_iter()
                    .map(|file| save_one(&toplevel, file))
                    .collect();
                outcomes(results)
            },
        ));
        for (path, bytes) in written {
            if let Some(file) = state.drafts.file_mut(&path) {
                let typed = file.typing.take(&bytes);
                file.saves.push(Saving { job, bytes, typed });
            }
        }
        Some(job)
    }

    /// Takes back the newest save (Edit → Undo): each file it wrote gets
    /// its bytes from before it, unless it changed since (left then, see
    /// [`SaveOutcome::Left`]). The drafts keep their text, now unsaved
    /// again. Label [`UNDO_SAVE_JOB_LABEL`].
    pub fn undo_save(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let undo = state.save_undos.kept.pop()?;
        let saved_by = state.undo_popped(UndoKind::Save);
        let kept = undo.clone();
        let job = self.scheduler.submit(JobSpec::write(
            key,
            UNDO_SAVE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |_ctx| undo_files(&toplevel, undo),
        ));
        state.save_undos.running.push((job, saved_by, kept));
        Some(job)
    }
}

fn undo_files(toplevel: &Path, undo: SaveUndo) -> Result<JobOutput, GitError> {
    // Read first: a host that dropped leaves every file as it is.
    let mut found = Vec::with_capacity(undo.files.len());
    for file in undo.files {
        let current = read_before(&toplevel.join(&file.path), "undo save")?;
        found.push((file, current));
    }
    let results = found
        .into_iter()
        .map(|(file, current)| {
            if current != file.after {
                return Ok(SaveOutcome::Left { path: file.path });
            }
            match files::write(toplevel.join(&file.path), &file.before) {
                Ok(()) => Ok(SaveOutcome::Restored {
                    path: file.path,
                    restored: file.before,
                }),
                Err(err) => Err((file.path, GitError::file("undo save", &err))),
            }
        })
        .collect();
    outcomes(results)
}
