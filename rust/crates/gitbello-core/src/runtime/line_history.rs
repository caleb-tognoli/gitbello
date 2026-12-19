//! Line history: the commits that changed some lines of a file, read for
//! the popover File history opens on a blame line or a diff's lines
//! ([`crate::line_log`]). One per worktree; a new request supersedes the
//! last, and closing it cancels its read.

use super::*;
use crate::line_log::{read_line_history, LineHistory, LineHistoryRequest, LineRange, LineSource};

pub const LINE_HISTORY_JOB_LABEL: &str = "line history";

/// A line history being read, or read.
#[derive(Debug)]
pub struct LineHistoryState {
    request: LineHistoryRequest,
    job: JobId,
    result: Option<Result<LineHistory, GitError>>,
}

impl LineHistoryState {
    pub fn request(&self) -> &LineHistoryRequest {
        &self.request
    }

    pub fn is_loading(&self) -> bool {
        self.result.is_none()
    }

    /// The rows, once read.
    pub fn history(&self) -> Option<&LineHistory> {
        self.result.as_ref().and_then(|r| r.as_ref().ok())
    }

    pub fn error(&self) -> Option<&GitError> {
        self.result.as_ref().and_then(|r| r.as_ref().err())
    }
}

impl RepoState {
    /// The line history opened with [`Runtime::open_line_history`].
    pub fn line_history(&self) -> Option<&LineHistoryState> {
        self.line_history.as_ref()
    }
}

impl Runtime {
    /// Reads the history of lines `range` of `path` as `source` has them;
    /// [`RuntimeEvent::LineHistoryChanged`] follows when it starts and when
    /// it is read. The same request read without an error is kept.
    pub fn open_line_history(
        &mut self,
        key: &Path,
        path: PathBuf,
        source: LineSource,
        range: LineRange,
    ) -> Option<JobId> {
        let state = self.repos.get_mut(key).filter(|s| s.is_ready())?;
        let toplevel = state.toplevel.clone()?;
        let request = LineHistoryRequest {
            path,
            source,
            range,
            skips_from: super::blame::common_dir(state),
        };
        if let Some(open) = &state.line_history {
            if open.request == request && open.error().is_none() {
                return None;
            }
            self.scheduler.cancel(open.job);
        }
        let read = request.clone();
        let job = self
            .scheduler
            .submit(JobSpec::read(key, LINE_HISTORY_JOB_LABEL, move |ctx| {
                read_line_history(ctx.backend(), &toplevel, &read, ctx.cancel_token())
                    .map(|history| JobOutput::LineHistory(Box::new(history)))
            }));
        state.line_history = Some(LineHistoryState {
            request,
            job,
            result: None,
        });
        self.pending.push(RuntimeEvent::LineHistoryChanged {
            repo: key.to_path_buf(),
        });
        Some(job)
    }

    /// Ends the line history; its read is cancelled.
    pub fn close_line_history(&mut self, key: &Path) {
        if let Some(open) = self.repos.get_mut(key).and_then(|s| s.line_history.take()) {
            self.scheduler.cancel(open.job);
        }
    }
}

/// Stores what the open line history's job read.
pub(super) fn apply_line_history(
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let Some(open) = state.line_history.as_mut().filter(|h| h.job == job) else {
        return;
    };
    open.result = Some(match kind {
        EventKind::Finished(Ok(JobOutput::LineHistory(history))) => Ok(*history),
        EventKind::Finished(Err(err)) => Err(err),
        EventKind::Finished(Ok(_)) => Err(GitError::new(
            "log -L",
            GitErrorKind::UnexpectedOutput,
            "unexpected job output",
        )),
        EventKind::Cancelled => {
            state.line_history = None;
            out.push(RuntimeEvent::LineHistoryChanged {
                repo: repo.to_path_buf(),
            });
            return;
        }
        EventKind::Started | EventKind::Progress(_) => return,
    });
    out.push(RuntimeEvent::LineHistoryChanged {
        repo: repo.to_path_buf(),
    });
}
