//! Search in repo's git read: `git grep` over the working copy or a
//! commit's tree, streamed.

use std::io::Read;
use std::path::Path;

use super::{unexpected, CliBackend};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::search::{GrepParser, GrepRecord, SearchQuery, GREP_ARGS, GREP_CONFIG};

const READ_CHUNK: usize = 64 * 1024;

/// The commit `query` searches (`None` for the working copy), never one
/// that would reach git as a flag.
fn searched_rev(query: &SearchQuery) -> Result<Option<&str>, GitError> {
    match query.rev.as_deref().map(str::trim) {
        Some(rev) if rev.is_empty() || rev.starts_with('-') => Err(GitError::new(
            format!("grep {rev}"),
            GitErrorKind::UnknownRevision,
            format!("unknown revision `{rev}`"),
        )),
        rev => Ok(rev),
    }
}

/// The mode git gives a submodule's entry in a tree.
const GITLINK_MODE: &[u8] = b"160000";

impl CliBackend {
    /// The paths of the files `query` searches by name: the working copy's
    /// tracked and untracked files (ignored ones too with `ignored`; a
    /// deleted file may still be listed), or the files of `query.rev`'s
    /// tree (submodules left out), through the same path filter as the
    /// content search.
    pub(super) fn list_search_paths(
        &self,
        toplevel: &Path,
        query: &SearchQuery,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let rev = searched_rev(query)?;
        let pathspecs = query.pathspecs();
        let Some(rev) = rev else {
            let mut cmd = self.runner.read(toplevel).args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--deduplicate",
            ]);
            if !query.ignored {
                cmd = cmd.arg("--exclude-standard");
            }
            let out = cmd.arg("--").args(&pathspecs).cancel_token(cancel).run()?;
            return Ok(out
                .stdout
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .collect());
        };
        // `ls-tree` takes no pathspec magic or globs; a diff from the empty
        // tree lists the same files and takes the filter as grep does.
        let empty = self.empty_tree(toplevel, cancel)?;
        let out = self
            .runner
            .read(toplevel)
            .args([
                "diff-tree",
                "-r",
                "-z",
                "--raw",
                "--no-renames",
                "--no-commit-id",
            ])
            .arg(&empty)
            .arg(rev)
            .arg("--")
            .args(&pathspecs)
            .cancel_token(cancel)
            .run()?;
        // `:000000 <mode> <oid> <oid> A\0<path>\0` per file.
        let mut paths = Vec::new();
        let mut fields = out.stdout.split(|&b| b == 0);
        while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
            let mode = meta.split(|&b| b == b' ').nth(1).unwrap_or_default();
            if mode != GITLINK_MODE && !path.is_empty() {
                paths.push(String::from_utf8_lossy(path).into_owned());
            }
        }
        Ok(paths)
    }

    pub(super) fn stream_grep(
        &self,
        toplevel: &Path,
        query: &SearchQuery,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(GrepRecord) -> bool,
    ) -> Result<(), GitError> {
        if query.is_empty() {
            return Ok(());
        }
        let rev = searched_rev(query)?;
        let mut cmd = self.runner.read(toplevel);
        for setting in GREP_CONFIG {
            cmd = cmd.args(["-c", setting]);
        }
        cmd = cmd.args(GREP_ARGS).args(query.options());
        if let Some(rev) = rev {
            cmd = cmd.arg(rev);
        }
        cmd = cmd.arg("--").args(query.pathspecs());
        let mut stream = cmd.stream()?;
        let command = stream.command().to_owned();
        let mut parser = GrepParser::new(rev);
        let mut buf = vec![0u8; READ_CHUNK];
        let mut stopped = false;
        loop {
            if cancel.is_cancelled() {
                stream.kill();
                return stream.finish();
            }
            let n = match stream.read(&mut buf) {
                Ok(n) => n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(GitError::new(&command, GitErrorKind::Io, err.to_string())),
            };
            let mut keep = |record: GrepRecord| {
                if !stopped && !sink(record) {
                    stopped = true;
                }
            };
            let parsed = if n == 0 {
                std::mem::take(&mut parser).finish(&mut keep)
            } else {
                parser.feed(&buf[..n], &mut keep)
            };
            if let Err(err) = parsed {
                stream.kill();
                return Err(unexpected(&[command.as_str()], err));
            }
            if stopped {
                // Enough matches: the rest is not read.
                stream.kill();
                let _ = stream.finish();
                return Ok(());
            }
            if n == 0 {
                break;
            }
        }
        match stream.finish() {
            // Nothing matched.
            Err(err) if err.exit_code == Some(1) && err.stderr.trim().is_empty() => Ok(()),
            other => other,
        }
    }
}
