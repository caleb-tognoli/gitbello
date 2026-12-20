//! Starting the processes that reach a host: `ssh` itself, or the stand-in
//! (a local `sh` speaking the same protocol, for tests and screenshots).

use std::env;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use super::location::Host;
use super::protocol::REMOTE_COMMAND;
use super::standin;

/// How gitbello runs ssh. The defaults suit the app; tests point it at a
/// scratch config (`-F`) or another ssh.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// The ssh executable; `None` for the system's (System32's OpenSSH on
    /// Windows, `ssh` on `PATH` elsewhere). ssh-keygen is
    /// taken from the same folder.
    pub ssh: Option<PathBuf>,
    /// Arguments before every ssh call's own (`-F <config>`).
    pub args: Vec<OsString>,
    /// Extra environment for every ssh process (`SSH_AUTH_SOCK`).
    pub env: Vec<(OsString, OsString)>,
}

/// Per-host choices the library keeps (docs/SSH.md).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HostConfig {
    /// Forward the local ssh agent, so git on the host can use the user's
    /// own keys (for trusted hosts only).
    pub forward_agent: bool,
}

/// Seconds between keep-alive probes, and how many may go unanswered.
const SERVER_ALIVE: (u32, u32) = (15, 3);

static STAND_IN: AtomicBool = AtomicBool::new(false);

/// Lets hosts named `*.standin` run through the stand-in. Without this (or
/// `GITBELLO_SSH_STANDIN=1`) they are ordinary host names.
pub fn enable_stand_in() {
    STAND_IN.store(true, Ordering::Release);
}

/// Whether `host` runs through the stand-in.
pub fn is_stand_in(host: &Host) -> bool {
    host.name.to_lowercase().ends_with(".standin") && stand_in_enabled()
}

fn stand_in_enabled() -> bool {
    static FROM_ENV: OnceLock<bool> = OnceLock::new();
    STAND_IN.load(Ordering::Acquire)
        || *FROM_ENV
            .get_or_init(|| env::var_os(standin::ENV).is_some_and(|v| !v.is_empty() && v != "0"))
}

/// The ssh executable `settings` names.
pub fn ssh_executable(settings: &Settings) -> PathBuf {
    if let Some(ssh) = &settings.ssh {
        return ssh.clone();
    }
    if cfg!(windows) {
        let root = env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
        let system = PathBuf::from(root).join(r"System32\OpenSSH\ssh.exe");
        if system.is_file() {
            return system;
        }
    }
    PathBuf::from("ssh")
}

/// `tool` (`ssh-keygen`) beside the ssh executable.
pub fn sibling_tool(settings: &Settings, tool: &str) -> PathBuf {
    let ssh = ssh_executable(settings);
    let name = format!("{tool}{}", env::consts::EXE_SUFFIX);
    match ssh.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

/// A command for an ssh tool with gitbello's process flags and `settings`'
/// environment.
pub fn tool_command(program: &Path, settings: &Settings) -> Command {
    let mut cmd = Command::new(program);
    cmd.envs(settings.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// ssh's options for `host`, before the destination.
fn ssh_args(host: &Host, settings: &Settings, timeout: Duration) -> Vec<OsString> {
    let mut args: Vec<OsString> = settings.args.clone();
    let timeout = timeout.as_secs().max(1);
    for option in [
        "BatchMode=yes".to_owned(),
        format!("ConnectTimeout={timeout}"),
        format!("ServerAliveInterval={}", SERVER_ALIVE.0),
        format!("ServerAliveCountMax={}", SERVER_ALIVE.1),
    ] {
        args.push("-o".into());
        args.push(option.into());
    }
    if let Some(port) = host.port {
        args.push("-p".into());
        args.push(port.to_string().into());
    }
    if let Some(user) = &host.user {
        args.push("-l".into());
        args.push(user.into());
    }
    args
}

/// Starts a session process for `host`: `ssh … host <REMOTE_COMMAND>`, or
/// the stand-in's `sh`. Its stdin, stdout and stderr are piped.
pub fn spawn_session(
    host: &Host,
    settings: &Settings,
    config: HostConfig,
    timeout: Duration,
) -> io::Result<Child> {
    let mut cmd = if is_stand_in(host) {
        standin::session_command(host, settings)?
    } else {
        let mut cmd = tool_command(&ssh_executable(settings), settings);
        cmd.args(ssh_args(host, settings, timeout))
            .arg("-T")
            .arg("-o")
            .arg(format!(
                "ForwardAgent={}",
                if config.forward_agent { "yes" } else { "no" }
            ))
            .arg(&host.name)
            .arg(REMOTE_COMMAND);
        cmd
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// What `ssh -v` prints connecting to `host` with strict host key checking
/// (it stops at an unknown or changed key, before logging in): the source
/// of the key's fingerprint.
pub fn probe_host_key(host: &Host, settings: &Settings, timeout: Duration) -> String {
    if is_stand_in(host) {
        return standin::probe(host);
    }
    let mut cmd = tool_command(&ssh_executable(settings), settings);
    cmd.args(ssh_args(host, settings, timeout))
        .args(["-v", "-T", "-o", "StrictHostKeyChecking=yes"])
        .arg(&host.name)
        .arg("exit");
    output_text(cmd.output()).1
}

/// `ssh -G host`: the options ssh would use (lowercase keys, one per line).
pub fn ssh_config(host: &Host, settings: &Settings) -> io::Result<String> {
    if is_stand_in(host) {
        return Ok(standin::config(host));
    }
    let mut cmd = tool_command(&ssh_executable(settings), settings);
    cmd.args(&settings.args).arg("-G");
    if let Some(port) = host.port {
        cmd.arg("-p").arg(port.to_string());
    }
    if let Some(user) = &host.user {
        cmd.arg("-l").arg(user);
    }
    cmd.arg(&host.name);
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The host keys `host` offers, as known_hosts lines (`host type base64`):
/// ssh connects with an empty scratch known_hosts and
/// `StrictHostKeyChecking=accept-new`, so it writes the key it negotiated
/// there before it logs in (or fails to). Unlike ssh-keyscan, this takes the
/// same key exchange and host key choice as a real connection.
pub fn offered_keys(host: &Host, settings: &Settings, timeout: Duration) -> io::Result<String> {
    if is_stand_in(host) {
        return Ok(standin::offered_keys(host));
    }
    let dir = scratch_dir("keys")?;
    let file = dir.join("known_hosts");
    let option_path = |p: &Path| format!("\"{}\"", p.to_string_lossy().replace('\\', "/"));
    let mut cmd = tool_command(&ssh_executable(settings), settings);
    cmd.args(ssh_args(host, settings, timeout)).arg("-T");
    for option in [
        format!("UserKnownHostsFile={}", option_path(&file)),
        format!("GlobalKnownHostsFile={}", option_path(&dir.join("global"))),
        "StrictHostKeyChecking=accept-new".to_owned(),
        "HashKnownHosts=no".to_owned(),
        "UpdateHostKeys=no".to_owned(),
        "CheckHostIP=no".to_owned(),
        "ForwardAgent=no".to_owned(),
    ] {
        cmd.arg("-o").arg(option);
    }
    cmd.arg(&host.name).arg("exit");
    let (_, stderr) = output_text(cmd.output());
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    if text.trim().is_empty() {
        return Err(io::Error::other(stderr.trim().to_owned()));
    }
    Ok(text)
}

/// A new empty folder under the temp dir for one call's scratch files.
fn scratch_dir(what: &str) -> io::Result<PathBuf> {
    let dir = env::temp_dir().join(format!(
        "gitbello-{what}-{}-{}",
        std::process::id(),
        super::protocol::new_mark()
    ));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// A known_hosts line with its host part hashed, as ssh-keygen -H writes it.
pub fn hash_line(line: &str, settings: &Settings) -> io::Result<String> {
    let dir = scratch_dir("hash")?;
    let file = dir.join("known_hosts");
    std::fs::write(&file, format!("{line}\n"))?;
    let output = tool_command(&sibling_tool(settings, "ssh-keygen"), settings)
        .arg("-H")
        .arg("-f")
        .arg(&file)
        .output();
    let hashed = std::fs::read_to_string(&file);
    let _ = std::fs::remove_dir_all(&dir);
    let output = output?;
    let hashed = hashed?;
    let line = hashed.lines().find(|l| l.starts_with("|1|"));
    match line {
        Some(line) if output.status.success() => Ok(line.to_owned()),
        _ => Err(io::Error::other(format!(
            "ssh-keygen -H failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

/// Exit success and stderr text of a finished tool.
fn output_text(output: io::Result<Output>) -> (bool, String) {
    match output {
        Ok(out) => (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        Err(err) => (false, err.to_string()),
    }
}
