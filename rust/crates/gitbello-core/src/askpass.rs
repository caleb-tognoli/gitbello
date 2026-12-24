//! Sign-in and passphrase prompts (docs/ASKPASS.md, ARCHITECTURE §3.2):
//! git and ssh run gitbello's own helper (`gitbello-askpass`) instead of
//! failing on a prompt, and the helper asks this process's
//! [`PromptBroker`] over a loopback connection.
//!
//! Only runs that opt in may ask: a job the scheduler runs in an
//! interactive [`Scope`] (the operations the user starts), or a command
//! given one with [`crate::git::GitCommand::prompts`]. Other jobs run in a
//! memory-only scope: they get answers gitbello remembers and nothing else.
//! Without a scope, or without the helper on disk, a command is unchanged.

mod agent;
mod broker;
pub mod frame;
mod prompt;
mod ssh_version;

use std::env;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

pub use broker::{PromptBroker, PromptEvent, Scope, ScopeInfo, ScopeMode, ScopeRef};
pub use prompt::PromptKind;

pub use broker::current;
pub(crate) use broker::{current_env, random_token, same_token};
pub(crate) use ssh_version::ssh_may_ask;

use crate::jobs::JobId;

/// The helper's file name, without the platform's extension.
pub const HELPER_NAME: &str = "gitbello-askpass";

/// A prompt waiting for an answer, for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptRequest {
    /// Answer it with [`PromptBroker::answer`] (or `Runtime::answer_prompt`).
    pub id: u64,
    /// The job that asked first (others may share the prompt).
    pub job: Option<JobId>,
    /// That job's label (`push`, `fetch`); "" outside jobs.
    pub label: String,
    pub repo: Option<PathBuf>,
    pub kind: PromptKind,
    /// The prompt as git or ssh wrote it. Untrusted: show it as plain text.
    pub text: String,
    /// Asked again by the same git process after an answer: the answer
    /// did not work.
    pub retry: bool,
}

/// What the user answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptAnswer {
    Text(Secret),
    /// Stops every run waiting on the prompt, as if the user stopped it.
    Cancel,
}

/// An answer that may be a secret: never printed (its `Debug` hides it),
/// and its bytes are overwritten when it is dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into().into_bytes())
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

fn helper_override() -> &'static Mutex<Option<PathBuf>> {
    static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
    &PATH
}

/// Uses the helper at `path` (the app passes the one beside its library);
/// `None` goes back to looking beside the executable.
pub fn set_helper_path(path: Option<PathBuf>) {
    *helper_override()
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = path;
}

/// The helper to run, if it is on disk: the one [`set_helper_path`] named,
/// else the one beside this executable (in a macOS bundle, also in its
/// Frameworks folder). Never looked up on `PATH`.
pub fn helper_path() -> Option<PathBuf> {
    let chosen = helper_override()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    match chosen {
        Some(path) => path.is_file().then_some(path), // fs: local helper executable
        None => beside_executable().clone(),
    }
}

fn beside_executable() -> &'static Option<PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let exe = env::current_exe().ok()?;
        let dir = exe.parent()?;
        helper_candidates(dir).into_iter().find(|p| p.is_file()) // fs: local helper executable
    })
}

fn helper_candidates(dir: &Path) -> Vec<PathBuf> {
    let name = format!("{HELPER_NAME}{}", env::consts::EXE_SUFFIX);
    let mut candidates = vec![dir.join(&name)];
    if cfg!(target_os = "macos") {
        candidates.push(dir.join("..").join("Frameworks").join(&name));
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print() {
        let secret = Secret::new("hunter2");
        assert_eq!(format!("{secret:?}"), "Secret(..)");
        let answer = PromptAnswer::Text(secret.clone());
        assert!(!format!("{answer:?}").contains("hunter2"));
        assert_eq!(secret.expose(), b"hunter2");
    }

    #[test]
    fn the_helper_is_looked_for_beside_the_executable_only() {
        let dir = Path::new("app");
        let candidates = helper_candidates(dir);
        let name = format!("gitbello-askpass{}", env::consts::EXE_SUFFIX);
        assert_eq!(candidates[0], dir.join(&name));
        assert_eq!(
            candidates.len(),
            if cfg!(target_os = "macos") { 2 } else { 1 }
        );
    }
}
