//! Refreshing by polling (ARCHITECTURE §3.6): a worktree on a network or
//! remote file system or an SSH host, or one whose folders could not be
//! watched, gets no reliable file events, so its status, refs and operation
//! are refreshed on a timer: often for the worktree on screen in a focused
//! window, rarely for the rest. One on an SSH host is polled more often, also
//! while another window has the focus: a poll that finds nothing new costs
//! little there (`host_stamps`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{RepoState, Runtime};
use crate::jobs::{RefreshKind, RefreshSet};

/// How often polled worktrees refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollIntervals {
    /// The worktree on screen while the window has focus.
    pub focused: Duration,
    /// The same on an SSH host.
    pub ssh_focused: Duration,
    /// The one on screen on an SSH host while another window has the focus.
    pub ssh_unfocused: Duration,
    /// Every other one, and all of them while the window is minimized.
    pub background: Duration,
    /// How long after one read for edits a worktree that is not open waits
    /// for the next (`siblings`).
    pub badge_cooldown: Duration,
}

impl Default for PollIntervals {
    fn default() -> Self {
        Self {
            focused: Duration::from_secs(5),
            ssh_focused: Duration::from_secs(2),
            ssh_unfocused: Duration::from_secs(10),
            background: Duration::from_secs(60),
            badge_cooldown: Duration::from_secs(30),
        }
    }
}

impl PollIntervals {
    /// The interval of a worktree on screen in a window in state `focus`,
    /// stretched to [`STATUS_FACTOR`] times its last status.
    fn every(&self, mode: WatchMode, focus: WindowFocus, status_time: Duration) -> Duration {
        let every = match (focus, mode) {
            (WindowFocus::Focused, WatchMode::Ssh) => self.ssh_focused,
            (WindowFocus::Focused, _) => self.focused,
            (WindowFocus::Unfocused, WatchMode::Ssh) => self.ssh_unfocused,
            _ => return self.background,
        };
        every
            .max(status_time * STATUS_FACTOR)
            .min(self.background.max(every))
    }
}

/// Whether the app's window is in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowFocus {
    Focused,
    /// Another window has the focus; this one may still be in view.
    Unfocused,
    #[default]
    Minimized,
}

/// A slow status stretches the on-screen intervals to this many times it,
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
#[derive(Debug, Default)]
pub(super) struct Polling {
    /// The worktree on screen, if any.
    pub shown: Option<PathBuf>,
    pub focus: WindowFocus,
    /// Every repository opened takes this mode (tests and visual scripts).
    pub forced: Option<WatchMode>,
    pub intervals: PollIntervals,
}

/// What a poll refreshes: what the user sees change from outside. The
/// worktrees that are not open have their own polls (`siblings`).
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

    /// The worktree on screen (`None`: none is) and whether the window is in
    /// use. Polled worktrees refresh often only while they are this one.
    pub fn set_foreground(&mut self, key: Option<&Path>, focus: WindowFocus) {
        self.polling.shown = key.map(Path::to_path_buf);
        self.polling.focus = focus;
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

    /// How often polled worktrees refresh (tests).
    pub fn set_poll_intervals(&mut self, intervals: PollIntervals) {
        self.polling.intervals = intervals;
    }

    /// Asks for the refreshes of the polled worktrees that are due.
    pub(super) fn run_polls(&mut self) {
        let degraded = self
            .watcher
            .as_ref()
            .map(|watcher| watcher.take_degraded())
            .unwrap_or_default();
        for repo in degraded {
            // One that is not open is polled quietly.
            if self.poll_badge(&repo) {
                continue;
            }
            if let Some(state) = self.repos.get_mut(&repo) {
                state.poll.mode = WatchMode::Unavailable;
            }
            self.watch_error = Some(format!("cannot watch every folder of {}", repo.display()));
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

/// How often `state`'s worktree polls (see [`PollIntervals`]).
fn poll_interval(polling: &Polling, state: &RepoState) -> Duration {
    let shown = polling.shown.as_deref() == Some(state.key.as_path());
    let focus = if shown {
        polling.focus
    } else {
        WindowFocus::Minimized
    };
    polling
        .intervals
        .every(state.poll.mode, focus, state.poll.status_time)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_hosts_poll_more_often_and_slow_ones_less() {
        use WindowFocus::{Focused, Minimized, Unfocused};
        let intervals = PollIntervals::default();
        let every = |mode, focus, status_ms| {
            intervals
                .every(mode, focus, Duration::from_millis(status_ms))
                .as_secs()
        };
        assert_eq!(every(WatchMode::Ssh, Focused, 259), 2);
        assert_eq!(every(WatchMode::Ssh, Unfocused, 259), 10);
        assert_eq!(every(WatchMode::Ssh, Minimized, 259), 60);
        assert_eq!(every(WatchMode::Remote, Focused, 259), 5);
        assert_eq!(every(WatchMode::Remote, Unfocused, 259), 60);
        // Four times the last status, but never past the background's.
        assert_eq!(every(WatchMode::Ssh, Focused, 1000), 4);
        assert_eq!(every(WatchMode::Ssh, Unfocused, 4000), 16);
        assert_eq!(every(WatchMode::Ssh, Focused, 30_000), 60);
    }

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
