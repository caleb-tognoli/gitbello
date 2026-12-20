//! "Open terminal here" (ARCHITECTURE §3.8): user command
//! templates such as `wt -d {path}`, split into arguments and started without
//! a shell, in the folder they open. A folder on an SSH host opens a local
//! terminal running ssh into it ([`launch_ssh_terminal`], docs/SSH.md).

use std::env;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use thiserror::Error;

use crate::ssh::{quote_path, Location};

#[derive(Debug, Error)]
pub enum LaunchError {
    #[error("the command is empty")]
    Empty,
    #[error("unmatched quote in `{0}`")]
    UnmatchedQuote(String),
    #[error("`{0}` was not found; check the command in the settings")]
    NotFound(String),
    #[error("no terminal program found; set `terminal_command` in the settings")]
    NoTerminal,
    #[error("cannot start `{program}`: {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
}

/// Splits `template` into arguments (whitespace separates them; `"..."` or
/// `'...'` keep spaces) and replaces `{path}` in each with `path`. Paths are
/// substituted after splitting, so they never need quoting.
pub fn expand(template: &str, path: &Path) -> Result<Vec<String>, LaunchError> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut quote: Option<char> = None;
    for c in template.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_arg = true;
            }
            None if c.is_whitespace() => {
                if in_arg {
                    args.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            None => {
                current.push(c);
                in_arg = true;
            }
        }
    }
    if quote.is_some() {
        return Err(LaunchError::UnmatchedQuote(template.to_owned()));
    }
    if in_arg {
        args.push(current);
    }
    if args.is_empty() {
        return Err(LaunchError::Empty);
    }
    let path = path.to_string_lossy();
    Ok(args
        .into_iter()
        .map(|a| a.replace("{path}", &path))
        .collect())
}

/// Starts terminal `template` for `dir` (also its working directory) and
/// returns without waiting for it. A console shell gets a new console.
pub fn launch(template: &str, dir: &Path) -> Result<(), LaunchError> {
    let args = expand(template, dir)?;
    spawn(&args, Some(dir))
}

/// What a terminal runs to open a shell in `location` on its host:
/// `ssh -t [-p port] [-l user] host 'cd <path> && exec "$SHELL" -l'`, with
/// the host's agent forwarding. Built from the parsed location only: a
/// host or user can never read as an ssh option (see `ssh::Host::parse`).
pub fn ssh_terminal_args(ssh: &Path, location: &Location, forward_agent: bool) -> Vec<String> {
    let mut args = vec![
        ssh.to_string_lossy().into_owned(),
        "-t".to_owned(),
        "-o".to_owned(),
        format!("ForwardAgent={}", if forward_agent { "yes" } else { "no" }),
    ];
    if let Some(port) = location.host.port {
        args.extend(["-p".to_owned(), port.to_string()]);
    }
    if let Some(user) = &location.host.user {
        args.extend(["-l".to_owned(), user.clone()]);
    }
    args.push(location.host.name.clone());
    args.push(format!(
        r#"cd {} && exec "${{SHELL:-sh}}" -l"#,
        quote_path(&location.path)
    ));
    args
}

/// Expands a terminal template that names `{command}` for an SSH folder:
/// a `{command}` argument of its own becomes `command`'s arguments, one
/// inside a longer argument becomes `command` as one sh line. `None` when
/// the template has no `{command}` (the platform's terminal is used).
pub fn expand_command(
    template: &str,
    command: &[String],
) -> Result<Option<Vec<String>>, LaunchError> {
    if !template.contains("{command}") {
        return Ok(None);
    }
    let line = command
        .iter()
        .map(|a| crate::ssh::quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = Vec::new();
    for arg in expand(template, Path::new(""))? {
        if arg == "{command}" {
            out.extend(command.iter().cloned());
        } else {
            out.push(arg.replace("{command}", &line));
        }
    }
    Ok(Some(out))
}

/// The platform's terminal running `command` (ssh's arguments): Windows
/// Terminal, else a console of its own; Terminal.app through a `.command`
/// script; the first Linux terminal found, each with its own flag.
pub fn platform_command(command: &[String]) -> Result<Vec<String>, LaunchError> {
    if cfg!(windows) {
        if find_program("wt").is_some() {
            // wt reads `;` as its own separator between tabs.
            let mut out = vec!["wt".to_owned(), "--".to_owned()];
            out.extend(command.iter().map(|a| a.replace(';', r"\;")));
            return Ok(out);
        }
        return Ok(command.to_vec());
    }
    if cfg!(target_os = "macos") {
        let script = env::temp_dir().join(format!("gitbello-ssh-{}.command", std::process::id()));
        let line = command
            .iter()
            .map(|a| crate::ssh::quote(a))
            .collect::<Vec<_>>()
            .join(" ");
        std::fs::write(&script, format!("#!/bin/sh\nexec {line}\n")).map_err(|source| {
            LaunchError::Spawn {
                program: script.display().to_string(),
                source,
            }
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700));
        }
        return Ok(vec![
            "open".to_owned(),
            "-a".to_owned(),
            "Terminal".to_owned(),
            script.to_string_lossy().into_owned(),
        ]);
    }
    let terminal = default_terminal().ok_or(LaunchError::NoTerminal)?;
    let mut out = vec![terminal.clone()];
    match terminal.as_str() {
        "gnome-terminal" => out.push("--".to_owned()),
        "xfce4-terminal" => out.push("-x".to_owned()),
        "kitty" => {}
        _ => out.push("-e".to_owned()),
    }
    out.extend(command.iter().cloned());
    Ok(out)
}

/// Opens a local terminal with a shell in `location` on its host: the
/// configured template when it names `{command}`, else the platform's
/// terminal.
pub fn launch_ssh_terminal(
    template: Option<&str>,
    location: &Location,
    forward_agent: bool,
) -> Result<(), LaunchError> {
    let command = ssh_terminal_args(&crate::ssh::program(), location, forward_agent);
    let args = match template.map(|t| expand_command(t, &command)).transpose()? {
        Some(Some(args)) => args,
        _ => platform_command(&command)?,
    };
    spawn(&args, None)
}

/// Starts `args` (a program and its arguments) in `dir` without waiting.
fn spawn(args: &[String], dir: Option<&Path>) -> Result<(), LaunchError> {
    let program = find_program(&args[0]).ok_or_else(|| LaunchError::NotFound(args[0].clone()))?;
    let mut cmd = Command::new(&program);
    cmd.args(&args[1..]);
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let stem = program
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let console_shell = matches!(stem.as_str(), "cmd" | "powershell" | "pwsh" | "ssh");
        cmd.creation_flags(if console_shell {
            CREATE_NEW_CONSOLE
        } else {
            CREATE_NO_WINDOW
        });
    }
    let mut child = cmd.spawn().map_err(|source| LaunchError::Spawn {
        program: args[0].clone(),
        source,
    })?;
    // Reap the process when it exits; nobody waits for its result.
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Starts the configured terminal, or the platform's when `template` is `None`.
pub fn launch_terminal(template: Option<&str>, dir: &Path) -> Result<(), LaunchError> {
    match template {
        Some(template) => launch(template, dir),
        None => {
            let template = default_terminal().ok_or(LaunchError::NoTerminal)?;
            launch(&template, dir)
        }
    }
}

/// The platform's terminal as a template, if one is installed.
pub fn default_terminal() -> Option<String> {
    if cfg!(windows) {
        return Some(if find_program("wt").is_some() {
            "wt -d {path}".to_owned()
        } else {
            "cmd".to_owned()
        });
    }
    if cfg!(target_os = "macos") {
        return Some("open -a Terminal {path}".to_owned());
    }
    // Started in the folder, these open there.
    [
        "x-terminal-emulator",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "kitty",
        "alacritty",
        "xterm",
    ]
    .into_iter()
    .find(|name| find_program(name).is_some())
    .map(str::to_owned)
}

/// Resolves `name` like a shell would: a path is used as is, a bare name is
/// looked up on `PATH`. On Windows, names without an extension also try the
/// `PATHEXT` ones (so `code` finds `code.cmd`).
pub fn find_program(name: &str) -> Option<PathBuf> {
    let candidates = |base: PathBuf| -> Vec<PathBuf> {
        let mut out = vec![base.clone()];
        if cfg!(windows) && base.extension().is_none() {
            let exts = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
            for ext in exts.split(';').filter(|e| !e.is_empty()) {
                let mut with_ext = OsString::from(base.as_os_str());
                with_ext.push(ext.to_lowercase());
                out.push(PathBuf::from(with_ext));
            }
        }
        out
    };
    let path = Path::new(name);
    if path.components().count() > 1 || path.is_absolute() {
        return candidates(path.to_path_buf())
            .into_iter()
            .find(|c| c.is_file());
    }
    let dirs = env::var_os("PATH")?;
    env::split_paths(&dirs)
        .flat_map(|dir| candidates(dir.join(name)))
        .find(|c| c.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn expands_templates_with_quotes_and_paths_with_spaces() {
        let dir = Path::new("/home/ädä/my repo");
        assert_eq!(
            expand("code {path}", dir).unwrap(),
            ["code", "/home/ädä/my repo"]
        );
        assert_eq!(
            expand("  \"C:/Program Files/Sublime/subl.exe\"  -n '{path}' ", dir).unwrap(),
            [
                "C:/Program Files/Sublime/subl.exe",
                "-n",
                "/home/ädä/my repo"
            ]
        );
        assert_eq!(
            expand("gnome-terminal --working-directory={path}", dir).unwrap(),
            ["gnome-terminal", "--working-directory=/home/ädä/my repo"]
        );
        assert_eq!(expand("x \"\"", dir).unwrap(), ["x", ""]);
    }

    #[test]
    fn ssh_terminals_get_one_quoted_remote_command() {
        let location = Location::parse_str("ssh://me@box:2221/srv/it's a repo").unwrap();
        let args = ssh_terminal_args(Path::new("ssh"), &location, true);
        assert_eq!(
            args,
            [
                "ssh",
                "-t",
                "-o",
                "ForwardAgent=yes",
                "-p",
                "2221",
                "-l",
                "me",
                "box",
                r#"cd '/srv/it'\''s a repo' && exec "${SHELL:-sh}" -l"#,
            ]
        );
        let home = Location::parse_str("ssh://box/~/my code").unwrap();
        let args = ssh_terminal_args(Path::new("ssh"), &home, false);
        assert_eq!(args[3], "ForwardAgent=no");
        assert_eq!(args[4], "box");
        assert_eq!(args[5], r#"cd "$HOME"/'my code' && exec "${SHELL:-sh}" -l"#);

        // `{command}` alone takes the arguments; inside a word, one sh line.
        let command = vec!["ssh".to_owned(), "box".to_owned(), "cd 'a b'".to_owned()];
        assert_eq!(
            expand_command("kitty --hold {command}", &command).unwrap(),
            Some(vec![
                "kitty".to_owned(),
                "--hold".to_owned(),
                "ssh".to_owned(),
                "box".to_owned(),
                "cd 'a b'".to_owned(),
            ])
        );
        assert_eq!(
            expand_command("xterm -e 'sh -c \"{command}\"'", &command).unwrap(),
            Some(vec![
                "xterm".to_owned(),
                "-e".to_owned(),
                r#"sh -c "'ssh' 'box' 'cd '\''a b'\'''""#.to_owned(),
            ])
        );
        assert_eq!(expand_command("wt -d {path}", &command).unwrap(), None);
    }

    #[test]
    fn rejects_empty_templates_and_open_quotes() {
        let dir = Path::new("/r");
        assert!(matches!(expand("   ", dir), Err(LaunchError::Empty)));
        assert!(matches!(
            expand("code \"{path}", dir),
            Err(LaunchError::UnmatchedQuote(_))
        ));
    }

    #[test]
    fn finds_programs_by_path_and_reports_missing_ones() {
        let dir = env::temp_dir().join(format!("gitbello lauñch {}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = if cfg!(windows) { "tool.cmd" } else { "tool" };
        fs::write(dir.join(file), "").unwrap();
        let bare = dir.join("tool");
        assert_eq!(
            find_program(&bare.to_string_lossy()).map(|p| p.file_name().unwrap().to_owned()),
            Some(OsString::from(file))
        );
        assert_eq!(find_program(&dir.join("nope").to_string_lossy()), None);
        let missing = launch("gitbello-no-such-program-x {path}", &dir);
        assert!(
            matches!(missing, Err(LaunchError::NotFound(p)) if p == "gitbello-no-such-program-x")
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
