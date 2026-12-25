//! Ignored files (and those whose edits git was told to hide) as the
//! Changes view shows them: the file as plain text, with only its
//! unsaved edits marked, since git compares it with nothing. A diff of kind
//! [`DiffKind::File`] without a commit, read here instead of by git; the
//! Files view's open file is the same kind of diff.

use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;

use super::*;
use crate::diff::hash_debug;
use crate::files;
use crate::files_view::open_file::{content_id, OpenFile};

impl RepoState {
    /// What the Changes view compares for `change` (the row of `path`, when
    /// it has one).
    pub(super) fn target_of(&self, change: Option<&FileChange>, path: &Path) -> DiffTarget {
        let target = changes::change_diff_target(change, path);
        let ignored = change.is_some_and(|c| c.state == FileState::Ignored);
        if ignored {
            return DiffTarget {
                kind: DiffKind::File,
                ..target
            };
        }
        self.amended_target(target)
    }
}

/// Reads the file `target` names in `toplevel`, `limit` bytes of it at most
/// (one that is longer is not shown).
pub(super) fn read_plain(
    toplevel: &Path,
    target: &DiffTarget,
    limit: Option<usize>,
    cancel: &CancelToken,
) -> Result<OpenFile, GitError> {
    let at = toplevel.join(&target.path);
    let failed = |err: std::io::Error| GitError::file(format!("read {}", at.display()), &err);
    let limit = limit.map_or(u64::MAX - 1, |limit| limit as u64);
    let Some((bytes, longer)) =
        files::absent_as_none(files::read_limited(&at, limit)).map_err(failed)?
    else {
        return Ok(OpenFile::missing());
    };
    if longer {
        return Ok(OpenFile::too_large(
            files::metadata(&at).map_err(failed)?.len,
        ));
    }
    let id = content_id(&bytes);
    Ok(OpenFile::of_bytes(&target.path, bytes, id, &|| {
        cancel.is_cancelled()
    }))
}

/// Starts loading the plain file `target` names in `slot`.
pub(super) fn submit_plain_diff(
    scheduler: &JobScheduler,
    key: &Path,
    toplevel: PathBuf,
    slot: DiffSlot,
    target: DiffTarget,
    limit: Option<usize>,
    generation: u64,
) -> JobId {
    scheduler.submit(JobSpec::read(key, slot.label(), move |ctx| {
        let file = read_plain(&toplevel, &target, limit, ctx.cancel_token())?;
        Ok(JobOutput::PlainDiff {
            generation,
            file: Box::new(file),
        })
    }))
}

/// [`apply_diff`] of a plain file.
pub(super) fn apply_plain_diff(
    state: &mut RepoState,
    slot: DiffSlot,
    generation: u64,
    file: OpenFile,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) -> bool {
    let Some(current) = state.diff_mut(slot) else {
        return true;
    };
    if generation != current.generation {
        return true;
    }
    current.loading = false;
    let mut hasher = DefaultHasher::new();
    hash_debug(&mut hasher, &(&file.kind, &file.id));
    let fingerprint = Some(hasher.finish());
    if current.same_as_shown(fingerprint, false) {
        current.generation = current.shown.unwrap_or(generation);
        return false;
    }
    current.show_file(file, generation);
    current.shown_fingerprint = fingerprint;
    out.push(RuntimeEvent::DiffChanged {
        repo: repo.to_path_buf(),
        slot,
    });
    true
}

impl DiffState {
    /// Shows `file` whole, read as `generation`.
    pub(super) fn show_file(&mut self, file: OpenFile, generation: u64) {
        self.generation = generation;
        self.shown = Some(generation);
        self.error = None;
        self.diff = Some(file.diff);
        self.old = file.text;
        self.expansion.set_whole(true);
        self.images = file.images;
        self.images_for = Some(generation);
        self.markdown = file.markdown;
        self.folds.clear();
        self.syntax = file.syntax;
        self.states_status = if file.states.is_some() {
            StatesStatus::Ready
        } else {
            StatesStatus::None
        };
        self.states = DiffStates {
            old: file.states,
            new: None,
        };
        self.view = None;
        self.view_live = false;
        self.blank = false;
        self.relayout();
    }
}
