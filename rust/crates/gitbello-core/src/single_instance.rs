//! One gitbello at a time (docs/COMMAND.md). The first app holds a lock file
//! until it has saved everything to quit and listens on a loopback port for what later
//! launches ask it to open; its port and token are in a file beside the
//! lock that only this user can read.
//!
//! The lock says whether an app runs (the OS drops it however the app
//! ends), the listener what to do with a request.

use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{self, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::askpass::frame::{put_field, read_field};
use crate::askpass::{random_token, same_token};
use crate::open_request::OpenRequest;
use crate::paths;

/// The first field of every request; a launch from a build that writes
/// requests differently is refused.
const VERSION: &str = "gitbello-open 1";
/// More fields than any request has.
const MAX_FIELDS: usize = 8;
/// Connecting, sending and the app's answer: it answers from a thread that
/// does nothing else.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a launch waits for an app that holds the lock but takes no
/// request: one still starting or quitting.
pub const WAIT: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_millis(50);

const TAKEN: u8 = 1;

/// The files the running app is found through. Apps on different settings
/// (`GITBELLO_CONFIG`) don't see each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    lock: PathBuf,
    info: PathBuf,
}

impl Place {
    /// The app's: in the data folder, or beside a scratch config.
    pub fn of_app() -> Option<Self> {
        match env::var_os("GITBELLO_CONFIG") {
            Some(config) => Some(Self::beside(Path::new(&config))),
            None => paths::data_dir().map(|dir| Self::beside(&dir.join("app"))),
        }
    }

    /// `<path>.lock` and `<path>.instance`.
    pub fn beside(path: &Path) -> Self {
        let with = |end: &str| {
            let mut name = OsString::from(path);
            name.push(end);
            PathBuf::from(name)
        };
        Self {
            lock: with(".lock"),
            info: with(".instance"),
        }
    }

    fn open_lock(&self) -> io::Result<File> {
        if let Some(dir) = self.lock.parent() {
            fs::create_dir_all(dir)?;
        }
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.lock)
    }

    /// Whether an app holds the lock.
    fn is_held(&self) -> bool {
        // Shared, so that two launches asking don't take each other for it.
        self.open_lock()
            .is_ok_and(|f| matches!(f.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }
}

/// How the running app is reached.
struct Info {
    addr: SocketAddr,
    pid: u32,
    token: String,
}

impl Info {
    fn read(place: &Place) -> Option<Self> {
        let text = fs::read_to_string(&place.info).ok()?;
        let mut lines = text.lines();
        let addr: SocketAddr = lines.next()?.parse().ok()?;
        let pid = lines.next()?.parse().ok()?;
        let token = lines.next()?.to_owned();
        addr.ip().is_loopback().then_some(Self { addr, pid, token })
    }

    /// Replaces the file in one step, readable by this user only.
    fn write(&self, place: &Place) -> io::Result<()> {
        let mut new = place.info.clone().into_os_string();
        new.push(".new");
        let new = PathBuf::from(new);
        let _ = fs::remove_file(&new);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&new)?;
        writeln!(file, "{}\n{}\n{}", self.addr, self.pid, self.token)?;
        drop(file);
        fs::rename(&new, &place.info)
    }
}

/// The running app's side. Dropping it lets another app start.
pub struct Instance {
    place: Place,
    inner: Arc<Inner>,
    addr: SocketAddr,
    /// Held until [`Instance::release`].
    lock: Mutex<Option<File>>,
}

struct Inner {
    token: String,
    closed: AtomicBool,
    /// Whether `asked` holds anything (looked at every frame).
    waiting: AtomicBool,
    asked: Mutex<Vec<OpenRequest>>,
}

impl Instance {
    /// Becomes the running app; `None` when another one is.
    pub fn claim(place: &Place) -> io::Result<Option<Self>> {
        let lock = place.open_lock()?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(err)) => return Err(err),
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let addr = listener.local_addr()?;
        let inner = Arc::new(Inner {
            token: random_token(),
            closed: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
            asked: Mutex::default(),
        });
        Info {
            addr,
            pid: process::id(),
            token: inner.token.clone(),
        }
        .write(place)?;
        let serving = Arc::clone(&inner);
        thread::Builder::new()
            .name("open requests".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if serving.closed.load(Ordering::Acquire) {
                        return;
                    }
                    if let Ok(stream) = stream {
                        let _ = serving.serve(stream);
                    }
                }
            })?;
        Ok(Some(Self {
            place: place.clone(),
            inner,
            addr,
            lock: Mutex::new(Some(lock)),
        }))
    }

    /// What was asked since the last call, oldest first.
    pub fn take(&self) -> Vec<OpenRequest> {
        if !self.inner.waiting.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut asked = self.inner.lock();
        self.inner.waiting.store(false, Ordering::Release);
        std::mem::take(&mut *asked)
    }

    /// Takes no more requests: the app is quitting. A launch from now on
    /// waits for [`Self::release`] and starts an app of its own.
    pub fn close(&self) {
        if !self.inner.closed.swap(true, Ordering::AcqRel) {
            let _ = fs::remove_file(&self.place.info);
            // Wakes the listener so its thread ends.
            let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        }
    }

    /// Lets another app run: this one has saved everything. Its process may
    /// go on for a while (a push it waits for).
    pub fn release(&self) {
        self.close();
        let lock = self
            .lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(lock) = lock {
            // Closing alone unlocks too, on Windows in its own time.
            let _ = lock.unlock();
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.release();
    }
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<OpenRequest>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(&self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
        stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
        let Some((token, request)) = read_request(&mut stream)? else {
            return Ok(());
        };
        if !same_token(&token, &self.token) {
            return Ok(());
        }
        let mut asked = self.lock();
        // Closed between the accept and here: the launch sees no answer.
        if self.closed.load(Ordering::Acquire) {
            return Ok(());
        }
        // Answered first: a launch that has given up starts nothing here.
        stream.write_all(&[TAKEN])?;
        asked.push(request);
        self.waiting.store(true, Ordering::Release);
        Ok(())
    }
}

fn write_request(out: &mut impl Write, token: &str, request: &OpenRequest) -> io::Result<()> {
    let fields = request.fields();
    let mut buf = Vec::new();
    put_field(&mut buf, VERSION.as_bytes())?;
    put_field(&mut buf, token.as_bytes())?;
    put_field(&mut buf, fields.len().to_string().as_bytes())?;
    for field in &fields {
        put_field(&mut buf, field.as_bytes())?;
    }
    out.write_all(&buf)?;
    out.flush()
}

/// The token and the request; `None` for one this build doesn't know.
fn read_request(input: &mut impl Read) -> io::Result<Option<(String, OpenRequest)>> {
    let mut text = || -> io::Result<String> {
        String::from_utf8(read_field(input)?).map_err(|_| io::ErrorKind::InvalidData.into())
    };
    if text()? != VERSION {
        return Ok(None);
    }
    let token = text()?;
    let count: usize = text()?.parse().unwrap_or(0);
    if count > MAX_FIELDS {
        return Ok(None);
    }
    let fields = (0..count).map(|_| text()).collect::<io::Result<Vec<_>>>()?;
    Ok(OpenRequest::from_fields(&fields).map(|request| (token, request)))
}

/// What became of a request sent to the running app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    Taken,
    /// No app runs: start one.
    NotRunning,
    /// One runs and took no request for the whole wait.
    NoAnswer,
}

/// Hands `request` to the running app, waiting up to `wait` for one that is
/// starting or quitting.
pub fn send(place: &Place, request: &OpenRequest, wait: Duration) -> Sent {
    let deadline = Instant::now() + wait;
    loop {
        // The lock first: a file left by an app that crashed names a port
        // that may be someone else's now.
        if !place.is_held() {
            return Sent::NotRunning;
        }
        if Info::read(place).is_some_and(|info| ask(&info, request).is_ok()) {
            return Sent::Taken;
        }
        if Instant::now() >= deadline {
            return Sent::NoAnswer;
        }
        thread::sleep(RETRY);
    }
}

fn ask(info: &Info, request: &OpenRequest) -> io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&info.addr, ANSWER_TIMEOUT)?;
    stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
    stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
    // Before the app is asked: it brings its window up at once.
    let_come_forward(info.pid);
    write_request(&mut stream, &info.token, request)?;
    let mut answer = [0u8; 1];
    stream.read_exact(&mut answer)?;
    if answer[0] == TAKEN {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

/// How an app's launch goes on.
pub enum Launch {
    /// This is the app. `None` without a lock or a listener (a data folder
    /// that can't be written): it runs, unreachable by later launches.
    Run(Option<Instance>),
    /// The running app took the request: exit.
    HandedOver,
    /// An app runs and does not answer: say so and exit.
    NoAnswer,
}

/// An app's launch with `request`: the first one runs, a later one hands
/// its request over.
pub fn launch(place: &Place, request: &OpenRequest, wait: Duration) -> Launch {
    let deadline = Instant::now() + wait;
    loop {
        match Instance::claim(place) {
            Ok(Some(instance)) => return Launch::Run(Some(instance)),
            Err(_) => return Launch::Run(None),
            Ok(None) => {}
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match send(place, request, left) {
            Sent::Taken => return Launch::HandedOver,
            Sent::NoAnswer => return Launch::NoAnswer,
            // The other app ended, or was only a launch looking.
            Sent::NotRunning if left.is_zero() => return Launch::NoAnswer,
            Sent::NotRunning => thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// The app beside the `gitbello` command `command` (its real path).
pub fn app_beside(command: &Path) -> Option<PathBuf> {
    let dir = command.parent()?;
    let candidates = if cfg!(windows) {
        vec![dir.join("..").join("gitbello.exe")]
    } else if cfg!(target_os = "macos") {
        vec![dir.join("..").join("MacOS").join("gitbello")]
    } else {
        vec![dir.join("..").join("gitbello.x86_64")]
    };
    candidates
        .into_iter()
        .find_map(|path| fs::canonicalize(path).ok())
        .map(
            |path| match path.to_str().and_then(crate::library::without_verbatim) {
                Some(plain) => PathBuf::from(plain),
                None => path,
            },
        )
}

/// Starts the app `app` with `request` and leaves it running on its own.
pub fn start_app(app: &Path, request: &OpenRequest) -> io::Result<()> {
    let mut command = process::Command::new(app);
    command
        .args(request.app_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Not in the terminal's folder, which Windows couldn't delete then.
    if let Some(dir) = app.parent() {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        keep_own_output();
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Ctrl+C in the terminal, or closing it, is not for the app.
        command.process_group(0);
    }
    command.spawn().map(drop)
}

/// Keeps this process's input and output from the programs it starts.
/// Windows hands down every inheritable handle, also to one given others:
/// whoever reads this command's output would wait until the app quits.
#[cfg(windows)]
#[allow(unsafe_code)]
fn keep_own_output() {
    use std::os::windows::io::{AsRawHandle, RawHandle};

    #[link(name = "kernel32")]
    extern "system" {
        fn SetHandleInformation(handle: RawHandle, mask: u32, flags: u32) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 1;
    for handle in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        // SAFETY: changes a flag of a handle that is open for as long as the
        // process runs; it fails harmlessly for a missing one.
        unsafe {
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
        }
    }
}

/// Lets process `pid` bring its window to the front. Windows allows only
/// the program the user is working in to do that, or to pass it on.
#[cfg(windows)]
#[allow(unsafe_code)]
fn let_come_forward(pid: u32) {
    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(pid: u32) -> i32;
    }
    // SAFETY: takes a plain value; it fails harmlessly without the right.
    unsafe {
        AllowSetForegroundWindow(pid);
    }
}

#[cfg(not(windows))]
fn let_come_forward(_pid: u32) {}
