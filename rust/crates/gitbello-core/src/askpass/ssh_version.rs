//! Whether the ssh git runs may ask through gitbello's helper.
//!
//! OpenSSH 8.4 and later put `(user@host) ` before a server's
//! keyboard-interactive prompt, so the broker can tell a server's text from
//! git's and ssh's own prompts. Before 8.4 the server's text reaches
//! `SSH_ASKPASS` as it was sent: a server could write
//! `Password for 'https://github.com': ` and get a remembered token back.
//! Runs whose ssh is older (or whose version can't be read) therefore get
//! no `SSH_ASKPASS`: ssh prompts there need ssh-agent, git's own prompts
//! still come through `GIT_ASKPASS`.

use std::collections::HashMap;
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::git::GitRunner;

/// The first OpenSSH that names the account before a server's prompt.
const PREFIXED_SINCE: (u32, u32) = (8, 4);
/// How long `ssh -V` may take before the ssh counts as unreadable.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// The ssh git runs in `repo`, as git picks it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SshCommand {
    /// `GIT_SSH_COMMAND` or `core.sshCommand`: run by a shell.
    Shell(String),
    /// `GIT_SSH`: a program run as is.
    Program(String),
    /// Neither: `ssh` (on Windows, the one Git for Windows comes with).
    Default,
}

/// Whether runs in `repo` may give ssh the helper: its ssh is OpenSSH 8.4
/// or later. Reads `core.sshCommand` (outside any prompt scope) and runs
/// `ssh -V` once per ssh command.
pub(crate) fn ssh_may_ask(runner: &GitRunner, repo: &Path) -> bool {
    let command = ssh_command(runner, repo);
    let git = runner.executable().to_path_buf();
    static SEEN: OnceLock<Mutex<HashMap<(SshCommand, PathBuf), bool>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Mutex::default);
    let key = (command, git);
    if let Some(&known) = seen
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
    {
        return known;
    }
    let ok = version_line(&key.0, &key.1).is_some_and(|line| prefixes_prompts(&line));
    seen.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, ok);
    ok
}

fn ssh_command(runner: &GitRunner, repo: &Path) -> SshCommand {
    let set = |name: &str| env::var(name).ok().filter(|v| !v.trim().is_empty());
    if let Some(command) = set("GIT_SSH_COMMAND") {
        return SshCommand::Shell(command);
    }
    // The read must not ask for the environment it is deciding.
    let configured = {
        let _outside = super::broker::leave_scope();
        runner
            .read(repo)
            .args(["config", "--get", "core.sshCommand"])
            .run()
            .ok()
            .map(|out| out.stdout_text().trim().to_owned())
            .filter(|c| !c.is_empty())
    };
    if let Some(command) = configured {
        return SshCommand::Shell(command);
    }
    match set("GIT_SSH") {
        Some(program) => SshCommand::Program(program),
        None => SshCommand::Default,
    }
}

/// What `ssh -V` prints for `command`, or `None` when it can't be run.
fn version_line(command: &SshCommand, git: &Path) -> Option<String> {
    let mut cmd = match command {
        SshCommand::Shell(line) => {
            let mut cmd = Command::new(shell(git)?);
            cmd.arg("-c").arg(format!("{line} -V"));
            cmd
        }
        SshCommand::Program(program) => {
            let mut cmd = Command::new(program);
            cmd.arg("-V");
            cmd
        }
        SshCommand::Default => {
            let mut cmd = Command::new(bundled(git, "ssh").unwrap_or_else(|| PathBuf::from("ssh")));
            cmd.arg("-V");
            cmd
        }
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    let (mut out, mut err) = (child.stdout.take()?, child.stderr.take()?);
    let reader = thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        text
    });
    let mut text = String::new();
    let started = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if started.elapsed() > VERSION_TIMEOUT {
            let _ = child.kill();
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = child.wait();
    let _ = err.read_to_string(&mut text);
    text.push_str(&reader.join().unwrap_or_default());
    Some(text)
}

/// The shell git runs ssh commands with: Git for Windows' own on Windows.
fn shell(git: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        bundled(git, "sh")
    } else {
        Some(PathBuf::from("sh"))
    }
}

/// `name` from Git for Windows' `usr/bin` (or `bin`) beside `git`; `None`
/// elsewhere.
fn bundled(git: &Path, name: &str) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    git.ancestors().skip(1).take(3).find_map(|dir| {
        [dir.join("usr").join("bin"), dir.join("bin")]
            .into_iter()
            .map(|bin| bin.join(format!("{name}.exe")))
            .find(|p| p.is_file()) // fs: local ssh executable
    })
}

/// Whether `ssh -V`'s output names OpenSSH 8.4 or later.
fn prefixes_prompts(line: &str) -> bool {
    openssh_version(line).is_some_and(|version| version >= PREFIXED_SINCE)
}

/// OpenSSH's major and minor version in `ssh -V`'s output
/// (`OpenSSH_9.6p1, …`, `OpenSSH_for_Windows_8.1p1, …`).
fn openssh_version(text: &str) -> Option<(u32, u32)> {
    let start = text.find("OpenSSH_")? + "OpenSSH_".len();
    let rest = &text[start..];
    let rest = rest.strip_prefix("for_Windows_").unwrap_or(rest);
    let digits = |s: &str| -> Option<(u32, usize)> {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        Some((s[..end].parse().ok()?, end))
    };
    let (major, end) = digits(rest)?;
    let rest = rest[end..].strip_prefix('.')?;
    let (minor, _) = digits(rest)?;
    Some((major, minor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_openssh_versions_and_asks_only_from_8_4() {
        let cases = [
            (
                "OpenSSH_8.0p1, OpenSSL 1.1.1k  FIPS 25 Mar 2021",
                Some((8, 0)),
                false,
            ),
            (
                "OpenSSH_8.2p1 Ubuntu-4ubuntu0.11, OpenSSL 1.1.1f  31 Mar 2020",
                Some((8, 2)),
                false,
            ),
            (
                "OpenSSH_7.4p1, OpenSSL 1.0.2k-fips  26 Jan 2017",
                Some((7, 4)),
                false,
            ),
            (
                "OpenSSH_8.4p1 Debian-5+deb11u3, OpenSSL 1.1.1w  11 Sep 2023",
                Some((8, 4)),
                true,
            ),
            (
                "OpenSSH_9.6p1 Ubuntu-3ubuntu13.5, OpenSSL 3.0.13 30 Jan 2024",
                Some((9, 6)),
                true,
            ),
            (
                "OpenSSH_10.0p2, OpenSSL 3.5.0 8 Apr 2025",
                Some((10, 0)),
                true,
            ),
            // Git for Windows' own ssh.
            (
                "OpenSSH_9.9p1, OpenSSL 3.2.3 3 Sep 2024\n",
                Some((9, 9)),
                true,
            ),
            // Windows' own (System32).
            (
                "OpenSSH_for_Windows_8.1p1, LibreSSL 3.0.2",
                Some((8, 1)),
                false,
            ),
            (
                "OpenSSH_for_Windows_9.5p1, LibreSSL 3.8.2",
                Some((9, 5)),
                true,
            ),
            // Not OpenSSH, or nothing readable: no helper for ssh.
            ("plink: unknown option \"-V\"", None, false),
            ("sh: ssh: command not found", None, false),
            ("OpenSSH_", None, false),
            ("OpenSSH_9", None, false),
            ("", None, false),
        ];
        for (line, version, ok) in cases {
            assert_eq!(openssh_version(line), version, "{line}");
            assert_eq!(prefixes_prompts(line), ok, "{line}");
        }
    }
}
