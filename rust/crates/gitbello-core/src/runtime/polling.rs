//! Refreshing by polling (ARCHITECTURE §3.6): a worktree on a network or
//! remote file system or an SSH host, or one whose folders could not be
//! watched, gets no reliable file events, so its status, refs and operation
//! are refreshed on a timer: often for the worktree on screen in a focused
//! window, rarely for the rest.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{RepoState, Runtime};
use crate::jobs::{RefreshKind, RefreshSet};

/// How often the worktree on screen is polled while the window has focus.
pub const POLL_FOREGROUND: Duration = Duration::from_secs(5);
/// How often every other polled worktree is polled, and all of them while
/// the window is in the background.
pub const POLL_BACKGROUND: Duration = Duration::from_secs(60);
/// A slow status stretches the foreground interval to this many times it,
/// so a share that takes seconds per status is not kept busy.
const STATUS_FACTOR: u32 = 4;
/// A poll whose status never reported back stops holding the next one.
const STUCK: Duration = Duration::from_secs(120);

/// How a worktree learns that its files changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WatchMode {
    /// File events, with a refresh when the window regains focus.
    #[default]
    Watched,
    /// A network or remote file system: watched where it can be, and polled.
    Remote,
    /// Watching failed (or ran out of watches): polled only.
    Unavailable,
    /// A repository on an SSH host (docs/SSH.md): polled only.
    Ssh,
}

impl WatchMode {
    pub fn polled(self) -> bool {
        self != Self::Watched
    }

    /// `watched`, `remote` or `unavailable`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Watched => "watched",
            Self::Remote => "remote",
            Self::Unavailable => "unavailable",
            Self::Ssh => "ssh",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Watched, Self::Remote, Self::Unavailable, Self::Ssh]
            .into_iter()
            .find(|mode| mode.name() == name)
    }
}

/// A worktree's polling state.
#[derive(Debug, Default)]
pub(super) struct Poll {
    pub mode: WatchMode,
    /// When the last poll was asked for (or the worktree opened).
    last: Option<Instant>,
    /// The last poll's status, until it reports back.
    started: Option<Instant>,
    /// How long the last polled status took.
    status_time: Duration,
}

/// Polling's settings, kept by the runtime.
#[derive(Debug)]
pub(super) struct Polling {
    /// The worktree on screen in a focused window, if any.
    pub foreground: Option<PathBuf>,
    /// Every repository opened takes this mode (tests and visual scripts).
    pub forced: Option<WatchMode>,
    pub foreground_every: Duration,
    pub background_every: Duration,
}

impl Default for Polling {
    fn default() -> Self {
        Self {
            foreground: None,
            forced: None,
            foreground_every: POLL_FOREGROUND,
            background_every: POLL_BACKGROUND,
        }
    }
}

/// What a poll refreshes: what the user sees change from outside. Other
/// worktrees' badges are left to focus-in (a status in each of them).
pub(super) fn poll_set() -> RefreshSet {
    [
        RefreshKind::Status,
        RefreshKind::Refs,
        RefreshKind::Operation,
    ]
    .into_iter()
    .collect()
}

impl Poll {
    /// The mode a freshly opened worktree gets: `remote` from its folders,
    /// `watched` whether watching it worked.
    pub(super) fn opened(&mut self, forced: Option<WatchMode>, remote: bool, watched: bool) {
        self.mode = forced.unwrap_or(if !watched {
            WatchMode::Unavailable
        } else if remote {
            WatchMode::Remote
        } else {
            WatchMode::Watched
        });
        self.last = Some(Instant::now());
        self.started = None;
    }

    /// A status refresh reported back (or was cancelled).
    pub(super) fn status_landed(&mut self) {
        if let Some(started) = self.started.take() {
            self.status_time = started.elapsed();
        }
    }

    /// Whether a poll is due at `now`, given how often this worktree polls.
    fn due(&mut self, now: Instant, every: Duration) -> bool {
        if let Some(started) = self.started {
            if now.duration_since(started) < STUCK {
                return false;
            }
            self.started = None;
        }
        let last = *self.last.get_or_insert(now);
        now.duration_since(last) >= every
    }
}

impl Runtime {
    /// The worktree on screen, with or without the window's focus, `None`
    /// while none is (Home): its jobs start before the other worktrees'.
    pub fn set_shown(&self, key: Option<&Path>) {
        self.scheduler.set_shown(key);
    }

    /// The worktree on screen while the window has focus, `None` while the
    /// window is in the background. Polled worktrees refresh often only
    /// while they are this one.
    pub fn set_foreground(&mut self, key: Option<&Path>) {
        self.polling.foreground = key.map(Path::to_path_buf);
    }

    /// How worktree `key` learns about changes.
    pub fn watch_mode(&self, key: &Path) -> WatchMode {
        self.repos
            .get(key)
            .map_or_else(WatchMode::default, |s| s.poll.mode)
    }

    /// Gives every open and later opened worktree `mode` (`None`: as their
    /// folders say, for repositories opened from now on). For tests and
    /// visual scripts.
    pub fn force_watch_mode(&mut self, mode: Option<WatchMode>) {
        self.polling.forced = mode;
        if let Some(mode) = mode {
            for state in self.repos.values_mut() {
                state.poll.mode = mode;
            }
        }
    }

    /// How often polled worktrees refresh, on screen and otherwise (tests).
    pub fn set_poll_intervals(&mut self, foreground: Duration, background: Duration) {
        self.polling.foreground_every = foreground;
        self.polling.background_every = background;
    }

    /// Asks for the refreshes of the polled worktrees that are due.
    pub(super) fn run_polls(&mut self) {
        if let Some(watcher) = &self.watcher {
            for repo in watcher.take_degraded() {
                if let Some(state) = self.repos.get_mut(&repo) {
                    state.poll.mode = WatchMode::Unavailable;
                }
                self.watch_error = Some(format!("cannot watch every folder of {}", repo.display()));
            }
        }
        let now = Instant::now();
        let polling = &self.polling;
        for state in self.repos.values_mut() {
            if !state.poll.mode.polled() || !state.is_ready() || state.missing {
                continue;
            }
            let every = poll_interval(polling, state);
            if state.poll.due(now, every) {
                state.poll.last = Some(now);
                state.poll.started = Some(now);
                self.scheduler.request_refresh(&state.key, poll_set());
            }
        }
    }
}

/// The foreground worktree polls every [`POLL_FOREGROUND`], stretched to
/// [`STATUS_FACTOR`] times its last status; the rest every
/// [`POLL_BACKGROUND`].
fn poll_interval(polling: &Polling, state: &RepoState) -> Duration {
    if polling.foreground.as_deref() == Some(state.key.as_path()) {
        polling
            .foreground_every
            .max(state.poll.status_time * STATUS_FACTOR)
            .min(polling.background_every.max(polling.foreground_every))
    } else {
        polling.background_every
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polls_when_due_and_not_while_a_status_runs() {
        let start = Instant::now();
        let mut poll = Poll::default();
        poll.opened(None, true, true);
        assert_eq!(poll.mode, WatchMode::Remote);
        poll.last = Some(start);
        let every = Duration::from_secs(5);
        assert!(!poll.due(start + Duration::from_secs(4), every));
        assert!(poll.due(start + Duration::from_secs(5), every));

        // A poll whose status is still out holds the next, until it is stuck.
        poll.started = Some(start + Duration::from_secs(5));
        assert!(!poll.due(start + Duration::from_secs(30), every));
        assert!(poll.due(start + Duration::from_secs(5) + STUCK, every));

        let mut watched = Poll::default();
        watched.opened(None, false, true);
        assert_eq!(watched.mode, WatchMode::Watched);
        watched.opened(None, false, false);
        assert_eq!(watched.mode, WatchMode::Unavailable);
        watched.opened(Some(WatchMode::Remote), false, true);
        assert_eq!(watched.mode, WatchMode::Remote);
        for mode in [
            WatchMode::Watched,
            WatchMode::Remote,
            WatchMode::Unavailable,
            WatchMode::Ssh,
        ] {
            assert_eq!(WatchMode::from_name(mode.name()), Some(mode));
        }
    }
}
