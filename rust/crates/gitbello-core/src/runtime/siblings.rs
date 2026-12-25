//! What the open worktrees of one repository share (ARCHITECTURE §3.6): the
//! worktree list, every worktree's badge and which ones are finished. Each is
//! read once for all of them, and only for what changed:
//!
//! - an open worktree's badge comes from its own status;
//! - a worktree that is not open is watched for its badge alone (polled when
//!   it can't be) and read when it changes: a commit, a checkout or an
//!   operation at once, edits and staging at most once per
//!   [`PollIntervals::badge_cooldown`](super::PollIntervals::badge_cooldown);
//! - the list is read by one worktree, which hands it to the others.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::finished::{submit_finished_scan, FinishedInput, FINISHED_SCAN_JOB_LABEL};
use super::{normalize, RepoState, Runtime, RuntimeEvent, WatchMode};
use crate::jobs::{
    EventKind, JobId, JobOutput, JobPriority, JobScheduler, JobSpec, RefreshKind, RefreshSet,
};
use crate::repo::Worktree;
use crate::sidebar::Badge;
use crate::watch::{BadgeChange, RepoWatcher};
use crate::worktrees::FinishedWorktree;

/// Reads the badge of a worktree that is not open. Its job's repository is
/// the worktree itself.
pub const BADGE_JOB_LABEL: &str = "read worktree badge";

/// Badge reads of one repository running side by side.
const READS_AT_ONCE: usize = 2;

/// The first read waits for the watch to start, but not longer than this (a
/// long walk on Linux).
const WATCH_WAIT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Shared {
    /// Per repository, by its common dir.
    repos: HashMap<PathBuf, Siblings>,
    /// Open worktrees whose watcher saw the worktree list change.
    lists_wanted: ListsWanted,
    /// The folders each running job deletes or moves: not watched meanwhile.
    releases: Mutex<HashMap<JobId, Vec<PathBuf>>>,
}

/// Filled on the watcher's thread.
pub(super) type ListsWanted = Arc<Mutex<HashSet<PathBuf>>>;

#[derive(Default)]
struct Siblings {
    /// Every worktree's last badge, by its path in the list.
    badges: HashMap<PathBuf, Badge>,
    /// The worktrees that are not open, by their path in the list.
    unopened: HashMap<PathBuf, Unopened>,
    /// The list or what is open changed: `unopened` is to be worked out again.
    stale: bool,
    finished: Finished,
}

#[derive(Default)]
struct Finished {
    /// What the last scan answered for, or the running one will.
    input: Option<FinishedInput>,
    /// The running scan and the open worktree it runs for.
    scan: Option<(JobId, PathBuf)>,
    list: Vec<FinishedWorktree>,
}

/// How a worktree that is not open says that it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Notice {
    Watched,
    Polled,
    /// On an SSH host: read when a job, the focus or F5 asks.
    Asked,
}

#[derive(Debug)]
struct Unopened {
    /// Its path as open worktrees' keys are written.
    key: PathBuf,
    notice: Notice,
    /// When to read it next, if a read is wanted.
    due: Option<Instant>,
    /// The wanted read is for edits or staging alone.
    quiet: bool,
    /// The files edited, when nothing else changed: git may ignore them all.
    files: Option<HashSet<PathBuf>>,
    /// Edits before this wait for it.
    cooldown_until: Option<Instant>,
    last_read: Option<Instant>,
    reading: Option<JobId>,
}

impl Unopened {
    fn new(key: PathBuf, notice: Notice, due: Instant) -> Self {
        Self {
            key,
            notice,
            due: Some(due),
            quiet: false,
            files: None,
            cooldown_until: None,
            last_read: None,
            reading: None,
        }
    }

    fn read_now(&mut self, now: Instant) {
        self.due = Some(now);
        self.quiet = false;
        self.files = None;
    }

    /// Reads it unless its badge is younger than `cooldown` and nothing
    /// changed since.
    fn read_if_old(&mut self, now: Instant, cooldown: Duration) {
        let old = self.last_read.is_none_or(|t| now - t >= cooldown);
        if self.due.is_some() || (old && self.reading.is_none()) {
            self.read_now(now);
        }
    }

    /// A job may have changed it in a way its watch does not see (a fetch
    /// moves its upstream): reads it once its badge is older than `cooldown`.
    fn read_once_old(&mut self, now: Instant, cooldown: Duration) {
        let due = self.last_read.map_or(now, |t| now.max(t + cooldown));
        if self.due.is_none() {
            self.quiet = true;
        }
        self.due = Some(self.due.map_or(due, |wanted| wanted.min(due)));
        self.files = None;
    }

    fn changed(&mut self, change: BadgeChange, now: Instant) {
        if change.at_once {
            self.read_now(now);
            return;
        }
        let due = self.cooldown_until.map_or(now, |until| until.max(now));
        if let Some(wanted) = self.due {
            if self.quiet {
                let earlier = BadgeChange {
                    at_once: false,
                    files: self.files.take(),
                };
                self.files = earlier.and(change).files;
            }
            self.due = Some(wanted.min(due));
        } else {
            self.due = Some(due);
            self.quiet = true;
            self.files = change.files;
        }
    }

    /// Whether to start a read at `now`; `busy`: its files are being written.
    fn is_due(&self, now: Instant, busy: impl FnOnce() -> bool) -> bool {
        self.reading.is_none() && self.due.is_some_and(|due| due <= now) && !(self.quiet && busy())
    }

    /// Starts the read; returns the files to check first, if only files
    /// changed.
    fn start(&mut self, now: Instant, cooldown: Duration) -> Option<HashSet<PathBuf>> {
        if self.quiet {
            self.cooldown_until = Some(now + cooldown);
        }
        self.due = None;
        self.quiet = false;
        self.files.take()
    }
}

impl Shared {
    /// Where the watcher's thread puts the worktrees whose list changed.
    pub(super) fn lists_wanted(&self) -> ListsWanted {
        Arc::clone(&self.lists_wanted)
    }

    fn mark_all_stale(&mut self) {
        for siblings in self.repos.values_mut() {
            siblings.stale = true;
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn common_dir(state: &RepoState) -> Option<&Path> {
    state.paths.as_ref().map(|p| p.common_dir.as_path())
}

/// Whether `state` can read for its siblings.
fn reads(state: &RepoState) -> bool {
    state.is_ready() && !state.missing
}

fn submit_read(
    scheduler: &JobScheduler,
    worktree: &Path,
    files: Option<HashSet<PathBuf>>,
) -> JobId {
    let job = JobSpec::read(worktree, BADGE_JOB_LABEL, move |ctx| {
        let (backend, path, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
        if !crate::files::metadata(path).is_ok_and(|m| m.is_folder()) {
            return Ok(JobOutput::HomeBadge(Box::new(None)));
        }
        if let Some(files) = files.filter(|files| !files.is_empty()) {
            let files: Vec<PathBuf> = files.into_iter().collect();
            let ignored = backend
                .ignored(path, &files, cancel)
                .is_ok_and(|ignored| ignored.len() == files.len());
            if ignored {
                return Ok(JobOutput::Done);
            }
        }
        let badge = crate::jobs::worktree_badge(backend, path, cancel);
        Ok(JobOutput::HomeBadge(Box::new(badge)))
    });
    scheduler.submit(job.with_priority(JobPriority::Background))
}

impl Runtime {
    /// Before worktree `key` opens: nothing else watches or reads it.
    pub(super) fn stop_reading_badge(&mut self, key: &Path) {
        for siblings in self.shared.repos.values_mut() {
            siblings.unopened.retain(|path, unopened| {
                let keep = unopened.key != key;
                if !keep {
                    let_go(&self.scheduler, self.watcher.as_ref(), path);
                }
                keep
            });
        }
    }

    /// Worktree `key` closes: what it was reading for its siblings goes to
    /// another one. Called while its jobs still run.
    pub(super) fn sibling_closing(&mut self, key: &Path) {
        let Some(common) = self.repos.get(key).and_then(common_dir) else {
            return;
        };
        let common = common.to_path_buf();
        let heir = self
            .repos
            .values()
            .find(|s| s.key != key && common_dir(s) == Some(&common) && reads(s))
            .map(|s| s.key.clone());
        let Some(siblings) = self.shared.repos.get_mut(&common) else {
            return;
        };
        siblings.stale = true;
        let scanning = siblings
            .finished
            .scan
            .as_ref()
            .is_some_and(|(_, by)| by == key);
        if scanning {
            siblings.finished.input = None;
            siblings.finished.scan = None;
        }
        let Some(heir) = heir else {
            return;
        };
        let list = self
            .scheduler
            .pending_refreshes(key)
            .contains(RefreshKind::Worktrees);
        if list {
            lock(&self.shared.lists_wanted).insert(heir.clone());
        }
        if scanning {
            self.scan_finished(&heir);
        }
    }

    /// Submits a job that deletes or moves `folders`: the watch on each ends
    /// first (Windows keeps a watched folder), until the job is over.
    pub(super) fn submit_releasing(&self, folders: Vec<PathBuf>, spec: JobSpec) -> JobId {
        for folder in &folders {
            let same = normalize(folder);
            for siblings in self.shared.repos.values() {
                for (path, unopened) in &siblings.unopened {
                    if path == folder || unopened.key == same {
                        let_go(&self.scheduler, self.watcher.as_ref(), path);
                    }
                }
            }
        }
        // Held while the job is submitted, so its end is never seen first.
        let mut releases = lock(&self.shared.releases);
        let job = self.scheduler.submit(spec);
        let folders = folders.iter().map(|f| normalize(f)).collect();
        releases.insert(job, folders);
        job
    }

    /// Job `job` is over: the folders it held back may be watched again.
    pub(super) fn end_release(&mut self, job: JobId) {
        let Some(folders) = lock(&self.shared.releases).remove(&job) else {
            return;
        };
        // Their watch ended when the job was submitted: they start over.
        for siblings in self.shared.repos.values_mut() {
            siblings
                .unopened
                .retain(|_, unopened| !folders.contains(&unopened.key));
        }
        self.shared.mark_all_stale();
    }

    /// Reads the badges of the worktrees of `key`'s repository that are not
    /// open again: all of them, or (`if_old`) those that changed or were last
    /// read longer ago than the cooldown.
    pub(super) fn refresh_badges(&mut self, key: &Path, if_old: bool) {
        let common = self.repos.get(key).and_then(common_dir);
        let Some(siblings) = common.and_then(|c| self.shared.repos.get_mut(c)) else {
            return;
        };
        let now = Instant::now();
        for unopened in siblings.unopened.values_mut() {
            if if_old {
                unopened.read_if_old(now, self.polling.intervals.badge_cooldown);
            } else {
                unopened.read_now(now);
            }
        }
    }

    /// A job of worktree `key` asked for the badges. Nothing else says that it
    /// changed one that is not watched: those are read now.
    pub(super) fn badges_after_job(&mut self, key: &Path) {
        let common = self.repos.get(key).and_then(common_dir);
        let Some(siblings) = common.and_then(|c| self.shared.repos.get_mut(c)) else {
            return;
        };
        let now = Instant::now();
        for unopened in siblings.unopened.values_mut() {
            if unopened.notice == Notice::Watched {
                unopened.read_once_old(now, self.polling.intervals.badge_cooldown);
            } else {
                unopened.read_now(now);
            }
        }
    }

    /// Worktree `path` is not open and can't be watched: polls it. False when
    /// it is not one of those.
    pub(super) fn poll_badge(&mut self, path: &Path) -> bool {
        let now = Instant::now();
        let mut found = false;
        for siblings in self.shared.repos.values_mut() {
            if let Some(unopened) = siblings.unopened.get_mut(path) {
                unopened.notice = Notice::Polled;
                unopened.read_now(now);
                found = true;
            }
        }
        found
    }

    /// The badge in worktree `key`'s own status, for its siblings.
    pub(super) fn share_own_badge(&mut self, key: &Path, out: &mut Vec<RuntimeEvent>) {
        let Some(state) = self.repos.get(key) else {
            return;
        };
        let (Some(common), Some(status), Some(toplevel), Some(worktrees)) = (
            common_dir(state),
            state.status.as_ref(),
            state.toplevel.as_deref(),
            state.worktrees.as_ref(),
        ) else {
            return;
        };
        let listed = worktrees
            .iter()
            .find(|wt| wt.path == toplevel)
            .or_else(|| worktrees.iter().find(|wt| normalize(&wt.path) == toplevel))
            .or_else(|| {
                let toplevel = normalize(toplevel);
                worktrees.iter().find(|wt| normalize(&wt.path) == toplevel)
            });
        let Some(path) = listed.map(|wt| wt.path.clone()) else {
            return;
        };
        let badge = Badge::new(Some(status), state.operation);
        let common = common.to_path_buf();
        self.set_badge(&common, &path, Some(badge), Some(key), out);
    }

    /// Shows `badge` for worktree `path` in every open worktree of the
    /// repository at `common`; `own`, the worktree itself, shows its status.
    fn set_badge(
        &mut self,
        common: &Path,
        path: &Path,
        badge: Option<Badge>,
        own: Option<&Path>,
        out: &mut Vec<RuntimeEvent>,
    ) {
        let siblings = self.shared.repos.entry(common.to_path_buf()).or_default();
        match &badge {
            Some(badge) => siblings.badges.insert(path.to_path_buf(), badge.clone()),
            None => siblings.badges.remove(path),
        };
        for state in self.repos.values_mut() {
            if common_dir(state) != Some(common)
                || state.worktree_badges.get(path) == badge.as_ref()
            {
                continue;
            }
            match &badge {
                Some(badge) => state
                    .worktree_badges
                    .insert(path.to_path_buf(), badge.clone()),
                None => state.worktree_badges.remove(path),
            };
            if own != Some(state.key.as_path()) {
                out.push(RuntimeEvent::Updated {
                    repo: state.key.clone(),
                    kind: RefreshKind::WorktreeBadges,
                });
            }
        }
    }

    /// Worktree `key` read the worktree list (job `job`): its siblings take
    /// it, and the worktrees that are not open are worked out again.
    pub(super) fn share_worktrees(
        &mut self,
        key: &Path,
        job: JobId,
        list: &[Worktree],
        out: &mut Vec<RuntimeEvent>,
    ) {
        let Some(common) = self.repos.get(key).and_then(common_dir) else {
            return;
        };
        let common = common.to_path_buf();
        for state in self.repos.values_mut() {
            if state.key == key
                || common_dir(state) != Some(&common)
                || state.refresh_overtaken(RefreshKind::Worktrees, job, true)
            {
                continue;
            }
            state.loaded = state.loaded.with(RefreshKind::Worktrees);
            if state.worktrees.as_deref() != Some(list) {
                state.worktrees = Some(list.to_vec());
                out.push(RuntimeEvent::Updated {
                    repo: state.key.clone(),
                    kind: RefreshKind::Worktrees,
                });
            }
        }
        self.shared.repos.entry(common).or_default().stale = true;
    }

    /// Looks for finished worktrees again when what decides it changed in
    /// worktree `key`'s refs or list; else it takes what the last look found.
    pub(super) fn scan_finished(&mut self, key: &Path) {
        let Some(state) = self.repos.get(key).filter(|s| reads(s)) else {
            return;
        };
        let (Some(common), Some(input)) = (common_dir(state), FinishedInput::of(state)) else {
            return;
        };
        let finished = &mut self
            .shared
            .repos
            .entry(common.to_path_buf())
            .or_default()
            .finished;
        if finished.input.as_ref() == Some(&input) {
            return;
        }
        if let Some((job, _)) = finished.scan.take() {
            self.scheduler.cancel(job);
        }
        finished.scan = submit_finished_scan(&self.scheduler, state, &input)
            .map(|job| (job, key.to_path_buf()));
        if finished.scan.is_none() {
            // No linked worktree: nothing to look for.
            finished.list.clear();
        }
        finished.input = Some(input);
    }

    /// Handles the events of this file's jobs; whether it was one.
    pub(super) fn apply_sibling_event(
        &mut self,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        let ended = matches!(kind, EventKind::Finished(_) | EventKind::Cancelled);
        if label == BADGE_JOB_LABEL {
            let read = self.shared.repos.iter_mut().find_map(|(common, siblings)| {
                let unopened = siblings.unopened.get_mut(repo)?;
                (unopened.reading == Some(job)).then_some((common.clone(), unopened))
            });
            if let (true, Some((common, unopened))) = (ended, read) {
                unopened.reading = None;
                unopened.last_read = Some(Instant::now());
                if let EventKind::Finished(Ok(JobOutput::HomeBadge(badge))) = kind {
                    self.set_badge(&common, repo, (**badge).clone(), None, out);
                }
            }
            return true;
        }
        if label != FINISHED_SCAN_JOB_LABEL {
            return false;
        }
        let scanned = self
            .shared
            .repos
            .values_mut()
            .map(|siblings| &mut siblings.finished)
            .find(|f| f.scan.as_ref().is_some_and(|(scan, _)| *scan == job));
        if let (true, Some(finished)) = (ended, scanned) {
            finished.scan = None;
            match kind {
                EventKind::Finished(Ok(JobOutput::Finished(list))) => {
                    finished.list.clone_from(list);
                }
                // Looked for again with the next refs or list.
                _ => finished.input = None,
            }
        }
        true
    }

    /// Starts the shared reads that are due and hands out what they found.
    pub(super) fn advance_siblings(&mut self, out: &mut Vec<RuntimeEvent>) {
        self.request_lists();
        let now = Instant::now();
        if let Some(watcher) = &self.watcher {
            for (path, change) in watcher.take_badge_changes() {
                for siblings in self.shared.repos.values_mut() {
                    if let Some(unopened) = siblings.unopened.get_mut(&path) {
                        unopened.changed(change.clone(), now);
                    }
                }
            }
        }
        let stale: Vec<PathBuf> = self
            .shared
            .repos
            .iter()
            .filter(|(_, siblings)| siblings.stale)
            .map(|(common, _)| common.clone())
            .collect();
        for common in stale {
            self.find_unopened(&common, now, out);
        }
        self.hand_out_finished(out);
        self.submit_badge_reads(now);
    }

    /// One read of the worktree list per repository whose list changed, by
    /// the worktree on screen when it is one of them.
    fn request_lists(&mut self) {
        let wanted = std::mem::take(&mut *lock(&self.shared.lists_wanted));
        let mut readers: HashMap<&Path, &Path> = HashMap::new();
        for key in &wanted {
            let Some(state) = self.repos.get(key).filter(|s| reads(s)) else {
                continue;
            };
            let shown = self.polling.shown.as_deref() == Some(state.key.as_path());
            if let Some(common) = common_dir(state) {
                if shown || !readers.contains_key(common) {
                    readers.insert(common, &state.key);
                }
            }
        }
        for key in readers.into_values() {
            let list = RefreshSet::EMPTY.with(RefreshKind::Worktrees);
            self.scheduler.request_refresh(key, list);
        }
    }

    /// Works out which worktrees of the repository at `common` are not open,
    /// and watches (or polls) those.
    fn find_unopened(&mut self, common: &Path, now: Instant, out: &mut Vec<RuntimeEvent>) {
        let open: Vec<&RepoState> = self
            .repos
            .values()
            .filter(|s| common_dir(s) == Some(common))
            .collect();
        let Some(siblings) = self.shared.repos.get_mut(common) else {
            return;
        };
        if open.is_empty() {
            for path in siblings.unopened.keys() {
                let_go(&self.scheduler, self.watcher.as_ref(), path);
            }
            self.shared.repos.remove(common);
            return;
        }
        let Some(list) = open.iter().find_map(|s| s.worktrees.as_ref()) else {
            return; // Its first read marks it again.
        };
        siblings.stale = false;
        let watched = open.iter().any(|s| s.poll.mode == WatchMode::Watched);
        // One being opened counts: its paths are not known yet.
        let taken: HashSet<PathBuf> = self
            .repos
            .values()
            .flat_map(|s| {
                [
                    Some(normalize(&s.key)),
                    s.toplevel.as_deref().map(normalize),
                ]
            })
            .flatten()
            .chain(lock(&self.shared.releases).values().flatten().cloned())
            .collect();
        let unopened: HashMap<&Path, PathBuf> = list
            .iter()
            .filter(|wt| !wt.bare && wt.prunable.is_none())
            .map(|wt| (wt.path.as_path(), normalize(&wt.path)))
            .filter(|(_, key)| !taken.contains(key))
            .collect();
        siblings.unopened.retain(|path, _| {
            let keep = unopened.contains_key(path.as_path());
            if !keep {
                let_go(&self.scheduler, self.watcher.as_ref(), path);
            }
            keep
        });
        for (path, key) in unopened {
            if siblings.unopened.contains_key(path) {
                continue;
            }
            let (notice, due) = match &self.watcher {
                _ if crate::ssh::Location::is_ssh(path) => (Notice::Asked, now),
                Some(watcher) if watched => {
                    watcher.watch_badge(path, common);
                    (Notice::Watched, now + WATCH_WAIT)
                }
                _ => (Notice::Polled, now),
            };
            let entry = Unopened::new(key, notice, due);
            siblings.unopened.insert(path.to_path_buf(), entry);
        }
        siblings
            .badges
            .retain(|path, _| list.iter().any(|wt| wt.path == *path));

        // Every open worktree shows the same badges, its own aside.
        let badges = siblings.badges.clone();
        let mut own = Vec::new();
        for state in self.repos.values_mut() {
            if common_dir(state) != Some(common) {
                continue;
            }
            own.push(state.key.clone());
            if state.worktree_badges != badges {
                state.worktree_badges.clone_from(&badges);
                out.push(RuntimeEvent::Updated {
                    repo: state.key.clone(),
                    kind: RefreshKind::WorktreeBadges,
                });
            }
        }
        for key in own {
            self.share_own_badge(&key, out);
        }
    }

    fn hand_out_finished(&mut self, out: &mut Vec<RuntimeEvent>) {
        for state in self.repos.values_mut() {
            let found = common_dir(state).and_then(|c| self.shared.repos.get(c));
            let Some(finished) = found.map(|s| &s.finished) else {
                continue;
            };
            // A scan still running keeps what the last one found.
            if finished.scan.is_none()
                && finished.input.is_some()
                && state.set_finished(&finished.list)
            {
                out.push(RuntimeEvent::Updated {
                    repo: state.key.clone(),
                    kind: RefreshKind::Worktrees,
                });
            }
        }
    }

    fn submit_badge_reads(&mut self, now: Instant) {
        let intervals = &self.polling.intervals;
        // A read would hold a folder that a job is deleting.
        let released: HashSet<PathBuf> = lock(&self.shared.releases)
            .values()
            .flatten()
            .cloned()
            .collect();
        for siblings in self.shared.repos.values_mut() {
            let mut running = 0;
            for unopened in siblings.unopened.values_mut() {
                let old = unopened
                    .last_read
                    .is_some_and(|t| now - t >= intervals.background);
                if unopened.notice == Notice::Polled && unopened.reading.is_none() && old {
                    unopened.read_now(now);
                }
                running += usize::from(unopened.reading.is_some());
            }
            let busy = |path: &Path| self.watcher.as_ref().is_some_and(|w| w.badge_busy(path));
            let mut due: Vec<(&PathBuf, &mut Unopened)> = siblings
                .unopened
                .iter_mut()
                .filter(|(path, unopened)| {
                    unopened.is_due(now, || busy(path)) && !released.contains(&unopened.key)
                })
                .collect();
            due.sort_by_key(|(_, unopened)| unopened.due);
            for (path, unopened) in due.into_iter().take(READS_AT_ONCE.saturating_sub(running)) {
                let files = unopened.start(now, intervals.badge_cooldown);
                unopened.reading = Some(submit_read(&self.scheduler, path, files));
            }
        }
    }
}

/// Stops watching and reading worktree `path`, which was not open.
fn let_go(scheduler: &JobScheduler, watcher: Option<&RepoWatcher>, path: &Path) {
    if let Some(watcher) = watcher {
        watcher.unwatch(path);
    }
    scheduler.cancel_label(path, BADGE_JOB_LABEL);
}

#[cfg(test)]
mod tests {
    use super::*;

    const COOLDOWN: Duration = Duration::from_secs(30);

    fn edit(files: &[&str]) -> BadgeChange {
        BadgeChange {
            at_once: false,
            files: Some(files.iter().map(PathBuf::from).collect()),
        }
    }

    fn at_once() -> BadgeChange {
        BadgeChange {
            at_once: true,
            files: None,
        }
    }

    /// A worktree read once, at `start`.
    fn read_once(start: Instant) -> Unopened {
        let mut wt = Unopened::new(PathBuf::from("/wt"), Notice::Watched, start);
        assert!(
            wt.is_due(start, || true),
            "the first read waits for nothing"
        );
        assert_eq!(wt.start(start, COOLDOWN), None);
        wt.last_read = Some(start);
        wt
    }

    #[test]
    fn edits_are_read_at_once_and_then_once_per_cooldown() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut wt = read_once(start);

        // The first edit is read at once, once its writer is done.
        wt.changed(edit(&["a"]), at(1));
        assert!(!wt.is_due(at(1), || true));
        assert!(wt.is_due(at(1), || false));
        let files: HashSet<PathBuf> = [PathBuf::from("a")].into();
        assert_eq!(wt.start(at(1), COOLDOWN), Some(files));

        // The next ones wait for the cooldown, however many there are.
        wt.changed(edit(&["a"]), at(2));
        wt.changed(edit(&["b"]), at(20));
        assert!(!wt.is_due(at(30), || false));
        assert!(wt.is_due(at(31), || false));
        let files: HashSet<PathBuf> = ["a", "b"].map(PathBuf::from).into();
        assert_eq!(wt.start(at(31), COOLDOWN), Some(files));

        // After a quiet spell the first one is read at once again.
        wt.changed(edit(&["a"]), at(100));
        assert!(wt.is_due(at(100), || false));
    }

    #[test]
    fn a_commit_does_not_wait_for_the_cooldown() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut wt = read_once(start);
        wt.changed(edit(&["a"]), at(1));
        wt.start(at(1), COOLDOWN);
        wt.changed(edit(&["a"]), at(2));
        wt.changed(at_once(), at(3));
        assert!(wt.is_due(at(3), || true), "even while files are written");
        assert_eq!(wt.start(at(3), COOLDOWN), None, "the status is read");
        // The cooldown of the edits goes on.
        wt.changed(edit(&["a"]), at(4));
        assert!(!wt.is_due(at(30), || false));
        assert!(wt.is_due(at(31), || false));
    }

    #[test]
    fn focus_reads_what_is_old_or_changed() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut wt = read_once(start);
        wt.read_if_old(at(10), COOLDOWN);
        assert_eq!(wt.due, None);
        wt.read_if_old(at(30), COOLDOWN);
        assert!(wt.is_due(at(30), || true));

        let mut wt = read_once(start);
        wt.changed(edit(&["a"]), at(1));
        wt.start(at(1), COOLDOWN);
        wt.last_read = Some(at(1));
        wt.changed(edit(&["a"]), at(2));
        wt.read_if_old(at(3), COOLDOWN);
        assert!(wt.is_due(at(3), || true), "an edit still waiting is read");
    }

    #[test]
    fn a_job_reads_a_young_badge_once_it_is_old() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut wt = read_once(start);
        wt.read_once_old(at(10), COOLDOWN);
        assert!(!wt.is_due(at(29), || false));
        assert!(wt.is_due(at(30), || false));
        // An edit meanwhile is read at its own time, with a full status.
        wt.changed(edit(&["a"]), at(12));
        assert!(wt.is_due(at(12), || false));
        assert_eq!(wt.start(at(12), COOLDOWN), None);

        let mut wt = read_once(start);
        wt.read_once_old(at(40), COOLDOWN);
        assert!(wt.is_due(at(40), || false), "an old one at once");
    }
}
