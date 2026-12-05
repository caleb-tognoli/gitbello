//! The line log's git read: `git log -L` streamed into [`LineCommit`]s.

use std::io::Read;
use std::path::Path;

use super::{unexpected, CliBackend, GitBackend};
use crate::diff::{parse_diff, DiffContent, DiffKind, DiffTarget, FileDiff};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::line_log::{hunks_touching, LineCommit, LineLogSplitter, LineRange, LINE_LOG_ARGS};
use crate::repo::ParseError;

const READ_CHUNK: usize = 64 * 1024;

impl CliBackend {
    /// The diffs of [`DiffKind::CommitLines`] and [`DiffKind::HeadLines`].
    pub(super) fn lines_diff(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        limit: Option<usize>,
        cancel: &CancelToken,
    ) -> Result<FileDiff, GitError> {
        match target.kind {
            DiffKind::HeadLines { start, end } => {
                let whole = DiffTarget {
                    kind: DiffKind::Head,
                    ..target.clone()
                };
                let diff = self.diff(toplevel, &whole, limit, cancel)?;
                if diff.content != DiffContent::Text {
                    return Ok(diff);
                }
                Ok(LineRange::new(start, end)
                    .map_or_else(FileDiff::default, |range| hunks_touching(&diff, range)))
            }
            DiffKind::CommitLines { start, end } => {
                let (Some(commit), Some(range)) = (&target.commit, LineRange::new(start, end))
                else {
                    return Err(GitError::new(
                        "diff",
                        GitErrorKind::UnexpectedOutput,
                        "missing commit or lines",
                    ));
                };
                let out = self
                    .runner
                    .read(toplevel)
                    .args(LINE_LOG_ARGS)
                    .args(self.algorithm(toplevel, cancel).arg())
                    .args(["-1", "--format="])
                    .arg(&commit.oid)
                    .arg(range.log_arg(&target.path))
                    .cancel_token(cancel)
                    .run()?;
                if limit.is_some_and(|limit| out.stdout.len() > limit) {
                    return Ok(FileDiff::too_large(out.stdout.len()));
                }
                let start = out.stdout.iter().position(|&b| b != b'\n').unwrap_or(0);
                parse_diff(&out.stdout[start..]).map_err(|err| unexpected(&["log", "-L"], err))
            }
            _ => Err(GitError::new(
                "diff",
                GitErrorKind::UnexpectedOutput,
                "not a line diff",
            )),
        }
    }

    pub(super) fn stream_line_log(
        &self,
        toplevel: &Path,
        start: &str,
        path: &Path,
        range: LineRange,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(LineCommit),
    ) -> Result<(), GitError> {
        let start = start.trim();
        // A revision never reaches git as a flag.
        if start.is_empty() || start.starts_with('-') {
            return Err(GitError::new(
                format!("log {start}"),
                GitErrorKind::UnknownRevision,
                format!("unknown revision `{start}`"),
            ));
        }
        // An unborn branch has no history yet.
        let Some(tip) = self.resolve(toplevel, start, cancel)? else {
            return Ok(());
        };
        let mut stream = self
            .runner
            .read(toplevel)
            .args(LINE_LOG_ARGS)
            .args(self.algorithm(toplevel, cancel).arg())
            .arg(&tip)
            .arg(range.log_arg(path))
            .stream()?;
        let command = stream.command().to_owned();
        let mut splitter = LineLogSplitter::new();
        let mut buf = vec![0u8; READ_CHUNK];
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
            let mut push = |record: &[u8]| -> Result<(), ParseError> {
                sink(LineCommit::parse(record)?);
                Ok(())
            };
            let parsed = if n == 0 {
                std::mem::take(&mut splitter).finish(&mut push)
            } else {
                splitter.feed(&buf[..n], &mut push)
            };
            if let Err(err) = parsed {
                stream.kill();
                return Err(unexpected(&[command.as_str()], err));
            }
            if n == 0 {
                return stream.finish();
            }
        }
    }
}
