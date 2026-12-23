//! Repositories on SSH hosts for GDScript (docs/SSH.md): Open on SSH
//! host…'s suggestions, paste splitting, check, Trust and folder
//! completion; host chips; Home's Retry and Forward my ssh agent; a tab's
//! connection state; and the stand-in hooks for tests and visual scripts.
//! Conversion and forwarding only; the work is the core runtime's
//! (`gitbello_core::runtime::Runtime::check_ssh` and its neighbours).

use std::path::Path;
use std::time::Duration;

use gitbello_core::runtime::{form_location, host_state, SshOutput};
use gitbello_core::ssh::folder::FolderState;
use gitbello_core::ssh::{self, ConnState, ConnectClass, ConnectError, Host, Location};
use godot::prelude::*;

use crate::app_core::AppCore;
use crate::convert::{gstr, path_str};
use crate::repo_session::RepoSession;
use crate::runtime_cell;

/// A connect error for GDScript: `{class (ConnectClass::name), host,
/// message, key_type and fingerprint (unknown key; fingerprint also for a
/// changed one), version (git too old)}`, or `{}`.
pub fn connect_error_dict(error: Option<&ConnectError>) -> VarDictionary {
    let Some(error) = error else {
        return VarDictionary::new();
    };
    let (key_type, fingerprint, version) = match &error.class {
        ConnectClass::UnknownHostKey {
            key_type,
            fingerprint,
        } => (key_type.clone(), fingerprint.clone(), String::new()),
        ConnectClass::ChangedHostKey { fingerprint } => {
            (String::new(), fingerprint.clone(), String::new())
        }
        ConnectClass::GitTooOld { version } => (String::new(), String::new(), version.to_string()),
        _ => (String::new(), String::new(), String::new()),
    };
    vdict! {
        "class" => &gstr(error.class.name()),
        "host" => &gstr(&error.host),
        "message" => &gstr(&error.message),
        "key_type" => &gstr(&key_type),
        "fingerprint" => &gstr(&fingerprint),
        "version" => &gstr(&version),
    }
}

/// A host's connection state: `{host (as shown), state (not_connected,
/// connected, reconnecting or disconnected), error (connect_error_dict),
/// retry_in (seconds until the next try may connect)}`.
fn state_dict(host: &Host, state: &ConnState) -> VarDictionary {
    let (name, error, retry_in) = match state {
        ConnState::NotConnected => ("not_connected", None, Duration::ZERO),
        ConnState::Connected => ("connected", None, Duration::ZERO),
        ConnState::Reconnecting { error } => ("reconnecting", Some(error), Duration::ZERO),
        ConnState::Disconnected {
            error, retry_in, ..
        } => ("disconnected", Some(error), *retry_in),
    };
    vdict! {
        "host" => &gstr(&host.to_string()),
        "state" => &gstr(name),
        "error" => &connect_error_dict(error),
        "retry_in" => retry_in.as_secs_f64(),
    }
}

fn folder_state_name(state: FolderState) -> &'static str {
    match state {
        FolderState::Missing => "missing",
        FolderState::Empty => "empty",
        FolderState::Taken => "taken",
        FolderState::NotAFolder => "not_a_folder",
        FolderState::Denied => "denied",
    }
}

fn job_id(job: Option<u64>) -> i64 {
    job.and_then(|j| i64::try_from(j).ok()).unwrap_or(-1)
}

#[godot_api(secondary)]
impl AppCore {
    /// What `path` names on an SSH host: `{host (user@host:port as
    /// shown), name (the host name alone), path (the host path), display
    /// (user@host:/path), url}`, or `{}` for a local path.
    #[func]
    fn ssh_location(&self, path: GString) -> VarDictionary {
        let Some(location) = Location::parse(Path::new(&path.to_string())) else {
            return VarDictionary::new();
        };
        vdict! {
            "host" => &gstr(&location.host.to_string()),
            "name" => &gstr(&location.host.name),
            "path" => &gstr(&location.path),
            "display" => &gstr(&location.to_string()),
            "url" => &gstr(&location.url()),
        }
    }

    /// The Host field's suggestions: hosts already in the library, then the
    /// ssh config's and known_hosts' names.
    #[func]
    fn ssh_suggestions(&self) -> PackedStringArray {
        runtime_cell::with(|rt| rt.ssh_suggestions())
            .unwrap_or_default()
            .iter()
            .map(|s| gstr(s))
            .collect()
    }

    /// A pasted `user@host:/path` or `ssh://` URL as `[host, path]`, or
    /// empty when it is neither.
    #[func]
    fn ssh_split_paste(&self, text: GString) -> PackedStringArray {
        ssh::hosts::split_paste(&text.to_string())
            .map(|(host, path)| [gstr(&host), gstr(&path)].into_iter().collect())
            .unwrap_or_default()
    }

    /// The `ssh://` URL of `path` on `host` (a relative path is under the
    /// login's home), or "" when they name none.
    #[func]
    fn ssh_url(&self, host: GString, path: GString) -> GString {
        form_location(&host.to_string(), &path.to_string())
            .map_or_else(GString::new, |location| gstr(&location.url()))
    }

    /// Checks `path` on `host` (Open on SSH host…); the job's end comes as
    /// `repository_job_finished`, its result from `ssh_result`. -1 when the
    /// host or path is not one.
    #[func]
    fn check_ssh(&mut self, host: GString, path: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| rt.check_ssh(&host.to_string(), &path.to_string())).flatten(),
        )
    }

    /// Looks at `path` on `host` for Clone and Scan (`ssh_result`'s
    /// "folder"). -1 when the host or path is not one.
    #[func]
    fn check_ssh_folder(&mut self, host: GString, path: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| rt.check_ssh_folder(&host.to_string(), &path.to_string()))
                .flatten(),
        )
    }

    /// The folder last cloned into on `host` (a host path), or "~".
    #[func]
    fn host_clone_folder(&self, host: GString) -> GString {
        runtime_cell::with(|rt| gstr(&rt.host_clone_folder(&host.to_string())))
            .unwrap_or_else(|| gstr("~"))
    }

    /// Trusts `host`'s key with `fingerprint`; its Home rows are read again
    /// once done. -1 when `host` is not one.
    #[func]
    fn trust_ssh_host(&mut self, host: GString, fingerprint: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| rt.trust_ssh_host(&host.to_string(), &fingerprint.to_string()))
                .flatten(),
        )
    }

    /// Lists the folders of `dir` on `host` for the Path field. -1 when the
    /// host or folder is not one.
    #[func]
    fn ssh_folders(&mut self, host: GString, dir: GString) -> i64 {
        job_id(
            runtime_cell::with(|rt| rt.ssh_folders(&host.to_string(), &dir.to_string())).flatten(),
        )
    }

    /// A finished SSH job's result (once): a check `{kind: "check",
    /// location, connect (connect_error_dict), not_found, root ("" when not
    /// in a repository), branch, error (git_error's dict or {})}`, `{kind:
    /// "folder", location (absolute once the host answered), connect, git
    /// (its version), state (missing, empty, taken, not_a_folder, denied, or
    /// "" when it did not answer)}`, `{kind: "trusted"}` or `{kind:
    /// "folders", dir, folders: [{name, repo}…]}`; `{}` when there is none.
    #[func]
    fn ssh_result(&mut self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        let Some(output) = runtime_cell::with(|rt| rt.take_ssh_output(job)).flatten() else {
            return VarDictionary::new();
        };
        match output {
            SshOutput::Check(check) => vdict! {
                "kind" => "check",
                "location" => &gstr(&check.location),
                "connect" => &connect_error_dict(check.connect_error.as_ref()),
                "not_found" => check.not_found,
                "root" => &check.root.as_deref().map_or_else(GString::new, path_str),
                "branch" => &gstr(check.branch.as_deref().unwrap_or_default()),
                "error" => &check.error.as_ref().map(crate::convert::error_dict).unwrap_or_default(),
            },
            SshOutput::Folder(folder) => vdict! {
                "kind" => "folder",
                "location" => &gstr(&folder.location),
                "connect" => &connect_error_dict(folder.connect_error.as_ref()),
                "git" => &gstr(&folder.git_version.map(|v| v.to_string()).unwrap_or_default()),
                "state" => &gstr(folder.state.map_or("", folder_state_name)),
            },
            SshOutput::Trusted => vdict! { "kind" => "trusted" },
            SshOutput::Folders { dir, folders } => {
                let rows: Array<VarDictionary> = folders
                    .iter()
                    .map(|(name, repo)| vdict! { "name" => &gstr(name), "repo" => *repo })
                    .collect();
                vdict! { "kind" => "folders", "dir" => &gstr(&dir), "folders" => &rows }
            }
        }
    }

    /// Reads again now the Home rows of `host`, skipping its backoff.
    #[func]
    fn retry_ssh_host(&mut self, host: GString) {
        runtime_cell::with(|rt| rt.retry_ssh_host(&host.to_string()));
    }

    /// Whether ssh forwards the local agent to `host`.
    #[func]
    fn forward_agent(&self, host: GString) -> bool {
        runtime_cell::with(|rt| rt.forward_agent(&host.to_string())).unwrap_or(false)
    }

    /// Sets Forward my ssh agent for `host` (saved with the library).
    #[func]
    fn set_forward_agent(&mut self, host: GString, forward: bool) {
        runtime_cell::with(|rt| rt.set_forward_agent(&host.to_string(), forward));
    }

    /// `path`'s host's connection state (see `RepoSession.ssh_state`), or
    /// `{}` for a local path.
    #[func]
    fn ssh_state(&self, path: GString) -> VarDictionary {
        host_state(Path::new(&path.to_string()))
            .map(|(host, state)| state_dict(&host, &state))
            .unwrap_or_default()
    }

    /// Lets hosts named `*.standin` run through the stand-in (tests and
    /// visual scripts; docs/SSH.md).
    #[func]
    fn enable_ssh_stand_in(&self) {
        ssh::enable_stand_in();
    }

    /// Makes stand-in `host` stop answering or answer again (tests and
    /// visual scripts). `restore_settings` puts every one up again.
    #[func]
    fn set_ssh_stand_in_down(&self, host: GString, down: bool) {
        if let Some(host) = Host::parse(&host.to_string()) {
            ssh::set_stand_in_down(&host, down);
        }
    }
}

#[godot_api(secondary)]
impl RepoSession {
    /// Whether the repository is on an SSH host.
    #[func]
    fn is_ssh(&self) -> bool {
        Location::is_ssh(self.key())
    }

    /// The repository's host and its connection state: `{host, state
    /// (not_connected, connected, reconnecting or disconnected), error
    /// ({class, host, message, key_type, fingerprint, version} or {}),
    /// retry_in (seconds)}`, or `{}` for a local repository.
    #[func]
    fn ssh_state(&self) -> VarDictionary {
        host_state(self.key())
            .map(|(host, state)| state_dict(&host, &state))
            .unwrap_or_default()
    }

    /// Lets the next request to the repository's host connect at once
    /// (Retry on the disconnected strip).
    #[func]
    fn retry_ssh(&self) {
        if let Some(location) = Location::parse(self.key()) {
            ssh::retry(&location.host);
        }
    }
}
