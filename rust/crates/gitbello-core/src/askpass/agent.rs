//! Adding a remembered passphrase's key to the running ssh agent
//! (docs/ASKPASS.md): `ssh-add <key>` beside the ssh git uses, answered
//! from memory through the helper. No agent, or another ssh program,
//! and nothing happens.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::broker::{PromptBroker, ScopeInfo, ScopeMode};
use crate::git::{CancelToken, GitRunner};

/// How long one ssh-add may take before it is stopped.
const ADD_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) fn add_keys(broker: &PromptBroker, repo: Option<&Path>, keys: &[String]) {
    let Some(program) = ssh_add_program(broker.runner(), repo) else {
        return;
    };
    let mut done: Vec<&String> = Vec::new();
    for key in keys {
        if done.contains(&key) {
            continue;
        }
        done.push(key);
        let scope = broker.scope(ScopeInfo {
            job: None,
            label: String::new(),
            repo: repo.map(Path::to_path_buf),
            cancel: CancelToken::new(),
            mode: ScopeMode::MemoryOnly,
        });
        let Some(env) = scope.handle().env(|| true) else {
            return;
        };
        let mut cmd = Command::new(&program);
        cmd.arg(key)
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let Ok(mut child) = cmd.spawn() else {
            return;
        };
        let started = Instant::now();
        while matches!(child.try_wait(), Ok(None)) {
            if started.elapsed() > ADD_TIMEOUT {
                let _ = child.kill();
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = child.wait();
    }
}

/// The ssh-add to run: beside the ssh named by `GIT_SSH_COMMAND`,
/// `core.sshCommand` or `GIT_SSH`, else the one git's own ssh comes with.
/// `None` when the ssh is another program (plink, a wrapper).
fn ssh_add_program(runner: Option<&GitRunner>, repo: Option<&Path>) -> Option<PathBuf> {
    let configured = env::var("GIT_SSH_COMMAND")
        .ok()
        .filter(|c| !c.trim().is_empty())
        .or_else(|| {
            let (runner, repo) = (runner?, repo?);
            let out = runner
                .read(repo)
                .args(["config", "--get", "core.sshCommand"])
                .run()
                .ok()?;
            Some(out.stdout_text().trim().to_owned()).filter(|c| !c.is_empty())
        })
        .or_else(|| env::var("GIT_SSH").ok().filter(|c| !c.trim().is_empty()));
    let git = runner.map(GitRunner::executable);
    resolve_ssh_add(configured.as_deref(), git, cfg!(windows))
}

fn resolve_ssh_add(configured: Option<&str>, git: Option<&Path>, windows: bool) -> Option<PathBuf> {
    let exe = if windows { ".exe" } else { "" };
    if let Some(command) = configured {
        let program = first_word(command)?;
        let path = Path::new(&program);
        let stem = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
        if stem != "ssh" {
            return None;
        }
        if path.parent().is_some_and(|p| !p.as_os_str().is_empty()) {
            return Some(path.with_file_name(format!("ssh-add{exe}")));
        }
    }
    // Plain `ssh`: on Windows, Git for Windows runs its own (usr/bin).
    if windows {
        let bundled = git.and_then(|git| {
            git.ancestors()
                .skip(1)
                .take(3)
                .map(|dir| dir.join("usr").join("bin").join("ssh-add.exe"))
                .find(|p| p.is_file()) // fs: local ssh-add executable
        });
        if bundled.is_some() {
            return bundled;
        }
    }
    Some(PathBuf::from(format!("ssh-add{exe}")))
}

/// The program of a shell command: its first word, quotes taken off.
fn first_word(command: &str) -> Option<String> {
    let command = command.trim_start();
    let word = match command.chars().next()? {
        quote @ ('"' | '\'') => command[1..].split(quote).next()?,
        _ => command.split_whitespace().next()?,
    };
    (!word.is_empty()).then(|| word.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_add_sits_beside_the_configured_ssh() {
        let resolve = |c: Option<&str>| resolve_ssh_add(c, None, false);
        assert_eq!(
            resolve(Some("/opt/ssh/bin/ssh -o IdentitiesOnly=yes")),
            Some(PathBuf::from("/opt/ssh/bin/ssh-add"))
        );
        assert_eq!(
            resolve(Some("'/Program Files/ssh/ssh' -v")),
            Some(PathBuf::from("/Program Files/ssh/ssh-add"))
        );
        assert_eq!(
            resolve_ssh_add(Some("\"C:/Windows/System32/OpenSSH/ssh.exe\""), None, true),
            Some(PathBuf::from("C:/Windows/System32/OpenSSH/ssh-add.exe"))
        );
        assert_eq!(resolve(Some("ssh -i k")), Some(PathBuf::from("ssh-add")));
        assert_eq!(resolve(None), Some(PathBuf::from("ssh-add")));
        // Another program: no agent to feed.
        assert_eq!(resolve(Some("plink -batch")), None);
        assert_eq!(resolve(Some("/usr/bin/tortoiseplink")), None);
        assert_eq!(resolve(Some("  ")), None);
    }

    #[test]
    fn git_for_windows_brings_its_own_ssh_add() {
        let root = env::temp_dir().join(format!("gitbello agent ü {}", std::process::id()));
        let bin = root.join("usr").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(root.join("cmd")).unwrap();
        std::fs::write(bin.join("ssh-add.exe"), "").unwrap();
        let git = root.join("cmd").join("git.exe");
        let found = resolve_ssh_add(None, Some(&git), true);
        let mingw = resolve_ssh_add(Some("ssh"), Some(&root.join("mingw64/bin/git.exe")), true);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, Some(bin.join("ssh-add.exe")));
        assert_eq!(mingw, Some(bin.join("ssh-add.exe")));
    }
}
