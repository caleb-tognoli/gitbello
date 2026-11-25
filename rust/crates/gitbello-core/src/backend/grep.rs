//! Search in repo's git read: `git grep` over the working copy or a
//! commit's tree, streamed.

use std::io::Read;
use std::path::Path;

use super::{unexpected, CliBackend};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::search::{GrepParser, GrepRecord, SearchQuery, GREP_ARGS, GREP_CONFIG};

const READ_CHUNK: usize = 64 * 1024;

impl CliBackend {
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
        let rev = match query.rev.as_deref().map(str::trim) {
            // A revision never reaches git as a flag.
            Some(rev) if rev.is_empty() || rev.starts_with('-') => {
                return Err(GitError::new(
                    format!("grep {rev}"),
                    GitErrorKind::UnknownRevision,
                    format!("unknown revision `{rev}`"),
                ));
            }
            rev => rev,
        };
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
