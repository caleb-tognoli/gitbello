//! The Shelves view's read of the stash list: each entry with the number of
//! files it holds, counted for every stash in one `git log` process.

use std::path::Path;

use super::{unexpected, CliBackend, GitBackend};
use crate::git::{CancelToken, GitError};
use crate::repo::{count_stash_files, stash_files_log_input, StashEntry, STASH_FILES_LOG_ARGS};

impl CliBackend {
    pub(super) fn read_counted_stashes(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<StashEntry>, GitError> {
        let mut entries = self.stashes(repo, cancel)?;
        if entries.is_empty() {
            return Ok(entries);
        }
        let out = self
            .runner
            .read(repo)
            .args(STASH_FILES_LOG_ARGS)
            .stdin(stash_files_log_input(&entries))
            .cancel_token(cancel)
            .run()?;
        count_stash_files(&mut entries, &out.stdout)
            .map_err(|e| unexpected(STASH_FILES_LOG_ARGS, e))?;
        Ok(entries)
    }
}
