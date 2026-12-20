//! The git reads and writes behind stacked branches (see [`crate::stack`]):
//! the links in the local config, the branches' creation and rename entries
//! and the HEAD reflogs' checkouts (plain files read directly, like the
//! operation markers; one `git log --walk-reflogs` when the repository keeps
//! its refs in a reftable), the ancestry walk above the bases, and the
//! link writes.

use std::collections::HashMap;
use std::path::Path;

use super::CliBackend;
use crate::git::{CancelToken, GitError};
use crate::stack::{
    parse_links, parse_reflog_line, renamed, LinkEdit, ReflogLine, StackReflogs, StoredLink, Walk,
    PARENT_KEY, PARENT_TIP_KEY,
};

/// The tail of each HEAD reflog read for the checkouts.
const HEAD_REFLOG_TAIL: u64 = 256 * 1024;

/// The config keys of the links, as a `--get-regexp` pattern.
const LINK_PATTERN: &str = r"^branch\..*\.gitbelloparent(tip)?$";

impl CliBackend {
    pub(super) fn stack_links_impl(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<StoredLink>, GitError> {
        let args = ["config", "--local", "--null", "--get-regexp", LINK_PATTERN];
        match self.read(repo, &args, cancel) {
            Ok(out) => Ok(parse_links(&out.stdout)),
            // No key matches.
            Err(err) if err.exit_code == Some(1) => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    pub(super) fn stack_reflogs_impl(
        &self,
        repo: &Path,
        common: &Path,
        branches: &[String],
        renames: bool,
        cancel: &CancelToken,
    ) -> Result<StackReflogs, GitError> {
        if crate::files::metadata(common.join("reftable")).is_ok_and(|m| m.is_folder()) {
            return self.reftable_reflogs(repo, renames, cancel);
        }
        let mut out = StackReflogs::default();
        let logs = common.join("logs").join("refs").join("heads");
        let paths: Vec<std::path::PathBuf> = branches
            .iter()
            .map(|branch| branch.split('/').fold(logs.clone(), |p, part| p.join(part)))
            .collect();
        // Every branch's reflog in one round trip on an SSH host: whole
        // when renames are wanted, else enough for the first line.
        let cap = if renames { REFLOG_MAX } else { FIRST_LINE_MAX };
        let read = crate::files::read_many(&paths, cap).map_err(|err| {
            GitError::new(
                "read reflogs",
                crate::git::GitErrorKind::Io,
                err.to_string(),
            )
        })?;
        for (branch, bytes) in branches.iter().zip(read) {
            let Ok((bytes, _)) = bytes else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let mut lines = text.lines();
            if let Some(first) = lines.next().and_then(parse_reflog_line) {
                out.created.insert(branch.clone(), first);
            }
            if renames {
                for line in text.lines().filter_map(parse_reflog_line) {
                    if let Some(pair) = renamed(&line.subject) {
                        out.renames.push(pair);
                    }
                }
            }
        }
        let mut heads = vec![common.join("logs").join("HEAD")];
        if let Ok(entries) = crate::files::read_dir(common.join("worktrees")) {
            heads.extend(entries.into_iter().map(|e| {
                common
                    .join("worktrees")
                    .join(e.name)
                    .join("logs")
                    .join("HEAD")
            }));
        }
        for head in heads {
            let Some(tail) = read_tail(&head, HEAD_REFLOG_TAIL) else {
                continue;
            };
            out.checkouts.extend(
                String::from_utf8_lossy(&tail)
                    .lines()
                    .filter_map(parse_reflog_line)
                    .filter(|l| l.subject.starts_with("checkout: moving from ")),
            );
        }
        Ok(out)
    }

    /// Without reflog files: one walk of every branch's reflog (no HEAD
    /// checkouts, so `Created from HEAD` resolves through the tips only).
    fn reftable_reflogs(
        &self,
        repo: &Path,
        renames: bool,
        cancel: &CancelToken,
    ) -> Result<StackReflogs, GitError> {
        let args = [
            "log",
            "--walk-reflogs",
            "--branches",
            "--date=unix",
            "--format=%gd%x1f%gs%x1f%H%x1e",
            "--",
        ];
        let text = self.read(repo, &args, cancel)?;
        let entries =
            super::activity::parse_reflog(&text.stdout).map_err(|e| super::unexpected(&args, e))?;
        let mut out = StackReflogs::default();
        // Newest first: the last entry seen per branch is its first.
        for entry in entries {
            if renames {
                if let Some(pair) = renamed(&entry.subject) {
                    out.renames.insert(0, pair);
                }
            }
            out.created.insert(
                entry.branch.clone(),
                ReflogLine {
                    oid: entry.oid,
                    time: entry.time,
                    subject: entry.subject,
                },
            );
        }
        Ok(out)
    }

    pub(super) fn stack_walk_impl(
        &self,
        repo: &Path,
        tips: &[String],
        exclude: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Walk, GitError> {
        if tips.is_empty() {
            return Ok(Walk::default());
        }
        let count = format!("--max-count={}", limit + 1);
        let mut input = String::new();
        for tip in tips {
            input.push_str(tip);
            input.push('\n');
        }
        for base in exclude {
            input.push('^');
            input.push_str(base);
            input.push('\n');
        }
        let out = self
            .runner
            .read(repo)
            .args(["rev-list", "--parents", &count, "--stdin"])
            .stdin(input.into_bytes())
            .cancel_token(cancel)
            .run()?;
        let mut parents: HashMap<String, Vec<String>> = HashMap::new();
        let mut lines = 0;
        for line in out.stdout_text().lines() {
            let mut oids = line.split_whitespace();
            let Some(oid) = oids.next() else { continue };
            lines += 1;
            if lines > limit {
                break;
            }
            parents.insert(oid.to_owned(), oids.map(str::to_owned).collect());
        }
        Ok(Walk {
            parents,
            truncated: lines > limit,
        })
    }

    pub(super) fn stack_merge_base_impl(
        &self,
        repo: &Path,
        a: &str,
        b: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        match self.read(repo, &["merge-base", a, b], cancel) {
            Ok(out) => Ok(Some(out.stdout_text().trim().to_owned()).filter(|s| !s.is_empty())),
            Err(err) if err.exit_code == Some(1) => Ok(None),
            Err(err) => Err(err),
        }
    }

    pub(super) fn write_stack_links_impl(
        &self,
        repo: &Path,
        edits: &[LinkEdit],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let set = |key: &str, value: &str| {
            self.runner
                .write(repo)
                .args(["config", "--local", key, value])
                .cancel_token(cancel)
                .run()
                .map(drop)
        };
        let unset = |key: &str| {
            match self
                .runner
                .write(repo)
                .args(["config", "--local", "--unset-all", key])
                .cancel_token(cancel)
                .run()
            {
                // Exit 5: it was not set.
                Err(err) if err.exit_code == Some(5) => Ok(()),
                other => other.map(drop),
            }
        };
        for edit in edits {
            let parent = format!("branch.{}.{PARENT_KEY}", edit.branch());
            let tip = format!("branch.{}.{PARENT_TIP_KEY}", edit.branch());
            match edit {
                LinkEdit::Set {
                    parent: name,
                    tip: oid,
                    ..
                } => {
                    set(&parent, name)?;
                    set(&tip, oid)?;
                }
                LinkEdit::Tip { tip: oid, .. } => set(&tip, oid)?,
                LinkEdit::Remove { .. } => {
                    set(&parent, "")?;
                    unset(&tip)?;
                }
                LinkEdit::Forget { .. } => {
                    unset(&parent)?;
                    unset(&tip)?;
                }
            }
        }
        Ok(())
    }
}

/// The most of a branch's reflog read for its renames.
const REFLOG_MAX: u64 = 16 << 20;
/// Enough of a reflog for its first entry.
const FIRST_LINE_MAX: u64 = 4096;

fn read_tail(path: &Path, max: u64) -> Option<Vec<u8>> {
    crate::files::read_tail(path, max).ok()
}
