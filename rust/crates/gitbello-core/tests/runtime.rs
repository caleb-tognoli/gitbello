//! Runtime: opening, refreshing, watching and graph reloads on real repos.

use crate::support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gitbello_core::config::{Config, OpenTab};
use gitbello_core::git::GitErrorKind;
use gitbello_core::jobs::RefreshKind;
use gitbello_core::runtime::{normalize, Runtime, RuntimeEvent};
use gitbello_core::sidebar::LabelKind;
use support::TestRepo;

const WAIT: Duration = Duration::from_secs(10);

/// Polls until `done` returns true for an event (or the runtime state);
/// returns every event seen.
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

fn updated(events: &[RuntimeEvent], repo: &Path, kind: RefreshKind) -> bool {
    events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::Updated { repo: r, kind: k } if r == repo && *k == kind))
}

fn open_ready(rt: &mut Runtime, path: &Path) -> PathBuf {
    let key = rt.open(path);
    poll_until(rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| {
            s.status().is_some()
                && s.refs().is_some()
                && s.worktrees().is_some()
                && s.stashes().is_some()
                && s.graph().is_some_and(|g| g.progress().is_finished())
        })
    });
    key
}

/// Settles the watcher after a load, so the next change starts fresh.
fn quiet(rt: &mut Runtime) {
    std::thread::sleep(Duration::from_millis(300));
    rt.poll();
}

#[test]
fn a_repository_opens_follows_changes_and_closes() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.git(&["tag", "v1"]);
    repo.write("dirty.txt", "x");
    let config_path = repo.sibling("cönfig").join("config.toml");
    let mut rt = Runtime::new(Config::default(), Some(config_path.clone())).expect("git available");

    // Opening resolves the key and loads everything; opening again gives the same key.
    let key = rt.open(repo.path());
    assert_eq!(key, normalize(repo.path()));
    assert_eq!(rt.open(repo.path()), key);
    assert_eq!(rt.repos().count(), 1);
    // All but the badges: it has no other worktree.
    let events = poll_until(&mut rt, |_, ev| {
        ev.iter().any(|e| matches!(e, RuntimeEvent::Opened { .. }))
            && RefreshKind::ALL
                .iter()
                .all(|k| *k == RefreshKind::WorktreeBadges || updated(ev, &key, *k))
    });
    assert!(events.contains(&RuntimeEvent::CommandsLogged));

    let key = open_ready(&mut rt, repo.path());
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.display_name(), "wörk tree");
    let badge = state.badge();
    assert_eq!((badge.changed, badge.head.as_str()), (1, "main"));
    assert_eq!(state.graph().unwrap().row_count(), 1);
    let head = state.status().unwrap().oid.clone().unwrap();
    let labels: Vec<_> = state
        .labels(&head)
        .iter()
        .map(|l| (l.name.as_str(), l.kind))
        .collect();
    assert_eq!(
        labels,
        [("main", LabelKind::Branch), ("v1", LabelKind::Tag)]
    );
    let entry = &rt.library().entries()[0];
    assert!(entry.last_opened_at.is_some() && entry.path == key);

    // The config saves with its open tabs.
    let tabs = vec![
        OpenTab::Page("home".into()),
        OpenTab::Repo(key.clone()),
        OpenTab::Page("activity".into()),
    ];
    rt.config_mut().open_tabs = tabs.clone();
    rt.save_config().unwrap();
    let (loaded, error) = Runtime::load_config(Some(&config_path));
    assert!(error.is_none());
    assert_eq!(loaded.open_tabs, tabs);

    // A plain folder fails with a classified error.
    let plain = rt.open(&repo.non_repo_dir());
    let events = poll_until(&mut rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::OpenFailed { .. }))
    });
    let error = events.iter().find_map(|e| match e {
        RuntimeEvent::OpenFailed { repo, error } if *repo == plain => Some(error.clone()),
        _ => None,
    });
    assert_eq!(error.map(|e| e.kind), Some(GitErrorKind::NotARepository));
    assert!(rt.repo(&plain).unwrap().open_error().is_some());
    rt.close(&plain);

    // An outside edit arrives through the watcher.
    quiet(&mut rt);
    repo.write("a.txt", "changed outside\n");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.badge().changed == 2)
    });

    // A new commit moves HEAD and the branch: the graph reloads once.
    quiet(&mut rt);
    repo.commit("a.txt", "b\n", "second");
    let mut events = poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.graph())
            .is_some_and(|g| g.progress().is_finished() && g.row_count() == 2)
    });
    std::thread::sleep(Duration::from_millis(400));
    events.extend(rt.poll());
    let resets = events
        .iter()
        .filter(|e| matches!(e, RuntimeEvent::GraphReset { .. }))
        .count();
    assert_eq!(resets, 1, "{events:#?}");

    // A focus refresh with nothing changed lands without an event; with a change it updates.
    rt.on_focus(&key);
    poll_until(&mut rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::Refreshing { repo } if *repo == key))
    });
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.refreshing().is_empty())
    });
    repo.write("a.txt", "changed\n");
    rt.on_focus(&key);
    poll_until(&mut rt, |_, ev| updated(ev, &key, RefreshKind::Status));

    // Closing forgets the repository: later edits send nothing.
    rt.close(&key);
    assert!(rt.repo(&key).is_none());
    repo.write("a.txt", "after close\n");
    std::thread::sleep(Duration::from_millis(600));
    let late: Vec<_> = rt
        .poll()
        .into_iter()
        .filter(|e| !matches!(e, RuntimeEvent::CommandsLogged))
        .collect();
    assert!(late.is_empty(), "{late:#?}");
}
