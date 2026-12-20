//! Whether a worktree still holds exactly what restoring a shelf put there:
//! the check behind undoing Restore in new worktree (`runtime/new_worktree.rs`).

use std::path::Path;

use super::CliBackend;
use crate::git::{CancelToken, GitError};

impl CliBackend {
    /// Whether the files of the worktree at `toplevel` are those of shelf
    /// `oid`: tracked files as its work commit, the index as its index
    /// commit (or as its base, when the restore could not stage), and each
    /// untracked file it held (its third parent) unchanged on disk. Other
    /// untracked files (a setup's copies) do not count.
    pub(super) fn read_worktree_holds_shelf(
        &self,
        toplevel: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        if !self.same(toplevel, &["diff", "--quiet", oid, "--"], cancel)? {
            return Ok(false);
        }
        let index = format!("{oid}^2");
        let base = format!("{oid}^1");
        if !self.same(
            toplevel,
            &["diff", "--cached", "--quiet", &index, "--"],
            cancel,
        )? && !self.same(
            toplevel,
            &["diff", "--cached", "--quiet", &base, "--"],
            cancel,
        )? {
            return Ok(false);
        }
        let untracked = format!("{oid}^3");
        let has_untracked = self
            .runner
            .read(toplevel)
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{untracked}^{{commit}}"),
            ])
            .cancel_token(cancel)
            .run();
        match has_untracked {
            Ok(_) => {}
            Err(err) if err.exit_code == Some(1) => return Ok(true),
            Err(err) => return Err(err),
        }
        let listed = self
            .runner
            .read(toplevel)
            .args(["ls-tree", "-r", "-z", &untracked])
            .cancel_token(cancel)
            .run()?;
        let mut paths: Vec<String> = Vec::new();
        let mut blobs: Vec<String> = Vec::new();
        for entry in listed.stdout.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            // `<mode> blob <oid>\t<path>`
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            let Some(blob) = meta.split_whitespace().nth(2) else {
                continue;
            };
            if !crate::files::metadata(toplevel.join(path)).is_ok_and(|m| m.is_regular_file()) {
                return Ok(false);
            }
            paths.push(path.to_owned());
            blobs.push(blob.to_owned());
        }
        if paths.is_empty() {
            return Ok(true);
        }
        let hashed = self
            .runner
            .read(toplevel)
            .args(["hash-object", "--stdin-paths"])
            .stdin(format!("{}\n", paths.join("\n")).into_bytes())
            .cancel_token(cancel)
            .run()?;
        let now: Vec<String> = String::from_utf8_lossy(&hashed.stdout)
            .lines()
            .map(str::to_owned)
            .collect();
        Ok(now == blobs)
    }

    /// Runs a `--quiet` diff: true when it found no difference (exit 0),
    /// false when it did (exit 1).
    fn same(&self, toplevel: &Path, args: &[&str], cancel: &CancelToken) -> Result<bool, GitError> {
        match self
            .runner
            .read(toplevel)
            .args(args)
            .cancel_token(cancel)
            .run()
        {
            Ok(_) => Ok(true),
            Err(err) if err.exit_code == Some(1) => Ok(false),
            Err(err) => Err(err),
        }
    }
}
