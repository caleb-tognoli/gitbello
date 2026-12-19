//! Line history's git read: `git log -L` streamed into [`LineCommit`]s.

use std::io::Read;
use std::path::Path;

use super::{unexpected, CliBackend, GitBackend};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::line_log::{LineCommit, LineLogSplitter, LineRange, LINE_LOG_ARGS};
use crate::repo::ParseError;

const READ_CHUNK: usize = 64 * 1024;

impl CliBackend {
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
