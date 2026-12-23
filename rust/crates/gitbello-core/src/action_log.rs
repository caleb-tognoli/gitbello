//! What gitbello did (docs/GIT_LOG.md): one [`Run`] per job, with the git
//! commands it ran and what they printed. Actions (what the user asked for)
//! and failures are appended to a file and kept [`KEEP_DAYS`]; background
//! work that went well stays in memory for this run of the app.

mod file;
mod text;
mod timeline;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::{Access, CommandFinished, CommandOutcome, GitError, GitErrorKind};

pub use file::FILE_NAME;
pub use text::{clean_output, mask_secrets};
pub use timeline::{Filter, Row, RowKind, Timeline};

/// How long the file keeps an entry.
pub const KEEP_DAYS: i64 = 14;
/// Finished background runs kept in memory.
const MAX_BACKGROUND: usize = 3000;
/// Runs of this session start here, after every one read from the file.
const FIRST_LIVE_ID: u64 = 1 << 32;

/// What kind of thing an action acted on (picks its icon and wording).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Branch,
    Tag,
    Remote,
    Commit,
    File,
    Shelf,
    Worktree,
}

impl ObjectKind {
    pub const ALL: [Self; 7] = [
        Self::Branch,
        Self::Tag,
        Self::Remote,
        Self::Commit,
        Self::File,
        Self::Shelf,
        Self::Worktree,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Branch => "branch",
            Self::Tag => "tag",
            Self::Remote => "remote",
            Self::Commit => "commit",
            Self::File => "file",
            Self::Shelf => "shelf",
            Self::Worktree => "worktree",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }
}

/// What an action acted on: "main", a commit's subject, 3 files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub kind: ObjectKind,
    /// The first one's name.
    pub name: String,
    /// How many there are.
    pub count: usize,
}

impl Object {
    pub fn one(kind: ObjectKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
            count: 1,
        }
    }

    /// `None` for no names.
    pub fn many<S: AsRef<str>>(kind: ObjectKind, names: &[S]) -> Option<Self> {
        let first = names.first()?;
        Some(Self {
            kind,
            name: first.as_ref().to_owned(),
            count: names.len(),
        })
    }

    pub fn files<P: AsRef<Path>>(paths: &[P]) -> Option<Self> {
        let first = paths.first()?;
        Some(Self {
            kind: ObjectKind::File,
            name: first.as_ref().to_string_lossy().replace('\\', "/"),
            count: paths.len(),
        })
    }

    /// A commit, by the first line of its message.
    pub fn subject(message: &str) -> Option<Self> {
        let subject = message.lines().map(str::trim).find(|l| !l.is_empty())?;
        Some(Self::one(ObjectKind::Commit, subject))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Running,
    Succeeded,
    /// With the error's kind and first line.
    Failed {
        kind: GitErrorKind,
        message: String,
    },
    Cancelled,
}

/// A git command an action ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCommand {
    /// The git arguments (without the global flags), secrets masked.
    pub command: String,
    /// It can change the repository or a remote; the others are checks.
    pub writes: bool,
    pub duration_ms: u64,
    pub exit_code: Option<i32>,
    pub outcome: CommandOutcome,
    pub output: String,
}

/// A job gitbello ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Grows with each run; those read from the file come first.
    pub id: u64,
    /// The job's label ("push").
    pub label: String,
    pub object: Option<Object>,
    /// The worktree it ran in.
    pub repo: PathBuf,
    /// Its repository's main worktree, where known.
    pub repository: PathBuf,
    /// The user asked for it (or it changed something), rather than work
    /// gitbello does by itself.
    pub action: bool,
    /// Unix milliseconds.
    pub started_ms: i64,
    pub duration_ms: u64,
    pub state: RunState,
    pub commands: Vec<RunCommand>,
    /// The commands git runs right now, secrets masked.
    pub current: Vec<String>,
    /// The scheduler's job, for one of this run of the app.
    pub job: Option<u64>,
}

impl Run {
    pub fn failed(&self) -> bool {
        matches!(self.state, RunState::Failed { .. })
    }

    pub fn running(&self) -> bool {
        self.state == RunState::Running
    }

    /// Kept in the file: actions and anything that failed.
    fn lasting(&self) -> bool {
        self.action || self.failed()
    }

    /// Whether command `index` stands on its own in the details: it changes
    /// something, or it is what made the run fail. The rest are checks.
    pub fn stands_out(&self, index: usize) -> bool {
        let Some(command) = self.commands.get(index) else {
            return false;
        };
        if command.writes {
            return true;
        }
        let failed = |c: &RunCommand| matches!(c.outcome, CommandOutcome::Failed(_));
        self.failed() && failed(command) && self.commands[index + 1..].iter().all(|c| !failed(c))
    }

    /// The command that says most about the run: the one it is named after
    /// ("commit", rather than the `reset` tidying up after it), else the
    /// last that changes something, else the last one.
    pub fn main_command(&self) -> Option<&RunCommand> {
        let first = |text: &str| text.split(' ').next().unwrap_or("").to_owned();
        let name = first(&self.label);
        let writes = || self.commands.iter().filter(|c| c.writes);
        writes()
            .rfind(|c| first(&c.command) == name)
            .or_else(|| writes().next_back())
            .or_else(|| self.commands.last())
    }

    /// Every command as typed in a terminal, one per line.
    pub fn commands_text(&self) -> String {
        let lines: Vec<String> = self
            .commands
            .iter()
            .map(|c| format!("git {}", c.command))
            .collect();
        lines.join("\n")
    }

    /// What git printed, command by command, without the commands.
    pub fn output_text(&self) -> String {
        let parts: Vec<&str> = self
            .commands
            .iter()
            .map(|c| c.output.as_str())
            .filter(|o| !o.is_empty())
            .collect();
        parts.join("\n")
    }

    /// The commands with what they printed, for a bug report.
    pub fn transcript(&self) -> String {
        let mut out = String::new();
        for command in &self.commands {
            out.push_str("$ git ");
            out.push_str(&command.command);
            out.push('\n');
            if !command.output.is_empty() {
                out.push_str(&command.output);
                out.push('\n');
            }
            if let (CommandOutcome::Failed(_), Some(code)) = (command.outcome, command.exit_code) {
                out.push_str(&format!("(exit {code})\n"));
            }
        }
        if let (RunState::Failed { message, .. }, true) = (&self.state, self.commands.is_empty()) {
            out.push_str(message);
            out.push('\n');
        }
        out
    }
}

/// A job about to run, as the scheduler describes it.
#[derive(Debug)]
pub struct NewRun<'a> {
    pub job: u64,
    pub label: &'a str,
    pub repo: &'a Path,
    pub action: bool,
}

#[derive(Debug, Default)]
struct Inner {
    next: u64,
    runs: BTreeMap<u64, Run>,
    /// Finished background runs in `runs`.
    background: usize,
    /// Worktree → its repository's main worktree.
    repositories: HashMap<PathBuf, PathBuf>,
    file: Option<PathBuf>,
    /// The file was read ([`ActionLog::load`]).
    loaded: bool,
}

/// The shared log. Clones share the same one.
#[derive(Debug, Clone, Default)]
pub struct ActionLog {
    inner: Arc<Mutex<Inner>>,
    /// One writer at a time, never under `inner`'s lock.
    writing: Arc<Mutex<()>>,
    version: Arc<AtomicU64>,
}

impl ActionLog {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Changes whenever the log does.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Keeps actions and failures in `path` from now on. Read it with
    /// [`Self::load`].
    pub fn set_file(&self, path: PathBuf) {
        let mut inner = self.lock();
        inner.file = Some(path);
        inner.loaded = false;
    }

    /// `worktree` belongs to the repository whose main worktree is `main`.
    pub fn set_repository(&self, worktree: &Path, main: &Path) {
        let mut inner = self.lock();
        inner
            .repositories
            .insert(worktree.to_path_buf(), main.to_path_buf());
        for run in inner.runs.values_mut() {
            if run.repo == worktree {
                run.repository = main.to_path_buf();
            }
        }
        drop(inner);
        self.changed();
    }

    /// A job starts; its commands are those run under
    /// [`crate::git::enter_run`] with the returned id.
    pub fn begin(&self, new: NewRun) -> u64 {
        let mut inner = self.lock();
        let id = inner.next.max(FIRST_LIVE_ID);
        inner.next = id + 1;
        let repository = inner
            .repositories
            .get(new.repo)
            .cloned()
            .unwrap_or_else(|| new.repo.to_path_buf());
        inner.runs.insert(
            id,
            Run {
                id,
                label: new.label.to_owned(),
                object: None,
                repo: new.repo.to_path_buf(),
                repository,
                action: new.action,
                started_ms: now_ms(),
                duration_ms: 0,
                state: RunState::Running,
                commands: Vec::new(),
                current: Vec::new(),
                job: Some(new.job),
            },
        );
        drop(inner);
        self.changed();
        id
    }

    pub fn set_object(&self, run: u64, object: Object) {
        let mut inner = self.lock();
        if let Some(run) = inner.runs.get_mut(&run) {
            run.object = Some(object);
            drop(inner);
            self.changed();
        }
    }

    /// `run` starts a git command; [`Self::add_command`] ends it.
    pub(crate) fn start_command(&self, run: u64, command: &str) {
        let command = mask_secrets(command);
        let mut inner = self.lock();
        if let Some(run) = inner.runs.get_mut(&run) {
            run.current.push(command);
            drop(inner);
            self.changed();
        }
    }

    pub(crate) fn add_command(&self, run: u64, command: &CommandFinished) {
        let entry = RunCommand {
            command: mask_secrets(&command.command),
            writes: command.access == Access::Write,
            duration_ms: millis(command.duration),
            exit_code: command.exit_code,
            outcome: command.outcome,
            output: mask_secrets(&clean_output(&command.output)),
        };
        let mut inner = self.lock();
        if let Some(run) = inner.runs.get_mut(&run) {
            if let Some(at) = run.current.iter().position(|c| *c == entry.command) {
                run.current.remove(at);
            }
            run.commands.push(entry);
            drop(inner);
            self.changed();
        }
    }

    /// The job ended: `None` when it was cancelled.
    pub fn finish(&self, id: u64, result: Option<Result<(), &GitError>>) {
        let mut inner = self.lock();
        let Some(run) = inner.runs.get_mut(&id) else {
            return;
        };
        run.current.clear();
        run.duration_ms = u64::try_from(now_ms() - run.started_ms).unwrap_or(0);
        run.state = match result {
            None => RunState::Cancelled,
            Some(Ok(())) => RunState::Succeeded,
            Some(Err(err)) => RunState::Failed {
                kind: err.kind,
                message: text::first_line(&err.stderr, &err.kind.to_string()),
            },
        };
        let mut save = None;
        if run.lasting() {
            save = Some(file::encode(run));
        } else if run.commands.is_empty() {
            // It never ran git: nothing to tell.
            inner.runs.remove(&id);
        } else {
            inner.background += 1;
            inner.trim();
        }
        let target = save.zip(inner.file.clone());
        drop(inner);
        self.changed();
        if let Some((entry, path)) = target {
            let _one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
            // A log that can't be written (a full disk) is no reason to fail
            // or to bother anyone.
            let _ = file::append(&path, &entry);
        }
    }

    /// Reads the file once, dropping what is too old from it. Slow with a
    /// long log: call it from a worker.
    pub fn load(&self) {
        let _one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let path = {
            let inner = self.lock();
            match &inner.file {
                Some(path) if !inner.loaded => path.clone(),
                _ => return,
            }
        };
        let runs = file::load(&path, now_ms() - KEEP_DAYS * 86_400_000);
        let mut inner = self.lock();
        inner.loaded = true;
        for (i, mut run) in (1..).zip(runs) {
            if let Some(main) = inner.repositories.get(&run.repo) {
                run.repository = main.clone();
            }
            run.id = i;
            inner.runs.insert(i, run);
        }
        drop(inner);
        self.changed();
    }

    pub fn is_loaded(&self) -> bool {
        let inner = self.lock();
        inner.loaded || inner.file.is_none()
    }

    /// Forgets everything that finished, in the file too.
    pub fn clear(&self) -> std::io::Result<()> {
        let _one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut inner = self.lock();
        inner.runs.retain(|_, run| run.running());
        inner.background = 0;
        let path = inner.file.clone();
        drop(inner);
        self.changed();
        path.map_or(Ok(()), |path| file::remove(&path))
    }

    pub fn run(&self, id: u64) -> Option<Run> {
        self.lock().runs.get(&id).cloned()
    }

    /// The run of the scheduler's job `job`.
    pub fn run_of_job(&self, job: u64) -> Option<u64> {
        let inner = self.lock();
        inner
            .runs
            .values()
            .rev()
            .find(|r| r.job == Some(job))
            .map(|r| r.id)
    }

    /// Every repository in the log with something to show, by path.
    pub fn repositories(&self) -> Vec<PathBuf> {
        let inner = self.lock();
        let mut all: Vec<PathBuf> = inner.runs.values().map(|r| r.repository.clone()).collect();
        all.sort();
        all.dedup();
        all
    }

    /// The log's rows under `filter` ([`Timeline`]).
    pub fn timeline(&self, filter: &Filter) -> Timeline {
        Timeline::build(self.lock().runs.values().rev(), filter)
    }
}

impl Inner {
    /// Drops the oldest background runs past the limit.
    fn trim(&mut self) {
        if self.background <= MAX_BACKGROUND {
            return;
        }
        let oldest = self
            .runs
            .values()
            .find(|r| !r.lasting() && !r.running())
            .map(|r| r.id);
        if let Some(id) = oldest {
            self.runs.remove(&id);
            self.background -= 1;
        }
    }
}

fn millis(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests;
