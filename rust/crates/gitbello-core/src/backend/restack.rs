//! The git work behind Restack (see [`crate::restack`]): the commits a
//! branch replays, the replay itself (`merge-tree --write-tree` and
//! `commit-tree`, as the rebase check does), the dirty check, and the
//! `rebase --onto` a conflicting branch runs in its worktree.
//!
//! The replay is plumbing: it runs no hooks. `git rebase` would run
//! `pre-rebase` (and `post-rewrite`); a repository whose `pre-rebase` hook
//! refuses is not asked on the conflict-free path. The conflicting branch's
//! real `git rebase` runs them as usual.

use std::collections::HashMap;
use std::path::Path;

use super::CliBackend;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::merge::RebaseStop;
use crate::restack::Replay;

/// A commit as `cat-file` gives it, the parts a replay needs.
#[derive(Debug, Default)]
struct RawCommit {
    tree: String,
    parent: Option<String>,
    /// `Name <email>`, then the date as git stores it.
    author_name: String,
    author_email: String,
    author_date: String,
    encoding: Option<String>,
    message: Vec<u8>,
}

impl RawCommit {
    fn subject(&self) -> String {
        String::from_utf8_lossy(&self.message)
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_owned()
    }
}

/// `author Ada <ada@x> 1700000000 +0100` → (name, email, date).
fn parse_ident(value: &str) -> Option<(String, String, String)> {
    let open = value.find('<')?;
    let close = value[open..].find('>')? + open;
    let name = value[..open].trim().to_owned();
    let email = value[open + 1..close].to_owned();
    let date = value[close + 1..].trim().to_owned();
    Some((name, email, date))
}

fn parse_raw_commit(body: &[u8]) -> RawCommit {
    let mut commit = RawCommit::default();
    let split = body
        .windows(2)
        .position(|w| w == b"\n\n")
        .map_or(body.len(), |p| p + 2);
    let header = String::from_utf8_lossy(&body[..split.min(body.len())]);
    for line in header.lines() {
        // Continuation lines (a signature) start with a space.
        if line.starts_with(' ') {
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "tree" => commit.tree = value.to_owned(),
            "parent" if commit.parent.is_none() => commit.parent = Some(value.to_owned()),
            "author" => {
                if let Some((name, email, date)) = parse_ident(value) {
                    commit.author_name = name;
                    commit.author_email = email;
                    commit.author_date = date;
                }
            }
            "encoding" => commit.encoding = Some(value.to_owned()),
            _ => {}
        }
    }
    commit.message = body.get(split..).unwrap_or_default().to_vec();
    commit
}

/// `cat-file --batch` output: `<oid> commit <size>\n<body>\n` per object.
fn parse_batch(output: &[u8]) -> HashMap<String, RawCommit> {
    let mut out = HashMap::new();
    let mut at = 0;
    while at < output.len() {
        let Some(end) = output[at..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let header = String::from_utf8_lossy(&output[at..at + end]).into_owned();
        at += end + 1;
        let mut fields = header.split(' ');
        let (Some(oid), Some(kind), Some(size)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Ok(size) = size.parse::<usize>() else {
            continue;
        };
        let body = &output[at..(at + size).min(output.len())];
        at += size + 1;
        if kind == "commit" {
            out.insert(oid.to_owned(), parse_raw_commit(body));
        }
    }
    out
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

impl CliBackend {
    pub(super) fn restack_picks_impl(
        &self,
        repo: &Path,
        tip: &str,
        old_base: Option<&str>,
        new_base: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let out = match old_base {
            // git's own rule: what the base lacks, cherry-picks left out.
            None => {
                let range = format!("{new_base}...{tip}");
                self.read(
                    repo,
                    &[
                        "rev-list",
                        "--reverse",
                        "--no-merges",
                        "--right-only",
                        "--cherry-pick",
                        &range,
                    ],
                    cancel,
                )?
            }
            // Its own commits above the tip it last saw, none the new base
            // already has.
            Some(old) => {
                let (not_old, not_new) = (format!("^{old}"), format!("^{new_base}"));
                self.read(
                    repo,
                    &[
                        "rev-list",
                        "--reverse",
                        "--no-merges",
                        tip,
                        &not_old,
                        &not_new,
                        "--",
                    ],
                    cancel,
                )?
            }
        };
        Ok(lines(&out.stdout_text()))
    }

    /// Reads `oids` as commits, in one `cat-file --batch`.
    fn raw_commits(
        &self,
        repo: &Path,
        oids: &[String],
        cancel: &CancelToken,
    ) -> Result<HashMap<String, RawCommit>, GitError> {
        if oids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut input = oids.join("\n");
        input.push('\n');
        let out = self
            .runner
            .read(repo)
            .args(["cat-file", "--batch"])
            .stdin(input)
            .cancel_token(cancel)
            .run()?;
        Ok(parse_batch(&out.stdout))
    }

    /// The trees of `oids`, in order, in one `rev-parse`.
    fn trees(
        &self,
        repo: &Path,
        oids: &[String],
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        let args: Vec<String> = std::iter::once("rev-parse".to_owned())
            .chain(oids.iter().map(|o| format!("{o}^{{tree}}")))
            .collect();
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        Ok(lines(&self.read(repo, &refs, cancel)?.stdout_text()))
    }

    pub(super) fn restack_replay_impl(
        &self,
        repo: &Path,
        base: &str,
        picks: &[String],
        real: bool,
        cancel: &CancelToken,
    ) -> Result<Replay, GitError> {
        let commits = self.raw_commits(repo, picks, cancel)?;
        let missing = |oid: &str| {
            GitError::new(
                "restack",
                GitErrorKind::UnexpectedOutput,
                format!("cannot read commit {oid}"),
            )
        };
        // Each pick's parent's tree, to tell a commit that starts empty.
        let mut lookups = vec![base.to_owned()];
        for pick in picks {
            let commit = commits.get(pick).ok_or_else(|| missing(pick))?;
            lookups.push(commit.parent.clone().unwrap_or_else(|| pick.clone()));
        }
        let trees = self.trees(repo, &lookups, cancel)?;
        let mut replay = Replay {
            tip: base.to_owned(),
            ..Replay::default()
        };
        let mut tree = trees.first().cloned().unwrap_or_default();
        for (n, pick) in picks.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(GitError::new("restack", GitErrorKind::Cancelled, ""));
            }
            let commit = &commits[pick];
            let parent = format!("{pick}^");
            let merged = self.merge_tree(repo, &replay.tip, pick, Some(&parent), cancel)?;
            if !merged.conflicts.is_empty() {
                replay.stop = Some(RebaseStop {
                    oid: pick.clone(),
                    subject: commit.subject(),
                    conflicts: merged.conflicts,
                });
                break;
            }
            let parent_tree = trees.get(n + 1).map(String::as_str);
            let started_empty = parent_tree == Some(commit.tree.as_str());
            // Its change is already there: dropped, as `git rebase` does.
            if merged.tree == tree && !started_empty {
                replay.dropped += 1;
                continue;
            }
            replay.tip =
                self.commit_replayed(repo, &merged.tree, &replay.tip, commit, real, cancel)?;
            tree = merged.tree;
            replay.replayed += 1;
        }
        Ok(replay)
    }

    /// Makes the replayed commit: for real, with `commit`'s author, date
    /// and message and the configured committer (signed when
    /// `commit.gpgSign` says so); for a check, a throwaway one.
    fn commit_replayed(
        &self,
        repo: &Path,
        tree: &str,
        parent: &str,
        commit: &RawCommit,
        real: bool,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let out = if real {
            let mut cmd = self.runner.write(repo);
            if let Some(encoding) = &commit.encoding {
                cmd = cmd.arg("-c").arg(format!("i18n.commitEncoding={encoding}"));
            }
            cmd.env("GIT_AUTHOR_NAME", &commit.author_name)
                .env("GIT_AUTHOR_EMAIL", &commit.author_email)
                .env("GIT_AUTHOR_DATE", &commit.author_date)
                .args(["commit-tree", tree, "-p", parent, "-F", "-"])
                .stdin(commit.message.clone())
                .cancel_token(cancel)
                .run()?
        } else {
            // Never signed: a check must not ask for a passphrase.
            self.runner
                .read(repo)
                .env("GIT_AUTHOR_NAME", "gitbello")
                .env("GIT_AUTHOR_EMAIL", "gitbello@localhost")
                .env("GIT_COMMITTER_NAME", "gitbello")
                .env("GIT_COMMITTER_EMAIL", "gitbello@localhost")
                .args([
                    "commit-tree",
                    "--no-gpg-sign",
                    tree,
                    "-p",
                    parent,
                    "-m",
                    "restack check",
                ])
                .cancel_token(cancel)
                .run()?
        };
        Ok(out.stdout_text().trim().to_owned())
    }

    pub(super) fn has_tracked_changes_impl(
        &self,
        worktree: &Path,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        let out = self.read(
            worktree,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "--untracked-files=no",
                "--ignore-submodules=dirty",
            ],
            cancel,
        )?;
        Ok(!out.stdout.iter().all(u8::is_ascii_whitespace))
    }

    pub(super) fn restack_rebase_impl(
        &self,
        worktree: &Path,
        new_base: &str,
        old_base: Option<&str>,
        branch: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        // `--no-update-refs`: a `rebase.updateRefs` setting must not move
        // other branches behind Restack's back.
        let mut args = vec![
            "-c",
            "merge.conflictStyle=zdiff3",
            "rebase",
            "--no-update-refs",
            "--no-autostash",
        ];
        match old_base {
            Some(old) => args.extend(["--onto", new_base, old, branch]),
            None => args.extend([new_base, branch]),
        }
        self.runner
            .write(worktree)
            .args(args)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    pub(super) fn restack_switch_impl(
        &self,
        worktree: &Path,
        branch: Option<&str>,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let args: Vec<&str> = match branch {
            Some(branch) => vec!["switch", "--quiet", "--no-guess", branch],
            None => vec!["switch", "--quiet", "--detach", oid],
        };
        self.runner
            .write(worktree)
            .args(args)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_raw_commit() {
        let body =
            b"tree t1\nparent p1\nparent p2\nauthor Ada L\xc3\xb6velace <ada@x> 1700000000 +0100\n\
committer C <c@x> 1 +0000\nencoding ISO-8859-1\ngpgsig -----BEGIN\n more\n\nSubject here\n\nBody\n";
        let c = parse_raw_commit(body);
        assert_eq!(c.tree, "t1");
        assert_eq!(c.parent.as_deref(), Some("p1"));
        assert_eq!(c.author_name, "Ada Lövelace");
        assert_eq!(c.author_email, "ada@x");
        assert_eq!(c.author_date, "1700000000 +0100");
        assert_eq!(c.encoding.as_deref(), Some("ISO-8859-1"));
        assert_eq!(c.message, b"Subject here\n\nBody\n");
        assert_eq!(c.subject(), "Subject here");
    }

    #[test]
    fn reads_a_batch() {
        let one = b"tree a\n\nx\n";
        let mut out = format!("oid1 commit {}\n", one.len()).into_bytes();
        out.extend_from_slice(one);
        out.extend_from_slice(b"\n");
        out.extend_from_slice(b"oid2 missing\n");
        let parsed = parse_batch(&out);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed["oid1"].tree, "a");
    }
}
