//! Open in ▸'s apps (ARCHITECTURE §3.11): the apps the OS lists for each
//! file type the UI asked about, looked up one type at a time on a thread of
//! their own and kept for the session; opening a file with one of them.
//!
//! Lookups, launches and Other app… (a modal dialog on Windows) never run on
//! the job pool: a dialog left open must not hold a worker that git jobs
//! wait for. Each runs on its own short-lived thread and reports back through
//! a channel [`Runtime::poll`] drains.
//!
//! When the app comes back to the front the answers turn stale
//! ([`Runtime::mark_apps_stale`]): they stay shown, and the next request for
//! a stale type looks it up again.

use std::fmt;
use std::sync::mpsc::{self, Sender};
use std::thread;

use super::*;
use crate::open_with::{self as os, Apps, OpenWithError, OtherApp};

/// Where the apps come from: the OS ([`SystemApps`]), or a fake in tests.
/// Every call may block (COM, a modal dialog): the runtime calls them on
/// threads of their own.
pub trait AppSource: Send + Sync + fmt::Debug {
    fn apps_for(&self, path: &Path, icon_dir: Option<&Path>) -> Apps;
    fn open_with(&self, path: &Path, app_id: &str) -> Result<(), OpenWithError>;
    fn other_app(&self) -> OtherApp;
    fn open_with_other(&self, path: &Path, parent_window: i64) -> Result<(), OpenWithError>;
    fn open_with_picked(&self, path: &Path, app: &Path) -> Result<(), OpenWithError>;
}

/// The OS's apps ([`crate::open_with`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemApps;

impl AppSource for SystemApps {
    fn apps_for(&self, path: &Path, icon_dir: Option<&Path>) -> Apps {
        os::apps_for(path, icon_dir)
    }

    fn open_with(&self, path: &Path, app_id: &str) -> Result<(), OpenWithError> {
        os::open_with(path, app_id)
    }

    fn other_app(&self) -> OtherApp {
        os::other_app()
    }

    fn open_with_other(&self, path: &Path, parent_window: i64) -> Result<(), OpenWithError> {
        os::open_with_other(path, parent_window)
    }

    fn open_with_picked(&self, path: &Path, app: &Path) -> Result<(), OpenWithError> {
        os::open_with_picked(path, app)
    }
}

/// What a [`FakeApps`] was asked to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    App { path: PathBuf, id: String },
    Other { path: PathBuf, parent_window: i64 },
    Picked { path: PathBuf, app: PathBuf },
}

/// A scripted app source for tests: the apps of each type key (see
/// [`app_type_key`]; `*` for every type not listed), what Other app… does,
/// and every launch it was asked for. Opening with an id it does not list
/// fails with `NotFound`.
#[derive(Debug, Default)]
pub struct FakeApps {
    apps: HashMap<String, Apps>,
    other: Option<OtherApp>,
    launches: Mutex<Vec<Launch>>,
    lookups: Mutex<Vec<String>>,
}

impl FakeApps {
    pub fn new(apps: HashMap<String, Apps>, other: OtherApp) -> Self {
        Self {
            apps,
            other: Some(other),
            ..Self::default()
        }
    }

    /// The launches asked for so far, oldest first.
    pub fn launches(&self) -> Vec<Launch> {
        self.launches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The type keys looked up so far, oldest first.
    pub fn lookups(&self) -> Vec<String> {
        self.lookups
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, launch: Launch) {
        self.launches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(launch);
    }

    fn lists(&self, id: &str) -> bool {
        self.apps.values().any(|apps| {
            apps.default
                .iter()
                .chain(&apps.others)
                .any(|app| app.id == id)
        })
    }
}

impl AppSource for FakeApps {
    fn apps_for(&self, path: &Path, _icon_dir: Option<&Path>) -> Apps {
        let key = app_type_key(path);
        self.lookups
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(key.clone());
        self.apps
            .get(&key)
            .or_else(|| self.apps.get("*"))
            .cloned()
            .unwrap_or_default()
    }

    fn open_with(&self, path: &Path, app_id: &str) -> Result<(), OpenWithError> {
        if !self.lists(app_id) {
            return Err(OpenWithError::NotFound(app_id.to_owned()));
        }
        self.record(Launch::App {
            path: path.to_path_buf(),
            id: app_id.to_owned(),
        });
        Ok(())
    }

    fn other_app(&self) -> OtherApp {
        self.other.clone().unwrap_or(OtherApp::SystemDialog)
    }

    fn open_with_other(&self, path: &Path, parent_window: i64) -> Result<(), OpenWithError> {
        self.record(Launch::Other {
            path: path.to_path_buf(),
            parent_window,
        });
        Ok(())
    }

    fn open_with_picked(&self, path: &Path, app: &Path) -> Result<(), OpenWithError> {
        self.record(Launch::Picked {
            path: path.to_path_buf(),
            app: app.to_path_buf(),
        });
        Ok(())
    }
}

/// The key a file's apps are kept under: its extension in lower case, ""
/// for none.
pub fn app_type_key(path: &Path) -> String {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// The apps known for one type.
#[derive(Debug, Clone)]
struct Known {
    /// `None` until the first lookup lands.
    apps: Option<Apps>,
    stale: bool,
}

enum Reply {
    Looked { key: String, apps: Apps },
    Failed { key: String, error: OpenWithError },
}

#[derive(Debug)]
pub(super) struct AppBook {
    source: Arc<dyn AppSource>,
    icon_dir: Option<PathBuf>,
    known: HashMap<String, Known>,
    /// Types waiting for a lookup, with the path to look them up by.
    queue: VecDeque<(String, PathBuf)>,
    /// The type being looked up.
    looking: Option<String>,
    sender: Sender<Reply>,
    replies: Receiver<Reply>,
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reply::Looked { key, .. } => write!(f, "Looked({key})"),
            Reply::Failed { key, error } => write!(f, "Failed({key}: {error})"),
        }
    }
}

impl AppBook {
    pub(super) fn new(source: Arc<dyn AppSource>, icon_dir: Option<PathBuf>) -> Self {
        let (sender, replies) = mpsc::channel();
        Self {
            source,
            icon_dir,
            known: HashMap::new(),
            queue: VecDeque::new(),
            looking: None,
            sender,
            replies,
        }
    }

    /// The OS's apps, their icons in the cache folder.
    pub(super) fn system() -> Self {
        Self::new(Arc::new(SystemApps), os::icon_dir())
    }
}

impl Runtime {
    /// Uses `source` for Open in ▸'s apps, with icons in `icon_dir`
    /// (tests), forgetting what was looked up so far.
    pub fn set_app_source(&mut self, source: Arc<dyn AppSource>, icon_dir: Option<PathBuf>) {
        self.apps = AppBook::new(source, icon_dir);
    }

    /// Asks for the apps of `path`'s type, unless they are known and not
    /// stale or already being looked up. [`RuntimeEvent::AppsLoaded`] says
    /// when they are there ([`Runtime::apps`]).
    pub fn request_apps(&mut self, path: &Path) {
        let key = app_type_key(path);
        let book = &mut self.apps;
        if book.known.get(&key).is_some_and(|known| !known.stale)
            || book.looking.as_deref() == Some(key.as_str())
            || book.queue.iter().any(|(queued, _)| *queued == key)
        {
            return;
        }
        book.queue.push_back((key, path.to_path_buf()));
        self.start_app_lookup();
    }

    /// The apps known for `path`'s type (a stale answer included), or `None`
    /// before its first lookup lands.
    pub fn apps(&self, path: &Path) -> Option<&Apps> {
        self.apps.known.get(&app_type_key(path))?.apps.as_ref()
    }

    /// Whether `path`'s type waits for a lookup (queued or running).
    pub fn apps_pending(&self, path: &Path) -> bool {
        let key = app_type_key(path);
        self.apps.looking.as_deref() == Some(key.as_str())
            || self.apps.queue.iter().any(|(queued, _)| *queued == key)
    }

    /// Marks every type's apps stale (the app came back to the front: an
    /// app may have been installed or a default changed). They stay shown;
    /// the next request looks again.
    pub fn mark_apps_stale(&mut self) {
        for known in self.apps.known.values_mut() {
            known.stale = true;
        }
    }

    /// What Other app… does here.
    pub fn other_app(&self) -> OtherApp {
        self.apps.source.other_app()
    }

    /// Opens `path` with the app `app_id` on a thread of its own; a failure
    /// comes back as [`RuntimeEvent::OpenWithFailed`] and marks the type
    /// stale.
    pub fn open_with_app(&self, path: &Path, app_id: &str) {
        let id = app_id.to_owned();
        self.launch_app(path, move |source, path| source.open_with(path, &id));
    }

    /// Other app… on Windows: the OS's dialog over `parent_window` (an HWND),
    /// on a thread of its own (it is modal and blocks until closed).
    pub fn open_with_other(&self, path: &Path, parent_window: i64) {
        self.launch_app(path, move |source, path| {
            source.open_with_other(path, parent_window)
        });
    }

    /// Other app… elsewhere: opens `path` with the app picked in the file
    /// dialog.
    pub fn open_with_picked(&self, path: &Path, app: &Path) {
        let app = app.to_path_buf();
        self.launch_app(path, move |source, path| {
            source.open_with_picked(path, &app)
        });
    }

    fn launch_app(
        &self,
        path: &Path,
        run: impl FnOnce(&dyn AppSource, &Path) -> Result<(), OpenWithError> + Send + 'static,
    ) {
        let source = Arc::clone(&self.apps.source);
        let sender = self.apps.sender.clone();
        let path = path.to_path_buf();
        let spawned = thread::Builder::new()
            .name("gitbello-open-with".into())
            .spawn(move || {
                if let Err(error) = run(source.as_ref(), &path) {
                    let _ = sender.send(Reply::Failed {
                        key: app_type_key(&path),
                        error,
                    });
                }
            });
        if let Err(error) = spawned {
            let _ = self.apps.sender.send(Reply::Failed {
                key: String::new(),
                error: OpenWithError::Io(error),
            });
        }
    }

    fn start_app_lookup(&mut self) {
        let book = &mut self.apps;
        if book.looking.is_some() {
            return;
        }
        let Some((key, path)) = book.queue.pop_front() else {
            return;
        };
        let source = Arc::clone(&book.source);
        let icon_dir = book.icon_dir.clone();
        let sender = book.sender.clone();
        let looked = key.clone();
        let spawned = thread::Builder::new()
            .name("gitbello-apps".into())
            .spawn(move || {
                let apps = source.apps_for(&path, icon_dir.as_deref());
                let _ = sender.send(Reply::Looked { key: looked, apps });
            });
        match spawned {
            Ok(_) => book.looking = Some(key),
            // No thread now: no apps for it (the menu keeps "Default app").
            Err(_) => {
                book.known.insert(
                    key,
                    Known {
                        apps: Some(Apps::default()),
                        stale: true,
                    },
                );
            }
        }
    }

    /// Takes what lookups and launches sent back.
    pub(super) fn advance_apps(&mut self, out: &mut Vec<RuntimeEvent>) {
        while let Ok(reply) = self.apps.replies.try_recv() {
            match reply {
                Reply::Looked { key, apps } => {
                    if self.apps.looking.as_deref() == Some(key.as_str()) {
                        self.apps.looking = None;
                    }
                    self.apps.known.insert(
                        key.clone(),
                        Known {
                            apps: Some(apps),
                            stale: false,
                        },
                    );
                    out.push(RuntimeEvent::AppsLoaded { extension: key });
                }
                Reply::Failed { key, error } => {
                    if let Some(known) = self.apps.known.get_mut(&key) {
                        known.stale = true;
                    }
                    out.push(RuntimeEvent::OpenWithFailed {
                        error: error.to_string(),
                    });
                }
            }
        }
        self.start_app_lookup();
    }
}
