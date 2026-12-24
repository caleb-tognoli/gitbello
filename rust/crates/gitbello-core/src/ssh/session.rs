//! One kept-open session: an ssh (or stand-in) process running the
//! bootstrap loop, which runs one request at a time.

use std::io::{self, Read, Write};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use super::protocol::{self, parse_ready, quote, Ready, StreamParser};
use crate::git::GitVersion;

/// Bytes from the session process.
enum Chunk {
    Out(Vec<u8>),
    Err(Vec<u8>),
    OutEnd,
    ErrEnd,
}

/// Why a session could not start.
#[derive(Debug)]
pub struct StartFailure {
    /// What the process printed on stderr (ssh's messages).
    pub stderr: String,
    /// It never got ready in time (still running when given up on).
    pub timed_out: bool,
}

pub struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Chunk>,
    pub ready: Ready,
    /// The git to run on the host, and its version.
    pub git: String,
    pub git_version: GitVersion,
    /// The connection died, or a request was left half read.
    broken: bool,
    /// A request was sent and its end has not been read yet.
    busy: bool,
}

/// One request's progress through its two streams.
pub struct Exchange {
    /// The request's mark, in its process's arguments on the host.
    pub mark: String,
    out: StreamParser,
    err: StreamParser,
}

impl Exchange {
    /// The request's process id on the host, once it has started.
    pub fn pid(&self) -> Option<u32> {
        self.out.pid
    }
}

/// What [`Session::step`] read.
pub enum Step {
    Out(Vec<u8>),
    Err(Vec<u8>),
    /// Both streams ended; the exit code.
    Done(i32),
    /// Nothing arrived within the wait.
    Idle,
    /// The connection closed mid-request.
    Lost(String),
}

fn spawn_reader(mut pipe: impl Read + Send + 'static, tx: Sender<Chunk>, out: bool) {
    thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let data = buf[..n].to_vec();
                    let chunk = if out {
                        Chunk::Out(data)
                    } else {
                        Chunk::Err(data)
                    };
                    if tx.send(chunk).is_err() {
                        return;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = tx.send(if out { Chunk::OutEnd } else { Chunk::ErrEnd });
    });
}

impl Session {
    /// Sends the bootstrap `script` (whose mark is `mark`) to a freshly
    /// spawned session process and waits until it is ready, or fails.
    pub fn start(
        mut child: Child,
        mark: &str,
        script: &str,
        deadline: Instant,
    ) -> Result<Self, StartFailure> {
        let (tx, rx) = mpsc::channel();
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(StartFailure {
                stderr: "the session's pipes were not set up".to_owned(),
                timed_out: false,
            });
        };
        spawn_reader(stdout, tx.clone(), true);
        spawn_reader(stderr, tx, false);
        // A process that dies at once (ssh refused) makes this write fail;
        // its stderr says why.
        let _ = stdin
            .write_all(&protocol::launch_frame(script))
            .and_then(|()| stdin.flush());

        let ready_err = format!("{mark}R\n").into_bytes();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let (mut out_open, mut err_open) = (true, true);
        let mut ready: Option<Ready> = None;
        let mut err_ready = false;
        loop {
            if let Some(report) = ready.as_ref() {
                if err_ready {
                    return Ok(Self {
                        child,
                        stdin: Some(stdin),
                        rx,
                        ready: report.clone(),
                        git: String::new(),
                        git_version: GitVersion::new(0, 0, 0),
                        broken: false,
                        busy: false,
                    });
                }
            }
            let now = Instant::now();
            if now >= deadline || (!out_open && !err_open) {
                let timed_out = out_open || err_open;
                let _ = child.kill();
                let _ = child.wait();
                // Whatever is still queued belongs to the failure.
                while let Ok(chunk) = rx.try_recv() {
                    if let Chunk::Err(bytes) = chunk {
                        err.extend_from_slice(&bytes);
                    }
                }
                return Err(StartFailure {
                    stderr: String::from_utf8_lossy(&err).into_owned(),
                    timed_out,
                });
            }
            match rx.recv_timeout((deadline - now).min(Duration::from_millis(50))) {
                Ok(Chunk::Out(bytes)) => {
                    out.extend_from_slice(&bytes);
                    if ready.is_none() {
                        ready = parse_ready(&out, mark);
                    }
                }
                Ok(Chunk::Err(bytes)) => {
                    err.extend_from_slice(&bytes);
                    err_ready = err_ready || contains(&err, &ready_err);
                }
                Ok(Chunk::OutEnd) => out_open = false,
                Ok(Chunk::ErrEnd) => err_open = false,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => (out_open, err_open) = (false, false),
            }
        }
    }

    /// Whether the session can take a request.
    pub fn is_usable(&mut self) -> bool {
        !self.broken && !self.busy && matches!(self.child.try_wait(), Ok(None))
    }

    pub fn mark_broken(&mut self) {
        self.broken = true;
    }

    /// Sends a request: `code` (sh, run with the helper library sourced
    /// and `$GB_GIT` naming the host's git) with `stdin` as its stdin.
    pub fn begin(&mut self, code: &str, stdin: &[u8]) -> io::Result<Exchange> {
        let mark = protocol::new_mark();
        let code = format!("GB_GIT={}\n{code}", quote(&self.git));
        let frame = protocol::request(&code, stdin, &mark);
        self.busy = true;
        let sent = match self.stdin.as_mut() {
            Some(pipe) => pipe.write_all(&frame).and_then(|()| pipe.flush()),
            None => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        };
        if let Err(err) = sent {
            self.broken = true;
            return Err(err);
        }
        Ok(Exchange {
            out: StreamParser::new(&mark),
            err: StreamParser::new(&mark),
            mark,
        })
    }

    /// Reads what the running request sent next, waiting up to `wait`.
    pub fn step(&mut self, exchange: &mut Exchange, wait: Duration) -> Step {
        loop {
            if exchange.out.is_done() && exchange.err.is_done() {
                self.busy = false;
                return Step::Done(exchange.out.code.unwrap_or(-1));
            }
            let chunk = match self.rx.recv_timeout(wait) {
                Ok(chunk) => chunk,
                Err(RecvTimeoutError::Timeout) => return Step::Idle,
                Err(RecvTimeoutError::Disconnected) => return self.lost(),
            };
            let mut data = Vec::new();
            match chunk {
                Chunk::Out(bytes) => {
                    exchange.out.feed(&bytes, &mut data);
                    if !data.is_empty() {
                        return Step::Out(data);
                    }
                }
                Chunk::Err(bytes) => {
                    exchange.err.feed(&bytes, &mut data);
                    if !data.is_empty() {
                        return Step::Err(data);
                    }
                }
                Chunk::OutEnd | Chunk::ErrEnd => return self.lost(),
            }
        }
    }

    fn lost(&mut self) -> Step {
        self.broken = true;
        let status = self.child.try_wait().ok().flatten();
        Step::Lost(match status.and_then(|s| s.code()) {
            Some(code) => format!("the connection closed (ssh exited with {code})"),
            None => "the connection closed".to_owned(),
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Closing stdin ends the host's loop (it cleans its temp folder).
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}
