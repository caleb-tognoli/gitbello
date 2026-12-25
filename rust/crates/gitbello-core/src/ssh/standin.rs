//! The stand-in: hosts named `*.standin` run the SSH protocol through a
//! local `sh` (Git Bash's on Windows), once tests call
//! [`super::enable_stand_in`] or `GITBELLO_SSH_STANDIN=1` is set. A few
//! names fake the connect failures, so the UI's states can be shown and
//! tested without an SSH server:
//!
//! | host | behaves like |
//! |---|---|
//! | `offline.standin` | a host that refuses connections |
//! | `newkey.standin` | an unknown host key (a fixed one) until trusted |
//! | `changed.standin` | a changed host key |
//! | `nokey.standin` | a host that only takes passwords |
//! | `oldgit.standin` | a host whose git is 2.39 |
//!
//! Every other `*.standin` name is a working host. Trusting `newkey` writes
//! to the stand-in's own known_hosts in the temp folder, never the user's.
//! On Windows, host paths are Git Bash paths (`/c/Users/…`).

use std::collections::{HashMap, HashSet};
use std::env;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::known_hosts::{base64_encode, fingerprint};
use super::location::Host;
use super::protocol::REMOTE_COMMAND;
use super::transport::{tool_command, Settings};

/// Turns the stand-in on from the environment; a path value also names
/// the `sh` to use.
pub const ENV: &str = "GITBELLO_SSH_STANDIN";

/// The fake hosts' public key (an ed25519 key blob of fixed bytes).
fn key_blob() -> Vec<u8> {
    let mut blob = Vec::new();
    for part in [&b"ssh-ed25519"[..], &[0x5a; 32][..]] {
        blob.extend_from_slice(&u32::try_from(part.len()).unwrap_or(0).to_be_bytes());
        blob.extend_from_slice(part);
    }
    blob
}

/// The fingerprint `newkey.standin` shows (`SHA256:…`).
pub fn newkey_fingerprint() -> String {
    fingerprint(&key_blob())
}

/// The stand-in's known_hosts (in the temp folder, one per process).
pub fn known_hosts_file() -> PathBuf {
    env::temp_dir()
        .join(format!("gitbello-standin-{}", std::process::id()))
        .join("known_hosts")
}

/// Stand-in hosts made to stop answering (tests and visual scripts: a
/// dropped connection), by [`Host::key`].
fn down() -> &'static Mutex<HashSet<String>> {
    static DOWN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    DOWN.get_or_init(Mutex::default)
}

/// Makes stand-in `host` refuse connections (`down`) or answer again.
pub fn set_down(host: &Host, is_down: bool) {
    let mut set = down().lock().unwrap_or_else(PoisonError::into_inner);
    if is_down {
        set.insert(host.key());
    } else {
        set.remove(&host.key());
    }
}

/// Puts every stand-in host up again; returns the keys of those that were
/// down.
pub fn clear_down() -> Vec<String> {
    down()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain()
        .collect()
}

/// Whether stand-in `host` was made to stop answering.
pub fn is_down(host: &Host) -> bool {
    down()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&host.key())
}

/// The requests of the stand-in hosts being recorded, by [`Host::key`].
fn recorded() -> &'static Mutex<HashMap<String, Vec<String>>> {
    static RECORDED: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    RECORDED.get_or_init(Mutex::default)
}

/// Notes a request to stand-in `host` when it is recorded.
pub fn note(host: &Host, code: &str) {
    let mut all = recorded().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(requests) = all.get_mut(&host.key()) {
        requests.push(code.to_owned());
    }
}

/// The requests to stand-in `host` since the last call; it is recorded from
/// the first on.
pub fn take_requests(host: &Host) -> Vec<String> {
    let mut all = recorded().lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::take(all.entry(host.key()).or_default())
}

fn fake(host: &Host) -> String {
    let name = host.name.to_lowercase();
    name.trim_end_matches(".standin").to_owned()
}

fn newkey_line() -> String {
    format!("newkey.standin ssh-ed25519 {}", base64_encode(&key_blob()))
}

fn newkey_trusted() -> bool {
    std::fs::read_to_string(known_hosts_file())
        .is_ok_and(|text| text.lines().any(|l| l.trim() == newkey_line()))
}

/// Whether `host` is the stand-in's old-git host.
pub fn has_old_git(host: &Host) -> bool {
    fake(host) == "oldgit"
}

/// The local `sh`: `GITBELLO_SSH_STANDIN` when it names a file, Git
/// Bash's on Windows, `/bin/sh` elsewhere.
pub fn shell() -> io::Result<PathBuf> {
    if let Some(value) = env::var_os(ENV) {
        let path = PathBuf::from(&value);
        if path.is_file() {
            return Ok(path);
        }
    }
    if !cfg!(windows) {
        return Ok(PathBuf::from("/bin/sh"));
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        if dir.join("git.exe").is_file() {
            roots.extend(dir.ancestors().skip(1).take(2).map(PathBuf::from));
        }
    }
    for (var, sub) in [("ProgramFiles", "Git"), ("LOCALAPPDATA", "Programs/Git")] {
        if let Some(base) = env::var_os(var) {
            roots.push(PathBuf::from(base).join(sub));
        }
    }
    roots
        .iter()
        .flat_map(|root| [root.join(r"usr\bin\sh.exe"), root.join(r"bin\sh.exe")])
        .find(|sh| sh.is_file())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no sh for the SSH stand-in"))
}

/// The session process for a stand-in host: the protocol through a local
/// `sh`, or for a failing fake host a `sh` that prints what ssh would and
/// exits 255.
pub fn session_command(host: &Host, settings: &Settings) -> io::Result<Command> {
    let failure = match fake(host).as_str() {
        _ if is_down(host) => Some(format!(
            "ssh: connect to host {} port 22: Connection refused",
            host.name
        )),
        "offline" => Some(format!(
            "ssh: connect to host {} port 22: Connection refused",
            host.name
        )),
        "nokey" => Some(format!(
            "{}@{}: Permission denied (keyboard-interactive,password).",
            host.user.as_deref().unwrap_or("me"),
            host.name
        )),
        "changed" => Some(changed_warning(host)),
        "newkey" if !newkey_trusted() => Some(format!(
            "No ED25519 host key is known for {} and you have requested strict checking.\nHost key verification failed.",
            host.name
        )),
        _ => None,
    };
    let mut cmd = tool_command(&shell()?, settings);
    match failure {
        Some(text) => {
            cmd.arg("-c")
                .arg(r#"printf '%s\n' "$1" >&2; exit 255"#)
                .arg("standin")
                .arg(text);
        }
        None => {
            // The login shell's command: `sh -c '…'`, run by this `sh`.
            cmd.arg("-c").arg(REMOTE_COMMAND);
            // Git Bash turns `/c/…` arguments into `C:/…` for git.exe.
            cmd.env_remove("MSYS_NO_PATHCONV");
        }
    }
    Ok(cmd)
}

fn changed_warning(host: &Host) -> String {
    let mut other = key_blob();
    if let Some(last) = other.last_mut() {
        *last = 0x5b;
    }
    format!(
        "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
         @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
         @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
         IT IS POSSIBLE THAT SOMEONE IS DOING SOMETHING NASTY!\n\
         The fingerprint for the ED25519 key sent by the remote host is\n\
         {}.\n\
         Host key for {} has changed and you have requested strict checking.\n\
         Host key verification failed.",
        fingerprint(&other),
        host.name
    )
}

/// What `ssh -v` would print at a stand-in host's key check.
pub fn probe(host: &Host) -> String {
    match fake(host).as_str() {
        "newkey" if !newkey_trusted() => format!(
            "debug1: Connecting to {0} port 22.\ndebug1: Server host key: ssh-ed25519 {1}\nNo ED25519 host key is known for {0} and you have requested strict checking.\nHost key verification failed.\n",
            host.name,
            newkey_fingerprint()
        ),
        "changed" => changed_warning(host),
        _ => String::new(),
    }
}

/// What `ssh -G` would print for a stand-in host.
pub fn config(host: &Host) -> String {
    format!(
        "hostname {}\nport 22\nuserknownhostsfile {}\nhashknownhosts no\n",
        host.name.to_lowercase(),
        known_hosts_file().display()
    )
}

/// The known_hosts line a stand-in host's offered key makes.
pub fn offered_keys(host: &Host) -> String {
    format!(
        "{} ssh-ed25519 {}\n",
        host.name.to_lowercase(),
        base64_encode(&key_blob())
    )
}
