//! The process-wide pool of sessions, per host: a few kept open, idle ones
//! closed, failed connects backed off.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, RwLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use super::connect::{pick_git, server_host_key, ConnectClass, ConnectError};
use super::location::Host;
use super::protocol::{bootstrap, new_mark, GitProbe};
use super::session::Session;
use super::standin;
use super::transport::{self, HostConfig, Settings};
use crate::git::{CancelToken, GitVersion};

/// Sessions kept per host (each is its own ssh connection: Windows'
/// OpenSSH cannot share one).
pub const MAX_SESSIONS: usize = 4;
/// An idle session is closed after this long.
pub const IDLE: Duration = Duration::from_secs(180);
/// How long a connect may take (ssh's ConnectTimeout).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The connect timeout for rows that load in the background (Home).
pub const QUICK_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
/// After a failed connect, the next waits this long, doubling up to
/// [`BACKOFF_MAX`]; tries inside the wait get the last error at once.
pub const BACKOFF_FIRST: Duration = Duration::from_secs(5);
pub const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// A host's connection, for the UI's "Disconnected from <host>" strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnState {
    /// Never connected in this run.
    NotConnected,
    Connected,
    /// The last connect failed and another is under way.
    Reconnecting {
        error: ConnectError,
    },
    /// The last connect failed (or the connection dropped). `retry_in` is
    /// how long until the next try may connect (zero: now).
    Disconnected {
        error: ConnectError,
        since: SystemTime,
        retry_in: Duration,
    },
}

/// What a connect found on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInfo {
    pub git: String,
    pub git_version: GitVersion,
    /// `uname -s` (`Linux`, `Darwin`, …).
    pub system: String,
}

struct Slot {
    host: Host,
    inner: Mutex<Inner>,
    freed: Condvar,
}

struct Inner {
    idle: Vec<(Session, Instant)>,
    /// Sessions leased out or connecting.
    out: usize,
    state: Failure,
    backoff: Option<Duration>,
    retry_at: Option<Instant>,
    git: Option<String>,
    config: HostConfig,
    /// Bumped when settings change; older sessions are not reused.
    generation: u64,
}

impl Inner {
    /// The last connect's error while the next try has to wait.
    fn waiting(&self) -> Option<ConnectError> {
        match (self.retry_at, &self.state) {
            (Some(at), Failure::Failed { error, .. }) if Instant::now() < at => Some(error.clone()),
            _ => None,
        }
    }
}

/// The connection state as kept: `ConnState` without the computed wait.
enum Failure {
    None,
    Connected,
    Failed {
        error: ConnectError,
        since: SystemTime,
        reconnecting: bool,
    },
}

pub struct Pool {
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    settings: RwLock<Settings>,
}

/// Why no session was had.
pub enum CheckoutError {
    Connect(ConnectError),
    Cancelled,
}

/// A session leased from the pool; it goes back when dropped (if it is
/// still usable and its settings still hold).
pub struct Lease {
    slot: Arc<Slot>,
    session: Option<Session>,
    generation: u64,
    /// Whether it counts toward [`MAX_SESSIONS`] and goes back to the pool;
    /// one that doesn't closes when dropped.
    pooled: bool,
}

impl Deref for Lease {
    type Target = Session;
    fn deref(&self) -> &Session {
        self.session
            .as_ref()
            .expect("a lease holds its session until dropped")
    }
}

impl DerefMut for Lease {
    fn deref_mut(&mut self) -> &mut Session {
        self.session
            .as_mut()
            .expect("a lease holds its session until dropped")
    }
}

impl Lease {
    pub fn host(&self) -> &Host {
        &self.slot.host
    }

    /// Records that the connection dropped mid-request: the host shows as
    /// disconnected until the next connect.
    pub fn lost(&mut self, message: &str) {
        self.mark_broken();
        let mut inner = lock(&self.slot.inner);
        inner.state = Failure::Failed {
            error: ConnectError::new(
                self.slot.host.to_string(),
                ConnectClass::Unreachable,
                message,
            ),
            since: SystemTime::now(),
            reconnecting: false,
        };
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        if !self.pooled {
            return;
        }
        let mut inner = lock(&self.slot.inner);
        inner.out = inner.out.saturating_sub(1);
        if session.is_usable() && self.generation == inner.generation {
            inner.idle.push((session, Instant::now()));
        } else {
            drop(inner);
            drop(session);
        }
        self.slot.freed.notify_one();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The pool every repository and file call shares.
pub fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        thread::Builder::new()
            .name("ssh-idle".to_owned())
            .spawn(|| loop {
                thread::sleep(Duration::from_secs(30));
                pool().close_idle();
            })
            .ok();
        Pool {
            slots: Mutex::new(HashMap::new()),
            settings: RwLock::new(Settings::default()),
        }
    })
}

impl Pool {
    fn slot(&self, host: &Host) -> Arc<Slot> {
        let mut slots = lock(&self.slots);
        Arc::clone(slots.entry(host.key()).or_insert_with(|| {
            Arc::new(Slot {
                host: host.clone(),
                inner: Mutex::new(Inner {
                    idle: Vec::new(),
                    out: 0,
                    state: Failure::None,
                    backoff: None,
                    retry_at: None,
                    git: None,
                    config: HostConfig::default(),
                    generation: 0,
                }),
                freed: Condvar::new(),
            })
        }))
    }

    pub fn settings(&self) -> Settings {
        self.settings
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Replaces the ssh settings; open sessions close (as their requests
    /// end), and failed hosts may connect again at once.
    pub fn configure(&self, settings: Settings) {
        *self
            .settings
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = settings;
        for slot in lock(&self.slots).values() {
            let mut inner = lock(&slot.inner);
            inner.generation += 1;
            inner.idle.clear();
            inner.backoff = None;
            inner.retry_at = None;
        }
    }

    /// Sets `host`'s config; a change closes its sessions.
    pub fn configure_host(&self, host: &Host, config: HostConfig) {
        let slot = self.slot(host);
        let mut inner = lock(&slot.inner);
        if inner.config != config {
            inner.config = config;
            inner.generation += 1;
            inner.idle.clear();
        }
    }

    /// Closes `host`'s idle sessions, and keeps those out from being reused.
    pub fn drop_sessions(&self, host: &Host) {
        let slot = self.slot(host);
        let mut inner = lock(&slot.inner);
        inner.generation += 1;
        inner.idle.clear();
    }

    pub fn host_config(&self, host: &Host) -> HostConfig {
        lock(&self.slot(host).inner).config
    }

    pub fn state(&self, host: &Host) -> ConnState {
        let slot = self.slot(host);
        let inner = lock(&slot.inner);
        match &inner.state {
            Failure::None => ConnState::NotConnected,
            Failure::Connected => ConnState::Connected,
            Failure::Failed {
                error,
                reconnecting: true,
                ..
            } => ConnState::Reconnecting {
                error: error.clone(),
            },
            Failure::Failed { error, since, .. } => ConnState::Disconnected {
                error: error.clone(),
                since: *since,
                retry_in: inner.retry_at.map_or(Duration::ZERO, |at| {
                    at.saturating_duration_since(Instant::now())
                }),
            },
        }
    }

    /// Lets the next try connect at once (the Retry button, a trusted key).
    pub fn retry(&self, host: &Host) {
        let slot = self.slot(host);
        let mut inner = lock(&slot.inner);
        inner.backoff = None;
        inner.retry_at = None;
    }

    /// Closes every idle session past [`IDLE`].
    pub fn close_idle(&self) {
        let slots: Vec<Arc<Slot>> = lock(&self.slots).values().cloned().collect();
        for slot in slots {
            let stale = {
                let mut inner = lock(&slot.inner);
                let (keep, stale): (Vec<_>, Vec<_>) = inner
                    .idle
                    .drain(..)
                    .partition(|(_, since)| since.elapsed() < IDLE);
                inner.idle = keep;
                stale
            };
            drop(stale);
        }
    }

    /// A session for `host`: an idle one, a new one while fewer than
    /// [`MAX_SESSIONS`] are out, else the next one freed.
    pub fn checkout(
        &self,
        host: &Host,
        timeout: Duration,
        cancel: Option<&CancelToken>,
    ) -> Result<Lease, CheckoutError> {
        self.checkout_with(host, timeout, cancel, false)
    }

    /// A session even when [`MAX_SESSIONS`] are out: for the short kill
    /// that cancels a request, which must not wait for that request.
    pub fn checkout_extra(&self, host: &Host, timeout: Duration) -> Result<Lease, CheckoutError> {
        self.checkout_with(host, timeout, None, true)
    }

    /// A new session outside the pool, for long work that must not take one
    /// of the [`MAX_SESSIONS`] from everything else. It closes when dropped.
    pub fn checkout_own(
        &self,
        host: &Host,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Lease, CheckoutError> {
        if cancel.is_cancelled() {
            return Err(CheckoutError::Cancelled);
        }
        let slot = self.slot(host);
        let inner = lock(&slot.inner);
        if let Some(error) = inner.waiting() {
            return Err(CheckoutError::Connect(error));
        }
        self.connect_new(&slot, inner, timeout, false)
    }

    /// Connects a new session and records how it went. A `pooled` one is
    /// already counted in `inner.out`.
    fn connect_new(
        &self,
        slot: &Arc<Slot>,
        mut inner: MutexGuard<'_, Inner>,
        timeout: Duration,
        pooled: bool,
    ) -> Result<Lease, CheckoutError> {
        let generation = inner.generation;
        let config = inner.config;
        let git = inner.git.clone();
        if let Failure::Failed { reconnecting, .. } = &mut inner.state {
            *reconnecting = true;
        }
        drop(inner);
        let result = connect(&slot.host, &self.settings(), config, git, timeout);
        let mut inner = lock(&slot.inner);
        match result {
            Ok(session) => {
                inner.state = Failure::Connected;
                inner.backoff = None;
                inner.retry_at = None;
                inner.git = Some(session.git.clone());
                Ok(Lease {
                    slot: Arc::clone(slot),
                    session: Some(session),
                    generation,
                    pooled,
                })
            }
            Err(error) => {
                if pooled {
                    inner.out = inner.out.saturating_sub(1);
                }
                let wait = inner
                    .backoff
                    .map_or(BACKOFF_FIRST, |b| (b * 2).min(BACKOFF_MAX));
                inner.backoff = Some(wait);
                inner.retry_at = Some(Instant::now() + wait);
                if matches!(
                    error.class,
                    ConnectClass::GitMissing | ConnectClass::GitTooOld { .. }
                ) {
                    inner.git = None;
                }
                inner.state = Failure::Failed {
                    error: error.clone(),
                    since: SystemTime::now(),
                    reconnecting: false,
                };
                slot.freed.notify_all();
                Err(CheckoutError::Connect(error))
            }
        }
    }

    fn checkout_with(
        &self,
        host: &Host,
        timeout: Duration,
        cancel: Option<&CancelToken>,
        extra: bool,
    ) -> Result<Lease, CheckoutError> {
        let slot = self.slot(host);
        let mut inner = lock(&slot.inner);
        loop {
            while let Some((mut session, _)) = inner.idle.pop() {
                if session.is_usable() {
                    inner.out += 1;
                    let generation = inner.generation;
                    return Ok(Lease {
                        slot: Arc::clone(&slot),
                        session: Some(session),
                        generation,
                        pooled: true,
                    });
                }
            }
            if let Some(error) = inner.waiting() {
                return Err(CheckoutError::Connect(error));
            }
            if inner.out < MAX_SESSIONS || extra {
                inner.out += 1;
                return self.connect_new(&slot, inner, timeout, true);
            }
            if cancel.is_some_and(CancelToken::is_cancelled) {
                return Err(CheckoutError::Cancelled);
            }
            inner = slot
                .freed
                .wait_timeout(inner, Duration::from_millis(50))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
}

/// Opens a session to `host` and checks its git: a git found before is
/// tried first; if it is gone, the full search runs once more.
fn connect(
    host: &Host,
    settings: &Settings,
    config: HostConfig,
    known_git: Option<String>,
    timeout: Duration,
) -> Result<Session, ConnectError> {
    let probes = if standin::has_old_git(host) {
        vec![GitProbe::Fake {
            path: "/usr/bin/git".to_owned(),
            version: "git version 2.39.5".to_owned(),
        }]
    } else {
        // The stand-in's login shell would be the user's own (a slow,
        // profile-reading bash on Windows); its PATH has git anyway.
        let search = GitProbe::Search {
            login: !transport::is_stand_in(host),
        };
        match known_git {
            Some(git) => vec![GitProbe::Known(git), search],
            None => vec![search],
        }
    };
    let mut last = None;
    for probe in probes {
        let mut session = open(host, settings, config, timeout, &probe)?;
        match pick_git(&session.ready.gits) {
            Ok((git, version)) => {
                session.git = git;
                session.git_version = version;
                return Ok(session);
            }
            Err(class) => last = Some(ConnectError::new(host.to_string(), class, "")),
        }
    }
    Err(last.unwrap_or_else(|| ConnectError::new(host.to_string(), ConnectClass::GitMissing, "")))
}

fn open(
    host: &Host,
    settings: &Settings,
    config: HostConfig,
    timeout: Duration,
    probe: &GitProbe,
) -> Result<Session, ConnectError> {
    let name = host.to_string();
    let mark = new_mark();
    let script = bootstrap(&mark, probe);
    let child = transport::spawn_session(host, settings, config, timeout).map_err(|err| {
        ConnectError::new(
            &name,
            ConnectClass::Other,
            format!("could not start ssh: {err}"),
        )
    })?;
    // Past the TCP connect: logging in and the bootstrap (a login shell).
    let deadline = Instant::now() + timeout * 2 + Duration::from_secs(5);
    Session::start(child, &mark, &script, deadline).map_err(|failure| {
        if failure.timed_out && failure.stderr.trim().is_empty() {
            return ConnectError::new(&name, ConnectClass::Unreachable, "timed out");
        }
        let mut error = ConnectError::from_ssh(&name, &failure.stderr);
        if let ConnectClass::UnknownHostKey {
            key_type,
            fingerprint,
        } = &mut error.class
        {
            if fingerprint.is_empty() {
                let probe = transport::probe_host_key(host, settings, timeout);
                if let Some((kind, shown)) = server_host_key(&probe) {
                    *key_type = kind;
                    *fingerprint = shown;
                }
            }
        }
        error
    })
}
