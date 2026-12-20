//! Shelves made of lines (built by hand, `git stash push` takes whole files
//! only) and shelves restored onto local edits as a patch.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{pathspec_input, run_with_paths, CliBackend, GitBackend, ShelfSelection, DIFF_ARGS};
use crate::git::{CancelToken, GitError, GitErrorKind};

fn error(kind: GitErrorKind, message: impl Into<String>) -> GitError {
    GitError::new("shelve", kind, message)
}

impl CliBackend {
    pub(super) fn shelve_parts(
        &self,
        repo: &Path,
        selection: &ShelfSelection,
        subject: &str,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        if selection.is_empty() {
            return Err(error(GitErrorKind::Other, "there was nothing to shelve"));
        }
        let _lock = self.shelf_lock(repo, cancel)?;
        let head = self.resolve(repo, "HEAD", cancel)?.ok_or_else(|| {
            error(
                GitErrorKind::Other,
                "A shelf starts from a commit: commit something first.",
            )
        })?;
        let scratch = self.scratch_index(repo, cancel)?;
        let index = scratch.file();
        let git = || {
            self.runner
                .write(repo)
                .env("GIT_INDEX_FILE", crate::files::host_path(&index))
                .cancel_token(cancel)
        };
        let write_tree = || -> Result<String, GitError> {
            Ok(git()
                .arg("write-tree")
                .run()?
                .stdout_text()
                .trim()
                .to_owned())
        };
        let parts: Vec<PathBuf> = selection.parts.iter().map(|p| p.path.clone()).collect();

        // The index side: HEAD, with the whole files' real index entries
        // (what was staged in them stays staged). Parts start from HEAD.
        git().args(["read-tree", &head]).run()?;
        if !selection.tracked.is_empty() {
            git()
                .args(["update-index", "--force-remove", "-z", "--stdin"])
                .stdin(pathspec_input(&selection.tracked))
                .run()?;
            let entries = self
                .runner
                .read(repo)
                .args(["--literal-pathspecs", "ls-files", "--stage", "-z", "--"])
                .args(&selection.tracked)
                .cancel_token(cancel)
                .run()?;
            git()
                .args(["update-index", "-z", "--index-info"])
                .stdin(entries.stdout)
                .run()?;
        }
        let staged = write_tree()?;

        // The working side: the whole files as they are on disk, the lines
        // of each part over HEAD's version.
        run_with_paths(git().args(["add", "-A"]), Some(&selection.tracked), cancel)?;
        for part in &selection.parts {
            git()
                .args(["apply", "--cached", "--recount", "--whitespace=nowarn", "-"])
                .stdin(part.add.clone())
                .run()?;
        }
        let work = write_tree()?;

        let untracked = if selection.untracked.is_empty() {
            None
        } else {
            git().args(["read-tree", "--empty"]).run()?;
            run_with_paths(
                git().args(["add", "-A"]),
                Some(&selection.untracked),
                cancel,
            )?;
            Some(write_tree()?)
        };

        // Nothing is stored before the lines are known to come out cleanly.
        for part in &selection.parts {
            self.runner
                .write(repo)
                .args([
                    "apply",
                    "--recount",
                    "--whitespace=nowarn",
                    "-R",
                    "--check",
                    "-",
                ])
                .stdin(part.remove.clone())
                .cancel_token(cancel)
                .run()
                .map_err(|_| {
                    error(
                        GitErrorKind::Stale,
                        format!(
                            "{} changed while it was being shelved; nothing was shelved.",
                            part.path.display()
                        ),
                    )
                })?;
        }

        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let index_commit =
            self.shelf_commit(repo, &staged, &[&head], "Shelf index", time, cancel)?;
        let mut parents = vec![head.clone(), index_commit];
        if let Some(tree) = &untracked {
            parents.push(self.shelf_commit(
                repo,
                tree,
                &[],
                "Untracked shelf files",
                time,
                cancel,
            )?);
        }
        let parents: Vec<&str> = parents.iter().map(String::as_str).collect();
        let shelf = self.shelf_commit(repo, &work, &parents, subject, time, cancel)?;
        self.store_shelf_unlocked(repo, &shelf, subject, cancel)?;

        // Stored: taking the changes out must not be cut short by a cancel.
        // Should it fail, the shelf still holds them (nothing is lost).
        let finish = CancelToken::new();
        self.discard(repo, &selection.tracked, &selection.untracked, &finish)?;
        for part in &selection.parts {
            self.runner
                .write(repo)
                .args(["apply", "--recount", "--whitespace=nowarn", "-R", "-"])
                .stdin(part.remove.clone())
                .cancel_token(&finish)
                .run()?;
        }
        if !parts.is_empty() {
            self.unstage(repo, Some(&parts), &finish)?;
        }
        Ok(shelf)
    }

    /// Applies what shelf `oid` changes (of `paths`, or all of it) onto the
    /// working copy as a patch: for local edits that `git stash apply`
    /// refuses to merge into. Refuses, touching nothing, unless every line
    /// applies cleanly. What was staged comes back unstaged.
    pub(super) fn apply_shelf_patch(
        &self,
        repo: &Path,
        oid: &str,
        paths: Option<&[PathBuf]>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let diff = |from: &str, to: &str| -> Result<Vec<u8>, GitError> {
            let mut cmd = self
                .runner
                .read(repo)
                .args(DIFF_ARGS)
                .args(self.algorithm(repo, cancel).arg())
                .args(["--binary", "--no-renames", from, to, "--"])
                .env("GIT_LITERAL_PATHSPECS", "1")
                .cancel_token(cancel);
            if let Some(paths) = paths {
                cmd = cmd.args(paths);
            }
            Ok(cmd.run()?.stdout)
        };
        let mut patch = diff(&format!("{oid}^1"), oid)?;
        if self.resolve(repo, &format!("{oid}^3"), cancel)?.is_some() {
            let empty = self.empty_tree(repo, cancel)?;
            patch.extend(diff(&empty, &format!("{oid}^3"))?);
        }
        if patch.is_empty() {
            return Ok(());
        }
        let apply = |check: bool| {
            let mut cmd = self
                .runner
                .write(repo)
                .args(["apply", "--whitespace=nowarn"]);
            if check {
                cmd = cmd.arg("--check");
            }
            cmd.arg("-")
                .stdin(patch.clone())
                .cancel_token(cancel)
                .run()
                .map(drop)
        };
        apply(true).map_err(|e| {
            let files = e
                .stderr
                .lines()
                .filter_map(|l| l.strip_prefix("error: patch failed: "))
                .filter_map(|l| l.rsplit_once(':').map(|(path, _)| path.to_owned()))
                .chain(e.stderr.lines().filter_map(|l| {
                    l.strip_prefix("error: ")
                        .and_then(|l| l.strip_suffix(": already exists in working directory"))
                        .map(str::to_owned)
                }))
                .collect::<Vec<_>>();
            let what = if files.is_empty() {
                "your local changes".to_owned()
            } else {
                format!("your local changes in {}", files.join(", "))
            };
            GitError::new(
                "restore shelf",
                GitErrorKind::LocalChanges,
                format!("The shelf doesn't apply onto {what}. Commit or shelve them first; the shelf was kept."),
            )
        })?;
        apply(false)
    }
}
