//! Save as patch's git reads (see [`crate::patch`]): `git diff --binary`
//! (with a working tree's untracked files added intent-to-add to a scratch
//! index, so they come out as new files) and `git format-patch --stdout`.

use std::path::{Path, PathBuf};

use super::{CliBackend, GitBackend, DIFF_ARGS};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::patch::PatchSource;
use crate::repo::FileState;

/// Flags added to [`DIFF_ARGS`] for a patch: binary files in full, renames
/// as renames, submodules as their commit lines (what `git apply` reads).
const PATCH_DIFF_ARGS: &[&str] = &["--binary", "-M", "--submodule=short"];

/// `git format-patch` for one commit on stdout, stable whatever the user's
/// config (no recipients, threads, cover letter or other prefixes).
const FORMAT_PATCH_ARGS: &[&str] = &[
    "format-patch",
    "--stdout",
    "--binary",
    "-M",
    "--no-color",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--no-to",
    "--no-cc",
    "--no-thread",
    "--no-cover-letter",
    "-1",
];

impl CliBackend {
    pub(super) fn write_patch_file(
        &self,
        toplevel: &Path,
        source: &PatchSource,
        out: &Path,
        cancel: &CancelToken,
    ) -> Result<u64, GitError> {
        let text = match source {
            PatchSource::Diff { base, right, paths } => {
                self.diff_patch(toplevel, base, right.as_deref(), paths, cancel)?
            }
            PatchSource::Commits(oids) => self.commit_patches(toplevel, oids, cancel)?,
        };
        crate::files::write(out, &text).map_err(|err| {
            GitError::new(
                format!("write {}", out.display()),
                GitErrorKind::Io,
                err.to_string(),
            )
        })?;
        Ok(text.len() as u64)
    }

    fn diff_patch(
        &self,
        toplevel: &Path,
        base: &str,
        right: Option<&str>,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<u8>, GitError> {
        let mut args = DIFF_ARGS.to_vec();
        args.extend(PATCH_DIFF_ARGS);
        args.extend(self.algorithm(toplevel, cancel).arg());
        args.push(refuse_option(base)?);
        if let Some(right) = right {
            args.push(refuse_option(right)?);
        }
        args.push("--");
        let index = match right {
            Some(_) => None,
            None => {
                let status = self.status(toplevel, cancel)?;
                let untracked: Vec<PathBuf> = status
                    .changes
                    .iter()
                    .filter(|c| c.state == FileState::Untracked)
                    .filter(|c| paths.is_empty() || paths.contains(&c.path))
                    .map(|c| c.path.clone())
                    .collect();
                if untracked.is_empty() {
                    None
                } else {
                    Some(self.intent_to_add_index(toplevel, &untracked, cancel)?)
                }
            }
        };
        let mut cmd = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(args)
            .args(paths);
        if let Some(index) = &index {
            cmd = cmd.env("GIT_INDEX_FILE", crate::files::host_path(&index.0));
        }
        Ok(cmd.cancel_token(cancel).run()?.stdout)
    }

    fn commit_patches(
        &self,
        toplevel: &Path,
        oids: &[String],
        cancel: &CancelToken,
    ) -> Result<Vec<u8>, GitError> {
        // `format-patch -1` skips a merge for the commit before it, so
        // merges are refused first.
        let mut args = vec!["rev-list", "--no-walk=unsorted", "--parents"];
        for oid in oids {
            args.push(refuse_option(oid)?);
        }
        args.push("--");
        let listed = self.read(toplevel, &args, cancel)?.stdout_text();
        let mut commits = Vec::new();
        for line in listed.lines() {
            let mut ids = line.split_whitespace();
            let oid = ids.next().unwrap_or_default();
            if ids.count() > 1 {
                return Err(GitError::new(
                    format!("format-patch {oid}"),
                    GitErrorKind::UnexpectedOutput,
                    format!("{oid} is a merge commit, which cannot be saved as a patch"),
                ));
            }
            commits.push(oid.to_owned());
        }
        let mut text = Vec::new();
        for oid in &commits {
            let mut args = FORMAT_PATCH_ARGS.to_vec();
            args.push(oid);
            text.extend_from_slice(&self.read_diff(toplevel, &args, cancel)?.stdout);
        }
        Ok(text)
    }
}

/// `spec` unless it would reach git as a flag.
fn refuse_option(spec: &str) -> Result<&str, GitError> {
    if spec.starts_with('-') || spec.is_empty() {
        return Err(GitError::new(
            format!("rev-parse {spec}"),
            GitErrorKind::UnknownRevision,
            format!("unknown revision `{spec}`"),
        ));
    }
    Ok(spec)
}
