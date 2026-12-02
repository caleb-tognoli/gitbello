//! Trusting a folder git refuses for its owner: git's `safe.directory`
//! check (UX.md Untrusted folders).

use std::path::Path;

use super::CliBackend;
use crate::git::{CancelToken, GitError, GitErrorKind};

impl CliBackend {
    pub(super) fn add_safe_directory(
        &self,
        folder: &Path,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        // git names the folder it refuses (its toplevel, spelled its way).
        let value = match self.read(folder, &["rev-parse", "--git-dir"], cancel) {
            Ok(_) => return Ok(false),
            Err(err) => match err.safe_directory() {
                Some(value) => value,
                None => return Err(err),
            },
        };
        // `--global` writes no repository's config; any existing folder will do.
        self.runner
            .write(&std::env::temp_dir())
            .args(["config", "--global", "--add", "safe.directory", &value])
            .cancel_token(cancel)
            .run()?;
        // Still refused (a value git does not match): say so rather than
        // add it again on the next click.
        match self.read(folder, &["rev-parse", "--git-dir"], cancel) {
            Err(err) if err.kind == GitErrorKind::UnsafeRepository => Err(err),
            _ => Ok(true),
        }
    }
}
