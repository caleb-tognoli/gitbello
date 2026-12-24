//! Save as patch (see [`crate::patch`]): what Compare shows, or commits,
//! written to a file by a job. The text never leaves the worker thread.

use super::*;
use crate::compare::{ResolvedSide, SideKind};
use crate::patch::{ComparePatch, PatchSource, SAVE_PATCH_JOB_LABEL};

impl Runtime {
    /// Writes what Compare shows to file `out`: All changes (as the
    /// Include setting shows them) or one file of the shown comparison (with
    /// the name it had before a rename). `None` without a loaded
    /// comparison or for a file it does not list (commits go through
    /// [`Runtime::save_patch`]).
    pub fn save_compare_patch(
        &mut self,
        key: &Path,
        what: ComparePatch,
        out: PathBuf,
    ) -> Option<JobId> {
        let compare = self.repos.get(key)?.compare.as_ref()?;
        let source = match what {
            ComparePatch::All => {
                let cmp = compare.comparison()?;
                PatchSource::Diff {
                    base: cmp.base.clone(),
                    right: side_revision(&cmp.right)?,
                    paths: Vec::new(),
                }
            }
            ComparePatch::Files(wanted) => {
                let shown = compare.shown_comparison()?;
                let mut paths = Vec::new();
                for path in &wanted {
                    let file = shown.file(path)?;
                    paths.push(file.path.clone());
                    paths.extend(file.original_path.clone());
                }
                if paths.is_empty() {
                    return None;
                }
                PatchSource::Diff {
                    base: shown.base.clone(),
                    right: side_revision(&shown.right)?,
                    paths,
                }
            }
        };
        self.save_patch(key, source, out)
    }

    /// Writes the patch of `source` to file `out` (label
    /// [`SAVE_PATCH_JOB_LABEL`]); `None` for an unknown worktree or no
    /// commits.
    pub fn save_patch(&mut self, key: &Path, source: PatchSource, out: PathBuf) -> Option<JobId> {
        if matches!(&source, PatchSource::Commits(oids) if oids.is_empty()) {
            return None;
        }
        let toplevel = self.toplevel_of(key)?;
        let spec = JobSpec::read(key, SAVE_PATCH_JOB_LABEL, move |ctx| {
            ctx.backend()
                .write_patch(&toplevel, &source, &out, ctx.cancel_token())?;
            Ok(JobOutput::Done)
        })
        .with_priority(JobPriority::Interactive)
        .finishing();
        Some(self.scheduler.submit(spec))
    }
}

/// The revision a side's files are diffed to: `Some(None)` for the working
/// copy, `None` for a side without a commit (an unborn branch).
fn side_revision(side: &ResolvedSide) -> Option<Option<String>> {
    if side.kind == SideKind::WorkingCopy {
        return Some(None);
    }
    side.oid.clone().map(Some)
}
