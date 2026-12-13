//! Commit profiles (`crate::profiles`): reading and editing config keys in
//! the global config, a repository's own config or a profile's file.

use std::path::{Path, PathBuf};

use super::CliBackend;
use crate::git::{CancelToken, GitError};
use crate::profiles::ConfigTarget;

/// git config's exit code when a key is not set.
const NOT_SET: i32 = 1;
/// git config --unset's exit code when a key is not set.
const NOTHING_TO_UNSET: i32 = 5;

/// The folder git runs in and the flags that pick `target`'s file.
fn place(target: &ConfigTarget) -> (PathBuf, Vec<String>) {
    let temp = std::env::temp_dir();
    match target {
        ConfigTarget::Global => (temp, vec!["--global".into()]),
        ConfigTarget::Repository(repo) => (repo.clone(), vec!["--local".into()]),
        ConfigTarget::File(file) => (
            temp,
            vec!["--file".into(), file.to_string_lossy().into_owned()],
        ),
        ConfigTarget::Effective => (temp, Vec::new()),
    }
}

impl CliBackend {
    pub(super) fn config_values_impl(
        &self,
        target: &ConfigTarget,
        key: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let (dir, flags) = place(target);
        if let ConfigTarget::File(file) = target {
            if !file.exists() {
                return Ok(Vec::new());
            }
        }
        let mut args: Vec<&str> = vec!["config"];
        args.extend(flags.iter().map(String::as_str));
        args.extend(["--get-all", key]);
        match self.read(&dir, &args, cancel) {
            Ok(out) => Ok(out
                .stdout_text()
                .lines()
                .map(|l| l.trim_end_matches('\r').to_owned())
                .collect()),
            Err(err) if err.exit_code == Some(NOT_SET) => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    pub(super) fn config_add_impl(
        &self,
        target: &ConfigTarget,
        key: &str,
        value: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let (dir, flags) = place(target);
        self.runner
            .write(&dir)
            .arg("config")
            .args(flags)
            .args(["--add", key, value])
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    pub(super) fn config_unset_impl(
        &self,
        target: &ConfigTarget,
        key: &str,
        value: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if let ConfigTarget::File(file) = target {
            if !Path::new(file).exists() {
                return Ok(());
            }
        }
        let (dir, flags) = place(target);
        let mut cmd = self.runner.write(&dir).arg("config").args(flags);
        cmd = match value {
            Some(value) => cmd.args(["--fixed-value", "--unset-all", key, value]),
            None => cmd.args(["--unset-all", key]),
        };
        match cmd.cancel_token(cancel).run() {
            Ok(_) => Ok(()),
            Err(err) if err.exit_code == Some(NOTHING_TO_UNSET) => Ok(()),
            Err(err) => Err(err),
        }
    }
}
