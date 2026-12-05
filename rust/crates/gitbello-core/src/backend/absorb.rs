//! Absorb's git calls (`crate::absorb`, UX.md History editing): where the
//! source's hunks go, the fixup commits, the rebase, and the working copy
//! put back exactly as it was.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{run_with_paths, CliBackend, GitBackend, IndexWrite};
use crate::absorb::{
    self, parse_hunks, parse_log_changes, parse_log_patches, parse_raw, Absorption, FileChange,
    FileHunks, SourceFile, ABSORB_LOG_FORMAT,
};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::history_edit::{Rewritable, RewritePlan};
use crate::repo::detect_operation;

/// Name of Absorb's temporary index under the worktree's git dir.
const ABSORB_INDEX: &str = "gitbello-absorb-index";

/// Pathspecs longer than this (in bytes) are left out of the walk's patch
/// read, which then reads every file (command lines are limited).
const PATHSPEC_LIMIT: usize = 16_000;

/// What Absorb takes its changes from, ready for the backend.
#[derive(Debug, Clone)]
pub enum AbsorbInput {
    /// The ticked changes, as the commit button would write them.
    Working(IndexWrite),
    /// A commit of the current branch.
    Commit(String),
}

fn stale(message: &str) -> GitError {
    GitError::new("absorb", GitErrorKind::Stale, message)
}

/// `-U0` diff arguments, stable whatever the user's config.
const U0_ARGS: &[&str] = &[
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-relative",
    "--no-color",
    "--unified=0",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// Removes a temporary index and its lock.
fn remove_index(index: &Path) {
    let _ = fs::remove_file(index);
    let _ = fs::remove_file(index.with_extension("lock"));
}

fn null_paths(output: &[u8]) -> Vec<PathBuf> {
    output
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .map(crate::repo::git_path)
        .collect()
}

impl CliBackend {
    fn absolute_git_path(
        &self,
        toplevel: &Path,
        name: &str,
        cancel: &CancelToken,
    ) -> Result<PathBuf, GitError> {
        let args = ["rev-parse", "--path-format=absolute", "--git-path", name];
        Ok(PathBuf::from(
            self.read(toplevel, &args, cancel)?.stdout_text().trim(),
        ))
    }

    /// The tree the ticked changes would commit (built in a temporary
    /// index from HEAD, as a commit is).
    fn picked_tree(
        &self,
        toplevel: &Path,
        write: &IndexWrite,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let index = self.absolute_git_path(toplevel, ABSORB_INDEX, cancel)?;
        remove_index(&index);
        let tree = self
            .write_selection_index(toplevel, &index, "HEAD", write, cancel)
            .and_then(|()| {
                self.runner
                    .write(toplevel)
                    .env("GIT_INDEX_FILE", &index)
                    .args(["write-tree"])
                    .cancel_token(cancel)
                    .run()
            });
        remove_index(&index);
        Ok(tree?.stdout_text().trim().to_owned())
    }

    /// A commit of `tree` on `parent` with `message`, made without touching
    /// a ref (author and committer from the user's config).
    fn commit_object(
        &self,
        toplevel: &Path,
        tree: &str,
        parent: &str,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let out = self
            .runner
            .write(toplevel)
            .args(["commit-tree", tree, "-p", parent, "-F", "-"])
            .stdin(message.as_bytes().to_vec())
            .cancel_token(cancel)
            .run()?;
        Ok(out.stdout_text().trim().to_owned())
    }

    /// The tree `base` (a commit) with `patches` applied (`--unidiff-zero`).
    fn patched_tree(
        &self,
        toplevel: &Path,
        base: &str,
        patches: &[Vec<u8>],
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let index = self.absolute_git_path(toplevel, ABSORB_INDEX, cancel)?;
        remove_index(&index);
        let git = || {
            self.runner
                .write(toplevel)
                .env("GIT_INDEX_FILE", &index)
                .cancel_token(cancel)
        };
        let result = (|| {
            git().args(["read-tree", base]).run()?;
            for patch in patches {
                git()
                    .args([
                        "apply",
                        "--cached",
                        "--unidiff-zero",
                        "--whitespace=nowarn",
                        "-",
                    ])
                    .stdin(patch.clone())
                    .run()?;
            }
            git().args(["write-tree"]).run()
        })();
        remove_index(&index);
        Ok(result?.stdout_text().trim().to_owned())
    }

    fn tree_of(
        &self,
        toplevel: &Path,
        rev: &str,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let spec = format!("{rev}^{{tree}}");
        Ok(self
            .read(toplevel, &["rev-parse", "--verify", "-q", &spec], cancel)?
            .stdout_text()
            .trim()
            .to_owned())
    }

    /// `(parent commit or empty tree, source tree-ish, source index)`.
    fn absorb_sides(
        &self,
        toplevel: &Path,
        source: &AbsorbInput,
        list: &Rewritable,
        cancel: &CancelToken,
    ) -> Result<(String, String, Option<usize>), GitError> {
        if self.resolve(toplevel, "HEAD", cancel)?.as_deref() != Some(list.head.as_str()) {
            return Err(stale("HEAD moved; refresh and try again"));
        }
        match source {
            AbsorbInput::Working(write) => Ok((
                list.head.clone(),
                self.picked_tree(toplevel, write, cancel)?,
                None,
            )),
            AbsorbInput::Commit(oid) => {
                let i = list
                    .index(oid)
                    .ok_or_else(|| stale("That commit can no longer be edited"))?;
                let parent = match &list.commits[i].parent {
                    Some(parent) => parent.clone(),
                    None => self.empty_tree(toplevel, cancel)?,
                };
                Ok((parent, oid.clone(), Some(i)))
            }
        }
    }

    /// One file's `-U0` diff between two tree-ishes.
    fn u0_diff(
        &self,
        toplevel: &Path,
        from: &str,
        to: &str,
        paths: &[&str],
        renames: bool,
        cancel: &CancelToken,
    ) -> Result<FileHunks, GitError> {
        let mut cmd = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(U0_ARGS)
            .args(self.algorithm(toplevel, cancel).arg())
            .arg(if renames { "-M" } else { "--no-renames" })
            .args([from, to, "--"]);
        for path in paths {
            cmd = cmd.arg(path);
        }
        Ok(parse_hunks(&cmd.cancel_token(cancel).run()?.stdout))
    }

    pub(super) fn absorb_check_impl(
        &self,
        toplevel: &Path,
        source: &AbsorbInput,
        list: &Rewritable,
        cancel: &CancelToken,
    ) -> Result<Absorption, GitError> {
        let (parent, tree, source_index) = self.absorb_sides(toplevel, source, list, cancel)?;
        let raw = self.read(
            toplevel,
            &[
                "diff-tree",
                "-r",
                "-z",
                "--raw",
                "--no-renames",
                &parent,
                &tree,
            ],
            cancel,
        )?;
        // One diff for every modified file of the source.
        let raw = parse_raw(&raw.stdout);
        let mut source_diffs: HashMap<String, FileHunks> = HashMap::new();
        if raw.iter().any(|(status, _, _)| *status == b'M') {
            let out = self
                .runner
                .read(toplevel)
                .args(U0_ARGS)
                .args(self.algorithm(toplevel, cancel).arg())
                .args(["--no-renames", &parent, &tree, "--"])
                .cancel_token(cancel)
                .run()?;
            let mut marked = b"\x01source\n".to_vec();
            marked.extend_from_slice(&out.stdout);
            if let Some((_, files)) = parse_log_patches(&marked).pop() {
                source_diffs.extend(files);
            }
        }
        let mut files = Vec::new();
        for (status, path, mode_changed) in raw {
            let diff = match status {
                b'M' => source_diffs.remove(&path).unwrap_or_default(),
                _ => FileHunks::default(),
            };
            files.push(SourceFile {
                path,
                status,
                mode_changed,
                diff,
            });
        }
        let from = source_index.map_or(0, |i| i + 1);
        let commits = &list.commits[from.min(list.commits.len())..];
        let (Some(first), Some(last)) = (commits.first(), commits.last()) else {
            return absorb::absorb(list, source_index, &files, &[], |_, _| {
                Ok::<_, GitError>(FileHunks::default())
            });
        };
        if files.iter().all(|f| f.diff.hunks.is_empty()) {
            return absorb::absorb(list, source_index, &files, &[], |_, _| {
                Ok::<_, GitError>(FileHunks::default())
            });
        }
        // The walked commits: `first` back to `last`.
        let mut range = vec![first.oid.clone()];
        if let Some(parent) = &last.parent {
            range.extend(["--not".to_owned(), parent.clone()]);
        }
        let algorithm = self.algorithm(toplevel, cancel).arg();
        let log = |extra: &[&str], paths: &[String]| {
            self.runner
                .read(toplevel)
                .env("GIT_LITERAL_PATHSPECS", "1")
                .args([
                    "log",
                    "--first-parent",
                    "-M",
                    "--no-color",
                    ABSORB_LOG_FORMAT,
                ])
                .args(extra)
                .args(algorithm)
                .args(&range)
                .arg("--")
                .args(paths)
                .cancel_token(cancel)
                .run()
        };
        let out = log(&["-z", "--name-status"], &[])?;
        let walk = parse_log_changes(&out.stdout);
        if walk.len() != commits.len() || walk.iter().zip(commits).any(|(w, c)| w.oid != c.oid) {
            return Err(stale("The branch changed; refresh and try again"));
        }
        // Every walked commit's hunks of those files, in one read.
        let names = absorb::walk_names(&files, &walk);
        let paths = if names.iter().map(String::len).sum::<usize>() < PATHSPEC_LIMIT {
            names
        } else {
            Vec::new()
        };
        let out = log(
            &[
                "-p",
                "--unified=0",
                "--no-ext-diff",
                "--no-textconv",
                "--no-relative",
                "--src-prefix=a/",
                "--dst-prefix=b/",
            ],
            &paths,
        )?;
        let index: HashMap<&str, usize> = walk
            .iter()
            .enumerate()
            .map(|(i, c)| (c.oid.as_str(), i))
            .collect();
        let mut patches: HashMap<(usize, String), FileHunks> = HashMap::new();
        for (oid, files) in parse_log_patches(&out.stdout) {
            if let Some(&i) = index.get(oid.as_str()) {
                for (path, hunks) in files {
                    patches.insert((i, path), hunks);
                }
            }
        }
        let mut empty_tree: Option<String> = None;
        absorb::absorb(
            list,
            source_index,
            &files,
            &walk,
            |i, change: &FileChange| {
                if let Some(hit) = patches.get(&(i, change.path.clone())) {
                    return Ok(hit.clone());
                }
                // Not in the log's patch (it should be): read it alone.
                let commit = &commits[i];
                let parent = match (&commit.parent, &empty_tree) {
                    (Some(parent), _) => parent.clone(),
                    (None, Some(tree)) => tree.clone(),
                    (None, None) => {
                        let tree = self.empty_tree(toplevel, cancel)?;
                        empty_tree = Some(tree.clone());
                        tree
                    }
                };
                let mut paths = vec![change.path.as_str()];
                if let Some(old) = &change.old_path {
                    paths.push(old);
                }
                self.u0_diff(toplevel, &parent, &commit.oid, &paths, true, cancel)
            },
        )
    }

    /// Runs `plan` with the working copy's tracked changes on an automatic
    /// shelf (`shelf_message`), then puts them back exactly: every file as
    /// it was, and the index as it was except for `moved` paths, which
    /// take the new HEAD (as after a commit). With `expected`, HEAD must end
    /// with that tree, else the branch goes back. A conflicting rebase keeps
    /// the shelf until it is finished.
    fn rewrite_keeping_files(
        &self,
        toplevel: &Path,
        plan: &RewritePlan,
        expected: Option<&str>,
        moved: &[PathBuf],
        shelf_message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let before = self
            .resolve(toplevel, "HEAD", cancel)?
            .ok_or_else(|| stale("No commit checked out"))?;
        let created = self
            .runner
            .write(toplevel)
            .args(["stash", "create"])
            .cancel_token(cancel)
            .run()?;
        let shelf = Some(created.stdout_text().trim().to_owned()).filter(|s| !s.is_empty());
        if let Some(shelf) = &shelf {
            let _lock = self.shelf_lock(toplevel, cancel)?;
            self.store_shelf_unlocked(toplevel, shelf, shelf_message, cancel)?;
        }
        // From here on the changes are on the shelf: finishing must not be cut short.
        let finish = CancelToken::new();
        let put_back = |moved: &[PathBuf]| -> Result<(), GitError> {
            let Some(shelf) = &shelf else { return Ok(()) };
            self.restore_exactly(toplevel, &before, shelf, moved, &finish)?;
            self.drop_shelf(toplevel, shelf, &finish)
        };
        if shelf.is_some() {
            if let Err(err) = self
                .runner
                .write(toplevel)
                .args(["reset", "-q", "--hard", "HEAD"])
                .cancel_token(cancel)
                .run()
            {
                put_back(&[])?;
                return Err(err);
            }
        }
        if let Err(err) = self.rewrite_history_impl(toplevel, plan, cancel) {
            let paths = self.repo_paths(toplevel, &finish)?;
            let head = self.resolve(toplevel, "HEAD", &finish)?;
            if detect_operation(&paths.git_dir).is_none() && head.as_deref() == Some(&before) {
                put_back(&[])?;
            }
            return Err(err);
        }
        if let Some(expected) = expected {
            if self.tree_of(toplevel, "HEAD", &finish)? != expected {
                self.runner
                    .write(toplevel)
                    .args(["reset", "-q", "--hard", &before])
                    .cancel_token(&finish)
                    .run()?;
                put_back(&[])?;
                return Err(GitError::new(
                    "absorb",
                    GitErrorKind::UnexpectedOutput,
                    "The edit did not give the expected files, so the branch was put back",
                ));
            }
        }
        put_back(moved)
    }

    /// Puts the working copy's tracked files back as `shelf` (a `stash
    /// create` commit on `before`) has them, and the index entries it
    /// staged except `moved` paths'.
    fn restore_exactly(
        &self,
        toplevel: &Path,
        before: &str,
        shelf: &str,
        moved: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let changed = |to: &str| -> Result<Vec<PathBuf>, GitError> {
            let out = self.read(
                toplevel,
                &[
                    "diff-tree",
                    "-r",
                    "-z",
                    "--no-renames",
                    "--name-only",
                    before,
                    to,
                ],
                cancel,
            )?;
            Ok(null_paths(&out.stdout))
        };
        let files = changed(shelf)?;
        run_with_paths(
            self.runner.write(toplevel).args([
                "restore",
                &format!("--source={shelf}"),
                "--worktree",
            ]),
            Some(&files),
            cancel,
        )?;
        let index = format!("{shelf}^2");
        let staged: Vec<PathBuf> = changed(&index)?
            .into_iter()
            .filter(|p| !moved.contains(p))
            .collect();
        run_with_paths(
            self.runner
                .write(toplevel)
                .args(["restore", &format!("--source={index}"), "--staged"]),
            Some(&staged),
            cancel,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn absorb_impl(
        &self,
        toplevel: &Path,
        source: &AbsorbInput,
        list: &Rewritable,
        include_pushed: bool,
        skipped: &[(String, String)],
        shelf_message: &str,
        cancel: &CancelToken,
    ) -> Result<Absorption, GitError> {
        let absorption = self
            .absorb_check_impl(toplevel, source, list, cancel)?
            .without(skipped);
        let mut fixups = Vec::new();
        for target in absorption.taken(include_pushed) {
            let patches = absorb::target_patches(target);
            let tree = self.patched_tree(toplevel, &target.oid, &patches, cancel)?;
            let message = format!("fixup! {}", target.subject);
            fixups.push((
                target.index,
                self.commit_object(toplevel, &tree, &target.oid, &message, cancel)?,
            ));
        }
        let drop = absorption
            .source_index
            .filter(|_| absorption.empties_source(include_pushed));
        let plan = absorb::fixup_plan(list, &fixups, drop)
            .ok_or_else(|| GitError::new("absorb", GitErrorKind::Stale, "Nothing to absorb"))?;
        match source {
            AbsorbInput::Commit(_) => {
                let expected = self.tree_of(toplevel, &list.head, cancel)?;
                self.rewrite_history_impl(toplevel, &plan, cancel)?;
                let finish = CancelToken::new();
                if self.tree_of(toplevel, "HEAD", &finish)? != expected {
                    // Local changes were stashed around the rebase: `--keep`
                    // refuses rather than touch them.
                    self.runner
                        .write(toplevel)
                        .args(["reset", "-q", "--keep", &list.head])
                        .cancel_token(&finish)
                        .run()?;
                    return Err(GitError::new(
                        "absorb",
                        GitErrorKind::UnexpectedOutput,
                        "The edit did not give the expected files, so the branch was put back",
                    ));
                }
            }
            AbsorbInput::Working(_) => {
                let patches = absorb::source_patches(&absorption, include_pushed);
                let expected = self.patched_tree(toplevel, &list.head, &patches, cancel)?;
                let moved: Vec<PathBuf> = absorption
                    .taken(include_pushed)
                    .flat_map(|t| &t.hunks)
                    .map(|p| crate::repo::git_path(p.source_path.as_bytes()))
                    .collect();
                self.rewrite_keeping_files(
                    toplevel,
                    &plan,
                    Some(&expected),
                    &moved,
                    shelf_message,
                    cancel,
                )?;
            }
        }
        Ok(absorption)
    }

    pub(super) fn fold_in_impl(
        &self,
        toplevel: &Path,
        write: &IndexWrite,
        list: &Rewritable,
        target: usize,
        shelf_message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let commit = list
            .commits
            .get(target)
            .ok_or_else(|| stale("That commit can no longer be edited"))?;
        if self.resolve(toplevel, "HEAD", cancel)?.as_deref() != Some(list.head.as_str()) {
            return Err(stale("HEAD moved; refresh and try again"));
        }
        let tree = self.picked_tree(toplevel, write, cancel)?;
        let changed = self.read(
            toplevel,
            &[
                "diff-tree",
                "-r",
                "-z",
                "--no-renames",
                "--name-only",
                &list.head,
                &tree,
            ],
            cancel,
        )?;
        let moved = null_paths(&changed.stdout);
        if moved.is_empty() {
            return Err(GitError::new(
                "fold in",
                GitErrorKind::Stale,
                "Nothing included",
            ));
        }
        let message = format!("fixup! {}", commit.subject);
        let fixup = self.commit_object(toplevel, &tree, &list.head, &message, cancel)?;
        let plan = absorb::fixup_plan(list, &[(target, fixup)], None)
            .ok_or_else(|| stale("That commit can no longer be edited"))?;
        self.rewrite_keeping_files(toplevel, &plan, None, &moved, shelf_message, cancel)
    }

    /// The later commits (newest first) that folding the ticked changes into
    /// commit `target` would conflict with: the fixup is merged onto the
    /// target in memory (`git merge-tree`, as the rebase's first pick of it
    /// would be), and the commits after the target that change a file the
    /// merge conflicts on are named. Nothing is written but objects.
    pub(super) fn fold_in_check_impl(
        &self,
        toplevel: &Path,
        write: &IndexWrite,
        list: &Rewritable,
        target: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let commit = list
            .commits
            .get(target)
            .ok_or_else(|| stale("That commit can no longer be edited"))?;
        if target == 0 {
            return Ok(Vec::new());
        }
        let tree = self.picked_tree(toplevel, write, cancel)?;
        // A throwaway commit (merge-tree takes commits): a fixed identity,
        // so the check works without the user's.
        let fixup = self
            .runner
            .read(toplevel)
            .env("GIT_AUTHOR_NAME", "gitbello")
            .env("GIT_AUTHOR_EMAIL", "gitbello@localhost")
            .env("GIT_COMMITTER_NAME", "gitbello")
            .env("GIT_COMMITTER_EMAIL", "gitbello@localhost")
            .args(["commit-tree", &tree, "-p", &list.head, "-m", "fold in"])
            .cancel_token(cancel)
            .run()?
            .stdout_text()
            .trim()
            .to_owned();
        let merged = self.merge_tree(toplevel, &commit.oid, &fixup, Some(&list.head), cancel)?;
        let files: Vec<&Path> = merged.conflicts.iter().map(|c| c.path.as_path()).collect();
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let range = format!("{}..{}", commit.oid, list.head);
        let log = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["log", "--first-parent", "--format=%H", &range, "--"])
            .args(&files)
            .cancel_token(cancel)
            .run()?;
        Ok(log
            .stdout_text()
            .lines()
            .map(str::to_owned)
            .filter(|oid| list.index(oid).is_some_and(|i| i < target))
            .collect())
    }

    /// Moves the branch from `after` back to `before` keeping every file
    /// as it is: the index entries the edit changed go back too.
    pub(super) fn undo_keeping_files_impl(
        &self,
        toplevel: &Path,
        after: &str,
        before: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if self.resolve(toplevel, "HEAD", cancel)?.as_deref() != Some(after) {
            return Err(GitError::new(
                "undo",
                GitErrorKind::Stale,
                "HEAD moved since the edit; refresh and try again",
            ));
        }
        let out = self.read(
            toplevel,
            &[
                "diff-tree",
                "-r",
                "-z",
                "--no-renames",
                "--name-only",
                before,
                after,
            ],
            cancel,
        )?;
        let paths = null_paths(&out.stdout);
        self.runner
            .write(toplevel)
            .args(["reset", "-q", "--soft", before])
            .cancel_token(cancel)
            .run()?;
        run_with_paths(
            self.runner.write(toplevel).args(["reset", "-q", before]),
            Some(&paths),
            &CancelToken::new(),
        )
    }
}
