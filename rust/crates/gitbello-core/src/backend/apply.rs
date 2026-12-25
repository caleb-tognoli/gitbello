//! Apply patch's git calls (see [`crate::apply_patch`]): `git apply --check`
//! (and `--3way --check` when that fails), `git apply [--3way]`,
//! `git am --3way`, and the index entries a working-copy apply saves so its
//! Undo can put them back.

use std::path::{Path, PathBuf};

use super::{CliBackend, GitBackend};
use crate::apply_patch::{parse_apply_errors, parse_three_way_conflicts, ApplyCheck};
use crate::changes::IndexEntry;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::repo::git_path;

/// The index entries (stage 0) of some paths, saved before a change (paths
/// without one have none: putting it back removes them from the index).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IndexBackup {
    pub paths: Vec<PathBuf>,
    pub entries: Vec<IndexEntry>,
}

impl CliBackend {
    pub(super) fn check_patch_impl(
        &self,
        toplevel: &Path,
        patch: &[u8],
        cancel: &CancelToken,
    ) -> Result<ApplyCheck, GitError> {
        let run = |three_way: bool| {
            let mut cmd = self.runner.read(toplevel).arg("apply");
            if three_way {
                cmd = cmd.arg("--3way");
            }
            cmd.args(["--check", "-"])
                .stdin(patch.to_vec())
                .cancel_token(cancel)
                .run()
        };
        let err = match run(false) {
            Ok(_) => return Ok(ApplyCheck::default()),
            Err(err) if refused(&err) => err,
            Err(err) => return Err(err),
        };
        let (failing, error) = parse_apply_errors(&err.stderr);
        let error = match (&error, failing.is_empty()) {
            // Refused without a reason we know: keep git's words.
            (None, true) => Some(err.stderr.trim().to_owned()),
            _ => error,
        };
        let three_way = match run(true) {
            Ok(out) => Some(parse_three_way_conflicts(&format!(
                "{}\n{}",
                out.stderr,
                out.stdout_text()
            ))),
            Err(err) if refused(&err) => None,
            Err(err) => return Err(err),
        };
        Ok(ApplyCheck {
            failing,
            error,
            three_way,
        })
    }

    pub(super) fn apply_patch_file_impl(
        &self,
        toplevel: &Path,
        patch: &[u8],
        three_way: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let mut cmd = self.runner.write(toplevel).arg("apply");
        if three_way {
            cmd = cmd.arg("--3way");
        }
        match cmd
            .arg("-")
            .stdin(patch.to_vec())
            .cancel_token(cancel)
            .run()
        {
            Ok(_) => Ok(()),
            // Applied, with conflicts left for the resolver.
            Err(err)
                if three_way
                    && err.exit_code == Some(1)
                    && !parse_three_way_conflicts(&err.stderr).is_empty() =>
            {
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    pub(super) fn apply_mailbox_impl(
        &self,
        toplevel: &Path,
        patch: &[u8],
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        let result = self
            .runner
            .write(toplevel)
            .args(["am", "--3way"])
            .stdin(patch.to_vec())
            .cancel_token(cancel)
            .run();
        let err = match result {
            Ok(_) => return Ok(false),
            Err(err) => err,
        };
        let applying = self.git_path(toplevel, "rebase-apply/applying", cancel)?;
        if !crate::files::exists(&applying) {
            return Err(err);
        }
        // A dirty index stops git am before its first patch, yet leaves its
        // state behind: clear it so no operation shows.
        let dirty = self.git_path(toplevel, "rebase-apply/dirtyindex", cancel)?;
        if crate::files::exists(&dirty) {
            let _ = self
                .runner
                .write(toplevel)
                .args(["am", "--abort"])
                .cancel_token(&CancelToken::new())
                .run();
            return Err(err);
        }
        // Stopped at a patch: the operation banner takes over.
        Ok(true)
    }

    /// Where the `git am` in progress started (`ORIG_HEAD`, which it sets).
    pub(super) fn mailbox_start(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        if !crate::files::exists(self.git_path(toplevel, "rebase-apply/applying", cancel)?) {
            return Ok(None);
        }
        self.resolve(toplevel, "ORIG_HEAD", cancel)
    }

    pub(super) fn backup_index_impl(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<IndexBackup, GitError> {
        if paths.is_empty() {
            return Ok(IndexBackup::default());
        }
        // Read whole and filtered here: ls-files takes no pathspecs on stdin.
        let out = self.read(toplevel, &["ls-files", "-s", "-z"], cancel)?;
        let entries = out
            .stdout
            .split(|&b| b == 0)
            .filter(|r| !r.is_empty())
            .filter_map(parse_index_entry)
            .filter(|(stage, entry)| *stage == 0 && paths.contains(&entry.path))
            .map(|(_, entry)| entry)
            .collect();
        Ok(IndexBackup {
            paths: paths.to_vec(),
            entries,
        })
    }

    pub(super) fn restore_index_impl(
        &self,
        toplevel: &Path,
        backup: &IndexBackup,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if backup.paths.is_empty() {
            return Ok(());
        }
        // One `--index-info` run (one lock): a mode-0 line drops every stage
        // of a path, then its stage-0 entry, if it had one, goes back.
        // The null id in the repository's hash (SHA-1 unless an entry says).
        let width = backup.entries.first().map_or(40, |e| e.oid.len());
        let null_oid = "0".repeat(width);
        let mut input = Vec::new();
        let mut line = |mode: &str, oid: &str, path: &Path| {
            input.extend_from_slice(format!("{mode} {oid}\t").as_bytes());
            input.extend_from_slice(path.to_string_lossy().replace('\\', "/").as_bytes());
            input.push(0);
        };
        for path in &backup.paths {
            line("0", &null_oid, path);
        }
        for entry in &backup.entries {
            line(&entry.mode, &entry.oid, &entry.path);
        }
        self.runner
            .write(toplevel)
            .args(["update-index", "-z", "--index-info"])
            .stdin(input)
            .cancel_token(cancel)
            .run()?;
        // Entries written that way carry no stat data, so the files look
        // changed to `git apply --index` (and `--3way`) until refreshed.
        self.runner
            .write(toplevel)
            // `--unmerged`: a conflicted file elsewhere is no error.
            .args([
                "update-index",
                "-q",
                "--unmerged",
                "--ignore-submodules",
                "--refresh",
            ])
            .cancel_token(cancel)
            .run()
            .map(drop)
    }
}

/// git refused (exited with an error) rather than failing to run.
fn refused(err: &GitError) -> bool {
    err.exit_code.is_some() && err.kind != GitErrorKind::Cancelled
}

/// `<mode> <oid> <stage>\t<path>`: the stage and the entry.
fn parse_index_entry(record: &[u8]) -> Option<(u8, IndexEntry)> {
    let tab = record.iter().position(|&b| b == b'\t')?;
    let meta = std::str::from_utf8(&record[..tab]).ok()?;
    let mut fields = meta.split(' ');
    let mode = fields.next()?.to_owned();
    let oid = fields.next()?.to_owned();
    let stage = fields.next()?.parse().ok()?;
    let path = git_path(&record[tab + 1..]);
    Some((stage, IndexEntry { mode, oid, path }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_entries_parse() {
        assert_eq!(
            parse_index_entry(b"100644 abc123 0\tdir/a b.txt"),
            Some((
                0,
                IndexEntry {
                    mode: "100644".into(),
                    oid: "abc123".into(),
                    path: PathBuf::from("dir/a b.txt"),
                }
            ))
        );
        assert_eq!(parse_index_entry(b"garbage"), None);
    }
}
