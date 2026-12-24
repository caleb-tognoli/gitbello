//! The Files view's reads (`crate::files_view`): the files a version of the
//! repository holds.

use std::collections::HashSet;
use std::path::Path;

use super::CliBackend;
use crate::files_view::listing::{parse_commit_tree, parse_entry, parse_index, Entry, EntryKind};
use crate::git::{CancelToken, GitError};

impl CliBackend {
    pub(super) fn index_files_impl(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<(Vec<Entry>, HashSet<String>), GitError> {
        let args = ["ls-files", "-z", "-t", "--stage"];
        Ok(parse_index(&self.read(toplevel, &args, cancel)?.stdout))
    }

    pub(super) fn commit_files_impl(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<Entry>, GitError> {
        let args = [
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            "--end-of-options",
            oid,
        ];
        Ok(parse_commit_tree(&self.read(repo, &args, cancel)?.stdout))
    }
    pub(super) fn entry_at_impl(
        &self,
        toplevel: &Path,
        rev: Option<&str>,
        path: &str,
        cancel: &CancelToken,
    ) -> Result<Option<(EntryKind, String)>, GitError> {
        let command = self.runner.read(toplevel).env("GIT_LITERAL_PATHSPECS", "1");
        let command = match rev {
            Some(rev) => command.args(["ls-tree", "-z", "--full-tree", "--end-of-options", rev]),
            None => command.args(["ls-files", "-z", "--stage"]),
        };
        let out = command.args(["--", path]).cancel_token(cancel).run()?;
        Ok(parse_entry(&out.stdout, path))
    }
}
