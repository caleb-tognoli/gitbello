use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gitbello_core::apply_patch::ApplyHow;
use gitbello_core::backend::CommitOptions;
use gitbello_core::blame::{BlameFollow, BlameMinimap, BlameOptions};
use gitbello_core::changes::{change_code, commit_message, ChangeFilter, PickState};
use gitbello_core::compare::{CompareMode, CompareRequest, CompareSide, OnlyOn};
use gitbello_core::diff::find::FindQuery;
use gitbello_core::diff::image::{ImageSides, SideImage};
use gitbello_core::diff::minimap::{
    self, ConflictMinimap, DiffMinimap, MinimapPalette, MinimapSource, MinimapStyle, Rgba, StripMap,
};
use gitbello_core::diff::version::VersionSide;
use gitbello_core::diff::{Expand, PatchMode};
use gitbello_core::draft::{Caret, Draft, EditKind};
use gitbello_core::file_tree::{TreeBlock, TreeList, TreeRow};
use gitbello_core::files_view::tabs::TabId;
use gitbello_core::files_view::version::Version;
use gitbello_core::folded::{self, FoldGroup, FoldList, FoldedRows};
use gitbello_core::graph::{to_hex, HistoryFilter, HistoryQuery, LoadState};
use gitbello_core::history_edit::{self, Arrange, ArrangePlace, RewriteAction, RewriteBlock};
use gitbello_core::identity::IdentitySource;
use gitbello_core::ignore::{self, Untrack};
use gitbello_core::jobs::{JobId, RefreshSet};
use gitbello_core::merge::{BlockChoice, FileChoice, MergeMode, UndoMode};
use gitbello_core::ops::{
    CheckoutChanges, CheckoutTarget, NewWorktree, PullMode, RefOp, WorktreeOp, WorktreeStart,
};
use gitbello_core::patch::{ComparePatch, PatchSource};
use gitbello_core::reset::ResetMode;
use gitbello_core::runtime::ReplaceScope;
use gitbello_core::runtime::{
    BranchDelete, CardRows, ChangeStop, CleanupPick, DiffSlot, DiffState, DraftOp, DraftStatus,
    FileHistoryRequest, FileSelection, FindSlot, LandSpec, PageOf, RepoState, Runtime, StreamEntry,
    StreamFrom, StreamHost, WorktreeRemoval,
};
use gitbello_core::search::{PathFilter, ResultsText, SearchQuery};
use gitbello_core::sidebar::{local_branch_tree, remote_branch_tree};
use gitbello_core::worktree_setup::WorktreeSetup;
use gitbello_core::worktrees::worktree_path;
use godot::prelude::*;

use crate::convert::{self, cleanup_row_dict, error_dict, gstr, path_str, to_i64, LinePart};
use crate::runtime_cell;

/// One open repository or worktree tab (ARCHITECTURE §3.5). Created by
/// `Core.open_session(path)`; the `Core` autoload delivers its signals.
///
/// Queries return small data; the graph is read in slices.
#[derive(GodotClass)]
#[class(base = Node)]
pub struct RepoSession {
    base: Base<Node>,
    key: PathBuf,
    reported_rows: usize,
    graph_done: bool,
    /// Commit groups' restore flag and Delete group's undo (`commit_groups.rs`).
    pub(crate) groups: crate::commit_groups::SessionGroups,
}

#[godot_api]
impl INode for RepoSession {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            key: PathBuf::new(),
            reported_rows: 0,
            graph_done: false,
            groups: Default::default(),
        }
    }
}

#[godot_api]
impl RepoSession {
    /// The repository resolved and its first refresh is under way.
    #[signal]
    fn opened();
    /// Opening failed; `error` as in `Core.git_error`.
    #[signal]
    fn open_failed(error: VarDictionary);
    #[signal]
    fn status_changed();
    #[signal]
    fn refs_changed();
    #[signal]
    fn worktrees_changed();
    #[signal]
    fn stashes_changed();
    #[signal]
    fn operation_changed();
    /// Changed-file count, ahead/behind or operation may have changed.
    #[signal]
    fn badge_changed();
    /// A fetch, pull or push found the remote unreachable, or reached it
    /// again (`unreachable_host`).
    #[signal]
    fn reach_changed();
    /// A remote was fetched, here, in another worktree or outside gitbello
    /// (`seconds_since_fetch`).
    #[signal]
    fn fetch_times_changed();
    /// A new graph load replaced the previous one; row data must be refetched.
    #[signal]
    fn graph_reset();
    /// Rows `start..start + count` were appended to the graph.
    #[signal]
    fn graph_changed(start: i64, count: i64);
    /// Graph loading ended; `error` is empty on success.
    #[signal]
    fn graph_loaded(row_count: i64, error: GString);
    /// A reload behind the shown rows started or ended (`graph_reloading`).
    #[signal]
    fn graph_reloading_changed();
    /// Refreshes started or ended (`status_refreshing`).
    #[signal]
    fn refreshing_changed();
    /// A job other than a refresh or diff load started (fetch, push, ...).
    #[signal]
    fn job_started(job: i64, label: GString);
    #[signal]
    fn job_progress(job: i64, label: GString, percent: i64, text: GString);
    #[signal]
    fn job_finished(job: i64, label: GString, ok: bool, error: VarDictionary);
    /// A job was cancelled before it finished (no `job_finished` follows).
    #[signal]
    fn job_cancelled(job: i64, label: GString);
    /// The selected diff loaded, reloaded or failed (see `diff_info`).
    #[signal]
    fn diff_changed();
    /// The commit selection changed: picks, or reseeding after a status.
    #[signal]
    fn selection_changed();
    /// HEAD's message, split into summary and body (`load_head_message`).
    #[signal]
    fn head_message_loaded(summary: GString, body: GString);
    /// The commit requested with `load_commit` arrived (`commit_info`).
    #[signal]
    fn commit_loaded();
    /// Folded files groups changed: Changes, the commit's files and Compare
    /// have new rows (docs/FOLDED_FILES.md).
    #[signal]
    fn folded_changed();
    /// `list` (`changes`, `commit`, `compare` or `shelf`) switched between a
    /// folder tree and a flat list (`AppCore.set_list_tree`): its rows changed.
    #[signal]
    fn file_tree_changed(list: GString);
    /// The lines of `list`'s files (`changes` or `shelf`) were counted
    /// (`load_page_counts`): `files_page` and its rows have them.
    #[signal]
    fn page_counted(list: GString);
    /// The commit file diff loaded or failed (`commit_diff_info`).
    #[signal]
    fn commit_diff_changed();
    /// All files mode of `host` (`commit`, `compare`, `shelf`, `changes`): card
    /// `file`'s diff loaded, changed, failed or was dropped; -1 when the
    /// rows changed (the mode switched, the list changed, a group opened or
    /// closed, cards collapsed or opened).
    #[signal]
    fn stream_changed(host: GString, file: i64);
    /// `host`'s All files Find count progressed, finished or restarted
    /// (`stream_find_info`).
    #[signal]
    fn stream_find_changed(host: GString);
    /// The comparison loaded or failed (`compare_info`).
    #[signal]
    fn compare_changed();
    /// The compare file diff loaded or failed (`compare_diff_info`).
    #[signal]
    fn compare_diff_changed();
    /// The file history has more rows, ended, failed or was reloaded, its
    /// Uncommitted changes row came or went, or the selected version's
    /// commit arrived (`file_history_info`, `file_version_details`).
    #[signal]
    fn file_history_changed();
    /// The blame has its text or more lines, ended, failed or ran again,
    /// or its focused commit changed or arrived (`blame_info`,
    /// `blame_details`).
    #[signal]
    fn blame_changed();
    /// The version `blame_before` looked for: its commit, or "" when the
    /// file's history has none.
    #[signal]
    fn blame_version_found(oid: GString);
    /// The line history `open_line_history` asked for in `view` started, was
    /// read (again), failed or was cancelled (`line_history_info`).
    #[signal]
    fn line_history_changed(view: GString);
    /// The name `find_definitions` looks up for `view` started, was found,
    /// failed, or another lookup or definition shows (`definitions_info`).
    #[signal]
    fn definitions_changed(view: GString);
    /// The search has more lines, ended, failed or ran again, or its
    /// selection or folded files changed (`repo_search_info`, `repo_search_rows`).
    #[signal]
    fn repo_search_changed();
    /// The files with unsaved edits, or whether one changed on disk under
    /// them, changed (`unsaved_files`).
    #[signal]
    fn unsaved_files_changed();
    /// A save (`undone`: Edit → Undo of one) wrote `written` files and left
    /// these as they are on disk: `[{path, error}]`, `error` empty for a file
    /// that changed since.
    #[signal]
    fn files_left(undone: bool, written: i64, files: Array<VarDictionary>);
    /// Undo job `job` took a discard back and wrote `written` files, but left
    /// `files` alone: edits made since clash with their old lines
    /// (`restore_left` writes them all the same).
    #[signal]
    fn discard_left(job: i64, written: i64, files: PackedStringArray);
    /// An operation was refused, nothing started: it would have written over
    /// these unsaved edits (`unsaved_in_reach`'s rows).
    #[signal]
    fn unsaved_in_the_way(files: Array<VarDictionary>);
    /// The previewed file was read, again or for the first time
    /// (`repo_search_preview_info`).
    #[signal]
    fn repo_search_preview_changed();
    /// The branch or tag searched is gone (`name`, as shown): the working
    /// copy is searched now.
    #[signal]
    fn repo_search_version_lost(name: GString);
    /// The Files view's rows, or whether they are loading, changed
    /// (`files_tree_info`, `files_tree_rows`).
    #[signal]
    fn files_tree_changed();
    /// The Files view's version or tabs changed, or a version is being
    /// resolved (`files_info`, `files_tabs`).
    #[signal]
    fn files_view_changed();
    /// The Files view's open file was read, read again or failed, or another
    /// one shows (`files_info`; its lines as those of diff slot `files`).
    #[signal]
    fn files_file_changed();
    /// The branch, tag or commit the Files view read is gone, and it shows
    /// the working copy now; `name` is what it was shown as.
    #[signal]
    fn files_version_lost(name: GString);
    /// The version `spec` asked of the Files view names no commit (`error`
    /// as in `Core.git_error`, empty when git only didn't find it); the view
    /// stays as it was.
    #[signal]
    fn files_version_failed(spec: GString, error: VarDictionary);
    /// The worktree folder is gone; the session no longer refreshes.
    #[signal]
    fn missing();
    /// The file `open_version` or `open_host_file` returned `job` for: `path`, or `error` (`error_dict`)
    /// when it could not be read.
    #[signal]
    fn version_ready(job: i64, path: GString, error: VarDictionary);
    /// `load_cleanup` finished (`cleanup_rows`, empty when the scan failed).
    #[signal]
    fn cleanup_loaded();
    /// One of its folders was measured (`cleanup_sizes`).
    #[signal]
    fn cleanup_sized();
    /// The info `load_branch_delete_info` returned `job` for arrived
    /// (`branch_delete_info`).
    #[signal]
    fn branch_delete_info_ready(job: i64);
    /// The info `load_worktree_delete_info` returned `job` for arrived
    /// (`worktree_delete_info`, empty when the check failed).
    #[signal]
    fn worktree_delete_info_ready(job: i64);
    /// The files of shelf `oid` arrived (`shelf_files`).
    #[signal]
    fn shelf_files_loaded(oid: GString);
    #[signal]
    fn shelf_replaced(old_oid: GString, new_oid: GString);
    /// The history search found more, progressed, finished or was replaced
    /// (`search_info`, `match` in `graph_rows`).
    #[signal]
    fn search_changed();
    /// The preview requested with `load_merge_preview(target)` arrived
    /// (`merge_preview`).
    #[signal]
    fn merge_preview_ready(target: GString);
    /// The check requested with `load_rebase_check(target)` arrived
    /// (`rebase_check`).
    #[signal]
    fn rebase_check_ready(target: GString);
    /// The check requested with `load_pick_check(oids)` arrived
    /// (`pick_check`).
    #[signal]
    fn pick_check_ready();

    /// The stacks were read again or the squash check answered
    /// (`stack()`, `stack_info(branch)`).
    #[signal]
    fn stacks_changed();

    /// The check requested with `load_restack_check` arrived
    /// (`restack_check()`).
    #[signal]
    fn restack_check_ready();

    /// The plan requested with `load_stack_push_plan` arrived
    /// (`stack_push_plan()`).
    #[signal]
    fn stack_push_plan_ready();

    /// A Restack of this repository may have paused, carried on or ended,
    /// in any of its worktrees (`restack_paused()`).
    #[signal]
    fn restack_paused_changed();
    /// The check requested with `load_reset_check(target)` arrived
    /// (`reset_check`, empty when it failed).
    #[signal]
    fn reset_check_ready(target: GString);
    /// `load_tags` finished (`tag_rows`).
    #[signal]
    fn tags_loaded();
    /// `load_oplog` finished (`oplog_entries`).
    #[signal]
    fn oplog_loaded();
    /// The plan `load_restore_plan(entry)` asked for arrived (`restore_plan`,
    /// empty when it failed).
    #[signal]
    fn restore_plan_ready(entry: i64);
    /// The check requested with `load_absorb_check` arrived (`absorb_check`,
    /// empty with `absorb_check_error` when it failed).
    #[signal]
    fn absorb_check_ready();
    /// The check requested with `load_patch_check` arrived (`patch_check`,
    /// empty with `patch_check_error` when it failed).
    #[signal]
    fn patch_check_ready();
    /// The check requested with `load_arrange_check` arrived
    /// (`arrange_result`).
    #[signal]
    fn arrange_check_ready();
    /// The check requested with `load_fold_in_check` arrived (`fold_in_check`).
    #[signal]
    fn fold_in_check_ready();
    /// The preview `load_ignore_preview` returned `job` for arrived
    /// (`ignore_preview`).
    #[signal]
    fn ignore_preview_ready(job: i64);
    /// The ignore files and their lines of load `job` arrived, before git's
    /// checks (`ignore_sources` rows say `checked: false`).
    #[signal]
    fn ignore_lines_ready(job: i64);
    /// The ignore rules arrived (`load_ignore_rules`, and again after each
    /// status while the viewer or the Ignored files chip shows them).
    #[signal]
    fn ignore_rules_ready(job: i64);
    /// HEAD's undoable commit or the commits HEAD lacks changed
    /// (`undoable_commit`, `in_head` in `graph_rows`).
    #[signal]
    fn head_changed();
    /// Who this worktree commits as changed (`commit_identity`).
    #[signal]
    fn identity_changed();
    /// `undo_commit` finished; the undone commit's message.
    #[signal]
    fn commit_undone(summary: GString, body: GString);
    /// The commit message template, split like a message (both empty when
    /// there is none), after `load_commit_template`.
    #[signal]
    fn commit_template_loaded(summary: GString, body: GString);
    /// HEAD's newest commits (`[{hash, subject, author}]`, as `graph_rows`
    /// names them), after `load_recent_commits`.
    #[signal]
    fn recent_commits_loaded(commits: Array<VarDictionary>);
    /// What `find_revision`'s `job` found: the commit (`{hash, subject,
    /// author}`), `{}` when the revision names none or git failed to tell
    /// (`error`, else `{}`). Not sent for a cancelled lookup.
    #[signal]
    fn revision_found(job: i64, commit: VarDictionary, error: VarDictionary);
    /// What `locate_file`'s `job` found: whether the version Files shows has
    /// the file (`in_files`) and the last commit that has it (`last`:
    /// `{hash, subject, author}`, `{}` for none), or why git failed to tell
    /// (`error`, else `{}`). Not sent for a cancelled lookup.
    #[signal]
    fn file_located(job: i64, in_files: bool, last: VarDictionary, error: VarDictionary);

    /// The key passed to every core call (the opened path, normalized).
    #[func]
    fn repo_path(&self) -> GString {
        path_str(&self.key)
    }

    /// Asks for `email`'s profile picture (once per email; nothing while
    /// pictures are off). This repository's remotes say which hosts to ask,
    /// and on GitHub the core finds a commit of `email` that GitHub knows.
    /// `AppCore.avatar_changed` says when it is there.
    #[func]
    fn request_avatar(&self, email: GString) {
        runtime_cell::with(|rt| rt.request_avatar(Some(&self.key), &email.to_string()));
    }

    /// Worktree root once resolved, else the opened path.
    #[func]
    fn toplevel(&self) -> GString {
        self.read(|s| s.toplevel().map(path_str))
            .flatten()
            .unwrap_or_else(|| path_str(&self.key))
    }

    #[func]
    fn display_name(&self) -> GString {
        self.read(|s| gstr(&s.display_name()))
            .unwrap_or_else(|| path_str(&self.key))
    }

    #[func]
    fn is_ready(&self) -> bool {
        self.read(RepoState::is_ready).unwrap_or(false)
    }

    /// Error from opening, or an empty dictionary.
    #[func]
    fn open_error(&self) -> VarDictionary {
        self.read(|s| s.open_error().map(convert::error_dict))
            .flatten()
            .unwrap_or_default()
    }

    /// `{head, detached, oid, upstream, ahead, behind, stash_count, changes}`;
    /// empty until the first status refresh.
    #[func]
    fn status(&self) -> VarDictionary {
        self.read(|s| s.status().map(convert::status_dict))
            .flatten()
            .unwrap_or_default()
    }

    /// `{changed, conflicts, ahead, behind, operation, head, summary}`.
    #[func]
    fn badge(&self) -> VarDictionary {
        self.read(|s| convert::badge_dict(&s.badge()))
            .unwrap_or_default()
    }

    /// Local branches grouped by prefix: nested `{name, ref, children}`.
    #[func]
    fn local_branches(&self) -> Array<VarDictionary> {
        self.read(|s| {
            s.refs()
                .map(|refs| convert::branch_tree(&local_branch_tree(refs), refs))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Remote branches: one folder per remote, grouped by prefix inside.
    #[func]
    fn remote_branches(&self) -> Array<VarDictionary> {
        self.read(|s| {
            s.refs()
                .map(|refs| convert::branch_tree(&remote_branch_tree(refs), refs))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// `{name, commit, annotated}`, newest name first.
    #[func]
    fn tags(&self) -> Array<VarDictionary> {
        self.read(|s| s.refs().map(convert::tags))
            .flatten()
            .unwrap_or_default()
    }

    /// `{index, message, branch, time, oid}`.
    #[func]
    fn stashes(&self) -> Array<VarDictionary> {
        self.read(|s| s.stashes().map(convert::stashes))
            .flatten()
            .unwrap_or_default()
    }

    /// `{path, name, short_name, branch, head, detached, bare, locked,
    /// prunable, is_main, is_current, changed, conflicts, ahead, behind,
    /// operation, finished, finished_into}`; `finished` is `merged`,
    /// `squashed`, `gone` or empty, `finished_into` the base it is merged
    /// into or the remote its upstream is gone from; `short_name` is the
    /// folder name without the repository's (see `worktrees::short_name`),
    /// `changed` is -1 until the worktree's status is known and `operation`
    /// an id as in `operation()`.
    #[func]
    fn worktrees(&self) -> Array<VarDictionary> {
        self.read(|s| {
            s.worktrees().map(|list| {
                convert::worktrees(
                    list,
                    s.toplevel(),
                    |wt, current| {
                        if current {
                            s.status().map(|_| s.badge())
                        } else {
                            s.worktree_badge(&wt.path).cloned()
                        }
                    },
                    |wt| s.finished_worktree(&wt.path).cloned(),
                )
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// In-progress operation id (`merge`, `rebase`, ...) or empty.
    #[func]
    fn operation(&self) -> GString {
        self.read(|s| gstr(convert::operation_id(s.operation())))
            .unwrap_or_default()
    }

    /// Re-reads everything (status, refs, worktrees, operation, stashes).
    #[func]
    fn refresh(&self) {
        runtime_cell::with(|rt| rt.refresh(&self.key, RefreshSet::all()));
    }

    // --- Sync, branches and tags -----------------------------------------------

    /// The configured remotes: `{name, fetch_url, push_url, push_urls,
    /// host, web_host}`. `push_url` is the first of `push_urls` (`pushurl`
    /// may have several values; just the fetch URL when none is set);
    /// `host` is the host its web pages are on (`GitHub`, `GitLab`,
    /// `Bitbucket`, `Azure DevOps`, `Codeberg`, `Gitea`: known by name, set
    /// or guessed for a self-hosted server), else empty; `web_host` is what
    /// Web pages ▸ set (`github`, `gitlab`, `gitea`, `none`), empty when
    /// unset; `web_pages` whether the URL could have pages at all (not a
    /// local path).
    #[func]
    fn remote_list(&self) -> Array<VarDictionary> {
        use gitbello_core::web_links::{WebHostSetting, WebRepo};
        self.read(|s| {
            s.remote_list()
                .iter()
                .map(|r| {
                    let host = WebRepo::for_remote(&r.fetch_url, r.web_host.as_deref())
                        .map(|w| w.host.name())
                        .unwrap_or_default();
                    let web_host = r
                        .web_host
                        .as_deref()
                        .and_then(WebHostSetting::parse)
                        .map(WebHostSetting::id)
                        .unwrap_or_default();
                    let push_urls: PackedStringArray =
                        r.push_urls.iter().map(|u| gstr(u)).collect();
                    vdict! {
                        "name" => &gstr(&r.name),
                        "fetch_url" => &gstr(&r.fetch_url),
                        "push_url" => &gstr(&r.push_url),
                        "push_urls" => &push_urls,
                        "host" => host,
                        "web_host" => web_host,
                        "web_pages" => WebRepo::may_have_pages(&r.fetch_url),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Adds remote `name` at `url` and fetches it in the same job; a failed
    /// fetch fails the job and leaves the remote. Label `add remote`.
    #[func]
    fn add_remote(&self, name: GString, url: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| rt.add_remote(&self.key, &name.to_string(), &url.to_string()))
                .flatten(),
        )
    }

    /// Sets the URL pushes to remote `name` go to (replacing every value),
    /// or with an empty `url` clears it so pushes go to the fetch URL.
    /// Label `set push URL`.
    #[func]
    fn set_remote_push_url(&self, name: GString, url: GString) -> i64 {
        let url = url.to_string();
        self.ref_op(RefOp::SetRemotePushUrl {
            name: name.to_string(),
            url: (!url.is_empty()).then_some(url),
        })
    }

    /// Sets which kind of host remote `name` is on for its web pages
    /// (`github`, `gitlab`, `gitea` or `none`), or with an empty `kind`
    /// unsets it so its name decides. Label `set web host`.
    #[func]
    fn set_remote_web_host(&self, name: GString, kind: GString) -> i64 {
        let kind = kind.to_string();
        self.ref_op(RefOp::SetRemoteWebHost {
            name: name.to_string(),
            kind: (!kind.is_empty()).then_some(kind),
        })
    }

    /// Fetches remote `name` only. Job label `fetch`, as [`Self::fetch`];
    /// returns the running fetch's id if one is under way, else -1.
    #[func]
    fn fetch_remote(&self, name: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.fetch_remote(&self.key, &name.to_string())).flatten())
    }

    /// `{host, url}`: the home page of remote `name`'s repository; empty for
    /// a remote on no known host.
    #[func]
    fn remote_web_page(&self, name: GString) -> VarDictionary {
        web_page(
            self.read(|s| s.remote_web_page(&name.to_string()))
                .flatten(),
        )
    }

    /// Label `rename remote`.
    #[func]
    fn rename_remote(&self, old: GString, new: GString) -> i64 {
        self.ref_op(RefOp::RenameRemote {
            old: old.to_string(),
            new: new.to_string(),
        })
    }

    /// Also drops its remote-tracking branches. Label `remove remote`.
    #[func]
    fn remove_remote(&self, name: GString) -> i64 {
        self.ref_op(RefOp::RemoveRemote {
            name: name.to_string(),
        })
    }

    /// Sets the fetch URL (where pushes go too while no push URL is set).
    /// Label `set remote URL`.
    #[func]
    fn set_remote_url(&self, name: GString, url: GString) -> i64 {
        self.ref_op(RefOp::SetRemoteUrl {
            name: name.to_string(),
            url: url.to_string(),
        })
    }

    /// Configured remote names.
    #[func]
    fn remotes(&self) -> PackedStringArray {
        self.read(|s| s.remotes().iter().map(|r| gstr(r)).collect())
            .unwrap_or_default()
    }

    /// The checked-out branch, or empty when detached.
    #[func]
    fn current_branch(&self) -> GString {
        self.read(|s| s.current_branch().map(gstr))
            .flatten()
            .unwrap_or_default()
    }

    /// Where pushes go (see `RepoState::default_remote`), or empty.
    #[func]
    fn default_remote(&self) -> GString {
        self.read(|s| s.default_remote().map(|r| gstr(&r)))
            .flatten()
            .unwrap_or_default()
    }

    /// Whether the default remote has tag `name`: `missing`, `same` (at the
    /// local tag's commit), `different`, or empty until a fetch read its
    /// tags.
    #[func]
    fn tag_on_remote(&self, name: GString) -> GString {
        use gitbello_core::runtime::TagOnRemote;
        let found = self.read(|s| s.tag_on_remote(&name.to_string())).flatten();
        gstr(match found {
            Some(TagOnRemote::Missing) => "missing",
            Some(TagOnRemote::Same) => "same",
            Some(TagOnRemote::Different) => "different",
            None => "",
        })
    }

    /// `{host, url}`: the web page of ref `full_name` (a pushed branch, a
    /// remote branch or a tag) on its remote's host; empty when there is
    /// none (no remote on a known host, a branch never pushed, a commit or
    /// tag the remote is known not to have).
    #[func]
    fn ref_web_page(&self, full_name: GString) -> VarDictionary {
        let page = self
            .read(|s| s.ref_web_page(&full_name.to_string()))
            .flatten();
        web_page(page)
    }

    /// `{host, url}`: the page of commit `oid`, or of file `path` (repository
    /// relative, `/`) as it is at `oid` when `path` is not empty.
    #[func]
    fn commit_web_page(&self, oid: GString, path: GString) -> VarDictionary {
        let path = path.to_string();
        let page = self
            .read(|s| {
                s.commit_web_page(
                    &oid.to_string(),
                    (!path.is_empty()).then_some(path.as_str()),
                )
            })
            .flatten();
        web_page(page)
    }

    /// The newest undo, for Edit → Undo: `discard`, `ignore_rule`,
    /// `shelf_discard`, `conflict_choice`, `save`, `worktree_move` (a move
    /// of one of the repository's worktrees), `apply_patch` (a discard's
    /// undo that takes back an applied patch), `host_copy` (what was chosen
    /// for an opened host file: `host_copy_undo_kind`), or empty when there is none.
    #[func]
    fn newest_undo(&self) -> GString {
        runtime_cell::with(|rt| rt.newest_undo_id(&self.key).map(gstr))
            .flatten()
            .unwrap_or_default()
    }

    /// Whether the undo entry pushed by job `job`'s result is still on its
    /// stack: false once it was undone (by Edit → Undo or otherwise) or
    /// dropped, and for a job that pushed none.
    #[func]
    fn undo_live(&self, job: i64) -> bool {
        u64::try_from(job).is_ok_and(|job| {
            self.read(|s| s.undo_live(job)).unwrap_or(false)
                || runtime_cell::with(|rt| rt.worktree_move_live(job)).unwrap_or(false)
        })
    }

    /// Local then remote branches: `{name, short_name, commit, is_head,
    /// upstream, ahead, behind, gone, worktree, committed_at, checked_out_at,
    /// kind}` (kind `branch` or `remote`; `committed_at` and `checked_out_at`,
    /// when a local branch was last checked out in any worktree, in Unix
    /// seconds, 0 when unknown).
    #[func]
    fn branch_refs(&self) -> Array<VarDictionary> {
        self.read(|s| s.refs().map(convert::branch_refs))
            .flatten()
            .unwrap_or_default()
    }

    /// How this worktree learns about changes: `watched`, `remote` (a
    /// network or remote file system, polled) or `unavailable` (its folders
    /// could not be watched, polled).
    #[func]
    fn watch_mode(&self) -> GString {
        let key = self.key.clone();
        gstr(runtime_cell::with(|rt| rt.watch_mode(&key).name()).unwrap_or("watched"))
    }

    #[func]
    fn can_fetch(&self) -> bool {
        self.read(RepoState::can_fetch).unwrap_or(false)
    }

    #[func]
    fn can_pull(&self) -> bool {
        self.read(RepoState::can_pull).unwrap_or(false)
    }

    #[func]
    fn can_push(&self) -> bool {
        self.read(RepoState::can_push).unwrap_or(false)
    }

    /// The host an auto-fetch could not sign in to (`github.com`, "" when
    /// git named none), until a fetch works; null otherwise.
    #[func]
    fn sign_in_host(&self) -> Variant {
        self.read(|s| s.sign_in_host().map(gstr))
            .flatten()
            .map_or(Variant::nil(), |h| h.to_variant())
    }

    /// The host the last fetch, pull or push could not reach (`github.com`,
    /// "" when git named none), or null when it reached the remote.
    #[func]
    fn unreachable_host(&self) -> Variant {
        self.read(|s| s.unreachable_host().map(gstr))
            .flatten()
            .map_or(Variant::nil(), |h| h.to_variant())
    }

    /// Seconds since remote `name` was last fetched, by any worktree of the
    /// repository or outside gitbello, or -1 when that is not known.
    #[func]
    fn seconds_since_fetch(&self, name: GString) -> i64 {
        self.read(|s| s.last_fetch(&name.to_string()))
            .flatten()
            .map_or(-1, |time| (gitbello_core::library::now() - time).max(0))
    }

    /// Whether a fetch (manual or automatic) is running or queued.
    #[func]
    fn is_fetching(&self) -> bool {
        self.read(RepoState::is_fetching).unwrap_or(false)
    }

    /// Fetches all remotes. Job label `fetch` (`auto-fetch` for automatic
    /// ones); returns the running fetch's id if one is under way, else -1.
    #[func]
    fn fetch(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.fetch(&self.key)).flatten())
    }

    /// Pulls with `mode` (`ff-only`, `merge`, `rebase`, or empty for the
    /// configured one). Label `pull`.
    #[func]
    fn pull(&self, mode: GString) -> i64 {
        let mode = PullMode::parse(&mode.to_string());
        job_id(runtime_cell::with(|rt| rt.pull(&self.key, mode)).flatten())
    }

    /// Pushes the current branch (setting its upstream if it has none).
    /// `force_with_lease` force pushes against where the last fetch saw the
    /// remote branch (see `force_push`). Label `push`.
    #[func]
    fn push(&self, force_with_lease: bool) -> i64 {
        let lease = if force_with_lease {
            match self.read(RepoState::push_lease).flatten() {
                Some(lease) => Some(lease),
                None => return -1,
            }
        } else {
            None
        };
        job_id(runtime_cell::with(|rt| rt.push(&self.key, lease.as_deref())).flatten())
    }

    /// Force pushes the current branch, refused unless the remote branch is
    /// still at `expected` (a `push_lease()` read when the user was asked).
    /// Label `push`.
    #[func]
    fn force_push(&self, expected: GString) -> i64 {
        let expected = expected.to_string();
        job_id(runtime_cell::with(|rt| rt.push(&self.key, Some(&expected))).flatten())
    }

    /// The commit a force push expects on the remote: where the last fetch
    /// saw the branch it pushes to, empty when there was none.
    #[func]
    fn push_lease(&self) -> GString {
        self.read(RepoState::push_lease)
            .flatten()
            .map(|l| gstr(&l))
            .unwrap_or_default()
    }

    /// `{shared}` when the current branch diverged from its upstream only
    /// because you rewrote pushed commits (amend, rebase, reset), else `{}`.
    /// `shared`: the remote's default branch or a name like `main`.
    #[func]
    fn upstream_rewrite(&self) -> VarDictionary {
        self.read(RepoState::upstream_rewrite)
            .flatten()
            .map(|r| vdict! { "shared" => r.shared })
            .unwrap_or_default()
    }

    /// Pushes a tag to the default remote. Label `push tag`.
    #[func]
    fn push_tag(&self, name: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.push_tag(&self.key, &name.to_string())).flatten())
    }

    /// Checks out local branch `name`. `changes` says what happens to local
    /// changes: `keep` (git decides), `bring` (stashed and re-applied on the
    /// branch) or `leave` (an automatic shelf on the current branch). Label
    /// `checkout`.
    #[func]
    fn checkout_branch(&self, name: GString, changes: GString) -> i64 {
        self.checkout(Some(CheckoutTarget::Branch(name.to_string())), &changes)
    }

    /// Checks out remote-tracking branch `remote_ref` (`refs/remotes/...`):
    /// the local branch tracking it, or a new one. Label `checkout`.
    #[func]
    fn checkout_remote(&self, remote_ref: GString, changes: GString) -> i64 {
        let target = self
            .read(|s| s.remote_checkout_target(&remote_ref.to_string()))
            .flatten();
        self.checkout(target, &changes)
    }

    /// Checks out a commit, detaching HEAD. Label `checkout`.
    #[func]
    fn checkout_commit(&self, oid: GString, changes: GString) -> i64 {
        self.checkout(Some(CheckoutTarget::Detach(oid.to_string())), &changes)
    }

    // --- Shelves (UX.md Shelves) ---------------------------------------------

    /// Every shelf, newest first: `{oid, branch, name, auto, made_here, time,
    /// files, branch_exists}` (stashes made elsewhere included, `made_here`
    /// false; `branch` empty when unknown; `files` -1 while not counted;
    /// `branch_exists` false when no local branch has that name).
    #[func]
    fn shelves(&self) -> Array<VarDictionary> {
        self.read(|s| convert::shelves(s.shelves()))
            .unwrap_or_default()
    }

    /// Whether the shelves have been read once (`shelves` is empty before).
    #[func]
    fn shelves_read(&self) -> bool {
        self.read(|s| Some(s.stashes().is_some()))
            .flatten()
            .unwrap_or(false)
    }

    /// Reads the files of shelf `oid`; `shelf_files_loaded` follows.
    #[func]
    fn load_shelf_files(&self, oid: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_shelf_files(&self.key, &oid.to_string())).flatten())
    }

    /// Files of shelf `oid` once loaded: `{path, original_path, code, untracked}`.
    #[func]
    fn shelf_files(&self, oid: GString) -> Array<VarDictionary> {
        self.read(|s| s.shelf_files(&oid.to_string()).map(convert::shelf_files))
            .flatten()
            .unwrap_or_default()
    }

    /// Rows of shelf `oid`'s file list once its files loaded (folders
    /// included in tree mode), else 0.
    #[func]
    fn shelf_row_count(&self, oid: GString) -> i64 {
        self.read(|s| s.shelf_tree(&oid.to_string()).map(|t| to_i64(t.len())))
            .flatten()
            .unwrap_or(0)
    }

    /// Rows `start..start + count` of shelf `oid`'s file list: a file is
    /// `shelf_files`' dictionary with `depth` (and `name` in tree mode), a
    /// folder `convert::tree_folder_row`.
    #[func]
    fn shelf_rows(&self, oid: GString, start: i64, count: i64) -> Array<VarDictionary> {
        let (start, count) = span(start, count);
        let oid = oid.to_string();
        self.read(|s| {
            let mut rows = Array::new();
            let (Some(tree), Some(files)) = (s.shelf_tree(&oid), s.shelf_files(&oid)) else {
                return rows;
            };
            for (row, entry) in tree.rows().iter().enumerate().skip(start).take(count) {
                match *entry {
                    TreeRow::Item(i) => {
                        let Some(file) = files.get(i) else {
                            continue;
                        };
                        let mut dict = convert::shelf_file(file);
                        convert::add_tree_keys(&mut dict, tree, row, &file.path);
                        rows.push(&dict);
                    }
                    TreeRow::Folder(f) => rows.push(&convert::tree_folder_row(&tree.folders()[f])),
                    TreeRow::Group(_) => {}
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// Shows the diff of `path` in shelf `oid` in the Changes view (its files
    /// must be loaded); `diff_changed` follows.
    #[func]
    fn select_shelf_file(&self, oid: GString, path: GString, full: bool) {
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| rt.select_shelf_file(&self.key, &oid.to_string(), &path, full));
    }

    /// Shelves `paths` (every change when empty) on the current branch as
    /// `name`. Label `shelve`.
    #[func]
    fn shelve(&self, paths: PackedStringArray, name: GString) -> i64 {
        let paths: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        job_id(runtime_cell::with(|rt| rt.shelve(&self.key, paths, &name.to_string())).flatten())
    }

    /// Shelves what is ticked of `paths` as `name`: files ticked whole go
    /// whole, partly ticked ones only their ticked lines (whole files only
    /// while amending). Label `shelve`.
    #[func]
    fn shelve_picked(&self, paths: PackedStringArray, name: GString) -> i64 {
        let paths: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        job_id(
            runtime_cell::with(|rt| rt.shelve_picked(&self.key, paths, &name.to_string()))
                .flatten(),
        )
    }

    /// Whether `shelve_lines` can take lines of the Changes diff.
    #[func]
    fn can_shelve_lines(&self) -> bool {
        self.read(|s| s.can_shelve_lines()).unwrap_or(false)
    }

    /// Shelves `lines` of the Changes diff (`diff_lines` indices; a hunk
    /// header row takes its hunk) as `name`; the file's other lines keep
    /// their ticks. Label `shelve`, or -1 when nothing can be shelved.
    #[func]
    fn shelve_lines(&self, lines: PackedInt32Array, name: GString) -> i64 {
        let lines: Vec<usize> = lines
            .as_slice()
            .iter()
            .filter_map(|&l| usize::try_from(l).ok())
            .collect();
        job_id(
            runtime_cell::with(|rt| rt.shelve_lines(&self.key, &lines, &name.to_string()))
                .flatten(),
        )
    }

    /// Applies shelf `oid`, dropping it when that worked. Label `restore shelf`.
    #[func]
    fn restore_shelf(&self, oid: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.restore_shelf(&self.key, &oid.to_string())).flatten())
    }

    /// Restores `paths` of shelf `oid` (a file, or a folder's files),
    /// keeping the rest shelved; -1 without paths.
    #[func]
    fn restore_shelf_files(&self, oid: GString, paths: PackedStringArray) -> i64 {
        let paths = path_list(&paths);
        job_id(
            runtime_cell::with(|rt| rt.restore_shelf_files(&self.key, &oid.to_string(), &paths))
                .flatten(),
        )
    }

    /// Discards `paths` from shelf `oid` in one job (one Undo); -1 without
    /// paths.
    #[func]
    fn discard_shelf_files(&self, oid: GString, paths: PackedStringArray) -> i64 {
        let paths = path_list(&paths);
        job_id(
            runtime_cell::with(|rt| rt.discard_shelf_files(&self.key, &oid.to_string(), &paths))
                .flatten(),
        )
    }

    /// Label `rename shelf`.
    #[func]
    fn rename_shelf(&self, oid: GString, name: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| {
                rt.rename_shelf(&self.key, &oid.to_string(), &name.to_string())
            })
            .flatten(),
        )
    }

    /// Drops shelf `oid` (`undo_shelf_discard` brings it back). Label
    /// `discard shelf`.
    #[func]
    fn discard_shelf(&self, oid: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.discard_shelf(&self.key, &oid.to_string())).flatten())
    }

    #[func]
    fn can_undo_shelf_discard(&self) -> bool {
        self.read(RepoState::can_undo_shelf_discard)
            .unwrap_or(false)
    }

    /// Stores the last discarded shelf again. Label `undo shelf discard`.
    #[func]
    fn undo_shelf_discard(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_shelf_discard(&self.key)).flatten())
    }

    /// Moves shelf `oid` to local branch `branch` (its date and automatic
    /// flag kept); -1 when it is unknown or already there. Label
    /// `move shelf`; `undo_shelf_move` moves it back.
    #[func]
    fn move_shelf(&self, oid: GString, branch: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| {
                rt.move_shelf(&self.key, &oid.to_string(), &branch.to_string())
            })
            .flatten(),
        )
    }

    /// Whether the last move of shelf `oid` can be undone.
    #[func]
    fn can_undo_shelf_move(&self, oid: GString) -> bool {
        self.read(|s| s.can_undo_shelf_move(&oid.to_string()))
            .unwrap_or(false)
    }

    /// Moves shelf `oid` back to the branch its last move took it from
    /// (a stale error when it moved again since). Label `undo shelf move`.
    #[func]
    fn undo_shelf_move(&self, oid: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_shelf_move(&self.key, &oid.to_string())).flatten())
    }

    /// Creates branch `name` at `start` (a branch, ref or hash), optionally
    /// switching to it. Label `create branch` (`checkout` errors as well).
    #[func]
    fn create_branch(&self, name: GString, start: GString, checkout: bool) -> i64 {
        self.ref_op(RefOp::CreateBranch {
            name: name.to_string(),
            start: start.to_string(),
            checkout,
        })
    }

    /// Label `rename branch`. Once it succeeds, the branch's shelves follow
    /// in a job labelled `move shelves` (it fails as a whole, leaving them
    /// on `old`); `undo_rename_branch` renames it back.
    #[func]
    fn rename_branch(&self, old: GString, new: GString) -> i64 {
        self.ref_op(RefOp::RenameBranch {
            old: old.to_string(),
            new: new.to_string(),
        })
    }

    /// Whether the rename of `old` to `new` made in gitbello can be undone.
    #[func]
    fn can_undo_rename_branch(&self, old: GString, new: GString) -> bool {
        self.read(|s| s.can_undo_rename_branch(&old.to_string(), &new.to_string()))
            .unwrap_or(false)
    }

    /// Renames `new` back to `old` (a stale error when `old` exists again
    /// or `new` is gone); the shelves follow back (`move shelves`). Label
    /// `undo rename branch`.
    #[func]
    fn undo_rename_branch(&self, old: GString, new: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| {
                rt.undo_rename_branch(&self.key, &old.to_string(), &new.to_string())
            })
            .flatten(),
        )
    }

    /// `force` deletes an unmerged branch. Label `delete branch`.
    #[func]
    fn delete_branch(&self, name: GString, force: bool) -> i64 {
        self.ref_op(RefOp::DeleteBranch {
            name: name.to_string(),
            force,
        })
    }

    /// Works out what deleting local `branch` would do;
    /// `branch_delete_info_ready(job)` follows.
    #[func]
    fn load_branch_delete_info(&self, branch: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| rt.load_branch_delete_info(&self.key, &branch.to_string()))
                .flatten(),
        )
    }

    /// `{branch, base, not_in_base, squashed, checked, ahead, remote,
    /// worktree, is_head}`; `remote` is the remote branch (`origin/x`) while
    /// the remote has it, else "", `worktree` the other worktree that has it
    /// checked out, else "". Ready as soon as `load_branch_delete_info`
    /// returns, with `checked` false (and `not_in_base` 0) until
    /// `branch_delete_info_ready`; still false then when the check failed.
    /// `not_in_base` counts a commit squashed or rebased into the base as
    /// merged, `squashed` that the base has the whole change in one commit.
    #[func]
    fn branch_delete_info(&self) -> VarDictionary {
        self.read(|s| {
            s.branch_delete_info().map(|info| {
                vdict! {
                    "branch" => &gstr(&info.branch),
                    "base" => &gstr(info.base.as_deref().unwrap_or("")),
                    "not_in_base" => i64::from(info.not_in_base),
                    "squashed" => info.squashed,
                    "checked" => info.checked,
                    "ahead" => i64::from(info.ahead),
                    "remote" => &gstr(&info.remote.as_ref().map(|r| r.short_name()).unwrap_or_default()),
                    "worktree" => &info.worktree.as_deref().map_or_else(GString::new, path_str),
                    "is_head" => info.is_head,
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Deletes local branch `branch` (unless "", merged or not), remote
    /// branch `remote` (`origin/x`, unless "") and first worktree `worktree`
    /// (unless "", `force_worktree` past its changes or lock,
    /// `shelve_worktree` putting the changes on a shelf first). A
    /// failure stops before the local branch goes. Label `delete branch`, or
    /// `delete remote branch` without a local branch; Undo with
    /// `undo_branch_delete(branch, else remote)`.
    #[func]
    fn delete_branch_with(
        &self,
        branch: GString,
        remote: GString,
        worktree: GString,
        force_worktree: bool,
        shelve_worktree: bool,
    ) -> i64 {
        let (branch, remote, worktree) =
            (branch.to_string(), remote.to_string(), worktree.to_string());
        job_id(
            runtime_cell::with(|rt| {
                let remote = if remote.is_empty() {
                    None
                } else {
                    Some(rt.repo(&self.key)?.split_remote_branch(&remote)?)
                };
                let delete = BranchDelete {
                    branch: (!branch.is_empty()).then_some(branch),
                    remote,
                    worktree: (!worktree.is_empty()).then(|| WorktreeRemoval {
                        path: PathBuf::from(worktree),
                        force: force_worktree,
                        shelve: shelve_worktree,
                    }),
                };
                rt.delete_branch(&self.key, delete)
            })
            .flatten(),
        )
    }

    /// Whether the delete of `id` (the local branch, else the remote branch
    /// `origin/x`) can be undone.
    #[func]
    fn can_undo_branch_delete(&self, id: GString) -> bool {
        self.read(|s| s.can_undo_branch_delete(&id.to_string()))
            .unwrap_or(false)
    }

    /// Puts back the delete of `id` (see `can_undo_branch_delete`): the local
    /// branch, the remote branch and the upstream. Label `undo branch delete`.
    #[func]
    fn undo_branch_delete(&self, id: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_branch_delete(&self.key, &id.to_string())).flatten())
    }

    /// The local branches only behind their upstream, A–Z: `{branch,
    /// upstream, behind}` (what Fast-forward branches moves).
    #[func]
    fn fast_forward_candidates(&self) -> Array<VarDictionary> {
        let mut out: Array<VarDictionary> = Array::new();
        for c in self
            .read(|s| s.fast_forward_candidates())
            .unwrap_or_default()
        {
            out.push(&vdict! {
                "branch" => &gstr(&c.branch),
                "upstream" => &gstr(&c.upstream),
                "behind" => i64::from(c.behind),
            });
        }
        out
    }

    /// Fast-forwards the branches only behind their upstream named in
    /// `only` (every one when it is empty), as last fetched: ones checked
    /// out nowhere move, ones checked out in a worktree are fast-forwarded
    /// there. -1 when none is. Label `fast-forward branches`; what it did is
    /// `fast_forwarded(job)`.
    #[func]
    fn fast_forward_branches(&self, only: PackedStringArray) -> i64 {
        let only: Vec<String> = only.as_slice().iter().map(|s| s.to_string()).collect();
        job_id(runtime_cell::with(|rt| rt.fast_forward_branches(&self.key, &only)).flatten())
    }

    /// What fast-forward `job` did (`convert::fast_forward_result`), empty
    /// until it finished or once it was undone.
    #[func]
    fn fast_forwarded(&self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        self.read(|s| s.fast_forwarded(job).map(convert::fast_forward_result))
            .flatten()
            .unwrap_or_default()
    }

    /// Whether fast-forward `job` moved branches Undo can put back.
    #[func]
    fn can_undo_fast_forward(&self, job: i64) -> bool {
        u64::try_from(job)
            .is_ok_and(|job| self.read(|s| s.can_undo_fast_forward(job)).unwrap_or(false))
    }

    /// Puts back what fast-forward `job` moved, each branch while it is still
    /// where it left it. Label `undo fast-forward`.
    #[func]
    fn undo_fast_forward(&self, job: i64) -> i64 {
        let Ok(job) = u64::try_from(job) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.undo_fast_forward(&self.key, job)).flatten())
    }

    /// Makes `branch` track `upstream` (`origin/x`); empty unsets it.
    /// Label `set upstream`.
    #[func]
    fn set_upstream(&self, branch: GString, upstream: GString) -> i64 {
        let upstream = upstream.to_string();
        self.ref_op(RefOp::SetUpstream {
            branch: branch.to_string(),
            upstream: (!upstream.is_empty()).then_some(upstream),
        })
    }

    /// Tags `target`; a non-empty `message` makes an annotated tag. Label
    /// `create tag`.
    #[func]
    fn create_tag(&self, name: GString, target: GString, message: GString) -> i64 {
        let message = message.to_string();
        self.ref_op(RefOp::CreateTag {
            name: name.to_string(),
            target: target.to_string(),
            message: (!message.trim().is_empty()).then_some(message),
        })
    }

    /// Label `delete tag`.
    #[func]
    fn delete_tag(&self, name: GString, remote: GString) -> i64 {
        let remote = remote.to_string();
        job_id(
            runtime_cell::with(|rt| {
                rt.delete_tag(
                    &self.key,
                    &name.to_string(),
                    (!remote.is_empty()).then_some(remote),
                )
            })
            .flatten(),
        )
    }

    /// Works out what cherry-picking `oids` (oldest first) onto HEAD would
    /// do, commit by commit; `pick_check_ready` follows.
    #[func]
    fn load_pick_check(&self, oids: PackedStringArray) -> i64 {
        let oids = oids.as_slice().iter().map(|o| o.to_string()).collect();
        job_id(runtime_cell::with(|rt| rt.load_pick_check(&self.key, oids)).flatten())
    }

    /// See `convert::pick_check`; empty until it arrived.
    #[func]
    fn pick_check(&self) -> VarDictionary {
        self.read(|s| s.pick_check().map(convert::pick_check))
            .flatten()
            .unwrap_or_default()
    }

    /// Applies `oids` on top of HEAD in that order (oldest first); with
    /// `no_commit` the result stays in Changes. With `shelve`, local changes
    /// go on an automatic shelf first (restored after a clean pick of
    /// commits). Label `cherry-pick`; conflicts fail with the `conflict`
    /// kind (a pick of commits stays in progress).
    #[func]
    fn cherry_pick(&self, oids: PackedStringArray, no_commit: bool, shelve: bool) -> i64 {
        let oids = oids.as_slice().iter().map(|o| o.to_string()).collect();
        job_id(
            runtime_cell::with(|rt| rt.cherry_pick(&self.key, oids, no_commit, shelve)).flatten(),
        )
    }

    /// Reverts commit `oid` with git's message (a merge against its first
    /// parent). Label `revert`; conflicts fail with the `conflict` kind and
    /// leave the revert in progress.
    #[func]
    fn revert(&self, oid: GString) -> i64 {
        self.ref_op(RefOp::Revert {
            commits: vec![oid.to_string()],
        })
    }

    /// Reverts `oids` (oldest first, as Compare lists them) newest first,
    /// with git's messages; a conflict stops on that commit and Continue
    /// reverts the rest. Undo takes back the whole run. Label `revert`.
    #[func]
    fn revert_commits(&self, oids: PackedStringArray) -> i64 {
        self.ref_op(RefOp::Revert {
            commits: oids.as_slice().iter().map(|o| o.to_string()).collect(),
        })
    }

    /// Works out where Absorb would put the changes of commit `oid` of the
    /// current branch, or of the ticked changes when `oid` is empty;
    /// `absorb_check_ready` follows. -1 when it cannot run.
    #[func]
    fn load_absorb_check(&self, oid: GString) -> i64 {
        let source = absorb_source(&oid);
        job_id(runtime_cell::with(|rt| rt.load_absorb_check(&self.key, source)).flatten())
    }

    /// See `convert::absorb_check`; empty until it arrived, when it failed
    /// or once HEAD moved.
    #[func]
    fn absorb_check(&self) -> VarDictionary {
        self.read(|s| {
            let (source, check) = s.absorb_check()?;
            Some(convert::absorb_check(source, check, s.rewritable()?))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Why the last `load_absorb_check` failed (git's message), or "".
    #[func]
    fn absorb_check_error(&self) -> GString {
        self.read(|s| gstr(s.absorb_check_error().unwrap_or_default()))
            .unwrap_or_default()
    }

    /// Why the ticked changes cannot be absorbed or folded in now
    /// (English; translate it), or "".
    #[func]
    fn absorb_block_reason(&self) -> GString {
        self.read(|s| gstr(s.absorb_block_reason().unwrap_or_default()))
            .unwrap_or_default()
    }

    /// Absorbs the changes of commit `oid` (empty: the ticked changes)
    /// into the commits that last touched their lines, pushed ones only
    /// with `include_pushed`, leaving out `skipped` (`"<owner oid>:<path>"`
    /// per file a commit would take). Label `edit history`; undone from the
    /// undo strip (`undoable_commit().rewrite` is `absorb`).
    #[func]
    fn absorb(&self, oid: GString, include_pushed: bool, skipped: PackedStringArray) -> i64 {
        let source = absorb_source(&oid);
        let skipped: Vec<(String, String)> = skipped
            .as_slice()
            .iter()
            .filter_map(|entry| {
                let entry = entry.to_string();
                let (owner, path) = entry.split_once(':')?;
                Some((owner.to_owned(), path.to_owned()))
            })
            .collect();
        job_id(
            runtime_cell::with(|rt| rt.absorb(&self.key, source, include_pushed, skipped))
                .flatten(),
        )
    }

    /// Folds the ticked changes into commit `oid` (check it with
    /// `rewrite_check(oid, "drop")` and `absorb_block_reason`). Label `edit
    /// history`; a conflict leaves the rebase in progress.
    #[func]
    fn fold_in(&self, oid: GString) -> i64 {
        let oid = oid.to_string();
        job_id(runtime_cell::with(|rt| rt.fold_in(&self.key, &oid)).flatten())
    }

    /// Works out which later commits folding the ticked changes into commit
    /// `oid` would conflict with; `fold_in_check_ready` follows. -1 when it
    /// cannot run.
    #[func]
    fn load_fold_in_check(&self, oid: GString) -> i64 {
        let oid = oid.to_string();
        job_id(runtime_cell::with(|rt| rt.load_fold_in_check(&self.key, &oid)).flatten())
    }

    /// The later commits folding the ticked changes into `oid` would
    /// conflict with, newest first, as `{oid, subject}`; null until the
    /// check arrived, when it failed or once HEAD moved, empty when it
    /// applies cleanly.
    #[func]
    fn fold_in_check(&self, oid: GString) -> Variant {
        let oid = oid.to_string();
        self.read(|s| {
            let conflicts = s.fold_in_check(&oid)?;
            let list = s.rewritable()?;
            let mut out: Array<VarDictionary> = Array::new();
            for commit in conflicts {
                let subject = list.commit(commit).map_or("", |c| c.subject.as_str());
                out.push(&vdict! {
                    "oid" => &gstr(commit),
                    "subject" => &gstr(subject),
                });
            }
            Some(out.to_variant())
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Works out what resetting HEAD to `target` would do;
    /// `reset_check_ready(target)` follows.
    #[func]
    fn load_reset_check(&self, target: GString) -> i64 {
        let target = target.to_string();
        job_id(runtime_cell::with(|rt| rt.load_reset_check(&self.key, &target)).flatten())
    }

    /// `{target, oid, leaving, gaining, pushed}`: the commits HEAD would
    /// leave and gain, and how many of the left ones are pushed; empty
    /// until it arrived (or when it failed).
    #[func]
    fn reset_check(&self) -> VarDictionary {
        self.read(|s| {
            s.reset_check().map(|c| {
                vdict! {
                    "target" => &gstr(&c.target),
                    "oid" => &gstr(&c.oid),
                    "leaving" => i64::from(c.leaving),
                    "gaining" => i64::from(c.gaining),
                    "pushed" => i64::from(c.pushed),
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Resets HEAD to `target` (`mode`: `keep_staged`, `keep_changes` or
    /// `discard`; a discard shelves local changes first). Label `reset`; it
    /// can be undone like a rebase (`undoable_commit().reset`). `subject`
    /// names the target in the shelf and the undo strip.
    #[func]
    fn reset_head(&self, target: GString, mode: GString, subject: GString) -> i64 {
        let Some(mode) = ResetMode::from_id(&mode.to_string()) else {
            return -1;
        };
        let (target, subject) = (target.to_string(), subject.to_string());
        job_id(runtime_cell::with(|rt| rt.reset_head(&self.key, &target, mode, &subject)).flatten())
    }

    // --- Tags… (UX.md) ---------------------------------------------------

    /// Reads the tags with their messages; `tags_loaded` follows.
    #[func]
    fn load_tags(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_tags(&self.key)).flatten())
    }

    /// The tags, newest first (`convert::tag_row`), the default remote's
    /// tags it lacks here included; empty until `tags_loaded`. The state
    /// follows what is known of the remote now, without a new read.
    #[func]
    fn tag_rows(&self) -> Array<VarDictionary> {
        self.read(|s| {
            s.tag_rows()
                .map(|rows| rows.iter().map(convert::tag_row).collect())
        })
        .flatten()
        .unwrap_or_default()
    }

    /// What a local tag's tooltip adds to its row: `{body, tagger_email}`
    /// (the message after its first line, cut long); empty for a tag the
    /// last read did not list.
    #[func]
    fn tag_details(&self, name: GString) -> VarDictionary {
        let name = name.to_string();
        self.read(|s| {
            s.tag_info(&name).map(|t| {
                vdict! {
                    "body" => &gstr(&t.body),
                    "tagger_email" => &gstr(&t.tagger_email),
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Whether the default remote's tags are known (a fetch read them).
    #[func]
    fn remote_tags_known(&self) -> bool {
        self.read(RepoState::remote_tags_known).unwrap_or(false)
    }

    /// The local tags the default remote lacks, newest first (empty while
    /// its tags are not known, or before `tags_loaded`).
    #[func]
    fn local_only_tags(&self) -> PackedStringArray {
        self.read(|s| {
            s.local_only_tags()
                .map(|names| names.iter().map(|n| gstr(n)).collect())
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Fetches tag `name` alone from the default remote. Label `fetch tag`.
    #[func]
    fn fetch_tag(&self, name: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.fetch_tag(&self.key, &name.to_string())).flatten())
    }

    /// Pushes those of `names` the default remote lacks, in one push (a tag
    /// it has at another commit is skipped). Label `push tags`.
    #[func]
    fn push_tags(&self, names: PackedStringArray) -> i64 {
        let names: Vec<String> = names.as_slice().iter().map(GString::to_string).collect();
        job_id(runtime_cell::with(|rt| rt.push_tags(&self.key, &names)).flatten())
    }

    /// Deletes tag `name` on the default remote only. Label `delete remote
    /// tag`.
    #[func]
    fn delete_remote_tag(&self, name: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| rt.delete_remote_tag(&self.key, &name.to_string())).flatten(),
        )
    }

    // --- Operation log (UX.md) -------------------------------------------

    /// Reads the operation log (recording changes made outside gitbello
    /// first); `oplog_loaded` follows.
    #[func]
    fn load_oplog(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_oplog(&self.key)).flatten())
    }

    /// The log's entries, newest first (`convert::oplog_entry`); empty
    /// until `oplog_loaded`.
    #[func]
    fn oplog_entries(&self) -> Array<VarDictionary> {
        self.read(|s| {
            s.oplog()
                .map(|entries| entries.iter().map(convert::oplog_entry).collect())
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Works out what restoring to just before entry `entry` does;
    /// `restore_plan_ready(entry)` follows.
    #[func]
    fn load_restore_plan(&self, entry: i64) -> i64 {
        let Ok(entry) = u64::try_from(entry) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.load_restore_plan(&self.key, entry)).flatten())
    }

    /// The plan of the last `load_restore_plan` (`convert::restore_plan`);
    /// empty until it arrived or when it failed.
    #[func]
    fn restore_plan(&self) -> VarDictionary {
        self.read(|s| s.restore_plan().map(convert::restore_plan))
            .flatten()
            .unwrap_or_default()
    }

    /// Restores the refs to just before entry `entry` as its loaded plan
    /// says. Label `restore operation`; -1 without that plan, while it is
    /// blocked or during an operation.
    #[func]
    fn restore_operation(&self, entry: i64) -> i64 {
        let Ok(entry) = u64::try_from(entry) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.restore_operation(&self.key, entry)).flatten())
    }

    /// Takes back the newest restore (its toast's Undo). Label `undo
    /// restore`.
    #[func]
    fn undo_restore(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_restore(&self.key)).flatten())
    }

    /// Aborts the operation in progress (merge, cherry-pick, rebase, ...).
    /// Label `abort`; -1 when there is none.
    #[func]
    fn abort_operation(&self) -> i64 {
        match self.read(RepoState::operation).flatten() {
            Some(operation) => self.ref_op(RefOp::Abort(operation)),
            None => -1,
        }
    }

    // --- Merge workflows (UX.md) ---------------------------------------

    /// Works out what merging `target` (branch, remote branch, tag or commit)
    /// into HEAD would do; `merge_preview_ready(target)` follows.
    #[func]
    fn load_merge_preview(&self, target: GString) -> i64 {
        let target = target.to_string();
        job_id(runtime_cell::with(|rt| rt.load_merge_preview(&self.key, &target)).flatten())
    }

    /// See `convert::merge_preview`; empty until it arrived.
    #[func]
    fn merge_preview(&self) -> VarDictionary {
        self.read(|s| s.merge_preview().map(convert::merge_preview))
            .flatten()
            .unwrap_or_default()
    }

    /// Merges `target` into HEAD. `mode` is `default`, `no_ff`, `squash` or
    /// `ff_only`; an empty `message` means git's. With `shelve`, local
    /// changes are shelved first and restored after a clean merge. Label
    /// `merge`; conflicts fail with the `conflict` kind and leave the merge
    /// in progress.
    #[func]
    fn merge(&self, target: GString, mode: GString, message: GString, shelve: bool) -> i64 {
        let Some(mode) = MergeMode::from_id(&mode.to_string()) else {
            return -1;
        };
        let (target, message) = (target.to_string(), message.to_string());
        let message = (!message.trim().is_empty()).then_some(message);
        job_id(
            runtime_cell::with(|rt| rt.merge(&self.key, &target, mode, message, shelve)).flatten(),
        )
    }

    /// Works out what rebasing the current branch onto `target` would do,
    /// commit by commit; `rebase_check_ready(target)` follows.
    #[func]
    fn load_rebase_check(&self, target: GString) -> i64 {
        let target = target.to_string();
        job_id(runtime_cell::with(|rt| rt.load_rebase_check(&self.key, &target)).flatten())
    }

    /// See `convert::rebase_check`; empty until it arrived.
    #[func]
    fn rebase_check(&self) -> VarDictionary {
        self.read(|s| s.rebase_check().map(convert::rebase_check))
            .flatten()
            .unwrap_or_default()
    }

    /// Rebases the current branch onto `target`. With `shelve`, local
    /// changes are shelved first and restored after a clean rebase. Label
    /// `rebase`; conflicts fail with the `conflict` kind and leave the
    /// rebase in progress. A clean one can be undone (`undo_rebase`).
    #[func]
    fn rebase(&self, target: GString, shelve: bool) -> i64 {
        let target = target.to_string();
        job_id(runtime_cell::with(|rt| rt.rebase(&self.key, &target, shelve)).flatten())
    }

    /// Moves the branch back to before the rebase the undo strip offers
    /// (`undoable_commit().rebase_onto`). Label `undo rebase`.
    #[func]
    fn undo_rebase(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_rebase(&self.key)).flatten())
    }

    /// Whether history edit `action` (`reword`, `squash`, `fixup`, `drop`,
    /// `move_up`, `move_down`) can run on commit `oid` of the current
    /// branch: `{ok, reason, commits, pushed, confirm}`. `reason` (when not
    /// ok) is `no_branch`, `past_merge`, `on_base`, `too_far`, `no_parent`
    /// or `at_head`; `commits` and `pushed` count what it rewrites, and
    /// `confirm` says it should ask first. The caller checks that the
    /// commit is in HEAD (`in_head`).
    #[func]
    fn rewrite_check(&self, oid: GString, action: GString) -> VarDictionary {
        // The message does not change what can run.
        let Some(action) = RewriteAction::from_id(&action.to_string(), "-") else {
            return VarDictionary::new();
        };
        let oid = oid.to_string();
        rewrite_reach_dict(self.read(|s| s.rewrite_reach(&oid, &action)))
    }

    /// Whether commits `oids` of the current branch can go `place` commit
    /// `target` as one history edit: `above` or `below` moves them there in
    /// the order they have, `into` squashes them into it. The answer is
    /// `rewrite_check`'s; `reason` can also be `unchanged` (they are there
    /// already). The caller checks that every commit is in HEAD.
    #[func]
    fn arrange_check(
        &self,
        oids: PackedStringArray,
        place: GString,
        target: GString,
    ) -> VarDictionary {
        let Some(arrange) = arrange_of(&oids, &place, &target) else {
            return VarDictionary::new();
        };
        rewrite_reach_dict(self.read(|s| s.arrange_reach(&arrange)))
    }

    /// Where commits dropped in the gap above graph row `row` go: `{place,
    /// target, subject}` for `arrange_check`, or `{reason}`.
    #[func]
    fn arrange_gap(&self, row: i64) -> VarDictionary {
        let row = usize::try_from(row).unwrap_or(0);
        self.read(|s| match s.arrange_gap(row) {
            Ok(place) => {
                let commit = s.rewritable().and_then(|l| l.commit(place.target()));
                vdict! {
                    "place" => place.id(),
                    "target" => &gstr(place.target()),
                    "subject" => &gstr(commit.map_or("", |c| c.subject.as_str())),
                }
            }
            Err(block) => vdict! { "reason" => block.id() },
        })
        .unwrap_or_default()
    }

    /// Works out whether that edit would conflict; `arrange_check_ready`
    /// follows. -1 when it cannot run.
    #[func]
    fn load_arrange_check(&self, oids: PackedStringArray, place: GString, target: GString) -> i64 {
        let Some(arrange) = arrange_of(&oids, &place, &target) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.load_arrange_check(&self.key, arrange)).flatten())
    }

    /// What `load_arrange_check` found: `{stop, cancels_out}`, `stop` the
    /// commit that would conflict (`{oid, subject, conflicts}`, empty when
    /// none), `cancels_out` when the squashed commit would change nothing.
    /// Empty until it arrived, when it failed or once HEAD moved.
    #[func]
    fn arrange_result(
        &self,
        oids: PackedStringArray,
        place: GString,
        target: GString,
    ) -> VarDictionary {
        let Some(arrange) = arrange_of(&oids, &place, &target) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let check = s.arrange_check(&arrange)?;
            let stop = check
                .stop
                .as_ref()
                .map_or_else(VarDictionary::new, convert::rebase_stop);
            Some(vdict! { "stop" => &stop, "cancels_out" => check.cancels_out })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The suggested message for squashing `oids` into `target`:
    /// `{summary, body}`.
    #[func]
    fn squash_message(&self, oids: PackedStringArray, target: GString) -> VarDictionary {
        let Some(arrange) = arrange_of(&oids, &GString::from("into"), &target) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let (summary, body) = s.rewritable()?.squash_message(&arrange)?;
            Some(vdict! { "summary" => &gstr(&summary), "body" => &gstr(&body) })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Runs that edit; a squash takes the new message. Label and result as
    /// `rewrite_history`'s.
    #[func]
    fn arrange_history(
        &self,
        oids: PackedStringArray,
        place: GString,
        target: GString,
        summary: GString,
        body: GString,
    ) -> i64 {
        let Some(arrange) = arrange_of(&oids, &place, &target) else {
            return -1;
        };
        let message = joined_message(&summary, &body);
        job_id(runtime_cell::with(|rt| rt.arrange_history(&self.key, &arrange, &message)).flatten())
    }

    /// The messages of commit `oid` and of its parent for the reword and
    /// squash dialogs: `{summary, body, parent, parent_summary, parent_body}`
    /// (`parent`: the first parent's hash, empty for a root commit);
    /// empty when `oid` cannot be edited.
    #[func]
    fn rewrite_messages(&self, oid: GString) -> VarDictionary {
        let oid = oid.to_string();
        self.read(|s| {
            let list = s.rewritable()?;
            let i = list.index(&oid)?;
            let commit = &list.commits[i];
            let parent = list.commits.get(i + 1);
            Some(vdict! {
                "summary" => &gstr(&commit.subject),
                "body" => &gstr(&commit.body),
                "parent" => &gstr(commit.parent.as_deref().unwrap_or_default()),
                "parent_summary" => &gstr(parent.map_or("", |p| p.subject.as_str())),
                "parent_body" => &gstr(parent.map_or("", |p| p.body.as_str())),
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Runs history edit `action` on commit `oid` (see `rewrite_check`);
    /// reword and squash take the new message. Label `edit history`; a
    /// clean edit can be undone (`undoable_commit().rewrite`), conflicts
    /// fail with the `conflict` kind and leave the rebase in progress.
    #[func]
    fn rewrite_history(
        &self,
        oid: GString,
        action: GString,
        summary: GString,
        body: GString,
    ) -> i64 {
        let message = joined_message(&summary, &body);
        let Some(action) = RewriteAction::from_id(&action.to_string(), &message) else {
            return -1;
        };
        let oid = oid.to_string();
        job_id(runtime_cell::with(|rt| rt.rewrite_history(&self.key, &oid, action)).flatten())
    }

    /// See `convert::operation_info`; empty with no operation in progress.
    #[func]
    fn operation_info(&self) -> VarDictionary {
        self.read(convert::operation_info).unwrap_or_default()
    }

    /// What the commit box does: `normal`, `merge`, `cherry_pick` or `rebase`.
    #[func]
    fn commit_mode(&self) -> GString {
        self.read(|s| GString::from(s.commit_mode().id()))
            .unwrap_or_else(|| GString::from("normal"))
    }

    /// Finishes the operation once no conflict is left: commits a merge or
    /// cherry-pick with the message (git's when the summary is empty), or
    /// continues a rebase. Label `continue`; -1 when it cannot.
    #[func]
    fn continue_operation(&self, summary: GString, body: GString) -> i64 {
        let message = commit_message(&summary.to_string(), &body.to_string());
        job_id(runtime_cell::with(|rt| rt.continue_operation(&self.key, message)).flatten())
    }

    /// Skips the commit a rebase stopped at. Label `skip`.
    #[func]
    fn skip_operation(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.skip_operation(&self.key)).flatten())
    }

    /// Resolves block `block` of the conflicted file shown (`choice`:
    /// `ours`, `theirs`, `ours_theirs`, `theirs_ours`). Label `resolve
    /// conflict`; the file is staged once no block is left.
    #[func]
    fn resolve_block(&self, path: GString, block: i64, choice: GString) -> i64 {
        let (Some(choice), Ok(block)) = (
            BlockChoice::from_id(&choice.to_string()),
            usize::try_from(block),
        ) else {
            return -1;
        };
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| rt.resolve_block(&self.key, &path, block, choice)).flatten())
    }

    /// Whether a block choice can be undone.
    #[func]
    fn can_undo_block_choice(&self) -> bool {
        self.read(RepoState::can_undo_block_choice).unwrap_or(false)
    }

    /// Undoes the last block choice. Label `undo conflict choice`.
    #[func]
    fn undo_block_choice(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_block_choice(&self.key)).flatten())
    }

    /// Resolves conflicted `path` whole (`choice`: `ours`, `theirs`, `keep`
    /// or `delete`). Label `resolve conflict`.
    #[func]
    fn resolve_file(&self, path: GString, choice: GString) -> i64 {
        let Some(choice) = FileChoice::from_id(&choice.to_string()) else {
            return -1;
        };
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| rt.resolve_file(&self.key, &path, choice)).flatten())
    }

    /// Who this worktree commits as: `{loaded, missing, name, email, source}`;
    /// `source` is `repository`, `global`, `system`, `environment` or
    /// `include`, with `source_file` the included file's name.
    #[func]
    fn commit_identity(&self) -> VarDictionary {
        let Some(read) = self.read(|s| s.commit_identity().map(|i| i.cloned())) else {
            return vdict! { "loaded" => false, "missing" => false };
        };
        match read {
            None => vdict! { "loaded" => false, "missing" => false },
            Some(None) => vdict! { "loaded" => true, "missing" => true },
            Some(Some(identity)) => {
                let (source, file) = match &identity.source {
                    IdentitySource::Repository => ("repository", ""),
                    IdentitySource::Global => ("global", ""),
                    IdentitySource::System => ("system", ""),
                    IdentitySource::Environment => ("environment", ""),
                    IdentitySource::Include(file) => ("include", file.as_str()),
                };
                vdict! {
                    "loaded" => true,
                    "missing" => false,
                    "name" => &gstr(&identity.name),
                    "email" => &gstr(&identity.email),
                    "source" => source,
                    "source_file" => &gstr(file),
                }
            }
        }
    }

    /// Commit as…: this repository commits as `name` and `email`; `global`
    /// (the global identity) removes the repository's own setting instead.
    /// Label `set commit identity`.
    #[func]
    fn use_identity(&self, name: GString, email: GString, global: bool) -> i64 {
        let (name, email) = (name.to_string(), email.to_string());
        job_id(runtime_cell::with(|rt| rt.use_identity(&self.key, &name, &email, global)).flatten())
    }

    /// Brings back the conflicts of a resolved file. Label `reopen conflicts`.
    #[func]
    fn reopen_conflicts(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| rt.reopen_conflicts(&self.key, &path, false)).flatten())
    }

    /// Recreates the conflicts of `path` with the base in the markers (and
    /// shows the base). Label `reopen conflicts`.
    #[func]
    fn recreate_conflicts_with_base(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| rt.reopen_conflicts(&self.key, &path, true)).flatten())
    }

    /// Shows or hides the base of each conflict in the resolver;
    /// `diff_changed` follows.
    #[func]
    fn show_conflict_base(&self, show: bool) {
        runtime_cell::with(|rt| rt.show_conflict_base(&self.key, show));
    }

    /// See `convert::undoable_commit`.
    #[func]
    fn undoable_commit(&self) -> VarDictionary {
        self.read(convert::undoable_commit).unwrap_or_default()
    }

    /// The branch the unpushed merge into the default branch at HEAD brought
    /// in, which the undo strip offers to delete: `{branch, into,
    /// fast_forward}` (`fast_forward`: HEAD is that branch's tip, with no
    /// commit of its own), or empty.
    #[func]
    fn merged_branch(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            rt.merged_branch(&self.key).map(|m| {
                vdict! {
                    "branch" => &gstr(&m.branch),
                    "into" => &gstr(&m.into),
                    "fast_forward" => m.fast_forward,
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Undoes HEAD commit `oid` (`mode`: `keep_changes`, or `remove_merge`
    /// for a merge commit). Label `undo commit`; `commit_undone` follows.
    #[func]
    fn undo_commit(&self, oid: GString, mode: GString) -> i64 {
        let Some(mode) = UndoMode::from_id(&mode.to_string()) else {
            return -1;
        };
        let oid = oid.to_string();
        job_id(runtime_cell::with(|rt| rt.undo_commit(&self.key, &oid, mode)).flatten())
    }

    /// Cancels a running or queued job; returns whether it was found.
    #[func]
    fn cancel_job(&self, job: i64) -> bool {
        let Ok(job) = u64::try_from(job) else {
            return false;
        };
        runtime_cell::with(|rt| rt.cancel_job(job)).unwrap_or(false)
    }

    // --- Worktrees ----------------------------------------------------------

    /// Whether the worktree folder disappeared (see `missing`).
    #[func]
    fn is_missing(&self) -> bool {
        self.read(RepoState::is_missing).unwrap_or(false)
    }

    /// The main worktree (or bare repository) folder, or empty until known.
    #[func]
    fn main_worktree(&self) -> GString {
        self.read(|s| s.main_worktree().map(path_str))
            .flatten()
            .unwrap_or_default()
    }

    /// Where new tasks start (`origin/main`, ...), or empty.
    #[func]
    fn default_base(&self) -> GString {
        self.read(|s| s.default_base().map(|b| gstr(&b)))
            .flatten()
            .unwrap_or_default()
    }

    /// Folder for a new task on `branch`, from the `worktree_template` setting.
    #[func]
    fn worktree_path_for(&self, branch: GString) -> GString {
        runtime_cell::with(|rt| {
            let main = rt.repo(&self.key)?.main_worktree()?.to_path_buf();
            let template = rt.config().worktree_template.clone();
            Some(path_str(&worktree_path(
                &template,
                &main,
                &branch.to_string(),
            )))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Creates a worktree (UX.md New task) from `spec`: `{branch, start,
    /// base, upstream, path}`. `start` is `new` (create `branch` from `base`:
    /// a branch, remote branch, tag or commit), `existing` (check out local
    /// branch `branch`) or `remote` (create `branch` tracking remote branch
    /// `upstream`). A remote base is fetched first (falling back to the last
    /// fetch); a taken `path` becomes `path-2`…. The result is read with
    /// `created_worktree(job)`. Label `new task`.
    #[func]
    fn create_worktree(&self, spec: VarDictionary) -> i64 {
        let text = |key: &str| -> String {
            spec.get(key)
                .and_then(|v| v.try_to::<GString>().ok())
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        let start = match text("start").as_str() {
            "existing" => WorktreeStart::Existing,
            "remote" => WorktreeStart::Remote {
                upstream: text("upstream"),
            },
            _ => WorktreeStart::NewBranch { base: text("base") },
        };
        let request = NewWorktree {
            branch: text("branch"),
            start,
            path: PathBuf::from(text("path")),
        };
        job_id(runtime_cell::with(|rt| rt.create_worktree(&self.key, request)).flatten())
    }

    /// What create `job` made: `{path, branch, created_branch, tip, stale}`;
    /// `path` is the folder used (`-2`… when the asked one was taken) and
    /// `stale` is `{base, fetched_at, timed_out, error}` when the base could
    /// not be fetched and the last fetched one was used (`fetched_at` 0 when
    /// unknown), else empty. Empty until it finished, or when it failed.
    #[func]
    fn created_worktree(&self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            s.created_worktree(job).map(|made| {
                let stale = made
                    .stale
                    .as_ref()
                    .map_or_else(VarDictionary::new, |stale| {
                        vdict! {
                            "base" => &gstr(&stale.base),
                            "fetched_at" => stale.fetched_at.unwrap_or(0),
                            "timed_out" => stale.timed_out,
                            "error" => &gstr(&stale.error),
                        }
                    });
                vdict! {
                    "path" => &path_str(&made.path),
                    "branch" => &gstr(&made.branch),
                    "created_branch" => made.created_branch,
                    "tip" => &gstr(&made.tip),
                    "stale" => &stale,
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// What new worktrees of this repository get: `{copy, command}`
    /// (patterns of the main worktree's untracked files to copy, and a
    /// command run there); both empty without a setup.
    #[func]
    fn worktree_setup(&self) -> VarDictionary {
        let setup = runtime_cell::with(|rt| rt.worktree_setup(&self.key)).unwrap_or_default();
        let copy: PackedStringArray = setup.copy.iter().map(|p| gstr(p)).collect();
        vdict! {
            "copy" => &copy,
            "command" => &gstr(&setup.command),
        }
    }

    /// Sets this repository's worktree setup (blank patterns dropped).
    /// Returns whether it changed.
    #[func]
    fn set_worktree_setup(&self, copy: PackedStringArray, command: GString) -> bool {
        let copy: Vec<String> = copy.as_slice().iter().map(GString::to_string).collect();
        let setup = WorktreeSetup::cleaned(&copy, &command.to_string());
        runtime_cell::with(|rt| rt.set_worktree_setup(&self.key, setup)).unwrap_or(false)
    }

    /// Runs the setup in new worktree `path`; -1 without a setup. Label
    /// `worktree setup`; a failed command's error holds its output.
    #[func]
    fn run_worktree_setup(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| rt.run_worktree_setup(&self.key, &path)).flatten())
    }

    /// Restores shelf `oid` in new worktree `path` (Restore in new
    /// worktree) and drops it; undoing the create stores it back. -1 when
    /// this session did not create `path` or the shelf is unknown. Label
    /// `restore shelf in new worktree`.
    #[func]
    fn restore_shelf_in_new_worktree(&self, path: GString, oid: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        let oid = oid.to_string();
        job_id(
            runtime_cell::with(|rt| rt.restore_shelf_in_new_worktree(&self.key, &path, &oid))
                .flatten(),
        )
    }

    /// Undoes the create of new worktree `path` (see `created_worktree`):
    /// stops its setup, then deletes the worktree and the branch the create
    /// made. Fails, deleting nothing, once the worktree has changes to
    /// tracked files or its branch has new commits. A shelf restored there
    /// (`restore_shelf_in_new_worktree`) goes back on the stash first, and
    /// then only changes made since the restore refuse it. -1 when this
    /// session did not create it. Label `undo new worktree`.
    #[func]
    fn undo_new_worktree(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| rt.undo_new_worktree(&self.key, &path)).flatten())
    }

    /// Whether this session created the worktree at `path` and can undo it.
    #[func]
    fn can_undo_new_worktree(&self, path: GString) -> bool {
        let path = PathBuf::from(path.to_string());
        self.read(|s| s.can_undo_create(&path)).unwrap_or(false)
    }

    /// Whether the setup of new worktree `path` is running.
    #[func]
    fn worktree_setup_running(&self, path: GString) -> bool {
        let path = PathBuf::from(path.to_string());
        self.read(|s| s.setup_running(&path)).unwrap_or(false)
    }

    /// Checks out `branch` in a new worktree at `path`; a non-empty `start`
    /// creates the branch there first. Label `add worktree`.
    #[func]
    fn add_worktree(&self, path: GString, branch: GString, start: GString) -> i64 {
        let start = start.to_string();
        self.worktree_op(WorktreeOp::Add {
            path: PathBuf::from(path.to_string()),
            branch: branch.to_string(),
            start: (!start.is_empty()).then_some(start),
        })
    }

    /// `force` also removes one with local changes or a lock; `shelve` first
    /// puts its changes on an automatic shelf (`deleted_worktree_shelf`).
    /// Label `remove worktree`.
    #[func]
    fn remove_worktree(&self, path: GString, force: bool, shelve: bool) -> i64 {
        let removal = WorktreeRemoval {
            path: PathBuf::from(path.to_string()),
            force,
            shelve,
        };
        job_id(runtime_cell::with(|rt| rt.delete_worktree(&self.key, removal)).flatten())
    }

    /// The shelf the last delete of the worktree at `path` made, `{oid,
    /// files}`; empty when it shelved nothing.
    #[func]
    fn deleted_worktree_shelf(&self, path: GString) -> VarDictionary {
        runtime_cell::with(|rt| rt.deleted_worktree_shelf(&PathBuf::from(path.to_string())))
            .flatten()
            .map_or_else(VarDictionary::new, |shelf| {
                vdict! { "oid" => &gstr(&shelf.oid), "files" => to_i64(shelf.files) }
            })
    }

    /// What deleting linked worktree `path` loses besides its changes;
    /// arrives with `worktree_delete_info_ready(job)`. -1 when the worktree
    /// is not read yet.
    #[func]
    fn load_worktree_delete_info(&self, path: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| {
                rt.load_worktree_delete_info(&self.key, &PathBuf::from(path.to_string()))
            })
            .flatten(),
        )
    }

    /// `{path, operation, branch, unreferenced, head}`: the operation in
    /// progress there (an id as in `operation()`), the local branch it
    /// started from (a rebase's or bisect's) else "", and for a detached
    /// worktree without one the commits of its HEAD that no branch, remote
    /// branch or tag has. Empty until it arrived, or when the check failed.
    #[func]
    fn worktree_delete_info(&self) -> VarDictionary {
        self.read(|s| {
            s.worktree_delete_info().map(|info| {
                vdict! {
                    "path" => &path_str(&info.path),
                    "operation" => &gstr(convert::operation_id(info.operation)),
                    "branch" => &gstr(info.branch.as_deref().unwrap_or("")),
                    "unreferenced" => i64::from(info.unreferenced),
                    "head" => &gstr(info.head.as_deref().unwrap_or("")),
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Label `lock worktree`.
    #[func]
    fn lock_worktree(&self, path: GString, reason: GString) -> i64 {
        self.worktree_op(WorktreeOp::Lock {
            path: PathBuf::from(path.to_string()),
            reason: reason.to_string(),
        })
    }

    /// Label `unlock worktree`.
    #[func]
    fn unlock_worktree(&self, path: GString) -> i64 {
        self.worktree_op(WorktreeOp::Unlock {
            path: PathBuf::from(path.to_string()),
        })
    }

    /// Moves linked worktree `from` to `to` (`-2`… when taken); run it from
    /// another worktree's session. A program running from the folder fails
    /// it (`in_use`, command `worktree move <from>`). Label `move worktree`;
    /// `moved_worktree(job)` says where it went.
    #[func]
    fn move_worktree(&self, from: GString, to: GString) -> i64 {
        let (from, to) = (
            PathBuf::from(from.to_string()),
            PathBuf::from(to.to_string()),
        );
        job_id(runtime_cell::with(|rt| rt.move_worktree(&self.key, &from, &to)).flatten())
    }

    /// Moves the repository's newest moved worktree back (Edit → Undo);
    /// -1 when there is none. Label `undo move worktree`.
    #[func]
    fn undo_worktree_move(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_worktree_move(&self.key)).flatten())
    }

    /// `{from, to}` of the move Edit → Undo takes back, or empty.
    #[func]
    fn newest_worktree_move(&self) -> VarDictionary {
        runtime_cell::with(|rt| rt.newest_worktree_move(&self.key))
            .flatten()
            .map(|moved| moved_dict(&moved))
            .unwrap_or_default()
    }

    /// `{from, to}` of a finished move, undo or locate job, or empty.
    #[func]
    fn moved_worktree(&self, job: i64) -> VarDictionary {
        u64::try_from(job)
            .ok()
            .and_then(|job| runtime_cell::with(|rt| rt.moved_worktree(job)).flatten())
            .map(|moved| moved_dict(&moved))
            .unwrap_or_default()
    }

    /// Points missing worktree `old` at folder `picked` once it is that
    /// worktree (`git worktree repair`); else fails with `wrong_worktree`
    /// saying what it is. Label `locate worktree`.
    #[func]
    fn locate_worktree(&self, old: GString, picked: GString) -> i64 {
        let (old, picked) = (
            PathBuf::from(old.to_string()),
            PathBuf::from(picked.to_string()),
        );
        job_id(runtime_cell::with(|rt| rt.locate_worktree(&self.key, &old, &picked)).flatten())
    }

    /// Looks for what Clean up offers; `cleanup_loaded` follows, then
    /// `cleanup_sized` for each folder's size. Label `check clean up`.
    #[func]
    fn load_cleanup(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_cleanup(&self.key)).flatten())
    }

    /// Stops the scan and the measuring (the window closed).
    #[func]
    fn stop_cleanup(&self) {
        runtime_cell::with(|rt| rt.stop_cleanup(&self.key));
    }

    /// What Clean up offers, in the window's order: `{section, why, since}`
    /// (section `finished`, `idle`, `missing` or `shelves`; why `merged`,
    /// `squashed`, `upstream_gone`, `idle`, `detached`, `missing`,
    /// `branch_gone` or `old`; since Unix seconds, 0 when unknown) and the
    /// parts it has: `branch` `{name, not_in_base}`, `folder` `{path,
    /// missing, changed, conflicts, locked}`, `remote` `{name, extra}`,
    /// `shelves` `[{oid, name, files, auto}]`; `on` in each part: selected
    /// at first.
    #[func]
    fn cleanup_rows(&self) -> Array<VarDictionary> {
        self.read(|s| {
            s.cleanup_rows()
                .unwrap_or_default()
                .iter()
                .map(cleanup_row_dict)
                .collect()
        })
        .unwrap_or_default()
    }

    /// The bytes of each folder measured so far, by path.
    #[func]
    fn cleanup_sizes(&self) -> VarDictionary {
        self.read(|s| {
            let mut out = VarDictionary::new();
            for row in s.cleanup_rows().unwrap_or_default() {
                let Some(folder) = &row.folder else {
                    continue;
                };
                if let Some(bytes) = s.cleanup_size(&folder.path) {
                    out.set(
                        &path_str(&folder.path),
                        i64::try_from(bytes).unwrap_or(i64::MAX),
                    );
                }
            }
            out
        })
        .unwrap_or_default()
    }

    /// Deletes parts of the last scan's rows in one step: `folders` (paths;
    /// `changed` are those whose changes go too, with `shelve` on a shelf
    /// first), local `branches`,
    /// `remotes` (as `origin/topic`) and `shelves` (commits). `cleaned_up`
    /// says what went. Label `clean up`.
    #[func]
    fn clean_up(
        &self,
        folders: PackedStringArray,
        changed: PackedStringArray,
        branches: PackedStringArray,
        remotes: PackedStringArray,
        shelves: PackedStringArray,
        shelve: bool,
    ) -> i64 {
        let list = |names: PackedStringArray| -> Vec<String> {
            names.as_slice().iter().map(GString::to_string).collect()
        };
        let paths = |names: PackedStringArray| -> Vec<PathBuf> {
            list(names).into_iter().map(PathBuf::from).collect()
        };
        let pick = CleanupPick {
            folders: paths(folders),
            changed: paths(changed),
            branches: list(branches),
            remotes: list(remotes),
            shelves: list(shelves),
            shelve,
        };
        job_id(runtime_cell::with(|rt| rt.clean_up(&self.key, pick)).flatten())
    }

    /// What clean up `job` did, once it finished: `{branches, remotes,
    /// folders, shelves}` (the names, the shelves' count) and `failed`
    /// `[{name, error}]`, what stayed. Empty for another job.
    #[func]
    fn cleaned_up(&self, job: i64) -> VarDictionary {
        self.read(|s| {
            let done = u64::try_from(job).ok().and_then(|j| s.cleaned_up(j))?;
            let names = |list: Vec<String>| -> PackedStringArray {
                list.iter().map(|name| gstr(name)).collect()
            };
            let mut failed: Array<VarDictionary> = Array::new();
            for (name, err) in &done.failed {
                failed.push(&vdict! { "name" => &gstr(name), "error" => &error_dict(err) });
            }
            let undo = &done.undo;
            Some(vdict! {
                "branches" => &names(undo.branches.iter().map(|b| b.name.clone()).collect()),
                "remotes" => &names(undo.remotes.iter().map(|(r, _)| r.short_name()).collect()),
                "folders" => &done.folders.iter().map(|p| path_str(p)).collect::<PackedStringArray>(),
                "shelves" => to_i64(undo.shelves.len()),
                "failed" => &failed,
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Puts back what the newest clean up deleted, but for the folders.
    /// Label `undo clean up`.
    #[func]
    fn undo_cleanup(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_cleanup(&self.key)).flatten())
    }

    // --- Land -------------------------------------------------------------------

    /// What landing the linked worktree at `path` starts from: `{block}`,
    /// why it can't be landed (`not_linked`, `missing`, `detached`,
    /// `operation`, `merged`, `no_target`), or with `block` empty
    /// `{path, branch, target, remote, stacked, changed, locked}`: `target`
    /// where it lands unless picked otherwise, `remote` its pushed copy
    /// (`origin/topic`) or empty, `stacked` the branches right on it.
    #[func]
    fn land_info(&self, path: GString) -> VarDictionary {
        let path = PathBuf::from(path.to_string());
        self.read(|s| match s.land_info(&path) {
            Err(block) => vdict! { "block" => &gstr(block.id()) },
            Ok(info) => {
                let remote = info.remote.map(|r| r.short_name()).unwrap_or_default();
                vdict! {
                    "block" => "",
                    "path" => &path_str(&info.worktree),
                    "branch" => &gstr(&info.branch),
                    "target" => &gstr(&info.target),
                    "remote" => &gstr(&remote),
                    "stacked" => to_i64(info.stacked),
                    "changed" => to_i64(info.changed),
                    "locked" => info.locked,
                }
            }
        })
        .unwrap_or_default()
    }

    /// Works out what landing the worktree at `path` on local branch
    /// `target` would do: `merge_preview_ready` follows with the landing
    /// branch's full name, and `merge_preview`'s `into` is `target`.
    #[func]
    fn load_land_preview(&self, path: GString, target: GString) -> i64 {
        let (path, target) = (PathBuf::from(path.to_string()), target.to_string());
        job_id(runtime_cell::with(|rt| rt.load_land_preview(&self.key, &path, &target)).flatten())
    }

    /// Lands the worktree at `path` on local branch `target`: merges its
    /// branch there (`mode` as in `merge`; an empty `message` means git's),
    /// then deletes what `parts` names: `folder` (its changes on a shelf),
    /// `branch` (only with the folder), `remote` (its pushed copy). With
    /// `shelve`, the local changes where the merge runs go on a shelf first
    /// and come back after it. `landed` has the result. Label `land`.
    #[func]
    fn land(
        &self,
        path: GString,
        target: GString,
        mode: GString,
        message: GString,
        shelve: bool,
        parts: PackedStringArray,
    ) -> i64 {
        let Some(mode) = MergeMode::from_id(&mode.to_string()) else {
            return -1;
        };
        let has = |id: &str| parts.as_slice().iter().any(|p| *p == id);
        let spec = LandSpec {
            worktree: PathBuf::from(path.to_string()),
            target: target.to_string(),
            mode,
            message: Some(message.to_string()),
            shelve,
            folder: has("folder"),
            branch: has("branch"),
            remote: has("remote"),
        };
        job_id(runtime_cell::with(|rt| rt.land(&self.key, spec)).flatten())
    }

    /// What land `job` did, once it finished: `{branch, target, site,
    /// stopped, moved, folders, branches, remotes, failed}`: `site` the
    /// worktree the merge ran in, `stopped` `conflict`, `squash` (staged,
    /// to be committed) or empty, `moved` whether there is something to
    /// undo, the rest as in `cleaned_up`. Empty for another job.
    #[func]
    fn landed(&self, job: i64) -> VarDictionary {
        self.read(|s| {
            let done = u64::try_from(job).ok().and_then(|j| s.landed(j))?;
            let cleaned = &done.cleaned;
            let mut failed: Array<VarDictionary> = Array::new();
            for (name, err) in &cleaned.failed {
                failed.push(&vdict! { "name" => &gstr(name), "error" => &error_dict(err) });
            }
            let folders = cleaned.folders.iter().map(|p| path_str(p));
            let branches = cleaned.undo.branches.iter().map(|b| gstr(&b.name));
            let remotes = cleaned.undo.remotes.iter();
            let remotes = remotes.map(|(r, _)| gstr(&r.short_name()));
            Some(vdict! {
                "branch" => &gstr(&done.branch),
                "target" => &gstr(&done.target),
                "site" => &path_str(&done.site),
                "stopped" => &gstr(done.stopped.map_or("", |s| s.id())),
                "moved" => done.undo.is_some(),
                "folders" => &folders.collect::<PackedStringArray>(),
                "branches" => &branches.collect::<PackedStringArray>(),
                "remotes" => &remotes.collect::<PackedStringArray>(),
                "failed" => &failed,
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Takes back the newest land, but for the folder. Label `undo land`.
    #[func]
    fn undo_land(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_land(&self.key)).flatten())
    }

    // --- Changes view ---------------------------------------------------------

    /// Changed files, shown by the filter or not.
    #[func]
    fn change_count(&self) -> i64 {
        self.read(|s| to_i64(s.changes().total())).unwrap_or(0)
    }

    /// Changed files the filter shows: conflicted first, then the rest by
    /// path. The `change_*` rows below are these.
    #[func]
    fn shown_change_count(&self) -> i64 {
        self.read(|s| to_i64(s.changes().len())).unwrap_or(0)
    }

    /// Ignored files among the rows shown ("Ignored files"); they are
    /// the last rows.
    #[func]
    fn shown_ignored_count(&self) -> i64 {
        self.read(|s| to_i64(s.changes().ignored())).unwrap_or(0)
    }

    /// Shows only the changed files whose path contains `text` (any case),
    /// narrowed by `options`, the filter options turned away from their
    /// default: `included`, `excluded`, `new`, `modified`, `deleted` and
    /// `endings` (modified files whose only changes are line endings) hide
    /// those files (conflicted ones still show), and `ignored` also lists
    /// ignored files, last.
    /// Rows change at once (no signal).
    #[func]
    fn set_change_filter(&self, text: GString, options: PackedStringArray) {
        let has = |id: &str| options.as_slice().iter().any(|o| *o == id);
        let filter = ChangeFilter {
            text: text.to_string(),
            hide_included: has("included"),
            hide_excluded: has("excluded"),
            hide_new: has("new"),
            hide_modified: has("modified"),
            hide_deleted: has("deleted"),
            hide_endings: has("endings"),
            ignored: has("ignored"),
        };
        runtime_cell::with(|rt| rt.set_change_filter(&self.key, filter));
    }

    /// Rows the Changes list shows: the files, with the files Folded files
    /// groups take under their headers (closed groups hide theirs), and in
    /// tree mode folder rows (closed folders hide theirs).
    #[func]
    fn change_row_count(&self) -> i64 {
        self.read(|s| to_i64(s.changes().tree().len())).unwrap_or(0)
    }

    /// Rows `start..start + count` of the Changes list: a file is
    /// `{path, original_path, code, pick, conflicted, as_staged, folded}`
    /// (code is `M`, `A`, `D`, `R`, `?`, `U`, ...; pick is `all`, `none` or
    /// `partial`; `folded` under a group's header; `depth`, and `name` in
    /// tree mode); a group's header is `convert::folded_group_row` with the
    /// pick of its files; a folder `convert::tree_folder_row` with the pick
    /// of the files under it.
    #[func]
    fn change_rows(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let (start, count) = span(start, count);
        self.read(|s| {
            let mut rows = Array::new();
            let Some(status) = s.changes_status() else {
                return rows;
            };
            let list = s.changes().rows();
            let tree = s.changes().tree();
            for (row, entry) in tree.rows().iter().enumerate().skip(start).take(count) {
                match *entry {
                    TreeRow::Item(i) => {
                        let change = &status.changes[i];
                        let mut dict = convert::change_row(change, s);
                        if list.group_of_item(i).is_some() {
                            dict.set("folded", true);
                        }
                        convert::add_tree_keys(&mut dict, tree, row, &change.path);
                        rows.push(&dict);
                    }
                    TreeRow::Folder(f) => {
                        let folder = &tree.folders()[f];
                        let pick = s.selection().state_of(
                            folder
                                .items
                                .iter()
                                .map(|&i| status.changes[i].path.as_path()),
                        );
                        let mut dict = convert::tree_folder_row(folder);
                        dict.set("pick", pick.id());
                        rows.push(&dict);
                    }
                    TreeRow::Group(g) => {
                        let group = &list.groups()[g];
                        let pick = s.selection().state_of(
                            group
                                .items
                                .iter()
                                .map(|&i| status.changes[i].path.as_path()),
                        );
                        let mut dict = convert::folded_group_row(group);
                        dict.set("pick", pick.id());
                        rows.push(&dict);
                    }
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// `paths` as `{path, code, original_path}` with each file's change code
    /// whether or not a closed Folded files group hides its row ("" for a
    /// path not changed); for the discard form.
    #[func]
    fn change_codes(&self, paths: PackedStringArray) -> Array<VarDictionary> {
        self.read(|s| {
            let changes = s.changes_status().map_or(&[][..], |st| &st.changes);
            // Many paths (a large folder's): each found without a scan.
            let by_path: Option<HashMap<&Path, _>> =
                (paths.len() > 8).then(|| changes.iter().map(|c| (c.path.as_path(), c)).collect());
            paths
                .as_slice()
                .iter()
                .map(|path| {
                    let wanted = PathBuf::from(path.to_string());
                    let change = match &by_path {
                        Some(all) => all.get(wanted.as_path()).copied(),
                        None => changes.iter().find(|c| c.path == wanted),
                    };
                    vdict! {
                        "path" => path,
                        "code" => change.map_or("", change_code),
                        "original_path" => &change
                            .and_then(|c| c.original_path.as_deref())
                            .map_or_else(GString::new, path_str),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Paths of rows `start..start + count` ("" for a group's header and a
    /// folder; `tree_row_paths` gives their files).
    #[func]
    fn change_paths(&self, start: i64, count: i64) -> PackedStringArray {
        let (start, count) = span(start, count);
        self.read(|s| {
            let Some(status) = s.changes_status() else {
                return PackedStringArray::new();
            };
            s.changes()
                .tree()
                .rows()
                .iter()
                .skip(start)
                .take(count)
                .map(|row| match *row {
                    TreeRow::Item(i) => path_str(&status.changes[i].path),
                    TreeRow::Group(_) | TreeRow::Folder(_) => GString::new(),
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Every changed file the filter shows (folded ones included, ignored
    /// ones left out): what the list header's Shelve all and Discard all act on.
    #[func]
    fn shown_change_paths(&self) -> PackedStringArray {
        self.read(|s| {
            let Some(status) = s.changes_status() else {
                return PackedStringArray::new();
            };
            let changes = s.changes();
            let listed = changes.indices().len() - changes.ignored();
            changes.indices()[..listed]
                .iter()
                .map(|&i| path_str(&status.changes[i].path))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Row of `path`, or -1 (also while its group or folder is closed).
    #[func]
    fn change_index(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        self.read(|s| {
            let i = s.tree_item_of(TreeList::Changes, None, &path)?;
            s.changes().tree().row_of_item(i).map(to_i64)
        })
        .flatten()
        .unwrap_or(-1)
    }

    /// The Folded files group that holds `path` in Changes, open or not, or
    /// "" (no group folds it, or the filter hides it).
    #[func]
    fn change_group_of(&self, path: GString) -> GString {
        let path = PathBuf::from(path.to_string());
        self.read(|s| {
            let status = s.changes_status()?;
            let i = s
                .changes()
                .indices()
                .iter()
                .copied()
                .find(|&i| status.changes[i].path == path)?;
            s.changes().rows().group_of_item(i).map(|g| gstr(&g.name))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Paths of the checked files the filter shows (all or part picked),
    /// conflicted ones left out.
    #[func]
    fn shown_picked_paths(&self) -> PackedStringArray {
        self.read(|s| s.shown_picked_paths().iter().map(|p| path_str(p)).collect())
            .unwrap_or_default()
    }

    /// Files the next commit takes something of.
    #[func]
    fn picked_count(&self) -> i64 {
        self.read(|s| to_i64(s.picked_count())).unwrap_or(0)
    }

    /// What the next commit takes, for the commit button: `{total, picked,
    /// partly, hidden}` (files that can be picked, files picked, picked in
    /// part, picked but hidden by the filter).
    #[func]
    fn pick_summary(&self) -> VarDictionary {
        let summary = self.read(RepoState::pick_summary).unwrap_or_default();
        let mut out = VarDictionary::new();
        out.set("total", to_i64(summary.total));
        out.set("picked", to_i64(summary.picked));
        out.set("partly", to_i64(summary.partly));
        out.set("hidden", to_i64(summary.hidden));
        out
    }

    /// Includes or excludes whole files in the commit. `selection_changed`
    /// follows on the next poll. Returns whether any file had a pick.
    #[func]
    fn pick_files(&self, paths: PackedStringArray, include: bool) -> bool {
        let paths: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        runtime_cell::with(|rt| rt.pick_files(&self.key, &paths, include)).unwrap_or(false)
    }

    /// The check-all box over the files shown: `all`, `none` or `partial`.
    #[func]
    fn selection_state(&self) -> GString {
        self.read(|s| GString::from(s.shown_selection_state().id()))
            .unwrap_or_else(|| GString::from("none"))
    }

    /// Includes or excludes every file shown.
    #[func]
    fn pick_all(&self, include: bool) {
        runtime_cell::with(|rt| rt.pick_all(&self.key, include));
    }

    /// Whether lines of the selected diff can be picked.
    #[func]
    fn can_pick_lines(&self) -> bool {
        self.read(RepoState::can_pick_lines).unwrap_or(false)
    }

    /// Picks or unpicks lines of the selected diff (`diff_lines` indices; a
    /// hunk header takes its whole hunk). Returns false when its lines
    /// cannot be picked.
    #[func]
    fn pick_lines(&self, lines: PackedInt32Array, include: bool) -> bool {
        let lines: Vec<usize> = lines
            .as_slice()
            .iter()
            .filter_map(|&l| usize::try_from(l).ok())
            .collect();
        runtime_cell::with(|rt| rt.pick_lines(&self.key, &lines, include)).unwrap_or(false)
    }

    // --- Editing the working copy (docs/DIFF_VIEW.md) --------------------
    // Positions are `Vector2i(line, column)`: 0-based new-side lines and
    // display columns (tabs expanded). An edit returns the caret after it,
    // or `(-1, -1)` when nothing changed or the draft is still loading (the
    // edit waits for it; the caret then comes in `draft_status().caret`
    // with the next `diff_changed`). In the resolver the lines are the
    // conflicted file's (a row's `new` - 1), and an edit that would touch a
    // conflict block (its markers, ours, the base or theirs) changes nothing.

    /// The draft of the Changes diff's file (or the resolver's), or of a
    /// Changes All files card's: `{ready, loading, dirty, conflict, saving,
    /// can_undo, can_redo, error, caret, lines, indent_unit, diff_us,
    /// matches_git, slot, path}`. `error` is why the file cannot be edited
    /// (an English translation key, empty when it can); `caret` is
    /// `(-1, -1)` before any edit; `lines` counts the rows the diff can
    /// show; `slot` is the slot it edits (`changes` or the card's
    /// `changes#<generation>:<file>`, empty without a draft) and `path` its
    /// file. The `draft_*` edits act on it wherever it is.
    #[func]
    fn draft_status(&self) -> VarDictionary {
        self.read(|s| draft_status_dict(s, &s.draft_status(), s.draft()))
            .unwrap_or_default()
    }

    /// `draft_status` of the draft `slot` shows (`changes`, `search` or a
    /// Changes All files card's slot), whichever slot the edits act on.
    #[func]
    fn draft_status_in(&self, slot: GString) -> VarDictionary {
        let slot = self.slot(&slot);
        self.read(|s| draft_status_dict(s, &s.draft_status_in(slot), s.draft_in(slot)))
            .unwrap_or_default()
    }

    /// Whether the file shown in `slot` (`changes`, a Changes All files
    /// card's slot, `search` or `files`) can be typed in: a text file of the
    /// working copy still there (not deleted, binary or decoded), or one with
    /// unsaved edits.
    #[func]
    fn draft_editable(&self, slot: GString) -> bool {
        self.read(|s| s.draft_editable_in(parse_slot(&slot, |h| s.stream_generation(h))))
            .unwrap_or(false)
    }

    /// Aims the draft at `slot` (`changes`, or a Changes All files card's
    /// slot): true when it edits that slot's file now (read in the
    /// background; edits wait for it). False when the file cannot be
    /// edited, or another slot's draft has unsaved edits: save or discard
    /// them first. A draft elsewhere without unsaved edits moves.
    #[func]
    fn draft_begin(&self, slot: GString) -> bool {
        runtime_cell::with(|rt| {
            let slot = rt
                .repo(&self.key)
                .map(|s| parse_slot(&slot, |h| s.stream_generation(h)));
            slot.is_some_and(|slot| rt.begin_draft(&self.key, slot))
        })
        .unwrap_or(false)
    }

    /// Shows line 1 of the empty file in `slot` (`changes` or a Changes All
    /// files card's slot) to type in, in place of its card, with the edits
    /// aimed at it; false when it cannot be typed in.
    #[func]
    fn draft_edit_empty(&self, slot: GString) -> bool {
        runtime_cell::with(|rt| {
            let slot = rt
                .repo(&self.key)
                .map(|s| parse_slot(&slot, |h| s.stream_generation(h)));
            slot.is_some_and(|slot| rt.edit_empty_file(&self.key, slot))
        })
        .unwrap_or(false)
    }

    /// Replaces the text from `from` to `to` with `text`. `kind` groups undo
    /// steps: `type`, `delete`, `paste`, `cut` or `other`.
    #[func]
    fn draft_replace(
        &self,
        from: Vector2i,
        to: Vector2i,
        text: GString,
        kind: GString,
    ) -> Vector2i {
        let kind = match kind.to_string().as_str() {
            "type" => EditKind::Type,
            "delete" => EditKind::Delete,
            "paste" => EditKind::Paste,
            "cut" => EditKind::Cut,
            _ => EditKind::Other,
        };
        self.draft_edit(DraftOp::Replace {
            from: caret_in(from),
            to: caret_in(to),
            text: text.to_string(),
            kind,
        })
    }

    /// Deletes the character (or the word, `word`) before the caret, or
    /// after it (`forward`); joins lines at a line's end.
    #[func]
    fn draft_delete(&self, caret: Vector2i, forward: bool, word: bool) -> Vector2i {
        self.draft_edit(DraftOp::Delete {
            caret: caret_in(caret),
            forward,
            word,
        })
    }

    /// Moves lines `first..=last` up or down one line (Alt+Up/Down).
    #[func]
    fn draft_move_lines(&self, first: i64, last: i64, up: bool, caret: Vector2i) -> Vector2i {
        self.draft_edit(DraftOp::MoveLines {
            first: index_in(first),
            last: index_in(last),
            up,
            caret: caret_in(caret),
        })
    }

    /// Copies lines `first..=last` below themselves (Shift+Alt+Up/Down);
    /// `up` keeps the caret on the upper copy, else it moves onto the lower.
    #[func]
    fn draft_duplicate_lines(&self, first: i64, last: i64, up: bool, caret: Vector2i) -> Vector2i {
        self.draft_edit(DraftOp::DuplicateLines {
            first: index_in(first),
            last: index_in(last),
            up,
            caret: caret_in(caret),
        })
    }

    /// Deletes lines `first..=last` whole, line breaks included
    /// (Ctrl+Shift+K).
    #[func]
    fn draft_delete_lines(&self, first: i64, last: i64, caret: Vector2i) -> Vector2i {
        self.draft_edit(DraftOp::DeleteLines {
            first: index_in(first),
            last: index_in(last),
            caret: caret_in(caret),
        })
    }

    /// Indents (or outdents) lines `first..=last` one level.
    #[func]
    fn draft_indent(&self, first: i64, last: i64, outdent: bool, caret: Vector2i) -> Vector2i {
        self.draft_edit(DraftOp::Indent {
            first: index_in(first),
            last: index_in(last),
            outdent,
            caret: caret_in(caret),
        })
    }

    /// Comments lines `first..=last` in the file's language, or uncomments
    /// them when they all are comments (Toggle comment). Nothing changes in
    /// a file whose language has no comments, or when the lines of one with
    /// only block comments already hold one.
    #[func]
    fn draft_toggle_comment(&self, first: i64, last: i64, caret: Vector2i) -> Vector2i {
        self.draft_edit(DraftOp::ToggleComment {
            first: index_in(first),
            last: index_in(last),
            caret: caret_in(caret),
        })
    }

    /// Pastes whole lines (copied without a selection) as new lines below
    /// the caret's line; the caret moves onto the last pasted line.
    #[func]
    fn draft_paste_lines(&self, caret: Vector2i, text: GString) -> Vector2i {
        self.draft_edit(DraftOp::PasteLines {
            caret: caret_in(caret),
            text: text.to_string(),
        })
    }

    /// Replaces the draft's Find matches with `text` (with Regex, its
    /// groups and `\n` expanded): every one in the file's lines when `all`,
    /// else the one on draft line `line` between display columns `start`
    /// and `end`. One undo step. Returns `{replaced, skipped, caret}`:
    /// `skipped` counts Replace all's matches on removed lines, `caret` is
    /// after the last replacement (`(-1, -1)` when nothing changed).
    #[func]
    fn draft_replace_found(
        &self,
        text: GString,
        all: bool,
        line: i64,
        start: i64,
        end: i64,
        caret: Vector2i,
    ) -> VarDictionary {
        let column = |n: i64| u32::try_from(n).unwrap_or(0);
        let at = (!all).then(|| (index_in(line), column(start), column(end)));
        let outcome = runtime_cell::with(|rt| {
            rt.replace_found(&self.key, &text.to_string(), at, caret_in(caret))
        })
        .flatten();
        vdict! {
            "replaced" => to_i64(outcome.map_or(0, |o| o.replaced)),
            "skipped" => to_i64(outcome.map_or(0, |o| o.skipped)),
            "caret" => caret_out(outcome.and_then(|o| o.caret)),
        }
    }

    /// Takes back (or, `redo`, makes again) the last edit (Ctrl+Z, Ctrl+Y).
    #[func]
    fn draft_undo(&self, redo: bool) -> Vector2i {
        self.draft_edit(if redo { DraftOp::Redo } else { DraftOp::Undo })
    }

    /// The display column a caret at `column` of `line` snaps to.
    #[func]
    fn draft_snap(&self, line: i64, column: i64) -> i64 {
        self.read(|s| {
            s.draft()
                .map(|d| to_i64(d.snap(index_in(line), index_in(column))))
        })
        .flatten()
        .unwrap_or(column)
    }

    /// The display width of draft line `line`.
    #[func]
    fn draft_width(&self, line: i64) -> i64 {
        self.read(|s| s.draft().map(|d| to_i64(d.line_width(index_in(line)))))
            .flatten()
            .unwrap_or(0)
    }

    /// The caret column nearest display column `column` of draft line
    /// `line`: inside a tab the nearer of its ends, past the end the end.
    #[func]
    fn draft_nearest(&self, line: i64, column: i64) -> i64 {
        self.read(|s| {
            s.draft()
                .map(|d| to_i64(d.nearest(index_in(line), index_in(column))))
        })
        .flatten()
        .unwrap_or(column)
    }

    /// Where the caret goes one character (`word`: one word) right
    /// (`forward`) or left; -1 at the line's end or start.
    #[func]
    fn draft_step(&self, line: i64, column: i64, forward: bool, word: bool) -> i64 {
        self.read(|s| {
            s.draft()?
                .step(index_in(line), index_in(column), forward, word)
        })
        .flatten()
        .map_or(-1, to_i64)
    }

    /// The blanks draft line `line` starts with, up to display column
    /// `column`.
    #[func]
    fn draft_indent_before(&self, line: i64, column: i64) -> GString {
        self.read(|s| {
            s.draft()
                .map(|d| gstr(d.indent_before(index_in(line), index_in(column))))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The text of draft line `line`, without its ending.
    #[func]
    fn draft_line_text(&self, line: i64) -> GString {
        self.read(|s| s.draft().map(|d| gstr(d.line_text(index_in(line)))))
            .flatten()
            .unwrap_or_default()
    }

    /// The text between two positions, lines joined with `\n` (Ctrl+C).
    #[func]
    fn draft_range_text(&self, from: Vector2i, to: Vector2i) -> GString {
        self.read(|s| {
            s.draft()
                .map(|d| gstr(&d.range_text(caret_in(from), caret_in(to))))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Writes the draft to its file. Label `save file`; -1 when there is
    /// nothing to save. When the file changed on disk since the draft read
    /// it, nothing is written and `draft_status().conflict` turns on, unless
    /// `force` (Overwrite).
    #[func]
    fn save_draft(&self, force: bool) -> i64 {
        job_id(runtime_cell::with(|rt| rt.save_draft(&self.key, force)).flatten())
    }

    /// Reloads the draft from its file (Reload): unsaved edits go, as an
    /// undo step.
    #[func]
    fn reload_draft(&self) -> bool {
        runtime_cell::with(|rt| rt.reload_draft(&self.key)).unwrap_or(false)
    }

    /// Drops the draft's unsaved edits (Discard when leaving the file).
    #[func]
    fn discard_draft(&self) {
        runtime_cell::with(|rt| rt.discard_draft(&self.key));
    }

    /// The files with unsaved edits, by path: `[{path, changed_on_disk}]`
    /// (`changed_on_disk`: saving it would overwrite what it holds now).
    /// `unsaved_files_changed` says when they change.
    #[func]
    fn unsaved_files(&self) -> Array<VarDictionary> {
        self.read(|s| {
            s.unsaved_files()
                .iter()
                .map(|file| {
                    vdict! {
                        "path" => &path_str(&file.path),
                        "changed_on_disk" => file.changed_on_disk,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// The files with unsaved edits that an operation of this session would
    /// write over, this worktree's first: `[{repo, path, changed_on_disk}]`,
    /// `repo` the key of the session that has the file open (`repo_path`).
    /// `reach` says what it writes to: `worktree` (any file), `files` (those
    /// at `names`), `worktrees` (in folders `names`), `branches` (the
    /// worktrees `names` are checked out in), `stack` (those of every branch
    /// in the stack of `names[0]`, and this one), `repository` (every
    /// worktree), `shelf` (the files of shelf `names[0]`), `patch` (the
    /// checked patch's), `replace_all`, `replace_file`, `replace_line`
    /// (Search's results, index `names[0]`), `replace_stream` (All files'
    /// Replace all), `gitignore` (the one in folder `names[0]`),
    /// `undo_discard`, `undo_replace`, `undo_choice`, `undo_ignore`,
    /// `undo_rebase` (the undo strip), `undo_move` (the worktree the newest
    /// move moved), `undo_fast_forward` and `undo_restack` (job `names[0]`).
    #[func]
    fn unsaved_in_reach(&self, reach: GString, names: PackedStringArray) -> Array<VarDictionary> {
        let Some(reach) = convert::write_reach(&reach.to_string(), &names) else {
            godot_error!("unsaved_in_reach: unknown reach {reach}");
            return Array::new();
        };
        runtime_cell::with(|rt| convert::in_the_way(&rt.unsaved_in_reach(&self.key, &reach)))
            .unwrap_or_default()
    }

    /// The files with unsaved edits that the next commit takes something of
    /// (all its groups; with `group` 0 or more, that one alone).
    #[func]
    fn unsaved_in_commit(&self, group: i64) -> PackedStringArray {
        let group = u64::try_from(group).ok();
        self.read(|s| {
            s.unsaved_in_commit(group)
                .iter()
                .map(|file| path_str(&file.path))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Moves the unsaved edits here to the open session of `repo`, the same
    /// worktree found at another folder (Locate…). False when it is not open
    /// or not read yet.
    #[func]
    fn move_drafts_to(&self, repo: GString) -> bool {
        let to = PathBuf::from(repo.to_string());
        runtime_cell::with(|rt| rt.move_drafts(&self.key, &to)).unwrap_or(false)
    }

    /// Writes the unsaved edits of the files at `paths`, as one step of
    /// Edit → Undo. Label `save file`; -1 when there is nothing to write. A
    /// file that changed on disk since (unless `force`) or can't be written
    /// is left with its edits, the others are saved, and `files_left` names
    /// it. So is one typed in before its text was read, in a `files_left` of
    /// its own (also with -1): save it again once it shows.
    #[func]
    fn save_drafts(&self, paths: PackedStringArray, force: bool) -> i64 {
        let paths = path_bufs(&paths);
        job_id(runtime_cell::with(|rt| rt.save_drafts(&self.key, &paths, force)).flatten())
    }

    /// Drops the unsaved edits and the undo histories of the files at
    /// `paths`.
    #[func]
    fn discard_drafts(&self, paths: PackedStringArray) {
        let paths = path_bufs(&paths);
        runtime_cell::with(|rt| rt.discard_drafts(&self.key, &paths));
    }

    /// `reload_draft` of the file at `path`, whether a view shows it or not.
    #[func]
    fn reload_draft_of(&self, path: GString) -> bool {
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| rt.reload_draft_of(&self.key, &path)).unwrap_or(false)
    }

    /// Takes back the newest save (Edit → Undo `save`). Label `undo save`.
    #[func]
    fn undo_save(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_save(&self.key)).flatten())
    }

    /// Shows the diff of changed file `path` (against HEAD); `full` loads it
    /// past the size limit. `diff_changed` fires when it is loaded and after
    /// every reload.
    #[func]
    fn select_change(&self, path: GString, full: bool) {
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| rt.select_change(&self.key, &path, full));
    }

    /// Shows the changed side's diff of the conflict without blocks `slot`
    /// shows (`changes`, or a Changes card's slot; its info then has
    /// `conflict_bar`), or its card again.
    #[func]
    fn show_conflict_changes(&self, slot: GString, on: bool) {
        let slot = self.slot(&slot);
        runtime_cell::with(|rt| rt.show_conflict_changes(&self.key, slot, on));
    }

    /// The file the last block choice changed (what Undo choice restores),
    /// or "".
    #[func]
    fn last_block_choice_path(&self) -> GString {
        self.read(|s| s.last_block_choice_path().map(path_str))
            .flatten()
            .unwrap_or_default()
    }

    #[func]
    fn clear_diff(&self) {
        runtime_cell::with(|rt| rt.select_diff(&self.key, None, false));
    }

    /// See `convert::diff_info`: `{state, path, kind, content, notes, ...}`,
    /// plus `pickable` (lines can be picked) and `as_staged` (the file is
    /// committed exactly as staged outside gitbello).
    /// A conflicted file shows its conflicts instead: see
    /// `convert::conflict_info`, plus `edited` (it has unsaved edits, so its
    /// text shows even without blocks), or, while it shows its changed
    /// side, the diff with `conflict_bar` (see `convert::conflict_bar`).
    #[func]
    fn diff_info(&self) -> VarDictionary {
        self.read(|s| {
            if let Some(conflict) = s.conflict() {
                let mut info = convert::conflict_info(conflict, s.conflict_shows_base());
                info.set("edited", s.has_unsaved_draft());
                return info;
            }
            let mut info = convert::diff_info(s.diff());
            info.set("pickable", s.can_pick_lines());
            info.set("as_staged", s.diff_as_staged());
            if let Some(conflict) = s.conflict_bar() {
                info.set("conflict_bar", &convert::conflict_bar(conflict));
            }
            info
        })
        .unwrap_or_default()
    }

    /// Visible slice of the selected diff: `{index, kind, old, new, text,
    /// no_newline, picked}` (kind 0 = hunk header, 1 = context, 2 = added,
    /// 3 = removed; picked is `all`, `none`, `partial` or empty when lines
    /// cannot be picked). See `convert::diff_rows` for headers' expanders
    /// and the unchanged lines of open gaps (`index` -1). Of a line too long
    /// to go whole, `text` is the part in `columns` (`x` up to `y`; without
    /// any, the first ones), with `at` and `width` (`convert::set_text`).
    #[func]
    fn diff_lines(
        &self,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let query = s.find_query(FindSlot::Diff(DiffSlot::Changes));
            if let Some(conflict) = s.conflict() {
                let find = s.resolver_in(DiffSlot::Changes).and(query);
                let part = LinePart::new(columns, find);
                return Some(convert::conflict_rows(conflict, false, start, count, &part));
            }
            let part = LinePart::new(columns, query);
            let lines = convert::diff_rows(s.diff()?, false, start, count, &part);
            for mut line in lines.iter_shared() {
                mark_picked(&mut line, s.diff_picks());
            }
            Some(lines)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Side-by-side rows of a diff (`slot` is `changes` or `commit`):
    /// `{left, right}` with `diff_lines`-style lines or empty dictionaries.
    /// `diff_info().split_count` gives the number of rows.
    #[func]
    fn diff_split_rows(
        &self,
        slot: GString,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        let slot = self.slot(&slot);
        self.read(|s| {
            let part = LinePart::new(columns, s.find_query(FindSlot::Diff(slot)));
            if let Some(conflict) = s.resolver_in(slot) {
                return Some(convert::conflict_rows(conflict, true, start, count, &part));
            }
            let rows = convert::diff_rows(slot_diff(s, slot)?, true, start, count, &part);
            if slot == DiffSlot::Changes || changes_card(slot) {
                for row in rows.iter_shared() {
                    for side in ["left", "right"] {
                        if let Some(Ok(mut line)) =
                            row.get(side).map(|v| v.try_to::<VarDictionary>())
                        {
                            mark_picked(&mut line, s.line_picks(slot));
                        }
                    }
                }
            }
            Some(rows)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Where to jump from a moved line (`side` 0 left, 1 right; unified
    /// rows have one side): `{row, first, last}`, the rows of the line at
    /// the other end of the move and of that end's first and last lines, in
    /// the rows of `slot`'s diff (unified or side by side). Empty when the
    /// row's line was not moved.
    #[func]
    fn diff_moved_target(&self, slot: GString, split: bool, row: i64, side: i64) -> VarDictionary {
        let slot = self.slot(&slot);
        let Ok(row) = usize::try_from(row) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let state = slot_diff(s, slot)?;
            let (diff, layout) = (state.diff()?, state.layout());
            let line = match layout.row(split, row)? {
                gitbello_core::diff::LayoutRow::Diff(n) if split => {
                    let (left, right) = diff.split_row(n)?;
                    if side == 0 { left } else { right }?
                }
                gitbello_core::diff::LayoutRow::Diff(n) => n,
                _ => return None,
            };
            let runs = diff.moved_runs();
            let other = runs.get(runs.get(diff.moved_run(line)?)?.other)?;
            let row_of = |line: usize| {
                let index = if split {
                    diff.split_row_of(line)?
                } else {
                    line
                };
                layout.line_row(split, index).map(to_i64)
            };
            Some(vdict! {
                "row" => row_of(diff.moved_counterpart(line)?)?,
                "first" => row_of(other.first)?,
                "last" => row_of(other.first + other.count - 1)?,
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The syntax token kinds in id order, `{name, parent}`: the `syntax`
    /// triples of diff rows and the minimap palette's syntax colours use
    /// these ids.
    #[func]
    fn syntax_kinds() -> Array<VarDictionary> {
        convert::syntax_kinds()
    }

    /// Minimap rows `first_row..first_row + rows` of a diff (`slot` as for
    /// `diff_split_rows`; the resolver's file in `changes`) as RGBA8 bytes,
    /// `columns` wide and `rows * row_px` high, `char_px` per character.
    /// `palette` holds `minimap::PALETTE_LEN` colours: the row backgrounds
    /// (context, header, added, removed, ours, theirs, base, resolved), the
    /// text, the gap dashes, the veil over lines left out, the changed words
    /// of added and removed lines, then one colour per syntax token kind
    /// (`syntax_kinds()` order).
    /// Empty when there is no diff or the palette is short.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn diff_minimap_tile(
        &self,
        slot: GString,
        split: bool,
        first_row: i64,
        rows: i64,
        columns: i64,
        row_px: i64,
        char_px: i64,
        palette: PackedColorArray,
    ) -> PackedByteArray {
        let colors: Vec<Rgba> = palette.as_slice().iter().map(rgba).collect();
        let (Some(palette), Ok(first), Ok(rows), Ok(columns), Ok(row_px), Ok(char_px)) = (
            MinimapPalette::from_colors(&colors),
            usize::try_from(first_row),
            usize::try_from(rows),
            usize::try_from(columns),
            usize::try_from(row_px),
            usize::try_from(char_px),
        ) else {
            return PackedByteArray::new();
        };
        let style = MinimapStyle {
            columns: columns.min(4096),
            row_px: row_px.clamp(1, 64),
            char_px: char_px.clamp(1, 16),
            palette,
        };
        let rows = rows.min(4096);
        self.with_minimap(&slot, split, |source| {
            PackedByteArray::from(minimap::render_tile(source, first, rows, &style).as_slice())
        })
        .unwrap_or_default()
    }

    /// The marks of a whole diff in `buckets` slices from the top: one byte
    /// of flags each, 1 added, 2 removed, 4 conflict, 8 left out of the
    /// commit, 16 resolved this session, 32 moved, 64 changed (the Files
    /// view's marks). With `whole_file`, the strip spans
    /// the file: the lines collapsed gaps hide take their room.
    #[func]
    fn diff_overview(
        &self,
        slot: GString,
        split: bool,
        buckets: i64,
        whole_file: bool,
    ) -> PackedByteArray {
        let buckets = usize::try_from(buckets).unwrap_or(0).min(16_384);
        self.with_minimap(&slot, split, |source| {
            PackedByteArray::from(minimap::overview(source, buckets, whole_file).as_slice())
        })
        .unwrap_or_default()
    }

    /// Where (fractional) row `row` starts on the strip, `0..1`
    /// (`whole_file` as for `diff_overview`).
    #[func]
    fn diff_strip_position(&self, slot: GString, split: bool, row: f64, whole_file: bool) -> f64 {
        self.with_minimap(&slot, split, |source| {
            StripMap::new(source, whole_file).position(row)
        })
        .unwrap_or(0.0)
    }

    /// The (fractional) row at `fraction` of the strip and the collapsed
    /// gap there: `{row, gap}`, `gap` -1 outside one.
    #[func]
    fn diff_strip_target(
        &self,
        slot: GString,
        split: bool,
        fraction: f64,
        whole_file: bool,
    ) -> VarDictionary {
        let (row, gap) = self
            .with_minimap(&slot, split, |source| {
                StripMap::new(source, whole_file).target(fraction)
            })
            .unwrap_or((0.0, None));
        vdict! {
            "row" => row,
            "gap" => gap.and_then(|g| i64::try_from(g).ok()).unwrap_or(-1),
        }
    }

    /// Sets what `slot` (`changes`, `commit`, `compare` or `blame`)
    /// finds: `text`, with `options` `{match_case, whole_word, regex}`
    /// (bools); "" stops finding. Its rows then carry `found`, the `[start,
    /// end)` pairs of the matches in each line, and a diff reads its old
    /// file to search between the hunks (the diff's changed signal follows).
    /// Returns why a regex does not compile ("" when it does); it then finds
    /// nothing.
    #[func]
    fn set_find(&self, slot: GString, text: GString, options: VarDictionary) -> GString {
        let (query, error) = find_query(&text, &options);
        let slot = self.find_slot(&slot);
        runtime_cell::with(|rt| rt.set_find(&self.key, slot, query));
        GString::from(error.as_str())
    }

    /// The matches of `slot`'s find (`split`: its diff side by side):
    /// `{count, partial, capped}`; `partial` while lines not shown are not
    /// searched yet, `capped` past 100,000 matches. `count` -1 without a
    /// find or anything to search.
    #[func]
    fn find_info(&self, slot: GString, split: bool) -> VarDictionary {
        let found = self
            .read(|s| {
                s.with_found(
                    parse_find_slot(&slot, |h| s.stream_generation(h)),
                    split,
                    |found, _| (found.len(), found.is_partial(), found.is_capped()),
                )
            })
            .flatten();
        let (count, partial, capped) = match found {
            Some((count, partial, capped)) => (to_i64(count), partial, capped),
            None => (-1, false, false),
        };
        vdict! { "count" => count, "partial" => partial, "capped" => capped }
    }

    /// Match `index` of `slot`'s find: `{row, side, start, end, gap,
    /// offset}`, `side` 0 unified or left, 1 right. In a collapsed gap,
    /// `row` opens it and `gap` (else -1) and `offset` say where it is (see
    /// `find_reveal`). Empty when there is no such match.
    #[func]
    fn find_match(&self, slot: GString, split: bool, index: i64) -> VarDictionary {
        let Ok(index) = usize::try_from(index) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            s.with_found(
                parse_find_slot(&slot, |h| s.stream_generation(h)),
                split,
                |found, rows| {
                    let m = found.get(index)?;
                    let placed = found.locate(rows, index)?;
                    let (gap, offset) = placed
                        .gap
                        .map_or((-1, 0), |(g, o)| (to_i64(g), i64::from(o)));
                    Some(vdict! {
                        "row" => to_i64(placed.row),
                        "side" => i64::from(m.side),
                        "start" => i64::from(m.start),
                        "end" => i64::from(m.end),
                        "gap" => gap,
                        "offset" => offset,
                    })
                },
            )
            .flatten()
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The index of `slot`'s first match at or after column `column` of
    /// `row`'s `side` (`forward`), or of the last one before it, wrapping;
    /// a negative `column` starts at the row's start, the lines of a
    /// collapsed gap it opens included. -1 without matches.
    #[func]
    fn find_nearest(
        &self,
        slot: GString,
        split: bool,
        row: i64,
        side: i64,
        column: i64,
        forward: bool,
    ) -> i64 {
        let row = usize::try_from(row).unwrap_or(0);
        let side = u8::try_from(side.clamp(0, 1)).unwrap_or(0);
        let column = u32::try_from(column).ok();
        self.read(|s| {
            s.with_found(
                parse_find_slot(&slot, |h| s.stream_generation(h)),
                split,
                |found, rows| found.nearest(rows, row, side, column, forward),
            )
            .flatten()
        })
        .flatten()
        .map_or(-1, to_i64)
    }

    /// Opens gap `gap` of `slot`'s diff around the match `offset` lines
    /// into it (`find_match`); the diff's changed signal follows.
    #[func]
    fn find_reveal(&self, slot: GString, gap: i64, offset: i64) {
        let (Ok(gap), Ok(offset)) = (usize::try_from(gap), u32::try_from(offset)) else {
            return;
        };
        let slot = self.slot(&slot);
        runtime_cell::with(|rt| rt.reveal_found_line(&self.key, slot, gap, offset));
    }

    /// `slot`'s matches in `buckets` slices of the minimap strip (which
    /// spans the whole file, as `diff_overview` with `whole_file`): 1 where
    /// a slice holds one.
    #[func]
    fn find_overview(&self, slot: GString, split: bool, buckets: i64) -> PackedByteArray {
        let buckets = usize::try_from(buckets).unwrap_or(0).min(16_384);
        let Some(strip) = self.strip_map(&slot, split) else {
            return PackedByteArray::new();
        };
        self.read(|s| {
            s.with_found(
                parse_find_slot(&slot, |h| s.stream_generation(h)),
                split,
                |found, rows| {
                    PackedByteArray::from(found.overview(rows, &strip, buckets).as_slice())
                },
            )
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Where match `index` of `slot` is on the minimap strip, `0..1`; -1
    /// without it.
    #[func]
    fn find_strip_position(&self, slot: GString, split: bool, index: i64) -> f64 {
        let Ok(index) = usize::try_from(index) else {
            return -1.0;
        };
        let Some(strip) = self.strip_map(&slot, split) else {
            return -1.0;
        };
        self.read(|s| {
            s.with_found(
                parse_find_slot(&slot, |h| s.stream_generation(h)),
                split,
                |found, rows| found.strip_position(rows, &strip, index),
            )
            .flatten()
        })
        .flatten()
        .unwrap_or(-1.0)
    }

    /// The first row of the next change block after `from_row` (`forward`)
    /// or before it, wrapping past either end, in the rows of `slot`'s diff
    /// as for `diff_overview`. -1 without changes.
    #[func]
    fn diff_change_row(&self, slot: GString, split: bool, from_row: i64, forward: bool) -> i64 {
        let from = usize::try_from(from_row).unwrap_or(0);
        if slot == BLAME_SLOT {
            // The blame's blocks of changes are the focused commit's runs,
            // else the blamed version's own.
            return self
                .read(|s| {
                    let blame = s.blame()?;
                    let table = blame.table();
                    match blame.focus() {
                        Some(focus) => table.next_run_of(focus, from, forward),
                        None => table.next_own_run(from, forward),
                    }
                })
                .flatten()
                .map_or(-1, to_i64);
        }
        self.with_minimap(&slot, split, |source| {
            minimap::change_row(source, from, forward)
        })
        .flatten()
        .and_then(|row| i64::try_from(row).ok())
        .unwrap_or(-1)
    }

    // --- Compare ----------------------------------------------------

    /// Opens a comparison of `left` (any revision) with `right` (a revision,
    /// or the working copy when `working`), replacing any other; `mode` is
    /// `fork`, `exact`, `versions` (two versions of a branch, commit by
    /// commit) or "" for the default. `compare_changed` follows.
    #[func]
    fn open_compare(&self, left: GString, right: GString, working: bool, mode: GString) {
        let request = CompareRequest {
            left: left.to_string(),
            right: if working {
                CompareSide::WorkingCopy
            } else {
                CompareSide::Rev(right.to_string())
            },
            mode: CompareMode::parse(&mode.to_string()),
        };
        runtime_cell::with(|rt| rt.open_compare(&self.key, request));
    }

    /// `fork`, `exact`, `versions` or "" (the default) for the open comparison.
    #[func]
    fn set_compare_mode(&self, mode: GString) {
        let mode = CompareMode::parse(&mode.to_string());
        runtime_cell::with(|rt| rt.set_compare_mode(&self.key, mode));
    }

    #[func]
    fn reload_compare(&self) {
        runtime_cell::with(|rt| rt.reload_compare(&self.key));
    }

    #[func]
    fn close_compare(&self) {
        runtime_cell::with(|rt| rt.close_compare(&self.key));
    }

    /// See `convert::compare_info`.
    #[func]
    fn compare_info(&self) -> VarDictionary {
        self.read(|s| convert::compare_info(s.compare()))
            .unwrap_or_else(|| convert::compare_info(None))
    }

    /// Shows only the files whose path contains `text` (any case); a path in
    /// double quotes shows only the file at exactly that path.
    #[func]
    fn set_compare_filter(&self, text: GString) {
        runtime_cell::with(|rt| rt.set_compare_filter(&self.key, &text.to_string()));
    }

    /// Rows of Compare's file list (the files the filter shows, folded
    /// groups' headers, closed groups' files left out; folders in tree mode).
    #[func]
    fn compare_row_count(&self) -> i64 {
        self.read(|s| s.compare().map_or(0, |c| to_i64(c.tree().len())))
            .unwrap_or(0)
    }

    /// Rows `start..start + count` of Compare's file list: a file is
    /// `convert::compare_file_row` (with `folded` under a group's header,
    /// `depth`, and `name` in tree mode), a group's header
    /// `convert::folded_group_row`, a folder `convert::tree_folder_row`.
    #[func]
    fn compare_files(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let (start, count) = span(start, count);
        self.read(|s| {
            let mut rows = Array::new();
            let Some(compare) = s.compare() else {
                return rows;
            };
            let list = compare.rows();
            let tree = compare.tree();
            for (row, entry) in tree.rows().iter().enumerate().skip(start).take(count) {
                match *entry {
                    TreeRow::Item(i) => {
                        let Some(file) = compare.shown_file(i) else {
                            continue;
                        };
                        let mut dict = convert::compare_file_row(file);
                        if list.group_of_item(i).is_some() {
                            dict.set("folded", true);
                        }
                        convert::add_tree_keys(&mut dict, tree, row, &file.path);
                        rows.push(&dict);
                    }
                    TreeRow::Group(g) => rows.push(&convert::folded_group_row(&list.groups()[g])),
                    TreeRow::Folder(f) => rows.push(&convert::tree_folder_row(&tree.folders()[f])),
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// The row of `path` in Compare's file list, or -1 (also while its group
    /// or folder is closed).
    #[func]
    fn compare_file_index(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        self.read(|s| s.compare()?.row_of(&path))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Shows the diff of `path` in the comparison; `compare_diff_changed` follows.
    #[func]
    fn select_compare_file(&self, path: GString, full: bool) {
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| rt.select_compare_file(&self.key, Some(&path), full));
    }

    /// Commits only on one side, rows `start..start + count`, the right
    /// side's first (`convert::compare_commit_row`); in Versions mode the
    /// pairs, newest first, each row with its pair (`convert::add_pair`).
    #[func]
    fn compare_commits(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let mut rows = Array::new();
            if let Some(compare) = s.compare() {
                let end = start.saturating_add(count).min(compare.commit_count());
                for index in start..end {
                    if let Some(commit) = compare.commit(index) {
                        let mut row = convert::compare_commit_row(commit, s.labels(&commit.oid));
                        let pair = compare.comparison().and_then(|c| c.pairs.get(index));
                        if let Some(pair) = pair {
                            convert::add_pair(&mut row, pair);
                        }
                        rows.push(&row);
                    }
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// The details of the commit the comparison is narrowed to, shaped as
    /// `commit_info` (empty until they load).
    #[func]
    fn compare_focus_details(&self) -> VarDictionary {
        self.read(|s| {
            let commit = s.compare()?.focus_details()?;
            let mut info = convert::commit_info(commit);
            info.set("refs", &convert::labels(s.labels(&commit.oid)));
            Some(info)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The row of commit `oid` among `compare_commits`, or -1.
    #[func]
    fn compare_commit_index(&self, oid: GString) -> i64 {
        let oid = oid.to_string();
        self.read(|s| s.compare()?.commit_index(&oid))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Narrows the files to commit `oid`'s own ("" for the whole
    /// comparison again); `compare_changed` follows.
    #[func]
    fn focus_compare_commit(&self, oid: GString) {
        let oid = oid.to_string();
        let oid = (!oid.is_empty()).then_some(oid);
        runtime_cell::with(|rt| rt.focus_compare_commit(&self.key, oid.as_deref()));
    }

    /// Writes `paths` as the `left` or `right` side has them into the
    /// working copy, backed up for `undo_discard`. Label `restore from
    /// revision`; -1 when that side is the working copy.
    #[func]
    fn restore_compare_files(&self, paths: PackedStringArray, side: GString) -> i64 {
        let paths = path_list(&paths);
        let side = if side == "left" {
            OnlyOn::Left
        } else {
            OnlyOn::Right
        };
        job_id(runtime_cell::with(|rt| rt.restore_compare_files(&self.key, &paths, side)).flatten())
    }

    /// Saves what Compare shows as a patch to file `out`: `what` `all` (All
    /// changes) or `file` (`paths` of the shown comparison: a file, or a
    /// folder's files). Label `save patch`; -1 when there is nothing to save.
    #[func]
    fn save_compare_patch(&self, what: GString, paths: PackedStringArray, out: GString) -> i64 {
        let what = if what == "file" {
            ComparePatch::Files(path_list(&paths))
        } else {
            ComparePatch::All
        };
        let out = PathBuf::from(out.to_string());
        job_id(runtime_cell::with(|rt| rt.save_compare_patch(&self.key, what, out)).flatten())
    }

    /// Saves commits `oids` (in that order) as `git format-patch` mails to
    /// file `out`. Label `save patch`; -1 without commits. A merge commit
    /// fails the job.
    #[func]
    fn save_commits_patch(&self, oids: PackedStringArray, out: GString) -> i64 {
        let source = PatchSource::Commits(oids.as_slice().iter().map(|o| o.to_string()).collect());
        let out = PathBuf::from(out.to_string());
        job_id(runtime_cell::with(|rt| rt.save_patch(&self.key, source, out)).flatten())
    }

    #[func]
    fn clear_compare_diff(&self) {
        runtime_cell::with(|rt| rt.select_compare_file(&self.key, None, false));
    }

    /// Like `diff_info`, for the compare file diff.
    #[func]
    fn compare_diff_info(&self) -> VarDictionary {
        self.read(|s| convert::diff_info(s.compare_diff()))
            .unwrap_or_default()
    }

    /// Like `diff_lines`, for the compare file diff.
    #[func]
    fn compare_diff_lines(
        &self,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let find = s.find_query(FindSlot::Diff(DiffSlot::Compare));
            let part = LinePart::new(columns, find);
            Some(convert::diff_rows(
                s.compare_diff()?,
                false,
                start,
                count,
                &part,
            ))
        })
        .flatten()
        .unwrap_or_default()
    }

    // --- File history ------------------------------------------------

    /// Opens the history of `path` (repository-relative), replacing any
    /// other. `start` is the revision it is read from, or "" for HEAD,
    /// which the history then follows; `start_name` is what the view calls
    /// a fixed start. `file_history_changed` follows, again as rows arrive.
    #[func]
    fn open_file_history(&self, path: GString, start: GString, start_name: GString) {
        let start = start.to_string();
        let request = FileHistoryRequest {
            path: PathBuf::from(path.to_string()),
            start: (!start.is_empty()).then_some(start),
            start_name: start_name.to_string(),
        };
        runtime_cell::with(|rt| rt.open_file_history(&self.key, request));
    }

    #[func]
    fn close_file_history(&self) {
        runtime_cell::with(|rt| rt.close_file_history(&self.key));
    }

    /// See `convert::file_history_info`.
    #[func]
    fn file_history_info(&self) -> VarDictionary {
        self.read(|s| convert::file_history_info(s.file_history(), s.file_history_working()))
            .unwrap_or_else(|| convert::file_history_info(None, None))
    }

    /// Shows only the commits whose subject, author, co-authors or hash
    /// (from its start) contain `text`, any case; "" shows them all. The
    /// Uncommitted changes row hides while a filter is on.
    /// `file_history_changed` follows.
    #[func]
    fn set_file_history_filter(&self, text: GString) {
        runtime_cell::with(|rt| rt.set_file_history_filter(&self.key, &text.to_string()));
    }

    /// The versions the filter shows, `start..start + count`, newest first
    /// (`convert::file_version_row`). The Uncommitted changes row is not
    /// among them (`file_history_info`'s `has_working`).
    #[func]
    fn file_history_rows(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let mut rows = Array::new();
            if let Some(history) = s.file_history() {
                for version in history.rows(start, count) {
                    rows.push(&convert::file_version_row(&version, s.labels(&version.oid)));
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// The row of commit `oid` among `file_history_rows`, or -1.
    #[func]
    fn file_history_index(&self, oid: GString) -> i64 {
        let oid = oid.to_string();
        self.read(|s| s.file_history()?.index_of(&oid))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Selects the file in commit `oid`, or the uncommitted changes for ""
    /// (`file_version_path`, Open version); the commit's details follow as
    /// `file_history_changed` (`file_version_details`). No diff is loaded.
    #[func]
    fn select_file_version(&self, oid: GString) {
        let oid = oid.to_string();
        let selection = if oid.is_empty() {
            FileSelection::Working
        } else {
            FileSelection::Version(oid)
        };
        runtime_cell::with(|rt| rt.select_file_version(&self.key, Some(selection)));
    }

    #[func]
    fn clear_file_version(&self) {
        runtime_cell::with(|rt| rt.select_file_version(&self.key, None));
    }

    /// The selected file history version's file (worktree-relative), as
    /// that commit names it; "" with none selected.
    #[func]
    fn file_version_path(&self) -> GString {
        self.read(|s| s.file_version_target().map(|t| convert::path_str(&t.path)))
            .flatten()
            .unwrap_or_default()
    }

    /// The selected version's commit, shaped as `commit_info` plus `refs`
    /// (empty until it loads, and for the uncommitted changes).
    #[func]
    fn file_version_details(&self) -> VarDictionary {
        self.read(|s| {
            let commit = s.file_history()?.details()?;
            let mut info = convert::commit_info(commit);
            info.set("refs", &convert::labels(s.labels(&commit.oid)));
            Some(info)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Writes the file as commit `oid` has it into the working copy, under
    /// the name the history was opened with, backed up for `undo_discard`.
    /// Label `restore from revision`; -1 when that commit deleted the file.
    #[func]
    fn restore_file_version(&self, oid: GString) -> i64 {
        let oid = oid.to_string();
        job_id(runtime_cell::with(|rt| rt.restore_file_version(&self.key, &oid)).flatten())
    }

    // --- Search in repo ----------------------------------------------

    /// Searches the files for `text` (`git grep`), with `options`: `{rev
    /// (the version to search: "" for the working copy, a branch or tag by
    /// its full name, followed as it moves, or a commit), match_case,
    /// regex, whole_word, ignored (ignored files too; untracked ones are
    /// always searched), context (lines shown around each match, 0 to
    /// `MAX_CONTEXT`), paths (the path chips' tokens, `path:src/` or
    /// `-path:tests/`)}`. An empty text clears
    /// the results; the same search again does nothing. `repo_search_changed`
    /// follows, again as lines arrive.
    #[func]
    fn search_repo(&self, text: GString, options: VarDictionary) {
        let flag =
            |name: &str| options.get(name).and_then(|v| v.try_to::<bool>().ok()) == Some(true);
        let string = |name: &str| {
            options
                .get(name)
                .and_then(|v| v.try_to::<GString>().ok())
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        let rev = string("rev");
        let query = SearchQuery {
            text: text.to_string(),
            match_case: flag("match_case"),
            regex: flag("regex"),
            whole_word: flag("whole_word"),
            ignored: flag("ignored"),
            context: options
                .get("context")
                .and_then(|v| v.try_to::<i64>().ok())
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            paths: options
                .get("paths")
                .and_then(|v| v.try_to::<PackedStringArray>().ok())
                .map(|tokens| {
                    tokens
                        .as_slice()
                        .iter()
                        .filter_map(|t| PathFilter::from_token(&t.to_string()))
                        .collect()
                })
                .unwrap_or_default(),
            rev: (!rev.is_empty()).then_some(rev),
            names: flag("names"),
            anywhere: Vec::new(),
        };
        runtime_cell::with(|rt| rt.search_repo(&self.key, query));
    }

    /// Ends the search.
    #[func]
    fn close_repo_search(&self) {
        runtime_cell::with(|rt| rt.close_search(&self.key));
    }

    /// See `convert::search_info`.
    #[func]
    fn repo_search_info(&self) -> VarDictionary {
        self.read(|s| convert::search_info(s.repo_search()))
            .unwrap_or_else(|| convert::search_info(None))
    }

    /// See `convert::search_rows`.
    #[func]
    fn repo_search_rows(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| Some(convert::search_rows(s, s.repo_search()?, start, count)))
            .flatten()
            .unwrap_or_default()
    }

    /// Selects matching line `line` (its index among the results, -1 for
    /// none) and previews its file. `repo_search_changed` follows.
    #[func]
    fn repo_search_select(&self, line: i64) {
        let line = usize::try_from(line).ok();
        runtime_cell::with(|rt| rt.select_search_line(&self.key, line));
    }

    /// Selects the name of file `file` (its index among the results, -1
    /// for none), a file whose name matches, and previews it.
    /// `repo_search_changed` follows.
    #[func]
    fn repo_search_select_name(&self, file: i64) {
        let file = usize::try_from(file).ok();
        runtime_cell::with(|rt| rt.select_search_name(&self.key, file));
    }

    /// Selects the matching line of `path` nearest to line `number`
    /// (1-based; 0 for the file's name when it matches) once the results
    /// list that file (a search restored at
    /// launch), else the first line. `repo_search_changed` follows.
    #[func]
    fn repo_search_select_match(&self, path: GString, number: i64) {
        let Ok(number) = u32::try_from(number) else {
            return;
        };
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| rt.select_search_match(&self.key, path, number));
    }

    /// Selects the next match (or the one before): a matching line, or a
    /// file's header when its name matches, wrapping, and opens a line's
    /// file when folded; returns its row, -1 without matches.
    #[func]
    fn repo_search_step(&self, forward: bool) -> i64 {
        runtime_cell::with(|rt| {
            rt.step_search(&self.key, forward)?;
            rt.repo(&self.key)?.repo_search()?.selected_row()
        })
        .flatten()
        .map_or(-1, to_i64)
    }

    /// The row of matching line `line`, -1 when its file is folded.
    #[func]
    fn repo_search_row_of_line(&self, line: i64) -> i64 {
        let Ok(line) = usize::try_from(line) else {
            return -1;
        };
        self.read(|s| s.repo_search()?.row_of_line(line))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// The row of file `file`'s header, -1 when there is none.
    #[func]
    fn repo_search_row_of_file(&self, file: i64) -> i64 {
        let Ok(file) = usize::try_from(file) else {
            return -1;
        };
        self.read(|s| s.repo_search()?.row_of_file(file))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Folds (hides the lines of) or opens the files at `paths`.
    #[func]
    fn repo_search_fold(&self, paths: PackedStringArray, folded: bool) {
        let paths: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        runtime_cell::with(|rt| rt.fold_search_files(&self.key, &paths, folded));
    }

    /// Folds or opens every file of the results.
    #[func]
    fn repo_search_fold_all(&self, folded: bool) {
        runtime_cell::with(|rt| rt.fold_all_search_files(&self.key, folded));
    }

    /// The search's results as text for the clipboard: `kind` "lines"
    /// (`path:line: text` each) or "paths" (each file once), paths relative
    /// to the root. `{text, count (entries), capped (the search stopped at
    /// its cap)}`; count 0 without results.
    #[func]
    fn repo_search_text(&self, kind: GString) -> VarDictionary {
        let kind = if kind == "paths" {
            ResultsText::Paths
        } else {
            ResultsText::Lines
        };
        let (text, count, capped) = self
            .read(|s| {
                let results = s.repo_search()?.results()?;
                let (text, count) = results.to_text(kind);
                Some((text, count, results.is_capped()))
            })
            .flatten()
            .unwrap_or_default();
        vdict! {
            "text" => text.as_str(),
            "count" => i64::try_from(count).unwrap_or(i64::MAX),
            "capped" => capped,
        }
    }

    /// See `convert::search_preview_info`.
    #[func]
    fn repo_search_preview_info(&self) -> VarDictionary {
        self.read(|s| convert::search_preview_info(Some(s)))
            .unwrap_or_else(|| convert::search_preview_info(None))
    }

    /// See `convert::search_preview_lines`.
    #[func]
    fn repo_search_preview_lines(
        &self,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            Some(convert::search_preview_lines(
                s,
                s.repo_search()?,
                start,
                count,
                &LinePart::new(columns, s.find_query(FindSlot::Diff(DiffSlot::Search))),
            ))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The search's matches in `buckets` slices of the previewed file's
    /// lines: 1 where a slice holds one (the find bar's are
    /// `find_overview("search", …)`).
    #[func]
    fn repo_search_preview_marks(&self, buckets: i64) -> PackedByteArray {
        let buckets = usize::try_from(buckets).unwrap_or(0).min(16_384);
        self.read(|s| PackedByteArray::from(s.search_preview_marks(buckets).as_slice()))
            .unwrap_or_default()
    }

    /// Shows each listed match with what `text` replaces it with (Find in
    /// file's rules) beside it, in the rows and the preview (`on`), or
    /// stops (`on` false). The rows read it when fetched again.
    #[func]
    fn repo_search_set_replace(&self, text: GString, on: bool) {
        let text = on.then(|| text.to_string());
        runtime_cell::with(|rt| rt.set_search_replace(&self.key, text));
    }

    /// Replaces the listed matches of a working copy's search with `text`:
    /// `scope` "all", "file" (file `index`) or "line" (matching line
    /// `index`). Label `replace in files`; -1 when there is nothing to
    /// replace or the search is of a commit. `search_replaced(job)` says
    /// what it did once it finished.
    #[func]
    fn repo_search_replace(&self, scope: GString, index: i64, text: GString) -> i64 {
        let index = usize::try_from(index).unwrap_or(0);
        let scope = match scope.to_string().as_str() {
            "file" => ReplaceScope::File(index),
            "line" => ReplaceScope::Line(index),
            _ => ReplaceScope::All,
        };
        let text = text.to_string();
        job_id(runtime_cell::with(|rt| rt.replace_search(&self.key, scope, &text)).flatten())
    }

    /// Replace all in Changes' All files mode: every match the stream's
    /// Find counted so far replaced with `text` in its cards' files, on
    /// disk (lines inside conflict markers left), as one Edit → Undo step.
    /// Label `replace in files`; -1 without counted matches or while a
    /// draft has unsaved edits. `search_replaced(job)` says what it did.
    #[func]
    fn stream_replace_all(&self, text: GString) -> i64 {
        let text = text.to_string();
        job_id(runtime_cell::with(|rt| rt.replace_stream_find(&self.key, &text)).flatten())
    }

    /// Takes back the newest replace (Edit → Undo). Label `undo replace in
    /// files`; -1 when there is none.
    #[func]
    fn undo_search_replace(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_search_replace(&self.key)).flatten())
    }

    /// What replace or undo job `job` did: `{kind "replaced", replaced,
    /// files, changed, not_text, removed, in_blocks}` (paths of the files
    /// left; All files mode's matches left on removed lines and in conflict
    /// blocks) or `{kind "undone", restored, left}`; empty until it
    /// finished.
    #[func]
    fn search_replaced(&self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        self.read(|s| s.search_replaced(job).map(convert::replace_summary))
            .flatten()
            .unwrap_or_default()
    }

    // --- Files view (docs/FILES_VIEW.md) ------------------------------

    /// The Files view started or stopped showing: its files are only listed
    /// and read (again) while it shows.
    #[func]
    fn files_set_visible(&self, visible: bool) {
        runtime_cell::with(|rt| rt.set_files_visible(&self.key, visible));
    }

    /// Forgets the Files view's version, tree and tabs (`files_state` first
    /// to keep them).
    #[func]
    fn files_close(&self) {
        runtime_cell::with(|rt| rt.close_files(&self.key));
    }

    /// See `convert::files_info`.
    #[func]
    fn files_info(&self) -> VarDictionary {
        self.read(|s| convert::files_info(s.files_view()))
            .unwrap_or_else(|| convert::files_info(None))
    }

    /// Shows version `spec`: "" for the working copy, a branch or tag (by
    /// its full or short name; followed as it moves), `shelf:<oid>` (the
    /// worktree as that shelf has it) or anything git resolves to a commit. `files_view_changed` follows, or
    /// `files_version_failed`.
    #[func]
    fn files_set_version(&self, spec: GString) {
        runtime_cell::with(|rt| rt.set_files_version(&self.key, &spec.to_string()));
    }

    /// Whether the Files view shows what `spec` asks for, a commit also when
    /// it is the one of the branch or tag shown, or will once a restored
    /// state's version is known; false while another version is being
    /// resolved.
    #[func]
    fn files_shows(&self, spec: GString) -> bool {
        let spec = spec.to_string();
        self.read(|s| match s.files_view() {
            Some(files) => files.shows(&spec),
            None => Version::default().is(&spec),
        })
        .unwrap_or(false)
    }

    /// Opens the file at `path`: its tab when it has one, else the preview
    /// tab, or a tab that stays (`keep`; also makes its preview tab stay).
    /// `files_view_changed` and `files_file_changed` follow.
    #[func]
    fn files_open(&self, path: GString, keep: bool) {
        runtime_cell::with(|rt| rt.open_in_files(&self.key, &path.to_string(), keep));
    }

    /// `files_set_version` and `files_open` in one step: the file is only
    /// read in version `spec`, and not opened when that isn't there.
    #[func]
    fn files_open_at(&self, spec: GString, path: GString, keep: bool) {
        let (spec, path) = (spec.to_string(), path.to_string());
        runtime_cell::with(|rt| rt.open_in_files_at(&self.key, &spec, &path, keep));
    }

    /// The open files in the order of their tabs: `{id, path, preview,
    /// current, view}`, `view` as set with `files_set_tab_view`.
    #[func]
    fn files_tabs(&self) -> Array<VarDictionary> {
        self.read(|s| s.files_view().map(convert::files_tabs))
            .flatten()
            .unwrap_or_default()
    }

    #[func]
    fn files_select_tab(&self, id: i64) {
        self.files_tab(id, |rt, tab| rt.select_files_tab(&self.key, tab));
    }

    /// Selects the next tab, or the one before, around the row's end.
    #[func]
    fn files_step_tab(&self, forward: bool) {
        runtime_cell::with(|rt| rt.step_files_tab(&self.key, forward));
    }

    /// Makes a preview tab stay.
    #[func]
    fn files_keep_tab(&self, id: i64) {
        self.files_tab(id, |rt, tab| rt.keep_files_tab(&self.key, tab));
    }

    /// Closes a tab; when it is the current one, the last one looked at
    /// before it shows.
    #[func]
    fn files_close_tab(&self, id: i64) {
        self.files_tab(id, |rt, tab| rt.close_files_tab(&self.key, tab));
    }

    /// Moves a tab to index `to` of the row.
    #[func]
    fn files_move_tab(&self, id: i64, to: i64) {
        let to = usize::try_from(to).unwrap_or(0);
        self.files_tab(id, |rt, tab| rt.move_files_tab(&self.key, tab, to));
    }

    /// Keeps `view` (a text of the UI's, such as the scroll position) with a
    /// tab, also in `files_state`. No signal follows.
    #[func]
    fn files_set_tab_view(&self, id: i64, view: GString) {
        let view = view.to_string();
        self.files_tab(id, |rt, tab| rt.set_files_tab_view(&self.key, tab, &view));
    }

    /// See `convert::files_changes`.
    #[func]
    fn files_changes(&self) -> VarDictionary {
        self.read(|s| convert::files_changes(s.files_view()))
            .unwrap_or_else(|| convert::files_changes(None))
    }

    /// The change that line `line` (from 0) of the Files view's text stands
    /// for, lines removed beside it included; -1 for none.
    #[func]
    fn files_change_at(&self, line: i64) -> i64 {
        let Ok(line) = usize::try_from(line) else {
            return -1;
        };
        self.read(|s| s.files_view()?.changes()?.marks(line).any())
            .flatten()
            .map_or(-1, to_i64)
    }

    /// The line (from 0) that change `index` is gone to at, -1 without it.
    #[func]
    fn files_change_line(&self, index: i64) -> i64 {
        let Ok(index) = usize::try_from(index) else {
            return -1;
        };
        self.read(|s| s.files_view()?.changes()?.line_of(index))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Opens change `index` (its old lines show above the new ones), or with
    /// -1 closes the open one; whether that is new. The rows are others at
    /// once; `files_file_changed` follows.
    #[func]
    fn files_open_change(&self, index: i64) -> bool {
        let index = usize::try_from(index).ok();
        runtime_cell::with(|rt| rt.open_file_change(&self.key, index)).unwrap_or(false)
    }

    /// Goes to the change after line `from` (from 0; -1: after the one last
    /// gone to), or before it, wrapping; an open change moves along. Returns
    /// its index, -1 without changes.
    #[func]
    fn files_step_change(&self, from: i64, forward: bool) -> i64 {
        let from = usize::try_from(from).ok();
        runtime_cell::with(|rt| rt.step_file_change(&self.key, from, forward))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// The open change's old lines, as copied.
    #[func]
    fn files_old_text(&self) -> GString {
        self.read(|s| Some(gstr(&s.files_view()?.changes()?.open_text())))
            .flatten()
            .unwrap_or_default()
    }

    /// Puts change `index` back to the last commit's lines: one undo step of
    /// the text. The caret after it, as for `draft_replace`.
    #[func]
    fn files_discard_change(&self, index: i64, caret: Vector2i) -> Vector2i {
        let Ok(index) = usize::try_from(index) else {
            return caret_out(None);
        };
        caret_out(
            runtime_cell::with(|rt| rt.put_back_file_change(&self.key, index, caret_in(caret)))
                .flatten(),
        )
    }

    /// Reads the current file although it is `too_large`.
    #[func]
    fn files_load_anyway(&self) {
        runtime_cell::with(|rt| rt.load_file_anyway(&self.key));
    }

    /// The version, tabs and open folders as one text to save; "" with
    /// nothing to keep (never shown, closed, or no tab, version or open folder).
    #[func]
    fn files_state(&self) -> GString {
        let state = runtime_cell::with(|rt| rt.files_state(&self.key)).flatten();
        gstr(state.as_deref().unwrap_or_default())
    }

    /// Takes back a `files_state`. The tabs show at once; when the version
    /// is gone, `files_version_lost` follows.
    #[func]
    fn files_restore(&self, state: GString) {
        runtime_cell::with(|rt| rt.restore_files(&self.key, &state.to_string()));
    }

    /// See `convert::files_tree_info`.
    #[func]
    fn files_tree_info(&self) -> VarDictionary {
        self.read(|s| convert::files_tree_info(s.files_view()))
            .unwrap_or_else(|| convert::files_tree_info(None))
    }

    /// See `convert::files_tree_rows`.
    #[func]
    fn files_tree_rows(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| Some(convert::files_tree_rows(s.files_view()?, start, count)))
            .flatten()
            .unwrap_or_default()
    }

    /// The row of the file or folder at `path`, -1 when none shows it.
    #[func]
    fn files_tree_row_of(&self, path: GString) -> i64 {
        let path = path.to_string();
        self.read(|s| s.files_view()?.row_of(&path))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Whether the version shown has no file at `path`; false while that is
    /// not known (`FilesView::lacks`).
    #[func]
    fn files_lacks(&self, path: GString) -> bool {
        let path = path.to_string();
        self.read(|s| s.files_view().is_some_and(|f| f.lacks(&path)))
            .unwrap_or_default()
    }

    /// The row that stands for the file or folder `path` (`src/app` or
    /// `src/app/`): its own, that of the folder joined with it, or the nearest
    /// folder over it that shows; -1 for none.
    #[func]
    fn files_tree_row_showing(&self, path: GString) -> i64 {
        let path = path.to_string();
        self.read(|s| s.files_view()?.row_showing(&path))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// The row of the folder that row `row` is in, -1 at the top.
    #[func]
    fn files_tree_parent(&self, row: i64) -> i64 {
        let Ok(row) = usize::try_from(row) else {
            return -1;
        };
        self.read(|s| s.files_view()?.parent_row(row))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Opens or closes the folder row `path`. `files_tree_changed` follows.
    #[func]
    fn files_tree_set_open(&self, path: GString, open: bool) {
        runtime_cell::with(|rt| rt.open_files_folder(&self.key, &path.to_string(), open));
    }

    /// Closes every folder. `files_tree_changed` follows.
    #[func]
    fn files_tree_collapse_all(&self) {
        runtime_cell::with(|rt| rt.close_files_folders(&self.key));
    }

    /// Opens the folders holding `path` (then `files_tree_row_of`).
    #[func]
    fn files_tree_reveal(&self, path: GString) {
        runtime_cell::with(|rt| rt.reveal_in_files(&self.key, &path.to_string()));
    }

    /// Shows only the files whose path holds `text`, ignoring case, with
    /// their folders open; "" for all. `files_tree_changed` follows.
    #[func]
    fn files_set_filter(&self, text: GString) {
        runtime_cell::with(|rt| rt.set_files_filter(&self.key, &text.to_string()));
    }

    // --- Blame --------------------------------------------------------

    /// Blames the open file history's file as version `oid` has it (the
    /// working copy for ""), with `git blame`'s `-w` as asked and `follow`
    /// ("off", "file" for `-M`, "files" for `-C`), skipping the
    /// repository's skipped commits. `blame_changed` follows, again as
    /// lines arrive. The same blame is kept; a version without the file
    /// closes the blame.
    #[func]
    fn blame_file_version(&self, oid: GString, ignore_whitespace: bool, follow: GString) {
        let oid = oid.to_string();
        let selection = if oid.is_empty() {
            FileSelection::Working
        } else {
            FileSelection::Version(oid)
        };
        let options = BlameOptions {
            ignore_whitespace,
            follow: BlameFollow::from_id(&follow.to_string()).unwrap_or_default(),
        };
        runtime_cell::with(|rt| rt.blame_file_version(&self.key, &selection, options));
    }

    /// Skips commit `oid` (a full hash) in every blame of the repository,
    /// or takes it back (`skip` false); saved in its git dir, and the open
    /// blames run again (`blame_changed`). Label `skip blame commit`; -1
    /// when nothing is blamed here.
    #[func]
    fn skip_blame_commit(&self, oid: GString, skip: bool) -> i64 {
        let oid = oid.to_string();
        job_id(runtime_cell::with(|rt| rt.set_blame_skip(&self.key, &oid, skip)).flatten())
    }

    /// Drops the repository's own skips and keeps: blame skips what its
    /// ignore files name again. Label `skip blame commit`.
    #[func]
    fn clear_blame_skips(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.clear_blame_skips(&self.key)).flatten())
    }

    /// Reads, for the panel of `view`, the commits that changed lines `from`
    /// to `to` (numbered from 1, both included) of `path` as `source` has them: "" the working
    /// copy (its uncommitted changes to them first), ":index" the index
    /// (carried to the working copy's lines first), else a commit's full
    /// hash (the file's name there). Merges and the commits blame skips are
    /// left out. `line_history_changed` follows, also whenever edits, commits
    /// or checkouts change the rows of the working copy's lines; false when nothing was
    /// asked (bad lines, or the same lines already read).
    #[func]
    fn open_line_history(
        &self,
        view: GString,
        path: GString,
        source: GString,
        from: i64,
        to: i64,
    ) -> bool {
        use gitbello_core::line_log::{LineRange, LineSource};
        let line = |n: i64| u32::try_from(n).unwrap_or(0);
        let Some(range) = LineRange::new(line(from), line(to)) else {
            return false;
        };
        let source = match source.to_string().as_str() {
            "" => LineSource::Working,
            ":index" => LineSource::Index,
            oid => LineSource::Commit(oid.to_owned()),
        };
        let path = PathBuf::from(path.to_string());
        let view = view.to_string();
        runtime_cell::with(|rt| rt.open_line_history(&self.key, &view, path, source, range))
            .flatten()
            .is_some()
    }

    /// Ends the line history of `view`; its read is cancelled.
    #[func]
    fn close_line_history(&self, view: GString) {
        let view = view.to_string();
        runtime_cell::with(|rt| rt.close_line_history(&self.key, &view));
    }

    /// Holds the line history of `view` while its panel is not on screen:
    /// what changes meanwhile is read once it is released.
    #[func]
    fn hold_line_history(&self, view: GString, held: bool) {
        let view = view.to_string();
        runtime_cell::with(|rt| rt.hold_line_history(&self.key, &view, held));
    }

    /// See `convert::line_history_info`.
    #[func]
    fn line_history_info(&self, view: GString) -> VarDictionary {
        let view = view.to_string();
        self.read(|s| convert::line_history_info(s.line_history(&view)))
            .unwrap_or_else(|| convert::line_history_info(None))
    }

    /// The commits of `view`'s line history, `start..start + count`, newest
    /// first (`convert::line_history_row`); the uncommitted changes are not
    /// among them (`line_history_info`'s `has_working`).
    #[func]
    fn line_history_rows(&self, view: GString, start: i64, count: i64) -> Array<VarDictionary> {
        let view = view.to_string();
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let history = s.line_history(&view)?.history()?;
            let commits = history.entries.iter().filter(|e| !e.is_uncommitted());
            Some(
                commits
                    .skip(start)
                    .take(count)
                    .map(|e| convert::line_history_row(e, s.labels(&e.oid)))
                    .collect(),
            )
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The row of commit `oid` among `line_history_rows`, or -1.
    #[func]
    fn line_history_index(&self, view: GString, oid: GString) -> i64 {
        let (view, oid) = (view.to_string(), oid.to_string());
        self.read(|s| {
            let history = s.line_history(&view)?.history()?;
            let mut commits = history.entries.iter().filter(|e| !e.is_uncommitted());
            commits.position(|e| e.oid == oid)
        })
        .flatten()
        .map_or(-1, to_i64)
    }

    /// Picks the change to the lines `line_change_lines` hands out: commit
    /// `newer`'s ("" the uncommitted changes), or, with `compare`, how the
    /// lines changed from `older`'s version to `newer`'s. See
    /// `convert::line_change_info`; empty when a row is not there.
    #[func]
    fn show_line_change(
        &self,
        view: GString,
        newer: GString,
        older: GString,
        compare: bool,
    ) -> VarDictionary {
        let (view, newer, older) = (view.to_string(), newer.to_string(), older.to_string());
        let older = compare.then_some(older.as_str());
        runtime_cell::with(|rt| rt.show_line_change(&self.key, &view, &newer, older))
            .flatten()
            .map_or_else(VarDictionary::new, |c| convert::line_change_info(&c))
    }

    /// The first row of the next block of changes in what `show_line_change`
    /// picked, after row `from` (-1: from the top) or before it, wrapping; -1
    /// without changes.
    #[func]
    fn line_change_row(&self, view: GString, from: i64, forward: bool) -> i64 {
        let view = view.to_string();
        let from = usize::try_from(from).ok();
        self.read(|s| s.line_history(&view)?.shown()?.change_row(from, forward))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Rows of the change `show_line_change` picked, shaped as `diff_lines`.
    #[func]
    fn line_change_lines(
        &self,
        view: GString,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let view = view.to_string();
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let change = s.line_history(&view)?.shown()?;
            Some(convert::line_change_lines(
                change,
                start,
                count,
                &LinePart::new(columns, None),
            ))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Looks up where `name`, picked at `line` (from 1) and `column` (of the
    /// shown text) of `path`, is defined in the files of `source`: "" the
    /// working copy, ":index", else a commit. `view` names the view it is
    /// for, which has its own lookups. `follow` keeps the lookup
    /// before it for `definitions_back`. `definitions_changed` follows;
    /// false when nothing was asked (the same is already being looked up).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn find_definitions(
        &self,
        view: GString,
        name: GString,
        path: GString,
        source: GString,
        line: i64,
        column: i64,
        follow: bool,
    ) -> bool {
        use gitbello_core::code_intel::{Origin, TreeVersion};
        let version = match source.to_string().as_str() {
            "" => TreeVersion::Working,
            ":index" => TreeVersion::Index,
            rev => TreeVersion::Rev(rev.to_owned()),
        };
        let origin = (!path.is_empty()).then(|| Origin {
            path: PathBuf::from(path.to_string()),
            line: u32::try_from(line).unwrap_or(0),
            column: usize::try_from(column).unwrap_or(0),
            text: None,
        });
        let (view, name) = (view.to_string(), name.to_string());
        runtime_cell::with(|rt| {
            rt.find_definitions(&self.key, &view, &name, version, origin, follow)
        })
        .flatten()
        .is_some()
    }

    /// See `convert::definitions_info`.
    #[func]
    fn definitions_info(&self, view: GString) -> VarDictionary {
        let view = view.to_string();
        self.read(|s| convert::definitions_info(Some(s), &view))
            .unwrap_or_else(|| convert::definitions_info(None, &view))
    }

    /// See `convert::definition_lines`.
    #[func]
    fn definition_lines(
        &self,
        view: GString,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            convert::definition_lines(
                s,
                &view.to_string(),
                start,
                count,
                &LinePart::new(columns, None),
            )
        })
        .unwrap_or_default()
    }

    /// Shows the code of row `index` of `definitions_info`.
    #[func]
    fn select_definition(&self, view: GString, index: i64) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        runtime_cell::with(|rt| rt.select_definition(&self.key, &view.to_string(), index));
    }

    /// Returns to the lookup before this one; false when there is none.
    #[func]
    fn definitions_back(&self, view: GString) -> bool {
        runtime_cell::with(|rt| rt.definitions_back(&self.key, &view.to_string())).unwrap_or(false)
    }

    /// Ends the lookups; one still running is cancelled.
    #[func]
    fn close_definitions(&self, view: GString) {
        runtime_cell::with(|rt| rt.close_definitions(&self.key, &view.to_string()));
    }

    #[func]
    fn close_blame(&self) {
        runtime_cell::with(|rt| rt.close_blame(&self.key));
    }

    /// See `convert::blame_info`.
    #[func]
    fn blame_info(&self) -> VarDictionary {
        self.read(|s| convert::blame_info(s.blame()))
            .unwrap_or_else(|| convert::blame_info(None))
    }

    /// See `convert::blame_rows`.
    #[func]
    fn blame_lines(
        &self,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let names = s.file_history().map(|h| h.names()).unwrap_or_default();
            let part = LinePart::new(columns, s.find_query(FindSlot::Blame));
            Some(convert::blame_rows(s.blame()?, &names, start, count, &part))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// See `convert::blame_line`.
    #[func]
    fn blame_line(&self, line: i64) -> VarDictionary {
        let Ok(line) = usize::try_from(line) else {
            return VarDictionary::new();
        };
        self.read(|s| Some(convert::blame_line(s.blame()?, line)))
            .flatten()
            .unwrap_or_default()
    }

    /// Focuses commit `oid` of the blame ("" for none): its lines are
    /// flagged in `blame_lines` and its details load (`blame_details`).
    /// `blame_changed` follows.
    #[func]
    fn focus_blame_commit(&self, oid: GString) {
        let oid = oid.to_string();
        runtime_cell::with(|rt| {
            rt.focus_blame_commit(&self.key, (!oid.is_empty()).then_some(oid.as_str()));
        });
    }

    /// The focused commit, shaped as `commit_info` plus `refs` (empty until
    /// it loads, and for lines not committed yet).
    #[func]
    fn blame_details(&self) -> VarDictionary {
        self.read(|s| {
            let commit = s.blame()?.details()?;
            let mut info = convert::commit_info(commit);
            info.set("refs", &convert::labels(s.labels(&commit.oid)));
            Some(info)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Looks for the version of the file that line `line` (0-based) came
    /// from, before the commit it is blamed on; `blame_version_found`
    /// carries it. Label `find blamed version`; -1 when that commit added
    /// the line with the file.
    #[func]
    fn blame_before(&self, line: i64) -> i64 {
        let Ok(line) = usize::try_from(line) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.blame_before(&self.key, line)).flatten())
    }

    /// Like `diff_info`, for the diff in `slot` (`changes`, `commit` or
    /// `compare`), or the Files view's open file (`files`, of kind `file`).
    /// A conflicted Changes card's is its resolver's, as `diff_info`'s
    /// (`edited` when the draft typed in it has unsaved edits), or its
    /// changed side's diff with `conflict_bar`.
    #[func]
    fn slot_diff_info(&self, slot: GString) -> VarDictionary {
        let slot = self.slot(&slot);
        self.read(|s| {
            if let Some(conflict) = s.resolver_in(slot) {
                let mut info = convert::conflict_info(conflict, s.conflict_shows_base());
                let status = s.draft_status();
                info.set("edited", status.dirty && status.target == Some(slot));
                return info;
            }
            let mut info = convert::diff_info(slot_diff(s, slot));
            if changes_card(slot) {
                // A Changes card's lines take ticks as One file's do.
                info.set("pickable", s.can_pick_lines_in(slot));
                info.set("as_staged", s.as_staged_in(slot));
            }
            if let Some(conflict) = s.conflict_bar_in(slot) {
                info.set("conflict_bar", &convert::conflict_bar(conflict));
            }
            info
        })
        .unwrap_or_default()
    }

    /// Like `diff_lines`, for the diff in `slot`; only a Changes card's
    /// lines carry `picked`.
    #[func]
    fn slot_diff_lines(
        &self,
        slot: GString,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let slot = self.slot(&slot);
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let part = LinePart::new(columns, s.find_query(FindSlot::Diff(slot)));
            if let Some(conflict) = s.resolver_in(slot) {
                return Some(convert::conflict_rows(conflict, false, start, count, &part));
            }
            let rows = convert::diff_rows(slot_diff(s, slot)?, false, start, count, &part);
            if changes_card(slot) {
                for mut line in rows.iter_shared() {
                    mark_picked(&mut line, s.line_picks(slot));
                }
            }
            Some(rows)
        })
        .flatten()
        .unwrap_or_default()
    }

    // --- Commit details -----------------------------------------------------

    /// Loads a commit's details (full or unique hash); `commit_loaded` follows.
    #[func]
    fn load_commit(&self, oid: GString) {
        runtime_cell::with(|rt| rt.load_commit(&self.key, &oid.to_string()));
    }

    /// See `convert::commit_info`, plus `refs` (the commit's labels, as in
    /// `graph_rows`); empty until a commit loaded.
    #[func]
    fn commit_info(&self) -> VarDictionary {
        self.read(|s| {
            s.commit().map(|commit| {
                let mut info = convert::commit_info(commit);
                info.set("refs", &convert::labels(s.labels(&commit.oid)));
                info
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The links in `text`, a commit's summary or message as shown (see
    /// `convert::message_links`): web addresses, issue and request
    /// references on the default remote's host, and the hashes
    /// `linked_commits` (a commit info's) resolves.
    #[func]
    fn message_links(&self, text: GString, linked_commits: VarDictionary) -> Array<VarDictionary> {
        let commits: std::collections::HashMap<String, String> = linked_commits
            .iter_shared()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        let text = text.to_string();
        let web = self.read(|s| s.default_web_repo()).flatten();
        convert::message_links(&gitbello_core::message_links::find_links(
            &text,
            web.as_ref(),
            &commits,
        ))
    }

    /// Rows of the loaded commit's file list (its files, folded groups'
    /// headers, closed groups' files left out; folders in tree mode).
    #[func]
    fn commit_row_count(&self) -> i64 {
        self.read(|s| to_i64(s.commit_tree().len())).unwrap_or(0)
    }

    /// Rows `start..start + count` of the loaded commit's file list: a file
    /// is `{path, original_path, code, folded, depth}` (and `name` in tree
    /// mode), a group's header `convert::folded_group_row`, a folder
    /// `convert::tree_folder_row`.
    #[func]
    fn commit_files(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let (start, count) = span(start, count);
        self.read(|s| {
            let mut rows = Array::new();
            let Some(commit) = s.commit() else {
                return rows;
            };
            let list = s.commit_rows();
            let tree = s.commit_tree();
            for (row, entry) in tree.rows().iter().enumerate().skip(start).take(count) {
                match *entry {
                    TreeRow::Item(i) => {
                        let Some(file) = commit.files.get(i) else {
                            continue;
                        };
                        let mut dict = convert::commit_file_row(file);
                        if list.group_of_item(i).is_some() {
                            dict.set("folded", true);
                        }
                        convert::add_tree_keys(&mut dict, tree, row, &file.path);
                        rows.push(&dict);
                    }
                    TreeRow::Group(g) => rows.push(&convert::folded_group_row(&list.groups()[g])),
                    TreeRow::Folder(f) => rows.push(&convert::tree_folder_row(&tree.folders()[f])),
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// The row of `path` (repository-relative) in the loaded commit's file
    /// list (`commit_files`), or -1 (also while its group or folder is
    /// closed).
    #[func]
    fn commit_file_index(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        self.read(|s| {
            let i = s.tree_item_of(TreeList::Commit, None, &path)?;
            s.commit_tree().row_of_item(i)
        })
        .flatten()
        .map_or(-1, to_i64)
    }

    /// Shows the diff of `path` in the loaded commit; `commit_diff_changed` follows.
    #[func]
    fn select_commit_file(&self, path: GString, full: bool) {
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| rt.select_commit_file(&self.key, Some(&path), full));
    }

    /// Open: the file of `side` (`shown`, `old` or `new`) in diff `slot`
    /// (`changes`, where a conflict shows its file, `commit` or `compare`),
    /// or of File history's selected version (`file`, no diff loaded): the
    /// working copy, or a version written to the cache. `version_ready`
    /// follows. Returns its job, or -1.
    #[func]
    fn open_version(&self, slot: GString, side: GString) -> i64 {
        let Some(side) = VersionSide::parse(&side.to_string()) else {
            return -1;
        };
        if slot == "file" {
            return job_id(
                runtime_cell::with(|rt| rt.open_file_version(&self.key, side)).flatten(),
            );
        }
        let slot = self.slot(&slot);
        job_id(runtime_cell::with(|rt| rt.open_version(&self.key, slot, side)).flatten())
    }

    #[func]
    fn clear_commit_diff(&self) {
        runtime_cell::with(|rt| rt.select_commit_file(&self.key, None, false));
    }

    /// Like `diff_info`, for the commit file diff.
    #[func]
    fn commit_diff_info(&self) -> VarDictionary {
        self.read(|s| convert::diff_info(s.commit_diff()))
            .unwrap_or_default()
    }

    /// One side (`old` or `new`; ours and theirs of a conflict) of the image
    /// diff in `slot` (`changes` or `commit`): `diff_info`'s `image` side
    /// plus its `bytes` (empty unless `state` is `image`). Called once per
    /// side `id`; the UI decodes the bytes.
    #[func]
    fn image_side(&self, slot: GString, side: GString) -> VarDictionary {
        let new = side == "new";
        self.with_images(&slot, |images| {
            let side = if new { &images.new } else { &images.old };
            let mut info = convert::image_side_info(side);
            let bytes = match side {
                SideImage::Loaded { bytes, .. } => PackedByteArray::from(&bytes[..]),
                _ => PackedByteArray::new(),
            };
            info.set("bytes", &bytes);
            info
        })
        .unwrap_or_default()
    }

    /// Rows `start..start + count` of the Markdown preview of the diff in
    /// `slot` (`changes`, `commit` or `compare`); see
    /// `convert::markdown_blocks`. Empty without a preview.
    #[func]
    fn markdown_blocks(&self, slot: GString, start: i64, count: i64) -> Array<VarDictionary> {
        let slot = self.slot(&slot);
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            if s.resolver_in(slot).is_some() {
                return None;
            }
            let diff = slot_diff(s, slot)?;
            let preview = diff.markdown()?;
            Some(convert::markdown_blocks(
                preview,
                diff.preview_layout(),
                start,
                count,
            ))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Picture `index` of the Markdown preview in `slot`: `{format, bytes,
    /// id}` (`id` changes with the bytes), or empty while it is read or when
    /// it could not be.
    #[func]
    fn markdown_image(&self, slot: GString, index: i64) -> VarDictionary {
        let slot = self.slot(&slot);
        let Ok(index) = usize::try_from(index) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let picture = slot_diff(s, slot)?.markdown_image(index)?;
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&picture.bytes[..], &mut hasher);
            let id = format!("{:x}", std::hash::Hasher::finish(&hasher));
            Some(vdict! {
                "format" => picture.format.id(),
                "bytes" => &PackedByteArray::from(&picture.bytes[..]),
                "id" => &gstr(&id),
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Like `diff_lines`, for the commit file diff.
    #[func]
    fn commit_diff_lines(
        &self,
        start: i64,
        count: i64,
        #[opt(default = Vector2i::ZERO)] columns: Vector2i,
    ) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let find = s.find_query(FindSlot::Diff(DiffSlot::Commit));
            let part = LinePart::new(columns, find);
            Some(convert::diff_rows(
                s.commit_diff()?,
                false,
                start,
                count,
                &part,
            ))
        })
        .flatten()
        .unwrap_or_default()
    }

    // --- All files mode -----------------------------------------------------
    //
    // Each call takes the host: `commit` (History), `compare` or `shelf`.
    // A card is addressed as a diff slot `"<host>#<generation>:<file>"`.

    /// Switches a host's All files mode: on, every file of its list is a
    /// card (`stream_entries`), each addressed as a diff slot
    /// `"<host>#<generation>:<file>"`; off, their diffs go.
    /// `stream_changed(host, -1)` follows.
    #[func]
    fn set_stream(&self, host: GString, on: bool) {
        if let Some(host) = parse_host(&host) {
            runtime_cell::with(|rt| rt.set_stream(&self.key, host, on));
        }
    }

    /// The shelf the shelf stream shows ("" nothing): its cards come once
    /// its files are loaded (`load_shelf_files`).
    #[func]
    fn set_stream_shelf(&self, oid: GString) {
        let oid = oid.to_string();
        let oid = (!oid.is_empty()).then_some(oid.as_str());
        runtime_cell::with(|rt| rt.set_stream_shelf(&self.key, oid));
    }

    /// Bumped whenever a host's cards are dropped (another list, the mode
    /// switched): a card address with an older generation names nothing,
    /// so its reads are empty and its changes ignored.
    #[func]
    fn stream_generation(&self, host: GString) -> i64 {
        let Some(host) = parse_host(&host) else {
            return 0;
        };
        self.read(|s| generation_out(s.stream_generation(host)))
            .unwrap_or(0)
    }

    /// Rows of the stream (its list's entries; 0 while the list loads).
    #[func]
    fn stream_entry_count(&self, host: GString) -> i64 {
        let Some(host) = parse_host(&host) else {
            return 0;
        };
        self.read(|s| to_i64(s.stream_entry_count(host)))
            .unwrap_or(0)
    }

    /// Rows `start..start + count` of the stream. A file is the host list's
    /// row for it plus `{kind: "file", file, slot, folded, collapsed, state,
    /// rows, split_rows, estimate, estimate_split}`: `slot` is its diff slot
    /// for every per-slot call, `state` is `none` (not loaded), `loading`,
    /// `ready` or `error`, `rows` and `split_rows` its loaded diff's row
    /// counts (-1 until loaded), `estimate` and `estimate_split` a guess
    /// from its line counts until then (-1 when the list has none). A
    /// group's header is `convert::folded_group_row`.
    #[func]
    fn stream_entries(&self, host: GString, start: i64, count: i64) -> Array<VarDictionary> {
        let Some(host) = parse_host(&host) else {
            return Array::new();
        };
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let mut rows = Array::new();
            let end = start.saturating_add(count).min(s.stream_entry_count(host));
            for row in start..end {
                match s.stream_entry(host, row) {
                    Some(StreamEntry::File {
                        file,
                        collapsed,
                        folded,
                    }) => {
                        if let Some(dict) = stream_file_row(s, host, file, collapsed, folded) {
                            rows.push(&dict);
                        }
                    }
                    Some(StreamEntry::Group(g)) => {
                        if let Some(group) = s.stream_groups(host).and_then(|r| r.group(g)) {
                            let mut dict = convert::folded_group_row(group);
                            if host == StreamHost::Changes {
                                if let Some(status) = s.changes_status() {
                                    let pick = s.selection().state_of(
                                        group
                                            .items
                                            .iter()
                                            .filter_map(|&i| status.changes.get(i))
                                            .map(|c| c.path.as_path()),
                                    );
                                    dict.set("pick", pick.id());
                                }
                            }
                            rows.push(&dict);
                        }
                    }
                    None => {}
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// Rows `start..start + count` of the stream as numbers, [`SHAPE`] per
    /// row, so the stream lays out thousands of cards without reading each
    /// one's row: `file` (a group's row: `-1 - group`), flags (1 collapsed,
    /// 2 conflicted, 4 folded), `state` (0 `none`, 1 `loading`, 2 `ready`,
    /// 3 `error`), `rows`, `split_rows`, `estimate`, `estimate_split`, and
    /// the lines added and removed (-1 when not known). The values are
    /// `stream_entries`'.
    #[func]
    fn stream_shape(&self, host: GString, start: i64, count: i64) -> PackedInt64Array {
        let Some(host) = parse_host(&host) else {
            return PackedInt64Array::new();
        };
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        self.read(|s| {
            let end = start.saturating_add(count).min(s.stream_entry_count(host));
            let mut out: Vec<i64> = Vec::with_capacity(end.saturating_sub(start) * SHAPE);
            for row in start..end {
                match s.stream_entry(host, row) {
                    Some(StreamEntry::File {
                        file,
                        collapsed,
                        folded,
                    }) => {
                        let shape = file_shape(s, host, file);
                        let conflicted = s.stream_conflicted(host, file);
                        let flags = i64::from(collapsed)
                            | i64::from(conflicted) << 1
                            | i64::from(folded) << 2;
                        let (added, removed) = shape
                            .as_ref()
                            .and_then(|f| f.stat)
                            .map_or((-1, -1), |(a, r)| (i64::from(a), i64::from(r)));
                        let shape = shape.unwrap_or_default();
                        out.extend([
                            to_i64(file),
                            flags,
                            shape.state,
                            shape.rows,
                            shape.split_rows,
                            shape.estimate,
                            shape.estimate_split,
                            added,
                            removed,
                        ]);
                    }
                    Some(StreamEntry::Group(group)) => {
                        out.extend([-1 - to_i64(group), 0, 0, 0, 0, 0, 0, -1, -1]);
                    }
                    None => out.extend([i64::MIN, 0, 0, 0, 0, 0, 0, -1, -1]),
                }
            }
            PackedInt64Array::from(out.as_slice())
        })
        .unwrap_or_default()
    }

    /// The paths of the stream's files from file `from` on, by file index
    /// (a Changes file keeps its index, and its path, while the mode is on).
    #[func]
    fn stream_paths(&self, host: GString, from: i64) -> PackedStringArray {
        let Some(host) = parse_host(&host) else {
            return PackedStringArray::new();
        };
        let from = usize::try_from(from).unwrap_or(0);
        self.read(|s| {
            s.stream_list(host)
                .map(|list| {
                    list.files()
                        .iter()
                        .skip(from)
                        .map(|f| path_str(&f.path))
                        .collect::<PackedStringArray>()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default()
    }

    /// The row of file `file` in the stream, or -1 (also while its group is
    /// closed).
    #[func]
    fn stream_entry_of_file(&self, host: GString, file: i64) -> i64 {
        let (Some(host), Ok(file)) = (parse_host(&host), usize::try_from(file)) else {
            return -1;
        };
        self.read(|s| s.stream_entry_of_file(host, file))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// The stream file showing `path`, or -1.
    #[func]
    fn stream_file_of_path(&self, host: GString, path: GString) -> i64 {
        let Some(host) = parse_host(&host) else {
            return -1;
        };
        let path = PathBuf::from(path.to_string());
        self.read(|s| {
            s.stream_list(host)?
                .files()
                .iter()
                .position(|f| f.path == path)
        })
        .flatten()
        .map_or(-1, to_i64)
    }

    /// The stream rows `first..first + count` show (with what is read
    /// ahead): their open files load; loads started for files out of them
    /// stop.
    #[func]
    fn set_stream_window(&self, host: GString, first: i64, count: i64) {
        let Some(host) = parse_host(&host) else {
            return;
        };
        let first = usize::try_from(first).unwrap_or(0);
        let count = usize::try_from(count).unwrap_or(0);
        runtime_cell::with(|rt| {
            rt.set_stream_window(&self.key, host, first..first.saturating_add(count))
        });
    }

    /// Load anyway on a card (`generation` and `file` as its slot has
    /// them); Find counts it whole too.
    #[func]
    fn stream_load_full(&self, host: GString, generation: i64, file: i64) {
        let Some((host, file)) = self.stream_file(&host, generation, file) else {
            return;
        };
        let Ok(file) = u32::try_from(file) else {
            return;
        };
        runtime_cell::with(|rt| rt.stream_load_full(&self.key, host, file));
    }

    /// Collapses or opens a card, remembered for what the stream shows and
    /// its path.
    #[func]
    fn set_stream_collapsed(&self, host: GString, generation: i64, file: i64, collapsed: bool) {
        if let Some((host, file)) = self.stream_file(&host, generation, file) {
            runtime_cell::with(|rt| rt.set_stream_collapsed(&self.key, host, file, collapsed));
        }
    }

    /// Collapse all: every card.
    #[func]
    fn stream_collapse_all(&self, host: GString) {
        if let Some(host) = parse_host(&host) {
            runtime_cell::with(|rt| rt.set_stream_all_collapsed(&self.key, host, true));
        }
    }

    /// Expand all: every card but the files in a Folded files group.
    #[func]
    fn stream_expand_all(&self, host: GString) {
        if let Some(host) = parse_host(&host) {
            runtime_cell::with(|rt| rt.set_stream_all_collapsed(&self.key, host, false));
        }
    }

    /// Shows a card for Find or F7: opens its Folded files group when
    /// closed (in the file list too) and the card.
    #[func]
    fn stream_reveal(&self, host: GString, generation: i64, file: i64) {
        if let Some((host, file)) = self.stream_file(&host, generation, file) {
            runtime_cell::with(|rt| rt.stream_reveal(&self.key, host, file));
        }
    }

    /// Sets what every card finds (`text` with `options` as `set_find`
    /// takes them; "" stops). The count over the list's files runs in the
    /// background (`stream_find_changed` as it goes); the cards' rows carry
    /// `found` as with `set_find`. Returns a regex's error as `set_find`.
    #[func]
    fn set_stream_find(&self, host: GString, text: GString, options: VarDictionary) -> GString {
        let Some(host) = parse_host(&host) else {
            return GString::new();
        };
        let (query, error) = find_query(&text, &options);
        runtime_cell::with(|rt| rt.set_stream_find(&self.key, host, query));
        GString::from(error.as_str())
    }

    /// The stream's Find count: `{total, files, counted, done, capped,
    /// too_large, processes, took_ms, fallbacks}` (`took_ms` -1 until done,
    /// `fallbacks` the files read alone as `{file, why}`); empty without a
    /// query.
    #[func]
    fn stream_find_info(&self, host: GString) -> VarDictionary {
        let Some(host) = parse_host(&host) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let info = s.stream_find_info(host)?;
            let mut fallbacks = Array::<VarDictionary>::new();
            for (file, why) in &info.fallbacks {
                fallbacks.push(&vdict! { "file" => i64::from(*file), "why" => *why });
            }
            Some(vdict! {
                "total" => to_i64(info.total),
                "files" => to_i64(info.files),
                "counted" => to_i64(info.counted),
                "done" => info.done,
                "capped" => info.capped,
                "too_large" => to_i64(info.too_large),
                "processes" => to_i64(info.processes),
                "took_ms" => info.took.map_or(-1, |t| i64::try_from(t.as_millis()).unwrap_or(i64::MAX)),
                "fallbacks" => &fallbacks,
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The next Find match from a card (`from_row` the current match's row,
    /// -1 the card's top, -2 just arrived in it; `side` and `column` as
    /// `find_nearest` takes them), across the list and wrapping:
    /// `{file, slot, index}`, `index` -1 when the file is not loaded yet
    /// (`stream_reveal` it, let it load, then step again with -2). Empty
    /// without matches.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn stream_find_step(
        &self,
        host: GString,
        generation: i64,
        file: i64,
        from_row: i64,
        side: i64,
        column: i64,
        split: bool,
        forward: bool,
    ) -> VarDictionary {
        let Some((host, file)) = self.stream_file(&host, generation, file) else {
            return VarDictionary::new();
        };
        let side = u8::try_from(side.clamp(0, 1)).unwrap_or(0);
        let column = u32::try_from(column).ok();
        self.read(|s| {
            let step = s.stream_find_step(
                host,
                file,
                stream_from(from_row),
                side,
                column,
                split,
                forward,
            )?;
            Some(vdict! {
                "file" => to_i64(step.file),
                "slot" => &stream_slot(host, s.stream_generation(host), step.file),
                "index" => step.index.map_or(-1, to_i64),
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Match `index` of a card counted across the list, from 0 (the "3"
    /// of "3/120"); -1 without a query.
    #[func]
    fn stream_find_ordinal(
        &self,
        host: GString,
        generation: i64,
        file: i64,
        index: i64,
        split: bool,
    ) -> i64 {
        let (Some((host, file)), Ok(index)) = (
            self.stream_file(&host, generation, file),
            usize::try_from(index),
        ) else {
            return -1;
        };
        self.read(|s| s.stream_find_ordinal(host, file, index, split))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// The next F7 stop from a card (`from_row` a row of it, -1 its top, -2
    /// just arrived in it): its next change block, else the next file's
    /// first (its top when it has none; every file is a stop), wrapping:
    /// `{file, slot, row}`, `row` -1 for the card's top and -2 when the file
    /// is not loaded (`stream_reveal` it, let it load, then step again with
    /// -2). Empty when the card names nothing.
    #[func]
    fn stream_change_step(
        &self,
        host: GString,
        generation: i64,
        file: i64,
        from_row: i64,
        split: bool,
        forward: bool,
    ) -> VarDictionary {
        let Some((host, file)) = self.stream_file(&host, generation, file) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let step = s.stream_change_step(host, file, stream_from(from_row), split, forward)?;
            let row = match step.to {
                ChangeStop::Row(row) => to_i64(row),
                ChangeStop::Top => -1,
                ChangeStop::Load => -2,
            };
            Some(vdict! {
                "file" => to_i64(step.file),
                "slot" => &stream_slot(host, s.stream_generation(host), step.file),
                "row" => row,
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// F8 in the Changes stream from card `file` of `generation` (`from_row`
    /// as `stream_change_step`'s: -1 its top, -2 arriving in it): the next
    /// (or previous) conflict block header, in that card or the next
    /// conflicted one (wrapping): `{file, slot, row}`, `row` -1 for a card
    /// without blocks (its top) and -2 for one not read yet (reveal it and
    /// ask again on arrival); empty when no card is conflicted.
    #[func]
    fn stream_conflict_step(
        &self,
        host: GString,
        generation: i64,
        file: i64,
        from_row: i64,
        split: bool,
        forward: bool,
    ) -> VarDictionary {
        let Some((host, file)) = self.stream_file(&host, generation, file) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let step = s.stream_conflict_step(host, file, stream_from(from_row), split, forward)?;
            let row = match step.to {
                ChangeStop::Row(row) => to_i64(row),
                ChangeStop::Top => -1,
                ChangeStop::Load => -2,
            };
            Some(vdict! {
                "file" => to_i64(step.file),
                "slot" => &stream_slot(host, s.stream_generation(host), step.file),
                "row" => row,
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The marks of the stream's loaded open cards in `buckets` slices of
    /// one strip over the whole stream, each row taking `heights[row]` of it
    /// (the cards' heights as laid out); flags as `diff_overview`.
    #[func]
    fn stream_overview(
        &self,
        host: GString,
        heights: PackedFloat64Array,
        split: bool,
        buckets: i64,
        whole_file: bool,
    ) -> PackedByteArray {
        let Some(host) = parse_host(&host) else {
            return PackedByteArray::new();
        };
        let buckets = usize::try_from(buckets).unwrap_or(0).min(16_384);
        self.read(|s| {
            PackedByteArray::from(
                s.stream_overview(host, heights.as_slice(), split, buckets, whole_file)
                    .as_slice(),
            )
        })
        .unwrap_or_default()
    }

    /// The Find matches counted in the stream's cards on the strip
    /// `stream_overview` draws: 1 where a slice holds one. A loaded open
    /// card places them by its rows (`header` and `row_height` px as laid
    /// out, `split` side by side; a `row_height` of 0 places every card by
    /// the whole file); a collapsed card with matches marks its header.
    #[func]
    fn stream_find_overview(
        &self,
        host: GString,
        heights: PackedFloat64Array,
        buckets: i64,
        header: f64,
        row_height: f64,
        split: bool,
    ) -> PackedByteArray {
        let Some(host) = parse_host(&host) else {
            return PackedByteArray::new();
        };
        let buckets = usize::try_from(buckets).unwrap_or(0).min(16_384);
        let cards = (row_height > 0.0).then_some(CardRows {
            header: header.max(0.0),
            row: row_height,
            split,
        });
        self.read(|s| {
            PackedByteArray::from(
                s.stream_find_overview(host, heights.as_slice(), buckets, cards)
                    .as_slice(),
            )
        })
        .unwrap_or_default()
    }

    /// What the stream keeps: `{files, bytes, loading}` (diffs kept, about
    /// how many bytes they hold, loads running).
    #[func]
    fn stream_kept(&self, host: GString) -> VarDictionary {
        let Some(host) = parse_host(&host) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let (files, bytes) = s.stream_kept(host);
            vdict! {
                "files" => to_i64(files),
                "bytes" => to_i64(bytes),
                "loading" => to_i64(s.stream_loading(host)),
            }
        })
        .unwrap_or_default()
    }

    /// Opens part of gap `gap` of a diff (`slot` is `changes` or `commit`;
    /// `how` is `up`, `down` or `all`, from a row's `expand`). The diff's
    /// changed signal follows, once the old file is read if needed.
    #[func]
    fn expand_diff(&self, slot: GString, gap: i64, how: GString) {
        let (Some(how), Ok(gap)) = (Expand::from_id(&how.to_string()), usize::try_from(gap)) else {
            return;
        };
        let slot = self.slot(&slot);
        runtime_cell::with(|rt| rt.expand_diff(&self.key, slot, gap, how));
    }

    /// Opens part of gap `gap` of the Markdown preview in `slot` (`how` is
    /// `up`, `down` or `all`, from a gap row's `expand`). The diff's changed
    /// signal follows.
    #[func]
    fn expand_markdown(&self, slot: GString, gap: i64, how: GString) {
        let (Some(how), Ok(gap)) = (Expand::from_id(&how.to_string()), usize::try_from(gap)) else {
            return;
        };
        let slot = self.slot(&slot);
        runtime_cell::with(|rt| rt.expand_markdown(&self.key, slot, gap, how));
    }

    /// Shows every line of the file in a diff, or only its hunks again
    /// (every block of a Markdown preview, or the changed ones).
    #[func]
    fn show_whole_diff(&self, slot: GString, whole: bool) {
        let slot = self.slot(&slot);
        runtime_cell::with(|rt| rt.show_whole_diff(&self.key, slot, whole));
    }

    /// Shows the whitespace changes of the diff in `slot` while whitespace is
    /// ignored (Show changes on a whitespace-only file's card), for this
    /// session; `diff_changed` follows.
    #[func]
    fn show_whitespace(&self, slot: GString) {
        let slot = self.slot(&slot);
        runtime_cell::with(|rt| rt.show_whitespace(&self.key, slot));
    }

    /// Whether the selected diff's lines can be discarded (`mode` is
    /// `discard`).
    #[func]
    fn can_apply_lines(&self, mode: GString) -> bool {
        let Some(mode) = parse_mode(&mode) else {
            return false;
        };
        self.read(|s| s.can_apply_lines(mode)).unwrap_or(false)
    }

    /// Discards the selected diff lines from the working tree (`mode` is
    /// `discard`; `diff_lines` indices, a hunk header row takes its whole
    /// hunk). Returns the job id (label `discard`), or -1 when nothing applies.
    #[func]
    fn apply_lines(&self, mode: GString, lines: PackedInt32Array) -> i64 {
        let Some(mode) = parse_mode(&mode) else {
            return -1;
        };
        let lines: Vec<usize> = lines
            .as_slice()
            .iter()
            .filter_map(|&l| usize::try_from(l).ok())
            .collect();
        job_id(runtime_cell::with(|rt| rt.apply_lines(&self.key, &lines, mode)).flatten())
    }

    /// `can_pick_lines` for the Changes diff in `slot` (`changes` or a
    /// Changes card's slot).
    #[func]
    fn can_pick_slot_lines(&self, slot: GString) -> bool {
        let slot = self.slot(&slot);
        self.read(|s| s.can_pick_lines_in(slot)).unwrap_or(false)
    }

    /// `pick_lines` for the Changes diff in `slot` (`slot_diff_lines`
    /// indices).
    #[func]
    fn pick_slot_lines(&self, slot: GString, lines: PackedInt32Array, include: bool) -> bool {
        let slot = self.slot(&slot);
        let lines = line_indices(&lines);
        runtime_cell::with(|rt| rt.pick_lines_in(&self.key, slot, &lines, include)).unwrap_or(false)
    }

    /// `can_apply_lines` for the Changes diff in `slot`.
    #[func]
    fn can_apply_slot_lines(&self, slot: GString, mode: GString) -> bool {
        let (slot, Some(mode)) = (self.slot(&slot), parse_mode(&mode)) else {
            return false;
        };
        self.read(|s| s.can_apply_lines_in(slot, mode))
            .unwrap_or(false)
    }

    /// `apply_lines` for the Changes diff in `slot`.
    #[func]
    fn apply_slot_lines(&self, slot: GString, mode: GString, lines: PackedInt32Array) -> i64 {
        let (slot, Some(mode)) = (self.slot(&slot), parse_mode(&mode)) else {
            return -1;
        };
        let lines = line_indices(&lines);
        job_id(runtime_cell::with(|rt| rt.apply_lines_in(&self.key, slot, &lines, mode)).flatten())
    }

    /// `can_shelve_lines` for the Changes diff in `slot`.
    #[func]
    fn can_shelve_slot_lines(&self, slot: GString) -> bool {
        let slot = self.slot(&slot);
        self.read(|s| s.can_shelve_lines_in(slot)).unwrap_or(false)
    }

    /// `shelve_lines` for the Changes diff in `slot`.
    #[func]
    fn shelve_slot_lines(&self, slot: GString, lines: PackedInt32Array, name: GString) -> i64 {
        let slot = self.slot(&slot);
        let lines = line_indices(&lines);
        job_id(
            runtime_cell::with(|rt| rt.shelve_lines_in(&self.key, slot, &lines, &name.to_string()))
                .flatten(),
        )
    }

    /// How long the Changes stream's last line count took, in ms (-1 before
    /// one finished).
    #[func]
    fn stream_stats_ms(&self) -> f64 {
        self.read(|s| s.stream_stats_took().map(|d| d.as_secs_f64() * 1000.0))
            .flatten()
            .unwrap_or(-1.0)
    }

    /// Restores `paths` to HEAD, index and working tree (untracked files are
    /// deleted; everything is backed up first for `undo_discard`).
    #[func]
    fn discard_paths(&self, paths: PackedStringArray) -> i64 {
        let paths: Vec<PathBuf> = paths
            .as_slice()
            .iter()
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        job_id(runtime_cell::with(|rt| rt.discard_files(&self.key, paths)).flatten())
    }

    /// Puts back the line endings (and final newline) the unstaged changes
    /// of `paths` changed, keeping their text; backed up first for
    /// `undo_discard`. Label `restore line endings`.
    #[func]
    fn restore_line_endings(&self, paths: PackedStringArray) -> i64 {
        let paths = path_list(&paths);
        job_id(runtime_cell::with(|rt| rt.restore_line_endings(&self.key, paths)).flatten())
    }

    /// Whether `restore_line_endings(paths)` has something to restore: a
    /// file whose only changes are line endings, or the Changes diff's file
    /// showing ending changes.
    #[func]
    fn can_restore_line_endings(&self, paths: PackedStringArray) -> bool {
        let paths = path_list(&paths);
        self.read(|s| s.can_restore_endings(&paths))
            .unwrap_or(false)
    }

    /// Puts back the UTF-8 byte order mark the unstaged changes of `paths`
    /// added or removed, keeping the rest; backed up first for
    /// `undo_discard`. Label `restore bom`.
    #[func]
    fn restore_bom(&self, paths: PackedStringArray) -> i64 {
        let paths = path_list(&paths);
        job_id(runtime_cell::with(|rt| rt.restore_bom(&self.key, paths)).flatten())
    }

    /// Whether `restore_bom(paths)` has something to restore: the Changes
    /// diff's file is among `paths` and shows a byte order mark added or
    /// removed.
    #[func]
    fn can_restore_bom(&self, paths: PackedStringArray) -> bool {
        let paths = path_list(&paths);
        self.read(|s| s.can_restore_bom(&paths)).unwrap_or(false)
    }

    // --- Apply patch (docs/APPLY_PATCH.md) ---------------------------------

    /// Reads the patch in `files` (several in file-name order, as one) and
    /// checks it against the working copy; `patch_check_ready` follows. -1
    /// when it cannot run.
    #[func]
    fn load_patch_check(&self, files: PackedStringArray) -> i64 {
        let files = path_list(&files);
        job_id(runtime_cell::with(|rt| rt.load_patch_check(&self.key, files)).flatten())
    }

    /// See `convert::patch_check`; empty until it arrived, when it failed or
    /// once it was applied.
    #[func]
    fn patch_check(&self) -> VarDictionary {
        self.read(|s| {
            let check = s.patch_check()?;
            Some(convert::patch_check(
                check,
                s.patch_commits_block().as_ref(),
            ))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Why the last `load_patch_check` failed: `Not a patch`, a file that
    /// could not be read, or git's message; "" otherwise.
    #[func]
    fn patch_check_error(&self) -> GString {
        self.read(|s| gstr(s.patch_check_error().unwrap_or_default()))
            .unwrap_or_default()
    }

    /// Why no patch can be applied now (an operation in progress,
    /// conflicts, amending), or "".
    #[func]
    fn apply_patch_block(&self) -> GString {
        self.read(|s| gstr(s.apply_patch_block().unwrap_or_default()))
            .unwrap_or_default()
    }

    /// Applies the checked patch: `changes` to the working copy (3-way when
    /// it does not apply cleanly; backed up first for `undo_discard`) or
    /// `commits` (`git am --3way`; several undo as one run). -1 when the
    /// check does not allow it. Label `apply patch`.
    #[func]
    fn apply_patch(&self, how: GString) -> i64 {
        let how = match how.to_string().as_str() {
            "commits" => ApplyHow::Commits,
            _ => ApplyHow::Changes,
        };
        job_id(runtime_cell::with(|rt| rt.apply_patch_file(&self.key, how)).flatten())
    }

    #[func]
    fn can_undo_discard(&self) -> bool {
        self.read(RepoState::can_undo_discard).unwrap_or(false)
    }

    /// Whether the most recent discard's undo takes back an applied patch
    /// (Apply patch's Changes only), so Undo can say "Undo apply patch".
    #[func]
    fn newest_discard_is_patch(&self) -> bool {
        self.read(RepoState::newest_discard_is_patch)
            .unwrap_or(false)
    }

    /// Writes back the most recent discard, keeping the lines edited since
    /// (`discard_left` names the files where they clash). Label
    /// `undo discard`.
    #[func]
    fn undo_discard(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_discard(&self.key)).flatten())
    }

    /// Writes the files undo job `job` left (`discard_left`) as they were
    /// before the discard; undoing it brings the edits made since back. -1
    /// once done. Label `restore discarded files`.
    #[func]
    fn restore_left(&self, job: i64) -> i64 {
        let Ok(job) = u64::try_from(job) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.restore_left(&self.key, job)).flatten())
    }

    // --- Folded files (docs/FOLDED_FILES.md) -----------------------------

    /// Opens or closes the group `name` in `list` (`changes`, `commit` or
    /// `compare`) for this session; the list's rows change at once (no
    /// signal). Returns whether they changed.
    #[func]
    fn set_folded_open(&self, list: GString, name: GString, open: bool) -> bool {
        let Some(list) = FoldList::parse(&list.to_string()) else {
            return false;
        };
        runtime_cell::with(|rt| rt.set_fold_open(&self.key, list, &name.to_string(), open))
            .unwrap_or(false)
    }

    /// The files group `name` holds in `list` (`changes`, `commit` or
    /// `compare`), open or not: what its header's check box and menu act on.
    #[func]
    fn folded_group_paths(&self, list: GString, name: GString) -> PackedStringArray {
        let name = name.to_string();
        let list = FoldList::parse(&list.to_string());
        self.read(|s| {
            let paths: Vec<PathBuf> = match list {
                Some(FoldList::Changes) => match s.changes_status() {
                    Some(status) => group_items(s.changes().rows(), &name)
                        .map(|i| status.changes[i].path.clone())
                        .collect(),
                    None => Vec::new(),
                },
                Some(FoldList::Commit) => match s.commit() {
                    Some(commit) => group_items(s.commit_rows(), &name)
                        .filter_map(|i| commit.files.get(i).map(|f| f.path.clone()))
                        .collect(),
                    None => Vec::new(),
                },
                Some(FoldList::Compare) => match s.compare() {
                    Some(compare) => group_items(compare.rows(), &name)
                        .filter_map(|i| compare.shown_file(i).map(|f| f.path.clone()))
                        .collect(),
                    None => Vec::new(),
                },
                None => Vec::new(),
            };
            paths.iter().map(|p| path_str(p)).collect()
        })
        .unwrap_or_default()
    }

    /// The row of group `name`'s header in `list` (`changes`, `commit` or
    /// `compare`), or -1.
    #[func]
    fn folded_group_row(&self, list: GString, name: GString) -> i64 {
        let name = name.to_string();
        let list = FoldList::parse(&list.to_string());
        self.read(|s| {
            let list = match list? {
                FoldList::Changes => TreeList::Changes,
                FoldList::Commit => TreeList::Commit,
                FoldList::Compare => TreeList::Compare,
            };
            let group = s
                .folded_rows(list)?
                .groups()
                .iter()
                .position(|g| g.name == name)?;
            s.file_tree(list, None)?.row_of_group(group)
        })
        .flatten()
        .map_or(-1, to_i64)
    }

    /// What Folded files shows for this repository: `{repo_name, repo,
    /// global, global_off, generated}`; `repo` and `global` are groups
    /// `{name, patterns, on, count}` (count: changed files the group folds
    /// on its own), `global_off` the global groups switched off here, and
    /// `generated` the Generated group (files the attributes mark
    /// `linguist-generated`) as `{name, patterns, on, count, sources}`
    /// (`sources`: `{name, file}`), or empty when nothing is marked.
    #[func]
    fn folded_settings(&self) -> VarDictionary {
        let settings = runtime_cell::with(|rt| rt.folded_settings(&self.key)).unwrap_or_default();
        let name = runtime_cell::with(|rt| rt.folded_repo_name(&self.key)).unwrap_or_default();
        let groups = |list: &[FoldGroup]| {
            let mut out: Array<VarDictionary> = Array::new();
            for group in list {
                let mut dict = convert::fold_group(group);
                dict.set(
                    "count",
                    self.read(|s| to_i64(s.folded_count(group))).unwrap_or(0),
                );
                out.push(&dict);
            }
            out
        };
        let mut out = VarDictionary::new();
        out.set("repo_name", &gstr(&name));
        out.set("repo", &groups(&settings.repo));
        out.set("global", &groups(&settings.global));
        let off: PackedStringArray = settings.global_off.iter().map(|n| gstr(n)).collect();
        out.set("global_off", &off);
        let mut generated = VarDictionary::new();
        if !settings.generated.is_empty() {
            generated = convert::fold_group(&FoldGroup {
                name: folded::GENERATED_GROUP.to_owned(),
                patterns: settings.generated.patterns.clone(),
                on: settings.generated_on,
            });
            generated.set(
                "count",
                self.read(|s| to_i64(s.generated_count())).unwrap_or(0),
            );
            let mut sources: Array<VarDictionary> = Array::new();
            for source in &settings.generated.sources {
                let mut dict = VarDictionary::new();
                dict.set("name", &gstr(&source.name));
                dict.set("file", &gstr(&source.file.to_string_lossy()));
                sources.push(&dict);
            }
            generated.set("sources", &sources);
        }
        out.set("generated", &generated);
        out
    }

    /// Switches the Generated group on or off here. Returns an error text
    /// ("" when saved).
    #[func]
    fn set_generated_folded(&self, on: bool) -> GString {
        match runtime_cell::with(|rt| rt.set_generated_folded(&self.key, on)) {
            Some(Err(err)) => gstr(&err.to_string()),
            _ => GString::new(),
        }
    }

    /// Saves this repository's groups and the global groups switched off
    /// here (`groups` as in `folded_settings`); `folded_changed` follows on
    /// the next poll when the lists change. Returns an error text ("" when
    /// saved).
    #[func]
    fn set_repo_folded(
        &self,
        groups: Array<VarDictionary>,
        global_off: PackedStringArray,
    ) -> GString {
        let groups = convert::fold_groups(&groups);
        let off: Vec<String> = global_off
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect();
        match runtime_cell::with(|rt| rt.set_repo_folded(&self.key, groups, off)) {
            Some(Err(err)) => gstr(&err.to_string()),
            _ => GString::new(),
        }
    }

    /// Saves every repository's groups (see `set_repo_folded`).
    #[func]
    fn set_global_folded(&self, groups: Array<VarDictionary>) -> GString {
        let groups = convert::fold_groups(&groups);
        match runtime_cell::with(|rt| rt.set_global_folded(groups)) {
            Some(Err(err)) => gstr(&err.to_string()),
            _ => GString::new(),
        }
    }

    /// A group header's "Don't fold here": switches off this repository's
    /// group `name`, or the global one here. Returns an error text ("" when
    /// saved or when no group folds by that name).
    #[func]
    fn fold_off_here(&self, name: GString) -> GString {
        match runtime_cell::with(|rt| rt.fold_off_here(&self.key, &name.to_string())) {
            Some(Err(err)) => gstr(&err.to_string()),
            _ => GString::new(),
        }
    }

    /// How many changed files `patterns` fold, for Fold file…'s preview.
    #[func]
    fn folded_preview(&self, patterns: PackedStringArray) -> i64 {
        let group = FoldGroup {
            name: String::new(),
            patterns: patterns
                .as_slice()
                .iter()
                .map(ToString::to_string)
                .collect(),
            on: true,
        };
        self.read(|s| to_i64(s.folded_count(&group))).unwrap_or(0)
    }

    /// The templates Folded files offers: groups `{name, patterns, on}`.
    #[func]
    fn folded_templates(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        for group in folded::templates() {
            out.push(&convert::fold_group(&group));
        }
        out
    }

    // --- File lists as a folder tree ------------------------------------
    //
    // `list` is `changes`, `commit`, `compare` or `shelf:<oid>` (a shelf's
    // files); a list's mode is `AppCore.list_tree`. Rows change at once (no
    // signal).

    /// Opens or closes the folder `path` of `block` (a folder row's `block`
    /// and `path`; any folder of a compacted row names it) in `list` for the
    /// session; whether its rows changed.
    #[func]
    fn set_tree_folder_open(
        &self,
        list: GString,
        block: GString,
        path: GString,
        open: bool,
    ) -> bool {
        let (Some((list, shelf)), Some(block)) =
            (tree_list(&list), TreeBlock::parse(&block.to_string()))
        else {
            return false;
        };
        runtime_cell::with(|rt| {
            rt.set_tree_folder_open(
                &self.key,
                list,
                shelf.as_deref(),
                &block,
                &path.to_string(),
                open,
            )
        })
        .unwrap_or(false)
    }

    // A group's header or a folder shows a page of its files instead of a
    // diff. `of` is `{group}` or `{block, folder}` (`FoldingFileList.row_key`);
    // `{under}` is every changed file under a folder, in any list.

    /// The page of `of` in `list`: `{count, additions, deletions}`, both
    /// line totals -1 while none of its files has a count.
    #[func]
    fn files_page(&self, list: GString, of: VarDictionary) -> VarDictionary {
        let (Some((list, shelf)), Some(of)) = (tree_list(&list), page_of(&of)) else {
            return VarDictionary::new();
        };
        self.read(|s| {
            let (additions, deletions) =
                s.page_totals(list, shelf.as_deref(), &of)
                    .map_or((-1, -1), |(a, r)| {
                        (
                            i64::try_from(a).unwrap_or(i64::MAX),
                            i64::try_from(r).unwrap_or(i64::MAX),
                        )
                    });
            vdict! {
                "count" => to_i64(s.page_items(list, shelf.as_deref(), &of).len()),
                "additions" => additions,
                "deletions" => deletions,
            }
        })
        .unwrap_or_default()
    }

    /// Files `start..start + count` of the page of `of` in `list`:
    /// `{path, original_path, code, additions, deletions}`, the line counts
    /// -1 for a binary file or one not counted yet.
    #[func]
    fn files_page_rows(
        &self,
        list: GString,
        of: VarDictionary,
        start: i64,
        count: i64,
    ) -> Array<VarDictionary> {
        let (Some((list, shelf)), Some(of)) = (tree_list(&list), page_of(&of)) else {
            return Array::new();
        };
        let shelf = shelf.as_deref();
        let (start, count) = span(start, count);
        self.read(|s| {
            let mut rows = Array::new();
            for &item in s
                .page_items(list, shelf, &of)
                .iter()
                .skip(start)
                .take(count)
            {
                let row = match list {
                    TreeList::Changes => s
                        .changes_status()
                        .and_then(|status| status.changes.get(item))
                        .map(|change| convert::change_row(change, s)),
                    TreeList::Commit => s
                        .commit()
                        .and_then(|commit| commit.files.get(item))
                        .map(convert::commit_file_row),
                    TreeList::Compare => s
                        .compare()
                        .and_then(|compare| compare.shown_file(item))
                        .map(convert::compare_file_row),
                    TreeList::Shelf => shelf
                        .and_then(|oid| s.shelf_files(oid)?.get(item))
                        .map(convert::shelf_file),
                };
                let Some(mut row) = row else { continue };
                let (additions, deletions) = s
                    .page_count(list, shelf, item)
                    .map_or((-1, -1), |(a, r)| (i64::from(a), i64::from(r)));
                row.set("additions", additions);
                row.set("deletions", deletions);
                rows.push(&row);
            }
            rows
        })
        .unwrap_or_default()
    }

    /// The files of the page of `of` in `list`, in its order.
    #[func]
    fn files_page_paths(&self, list: GString, of: VarDictionary) -> PackedStringArray {
        let (Some((list, shelf)), Some(of)) = (tree_list(&list), page_of(&of)) else {
            return PackedStringArray::new();
        };
        let shelf = shelf.as_deref();
        self.read(|s| {
            s.page_items(list, shelf, &of)
                .iter()
                .filter_map(|&item| s.tree_item_path(list, shelf, item))
                .map(path_str)
                .collect()
        })
        .unwrap_or_default()
    }

    /// The Folded files group of `list` that holds the file `path`, or "".
    #[func]
    fn folded_group_of(&self, list: GString, path: GString) -> GString {
        let Some((list, shelf)) = tree_list(&list) else {
            return GString::new();
        };
        let path = PathBuf::from(path.to_string());
        self.read(|s| {
            let item = s.tree_item_of(list, shelf.as_deref(), &path)?;
            s.folded_rows(list)?
                .group_of_item(item)
                .map(|group| gstr(&group.name))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Counts the lines of the files of `of` in `list` in the background
    /// when their rows do not carry them (Changes, a shelf); `page_counted`
    /// follows.
    #[func]
    fn load_page_counts(&self, list: GString, of: VarDictionary) {
        let (Some((list, shelf)), Some(of)) = (tree_list(&list), page_of(&of)) else {
            return;
        };
        runtime_cell::with(|rt| rt.load_page_counts(&self.key, list, shelf.as_deref(), &of));
    }

    /// Opens (Expand all) or closes (Collapse all) every folder `list` shows
    /// now; whether its rows changed.
    #[func]
    fn set_tree_folders_open(&self, list: GString, open: bool) -> bool {
        let Some((list, shelf)) = tree_list(&list) else {
            return false;
        };
        runtime_cell::with(|rt| rt.set_tree_folders_open(&self.key, list, shelf.as_deref(), open))
            .unwrap_or(false)
    }

    /// Opens the closed folders holding `path` in `list`, so its row shows;
    /// whether the rows changed.
    #[func]
    fn reveal_tree_path(&self, list: GString, path: GString) -> bool {
        let Some((list, shelf)) = tree_list(&list) else {
            return false;
        };
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| rt.reveal_tree_path(&self.key, list, shelf.as_deref(), &path))
            .unwrap_or(false)
    }

    /// The files under the folder `path` of `block` in `list`, open or not,
    /// in the tree's order: what a folder row's check box and menu act on.
    #[func]
    fn tree_folder_paths(&self, list: GString, block: GString, path: GString) -> PackedStringArray {
        let (Some((list, shelf)), Some(block)) =
            (tree_list(&list), TreeBlock::parse(&block.to_string()))
        else {
            return PackedStringArray::new();
        };
        let path = path.to_string();
        self.read(|s| {
            let Some((_, folder)) = s
                .file_tree(list, shelf.as_deref())
                .and_then(|t| t.folder_at(&block, &path))
            else {
                return PackedStringArray::new();
            };
            folder
                .items
                .iter()
                .filter_map(|&i| s.tree_item_path(list, shelf.as_deref(), i))
                .map(path_str)
                .collect()
        })
        .unwrap_or_default()
    }

    /// The row of the folder `path` of `block` in `list` (any folder of a
    /// compacted row names it), or -1 inside a closed folder or group.
    #[func]
    fn tree_folder_row(&self, list: GString, block: GString, path: GString) -> i64 {
        let (Some((list, shelf)), Some(block)) =
            (tree_list(&list), TreeBlock::parse(&block.to_string()))
        else {
            return -1;
        };
        let path = path.to_string();
        self.read(|s| {
            s.file_tree(list, shelf.as_deref())?
                .row_of_folder(&block, &path)
                .map(to_i64)
        })
        .flatten()
        .unwrap_or(-1)
    }

    /// The row standing for file `path` in `list`: its own row, or while
    /// closed folders hold it the outermost one's; -1 when the list leaves
    /// it out or a closed Folded files group hides it.
    #[func]
    fn tree_row_of_path(&self, list: GString, path: GString) -> i64 {
        let Some((list, shelf)) = tree_list(&list) else {
            return -1;
        };
        let path = PathBuf::from(path.to_string());
        self.read(|s| {
            let item = s.tree_item_of(list, shelf.as_deref(), &path)?;
            s.file_tree(list, shelf.as_deref())?
                .shown_row_of_item(item)
                .map(to_i64)
        })
        .flatten()
        .unwrap_or(-1)
    }

    /// The files of `rows` of `list`, in row order, each once: a file row's
    /// file, a folder's and a Folded files group header's files (open or
    /// not). What a selection of rows acts on.
    #[func]
    fn tree_row_paths(&self, list: GString, rows: PackedInt32Array) -> PackedStringArray {
        let Some((list, shelf)) = tree_list(&list) else {
            return PackedStringArray::new();
        };
        let rows: Vec<usize> = rows
            .as_slice()
            .iter()
            .filter_map(|&r| usize::try_from(r).ok())
            .collect();
        self.read(|s| {
            let Some(tree) = s.file_tree(list, shelf.as_deref()) else {
                return PackedStringArray::new();
            };
            let none = FoldedRows::default();
            let folded = s.folded_rows(list).unwrap_or(&none);
            tree.row_items(&rows, folded)
                .into_iter()
                .filter_map(|i| s.tree_item_path(list, shelf.as_deref(), i))
                .map(path_str)
                .collect()
        })
        .unwrap_or_default()
    }

    // --- Ignore rules (docs/IGNORE_RULES.md) ---------------------------

    /// The rules offered for `paths`, relative to the `.gitignore` in `dir`
    /// ("" for the root), narrowest first. See `convert::ignore_suggestions`.
    #[func]
    fn ignore_suggestions(&self, paths: PackedStringArray, dir: GString) -> Array<VarDictionary> {
        let list = ignore::suggestions(&path_list(&paths), Path::new(&dir.to_string()));
        convert::ignore_suggestions(&list)
    }

    /// Folders with a `.gitignore` above every one of `paths`, "" (the root,
    /// listed even without one) first.
    #[func]
    fn ignore_files(&self, paths: PackedStringArray) -> PackedStringArray {
        runtime_cell::with(|rt| rt.ignore_files(&self.key, &path_list(&paths)))
            .unwrap_or_default()
            .iter()
            .map(|p| path_str(p))
            .collect()
    }

    /// Works out what `rule` (`{pattern, target, dir}`, see
    /// `convert::ignore_rule`) would do; `ignore_preview_ready(job)` follows.
    #[func]
    fn load_ignore_preview(&self, rule: VarDictionary) -> i64 {
        let Some(rule) = convert::ignore_rule(&rule) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.load_ignore_preview(&self.key, rule)).flatten())
    }

    /// See `convert::ignore_preview`; empty until it arrived.
    #[func]
    fn ignore_preview(&self) -> VarDictionary {
        runtime_cell::with(|rt| rt.ignore_preview(&self.key).map(convert::ignore_preview))
            .flatten()
            .unwrap_or_default()
    }

    /// Adds `rule` to its file. `untrack` is `keep`, `remove` (stop tracking
    /// the files it matches) or `refuse` (fail with `tracked_matches` when
    /// any are tracked). Label `ignore`.
    #[func]
    fn add_ignore_rule(&self, rule: VarDictionary, untrack: GString) -> i64 {
        let untrack = match untrack.to_string().as_str() {
            "keep" => Untrack::Keep,
            "remove" => Untrack::Remove,
            "refuse" => Untrack::RefuseIfTracked,
            _ => return -1,
        };
        let Some(rule) = convert::ignore_rule(&rule) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.add_ignore_rule(&self.key, rule, untrack)).flatten())
    }

    #[func]
    fn can_undo_ignore(&self) -> bool {
        runtime_cell::with(|rt| rt.can_undo_ignore(&self.key)).unwrap_or(false)
    }

    /// What `undo_ignore` would take back: `rule`, `hide` (edits hidden) or
    /// `show` (edits shown again); empty when nothing.
    #[func]
    fn ignore_undo_kind(&self) -> GString {
        runtime_cell::with(|rt| rt.ignore_undo_kind(&self.key).unwrap_or(""))
            .unwrap_or("")
            .into()
    }

    /// Takes back the most recent ignore edit. Label `undo ignore`.
    #[func]
    fn undo_ignore(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.undo_ignore(&self.key)).flatten())
    }

    // --- Ignore rules viewer ------------------------------------------

    /// Works out every ignore file, its lines and what each decides;
    /// `ignore_rules_ready(job)` follows.
    #[func]
    fn load_ignore_rules(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_ignore_rules(&self.key)).flatten())
    }

    /// While `open`, the rules are reloaded after every status (the viewer).
    #[func]
    fn watch_ignore_rules(&self, open: bool) {
        runtime_cell::with(|rt| rt.watch_ignore_rules(&self.key, open));
    }

    #[func]
    fn has_ignore_rules(&self) -> bool {
        self.read(|s| s.ignore_rules().is_some()).unwrap_or(false)
    }

    /// A rules load runs: reading the ignore files, or git's checks.
    #[func]
    fn ignore_rules_loading(&self) -> bool {
        self.read(|s| s.ignore_rules_loading()).unwrap_or(false)
    }

    /// Goes up each time `ignore_sources`, `ignore_lines` or `ignore_hidden`
    /// change; a reload that finds nothing new leaves it.
    #[func]
    fn ignore_rules_revision(&self) -> i64 {
        self.read(|s| i64::try_from(s.ignore_rules_revision()).unwrap_or(i64::MAX))
            .unwrap_or(0)
    }

    /// See `convert::ignore_sources`; empty until the rules arrived.
    #[func]
    fn ignore_sources(&self) -> Array<VarDictionary> {
        self.read(|s| s.ignore_view().map(convert::ignore_sources))
            .flatten()
            .unwrap_or_default()
    }

    /// Lines of source `source` (an index into `ignore_sources`); see
    /// `convert::ignore_lines`.
    #[func]
    fn ignore_lines(&self, source: i64) -> Array<VarDictionary> {
        let source = usize::try_from(source).unwrap_or(usize::MAX);
        self.read(|s| {
            let rules = s.ignore_view()?;
            let src = rules.source(source)?;
            Some(convert::ignore_lines(&src.lines, rules.checked))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Rows `ignore_hidden` has for line `line` of source `source`.
    #[func]
    fn ignore_hidden_count(&self, source: i64, line: i64) -> i64 {
        let (source, line) = (index(source), index(line));
        self.read(|s| {
            let line = s.ignore_view()?.line(source, line)?;
            Some(to_i64(line.tracked.len() + line.hidden.len()))
        })
        .flatten()
        .unwrap_or(0)
    }

    /// Rows `start..start + count` of what line `line` of source `source`
    /// decides; see `convert::ignore_hidden`.
    #[func]
    fn ignore_hidden(
        &self,
        source: i64,
        line: i64,
        start: i64,
        count: i64,
    ) -> Array<VarDictionary> {
        let (source, line) = (index(source), index(line));
        let (start, count) = (index(start), index(count));
        self.read(|s| {
            let line = s.ignore_view()?.line(source, line)?;
            Some(convert::ignore_hidden(line, start, count))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Removes a rule line (undoable). Label `remove ignore rule`; -1 for a
    /// comment or blank line.
    #[func]
    fn remove_ignore_rule(&self, source: i64, line: i64) -> i64 {
        let (source, line) = (index(source), index(line));
        job_id(runtime_cell::with(|rt| rt.remove_ignore_rule(&self.key, source, line)).flatten())
    }

    /// Stops tracking the tracked files a line matches (undoable). Label
    /// `stop tracking ignored files`.
    #[func]
    fn untrack_ignored(&self, source: i64, line: i64) -> i64 {
        let (source, line) = (index(source), index(line));
        job_id(runtime_cell::with(|rt| rt.untrack_ignored(&self.key, source, line)).flatten())
    }

    // --- Hidden local edits (skip-worktree) ---------------------------

    /// Tracked files whose local edits are hidden, from the last status.
    #[func]
    fn edits_hidden(&self) -> PackedStringArray {
        runtime_cell::with(|rt| {
            rt.edits_hidden(&self.key)
                .iter()
                .map(|p| path_str(p))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Whether "Hide my edits" can take every one of `paths`: modified
    /// files HEAD has, none conflicted.
    #[func]
    fn can_hide_edits(&self, paths: PackedStringArray) -> bool {
        let paths = path_list(&paths);
        runtime_cell::with(|rt| rt.hideable_edits(&self.key, &paths)).unwrap_or(false)
    }

    /// Keeps `paths` tracked but hides their local edits (undoable; staged
    /// content is unstaged first). Label `hide edits`.
    #[func]
    fn hide_edits(&self, paths: PackedStringArray) -> i64 {
        let paths = path_list(&paths);
        job_id(runtime_cell::with(|rt| rt.hide_edits(&self.key, &paths)).flatten())
    }

    /// Shows the hidden local edits of `paths` again (undoable). Label
    /// `show edits`.
    #[func]
    fn show_edits(&self, paths: PackedStringArray) -> i64 {
        let paths = path_list(&paths);
        job_id(runtime_cell::with(|rt| rt.show_edits(&self.key, &paths)).flatten())
    }

    /// The files whose hidden edits a failed pull, merge, rebase or switch
    /// names in `stderr` (as local changes it would overwrite).
    #[func]
    fn edits_hidden_in(&self, stderr: GString) -> PackedStringArray {
        runtime_cell::with(|rt| {
            rt.edits_hidden_in(&self.key, &stderr.to_string())
                .iter()
                .map(|p| path_str(p))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Makes git stop ignoring `path`, a row of the Ignored files chip
    /// (undoable). Label `stop ignoring`.
    #[func]
    fn stop_ignoring(&self, path: GString) -> i64 {
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| rt.stop_ignoring(&self.key, &path)).flatten())
    }

    /// How Stop ignoring would go for `path`: `{action: "remove"|"negate",
    /// source, line, pattern, negation, target}`; empty when it cannot.
    #[func]
    fn stop_ignoring_plan(&self, path: GString) -> VarDictionary {
        let path = PathBuf::from(path.to_string());
        self.read(|s| {
            let rules = s.ignore_rules()?;
            let (source, line) = rules.ignored_by(&path)?;
            let (src, at) = (rules.source(source)?, rules.line(source, line)?);
            let entry = rules
                .ignored
                .iter()
                .map(|(e, _)| e)
                .find(|e| e.path == path)?;
            let mut out = vdict! {
                "source" => &gstr(&src.name),
                "line" => to_i64(at.number),
                "pattern" => &gstr(&at.text),
            };
            match ignore::unignore(src, at, entry) {
                ignore::Unignore::RemoveLine => out.set("action", "remove"),
                ignore::Unignore::Negate { target, line } => {
                    out.set("action", "negate");
                    out.set("negation", &gstr(&line));
                    out.set(
                        "target",
                        match target {
                            ignore::IgnoreTarget::Shared { .. } => "shared",
                            ignore::IgnoreTarget::Local => "local",
                            ignore::IgnoreTarget::Global => "global",
                        },
                    );
                }
            }
            Some(out)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The rule lines of template `name` the file of `rule`'s target lacks
    /// (`{target, dir}` as `add_ignore_rule` takes), one per line ("" when it
    /// has them all, or before the files were read).
    #[func]
    fn ignore_template_lines(&self, name: GString, rule: VarDictionary) -> GString {
        let Some(target) = convert::ignore_rule(&rule).map(|r| r.target) else {
            return GString::new();
        };
        runtime_cell::with(|rt| rt.ignore_template_lines(&self.key, &name.to_string(), &target))
            .flatten()
            .map(|s| gstr(&s))
            .unwrap_or_default()
    }

    /// A folder of untracked files worth ignoring: `{folder, count}`, or
    /// empty.
    #[func]
    fn ignore_hint(&self) -> VarDictionary {
        runtime_cell::with(|rt| rt.ignore_hint(&self.key))
            .flatten()
            .map(|(folder, count)| {
                vdict! {
                    "folder" => &path_str(&folder),
                    "count" => to_i64(count),
                }
            })
            .unwrap_or_default()
    }

    /// Whether `commit(…, amend)` can run now (the summary aside).
    #[func]
    fn can_commit(&self, amend: bool) -> bool {
        self.read(|s| s.can_commit(amend)).unwrap_or(false)
    }

    /// Why the selection cannot be committed now (`Nothing included`,
    /// `Resolve conflicts first`, ...), or "" when it can (the summary aside).
    #[func]
    fn commit_block_reason(&self, amend: bool) -> GString {
        match self.read(|s| s.commit_block_reason(amend)) {
            Some(reason) => GString::from(reason.unwrap_or_default()),
            None => GString::from("Opening the repository"),
        }
    }

    /// Commits the selection (or amends HEAD with it) through a temporary
    /// index. Returns the job id, or -1 when the summary is empty or nothing
    /// can be committed. The result arrives as `job_finished` with label
    /// `commit`; hook output is in the error's stderr.
    #[func]
    fn commit(&self, summary: GString, body: GString, amend: bool) -> i64 {
        let Some(message) = commit_message(&summary.to_string(), &body.to_string()) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.commit(&self.key, message, amend)).flatten())
    }

    /// [`Self::commit`] without the pre-commit and commit-msg hooks
    /// (`--no-verify`), after a hook rejected the commit (error kind
    /// `hook_rejected`).
    #[func]
    fn commit_skipping_hooks(&self, summary: GString, body: GString, amend: bool) -> i64 {
        let Some(message) = commit_message(&summary.to_string(), &body.to_string()) else {
            return -1;
        };
        let options = CommitOptions {
            amend,
            skip_hooks: true,
            ..CommitOptions::default()
        };
        job_id(runtime_cell::with(|rt| rt.commit_with(&self.key, message, options)).flatten())
    }

    /// Commit empty: a commit without changes (`--allow-empty`), only with
    /// nothing ticked (`commit_empty_block_reason`); `skip_hooks` and
    /// `unsigned` as after a failed commit. Label `commit`.
    #[func]
    fn commit_empty(
        &self,
        summary: GString,
        body: GString,
        skip_hooks: bool,
        unsigned: bool,
    ) -> i64 {
        let Some(message) = commit_message(&summary.to_string(), &body.to_string()) else {
            return -1;
        };
        let options = CommitOptions {
            skip_hooks,
            unsigned,
            empty: true,
            ..CommitOptions::default()
        };
        job_id(runtime_cell::with(|rt| rt.commit_with(&self.key, message, options)).flatten())
    }

    /// Why an empty commit cannot be made now (`Untick every file first`,
    /// ...), or "" when it can (the summary aside).
    #[func]
    fn commit_empty_block_reason(&self) -> GString {
        match self.read(|s| s.commit_empty_block_reason()) {
            Some(reason) => GString::from(reason.unwrap_or_default()),
            None => GString::from("Opening the repository"),
        }
    }

    /// Whether commits made in this repository get your `Signed-off-by`
    /// line (kept per repository, shared by its worktrees).
    #[func]
    fn sign_off(&self) -> bool {
        runtime_cell::with(|rt| rt.sign_off(&self.key)).unwrap_or(false)
    }

    /// Turns Sign off on or off for this repository. Returns whether it
    /// changed (`Core.library_changed` follows).
    #[func]
    fn set_sign_off(&self, on: bool) -> bool {
        runtime_cell::with(|rt| rt.set_sign_off(&self.key, on)).unwrap_or(false)
    }

    /// Reads HEAD's newest `count` commits without the history graph; they
    /// arrive as `recent_commits_loaded`. Returns the job id, or -1 before
    /// the repository is open.
    #[func]
    fn load_recent_commits(&self, count: i64) -> i64 {
        let count = usize::try_from(count).unwrap_or(0);
        job_id(runtime_cell::with(|rt| rt.load_recent_commits(&self.key, count)).flatten())
    }

    /// Finds the commit `rev` names (a hash, `HEAD~3`, `v1.2^`…); it arrives
    /// as `revision_found`. A newer lookup cancels this one, as `cancel_job`
    /// does. Returns the job id, or -1 before the repository is open.
    #[func]
    fn find_revision(&self, rev: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.find_revision(&self.key, &rev.to_string())).flatten())
    }

    /// Looks for the file (or folder, ending in `/`) `path` in the version Files shows and, going back
    /// from each of `revs` in turn, for the last commit that has it (none for
    /// an empty list); it arrives as `file_located`. A newer lookup cancels
    /// this one. Returns the job id, or -1 before the repository is open.
    #[func]
    fn locate_file(&self, path: GString, revs: PackedStringArray) -> i64 {
        let revs = revs.as_slice().iter().map(ToString::to_string).collect();
        job_id(
            runtime_cell::with(|rt| rt.locate_file(&self.key, &path.to_string(), revs)).flatten(),
        )
    }

    /// Reads the commit message template (`commit.template`); it arrives as
    /// `commit_template_loaded` (empty when there is none). Returns the job
    /// id, or -1 before the repository is open.
    #[func]
    fn load_commit_template(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_commit_template(&self.key)).flatten())
    }

    #[func]
    fn begin_amend(&self, head: GString) -> i64 {
        job_id(runtime_cell::with(|rt| rt.begin_amend(&self.key, &head.to_string())).flatten())
    }

    #[func]
    fn cancel_amend(&self) {
        runtime_cell::with(|rt| rt.cancel_amend(&self.key));
    }

    #[func]
    fn is_amending(&self) -> bool {
        self.read(|s| s.is_amending()).unwrap_or(false)
    }

    #[func]
    fn amend_requires_force_push(&self) -> bool {
        self.read(|s| s.amend_requires_force_push())
            .unwrap_or(false)
    }

    /// Reads HEAD's message; arrives as `head_message_loaded`.
    #[func]
    fn load_head_message(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_head_message(&self.key)).flatten())
    }

    /// Whether a status has been read (the first one can take a while).
    #[func]
    fn has_status(&self) -> bool {
        self.read(|state| state.status().is_some()).unwrap_or(false)
    }

    /// Whether the branches and tags have been read.
    #[func]
    fn has_refs(&self) -> bool {
        self.read(|state| state.refs().is_some()).unwrap_or(false)
    }

    /// Whether the status is being read again (after a file change, a job or
    /// focus): what Changes shows may be about to change.
    #[func]
    fn status_refreshing(&self) -> bool {
        self.read(|state| {
            state
                .refreshing()
                .contains(gitbello_core::jobs::RefreshKind::Status)
        })
        .unwrap_or(false)
    }

    /// The tracked file (relative to the worktree, `/`-separated) another
    /// program is still writing while the status refresh waits for it to
    /// settle; empty when none does (`refreshing_changed` on change).
    #[func]
    fn status_held_file(&self) -> GString {
        self.read(|state| {
            state
                .held_file()
                .map(|file| file.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default()
        })
        .unwrap_or_default()
        .as_str()
        .into()
    }

    /// Whether the history is loading again behind the rows shown.
    #[func]
    fn graph_reloading(&self) -> bool {
        self.read(|state| state.graph_reloading()).unwrap_or(false)
    }

    /// Whether the History view shows this session: a hidden history does not
    /// reload until it is shown again.
    #[func]
    fn set_history_visible(&self, visible: bool) {
        runtime_cell::with(|rt| rt.set_history_visible(&self.key, visible));
    }

    #[func]
    fn set_history_all_branches(&self, all: bool) {
        let scope = if all {
            gitbello_core::graph::HistoryScope::AllBranches
        } else {
            gitbello_core::graph::HistoryScope::CurrentBranch
        };
        runtime_cell::with(|rt| rt.set_history_scope(&self.key, scope));
    }

    #[func]
    fn history_info(&self) -> VarDictionary {
        self.read(|state| {
            let info = state.history_tracking();
            vdict! {
                "all_branches" => state.history_scope() == gitbello_core::graph::HistoryScope::AllBranches,
                "ready" => info.is_some(),
                "upstream" => &gstr(info.and_then(|i| i.upstream.as_deref()).unwrap_or("")),
                "gone" => info.is_some_and(|i| i.upstream_gone),
                "outgoing" => to_i64(info.map_or(0, |i| i.outgoing.len())),
            }
        }).unwrap_or_default()
    }

    #[func]
    fn graph_find_commit(&self, oid: GString) -> i64 {
        self.read(|state| state.history_index()?.row_for_oid(&oid.to_string()))
            .flatten()
            .filter(|&row| row < self.reported_rows)
            .map_or(-1, to_i64)
    }

    #[func]
    fn commit_is_outgoing(&self, oid: GString) -> bool {
        self.read(|state| state.is_outgoing(&oid.to_string()))
            .unwrap_or(false)
    }

    /// Rows reported through `graph_changed` so far.
    #[func]
    fn graph_row_count(&self) -> i64 {
        to_i64(self.reported_rows)
    }

    /// Full parent object ids mapped to their reported graph rows; unresolved
    /// parents and invalid source rows are omitted.
    #[func]
    fn graph_parent_rows(&self, row: i64) -> VarDictionary {
        let Ok(row) = usize::try_from(row) else {
            return VarDictionary::new();
        };
        if row >= self.reported_rows {
            return VarDictionary::new();
        }
        self.read(|state| {
            let mut rows = VarDictionary::new();
            let Some(index) = state.history_index() else {
                return rows;
            };
            if let Some(commit) = index.commit(row) {
                for parent in commit.parent_rows {
                    if parent < self.reported_rows {
                        rows.set(&gstr(&to_hex(index.hash(parent))), to_i64(parent));
                    }
                }
            }
            rows
        })
        .unwrap_or_default()
    }

    /// Visible slice of the graph. Each row is a Dictionary with `row`, `hash`,
    /// `subject`, `author`, `email`, `time` (unix seconds), `coauthors`
    /// (`[{name, email}]`, the author left out), `column`, `color`,
    /// `width` (columns used), `segments` (PackedInt32Array of
    /// `kind, from, to, color` quadruples; kind 0 = pass, 1 = in, 2 = out,
    /// plus 4 for an edge that skips commits hidden by only-matches),
    /// `refs` (`{name, kind, is_head, remote, remotes}` labels; kind is branch,
    /// remote or tag; `remote` names a remote branch's remote; `remotes` lists
    /// the remote branches merged into a local one)
    /// `match` (whether the history search matches it; false without one),
    /// `in_head`, `outgoing`, `merge` (two or more parents), and for a commit
    /// HEAD lacks `other_refs`, how many branches have it (or tags, when no
    /// branch does; 0 otherwise), and `other_ref`, the first one's label
    /// (`commit_other_refs` lists them).
    #[func]
    fn graph_rows(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let start = usize::try_from(start).unwrap_or(0);
        let count = usize::try_from(count)
            .unwrap_or(0)
            .min(self.reported_rows.saturating_sub(start));
        self.read(|state| {
            let mut rows = Array::new();
            let Some(index) = state.history_index() else {
                return rows;
            };
            for (offset, layout) in index.layouts(start, count).iter().enumerate() {
                let row = start + offset;
                let Some(commit) = index.commit(row) else {
                    break;
                };
                let hash = to_hex(commit.hash);
                let others = state.branches_outside_head(&hash);
                let mut segments = PackedInt32Array::new();
                for segment in &layout.segments {
                    segments.push(segment.kind as i32 | if segment.gap { 4 } else { 0 });
                    segments.push(i32::from(segment.from));
                    segments.push(i32::from(segment.to));
                    segments.push(i32::from(segment.color));
                }
                rows.push(&vdict! {
                    "row" => to_i64(row),
                    "hash" => &gstr(&hash),
                    "subject" => &gstr(commit.subject),
                    "author" => &gstr(commit.author_name),
                    "email" => &gstr(commit.author_email),
                    "time" => commit.author_time,
                    "coauthors" => &convert::identities(&commit.coauthors),
                    "column" => i64::from(layout.column),
                    "color" => i64::from(layout.color),
                    "width" => i64::from(layout.width()),
                    "segments" => &segments,
                    "refs" => &convert::labels(state.labels(&hash)),
                    "match" => state.history_is_match(row),
                    "in_head" => state.in_head(&hash),
                    "outgoing" => state.is_outgoing(&hash),
                    "merge" => index.is_merge(row),
                    "other_refs" => to_i64(others.len()),
                    "other_ref" => &others.first().map(convert::label).unwrap_or_default(),
                });
            }
            rows
        })
        .unwrap_or_default()
    }

    /// The branches that have commit `hash`, which HEAD lacks, as labels
    /// (see `graph_rows`' `refs`; a local branch and its remote branch are
    /// one), or the tags when no branch has it.
    #[func]
    fn commit_other_refs(&self, hash: GString) -> Array<VarDictionary> {
        self.read(|state| convert::labels(state.branches_outside_head(&hash.to_string())))
            .unwrap_or_default()
    }

    /// Finds the commits whose subject, author or co-author name or email contains `query`
    /// (any case), or whose hash starts with it (4+ hex digits). Results
    /// arrive with `search_changed`; the search follows the graph as it loads
    /// and reruns when it reloads. A blank query ends it.
    #[func]
    fn search_commits(&self, query: GString) {
        runtime_cell::with(|rt| rt.search_commits(&self.key, &query.to_string()));
    }

    /// Searches History for `text` (as `search_commits`, whole messages
    /// included) among the commits that touched any of `paths` (from the
    /// top of the worktree; globs allowed). Both empty end the search.
    #[func]
    fn search_history(&self, text: GString, paths: PackedStringArray) {
        let query = HistoryQuery::text_and_paths(
            &text.to_string(),
            paths.as_slice().iter().map(GString::to_string).collect(),
        );
        runtime_cell::with(|rt| rt.search_history(&self.key, query));
    }

    /// Searches History for `text` among the commits that match every kind
    /// of `filters` (qualifier tokens, `Core.history_filter`: `author:`,
    /// `since:`, `until:`, `on:`, `merges:`, `path:`; one kind's chips widen,
    /// kinds narrow). Dates are read now, in a local time `offset` seconds
    /// east of UTC. Invalid tokens are left out; nothing left ends the search.
    #[func]
    fn search_history_filters(&self, text: GString, filters: PackedStringArray, offset: i64) {
        let filters: Vec<HistoryFilter> = filters
            .as_slice()
            .iter()
            .filter_map(|token| HistoryFilter::parse(&token.to_string()))
            .collect();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let query = HistoryQuery::with_filters(&text.to_string(), &filters, now, offset);
        runtime_cell::with(|rt| rt.search_history(&self.key, query));
    }

    /// The history search: `{query, paths, matches, searched, done,
    /// filtered, pending, error, unknown_refs, elsewhere, unreachable}` (match count, rows
    /// searched from the top; `filtered`: History lists only the matches;
    /// `pending`: a new list of them is on its way; `error`: a git pass
    /// failed, kept while it runs again; `unknown_refs`: the `on:` names
    /// that are no branch or tag; `elsewhere`: hashes of the commits the text names as a
    /// revision or a branch or tag name that the history doesn't list but a
    /// ref reaches; `unreachable`: the text resolves to a commit no ref
    /// reaches); `{}` without a search.
    #[func]
    fn search_info(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            let state = rt.repo(&self.key)?;
            let Some(search) = state.search() else {
                return Some(VarDictionary::new());
            };
            let paths: PackedStringArray = search
                .history_query()
                .paths
                .iter()
                .map(|p| gstr(p))
                .collect();
            Some(vdict! {
                "query" => &gstr(search.query()),
                "paths" => &paths,
                "matches" => to_i64(search.match_count()),
                "searched" => to_i64(search.searched()),
                "done" => search.is_done(),
                "filtered" => state.history_filter().is_some(),
                "pending" => rt.history_filter_pending(&self.key),
                "error" => &gstr(&state.search_error().unwrap_or_default()),
                "unknown_refs" => &search.unknown_refs().iter().map(|name| gstr(name)).collect::<PackedStringArray>(),
                "elsewhere" => &search.elsewhere().iter().map(|oid| gstr(oid)).collect::<PackedStringArray>(),
                "unreachable" => search.unreachable(),
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Lists the tracked paths for `history_path_completions` (again when
    /// the last list is old); `search_changed` says when it lands.
    #[func]
    fn load_history_paths(&self) {
        runtime_cell::with(|rt| rt.load_history_paths(&self.key));
    }

    /// Up to `limit` tracked paths (folders end in `/`) for History's path
    /// field: those starting with `typed`, then those with a folder or name
    /// starting with it.
    #[func]
    fn history_path_completions(&self, typed: GString, limit: i64) -> PackedStringArray {
        let limit = usize::try_from(limit).unwrap_or(0);
        self.read(|state| {
            state
                .history_path_completions(&typed.to_string(), limit)
                .iter()
                .map(|p| gstr(p))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Up to `limit` completions for the word typed in History's field as
    /// `{token, key, value, detail, kind}`: qualifier keys (`token` is
    /// `author:`, `value` empty), their values (authors by commits, with an
    /// email as `detail`; branches and tags, `kind` `branch`, `tag` or
    /// `remote`; dates; `only`/`none`) and tracked paths
    /// (`path:` tokens; once `load_history_paths` listed them).
    #[func]
    fn history_filter_completions(&self, typed: GString, limit: i64) -> Array<VarDictionary> {
        let limit = usize::try_from(limit).unwrap_or(0);
        self.read(|state| completions(&state.history_filter_completions(&typed.to_string(), limit)))
            .unwrap_or_default()
    }

    /// At most `limit` completions for the word typed in Search's field, as
    /// `history_filter_completions` gives them: `path:` and `-path:` with
    /// the tracked paths (once `load_history_paths` listed them).
    #[func]
    fn search_filter_completions(&self, typed: GString, limit: i64) -> Array<VarDictionary> {
        let limit = usize::try_from(limit).unwrap_or(0);
        self.read(|state| completions(&state.search_filter_completions(&typed.to_string(), limit)))
            .unwrap_or_default()
    }

    /// The command palette's best `limit` files for `query` as `{path,
    /// score, code}`: the tracked files (once `load_history_paths` listed
    /// them) and the changed ones, whose change code `code` gives ("" for an
    /// unchanged file). `score` compares with `Core.fuzzy_scores`.
    #[func]
    fn palette_files(&self, query: GString, limit: i64) -> Array<VarDictionary> {
        let limit = usize::try_from(limit).unwrap_or(0).min(64);
        self.read(|state| {
            let files = state.palette_files(&query.to_string(), limit);
            let status = state.changes_status();
            files
                .iter()
                .map(|file| {
                    let wanted = PathBuf::from(&file.path);
                    let change = status.and_then(|st| st.changes.iter().find(|c| c.path == wanted));
                    vdict! {
                        "path" => &gstr(&file.path),
                        "score" => i64::from(file.score),
                        "code" => change.map_or("", change_code),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Those of `paths` that are tracked or changed now (tracked ones once
    /// `load_history_paths` listed them): which recent file picks the
    /// palette still shows.
    #[func]
    fn palette_paths_present(&self, paths: PackedStringArray) -> PackedStringArray {
        let asked: Vec<String> = paths.as_slice().iter().map(GString::to_string).collect();
        self.read(|state| {
            state
                .palette_paths_present(&asked)
                .iter()
                .map(|p| gstr(p))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Where the history search's matches are among the rows reported so
    /// far, in `buckets` slices from the top: one byte each, 1 for a match.
    #[func]
    fn search_overview(&self, buckets: i64) -> PackedByteArray {
        let buckets = usize::try_from(buckets).unwrap_or(0).min(16_384);
        let rows = self.reported_rows;
        self.read(|state| state.history_match_overview(rows, buckets))
            .map(|flags| PackedByteArray::from(flags.as_slice()))
            .unwrap_or_default()
    }

    /// Position of graph row `row` among the matches (0-based), or -1.
    #[func]
    fn search_match_index(&self, row: i64) -> i64 {
        let Ok(row) = usize::try_from(row) else {
            return -1;
        };
        self.read(|state| state.history_match_index(row))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// The next match after graph row `row` (before it when not `forward`),
    /// wrapping around, among the rows reported so far; -1 without matches.
    #[func]
    fn next_match(&self, row: i64, forward: bool) -> i64 {
        let row = usize::try_from(row).unwrap_or(0);
        let limit = self.reported_rows;
        self.read(|state| state.history_next_match(row, forward, limit))
            .flatten()
            .map_or(-1, to_i64)
    }

    /// Load timings and index size, for the status bar and benchmarks.
    #[func]
    fn load_stats(&self) -> VarDictionary {
        self.read(|state| {
            let Some(loader) = state.graph() else {
                return VarDictionary::new();
            };
            let progress = loader.progress();
            let index = loader.index();
            let memory = index.memory();
            let ms = |d: Option<std::time::Duration>| d.map_or(-1.0, |d| d.as_secs_f64() * 1e3);
            vdict! {
                "rows" => to_i64(progress.rows),
                "first_page_ms" => ms(progress.first_page),
                "total_ms" => ms(progress.total),
                "max_lanes" => to_i64(index.max_width()),
                "index_bytes" => to_i64(memory.index_bytes),
                "string_bytes" => to_i64(memory.string_bytes),
            }
        })
        .unwrap_or_default()
    }
}

/// `commit` is the commit file diff; anything else the Changes diff.
/// `changes`, `commit` or `compare`.
/// The slot id the minimap and change-row calls take for the blame.
const BLAME_SLOT: &str = "blame";

/// The find slot `id` names: `blame`, else a diff's (see `parse_slot`).
fn parse_find_slot(id: &GString, generation: impl Fn(StreamHost) -> u64) -> FindSlot {
    if *id == BLAME_SLOT {
        FindSlot::Blame
    } else {
        FindSlot::Diff(parse_slot(id, generation))
    }
}

/// A stream file no card names: what a stale or malformed card address
/// reads as (nothing).
const NO_STREAM_FILE: u32 = u32::MAX;

/// The diff slot `id` names: `changes`, `commit`, `compare`, `search`,
/// `files` (the Files view's open file), or
/// an All files card's `<host>#<generation>:<file>`, which names its file
/// only while the host's stream is at `generation(host)`.
fn parse_slot(id: &GString, generation: impl Fn(StreamHost) -> u64) -> DiffSlot {
    if *id == "commit" {
        return DiffSlot::Commit;
    } else if *id == "compare" {
        return DiffSlot::Compare;
    } else if *id == "search" {
        return DiffSlot::Search;
    } else if *id == "files" {
        return DiffSlot::Files;
    }
    let text = id.to_string();
    let Some((host, card)) = text.split_once('#') else {
        return DiffSlot::Changes;
    };
    let Some(host) = StreamHost::parse(host) else {
        return DiffSlot::Changes;
    };
    let file = card
        .split_once(':')
        .filter(|(g, _)| g.parse::<u64>().ok() == Some(generation(host)))
        .and_then(|(_, file)| file.parse::<u32>().ok());
    DiffSlot::Stream(host, file.unwrap_or(NO_STREAM_FILE))
}

/// The slot id of the draft's `target` (empty without a draft).
fn draft_slot_id(s: &RepoState, target: Option<DiffSlot>) -> GString {
    match target {
        None => GString::new(),
        Some(DiffSlot::Stream(host, file)) => stream_slot(
            host,
            s.stream_generation(host),
            usize::try_from(file).unwrap_or(usize::MAX),
        ),
        Some(DiffSlot::Search) => gstr("search"),
        Some(DiffSlot::Files) => gstr("files"),
        // Never drafted: see `draft_editable_in`.
        Some(DiffSlot::Commit | DiffSlot::Compare) => GString::new(),
        Some(DiffSlot::Changes) => gstr("changes"),
    }
}

fn path_bufs(paths: &PackedStringArray) -> Vec<PathBuf> {
    let paths = paths.as_slice().iter();
    paths.map(|p| PathBuf::from(p.to_string())).collect()
}

/// `draft_status`'s dictionary.
fn draft_status_dict(s: &RepoState, status: &DraftStatus, draft: Option<&Draft>) -> VarDictionary {
    vdict! {
        "ready" => status.ready,
        "loading" => status.loading,
        "dirty" => status.dirty,
        "conflict" => status.conflict,
        "saving" => status.saving,
        "can_undo" => status.can_undo,
        "can_redo" => status.can_redo,
        "error" => &gstr(status.error.map_or("", |e| e.message())),
        "caret" => caret_out(status.caret),
        "lines" => to_i64(draft.map_or(0, |d| d.line_count())),
        "indent_unit" => &gstr(draft.map_or("\t", |d| d.indent_unit())),
        "diff_us" => i64::try_from(status.diff_us).unwrap_or(i64::MAX),
        "matches_git" => status.matches_git,
        "slot" => &draft_slot_id(s, status.target),
        "path" => &path_str(&status.path),
    }
}

/// Whether `slot` is a Changes All files card.
fn changes_card(slot: DiffSlot) -> bool {
    matches!(slot, DiffSlot::Stream(StreamHost::Changes, _))
}

/// `lines` as indices (negative ones dropped).
fn line_indices(lines: &PackedInt32Array) -> Vec<usize> {
    lines
        .as_slice()
        .iter()
        .filter_map(|&l| usize::try_from(l).ok())
        .collect()
}

/// The slot id of `host`'s stream file `file` at `generation`.
fn stream_slot(host: StreamHost, generation: u64, file: usize) -> GString {
    gstr(&format!("{}#{generation}:{file}", host.id()))
}

/// The stream host `id` names (`commit`, `compare`, `shelf`, `changes`).
fn parse_host(id: &GString) -> Option<StreamHost> {
    StreamHost::parse(&id.to_string())
}

/// A stream generation for GDScript.
fn generation_out(generation: u64) -> i64 {
    i64::try_from(generation).unwrap_or(i64::MAX)
}

/// Where a stream step starts: a row, -1 the card's top, -2 just arrived.
fn stream_from(row: i64) -> StreamFrom {
    match usize::try_from(row) {
        Ok(row) => StreamFrom::Row(row),
        Err(_) if row == -2 => StreamFrom::Arrive,
        Err(_) => StreamFrom::Top,
    }
}

/// A stream row of `host`'s file `file` (see `stream_entries`): the host
/// list's row for it with the card's state.
fn stream_file_row(
    s: &RepoState,
    host: StreamHost,
    file: usize,
    collapsed: bool,
    folded: bool,
) -> Option<VarDictionary> {
    let info = s.stream_list(host)?.file(file)?;
    let mut row = match host {
        StreamHost::Commit => convert::commit_file_row(s.commit()?.files.get(file)?),
        StreamHost::Compare => {
            let shown = s.compare()?.shown_comparison()?;
            convert::compare_file_row(shown.files.get(file)?)
        }
        StreamHost::Shelf => {
            let files = s.shelf_files(s.stream_shelf()?)?;
            convert::shelf_files(files.get(file..=file)?).get(0)?
        }
        StreamHost::Changes => {
            let mut row = convert::change_row(s.stream_change(file)?, s);
            row.set("conflicted", info.conflicted);
            row
        }
    };
    let shape = file_shape(s, host, file)?;
    row.set("kind", "file");
    row.set("file", to_i64(file));
    row.set("slot", &stream_slot(host, s.stream_generation(host), file));
    row.set("folded", folded);
    row.set("count_lines", s.counts_lines(&info.path));
    row.set("collapsed", collapsed);
    let state = usize::try_from(shape.state)
        .ok()
        .and_then(|i| STREAM_STATES.get(i))
        .copied()
        .unwrap_or("none");
    row.set("state", state);
    row.set("rows", shape.rows);
    row.set("split_rows", shape.split_rows);
    row.set("estimate", shape.estimate);
    row.set("estimate_split", shape.estimate_split);
    Some(row)
}

/// Numbers per row of `stream_shape`.
const SHAPE: usize = 9;

/// A stream file's `state` ids, by `FileShape::state`.
const STREAM_STATES: [&str; 4] = ["none", "loading", "ready", "error"];

/// What a stream file's height needs (see `stream_shape`).
#[derive(Default)]
struct FileShape {
    /// An index into [`STREAM_STATES`].
    state: i64,
    rows: i64,
    split_rows: i64,
    estimate: i64,
    estimate_split: i64,
    stat: Option<(u32, u32)>,
}

fn file_shape(s: &RepoState, host: StreamHost, file: usize) -> Option<FileShape> {
    let info = s.stream_list(host)?.file(file)?;
    let slot = DiffSlot::Stream(host, u32::try_from(file).ok()?);
    let diff = s.diff_in(slot);
    // A conflicted card's resolver: its rows once read (a card without
    // blocks shows a message, no rows).
    if let Some(conflict) = s.resolver_in(slot) {
        let state = match (conflict.file(), conflict.error()) {
            (_, Some(_)) if !conflict.is_loading() => 3,
            (None, _) => 1,
            (Some(_), _) => 2,
        };
        let rows = |split: bool| {
            conflict.file().map_or(-1, |_| {
                let layout = conflict.layout();
                to_i64(if split {
                    layout.split.len()
                } else {
                    layout.unified.len()
                })
            })
        };
        let guess = info
            .stat
            .map_or(-1, |(a, r)| i64::from(a) + i64::from(r) + 7);
        return Some(FileShape {
            state,
            rows: rows(false),
            split_rows: rows(true),
            estimate: guess,
            estimate_split: guess,
            stat: info.stat,
        });
    }
    // A card loading again (a Changes file edited, HEAD moved) stays ready
    // with its last diff until the new one lands, so its height holds.
    let state = match diff {
        None => 0,
        Some(d) if d.error().is_some() && !d.is_loading() => 3,
        Some(d) if d.diff().is_none() => 1,
        Some(_) => 2,
    };
    let rows = |split: bool| {
        diff.filter(|d| d.diff().is_some())
            .map_or(-1, |d| to_i64(d.layout().row_count(split)))
    };
    // A hunk's header and context before the stats are read.
    let (estimate, estimate_split) = match info.stat {
        Some((added, removed)) => (
            i64::from(added) + i64::from(removed) + 7,
            i64::from(added.max(removed)) + 7,
        ),
        // A new file's or a guess before the line counts are read.
        None => info.rows.map_or((-1, -1), |r| (i64::from(r), i64::from(r))),
    };
    Some(FileShape {
        state,
        rows: rows(false),
        split_rows: rows(true),
        estimate,
        estimate_split,
        stat: info.stat,
    })
}

/// The diff shown in `slot`.
fn slot_diff(s: &RepoState, slot: DiffSlot) -> Option<&DiffState> {
    s.diff_in(slot)
}

fn parse_mode(id: &GString) -> Option<PatchMode> {
    (*id == "discard").then_some(PatchMode::Discard)
}

/// Sets `picked` on a `diff_lines` row from the diff's line picks.
fn mark_picked(line: &mut VarDictionary, picks: &[PickState]) {
    // An empty side of a side-by-side row stays empty.
    if line.is_empty() {
        return;
    }
    let picked = line
        .get("index")
        .and_then(|v| v.try_to::<i64>().ok())
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| picks.get(i))
        .map_or("", |p| p.id());
    line.set("picked", picked);
}

fn rgba(color: &Color) -> Rgba {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [byte(color.r), byte(color.g), byte(color.b), byte(color.a)]
}

fn job_id(job: Option<JobId>) -> i64 {
    job.map_or(-1, |id| i64::try_from(id).unwrap_or(i64::MAX))
}

/// A non-negative index from GDScript (negative reads as 0).
fn index_in(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

/// `Vector2i(line, column)` as a draft position.
fn caret_in(at: Vector2i) -> Caret {
    (index_in(i64::from(at.x)), index_in(i64::from(at.y)))
}

/// A draft position as `Vector2i(line, column)`; `(-1, -1)` for none.
fn caret_out(caret: Option<Caret>) -> Vector2i {
    caret.map_or(Vector2i::new(-1, -1), |(line, column)| {
        Vector2i::new(
            i32::try_from(line).unwrap_or(i32::MAX),
            i32::try_from(column).unwrap_or(i32::MAX),
        )
    })
}

impl RepoSession {
    pub(crate) fn set_key(&mut self, key: PathBuf) {
        self.key = key;
    }

    /// Applies `op` to the draft; the caret after it (see `draft_replace`).
    fn draft_edit(&self, op: DraftOp) -> Vector2i {
        caret_out(runtime_cell::with(|rt| rt.edit_draft(&self.key, op)).flatten())
    }

    pub(crate) fn key(&self) -> &Path {
        &self.key
    }

    /// The diff slot `id` names now (see `parse_slot`).
    pub(crate) fn slot(&self, id: &GString) -> DiffSlot {
        self.read(|s| parse_slot(id, |h| s.stream_generation(h)))
            .unwrap_or_else(|| parse_slot(id, |_| 0))
    }

    /// The find slot `id` names now (see `parse_find_slot`).
    fn find_slot(&self, id: &GString) -> FindSlot {
        self.read(|s| parse_find_slot(id, |h| s.stream_generation(h)))
            .unwrap_or_else(|| parse_find_slot(id, |_| 0))
    }

    /// `host`'s stream file `file` when `generation` is its stream's.
    fn stream_file(
        &self,
        host: &GString,
        generation: i64,
        file: i64,
    ) -> Option<(StreamHost, usize)> {
        let host = parse_host(host)?;
        let current = self.read(|s| s.stream_generation(host))?;
        u64::try_from(generation).ok().filter(|g| *g == current)?;
        Some((host, usize::try_from(file).ok()?))
    }

    /// Runs `edit` on the Files view's tab `id` (nothing for no tab's id).
    fn files_tab(&self, id: i64, edit: impl FnOnce(&mut Runtime, TabId)) {
        if let Ok(tab) = TabId::try_from(id) {
            runtime_cell::with(|rt| edit(rt, tab));
        }
    }

    fn read<R>(&self, f: impl FnOnce(&RepoState) -> R) -> Option<R> {
        runtime_cell::with(|rt| rt.repo(&self.key).map(f)).flatten()
    }

    /// Calls `f` with the minimap rows of `slot`'s diff, or of the
    /// resolver's file in `changes`.
    fn with_images<R>(&self, slot: &GString, f: impl FnOnce(&ImageSides) -> R) -> Option<R> {
        let slot = self.slot(slot);
        self.read(|s| {
            if let Some(conflict) = s.resolver_in(slot) {
                return conflict.images().map(f);
            }
            slot_diff(s, slot)?.images().map(f)
        })
        .flatten()
    }

    fn with_minimap<R>(
        &self,
        slot: &GString,
        split: bool,
        f: impl FnOnce(&dyn MinimapSource) -> R,
    ) -> Option<R> {
        if *slot == BLAME_SLOT {
            return self
                .read(|s| {
                    let blame = s.blame()?;
                    let table = blame.table();
                    Some(f(&BlameMinimap::new(&table, blame.focus())))
                })
                .flatten();
        }
        let slot = self.slot(slot);
        self.read(|s| {
            if let Some(conflict) = s.resolver_in(slot) {
                let file = conflict.file()?;
                return Some(f(&ConflictMinimap::new(
                    file,
                    conflict.layout(),
                    s.conflict_resolved(conflict),
                    split,
                    conflict.syntax(),
                    conflict.line_states(),
                )));
            }
            let state = slot_diff(s, slot)?;
            let picks = if slot == DiffSlot::Changes && s.can_pick_lines() {
                s.diff_picks()
            } else {
                &[]
            };
            let map = DiffMinimap::new(
                state.diff()?,
                state.layout(),
                state.old_file(),
                picks,
                split,
                state.syntax(),
                state.line_states(),
            );
            Some(f(&map.with_changes(state.changes())))
        })
        .flatten()
    }

    /// The strip beside `slot`'s rows, over the whole file. Search's preview
    /// has no minimap: its strip is its lines.
    fn strip_map(&self, slot: &GString, split: bool) -> Option<StripMap> {
        if self.slot(slot) == DiffSlot::Search {
            return self.read(|s| StripMap::of_lines(s.search_preview_lines()));
        }
        self.with_minimap(slot, split, |source| StripMap::new(source, true))
    }

    fn checkout(&self, target: Option<CheckoutTarget>, changes: &GString) -> i64 {
        let (Some(target), Some(changes)) =
            (target, CheckoutChanges::from_id(&changes.to_string()))
        else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.checkout(&self.key, target, changes)).flatten())
    }

    fn ref_op(&self, op: RefOp) -> i64 {
        job_id(runtime_cell::with(|rt| rt.ref_op(&self.key, op)).flatten())
    }

    fn worktree_op(&self, op: WorktreeOp) -> i64 {
        job_id(runtime_cell::with(|rt| rt.worktree_op(&self.key, op)).flatten())
    }

    /// A new graph load started: forget reported rows.
    pub(crate) fn reset_graph(&mut self) {
        self.reported_rows = 0;
        self.graph_done = false;
        self.signals().graph_reset().emit();
    }

    /// Reports graph progress; called by `Core` once per frame.
    pub(crate) fn pump_graph(&mut self) {
        if self.graph_done {
            return;
        }
        let progress = self.read(|s| s.history_progress()).flatten();
        let Some((rows, progress)) = progress else {
            return;
        };
        if rows > self.reported_rows {
            let start = self.reported_rows;
            self.reported_rows = rows;
            self.signals()
                .graph_changed()
                .emit(to_i64(start), to_i64(rows - start));
            return;
        }
        if !progress.is_finished() || progress.rows > self.reported_rows {
            return;
        }
        self.graph_done = true;
        let error = match &progress.state {
            LoadState::Failed(err) => err.to_string(),
            LoadState::Cancelled => "cancelled".to_owned(),
            LoadState::Loading | LoadState::Done => String::new(),
        };
        self.signals()
            .graph_loaded()
            .emit(to_i64(rows), &gstr(&error));
    }
}

/// A GDScript index (negative ones match nothing).
fn index(value: i64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// `paths` from GDScript as paths.
fn path_list(paths: &PackedStringArray) -> Vec<PathBuf> {
    paths
        .as_slice()
        .iter()
        .map(|p| PathBuf::from(p.to_string()))
        .collect()
}

fn web_page(page: Option<(gitbello_core::web_links::WebHost, String)>) -> VarDictionary {
    match page {
        Some((host, url)) => vdict! { "host" => host.name(), "url" => url },
        None => VarDictionary::new(),
    }
}

/// The [`Arrange`] GDScript names.
fn arrange_of(oids: &PackedStringArray, place: &GString, target: &GString) -> Option<Arrange> {
    Some(Arrange {
        oids: oids.as_slice().iter().map(|o| o.to_string()).collect(),
        place: ArrangePlace::from_id(&place.to_string(), &target.to_string())?,
    })
}

/// What a history edit rewrites, or why it cannot run (see
/// `RepoSession.rewrite_check`).
fn rewrite_reach_dict(reach: Option<Result<(usize, usize), RewriteBlock>>) -> VarDictionary {
    match reach.unwrap_or(Err(RewriteBlock::Loading)) {
        Ok((commits, pushed)) => vdict! {
            "ok" => true,
            "reason" => "",
            "commits" => convert::to_i64(commits),
            "pushed" => convert::to_i64(pushed),
            "confirm" => history_edit::needs_confirm(commits, pushed),
        },
        Err(block) => vdict! {
            "ok" => false,
            "reason" => block.id(),
            "commits" => 0,
            "pushed" => 0,
            "confirm" => false,
        },
    }
}

/// A commit message from its summary and description.
fn joined_message(summary: &GString, body: &GString) -> String {
    let (summary, body) = (summary.to_string(), body.to_string());
    if body.trim().is_empty() {
        summary.trim().to_owned()
    } else {
        format!("{}\n\n{}", summary.trim(), body.trim_end())
    }
}

/// Absorb's source: the ticked changes for an empty `oid`.
fn absorb_source(oid: &GString) -> gitbello_core::absorb::AbsorbSource {
    let oid = oid.to_string();
    if oid.is_empty() {
        gitbello_core::absorb::AbsorbSource::Working
    } else {
        gitbello_core::absorb::AbsorbSource::Commit(oid)
    }
}

/// The items of the group named `name` in `rows` (none without one).
/// `start, count` of a row call as indices (negative ones as 0).
fn span(start: i64, count: i64) -> (usize, usize) {
    (
        usize::try_from(start).unwrap_or(0),
        usize::try_from(count).unwrap_or(0),
    )
}

/// A file list's id: `changes`, `commit`, `compare`, `shelf` or
/// `shelf:<oid>` (the shelf's files).
fn tree_list(id: &GString) -> Option<(TreeList, Option<String>)> {
    let id = id.to_string();
    match id.split_once(':') {
        Some(("shelf", oid)) if !oid.is_empty() => Some((TreeList::Shelf, Some(oid.to_owned()))),
        Some(_) => None,
        None => TreeList::parse(&id).map(|list| (list, None)),
    }
}

/// What a page lists: `{group}`, `{block, folder}` or `{under}`.
fn page_of(of: &VarDictionary) -> Option<PageOf> {
    let text = |key: &str| of.get(key).map(|value| value.to_string());
    if let Some(folder) = text("under") {
        return Some(PageOf::Under(folder));
    }
    if let Some(name) = text("group") {
        return Some(PageOf::Group(name));
    }
    Some(PageOf::Folder(
        TreeBlock::parse(&text("block")?)?,
        text("folder")?,
    ))
}

fn group_items<'a>(rows: &'a FoldedRows, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    rows.groups()
        .iter()
        .filter(move |g| g.name == name)
        .flat_map(|g| g.items.iter().copied())
}

fn moved_dict(moved: &gitbello_core::runtime::MovedWorktree) -> VarDictionary {
    vdict! {
        "from" => &path_str(&moved.from),
        "to" => &path_str(&moved.to),
    }
}

/// A find's query from the bar's `text` and `options` (`{match_case,
/// whole_word, regex}`), and why a regex does not compile ("" otherwise).
fn find_query(text: &GString, options: &VarDictionary) -> (Option<FindQuery>, String) {
    let flag = |key: &str| {
        options
            .get(key)
            .and_then(|v| v.try_to::<bool>().ok())
            .unwrap_or(false)
    };
    let text = text.to_string();
    let (case, word) = (flag("match_case"), flag("whole_word"));
    if !flag("regex") {
        return (FindQuery::new(&text, case, word), String::new());
    }
    match FindQuery::regex(&text, case, word) {
        Ok(query) => (query, String::new()),
        Err(error) => (None, error.0),
    }
}

/// History's or Search's field completions as `{token, key, value, detail,
/// kind}`.
fn completions(found: &[gitbello_core::graph::FilterCompletion]) -> Array<VarDictionary> {
    found
        .iter()
        .map(|c| {
            vdict! {
                "token" => &gstr(&c.token),
                "key" => c.key,
                "value" => &gstr(&c.value),
                "detail" => &gstr(&c.detail),
                "kind" => c.kind,
            }
        })
        .collect()
}
