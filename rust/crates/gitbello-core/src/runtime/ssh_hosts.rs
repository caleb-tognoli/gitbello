//! Repositories on SSH hosts in the library and on Home (docs/SSH.md): the
//! reads of Home's summaries and Activity on SSH hosts, kept apart from the
//! local ones; Open on SSH host…'s check, Trust and folder completion; the
//! folder check of Clone and Scan; a host's Retry and Forward my ssh agent.
//!
//! SSH reads run in a lane of their own, one read per host at a time and
//! [`SSH_LANE_JOBS`] at most, so a host that does not answer costs its
//! quick connect timeout once (the pool's backoff fails the next reads of
//! that host at once) and never holds up a local row.

use super::*;
use std::io;

use crate::files;
use crate::git::GitVersion;
use crate::ssh::folder::{self, FolderState};
use crate::ssh::{ConnState, ConnectError, Host, Location, RemoteError};

/// Label of the SSH lane's reads (summaries and Activity).
pub const SSH_LANE_JOB_LABEL: &str = "ssh read";
/// Label of [`Runtime::check_ssh`]'s job.
pub const SSH_CHECK_JOB_LABEL: &str = "ssh check";
/// Label of [`Runtime::trust_ssh_host`]'s job.
pub const SSH_TRUST_JOB_LABEL: &str = "ssh trust";
/// Label of [`Runtime::check_ssh_folder`]'s job.
pub const SSH_FOLDER_JOB_LABEL: &str = "ssh folder check";
/// Label of [`Runtime::ssh_folders`]'s job.
pub const SSH_FOLDERS_JOB_LABEL: &str = "ssh folders";

/// SSH reads running at once, over every host.
pub const SSH_LANE_JOBS: usize = 4;

/// Worktrees opening at once on hosts that have not answered yet: each can
/// hold a worker for the whole connect timeout, and local worktrees need the
/// others.
const CONNECTING_OPENS: usize = 2;
/// The least time between two tries to open a worktree: a host that connects
/// and then drops the request never makes the pool back off.
const OPEN_PAUSE: Duration = Duration::from_secs(1);

/// What Open on SSH host… found at a location ([`Runtime::check_ssh`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshCheck {
    /// The location checked, as its URL.
    pub location: String,
    /// The host could not be reached or refused gitbello.
    pub connect_error: Option<ConnectError>,
    /// The folder does not exist on the host.
    pub not_found: bool,
    /// The repository the folder belongs to (`ssh://…`, its library
    /// root); `None` when it is not in a repository.
    pub root: Option<PathBuf>,
    /// The checked-out branch; `None` when detached or unknown.
    pub branch: Option<String>,
    /// Reading the folder failed otherwise.
    pub error: Option<GitError>,
}

/// What Clone's and Scan's folder field found on a host
/// ([`Runtime::check_ssh_folder`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshFolder {
    /// The folder as its URL, absolute once the host answered.
    pub location: String,
    /// The host could not be reached or refused gitbello.
    pub connect_error: Option<ConnectError>,
    /// The host's git.
    pub git_version: Option<GitVersion>,
    /// `None` when the host did not answer.
    pub state: Option<FolderState>,
}

/// What an SSH job of Open on SSH host… returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshOutput {
    Check(SshCheck),
    Folder(SshFolder),
    /// The key was trusted.
    Trusted,
    /// The folders of `dir` (a URL), each with whether it is a repository.
    Folders {
        dir: String,
        folders: Vec<(String, bool)>,
    },
}

/// One read of the lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LaneRead {
    /// A Home summary; `root` also reads the root commit.
    Summary { root: bool },
    /// Activity's events of the week from `start`.
    Events { start: i64 },
    /// Activity's work left behind.
    Left,
    /// A linked worktree of Home, after every other read of its host.
    Home(HomeRead),
}

/// The SSH reads waiting and running ([`SSH_LANE_JOBS`]).
#[derive(Debug, Default)]
pub(super) struct SshLane {
    queue: VecDeque<(PathBuf, LaneRead)>,
    /// Running reads: their host key and kind.
    running: HashMap<JobId, (String, LaneRead)>,
}

fn host_key(path: &Path) -> String {
    Location::parse(path).map_or_else(String::new, |l| l.host.key())
}

impl SshLane {
    pub(super) fn push(&mut self, path: PathBuf, read: LaneRead) {
        if !self.queue.iter().any(|(p, r)| *p == path && *r == read) {
            self.queue.push_back((path, read));
        }
    }

    /// Drops the queued reads of Activity's events (another week asked for).
    fn drop_events(&mut self) {
        self.queue
            .retain(|(_, read)| !matches!(read, LaneRead::Events { .. }));
    }

    /// Drops the queued reads of Home's linked worktrees (Home is hidden).
    pub(super) fn drop_home_reads(&mut self) {
        self.queue
            .retain(|(_, read)| !matches!(read, LaneRead::Home(_)));
    }

    /// The next read whose host has none running, while fewer than
    /// [`SSH_LANE_JOBS`] run; Home's linked worktrees come last.
    fn next(&mut self) -> Option<(PathBuf, LaneRead)> {
        if self.running.len() >= SSH_LANE_JOBS {
            return None;
        }
        let busy: Vec<&String> = self.running.values().map(|(host, _)| host).collect();
        let first = |home: bool| {
            self.queue.iter().position(|(path, read)| {
                matches!(read, LaneRead::Home(_)) == home && !busy.contains(&&host_key(path))
            })
        };
        let index = first(false).or_else(|| first(true))?;
        self.queue.remove(index)
    }

    /// Activity reads are queued or running.
    pub(super) fn activity_busy(&self) -> bool {
        let activity = |read: &LaneRead| matches!(read, LaneRead::Events { .. } | LaneRead::Left);
        self.queue.iter().any(|(_, read)| activity(read))
            || self.running.values().any(|(_, read)| activity(read))
    }
}

/// `path`'s host and its connection state, for an SSH repository.
pub fn host_state(path: &Path) -> Option<(Host, ConnState)> {
    let location = Location::parse(path)?;
    let state = crate::ssh::state(&location.host);
    Some((location.host, state))
}

/// A connect error as a job's error (its message kept).
fn connect_git_error(command: &str, error: &ConnectError) -> GitError {
    GitError::new(command, GitErrorKind::SshConnect, error.to_string())
}

impl Runtime {
    /// Queues an SSH repository's summary in the lane (from
    /// [`Runtime::load_summaries`]).
    pub(super) fn queue_ssh_summary(&mut self, path: PathBuf) {
        let root = self
            .library
            .get(&path)
            .is_some_and(|e| e.root_commit.is_none());
        self.ssh_lane.push(path, LaneRead::Summary { root });
        self.submit_ssh_lane();
    }

    /// Queues SSH repositories' Activity reads (from
    /// [`Runtime::load_activity`]): `events` of the week from `start`,
    /// `left` the work left behind.
    pub(super) fn queue_ssh_activity(&mut self, start: i64, events: &[PathBuf], left: &[PathBuf]) {
        self.ssh_lane.drop_events();
        for path in events {
            self.ssh_lane.push(path.clone(), LaneRead::Events { start });
        }
        for path in left {
            self.ssh_lane.push(path.clone(), LaneRead::Left);
        }
        self.submit_ssh_lane();
    }

    pub(super) fn submit_ssh_lane(&mut self) {
        while let Some((path, read)) = self.ssh_lane.next() {
            let key = host_key(&path);
            let job = self
                .scheduler
                .submit(JobSpec::read(path, SSH_LANE_JOB_LABEL, move |ctx| {
                    let (backend, repo, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
                    Ok(match read {
                        LaneRead::Home(read) => return run_home_read(read, ctx),
                        LaneRead::Summary { root } => {
                            JobOutput::Summary(Box::new(read_summary(backend, repo, root, cancel)))
                        }
                        LaneRead::Events { start } => JobOutput::ActivityEvents(Box::new(
                            activity::read_events(backend, repo, start, cancel),
                        )),
                        LaneRead::Left => JobOutput::ActivityLeft(Box::new(activity::read_left(
                            backend, repo, cancel,
                        ))),
                    })
                }));
            self.ssh_lane.running.insert(job, (key, read));
        }
    }

    /// Opens the SSH worktrees waiting for it: those just asked for, and those
    /// whose host could not be reached, once its backoff is over, Retry
    /// cleared it or another request got through. While a host has not
    /// answered, one worktree at a time tries it (the others follow its
    /// result), [`CONNECTING_OPENS`] over every host beside the one on screen.
    pub(super) fn open_on_hosts(&mut self) {
        let mut waiting: Vec<(PathBuf, String)> = Vec::new();
        let mut connecting: Vec<String> = Vec::new();
        for (key, state) in &self.repos {
            if state.is_ready() {
                continue;
            }
            let Some((host, conn)) = host_state(key) else {
                continue;
            };
            let connected = conn == ConnState::Connected;
            if state.open_job.is_some() {
                if !connected {
                    connecting.push(host.key());
                }
                continue;
            }
            let due = match &state.open_error {
                None => true,
                Some(error) if error.kind == GitErrorKind::SshConnect => {
                    let rested = state
                        .open_failed_at
                        .is_none_or(|at| at.elapsed() >= OPEN_PAUSE);
                    rested
                        && match conn {
                            ConnState::Reconnecting { .. } => false,
                            ConnState::Disconnected { retry_in, .. } => retry_in.is_zero(),
                            ConnState::Connected | ConnState::NotConnected => true,
                        }
                }
                Some(_) => false,
            };
            if due {
                let gate = if connected { String::new() } else { host.key() };
                waiting.push((key.clone(), gate));
            }
        }
        let shown = self.polling.shown.clone();
        waiting.sort_by_key(|(key, _)| shown.as_ref() != Some(key));
        for (key, gate) in waiting {
            if !gate.is_empty() {
                let full = connecting.len() >= CONNECTING_OPENS && shown.as_ref() != Some(&key);
                if full || connecting.contains(&gate) {
                    continue;
                }
                connecting.push(gate);
            }
            self.submit_open(&key);
        }
    }

    /// Reads again now the summaries of every library entry on `host`
    /// (Home's Retry, a trusted key), skipping the host's backoff.
    pub fn retry_ssh_host(&mut self, host: &str) {
        let Some(host) = Host::parse(host) else {
            return;
        };
        crate::ssh::retry(&host);
        let paths: Vec<PathBuf> = self
            .library
            .entries()
            .iter()
            .filter(|e| Location::parse(&e.path).is_some_and(|l| l.host.key() == host.key()))
            .map(|e| e.path.clone())
            .collect();
        self.load_summaries(&paths);
    }

    /// Whether ssh forwards the local agent to `host` (Forward my ssh agent).
    pub fn forward_agent(&self, host: &str) -> bool {
        Host::parse(host).is_some_and(|h| self.library.host_config(&h).forward_agent)
    }

    /// Sets Forward my ssh agent for `host` and saves the library.
    pub fn set_forward_agent(&mut self, host: &str, forward: bool) {
        let Some(host) = Host::parse(host) else {
            return;
        };
        if self.library.set_forward_agent(&host, forward) {
            let error = self.library.save().err().map(|e| e.to_string());
            self.pending.push(RuntimeEvent::LibraryChanged { error });
        }
    }

    /// The Host field's suggestions: the library's hosts, then the user's
    /// ssh config's and known_hosts' names.
    pub fn ssh_suggestions(&self) -> Vec<String> {
        let mut library: Vec<String> = Vec::new();
        for entry in self.library.entries() {
            if let Some(location) = Location::parse(&entry.path) {
                let name = location.host.to_string();
                if !library.contains(&name) {
                    library.push(name);
                }
            }
        }
        crate::ssh::hosts::user_suggestions(&library)
    }

    /// Checks `path` on `host` for Open on SSH host…: connects, finds the
    /// folder and the repository it belongs to, and its branch. `None`
    /// when the host or path is not one. The result comes from
    /// [`Runtime::take_ssh_output`].
    pub fn check_ssh(&mut self, host: &str, path: &str) -> Option<JobId> {
        let location = form_location(host, path)?;
        let spec = JobSpec::read(location.to_path_buf(), SSH_CHECK_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let mut check = SshCheck {
                location: location.url(),
                ..SshCheck::default()
            };
            if let Err(error) = crate::ssh::connect(&location.host, crate::ssh::CONNECT_TIMEOUT) {
                check.connect_error = Some(error);
                return Ok(JobOutput::Ssh(Box::new(SshOutput::Check(check))));
            }
            let folder = match files::canonicalize(location.to_path_buf()) {
                Ok(folder) => folder,
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    check.not_found = true;
                    return Ok(JobOutput::Ssh(Box::new(SshOutput::Check(check))));
                }
                Err(err) => {
                    check.error = Some(GitError::new(
                        "canonicalize",
                        GitErrorKind::Other,
                        err.to_string(),
                    ));
                    return Ok(JobOutput::Ssh(Box::new(SshOutput::Check(check))));
                }
            };
            check.location = Location::parse(&folder).map_or(check.location, |l| l.url());
            match check_location(backend, &folder, None, cancel) {
                Ok(found) => {
                    if let Some(root) = &found.root {
                        if let Ok(status) = backend.status(root, cancel) {
                            if let crate::repo::Head::Branch(name) = status.head {
                                check.branch = Some(name);
                            }
                        }
                    }
                    check.root = found.root;
                }
                Err(error) => check.error = Some(error),
            }
            Ok(JobOutput::Ssh(Box::new(SshOutput::Check(check))))
        })
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// Looks at `path` on `host` for Clone and Scan: connects, reads the
    /// host's git and what is at the folder. `None` when the host or path is
    /// not one. The result comes from [`Runtime::take_ssh_output`].
    pub fn check_ssh_folder(&mut self, host: &str, path: &str) -> Option<JobId> {
        let location = form_location(host, path)?;
        let spec = JobSpec::read(location.to_path_buf(), SSH_FOLDER_JOB_LABEL, move |ctx| {
            let mut check = SshFolder {
                location: location.url(),
                connect_error: None,
                git_version: None,
                state: None,
            };
            let probed = crate::ssh::connect(&location.host, crate::ssh::CONNECT_TIMEOUT)
                .map_err(RemoteError::Connect)
                .and_then(|info| {
                    check.git_version = Some(info.git_version);
                    folder::probe(&location, Some(ctx.cancel_token()))
                });
            match probed {
                Ok((state, resolved)) => {
                    check.state = Some(state);
                    check.location = resolved.url();
                }
                Err(RemoteError::Connect(error)) => check.connect_error = Some(error),
                Err(RemoteError::Cancelled { .. }) => {
                    return Err(GitError::new("check folder", GitErrorKind::Cancelled, ""));
                }
                Err(RemoteError::Lost(message)) => {
                    return Err(GitError::new(
                        "check folder",
                        GitErrorKind::SshConnect,
                        message,
                    ));
                }
            }
            Ok(JobOutput::Ssh(Box::new(SshOutput::Folder(check))))
        })
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// The folder last cloned into on `host`, or `~`.
    pub fn host_clone_folder(&self, host: &str) -> String {
        Host::parse(host)
            .and_then(|h| self.library.clone_folder(&h).map(str::to_owned))
            .unwrap_or_else(|| "~".to_owned())
    }

    /// Keeps the folder `path` is cloned into for the next clone: a host's
    /// in the library, this computer's in the config.
    pub(super) fn remember_clone_folder(&mut self, path: &Path) {
        if let Some(location) = Location::parse(path) {
            if let Some(parent) = location.parent() {
                if self.library.set_clone_folder(&parent.host, &parent.path) {
                    let _ = self.library.save();
                }
            }
        } else if let Some(parent) = path.parent() {
            self.config.last_clone_folder = Some(parent.to_path_buf());
            let _ = self.save_config();
        }
    }

    /// Trusts `host`'s key with `fingerprint` (an unknown key the check
    /// or a Home row showed). Once done, the host's Home rows are read
    /// again. `None` when `host` is not one.
    pub fn trust_ssh_host(&mut self, host: &str, fingerprint: &str) -> Option<JobId> {
        let parsed = Host::parse(host)?;
        let fingerprint = fingerprint.to_owned();
        let key = PathBuf::from(format!("ssh://{parsed}/"));
        let spec = JobSpec::read(key, SSH_TRUST_JOB_LABEL, move |_| {
            crate::ssh::trust(&parsed, &fingerprint).map_err(|e| connect_git_error("trust", &e))?;
            Ok(JobOutput::Ssh(Box::new(SshOutput::Trusted)))
        })
        .with_priority(JobPriority::Interactive)
        .finishing();
        Some(self.scheduler.submit(spec))
    }

    /// Lists the folders of `dir` on `host` for the Path field's
    /// completion. `None` when the host or folder is not one.
    pub fn ssh_folders(&mut self, host: &str, dir: &str) -> Option<JobId> {
        let location = form_location(host, dir)?;
        let spec = JobSpec::read(location.to_path_buf(), SSH_FOLDERS_JOB_LABEL, move |_| {
            let folders = files::folders(location.to_path_buf()).map_err(|err| {
                let kind = if err.kind() == io::ErrorKind::NotConnected {
                    GitErrorKind::SshConnect
                } else {
                    GitErrorKind::Other
                };
                GitError::new("list folders", kind, err.to_string())
            })?;
            Ok(JobOutput::Ssh(Box::new(SshOutput::Folders {
                dir: location.path.clone(),
                folders,
            })))
        })
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// The output of a finished SSH job of Open on SSH host… (once).
    pub fn take_ssh_output(&mut self, job: JobId) -> Option<SshOutput> {
        self.ssh_outputs.remove(&job)
    }

    /// Takes the SSH jobs' events; `false` for any other job.
    pub(super) fn apply_ssh_event(
        &mut self,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label == SSH_LANE_JOB_LABEL {
            if matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
                let read = self.ssh_lane.running.remove(&job).map(|(_, read)| read);
                self.apply_lane_read(read, kind, repo, out);
                self.submit_ssh_lane();
            }
            return true;
        }
        if ![
            SSH_CHECK_JOB_LABEL,
            SSH_FOLDER_JOB_LABEL,
            SSH_TRUST_JOB_LABEL,
            SSH_FOLDERS_JOB_LABEL,
        ]
        .contains(&label)
        {
            return false;
        }
        let state = match kind {
            EventKind::Started => JobState::Started,
            EventKind::Progress(progress) => JobState::Progress(progress.clone()),
            EventKind::Finished(Ok(JobOutput::Ssh(output))) => {
                if **output == SshOutput::Trusted {
                    if let Some(location) = Location::parse(repo) {
                        self.retry_ssh_host(&location.host.to_string());
                        out.append(&mut self.pending);
                    }
                }
                self.ssh_outputs.insert(job, (**output).clone());
                JobState::Finished(None)
            }
            EventKind::Finished(result) => JobState::Finished(result.as_ref().err().cloned()),
            EventKind::Cancelled => JobState::Cancelled,
        };
        out.push(RuntimeEvent::Job {
            repo: repo.to_path_buf(),
            job,
            label: label.to_owned(),
            state,
        });
        true
    }

    /// A finished lane read: stored as the local reads' are.
    fn apply_lane_read(
        &mut self,
        read: Option<LaneRead>,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) {
        let key = path_key(repo);
        match (read, kind) {
            (Some(LaneRead::Summary { .. }), _) => {
                self.summary_wanted.remove(&key);
                if let EventKind::Finished(Ok(JobOutput::Summary(summary))) = kind {
                    if let Some(root) = &summary.root_commit {
                        if self.library.set_root_commit(repo, root) {
                            let _ = self.library.save();
                        }
                    }
                    self.summaries.insert(key, (**summary).clone());
                    self.queue_home_worktrees(repo);
                    out.push(RuntimeEvent::SummaryLoaded {
                        repo: repo.to_path_buf(),
                    });
                }
            }
            (
                Some(LaneRead::Events { .. }),
                EventKind::Finished(Ok(JobOutput::ActivityEvents(read))),
            ) => {
                // A read of a week asked for before the last is dropped.
                if self.activity_week == Some(read.week_start) {
                    self.activity_events.insert(key, (**read).clone());
                    out.push(RuntimeEvent::ActivityLoaded {
                        repo: repo.to_path_buf(),
                    });
                }
            }
            (Some(LaneRead::Home(_)), EventKind::Finished(Ok(output))) => {
                self.apply_home_read(repo, output, out);
            }
            (Some(LaneRead::Left), result) => {
                self.activity_left_wanted.remove(&key);
                if let EventKind::Finished(Ok(JobOutput::ActivityLeft(read))) = result {
                    self.activity_left.insert(key, (**read).clone());
                    out.push(RuntimeEvent::ActivityLoaded {
                        repo: repo.to_path_buf(),
                    });
                }
            }
            _ => {}
        }
    }
}

/// The location the form's Host and Path fields name: a path not starting
/// with `/` or `~` is under the login's home.
pub fn form_location(host: &str, path: &str) -> Option<Location> {
    let host = Host::parse(host)?;
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let path = if path.starts_with('/') {
        path.to_owned()
    } else if path == "~" || path.starts_with("~/") {
        format!("/{path}")
    } else {
        format!("/~/{path}")
    };
    Location::parse_str(&format!("ssh://{host}{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lane_runs_one_read_per_host() {
        let mut lane = SshLane::default();
        for path in [
            "ssh://a/r1",
            "ssh://a/r2",
            "ssh://b/r1",
            "ssh://c/r1",
            "ssh://d/r1",
            "ssh://e/r1",
        ] {
            lane.push(PathBuf::from(path), LaneRead::Summary { root: false });
        }
        lane.push(
            PathBuf::from("ssh://a/r1"),
            LaneRead::Summary { root: false },
        );
        let mut started = Vec::new();
        while let Some((path, read)) = lane.next() {
            lane.running
                .insert(started.len() as JobId, (host_key(&path), read));
            started.push(path.to_string_lossy().into_owned());
        }
        // a's second repository waits for its first; four at most.
        assert_eq!(
            started,
            ["ssh://a/r1", "ssh://b/r1", "ssh://c/r1", "ssh://d/r1"]
        );
        lane.running.remove(&0);
        assert_eq!(
            lane.next().map(|(p, _)| p),
            Some(PathBuf::from("ssh://a/r2"))
        );
    }

    #[test]
    fn form_fields_name_a_location() {
        let url = |h: &str, p: &str| form_location(h, p).map(|l| l.url());
        assert_eq!(
            url("me@box", "/srv/app/").as_deref(),
            Some("ssh://me@box/srv/app")
        );
        assert_eq!(
            url("box:2221", "code/app").as_deref(),
            Some("ssh://box:2221/~/code/app")
        );
        assert_eq!(url("box", "~").as_deref(), Some("ssh://box/~"));
        assert_eq!(url("-oProxyCommand=x", "/srv"), None);
        assert_eq!(url("box", " "), None);
    }
}
