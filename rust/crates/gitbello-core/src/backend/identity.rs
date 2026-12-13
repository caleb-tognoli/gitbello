//! Who commits (UX.md Commit identity): reading the name and email git
//! commits with, and setting them for a repository or globally.

use std::path::Path;

use super::CliBackend;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::identity::{
    identity_source, origin_path, parse_ident, parse_origin, CommitIdentity, IdentityScope,
};

/// git config's exit code when a key is not set.
const NOT_SET: i32 = 1;
/// git config --unset's exit code when a key is not set.
const NOTHING_TO_UNSET: i32 = 5;

impl CliBackend {
    pub(super) fn read_commit_identity(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<CommitIdentity>, GitError> {
        let ident = match self.read(repo, &["var", "GIT_AUTHOR_IDENT"], cancel) {
            Ok(out) => out.stdout_text(),
            Err(err) if err.kind == GitErrorKind::IdentityUnknown => return Ok(None),
            Err(err) => return Err(err),
        };
        let Some((name, email)) = parse_ident(ident.trim()) else {
            return Ok(None);
        };
        let origin = self
            .config_line(
                repo,
                &[
                    "config",
                    "--show-origin",
                    "--show-scope",
                    "--get",
                    "user.email",
                ],
                cancel,
            )?
            .and_then(|line| parse_origin(&line));
        let global_file = match &origin {
            Some((scope, _, _)) if scope == "global" => self
                .config_line(
                    &std::env::temp_dir(),
                    &[
                        "config",
                        "--global",
                        "--no-includes",
                        "--show-origin",
                        "--get",
                        "user.email",
                    ],
                    cancel,
                )?
                .and_then(|line| {
                    let (origin, _) = line.split_once('\t')?;
                    Some(origin_path(origin)).filter(|p| !p.is_empty())
                }),
            _ => None,
        };
        let source = identity_source(&email, origin.as_ref(), global_file.as_deref());
        let origin_file = origin
            .as_ref()
            .filter(|(_, path, value)| !path.is_empty() && *value == email)
            .map(|(_, path, _)| std::path::PathBuf::from(path));
        Ok(Some(CommitIdentity {
            name,
            email,
            source,
            origin_file,
        }))
    }

    pub(super) fn read_global_identity(
        &self,
        cancel: &CancelToken,
    ) -> Result<Option<(String, String)>, GitError> {
        let temp = std::env::temp_dir();
        let get = |key: &str| -> Result<Option<String>, GitError> {
            self.config_line(&temp, &["config", "--global", "--get", key], cancel)
        };
        match (get("user.name")?, get("user.email")?) {
            (Some(name), Some(email)) if !name.is_empty() && !email.is_empty() => {
                Ok(Some((name, email)))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn write_identity(
        &self,
        repo: &Path,
        name: &str,
        email: &str,
        scope: IdentityScope,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        // `--global` writes no repository's config; any existing folder will do.
        let temp = std::env::temp_dir();
        let (dir, global) = match scope {
            IdentityScope::Repository => (repo, None),
            IdentityScope::Global => (temp.as_path(), Some("--global")),
        };
        for (key, value) in [("user.name", name), ("user.email", email)] {
            let mut args = vec!["config"];
            args.extend(global);
            args.extend([key, value]);
            self.runner
                .write(dir)
                .args(args)
                .cancel_token(cancel)
                .run()?;
        }
        Ok(())
    }

    pub(super) fn remove_repo_identity(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        for key in ["user.name", "user.email"] {
            let result = self
                .runner
                .write(repo)
                .args(["config", "--local", "--unset-all", key])
                .cancel_token(cancel)
                .run();
            match result {
                Ok(_) => {}
                Err(err) if err.exit_code == Some(NOTHING_TO_UNSET) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// The first line `git config … --get` prints; `None` when the key is
    /// not set.
    fn config_line(
        &self,
        dir: &Path,
        args: &[&str],
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        match self.read(dir, args, cancel) {
            Ok(out) => Ok(out
                .stdout_text()
                .lines()
                .next()
                .map(|l| l.trim().to_owned())),
            Err(err) if err.exit_code == Some(NOT_SET) => Ok(None),
            Err(err) => Err(err),
        }
    }
}
