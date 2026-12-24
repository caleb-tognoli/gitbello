//! Where a file can be opened from (docs/FILES_VIEW.md, "Open in Files"):
//! whether the version Files shows has it, and for a deleted one the last
//! commit that does.

use super::*;
use crate::files;
use crate::files_view::version::Version;

/// Label of [`Runtime::locate_file`]'s job.
pub const LOCATE_FILE_JOB_LABEL: &str = "locate file";

/// What [`Runtime::locate_file`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocatedFile {
    /// The version Files shows (or is restoring) has the file.
    pub in_files: bool,
    /// The last commit that has it, when it was asked for.
    pub last: Option<FoundCommit>,
}

/// Where Files looks for a file.
enum Shown {
    /// Nowhere to look: known already.
    Known(bool),
    Disk(PathBuf),
    Commit(String),
}

impl Runtime {
    /// Looks for the file (or folder, ending in `/`) `path` in the version Files shows and, going back
    /// from each of `revs` in turn, for the last commit that has it (none for
    /// an empty list). [`RuntimeEvent::FileLocated`] follows; a newer lookup
    /// cancels this one.
    pub fn locate_file(&self, key: &Path, path: &str, revs: Vec<String>) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let toplevel = state.toplevel.clone()?;
        let shown = match state.files_view() {
            None => Shown::Known(false),
            Some(files) if path.ends_with('/') => Shown::Known(files.has_folder(path)),
            Some(files) => {
                let spec = files.restoring_version();
                let rev = spec.map_or_else(
                    || files.version().oid_of(path).unwrap_or_default(),
                    |spec| Version::shelf_of(spec).unwrap_or(spec),
                );
                if rev.is_empty() {
                    Shown::Disk(toplevel.join(path))
                } else {
                    Shown::Commit(rev.to_owned())
                }
            }
        };
        let path = path.to_owned();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, LOCATE_FILE_JOB_LABEL, move |ctx| {
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    let in_files = match &shown {
                        Shown::Known(there) => *there,
                        Shown::Disk(full) => files::exists(full),
                        // A saved version may be gone by now.
                        Shown::Commit(rev) => {
                            backend.find_commit(&toplevel, rev, cancel)?.is_some()
                                && backend
                                    .entry_at(&toplevel, Some(rev), &path, cancel)?
                                    .is_some()
                        }
                    };
                    let mut last = None;
                    for rev in &revs {
                        last = backend.last_commit_with(&toplevel, rev, &path, cancel)?;
                        if last.is_some() {
                            break;
                        }
                    }
                    Ok(JobOutput::Located(LocatedFile { in_files, last }))
                })),
        )
    }
}
