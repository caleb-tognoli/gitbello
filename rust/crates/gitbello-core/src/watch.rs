//! File watching (ARCHITECTURE §3.6).
//!
//! The watcher only decides *which* refreshes a change needs; status and the
//! other reads do the real work. Changes are debounced per repository, object
//! database churn is ignored, and working-tree changes that git ignores (build
//! output and the like) are dropped with one batched `git check-ignore`. While
//! tracked files keep being written, a working-tree status waits for them to
//! settle ([`BUSY_HOLD`]); other refreshes don't.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use thiserror::Error;

use crate::backend::GitBackend;
use crate::git::{CancelToken, GitError};
use crate::jobs::{RefreshKind, RefreshSet};
use crate::repo::RepoPaths;

/// Quiet time before a burst of changes is reported.
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(250);

/// The longest a status refresh waits for quiet while tracked working-tree
/// files keep changing. Reading a file another program is still writing gets
/// a half written state, and on Windows git maps the files it hashes or diffs,
/// so the writer's next truncate or resize of that file fails ("a user-mapped
/// section open", error 1224). Only tracked files hold it: `git status` lists
/// untracked files without reading them, so a log or database written nonstop
/// beside the code never does. Quiet is timed on tracked writes alone, and
/// git-dir changes (a commit, a checkout) report their other refreshes on the
/// usual cap while the status waits. Bursts of untracked or ignored files and
/// git-dir changes alone are reported after at most four quiet times.
pub const BUSY_HOLD: Duration = Duration::from_secs(30);

/// Worktree paths remembered per burst for the ignore check; beyond this the
/// burst simply counts as a status change.
const MAX_PATHS_PER_BURST: usize = 512;

/// A burst of at least this many events gets a full refresh once reported:
/// bursts this big are what overflow the OS's event buffer, and on Windows
/// notify drops the events of a full buffer without saying so.
pub const BIG_BURST: usize = 1000;

/// Queued messages taken before the bursts are judged; a queue that never
/// empties must not keep a burst past [`BUSY_HOLD`].
const MAX_QUEUED: usize = 10_000;

#[derive(Debug, Error)]
pub enum WatchError {
    #[error("cannot watch {path}: {source}")]
    Notify {
        path: PathBuf,
        #[source]
        source: notify::Error,
    },
    #[error("cannot resolve {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// What to watch for one open worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchTarget {
    /// Key reported back in change callbacks (usually the tab's path).
    pub repo: PathBuf,
    pub worktree: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
}

impl WatchTarget {
    pub fn new(repo: impl Into<PathBuf>, worktree: impl Into<PathBuf>, paths: &RepoPaths) -> Self {
        Self {
            repo: repo.into(),
            worktree: worktree.into(),
            git_dir: paths.git_dir.clone(),
            common_dir: paths.common_dir.clone(),
        }
    }

    /// Canonical paths so they compare equal to what the OS reports.
    fn canonical(&self) -> Result<Self, WatchError> {
        let canon = |path: &Path| {
            fs::canonicalize(path).map_err(|source| WatchError::Io {
                path: path.to_path_buf(),
                source,
            })
        };
        Ok(Self {
            repo: self.repo.clone(),
            worktree: canon(&self.worktree)?,
            git_dir: canon(&self.git_dir)?,
            common_dir: canon(&self.common_dir)?,
        })
    }

    /// Directories to watch recursively, without nesting.
    fn roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.worktree.clone()];
        for dir in [&self.common_dir, &self.git_dir] {
            if !roots.iter().any(|root| dir.starts_with(root)) {
                roots.push(dir.clone());
            }
        }
        roots
    }

    /// Directories to watch recursively. Watching folder by folder, only
    /// the git dirs: the worktree's folders are watched one by one.
    fn recursive_roots(&self, per_folder: bool) -> Vec<PathBuf> {
        if !per_folder {
            return self.roots();
        }
        let mut roots = vec![self.common_dir.clone()];
        if !self.git_dir.starts_with(&self.common_dir) {
            roots.push(self.git_dir.clone());
        }
        roots
    }
}

/// The worktree folders watched one by one, per repository key, and how many
/// repositories need each (linked worktrees can nest).
#[derive(Default)]
struct Folders {
    by_repo: HashMap<PathBuf, HashSet<PathBuf>>,
    needed: HashMap<PathBuf, usize>,
}

impl Folders {
    /// Records `dir` for `repo`; whether it needs a watch of its own now.
    fn add(&mut self, repo: &Path, dir: &Path) -> bool {
        if !self
            .by_repo
            .entry(repo.to_path_buf())
            .or_default()
            .insert(dir.to_path_buf())
        {
            return false;
        }
        let needed = self.needed.entry(dir.to_path_buf()).or_insert(0);
        *needed += 1;
        *needed == 1
    }

    /// Forgets `repo`'s folders; those no repository needs any more.
    fn remove_repo(&mut self, repo: &Path) -> Vec<PathBuf> {
        let mut unneeded = Vec::new();
        for dir in self.by_repo.remove(repo).unwrap_or_default() {
            if let Some(needed) = self.needed.get_mut(&dir) {
                *needed -= 1;
                if *needed == 0 {
                    self.needed.remove(&dir);
                    unneeded.push(dir);
                }
            }
        }
        unneeded
    }
}

/// What watching folder by folder shares between the watcher and its thread.
struct PerFolder {
    watcher: Arc<Mutex<RecommendedWatcher>>,
    targets: Arc<Mutex<Vec<WatchTarget>>>,
    folders: Arc<Mutex<Folders>>,
    /// Repositories whose folders could not all be watched (inotify's limit
    /// reached, say): they refresh by polling instead.
    degraded: Arc<Mutex<Vec<PathBuf>>>,
}

impl PerFolder {
    /// Watches `starts` and the folders below them in `target`'s worktree,
    /// skipping `.git` and the folders git ignores. Gives up on the first
    /// folder that cannot be watched and marks the repository degraded.
    fn walk(
        &self,
        backend: &dyn GitBackend,
        target: &WatchTarget,
        starts: Vec<PathBuf>,
        stop: &CancelToken,
    ) {
        let skip: HashSet<PathBuf> = backend
            .ignored_entries(&target.worktree, stop)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| {
                let text = slash(&path);
                let dir = text.strip_suffix('/')?;
                Some(target.worktree.join(dir))
            })
            .collect();
        let mut stack = starts;
        while let Some(dir) = stack.pop() {
            if skip.contains(&dir) || dir.file_name().is_some_and(|name| name == ".git") {
                continue;
            }
            if !dir.starts_with(&target.worktree) {
                continue;
            }
            // Closed meanwhile: stop.
            if stop.is_cancelled() {
                return;
            }
            if !self
                .targets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|t| t.repo == target.repo)
            {
                return;
            }
            let fresh = self
                .folders
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .add(&target.repo, &dir);
            if fresh {
                let watched = self
                    .watcher
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .watch(&dir, RecursiveMode::NonRecursive);
                match watched {
                    Ok(()) => {}
                    // Deleted since it was listed.
                    Err(_) if !dir.is_dir() => continue,
                    Err(_) => {
                        self.degraded
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push(target.repo.clone());
                        return;
                    }
                }
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                // Symbolic links are not followed.
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    stack.push(entry.path());
                }
            }
        }
    }
}

/// How a changed path affects a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Ignore,
    Refresh(RefreshSet),
    /// A working-tree file, relative to the worktree; needs a status refresh
    /// unless git ignores it.
    WorktreeFile(PathBuf),
}

/// Classifies an absolute, canonical `path` for `target` (also canonical).
pub fn classify(target: &WatchTarget, path: &Path) -> Change {
    let set = |kinds: &[RefreshKind]| Change::Refresh(kinds.iter().copied().collect());
    if path.extension().is_some_and(|ext| ext == "lock") {
        return Change::Ignore;
    }
    // Per-worktree git dir first (it may live inside the common dir).
    for dir in [&target.git_dir, &target.common_dir] {
        let Ok(rel) = path.strip_prefix(dir) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let first = rel.split('/').next().unwrap_or_default();
        use RefreshKind::*;
        return match first {
            "" => Change::Ignore,
            "objects" | "hooks" | "info" | "description" | "COMMIT_EDITMSG" | "gitk.cache" => {
                Change::Ignore
            }
            "index" => set(&[Status]),
            "HEAD" | "ORIG_HEAD" | "FETCH_HEAD" | "packed-refs" | "config" => set(&[Status, Refs]),
            "refs" if rel == "refs/stash" => set(&[Status, Refs, Stashes]),
            "refs" => set(&[Status, Refs]),
            "logs" if rel == "logs/refs/stash" => set(&[Stashes]),
            "logs" => Change::Ignore,
            "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "REBASE_HEAD" | "BISECT_LOG"
            | "MERGE_MSG" | "rebase-merge" | "rebase-apply" | "sequencer" => {
                set(&[Status, Operation])
            }
            // Linked worktrees are registered here. A linked target's own git
            // dir lives below it too, but matched in the first iteration.
            "worktrees" => set(&[Worktrees, WorktreeBadges]),
            _ => Change::Ignore,
        };
    }
    match path.strip_prefix(&target.worktree) {
        Ok(rel) if !rel.as_os_str().is_empty() => Change::WorktreeFile(rel.to_path_buf()),
        _ => Change::Ignore,
    }
}

/// Per repository key, the file its held status waits on.
type Held = Arc<Mutex<HashMap<PathBuf, PathBuf>>>;

struct Burst {
    /// The worktree its files are relative to.
    worktree: PathBuf,
    refresh: RefreshSet,
    files: HashSet<PathBuf>,
    overflow: bool,
    /// Changes recorded, ignored files' included (see [`BIG_BURST`]).
    events: usize,
    /// Folders made or moved into the worktree (watching folder by folder).
    new_folders: HashSet<PathBuf>,
    first: Instant,
    last: Instant,
    /// The last git-dir change (a refresh other than a file's status).
    git_last: Instant,
    /// Tracked files are still being written: the status waits for quiet, up
    /// to [`BUSY_HOLD`].
    hold: Option<Hold>,
}

/// A burst's status held while tracked files are written.
struct Hold {
    /// The burst's files already asked about, and those the index tracks.
    checked: HashSet<PathBuf>,
    tracked: HashSet<PathBuf>,
    /// The file named to the user: the first tracked one, by path.
    file: PathBuf,
    /// The last write to a tracked file (quiet is timed from it).
    last: Instant,
}

impl Hold {
    fn new(checked: HashSet<PathBuf>, tracked: HashSet<PathBuf>, now: Instant) -> Option<Self> {
        let file = tracked.iter().min()?.clone();
        Some(Self {
            checked,
            tracked,
            file,
            last: now,
        })
    }
}

/// What to do with a burst now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    Wait,
    Report,
    /// Past the usual limit while working-tree files keep changing: hold it if
    /// any of them is tracked, else report it.
    CheckHold,
}

fn due(burst: &Burst, now: Instant, debounce: Duration) -> Due {
    let age = now - burst.first;
    if let Some(hold) = &burst.hold {
        return if now - hold.last >= debounce || age >= BUSY_HOLD {
            Due::Report
        } else {
            Due::Wait
        };
    }
    if now - burst.last >= debounce {
        Due::Report
    } else if age < debounce * 4 {
        Due::Wait
    } else if burst.files.is_empty() {
        Due::Report
    } else {
        Due::CheckHold
    }
}

/// The refreshes a held burst can report now: its git-dir changes, once they
/// have been quiet for `debounce`, without the status it holds back.
fn due_early(burst: &Burst, now: Instant, debounce: Duration) -> Option<RefreshSet> {
    burst.hold.as_ref()?;
    let early = burst.refresh.without(RefreshKind::Status);
    (!early.is_empty() && now - burst.git_last >= debounce).then_some(early)
}

enum Message {
    Fs(notify::Result<notify::Event>),
    /// Watch a newly opened worktree's folders (watching folder by folder).
    Walk(PathBuf),
    Stop,
}

/// Whether worktrees are watched folder by folder by default: on Linux, where
/// a recursive watch puts an inotify watch on every folder, ignored ones
/// (`node_modules`, `target`) included, and runs out of them.
pub const PER_FOLDER: bool = cfg!(target_os = "linux");

/// Watches open worktrees and reports which refreshes they need.
pub struct RepoWatcher {
    watcher: Arc<Mutex<RecommendedWatcher>>,
    targets: Arc<Mutex<Vec<WatchTarget>>>,
    folders: Arc<Mutex<Folders>>,
    degraded: Arc<Mutex<Vec<PathBuf>>>,
    per_folder: bool,
    held: Held,
    tx: Sender<Message>,
    /// Cancelled when the watcher stops: ends the thread's git calls.
    stop: CancelToken,
    thread: Option<JoinHandle<()>>,
}

impl RepoWatcher {
    /// `on_change(repo, refreshes)` runs on the watcher thread; keep it cheap
    /// (for example, `JobScheduler::request_refresh`).
    pub fn new(
        backend: Arc<dyn GitBackend>,
        debounce: Duration,
        on_change: impl Fn(&Path, RefreshSet) + Send + 'static,
    ) -> Result<Self, WatchError> {
        Self::with_mode(backend, debounce, PER_FOLDER, on_change)
    }

    /// [`RepoWatcher::new`], watching worktrees folder by folder or not
    /// (tests run both on every platform).
    pub fn with_mode(
        backend: Arc<dyn GitBackend>,
        debounce: Duration,
        per_folder: bool,
        on_change: impl Fn(&Path, RefreshSet) + Send + 'static,
    ) -> Result<Self, WatchError> {
        let (tx, rx) = mpsc::channel::<Message>();
        let fs_tx = tx.clone();
        let watcher = notify::recommended_watcher(move |event| {
            let _ = fs_tx.send(Message::Fs(event));
        })
        .map_err(|source| WatchError::Notify {
            path: PathBuf::new(),
            source,
        })?;
        let watcher = Arc::new(Mutex::new(watcher));
        let targets = Arc::new(Mutex::new(Vec::new()));
        let folders: Arc<Mutex<Folders>> = Arc::default();
        let degraded: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let held: Held = Arc::default();
        let thread_targets = Arc::clone(&targets);
        let thread_held = Arc::clone(&held);
        let stop = CancelToken::new();
        let thread_stop = stop.clone();
        let walker = per_folder.then(|| PerFolder {
            watcher: Arc::clone(&watcher),
            targets: Arc::clone(&targets),
            folders: Arc::clone(&folders),
            degraded: Arc::clone(&degraded),
        });
        let thread = thread::Builder::new()
            .name("gitbello-watch".into())
            .spawn(move || {
                let backend: &dyn GitBackend = backend.as_ref();
                let stop = &thread_stop;
                let walk = walker.as_ref().map(|walker| {
                    move |target: &WatchTarget, starts: Vec<PathBuf>| {
                        walker.walk(backend, target, starts, stop)
                    }
                });
                Debouncer {
                    targets: &thread_targets,
                    held: &thread_held,
                    git: &Asker { backend, stop },
                    walk: walk.as_ref().map(|walk| walk as _),
                    debounce,
                    on_change: &on_change,
                    bursts: HashMap::new(),
                }
                .run(&rx)
            })
            .ok();
        Ok(Self {
            watcher,
            targets,
            folders,
            degraded,
            per_folder,
            held,
            tx,
            stop,
            thread,
        })
    }

    /// The repositories whose folders could not all be watched since the
    /// last call (watching folder by folder): they need polling.
    pub fn take_degraded(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.degraded.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The worktree folders of `repo` watched one by one (none when not
    /// watching folder by folder).
    pub fn watched_folders(&self, repo: &Path) -> Vec<PathBuf> {
        let folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        let mut dirs: Vec<PathBuf> = folders
            .by_repo
            .get(repo)
            .map(|dirs| dirs.iter().cloned().collect())
            .unwrap_or_default();
        dirs.sort();
        dirs
    }

    pub fn watch(&self, target: &WatchTarget) -> Result<(), WatchError> {
        let target = target.canonical()?;
        let mut watcher = self.watcher.lock().unwrap_or_else(PoisonError::into_inner);
        let mut targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        if targets.iter().any(|t| t.repo == target.repo) {
            return Ok(());
        }
        let per_folder = self.per_folder;
        let watched: HashSet<PathBuf> = targets
            .iter()
            .flat_map(|t| t.recursive_roots(per_folder))
            .collect();
        for root in target.recursive_roots(per_folder) {
            if watched.iter().any(|w| root.starts_with(w)) {
                continue;
            }
            watcher
                .watch(&root, RecursiveMode::Recursive)
                .map_err(|source| WatchError::Notify {
                    path: root.clone(),
                    source,
                })?;
        }
        let repo = target.repo.clone();
        targets.push(target);
        if per_folder {
            // The walk asks git which folders are ignored: off this thread.
            let _ = self.tx.send(Message::Walk(repo));
        }
        Ok(())
    }

    /// The tracked file (relative to the worktree) still being written while
    /// `repo`'s status refresh waits for it to settle, if one does.
    pub fn held_file(&self, repo: &Path) -> Option<PathBuf> {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(repo)
            .cloned()
    }

    pub fn unwatch(&self, repo: &Path) {
        let mut watcher = self.watcher.lock().unwrap_or_else(PoisonError::into_inner);
        let mut targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(pos) = targets.iter().position(|t| t.repo == repo) else {
            return;
        };
        let removed = targets.remove(pos);
        set_held(&self.held, repo, None);
        let per_folder = self.per_folder;
        let still_needed: HashSet<PathBuf> = targets
            .iter()
            .flat_map(|t| t.recursive_roots(per_folder))
            .collect();
        for root in removed.recursive_roots(per_folder) {
            if !still_needed.iter().any(|w| root.starts_with(w)) {
                let _ = watcher.unwatch(&root);
            }
        }
        let unneeded = self
            .folders
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove_repo(repo);
        for dir in unneeded {
            let _ = watcher.unwatch(&dir);
        }
    }
}

impl RepoWatcher {
    /// Stops watching and waits `grace` at most for the thread (reading the
    /// files of a dead network folder can hold it). Returns whether it ended.
    pub fn stop(mut self, grace: Duration) -> bool {
        self.signal_stop();
        let deadline = Instant::now() + grace;
        let Some(thread) = self.thread.take() else {
            return true;
        };
        while !thread.is_finished() {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(2));
        }
        let _ = thread.join();
        true
    }

    fn signal_stop(&self) {
        self.stop.cancel();
        let _ = self.tx.send(Message::Stop);
    }
}

impl Drop for RepoWatcher {
    fn drop(&mut self) {
        self.signal_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the debouncer asks git about a burst's files (tests answer slowly).
trait AskGit {
    fn ask_tracked(&self, repo: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, GitError>;
    fn ask_ignored(&self, repo: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, GitError>;
}

/// Asks the backend until the watcher stops.
struct Asker<'a> {
    backend: &'a dyn GitBackend,
    stop: &'a CancelToken,
}

impl AskGit for Asker<'_> {
    fn ask_tracked(&self, repo: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, GitError> {
        self.backend.tracked(repo, paths, self.stop)
    }

    fn ask_ignored(&self, repo: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, GitError> {
        self.backend.ignored(repo, paths, self.stop)
    }
}

/// Watches the folders given and the ones below them in a target's worktree.
type Walk<'a> = &'a dyn Fn(&WatchTarget, Vec<PathBuf>);

/// The watcher thread's state: the open bursts and what it reports them with.
struct Debouncer<'a> {
    targets: &'a Mutex<Vec<WatchTarget>>,
    held: &'a Mutex<HashMap<PathBuf, PathBuf>>,
    git: &'a dyn AskGit,
    /// Set when watching folder by folder.
    walk: Option<Walk<'a>>,
    debounce: Duration,
    on_change: &'a dyn Fn(&Path, RefreshSet),
    bursts: HashMap<PathBuf, Burst>,
}

impl Debouncer<'_> {
    fn run(&mut self, rx: &Receiver<Message>) {
        while self.turn(rx) {}
    }

    /// Waits a moment for a message, takes it and the ones queued behind it,
    /// then reports the bursts that are due. False once the watcher stops.
    ///
    /// The queue is emptied first: events pile up while git answers, a walk
    /// runs or a busy machine keeps this thread waiting. Judged on the first of
    /// them alone, which may be no change (a file opened), a burst looks quiet
    /// for as long as that took with the writes right behind it.
    fn turn(&mut self, rx: &Receiver<Message>) -> bool {
        match rx.recv_timeout(self.debounce / 4) {
            Ok(message) => {
                if !self.take(message) {
                    return false;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => {}
        }
        for message in rx.try_iter().take(MAX_QUEUED) {
            if !self.take(message) {
                return false;
            }
        }
        self.judge(Instant::now());
        true
    }

    /// Records a message in the bursts. False when it stops the watcher.
    fn take(&mut self, message: Message) -> bool {
        match message {
            Message::Stop => return false,
            Message::Walk(repo) => {
                let target = targets_now(self.targets)
                    .into_iter()
                    .find(|t| t.repo == repo);
                if let (Some(walk), Some(target)) = (self.walk, target) {
                    walk(&target, vec![target.worktree.clone()]);
                }
            }
            // The OS dropped events (inotify overflow, FSEvents rescan) or the
            // watcher failed: anything may have changed.
            Message::Fs(Ok(event)) if event.need_rescan() => {
                record_missed(&mut self.bursts, &targets_now(self.targets), &event.paths);
            }
            Message::Fs(Err(error)) => {
                record_missed(&mut self.bursts, &targets_now(self.targets), &error.paths);
            }
            Message::Fs(Ok(event)) if !changes_content(&event.kind) => {}
            Message::Fs(Ok(event)) => {
                let targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
                let new_folder = self.walk.is_some() && may_add_folder(&event.kind);
                for path in &event.paths {
                    let folder = new_folder && path.is_dir();
                    for target in targets.iter() {
                        let change = classify(target, path);
                        let in_worktree = matches!(change, Change::WorktreeFile(_));
                        record(&mut self.bursts, target, change);
                        if folder && in_worktree {
                            if let Some(burst) = self.bursts.get_mut(&target.repo) {
                                burst.new_folders.insert(path.clone());
                            }
                        }
                    }
                }
            }
        }
        true
    }

    /// Reports the bursts due at `now`, and holds those with tracked files
    /// still being written.
    fn judge(&mut self, now: Instant) {
        let mut ready = Vec::new();
        for (repo, burst) in self.bursts.iter_mut() {
            if let Some(hold) = &mut burst.hold {
                check_new_files(self.git, repo, &burst.files, hold, now);
            }
            if let Some(early) = due_early(burst, now, self.debounce) {
                // Only the held status stays behind.
                burst.refresh = if burst.refresh.contains(RefreshKind::Status) {
                    RefreshSet::EMPTY.with(RefreshKind::Status)
                } else {
                    RefreshSet::EMPTY
                };
                (self.on_change)(repo, early);
            }
            let mut verdict = due(burst, now, self.debounce);
            if verdict == Due::Report && count_late_writes(burst, now, self.debounce) {
                verdict = due(burst, now, self.debounce);
            }
            match verdict {
                Due::Wait => {}
                Due::Report => ready.push(repo.clone()),
                Due::CheckHold => {
                    let tracked = tracked_files(self.git, repo, &burst.files);
                    match Hold::new(burst.files.clone(), tracked, now) {
                        Some(hold) => {
                            set_held(self.held, repo, Some(&hold.file));
                            burst.hold = Some(hold);
                        }
                        None => ready.push(repo.clone()),
                    }
                }
            }
        }
        for repo in ready {
            if let Some(burst) = self.bursts.remove(&repo) {
                self.report(&repo, burst);
            }
        }
    }

    fn report(&self, repo: &Path, burst: Burst) {
        // Watch the burst's new folders before the refresh reads them, so
        // what is written there next is not missed.
        if let Some(walk) = self.walk.filter(|_| !burst.new_folders.is_empty()) {
            if let Some(target) = targets_now(self.targets)
                .into_iter()
                .find(|t| t.repo == repo)
            {
                walk(&target, burst.new_folders.into_iter().collect());
            }
        }
        let mut refresh = burst.refresh;
        if burst.events >= BIG_BURST {
            refresh = RefreshSet::all();
        }
        if burst.hold.is_some() {
            set_held(self.held, repo, None);
        }
        if !refresh.contains(RefreshKind::Status)
            && (burst.hold.is_some()
                || burst.overflow
                || has_unignored(self.git, repo, &burst.files))
        {
            refresh = refresh.with(RefreshKind::Status);
        }
        if !refresh.is_empty() {
            (self.on_change)(repo, refresh);
        }
    }
}

/// Asks the disk whether a burst without a recent event is really quiet: the
/// OS can deliver a write's event later than the debounce. Counts the newest
/// write to one of its files (held: its tracked ones) within `debounce` as the
/// burst's last, and says whether there was one. A file time ahead of this
/// machine's clock (a network drive's) says nothing.
fn count_late_writes(burst: &mut Burst, now: Instant, debounce: Duration) -> bool {
    let files = match &burst.hold {
        Some(hold) => &hold.tracked,
        None => &burst.files,
    };
    let newest = files
        .iter()
        .filter_map(|file| fs::symlink_metadata(burst.worktree.join(file)).ok())
        .filter(|meta| !meta.is_dir())
        .filter_map(|meta| meta.modified().ok()?.elapsed().ok())
        .min();
    let Some(written) = newest
        .filter(|age| *age < debounce)
        .and_then(|age| now.checked_sub(age))
    else {
        return false;
    };
    match &mut burst.hold {
        Some(hold) => hold.last = written,
        None => burst.last = written,
    }
    true
}

/// The tracked ones among `files`. Errors count every file as tracked (a
/// status then waits for quiet, as it should for a file being written).
fn tracked_files(git: &dyn AskGit, repo: &Path, files: &HashSet<PathBuf>) -> HashSet<PathBuf> {
    let paths: Vec<PathBuf> = files.iter().cloned().collect();
    match git.ask_tracked(repo, &paths) {
        Ok(tracked) => tracked.into_iter().collect(),
        Err(_) => files.clone(),
    }
}

/// Asks about the files a held burst saw since it was last checked; a tracked
/// one among them was just written, so the quiet starts again.
fn check_new_files(
    git: &dyn AskGit,
    repo: &Path,
    files: &HashSet<PathBuf>,
    hold: &mut Hold,
    now: Instant,
) {
    let new: HashSet<PathBuf> = files.difference(&hold.checked).cloned().collect();
    if new.is_empty() {
        return;
    }
    let tracked = tracked_files(git, repo, &new);
    if !tracked.is_empty() {
        hold.last = now;
        hold.tracked.extend(tracked);
    }
    hold.checked.extend(new);
}

fn set_held(held: &Mutex<HashMap<PathBuf, PathBuf>>, repo: &Path, file: Option<&Path>) {
    let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
    match file {
        Some(file) => held.insert(repo.to_path_buf(), file.to_path_buf()),
        None => held.remove(repo),
    };
}

fn targets_now(targets: &Mutex<Vec<WatchTarget>>) -> Vec<WatchTarget> {
    targets
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The targets that may have missed events at `paths` (from a rescan flag or a
/// watcher error): those whose watched roots hold one of them, or every target
/// when the OS gave no paths. Each then needs a full refresh. Windows reports no
/// overflow through notify: there a [`BIG_BURST`] gets one instead.
fn missed_targets<'a>(targets: &'a [WatchTarget], paths: &[PathBuf]) -> Vec<&'a WatchTarget> {
    targets
        .iter()
        .filter(|target| {
            paths.is_empty()
                || target.roots().iter().any(|root| {
                    paths
                        .iter()
                        .any(|path| path.starts_with(root) || root.starts_with(path))
                })
        })
        .collect()
}

fn record_missed(bursts: &mut HashMap<PathBuf, Burst>, targets: &[WatchTarget], paths: &[PathBuf]) {
    for target in missed_targets(targets, paths) {
        record(bursts, target, Change::Refresh(RefreshSet::all()));
    }
}

/// Whether an event can put a new folder in the tree (made, or moved in).
fn may_add_folder(kind: &EventKind) -> bool {
    use notify::event::{CreateKind, ModifyKind, RenameMode};
    matches!(
        kind,
        EventKind::Create(CreateKind::Folder | CreateKind::Any)
            | EventKind::Modify(ModifyKind::Name(
                RenameMode::To | RenameMode::Both | RenameMode::Any
            ))
    )
}

/// Whether an event can mean changed content. inotify also reports reads
/// (open, close without writing); counting those would make our own git reads
/// trigger more refreshes, forever.
fn changes_content(kind: &EventKind) -> bool {
    match kind {
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_) => false,
        _ => true,
    }
}

fn record(bursts: &mut HashMap<PathBuf, Burst>, target: &WatchTarget, change: Change) {
    if change == Change::Ignore {
        return;
    }
    let now = Instant::now();
    let burst = bursts.entry(target.repo.clone()).or_insert_with(|| Burst {
        worktree: target.worktree.clone(),
        refresh: RefreshSet::EMPTY,
        files: HashSet::new(),
        overflow: false,
        events: 0,
        new_folders: HashSet::new(),
        first: now,
        last: now,
        git_last: now,
        hold: None,
    });
    burst.last = now;
    burst.events += 1;
    match change {
        Change::Refresh(set) => {
            burst.refresh = burst.refresh.union(set);
            burst.git_last = now;
        }
        Change::WorktreeFile(path) => {
            if let Some(hold) = &mut burst.hold {
                if hold.tracked.contains(&path) {
                    hold.last = now;
                }
            }
            if burst.files.len() < MAX_PATHS_PER_BURST {
                burst.files.insert(path);
            } else {
                burst.overflow = true;
            }
        }
        Change::Ignore => {}
    }
}

/// Whether any of `files` is not ignored by git. Errors count as changes.
fn has_unignored(git: &dyn AskGit, repo: &Path, files: &HashSet<PathBuf>) -> bool {
    if files.is_empty() {
        return false;
    }
    let paths: Vec<PathBuf> = files.iter().cloned().collect();
    match git.ask_ignored(repo, &paths) {
        Ok(ignored) => {
            let ignored: HashSet<String> = ignored.iter().map(|p| slash(p)).collect();
            paths.iter().any(|p| !ignored.contains(&slash(p)))
        }
        Err(_) => true,
    }
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> WatchTarget {
        WatchTarget {
            repo: PathBuf::from("/r"),
            worktree: PathBuf::from("/r"),
            git_dir: PathBuf::from("/r/.git"),
            common_dir: PathBuf::from("/r/.git"),
        }
    }

    fn linked() -> WatchTarget {
        WatchTarget {
            repo: PathBuf::from("/wt"),
            worktree: PathBuf::from("/wt"),
            git_dir: PathBuf::from("/r/.git/worktrees/wt"),
            common_dir: PathBuf::from("/r/.git"),
        }
    }

    fn repos(targets: Vec<&WatchTarget>) -> Vec<&Path> {
        targets.iter().map(|t| t.repo.as_path()).collect()
    }

    #[test]
    fn missed_events_refresh_the_targets_whose_roots_hold_them() {
        let other = WatchTarget {
            repo: PathBuf::from("/o"),
            worktree: PathBuf::from("/o"),
            git_dir: PathBuf::from("/o/.git"),
            common_dir: PathBuf::from("/o/.git"),
        };
        let targets = [target(), linked(), other];
        let missed = |paths: &[&str]| {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            repos(missed_targets(&targets, &paths))
        };
        // No paths (an inotify queue overflow): everything.
        assert_eq!(
            missed(&[]),
            [Path::new("/r"), Path::new("/wt"), Path::new("/o")]
        );
        // A linked worktree's files are its own.
        assert_eq!(missed(&["/wt/src/a.rs"]), [Path::new("/wt")]);
        // The shared git dir belongs to both worktrees.
        assert_eq!(
            missed(&["/r/.git/refs/heads"]),
            [Path::new("/r"), Path::new("/wt")]
        );
        // A rescan of a folder above a root covers it.
        assert_eq!(missed(&["/o"]), [Path::new("/o")]);
        assert!(missed(&["/elsewhere"]).is_empty());
    }

    /// A burst `age_ms` old, its last event `quiet_ms` ago; `held`: holding
    /// on its files, its last tracked write `quiet_ms` ago too.
    fn burst(files: &[&str], age_ms: u64, quiet_ms: u64, held: bool) -> (Burst, Instant) {
        let first = Instant::now();
        let now = first + Duration::from_millis(age_ms);
        let last = now - Duration::from_millis(quiet_ms);
        let files: HashSet<PathBuf> = files.iter().map(PathBuf::from).collect();
        let hold = if held {
            Hold::new(files.clone(), files.clone(), last)
        } else {
            None
        };
        let burst = Burst {
            worktree: PathBuf::from("/r"),
            refresh: RefreshSet::EMPTY,
            files,
            overflow: false,
            events: 0,
            new_folders: HashSet::new(),
            first,
            last,
            git_last: first,
            hold,
        };
        (burst, now)
    }

    #[test]
    fn busy_working_trees_are_held_until_quiet() {
        let debounce = Duration::from_millis(250);
        let at = |files: &[&str], age, quiet, held| {
            let (b, now) = burst(files, age, quiet, held);
            due(&b, now, debounce)
        };
        // Quiet: reported, held or not.
        assert_eq!(at(&["a"], 300, 250, false), Due::Report);
        assert_eq!(at(&["a"], 20_000, 250, true), Due::Report);
        // Still changing, under four quiet times: wait.
        assert_eq!(at(&["a"], 900, 10, false), Due::Wait);
        // Past them: git-dir changes alone are reported, files are checked.
        assert_eq!(at(&[], 1_000, 10, false), Due::Report);
        assert_eq!(at(&["a"], 1_000, 10, false), Due::CheckHold);
        // Held: wait while files keep changing, up to the hold.
        assert_eq!(at(&["a"], 29_000, 10, true), Due::Wait);
        assert_eq!(at(&["a"], 30_000, 10, true), Due::Report);
    }

    #[test]
    fn a_hold_times_quiet_on_tracked_writes_alone() {
        let debounce = Duration::from_millis(250);
        let (mut b, now) = burst(&["a.c", "app.log"], 5_000, 10, false);
        // Only a.c is tracked; it was last written 300 ms ago, while the log
        // was written 10 ms ago.
        let tracked: HashSet<PathBuf> = [PathBuf::from("a.c")].into();
        b.hold = Hold::new(b.files.clone(), tracked, now - Duration::from_millis(300));
        assert_eq!(due(&b, now, debounce), Due::Report);
        assert_eq!(
            b.hold.as_ref().map(|h| h.file.clone()),
            Some(PathBuf::from("a.c"))
        );
        // No tracked file: no hold.
        assert!(Hold::new(b.files.clone(), HashSet::new(), now).is_none());
    }

    #[test]
    fn a_held_burst_reports_git_dir_changes_without_its_status() {
        use RefreshKind::*;
        let debounce = Duration::from_millis(250);
        let (mut b, now) = burst(&["a.c"], 5_000, 10, true);
        b.refresh = [Status, Refs].into_iter().collect();
        // The git-dir change is still settling.
        b.git_last = now - Duration::from_millis(100);
        assert_eq!(due_early(&b, now, debounce), None);
        b.git_last = now - Duration::from_millis(300);
        assert_eq!(
            due_early(&b, now, debounce),
            Some(RefreshSet::EMPTY.with(Refs))
        );
        // A status alone waits; an unheld burst reports everything together.
        b.refresh = RefreshSet::EMPTY.with(Status);
        assert_eq!(due_early(&b, now, debounce), None);
        b.refresh = [Status, Refs].into_iter().collect();
        b.hold = None;
        assert_eq!(due_early(&b, now, debounce), None);
    }

    /// A git that tracks every file and ignores none; asked what is tracked,
    /// it takes `takes` while `queued` events arrive.
    struct SlowGit {
        takes: Duration,
        queued: Mutex<Vec<notify::Event>>,
        tx: Sender<Message>,
    }

    impl AskGit for SlowGit {
        fn ask_tracked(&self, _: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, GitError> {
            thread::sleep(self.takes);
            for event in self.queued.lock().expect("queued").drain(..) {
                self.tx.send(Message::Fs(Ok(event))).expect("send");
            }
            Ok(paths.to_vec())
        }

        fn ask_ignored(&self, _: &Path, _: &[PathBuf]) -> Result<Vec<PathBuf>, GitError> {
            Ok(Vec::new())
        }
    }

    const DEBOUNCE: Duration = Duration::from_millis(400);

    /// Runs `check` with a debouncer (400 ms) of one repository at `root`,
    /// its message queue and what it reported.
    fn with_debouncer(
        root: &Path,
        takes: Duration,
        queued: Vec<notify::Event>,
        check: impl FnOnce(&mut Debouncer, &Receiver<Message>, &Mutex<Vec<RefreshSet>>),
    ) {
        let targets = Mutex::new(vec![WatchTarget {
            repo: root.to_path_buf(),
            worktree: root.to_path_buf(),
            git_dir: root.join(".git"),
            common_dir: root.join(".git"),
        }]);
        let (tx, rx) = mpsc::channel();
        let git = SlowGit {
            takes,
            queued: Mutex::new(queued),
            tx,
        };
        let held = Mutex::default();
        let reports = Mutex::new(Vec::new());
        let mut debouncer = Debouncer {
            targets: &targets,
            held: &held,
            git: &git,
            walk: None,
            debounce: DEBOUNCE,
            on_change: &|_, set| reports.lock().expect("reports").push(set),
            bursts: HashMap::new(),
        };
        check(&mut debouncer, &rx, &reports);
    }

    fn event(kind: EventKind, path: PathBuf) -> notify::Event {
        notify::Event::new(kind).add_path(path)
    }

    /// Writes that queued up while the thread was away (here: waiting for git)
    /// count before the burst is judged again. The first event queued is a file
    /// being opened, which is no change: judged after that one alone, the last
    /// write looked as old as the wait and the status ran mid-write.
    #[test]
    fn writes_queued_behind_a_slow_git_answer_keep_the_status_held() {
        use notify::event::ModifyKind;
        let root = Path::new("/r");
        let file = root.join("a.txt");
        let queued = vec![
            event(
                EventKind::Access(AccessKind::Open(AccessMode::Any)),
                file.clone(),
            ),
            event(EventKind::Modify(ModifyKind::Any), file.clone()),
        ];
        with_debouncer(root, DEBOUNCE * 3 / 2, queued, |debouncer, rx, reports| {
            // Past four quiet times, just written: git is asked.
            let (mut b, now) = burst(&["a.txt"], 0, 0, false);
            b.first = now - DEBOUNCE * 4;
            debouncer.bursts.insert(root.to_path_buf(), b);
            debouncer.judge(now);
            assert!(debouncer.bursts[root].hold.is_some());
            assert!(debouncer.turn(rx));
            assert_eq!(*reports.lock().expect("reports"), []);
            assert_eq!(
                debouncer.held.lock().expect("held").get(root),
                Some(&PathBuf::from("a.txt"))
            );
        });
    }

    /// Events the OS delivers late are not quiet: a burst without an event for
    /// a debounce waits while its file on disk was written since, held or not,
    /// and is reported once the file is that old too.
    #[test]
    fn a_file_written_since_its_last_event_is_not_quiet() {
        let root = std::env::temp_dir().join(format!("gitbello-watch-{}", std::process::id()));
        fs::create_dir_all(&root).expect("folder");
        let file = root.join("a.txt");
        for held in [false, true] {
            with_debouncer(
                &root,
                Duration::ZERO,
                Vec::new(),
                |debouncer, _, reports| {
                    fs::write(&file, "half").expect("write");
                    let (mut b, now) = burst(&["a.txt"], 5_000, 1_000, held);
                    // `burst` starts now: move it into the past.
                    let back = Duration::from_secs(5);
                    (b.first, b.last, b.git_last) =
                        (b.first - back, b.last - back, b.git_last - back);
                    if let Some(hold) = &mut b.hold {
                        hold.last -= back;
                    }
                    b.worktree = root.clone();
                    debouncer.bursts.insert(root.clone(), b);
                    debouncer.judge(now - back);
                    assert_eq!(*reports.lock().expect("reports"), [], "held: {held}");
                    assert!(debouncer.bursts[&root].hold.is_some(), "held: {held}");
                    let old = std::time::SystemTime::now() - DEBOUNCE * 2;
                    fs::File::options()
                        .write(true)
                        .open(&file)
                        .and_then(|file| file.set_modified(old))
                        .expect("set time");
                    debouncer.judge(now - back + DEBOUNCE);
                    assert_eq!(
                        *reports.lock().expect("reports"),
                        [RefreshSet::EMPTY.with(RefreshKind::Status)],
                        "held: {held}"
                    );
                },
            );
        }
        fs::remove_dir_all(&root).expect("remove folder");
    }

    #[test]
    fn a_missed_event_records_a_full_refresh() {
        let targets = [target(), linked()];
        let mut bursts = HashMap::new();
        record_missed(&mut bursts, &targets, &[PathBuf::from("/wt/x")]);
        assert_eq!(bursts.len(), 1);
        assert_eq!(bursts[Path::new("/wt")].refresh, RefreshSet::all());
        let rescan = notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        assert!(rescan.need_rescan() && changes_content(&rescan.kind));
    }

    fn kinds(change: Change) -> Vec<RefreshKind> {
        match change {
            Change::Refresh(set) => set.iter().collect(),
            other => panic!("expected refresh, got {other:?}"),
        }
    }

    #[test]
    fn classifies_git_dir_files() {
        use RefreshKind::*;
        let t = target();
        let c = |p: &str| classify(&t, Path::new(p));
        assert_eq!(kinds(c("/r/.git/index")), [Status]);
        assert_eq!(kinds(c("/r/.git/HEAD")), [Status, Refs]);
        assert_eq!(kinds(c("/r/.git/refs/heads/feature/x")), [Status, Refs]);
        assert_eq!(kinds(c("/r/.git/refs/stash")), [Status, Refs, Stashes]);
        assert_eq!(kinds(c("/r/.git/logs/refs/stash")), [Stashes]);
        assert_eq!(kinds(c("/r/.git/MERGE_HEAD")), [Status, Operation]);
        assert_eq!(kinds(c("/r/.git/rebase-merge/done")), [Status, Operation]);
        assert_eq!(
            kinds(c("/r/.git/worktrees/wt/HEAD")),
            [Worktrees, WorktreeBadges]
        );
        for ignored in [
            "/r/.git/objects/ab/cdef",
            "/r/.git/index.lock",
            "/r/.git/refs/heads/main.lock",
            "/r/.git/logs/HEAD",
            "/r/.git/hooks/pre-commit",
            "/r/.git",
            "/elsewhere/file",
        ] {
            assert_eq!(c(ignored), Change::Ignore, "{ignored}");
        }
        assert_eq!(
            c("/r/src/main.rs"),
            Change::WorktreeFile(PathBuf::from("src/main.rs"))
        );
    }

    #[test]
    fn classifies_linked_worktree_paths() {
        use RefreshKind::*;
        let t = linked();
        let c = |p: &str| classify(&t, Path::new(p));
        // Its own index and HEAD live under the common dir's worktrees/.
        assert_eq!(kinds(c("/r/.git/worktrees/wt/index")), [Status]);
        assert_eq!(kinds(c("/r/.git/worktrees/wt/HEAD")), [Status, Refs]);
        // Shared refs still matter.
        assert_eq!(kinds(c("/r/.git/refs/heads/main")), [Status, Refs]);
        // Other worktrees' registrations are worktree-list changes.
        assert_eq!(
            kinds(c("/r/.git/worktrees/other/HEAD")),
            [Worktrees, WorktreeBadges]
        );
        assert_eq!(c("/wt/a.txt"), Change::WorktreeFile(PathBuf::from("a.txt")));
        // The main worktree's files are not this target's business.
        assert_eq!(c("/r/a.txt"), Change::Ignore);
    }

    #[test]
    fn reads_are_not_changes() {
        use notify::event::{CreateKind, ModifyKind};
        assert!(!changes_content(&EventKind::Access(AccessKind::Open(
            AccessMode::Any
        ))));
        assert!(!changes_content(&EventKind::Access(AccessKind::Close(
            AccessMode::Read
        ))));
        assert!(changes_content(&EventKind::Access(AccessKind::Close(
            AccessMode::Write
        ))));
        assert!(changes_content(&EventKind::Modify(ModifyKind::Any)));
        assert!(changes_content(&EventKind::Create(CreateKind::File)));
    }

    #[test]
    fn roots_do_not_nest() {
        assert_eq!(target().roots(), [PathBuf::from("/r")]);
        assert_eq!(
            linked().roots(),
            [PathBuf::from("/wt"), PathBuf::from("/r/.git")]
        );
    }
}
