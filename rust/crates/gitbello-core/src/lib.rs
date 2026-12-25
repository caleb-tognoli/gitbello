//! gitbello core.
//!
//! All git logic, parsing, models, graph layout, watching and job scheduling
//! live here. This crate must never depend on Godot.

pub mod absorb;
pub mod action_log;
pub mod activity;
pub mod apply_patch;
pub mod askpass;
pub mod avatars;
pub mod backend;
pub mod blame;
pub mod blame_skips;
pub mod changes;
pub mod code_intel;
pub mod commit_groups;
pub mod commit_message;
pub mod compare;
pub mod config;
pub mod diff;
pub mod draft;
pub mod file_history;
pub mod file_tree;
pub mod files;
pub mod files_view;
pub mod folded;
pub mod fuzzy;
pub mod git;
pub mod graph;
pub mod highlight;
pub mod history_edit;
pub mod host_copies;
pub mod identity;
pub mod ignore;
pub mod in_use;
pub mod jobs;
pub mod jumps;
pub mod launch;
pub mod library;
pub mod line_log;
pub mod line_merge;
pub mod merge;
pub mod message_links;
pub mod metered;
pub mod moves;
pub mod new_repo;

pub mod open_request;
pub mod open_with;
pub mod oplog;
pub mod ops;
pub mod palette;
pub mod patch;
pub mod path_log;
pub mod paths;
pub mod png;
pub mod profiles;
pub mod range_diff;
pub mod remote_fs;
pub mod repo;
pub mod reset;
pub mod restack;
pub mod runtime;
pub mod scan;
pub mod search;
pub mod search_files;
pub mod sidebar;
pub mod single_instance;
pub mod ssh;
pub mod stack;
pub mod ui_state;
pub mod undo_order;
pub mod watch;
pub mod web_links;
pub mod window_caption;
pub mod worktree_setup;
pub mod worktrees;

/// Version of the core crate, as reported to the UI and CLI.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Short greeting used by the hello-world path through gdext.
pub fn greeting(name: &str) -> String {
    format!("Hello, {name}, from gitbello-core {VERSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }

    #[test]
    fn greeting_includes_name_and_version() {
        let text = greeting("Godot");
        assert!(text.contains("Godot"));
        assert!(text.contains(VERSION));
    }
}
