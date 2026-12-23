//! Line history: the commits that changed some lines of a file, for the
//! panel under a view's diff ([`crate::line_log`]). One per view of a
//! worktree: a new request in a view supersedes its last, and closing it
//! cancels its read.
//!
//! A history of the working copy's lines follows them: after a status
//! refresh that finds HEAD or the file changed it is read again from where
//! the lines are now, its rows staying until the new ones are there. One
//! that is held (its panel is not on screen) waits until it is released.

use super::blame::{common_dir, working_stamp, WorkingStamp};
use super::*;
use crate::line_log::{
    compare_entries, read_line_history, reread_line_history, LineDiff, LineEntry, LineHistory,
    LineHistoryRequest, LineRange, LineSource,
};

pub const LINE_HISTORY_JOB_LABEL: &str = "line history";

/// A view's line history.
#[derive(Debug)]
pub struct LineHistoryState {
    /// What was asked, with the lines where the last read found them.
    request: LineHistoryRequest,
    /// The read that runs.
    job: Option<JobId>,
    /// The last rows read; the lines' last ones once they are gone.
    history: Option<LineHistory>,
    error: Option<GitError>,
    /// The lines are gone from the working copy.
    gone: bool,
    /// HEAD and the file at the last read; `None` for a commit's version,
    /// which never changes.
    stamp: Option<WorkingStamp>,
    /// Something changed since the last read.
    stale: bool,
    held: bool,
    shown: Option<Arc<LineDiff>>,
}

impl LineHistoryState {
    pub fn request(&self) -> &LineHistoryRequest {
        &self.request
    }

    /// Whether the first rows are still being read.
    pub fn is_loading(&self) -> bool {
        self.history.is_none() && self.error.is_none()
    }

    /// The rows, once read; the previous ones while they are read again.
    pub fn history(&self) -> Option<&LineHistory> {
        self.history.as_ref()
    }

    pub fn error(&self) -> Option<&GitError> {
        self.error.as_ref()
    }

    /// Whether the lines were deleted from the working copy since: the rows
    /// are those they had last.
    pub fn is_gone(&self) -> bool {
        self.gone
    }

    fn entry(&self, oid: &str) -> Option<&LineEntry> {
        self.history.as_ref()?.entries.iter().find(|e| e.oid == oid)
    }

    /// The change [`Runtime::show_line_change`] picked.
    pub fn shown(&self) -> Option<&Arc<LineDiff>> {
        self.shown.as_ref()
    }

    fn read(&mut self, scheduler: &JobScheduler, key: &Path, toplevel: PathBuf) -> JobId {
        if let Some(job) = self.job.take() {
            scheduler.cancel(job);
        }
        self.stale = false;
        let request = self.request.clone();
        // The texts are shared, the rows are not needed.
        let last = self.history.as_ref().map(|h| LineHistory {
            entries: Vec::new(),
            skipped: 0,
            range: h.range,
            working: h.working.clone(),
        });
        let job = scheduler.submit(JobSpec::read(key, LINE_HISTORY_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            match &last {
                Some(last) => reread_line_history(backend, &toplevel, &request, last, cancel),
                None => read_line_history(backend, &toplevel, &request, cancel),
            }
            .map(|history| JobOutput::LineHistory(Box::new(history)))
        }));
        self.job = Some(job);
        job
    }

    /// Takes what a read found.
    fn take(&mut self, read: LineHistory) {
        self.error = None;
        self.gone = read.range.is_none();
        if self.gone && self.history.is_some() {
            return;
        }
        if let Some(range) = read.range {
            self.request.range = range;
            if self.request.source == LineSource::Index {
                self.request.source = LineSource::Working;
            }
        }
        self.history = Some(read);
    }
}

impl RepoState {
    /// The line history of view `view`, opened with
    /// [`Runtime::open_line_history`].
    pub fn line_history(&self, view: &str) -> Option<&LineHistoryState> {
        self.line_histories.get(view)
    }
}

impl Runtime {
    /// Reads the history of lines `range` of `path` as `source` has them, for
    /// view `view`; [`RuntimeEvent::LineHistoryChanged`] follows when it
    /// starts and whenever its rows change. The history the view already has
    /// is kept when it is of the same lines and has no error.
    pub fn open_line_history(
        &mut self,
        key: &Path,
        view: &str,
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
            skips_from: common_dir(state),
        };
        let mut held = false;
        if let Some(open) = state.line_histories.get(view) {
            if open.request == request && open.error.is_none() && !open.gone {
                return None;
            }
            held = open.held;
            if let Some(job) = open.job {
                self.scheduler.cancel(job);
            }
        }
        let follows = !matches!(request.source, LineSource::Commit(_));
        let mut opened = LineHistoryState {
            stamp: follows.then(|| working_stamp(state, &request.path)),
            request,
            job: None,
            history: None,
            error: None,
            gone: false,
            stale: false,
            held,
            shown: None,
        };
        let job = opened.read(&self.scheduler, key, toplevel);
        state.line_histories.insert(view.to_owned(), opened);
        self.pending.push(RuntimeEvent::LineHistoryChanged {
            repo: key.to_path_buf(),
            view: view.to_owned(),
        });
        Some(job)
    }

    /// Ends a view's line history; its read is cancelled.
    pub fn close_line_history(&mut self, key: &Path, view: &str) {
        let open = self
            .repos
            .get_mut(key)
            .and_then(|s| s.line_histories.remove(view));
        if let Some(job) = open.and_then(|o| o.job) {
            self.scheduler.cancel(job);
        }
    }

    /// Holds a view's line history while it is not on screen: it is read
    /// again for what changed meanwhile once released.
    pub fn hold_line_history(&mut self, key: &Path, view: &str, held: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if let Some(open) = state.line_histories.get_mut(view) {
            open.held = held;
        }
        reread_stale(&self.scheduler, state);
    }

    /// Picks the change to draw in a view's line history: `newer`'s to the
    /// lines, or with `older` how they changed from its version to
    /// `newer`'s. Rows are named by hash, the uncommitted changes by `""`.
    /// `None` (and nothing to draw) when a row is not there.
    pub fn show_line_change(
        &mut self,
        key: &Path,
        view: &str,
        newer: &str,
        older: Option<&str>,
    ) -> Option<Arc<LineDiff>> {
        let open = self.repos.get_mut(key)?.line_histories.get_mut(view)?;
        let shown = open.entry(newer).and_then(|newer| match older {
            None => Some(newer.diff.clone()),
            Some(older) => open
                .entry(older)
                .map(|older| Arc::new(compare_entries(newer, older))),
        });
        open.shown = shown.clone();
        shown
    }
}

/// Reads the line histories again that are stale and on screen, once their
/// first rows are there.
fn reread_stale(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let views: Vec<String> = state
        .line_histories
        .iter()
        .filter(|(_, open)| open.stale && !open.held && !open.is_loading())
        .map(|(view, _)| view.clone())
        .collect();
    for view in views {
        let path = state.line_histories[&view].request.path.clone();
        let stamp = working_stamp(state, &path);
        if let Some(open) = state.line_histories.get_mut(&view) {
            if open.stamp.is_some() {
                open.stamp = Some(stamp);
            }
            open.read(scheduler, &state.key, toplevel.clone());
        }
    }
}

/// After a status refresh: the histories of working-copy lines whose HEAD
/// or file changed are read again.
pub(super) fn line_histories_after_status(scheduler: &JobScheduler, state: &mut RepoState) {
    let changed: Vec<String> = state
        .line_histories
        .iter()
        .filter(|(_, open)| {
            open.stamp
                .as_ref()
                .is_some_and(|stamp| *stamp != working_stamp(state, &open.request.path))
        })
        .map(|(view, _)| view.clone())
        .collect();
    for view in changed {
        if let Some(open) = state.line_histories.get_mut(&view) {
            open.stale = true;
        }
    }
    reread_stale(scheduler, state);
}

/// After the commits blame skips changed: every history leaves other rows
/// out.
pub(super) fn line_histories_after_skip(scheduler: &JobScheduler, state: &mut RepoState) {
    for open in state.line_histories.values_mut() {
        open.stale = true;
    }
    reread_stale(scheduler, state);
}

/// Stores what a line history's job read.
pub(super) fn apply_line_history(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let Some((view, open)) = state
        .line_histories
        .iter_mut()
        .find(|(_, h)| h.job == Some(job))
    else {
        return;
    };
    let view = view.clone();
    let mut ended = false;
    match kind {
        EventKind::Finished(Ok(JobOutput::LineHistory(history))) => open.take(*history),
        EventKind::Finished(Err(err)) => open.error = Some(err),
        EventKind::Finished(Ok(_)) => {
            open.error = Some(GitError::new(
                "log -L",
                GitErrorKind::UnexpectedOutput,
                "unexpected job output",
            ));
        }
        EventKind::Cancelled => ended = open.history.is_none(),
        EventKind::Started | EventKind::Progress(_) => return,
    }
    open.job = None;
    if ended {
        state.line_histories.remove(&view);
    }
    out.push(RuntimeEvent::LineHistoryChanged {
        repo: repo.to_path_buf(),
        view,
    });
    line_histories_after_status(scheduler, state);
}
