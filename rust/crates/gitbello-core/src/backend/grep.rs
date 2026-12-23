//! Search in repo's git read: `git grep` over the working copy or a
//! commit's tree, streamed.

use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use super::{unexpected, CliBackend};
use crate::code_intel::TreeVersion;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::search::{
    pcre_prefilter_safe, GrepParser, GrepRecord, SearchQuery, GREP_ARGS, GREP_CONFIG,
};

const READ_CHUNK: usize = 64 * 1024;

/// The commit `query` searches (`None` for the working copy), never one
/// that would reach git as a flag.
fn searched_rev(query: &SearchQuery) -> Result<Option<&str>, GitError> {
    query.rev.as_deref().map(checked).transpose()
}

/// The mode git gives a submodule's entry in a tree.
const GITLINK_MODE: &[u8] = b"160000";

/// `rev`, unless it would reach git as a flag.
fn checked(rev: &str) -> Result<&str, GitError> {
    let rev = rev.trim();
    if rev.is_empty() || rev.starts_with('-') {
        return Err(GitError::new(
            format!("grep {rev}"),
            GitErrorKind::UnknownRevision,
            format!("unknown revision `{rev}`"),
        ));
    }
    Ok(rev)
}

impl CliBackend {
    /// The files of `version` that have `word` (`git grep -l -w`).
    pub(super) fn files_with_word(
        &self,
        toplevel: &Path,
        version: &TreeVersion,
        word: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let mut cmd = self.runner.read(toplevel);
        for setting in GREP_CONFIG {
            cmd = cmd.args(["-c", setting]);
        }
        cmd = cmd.args(["grep", "--color=never", "-l", "-z", "-I", "-F", "-w"]);
        let mut prefix = String::new();
        cmd = match version {
            TreeVersion::Working => cmd.args(["--untracked", "-e"]).arg(word),
            TreeVersion::Index => cmd.args(["--cached", "-e"]).arg(word),
            TreeVersion::Rev(rev) => {
                let rev = checked(rev)?;
                prefix = format!("{rev}:");
                cmd.arg("-e").arg(word).arg(rev)
            }
        };
        match cmd.arg("--").cancel_token(cancel).run() {
            Ok(out) => Ok(out
                .stdout
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .map(|p| {
                    let path = String::from_utf8_lossy(p);
                    path.strip_prefix(&prefix).unwrap_or(&path).to_owned()
                })
                .collect()),
            // Nothing matched.
            Err(err) if err.exit_code == Some(1) && err.stderr.trim().is_empty() => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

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
            let out = cmd
                .arg("--")
                .args(query.listing_pathspecs())
                .cancel_token(cancel)
                .run()?;
            return Ok(out
                .stdout
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .collect());
        };
        Ok(self
            .search_tree_files(toplevel, rev, &query.pathspecs(), cancel)?
            .into_iter()
            .map(|(path, _)| path)
            .collect())
    }

    /// The files of `rev`'s tree that `pathspecs` name (submodules left
    /// out): each one's path and blob, in path order.
    fn search_tree_files(
        &self,
        toplevel: &Path,
        rev: &str,
        pathspecs: &[String],
        cancel: &CancelToken,
    ) -> Result<Vec<(String, String)>, GitError> {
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
            .args(pathspecs)
            .cancel_token(cancel)
            .run()?;
        // `:000000 <mode> <oid> <oid> A\0<path>\0` per file.
        let mut files = Vec::new();
        let mut fields = out.stdout.split(|&b| b == 0);
        while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
            let mut meta = meta.split(|&b| b == b' ');
            let mode = meta.nth(1).unwrap_or_default();
            let oid = meta.nth(1).unwrap_or_default();
            if mode != GITLINK_MODE && !path.is_empty() && !oid.is_empty() {
                files.push((
                    String::from_utf8_lossy(path).into_owned(),
                    String::from_utf8_lossy(oid).into_owned(),
                ));
            }
        }
        Ok(files)
    }

    /// The files of `rev` that `git grep -P` finds `query`'s pattern in,
    /// when that cannot leave out a file the Rust matcher would match
    /// ([`pcre_prefilter_safe`]); `None` when it can, or git has no PCRE
    /// or refuses the pattern.
    fn pcre_files(
        &self,
        toplevel: &Path,
        rev: &str,
        query: &SearchQuery,
        cancel: &CancelToken,
    ) -> Result<Option<HashSet<String>>, GitError> {
        if !pcre_prefilter_safe(query) {
            return Ok(None);
        }
        let out = self
            .runner
            .read(toplevel)
            .args(["grep", "-P", "-l", "-z", "-I", "-e"])
            .arg(&query.text)
            .arg(rev)
            .arg("--")
            .args(query.pathspecs())
            .cancel_token(cancel)
            .run();
        let prefix = format!("{rev}:");
        match out {
            Ok(out) => Ok(Some(
                out.stdout
                    .split(|&b| b == 0)
                    .filter(|p| !p.is_empty())
                    .map(|p| {
                        let path = String::from_utf8_lossy(p);
                        path.strip_prefix(&prefix).unwrap_or(&path).to_owned()
                    })
                    .collect(),
            )),
            // Nothing matched.
            Err(err) if err.exit_code == Some(1) && err.stderr.trim().is_empty() => {
                Ok(Some(HashSet::new()))
            }
            Err(err) if err.kind == GitErrorKind::Cancelled => Err(err),
            // No PCRE in this git, or a pattern it reads otherwise.
            Err(_) => Ok(None),
        }
    }

    /// The blobs a Regex search of a commit reads: each file of its tree
    /// the filter names (narrowed by [`Self::pcre_files`] when it can),
    /// streamed in path order through one `cat-file --batch`.
    pub(super) fn stream_search_blobs(
        &self,
        toplevel: &Path,
        query: &SearchQuery,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(String, Vec<u8>) -> bool,
    ) -> Result<(), GitError> {
        let Some(rev) = searched_rev(query)? else {
            return Ok(());
        };
        let mut files = self.search_tree_files(toplevel, rev, &query.pathspecs(), cancel)?;
        if let Some(found) = self.pcre_files(toplevel, rev, query, cancel)? {
            files.retain(|(path, _)| found.contains(path));
        }
        if files.is_empty() {
            return Ok(());
        }
        let mut input = String::with_capacity(files.len() * 41);
        for (_, oid) in &files {
            input.push_str(oid);
            input.push('\n');
        }
        let mut stream = self
            .runner
            .read(toplevel)
            .args(["cat-file", "--batch"])
            .stdin(input)
            .stream()?;
        let command = stream.command().to_owned();
        let mut batch = BlobBatch::default();
        let mut next = files.into_iter();
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            if cancel.is_cancelled() {
                stream.kill();
                let _ = stream.finish();
                return Err(GitError::new(
                    &command,
                    GitErrorKind::Cancelled,
                    "cancelled",
                ));
            }
            let n = match stream.read(&mut buf) {
                Ok(n) => n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(GitError::new(&command, GitErrorKind::Io, err.to_string())),
            };
            if n == 0 {
                break;
            }
            let mut stopped = false;
            let fed = batch.feed(&buf[..n], &mut |blob| {
                let Some((path, _)) = next.next() else {
                    return false;
                };
                if let Some(bytes) = blob {
                    if !sink(path, bytes) {
                        stopped = true;
                        return false;
                    }
                }
                true
            });
            if stopped {
                stream.kill();
                let _ = stream.finish();
                return Ok(());
            }
            if let Err(detail) = fed {
                stream.kill();
                let _ = stream.finish();
                return Err(GitError::new(
                    command,
                    GitErrorKind::UnexpectedOutput,
                    detail,
                ));
            }
        }
        stream.finish()
    }

    pub(super) fn stream_grep(
        &self,
        toplevel: &Path,
        query: &SearchQuery,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(GrepRecord) -> bool,
    ) -> Result<(), GitError> {
        if query.text.is_empty() {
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

/// Reads `cat-file --batch` output across chunks: `<oid> blob <size>\n`,
/// the bytes and a newline per object, or `<oid> missing\n`.
#[derive(Debug, Default)]
struct BlobBatch {
    pending: Vec<u8>,
}

impl BlobBatch {
    /// Hands each whole object to `sink` (`None` for one that is missing or
    /// not a blob) until it returns false.
    fn feed(
        &mut self,
        chunk: &[u8],
        sink: &mut dyn FnMut(Option<Vec<u8>>) -> bool,
    ) -> Result<(), String> {
        self.pending.extend_from_slice(chunk);
        let mut at = 0;
        loop {
            let rest = &self.pending[at..];
            let Some(end) = rest.iter().position(|&b| b == b'\n') else {
                break;
            };
            let header = String::from_utf8_lossy(&rest[..end]).into_owned();
            let fields: Vec<&str> = header.split(' ').collect();
            let size = match fields.as_slice() {
                [_, _, size] => size
                    .parse::<usize>()
                    .map_err(|_| format!("cat-file header `{header}`"))?,
                // `<oid> missing` (or `ambiguous`).
                _ => {
                    at += end + 1;
                    if !sink(None) {
                        return Ok(());
                    }
                    continue;
                }
            };
            // The bytes and their newline.
            if rest.len() < end + 1 + size + 1 {
                break;
            }
            let body = rest[end + 1..end + 1 + size].to_vec();
            let blob = fields[1] == "blob";
            at += end + 1 + size + 1;
            if !sink(blob.then_some(body)) {
                return Ok(());
            }
        }
        self.pending.drain(..at);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_batch_objects_across_chunks() {
        let output = b"aaa blob 3\nab\n\nbbb missing\nccc tree 2\nxy\nddd blob 0\n\n";
        let mut batch = BlobBatch::default();
        let mut out: Vec<Option<Vec<u8>>> = Vec::new();
        for chunk in output.chunks(4) {
            batch
                .feed(chunk, &mut |blob| {
                    out.push(blob);
                    true
                })
                .unwrap();
        }
        assert_eq!(out, [Some(b"ab\n".to_vec()), None, None, Some(Vec::new())]);
        assert!(BlobBatch::default()
            .feed(b"x blob y\n", &mut |_| true)
            .is_err());
    }
}
