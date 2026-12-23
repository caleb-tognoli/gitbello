//! Repositories on SSH hosts (docs/SSH.md, ARCHITECTURE §3.2).
//!
//! A repository path `ssh://[user@]host[:port]/path` names a folder on a
//! host. git runs there, and gitbello's own file access goes there too
//! (`crate::files`), over a few kept-open ssh sessions per host speaking a
//! small protocol to `sh` ([`protocol`]). Every git call still goes
//! through `GitRunner`, which sends it here for an SSH repository.

mod connect;
pub mod folder;
pub mod hosts;
mod known_hosts;
mod location;
mod pool;
pub mod protocol;
mod session;
mod standin;
mod transport;

use std::fmt;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub use connect::{classify, ConnectClass, ConnectError};
pub use location::{on_host_of, Host, Location};
pub use pool::{
    ConnState, HostInfo, BACKOFF_FIRST, BACKOFF_MAX, CONNECT_TIMEOUT, IDLE, MAX_SESSIONS,
    QUICK_CONNECT_TIMEOUT,
};
pub use protocol::{quote, quote_path};
pub use standin::newkey_fingerprint as stand_in_fingerprint;
pub use transport::{enable_stand_in, HostConfig, Settings};

use crate::git::CancelToken;
use pool::{pool, CheckoutError, Lease};
use session::{Exchange, Step};

/// How often a running request checks its cancel token.
const POLL: Duration = Duration::from_millis(20);
/// How long a cancelled request may take to end before its session is
/// dropped instead.
const CANCEL_GRACE: Duration = Duration::from_secs(10);

/// Replaces how ssh is run (tests: a scratch `-F` config, another ssh).
pub fn configure(settings: Settings) {
    pool().configure(settings);
}

/// Sets a host's config (forward the agent); a change reconnects it.
pub fn configure_host(host: &Host, config: HostConfig) {
    pool().configure_host(host, config);
}

/// `host`'s config as last set (the default until then).
pub fn host_config(host: &Host) -> HostConfig {
    pool().host_config(host)
}

/// The ssh executable sessions run, for a terminal that runs ssh itself
/// (Open terminal on an SSH repository).
pub fn program() -> PathBuf {
    transport::ssh_executable(&pool().settings())
}

/// Makes stand-in `host` stop answering, as if its network went away, or
/// answer again (tests and visual scripts only): its sessions close, and
/// the next request fails to connect.
pub fn set_stand_in_down(host: &Host, down: bool) {
    standin::set_down(host, down);
    pool().drop_sessions(host);
    if !down {
        retry(host);
    }
}

/// Puts every stand-in host up again, connecting at once (the smoke runner
/// between tests).
pub fn reset_stand_in() {
    for key in standin::clear_down() {
        if let Some(host) = Host::parse(&key) {
            pool().drop_sessions(&host);
            retry(&host);
        }
    }
}

/// `host`'s connection state.
pub fn state(host: &Host) -> ConnState {
    pool().state(host)
}

/// Lets the next request to `host` connect at once, skipping the backoff.
pub fn retry(host: &Host) {
    pool().retry(host);
}

/// Connects to `host` (or takes an open session) and reports its git.
pub fn connect(host: &Host, timeout: Duration) -> Result<HostInfo, ConnectError> {
    match pool().checkout(host, timeout, None) {
        Ok(lease) => Ok(HostInfo {
            git: lease.git.clone(),
            git_version: lease.git_version,
            system: lease.ready.system.clone(),
        }),
        Err(CheckoutError::Connect(err)) => Err(err),
        Err(CheckoutError::Cancelled) => Err(ConnectError::new(
            host.to_string(),
            ConnectClass::Other,
            "cancelled",
        )),
    }
}

/// Trusts `host`'s key with `fingerprint` (shown by an
/// [`ConnectClass::UnknownHostKey`]): appends exactly that key to the
/// user's known_hosts (the stand-in's own file for stand-in hosts) and
/// lets the host connect at once. Returns the file written.
pub fn trust(host: &Host, fingerprint: &str) -> Result<PathBuf, ConnectError> {
    let file = known_hosts::trust(host, fingerprint, &pool().settings(), CONNECT_TIMEOUT)?;
    retry(host);
    Ok(file)
}

/// A finished request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteOutput {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// A request that did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteError {
    Connect(ConnectError),
    /// The connection dropped mid-request.
    Lost(String),
    /// Cancelled; what it printed until then.
    Cancelled {
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
}

impl fmt::Display for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(err) => write!(f, "{err}"),
            Self::Lost(message) => write!(f, "{message}"),
            Self::Cancelled { .. } => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for RemoteError {}

/// A cancel under way: TERM is sent to the request's process group over
/// another session once its pid is known; the request's end then arrives
/// as usual.
#[derive(Default)]
struct Cancel {
    requested: Option<Instant>,
    sent: bool,
}

impl Cancel {
    fn request(&mut self) {
        self.requested.get_or_insert_with(Instant::now);
    }

    fn is_requested(&self) -> bool {
        self.requested.is_some()
    }

    /// Sends the kill when it can; false when the request should be given
    /// up on instead (no kill could be sent, or it did not stop in time):
    /// its session is then dropped, which closes the connection.
    fn poll(&mut self, lease: &mut Lease, exchange: &Exchange) -> bool {
        let Some(at) = self.requested else {
            return true;
        };
        if !self.sent {
            if let Some(pid) = exchange.pid() {
                self.sent = true;
                if !kill(&lease.host().clone(), pid) {
                    lease.mark_broken();
                    return false;
                }
            }
        }
        if at.elapsed() > CANCEL_GRACE {
            lease.mark_broken();
            return false;
        }
        true
    }
}

/// Stops request `pid` on `host` from another session.
fn kill(host: &Host, pid: u32) -> bool {
    let Ok(mut lease) = pool().checkout_extra(host, CONNECT_TIMEOUT) else {
        return false;
    };
    let Ok(mut exchange) = lease.begin(&protocol::kill_code(pid), b"") else {
        return false;
    };
    let deadline = Instant::now() + CANCEL_GRACE;
    loop {
        match lease.step(&mut exchange, POLL) {
            Step::Done(_) => return true,
            Step::Lost(_) => return false,
            _ if Instant::now() > deadline => {
                lease.mark_broken();
                return false;
            }
            _ => {}
        }
    }
}

fn checkout(host: &Host, cancel: Option<&CancelToken>) -> Result<Lease, RemoteError> {
    pool()
        .checkout(host, CONNECT_TIMEOUT, cancel)
        .map_err(|err| match err {
            CheckoutError::Connect(err) => RemoteError::Connect(err),
            CheckoutError::Cancelled => RemoteError::Cancelled {
                stdout: Vec::new(),
                stderr: Vec::new(),
            },
        })
}

/// Runs `code` (sh) on `host` with `stdin` as its stdin, collecting its
/// output; `on_stderr` sees stderr as it arrives (progress lines).
pub fn run(
    host: &Host,
    code: &str,
    stdin: &[u8],
    cancel: Option<&CancelToken>,
    on_stderr: &mut dyn FnMut(&[u8]),
) -> Result<RemoteOutput, RemoteError> {
    let mut lease = checkout(host, cancel)?;
    let mut exchange = begin(&mut lease, code, stdin)?;
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let mut cancelling = Cancel::default();
    let code = loop {
        match lease.step(&mut exchange, POLL) {
            Step::Out(bytes) => stdout.extend_from_slice(&bytes),
            Step::Err(bytes) => {
                on_stderr(&bytes);
                stderr.extend_from_slice(&bytes);
            }
            Step::Done(code) => break code,
            Step::Idle => {}
            Step::Lost(message) => {
                lease.lost(&message);
                return Err(RemoteError::Lost(message));
            }
        }
        if cancel.is_some_and(CancelToken::is_cancelled) {
            cancelling.request();
        }
        if !cancelling.poll(&mut lease, &exchange) {
            return Err(RemoteError::Cancelled { stdout, stderr });
        }
    };
    if cancelling.is_requested() {
        return Err(RemoteError::Cancelled { stdout, stderr });
    }
    Ok(RemoteOutput {
        code,
        stdout,
        stderr,
    })
}

fn begin(lease: &mut Lease, code: &str, stdin: &[u8]) -> Result<Exchange, RemoteError> {
    lease.begin(code, stdin).map_err(|err| {
        let message = format!("the connection closed ({err})");
        lease.lost(&message);
        RemoteError::Lost(message)
    })
}

/// Starts `code` on `host` and returns its stdout as a stream, for long
/// output; [`RemoteStream::finish`] says how it ended.
pub fn stream(host: &Host, code: &str, stdin: &[u8]) -> Result<RemoteStream, RemoteError> {
    let mut lease = checkout(host, None)?;
    let exchange = begin(&mut lease, code, stdin)?;
    Ok(RemoteStream {
        lease,
        exchange,
        pending: Vec::new(),
        pos: 0,
        stderr: Vec::new(),
        code: None,
        lost: None,
        cancelling: Cancel::default(),
    })
}

/// A running request whose stdout is read as it comes. Dropping it
/// unfinished cancels the request.
pub struct RemoteStream {
    lease: Lease,
    exchange: Exchange,
    pending: Vec<u8>,
    pos: usize,
    stderr: Vec<u8>,
    code: Option<i32>,
    lost: Option<String>,
    cancelling: Cancel,
}

impl fmt::Debug for RemoteStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteStream")
            .field("host", self.lease.host())
            .field("code", &self.code)
            .finish_non_exhaustive()
    }
}

impl RemoteStream {
    /// Asks the host to stop the request.
    pub fn kill(&mut self) {
        if self.code.is_none() && self.lost.is_none() {
            self.cancelling.request();
        }
    }

    /// Reads one step; false once the request has ended (or was lost).
    fn advance(&mut self) -> bool {
        if self.code.is_some() || self.lost.is_some() {
            return false;
        }
        match self.lease.step(&mut self.exchange, POLL) {
            Step::Out(bytes) => {
                self.pending = bytes;
                self.pos = 0;
            }
            Step::Err(bytes) => self.stderr.extend_from_slice(&bytes),
            Step::Done(code) => self.code = Some(code),
            Step::Idle => {}
            Step::Lost(message) => {
                self.lease.lost(&message);
                self.lost = Some(message);
                return true;
            }
        }
        if self.code.is_none() && !self.cancelling.poll(&mut self.lease, &self.exchange) {
            self.lost = Some("the request did not stop".to_owned());
        }
        true
    }

    /// Waits for the end (skipping the rest of stdout): the exit code and
    /// stderr.
    pub fn finish(mut self) -> Result<(i32, Vec<u8>), RemoteError> {
        while self.advance() {}
        let stderr = std::mem::take(&mut self.stderr);
        if let Some(message) = self.lost.clone() {
            return Err(RemoteError::Lost(message));
        }
        if self.cancelling.is_requested() {
            return Err(RemoteError::Cancelled {
                stdout: Vec::new(),
                stderr,
            });
        }
        Ok((self.code.unwrap_or(-1), stderr))
    }
}

impl Read for RemoteStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.pos < self.pending.len() {
                let n = buf.len().min(self.pending.len() - self.pos);
                buf[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if !self.advance() {
                return match &self.lost {
                    Some(message) => {
                        Err(io::Error::new(io::ErrorKind::BrokenPipe, message.clone()))
                    }
                    None => Ok(0),
                };
            }
        }
    }
}

impl Drop for RemoteStream {
    fn drop(&mut self) {
        if self.code.is_none() && self.lost.is_none() {
            self.kill();
            while self.advance() {}
        }
    }
}
