//! The Files view's reads (`crate::files_view`): the files a version of the
//! repository holds.

use std::collections::HashSet;
use std::path::Path;

use super::{CliBackend, FoundCommit, GitBackend};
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

    pub(super) fn converts_impl(
        &self,
        toplevel: &Path,
        path: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        let args = [
            "check-attr",
            "-z",
            "filter",
            "working-tree-encoding",
            "ident",
            "--",
            path,
        ];
        Ok(any_attribute(&self.read(toplevel, &args, cancel)?.stdout))
    }

    pub(super) fn last_commit_with_impl(
        &self,
        toplevel: &Path,
        rev: &str,
        path: &str,
        cancel: &CancelToken,
    ) -> Result<Option<FoundCommit>, GitError> {
        let Some(start) = self.find_commit(toplevel, rev, cancel)? else {
            return Ok(None);
        };
        if self
            .entry_at_impl(toplevel, Some(&start.oid), path, cancel)?
            .is_some()
        {
            return Ok(Some(start));
        }
        // The newest commit that touched it is the one that deleted it.
        let out = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["log", "--max-count=1", "--format=%P", "--end-of-options"])
            .args([&start.oid, "--", path])
            .cancel_token(cancel)
            .run()?;
        for parent in out.stdout_text().split_whitespace() {
            if self
                .entry_at_impl(toplevel, Some(parent), path, cancel)?
                .is_some()
            {
                return self.find_commit(toplevel, parent, cancel);
            }
        }
        Ok(None)
    }
}

/// Whether `git check-attr -z` (`<path> NUL <attribute> NUL <value> NUL`)
/// names a value for any attribute.
fn any_attribute(output: &[u8]) -> bool {
    let fields: Vec<&[u8]> = output.split(|&b| b == 0).collect();
    fields
        .as_chunks::<3>()
        .0
        .iter()
        .any(|record| !matches!(record[2], b"unspecified" | b"unset" | b""))
}

#[cfg(test)]
mod tests {
    use super::any_attribute;

    #[test]
    fn attributes_without_a_value_say_nothing() {
        let of = |filter: &str| {
            let encoding = "a.txt\0working-tree-encoding\0unspecified\0";
            any_attribute(format!("a.txt\0filter\0{filter}\0{encoding}").as_bytes())
        };
        assert!(!of("unspecified"));
        assert!(!of("unset"));
        assert!(of("lfs"));
        assert!(!any_attribute(b""));
    }
}
