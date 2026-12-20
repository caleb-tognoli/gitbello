//! UTF-16 files diffed as text (see [`crate::diff::encoding`]): git calls
//! them binary, so their sides are read, decoded to UTF-8, written to a
//! temporary folder and diffed there with `git diff --no-index`.

use std::fs; // fs: local (only on lines marked so)
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use std::io::Read;

use super::{CliBackend, GitBackend};
use crate::diff::encoding::{self, is_null_oid};
use crate::diff::{parse_diff, DiffTarget, FileDiff};
use crate::git::{CancelToken, GitError, GitErrorKind};

/// A temporary folder for the decoded sides, removed when dropped.
struct DecodedDir(PathBuf);

impl Drop for DecodedDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0); // fs: local temp folder
    }
}

fn io_error(what: &Path, err: &std::io::Error) -> GitError {
    GitError::new(
        format!("write {}", what.display()),
        GitErrorKind::Io,
        err.to_string(),
    )
}

/// One side's bytes: `Ok(None)` when the side does not exist, `Err(())`
/// when it cannot be read whole (too large, gone).
type Side = Result<Option<Vec<u8>>, ()>;

impl CliBackend {
    /// `diff` (which git found binary) diffed as text when a side is UTF-16
    /// (see [`encoding::decode_sides`]); `None` when it stays binary. The
    /// header (paths, blob ids, modes) stays git's, so the old side's lines
    /// between the hunks are read from the real blob.
    pub(super) fn decoded_diff(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        diff: &FileDiff,
        limit: Option<usize>,
        ignore_whitespace: bool,
        cancel: &CancelToken,
    ) -> Result<Option<FileDiff>, GitError> {
        let limit = limit.unwrap_or(usize::MAX);
        let blob = |oid: Option<&str>| -> Result<Side, GitError> {
            match oid.filter(|o| !is_null_oid(o)) {
                None => Ok(Ok(None)),
                Some(oid) => Ok(self.blob(toplevel, oid, limit, cancel)?.map(Some).ok_or(())),
            }
        };
        let old = if diff.header.new_file {
            Ok(None)
        } else {
            blob(diff.header.old_oid.as_deref())?
        };
        let new = if diff.header.deleted_file {
            Ok(None)
        } else if target.kind.reads_working_tree() {
            let file = toplevel.join(&target.path);
            match crate::files::metadata(&file) {
                Ok(meta) if meta.len <= limit as u64 => {
                    crate::files::read(&file).map(Some).map_err(|_| ())
                }
                _ => Err(()),
            }
        } else {
            blob(diff.header.new_oid.as_deref())?
        };
        let (Ok(old), Ok(new)) = (old, new) else {
            return Ok(None);
        };
        let Some((old_text, new_text, decoded)) =
            encoding::decode_sides(old.as_deref(), new.as_deref())
        else {
            return Ok(None);
        };
        let Some(text_diff) = self.diff_texts(
            toplevel,
            &encoding::side_file_name(&target.path),
            &old_text,
            &new_text,
            ignore_whitespace,
            limit,
            cancel,
        )?
        else {
            return Ok(None);
        };
        Ok(Some(text_diff.with_header(diff.header.clone(), decoded)))
    }

    /// `git diff --no-index` of two texts written to a temporary folder;
    /// `None` when the output passes `limit` or the read was cancelled.
    #[allow(clippy::too_many_arguments)]
    fn diff_texts(
        &self,
        toplevel: &Path,
        name: &str,
        old: &[u8],
        new: &[u8],
        ignore_whitespace: bool,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Option<FileDiff>, GitError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = DecodedDir(std::env::temp_dir().join(format!(
            "gitbello-decoded-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        let (old_path, new_path) = (dir.0.join("a").join(name), dir.0.join("b").join(name));
        for (path, text) in [(&old_path, old), (&new_path, new)] {
            if let Some(parent) = path.parent() {
                // fs: local temp folder
                fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
            }
            fs::write(path, text).map_err(|e| io_error(path, &e))?; // fs: local temp folder
        }
        // The sides are compared byte for byte: git took the file for
        // binary, so no end-of-line conversion applied to it either.
        // The texts are in memory: for a repository on an SSH host they are
        // written and diffed here, not sent to the host.
        let cwd = if crate::files::is_remote(toplevel) {
            dir.0.clone()
        } else {
            toplevel.to_path_buf()
        };
        let mut cmd = self.runner.read(&cwd).args([
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.safecrlf=false",
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--unified=3",
        ]);
        if ignore_whitespace {
            cmd = cmd.arg("-w");
        }
        cmd = cmd.args(self.algorithm(toplevel, cancel).arg());
        let mut stream = cmd.arg("--").arg(&old_path).arg(&new_path).stream()?;
        let command = stream.command().to_owned();
        let mut output = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            if cancel.is_cancelled() {
                stream.kill();
                let _ = stream.finish();
                return Ok(None);
            }
            let n = stream
                .read(&mut chunk)
                .map_err(|err| GitError::new(&command, GitErrorKind::Io, err.to_string()))?;
            if n == 0 {
                break;
            }
            output.extend_from_slice(&chunk[..n]);
            if output.len() > limit {
                stream.kill();
                let _ = stream.finish();
                return Ok(None);
            }
        }
        match stream.finish() {
            // `--no-index` exits with 1 when the texts differ.
            Err(err) if err.exit_code != Some(1) => return Err(err),
            _ => {}
        }
        parse_diff(&output)
            .map(Some)
            .map_err(|e| super::unexpected(&[command.as_str()], e))
    }
}
