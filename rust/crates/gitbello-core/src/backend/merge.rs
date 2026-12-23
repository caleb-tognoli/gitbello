//! The merge workflows' git calls (UX.md): merge preview and merge,
//! the operation in progress, conflicted files, and undoing a commit.

use crate::files;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::{run_with_paths, unexpected, CliBackend, CommitOptions};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::history_edit::{
    parse_rewritable, sh_quote, Rewritable, RewritePlan, REWRITABLE_LIMIT, REWRITABLE_LOG_FORMAT,
};
use crate::merge::{
    default_merge_message, parse_merge_tree, parse_preview_commits, parse_undoable,
    read_operation_details, ConflictFile, ConflictKind, ConflictOp, HeadInfo, MergeMode,
    MergePreview, OperationDetails, PickCheck, PickRow, PreviewCommit, RebaseCheck, RebaseStop,
    Replay, UndoMode, PREVIEW_COMMITS, PREVIEW_LOG_FORMAT, REBASE_CHECK_LIMIT, UNDOABLE_LOG_FORMAT,
};
use crate::repo::{detect_operation, git_path, Operation, Ref};
use crate::worktrees::default_base;

/// Name of the merge message file under the worktree's git dir.
const MERGE_MESSAGE_FILE: &str = "gitbello-merge-msg";

/// Folder under the worktree's git dir with a history edit's todo and messages.
const REWRITE_DIR: &str = "gitbello-rewrite";

/// Commits outside HEAD read for the graph's `in_head`; more are not read.
const NOT_IN_HEAD_LIMIT: usize = 200_000;

/// Upstream commits HEAD lacks that the rewrite check reads; with more it
/// treats the branches as diverged.
const REWRITE_CHECK_LIMIT: usize = 100;

/// Reflog entries of the branch searched for the upstream's commit.
const REFLOG_CHECK_LIMIT: usize = 1000;

/// How long a write to a conflicted file keeps trying while another program
/// (an indexer, a virus scanner, a git read) holds the file or the index.
const HELD_RETRY: Duration = Duration::from_secs(2);

/// Runs `write` again while it fails on a file that is `held`, for
/// [`HELD_RETRY`]; then its last result.
fn retry_held<T, E>(
    cancel: &CancelToken,
    held: impl Fn(&E) -> bool,
    mut write: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let started = Instant::now();
    loop {
        match write() {
            Err(err) if held(&err) && started.elapsed() < HELD_RETRY && !cancel.is_cancelled() => {
                thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// Whether Windows refused a write because another program has the file open
/// or mapped: a sharing violation, a lock violation, a user-mapped section.
fn is_held_file(err: &std::io::Error) -> bool {
    cfg!(windows) && matches!(err.raw_os_error(), Some(32 | 33 | 1224))
}

fn io_error(what: impl std::fmt::Display, err: std::io::Error) -> GitError {
    GitError::new(what.to_string(), GitErrorKind::Io, err.to_string())
}

fn stale_conflict(path: &Path) -> GitError {
    GitError::new(
        format!("resolve {}", path.display()),
        GitErrorKind::Stale,
        format!(
            "{} changed since its conflicts were shown; check them and try again",
            path.display()
        ),
    )
}

impl CliBackend {
    /// Whether `ancestor` is an ancestor of (or the same as) `of`.
    pub(super) fn is_ancestor_impl(
        &self,
        repo: &Path,
        ancestor: &str,
        of: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        match self.read(repo, &["merge-base", "--is-ancestor", ancestor, of], cancel) {
            Ok(_) => Ok(true),
            Err(err) if err.exit_code == Some(1) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// `git merge-tree --write-tree` of HEAD and `oid` (exit code 1 means
    /// conflicts, with the same output); with `base`, that merge base
    /// instead of theirs (a cherry-pick of `oid` when `base` is its parent).
    pub(super) fn merge_tree(
        &self,
        toplevel: &Path,
        head: &str,
        oid: &str,
        base: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<crate::merge::MergeTree, GitError> {
        let base_arg = base.map(|b| format!("--merge-base={b}"));
        let mut args = vec![
            "merge-tree",
            "--write-tree",
            "-z",
            "--name-only",
            "--messages",
        ];
        if let Some(arg) = &base_arg {
            args.push(arg);
        }
        args.extend([head, oid]);
        let mut stream = self.runner.read(toplevel).args(&args).stream()?;
        let mut output = Vec::new();
        loop {
            if cancel.is_cancelled() {
                stream.kill();
                stream.finish()?;
                return Err(GitError::new("merge-tree", GitErrorKind::Cancelled, ""));
            }
            let mut chunk = [0u8; 64 * 1024];
            let n = stream
                .read(&mut chunk)
                .map_err(|err| io_error("merge-tree", err))?;
            if n == 0 {
                break;
            }
            output.extend_from_slice(&chunk[..n]);
        }
        match stream.finish() {
            Ok(()) => {}
            Err(err) if err.exit_code == Some(1) => {}
            Err(err) => return Err(err),
        }
        parse_merge_tree(&output).map_err(|e| unexpected(&args, e))
    }

    pub(super) fn merge_preview_impl(
        &self,
        toplevel: &Path,
        target: &str,
        branch: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<MergePreview, GitError> {
        use super::GitBackend;
        let head = self.resolve(toplevel, "HEAD", cancel)?.ok_or_else(|| {
            GitError::new(
                "merge",
                GitErrorKind::Other,
                "there is no commit to merge into yet",
            )
        })?;
        let oid = self.resolve(toplevel, target, cancel)?.ok_or_else(|| {
            GitError::new(
                "merge",
                GitErrorKind::Other,
                format!("{target} does not name a commit"),
            )
        })?;
        let mut preview = MergePreview {
            target: target.to_owned(),
            oid: oid.clone(),
            message: default_merge_message(target, branch),
            ..MergePreview::default()
        };
        preview.up_to_date = self.is_ancestor_impl(toplevel, &oid, &head, cancel)?;
        if preview.up_to_date {
            return Ok(preview);
        }
        preview.can_ff = self.is_ancestor_impl(toplevel, &head, &oid, cancel)?;
        let range = format!("{head}..{oid}");
        let count = self.read(toplevel, &["rev-list", "--count", &range], cancel)?;
        preview.commit_count = count.stdout_text().trim().parse().unwrap_or(0);
        let limit = format!("-n{PREVIEW_COMMITS}");
        let log = self.read(
            toplevel,
            &["log", PREVIEW_LOG_FORMAT, &limit, &range, "--"],
            cancel,
        )?;
        preview.commits = parse_preview_commits(&log.stdout);
        let tree = self.merge_tree(toplevel, &head, &oid, None, cancel)?;
        let changed = self.read(
            toplevel,
            &["diff-tree", "-r", "-z", "--name-only", &head, &tree.tree],
            cancel,
        )?;
        preview.files = changed
            .stdout
            .split(|&b| b == 0)
            .filter(|p| !p.is_empty())
            .map(git_path)
            .collect();
        preview.conflicts = tree.conflicts;
        if !preview.can_ff {
            self.read_own_commits(toplevel, &head, &oid, &mut preview, cancel)?;
        }
        Ok(preview)
    }

    /// What a rebase of HEAD onto `oid` would replay: HEAD's own commits,
    /// its merges among them and those already on its upstream.
    fn read_own_commits(
        &self,
        toplevel: &Path,
        head: &str,
        oid: &str,
        preview: &mut MergePreview,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        use super::GitBackend;
        let count = |args: &[&str]| -> Result<usize, GitError> {
            let out = self.read(toplevel, args, cancel)?;
            Ok(out.stdout_text().trim().parse().unwrap_or(0))
        };
        let own = format!("{oid}..{head}");
        let all = count(&["rev-list", "--count", &own])?;
        if all == 0 {
            return Ok(());
        }
        preview.own_merges = count(&["rev-list", "--count", "--merges", &own])?;
        preview.own_count = all - preview.own_merges.min(all);
        let limit = format!("-n{PREVIEW_COMMITS}");
        let log = self.read(
            toplevel,
            &["log", PREVIEW_LOG_FORMAT, "--no-merges", &limit, &own, "--"],
            cancel,
        )?;
        preview.own_commits = parse_preview_commits(&log.stdout);
        // Own commits the upstream has: those under where HEAD and the
        // upstream meet.
        let upstream = self
            .resolve(toplevel, "HEAD@{upstream}", cancel)
            .ok()
            .flatten();
        if let Some(upstream) = upstream {
            if let Ok(met) = self.read(toplevel, &["merge-base", head, &upstream], cancel) {
                let met = met.stdout_text().trim().to_owned();
                if !met.is_empty() {
                    let pushed = format!("{oid}..{met}");
                    preview.own_pushed = count(&["rev-list", "--count", &pushed])?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn rebase_check_impl(
        &self,
        toplevel: &Path,
        target: &str,
        cancel: &CancelToken,
    ) -> Result<RebaseCheck, GitError> {
        use super::GitBackend;
        let missing = |what: String| GitError::new("rebase", GitErrorKind::Other, what);
        let head = self
            .resolve(toplevel, "HEAD", cancel)?
            .ok_or_else(|| missing("there is no commit to rebase yet".to_owned()))?;
        let oid = self
            .resolve(toplevel, target, cancel)?
            .ok_or_else(|| missing(format!("{target} does not name a commit")))?;
        // The commits git would pick: no merges, none whose change `oid`
        // already has.
        let range = format!("{oid}...{head}");
        let picks = self.read(
            toplevel,
            &[
                "rev-list",
                "--reverse",
                "--no-merges",
                "--right-only",
                "--cherry-pick",
                &range,
            ],
            cancel,
        )?;
        let picks: Vec<String> = picks
            .stdout_text()
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect();
        let replay = self.replay(toplevel, &oid, &picks, None, cancel)?;
        Ok(RebaseCheck {
            target: target.to_owned(),
            total: picks.len(),
            checked: replay.checked,
            stop: replay.stop,
        })
    }

    /// Replays `picks` in order on `onto` and the result so far, each with
    /// `merge-tree --write-tree --merge-base=<pick>^` (a merge against its
    /// first parent), up to [`REBASE_CHECK_LIMIT`]; stops at the first that
    /// conflicts. A pick without a parent, `root`, is merged against `onto`
    /// as given ([`Self::empty_commit`]). The commits made for it are
    /// unreachable and git prunes them later.
    pub(super) fn replay(
        &self,
        toplevel: &Path,
        onto: &str,
        picks: &[String],
        root: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Replay, GitError> {
        let tree_of = |rev: &str| -> Result<String, GitError> {
            let spec = format!("{rev}^{{tree}}");
            Ok(self
                .read(
                    toplevel,
                    &["rev-parse", "--verify", "--quiet", &spec],
                    cancel,
                )?
                .stdout_text()
                .trim()
                .to_owned())
        };
        let start = onto;
        let mut onto = onto.to_owned();
        let mut onto_tree = tree_of(&onto)?;
        let mut replay = Replay {
            trees: vec![onto_tree.clone()],
            ..Replay::default()
        };
        for pick in picks.iter().take(REBASE_CHECK_LIMIT) {
            if cancel.is_cancelled() {
                return Err(GitError::new("replay check", GitErrorKind::Cancelled, ""));
            }
            let parent = if root == Some(pick.as_str()) {
                start.to_owned()
            } else {
                format!("{pick}^")
            };
            let tree = self.merge_tree(toplevel, &onto, pick, Some(&parent), cancel)?;
            if !tree.conflicts.is_empty() {
                let subject = self
                    .read(toplevel, &["log", "-1", "--format=%s", pick, "--"], cancel)?
                    .stdout_text()
                    .trim()
                    .to_owned();
                replay.stop = Some(RebaseStop {
                    oid: pick.clone(),
                    subject,
                    conflicts: tree.conflicts,
                });
                break;
            }
            replay.checked += 1;
            replay.trees.push(tree.tree.clone());
            // Its change is there already: nothing to commit on top.
            if tree.tree == onto_tree {
                replay.empty.push(true);
                continue;
            }
            replay.empty.push(false);
            onto = self.replay_commit(toplevel, &tree.tree, Some(&onto), cancel)?;
            onto_tree = tree.tree;
        }
        Ok(replay)
    }

    /// An unreachable commit of `tree` for a check.
    fn replay_commit(
        &self,
        toplevel: &Path,
        tree: &str,
        parent: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let mut args = vec!["commit-tree", tree, "-m", "replay check"];
        if let Some(parent) = parent {
            args.extend(["-p", parent]);
        }
        Ok(self
            .runner
            .read(toplevel)
            .env("GIT_AUTHOR_NAME", "gitbello")
            .env("GIT_AUTHOR_EMAIL", "gitbello@localhost")
            .env("GIT_COMMITTER_NAME", "gitbello")
            .env("GIT_COMMITTER_EMAIL", "gitbello@localhost")
            .args(args)
            .cancel_token(cancel)
            .run()?
            .stdout_text()
            .trim()
            .to_owned())
    }

    /// An unreachable commit without files, to replay a root commit onto.
    pub(super) fn empty_commit(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let tree = self
            .runner
            .read(toplevel)
            .args(["hash-object", "-w", "-t", "tree", "--stdin"])
            .stdin(Vec::new())
            .cancel_token(cancel)
            .run()?
            .stdout_text()
            .trim()
            .to_owned();
        self.replay_commit(toplevel, &tree, None, cancel)
    }

    pub(super) fn pick_check_impl(
        &self,
        toplevel: &Path,
        commits: &[String],
        cancel: &CancelToken,
    ) -> Result<PickCheck, GitError> {
        use super::GitBackend;
        let missing = |what: &str| GitError::new("cherry-pick", GitErrorKind::Other, what);
        let head = self
            .resolve(toplevel, "HEAD", cancel)?
            .ok_or_else(|| missing("there is no commit to cherry-pick onto yet"))?;
        let mut oids = Vec::with_capacity(commits.len());
        for commit in commits {
            oids.push(
                self.resolve(toplevel, commit, cancel)?
                    .ok_or_else(|| missing(&format!("{commit} does not name a commit")))?,
            );
        }
        let mut check = PickCheck {
            commits: commits.to_vec(),
            ..PickCheck::default()
        };
        if oids.is_empty() {
            return Ok(check);
        }
        // The commits in the order asked, with what each changes against its
        // first parent (a merge as picked, `--mainline 1`).
        let mut args = vec!["log", "--no-walk=unsorted", PREVIEW_LOG_FORMAT];
        args.extend(oids.iter().map(String::as_str));
        args.push("--");
        let log = self.read(toplevel, &args, cancel)?;
        let found = parse_preview_commits(&log.stdout);
        check.rows = oids
            .iter()
            .map(|oid| PickRow {
                commit: found
                    .iter()
                    .find(|c| &c.oid == oid)
                    .cloned()
                    .unwrap_or_else(|| PreviewCommit {
                        oid: oid.clone(),
                        ..PreviewCommit::default()
                    }),
                applied: false,
            })
            .collect();
        if let [only] = oids.as_slice() {
            let parents = self.read(
                toplevel,
                &["rev-list", "--parents", "-n", "1", only, "--"],
                cancel,
            )?;
            check.merge = parents.stdout_text().split_whitespace().count() > 2;
            let body = self.read(toplevel, &["log", "-1", "--format=%b", only, "--"], cancel)?;
            check.body = body.stdout_text().trim_end().to_owned();
        }
        let mut args = vec![
            "log",
            "--no-walk=unsorted",
            "-z",
            "--format=",
            "--name-only",
            "--diff-merges=first-parent",
            "--no-renames",
        ];
        args.extend(oids.iter().map(String::as_str));
        args.push("--");
        let names = self.read(toplevel, &args, cancel)?;
        let mut seen = HashSet::new();
        for name in names.stdout.split(|b| *b == 0) {
            let name = String::from_utf8_lossy(name);
            let name = name.trim_matches(['\n', '\r']);
            if !name.is_empty() && seen.insert(name.to_owned()) {
                check.files.push(PathBuf::from(name));
            }
        }
        // Commits HEAD has are there already (a replay could even
        // conflict with later changes to their files); the rest replay.
        let mut replayed = Vec::new();
        for (row, oid) in check.rows.iter_mut().zip(&oids) {
            if self.is_ancestor_impl(toplevel, oid, &head, cancel)? {
                row.applied = true;
            } else {
                replayed.push(oid.clone());
            }
        }
        let replay = self.replay(toplevel, &head, &replayed, None, cancel)?;
        check.checked = check.rows.len() - replayed.len() + replay.checked;
        check.stop = replay.stop;
        let mut empty = replay.empty.into_iter();
        for row in check.rows.iter_mut().filter(|r| !r.applied) {
            match empty.next() {
                Some(e) => row.applied = e,
                None => break,
            }
        }
        Ok(check)
    }

    pub(super) fn rebase_impl(
        &self,
        toplevel: &Path,
        target: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.runner
            .write(toplevel)
            .args(["-c", "merge.conflictStyle=zdiff3", "rebase", target])
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    pub(super) fn undo_rebase_impl(
        &self,
        toplevel: &Path,
        after: &str,
        before: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        use super::GitBackend;
        if self.resolve(toplevel, "HEAD", cancel)?.as_deref() != Some(after) {
            return Err(GitError::new(
                "undo rebase",
                GitErrorKind::Stale,
                "HEAD moved since the rebase; refresh and try again",
            ));
        }
        self.reset_keep_impl(toplevel, before, cancel)
    }

    pub(super) fn rewrite_history_impl(
        &self,
        toplevel: &Path,
        plan: &RewritePlan,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let io = |err| io_error("rebase", err);
        let dir = self.git_file(toplevel, REWRITE_DIR, cancel)?;
        // Left from an earlier edit that stopped on conflicts.
        let _ = files::remove_dir_all(&dir);
        files::create_dir_all(&dir).map_err(io)?;
        let message_file = |n: usize| dir.join(format!("message-{n}"));
        for (n, message) in plan.messages().enumerate() {
            files::write(message_file(n), message).map_err(io)?;
        }
        let todo = dir.join("todo");
        // The todo names the files as git sees them (on the host for an
        // SSH repository).
        let text = plan.todo(|n| {
            files::host_path(message_file(n))
                .to_string_lossy()
                .into_owned()
        });
        files::write(&todo, text).map_err(io)?;
        // git runs the sequence editor through a shell with the todo's path.
        let editor = format!(
            "cp {}",
            sh_quote(&files::host_path(&todo).to_string_lossy())
        );
        let mut args = vec![
            "-c",
            "merge.conflictStyle=zdiff3",
            "rebase",
            "-i",
            "--autostash",
            "--no-autosquash",
            "--no-update-refs",
        ];
        if plan.keep_empty {
            args.push("--empty=keep");
        }
        args.push(plan.base.as_deref().unwrap_or("--root"));
        let result = self
            .runner
            .write(toplevel)
            .env("GIT_SEQUENCE_EDITOR", editor)
            .args(args)
            .cancel_token(cancel)
            .run()
            .map(drop);
        // A rebase stopped on conflicts still reads the messages.
        if result.is_ok() {
            let _ = files::remove_dir_all(&dir);
        }
        result
    }

    pub(super) fn merge_impl(
        &self,
        toplevel: &Path,
        target: &str,
        mode: MergeMode,
        message: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let mut cmd = self.runner.write(toplevel).args([
            "-c",
            "merge.conflictStyle=zdiff3",
            "merge",
            mode.flag(),
            "--no-edit",
        ]);
        // `git merge -F -` does not read stdin: the message goes through a file.
        let file = match message.filter(|m| mode.takes_message() && !m.trim().is_empty()) {
            Some(message) => {
                let path = self.git_file(toplevel, MERGE_MESSAGE_FILE, cancel)?;
                files::write(&path, message).map_err(|err| io_error(path.display(), err))?;
                cmd = cmd.arg("-F").arg(files::host_path(&path));
                Some(path)
            }
            None => None,
        };
        let result = cmd.arg(target).cancel_token(cancel).run().map(drop);
        if let Some(path) = file {
            let _ = files::remove_file(path);
        }
        result
    }

    pub(super) fn operation_details_impl(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<OperationDetails>, GitError> {
        use super::GitBackend;
        let paths = self.repo_paths(repo, cancel)?;
        let Some(kind) = detect_operation(&paths.git_dir)
            .map_err(|err| io_error(paths.git_dir.display(), err))?
        else {
            return Ok(None);
        };
        let subject = |oid: &str| {
            self.read(repo, &["log", "-1", "--format=%s", oid, "--"], cancel)
                .ok()
                .map(|out| out.stdout_text().trim().to_owned())
        };
        Ok(Some(read_operation_details(&paths.git_dir, kind, subject)))
    }

    pub(super) fn conflict_file_impl(
        &self,
        toplevel: &Path,
        path: &Path,
        kind: ConflictKind,
        cancel: &CancelToken,
    ) -> Result<ConflictFile, GitError> {
        let target = toplevel.join(path);
        let content = match files::read(&target) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(io_error(target.display(), err)),
        };
        let mut file = ConflictFile::new(path.to_path_buf(), kind, content);
        let slashed = path.to_string_lossy().replace('\\', "/");
        let input = format!(":2:{slashed}\n:3:{slashed}\n");
        let sizes: Vec<Option<u64>> = self
            .runner
            .read(toplevel)
            .args(["cat-file", "--batch-check=%(objectsize)"])
            .stdin(input)
            .cancel_token(cancel)
            .run()?
            .stdout_text()
            .lines()
            .map(|line| line.trim().parse().ok())
            .collect();
        file.ours_size = sizes.first().copied().flatten();
        file.theirs_size = sizes.get(1).copied().flatten();
        Ok(file)
    }

    pub(super) fn resolved_paths_impl(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        let out = self.read(toplevel, &["ls-files", "--resolve-undo", "-z"], cancel)?;
        let mut paths: Vec<PathBuf> = Vec::new();
        for entry in out.stdout.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let Some(tab) = entry.iter().position(|&b| b == b'\t') else {
                continue;
            };
            let path = git_path(&entry[tab + 1..]);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        Ok(paths)
    }

    pub(super) fn conflict_op_impl(
        &self,
        toplevel: &Path,
        op: &ConflictOp,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        // Each of these commands can run again after it failed part-way.
        let git = |args: &[&str], path: &Path| {
            retry_held(cancel, GitError::is_held, || {
                self.runner
                    .write(toplevel)
                    .env("GIT_LITERAL_PATHSPECS", "1")
                    .args(args)
                    .arg("--")
                    .arg(path)
                    .cancel_token(cancel)
                    .run()
                    .map(drop)
            })
        };
        let put = |target: &Path, content: &[u8]| {
            retry_held(cancel, is_held_file, || files::write(target, content))
                .map_err(|err| io_error(target.display(), err))
        };
        let write = |path: &Path, expected: &[u8], content: &[u8]| {
            let target = toplevel.join(path);
            let current = files::absent_as_none(files::read(&target))
                .map_err(|err| io_error(target.display(), err))?
                .unwrap_or_default();
            if current != expected {
                return Err(stale_conflict(path));
            }
            put(&target, content)
        };
        match op {
            ConflictOp::Write {
                path,
                expected,
                content,
                stage,
            } => {
                write(path, expected, content)?;
                if *stage {
                    git(&["add"], path)?;
                }
                Ok(())
            }
            ConflictOp::Restore {
                path,
                expected,
                content,
                reopen,
            } => {
                if *reopen {
                    // Brings the unmerged stages back (from the resolve-undo record).
                    let target = toplevel.join(path);
                    let was = files::absent_as_none(files::read(&target))
                        .map_err(|err| io_error(target.display(), err))?;
                    if let Err(err) = git(&["checkout", "-m"], path) {
                        // git writes the file before the index: a file left
                        // with markers would still be staged as resolved.
                        if let Some(was) = was {
                            if files::read(&target).ok().as_ref() != Some(&was) {
                                let _ = put(&target, &was);
                            }
                        }
                        return Err(err);
                    }
                    return put(&target, content);
                }
                write(path, expected, content)
            }
            ConflictOp::TakeSide { path, ours } => {
                git(
                    &["checkout", if *ours { "--ours" } else { "--theirs" }],
                    path,
                )?;
                git(&["add"], path)
            }
            ConflictOp::Remove { path } => git(&["rm", "-q", "--cached", "--ignore-unmatch"], path)
                .and_then(|()| {
                    let target = toplevel.join(path);
                    match files::remove_file(&target) {
                        Ok(()) => Ok(()),
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(err) => Err(io_error(target.display(), err)),
                    }
                }),
            ConflictOp::Stage { paths } => {
                let cmd = self.runner.write(toplevel).args(["add", "-A"]);
                run_with_paths(cmd, Some(paths), cancel)
            }
            ConflictOp::Reopen { path, base } => {
                // The unmerged stages come back from the resolve-undo record
                // (a file still conflicted keeps its own).
                git(&["update-index", "--unresolve"], path)?;
                let style = if *base { "--conflict=zdiff3" } else { "-m" };
                match git(&["checkout", style], path) {
                    // Only one side has the file (modify/delete): no markers to write.
                    Err(err) if err.stderr.contains("does not have all necessary versions") => {
                        Ok(())
                    }
                    result => result,
                }
            }
        }
    }

    pub(super) fn continue_operation_impl(
        &self,
        toplevel: &Path,
        operation: Operation,
        message: Option<&str>,
        options: CommitOptions,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let skip_hooks = options.skip_hooks;
        // Resolved files may have been edited after they were staged.
        let resolved: Vec<PathBuf> = self
            .resolved_paths_impl(toplevel, cancel)?
            .into_iter()
            .filter(|p| files::exists(toplevel.join(p)))
            .collect();
        if !resolved.is_empty() {
            let cmd = self.runner.write(toplevel).args(["add", "-A"]);
            run_with_paths(cmd, Some(&resolved), cancel)?;
        }
        let git = || self.runner.write(toplevel).cancel_token(cancel);
        match operation {
            Operation::Rebase { .. } => git().args(["rebase", "--continue"]).run().map(drop),
            Operation::ApplyMailbox => git().args(["am", "--continue"]).run().map(drop),
            _ => {
                let mut args: Vec<&str> = Vec::new();
                if options.unsigned {
                    args.extend(super::UNSIGNED);
                }
                args.push("commit");
                if skip_hooks {
                    args.push("--no-verify");
                }
                if options.sign_off {
                    args.push("--signoff");
                }
                let committed = match message.filter(|m| !m.trim().is_empty()) {
                    Some(message) => {
                        args.extend(["-F", "-"]);
                        git().args(&args).stdin(message.as_bytes().to_vec()).run()
                    }
                    None => {
                        args.push("--no-edit");
                        git().args(&args).run()
                    }
                };
                let options = CommitOptions {
                    amend: false,
                    ..options
                };
                committed.map_err(|err| self.hook_rejection(toplevel, err, options))?;
                // Several commits picked at once: git's sequencer has the
                // rest, applied once this one is committed.
                let command = match operation {
                    Operation::CherryPick => "cherry-pick",
                    Operation::Revert => "revert",
                    _ => return Ok(()),
                };
                if self.sequencer_pending(toplevel, cancel)? {
                    git().args([command, "--continue"]).run().map(drop)?;
                }
                Ok(())
            }
        }
    }

    /// The path of `name` in the git directory (`rev-parse --git-path`).
    pub(super) fn git_path(
        &self,
        toplevel: &Path,
        name: &str,
        cancel: &CancelToken,
    ) -> Result<PathBuf, GitError> {
        self.git_file(toplevel, name, cancel)
    }

    /// Where a sequence of picks (or reverts) started, while one is in
    /// progress: `sequencer/head`, which git writes for several commits only;
    /// for a `git am` in progress, where it started.
    pub(super) fn sequence_start_impl(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        let path = self.git_path(toplevel, "sequencer/head", cancel)?;
        let head = files::read_to_string(path)
            .ok()
            .map(|head| head.trim().to_owned())
            .filter(|head| !head.is_empty());
        match head {
            Some(head) => Ok(Some(head)),
            // A `git am` of several patches runs the same way.
            None => self.mailbox_start(toplevel, cancel),
        }
    }

    /// Whether git's sequencer has picks (or reverts) left to apply.
    fn sequencer_pending(&self, toplevel: &Path, cancel: &CancelToken) -> Result<bool, GitError> {
        let path = self.git_path(toplevel, "sequencer/todo", cancel)?;
        Ok(files::read_to_string(path).is_ok_and(|todo| {
            todo.lines()
                .any(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        }))
    }

    pub(super) fn skip_operation_impl(
        &self,
        toplevel: &Path,
        operation: Operation,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let args: &[&str] = match operation {
            Operation::Rebase { .. } => &["rebase", "--skip"],
            Operation::CherryPick => &["cherry-pick", "--skip"],
            Operation::Revert => &["revert", "--skip"],
            Operation::ApplyMailbox => &["am", "--skip"],
            Operation::Merge | Operation::Bisect => {
                return Err(GitError::new(
                    "skip",
                    GitErrorKind::Other,
                    "this operation cannot skip a commit",
                ))
            }
        };
        self.runner
            .write(toplevel)
            .args(args)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    pub(super) fn head_info_impl(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<HeadInfo, GitError> {
        use super::GitBackend;
        let Some(head) = self.resolve(repo, "HEAD", cancel)? else {
            return Ok(HeadInfo::default());
        };
        let refs = self.refs(repo, cancel)?;
        let branch = refs.iter().find(|r| r.is_head && r.target == head);
        let upstream = branch.and_then(|r| r.upstream.clone());
        let upstream_ref = upstream
            .as_ref()
            .and_then(|name| refs.iter().find(|r| &r.name == name));
        let upstream_gone = upstream.is_some() && upstream_ref.is_none();
        let outgoing = if let Some(remote) = upstream_ref {
            self.read(
                repo,
                &["rev-list", &head, "--not", remote.commit(), "--"],
                cancel,
            )?
            .stdout_text()
            .lines()
            .map(str::to_owned)
            .collect()
        } else if branch.is_some() {
            // Unpublished, or its upstream is gone: what publishing sends.
            self.unpublished_commits(repo, &head, cancel)?
        } else {
            Default::default()
        };
        let rewritten = match (branch, upstream_ref) {
            (Some(branch), Some(remote)) if !outgoing.is_empty() => {
                self.rewrote_upstream(repo, &branch.name, remote.commit(), &head, cancel)?
            }
            _ => false,
        };
        let unpushed = self.read(
            repo,
            &["rev-list", "-n1", &head, "--not", "--remotes"],
            cancel,
        )?;
        let undoable = if unpushed.stdout_text().trim() == head {
            let log = self.read(
                repo,
                &["log", "-1", UNDOABLE_LOG_FORMAT, &head, "--"],
                cancel,
            )?;
            parse_undoable(&log.stdout)
        } else {
            None
        };
        let mut stream = self
            .runner
            .read(repo)
            .args([
                "rev-list",
                "--branches",
                "--remotes",
                "--tags",
                "--not",
                &head,
            ])
            .stream()?;
        let mut output = Vec::new();
        (&mut stream)
            .take((NOT_IN_HEAD_LIMIT * 42) as u64)
            .read_to_end(&mut output)
            .map_err(|err| io_error("rev-list", err))?;
        stream.kill();
        let _ = stream.finish();
        let not_in_head = String::from_utf8_lossy(&output)
            .lines()
            .filter(|l| l.len() >= 40)
            .map(str::to_owned)
            .collect();
        let rewritable = match branch {
            Some(branch) => self.rewritable(repo, &refs, branch, &head, &outgoing, cancel)?,
            None => Rewritable::default(),
        };
        Ok(HeadInfo {
            undoable,
            not_in_head,
            rewritable,
            oid: Some(head),
            upstream,
            upstream_gone,
            upstream_oid: upstream_ref.map(|r| r.commit().to_owned()),
            outgoing,
            rewritten,
        })
    }

    /// The commits of `branch` (checked out at `head`) history editing can
    /// rewrite: back to the first merge, the root or the default branch
    /// (all of HEAD's history when `branch` is the default branch).
    fn rewritable(
        &self,
        repo: &Path,
        refs: &[Ref],
        branch: &Ref,
        head: &str,
        outgoing: &HashSet<String>,
        cancel: &CancelToken,
    ) -> Result<Rewritable, GitError> {
        let remote = branch
            .upstream
            .as_deref()
            .and_then(|u| u.strip_prefix("refs/remotes/"))
            .and_then(|u| u.split('/').next())
            .unwrap_or("origin");
        let mut excluded: Vec<String> = Vec::new();
        if let Some(base) = default_base(refs, Some(remote)) {
            let local = base
                .strip_prefix(&format!("{remote}/"))
                .unwrap_or(&base)
                .to_owned();
            if branch.short_name != local {
                for name in [
                    format!("refs/remotes/{base}"),
                    format!("refs/heads/{local}"),
                ] {
                    if refs.iter().any(|r| r.name == name) {
                        excluded.push(name);
                    }
                }
            }
        }
        let limit = format!("-n{}", REWRITABLE_LIMIT + 1);
        let mut args = vec![
            "log",
            "-z",
            "--first-parent",
            REWRITABLE_LOG_FORMAT,
            &limit,
            head,
        ];
        if !excluded.is_empty() {
            args.push("--not");
            args.extend(excluded.iter().map(String::as_str));
        }
        args.push("--");
        let log = self.read(repo, &args, cancel)?;
        let mut list = parse_rewritable(&log.stdout, head, outgoing);
        // With no remote branch at all nothing is pushed (`outgoing` is
        // then empty rather than the whole history).
        if outgoing.is_empty() && !self.has_remote_branches(repo, cancel)? {
            for commit in &mut list.commits {
                commit.pushed = false;
            }
        }
        Ok(list)
    }

    /// See [`HeadInfo::rewritten`]. `branch` is the full ref name.
    pub(super) fn rewrote_upstream(
        &self,
        repo: &Path,
        branch: &str,
        upstream: &str,
        head: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        let limit = format!("-n{}", REWRITE_CHECK_LIMIT + 1);
        let incoming = self.read(
            repo,
            &["log", "--format=%ae", &limit, upstream, "--not", head, "--"],
            cancel,
        )?;
        let authors: Vec<String> = incoming.stdout_text().lines().map(str::to_owned).collect();
        if authors.is_empty() || authors.len() > REWRITE_CHECK_LIMIT {
            return Ok(false);
        }
        // Who commits here (`user.email` or `GIT_AUTHOR_EMAIL`); unknown: not yours.
        let Ok(ident) = self.read(repo, &["var", "GIT_AUTHOR_IDENT"], cancel) else {
            return Ok(false);
        };
        let ident = ident.stdout_text();
        let email = ident
            .split_once('<')
            .and_then(|(_, rest)| rest.split_once('>'))
            .map_or("", |(email, _)| email.trim());
        if email.is_empty() || !authors.iter().all(|a| a.eq_ignore_ascii_case(email)) {
            return Ok(false);
        }
        let reflog_limit = format!("-n{REFLOG_CHECK_LIMIT}");
        let reflog = self.read(
            repo,
            &["log", "-g", "--format=%H", &reflog_limit, branch, "--"],
            cancel,
        )?;
        Ok(reflog.stdout_text().lines().any(|oid| oid == upstream))
    }

    pub(super) fn undo_commit_impl(
        &self,
        toplevel: &Path,
        oid: &str,
        mode: UndoMode,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        use super::GitBackend;
        if self.resolve(toplevel, "HEAD", cancel)?.as_deref() != Some(oid) {
            return Err(GitError::new(
                "undo commit",
                GitErrorKind::Stale,
                "HEAD moved since the commit was shown; refresh and try again",
            ));
        }
        let message = self.read(toplevel, &["log", "-1", "--format=%B", oid, "--"], cancel)?;
        let parents = self.read(
            toplevel,
            &["rev-list", "--parents", "-n1", oid, "--"],
            cancel,
        )?;
        let first_parent = parents
            .stdout_text()
            .split_whitespace()
            .nth(1)
            .map(str::to_owned);
        self.reset_back_to(toplevel, oid, first_parent.as_deref(), mode, cancel)?;
        Ok(message.stdout_text())
    }

    /// Takes back the commits from `target` (`None`: the branch was
    /// unborn) to HEAD, which must still be `head` (a run of commit groups).
    pub(super) fn undo_commits_to(
        &self,
        toplevel: &Path,
        head: &str,
        target: Option<&str>,
        mode: UndoMode,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        use super::GitBackend;
        if self.resolve(toplevel, "HEAD", cancel)?.as_deref() != Some(head) {
            return Err(GitError::new(
                "undo commit",
                GitErrorKind::Stale,
                "HEAD moved since the commits were made; refresh and try again",
            ));
        }
        self.reset_back_to(toplevel, head, target, mode, cancel)
    }

    /// Moves the branch from `head` back to `target` with `mode`; with no
    /// `target` the branch becomes unborn again, the files staying in the
    /// index as new files.
    fn reset_back_to(
        &self,
        toplevel: &Path,
        head: &str,
        target: Option<&str>,
        mode: UndoMode,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let git = |args: &[&str]| {
            self.runner
                .write(toplevel)
                .args(args)
                .cancel_token(cancel)
                .run()
                .map(drop)
        };
        match (target, mode) {
            (Some(parent), UndoMode::KeepChanges) => git(&["reset", "-q", "--mixed", parent]),
            (Some(parent), UndoMode::RemoveMerge) => self.reset_keep_impl(toplevel, parent, cancel),
            (None, _) => {
                let branch = self.read(toplevel, &["symbolic-ref", "-q", "HEAD"], cancel)?;
                git(&["update-ref", "-d", branch.stdout_text().trim(), head])
            }
        }
    }
}
