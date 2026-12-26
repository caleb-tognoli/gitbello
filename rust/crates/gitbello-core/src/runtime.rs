//! The app's core runtime (ARCHITECTURE §3.5): config, git, jobs, the watcher and the
//! cached state of every open repository.
//!
//! The UI owns one `Runtime`, calls [`Runtime::poll`] once per frame (cheap
//! when idle) and reads repository state between polls. Nothing here blocks:
//! opening and refreshing run as jobs.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs; // fs: local (only on lines marked so)
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use crate::action_log::{Object, ObjectKind};
use crate::activity::{self, RepoActivity, RepoEvents, RepoLeft};
use crate::askpass::{PromptAnswer, PromptBroker, PromptEvent, PromptRequest, ScopeMode, Secret};
use crate::backend::{
    CliBackend, CommitOptions, FoundCommit, GitBackend, IndexWrite, PatchGuard, ShelfChange,
    CONTENT_MERGE_LIMIT,
};
use crate::changes::{self, ChangeFilter, ChangeList, FilePick, PickState, PickSummary, Selection};
use crate::config::{ChangeCounts, Config, ConfigError};
use crate::diff::image::{self, ImageSides, MAX_IMAGE_BYTES};
use crate::diff::markdown::{self, Folds, ImageRef, MarkdownDiff, MarkdownImage, PreviewLayout};
use crate::diff::version::{self, OpenedVersion, VersionSide};
use crate::diff::{
    build_patch, display_text, CommitSide, DiffContent, DiffKind, DiffLayout, DiffTarget, Expand,
    Expansion, FileDiff, LineKind, OldFile, PatchMode, LARGE_DIFF_BYTES,
};
use crate::files_view::changes::TextChanges;
use crate::git::{
    CancelToken, CommandLog, GitError, GitErrorKind, GitRunner, GitVersion, Progress,
};
use crate::graph::{
    CommitSearch, GraphLoader, HistoryQuery, LoadState, GRAPH_JOB_LABEL, PASS_JOB_LABEL,
    SEARCH_JOB_LABEL,
};
use crate::highlight::hints::HINT_LINES;
use crate::highlight::{
    detect, line_text, DiffStates, LineState, LineStates, StatesStatus, Syntax,
};
use crate::history_edit::{
    ArrangePlace, Rewritable, RewriteAction, RewriteBlock, RewriteDone, RewritePlan,
};
use crate::in_use::{processes_using, ProcessUse};
use crate::jobs::{
    Event, EventKind, JobId, JobOutput, JobPriority, JobScheduler, JobSpec, RefreshKind, RefreshSet,
};
use crate::library::{
    check_location, library_root, path_key, read_summary, LocationCheck, RepoLibrary, RepoSummary,
};
use crate::merge::{
    self as merge, BlockChoice, ConflictFile, ConflictKind, ConflictLayout, ConflictOp, FileChoice,
    HeadInfo, MergeMode, MergePreview, OperationDetails, PickCheck, RebaseCheck, RebaseUndo,
    RunDone, UndoMode, UndoableCommit,
};
use crate::metered::Metered;
use crate::new_repo::{self, CloneOptions, CreateOptions, FIRST_COMMIT_MESSAGE};
use crate::ops::{
    CheckoutChanges, CheckoutTarget, PullMode, PushSpec, RefOp, SyncOp, UpstreamRewrite,
    WorktreeOp, AUTO_FETCH_JOB_LABEL, CHECKOUT_JOB_LABEL, FETCH_JOB_LABEL, PULL_JOB_LABEL,
    PUSH_JOB_LABEL, REMOVE_WORKTREE_JOB_LABEL,
};
use crate::repo::{
    shelf_message, shelves, Change, CommitDetails, FileChange, FileState, Head, Operation, Ref,
    RefKind, Remote, RepoPaths, RepoStatus, Shelf, ShelfFile, StashEntry, Worktree,
};
use crate::scan::{self, ScanHit};
use crate::sidebar::{labels_by_commit, Badge, RefLabel};
use crate::undo_order::{UndoKind, UndoOrder};
use crate::watch::{RepoWatcher, WatchTarget, DEFAULT_DEBOUNCE};
use crate::worktrees::default_base;

mod absorb;
mod amend;
mod apply_patch;
mod arrange;
mod avatars;
mod blame;
mod branch_delete;
mod cleanup;
mod commit_groups;
mod compare;
mod definitions;
mod discard_undo;
mod draft;
mod fast_forward;
mod fetch_times;
mod file_history;
mod file_tree;
mod files_page;
mod files_view;
mod find;
mod finished;
mod folded;
mod git_log;
mod history_filter;
mod home;
mod host_copies;
mod host_stamps;
mod identity;
mod ignore;
mod land;
mod line_history;
mod locate_file;
mod merged_branch;
mod new_worktree;
mod open_with;
mod oplog;
mod outside_head;
mod patch;
mod plain_file;
mod polling;
mod profiles;
mod push_branches;
mod remote_reach;
mod remotes;
mod repo_search;
mod reset;
mod restack;
mod search_replace;
mod shelf_ops;
mod shelve_lines;
mod siblings;
mod ssh_hosts;
mod stack;
mod stream;
mod tags;
mod trust;
mod unsaved_gate;
mod web_pages;
mod worktree_delete;
mod worktree_move;
use absorb::AbsorbState;
pub use absorb::{ABSORB_CHECK_JOB_LABEL, FOLD_IN_CHECK_JOB_LABEL};
use amend::{apply_amend, refresh_amend, selection_write, AmendSession};
use apply_patch::ApplyPatchState;
pub use apply_patch::{is_patch_file, PatchCheckOutput};
use arrange::ArrangeState;
pub use arrange::ARRANGE_CHECK_JOB_LABEL;
use avatars::{apply_avatar, AvatarBook};
pub use avatars::{Picture, AVATAR_CACHE_JOB_LABEL, AVATAR_JOB_LABEL};
use blame::{apply_blame_commit, apply_blamed_version, blame_after_status};
pub use blame::{
    BlameState, BLAME_COMMIT_JOB_LABEL, BLAME_JOB_LABEL, BLAME_SKIP_JOB_LABEL,
    BLAME_VERSION_JOB_LABEL,
};
use branch_delete::BranchDeleteState;
pub use branch_delete::{
    BranchDelete, BranchDeleteInfo, DeletedBranch, RemoteBranch, WorktreeDeleteInfo,
    BRANCH_DELETE_INFO_JOB_LABEL, DELETE_BRANCH_JOB_LABEL, DELETE_REMOTE_BRANCH_JOB_LABEL,
    MAX_BRANCH_UNDO, UNDO_BRANCH_DELETE_JOB_LABEL, WORKTREE_DELETE_INFO_JOB_LABEL,
};
use cleanup::CleanupState;
pub use cleanup::{
    folder_size, scan_cleanup, unix_now, CleanedBranch, CleanedUp, CleanupBranch, CleanupFolder,
    CleanupPick, CleanupRemote, CleanupRow, CleanupScope, CleanupSection, CleanupShelf,
    CleanupUndo, CleanupWhy, CLEANUP_JOB_LABEL, CLEANUP_SCAN_JOB_LABEL, CLEANUP_SIZE_JOB_LABEL,
    IDLE_SECONDS, MAX_CLEANUP_UNDO, UNDO_CLEANUP_JOB_LABEL,
};
pub use commit_groups::{GroupRun, LandedGroup, LineView, UNDO_COMMIT_GROUPS_JOB_LABEL};
use compare::{apply_compare, compare_after_refs, compare_after_status};
pub use compare::{
    CompareState, COMPARE_COMMIT_JOB_LABEL, COMPARE_DIFF_JOB_LABEL, COMPARE_JOB_LABEL,
    RESTORE_FROM_JOB_LABEL,
};
use definitions::apply_definitions;
pub use definitions::{DefinitionsState, DEFINITIONS_JOB_LABEL};
pub use discard_undo::{BackedFile, DiscardBackup, DiscardUndone, RESTORE_LEFT_JOB_LABEL};
use draft::{
    apply_draft, attach_search_draft, git_diff_shown, leave_draft, leave_draft_for, leave_slot,
    sync_draft, sync_files_draft, sync_search_draft, Drafts, SaveUndos,
};
pub use draft::{
    CheckedDraft, DraftOp, DraftOutput, DraftStatus, IndexedDrafts, LeftFile, ReplaceOutcome,
    SaveOutcome, TypedSteps, UnsavedFile, DRAFT_CHECK_JOB_LABEL, DRAFT_JOB_LABEL,
    DRAFT_ROWS_JOB_LABEL, SAVE_DRAFT_JOB_LABEL, UNDO_SAVE_JOB_LABEL,
};
use fast_forward::FastForwardState;
pub use fast_forward::{
    fast_forward_candidates, fast_forward_job, undo_fast_forward_job, FastForwardCandidate,
    FastForwardResult, FastForwardSkip, FastForwarded, SkipReason, FAST_FORWARD_JOB_LABEL,
    UNDO_FAST_FORWARD_JOB_LABEL,
};
use fetch_times::{submit_fetch_times, FetchTimes};
use file_history::{
    apply_file_commit, apply_named_versions, apply_working_stats, file_history_after_status,
};
pub use file_history::{
    FileHistoryRequest, FileHistoryState, FileSelection, WorkingVersion, FILE_COMMIT_JOB_LABEL,
    FILE_HISTORY_JOB_LABEL, FILE_NAMED_JOB_LABEL, FILE_STATS_JOB_LABEL,
};
use files_page::{apply_page_counts, PageCounts};
pub use files_page::{PageCountsOutput, PageOf, PAGE_COUNTS_JOB_LABEL};
use files_view::{files_after_refs, files_after_status};
pub use files_view::{FilesView, FILES_VIEW_JOB_LABEL};
pub use find::FindSlot;
use find::{Finds, FoundCache};
pub use finished::FINISHED_SCAN_JOB_LABEL;
use folded::fold_rules;
pub use folded::FoldedSettings;
pub use history_filter::{HistoryIndex, FILTER_JOB_LABEL, TRACKED_PATHS_JOB_LABEL};
use home::{run_home_read, HomeRead, HomeReads};
pub use home::{HOME_WORKTREES_JOB_LABEL, MISSING_REPOS_JOB_LABEL};
use host_copies::{open_copy, HostCopies};
pub use host_copies::{
    CopiesDone, CopyAction, CopyState, HostCopy, OpenedFile, SEND_COPY_JOB_LABEL,
    UNDO_SEND_COPY_JOB_LABEL,
};
use host_stamps::HOST_STAMP_JOB_LABEL;
pub use identity::{IDENTITIES_JOB_LABEL, IDENTITY_JOB_LABEL, IDENTITY_WRITE_JOB_LABEL};
use ignore::{apply_ignore_picks, reload_ignore_rules, IgnoreState};
pub use ignore::{
    HIDE_EDITS_JOB_LABEL, IGNORE_JOB_LABEL, IGNORE_PREVIEW_JOB_LABEL, IGNORE_RULES_JOB_LABEL,
    IGNORE_WRITE_LABELS, MAX_IGNORE_UNDO, REMOVE_IGNORE_RULE_JOB_LABEL, SHOW_EDITS_JOB_LABEL,
    STOP_IGNORING_JOB_LABEL, UNDO_IGNORE_JOB_LABEL, UNTRACK_IGNORED_JOB_LABEL,
};
pub use land::{
    LandBlock, LandInfo, LandSpec, LandStop, LandUndo, Landed, LAND_JOB_LABEL, MAX_LAND_UNDO,
    UNDO_LAND_JOB_LABEL,
};
use land::{LandRun, LandState};
use line_history::{apply_line_history, line_histories_after_skip, line_histories_after_status};
pub use line_history::{LineHistoryState, LINE_HISTORY_JOB_LABEL};
pub use locate_file::{LocatedFile, LOCATE_FILE_JOB_LABEL};
pub use merged_branch::MergedBranch;
use new_worktree::NewWorktreeState;
pub use new_worktree::{CreatedWorktree, RestoredShelf, StaleBase, FETCH_TIMEOUT};
use open_with::AppBook;
pub use open_with::{app_type_key, AppSource, FakeApps, Launch, SystemApps};
use oplog::OpLogState;
pub use oplog::{
    OPLOG_JOB_LABEL, RESTORE_OPERATION_JOB_LABEL, RESTORE_PLAN_JOB_LABEL, UNDO_RESTORE_JOB_LABEL,
};
use plain_file::{apply_plain_diff, read_plain, submit_plain_diff};
use polling::{Poll, Polling};
pub use polling::{PollIntervals, WatchMode, WindowFocus};
pub use profiles::{PROFILES_WRITE_JOB_LABEL, PROFILE_LINK_JOB_LABEL, SIGNING_KEYS_JOB_LABEL};
use push_branches::PushBranchesState;
pub use push_branches::{
    plan_branch_push, push_branches_job, push_candidates, PushCandidate, PUSH_BRANCHES_JOB_LABEL,
};
pub use remotes::ADD_REMOTE_JOB_LABEL;
use repo_search::{
    put_search_edits, repo_search_after_refs, repo_search_after_status, search_draft_changed,
    search_edits_dropped,
};
pub use repo_search::{
    RepoSearch, SearchFileChange, SearchPreview, SearchRow, REPO_SEARCH_JOB_LABEL,
    SEARCH_PREVIEW_JOB_LABEL,
};
use reset::ResetState;
pub use reset::{RESET_CHECK_JOB_LABEL, RESET_JOB_LABEL};
use restack::RestackRepoState;
pub use restack::{
    check_restack, continue_restack, read_restack_state, restack_job, undo_restack_job,
    CONTINUE_RESTACK_JOB_LABEL, READ_RESTACK_JOB_LABEL, RESTACK_CHECK_JOB_LABEL, RESTACK_JOB_LABEL,
    UNDO_RESTACK_JOB_LABEL,
};
pub use search_replace::{
    ReplaceScope, ReplaceSummary, MAX_REPLACE_UNDO_BYTES, SEARCH_REPLACE_JOB_LABEL,
    UNDO_SEARCH_REPLACE_JOB_LABEL,
};
use shelf_ops::ShelfOpsState;
pub use shelf_ops::{
    drop_shelves, move_branch_shelves, move_one_shelf, moved_message, BranchRename, DroppedShelf,
    MovedShelf, MAX_SHELF_OPS_UNDO, MOVE_SHELF_JOB_LABEL, MOVE_SHELVES_JOB_LABEL,
    OLD_SHELF_SECONDS, UNDO_RENAME_BRANCH_JOB_LABEL, UNDO_SHELF_MOVE_JOB_LABEL,
};
pub use siblings::BADGE_JOB_LABEL;
pub use ssh_hosts::{
    form_location, host_state, SshCheck, SshFolder, SshOutput, SSH_CHECK_JOB_LABEL,
    SSH_FOLDERS_JOB_LABEL, SSH_FOLDER_JOB_LABEL, SSH_LANE_JOB_LABEL, SSH_TRUST_JOB_LABEL,
};
use stack::StackState;
pub use stack::{
    check_stacks_merged, link_created_branch, plan_stack_push, push_stack_job, read_stacks,
    read_stacks_from, record_stack_links, remove_from_stack_job, set_stack_parent_job,
    CHECK_STACKS_MERGED_JOB_LABEL, PUSH_STACK_JOB_LABEL, READ_STACKS_JOB_LABEL,
    RECORD_STACK_LINKS_JOB_LABEL, REMOVE_FROM_STACK_JOB_LABEL, SET_STACK_PARENT_JOB_LABEL,
    STACK_PUSH_PLAN_JOB_LABEL,
};
use stream::{
    advance_changes_stream, apply_stream_diff, apply_stream_find, apply_stream_stats,
    conflict_card_changed, recount_conflicted, recount_draft_card, recount_file,
    refresh_card_picks, refresh_stream_picks, refresh_streams, streams_after_status, Streams,
};
pub use stream::{
    CardRows, ChangeStop, FileFound, StreamChange, StreamEntry, StreamFile, StreamFindInfo,
    StreamFindOutput, StreamFindStep, StreamFrom, StreamHost, StreamList, StreamStatsOutput,
    FIND_CHUNK_FILES, STREAM_DIFF_JOB_LABEL, STREAM_FIND_JOB_LABEL, STREAM_MAX_BYTES,
    STREAM_MAX_FILES, STREAM_MAX_LOADING, STREAM_STATS_JOB_LABEL,
};
use tags::TagsState;
pub use tags::{
    TagListing, TagRow, TagState, DELETE_REMOTE_TAG_JOB_LABEL, FETCH_TAG_JOB_LABEL,
    PUSH_TAGS_JOB_LABEL, TAGS_JOB_LABEL,
};
pub use trust::TRUST_FOLDER_JOB_LABEL;
pub use unsaved_gate::{InTheWay, WriteReach};
use web_pages::{submit_load_remote_tags, submit_local_only, RemoteKnowledge};
pub use web_pages::{PullRequest, TagOnRemote, LOCAL_ONLY_JOB_LABEL};
use worktree_delete::{remove_shelving, DeletedShelves, Removals};
pub use worktree_delete::{DeletedWorktreeShelf, WorktreeRemoval};
use worktree_move::SharedMoves;
pub use worktree_move::{
    located_error, MovedWorktree, LOCATE_WORKTREE_JOB_LABEL, MOVE_WORKTREE_JOB_LABEL,
    REPAIR_WORKTREES_JOB_LABEL, UNDO_MOVE_WORKTREE_JOB_LABEL,
};

/// Label of the job that resolves a repository when it is opened.
pub const OPEN_JOB_LABEL: &str = "open repository";
pub const CREATE_REPOSITORY_JOB_LABEL: &str = "create repository";
pub const CLONE_REPOSITORY_JOB_LABEL: &str = "clone repository";
pub const INIT_REPOSITORY_JOB_LABEL: &str = "initialize folder";
/// Writes a new clone's commit-graph file (after the clone has reported).
pub const COMMIT_GRAPH_JOB_LABEL: &str = "write commit-graph";
/// Reads git's global `init.defaultBranch` (see [`Runtime::default_branch`]).
pub const DEFAULT_BRANCH_JOB_LABEL: &str = "read default branch";
/// Labels of the Home jobs (UX.md Home).
pub const SCAN_JOB_LABEL: &str = "scan for repositories";
pub const LOCATION_JOB_LABEL: &str = "check location";
pub const SUMMARY_JOB_LABEL: &str = "read repository summary";
/// Label of an Activity read (docs/ACTIVITY.md).
pub const ACTIVITY_JOB_LABEL: &str = "read activity";
/// Jobs about a folder rather than an open repository: they report as
/// [`RuntimeEvent::Job`] whether or not the folder is open.
pub const REPOSITORY_JOB_LABELS: &[&str] = &[
    CREATE_REPOSITORY_JOB_LABEL,
    CLONE_REPOSITORY_JOB_LABEL,
    INIT_REPOSITORY_JOB_LABEL,
    COMMIT_GRAPH_JOB_LABEL,
    DEFAULT_BRANCH_JOB_LABEL,
    SCAN_JOB_LABEL,
    LOCATION_JOB_LABEL,
    TRUST_FOLDER_JOB_LABEL,
    SSH_CHECK_JOB_LABEL,
    SSH_FOLDER_JOB_LABEL,
    SSH_TRUST_JOB_LABEL,
    SSH_FOLDERS_JOB_LABEL,
];

/// The initial branch of new repositories when git's global
/// `init.defaultBranch` is not set.
pub const FALLBACK_DEFAULT_BRANCH: &str = "main";

/// Labels of the jobs the changes panel runs.
pub const DIFF_JOB_LABEL: &str = "load diff";
pub const COMMIT_DIFF_JOB_LABEL: &str = "load commit diff";
/// Reads the old side of a diff to show the lines between its hunks.
pub const OLD_FILE_JOB_LABEL: &str = "read old file";
/// Open: writes the version of a file to open (see [`Runtime::open_version`]).
pub const VERSION_JOB_LABEL: &str = "open file";
/// Reads the repository's pictures a Markdown preview shows.
pub const MARKDOWN_IMAGES_JOB_LABEL: &str = "read markdown images";
/// Reads both sides of an image diff: while its diff loads (see
/// [`image::read_sides_early`]), or after it when those were not its sides.
pub const IMAGE_SIDES_JOB_LABEL: &str = "read image sides";
/// Finds the state each line of a diff's sides (or of the conflicted file)
/// starts in, after the diff loaded (see [`DiffState::line_states`]).
pub const LINE_STATES_JOB_LABEL: &str = "read line states";
/// Old files larger than this are not read: their gaps stay closed.
pub const OLD_FILE_LIMIT: usize = 16 * 1024 * 1024;
pub const COMMIT_DETAILS_JOB_LABEL: &str = "read commit";
pub const HEAD_MESSAGE_JOB_LABEL: &str = "read HEAD message";
pub const COMMIT_TEMPLATE_JOB_LABEL: &str = "read commit template";
pub const RECENT_COMMITS_JOB_LABEL: &str = "read recent commits";
/// Label of [`Runtime::find_revision`]'s jobs (superseding).
pub const FIND_REVISION_JOB_LABEL: &str = "find revision";
pub const STAGE_JOB_LABEL: &str = "stage";
pub const UNSTAGE_JOB_LABEL: &str = "unstage";
pub const COMMIT_JOB_LABEL: &str = "commit";
pub const DISCARD_JOB_LABEL: &str = "discard";
pub const UNDO_DISCARD_JOB_LABEL: &str = "undo discard";

/// Labels of the line-ending jobs.
pub const RESTORE_ENDINGS_JOB_LABEL: &str = "restore line endings";
pub const ENDINGS_SCAN_JOB_LABEL: &str = "scan line endings";
/// Label of the job that reads the attributes for the Generated group.
pub const GENERATED_SCAN_JOB_LABEL: &str = "read generated attributes";
/// Label of the job that puts back a UTF-8 byte order mark's state.
pub const RESTORE_BOM_JOB_LABEL: &str = "restore bom";

/// Files with as many lines added as removed that the line-endings scan
/// reads the diffs of, at most, after a status refresh.
pub const ENDINGS_SCAN_MAX_FILES: usize = 200;

/// Labels of the shelf jobs (UX.md Shelves).
pub const SHELVE_JOB_LABEL: &str = "shelve";
pub const RESTORE_SHELF_JOB_LABEL: &str = "restore shelf";
pub const RESTORE_SHELF_FILE_JOB_LABEL: &str = "restore shelf file";
pub const DISCARD_SHELF_FILE_JOB_LABEL: &str = "discard shelf file";
pub const RENAME_SHELF_JOB_LABEL: &str = "rename shelf";
pub const DISCARD_SHELF_JOB_LABEL: &str = "discard shelf";
/// Lets go of what an undo that fell off the stack kept.
const FORGET_SHELF_UNDO_JOB_LABEL: &str = "forget shelf undo";
pub const UNDO_SHELF_DISCARD_JOB_LABEL: &str = "undo shelf discard";
pub const SHELF_FILES_JOB_LABEL: &str = "read shelf";

/// Labels of the merge workflow jobs (UX.md).
pub const MERGE_PREVIEW_JOB_LABEL: &str = "preview merge";
pub const MERGE_JOB_LABEL: &str = "merge";
pub const REBASE_CHECK_JOB_LABEL: &str = "check rebase";
/// Label of [`Runtime::load_pick_check`].
pub const PICK_CHECK_JOB_LABEL: &str = "check cherry-pick";
/// Label of [`Runtime::cherry_pick`].
pub const CHERRY_PICK_JOB_LABEL: &str = "cherry-pick";
pub const REBASE_JOB_LABEL: &str = "rebase";
pub const UNDO_REBASE_JOB_LABEL: &str = "undo rebase";
/// Label of history edits (reword, squash, fixup, move, drop).
pub const EDIT_HISTORY_JOB_LABEL: &str = "edit history";
pub const CONTINUE_JOB_LABEL: &str = "continue";
pub const SKIP_JOB_LABEL: &str = "skip";
pub const CONFLICT_JOB_LABEL: &str = "load conflict";
pub const CONFLICT_SCAN_JOB_LABEL: &str = "scan conflicts";
pub const RESOLVE_JOB_LABEL: &str = "resolve conflict";
pub const UNDO_RESOLVE_JOB_LABEL: &str = "undo conflict choice";
pub const MARK_RESOLVED_JOB_LABEL: &str = "mark resolved";
pub const REOPEN_JOB_LABEL: &str = "reopen conflicts";
pub const HEAD_INFO_JOB_LABEL: &str = "read HEAD";
/// Why Commit cannot run without a name and email (the commit box offers
/// to set them instead).
pub const IDENTITY_MISSING_REASON: &str = "Set your name and email";
pub const UNDO_COMMIT_JOB_LABEL: &str = "undo commit";

/// Block choices remembered for undo, per repository.
pub const MAX_CONFLICT_UNDO: usize = 50;

/// Shelf discards remembered for undo, per repository.
pub const MAX_SHELF_UNDO: usize = 20;

/// Discards remembered for undo, per repository.
pub const MAX_DISCARD_UNDO: usize = 20;

/// Summary reads running at once, so Home leaves workers for the open tabs.
pub const SUMMARY_JOBS: usize = 2;

/// Activity reads running at once, for the same reason.
pub const ACTIVITY_JOBS: usize = 2;

/// Label of tag pushes (branch pushes use [`PUSH_JOB_LABEL`]).
pub const PUSH_TAG_JOB_LABEL: &str = "push tag";

/// The first auto-fetch of a repository waits this long after it opened
/// (or the interval, if shorter), so opening many tabs does not stampede.
const AUTO_FETCH_FIRST_DELAY: Duration = Duration::from_secs(5);

/// How long quitting waits for reads and the watcher: enough for a cancelled
/// git process to be killed and its pipes to close.
const QUIT_GRACE: Duration = Duration::from_millis(500);

/// Label of the question whether the connection is metered, asked before
/// an auto-fetch (see [`crate::metered`]).
pub const METERED_CHECK_JOB_LABEL: &str = "metered check";

/// An answer to [`METERED_CHECK_JOB_LABEL`] serves auto-fetches this long.
const METERED_FRESH: Duration = Duration::from_secs(30);

/// While the connection is metered, auto-fetch asks again this often (or
/// at the interval, if shorter), so leaving a hotspot fetches soon.
const METERED_RECHECK: Duration = Duration::from_secs(60);

/// Jobs that can leave the repository changed even when they fail (a
/// conflicted pull, a checkout whose stashed changes did not re-apply).
const REFRESH_ON_FAILURE: &[&str] = &[
    crate::ops::RESTORE_SHELF_IN_WORKTREE_JOB_LABEL,
    CHECKOUT_JOB_LABEL,
    RESTORE_FROM_JOB_LABEL,
    DELETE_BRANCH_JOB_LABEL,
    DELETE_REMOTE_BRANCH_JOB_LABEL,
    UNDO_BRANCH_DELETE_JOB_LABEL,
    CLEANUP_JOB_LABEL,
    UNDO_CLEANUP_JOB_LABEL,
    LAND_JOB_LABEL,
    UNDO_LAND_JOB_LABEL,
    PULL_JOB_LABEL,
    "cherry-pick",
    "abort",
    MERGE_JOB_LABEL,
    REBASE_JOB_LABEL,
    UNDO_REBASE_JOB_LABEL,
    EDIT_HISTORY_JOB_LABEL,
    CONTINUE_JOB_LABEL,
    SKIP_JOB_LABEL,
    RESOLVE_JOB_LABEL,
    UNDO_RESOLVE_JOB_LABEL,
    REOPEN_JOB_LABEL,
    UNDO_COMMIT_JOB_LABEL,
    RESTORE_SHELF_JOB_LABEL,
    RESTORE_SHELF_FILE_JOB_LABEL,
    DISCARD_SHELF_FILE_JOB_LABEL,
    UNDO_SHELF_DISCARD_JOB_LABEL,
    RESTORE_ENDINGS_JOB_LABEL,
    RESTORE_BOM_JOB_LABEL,
    IGNORE_JOB_LABEL,
    UNDO_IGNORE_JOB_LABEL,
    REMOVE_IGNORE_RULE_JOB_LABEL,
    UNTRACK_IGNORED_JOB_LABEL,
    STOP_IGNORING_JOB_LABEL,
    HIDE_EDITS_JOB_LABEL,
    SHOW_EDITS_JOB_LABEL,
];

/// The jobs that may ask the user for a sign-in, passphrase or a new
/// host's trust (docs/ASKPASS.md): what the user starts that reaches a
/// remote, and what makes commits git may sign with an SSH key. Every other
/// job (auto-fetch, checks, previews, refreshes) answers from memory only.
const PROMPTING_LABELS: &[&str] = &[
    FETCH_JOB_LABEL,
    PULL_JOB_LABEL,
    PUSH_JOB_LABEL,
    PUSH_TAG_JOB_LABEL,
    tags::PUSH_TAGS_JOB_LABEL,
    tags::FETCH_TAG_JOB_LABEL,
    tags::DELETE_REMOTE_TAG_JOB_LABEL,
    branch_delete::DELETE_REMOTE_BRANCH_JOB_LABEL,
    cleanup::CLEANUP_JOB_LABEL,
    cleanup::UNDO_CLEANUP_JOB_LABEL,
    land::LAND_JOB_LABEL,
    land::UNDO_LAND_JOB_LABEL,
    // RefOp labels: deleting a branch or tag can delete it on a remote too,
    // and an annotated tag is signed when tag.gpgSign is on.
    "delete branch",
    "delete tag",
    "create tag",
    push_branches::PUSH_BRANCHES_JOB_LABEL,
    stack::PUSH_STACK_JOB_LABEL,
    remotes::ADD_REMOTE_JOB_LABEL,
    crate::ops::NEW_TASK_JOB_LABEL,
    CLONE_REPOSITORY_JOB_LABEL,
    COMMIT_JOB_LABEL,
    MERGE_JOB_LABEL,
    CHERRY_PICK_JOB_LABEL,
    "revert",
    REBASE_JOB_LABEL,
    EDIT_HISTORY_JOB_LABEL,
    CONTINUE_JOB_LABEL,
    SKIP_JOB_LABEL,
    restack::RESTACK_JOB_LABEL,
    restack::CONTINUE_RESTACK_JOB_LABEL,
    crate::apply_patch::APPLY_PATCH_JOB_LABEL,
];

/// Whether the job labelled `label` may ask the user (see [`PROMPTING_LABELS`]).
fn prompt_mode(label: &str) -> ScopeMode {
    if PROMPTING_LABELS.contains(&label) {
        ScopeMode::Interactive
    } else {
        ScopeMode::MemoryOnly
    }
}

/// How reads are scheduled (see [`JobScheduler::set_policy`]): what the
/// user is looking at or waiting for first, then refreshes, then work nobody
/// waits on. The shown worktree's go first (see [`JobScheduler::set_shown`]).
/// Superseding reads replace an older read of the same kind. The history load
/// sets its own (Interactive: only a history on screen loads).
fn job_policy(label: &str) -> Option<(JobPriority, bool)> {
    use JobPriority::{Background, Interactive, Normal};
    let policy = match label {
        DIFF_JOB_LABEL
        | COMMIT_DIFF_JOB_LABEL
        | COMPARE_JOB_LABEL
        | COMPARE_COMMIT_JOB_LABEL
        | COMPARE_DIFF_JOB_LABEL
        | FILE_COMMIT_JOB_LABEL
        | BLAME_COMMIT_JOB_LABEL
        | COMMIT_DETAILS_JOB_LABEL
        | MERGE_PREVIEW_JOB_LABEL
        | REBASE_CHECK_JOB_LABEL
        | PICK_CHECK_JOB_LABEL
        | FIND_REVISION_JOB_LABEL
        | LOCATE_FILE_JOB_LABEL
        | IGNORE_PREVIEW_JOB_LABEL => (Interactive, true),
        // Each view has its own.
        DEFINITIONS_JOB_LABEL => (Interactive, false),
        OPEN_JOB_LABEL
        | OLD_FILE_JOB_LABEL
        | LINE_STATES_JOB_LABEL
        | CONFLICT_JOB_LABEL
        | VERSION_JOB_LABEL
        | MARKDOWN_IMAGES_JOB_LABEL
        | IMAGE_SIDES_JOB_LABEL
        | HEAD_MESSAGE_JOB_LABEL
        | COMMIT_TEMPLATE_JOB_LABEL
        | RECENT_COMMITS_JOB_LABEL
        | SHELF_FILES_JOB_LABEL
        | LOCATION_JOB_LABEL
        | DEFAULT_BRANCH_JOB_LABEL
        | CLEANUP_SCAN_JOB_LABEL
        | FETCH_JOB_LABEL
        | BLAME_VERSION_JOB_LABEL
        // Superseded within its view alone (`LineHistoryState::read`).
        | LINE_HISTORY_JOB_LABEL
        | BRANCH_DELETE_INFO_JOB_LABEL => (Interactive, false),
        HEAD_INFO_JOB_LABEL
        | CONFLICT_SCAN_JOB_LABEL
        | FILE_STATS_JOB_LABEL
        | PAGE_COUNTS_JOB_LABEL
        | LOCAL_ONLY_JOB_LABEL => (Normal, true),
        ENDINGS_SCAN_JOB_LABEL
        | GENERATED_SCAN_JOB_LABEL
        | FINISHED_SCAN_JOB_LABEL
        | fetch_times::FETCH_TIMES_JOB_LABEL => (Background, true),
        SEARCH_JOB_LABEL
        | PASS_JOB_LABEL
        | FILTER_JOB_LABEL
        | TRACKED_PATHS_JOB_LABEL
        | HOST_STAMP_JOB_LABEL
        | FILE_NAMED_JOB_LABEL => (Normal, false),
        SUMMARY_JOB_LABEL
        | HOME_WORKTREES_JOB_LABEL
        | ACTIVITY_JOB_LABEL
        | AUTO_FETCH_JOB_LABEL
        | METERED_CHECK_JOB_LABEL
        | CLEANUP_SIZE_JOB_LABEL => (Background, false),
        _ => return None,
    };
    Some(policy)
}

/// Opens when the fetch job holding its [`FetchGateOpener`] ends, run or
/// dropped unrun: a fetch that replaces it never runs beside it (two
/// fetches would fight over the ref locks).
#[derive(Default)]
struct FetchGate {
    done: Mutex<bool>,
    opened: Condvar,
}

impl FetchGate {
    /// Waits until the gate opens or `cancel` is cancelled.
    fn wait(&self, cancel: &CancelToken) {
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        while !*done && !cancel.is_cancelled() {
            done = self
                .opened
                .wait_timeout(done, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

struct FetchGateOpener(Arc<FetchGate>);

impl Drop for FetchGateOpener {
    fn drop(&mut self) {
        *self.0.done.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.0.opened.notify_all();
    }
}

/// A graph reload waits this long after the last ref or HEAD change, so a
/// commit (which changes both) reloads once.
const GRAPH_RELOAD_DELAY: Duration = Duration::from_millis(150);

/// While a refs refresh is still on its way, the reload waits for it
/// (under load it can land well after the status), but never longer than this.
const GRAPH_RELOAD_MAX_HOLD: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobState {
    Started,
    Progress(Progress),
    Finished(Option<GitError>),
    Cancelled,
}

/// What changed since the last [`Runtime::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeEvent {
    /// A job the user started asks for a sign-in, passphrase or a new
    /// host's trust (docs/ASKPASS.md); answer with [`Runtime::answer_prompt`].
    PromptAsked {
        prompt: PromptRequest,
    },
    /// The prompt was answered, cancelled, or every run waiting on it stopped.
    PromptClosed {
        id: u64,
    },
    Opened {
        repo: PathBuf,
    },
    OpenFailed {
        repo: PathBuf,
        error: GitError,
    },
    Updated {
        repo: PathBuf,
        kind: RefreshKind,
    },
    RefreshFailed {
        repo: PathBuf,
        kind: RefreshKind,
        error: GitError,
    },
    /// A new graph load replaced the previous one (refs or HEAD moved).
    GraphReset {
        repo: PathBuf,
    },
    /// A reload behind the shown graph started or ended without replacing it
    /// (see [`RepoState::graph_reloading`]).
    GraphReloading {
        repo: PathBuf,
    },
    /// The refreshes queued or running changed, or the file a held status
    /// waits for (see [`RepoState::refreshing`], [`RepoState::held_file`]).
    Refreshing {
        repo: PathBuf,
    },
    /// The history search found more matches, progressed, finished, or
    /// was replaced (a new query or a graph reload).
    SearchChanged {
        repo: PathBuf,
    },
    /// The commit selection changed (picks, or reseeding after a status).
    SelectionChanged {
        repo: PathBuf,
    },
    /// A host's All files mode was switched, its list changed, or its
    /// rows or collapsed cards changed (a stream file's own diff changing
    /// is [`RuntimeEvent::DiffChanged`] with [`DiffSlot::Stream`]).
    StreamChanged {
        repo: PathBuf,
        host: StreamHost,
    },
    /// A host's All files Find count progressed, finished or restarted.
    StreamFindChanged {
        repo: PathBuf,
        host: StreamHost,
    },
    /// A selected diff loaded or failed.
    DiffChanged {
        repo: PathBuf,
        slot: DiffSlot,
    },
    /// The files with unsaved edits, or which of them changed on disk, are
    /// others now ([`RepoState::unsaved_files`]).
    UnsavedFilesChanged {
        repo: PathBuf,
    },
    /// A save of edited files (or Edit → Undo of one, `undone`) left some
    /// as they are on disk; it wrote the `written` others. Comes before the
    /// job's end, for files still loading as soon as the save is asked for.
    FilesLeft {
        repo: PathBuf,
        undone: bool,
        written: usize,
        files: Vec<LeftFile>,
    },
    /// Undo job `job` took a discard back, but left `files`: edits made
    /// since clash with the old lines ([`Runtime::restore_left`] writes them
    /// all the same). It wrote the `written` others. Comes before the job's
    /// end.
    DiscardLeft {
        repo: PathBuf,
        job: JobId,
        written: usize,
        files: Vec<PathBuf>,
    },
    /// A call was refused, nothing started: these unsaved edits would have
    /// been written over ([`Runtime::unsaved_in_reach`]).
    UnsavedInTheWay {
        repo: PathBuf,
        files: Vec<InTheWay>,
    },
    /// The commit requested with [`Runtime::load_commit`] loaded.
    CommitLoaded {
        repo: PathBuf,
    },
    /// The comparison opened with [`Runtime::open_compare`] loaded or failed.
    CompareChanged {
        repo: PathBuf,
    },
    /// The file history opened with [`Runtime::open_file_history`] has more
    /// rows, ended, failed, was reloaded, or its Uncommitted changes row
    /// came or went.
    FileHistoryChanged {
        repo: PathBuf,
    },
    /// The blame started with [`Runtime::blame_file_version`] has its text
    /// or more lines, ended, failed, ran again, or its focused commit
    /// changed or loaded.
    BlameChanged {
        repo: PathBuf,
    },
    /// The search started with [`Runtime::search_repo`] has more lines,
    /// ended, failed, ran again, or its selection or folded files changed.
    RepoSearchChanged {
        repo: PathBuf,
    },
    /// The file previewed beside the search results was read (again).
    RepoSearchPreviewChanged {
        repo: PathBuf,
    },
    /// The branch or tag searched is gone (`name`, as shown): the search is
    /// the working copy's now, its results behind the ones shown until read.
    RepoSearchVersionLost {
        repo: PathBuf,
        name: String,
    },
    /// The Files view's rows, or whether they are loading, changed.
    FilesTreeChanged {
        repo: PathBuf,
    },
    /// The Files view's version or tabs changed, or a version is being
    /// resolved. Its open file is [`DiffSlot::Files`]'s
    /// [`RuntimeEvent::DiffChanged`].
    FilesViewChanged {
        repo: PathBuf,
    },
    /// The branch, tag or commit the Files view read is gone (`name`, as
    /// shown): it reads the working copy now.
    FilesVersionLost {
        repo: PathBuf,
        name: String,
    },
    /// The version asked for with [`Runtime::set_files_version`] names no
    /// commit (`error`: git failed to tell); the view stays as it was.
    FilesVersionFailed {
        repo: PathBuf,
        spec: String,
        error: Option<GitError>,
    },
    /// The line history opened in `view` with [`Runtime::open_line_history`]
    /// started, was read (again), failed or was cancelled.
    LineHistoryChanged {
        repo: PathBuf,
        view: String,
    },
    /// The definitions looked up with [`Runtime::find_definitions`] started
    /// loading, were found, failed, or another lookup or definition shows.
    DefinitionsChanged {
        repo: PathBuf,
        view: String,
    },
    /// What [`Runtime::blame_before`] found: the version of the file the
    /// line came from, `None` when the history has none.
    BlameVersionFound {
        repo: PathBuf,
        oid: Option<String>,
    },
    /// The worktree folder of this repository is gone; refreshes stop.
    Missing {
        repo: PathBuf,
    },
    /// What [`Runtime::load_cleanup`] looked for arrived (nothing when the
    /// scan failed).
    CleanupLoaded {
        repo: PathBuf,
    },
    /// One of its folders was measured ([`RepoState::cleanup_size`]).
    CleanupSized {
        repo: PathBuf,
    },
    /// The files of a shelf, requested with [`Runtime::load_shelf_files`].
    ShelfLoaded {
        repo: PathBuf,
        oid: String,
    },
    /// The lines of a file list's page were counted
    /// ([`Runtime::load_page_counts`]).
    PageCounted {
        repo: PathBuf,
        list: crate::file_tree::TreeList,
    },
    ShelfReplaced {
        repo: PathBuf,
        old_oid: String,
        new_oid: Option<String>,
    },
    /// The HEAD commit's message, requested with [`Runtime::load_head_message`].
    HeadMessage {
        repo: PathBuf,
        message: String,
    },
    /// The commit message template, requested with
    /// [`Runtime::load_commit_template`]; `None` when there is none.
    CommitTemplate {
        repo: PathBuf,
        template: Option<String>,
    },
    /// HEAD's newest commits, `(hash, subject, author)`, requested with
    /// [`Runtime::load_recent_commits`] (none after a failed read).
    RecentCommits {
        repo: PathBuf,
        commits: Vec<(String, String, String)>,
    },
    /// What [`Runtime::find_revision`]'s job found: the commit its revision
    /// names, `None` when git knows none, or why git could not tell. Nothing
    /// is sent for a cancelled lookup.
    RevisionFound {
        repo: PathBuf,
        job: JobId,
        found: Result<Option<FoundCommit>, GitError>,
    },
    /// What [`Runtime::locate_file`]'s job found, or why git could not tell.
    /// Nothing is sent for a cancelled lookup.
    FileLocated {
        repo: PathBuf,
        job: JobId,
        found: Result<LocatedFile, GitError>,
    },
    /// Progress of jobs other than refreshes and diff loads (graph loads, writes).
    Job {
        repo: PathBuf,
        job: JobId,
        label: String,
        state: JobState,
    },
    /// The merge preview requested with [`Runtime::load_merge_preview`].
    MergePreviewLoaded {
        repo: PathBuf,
        target: String,
    },
    /// The rebase check requested with [`Runtime::load_rebase_check`].
    RebaseCheckLoaded {
        repo: PathBuf,
        target: String,
    },
    /// The cherry-pick check requested with [`Runtime::load_pick_check`].
    PickCheckLoaded {
        repo: PathBuf,
    },
    /// The check requested with [`Runtime::load_arrange_check`] (none when
    /// it failed: the edit then runs unchecked).
    ArrangeCheckLoaded {
        repo: PathBuf,
    },
    /// The check requested with [`Runtime::load_absorb_check`] (see
    /// `RepoState::absorb_check_error` when it failed).
    AbsorbCheckLoaded {
        repo: PathBuf,
    },
    /// The check requested with [`Runtime::load_patch_check`] (see
    /// `RepoState::patch_check_error` when it failed).
    PatchCheckLoaded {
        repo: PathBuf,
    },
    /// The check requested with [`Runtime::load_fold_in_check`] (none when
    /// it failed: Fold in then runs unchecked).
    FoldInCheckLoaded {
        repo: PathBuf,
    },
    /// The check requested with [`Runtime::load_reset_check`] (none when it
    /// failed).
    ResetCheckLoaded {
        repo: PathBuf,
        target: String,
    },
    /// The delete info of job `job`, from [`Runtime::load_branch_delete_info`]
    /// (still `checked: false` when the check failed).
    BranchDeleteInfoLoaded {
        repo: PathBuf,
        job: JobId,
    },
    /// The info of job `job`, from [`Runtime::load_worktree_delete_info`]
    /// (none when the check failed).
    WorktreeDeleteInfoLoaded {
        repo: PathBuf,
        job: JobId,
    },
    /// The preview of job `job`, from [`Runtime::load_ignore_preview`].
    IgnorePreviewLoaded {
        repo: PathBuf,
        job: JobId,
    },
    /// The ignore files and their lines of load `job`, before git's checks
    /// ([`Runtime::load_ignore_rules`]).
    IgnoreLinesLoaded {
        repo: PathBuf,
        job: JobId,
    },
    /// The ignore rules of job `job`, from [`Runtime::load_ignore_rules`]
    /// (and reloaded with each status while something shows them).
    IgnoreRulesLoaded {
        repo: PathBuf,
        job: JobId,
    },
    /// The undo strip's commit, the commits HEAD lacks or the branches that
    /// have them changed.
    HeadInfoChanged {
        repo: PathBuf,
    },
    /// Who `repo` commits as changed ([`RepoState::commit_identity`]).
    IdentityChanged {
        repo: PathBuf,
    },
    /// [`Runtime::load_identities`] finished.
    IdentitiesLoaded,
    /// A commit profiles job (Use as global, removing a profile, clearing
    /// folder overrides) finished; [`Runtime::undo_profiles`] with `undo`
    /// puts back what it changed.
    ProfileUndo {
        job: JobId,
        undo: Box<crate::profiles::ProfileUndo>,
    },
    /// [`Runtime::load_signing_keys`] finished.
    SigningKeysLoaded,
    /// [`Runtime::load_tags`] finished ([`RepoState::tag_rows`]).
    TagsLoaded {
        repo: PathBuf,
    },
    /// [`Runtime::load_oplog`] finished ([`RepoState::oplog`]).
    OpLogLoaded {
        repo: PathBuf,
    },
    /// The plan [`Runtime::load_restore_plan`] asked for arrived
    /// ([`RepoState::restore_plan`], none when it failed).
    RestorePlanLoaded {
        repo: PathBuf,
        entry: u64,
    },
    /// A commit was undone; its message goes back into the commit box.
    CommitUndone {
        repo: PathBuf,
        message: String,
    },
    /// The Git log changed ([`Runtime::action_log`]).
    CommandsLogged,
    /// A fetch, pull or push found the remote unreachable, or reached it
    /// again ([`RepoState::unreachable_host`]).
    RemoteReach {
        repo: PathBuf,
    },
    /// A remote was fetched since the times last read
    /// ([`RepoState::last_fetch`]).
    FetchTimes {
        repo: PathBuf,
    },
    /// Auto-fetch started or stopped waiting for a metered connection to
    /// end ([`Runtime::auto_fetch_paused`]).
    AutoFetchPaused {
        paused: bool,
    },
    /// The repository library changed; `error` when saving it failed.
    /// Folded files groups changed: the lists' rows (Changes, the commit's
    /// files, Compare) were rebuilt.
    FoldedChanged {
        repo: PathBuf,
    },
    /// `list` switched between a folder tree and a flat list
    /// ([`Runtime::set_list_tree`]): its rows were rebuilt.
    FileTreeChanged {
        repo: PathBuf,
        list: crate::file_tree::TreeList,
    },
    LibraryChanged {
        error: Option<String>,
    },
    /// The summary of `repo` requested with [`Runtime::load_summaries`] arrived.
    SummaryLoaded {
        repo: PathBuf,
    },
    /// Linked worktrees of library entry `repo` were listed or read again
    /// ([`Runtime::home_worktrees`]).
    HomeWorktreesChanged {
        repo: PathBuf,
    },
    /// [`Runtime::missing_repos`] is ready.
    MissingReposLoaded,
    /// The activity of `repo` asked for with [`Runtime::load_activity`]
    /// arrived.
    ActivityLoaded {
        repo: PathBuf,
    },
    /// A profile picture asked for with [`Runtime::request_avatar`] arrived
    /// or went away (`email` normalized).
    AvatarChanged {
        email: String,
    },
    /// The file [`Runtime::open_version`] asked for: where it is, or why it
    /// could not be read.
    VersionReady {
        repo: PathBuf,
        job: JobId,
        result: Result<PathBuf, GitError>,
    },
    /// The copies of files on SSH hosts with something unsent changed
    /// ([`Runtime::host_copies`]).
    HostCopiesChanged,
    /// Copies were sent late, written over a host's file or given up.
    HostCopiesDone(Box<CopiesDone>),
    /// The apps of a file type asked for with [`Runtime::request_apps`]
    /// arrived ([`Runtime::apps`]); `extension` is its [`app_type_key`].
    AppsLoaded {
        extension: String,
    },
    /// Opening a file with an app (or Other app…) failed.
    OpenWithFailed {
        error: String,
    },
}

/// What the commit box does, after the operation in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitMode {
    Normal,
    /// Commits the merge: the index as it is, checkboxes locked.
    Merge,
    /// Commits the cherry-pick (or revert) the same way.
    CherryPick,
    /// A rebase goes on from the banner; the commit box waits.
    Rebase,
}

impl CommitMode {
    pub fn id(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Merge => "merge",
            Self::CherryPick => "cherry_pick",
            Self::Rebase => "rebase",
        }
    }

    /// The checkboxes show the index and cannot change.
    pub fn locks_picks(self) -> bool {
        matches!(self, Self::Merge | Self::CherryPick)
    }
}

/// A conflicted file shown in the Changes view (instead of a diff).
#[derive(Debug, Clone)]
pub struct ConflictState {
    path: PathBuf,
    kind: ConflictKind,
    generation: u64,
    loading: bool,
    /// The running load.
    job: Option<JobId>,
    file: Option<ConflictFile>,
    layout: ConflictLayout,
    error: Option<GitError>,
    /// Ours and theirs of a conflicted image.
    images: Option<ImageSides>,
    /// How the file's text is coloured.
    syntax: Syntax,
    /// Hash of the file's content (see [`content_hash`]), a text file's.
    content: Option<u64>,
    /// Hash of the file's bytes, text or not, once read.
    file_hash: Option<u64>,
    /// The state each line of the file starts in, and the content hash it
    /// was found for.
    states: Option<(u64, Arc<LineStates>)>,
    /// The content hash the running states job is for.
    states_job: Option<(JobId, u64)>,
    /// A conflict without blocks shows the changed side's diff (in the
    /// Changes diff slot) instead of its card.
    changes: bool,
    /// The repository's `writes_done` when the running load started.
    writes_seen: u64,
    /// Find's last matches in its rows (cleared on each relayout).
    found: FoundCache,
}

impl ConflictState {
    fn new(path: PathBuf, kind: ConflictKind) -> Self {
        Self {
            path,
            kind,
            generation: 0,
            loading: false,
            job: None,
            file: None,
            layout: ConflictLayout::default(),
            error: None,
            images: None,
            syntax: Syntax::plain(),
            content: None,
            file_hash: None,
            states: None,
            states_job: None,
            changes: false,
            writes_seen: 0,
            found: FoundCache::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How the file's text is coloured (plain until it is read).
    pub fn syntax(&self) -> Syntax {
        self.syntax
    }

    /// The line states of the file shown, when they were found for it.
    fn current_states(&self) -> Option<&LineStates> {
        let (hash, states) = self.states.as_ref()?;
        (Some(*hash) == self.content).then_some(states.as_ref())
    }

    /// The line states of the file, once found for its current content.
    pub fn line_states(&self) -> Option<&LineStates> {
        self.current_states()
    }

    /// Whether the line states of the file shown are known yet.
    pub fn states_status(&self) -> StatesStatus {
        if self.syntax.language.is_none() || self.content.is_none() {
            StatesStatus::None
        } else if self.current_states().is_some() {
            StatesStatus::Ready
        } else {
            StatesStatus::Loading
        }
    }

    /// The state line `index` of the file starts in (the start until the
    /// states are known).
    pub fn state_before(&self, index: usize) -> LineState {
        self.current_states()
            .map_or_else(LineState::default, |s| s.before(index))
    }

    /// Ours (`old`) and theirs (`new`) of a conflicted image, once read.
    pub fn images(&self) -> Option<&ImageSides> {
        self.images.as_ref()
    }

    pub fn kind(&self) -> ConflictKind {
        self.file.as_ref().map_or(self.kind, |f| f.kind)
    }

    /// The stage (2 ours, 3 theirs) of the side that has the file of a
    /// conflict without blocks where one side deleted or lacks it.
    fn changed_stage(&self) -> Option<u8> {
        match self.kind {
            ConflictKind::ModifyDelete { deleted_by_us } => Some(if deleted_by_us { 3 } else { 2 }),
            ConflictKind::AddedByOne { by_us } => Some(if by_us { 2 } else { 3 }),
            _ => None,
        }
    }

    /// About how many bytes it keeps (for a stream's budget).
    fn approx_bytes(&self) -> usize {
        let file = self.file.as_ref().map_or(0, |f| f.content.len() * 2);
        let side = |side: &image::SideImage| match side {
            image::SideImage::Loaded { bytes, .. } => bytes.len(),
            _ => 0,
        };
        let images = self
            .images
            .as_ref()
            .map_or(0, |i| side(&i.old) + side(&i.new));
        file + images + 256
    }

    /// Hash of the file's bytes, once read (text or not).
    fn content_of_file(&self) -> Option<u64> {
        self.file_hash
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn file(&self) -> Option<&ConflictFile> {
        self.file.as_ref()
    }

    pub fn layout(&self) -> &ConflictLayout {
        &self.layout
    }

    pub fn error(&self) -> Option<&GitError> {
        self.error.as_ref()
    }

    /// Whether it shows the changed side's diff (a conflict without
    /// blocks), not its card.
    pub fn shows_changes(&self) -> bool {
        self.changes
    }

    fn relayout(&mut self, show_base: bool) {
        self.found.clear();
        self.layout = self
            .file
            .as_ref()
            .map(|f| ConflictLayout::build(f, show_base))
            .unwrap_or_default();
        self.syntax = self
            .file
            .as_ref()
            .map_or_else(Syntax::plain, |f| conflict_syntax(&self.path, f));
        self.file_hash = self.file.as_ref().map(|f| content_hash(&f.content));
        self.content = self
            .file
            .as_ref()
            .filter(|f| f.kind.is_text())
            .and(self.file_hash);
    }
}

fn content_hash(content: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// The block choices made in a conflicted file, shared by every view of it
/// (One file's resolver and its All files card), so a view loaded again
/// keeps them. Kept while the file is unmerged or a choice of it can be
/// undone, and until the operation ends.
#[derive(Debug, Clone, Default)]
struct ChoiceHistory {
    /// Line ranges the choices wrote, for the green marks.
    resolved: Vec<Range<usize>>,
    /// `resolved` before each choice, newest last, for undo.
    before: Vec<Vec<Range<usize>>>,
    /// Hash of the content `resolved` belongs to: a view of other content
    /// (the file edited since) shows no marks.
    content: Option<u64>,
}

/// A block choice that can be undone: the file before and after it.
#[derive(Debug, Clone)]
struct ConflictUndo {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
}

/// A block choice being undone, to put back should the undo fail.
#[derive(Debug, Clone)]
struct ConflictUndoing {
    /// The undo's job.
    job: JobId,
    /// The job that pushed the entry (see [`UndoOrder`]).
    pushed_by: Option<JobId>,
    undo: ConflictUndo,
    /// The file's choices before the undo.
    choices: Option<ChoiceHistory>,
}

/// Cached state of one open repository.
pub struct RepoState {
    key: PathBuf,
    toplevel: Option<PathBuf>,
    paths: Option<RepoPaths>,
    status: Option<RepoStatus>,
    refs: Option<Vec<Ref>>,
    remotes: Option<Vec<String>>,
    remote_list: Option<Vec<Remote>>,
    worktrees: Option<Vec<Worktree>>,
    stashes: Option<Vec<StashEntry>>,
    shelves: Vec<Shelf>,
    /// Files of shelves, by commit (a shelf's content never changes).
    shelf_files: HashMap<String, Vec<ShelfFile>>,
    /// Discarded shelves and shelf files, newest last, for undo.
    dropped_shelves: Vec<ShelfChange>,
    operation: Option<Operation>,
    operation_details: Option<OperationDetails>,
    /// The conflicted file selected in the Changes view.
    conflict: Option<ConflictState>,
    conflict_show_base: bool,
    /// Files whose conflicts were resolved (resolve-undo).
    resolved: Vec<PathBuf>,
    /// Block choices, newest last, for undo.
    conflict_undo: Vec<ConflictUndo>,
    /// The block choices whose undo is queued or running.
    conflict_undoing: Vec<ConflictUndoing>,
    /// The block choices of each conflicted file (see [`ChoiceHistory`]).
    choices: HashMap<PathBuf, ChoiceHistory>,
    /// How many write jobs of the repository have ended: a conflicted
    /// file's read that one ended beside may hold the file from before it.
    writes_done: u64,
    merge_preview: Option<MergePreview>,
    /// What it merges and into which branch (empty: HEAD).
    merge_preview_requested: Option<(String, String)>,
    rebase_check: Option<RebaseCheck>,
    rebase_check_requested: Option<String>,
    pick_check: Option<PickCheck>,
    pick_check_requested: Option<Vec<String>>,
    /// The last rebase made here, for the undo strip.
    last_rebase: Option<RebaseUndo>,
    /// The last merge started here, for [`Runtime::merged_branch`].
    merge_run: Option<merged_branch::MergeRun>,
    head_info: HeadInfo,
    /// Who this worktree commits as: `None` until read, `Some(None)` when
    /// git has no name and email.
    identity: Option<Option<crate::identity::CommitIdentity>>,
    /// The newest identity read applied: an older one finishing later is
    /// stale (it may predate a profile link or identity write).
    identity_read: JobId,
    labels: HashMap<String, Vec<RefLabel>>,
    changes: ChangeList,
    change_filter: ChangeFilter,
    /// The Folded files groups of this repository (see [`folded`]).
    fold: Arc<crate::folded::FoldRules>,
    /// Which counts each file's diff header shows (`config.change_counts`).
    counts: Arc<crate::diff::counts::CountRules>,
    /// The files the working copy's attributes mark generated.
    generated: Arc<crate::folded::Generated>,
    /// What the last attributes read saw (see [`folded::generated_inputs`]).
    generated_inputs: Option<u64>,
    /// The groups opened in each list, for this session.
    fold_open: crate::folded::OpenGroups,
    /// The loaded commit's files, with its folded groups.
    commit_rows: crate::folded::FoldedRows,
    /// Which lists show as a folder tree (the config's, see [`file_tree`]).
    tree_modes: crate::file_tree::TreeModes,
    /// The folders closed in each list, for this session.
    tree_closed: crate::file_tree::TreeClosed,
    /// The loaded commit's files as shown (a tree in tree mode).
    commit_tree: crate::file_tree::FileTree,
    /// Each loaded shelf's files as shown.
    shelf_trees: HashMap<String, crate::file_tree::FileTree>,
    /// The line counts of Changes' and a shelf's files (see [`PageOf`]).
    page_counts: PageCounts,
    selection: Selection,
    amend: Option<AmendSession>,
    /// [`Selection::line_states`] of the Changes diff, per line.
    diff_picks: Vec<PickState>,
    worktree_badges: HashMap<PathBuf, Badge>,
    diff: Option<DiffState>,
    /// The files being edited (see [`draft`]).
    drafts: Drafts,
    save_undos: SaveUndos,
    /// Undos of copies of this host's files ([`host_copies`]).
    host_copy_undo: Vec<JobId>,
    commit: Option<CommitDetails>,
    commit_requested: Option<String>,
    commit_diff: Option<DiffState>,
    /// All files mode of History, Compare and the shelf preview (see
    /// [`stream`]).
    streams: Streams,
    compare: Option<CompareState>,
    compare_diff: Option<DiffState>,
    file_history: Option<FileHistoryState>,
    /// By the view whose panel shows it.
    line_histories: BTreeMap<String, LineHistoryState>,
    /// By view: the lookup shown last, those Back returns to before it.
    definitions: HashMap<String, Vec<DefinitionsState>>,
    blame: Option<BlameState>,
    /// What each diff and the blame find (see [`find`]).
    finds: Finds,
    repo_search: Option<RepoSearch>,
    files_view: Option<Box<FilesView>>,
    /// Backups of recent discards (and applied patches), newest last.
    discards: Vec<DiscardBackup>,
    /// The files undone discards left, newest last.
    left: Vec<discard_undo::Left>,
    /// The unsaved edits those discards dropped.
    asides: draft::Asides,
    /// Apply patch's check.
    apply_patch: ApplyPatchState,
    /// The order the file-level undos above were pushed in (Edit → Undo).
    undo_order: UndoOrder,
    /// Modified files whose only unstaged changes are line endings or the
    /// final newline (the line-endings scan after each status).
    endings_only: HashSet<PathBuf>,
    /// Diffs whose whitespace changes were asked for while whitespace is
    /// ignored (Show changes on their card), for this session; kept with
    /// `ignore_whitespace` off.
    whitespace_shown: HashSet<DiffTarget>,
    /// What the last line-endings scan read (see [`endings_inputs`]).
    endings_inputs: Option<u64>,
    /// The commit groups' diff check in flight (see [`commit_groups`]).
    group_diffs_job: Option<JobId>,
    /// The commit group view shown, line counts and deleted groups.
    group_views: commit_groups::Views,
    /// Runs of commit groups made here, for their undo.
    group_runs: commit_groups::GroupRuns,
    history_scope: crate::graph::HistoryScope,
    graph: Option<GraphLoader>,
    /// A reload running while `graph` stays shown; it replaces `graph` once
    /// done (unless it found nothing new).
    next_graph: Option<GraphLoader>,
    /// Whether the History view shows this repository. Reloads of a hidden
    /// history wait until it is shown.
    history_visible: bool,
    /// Refreshes queued or running, as last reported.
    refreshing: RefreshSet,
    /// The tracked file still being written that the status refresh waits
    /// for (`watch::BUSY_HOLD`), as last reported.
    held_file: Option<PathBuf>,
    /// Refresh kinds that have landed at least once.
    loaded: RefreshSet,
    /// The newest refresh job of each kind that landed (by `RefreshKind as
    /// usize`; see [`RepoState::refresh_overtaken`]).
    landed_refreshes: [JobId; RefreshKind::ALL.len()],
    graph_dirty_since: Option<Instant>,
    /// HEAD or the refs moved since `head_info` was read. It reloads with
    /// the same delay as the graph, even while the history is hidden (the
    /// undo strip and amend use it).
    head_info_stale: bool,
    /// How it learns about changes, and its polling (see [`polling`]).
    poll: Poll,
    host_stamps: host_stamps::HostStamps,
    /// The history search's query (empty for none) and its search of `graph`.
    search_query: HistoryQuery,
    search: Option<CommitSearch>,
    /// `(version, done)` of the search when last reported.
    search_reported: (u64, bool),
    /// The search's matches alone, while History shows only them.
    history_filter: history_filter::HistoryFilterState,
    /// The branches of the commits HEAD lacks (see [`outside_head`]).
    outside_head: outside_head::OutsideHeadState,
    /// The error of a failed history search that is running again, until it
    /// is done.
    search_retried: Option<String>,
    open_error: Option<GitError>,
    /// The job resolving the worktree ([`OPEN_JOB_LABEL`]), queued or running.
    open_job: Option<JobId>,
    /// When that job last failed.
    open_failed_at: Option<Instant>,
    /// The fetch running or queued (manual or automatic), if any.
    fetch_job: Option<JobId>,
    /// Whether that fetch is an auto-fetch (a fetch the user starts
    /// replaces it: auto-fetch never asks for a sign-in).
    fetch_auto: bool,
    /// Opens once that fetch's job has ended (run or dropped).
    fetch_gate: Option<Arc<FetchGate>>,
    next_auto_fetch: Option<Instant>,
    /// The last auto-fetch failed; further failures are not reported again.
    auto_fetch_failed: bool,
    /// The host the last fetch, pull or push could not reach
    /// ([`RepoState::unreachable_host`]).
    unreachable: Option<String>,
    /// When its remotes were last fetched ([`RepoState::last_fetch`]).
    fetch_times: FetchTimes,
    /// The host the last auto-fetch could not sign in to
    /// ([`RepoState::sign_in_host`]).
    sign_in: Option<String>,
    /// The worktree folder disappeared.
    missing: bool,
    cleanup: CleanupState,
    land: LandState,
    /// Linked worktrees whose work is finished ([`finished`]).
    finished: Vec<crate::worktrees::FinishedWorktree>,
    ignore: IgnoreState,
    reset: ResetState,
    oplog: OpLogState,
    tags: TagsState,
    absorb: AbsorbState,
    arrange: ArrangeState,
    branch_delete: BranchDeleteState,
    new_worktree: NewWorktreeState,
    shelf_ops: ShelfOpsState,
    fast_forward: FastForwardState,
    push_branches: PushBranchesState,
    /// Search's replace undos and finished replaces' summaries.
    search_replace: search_replace::SearchReplaceState,
    stack: StackState,
    restack: RestackRepoState,
    /// The status plus the ignored paths, while the Ignored files chip is lit.
    listed: Option<RepoStatus>,
    /// The default remote's tags and the commits it lacks.
    remote: RemoteKnowledge,
}

impl RepoState {
    fn new(key: PathBuf) -> Self {
        Self {
            key,
            toplevel: None,
            paths: None,
            status: None,
            refs: None,
            remotes: None,
            remote_list: None,
            worktrees: None,
            stashes: None,
            shelves: Vec::new(),
            shelf_files: HashMap::new(),
            dropped_shelves: Vec::new(),
            operation: None,
            operation_details: None,
            conflict: None,
            conflict_show_base: false,
            resolved: Vec::new(),
            conflict_undo: Vec::new(),
            conflict_undoing: Vec::new(),
            choices: HashMap::new(),
            writes_done: 0,
            merge_preview: None,
            merge_preview_requested: None,
            rebase_check: None,
            rebase_check_requested: None,
            pick_check: None,
            pick_check_requested: None,
            last_rebase: None,
            merge_run: None,
            head_info: HeadInfo::default(),
            identity: None,
            identity_read: 0,
            labels: HashMap::new(),
            changes: ChangeList::default(),
            change_filter: ChangeFilter::default(),
            fold: Arc::default(),
            counts: Arc::default(),
            generated: Arc::default(),
            generated_inputs: None,
            fold_open: crate::folded::OpenGroups::default(),
            commit_rows: crate::folded::FoldedRows::default(),
            tree_modes: crate::file_tree::TreeModes::default(),
            tree_closed: crate::file_tree::TreeClosed::default(),
            commit_tree: crate::file_tree::FileTree::default(),
            shelf_trees: HashMap::new(),
            page_counts: PageCounts::default(),
            selection: Selection::default(),
            amend: None,
            diff_picks: Vec::new(),
            worktree_badges: HashMap::new(),
            diff: None,
            drafts: Drafts::default(),
            save_undos: SaveUndos::default(),
            host_copy_undo: Vec::new(),
            commit: None,
            commit_requested: None,
            commit_diff: None,
            streams: Streams::default(),
            compare: None,
            compare_diff: None,
            file_history: None,
            line_histories: BTreeMap::new(),
            definitions: HashMap::new(),
            blame: None,
            finds: Finds::default(),
            repo_search: None,
            files_view: None,
            discards: Vec::new(),
            left: Vec::new(),
            asides: draft::Asides::default(),
            apply_patch: ApplyPatchState::default(),
            undo_order: UndoOrder::default(),
            endings_only: HashSet::new(),
            whitespace_shown: HashSet::new(),
            endings_inputs: None,
            group_diffs_job: None,
            group_views: commit_groups::Views::default(),
            group_runs: commit_groups::GroupRuns::default(),
            history_scope: crate::graph::HistoryScope::default(),
            graph: None,
            next_graph: None,
            history_visible: true,
            refreshing: RefreshSet::EMPTY,
            held_file: None,
            loaded: RefreshSet::EMPTY,
            landed_refreshes: [0; RefreshKind::ALL.len()],
            graph_dirty_since: None,
            head_info_stale: false,
            poll: Poll::default(),
            host_stamps: host_stamps::HostStamps::default(),
            search_query: HistoryQuery::default(),
            search: None,
            search_reported: (0, false),
            history_filter: Default::default(),
            outside_head: Default::default(),
            search_retried: None,
            open_error: None,
            open_job: None,
            open_failed_at: None,
            fetch_job: None,
            fetch_auto: false,
            fetch_gate: None,
            next_auto_fetch: None,
            auto_fetch_failed: false,
            unreachable: None,
            fetch_times: FetchTimes::new(),
            sign_in: None,
            missing: false,
            cleanup: CleanupState::default(),
            land: LandState::default(),
            finished: Vec::new(),
            ignore: IgnoreState::default(),
            reset: ResetState::default(),
            oplog: OpLogState::default(),
            tags: TagsState::default(),
            absorb: AbsorbState::default(),
            arrange: ArrangeState::default(),
            branch_delete: BranchDeleteState::default(),
            new_worktree: NewWorktreeState::default(),
            shelf_ops: ShelfOpsState::default(),
            fast_forward: FastForwardState::default(),
            push_branches: PushBranchesState::default(),
            search_replace: search_replace::SearchReplaceState::default(),
            stack: StackState::default(),
            restack: RestackRepoState::default(),
            listed: None,
            remote: RemoteKnowledge::default(),
        }
    }

    /// The path the repository was opened with (normalized); the key for all calls.
    pub fn key(&self) -> &Path {
        &self.key
    }

    /// Worktree root, once resolved.
    pub fn toplevel(&self) -> Option<&Path> {
        self.toplevel.as_deref()
    }

    pub fn paths(&self) -> Option<&RepoPaths> {
        self.paths.as_ref()
    }

    /// Folder name of the worktree root (or of the key until resolved); a
    /// linked worktree's is prefixed with its repository's (`repo/task`).
    pub fn display_name(&self) -> String {
        let name = |path: &Path| {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        let own = name(self.toplevel.as_deref().unwrap_or(&self.key));
        let Some(paths) = self.paths.as_ref().filter(|p| p.git_dir != p.common_dir) else {
            return own;
        };
        // The common dir is `<repo>/.git`, or the bare repository itself.
        let common = &paths.common_dir;
        let repo = if common.file_name().is_some_and(|n| n == ".git") {
            common.parent().map(name)
        } else {
            Some(name(common))
        };
        match repo {
            Some(repo) => format!("{}/{own}", repo.strip_suffix(".git").unwrap_or(&repo)),
            None => own,
        }
    }

    /// Whether the worktree folder disappeared (see [`RuntimeEvent::Missing`]).
    pub fn is_missing(&self) -> bool {
        self.missing
    }

    /// The main worktree (or bare repository) folder, once worktrees are read.
    pub fn main_worktree(&self) -> Option<&Path> {
        self.worktrees
            .as_ref()?
            .iter()
            .find(|wt| wt.is_main)
            .map(|wt| wt.path.as_path())
    }

    /// Where new tasks start and what clean up compares against (short ref
    /// name, such as `origin/main`).
    pub fn default_base(&self) -> Option<String> {
        default_base(self.refs.as_deref()?, self.default_remote().as_deref())
    }

    pub fn is_ready(&self) -> bool {
        self.paths.is_some()
    }

    pub fn open_error(&self) -> Option<&GitError> {
        self.open_error.as_ref()
    }

    pub fn status(&self) -> Option<&RepoStatus> {
        self.status.as_ref()
    }

    pub fn refs(&self) -> Option<&[Ref]> {
        self.refs.as_deref()
    }

    pub fn worktrees(&self) -> Option<&[Worktree]> {
        self.worktrees.as_deref()
    }

    pub fn stashes(&self) -> Option<&[StashEntry]> {
        self.stashes.as_deref()
    }

    /// The stash list as shelves, newest first (UX.md Shelves).
    pub fn shelves(&self) -> &[Shelf] {
        &self.shelves
    }

    /// Files of shelf `oid`, once [`Runtime::load_shelf_files`] answered.
    pub fn shelf_files(&self, oid: &str) -> Option<&[ShelfFile]> {
        self.shelf_files.get(oid).map(Vec::as_slice)
    }

    /// Whether there is a shelf discard to undo.
    pub fn can_undo_shelf_discard(&self) -> bool {
        !self.dropped_shelves.is_empty()
    }

    pub fn operation(&self) -> Option<Operation> {
        self.operation
    }

    /// The operation in progress with the banner's details.
    pub fn operation_details(&self) -> Option<&OperationDetails> {
        self.operation_details.as_ref()
    }

    pub fn commit_mode(&self) -> CommitMode {
        match self.operation {
            Some(Operation::Merge) => CommitMode::Merge,
            Some(Operation::CherryPick | Operation::Revert) => CommitMode::CherryPick,
            Some(Operation::Rebase { .. } | Operation::ApplyMailbox) => CommitMode::Rebase,
            Some(Operation::Bisect) | None => CommitMode::Normal,
        }
    }

    /// The conflicted file selected in the Changes view, if any; `None`
    /// while it shows its changed side's diff (see [`Self::conflict_bar`]).
    pub fn conflict(&self) -> Option<&ConflictState> {
        self.conflict.as_ref().filter(|c| !c.changes)
    }

    /// The conflict without blocks whose changed side's diff the Changes
    /// view shows ([`Self::diff`]), under a bar with its choices.
    pub fn conflict_bar(&self) -> Option<&ConflictState> {
        self.conflict.as_ref().filter(|c| c.changes)
    }

    pub fn conflict_shows_base(&self) -> bool {
        self.conflict_show_base
    }

    /// The conflicted file `slot` shows: One file's resolver
    /// ([`DiffSlot::Changes`]) or a Changes card's in All files mode,
    /// whether it shows its blocks (or card) or its changed side's diff.
    pub fn conflict_in(&self, slot: DiffSlot) -> Option<&ConflictState> {
        match slot {
            DiffSlot::Changes => self.conflict.as_ref(),
            DiffSlot::Stream(StreamHost::Changes, file) => {
                self.streams.conflict(StreamHost::Changes, file)
            }
            _ => None,
        }
    }

    /// [`Self::conflict_in`], to change.
    fn conflict_in_mut(&mut self, slot: DiffSlot) -> Option<&mut ConflictState> {
        match slot {
            DiffSlot::Changes => self.conflict.as_mut(),
            DiffSlot::Stream(StreamHost::Changes, file) => {
                self.streams.conflict_mut(StreamHost::Changes, file)
            }
            _ => None,
        }
    }

    /// The resolver `slot` shows (its blocks, or the card of a conflict
    /// without blocks); `None` while it shows the changed side's diff.
    pub fn resolver_in(&self, slot: DiffSlot) -> Option<&ConflictState> {
        self.conflict_in(slot).filter(|c| !c.changes)
    }

    /// The conflict without blocks whose changed side's diff `slot` shows.
    pub fn conflict_bar_in(&self, slot: DiffSlot) -> Option<&ConflictState> {
        self.conflict_in(slot).filter(|c| c.changes)
    }

    /// Every slot showing a conflicted file: One file's, then the cards.
    fn conflict_slots(&self) -> Vec<DiffSlot> {
        let mut slots: Vec<DiffSlot> = self
            .conflict
            .as_ref()
            .map(|_| DiffSlot::Changes)
            .into_iter()
            .collect();
        slots.extend(self.streams.conflict_slots());
        slots
    }

    /// The slots showing conflicted file `path`.
    fn conflict_slots_of(&self, path: &Path) -> Vec<DiffSlot> {
        self.conflict_slots()
            .into_iter()
            .filter(|&slot| self.conflict_in(slot).is_some_and(|c| c.path == path))
            .collect()
    }

    /// The line ranges block choices wrote in the file `conflict` shows,
    /// while it holds what they were recorded for (green in the resolver
    /// and its marks).
    pub fn conflict_resolved(&self, conflict: &ConflictState) -> &[Range<usize>] {
        self.choices
            .get(&conflict.path)
            .filter(|h| h.content.is_some() && h.content == conflict.content_of_file())
            .map_or(&[], |h| h.resolved.as_slice())
    }

    /// The file the last block choice changed (what Undo choice restores).
    pub fn last_block_choice_path(&self) -> Option<&Path> {
        self.conflict_undo.last().map(|u| u.path.as_path())
    }

    /// Whether a block choice can be undone.
    pub fn can_undo_block_choice(&self) -> bool {
        !self.conflict_undo.is_empty()
    }

    /// The undo of a block choice ended as `kind`: one that failed can be
    /// asked for again, unless the file changed since the choice.
    fn block_choice_undone(&mut self, job: JobId, kind: &EventKind) {
        let Some(failed) = undo_failed(kind) else {
            return;
        };
        let Some(at) = self.conflict_undoing.iter().position(|u| u.job == job) else {
            return;
        };
        let was = self.conflict_undoing.remove(at);
        if !failed {
            return;
        }
        if let Some(choices) = was.choices {
            self.choices.insert(was.undo.path.clone(), choices);
        }
        self.conflict_undo.push(was.undo);
        self.undo_pushed(UndoKind::ConflictChoice, was.pushed_by.unwrap_or(job));
    }

    fn is_unmerged(&self, path: &Path) -> bool {
        self.status.as_ref().is_some_and(|s| {
            s.changes
                .iter()
                .any(|c| c.path == path && changes::is_conflicted(c))
        })
    }

    /// Whether `path` had conflicts that are resolved now (only while an
    /// operation or other conflicts are in progress).
    pub fn is_resolved(&self, path: &Path) -> bool {
        let in_flow =
            self.operation.is_some() || self.status.as_ref().is_some_and(RepoStatus::has_conflicts);
        // A file resolved to HEAD's content is no longer a change at all.
        in_flow && self.resolved.iter().any(|p| p == path) && !self.is_unmerged(path)
    }

    /// Conflicted files left, and resolved ones.
    pub fn conflict_counts(&self) -> (usize, usize) {
        let Some(status) = &self.status else {
            return (0, 0);
        };
        let left = status
            .changes
            .iter()
            .filter(|c| changes::is_conflicted(c))
            .count();
        let resolved = self.resolved.iter().filter(|p| self.is_resolved(p)).count();
        (left, resolved)
    }

    /// The conflict kind of `path`, when it is conflicted.
    fn conflict_kind(&self, path: &Path) -> Option<ConflictKind> {
        let change = self
            .status
            .as_ref()?
            .changes
            .iter()
            .find(|c| c.path == path)?;
        match change.state {
            FileState::Unmerged(conflict) => Some(ConflictKind::from_status(conflict)),
            _ => None,
        }
    }

    /// The full name of a ref given by full or short name (local branches
    /// first, then remote branches and tags); anything else as it is.
    fn full_ref_name(&self, target: &str) -> String {
        let refs = self.refs.as_deref().unwrap_or(&[]);
        if refs.iter().any(|r| r.name == target) {
            return target.to_owned();
        }
        let rank = |r: &Ref| match r.kind {
            RefKind::Branch => 0,
            RefKind::RemoteBranch { .. } => 1,
            RefKind::Tag => 2,
            RefKind::Stash | RefKind::Other => 3,
        };
        refs.iter()
            .filter(|r| r.short_name == target && rank(r) < 3)
            .min_by_key(|r| rank(r))
            .map_or_else(|| target.to_owned(), |r| r.name.clone())
    }

    /// The short name of full ref `full` when no other ref shares it.
    fn unique_short_name(&self, full: &str) -> Option<String> {
        let refs = self.refs.as_deref()?;
        let short = &refs.iter().find(|r| r.name == full)?.short_name;
        (refs.iter().filter(|r| &r.short_name == short).count() == 1).then(|| short.clone())
    }

    /// The merge preview last loaded, once it arrived.
    pub fn merge_preview(&self) -> Option<&MergePreview> {
        self.merge_preview.as_ref()
    }

    /// The rebase check last loaded, once it arrived.
    pub fn rebase_check(&self) -> Option<&RebaseCheck> {
        self.rebase_check.as_ref()
    }

    /// The cherry-pick check last loaded, once it arrived.
    pub fn pick_check(&self) -> Option<&PickCheck> {
        self.pick_check.as_ref()
    }

    /// The rebase the undo strip offers: the last one made here, while HEAD
    /// is still its result and not pushed.
    ///
    /// A history edit's result may be a pushed commit (dropping HEAD): it is
    /// offered until the branch's upstream moves (a push).
    ///
    /// A reset is offered the same way, on a detached HEAD too.
    pub fn rebase_undo(&self) -> Option<&RebaseUndo> {
        let undo = self.last_rebase.as_ref()?;
        if self.current_branch().unwrap_or_default() != undo.branch {
            return None;
        }
        if self.undoable_commit().is_some_and(|c| c.oid == undo.after) {
            return Some(undo);
        }
        let head = self.status.as_ref()?.oid.as_deref()?;
        let upstream = match (&undo.rewrite, &undo.reset) {
            (Some(rewrite), _) => &rewrite.upstream,
            (None, Some(reset)) => &reset.upstream,
            (None, None) => return None,
        };
        (self.operation.is_none()
            && head == undo.after
            && self.head_info.oid.as_deref() == Some(head)
            && self.head_info.upstream_oid == *upstream)
            .then_some(undo)
    }

    /// The commits history editing can rewrite, while HEAD is still where
    /// they were read.
    pub fn rewritable(&self) -> Option<&Rewritable> {
        let list = &self.head_info.rewritable;
        let head = self.status.as_ref()?.oid.as_deref()?;
        (self.operation.is_none() && self.current_branch().is_some() && list.head == head)
            .then_some(list)
    }

    /// [`Self::rewritable`], or why there is none: no branch, or its
    /// commits not read yet for where HEAD is now.
    pub fn rewritable_or_block(&self) -> Result<&Rewritable, RewriteBlock> {
        if let Some(list) = self.rewritable() {
            return Ok(list);
        }
        let branch = self.current_branch().is_some();
        let head = self.status.as_ref().and_then(|s| s.oid.as_deref());
        // A detached HEAD and an operation in progress have no list either.
        if self.status.is_none() || (branch && head.is_some() && self.operation.is_none()) {
            Err(RewriteBlock::Loading)
        } else {
            Err(RewriteBlock::NoBranch)
        }
    }

    /// What `action` on `oid` would rewrite, `(commits, pushed)`, or why it
    /// cannot run. `oid` must be in HEAD.
    pub fn rewrite_reach(
        &self,
        oid: &str,
        action: &RewriteAction,
    ) -> Result<(usize, usize), RewriteBlock> {
        self.rewritable_or_block()?.reach(oid, action)
    }

    /// The commit the undo strip offers (HEAD, unpushed, on a branch, with
    /// no operation in progress).
    pub fn undoable_commit(&self) -> Option<&UndoableCommit> {
        let commit = self.head_info.undoable.as_ref()?;
        let head = self.status.as_ref()?.oid.as_deref()?;
        (self.operation.is_none() && self.current_branch().is_some() && commit.oid == head)
            .then_some(commit)
    }

    pub fn history_scope(&self) -> crate::graph::HistoryScope {
        self.history_scope
    }

    pub fn history_tracking(&self) -> Option<&HeadInfo> {
        let status = self.status.as_ref()?;
        let branch = self.current_branch().and_then(|name| self.branch(name));
        (self.head_info.oid == status.oid
            && self.head_info.upstream.as_deref() == branch.and_then(|r| r.upstream.as_deref())
            && self.head_info.upstream_gone == branch.is_some_and(|r| r.tracking.gone))
        .then_some(&self.head_info)
    }

    pub fn is_outgoing(&self, oid: &str) -> bool {
        self.history_tracking()
            .is_some_and(|info| info.outgoing.contains(oid))
    }

    /// Whether commit `oid` is in HEAD (unknown commits count as in it).
    pub fn in_head(&self, oid: &str) -> bool {
        !self.head_info.not_in_head.contains(oid)
    }

    /// The checkbox of `path`. While a merge or cherry-pick is committed it
    /// shows the index (a resolved file counts as included).
    pub fn pick_state(&self, path: &Path) -> PickState {
        if !self.commit_mode().locks_picks() {
            return self.selection.state(path);
        }
        if self.is_resolved(path) {
            return PickState::All;
        }
        let change = self
            .status
            .as_ref()
            .and_then(|s| s.changes.iter().find(|c| c.path == path));
        match change {
            Some(c) if c.is_staged() && c.is_unstaged() => PickState::Partial,
            Some(c) if c.is_staged() => PickState::All,
            _ => PickState::None,
        }
    }

    /// Files the next commit takes something of.
    pub fn picked_count(&self) -> usize {
        if !self.commit_mode().locks_picks() {
            return self.selection.picked_count();
        }
        self.status.as_ref().map_or(0, |s| {
            s.changes
                .iter()
                .filter(|c| {
                    c.state != FileState::Ignored && self.pick_state(&c.path) != PickState::None
                })
                .count()
        })
    }

    pub fn badge(&self) -> Badge {
        Badge::new(self.status.as_ref(), self.operation)
    }

    /// Ref labels for a commit (hex hash).
    pub fn labels(&self, commit: &str) -> &[RefLabel] {
        self.labels.get(commit).map_or(&[], Vec::as_slice)
    }

    pub fn graph(&self) -> Option<&GraphLoader> {
        self.graph.as_ref()
    }

    /// The refreshes queued or running (see [`RuntimeEvent::Refreshing`]).
    pub fn refreshing(&self) -> RefreshSet {
        self.refreshing
    }

    /// The tracked file (relative to the worktree) another program is still
    /// writing while the status refresh waits for it to settle (see
    /// [`RuntimeEvent::Refreshing`]).
    pub fn held_file(&self) -> Option<&Path> {
        self.held_file.as_deref()
    }

    /// Whether the history is loading again behind the rows shown (or waits
    /// to, until it is shown).
    pub fn graph_reloading(&self) -> bool {
        self.next_graph.is_some()
    }

    /// Whether the history shown is older than the repository (it reloads
    /// once shown or once the pending reload lands).
    pub fn graph_stale(&self) -> bool {
        self.next_graph.is_some() || self.graph_dirty_since.is_some()
    }

    /// The history search of the current graph, if there is a query.
    pub fn search(&self) -> Option<&CommitSearch> {
        self.search.as_ref()
    }

    /// The history search's query, or "".
    pub fn search_query(&self) -> &str {
        &self.search_query.text
    }

    /// The history search's text and paths.
    pub fn history_query(&self) -> &HistoryQuery {
        &self.search_query
    }

    /// The error of the history search's git, also while the search that
    /// failed runs again ([`Self::retry_failed_search`]).
    pub fn search_error(&self) -> Option<String> {
        let search = self.search.as_ref()?;
        search
            .pass_error()
            .or_else(|| self.search_retried.clone().filter(|_| !search.is_done()))
    }

    /// Runs a history search whose git failed again: called once git works.
    fn retry_failed_search(&mut self) {
        let failed = self.search.as_ref().filter(|search| search.is_done());
        if let Some(error) = failed.and_then(CommitSearch::pass_error) {
            self.restart_search();
            self.search_retried = Some(error);
        }
    }

    /// Starts the search over (new query or new graph); the next poll
    /// submits its first job and reports it.
    fn restart_search(&mut self) {
        self.search_retried = None;
        self.search = self
            .graph
            .as_ref()
            .and_then(|graph| CommitSearch::new(&self.search_query, graph.reader()));
        self.search_reported = (u64::MAX, false);
    }

    /// The Changes view's list (indices into the status's changes), as
    /// filtered by [`Runtime::set_change_filter`].
    pub fn changes(&self) -> &ChangeList {
        &self.changes
    }

    pub fn change_filter(&self) -> &ChangeFilter {
        &self.change_filter
    }

    /// The check-all box over the files shown.
    pub fn shown_selection_state(&self) -> PickState {
        if self.commit_mode().locks_picks() {
            let paths: Vec<PathBuf> = self
                .shown_paths()
                .into_iter()
                .filter(|p| !self.is_unmerged(p))
                .collect();
            let mut states = paths.iter().map(|p| self.pick_state(p));
            let Some(first) = states.next() else {
                return PickState::None;
            };
            return if states.all(|s| s == first) {
                first
            } else {
                PickState::Partial
            };
        }
        match (self.changes_status(), self.change_filter.is_active()) {
            (Some(status), true) => self.selection.state_of(
                self.changes
                    .indices()
                    .iter()
                    .map(|&i| &status.changes[i])
                    .filter(|c| c.state != FileState::Ignored)
                    .map(|c| c.path.as_path()),
            ),
            _ => self.selection.overall_state(),
        }
    }

    /// What the next commit takes, for the commit button. While a merge or
    /// cherry-pick decides what is committed, every picked file counts as
    /// whole and shown (the button names the operation instead).
    pub fn pick_summary(&self) -> PickSummary {
        if self.commit_mode().locks_picks() {
            let picked = self.picked_count();
            return PickSummary {
                total: picked,
                picked,
                ..PickSummary::default()
            };
        }
        if !self.change_filter.is_active() {
            return self.selection.summary(|_| true);
        }
        let shown: HashSet<PathBuf> = self.shown_paths().into_iter().collect();
        self.selection.summary(|path| shown.contains(path))
    }

    /// Paths of the checked files shown (all or part of them picked),
    /// conflicted ones left out: what the list header's "selected" actions
    /// take.
    pub fn shown_picked_paths(&self) -> Vec<PathBuf> {
        self.shown_paths()
            .into_iter()
            .filter(|p| !self.is_unmerged(p) && self.pick_state(p) != PickState::None)
            .collect()
    }

    /// Paths of the files shown (ignored ones left out: they cannot be picked).
    fn shown_paths(&self) -> Vec<PathBuf> {
        self.changes_status().map_or_else(Vec::new, |status| {
            self.changes
                .indices()
                .iter()
                .map(|&i| &status.changes[i])
                .filter(|c| c.state != FileState::Ignored)
                .map(|c| c.path.clone())
                .collect()
        })
    }

    /// Whether a refresh of `kind` that started after `job` already landed,
    /// so `job` read older state than what shows; else notes that `job`
    /// landed when it `succeeded`. Only queued refreshes coalesce, so one
    /// asked for while another runs reads beside it and may finish first.
    /// Refreshes of a kind start in the order of their ids.
    fn refresh_overtaken(&mut self, kind: RefreshKind, job: JobId, succeeded: bool) -> bool {
        let newest = &mut self.landed_refreshes[kind as usize];
        if job < *newest {
            return true;
        }
        if succeeded {
            *newest = job;
        }
        false
    }

    /// Marks the shelves whose branch has no local branch (once the refs
    /// are read; until then every branch counts as existing).
    fn mark_shelf_branches(&mut self) {
        let Some(refs) = &self.refs else {
            return;
        };
        let local: HashSet<&str> = refs
            .iter()
            .filter(|r| r.kind == RefKind::Branch)
            .map(|r| r.short_name.as_str())
            .collect();
        for shelf in &mut self.shelves {
            shelf.branch_exists = shelf
                .branch
                .as_deref()
                .is_none_or(|branch| local.contains(branch));
        }
    }

    fn rebuild_changes(&mut self) {
        self.settle_group_view();
        self.streams.changes_dirty = true;
        self.drafts.recheck_rows();
        self.listed = None;
        if self.change_filter.ignored && self.amend.is_none() {
            if let (Some(status), Some(rules)) = (&self.status, &self.ignore.rules) {
                // A path that is a change shows once, as the change: the
                // status can be newer than the rules (Stop ignoring, before
                // they reload), and a file just untracked is both.
                let changed: HashSet<&Path> =
                    status.changes.iter().map(|c| c.path.as_path()).collect();
                let mut ignored: Vec<_> = rules
                    .status_rows()
                    .filter(|row| !changed.contains(row.path.as_path()))
                    .collect();
                // Files whose edits are hidden are listed with the ignored ones.
                ignored.extend(status.edits_hidden.iter().map(|path| FileChange {
                    path: path.clone(),
                    original_path: None,
                    state: FileState::Ignored,
                    score: None,
                    submodule: false,
                    index_mode: None,
                    index_oid: None,
                }));
                let mut listed = status.clone();
                listed.changes.extend(ignored);
                self.listed = Some(listed);
            }
        }
        let unsaved = self
            .base_status()
            .map(|status| draft::unsaved_rows(&self.drafts, &self.selection, status))
            .unwrap_or_default();
        let unsaved_only: HashSet<PathBuf> = unsaved.iter().map(|c| c.path.clone()).collect();
        if !unsaved.is_empty() {
            if let Some(mut listed) = self.listed.take().or_else(|| self.base_status().cloned()) {
                // One the Ignored files chip lists already shows once.
                listed.changes.retain(|c| !unsaved_only.contains(&c.path));
                listed.changes.extend(unsaved);
                self.listed = Some(listed);
            }
        }
        let Some(status) = self.changes_status() else {
            return;
        };
        let in_flow = self.operation.is_some() || status.has_conflicts();
        let resolved: &[PathBuf] = if in_flow { &self.resolved } else { &[] };
        let mut changes = ChangeList::viewed(
            status,
            &self.selection,
            &self.change_filter,
            resolved,
            &self.endings_only,
            self.group_view(),
            &unsaved_only,
        );
        changes.fold(
            status,
            &self.fold,
            &self.fold_open.changes,
            &self.change_filter,
        );
        self.build_changes_tree(status, &mut changes);
        self.changes = changes;
    }

    /// Whether `path` is a modified file whose only unstaged changes are
    /// line endings or the final newline.
    pub fn is_endings_only(&self, path: &Path) -> bool {
        self.endings_only.contains(path)
    }

    /// Whether Restore line endings has something to do in `paths`: a file
    /// whose only changes are endings, or the Changes diff's file when it
    /// shows ending or final-newline changes.
    pub fn can_restore_endings(&self, paths: &[PathBuf]) -> bool {
        paths.iter().any(|path| {
            self.endings_only.contains(path)
                || self.changes_diffs().any(|d| {
                    d.target().path == *path
                        && d.diff().is_some_and(|f| {
                            // A final newline comes back only with its line's text.
                            let e = f.endings();
                            e.changed.is_some() || (e.final_newline.is_some() && e.only)
                        })
                })
        }) && self.status.as_ref().is_some_and(|status| {
            status
                .changes
                .iter()
                .any(|c| paths.contains(&c.path) && has_unstaged_edit(c))
        })
    }

    /// Whether Restore BOM has something to do in `paths`: the Changes
    /// diff's file (or a loaded Changes card's) is among them, shows a
    /// UTF-8 byte order mark added or removed, and has unstaged edits.
    pub fn can_restore_bom(&self, paths: &[PathBuf]) -> bool {
        self.changes_diffs()
            .filter(|d| d.diff().is_some_and(|f| f.bom().change.is_some()))
            .map(|d| &d.target().path)
            .filter(|path| paths.contains(path))
            .any(|path| {
                self.status.as_ref().is_some_and(|status| {
                    status
                        .changes
                        .iter()
                        .any(|c| c.path == *path && has_unstaged_edit(c))
                })
            })
    }

    /// The Changes diff and the loaded Changes cards.
    fn changes_diffs(&self) -> impl Iterator<Item = &DiffState> {
        self.diff
            .iter()
            .chain(self.streams.loaded_files(StreamHost::Changes))
    }

    /// The commit selection (ARCHITECTURE §3.10).
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// Per line of the Changes diff: whether it is picked (a hunk header
    /// may be partial). Empty when its lines cannot be picked.
    pub fn diff_picks(&self) -> &[PickState] {
        &self.diff_picks
    }

    /// [`Self::diff_picks`] of a Changes diff: the Changes slot's or a
    /// loaded Changes card's (empty for other slots).
    pub fn line_picks(&self, slot: DiffSlot) -> &[PickState] {
        match slot {
            DiffSlot::Changes => &self.diff_picks,
            DiffSlot::Stream(StreamHost::Changes, file) => self.streams.card_picks(file),
            _ => &[],
        }
    }

    /// Whether lines of the Changes diff can be picked: a loaded text diff
    /// against HEAD (or of an untracked file), not a rename or copy.
    pub fn can_pick_lines(&self) -> bool {
        self.can_pick_lines_in(DiffSlot::Changes)
    }

    /// [`Self::can_pick_lines`] for a Changes diff: the Changes slot's or a
    /// Changes card's (false for other slots).
    pub fn can_pick_lines_in(&self, slot: DiffSlot) -> bool {
        if !changes_slot(slot) {
            return false;
        }
        let Some(state) = self.diff_in(slot) else {
            return false;
        };
        let Some(diff) = &state.diff else {
            return false;
        };
        matches!(
            state.target.kind,
            DiffKind::Head | DiffKind::Untracked | DiffKind::Amend
        ) && !self.commit_mode().locks_picks()
            && self.selection.pick(&state.target.path).is_some()
            && diff.content == DiffContent::Text
            && diff.decoded.is_none()
            && !diff.hunks.is_empty()
            && diff.header.renamed_from.is_none()
            && diff.header.copied_from.is_none()
    }

    /// Whether the Changes file is committed exactly as staged (staged in
    /// part outside gitbello in a way line picks cannot express).
    pub fn diff_as_staged(&self) -> bool {
        self.as_staged_in(DiffSlot::Changes)
    }

    /// [`Self::diff_as_staged`] for a Changes diff: the Changes slot's or a
    /// Changes card's (false for other slots).
    pub fn as_staged_in(&self, slot: DiffSlot) -> bool {
        changes_slot(slot)
            && self
                .diff_in(slot)
                .is_some_and(|d| self.selection.pick(&d.target.path) == Some(&FilePick::AsStaged))
    }

    /// Badge of a worktree, by the path `git worktree list` prints.
    pub fn worktree_badge(&self, path: &Path) -> Option<&Badge> {
        self.worktree_badges.get(path)
    }

    pub fn diff(&self) -> Option<&DiffState> {
        self.diff.as_ref()
    }

    /// The commit last loaded with [`Runtime::load_commit`] (once it arrived).
    pub fn commit(&self) -> Option<&CommitDetails> {
        self.commit.as_ref()
    }

    /// The diff of a file of the loaded commit.
    pub fn commit_diff(&self) -> Option<&DiffState> {
        self.commit_diff.as_ref()
    }

    /// Where `slot`'s diff is kept; `None` for a stream file the stream
    /// does not have.
    fn slot_mut(&mut self, slot: DiffSlot) -> Option<&mut Option<DiffState>> {
        match slot {
            DiffSlot::Changes => Some(&mut self.diff),
            DiffSlot::Commit => Some(&mut self.commit_diff),
            DiffSlot::Compare => Some(&mut self.compare_diff),
            DiffSlot::Stream(host, file) => self.streams.file_slot(host, file),
            DiffSlot::Files => Some(self.files_view.as_mut()?.file_slot()),
            DiffSlot::Search => None,
        }
    }

    /// The diff shown in `slot`, to change.
    fn diff_mut(&mut self, slot: DiffSlot) -> Option<&mut DiffState> {
        self.slot_mut(slot)?.as_mut()
    }

    /// Whether the diff header of the file at `path` shows its line counts
    /// (`config.change_counts`), for a header shown before its diff is read.
    pub fn counts_lines(&self, path: &Path) -> bool {
        self.counts.counts_lines(path)
    }

    /// Every slot with a diff kept: the fixed ones, then the stream's files.
    fn diff_slots(&self) -> Vec<DiffSlot> {
        let mut slots = DIFF_SLOTS.to_vec();
        if self.files_view.is_some() {
            slots.push(DiffSlot::Files);
        }
        slots.extend(self.streams.loaded_slots());
        slots
    }

    /// Whether the selected diff's lines can be used with `mode`: a loaded
    /// text diff of the matching kind (unstaged for stage and discard,
    /// staged for unstage), not a rename or copy.
    pub fn can_apply_lines(&self, mode: PatchMode) -> bool {
        self.can_apply_lines_in(DiffSlot::Changes, mode)
    }

    /// [`Self::can_apply_lines`] for a Changes diff: the Changes slot's or a
    /// Changes card's (false for other slots).
    pub fn can_apply_lines_in(&self, slot: DiffSlot, mode: PatchMode) -> bool {
        if !changes_slot(slot) {
            return false;
        }
        let Some(state) = self.diff_in(slot) else {
            return false;
        };
        let kind_ok = match mode {
            PatchMode::Stage => state.target.kind == DiffKind::Unstaged,
            PatchMode::Unstage => state.target.kind == DiffKind::Staged,
            PatchMode::Discard => {
                matches!(state.target.kind, DiffKind::Unstaged | DiffKind::Head)
            }
        };
        let Some(diff) = &state.diff else {
            return false;
        };
        kind_ok
            && diff.content == DiffContent::Text
            && diff.decoded.is_none()
            && !diff.hunks.is_empty()
            && diff.header.renamed_from.is_none()
            && diff.header.copied_from.is_none()
    }

    /// Whether there is a discard to undo.
    pub fn can_undo_discard(&self) -> bool {
        !self.discards.is_empty()
    }

    /// The newest file-level undo (a discard, an ignore rule, a shelf
    /// discard or a conflict choice), for Edit → Undo; `None` when there is
    /// nothing to undo.
    pub fn newest_undo(&self) -> Option<UndoKind> {
        self.undo_order.newest(|kind| self.undo_len(kind))
    }

    /// [`Self::newest_undo`] with the job that pushed it (`None` for an
    /// entry pushed without one).
    pub(crate) fn newest_undo_entry(&self) -> Option<(UndoKind, Option<JobId>)> {
        self.undo_order.newest_entry(|kind| self.undo_len(kind))
    }

    fn undo_len(&self, kind: UndoKind) -> usize {
        match kind {
            UndoKind::Discard => self.discards.len(),
            UndoKind::IgnoreRule => self.ignore.undo.len(),
            UndoKind::ShelfDiscard => self.dropped_shelves.len(),
            UndoKind::ConflictChoice => self.conflict_undo.len(),
            UndoKind::Save => self.save_undos.len(),
            UndoKind::SearchReplace => self.search_replace.undo_len(),
            UndoKind::DeleteGroup => self.group_views.deleted_len(),
            UndoKind::HostCopy => self.host_copy_undo.len(),
            UndoKind::Cleanup => self.cleanup.undo.len(),
            UndoKind::Land => self.land.undo.len(),
        }
    }

    /// Whether the undo entry pushed by `job`'s result is still on its stack:
    /// false once it was undone (by Edit → Undo or otherwise) or dropped, and
    /// for a job that pushed none.
    pub fn undo_live(&self, job: JobId) -> bool {
        self.undo_order.is_live(job, |kind| self.undo_len(kind))
    }

    /// Records an undo entry of `kind` just pushed by `job`'s result,
    /// forgetting entries the stacks dropped on their own.
    pub(crate) fn undo_pushed(&mut self, kind: UndoKind, job: JobId) {
        self.undo_order.pushed(kind, job);
        let lens = UndoKind::ALL.map(|k| self.undo_len(k));
        self.undo_order.trim(|k| lens[k.index()]);
    }

    /// The job that pushed the entry taken off.
    pub(crate) fn undo_popped(&mut self, kind: UndoKind) -> Option<JobId> {
        self.undo_order.popped(kind)
    }

    /// The entry of `job` was taken off, wherever it was on its stack.
    pub(crate) fn undo_removed(&mut self, kind: UndoKind, job: JobId) {
        self.undo_order.removed(kind, job);
    }

    /// Names of the configured remotes (empty until refs are read).
    pub fn remotes(&self) -> &[String] {
        self.remotes.as_deref().unwrap_or(&[])
    }

    /// The configured remotes with their URLs (empty until refs are read).
    pub fn remote_list(&self) -> &[Remote] {
        self.remote_list.as_deref().unwrap_or(&[])
    }

    /// The checked-out branch (`None` when detached or not yet known).
    pub fn current_branch(&self) -> Option<&str> {
        match &self.status.as_ref()?.head {
            Head::Branch(name) => Some(name),
            Head::Detached | Head::Unknown => None,
        }
    }

    /// A local branch by short name.
    pub fn branch(&self, name: &str) -> Option<&Ref> {
        self.refs
            .as_ref()?
            .iter()
            .find(|r| r.kind == RefKind::Branch && r.short_name == name)
    }

    /// `(remote, branch name on the remote)` that local branch `name` tracks.
    pub fn upstream_of(&self, name: &str) -> Option<(String, String)> {
        let upstream = self.branch(name)?.upstream.as_deref()?;
        let short = upstream.strip_prefix("refs/remotes/")?;
        // Longest matching remote wins (`team/x` over `team`).
        let remote = self
            .remotes()
            .iter()
            .filter(|r| short.starts_with(r.as_str()) && short[r.len()..].starts_with('/'))
            .max_by_key(|r| r.len())?;
        Some((remote.clone(), short[remote.len() + 1..].to_owned()))
    }

    /// How to check out remote-tracking branch `remote_ref`
    /// (`refs/remotes/origin/x`): the local branch that already tracks it,
    /// else a new local branch of the same name tracking it.
    pub fn remote_checkout_target(&self, remote_ref: &str) -> Option<CheckoutTarget> {
        let refs = self.refs.as_ref()?;
        let remote = refs.iter().find(|r| r.name == remote_ref)?;
        let tracking = refs
            .iter()
            .find(|r| r.kind == RefKind::Branch && r.upstream.as_deref() == Some(remote_ref));
        if let Some(local) = tracking {
            return Some(CheckoutTarget::Branch(local.short_name.clone()));
        }
        Some(CheckoutTarget::Track {
            remote_ref: remote_ref.to_owned(),
            local: remote.remote_branch_name()?.to_owned(),
        })
    }

    /// Where pushes go: the current branch's upstream remote, else `origin`,
    /// else the first remote.
    pub fn default_remote(&self) -> Option<String> {
        if let Some((remote, _)) = self.current_branch().and_then(|b| self.upstream_of(b)) {
            return Some(remote);
        }
        let remotes = self.remotes();
        remotes
            .iter()
            .find(|r| *r == "origin")
            .or_else(|| remotes.first())
            .cloned()
    }

    pub fn can_fetch(&self) -> bool {
        self.is_ready() && !self.remotes().is_empty()
    }

    /// Whether a fetch (manual or automatic) is running or queued.
    pub fn is_fetching(&self) -> bool {
        self.fetch_job.is_some()
    }

    /// Pulling needs the current branch to track a remote branch that still
    /// exists, and no operation in progress.
    pub fn can_pull(&self) -> bool {
        self.operation.is_none()
            && self
                .current_branch()
                .and_then(|b| self.branch(b))
                .is_some_and(|r| r.upstream.is_some() && !r.tracking.gone)
    }

    /// The commit a force push of the current branch expects on the remote:
    /// where the last fetch saw the branch it pushes to, empty when there was
    /// none.
    pub fn push_lease(&self) -> Option<String> {
        let branch = self.current_branch()?;
        let tracking = match self.upstream_of(branch) {
            Some((remote, upstream)) => format!("refs/remotes/{remote}/{upstream}"),
            None => format!("refs/remotes/{}/{branch}", self.default_remote()?),
        };
        Some(
            self.refs
                .as_ref()?
                .iter()
                .find(|r| r.name == tracking)
                .map_or_else(String::new, |r| r.commit().to_owned()),
        )
    }

    /// Whether the current branch diverged from its upstream only because
    /// you rewrote commits you had pushed, so a force push (not a merge or
    /// rebase) is what Sync should offer. `None` while that is unknown or
    /// stale.
    pub fn upstream_rewrite(&self) -> Option<UpstreamRewrite> {
        let name = self.current_branch()?;
        let branch = self.branch(name)?;
        let upstream = branch.upstream.as_deref()?;
        let info = self.history_tracking()?;
        let target = self.refs.as_ref()?.iter().find(|r| r.name == upstream)?;
        let diverged = branch.tracking.ahead > 0 && branch.tracking.behind > 0;
        (self.operation.is_none()
            && diverged
            && info.rewritten
            && info.upstream_oid.as_deref() == Some(target.commit()))
        .then(|| UpstreamRewrite {
            shared: self.is_shared_branch(name),
        })
    }

    /// The remote's default branch, or a name like `main` or `release/x`.
    fn is_shared_branch(&self, name: &str) -> bool {
        if crate::ops::is_shared_branch_name(name) {
            return true;
        }
        let (Some(refs), Some((remote, upstream))) = (self.refs.as_ref(), self.upstream_of(name))
        else {
            return false;
        };
        crate::worktrees::default_base(refs, Some(&remote))
            .is_some_and(|base| base == format!("{remote}/{upstream}"))
    }

    /// Pushing needs a checked-out branch with commits and a remote.
    pub fn can_push(&self) -> bool {
        self.operation.is_none()
            && self.current_branch().and_then(|b| self.branch(b)).is_some()
            && self.default_remote().is_some()
    }

    /// Whether the selection can be committed (see [`Self::commit_block_reason`]).
    pub fn can_commit(&self, amend: bool) -> bool {
        self.commit_block_reason(amend).is_none()
    }

    /// Why the selection cannot be committed now, or `None`. Amending
    /// needs a commit but may take nothing new.
    pub fn commit_block_reason(&self, amend: bool) -> Option<&'static str> {
        if let Some(reason) = self.amend_block_reason(amend) {
            return Some(reason);
        }
        let Some(status) = &self.status else {
            return Some("Reading the changes");
        };
        let mode = self.commit_mode();
        if mode == CommitMode::Rebase {
            return Some("Use Continue in the banner");
        }
        if status.has_conflicts() {
            return Some("Resolve conflicts first");
        }
        if mode.locks_picks() {
            return amend.then_some(if mode == CommitMode::Merge {
                "Commit the merge first"
            } else {
                "Commit the cherry-pick first"
            });
        }
        if self.identity_missing() {
            return Some(IDENTITY_MISSING_REASON);
        }
        if amend {
            return status.oid.is_none().then_some("No commits yet");
        }
        (self.selection.picked_count() == 0).then_some(commit_groups::NOTHING_INCLUDED_REASON)
    }

    /// Why an empty commit cannot be made now (the summary aside), or
    /// `None`: it needs every change unticked and one commit group.
    pub fn commit_empty_block_reason(&self) -> Option<&'static str> {
        match self.commit_mode() {
            CommitMode::Merge => return Some("Commit the merge first"),
            mode if mode.locks_picks() => return Some("Commit the cherry-pick first"),
            _ => {}
        }
        match self.commit_block_reason(false) {
            None => Some("Untick every file first"),
            Some(commit_groups::NOTHING_INCLUDED_REASON) if self.selection.has_groups() => {
                Some("Commit the groups first")
            }
            Some(commit_groups::NOTHING_INCLUDED_REASON) => None,
            reason => reason,
        }
    }
}

/// Which of a repository's diffs: the changes panel's, the commit details
/// panel's, Compare's or an All files card's; or Search's preview, which
/// shows a file (no diff) and only takes a draft; or the Files view's open
/// file, shown as a diff without changes that nothing picks from or writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffSlot {
    Changes,
    Commit,
    Compare,
    /// A file of a host's All files mode, by its index in the stream's
    /// [`StreamList::files`].
    Stream(StreamHost, u32),
    /// Search's preview of a working-copy file ([`RepoSearch::preview`]).
    Search,
    /// The Files view's open file ([`FilesView::file`], a
    /// [`DiffKind::File`]), read-only.
    Files,
}

impl DiffSlot {
    fn label(self) -> &'static str {
        match self {
            Self::Changes => DIFF_JOB_LABEL,
            Self::Commit => COMMIT_DIFF_JOB_LABEL,
            Self::Compare => COMPARE_DIFF_JOB_LABEL,
            Self::Stream(..) => STREAM_DIFF_JOB_LABEL,
            Self::Search => SEARCH_PREVIEW_JOB_LABEL,
            Self::Files => FILES_VIEW_JOB_LABEL,
        }
    }
}

/// A selected diff and its loading state.
#[derive(Debug, Clone)]
pub struct DiffState {
    target: DiffTarget,
    /// Load even when larger than [`LARGE_DIFF_BYTES`].
    full: bool,
    generation: u64,
    loading: bool,
    /// The load job, while queued or running.
    job: Option<JobId>,
    /// The generation `diff` was loaded as: what the pictures, sides and
    /// line states shown were read for.
    shown: Option<u64>,
    /// The fingerprint `diff` was loaded with (SSH hosts only, see
    /// [`JobOutput::Diff`]).
    shown_fingerprint: Option<u64>,
    /// The running load is a poll's reload ([`reload_slot_diff`]): one that
    /// finds what is shown may land quietly. Any other load (another file,
    /// Whole file, a diff option, commit groups) clears it.
    quiet: bool,
    /// What the running load reads changed: load again once it lands.
    rerun: bool,
    /// The load only cuts a loaded view again ([`commit_groups`]' view
    /// rebuild): it reads nothing, so it never picks up a change queued.
    rebuilding: bool,
    /// What the last load read (see [`diff_inputs`]); a status refresh that
    /// finds the same skips the reload.
    inputs: Option<DiffInputs>,
    diff: Option<FileDiff>,
    error: Option<GitError>,
    /// Which gaps between hunks the user opened.
    expansion: Expansion,
    /// The old side, read once a gap is opened or to learn what follows
    /// the last hunk.
    old: Option<Arc<OldFile>>,
    /// The old file's read, while it runs (each diff takes only its own:
    /// several diffs can read theirs at once).
    old_job: Option<JobId>,
    /// Blob whose read failed (or was too large): not read again.
    old_failed: Option<String>,
    /// Rows to show: the diff and the open gaps.
    layout: DiffLayout,
    /// The rows end with an empty line 1: the file is typed in and has no
    /// text ([`DiffLayout::add_blank_line`]).
    blank: bool,
    /// Both sides, when the image viewer shows the diff. Read while the
    /// diff loads, they show before it (see [`DiffState::images_pending`]).
    images: Option<ImageSides>,
    /// The image sides job, the diff generation it reads for and whether it
    /// reads before the diff.
    sides_job: Option<(JobId, u64, bool)>,
    /// What the read before the diff found, and the generation it was for.
    early_sides: Option<(u64, Option<ImageSides>)>,
    /// The generation whose `images` are the ones its diff shows.
    images_for: Option<u64>,
    /// The preview of a Markdown file, both sides compared.
    markdown: Option<Arc<MarkdownDiff>>,
    /// Which of the preview's gaps the user opened, and the rows it shows.
    folds: Folds,
    preview: PreviewLayout,
    /// The preview's pictures, read after the diff: the generation they
    /// were read for, which they are and their bytes.
    markdown_images: Option<MarkdownImages>,
    /// The pictures job and the diff generation it is for.
    images_job: Option<(JobId, u64)>,
    /// How the diff's text is coloured, found by the load job.
    syntax: Syntax,
    /// The state each line of either side starts in (kept while a reload
    /// computes them again).
    states: DiffStates,
    states_status: StatesStatus,
    /// The states job and the diff generation it is for.
    states_job: Option<(JobId, u64)>,
    /// The states job reads the old file: it is not read apart meanwhile.
    states_read_old: bool,
    /// The last Find in file matches, until the diff or its old file
    /// changes.
    found: FoundCache,
    /// The commit group view the diff shows of its file, when it shows part
    /// of its changes; its rows map back to the full diff's.
    view: Option<Arc<crate::commit_groups::LoadedView>>,
    /// `diff` holds `view`'s rows (not a draft's diff of them).
    view_live: bool,
    /// The view and picks the last load or rebuild was for (`None` without
    /// commit groups).
    view_spec: Option<crate::commit_groups::ViewSpec>,
    /// What the Files view's text changed since the last commit.
    changes: Option<TextChanges>,
}

impl DiffState {
    /// A load found exactly what is shown, and everything read after it
    /// (pictures, image sides, line states) is in: nothing to show again.
    /// Compares fingerprints worked out in the load job: the diffs
    /// themselves are never compared here.
    fn same_as_shown(&self, fingerprint: Option<u64>, group_view: bool) -> bool {
        let Some(shown) = self.shown else {
            return false;
        };
        self.quiet
            && fingerprint.is_some()
            && fingerprint == self.shown_fingerprint
            && !group_view
            && self.view.is_none()
            && self.error.is_none()
            && self.images_for == Some(shown)
            && self.images_job.is_none()
            && self.states_job.is_none()
    }

    fn new(target: DiffTarget, full: bool) -> Self {
        Self {
            target,
            full,
            generation: 0,
            loading: false,
            job: None,
            shown: None,
            shown_fingerprint: None,
            quiet: false,
            rerun: false,
            rebuilding: false,
            inputs: None,
            diff: None,
            error: None,
            expansion: Expansion::default(),
            old: None,
            old_job: None,
            old_failed: None,
            layout: DiffLayout::default(),
            blank: false,
            images: None,
            sides_job: None,
            early_sides: None,
            images_for: None,
            markdown: None,
            folds: Folds::default(),
            preview: PreviewLayout::default(),
            markdown_images: None,
            images_job: None,
            syntax: Syntax::plain(),
            states: DiffStates::default(),
            states_status: StatesStatus::None,
            states_job: None,
            states_read_old: false,
            found: FoundCache::default(),
            view: None,
            view_live: false,
            view_spec: None,
            changes: None,
        }
    }

    /// The commit group view the diff shows, when it shows part of its
    /// file's changes.
    pub fn group_view(&self) -> Option<&crate::commit_groups::LoadedView> {
        self.view.as_deref()
    }

    pub fn target(&self) -> &DiffTarget {
        &self.target
    }

    /// How the diff's text is coloured (plain until it loaded).
    pub fn syntax(&self) -> Syntax {
        self.syntax
    }

    /// The line states of the diff's sides, once found (see
    /// [`DiffState::states_status`]).
    pub fn line_states(&self) -> &DiffStates {
        &self.states
    }

    /// Whether the line states are known yet.
    pub fn states_status(&self) -> StatesStatus {
        self.states_status
    }

    /// The state a diff line starts in (the start until the states are
    /// known).
    pub fn state_before(
        &self,
        removed: bool,
        old_line: Option<u32>,
        new_line: Option<u32>,
    ) -> LineState {
        self.states.before(removed, old_line, new_line)
    }

    /// Both sides of an image diff, once read (see [`image::read_sides`]).
    /// While the diff loads, the sides read without it, if any.
    pub fn images(&self) -> Option<&ImageSides> {
        self.images.as_ref()
    }

    /// Whether the loaded diff is an image's whose sides are still being
    /// read (they were not the ones read while it loaded, or not yet).
    pub fn images_pending(&self) -> bool {
        self.images_for != Some(self.generation)
            && self
                .diff
                .as_ref()
                .is_some_and(|d| image::image_format(d, &self.target.path).is_some())
            && self.target.kind != DiffKind::Interdiff
    }

    /// The preview of a Markdown diff, once read (see
    /// [`markdown::read_sides`]).
    pub fn markdown(&self) -> Option<&MarkdownDiff> {
        self.markdown.as_deref()
    }

    /// The rows the preview shows: its blocks with the folded gaps.
    pub fn preview_layout(&self) -> &PreviewLayout {
        &self.preview
    }

    /// Picture `index` of the preview ([`MarkdownDiff::images`]), once read;
    /// `None` while reading or when it could not be read.
    pub fn markdown_image(&self, index: usize) -> Option<&MarkdownImage> {
        let markdown = self.markdown.as_deref()?;
        let images = self.markdown_images.as_ref()?;
        if images.refs != markdown.images {
            return None;
        }
        images.images.get(index)?.as_ref()
    }

    /// Whether the preview's pictures were read (none to read counts).
    pub fn markdown_images_ready(&self) -> bool {
        self.markdown.as_deref().is_none_or(|m| {
            m.images.is_empty()
                || self
                    .markdown_images
                    .as_ref()
                    .is_some_and(|i| i.refs == m.images)
        })
    }

    /// The rows to show (empty until the diff loaded).
    pub fn layout(&self) -> &DiffLayout {
        &self.layout
    }

    pub fn expansion(&self) -> &Expansion {
        &self.expansion
    }

    /// The old side, once read (see [`Runtime::expand_diff`]).
    pub fn old_file(&self) -> Option<&OldFile> {
        self.old.as_deref()
    }

    /// Blob id of the diff's old side, when it has one.
    fn old_oid(&self) -> Option<&str> {
        let diff = self.diff.as_ref()?;
        if diff.content != DiffContent::Text {
            return None;
        }
        diff.header
            .old_oid
            .as_deref()
            .filter(|oid| !oid.chars().all(|c| c == '0'))
    }

    /// The old file has to be read: gaps are open, the end of the file is
    /// unknown, or `for_find` (a find searches the lines between hunks).
    fn needs_old_file(&self, for_find: bool) -> bool {
        let Some(oid) = self.old_oid() else {
            return false;
        };
        // Without hunks there is nothing to place: only Show file reads it.
        let unplaced =
            !self.layout.end_known() && self.diff.as_ref().is_some_and(|d| !d.hunks.is_empty());
        let between_hunks = for_find && self.diff.as_ref().is_some_and(|d| !d.hunks.is_empty());
        (!self.expansion.is_empty() || unplaced || between_hunks)
            && self.old.is_none()
            && self.old_job.is_none()
            && !self.states_read_old
            && self.old_failed.as_deref() != Some(oid)
    }

    /// Drops an old file of another blob, then rebuilds the layout.
    fn relayout(&mut self) {
        self.found.clear();
        let stale = self
            .old
            .as_ref()
            .is_some_and(|old| self.old_oid() != Some(old.oid()));
        if stale {
            self.old = None;
        }
        self.layout = match &self.diff {
            Some(diff) => DiffLayout::build(diff, &self.expansion, self.old.as_deref()),
            None => DiffLayout::default(),
        };
        if self.blank {
            self.layout.add_blank_line();
        }
        if let Some(change) = self.changes.as_ref().and_then(TextChanges::opened) {
            let row = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            let (after, first) = (row(change.new), row(change.old + 1));
            self.layout.open_change(after, first, row(change.old_count));
        }
        self.relayout_preview();
    }

    /// Shows an empty line 1 after the rows, or no longer; whether that is
    /// new.
    fn set_blank(&mut self, blank: bool) -> bool {
        if self.blank == blank {
            return false;
        }
        self.blank = blank;
        self.relayout();
        true
    }

    fn relayout_preview(&mut self) {
        self.preview = match &self.markdown {
            Some(markdown) => {
                PreviewLayout::build(markdown, &self.folds, self.expansion.is_whole())
            }
            None => PreviewLayout::default(),
        };
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// The last loaded diff (kept while a reload runs).
    pub fn diff(&self) -> Option<&FileDiff> {
        self.diff.as_ref()
    }

    pub fn error(&self) -> Option<&GitError> {
        self.error.as_ref()
    }

    /// About how many bytes the diff keeps (its text, old file, image sides
    /// and pictures), for the stream's cache budget.
    fn approx_bytes(&self) -> usize {
        let side = |side: &image::SideImage| match side {
            image::SideImage::Loaded { bytes, .. } => bytes.len(),
            _ => 0,
        };
        let images = self
            .images
            .as_ref()
            .map_or(0, |i| side(&i.old) + side(&i.new));
        let pictures = self.markdown_images.as_ref().map_or(0, |m| {
            m.images.iter().flatten().map(|p| p.bytes.len()).sum()
        });
        let preview = self.markdown.as_ref().map_or(0, |m| m.blocks.len() * 256);
        self.diff.as_ref().map_or(0, FileDiff::heap_bytes)
            + self.old.as_ref().map_or(0, |o| o.heap_bytes())
            + self.changes.as_ref().map_or(0, TextChanges::heap_bytes)
            + images
            + pictures
            + preview
            + self.layout.row_count(false) * 16
    }
}

/// Owns everything the UI needs from the core. See the module docs.
pub struct Runtime {
    // Field order is drop order: the watcher stops before the scheduler.
    watcher: Option<RepoWatcher>,
    watch_error: Option<String>,
    scheduler: Arc<JobScheduler>,
    events: Receiver<Event>,
    backend: Arc<CliBackend>,
    runner: GitRunner,
    config: Config,
    config_path: Option<PathBuf>,
    repos: HashMap<PathBuf, RepoState>,
    /// What the open worktrees of a repository read once for all of them.
    shared: siblings::Shared,
    /// The action log's version last reported.
    log_seen: u64,
    git_log: git_log::GitLogView,
    diff_generation: u64,
    draft_limits: draft::DraftLimits,
    auto_fetch_override: Option<Duration>,
    /// Asks whether the connection is metered (tests fake it).
    metered_probe: Arc<dyn Fn() -> Metered + Send + Sync>,
    /// The last answer and when it came.
    metered: Option<(Metered, Instant)>,
    metered_job: Option<JobId>,
    /// Auto-fetch waits for a metered connection to end.
    auto_fetch_paused: bool,
    /// Repositories whose fetch just ended: their open sibling worktrees
    /// take the same next auto-fetch (one fetch serves them all).
    fetch_timers_to_share: Vec<PathBuf>,
    /// Repositories whose remote tags just changed (a fetch, a tag push or
    /// delete): their open sibling worktrees take them too.
    tags_to_share: Vec<PathBuf>,
    /// Events of synchronous calls, returned by the next poll.
    pending: Vec<RuntimeEvent>,
    /// Calls refused for unsaved edits, returned by the next poll too.
    refused: RefCell<Vec<RuntimeEvent>>,
    library: RepoLibrary,
    /// By [`path_key`].
    summaries: HashMap<String, RepoSummary>,
    /// The identities [`Runtime::load_identities`] read last.
    identities: Option<Vec<crate::identity::KnownIdentity>>,
    /// Home's identities and the signing keys, for commit profiles.
    profile_state: profiles::ProfileState,
    /// The operation logs the job worker writes (UX.md Operation log).
    oplog: Arc<crate::oplog::OpLog>,
    /// Sign-in and passphrase prompts of jobs (docs/ASKPASS.md).
    prompts: PromptBroker,
    summary_queue: VecDeque<PathBuf>,
    /// Keys of queued and running summary reads.
    summary_wanted: HashSet<String>,
    /// Running reads of Home on this computer: summaries, then worktrees.
    summary_running: usize,
    home: HomeReads,
    /// The week Activity asked for last (see [`activity::week_start`]) and
    /// what arrived of its events, by [`path_key`].
    activity_week: Option<i64>,
    activity_now: i64,
    activity_events: HashMap<String, RepoEvents>,
    /// The work left behind as last read, whatever the week, by
    /// [`path_key`].
    activity_left: HashMap<String, RepoLeft>,
    /// Events are read before any left-behind work.
    activity_queue: VecDeque<PathBuf>,
    activity_left_queue: VecDeque<PathBuf>,
    /// Keys of queued and running left-behind reads.
    activity_left_wanted: HashSet<String>,
    activity_running: usize,
    /// Home's and Activity's reads of repositories on SSH hosts.
    ssh_lane: ssh_hosts::SshLane,
    /// Finished jobs of Open on SSH host…, until taken.
    ssh_outputs: HashMap<JobId, SshOutput>,
    scans: HashMap<JobId, Vec<ScanHit>>,
    locations: HashMap<JobId, LocationCheck>,
    /// git's global `init.defaultBranch` as last read, or the fallback.
    default_branch: String,
    /// Folders (normalized) of removed worktrees that git could not fully
    /// delete; removing one again deletes the rest.
    leftover_worktrees: Arc<Mutex<HashSet<PathBuf>>>,
    /// The shelves deleted worktrees' changes went to.
    deleted_shelves: DeletedShelves,
    /// The lands that stopped, by the normalized path of the worktree the
    /// merge ran in.
    land_runs: HashMap<PathBuf, LandRun>,
    /// Setups on SSH hosts that may still run after their connection was lost.
    lost_setups: new_worktree::LostSetups,
    /// Worktree moves and locates: results, and what Edit → Undo takes back.
    worktree_moves: SharedMoves,
    /// How long a new worktree waits for its base's fetch.
    fetch_timeout: Duration,
    /// Where Open writes versions from the index and commits.
    versions_dir: Option<PathBuf>,
    /// Copies of files on SSH hosts, for apps on this computer.
    host_copies: HostCopies,
    /// Where the remotes' tags are kept between runs (`None`: not kept).
    remote_tags_dir: Option<PathBuf>,
    avatars: AvatarBook,
    /// Open in ▸'s apps, by file type.
    apps: AppBook,
    polling: Polling,
}

impl Runtime {
    /// Loads the config at `path`; a broken file falls back to the defaults
    /// and its error is returned alongside.
    pub fn load_config(path: Option<&Path>) -> (Config, Option<ConfigError>) {
        match path.map(Config::load) {
            None => (Config::default(), None),
            Some(Ok(config)) => (config, None),
            Some(Err(err)) => (Config::default(), Some(err)),
        }
    }

    /// Starts the runtime. Fails only when git is missing or too old.
    pub fn new(config: Config, config_path: Option<PathBuf>) -> Result<Self, GitError> {
        let runner = GitRunner::from_override(config.git_path.as_deref())?;
        Ok(Self::with_runner(config, config_path, runner))
    }

    /// Starts the runtime on an existing runner (tests pass one with a fixed
    /// identity); `config.git_path` is not consulted.
    pub fn with_runner(config: Config, config_path: Option<PathBuf>, runner: GitRunner) -> Self {
        let backend = Arc::new(CliBackend::new(runner.clone()));
        let (scheduler, events) =
            JobScheduler::new(backend.clone(), JobScheduler::default_workers());
        scheduler.set_policy(job_policy);
        let prompts = PromptBroker::new(Some(runner.clone()));
        scheduler.set_prompts(prompts.clone(), prompt_mode);
        let oplog = Arc::new(crate::oplog::OpLog::new());
        scheduler.set_oplog(Arc::clone(&oplog));
        scheduler.set_actions(runner.log().actions().clone(), git_log::is_action);
        let scheduler = Arc::new(scheduler);
        let weak: Weak<JobScheduler> = Arc::downgrade(&scheduler);
        let shared = siblings::Shared::default();
        let lists_wanted = shared.lists_wanted();
        let (watcher, watch_error) =
            match RepoWatcher::new(backend.clone(), DEFAULT_DEBOUNCE, move |repo, set| {
                // The worktree list is read once per repository, and the
                // badges have watches of their own (`siblings`).
                if set.contains(RefreshKind::Worktrees) {
                    lists_wanted
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(repo.to_path_buf());
                }
                let set = set
                    .without(RefreshKind::Worktrees)
                    .without(RefreshKind::WorktreeBadges);
                if let Some(scheduler) = weak.upgrade().filter(|_| !set.is_empty()) {
                    scheduler.request_refresh(repo, set);
                }
            }) {
                Ok(watcher) => (Some(watcher), None),
                Err(err) => (None, Some(err.to_string())),
            };
        Self {
            watcher,
            watch_error,
            scheduler,
            events,
            backend,
            runner,
            config,
            config_path,
            repos: HashMap::new(),
            shared,
            log_seen: 0,
            git_log: git_log::GitLogView::default(),
            diff_generation: 0,
            draft_limits: draft::DraftLimits::default(),
            auto_fetch_override: None,
            metered_probe: Arc::new(crate::metered::connection),
            metered: None,
            metered_job: None,
            auto_fetch_paused: false,
            fetch_timers_to_share: Vec::new(),
            tags_to_share: Vec::new(),
            pending: Vec::new(),
            refused: RefCell::default(),
            library: RepoLibrary::default(),
            summaries: HashMap::new(),
            identities: None,
            profile_state: profiles::ProfileState::default(),
            oplog,
            prompts,
            summary_queue: VecDeque::new(),
            summary_wanted: HashSet::new(),
            summary_running: 0,
            home: HomeReads::default(),
            activity_week: None,
            activity_now: 0,
            activity_events: HashMap::new(),
            activity_left: HashMap::new(),
            activity_queue: VecDeque::new(),
            activity_left_queue: VecDeque::new(),
            activity_left_wanted: HashSet::new(),
            activity_running: 0,
            ssh_lane: ssh_hosts::SshLane::default(),
            ssh_outputs: HashMap::new(),
            scans: HashMap::new(),
            locations: HashMap::new(),
            default_branch: FALLBACK_DEFAULT_BRANCH.to_owned(),
            leftover_worktrees: Arc::default(),
            deleted_shelves: DeletedShelves::default(),
            land_runs: HashMap::new(),
            lost_setups: Arc::default(),
            worktree_moves: Arc::default(),
            fetch_timeout: FETCH_TIMEOUT,
            versions_dir: crate::paths::versions_dir(),
            host_copies: HostCopies::default(),
            remote_tags_dir: crate::paths::cache_dir().map(|dir| dir.join("remote-tags")),
            avatars: AvatarBook::from_env(),
            apps: AppBook::system(),
            polling: Polling::default(),
        }
    }

    /// Ends the runtime as the app quits: cancels everything, waits for
    /// writes to end and [`QUIT_GRACE`] at most for the rest. Reads that did
    /// not stop by then go on until the process ends, so their code must stay
    /// loaded. (Dropping the runtime waits for all of them.)
    pub fn shut_down(mut self) {
        // Told first, so everything winds down while the watcher stops; the
        // loads and searches of open repositories stop as they are dropped.
        self.scheduler.cancel_all();
        self.repos.clear();
        if let Some(watcher) = self.watcher.take() {
            watcher.stop(QUIT_GRACE);
        }
        self.scheduler.shut_down(QUIT_GRACE);
    }

    /// Where Open writes versions (tests use a temporary folder).
    pub fn set_versions_dir(&mut self, dir: PathBuf) {
        self.versions_dir = Some(dir);
    }

    /// Where the remotes' tags and fetch times are kept between runs, `None` to keep them
    /// only in memory (tests use a temporary folder).
    pub fn set_remote_tags_dir(&mut self, dir: Option<PathBuf>) {
        self.remote_tags_dir = dir;
    }

    /// Open: the file of `side` in diff `slot` (in Changes, the conflicted
    /// file when one shows), as [`RuntimeEvent::VersionReady`]. The working
    /// copy is used as it is, on an SSH host through a copy
    /// ([`Self::host_copies`]); other versions are written to the versions
    /// folder.
    pub fn open_version(&self, key: &Path, slot: DiffSlot, side: VersionSide) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let target = match state.resolver_in(slot) {
            Some(conflict) => DiffTarget {
                kind: DiffKind::Unstaged,
                path: conflict.path().to_path_buf(),
                original_path: None,
                commit: None,
                ignore_whitespace: false,
            },
            _ => state.diff_in(slot)?.target().clone(),
        };
        self.submit_open_version(key, target, side)
    }

    /// Open, for File history: the file as its selected version has it
    /// (the working copy for Uncommitted changes; a deleting commit's
    /// `Shown` side is the file just before it), without loading its diff.
    pub fn open_file_version(&self, key: &Path, side: VersionSide) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        let target = state.file_version_target()?;
        self.submit_open_version(key, target, side)
    }

    fn submit_open_version(
        &self,
        key: &Path,
        target: DiffTarget,
        side: VersionSide,
    ) -> Option<JobId> {
        let dir = self.versions_dir.clone()?;
        let copies = self.host_copies_store();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, VERSION_JOB_LABEL, move |ctx| {
                    let opened = version::open_version(
                        ctx.backend(),
                        ctx.repo(),
                        &target,
                        side,
                        &dir,
                        ctx.cancel_token(),
                    )?;
                    match (opened, copies) {
                        (OpenedVersion::Here(path), _) => {
                            Ok(JobOutput::Version(OpenedFile { path, copy: None }))
                        }
                        (OpenedVersion::OnHost(url), Some(store)) => open_copy(&store, &url, ctx),
                        (OpenedVersion::OnHost(_), None) => Err(GitError::new(
                            VERSION_JOB_LABEL,
                            GitErrorKind::Other,
                            "no folder to keep copies of the host's files in",
                        )),
                    }
                })),
        )
    }

    pub fn git_version(&self) -> GitVersion {
        self.runner.version()
    }

    pub fn command_log(&self) -> &CommandLog {
        self.runner.log()
    }

    /// Why file watching is unavailable, if it is (refreshes then rely on focus).
    pub fn watch_error(&self) -> Option<&str> {
        self.watch_error.as_deref()
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut Config {
        &mut self.config
    }

    /// Writes the config back to where it was loaded from (no-op without a path).
    pub fn save_config(&self) -> Result<(), ConfigError> {
        match &self.config_path {
            Some(path) => self.config.save(path),
            None => Ok(()),
        }
    }

    /// Initializes a repository in the background (with starter files and a
    /// first commit as `options` asks). It joins the library when the job
    /// succeeds; open it after.
    pub fn create_repository(&mut self, path: &Path, options: CreateOptions) -> JobId {
        let path = normalize(path);
        let label = if options.existing {
            INIT_REPOSITORY_JOB_LABEL
        } else {
            CREATE_REPOSITORY_JOB_LABEL
        };
        self.scheduler
            .submit(JobSpec::write(path, label, RefreshSet::EMPTY, move |ctx| {
                let (repo, cancel, backend) = (ctx.repo(), ctx.cancel_token(), ctx.backend());
                backend.init(repo, &options.initial_branch, options.existing, cancel)?;
                new_repo::write_starter_files(repo, &options).map_err(|err| {
                    GitError::new("write starter files", GitErrorKind::Io, err.to_string())
                })?;
                if options.first_commit && new_repo::has_files(repo) {
                    backend.stage(repo, None, cancel)?;
                    backend.commit(repo, FIRST_COMMIT_MESSAGE, false, cancel)?;
                }
                Ok(JobOutput::Done)
            }))
    }

    /// Clones a repository in the background. It joins the library when the
    /// job succeeds; open it after. An `ssh://` path clones on that host,
    /// with its git and its sign-in. The parent folder is remembered for the
    /// next clone, a host's with the host.
    pub fn clone_repository(&mut self, url: &str, path: &Path, options: CloneOptions) -> JobId {
        let path = normalize(path);
        self.remember_clone_folder(&path);
        let url = url.to_owned();
        self.scheduler.submit(JobSpec::write(
            path,
            CLONE_REPOSITORY_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                ctx.about(crate::ops::worktree_object(ctx.repo()));
                let progress = Box::new(ctx.progress_sink());
                ctx.backend()
                    .clone(&url, ctx.repo(), &options, progress, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        ))
    }

    /// The initial branch Create and Initialize suggest: git's global
    /// `init.defaultBranch` as last read by [`Self::load_default_branch`],
    /// else [`FALLBACK_DEFAULT_BRANCH`].
    pub fn default_branch(&self) -> &str {
        &self.default_branch
    }

    /// Reads git's global `init.defaultBranch` in the background; when the
    /// job finishes, [`Self::default_branch`] has it.
    pub fn load_default_branch(&mut self) -> JobId {
        self.scheduler.submit(JobSpec::read(
            std::env::temp_dir(),
            DEFAULT_BRANCH_JOB_LABEL,
            |ctx| {
                ctx.backend()
                    .global_default_branch(ctx.cancel_token())
                    .map(JobOutput::DefaultBranch)
            },
        ))
    }

    /// Writes the commit-graph file of a new clone, so its first history,
    /// file history and blame loads are fast. A background job nobody waits
    /// on; it only adds a file under `objects/info`, so it runs as a read and
    /// never holds up opening the clone.
    fn write_commit_graph(&mut self, repo: &Path) -> JobId {
        self.scheduler.submit(
            JobSpec::read(repo, COMMIT_GRAPH_JOB_LABEL, |ctx| {
                ctx.backend()
                    .write_commit_graph(ctx.repo(), ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            })
            .with_priority(JobPriority::Background),
        )
    }

    // --- Repository library (UX.md Home) --------------------------------

    /// Loads the library from `path` (`None` keeps it in memory), importing
    /// the config's old recent list the first time. Returns a load problem.
    pub fn load_library(&mut self, path: Option<PathBuf>) -> Option<ConfigError> {
        let (library, error) = RepoLibrary::load(path, &self.config.known_repos);
        self.library = library;
        self.refresh_fold_rules();
        error
    }

    pub fn library(&self) -> &RepoLibrary {
        &self.library
    }

    /// Adds `path` (a repository folder, as a [`LocationCheck`] resolved it).
    pub fn library_add(&mut self, path: &Path) -> bool {
        let added = self.library.add(path, crate::library::now());
        self.library_changed(added)
    }

    pub fn library_remove(&mut self, path: &Path) -> bool {
        let removed = self.library.remove(path);
        self.library_changed(removed)
    }

    /// Brings the last removed repository back; returns its path.
    pub fn library_undo_remove(&mut self) -> Option<PathBuf> {
        let path = self.library.undo_remove();
        self.library_changed(path.is_some());
        path
    }

    pub fn library_rename(&mut self, path: &Path, name: &str) -> bool {
        let renamed = self.library.rename(path, name);
        self.library_changed(renamed)
    }

    pub fn library_pin(&mut self, path: &Path, pinned: bool) -> bool {
        let changed = self.library.set_pinned(path, pinned);
        self.library_changed(changed)
    }

    /// Moves the entry of `old` to `new` (see [`RepoLibrary::relocate`]);
    /// its summary is read again.
    pub fn library_relocate(&mut self, old: &Path, new: &Path) -> bool {
        let moved = self.library.relocate(old, new);
        if moved {
            // Its linked worktrees still point at the old folder.
            // fs: local (Change location… is greyed on SSH hosts)
            if new.exists() {
                self.repair_worktrees(new);
            }
            self.summaries.remove(&path_key(old));
            self.home.forget(old);
            self.summaries.remove(&path_key(&normalize(new)));
        }
        self.library_changed(moved)
    }

    /// Saves the library after a change and reports it with the next poll.
    fn library_changed(&mut self, changed: bool) -> bool {
        if changed {
            let error = self.library.save().err().map(|e| e.to_string());
            self.pending.push(RuntimeEvent::LibraryChanged { error });
        }
        changed
    }

    /// Reads the summaries of `paths` (library entries) in the background, a
    /// few at a time; each arrives as [`RuntimeEvent::SummaryLoaded`].
    /// Paths already queued are not read twice.
    pub fn load_summaries(&mut self, paths: &[PathBuf]) {
        for path in paths {
            if self.summary_wanted.insert(path_key(path)) {
                if crate::ssh::Location::is_ssh(path) {
                    self.queue_ssh_summary(path.clone());
                } else {
                    self.summary_queue.push_back(path.clone());
                }
            }
        }
        self.submit_summaries();
    }

    pub fn summary(&self, path: &Path) -> Option<&RepoSummary> {
        self.summaries.get(&path_key(path))
    }

    /// Reads the week from `start` (Unix seconds, see
    /// [`activity::week_start`]) of every repository of the library in the
    /// background, a few at a time, and the work left behind in each: the
    /// left-behind work is kept across weeks and read again only with
    /// `left` (or when it has not been read). Every week's events are read
    /// before any left-behind work; each read arrives as
    /// [`RuntimeEvent::ActivityLoaded`]. Asking for another week drops what
    /// was read of the last one's events. `now` tells the current week
    /// ([`activity::left_for_week`]). Returns the repositories it reads, in
    /// library order.
    pub fn load_activity(&mut self, start: i64, now: i64, left: bool) -> Vec<PathBuf> {
        if self.activity_week != Some(start) {
            self.activity_events.clear();
        }
        self.activity_week = Some(start);
        self.activity_now = now;
        let repos: Vec<PathBuf> = self
            .library
            .entries()
            .iter()
            .map(|e| e.path.clone())
            .collect();
        let ssh = |p: &&PathBuf| crate::ssh::Location::is_ssh(p);
        self.activity_queue = repos.iter().filter(|p| !ssh(p)).cloned().collect();
        let mut ssh_left = Vec::new();
        for path in &repos {
            let key = path_key(path);
            if (left || !self.activity_left.contains_key(&key))
                && self.activity_left_wanted.insert(key)
            {
                if ssh(&path) {
                    ssh_left.push(path.clone());
                } else {
                    self.activity_left_queue.push_back(path.clone());
                }
            }
        }
        let ssh_events: Vec<PathBuf> = repos.iter().filter(ssh).cloned().collect();
        self.queue_ssh_activity(start, &ssh_events, &ssh_left);
        self.submit_activity();
        repos
    }

    /// What arrived of `path`'s activity for the week asked for last: its
    /// events once read, and the left-behind work last read kept to that
    /// week; `None` before either.
    pub fn activity(&self, path: &Path) -> Option<RepoActivity> {
        let start = self.activity_week?;
        let key = path_key(path);
        let events = self.activity_events.get(&key);
        let left = self.activity_left.get(&key);
        (events.is_some() || left.is_some())
            .then(|| activity::combine(events, left, start, self.activity_now))
    }

    /// Activity reads are queued or running.
    pub fn activity_busy(&self) -> bool {
        self.activity_running > 0
            || !self.activity_queue.is_empty()
            || !self.activity_left_queue.is_empty()
            || self.ssh_lane.activity_busy()
    }

    fn submit_activity(&mut self) {
        let Some(start) = self.activity_week else {
            return;
        };
        while self.activity_running < ACTIVITY_JOBS {
            if let Some(path) = self.activity_queue.pop_front() {
                self.activity_running += 1;
                self.scheduler
                    .submit(JobSpec::read(path, ACTIVITY_JOB_LABEL, move |ctx| {
                        let read = activity::read_events(
                            ctx.backend(),
                            ctx.repo(),
                            start,
                            ctx.cancel_token(),
                        );
                        Ok(JobOutput::ActivityEvents(Box::new(read)))
                    }));
            } else if let Some(path) = self.activity_left_queue.pop_front() {
                self.activity_running += 1;
                self.scheduler
                    .submit(JobSpec::read(path, ACTIVITY_JOB_LABEL, move |ctx| {
                        let read =
                            activity::read_left(ctx.backend(), ctx.repo(), ctx.cancel_token());
                        Ok(JobOutput::ActivityLeft(Box::new(read)))
                    }));
            } else {
                return;
            }
        }
    }

    fn submit_summaries(&mut self) {
        while self.summary_running < SUMMARY_JOBS {
            let Some(path) = self.summary_queue.pop_front() else {
                // Every main checkout first, then the linked worktrees.
                let Some((path, read)) = self.home.next() else {
                    return;
                };
                self.summary_running += 1;
                self.scheduler
                    .submit(JobSpec::read(path, HOME_WORKTREES_JOB_LABEL, move |ctx| {
                        run_home_read(read, ctx)
                    }));
                continue;
            };
            let root = self
                .library
                .get(&path)
                .is_some_and(|e| e.root_commit.is_none());
            self.summary_running += 1;
            self.scheduler
                .submit(JobSpec::read(path, SUMMARY_JOB_LABEL, move |ctx| {
                    let summary = read_summary(ctx.backend(), ctx.repo(), root, ctx.cancel_token());
                    Ok(JobOutput::Summary(Box::new(summary)))
                }));
        }
    }

    /// Looks for repositories under `root`, `depth` levels down; progress
    /// and the end come as [`RuntimeEvent::Job`], the hits from
    /// [`Runtime::take_scan`].
    pub fn scan(&mut self, root: &Path, depth: usize) -> JobId {
        self.config.last_scan_folder = Some(root.to_path_buf());
        let _ = self.save_config();
        self.scheduler
            .submit(JobSpec::read(normalize(root), SCAN_JOB_LABEL, move |ctx| {
                let mut sink = ctx.progress_sink();
                let hits = scan::scan(ctx.repo(), depth, ctx.cancel_token(), |folders, found| {
                    sink(scan_progress(folders, found));
                })?;
                Ok(JobOutput::Scan(hits))
            }))
    }

    /// The hits of a finished scan (once).
    pub fn take_scan(&mut self, job: JobId) -> Option<Vec<ScanHit>> {
        self.scans.remove(&job)
    }

    /// Resolves `path` to its repository, comparing its root commit with the
    /// one recorded for library entry `expected_for` (Change location).
    /// The result comes from [`Runtime::take_location`].
    pub fn check_location(&mut self, path: &Path, expected_for: Option<&Path>) -> JobId {
        let expected = expected_for
            .and_then(|old| self.library.get(old))
            .and_then(|e| e.root_commit.clone());
        let path = normalize(path);
        self.scheduler
            .submit(JobSpec::read(path, LOCATION_JOB_LABEL, move |ctx| {
                check_location(
                    ctx.backend(),
                    ctx.repo(),
                    expected.as_deref(),
                    ctx.cancel_token(),
                )
                .map(|check| JobOutput::Location(Box::new(check)))
            }))
    }

    /// The result of a finished [`Runtime::check_location`] (once).
    pub fn take_location(&mut self, job: JobId) -> Option<LocationCheck> {
        self.locations.remove(&job)
    }

    /// Opens `path` (any folder inside a worktree). Returns the key used for
    /// every other call; opening an already open repository returns its key.
    pub fn open(&mut self, path: &Path) -> PathBuf {
        let key = normalize(path);
        if self.repos.contains_key(&key) {
            return key;
        }
        self.stop_reading_badge(&key);
        let mut state = RepoState::new(key.clone());
        state.tree_modes = self.config.file_tree;
        state.drafts.limits = self.draft_limits;
        let ssh = crate::ssh::Location::is_ssh(&key);
        if ssh {
            state.poll.mode = self.polling.forced.unwrap_or(WatchMode::Ssh);
        }
        self.repos.insert(key.clone(), state);
        if ssh {
            self.open_on_hosts();
        } else {
            self.submit_open(&key);
        }
        key
    }

    /// Resolves worktree `key` (label [`OPEN_JOB_LABEL`]).
    fn submit_open(&mut self, key: &Path) {
        let job = self
            .scheduler
            .submit(JobSpec::read(key, OPEN_JOB_LABEL, |ctx| {
                let (repo, cancel, backend) = (ctx.repo(), ctx.cancel_token(), ctx.backend());
                let paths = backend.repo_paths(repo, cancel)?;
                let toplevel = if paths.bare {
                    repo.to_path_buf()
                } else {
                    backend.toplevel(repo, cancel)?
                };
                // Read here: on macOS it runs `mount`.
                let remote = crate::remote_fs::is_remote(&toplevel)
                    || crate::remote_fs::is_remote(&paths.common_dir);
                Ok(JobOutput::Opened {
                    toplevel,
                    paths,
                    remote,
                })
            }));
        if let Some(state) = self.repos.get_mut(key) {
            state.open_job = Some(job);
        }
    }

    /// Closes a repository: cancels its jobs, stops watching, drops its state.
    pub fn close(&mut self, key: &Path) {
        self.sibling_closing(key);
        self.scheduler.cancel_repo(key);
        if let Some(watcher) = &self.watcher {
            watcher.unwatch(key);
        }
        self.repos.remove(key);
    }

    /// Reads `kinds` again, and what is shown of the files with the status.
    pub fn refresh(&mut self, key: &Path, kinds: RefreshSet) {
        self.find_again(key);
        if let Some(state) = self
            .repos
            .get_mut(key)
            .filter(|s| s.is_ready() && !s.missing)
        {
            state.host_stamps.forget();
            self.scheduler
                .request_refresh(key, kinds.without(RefreshKind::WorktreeBadges));
            if kinds.contains(RefreshKind::WorktreeBadges) {
                self.refresh_badges(key, false);
            }
        }
    }

    /// Brings back a worktree whose folder went missing and is there again
    /// (moved back, or linked anew by Locate…), with its unsaved edits.
    fn find_again(&mut self, key: &Path) {
        let Some(state) = self.repos.get_mut(key).filter(|s| s.missing) else {
            return;
        };
        let (Some(toplevel), Some(paths)) = (&state.toplevel, &state.paths) else {
            return;
        };
        if worktree_gone(toplevel) {
            return;
        }
        state.missing = false;
        let forced = self.polling.forced == Some(WatchMode::Unavailable);
        if let Some(watcher) = self.watcher.as_ref().filter(|_| !forced) {
            let target = WatchTarget::new(key, toplevel, paths);
            if let Err(err) = watcher.watch(&target) {
                self.watch_error = Some(err.to_string());
            }
        }
    }

    pub fn set_history_scope(&mut self, key: &Path, scope: crate::graph::HistoryScope) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if state.history_scope == scope {
            return;
        }
        state.history_scope = scope;
        if state.is_ready() {
            state.graph_dirty_since = Some(Instant::now() - GRAPH_RELOAD_DELAY);
        }
    }

    /// The window regained focus: refresh `key` in case file events were missed.
    pub fn on_focus(&mut self, key: &Path) {
        self.refresh(key, RefreshSet::on_focus());
        self.refresh_badges(key, true);
        // The global config is not watched.
        if self
            .repos
            .get(key)
            .is_some_and(|s| s.is_ready() && !s.missing)
        {
            identity::submit_identity(&self.scheduler, key);
        }
    }

    /// Shows the diff of `target` (or nothing). A diff over the size limit
    /// loads only with `full`. The diff reloads after every status refresh.
    pub fn select_diff(&mut self, key: &Path, target: Option<DiffTarget>, full: bool) {
        if let Some(state) = self.repos.get_mut(key) {
            state.conflict = None;
        }
        self.select_slot(key, DiffSlot::Changes, target, full);
    }

    /// Loads the details of commit `oid` (a full or unique hash); they arrive
    /// as [`RuntimeEvent::CommitLoaded`]. Clears the commit file diff.
    pub fn load_commit(&mut self, key: &Path, oid: &str) {
        let Some(state) = self.repos.get_mut(key).filter(|s| s.is_ready()) else {
            return;
        };
        if state.commit_requested.as_deref() == Some(oid) {
            return;
        }
        state.commit_requested = Some(oid.to_owned());
        state.commit_diff = None;
        refresh_streams(
            &self.scheduler,
            &self.config,
            state,
            &mut self.diff_generation,
            &mut self.pending,
        );
        let oid = oid.to_owned();
        self.scheduler
            .submit(JobSpec::read(key, COMMIT_DETAILS_JOB_LABEL, move |ctx| {
                ctx.backend()
                    .commit_details(ctx.repo(), &oid, ctx.cancel_token())
                    .map(|details| JobOutput::Commit(Box::new(details)))
            }));
    }

    /// Shows the diff of `path` in the loaded commit (or nothing).
    pub fn select_commit_file(&mut self, key: &Path, path: Option<&Path>, full: bool) {
        let target = path.and_then(|path| {
            let commit = self.repos.get(key)?.commit.as_ref()?;
            let file = commit.files.iter().find(|f| f.path == path)?;
            Some(commit_file_target(commit, file))
        });
        self.select_slot(key, DiffSlot::Commit, target, full);
    }

    fn select_slot(&mut self, key: &Path, slot: DiffSlot, target: Option<DiffTarget>, full: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(target) = target else {
            if let Some(current) = state.slot_mut(slot) {
                *current = None;
            }
            if slot == DiffSlot::Changes {
                leave_draft(&self.scheduler, state, slot);
            }
            return;
        };
        let target = shown_target(&self.config, state, target);
        if slot == DiffSlot::Changes {
            leave_draft_for(&self.scheduler, state, slot, &target.path);
        }
        let Some(current) = state.slot_mut(slot) else {
            return;
        };
        let same = current.as_ref().is_some_and(|d| d.target == target);
        let retry = same
            && current
                .as_ref()
                .is_some_and(|d| d.error.is_some() && !d.loading);
        if same && !retry && current.as_ref().is_some_and(|d| d.full || !full) {
            return;
        }
        let full = full || (retry && current.as_ref().is_some_and(|d| d.full));
        let keep = current.take().filter(|_| same);
        let mut next = DiffState::new(target, full);
        if let Some(keep) = keep {
            next.diff = keep.diff;
            next.expansion = keep.expansion;
            next.old = keep.old;
            next.old_failed = keep.old_failed;
            next.layout = keep.layout;
            next.images = keep.images;
            next.markdown = keep.markdown;
            next.folds = keep.folds;
            next.preview = keep.preview;
            next.markdown_images = keep.markdown_images;
        }
        *current = Some(next);
        self.diff_generation += 1;
        submit_diff(&self.scheduler, state, slot, self.diff_generation);
    }

    /// Saves the lists of patterns that pick each diff header's counts and
    /// counts the diffs shown again; [`RuntimeEvent::DiffChanged`] follows
    /// for each. Counting runs here: the lists change only from Settings,
    /// and a block's count is capped ([`crate::diff::counts`]).
    pub fn set_change_counts(&mut self, counts: ChangeCounts) -> Result<(), ConfigError> {
        if self.config.change_counts == counts {
            return Ok(());
        }
        let rules = Arc::new(counts.rules());
        self.config.change_counts = counts;
        for (key, state) in &mut self.repos {
            state.counts = Arc::clone(&rules);
            for slot in state.diff_slots() {
                let Some(shown) = state.diff_mut(slot) else {
                    continue;
                };
                // An open file has no changes to count.
                if shown.target.kind == DiffKind::File {
                    continue;
                }
                let path = shown.target.path.clone();
                let Some(diff) = shown.diff.as_mut() else {
                    continue;
                };
                let counts = rules.counts(&path, diff);
                if diff.counts != counts {
                    diff.counts = counts;
                    self.pending.push(RuntimeEvent::DiffChanged {
                        repo: key.clone(),
                        slot,
                    });
                }
            }
        }
        self.save_config()
    }

    /// Whether read-only diffs leave out whitespace changes (saved in the
    /// config). Changing it reloads the read-only diffs shown, keeping
    /// Show whole file; [`RuntimeEvent::DiffChanged`] follows for each.
    pub fn set_diff_ignore_whitespace(&mut self, on: bool) -> Result<(), ConfigError> {
        if self.config.diff_ignore_whitespace != on {
            self.config.diff_ignore_whitespace = on;
            let keys: Vec<PathBuf> = self.repos.keys().cloned().collect();
            for key in keys {
                let mut slots = vec![DiffSlot::Changes, DiffSlot::Commit, DiffSlot::Compare];
                if let Some(state) = self.repos.get(&key) {
                    slots.extend(state.streams.loaded_slots());
                }
                for slot in slots {
                    self.reselect_whitespace(&key, slot);
                }
                self.stream_whitespace_changed(&key, None);
            }
        }
        self.save_config()
    }

    /// Shows the whitespace changes of the diff in `slot` while whitespace
    /// is ignored (Show changes on a whitespace-only file's card), for this
    /// session; [`RuntimeEvent::DiffChanged`] follows.
    pub fn show_whitespace(&mut self, key: &Path, slot: DiffSlot) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(diff) = state.diff_in(slot) else {
            return;
        };
        if !diff.target.ignore_whitespace {
            return;
        }
        let shown = DiffTarget {
            ignore_whitespace: false,
            ..diff.target.clone()
        };
        state.whitespace_shown.insert(shown);
        self.reselect_whitespace(key, slot);
        if let DiffSlot::Stream(host, file) = slot {
            self.stream_whitespace_changed(key, Some((host, file)));
        }
    }

    /// Selects the diff in `slot` again for the current whitespace setting
    /// (nothing when it would not change), keeping Show whole file.
    fn reselect_whitespace(&mut self, key: &Path, slot: DiffSlot) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(diff) = state.diff_in(slot) else {
            return;
        };
        if !diff.target.kind.ignores_whitespace() {
            return;
        }
        let target = diff.target.clone();
        let (full, whole) = (diff.full, diff.expansion.is_whole());
        let (old, old_failed) = (diff.old.clone(), diff.old_failed.clone());
        self.select_slot(key, slot, Some(target.clone()), full);
        let Some(diff) = self
            .repos
            .get_mut(key)
            .and_then(|s| s.diff_mut(slot))
            .filter(|d| d.target != target)
        else {
            return;
        };
        // The same file on both sides: its old side and Show whole file
        // carry over.
        diff.old = old;
        diff.old_failed = old_failed;
        diff.expansion.set_whole(whole);
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot,
        });
    }

    /// Opens part of a gap between the hunks of a diff (see
    /// [`DiffLayout::expanders`]). The old file is read first if needed;
    /// [`RuntimeEvent::DiffChanged`] follows either way.
    pub fn expand_diff(&mut self, key: &Path, slot: DiffSlot, gap: usize, how: Expand) {
        self.change_expansion(key, slot, |e| e.expand(gap, how));
    }

    /// Shows every line of the file in a diff, or only the hunks again
    /// (in the Markdown preview: every block, or the changed ones with
    /// their gaps closed).
    pub fn show_whole_diff(&mut self, key: &Path, slot: DiffSlot, whole: bool) {
        if let Some(diff) = self
            .repos
            .get_mut(key)
            .and_then(|state| state.diff_mut(slot))
        {
            diff.folds.clear();
        }
        self.change_expansion(key, slot, |e| e.set_whole(whole));
    }

    /// Opens part of gap `gap` of a Markdown diff's preview (see
    /// [`markdown::PreviewRow::Gap`]); [`RuntimeEvent::DiffChanged`]
    /// follows.
    pub fn expand_markdown(&mut self, key: &Path, slot: DiffSlot, gap: usize, how: Expand) {
        let Some(diff) = self
            .repos
            .get_mut(key)
            .and_then(|state| state.diff_mut(slot))
        else {
            return;
        };
        if diff.markdown.is_none() {
            return;
        }
        diff.folds.expand(gap, how);
        diff.relayout_preview();
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot,
        });
    }

    fn change_expansion(
        &mut self,
        key: &Path,
        slot: DiffSlot,
        change: impl FnOnce(&mut Expansion),
    ) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        // An open file always shows whole.
        let Some(diff) = state
            .diff_mut(slot)
            .filter(|d| d.target.kind != DiffKind::File)
        else {
            return;
        };
        change(&mut diff.expansion);
        if submit_old_file(&self.scheduler, state, slot) {
            return;
        }
        if let Some(diff) = state.diff_mut(slot) {
            diff.relayout();
        }
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot,
        });
    }

    /// Shows the Changes view's diff of `path` (see [`changes::diff_target`]),
    /// or its conflicts when it is conflicted (see [`RepoState::conflict`]).
    pub fn select_change(&mut self, key: &Path, path: &Path, full: bool) {
        let Some(state) = self.repos.get(key) else {
            return;
        };
        if let Some(kind) = state.conflict_kind(path) {
            let same = state.conflict.as_ref().is_some_and(|c| c.path == path);
            if same
                && state
                    .conflict
                    .as_ref()
                    .is_some_and(|c| c.loading || c.error.is_none())
            {
                return;
            }
            if !same {
                self.select_diff(key, None, false);
            }
            let Some(state) = self.repos.get_mut(key) else {
                return;
            };
            if !same {
                state.conflict = Some(ConflictState::new(path.to_path_buf(), kind));
                leave_draft_for(&self.scheduler, state, DiffSlot::Changes, path);
            }
            self.diff_generation += 1;
            submit_conflict(
                &self.scheduler,
                state,
                DiffSlot::Changes,
                self.diff_generation,
            );
            return;
        }
        // An ignored folder has no diff of its own.
        if state.ignored_folder(path) {
            self.select_diff(key, None, false);
            return;
        }
        let target = state.change_target(path);
        if let Some(target) = target {
            self.select_diff(key, Some(target), full);
        }
    }

    /// Shows the diff of the side that changed (or the only side) of the
    /// conflict without blocks `slot` shows (One file's or a Changes
    /// card's), read-only against the merge base, or its card again.
    pub fn show_conflict_changes(&mut self, key: &Path, slot: DiffSlot, on: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if state
            .conflict_in(slot)
            .is_none_or(|c| c.changes == on || c.changed_stage().is_none())
        {
            return;
        }
        if let DiffSlot::Stream(StreamHost::Changes, file) = slot {
            stream::show_card_changes(&self.scheduler, state, file, on, &mut self.diff_generation);
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot,
            });
            return;
        }
        let Some(conflict) = state.conflict.as_mut() else {
            return;
        };
        let Some(stage) = conflict.changed_stage() else {
            return;
        };
        conflict.changes = on;
        let target = on.then(|| DiffTarget {
            kind: DiffKind::ConflictSide { stage },
            path: conflict.path.clone(),
            original_path: None,
            commit: None,
            ignore_whitespace: false,
        });
        self.select_slot(key, DiffSlot::Changes, target, false);
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot: DiffSlot::Changes,
        });
    }

    /// Includes or excludes whole files in the commit selection.
    pub fn pick_files(&mut self, key: &Path, paths: &[PathBuf], include: bool) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        if state.commit_mode().locks_picks() {
            return false;
        }
        let changed = state.selection.pick_files(paths, include);
        self.selection_changed(key, changed)
    }

    /// Includes or excludes every file shown (every file without a filter).
    pub fn pick_all(&mut self, key: &Path, include: bool) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        if state.commit_mode().locks_picks() {
            return false;
        }
        if state.change_filter.is_active() {
            let paths = state.shown_paths();
            state.selection.pick_files(&paths, include);
        } else {
            state.selection.pick_all(include);
        }
        self.selection_changed(key, true)
    }

    /// Shows only the changed files `filter` lets through.
    pub fn set_change_filter(&mut self, key: &Path, filter: ChangeFilter) {
        if let Some(state) = self.repos.get_mut(key) {
            state.change_filter_text(&state.change_filter.text.clone(), &filter.text);
            state.change_filter = filter;
            state.rebuild_changes();
        }
        self.sync_ignore_rules(key);
    }

    /// Picks or unpicks lines of the Changes diff (a hunk header takes its
    /// hunk). False when its lines cannot be picked.
    pub fn pick_lines(&mut self, key: &Path, lines: &[usize], include: bool) -> bool {
        self.pick_lines_in(key, DiffSlot::Changes, lines, include)
    }

    /// [`Self::pick_lines`] of a Changes diff: the Changes slot's or a
    /// Changes card's.
    pub fn pick_lines_in(
        &mut self,
        key: &Path,
        slot: DiffSlot,
        lines: &[usize],
        include: bool,
    ) -> bool {
        let Some(state) = self
            .repos
            .get_mut(key)
            .filter(|s| s.can_pick_lines_in(slot) && !s.commit_mode().locks_picks())
        else {
            return false;
        };
        // A view's rows are picked as the full diff's.
        let diff = draft::target_diff_ref(&state.diff, &state.streams, slot);
        let changed = match diff.and_then(|d| Some((d, d.full_lines(lines)?))) {
            Some((diff, (full, rows))) => {
                state
                    .selection
                    .pick_lines(&diff.target.path, full, &rows, include)
            }
            None => false,
        };
        self.selection_changed(key, changed)
    }

    fn selection_changed(&mut self, key: &Path, changed: bool) -> bool {
        if changed {
            if let Some(state) = self.repos.get_mut(key) {
                refresh_diff_picks(state);
                refresh_stream_picks(state);
                if state.change_filter.uses_picks() || state.group_view_changes() {
                    state.rebuild_changes();
                }
                commit_groups::refresh_views(&self.scheduler, state, &mut self.diff_generation);
            }
            self.pending.push(RuntimeEvent::SelectionChanged {
                repo: key.to_path_buf(),
            });
        }
        changed
    }

    /// Stages `paths` (worktree-root relative, as in status), or everything.
    pub fn stage(&self, key: &Path, paths: Option<Vec<PathBuf>>) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            STAGE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(paths.as_deref().and_then(Object::files));
                ctx.backend()
                    .stage(&toplevel, paths.as_deref(), ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Unstages `paths`, or everything. Staged renames take their source along.
    pub fn unstage(&self, key: &Path, paths: Option<Vec<PathBuf>>) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let status = self.repos.get(key).and_then(RepoState::status);
        let paths = match (paths, status) {
            (Some(paths), Some(status)) => Some(changes::with_rename_sources(status, &paths)),
            (paths, _) => paths,
        };
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNSTAGE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(paths.as_deref().and_then(Object::files));
                ctx.backend()
                    .unstage(&toplevel, paths.as_deref(), ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Stages, unstages or discards the selected lines (indices into the
    /// selected diff; a hunk header takes its whole hunk). `None` when the
    /// diff does not allow it or no change is selected.
    pub fn apply_lines(&self, key: &Path, lines: &[usize], mode: PatchMode) -> Option<JobId> {
        self.apply_lines_in(key, DiffSlot::Changes, lines, mode)
    }

    /// [`Self::apply_lines`] on a Changes diff: the Changes slot's or a
    /// Changes card's.
    pub fn apply_lines_in(
        &self,
        key: &Path,
        slot: DiffSlot,
        lines: &[usize],
        mode: PatchMode,
    ) -> Option<JobId> {
        let state = self.repos.get(key)?;
        if mode == PatchMode::Discard {
            let path = state.diff_in(slot)?.target.path.clone();
            self.clear_of_unsaved(key, &WriteReach::Files(vec![path]))?;
        }
        if !state.can_apply_lines_in(slot, mode) {
            return None;
        }
        let toplevel = self.toplevel_of(key)?;
        // A view's rows apply as the full diff's (its header has the real
        // blob ids).
        let (diff_state, diff, lines) = state.full_lines(slot, lines)?;
        let path = diff_state.target.path.clone();
        let git_path = path.to_string_lossy().replace('\\', "/");
        let patch = build_patch(diff, &git_path, &lines, mode)?;
        let real = |oid: &Option<String>| {
            oid.as_ref()
                .filter(|o| !o.chars().all(|c| c == '0'))
                .cloned()
        };
        let (old, new) = (&diff.header.old_oid, &diff.header.new_oid);
        let against_head = diff_state.target.kind == DiffKind::Head;
        let guard = match mode {
            // Against HEAD only the working tree matters.
            PatchMode::Discard if against_head => PatchGuard {
                path: path.clone(),
                index_oid: None,
                worktree_oid: real(new),
            },
            PatchMode::Stage => PatchGuard {
                path: path.clone(),
                index_oid: real(old),
                worktree_oid: None,
            },
            PatchMode::Unstage => PatchGuard {
                path: path.clone(),
                index_oid: real(new),
                worktree_oid: None,
            },
            PatchMode::Discard => PatchGuard {
                path: path.clone(),
                index_oid: real(old),
                worktree_oid: real(new),
            },
        };
        let label = match mode {
            PatchMode::Stage => STAGE_JOB_LABEL,
            PatchMode::Unstage => UNSTAGE_JOB_LABEL,
            PatchMode::Discard => DISCARD_JOB_LABEL,
        };
        Some(self.scheduler.submit(JobSpec::write(
            key,
            label,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                ctx.about(Object::files(&[&path]));
                let backups = if mode == PatchMode::Discard {
                    backend.backup(&toplevel, std::slice::from_ref(&path), cancel)?
                } else {
                    Vec::new()
                };
                backend.apply_patch(&toplevel, &patch, mode, &guard, cancel)?;
                Ok(if mode == PatchMode::Discard {
                    let backup = DiscardBackup::after(backend, &toplevel, backups);
                    JobOutput::Discarded(Box::new(backup))
                } else {
                    JobOutput::Done
                })
            },
        )))
    }

    /// Restores `paths` to HEAD (index and working tree; untracked files
    /// are deleted, a staged rename takes its source along), after backing
    /// up their current content for [`Runtime::undo_discard`]. Unsaved edits
    /// of theirs go too, once the files are discarded: undoing brings them
    /// back. In a commit group view a file split by lines loses only the
    /// view's lines (its unsaved edits are saved or discarded first).
    pub fn discard_files(&mut self, key: &Path, paths: Vec<PathBuf>) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let status = state.status()?;
        if paths.is_empty() {
            return None;
        }
        // In a commit group view a file it holds in part loses only the
        // view's lines (`git apply -R` on the working tree: a new file's
        // too).
        let mut parts: Vec<(DiffTarget, Vec<changes::LineKey>)> = Vec::new();
        let paths: Vec<PathBuf> = match state.group_view() {
            None => paths,
            Some(view) => paths
                .into_iter()
                .filter(|path| match state.selection.view_keys(view, path) {
                    None => true,
                    Some(keys) => {
                        let target = changes::diff_target(status, path);
                        if matches!(target.kind, DiffKind::Head | DiffKind::Untracked)
                            && target.original_path.is_none()
                        {
                            parts.push((target, keys));
                        }
                        false
                    }
                })
                .collect(),
        };
        if paths.is_empty() && parts.is_empty() {
            return None;
        }
        let split = parts.iter().map(|(t, _)| t.path.clone()).collect();
        self.clear_of_unsaved(key, &WriteReach::Files(split))?;
        let named = paths.clone();
        let (typed, paths): (Vec<PathBuf>, Vec<PathBuf>) = {
            let dirty = |p: &PathBuf| state.is_unsaved(p);
            let typed = paths.iter().filter(|p| dirty(p)).cloned().collect();
            // One git has nothing to say of has only those to lose.
            let changed: HashSet<&Path> = status.changes.iter().map(|c| c.path.as_path()).collect();
            let on_disk = |p: &PathBuf| !dirty(p) || changed.contains(p.as_path());
            (typed, paths.into_iter().filter(on_disk).collect())
        };
        let all = changes::with_rename_sources(status, &paths);
        // Rename sources discarding brings back; undo removes them again.
        let sources: Vec<PathBuf> = all.iter().filter(|p| !paths.contains(p)).cloned().collect();
        let (untracked, tracked): (Vec<PathBuf>, Vec<PathBuf>) = all
            .into_iter()
            .partition(|path| changes::is_new_on_disk(status, path));
        let job = self.scheduler.submit(JobSpec::write(
            key,
            DISCARD_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let backed: Vec<PathBuf> = paths
                    .iter()
                    .cloned()
                    .chain(parts.iter().map(|(t, _)| t.path.clone()))
                    .collect();
                ctx.about(Object::files(&named));
                let mut backups = backend.backup(&toplevel, &backed, cancel)?;
                for source in sources {
                    // Absent before: undo removes it (a host that can't be
                    // reached fails the job instead).
                    let there =
                        crate::files::try_exists(toplevel.join(&source)).map_err(|err| {
                            GitError::new(
                                format!("read {}", source.display()),
                                GitErrorKind::Io,
                                err.to_string(),
                            )
                        })?;
                    if !there {
                        backups.push((source, String::new()));
                    }
                }
                if !tracked.is_empty() || !untracked.is_empty() {
                    backend.discard(&toplevel, &tracked, &untracked, cancel)?;
                }
                for (target, keys) in &parts {
                    discard_keys(backend, &toplevel, target, keys, cancel)?;
                }
                let backup = DiscardBackup::after(backend, &toplevel, backups);
                Ok(JobOutput::Discarded(Box::new(backup)))
            },
        ));
        let state = self.repos.get_mut(key)?;
        state.discarding_typed(job, typed);
        Some(job)
    }

    /// Puts back the UTF-8 byte order mark the unstaged changes of `paths`
    /// added or removed, keeping the rest (see
    /// [`crate::diff::encoding::restore_bom`]), after backing the files up
    /// for [`Runtime::undo_discard`]. Untracked files, staged changes and
    /// UTF-16 files are left alone.
    pub fn restore_bom(&self, key: &Path, paths: Vec<PathBuf>) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let status = self.repos.get(key)?.status()?;
        let paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| {
                status
                    .changes
                    .iter()
                    .any(|c| c.path == *p && has_unstaged_edit(c))
            })
            .collect();
        if paths.is_empty() {
            return None;
        }
        self.clear_of_unsaved(key, &WriteReach::Files(paths.clone()))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RESTORE_BOM_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&paths));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let mut restored = Vec::new();
                for path in &paths {
                    if let Some(bytes) = restored_bom(backend, &toplevel, path, cancel)? {
                        restored.push((path.clone(), bytes));
                    }
                }
                write_restored(backend, &toplevel, restored, cancel)
            },
        )))
    }

    /// Puts back the line endings (and final newline) the unstaged changes
    /// of `paths` changed, keeping their text (see
    /// [`crate::diff::eol::restore_endings`]), after backing the files up
    /// for [`Runtime::undo_discard`]. Untracked files and staged changes
    /// are left alone.
    pub fn restore_line_endings(&self, key: &Path, paths: Vec<PathBuf>) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let status = self.repos.get(key)?.status()?;
        let paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| {
                status
                    .changes
                    .iter()
                    .any(|c| c.path == *p && has_unstaged_edit(c))
            })
            .collect();
        if paths.is_empty() {
            return None;
        }
        self.clear_of_unsaved(key, &WriteReach::Files(paths.clone()))?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RESTORE_ENDINGS_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&paths));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let mut restored = Vec::new();
                for path in &paths {
                    if let Some(bytes) = restored_endings(backend, &toplevel, path, cancel)? {
                        restored.push((path.clone(), bytes));
                    }
                }
                write_restored(backend, &toplevel, restored, cancel)
            },
        )))
    }

    /// Writes back the files of the most recent discard; unsaved edits it
    /// dropped are unsaved edits again. A file edited since keeps those
    /// edits: the old lines come back beside them, or, where they clash, the
    /// file is left and named in a [`RuntimeEvent::DiscardLeft`]
    /// ([`Self::restore_left`] writes it all the same).
    pub fn undo_discard(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.clear_of_unsaved(key, &WriteReach::UndoDiscard)?;
        let state = self.repos.get_mut(key)?;
        let backup = state.discards.pop()?;
        let made_by = state.undo_popped(UndoKind::Discard);
        let kept = backup.clone();
        let job = self.scheduler.submit(JobSpec::write(
            key,
            UNDO_DISCARD_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                let paths: Vec<&PathBuf> = backup.files.iter().map(|f| &f.path).collect();
                ctx.about(Object::files(&paths));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let undone = discard_undo::put_back(backend, &toplevel, backup, cancel)?;
                Ok(JobOutput::DiscardUndone(Box::new(undone)))
            },
        ));
        state.undoing_discard(job, made_by, kept);
        Some(job)
    }

    /// Commits the selection (or amends HEAD with it) with `message`, through
    /// a temporary index (ARCHITECTURE §3.10). `None` when it cannot be committed.
    pub fn commit(&self, key: &Path, message: String, amend: bool) -> Option<JobId> {
        let options = CommitOptions {
            amend,
            ..CommitOptions::default()
        };
        self.commit_with(key, message, options)
    }

    /// [`Self::commit`] with every option; `skip_hooks` and `unsigned` also
    /// apply to the commit that finishes a merge, cherry-pick or revert.
    /// `empty` commits nothing ([`RepoState::commit_empty_block_reason`]).
    /// `sign_off` is the repository's setting ([`Self::sign_off`]), whatever
    /// `options` says.
    pub fn commit_with(
        &self,
        key: &Path,
        message: String,
        options: CommitOptions,
    ) -> Option<JobId> {
        let options = CommitOptions {
            sign_off: self.sign_off(key),
            ..options
        };
        let amend = options.amend;
        if options.empty {
            let state = self.repos.get(key)?;
            if amend || state.commit_empty_block_reason().is_some() {
                return None;
            }
        } else if !amend && self.repos.get(key).is_some_and(|s| s.run_ready()) {
            return self.commit_groups(key, &message, options);
        }
        let toplevel = self.toplevel_of(key)?;
        let state = self
            .repos
            .get(key)
            .filter(|s| options.empty || s.can_commit(amend))?;
        if state.commit_mode().locks_picks() {
            // A merge or cherry-pick commits the index as it is; finishing a
            // run of several picks or reverts offers it as one undo.
            let operation = state.operation?;
            if operation != Operation::Merge {
                // The commits still to pick or revert follow.
                self.clear_of_unsaved(key, &WriteReach::Worktree)?;
            }
            let branch = state.current_branch().map(str::to_owned);
            return Some(self.scheduler.submit(JobSpec::write(
                key,
                COMMIT_JOB_LABEL,
                RefreshSet::all(),
                move |ctx| {
                    ctx.about(Object::subject(&message));
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    let start = sequence_start(backend, &toplevel, operation, cancel)?;
                    backend.continue_operation_with(
                        &toplevel,
                        operation,
                        Some(&message),
                        options,
                        cancel,
                    )?;
                    finish_run(backend, &toplevel, branch, operation, start)
                },
            )));
        }
        let mut plan = state.selection.plan(state.base_status()?);
        let snapshot = state.amend.as_ref().and_then(|a| a.snapshot.as_ref());
        for (target, _) in &mut plan.lines {
            if let Some(amend_target) = state.change_target(&target.path) {
                *target = amend_target;
            }
        }
        let context = snapshot.map(|s| {
            (
                s.base.clone(),
                (s.head.clone(), s.status.head.clone()),
                s.original_paths.clone(),
            )
        });
        let refresh = RefreshSet::EMPTY
            .with(RefreshKind::Status)
            .with(RefreshKind::Refs);
        Some(
            self.scheduler
                .submit(JobSpec::write(key, COMMIT_JOB_LABEL, refresh, move |ctx| {
                    ctx.about(Object::subject(&message));
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    let mut write = selection_write(backend, &toplevel, plan, cancel)?;
                    if let Some((base, head, original)) = context {
                        write.base = Some(base);
                        write.expected_head = Some(head);
                        write.paths.extend(original);
                        write.paths.sort();
                        write.paths.dedup();
                    }
                    backend
                        .commit_selection(&toplevel, &write, &message, options, cancel)
                        .map(|()| JobOutput::Done)
                })),
        )
    }

    /// Reads the commit message template; it arrives as
    /// [`RuntimeEvent::CommitTemplate`].
    pub fn load_commit_template(&self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        Some(
            self.scheduler
                .submit(JobSpec::read(key, COMMIT_TEMPLATE_JOB_LABEL, move |ctx| {
                    ctx.backend()
                        .commit_template(&toplevel, ctx.cancel_token())
                        .map(JobOutput::CommitTemplate)
                })),
        )
    }

    /// Reads HEAD's newest `count` commits without the history graph (the
    /// pickers' Recent commits while History has not loaded); they arrive
    /// as [`RuntimeEvent::RecentCommits`].
    pub fn load_recent_commits(&self, key: &Path, count: usize) -> Option<JobId> {
        self.repos.get(key).filter(|s| s.is_ready())?;
        Some(
            self.scheduler
                .submit(JobSpec::read(key, RECENT_COMMITS_JOB_LABEL, move |ctx| {
                    ctx.backend()
                        .recent_commits(ctx.repo(), count, ctx.cancel_token())
                        .map(JobOutput::RecentCommits)
                })),
        )
    }

    /// Finds the commit `rev` names; it arrives as
    /// [`RuntimeEvent::RevisionFound`]. A newer lookup cancels this one.
    pub fn find_revision(&self, key: &Path, rev: &str) -> Option<JobId> {
        self.repos.get(key).filter(|s| s.is_ready())?;
        let rev = rev.trim().to_owned();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, FIND_REVISION_JOB_LABEL, move |ctx| {
                    ctx.backend()
                        .find_commit(ctx.repo(), &rev, ctx.cancel_token())
                        .map(JobOutput::Revision)
                })),
        )
    }

    /// Reads the HEAD commit's message; it arrives as [`RuntimeEvent::HeadMessage`].
    pub fn load_head_message(&self, key: &Path) -> Option<JobId> {
        self.repos.get(key).filter(|s| s.is_ready())?;
        Some(
            self.scheduler
                .submit(JobSpec::read(key, HEAD_MESSAGE_JOB_LABEL, |ctx| {
                    ctx.backend()
                        .head_message(ctx.repo(), ctx.cancel_token())
                        .map(JobOutput::HeadMessage)
                })),
        )
    }

    /// Fetches every remote (with `--prune`); refs, status and worktree
    /// badges refresh afterwards. Returns the fetch already under way, if any.
    pub fn fetch(&mut self, key: &Path) -> Option<JobId> {
        self.submit_fetch(key, FETCH_JOB_LABEL, None)
    }

    /// Fetches every remote, or only `only`; the tags of the default remote
    /// are read after it when it was fetched.
    pub(crate) fn submit_fetch(
        &mut self,
        key: &Path,
        label: &'static str,
        only: Option<String>,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key).filter(|s| s.can_fetch())?;
        let auto = label == AUTO_FETCH_JOB_LABEL;
        let mut after = None;
        if let Some(job) = state.fetch_job {
            // A fetch the user starts replaces an auto-fetch, which may not
            // ask for a sign-in; it runs once the auto-fetch has ended.
            if auto || !state.fetch_auto {
                return Some(job);
            }
            self.scheduler.cancel(job);
            after = state.fetch_gate.take();
        }
        let gate = Arc::new(FetchGate::default());
        let opener = FetchGateOpener(Arc::clone(&gate));
        let refresh = [
            RefreshKind::Refs,
            RefreshKind::Status,
            RefreshKind::WorktreeBadges,
        ]
        .into_iter()
        .collect();
        // The remote whose tags are read: the default one, when fetched.
        let default = state.default_remote();
        let read_tags = only.is_none() || only == default;
        let remote = only.clone().or(default);
        // A read for the scheduler: it only moves remote-tracking refs, so
        // commits and staging need not wait for the network.
        let spec = JobSpec::read(key, label, move |ctx| {
            let _opener = opener;
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            if let Some(after) = after {
                after.wait(cancel);
                if cancel.is_cancelled() {
                    return Err(GitError::new("fetch", GitErrorKind::Cancelled, ""));
                }
            }
            let op = SyncOp::Fetch { remote: only };
            let shown = op.object().or_else(|| {
                let name = remote.as_deref()?;
                Some(Object::one(ObjectKind::Remote, name))
            });
            ctx.about(shown);
            backend.sync(&toplevel, &op, Box::new(ctx.progress_sink()), cancel)?;
            // Which tags the remote has (Open on <host>, Push tag); the
            // fetch stands without them.
            let tags = remote
                .as_deref()
                .filter(|_| read_tags)
                .and_then(|r| backend.remote_tags(&toplevel, r, cancel).ok());
            Ok(JobOutput::Fetched { remote, tags })
        })
        .refreshing(refresh);
        let job = self.scheduler.submit(spec);
        state.fetch_job = Some(job);
        state.fetch_auto = auto;
        state.fetch_gate = Some(gate);
        Some(job)
    }

    /// Pulls the current branch's upstream (`mode`, or the configured one),
    /// named explicitly when it is a remote-tracking branch.
    pub fn pull(&self, key: &Path, mode: Option<PullMode>) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.can_pull())?;
        let upstream = state
            .current_branch()
            .and_then(|branch| state.upstream_of(branch));
        let op = SyncOp::Pull {
            mode: mode.unwrap_or(self.config.pull_mode),
            upstream,
        };
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        self.submit_sync(key, PULL_JOB_LABEL, op, RefreshSet::all())
    }

    /// Pushes the current branch to its upstream, or (setting the upstream)
    /// to the same name on the default remote. With `lease` it force
    /// pushes, refused unless the remote branch is still at that commit
    /// (empty: it must not exist; see [`RepoState::push_lease`]).
    pub fn push(&self, key: &Path, lease: Option<&str>) -> Option<JobId> {
        let state = self.repos.get(key).filter(|s| s.can_push())?;
        let branch = state.current_branch()?;
        let spec = match state.upstream_of(branch) {
            Some((remote, upstream)) => PushSpec::branch(&remote, branch, Some(&upstream), lease),
            None => PushSpec::branch(&state.default_remote()?, branch, None, lease),
        };
        let refresh = RefreshSet::EMPTY
            .with(RefreshKind::Refs)
            .with(RefreshKind::Status);
        self.submit_sync(key, PUSH_JOB_LABEL, SyncOp::Push(spec), refresh)
    }

    /// Pushes tag `name` to the default remote.
    pub fn push_tag(&self, key: &Path, name: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let remote = self.repos.get(key)?.default_remote()?;
        let op = SyncOp::Push(PushSpec::tag(&remote, name));
        let refresh = RefreshSet::EMPTY.with(RefreshKind::Refs);
        let name = name.to_owned();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            PUSH_TAG_JOB_LABEL,
            refresh,
            move |ctx| {
                ctx.about(op.object());
                let progress = Box::new(ctx.progress_sink());
                ctx.backend()
                    .sync(&toplevel, &op, progress, ctx.cancel_token())
                    .map(|()| JobOutput::TagPushed {
                        remote,
                        names: vec![name],
                    })
            },
        )))
    }

    fn submit_sync(
        &self,
        key: &Path,
        label: &str,
        op: SyncOp,
        refresh: RefreshSet,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        Some(
            self.scheduler
                .submit(JobSpec::write(key, label, refresh, move |ctx| {
                    ctx.about(op.object());
                    ctx.backend()
                        .sync(
                            &toplevel,
                            &op,
                            Box::new(ctx.progress_sink()),
                            ctx.cancel_token(),
                        )
                        .map(|()| JobOutput::Done)
                })),
        )
    }

    /// Checks out `target`, doing `changes` with local changes: keep them,
    /// bring them along (stash, switch, re-apply) or leave them on the
    /// current branch as an automatic shelf (UX.md Shelves).
    pub fn checkout(
        &self,
        key: &Path,
        target: CheckoutTarget,
        changes: CheckoutChanges,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let branch = self
            .repos
            .get(key)
            .and_then(RepoState::current_branch)
            .unwrap_or("HEAD")
            .to_owned();
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            CHECKOUT_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, target.display_name()));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                checkout_job(backend, &toplevel, &target, changes, &branch, cancel)
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Shelves `paths` (all changes when empty) on the current branch as
    /// `name`. Label [`SHELVE_JOB_LABEL`].
    pub fn shelve(&self, key: &Path, paths: Vec<PathBuf>, name: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let branch = state.current_branch().unwrap_or("HEAD");
        let message = shelf_message(branch, name, false);
        // A rename takes its source along.
        let paths = match state.status() {
            Some(status) => changes::with_rename_sources(status, &paths),
            None => paths,
        };
        let reach = match paths.is_empty() {
            true => WriteReach::Worktree,
            false => WriteReach::Files(paths.clone()),
        };
        self.clear_of_unsaved(key, &reach)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            SHELVE_JOB_LABEL,
            shelf_refresh(),
            move |ctx| {
                ctx.about(Object::files(&paths));
                let shelved =
                    ctx.backend()
                        .shelve(&toplevel, &paths, &message, ctx.cancel_token())?;
                match shelved {
                    Some(_) => Ok(JobOutput::Done),
                    None => Err(GitError::new(
                        "stash push",
                        GitErrorKind::Other,
                        "there was nothing to shelve",
                    )),
                }
            },
        )))
    }

    /// Applies shelf `oid` and drops it on success. Label [`RESTORE_SHELF_JOB_LABEL`].
    pub fn restore_shelf(&self, key: &Path, oid: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.clear_of_unsaved(key, &WriteReach::Shelf(oid.to_owned()))?;
        let oid = oid.to_owned();
        let shown = self
            .repos
            .get(key)
            .and_then(|s| s.logged_shelves(std::slice::from_ref(&oid)));
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RESTORE_SHELF_JOB_LABEL,
            shelf_refresh(),
            move |ctx| {
                ctx.about(shown);
                ctx.backend()
                    .restore_shelf(&toplevel, &oid, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Renames shelf `oid` (it keeps its commit and branch).
    pub fn rename_shelf(&self, key: &Path, oid: &str, name: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let shelf = self.repos.get(key)?.shelves.iter().find(|s| s.oid == oid)?;
        let branch = shelf.branch.clone().unwrap_or_else(|| "HEAD".to_owned());
        let message = shelf_message(&branch, name, shelf.auto);
        let oid = oid.to_owned();
        let shown = name.to_owned();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RENAME_SHELF_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Stashes),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Shelf, shown));
                ctx.backend()
                    .rename_shelf(&toplevel, &oid, &message, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Restores `paths` of shelf `oid` (a file, or a folder's files) in
    /// one job; `None` without paths.
    pub fn restore_shelf_files(&self, key: &Path, oid: &str, paths: &[PathBuf]) -> Option<JobId> {
        self.edit_shelf_files(key, oid, paths, true)
    }

    /// Discards `paths` from shelf `oid` in one job (one Undo); `None`
    /// without paths.
    pub fn discard_shelf_files(&self, key: &Path, oid: &str, paths: &[PathBuf]) -> Option<JobId> {
        self.edit_shelf_files(key, oid, paths, false)
    }

    fn edit_shelf_files(
        &self,
        key: &Path,
        oid: &str,
        paths: &[PathBuf],
        restore: bool,
    ) -> Option<JobId> {
        if paths.is_empty() {
            return None;
        }
        let toplevel = self.toplevel_of(key)?;
        if restore {
            self.clear_of_unsaved(key, &WriteReach::Files(paths.to_vec()))?;
        }
        let (oid, paths) = (oid.to_owned(), paths.to_vec());
        let label = if restore {
            RESTORE_SHELF_FILE_JOB_LABEL
        } else {
            DISCARD_SHELF_FILE_JOB_LABEL
        };
        Some(
            self.scheduler
                .submit(JobSpec::write(key, label, shelf_refresh(), move |ctx| {
                    ctx.about(Object::files(&paths));
                    let change = if restore {
                        ctx.backend().restore_shelf_files(
                            &toplevel,
                            &oid,
                            &paths,
                            ctx.cancel_token(),
                        )?
                    } else {
                        ctx.backend().discard_shelf_files(
                            &toplevel,
                            &oid,
                            &paths,
                            ctx.cancel_token(),
                        )?
                    };
                    Ok(JobOutput::ShelfChanged {
                        change,
                        remember: !restore,
                    })
                })),
        )
    }

    /// Drops shelf `oid`; [`Runtime::undo_shelf_discard`] stores it again.
    pub fn discard_shelf(&self, key: &Path, oid: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let shelf = self.repos.get(key)?.shelves.iter().find(|s| s.oid == oid)?;
        let (oid, subject) = (shelf.oid.clone(), shelf.subject.clone());
        let shown = shelf.name.clone();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            DISCARD_SHELF_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Stashes),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Shelf, shown));
                ctx.backend()
                    .drop_shelf(&toplevel, &oid, ctx.cancel_token())
                    .map(|()| JobOutput::ShelfDropped { oid, subject })
            },
        )))
    }

    /// Stores the most recently discarded shelf again.
    pub fn undo_shelf_discard(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        // Keep a failed/stale Undo available; only remove it after success.
        let change = self.repos.get(key)?.dropped_shelves.last()?.clone();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_SHELF_DISCARD_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Stashes),
            move |ctx| {
                ctx.backend()
                    .undo_shelf_change(&toplevel, &change, ctx.cancel_token())
                    .map(|()| JobOutput::ShelfUndone(change))
            },
        )))
    }

    /// Reads the files of shelf `oid`; they arrive as [`RuntimeEvent::ShelfLoaded`].
    pub fn load_shelf_files(&self, key: &Path, oid: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let oid = oid.to_owned();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, SHELF_FILES_JOB_LABEL, move |ctx| {
                    let files = ctx
                        .backend()
                        .shelf_files(&toplevel, &oid, ctx.cancel_token())?;
                    Ok(JobOutput::ShelfFiles(oid, files))
                })),
        )
    }

    /// Shows the diff of `path` in shelf `oid` in the Changes view (needs
    /// its files loaded): tracked files against the shelf's base, untracked
    /// ones in full. Lines cannot be picked.
    pub fn select_shelf_file(&mut self, key: &Path, oid: &str, path: &Path, full: bool) {
        let target = self.repos.get(key).and_then(|s| {
            let file = s.shelf_files(oid)?.iter().find(|f| f.path == path)?;
            Some(shelf_file_target(oid, file))
        });
        if target.is_some() {
            self.select_diff(key, target, full);
        }
    }

    /// Runs a branch, tag, cherry-pick, revert or abort operation (job label
    /// [`RefOp::label`]). Checkouts go through [`Runtime::checkout`].
    pub fn ref_op(&self, key: &Path, op: RefOp) -> Option<JobId> {
        let refresh = match &op {
            RefOp::Checkout(target) => {
                return self.checkout(key, target.clone(), CheckoutChanges::Keep)
            }
            RefOp::CreateBranch {
                checkout: false, ..
            }
            | RefOp::DeleteBranch { .. }
            | RefOp::DeleteRef { .. }
            | RefOp::CreateTag { .. }
            | RefOp::DeleteTag { .. }
            | RefOp::AddRemote { .. }
            | RefOp::SetRemoteUrl { .. }
            | RefOp::SetRemotePushUrl { .. }
            | RefOp::SetRemoteWebHost { .. } => RefreshSet::EMPTY.with(RefreshKind::Refs),
            // Upstreams of local branches name the remote.
            RefOp::RenameRemote { .. } | RefOp::RemoveRemote { .. } => RefreshSet::EMPTY
                .with(RefreshKind::Refs)
                .with(RefreshKind::Status),
            RefOp::SetUpstream { .. } => RefreshSet::EMPTY
                .with(RefreshKind::Refs)
                .with(RefreshKind::Status),
            RefOp::CreateBranch { checkout: true, .. }
            | RefOp::RenameBranch { .. }
            | RefOp::CherryPick { .. }
            | RefOp::Revert { .. }
            | RefOp::Abort(_) => RefreshSet::all(),
        };
        if matches!(
            op,
            RefOp::CreateBranch { checkout: true, .. }
                | RefOp::CherryPick { .. }
                | RefOp::Revert { .. }
                | RefOp::Abort(_)
        ) {
            self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        }
        let toplevel = self.toplevel_of(key)?;
        let label = op.label();
        // Several commits picked or reverted on a branch undo as one run.
        let run = match &op {
            RefOp::CherryPick {
                commits,
                no_commit: false,
                ..
            } if commits.len() > 1 => Some(Operation::CherryPick),
            RefOp::Revert { commits } if commits.len() > 1 => Some(Operation::Revert),
            _ => None,
        };
        let shown = match &op {
            RefOp::CherryPick { commits, .. } | RefOp::Revert { commits } => {
                self.repos.get(key).and_then(|s| s.logged_commits(commits))
            }
            _ => op.object(),
        };
        let branch = self
            .repos
            .get(key)
            .and_then(RepoState::current_branch)
            .map(str::to_owned);
        // A new branch from a local branch sits on it (stacked branches).
        let created = match (&op, self.repos.get(key)) {
            (RefOp::CreateBranch { name, start, .. }, Some(state)) => state
                .created_parent(start)
                .map(|parent| (name.clone(), parent)),
            _ => None,
        };
        // A rename's shelves follow it (`apply_shelf_ops_event`), and what
        // is known of a renamed remote follows it (`apply_remote_event`).
        let renamed = match &op {
            RefOp::RenameBranch { old, new } => {
                Some(JobOutput::BranchRenamed(Box::new(BranchRename {
                    old: old.clone(),
                    new: new.clone(),
                })))
            }
            RefOp::RenameRemote { old, new } => Some(JobOutput::RemoteRenamed {
                old: old.clone(),
                new: new.clone(),
            }),
            _ => None,
        };
        Some(
            self.scheduler
                .submit(JobSpec::write(key, label, refresh, move |ctx| {
                    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                    ctx.about(shown);
                    let (Some(operation), Some(branch)) = (run, branch) else {
                        backend.ref_op(&toplevel, &op, cancel)?;
                        if let Some((name, parent)) = &created {
                            link_created_branch(backend, &toplevel, name, parent, cancel);
                        }
                        return Ok(renamed.unwrap_or(JobOutput::Done));
                    };
                    let before = backend.resolve(&toplevel, "HEAD", cancel)?;
                    backend.ref_op(&toplevel, &op, cancel)?;
                    run_done(backend, &toplevel, branch, operation, before)
                })),
        )
    }

    /// Works out what merging `target` (a branch, remote branch, tag or
    /// commit) into HEAD would do; it arrives as
    /// [`RuntimeEvent::MergePreviewLoaded`] with the overlap with local
    /// changes filled in.
    pub fn load_merge_preview(&mut self, key: &Path, target: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let full = state.full_ref_name(target);
        let branch = state.current_branch().map(str::to_owned);
        state.merge_preview = None;
        state.merge_preview_requested = Some((target.to_owned(), String::new()));
        let target = target.to_owned();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, MERGE_PREVIEW_JOB_LABEL, move |ctx| {
                    let mut preview = ctx.backend().merge_preview(
                        &toplevel,
                        &full,
                        "HEAD",
                        branch.as_deref(),
                        ctx.cancel_token(),
                    )?;
                    preview.target = target;
                    Ok(JobOutput::MergePreview(Box::new(preview)))
                })),
        )
    }

    /// Merges `target` into HEAD as `mode` says, with `message` (git's
    /// default when empty). With `shelve`, local changes are left as an
    /// automatic shelf first and restored after a clean merge (a
    /// conflicting merge keeps the shelf). Label [`MERGE_JOB_LABEL`].
    pub fn merge(
        &mut self,
        key: &Path,
        target: &str,
        mode: MergeMode,
        message: Option<String>,
        shelve: bool,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key).filter(|s| s.operation.is_none())?;
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        let state = self.repos.get_mut(key)?;
        let full = state.full_ref_name(target);
        self.land_runs.remove(&normalize(&toplevel));
        state.note_merge(&full, mode);
        let state = &*state;
        let branch = state.current_branch().unwrap_or("HEAD");
        let shelf = shelf_message(branch, &format!("Left when merging {target}"), true);
        // git labels the conflict markers with the name it is given.
        let name = state
            .unique_short_name(&full)
            .unwrap_or_else(|| full.clone());
        // git would name the full ref; say it as git does for a short name.
        let message = message
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| merge::default_merge_message(&full, state.current_branch()));
        let message = Some(message);
        Some(self.scheduler.submit(JobSpec::write(
            key,
            MERGE_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, name.as_str()));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let stashed = if shelve {
                    backend.stash_push(&toplevel, &shelf, cancel)?
                } else {
                    None
                };
                let merged = backend.merge(&toplevel, &name, mode, message.as_deref(), cancel);
                // Putting the changes back must not be cut short by a cancel.
                let restore = CancelToken::new();
                match (&merged, &stashed) {
                    // A conflicting merge keeps the shelf until it is finished.
                    (Err(err), Some(_)) if err.kind == GitErrorKind::Conflict => {}
                    (_, Some(oid)) => backend.restore_shelf(&toplevel, oid, &restore)?,
                    (_, None) => {}
                }
                merged.map(|()| JobOutput::Done)
            },
        )))
    }

    /// Works out what rebasing HEAD onto `target` would do, commit by
    /// commit; it arrives as [`RuntimeEvent::RebaseCheckLoaded`].
    pub fn load_rebase_check(&mut self, key: &Path, target: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let full = state.full_ref_name(target);
        state.rebase_check = None;
        state.rebase_check_requested = Some(target.to_owned());
        let target = target.to_owned();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, REBASE_CHECK_JOB_LABEL, move |ctx| {
                    let mut check =
                        ctx.backend()
                            .rebase_check(&toplevel, &full, ctx.cancel_token())?;
                    check.target = target;
                    Ok(JobOutput::RebaseCheck(Box::new(check)))
                })),
        )
    }

    /// Works out what cherry-picking `commits` (oldest first) onto HEAD
    /// would do, commit by commit; it arrives as
    /// [`RuntimeEvent::PickCheckLoaded`] with the overlap with local changes
    /// filled in.
    pub fn load_pick_check(&mut self, key: &Path, commits: Vec<String>) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        state.pick_check = None;
        state.pick_check_requested = Some(commits.clone());
        Some(
            self.scheduler
                .submit(JobSpec::read(key, PICK_CHECK_JOB_LABEL, move |ctx| {
                    let check =
                        ctx.backend()
                            .pick_check(&toplevel, &commits, ctx.cancel_token())?;
                    Ok(JobOutput::PickCheck(Box::new(check)))
                })),
        )
    }

    /// Cherry-picks `commits` (oldest first) onto HEAD; with `no_commit`
    /// the result is left in the working tree and index (Leave in Changes).
    /// The setting `cherry_pick_record_origin` adds git's "(cherry picked
    /// from commit …)" line. With `shelve`, local changes go on an automatic
    /// shelf first: restored after a clean pick of commits, kept after a
    /// conflict and after `no_commit` (the picked changes sit where they
    /// were). Several commits picked as commits undo as one run. Label
    /// [`CHERRY_PICK_JOB_LABEL`]; conflicts fail with
    /// [`GitErrorKind::Conflict`].
    pub fn cherry_pick(
        &self,
        key: &Path,
        commits: Vec<String>,
        no_commit: bool,
        shelve: bool,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.operation.is_none())?;
        if commits.is_empty() {
            return None;
        }
        let branch = state.current_branch().map(str::to_owned);
        let shelf = shelf_message(
            branch.as_deref().unwrap_or("HEAD"),
            "Left when cherry-picking",
            true,
        );
        let run = commits.len() > 1 && !no_commit;
        let shown = state.logged_commits(&commits);
        let op = RefOp::CherryPick {
            commits,
            no_commit,
            record_origin: self.config.cherry_pick_record_origin,
        };
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            CHERRY_PICK_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(shown);
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let stashed = if shelve {
                    backend.stash_push(&toplevel, &shelf, cancel)?
                } else {
                    None
                };
                let before = backend.resolve(&toplevel, "HEAD", cancel)?;
                let picked = backend.ref_op(&toplevel, &op, cancel);
                // Putting the changes back must not be cut short by a cancel.
                let restore = CancelToken::new();
                match (&picked, &stashed) {
                    // A conflict, or changes left uncommitted on the same
                    // files: the shelf waits.
                    (Err(err), Some(_)) if err.kind == GitErrorKind::Conflict => {}
                    (Ok(()), Some(_)) if no_commit => {}
                    (_, Some(oid)) => backend.restore_shelf(&toplevel, oid, &restore)?,
                    (_, None) => {}
                }
                picked?;
                match branch {
                    Some(branch) if run => {
                        run_done(backend, &toplevel, branch, Operation::CherryPick, before)
                    }
                    _ => Ok(JobOutput::Done),
                }
            },
        )))
    }

    /// Rebases the current branch onto `target`. With `shelve`, local
    /// changes are left as an automatic shelf first and restored after a
    /// clean rebase (a conflicting rebase keeps the shelf). A clean rebase
    /// can be undone ([`RepoState::rebase_undo`]). Label [`REBASE_JOB_LABEL`].
    pub fn rebase(&self, key: &Path, target: &str, shelve: bool) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key).filter(|s| s.operation.is_none())?;
        let branch = state.current_branch()?.to_owned();
        let full = state.full_ref_name(target);
        let shelf = shelf_message(&branch, &format!("Left when rebasing onto {target}"), true);
        let name = state
            .unique_short_name(&full)
            .unwrap_or_else(|| full.clone());
        // A commit is shown by its short hash.
        let onto = if name.len() >= 40 && name.chars().all(|c| c.is_ascii_hexdigit()) {
            name.chars().take(7).collect()
        } else {
            name.clone()
        };
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            REBASE_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, onto.as_str()));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let before = backend.resolve(&toplevel, "HEAD", cancel)?;
                let stashed = if shelve {
                    backend.stash_push(&toplevel, &shelf, cancel)?
                } else {
                    None
                };
                let rebased = backend.rebase(&toplevel, &name, cancel);
                // Putting the changes back must not be cut short by a cancel.
                let restore = CancelToken::new();
                match (&rebased, &stashed) {
                    // A conflicting rebase keeps the shelf until it is finished.
                    (Err(err), Some(_)) if err.kind == GitErrorKind::Conflict => {}
                    (_, Some(oid)) => backend.restore_shelf(&toplevel, oid, &restore)?,
                    (_, None) => {}
                }
                rebased?;
                let after = backend.resolve(&toplevel, "HEAD", &restore)?;
                Ok(match (before, after) {
                    (Some(before), Some(after)) if before != after => {
                        JobOutput::Rebased(Box::new(RebaseUndo {
                            branch,
                            onto,
                            before,
                            after,
                            rewrite: None,
                            reset: None,
                            run: None,
                        }))
                    }
                    _ => JobOutput::Done,
                })
            },
        )))
    }

    /// Runs `action` on commit `oid` of the current branch as an
    /// interactive rebase (local changes stashed around it). A clean edit
    /// can be undone like a rebase ([`RepoState::rebase_undo`]); conflicts
    /// leave the rebase in progress for the banner. `None` when it cannot
    /// run ([`RepoState::rewrite_reach`]). Label [`EDIT_HISTORY_JOB_LABEL`].
    pub fn rewrite_history(&self, key: &Path, oid: &str, action: RewriteAction) -> Option<JobId> {
        let state = self.repos.get(key)?;
        let list = state.rewritable()?;
        let plan = list.plan(oid, &action).ok()?;
        // How far below HEAD the commit is: a reword keeps it there.
        let depth = matches!(action, RewriteAction::Reword(_))
            .then(|| list.index(oid))
            .flatten();
        let subject = match &action {
            RewriteAction::Reword(message) | RewriteAction::Squash(message) => {
                crate::changes::split_message(message).0
            }
            _ => list.commit(oid)?.subject.clone(),
        };
        let done = RewriteDone {
            kind: action.kind(),
            subject,
            upstream: state.head_info.upstream_oid.clone(),
            changes: 0,
            commits: 0,
            keep_files: false,
            oid: None,
        };
        self.submit_rewrite(key, plan, done, depth)
    }

    /// Runs `plan` as a history edit; the undo strip gets `done`, its `oid`
    /// the commit `depth` below the new HEAD.
    fn submit_rewrite(
        &self,
        key: &Path,
        plan: RewritePlan,
        done: RewriteDone,
        depth: Option<usize>,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let branch = state.current_branch()?.to_owned();
        let expected = state.rewritable()?.head.clone();
        let onto = plan
            .base
            .as_deref()
            .map_or_else(|| "root".to_owned(), |b| b.chars().take(7).collect());
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            EDIT_HISTORY_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::subject(&done.subject));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let before = backend.resolve(&toplevel, "HEAD", cancel)?;
                if before.as_deref() != Some(expected.as_str()) {
                    return Err(GitError::new(
                        "rebase",
                        GitErrorKind::Stale,
                        "HEAD moved; refresh and try again",
                    ));
                }
                backend.rewrite_history(&toplevel, &plan, cancel)?;
                let after = backend.resolve(&toplevel, "HEAD", &CancelToken::new())?;
                let mut done = done;
                if let (Some(depth), Some(head)) = (depth, after.as_deref()) {
                    let rev = format!("{head}~{depth}");
                    done.oid = backend
                        .resolve(&toplevel, &rev, &CancelToken::new())
                        .ok()
                        .flatten();
                }
                Ok(match (before, after) {
                    (Some(before), Some(after)) if before != after => {
                        JobOutput::Rebased(Box::new(RebaseUndo {
                            branch,
                            onto,
                            before,
                            after,
                            rewrite: Some(done),
                            reset: None,
                            run: None,
                        }))
                    }
                    _ => JobOutput::Done,
                })
            },
        )))
    }

    /// Moves the branch back to before the rebase, history edit or reset
    /// the undo strip offers (a discarding reset's shelf restored).
    /// Label [`UNDO_REBASE_JOB_LABEL`].
    pub fn undo_rebase(&self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let undo = self.repos.get(key)?.rebase_undo()?.clone();
        self.clear_of_unsaved(key, &WriteReach::UndoRebase)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_REBASE_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, undo.branch.as_str()));
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                if undo.rewrite.as_ref().is_some_and(|r| r.keep_files) {
                    return backend
                        .undo_keeping_files(&toplevel, &undo.after, &undo.before, cancel)
                        .map(|()| JobOutput::Done);
                }
                let Some(reset) = &undo.reset else {
                    return backend
                        .undo_rebase(&toplevel, &undo.after, &undo.before, cancel)
                        .map(|()| JobOutput::Done);
                };
                backend.undo_reset(&toplevel, &undo.after, &undo.before, reset.mode, cancel)?;
                if let Some(shelf) = &reset.shelf {
                    // The branch is back: putting the changes back must not be cut short.
                    backend.restore_shelf(&toplevel, shelf, &CancelToken::new())?;
                }
                Ok(JobOutput::Done)
            },
        )))
    }

    /// Finishes the operation in progress after its conflicts were resolved:
    /// commits a merge or cherry-pick with `message` (git's when `None`),
    /// or continues a rebase. Finishing a run of several cherry-picks or
    /// reverts offers it as one undo. Label [`CONTINUE_JOB_LABEL`].
    pub fn continue_operation(&self, key: &Path, message: Option<String>) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let operation = state.operation?;
        if state.status().is_some_and(RepoStatus::has_conflicts) {
            return None;
        }
        let branch = state.current_branch().map(str::to_owned);
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            CONTINUE_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(
                    branch
                        .as_deref()
                        .map(|b| Object::one(ObjectKind::Branch, b)),
                );
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let start = sequence_start(backend, &toplevel, operation, cancel)?;
                backend.continue_operation(
                    &toplevel,
                    operation,
                    message.as_deref(),
                    false,
                    cancel,
                )?;
                finish_run(backend, &toplevel, branch, operation, start)
            },
        )))
    }

    /// Skips the commit a rebase stopped at. Finishing a run of several
    /// cherry-picks or reverts offers it as one undo. Label
    /// [`SKIP_JOB_LABEL`].
    pub fn skip_operation(&self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let operation = state.operation?;
        let branch = state.current_branch().map(str::to_owned);
        self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        Some(self.scheduler.submit(JobSpec::write(
            key,
            SKIP_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(
                    branch
                        .as_deref()
                        .map(|b| Object::one(ObjectKind::Branch, b)),
                );
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let start = sequence_start(backend, &toplevel, operation, cancel)?;
                backend.skip_operation(&toplevel, operation, cancel)?;
                finish_run(backend, &toplevel, branch, operation, start)
            },
        )))
    }

    /// Resolves conflict block `block` of conflicted file `path` (shown in
    /// One file's resolver or a Changes card, or both) with `choice`. Every
    /// view of the file shows the result at once; the file is staged once no
    /// block is left.
    pub fn resolve_block(
        &mut self,
        key: &Path,
        path: &Path,
        block: usize,
        choice: BlockChoice,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.clear_of_unsaved(key, &WriteReach::Files(vec![path.to_path_buf()]))?;
        let state = self.repos.get_mut(key)?;
        let show_base = state.conflict_show_base;
        let mut slots = state.conflict_slots_of(path);
        // The resolver typed in holds the file's newest text (saved before
        // the choice): the choice reads that one, not another view's
        // resolver of the file read before the typing.
        let typed = state.resolver_typed_in(path);
        if let Some(at) = typed.and_then(|target| slots.iter().position(|&s| s == target)) {
            slots.swap(0, at);
        }
        let file = slots
            .iter()
            .filter_map(|&slot| state.conflict_in(slot)?.file.as_ref())
            .next()?;
        let (kind, sizes) = (file.kind, (file.ours_size, file.theirs_size));
        let before = file.content.clone();
        let found = file.blocks.get(block).cloned();
        let after = merge::resolve_block(&before, block, choice)?;
        let stage = merge::parse_blocks(&merge::split_lines(&after)).is_empty();
        // Unsaved edits of the file are saved first (the UI asks); its
        // draft holds what the choice writes from now on.
        if !state.follow_conflict_choice(&self.scheduler, path, &after) {
            return None;
        }
        // The choice is recorded for the file, whichever view made it; a
        // history of other content (the file edited since) starts again.
        let history = state.choices.entry(path.to_path_buf()).or_default();
        if history.content != Some(content_hash(&before)) {
            *history = ChoiceHistory::default();
        }
        history.before.push(history.resolved.clone());
        if let Some(found) = &found {
            merge::record_choice(&mut history.resolved, found, choice);
        }
        history.content = Some(content_hash(&after));
        // Show the result at once; the reload after the write confirms it.
        for slot in slots {
            let Some(conflict) = state.conflict_in_mut(slot) else {
                continue;
            };
            let mut next = ConflictFile::new(path.to_path_buf(), kind, Some(after.clone()));
            (next.ours_size, next.theirs_size) = sizes;
            conflict.file = Some(next);
            conflict.relayout(show_base);
            submit_conflict_states(&self.scheduler, state, slot);
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot,
            });
            conflict_card_changed(state, slot, key, &mut self.pending);
        }
        let path = path.to_path_buf();
        let op = ConflictOp::Write {
            path: path.clone(),
            expected: before.clone(),
            content: after.clone(),
            stage,
        };
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RESOLVE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&[&path]));
                ctx.backend()
                    .conflict_op(&toplevel, &op, ctx.cancel_token())?;
                Ok(JobOutput::ConflictWritten(Box::new((
                    path, before, after, stage,
                ))))
            },
        )))
    }

    /// Undoes the last block choice (bringing the conflict back when the
    /// choice had resolved the file). Label [`UNDO_RESOLVE_JOB_LABEL`].
    pub fn undo_block_choice(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.clear_of_unsaved(key, &WriteReach::UndoChoice)?;
        let state = self.repos.get_mut(key)?;
        let undo = state.conflict_undo.pop()?;
        let pushed_by = state.undo_popped(UndoKind::ConflictChoice);
        let reopen = !state.is_unmerged(&undo.path);
        let shown = state.conflict.as_ref().map(|c| c.path.as_path()) == Some(&undo.path)
            || state.diff.as_ref().map(|d| d.target.path.as_path()) == Some(&undo.path);
        if shown && reopen {
            // Keep showing the file: as its conflicts once they are back.
            state.diff = None;
            state.conflict = Some(ConflictState::new(undo.path.clone(), ConflictKind::Content));
        }
        // A card of the file shows its conflicts again once the status says
        // it is conflicted (the Changes list taken again).
        let choices = state.choices.get(&undo.path).cloned();
        let undone = undo.clone();
        if let Some(history) = state.choices.get_mut(&undo.path) {
            history.resolved = history.before.pop().unwrap_or_default();
            history.content = Some(content_hash(&undo.before));
        }
        let shown = undo.path.clone();
        let op = ConflictOp::Restore {
            path: undo.path,
            expected: undo.after,
            content: undo.before,
            reopen,
        };
        let job = self.scheduler.submit(JobSpec::write(
            key,
            UNDO_RESOLVE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&[&shown]));
                ctx.backend()
                    .conflict_op(&toplevel, &op, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        ));
        state.conflict_undoing.push(ConflictUndoing {
            job,
            pushed_by,
            undo: undone,
            choices,
        });
        Some(job)
    }

    /// Resolves conflicted file `path` whole: our or their version, keeping
    /// the file (the side that has it) or deleting it.
    pub fn resolve_file(&self, key: &Path, path: &Path, choice: FileChoice) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.clear_of_unsaved(key, &WriteReach::Files(vec![path.to_path_buf()]))?;
        let kind = self.repos.get(key)?.conflict_kind(path)?;
        let path = path.to_path_buf();
        let remove = ConflictOp::Remove { path: path.clone() };
        let side = |ours: bool| ConflictOp::TakeSide {
            path: path.clone(),
            ours,
        };
        let op = match (choice, kind) {
            (FileChoice::Delete, _) | (_, ConflictKind::BothDeleted) => remove,
            (
                FileChoice::Ours,
                ConflictKind::ModifyDelete {
                    deleted_by_us: true,
                },
            )
            | (FileChoice::Ours, ConflictKind::AddedByOne { by_us: false })
            | (
                FileChoice::Theirs,
                ConflictKind::ModifyDelete {
                    deleted_by_us: false,
                },
            )
            | (FileChoice::Theirs, ConflictKind::AddedByOne { by_us: true }) => remove,
            (FileChoice::Ours, _) => side(true),
            (FileChoice::Theirs, _) => side(false),
            (FileChoice::Keep, ConflictKind::ModifyDelete { deleted_by_us }) => {
                side(!deleted_by_us)
            }
            (FileChoice::Keep, ConflictKind::AddedByOne { by_us }) => side(by_us),
            (FileChoice::Keep, _) => return None,
        };
        let shown = path.to_path_buf();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            RESOLVE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&[&shown]));
                ctx.backend()
                    .conflict_op(&toplevel, &op, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Brings the conflicts of `path` back (after it was resolved), or with
    /// `base`, recreates them with the base in the markers. Label
    /// [`REOPEN_JOB_LABEL`].
    pub fn reopen_conflicts(&mut self, key: &Path, path: &Path, base: bool) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.clear_of_unsaved(key, &WriteReach::Files(vec![path.to_path_buf()]))?;
        let state = self.repos.get_mut(key)?;
        if base {
            state.conflict_show_base = true;
        }
        state.conflict_undo.retain(|u| u.path != path);
        state.conflict_undoing.retain(|u| u.undo.path != path);
        let op = ConflictOp::Reopen {
            path: path.to_path_buf(),
            base,
        };
        let shown = path.to_path_buf();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            REOPEN_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&[&shown]));
                ctx.backend()
                    .conflict_op(&toplevel, &op, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Shows the base of each conflict block in the resolver, or hides it.
    pub fn show_conflict_base(&mut self, key: &Path, show: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        state.conflict_show_base = show;
        if state.streams.query(StreamHost::Changes).is_some() {
            recount_conflicted(&self.scheduler, state, StreamHost::Changes);
            self.pending.push(RuntimeEvent::StreamFindChanged {
                repo: key.to_path_buf(),
                host: StreamHost::Changes,
            });
        }
        for slot in state.conflict_slots() {
            if let Some(conflict) = state.conflict_in_mut(slot) {
                conflict.relayout(show);
                self.pending.push(RuntimeEvent::DiffChanged {
                    repo: key.to_path_buf(),
                    slot,
                });
            }
        }
    }

    /// Undoes HEAD commit `oid` (see [`UndoMode`]); its message arrives as
    /// [`RuntimeEvent::CommitUndone`] (empty after removing a merge). Label [`UNDO_COMMIT_JOB_LABEL`].
    pub fn undo_commit(&self, key: &Path, oid: &str, mode: UndoMode) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key)?.undoable_commit()?;
        if mode == UndoMode::RemoveMerge {
            self.clear_of_unsaved(key, &WriteReach::Worktree)?;
        }
        let oid = oid.to_owned();
        let shown = self
            .repos
            .get(key)?
            .logged_commits(std::slice::from_ref(&oid));
        Some(self.scheduler.submit(JobSpec::write(
            key,
            UNDO_COMMIT_JOB_LABEL,
            RefreshSet::all(),
            move |ctx| {
                ctx.about(shown);
                let message =
                    ctx.backend()
                        .undo_commit(&toplevel, &oid, mode, ctx.cancel_token())?;
                // A removed merge leaves nothing to commit again.
                Ok(JobOutput::CommitUndone(match mode {
                    UndoMode::KeepChanges => message,
                    UndoMode::RemoveMerge => String::new(),
                }))
            },
        )))
    }

    /// Adds, removes, locks or unlocks worktrees (job label
    /// [`WorktreeOp::label`]). Removing goes through [`remove_worktree`].
    pub fn worktree_op(&self, key: &Path, op: WorktreeOp) -> Option<JobId> {
        self.repos.get(key).filter(|s| s.is_ready())?;
        if let WorktreeOp::Remove { path, .. } | WorktreeOp::Move { path, .. } = &op {
            self.clear_of_unsaved(key, &WriteReach::Worktrees(vec![path.clone()]))?;
        }
        let leftovers = self.leftover_worktrees.clone();
        let gone = match &op {
            WorktreeOp::Remove { path, .. } => vec![path.clone()],
            _ => Vec::new(),
        };
        let job = JobSpec::write(key, op.label(), worktree_refresh(), move |ctx| {
            ctx.about(op.object());
            let (backend, repo, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
            match &op {
                WorktreeOp::Remove { path, force } => {
                    remove_worktree(backend, repo, path, *force, &leftovers, cancel)
                }
                _ => backend.worktree_op(repo, &op, cancel),
            }
            .map(|()| JobOutput::Done)
        });
        Some(self.submit_releasing(gone, job))
    }

    /// Cancels a queued or running job (a fetch, pull or push, say).
    pub fn cancel_job(&self, job: JobId) -> bool {
        self.scheduler.cancel(job)
    }

    /// Answers prompt `id` ([`RuntimeEvent::PromptAsked`]) for every job
    /// waiting on it: a text keeps it until quit when `remember` is set;
    /// Cancel stops those jobs quietly (they end as cancelled). `false`
    /// when the prompt has closed already.
    pub fn answer_prompt(&self, id: u64, answer: PromptAnswer, remember: bool) -> bool {
        self.prompts.answer(id, answer, remember)
    }

    /// Answers username prompt `id` with `username` and keeps `password`
    /// for git's password prompt that follows in the same runs
    /// ([`PromptBroker::answer_sign_in`]). `false` when the prompt has
    /// closed or is not a username prompt.
    pub fn answer_sign_in(
        &self,
        id: u64,
        username: Secret,
        password: Secret,
        remember: bool,
    ) -> bool {
        self.prompts
            .answer_sign_in(id, username, password, remember)
    }

    /// The prompts waiting for an answer, oldest first.
    pub fn open_prompts(&self) -> Vec<PromptRequest> {
        self.prompts.open_prompts()
    }

    /// Forgets every answer Remember kept (smoke tests end with nothing
    /// remembered; keys already in the ssh agent stay there).
    pub fn forget_prompt_answers(&self) {
        self.prompts.forget_all();
    }

    /// Overrides the configured auto-fetch interval (tests use short ones);
    /// `None` goes back to `auto_fetch_minutes`.
    pub fn set_auto_fetch_interval(&mut self, interval: Option<Duration>) {
        self.auto_fetch_override = interval;
    }

    fn auto_fetch_interval(&self) -> Option<Duration> {
        self.auto_fetch_override.or_else(|| {
            let minutes = self.config.auto_fetch_minutes;
            (minutes > 0).then(|| Duration::from_secs(60 * u64::from(minutes)))
        })
    }

    /// Replaces how the runtime asks whether the connection is metered
    /// (tests fake the answer).
    pub fn set_metered_probe(&mut self, probe: impl Fn() -> Metered + Send + Sync + 'static) {
        self.metered_probe = Arc::new(probe);
        self.metered = None;
    }

    /// Whether auto-fetch is waiting for a metered connection to end (off
    /// while `auto_fetch_on_metered` is set or auto-fetch is off).
    pub fn auto_fetch_paused(&self) -> bool {
        self.auto_fetch_paused
    }

    fn set_auto_fetch_paused(&mut self, paused: bool, out: &mut Vec<RuntimeEvent>) {
        if self.auto_fetch_paused != paused {
            self.auto_fetch_paused = paused;
            out.push(RuntimeEvent::AutoFetchPaused { paused });
        }
    }

    /// Starts the next due auto-fetch (ARCHITECTURE §3.6): one repository at a
    /// time, never while a write to it is queued or running, and, unless
    /// `auto_fetch_on_metered`, not while the connection is metered.
    fn run_auto_fetch(&mut self, out: &mut Vec<RuntimeEvent>) {
        let Some(interval) = self.auto_fetch_interval() else {
            self.set_auto_fetch_paused(false, out);
            return;
        };
        let ask_metered = !self.config.auto_fetch_on_metered;
        if !ask_metered {
            self.set_auto_fetch_paused(false, out);
        }
        if self.metered_job.is_some() || self.repos.values().any(RepoState::is_fetching) {
            return;
        }
        let now = Instant::now();
        // A worktree opened after its siblings takes their timer: one fetch
        // serves every worktree of a repository.
        let timers: HashMap<PathBuf, Instant> = self
            .repos
            .values()
            .filter_map(|s| Some((s.paths.as_ref()?.common_dir.clone(), s.next_auto_fetch?)))
            .collect();
        let due = self.repos.values_mut().find_map(|state| {
            if !state.can_fetch() {
                return None;
            }
            let first = state
                .paths
                .as_ref()
                .and_then(|p| timers.get(&p.common_dir).copied())
                .unwrap_or(now + interval.min(AUTO_FETCH_FIRST_DELAY));
            let next = *state.next_auto_fetch.get_or_insert(first);
            (next <= now).then(|| state.key.clone())
        });
        let Some(key) = due else {
            return;
        };
        if self.scheduler.has_write(&key) {
            return;
        }
        // A recent "not metered" serves the next fetches; "metered" pushed
        // every timer to the recheck, which asks again.
        let fresh = self.metered.is_some_and(|(metered, at)| {
            !metered.is_metered() && now.duration_since(at) < METERED_FRESH
        });
        if ask_metered && !fresh {
            let probe = Arc::clone(&self.metered_probe);
            let spec = JobSpec::read(&key, METERED_CHECK_JOB_LABEL, move |_| {
                Ok(JobOutput::Metered(probe()))
            });
            self.metered_job = Some(self.scheduler.submit(spec));
            return;
        }
        self.submit_fetch(&key, AUTO_FETCH_JOB_LABEL, None);
    }

    /// Takes the answer of [`METERED_CHECK_JOB_LABEL`]: metered pushes every
    /// auto-fetch to the next recheck, else the due one starts next poll.
    fn apply_metered_check(&mut self, kind: EventKind, out: &mut Vec<RuntimeEvent>) {
        let metered = match kind {
            EventKind::Finished(Ok(JobOutput::Metered(metered))) => metered,
            EventKind::Finished(_) => Metered::Unknown,
            EventKind::Cancelled => {
                self.metered_job = None;
                return;
            }
            EventKind::Started | EventKind::Progress(_) => return,
        };
        self.metered_job = None;
        let now = Instant::now();
        self.metered = Some((metered, now));
        if metered.is_metered() {
            let wait = self
                .auto_fetch_interval()
                .map_or(METERED_RECHECK, |i| i.min(METERED_RECHECK));
            for state in self.repos.values_mut() {
                state.next_auto_fetch = Some(now + wait);
            }
        }
        self.set_auto_fetch_paused(metered.is_metered(), out);
    }

    /// Hands what a job learnt for all of a repository's worktrees (the
    /// next auto-fetch, the remote's tags) to its other open worktrees.
    fn share_with_siblings(&mut self) {
        for repo in std::mem::take(&mut self.fetch_timers_to_share) {
            let Some(state) = self.repos.get(&repo) else {
                continue;
            };
            let next = state.next_auto_fetch;
            let Some(common) = state.paths.as_ref().map(|p| p.common_dir.clone()) else {
                continue;
            };
            for (key, sibling) in self.repos.iter_mut() {
                if *key != repo && sibling.paths.as_ref().map(|p| &p.common_dir) == Some(&common) {
                    sibling.next_auto_fetch = next;
                }
            }
        }
        for repo in std::mem::take(&mut self.tags_to_share) {
            self.share_remote_tags(&repo);
        }
    }

    fn toplevel_of(&self, key: &Path) -> Option<PathBuf> {
        let state = self.repos.get(key).filter(|s| s.is_ready())?;
        state.toplevel.clone()
    }

    /// Jobs queued or running, for tests and diagnostics.
    pub fn pending_jobs(&self) -> usize {
        self.scheduler.pending()
    }

    pub fn repo(&self, key: &Path) -> Option<&RepoState> {
        self.repos.get(key)
    }

    pub fn repos(&self) -> impl Iterator<Item = &RepoState> {
        self.repos.values()
    }

    /// Finds the loaded commits matching `query` (subject, author, hash
    /// prefix; see [`crate::graph::CommitMatcher`]) in the background;
    /// `SearchChanged` reports progress. A blank query ends the search. The
    /// search follows the graph as it loads and reruns when it reloads.
    pub fn search_commits(&mut self, key: &Path, query: &str) {
        self.search_history(key, HistoryQuery::text(query));
    }

    /// Finds the commits matching `query`'s text (as [`Runtime::search_commits`],
    /// plus whole messages) that touched its paths. An empty query ends the
    /// search.
    pub fn search_history(&mut self, key: &Path, query: HistoryQuery) {
        if let Some(state) = self.repos.get_mut(key) {
            state.search_query = query;
            state.restart_search();
        }
    }

    /// Applies finished jobs and returns what changed. Call once per frame.
    pub fn poll(&mut self) -> Vec<RuntimeEvent> {
        let mut out = std::mem::take(&mut self.pending);
        out.append(self.refused.get_mut());
        // Checked before taking events: a refresh not pending by now has
        // already sent its result, so it is applied below.
        let held = self.graphs_awaiting_refresh();
        while let Ok(event) = self.events.try_recv() {
            self.apply(event, &mut out);
        }
        self.reload_dirty_graphs(&held, &mut out);
        self.advance_drafts(&mut out);
        self.advance_changes_streams(&mut out);
        self.swap_reloaded_graphs(&mut out);
        self.report_refreshing(&mut out);
        self.advance_searches(&mut out);
        self.advance_history_filters(&mut out);
        self.advance_outside_heads(&mut out);
        self.advance_file_histories(&mut out);
        self.advance_blames(&mut out);
        self.advance_repo_searches(&mut out);
        self.advance_files_views(&mut out);
        self.share_with_siblings();
        self.run_auto_fetch(&mut out);
        self.run_polls();
        self.advance_siblings(&mut out);
        self.open_on_hosts();
        self.advance_host_copies(&mut out);
        self.advance_stacks();
        self.advance_apps(&mut out);
        for event in self.prompts.take_events() {
            out.push(match event {
                PromptEvent::Asked(prompt) => RuntimeEvent::PromptAsked { prompt },
                PromptEvent::Closed(id) => RuntimeEvent::PromptClosed { id },
            });
        }
        let latest = self.runner.log().actions().version();
        if latest != self.log_seen {
            self.log_seen = latest;
            out.push(RuntimeEvent::CommandsLogged);
        }
        out
    }

    /// Each repository's Changes stream takes what changed since the last
    /// poll (see [`advance_changes_stream`]).
    fn advance_changes_streams(&mut self, out: &mut Vec<RuntimeEvent>) {
        for state in self.repos.values_mut() {
            advance_changes_stream(
                &self.scheduler,
                &self.config,
                state,
                &mut self.diff_generation,
                out,
            );
        }
    }

    fn apply(&mut self, event: Event, out: &mut Vec<RuntimeEvent>) {
        let Event {
            job,
            repo,
            label,
            kind,
            wrote,
        } = event;
        if wrote {
            if let Some(state) = self.repos.get_mut(&repo) {
                state.writes_done += 1;
            }
        }
        if matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
            self.end_release(job);
        }
        let Some(kind) = apply_avatar(self, &label, kind, out) else {
            return;
        };
        if self.apply_sibling_event(job, &label, &kind, &repo, out) {
            return;
        }
        if self.apply_identity_event(job, &label, &kind, &repo, out)
            || self.apply_profile_event(job, &repo, &label, &kind, out)
        {
            return;
        }
        if self.apply_oplog_event(&label, &kind, &repo, out) {
            return;
        }
        if self.apply_tags_event(&label, &kind, &repo, out)
            || self.apply_ssh_event(job, &label, &kind, &repo, out)
            || self.apply_host_copy_event(job, &label, &kind, &repo, out)
        {
            return;
        }
        if self.apply_cleanup_event(job, &label, &kind, &repo, out) {
            return;
        }
        self.apply_shelf_ops_event(&kind, &repo);
        if label == ACTIVITY_JOB_LABEL {
            if let EventKind::Finished(_) | EventKind::Cancelled = kind {
                self.activity_running = self.activity_running.saturating_sub(1);
                match kind {
                    EventKind::Finished(Ok(JobOutput::ActivityEvents(read))) => {
                        // A read of a week asked for before the last is dropped.
                        if self.activity_week == Some(read.week_start) {
                            self.activity_events.insert(path_key(&repo), *read);
                            out.push(RuntimeEvent::ActivityLoaded { repo });
                        }
                    }
                    EventKind::Finished(Ok(JobOutput::ActivityLeft(read))) => {
                        let key = path_key(&repo);
                        self.activity_left_wanted.remove(&key);
                        self.activity_left.insert(key, *read);
                        out.push(RuntimeEvent::ActivityLoaded { repo });
                    }
                    EventKind::Finished(_) | EventKind::Cancelled => {
                        // A failed or cancelled left read may be asked for again.
                        self.activity_left_wanted.remove(&path_key(&repo));
                    }
                    _ => {}
                }
                self.submit_activity();
            }
            return;
        }
        if label == METERED_CHECK_JOB_LABEL {
            self.apply_metered_check(kind, out);
            return;
        }
        if self.apply_home_job(&label, &kind, &repo, out) {
            return;
        }
        if label == SUMMARY_JOB_LABEL {
            if let EventKind::Finished(_) | EventKind::Cancelled = kind {
                self.summary_running = self.summary_running.saturating_sub(1);
                self.summary_wanted.remove(&path_key(&repo));
                if let EventKind::Finished(Ok(JobOutput::Summary(summary))) = kind {
                    if let Some(root) = &summary.root_commit {
                        if self.library.set_root_commit(&repo, root) {
                            let _ = self.library.save();
                        }
                    }
                    self.summaries.insert(path_key(&repo), *summary);
                    self.queue_home_worktrees(&repo);
                    out.push(RuntimeEvent::SummaryLoaded { repo });
                }
                self.submit_summaries();
            }
            return;
        }
        if REPOSITORY_JOB_LABELS.contains(&label.as_str()) {
            let state = match kind {
                EventKind::Started => JobState::Started,
                EventKind::Progress(progress) => JobState::Progress(progress),
                EventKind::Finished(Ok(JobOutput::Scan(hits))) => {
                    self.scans.insert(job, hits);
                    JobState::Finished(None)
                }
                EventKind::Finished(Ok(JobOutput::Location(check))) => {
                    self.locations.insert(job, *check);
                    JobState::Finished(None)
                }
                EventKind::Finished(Ok(JobOutput::DefaultBranch(name))) => {
                    self.default_branch =
                        name.unwrap_or_else(|| FALLBACK_DEFAULT_BRANCH.to_owned());
                    JobState::Finished(None)
                }
                EventKind::Finished(Ok(_))
                    if [
                        CREATE_REPOSITORY_JOB_LABEL,
                        CLONE_REPOSITORY_JOB_LABEL,
                        INIT_REPOSITORY_JOB_LABEL,
                    ]
                    .contains(&label.as_str()) =>
                {
                    self.library_add(&repo);
                    out.append(&mut self.pending);
                    if label == CLONE_REPOSITORY_JOB_LABEL {
                        self.write_commit_graph(&repo);
                    }
                    JobState::Finished(None)
                }
                EventKind::Finished(Ok(_)) if label == TRUST_FOLDER_JOB_LABEL => {
                    self.retry_untrusted();
                    JobState::Finished(None)
                }
                EventKind::Finished(result) => JobState::Finished(result.err()),
                EventKind::Cancelled => JobState::Cancelled,
            };
            out.push(RuntimeEvent::Job {
                repo,
                job,
                label,
                state,
            });
            return;
        }
        if label == BLAME_SKIP_JOB_LABEL {
            self.apply_blame_skip(&repo, &kind, out);
        }
        let auto_fetch_interval = self.auto_fetch_interval();
        let Some(state) = self.repos.get_mut(&repo) else {
            return; // closed meanwhile
        };
        if label == HOST_STAMP_JOB_LABEL {
            host_stamps::apply_host_stamp(
                &self.scheduler,
                state,
                job,
                kind,
                &mut self.diff_generation,
                out,
            );
            return;
        }
        // The worktree folder was deleted (a task cleaning up after itself):
        // say so once, and end the jobs that fail meanwhile quietly instead
        // of reporting each one.
        let failed =
            matches!(&kind, EventKind::Finished(Err(e)) if e.kind != GitErrorKind::Cancelled);
        // What failed to read is read after the next poll, changed or not. A
        // cancelled read has a newer one after it: forgetting for that would
        // restart a read slower than the polls with each of them.
        if failed {
            state.host_stamps.forget();
        }
        if failed && (state.missing || state.toplevel.as_deref().is_some_and(worktree_gone)) {
            if !state.missing {
                state.missing = true;
                if let Some(watcher) = &self.watcher {
                    watcher.unwatch(&repo);
                }
                out.push(RuntimeEvent::Missing { repo: repo.clone() });
            }
            if RefreshKind::from_label(&label).is_none() {
                out.push(RuntimeEvent::Job {
                    repo,
                    job,
                    label,
                    state: JobState::Cancelled,
                });
            }
            return;
        }
        // Searches report through `SearchChanged`, not as jobs; file
        // histories through `FileHistoryChanged`.
        if label == SEARCH_JOB_LABEL
            || label == PASS_JOB_LABEL
            || label == FILTER_JOB_LABEL
            || label == TRACKED_PATHS_JOB_LABEL
            || label == FILE_HISTORY_JOB_LABEL
            || label == BLAME_JOB_LABEL
            || label == FILES_VIEW_JOB_LABEL
        {
            return;
        }
        if label == OPEN_JOB_LABEL {
            let ended = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
            if ended && state.open_job == Some(job) {
                state.open_job = None;
            }
            match kind {
                EventKind::Finished(Ok(JobOutput::Opened {
                    toplevel,
                    paths,
                    remote,
                })) => {
                    // A forced `unavailable` (tests, visual scripts) watches
                    // nothing, and nothing watches a host's folders.
                    let ssh = crate::ssh::Location::is_ssh(&repo);
                    let unwatched = self.polling.forced == Some(WatchMode::Unavailable);
                    let watched = match &self.watcher {
                        Some(_) if unwatched || ssh => false,
                        Some(watcher) => {
                            let target = WatchTarget::new(&repo, &toplevel, &paths);
                            let watched = watcher.watch(&target);
                            if let Err(err) = &watched {
                                self.watch_error = Some(err.to_string());
                            }
                            watched.is_ok()
                        }
                        None => false,
                    };
                    state.poll.opened(self.polling.forced, remote, watched);
                    if ssh {
                        state.poll.mode = self.polling.forced.unwrap_or(WatchMode::Ssh);
                    }
                    let root = library_root(&toplevel, &paths);
                    self.runner.log().actions().set_repository(&repo, &root);
                    self.library.touch(&root, crate::library::now());
                    let error = self.library.save().err().map(|e| e.to_string());
                    out.push(RuntimeEvent::LibraryChanged { error });
                    state.open_error = None;
                    state.toplevel = Some(toplevel);
                    state.paths = Some(paths);
                    state.fold = Arc::new(fold_rules(&self.config, &self.library, state));
                    state.counts = Arc::new(self.config.change_counts.rules());
                    let first = RefreshSet::all().without(RefreshKind::WorktreeBadges);
                    self.scheduler.request_refresh(&repo, first);
                    folded::submit_generated_scan(&self.scheduler, state);
                    submit_head_info(&self.scheduler, &repo);
                    identity::submit_identity(&self.scheduler, &repo);
                    // After the refreshes, so the first status and refs never
                    // wait behind it.
                    submit_load_remote_tags(
                        &self.scheduler,
                        state,
                        self.remote_tags_dir.as_deref(),
                    );
                    submit_fetch_times(&self.scheduler, state, self.remote_tags_dir.as_deref());
                    if state.history_visible {
                        state.graph = Some(
                            GraphLoader::submit_scoped(
                                &self.scheduler,
                                self.runner.clone(),
                                repo.clone(),
                                state.history_scope,
                            )
                            .0,
                        );
                        state.restart_search();
                    } else {
                        // Loaded once the History view shows it.
                        state.graph_dirty_since = Some(Instant::now() - GRAPH_RELOAD_DELAY);
                    }
                    out.push(RuntimeEvent::Opened { repo });
                }
                EventKind::Finished(Err(error)) => {
                    state.open_failed_at = Some(Instant::now());
                    // Tries again while its host is away (`open_on_hosts`)
                    // say something only when the reason changes.
                    if state.open_error.as_ref() != Some(&error) {
                        state.open_error = Some(error.clone());
                        out.push(RuntimeEvent::OpenFailed { repo, error });
                    }
                }
                EventKind::Finished(Ok(_)) | EventKind::Started | EventKind::Progress(_) => {}
                EventKind::Cancelled => {}
            }
            return;
        }
        let picks_job = matches!(
            label.as_ref(),
            COMMIT_JOB_LABEL | UNDO_COMMIT_JOB_LABEL | commit_groups::UNDO_COMMIT_GROUPS_JOB_LABEL
        );
        let kind = commit_groups::apply_commit_run(state, &label, job, kind, &repo, out);
        if commit_groups::apply_group_diffs(state, &label, job, &kind, &repo, out) {
            // Lines that moved between groups move between views.
            commit_groups::refresh_views(&self.scheduler, state, &mut self.diff_generation);
            return;
        }
        if picks_job {
            commit_groups::refresh_views(&self.scheduler, state, &mut self.diff_generation);
        }
        if apply_amend(state, &label, job, &kind, &repo, out) {
            return;
        }
        let mut ui = draft::Ui {
            scheduler: &self.scheduler,
            generation: &mut self.diff_generation,
            repo: &repo,
            out,
        };
        if apply_draft(state, &mut ui, &label, job, &kind) {
            return;
        }
        if label == DIFF_JOB_LABEL {
            let landed = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
            if apply_diff(state, DiffSlot::Changes, kind, &repo, out) {
                if landed {
                    git_diff_shown(state, DiffSlot::Changes);
                }
                sync_draft(&self.scheduler, state, DiffSlot::Changes);
                state.show_draft_in(&self.scheduler, DiffSlot::Changes);
                submit_image_reread(&self.scheduler, state, DiffSlot::Changes);
                refresh_diff_picks(state);
                submit_markdown_images(&self.scheduler, state, DiffSlot::Changes);
                submit_diff_states(&self.scheduler, state, DiffSlot::Changes);
                submit_old_file(&self.scheduler, state, DiffSlot::Changes);
            } else if state.draft_awaits_git(DiffSlot::Changes) {
                sync_draft(&self.scheduler, state, DiffSlot::Changes);
                state.show_draft_in(&self.scheduler, DiffSlot::Changes);
            }
            if landed {
                let rerun = state.diff.as_mut().is_some_and(|d| {
                    let pending = d.job.is_some_and(|j| self.scheduler.is_pending(j));
                    !pending && std::mem::take(&mut d.rerun)
                });
                if rerun {
                    self.diff_generation += 1;
                    submit_poll_diff(
                        &self.scheduler,
                        state,
                        DiffSlot::Changes,
                        self.diff_generation,
                    );
                }
            }
            return;
        }
        if label == COMMIT_DIFF_JOB_LABEL {
            apply_diff(state, DiffSlot::Commit, kind, &repo, out);
            submit_image_reread(&self.scheduler, state, DiffSlot::Commit);
            submit_markdown_images(&self.scheduler, state, DiffSlot::Commit);
            submit_diff_states(&self.scheduler, state, DiffSlot::Commit);
            submit_old_file(&self.scheduler, state, DiffSlot::Commit);
            return;
        }
        if label == COMPARE_DIFF_JOB_LABEL {
            if !apply_diff(state, DiffSlot::Compare, kind, &repo, out) {
                return;
            }
            submit_image_reread(&self.scheduler, state, DiffSlot::Compare);
            submit_markdown_images(&self.scheduler, state, DiffSlot::Compare);
            submit_diff_states(&self.scheduler, state, DiffSlot::Compare);
            submit_old_file(&self.scheduler, state, DiffSlot::Compare);
            return;
        }
        if label == STREAM_DIFF_JOB_LABEL {
            apply_stream_diff(
                &self.scheduler,
                &self.config,
                state,
                &mut self.diff_generation,
                job,
                kind,
                &repo,
                out,
            );
            return;
        }
        if label == STREAM_FIND_JOB_LABEL {
            apply_stream_find(state, job, kind, &repo, out);
            return;
        }
        if label == STREAM_STATS_JOB_LABEL {
            apply_stream_stats(state, job, kind);
            return;
        }
        if label == FILE_COMMIT_JOB_LABEL {
            apply_file_commit(state, kind, &repo, out);
            return;
        }
        if label == PAGE_COUNTS_JOB_LABEL {
            apply_page_counts(state, kind, &repo, out);
            return;
        }
        if label == FILE_STATS_JOB_LABEL {
            apply_working_stats(state, kind, &repo, out);
            return;
        }
        if label == FILE_NAMED_JOB_LABEL {
            apply_named_versions(state, kind, &repo, out);
            return;
        }
        if label == BLAME_COMMIT_JOB_LABEL {
            apply_blame_commit(state, kind, &repo, out);
            return;
        }
        if label == BLAME_VERSION_JOB_LABEL {
            apply_blamed_version(kind, &repo, out);
            return;
        }
        if label == LINE_HISTORY_JOB_LABEL {
            apply_line_history(&self.scheduler, state, job, kind, &repo, out);
            return;
        }
        if label == DEFINITIONS_JOB_LABEL {
            apply_definitions(state, job, kind, &repo, out);
            return;
        }
        if label == COMPARE_JOB_LABEL || label == COMPARE_COMMIT_JOB_LABEL {
            apply_compare(state, &label, kind, &repo, out);
            refresh_streams(
                &self.scheduler,
                &self.config,
                state,
                &mut self.diff_generation,
                out,
            );
            return;
        }
        if label == LINE_STATES_JOB_LABEL {
            apply_line_states(state, job, kind, &repo, out);
            for slot in state.diff_slots() {
                submit_old_file(&self.scheduler, state, slot);
                submit_typed_pictures(&self.scheduler, state, slot);
            }
            return;
        }
        if label == OLD_FILE_JOB_LABEL {
            if let EventKind::Finished(result) = kind {
                apply_old_file(state, job, result.ok(), &repo, out);
            }
            return;
        }
        if label == MARKDOWN_IMAGES_JOB_LABEL {
            let read = matches!(kind, EventKind::Finished(Ok(_)));
            apply_markdown_images(state, job, kind, &repo, out);
            if read {
                for slot in state.diff_slots() {
                    submit_typed_pictures(&self.scheduler, state, slot);
                }
            }
            return;
        }
        if label == IMAGE_SIDES_JOB_LABEL {
            apply_image_sides(state, job, kind, &repo, out);
            for slot in state.diff_slots() {
                submit_image_reread(&self.scheduler, state, slot);
            }
            return;
        }
        if label == VERSION_JOB_LABEL {
            match kind {
                EventKind::Finished(Ok(JobOutput::Version(opened))) => {
                    out.push(RuntimeEvent::VersionReady {
                        repo,
                        job,
                        result: Ok(opened.path),
                    });
                    if let Some(copy) = &opened.copy {
                        self.host_copy_opened(copy);
                    }
                }
                EventKind::Finished(Err(error)) if error.kind != GitErrorKind::Cancelled => {
                    out.push(RuntimeEvent::VersionReady {
                        repo,
                        job,
                        result: Err(error),
                    });
                }
                _ => {}
            }
            return;
        }
        if label == COMMIT_DETAILS_JOB_LABEL {
            match kind {
                EventKind::Finished(Ok(JobOutput::Commit(details)))
                    if state.commit_requested.as_deref() == Some(details.oid.as_str())
                        || state
                            .commit_requested
                            .as_deref()
                            .is_some_and(|r| details.oid.starts_with(r)) =>
                {
                    state.commit = Some(*details);
                    state.rebuild_commit_rows();
                    refresh_streams(
                        &self.scheduler,
                        &self.config,
                        state,
                        &mut self.diff_generation,
                        out,
                    );
                    out.push(RuntimeEvent::CommitLoaded { repo });
                }
                EventKind::Finished(Err(error)) if error.kind != GitErrorKind::Cancelled => {
                    out.push(RuntimeEvent::Job {
                        repo,
                        job,
                        label,
                        state: JobState::Finished(Some(error)),
                    });
                }
                _ => {}
            }
            return;
        }
        if label == SHELF_FILES_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::ShelfFiles(oid, files))) = kind {
                state.shelf_files.insert(oid.clone(), files);
                state.rebuild_shelf_tree(&oid);
                refresh_streams(
                    &self.scheduler,
                    &self.config,
                    state,
                    &mut self.diff_generation,
                    out,
                );
                out.push(RuntimeEvent::ShelfLoaded { repo, oid });
                return;
            }
        }
        if label == CONFLICT_JOB_LABEL {
            let landed = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
            apply_conflict(
                &self.scheduler,
                state,
                &mut self.diff_generation,
                job,
                kind,
                &repo,
                out,
            );
            if landed {
                stream::card_conflict_landed(
                    &self.scheduler,
                    &self.config,
                    state,
                    &mut self.diff_generation,
                    &repo,
                    out,
                );
            }
            return;
        }
        if label == GENERATED_SCAN_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::Generated(generated))) = kind {
                let rules_changed =
                    folded::apply_generated(&self.config, &self.library, state, generated);
                if rules_changed {
                    out.push(RuntimeEvent::FoldedChanged { repo: repo.clone() });
                    refresh_streams(
                        &self.scheduler,
                        &self.config,
                        state,
                        &mut self.diff_generation,
                        out,
                    );
                }
            }
            return;
        }
        if label == ENDINGS_SCAN_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::EndingsOnly(paths))) = kind {
                let found: HashSet<PathBuf> = paths.into_iter().collect();
                if found != state.endings_only {
                    state.endings_only = found;
                    state.rebuild_changes();
                    out.push(RuntimeEvent::SelectionChanged { repo });
                }
            }
            return;
        }
        if label == CONFLICT_SCAN_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::ConflictScan { resolved, unmarked })) = kind {
                let changed = state.resolved != resolved;
                state.resolved = resolved;
                if changed {
                    state.rebuild_changes();
                }
                let unmarked: Vec<PathBuf> = unmarked
                    .into_iter()
                    .filter(|p| state.is_unmerged(p))
                    .collect();
                submit_mark_resolved(&self.scheduler, state, unmarked);
                if changed {
                    out.push(RuntimeEvent::SelectionChanged { repo });
                }
            }
            return;
        }
        if label == HEAD_INFO_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::HeadInfo(info))) = kind {
                state.head_info = *info;
                out.push(RuntimeEvent::HeadInfoChanged { repo });
            }
            return;
        }
        if Self::apply_ignore_event(&self.scheduler, state, job, &label, &kind, &repo, out) {
            return;
        }
        if Self::apply_arrange_event(state, &label, &kind, &repo, out) {
            return;
        }
        if Self::apply_absorb_event(state, &label, &kind, &repo, out) {
            return;
        }
        if Self::apply_patch_event(state, job, &label, &kind, &repo, out) {
            return;
        }
        if Self::apply_reset_event(state, job, &label, &kind, &repo, out) {
            return;
        }
        if let EventKind::Finished(Ok(JobOutput::Fetched { .. })) = kind {
            state.stack.fetched();
        }
        if matches!(
            kind,
            EventKind::Finished(Ok(JobOutput::Fetched { .. }
                | JobOutput::TagPushed { .. }
                | JobOutput::TagDeleted { .. }))
        ) {
            self.tags_to_share.push(repo.clone());
        }
        if Self::apply_remote_event(
            &self.scheduler,
            state,
            self.remote_tags_dir.as_deref(),
            &label,
            &kind,
        ) {
            return;
        }
        if Self::apply_branch_delete_event(state, job, &label, &kind, &repo, out) {
            return;
        }
        if self.apply_fetch_times(&label, &kind, &repo, out) {
            return;
        }
        self.apply_stack_event(job, &label, &kind, &repo);
        self.apply_restack_event(job, &label, &kind, &repo);
        self.apply_land_event(job, &kind, &repo);
        self.apply_reach_event(&label, &kind, &repo, out);
        self.fetch_times_after(&label, &kind, &repo);
        let Some(state) = self.repos.get_mut(&repo) else {
            return;
        };
        Self::apply_new_worktree_event(state, job, &label, &kind);
        Self::apply_fast_forward_event(state, job, &kind);
        Self::apply_push_branches_event(state, job, &kind);
        Self::apply_search_replace_event(state, job, &kind);
        if label == MERGE_PREVIEW_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::MergePreview(mut preview))) = kind {
                let asked = state.merge_preview_requested.as_ref();
                if !asked.is_some_and(|(t, i)| *t == preview.target && *i == preview.into) {
                    return;
                }
                // A land's job read the overlap where its merge would run.
                if let Some(status) = state.status.as_ref().filter(|_| preview.into.is_empty()) {
                    preview.overlap = status
                        .changes
                        .iter()
                        .filter(|c| {
                            c.state != FileState::Ignored && preview.files.contains(&c.path)
                        })
                        .map(|c| c.path.clone())
                        .collect();
                }
                let target = preview.target.clone();
                state.merge_preview = Some(*preview);
                out.push(RuntimeEvent::MergePreviewLoaded { repo, target });
                return;
            }
        }
        if label == REBASE_CHECK_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::RebaseCheck(check))) = kind {
                if state.rebase_check_requested.as_deref() != Some(check.target.as_str()) {
                    return;
                }
                let target = check.target.clone();
                state.rebase_check = Some(*check);
                out.push(RuntimeEvent::RebaseCheckLoaded { repo, target });
                return;
            }
        }
        if label == PICK_CHECK_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::PickCheck(mut check))) = kind {
                if state.pick_check_requested.as_ref() != Some(&check.commits) {
                    return;
                }
                if let Some(status) = &state.status {
                    check.overlap = status
                        .changes
                        .iter()
                        .filter(|c| c.state != FileState::Ignored && check.files.contains(&c.path))
                        .map(|c| c.path.clone())
                        .collect();
                }
                state.pick_check = Some(*check);
                out.push(RuntimeEvent::PickCheckLoaded { repo });
                return;
            }
        }
        if let EventKind::Finished(Ok(JobOutput::Rebased(undo))) = &kind {
            state.last_rebase = Some(undo.as_ref().clone());
        }
        if label == UNDO_REBASE_JOB_LABEL && matches!(kind, EventKind::Finished(Ok(_))) {
            state.last_rebase = None;
        }
        if let EventKind::Finished(Ok(JobOutput::ConflictWritten(written))) = &kind {
            let (path, before, after, _) = written.as_ref();
            state.conflict_undo.push(ConflictUndo {
                path: path.clone(),
                before: before.clone(),
                after: after.clone(),
            });
            let excess = state.conflict_undo.len().saturating_sub(MAX_CONFLICT_UNDO);
            state.conflict_undo.drain(..excess);
            state.undo_pushed(UndoKind::ConflictChoice, job);
        }
        if label == UNDO_RESOLVE_JOB_LABEL {
            state.block_choice_undone(job, &kind);
        }
        if let EventKind::Finished(Ok(JobOutput::CommitUndone(message))) = &kind {
            out.push(RuntimeEvent::CommitUndone {
                repo: repo.clone(),
                message: message.clone(),
            });
        }
        if label == HEAD_MESSAGE_JOB_LABEL {
            if let EventKind::Finished(Ok(JobOutput::HeadMessage(message))) = kind {
                out.push(RuntimeEvent::HeadMessage { repo, message });
                return;
            }
        }
        if label == RECENT_COMMITS_JOB_LABEL {
            if let EventKind::Finished(result) = kind {
                let commits = match result {
                    Ok(JobOutput::RecentCommits(commits)) => commits,
                    _ => Vec::new(),
                };
                out.push(RuntimeEvent::RecentCommits { repo, commits });
            }
            return;
        }
        if label == FIND_REVISION_JOB_LABEL {
            let found = match kind {
                EventKind::Finished(Ok(JobOutput::Revision(found))) => Ok(found),
                EventKind::Finished(Err(err)) if err.kind != GitErrorKind::Cancelled => Err(err),
                _ => return,
            };
            out.push(RuntimeEvent::RevisionFound { repo, job, found });
            return;
        }
        if label == LOCATE_FILE_JOB_LABEL {
            let found = match kind {
                EventKind::Finished(Ok(JobOutput::Located(found))) => Ok(found),
                EventKind::Finished(Err(err)) if err.kind != GitErrorKind::Cancelled => Err(err),
                _ => return,
            };
            out.push(RuntimeEvent::FileLocated { repo, job, found });
            return;
        }
        if label == COMMIT_TEMPLATE_JOB_LABEL {
            if let EventKind::Finished(result) = kind {
                // A failed read is no template.
                let template = match result {
                    Ok(JobOutput::CommitTemplate(template)) => template,
                    _ => None,
                };
                out.push(RuntimeEvent::CommitTemplate { repo, template });
            }
            return;
        }
        if let Some(refresh) = RefreshKind::from_label(&label) {
            if refresh == RefreshKind::WorktreeBadges {
                if matches!(kind, EventKind::Finished(Ok(_))) {
                    self.badges_after_job(&repo);
                }
                return;
            }
            // What the repository's other open worktrees take from this one.
            let list = match &kind {
                EventKind::Finished(Ok(JobOutput::Worktrees(list))) => Some(list.clone()),
                _ => None,
            };
            let own_badge = matches!(refresh, RefreshKind::Status | RefreshKind::Operation)
                && matches!(kind, EventKind::Finished(Ok(_)));
            let scan = matches!(refresh, RefreshKind::Refs | RefreshKind::Worktrees)
                && matches!(kind, EventKind::Finished(Ok(_)));
            if refresh == RefreshKind::Status
                && matches!(kind, EventKind::Finished(_) | EventKind::Cancelled)
            {
                state.poll.status_landed();
            }
            if refresh == RefreshKind::Status && matches!(kind, EventKind::Finished(Ok(_))) {
                state.retry_failed_search();
            }
            if let EventKind::Finished(result) = &kind {
                if state.refresh_overtaken(refresh, job, result.is_ok()) {
                    return;
                }
                if refresh == RefreshKind::Status && result.is_ok() && !state.is_amending() {
                    state.drafts.status_read(job);
                }
                // A fetch in a terminal refreshes the refs. On a host each
                // poll reads them: the times are read when gitbello fetches.
                if refresh == RefreshKind::Refs && !crate::files::is_remote(&repo) {
                    submit_fetch_times(&self.scheduler, state, self.remote_tags_dir.as_deref());
                }
            }
            match kind {
                // Nothing changed: no event, so the UI does no work. A file
                // can still change without its status changing.
                EventKind::Finished(Ok(output))
                    if state.loaded.contains(refresh) && refresh_unchanged(state, &output) =>
                {
                    // On a host, the changed files' times say whether one did.
                    if refresh == RefreshKind::Status
                        && !host_stamps::submit_host_stamp(&self.scheduler, state)
                    {
                        after_same_status(&self.scheduler, state, &mut self.diff_generation, out);
                    }
                }
                EventKind::Finished(Ok(output)) => {
                    state.loaded = state.loaded.with(refresh);
                    let head = state.status.as_ref().map(|s| s.oid.clone());
                    apply_refresh(state, output);
                    // Which commits the remote lacks: after the refs, or
                    // HEAD on its own (a detached commit), move.
                    let head_moved = refresh == RefreshKind::Status
                        && head.is_some_and(|h| state.status.as_ref().map(|s| &s.oid) != Some(&h));
                    if refresh == RefreshKind::Refs || head_moved {
                        submit_local_only(&self.scheduler, state);
                    }
                    if refresh == RefreshKind::Status {
                        state.host_stamps.forget();
                        state.streams.changes_reload = true;
                        state.streams.changes_count = true;
                        submit_endings_scan(&self.scheduler, state);
                        commit_groups::submit_group_diffs(&self.scheduler, state);
                        folded::submit_generated_scan(&self.scheduler, state);
                        refresh_amend(&self.scheduler, state);
                        reload_ignore_rules(&self.scheduler, state);
                        out.push(RuntimeEvent::SelectionChanged { repo: repo.clone() });
                    }
                    // Staging, edits and commits all show up as a status change.
                    if refresh == RefreshKind::Status && state.diff.is_some() {
                        reload_changes_diff(&self.scheduler, state, &mut self.diff_generation);
                    }
                    if refresh == RefreshKind::Status {
                        compare_after_status(&self.scheduler, state, &mut self.diff_generation);
                        file_history_after_status(&self.scheduler, state, true, out);
                        blame_after_status(&self.scheduler, state, out);
                        line_histories_after_status(&self.scheduler, state);
                        repo_search_after_status(&self.scheduler, state);
                        files_after_status(state);
                        draft::check_drafts(&self.scheduler, state);
                    }
                    if refresh == RefreshKind::Refs {
                        compare_after_refs(&self.scheduler, state, &mut self.diff_generation);
                        repo_search_after_refs(&self.scheduler, state, out);
                        files_after_refs(state, out);
                    }
                    if refresh == RefreshKind::Status {
                        self.diff_generation += 1;
                        after_status_conflicts(&self.scheduler, state, self.diff_generation);
                    }
                    out.push(RuntimeEvent::Updated {
                        repo: repo.clone(),
                        kind: refresh,
                    });
                }
                EventKind::Finished(Err(error)) if error.kind != GitErrorKind::Cancelled => {
                    out.push(RuntimeEvent::RefreshFailed {
                        repo: repo.clone(),
                        kind: refresh,
                        error,
                    });
                }
                _ => {}
            }
            if let Some(list) = list {
                self.share_worktrees(&repo, job, &list, out);
            }
            if own_badge {
                self.share_own_badge(&repo, out);
            }
            if scan {
                self.scan_finished(&repo);
            }
            return;
        }
        if label == FETCH_JOB_LABEL || label == AUTO_FETCH_JOB_LABEL {
            let finished = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
            if finished && state.fetch_job == Some(job) {
                state.fetch_job = None;
                state.fetch_gate = None;
                state.next_auto_fetch = auto_fetch_interval.map(|i| Instant::now() + i);
                self.fetch_timers_to_share.push(repo.clone());
            }
            match &kind {
                EventKind::Finished(Ok(_)) => state.auto_fetch_failed = false,
                // Offline, Sync's card says so instead (`remote_reach`).
                EventKind::Finished(Err(err))
                    if label == AUTO_FETCH_JOB_LABEL && err.kind == GitErrorKind::Offline =>
                {
                    return;
                }
                // Report a failing auto-fetch once, not every interval.
                EventKind::Finished(Err(err))
                    if label == AUTO_FETCH_JOB_LABEL && err.kind != GitErrorKind::Cancelled =>
                {
                    if state.auto_fetch_failed {
                        return;
                    }
                    state.auto_fetch_failed = true;
                }
                _ => {}
            }
        }
        if matches!(kind, EventKind::Finished(Err(_)))
            && REFRESH_ON_FAILURE.contains(&label.as_str())
        {
            self.scheduler.request_refresh(&repo, RefreshSet::all());
        }
        if let EventKind::Finished(Ok(JobOutput::ShelfDropped { oid, subject })) = &kind {
            state.dropped_shelves.push(ShelfChange {
                old_oid: oid.clone(),
                new_oid: None,
                subject: subject.clone(),
            });
            state.undo_pushed(UndoKind::ShelfDiscard, job);
        }
        if let EventKind::Finished(Ok(JobOutput::ShelfChanged { change, remember })) = &kind {
            if *remember {
                state.dropped_shelves.push(change.clone());
                state.undo_pushed(UndoKind::ShelfDiscard, job);
            }
        }
        if let EventKind::Finished(Ok(JobOutput::ShelfUndone(change))) = &kind {
            if state.dropped_shelves.last() == Some(change) {
                state.dropped_shelves.pop();
                state.undo_popped(UndoKind::ShelfDiscard);
            }
        }
        let common = state.paths.as_ref().map(|p| p.common_dir.clone());
        let replacement = match &kind {
            EventKind::Finished(Ok(JobOutput::ShelfChanged { change, .. })) => {
                Some((change.old_oid.clone(), change.new_oid.clone()))
            }
            EventKind::Finished(Ok(JobOutput::ShelfUndone(change))) => Some((
                change.new_oid.clone().unwrap_or_default(),
                Some(change.old_oid.clone()),
            )),
            _ => None,
        };
        // Bound the Undo history and release its old protection refs on a
        // worker. A failed/crashed edit keeps its recovery reference.
        let excess = state.dropped_shelves.len().saturating_sub(MAX_SHELF_UNDO);
        let expired: Vec<ShelfChange> = state.dropped_shelves.drain(..excess).collect();
        if let Some(toplevel) = state.toplevel.clone() {
            for change in expired {
                self.scheduler.submit(JobSpec::write(
                    &repo,
                    FORGET_SHELF_UNDO_JOB_LABEL,
                    RefreshSet::EMPTY,
                    {
                        let toplevel = toplevel.clone();
                        move |ctx| {
                            ctx.backend()
                                .forget_shelf_change(&toplevel, &change.old_oid, ctx.cancel_token())
                                .map(|()| JobOutput::Done)
                        }
                    },
                ));
            }
        }
        if let Some((old_oid, new_oid)) = replacement {
            for (key, sibling) in &self.repos {
                if key == &repo
                    || (common.is_some()
                        && sibling.paths.as_ref().map(|p| &p.common_dir) == common.as_ref())
                {
                    out.push(RuntimeEvent::ShelfReplaced {
                        repo: key.clone(),
                        old_oid: old_oid.clone(),
                        new_oid: new_oid.clone(),
                    });
                }
            }
        }
        // The stash list is shared by every worktree of the repository.
        let shelf_job = [
            SHELVE_JOB_LABEL,
            RESTORE_SHELF_JOB_LABEL,
            RESTORE_SHELF_FILE_JOB_LABEL,
            DISCARD_SHELF_FILE_JOB_LABEL,
            RENAME_SHELF_JOB_LABEL,
            DISCARD_SHELF_JOB_LABEL,
            UNDO_SHELF_DISCARD_JOB_LABEL,
            CHECKOUT_JOB_LABEL,
            MOVE_SHELVES_JOB_LABEL,
            MOVE_SHELF_JOB_LABEL,
            UNDO_SHELF_MOVE_JOB_LABEL,
            // A delete can shelve the worktree's changes first.
            DELETE_BRANCH_JOB_LABEL,
            REMOVE_WORKTREE_JOB_LABEL,
            CLEANUP_JOB_LABEL,
            UNDO_CLEANUP_JOB_LABEL,
            LAND_JOB_LABEL,
        ]
        .contains(&label.as_str());
        let ignore_job = IGNORE_WRITE_LABELS.contains(&label.as_str());
        if ignore_job && matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
            // `info/exclude` applies to every worktree of the repository,
            // the global excludes file to every repository.
            let everywhere = self
                .repos
                .get_mut(&repo)
                .is_some_and(|s| s.ignore.take_global(job));
            for (other, sibling) in &self.repos {
                if *other != repo
                    && (everywhere
                        || sibling.paths.as_ref().map(|p| &p.common_dir) == common.as_ref())
                {
                    let status = RefreshSet::EMPTY.with(RefreshKind::Status);
                    self.scheduler.request_refresh(other, status);
                }
            }
        }
        if shelf_job && matches!(kind, EventKind::Finished(_)) {
            for (other, sibling) in &self.repos {
                if *other != repo
                    && sibling.paths.as_ref().map(|p| &p.common_dir) == common.as_ref()
                {
                    let stashes = RefreshSet::EMPTY.with(RefreshKind::Stashes);
                    self.scheduler.request_refresh(other, stashes);
                }
            }
        }
        if [
            DISCARD_JOB_LABEL,
            UNDO_DISCARD_JOB_LABEL,
            RESTORE_LEFT_JOB_LABEL,
        ]
        .contains(&label.as_str())
        {
            self.discard_landed(&repo, job, &kind, out);
        }
        let Some(state) = self.repos.get_mut(&repo) else {
            return;
        };
        if let EventKind::Finished(Ok(JobOutput::ShelvedLines(picks))) = &kind {
            for (path, pick) in picks {
                state.selection.set_after_index_change(path, pick.clone());
            }
            out.push(RuntimeEvent::SelectionChanged { repo: repo.clone() });
        }
        if let EventKind::Finished(Ok(JobOutput::Discarded(backup))) = &kind {
            if !backup.files.is_empty() || label == DISCARD_JOB_LABEL {
                state.keep_discard(job, backup.as_ref().clone());
            }
        }
        let state = match kind {
            EventKind::Started => JobState::Started,
            EventKind::Progress(progress) => JobState::Progress(progress),
            EventKind::Finished(result) => JobState::Finished(result.err()),
            EventKind::Cancelled => JobState::Cancelled,
        };
        // A superseded graph load reports itself cancelled; nobody needs that.
        if label == GRAPH_JOB_LABEL && state == JobState::Cancelled {
            return;
        }
        out.push(RuntimeEvent::Job {
            repo,
            job,
            label,
            state,
        });
    }

    /// Searches rows that loaded since the last job, and reports searches
    /// that changed.
    fn advance_searches(&mut self, out: &mut Vec<RuntimeEvent>) {
        for state in self.repos.values_mut() {
            let reported = match &state.search {
                Some(search) => {
                    search.submit_if_behind(&self.scheduler, &self.runner, state.key.clone());
                    (search.version(), search.is_done())
                }
                None => (0, false),
            };
            if reported != state.search_reported {
                state.search_reported = reported;
                out.push(RuntimeEvent::SearchChanged {
                    repo: state.key.clone(),
                });
            }
        }
    }

    /// Repositories with a dirty graph whose refs refresh has not reported
    /// yet. (A status refresh does not hold a reload: the load reads the
    /// refs itself, and while files keep changing one is nearly always on
    /// its way.)
    fn graphs_awaiting_refresh(&self) -> HashSet<PathBuf> {
        self.repos
            .values()
            .filter(|state| state.graph_dirty_since.is_some())
            .filter(|state| {
                let pending = self.scheduler.pending_refreshes(&state.key);
                pending.contains(RefreshKind::Refs)
            })
            .map(|state| state.key.clone())
            .collect()
    }

    fn reload_dirty_graphs(&mut self, held: &HashSet<PathBuf>, out: &mut Vec<RuntimeEvent>) {
        for state in self.repos.values_mut() {
            let due = state.graph_dirty_since.is_some_and(|since| {
                let waited = since.elapsed();
                waited >= GRAPH_RELOAD_DELAY
                    && (waited >= GRAPH_RELOAD_MAX_HOLD || !held.contains(&state.key))
            });
            // A hidden history stays dirty until it is shown. A reload that
            // is running finishes first (cancelling it for a newer one would
            // never finish while refs keep moving); then this one runs, and
            // usually finds nothing new.
            if due && state.head_info_stale && state.is_ready() {
                state.head_info_stale = false;
                submit_head_info(&self.scheduler, &state.key);
            }
            if !due || !state.history_visible || !state.is_ready() || state.next_graph.is_some() {
                continue;
            }
            state.graph_dirty_since = None;
            let previous = state
                .graph
                .as_ref()
                .filter(|g| {
                    g.scope() == state.history_scope && g.progress().state == LoadState::Done
                })
                .map(GraphLoader::reader);
            if previous.is_some() {
                // The rows shown stay until the reload is done.
                state.next_graph = Some(
                    GraphLoader::submit_reload(
                        &self.scheduler,
                        self.runner.clone(),
                        state.key.clone(),
                        state.history_scope,
                        previous,
                    )
                    .0,
                );
                out.push(RuntimeEvent::GraphReloading {
                    repo: state.key.clone(),
                });
                continue;
            }
            // Nothing complete to keep showing: start over in the open.
            state.next_graph = None;
            state.graph = Some(
                GraphLoader::submit_scoped(
                    &self.scheduler,
                    self.runner.clone(),
                    state.key.clone(),
                    state.history_scope,
                )
                .0,
            );
            state.restart_search();
            out.push(RuntimeEvent::GraphReset {
                repo: state.key.clone(),
            });
        }
    }

    /// Reports repositories whose pending refreshes changed, so the UI can
    /// show that what it shows is being read again.
    fn report_refreshing(&mut self, out: &mut Vec<RuntimeEvent>) {
        let pending = self.scheduler.pending_refresh_map();
        for state in self.repos.values_mut() {
            let now = pending.get(&state.key).copied().unwrap_or_default();
            let held = self
                .watcher
                .as_ref()
                .and_then(|watcher| watcher.held_file(&state.key));
            if now != state.refreshing || held != state.held_file {
                state.refreshing = now;
                state.held_file = held;
                out.push(RuntimeEvent::Refreshing {
                    repo: state.key.clone(),
                });
            }
        }
    }

    /// Puts finished reloads in place of the graphs they reloaded.
    fn swap_reloaded_graphs(&mut self, out: &mut Vec<RuntimeEvent>) {
        for state in self.repos.values_mut() {
            let Some(next) = &state.next_graph else {
                continue;
            };
            let progress = next.progress();
            if !progress.is_finished() {
                continue;
            }
            let Some(next) = state.next_graph.take() else {
                continue;
            };
            let replaced = match progress.state {
                LoadState::Done if next.is_unchanged() => false,
                LoadState::Done | LoadState::Failed(_) => {
                    state.graph = Some(next);
                    state.restart_search();
                    true
                }
                LoadState::Cancelled | LoadState::Loading => false,
            };
            if replaced {
                out.push(RuntimeEvent::GraphReset {
                    repo: state.key.clone(),
                });
            } else {
                out.push(RuntimeEvent::GraphReloading {
                    repo: state.key.clone(),
                });
            }
        }
    }

    /// Tells whether the History view shows `key`. A hidden history does not
    /// reload; it catches up (usually by loading just the new commits) when
    /// shown again.
    pub fn set_history_visible(&mut self, key: &Path, visible: bool) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        state.history_visible = visible;
    }

    /// The backend, for one-off reads outside the job system (CLI, tests).
    pub fn backend(&self) -> &dyn GitBackend {
        self.backend.as_ref()
    }
}

/// After a status that found nothing new, when a file may still have changed
/// without its status changing: what shows files' content is read again.
fn after_same_status(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    generation: &mut u64,
    out: &mut Vec<RuntimeEvent>,
) {
    state.streams.changes_reload = true;
    submit_endings_scan(scheduler, state);
    commit_groups::submit_group_diffs(scheduler, state);
    folded::submit_generated_scan(scheduler, state);
    // These read more than the status shows (ignored files, the amend's
    // files); they run only while the rules viewer or an amend is open.
    refresh_amend(scheduler, state);
    reload_ignore_rules(scheduler, state);
    if state.diff.is_some() {
        reload_changes_diff(scheduler, state, generation);
    }
    compare_after_status(scheduler, state, generation);
    file_history_after_status(scheduler, state, false, out);
    blame_after_status(scheduler, state, out);
    line_histories_after_status(scheduler, state);
    repo_search_after_status(scheduler, state);
    files_after_status(state);
    draft::check_drafts(scheduler, state);
    // Conflict markers live in the files, not the status.
    if state.conflict.is_some()
        || state.operation.is_some()
        || !state.streams.conflict_slots().is_empty()
    {
        *generation += 1;
        after_status_conflicts(scheduler, state, *generation);
    }
}

/// Whether a refresh read what the state already has.
fn refresh_unchanged(state: &RepoState, output: &JobOutput) -> bool {
    match output {
        JobOutput::Status(status) => state.status.as_ref() == Some(status),
        JobOutput::Refs(refs, remotes) => {
            state.refs.as_ref() == Some(refs) && state.remote_list.as_ref() == Some(remotes)
        }
        JobOutput::Worktrees(worktrees) => state.worktrees.as_ref() == Some(worktrees),
        JobOutput::Operation(details) => {
            state.operation.is_some() == details.is_some() && state.operation_details == *details
        }
        JobOutput::Stashes(stashes) => state.stashes.as_ref() == Some(stashes),
        _ => false,
    }
}

fn apply_refresh(state: &mut RepoState, output: JobOutput) {
    match output {
        JobOutput::Status(status) => {
            let moved = state
                .status
                .as_ref()
                .is_some_and(|old| old.oid != status.oid || old.head != status.head);
            if moved {
                state.graph_dirty_since = Some(Instant::now());
                state.head_info_stale = true;
            }
            if moved {
                state.end_amend();
            }
            if let Some(session) = &mut state.amend {
                let picks = &mut session.saved_selection;
                picks.reconcile(&draft::with_unsaved(&state.drafts, picks, &status));
            } else {
                let with = draft::with_unsaved(&state.drafts, &state.selection, &status);
                state.selection.reconcile(&with);
                apply_ignore_picks(state);
            }
            state.status = Some(status);
            state.rebuild_changes();
            refresh_diff_picks(state);
        }
        JobOutput::Refs(refs, remotes) => {
            if state.refs.as_ref().is_some_and(|old| *old != refs) {
                state.graph_dirty_since = Some(Instant::now());
                state.head_info_stale = true;
            }
            state.labels = labels_by_commit(&refs);
            state.outside_head.refs_changed();
            state.stack.refs_changed();
            state.refs = Some(refs);
            state.remotes = Some(remotes.iter().map(|r| r.name.clone()).collect());
            state.remote_list = Some(remotes);
            state.mark_shelf_branches();
        }
        JobOutput::Worktrees(worktrees) => state.worktrees = Some(worktrees),
        JobOutput::Operation(details) => {
            if details.is_some() {
                state.end_amend();
            }
            if state.operation.is_some() && details.is_none() {
                // The operation ended (finished or aborted): its block
                // choices can no longer be undone, and a later conflict of
                // the same files starts clean.
                state.choices.clear();
                state.conflict_undo.clear();
                state.conflict_undoing.clear();
            }
            state.operation = details.as_ref().map(|d| d.kind);
            state.operation_details = details;
            // Resolved files are grouped with the conflicts only during one.
            state.rebuild_changes();
        }
        JobOutput::Stashes(stashes) => {
            state.shelves = shelves(&stashes);
            state.mark_shelf_branches();
            let live: std::collections::HashSet<&str> =
                state.shelves.iter().map(|s| s.oid.as_str()).collect();
            state
                .shelf_files
                .retain(|oid, _| live.contains(oid.as_str()));
            state.stashes = Some(stashes);
        }
        JobOutput::Opened { .. }
        | JobOutput::Cleanup(_)
        | JobOutput::Finished(_)
        | JobOutput::Done
        | JobOutput::Summary(_)
        | JobOutput::HomeWorktrees(_)
        | JobOutput::HomeBadge(_)
        | JobOutput::MissingRepos(_)
        | JobOutput::Ssh(_)
        | JobOutput::Avatar(_)
        | JobOutput::Scan(_)
        | JobOutput::ActivityEvents(_)
        | JobOutput::ActivityLeft(_)
        | JobOutput::Location(_)
        | JobOutput::Version(_)
        | JobOutput::HostCopySent(_)
        | JobOutput::MarkdownImages { .. }
        | JobOutput::ImageSides { .. }
        | JobOutput::Diff { .. }
        | JobOutput::PlainDiff { .. }
        | JobOutput::OldFile { .. }
        | JobOutput::LineStates(_)
        | JobOutput::Draft(_)
        | JobOutput::DraftsChecked(_)
        | JobOutput::DraftsIndexed(_)
        | JobOutput::Saved(_)
        | JobOutput::SearchReplaced(_)
        | JobOutput::SearchReplaceUndone(_)
        | JobOutput::HeadMessage(_)
        | JobOutput::CommitTemplate(_)
        | JobOutput::RecentCommits(_)
        | JobOutput::Revision(_)
        | JobOutput::Located(_)
        | JobOutput::Amend(_)
        | JobOutput::AmendChanges { .. }
        | JobOutput::Commit(_)
        | JobOutput::StreamFind(_)
        | JobOutput::StreamStats(_)
        | JobOutput::PageCounts(_)
        | JobOutput::Compare { .. }
        | JobOutput::Discarded(_)
        | JobOutput::DiscardUndone(_)
        | JobOutput::PatchCheck(_)
        | JobOutput::PatchApplied(_)
        | JobOutput::ShelvedLines(_)
        | JobOutput::EndingsOnly(_)
        | JobOutput::HostStamp(_)
        | JobOutput::GroupDiffs(_)
        | JobOutput::CommitRun(_)
        | JobOutput::Generated(_)
        | JobOutput::WorkingStats { .. }
        | JobOutput::FileVersionsNamed { .. }
        | JobOutput::BlamedVersion(_)
        | JobOutput::LineHistory(_)
        | JobOutput::Definitions(_)
        | JobOutput::ShelfFiles(..)
        | JobOutput::ShelfDropped { .. }
        | JobOutput::ShelfMoved(_)
        | JobOutput::ShelfMoveUndone(_)
        | JobOutput::FolderSize(_)
        | JobOutput::CleanedUp(_)
        | JobOutput::CleanupUndone(_)
        | JobOutput::Landed(_)
        | JobOutput::LandUndone(_)
        | JobOutput::BranchRenamed(_)
        | JobOutput::BranchRenameUndone(_)
        | JobOutput::MergePreview(_)
        | JobOutput::RebaseCheck(_)
        | JobOutput::PickCheck(_)
        | JobOutput::ResetCheck(_)
        | JobOutput::ArrangeCheck(_)
        | JobOutput::AbsorbCheck(_)
        | JobOutput::FoldInCheck(_)
        | JobOutput::Rebased(_)
        | JobOutput::Fetched { .. }
        | JobOutput::RemoteRenamed { .. }
        | JobOutput::Metered(_)
        | JobOutput::TagPushed { .. }
        | JobOutput::TagDeleted { .. }
        | JobOutput::LocalOnly { .. }
        | JobOutput::SavedRemoteTags(_)
        | JobOutput::FetchTimes(_)
        | JobOutput::Conflict { .. }
        | JobOutput::ConflictScan { .. }
        | JobOutput::ConflictWritten(_)
        | JobOutput::HeadInfo(_)
        | JobOutput::Identity(_)
        | JobOutput::Identities(_)
        | JobOutput::ProfileUndo(_)
        | JobOutput::SigningKeys(_)
        | JobOutput::OpLog(_)
        | JobOutput::Tags(_)
        | JobOutput::RestorePlan(_)
        | JobOutput::CommitUndone(_)
        | JobOutput::IgnorePreview(_)
        | JobOutput::IgnoreRules(_)
        | JobOutput::IgnoreSources(_)
        | JobOutput::Ignored(_)
        | JobOutput::BranchDeleteInfo(_)
        | JobOutput::WorktreeDeleteInfo(_)
        | JobOutput::BranchDeleted(_)
        | JobOutput::BranchRestored(_)
        | JobOutput::WorktreeCreated(_)
        | JobOutput::WorktreeSetupDone(_)
        | JobOutput::WorktreeUndone(_)
        | JobOutput::WorktreeMoved(_)
        | JobOutput::FastForwarded(_)
        | JobOutput::FastForwardUndone(_)
        | JobOutput::Stacks(_)
        | JobOutput::StacksMerged(_)
        | JobOutput::StackPushPlan(_)
        | JobOutput::StackPushed(_)
        | JobOutput::BranchesPushed(_)
        | JobOutput::RestackCheck(_)
        | JobOutput::Restacked(_)
        | JobOutput::RestackUndone(_)
        | JobOutput::RestackPaused(_)
        | JobOutput::DefaultBranch(_) => {}
        JobOutput::ShelfChanged { .. } | JobOutput::ShelfUndone(_) => {}
    }
}

/// Whether the worktree at `toplevel` was deleted: its `.git` is gone. The
/// folder itself may linger while another program holds it open (Windows).
fn worktree_gone(toplevel: &Path) -> bool {
    // A host's folders are not on this disk: a dropped connection is not a
    // deleted worktree.
    // fs: local (an SSH worktree is never taken for gone here)
    !crate::ssh::Location::is_ssh(toplevel) && !toplevel.join(".git").exists()
}

/// What worktree jobs refresh: the list, its badges, and refs (branches
/// show which worktree has them).
fn worktree_refresh() -> RefreshSet {
    [
        RefreshKind::Worktrees,
        RefreshKind::WorktreeBadges,
        RefreshKind::Refs,
    ]
    .into_iter()
    .collect()
}

/// How long a removal keeps trying to delete what git left of a worktree's
/// folder: files held briefly (an indexer, a refresh still running there)
/// are freed within it.
const LEFTOVER_RETRY: Duration = Duration::from_secs(2);

/// Removes worktree `path` with `git worktree remove`, or deletes the rest of
/// its folder when an earlier removal left part of it (`leftovers`).
///
/// On Windows git cannot delete a running executable or a loaded library, and
/// stops partway through the folder after it has already unregistered the
/// worktree. So a program running files from the folder stops the removal
/// before anything is deleted ([`GitErrorKind::InUse`]). Files held otherwise
/// (a terminal or editor in the folder) still stop git partway: the rest is
/// retried briefly, then reported as [`GitErrorKind::FolderLeft`].
fn remove_worktree(
    backend: &dyn GitBackend,
    repo: &Path,
    path: &Path,
    force: bool,
    leftovers: &Mutex<HashSet<PathBuf>>,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    refuse_in_use(path)?;
    remove_unused_worktree(backend, repo, path, force, leftovers, cancel)
}

/// Fails with [`GitErrorKind::InUse`] while programs run files from `path`.
fn refuse_in_use(path: &Path) -> Result<(), GitError> {
    let users = processes_using(path);
    if users.is_empty() {
        Ok(())
    } else {
        Err(folder_error(path, GitErrorKind::InUse, &users, None))
    }
}

/// [`remove_worktree`] once nothing runs from the folder.
fn remove_unused_worktree(
    backend: &dyn GitBackend,
    repo: &Path,
    path: &Path,
    force: bool,
    leftovers: &Mutex<HashSet<PathBuf>>,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let key = normalize(path);
    let left = leftovers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&key);
    if left {
        return delete_leftover(path, &key, leftovers, None);
    }
    // Only a worktree that git unregistered counts as left behind; when the
    // list cannot be read, nothing does.
    let registered = |cancel: &CancelToken| {
        backend
            .worktrees(repo, cancel)
            .map(|list| list.iter().any(|wt| normalize(&wt.path) == key))
    };
    let was_registered = registered(cancel).unwrap_or(false);
    let remove = WorktreeOp::Remove {
        path: path.to_path_buf(),
        force,
    };
    let Err(err) = backend.worktree_op(repo, &remove, cancel) else {
        return Ok(());
    };
    if !was_registered
        || !crate::files::exists(path)
        || registered(&CancelToken::new()).unwrap_or(true)
    {
        return Err(err);
    }
    leftovers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key.clone());
    delete_leftover(path, &key, leftovers, Some(&err.stderr))
}

/// Deletes what is left of a removed worktree's folder, retrying for
/// [`LEFTOVER_RETRY`]. `git_stderr` is the failed removal's, for the details.
fn delete_leftover(
    path: &Path,
    key: &Path,
    leftovers: &Mutex<HashSet<PathBuf>>,
    git_stderr: Option<&str>,
) -> Result<(), GitError> {
    let started = Instant::now();
    loop {
        match crate::files::remove_dir_all(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                if started.elapsed() < LEFTOVER_RETRY {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                let users = processes_using(path);
                let cause = users.is_empty().then(|| err.to_string());
                let mut error = folder_error(path, GitErrorKind::FolderLeft, &users, cause);
                if let Some(stderr) = git_stderr {
                    error.stderr = format!("{}\n\n{}", error.stderr, stderr.trim_end());
                }
                return Err(error);
            }
            _ => {
                leftovers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(key);
                return Ok(());
            }
        }
    }
}

/// An error about worktree folder `path`: its first line names `users` (or
/// `cause`), the next ones what each has loaded from the folder.
fn folder_error(
    path: &Path,
    kind: GitErrorKind,
    users: &[ProcessUse],
    cause: Option<String>,
) -> GitError {
    let names: Vec<String> = users.iter().map(ToString::to_string).collect();
    let mut stderr = format!("error: {}", cause.unwrap_or_else(|| names.join(", ")));
    for user in users {
        stderr.push_str(&format!("\n{user}: {}", user.file.display()));
    }
    let command = format!(
        "worktree remove {}",
        path.to_string_lossy().replace('\\', "/")
    );
    GitError::new(command, kind, stderr)
}

/// Fetches `task`'s remote, then adds the worktree with its new branch. On
/// failure, removes what `git worktree add` left behind (it may have
/// created the branch before refusing the folder).
/// Where the run of several cherry-picks, reverts or mailbox patches in
/// progress started, if that is what `operation` is.
fn sequence_start(
    backend: &dyn GitBackend,
    toplevel: &Path,
    operation: Operation,
    cancel: &CancelToken,
) -> Result<Option<String>, GitError> {
    match operation {
        Operation::CherryPick | Operation::Revert | Operation::ApplyMailbox => {
            backend.sequence_start(toplevel, cancel)
        }
        _ => Ok(None),
    }
}

/// After Continue or Skip: once the run that started at `start` on `branch`
/// is finished (git's sequencer is done with it), it is offered as one undo.
fn finish_run(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: Option<String>,
    operation: Operation,
    start: Option<String>,
) -> Result<JobOutput, GitError> {
    let (Some(branch), Some(start)) = (branch, start) else {
        return Ok(JobOutput::Done);
    };
    // The run goes on (another commit stopped it): nothing to offer yet.
    if backend
        .sequence_start(toplevel, &CancelToken::new())?
        .is_some()
    {
        return Ok(JobOutput::Done);
    }
    run_done(backend, toplevel, branch, operation, Some(start))
}

/// The undo of a run of cherry-picks or reverts on `branch` from `before`
/// to HEAD, counting the commits it made.
fn run_done(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: String,
    operation: Operation,
    before: Option<String>,
) -> Result<JobOutput, GitError> {
    // Done: reading where it ended must not be cut short.
    let cancel = CancelToken::new();
    let after = backend.resolve(toplevel, "HEAD", &cancel)?;
    let (Some(before), Some(after)) = (before, after) else {
        return Ok(JobOutput::Done);
    };
    if before == after {
        return Ok(JobOutput::Done);
    }
    let count = backend.count_commits(toplevel, std::slice::from_ref(&before), &after, &cancel)?;
    Ok(JobOutput::Rebased(Box::new(RebaseUndo {
        branch,
        onto: String::new(),
        before,
        after,
        rewrite: None,
        reset: None,
        run: Some(RunDone { operation, count }),
    })))
}

/// Reads what the undo strip and the graph's `in_head` need.
fn submit_head_info(scheduler: &JobScheduler, key: &Path) {
    scheduler.submit(JobSpec::read(key, HEAD_INFO_JOB_LABEL, |ctx| {
        ctx.backend()
            .head_info(ctx.repo(), ctx.cancel_token())
            .map(|info| JobOutput::HeadInfo(Box::new(info)))
    }));
}

/// Starts loading the conflicted file `slot` shows (One file's resolver or
/// a Changes card's) as `generation`.
fn submit_conflict(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    slot: DiffSlot,
    generation: u64,
) {
    let key = state.key.clone();
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let writes_done = state.writes_done;
    let Some(conflict) = state.conflict_in_mut(slot) else {
        return;
    };
    if let Some(job) = conflict.job.take().filter(|_| conflict.loading) {
        scheduler.cancel(job);
    }
    conflict.generation = generation;
    conflict.loading = true;
    conflict.writes_seen = writes_done;
    let (path, kind) = (conflict.path.clone(), conflict.kind);
    let job = scheduler.submit(JobSpec::read(&key, CONFLICT_JOB_LABEL, move |ctx| {
        let file = ctx
            .backend()
            .conflict_file(&toplevel, &path, kind, ctx.cancel_token())?;
        let images = if file.kind == ConflictKind::Binary {
            image::read_conflict_sides(
                ctx.backend(),
                &toplevel,
                &path,
                Some(MAX_IMAGE_BYTES),
                ctx.cancel_token(),
            )?
        } else {
            None
        };
        Ok(JobOutput::Conflict {
            generation,
            file: Box::new(file),
            images: images.map(Box::new),
        })
    }));
    if let Some(conflict) = state.conflict_in_mut(slot) {
        conflict.job = Some(job);
    }
}

/// Stores a loaded conflicted file in the slot whose load it is, if any; a
/// text file without conflict blocks left is staged as resolved.
fn apply_conflict(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    diff_generation: &mut u64,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let show_base = state.conflict_show_base;
    let Some(slot) = state.conflict_slots().into_iter().find(|&slot| {
        state
            .conflict_in(slot)
            .is_some_and(|c| c.loading && c.job == Some(job))
    }) else {
        return;
    };
    let mut resolved = None;
    match kind {
        EventKind::Finished(Ok(JobOutput::Conflict {
            generation,
            file,
            images,
        })) => {
            let writes_done = state.writes_done;
            let Some(conflict) = state
                .conflict_in_mut(slot)
                .filter(|c| c.generation == generation && c.path == file.path)
            else {
                return;
            };
            if conflict.writes_seen != writes_done {
                // A write (a save, a block choice) ended while it read: the
                // file may have changed after it was read, so it is read
                // again rather than shown over what the write left.
                submit_conflict(scheduler, state, slot, generation);
                return;
            }
            conflict.job = None;
            conflict.loading = false;
            conflict.error = None;
            conflict.images = images.map(|i| *i);
            if file.is_resolved_text() {
                resolved = Some(file.path.clone());
            }
            conflict.kind = file.kind;
            conflict.file = Some(*file);
            conflict.relayout(show_base);
            // The draft follows the file read (or keeps its edits), and the
            // resolver shows the draft's text.
            let mut ui = draft::Ui {
                scheduler,
                generation: diff_generation,
                repo,
                out,
            };
            draft::conflict_landed(state, &mut ui, slot);
        }
        EventKind::Finished(Err(error)) if error.kind != GitErrorKind::Cancelled => {
            let Some(conflict) = state.conflict_in_mut(slot) else {
                return;
            };
            conflict.job = None;
            conflict.loading = false;
            conflict.error = Some(error);
        }
        _ => return,
    }
    submit_conflict_states(scheduler, state, slot);
    if let Some(path) = resolved.filter(|p| state.is_unmerged(p)) {
        submit_mark_resolved(scheduler, state, vec![path]);
    }
    out.push(RuntimeEvent::DiffChanged {
        repo: repo.to_path_buf(),
        slot,
    });
    conflict_card_changed(state, slot, repo, out);
}

/// Drops the block choices of files no longer unmerged whose choices can
/// no longer be undone (every file's go when the operation ends, see
/// `JobOutput::Operation`).
fn prune_choices(state: &mut RepoState) {
    let keep: HashSet<PathBuf> = state
        .choices
        .keys()
        .filter(|p| {
            state.is_unmerged(p)
                || state.conflict_undo.iter().any(|u| &u.path == *p)
                || state.conflict_undoing.iter().any(|u| &u.undo.path == *p)
        })
        .cloned()
        .collect();
    state.choices.retain(|p, _| keep.contains(p));
}

/// Stages conflicted files whose markers are gone.
fn submit_mark_resolved(scheduler: &JobScheduler, state: &RepoState, paths: Vec<PathBuf>) {
    let Some(toplevel) = state.toplevel.clone().filter(|_| !paths.is_empty()) else {
        return;
    };
    scheduler.submit(JobSpec::write(
        &state.key,
        MARK_RESOLVED_JOB_LABEL,
        RefreshSet::EMPTY.with(RefreshKind::Status),
        move |ctx| {
            // The reads that found them unmarked may have run beside a save
            // (a file read half written has no markers): look again here,
            // where no other write of the repository runs.
            let paths: Vec<PathBuf> = paths
                .into_iter()
                .filter(|path| has_no_markers(&toplevel, path))
                .collect();
            if paths.is_empty() {
                return Ok(JobOutput::Done);
            }
            ctx.backend()
                .conflict_op(&toplevel, &ConflictOp::Stage { paths }, ctx.cancel_token())
                .map(|()| JobOutput::Done)
        },
    ));
}

/// Whether text file `path` of the worktree reads without conflict markers.
fn has_no_markers(toplevel: &Path, path: &Path) -> bool {
    match crate::files::read(toplevel.join(path)) {
        Ok(bytes) => {
            !crate::diff::looks_binary(&bytes)
                && merge::parse_blocks(&merge::split_lines(&bytes)).is_empty()
        }
        Err(_) => false,
    }
}

/// After a status refresh: the selected conflicted file reloads, or shows
/// as a diff once resolved (and a diff of a file that became conflicted
/// shows its conflicts); while conflicts are around, the resolved files are
/// read and files whose markers went away are found.
fn after_status_conflicts(scheduler: &JobScheduler, state: &mut RepoState, generation: u64) {
    let diff_path = state
        .diff
        .as_ref()
        .filter(|d| !matches!(d.target.kind, DiffKind::ConflictSide { .. }))
        .map(|d| d.target.path.clone());
    if let Some(kind) = diff_path.as_deref().and_then(|p| state.conflict_kind(p)) {
        if let Some(path) = diff_path {
            state.diff = None;
            state.conflict = Some(ConflictState::new(path, kind));
        }
    }
    if let Some(path) = state.conflict.as_ref().map(|c| c.path.clone()) {
        if state.is_unmerged(&path) {
            submit_conflict(scheduler, state, DiffSlot::Changes, generation);
        } else {
            state.conflict = None;
            let target = state
                .status
                .as_ref()
                .filter(|s| s.changes.iter().any(|c| c.path == path))
                .map(|s| changes::diff_target(s, &path));
            if let Some(target) = target {
                state.diff = Some(DiffState::new(target, false));
                submit_diff(scheduler, state, DiffSlot::Changes, generation);
            }
        }
    }
    // The cards' resolvers read their files again (one whose file is no
    // longer conflicted closes as the Changes list is taken again).
    for slot in state.streams.conflict_slots() {
        let unmerged = state
            .conflict_in(slot)
            .is_some_and(|c| state.is_unmerged(&c.path));
        if unmerged {
            submit_conflict(scheduler, state, slot, generation);
        }
    }
    prune_choices(state);
    let Some(status) = &state.status else {
        return;
    };
    if !status.has_conflicts() && state.operation.is_none() && state.resolved.is_empty() {
        return;
    }
    let (Some(toplevel), key) = (state.toplevel.clone(), state.key.clone()) else {
        return;
    };
    let text: Vec<PathBuf> = status
        .changes
        .iter()
        .filter(|c| {
            matches!(
                c.state,
                FileState::Unmerged(conflict) if ConflictKind::from_status(conflict).is_text()
            )
        })
        .map(|c| c.path.clone())
        .collect();
    scheduler.submit(JobSpec::read(&key, CONFLICT_SCAN_JOB_LABEL, move |ctx| {
        let resolved = ctx
            .backend()
            .resolved_paths(&toplevel, ctx.cancel_token())?;
        let unmarked = text
            .into_iter()
            .filter(|path| has_no_markers(&toplevel, path))
            .collect();
        Ok(JobOutput::ConflictScan { resolved, unmarked })
    }));
}

/// Whether the undo job that ended as `kind` failed in a way that another
/// try may get past: not when what it takes back changed since. `None` while
/// it runs.
fn undo_failed(kind: &EventKind) -> Option<bool> {
    match kind {
        EventKind::Started | EventKind::Progress(_) => None,
        EventKind::Finished(Ok(_)) => Some(false),
        EventKind::Finished(Err(error)) => Some(error.kind != GitErrorKind::Stale),
        EventKind::Cancelled => Some(true),
    }
}

/// A tracked file with unstaged edits to its content.
fn has_unstaged_edit(change: &FileChange) -> bool {
    !change.submodule
        && matches!(
            change.state,
            FileState::Tracked {
                worktree: Change::Modified,
                ..
            }
        )
}

/// Backs up the files of `restored` (for Undo, like a discard), then
/// writes each one's new bytes.
fn write_restored(
    backend: &dyn GitBackend,
    toplevel: &Path,
    restored: Vec<(PathBuf, Vec<u8>)>,
    cancel: &CancelToken,
) -> Result<JobOutput, GitError> {
    let changed: Vec<PathBuf> = restored.iter().map(|(p, _)| p.clone()).collect();
    let backups = backend.backup(toplevel, &changed, cancel)?;
    for (path, bytes) in restored {
        let target = toplevel.join(&path);
        crate::files::write(&target, bytes).map_err(|err| {
            GitError::new(
                format!("write {}", target.display()),
                GitErrorKind::Io,
                err.to_string(),
            )
        })?;
    }
    let backup = DiscardBackup::after(backend, toplevel, backups);
    Ok(JobOutput::Discarded(Box::new(backup)))
}

/// The working copy of `path` with the UTF-8 byte order mark its unstaged
/// changes added or removed put back, or `None` when they did neither.
fn restored_bom(
    backend: &dyn GitBackend,
    toplevel: &Path,
    path: &Path,
    cancel: &CancelToken,
) -> Result<Option<Vec<u8>>, GitError> {
    let diff = backend.diff(
        toplevel,
        &unstaged_target(path),
        Some(OLD_FILE_LIMIT),
        cancel,
    )?;
    let Some(change) = diff.bom().change.filter(|_| diff.decoded.is_none()) else {
        return Ok(None);
    };
    let target = toplevel.join(path);
    let working = crate::files::read(&target).map_err(|err| {
        GitError::new(
            format!("read {}", target.display()),
            GitErrorKind::Io,
            err.to_string(),
        )
    })?;
    crate::diff::encoding::restore_bom(change, &working)
        .map(Some)
        .ok_or_else(|| {
            GitError::new(
                format!("restore bom {}", path.display()),
                GitErrorKind::Stale,
                "the file changed while its byte order mark was restored; try again",
            )
        })
}

/// The working copy of `path` with the line endings its unstaged changes
/// changed put back, or `None` when there are none (or it is not text).
fn restored_endings(
    backend: &dyn GitBackend,
    toplevel: &Path,
    path: &Path,
    cancel: &CancelToken,
) -> Result<Option<Vec<u8>>, GitError> {
    let target = toplevel.join(path);
    let working = crate::files::read(&target).map_err(|err| {
        GitError::new(
            format!("read {}", target.display()),
            GitErrorKind::Io,
            err.to_string(),
        )
    })?;
    let diff = backend.diff(
        toplevel,
        &unstaged_target(path),
        Some(OLD_FILE_LIMIT),
        cancel,
    )?;
    if diff.content != DiffContent::Text || diff.decoded.is_some() {
        return Ok(None);
    }
    crate::diff::eol::restore_endings(&diff, &working).map_err(|_| {
        GitError::new(
            format!("restore line endings {}", path.display()),
            GitErrorKind::Stale,
            "the file changed while its line endings were restored; try again",
        )
    })
}

fn unstaged_target(path: &Path) -> DiffTarget {
    DiffTarget {
        kind: DiffKind::Unstaged,
        path: path.to_path_buf(),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    }
}

/// Files the line-endings scan stats to tell whether it must run again.
const ENDINGS_STAT_MAX_FILES: usize = 400;

/// A hash of what the line-endings scan reads: the modified files with their
/// size and modification time (the first [`ENDINGS_STAT_MAX_FILES`]).
/// On an SSH host only the paths count: this runs on the main thread, which
/// never waits on the network.
fn endings_inputs(toplevel: &Path, modified: &HashSet<PathBuf>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut paths: Vec<&PathBuf> = modified.iter().collect();
    paths.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    paths.len().hash(&mut hasher);
    let remote = crate::files::is_remote(toplevel);
    for path in paths.into_iter().take(ENDINGS_STAT_MAX_FILES) {
        path.hash(&mut hasher);
        if remote {
            continue;
        }
        // fs: local (SSH hosts skip the stamps above)
        if let Ok(meta) = fs::metadata(toplevel.join(path)) {
            meta.len().hash(&mut hasher);
            meta.modified().ok().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// After a status refresh: finds the modified files whose only unstaged
/// changes are line endings or the final newline. It reads each working file
/// itself and its index version from git's object store, never letting git
/// open the working files: git maps the files it diffs, and on Windows a
/// mapped file cannot be truncated or resized, so a program writing it
/// meanwhile fails ("a user-mapped section open").
fn submit_endings_scan(scheduler: &JobScheduler, state: &mut RepoState) {
    // A regular file's path, index blob and whether the index marks it
    // executable.
    let files: Vec<(PathBuf, String, bool)> = state
        .status
        .as_ref()
        .map(|s| {
            s.changes
                .iter()
                .filter(|c| has_unstaged_edit(c))
                .filter_map(|c| {
                    let exec = match c.index_mode.as_deref()? {
                        "100644" => false,
                        "100755" => true,
                        _ => return None,
                    };
                    Some((c.path.clone(), c.index_oid.clone()?, exec))
                })
                .collect()
        })
        .unwrap_or_default();
    let modified: HashSet<PathBuf> = files.iter().map(|(path, ..)| path.clone()).collect();
    if modified.is_empty() {
        state.endings_inputs = None;
        if !state.endings_only.is_empty() {
            state.endings_only.clear();
            state.rebuild_changes();
        }
        return;
    }
    let (Some(toplevel), key) = (state.toplevel.clone(), state.key.clone()) else {
        return;
    };
    let inputs = endings_inputs(&toplevel, &modified);
    if state.endings_inputs == Some(inputs) {
        return;
    }
    state.endings_inputs = Some(inputs);
    let mut files = files;
    files.sort();
    files.truncate(ENDINGS_SCAN_MAX_FILES);
    scheduler.submit(JobSpec::read(&key, ENDINGS_SCAN_JOB_LABEL, move |ctx| {
        let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
        // Read the working files first, each opened and closed at once
        // (together, in two round trips, on an SSH host).
        let full: Vec<PathBuf> = files.iter().map(|(path, ..)| toplevel.join(path)).collect();
        let io = |err: std::io::Error| GitError::file("line endings scan", &err);
        let metas = crate::files::metadata_many(&full).map_err(io)?;
        let (mut wanted, mut wanted_full) = (Vec::new(), Vec::new());
        for (((path, oid, exec), full), meta) in files.into_iter().zip(full).zip(metas) {
            let Ok(meta) = meta else {
                continue;
            };
            // Windows has no execute bit; a host and a Unix disk do.
            let tracks_exec = cfg!(unix) || crate::files::is_remote(&full);
            if meta.len > LARGE_DIFF_BYTES as u64 || (tracks_exec && meta.executable != exec) {
                continue;
            }
            wanted.push((path, oid));
            wanted_full.push(full);
        }
        let mut read = Vec::new();
        let bytes = crate::files::read_many(&wanted_full, LARGE_DIFF_BYTES as u64).map_err(io)?;
        for ((path, oid), bytes) in wanted.into_iter().zip(bytes) {
            if let Ok((bytes, false)) = bytes {
                read.push((path, oid, bytes));
            }
        }
        let oids: Vec<String> = read.iter().map(|(_, oid, _)| oid.clone()).collect();
        let blobs = backend.blobs(&toplevel, &oids, LARGE_DIFF_BYTES, cancel)?;
        let found = read
            .into_iter()
            .zip(blobs)
            .filter(|((_, _, new), old)| {
                old.as_deref()
                    .is_some_and(|old| crate::diff::eol::endings_only(old, new))
            })
            .map(|((path, ..), _)| path)
            .collect();
        Ok(JobOutput::EndingsOnly(found))
    }));
}

/// What the shelve and restore jobs refresh: the files and the stash list.
fn shelf_refresh() -> RefreshSet {
    RefreshSet::EMPTY
        .with(RefreshKind::Status)
        .with(RefreshKind::Stashes)
}

/// Checks out `target` from `branch`. `Bring` stashes every local change
/// first and re-applies it after switching; `Leave` shelves it on `branch`
/// (an automatic shelf) and switches. Either way a failed switch puts the
/// changes back.
fn checkout_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    target: &CheckoutTarget,
    changes: CheckoutChanges,
    branch: &str,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let op = RefOp::Checkout(target.clone());
    let message = match changes {
        CheckoutChanges::Keep => return backend.ref_op(toplevel, &op, cancel),
        CheckoutChanges::Bring => format!("gitbello: switching to {}", target.display_name()),
        CheckoutChanges::Leave => shelf_message(
            branch,
            &format!("Left when switching to {}", target.display_name()),
            true,
        ),
    };
    let stashed = backend.stash_push(toplevel, &message, cancel)?;
    // Putting the changes back must not be cut short by a cancel.
    let restore = CancelToken::new();
    if let Err(err) = backend.ref_op(toplevel, &op, cancel) {
        if let Some(oid) = &stashed {
            pop_stash(backend, toplevel, oid, &restore)?;
        }
        return Err(err);
    }
    match (&stashed, changes) {
        (Some(oid), CheckoutChanges::Bring) => pop_stash(backend, toplevel, oid, &restore),
        _ => Ok(()),
    }
}

/// Pops stash `oid`, restoring what was staged when that applies cleanly.
fn pop_stash(
    backend: &dyn GitBackend,
    toplevel: &Path,
    oid: &str,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    match backend.stash_pop(toplevel, oid, true, cancel) {
        Ok(()) => Ok(()),
        // `--index` refuses without touching anything when the staged
        // changes do not apply; the changes then come back unstaged.
        Err(err) if err.kind != GitErrorKind::Stale => {
            let clean = backend
                .status(toplevel, cancel)
                .is_ok_and(|status| status.changes.iter().all(|c| c.state == FileState::Ignored));
            if clean {
                backend.stash_pop(toplevel, oid, false, cancel)
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    }
}

/// The diff of `file` in shelf `oid`: a tracked file against the shelf's
/// base (its staged version when only that changed), an untracked one in
/// full.
fn shelf_file_target(oid: &str, file: &ShelfFile) -> DiffTarget {
    let commit = if file.untracked {
        CommitSide {
            oid: format!("{oid}^3"),
            parent: None,
        }
    } else {
        CommitSide {
            oid: if file.index_only {
                format!("{oid}^2")
            } else {
                oid.to_owned()
            },
            parent: Some(format!("{oid}^1")),
        }
    };
    DiffTarget {
        kind: DiffKind::Commit,
        path: file.path.clone(),
        original_path: file.original_path.clone(),
        commit: Some(commit),
        ignore_whitespace: false,
    }
}

/// The diff of `file` in `commit` (against its first parent).
fn commit_file_target(commit: &CommitDetails, file: &crate::repo::CommitFile) -> DiffTarget {
    DiffTarget {
        kind: DiffKind::Commit,
        path: file.path.clone(),
        original_path: file.original_path.clone(),
        commit: Some(CommitSide {
            oid: commit.oid.clone(),
            parent: commit.parents.first().cloned(),
        }),
        ignore_whitespace: false,
    }
}

/// `target` as a diff shows it: without whitespace changes when the
/// setting leaves them out of its kind, unless Show changes asked for them.
fn shown_target(config: &Config, state: &RepoState, mut target: DiffTarget) -> DiffTarget {
    target.ignore_whitespace = false;
    target.ignore_whitespace = config.diff_ignore_whitespace
        && target.kind.ignores_whitespace()
        && !state.whitespace_shown.contains(&target);
    target
}

/// Starts loading `state`'s selected diff in `slot` as `generation`. A file
/// committed as staged also loads its staged diff, to try picking its lines.
fn submit_diff(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot, generation: u64) {
    let key = state.key.clone();
    let toplevel = state.toplevel.clone();
    let as_staged = state.as_staged_in(slot);
    let counts = Arc::clone(&state.counts);
    let shown = state.diff_in(slot).map(|d| d.target.clone());
    let (inputs, view) = match (slot, shown) {
        (DiffSlot::Changes | DiffSlot::Stream(StreamHost::Changes, _), Some(target)) => {
            (diff_inputs(state, &target), state.view_spec(&target))
        }
        _ => (None, None),
    };
    let (Some(diff), Some(toplevel)) = (state.diff_mut(slot), toplevel) else {
        return;
    };
    diff.generation = generation;
    diff.loading = true;
    diff.quiet = false;
    diff.rerun = false;
    diff.rebuilding = false;
    diff.inputs = inputs;
    diff.view_spec = view.clone();
    let target = diff.target.clone();
    let limit = (!diff.full).then_some(LARGE_DIFF_BYTES);
    let image_limit = (!diff.full).then_some(MAX_IMAGE_BYTES);
    if let Some((job, _, _)) = diff.sides_job.take() {
        scheduler.cancel(job);
    }
    diff.early_sides = None;
    // A reload on an SSH host reads the sides only once the diff shows
    // they changed (`submit_image_reread`), not on every refresh.
    let remote = crate::files::is_remote(&toplevel);
    let reload_on_host = diff.shown.is_some() && remote;
    if image::reads_early(&target) && !reload_on_host {
        let (target, toplevel) = (target.clone(), toplevel.clone());
        let job = scheduler.submit(JobSpec::read(&key, IMAGE_SIDES_JOB_LABEL, move |ctx| {
            let sides = image::read_sides_early(
                ctx.backend(),
                &toplevel,
                &target,
                image_limit,
                ctx.cancel_token(),
            )?;
            Ok(JobOutput::ImageSides {
                slot,
                generation,
                early: true,
                sides: sides.map(Box::new),
            })
        }));
        diff.sides_job = Some((job, generation, true));
    }
    if target.kind == DiffKind::File {
        diff.job = Some(submit_plain_diff(
            scheduler, &key, toplevel, slot, target, limit, generation,
        ));
        return;
    }
    let job = &mut diff.job;
    *job = Some(
        scheduler.submit(JobSpec::read(&key, slot.label(), move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let mut diff = backend.diff(&toplevel, &target, limit, cancel)?;
            let syntax = diff_syntax(backend, &toplevel, &target, &diff, cancel);
            let view = match view {
                Some(spec) => commit_groups::load_view(backend, &toplevel, spec, &diff, cancel)?,
                None => None,
            };
            let view = view.map(|(shown, view)| {
                diff = shown;
                view
            });
            diff.counts = counts.counts(&target.path, &diff);
            let markdown = match &view {
                Some(view) => {
                    markdown::read_sides_over(&toplevel, &target, &diff, Some(view.old.bytes()))?
                }
                None => markdown::read_sides(backend, &toplevel, &target, &diff, cancel)?,
            };
            let staged = if as_staged {
                let staged = DiffTarget {
                    kind: if target.kind == DiffKind::Amend {
                        DiffKind::AmendStaged
                    } else {
                        DiffKind::Staged
                    },
                    ..target.clone()
                };
                Some(Box::new(backend.diff(&toplevel, &staged, limit, cancel)?))
            } else {
                None
            };
            let fingerprint = remote.then(|| {
                use std::hash::Hasher;
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                diff.fingerprint(&mut hasher);
                if let Some(staged) = &staged {
                    staged.fingerprint(&mut hasher);
                }
                crate::diff::hash_debug(&mut hasher, &(&markdown, &syntax, view.is_some()));
                hasher.finish()
            });
            Ok(JobOutput::Diff {
                generation,
                diff: Box::new(diff),
                staged,
                markdown,
                syntax,
                view,
                fingerprint,
            })
        })),
    );
}

/// Bytes of a file read to find its first line (for its shebang).
const FIRST_LINE_BYTES: usize = 256;

/// How a loaded diff is coloured: its language by name, else by the
/// shebang of the file's first line, with the hints its lines give.
fn diff_syntax(
    backend: &dyn GitBackend,
    toplevel: &Path,
    target: &DiffTarget,
    diff: &FileDiff,
    cancel: &CancelToken,
) -> Syntax {
    // An interdiff's lines are patch lines, each led by its own marker.
    if diff.content != DiffContent::Text || target.kind == DiffKind::Interdiff {
        return Syntax::plain();
    }
    let lines: Vec<String> = diff
        .lines(0, diff.line_count())
        .filter(|l| l.kind != LineKind::Hunk)
        .take(HINT_LINES)
        .map(|l| line_text(l.text))
        .collect();
    let language = detect::by_name(&target.path).or_else(|| {
        first_line(backend, toplevel, target, diff, cancel).and_then(|l| detect::by_shebang(&l))
    });
    Syntax::new(language, &lines)
}

/// The first line of the file a diff shows (its new side, or the old one
/// when it was deleted): from the diff when it holds line 1, else read from
/// the working tree or the blob.
fn first_line(
    backend: &dyn GitBackend,
    toplevel: &Path,
    target: &DiffTarget,
    diff: &FileDiff,
    cancel: &CancelToken,
) -> Option<String> {
    let lines = || diff.lines(0, diff.line_count());
    if let Some(line) = lines()
        .find(|l| l.new_line == Some(1))
        .or_else(|| lines().find(|l| l.old_line == Some(1)))
    {
        return Some(display_text(line.text));
    }
    let working = matches!(
        target.kind,
        DiffKind::Unstaged
            | DiffKind::Untracked
            | DiffKind::Head
            | DiffKind::Amend
            | DiffKind::Working
    );
    let head = if working {
        read_head(&toplevel.join(&target.path), FIRST_LINE_BYTES)
    } else {
        None
    };
    let head = head.or_else(|| {
        let blob = |oid: &Option<String>| {
            oid.as_deref()
                .filter(|o| !o.is_empty() && !o.bytes().all(|b| b == b'0'))
                .map(str::to_owned)
        };
        let oid = blob(&diff.header.new_oid).or_else(|| blob(&diff.header.old_oid))?;
        backend
            .blob_head(toplevel, &oid, FIRST_LINE_BYTES, cancel)
            .ok()
            .flatten()
    })?;
    let line = head.split(|&b| b == b'\n').next().unwrap_or_default();
    Some(display_text(line))
}

/// The first `bytes` bytes of the file at `path`.
fn read_head(path: &Path, bytes: usize) -> Option<Vec<u8>> {
    crate::files::read_limited(path, u64::try_from(bytes).ok()?)
        .ok()
        .map(|(head, _)| head)
}

/// How a conflicted file is coloured: by its name, else by its first line.
fn conflict_syntax(path: &Path, file: &ConflictFile) -> Syntax {
    let lines: Vec<String> = (0..file.line_count().min(HINT_LINES))
        .filter_map(|i| file.line(i))
        .map(line_text)
        .collect();
    Syntax::new(detect(path, lines.first().map(String::as_str)), &lines)
}

/// What a Changes diff reads, cheap to compare: HEAD, the file's status entry
/// (with its index blob) and the size and modification time of the files.
/// `None` for diffs that read more than that (amend).
#[derive(Debug, Clone, PartialEq, Eq)]
struct DiffInputs {
    head: Option<String>,
    change: Option<FileChange>,
    files: Vec<Option<(u64, Option<std::time::SystemTime>)>>,
}

/// `None` on an SSH host too: its stamps would wait on the network from the
/// main thread, so the diff is read again on each refresh.
fn diff_inputs(state: &RepoState, target: &DiffTarget) -> Option<DiffInputs> {
    if state
        .toplevel
        .as_deref()
        .is_some_and(crate::files::is_remote)
    {
        return None;
    }
    if matches!(
        target.kind,
        DiffKind::Amend | DiffKind::AmendStaged | DiffKind::Commit | DiffKind::Interdiff
    ) {
        return None;
    }
    let status = state.status.as_ref()?;
    let toplevel = state.toplevel.as_ref()?;
    let change = status
        .changes
        .iter()
        .find(|c| c.path == target.path)
        .cloned();
    let files = std::iter::once(&target.path)
        .chain(target.original_path.as_ref())
        .map(|path| {
            // fs: local (SSH hosts return above)
            fs::metadata(toplevel.join(path))
                .ok()
                .map(|m| (m.len(), m.modified().ok()))
        })
        .collect();
    Some(DiffInputs {
        head: status.oid.clone(),
        change,
        files,
    })
}

/// After a status refresh: loads the Changes diff again when what it reads
/// changed. A load that is still queued reads the new state anyway; one that
/// is running is followed by another, so a file that keeps changing still
/// shows each load as it lands rather than restarting forever.
fn reload_changes_diff(scheduler: &JobScheduler, state: &mut RepoState, generation: &mut u64) {
    reload_slot_diff(scheduler, state, DiffSlot::Changes, generation);
}

/// [`reload_changes_diff`] for the diff in `slot` (Compare's working-copy
/// side too).
fn reload_slot_diff(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    slot: DiffSlot,
    generation: &mut u64,
) {
    let Some(target) = state.diff_in(slot).map(|d| d.target.clone()) else {
        return;
    };
    let inputs = diff_inputs(state, &target);
    let Some(diff) = state.diff_mut(slot) else {
        return;
    };
    let failed = diff.error.is_some() && !diff.loading;
    if !failed && inputs.is_some() && diff.inputs == inputs {
        return;
    }
    if let Some(job) = diff.job.filter(|&j| scheduler.is_pending(j)) {
        // A queued load reads the new state; a view rebuild reads nothing.
        if scheduler.is_queued(job) && !diff.rebuilding {
            diff.inputs = inputs;
        } else {
            diff.rerun = true;
        }
        return;
    }
    *generation += 1;
    submit_poll_diff(scheduler, state, slot, *generation);
}

/// Loads a diff again for a poll ([`DiffState::quiet`]).
fn submit_poll_diff(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    slot: DiffSlot,
    generation: u64,
) {
    submit_diff(scheduler, state, slot, generation);
    if let Some(diff) = state.diff_mut(slot) {
        diff.quiet = true;
    }
}

/// What a [`LINE_STATES_JOB_LABEL`] job found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatesOutput {
    pub target: StatesTarget,
    pub old: Option<Arc<LineStates>>,
    pub new: Option<Arc<LineStates>>,
    /// A side was too large to read.
    pub skipped: bool,
    /// The old file the job read, by blob id: `None` when too large.
    pub old_file: Option<(String, Option<Arc<OldFile>>)>,
    /// The preview of a Markdown file's unsaved text; `None` leaves the one
    /// shown.
    pub markdown: Option<Arc<MarkdownDiff>>,
}

/// What a states job is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatesTarget {
    /// The diff in a slot, at a generation.
    Diff(DiffSlot, u64),
    /// The conflicted file, by content hash.
    Conflict(u64),
}

/// Where a states job reads a diff's side from.
enum StatesSource {
    None,
    /// Read already.
    Old(Arc<OldFile>),
    Blob(String),
    File(PathBuf),
    /// Past the size limit.
    TooLarge,
}

fn cancelled_states() -> GitError {
    GitError::new(LINE_STATES_JOB_LABEL, GitErrorKind::Cancelled, "")
}

/// The text of a side, `None` when it is past [`OLD_FILE_LIMIT`] (and for
/// a file that cannot be read: it is lexed alone).
fn read_side(
    backend: &dyn GitBackend,
    repo: &Path,
    source: &StatesSource,
    cancel: &CancelToken,
) -> Result<Option<Vec<u8>>, GitError> {
    let bytes = match source {
        StatesSource::Blob(oid) => backend.blob(repo, oid, OLD_FILE_LIMIT, cancel)?,
        StatesSource::File(path) => match crate::files::read_limited(path, OLD_FILE_LIMIT as u64) {
            Ok((bytes, false)) => Some(bytes),
            _ => None,
        },
        StatesSource::None | StatesSource::Old(_) | StatesSource::TooLarge => None,
    };
    // A UTF-16 side is shown decoded, as its diff is.
    Ok(bytes.map(crate::diff::encoding::text_for_diff))
}

/// A Markdown preview's pictures, as read.
#[derive(Debug, Clone)]
struct MarkdownImages {
    refs: Vec<ImageRef>,
    images: Arc<[Option<MarkdownImage>]>,
}

/// Every diff slot.
const DIFF_SLOTS: [DiffSlot; 3] = [DiffSlot::Changes, DiffSlot::Commit, DiffSlot::Compare];

/// Settles the image sides of the diff `diff` just loaded: none when the
/// image viewer does not show it, else the sides read while it loaded when
/// they are its sides. Otherwise [`submit_image_reread`] reads them from the
/// diff (or they are settled when the read still running lands).
fn settle_images(diff: &mut DiffState) {
    let generation = diff.generation;
    let Some(loaded) = diff.diff.as_ref() else {
        return;
    };
    if image::image_format(loaded, &diff.target.path).is_none()
        || diff.target.kind == DiffKind::Interdiff
    {
        diff.images = None;
        diff.images_for = Some(generation);
        return;
    }
    if let Some((read_for, Some(sides))) = &diff.early_sides {
        if *read_for != generation {
            return;
        }
        if image::sides_agree(sides, &diff.target, loaded) {
            diff.images = Some(sides.clone());
            diff.images_for = Some(generation);
        } else {
            diff.images = None;
        }
    }
}

/// Keeps the sides an [`IMAGE_SIDES_JOB_LABEL`] job read, when its diff
/// generation is still shown. Read before the diff, they show until it
/// lands, then are kept only when they are its sides.
fn apply_image_sides(
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let output = match kind {
        EventKind::Finished(Ok(JobOutput::ImageSides {
            slot,
            generation,
            sides,
            ..
        })) => Some((slot, generation, sides)),
        EventKind::Finished(_) | EventKind::Cancelled => None,
        EventKind::Started | EventKind::Progress(_) => return,
    };
    for slot in state.diff_slots() {
        let Some(diff) = state.diff_mut(slot) else {
            continue;
        };
        let Some((_, generation, early)) = diff.sides_job.filter(|(j, _, _)| *j == job) else {
            continue;
        };
        diff.sides_job = None;
        if generation != diff.generation {
            return;
        }
        // A failed read leaves no sides: the diff's own read follows.
        let sides = output
            .filter(|(s, g, _)| *s == slot && *g == generation)
            .and_then(|(_, _, sides)| sides.map(|s| *s));
        if early {
            diff.early_sides = Some((generation, sides.clone()));
            if diff.loading || diff.error.is_some() {
                if let Some(sides) = sides {
                    diff.images = Some(sides);
                }
            } else {
                settle_images(diff);
            }
        } else {
            diff.images = sides;
            diff.images_for = Some(generation);
        }
        out.push(RuntimeEvent::DiffChanged {
            repo: repo.to_path_buf(),
            slot,
        });
        return;
    }
}

/// Reads the image sides of `slot`'s loaded diff from the diff itself when
/// the ones read while it loaded were not its sides (or there were none).
fn submit_image_reread(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let key = state.key.clone();
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let Some(diff) = state.diff_mut(slot) else {
        return;
    };
    let generation = diff.generation;
    if diff.loading
        || diff.error.is_some()
        || diff.sides_job.is_some()
        || diff.images_for == Some(generation)
        || !diff.images_pending()
    {
        return;
    }
    let Some(loaded) = diff.diff.clone() else {
        return;
    };
    let target = diff.target.clone();
    let limit = (!diff.full).then_some(MAX_IMAGE_BYTES);
    let job = scheduler.submit(JobSpec::read(&key, IMAGE_SIDES_JOB_LABEL, move |ctx| {
        let sides = image::read_sides(
            ctx.backend(),
            &toplevel,
            &target,
            &loaded,
            limit,
            ctx.cancel_token(),
        )?;
        Ok(JobOutput::ImageSides {
            slot,
            generation,
            early: false,
            sides: sides.map(Box::new),
        })
    }));
    diff.sides_job = Some((job, generation, false));
}

/// Starts reading the pictures of the Markdown preview in `slot` when its
/// diff loaded a generation they were not read for.
fn submit_markdown_images(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let key = state.key.clone();
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let Some(diff) = state.diff_mut(slot) else {
        return;
    };
    let generation = diff.generation;
    if diff.loading || diff.images_job.is_some_and(|(_, g)| g == generation) {
        return;
    }
    let Some(refs) = diff
        .markdown
        .as_deref()
        .map(|m| m.images.clone())
        .filter(|r| !r.is_empty())
    else {
        return;
    };
    if let Some((job, _)) = diff.images_job.take() {
        scheduler.cancel(job);
    }
    let target = diff.target.clone();
    let job = scheduler.submit(JobSpec::read(&key, MARKDOWN_IMAGES_JOB_LABEL, move |ctx| {
        let images =
            markdown::read_images(ctx.backend(), &toplevel, &target, &refs, ctx.cancel_token())?;
        Ok(JobOutput::MarkdownImages {
            slot,
            generation,
            refs,
            images: images.into(),
        })
    }));
    diff.images_job = Some((job, generation));
}

/// Starts reading the pictures of the preview in `slot` when typing changed
/// which it shows.
fn submit_typed_pictures(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let typed = state.drafts.view(slot).is_some();
    let wanted = |diff: &mut DiffState| !diff.markdown_images_ready();
    if typed && state.diff_mut(slot).is_some_and(wanted) {
        submit_markdown_images(scheduler, state, slot);
    }
}

/// Keeps the pictures a [`MARKDOWN_IMAGES_JOB_LABEL`] job read, when its
/// diff is still shown.
fn apply_markdown_images(
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let output = match kind {
        EventKind::Finished(Ok(JobOutput::MarkdownImages {
            slot,
            generation,
            refs,
            images,
        })) => Some((slot, generation, refs, images)),
        EventKind::Finished(_) | EventKind::Cancelled => None,
        EventKind::Started | EventKind::Progress(_) => return,
    };
    for slot in state.diff_slots() {
        let Some(diff) = state.diff_mut(slot) else {
            continue;
        };
        if !diff.images_job.is_some_and(|(j, _)| j == job) {
            continue;
        }
        diff.images_job = None;
        if let Some((_, _, refs, images)) =
            output.filter(|(s, g, _, _)| *s == slot && *g == diff.generation)
        {
            diff.markdown_images = Some(MarkdownImages { refs, images });
            out.push(RuntimeEvent::DiffChanged {
                repo: repo.to_path_buf(),
                slot,
            });
        }
        return;
    }
}

/// Starts finding the line states of the diff in `slot` when it loaded a
/// generation they were not found for. The old file, when not read yet,
/// is read here (and kept for the gaps).
fn submit_diff_states(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let key = state.key.clone();
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let Some(diff) = state.diff_mut(slot) else {
        return;
    };
    let generation = diff.generation;
    let wanted = diff.states_status == StatesStatus::Loading && !diff.loading;
    if !wanted || diff.states_job.is_some_and(|(_, g)| g == generation) {
        return;
    }
    let Some(file) = diff.diff.as_ref() else {
        return;
    };
    if let Some((job, _)) = diff.states_job.take() {
        scheduler.cancel(job);
    }
    let old = match diff.old_oid() {
        None => StatesSource::None,
        Some(oid) if diff.old_failed.as_deref() == Some(oid) => StatesSource::TooLarge,
        Some(oid) => match &diff.old {
            Some(old) if old.oid() == oid => StatesSource::Old(Arc::clone(old)),
            _ => StatesSource::Blob(oid.to_owned()),
        },
    };
    let new = if file.header.deleted_file {
        StatesSource::None
    } else if is_working_kind(diff.target.kind) {
        StatesSource::File(toplevel.join(&diff.target.path))
    } else {
        file.header
            .new_oid
            .as_deref()
            .filter(|o| !o.is_empty() && !o.bytes().all(|b| b == b'0'))
            .map_or(StatesSource::None, |oid| StatesSource::Blob(oid.to_owned()))
    };
    let read_old = matches!(old, StatesSource::Blob(_)) && diff.old_job.is_none();
    diff.states_read_old = read_old;
    let syntax = diff.syntax;
    let job = scheduler.submit(JobSpec::read(&key, LINE_STATES_JOB_LABEL, move |ctx| {
        let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
        let stop = || cancel.is_cancelled();
        let mut skipped = matches!(old, StatesSource::TooLarge);
        let mut old_file = None;
        let old_text = match &old {
            StatesSource::Old(file) => Some(Arc::clone(file)),
            StatesSource::Blob(oid) => {
                let file = read_side(backend, ctx.repo(), &old, cancel)?
                    .map(|text| Arc::new(OldFile::new(oid.clone(), text)));
                skipped |= file.is_none();
                if read_old {
                    old_file = Some((oid.clone(), file.clone()));
                }
                file
            }
            _ => None,
        };
        let old_states = match old_text {
            Some(file) => {
                let lines = (1..=file.line_count()).map(|n| file.line(n).unwrap_or_default());
                Some(Arc::new(
                    LineStates::compute(&syntax, lines, stop).ok_or_else(cancelled_states)?,
                ))
            }
            None => None,
        };
        let new_text = read_side(backend, ctx.repo(), &new, cancel)?;
        skipped |= new_text.is_none() && matches!(new, StatesSource::Blob(_));
        let new_states = match new_text {
            Some(text) => Some(Arc::new(
                LineStates::of_text(&syntax, &text, stop).ok_or_else(cancelled_states)?,
            )),
            None => None,
        };
        Ok(JobOutput::LineStates(Box::new(StatesOutput {
            target: StatesTarget::Diff(slot, generation),
            old: old_states,
            new: new_states,
            skipped,
            old_file,
            markdown: None,
        })))
    }));
    diff.states_job = Some((job, generation));
}

/// Diff kinds whose new side is the file in the working tree.
fn is_working_kind(kind: DiffKind) -> bool {
    matches!(
        kind,
        DiffKind::Unstaged
            | DiffKind::Untracked
            | DiffKind::Head
            | DiffKind::Amend
            | DiffKind::Working
    )
}

/// Starts finding the line states of the conflicted file `slot` shows
/// when its content has none yet.
fn submit_conflict_states(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let key = state.key.clone();
    let Some(conflict) = state.conflict_in_mut(slot) else {
        return;
    };
    let Some(hash) = conflict.content else {
        return;
    };
    let current = conflict.states.as_ref().is_some_and(|(h, _)| *h == hash);
    let running = conflict.states_job.is_some_and(|(_, h)| h == hash);
    if conflict.syntax.language.is_none() || current || running {
        return;
    }
    let Some(file) = conflict.file.clone() else {
        return;
    };
    if let Some((job, _)) = conflict.states_job.take() {
        scheduler.cancel(job);
    }
    let syntax = conflict.syntax;
    let job = scheduler.submit(JobSpec::read(&key, LINE_STATES_JOB_LABEL, move |ctx| {
        let cancel = ctx.cancel_token();
        let states = file
            .line_states(&syntax, || cancel.is_cancelled())
            .ok_or_else(cancelled_states)?;
        Ok(JobOutput::LineStates(Box::new(StatesOutput {
            target: StatesTarget::Conflict(hash),
            old: None,
            new: Some(Arc::new(states)),
            skipped: false,
            old_file: None,
            markdown: None,
        })))
    }));
    conflict.states_job = Some((job, hash));
}

/// Stores the line states a job found, and the old file it read, when
/// they still belong to what is shown.
fn apply_line_states(
    state: &mut RepoState,
    job: JobId,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let output = match kind {
        EventKind::Finished(Ok(JobOutput::LineStates(output))) => Some(*output),
        EventKind::Finished(_) | EventKind::Cancelled => None,
        EventKind::Started | EventKind::Progress(_) => return,
    };
    let mut changed = None;
    for slot in state.diff_slots() {
        let Some(diff) = state.diff_mut(slot) else {
            continue;
        };
        let Some((_, generation)) = diff.states_job.filter(|(j, _)| *j == job) else {
            continue;
        };
        diff.states_job = None;
        let read_old = std::mem::take(&mut diff.states_read_old);
        changed = Some(slot);
        let Some(output) = output.as_ref() else {
            if diff.states_status == StatesStatus::Loading && generation == diff.generation {
                diff.states_status = StatesStatus::Skipped;
            }
            break;
        };
        if let Some((oid, file)) = output.old_file.as_ref().filter(|_| read_old) {
            if diff.old.is_none() && diff.old_oid() == Some(oid.as_str()) {
                match file {
                    Some(file) => diff.old = Some(Arc::clone(file)),
                    None => {
                        diff.old_failed = Some(oid.clone());
                        diff.expansion = Expansion::default();
                    }
                }
                diff.relayout();
            }
        }
        if output.target == StatesTarget::Diff(slot, diff.generation) {
            let new = output.new.clone().filter(|new| fits_new_side(diff, new));
            diff.states = DiffStates {
                old: output.old.clone(),
                new,
            };
            diff.states_status = if output.skipped {
                StatesStatus::Skipped
            } else {
                StatesStatus::Ready
            };
            if let Some(markdown) = &output.markdown {
                diff.markdown = Some(Arc::clone(markdown));
                diff.relayout_preview();
            }
        }
        break;
    }
    if changed.is_none() {
        for slot in state.conflict_slots() {
            let Some(conflict) = state.conflict_in_mut(slot) else {
                continue;
            };
            if conflict.states_job.is_some_and(|(j, _)| j == job) {
                conflict.states_job = None;
                if let Some(output) = &output {
                    if let (StatesTarget::Conflict(hash), Some(new)) = (output.target, &output.new)
                    {
                        conflict.states = Some((hash, Arc::clone(new)));
                    }
                }
                changed = Some(slot);
                break;
            }
        }
    }
    if let Some(slot) = changed {
        out.push(RuntimeEvent::DiffChanged {
            repo: repo.to_path_buf(),
            slot,
        });
    }
}

/// The new side read for the states has every line the diff shows of it
/// (a filter or a later edit can make the file on disk another text).
fn fits_new_side(diff: &DiffState, new: &LineStates) -> bool {
    let last = diff
        .diff
        .as_ref()
        .and_then(|d| d.hunks.last())
        .map_or(0, |h| {
            h.new_start.saturating_add(h.new_count).saturating_sub(1)
        });
    usize::try_from(last).is_ok_and(|last| last <= new.line_count())
}

/// Reads the old side of the diff in `slot` when its open gaps need it.
/// Returns whether a read started.
fn submit_old_file(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) -> bool {
    let key = state.key.clone();
    let for_find = state.find_wants_old_file(slot);
    let Some(diff) = state.diff_mut(slot) else {
        return false;
    };
    let oid = match diff.old_oid() {
        Some(oid) if diff.needs_old_file(for_find) => oid.to_owned(),
        _ => return false,
    };
    diff.old_job = Some(
        scheduler.submit(JobSpec::read(&key, OLD_FILE_JOB_LABEL, move |ctx| {
            let text = ctx
                .backend()
                .blob(ctx.repo(), &oid, OLD_FILE_LIMIT, ctx.cancel_token())?
                .map(crate::diff::encoding::text_for_diff);
            Ok(JobOutput::OldFile { oid, text })
        })),
    );
    true
}

/// Stores a read old file in the diff that asked for it (by `job`). When
/// the read failed or the file was too large, its gaps close again.
fn apply_old_file(
    state: &mut RepoState,
    job: JobId,
    result: Option<JobOutput>,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let (old, failed) = match result {
        Some(JobOutput::OldFile {
            oid,
            text: Some(text),
        }) => (Some(Arc::new(OldFile::new(oid, text))), None),
        Some(JobOutput::OldFile { oid, text: None }) => (None, Some(oid)),
        _ => (None, None),
    };
    for slot in state.diff_slots() {
        let Some(diff) = state.diff_mut(slot).filter(|d| d.old_job == Some(job)) else {
            continue;
        };
        diff.old_job = None;
        match &old {
            Some(old) if diff.old_oid() == Some(old.oid()) => diff.old = Some(Arc::clone(old)),
            _ => {
                diff.expansion = Expansion::default();
                diff.old_failed = failed.clone().or_else(|| diff.old_oid().map(str::to_owned));
            }
        }
        diff.relayout();
        out.push(RuntimeEvent::DiffChanged {
            repo: repo.to_path_buf(),
            slot,
        });
    }
}

/// Whether `slot` holds a Changes diff: the Changes slot or a Changes card.
fn changes_slot(slot: DiffSlot) -> bool {
    matches!(
        slot,
        DiffSlot::Changes | DiffSlot::Stream(StreamHost::Changes, _)
    )
}

/// Recomputes [`RepoState::diff_picks`] after the diff or the selection changed.
fn refresh_diff_picks(state: &mut RepoState) {
    state.diff_picks = if !state.can_pick_lines() {
        Vec::new()
    } else if let Some(states) = commit_groups::view_line_states(state, DiffSlot::Changes) {
        states
    } else {
        match &state.diff {
            Some(DiffState {
                target,
                diff: Some(diff),
                ..
            }) => state.selection.line_states(&target.path, diff),
            _ => Vec::new(),
        }
    };
}

/// Takes the `keys` lines of `target`'s file (a diff against HEAD) out of
/// the working tree: the rest of its changes stay.
fn discard_keys(
    backend: &dyn GitBackend,
    toplevel: &Path,
    target: &DiffTarget,
    keys: &[changes::LineKey],
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let diff = backend.diff(toplevel, target, None, cancel)?;
    let git_path = target.path.to_string_lossy().replace('\\', "/");
    let stale = || {
        GitError::new(
            format!("discard {}", target.path.display()),
            GitErrorKind::Stale,
            format!(
                "{} changed since its lines were shown; check them and discard again",
                target.path.display()
            ),
        )
    };
    let (_, remove) = changes::shelf_patches(&diff, &git_path, keys).ok_or_else(stale)?;
    let guard = PatchGuard {
        path: target.path.clone(),
        index_oid: None,
        worktree_oid: diff
            .header
            .new_oid
            .clone()
            .filter(|o| !o.is_empty() && !o.chars().all(|c| c == '0')),
    };
    backend.apply_patch(toplevel, &remove, PatchMode::Discard, &guard, cancel)
}

/// The commit job's error when picked lines no longer match their file.
fn picks_stale(path: &Path) -> GitError {
    GitError::new(
        format!("commit {}", path.display()),
        GitErrorKind::Stale,
        format!(
            "{} changed since its lines were picked; check them and commit again",
            path.display()
        ),
    )
}

/// Stores a finished diff load if it is still the current one.
/// Returns false when nothing changed: a reload on an SSH host that found
/// the diff shown (see [`DiffState::same_as_shown`]).
fn apply_diff(
    state: &mut RepoState,
    slot: DiffSlot,
    kind: EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) -> bool {
    let kind = match kind {
        EventKind::Finished(Ok(JobOutput::PlainDiff { generation, file })) => {
            return apply_plain_diff(state, slot, generation, *file, repo, out)
        }
        kind => kind,
    };
    let mut resolve: Option<Box<FileDiff>> = None;
    let remote = state
        .toplevel
        .as_deref()
        .is_some_and(crate::files::is_remote);
    let typed = state.shows_unsaved(slot);
    let Some(current) = state.diff_mut(slot) else {
        return true;
    };
    match kind {
        // An SSH host's diff loads again on each refresh (its file stamps
        // would wait on the network): one that found what is shown keeps
        // the shown generation, so its pictures, sides and line states stay
        // and nothing draws again.
        EventKind::Finished(Ok(JobOutput::Diff {
            generation,
            fingerprint,
            ref view,
            ..
        })) if remote
            && generation == current.generation
            && current.same_as_shown(fingerprint, view.is_some()) =>
        {
            current.loading = false;
            current.generation = current.shown.unwrap_or(generation);
            return false;
        }
        EventKind::Finished(Ok(JobOutput::Diff {
            generation,
            diff,
            staged,
            markdown,
            syntax,
            view,
            fingerprint,
        })) if generation == current.generation => {
            current.loading = false;
            // A view's old side is its own text, never a blob to read.
            if let Some(view) = &view {
                current.old = Some(Arc::clone(&view.old));
            }
            current.view_live = view.is_some();
            current.view = view;
            let colour = syntax.language.is_some()
                && diff.content == DiffContent::Text
                && diff.line_count() > 0;
            if !colour || current.syntax != syntax {
                current.states = DiffStates::default();
            }
            current.states_status = if colour {
                StatesStatus::Loading
            } else {
                StatesStatus::None
            };
            current.diff = Some(*diff);
            current.shown = Some(generation);
            current.shown_fingerprint = fingerprint;
            settle_images(current);
            // Of the file on disk: the unsaved text's comes with its states.
            if !typed || current.markdown.is_none() {
                current.markdown = markdown;
            }
            current.syntax = syntax;
            current.error = None;
            current.relayout();
            resolve = staged;
        }
        EventKind::Finished(Err(error))
            if error.kind != GitErrorKind::Cancelled && current.loading =>
        {
            current.loading = false;
            current.error = Some(error);
        }
        _ => return true,
    }
    if let (
        Some(staged),
        Some(DiffState {
            target,
            diff: Some(diff),
            ..
        }),
    ) = (
        resolve,
        match slot {
            DiffSlot::Stream(host, file) => state.streams.file(host, file),
            _ => state.diff.as_ref(),
        },
    ) {
        state
            .selection
            .resolve_as_staged(&target.path, diff, &staged);
    }
    out.push(RuntimeEvent::DiffChanged {
        repo: repo.to_path_buf(),
        slot,
    });
    true
}

fn scan_progress(folders: usize, found: usize) -> Progress {
    Progress {
        phase: "Scanning".to_owned(),
        percent: None,
        current: u64::try_from(folders).ok(),
        total: None,
        remote: false,
        text: format!("{folders} folders, {found} repositories"),
    }
}

/// Absolute, symlink-resolved path without Windows' `\\?\` prefix (git and
/// users expect `C:\...` and `\\server\share\...`). A folder opened through
/// a mapped network drive keeps its drive letter rather than the share it
/// resolves to. Falls back to the input when it does not exist.
pub fn normalize(path: &Path) -> PathBuf {
    // fs: local (an ssh:// URL fails here and stays as it is)
    let Ok(canonical) = fs::canonicalize(path) else {
        return path.to_path_buf();
    };
    #[cfg(windows)]
    {
        let text = canonical.to_string_lossy();
        if text.starts_with(r"\\?\UNC\") && crate::library::has_drive_letter(path) {
            if let Ok(absolute) = std::path::absolute(path) {
                return absolute;
            }
        }
        if let Some(plain) = crate::library::without_verbatim(&text) {
            return PathBuf::from(plain);
        }
    }
    canonical
}

#[cfg(test)]
mod prompt_label_tests {
    use super::PROMPTING_LABELS;

    /// Each label that may ask is one a job really uses: a label renamed or
    /// moved to a new constant would otherwise stop its job asking unseen.
    #[test]
    fn every_prompting_label_is_a_job_label() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut texts = Vec::new();
        let mut dirs = vec![src];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    texts.push(std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        for label in PROMPTING_LABELS {
            let quoted = format!("\"{label}\"");
            // Defined as a job label constant, or as an operation's label.
            let defined = texts.iter().flat_map(|t| t.lines()).any(|line| {
                line.contains(&quoted)
                    && (line.contains("_JOB_LABEL: &str =")
                        || line.trim_start().starts_with("Self::"))
            });
            assert!(defined, "{label:?} is no job label");
            // And used by a job beyond its definition and this table.
            let name = texts.iter().flat_map(|t| t.lines()).find_map(|line| {
                let (name, _) = line.split_once(&format!(": &str = {quoted}"))?;
                name.split_whitespace().last().map(str::to_owned)
            });
            if let Some(name) = name {
                let uses = texts
                    .iter()
                    .flat_map(|t| t.lines())
                    .filter(|l| l.contains(&name) && !l.contains(": &str ="))
                    .count();
                assert!(uses >= 2, "{name} is in the table but no job uses it");
            }
        }
    }
}

#[cfg(test)]
mod refresh_order_tests {
    use super::*;

    fn landed(key: &Path, job: JobId, kind: RefreshKind, output: JobOutput) -> Event {
        Event {
            job,
            repo: key.to_path_buf(),
            label: kind.label().to_owned(),
            kind: EventKind::Finished(Ok(output)),
            wrote: false,
        }
    }

    fn status(paths: &[&str]) -> JobOutput {
        JobOutput::Status(RepoStatus {
            changes: paths
                .iter()
                .map(|path| FileChange {
                    path: PathBuf::from(path),
                    original_path: None,
                    state: FileState::Untracked,
                    score: None,
                    submodule: false,
                    index_mode: None,
                    index_oid: None,
                })
                .collect(),
            ..RepoStatus::default()
        })
    }

    fn listed(rt: &Runtime, key: &Path) -> Vec<PathBuf> {
        let status = rt.repo(key).and_then(RepoState::status).expect("a status");
        status.changes.iter().map(|c| c.path.clone()).collect()
    }

    /// Two status reads run side by side when one is asked for while
    /// another runs; the older one, landing last, must not bring back a
    /// file reverted since it read.
    #[test]
    fn a_refresh_that_lands_after_a_newer_one_is_dropped() {
        let mut rt = Runtime::new(Config::default(), None).expect("git");
        let key = PathBuf::from("refresh-order");
        rt.repos.insert(key.clone(), RepoState::new(key.clone()));
        let mut out = Vec::new();
        let kind = RefreshKind::Status;

        rt.apply(landed(&key, 5, kind, status(&["a.txt"])), &mut out);
        out.clear();
        rt.apply(landed(&key, 4, kind, status(&["a.txt", "b.txt"])), &mut out);
        assert_eq!(listed(&rt, &key), [Path::new("a.txt")]);
        assert!(out.is_empty(), "no event for it: {out:?}");
        let failed = GitError::new("git status", GitErrorKind::Other, "");
        rt.apply(
            Event {
                kind: EventKind::Finished(Err(failed.clone())),
                ..landed(&key, 3, kind, JobOutput::Done)
            },
            &mut out,
        );
        assert!(out.is_empty(), "nor for one that failed: {out:?}");

        // A newer one that failed read nothing: the older one still counts.
        rt.apply(
            Event {
                kind: EventKind::Finished(Err(failed)),
                ..landed(&key, 7, kind, JobOutput::Done)
            },
            &mut out,
        );
        rt.apply(landed(&key, 6, kind, status(&["c.txt"])), &mut out);
        assert_eq!(listed(&rt, &key), [Path::new("c.txt")]);

        // Each kind has its own order.
        let refs = JobOutput::Refs(Vec::new(), Vec::new());
        rt.apply(landed(&key, 2, RefreshKind::Refs, refs), &mut out);
        assert!(rt.repo(&key).is_some_and(|s| s.refs().is_some()));
    }

    /// An open worktree's badge comes from its own status and operation, in
    /// every sibling, with no read of its own.
    #[test]
    fn an_open_worktree_gives_its_siblings_its_badge() {
        let mut rt = Runtime::new(Config::default(), None).expect("git");
        let (main, linked) = (PathBuf::from("badges-main"), PathBuf::from("badges-linked"));
        for key in [&main, &linked] {
            let mut state = RepoState::new(key.clone());
            state.toplevel = Some(key.clone());
            state.paths = Some(crate::repo::RepoPaths {
                git_dir: PathBuf::from("badges-git"),
                common_dir: PathBuf::from("badges-git"),
                bare: false,
            });
            state.worktrees = Some(
                [&main, &linked]
                    .map(|path| Worktree {
                        path: path.clone(),
                        head: None,
                        branch: None,
                        bare: false,
                        detached: false,
                        locked: None,
                        prunable: None,
                        is_main: path == &main,
                    })
                    .into(),
            );
            rt.repos.insert(key.clone(), state);
        }
        let badge = |rt: &Runtime| {
            let badge = rt.repo(&main).and_then(|s| s.worktree_badge(&linked));
            badge.map(|b| (b.changed, b.operation.is_some()))
        };
        let told = |out: &[RuntimeEvent]| {
            let badges = |e: &&RuntimeEvent| matches!(e, RuntimeEvent::Updated { repo, kind: RefreshKind::WorktreeBadges } if *repo == main);
            out.iter().filter(badges).count()
        };
        let mut out = Vec::new();
        let edited = status(&["a.txt"]);
        rt.apply(landed(&linked, 1, RefreshKind::Status, edited), &mut out);
        assert_eq!(badge(&rt), Some((1, false)), "from its own status");
        assert_eq!(told(&out), 1);

        // The operation lands after the status.
        let merging = OperationDetails {
            kind: crate::repo::Operation::Merge,
            head_name: None,
            other_name: None,
            other_oid: None,
            message: String::new(),
            step: None,
        };
        let merging = JobOutput::Operation(Some(merging));
        rt.apply(
            landed(&linked, 2, RefreshKind::Operation, merging),
            &mut out,
        );
        assert_eq!(badge(&rt), Some((1, true)), "and from its operation");
        assert_eq!(told(&out), 2);

        // Nothing new: nobody is told.
        let same = status(&["a.txt"]);
        rt.apply(landed(&linked, 3, RefreshKind::Status, same), &mut out);
        assert_eq!(told(&out), 2);
    }
}
