//! Definitions: where a name picked in a diff, the blame or Search's preview
//! is defined ([`crate::code_intel`]). Each view of a worktree (`view`, a
//! name the UI gives it) has a stack: a name picked in a definition's own
//! code goes on top, so Back shows the lookup before it as it was, without
//! another search.

use super::*;
use crate::code_intel::{CodeIntel, Heuristics, Lookup, LookupRequest, Origin, TreeVersion};
use crate::draft::Draft;

pub const DEFINITIONS_JOB_LABEL: &str = "definitions";

/// Lookups Back can return to.
const MAX_STACK: usize = 20;

/// A name being looked up, or looked up.
#[derive(Debug)]
pub struct DefinitionsState {
    request: LookupRequest,
    job: JobId,
    result: Option<Result<Lookup, GitError>>,
    selected: usize,
}

impl DefinitionsState {
    pub fn request(&self) -> &LookupRequest {
        &self.request
    }

    pub fn is_loading(&self) -> bool {
        self.result.is_none()
    }

    /// The definitions, once looked up.
    pub fn lookup(&self) -> Option<&Lookup> {
        self.result.as_ref().and_then(|r| r.as_ref().ok())
    }

    pub fn error(&self) -> Option<&GitError> {
        self.result.as_ref().and_then(|r| r.as_ref().err())
    }

    /// The definition whose code shows (0 without any).
    pub fn selected(&self) -> usize {
        self.selected
    }
}

impl RepoState {
    /// The name `view` looked up last ([`Runtime::find_definitions`]).
    pub fn definitions(&self, view: &str) -> Option<&DefinitionsState> {
        self.definitions.get(view)?.last()
    }

    /// How many lookups Back can return to.
    pub fn definitions_behind(&self, view: &str) -> usize {
        self.definitions
            .get(view)
            .map_or(0, |stack| stack.len().saturating_sub(1))
    }

    /// The unsaved text of `path`, when its draft has some.
    fn unsaved_text(&self, path: &Path) -> Option<Vec<u8>> {
        self.has_unsaved_draft()
            .then(|| self.draft_status())
            .filter(|status| status.path == path)
            .and_then(|_| self.draft())
            .map(Draft::file_bytes)
    }
}

impl Runtime {
    /// Looks `name` up in `version` for `view`; `origin` is where it was picked (its
    /// text is filled in here from unsaved edits). With `follow` the lookup
    /// goes on top of the open one ([`Runtime::definitions_back`] returns to
    /// it), else it replaces them all.
    /// [`RuntimeEvent::DefinitionsChanged`] follows when it starts and when
    /// it ends. The same lookup asked again without an error is kept.
    pub fn find_definitions(
        &mut self,
        key: &Path,
        view: &str,
        name: &str,
        version: TreeVersion,
        origin: Option<Origin>,
        follow: bool,
    ) -> Option<JobId> {
        let state = self.repos.get_mut(key).filter(|s| s.is_ready())?;
        let toplevel = state.toplevel.clone()?;
        let mut request = LookupRequest {
            name: name.to_owned(),
            version,
            origin,
        };
        if request.version == TreeVersion::Working {
            if let Some(origin) = request.origin.as_mut() {
                origin.text = state.unsaved_text(&origin.path);
            }
        }
        let stack = state.definitions.entry(view.to_owned()).or_default();
        if stack
            .last()
            .is_some_and(|open| open.is_loading() && open.request == request)
        {
            return None;
        }
        let kept = if follow {
            // Only finished ones are worth returning to.
            if let Some(unread) = stack.pop_if(|open| open.is_loading()) {
                self.scheduler.cancel(unread.job);
            }
            stack.len().min(MAX_STACK - 1)
        } else {
            0
        };
        let extra = stack.len() - kept;
        for old in stack.drain(..extra) {
            self.scheduler.cancel(old.job);
        }
        let read = request.clone();
        let job = self
            .scheduler
            .submit(JobSpec::read(key, DEFINITIONS_JOB_LABEL, move |ctx| {
                Heuristics {
                    backend: ctx.backend(),
                    toplevel: &toplevel,
                }
                .definitions(&read, ctx.cancel_token())
                .map(|lookup| JobOutput::Definitions(Box::new(lookup)))
            }));
        stack.push(DefinitionsState {
            request,
            job,
            result: None,
            selected: 0,
        });
        self.pending.push(changed(key, view));
        Some(job)
    }

    /// Shows the code of definition `index`.
    pub fn select_definition(&mut self, key: &Path, view: &str, index: usize) {
        let Some(open) = self
            .repos
            .get_mut(key)
            .and_then(|s| s.definitions.get_mut(view)?.last_mut())
        else {
            return;
        };
        let count = open.lookup().map_or(0, |l| l.found.len());
        if index < count && open.selected != index {
            open.selected = index;
            self.pending.push(changed(key, view));
        }
    }

    /// Returns to the lookup before this one; false when there is none.
    pub fn definitions_back(&mut self, key: &Path, view: &str) -> bool {
        let Some(stack) = self
            .repos
            .get_mut(key)
            .and_then(|s| s.definitions.get_mut(view))
            .filter(|stack| stack.len() > 1)
        else {
            return false;
        };
        if let Some(open) = stack.pop() {
            self.scheduler.cancel(open.job);
        }
        self.pending.push(changed(key, view));
        true
    }

    /// Ends `view`'s lookups; one still running is cancelled.
    pub fn close_definitions(&mut self, key: &Path, view: &str) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        for open in state.definitions.remove(view).unwrap_or_default() {
            self.scheduler.cancel(open.job);
        }
    }
}

fn changed(repo: &Path, view: &str) -> RuntimeEvent {
    RuntimeEvent::DefinitionsChanged {
        repo: repo.to_path_buf(),
        view: view.to_owned(),
    }
}

/// Stores what a lookup's job found.
pub(super) fn apply_definitions(
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let Some((view, stack, at)) = state.definitions.iter_mut().find_map(|(view, stack)| {
        let at = stack.iter().position(|d| d.job == job)?;
        Some((view, stack, at))
    }) else {
        return;
    };
    stack[at].result = Some(match kind {
        EventKind::Finished(Ok(JobOutput::Definitions(lookup))) => Ok(*lookup),
        EventKind::Finished(Err(err)) => Err(err),
        EventKind::Finished(Ok(_)) => Err(GitError::new(
            "definitions",
            GitErrorKind::UnexpectedOutput,
            "unexpected job output",
        )),
        EventKind::Cancelled => {
            stack.remove(at);
            out.push(changed(repo, view));
            return;
        }
        EventKind::Started | EventKind::Progress(_) => return,
    });
    out.push(changed(repo, view));
}
