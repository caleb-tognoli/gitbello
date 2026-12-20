//! What a run of commit groups (`runtime/commit_groups.rs`) reads from the
//! working copy before its first commit: the whole files it takes, hashed
//! once, so every commit of the run comes from one snapshot.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{run_with_paths, CliBackend};
use crate::changes::IndexEntry;
use crate::git::{CancelToken, GitError};

/// The temporary index the snapshot is taken in.
const SNAPSHOT_INDEX: &str = "gitbello-run-index";

/// Paths up to which `ls-files` is given them; past it, the whole index is
/// listed and filtered.
const LIST_PATHS_LIMIT: usize = 256;

impl CliBackend {
    pub(super) fn snapshot_files_impl(
        &self,
        toplevel: &Path,
        base: &str,
        paths: &[PathBuf],
        zero_len: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<IndexEntry>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            SNAPSHOT_INDEX,
        ];
        let index = PathBuf::from(self.read(toplevel, &args, cancel)?.stdout_text().trim());
        let remove = |index: &Path| {
            let _ = fs::remove_file(index);
            let _ = fs::remove_file(index.with_extension("lock"));
        };
        remove(&index);
        let listed = self.snapshot_in(toplevel, &index, base, paths, cancel);
        remove(&index);
        let mut found: HashMap<PathBuf, IndexEntry> =
            listed?.into_iter().map(|e| (e.path.clone(), e)).collect();
        // A path `add -A` left out of the index is a removal.
        Ok(paths
            .iter()
            .map(|path| {
                found.remove(path).unwrap_or_else(|| IndexEntry {
                    mode: "0".into(),
                    oid: "0".repeat(zero_len),
                    path: path.clone(),
                })
            })
            .collect())
    }

    fn snapshot_in(
        &self,
        toplevel: &Path,
        index: &Path,
        base: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<IndexEntry>, GitError> {
        let git = || {
            self.runner
                .write(toplevel)
                .env("GIT_INDEX_FILE", index)
                .cancel_token(cancel)
        };
        git().args(["read-tree", base]).run()?;
        run_with_paths(git().args(["add", "-A"]), Some(paths), cancel)?;
        let mut list = git()
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["ls-files", "-s", "-z"]);
        if paths.len() <= LIST_PATHS_LIMIT {
            list = list.arg("--").args(paths.iter().map(|p| p.as_os_str()));
        }
        let out = list.run()?;
        let wanted: std::collections::HashSet<&PathBuf> = paths.iter().collect();
        Ok(parse_stage_entries(&out.stdout)
            .into_iter()
            .filter(|e| wanted.contains(&e.path))
            .collect())
    }
}

/// Entries of `git ls-files -s -z` (`<mode> <oid> <stage>\t<path>`).
fn parse_stage_entries(output: &[u8]) -> Vec<IndexEntry> {
    output
        .split(|&b| b == 0)
        .filter_map(|record| {
            let tab = record.iter().position(|&b| b == b'\t')?;
            let head = String::from_utf8_lossy(&record[..tab]);
            let mut fields = head.split(' ');
            let mode = fields.next()?.to_owned();
            let oid = fields.next()?.to_owned();
            let path = crate::repo::git_path(&record[tab + 1..]);
            Some(IndexEntry { mode, oid, path })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_entries_parse() {
        let out = b"100644 aaaa 0\tf.txt\x00100755 bbbb 0\tdir/r\xc3\xa9.sh\x00";
        let entries = parse_stage_entries(out);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].mode, "100755");
        assert_eq!(entries[1].oid, "bbbb");
        assert_eq!(entries[1].path, PathBuf::from("dir/ré.sh"));
    }
}
