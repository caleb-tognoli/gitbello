//! Refreshing by polling: worktrees whose folders give no file events.

use crate::support;

use std::path::Path;
use std::time::{Duration, Instant};

use gitbello_core::config::Config;
use gitbello_core::jobs::RefreshKind;
use gitbello_core::runtime::{PollIntervals, Runtime, RuntimeEvent, WatchMode, WindowFocus};
use support::TestRepo;

const WAIT: Duration = Duration::from_secs(10);

fn poll_until(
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

/// Polls the runtime for `time`; the events seen.
fn poll_for(rt: &mut Runtime, time: Duration) -> Vec<RuntimeEvent> {
    let end = Instant::now() + time;
    let mut seen = Vec::new();
    while Instant::now() < end {
        seen.extend(rt.poll());
        std::thread::sleep(Duration::from_millis(10));
    }
    seen
}

fn changed(rt: &Runtime, key: &Path) -> usize {
    rt.repo(key).map_or(0, |s| s.badge().changed)
}

/// A worktree that is not watched sees an edit only by polling: not while
/// it is in the background (its next poll an hour away), soon once it is on
/// screen; a poll that finds nothing new sends no event. On Windows, the
/// same repository opened through a share (`\\localhost\C$\…`) is remote,
/// and its key has no `\\?\` prefix.
#[test]
fn an_unwatched_worktree_refreshes_by_polling() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let config = repo.sibling("cönfig").join("config.toml");
    let mut rt = Runtime::new(Config::default(), Some(config)).expect("git available");
    rt.force_watch_mode(Some(WatchMode::Unavailable));
    rt.set_poll_intervals(PollIntervals {
        focused: Duration::from_millis(200),
        background: Duration::from_secs(3600),
        ..PollIntervals::default()
    });
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    });
    assert_eq!(rt.watch_mode(&key), WatchMode::Unavailable);

    repo.write("b.txt", "b\n");
    poll_for(&mut rt, Duration::from_millis(800));
    assert_eq!(changed(&rt, &key), 0, "polled in the background");

    rt.set_foreground(Some(&key), WindowFocus::Focused);
    poll_until(&mut rt, |rt, _| changed(rt, &key) == 1);
    let events = poll_for(&mut rt, Duration::from_millis(700));
    assert!(
        !events.iter().any(|e| matches!(
            e,
            RuntimeEvent::Updated {
                kind: RefreshKind::Status,
                ..
            }
        )),
        "{events:?}"
    );
    rt.close(&key);

    #[cfg(windows)]
    {
        let local = gitbello_core::runtime::normalize(repo.path());
        let text = local.to_string_lossy().into_owned();
        let share = format!(r"\\localhost\{}$\{}", &text[..1], &text[3..]);
        // Not every machine shares its drives.
        if Path::new(&share).exists() {
            rt.force_watch_mode(None);
            let key = rt.open(Path::new(&share));
            assert!(
                key.to_string_lossy().starts_with(r"\\localhost\"),
                "{key:?}"
            );
            poll_until(&mut rt, |rt, _| {
                rt.repo(&key).is_some_and(|s| s.status().is_some())
            });
            assert_eq!(rt.watch_mode(&key), WatchMode::Remote);
        }
    }
}
