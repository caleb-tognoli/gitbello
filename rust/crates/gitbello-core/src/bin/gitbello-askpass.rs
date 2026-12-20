//! gitbello's askpass helper (docs/ASKPASS.md): git (`GIT_ASKPASS`) and ssh
//! (`SSH_ASKPASS`) run it with the prompt as its argument. It passes the
//! prompt to the gitbello that started the run, over the loopback address
//! and with the token in its environment, prints the answer and exits 0.
//! A cancel, a missing environment or no gitbello to ask exits 1, which
//! git and ssh take as no answer.
//!
//! std only, and nothing from the core library: it is shipped on its own.

// No console window of its own on Windows: git and ssh read its stdout
// through the pipe they hand it, which a GUI-subsystem program gets too.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::env;
use std::io::{self, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

#[allow(dead_code)]
#[path = "../askpass/frame.rs"]
mod frame;

use frame::{Reply, Request, ENV_ADDR, ENV_RUN, ENV_TOKEN};

/// Connecting and sending the request; the wait for the answer has no limit
/// (someone is typing it).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    let Some(mut answer) = ask() else {
        return ExitCode::from(1);
    };
    // git and ssh read up to the first newline.
    if let Some(end) = answer.iter().position(|&b| b == b'\n' || b == b'\r') {
        answer.truncate(end);
    }
    answer.push(b'\n');
    let mut out = io::stdout().lock();
    let written = out.write_all(&answer).and_then(|()| out.flush());
    answer.fill(0);
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(1),
    }
}

fn ask() -> Option<Vec<u8>> {
    let addr: SocketAddr = env::var(ENV_ADDR).ok()?.parse().ok()?;
    if !addr.ip().is_loopback() {
        return None;
    }
    let request = Request {
        token: env::var(ENV_TOKEN).ok()?,
        run: env::var(ENV_RUN).ok()?,
        prompt: env::args_os()
            .nth(1)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).ok()?;
    stream.set_write_timeout(Some(CONNECT_TIMEOUT)).ok()?;
    request.write(&mut stream).ok()?;
    match Reply::read(&mut stream).ok()? {
        Reply::Answer(answer) => Some(answer),
        Reply::Cancel => None,
    }
}
