//! Apply patch (see [`crate::apply_patch`], docs/APPLY_PATCH.md): the check
//! the form shows and the apply. A working-copy apply backs up the files it
//! touches (and, for a 3-way apply, their index entries) as a discard
//! would, so Undo puts them back; a mailbox applied as several commits is
//! offered as one undo on the undo strip, like a run of cherry-picks.

use super::*;
use crate::apply_patch::{
    looks_like_patch, parse_patch, read_patch_files, touched, ApplyHow, CommitsBlock, PatchCheck,
    APPLY_PATCH_JOB_LABEL, PATCH_CHECK_JOB_LABEL, SNIFF_BYTES,
};
use crate::backend::IndexBackup;

/// The check the form asked for, per repository.
#[derive(Default)]
pub(super) struct ApplyPatchState {
    /// The generation of the check waited for.
    requested: Option<u64>,
    generation: u64,
    check: Option<PatchCheck>,
    /// The patch's bytes, kept here for the apply.
    bytes: Option<std::sync::Arc<Vec<u8>>>,
    error: Option<String>,
}

/// What a check job reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchCheckOutput {
    generation: u64,
    result: Result<(PatchCheck, Vec<u8>), String>,
}

/// A discard's backups (or an applied patch's): the files' bytes as
/// `(path, blob id)` (an empty id: the file did not exist) and, after a
/// 3-way apply, their index entries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscardBackup {
    pub files: Vec<(PathBuf, String)>,
    pub index: Option<IndexBackup>,
    /// Pushed by an applied patch (Edit → Undo names it).
    pub patch: bool,
}

/// Why reading the patch failed: the files are no patch.
const NOT_A_PATCH: &str = "Not a patch";

impl RepoState {
    /// The last [`Runtime::load_patch_check`], once it arrived.
    pub fn patch_check(&self) -> Option<&PatchCheck> {
        self.apply_patch.check.as_ref()
    }

    /// Why the last check failed: the files could not be read, are no patch
    /// (`"Not a patch"`) or git failed.
    pub fn patch_check_error(&self) -> Option<&str> {
        self.apply_patch.error.as_deref()
    }

    /// Why the checked mailbox cannot become commits now.
    pub fn patch_commits_block(&self) -> Option<CommitsBlock> {
        let check = self.patch_check()?;
        let status = self.status()?;
        if status.changes.iter().any(FileChange::is_staged) {
            return Some(CommitsBlock::StagedChanges);
        }
        let edited = status
            .changes
            .iter()
            .filter(|c| c.is_unstaged())
            .flat_map(|c| std::iter::once(c.path.as_path()).chain(c.original_path.as_deref()));
        let files = touched(&check.patch, edited);
        (!files.is_empty()).then_some(CommitsBlock::EditedFiles(files))
    }

    /// Why no patch can be applied now, or `None`.
    pub fn apply_patch_block(&self) -> Option<&'static str> {
        if self.amend.is_some() {
            return Some("Finish or cancel amend first");
        }
        let status = self.status()?;
        if self.operation.is_some() {
            return Some("Finish the operation in progress first");
        }
        status.has_conflicts().then_some("Resolve conflicts first")
    }

    /// Whether the newest discard backup is an applied patch's.
    pub fn newest_discard_is_patch(&self) -> bool {
        self.discards.last().is_some_and(|d| d.patch)
    }
}

impl Runtime {
    /// Reads the patch in `files` (several in file-name order, as one) and
    /// checks it against the working copy; it arrives as
    /// [`RuntimeEvent::PatchCheckLoaded`]. Label [`PATCH_CHECK_JOB_LABEL`].
    pub fn load_patch_check(&mut self, key: &Path, files: Vec<PathBuf>) -> Option<JobId> {
        if files.is_empty() {
            return None;
        }
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let patch = &mut state.apply_patch;
        patch.generation += 1;
        let generation = patch.generation;
        patch.requested = Some(generation);
        patch.check = None;
        patch.bytes = None;
        patch.error = None;
        Some(
            self.scheduler.submit(
                JobSpec::read(key, PATCH_CHECK_JOB_LABEL, move |ctx| {
                    let read = read_patch_files(&files);
                    let (sources, bytes) = match read {
                        Ok(read) => read,
                        Err(err) => {
                            return Ok(JobOutput::PatchCheck(Box::new(PatchCheckOutput {
                                generation,
                                result: Err(err),
                            })))
                        }
                    };
                    let Some(patch) = parse_patch(&bytes) else {
                        return Ok(JobOutput::PatchCheck(Box::new(PatchCheckOutput {
                            generation,
                            result: Err(NOT_A_PATCH.to_owned()),
                        })));
                    };
                    let check = ctx
                        .backend()
                        .check_patch(&toplevel, &bytes, ctx.cancel_token())?;
                    let check = PatchCheck {
                        sources,
                        patch,
                        check,
                    };
                    Ok(JobOutput::PatchCheck(Box::new(PatchCheckOutput {
                        generation,
                        result: Ok((check, bytes)),
                    })))
                })
                .with_priority(JobPriority::Interactive),
            ),
        )
    }

    /// Applies the checked patch `how` the form says: its changes to the
    /// working copy (3-way, leaving conflicts, when it does not apply
    /// cleanly), or its mails as commits. `None` without a check that
    /// allows it. Label [`APPLY_PATCH_JOB_LABEL`].
    pub fn apply_patch_file(&mut self, key: &Path, how: ApplyHow) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        if state.apply_patch_block().is_some() {
            return None;
        }
        let check = state.patch_check()?;
        let bytes = state.apply_patch.bytes.clone()?;
        if !check.check.applies()
            || (how == ApplyHow::Commits
                && (check.patch.commits.is_empty() || state.patch_commits_block().is_some()))
        {
            return None;
        }
        self.clear_of_unsaved(
            key,
            &match how {
                ApplyHow::Changes => WriteReach::Patch,
                ApplyHow::Commits => WriteReach::Worktree,
            },
        )?;
        let three_way = !check.check.is_clean();
        let paths = check.patch.paths();
        let commits = u32::try_from(check.patch.commits.len()).unwrap_or(u32::MAX);
        let branch = state.current_branch().map(str::to_owned);
        Some(self.scheduler.submit(JobSpec::write(
            key,
            APPLY_PATCH_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                match how {
                    ApplyHow::Changes => {
                        let mut files = backend.backup(&toplevel, &paths, cancel)?;
                        for path in &paths {
                            if !files.iter().any(|(p, _)| p == path) {
                                files.push((path.clone(), String::new()));
                            }
                        }
                        let index = match three_way {
                            true => Some(backend.backup_index(&toplevel, &paths, cancel)?),
                            false => None,
                        };
                        backend.apply_patch_file(&toplevel, &bytes, three_way, cancel)?;
                        Ok(JobOutput::PatchApplied(Box::new(DiscardBackup {
                            files,
                            index,
                            patch: true,
                        })))
                    }
                    ApplyHow::Commits => {
                        let before = backend.resolve(&toplevel, "HEAD", cancel)?;
                        let stopped = backend.apply_mailbox(&toplevel, &bytes, cancel)?;
                        match (stopped, branch) {
                            // Several commits undo as one run (one is HEAD's
                            // own undo).
                            (false, Some(branch)) if commits > 1 => run_done(
                                backend,
                                &toplevel,
                                branch,
                                Operation::ApplyMailbox,
                                before,
                            ),
                            _ => Ok(JobOutput::Done),
                        }
                    }
                }
            },
        )))
    }

    /// Handles the check's result. Returns whether `label` was it.
    pub(super) fn apply_patch_event(
        state: &mut RepoState,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label == APPLY_PATCH_JOB_LABEL {
            if let EventKind::Finished(result) = kind {
                if let Ok(JobOutput::PatchApplied(backup)) = result {
                    state.keep_discard(job, backup.as_ref().clone());
                }
                if result.is_ok() {
                    let patch = &mut state.apply_patch;
                    (patch.check, patch.bytes) = (None, None);
                }
            }
            // The job's progress still reaches GDScript.
            return false;
        }
        if label != PATCH_CHECK_JOB_LABEL {
            return false;
        }
        let patch = &mut state.apply_patch;
        let Some(requested) = patch.requested else {
            return true;
        };
        match kind {
            EventKind::Finished(Ok(JobOutput::PatchCheck(output))) => {
                if output.generation != requested {
                    return true;
                }
                match &output.result {
                    Ok((check, bytes)) => {
                        patch.check = Some(check.clone());
                        patch.bytes = Some(std::sync::Arc::new(bytes.clone()));
                    }
                    Err(err) => patch.error = Some(err.clone()),
                }
            }
            EventKind::Finished(Err(err)) => patch.error = Some(err.to_string()),
            EventKind::Finished(Ok(_)) | EventKind::Cancelled => {}
            _ => return true,
        }
        patch.requested = None;
        out.push(RuntimeEvent::PatchCheckLoaded {
            repo: repo.to_owned(),
        });
        true
    }
}

/// Whether the file at `path` starts like a diff or a mailbox (a dropped
/// file Apply patch should take).
pub fn is_patch_file(path: &Path) -> bool {
    use std::io::Read as _;
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::with_capacity(SNIFF_BYTES);
    if file
        .take(SNIFF_BYTES as u64)
        .read_to_end(&mut head)
        .is_err()
    {
        return false;
    }
    looks_like_patch(&head)
}
