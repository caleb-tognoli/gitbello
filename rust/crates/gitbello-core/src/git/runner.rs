use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use super::cancel::CancelToken;
use super::error::{GitError, GitErrorKind};
use super::log::{current_run, CommandFinished, CommandLog, CommandOutcome};
use super::progress::{LineSplitter, Progress};
use super::tally::Tally;
use super::version::{GitVersion, MIN_GIT_VERSION};
use crate::ssh::{self, Location, RemoteError, RemoteStream};

/// Environment variables that would redirect git away from the repository we
/// pass with `-C` (for example when gitbello itself is launched from a hook).
const SCRUBBED_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

/// The environment every git call gets, here or on an SSH host.
const BASE_ENV: &[(&str, &str)] = &[
    ("GIT_TERMINAL_PROMPT", "0"),
    ("LC_ALL", "C"),
    ("LANG", "C"),
    ("GIT_PAGER", "cat"),
    // git runs the editor through a shell, where `:` is a no-op.
    ("GIT_EDITOR", ":"),
    ("GIT_SEQUENCE_EDITOR", ":"),
];

/// How often a running command checks its cancel token.
const POLL: Duration = Duration::from_millis(20);

/// Once git has exited, how long its pipes may stay open with nothing left to
/// read before we stop waiting for them (a helper git started still holds them).
const EXIT_GRACE: Duration = Duration::from_millis(250);

/// Whether a command only reads the repository. Reads skip optional locks so
/// they never contend with the user's own git commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

/// The one place that spawns git (AGENTS rule 2, ARCHITECTURE §3.2). Clones share the
/// same command log.
#[derive(Debug, Clone)]
pub struct GitRunner {
    git: PathBuf,
    version: GitVersion,
    log: CommandLog,
    /// Extra environment for every command (tests pin identity and config).
    env: Arc<[(OsString, OsString)]>,
    /// Where each git process is counted (`GITBELLO_GIT_TALLY`), if anywhere.
    tally: Tally,
}

impl GitRunner {
    /// Finds `git` on `PATH`, then in the folders git is usually installed in,
    /// and checks its version: the first one new enough wins. An app started
    /// from the Finder, or by an installer that just installed git, has a
    /// shorter or older `PATH` than a terminal.
    pub fn discover() -> Result<Self, GitError> {
        let path = env::var_os("PATH").unwrap_or_default();
        let mut first_error = None;
        for git in git_candidates(&path, &usual_git_paths()) {
            match Self::with_executable(git) {
                Ok(runner) => return Ok(runner),
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        Err(first_error.unwrap_or_else(|| {
            GitError::new(
                "--version",
                GitErrorKind::GitNotFound,
                "git was not found on PATH",
            )
        }))
    }

    /// Uses `git` if given (the settings override), otherwise searches `PATH`.
    pub fn from_override(git: Option<&Path>) -> Result<Self, GitError> {
        match git {
            Some(path) => Self::with_executable(path),
            None => Self::discover(),
        }
    }

    /// Uses a specific git executable and checks its version.
    pub fn with_executable(git: impl Into<PathBuf>) -> Result<Self, GitError> {
        let git = git.into();
        let tally = Tally::from_env();
        let started = Instant::now();
        let output = base_command(&git, Access::Read)
            .arg("--version")
            .output()
            .map_err(|err| spawn_error("--version", err))?;
        // The one git process that never reaches the command log; still counted.
        tally.note("--version", started.elapsed());
        let text = String::from_utf8_lossy(&output.stdout);
        let version = GitVersion::parse(&text).ok_or_else(|| {
            GitError::new(
                "--version",
                GitErrorKind::Other,
                format!("unrecognised `git --version` output: {}", text.trim()),
            )
        })?;
        if version < MIN_GIT_VERSION {
            return Err(GitError::new(
                "--version",
                GitErrorKind::VersionTooOld,
                format!("git {version} found; gitbello needs {MIN_GIT_VERSION} or newer"),
            ));
        }
        Ok(Self {
            git,
            version,
            log: CommandLog::default(),
            env: Arc::new([]),
            tally,
        })
    }

    /// Adds `key=value` to the environment of every command this runner (and
    /// its later clones) starts.
    pub fn with_env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        let mut env = self.env.to_vec();
        env.push((key.as_ref().to_owned(), value.as_ref().to_owned()));
        self.env = env.into();
        self
    }

    pub fn executable(&self) -> &Path {
        &self.git
    }

    pub fn version(&self) -> GitVersion {
        self.version
    }

    /// Every command this runner (and its clones) ran, for the Git log.
    pub fn log(&self) -> &CommandLog {
        &self.log
    }

    /// A read-only command in `repo`.
    pub fn read(&self, repo: &Path) -> GitCommand {
        self.command(repo, Access::Read)
    }

    /// A state-changing command in `repo`.
    pub fn write(&self, repo: &Path) -> GitCommand {
        self.command(repo, Access::Write)
    }

    /// A command in `repo`. An `ssh://` repository's command runs on its
    /// host, with the same environment and flags (docs/SSH.md).
    pub fn command(&self, repo: &Path, access: Access) -> GitCommand {
        let exec = match Location::parse(repo) {
            Some(location) => Exec::Ssh {
                location,
                access,
                env: self.env.to_vec(),
            },
            None => {
                let mut cmd = base_command(&self.git, access);
                cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
                // A job in a prompt scope: git and ssh ask through gitbello's
                // helper. Never on an SSH host (docs/ASKPASS.md).
                if let Some(env) = crate::askpass::current_env(self, repo) {
                    cmd.envs(env);
                }
                cmd.arg("-C").arg(repo).args([
                    "-c",
                    "core.quotepath=false",
                    "-c",
                    "color.ui=false",
                ]);
                Exec::Local(cmd)
            }
        };
        GitCommand {
            exec,
            repo: repo.to_path_buf(),
            access,
            run: current_run(),
            args: Vec::new(),
            stdin: None,
            cancel: None,
            progress: None,
            log: self.log.clone(),
            tally: self.tally.clone(),
            runner: self.clone(),
        }
    }
}

/// Command with the environment every git call gets, before any arguments.
fn base_command(git: &Path, access: Access) -> Command {
    let mut cmd = Command::new(git);
    for var in SCRUBBED_ENV {
        cmd.env_remove(var);
    }
    cmd.envs(BASE_ENV.iter().copied()).stdin(Stdio::null());
    if access == Access::Read {
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// The git executables to try, in order: those on `path`, then the existing
/// ones among `usual`, each once.
fn git_candidates(path: &OsStr, usual: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let on_path = env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(format!("git{}", env::consts::EXE_SUFFIX)));
    for candidate in on_path.chain(usual.iter().cloned()) {
        if candidate.is_file() && !found.contains(&candidate) {
            found.push(candidate);
        }
    }
    found
}

/// Where the Git for Windows installer and Homebrew put git.
fn usual_git_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if cfg!(windows) {
        for (var, sub) in [("ProgramFiles", "Git"), ("LOCALAPPDATA", "Programs/Git")] {
            if let Some(base) = env::var_os(var) {
                paths.push(PathBuf::from(base).join(sub).join("cmd").join("git.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        paths.push(PathBuf::from("/opt/homebrew/bin/git"));
        paths.push(PathBuf::from("/usr/local/bin/git"));
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_candidates_put_path_first_and_skip_missing_and_repeated_ones() {
        let root = env::temp_dir().join(format!("gitbello candidates ü {}", std::process::id()));
        let (first, second, usual) = (root.join("a"), root.join("b b"), root.join("usual"));
        let git = format!("git{}", env::consts::EXE_SUFFIX);
        for dir in [&first, &second, &usual] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(second.join(&git), "").unwrap();
        std::fs::write(usual.join(&git), "").unwrap();

        let path = env::join_paths([&first, &second]).unwrap();
        let candidates = git_candidates(
            &path,
            &[
                usual.join(&git),
                second.join(&git),
                root.join("missing").join(&git),
            ],
        );
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(candidates, vec![second.join(&git), usual.join(&git)]);
    }

    #[test]
    fn a_tally_file_gets_one_line_per_git_process_run_or_streamed() {
        let dir = env::temp_dir().join(format!("gitbello-runner-tally-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tally = dir.join("tally.txt");
        let mut runner = GitRunner::discover().expect("git");

        // No tally file: nothing is written.
        runner.read(&dir).arg("--version").run().unwrap();
        assert!(!tally.exists());

        runner.tally = Tally::to(&tally);
        runner.read(&dir).arg("--version").run().unwrap();
        let mut stream = runner.read(&dir).args(["help", "-a"]).stream().unwrap();
        let _ = io::copy(&mut stream, &mut io::sink());
        stream.finish().unwrap();
        // A stream dropped unfinished counts too.
        drop(runner.read(&dir).args(["help", "-a"]).stream().unwrap());
        // A failing call is still a process.
        assert!(runner.read(&dir).arg("no-such-command").run().is_err());

        let text = std::fs::read_to_string(&tally).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let commands: Vec<&str> = text
            .lines()
            .map(|line| line.split_once('\t').expect("two fields").1)
            .collect();
        assert_eq!(
            commands,
            ["--version", "help -a", "help -a", "no-such-command"]
        );
    }
}

type ProgressFn = Box<dyn FnMut(Progress) + Send>;

/// Where a command runs: a local git process, or git on an SSH host.
enum Exec {
    Local(Command),
    Ssh {
        location: Location,
        access: Access,
        /// The runner's environment, then the command's own (later wins),
        /// passed to the host as given.
        env: Vec<(OsString, OsString)>,
    },
}

/// A git invocation being built. Run it with [`GitCommand::run`] or [`GitCommand::stream`].
pub struct GitCommand {
    exec: Exec,
    repo: PathBuf,
    access: Access,
    /// The action it runs for (`action_log`).
    run: Option<u64>,
    args: Vec<OsString>,
    stdin: Option<Vec<u8>>,
    cancel: Option<CancelToken>,
    progress: Option<ProgressFn>,
    log: CommandLog,
    tally: Tally,
    /// The runner that made it, to tell which ssh git runs (`prompts`).
    runner: GitRunner,
}

impl fmt::Debug for GitCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitCommand")
            .field("repo", &self.repo)
            .field("args", &self.display())
            .finish_non_exhaustive()
    }
}

/// Output of a completed, successful git command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl GitOutput {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

impl GitCommand {
    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        if let Exec::Local(cmd) = &mut self.exec {
            cmd.arg(arg.as_ref());
        }
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        for arg in args {
            self = self.arg(arg);
        }
        self
    }

    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        match &mut self.exec {
            Exec::Local(cmd) => {
                cmd.env(key, value);
            }
            Exec::Ssh { env, .. } => env.push((key.as_ref().to_owned(), value.as_ref().to_owned())),
        }
        self
    }

    /// Lets git and ssh ask through gitbello's helper in `scope` (for
    /// commands run outside a job's scope: the CLI, tests). Nothing
    /// changes when the scope would not (see [`crate::askpass::ScopeRef::env`]).
    pub fn prompts(mut self, scope: &crate::askpass::ScopeRef) -> Self {
        // git on an SSH host can't reach gitbello's helper (docs/ASKPASS.md).
        let Exec::Local(cmd) = &mut self.exec else {
            return self;
        };
        let (runner, repo) = (&self.runner, &self.repo);
        if let Some(env) = scope.env(|| crate::askpass::ssh_may_ask(runner, repo)) {
            cmd.envs(env);
        }
        self
    }

    /// Bytes written to git's stdin (commit messages, patches). Never use an editor.
    pub fn stdin(mut self, data: impl Into<Vec<u8>>) -> Self {
        self.stdin = Some(data.into());
        self
    }

    /// Kills git shortly after `token` is cancelled; the result is then
    /// [`GitErrorKind::Cancelled`].
    pub fn cancel_token(mut self, token: &CancelToken) -> Self {
        self.cancel = Some(token.clone());
        self
    }

    /// Reports `--progress` lines from stderr as they arrive. The caller adds
    /// `--progress` to the arguments.
    pub fn on_progress(mut self, callback: impl FnMut(Progress) + Send + 'static) -> Self {
        self.progress = Some(Box::new(callback));
        self
    }

    /// The arguments as shown in logs and errors.
    pub fn display(&self) -> String {
        self.args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Runs to completion and returns stdout, or a classified error.
    pub fn run(mut self) -> Result<GitOutput, GitError> {
        let display = self.display();
        let started_at = SystemTime::now();
        let started = Instant::now();
        self.log.start(self.run, &display);
        let result = self.execute(&display);
        let duration = started.elapsed();
        self.tally.note(&display, duration);
        let (exit_code, outcome) = match &result {
            Ok(_) => (Some(0), CommandOutcome::Succeeded),
            Err(err) if err.kind == GitErrorKind::Cancelled => (None, CommandOutcome::Cancelled),
            Err(err) => (err.exit_code, CommandOutcome::Failed(err.kind)),
        };
        let output = match &result {
            // git's own messages, and what a changing command reports.
            Ok(out) if self.access == Access::Write => joined(&out.stdout, &out.stderr),
            Ok(_) => String::new(),
            Err(err) => err.stderr.clone(),
        };
        self.log.push(CommandFinished {
            repo: self.repo.clone(),
            command: display,
            access: self.access,
            started: started_at,
            duration,
            exit_code,
            outcome,
            output,
            run: self.run,
        });
        result
    }

    fn execute(&mut self, display: &str) -> Result<GitOutput, GitError> {
        let cmd = match &mut self.exec {
            Exec::Local(cmd) => cmd,
            Exec::Ssh { .. } => return self.execute_ssh(display),
        };
        if self.stdin.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| spawn_error(display, err))?;
        let writer = spawn_stdin_writer(&mut child, self.stdin.take());
        let (tx, rx) = mpsc::channel::<Chunk>();
        let mut open_pipes = 0;
        let mut readers = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            readers.push(spawn_reader(stdout, tx.clone(), Chunk::Out));
            open_pipes += 1;
        }
        if let Some(stderr) = child.stderr.take() {
            readers.push(spawn_reader(stderr, tx.clone(), Chunk::Err));
            open_pipes += 1;
        }
        drop(tx);

        // Collect output (feeding progress) while checking the cancel token.
        // Processes git starts (ssh, credential helpers, aliases) can inherit
        // the pipes and keep them open after git exits, so once git has exited
        // we stop when every reader has sat in an empty pipe for EXIT_GRACE.
        // The grace never counts while a reader is still busy (or not yet
        // scheduled): under load that can take longer than git itself, and
        // stopping then would drop output git already wrote.
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut lines = LineSplitter::default();
        let mut cancelled = false;
        let mut read_error: Option<io::Error> = None;
        let mut exited: Option<ExitStatus> = None;
        let mut idle_since: Option<Instant> = None;
        loop {
            let received = rx.recv_timeout(POLL);
            let got_message = received.is_ok();
            match received {
                Ok(Chunk::Out(Some(bytes))) => stdout.extend_from_slice(&bytes),
                Ok(Chunk::Err(Some(bytes))) => {
                    if let Some(progress) = self.progress.as_mut() {
                        lines.feed(&bytes, |line| {
                            if let Some(update) = Progress::parse(line) {
                                progress(update);
                            }
                        });
                    }
                    stderr.extend_from_slice(&bytes);
                }
                Ok(Chunk::Out(None) | Chunk::Err(None)) => open_pipes -= 1,
                Ok(Chunk::Failed(err)) => {
                    read_error.get_or_insert(err);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => open_pipes = 0,
            }
            if !cancelled && self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
                cancelled = true;
                let _ = child.kill();
            }
            if exited.is_none() {
                exited = child
                    .try_wait()
                    .map_err(|err| GitError::new(display, GitErrorKind::Io, err.to_string()))?;
            }
            if exited.is_some() {
                if open_pipes == 0 {
                    break;
                }
                let idle = !got_message && readers.iter().all(|r| r.load(Ordering::Acquire));
                if !idle {
                    idle_since = None;
                } else if idle_since.get_or_insert_with(Instant::now).elapsed() > EXIT_GRACE {
                    break;
                }
            }
        }
        if let Some(progress) = self.progress.as_mut() {
            lines.finish(|line| {
                if let Some(update) = Progress::parse(line) {
                    progress(update);
                }
            });
        }
        let status = match exited {
            Some(status) => status,
            None => child
                .wait()
                .map_err(|err| GitError::new(display, GitErrorKind::Io, err.to_string()))?,
        };
        if let Some(writer) = writer {
            // A write error here means git exited early; its exit status says why.
            if writer.is_finished() {
                let _ = writer.join();
            }
        }
        if cancelled {
            return Err(GitError::new(
                display,
                GitErrorKind::Cancelled,
                String::from_utf8_lossy(&stderr),
            ));
        }
        if let Some(err) = read_error {
            // Part of the output is missing; parsing the rest would mislead.
            return Err(GitError::new(
                display,
                GitErrorKind::Io,
                format!("reading git output failed: {err}"),
            ));
        }
        if !status.success() {
            return Err(GitError::from_exit(
                display,
                status.code(),
                &stdout,
                &stderr,
            ));
        }
        Ok(GitOutput {
            stdout,
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    /// The sh the host runs for an SSH command: the same environment and
    /// flags as a local git call, then git (`$GB_GIT`, the git the
    /// connection picked).
    fn ssh_code(&self) -> Option<(Location, String)> {
        let Exec::Ssh {
            location,
            access,
            env,
        } = &self.exec
        else {
            return None;
        };
        let mut code = format!("unset {}\n", SCRUBBED_ENV.join(" "));
        let mut exports: Vec<(String, String)> = BASE_ENV
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        if *access == Access::Read {
            exports.push(("GIT_OPTIONAL_LOCKS".to_owned(), "0".to_owned()));
        }
        exports.extend(env.iter().map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        }));
        for (key, value) in exports {
            if ssh::protocol::is_env_name(&key) {
                code.push_str(&format!("export {key}={}\n", ssh::quote(&value)));
            }
        }
        code.push_str(&format!(
            "exec \"$GB_GIT\" -C {} -c core.quotepath=false -c color.ui=false",
            ssh::quote_path(&location.path)
        ));
        for arg in &self.args {
            code.push(' ');
            code.push_str(&ssh::quote(&arg.to_string_lossy()));
        }
        code.push('\n');
        Some((location.clone(), code))
    }

    fn execute_ssh(&mut self, display: &str) -> Result<GitOutput, GitError> {
        let Some((location, code)) = self.ssh_code() else {
            return Err(GitError::new(
                display,
                GitErrorKind::Spawn,
                "not an SSH command",
            ));
        };
        let host = location.host.clone();
        let stdin = self.stdin.take().unwrap_or_default();
        let mut lines = LineSplitter::default();
        let mut progress = self.progress.take();
        let mut on_stderr = |bytes: &[u8]| {
            if let Some(progress) = progress.as_mut() {
                lines.feed(bytes, |line| {
                    if let Some(update) = Progress::parse(line) {
                        progress(update);
                    }
                });
            }
        };
        let result = ssh::run(&host, &code, &stdin, self.cancel.as_ref(), &mut on_stderr);
        if let Some(progress) = progress.as_mut() {
            lines.finish(|line| {
                if let Some(update) = Progress::parse(line) {
                    progress(update);
                }
            });
        }
        match result {
            Ok(out) if out.code == 0 => Ok(GitOutput {
                stdout: out.stdout,
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            }),
            Ok(out) => Err(GitError::from_exit(
                display,
                Some(out.code),
                &out.stdout,
                &out.stderr,
            )),
            Err(err) => Err(remote_error(display, err)),
        }
    }

    /// Starts git and returns its stdout as a stream, for long output (log, diff).
    /// Call [`GitStream::finish`] after reading to learn whether git succeeded.
    pub fn stream(mut self) -> Result<GitStream, GitError> {
        let display = self.display();
        let started_at = SystemTime::now();
        if let Some((location, code)) = self.ssh_code() {
            let stdin = self.stdin.take().unwrap_or_default();
            let remote = ssh::stream(&location.host, &code, &stdin)
                .map_err(|err| remote_error(&display, err))?;
            self.log.start(self.run, &display);
            return Ok(GitStream {
                inner: Some(StreamInner::Ssh(Box::new(remote))),
                display,
                repo: self.repo,
                access: self.access,
                run: self.run,
                log: self.log,
                tally: self.tally,
                started_at,
                started: Instant::now(),
                killed: false,
                finished: false,
            });
        }
        let Exec::Local(cmd) = &mut self.exec else {
            return Err(GitError::new(&display, GitErrorKind::Spawn, "no command"));
        };
        if self.stdin.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| spawn_error(&display, err))?;
        let writer = spawn_stdin_writer(&mut child, self.stdin.take());
        let stdout = child.stdout.take().ok_or_else(|| {
            GitError::new(&display, GitErrorKind::Io, "git stdout was not captured")
        })?;
        let stderr = child.stderr.take().map(|mut stderr| {
            thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = stderr.read_to_end(&mut buf);
                buf
            })
        });
        self.log.start(self.run, &display);
        Ok(GitStream {
            inner: Some(StreamInner::Local {
                child,
                stdout,
                stderr,
                writer,
            }),
            display,
            repo: self.repo,
            access: self.access,
            run: self.run,
            log: self.log,
            tally: self.tally,
            started_at,
            started: Instant::now(),
            killed: false,
            finished: false,
        })
    }
}

/// A command's output as a terminal shows it: what it printed, then its
/// messages.
fn joined(stdout: &[u8], stderr: &str) -> String {
    let stdout = String::from_utf8_lossy(stdout);
    // A list for gitbello to parse (`-z`), not for reading.
    if stdout.contains('\0') || stdout.is_empty() {
        return stderr.to_owned();
    }
    format!("{}\n{stderr}", stdout.trim_end())
}

/// Output from one of the child's pipes; `None` marks the end of that pipe.
enum Chunk {
    Out(Option<Vec<u8>>),
    Err(Option<Vec<u8>>),
    /// Reading a pipe failed; its output is incomplete.
    Failed(io::Error),
}

/// Copies `pipe` into `tx` on its own thread. The returned flag is true while
/// the thread waits in `read` with everything before it sent (or has finished),
/// and false while it is starting or passing data on.
fn spawn_reader(
    mut pipe: impl Read + Send + 'static,
    tx: mpsc::Sender<Chunk>,
    wrap: fn(Option<Vec<u8>>) -> Chunk,
) -> Arc<AtomicBool> {
    let waiting = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&waiting);
    thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            flag.store(true, Ordering::Release);
            let read = pipe.read(&mut buf);
            flag.store(false, Ordering::Release);
            match read {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(wrap(Some(buf[..n].to_vec()))).is_err() {
                        return;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => {
                    let _ = tx.send(Chunk::Failed(err));
                    break;
                }
            }
        }
        let _ = tx.send(wrap(None));
        flag.store(true, Ordering::Release);
    });
    waiting
}

/// An SSH request's failure as a git error: a connect failure or dropped
/// connection is [`GitErrorKind::SshConnect`].
fn remote_error(display: &str, err: RemoteError) -> GitError {
    match err {
        RemoteError::Cancelled { stderr, .. } => GitError::new(
            display,
            GitErrorKind::Cancelled,
            String::from_utf8_lossy(&stderr),
        ),
        other => GitError::new(display, GitErrorKind::SshConnect, other.to_string()),
    }
}

fn spawn_error(display: &str, err: io::Error) -> GitError {
    let kind = if err.kind() == io::ErrorKind::NotFound {
        GitErrorKind::GitNotFound
    } else {
        GitErrorKind::Spawn
    };
    GitError::new(display, kind, err.to_string())
}

fn spawn_stdin_writer(child: &mut Child, data: Option<Vec<u8>>) -> Option<JoinHandle<()>> {
    let data = data?;
    let mut stdin = child.stdin.take()?;
    Some(thread::spawn(move || {
        let _ = stdin.write_all(&data);
    }))
}

/// Running git process whose stdout is read incrementally. Dropping it before
/// [`GitStream::finish`] kills the process.
#[derive(Debug)]
pub struct GitStream {
    /// Taken by `finish`.
    inner: Option<StreamInner>,
    display: String,
    repo: PathBuf,
    access: Access,
    run: Option<u64>,
    log: CommandLog,
    tally: Tally,
    started_at: SystemTime,
    started: Instant,
    killed: bool,
    finished: bool,
}

/// A local git process, or a request on an SSH host.
#[derive(Debug)]
enum StreamInner {
    Local {
        child: Child,
        stdout: ChildStdout,
        stderr: Option<JoinHandle<Vec<u8>>>,
        writer: Option<JoinHandle<()>>,
    },
    Ssh(Box<RemoteStream>),
}

impl GitStream {
    pub fn command(&self) -> &str {
        &self.display
    }

    /// Kills the process; `finish` then reports `Cancelled`.
    pub fn kill(&mut self) {
        self.killed = true;
        match &mut self.inner {
            Some(StreamInner::Local { child, .. }) => {
                let _ = child.kill();
            }
            Some(StreamInner::Ssh(remote)) => remote.kill(),
            None => {}
        }
    }

    /// Waits for git to exit and returns its error, if any.
    pub fn finish(mut self) -> Result<(), GitError> {
        self.finished = true;
        let result = match self.inner.take() {
            None => Ok(()),
            Some(StreamInner::Local {
                mut child,
                mut stdout,
                stderr,
                writer,
            }) => {
                // Drain whatever is left so git is not blocked on a full pipe.
                let _ = io::copy(&mut stdout, &mut io::sink());
                let status = child
                    .wait()
                    .map_err(|err| GitError::new(&self.display, GitErrorKind::Io, err.to_string()));
                if let Some(writer) = writer {
                    let _ = writer.join();
                }
                let stderr = stderr
                    .and_then(|handle| handle.join().ok())
                    .unwrap_or_default();
                match status {
                    Err(err) => Err(err),
                    Ok(_) if self.killed => Err(GitError::new(
                        &self.display,
                        GitErrorKind::Cancelled,
                        String::from_utf8_lossy(&stderr),
                    )),
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(GitError::from_exit(
                        self.display.clone(),
                        status.code(),
                        b"",
                        &stderr,
                    )),
                }
            }
            Some(StreamInner::Ssh(remote)) => match remote.finish() {
                Ok((0, _)) => Ok(()),
                Ok((code, stderr)) => Err(GitError::from_exit(
                    self.display.clone(),
                    Some(code),
                    b"",
                    &stderr,
                )),
                Err(err) => Err(remote_error(&self.display, err)),
            },
        };
        let (exit_code, outcome) = match &result {
            Ok(()) => (Some(0), CommandOutcome::Succeeded),
            Err(err) if err.kind == GitErrorKind::Cancelled => (None, CommandOutcome::Cancelled),
            Err(err) => (err.exit_code, CommandOutcome::Failed(err.kind)),
        };
        let output = result.as_ref().err().map(|err| err.stderr.clone());
        self.record(exit_code, outcome, output.unwrap_or_default());
        result
    }

    /// Runs once per stream, from `finish` or, for one dropped unfinished, `drop`.
    fn record(&self, exit_code: Option<i32>, outcome: CommandOutcome, output: String) {
        let duration = self.started.elapsed();
        self.tally.note(&self.display, duration);
        self.log.push(CommandFinished {
            repo: self.repo.clone(),
            command: self.display.clone(),
            access: self.access,
            started: self.started_at,
            duration,
            exit_code,
            outcome,
            output,
            run: self.run,
        });
    }
}

impl Read for GitStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.inner {
            Some(StreamInner::Local { stdout, .. }) => stdout.read(buf),
            Some(StreamInner::Ssh(remote)) => remote.read(buf),
            None => Ok(0),
        }
    }
}

impl Drop for GitStream {
    fn drop(&mut self) {
        if !self.finished {
            match &mut self.inner {
                Some(StreamInner::Local { child, .. }) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                // Dropping it cancels the request on the host and waits
                // for its end, so the session can be used again.
                Some(StreamInner::Ssh(remote)) => remote.kill(),
                None => {}
            }
            self.record(None, CommandOutcome::Cancelled, String::new());
        }
    }
}
