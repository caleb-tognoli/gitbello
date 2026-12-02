//! Trust this folder (UX.md Untrusted folders): adds a repository git
//! refuses for its owner to the global `safe.directory`, then opens again
//! the worktrees and reads again the Home summaries git refused.

use super::*;

/// Label of [`Runtime::trust_folder`]'s job.
pub const TRUST_FOLDER_JOB_LABEL: &str = "trust folder";

/// Whether `error` is git refusing a folder for its owner.
fn untrusted(error: Option<&GitError>) -> bool {
    error.is_some_and(|e| e.kind == GitErrorKind::UnsafeRepository)
}

impl Runtime {
    /// Adds the repository of folder `path` to git's global `safe.directory`
    /// in the background (label [`TRUST_FOLDER_JOB_LABEL`], reported as
    /// [`RuntimeEvent::Job`]). Once it is done, every worktree that failed
    /// to open because git refused it opens again, and so are Home's
    /// summaries read again.
    pub fn trust_folder(&mut self, path: &Path) -> JobId {
        let spec = JobSpec::write(
            normalize(path),
            TRUST_FOLDER_JOB_LABEL,
            RefreshSet::EMPTY,
            |ctx| {
                ctx.backend().trust_folder(ctx.repo(), ctx.cancel_token())?;
                Ok(JobOutput::Done)
            },
        )
        .with_priority(JobPriority::Interactive);
        self.scheduler.submit(spec)
    }

    /// Opens again the worktrees git refused and reads again the summaries
    /// it refused (after a folder was trusted: one entry can cover several).
    pub(super) fn retry_untrusted(&mut self) {
        let keys: Vec<PathBuf> = self
            .repos
            .iter()
            .filter(|(_, state)| untrusted(state.open_error.as_ref()))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(state) = self.repos.get_mut(&key) {
                state.open_error = None;
            }
            self.submit_open(&key);
        }
        let paths: Vec<PathBuf> = self
            .library
            .entries()
            .iter()
            .map(|e| e.path.clone())
            .filter(|p| untrusted(self.summary(p).and_then(|s| s.error.as_ref())))
            .collect();
        self.load_summaries(&paths);
    }
}
