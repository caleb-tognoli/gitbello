//! The `GitBackend` trait and its git CLI implementation (ARCHITECTURE §3.3).
//!
//! Reads, plus the writes of the milestones so far (staging, commits,
//! discards, sync, branches, tags, cherry-picks and merges).
//! Commands that take paths run in the worktree root with literal pathspecs,
//! so status paths can be passed back unchanged.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs; // fs: local (only on lines marked so)

use crate::files;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::blame::{BlameBlock, BlameOptions, BlameSource};
use crate::changes::IndexEntry;
use crate::compare::{CompareRequest, Comparison};
use crate::diff::{
    parse_diff, untracked_diff, DiffContent, DiffKind, DiffTarget, FileDiff, PatchMode,
};
use crate::files_view::listing::{Entry, EntryKind};
use crate::git::{
    CancelToken, GitCommand, GitError, GitErrorKind, GitOutput, GitRunner, GitStream, Progress,
};
use crate::ignore::IgnoreMatch;
use crate::line_log::{LineCommit, LineRange};
use crate::merge::{
    ConflictFile, ConflictKind, ConflictOp, HeadInfo, MergeMode, MergePreview, OperationDetails,
    PickCheck, RebaseCheck, UndoMode,
};
use crate::new_repo::{init_folder_error, CloneOptions};
use crate::ops::{CheckoutTarget, PullMode, RefOp, SyncOp, WorktreeOp};
use crate::path_log::PathCommit;
use crate::repo::{
    apply_checkouts, apply_numstat, detect_operation, parse_checkouts, parse_commit_header,
    parse_commit_numstat, parse_name_status, parse_refs, parse_remote_urls, parse_repo_paths,
    parse_stash_list, parse_status, parse_worktrees, CommitDetails, Operation, ParseError, Ref,
    Remote, RepoPaths, RepoStatus, ShelfFile, StashEntry, Worktree, COMMIT_SHOW_FORMAT, REFS_ARGS,
    REPO_PATHS_ARGS, STASH_LIST_ARGS, STATUS_ARGS, WORKTREES_ARGS,
};
use crate::ssh::folder::{self, FolderState};
use crate::ssh::{Location, RemoteError};
use crate::worktrees::new_worktree_path_error;

mod absorb;
mod activity;
mod amend;
mod apply;
mod arrange;
mod blame;
mod commit_chunk;
mod commit_run;
mod compare;
mod decoded;
mod files_view;
mod grep;
mod identity;
mod ignore;
mod line_log;
mod merge;
mod merged;
mod moves;
mod oplog;
mod patch;
mod path_log;
mod people;
mod profiles;
mod range_diff;
mod read_cache;
mod restack;
mod shelf_files;
mod shelf_parts;
mod shelf_worktree;
mod stack;
mod stash_counts;
mod tags;
mod trust;

pub use absorb::AbsorbInput;
pub use activity::{parse_ident_email, ActivityLog, LoggedCommit, ReflogEntry};
pub use amend::AmendSnapshot;
pub use apply::IndexBackup;
pub use commit_chunk::{
    ChunkDiff, ALONE_BINARY, ALONE_CHUNK_TOO_LARGE, ALONE_NOT_COMMIT, ALONE_UNMATCHED,
};
pub use merged::{ContentMerge, CONTENT_MERGE_LIMIT};

/// A shelf replacement, retained to undo a per-file discard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfChange {
    pub old_oid: String,
    pub new_oid: Option<String>,
    pub subject: String,
}

/// What [`GitBackend::shelve_selection`] puts on a shelf: files whole, as
/// `git stash push` takes them, and lines of tracked files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShelfSelection {
    /// Tracked files taken whole (rename sources included); what is staged
    /// in them stays staged in the shelf.
    pub tracked: Vec<PathBuf>,
    /// Untracked files taken whole.
    pub untracked: Vec<PathBuf>,
    /// Tracked files HEAD has, taken in part.
    pub parts: Vec<ShelfPart>,
}

impl ShelfSelection {
    pub fn is_empty(&self) -> bool {
        self.tracked.is_empty() && self.untracked.is_empty() && self.parts.is_empty()
    }
}

/// Lines of one file for a shelf, as two patches built from its diff
/// against HEAD with the same lines picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfPart {
    pub path: PathBuf,
    /// HEAD's version to HEAD's plus the lines (applied with `--cached`).
    pub add: Vec<u8>,
    /// The working copy to the working copy without the lines (applied with `-R`).
    pub remove: Vec<u8>,
}

/// What [`GitBackend::blob_at`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlobAt {
    /// The spec names nothing, or something other than a blob.
    Missing,
    Read {
        oid: String,
        bytes: Vec<u8>,
    },
    /// Larger than the limit asked for; not read.
    TooLarge {
        oid: String,
        size: u64,
    },
}

/// A path with its lines added and removed (`None`: binary), as
/// `git diff --numstat` gives them.
pub type FileNumstat = (PathBuf, Option<(u32, u32)>);

/// The commit a typed revision names ([`GitBackend::find_commit`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundCommit {
    pub oid: String,
    pub subject: String,
    pub author: String,
}

/// Read access to a repository. `repo` is any directory inside a worktree (or
/// a bare repository). Implementations must be usable from worker threads.
pub trait GitBackend: Send + Sync {
    fn repo_paths(&self, repo: &Path, cancel: &CancelToken) -> Result<RepoPaths, GitError>;
    /// Root of the worktree containing `repo` (fails in a bare repository).
    fn toplevel(&self, repo: &Path, cancel: &CancelToken) -> Result<PathBuf, GitError>;
    fn status(&self, repo: &Path, cancel: &CancelToken) -> Result<RepoStatus, GitError>;
    /// Pairs `status`'s deleted and untracked files that git sees as the
    /// same file moved into one renamed change (see [`crate::moves`]).
    fn pair_moves(
        &self,
        _repo: &Path,
        _status: &mut RepoStatus,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Ok(())
    }
    fn refs(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<Ref>, GitError>;
    fn worktrees(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<Worktree>, GitError>;
    fn operation(&self, repo: &Path, cancel: &CancelToken) -> Result<Option<Operation>, GitError>;
    fn stashes(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<StashEntry>, GitError>;
    /// [`GitBackend::stashes`] with each entry's file count (the stash
    /// refresh behind the Shelves view; writes use the cheaper list).
    fn counted_stashes(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<StashEntry>, GitError> {
        self.stashes(repo, cancel)
    }
    /// Whether the worktree at `toplevel` holds exactly shelf `oid` as a
    /// restore left it (tracked, staged and the shelf's untracked files);
    /// other untracked files do not count. Undoing Restore in new worktree
    /// asks it.
    fn worktree_holds_shelf(
        &self,
        _toplevel: &Path,
        _oid: &str,
        _cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        Ok(false)
    }
    /// The subset of `paths` that git ignores (used by the watcher to skip
    /// changes in build output and similar).
    fn ignored(
        &self,
        repo: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError>;
    /// The subset of `paths` (relative to `repo`'s worktree) that the index
    /// tracks, read without touching the files themselves (used by the watcher
    /// to hold refreshes while tracked files are still being written).
    fn tracked(
        &self,
        _repo: &Path,
        _paths: &[PathBuf],
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Ok(Vec::new())
    }

    /// The line diff `repo`'s diffs run with (see [`DiffAlgorithm`]).
    fn diff_algorithm(&self, _repo: &Path, _cancel: &CancelToken) -> DiffAlgorithm {
        DiffAlgorithm::Histogram
    }

    /// Diff of one file. `toplevel` is the worktree root. Output larger than
    /// `limit` bytes is not parsed and comes back as [`DiffContent::TooLarge`].
    fn diff(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        limit: Option<usize>,
        cancel: &CancelToken,
    ) -> Result<FileDiff, GitError>;
    /// The diffs of several files of one commit (`targets`: commit diffs of
    /// one commit, all with the same whitespace setting; or working-tree
    /// diffs against HEAD, without moves), read with one `git diff-tree`
    /// (`git diff HEAD`) and split per file, in `targets`' order. A file whose
    /// diff passes `limit` bytes is [`FileDiff::too_large`], as [`Self::diff`]
    /// makes it; past `cap` bytes in all, every file is read alone. A file
    /// read alone ([`ChunkDiff::Alone`]) is left to [`Self::diff`].
    fn commit_file_diffs(
        &self,
        toplevel: &Path,
        targets: &[DiffTarget],
        limit: usize,
        cap: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<ChunkDiff>, GitError> {
        let _ = (toplevel, limit, cap, cancel);
        Ok(vec![ChunkDiff::Alone(ALONE_UNMATCHED); targets.len()])
    }
    /// The content of blob `oid`, or `None` when it is larger than `limit`
    /// bytes (the old side of a diff, for showing the lines between hunks).
    fn blob(
        &self,
        repo: &Path,
        oid: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Option<Vec<u8>>, GitError>;
    /// [`Self::blob`] for each of `oids`, with one `git cat-file --batch`;
    /// `None` for one missing, not a blob or over `limit` bytes.
    fn blobs(
        &self,
        repo: &Path,
        oids: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<Option<Vec<u8>>>, GitError> {
        oids.iter()
            .map(|oid| self.blob(repo, oid, limit, cancel))
            .collect()
    }
    /// The first `bytes` bytes of blob `oid` (all of it when shorter), for
    /// a file's first line; `None` when the read was cancelled.
    fn blob_head(
        &self,
        _repo: &Path,
        _oid: &str,
        _bytes: usize,
        _cancel: &CancelToken,
    ) -> Result<Option<Vec<u8>>, GitError> {
        Ok(None)
    }
    /// Whether git converts the file at `path` between the working copy and
    /// its commits beyond line endings (a filter such as Git LFS, another
    /// encoding, `$Id$`).
    fn converts(
        &self,
        _toplevel: &Path,
        _path: &str,
        _cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        Ok(false)
    }
    /// The blob `spec` names (`<rev>:<path>`, `:<path>` for the index) with
    /// its id, in one read; only its size when larger than `limit` bytes.
    fn blob_at(
        &self,
        _repo: &Path,
        _spec: &str,
        _limit: usize,
        _cancel: &CancelToken,
    ) -> Result<BlobAt, GitError> {
        Ok(BlobAt::Missing)
    }
    /// Full message of the HEAD commit (for amending).
    fn head_message(&self, repo: &Path, cancel: &CancelToken) -> Result<String, GitError>;
    /// The newest `count` commits of HEAD, newest first: `(hash, subject,
    /// author)`; none in a repository without commits.
    fn recent_commits(
        &self,
        _repo: &Path,
        _count: usize,
        _cancel: &CancelToken,
    ) -> Result<Vec<(String, String, String)>, GitError> {
        Ok(Vec::new())
    }
    /// The commit `rev` names (anything git resolves to one); `None` when it
    /// names none, or several (`a..b`). One git process.
    fn find_commit(
        &self,
        _repo: &Path,
        _rev: &str,
        _cancel: &CancelToken,
    ) -> Result<Option<FoundCommit>, GitError> {
        Ok(None)
    }
    /// The commit message template (`commit.template`, a path relative to
    /// `toplevel` when not absolute) cleaned as `git commit` shows it (see
    /// [`crate::commit_message`]); `None` when unset, unreadable, too large
    /// or only comments.
    fn commit_template(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        Ok(None)
    }

    /// `git add -A` of `paths` (worktree-root relative), or of everything.
    fn stage(
        &self,
        toplevel: &Path,
        paths: Option<&[PathBuf]>,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Resets `paths` (or the whole index) to HEAD; works on an unborn branch.
    fn unstage(
        &self,
        toplevel: &Path,
        paths: Option<&[PathBuf]>,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Commits the index with `message` (passed on stdin). Hooks run; their
    /// output is in the error's stderr when they reject the commit.
    fn commit(
        &self,
        toplevel: &Path,
        message: &str,
        amend: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Commits `write` (or amends HEAD with it) through a temporary index
    /// that starts as `write.base` or HEAD's tree, so a failure or a rejecting
    /// hook leaves the real index untouched. After the commit, `write.paths`
    /// are reset to it in the real index. A failure that a pre-commit or
    /// commit-msg hook caused has kind [`GitErrorKind::HookRejected`].
    fn commit_selection(
        &self,
        toplevel: &Path,
        write: &IndexWrite,
        message: &str,
        options: CommitOptions,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;

    fn prepare_amend(
        &self,
        _repo: &Path,
        _head: &str,
        _write: &IndexWrite,
        _cancel: &CancelToken,
    ) -> Result<AmendSnapshot, GitError> {
        Err(GitError::new(
            "amend",
            GitErrorKind::Other,
            "amend is not supported by this backend",
        ))
    }

    fn amend_changes(
        &self,
        _repo: &Path,
        _snapshot: &AmendSnapshot,
        _cancel: &CancelToken,
    ) -> Result<RepoStatus, GitError> {
        Err(GitError::new(
            "amend",
            GitErrorKind::Other,
            "amend is not supported by this backend",
        ))
    }

    /// A commit's header and changed files (against its first parent).
    fn commit_details(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<CommitDetails, GitError>;

    /// Applies a patch from [`crate::diff::build_patch`] as `mode` says,
    /// after checking `guard` (the file still matches the diff) and
    /// `git apply --check`.
    fn apply_patch(
        &self,
        toplevel: &Path,
        patch: &[u8],
        mode: PatchMode,
        guard: &PatchGuard,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// What `git apply --check` says about a patch file's bytes (and, when
    /// it refuses, `git apply --3way --check`), against the working copy.
    fn check_patch(
        &self,
        _toplevel: &Path,
        _patch: &[u8],
        _cancel: &CancelToken,
    ) -> Result<crate::apply_patch::ApplyCheck, GitError> {
        Err(unsupported("apply patch"))
    }
    /// Applies a patch file's bytes to the working copy (`git apply`), or
    /// with `three_way` to the index and working copy, leaving conflicts
    /// (`git apply --3way`, which succeeds then).
    fn apply_patch_file(
        &self,
        _toplevel: &Path,
        _patch: &[u8],
        _three_way: bool,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("apply patch"))
    }
    /// Makes commits of a mailbox's patches on HEAD (`git am --3way`).
    /// Returns whether it stopped at a patch (an operation in progress).
    fn apply_mailbox(
        &self,
        _toplevel: &Path,
        _patch: &[u8],
        _cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        Err(unsupported("apply patch"))
    }
    /// The index entries of `paths`, for [`GitBackend::restore_index`].
    fn backup_index(
        &self,
        _toplevel: &Path,
        _paths: &[PathBuf],
        _cancel: &CancelToken,
    ) -> Result<IndexBackup, GitError> {
        Err(unsupported("index backups"))
    }
    /// Puts the index entries of a [`GitBackend::backup_index`] back
    /// (conflict stages included go).
    fn restore_index(
        &self,
        _toplevel: &Path,
        _backup: &IndexBackup,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("index backups"))
    }
    /// Stores the working-tree bytes of `paths` (those that exist) as blobs,
    /// unfiltered, so a discard can be undone. Returns `(path, blob id)`.
    fn backup(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<(PathBuf, String)>, GitError>;
    /// Restores `tracked` to HEAD in the index and the working tree (files
    /// HEAD lacks go away) and deletes the `untracked` files.
    fn discard(
        &self,
        toplevel: &Path,
        tracked: &[PathBuf],
        untracked: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Writes backed-up blobs back to their paths.
    fn restore_backup(
        &self,
        toplevel: &Path,
        files: &[(PathBuf, String)],
        cancel: &CancelToken,
    ) -> Result<(), GitError>;

    /// Initializes a repository at `path`, which must be missing or empty,
    /// or with `existing`, a folder that is not a repository yet.
    fn init(
        &self,
        path: &Path,
        initial_branch: &str,
        existing: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Clones `url` to `path`, which must be missing or empty.
    fn clone(
        &self,
        url: &str,
        path: &Path,
        options: &CloneOptions,
        progress: ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Writes the commit-graph file of `repo` for all reachable commits, with
    /// changed-path filters (faster history, file history and blame).
    fn write_commit_graph(&self, repo: &Path, cancel: &CancelToken) -> Result<(), GitError>;
    /// git's global `init.defaultBranch`, or `None` when it is not set.
    fn global_default_branch(&self, cancel: &CancelToken) -> Result<Option<String>, GitError>;
    /// Adds the repository of `folder` to git's global `safe.directory` when
    /// git refuses it for its owner ([`GitErrorKind::UnsafeRepository`]);
    /// `false` when git does not refuse it.
    fn trust_folder(&self, folder: &Path, cancel: &CancelToken) -> Result<bool, GitError>;
    /// Who `repo` commits as (`git var GIT_AUTHOR_IDENT`) and where the email
    /// is set; `None` when git has no name and email.
    fn commit_identity(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<crate::identity::CommitIdentity>, GitError>;
    /// The global config's own `user.name` and `user.email`, when both are set.
    fn global_identity(&self, cancel: &CancelToken) -> Result<Option<(String, String)>, GitError>;
    /// Sets `user.name` and `user.email` in `repo`'s config or globally.
    fn set_identity(
        &self,
        repo: &Path,
        name: &str,
        email: &str,
        scope: crate::identity::IdentityScope,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Removes `user.name` and `user.email` from `repo`'s own config.
    fn unset_identity(&self, repo: &Path, cancel: &CancelToken) -> Result<(), GitError>;
    /// Every value of `key` in `target` (none when unset); a file target
    /// is read without its includes.
    fn config_values(
        &self,
        target: &crate::profiles::ConfigTarget,
        key: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let _ = (target, key, cancel);
        Err(unsupported("config edits"))
    }
    /// Adds `key = value` to `target` (`git config --add`).
    fn config_add(
        &self,
        target: &crate::profiles::ConfigTarget,
        key: &str,
        value: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let _ = (target, key, value, cancel);
        Err(unsupported("config edits"))
    }
    /// Removes every value of `key` from `target`, or only those equal to
    /// `value`; nothing to remove is not an error.
    fn config_unset(
        &self,
        target: &crate::profiles::ConfigTarget,
        key: &str,
        value: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let _ = (target, key, value, cancel);
        Err(unsupported("config edits"))
    }
    /// The first of HEAD's root commits (in name order), or `None` on an
    /// unborn branch.
    fn root_commit(&self, repo: &Path, cancel: &CancelToken) -> Result<Option<String>, GitError>;

    /// The configured remotes with their URLs.
    fn remotes(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<Remote>, GitError>;
    /// Fetch, pull or push; `--progress` lines go to `progress` as they arrive.
    fn sync(
        &self,
        toplevel: &Path,
        op: &SyncOp,
        progress: ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Checkout, branch, tag and cherry-pick operations.
    fn ref_op(&self, toplevel: &Path, op: &RefOp, cancel: &CancelToken) -> Result<(), GitError>;
    /// Stashes every local change, untracked files included. Returns the new
    /// stash's commit id, or `None` when there was nothing to stash.
    fn stash_push(
        &self,
        toplevel: &Path,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError>;
    /// Pops the newest stash after checking that it is `expected`; `index`
    /// also restores what was staged.
    fn stash_pop(
        &self,
        toplevel: &Path,
        expected: &str,
        index: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;

    /// Shelves `paths` (untracked files included) as a stash with `message`.
    /// Returns its commit, or `None` when there was nothing to shelve.
    fn shelve(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        message: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError>;
    /// Shelves `selection` as a stash stored with `subject` (the stash
    /// list's reflog message), built without touching the real index, then
    /// takes it out of the working copy: whole files as `git stash push`
    /// does, parts by applying their `remove` patch in reverse (their real
    /// index entries go back to HEAD). Returns the stash commit.
    fn shelve_selection(
        &self,
        _toplevel: &Path,
        _selection: &ShelfSelection,
        _subject: &str,
        _cancel: &CancelToken,
    ) -> Result<String, GitError> {
        Err(GitError::new(
            "shelve",
            GitErrorKind::Other,
            "shelving lines is not supported by this backend",
        ))
    }
    /// Applies shelf `oid` (with what was staged when that applies), then
    /// drops it. When local edits stop `git stash apply`, the shelf's
    /// changes are applied as a patch onto them instead, if every line
    /// applies cleanly. A failed or conflicting apply keeps the shelf.
    fn restore_shelf(
        &self,
        toplevel: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Restores `paths` of shelf `oid` (with their renames' other sides)
    /// and keeps the rest shelved, in one rewrite.
    fn restore_shelf_files(
        &self,
        repo: &Path,
        oid: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<ShelfChange, GitError>;
    /// Drops `paths` from shelf `oid` in one rewrite (the shelf goes when
    /// nothing is left).
    fn discard_shelf_files(
        &self,
        repo: &Path,
        oid: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<ShelfChange, GitError>;
    /// Restores the original shelf, refusing a stale or renamed remainder.
    fn undo_shelf_change(
        &self,
        repo: &Path,
        change: &ShelfChange,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    fn forget_shelf_change(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Drops the stash entry of commit `oid`.
    fn drop_shelf(&self, repo: &Path, oid: &str, cancel: &CancelToken) -> Result<(), GitError>;
    /// Stores commit `oid` as the newest stash with `message`.
    fn store_shelf(
        &self,
        repo: &Path,
        oid: &str,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Stores shelf `oid` again with `message`, then drops the old entry.
    fn rename_shelf(
        &self,
        repo: &Path,
        oid: &str,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// The files of shelf `oid`, tracked then untracked.
    fn shelf_files(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<ShelfFile>, GitError>;

    fn worktree_op(
        &self,
        repo: &Path,
        op: &WorktreeOp,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Full names of the local branches merged into `base`.
    fn merged_branches(
        &self,
        repo: &Path,
        base: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError>;
    /// The newest `limit` commits on `base`'s first-parent line (`base`
    /// itself first): where a branch made from it, or fast-forwarded into it,
    /// sits.
    fn first_parent_line(
        &self,
        repo: &Path,
        base: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError>;
    /// The commit `rev` names, or `None` when it names nothing.
    fn resolve(
        &self,
        repo: &Path,
        rev: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError>;
    /// How many commits `tip` has that none of `bases` has.
    fn count_commits(
        &self,
        repo: &Path,
        bases: &[String],
        tip: &str,
        cancel: &CancelToken,
    ) -> Result<u32, GitError>;
    /// For each of `tips`, its commits (merges left out) that no base has,
    /// counting a commit whose change a base has as merged, and whether a
    /// base has its whole change in one commit (a squash merge). Looks at
    /// the bases' newest `limit` non-merge commits. Read-only.
    fn merged_by_content(
        &self,
        repo: &Path,
        bases: &[String],
        tips: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<ContentMerge>, GitError>;
    /// Commits of `oid` that no branch, remote branch or tag has: what is
    /// lost when a detached worktree at `oid` goes.
    fn unreferenced_count(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<u32, GitError>;
    /// The local branches and tags and every worktree's HEAD (the operation
    /// log's snapshot). Read-only.
    fn ref_snapshot(
        &self,
        _repo: &Path,
        _cancel: &CancelToken,
    ) -> Result<crate::oplog::RefSnapshot, GitError> {
        Err(unsupported("ref snapshots"))
    }
    /// Applies `updates` all at once or none (`update-ref --stdin`), with
    /// `message` in the reflogs.
    fn update_refs(
        &self,
        _repo: &Path,
        _updates: &[crate::oplog::RefUpdate],
        _message: &str,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("ref updates"))
    }
    /// The subject of each of `oids` that is a commit. Read-only.
    fn commit_subjects(
        &self,
        _repo: &Path,
        _oids: &[String],
        _cancel: &CancelToken,
    ) -> Result<HashMap<String, String>, GitError> {
        Err(unsupported("commit subjects"))
    }
    /// The refs under `prefix` (`refs/gitbello/oplog/`), name and object.
    /// Read-only.
    fn list_refs(
        &self,
        _repo: &Path,
        _prefix: &str,
        _cancel: &CancelToken,
    ) -> Result<Vec<(String, String)>, GitError> {
        Err(unsupported("ref lists"))
    }
    /// The repository-relative paths that differ between commits `from` and
    /// `to`. Read-only.
    fn changed_paths(
        &self,
        _repo: &Path,
        _from: &str,
        _to: &str,
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(unsupported("changed paths"))
    }
    /// Checks out `head` in `worktree`, carrying local changes (refusing
    /// when they clash).
    fn restore_checkout(
        &self,
        _worktree: &Path,
        _head: &crate::oplog::Head,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("restore checkouts"))
    }
    /// Moves `worktree`'s branch (or detached HEAD) to `oid` as a checkout
    /// would: local changes and what is staged stay, and it refuses when
    /// they clash with the move (unlike `reset --keep`, the index is kept).
    fn reset_keep(
        &self,
        _worktree: &Path,
        _oid: &str,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("keep resets"))
    }
    /// Whether `ancestor` is an ancestor of (or the same as) `of`.
    /// Read-only.
    fn is_ancestor(
        &self,
        _repo: &Path,
        _ancestor: &str,
        _of: &str,
        _cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        Err(unsupported("ancestry checks"))
    }
    /// The local tags with their kind, tagger, date and message
    /// (Repository → Tags…). Read-only.
    fn tags(
        &self,
        _repo: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<crate::repo::TagInfo>, GitError> {
        Err(unsupported("tag listings"))
    }
    /// The committer date and subject of each of `oids` this repository
    /// has (the others are left out). Read-only.
    fn commit_summaries(
        &self,
        _repo: &Path,
        _oids: &[String],
        _cancel: &CancelToken,
    ) -> Result<HashMap<String, (i64, String)>, GitError> {
        Err(unsupported("commit summaries"))
    }
    /// Whether `remote` has `branch` now (asks the remote: network).
    fn remote_has_branch(
        &self,
        _repo: &Path,
        _remote: &str,
        _branch: &str,
        _cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        Err(unsupported("remote branches"))
    }
    /// The tags `remote` has, each with the commit it names (asks the
    /// remote: network).
    fn remote_tags(
        &self,
        _repo: &Path,
        _remote: &str,
        _cancel: &CancelToken,
    ) -> Result<HashMap<String, String>, GitError> {
        Err(unsupported("remote tags"))
    }
    /// Who commits here, their commits on every branch and remote branch
    /// committed at `since` (Unix seconds) or later, and every local
    /// branch's reflog (docs/ACTIVITY.md). Read-only.
    fn activity_log(
        &self,
        _repo: &Path,
        _since: i64,
        _cancel: &CancelToken,
    ) -> Result<ActivityLog, GitError> {
        Err(unsupported("activity logs"))
    }
    /// For each of `oids`, its commits that no remote branch and none of
    /// `tracked` (local branches with an upstream, whose unpushed commits
    /// count on their own) has, in one git call; all 0 when the repository
    /// has no remote branches.
    fn never_pushed(
        &self,
        _repo: &Path,
        _oids: &[String],
        _tracked: &[String],
        _cancel: &CancelToken,
    ) -> Result<Vec<u32>, GitError> {
        Err(unsupported("never-pushed counts"))
    }
    /// Up to `limit` commits of HEAD, the branches and the tags that no
    /// remote-tracking branch of `remote` has and no commit of `on_remote`
    /// (the remote's tags) reaches, newest first. Objects of `on_remote`
    /// missing here are skipped.
    fn local_only_commits(
        &self,
        _repo: &Path,
        _remote: &str,
        _on_remote: &[String],
        _limit: usize,
        _cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        Err(unsupported("local commits"))
    }

    /// What merging `target` (a full ref name or a commit) into `into`
    /// (`HEAD` or a full ref name) would do, without touching the working
    /// tree. `branch` is the branch merged into (for the default message);
    /// the overlap with local changes is left empty.
    fn merge_preview(
        &self,
        toplevel: &Path,
        target: &str,
        into: &str,
        branch: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<MergePreview, GitError>;
    /// Merges `target` into HEAD, with `message` where `mode` takes one and
    /// the base in the conflict markers (zdiff3). Conflicts fail with
    /// [`GitErrorKind::Conflict`] and leave the merge in progress.
    fn merge(
        &self,
        toplevel: &Path,
        target: &str,
        mode: MergeMode,
        message: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// What rebasing HEAD onto `target` would do, commit by commit, without
    /// touching the working tree.
    fn rebase_check(
        &self,
        toplevel: &Path,
        target: &str,
        cancel: &CancelToken,
    ) -> Result<RebaseCheck, GitError>;
    /// What cherry-picking `commits` (oldest first) onto HEAD would do,
    /// commit by commit, without touching the working tree.
    fn pick_check(
        &self,
        toplevel: &Path,
        commits: &[String],
        cancel: &CancelToken,
    ) -> Result<PickCheck, GitError>;
    /// Rebases HEAD onto `target`, the base in the conflict markers
    /// (zdiff3). Conflicts fail with [`GitErrorKind::Conflict`] and leave
    /// the rebase in progress.
    fn rebase(&self, toplevel: &Path, target: &str, cancel: &CancelToken) -> Result<(), GitError>;
    /// Moves the branch back to `before` as a checkout would (local changes
    /// and what is staged stay), if HEAD is still `after`.
    fn undo_rebase(
        &self,
        toplevel: &Path,
        after: &str,
        before: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Moves HEAD (and the branch) to `target` with `mode`'s `reset` flag.
    fn reset_head(
        &self,
        _toplevel: &Path,
        _target: &str,
        _mode: crate::reset::ResetMode,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(GitError::new(
            "reset",
            GitErrorKind::Other,
            "reset is not supported here",
        ))
    }
    /// Takes back a reset of `mode` from `before` to `after`, if HEAD is
    /// still `after` ([`crate::reset::ResetMode::undo_flag`]).
    fn undo_reset(
        &self,
        _toplevel: &Path,
        _after: &str,
        _before: &str,
        _mode: crate::reset::ResetMode,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(GitError::new(
            "undo reset",
            GitErrorKind::Other,
            "reset is not supported here",
        ))
    }
    /// Runs `plan` as an interactive rebase with local changes stashed
    /// around it (`--autostash`). Conflicts fail with
    /// [`GitErrorKind::Conflict`] and leave the rebase in progress.
    fn rewrite_history(
        &self,
        _toplevel: &Path,
        _plan: &crate::history_edit::RewritePlan,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(GitError::new(
            "rebase",
            GitErrorKind::Other,
            "history editing is not supported here",
        ))
    }
    /// What `arrange` would do to the branch's commits in `list`.
    fn arrange_check(
        &self,
        _toplevel: &Path,
        _arrange: &crate::history_edit::Arrange,
        _list: &crate::history_edit::Rewritable,
        _cancel: &CancelToken,
    ) -> Result<crate::history_edit::ArrangeCheck, GitError> {
        Err(unsupported("move commits"))
    }
    /// Where the changes of `source` would go (`crate::absorb`).
    fn absorb_check(
        &self,
        _toplevel: &Path,
        _source: &AbsorbInput,
        _list: &crate::history_edit::Rewritable,
        _cancel: &CancelToken,
    ) -> Result<crate::absorb::Absorption, GitError> {
        Err(unsupported("absorb"))
    }
    /// Folds the changes of `source` into their commits as one history
    /// edit (pushed owners only with `include_pushed`, and none of the
    /// `(owner oid, path)` changes in `skipped`); a working-copy source
    /// keeps every file as it was, its tracked changes on an automatic
    /// shelf `shelf_message` meanwhile. Returns what moved.
    #[allow(clippy::too_many_arguments)]
    fn absorb(
        &self,
        _toplevel: &Path,
        _source: &AbsorbInput,
        _list: &crate::history_edit::Rewritable,
        _include_pushed: bool,
        _skipped: &[(String, String)],
        _shelf_message: &str,
        _cancel: &CancelToken,
    ) -> Result<crate::absorb::Absorption, GitError> {
        Err(unsupported("absorb"))
    }
    /// Folds the ticked changes into commit `target` (an index in `list`)
    /// as a fixup; conflicts leave the rebase in progress and the changes
    /// on the shelf `shelf_message`.
    fn fold_in(
        &self,
        _toplevel: &Path,
        _write: &IndexWrite,
        _list: &crate::history_edit::Rewritable,
        _target: usize,
        _shelf_message: &str,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("fold in"))
    }
    /// The commits after `target` (oids, newest first) that folding the
    /// ticked changes into it would conflict with; none when it applies.
    fn fold_in_check(
        &self,
        _toplevel: &Path,
        _write: &IndexWrite,
        _list: &crate::history_edit::Rewritable,
        _target: usize,
        _cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        Err(unsupported("fold in"))
    }
    /// Moves the branch from `after` back to `before` keeping every file
    /// (undoing an absorb or fold-in of the working copy).
    fn undo_keeping_files(
        &self,
        _toplevel: &Path,
        _after: &str,
        _before: &str,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("undo"))
    }
    /// The operation in progress with the banner's details, if any.
    fn operation_details(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<OperationDetails>, GitError>;
    /// A conflicted file's working-tree content and conflict blocks.
    fn conflict_file(
        &self,
        toplevel: &Path,
        path: &Path,
        kind: ConflictKind,
        cancel: &CancelToken,
    ) -> Result<ConflictFile, GitError>;
    /// Files whose conflicts were resolved (git's resolve-undo record).
    fn resolved_paths(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError>;
    fn conflict_op(
        &self,
        toplevel: &Path,
        op: &ConflictOp,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Finishes `operation` after its conflicts were resolved: restages the
    /// resolved files, then commits with `message` (git's when `None`) for a
    /// merge, cherry-pick or revert, or continues a rebase. That commit
    /// skips the pre-commit and commit-msg hooks with `skip_hooks`, and fails
    /// with [`GitErrorKind::HookRejected`] when one of them refused it.
    fn continue_operation(
        &self,
        toplevel: &Path,
        operation: Operation,
        message: Option<&str>,
        skip_hooks: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// [`Self::continue_operation`] with every commit option: `unsigned`
    /// also commits a merge, cherry-pick or revert unsigned (amend is not
    /// an option here).
    fn continue_operation_with(
        &self,
        toplevel: &Path,
        operation: Operation,
        message: Option<&str>,
        options: CommitOptions,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.continue_operation(toplevel, operation, message, options.skip_hooks, cancel)
    }
    /// Skips the commit a rebase (or cherry-pick) stopped at.
    fn skip_operation(
        &self,
        toplevel: &Path,
        operation: Operation,
        cancel: &CancelToken,
    ) -> Result<(), GitError>;
    /// Where a cherry-pick or revert of several commits started (git's
    /// `sequencer/head`), while one is in progress.
    fn sequence_start(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        Ok(None)
    }
    /// The commit the undo strip offers and the commits HEAD lacks.
    fn head_info(&self, repo: &Path, cancel: &CancelToken) -> Result<HeadInfo, GitError>;
    /// Undoes HEAD, which must still be `oid`; returns its message.
    fn undo_commit(
        &self,
        toplevel: &Path,
        oid: &str,
        mode: UndoMode,
        cancel: &CancelToken,
    ) -> Result<String, GitError>;
    /// Takes back a run of commits (commit groups) whose last commit HEAD
    /// must still be: back to `start` (`None`: the branch was unborn) as
    /// [`Self::undo_commit`] with [`UndoMode::KeepChanges`] goes back to a
    /// parent, the commits' changes left as local changes.
    fn undo_commit_run(
        &self,
        _toplevel: &Path,
        _last: &str,
        _start: Option<&str>,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("commit runs"))
    }
    /// The index entries `git add -A` gives `paths` on top of `base` (a tree,
    /// or `--empty`), their blobs written; a path it leaves out comes back
    /// with mode `0` and a zero oid `zero_len` long (a removal). Read once
    /// before a run of commit groups, so all of its commits take the same
    /// files.
    fn snapshot_files(
        &self,
        _toplevel: &Path,
        _base: &str,
        _paths: &[PathBuf],
        _zero_len: usize,
        _cancel: &CancelToken,
    ) -> Result<Vec<IndexEntry>, GitError> {
        Err(unsupported("commit runs"))
    }

    /// The untracked files among `paths` that `patterns` (in the
    /// `ls-files -x` form of [`crate::ignore::match_form`]) match.
    fn untracked_matching(
        &self,
        _toplevel: &Path,
        _paths: &[PathBuf],
        _patterns: &[String],
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// The untracked files and folders of the worktree at `toplevel` that
    /// gitignore-style `patterns` match, ignored or not, a matching folder
    /// listed once (`node_modules/`). Nested repositories and worktrees are
    /// not looked into.
    fn untracked_by_patterns(
        &self,
        _toplevel: &Path,
        _patterns: &[String],
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(unsupported("worktree setup"))
    }
    /// When `reference` last moved (its reflog), in Unix seconds; `None`
    /// without a reflog.
    fn ref_updated_at(
        &self,
        _repo: &Path,
        _reference: &str,
        _cancel: &CancelToken,
    ) -> Result<Option<i64>, GitError> {
        Ok(None)
    }
    /// The tracked files that `patterns` match.
    fn tracked_matching(
        &self,
        _toplevel: &Path,
        _patterns: &[String],
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// The stage-0 index entries of `paths`, to put back after [`Self::untrack`].
    fn index_entries(
        &self,
        _toplevel: &Path,
        _paths: &[PathBuf],
        _cancel: &CancelToken,
    ) -> Result<Vec<IndexEntry>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// Stops tracking `paths` (`git rm --cached`), leaving them on disk.
    fn untrack(
        &self,
        _toplevel: &Path,
        _paths: &[PathBuf],
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("ignore rules"))
    }
    /// Writes `entries` into the index as they are.
    fn restore_index_entries(
        &self,
        _toplevel: &Path,
        _entries: &[IndexEntry],
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("ignore rules"))
    }
    /// Untracked paths git ignores; a folder whose contents are all ignored
    /// is listed once, with a trailing `/` (`ls-files --directory`).
    fn ignored_entries(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// The index's files, a conflicted one once, and which of them git skips
    /// in the worktree (hidden edits, a sparse checkout).
    fn index_files(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<(Vec<Entry>, HashSet<String>), GitError> {
        Err(unsupported("the files view"))
    }
    /// The files of commit `oid`.
    fn commit_files(
        &self,
        _repo: &Path,
        _oid: &str,
        _cancel: &CancelToken,
    ) -> Result<Vec<Entry>, GitError> {
        Err(unsupported("the files view"))
    }
    /// What git has at `path` in commit `rev` (`None`: in the index), a
    /// file, a link or a submodule, with its object id.
    fn entry_at(
        &self,
        _toplevel: &Path,
        _rev: Option<&str>,
        _path: &str,
        _cancel: &CancelToken,
    ) -> Result<Option<(EntryKind, String)>, GitError> {
        Err(unsupported("the files view"))
    }
    /// The last commit with a file at `path`, going back from `rev`: `rev`
    /// itself, else the parent of the commit that deleted it. `None` when
    /// its history never had one (or git doesn't know `rev`).
    fn last_commit_with(
        &self,
        _toplevel: &Path,
        _rev: &str,
        _path: &str,
        _cancel: &CancelToken,
    ) -> Result<Option<FoundCommit>, GitError> {
        Err(unsupported("the files view"))
    }
    /// Tracked files an ignore rule matches.
    fn tracked_ignored(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// The line that decides each of `paths` (`check-ignore -v`), negations
    /// included; `tracked` for tracked files.
    fn ignore_matches(
        &self,
        _toplevel: &Path,
        _paths: &[PathBuf],
        _tracked: bool,
        _cancel: &CancelToken,
    ) -> Result<Vec<IgnoreMatch>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// The `.gitignore` files git reads (tracked, or untracked and not
    /// ignored), sorted.
    fn ignore_files(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// The user's excludes file: `core.excludesFile`, or git's default
    /// (which may not exist yet).
    fn global_excludes_file(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, GitError> {
        Err(unsupported("ignore rules"))
    }
    /// The `.gitattributes` files of the working copy (tracked, and new ones
    /// not ignored), root one included, sorted.
    fn attribute_files(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Ok(Vec::new())
    }
    /// Tracked files whose local edits are hidden (`skip-worktree`), sorted;
    /// only those on disk, so a sparse checkout's left-out files are not
    /// listed. Status reads it with every refresh, so it skips git when the
    /// index cannot hold the flag.
    fn edits_hidden(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        Ok(Vec::new())
    }
    /// Sets or clears the `skip-worktree` flag of `paths`.
    fn set_edits_hidden(
        &self,
        _toplevel: &Path,
        _paths: &[PathBuf],
        _hidden: bool,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("hidden edits"))
    }

    /// Compare: resolves both sides of `request` in the
    /// worktree `toplevel`, their merge base and commit counts, and the
    /// files that differ (with line counts). An unknown revision fails with
    /// [`GitErrorKind::NotFound`].
    fn compare(
        &self,
        _toplevel: &Path,
        _request: &CompareRequest,
        _cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        Err(unsupported("compare"))
    }
    /// The files commit `oid` changed against its first parent (the empty
    /// tree for a root commit), as an exact comparison of the two.
    fn compare_commit(
        &self,
        _toplevel: &Path,
        _oid: &str,
        _cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        Err(unsupported("compare commit"))
    }
    /// Compare's Versions mode: the exact difference of the two sides plus
    /// their commits paired by `git range-diff` ([`crate::range_diff`]),
    /// each side counted from its merge base with `default_base` (the
    /// default branch's short name) when it has one.
    fn compare_versions(
        &self,
        _toplevel: &Path,
        _request: &CompareRequest,
        _default_base: Option<&str>,
        _cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        Err(unsupported("compare versions"))
    }
    /// An edited commit's interdiff between its versions `old` and `new`:
    /// a file per section whose patches differ, the message
    /// ([`crate::range_diff::MESSAGE_PATH`]) first.
    fn compare_interdiff(
        &self,
        _toplevel: &Path,
        _old: &str,
        _new: &str,
        _cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        Err(unsupported("compare interdiff"))
    }
    /// Writes `paths` as commit `oid` has them into the working tree (not
    /// the index); a path `oid` lacks is deleted. Returns the backup: the
    /// bytes of each path that existed, and an empty id for each that did
    /// not (undo deletes it, see [`GitBackend::restore_backup`]).
    fn restore_from(
        &self,
        _toplevel: &Path,
        _oid: &str,
        _paths: &[PathBuf],
        _cancel: &CancelToken,
    ) -> Result<Vec<(PathBuf, String)>, GitError> {
        Err(unsupported("restore from a revision"))
    }

    /// Writes the patch of `source` to file `out` (see [`crate::patch`]).
    /// Returns its size in bytes.
    fn write_patch(
        &self,
        _toplevel: &Path,
        _source: &crate::patch::PatchSource,
        _out: &Path,
        _cancel: &CancelToken,
    ) -> Result<u64, GitError> {
        Err(unsupported("save as patch"))
    }

    /// The path log: the commits reachable from `start` that
    /// changed any of `paths` (literal, relative to `toplevel`), newest
    /// first, each handed to `sink` as it is read with what it did to them
    /// against its first parent. An unborn `start` has none. A cancel ends
    /// it with [`GitErrorKind::Cancelled`].
    fn path_log(
        &self,
        _toplevel: &Path,
        _start: &str,
        _paths: &[PathBuf],
        _cancel: &CancelToken,
        _sink: &mut dyn FnMut(PathCommit),
    ) -> Result<(), GitError> {
        Err(unsupported("path logs"))
    }
    /// The history of lines `range` of `path` (relative to `toplevel`) as
    /// `start` has it (`git log -L`, merges left out): the commits that
    /// changed them, newest first, each handed to `sink` as it is read with
    /// its patch limited to them. git follows the lines through edits
    /// around them and renames. An unborn `start` has none. A cancel ends
    /// it with [`GitErrorKind::Cancelled`].
    fn line_log(
        &self,
        _toplevel: &Path,
        _start: &str,
        _path: &Path,
        _range: LineRange,
        _cancel: &CancelToken,
        _sink: &mut dyn FnMut(LineCommit),
    ) -> Result<(), GitError> {
        Err(unsupported("line logs"))
    }
    /// The name `path` had before `commit` when that commit renamed it
    /// (its tree diff against `parent`, with rename detection).
    fn rename_source(
        &self,
        _toplevel: &Path,
        _commit: &str,
        _parent: &str,
        _path: &Path,
        _cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, GitError> {
        Err(unsupported("rename lookups"))
    }
    /// Writes the file `source` of commit `oid` into the working tree as
    /// `dest` (not the index), as a checkout would write it there. Returns
    /// the backup, as [`GitBackend::restore_from`].
    fn restore_file_as(
        &self,
        _toplevel: &Path,
        _oid: &str,
        _source: &Path,
        _dest: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<(PathBuf, String)>, GitError> {
        Err(unsupported("restore under another name"))
    }
    /// Search in repo: the lines of the files `query` names (the working
    /// copy's, or `query.rev`'s tree) that match it, each handed to `sink`
    /// in git's order; `sink` returns false to stop reading. No match is
    /// not an error; a bad pattern is git's error.
    fn grep(
        &self,
        _toplevel: &Path,
        _query: &crate::search::SearchQuery,
        _cancel: &CancelToken,
        _sink: &mut dyn FnMut(crate::search::GrepRecord) -> bool,
    ) -> Result<(), GitError> {
        Err(unsupported("search in repo"))
    }
    /// Search in repo with Regex, over a commit: the files of `query.rev`'s
    /// tree that `query` names (a git-side prefilter may leave out files
    /// that surely hold no match), each `(path, bytes)` handed to `sink` in
    /// path order; `sink` returns false to stop reading.
    fn search_blobs(
        &self,
        _toplevel: &Path,
        _query: &crate::search::SearchQuery,
        _cancel: &CancelToken,
        _sink: &mut dyn FnMut(String, Vec<u8>) -> bool,
    ) -> Result<(), GitError> {
        Err(unsupported("search in repo"))
    }
    /// The files of `version` that have `word` as a whole word, `/`-separated,
    /// in path order (binary ones left out).
    fn files_with_word(
        &self,
        _toplevel: &Path,
        _version: &crate::code_intel::TreeVersion,
        _word: &str,
        _cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        Err(unsupported("find definitions"))
    }
    /// Search in repo's name pass: the paths of the files `query` names
    /// (the working copy's tracked and untracked files, or `query.rev`'s),
    /// `/`-separated, in no set order.
    fn list_search_paths(
        &self,
        _toplevel: &Path,
        _query: &crate::search::SearchQuery,
        _cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        Err(unsupported("search in repo"))
    }
    /// The text blame reads: the file `path` of commit `rev`,
    /// or of the working tree without one. Larger than `limit` bytes and a
    /// working tree without the file are answers, not errors.
    fn blame_source(
        &self,
        _toplevel: &Path,
        _rev: Option<&str>,
        _path: &Path,
        _limit: usize,
        _cancel: &CancelToken,
    ) -> Result<BlameSource, GitError> {
        Err(unsupported("blame"))
    }
    /// Blames `path` as commit `rev` has it (the working tree without
    /// one): each run of lines goes to `sink` as git finds it, newest
    /// commits first. Commits in `skip` (full hashes) are passed over;
    /// git reads no ignore file of its own. A cancel ends it with
    /// [`GitErrorKind::Cancelled`].
    #[allow(clippy::too_many_arguments)]
    fn blame(
        &self,
        _toplevel: &Path,
        _rev: Option<&str>,
        _path: &Path,
        _options: BlameOptions,
        _skip: &[String],
        _cancel: &CancelToken,
        _sink: &mut dyn FnMut(BlameBlock),
    ) -> Result<(), GitError> {
        Err(unsupported("blame"))
    }
    /// The commits the ignore files name, by full hash: the worktree's
    /// [`crate::blame_skips::IGNORE_REVS_FILE`] and every
    /// `blame.ignoreRevsFile` of git's config (missing files and names
    /// that are not commits are left out).
    fn blame_ignore_revs(
        &self,
        _toplevel: &Path,
        _cancel: &CancelToken,
    ) -> Result<BTreeSet<String>, GitError> {
        Ok(BTreeSet::new())
    }
    /// The newest commit `rev` reaches that changed any of `paths`
    /// (literal), by git's history simplification: the files are in `rev`
    /// as that commit left them.
    fn last_change(
        &self,
        _toplevel: &Path,
        _rev: &str,
        _paths: &[PathBuf],
        _cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        Err(unsupported("last-change lookups"))
    }
    /// Lines the working tree adds to and removes from the file of `target`
    /// (a Changes diff: against HEAD, or an untracked file in full). `None`
    /// for a binary file, a conflicted one and an untracked one too large
    /// to count.
    fn working_line_stats(
        &self,
        _toplevel: &Path,
        _target: &DiffTarget,
        _cancel: &CancelToken,
    ) -> Result<Option<(u32, u32)>, GitError> {
        Err(unsupported("working line counts"))
    }
    /// Lines added and removed in each tracked file the working copy
    /// changed against `base` (HEAD when `None`; nothing in a repository
    /// without commits), `None` for a binary file. Read-only, without
    /// optional locks.
    fn working_numstat(
        &self,
        _toplevel: &Path,
        _base: Option<&str>,
        _cancel: &CancelToken,
    ) -> Result<Vec<FileNumstat>, GitError> {
        Err(unsupported("working line counts"))
    }
    /// Lines added and removed in each file of shelf `oid`, `None` for a
    /// binary file; `untracked` when it holds untracked files. Read-only.
    fn shelf_numstat(
        &self,
        _repo: &Path,
        _oid: &str,
        _untracked: bool,
        _cancel: &CancelToken,
    ) -> Result<Vec<FileNumstat>, GitError> {
        Err(unsupported("shelf line counts"))
    }
    /// The newest commit on `remote`'s branches that `email` authored, or
    /// else committed: one the remote's host knows (for profile pictures).
    fn published_commit_by(
        &self,
        _repo: &Path,
        _remote: &str,
        _email: &str,
        _cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        Err(unsupported("commit lookups by person"))
    }
    /// The stacked-branch links in the local config ([`crate::stack`]).
    /// Read-only.
    fn stack_links(
        &self,
        _repo: &Path,
        _cancel: &CancelToken,
    ) -> Result<Vec<crate::stack::StoredLink>, GitError> {
        Err(unsupported("stack links"))
    }
    /// The first reflog entry of each of `branches`, the HEAD reflogs'
    /// checkouts and (with `renames`) the branch renames. Read-only.
    fn stack_reflogs(
        &self,
        _repo: &Path,
        _common_dir: &Path,
        _branches: &[String],
        _renames: bool,
        _cancel: &CancelToken,
    ) -> Result<crate::stack::StackReflogs, GitError> {
        Err(unsupported("stack reflogs"))
    }
    /// The commits `tips` reach that none of `exclude` does, with their
    /// parents, at most `limit`. Read-only.
    fn stack_walk(
        &self,
        _repo: &Path,
        _tips: &[String],
        _exclude: &[String],
        _limit: usize,
        _cancel: &CancelToken,
    ) -> Result<crate::stack::Walk, GitError> {
        Err(unsupported("stack walks"))
    }
    /// The best common ancestor of `a` and `b`. Read-only.
    fn stack_merge_base(
        &self,
        _repo: &Path,
        _a: &str,
        _b: &str,
        _cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        Err(unsupported("merge bases"))
    }
    /// Writes stacked-branch link changes to the local config.
    fn write_stack_links(
        &self,
        _repo: &Path,
        _edits: &[crate::stack::LinkEdit],
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("stack link writes"))
    }
    /// Whether branch `branch` (full name, at `head`) diverged from its
    /// upstream at `upstream` only because you rewrote commits you had
    /// pushed (Sync's Rewritten check). Read-only.
    fn rewrote_upstream(
        &self,
        _repo: &Path,
        _branch: &str,
        _upstream: &str,
        _head: &str,
        _cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        Err(unsupported("rewrite checks"))
    }
    /// The commits Restack replays for a branch at `tip`, oldest first:
    /// those above `old_base` that `new_base` lacks, or (no `old_base`, a
    /// bottom on the base) what `git rebase new_base` would pick. Read-only.
    fn restack_picks(
        &self,
        _repo: &Path,
        _tip: &str,
        _old_base: Option<&str>,
        _new_base: &str,
        _cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        Err(unsupported("restack picks"))
    }
    /// Replays `picks` onto `base` until one conflicts; `real` makes the
    /// commits for keeps (author and message kept), else throwaway ones.
    /// Moves no ref.
    fn restack_replay(
        &self,
        _repo: &Path,
        _base: &str,
        _picks: &[String],
        _real: bool,
        _cancel: &CancelToken,
    ) -> Result<crate::restack::Replay, GitError> {
        Err(unsupported("restack replays"))
    }
    /// Whether `worktree` has staged or modified tracked files (untracked
    /// ones don't count). Read-only.
    fn has_tracked_changes(
        &self,
        _worktree: &Path,
        _cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        Err(unsupported("change checks"))
    }
    /// `git rebase --onto new_base old_base branch` in `worktree` (without
    /// `old_base`: `git rebase new_base branch`), never moving other refs.
    fn restack_rebase(
        &self,
        _worktree: &Path,
        _new_base: &str,
        _old_base: Option<&str>,
        _branch: &str,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("restack rebases"))
    }
    /// Switches `worktree` to `branch`, or detaches it at `oid`.
    fn restack_switch(
        &self,
        _worktree: &Path,
        _branch: Option<&str>,
        _oid: &str,
        _cancel: &CancelToken,
    ) -> Result<(), GitError> {
        Err(unsupported("switches"))
    }
}

/// Receives `--progress` updates of a running fetch, pull or push.
pub type ProgressSink = Box<dyn FnMut(Progress) + Send>;

/// What a file must still look like for a patch built from its diff to apply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PatchGuard {
    /// Worktree-root relative path.
    pub path: PathBuf,
    /// Expected index blob id (full), if checked.
    pub index_oid: Option<String>,
    /// Expected working-tree content id (full), if checked.
    pub worktree_oid: Option<String>,
}

/// What [`GitBackend::commit_selection`] writes into its temporary index,
/// in this order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexWrite {
    /// Tree to start from instead of HEAD, for an amend session.
    pub base: Option<String>,
    /// Commit and branch that an amend must still be on when it commits.
    pub expected_head: Option<(String, crate::repo::Head)>,
    /// Taken whole from the working tree (`git add -A`).
    pub whole: Vec<PathBuf>,
    /// Index entries copied as they are (mode `0` removes the path).
    pub staged: Vec<IndexEntry>,
    /// Patches applied with `git apply --cached --recount`.
    pub patches: Vec<Vec<u8>>,
    /// Every path the commit writes, reset in the real index afterwards.
    pub paths: Vec<PathBuf>,
}

/// How [`GitBackend::commit_selection`] commits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommitOptions {
    /// Amend HEAD instead of adding a commit.
    pub amend: bool,
    /// Skip the pre-commit and commit-msg hooks (`--no-verify`).
    pub skip_hooks: bool,
    /// Commit unsigned (`-c commit.gpgsign=false`), after signing failed
    /// ([`GitErrorKind::SigningFailed`]).
    pub unsigned: bool,
    /// Commit nothing (`--allow-empty`), only with nothing ticked.
    pub empty: bool,
    /// End the message with the committer's `Signed-off-by` line
    /// (`--signoff`; git leaves out one already at the end). The runtime
    /// sets it from the repository's Sign off setting.
    pub sign_off: bool,
}

/// The remotes' web host keys ([`crate::web_links::WEB_HOST_KEY`]), as a
/// `--get-regexp` pattern (git lowercases a key's last part).
const WEB_HOST_PATTERN: &str = r"^remote\..*\.gitbellowebhost$";

/// The arguments that make a commit unsigned whatever the config says.
const UNSIGNED: [&str; 2] = ["-c", "commit.gpgsign=false"];

/// Hooks that `git commit` runs and `--no-verify` skips.
const COMMIT_HOOKS: [&str; 2] = ["pre-commit", "commit-msg"];

/// Whether `git commit`'s stderr says why it failed in git's own words
/// (no identity, nothing to commit, an empty message), so the failure was
/// not a hook's.
fn git_explains_commit_failure(stderr: &str) -> bool {
    [
        "identity unknown",
        "unable to auto-detect email address",
        "nothing to commit",
        "nothing added to commit",
        "no changes added to commit",
        "Aborting commit due to empty commit message",
    ]
    .iter()
    .any(|needle| stderr.contains(needle))
}

/// Whether git runs the hook at `path`: it exists and, outside Windows, is
/// executable (git ignores a hook that is not, with a hint).
fn hook_runs(path: &Path) -> bool {
    let Ok(meta) = files::metadata(path) else {
        return false;
    };
    // Windows has no execute bit; a host (Linux, macOS) does.
    meta.is_regular_file() && (meta.executable || (cfg!(windows) && !files::is_remote(path)))
}

/// Name of the temporary index under the worktree's git dir.
const COMMIT_INDEX: &str = "gitbello-commit-index";

/// [`GitBackend`] over the system git executable.
#[derive(Debug, Clone)]
pub struct CliBackend {
    runner: GitRunner,
    /// The last moves found per worktree, with the fingerprint of the files
    /// they were found among.
    moves: moves::MoveCache,
    algorithms: AlgorithmCache,
    /// Each repository's paths and remotes, read again when their files change.
    reads: read_cache::ReadCache,
}

/// Deletes a scratch index and its lock, on disk or on the repository's
/// host; one that is not there is fine.
pub(crate) fn remove_scratch_index(index: &Path) {
    let _ = crate::files::remove_file(index);
    let _ = crate::files::remove_file(index.with_extension("lock"));
}

impl CliBackend {
    /// `name`'s absolute path in the git dir (`rev-parse --git-path`), an
    /// `ssh://` URL when the repository is on a host: read and write it
    /// through [`crate::files`], and hand git [`crate::files::host_path`].
    pub(crate) fn git_file(
        &self,
        repo: &Path,
        name: &str,
        cancel: &CancelToken,
    ) -> Result<PathBuf, GitError> {
        let args = ["rev-parse", "--path-format=absolute", "--git-path", name];
        let printed = PathBuf::from(self.read(repo, &args, cancel)?.stdout_text().trim());
        Ok(crate::ssh::on_host_of(repo, printed))
    }
}

impl CliBackend {
    pub fn new(runner: GitRunner) -> Self {
        Self {
            runner,
            moves: moves::MoveCache::default(),
            algorithms: AlgorithmCache::default(),
            reads: read_cache::ReadCache::default(),
        }
    }

    pub fn runner(&self) -> &GitRunner {
        &self.runner
    }

    /// `repo`'s diff algorithm (see [`DiffAlgorithm`]), read on first use.
    /// A cancelled read is not kept; a config git cannot read keeps
    /// histogram (its diffs fail anyway, and a retry adds no read).
    pub(crate) fn algorithm(&self, repo: &Path, cancel: &CancelToken) -> DiffAlgorithm {
        let cache = &self.algorithms.0;
        if let Some(found) = cache.lock().ok().and_then(|c| c.get(repo).copied()) {
            return found;
        }
        let algorithm = match self.read(repo, &["config", "--get", "diff.algorithm"], cancel) {
            Ok(out) => {
                DiffAlgorithm::from_config(Some(out.stdout_text().trim_end_matches(['\r', '\n'])))
            }
            Err(err) if err.kind == GitErrorKind::Cancelled => return DiffAlgorithm::Histogram,
            // `git config --get` exits with 1 when the key is unset.
            Err(_) => DiffAlgorithm::Histogram,
        };
        if let Ok(mut cache) = cache.lock() {
            cache.insert(repo.to_path_buf(), algorithm);
        }
        algorithm
    }

    /// `args` as a read in `repo`, with its diff algorithm's flag.
    fn read_diff(
        &self,
        repo: &Path,
        args: &[&str],
        cancel: &CancelToken,
    ) -> Result<GitOutput, GitError> {
        let args = with_algorithm(args, self.algorithm(repo, cancel));
        self.read(repo, &args, cancel)
    }

    fn read(
        &self,
        repo: &Path,
        args: &[&str],
        cancel: &CancelToken,
    ) -> Result<GitOutput, GitError> {
        self.runner.read(repo).args(args).cancel_token(cancel).run()
    }

    /// Whether the repository has any remote-tracking branch (without one,
    /// `--not --remotes` would count the whole history as unpublished).
    fn has_remote_branches(&self, repo: &Path, cancel: &CancelToken) -> Result<bool, GitError> {
        if let Some(found) = self
            .repo_paths(repo, cancel)
            .ok()
            .and_then(|paths| read_cache::remote_refs_on_disk(&paths.common_dir))
        {
            return Ok(found);
        }
        let out = self.read(
            repo,
            &["for-each-ref", "--count=1", "--format=x", "refs/remotes/"],
            cancel,
        )?;
        Ok(!out.stdout_text().trim().is_empty())
    }

    /// Commits of `oid` on no remote branch: what publishing its branch
    /// sends. 0 when the repository has no remote branches.
    fn unpublished_count(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<u32, GitError> {
        if !self.has_remote_branches(repo, cancel)? {
            return Ok(0);
        }
        let args = ["rev-list", "--count", oid, "--not", "--remotes", "--"];
        let out = self.read(repo, &args, cancel)?;
        out.stdout_text().trim().parse().map_err(|_| {
            GitError::new(
                "rev-list --count",
                GitErrorKind::UnexpectedOutput,
                out.stdout_text().trim(),
            )
        })
    }

    /// The commits [`Self::unpublished_count`] counts.
    pub(crate) fn unpublished_commits(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<HashSet<String>, GitError> {
        if !self.has_remote_branches(repo, cancel)? {
            return Ok(HashSet::new());
        }
        let out = self.read(repo, &["rev-list", oid, "--not", "--remotes", "--"], cancel)?;
        Ok(out.stdout_text().lines().map(str::to_owned).collect())
    }

    /// Keeps nested worktrees out of status without changing a tracked `.gitignore`.
    fn exclude_default_worktrees(
        &self,
        repo: &Path,
        path: &Path,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let main = self
            .worktrees(repo, cancel)?
            .into_iter()
            .find(|wt| wt.is_main);
        let Some(main) = main else {
            return Ok(());
        };
        if !path.starts_with(main.path.join(".worktrees")) {
            return Ok(());
        }
        let exclude = self
            .repo_paths(repo, cancel)?
            .common_dir
            .join("info/exclude");
        let io = |err: std::io::Error| {
            GitError::new(
                format!("write {}", exclude.display()),
                GitErrorKind::Io,
                err.to_string(),
            )
        };
        let contents = match files::read(&exclude) {
            Ok(contents) => contents,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(io(err)),
        };
        if String::from_utf8_lossy(&contents)
            .lines()
            .any(|line| line == "/.worktrees/")
        {
            return Ok(());
        }
        if let Some(parent) = exclude.parent() {
            files::create_dir_all(parent).map_err(io)?;
        }
        let mut line = String::new();
        if contents.last().is_some_and(|b| *b != b'\n') {
            line.push('\n');
        }
        line.push_str("/.worktrees/\n");
        files::append(&exclude, line).map_err(io)
    }
}

/// The time in `refs/remotes/origin/main@{1731600000}` (`log -g --date=unix --format=%gd`).
fn parse_reflog_time(text: &str) -> Option<i64> {
    let line = text.lines().next()?.trim();
    let inner = line.strip_suffix('}')?.rsplit_once("@{")?.1;
    inner.parse().ok()
}

/// NUL-separated paths for `--pathspec-from-file=- --pathspec-file-nul`.
fn pathspec_input(paths: &[PathBuf]) -> Vec<u8> {
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.to_string_lossy().as_bytes());
        input.push(0);
    }
    input
}

const PATHSPEC_STDIN: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

/// The line diff a repository's diffs run with: its `diff.algorithm`, or
/// histogram when that is unset. Every diff that shows hunks or counts
/// lines passes it as [`DiffAlgorithm::arg`], plumbing (`diff-tree`)
/// included, which ignores `diff.algorithm` on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffAlgorithm {
    Myers,
    Minimal,
    Patience,
    Histogram,
    /// A value git rejects: no flag, so diffs behave as they would without
    /// gitbello (porcelain `git diff` refuses the config, plumbing ignores it).
    Unknown,
}

impl DiffAlgorithm {
    /// From `diff.algorithm`'s value (`None` when unset); git compares it
    /// without case.
    pub fn from_config(value: Option<&str>) -> Self {
        let Some(value) = value else {
            return Self::Histogram;
        };
        match value.to_ascii_lowercase().as_str() {
            "myers" | "default" => Self::Myers,
            "minimal" => Self::Minimal,
            "patience" => Self::Patience,
            "histogram" => Self::Histogram,
            _ => Self::Unknown,
        }
    }

    /// The `--diff-algorithm` flag (none for [`DiffAlgorithm::Unknown`]).
    pub fn arg(self) -> Option<&'static str> {
        match self {
            Self::Myers => Some("--diff-algorithm=myers"),
            Self::Minimal => Some("--diff-algorithm=minimal"),
            Self::Patience => Some("--diff-algorithm=patience"),
            Self::Histogram => Some("--diff-algorithm=histogram"),
            Self::Unknown => None,
        }
    }

    /// The draft differ's algorithm for these diffs; `None` where it has
    /// no port (patience) or git's own diff fails (unknown).
    pub fn draft(self) -> Option<crate::draft::xdiff::Algorithm> {
        use crate::draft::xdiff::Algorithm;
        match self {
            Self::Myers => Some(Algorithm::Myers),
            Self::Minimal => Some(Algorithm::Minimal),
            Self::Histogram => Some(Algorithm::Histogram),
            Self::Patience | Self::Unknown => None,
        }
    }
}

/// Each repository's [`DiffAlgorithm`], read once (by the path asked
/// with), so a changed `diff.algorithm` applies after a restart.
#[derive(Debug, Clone, Default)]
struct AlgorithmCache(Arc<Mutex<HashMap<PathBuf, DiffAlgorithm>>>);

/// `args` (a git command line, after any `-c` pairs) with `algorithm`'s
/// flag right after the subcommand, before any `--`.
fn with_algorithm<'a>(args: &[&'a str], algorithm: DiffAlgorithm) -> Vec<&'a str> {
    let mut out = args.to_vec();
    if let Some(arg) = algorithm.arg() {
        let mut at = 0;
        while out.get(at) == Some(&"-c") {
            at += 2;
        }
        out.insert((at + 1).min(out.len()), arg);
    }
    out
}

/// `git diff` arguments that keep the output stable whatever the user's
/// config: no external diff or textconv, standard prefixes, full-tree paths.
const DIFF_ARGS: &[&str] = &[
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-relative",
    "--no-color",
    "--full-index",
    "--unified=3",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// The stage-0 index blob id of `path`, from `git ls-files -s -z` output.
fn parse_index_oid(output: &[u8]) -> Option<String> {
    let entry = output.split(|&b| b == 0).next()?;
    let mut fields = entry.splitn(3, |&b| b == b' ');
    fields.next()?;
    let oid = fields.next()?;
    Some(String::from_utf8_lossy(oid).into_owned())
}

fn stale(path: &Path) -> GitError {
    GitError::new(
        format!("apply {}", path.display()),
        GitErrorKind::Stale,
        "the file changed since its diff was shown; refresh and try again",
    )
}

/// `git diff-tree` arguments for one commit's file, with the same stable
/// output as [`DIFF_ARGS`].
const DIFF_TREE_ARGS: &[&str] = &[
    "diff-tree",
    "-p",
    "-M",
    "--no-commit-id",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--full-index",
    "--unified=3",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

fn unexpected(args: &[&str], err: ParseError) -> GitError {
    GitError::new(
        args.join(" "),
        GitErrorKind::UnexpectedOutput,
        err.to_string(),
    )
}

/// Whether `rev` is written as a set of commits (`a..b`, `^a`, `a^!`), not as
/// one. What braces hold is a search's text (`HEAD^{/fix..me}`).
fn names_several(rev: &str) -> bool {
    let has_mark = |text: &str| ["..", "^-", "^!", "^@"].iter().any(|m| text.contains(m));
    let mut rest = rev;
    while let Some(open) = rest.find("^{").into_iter().chain(rest.find("@{")).min() {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        if has_mark(&rest[..open]) {
            return true;
        }
        rest = &rest[open + close + 1..];
    }
    rev.starts_with('^') || has_mark(rest)
}

impl GitBackend for CliBackend {
    fn diff_algorithm(&self, repo: &Path, cancel: &CancelToken) -> DiffAlgorithm {
        self.algorithm(repo, cancel)
    }

    fn repo_paths(&self, repo: &Path, cancel: &CancelToken) -> Result<RepoPaths, GitError> {
        self.reads.paths(repo, || {
            let out = self.read(repo, REPO_PATHS_ARGS, cancel)?;
            let mut paths =
                parse_repo_paths(&out.stdout).map_err(|e| unexpected(REPO_PATHS_ARGS, e))?;
            paths.git_dir = crate::ssh::on_host_of(repo, paths.git_dir);
            paths.common_dir = crate::ssh::on_host_of(repo, paths.common_dir);
            Ok(paths)
        })
    }

    fn toplevel(&self, repo: &Path, cancel: &CancelToken) -> Result<PathBuf, GitError> {
        let out = self.read(repo, &["rev-parse", "--show-toplevel"], cancel)?;
        let line = out.stdout.split(|&b| b == b'\n').next().unwrap_or_default();
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Err(GitError::new(
                "rev-parse --show-toplevel",
                GitErrorKind::UnexpectedOutput,
                "empty output",
            ));
        }
        Ok(crate::ssh::on_host_of(repo, crate::repo::git_path(line)))
    }

    fn status(&self, repo: &Path, cancel: &CancelToken) -> Result<RepoStatus, GitError> {
        let out = self.read(repo, STATUS_ARGS, cancel)?;
        let mut status = parse_status(&out.stdout).map_err(|e| unexpected(STATUS_ARGS, e))?;
        if status.unpublished {
            if let Some(oid) = status.oid.clone() {
                status.ahead = self.unpublished_count(repo, &oid, cancel)?;
            }
        }
        status.edits_hidden = self.edits_hidden_impl(repo, cancel)?;
        Ok(status)
    }

    fn pair_moves(
        &self,
        repo: &Path,
        status: &mut RepoStatus,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.find_moves(repo, status, cancel)
    }

    fn refs(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<Ref>, GitError> {
        let remotes: Vec<String> = self
            .remotes(repo, cancel)?
            .into_iter()
            .map(|r| r.name)
            .collect();
        let out = self.read(repo, REFS_ARGS, cancel)?;
        let mut refs = parse_refs(&out.stdout, &remotes).map_err(|e| unexpected(REFS_ARGS, e))?;
        let paths = self.repo_paths(repo, cancel)?;
        apply_checkouts(&mut refs, &checkouts(&paths.common_dir));
        Ok(refs)
    }

    fn worktrees(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<Worktree>, GitError> {
        let out = self.read(repo, WORKTREES_ARGS, cancel)?;
        let mut worktrees =
            parse_worktrees(&out.stdout).map_err(|e| unexpected(WORKTREES_ARGS, e))?;
        for worktree in &mut worktrees {
            worktree.path = crate::ssh::on_host_of(repo, std::mem::take(&mut worktree.path));
        }
        Ok(worktrees)
    }

    fn operation(&self, repo: &Path, cancel: &CancelToken) -> Result<Option<Operation>, GitError> {
        let paths = self.repo_paths(repo, cancel)?;
        detect_operation(&paths.git_dir)
            .map_err(|err| GitError::file(format!("read {}", paths.git_dir.display()), &err))
    }

    fn stashes(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<StashEntry>, GitError> {
        let out = self.read(repo, STASH_LIST_ARGS, cancel)?;
        parse_stash_list(&out.stdout).map_err(|e| unexpected(STASH_LIST_ARGS, e))
    }

    fn counted_stashes(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<StashEntry>, GitError> {
        self.read_counted_stashes(repo, cancel)
    }

    fn worktree_holds_shelf(
        &self,
        toplevel: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        self.read_worktree_holds_shelf(toplevel, oid, cancel)
    }

    fn ignored(
        &self,
        repo: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let input = pathspec_input(paths);
        let result = self
            .runner
            .read(repo)
            .args(["check-ignore", "-z", "--stdin"])
            .stdin(input)
            .cancel_token(cancel)
            .run();
        match result {
            Ok(out) => Ok(out
                .stdout
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .map(crate::repo::git_path)
                .collect()),
            // Exit code 1 means "none of the paths are ignored".
            Err(err) if err.exit_code == Some(1) => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    fn tracked(
        &self,
        repo: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        // `:<path>` names a path's index entry; `cat-file --batch-check` answers
        // one line per input line, in order, from the index and object headers
        // alone (`ls-files` takes no pathspecs on stdin). A path with a line
        // break can't be asked this way: count it as tracked.
        let (asked, odd): (Vec<&PathBuf>, Vec<&PathBuf>) = paths
            .iter()
            .partition(|p| !p.to_string_lossy().contains(['\n', '\r']));
        let mut tracked: Vec<PathBuf> = odd.into_iter().cloned().collect();
        if asked.is_empty() {
            return Ok(tracked);
        }
        let mut input = Vec::new();
        for path in &asked {
            input.push(b':');
            input.extend_from_slice(path.to_string_lossy().replace('\\', "/").as_bytes());
            input.push(b'\n');
        }
        let out = self
            .runner
            .read(repo)
            .args(["cat-file", "--batch-check=%(objectname)"])
            .stdin(input)
            .cancel_token(cancel)
            .run()?;
        let text = out.stdout_text();
        for (path, line) in asked.into_iter().zip(text.lines()) {
            if !line.ends_with(" missing") && !line.ends_with(" ambiguous") {
                tracked.push(path.clone());
            }
        }
        Ok(tracked)
    }

    fn diff(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        limit: Option<usize>,
        cancel: &CancelToken,
    ) -> Result<FileDiff, GitError> {
        if target.kind == DiffKind::Untracked {
            return read_untracked(&toplevel.join(&target.path), limit);
        }
        if let DiffKind::ConflictSide { .. } = target.kind {
            return self.conflict_side_diff(toplevel, target, limit, cancel);
        }
        if target.kind == DiffKind::Interdiff {
            return self.interdiff_diff(toplevel, target, limit, cancel);
        }
        if target.kind == DiffKind::File {
            return Err(unsupported("a diff of an open file"));
        }
        let amend_index = if target.kind == DiffKind::Amend {
            let base = target
                .commit
                .as_ref()
                .and_then(|s| s.parent.as_deref())
                .ok_or_else(|| {
                    GitError::new(
                        "diff",
                        GitErrorKind::UnexpectedOutput,
                        "missing amend baseline",
                    )
                })?;
            let entry = self
                .runner
                .read(toplevel)
                .env("GIT_LITERAL_PATHSPECS", "1")
                .args(["ls-tree", "-z", base, "--"])
                .arg(&target.path)
                .cancel_token(cancel)
                .run()?;
            let new_file = entry.stdout.is_empty()
                && files::metadata(toplevel.join(&target.path)).is_ok_and(|m| m.is_regular_file());
            if new_file && target.original_path.is_none() {
                return read_untracked(&toplevel.join(&target.path), limit);
            }
            let index = self.amend_read_index(toplevel, base, cancel)?;
            // A move's new path is new to the baseline: intent-to-add, so
            // the diff pairs it with its source.
            if new_file {
                self.mark_intent_to_add(
                    toplevel,
                    &index.0,
                    std::slice::from_ref(&target.path),
                    cancel,
                )?;
            }
            Some(index)
        } else {
            None
        };
        // An uncommitted move: its new path is untracked, which `git diff`
        // skips unless the index has it intent-to-add.
        let move_index = match (&target.kind, &target.original_path) {
            (DiffKind::Head, Some(_)) if !self.in_index(toplevel, &target.path, cancel)? => Some(
                self.intent_to_add_index(toplevel, std::slice::from_ref(&target.path), cancel)?,
            ),
            _ => None,
        };
        let algorithm = self.algorithm(toplevel, cancel).arg();
        let mut cmd = self.runner.read(toplevel).env("GIT_LITERAL_PATHSPECS", "1");
        if let Some(index) = &amend_index {
            cmd = cmd.env("GIT_INDEX_FILE", crate::files::host_path(&index.0));
        }
        if let Some(index) = &move_index {
            cmd = cmd.env("GIT_INDEX_FILE", crate::files::host_path(&index.0));
        }
        if let (DiffKind::Commit, Some(commit)) = (target.kind, &target.commit) {
            cmd = cmd.args(DIFF_TREE_ARGS).args(algorithm);
            cmd = match &commit.parent {
                Some(parent) => cmd.args([parent, &commit.oid]),
                None => cmd.args(["--root", &commit.oid]),
            };
        } else {
            cmd = cmd.args(DIFF_ARGS).args(algorithm);
        }
        let ignore_whitespace = target.ignore_whitespace && target.kind.ignores_whitespace();
        if ignore_whitespace {
            cmd = cmd.arg("-w");
        }
        if target.kind == DiffKind::Staged {
            cmd = cmd.args(["--cached", "-M"]);
        }
        if matches!(target.kind, DiffKind::Amend | DiffKind::AmendStaged) {
            let side = target.commit.as_ref().ok_or_else(|| {
                GitError::new(
                    "diff",
                    GitErrorKind::UnexpectedOutput,
                    "missing amend baseline",
                )
            })?;
            let base = side.parent.as_deref().ok_or_else(|| {
                GitError::new(
                    "diff",
                    GitErrorKind::UnexpectedOutput,
                    "missing amend parent",
                )
            })?;
            let renames = if target.original_path.is_some() {
                "-M"
            } else {
                "--no-renames"
            };
            cmd = cmd.args([renames, base]);
            if target.kind == DiffKind::AmendStaged {
                cmd = cmd.arg(&side.oid);
            }
        }
        if target.kind == DiffKind::Working {
            let base = target
                .commit
                .as_ref()
                .and_then(|s| s.parent.as_deref())
                .ok_or_else(|| {
                    GitError::new(
                        "diff",
                        GitErrorKind::UnexpectedOutput,
                        "missing compare base",
                    )
                })?;
            cmd = cmd.args(["-M", base]);
        }
        if target.kind == DiffKind::Head {
            let base = match self.resolve(toplevel, "HEAD", cancel)? {
                Some(head) => head,
                None => self.empty_tree(toplevel, cancel)?,
            };
            cmd = cmd.args(["-M", &base]);
        }
        cmd = cmd.arg("--");
        if let Some(original) = &target.original_path {
            cmd = cmd.arg(original);
        }
        let stream = cmd.arg(&target.path).stream()?;
        let command = stream.command().to_owned();
        let output = match read_limited(stream, limit.unwrap_or(usize::MAX), cancel)? {
            Limited::Read(output) => output,
            Limited::TooLarge(bytes) => return Ok(FileDiff::too_large(bytes)),
            Limited::Cancelled => return Ok(FileDiff::default()),
        };
        let mut diff = parse_diff(&output).map_err(|e| unexpected(&[command.as_str()], e))?;
        if let DiffContent::Binary { .. } = diff.content {
            match self.decoded_diff(toplevel, target, &diff, limit, ignore_whitespace, cancel)? {
                Some(decoded) => diff = decoded,
                None => diff.content = self.binary_sizes(toplevel, target, cancel),
            }
        }
        if ignore_whitespace && diff.content == DiffContent::Text {
            diff.forget_endings();
            // With `-w` git prints nothing for a file whose every change is
            // whitespace, and only the header for such a rename (its
            // `index` line says the content differs).
            diff.whitespace_only = diff.hunks.is_empty()
                && (output.is_empty() || diff.header.old_oid != diff.header.new_oid);
        }
        // A rename, copy or mode change without edits has no `index` line:
        // its old blob is looked up so the whole file can still be shown.
        let unchanged = diff.content == DiffContent::Text
            && diff.hunks.is_empty()
            && diff.header.old_oid.is_none()
            && (diff.header.original_path().is_some() || !diff.header.notes().is_empty());
        if unchanged {
            let (old_spec, _) = crate::diff::side_specs(target);
            let found = self
                .runner
                .read(toplevel)
                .args(["rev-parse", "--verify", "--quiet", &old_spec])
                .cancel_token(cancel)
                .run();
            if let Ok(out) = found {
                let oid = out.stdout_text().trim().to_owned();
                diff.header.old_oid = (!oid.is_empty()).then_some(oid);
            }
        }
        Ok(diff)
    }

    fn commit_file_diffs(
        &self,
        toplevel: &Path,
        targets: &[DiffTarget],
        limit: usize,
        cap: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<ChunkDiff>, GitError> {
        self.read_commit_file_diffs(toplevel, targets, limit, cap, cancel)
    }

    fn blobs(
        &self,
        repo: &Path,
        oids: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<Option<Vec<u8>>>, GitError> {
        self.read_blobs(repo, oids, limit, cancel)
    }

    fn blob(
        &self,
        repo: &Path,
        oid: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Option<Vec<u8>>, GitError> {
        let stream = self
            .runner
            .read(repo)
            .args(["cat-file", "blob", oid])
            .stream()?;
        Ok(match read_limited(stream, limit, cancel)? {
            Limited::Read(text) => Some(text),
            Limited::TooLarge(_) | Limited::Cancelled => None,
        })
    }

    fn blob_head(
        &self,
        repo: &Path,
        oid: &str,
        bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Option<Vec<u8>>, GitError> {
        let stream = self
            .runner
            .read(repo)
            .args(["cat-file", "blob", oid])
            .stream()?;
        read_head(stream, bytes, cancel)
    }

    fn converts(
        &self,
        toplevel: &Path,
        path: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        self.converts_impl(toplevel, path, cancel)
    }

    fn blob_at(
        &self,
        repo: &Path,
        spec: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<BlobAt, GitError> {
        // One spec a line: a path with a line break cannot be asked for.
        if spec.contains(['\n', '\r']) {
            return Ok(BlobAt::Missing);
        }
        let stream = self
            .runner
            .read(repo)
            .args(["cat-file", "--batch"])
            .stdin(format!("{spec}\n"))
            .stream()?;
        read_batch_blob(stream, limit, cancel)
    }

    fn head_message(&self, repo: &Path, cancel: &CancelToken) -> Result<String, GitError> {
        let out = self.read(repo, &["log", "-1", "--format=%B", "HEAD"], cancel)?;
        Ok(out.stdout_text())
    }

    fn recent_commits(
        &self,
        repo: &Path,
        count: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<(String, String, String)>, GitError> {
        let count = format!("-n{count}");
        // `--verify -q` exits with 1 and no message when HEAD has no commit.
        let head = ["rev-parse", "--verify", "-q", "HEAD"];
        if let Err(err) = self.read(repo, &head, cancel) {
            return if err.exit_code == Some(1) {
                Ok(Vec::new())
            } else {
                Err(err)
            };
        }
        let args = [
            "log",
            &count,
            "-z",
            "--format=%H%x1f%s%x1f%an",
            "HEAD",
            "--",
        ];
        let out = self.read(repo, &args, cancel)?;
        Ok(crate::repo::parse_recent_commits(&out.stdout))
    }

    fn find_commit(
        &self,
        repo: &Path,
        rev: &str,
        cancel: &CancelToken,
    ) -> Result<Option<FoundCommit>, GitError> {
        // A revision never reaches git as a flag, and `rev-list` would take
        // a range for its end.
        if rev.is_empty() || rev.starts_with('-') || names_several(rev) {
            return Ok(None);
        }
        let rev = format!("{rev}^{{commit}}");
        // With `--ignore-missing` an unknown revision lists nothing, and
        // only a real failure is an error.
        let args = [
            "rev-list",
            "--no-walk",
            "--max-count=1",
            "--ignore-missing",
            "--no-commit-header",
            "--format=%H%x1f%s%x1f%an",
            &rev,
            "--",
        ];
        let out = self.read(repo, &args, cancel)?;
        let found = crate::repo::parse_recent_commits(&out.stdout);
        Ok(found
            .into_iter()
            .next()
            .map(|(oid, subject, author)| FoundCommit {
                oid,
                subject,
                author: author.trim_end().to_owned(),
            }))
    }

    fn commit_template(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        // `git config --get` exits with 1 when the key is unset.
        let get = |args: &[&str]| match self.read(toplevel, args, cancel) {
            Ok(out) => Ok(Some(
                out.stdout_text().trim_end_matches(['\r', '\n']).to_owned(),
            )),
            Err(err) if err.exit_code == Some(1) => Ok(None),
            Err(err) => Err(err),
        };
        let Some(path) =
            get(&["config", "--path", "--get", "commit.template"])?.filter(|p| !p.is_empty())
        else {
            return Ok(None);
        };
        let path = toplevel.join(path);
        // A relative template path is the repository's; `~` and absolute
        // ones name a file on the machine git runs on.
        let path = crate::ssh::on_host_of(toplevel, path);
        let too_large = files::metadata(&path)
            .map(|m| m.len > crate::commit_message::TEMPLATE_LIMIT as u64)
            .unwrap_or(true);
        if too_large {
            return Ok(None);
        }
        let Ok(text) = files::read_to_string(&path) else {
            return Ok(None);
        };
        let comment = get(&["config", "--get", "core.commentChar"])?.unwrap_or_default();
        Ok(crate::commit_message::clean_template(&text, &comment))
    }

    fn stage(
        &self,
        toplevel: &Path,
        paths: Option<&[PathBuf]>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let cmd = self.runner.write(toplevel).args(["add", "-A"]);
        run_with_paths(cmd, paths, cancel)
    }

    fn unstage(
        &self,
        toplevel: &Path,
        paths: Option<&[PathBuf]>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let has_head = self
            .read(toplevel, &["rev-parse", "-q", "--verify", "HEAD"], cancel)
            .is_ok();
        if has_head {
            let cmd = self.runner.write(toplevel).args(["reset", "-q"]);
            return run_with_paths(cmd, paths, cancel);
        }
        // `git reset` needs a HEAD; on an unborn branch, drop index entries.
        let cmd =
            self.runner
                .write(toplevel)
                .args(["rm", "--cached", "-r", "-q", "--ignore-unmatch"]);
        match paths {
            Some(paths) => run_with_paths(cmd, Some(paths), cancel),
            None => run_with_paths(cmd.args(["--", "."]), None, cancel),
        }
    }

    fn commit(
        &self,
        toplevel: &Path,
        message: &str,
        amend: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let mut cmd = self.runner.write(toplevel).args(["commit", "-F", "-"]);
        if amend {
            cmd = cmd.arg("--amend");
        }
        cmd.stdin(message.as_bytes().to_vec())
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    fn commit_selection(
        &self,
        toplevel: &Path,
        write: &IndexWrite,
        message: &str,
        options: CommitOptions,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let index = self.git_file(toplevel, COMMIT_INDEX, cancel)?;
        let remove = |index: &Path| remove_scratch_index(index);
        remove(&index);
        let committed = self
            .commit_with_index(toplevel, &index, write, message, options, cancel)
            .map_err(|error| self.hook_rejection(toplevel, error, options));
        remove(&index);
        committed?;
        // The commit exists: bring the real index along, whatever happens.
        self.unstage(toplevel, Some(&write.paths), &CancelToken::new())
    }

    fn prepare_amend(
        &self,
        repo: &Path,
        head: &str,
        write: &IndexWrite,
        cancel: &CancelToken,
    ) -> Result<AmendSnapshot, GitError> {
        self.prepare_amend_snapshot(repo, head, write, cancel)
    }

    fn amend_changes(
        &self,
        repo: &Path,
        snapshot: &AmendSnapshot,
        cancel: &CancelToken,
    ) -> Result<RepoStatus, GitError> {
        self.read_amend_changes(repo, snapshot, cancel)
    }

    fn commit_details(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<CommitDetails, GitError> {
        let show = ["show", "-s", COMMIT_SHOW_FORMAT, oid, "--"];
        let out = self.read(repo, &show, cancel)?;
        let mut details = parse_commit_header(&out.stdout).map_err(|e| unexpected(&show, e))?;
        let mut args = vec![
            "diff-tree",
            "-r",
            "-z",
            "-M",
            "--name-status",
            "--no-commit-id",
        ];
        let range: Vec<&str> = match details.parents.first() {
            Some(parent) => vec![parent, &details.oid],
            None => vec!["--root", &details.oid],
        };
        args.extend(&range);
        let out = self.read(repo, &args, cancel)?;
        let files = parse_name_status(&out.stdout).map_err(|e| unexpected(&args, e))?;
        // The same range and rename detection as the files: each count
        // pairs with its file by path.
        let mut stat_args = vec!["diff-tree", "-r", "-z", "-M", "--numstat", "--no-commit-id"];
        stat_args.extend(&range);
        let stat = self.read_diff(repo, &stat_args, cancel)?;
        let stats = parse_commit_numstat(&stat.stdout).map_err(|e| unexpected(&stat_args, e))?;
        let mut files = files;
        (details.additions, details.deletions) = apply_numstat(&mut files, &stats);
        details.files = files;
        details.linked_commits = self.resolve_commits(
            repo,
            &crate::message_links::hash_candidates(&details.message),
            cancel,
        )?;
        Ok(details)
    }

    fn apply_patch(
        &self,
        toplevel: &Path,
        patch: &[u8],
        mode: PatchMode,
        guard: &PatchGuard,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if let Some(expected) = &guard.index_oid {
            let out = self
                .runner
                .read(toplevel)
                .env("GIT_LITERAL_PATHSPECS", "1")
                .args(["ls-files", "-s", "-z", "--"])
                .arg(&guard.path)
                .cancel_token(cancel)
                .run()?;
            if parse_index_oid(&out.stdout).as_deref() != Some(expected.as_str()) {
                return Err(stale(&guard.path));
            }
        }
        if let Some(expected) = &guard.worktree_oid {
            let out = self
                .runner
                .read(toplevel)
                .args(["hash-object", "--"])
                .arg(&guard.path)
                .cancel_token(cancel)
                .run()?;
            if out.stdout_text().trim() != expected {
                return Err(stale(&guard.path));
            }
        }
        let mut args = vec!["apply", "--recount", "--whitespace=nowarn"];
        if mode.is_cached() {
            args.push("--cached");
        }
        if mode.is_reverse() {
            args.push("-R");
        }
        let run = |check: bool| {
            let mut cmd = self.runner.write(toplevel).args(&args);
            if check {
                cmd = cmd.arg("--check");
            }
            cmd.arg("-")
                .stdin(patch.to_vec())
                .cancel_token(cancel)
                .run()
                .map(drop)
        };
        run(true)?;
        run(false)
    }

    fn check_patch(
        &self,
        toplevel: &Path,
        patch: &[u8],
        cancel: &CancelToken,
    ) -> Result<crate::apply_patch::ApplyCheck, GitError> {
        self.check_patch_impl(toplevel, patch, cancel)
    }

    fn apply_patch_file(
        &self,
        toplevel: &Path,
        patch: &[u8],
        three_way: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.apply_patch_file_impl(toplevel, patch, three_way, cancel)
    }

    fn apply_mailbox(
        &self,
        toplevel: &Path,
        patch: &[u8],
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        self.apply_mailbox_impl(toplevel, patch, cancel)
    }

    fn backup_index(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<IndexBackup, GitError> {
        self.backup_index_impl(toplevel, paths, cancel)
    }

    fn restore_index(
        &self,
        toplevel: &Path,
        backup: &IndexBackup,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.restore_index_impl(toplevel, backup, cancel)
    }

    fn backup(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<(PathBuf, String)>, GitError> {
        let existing: Vec<&PathBuf> = paths
            .iter()
            .filter(|p| files::metadata(toplevel.join(p)).is_ok_and(|m| m.is_regular_file()))
            .collect();
        if existing.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = String::new();
        for path in &existing {
            input.push_str(&path.to_string_lossy());
            input.push('\n');
        }
        let out = self
            .runner
            .write(toplevel)
            .args(["hash-object", "-w", "--no-filters", "--stdin-paths"])
            .stdin(input)
            .cancel_token(cancel)
            .run()?;
        let oids: Vec<String> = out.stdout_text().lines().map(str::to_owned).collect();
        if oids.len() != existing.len() {
            return Err(GitError::new(
                "hash-object --stdin-paths",
                GitErrorKind::UnexpectedOutput,
                format!("{} ids for {} files", oids.len(), existing.len()),
            ));
        }
        Ok(existing.into_iter().cloned().zip(oids).collect())
    }

    fn discard(
        &self,
        toplevel: &Path,
        tracked: &[PathBuf],
        untracked: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let has_head = self.resolve(toplevel, "HEAD", cancel)?.is_some();
        let delete = |paths: &[PathBuf]| -> Result<(), GitError> {
            for path in paths {
                let target = toplevel.join(path);
                match files::remove_file(&target) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        return Err(GitError::new(
                            format!("delete {}", target.display()),
                            GitErrorKind::Io,
                            err.to_string(),
                        ))
                    }
                }
            }
            Ok(())
        };
        if has_head {
            let cmd = self.runner.write(toplevel).args([
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
            ]);
            run_with_paths(cmd, Some(tracked), cancel)?;
        } else if !tracked.is_empty() {
            // Before the first commit everything tracked is new.
            self.unstage(toplevel, Some(tracked), cancel)?;
            delete(tracked)?;
        }
        delete(untracked)
    }

    fn restore_backup(
        &self,
        toplevel: &Path,
        files: &[(PathBuf, String)],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        for (path, oid) in files {
            let target = toplevel.join(path);
            if oid.is_empty() {
                // The file did not exist before: undo removes it.
                match files::remove_file(&target) {
                    Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                        return Err(GitError::new(
                            format!("delete {}", target.display()),
                            GitErrorKind::Io,
                            err.to_string(),
                        ));
                    }
                    _ => continue,
                }
            }
            let out = self
                .runner
                .read(toplevel)
                .args(["cat-file", "blob", oid])
                .cancel_token(cancel)
                .run()?;
            let io = |err: std::io::Error| {
                GitError::new(
                    format!("write {}", target.display()),
                    GitErrorKind::Io,
                    err.to_string(),
                )
            };
            if let Some(parent) = target.parent() {
                files::create_dir_all(parent).map_err(io)?;
            }
            files::write(&target, &out.stdout).map_err(io)?;
        }
        Ok(())
    }

    fn init(
        &self,
        path: &Path,
        initial_branch: &str,
        existing: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let error = if existing {
            init_folder_error(path)
        } else {
            new_worktree_path_error(path)
        };
        if let Some(error) = error {
            return Err(GitError::new("init", GitErrorKind::AlreadyExists, error));
        }
        // fs: local (init and clone make folders on this computer)
        fs::create_dir_all(path).map_err(|err| {
            GitError::new(
                format!("create {}", path.display()),
                GitErrorKind::Io,
                err.to_string(),
            )
        })?;
        self.runner
            .write(path)
            .args(["init", "--initial-branch"])
            .arg(initial_branch)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    fn clone(
        &self,
        url: &str,
        path: &Path,
        options: &CloneOptions,
        progress: ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let (parent, target) = match Location::parse(path) {
            Some(location) => host_clone_folder(&location, cancel)?,
            None => {
                if let Some(error) = new_worktree_path_error(path) {
                    return Err(GitError::new("clone", GitErrorKind::AlreadyExists, error));
                }
                let parent = path.parent().unwrap_or_else(|| Path::new("."));
                (parent.to_path_buf(), path.to_path_buf())
            }
        };
        files::create_dir_all(&parent).map_err(|err| {
            let kind = match err.kind() {
                io::ErrorKind::NotConnected => GitErrorKind::SshConnect,
                _ => GitErrorKind::Io,
            };
            let command = format!("create {}", parent.display());
            GitError::new(command, kind, err.to_string())
        })?;
        let mut cmd = self
            .runner
            .write(&parent)
            .args(["clone", "--progress", "--no-local"]);
        if let Some(branch) = &options.branch {
            cmd = cmd.arg("--branch").arg(branch);
        }
        if options.submodules {
            cmd = cmd.arg("--recurse-submodules");
        }
        cmd.arg("--")
            .arg(url)
            .arg(target)
            .on_progress(progress)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    fn write_commit_graph(&self, repo: &Path, cancel: &CancelToken) -> Result<(), GitError> {
        self.runner
            .write(repo)
            .args(["commit-graph", "write", "--reachable", "--changed-paths"])
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    fn trust_folder(&self, folder: &Path, cancel: &CancelToken) -> Result<bool, GitError> {
        self.add_safe_directory(folder, cancel)
    }

    fn commit_identity(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<crate::identity::CommitIdentity>, GitError> {
        self.read_commit_identity(repo, cancel)
    }

    fn global_identity(&self, cancel: &CancelToken) -> Result<Option<(String, String)>, GitError> {
        self.read_global_identity(cancel)
    }

    fn set_identity(
        &self,
        repo: &Path,
        name: &str,
        email: &str,
        scope: crate::identity::IdentityScope,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.write_identity(repo, name, email, scope, cancel)
    }

    fn unset_identity(&self, repo: &Path, cancel: &CancelToken) -> Result<(), GitError> {
        self.remove_repo_identity(repo, cancel)
    }

    fn config_values(
        &self,
        target: &crate::profiles::ConfigTarget,
        key: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        self.config_values_impl(target, key, cancel)
    }

    fn config_add(
        &self,
        target: &crate::profiles::ConfigTarget,
        key: &str,
        value: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.config_add_impl(target, key, value, cancel)
    }

    fn config_unset(
        &self,
        target: &crate::profiles::ConfigTarget,
        key: &str,
        value: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.config_unset_impl(target, key, value, cancel)
    }

    fn global_default_branch(&self, cancel: &CancelToken) -> Result<Option<String>, GitError> {
        // `--global` reads no repository's config; any existing folder will do.
        let result = self
            .runner
            .read(&std::env::temp_dir())
            .args(["config", "--global", "--get", "init.defaultBranch"])
            .cancel_token(cancel)
            .run();
        match result {
            Ok(out) => {
                let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                Ok((!name.is_empty()).then_some(name))
            }
            // Not set (or no global config file).
            Err(err) if err.exit_code == Some(1) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn root_commit(&self, repo: &Path, cancel: &CancelToken) -> Result<Option<String>, GitError> {
        // An unborn branch has no commits.
        if self
            .read(repo, &["rev-parse", "--verify", "-q", "HEAD"], cancel)
            .is_err()
        {
            return Ok(None);
        }
        let out = self.read(repo, &["rev-list", "--max-parents=0", "HEAD", "--"], cancel)?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .min()
            .map(str::to_owned))
    }

    /// `git remote -v`, then the remotes' `gitbelloWebHost` keys (cached
    /// until the config files change).
    fn remotes(&self, repo: &Path, cancel: &CancelToken) -> Result<Vec<Remote>, GitError> {
        let read = || {
            let mut remotes =
                parse_remote_urls(&self.read(repo, &["remote", "-v"], cancel)?.stdout);
            if !remotes.is_empty() {
                let args = ["config", "--null", "--get-regexp", WEB_HOST_PATTERN];
                match self.read(repo, &args, cancel) {
                    Ok(out) => crate::repo::apply_web_hosts(&out.stdout, &mut remotes),
                    // No remote has one.
                    Err(err) if err.exit_code == Some(1) => {}
                    Err(err) => return Err(err),
                }
            }
            Ok(remotes)
        };
        match self.repo_paths(repo, cancel) {
            Ok(paths) => self.reads.remotes(&paths, read),
            Err(err) if err.kind == GitErrorKind::Cancelled => Err(err),
            Err(_) => read(),
        }
    }

    fn sync(
        &self,
        toplevel: &Path,
        op: &SyncOp,
        progress: ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let cmd = self.runner.write(toplevel);
        let cmd = match op {
            SyncOp::Fetch { remote } => {
                let cmd = cmd.args(["fetch", "--progress", "--prune"]);
                match remote {
                    Some(remote) => cmd.arg(remote),
                    None => cmd.arg("--all"),
                }
            }
            SyncOp::FetchBranch { remote, branch } => {
                cmd.args(["fetch", "--progress", "--", remote, branch])
            }
            SyncOp::FetchTag { remote, name } => {
                let refspec = format!("refs/tags/{name}:refs/tags/{name}");
                cmd.args(["fetch", "--progress", "--no-tags", "--", remote, &refspec])
            }
            SyncOp::Pull { mode, upstream } => {
                // Explicit flags win over the user's pull.rebase / pull.ff config.
                let flags: &[&str] = match mode {
                    PullMode::FastForwardOnly => &["--ff-only", "--no-rebase"],
                    PullMode::Merge => &["--no-rebase", "--ff", "--no-edit"],
                    PullMode::Rebase => &["--rebase"],
                };
                let cmd = cmd.args(["pull", "--progress", "--autostash"]).args(flags);
                match upstream {
                    Some((remote, branch)) => cmd.args(["--", remote, branch]),
                    None => cmd,
                }
            }
            SyncOp::Push(spec) => {
                let mut cmd = cmd.args(["push", "--progress"]);
                if spec.set_upstream {
                    cmd = cmd.arg("--set-upstream");
                }
                if let Some(lease) = spec.lease_arg() {
                    cmd = cmd.arg(lease);
                }
                cmd.arg(&spec.remote).args(&spec.refspecs)
            }
            SyncOp::PushAtomic(spec) => {
                let mut cmd = cmd.args(["push", "--progress", "--atomic"]);
                if spec.set_upstream {
                    cmd = cmd.arg("--set-upstream");
                }
                for (destination, expected) in &spec.leases {
                    cmd = cmd.arg(format!("--force-with-lease={destination}:{expected}"));
                }
                cmd.arg(&spec.remote).args(&spec.refspecs)
            }
        };
        cmd.on_progress(progress)
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    fn ref_snapshot(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<crate::oplog::RefSnapshot, GitError> {
        self.ref_snapshot_impl(repo, cancel)
    }

    fn update_refs(
        &self,
        repo: &Path,
        updates: &[crate::oplog::RefUpdate],
        message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.update_refs_impl(repo, updates, message, cancel)
    }

    fn commit_subjects(
        &self,
        repo: &Path,
        oids: &[String],
        cancel: &CancelToken,
    ) -> Result<HashMap<String, String>, GitError> {
        self.commit_subjects_impl(repo, oids, cancel)
    }

    fn list_refs(
        &self,
        repo: &Path,
        prefix: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<(String, String)>, GitError> {
        self.list_refs_impl(repo, prefix, cancel)
    }

    fn changed_paths(
        &self,
        repo: &Path,
        from: &str,
        to: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.changed_paths_impl(repo, from, to, cancel)
    }

    fn restore_checkout(
        &self,
        worktree: &Path,
        head: &crate::oplog::Head,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.restore_checkout_impl(worktree, head, cancel)
    }

    fn reset_keep(&self, worktree: &Path, oid: &str, cancel: &CancelToken) -> Result<(), GitError> {
        self.reset_keep_impl(worktree, oid, cancel)
    }

    fn is_ancestor(
        &self,
        repo: &Path,
        ancestor: &str,
        of: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        self.is_ancestor_impl(repo, ancestor, of, cancel)
    }

    fn ref_op(&self, toplevel: &Path, op: &RefOp, cancel: &CancelToken) -> Result<(), GitError> {
        let git = |args: &[&str]| {
            self.runner
                .write(toplevel)
                .args(args)
                .cancel_token(cancel)
                .run()
                .map(drop)
        };
        match op {
            RefOp::Checkout(CheckoutTarget::Branch(name)) => git(&["switch", "--no-guess", name]),
            RefOp::Checkout(CheckoutTarget::Track { remote_ref, local }) => {
                git(&["switch", "--create", local, "--track", remote_ref])
            }
            RefOp::Checkout(CheckoutTarget::Detach(oid)) => git(&["switch", "--detach", oid]),
            RefOp::CreateBranch {
                name,
                start,
                checkout: true,
            } => git(&["switch", "--create", name, start]),
            RefOp::CreateBranch {
                name,
                start,
                checkout: false,
            } => git(&["branch", name, start]),
            RefOp::RenameBranch { old, new } => git(&["branch", "--move", old, new]),
            RefOp::DeleteBranch { name, force } => {
                git(&["branch", if *force { "-D" } else { "-d" }, name])
            }
            RefOp::SetUpstream {
                branch,
                upstream: Some(upstream),
            } => git(&["branch", &format!("--set-upstream-to={upstream}"), branch]),
            RefOp::SetUpstream {
                branch,
                upstream: None,
            } => git(&["branch", "--unset-upstream", branch]),
            RefOp::CreateTag {
                name,
                target,
                message: None,
            } => git(&["tag", name, target]),
            RefOp::CreateTag {
                name,
                target,
                message: Some(message),
            } => self
                .runner
                .write(toplevel)
                .args(["tag", "--annotate", name, "-F", "-", target])
                .stdin(message.as_bytes().to_vec())
                .cancel_token(cancel)
                .run()
                .map(drop),
            RefOp::DeleteTag { name } => git(&["tag", "--delete", name]),
            RefOp::DeleteRef { name } => git(&["update-ref", "-d", name]),
            RefOp::AddRemote { name, url } => git(&["remote", "add", "--", name, url]),
            RefOp::RenameRemote { old, new } => git(&["remote", "rename", "--", old, new]),
            RefOp::RemoveRemote { name } => git(&["remote", "remove", "--", name]),
            RefOp::SetRemoteUrl { name, url } => git(&["remote", "set-url", "--", name, url]),
            RefOp::SetRemotePushUrl { name, url } => {
                let key = format!("remote.{name}.pushurl");
                match url {
                    // `remote set-url --push` refuses a key with several values.
                    Some(url) => git(&["config", "--replace-all", &key, url]),
                    // Exit 5: none was set.
                    None => match git(&["config", "--unset-all", &key]) {
                        Err(err) if err.exit_code == Some(5) => Ok(()),
                        other => other,
                    },
                }
            }
            RefOp::SetRemoteWebHost { name, kind } => {
                let key = format!("remote.{name}.{}", crate::web_links::WEB_HOST_KEY);
                match kind {
                    Some(kind) => git(&["config", &key, kind]),
                    // Exit 5: it was not set.
                    None => match git(&["config", "--unset-all", &key]) {
                        Err(err) if err.exit_code == Some(5) => Ok(()),
                        other => other,
                    },
                }
            }
            RefOp::CherryPick {
                commits,
                no_commit,
                record_origin,
            } => {
                if commits.is_empty() {
                    return Ok(());
                }
                let mut args = vec!["-c", "merge.conflictStyle=zdiff3", "cherry-pick"];
                if *record_origin {
                    args.push("-x");
                }
                if *no_commit {
                    args.push("--no-commit");
                }
                if let [commit] = commits.as_slice() {
                    let parents = ["rev-list", "--parents", "-n", "1", commit, "--"];
                    let out = self.read(toplevel, &parents, cancel)?;
                    // The commit itself plus more than one parent: a merge.
                    if out.stdout_text().split_whitespace().count() > 2 {
                        args.extend(["--mainline", "1"]);
                    }
                }
                args.extend(commits.iter().map(String::as_str));
                git(&args)
            }
            RefOp::Revert { commits } => match commits.as_slice() {
                [] => Ok(()),
                [commit] => {
                    let parents = ["rev-list", "--parents", "-n", "1", commit, "--"];
                    let out = self.read(toplevel, &parents, cancel)?;
                    if out.stdout_text().split_whitespace().count() > 2 {
                        git(&["revert", "--no-edit", "--mainline", "1", commit])
                    } else {
                        git(&["revert", "--no-edit", commit])
                    }
                }
                // Newest first: later changes come off before the ones they build on.
                many => {
                    let mut args = vec!["revert", "--no-edit"];
                    args.extend(many.iter().rev().map(String::as_str));
                    git(&args)
                }
            },
            RefOp::Abort(operation) => git(abort_args(*operation)),
        }
    }

    fn stash_push(
        &self,
        toplevel: &Path,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        let _lock = self.shelf_lock(toplevel, cancel)?;
        let before = self.stash_top(toplevel, cancel)?;
        self.runner
            .write(toplevel)
            .args(["stash", "push", "--include-untracked", "-m", message])
            .cancel_token(cancel)
            .run()?;
        let after = self.stash_top(toplevel, cancel)?;
        Ok(after.filter(|top| Some(top) != before.as_ref()))
    }

    fn stash_pop(
        &self,
        toplevel: &Path,
        expected: &str,
        index: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let _lock = self.shelf_lock(toplevel, cancel)?;
        if self.stash_top(toplevel, cancel)?.as_deref() != Some(expected) {
            return Err(GitError::new(
                "stash pop",
                GitErrorKind::Stale,
                format!("the newest stash is no longer {expected}; apply it from the stash list"),
            ));
        }
        let mut cmd = self.runner.write(toplevel).args(["stash", "pop"]);
        if index {
            cmd = cmd.arg("--index");
        }
        cmd.cancel_token(cancel).run().map(drop)
    }

    fn shelve(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        message: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        let _lock = self.shelf_lock(toplevel, cancel)?;
        let before = self.stash_top(toplevel, cancel)?;
        let cmd = self.runner.write(toplevel).args([
            "stash",
            "push",
            "--include-untracked",
            "-m",
            message,
        ]);
        let paths = (!paths.is_empty()).then_some(paths);
        run_with_paths(cmd, paths, cancel)?;
        let after = self.stash_top(toplevel, cancel)?;
        Ok(after.filter(|top| Some(top) != before.as_ref()))
    }

    fn shelve_selection(
        &self,
        toplevel: &Path,
        selection: &ShelfSelection,
        subject: &str,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        self.shelve_parts(toplevel, selection, subject, cancel)
    }

    fn restore_shelf(
        &self,
        toplevel: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let _lock = self.shelf_lock(toplevel, cancel)?;
        self.stash_index(toplevel, oid, cancel)?;
        let apply = |index: bool| {
            let mut cmd = self.runner.write(toplevel).args(["stash", "apply"]);
            if index {
                cmd = cmd.arg("--index");
            }
            cmd.arg(oid).cancel_token(cancel).run().map(drop)
        };
        let applied = match apply(true) {
            // `--index` refuses, touching nothing, when the staged part does
            // not apply: the changes come back unstaged instead.
            Err(err) if err.stderr.contains("--index") => apply(false),
            result => result,
        };
        match applied {
            Ok(()) => {}
            // stash apply will not merge into local edits (or over a file
            // that is on disk again): put the changes on them as a patch.
            Err(err)
                if matches!(
                    err.kind,
                    GitErrorKind::LocalChanges | GitErrorKind::AlreadyExists
                ) =>
            {
                self.apply_shelf_patch(toplevel, oid, None, cancel)?
            }
            Err(err) => return Err(err),
        }
        // Applied: dropping must not be cut short by a cancel.
        self.drop_shelf_unlocked(toplevel, oid, &CancelToken::new())
    }

    fn drop_shelf(&self, repo: &Path, oid: &str, cancel: &CancelToken) -> Result<(), GitError> {
        let _lock = self.shelf_lock(repo, cancel)?;
        self.drop_shelf_unlocked(repo, oid, cancel)
    }

    fn restore_shelf_files(
        &self,
        repo: &Path,
        oid: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<ShelfChange, GitError> {
        self.edit_shelf_files(repo, oid, paths, true, cancel)
    }

    fn discard_shelf_files(
        &self,
        repo: &Path,
        oid: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<ShelfChange, GitError> {
        self.edit_shelf_files(repo, oid, paths, false, cancel)
    }

    fn undo_shelf_change(
        &self,
        repo: &Path,
        change: &ShelfChange,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.undo_shelf_file_change(repo, change, cancel)
    }

    fn forget_shelf_change(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.remove_shelf_backup(repo, oid, cancel)
    }

    fn store_shelf(
        &self,
        repo: &Path,
        oid: &str,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let _lock = self.shelf_lock(repo, cancel)?;
        self.store_shelf_unlocked(repo, oid, message, cancel)
    }

    fn rename_shelf(
        &self,
        repo: &Path,
        oid: &str,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let _lock = self.shelf_lock(repo, cancel)?;
        let index = self.stash_index(repo, oid, cancel)?;
        if index == 0 {
            // `stash store` does nothing when refs/stash already points at
            // this commit. Keep it reachable while replacing the top entry,
            // and put the original back if storing its new name fails.
            let entries = self.stashes(repo, cancel)?;
            let original = crate::repo::shelves(&entries)
                .into_iter()
                .find(|s| s.oid == oid)
                .ok_or_else(|| stale_shelf(oid))?;
            let backup = format!("refs/gitbello/rename-shelf/{oid}");
            self.runner
                .write(repo)
                .args(["update-ref", &backup, oid, ""])
                .cancel_token(cancel)
                .run()?;
            let finish = CancelToken::new();
            let remove_backup = || {
                self.runner
                    .write(repo)
                    .args(["update-ref", "-d", &backup, oid])
                    .cancel_token(&finish)
                    .run()
                    .map(drop)
            };
            if let Err(error) = self.drop_shelf_unlocked(repo, oid, &finish) {
                remove_backup()?;
                return Err(error);
            }
            if let Err(error) = self.store_shelf_unlocked(repo, oid, message, &finish) {
                // Leave the backup ref in place if recovery itself fails.
                self.store_shelf_unlocked(repo, oid, &original.subject, &finish)?;
                remove_backup()?;
                return Err(error);
            }
            return remove_backup();
        }
        self.store_shelf_unlocked(repo, oid, message, cancel)?;
        // The old entry moved one down; check it is still this shelf.
        let old = index + 1;
        let restore = CancelToken::new();
        let list = self.stashes(repo, &restore)?;
        if list.get(old).map(|e| e.oid.as_str()) != Some(oid) {
            return Err(stale_shelf(oid));
        }
        let selector = format!("stash@{{{old}}}");
        self.runner
            .write(repo)
            .args(["stash", "drop", "-q", &selector])
            .cancel_token(&restore)
            .run()
            .map(drop)
    }

    fn shelf_files(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<ShelfFile>, GitError> {
        let tracked_args = ["stash", "show", "-z", "-M", "--name-status", oid];
        let out = self.read(repo, &tracked_args, cancel)?;
        let mut files: Vec<ShelfFile> = parse_name_status(&out.stdout)
            .map_err(|e| unexpected(&tracked_args, e))?
            .into_iter()
            .map(|f| ShelfFile {
                change: f.change,
                path: f.path,
                original_path: f.original_path,
                untracked: false,
                index_only: false,
            })
            .collect();
        // A stash can contain staged edits whose working-copy content equals
        // the base. Include these so partial edits never leave an invisible
        // index-only remainder behind.
        let staged_args = [
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "-z",
            "-M",
            "--name-status",
            &format!("{oid}^1"),
            &format!("{oid}^2"),
            "--",
        ];
        let staged = self.read(repo, &staged_args, cancel)?;
        for f in parse_name_status(&staged.stdout).map_err(|e| unexpected(&staged_args, e))? {
            let represented = files.iter().any(|known| {
                known.path == f.path
                    || (f.original_path.is_some() && known.original_path == f.original_path)
            });
            if !represented {
                files.push(ShelfFile {
                    change: f.change,
                    path: f.path,
                    original_path: f.original_path,
                    untracked: false,
                    index_only: true,
                });
            }
        }
        let untracked_args = [
            "stash",
            "show",
            "-z",
            "--name-only",
            "--only-untracked",
            oid,
        ];
        let out = self.read(repo, &untracked_args, cancel)?;
        files.extend(
            out.stdout
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .map(|p| ShelfFile {
                    change: crate::repo::Change::Added,
                    path: crate::repo::git_path(p),
                    original_path: None,
                    untracked: true,
                    index_only: false,
                }),
        );
        Ok(files)
    }

    fn worktree_op(
        &self,
        repo: &Path,
        op: &WorktreeOp,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if let WorktreeOp::Add { path, .. } = op {
            self.exclude_default_worktrees(repo, path, cancel)?;
        }
        let mut cmd = self.runner.write(repo).arg("worktree");
        cmd = match op {
            WorktreeOp::Add {
                path,
                branch,
                start: Some(start),
            } => cmd
                .args(["add", "--no-track", "-b", branch])
                .arg(worktree_arg(path))
                .arg(start),
            WorktreeOp::Add {
                path,
                branch,
                start: None,
            } => cmd.arg("add").arg(worktree_arg(path)).arg(branch),
            // A locked worktree needs the force flag twice.
            WorktreeOp::Remove { path, force } => {
                let cmd = cmd.arg("remove");
                let cmd = if *force { cmd.args(["-f", "-f"]) } else { cmd };
                cmd.arg(worktree_arg(path))
            }
            WorktreeOp::Lock { path, reason } => {
                let cmd = cmd.arg("lock");
                let cmd = if reason.is_empty() {
                    cmd
                } else {
                    cmd.args(["--reason", reason])
                };
                cmd.arg(worktree_arg(path))
            }
            WorktreeOp::Unlock { path } => cmd.arg("unlock").arg(worktree_arg(path)),
            WorktreeOp::Move { path, to } => cmd
                .arg("move")
                .arg(worktree_arg(path))
                .arg(worktree_arg(to)),
            WorktreeOp::Repair { paths } => paths
                .iter()
                .fold(cmd.arg("repair"), |cmd, path| cmd.arg(worktree_arg(path))),
        };
        cmd.cancel_token(cancel).run().map(drop)
    }

    fn merged_branches(
        &self,
        repo: &Path,
        base: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let merged = format!("--merged={base}");
        let args = [
            "for-each-ref",
            "--format=%(refname)",
            &merged,
            "refs/heads/",
        ];
        let out = self.read(repo, &args, cancel)?;
        Ok(out
            .stdout_text()
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect())
    }

    fn first_parent_line(
        &self,
        repo: &Path,
        base: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let count = format!("--max-count={limit}");
        let args = ["rev-list", "--first-parent", &count, base, "--"];
        let out = self.read(repo, &args, cancel)?;
        Ok(out
            .stdout_text()
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect())
    }

    fn count_commits(
        &self,
        repo: &Path,
        bases: &[String],
        tip: &str,
        cancel: &CancelToken,
    ) -> Result<u32, GitError> {
        let excluded: Vec<String> = bases.iter().map(|b| format!("^{b}")).collect();
        let mut args = vec!["rev-list", "--count", tip];
        args.extend(excluded.iter().map(String::as_str));
        args.push("--");
        let out = self.read(repo, &args, cancel)?;
        out.stdout_text().trim().parse().map_err(|_| {
            GitError::new(
                format!("rev-list --count {tip}"),
                GitErrorKind::UnexpectedOutput,
                out.stdout_text(),
            )
        })
    }

    fn merged_by_content(
        &self,
        repo: &Path,
        bases: &[String],
        tips: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<ContentMerge>, GitError> {
        self.merged_by_content_impl(repo, bases, tips, limit, cancel)
    }

    fn tags(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<crate::repo::TagInfo>, GitError> {
        self.tags_impl(repo, cancel)
    }

    fn commit_summaries(
        &self,
        repo: &Path,
        oids: &[String],
        cancel: &CancelToken,
    ) -> Result<HashMap<String, (i64, String)>, GitError> {
        self.commit_summaries_impl(repo, oids, cancel)
    }

    fn remote_has_branch(
        &self,
        repo: &Path,
        remote: &str,
        branch: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        let name = format!("refs/heads/{branch}");
        let out = self.read(repo, &["ls-remote", remote, &name], cancel)?;
        Ok(!out.stdout.is_empty())
    }

    fn remote_tags(
        &self,
        repo: &Path,
        remote: &str,
        cancel: &CancelToken,
    ) -> Result<HashMap<String, String>, GitError> {
        let out = self.read(repo, &["ls-remote", "--tags", remote], cancel)?;
        Ok(crate::web_links::parse_remote_tags(&out.stdout_text()))
    }

    fn local_only_commits(
        &self,
        repo: &Path,
        remote: &str,
        on_remote: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        let max = format!("--max-count={limit}");
        let remotes = format!("--remotes={remote}");
        // The remote's tags go through stdin (any number of them); a tag
        // whose objects were never fetched names nothing here.
        let mut args = vec!["rev-list", &max, "--ignore-missing", "--branches", "--tags"];
        // Unborn: HEAD names nothing yet.
        if self.resolve(repo, "HEAD", cancel)?.is_some() {
            args.push("HEAD");
        }
        args.extend(["--stdin", "--not", &remotes, "--"]);
        let input: String = on_remote
            .iter()
            .map(|oid| {
                format!(
                    "^{oid}
"
                )
            })
            .collect();
        let out = self
            .runner
            .read(repo)
            .args(&args)
            .stdin(input.into_bytes())
            .cancel_token(cancel)
            .run()?;
        Ok(out
            .stdout_text()
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect())
    }

    fn activity_log(
        &self,
        repo: &Path,
        since: i64,
        cancel: &CancelToken,
    ) -> Result<ActivityLog, GitError> {
        self.activity_log_impl(repo, since, cancel)
    }

    fn never_pushed(
        &self,
        repo: &Path,
        oids: &[String],
        tracked: &[String],
        cancel: &CancelToken,
    ) -> Result<Vec<u32>, GitError> {
        if oids.is_empty() || !self.has_remote_branches(repo, cancel)? {
            return Ok(vec![0; oids.len()]);
        }
        // Every commit of the tips that no remote branch and no tracked
        // branch has, with its parents; revisions on stdin (read without
        // the command line's --not) so many branches fit.
        let mut input = String::new();
        for oid in oids {
            input.push_str(oid);
            input.push('\n');
        }
        for name in tracked {
            input.push('^');
            input.push_str(name);
            input.push('\n');
        }
        let out = self
            .runner
            .read(repo)
            .args(["rev-list", "--parents", "--stdin", "--not", "--remotes"])
            .stdin(input)
            .cancel_token(cancel)
            .run()?;
        let text = out.stdout_text();
        Ok(count_unpushed(&text, oids))
    }

    fn unreferenced_count(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<u32, GitError> {
        let args = [
            "rev-list",
            "--count",
            oid,
            "--not",
            "--branches",
            "--remotes",
            "--tags",
            "--",
        ];
        let out = self.read(repo, &args, cancel)?;
        out.stdout_text().trim().parse().map_err(|_| {
            GitError::new(
                format!("rev-list --count {oid}"),
                GitErrorKind::UnexpectedOutput,
                out.stdout_text(),
            )
        })
    }

    fn resolve(
        &self,
        repo: &Path,
        rev: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        let rev = format!("{rev}^{{commit}}");
        match self.read(repo, &["rev-parse", "-q", "--verify", &rev], cancel) {
            Ok(out) => Ok(Some(out.stdout_text().trim().to_owned())),
            Err(err) if err.exit_code == Some(1) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn merge_preview(
        &self,
        toplevel: &Path,
        target: &str,
        into: &str,
        branch: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<MergePreview, GitError> {
        self.merge_preview_impl(toplevel, target, into, branch, cancel)
    }

    fn merge(
        &self,
        toplevel: &Path,
        target: &str,
        mode: MergeMode,
        message: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.merge_impl(toplevel, target, mode, message, cancel)
    }

    fn rebase_check(
        &self,
        toplevel: &Path,
        target: &str,
        cancel: &CancelToken,
    ) -> Result<RebaseCheck, GitError> {
        self.rebase_check_impl(toplevel, target, cancel)
    }

    fn pick_check(
        &self,
        toplevel: &Path,
        commits: &[String],
        cancel: &CancelToken,
    ) -> Result<PickCheck, GitError> {
        self.pick_check_impl(toplevel, commits, cancel)
    }

    fn rebase(&self, toplevel: &Path, target: &str, cancel: &CancelToken) -> Result<(), GitError> {
        self.rebase_impl(toplevel, target, cancel)
    }

    fn undo_rebase(
        &self,
        toplevel: &Path,
        after: &str,
        before: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.undo_rebase_impl(toplevel, after, before, cancel)
    }

    fn reset_head(
        &self,
        toplevel: &Path,
        target: &str,
        mode: crate::reset::ResetMode,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.runner
            .write(toplevel)
            .args(["reset", "-q", mode.flag(), target])
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    fn undo_reset(
        &self,
        toplevel: &Path,
        after: &str,
        before: &str,
        mode: crate::reset::ResetMode,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if self.resolve(toplevel, "HEAD", cancel)?.as_deref() != Some(after) {
            return Err(GitError::new(
                "undo reset",
                GitErrorKind::Stale,
                "HEAD moved since the reset; refresh and try again",
            ));
        }
        match mode.undo_flag() {
            Some(flag) => self
                .runner
                .write(toplevel)
                .args(["reset", "-q", flag, before])
                .cancel_token(cancel)
                .run()
                .map(drop),
            None => self.reset_keep_impl(toplevel, before, cancel),
        }
    }

    fn rewrite_history(
        &self,
        toplevel: &Path,
        plan: &crate::history_edit::RewritePlan,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.rewrite_history_impl(toplevel, plan, cancel)
    }

    fn arrange_check(
        &self,
        toplevel: &Path,
        arrange: &crate::history_edit::Arrange,
        list: &crate::history_edit::Rewritable,
        cancel: &CancelToken,
    ) -> Result<crate::history_edit::ArrangeCheck, GitError> {
        self.arrange_check_impl(toplevel, arrange, list, cancel)
    }

    fn absorb_check(
        &self,
        toplevel: &Path,
        source: &AbsorbInput,
        list: &crate::history_edit::Rewritable,
        cancel: &CancelToken,
    ) -> Result<crate::absorb::Absorption, GitError> {
        self.absorb_check_impl(toplevel, source, list, cancel)
    }

    fn absorb(
        &self,
        toplevel: &Path,
        source: &AbsorbInput,
        list: &crate::history_edit::Rewritable,
        include_pushed: bool,
        skipped: &[(String, String)],
        shelf_message: &str,
        cancel: &CancelToken,
    ) -> Result<crate::absorb::Absorption, GitError> {
        self.absorb_impl(
            toplevel,
            source,
            list,
            include_pushed,
            skipped,
            shelf_message,
            cancel,
        )
    }

    fn fold_in(
        &self,
        toplevel: &Path,
        write: &IndexWrite,
        list: &crate::history_edit::Rewritable,
        target: usize,
        shelf_message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.fold_in_impl(toplevel, write, list, target, shelf_message, cancel)
    }

    fn fold_in_check(
        &self,
        toplevel: &Path,
        write: &IndexWrite,
        list: &crate::history_edit::Rewritable,
        target: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        self.fold_in_check_impl(toplevel, write, list, target, cancel)
    }

    fn undo_keeping_files(
        &self,
        toplevel: &Path,
        after: &str,
        before: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.undo_keeping_files_impl(toplevel, after, before, cancel)
    }

    fn operation_details(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<OperationDetails>, GitError> {
        self.operation_details_impl(repo, cancel)
    }

    fn conflict_file(
        &self,
        toplevel: &Path,
        path: &Path,
        kind: ConflictKind,
        cancel: &CancelToken,
    ) -> Result<ConflictFile, GitError> {
        self.conflict_file_impl(toplevel, path, kind, cancel)
    }

    fn resolved_paths(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.resolved_paths_impl(toplevel, cancel)
    }

    fn conflict_op(
        &self,
        toplevel: &Path,
        op: &ConflictOp,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.conflict_op_impl(toplevel, op, cancel)
    }

    fn continue_operation(
        &self,
        toplevel: &Path,
        operation: Operation,
        message: Option<&str>,
        skip_hooks: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let options = CommitOptions {
            skip_hooks,
            ..CommitOptions::default()
        };
        self.continue_operation_impl(toplevel, operation, message, options, cancel)
    }

    fn continue_operation_with(
        &self,
        toplevel: &Path,
        operation: Operation,
        message: Option<&str>,
        options: CommitOptions,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.continue_operation_impl(toplevel, operation, message, options, cancel)
    }

    fn skip_operation(
        &self,
        toplevel: &Path,
        operation: Operation,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.skip_operation_impl(toplevel, operation, cancel)
    }

    fn sequence_start(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        self.sequence_start_impl(toplevel, cancel)
    }

    fn compare(
        &self,
        toplevel: &Path,
        request: &CompareRequest,
        cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        self.compare_sides(toplevel, request, cancel)
    }

    fn compare_commit(
        &self,
        toplevel: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        self.compare_one_commit(toplevel, oid, cancel)
    }

    fn compare_versions(
        &self,
        toplevel: &Path,
        request: &CompareRequest,
        default_base: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        self.compare_versions_impl(toplevel, request, default_base, cancel)
    }

    fn compare_interdiff(
        &self,
        toplevel: &Path,
        old: &str,
        new: &str,
        cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        self.compare_interdiff_impl(toplevel, old, new, cancel)
    }

    fn restore_from(
        &self,
        toplevel: &Path,
        oid: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<(PathBuf, String)>, GitError> {
        self.restore_paths_from(toplevel, oid, paths, cancel)
    }

    fn write_patch(
        &self,
        toplevel: &Path,
        source: &crate::patch::PatchSource,
        out: &Path,
        cancel: &CancelToken,
    ) -> Result<u64, GitError> {
        self.write_patch_file(toplevel, source, out, cancel)
    }

    fn path_log(
        &self,
        toplevel: &Path,
        start: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
        sink: &mut dyn FnMut(PathCommit),
    ) -> Result<(), GitError> {
        self.stream_path_log(toplevel, start, paths, cancel, sink)
    }

    fn line_log(
        &self,
        toplevel: &Path,
        start: &str,
        path: &Path,
        range: LineRange,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(LineCommit),
    ) -> Result<(), GitError> {
        self.stream_line_log(toplevel, start, path, range, cancel, sink)
    }

    fn rename_source(
        &self,
        toplevel: &Path,
        commit: &str,
        parent: &str,
        path: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, GitError> {
        self.find_rename_source(toplevel, commit, parent, path, cancel)
    }

    fn restore_file_as(
        &self,
        toplevel: &Path,
        oid: &str,
        source: &Path,
        dest: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<(PathBuf, String)>, GitError> {
        self.restore_file_to(toplevel, oid, source, dest, cancel)
    }

    fn working_line_stats(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        cancel: &CancelToken,
    ) -> Result<Option<(u32, u32)>, GitError> {
        self.count_working_lines(toplevel, target, cancel)
    }

    fn working_numstat(
        &self,
        toplevel: &Path,
        base: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Vec<FileNumstat>, GitError> {
        self.read_working_numstat(toplevel, base, cancel)
    }

    fn shelf_numstat(
        &self,
        repo: &Path,
        oid: &str,
        untracked: bool,
        cancel: &CancelToken,
    ) -> Result<Vec<FileNumstat>, GitError> {
        self.read_shelf_numstat(repo, oid, untracked, cancel)
    }

    fn published_commit_by(
        &self,
        repo: &Path,
        remote: &str,
        email: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        self.find_published_commit(repo, remote, email, cancel)
    }

    fn stack_links(
        &self,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<crate::stack::StoredLink>, GitError> {
        self.stack_links_impl(repo, cancel)
    }

    fn stack_reflogs(
        &self,
        repo: &Path,
        common_dir: &Path,
        branches: &[String],
        renames: bool,
        cancel: &CancelToken,
    ) -> Result<crate::stack::StackReflogs, GitError> {
        self.stack_reflogs_impl(repo, common_dir, branches, renames, cancel)
    }

    fn stack_walk(
        &self,
        repo: &Path,
        tips: &[String],
        exclude: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<crate::stack::Walk, GitError> {
        self.stack_walk_impl(repo, tips, exclude, limit, cancel)
    }

    fn stack_merge_base(
        &self,
        repo: &Path,
        a: &str,
        b: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        self.stack_merge_base_impl(repo, a, b, cancel)
    }

    fn write_stack_links(
        &self,
        repo: &Path,
        edits: &[crate::stack::LinkEdit],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.write_stack_links_impl(repo, edits, cancel)
    }

    fn rewrote_upstream(
        &self,
        repo: &Path,
        branch: &str,
        upstream: &str,
        head: &str,
        cancel: &CancelToken,
    ) -> Result<bool, GitError> {
        CliBackend::rewrote_upstream(self, repo, branch, upstream, head, cancel)
    }

    fn restack_picks(
        &self,
        repo: &Path,
        tip: &str,
        old_base: Option<&str>,
        new_base: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        self.restack_picks_impl(repo, tip, old_base, new_base, cancel)
    }

    fn restack_replay(
        &self,
        repo: &Path,
        base: &str,
        picks: &[String],
        real: bool,
        cancel: &CancelToken,
    ) -> Result<crate::restack::Replay, GitError> {
        self.restack_replay_impl(repo, base, picks, real, cancel)
    }

    fn has_tracked_changes(&self, worktree: &Path, cancel: &CancelToken) -> Result<bool, GitError> {
        self.has_tracked_changes_impl(worktree, cancel)
    }

    fn restack_rebase(
        &self,
        worktree: &Path,
        new_base: &str,
        old_base: Option<&str>,
        branch: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.restack_rebase_impl(worktree, new_base, old_base, branch, cancel)
    }

    fn restack_switch(
        &self,
        worktree: &Path,
        branch: Option<&str>,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.restack_switch_impl(worktree, branch, oid, cancel)
    }

    fn grep(
        &self,
        toplevel: &Path,
        query: &crate::search::SearchQuery,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(crate::search::GrepRecord) -> bool,
    ) -> Result<(), GitError> {
        self.stream_grep(toplevel, query, cancel, sink)
    }

    fn files_with_word(
        &self,
        toplevel: &Path,
        version: &crate::code_intel::TreeVersion,
        word: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        CliBackend::files_with_word(self, toplevel, version, word, cancel)
    }

    fn list_search_paths(
        &self,
        toplevel: &Path,
        query: &crate::search::SearchQuery,
        cancel: &CancelToken,
    ) -> Result<Vec<String>, GitError> {
        CliBackend::list_search_paths(self, toplevel, query, cancel)
    }

    fn search_blobs(
        &self,
        toplevel: &Path,
        query: &crate::search::SearchQuery,
        cancel: &CancelToken,
        sink: &mut dyn FnMut(String, Vec<u8>) -> bool,
    ) -> Result<(), GitError> {
        self.stream_search_blobs(toplevel, query, cancel, sink)
    }

    fn blame_source(
        &self,
        toplevel: &Path,
        rev: Option<&str>,
        path: &Path,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<BlameSource, GitError> {
        self.read_blame_source(toplevel, rev, path, limit, cancel)
    }

    fn blame(
        &self,
        toplevel: &Path,
        rev: Option<&str>,
        path: &Path,
        options: BlameOptions,
        skip: &[String],
        cancel: &CancelToken,
        sink: &mut dyn FnMut(BlameBlock),
    ) -> Result<(), GitError> {
        self.stream_blame(toplevel, rev, path, options, skip, cancel, sink)
    }

    fn blame_ignore_revs(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<BTreeSet<String>, GitError> {
        self.read_blame_ignore_revs(toplevel, cancel)
    }

    fn last_change(
        &self,
        toplevel: &Path,
        rev: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        self.find_last_change(toplevel, rev, paths, cancel)
    }

    fn head_info(&self, repo: &Path, cancel: &CancelToken) -> Result<HeadInfo, GitError> {
        self.head_info_impl(repo, cancel)
    }

    fn undo_commit(
        &self,
        toplevel: &Path,
        oid: &str,
        mode: UndoMode,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        self.undo_commit_impl(toplevel, oid, mode, cancel)
    }

    fn undo_commit_run(
        &self,
        toplevel: &Path,
        last: &str,
        start: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.undo_commits_to(toplevel, last, start, UndoMode::KeepChanges, cancel)
    }

    fn snapshot_files(
        &self,
        toplevel: &Path,
        base: &str,
        paths: &[PathBuf],
        zero_len: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<IndexEntry>, GitError> {
        self.snapshot_files_impl(toplevel, base, paths, zero_len, cancel)
    }

    fn untracked_matching(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        patterns: &[String],
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.untracked_matching_impl(toplevel, paths, patterns, cancel)
    }

    fn untracked_by_patterns(
        &self,
        toplevel: &Path,
        patterns: &[String],
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.untracked_by_patterns_impl(toplevel, patterns, cancel)
    }

    fn ref_updated_at(
        &self,
        repo: &Path,
        reference: &str,
        cancel: &CancelToken,
    ) -> Result<Option<i64>, GitError> {
        let args = [
            "log",
            "-g",
            "-n1",
            "--date=unix",
            "--format=%gd",
            reference,
            "--",
        ];
        match self.read(repo, &args, cancel) {
            Ok(out) => Ok(parse_reflog_time(&out.stdout_text())),
            // No reflog for it.
            Err(err) if err.exit_code == Some(128) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn tracked_matching(
        &self,
        toplevel: &Path,
        patterns: &[String],
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.tracked_matching_impl(toplevel, patterns, cancel)
    }

    fn index_entries(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Vec<IndexEntry>, GitError> {
        self.index_entries_impl(toplevel, paths, cancel)
    }

    fn untrack(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.untrack_impl(toplevel, paths, cancel)
    }

    fn restore_index_entries(
        &self,
        toplevel: &Path,
        entries: &[IndexEntry],
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.restore_index_entries_impl(toplevel, entries, cancel)
    }
    fn ignored_entries(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.ignored_entries_impl(toplevel, cancel)
    }

    fn index_files(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<(Vec<Entry>, HashSet<String>), GitError> {
        self.index_files_impl(toplevel, cancel)
    }

    fn commit_files(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<Entry>, GitError> {
        self.commit_files_impl(repo, oid, cancel)
    }

    fn entry_at(
        &self,
        toplevel: &Path,
        rev: Option<&str>,
        path: &str,
        cancel: &CancelToken,
    ) -> Result<Option<(EntryKind, String)>, GitError> {
        self.entry_at_impl(toplevel, rev, path, cancel)
    }

    fn last_commit_with(
        &self,
        toplevel: &Path,
        rev: &str,
        path: &str,
        cancel: &CancelToken,
    ) -> Result<Option<FoundCommit>, GitError> {
        self.last_commit_with_impl(toplevel, rev, path, cancel)
    }

    fn tracked_ignored(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.tracked_ignored_impl(toplevel, cancel)
    }

    fn ignore_matches(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        tracked: bool,
        cancel: &CancelToken,
    ) -> Result<Vec<IgnoreMatch>, GitError> {
        self.ignore_matches_impl(toplevel, paths, tracked, cancel)
    }

    fn ignore_files(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.ignore_files_impl(toplevel, cancel)
    }

    fn global_excludes_file(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, GitError> {
        self.global_excludes_file_impl(toplevel, cancel)
    }

    fn attribute_files(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.attribute_files_impl(toplevel, cancel)
    }

    fn edits_hidden(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<PathBuf>, GitError> {
        self.edits_hidden_impl(toplevel, cancel)
    }

    fn set_edits_hidden(
        &self,
        toplevel: &Path,
        paths: &[PathBuf],
        hidden: bool,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.set_edits_hidden_impl(toplevel, paths, hidden, cancel)
    }
}

/// Where a clone to `location` runs, once nothing is in the way: its parent
/// (as its URL; made by the caller), and the folder's name there. A name,
/// not the whole path: Git Bash leaves some paths it hands to git (one with
/// an apostrophe) unconverted.
fn host_clone_folder(
    location: &Location,
    cancel: &CancelToken,
) -> Result<(PathBuf, PathBuf), GitError> {
    let error = |kind, message: String| GitError::new("clone", kind, message);
    let (state, target) = folder::probe(location, Some(cancel)).map_err(|err| match err {
        RemoteError::Cancelled { .. } => error(GitErrorKind::Cancelled, String::new()),
        other => error(GitErrorKind::SshConnect, other.to_string()),
    })?;
    let blocked = match state {
        FolderState::Missing | FolderState::Empty => None,
        FolderState::Taken => Some("That folder already exists and is not empty."),
        FolderState::NotAFolder => Some("Something that is not an empty folder is there."),
        FolderState::Denied => Some("That folder cannot be used."),
    };
    if let Some(message) = blocked {
        return Err(error(GitErrorKind::AlreadyExists, message.to_owned()));
    }
    let Some(parent) = target.parent() else {
        return Ok((target.to_path_buf(), PathBuf::from(".")));
    };
    let name = target.path.trim_end_matches('/').rsplit('/').next();
    let name = format!("./{}", name.unwrap_or_default());
    Ok((parent.to_path_buf(), PathBuf::from(name)))
}

/// The error of an operation a backend does not support.
fn unsupported(what: &str) -> GitError {
    GitError::new(
        what,
        GitErrorKind::Other,
        format!("{what} are not supported by this backend"),
    )
}

/// Paths for `git worktree` arguments, with forward slashes; the host's own
/// for a worktree on an SSH host.
fn worktree_arg(path: &Path) -> String {
    files::host_path(path).to_string_lossy().replace('\\', "/")
}

/// `git <args>` that aborts `operation`.
fn abort_args(operation: Operation) -> &'static [&'static str] {
    match operation {
        Operation::Merge => &["merge", "--abort"],
        Operation::CherryPick => &["cherry-pick", "--abort"],
        Operation::Revert => &["revert", "--abort"],
        Operation::Rebase { .. } => &["rebase", "--abort"],
        Operation::ApplyMailbox => &["am", "--abort"],
        Operation::Bisect => &["bisect", "reset"],
    }
}

/// Runs a path-taking write. `paths` go through stdin (no length limit) and
/// are literal (no pathspec magic); `None` means the whole worktree.
fn run_with_paths(
    cmd: GitCommand,
    paths: Option<&[PathBuf]>,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let cmd = cmd.env("GIT_LITERAL_PATHSPECS", "1").cancel_token(cancel);
    let cmd = match paths {
        Some([]) => return Ok(()),
        Some(paths) => cmd.args(PATHSPEC_STDIN).stdin(pathspec_input(paths)),
        None => cmd,
    };
    cmd.run().map(drop)
}

/// The error of a shelf that is no longer in the stash list.
fn stale_shelf(oid: &str) -> GitError {
    GitError::new(
        "stash",
        GitErrorKind::Stale,
        format!(
            "the shelf {} is no longer in the stash list",
            oid.get(..crate::graph::SHORT_HASH_LEN).unwrap_or(oid)
        ),
    )
}

impl CliBackend {
    /// The `candidates` (hex prefixes) that name exactly one commit, each
    /// with its full hash: one `cat-file --batch-check`, none without
    /// candidates.
    fn resolve_commits(
        &self,
        repo: &Path,
        candidates: &[String],
        cancel: &CancelToken,
    ) -> Result<std::collections::HashMap<String, String>, GitError> {
        let mut found = std::collections::HashMap::new();
        if candidates.is_empty() {
            return Ok(found);
        }
        let mut input = String::new();
        for candidate in candidates {
            input.push_str(candidate);
            input.push('\n');
        }
        let out = self
            .runner
            .read(repo)
            .args(["cat-file", "--batch-check=%(objectname) %(objecttype)"])
            .stdin(input.into_bytes())
            .cancel_token(cancel)
            .run()?;
        // One line per input line, in order: `<oid> <type>`, or
        // `<input> missing` / `<input> ambiguous`.
        for (candidate, line) in candidates.iter().zip(out.stdout_text().lines()) {
            if let Some((oid, "commit")) = line.split_once(' ') {
                found.insert(candidate.clone(), oid.to_owned());
            }
        }
        Ok(found)
    }

    fn drop_shelf_unlocked(
        &self,
        repo: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let index = self.stash_index(repo, oid, cancel)?;
        let selector = format!("stash@{{{index}}}");
        self.runner
            .write(repo)
            .args(["stash", "drop", "-q", &selector])
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    fn store_shelf_unlocked(
        &self,
        repo: &Path,
        oid: &str,
        message: &str,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        self.runner
            .write(repo)
            .args(["stash", "store", "-q", "-m", message, oid])
            .cancel_token(cancel)
            .run()
            .map(drop)
    }

    /// `n` in `stash@{n}` of the stash whose commit is `oid` (indices shift
    /// as stashes are pushed and dropped, from any worktree).
    fn stash_index(&self, repo: &Path, oid: &str, cancel: &CancelToken) -> Result<usize, GitError> {
        self.stashes(repo, cancel)?
            .iter()
            .find(|e| e.oid == oid)
            .map(|e| e.index)
            .ok_or_else(|| stale_shelf(oid))
    }

    /// The steps of [`GitBackend::commit_selection`] that use the temporary
    /// index at `index`.
    fn commit_with_index(
        &self,
        toplevel: &Path,
        index: &Path,
        write: &IndexWrite,
        message: &str,
        options: CommitOptions,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        if let Some((head, branch)) = &write.expected_head {
            self.check_amend_head(toplevel, head, cancel)?;
            if self.status(toplevel, cancel)?.head != *branch {
                return Err(GitError::new(
                    "amend",
                    GitErrorKind::Stale,
                    "The last commit changed. Start amend again.",
                ));
            }
        }
        let base = match &write.base {
            Some(base) => base.as_str(),
            None if self.resolve(toplevel, "HEAD", cancel)?.is_some() => "HEAD",
            None => "--empty",
        };
        self.write_selection_index(toplevel, index, base, write, cancel)?;
        if let Some((head, branch)) = &write.expected_head {
            self.check_amend_head(toplevel, head, cancel)?;
            if self.status(toplevel, cancel)?.head != *branch {
                return Err(GitError::new(
                    "amend",
                    GitErrorKind::Stale,
                    "The last commit changed. Start amend again.",
                ));
            }
        }
        let mut commit = self
            .runner
            .write(toplevel)
            .env("GIT_INDEX_FILE", crate::files::host_path(index))
            .cancel_token(cancel);
        if options.unsigned {
            commit = commit.args(UNSIGNED);
        }
        commit = commit.args(["commit", "-F", "-"]);
        if options.amend {
            commit = commit.arg("--amend");
        }
        if options.empty || (options.amend && write.base.is_some()) {
            commit = commit.arg("--allow-empty");
        }
        if options.sign_off {
            commit = commit.arg("--signoff");
        }
        if options.skip_hooks {
            commit = commit.arg("--no-verify");
        }
        commit.stdin(message.as_bytes().to_vec()).run().map(drop)
    }

    /// `error` with kind [`GitErrorKind::HookRejected`] when a hook most
    /// likely refused the commit: git exited with 1 without saying why in
    /// its own words (hooks print their own output, git adds nothing), and
    /// a pre-commit or commit-msg hook is installed where `core.hooksPath`
    /// (or the git dir) puts them.
    fn hook_rejection(
        &self,
        toplevel: &Path,
        mut error: GitError,
        options: CommitOptions,
    ) -> GitError {
        if options.skip_hooks
            || error.kind != GitErrorKind::Other
            || error.exit_code != Some(1)
            || git_explains_commit_failure(&error.stderr)
        {
            return error;
        }
        let names: Vec<String> = COMMIT_HOOKS.iter().map(|h| format!("hooks/{h}")).collect();
        let mut args = vec!["rev-parse", "--path-format=absolute"];
        for name in &names {
            args.extend(["--git-path", name.as_str()]);
        }
        let Ok(output) = self.read(toplevel, &args, &CancelToken::new()) else {
            return error;
        };
        if output.stdout_text().lines().any(|line| {
            hook_runs(&crate::ssh::on_host_of(
                toplevel,
                PathBuf::from(line.trim()),
            ))
        }) {
            error.kind = GitErrorKind::HookRejected;
        }
        error
    }

    fn write_selection_index(
        &self,
        toplevel: &Path,
        index: &Path,
        base: &str,
        write: &IndexWrite,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let git = || {
            self.runner
                .write(toplevel)
                .env("GIT_INDEX_FILE", crate::files::host_path(index))
                .cancel_token(cancel)
        };
        git().args(["read-tree", base]).run()?;
        run_with_paths(git().args(["add", "-A"]), Some(&write.whole), cancel)?;
        if !write.staged.is_empty() {
            let mut input = Vec::new();
            for entry in &write.staged {
                let path = entry.path.to_string_lossy().replace('\\', "/");
                input.extend_from_slice(format!("{} {}\t{path}", entry.mode, entry.oid).as_bytes());
                input.push(0);
            }
            git()
                .args(["update-index", "-z", "--index-info"])
                .stdin(input)
                .run()?;
        }
        for patch in &write.patches {
            git()
                .args(["apply", "--cached", "--recount", "--whitespace=nowarn", "-"])
                .stdin(patch.clone())
                .run()?;
        }
        Ok(())
    }

    /// Id of the empty tree in this repository's hash format (not written).
    fn empty_tree(&self, repo: &Path, cancel: &CancelToken) -> Result<String, GitError> {
        let out = self
            .runner
            .read(repo)
            .args(["hash-object", "-t", "tree", "--stdin"])
            .stdin(Vec::new())
            .cancel_token(cancel)
            .run()?;
        Ok(out.stdout_text().trim().to_owned())
    }

    /// Commit id of the newest stash, if any.
    fn stash_top(&self, toplevel: &Path, cancel: &CancelToken) -> Result<Option<String>, GitError> {
        let verify = ["rev-parse", "-q", "--verify", "refs/stash"];
        match self.read(toplevel, &verify, cancel) {
            Ok(out) => Ok(Some(out.stdout_text().trim().to_owned())),
            // Exit code 1: there is no stash.
            Err(err) if err.exit_code == Some(1) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// The diff of a conflicted file's side against the merge base, or the
    /// whole side as added when there is no base.
    fn conflict_side_diff(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        limit: Option<usize>,
        cancel: &CancelToken,
    ) -> Result<FileDiff, GitError> {
        let (base, side) = crate::diff::side_specs(target);
        let side = side.unwrap_or_default();
        let has_base = self
            .runner
            .read(toplevel)
            .args(["rev-parse", "--verify", "--quiet", &base])
            .cancel_token(cancel)
            .run()
            .is_ok();
        if !has_base {
            let limit = limit.unwrap_or(usize::MAX);
            return Ok(match self.blob(toplevel, &side, limit, cancel)? {
                Some(content) => untracked_diff(&content),
                None => FileDiff::too_large(limit.saturating_add(1)),
            });
        }
        let stream = self
            .runner
            .read(toplevel)
            .args(DIFF_ARGS)
            .args(self.algorithm(toplevel, cancel).arg())
            .args([&base, &side])
            .stream()?;
        let command = stream.command().to_owned();
        let output = match read_limited(stream, limit.unwrap_or(usize::MAX), cancel)? {
            Limited::Read(output) => output,
            Limited::TooLarge(bytes) => return Ok(FileDiff::too_large(bytes)),
            Limited::Cancelled => return Ok(FileDiff::default()),
        };
        let mut diff = parse_diff(&output).map_err(|e| unexpected(&[command.as_str()], e))?;
        if let DiffContent::Binary { .. } = diff.content {
            diff.content = self.binary_sizes(toplevel, target, cancel);
        }
        Ok(diff)
    }

    /// Old and new sizes of a binary file, from the object database and the
    /// working tree. A side that does not exist stays `None`.
    fn binary_sizes(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        cancel: &CancelToken,
    ) -> DiffContent {
        let (old_spec, new_spec) = crate::diff::side_specs(target);
        let mut input = format!("{old_spec}\n");
        if let Some(spec) = &new_spec {
            input.push_str(spec);
            input.push('\n');
        }
        let sizes: Vec<Option<u64>> = self
            .runner
            .read(toplevel)
            .args(["cat-file", "--batch-check=%(objectsize)"])
            .stdin(input)
            .cancel_token(cancel)
            .run()
            .map(|out| {
                out.stdout_text()
                    .lines()
                    .map(|line| line.trim().parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        let old_size = sizes.first().copied().flatten();
        let new_size = match new_spec {
            Some(_) => sizes.get(1).copied().flatten(),
            None => files::metadata(toplevel.join(&target.path))
                .ok()
                .map(|m| m.len),
        };
        DiffContent::Binary { old_size, new_size }
    }
}

/// The diff of an untracked file, read from disk.
/// What [`read_limited`] read.
enum Limited {
    Read(Vec<u8>),
    /// Stopped past the limit, after this many bytes.
    TooLarge(usize),
    Cancelled,
}

/// Reads `stream` to the end, or stops once it passes `limit` bytes or is
/// cancelled (git is stopped; the log records it as cancelled).
fn read_limited(
    mut stream: GitStream,
    limit: usize,
    cancel: &CancelToken,
) -> Result<Limited, GitError> {
    let mut output = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        if cancel.is_cancelled() {
            stream.kill();
            return stream.finish().map(|()| Limited::Cancelled);
        }
        let n = stream
            .read(&mut chunk)
            .map_err(|err| GitError::new(stream.command(), GitErrorKind::Io, err.to_string()))?;
        if n == 0 {
            break;
        }
        output.extend_from_slice(&chunk[..n]);
        if output.len() > limit {
            return Ok(Limited::TooLarge(output.len()));
        }
    }
    stream.finish()?;
    Ok(Limited::Read(output))
}

/// The one object `cat-file --batch` prints on `stream`: its
/// `<oid> <type> <size>` line, then its bytes. Stops git without reading
/// them for anything but a blob of at most `limit` bytes.
fn read_batch_blob(
    mut stream: GitStream,
    limit: usize,
    cancel: &CancelToken,
) -> Result<BlobAt, GitError> {
    let cancelled = |stream: &mut GitStream| {
        stream.kill();
        let command = stream.command().to_owned();
        Err(GitError::new(command, GitErrorKind::Cancelled, "cancelled"))
    };
    let mut output: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    let mut header: Option<(usize, String, u64)> = None;
    loop {
        if cancel.is_cancelled() {
            return cancelled(&mut stream);
        }
        let n = stream
            .read(&mut chunk)
            .map_err(|err| GitError::new(stream.command(), GitErrorKind::Io, err.to_string()))?;
        output.extend_from_slice(&chunk[..n]);
        if header.is_none() {
            if let Some(end) = output.iter().position(|&b| b == b'\n') {
                let line = String::from_utf8_lossy(&output[..end]).into_owned();
                let mut fields = line.split(' ');
                let (oid, kind, size) = (fields.next(), fields.next(), fields.next());
                // `<spec> missing` (or `ambiguous`), or a tree, commit or tag.
                let (Some(oid), Some(kind), Some(size)) = (oid, kind, size) else {
                    stream.finish()?;
                    return Ok(BlobAt::Missing);
                };
                if kind != "blob" {
                    stream.kill();
                    return Ok(BlobAt::Missing);
                }
                let Ok(size) = size.trim().parse::<u64>() else {
                    let command = stream.command().to_owned();
                    return Err(GitError::new(command, GitErrorKind::UnexpectedOutput, line));
                };
                if usize::try_from(size).map_or(true, |s| s > limit) {
                    stream.kill();
                    return Ok(BlobAt::TooLarge {
                        oid: oid.to_owned(),
                        size,
                    });
                }
                output.reserve(usize::try_from(size).unwrap_or(0) + 1);
                header = Some((end + 1, oid.to_owned(), size));
            } else if n == 0 {
                stream.finish()?;
                return Ok(BlobAt::Missing);
            }
        }
        if let Some((start, oid, size)) = &header {
            let end = start + usize::try_from(*size).unwrap_or(usize::MAX);
            if output.len() >= end {
                let oid = oid.clone();
                output.truncate(end);
                output.drain(..*start);
                stream.finish()?;
                return Ok(BlobAt::Read { oid, bytes: output });
            }
            if n == 0 {
                let command = stream.command().to_owned();
                stream.finish()?;
                return Err(GitError::new(
                    command,
                    GitErrorKind::UnexpectedOutput,
                    "cat-file output cut short",
                ));
            }
        }
    }
}

/// The first `bytes` bytes of `stream`, then git is stopped; `None` when
/// cancelled.
fn read_head(
    mut stream: GitStream,
    bytes: usize,
    cancel: &CancelToken,
) -> Result<Option<Vec<u8>>, GitError> {
    let mut output = Vec::with_capacity(bytes);
    let mut chunk = vec![0u8; bytes.clamp(1, 64 * 1024)];
    while output.len() < bytes {
        if cancel.is_cancelled() {
            stream.kill();
            return stream.finish().map(|()| None);
        }
        let n = stream
            .read(&mut chunk)
            .map_err(|err| GitError::new(stream.command(), GitErrorKind::Io, err.to_string()))?;
        if n == 0 {
            stream.finish()?;
            return Ok(Some(output));
        }
        output.extend_from_slice(&chunk[..n]);
    }
    output.truncate(bytes);
    stream.kill();
    Ok(Some(output))
}

fn read_untracked(path: &Path, limit: Option<usize>) -> Result<FileDiff, GitError> {
    let io_error = |err: std::io::Error| GitError::file(format!("read {}", path.display()), &err);
    let size = files::metadata(path).map_err(io_error)?.len;
    if limit.is_some_and(|limit| size > limit as u64) {
        let mut diff = FileDiff::too_large(usize::try_from(size).unwrap_or(usize::MAX));
        diff.header.new_file = true;
        return Ok(diff);
    }
    Ok(untracked_diff(&files::read(path).map_err(io_error)?))
}

/// The tail of each HEAD reflog read for [`checkouts`]: enough for the last
/// few hundred checkouts without reading years of history.
const REFLOG_TAIL: u64 = 256 * 1024;

/// When each branch was last checked out, from the HEAD reflogs of the main
/// worktree and every linked one (`<common>/worktrees/*/logs/HEAD`). These are
/// plain files read directly, like the operation markers; missing or unreadable
/// ones (a bare repository, reflogs turned off) are skipped.
fn checkouts(common_dir: &Path) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    let mut logs = vec![common_dir.join("logs").join("HEAD")];
    if let Ok(entries) = files::read_dir(common_dir.join("worktrees")) {
        logs.extend(entries.into_iter().map(|e| {
            common_dir
                .join("worktrees")
                .join(e.name)
                .join("logs")
                .join("HEAD")
        }));
    }
    for log in logs {
        if let Some(tail) = read_tail(&log, REFLOG_TAIL) {
            parse_checkouts(&tail, &mut out);
        }
    }
    out
}

fn read_tail(path: &Path, max: u64) -> Option<Vec<u8>> {
    files::read_tail(path, max).ok()
}

/// For each of `tips`, how many commits of `rev-list --parents` output
/// (`<commit> <parent>…` lines: the commits left out of some set) it
/// reaches through commits of that output.
fn count_unpushed(rev_list: &str, tips: &[String]) -> Vec<u32> {
    let parents: std::collections::HashMap<&str, Vec<&str>> = rev_list
        .lines()
        .filter_map(|line| {
            let mut oids = line.split_whitespace();
            Some((oids.next()?, oids.collect()))
        })
        .collect();
    tips.iter()
        .map(|tip| {
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut stack: Vec<&str> = vec![tip.as_str()];
            while let Some(oid) = stack.pop() {
                if let Some((key, up)) = parents.get_key_value(oid) {
                    if seen.insert(key) {
                        stack.extend(up.iter().copied());
                    }
                }
            }
            u32::try_from(seen.len()).unwrap_or(u32::MAX)
        })
        .collect()
}

#[cfg(test)]
mod never_pushed_tests {
    use super::count_unpushed;

    #[test]
    fn counts_each_tips_commits_through_shared_and_merged_history() {
        // m merges b and c, which share a; d is alone; a's parent p is pushed
        // (not in the output).
        let out = "m b c\nb a\nc a\na p\nd\n";
        let tips = ["m", "b", "d", "p", "x"].map(String::from);
        assert_eq!(count_unpushed(out, &tips), [4, 2, 1, 0, 0]);
    }
}
