//! What `cargo xtask quick` runs: the core test modules and smoke tests
//! that the touched files pick, each with the rule that picked it.

use std::collections::{BTreeMap, BTreeSet};

const CORE: &str = "rust/crates/gitbello-core/";
const GDEXT: &str = "rust/crates/gitbello-gdext/";
const CLI: &str = "rust/crates/gitbello-cli/";
const GODOT: &str = "godot/";

/// Core sources used across the crate: they pick test modules by the items
/// around their changed lines, not by their name.
pub const CORE_HUBS: &[&str] = &[
    "src/lib.rs",
    "src/runtime.rs",
    "src/backend.rs",
    "src/jobs.rs",
    "src/git/mod.rs",
    "src/git/runner.rs",
    "src/repo/mod.rs",
    "src/diff/mod.rs",
    "src/config.rs",
    "src/ops.rs",
];

/// gdext files most smoke tests go through: they pick the smoke tests of the
/// scripts that call the functions around their changed lines.
pub const GDEXT_HUBS: &[&str] = &[
    "src/repo_session.rs",
    "src/app_core.rs",
    "src/convert.rs",
    "src/lib.rs",
];

/// The modules that run for a changed item nearly every module goes through
/// (`Runtime::new`, say): which of them names it says nothing.
pub const CORE_BROAD: &[&str] = &[
    "backend",
    "changes",
    "graph_load",
    "polling",
    "runtime",
    "worktrees",
];

/// The smoke tests that run for a change in the app's shell (`Main`,
/// `RepoTab`, …), which nearly every smoke test opens and names.
pub const SHELL_SMOKE: &[&str] = &[
    "main_scene_smoke.gd",
    "shell_smoke.gd",
    "startup_smoke.gd",
    "views_smoke.gd",
];

/// Core sources whose file name names no test module (or the wrong one),
/// with the modules that test them. A path ending in `/` covers its folder.
/// An empty list: its own unit tests (which always run) are its tests.
pub const CORE_ALIASES: &[(&str, &[&str])] = &[
    ("src/action_log.rs", &["git_log"]),
    ("src/action_log/", &["git_log"]),
    ("src/askpass/", &["askpass"]),
    ("src/bin/gitbello-askpass.rs", &["askpass"]),
    ("src/bin/gitbello.rs", &["open_request"]),
    ("src/single_instance.rs", &["open_request"]),
    ("src/avatars/", &["avatars"]),
    (
        "src/backend/amend.rs",
        &["selection", "moves", "shelf_lines"],
    ),
    (
        "src/backend/commit_chunk.rs",
        &["commit_stream", "host_stream", "commit_groups"],
    ),
    (
        "src/runtime/stream.rs",
        &[
            "commit_stream",
            "host_stream",
            "tree_stream",
            "changes_stream",
        ],
    ),
    ("src/backend/apply.rs", &["apply_patch"]),
    ("src/backend/arrange.rs", &["history_edit"]),
    ("src/runtime/arrange.rs", &["history_edit"]),
    ("src/backend/decoded.rs", &["encoding"]),
    ("src/backend/grep.rs", &["search", "code_intel"]),
    ("src/backend/line_log.rs", &["line_history"]),
    ("src/backend/merged.rs", &["branch_delete", "worktrees"]),
    ("src/backend/path_log.rs", &["file_history"]),
    ("src/backend/people.rs", &["avatars", "graph_load"]),
    (
        "src/backend/shelf_parts.rs",
        &["shelf_files", "shelf_lines", "shelves"],
    ),
    (
        "src/backend/read_cache.rs",
        &["remotes", "backend", "worktrees"],
    ),
    ("src/backend/stack.rs", &["stack", "stack_push", "restack"]),
    ("src/runtime/fetch_times.rs", &["remotes"]),
    ("src/runtime/remote_reach.rs", &["sync"]),
    ("src/backend/stash_counts.rs", &["shelves"]),
    ("src/backend/shelf_worktree.rs", &["worktrees"]),
    ("src/blame_skips.rs", &["blame"]),
    ("src/backend/commit_run.rs", &["commit_groups"]),
    ("src/changes.rs", &["changes", "selection", "commit_groups"]),
    ("src/commit_groups.rs", &["commit_groups", "selection"]),
    ("src/commit_groups/", &["commit_groups", "selection"]),
    ("src/diff/counts.rs", &["change_counts"]),
    ("src/diff/encoding.rs", &["encoding", "line_endings"]),
    ("src/diff/eol.rs", &["line_endings", "encoding"]),
    ("src/diff/markdown/", &["markdown_diffs", "change_counts"]),
    ("src/diff/moved.rs", &["moved_code", "minimap"]),
    (
        "src/diff/shown.rs",
        &["find_in_file", "highlight", "search"],
    ),
    ("src/folded/attributes.rs", &["folded"]),
    (
        "src/diff/viewer.rs",
        &["image_diffs", "markdown_diffs", "open_version"],
    ),
    ("src/host_copies.rs", &["host_copies", "open_version"]),
    ("src/host_copies/", &["host_copies"]),
    ("src/draft/", &["draft_diff", "drafts", "drafts_many"]),
    (
        "src/files.rs",
        &["ssh", "ssh_editing", "ssh_files", "ssh_hosts"],
    ),
    (
        "src/runtime/draft.rs",
        &["drafts", "drafts_many", "files_editing"],
    ),
    ("src/runtime/draft/files_slot.rs", &["files_editing"]),
    (
        "src/runtime/draft/",
        &["drafts", "drafts_many", "commit_groups", "unsaved_gate"],
    ),
    (
        "src/runtime/plain_file.rs",
        &["drafts_many", "files_view", "ignore_rules"],
    ),
    ("src/runtime/files_page.rs", &["file_tree"]),
    (
        "src/files_view/",
        &["files_view", "files_editing", "files_marks"],
    ),
    ("src/fuzzy.rs", &[]),
    ("src/line_merge.rs", &["discard_undo"]),
    ("src/message_links.rs", &["commit_details"]),
    ("src/git/cancel.rs", &["git_runner", "jobs"]),
    ("src/git/error.rs", &["git_runner", "jobs"]),
    ("src/git/log.rs", &["git_runner", "diff_retry"]),
    ("src/git/progress.rs", &["git_runner", "add_repository"]),
    ("src/git/tally.rs", &["git_runner"]),
    ("src/git/version.rs", &["git_runner"]),
    ("src/graph/", &["graph_load", "graph_search", "history"]),
    (
        "src/highlight/",
        &["highlight", "syntax_detection", "line_states"],
    ),
    ("src/in_use.rs", &["worktrees"]),
    ("src/launch.rs", &["git_runner", "worktrees"]),
    ("src/line_log.rs", &["line_history"]),
    ("src/code_intel/", &["code_intel"]),
    ("src/runtime/definitions.rs", &["code_intel"]),
    ("src/metered.rs", &["sync"]),
    ("src/new_repo.rs", &["add_repository", "library"]),
    ("src/open_with/", &["open_with"]),
    ("src/path_log.rs", &["file_history"]),
    ("src/jumps.rs", &[]),
    ("src/paths.rs", &[]),
    ("src/png.rs", &["image_diffs"]),
    ("src/remote_fs.rs", &["watch"]),
    ("src/repo/commit.rs", &["commit_details", "graph_load"]),
    (
        "src/repo/operation.rs",
        &["merge", "content_merge", "history_edit", "reset"],
    ),
    ("src/repo/refs.rs", &["branches", "remotes", "sync"]),
    (
        "src/repo/stash.rs",
        &["shelves", "shelf_files", "shelf_lines"],
    ),
    ("src/repo/status.rs", &["changes", "backend", "moves"]),
    ("src/repo/trailers.rs", &["graph_load", "commit_details"]),
    ("src/repo/worktree.rs", &["worktrees"]),
    ("src/runtime/amend.rs", &["selection", "moves", "changes"]),
    ("src/runtime/commit_groups.rs", &["commit_groups"]),
    (
        "src/runtime/files_view/",
        &["files_view", "files_editing", "files_marks"],
    ),
    ("src/runtime/finished.rs", &["siblings", "worktrees"]),
    ("src/runtime/home.rs", &["library", "ssh_hosts"]),
    (
        "src/runtime/history_filter.rs",
        &["graph_search", "history", "palette"],
    ),
    (
        "src/runtime/new_worktree.rs",
        &["worktrees", "stack", "ssh_setup"],
    ),
    ("src/runtime/locate_file.rs", &["files_view"]),
    ("src/runtime/open_with.rs", &["open_with_runtime"]),
    ("src/runtime/outside_head.rs", &["history"]),
    ("src/runtime/search_replace.rs", &["search"]),
    ("src/runtime/shelf_ops.rs", &["shelf_ops", "shelves"]),
    ("src/runtime/shelve_lines.rs", &["shelf_lines"]),
    ("src/runtime/stack.rs", &["stack", "stack_push", "restack"]),
    ("src/runtime/web_pages.rs", &["remotes", "push_branches"]),
    ("src/scan.rs", &["library"]),
    ("src/scan/", &["library"]),
    ("src/search_files.rs", &["search"]),
    ("src/sidebar.rs", &["runtime", "library"]),
    (
        "src/ssh/",
        &[
            "ssh",
            "ssh_docker",
            "ssh_editing",
            "ssh_files",
            "ssh_hosts",
            "ssh_setup",
        ],
    ),
    ("src/stack.rs", &["stack", "stack_push", "restack"]),
    ("src/ui_state.rs", &["library", "commit_groups"]),
    ("src/undo_order.rs", &["ignore", "reset"]),
    ("src/web_links.rs", &["remotes", "push_branches"]),
    ("src/window_caption.rs", &[]),
    ("src/worktree_setup.rs", &["worktrees", "ssh_setup"]),
    ("src/worktree_setup/", &["ssh_setup", "ssh_docker"]),
];

/// A file the branch or the working tree changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// Repository-relative, with `/`.
    pub path: String,
    /// `A`dded, `M`odified, `D`eleted, `R`enamed (the new path), `?` untracked.
    pub status: char,
    /// Changed lines of the new file, 1-based; empty: the whole file.
    pub lines: Vec<u32>,
}

/// What the selection reads besides the changes.
#[derive(Default)]
pub struct Project {
    /// Core test module -> the identifiers in its file.
    pub core_tests: BTreeMap<String, BTreeSet<String>>,
    /// Smoke test file name -> the identifiers in it.
    pub smoke_tests: BTreeMap<String, BTreeSet<String>>,
    /// Core source (`src/...`) -> the identifiers in it.
    pub core_sources: BTreeMap<String, BTreeSet<String>>,
    /// Every non-test GDScript file.
    pub scripts: Vec<Script>,
    /// The current text of each changed hub file and script.
    pub texts: BTreeMap<String, String>,
}

pub struct Script {
    pub path: String,
    pub class_name: Option<String>,
    pub words: BTreeSet<String>,
}

/// Picked names, each with the first reason that picked it, or every one.
#[derive(Debug, Default, PartialEq)]
pub struct Picks {
    pub all: Option<String>,
    pub names: BTreeMap<String, String>,
}

impl Picks {
    fn add(&mut self, name: &str, why: &str) {
        self.names
            .entry(name.to_owned())
            .or_insert_with(|| why.to_owned());
    }

    fn everything(&mut self, why: String) {
        self.all.get_or_insert(why);
    }
}

#[derive(Debug, Default)]
pub struct Selection {
    pub core: Picks,
    pub smoke: Picks,
    /// One line per touched file: what it picked and why.
    pub report: Vec<String>,
}

/// One file's picks.
#[derive(Default)]
struct Found {
    core: Vec<(String, String)>,
    smoke: Vec<(String, String)>,
    all_core: Option<String>,
    all_smoke: Option<String>,
    notes: Vec<String>,
}

pub fn select(project: &Project, changes: &[Change]) -> Selection {
    let mut selection = Selection::default();
    for change in changes {
        let found = pick(project, change);
        let mut parts = Vec::new();
        if let Some(why) = &found.all_core {
            parts.push(format!("all core modules ({why})"));
            selection.core.everything(format!("{}: {why}", change.path));
        } else if !found.core.is_empty() {
            parts.push(format!("core {}", listed(&found.core)));
        }
        for (name, why) in &found.core {
            selection.core.add(name, why);
        }
        if let Some(why) = &found.all_smoke {
            parts.push(format!("every smoke test ({why})"));
            selection
                .smoke
                .everything(format!("{}: {why}", change.path));
        } else if !found.smoke.is_empty() {
            parts.push(format!("smoke {}", listed(&found.smoke)));
        }
        for (name, why) in &found.smoke {
            selection.smoke.add(name, why);
        }
        parts.extend(found.notes);
        if parts.is_empty() {
            parts.push("nothing beyond the fixed steps".to_owned());
        }
        selection.report.push(format!(
            "{} [{}]: {}",
            change.path,
            change.status,
            parts.join("; ")
        ));
    }
    selection
}

/// `a, b (why); c (why)`, grouping names that share a reason.
fn listed(picks: &[(String, String)]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (name, why) in picks {
        match groups.iter_mut().find(|(w, _)| *w == why) {
            Some((_, names)) => names.push(name),
            None => groups.push((why, vec![name])),
        }
    }
    groups
        .iter()
        .map(|(why, names)| format!("{} ({why})", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

fn pick(project: &Project, change: &Change) -> Found {
    let path = change.path.as_str();
    let mut found = Found::default();
    if matches!(
        path,
        "rust/Cargo.toml" | "rust/Cargo.lock" | "rust-toolchain.toml"
    ) {
        found.all_core = Some("workspace build file".to_owned());
        found.all_smoke = found.all_core.clone();
    } else if let Some(rest) = path.strip_prefix(CORE) {
        core_file(project, change, rest, &mut found);
    } else if let Some(rest) = path.strip_prefix(GDEXT) {
        gdext_file(project, change, rest, &mut found);
    } else if let Some(rest) = path.strip_prefix(CLI) {
        cli_file(project, rest, &mut found);
    } else if let Some(rest) = path.strip_prefix(GODOT) {
        godot_file(project, change, rest, &mut found);
    }
    found
}

fn core_file(project: &Project, change: &Change, rest: &str, found: &mut Found) {
    let modules = &project.core_tests;
    if rest == "tests/core.rs" && only_lists_modules(project, change) {
        found.notes.push("lists the test modules".to_owned());
        return;
    }
    if matches!(rest, "Cargo.toml" | "build.rs" | "tests/core.rs")
        || rest.starts_with("tests/support/")
    {
        found.all_core = Some("shared test code or build".to_owned());
        return;
    }
    if let Some(test) = rest.strip_prefix("tests/") {
        // tests/<module>.rs, or a module's data folder (tests/highlight/...).
        let module = test
            .split('/')
            .next()
            .unwrap_or(test)
            .trim_end_matches(".rs");
        if modules.contains_key(module) {
            found.core.push((module.to_owned(), "its tests".to_owned()));
        } else {
            found.all_core = Some(format!("module `{module}` is gone"));
        }
        return;
    }
    if !rest.starts_with("src/") {
        return;
    }
    if CORE_HUBS.contains(&rest) {
        hub_core(project, change, found);
    } else if let Some(targets) = alias(rest) {
        for module in targets {
            found
                .core
                .push(((*module).to_owned(), "alias table".to_owned()));
        }
        if targets.is_empty() {
            found.notes.push("its unit tests (alias table)".to_owned());
        }
    } else {
        let named = named_after(file_key(rest), modules.keys().map(String::as_str));
        if named.is_empty() {
            found.all_core = Some("no rule covers it: add a row to xtask's quick.rs".to_owned());
        }
        for module in named {
            found
                .core
                .push((module.to_owned(), "named after it".to_owned()));
        }
    }
    // The UI's tests named after it (core merge.rs -> merge_smoke).
    smoke_named_after(project, rest, found);
}

/// The longest alias row that covers `rest`.
pub fn alias(rest: &str) -> Option<&'static [&'static str]> {
    CORE_ALIASES
        .iter()
        .filter(|(key, _)| *key == rest || (key.ends_with('/') && rest.starts_with(key)))
        .max_by_key(|(key, _)| key.len())
        .map(|(_, targets)| *targets)
}

/// Whether every changed line of `tests/core.rs` is a `mod x;`: the module's
/// own file picks it.
fn only_lists_modules(project: &Project, change: &Change) -> bool {
    let Some(text) = project.texts.get(&change.path) else {
        return false;
    };
    let lines: Vec<&str> = text.lines().collect();
    !change.lines.is_empty()
        && change.lines.iter().all(|&n| {
            let line = lines.get((n as usize).saturating_sub(1)).copied();
            let line = line.unwrap_or_default().trim();
            line.is_empty() || (line.starts_with("mod ") && line.ends_with(';'))
        })
}

/// The modules a core source picks by its alias row or name.
fn modules_of(project: &Project, rest: &str) -> Vec<String> {
    if let Some(targets) = alias(rest) {
        return targets.iter().map(|m| (*m).to_owned()).collect();
    }
    let modules = project.core_tests.keys().map(String::as_str);
    let named = named_after(file_key(rest), modules);
    named.into_iter().map(str::to_owned).collect()
}

/// A hub's changed items, then the modules that name them; failing that,
/// those that name what uses them in the hub, and those of the other core
/// sources that name them.
fn hub_core(project: &Project, change: &Change, found: &mut Found) {
    let Some(text) = project.texts.get(&change.path) else {
        found.all_core = Some("hub file deleted".to_owned());
        return;
    };
    if change.lines.is_empty() {
        found.all_core = Some("new hub file".to_owned());
        return;
    }
    let source = Source::rust(text);
    let (names, loose) = source.changed(&change.lines);
    let tests = Naming::new(&project.core_tests, 6);
    let mut broad: Option<String> = None;
    let by_source = |name: &str| -> Vec<(String, String)> {
        project
            .core_sources
            .iter()
            .filter(|(rest, words)| {
                !CORE_HUBS.contains(&rest.as_str())
                    && (words.contains(name) || file_key(rest) == name)
            })
            .flat_map(|(rest, _)| {
                let why = format!("{} uses `{name}`", rest.trim_start_matches("src/"));
                let modules = modules_of(project, rest);
                modules.into_iter().map(move |m| (m, why.clone()))
            })
            .collect()
    };
    if !loose.is_empty() {
        let mut any = false;
        for word in &loose {
            match tests.of(word) {
                Named::By(modules) => {
                    any = true;
                    let why = format!("names `{word}`");
                    found
                        .core
                        .extend(modules.into_iter().map(|m| (m, why.clone())));
                }
                // A type or folder everything uses, on an import line.
                Named::Broad => any = true,
                Named::Nowhere => {
                    let users = by_source(word);
                    any |= !users.is_empty();
                    found.core.extend(users);
                }
            }
        }
        if !any {
            found.all_core = Some("no test names what changed outside its items".to_owned());
            return;
        }
    }
    for name in names {
        let picked = found.core.len();
        let mut wide = false;
        for (reached, why) in source.reach(&name, |n| !matches!(tests.of(n), Named::Nowhere)) {
            match tests.of(&reached) {
                Named::By(modules) => found
                    .core
                    .extend(modules.into_iter().map(|m| (m, why.clone()))),
                Named::Broad => wide = true,
                Named::Nowhere => {}
            }
        }
        if matches!(tests.of(&name), Named::Nowhere) {
            found.core.extend(by_source(&name));
        }
        if wide {
            broad.get_or_insert_with(|| format!("nearly every module goes through `{name}`"));
        } else if found.core.len() == picked {
            found.all_core = Some(format!("no test names `{name}` or its callers"));
            return;
        }
    }
    if let Some(why) = broad {
        for module in CORE_BROAD {
            if project.core_tests.contains_key(*module) {
                found.core.push(((*module).to_owned(), why.clone()));
            }
        }
    }
}

fn gdext_file(project: &Project, change: &Change, rest: &str, found: &mut Found) {
    if !GDEXT_HUBS.contains(&rest) {
        if rest.starts_with("src/") {
            smoke_named_after(project, rest, found);
        }
        if found.smoke.is_empty() {
            found.notes.push("compile pass only".to_owned());
        }
        return;
    }
    let Some(text) = project.texts.get(&change.path) else {
        found.notes.push("deleted: compile pass only".to_owned());
        return;
    };
    let source = Source::rust(text);
    let names: BTreeSet<String> = if change.lines.is_empty() {
        source.items.iter().map(|item| item.name.clone()).collect()
    } else {
        let (names, loose) = source.changed(&change.lines);
        names.into_iter().chain(loose).collect()
    };
    let tests = Naming::new(&project.smoke_tests, WIDE_SMOKE);
    for name in names {
        if let Named::By(calling) = tests.of(&name) {
            for test in calling {
                found.smoke.push((test, format!("calls `{name}`")));
            }
        }
        let users = project.scripts.iter().filter(|s| s.words.contains(&name));
        let users: Vec<&Script> = users.collect();
        if users.len() > WIDE_CALL {
            let why = format!("{} scripts use `{name}`", users.len());
            found.smoke.extend(shell_tests(project, &why));
            continue;
        }
        for script in users {
            let stem = script_stem(&script.path);
            for (test, _) in script_tests(project, &script.path, script.class_name.as_deref(), None)
            {
                found
                    .smoke
                    .push((test, format!("{stem}.gd calls `{name}`")));
            }
        }
    }
    if found.smoke.is_empty() {
        found
            .notes
            .push("no script calls what changed: compile pass only".to_owned());
    }
}

fn cli_file(project: &Project, rest: &str, found: &mut Found) {
    let Some(stem) = rest
        .strip_prefix("src/")
        .and_then(|file| file.strip_suffix(".rs"))
    else {
        return;
    };
    if stem == "fixture" {
        found.all_smoke = Some("the smoke fixtures".to_owned());
    } else if let Some(kind) = stem.strip_suffix("_fixture") {
        for test in named_after(kind, smoke_keys(project)) {
            found
                .smoke
                .push((test.to_owned(), "uses that fixture".to_owned()));
        }
    }
}

fn godot_file(project: &Project, change: &Change, rest: &str, found: &mut Found) {
    let file = rest.rsplit('/').next().unwrap_or(rest);
    if matches!(rest, "project.godot" | "gitbello.gdextension")
        || rest.starts_with("tests/smoke/smoke_runner.")
        || rest == "tests/smoke/smoke_test.gd"
    {
        found.all_smoke = Some("project or runner".to_owned());
    } else if let Some(test) = rest
        .strip_prefix("tests/smoke/")
        .filter(|f| f.ends_with("_smoke.gd"))
    {
        if project.smoke_tests.contains_key(test) {
            found.smoke.push((test.to_owned(), "itself".to_owned()));
        } else {
            found.notes.push("test deleted".to_owned());
        }
    } else if rest.starts_with("localization/") && file.ends_with(".csv") {
        found.smoke.push((
            "localization_smoke.gd".to_owned(),
            "translations".to_owned(),
        ));
    } else if !rest.starts_with("tests/") && (file.ends_with(".gd") || file.ends_with(".tscn")) {
        // A scene counts as its script.
        let script = rest.trim_end_matches(".tscn").trim_end_matches(".gd");
        let script = format!("{GODOT}{script}.gd");
        let class = project
            .scripts
            .iter()
            .find(|s| s.path == script)
            .and_then(|s| s.class_name.clone());
        found
            .smoke
            .extend(script_tests(project, rest, class.as_deref(), Some(change)));
    }
    if found.smoke.is_empty() && found.all_smoke.is_none() && found.notes.is_empty() {
        found.notes.push("compile pass only".to_owned());
    }
}

/// Smoke tests for a script: those naming its class or stem, else those
/// named after its folder. A script that more than one in [`WIDE_SMOKE`]
/// tests names picks those named after it or its folder and those that name
/// what `change` touched in it (or what calls that).
fn script_tests(
    project: &Project,
    path: &str,
    class: Option<&str>,
    change: Option<&Change>,
) -> Vec<(String, String)> {
    let stem = script_stem(path);
    let mut tests: Vec<(String, String)> = Vec::new();
    for (test, words) in &project.smoke_tests {
        if class.is_some_and(|c| words.contains(c)) {
            tests.push((test.clone(), format!("names {}", class.unwrap_or(stem))));
        } else if words.contains(stem) || contains_parts(test_key(test), stem) {
            tests.push((test.clone(), format!("names {stem}")));
        }
    }
    let folder = path.rsplit('/').nth(1).unwrap_or_default();
    let all = project.smoke_tests.len();
    let wide = all >= MIN_WIDE_SMOKE && tests.len() * WIDE_SMOKE > all;
    let shell = wide && tests.len() * 2 > all;
    if wide {
        tests.clear();
        if shell {
            tests.extend(shell_tests(project, "the app's shell"));
        }
        for test in named_after(stem, smoke_keys(project)) {
            tests.push((test.to_owned(), format!("named after {stem}")));
        }
        if let Some(change) = change {
            tests.extend(changed_script_tests(project, change));
        }
    }
    if tests.is_empty() || (wide && !shell) {
        for test in named_after(folder, smoke_keys(project)) {
            tests.push((test.to_owned(), format!("named after {folder}/")));
        }
    }
    if wide && tests.is_empty() {
        tests = shell_tests(project, &format!("many tests name {stem}"));
    }
    tests
}

fn shell_tests(project: &Project, why: &str) -> Vec<(String, String)> {
    SHELL_SMOKE
        .iter()
        .filter(|test| project.smoke_tests.contains_key(**test))
        .map(|test| ((*test).to_owned(), why.to_owned()))
        .collect()
}

/// The smoke tests that name a function `change` touched in its script, or
/// one that calls it there. One that everything names picks none.
fn changed_script_tests(project: &Project, change: &Change) -> Vec<(String, String)> {
    let Some(text) = project.texts.get(&change.path) else {
        return Vec::new();
    };
    let source = Source::script(text);
    let naming = Naming::new(&project.smoke_tests, WIDE_SMOKE);
    let (names, loose) = source.changed(&change.lines);
    let mut tests = Vec::new();
    for name in names.iter().chain(&loose) {
        for (reached, why) in source.reach(name, |n| !matches!(naming.of(n), Named::Nowhere)) {
            if let Named::By(found) = naming.of(&reached) {
                tests.extend(found.into_iter().map(|t| (t, why.clone())));
            }
        }
    }
    tests
}

/// Smoke tests named after a Rust file's stem (its folder for `mod.rs`).
fn smoke_named_after(project: &Project, rest: &str, found: &mut Found) {
    let key = file_key(rest);
    for test in named_after(key, smoke_keys(project)) {
        found
            .smoke
            .push((test.to_owned(), format!("named after {key}")));
    }
}

fn smoke_keys(project: &Project) -> impl Iterator<Item = &str> {
    project.smoke_tests.keys().map(String::as_str)
}

/// `merge_smoke.gd` -> `merge`.
fn test_key(test: &str) -> &str {
    test.trim_end_matches(".gd").trim_end_matches("_smoke")
}

fn script_stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.split('.').next().unwrap_or(file)
}

/// A source's name for matching: its stem, or its folder for `mod.rs`.
fn file_key(rest: &str) -> &str {
    let mut parts = rest.trim_end_matches(".rs").rsplit('/');
    let stem = parts.next().unwrap_or_default();
    if stem == "mod" {
        parts.next().unwrap_or(stem)
    } else {
        stem
    }
}

/// The names (test modules, or smoke files by their key) that contain `key`
/// as whole `_` parts, or that `key` contains.
fn named_after<'a>(key: &str, names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    if key.is_empty() {
        return Vec::new();
    }
    names
        .filter(|name| {
            let name = test_key(name);
            contains_parts(name, key) || contains_parts(key, name)
        })
        .collect()
}

/// Whether `big`'s `_` parts contain `small`'s in a row.
fn contains_parts(big: &str, small: &str) -> bool {
    let big: Vec<&str> = big.split('_').collect();
    let small: Vec<&str> = small.split('_').collect();
    big.windows(small.len()).any(|w| w == small.as_slice())
}

/// A script that more than one in this many smoke tests names is wide.
const WIDE_SMOKE: usize = 12;
/// A gdext name that more scripts than this use says nothing.
const WIDE_CALL: usize = 15;
/// Fewer smoke tests than this have no wide script.
const MIN_WIDE_SMOKE: usize = 24;

/// Which tests name an identifier.
struct Naming<'a> {
    tests: &'a BTreeMap<String, BTreeSet<String>>,
    most: usize,
}

enum Named {
    By(Vec<String>),
    /// By so many that it tells nothing.
    Broad,
    Nowhere,
}

impl<'a> Naming<'a> {
    /// More than one in `share` tests is broad (in a suite of some size).
    fn new(tests: &'a BTreeMap<String, BTreeSet<String>>, share: usize) -> Self {
        Self {
            tests,
            most: (tests.len() / share).max(8),
        }
    }

    fn of(&self, name: &str) -> Named {
        let naming = self.tests.iter().filter(|(_, words)| words.contains(name));
        let tests: Vec<String> = naming.map(|(test, _)| test.clone()).collect();
        match tests.len() {
            0 => Named::Nowhere,
            n if n > self.most => Named::Broad,
            _ => Named::By(tests),
        }
    }
}

/// The identifiers in `text`.
fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty() && !w.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_owned)
        .collect()
}

/// The identifiers in Rust code, outside comments and strings: prose would
/// match every test that says "the".
pub fn rust_words(text: &str) -> BTreeSet<String> {
    Source::rust(text).words.into_iter().flatten().collect()
}

/// The identifiers in GDScript code, outside comments and strings.
pub fn script_words(text: &str) -> BTreeSet<String> {
    text.lines().flat_map(|l| words(&script_code(l))).collect()
}

/// A GDScript line without its strings and comment.
fn script_code(line: &str) -> String {
    let mut code = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(_) if c == '\\' => {
                chars.next();
            }
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '#' => break,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                code.push(' ');
            }
            None => code.push(c),
        }
    }
    code
}

/// A source's items and the identifiers on each of its lines.
struct Source {
    items: Vec<Item>,
    words: Vec<BTreeSet<String>>,
}

impl Source {
    fn rust(text: &str) -> Self {
        let mut lexer = Lexer::default();
        Self {
            items: rust_items(text),
            words: text
                .lines()
                .map(|l| words(&lexer.code_chars(l).into_iter().collect::<String>()))
                .collect(),
        }
    }

    fn script(text: &str) -> Self {
        Self {
            items: script_items(text),
            words: text.lines().map(|l| words(&script_code(l))).collect(),
        }
    }

    fn changed(&self, lines: &[u32]) -> (BTreeSet<String>, BTreeSet<String>) {
        changed_names(&self.items, &self.words, lines)
    }

    /// `name`, or when `known` says no to it, what uses it in this source,
    /// step by step up to the first users `known` says yes to; each with why.
    fn reach(&self, name: &str, known: impl Fn(&str) -> bool) -> Vec<(String, String)> {
        if known(name) {
            return vec![(name.to_owned(), format!("names `{name}`"))];
        }
        let mut seen = BTreeSet::from([name.to_owned()]);
        let mut next = vec![name.to_owned()];
        let mut reached = Vec::new();
        while let Some(used) = next.pop() {
            for caller in callers(&self.items, &self.words, &used) {
                if !seen.insert(caller.clone()) {
                    continue;
                }
                if known(&caller) {
                    let why = format!("names `{caller}`, which uses `{name}`");
                    reached.push((caller, why));
                } else {
                    next.push(caller);
                }
            }
        }
        reached
    }
}

/// The top-level items of a GDScript file, each up to its last indented line.
fn script_items(text: &str) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for (line, n) in text.lines().zip(1u32..) {
        if line.starts_with(['\t', ' ', ')', ']', '}']) {
            if let Some(item) = items.last_mut().filter(|_| !line.trim().is_empty()) {
                item.end = n;
            }
            continue;
        }
        let mut rest = line;
        while let Some(after) = rest.strip_prefix('@') {
            // An annotation, with its arguments.
            let end = after.find([' ', '(']).unwrap_or(after.len());
            rest = &after[end..];
            if rest.starts_with('(') {
                rest = rest.find(')').map_or("", |i| &rest[i + 1..]);
            }
            rest = rest.trim_start();
        }
        rest = rest.strip_prefix("static ").unwrap_or(rest);
        let name = ["func ", "var ", "const ", "signal ", "enum ", "class "]
            .iter()
            .find_map(|k| ident(rest.strip_prefix(k)?));
        if let Some(name) = name {
            items.push(Item {
                name,
                start: n,
                end: n,
            });
        }
    }
    items
}

/// A named item of a Rust file and its lines (1-based, inclusive).
#[derive(Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub start: u32,
    pub end: u32,
}

/// The innermost item around each changed line, and the identifiers on
/// changed lines outside every item. Lines in a `tests` or `…_tests` module
/// are its unit tests, which always run.
fn changed_names(
    items: &[Item],
    words: &[BTreeSet<String>],
    changed: &[u32],
) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut names, mut loose) = (BTreeSet::new(), BTreeSet::new());
    for &line in changed {
        let in_tests = items.iter().any(|item| {
            let named = item.name == "tests" || item.name.ends_with("_tests");
            named && item.start <= line && line <= item.end
        });
        if in_tests {
            continue;
        }
        match innermost(items, line) {
            Some(item) => {
                names.insert(item.name.clone());
            }
            None => {
                let words = words.get((line as usize).saturating_sub(1));
                loose.extend(
                    words
                        .into_iter()
                        .flatten()
                        .filter(|w| !is_keyword(w))
                        .cloned(),
                );
            }
        }
    }
    (names, loose)
}

fn innermost(items: &[Item], line: u32) -> Option<&Item> {
    items
        .iter()
        .filter(|item| item.start <= line && line <= item.end)
        .min_by_key(|item| item.end - item.start)
}

/// The innermost items of the lines (outside its own) that name `name`.
fn callers(items: &[Item], words: &[BTreeSet<String>], name: &str) -> BTreeSet<String> {
    let own = items.iter().find(|item| item.name == name);
    words
        .iter()
        .zip(1u32..)
        .filter(|(line, n)| {
            own.is_none_or(|own| *n < own.start || *n > own.end) && line.contains(name)
        })
        .filter_map(|(_, n)| innermost(items, n))
        .map(|item| item.name.clone())
        .filter(|caller| caller != name)
        .collect()
}

fn is_keyword(word: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
        "true", "type", "unsafe", "use", "where", "while", "std", "Some", "None", "Ok", "Err",
        "Option", "Result", "String", "Vec", "derive", "cfg", "test", "allow", "doc",
    ];
    word.len() < 3 || KEYWORDS.contains(&word)
}

/// The items of a Rust file: `fn`, `struct`, `enum`, `trait`, `type`,
/// `const`, `static`, `mod`, `union`, `macro_rules!` and `impl` (named after
/// its type). Braces in strings, chars and comments don't count.
pub fn rust_items(text: &str) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    // (item index, depth at its header, body opened)
    let mut open: Vec<(usize, usize, bool)> = Vec::new();
    let mut depth = 0usize;
    let mut lexer = Lexer::default();
    for (line, n) in text.lines().zip(1u32..) {
        if lexer.is_code() {
            if let Some(name) = item_name(line) {
                items.push(Item {
                    name,
                    start: n,
                    end: n,
                });
                open.push((items.len() - 1, depth, false));
            }
        }
        for c in lexer.code_chars(line) {
            match c {
                '{' => {
                    if let Some(top) = open.last_mut().filter(|t| t.1 == depth) {
                        top.2 = true;
                    }
                    depth += 1;
                }
                '}' => {
                    depth = depth.saturating_sub(1);
                    while let Some(&(i, d, opened)) = open.last() {
                        if d < depth || (d == depth && !opened) {
                            break;
                        }
                        items[i].end = n;
                        open.pop();
                    }
                }
                ';' => {
                    if let Some(&(i, d, false)) = open.last() {
                        if d == depth {
                            items[i].end = n;
                            open.pop();
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let last = u32::try_from(text.lines().count()).unwrap_or(u32::MAX);
    for (i, _, _) in open {
        items[i].end = last;
    }
    items
}

/// The item a line declares, if it starts one.
fn item_name(line: &str) -> Option<String> {
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("pub") {
        rest = after.trim_start();
        if rest.starts_with('(') {
            rest = rest[rest.find(')')? + 1..].trim_start();
        }
    }
    loop {
        let next = ["default ", "async ", "unsafe ", "extern \"C\" ", "extern "]
            .iter()
            .find_map(|p| rest.strip_prefix(p));
        match next {
            Some(after) => rest = after.trim_start(),
            None => break,
        }
    }
    if let Some(after) = rest.strip_prefix("const fn ") {
        return ident(after);
    }
    if let Some(after) = rest.strip_prefix("macro_rules!") {
        return ident(after.trim_start());
    }
    if let Some(after) = rest.strip_prefix("impl") {
        if !after.starts_with([' ', '<']) {
            return None;
        }
        let after = skip_generics(after.trim_start());
        let target = after.split(" for ").nth(1).unwrap_or(after).trim_start();
        let target = target
            .trim_start_matches(['&', '\''])
            .trim_start_matches("dyn ");
        let path = target
            .split(['<', ' ', '{', '('])
            .next()
            .unwrap_or_default();
        return ident(path.rsplit("::").next().unwrap_or(path));
    }
    for keyword in [
        "fn", "struct", "enum", "trait", "type", "const", "static", "mod", "union",
    ] {
        if let Some(after) = rest.strip_prefix(keyword).filter(|a| a.starts_with(' ')) {
            let after = after.trim_start();
            return ident(after.strip_prefix("mut ").unwrap_or(after));
        }
    }
    None
}

fn skip_generics(text: &str) -> &str {
    if !text.starts_with('<') {
        return text;
    }
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return text[i + 1..].trim_start();
                }
            }
            _ => {}
        }
    }
    text
}

fn ident(text: &str) -> Option<String> {
    let name: String = text
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!name.is_empty() && name != "_").then_some(name)
}

/// Where a Rust line scan is, across lines.
#[derive(Default)]
struct Lexer {
    block_comments: usize,
    /// Inside a string; `Some(n)`: a raw string closed by `"` and n `#`.
    string: Option<Option<usize>>,
}

impl Lexer {
    fn is_code(&self) -> bool {
        self.block_comments == 0 && self.string.is_none()
    }

    /// The line's characters outside comments, strings and char literals.
    fn code_chars(&mut self, line: &str) -> Vec<char> {
        let chars: Vec<char> = line.chars().collect();
        let mut code = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let next = chars.get(i + 1).copied();
            if self.block_comments > 0 {
                if c == '*' && next == Some('/') {
                    self.block_comments -= 1;
                    i += 1;
                } else if c == '/' && next == Some('*') {
                    self.block_comments += 1;
                    i += 1;
                }
            } else if let Some(raw) = self.string {
                match (c, raw) {
                    ('\\', None) => i += 1,
                    ('"', None) => self.string = None,
                    ('"', Some(hashes))
                        if chars[i + 1..].iter().take_while(|h| **h == '#').count() >= hashes =>
                    {
                        self.string = None;
                        i += hashes;
                    }
                    _ => {}
                }
            } else if c == '/' && next == Some('/') {
                break;
            } else if c == '/' && next == Some('*') {
                self.block_comments = 1;
                i += 1;
            } else if c == '"' {
                self.string = Some(None);
            } else if c == 'r'
                && matches!(next, Some('"' | '#'))
                && !chars
                    .get(i.wrapping_sub(1))
                    .is_some_and(|p| p.is_alphanumeric() || *p == '_')
            {
                let hashes = chars[i + 1..].iter().take_while(|h| **h == '#').count();
                if chars.get(i + 1 + hashes) == Some(&'"') {
                    self.string = Some(Some(hashes));
                    i += 1 + hashes;
                } else {
                    code.push(c);
                }
            } else if c == '\'' {
                // '{', '\n', '\'' are chars; 'a is a lifetime.
                if next == Some('\\') {
                    let after = chars.get(i + 3..).unwrap_or_default();
                    i += after.iter().position(|q| *q == '\'').map_or(1, |p| p + 3);
                } else if chars.get(i + 2) == Some(&'\'') {
                    i += 2;
                }
            } else {
                code.push(c);
            }
            i += 1;
        }
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let mut p = Project::default();
        for (module, text) in [
            ("merge", "rt.merge_preview(); support::open();"),
            ("content_merge", "rt.merge_preview();"),
            ("changes", "rt.stage(); rt.status();"),
            ("branch_delete", "rt.delete_branch();"),
            ("line_endings", "eol"),
            ("markdown_diffs", ""),
            ("highlight", ""),
            ("syntax_detection", ""),
            ("line_states", ""),
            ("selection", ""),
            ("moves", ""),
            ("shelf_lines", ""),
        ] {
            p.core_tests.insert(module.to_owned(), words(text));
        }
        for (test, text) in [
            ("merge_smoke.gd", "MergeDialog"),
            ("diff_view_smoke.gd", "DiffView session.load_diff"),
            ("compare_smoke.gd", ""),
            ("localization_smoke.gd", ""),
            ("history_smoke.gd", "HistoryView"),
        ] {
            p.smoke_tests.insert(test.to_owned(), words(text));
        }
        for (path, class, text) in [
            (
                "app/merge/merge_dialog.gd",
                Some("MergeDialog"),
                "session.merge_preview()",
            ),
            (
                "ui/diff_view/diff_view.gd",
                Some("DiffView"),
                "session.load_diff()",
            ),
            (
                "app/compare/compare_file_list.gd",
                Some("CompareFileList"),
                "",
            ),
            (
                "app/history/history_view.gd",
                Some("HistoryView"),
                "session.get_rows()",
            ),
        ] {
            p.scripts.push(Script {
                path: format!("godot/{path}"),
                class_name: class.map(str::to_owned),
                words: words(text),
            });
        }
        p
    }

    fn change(path: &str, status: char, lines: &[u32]) -> Change {
        Change {
            path: path.to_owned(),
            status,
            lines: lines.to_vec(),
        }
    }

    fn core_names(s: &Selection) -> Vec<&str> {
        s.core.names.keys().map(String::as_str).collect()
    }

    fn smoke_names(s: &Selection) -> Vec<&str> {
        s.smoke.names.keys().map(String::as_str).collect()
    }

    #[test]
    fn a_feature_file_picks_the_module_named_after_it() {
        let s = select(
            &project(),
            &[change(
                "rust/crates/gitbello-core/src/runtime/branch_delete.rs",
                'M',
                &[3],
            )],
        );
        assert_eq!(core_names(&s), ["branch_delete"]);
        assert!(s.core.all.is_none());
        // core merge.rs also picks the UI's merge test.
        let s = select(
            &project(),
            &[change("rust/crates/gitbello-core/src/merge.rs", 'M', &[3])],
        );
        assert_eq!(core_names(&s), ["content_merge", "merge"]);
        assert_eq!(smoke_names(&s), ["merge_smoke.gd"]);
    }

    #[test]
    fn the_alias_table_beats_the_name_and_covers_folders() {
        let p = project();
        let s = select(
            &p,
            &[
                change("rust/crates/gitbello-core/src/diff/eol.rs", 'M', &[1]),
                change(
                    "rust/crates/gitbello-core/src/diff/markdown/compare.rs",
                    'M',
                    &[1],
                ),
                change(
                    "rust/crates/gitbello-core/src/highlight/languages/zig.rs",
                    'A',
                    &[],
                ),
            ],
        );
        assert_eq!(
            core_names(&s),
            [
                "change_counts",
                "encoding",
                "highlight",
                "line_endings",
                "line_states",
                "markdown_diffs",
                "syntax_detection"
            ]
        );
    }

    #[test]
    fn an_uncovered_file_runs_every_module() {
        let s = select(
            &project(),
            &[change(
                "rust/crates/gitbello-core/src/brand_new.rs",
                '?',
                &[],
            )],
        );
        assert!(s.core.all.as_deref().unwrap().contains("no rule covers it"));
    }

    #[test]
    fn tests_and_shared_test_code() {
        let p = project();
        let s = select(
            &p,
            &[change(
                "rust/crates/gitbello-core/tests/merge.rs",
                'M',
                &[2],
            )],
        );
        assert_eq!(core_names(&s), ["merge"]);
        let s = select(
            &p,
            &[change(
                "rust/crates/gitbello-core/tests/highlight/zig/sample.zig",
                'M',
                &[2],
            )],
        );
        assert_eq!(core_names(&s), ["highlight"]);
        let s = select(
            &p,
            &[change(
                "rust/crates/gitbello-core/tests/support/mod.rs",
                'M',
                &[2],
            )],
        );
        assert!(s.core.all.is_some());
        // A deleted test module whose module is gone: everything.
        let s = select(
            &p,
            &[change("rust/crates/gitbello-core/tests/gone.rs", 'D', &[])],
        );
        assert!(s.core.all.as_deref().unwrap().contains("gone"));
    }

    const HUB: &str = "\
use std::path::Path;

impl Runtime {
    pub fn merge_preview(&self) -> u32 {
        let s = \"}\";
        helper(1)
    }

    pub fn stage(&mut self) {}
}

fn helper(x: u32) -> u32 {
    // a } in a comment
    x + 1
}

fn lonely() {}
";

    fn hub_project() -> Project {
        let mut p = project();
        p.texts.insert(
            "rust/crates/gitbello-core/src/runtime.rs".to_owned(),
            HUB.to_owned(),
        );
        p
    }

    #[test]
    fn items_span_their_bodies() {
        let items = rust_items(HUB);
        let span = |name: &str| {
            let item = items.iter().find(|i| i.name == name).unwrap();
            (item.start, item.end)
        };
        assert_eq!(span("Runtime"), (3, 10));
        assert_eq!(span("merge_preview"), (4, 7));
        assert_eq!(span("stage"), (9, 9));
        assert_eq!(span("helper"), (12, 15));
        assert_eq!(span("lonely"), (17, 17));
    }

    #[test]
    fn item_names_read_headers() {
        for (line, name) in [
            ("pub(crate) async fn run(", Some("run")),
            ("    pub const fn new() -> Self {", Some("new")),
            ("impl<T: Clone> From<T> for Wrapper<T> {", Some("Wrapper")),
            ("impl fmt::Display for GitError {", Some("GitError")),
            ("pub static mut COUNT: u32 = 0;", Some("COUNT")),
            ("macro_rules! ok {", Some("ok")),
            ("let x = 1;", None),
            ("implies(x)", None),
            ("// fn commented() {}", None),
        ] {
            assert_eq!(item_name(line).as_deref(), name, "{line}");
        }
    }

    #[test]
    fn strings_chars_and_raw_strings_hide_braces() {
        let text = "fn a() {\n    let c = '{';\n    let r = r#\"}\n\"}\"#;\n    let l: &'static str = \"\\\"}\";\n}\nfn b() {}\n";
        let items = rust_items(text);
        assert_eq!(
            items[0],
            Item {
                name: "a".into(),
                start: 1,
                end: 6
            }
        );
        assert_eq!(
            items[1],
            Item {
                name: "b".into(),
                start: 7,
                end: 7
            }
        );
    }

    #[test]
    fn a_hub_picks_the_modules_naming_the_changed_item() {
        let s = select(
            &hub_project(),
            &[change(
                "rust/crates/gitbello-core/src/runtime.rs",
                'M',
                &[5],
            )],
        );
        assert_eq!(core_names(&s), ["content_merge", "merge"]);
        assert_eq!(s.core.names["merge"], "names `merge_preview`");
    }

    #[test]
    fn a_helper_picks_through_its_callers_else_everything() {
        let s = select(
            &hub_project(),
            &[change(
                "rust/crates/gitbello-core/src/runtime.rs",
                'M',
                &[14],
            )],
        );
        assert_eq!(core_names(&s), ["content_merge", "merge"]);
        assert!(s.core.names["merge"].contains("uses `helper`"));
        let s = select(
            &hub_project(),
            &[change(
                "rust/crates/gitbello-core/src/runtime.rs",
                'M',
                &[17],
            )],
        );
        assert!(s.core.all.as_deref().unwrap().contains("lonely"));
    }

    #[test]
    fn a_hub_line_outside_items_picks_by_its_identifiers() {
        let mut p = hub_project();
        p.core_tests
            .get_mut("changes")
            .unwrap()
            .insert("Path".to_owned());
        let s = select(
            &p,
            &[change(
                "rust/crates/gitbello-core/src/runtime.rs",
                'M',
                &[1],
            )],
        );
        assert_eq!(core_names(&s), ["changes"]);
        // A deleted hub: everything.
        let s = select(
            &project(),
            &[change("rust/crates/gitbello-core/src/jobs.rs", 'D', &[])],
        );
        assert!(s.core.all.is_some());
    }

    #[test]
    fn scripts_pick_smoke_tests_by_class_stem_then_folder() {
        let s = select(
            &project(),
            &[
                change("godot/app/merge/merge_dialog.tscn", 'M', &[1]),
                change("godot/app/compare/compare_file_list.gd", 'M', &[1]),
            ],
        );
        assert_eq!(smoke_names(&s), ["compare_smoke.gd", "merge_smoke.gd"]);
        assert_eq!(s.smoke.names["compare_smoke.gd"], "named after compare/");
        let s = select(
            &project(),
            &[change("godot/app/feedback/feedback.gd", 'M', &[1])],
        );
        assert!(s.smoke.names.is_empty());
        assert!(s.report[0].ends_with("compile pass only"));
    }

    #[test]
    fn comments_and_strings_are_not_names() {
        let rust = rust_words("// the merge\nlet a = \"text\"; /* its */ run();\n");
        assert_eq!(rust, words("let a run"));
        let script = script_words("var a: int = 1 # the merge\nprint(\"# text\", b)\n");
        assert_eq!(script, words("var a int print b"));
    }

    #[test]
    fn a_line_listing_a_module_picks_nothing_more() {
        let path = "rust/crates/gitbello-core/tests/core.rs";
        let mut p = project();
        p.texts
            .insert(path.to_owned(), "mod merge;\nfn shared() {}\n".to_owned());
        let s = select(&p, &[change(path, 'M', &[1])]);
        assert!(s.core.all.is_none() && s.core.names.is_empty());
        let s = select(&p, &[change(path, 'M', &[1, 2])]);
        assert!(s.core.all.is_some());
    }

    #[test]
    fn a_hub_item_no_test_names_picks_the_sources_using_it() {
        let mut p = hub_project();
        p.core_sources.insert(
            "src/runtime/branch_delete.rs".to_owned(),
            words("lonely().run()"),
        );
        let path = "rust/crates/gitbello-core/src/runtime.rs";
        let s = select(&p, &[change(path, 'M', &[17])]);
        assert_eq!(core_names(&s), ["branch_delete"]);
        assert!(s.core.all.is_none());
        assert!(s.core.names["branch_delete"].contains("uses `lonely`"));
    }

    #[test]
    fn a_hubs_unit_tests_pick_nothing() {
        let mut p = project();
        let path = "rust/crates/gitbello-core/src/runtime.rs";
        let text = "mod tests {\n    fn one() {}\n}\nmod order_tests {\n    fn two() {}\n}\n";
        p.texts.insert(path.to_owned(), text.to_owned());
        let s = select(&p, &[change(path, 'M', &[2, 5])]);
        assert!(s.core.all.is_none() && s.core.names.is_empty());
    }

    #[test]
    fn an_item_nearly_every_module_names_picks_the_broad_ones() {
        let mut p = hub_project();
        for i in 0..20 {
            p.core_tests.insert(format!("m{i}"), words("rt.stage()"));
        }
        p.core_tests.insert("runtime".to_owned(), words("rt"));
        let path = "rust/crates/gitbello-core/src/runtime.rs";
        let s = select(&p, &[change(path, 'M', &[9])]);
        assert_eq!(core_names(&s), ["changes", "runtime"]);
        assert!(s.core.all.is_none());
    }

    /// `wide.gd` with a function a test names, one it calls and one nothing
    /// names, among thirty tests that name its class.
    fn wide_project() -> Project {
        let mut p = project();
        for i in 0..30 {
            p.smoke_tests
                .insert(format!("t{i}_smoke.gd"), words("Wide"));
        }
        p.smoke_tests
            .insert("shell_smoke.gd".to_owned(), words("Wide"));
        p.smoke_tests
            .insert("zoom_smoke.gd".to_owned(), words("Wide zoom_in"));
        p.scripts.push(Script {
            path: "godot/app/main/wide.gd".to_owned(),
            class_name: Some("Wide".to_owned()),
            words: words("session.load_diff"),
        });
        p.texts.insert(
            "godot/app/main/wide.gd".to_owned(),
            "class_name Wide\n\nfunc zoom_in() -> void:\n\t_step()\n\n\nfunc _step() -> void:\n\tpass\n\n\nfunc _quiet() -> void:\n\tpass\n"
                .to_owned(),
        );
        p
    }

    #[test]
    fn a_wide_script_picks_the_shell_and_the_tests_naming_what_changed() {
        let p = wide_project();
        let path = "godot/app/main/wide.gd";
        let s = select(&p, &[change(path, 'M', &[8])]);
        assert_eq!(smoke_names(&s), ["shell_smoke.gd", "zoom_smoke.gd"]);
        assert!(s.smoke.names["zoom_smoke.gd"].contains("uses `_step`"));
        let s = select(&p, &[change(path, 'M', &[12])]);
        assert_eq!(smoke_names(&s), ["shell_smoke.gd"]);
    }

    #[test]
    fn a_gdext_name_every_script_uses_picks_the_shell() {
        let mut p = wide_project();
        for i in 0..20 {
            p.scripts.push(Script {
                path: format!("godot/app/merge/s{i}.gd"),
                class_name: None,
                words: words("session.refresh"),
            });
        }
        let path = "rust/crates/gitbello-gdext/src/repo_session.rs";
        p.texts
            .insert(path.to_owned(), "fn refresh() {\n}\n".to_owned());
        let s = select(&p, &[change(path, 'M', &[1])]);
        assert_eq!(smoke_names(&s), ["shell_smoke.gd"]);
    }

    /// A file open through `FileAccess` can't be replaced on Windows, and
    /// every process started meanwhile inherits the handle: a git started on
    /// a job thread then fails another git's write of it.
    #[test]
    fn smoke_tests_open_repository_files_through_the_core() {
        const OPENS: [&str; 2] = ["FileAccess.open(", "FileAccess.get_file_as_"];
        // The app's own files, and versions in the cache: no git writes them.
        const FINE: [&str; 2] = ["CATALOG", "_last()"];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/tests/smoke");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".gd") {
                continue;
            }
            let text = std::fs::read_to_string(entry.path()).unwrap();
            for (at, line) in text.lines().enumerate() {
                let fine = FINE.iter().any(|name| line.contains(name));
                if !fine && OPENS.iter().any(|open| line.contains(open)) {
                    found.push(format!("{name}:{}", at + 1));
                }
            }
        }
        assert!(
            found.is_empty(),
            "use SmokeTest's read_file and write_file in {found:?}"
        );
    }

    /// Godot 4.7 keeps a bare pointer to a lambda's `self` and reads it when
    /// the queued call runs: with the object freed meanwhile (a view closed,
    /// the app quitting) that is a crash, now and then. A method's queued
    /// call is dropped instead.
    #[test]
    fn deferred_calls_take_methods_not_lambdas() {
        let godot = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot");
        let mut found = Vec::new();
        let mut dirs = vec![godot.join("app"), godot.join("ui"), godot.join("tests")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "gd") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for line in deferred_lambdas(&text) {
                        found.push(format!("{}:{line}", path.display()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "defer a method instead in {found:#?}");
    }

    /// The lines where a script defers a lambda: `(func …).call_deferred(`,
    /// or a `connect(func …)` with `CONNECT_DEFERRED`.
    fn deferred_lambdas(script: &str) -> Vec<usize> {
        let code: String = script.lines().map(|l| script_code(l) + "\n").collect();
        let mut open: Vec<usize> = Vec::new();
        let mut lines = Vec::new();
        for (at, byte) in code.bytes().enumerate() {
            match byte {
                b'(' | b'[' | b'{' => open.push(at),
                b')' | b']' | b'}' => {
                    let Some(start) = open.pop() else { continue };
                    let inside = &code[start + 1..at];
                    if !inside.trim_start().starts_with("func") {
                        continue;
                    }
                    let connects = code[..start].ends_with(".connect");
                    let flags = inside.rsplit(',').next().unwrap_or_default();
                    if code[at + 1..].trim_start().starts_with(".call_deferred")
                        || (connects && flags.contains("CONNECT_DEFERRED") && !flags.contains(')'))
                    {
                        lines.push(code[..start].matches('\n').count() + 1);
                    }
                }
                _ => {}
            }
        }
        lines
    }

    #[test]
    fn deferred_lambdas_are_found() {
        let bad = "a.b.connect(func() -> void:\n\t# note)\n\t(func() -> void:\n\t\tx(\")\")).call_deferred())\n";
        assert_eq!(deferred_lambdas(bad), [3]);
        let bad = "a.connect(func(n: int) -> void:\n\tf(n), CONNECT_DEFERRED)\n";
        assert_eq!(deferred_lambdas(bad), [1]);
        let bad = "a.connect(func() -> void: f(), CONNECT_DEFERRED | CONNECT_ONE_SHOT)\n";
        assert_eq!(deferred_lambdas(bad), [1]);
        let good = "a.connect(func() -> void: f.call_deferred(1))\na.connect(f, CONNECT_DEFERRED)\n\
                    a.connect(func() -> void: b.connect(f, CONNECT_DEFERRED))\n# (func(): f()).call_deferred()\n";
        assert!(deferred_lambdas(good).is_empty());
    }

    #[test]
    fn godot_files_with_fixed_picks() {
        let p = project();
        let s = select(&p, &[change("godot/project.godot", 'M', &[1])]);
        assert!(s.smoke.all.is_some());
        let s = select(&p, &[change("godot/tests/smoke/smoke_test.gd", 'M', &[1])]);
        assert!(s.smoke.all.is_some());
        let s = select(&p, &[change("godot/tests/smoke/merge_smoke.gd", 'M', &[1])]);
        assert_eq!(smoke_names(&s), ["merge_smoke.gd"]);
        let s = select(&p, &[change("godot/localization/gitbello.csv", 'M', &[1])]);
        assert_eq!(smoke_names(&s), ["localization_smoke.gd"]);
        let s = select(&p, &[change("godot/tests/smoke/gone_smoke.gd", 'D', &[])]);
        assert!(s.smoke.names.is_empty() && s.smoke.all.is_none());
    }

    #[test]
    fn a_gdext_hub_picks_the_tests_of_the_scripts_calling_it() {
        let mut p = project();
        let session = "#[godot_api]\nimpl RepoSession {\n    #[func]\n    fn load_diff(&mut self) {\n        todo!()\n    }\n}\n";
        p.texts.insert(
            "rust/crates/gitbello-gdext/src/repo_session.rs".to_owned(),
            session.to_owned(),
        );
        let s = select(
            &p,
            &[change(
                "rust/crates/gitbello-gdext/src/repo_session.rs",
                'M',
                &[5],
            )],
        );
        assert_eq!(smoke_names(&s), ["diff_view_smoke.gd"]);
        assert!(s.core.names.is_empty() && s.core.all.is_none());
    }

    #[test]
    fn workspace_and_cli_files() {
        let p = project();
        let s = select(&p, &[change("rust/Cargo.lock", 'M', &[1])]);
        assert!(s.core.all.is_some() && s.smoke.all.is_some());
        let s = select(
            &p,
            &[change("rust/crates/gitbello-cli/src/fixture.rs", 'M', &[1])],
        );
        assert!(s.smoke.all.is_some() && s.core.all.is_none());
        let s = select(
            &p,
            &[change(
                "rust/crates/gitbello-cli/src/history_fixture.rs",
                'M',
                &[1],
            )],
        );
        assert_eq!(smoke_names(&s), ["history_smoke.gd"]);
        let s = select(&p, &[change("docs/UX.md", 'M', &[1])]);
        assert!(s.core.names.is_empty() && s.smoke.names.is_empty());
    }

    /// Every core source is a hub, has an alias row, or names a module;
    /// every alias target is a module.
    #[test]
    fn every_core_source_has_a_rule() {
        let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/gitbello-core");
        let modules: BTreeSet<String> = std::fs::read_dir(core.join("tests"))
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter_map(|f| f.strip_suffix(".rs").map(str::to_owned))
            .filter(|m| m != "core")
            .collect();
        for (key, targets) in CORE_ALIASES {
            for target in *targets {
                assert!(
                    modules.contains(*target),
                    "alias {key} -> unknown module {target}"
                );
            }
        }
        for hub in CORE_HUBS {
            assert!(core.join(hub).is_file(), "hub {hub} is gone");
        }
        let mut missing = Vec::new();
        let mut stack = vec![core.join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let rel = path
                    .strip_prefix(&core)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let covered = CORE_HUBS.contains(&rel.as_str())
                    || alias(&rel).is_some()
                    || !named_after(file_key(&rel), modules.iter().map(String::as_str)).is_empty();
                if !covered {
                    missing.push(rel);
                }
            }
        }
        assert!(
            missing.is_empty(),
            "add rows to CORE_ALIASES for {missing:?}"
        );
    }
}
