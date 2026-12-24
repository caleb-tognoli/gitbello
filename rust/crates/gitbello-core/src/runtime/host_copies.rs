//! Files on SSH hosts open in apps on this computer (docs/SSH.md, Opening
//! files in apps): opening one through a copy, and sending what an app saves
//! in the copy back to the host.
//!
//! The copies' [`Keeper`] reports each text saved in a copy; this follows it
//! until the host has it or the user gave it up. It works for as long as the
//! app runs, whether or not the worktree's tab is open. Sends are write jobs
//! of the worktree the file was opened from, so none runs beside a checkout,
//! a save or a replace there.

use super::*;
use crate::files;
use crate::host_copies::keeper::{Keeper, Pace, Report};
use crate::host_copies::{HostWrite, SendMode, Sent, Store, CHANGED_SINCE};
use crate::jobs::JobContext;
use crate::ssh::{ConnState, ConnectClass, ConnectError, Host, Location};

/// Label of the job that sends a copy to its host.
pub const SEND_COPY_JOB_LABEL: &str = "send file";
/// Label of the job that takes back an Overwrite or a Recreate.
pub const UNDO_SEND_COPY_JOB_LABEL: &str = "undo send file";

/// Undos kept (each may hold a file's bytes).
const MAX_COPY_UNDO: usize = 20;
/// The least time between two tries at a host that connects and then drops
/// the request.
const SEND_PAUSE: Duration = Duration::from_secs(1);

/// The file Open hands to an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedFile {
    pub path: PathBuf,
    /// The copy it is, for a file on an SSH host.
    pub copy: Option<String>,
}

/// Where a text saved in a copy stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyState {
    /// On its way to the host.
    Sending,
    /// The host can't be reached, or refuses the login (the error): sent
    /// once it answers.
    Waiting(Option<ConnectError>),
    /// Saved in an earlier run and never sent: waits for
    /// [`Runtime::send_host_copies`].
    Held,
    /// The host's file changed too: nothing was written.
    Changed,
    /// The host's file is gone: nothing was written.
    Gone,
    /// The worktree of the file is gone: it was not created again.
    NoWorktree,
    /// Reading or writing the host's file failed.
    Failed(GitError),
}

/// A copy holding a text its host does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCopy {
    pub id: String,
    /// The file on its host.
    pub location: Location,
    pub state: CopyState,
    /// Goes up when the user should be told again: with each save, and when
    /// the file is opened again.
    pub asked: u64,
}

impl HostCopy {
    /// The file's name on the host.
    pub fn name(&self) -> &str {
        self.location.path.rsplit('/').next().unwrap_or("")
    }
}

/// What the user did with copies, to be told with an Undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyAction {
    Overwrite,
    Recreate,
    Discard,
}

/// What became of copies ([`RuntimeEvent::HostCopiesDone`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiesDone {
    /// `None`: texts that had to wait were sent.
    pub action: Option<CopyAction>,
    pub host: String,
    /// The files' names.
    pub names: Vec<String>,
    /// For [`Runtime::undo_host_copies`].
    pub undo: Option<JobId>,
}

#[derive(Debug, Clone)]
struct Tracked {
    copy: HostCopy,
    toplevel: PathBuf,
    /// SHA-256 of the text to send.
    text: String,
    mode: SendMode,
    job: Option<JobId>,
    /// Another text was saved while a job was sending this one.
    newer: Option<String>,
    /// It had to wait: its arrival is worth telling.
    late: bool,
    tried: Option<Instant>,
}

impl Tracked {
    fn unsettle(&mut self) {
        self.copy.state = CopyState::Sending;
        self.job = None;
    }
}

#[derive(Debug, Clone)]
enum Undone {
    Write(HostWrite, Box<Tracked>),
    /// Each copy, with the text discarded before.
    Discard(Vec<(Option<String>, Tracked)>),
}

#[derive(Debug, Clone)]
struct CopyUndo {
    id: JobId,
    toplevel: PathBuf,
    what: Undone,
}

/// The copies followed.
#[derive(Debug, Default)]
pub(super) struct HostCopies {
    store: Option<Store>,
    keeper: Option<Keeper>,
    /// By id: only those with something to send.
    tracked: BTreeMap<String, Tracked>,
    undos: Vec<CopyUndo>,
    undoing: HashMap<JobId, CopyUndo>,
    /// Texts sent late, by host, told once none is left to send there.
    sent_late: BTreeMap<String, Vec<String>>,
    changed: bool,
}

impl Runtime {
    /// Where copies of files on SSH hosts are kept (`None`, the default: such
    /// files don't open in apps). Starts looking after those there.
    pub fn set_host_copies_dir(&mut self, dir: Option<PathBuf>, pace: Pace) {
        self.host_copies.keeper = None;
        self.host_copies.store = dir.map(Store::new);
        if let Some(store) = &self.host_copies.store {
            self.host_copies.keeper = Keeper::start(store.clone(), pace).ok();
        }
    }

    pub(super) fn host_copies_store(&self) -> Option<Store> {
        self.host_copies.store.clone()
    }

    /// Open, for a file of worktree `key` on its SSH host, by its URL (it may
    /// be outside the worktree, as an ignore file is): a copy of it, as
    /// [`RuntimeEvent::VersionReady`].
    pub fn open_host_file(&self, key: &Path, url: &Path) -> Option<JobId> {
        if !files::is_remote(url) {
            return None;
        }
        let store = self.host_copies_store()?;
        let url = url.to_path_buf();
        Some(
            self.scheduler
                .submit(JobSpec::read(key, VERSION_JOB_LABEL, move |ctx| {
                    open_copy(&store, &url, ctx)
                })),
        )
    }

    /// The copies holding something their host does not have.
    pub fn host_copies(&self) -> impl Iterator<Item = &HostCopy> {
        self.host_copies.tracked.values().map(|t| &t.copy)
    }

    /// Sends the copies `ids`: Send on those held, Try again. Skips their
    /// host's backoff.
    pub fn send_host_copies(&mut self, ids: &[String]) {
        for id in ids {
            let Some(tracked) = self.host_copies.tracked.get_mut(id) else {
                continue;
            };
            if tracked.job.is_none() {
                crate::ssh::retry(&tracked.copy.location.host);
                tracked.late = true;
                tracked.tried = None;
                tracked.unsettle();
                self.host_copies.changed = true;
            }
        }
    }

    /// Writes copy `id` over the host's changed file (`overwrite`), or
    /// creates the file that is gone. [`Runtime::undo_host_copies`] takes it
    /// back.
    pub fn force_host_copy(&mut self, id: &str, overwrite: bool) {
        let Some(tracked) = self.host_copies.tracked.get_mut(id) else {
            return;
        };
        if tracked.job.is_none() {
            tracked.mode = if overwrite {
                SendMode::Overwrite
            } else {
                SendMode::Recreate
            };
            tracked.unsettle();
            self.host_copies.changed = true;
        }
    }

    /// Gives up sending what the copies `ids` hold now. The copies keep their
    /// text, and the next save in one is sent (or asked about) as usual.
    pub fn discard_host_copies(&mut self, ids: &[String]) {
        let Some(store) = self.host_copies_store() else {
            return;
        };
        let mut dropped = Vec::new();
        for id in ids {
            match self.host_copies.tracked.get(id) {
                Some(tracked) if tracked.job.is_none() => {}
                _ => continue,
            }
            if let Some(tracked) = self.host_copies.tracked.remove(id) {
                let before = store.set_discarded(id, Some(tracked.text.clone()));
                dropped.push((before, tracked));
            }
        }
        let Some((_, first)) = dropped.first() else {
            return;
        };
        let (host, toplevel) = (first.copy.location.host.to_string(), first.toplevel.clone());
        let names = dropped
            .iter()
            .map(|(_, t)| t.copy.name().to_owned())
            .collect();
        let undo = self.push_copy_undo(toplevel, Undone::Discard(dropped));
        self.host_copies.changed = true;
        self.pending
            .push(RuntimeEvent::HostCopiesDone(Box::new(CopiesDone {
                action: Some(CopyAction::Discard),
                host,
                names,
                undo: Some(undo),
            })));
    }

    /// Whether `undo` can still be taken back.
    pub fn host_copies_undo_live(&self, undo: JobId) -> bool {
        self.host_copies.undos.iter().any(|u| u.id == undo)
    }

    /// Takes back an Overwrite, a Recreate or a Discard: the copies are
    /// asked about again. The host's file is put back unless it changed since.
    pub fn undo_host_copies(&mut self, undo: JobId) {
        let Some(at) = self.host_copies.undos.iter().position(|u| u.id == undo) else {
            return;
        };
        let undo = self.host_copies.undos.remove(at);
        self.forget_copy_undo(&undo);
        let Some(store) = self.host_copies_store() else {
            return;
        };
        match &undo.what {
            Undone::Discard(dropped) => {
                for (before, tracked) in dropped {
                    store.set_discarded(&tracked.copy.id, before.clone());
                    self.host_copies.ask_again(tracked.clone());
                }
            }
            Undone::Write(write, _) => {
                let write = write.clone();
                let spec = JobSpec::write(
                    undo.toplevel.clone(),
                    UNDO_SEND_COPY_JOB_LABEL,
                    self.refresh_after_send(&undo.toplevel),
                    move |ctx| {
                        store.take_back(&write, ctx.cancel_token())?;
                        Ok(JobOutput::Done)
                    },
                );
                let job = self.scheduler.submit(spec);
                self.host_copies.undoing.insert(job, undo);
            }
        }
    }

    /// Edit → Undo: the newest one of worktree `key`.
    pub fn undo_newest_host_copies(&mut self, key: &Path) {
        let newest = self
            .repos
            .get(key)
            .and_then(|s| s.host_copy_undo.last().copied());
        if let Some(undo) = newest {
            self.undo_host_copies(undo);
        }
    }

    /// What [`Self::undo_newest_host_copies`] would take back.
    pub fn newest_host_copy_undo(&self, key: &Path) -> Option<CopyAction> {
        let newest = self.repos.get(key)?.host_copy_undo.last()?;
        let undo = self.host_copies.undos.iter().find(|u| u.id == *newest)?;
        Some(match &undo.what {
            Undone::Discard(_) => CopyAction::Discard,
            Undone::Write(write, _) if write.created() => CopyAction::Recreate,
            Undone::Write(..) => CopyAction::Overwrite,
        })
    }

    fn push_copy_undo(&mut self, toplevel: PathBuf, what: Undone) -> JobId {
        let id = self.scheduler.reserve_id();
        self.restore_copy_undo(CopyUndo { id, toplevel, what });
        if self.host_copies.undos.len() > MAX_COPY_UNDO {
            let oldest = self.host_copies.undos.remove(0);
            self.forget_copy_undo(&oldest);
        }
        id
    }

    fn restore_copy_undo(&mut self, undo: CopyUndo) {
        if let Some(state) = self.repos.get_mut(&undo.toplevel) {
            state.host_copy_undo.push(undo.id);
            state.undo_pushed(UndoKind::HostCopy, undo.id);
        }
        self.host_copies.undos.push(undo);
    }

    fn forget_copy_undo(&mut self, undo: &CopyUndo) {
        if let Some(state) = self.repos.get_mut(&undo.toplevel) {
            state.host_copy_undo.retain(|id| *id != undo.id);
            state.undo_removed(UndoKind::HostCopy, undo.id);
        }
    }

    /// Only an open worktree has something to refresh.
    fn refresh_after_send(&self, toplevel: &Path) -> RefreshSet {
        if self.repos.contains_key(toplevel) {
            RefreshSet::EMPTY.with(RefreshKind::Status)
        } else {
            RefreshSet::EMPTY
        }
    }

    /// Takes the keeper's reports and sends what can go (each poll).
    pub(super) fn advance_host_copies(&mut self, out: &mut Vec<RuntimeEvent>) {
        let reports: Vec<Report> = match &self.host_copies.keeper {
            Some(keeper) => keeper.reports().collect(),
            None => return,
        };
        for report in reports {
            self.host_copies.saved(report);
        }
        self.submit_host_copies();
        self.host_copies.tell_late(out);
        if std::mem::take(&mut self.host_copies.changed) {
            out.push(RuntimeEvent::HostCopiesChanged);
        }
    }

    fn submit_host_copies(&mut self) {
        let Some(store) = self.host_copies_store() else {
            return;
        };
        // While a host has not answered, one send at a time tries it.
        let mut trying: Vec<String> = self
            .host_copies
            .tracked
            .values()
            .filter(|t| t.job.is_some())
            .map(|t| t.copy.location.host.key())
            .collect();
        let ids: Vec<String> = self.host_copies.tracked.keys().cloned().collect();
        for id in ids {
            let Some(tracked) = self.host_copies.tracked.get_mut(&id) else {
                continue;
            };
            let sendable = matches!(
                tracked.copy.state,
                CopyState::Sending | CopyState::Waiting(_)
            );
            if tracked.job.is_some() || !sendable {
                continue;
            }
            let host = tracked.copy.location.host.clone();
            let connected = match host_ready(&host, tracked) {
                Ready::Now { connected } => connected,
                Ready::NotYet => continue,
                Ready::Away(error) => {
                    if self.host_copies.wait(&id, Some(error)) {
                        self.host_copies.changed = true;
                    }
                    continue;
                }
            };
            if !connected {
                if trying.contains(&host.key()) {
                    continue;
                }
                trying.push(host.key());
            }
            let (store, copy) = (store.clone(), id.clone());
            let (text, mode) = (tracked.text.clone(), tracked.mode);
            let toplevel = tracked.toplevel.clone();
            tracked.tried = Some(Instant::now());
            let refresh = self.refresh_after_send(&toplevel);
            let spec = JobSpec::write(toplevel, SEND_COPY_JOB_LABEL, refresh, move |ctx| {
                store
                    .send(&copy, &text, mode, ctx.cancel_token())
                    .map(|sent| JobOutput::HostCopySent(Box::new(sent)))
            });
            let job = self.scheduler.submit(spec);
            if let Some(tracked) = self.host_copies.tracked.get_mut(&id) {
                tracked.job = Some(job);
            }
        }
    }

    /// Applies a send's or an undo's result; whether the event was one.
    pub(super) fn apply_host_copy_event(
        &mut self,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        match label {
            SEND_COPY_JOB_LABEL => {
                match kind {
                    EventKind::Finished(result) => self.copy_sent(job, result, out),
                    // The tab closed under it: sent again.
                    EventKind::Cancelled => self.copy_sent(job, &Err(cancelled_send()), out),
                    EventKind::Started | EventKind::Progress(_) => {}
                }
                true
            }
            UNDO_SEND_COPY_JOB_LABEL => {
                let state = match kind {
                    EventKind::Started => JobState::Started,
                    EventKind::Progress(progress) => JobState::Progress(progress.clone()),
                    EventKind::Finished(result) => {
                        JobState::Finished(result.as_ref().err().cloned())
                    }
                    EventKind::Cancelled => JobState::Cancelled,
                };
                self.copy_taken_back(job, &state);
                out.push(RuntimeEvent::Job {
                    repo: repo.to_path_buf(),
                    job,
                    label: label.to_owned(),
                    state,
                });
                true
            }
            _ => false,
        }
    }

    fn copy_sent(
        &mut self,
        job: JobId,
        result: &Result<JobOutput, GitError>,
        out: &mut Vec<RuntimeEvent>,
    ) {
        let copies = &mut self.host_copies;
        let Some(id) = copies
            .tracked
            .iter()
            .find(|(_, t)| t.job == Some(job))
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        copies.changed = true;
        let Some(mut tracked) = copies.tracked.remove(&id) else {
            return;
        };
        tracked.job = None;
        // A text saved meanwhile is sent next, whatever became of this one.
        let newer = tracked.newer.take();
        let host = tracked.copy.location.host.clone();
        let mut write = None;
        let mut keep = true;
        match result {
            Ok(JobOutput::HostCopySent(sent)) => match &**sent {
                Sent::Done { undo } => {
                    keep = false;
                    if tracked.late && undo.is_none() {
                        let names = copies.sent_late.entry(host.to_string()).or_default();
                        names.push(tracked.copy.name().to_owned());
                    }
                    write.clone_from(undo);
                }
                Sent::Changed => tracked.copy.state = CopyState::Changed,
                Sent::Gone => tracked.copy.state = CopyState::Gone,
                Sent::NoWorktree => tracked.copy.state = CopyState::NoWorktree,
                // Being saved: the keeper reports what it became.
                Sent::Unsettled => keep = false,
            },
            Ok(_) => keep = false,
            Err(err) if err.kind == GitErrorKind::Cancelled => tracked.unsettle(),
            Err(err) if err.kind == GitErrorKind::SshConnect => {
                let error = match crate::ssh::state(&host) {
                    ConnState::Disconnected { error, .. } | ConnState::Reconnecting { error } => {
                        Some(error)
                    }
                    ConnState::Connected | ConnState::NotConnected => None,
                };
                tracked.copy.state = CopyState::Waiting(error);
                tracked.late = true;
            }
            Err(err) => tracked.copy.state = CopyState::Failed(err.clone()),
        }
        if let Some(write) = write {
            let mut before = tracked.clone();
            before.mode = SendMode::Check;
            let action = if write.created() {
                before.copy.state = CopyState::Gone;
                CopyAction::Recreate
            } else {
                before.copy.state = CopyState::Changed;
                CopyAction::Overwrite
            };
            let undo = self.push_copy_undo(
                tracked.toplevel.clone(),
                Undone::Write(write, Box::new(before)),
            );
            out.push(RuntimeEvent::HostCopiesDone(Box::new(CopiesDone {
                action: Some(action),
                host: host.to_string(),
                names: vec![tracked.copy.name().to_owned()],
                undo: Some(undo),
            })));
        }
        if let Some(state) = self.repos.get_mut(&tracked.toplevel) {
            if !keep {
                // An ignore file opened from the Ignore rules window.
                reload_ignore_rules(&self.scheduler, state);
            }
        }
        match newer {
            Some(text) if keep || text != tracked.text => {
                tracked.text = text;
                tracked.mode = SendMode::Check;
                tracked.unsettle();
                self.host_copies.tracked.insert(id, tracked);
            }
            _ if keep => {
                self.host_copies.tracked.insert(id, tracked);
            }
            _ => {}
        }
    }

    fn copy_taken_back(&mut self, job: JobId, state: &JobState) {
        let failed = match state {
            JobState::Started | JobState::Progress(_) => return,
            JobState::Finished(None) => false,
            JobState::Finished(Some(err)) if err.stderr == CHANGED_SINCE => {
                self.host_copies.undoing.remove(&job);
                self.host_copies.changed = true;
                return;
            }
            JobState::Finished(Some(_)) | JobState::Cancelled => true,
        };
        let Some(undo) = self.host_copies.undoing.remove(&job) else {
            return;
        };
        if failed {
            // The host dropped: still there to try again.
            self.restore_copy_undo(undo);
        } else if let Undone::Write(_, tracked) = undo.what {
            self.host_copies.ask_again(*tracked);
        }
    }

    /// Open gave copy `id` out again: what it holds unsent is asked about
    /// again.
    pub(super) fn host_copy_opened(&mut self, id: &str) {
        if let Some(tracked) = self.host_copies.tracked.get_mut(id) {
            tracked.copy.asked += 1;
            self.host_copies.changed = true;
        }
    }
}

impl HostCopies {
    /// A copy's text is new and has held still.
    fn saved(&mut self, report: Report) {
        let Report { copy, text, found } = report;
        let Some(location) = copy.location() else {
            return;
        };
        if copy.discarded.is_some() && copy.discarded.as_deref() != Some(text.as_str()) {
            // Saved again since: the same text is a new save the next time.
            if let Some(store) = &self.store {
                store.set_discarded(&copy.id, None);
            }
        }
        let sending = self.tracked.get(&copy.id).is_some_and(|t| t.job.is_some());
        if !copy.is_unsent(&text) && !sending {
            self.changed |= self.tracked.remove(&copy.id).is_some();
            return;
        }
        if let Some(store) = &self.store {
            store.touch(&copy.id);
        }
        self.changed = true;
        let tracked = self
            .tracked
            .entry(copy.id.clone())
            .or_insert_with(|| Tracked {
                copy: HostCopy {
                    id: copy.id.clone(),
                    location,
                    state: CopyState::Sending,
                    asked: 0,
                },
                toplevel: copy.toplevel.clone(),
                text: String::new(),
                mode: SendMode::Check,
                job: None,
                newer: None,
                late: false,
                tried: None,
            });
        tracked.copy.asked += 1;
        if sending {
            tracked.newer = Some(text);
            return;
        }
        tracked.text = text;
        tracked.mode = SendMode::Check;
        tracked.late = found;
        tracked.copy.state = if found {
            CopyState::Held
        } else {
            CopyState::Sending
        };
    }

    /// Puts back a copy whose Overwrite, Recreate or Discard was undone,
    /// unless it was saved again since.
    fn ask_again(&mut self, mut tracked: Tracked) {
        if self.tracked.contains_key(&tracked.copy.id) {
            return;
        }
        tracked.copy.asked += 1;
        tracked.job = None;
        self.tracked.insert(tracked.copy.id.clone(), tracked);
        self.changed = true;
    }

    /// Copy `id` waits for its host; whether that is new.
    fn wait(&mut self, id: &str, error: Option<ConnectError>) -> bool {
        let Some(tracked) = self.tracked.get_mut(id) else {
            return false;
        };
        let state = CopyState::Waiting(error);
        tracked.late = true;
        if tracked.copy.state == state {
            return false;
        }
        tracked.copy.state = state;
        true
    }

    /// Tells of the texts sent late to each host none is on its way to.
    fn tell_late(&mut self, out: &mut Vec<RuntimeEvent>) {
        if self.sent_late.is_empty() {
            return;
        }
        let busy: Vec<String> = self
            .tracked
            .values()
            .filter(|t| matches!(t.copy.state, CopyState::Sending | CopyState::Waiting(_)))
            .map(|t| t.copy.location.host.to_string())
            .collect();
        let (wait, tell): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.sent_late)
            .into_iter()
            .partition(|(host, _)| busy.contains(host));
        self.sent_late = wait;
        for (host, names) in tell {
            out.push(RuntimeEvent::HostCopiesDone(Box::new(CopiesDone {
                action: None,
                host,
                names,
                undo: None,
            })));
        }
    }
}

/// Opens the host's file `url` through a copy, in a job of its worktree.
pub(super) fn open_copy(
    store: &Store,
    url: &Path,
    ctx: &JobContext,
) -> Result<JobOutput, GitError> {
    let copy = store.open(url, ctx.repo(), ctx.cancel_token())?;
    Ok(JobOutput::Version(OpenedFile {
        path: store.file(&copy),
        copy: Some(copy.id),
    }))
}

fn cancelled_send() -> GitError {
    GitError::new(SEND_COPY_JOB_LABEL, GitErrorKind::Cancelled, "cancelled")
}

enum Ready {
    Now {
        connected: bool,
    },
    NotYet,
    /// It can't be reached for now, or needs the user.
    Away(ConnectError),
}

/// Whether to try `host` now for `tracked`: a host out of reach is tried
/// again at the pool's pace, one that wants something of the user (a key
/// trusted, a login fixed) once something else got through.
fn host_ready(host: &Host, tracked: &Tracked) -> Ready {
    let rested = tracked.tried.is_none_or(|at| at.elapsed() >= SEND_PAUSE);
    match crate::ssh::state(host) {
        ConnState::Connected | ConnState::NotConnected if !rested => Ready::NotYet,
        ConnState::Connected => Ready::Now { connected: true },
        ConnState::NotConnected => Ready::Now { connected: false },
        ConnState::Reconnecting { .. } => Ready::NotYet,
        ConnState::Disconnected {
            error, retry_in, ..
        } => {
            let first = tracked.tried.is_none();
            let retried = matches!(error.class, ConnectClass::Unreachable | ConnectClass::Other);
            if retry_in.is_zero() && rested && (first || retried) {
                Ready::Now { connected: false }
            } else {
                Ready::Away(error)
            }
        }
    }
}
