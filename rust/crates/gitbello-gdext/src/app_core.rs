use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gitbello_core::action_log;
use gitbello_core::activity::{self, RepoActivity};
use gitbello_core::askpass::{PromptAnswer, Secret};
use gitbello_core::avatars::{Provider, Providers};
use gitbello_core::blame::BlameFollow;
use gitbello_core::changes::split_message;
use gitbello_core::compare::{push_recent, CompareMode, CompareSide, RecentComparison};
use gitbello_core::config::{
    self, parse_accent, Config, LanguageChoice, OpenTab, ThemeChoice, ViewLayout,
};
use gitbello_core::diff::version;
use gitbello_core::diff::viewer::{DiffMode, Viewer};
use gitbello_core::file_tree::TreeList;
use gitbello_core::git::GitErrorKind;
use gitbello_core::graph::{split_text, split_text_keys, HistoryFilter, PATH_KEYS};
use gitbello_core::host_copies::{self, keeper::Pace};
use gitbello_core::jobs::RefreshKind;
use gitbello_core::launch;
use gitbello_core::library::{self, RepoSummary};
use gitbello_core::new_repo::{
    init_folder_error, CloneOptions, CreateOptions, GITIGNORE_TEMPLATES,
};
use gitbello_core::ops::{branch_prefix_error, ref_name_error, PullMode};
use gitbello_core::palette;
use gitbello_core::patch;
use gitbello_core::paths;
use gitbello_core::runtime::{
    DiffSlot, JobState, Runtime, RuntimeEvent, WatchMode, WindowFocus, FALLBACK_DEFAULT_BRANCH,
    PROFILES_WRITE_JOB_LABEL, REPOSITORY_JOB_LABELS, UNDO_SEND_COPY_JOB_LABEL,
};
use gitbello_core::ui_state::{self, UiState};

/// UI state list of a repository's recent comparisons.
const RECENT_KEY: &str = "compare_recent";
/// The app-wide UI state list holding the folder patches were last saved to.
const PATCH_FOLDER_KEY: &str = "patch_folder";
/// Per-worktree list holding the unsent commit message: `[summary, body]`.
const COMMIT_DRAFT_KEY: &str = "commit_draft";
/// UI state list holding a repository's last search in files (one entry).
const SEARCH_QUERY_KEY: &str = "search_query";
/// UI state list of the path chips of a repository's last search in files.
const SEARCH_PATHS_KEY: &str = "search_paths";
/// UI state list of the commit a repository's last search in files
/// searched: `[oid, subject]`, none for the working copy.
const SEARCH_SCOPE_KEY: &str = "search_scope";
/// UI state list holding the text of History's search (one entry).
const HISTORY_QUERY_KEY: &str = "history_query";
/// UI state list of the filter chips of History's search.
const HISTORY_FILTERS_KEY: &str = "history_filters";
/// The app-wide UI list holding the view shown last (one id).
const LAST_VIEW_KEY: &str = "last_view";
/// The UI state list of a repository's linked worktrees in the strip's order.
const WORKTREE_ORDER_KEY: &str = "worktree_order";
/// The linked worktrees pinned to a repository's strip.
const PINNED_WORKTREES_KEY: &str = "pinned_worktrees";
use gitbello_core::worktrees::{free_worktree_path, new_worktree_path_error, WorktreeLayout};
use godot::prelude::*;

use crate::convert::{self, gstr, path_str, to_i64};
use crate::repo_session::RepoSession;
use crate::runtime_cell;

/// Root of the native runtime, instanced once by the `Core` autoload
/// (`res://app/core/core.tscn`). Owns the core `Runtime`, drains its events
/// each frame and routes them to `RepoSession`s (ARCHITECTURE §3.5).
#[derive(GodotClass)]
#[class(base = Node)]
pub struct AppCore {
    base: Base<Node>,
    sessions: HashMap<PathBuf, Gd<RepoSession>>,
    start_error: String,
    config_warning: String,
    library_warning: String,
    ui_state: UiState,
    /// The folder holding the config file (a scratch one under GITBELLO_CONFIG).
    config_folder: Option<PathBuf>,
    /// The settings and UI state `snapshot_settings` took (smoke tests).
    settings_snapshot: Option<(Config, UiState)>,
}

#[godot_api]
impl INode for AppCore {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            sessions: HashMap::new(),
            start_error: String::new(),
            config_warning: String::new(),
            library_warning: String::new(),
            ui_state: UiState::default(),
            config_folder: None,
            settings_snapshot: None,
        }
    }

    fn ready(&mut self) {
        // GITBELLO_CONFIG points tests and dev runs at a scratch config file.
        let config_path = std::env::var_os("GITBELLO_CONFIG")
            .map(PathBuf::from)
            .or_else(paths::config_file);
        // Per-repo UI state goes next to a scratch config, else in the data dir.
        let ui_dir = match std::env::var_os("GITBELLO_CONFIG") {
            Some(config) => PathBuf::from(config).parent().map(Path::to_path_buf),
            None => paths::data_dir(),
        };
        self.ui_state = UiState::load(ui_dir.as_ref().map(|dir| dir.join(ui_state::FILE_NAME)));
        self.config_folder = config_path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let (config, warning) = Runtime::load_config(config_path.as_deref());
        if let Some(warning) = warning {
            self.config_warning = warning.to_string();
        }
        // Versions written for Open by an earlier run.
        if let Some(dir) = paths::versions_dir() {
            version::clear_versions(&dir);
        }
        match Runtime::new(config, config_path) {
            Ok(mut runtime) => {
                if let Some(dir) = &ui_dir {
                    runtime.set_git_log_file(dir.join(action_log::FILE_NAME));
                }
                runtime.set_host_copies_dir(
                    ui_dir.as_ref().map(|dir| dir.join(host_copies::DIR_NAME)),
                    Pace::default(),
                );
                let library = ui_dir.map(|dir| dir.join(library::FILE_NAME));
                if let Some(warning) = runtime.load_library(library) {
                    self.library_warning = warning.to_string();
                }
                runtime_cell::install(runtime);
            }
            Err(err) => self.start_error = err.to_string(),
        }
        set_askpass_helper();
    }

    fn exit_tree(&mut self) {
        // Autoloads leave the tree last: every view has saved by now.
        crate::instance::release();
        runtime_cell::uninstall();
    }

    /// Drains runtime events: one channel read when idle.
    fn process(&mut self, _delta: f64) {
        let events = runtime_cell::with(Runtime::poll).unwrap_or_default();
        self.sessions
            .retain(|_, session| session.is_instance_valid());
        let sessions: Vec<(PathBuf, Gd<RepoSession>)> = self
            .sessions
            .iter()
            .map(|(key, session)| (key.clone(), session.clone()))
            .collect();
        // Emitting re-enters GDScript, which may call back into Core: hold
        // `base_mut()` so those calls can bind this object again (pumping the
        // graph emits too).
        let mut guard = self.base_mut();
        for event in events {
            dispatch(&mut guard, &sessions, event);
        }
        for (_, mut session) in sessions {
            if session.is_instance_valid() {
                session.bind_mut().pump_graph();
            }
        }
        drop(guard);
    }
}

/// Points the core at the askpass helper `cargo xtask build` copied beside
/// the library (`res://bin/<os>/<profile>`), for runs from the editor and
/// smoke tests, whose executable is Godot's. An exported app has no such
/// folder: the core finds the helper beside its executable.
fn set_askpass_helper() {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let res = format!(
        "res://bin/{}/{profile}/{}{}",
        std::env::consts::OS,
        gitbello_core::askpass::HELPER_NAME,
        std::env::consts::EXE_SUFFIX
    );
    let path = PathBuf::from(
        godot::classes::ProjectSettings::singleton()
            .globalize_path(&res)
            .to_string(),
    );
    if path.is_file() {
        gitbello_core::askpass::set_helper_path(Some(path));
    }
}

fn find(sessions: &[(PathBuf, Gd<RepoSession>)], repo: &Path) -> Option<Gd<RepoSession>> {
    sessions
        .iter()
        .find(|(key, s)| key == repo && s.is_instance_valid())
        .map(|(_, s)| s.clone())
}

fn dispatch(core: &mut Gd<Node>, sessions: &[(PathBuf, Gd<RepoSession>)], event: RuntimeEvent) {
    match event {
        RuntimeEvent::PromptAsked { prompt } => {
            core.emit_signal(
                "prompt_asked",
                &[convert::prompt_dict(&prompt).to_variant()],
            );
        }
        RuntimeEvent::PromptClosed { id } => {
            let id = i64::try_from(id).unwrap_or(i64::MAX);
            core.emit_signal("prompt_closed", &[id.to_variant()]);
        }
        RuntimeEvent::CommandsLogged => {
            core.emit_signal("git_log_changed", &[]);
        }
        RuntimeEvent::AutoFetchPaused { paused } => {
            core.emit_signal("auto_fetch_paused_changed", &[paused.to_variant()]);
        }
        RuntimeEvent::LibraryChanged { error } => {
            core.emit_signal(
                "library_changed",
                &[gstr(error.as_deref().unwrap_or_default()).to_variant()],
            );
        }
        RuntimeEvent::SummaryLoaded { repo } => {
            core.emit_signal("repo_summary_ready", &[path_str(&repo).to_variant()]);
        }
        RuntimeEvent::HomeWorktreesChanged { repo } => {
            core.emit_signal("home_worktrees_changed", &[path_str(&repo).to_variant()]);
        }
        RuntimeEvent::MissingReposLoaded => {
            core.emit_signal("missing_repos_ready", &[]);
        }
        RuntimeEvent::ActivityLoaded { repo } => {
            core.emit_signal("activity_ready", &[path_str(&repo).to_variant()]);
        }
        RuntimeEvent::AvatarChanged { email } => {
            core.emit_signal("avatar_changed", &[gstr(&email).to_variant()]);
        }
        RuntimeEvent::AppsLoaded { extension } => {
            core.emit_signal("apps_ready", &[gstr(&extension).to_variant()]);
        }
        RuntimeEvent::OpenWithFailed { error } => {
            core.emit_signal("open_with_failed", &[gstr(&error).to_variant()]);
        }
        RuntimeEvent::RemoteReach { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("reach_changed", &[]);
            }
        }
        RuntimeEvent::FetchTimes { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("fetch_times_changed", &[]);
            }
        }
        RuntimeEvent::Opened { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("opened", &[]);
            }
        }
        RuntimeEvent::OpenFailed { repo, error } => {
            let error = convert::error_dict(&error);
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("open_failed", &[error.to_variant()]);
            }
            core.emit_signal(
                "git_error",
                &[path_str(&repo).to_variant(), error.to_variant()],
            );
        }
        RuntimeEvent::Updated { repo, kind } => {
            let Some(mut session) = find(sessions, &repo) else {
                return;
            };
            let signal = match kind {
                RefreshKind::Status => "status_changed",
                RefreshKind::Refs => "refs_changed",
                RefreshKind::Worktrees => "worktrees_changed",
                RefreshKind::Operation => "operation_changed",
                RefreshKind::Stashes => "stashes_changed",
                RefreshKind::WorktreeBadges => "worktrees_changed",
            };
            session.emit_signal(signal, &[]);
            if matches!(kind, RefreshKind::Status | RefreshKind::Operation) {
                session.emit_signal("badge_changed", &[]);
            }
        }
        RuntimeEvent::RefreshFailed { repo, error, .. } => {
            core.emit_signal(
                "git_error",
                &[
                    path_str(&repo).to_variant(),
                    convert::error_dict(&error).to_variant(),
                ],
            );
        }
        RuntimeEvent::SearchChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("search_changed", &[]);
            }
        }
        RuntimeEvent::GraphReset { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.bind_mut().reset_graph();
            }
        }
        RuntimeEvent::GraphReloading { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("graph_reloading_changed", &[]);
            }
        }
        RuntimeEvent::Refreshing { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("refreshing_changed", &[]);
            }
        }
        RuntimeEvent::SelectionChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("selection_changed", &[]);
            }
        }
        RuntimeEvent::DiffChanged { repo, slot } => {
            if let Some(mut session) = find(sessions, &repo) {
                let signal = match slot {
                    DiffSlot::Changes => "diff_changed",
                    DiffSlot::Commit => "commit_diff_changed",
                    DiffSlot::Compare => "compare_diff_changed",
                    DiffSlot::Files => "files_file_changed",
                    // The preview's lines and its file's results.
                    DiffSlot::Search => {
                        session.emit_signal("repo_search_changed", &[]);
                        "repo_search_preview_changed"
                    }
                    DiffSlot::Stream(host, file) => {
                        session.emit_signal(
                            "stream_changed",
                            &[host.id().to_variant(), i64::from(file).to_variant()],
                        );
                        return;
                    }
                };
                session.emit_signal(signal, &[]);
            }
        }
        RuntimeEvent::StreamChanged { repo, host } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal(
                    "stream_changed",
                    &[host.id().to_variant(), (-1i64).to_variant()],
                );
            }
        }
        RuntimeEvent::StreamFindChanged { repo, host } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("stream_find_changed", &[host.id().to_variant()]);
            }
        }
        RuntimeEvent::CompareChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("compare_changed", &[]);
            }
        }
        RuntimeEvent::FileHistoryChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("file_history_changed", &[]);
            }
        }
        RuntimeEvent::BlameChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("blame_changed", &[]);
            }
        }
        RuntimeEvent::RepoSearchChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("repo_search_changed", &[]);
            }
        }
        RuntimeEvent::UnsavedFilesChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("unsaved_files_changed", &[]);
            }
        }
        RuntimeEvent::FilesLeft {
            repo,
            undone,
            written,
            files,
        } => {
            if let Some(mut session) = find(sessions, &repo) {
                let files: Array<VarDictionary> = files
                    .iter()
                    .map(|file| {
                        let error = file.error.as_ref().map(convert::error_dict);
                        vdict! {
                            "path" => &path_str(&file.path),
                            "error" => &error.unwrap_or_default(),
                        }
                    })
                    .collect();
                let written = i64::try_from(written).unwrap_or(i64::MAX);
                session.emit_signal(
                    "files_left",
                    &[
                        undone.to_variant(),
                        written.to_variant(),
                        files.to_variant(),
                    ],
                );
            }
        }
        RuntimeEvent::DiscardLeft {
            repo,
            job,
            written,
            files,
        } => {
            if let Some(mut session) = find(sessions, &repo) {
                let files: PackedStringArray = files.iter().map(|f| path_str(f)).collect();
                let written = i64::try_from(written).unwrap_or(i64::MAX);
                session.emit_signal(
                    "discard_left",
                    &[
                        job_id(Some(job)).to_variant(),
                        written.to_variant(),
                        files.to_variant(),
                    ],
                );
            }
        }
        RuntimeEvent::UnsavedInTheWay { repo, files } => {
            if let Some(mut session) = find(sessions, &repo) {
                let files = convert::in_the_way(&files);
                session.emit_signal("unsaved_in_the_way", &[files.to_variant()]);
            }
        }
        RuntimeEvent::RepoSearchPreviewChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("repo_search_preview_changed", &[]);
            }
        }
        RuntimeEvent::RepoSearchVersionLost { repo, name } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("repo_search_version_lost", &[gstr(&name).to_variant()]);
            }
        }
        RuntimeEvent::FilesTreeChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("files_tree_changed", &[]);
            }
        }
        RuntimeEvent::FilesViewChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("files_view_changed", &[]);
            }
        }
        RuntimeEvent::FilesVersionLost { repo, name } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("files_version_lost", &[gstr(&name).to_variant()]);
            }
        }
        RuntimeEvent::FilesVersionFailed { repo, spec, error } => {
            if let Some(mut session) = find(sessions, &repo) {
                let error = error.as_ref().map(convert::error_dict).unwrap_or_default();
                session.emit_signal(
                    "files_version_failed",
                    &[gstr(&spec).to_variant(), error.to_variant()],
                );
            }
        }
        RuntimeEvent::LineHistoryChanged { repo, view } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("line_history_changed", &[gstr(&view).to_variant()]);
            }
        }
        RuntimeEvent::DefinitionsChanged { repo, view } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("definitions_changed", &[gstr(&view).to_variant()]);
            }
        }
        RuntimeEvent::BlameVersionFound { repo, oid } => {
            if let Some(mut session) = find(sessions, &repo) {
                let oid = gstr(oid.as_deref().unwrap_or_default());
                session.emit_signal("blame_version_found", &[oid.to_variant()]);
            }
        }
        RuntimeEvent::Missing { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("missing", &[]);
            }
        }
        RuntimeEvent::ShelfLoaded { repo, oid } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("shelf_files_loaded", &[gstr(&oid).to_variant()]);
            }
        }
        RuntimeEvent::ShelfReplaced {
            repo,
            old_oid,
            new_oid,
        } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal(
                    "shelf_replaced",
                    &[
                        gstr(&old_oid).to_variant(),
                        gstr(new_oid.as_deref().unwrap_or_default()).to_variant(),
                    ],
                );
            }
        }
        RuntimeEvent::CleanupLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("cleanup_loaded", &[]);
            }
        }
        RuntimeEvent::CleanupSized { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("cleanup_sized", &[]);
            }
        }
        RuntimeEvent::MergePreviewLoaded { repo, target } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("merge_preview_ready", &[gstr(&target).to_variant()]);
            }
        }
        RuntimeEvent::RebaseCheckLoaded { repo, target } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("rebase_check_ready", &[gstr(&target).to_variant()]);
            }
        }
        RuntimeEvent::PickCheckLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("pick_check_ready", &[]);
            }
        }
        RuntimeEvent::AbsorbCheckLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("absorb_check_ready", &[]);
            }
        }
        RuntimeEvent::PatchCheckLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("patch_check_ready", &[]);
            }
        }
        RuntimeEvent::ArrangeCheckLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("arrange_check_ready", &[]);
            }
        }
        RuntimeEvent::FoldInCheckLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("fold_in_check_ready", &[]);
            }
        }
        RuntimeEvent::TagsLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("tags_loaded", &[]);
            }
        }
        RuntimeEvent::OpLogLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("oplog_loaded", &[]);
            }
        }
        RuntimeEvent::RestorePlanLoaded { repo, entry } => {
            if let Some(mut session) = find(sessions, &repo) {
                let entry = i64::try_from(entry).unwrap_or(i64::MAX);
                session.emit_signal("restore_plan_ready", &[entry.to_variant()]);
            }
        }
        RuntimeEvent::ResetCheckLoaded { repo, target } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("reset_check_ready", &[gstr(&target).to_variant()]);
            }
        }
        RuntimeEvent::BranchDeleteInfoLoaded { repo, job } => {
            if let Some(mut session) = find(sessions, &repo) {
                let job = i64::try_from(job).unwrap_or(i64::MAX);
                session.emit_signal("branch_delete_info_ready", &[job.to_variant()]);
            }
        }
        RuntimeEvent::WorktreeDeleteInfoLoaded { repo, job } => {
            if let Some(mut session) = find(sessions, &repo) {
                let job = i64::try_from(job).unwrap_or(i64::MAX);
                session.emit_signal("worktree_delete_info_ready", &[job.to_variant()]);
            }
        }
        RuntimeEvent::IgnorePreviewLoaded { repo, job } => {
            if let Some(mut session) = find(sessions, &repo) {
                let job = i64::try_from(job).unwrap_or(i64::MAX);
                session.emit_signal("ignore_preview_ready", &[job.to_variant()]);
            }
        }
        RuntimeEvent::IgnoreLinesLoaded { repo, job } => {
            if let Some(mut session) = find(sessions, &repo) {
                let job = i64::try_from(job).unwrap_or(i64::MAX);
                session.emit_signal("ignore_lines_ready", &[job.to_variant()]);
            }
        }
        RuntimeEvent::IgnoreRulesLoaded { repo, job } => {
            if let Some(mut session) = find(sessions, &repo) {
                let job = i64::try_from(job).unwrap_or(i64::MAX);
                session.emit_signal("ignore_rules_ready", &[job.to_variant()]);
            }
        }
        RuntimeEvent::HeadInfoChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("head_changed", &[]);
            }
        }
        RuntimeEvent::IdentityChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("identity_changed", &[]);
            }
        }
        RuntimeEvent::IdentitiesLoaded => {
            core.emit_signal("identities_loaded", &[]);
        }
        RuntimeEvent::ProfileUndo { job, undo } => {
            crate::profiles::keep_undo(job, *undo);
            let job = i64::try_from(job).unwrap_or(i64::MAX);
            core.emit_signal("profile_undo_ready", &[job.to_variant()]);
        }
        RuntimeEvent::SigningKeysLoaded => {
            core.emit_signal("signing_keys_loaded", &[]);
        }
        RuntimeEvent::CommitUndone { repo, message } => {
            if let Some(mut session) = find(sessions, &repo) {
                let (summary, body) = split_message(&message);
                session.emit_signal(
                    "commit_undone",
                    &[gstr(&summary).to_variant(), gstr(&body).to_variant()],
                );
            }
        }
        RuntimeEvent::HostCopiesChanged => {
            core.emit_signal("host_copies_changed", &[]);
        }
        RuntimeEvent::HostCopiesDone(done) => {
            let done = crate::host_copies::done_dict(&done);
            core.emit_signal("host_copies_done", &[done.to_variant()]);
        }
        RuntimeEvent::VersionReady { repo, job, result } => {
            if let Some(mut session) = find(sessions, &repo) {
                let (path, error) = match &result {
                    Ok(path) => (path_str(path), VarDictionary::new()),
                    Err(error) => (GString::new(), convert::error_dict(error)),
                };
                let job = i64::try_from(job).unwrap_or(i64::MAX);
                session.emit_signal(
                    "version_ready",
                    &[job.to_variant(), path.to_variant(), error.to_variant()],
                );
            }
        }
        RuntimeEvent::FoldedChanged { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("folded_changed", &[]);
            }
        }
        RuntimeEvent::PageCounted { repo, list } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("page_counted", &[list.id().to_variant()]);
            }
        }
        RuntimeEvent::FileTreeChanged { repo, list } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("file_tree_changed", &[list.id().to_variant()]);
            }
        }
        RuntimeEvent::CommitLoaded { repo } => {
            if let Some(mut session) = find(sessions, &repo) {
                session.emit_signal("commit_loaded", &[]);
            }
        }
        RuntimeEvent::CommitTemplate { repo, template } => {
            if let Some(mut session) = find(sessions, &repo) {
                let (summary, body) = split_message(template.as_deref().unwrap_or(""));
                session.emit_signal(
                    "commit_template_loaded",
                    &[gstr(&summary).to_variant(), gstr(&body).to_variant()],
                );
            }
        }
        RuntimeEvent::RecentCommits { repo, commits } => {
            if let Some(mut session) = find(sessions, &repo) {
                let mut rows: Array<VarDictionary> = Array::new();
                for (hash, subject, author) in &commits {
                    rows.push(&vdict! {
                        "hash" => &gstr(hash),
                        "subject" => &gstr(subject),
                        "author" => &gstr(author),
                    });
                }
                session.emit_signal("recent_commits_loaded", &[rows.to_variant()]);
            }
        }
        RuntimeEvent::RevisionFound { repo, job, found } => {
            if let Some(mut session) = find(sessions, &repo) {
                let (commit, error) = match found {
                    Ok(Some(found)) => (convert::found_commit(&found), VarDictionary::new()),
                    Ok(None) => (VarDictionary::new(), VarDictionary::new()),
                    Err(err) => (VarDictionary::new(), convert::error_dict(&err)),
                };
                let job = i64::try_from(job).unwrap_or(-1);
                session.emit_signal(
                    "revision_found",
                    &[job.to_variant(), commit.to_variant(), error.to_variant()],
                );
            }
        }
        RuntimeEvent::FileLocated { repo, job, found } => {
            if let Some(mut session) = find(sessions, &repo) {
                let (found, error) = match found {
                    Ok(found) => (found, VarDictionary::new()),
                    Err(err) => (Default::default(), convert::error_dict(&err)),
                };
                let last = found.last.as_ref().map(convert::found_commit);
                session.emit_signal(
                    "file_located",
                    &[
                        i64::try_from(job).unwrap_or(-1).to_variant(),
                        found.in_files.to_variant(),
                        last.unwrap_or_default().to_variant(),
                        error.to_variant(),
                    ],
                );
            }
        }
        RuntimeEvent::HeadMessage { repo, message } => {
            if let Some(mut session) = find(sessions, &repo) {
                let (summary, body) = split_message(&message);
                session.emit_signal(
                    "head_message_loaded",
                    &[gstr(&summary).to_variant(), gstr(&body).to_variant()],
                );
            }
        }
        RuntimeEvent::Job {
            repo,
            job,
            label,
            state,
        } => {
            let finished = matches!(state, JobState::Finished(_)).then(|| label.clone());
            // The job's row in the Git log (Details → Show in Git log).
            let run = match &state {
                JobState::Finished(Some(_)) => {
                    runtime_cell::with(|rt| rt.action_log().run_of_job(job))
                        .flatten()
                        .map_or(0, |id| i64::try_from(id).unwrap_or(0))
                }
                _ => 0,
            };
            let job = i64::try_from(job).unwrap_or(i64::MAX).to_variant();
            // The profiles' writes run on their folder, not a repository.
            if REPOSITORY_JOB_LABELS.contains(&label.as_str()) || label == PROFILES_WRITE_JOB_LABEL
            {
                let path = path_str(&repo).to_variant();
                let label = gstr(&label).to_variant();
                match state {
                    JobState::Started => {
                        core.emit_signal("repository_job_started", &[job, path, label]);
                    }
                    JobState::Progress(p) => {
                        let percent = p.percent.map_or(-1, i64::from);
                        core.emit_signal(
                            "repository_job_progress",
                            &[
                                job,
                                path,
                                label,
                                percent.to_variant(),
                                gstr(&p.text).to_variant(),
                            ],
                        );
                    }
                    JobState::Finished(error) => {
                        let ok = error.is_none();
                        let mut error = error.as_ref().map(convert::error_dict).unwrap_or_default();
                        if !ok {
                            error.set("run", run);
                        }
                        core.emit_signal(
                            "repository_job_finished",
                            &[job, path, label, ok.to_variant(), error.to_variant()],
                        );
                    }
                    JobState::Cancelled => {
                        core.emit_signal("repository_job_cancelled", &[job, path, label]);
                    }
                }
                return;
            }
            let Some(mut session) = find(sessions, &repo) else {
                // The Undo of a copy's toast works with its tab closed.
                if let (JobState::Finished(Some(error)), UNDO_SEND_COPY_JOB_LABEL) =
                    (&state, label.as_str())
                {
                    let error = convert::error_dict(error);
                    core.emit_signal(
                        "git_error",
                        &[path_str(&repo).to_variant(), error.to_variant()],
                    );
                }
                return;
            };
            let label = gstr(&label).to_variant();
            match state {
                JobState::Started => {
                    session.emit_signal("job_started", &[job, label]);
                }
                JobState::Progress(p) => {
                    let percent = p.percent.map_or(-1, i64::from);
                    session.emit_signal(
                        "job_progress",
                        &[job, label, percent.to_variant(), gstr(&p.text).to_variant()],
                    );
                }
                JobState::Finished(error) => {
                    let ok = error.is_none();
                    // A refusal the UI answers with a dialog, not an error.
                    let decision = error
                        .as_ref()
                        .is_some_and(|e| e.kind == GitErrorKind::TrackedMatches);
                    let mut error = error.as_ref().map(convert::error_dict).unwrap_or_default();
                    if !ok {
                        // Which job failed: a failing auto-fetch reads differently.
                        error.set("job", &label);
                        error.set("run", run);
                    }
                    session.emit_signal(
                        "job_finished",
                        &[job, label, ok.to_variant(), error.to_variant()],
                    );
                    if !ok && !decision {
                        core.emit_signal(
                            "git_error",
                            &[path_str(&repo).to_variant(), error.to_variant()],
                        );
                    }
                }
                JobState::Cancelled => {
                    session.emit_signal("job_cancelled", &[job, label]);
                }
            }
            if let Some(label) = finished {
                crate::stack::after_job(sessions, &repo, &label);
            }
        }
    }
}

#[godot_api]
impl AppCore {
    /// A git command failed in a way the user should see (toast).
    /// `error`: `{kind, title, message, command, stderr, exit_code, host}`.
    #[signal]
    fn git_error(repo_path: GString, error: VarDictionary);

    /// Lifecycle of a job about a folder rather than an open repository:
    /// create, initialize, clone, scan and location checks.
    #[signal]
    fn repository_job_started(job: i64, path: GString, label: GString);
    #[signal]
    fn repository_job_progress(
        job: i64,
        path: GString,
        label: GString,
        percent: i64,
        text: GString,
    );
    #[signal]
    fn repository_job_finished(
        job: i64,
        path: GString,
        label: GString,
        ok: bool,
        error: VarDictionary,
    );
    #[signal]
    fn repository_job_cancelled(job: i64, path: GString, label: GString);

    /// The Git log has something new (`git_log_rows`).
    #[signal]
    fn git_log_changed();
    /// Auto-fetch started or stopped waiting for a metered connection to
    /// end (`auto_fetch_paused`).
    #[signal]
    fn auto_fetch_paused_changed(paused: bool);

    /// The files on SSH hosts opened in apps with something unsent changed
    /// (`host_copies`).
    #[signal]
    fn host_copies_changed();
    /// Saves were sent once their host answered, or what the user chose for
    /// one is done: `{action (sent, overwrite, recreate or discard), host,
    /// names, undo (for `undo_host_copies`, -1 for none)}`.
    #[signal]
    fn host_copies_done(done: VarDictionary);

    /// The repository library changed; `error` is why saving it failed, or "".
    #[signal]
    fn library_changed(error: GString);

    /// The summary of library entry `path` (see `repo_summary`) arrived.
    #[signal]
    fn repo_summary_ready(path: GString);

    /// The linked worktrees of library entry `path` were listed or read
    /// (see `home_worktrees`).
    #[signal]
    fn home_worktrees_changed(path: GString);

    /// `missing_repos` has what `load_missing_repos` found.
    #[signal]
    fn missing_repos_ready();

    /// The activity of library entry `path` (see `activity`) arrived.
    #[signal]
    fn activity_ready(path: GString);

    /// `load_identities` finished (`identities`).
    #[signal]
    fn identities_loaded();
    /// Use as global, Remove or Use <label> (job `job`) finished; its
    /// change can be undone (`undo_profiles`).
    #[signal]
    fn profile_undo_ready(job: i64);
    /// `load_signing_keys` finished (`signing_keys`).
    #[signal]
    fn signing_keys_loaded();

    /// The profile picture of `email` (normalized: trimmed, lowercase)
    /// arrived or went away; see `avatar`.
    #[signal]
    fn avatar_changed(email: GString);

    /// The apps of a file type (`extension`, lower case) arrived; see
    /// `apps` (open_with.rs).
    #[signal]
    fn apps_ready(extension: GString);
    /// Opening a file with an app (or Other app…) failed: why.
    #[signal]
    fn open_with_failed(error: GString);

    /// Emitted in response to `ping` (boundary check).
    #[signal]
    fn pong(message: GString);

    /// A run the user started waits for a sign-in, passphrase or host
    /// answer: `prompt` as `convert::prompt_dict` gives it. Answer it with
    /// `answer_prompt`, `answer_sign_in` or `cancel_prompt`.
    #[signal]
    fn prompt_asked(prompt: VarDictionary);
    /// Prompt `id` was answered, or every run waiting on it stopped.
    #[signal]
    fn prompt_closed(id: i64);

    /// Answers prompt `id` with `text` for every run waiting on it;
    /// `remember` keeps it until quit (docs/ASKPASS.md). `false` when the
    /// prompt has closed.
    #[func]
    fn answer_prompt(&self, id: i64, text: GString, remember: bool) -> bool {
        let Ok(id) = u64::try_from(id) else {
            return false;
        };
        let answer = PromptAnswer::Text(Secret::new(text.to_string()));
        runtime_cell::with(|rt| rt.answer_prompt(id, answer, remember)).unwrap_or(false)
    }

    /// Answers username prompt `id` with `user` and git's password prompt
    /// that follows with `password`: one dialog signs in.
    #[func]
    fn answer_sign_in(&self, id: i64, user: GString, password: GString, remember: bool) -> bool {
        let Ok(id) = u64::try_from(id) else {
            return false;
        };
        let (user, password) = (
            Secret::new(user.to_string()),
            Secret::new(password.to_string()),
        );
        runtime_cell::with(|rt| rt.answer_sign_in(id, user, password, remember)).unwrap_or(false)
    }

    /// Cancels prompt `id`: every run waiting on it stops quietly.
    #[func]
    fn cancel_prompt(&self, id: i64) -> bool {
        let Ok(id) = u64::try_from(id) else {
            return false;
        };
        runtime_cell::with(|rt| rt.answer_prompt(id, PromptAnswer::Cancel, false)).unwrap_or(false)
    }

    /// The prompts waiting for an answer, oldest first (`prompt_asked`'s
    /// dictionaries), for a window that opens late.
    #[func]
    fn open_prompts(&self) -> Array<VarDictionary> {
        runtime_cell::with(|rt| rt.open_prompts())
            .unwrap_or_default()
            .iter()
            .map(convert::prompt_dict)
            .collect()
    }

    /// Forgets every answer Remember kept (smoke tests end with this).
    #[func]
    fn forget_prompt_answers(&self) {
        runtime_cell::with(|rt| rt.forget_prompt_answers());
    }

    /// The askpass helper git and ssh run, or "" when none is on disk
    /// (prompts then never reach the dialog).
    #[func]
    fn askpass_helper(&self) -> GString {
        gitbello_core::askpass::helper_path()
            .map(|p| path_str(&p))
            .unwrap_or_default()
    }

    /// Version of `gitbello-core`.
    #[func]
    fn core_version(&self) -> GString {
        gitbello_core::VERSION.into()
    }

    /// Asks the core for a greeting and emits it through `pong`.
    #[func]
    fn ping(&mut self, name: GString) {
        let message = gitbello_core::greeting(&name.to_string());
        self.signals().pong().emit(&gstr(&message));
    }

    /// Why the runtime could not start (git missing or too old); empty when running.
    #[func]
    fn start_error(&self) -> GString {
        gstr(&self.start_error)
    }

    /// Problem reading the config file (defaults are used); empty when fine.
    #[func]
    fn config_warning(&self) -> GString {
        gstr(&self.config_warning)
    }

    /// The folder of the config file (Help → Open config folder); empty when
    /// there is none.
    #[func]
    fn config_folder(&self) -> GString {
        self.config_folder
            .as_deref()
            .map(path_str)
            .unwrap_or_default()
    }

    #[func]
    fn git_version(&self) -> GString {
        runtime_cell::with(|rt| gstr(&rt.git_version().to_string())).unwrap_or_default()
    }

    /// Initializes a repository on a worker thread; returns its job id.
    /// `options`: `{initial_branch, gitignore (template name or ""), readme,
    /// first_commit, existing}` (`existing` initializes a folder with files).
    #[func]
    fn create_repository(&mut self, path: GString, options: VarDictionary) -> i64 {
        let flag = |key: &str| {
            options
                .get(key)
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or(false)
        };
        let text = |key: &str| options.get(key).map(|v| v.to_string()).unwrap_or_default();
        let branch = text("initial_branch");
        let mut create = CreateOptions::new(if branch.is_empty() {
            FALLBACK_DEFAULT_BRANCH
        } else {
            &branch
        });
        let template = text("gitignore");
        create.gitignore = (!template.is_empty()).then_some(template);
        create.readme = flag("readme");
        create.first_commit = flag("first_commit");
        create.existing = flag("existing");
        job_id(runtime_cell::with(|rt| {
            rt.create_repository(Path::new(&path.to_string()), create)
        }))
    }

    /// The initial branch Create and Initialize suggest: git's global
    /// `init.defaultBranch` as last read (`load_default_branch`), or "main".
    #[func]
    fn default_branch(&self) -> GString {
        runtime_cell::with(|rt| gstr(rt.default_branch()))
            .unwrap_or_else(|| gstr(FALLBACK_DEFAULT_BRANCH))
    }

    /// Reads git's global `init.defaultBranch` on a worker thread; returns
    /// the job id (`repository_job_finished` says when `default_branch` has it).
    #[func]
    fn load_default_branch(&mut self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_default_branch()))
    }

    /// Clones a repository on a worker thread; returns its job id.
    /// `options`: `{branch ("" for the remote's default), submodules}`.
    #[func]
    fn clone_repository(&mut self, url: GString, path: GString, options: VarDictionary) -> i64 {
        let branch = options
            .get("branch")
            .map(|v| v.to_string())
            .unwrap_or_default();
        let clone = CloneOptions {
            branch: (!branch.trim().is_empty()).then(|| branch.trim().to_owned()),
            submodules: options
                .get("submodules")
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or(false),
        };
        let path = PathBuf::from(path.to_string());
        job_id(runtime_cell::with(|rt| {
            rt.clone_repository(&url.to_string(), &path, clone)
        }))
    }

    /// Cancels a create, initialize, clone, scan or location job.
    #[func]
    fn cancel_repository_job(&self, job: i64) -> bool {
        u64::try_from(job)
            .ok()
            .and_then(|job| runtime_cell::with(|rt| rt.cancel_job(job)))
            .unwrap_or(false)
    }

    /// Opens a repository (or returns the existing session for it). Add the
    /// returned node to the tree; free it after `close_session`.
    #[func]
    fn open_session(&mut self, path: GString) -> Option<Gd<RepoSession>> {
        let key = runtime_cell::with(|rt| rt.open(Path::new(&path.to_string())))?;
        if let Some(existing) = self.sessions.get(&key).filter(|s| s.is_instance_valid()) {
            return Some(existing.clone());
        }
        let mut session = RepoSession::new_alloc();
        session.bind_mut().set_key(key.clone());
        session.set_name(&StringName::from(
            format!(
                "Session {}",
                key.file_name()
                    .map_or_else(|| "repo".into(), |n| n.to_string_lossy())
            )
            .as_str(),
        ));
        self.sessions.insert(key, session.clone());
        Some(session)
    }

    /// Closes a session's repository in the core (jobs, watcher, state).
    #[func]
    fn close_session(&mut self, session: Gd<RepoSession>) {
        let key = session.bind().key().to_path_buf();
        self.sessions.remove(&key);
        runtime_cell::with(|rt| rt.close(&key));
    }

    /// Refresh after the window regains focus (ARCHITECTURE §3.6).
    #[func]
    fn focus_in(&self, session: Gd<RepoSession>) {
        let key = session.bind().key().to_path_buf();
        runtime_cell::with(|rt| rt.on_focus(&key));
    }

    /// The worktree on screen (null: none) and whether the window has focus,
    /// or is minimized. Its jobs start before the other worktrees'; polled
    /// worktrees refresh often only while shown in a focused window (on an
    /// SSH host, less often in an unfocused one too).
    #[func]
    fn set_foreground(&self, session: Option<Gd<RepoSession>>, focused: bool, minimized: bool) {
        let focus = match (focused, minimized) {
            (_, true) => WindowFocus::Minimized,
            (true, false) => WindowFocus::Focused,
            (false, false) => WindowFocus::Unfocused,
        };
        let key = session.map(|s| s.bind().key().to_path_buf());
        runtime_cell::with(|rt| {
            rt.set_shown(key.as_deref());
            rt.set_foreground(key.as_deref(), focus);
        });
    }

    /// Makes every worktree `watched`, `remote` or `unavailable` (not
    /// watched at all), as `RepoSession.watch_mode()` names them; "" goes
    /// back to what their folders say for those opened next. For smoke tests
    /// and visual scripts.
    #[func]
    fn force_watch_mode(&self, mode: GString) {
        let mode = WatchMode::from_name(&mode.to_string());
        runtime_cell::with(|rt| rt.force_watch_mode(mode));
    }

    /// Why the repository library could not be read (it starts empty and
    /// the old file is kept as `library.toml.broken`), or "".
    #[func]
    fn library_warning(&self) -> GString {
        gstr(&self.library_warning)
    }

    /// Every library entry, in the order added: `{path, name (display name
    /// or folder name), folder_name, display_name, pinned, added_at,
    /// last_opened_at (unix seconds, -1 when never opened)}`.
    #[func]
    fn library_rows(&self) -> Array<VarDictionary> {
        runtime_cell::with(|rt| {
            let mut rows = Array::new();
            for entry in rt.library().entries() {
                let folder = entry.path.file_name().map_or_else(
                    || entry.path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                rows.push(&vdict! {
                    "path" => &path_str(&entry.path),
                    "name" => &gstr(&entry.name()),
                    "folder_name" => &gstr(&folder),
                    "display_name" => &gstr(entry.display_name.as_deref().unwrap_or_default()),
                    "pinned" => entry.pinned,
                    "added_at" => entry.added_at,
                    "last_opened_at" => entry.last_opened_at.unwrap_or(-1),
                });
            }
            rows
        })
        .unwrap_or_default()
    }

    /// Paths of the `count` most recently opened library entries.
    #[func]
    fn recent_repos(&self, count: i64) -> PackedStringArray {
        let count = usize::try_from(count).unwrap_or(0);
        runtime_cell::with(|rt| {
            rt.library()
                .recent(count)
                .iter()
                .map(|e| path_str(&e.path))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Adds a repository folder (as `location_result` resolved it). Returns
    /// whether it was new.
    #[func]
    fn library_add(&mut self, path: GString) -> bool {
        runtime_cell::with(|rt| rt.library_add(Path::new(&path.to_string()))).unwrap_or(false)
    }

    /// Removes an entry (never its files); `library_undo_remove` brings it back.
    #[func]
    fn library_remove(&mut self, path: GString) -> bool {
        runtime_cell::with(|rt| rt.library_remove(Path::new(&path.to_string()))).unwrap_or(false)
    }

    /// Removes several entries at once (never their files); one
    /// `library_undo_remove` brings them all back. Returns how many.
    #[func]
    fn library_remove_all(&mut self, paths: PackedStringArray) -> i64 {
        let paths = path_list(&paths);
        runtime_cell::with(|rt| rt.library_remove_all(&paths)).map_or(0, to_i64)
    }

    /// Looks for entries whose folder is gone from this computer, in the
    /// background; `missing_repos_ready` says when `missing_repos` has them.
    #[func]
    fn load_missing_repos(&mut self) {
        runtime_cell::with(|rt| rt.load_missing_repos());
    }

    /// The entries whose folder is gone, in the order added: `{path, drive
    /// (the drive, share or volume that is not connected, or "")}`. Empty
    /// while it looks.
    #[func]
    fn missing_repos(&self) -> Array<VarDictionary> {
        let missing = runtime_cell::with(|rt| rt.missing_repos().map(<[_]>::to_vec));
        missing
            .flatten()
            .unwrap_or_default()
            .iter()
            .map(|m| {
                vdict! {
                    "path" => &path_str(&m.path),
                    "drive" => &gstr(m.drive.as_deref().unwrap_or_default()),
                }
            })
            .collect()
    }

    #[func]
    fn library_can_undo_remove(&self) -> bool {
        runtime_cell::with(|rt| rt.library().can_undo_remove()).unwrap_or(false)
    }

    /// Puts the last removed entry back; returns its path, or "".
    #[func]
    fn library_undo_remove(&mut self) -> GString {
        runtime_cell::with(|rt| rt.library_undo_remove())
            .flatten()
            .map_or_else(GString::new, |p| path_str(&p))
    }

    /// Sets the display name; an empty `name` (or the folder name) clears it.
    #[func]
    fn library_rename(&mut self, path: GString, name: GString) -> bool {
        runtime_cell::with(|rt| rt.library_rename(Path::new(&path.to_string()), &name.to_string()))
            .unwrap_or(false)
    }

    #[func]
    fn library_pin(&mut self, path: GString, pinned: bool) -> bool {
        runtime_cell::with(|rt| rt.library_pin(Path::new(&path.to_string()), pinned))
            .unwrap_or(false)
    }

    /// Moves entry `old` to the repository folder `new` (Change location);
    /// its per-repo UI state moves too.
    #[func]
    fn library_relocate(&mut self, old: GString, new: GString) -> bool {
        let (old, new) = (
            PathBuf::from(old.to_string()),
            PathBuf::from(new.to_string()),
        );
        let moved = runtime_cell::with(|rt| rt.library_relocate(&old, &new)).unwrap_or(false);
        if moved {
            let _ = self.ui_state.rename(&old, &new);
        }
        moved
    }

    /// Moves the UI state kept for worktree `old` (its view, settings and
    /// commit draft) to `new`, after the worktree moved.
    #[func]
    fn move_ui_state(&mut self, old: GString, new: GString) -> GString {
        let (old, new) = (
            PathBuf::from(old.to_string()),
            PathBuf::from(new.to_string()),
        );
        self.ui_state
            .rename(&old, &new)
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// The linked worktrees `linked` (paths in the default order) of
    /// repository `repo` (its main worktree) as the strip has them
    /// (`WorktreeLayout`): `{order, pinned}`, the first `pinned` of `order`
    /// pinned. The layout is saved when it changed, so a worktree seen once
    /// keeps its place and a deleted one loses its pin.
    #[func]
    fn worktree_layout(&mut self, repo: GString, linked: PackedStringArray) -> VarDictionary {
        let repo = PathBuf::from(repo.to_string());
        let layout = self.read_worktree_layout(&repo, &linked);
        self.save_worktree_layout(&repo, &layout);
        layout_dict(&layout)
    }

    /// Moves linked worktree `path` of `repo` to place `index` (counted
    /// without it) among `linked` (the default order), pinned or not, and
    /// saves the layout (`WorktreeLayout::place`).
    #[func]
    fn place_worktree(
        &mut self,
        repo: GString,
        linked: PackedStringArray,
        path: GString,
        index: i64,
        pinned: bool,
    ) {
        let repo = PathBuf::from(repo.to_string());
        let layout = self.read_worktree_layout(&repo, &linked).place(
            &path.to_string(),
            usize::try_from(index).unwrap_or(0),
            pinned,
        );
        self.save_worktree_layout(&repo, &layout);
    }

    fn read_worktree_layout(&self, repo: &Path, linked: &PackedStringArray) -> WorktreeLayout {
        let current: Vec<String> = linked.as_slice().iter().map(|p| p.to_string()).collect();
        WorktreeLayout::arrange(
            &self.ui_state.list(repo, WORKTREE_ORDER_KEY),
            &self.ui_state.list(repo, PINNED_WORKTREES_KEY),
            &current,
        )
    }

    fn save_worktree_layout(&mut self, repo: &Path, layout: &WorktreeLayout) {
        self.save_paths(repo, WORKTREE_ORDER_KEY, &layout.order);
        self.save_paths(repo, PINNED_WORKTREES_KEY, layout.pins());
    }

    /// Saves the paths kept for `repo` under `key` when they changed.
    fn save_paths(&mut self, repo: &Path, key: &str, paths: &[String]) {
        if self.ui_state.list(repo, key) == paths {
            return;
        }
        let result = if paths.is_empty() {
            self.ui_state.remove_list(repo, key)
        } else {
            self.ui_state.set_list(repo, key, paths.to_vec())
        };
        if let Err(e) = result {
            godot_warn!("{e}");
        }
    }

    /// The linked worktrees of library entry `path`, read after every
    /// summary asked for, those that need attention first: `{path, name,
    /// branch ("" when detached), missing, conflict (or an operation in
    /// progress), changed}`. Empty until they are listed.
    #[func]
    fn home_worktrees(&self, path: GString) -> Array<VarDictionary> {
        runtime_cell::with(|rt| {
            rt.home_worktrees(Path::new(&path.to_string()))
                .into_iter()
                .map(|w| {
                    vdict! {
                        "path" => &path_str(&w.path),
                        "name" => &gstr(&w.name),
                        "branch" => &gstr(w.branch.as_deref().unwrap_or_default()),
                        "missing" => w.missing,
                        "conflict" => w.conflict(),
                        "changed" => to_i64(w.changed()),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Home shows or hides: hidden, linked worktrees are not read.
    #[func]
    fn set_home_shown(&mut self, shown: bool) {
        runtime_cell::with(|rt| rt.set_home_shown(shown));
    }

    /// Reads the summaries of library entries `paths` in the background
    /// (a few at a time); each one ends with `repo_summary_ready`, and its
    /// linked worktrees with `home_worktrees_changed`.
    #[func]
    fn load_repo_summaries(&mut self, paths: PackedStringArray) {
        let paths = path_list(&paths);
        runtime_cell::with(|rt| rt.load_summaries(&paths));
    }

    /// The last summary read for `path`: `{missing, error (as git_error's,
    /// or {}), branch, detached, changes, conflicts, upstream, ahead,
    /// behind}`, or {} before the first read.
    #[func]
    fn repo_summary(&self, path: GString) -> VarDictionary {
        runtime_cell::with(|rt| rt.summary(Path::new(&path.to_string())).map(summary_dict))
            .flatten()
            .unwrap_or_default()
    }

    /// History's search qualifier `token` (`author:max`, docs/HISTORY.md)
    /// as `{key, value, token}` (the token written back), or `{}` when it is
    /// no qualifier (unknown key, empty or invalid value).
    #[func]
    fn history_filter(&self, token: GString) -> VarDictionary {
        HistoryFilter::parse(&token.to_string())
            .map(|filter| {
                vdict! {
                    "key" => filter.key(),
                    "value" => &gstr(&filter.value()),
                    "token" => &gstr(&filter.token()),
                }
            })
            .unwrap_or_default()
    }

    /// The known qualifiers in `text` (pasted into History's field) as
    /// `{filters, text}`: their tokens and the text left.
    #[func]
    fn history_split_text(&self, text: GString) -> VarDictionary {
        let (filters, rest) = split_text(&text.to_string());
        let tokens: PackedStringArray = filters.iter().map(|f| gstr(&f.token())).collect();
        vdict! { "filters" => &tokens, "text" => &gstr(&rest) }
    }

    /// The path chips in `text` typed or pasted into Search's field
    /// (`path:src/`, `-path:tests/`) as `{filters, text}`: their tokens and
    /// the text left (what is searched).
    #[func]
    fn search_split_text(&self, text: GString) -> VarDictionary {
        let (filters, rest) = split_text_keys(&text.to_string(), &PATH_KEYS);
        let tokens: PackedStringArray = filters.iter().map(|f| gstr(&f.token())).collect();
        vdict! { "filters" => &tokens, "text" => &gstr(&rest) }
    }

    /// Monday 00:00 of the week holding `time` (Unix seconds), in a local
    /// time `offset` seconds east of UTC (docs/ACTIVITY.md).
    #[func]
    fn activity_week_start(&self, time: i64, offset: i64) -> i64 {
        activity::week_start(time, offset)
    }

    /// Reads the week from `start` (`activity_week_start`) of every library
    /// repository in the background, a few at a time: first every
    /// repository's events, then the work left behind (kept across weeks;
    /// read again with `left`). Each read ends with `activity_ready`; another
    /// week drops what was read of the last one's events. `now` tells the
    /// current week. Returns the repositories read, in library order.
    #[func]
    fn load_activity(&mut self, start: i64, now: i64, left: bool) -> PackedStringArray {
        runtime_cell::with(|rt| {
            rt.load_activity(start, now, left)
                .iter()
                .map(|p| path_str(p))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Activity reads are queued or running.
    #[func]
    fn activity_busy(&self) -> bool {
        runtime_cell::with(|rt| rt.activity_busy()).unwrap_or(false)
    }

    /// What has arrived of `path` for the week asked for last, or {}:
    /// `{week_start, events_read, left_read, missing, error (as git_error's,
    /// or {}), email, events:
    /// [{time, day (0 Monday … 6), kind (commit, merge, branch_created,
    /// rebase, fast_forward, shelf), branch, oid, text}] newest first, left:
    /// [{kind (uncommitted, unpushed, never_pushed, shelf), branch,
    /// worktree, count, since (-1 unknown), oid, name}] (the week's)}`.
    #[func]
    fn activity(&self, path: GString) -> VarDictionary {
        runtime_cell::with(|rt| {
            rt.activity(Path::new(&path.to_string()))
                .as_ref()
                .map(activity_dict)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Looks for repositories under `root`, `depth` folders down; returns
    /// the job id (`repository_job_*` signals, then `scan_results`).
    #[func]
    fn scan_repositories(&mut self, root: GString, depth: i64) -> i64 {
        let depth = usize::try_from(depth).unwrap_or(gitbello_core::scan::DEFAULT_DEPTH);
        job_id(runtime_cell::with(|rt| {
            rt.scan(Path::new(&root.to_string()), depth)
        }))
    }

    /// The repositories a finished scan found (once): `{path, worktrees,
    /// bare, known (already in the library)}`.
    #[func]
    fn scan_results(&mut self, job: i64) -> Array<VarDictionary> {
        let Ok(job) = u64::try_from(job) else {
            return Array::new();
        };
        runtime_cell::with(|rt| {
            let mut rows = Array::new();
            for hit in rt.take_scan(job).unwrap_or_default() {
                let worktrees: PackedStringArray =
                    hit.worktrees.iter().map(|p| path_str(p)).collect();
                rows.push(&vdict! {
                    "path" => &path_str(&hit.path),
                    "worktrees" => &worktrees,
                    "bare" => hit.bare,
                    "known" => rt.library().contains(&hit.path),
                });
            }
            rows
        })
        .unwrap_or_default()
    }

    /// Resolves folder `path` to its repository in the background; with
    /// `expected_for` (a library entry) also compares root commits. Returns
    /// the job id (`repository_job_*` signals, then `location_result`).
    #[func]
    fn check_location(&mut self, path: GString, expected_for: GString) -> i64 {
        let expected = PathBuf::from(expected_for.to_string());
        let expected = (!expected.as_os_str().is_empty()).then_some(expected);
        job_id(runtime_cell::with(|rt| {
            rt.check_location(Path::new(&path.to_string()), expected.as_deref())
        }))
    }

    /// Reads the global identity and the identity of every Home repository
    /// in the background (Commit as…'s list); `identities_loaded` says when.
    #[func]
    fn load_identities(&mut self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_identities()))
    }

    /// The identities `load_identities` read last, the global one first:
    /// `[{name, email, global}]` (empty before the first read).
    #[func]
    fn identities(&self) -> Array<VarDictionary> {
        runtime_cell::with(|rt| {
            rt.identities()
                .unwrap_or_default()
                .iter()
                .map(|k| {
                    vdict! {
                        "name" => &gstr(&k.name),
                        "email" => &gstr(&k.email),
                        "global" => k.global,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Adds the repository of folder `path`, which git refuses for its
    /// owner, to git's global `safe.directory`, then opens again what git
    /// refused (worktrees, Home summaries). Returns the job id
    /// (`repository_job_*` signals).
    #[func]
    fn trust_folder(&mut self, path: GString) -> i64 {
        job_id(runtime_cell::with(|rt| {
            rt.trust_folder(Path::new(&path.to_string()))
        }))
    }

    /// A finished location check (once): `{path, root ("" when the folder is
    /// not in a repository), same_root (1 same, 0 different, -1 unknown)}`.
    #[func]
    fn location_result(&mut self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        runtime_cell::with(|rt| rt.take_location(job))
            .flatten()
            .map(|check| {
                vdict! {
                    "path" => &path_str(&check.path),
                    "root" => &check.root.as_deref().map_or_else(GString::new, path_str),
                    "same_root" => check.same_root.map_or(-1, i64::from),
                }
            })
            .unwrap_or_default()
    }

    /// The bundled `.gitignore` templates, `{name, global}` (`global`: an
    /// editor's or a system's files), the projects' first, each by name.
    #[func]
    fn gitignore_templates(&self) -> Array<VarDictionary> {
        GITIGNORE_TEMPLATES
            .iter()
            .map(|t| vdict! { "name" => &gstr(t.name), "global" => t.global })
            .collect()
    }

    /// The templates that suit `folder` from the files at its top (none when
    /// it is missing or empty), then this system's.
    #[func]
    fn gitignore_suggestions(&self, folder: GString) -> PackedStringArray {
        let entries = gitbello_core::new_repo::folder_entries(Path::new(&folder.to_string()));
        gitbello_core::new_repo::suggested_templates(&entries, std::env::consts::OS)
            .into_iter()
            .map(gstr)
            .collect()
    }

    /// Why `path` cannot be initialized in place, or "".
    #[func]
    fn init_folder_error(&self, path: GString) -> GString {
        gstr(init_folder_error(Path::new(&path.to_string())).unwrap_or_default())
    }

    /// Where Clone suggests putting a repository: the Settings folder, the
    /// last clone's parent folder, or "" (the documents folder).
    #[func]
    fn clone_folder(&self) -> GString {
        runtime_cell::with(|rt| {
            let c = rt.config();
            c.clone_folder
                .as_deref()
                .or(c.last_clone_folder.as_deref())
                .map_or_else(GString::new, path_str)
        })
        .unwrap_or_default()
    }

    /// The folder last scanned for repositories (an `ssh://` URL on a
    /// host), or "".
    #[func]
    fn scan_folder(&self) -> GString {
        runtime_cell::with(|rt| {
            let folder = rt.config().last_scan_folder.as_deref();
            folder.map_or_else(GString::new, path_str)
        })
        .unwrap_or_default()
    }

    /// Tabs to restore on launch, in order: `{"path": …}` for a repository,
    /// `{"page": kind}` for one of the app's own pages.
    #[func]
    fn saved_tabs(&self) -> Array<VarDictionary> {
        runtime_cell::with(|rt| {
            rt.config()
                .open_tabs
                .iter()
                .map(|tab| match tab {
                    OpenTab::Repo(path) => vdict! { "path" => &path_str(path) },
                    OpenTab::Page(kind) => vdict! { "page" => &gstr(kind) },
                })
                .collect()
        })
        .unwrap_or_default()
    }

    #[func]
    fn saved_active_tab(&self) -> i64 {
        runtime_cell::with(|rt| rt.config().active_tab.map_or(-1, to_i64)).unwrap_or(-1)
    }

    /// Remembers open tabs (as `saved_tabs` gives them) in the config file.
    /// Returns an error message, or an empty string.
    #[func]
    fn save_tabs(&mut self, tabs: Array<VarDictionary>, active: i64) -> GString {
        runtime_cell::with(|rt| {
            let config = rt.config_mut();
            config.open_tabs = tabs
                .iter_shared()
                .filter_map(|tab| {
                    if let Some(kind) = tab.get("page") {
                        Some(OpenTab::Page(kind.to_string()))
                    } else {
                        tab.get("path")
                            .map(|path| OpenTab::Repo(PathBuf::from(path.to_string())))
                    }
                })
                .collect();
            config.active_tab = usize::try_from(active).ok();
            rt.save_config()
                .err()
                .map_or_else(GString::new, |e| gstr(&e.to_string()))
        })
        .unwrap_or_default()
    }

    /// `system`, `light` or `dark`.
    #[func]
    fn theme_choice(&self) -> GString {
        runtime_cell::with(|rt| gstr(rt.config().theme.as_str()))
            .unwrap_or_else(|| gstr(ThemeChoice::System.as_str()))
    }

    #[func]
    fn set_theme_choice(&mut self, choice: GString) -> bool {
        let Some(theme) = ThemeChoice::parse(&choice.to_string()) else {
            return false;
        };
        runtime_cell::with(|rt| {
            rt.config_mut().theme = theme;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// UI state saved for repository `repo` (any of its paths), such as
    /// `history_width`: name to integer.
    #[func]
    fn repo_ui_state(&self, repo: GString) -> VarDictionary {
        let mut out = VarDictionary::new();
        for (name, value) in self.ui_state.get(Path::new(&repo.to_string())) {
            out.set(&gstr(&name), value);
        }
        out
    }

    /// Saves one UI state value for `repo`. Returns an error message, or an
    /// empty string.
    #[func]
    fn set_repo_ui_state(&mut self, repo: GString, name: GString, value: i64) -> GString {
        self.ui_state
            .set(Path::new(&repo.to_string()), &name.to_string(), value)
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// The views worktree `worktree` was left with: `{open: PackedStringArray
    /// (ids of the views open on demand), views: {id: {name: text}}}` (each
    /// view's request and selection), or empty when nothing is saved.
    #[func]
    fn saved_views(&self, worktree: GString) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(saved) = self.ui_state.views(Path::new(&worktree.to_string())) else {
            return out;
        };
        let open: PackedStringArray = saved.open.iter().map(|id| gstr(id)).collect();
        let mut views = VarDictionary::new();
        for (id, values) in &saved.views {
            let mut view = VarDictionary::new();
            for (name, value) in values {
                view.set(&gstr(name), &gstr(value));
            }
            views.set(&gstr(id), &view);
        }
        out.set("open", &open);
        out.set("views", &views);
        out
    }

    /// Saves the views worktree `worktree` is left with, shaped as
    /// `saved_views` returns them (values are kept as text). Returns an
    /// error message, or an empty string.
    #[func]
    fn set_saved_views(&mut self, worktree: GString, saved: VarDictionary) -> GString {
        let open = saved
            .get("open")
            .and_then(|v| v.try_to::<PackedStringArray>().ok())
            .map(|ids| ids.as_slice().iter().map(GString::to_string).collect())
            .unwrap_or_default();
        let mut views = std::collections::BTreeMap::new();
        if let Some(by_id) = saved
            .get("views")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        {
            for (id, values) in by_id.iter_shared() {
                let Ok(values) = values.try_to::<VarDictionary>() else {
                    continue;
                };
                let values: std::collections::BTreeMap<String, String> = values
                    .iter_shared()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect();
                views.insert(id.to_string(), values);
            }
        }
        self.ui_state
            .set_views(
                Path::new(&worktree.to_string()),
                ui_state::SavedViews { open, views },
            )
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Forgets the views saved for worktree `worktree` (its tab or chip
    /// closed). Returns an error message, or an empty string.
    #[func]
    fn forget_saved_views(&mut self, worktree: GString) -> GString {
        self.ui_state
            .forget_views(Path::new(&worktree.to_string()))
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Forgets the views saved for every worktree (smoke tests start like a
    /// first launch).
    #[func]
    fn forget_all_saved_views(&mut self) {
        let _ = self.ui_state.forget_all_views();
    }

    /// Takes a copy of the settings and the UI state, for
    /// `restore_settings` (the smoke runner takes one as it starts).
    #[func]
    fn snapshot_settings(&mut self) {
        let config = runtime_cell::with(|rt| rt.config().clone()).unwrap_or_default();
        self.settings_snapshot = Some((config, self.ui_state.clone()));
    }

    /// Puts back the settings and UI state `snapshot_settings` copied,
    /// saving them (the smoke runner, before each test, so no test sees
    /// another's settings). Returns whether anything changed.
    #[func]
    fn restore_settings(&mut self) -> bool {
        // Stand-in hosts a test took down answer again.
        gitbello_core::ssh::reset_stand_in();
        let Some((config, ui)) = &self.settings_snapshot else {
            return false;
        };
        let ui_changed = self.ui_state.restore(ui).unwrap_or(true);
        let config_changed = runtime_cell::with(|rt| {
            if rt.config() == config {
                return false;
            }
            *rt.config_mut() = config.clone();
            let _ = rt.save_config();
            true
        })
        .unwrap_or(false);
        ui_changed || config_changed
    }

    /// The unsent commit message saved for worktree `worktree`:
    /// `[summary, body]`, or empty when there is none.
    #[func]
    fn commit_draft(&self, worktree: GString) -> PackedStringArray {
        let list = self
            .ui_state
            .list(Path::new(&worktree.to_string()), COMMIT_DRAFT_KEY);
        let mut out = PackedStringArray::new();
        if let [summary, body] = list.as_slice() {
            out.push(summary.as_str());
            out.push(body.as_str());
        }
        out
    }

    /// Saves the unsent commit message of `worktree`; an empty one removes
    /// it. Returns an error message, or an empty string.
    #[func]
    fn set_commit_draft(&mut self, worktree: GString, summary: GString, body: GString) -> GString {
        let worktree = PathBuf::from(worktree.to_string());
        let (summary, body) = (summary.to_string(), body.to_string());
        if self.ui_state.list(&worktree, COMMIT_DRAFT_KEY) == [summary.clone(), body.clone()] {
            return GString::new();
        }
        let saved = if summary.trim().is_empty() && body.trim().is_empty() {
            self.ui_state.remove_list(&worktree, COMMIT_DRAFT_KEY)
        } else {
            self.ui_state
                .set_list(&worktree, COMMIT_DRAFT_KEY, vec![summary, body])
        };
        saved
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Puts back the commit groups saved for `session`'s worktree, once per
    /// open session and after its first status (until then nothing is
    /// saved). Returns whether the session's groups are restored.
    #[func]
    fn restore_commit_groups(&mut self, mut session: Gd<RepoSession>) -> bool {
        if session.bind().groups_restored() {
            return true;
        }
        let saved = self.ui_state.commit_groups(session.bind().key());
        session.bind_mut().restore_groups(saved.as_ref())
    }

    /// Saves `session`'s commit groups for its worktree (with one group, it
    /// removes them); nothing before they were restored. Returns an error
    /// message, or an empty string.
    #[func]
    fn save_commit_groups(&mut self, session: Gd<RepoSession>) -> GString {
        let session = session.bind();
        let Some(groups) = session.groups_to_save() else {
            return GString::new();
        };
        self.ui_state
            .set_commit_groups(session.key(), groups)
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Forgets the commit groups saved for worktree `worktree` (deleted or
    /// pruned). Returns an error message, or an empty string.
    #[func]
    fn forget_commit_groups(&mut self, worktree: GString) -> GString {
        self.ui_state
            .set_commit_groups(Path::new(&worktree.to_string()), None)
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Whether commit groups are saved for worktree `worktree` (for tests).
    #[func]
    fn has_saved_commit_groups(&self, worktree: GString) -> bool {
        self.ui_state
            .commit_groups(Path::new(&worktree.to_string()))
            .is_some()
    }

    /// The folder a patch was last saved to, or "".
    #[func]
    fn last_patch_folder(&self) -> GString {
        gstr(
            self.ui_state
                .app_list(PATCH_FOLDER_KEY)
                .first()
                .map_or("", String::as_str),
        )
    }

    /// Remembers `folder` as where patches are saved. Returns an error
    /// message, or an empty string.
    #[func]
    fn set_last_patch_folder(&mut self, folder: GString) -> GString {
        self.ui_state
            .set_app_list(PATCH_FOLDER_KEY, vec![folder.to_string()])
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Whether the file at `path` starts like a diff or a mailbox (a dropped
    /// file Apply patch takes); reads its first 64 KiB.
    #[func]
    fn is_patch_file(&self, path: GString) -> bool {
        gitbello_core::runtime::is_patch_file(Path::new(&path.to_string()))
    }

    /// A patch's file name: `commit` (`a` the subject: `0001-<slug>.patch`),
    /// `comparison` (`<a>-vs-<b>.patch`) or `file` (`a` its path).
    #[func]
    fn patch_file_name(&self, kind: GString, a: GString, b: GString) -> GString {
        let (a, b) = (a.to_string(), b.to_string());
        gstr(&match kind.to_string().as_str() {
            "commit" => patch::commit_file_name(&a),
            "file" => patch::file_patch_name(&a),
            _ => patch::comparison_file_name(&a, &b),
        })
    }

    /// The repository's recent comparisons, newest first:
    /// `convert::recent_comparison` each.
    #[func]
    fn compare_recent(&self, repo: GString) -> Array<VarDictionary> {
        let mut out = Array::new();
        for line in self.ui_state.list(Path::new(&repo.to_string()), RECENT_KEY) {
            if let Some(recent) = RecentComparison::decode(&line) {
                out.push(&convert::recent_comparison(&recent));
            }
        }
        out
    }

    /// Puts a comparison first among `repo`'s recent ones (`right` is
    /// ignored when `working`; `mode` "" is the default; the names are what
    /// to list a commit side as, or ""). Returns an error message, or an
    /// empty string.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn add_compare_recent(
        &mut self,
        repo: GString,
        left: GString,
        right: GString,
        working: bool,
        mode: GString,
        left_name: GString,
        right_name: GString,
    ) -> GString {
        let repo = PathBuf::from(repo.to_string());
        let entry = RecentComparison {
            left: left.to_string(),
            right: if working {
                CompareSide::WorkingCopy
            } else {
                CompareSide::Rev(right.to_string())
            },
            mode: CompareMode::parse(&mode.to_string()),
            left_name: left_name.to_string(),
            right_name: right_name.to_string(),
        };
        let list = push_recent(&self.ui_state.list(&repo, RECENT_KEY), &entry);
        self.ui_state
            .set_list(&repo, RECENT_KEY, list)
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// The saved mode of `viewer` (`text`, `markdown` or `image`), such as
    /// `split`.
    #[func]
    fn diff_mode(&self, viewer: GString) -> GString {
        let viewer = Viewer::parse(&viewer.to_string()).unwrap_or_default();
        let mode = runtime_cell::with(|rt| match viewer {
            Viewer::Text => rt.config().diff_text_mode,
            Viewer::Image => rt.config().diff_image_mode,
            Viewer::Markdown => rt.config().diff_markdown_mode,
            Viewer::None => viewer.default_mode(),
        })
        .unwrap_or(viewer.default_mode());
        GString::from(mode.id())
    }

    /// Saves `mode` for `viewer`; false when `mode` is not one of its modes
    /// or the config could not be written.
    #[func]
    fn set_diff_mode(&mut self, viewer: GString, mode: GString) -> bool {
        let viewer = Viewer::parse(&viewer.to_string()).unwrap_or_default();
        let Some(mode) =
            DiffMode::parse(&mode.to_string()).filter(|m| viewer.all_modes().contains(m))
        else {
            return false;
        };
        runtime_cell::with(|rt| {
            match viewer {
                Viewer::Text => rt.config_mut().diff_text_mode = mode,
                Viewer::Image => rt.config_mut().diff_image_mode = mode,
                Viewer::Markdown => rt.config_mut().diff_markdown_mode = mode,
                Viewer::None => return false,
            }
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Makes `owner` the owner of the window `hwnd` (both from
    /// `DisplayServer.window_get_native_handle`) on Windows, which keeps it
    /// above its owner without blocking it; whether it is now. Elsewhere
    /// always false.
    #[func]
    fn set_window_owner(&self, hwnd: i64, owner: i64) -> bool {
        crate::window_owner::set(hwnd as isize, owner as isize)
    }

    /// The handle of the window that owns `hwnd` (0 for none, and off Windows).
    #[func]
    fn window_owner(&self, hwnd: i64) -> i64 {
        crate::window_owner::get(hwnd as isize) as i64
    }

    /// Takes the app's windows off the screen as it quits, on Windows (Godot
    /// cannot hide its main window). Elsewhere they stay until the end.
    #[func]
    fn hide_windows(&self) {
        // Past here a launch gets an app of its own (`exit_tree`).
        crate::instance::close();
        crate::quitting::hide_windows();
    }

    /// What this launch and later ones asked to open since the last call
    /// (docs/COMMAND.md), oldest first: `{kind, repo, file, line, left,
    /// right, mode}` with the keys of its kind (`focus`, `repo`, `file`,
    /// `history`, `blame`, `compare`); `line` from 1, 0 for none; `right` ""
    /// for the working copy, `mode` "" for the default.
    #[func]
    fn take_open_requests(&self) -> Array<VarDictionary> {
        crate::instance::take()
            .iter()
            .map(convert::open_request_dict)
            .collect()
    }

    /// Whether another gitbello runs and does not answer: this one must end.
    #[func]
    fn is_shut_out(&self) -> bool {
        crate::instance::no_answer()
    }

    /// Restores the window `hwnd` if it is minimized and brings it to the
    /// front, on Windows; elsewhere false (`DisplayServer` does it).
    #[func]
    fn come_forward(&self, hwnd: i64) -> bool {
        crate::window_owner::come_forward(hwnd as isize)
    }

    /// Makes the window `hwnd` (`DisplayServer.window_get_native_handle`)
    /// draw its title bar itself (`on`), or gives it back the system's, on
    /// Windows (`title_frame`); whether its frame is hooked after. Elsewhere
    /// always false.
    #[func]
    fn set_title_frame(&self, hwnd: i64, on: bool) -> bool {
        crate::title_frame::enable(hwnd as isize, on)
    }

    /// The hooked window's drag area and the empty space after its tabs
    /// (both dragged and double-clicked as its title bar; a right-click in
    /// the tabs' one reaches the window), in client pixels.
    #[func]
    fn set_title_caption(&self, hwnd: i64, drag: Rect2i, tabs: Rect2i) {
        let corners = |rect: Rect2i| {
            let end = rect.end();
            [rect.position.x, rect.position.y, end.x, end.y]
        };
        crate::title_frame::set_caption(hwnd as isize, corners(drag), corners(tabs));
    }

    /// Whether the window `hwnd`'s frame is hooked (`set_title_frame`).
    #[func]
    fn title_frame_active(&self, hwnd: i64) -> bool {
        crate::title_frame::active(hwnd as isize)
    }

    /// Whether diffs show the minimap (saved in the config); without it
    /// only the strip of change marks is shown.
    #[func]
    fn diff_minimap(&self) -> bool {
        runtime_cell::with(|rt| rt.config().diff_minimap).unwrap_or(true)
    }

    #[func]
    fn set_diff_minimap(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().diff_minimap = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// The profile picture of `email` once found (ask with the session's
    /// `request_avatar`): `{bytes (the image file), format ("png", "jpg"
    /// or "webp")}`, or {} (draw initials).
    #[func]
    fn avatar(&self, email: GString) -> VarDictionary {
        runtime_cell::with(|rt| {
            rt.avatar(&email.to_string()).map(|picture| {
                vdict! {
                    "bytes" => &PackedByteArray::from(&picture.bytes[..]),
                    "format" => picture.format.extension(),
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The view switch's layout (saved in the config): `order`, every view
    /// id once, and `pinned`, the always-shown ones in that order.
    #[func]
    fn view_layout(&self) -> VarDictionary {
        let layout = runtime_cell::with(|rt| rt.config().views.clone()).unwrap_or_default();
        let ids = |list: &[String]| {
            list.iter()
                .map(|id| gstr(id))
                .collect::<PackedStringArray>()
        };
        vdict! {
            "order" => &ids(&layout.order),
            "pinned" => &ids(&layout.pinned),
        }
    }

    /// Saves the view switch's layout (normalised: unknown ids left out,
    /// missing views appended, the defaults pinned when none is) and returns
    /// it as [`Self::view_layout`] does.
    #[func]
    fn set_view_layout(
        &mut self,
        order: PackedStringArray,
        pinned: PackedStringArray,
    ) -> VarDictionary {
        let strings = |list: &PackedStringArray| {
            list.as_slice()
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<String>>()
        };
        let layout = ViewLayout::new(strings(&order), strings(&pinned));
        runtime_cell::with(|rt| {
            rt.config_mut().views = layout;
            // A failed save keeps the layout for this run.
            let _ = rt.save_config();
        });
        self.view_layout()
    }

    /// The view shown last (a view id), or empty: where the next launch
    /// starts when that view is pinned.
    #[func]
    fn last_view(&self) -> GString {
        self.ui_state
            .app_list(LAST_VIEW_KEY)
            .first()
            .map_or_else(GString::new, |id| gstr(id))
    }

    /// Saves the view shown last. Returns an error message, or an empty
    /// string.
    #[func]
    fn set_last_view(&mut self, id: GString) -> GString {
        let id = id.to_string();
        if self.ui_state.app_list(LAST_VIEW_KEY).first() == Some(&id) {
            return GString::new();
        }
        self.ui_state
            .set_app_list(LAST_VIEW_KEY, vec![id])
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Whether History shows one-line rows (saved in the config); else two
    /// lines with the author line.
    #[func]
    fn history_compact(&self) -> bool {
        runtime_cell::with(|rt| rt.config().history_compact).unwrap_or(false)
    }

    #[func]
    fn set_history_compact(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().history_compact = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether file list `list` (`changes`, `commit`, `compare` or `shelf`)
    /// shows as a folder tree (saved in the config); else a flat list.
    #[func]
    fn list_tree(&self, list: GString) -> bool {
        let Some(list) = TreeList::parse(&list.to_string()) else {
            return false;
        };
        runtime_cell::with(|rt| rt.list_tree(list)).unwrap_or(false)
    }

    /// Shows `list` as a folder tree or a flat list in every repository and
    /// saves it; each open repository's session emits `file_tree_changed`.
    /// False when the list is unknown or saving failed.
    #[func]
    fn set_list_tree(&mut self, list: GString, on: bool) -> bool {
        let Some(list) = TreeList::parse(&list.to_string()) else {
            return false;
        };
        runtime_cell::with(|rt| rt.set_list_tree(list, on).is_ok()).unwrap_or(false)
    }

    /// Whether History's commit diff shows every file in one scroll (All
    /// files mode, saved in the config); else the selected file.
    #[func]
    fn history_all_files(&self) -> bool {
        runtime_cell::with(|rt| rt.config().history_all_files).unwrap_or(false)
    }

    #[func]
    fn set_history_all_files(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().history_all_files = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether Compare's diff shows every file in one scroll (saved).
    #[func]
    fn compare_all_files(&self) -> bool {
        runtime_cell::with(|rt| rt.config().compare_all_files).unwrap_or(false)
    }

    #[func]
    fn set_compare_all_files(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().compare_all_files = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether a shelf's preview shows every file in one scroll (saved).
    #[func]
    fn shelf_all_files(&self) -> bool {
        runtime_cell::with(|rt| rt.config().shelf_all_files).unwrap_or(false)
    }

    #[func]
    fn set_shelf_all_files(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().shelf_all_files = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether Changes' diff shows every changed file in one scroll (saved).
    #[func]
    fn changes_all_files(&self) -> bool {
        runtime_cell::with(|rt| rt.config().changes_all_files).unwrap_or(false)
    }

    #[func]
    fn set_changes_all_files(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().changes_all_files = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Search in repo's saved options: `{match_case, regex, whole_word,
    /// ignored, names}` (bools; names is on by default). Context lines is a setting (`settings`).
    #[func]
    fn search_options(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            let c = rt.config();
            vdict! {
                "match_case" => c.search_match_case,
                "regex" => c.search_regex,
                "whole_word" => c.search_whole_word,
                "ignored" => c.search_ignored,
                "names" => c.search_names,
            }
        })
        .unwrap_or_default()
    }

    /// Saves Search's options; `options` as `search_options` gives them
    /// (a missing key is off, names on). Returns whether the config was
    /// saved.
    #[func]
    fn set_search_options(&mut self, options: VarDictionary) -> bool {
        let flag =
            |name: &str| options.get(name).and_then(|v| v.try_to::<bool>().ok()) == Some(true);
        let names = options
            .get("names")
            .and_then(|v| v.try_to::<bool>().ok())
            .unwrap_or(true);
        runtime_cell::with(|rt| {
            let c = rt.config_mut();
            let next = (
                flag("match_case"),
                flag("regex"),
                flag("whole_word"),
                flag("ignored"),
                names,
            );
            let now = (
                c.search_match_case,
                c.search_regex,
                c.search_whole_word,
                c.search_ignored,
                c.search_names,
            );
            if next == now {
                return true;
            }
            (
                c.search_match_case,
                c.search_regex,
                c.search_whole_word,
                c.search_ignored,
                c.search_names,
            ) = next;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// The last search in files in repository `repo`: `{text, filters,
    /// scope}`, its text, its path chips' tokens and the version searched
    /// (`{oid, subject}`: a commit with its subject, or a ref's full name with
    /// its short one; `{}` for the working copy).
    #[func]
    fn search_state(&self, repo: GString) -> VarDictionary {
        let repo = PathBuf::from(repo.to_string());
        let text = self.ui_state.list(&repo, SEARCH_QUERY_KEY);
        let filters: PackedStringArray = self
            .ui_state
            .list(&repo, SEARCH_PATHS_KEY)
            .iter()
            .map(|t| gstr(t))
            .collect();
        let scope = match self.ui_state.list(&repo, SEARCH_SCOPE_KEY).as_slice() {
            [oid, subject, ..] => vdict! { "oid" => &gstr(oid), "subject" => &gstr(subject) },
            [oid] => vdict! { "oid" => &gstr(oid), "subject" => "" },
            [] => VarDictionary::new(),
        };
        vdict! {
            "text" => &gstr(text.first().map_or("", String::as_str)),
            "filters" => &filters,
            "scope" => &scope,
        }
    }

    /// Remembers `repo`'s last search in files: its `text`, its path chips'
    /// `filters` and the version `scope` searched (`{oid, subject}` as
    /// `search_state` gives it, `{}` for the working copy). Returns an error message, or an empty string.
    #[func]
    fn set_search_state(
        &mut self,
        repo: GString,
        text: GString,
        filters: PackedStringArray,
        scope: VarDictionary,
    ) -> GString {
        let repo = PathBuf::from(repo.to_string());
        let field = |name: &str| {
            scope
                .get(name)
                .and_then(|v| v.try_to::<GString>().ok())
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        let oid = field("oid");
        let scope = if oid.is_empty() {
            Vec::new()
        } else {
            vec![oid, field("subject")]
        };
        self.save_lists(
            &repo,
            &[
                (SEARCH_QUERY_KEY, one(text)),
                (SEARCH_PATHS_KEY, strings(&filters)),
                (SEARCH_SCOPE_KEY, scope),
            ],
        )
    }

    /// History's last search in repository `repo`: `{text, filters}`, its
    /// text and its filter chips' tokens (dates as typed: `since:week`).
    #[func]
    fn history_state(&self, repo: GString) -> VarDictionary {
        let repo = PathBuf::from(repo.to_string());
        let text = self.ui_state.list(&repo, HISTORY_QUERY_KEY);
        let filters: PackedStringArray = self
            .ui_state
            .list(&repo, HISTORY_FILTERS_KEY)
            .iter()
            .map(|t| gstr(t))
            .collect();
        vdict! {
            "text" => &gstr(text.first().map_or("", String::as_str)),
            "filters" => &filters,
        }
    }

    /// Remembers History's search in `repo`: its `text` and its filter
    /// chips' `filters`. Returns an error message, or an empty string.
    #[func]
    fn set_history_state(
        &mut self,
        repo: GString,
        text: GString,
        filters: PackedStringArray,
    ) -> GString {
        let repo = PathBuf::from(repo.to_string());
        self.save_lists(
            &repo,
            &[
                (HISTORY_QUERY_KEY, one(text)),
                (HISTORY_FILTERS_KEY, strings(&filters)),
            ],
        )
    }

    /// Whether blame skips changes that only touched whitespace (saved in
    /// the config).
    #[func]
    fn blame_ignore_whitespace(&self) -> bool {
        runtime_cell::with(|rt| rt.config().blame_ignore_whitespace).unwrap_or(false)
    }

    #[func]
    fn set_blame_ignore_whitespace(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().blame_ignore_whitespace = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether read-only diffs (History, Compare, shelves)
    /// leave out changes that only touch whitespace (saved in the config).
    #[func]
    fn diff_ignore_whitespace(&self) -> bool {
        runtime_cell::with(|rt| rt.config().diff_ignore_whitespace).unwrap_or(false)
    }

    /// Changes it and reloads the read-only diffs shown (`diff_changed`
    /// follows on each session).
    #[func]
    fn set_diff_ignore_whitespace(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| rt.set_diff_ignore_whitespace(value).is_ok()).unwrap_or(false)
    }

    /// How far blame follows moved lines (saved in the config): "off",
    /// "file" (within the file, `-M`) or "files" (also from other files,
    /// `-C`).
    #[func]
    fn blame_follow(&self) -> GString {
        runtime_cell::with(|rt| GString::from(rt.config().blame_follow.id()))
            .unwrap_or_else(|| GString::from("off"))
    }

    /// Saves `id` (see `blame_follow`); false for an unknown one.
    #[func]
    fn set_blame_follow(&mut self, id: GString) -> bool {
        let Some(follow) = BlameFollow::from_id(&id.to_string()) else {
            return false;
        };
        runtime_cell::with(|rt| {
            rt.config_mut().blame_follow = follow;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether History draws the commit graph beside its rows (saved in the
    /// config).
    #[func]
    fn history_graph(&self) -> bool {
        runtime_cell::with(|rt| rt.config().history_graph).unwrap_or(true)
    }

    #[func]
    fn set_history_graph(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().history_graph = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether the Files view's tree lists ignored files (saved in the
    /// config). Setting it, `files_tree_changed` follows in each session.
    #[func]
    fn files_show_ignored(&self) -> bool {
        runtime_cell::with(|rt| rt.config().files_show_ignored).unwrap_or(true)
    }

    #[func]
    fn set_files_show_ignored(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| {
            rt.config_mut().files_show_ignored = value;
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Whether History's search shows only the matching commits (saved in
    /// the config).
    #[func]
    fn history_only_matches(&self) -> bool {
        runtime_cell::with(|rt| rt.history_only_matches()).unwrap_or(false)
    }

    #[func]
    fn set_history_only_matches(&mut self, value: bool) -> bool {
        runtime_cell::with(|rt| rt.set_history_only_matches(value)).unwrap_or(false)
    }

    /// `ff-only`, `merge` or `rebase`: what a plain pull does.
    #[func]
    fn pull_mode(&self) -> GString {
        runtime_cell::with(|rt| gstr(rt.config().pull_mode.as_str())).unwrap_or_default()
    }

    /// Opens the configured (or the platform's) terminal in `path`; on an
    /// SSH host, a local terminal running ssh into it (docs/SSH.md).
    /// Returns an error message, or an empty string.
    #[func]
    fn open_terminal(&self, path: GString) -> GString {
        let template = runtime_cell::with(|rt| rt.config().terminal_command.clone()).flatten();
        let dir = PathBuf::from(path.to_string());
        let result = match gitbello_core::ssh::Location::parse(&dir) {
            Some(location) => {
                let forward =
                    runtime_cell::with(|rt| rt.library().host_config(&location.host).forward_agent)
                        .unwrap_or(false);
                launch::launch_ssh_terminal(template.as_deref(), &location, forward)
            }
            None => launch::launch_terminal(template.as_deref(), &dir),
        };
        result
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }

    /// Why `name` cannot be a branch or tag name, or an empty string.
    #[func]
    fn ref_name_error(&self, name: GString) -> GString {
        gstr(ref_name_error(&name.to_string()).unwrap_or_default())
    }

    /// Why `prefix` cannot start branch names, or "" (see the
    /// `branch_prefix` setting).
    #[func]
    fn branch_prefix_error(&self, prefix: GString) -> GString {
        gstr(branch_prefix_error(&prefix.to_string()).unwrap_or_default())
    }

    /// Why a repository cannot be created or cloned at `path` (it must be
    /// missing or an empty folder), or an empty string.
    #[func]
    fn new_repository_path_error(&self, path: GString) -> GString {
        gstr(new_worktree_path_error(Path::new(&path.to_string())).unwrap_or_default())
    }

    /// Why a new worktree cannot go at `path` (it must be missing or an empty
    /// folder), or an empty string. A folder on an SSH host is not looked at
    /// here, on the main thread: the create's job does.
    #[func]
    fn new_worktree_path_error(&self, path: GString) -> GString {
        let path = PathBuf::from(path.to_string());
        if gitbello_core::files::is_remote(&path) {
            return GString::new();
        }
        gstr(new_worktree_path_error(&path).unwrap_or_default())
    }

    /// `path`, or the first of `path-2`, `path-3`… a new worktree can go in
    /// when `path` is taken (as creating a worktree picks it). A path on an
    /// SSH host comes back as it is (see [`Self::new_worktree_path_error`]).
    #[func]
    fn free_worktree_path(&self, path: GString) -> GString {
        let path = PathBuf::from(path.to_string());
        if gitbello_core::files::is_remote(&path) {
            return path_str(&path);
        }
        path_str(&free_worktree_path(&path))
    }

    /// Whether auto-fetch is waiting for a metered connection to end.
    #[func]
    fn auto_fetch_paused(&self) -> bool {
        runtime_cell::with(|rt| rt.auto_fetch_paused()).unwrap_or(false)
    }

    /// The settings the Settings dialog edits: `{pull_mode,
    /// auto_fetch_minutes, auto_fetch_on_metered, terminal_command,
    /// worktree_template, branch_prefix, language, accent, added_color,
    /// removed_color, code_size, interface_size, clone_folder, diff_minimap, ignore_hint,
    /// save_without_asking, system_title_bar, cherry_pick_record_origin, search_context, graph_lanes,
    /// avatars, avatar_providers, count_lines, count_words, count_chars}`
    /// (search_context: the lines Search shows around each match, 0 to
    /// `search::MAX_CONTEXT`; graph_lanes: the lanes History's graph draws
    /// before folding the rest, within `config::MIN_GRAPH_LANES`..=
    /// `MAX_GRAPH_LANES`; the count lists: `.gitignore`-style patterns picking
    /// the files whose diff headers count lines, words and characters)
    /// (provider names: github, gitlab, gravatar,
    /// libravatar); an empty terminal command
    /// means the platform's, an empty colour the theme's (else `#rrggbb`), an
    /// empty clone folder the last one used; code_size in pixels at 100%
    /// and interface_size in percent, within `size_limits`.
    #[func]
    fn settings(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            let c = rt.config();
            vdict! {
                "pull_mode" => c.pull_mode.as_str(),
                "auto_fetch_minutes" => i64::from(c.auto_fetch_minutes),
                "auto_fetch_on_metered" => c.auto_fetch_on_metered,
                "terminal_command" => &gstr(c.terminal_command.as_deref().unwrap_or_default()),
                "worktree_template" => &gstr(&c.worktree_template),
                "branch_prefix" => &gstr(&c.branch_prefix),
                "language" => c.language.as_str(),
                "accent" => &gstr(c.accent.as_deref().unwrap_or_default()),
                "added_color" => &gstr(c.added_color.as_deref().unwrap_or_default()),
                "removed_color" => &gstr(c.removed_color.as_deref().unwrap_or_default()),
                "code_size" => i64::from(c.code_size),
                "interface_size" => i64::from(c.interface_size),
                "clone_folder" => &c.clone_folder.as_deref().map_or_else(GString::new, path_str),
                "diff_minimap" => c.diff_minimap,
                "ignore_hint" => c.ignore_hint,
                "save_without_asking" => c.save_without_asking,
                "system_title_bar" => c.system_title_bar,
                "cherry_pick_record_origin" => c.cherry_pick_record_origin,
                "search_context" => i64::from(c.search_context),
                "graph_lanes" => i64::from(c.graph_lanes),
                "count_lines" => &pattern_list(&c.change_counts.lines),
                "count_words" => &pattern_list(&c.change_counts.words),
                "count_chars" => &pattern_list(&c.change_counts.chars),
                "avatars" => c.avatars,
                "avatar_providers" => &c
                    .avatar_providers
                    .iter()
                    .map(|p| GString::from(p.name()))
                    .collect::<PackedStringArray>(),
            }
        })
        .unwrap_or_default()
    }

    /// Validates and saves `settings` (keys as in `settings`; missing keys
    /// stay). Returns an error message, or an empty string.
    #[func]
    fn set_settings(&mut self, settings: VarDictionary) -> GString {
        let text = |key: &str| settings.get(key).map(|v| v.to_string());
        let pull_mode = match text("pull_mode") {
            None => None,
            Some(mode) => match PullMode::parse(&mode) {
                Some(mode) => Some(mode),
                None => return gstr("Pull mode must be ff-only, merge or rebase."),
            },
        };
        let minutes = match settings.get("auto_fetch_minutes") {
            None => None,
            Some(value) => match value
                .try_to::<i64>()
                .ok()
                .and_then(|m| u32::try_from(m).ok())
            {
                Some(minutes) => Some(minutes),
                None => return gstr("The auto-fetch interval must be a whole number of minutes."),
            },
        };
        let on_metered = match settings.get("auto_fetch_on_metered") {
            None => None,
            Some(value) => match value.try_to::<bool>() {
                Ok(on) => Some(on),
                Err(_) => return gstr("Auto-fetch on metered connections must be true or false."),
            },
        };
        let template = text("worktree_template");
        if template.as_deref().is_some_and(|t| t.trim().is_empty()) {
            return gstr("Enter a worktree folder template.");
        }
        let prefix = text("branch_prefix").map(|p| p.trim().to_owned());
        if let Some(error) = prefix.as_deref().and_then(branch_prefix_error) {
            return gstr(error);
        }
        let language = match text("language") {
            None => None,
            Some(value) => match LanguageChoice::parse(&value) {
                Some(language) => Some(language),
                None => return gstr("Language must be system, en or it."),
            },
        };
        // `None` leaves a colour, `Some(None)` clears it.
        let color = |key: &str| -> Result<Option<Option<String>>, ()> {
            match text(key) {
                None => Ok(None),
                Some(c) if c.trim().is_empty() => Ok(Some(None)),
                Some(c) => parse_accent(&c).map(|c| Some(Some(c))).ok_or(()),
            }
        };
        let Ok(accent) = color("accent") else {
            return gstr("The accent colour must look like #4c9cff.");
        };
        let Ok(added_color) = color("added_color") else {
            return gstr("The added colour must look like #4c9cff.");
        };
        let Ok(removed_color) = color("removed_color") else {
            return gstr("The removed colour must look like #4c9cff.");
        };
        let whole = |key: &str| -> Result<Option<u32>, ()> {
            match settings.get(key) {
                None => Ok(None),
                Some(value) => value
                    .try_to::<i64>()
                    .ok()
                    .and_then(|n| u32::try_from(n).ok())
                    .map(Some)
                    .ok_or(()),
            }
        };
        let code_size = match whole("code_size") {
            Ok(size) if size.is_none_or(|n| n == config::clamp_code_size(n)) => size,
            _ => {
                return gstr(&format!(
                    "Code size must be a whole number from {} to {}.",
                    config::MIN_CODE_SIZE,
                    config::MAX_CODE_SIZE
                ))
            }
        };
        let graph_lanes = match whole("graph_lanes") {
            Ok(lanes)
                if lanes.is_none_or(|n| {
                    (config::MIN_GRAPH_LANES..=config::MAX_GRAPH_LANES).contains(&n)
                }) =>
            {
                lanes
            }
            _ => {
                return gstr(&format!(
                    "Graph lanes must be a whole number from {} to {}.",
                    config::MIN_GRAPH_LANES,
                    config::MAX_GRAPH_LANES
                ))
            }
        };
        let interface_size = match whole("interface_size") {
            Ok(size) if size.is_none_or(|n| config::INTERFACE_SIZES.contains(&n)) => size,
            _ => return gstr("Interface size must be 90, 100, 110, 125 or 150."),
        };
        let minimap = match settings.get("diff_minimap") {
            None => None,
            Some(value) => match value.try_to::<bool>() {
                Ok(shown) => Some(shown),
                Err(_) => return gstr("Show minimap must be true or false."),
            },
        };
        let ignore_hint = match settings.get("ignore_hint") {
            None => None,
            Some(value) => match value.try_to::<bool>() {
                Ok(shown) => Some(shown),
                Err(_) => return gstr("Suggest folders to ignore must be true or false."),
            },
        };
        let save_without_asking = match settings.get("save_without_asking") {
            None => None,
            Some(value) => match value.try_to::<bool>() {
                Ok(on) => Some(on),
                Err(_) => return gstr("Save without asking must be true or false."),
            },
        };
        let system_title_bar = match settings.get("system_title_bar") {
            None => None,
            Some(value) => match value.try_to::<bool>() {
                Ok(on) => Some(on),
                Err(_) => return gstr("Use the system title bar must be true or false."),
            },
        };
        let record_origin = match settings.get("cherry_pick_record_origin") {
            None => None,
            Some(value) => match value.try_to::<bool>() {
                Ok(on) => Some(on),
                Err(_) => return gstr("Note the original commit must be true or false."),
            },
        };
        let search_context = match settings.get("search_context") {
            None => None,
            Some(value) => match value
                .try_to::<i64>()
                .ok()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n <= gitbello_core::search::MAX_CONTEXT)
            {
                Some(lines) => Some(lines),
                None => {
                    return gstr(&format!(
                        "Search context lines must be a whole number from 0 to {}.",
                        gitbello_core::search::MAX_CONTEXT
                    ))
                }
            },
        };
        let avatars = match settings.get("avatars") {
            None => None,
            Some(value) => match value.try_to::<bool>() {
                Ok(shown) => Some(shown),
                Err(_) => return gstr("Show profile pictures must be true or false."),
            },
        };
        let providers = match settings.get("avatar_providers") {
            None => None,
            Some(value) => match provider_names(&value) {
                Some(names) => Some(names),
                None => {
                    return gstr("Picture sources must be github, gitlab, gravatar or libravatar.")
                }
            },
        };
        let list = |key: &str| -> Result<Option<Vec<String>>, ()> {
            match settings.get(key) {
                None => Ok(None),
                Some(value) => string_list(&value)
                    .map(|items| {
                        Some(
                            items
                                .iter()
                                .map(|p| p.trim().to_owned())
                                .filter(|p| !p.is_empty())
                                .collect(),
                        )
                    })
                    .ok_or(()),
            }
        };
        let (Ok(count_lines), Ok(count_words), Ok(count_chars)) = (
            list("count_lines"),
            list("count_words"),
            list("count_chars"),
        ) else {
            return gstr("Count lists must be lists of patterns.");
        };
        runtime_cell::with(|rt| {
            if let Some(shown) = avatars {
                rt.set_avatars_enabled(shown);
            }
            if count_lines.is_some() || count_words.is_some() || count_chars.is_some() {
                let mut counts = rt.config().change_counts.clone();
                counts.lines = count_lines.unwrap_or(counts.lines);
                counts.words = count_words.unwrap_or(counts.words);
                counts.chars = count_chars.unwrap_or(counts.chars);
                if let Err(e) = rt.set_change_counts(counts) {
                    return gstr(&e.to_string());
                }
            }
            if let Some(providers) = providers {
                rt.set_avatar_providers(providers);
            }
            let config = rt.config_mut();
            if let Some(shown) = minimap {
                config.diff_minimap = shown;
            }
            if let Some(shown) = ignore_hint {
                config.ignore_hint = shown;
            }
            if let Some(on) = save_without_asking {
                config.save_without_asking = on;
            }
            if let Some(on) = system_title_bar {
                config.system_title_bar = on;
            }
            if let Some(on) = record_origin {
                config.cherry_pick_record_origin = on;
            }
            if let Some(lines) = search_context {
                config.search_context = lines;
            }
            if let Some(lanes) = graph_lanes {
                config.graph_lanes = lanes;
            }
            if let Some(mode) = pull_mode {
                config.pull_mode = mode;
            }
            if let Some(minutes) = minutes {
                config.auto_fetch_minutes = minutes;
            }
            if let Some(on) = on_metered {
                config.auto_fetch_on_metered = on;
            }
            if let Some(terminal) = text("terminal_command") {
                let terminal = terminal.trim();
                config.terminal_command = (!terminal.is_empty()).then(|| terminal.to_owned());
            }
            if let Some(template) = template {
                config.worktree_template = template.trim().to_owned();
            }
            if let Some(prefix) = prefix {
                config.branch_prefix = prefix;
            }
            if let Some(language) = language {
                config.language = language;
            }
            if let Some(accent) = accent {
                config.accent = accent;
            }
            if let Some(added) = added_color {
                config.added_color = added;
            }
            if let Some(removed) = removed_color {
                config.removed_color = removed;
            }
            if let Some(size) = code_size {
                config.code_size = size;
            }
            if let Some(size) = interface_size {
                config.interface_size = size;
            }
            if let Some(folder) = text("clone_folder") {
                let folder = folder.trim();
                config.clone_folder = (!folder.is_empty()).then(|| PathBuf::from(folder));
            }
            rt.save_config()
                .err()
                .map_or_else(GString::new, |e| gstr(&e.to_string()))
        })
        .unwrap_or_else(|| gstr(&self.start_error))
    }

    /// The code size's range and default and the interface sizes offered:
    /// `{code_min, code_max, code_default, interface_sizes, interface_default}`.
    #[func]
    fn size_limits(&self) -> VarDictionary {
        vdict! {
            "code_min" => i64::from(config::MIN_CODE_SIZE),
            "code_max" => i64::from(config::MAX_CODE_SIZE),
            "code_default" => i64::from(config::DEFAULT_CODE_SIZE),
            "interface_sizes" => &config::INTERFACE_SIZES
                .iter()
                .map(|n| i32::try_from(*n).unwrap_or(100))
                .collect::<PackedInt32Array>(),
            "interface_default" => i64::from(config::DEFAULT_INTERFACE_SIZE),
        }
    }

    /// User shortcut overrides: action id to shortcut text.
    #[func]
    fn keybindings(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            let mut out = VarDictionary::new();
            for (action, shortcut) in &rt.config().keybindings {
                out.set(&gstr(action), &gstr(shortcut));
            }
            out
        })
        .unwrap_or_default()
    }

    /// Sets (or with an empty `shortcut`, removes) an override and saves.
    #[func]
    fn set_keybinding(&mut self, action: GString, shortcut: GString) -> bool {
        runtime_cell::with(|rt| {
            let bindings = &mut rt.config_mut().keybindings;
            let (action, shortcut) = (action.to_string(), shortcut.to_string());
            if shortcut.is_empty() {
                bindings.remove(&action);
            } else {
                bindings.insert(action, shortcut);
            }
            rt.save_config().is_ok()
        })
        .unwrap_or(false)
    }

    /// Indices of `candidates` that fuzzy-match `query`, best first.
    #[func]
    fn fuzzy_rank(&self, query: GString, candidates: PackedStringArray) -> PackedInt32Array {
        let items: Vec<String> = candidates
            .as_slice()
            .iter()
            .map(GString::to_string)
            .collect();
        gitbello_core::fuzzy::rank(&query.to_string(), &items)
            .into_iter()
            .map(|i| i32::try_from(i).unwrap_or(i32::MAX))
            .collect()
    }

    /// Each candidate's fuzzy score for `query`, in their order: higher is
    /// better, `NO_MATCH` (the lowest 32-bit integer) when it does not match.
    #[func]
    fn fuzzy_scores(&self, query: GString, candidates: PackedStringArray) -> PackedInt32Array {
        let query = query.to_string();
        candidates
            .as_slice()
            .iter()
            .map(|c| gitbello_core::fuzzy::score(&query, &c.to_string()).unwrap_or(i32::MIN))
            .collect()
    }

    /// The command palette's recent picks, newest first, as entry keys
    /// (`action:<id>`, `file:<repo>:<path>`, …).
    #[func]
    fn palette_recent(&self) -> PackedStringArray {
        self.ui_state
            .app_list(palette::RECENT_KEY)
            .iter()
            .map(|k| gstr(k))
            .collect()
    }

    /// Puts `key` first among the palette's recent picks and saves them.
    /// Returns an error message, or an empty string.
    #[func]
    fn record_palette_pick(&mut self, key: GString) -> GString {
        let mut recent = self.ui_state.app_list(palette::RECENT_KEY);
        palette::push_recent(&mut recent, &key.to_string());
        self.ui_state
            .set_app_list(palette::RECENT_KEY, recent)
            .err()
            .map_or_else(GString::new, |e| gstr(&e.to_string()))
    }
}

/// A job id for GDScript; -1 when the runtime is not running.
fn job_id(job: Option<u64>) -> i64 {
    job.map_or(-1, |job| i64::try_from(job).unwrap_or(i64::MAX))
}

/// A strip's layout: `{order, pinned}`.
fn layout_dict(layout: &WorktreeLayout) -> VarDictionary {
    let order: PackedStringArray = layout.order.iter().map(|p| gstr(p)).collect();
    vdict! { "order" => &order, "pinned" => to_i64(layout.pinned) }
}

fn activity_dict(read: &RepoActivity) -> VarDictionary {
    let events: Array<VarDictionary> = read
        .events
        .iter()
        .map(|e| {
            vdict! {
                "time" => e.time,
                "day" => i64::from(e.day),
                "kind" => &gstr(e.kind.as_str()),
                "branch" => &gstr(e.branch.as_deref().unwrap_or_default()),
                "oid" => &gstr(&e.oid),
                "text" => &gstr(&e.text),
            }
        })
        .collect();
    let left: Array<VarDictionary> = read
        .left
        .iter()
        .map(|l| {
            vdict! {
                "kind" => &gstr(l.kind.as_str()),
                "branch" => &gstr(l.branch.as_deref().unwrap_or_default()),
                "worktree" => &l.worktree.as_deref().map(path_str).unwrap_or_default(),
                "count" => i64::from(l.count),
                "since" => l.since.unwrap_or(-1),
                "oid" => &gstr(l.oid.as_deref().unwrap_or_default()),
                "name" => &gstr(&l.name),
            }
        })
        .collect();
    vdict! {
        "week_start" => read.week_start,
        "events_read" => read.events_read,
        "left_read" => read.left_read,
        "missing" => read.missing,
        "error" => &read.error.as_ref().map(convert::error_dict).unwrap_or_default(),
        "connect" => &crate::ssh_hosts::connect_error_dict(read.connect_error.as_ref()),
        "email" => &gstr(read.email.as_deref().unwrap_or_default()),
        "events" => &events,
        "left" => &left,
    }
}

/// Paths sent as a `PackedStringArray`.
fn path_list(paths: &PackedStringArray) -> Vec<PathBuf> {
    paths
        .as_slice()
        .iter()
        .map(|p| PathBuf::from(p.to_string()))
        .collect()
}

fn summary_dict(summary: &RepoSummary) -> VarDictionary {
    vdict! {
        "missing" => summary.missing,
        "error" => &summary.error.as_ref().map(convert::error_dict).unwrap_or_default(),
        "branch" => &gstr(summary.branch.as_deref().unwrap_or_default()),
        "detached" => summary.detached,
        "changes" => to_i64(summary.changes),
        "conflicts" => summary.conflicts,
        "upstream" => summary.upstream,
        "ahead" => i64::from(summary.ahead),
        "behind" => i64::from(summary.behind),
        "connect" => &crate::ssh_hosts::connect_error_dict(summary.connect_error.as_ref()),
    }
}

/// A list of strings sent as a `PackedStringArray` or an `Array` of strings.
fn string_list(value: &Variant) -> Option<Vec<String>> {
    match value.try_to::<PackedStringArray>() {
        Ok(items) => Some(items.as_slice().iter().map(GString::to_string).collect()),
        Err(_) => value
            .try_to::<VarArray>()
            .ok()?
            .iter_shared()
            .map(|v| v.try_to::<GString>().map(|s| s.to_string()).ok())
            .collect(),
    }
}

/// The providers a list of names (`PackedStringArray` or `Array`) names, or
/// `None` when one is not a provider.
fn provider_names(value: &Variant) -> Option<Providers> {
    let names = string_list(value)?;
    if names.iter().any(|n| Provider::parse(n).is_none()) {
        return None;
    }
    Some(Providers::from_names(names.iter().map(String::as_str)))
}

/// A count list (Settings → Diff) as Godot strings.
fn pattern_list(patterns: &[String]) -> PackedStringArray {
    patterns.iter().map(|p| gstr(p)).collect()
}

impl AppCore {
    /// Sets each of `repo`'s UI state lists that changed (an empty one is
    /// removed); an error message, or an empty string.
    fn save_lists(&mut self, repo: &Path, lists: &[(&str, Vec<String>)]) -> GString {
        for (name, items) in lists {
            if self.ui_state.list(repo, name) == *items {
                continue;
            }
            let result = if items.is_empty() {
                self.ui_state.remove_list(repo, name)
            } else {
                self.ui_state.set_list(repo, name, items.clone())
            };
            if let Err(error) = result {
                return gstr(&error.to_string());
            }
        }
        GString::new()
    }
}

/// `text` as a one-entry list, none when it is empty.
fn one(text: GString) -> Vec<String> {
    let text = text.to_string();
    if text.is_empty() {
        Vec::new()
    } else {
        vec![text]
    }
}

/// The strings of `array`.
fn strings(array: &PackedStringArray) -> Vec<String> {
    array.as_slice().iter().map(ToString::to_string).collect()
}
