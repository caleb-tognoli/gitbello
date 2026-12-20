//! `gitbello-cli askpass <root> [--remember] -- <git args>`: runs a git
//! command whose sign-in and passphrase prompts come through gitbello's
//! helper (docs/ASKPASS.md) and are answered from the terminal. Each
//! prompt prints its kind; an answer is never printed back, and a secret's
//! typing is hidden where `stty` can hide it (not on Windows). End of input
//! cancels the prompt (and the command, as Cancel in the app does).

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use gitbello_core::askpass::{
    helper_path, PromptAnswer, PromptBroker, PromptEvent, PromptKind, PromptRequest, ScopeInfo,
    ScopeMode, Secret,
};
use gitbello_core::git::CancelToken;

use crate::repo_cmds::runner;

pub fn run(args: &[String]) -> Result<()> {
    let Some(split) = args.iter().position(|a| a == "--") else {
        bail!("usage: askpass <root> [--remember] -- <git args>");
    };
    let (own, git_args) = (&args[..split], &args[split + 1..]);
    let remember = own.iter().any(|a| a == "--remember");
    let roots: Vec<&String> = own.iter().filter(|a| !a.starts_with("--")).collect();
    let ([root], false) = (roots.as_slice(), git_args.is_empty()) else {
        bail!("usage: askpass <root> [--remember] -- <git args>");
    };
    if helper_path().is_none() {
        bail!(
            "gitbello-askpass was not found beside gitbello-cli: build it with \
             `cargo build -p gitbello-core --bin gitbello-askpass`"
        );
    }
    let runner = runner()?;
    let broker = PromptBroker::new(Some(runner.clone()));
    let cancel = CancelToken::new();
    let scope = broker.scope(ScopeInfo {
        job: None,
        label: String::new(),
        repo: Some(PathBuf::from(root.as_str())),
        cancel: cancel.clone(),
        mode: ScopeMode::Interactive,
    });
    let command = runner
        .write(&PathBuf::from(root.as_str()))
        .args(git_args)
        .prompts(scope.handle())
        .cancel_token(&cancel);
    let started = Instant::now();
    let git = thread::spawn(move || command.run());
    let stdin = io::stdin();
    while !git.is_finished() {
        for event in broker.take_events() {
            if let PromptEvent::Asked(request) = event {
                let answer = ask(&request, &mut stdin.lock())?;
                broker.answer(request.id, answer, remember);
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    let result = git
        .join()
        .map_err(|_| anyhow::anyhow!("the git thread panicked"))?;
    let outcome = result.as_ref().map(drop).map_err(|err| err.kind);
    scope.finish(outcome);
    let elapsed = started.elapsed();
    match result {
        Ok(out) => {
            io::stdout().write_all(&out.stdout)?;
            eprint!("{}", out.stderr);
            eprintln!("ok ({:.1} s)", elapsed.as_secs_f64());
            Ok(())
        }
        Err(err) => bail!("{err}"),
    }
}

/// What the prompt asks, in a line (never its answer).
fn describe(request: &PromptRequest) -> String {
    let kind = match &request.kind {
        PromptKind::Username { url, .. } => format!("username for {url}"),
        PromptKind::Password { url, .. } => format!("password or token for {url}"),
        PromptKind::Passphrase { key: Some(key) } => format!("passphrase for {key}"),
        PromptKind::Passphrase { key: None } => "passphrase".to_owned(),
        PromptKind::SshPassword { user, host } => format!("ssh password for {user}@{host}"),
        PromptKind::Code { user, host, label } => format!("{label} for {user}@{host}"),
        PromptKind::HostKey {
            host,
            key_type,
            fingerprint,
        } => format!("new host {host}: {key_type} {fingerprint} (type yes to trust)"),
        PromptKind::Other => format!("other: {}", request.text.trim()),
    };
    let retry = if request.retry {
        " (again: the last answer did not work)"
    } else {
        ""
    };
    format!("prompt: {kind}{retry}")
}

fn ask(request: &PromptRequest, input: &mut impl BufRead) -> Result<PromptAnswer> {
    eprint!("{}\n> ", describe(request));
    io::stderr().flush()?;
    let secret = request.kind.is_secret();
    if secret {
        echo(false);
    }
    let mut line = String::new();
    let read = input.read_line(&mut line);
    if secret {
        echo(true);
        eprintln!();
    }
    if read? == 0 {
        eprintln!("cancelled");
        return Ok(PromptAnswer::Cancel);
    }
    let answer = line.trim_end_matches(['\r', '\n']).to_owned();
    line.clear();
    Ok(PromptAnswer::Text(Secret::new(answer)))
}

/// Turns the terminal's echo on or off with `stty` (Unix); nothing on
/// Windows, where std cannot hide typing.
fn echo(on: bool) {
    if cfg!(unix) {
        let _ = Command::new("stty")
            .arg(if on { "echo" } else { "-echo" })
            .stdin(Stdio::inherit())
            .status();
    }
}
