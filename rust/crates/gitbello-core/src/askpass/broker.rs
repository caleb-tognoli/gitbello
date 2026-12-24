//! The prompt broker: the loopback listener the helper talks to, the runs
//! allowed to ask (scopes), the prompts waiting for an answer and what
//! gitbello remembers until it quits (docs/ASKPASS.md).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::frame::{Reply, Request, ENV_ADDR, ENV_RUN, ENV_TOKEN};
use super::prompt::{password_url, PromptKey, PromptKind};
use super::ssh_version::ssh_may_ask;
use super::{helper_path, PromptAnswer, PromptRequest, Secret};
use crate::git::{CancelToken, GitErrorKind, GitRunner};
use crate::jobs::JobId;

/// How long the helper has to send its request once connected. The wait
/// for the user's answer that follows has no limit.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// How often a waiting prompt checks whether its run was stopped.
const WAIT_POLL: Duration = Duration::from_millis(50);

/// Connections served at once; more are closed unanswered (the helper
/// exits 1). Real runs need a handful.
const MAX_CONNECTIONS: usize = 64;

/// Who may ask in a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeMode {
    /// A run the user started: prompts reach the UI.
    Interactive,
    /// A background run: answered from what this run or gitbello remembers,
    /// anything else gets no answer (git fails as it would without a helper).
    MemoryOnly,
}

/// The run a [`Scope`] stands for.
#[derive(Debug, Clone)]
pub struct ScopeInfo {
    pub job: Option<JobId>,
    /// The job's label (`push`, `fetch`), for the dialog; "" outside jobs.
    pub label: String,
    pub repo: Option<PathBuf>,
    /// Cancelled by Cancel in a prompt; a cancelled run's prompts close.
    pub cancel: CancelToken,
    pub mode: ScopeMode,
}

/// A prompt opened or closed, for the UI (`Runtime::poll` turns them into
/// runtime events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptEvent {
    Asked(PromptRequest),
    /// Answered, cancelled, or every run waiting on it stopped.
    Closed(u64),
}

/// Answers git's and ssh's prompts for this process. Clones share it.
#[derive(Clone)]
pub struct PromptBroker {
    inner: Arc<Inner>,
}

struct Inner {
    token: String,
    /// Reads `core.sshCommand` for ssh-add.
    runner: Option<GitRunner>,
    listener: OnceLock<Option<SocketAddr>>,
    state: Mutex<State>,
    changed: Condvar,
    /// Whether anything is remembered (memory-only scopes need the helper then).
    remembered: AtomicBool,
    connections: AtomicUsize,
    next_id: AtomicU64,
}

#[derive(Default)]
struct State {
    scopes: HashMap<u64, ScopeState>,
    prompts: BTreeMap<u64, Pending>,
    /// What Remember keeps until quit.
    memory: HashMap<PromptKey, Secret>,
    events: Vec<PromptEvent>,
}

struct ScopeState {
    info: ScopeInfo,
    /// Answers given in this run, reused by its later git processes.
    answers: HashMap<PromptKey, Secret>,
    /// The git process that last asked each prompt (a second ask from the
    /// same process means the answer did not work).
    asked_by: HashMap<PromptKey, u64>,
    /// Remembered answers this run used or added: dropped when it ends in
    /// an authentication failure.
    remembered: HashSet<PromptKey>,
    /// Key files whose passphrase was remembered here: added to the ssh
    /// agent when the run succeeds.
    agent_keys: Vec<String>,
}

struct Pending {
    request: PromptRequest,
    key: Option<PromptKey>,
    /// The scopes waiting (one entry per waiting connection).
    waiters: Vec<u64>,
    answer: Option<Option<Secret>>,
}

impl PromptBroker {
    /// A broker; `runner` reads the ssh command for adding keys to the agent.
    pub fn new(runner: Option<GitRunner>) -> Self {
        Self {
            inner: Arc::new(Inner {
                token: random_token(),
                runner,
                listener: OnceLock::new(),
                state: Mutex::new(State::default()),
                changed: Condvar::new(),
                remembered: AtomicBool::new(false),
                connections: AtomicUsize::new(0),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    /// Opens a scope: commands run in it (see [`Scope::enter`] and
    /// [`crate::git::GitCommand::prompts`]) may ask as its mode allows.
    /// Its prompts close when it is dropped or finished.
    pub fn scope(&self, info: ScopeInfo) -> Scope {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mode = info.mode;
        self.inner.lock().scopes.insert(
            id,
            ScopeState {
                info,
                answers: HashMap::new(),
                asked_by: HashMap::new(),
                remembered: HashSet::new(),
                agent_keys: Vec::new(),
            },
        );
        Scope {
            handle: ScopeRef(Arc::new(Handle {
                inner: Arc::clone(&self.inner),
                id,
                mode,
                processes: AtomicU64::new(0),
                ssh_may_ask: OnceLock::new(),
            })),
            open: true,
        }
    }

    /// Answers prompt `id` for every run waiting on it. `remember` keeps a
    /// text answer until quit (and adds a key's passphrase to the ssh agent
    /// once the run works). Cancel stops those runs. `false` when the
    /// prompt is no longer open.
    pub fn answer(&self, id: u64, answer: PromptAnswer, remember: bool) -> bool {
        let mut guard = self.inner.lock();
        let state = &mut *guard;
        let Some(pending) = state.prompts.get_mut(&id).filter(|p| p.answer.is_none()) else {
            return false;
        };
        let mut waiters = pending.waiters.clone();
        waiters.sort_unstable();
        waiters.dedup();
        match answer {
            PromptAnswer::Cancel => {
                for scope in &waiters {
                    if let Some(scope) = state.scopes.get(scope) {
                        scope.info.cancel.cancel();
                    }
                }
                pending.answer = Some(None);
            }
            PromptAnswer::Text(secret) => {
                let kind = &pending.request.kind;
                let keep = remember && kind.rememberable();
                if let Some(key) = &pending.key {
                    for scope in &waiters {
                        let Some(scope) = state.scopes.get_mut(scope) else {
                            continue;
                        };
                        scope.answers.insert(key.clone(), secret.clone());
                        if keep {
                            scope.remembered.insert(key.clone());
                            if let PromptKind::Passphrase { key: Some(file) } = kind {
                                scope.agent_keys.push(file.clone());
                            }
                        }
                    }
                    if keep {
                        state.memory.insert(key.clone(), secret.clone());
                        self.inner.remembered.store(true, Ordering::Release);
                    }
                }
                pending.answer = Some(Some(secret));
            }
        }
        state.events.push(PromptEvent::Closed(id));
        self.inner.changed.notify_all();
        true
    }

    /// Answers username prompt `id` with `username`, and gives every run
    /// waiting on it `password` as its answer to the password prompt git
    /// asks next (`Password for 'https://<username>@host': `), so a sign-in
    /// takes one dialog. The password lives with those runs: dropped (and
    /// overwritten) when they end, whether git asked for it or not, and
    /// kept past them only with `remember`. A wrong password makes git's
    /// next ask of it a retry, as with any answer. `false` when the prompt
    /// is no longer open or is not a username prompt.
    pub fn answer_sign_in(
        &self,
        id: u64,
        username: Secret,
        password: Secret,
        remember: bool,
    ) -> bool {
        // The password first: the username's answer wakes git, which asks
        // for the password right after.
        {
            let mut guard = self.inner.lock();
            let state = &mut *guard;
            let Some(pending) = state.prompts.get(&id).filter(|p| p.answer.is_none()) else {
                return false;
            };
            let PromptKind::Username { url, .. } = &pending.request.kind else {
                return false;
            };
            let Ok(user) = std::str::from_utf8(username.expose()) else {
                return false;
            };
            let key = PromptKey::Password(password_url(url, user));
            let mut waiters = pending.waiters.clone();
            waiters.sort_unstable();
            waiters.dedup();
            for scope in &waiters {
                let Some(scope) = state.scopes.get_mut(scope) else {
                    continue;
                };
                scope.answers.insert(key.clone(), password.clone());
                if remember {
                    scope.remembered.insert(key.clone());
                }
            }
            if remember {
                state.memory.insert(key, password);
                self.inner.remembered.store(true, Ordering::Release);
            }
        }
        self.answer(id, PromptAnswer::Text(username), remember)
    }

    /// The prompts waiting for an answer, oldest first.
    pub fn open_prompts(&self) -> Vec<PromptRequest> {
        self.inner
            .lock()
            .prompts
            .values()
            .filter(|p| p.answer.is_none())
            .map(|p| p.request.clone())
            .collect()
    }

    /// How many runs wait on prompt `id` (runs asking the same share it).
    pub fn waiting(&self, id: u64) -> usize {
        self.inner
            .lock()
            .prompts
            .get(&id)
            .filter(|p| p.answer.is_none())
            .map_or(0, |p| p.waiters.len())
    }

    /// Prompts opened and closed since the last call.
    pub fn take_events(&self) -> Vec<PromptEvent> {
        std::mem::take(&mut self.inner.lock().events)
    }

    /// Forgets everything remembered.
    pub fn forget_all(&self) {
        let mut state = self.inner.lock();
        state.memory.clear();
        self.inner.remembered.store(false, Ordering::Release);
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The listener's address, starting it on first use.
    fn listen(self: &Arc<Self>) -> Option<SocketAddr> {
        *self.listener.get_or_init(|| {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
            let addr = listener.local_addr().ok()?;
            let weak = Arc::downgrade(self);
            thread::Builder::new()
                .name("askpass listener".into())
                .spawn(move || accept_loop(&listener, &weak))
                .ok()?;
            Some(addr)
        })
    }

    /// Serves one helper request: who asks, then the answer (waiting for
    /// the user when the scope is interactive).
    fn reply(&self, request: &Request) -> Reply {
        let Some((scope_id, process)) = parse_run(&request.run) else {
            return Reply::Cancel;
        };
        let kind = PromptKind::parse(&request.prompt);
        let key = kind.key();
        let mut guard = self.lock();
        let state = &mut *guard;
        let Some(scope) = state.scopes.get_mut(&scope_id) else {
            return Reply::Cancel;
        };
        let mut retry = false;
        if let Some(key) = &key {
            retry = scope.asked_by.insert(key.clone(), process) == Some(process);
            if retry {
                scope.answers.remove(key);
                if state.memory.remove(key).is_some() {
                    self.remembered
                        .store(!state.memory.is_empty(), Ordering::Release);
                }
            } else if let Some(answer) = scope.answers.get(key) {
                return Reply::Answer(answer.expose().to_vec());
            } else if let Some(answer) = state.memory.get(key) {
                scope.remembered.insert(key.clone());
                scope.answers.insert(key.clone(), answer.clone());
                return Reply::Answer(answer.expose().to_vec());
            }
        }
        if scope.info.mode == ScopeMode::MemoryOnly {
            // No answer: git fails as it would without a helper (not a cancel).
            return Reply::Cancel;
        }
        let cancel = scope.info.cancel.clone();
        let shared = key.as_ref().and_then(|key| {
            state
                .prompts
                .iter()
                .find(|(_, p)| p.answer.is_none() && p.key.as_ref() == Some(key))
                .map(|(id, _)| *id)
        });
        let id = if let Some(id) = shared {
            if let Some(pending) = state.prompts.get_mut(&id) {
                pending.waiters.push(scope_id);
            }
            id
        } else {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let request = PromptRequest {
                id,
                job: scope.info.job,
                label: scope.info.label.clone(),
                repo: scope.info.repo.clone(),
                kind,
                text: request.prompt.clone(),
                retry,
            };
            state.events.push(PromptEvent::Asked(request.clone()));
            state.prompts.insert(
                id,
                Pending {
                    request,
                    key,
                    waiters: vec![scope_id],
                    answer: None,
                },
            );
            id
        };
        drop(guard);
        self.wait(id, scope_id, &cancel)
    }

    /// Waits for prompt `id`'s answer, or for its run to stop.
    fn wait(&self, id: u64, scope_id: u64, cancel: &CancelToken) -> Reply {
        let mut state = self.lock();
        loop {
            let Some(pending) = state.prompts.get(&id) else {
                return Reply::Cancel;
            };
            if let Some(answer) = &pending.answer {
                let reply = match answer {
                    Some(secret) => Reply::Answer(secret.expose().to_vec()),
                    None => Reply::Cancel,
                };
                leave(&mut state, id, scope_id);
                return reply;
            }
            if cancel.is_cancelled() || !state.scopes.contains_key(&scope_id) {
                leave(&mut state, id, scope_id);
                return Reply::Cancel;
            }
            state = self
                .changed
                .wait_timeout(state, WAIT_POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Ends scope `id`. After an authentication failure the answers it
    /// remembered or used from memory are forgotten; after a success the
    /// passphrases it remembered go to the ssh agent.
    fn close_scope(self: &Arc<Self>, id: u64, outcome: Option<Result<(), GitErrorKind>>) {
        let mut state = self.lock();
        let Some(scope) = state.scopes.remove(&id) else {
            return;
        };
        self.changed.notify_all();
        match outcome {
            Some(Err(GitErrorKind::AuthFailed)) => {
                for key in &scope.remembered {
                    state.memory.remove(key);
                }
                self.remembered
                    .store(!state.memory.is_empty(), Ordering::Release);
            }
            Some(Ok(())) if !scope.agent_keys.is_empty() => {
                drop(state);
                let broker = PromptBroker {
                    inner: Arc::clone(self),
                };
                let repo = scope.info.repo.clone();
                let keys = scope.agent_keys.clone();
                let _ = thread::Builder::new()
                    .name("ssh-add".into())
                    .spawn(move || super::agent::add_keys(&broker, repo.as_deref(), &keys));
            }
            _ => {}
        }
    }

    pub(super) fn runner(&self) -> Option<&GitRunner> {
        self.runner.as_ref()
    }
}

impl PromptBroker {
    pub(super) fn runner(&self) -> Option<&GitRunner> {
        self.inner.runner()
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Wakes the listener so it sees the broker is gone and stops.
        if let Some(Some(addr)) = self.listener.get() {
            let _ = TcpStream::connect_timeout(addr, Duration::from_millis(200));
        }
    }
}

/// Takes scope `scope_id`'s waiting connection off prompt `id`; the last
/// one to leave an unanswered prompt closes it.
fn leave(state: &mut State, id: u64, scope_id: u64) {
    let Some(pending) = state.prompts.get_mut(&id) else {
        return;
    };
    if let Some(at) = pending.waiters.iter().position(|s| *s == scope_id) {
        pending.waiters.remove(at);
    }
    if pending.waiters.is_empty() {
        let answered = pending.answer.is_some();
        state.prompts.remove(&id);
        if !answered {
            state.events.push(PromptEvent::Closed(id));
        }
    }
}

fn accept_loop(listener: &TcpListener, broker: &Weak<Inner>) {
    for stream in listener.incoming() {
        let Some(inner) = broker.upgrade() else {
            return;
        };
        let Ok(stream) = stream else {
            continue;
        };
        if inner.connections.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
            inner.connections.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let spawned = thread::Builder::new().name("askpass prompt".into()).spawn({
            let inner = Arc::clone(&inner);
            move || {
                let _ = serve(&inner, stream);
                inner.connections.fetch_sub(1, Ordering::AcqRel);
            }
        });
        if spawned.is_err() {
            inner.connections.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn serve(inner: &Inner, mut stream: TcpStream) -> io::Result<()> {
    // The time limit covers reading the request, never the wait for the
    // answer (no timeout: someone is typing it).
    stream.set_read_timeout(Some(REQUEST_TIMEOUT))?;
    let request = Request::read(&mut stream)?;
    stream.set_read_timeout(None)?;
    if !same_token(&request.token, &inner.token) {
        return Ok(());
    }
    let mut reply = inner.reply(&request);
    let written = reply.write(&mut stream);
    if let Reply::Answer(answer) = &mut reply {
        answer.fill(0);
    }
    written
}

/// `<scope>.<process>` from the helper's environment.
fn parse_run(run: &str) -> Option<(u64, u64)> {
    let (scope, process) = run.split_once('.')?;
    Some((scope.parse().ok()?, process.parse().ok()?))
}

/// Compares tokens in time that does not depend on where they differ.
pub(crate) fn same_token(given: &str, expected: &str) -> bool {
    let (given, expected) = (given.as_bytes(), expected.as_bytes());
    given.len() == expected.len()
        && given
            .iter()
            .zip(expected)
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// 128 random bits as 32 hex digits. std seeds each thread's hash keys
/// from the OS's random source; two fresh threads give two independent
/// 64-bit draws.
pub(crate) fn random_token() -> String {
    let draw = || {
        thread::spawn(|| {
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            hasher.write_u128(nanos);
            hasher.write_u32(std::process::id());
            hasher.finish()
        })
        .join()
        .unwrap_or_else(|_| {
            // No thread: this thread's keys, freshly incremented, still
            // come from the OS.
            std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish()
        })
    };
    format!("{:016x}{:016x}", draw(), draw())
}

/// A run allowed to ask, from [`PromptBroker::scope`]. Dropping it (or
/// [`Scope::finish`]) closes its prompts.
pub struct Scope {
    handle: ScopeRef,
    open: bool,
}

/// A reference to an open scope that does not close it: what
/// [`current`] returns, to carry the scope into another thread.
#[derive(Clone)]
pub struct ScopeRef(Arc<Handle>);

struct Handle {
    inner: Arc<Inner>,
    id: u64,
    mode: ScopeMode,
    processes: AtomicU64,
    /// Whether the scope's ssh may ask (`ssh_version`), found once.
    ssh_may_ask: OnceLock<bool>,
}

thread_local! {
    static CURRENT: RefCell<Option<ScopeRef>> = const { RefCell::new(None) };
}

/// The scope the current thread runs in, if any.
pub fn current() -> Option<ScopeRef> {
    CURRENT.with(|current| current.borrow().clone())
}

/// The environment for one git process `runner` starts in `repo` on this
/// thread now.
pub(crate) fn current_env(
    runner: &GitRunner,
    repo: &Path,
) -> Option<Vec<(&'static str, OsString)>> {
    current()?.env(|| ssh_may_ask(runner, repo))
}

/// Runs this thread outside any scope until the guard drops (a read that
/// decides a scope's environment must not ask for it).
pub(crate) fn leave_scope() -> Entered {
    let previous = CURRENT.with(|current| current.replace(None));
    Entered { previous }
}

impl Scope {
    pub fn handle(&self) -> &ScopeRef {
        &self.handle
    }

    /// Runs commands on this thread in the scope until the guard drops.
    pub fn enter(&self) -> Entered {
        self.handle.enter()
    }

    /// Ends the run with its outcome (`Ok` or the error's kind).
    pub fn finish(mut self, outcome: Result<(), GitErrorKind>) {
        self.open = false;
        let handle = &self.handle.0;
        handle.inner.close_scope(handle.id, Some(outcome));
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if self.open {
            let handle = &self.handle.0;
            handle.inner.close_scope(handle.id, None);
        }
    }
}

impl ScopeRef {
    /// Runs commands on this thread in the scope until the guard drops.
    pub fn enter(&self) -> Entered {
        let previous = CURRENT.with(|current| current.replace(Some(self.clone())));
        Entered { previous }
    }

    pub fn mode(&self) -> ScopeMode {
        self.0.mode
    }

    /// Whether one of the scope's prompts waits for the user (a timer
    /// around the run can pause meanwhile).
    pub fn asking(&self) -> bool {
        let id = self.0.id;
        self.0
            .inner
            .lock()
            .prompts
            .values()
            .any(|p| p.answer.is_none() && p.waiters.contains(&id))
    }

    /// The environment for one git (or ssh) process run in the scope, or
    /// `None` when it would not change anything: no helper on disk, no
    /// listener, or a memory-only scope with nothing remembered. ssh gets
    /// the helper only when `ssh_may_ask` (asked once per scope) says its
    /// ssh names the account before a server's prompts (`ssh_version`).
    pub fn env(&self, ssh_may_ask: impl FnOnce() -> bool) -> Option<Vec<(&'static str, OsString)>> {
        let handle = &self.0;
        if handle.mode == ScopeMode::MemoryOnly && !handle.inner.remembered.load(Ordering::Acquire)
        {
            return None;
        }
        let helper = helper_path()?;
        let addr = handle.inner.listen()?;
        let process = handle.processes.fetch_add(1, Ordering::Relaxed) + 1;
        let mut env: Vec<(&'static str, OsString)> = vec![
            ("GIT_ASKPASS", helper.clone().into_os_string()),
            (ENV_ADDR, addr.to_string().into()),
            (ENV_TOKEN, handle.inner.token.clone().into()),
            (ENV_RUN, format!("{}.{process}", handle.id).into()),
        ];
        // 8.4+ asks the helper with this whatever DISPLAY says.
        if *handle.ssh_may_ask.get_or_init(ssh_may_ask) {
            env.push(("SSH_ASKPASS", helper.into_os_string()));
            env.push(("SSH_ASKPASS_REQUIRE", "force".into()));
        }
        Some(env)
    }
}

/// Puts the thread's previous scope back when dropped.
pub struct Entered {
    previous: Option<ScopeRef>,
}

impl Drop for Entered {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CURRENT.with(|current| *current.borrow_mut() = previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_32_hex_digits_and_differ() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert!(same_token(&a, &a.clone()));
        assert!(!same_token(&a, &b));
        assert!(!same_token(&a, &a[..31]));
    }

    #[test]
    fn the_listener_answers_only_known_runs_with_the_token() {
        let broker = PromptBroker::new(None);
        let addr = broker.inner.listen().expect("listen");
        assert!(addr.ip().is_loopback());
        let ask = |token: &str, run: &str| -> io::Result<Reply> {
            let mut stream = TcpStream::connect(addr)?;
            Request {
                token: token.to_owned(),
                run: run.to_owned(),
                prompt: "Password for 'https://u@h': ".to_owned(),
            }
            .write(&mut stream)?;
            Reply::read(&mut stream)
        };
        let token = broker.inner.token.clone();
        // A run that is unknown, has ended or is malformed: cancelled.
        assert_eq!(ask(&token, "999.1").unwrap(), Reply::Cancel);
        assert_eq!(ask(&token, "nonsense").unwrap(), Reply::Cancel);
        let ended = broker.scope(ScopeInfo {
            job: None,
            label: String::new(),
            repo: None,
            cancel: CancelToken::new(),
            mode: ScopeMode::Interactive,
        });
        let run = format!("{}.1", ended.handle().0.id);
        drop(ended);
        assert_eq!(ask(&token, &run).unwrap(), Reply::Cancel);
        // A memory-only run with nothing remembered: no answer, no prompt.
        let background = broker.scope(ScopeInfo {
            job: None,
            label: String::new(),
            repo: None,
            cancel: CancelToken::new(),
            mode: ScopeMode::MemoryOnly,
        });
        let run = format!("{}.1", background.handle().0.id);
        assert_eq!(ask(&token, &run).unwrap(), Reply::Cancel);
        assert!(broker.take_events().is_empty());
        // A wrong token: closed without a reply.
        assert!(ask(&"0".repeat(32), &run).is_err());
    }

    #[test]
    fn runs_are_scope_and_process() {
        assert_eq!(parse_run("12.3"), Some((12, 3)));
        for bad in ["", "12", "a.1", "1.", "1.2.3"] {
            assert_eq!(parse_run(bad), None, "{bad}");
        }
    }

    #[test]
    fn entering_a_scope_sets_and_restores_the_threads_scope() {
        let broker = PromptBroker::new(None);
        let info = |mode| ScopeInfo {
            job: None,
            label: String::new(),
            repo: None,
            cancel: CancelToken::new(),
            mode,
        };
        let outer = broker.scope(info(ScopeMode::Interactive));
        let inner = broker.scope(info(ScopeMode::MemoryOnly));
        assert!(current().is_none());
        {
            let _a = outer.enter();
            assert_eq!(current().map(|s| s.mode()), Some(ScopeMode::Interactive));
            {
                let _b = inner.enter();
                assert_eq!(current().map(|s| s.mode()), Some(ScopeMode::MemoryOnly));
                // Nothing remembered: a memory-only scope changes nothing.
                assert!(current().and_then(|s| s.env(|| true)).is_none());
            }
            assert_eq!(current().map(|s| s.mode()), Some(ScopeMode::Interactive));
            {
                // A read deciding the scope's environment runs outside it.
                let _out = leave_scope();
                assert!(current().is_none());
            }
            assert_eq!(current().map(|s| s.mode()), Some(ScopeMode::Interactive));
        }
        assert!(current().is_none());
    }
}
