//! User configuration (ARCHITECTURE §3.8), stored as TOML in [`crate::paths::config_file`].
//!
//! Only the fields in use are modelled; keys this version does not know are
//! kept and written back unchanged, so older and newer versions can share a file.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;
use toml::{Table, Value};

use crate::avatars::Providers;
use crate::blame::BlameFollow;
use crate::diff::counts::{self, CountRules};
use crate::diff::viewer::{DiffMode, Viewer};
use crate::folded::FoldGroup;
use crate::ops::PullMode;

/// The three lists of patterns that pick a diff header's counts (see
/// [`counts`]): Settings → Diff edits them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeCounts {
    pub lines: Vec<String>,
    pub words: Vec<String>,
    pub chars: Vec<String>,
}

impl Default for ChangeCounts {
    fn default() -> Self {
        let list = |patterns: &[&str]| patterns.iter().map(|p| (*p).to_owned()).collect();
        Self {
            lines: list(counts::DEFAULT_LINES),
            words: list(counts::DEFAULT_WORDS),
            chars: list(counts::DEFAULT_CHARS),
        }
    }
}

impl ChangeCounts {
    /// The lists, compiled.
    pub fn rules(&self) -> CountRules {
        CountRules::new(&self.lines, &self.words, &self.chars)
    }
}

/// ARCHITECTURE D15: worktrees go in the repository's locally ignored `.worktrees` folder.
pub const DEFAULT_WORKTREE_TEMPLATE: &str = ".worktrees/{branch_slug}";
const LEGACY_DEFAULT_WORKTREE_TEMPLATE: &str = "{repo_parent}/{repo_name}.worktrees/{branch_slug}";
pub const DEFAULT_AUTO_FETCH_MINUTES: u32 = 10;

/// Size of the code in diffs, in pixels at 100% interface size: the
/// default and the range Settings and Ctrl+wheel step through.
pub const DEFAULT_CODE_SIZE: u32 = 13;
pub const MIN_CODE_SIZE: u32 = 9;
pub const MAX_CODE_SIZE: u32 = 24;

/// How many lanes History's graph draws before folding the rest into one
/// overflow lane: the default and the range Settings offers.
pub const DEFAULT_GRAPH_LANES: u32 = 12;
pub const MIN_GRAPH_LANES: u32 = 2;
pub const MAX_GRAPH_LANES: u32 = 64;

/// The interface sizes offered, in percent of the automatic (DPI) scale.
pub const INTERFACE_SIZES: [u32; 5] = [90, 100, 110, 125, 150];
pub const DEFAULT_INTERFACE_SIZE: u32 = 100;

/// `size` within [`MIN_CODE_SIZE`]..=[`MAX_CODE_SIZE`].
pub fn clamp_code_size(size: u32) -> u32 {
    size.clamp(MIN_CODE_SIZE, MAX_CODE_SIZE)
}

/// The offered interface size nearest `percent` (the smaller on a tie).
pub fn snap_interface_size(percent: u32) -> u32 {
    INTERFACE_SIZES
        .iter()
        .copied()
        .min_by_key(|size| size.abs_diff(percent))
        .unwrap_or(DEFAULT_INTERFACE_SIZE)
}

/// The views of a repository tab's switch (UX.md View switch), in their
/// default order.
pub const VIEWS: [&str; 7] = [
    "changes",
    "history",
    "files",
    "shelves",
    "compare",
    "file_history",
    "search",
];
/// The views pinned until the user changes them.
pub const DEFAULT_PINNED_VIEWS: [&str; 2] = ["changes", "history"];

/// The order of the view switch's views and which of them are pinned
/// (always shown); the others show only while open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewLayout {
    /// Every id of [`VIEWS`] once.
    pub order: Vec<String>,
    /// Ids of `order`, in its order; never empty.
    pub pinned: Vec<String>,
}

impl Default for ViewLayout {
    fn default() -> Self {
        Self::new(Vec::<String>::new(), Vec::<String>::new())
    }
}

impl ViewLayout {
    /// A layout from saved lists: unknown and repeated ids are left out (a
    /// newer version's), missing views go at the end in their default
    /// order, and no pinned view pins the defaults.
    pub fn new<S: AsRef<str>>(
        order: impl IntoIterator<Item = S>,
        pinned: impl IntoIterator<Item = S>,
    ) -> Self {
        let mut ids: Vec<String> = Vec::new();
        for id in order
            .into_iter()
            .map(|id| id.as_ref().to_owned())
            .chain(VIEWS.iter().map(|id| (*id).to_owned()))
        {
            if VIEWS.contains(&id.as_str()) && !ids.contains(&id) {
                ids.push(id);
            }
        }
        let wanted: Vec<String> = pinned
            .into_iter()
            .map(|id| id.as_ref().to_owned())
            .collect();
        let mut pins: Vec<String> = ids
            .iter()
            .filter(|id| wanted.contains(id))
            .cloned()
            .collect();
        if pins.is_empty() {
            pins = ids
                .iter()
                .filter(|id| DEFAULT_PINNED_VIEWS.contains(&id.as_str()))
                .cloned()
                .collect();
        }
        Self {
            order: ids,
            pinned: pins,
        }
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned.iter().any(|p| p == id)
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid TOML: {0}")]
    Syntax(String),
    #[error("`{key}` must be {expected}")]
    Invalid {
        key: &'static str,
        expected: &'static str,
    },
}

/// A tab restored on launch (UX.md Repo tabs): a repository, or one of the
/// app's own pages by kind (`home`, `activity`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTab {
    Repo(PathBuf),
    Page(String),
}

impl OpenTab {
    /// Written before a page's kind in `open_tabs`; never the start of an
    /// absolute path, and a version without pages skips it as a missing folder.
    const PAGE_PREFIX: &'static str = "page:";

    fn parse(text: String) -> Self {
        match text.strip_prefix(Self::PAGE_PREFIX) {
            Some(kind) if !kind.is_empty() => Self::Page(kind.to_owned()),
            _ => Self::Repo(PathBuf::from(text)),
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Repo(path) => path_value(path),
            Self::Page(kind) => Value::String(format!("{}{kind}", Self::PAGE_PREFIX)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Overrides the git executable found on `PATH`.
    pub git_path: Option<PathBuf>,
    /// Repositories opened before, most recent first: no longer written, only
    /// imported once into the repository library (`crate::library`).
    pub known_repos: Vec<PathBuf>,
    /// Tabs to restore on launch, in order.
    pub open_tabs: Vec<OpenTab>,
    pub active_tab: Option<usize>,
    pub worktree_template: String,
    /// Put in front of new branch names (`caleb/`); may be empty.
    pub branch_prefix: String,
    /// 0 disables auto-fetch.
    pub auto_fetch_minutes: u32,
    /// Auto-fetch on a metered connection too (it waits otherwise).
    pub auto_fetch_on_metered: bool,
    /// How `pull` integrates the upstream.
    pub pull_mode: PullMode,
    /// Command for "Open terminal here" (`{path}` as above); `None` uses the
    /// platform's terminal.
    pub terminal_command: Option<String>,
    /// Where Clone puts repositories (Settings); `None` uses
    /// `last_clone_folder`, then the documents folder.
    pub clone_folder: Option<PathBuf>,
    /// The parent folder of the last clone.
    pub last_clone_folder: Option<PathBuf>,
    /// The folder last scanned for repositories (`ssh://…` on a host).
    pub last_scan_folder: Option<PathBuf>,
    pub theme: ThemeChoice,
    /// UI language; `System` follows the OS locale.
    pub language: LanguageChoice,
    /// Accent colour as `#rrggbb` (see [`parse_accent`]); `None` uses the
    /// app's default.
    pub accent: Option<String>,
    /// Colours of added and removed lines as `#rrggbb` (see
    /// [`parse_accent`]), the same in both themes; `None` uses each theme's.
    pub added_color: Option<String>,
    pub removed_color: Option<String>,
    /// Size of the code in diffs and the Markdown preview's code, in pixels
    /// at 100% interface size (see [`clamp_code_size`]).
    pub code_size: u32,
    /// The whole interface's size in percent of the automatic (DPI) scale,
    /// one of [`INTERFACE_SIZES`].
    pub interface_size: u32,
    /// How text diffs show (`unified` or `split`); `diff_side_by_side = true`
    /// from older versions reads as `split`.
    pub diff_text_mode: DiffMode,
    /// How image diffs show (`split`, `onion`, `swipe` or `difference`).
    pub diff_image_mode: DiffMode,
    /// How Markdown diffs show (`unified`, `split` or `preview`).
    pub diff_markdown_mode: DiffMode,
    /// Show the minimap beside diffs (else only its strip of change marks).
    pub diff_minimap: bool,
    /// History rows on one line (no author line).
    pub history_compact: bool,
    /// History's commit diff shows every file in one scroll (All files
    /// mode) instead of the selected file.
    pub history_all_files: bool,
    /// Compare's diff shows every file in one scroll (All files mode).
    pub compare_all_files: bool,
    /// A shelf's preview shows every file in one scroll (All files mode).
    pub shelf_all_files: bool,
    /// Changes' diff shows every changed file in one scroll (All files
    /// mode).
    pub changes_all_files: bool,
    /// Draw the commit graph beside History's rows.
    pub history_graph: bool,
    /// Lanes History's graph draws; lanes past them share one overflow
    /// lane (within [`MIN_GRAPH_LANES`]..=[`MAX_GRAPH_LANES`]).
    pub graph_lanes: u32,
    /// History's search shows only the matching commits (else highlights
    /// them among the rest).
    pub history_only_matches: bool,
    /// Blame skips changes that only touched whitespace (`git blame -w`).
    pub blame_ignore_whitespace: bool,
    /// How far blame follows moved lines: within the file (`git blame
    /// -M`) or also from other files (`-C`). Saved as `blame_follow`;
    /// the old `blame_detect_moves = true` reads as within the file.
    pub blame_follow: BlameFollow,
    /// Read-only diffs (History, Compare, shelves) leave out
    /// changes that only touch whitespace (`git diff -w`).
    pub diff_ignore_whitespace: bool,
    /// Search in repo's options (docs/SEARCH.md), kept across restarts:
    /// Match case, Regex, Whole word, Include ignored, File names (on by
    /// default), and how many context lines show around each match. The old `search_untracked`
    /// (untracked files are always searched now) is read and dropped.
    pub search_match_case: bool,
    pub search_regex: bool,
    pub search_whole_word: bool,
    pub search_ignored: bool,
    pub search_names: bool,
    pub search_context: u32,
    /// Offer to ignore a folder such as `node_modules/` that fills Changes.
    pub ignore_hint: bool,
    /// Save a file's unsaved edits before an action on it (ticking lines,
    /// Commit, Stage, Shelve, Discard) without asking first.
    pub save_without_asking: bool,
    /// Keep the operating system's title bar, with the menus in a row of
    /// their own under it, instead of gitbello's title row (Windows).
    pub system_title_bar: bool,
    /// Cherry-picks made here add git's "(cherry picked from commit …)"
    /// line to each message (`-x`).
    pub cherry_pick_record_origin: bool,
    /// Look up profile pictures; off draws initials only.
    pub avatars: bool,
    /// The providers profile pictures are asked of.
    pub avatar_providers: Providers,
    /// Action id to shortcut text (`"Ctrl+Shift+P"`); overrides the defaults.
    pub keybindings: BTreeMap<String, String>,
    /// Folded files groups for every repository (docs/FOLDED_FILES.md).
    pub folded_files: Vec<FoldGroup>,
    /// The `.gitignore`-style patterns whose files' diff headers count
    /// lines, words and characters (`count_lines`, `count_words`,
    /// `count_chars`; see `diff::counts`).
    pub change_counts: ChangeCounts,
    /// The Files view's tree lists ignored files too.
    pub files_show_ignored: bool,
    /// Which file lists show as a folder tree (`changes_tree`,
    /// `commit_tree`, `compare_tree`, `shelf_tree`; off: a flat list).
    pub file_tree: crate::file_tree::TreeModes,
    /// The view switch's order and pinned views.
    pub views: ViewLayout,
    /// Commit profiles (`[[profiles]]`, see [`crate::profiles`]).
    pub profiles: Vec<crate::profiles::Profile>,
    /// Keys this version does not model, kept as read.
    extra: Table,
}

/// Theme override; `System` follows the OS dark/light setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LanguageChoice {
    #[default]
    System,
    English,
    Italian,
}

impl LanguageChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::English => "en",
            Self::Italian => "it",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "system" => Some(Self::System),
            "en" => Some(Self::English),
            "it" => Some(Self::Italian),
            _ => None,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            git_path: None,
            known_repos: Vec::new(),
            open_tabs: Vec::new(),
            active_tab: None,
            worktree_template: DEFAULT_WORKTREE_TEMPLATE.to_owned(),
            branch_prefix: String::new(),
            auto_fetch_minutes: DEFAULT_AUTO_FETCH_MINUTES,
            auto_fetch_on_metered: false,
            pull_mode: PullMode::FastForwardOnly,
            terminal_command: None,
            clone_folder: None,
            last_clone_folder: None,
            last_scan_folder: None,
            theme: ThemeChoice::System,
            language: LanguageChoice::System,
            accent: None,
            added_color: None,
            removed_color: None,
            code_size: DEFAULT_CODE_SIZE,
            interface_size: DEFAULT_INTERFACE_SIZE,
            diff_text_mode: Viewer::Text.default_mode(),
            diff_image_mode: Viewer::Image.default_mode(),
            diff_markdown_mode: Viewer::Markdown.default_mode(),
            diff_minimap: true,
            history_compact: false,
            history_all_files: false,
            compare_all_files: false,
            shelf_all_files: false,
            changes_all_files: false,
            history_graph: true,
            graph_lanes: DEFAULT_GRAPH_LANES,
            history_only_matches: false,
            blame_ignore_whitespace: false,
            blame_follow: BlameFollow::Off,
            diff_ignore_whitespace: false,
            search_match_case: false,
            search_regex: false,
            search_whole_word: false,
            search_ignored: false,
            search_names: true,
            search_context: 0,
            ignore_hint: true,
            save_without_asking: false,
            system_title_bar: false,
            cherry_pick_record_origin: false,
            avatars: true,
            avatar_providers: Providers::ALL,
            keybindings: BTreeMap::new(),
            folded_files: Vec::new(),
            change_counts: ChangeCounts::default(),
            profiles: Vec::new(),
            files_show_ignored: true,
            file_tree: crate::file_tree::TreeModes::default(),
            views: ViewLayout::default(),
            extra: Table::new(),
        }
    }
}

/// `#rrggbb` (lower case) from `#rrggbb`, `rrggbb`, `#rgb` or `rgb` in any
/// case, or `None` when `text` is not such a colour.
pub fn parse_accent(text: &str) -> Option<String> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let full: String = match hex.len() {
        6 => hex.to_ascii_lowercase(),
        3 => hex
            .chars()
            .flat_map(|c| [c, c])
            .collect::<String>()
            .to_ascii_lowercase(),
        _ => return None,
    };
    Some(format!("#{full}"))
}

/// Action ids renamed since a version that saved shortcuts for them.
const RENAMED_ACTIONS: &[(&str, &str)] = &[
    ("diff.toggle_side_by_side", "diff.cycle_mode"),
    ("changes.open_file", "diff.open_file"),
    ("image.zoom_in", "view.zoom_in"),
    ("image.zoom_out", "view.zoom_out"),
    ("image.zoom_actual", "view.zoom_reset"),
    // Blame opened File history, as File history does.
    ("file_history.blame", "file_history.open"),
    ("search.blame_line", "file_history.open"),
];

/// Moves shortcuts saved for renamed actions to their new ids (an existing
/// shortcut of the new id wins).
fn migrate_keybindings(mut bindings: BTreeMap<String, String>) -> BTreeMap<String, String> {
    for (old, new) in RENAMED_ACTIONS {
        if let Some(shortcut) = bindings.remove(*old) {
            bindings.entry((*new).to_owned()).or_insert(shortcut);
        }
    }
    bindings
}

/// An optional mode of `viewer` at `key` (see [`Viewer::all_modes`]).
fn take_mode(
    table: &mut Table,
    key: &'static str,
    viewer: Viewer,
) -> Result<Option<DiffMode>, ConfigError> {
    let expected = match viewer {
        Viewer::Image => "\"split\", \"onion\", \"swipe\" or \"difference\"",
        Viewer::Markdown => "\"unified\", \"split\" or \"preview\"",
        Viewer::Text | Viewer::None => "\"unified\" or \"split\"",
    };
    match take_string(table, key)? {
        None => Ok(None),
        Some(text) => DiffMode::parse(&text)
            .filter(|mode| viewer.all_modes().contains(mode))
            .map(Some)
            .ok_or(ConfigError::Invalid { key, expected }),
    }
}

/// `blame_follow`, else the older `blame_detect_moves` switch.
fn take_follow(table: &mut Table) -> Result<BlameFollow, ConfigError> {
    let moves = take_bool(table, "blame_detect_moves")?.unwrap_or(false);
    match take_string(table, "blame_follow")? {
        Some(text) => BlameFollow::from_id(&text).ok_or(ConfigError::Invalid {
            key: "blame_follow",
            expected: "\"off\", \"file\" or \"files\"",
        }),
        None if moves => Ok(BlameFollow::InFile),
        None => Ok(BlameFollow::Off),
    }
}

/// An optional `#rrggbb` colour at `key` (see [`parse_accent`]).
fn take_color(table: &mut Table, key: &'static str) -> Result<Option<String>, ConfigError> {
    match take_string(table, key)? {
        None => Ok(None),
        Some(text) => parse_accent(&text).map(Some).ok_or(ConfigError::Invalid {
            key,
            expected: "a colour like \"#4c9cff\"",
        }),
    }
}

const KEYS: &[&str] = &[
    "git_path",
    "known_repos",
    "open_tabs",
    "active_tab",
    "worktree_template",
    "branch_prefix",
    "auto_fetch_minutes",
    "auto_fetch_on_metered",
    "pull_mode",
    // Open in editor's command (no longer offered): read and dropped.
    "editor_command",
    "terminal_command",
    "clone_folder",
    "last_clone_folder",
    "last_scan_folder",
    "theme",
    "language",
    "accent",
    "added_color",
    "removed_color",
    "code_size",
    "interface_size",
    "diff_side_by_side",
    "diff_text_mode",
    "diff_image_mode",
    "diff_markdown_mode",
    "diff_minimap",
    "history_compact",
    "history_all_files",
    "compare_all_files",
    "shelf_all_files",
    "changes_all_files",
    "history_graph",
    "graph_lanes",
    "history_only_matches",
    "blame_ignore_whitespace",
    "blame_follow",
    // Detect moved lines, now `blame_follow`: read and dropped.
    "blame_detect_moves",
    "diff_ignore_whitespace",
    "search_match_case",
    "search_regex",
    "search_whole_word",
    // Include untracked, now always on: read and dropped.
    "search_untracked",
    "search_ignored",
    "search_names",
    "search_context",
    "ignore_hint",
    "save_without_asking",
    "system_title_bar",
    "cherry_pick_record_origin",
    "avatars",
    "avatar_providers",
    "keybindings",
    "folded_files",
    "count_lines",
    "count_words",
    "count_chars",
    "profiles",
    "files_show_ignored",
    "changes_tree",
    "commit_tree",
    "compare_tree",
    "shelf_tree",
    "view_order",
    "pinned_views",
];

impl Config {
    /// Loads `path`; a missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// Writes atomically: a temporary file next to `path`, then a rename.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let write_err = |source| ConfigError::Write {
            path: path.to_path_buf(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(write_err)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, self.to_toml()).map_err(write_err)?;
        fs::rename(&tmp, path).map_err(write_err)
    }

    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut table: Table = text
            .parse()
            .map_err(|err: toml::de::Error| ConfigError::Syntax(err.to_string()))?;
        let defaults = Self::default();
        let config = Self {
            git_path: take_string(&mut table, "git_path")?.map(PathBuf::from),
            known_repos: take_paths(&mut table, "known_repos")?,
            open_tabs: take_paths(&mut table, "open_tabs")?
                .into_iter()
                .map(|p| OpenTab::parse(p.to_string_lossy().into_owned()))
                .collect(),
            active_tab: take_index(&mut table, "active_tab")?,
            worktree_template: match take_string(&mut table, "worktree_template")? {
                None => defaults.worktree_template,
                Some(template) if template == LEGACY_DEFAULT_WORKTREE_TEMPLATE => {
                    DEFAULT_WORKTREE_TEMPLATE.to_owned()
                }
                Some(template) => template,
            },
            branch_prefix: take_string(&mut table, "branch_prefix")?.unwrap_or_default(),
            auto_fetch_minutes: take_u32(&mut table, "auto_fetch_minutes")?
                .unwrap_or(defaults.auto_fetch_minutes),
            auto_fetch_on_metered: take_bool(&mut table, "auto_fetch_on_metered")?.unwrap_or(false),
            pull_mode: match take_string(&mut table, "pull_mode")? {
                None => defaults.pull_mode,
                Some(text) => PullMode::parse(&text).ok_or(ConfigError::Invalid {
                    key: "pull_mode",
                    expected: "\"ff-only\", \"merge\" or \"rebase\"",
                })?,
            },
            terminal_command: take_string(&mut table, "terminal_command")?
                .filter(|c| !c.trim().is_empty()),
            clone_folder: take_string(&mut table, "clone_folder")?
                .filter(|c| !c.trim().is_empty())
                .map(PathBuf::from),
            last_clone_folder: take_string(&mut table, "last_clone_folder")?
                .filter(|c| !c.trim().is_empty())
                .map(PathBuf::from),
            last_scan_folder: take_string(&mut table, "last_scan_folder")?
                .filter(|c| !c.trim().is_empty())
                .map(PathBuf::from),
            theme: match take_string(&mut table, "theme")? {
                None => ThemeChoice::System,
                Some(text) => ThemeChoice::parse(&text).ok_or(ConfigError::Invalid {
                    key: "theme",
                    expected: "\"system\", \"light\" or \"dark\"",
                })?,
            },
            language: match take_string(&mut table, "language")? {
                None => LanguageChoice::System,
                Some(text) => LanguageChoice::parse(&text).ok_or(ConfigError::Invalid {
                    key: "language",
                    expected: "\"system\", \"en\" or \"it\"",
                })?,
            },
            accent: take_color(&mut table, "accent")?,
            added_color: take_color(&mut table, "added_color")?,
            removed_color: take_color(&mut table, "removed_color")?,
            code_size: clamp_code_size(
                take_u32(&mut table, "code_size")?.unwrap_or(DEFAULT_CODE_SIZE),
            ),
            interface_size: snap_interface_size(
                take_u32(&mut table, "interface_size")?.unwrap_or(DEFAULT_INTERFACE_SIZE),
            ),
            diff_text_mode: match take_mode(&mut table, "diff_text_mode", Viewer::Text)? {
                Some(mode) => mode,
                None if take_bool(&mut table, "diff_side_by_side")? == Some(true) => {
                    DiffMode::Split
                }
                None => Viewer::Text.default_mode(),
            },
            diff_image_mode: take_mode(&mut table, "diff_image_mode", Viewer::Image)?
                .unwrap_or(Viewer::Image.default_mode()),
            diff_markdown_mode: take_mode(&mut table, "diff_markdown_mode", Viewer::Markdown)?
                .unwrap_or(Viewer::Markdown.default_mode()),
            diff_minimap: take_bool(&mut table, "diff_minimap")?.unwrap_or(true),
            history_compact: take_bool(&mut table, "history_compact")?.unwrap_or(false),
            history_all_files: take_bool(&mut table, "history_all_files")?.unwrap_or(false),
            compare_all_files: take_bool(&mut table, "compare_all_files")?.unwrap_or(false),
            shelf_all_files: take_bool(&mut table, "shelf_all_files")?.unwrap_or(false),
            changes_all_files: take_bool(&mut table, "changes_all_files")?.unwrap_or(false),
            history_graph: take_bool(&mut table, "history_graph")?.unwrap_or(true),
            graph_lanes: take_u32(&mut table, "graph_lanes")?
                .unwrap_or(DEFAULT_GRAPH_LANES)
                .clamp(MIN_GRAPH_LANES, MAX_GRAPH_LANES),
            history_only_matches: take_bool(&mut table, "history_only_matches")?.unwrap_or(false),
            blame_ignore_whitespace: take_bool(&mut table, "blame_ignore_whitespace")?
                .unwrap_or(false),
            blame_follow: take_follow(&mut table)?,
            diff_ignore_whitespace: take_bool(&mut table, "diff_ignore_whitespace")?
                .unwrap_or(false),
            search_match_case: take_bool(&mut table, "search_match_case")?.unwrap_or(false),
            search_regex: take_bool(&mut table, "search_regex")?.unwrap_or(false),
            search_whole_word: take_bool(&mut table, "search_whole_word")?.unwrap_or(false),
            search_ignored: take_bool(&mut table, "search_ignored")?.unwrap_or(false),
            search_names: take_bool(&mut table, "search_names")?.unwrap_or(true),
            search_context: take_u32(&mut table, "search_context")?
                .unwrap_or(0)
                .min(crate::search::MAX_CONTEXT),
            ignore_hint: take_bool(&mut table, "ignore_hint")?.unwrap_or(true),
            save_without_asking: take_bool(&mut table, "save_without_asking")?.unwrap_or(false),
            system_title_bar: take_bool(&mut table, "system_title_bar")?.unwrap_or(false),
            cherry_pick_record_origin: take_bool(&mut table, "cherry_pick_record_origin")?
                .unwrap_or(false),
            avatars: take_bool(&mut table, "avatars")?.unwrap_or(true),
            avatar_providers: take_providers(&mut table, "avatar_providers")?,
            keybindings: migrate_keybindings(take_string_map(&mut table, "keybindings")?),
            folded_files: crate::folded::parse_groups(table.remove("folded_files")),
            change_counts: ChangeCounts {
                lines: take_list_or(&mut table, "count_lines", counts::DEFAULT_LINES)?,
                words: take_list_or(&mut table, "count_words", counts::DEFAULT_WORDS)?,
                chars: take_list_or(&mut table, "count_chars", counts::DEFAULT_CHARS)?,
            },
            profiles: crate::profiles::parse_profiles(table.remove("profiles")),
            files_show_ignored: take_bool(&mut table, "files_show_ignored")?.unwrap_or(true),
            file_tree: crate::file_tree::TreeModes {
                changes: take_bool(&mut table, "changes_tree")?.unwrap_or(false),
                commit: take_bool(&mut table, "commit_tree")?.unwrap_or(false),
                compare: take_bool(&mut table, "compare_tree")?.unwrap_or(false),
                shelf: take_bool(&mut table, "shelf_tree")?.unwrap_or(false),
            },
            views: ViewLayout::new(
                take_strings(&mut table, "view_order")?,
                take_strings(&mut table, "pinned_views")?,
            ),
            extra: table,
        };
        Ok(config)
    }

    pub fn to_toml(&self) -> String {
        let mut table = Table::new();
        if let Some(git) = &self.git_path {
            table.insert("git_path".into(), path_value(git));
        }
        table.insert(
            "worktree_template".into(),
            Value::String(self.worktree_template.clone()),
        );
        if !self.branch_prefix.is_empty() {
            table.insert(
                "branch_prefix".into(),
                Value::String(self.branch_prefix.clone()),
            );
        }
        table.insert(
            "auto_fetch_minutes".into(),
            Value::Integer(i64::from(self.auto_fetch_minutes)),
        );
        if self.auto_fetch_on_metered {
            table.insert("auto_fetch_on_metered".into(), Value::Boolean(true));
        }
        table.insert(
            "pull_mode".into(),
            Value::String(self.pull_mode.as_str().into()),
        );
        if let Some(terminal) = &self.terminal_command {
            table.insert("terminal_command".into(), Value::String(terminal.clone()));
        }
        for (key, folder) in [
            ("clone_folder", &self.clone_folder),
            ("last_clone_folder", &self.last_clone_folder),
            ("last_scan_folder", &self.last_scan_folder),
        ] {
            if let Some(folder) = folder {
                table.insert(key.into(), path_value(folder));
            }
        }
        table.insert("known_repos".into(), paths_value(&self.known_repos));
        table.insert(
            "open_tabs".into(),
            Value::Array(self.open_tabs.iter().map(OpenTab::to_value).collect()),
        );
        if let Some(active) = self.active_tab {
            table.insert(
                "active_tab".into(),
                Value::Integer(i64::try_from(active).unwrap_or(i64::MAX)),
            );
        }
        table.insert("theme".into(), Value::String(self.theme.as_str().into()));
        table.insert(
            "language".into(),
            Value::String(self.language.as_str().into()),
        );
        for (key, color) in [
            ("accent", &self.accent),
            ("added_color", &self.added_color),
            ("removed_color", &self.removed_color),
        ] {
            if let Some(color) = color {
                table.insert(key.into(), Value::String(color.clone()));
            }
        }
        for (key, size) in [
            ("code_size", self.code_size),
            ("interface_size", self.interface_size),
            ("graph_lanes", self.graph_lanes),
        ] {
            table.insert(key.into(), Value::Integer(i64::from(size)));
        }
        for (key, mode) in [
            ("diff_text_mode", self.diff_text_mode),
            ("diff_image_mode", self.diff_image_mode),
            ("diff_markdown_mode", self.diff_markdown_mode),
        ] {
            table.insert(key.into(), Value::String(mode.id().into()));
        }
        table.insert("diff_minimap".into(), Value::Boolean(self.diff_minimap));
        table.insert(
            "history_compact".into(),
            Value::Boolean(self.history_compact),
        );
        table.insert(
            "history_all_files".into(),
            Value::Boolean(self.history_all_files),
        );
        table.insert(
            "compare_all_files".into(),
            Value::Boolean(self.compare_all_files),
        );
        table.insert(
            "shelf_all_files".into(),
            Value::Boolean(self.shelf_all_files),
        );
        table.insert(
            "changes_all_files".into(),
            Value::Boolean(self.changes_all_files),
        );
        table.insert("history_graph".into(), Value::Boolean(self.history_graph));
        table.insert(
            "history_only_matches".into(),
            Value::Boolean(self.history_only_matches),
        );
        table.insert(
            "blame_ignore_whitespace".into(),
            Value::Boolean(self.blame_ignore_whitespace),
        );
        table.insert(
            "blame_follow".into(),
            Value::String(self.blame_follow.id().into()),
        );
        table.insert(
            "diff_ignore_whitespace".into(),
            Value::Boolean(self.diff_ignore_whitespace),
        );
        for (key, on) in [
            ("search_match_case", self.search_match_case),
            ("search_regex", self.search_regex),
            ("search_whole_word", self.search_whole_word),
            ("search_ignored", self.search_ignored),
            ("search_names", self.search_names),
        ] {
            table.insert(key.into(), Value::Boolean(on));
        }
        table.insert(
            "search_context".into(),
            Value::Integer(i64::from(self.search_context)),
        );
        table.insert("ignore_hint".into(), Value::Boolean(self.ignore_hint));
        table.insert(
            "save_without_asking".into(),
            Value::Boolean(self.save_without_asking),
        );
        table.insert(
            "system_title_bar".into(),
            Value::Boolean(self.system_title_bar),
        );
        table.insert(
            "cherry_pick_record_origin".into(),
            Value::Boolean(self.cherry_pick_record_origin),
        );
        table.insert("avatars".into(), Value::Boolean(self.avatars));
        table.insert(
            "avatar_providers".into(),
            Value::Array(
                self.avatar_providers
                    .iter()
                    .map(|p| Value::String(p.name().into()))
                    .collect(),
            ),
        );
        if !self.keybindings.is_empty() {
            let bindings: Table = self
                .keybindings
                .iter()
                .map(|(action, shortcut)| (action.clone(), Value::String(shortcut.clone())))
                .collect();
            table.insert("keybindings".into(), Value::Table(bindings));
        }
        if !self.folded_files.is_empty() {
            table.insert(
                "folded_files".into(),
                crate::folded::groups_value(&self.folded_files),
            );
        }
        for (key, patterns) in [
            ("count_lines", &self.change_counts.lines),
            ("count_words", &self.change_counts.words),
            ("count_chars", &self.change_counts.chars),
        ] {
            let items = patterns.iter().map(|p| Value::String(p.clone())).collect();
            table.insert(key.into(), Value::Array(items));
        }
        if !self.profiles.is_empty() {
            table.insert(
                "profiles".into(),
                crate::profiles::profiles_value(&self.profiles),
            );
        }
        for (key, on) in [
            ("files_show_ignored", self.files_show_ignored),
            ("changes_tree", self.file_tree.changes),
            ("commit_tree", self.file_tree.commit),
            ("compare_tree", self.file_tree.compare),
            ("shelf_tree", self.file_tree.shelf),
        ] {
            table.insert(key.into(), Value::Boolean(on));
        }
        for (key, ids) in [
            ("view_order", &self.views.order),
            ("pinned_views", &self.views.pinned),
        ] {
            table.insert(
                key.into(),
                Value::Array(ids.iter().map(|id| Value::String(id.clone())).collect()),
            );
        }
        for (key, value) in &self.extra {
            if !KEYS.contains(&key.as_str()) {
                table.insert(key.clone(), value.clone());
            }
        }
        table.to_string()
    }
}

fn path_value(path: &Path) -> Value {
    Value::String(path.to_string_lossy().into_owned())
}

fn paths_value(paths: &[PathBuf]) -> Value {
    Value::Array(paths.iter().map(|p| path_value(p)).collect())
}

fn take_string_map(
    table: &mut Table,
    key: &'static str,
) -> Result<BTreeMap<String, String>, ConfigError> {
    let invalid = || ConfigError::Invalid {
        key,
        expected: "a table of strings",
    };
    match table.remove(key) {
        None => Ok(BTreeMap::new()),
        Some(Value::Table(entries)) => entries
            .into_iter()
            .map(|(k, v)| match v {
                Value::String(s) => Ok((k, s)),
                _ => Err(invalid()),
            })
            .collect(),
        Some(_) => Err(invalid()),
    }
}

fn take_string(table: &mut Table, key: &'static str) -> Result<Option<String>, ConfigError> {
    match table.remove(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(ConfigError::Invalid {
            key,
            expected: "a string",
        }),
    }
}

/// The strings at `key`, or `default` when the key is missing (an empty
/// array stays empty).
fn take_list_or(
    table: &mut Table,
    key: &'static str,
    default: &[&str],
) -> Result<Vec<String>, ConfigError> {
    if table.contains_key(key) {
        take_strings(table, key)
    } else {
        Ok(default.iter().map(|p| (*p).to_owned()).collect())
    }
}

fn take_strings(table: &mut Table, key: &'static str) -> Result<Vec<String>, ConfigError> {
    Ok(take_paths(table, key)?
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

fn take_paths(table: &mut Table, key: &'static str) -> Result<Vec<PathBuf>, ConfigError> {
    let invalid = ConfigError::Invalid {
        key,
        expected: "an array of strings",
    };
    match table.remove(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .into_iter()
            .map(|item| match item {
                Value::String(s) => Ok(PathBuf::from(s)),
                _ => Err(ConfigError::Invalid {
                    key,
                    expected: "an array of strings",
                }),
            })
            .collect(),
        Some(_) => Err(invalid),
    }
}

/// Provider names; a missing key is every provider, unknown names are
/// left out (a newer version's).
fn take_providers(table: &mut Table, key: &'static str) -> Result<Providers, ConfigError> {
    let invalid = ConfigError::Invalid {
        key,
        expected: "an array of provider names",
    };
    match table.remove(key) {
        None => Ok(Providers::ALL),
        Some(Value::Array(items)) => {
            let mut names = Vec::new();
            for item in &items {
                match item {
                    Value::String(name) => names.push(name.as_str()),
                    _ => return Err(invalid),
                }
            }
            Ok(Providers::from_names(names))
        }
        Some(_) => Err(invalid),
    }
}

fn take_bool(table: &mut Table, key: &'static str) -> Result<Option<bool>, ConfigError> {
    match table.remove(key) {
        None => Ok(None),
        Some(Value::Boolean(b)) => Ok(Some(b)),
        Some(_) => Err(ConfigError::Invalid {
            key,
            expected: "true or false",
        }),
    }
}

fn take_u32(table: &mut Table, key: &'static str) -> Result<Option<u32>, ConfigError> {
    match table.remove(key) {
        None => Ok(None),
        Some(Value::Integer(n)) => u32::try_from(n)
            .map(Some)
            .map_err(|_| ConfigError::Invalid {
                key,
                expected: "a non-negative integer",
            }),
        Some(_) => Err(ConfigError::Invalid {
            key,
            expected: "a non-negative integer",
        }),
    }
}

fn take_index(table: &mut Table, key: &'static str) -> Result<Option<usize>, ConfigError> {
    Ok(take_u32(table, key)?.map(|n| n as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_use_defaults() {
        let config = Config::parse("").unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.auto_fetch_minutes, 10);
        assert_eq!(config.worktree_template, DEFAULT_WORKTREE_TEMPLATE);
    }

    #[test]
    fn migrates_only_the_old_default_worktree_template() {
        let old = format!("worktree_template = \"{LEGACY_DEFAULT_WORKTREE_TEMPLATE}\"");
        assert_eq!(
            Config::parse(&old).unwrap().worktree_template,
            DEFAULT_WORKTREE_TEMPLATE
        );
        let custom =
            Config::parse("worktree_template = \"{repo_parent}/wt/{branch_slug}\"").unwrap();
        assert_eq!(custom.worktree_template, "{repo_parent}/wt/{branch_slug}");
    }

    #[test]
    fn drops_include_untracked_and_keeps_the_context_lines() {
        let old = Config::parse("search_untracked = true\nsearch_context = 2\n").unwrap();
        assert_eq!(old.search_context, 2);
        let saved = old.to_toml();
        assert!(!saved.contains("search_untracked"), "{saved}");
        assert!(saved.contains("search_context = 2"), "{saved}");
        let many = Config::parse("search_context = 40\n").unwrap();
        assert_eq!(many.search_context, crate::search::MAX_CONTEXT);
    }

    #[test]
    fn code_and_interface_sizes_default_clamp_and_snap() {
        let config = Config::parse("").unwrap();
        assert_eq!(config.code_size, DEFAULT_CODE_SIZE);
        assert_eq!(config.interface_size, DEFAULT_INTERFACE_SIZE);
        let far = Config::parse("code_size = 40\ninterface_size = 300\n").unwrap();
        assert_eq!(far.code_size, MAX_CODE_SIZE);
        assert_eq!(far.interface_size, 150);
        let near = Config::parse("code_size = 2\ninterface_size = 118\n").unwrap();
        assert_eq!(near.code_size, MIN_CODE_SIZE);
        assert_eq!(near.interface_size, 125);
        assert_eq!(snap_interface_size(105), 100);
        assert_eq!(snap_interface_size(0), 90);
        assert!(Config::parse("code_size = \"big\"\n").is_err());
        assert_eq!(config.graph_lanes, DEFAULT_GRAPH_LANES);
        let lanes = Config::parse("graph_lanes = 1\n").unwrap();
        assert_eq!(lanes.graph_lanes, MIN_GRAPH_LANES);
        let lanes = Config::parse("graph_lanes = 99\n").unwrap();
        assert_eq!(lanes.graph_lanes, MAX_GRAPH_LANES);
    }

    #[test]
    fn view_layout_defaults_and_normalises() {
        let config = Config::parse("").unwrap();
        assert_eq!(config.views.order, VIEWS.to_vec());
        assert_eq!(config.views.pinned, vec!["changes", "history"]);
        let saved = Config::parse(
            "view_order = [\"search\", \"activity\", \"history\", \"search\"]
             pinned_views = [\"history\", \"search\", \"nope\"]
",
        )
        .unwrap();
        assert_eq!(
            saved.views.order,
            vec![
                "search",
                "history",
                "changes",
                "files",
                "shelves",
                "compare",
                "file_history"
            ]
        );
        // Pinned views follow the order, whatever order they were saved in.
        assert_eq!(saved.views.pinned, vec!["search", "history"]);
        assert!(saved.views.is_pinned("search"));
        assert!(!saved.views.is_pinned("changes"));
        let back = Config::parse(&saved.to_toml()).unwrap();
        assert_eq!(back.views, saved.views);
        let none = Config::parse(
            "pinned_views = []
",
        )
        .unwrap();
        assert_eq!(none.views.pinned, vec!["changes", "history"]);
        assert!(Config::parse(
            "view_order = \"history\"
"
        )
        .is_err());
    }

    #[test]
    fn drops_the_old_editor_command() {
        let old = Config::parse("editor_command = \"subl -n {path}\"").unwrap();
        assert!(!old.to_toml().contains("editor_command"));
    }

    #[test]
    fn migrates_side_by_side_to_the_text_mode() {
        let old = Config::parse("diff_side_by_side = true").unwrap();
        assert_eq!(old.diff_text_mode, DiffMode::Split);
        assert!(!old.to_toml().contains("diff_side_by_side"));
        assert_eq!(
            Config::parse("diff_side_by_side = false")
                .unwrap()
                .diff_text_mode,
            DiffMode::Unified
        );
        // The new key wins over the old one.
        let both = Config::parse("diff_side_by_side = true\ndiff_text_mode = \"unified\"").unwrap();
        assert_eq!(both.diff_text_mode, DiffMode::Unified);
        assert_eq!(Config::default().diff_image_mode, DiffMode::Split);
        assert_eq!(Config::default().diff_markdown_mode, DiffMode::Unified);
        assert_eq!(
            Config::parse("diff_markdown_mode = \"preview\"")
                .unwrap()
                .diff_markdown_mode,
            DiffMode::Preview
        );
        let keys =
            Config::parse("[keybindings]\n\"diff.toggle_side_by_side\" = \"Ctrl+Alt+S\"").unwrap();
        assert_eq!(
            keys.keybindings.get("diff.cycle_mode").map(String::as_str),
            Some("Ctrl+Alt+S")
        );
        assert!(!keys.keybindings.contains_key("diff.toggle_side_by_side"));
        // Blame merged into File history: its shortcut moves over, unless
        // File history has one of its own.
        let blame =
            Config::parse("[keybindings]\n\"file_history.blame\" = \"Ctrl+Alt+B\"").unwrap();
        assert_eq!(
            blame
                .keybindings
                .get("file_history.open")
                .map(String::as_str),
            Some("Ctrl+Alt+B")
        );
        let both = Config::parse(
            "[keybindings]\n\"file_history.blame\" = \"Ctrl+Alt+B\"\n\"file_history.open\" = \"F9\"",
        )
        .unwrap();
        assert_eq!(
            both.keybindings
                .get("file_history.open")
                .map(String::as_str),
            Some("F9")
        );
        assert!(!both.keybindings.contains_key("file_history.blame"));
        for (text, key) in [
            ("diff_text_mode = \"onion\"", "diff_text_mode"),
            ("diff_image_mode = \"unified\"", "diff_image_mode"),
            ("diff_image_mode = \"single\"", "diff_image_mode"),
            ("diff_text_mode = \"preview\"", "diff_text_mode"),
            ("diff_markdown_mode = \"onion\"", "diff_markdown_mode"),
        ] {
            assert!(
                matches!(Config::parse(text), Err(ConfigError::Invalid { key: k, .. }) if k == key),
                "{text}"
            );
        }
    }

    #[test]
    fn round_trips_every_field_with_unicode_paths() {
        let config = Config {
            git_path: Some(PathBuf::from("C:/Program Files/Git/bin/git.exe")),
            known_repos: vec![
                PathBuf::from("/home/ädä/my repo"),
                PathBuf::from("D:\\wörk\\x"),
            ],
            open_tabs: vec![
                OpenTab::Repo(PathBuf::from("/home/ädä/my repo")),
                OpenTab::Page("activity".into()),
            ],
            active_tab: Some(1),
            worktree_template: "{repo_parent}/wt/{branch_slug}".into(),
            branch_prefix: "ädä/".into(),
            auto_fetch_minutes: 0,
            auto_fetch_on_metered: true,
            pull_mode: PullMode::Rebase,
            terminal_command: Some("wt -d \"{path}\"".into()),
            clone_folder: Some(PathBuf::from("D:\\cödé")),
            last_clone_folder: Some(PathBuf::from("/home/ädä/src")),
            last_scan_folder: Some(PathBuf::from("ssh://me@box/~/cödé")),
            theme: ThemeChoice::Dark,
            language: LanguageChoice::Italian,
            accent: Some("#e0569a".into()),
            added_color: Some("#2bb5a0".into()),
            removed_color: Some("#d2691e".into()),
            code_size: 16,
            interface_size: 125,
            diff_text_mode: DiffMode::Split,
            diff_image_mode: DiffMode::Swipe,
            diff_markdown_mode: DiffMode::Preview,
            diff_minimap: false,
            history_compact: true,
            history_all_files: true,
            compare_all_files: true,
            shelf_all_files: true,
            changes_all_files: true,
            history_graph: false,
            graph_lanes: 7,
            history_only_matches: true,
            blame_ignore_whitespace: true,
            blame_follow: BlameFollow::AcrossFiles,
            diff_ignore_whitespace: true,
            search_match_case: true,
            search_regex: true,
            search_whole_word: true,
            search_ignored: true,
            search_names: false,
            search_context: 3,
            ignore_hint: false,
            save_without_asking: true,
            system_title_bar: true,
            cherry_pick_record_origin: true,
            avatars: false,
            avatar_providers: Providers::ALL.with(crate::avatars::Provider::Gravatar, false),
            keybindings: [("palette".to_owned(), "Ctrl+Shift+K".to_owned())].into(),
            folded_files: vec![crate::folded::FoldGroup::new("Lockfiles", &["*.lock"])],
            change_counts: ChangeCounts {
                lines: vec!["*".into(), "!*.lock".into()],
                words: vec!["docs/".into()],
                chars: Vec::new(),
            },
            profiles: vec![crate::profiles::Profile {
                id: "work".into(),
                label: "Wörk".into(),
                name: "Ädä".into(),
                email: "ada@work.example".into(),
                signing: crate::profiles::Signing::Gpg("ABCD".into()),
                folders: vec!["C:/my repos/wörk".into()],
                global: true,
            }],
            files_show_ignored: false,
            file_tree: crate::file_tree::TreeModes {
                changes: true,
                commit: false,
                compare: true,
                shelf: true,
            },
            views: ViewLayout::new(["file_history", "changes"], ["file_history"]),
            extra: Table::new(),
        };
        assert_eq!(Config::parse(&config.to_toml()).unwrap(), config);
    }

    #[test]
    fn accents_are_normalised_hex_colours() {
        assert_eq!(parse_accent("#4C9CFF").as_deref(), Some("#4c9cff"));
        assert_eq!(parse_accent(" 4c9cff ").as_deref(), Some("#4c9cff"));
        assert_eq!(parse_accent("#F0a").as_deref(), Some("#ff00aa"));
        for bad in [
            "",
            "#",
            "#12345",
            "#1234567",
            "#ggg000",
            "blue",
            "#4c9cff80",
        ] {
            assert_eq!(parse_accent(bad), None, "{bad}");
        }
        let config = Config::parse("accent = \"#ABC\"").unwrap();
        assert_eq!(config.accent.as_deref(), Some("#aabbcc"));
    }

    #[test]
    fn keeps_unknown_keys_and_tables() {
        let text =
            "auto_fetch_minutes = 5\nfuture_flag = true\n\n[keybindings]\npalette = \"ctrl+k\"\n";
        let mut config = Config::parse(text).unwrap();
        config.auto_fetch_minutes = 7;
        let saved = config.to_toml();
        let reparsed: Table = saved.parse().unwrap();
        assert_eq!(reparsed["future_flag"], Value::Boolean(true));
        assert_eq!(
            reparsed["keybindings"]["palette"],
            Value::String("ctrl+k".into())
        );
        assert_eq!(reparsed["auto_fetch_minutes"], Value::Integer(7));
    }

    #[test]
    fn the_old_detect_moves_switch_reads_as_follow_in_file() {
        let config = Config::parse("blame_detect_moves = true\n").unwrap();
        assert_eq!(config.blame_follow, BlameFollow::InFile);
        let saved = config.to_toml();
        assert!(!saved.contains("blame_detect_moves"), "{saved}");
        assert!(saved.contains("blame_follow = \"file\""), "{saved}");
        let both = Config::parse("blame_detect_moves = true\nblame_follow = \"off\"\n").unwrap();
        assert_eq!(both.blame_follow, BlameFollow::Off, "the new key wins");
        assert!(Config::parse("blame_follow = \"far\"\n").is_err());
    }

    #[test]
    fn reports_invalid_values_by_key() {
        let err = Config::parse("auto_fetch_minutes = \"often\"").unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                key: "auto_fetch_minutes",
                ..
            }
        ));
        let err = Config::parse("known_repos = [1, 2]").unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                key: "known_repos",
                ..
            }
        ));
        assert!(matches!(
            Config::parse("auto_fetch_minutes = -1"),
            Err(ConfigError::Invalid { .. })
        ));
        assert!(matches!(
            Config::parse("this is not toml"),
            Err(ConfigError::Syntax(_))
        ));
        assert!(matches!(
            Config::parse("pull_mode = \"squash\""),
            Err(ConfigError::Invalid {
                key: "pull_mode",
                ..
            })
        ));
        assert!(matches!(
            Config::parse("theme = \"purple\""),
            Err(ConfigError::Invalid { key: "theme", .. })
        ));
        assert!(matches!(
            Config::parse("language = \"fr\""),
            Err(ConfigError::Invalid {
                key: "language",
                ..
            })
        ));
        assert!(matches!(
            Config::parse("accent = \"blue\""),
            Err(ConfigError::Invalid { key: "accent", .. })
        ));
        assert!(matches!(
            Config::parse("removed_color = \"#12\""),
            Err(ConfigError::Invalid {
                key: "removed_color",
                ..
            })
        ));
        assert!(matches!(
            Config::parse("[keybindings]\npalette = 3"),
            Err(ConfigError::Invalid {
                key: "keybindings",
                ..
            })
        ));
    }

    #[test]
    fn saves_atomically_and_loads_back() {
        let dir = std::env::temp_dir().join(format!("gitbello cönfig {}", std::process::id()));
        let path = dir.join("nested").join("config.toml");
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(Config::load(&path).unwrap(), Config::default());

        let config = Config {
            known_repos: vec![PathBuf::from("/c"), PathBuf::from("/a")],
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert!(!path.with_extension("toml.tmp").exists());
        assert_eq!(Config::load(&path).unwrap(), config);
        fs::remove_dir_all(&dir).unwrap();
    }
}
