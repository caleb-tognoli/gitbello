//! Background jobs (ARCHITECTURE §3.4).
//!
//! - A small pool of worker threads runs jobs; results go out as [`Event`]s on
//!   one channel that the UI drains without blocking.
//! - Writes to the same repository run one at a time, in submission order.
//! - A read waits while a write to the same repository is running or queued
//!   ahead of it, so it never races a write. Reads otherwise run concurrently.
//! - After a successful job, the refreshes it declared are queued (writes
//!   declare them; so do reads that change only remote-tracking refs, such
//!   as fetch, which run as reads so they never hold up commits).
//! - Refresh requests coalesce: a refresh that is already queued (not yet
//!   started) for the same repository and kind is reused.
//! - Jobs have a [`JobPriority`]: the most urgent runnable job starts first
//!   (in submission order within a priority). Writes and the reads of the
//!   worktree on screen ([`JobScheduler::set_shown`]) go before the other
//!   worktrees' reads. This is decided when a worker is free, so showing
//!   another worktree reorders what is queued.
//! - Background jobs never take the last free worker, and neither do the
//!   other worktrees' reads while one is on screen: what the user looks at
//!   never waits for all of them.
//! - A superseding job replaces the queued and running jobs of the same
//!   repository and label (a newer diff, scan or preview makes them moot).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::action_log::{ActionLog, NewRun, Object};
use crate::activity::{RepoEvents, RepoLeft};
use crate::askpass::{PromptBroker, ScopeInfo, ScopeMode};
use crate::avatars::AvatarAnswer;
use crate::backend::{GitBackend, ShelfChange};
use crate::diff::image::ImageSides;
use crate::diff::FileDiff;
use crate::git::{CancelToken, GitError, GitErrorKind, Progress};
use crate::library::{HomeWorktree, LocationCheck, MissingRepo, RepoSummary};
use crate::merge::{
    ConflictFile, HeadInfo, MergePreview, OperationDetails, RebaseCheck, RebaseUndo,
};
use crate::oplog::OpLog;
use crate::repo::{
    CommitDetails, Ref, Remote, RepoPaths, RepoStatus, ShelfFile, StashEntry, Worktree,
};
use crate::scan::ScanHit;
use crate::sidebar::Badge;
use crate::worktrees::FinishedWorktree;

pub type JobId = u64;

/// The priority and superseding of read jobs by label, for reads that do not
/// set them (see [`JobScheduler::set_policy`]).
pub type JobPolicy = fn(&str) -> Option<(JobPriority, bool)>;

/// Which jobs may ask the user for a sign-in or passphrase, by label (see
/// [`JobScheduler::set_prompts`]).
pub type PromptPolicy = fn(&str) -> ScopeMode;

/// Whether a job, by label and access, is something the user did (see
/// [`JobScheduler::set_actions`]).
pub type ActionPolicy = fn(&str, JobAccess) -> bool;

/// What a refresh job reads. Combine with [`RefreshSet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefreshKind {
    Status,
    Refs,
    Worktrees,
    Operation,
    Stashes,
    /// The badges of the worktrees that are not open. Asking for it reads
    /// nothing by itself: the runtime reads those due, once per repository.
    WorktreeBadges,
}

impl RefreshKind {
    pub const ALL: [RefreshKind; 6] = [
        Self::Status,
        Self::Refs,
        Self::Worktrees,
        Self::Operation,
        Self::Stashes,
        Self::WorktreeBadges,
    ];

    fn bit(self) -> u8 {
        1 << (self as u8)
    }

    /// The kind whose refresh jobs carry `label`.
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.label() == label)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Status => "refresh status",
            Self::Refs => "refresh refs",
            Self::Worktrees => "refresh worktrees",
            Self::Operation => "refresh operation",
            Self::Stashes => "refresh stashes",
            Self::WorktreeBadges => "refresh worktree badges",
        }
    }

    /// Status is what the user waits for after an edit, and refs come with
    /// the history's rows (their chips); badges of other worktrees can wait.
    pub fn priority(self) -> JobPriority {
        match self {
            Self::Status | Self::Refs => JobPriority::Interactive,
            Self::Worktrees | Self::Operation | Self::Stashes => JobPriority::Normal,
            Self::WorktreeBadges => JobPriority::Background,
        }
    }
}

/// A set of [`RefreshKind`]s.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RefreshSet(u8);

impl RefreshSet {
    pub const EMPTY: Self = Self(0);

    pub fn all() -> Self {
        RefreshKind::ALL.iter().copied().collect()
    }

    /// The cheap refresh to run for the active tab when the window regains
    /// focus, as a fallback for missed file events (ARCHITECTURE §3.6).
    pub fn on_focus() -> Self {
        [
            RefreshKind::Status,
            RefreshKind::Refs,
            RefreshKind::Operation,
        ]
        .into_iter()
        .collect()
    }

    pub fn with(self, kind: RefreshKind) -> Self {
        Self(self.0 | kind.bit())
    }

    pub fn without(self, kind: RefreshKind) -> Self {
        Self(self.0 & !kind.bit())
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn contains(self, kind: RefreshKind) -> bool {
        self.0 & kind.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = RefreshKind> {
        RefreshKind::ALL
            .into_iter()
            .filter(move |k| self.contains(*k))
    }
}

impl FromIterator<RefreshKind> for RefreshSet {
    fn from_iter<I: IntoIterator<Item = RefreshKind>>(iter: I) -> Self {
        iter.into_iter().fold(Self::EMPTY, Self::with)
    }
}

impl fmt::Debug for RefreshSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

/// Result payload of a finished job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutput {
    Status(RepoStatus),
    /// Refs and the configured remote names.
    Refs(Vec<Ref>, Vec<Remote>),
    Worktrees(Vec<Worktree>),
    /// The operation in progress, with what the banner shows.
    Operation(Option<OperationDetails>),
    Stashes(Vec<StashEntry>),
    /// A diff load; `generation` tells a stale result from the current one.
    Diff {
        generation: u64,
        diff: Box<FileDiff>,
        /// The staged diff loaded alongside (see `Selection::resolve_as_staged`).
        staged: Option<Box<FileDiff>>,
        /// The preview of a Markdown file.
        markdown: Option<std::sync::Arc<crate::diff::markdown::MarkdownDiff>>,
        /// How the diff's text is coloured.
        syntax: crate::highlight::Syntax,
        /// The commit group view `diff` shows of the file, when it shows
        /// part of its changes ([`crate::commit_groups::LoadedView`]).
        view: Option<std::sync::Arc<crate::commit_groups::LoadedView>>,
        /// A hash of all of the above, worked out in the job for an SSH
        /// host's diffs only: a poll reload that matches the diff shown
        /// changes nothing (`DiffState::same_as_shown`).
        fingerprint: Option<u64>,
    },
    /// Both sides of an image diff, for diff `generation` of `slot`: read
    /// before the diff when `early` (see
    /// [`crate::diff::image::read_sides_early`]), else from it.
    ImageSides {
        slot: crate::runtime::DiffSlot,
        generation: u64,
        early: bool,
        sides: Option<Box<ImageSides>>,
    },
    /// The pictures of a Markdown preview (see
    /// [`crate::diff::markdown::read_images`]), for diff `generation` of `slot`.
    MarkdownImages {
        slot: crate::runtime::DiffSlot,
        generation: u64,
        refs: Vec<crate::diff::markdown::ImageRef>,
        images: std::sync::Arc<[Option<crate::diff::markdown::MarkdownImage>]>,
    },
    /// The old side of a diff (blob `oid`); `None` when it was too large.
    OldFile {
        oid: String,
        text: Option<Vec<u8>>,
    },
    /// The line states of a diff's sides or of the conflicted file.
    LineStates(Box<crate::runtime::StatesOutput>),
    /// A Changes file read as plain text instead of diffed by git.
    PlainDiff {
        generation: u64,
        file: Box<crate::files_view::open_file::OpenFile>,
    },
    /// A file read for editing (see [`crate::runtime::DRAFT_JOB_LABEL`]).
    Draft(Box<crate::runtime::DraftOutput>),
    /// Edited files looked at on disk (see
    /// [`crate::runtime::DRAFT_CHECK_JOB_LABEL`]).
    DraftsChecked(Vec<crate::runtime::CheckedDraft>),
    /// What the index has of edited files (see
    /// [`crate::runtime::DRAFT_ROWS_JOB_LABEL`]).
    DraftsIndexed(crate::runtime::IndexedDrafts),
    /// An edited file saved, or a save taken back.
    Saved(Vec<crate::runtime::SaveOutcome>),
    /// Search's matches replaced in files.
    SearchReplaced(Box<crate::search_files::ReplaceOutcome>),
    /// A replace in files taken back.
    SearchReplaceUndone(Box<crate::search_files::UndoReplaceOutcome>),
    /// The HEAD commit's message.
    HeadMessage(String),
    /// The commit message template, cleaned (`None`: none).
    CommitTemplate(Option<String>),
    /// HEAD's newest commits: `(hash, subject, author)`.
    RecentCommits(Vec<(String, String, String)>),
    /// The commit a revision names, `None` for none.
    Revision(Option<crate::backend::FoundCommit>),
    /// Where a file can be opened from.
    Located(crate::runtime::LocatedFile),
    Amend(Box<crate::backend::AmendSnapshot>),
    AmendChanges {
        generation: u64,
        status: RepoStatus,
    },
    /// One commit's details.
    Commit(Box<CommitDetails>),
    /// A chunk of History's All files Find count.
    StreamFind(Box<crate::runtime::StreamFindOutput>),
    /// The Changes stream's line counts and new files' sizes.
    StreamStats(Box<crate::runtime::StreamStatsOutput>),
    /// The line counts of a file list's page.
    PageCounts(crate::runtime::PageCountsOutput),
    /// A comparison (`Runtime::open_compare`); `generation` as for diffs.
    Compare {
        generation: u64,
        comparison: Box<crate::compare::Comparison>,
        /// The commit's details when one commit is compared with its parent
        /// (the comparison narrowed to it).
        details: Option<Box<crate::repo::CommitDetails>>,
    },
    /// What Clean up offers (`Runtime::load_cleanup`), one folder's bytes,
    /// what a clean up did and its undo.
    Cleanup(Vec<crate::runtime::CleanupRow>),
    FolderSize(u64),
    CleanedUp(Box<crate::runtime::CleanedUp>),
    CleanupUndone(Box<crate::runtime::CleanupUndo>),
    /// What landing a worktree did (`Runtime::land`), and its undo.
    Landed(Box<crate::runtime::Landed>),
    LandUndone(Box<crate::runtime::LandUndo>),
    /// The linked worktrees whose work is finished.
    Finished(Vec<FinishedWorktree>),
    /// A discard finished; its backup can undo it.
    Discarded(Box<crate::runtime::DiscardBackup>),
    /// What undoing a discard put back and left.
    DiscardUndone(Box<crate::runtime::DiscardUndone>),
    /// A patch was read and checked (`Runtime::load_patch_check`).
    PatchCheck(Box<crate::runtime::PatchCheckOutput>),
    /// A patch was applied to the working copy; its backup undoes it.
    PatchApplied(Box<crate::runtime::DiscardBackup>),
    /// Lines were shelved: the picks of the files they left.
    ShelvedLines(Vec<(PathBuf, crate::changes::FilePick)>),
    /// The modified files whose only unstaged changes are line endings or
    /// the final newline.
    EndingsOnly(Vec<PathBuf>),
    /// The times of an SSH worktree's changed files, when they can tell a
    /// later change.
    HostStamp(Option<crate::files::HostStamp>),
    /// Split files' diffs against HEAD for the commit groups, each with the
    /// stamp its file had, and whole files' line counts
    /// (`crate::commit_groups`).
    GroupDiffs(Box<crate::commit_groups::GroupReads>),
    /// A run of commit groups: what landed and where it stopped.
    CommitRun(Box<crate::commit_groups::RunOutcome>),
    /// The files the repository's attributes mark `linguist-generated`.
    Generated(crate::folded::Generated),
    /// Lines the uncommitted changes add to and remove from `path` (a file
    /// history's Uncommitted changes row); `None` when they are not counted.
    WorkingStats {
        path: PathBuf,
        stats: Option<(u32, u32)>,
    },
    /// The versions of `path` that File history's filter `query` names
    /// (a tag, `HEAD~3`, branch names containing it).
    FileVersionsNamed {
        path: PathBuf,
        query: String,
        oids: Vec<String>,
    },
    /// The version of a file a blamed line came from (`Runtime::blame_before`).
    BlamedVersion(Option<String>),
    /// The commits that changed some lines (`Runtime::open_line_history`).
    LineHistory(Box<crate::line_log::LineHistory>),
    Definitions(Box<crate::code_intel::Lookup>),
    /// The files of shelf `oid`.
    ShelfFiles(String, Vec<ShelfFile>),
    /// Shelf `oid` was dropped; storing it again with `subject` undoes it.
    ShelfDropped {
        oid: String,
        subject: String,
    },
    ShelfChanged {
        change: ShelfChange,
        remember: bool,
    },
    ShelfUndone(ShelfChange),
    /// A shelf moved to another branch (`Runtime::move_shelf`), and the
    /// move undone.
    ShelfMoved(Box<crate::runtime::MovedShelf>),
    ShelfMoveUndone(Box<crate::runtime::MovedShelf>),
    /// A branch renamed in gitbello (its shelves follow), and the rename
    /// undone (`Runtime::undo_rename_branch`).
    BranchRenamed(Box<crate::runtime::BranchRename>),
    BranchRenameUndone(Box<crate::runtime::BranchRename>),
    /// What merging a branch would do (see `Runtime::load_merge_preview`).
    MergePreview(Box<MergePreview>),
    /// What rebasing onto a branch would do (`Runtime::load_rebase_check`).
    RebaseCheck(Box<RebaseCheck>),
    /// What cherry-picking commits would do (`Runtime::load_pick_check`).
    PickCheck(Box<crate::merge::PickCheck>),
    /// What resetting HEAD to a commit would do (`Runtime::load_reset_check`).
    ResetCheck(Box<crate::reset::ResetCheck>),
    /// What moving or squashing commits would do (`Runtime::load_arrange_check`).
    ArrangeCheck(Box<crate::history_edit::ArrangeCheck>),
    /// Where the changes of a source would go (`Runtime::load_absorb_check`).
    AbsorbCheck(Box<(crate::absorb::AbsorbSource, crate::absorb::Absorption)>),
    /// The later commits folding changes into a commit would conflict with
    /// (`Runtime::load_fold_in_check`): `(target oid, HEAD, conflicting oids)`.
    FoldInCheck(Box<(String, String, Vec<String>)>),
    /// A fetch finished; `tags` are those `remote` has (with their
    /// commits), `None` when they could not be read.
    Fetched {
        remote: Option<String>,
        tags: Option<HashMap<String, String>>,
    },
    /// Remote `old` is now called `new`.
    RemoteRenamed {
        old: String,
        new: String,
    },
    /// Whether the connection is metered, asked before an auto-fetch.
    Metered(crate::metered::Metered),
    /// Tags `names` were pushed to `remote`.
    TagPushed {
        remote: String,
        names: Vec<String>,
    },
    /// Tag `name` was deleted on `remote`.
    TagDeleted {
        remote: String,
        name: String,
    },
    /// The commits no remote-tracking branch of `remote` has (see
    /// `GitBackend::local_only_commits`); `seq` tells a stale list from the
    /// newest.
    LocalOnly {
        seq: u64,
        remote: String,
        oids: Vec<String>,
    },
    /// The remote's tags as an earlier run saved them, `None` when none
    /// are saved.
    SavedRemoteTags(Option<Box<crate::web_links::SavedRemoteTags>>),
    /// When the repository's remotes were last fetched, by URL.
    FetchTimes(Box<std::collections::BTreeMap<String, i64>>),
    /// A rebase finished cleanly; what undoing it needs.
    Rebased(Box<RebaseUndo>),
    /// What deleting a branch would do (`Runtime::load_branch_delete_info`).
    BranchDeleteInfo(Box<crate::runtime::BranchDeleteInfo>),
    WorktreeDeleteInfo(Box<crate::runtime::WorktreeDeleteInfo>),
    /// A new worktree was created (`Runtime::create_worktree`).
    WorktreeCreated(Box<crate::runtime::CreatedWorktree>),
    /// Where a moved or located worktree is now.
    WorktreeMoved(crate::runtime::MovedWorktree),
    WorktreeSetupDone(Box<crate::worktree_setup::SetupOutcome>),
    /// The create of the worktree at this path was undone.
    WorktreeUndone(PathBuf),
    /// A branch delete finished; what it removed, for undo.
    BranchDeleted(Box<crate::runtime::DeletedBranch>),
    /// The delete was undone.
    BranchRestored(Box<crate::runtime::DeletedBranch>),
    /// Branches were fast-forwarded (`Runtime::fast_forward_branches`).
    FastForwarded(Box<crate::runtime::FastForwardResult>),
    /// The fast-forward of this job was undone.
    FastForwardUndone(JobId),
    /// Every stack (`Runtime::load_stacks`).
    Stacks(Box<crate::stack::Stacks>),
    /// The squash check's answers by commit (true: merged by content).
    StacksMerged(Box<std::collections::HashMap<String, bool>>),
    /// What Push stack would do (`Runtime::load_stack_push_plan`).
    StackPushPlan(Box<crate::stack::StackPushPlan>),
    /// What Push stack did (`Runtime::push_stack`).
    StackPushed(Box<crate::stack::StackPushResult>),
    /// What [`crate::runtime::Runtime::push_branches`] pushed and skipped.
    BranchesPushed(Box<crate::stack::StackPushResult>),
    /// What Restack would do (`Runtime::load_restack_check`).
    RestackCheck(Box<crate::restack::RestackCheck>),
    /// What a Restack did, or a carry-on after its rebase
    /// (`Runtime::restack`).
    Restacked(Box<crate::restack::Restacked>),
    /// The Restack of this job was undone.
    RestackUndone(JobId),
    /// The paused Restack of the repository, if any.
    RestackPaused(Option<Box<crate::restack::RestackPaused>>),
    /// What an ignore rule would do (see `Runtime::load_ignore_preview`).
    IgnorePreview(Box<crate::ignore::IgnorePreview>),
    /// The rules viewer's model (`Runtime::load_ignore_rules`).
    IgnoreRules(Box<crate::ignore::IgnoreRules>),
    /// The ignore files with their contents (`None` when missing), the first
    /// step of `Runtime::load_ignore_rules`.
    IgnoreSources(Box<crate::ignore::SourceContents>),
    /// An ignore rule was written; `None` when there was nothing to write.
    Ignored(Option<Box<crate::ignore::IgnoreUndo>>),
    /// A conflicted file loaded; `generation` as for diffs.
    Conflict {
        generation: u64,
        file: Box<ConflictFile>,
        /// Ours and theirs of a conflicted image.
        images: Option<Box<ImageSides>>,
    },
    /// The resolved files (resolve-undo) and the conflicted text files
    /// whose markers are gone (to stage).
    ConflictScan {
        resolved: Vec<PathBuf>,
        unmarked: Vec<PathBuf>,
    },
    /// A block choice was written: `(path, before, after, staged)`, to undo it.
    ConflictWritten(Box<(PathBuf, Vec<u8>, Vec<u8>, bool)>),
    /// The commit the undo strip offers and the commits HEAD lacks.
    HeadInfo(Box<HeadInfo>),
    /// A commit was undone; its message.
    CommitUndone(String),
    /// A repository was opened: its worktree root and git directories.
    Opened {
        toplevel: PathBuf,
        paths: RepoPaths,
        /// On a network or remote file system (see [`crate::remote_fs`]).
        remote: bool,
    },
    /// What Home shows of a repository without a tab.
    Summary(Box<RepoSummary>),
    /// The linked worktrees Home lists for a repository, not read yet.
    HomeWorktrees(Vec<HomeWorktree>),
    /// A linked worktree's badge for Home (`None`: it could not be read).
    HomeBadge(Box<Option<Badge>>),
    /// The library entries whose folder is gone.
    MissingRepos(Vec<MissingRepo>),
    /// A profile picture's cache entry or lookup, for the normalized email.
    Avatar(Box<(String, AvatarAnswer)>),
    /// Repositories a folder scan found.
    Scan(Vec<ScanHit>),
    /// A week of a repository's activity events.
    ActivityEvents(Box<RepoEvents>),
    /// The work left behind in a repository.
    ActivityLeft(Box<RepoLeft>),
    /// Where a chosen folder leads (Add existing folder, Change location).
    Location(Box<LocationCheck>),
    /// A job of Open on SSH host… (`runtime::ssh_hosts`).
    Ssh(Box<crate::runtime::SshOutput>),
    /// The file Open hands to an app (a working copy, or a version or a copy
    /// written for it).
    Version(crate::runtime::OpenedFile),
    /// A copy of a host's file was sent, or why not.
    HostCopySent(Box<crate::host_copies::Sent>),
    /// git's global `init.defaultBranch`, or `None` when it is not set.
    DefaultBranch(Option<String>),
    /// Who a worktree commits as (`None`: git has no name and email).
    Identity(Box<Option<crate::identity::CommitIdentity>>),
    /// The identities in use across Home's repositories.
    Identities(Box<crate::profiles::IdentityScan>),
    /// What undo puts back after a commit profiles write.
    ProfileUndo(Box<crate::profiles::ProfileUndo>),
    /// The SSH and GPG keys signing can use.
    SigningKeys(Box<crate::profiles::SigningKeys>),
    /// The operation log, newest first.
    OpLog(Vec<crate::oplog::OpEntry>),
    /// The tag listing (`Runtime::load_tags`).
    Tags(Box<crate::runtime::TagListing>),
    /// What a restore would do.
    RestorePlan(Box<crate::oplog::RestorePlan>),
    /// Jobs whose effect is elsewhere (writes, graph loads).
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    Started,
    Progress(Progress),
    Finished(Result<JobOutput, GitError>),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub job: JobId,
    pub repo: PathBuf,
    pub label: String,
    pub kind: EventKind,
    /// The final event of a write job that ran: the repository may have
    /// changed under reads that ran beside it.
    pub wrote: bool,
}

/// How urgently a job should start. The scheduler starts the most urgent
/// runnable job first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum JobPriority {
    /// Work nobody waits on: badges, scans, summaries, auto-fetch. Never
    /// takes the last free worker.
    Background,
    #[default]
    Normal,
    /// What the user just asked for or is looking at: diffs, writes, status.
    Interactive,
}

/// Whether a job only reads or also changes the repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobAccess {
    Read,
    Write,
}

/// What a running job can use.
pub struct JobContext {
    job: JobId,
    repo: PathBuf,
    label: String,
    cancel: CancelToken,
    backend: Arc<dyn GitBackend>,
    events: Sender<Event>,
    /// Its entry in the Git log.
    logged: Option<(ActionLog, u64)>,
}

impl JobContext {
    /// Names what the job acts on in the Git log ("main", 3 files).
    pub fn about(&self, object: impl Into<Option<Object>>) {
        if let (Some((log, run)), Some(object)) = (&self.logged, object.into()) {
            log.set_object(*run, object);
        }
    }

    pub fn id(&self) -> JobId {
        self.job
    }

    pub fn repo(&self) -> &Path {
        &self.repo
    }

    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn backend(&self) -> &dyn GitBackend {
        self.backend.as_ref()
    }

    /// A callback that forwards progress updates as events, for
    /// [`crate::git::GitCommand::on_progress`].
    pub fn progress_sink(&self) -> impl FnMut(Progress) + Send + 'static {
        let events = self.events.clone();
        let (job, repo, label) = (self.job, self.repo.clone(), self.label.clone());
        move |progress| {
            let _ = events.send(Event {
                job,
                repo: repo.clone(),
                label: label.clone(),
                kind: EventKind::Progress(progress),
                wrote: false,
            });
        }
    }
}

type JobFn = Box<dyn FnOnce(&JobContext) -> Result<JobOutput, GitError> + Send>;

/// A job to submit.
pub struct JobSpec {
    pub repo: PathBuf,
    pub access: JobAccess,
    pub label: String,
    /// Refreshes to queue after the job succeeds.
    pub refresh_after: RefreshSet,
    /// Use an existing token (for handles that cancel on their own, like the
    /// graph loader); a new one is made otherwise.
    pub cancel: Option<CancelToken>,
    pub priority: JobPriority,
    /// Cancel the queued and running jobs of the same repository and label.
    pub supersede: bool,
    /// Quitting waits until it has ended, however long its cancel takes (see
    /// [`JobScheduler::shut_down`]).
    pub finishes: bool,
    pub run: JobFn,
}

impl JobSpec {
    pub fn read(
        repo: impl Into<PathBuf>,
        label: impl Into<String>,
        run: impl FnOnce(&JobContext) -> Result<JobOutput, GitError> + Send + 'static,
    ) -> Self {
        Self {
            repo: repo.into(),
            access: JobAccess::Read,
            label: label.into(),
            refresh_after: RefreshSet::EMPTY,
            cancel: None,
            priority: JobPriority::Normal,
            supersede: false,
            finishes: false,
            run: Box::new(run),
        }
    }

    pub fn write(
        repo: impl Into<PathBuf>,
        label: impl Into<String>,
        refresh_after: RefreshSet,
        run: impl FnOnce(&JobContext) -> Result<JobOutput, GitError> + Send + 'static,
    ) -> Self {
        Self {
            access: JobAccess::Write,
            refresh_after,
            // Someone pressed a button and waits for it.
            priority: JobPriority::Interactive,
            finishes: true,
            ..Self::read(repo, label, run)
        }
    }

    pub fn with_priority(mut self, priority: JobPriority) -> Self {
        self.priority = priority;
        self
    }

    /// Replaces the queued and running jobs with this repository and label.
    pub fn superseding(mut self) -> Self {
        self.supersede = true;
        self
    }

    /// Quitting waits for its end, as for a write's: for reads of the
    /// repository that write files elsewhere or start programs of their own.
    pub fn finishing(mut self) -> Self {
        self.finishes = true;
        self
    }

    pub fn with_cancel(mut self, token: CancelToken) -> Self {
        self.cancel = Some(token);
        self
    }

    /// Refreshes to queue after the job succeeds (for reads; writes take
    /// them in [`JobSpec::write`]).
    pub fn refreshing(mut self, refresh: RefreshSet) -> Self {
        self.refresh_after = refresh;
        self
    }
}

struct Queued {
    id: JobId,
    spec: JobSpec,
    cancel: CancelToken,
    refresh: Option<RefreshKind>,
}

struct Running {
    repo: PathBuf,
    access: JobAccess,
    label: String,
    cancel: CancelToken,
    refresh: Option<RefreshKind>,
    priority: JobPriority,
    finishes: bool,
}

#[derive(Default)]
struct State {
    policy: Option<JobPolicy>,
    next_id: JobId,
    queue: VecDeque<Queued>,
    running: HashMap<JobId, Running>,
    writing: HashSet<PathBuf>,
    /// The worktree on screen (see [`JobScheduler::set_shown`]).
    shown: Option<PathBuf>,
    shutdown: bool,
}

/// How soon a queued job starts, least urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// Work nobody waits on, in any worktree.
    Background,
    /// Another worktree's reads.
    Other(JobPriority),
    /// The shown worktree's reads.
    Shown(JobPriority),
    /// A button someone pressed, wherever it writes.
    Write,
}

impl State {
    /// The rank of a job in `repo`. Without a shown worktree (Home, a
    /// window of another kind) every read counts as shown.
    fn rank(&self, repo: &Path, access: JobAccess, priority: JobPriority) -> Rank {
        if access == JobAccess::Write {
            return Rank::Write;
        }
        if priority == JobPriority::Background {
            return Rank::Background;
        }
        if self.shown.as_deref().is_none_or(|shown| shown == repo) {
            Rank::Shown(priority)
        } else {
            Rank::Other(priority)
        }
    }
}

struct Inner {
    backend: Arc<dyn GitBackend>,
    /// Captures the ref changes of write jobs (UX.md Operation log).
    oplog: OnceLock<Arc<OpLog>>,
    /// Runs each job in a prompt scope (docs/ASKPASS.md).
    prompts: OnceLock<(PromptBroker, PromptPolicy)>,
    /// What each job ran, and which of them are the user's (docs/GIT_LOG.md).
    actions: OnceLock<(ActionLog, ActionPolicy)>,
    workers: usize,
    state: Mutex<State>,
    wake: Condvar,
    events: Sender<Event>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, job: JobId, repo: &Path, label: &str, kind: EventKind) {
        self.send_event(job, repo, label, kind, false);
    }

    fn send_event(&self, job: JobId, repo: &Path, label: &str, kind: EventKind, wrote: bool) {
        let _ = self.events.send(Event {
            job,
            repo: repo.to_path_buf(),
            label: label.to_owned(),
            kind,
            wrote,
        });
    }

    /// Queues a refresh unless the same one is already queued; returns its id.
    fn queue_refresh(&self, state: &mut State, repo: &Path, kind: RefreshKind) -> JobId {
        if let Some(existing) = state
            .queue
            .iter()
            .find(|q| q.refresh == Some(kind) && q.spec.repo == repo)
        {
            return existing.id;
        }
        let spec = JobSpec::read(repo, kind.label(), move |ctx: &JobContext| {
            let (repo, cancel, backend) = (ctx.repo(), ctx.cancel_token(), ctx.backend());
            match kind {
                RefreshKind::Status => {
                    let mut status = backend.status(repo, cancel)?;
                    // Unpaired files are still a correct status: only a
                    // cancel stops the refresh.
                    if let Err(err) = backend.pair_moves(repo, &mut status, cancel) {
                        if err.kind == GitErrorKind::Cancelled {
                            return Err(err);
                        }
                    }
                    Ok(JobOutput::Status(status))
                }
                RefreshKind::Refs => {
                    let remotes = backend.remotes(repo, cancel)?;
                    backend
                        .refs(repo, cancel)
                        .map(|refs| JobOutput::Refs(refs, remotes))
                }
                RefreshKind::Worktrees => backend.worktrees(repo, cancel).map(JobOutput::Worktrees),
                RefreshKind::Operation => backend
                    .operation_details(repo, cancel)
                    .map(JobOutput::Operation),
                RefreshKind::Stashes => backend
                    .counted_stashes(repo, cancel)
                    .map(JobOutput::Stashes),
                RefreshKind::WorktreeBadges => Ok(JobOutput::Done),
            }
        });
        let spec = spec.with_priority(kind.priority());
        Self::enqueue(state, spec, Some(kind))
    }

    /// Takes the queued jobs `spec` supersedes out of the queue (to report
    /// cancelled) and cancels the running ones.
    fn supersede(state: &mut State, spec: &JobSpec) -> Vec<Queued> {
        if !spec.supersede {
            return Vec::new();
        }
        let same = |repo: &Path, label: &str| repo == spec.repo && label == spec.label;
        for running in state.running.values() {
            if same(&running.repo, &running.label) {
                running.cancel.cancel();
            }
        }
        let (gone, kept): (VecDeque<Queued>, VecDeque<Queued>) = std::mem::take(&mut state.queue)
            .into_iter()
            .partition(|q| same(&q.spec.repo, &q.spec.label));
        state.queue = kept;
        gone.into_iter().collect()
    }

    fn report_cancelled(&self, jobs: Vec<Queued>) {
        for job in jobs {
            job.cancel.cancel();
            self.send(
                job.id,
                &job.spec.repo,
                &job.spec.label,
                EventKind::Cancelled,
            );
        }
    }

    fn enqueue(state: &mut State, spec: JobSpec, refresh: Option<RefreshKind>) -> JobId {
        state.next_id += 1;
        let id = state.next_id;
        let cancel = spec.cancel.clone().unwrap_or_default();
        state.queue.push_back(Queued {
            id,
            spec,
            cancel,
            refresh,
        });
        id
    }
}

/// The badge of the worktree at `path`, or `None` when it can't be read.
pub(crate) fn worktree_badge(
    backend: &dyn GitBackend,
    path: &Path,
    cancel: &CancelToken,
) -> Option<Badge> {
    let status = backend.status(path, cancel).ok()?;
    Some(Badge::new(Some(&status), worktree_operation(path)))
}

/// The operation in progress in the worktree at `path`.
pub(crate) fn worktree_operation(path: &Path) -> Option<crate::repo::Operation> {
    let dir = crate::scan::worktree_git_dir(path)?;
    crate::repo::detect_operation(&dir).ok().flatten()
}

/// Index of the job to start now: the most urgent one allowed to start, the
/// earliest queued among equals. Background jobs and other worktrees' reads
/// leave one worker free for writes and the shown worktree.
fn next_runnable(state: &State, workers: usize) -> Option<usize> {
    let yields = |rank: Rank| rank < Rank::Shown(JobPriority::Background);
    let yielding = state
        .running
        .values()
        .filter(|r| yields(state.rank(&r.repo, r.access, r.priority)))
        .count();
    let yielding_ok = workers < 2 || yielding + 1 < workers;
    // Repositories with a write queued ahead of the current position.
    let mut write_ahead: HashSet<&Path> = HashSet::new();
    let mut best: Option<(usize, Rank)> = None;
    for (i, job) in state.queue.iter().enumerate() {
        let repo = job.spec.repo.as_path();
        let free = !state.writing.contains(repo) && !write_ahead.contains(repo);
        let rank = state.rank(repo, job.spec.access, job.spec.priority);
        let allowed = yielding_ok || !yields(rank);
        if free && allowed && best.is_none_or(|(_, r)| rank > r) {
            best = Some((i, rank));
            if rank == Rank::Write {
                break;
            }
        }
        if job.spec.access == JobAccess::Write {
            write_ahead.insert(repo);
        }
    }
    best.map(|(i, _)| i)
}

/// Runs jobs on a fixed pool of worker threads. Dropping it cancels running
/// jobs, drops queued ones and joins the workers; [`JobScheduler::shut_down`]
/// does not wait for reads that are slow to stop.
pub struct JobScheduler {
    inner: Arc<Inner>,
    /// Empty once shut down.
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl JobScheduler {
    /// Starts `workers` threads (at least one). Events arrive on the receiver.
    pub fn new(backend: Arc<dyn GitBackend>, workers: usize) -> (Self, Receiver<Event>) {
        let (events, receiver) = mpsc::channel();
        let workers = workers.max(1);
        let inner = Arc::new(Inner {
            backend,
            oplog: OnceLock::new(),
            prompts: OnceLock::new(),
            actions: OnceLock::new(),
            workers,
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            events,
        });
        let workers = (0..workers)
            .filter_map(|n| {
                let inner = Arc::clone(&inner);
                thread::Builder::new()
                    .name(format!("gitbello-job-{n}"))
                    .spawn(move || worker(&inner))
                    .ok()
            })
            .collect();
        let workers = Mutex::new(workers);
        (Self { inner, workers }, receiver)
    }

    /// A pool sized for git work: 3 or 4 threads. Workers mostly wait on git,
    /// so even a two-core machine gets three (one stays free for urgent work
    /// while background jobs run).
    pub fn default_workers() -> usize {
        thread::available_parallelism().map_or(3, |n| n.get().clamp(3, 4))
    }

    /// Logs the ref changes of write jobs in `oplog` from now on (once).
    pub fn set_oplog(&self, oplog: Arc<OpLog>) {
        let _ = self.inner.oplog.set(oplog);
    }

    /// Runs every job from now on (once) in a scope of `broker`: the mode
    /// `policy` gives its label says whether it may ask the user.
    pub fn set_prompts(&self, broker: PromptBroker, policy: PromptPolicy) {
        let _ = self.inner.prompts.set((broker, policy));
    }

    /// Logs every job in `log` from now on (once); `policy` says which are
    /// the user's actions.
    pub fn set_actions(&self, log: ActionLog, policy: ActionPolicy) {
        let _ = self.inner.actions.set((log, policy));
    }

    /// Sets how reads that leave priority and superseding at their defaults
    /// are scheduled, by label.
    pub fn set_policy(&self, policy: JobPolicy) {
        self.inner.lock().policy = Some(policy);
    }

    /// Says which worktree is on screen (`None`: none is). Its reads start
    /// before the other worktrees', those already queued included.
    pub fn set_shown(&self, repo: Option<&Path>) {
        let mut state = self.inner.lock();
        if state.shown.as_deref() == repo {
            return;
        }
        state.shown = repo.map(Path::to_path_buf);
        drop(state);
        self.inner.wake.notify_all();
    }

    /// A job id no job takes: for an undo entry made without a job (the
    /// order of Edit → Undo's entries goes by these ids).
    pub fn reserve_id(&self) -> JobId {
        let mut state = self.inner.lock();
        state.next_id += 1;
        state.next_id
    }

    pub fn submit(&self, mut spec: JobSpec) -> JobId {
        let mut state = self.inner.lock();
        let defaults = spec.priority == JobPriority::Normal && !spec.supersede;
        if let (JobAccess::Read, true, Some(policy)) = (spec.access, defaults, state.policy) {
            if let Some((priority, supersede)) = policy(&spec.label) {
                spec.priority = priority;
                spec.supersede = supersede;
            }
        }
        let gone = Inner::supersede(&mut state, &spec);
        let id = Inner::enqueue(&mut state, spec, None);
        drop(state);
        self.inner.report_cancelled(gone);
        self.inner.wake.notify_all();
        id
    }

    /// Whether job `id` is queued or running.
    pub fn is_pending(&self, id: JobId) -> bool {
        let state = self.inner.lock();
        state.running.contains_key(&id) || state.queue.iter().any(|q| q.id == id)
    }

    /// Whether job `id` is queued and has not started.
    pub fn is_queued(&self, id: JobId) -> bool {
        self.inner.lock().queue.iter().any(|q| q.id == id)
    }

    /// Queues refreshes of `kinds` for `repo`, reusing identical queued ones.
    /// Returns the job id per kind, in [`RefreshKind::ALL`] order.
    pub fn request_refresh(&self, repo: &Path, kinds: RefreshSet) -> Vec<JobId> {
        let mut state = self.inner.lock();
        let ids = kinds
            .iter()
            .map(|kind| self.inner.queue_refresh(&mut state, repo, kind))
            .collect();
        drop(state);
        self.inner.wake.notify_all();
        ids
    }

    /// Cancels a queued or running job. Returns whether it was found.
    pub fn cancel(&self, id: JobId) -> bool {
        let mut state = self.inner.lock();
        if let Some(pos) = state.queue.iter().position(|q| q.id == id) {
            if let Some(job) = state.queue.remove(pos) {
                drop(state);
                job.cancel.cancel();
                self.inner.send(
                    job.id,
                    &job.spec.repo,
                    &job.spec.label,
                    EventKind::Cancelled,
                );
                self.inner.wake.notify_all();
            }
            return true;
        }
        match state.running.get(&id) {
            Some(running) => {
                running.cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// Cancels the queued and running jobs of `repo` labelled `label`.
    pub fn cancel_label(&self, repo: &Path, label: &str) {
        let ids: Vec<JobId> = {
            let state = self.inner.lock();
            let queued = state
                .queue
                .iter()
                .filter(|q| q.spec.repo == repo && q.spec.label == label)
                .map(|q| q.id);
            let running = state
                .running
                .iter()
                .filter(|(_, r)| r.repo == repo && r.label == label)
                .map(|(id, _)| *id);
            queued.chain(running).collect()
        };
        for id in ids {
            self.cancel(id);
        }
    }

    /// Cancels every queued and running job for `repo` (closing its tab).
    pub fn cancel_repo(&self, repo: &Path) {
        let ids: Vec<JobId> = {
            let state = self.inner.lock();
            state
                .queue
                .iter()
                .filter(|q| q.spec.repo == repo)
                .map(|q| q.id)
                .chain(
                    state
                        .running
                        .iter()
                        .filter(|(_, r)| r.repo == repo)
                        .map(|(id, _)| *id),
                )
                .collect()
        };
        for id in ids {
            self.cancel(id);
        }
    }

    /// Whether a write to `repo` is running or queued.
    pub fn has_write(&self, repo: &Path) -> bool {
        let state = self.inner.lock();
        state.writing.contains(repo)
            || state
                .queue
                .iter()
                .any(|q| q.spec.access == JobAccess::Write && q.spec.repo == repo)
    }

    /// The refreshes of `repo` that are queued or running. A refresh missing
    /// here has already sent its result.
    pub fn pending_refreshes(&self, repo: &Path) -> RefreshSet {
        let state = self.inner.lock();
        let queued = state
            .queue
            .iter()
            .filter(|q| q.spec.repo == repo)
            .filter_map(|q| q.refresh);
        let running = state
            .running
            .values()
            .filter(|r| r.repo == repo)
            .filter_map(|r| r.refresh);
        queued.chain(running).collect()
    }

    /// Jobs queued or running, for tests and diagnostics.
    /// The refreshes queued or running, by repository (one lock for all).
    pub fn pending_refresh_map(&self) -> HashMap<PathBuf, RefreshSet> {
        let state = self.inner.lock();
        let mut map: HashMap<PathBuf, RefreshSet> = HashMap::new();
        let queued = state.queue.iter().map(|q| (&q.spec.repo, q.refresh));
        let running = state.running.values().map(|r| (&r.repo, r.refresh));
        for (repo, refresh) in queued.chain(running) {
            if let Some(kind) = refresh {
                let set = map.entry(repo.clone()).or_default();
                *set = set.with(kind);
            }
        }
        map
    }

    pub fn pending(&self) -> usize {
        let state = self.inner.lock();
        state.queue.len() + state.running.len()
    }

    /// Cancels running jobs and drops queued ones; none starts any more.
    pub fn cancel_all(&self) {
        {
            let mut state = self.inner.lock();
            state.shutdown = true;
            for running in state.running.values() {
                running.cancel.cancel();
            }
            for queued in state.queue.drain(..) {
                queued.cancel.cancel();
            }
        }
        self.inner.wake.notify_all();
    }

    /// Cancels everything and waits for the running jobs to end: writes and
    /// other jobs that [finish](JobSpec::finishes) however long they take,
    /// plain reads for `grace` at most (an SSH connect or a dead network
    /// folder can hold one for many seconds). Returns whether every worker
    /// ended; the ones left go on until the process ends.
    pub fn shut_down(&self, grace: Duration) -> bool {
        self.cancel_all();
        let deadline = Instant::now() + grace;
        let mut state = self.inner.lock();
        while !state.running.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            let finishing = state.running.values().any(|job| job.finishes);
            if left.is_zero() && !finishing {
                break;
            }
            // Each job that ends wakes this.
            state = if finishing {
                self.inner
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner)
            } else {
                self.inner
                    .wake
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            };
        }
        let ended = state.running.is_empty();
        drop(state);
        let workers =
            std::mem::take(&mut *self.workers.lock().unwrap_or_else(PoisonError::into_inner));
        if ended {
            for handle in workers {
                let _ = handle.join();
            }
        }
        ended
    }
}

impl Drop for JobScheduler {
    fn drop(&mut self) {
        self.cancel_all();
        let workers = self
            .workers
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for handle in workers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn worker(inner: &Inner) {
    loop {
        let job = {
            let mut state = inner.lock();
            loop {
                if state.shutdown {
                    return;
                }
                let next = next_runnable(&state, inner.workers);
                if let Some(job) = next.and_then(|i| state.queue.remove(i)) {
                    state.running.insert(
                        job.id,
                        Running {
                            repo: job.spec.repo.clone(),
                            access: job.spec.access,
                            label: job.spec.label.clone(),
                            cancel: job.cancel.clone(),
                            refresh: job.refresh,
                            priority: job.spec.priority,
                            finishes: job.spec.finishes,
                        },
                    );
                    if job.spec.access == JobAccess::Write {
                        state.writing.insert(job.spec.repo.clone());
                    }
                    break job;
                }
                state = inner
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };

        let Queued {
            id, spec, cancel, ..
        } = job;
        let JobSpec {
            repo,
            access,
            label,
            refresh_after,
            run,
            ..
        } = spec;
        // Before the event: whoever hears it finds the action.
        let logged = inner.actions.get().map(|(log, policy)| {
            let new = NewRun {
                job: id,
                label: &label,
                repo: &repo,
                action: policy(&label, access),
            };
            (log, log.begin(new))
        });
        let in_run = crate::git::enter_run(logged.map(|(_, run)| run));
        inner.send(id, &repo, &label, EventKind::Started);
        let ctx = JobContext {
            job: id,
            repo: repo.clone(),
            label: label.clone(),
            cancel: cancel.clone(),
            backend: Arc::clone(&inner.backend),
            events: inner.events.clone(),
            logged: logged.map(|(log, run)| (log.clone(), run)),
        };
        let captured = access == JobAccess::Write || crate::oplog::captures_read(label.as_str());
        let capture = match inner.oplog.get() {
            Some(oplog) if captured && !cancel.is_cancelled() => {
                oplog.begin(inner.backend.as_ref(), &repo, &label)
            }
            _ => None,
        };
        let scope = inner.prompts.get().map(|(broker, policy)| {
            broker.scope(ScopeInfo {
                job: Some(id),
                label: label.clone(),
                repo: Some(repo.clone()),
                cancel: cancel.clone(),
                mode: policy(&label),
            })
        });
        let entered = scope.as_ref().map(crate::askpass::Scope::enter);
        let result = if cancel.is_cancelled() {
            Err(GitError::new(label.as_str(), GitErrorKind::Cancelled, ""))
        } else {
            // A panicking job must not take the worker (and its repository's
            // write slot) down with it.
            panic::catch_unwind(AssertUnwindSafe(|| run(&ctx))).unwrap_or_else(|_| {
                Err(GitError::new(
                    label.as_str(),
                    GitErrorKind::Other,
                    "internal error: job panicked",
                ))
            })
        };
        drop(entered);
        // Before the job's event goes out: a failed sign-in is forgotten
        // before anyone can try again.
        if let Some(scope) = scope {
            scope.finish(result.as_ref().map(drop).map_err(|err| err.kind));
        }
        // Logged before the job's event goes out, so whatever the event
        // triggers sees the entry.
        if let (Some(capture), Some(oplog)) = (capture, inner.oplog.get()) {
            oplog.finish(inner.backend.as_ref(), capture);
        }
        let succeeded = result.is_ok();
        // A shelf swap completes without cancellation once it starts writing.
        // Deliver that committed result (including Undo) even if cancellation
        // was requested during its final steps; a clean up's and a land's,
        // which say what they did before they stopped; and a run of commit groups' outcome,
        // which says which commits landed.
        let committed_shelf = matches!(
            &result,
            Ok(JobOutput::ShelfChanged { .. }
                | JobOutput::ShelfUndone(_)
                | JobOutput::ShelfMoved(_)
                | JobOutput::ShelfMoveUndone(_)
                | JobOutput::CleanedUp(_)
                | JobOutput::CleanupUndone(_)
                | JobOutput::Landed(_)
                | JobOutput::LandUndone(_)
                | JobOutput::BranchRenamed(_)
                | JobOutput::BranchRenameUndone(_)
                | JobOutput::RemoteRenamed { .. }
                | JobOutput::CommitRun(_))
        );
        let cancelled = !committed_shelf
            && (cancel.is_cancelled()
                || matches!(&result, Err(err) if err.kind == GitErrorKind::Cancelled));
        drop(in_run);
        if let Some((log, run)) = logged {
            log.finish(run, (!cancelled).then(|| result.as_ref().map(drop)));
        }
        let kind = if cancelled {
            EventKind::Cancelled
        } else {
            EventKind::Finished(result)
        };

        // The final event goes out before the refreshes this job triggers can
        // start, so listeners see a write finish before its follow-up reads.
        inner.send_event(id, &repo, &label, kind, access == JobAccess::Write);
        {
            let mut state = inner.lock();
            state.running.remove(&id);
            if access == JobAccess::Write {
                state.writing.remove(&repo);
            }
            if succeeded && !cancelled && !state.shutdown {
                for refresh in refresh_after.iter() {
                    inner.queue_refresh(&mut state, &repo, refresh);
                }
            }
        }
        inner.wake.notify_all();
    }
}
