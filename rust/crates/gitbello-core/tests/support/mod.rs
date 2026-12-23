//! Fixture helpers: real temporary repositories (AGENTS rule 7).
//!
//! Paths contain spaces and non-ASCII characters on purpose. Every git call goes
//! through `GitRunner` and is isolated from the user's global and system config.

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use gitbello_core::git::{GitCommand, GitError, GitOutput, GitRunner};

pub mod builder;
pub mod http_stub;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

/// Fixed base time so fixture hashes are reproducible.
const EPOCH: i64 = 1_700_000_000;

/// How far each fixture git command moves the clock, in seconds.
const CLOCK_STEP: i64 = 60;

/// The system temp folder as git reports paths in it: its real path, with
/// Windows' short 8.3 names (`C:\Users\RUNNER~1`, CI's) spelled out and
/// macOS' `/var` read as `/private/var`, without Windows' `\\?\` prefix.
pub fn temp_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let temp = std::env::temp_dir();
        let Ok(real) = fs::canonicalize(&temp) else {
            return temp;
        };
        match real.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
            Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
            _ => real,
        }
    })
}

/// A temporary directory removed on drop.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(label: &str) -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = temp_root().join(format!("gitbello tést {label} {}-{n}", std::process::id()));
        if path.exists() {
            remove_tree(&path);
        }
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_tree(&self.path);
    }
}

/// `remove_dir_all` that also handles git's read-only object files on Windows.
/// Writes a test's file as an editor would. A runtime under test may be
/// diffing that file right then (a refresh of an earlier write), and on
/// Windows git maps the files it diffs: truncating a mapped file fails with
/// error 1224 ("a user-mapped section open") until git is done, so retry
/// for a while.
pub fn write_retrying(path: &Path, content: &[u8]) {
    const USER_MAPPED: i32 = 1224;
    let mut tries = 0;
    loop {
        match fs::write(path, content) {
            Ok(()) => return,
            Err(err) if err.raw_os_error() == Some(USER_MAPPED) && tries < 100 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(err) => panic!("write {}: {err}", path.display()),
        }
    }
}

fn remove_tree(path: &Path) {
    if fs::remove_dir_all(path).is_ok() {
        return;
    }
    fn make_writable(path: &Path) {
        if let Ok(meta) = fs::symlink_metadata(path) {
            let mut perms = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
            if meta.is_dir() {
                if let Ok(entries) = fs::read_dir(path) {
                    for entry in entries.flatten() {
                        make_writable(&entry.path());
                    }
                }
            }
        }
    }
    make_writable(path);
    let _ = fs::remove_dir_all(path);
}

pub fn runner() -> GitRunner {
    GitRunner::discover().expect("git 2.40+ must be installed to run tests")
}

/// A repository in a temp dir, with a deterministic clock and identity.
pub struct TestRepo {
    dir: TempDir,
    path: PathBuf,
    global_config: PathBuf,
    runner: GitRunner,
    clock: Cell<i64>,
    /// The commits [`builder::Builder`]s made here, by hash.
    built: RefCell<HashMap<String, builder::BuiltCommit>>,
}

impl TestRepo {
    /// `git init` on branch `main`.
    pub fn init() -> Self {
        let dir = TempDir::new("repo");
        let path = dir.path().join("wörk tree");
        fs::create_dir_all(&path).expect("create repo dir");
        let global_config = dir.path().join("global.gitconfig");
        fs::write(&global_config, "").expect("write empty global config");
        let repo = Self {
            dir,
            path,
            global_config,
            runner: runner(),
            clock: Cell::new(EPOCH),
            built: RefCell::new(HashMap::new()),
        };
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn runner(&self) -> &GitRunner {
        &self.runner
    }

    /// A runner for code under test that writes (commits): the fixture's
    /// empty global config and a fixed identity, but no fixed clock.
    pub fn app_runner(&self) -> GitRunner {
        self.runner
            .clone()
            .with_env("GIT_CONFIG_GLOBAL", &self.global_config)
            .with_env("GIT_CONFIG_NOSYSTEM", "1")
            .with_env("GIT_CONFIG_COUNT", "3")
            .with_env("GIT_CONFIG_KEY_0", "commit.gpgsign")
            .with_env("GIT_CONFIG_VALUE_0", "false")
            .with_env("GIT_CONFIG_KEY_1", "core.autocrlf")
            .with_env("GIT_CONFIG_VALUE_1", "false")
            // No `git maintenance run --auto` after every commit: a process
            // per commit for nothing on repositories this small.
            .with_env("GIT_CONFIG_KEY_2", "maintenance.auto")
            .with_env("GIT_CONFIG_VALUE_2", "false")
            .with_env("GIT_AUTHOR_NAME", "Ada Lövelace")
            .with_env("GIT_AUTHOR_EMAIL", "ada@example.com")
            .with_env("GIT_COMMITTER_NAME", "Ada Lövelace")
            .with_env("GIT_COMMITTER_EMAIL", "ada@example.com")
    }

    /// A temp sibling directory that is not a repository.
    pub fn non_repo_dir(&self) -> PathBuf {
        let path = self.dir.path().join("not a repo");
        fs::create_dir_all(&path).expect("create dir");
        path
    }

    /// A write command in the repository with the fixture environment applied.
    pub fn command(&self) -> GitCommand {
        self.command_in(&self.path)
    }

    /// Like [`TestRepo::command`] but runs in `dir` (a worktree or remote).
    /// Each command moves the fixture clock on a minute.
    pub fn command_in(&self, dir: &Path) -> GitCommand {
        let time = self.tick();
        self.command_at(dir, time)
    }

    /// The fixture clock's time, moved on a minute: what the next git
    /// command would have used. Helpers that skip a git command call it in
    /// its place, so every later date (and so every commit hash) stays as
    /// it was when they ran it.
    pub(crate) fn tick(&self) -> i64 {
        let time = self.clock.get();
        self.clock.set(time + CLOCK_STEP);
        time
    }

    /// A fixture command in the repository that leaves the clock alone,
    /// for helpers that stand in for commands whose steps moved it already.
    pub(crate) fn quiet_command(&self) -> GitCommand {
        self.quiet_command_in(&self.path)
    }

    /// [`TestRepo::quiet_command`] in `dir` (a worktree or clone).
    pub fn quiet_command_in(&self, dir: &Path) -> GitCommand {
        self.command_at(dir, self.clock.get())
    }

    /// A fixture command dated `time`, leaving the clock alone.
    fn command_at(&self, dir: &Path, time: i64) -> GitCommand {
        let date = format!("{time} +0000");
        self.runner
            .write(dir)
            .env("GIT_CONFIG_GLOBAL", &self.global_config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Ada Lövelace")
            .env("GIT_AUTHOR_EMAIL", "ada@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_NAME", "Ada Lövelace")
            .env("GIT_COMMITTER_EMAIL", "ada@example.com")
            .env("GIT_COMMITTER_DATE", &date)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.autocrlf=false",
                "-c",
                "maintenance.auto=false",
            ])
    }

    pub fn try_git(&self, args: &[&str]) -> Result<GitOutput, GitError> {
        self.command().args(args).run()
    }

    /// Runs git and returns trimmed stdout; panics on failure.
    pub fn git(&self, args: &[&str]) -> String {
        match self.try_git(args) {
            Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            Err(err) => panic!("git {args:?} failed: {err}"),
        }
    }

    /// Writes `file`, stages it and commits. Returns the new commit hash.
    ///
    /// A file that was there already is committed with `commit -i` (one git
    /// process instead of `add` and `commit`), unless an operation such as
    /// a merge is under way; an untracked one falls back to `add` first.
    /// Either way the clock moves as `add`, `commit` and `rev-parse` moved
    /// it, so dates and hashes are the same.
    pub fn commit(&self, file: &str, content: &str, message: &str) -> String {
        let target = self.path.join(file);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        let existed = target.exists();
        write_retrying(&target, content.as_bytes());
        if existed && !self.operation_under_way() {
            let start = self.clock.get();
            self.tick(); // the `add` it saves
            match self
                .command()
                .args(["commit", "--quiet", "-i", "-F", "-", "--", file])
                .stdin(message)
                .run()
            {
                Ok(_) => return self.head(),
                Err(err)
                    if err
                        .stderr
                        .contains("did not match any file(s) known to git") =>
                {
                    self.clock.set(start);
                }
                Err(err) => panic!("commit failed: {err}"),
            }
        }
        self.git(&["add", "--", file]);
        self.command()
            .args(["commit", "--quiet", "-F", "-"])
            .stdin(message)
            .run()
            .unwrap_or_else(|err| panic!("commit failed: {err}"));
        self.head()
    }

    /// Whether a merge, cherry-pick, revert or rebase is under way here.
    fn operation_under_way(&self) -> bool {
        let Some((git_dir, _)) = git_dirs(&self.path) else {
            return true;
        };
        [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
        ]
        .iter()
        .any(|name| git_dir.join(name).exists())
    }

    /// HEAD's commit, read from the ref files (moving the clock as the
    /// `rev-parse` it saves would); `rev-parse` when they say nothing
    /// plain.
    pub fn head(&self) -> String {
        match head_from_files(&self.path) {
            Some(oid) => {
                self.tick();
                oid
            }
            None => self.git(&["rev-parse", "HEAD"]),
        }
    }

    pub fn branch(&self, name: &str) {
        self.git(&["branch", name]);
    }

    pub fn checkout(&self, name: &str) {
        self.git(&["checkout", "--quiet", name]);
    }

    /// `git merge --no-ff`; returns the merge commit hash.
    pub fn merge(&self, branch: &str, message: &str) -> String {
        self.git(&["merge", "--no-ff", "--quiet", "-m", message, branch]);
        self.head()
    }

    /// Commits each `(file, content, message)` on the current branch, one
    /// commit apiece, through one `git fast-import` instead of an add and a
    /// commit per commit, then checks the result out. The working tree must
    /// be clean (it is reset to the new tip) and the paths plain. Returns the
    /// new tip.
    pub fn commit_many(&self, commits: &[(String, String, String)]) -> String {
        use std::fmt::Write as _;
        let branch = self.git(&["symbolic-ref", "HEAD"]);
        let parent = self
            .try_git(&["rev-parse", "-q", "--verify", "HEAD"])
            .ok()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
        let mut stream = String::new();
        for (i, (file, content, message)) in commits.iter().enumerate() {
            let time = self.clock.get();
            self.clock.set(time + 60);
            let who = format!("Ada Lövelace <ada@example.com> {time} +0000");
            _ = writeln!(stream, "commit {branch}\nauthor {who}\ncommitter {who}");
            _ = writeln!(stream, "data {}\n{message}", message.len());
            if let (0, Some(parent)) = (i, &parent) {
                _ = writeln!(stream, "from {parent}");
            }
            _ = writeln!(
                stream,
                "M 100644 inline {file}\ndata {}\n{content}",
                content.len()
            );
        }
        self.fast_import(&stream);
        self.git(&["reset", "--hard", "--quiet"]);
        self.head()
    }

    /// Feeds a `git fast-import` stream (fast way to build large histories).
    pub fn fast_import(&self, stream: &str) {
        self.command()
            .args(["fast-import", "--quiet"])
            .stdin(stream)
            .run()
            .unwrap_or_else(|err| panic!("fast-import failed: {err}"));
    }

    /// Path of a new, not yet existing directory next to the repository.
    pub fn sibling(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Writes a file in the working tree without staging it.
    pub fn write(&self, file: &str, content: &str) {
        let target = self.path.join(file);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        write_retrying(&target, content.as_bytes());
    }

    /// Creates a bare repository next to this one, adds it as `origin` and
    /// pushes `main` with upstream tracking. Returns the remote's path.
    pub fn add_remote(&self) -> PathBuf {
        let remote = self.sibling("remöte.git");
        self.git(&[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            &path_arg(&remote),
        ]);
        self.git(&["remote", "add", "origin", &path_arg(&remote)]);
        self.git(&["push", "--quiet", "-u", "origin", "main"]);
        remote
    }

    /// `git worktree add -b <branch> <sibling dir>`; returns the worktree path.
    pub fn add_worktree(&self, branch: &str, dir_name: &str) -> PathBuf {
        let path = self.sibling(dir_name);
        self.git(&["worktree", "add", "--quiet", "-b", branch, &path_arg(&path)]);
        path
    }

    /// Modifies `file` and stashes it with `message`.
    pub fn stash(&self, file: &str, content: &str, message: &str) {
        self.write(file, content);
        self.git(&["stash", "push", "--quiet", "-m", message]);
    }

    /// Leaves the repository in a conflicted merge on `file`: `main` and a
    /// `conflict` branch change the same line. Returns the conflicting branch name.
    pub fn start_conflicting_merge(&self, file: &str) -> &'static str {
        self.commit(file, "base\n", "conflict base");
        self.branch("conflict");
        self.commit(file, "ours\n", "ours");
        self.checkout("conflict");
        self.commit(file, "theirs\n", "theirs");
        self.checkout("main");
        let err = self
            .try_git(&["merge", "--no-edit", "conflict"])
            .expect_err("merge should conflict");
        assert_eq!(
            err.kind,
            gitbello_core::git::GitErrorKind::Conflict,
            "{err}"
        );
        "conflict"
    }

    /// Detaches HEAD at the current commit.
    pub fn detach(&self) {
        self.git(&["checkout", "--quiet", "--detach"]);
    }
}

/// Paths are passed to git with forward slashes so they survive any shell
/// quoting git does internally on Windows.
pub fn path_arg(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A local folder as a stand-in host's path (`/c/…` on Windows, for Git
/// Bash).
pub fn host_path(path: &Path) -> String {
    let text = path_arg(path);
    match text.as_bytes() {
        [drive, b':', rest @ ..] if cfg!(windows) => format!(
            "/{}{}",
            char::from(*drive).to_ascii_lowercase(),
            String::from_utf8_lossy(rest)
        ),
        _ => text,
    }
}

/// A local folder as a repository path on stand-in host `host`.
pub fn host_url(host: &str, path: &Path) -> PathBuf {
    PathBuf::from(format!("ssh://{host}{}", host_path(path)))
}

/// The git dir and the common dir of the checkout at `dir`: its `.git`
/// folder for both, or for a linked worktree the folder its `.git` file
/// points at and the main repository's `.git`.
fn git_dirs(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let dot_git = dir.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        let text = fs::read_to_string(&dot_git).ok()?;
        dir.join(text.strip_prefix("gitdir:")?.trim())
    };
    let common = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(text) => git_dir.join(text.trim()),
        Err(_) => git_dir.clone(),
    };
    Some((git_dir, common))
}

/// A full hexadecimal object id.
fn is_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The commit `name` (`HEAD` or a full ref name) points at in the checkout
/// at `dir`, read from git's files: a loose ref, followed through symbolic
/// refs, or a line of `packed-refs`. `None` when the files don't say it
/// plainly (an unborn branch, another ref storage), so the caller asks git.
pub(crate) fn ref_from_files(dir: &Path, name: &str) -> Option<String> {
    let (git_dir, common) = git_dirs(dir)?;
    let mut name = name.to_owned();
    for _ in 0..5 {
        // HEAD and refs/worktree/… belong to the worktree; the rest is shared.
        let own = name == "HEAD" || name.starts_with("refs/worktree/");
        let base = if own { &git_dir } else { &common };
        match fs::read_to_string(base.join(&name)) {
            Ok(text) => {
                let text = text.trim();
                if let Some(target) = text.strip_prefix("ref:") {
                    name = target.trim().to_owned();
                    continue;
                }
                return is_oid(text).then(|| text.to_owned());
            }
            Err(_) if own => return None,
            Err(_) => {
                let packed = fs::read_to_string(common.join("packed-refs")).ok()?;
                return packed
                    .lines()
                    .filter(|line| !line.starts_with(['#', '^']))
                    .find_map(|line| {
                        let (oid, line_name) = line.split_once(' ')?;
                        (line_name == name && is_oid(oid)).then(|| oid.to_owned())
                    });
            }
        }
    }
    None
}

/// HEAD's commit in the checkout at `dir`, from git's files.
fn head_from_files(dir: &Path) -> Option<String> {
    ref_from_files(dir, "HEAD")
}

/// A program started from inside `folder` (a copy of `findstr` in its `bin`,
/// which runs until its stdin closes), like an app built and launched there.
#[cfg(windows)]
pub fn run_from(folder: &Path) -> std::process::Child {
    let system =
        PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot")).join("System32");
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).expect("bin folder");
    let exe = bin.join("held.exe");
    fs::copy(system.join("findstr.exe"), &exe).expect("copy findstr");
    std::process::Command::new(&exe)
        .arg("x")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("start the copy")
}

impl TestRepo {
    /// Clones `remote` into a sibling `dir_name` (another user's checkout).
    pub fn clone_remote(&self, remote: &Path, dir_name: &str) -> PathBuf {
        let path = self.sibling(dir_name);
        self.git(&["clone", "--quiet", &path_arg(remote), &path_arg(&path)]);
        path
    }

    /// Brings another checkout `dir` up to date, commits `file` there and
    /// pushes it to its origin.
    pub fn push_from(&self, dir: &Path, file: &str, content: &str, message: &str) {
        let run = |args: &[&str]| {
            self.command_in(dir)
                .args(args)
                .run()
                .unwrap_or_else(|err| panic!("git {args:?} in {}: {err}", dir.display()))
        };
        let tracked = self
            .command_in(dir)
            .args(["rev-parse", "-q", "--verify", "@{upstream}"])
            .run()
            .is_ok();
        if tracked {
            run(&["pull", "--quiet", "--ff-only"]);
        }
        fs::write(dir.join(file), content).expect("write file");
        run(&["add", "--", file]);
        self.command_in(dir)
            .args(["commit", "--quiet", "-F", "-"])
            .stdin(message)
            .run()
            .unwrap_or_else(|err| panic!("commit failed: {err}"));
        run(&["push", "--quiet", "origin", "HEAD"]);
    }
}

/// Driving a [`Runtime`] the way the UI does: poll until something holds.
pub mod rt {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use gitbello_core::config::Config;
    use gitbello_core::git::GitError;
    use gitbello_core::runtime::{JobState, Runtime, RuntimeEvent};

    use super::TestRepo;

    pub const WAIT: Duration = Duration::from_secs(20);

    /// A runtime on `repo` with auto-fetch off, opened and refreshed. The
    /// stash list loads in its own job, so wait for it too: under load it
    /// can arrive well after status and refs.
    pub fn open(repo: &TestRepo) -> (Runtime, PathBuf) {
        open_keeping_tags(repo, None)
    }

    /// [`open`], keeping the remotes' tags in `tags_dir` between runtimes
    /// (`None`: only in memory, so tests never write the real cache).
    pub fn open_keeping_tags(repo: &TestRepo, tags_dir: Option<PathBuf>) -> (Runtime, PathBuf) {
        let mut config = Config::default();
        config.auto_fetch_minutes = 0;
        let mut rt = Runtime::with_runner(config, None, repo.app_runner());
        rt.set_remote_tags_dir(tags_dir);
        let key = rt.open(repo.path());
        poll_until(&mut rt, |rt, _| {
            rt.repo(&key).is_some_and(|s| {
                s.status().is_some() && s.refs().is_some() && s.stashes().is_some()
            })
        });
        (rt, key)
    }

    /// Polls until `done` holds; panics with the events seen after [`WAIT`].
    pub fn poll_until(
        rt: &mut Runtime,
        mut done: impl FnMut(&Runtime, &[RuntimeEvent]) -> bool,
    ) -> Vec<RuntimeEvent> {
        let deadline = Instant::now() + WAIT;
        let mut seen = Vec::new();
        loop {
            seen.extend(rt.poll());
            if done(rt, &seen) {
                return seen;
            }
            assert!(Instant::now() < deadline, "timed out; events: {seen:#?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The result of `job` once it finished (`None` = success).
    pub fn result(events: &[RuntimeEvent], job: u64) -> Option<Option<GitError>> {
        events.iter().find_map(|e| match e {
            RuntimeEvent::Job {
                job: j,
                state: JobState::Finished(err),
                ..
            } if *j == job => Some(err.clone()),
            _ => None,
        })
    }

    /// Runs `job` to the end and returns its error, if any. Also waits for
    /// the refreshes it queued, so the state reflects the job.
    pub fn finish(rt: &mut Runtime, key: &Path, job: Option<u64>) -> Option<GitError> {
        let job = job.expect("the job should start");
        let events = poll_until(rt, |_, ev| result(ev, job).is_some());
        let error = result(&events, job).flatten();
        settle(rt, key);
        error
    }

    /// Starts a job with `start` and runs it to the end; it must succeed.
    pub fn ok(rt: &mut Runtime, key: &Path, start: impl FnOnce(&mut Runtime) -> Option<u64>) {
        let job = start(rt);
        succeed(rt, key, job);
    }

    /// Starts a job with `start` and returns its error, if any.
    pub fn outcome(
        rt: &mut Runtime,
        key: &Path,
        start: impl FnOnce(&mut Runtime) -> Option<u64>,
    ) -> Option<GitError> {
        let job = start(rt);
        finish(rt, key, job)
    }

    /// Like [`finish`], but the job must succeed.
    pub fn succeed(rt: &mut Runtime, key: &Path, job: Option<u64>) {
        if let Some(err) = finish(rt, key, job) {
            panic!("job failed: {err}");
        }
    }

    /// Refreshes status, refs and operation and waits until every job (that
    /// refresh included) is done and applied, so the state is current.
    pub fn settle(rt: &mut Runtime, key: &Path) {
        use gitbello_core::jobs::{RefreshKind, RefreshSet};
        rt.refresh(
            key,
            RefreshSet::EMPTY
                .with(RefreshKind::Status)
                .with(RefreshKind::Refs)
                .with(RefreshKind::Operation),
        );
        // Final events are sent before a job leaves the queue: apply them.
        // Applying them may start more (a status read reloads the diff):
        // wait for those too.
        loop {
            poll_until(rt, |rt, _| rt.pending_jobs() == 0);
            rt.poll();
            if rt.pending_jobs() == 0 {
                break;
            }
        }
    }
}

/// The helpers' own checks: what they read from git's files and what the
/// builder writes match what git says and what the plain commands made.
#[cfg(test)]
pub mod tests {
    use super::{head_from_files, TestRepo};

    /// What a setup left: refs, HEAD, reflogs, `ORIG_HEAD` and status.
    pub fn left_behind(repo: &TestRepo) -> String {
        let git_dir = repo.path().join(".git");
        let read = |name: &str| std::fs::read_to_string(git_dir.join(name)).unwrap_or_default();
        let refs = repo.git(&["for-each-ref", "--format=%(refname) %(objectname)"]);
        let mut out = format!(
            "{refs}\nHEAD {}ORIG_HEAD {}",
            read("HEAD"),
            read("ORIG_HEAD")
        );
        out += &format!("logs/HEAD\n{}", read("logs/HEAD"));
        for name in refs.lines().filter_map(|line| line.split(' ').next()) {
            out += &format!("logs/{name}\n{}", read(&format!("logs/{name}")));
        }
        out + &repo.git(&["status", "--porcelain", "--untracked-files=all"])
    }

    /// What [`TestRepo::commit`] ran before it saved processes.
    fn commit_by_hand(repo: &TestRepo, file: &str, content: &str, message: &str) -> String {
        repo.write(file, content);
        repo.git(&["add", "--", file]);
        repo.command()
            .args(["commit", "--quiet", "-F", "-"])
            .stdin(message)
            .run()
            .expect("commit");
        repo.git(&["rev-parse", "HEAD"])
    }

    #[test]
    fn head_is_read_from_the_ref_files_wherever_it_points() {
        let repo = TestRepo::init();
        assert_eq!(head_from_files(repo.path()), None, "unborn");
        repo.commit("a.txt", "a\n", "a");
        let check = |dir: &std::path::Path, case: &str| {
            let said = repo
                .command_in(dir)
                .args(["rev-parse", "HEAD"])
                .run()
                .expect("rev-parse");
            let said = String::from_utf8_lossy(&said.stdout).trim().to_owned();
            assert_eq!(
                head_from_files(dir).as_deref(),
                Some(said.as_str()),
                "{case}"
            );
        };
        check(repo.path(), "branch");
        let tree = repo.add_worktree("feat", "wt fëat");
        repo.command_in(&tree)
            .args([
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "in the worktree",
            ])
            .run()
            .expect("commit in the worktree");
        check(&tree, "linked worktree");
        check(repo.path(), "main checkout beside a worktree");
        repo.command_in(&tree)
            .args(["checkout", "--quiet", "--detach"])
            .run()
            .expect("detach");
        check(&tree, "detached linked worktree");
        repo.detach();
        check(repo.path(), "detached");
        repo.checkout("main");
        repo.git(&["pack-refs", "--all"]);
        check(repo.path(), "packed");
        check(&tree, "packed, detached worktree");
    }

    #[test]
    fn built_histories_and_quick_commits_match_the_plain_commands_hash_for_hash() {
        let by_hand = TestRepo::init();
        let built = TestRepo::init();
        let message = "\n  Subject with spaces  \n\n\n  body line \n\n";

        let base = commit_by_hand(&by_hand, "base.txt", "base\n", "base");
        by_hand.git(&["switch", "--quiet", "-c", "feat-a"]);
        let a1 = commit_by_hand(&by_hand, "dïr with space/a.txt", "a\n", message);
        let a2 = commit_by_hand(&by_hand, "base.txt", "changed\n", "a2");
        by_hand.git(&["switch", "--quiet", "main"]);
        by_hand.git(&["branch", "kept"]);
        by_hand.git(&["switch", "--quiet", "-c", "feat-b", "feat-a"]);
        let b1 = commit_by_hand(&by_hand, "b.txt", "b\r\nno newline", "b1");
        by_hand.git(&["mv", "b.txt", "b renamed ü.txt"]);
        let b2 = commit_by_hand(&by_hand, "b renamed ü.txt", "b2\n", "b2");
        by_hand.git(&["switch", "--quiet", "main"]);
        let merged = by_hand.merge("feat-b", "Merge feat-b");

        let mut b = built.build();
        let m_base = b.commit("base.txt", "base\n", "base");
        b.switch_new("feat-a");
        let m_a1 = b.commit("dïr with space/a.txt", "a\n", message);
        let m_a2 = b.commit("base.txt", "changed\n", "a2");
        b.switch("main");
        b.branch("kept");
        b.switch_new_at("feat-b", "feat-a");
        let m_b1 = b.commit("b.txt", "b\r\nno newline", "b1");
        b.mv("b.txt", "b renamed ü.txt");
        let m_b2 = b.commit("b renamed ü.txt", "b2\n", "b2");
        b.switch("main");
        let m_merged = b.merge("feat-b", "Merge feat-b", &[]);
        let oids = b.finish();

        let marks = [m_base, m_a1, m_a2, m_b1, m_b2, m_merged].map(|m| oids.oid(m));
        assert_eq!(marks, [base, a1, a2, b1, b2, merged]);
        assert_eq!(left_behind(&built), left_behind(&by_hand));

        // A second build on top of the first: a removal, a tag, and a merge
        // git makes line by line (given to the builder as resolved).
        commit_by_hand(&by_hand, "base.txt", "1\n2\n3\n4\n5\n", "five lines");
        by_hand.git(&["switch", "--quiet", "-c", "side"]);
        by_hand.git(&["rm", "--quiet", "dïr with space/a.txt"]);
        commit_by_hand(&by_hand, "base.txt", "ONE\n2\n3\n4\n5\n", "side");
        by_hand.git(&["tag", "t1"]);
        by_hand.git(&["switch", "--quiet", "main"]);
        commit_by_hand(&by_hand, "base.txt", "1\n2\n3\n4\nFIVE\n", "main");
        by_hand.merge("side", "Merge side");

        let mut b = built.build();
        b.commit("base.txt", "1\n2\n3\n4\n5\n", "five lines");
        b.switch_new("side");
        b.rm("dïr with space/a.txt");
        b.commit("base.txt", "ONE\n2\n3\n4\n5\n", "side");
        b.tag("t1");
        b.switch("main");
        b.commit("base.txt", "1\n2\n3\n4\nFIVE\n", "main");
        b.merge(
            "side",
            "Merge side",
            &[("base.txt", Some("ONE\n2\n3\n4\nFIVE\n"))],
        );
        b.finish();
        assert_eq!(left_behind(&built), left_behind(&by_hand));

        // The helper's `commit -i` on a tracked file, and its fallback on an
        // untracked one, date and hash as add + commit did.
        let edit = commit_by_hand(&by_hand, "base.txt", "edited\n", "edit");
        assert_eq!(built.commit("base.txt", "edited\n", "edit"), edit);
        by_hand.write("loose.txt", "loose\n");
        built.write("loose.txt", "loose\n");
        let loose = commit_by_hand(&by_hand, "loose.txt", "tracked\n", "loose");
        assert_eq!(built.commit("loose.txt", "tracked\n", "loose"), loose);
        assert_eq!(built.head(), by_hand.git(&["rev-parse", "HEAD"]));
        assert_eq!(built.tick(), by_hand.tick(), "the clocks moved alike");
    }
}
