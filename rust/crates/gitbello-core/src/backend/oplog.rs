//! The operation log's git commands (UX.md Operation log): snapshots of
//! the local branches, tags and worktree HEADs, batched ref updates, and the
//! checkouts and resets a restore makes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::CliBackend;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::oplog::{parse_ref_lines, Head, RefSnapshot, RefUpdate};
use crate::repo::parse_worktrees;

const SNAPSHOT_REFS_ARGS: &[&str] = &[
    "for-each-ref",
    "--format=%(objectname) %(refname)",
    "refs/heads/",
    "refs/tags/",
];

/// `log --no-walk -z --format=%H%x00%s` output: subject by commit.
fn parse_subjects(text: &str) -> HashMap<String, String> {
    let fields: Vec<&str> = text.split('\0').collect();
    fields
        .chunks(2)
        .filter_map(|pair| match pair {
            [oid, subject] => Some((
                oid.trim_start_matches('\n').to_owned(),
                (*subject).to_owned(),
            )),
            _ => None,
        })
        .filter(|(oid, _)| !oid.is_empty())
        .collect()
}

impl CliBackend {
    pub(super) fn ref_snapshot_impl(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<RefSnapshot, GitError> {
        // Two processes at once: a capture takes two snapshots per write.
        let (refs, worktrees) = std::thread::scope(|scope| {
            let refs = scope.spawn(crate::git::carry_run(|| {
                self.read(repo, SNAPSHOT_REFS_ARGS, cancel)
            }));
            let worktrees = self.read(repo, crate::repo::WORKTREES_ARGS, cancel);
            let refs = refs.join().unwrap_or_else(|_| {
                Err(GitError::new(
                    "for-each-ref",
                    GitErrorKind::Other,
                    "panicked",
                ))
            });
            (refs, worktrees)
        });
        let (refs, worktrees) = (refs?, worktrees?);
        let worktrees = parse_worktrees(&worktrees.stdout).map_err(|e| {
            GitError::new(
                "worktree list",
                GitErrorKind::UnexpectedOutput,
                e.to_string(),
            )
        })?;
        let heads = worktrees
            .into_iter()
            .filter(|w| !w.bare)
            .filter_map(|w| {
                let head = match (w.detached, w.branch, w.head) {
                    (false, Some(branch), _) => Head::Branch(branch),
                    (true, _, Some(oid)) => Head::Detached(oid),
                    _ => return None,
                };
                Some((w.path, head))
            })
            .collect();
        Ok(RefSnapshot {
            refs: parse_ref_lines(&refs.stdout_text()),
            heads,
        })
    }

    pub(super) fn update_refs_impl(
        &self,
        repo: &Path,
        updates: &[RefUpdate],
        message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let mut input = String::new();
        for update in updates {
            match update {
                RefUpdate::Set { name, to, from } => {
                    input.push_str(&format!("update {name} {to}"));
                    if let Some(from) = from {
                        input.push_str(&format!(" {from}"));
                    }
                }
                RefUpdate::Create { name, to } => input.push_str(&format!("create {name} {to}")),
                RefUpdate::Delete { name, from } => {
                    input.push_str(&format!("delete {name} {from}"));
                }
            }
            input.push('\n');
        }
        self.runner
            .write(repo)
            .args(["update-ref", "-m", message, "--stdin"])
            .stdin(input)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    pub(super) fn commit_subjects_impl(
        &self,
        repo: &Path,
        oids: &[String],
        cancel: &CancelToken,
    ) -> Result<HashMap<String, String>, GitError> {
        if oids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut args = vec!["log", "--no-walk=unsorted", "-z", "--format=%H%x00%s"];
        args.extend(oids.iter().map(String::as_str));
        args.push("--");
        let out = self.read(repo, &args, cancel)?;
        Ok(parse_subjects(&out.stdout_text()))
    }

    pub(super) fn list_refs_impl(
        &self,
        repo: &Path,
        prefix: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<(String, String)>, GitError> {
        let out = self.read(
            repo,
            &["for-each-ref", "--format=%(objectname) %(refname)", prefix],
            cancel,
        )?;
        Ok(parse_ref_lines(&out.stdout_text()).into_iter().collect())
    }

    pub(super) fn changed_paths_impl(
        &self,
        repo: &Path,
        from: &str,
        to: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        let out = self.read(
            repo,
            &["diff", "--no-renames", "--name-only", "-z", from, to, "--"],
            cancel,
        )?;
        Ok(out
            .stdout_text()
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .collect())
    }

    pub(super) fn restore_checkout_impl(
        &self,
        worktree: &Path,
        head: &Head,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let args: Vec<&str> = match head {
            Head::Branch(name) => {
                let short = name.strip_prefix("refs/heads/").unwrap_or(name);
                vec!["switch", "--no-guess", short]
            }
            Head::Detached(oid) => vec!["switch", "--detach", oid],
        };
        self.runner
            .write(worktree)
            .args(&args)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    pub(super) fn reset_keep_impl(
        &self,
        worktree: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        // As `merge --ff-only` and `checkout` move: a two-way merge of the
        // index, which keeps what is staged where the move leaves the path
        // alone (`reset --keep` puts the whole index back) and refuses where
        // a staged or edited file clashes with it. Plumbing reads the index's
        // stat data as it is, so it is refreshed first.
        let git = || self.runner.write(worktree).cancel_token(cancel);
        let head = git()
            .args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
            .run()?
            .stdout_text()
            .trim()
            .to_owned();
        git().args(["update-index", "-q", "--refresh"]).run()?;
        git().args(["read-tree", "-m", "-u", &head, oid]).run()?;
        let message = format!("reset: moving to {oid}");
        git()
            .args(["update-ref", "-m", &message, "HEAD", oid, &head])
            .run()
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_subjects() {
        let text = "aaa\0Fix it\0\nbbb\0Add a\tb\0";
        let subjects = parse_subjects(text);
        assert_eq!(subjects.len(), 2);
        assert_eq!(subjects["aaa"], "Fix it");
        assert_eq!(subjects["bbb"], "Add a\tb");
    }
}
