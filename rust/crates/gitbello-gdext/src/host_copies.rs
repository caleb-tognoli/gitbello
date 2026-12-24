//! Files on SSH hosts open in apps on this computer, for GDScript
//! (docs/SSH.md, Opening files in apps): the copies with something to send,
//! and what the user decides about them. Conversion and forwarding only; the
//! work is `gitbello_core::runtime`'s (`Runtime::host_copies` and its
//! neighbours).

use std::path::PathBuf;

use gitbello_core::runtime::{CopiesDone, CopyAction, CopyState, HostCopy};
use godot::prelude::*;

use crate::app_core::AppCore;
use crate::convert::{error_dict, gstr};
use crate::repo_session::RepoSession;
use crate::runtime_cell;
use crate::ssh_hosts::connect_error_dict;

fn strings(items: &PackedStringArray) -> Vec<String> {
    items.as_slice().iter().map(ToString::to_string).collect()
}

fn copy_dict(copy: &HostCopy) -> VarDictionary {
    let (state, error) = match &copy.state {
        CopyState::Sending => ("sending", VarDictionary::new()),
        CopyState::Waiting(error) => ("waiting", connect_error_dict(error.as_ref())),
        CopyState::Held => ("held", VarDictionary::new()),
        CopyState::Changed => ("changed", VarDictionary::new()),
        CopyState::Gone => ("gone", VarDictionary::new()),
        CopyState::NoWorktree => ("no_worktree", VarDictionary::new()),
        CopyState::Failed(error) => ("failed", error_dict(error)),
    };
    vdict! {
        "id" => &gstr(&copy.id),
        "name" => &gstr(copy.name()),
        "host" => &gstr(&copy.location.host.to_string()),
        "path" => &gstr(&copy.location.path),
        "state" => &gstr(state),
        "error" => &error,
        "asked" => i64::try_from(copy.asked).unwrap_or(i64::MAX),
    }
}

fn action_name(action: CopyAction) -> &'static str {
    match action {
        CopyAction::Overwrite => "overwrite",
        CopyAction::Recreate => "recreate",
        CopyAction::Discard => "discard",
    }
}

/// `host_copies_done`'s argument: `{action (sent, overwrite, recreate or
/// discard), host, names, undo (-1 for none)}`.
pub fn done_dict(done: &CopiesDone) -> VarDictionary {
    let action = done.action.map_or("sent", action_name);
    let names: PackedStringArray = done.names.iter().map(|name| gstr(name)).collect();
    vdict! {
        "action" => &gstr(action),
        "host" => &gstr(&done.host),
        "names" => &names,
        "undo" => done.undo.and_then(|id| i64::try_from(id).ok()).unwrap_or(-1),
    }
}

#[godot_api(secondary)]
impl AppCore {
    /// The copies of files on SSH hosts that hold something their host does
    /// not have: `{id, name, host (as shown), path (on the host), state
    /// (sending, waiting, held, changed, gone, no_worktree, failed), error
    /// (waiting: connect_error_dict; failed: a git error), asked (goes up
    /// when the user should be told again)}`. `host_copies_changed` follows
    /// each change.
    #[func]
    fn host_copies(&self) -> Array<VarDictionary> {
        runtime_cell::with(|rt| rt.host_copies().map(copy_dict).collect()).unwrap_or_default()
    }

    /// Sends the copies `ids` now: Send, Try again.
    #[func]
    fn send_host_copies(&mut self, ids: PackedStringArray) {
        runtime_cell::with(|rt| rt.send_host_copies(&strings(&ids)));
    }

    /// Writes copy `id` over the host's changed file (`overwrite`), or
    /// creates again the one that is gone. `host_copies_done` follows.
    #[func]
    fn force_host_copy(&mut self, id: GString, overwrite: bool) {
        runtime_cell::with(|rt| rt.force_host_copy(&id.to_string(), overwrite));
    }

    /// Gives up sending what the copies `ids` hold. `host_copies_done`
    /// follows.
    #[func]
    fn discard_host_copies(&mut self, ids: PackedStringArray) {
        runtime_cell::with(|rt| rt.discard_host_copies(&strings(&ids)));
    }

    /// Takes back the Overwrite, Recreate or Discard whose `undo`
    /// `host_copies_done` gave.
    #[func]
    fn undo_host_copies(&mut self, undo: i64) {
        if let Ok(undo) = u64::try_from(undo) {
            runtime_cell::with(|rt| rt.undo_host_copies(undo));
        }
    }

    /// Whether `undo` can still be taken back.
    #[func]
    fn host_copies_undo_live(&self, undo: i64) -> bool {
        u64::try_from(undo).is_ok_and(|undo| {
            runtime_cell::with(|rt| rt.host_copies_undo_live(undo)).unwrap_or(false)
        })
    }
}

#[godot_api(secondary)]
impl RepoSession {
    /// Opens the file at `url` on this worktree's SSH host through a copy on
    /// this computer; `version_ready` follows. Returns its job, or -1.
    #[func]
    fn open_host_file(&self, url: GString) -> i64 {
        let url = PathBuf::from(url.to_string());
        runtime_cell::with(|rt| rt.open_host_file(self.key(), &url))
            .flatten()
            .and_then(|job| i64::try_from(job).ok())
            .unwrap_or(-1)
    }

    /// What `undo_host_copy` would take back: `overwrite`, `recreate` or
    /// `discard`; empty when nothing.
    #[func]
    fn host_copy_undo_kind(&self) -> GString {
        runtime_cell::with(|rt| rt.newest_host_copy_undo(self.key()))
            .flatten()
            .map_or_else(GString::new, |action| gstr(action_name(action)))
    }

    /// Edit → Undo for the newest Overwrite, Recreate or Discard here.
    #[func]
    fn undo_host_copy(&self) {
        runtime_cell::with(|rt| rt.undo_newest_host_copies(self.key()));
    }
}
