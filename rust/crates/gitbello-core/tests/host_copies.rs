//! Files on an SSH host (the stand-in) open in apps on this computer through
//! copies: what an app saves goes back to the host, never over a change made
//! there, and is not lost to a dropped host or a restart (docs/SSH.md).

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gitbello_core::config::Config;
use gitbello_core::diff::version::VersionSide;
use gitbello_core::host_copies::keeper::Pace;
use gitbello_core::runtime::{
    CopiesDone, CopyAction, CopyState, DiffSlot, Runtime, RuntimeEvent, UNDO_SEND_COPY_JOB_LABEL,
};
use gitbello_core::ssh::{self, Host};
use gitbello_core::undo_order::UndoKind;
use support::rt::poll_until;
use support::{host_url, TestRepo};

const PACE: Pace = Pace {
    look: Duration::from_millis(40),
    still: Duration::from_millis(80),
    still_empty: Duration::from_millis(400),
};

fn open_on(host: &str, repo: &TestRepo, copies: &Path) -> (Runtime, PathBuf) {
    ssh::enable_stand_in();
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    rt.set_versions_dir(repo.sibling("versions"));
    rt.set_host_copies_dir(Some(copies.to_path_buf()), PACE);
    let key = rt.open(&host_url(host, repo.path()));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    });
    (rt, key)
}

/// The file Open answers `job` with.
fn opened(rt: &mut Runtime, job: Option<u64>) -> PathBuf {
    let job = job.expect("the open starts");
    let mut path = None;
    poll_until(rt, |_, events| {
        path = events.iter().find_map(|e| match e {
            RuntimeEvent::VersionReady { job: j, result, .. } if *j == job => {
                Some(result.clone().expect("the file opens"))
            }
            _ => None,
        });
        path.is_some()
    });
    path.unwrap_or_default()
}

fn open_file(rt: &mut Runtime, key: &Path, file: &str) -> PathBuf {
    let job = rt.open_host_file(key, &key.join(file));
    opened(rt, job)
}

/// The only copy with something unsent: its id, state and asked count.
fn only(rt: &Runtime) -> Option<(String, CopyState, u64)> {
    let copies: Vec<_> = rt.host_copies().collect();
    assert!(copies.len() <= 1, "{copies:?}");
    copies
        .first()
        .map(|c| (c.id.clone(), c.state.clone(), c.asked))
}

fn wait_for(rt: &mut Runtime, state: &CopyState) -> (String, u64) {
    poll_until(rt, |rt, _| only(rt).is_some_and(|(_, s, _)| s == *state));
    let (id, _, asked) = only(rt).expect("a copy");
    (id, asked)
}

fn waiting(rt: &mut Runtime) -> String {
    poll_until(rt, |rt, _| {
        only(rt).is_some_and(|(_, s, _)| matches!(s, CopyState::Waiting(_)))
    });
    only(rt).expect("a copy").0
}

fn done(events: &[RuntimeEvent]) -> Option<CopiesDone> {
    events.iter().find_map(|e| match e {
        RuntimeEvent::HostCopiesDone(done) => Some((**done).clone()),
        _ => None,
    })
}

fn wait_done(rt: &mut Runtime) -> CopiesDone {
    let events = poll_until(rt, |_, events| done(events).is_some());
    done(&events).expect("told")
}

/// The host's file holds `text` and nothing is left to send.
fn wait_sent(rt: &mut Runtime, file: &Path, text: &str) {
    poll_until(rt, |rt, _| {
        fs::read_to_string(file).is_ok_and(|t| t == text) && only(rt).is_none()
    });
}

/// Saves go to the host's file while it is the one the copy was made from.
/// One changed or deleted there is only written over or created again when
/// told to, and every answer can be taken back.
#[test]
fn saves_go_back_and_never_over_a_change_on_the_host() {
    let repo = TestRepo::init();
    fs::create_dir(repo.path().join("ä dir")).unwrap();
    repo.write("ä dir/a b.txt", "one\n");
    repo.commit("gone.txt", "old\n", "base");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "-m", "more"]);
    let on_host = repo.path().join("ä dir/a b.txt");
    let copies = repo.sibling("copies");
    let (mut rt, key) = open_on("copies.standin", &repo, &copies);

    // The same copy as long as the host's file is the same.
    let copy = open_file(&mut rt, &key, "ä dir/a b.txt");
    assert!(
        copy.starts_with(&copies) && copy.ends_with("a b.txt"),
        "{copy:?}"
    );
    assert_eq!(fs::read_to_string(&copy).unwrap(), "one\n");
    assert_eq!(open_file(&mut rt, &key, "ä dir/a b.txt"), copy);

    // Saved in place, then as editors do that move a new file over it.
    fs::write(&copy, "two\n").unwrap();
    wait_sent(&mut rt, &on_host, "two\n");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.status())
            .is_some_and(|s| !s.changes.is_empty())
    });
    let beside = copy.with_file_name("a b.txt~");
    fs::write(&beside, "three\n").unwrap();
    fs::rename(&beside, &copy).unwrap();
    wait_sent(&mut rt, &on_host, "three\n");

    // Changed on the host: asked, again with each save, and nothing written.
    fs::write(&on_host, "theirs\n").unwrap();
    fs::write(&copy, "mine\n").unwrap();
    let (id, asked) = wait_for(&mut rt, &CopyState::Changed);
    fs::write(&copy, "mine 2\n").unwrap();
    poll_until(&mut rt, |rt, _| {
        only(rt).is_some_and(|(_, s, a)| s == CopyState::Changed && a > asked)
    });
    assert_eq!(fs::read_to_string(&on_host).unwrap(), "theirs\n");
    // Opening it again gives the copy with the unsent text.
    assert_eq!(open_file(&mut rt, &key, "ä dir/a b.txt"), copy);

    // Discard, taken back, then for good: the next save asks again.
    rt.discard_host_copies(std::slice::from_ref(&id));
    let told = wait_done(&mut rt);
    assert_eq!(told.action, Some(CopyAction::Discard));
    assert_eq!(told.names, ["a b.txt"]);
    assert_eq!(only(&rt), None);
    rt.undo_host_copies(told.undo.expect("an undo"));
    assert!(only(&rt).is_some_and(|(_, s, _)| s == CopyState::Changed));
    rt.discard_host_copies(std::slice::from_ref(&id));
    wait_done(&mut rt);
    fs::write(&copy, "mine 3\n").unwrap();
    wait_for(&mut rt, &CopyState::Changed);
    assert_eq!(fs::read_to_string(&on_host).unwrap(), "theirs\n");

    // Overwrite, taken back with Edit → Undo, and refused once the file
    // changed again.
    rt.force_host_copy(&id, true);
    let told = wait_done(&mut rt);
    assert_eq!(told.action, Some(CopyAction::Overwrite));
    assert_eq!(fs::read_to_string(&on_host).unwrap(), "mine 3\n");
    assert_eq!(
        rt.repo(&key).and_then(|s| s.newest_undo()),
        Some(UndoKind::HostCopy)
    );
    rt.undo_newest_host_copies(&key);
    wait_for(&mut rt, &CopyState::Changed);
    assert_eq!(fs::read_to_string(&on_host).unwrap(), "theirs\n");
    rt.force_host_copy(&id, true);
    let told = wait_done(&mut rt);
    fs::write(&on_host, "theirs 2\n").unwrap();
    rt.undo_host_copies(told.undo.expect("an undo"));
    poll_until(&mut rt, |_, events| {
        events.iter().any(|e| {
            matches!(e, RuntimeEvent::Job { label, state, .. }
                if label == UNDO_SEND_COPY_JOB_LABEL
                    && matches!(state, gitbello_core::runtime::JobState::Finished(Some(_))))
        })
    });
    assert_eq!(fs::read_to_string(&on_host).unwrap(), "theirs 2\n");

    // The host's file is another now and nothing is unsent: a new copy, and
    // the old one still knows what it was made from.
    let newer = open_file(&mut rt, &key, "ä dir/a b.txt");
    assert_ne!(newer, copy);
    assert_eq!(fs::read_to_string(&newer).unwrap(), "theirs 2\n");
    fs::write(&copy, "from the old window\n").unwrap();
    let (old, _) = wait_for(&mut rt, &CopyState::Changed);
    assert_eq!(old, id);
    // Put back to the text last sent: nothing to ask.
    fs::write(&copy, "mine 3\n").unwrap();
    poll_until(&mut rt, |rt, _| only(rt).is_none());

    // Gone with its folder: created again when told to, and deleted by undo.
    fs::remove_dir_all(on_host.parent().unwrap()).unwrap();
    fs::write(&newer, "").unwrap();
    let (id, _) = wait_for(&mut rt, &CopyState::Gone);
    assert!(!on_host.exists());
    rt.force_host_copy(&id, true);
    poll_until(&mut rt, |rt, _| {
        only(rt).is_some_and(|(_, s, _)| s == CopyState::Gone)
    });
    rt.force_host_copy(&id, false);
    let told = wait_done(&mut rt);
    assert_eq!(told.action, Some(CopyAction::Recreate));
    assert_eq!(fs::read_to_string(&on_host).unwrap(), "");
    rt.undo_host_copies(told.undo.expect("an undo"));
    wait_for(&mut rt, &CopyState::Gone);
    assert!(!on_host.exists());
    rt.discard_host_copies(&[id]);

    // Open on a diff: the working file through a copy; one deleted there as
    // the version before, never taken for a copy.
    repo.write("gone.txt", "new\n");
    support::rt::settle(&mut rt, &key);
    let show = |rt: &mut Runtime| {
        rt.select_change(&key, Path::new("gone.txt"), false);
        poll_until(rt, |rt, _| {
            rt.repo(&key)
                .and_then(|s| s.diff_in(DiffSlot::Changes))
                .is_some_and(|d| d.diff().is_some())
        });
        let job = rt.open_version(&key, DiffSlot::Changes, VersionSide::Shown);
        opened(rt, job)
    };
    let shown = show(&mut rt);
    assert!(shown.starts_with(&copies), "{shown:?}");
    assert_eq!(fs::read_to_string(&shown).unwrap(), "new\n");
    fs::remove_file(repo.path().join("gone.txt")).unwrap();
    support::rt::settle(&mut rt, &key);
    let shown = show(&mut rt);
    assert!(!shown.starts_with(&copies), "{shown:?}");
    assert_eq!(fs::read_to_string(&shown).unwrap(), "old\n");
    assert!(fs::metadata(&shown).unwrap().permissions().readonly());
}

/// A save waits for its host, also with the tab closed; one a restart finds
/// unsent waits to be told, and a second gitbello leaves the copies to the
/// first.
#[test]
fn saves_wait_for_their_host_and_survive_a_restart() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "one\n", "base");
    let on_host = repo.path().join("a.txt");
    let host = Host::parse("away.standin").unwrap();
    let copies = repo.sibling("copies");
    let (mut rt, key) = open_on("away.standin", &repo, &copies);
    let copy = open_file(&mut rt, &key, "a.txt");

    ssh::set_stand_in_down(&host, true);
    fs::write(&copy, "two\n").unwrap();
    waiting(&mut rt);
    rt.close(&key);
    ssh::set_stand_in_down(&host, false);
    ssh::retry(&host);
    let told = wait_done(&mut rt);
    assert_eq!((told.action, told.host.as_str()), (None, "away.standin"));
    assert_eq!(told.names, ["a.txt"]);
    wait_sent(&mut rt, &on_host, "two\n");

    // Never sent before the app quits, and saved again while it is closed.
    ssh::set_stand_in_down(&host, true);
    fs::write(&copy, "three\n").unwrap();
    waiting(&mut rt);
    let mut second = Runtime::with_runner(Config::default(), None, repo.app_runner());
    second.set_host_copies_dir(Some(copies.clone()), PACE);
    std::thread::sleep(PACE.look * 6);
    second.poll();
    assert_eq!(second.host_copies().count(), 0);
    rt.shut_down();
    fs::write(&copy, "four\n").unwrap();
    ssh::set_stand_in_down(&host, false);
    ssh::retry(&host);

    // The other process takes over; the host may have moved on meanwhile, so
    // nothing goes out by itself.
    let (id, _) = wait_for(&mut second, &CopyState::Held);
    for _ in 0..10 {
        second.poll();
        std::thread::sleep(PACE.look);
    }
    assert_eq!(fs::read_to_string(&on_host).unwrap(), "two\n");
    second.send_host_copies(&[id]);
    assert_eq!(wait_done(&mut second).names, ["a.txt"]);
    wait_sent(&mut second, &on_host, "four\n");

    // The worktree is gone: the file is not created in a folder of its own.
    let moved = repo.sibling("moved");
    fs::rename(repo.path(), &moved).unwrap();
    fs::write(&copy, "five\n").unwrap();
    let (id, _) = wait_for(&mut second, &CopyState::Gone);
    second.force_host_copy(&id, false);
    wait_for(&mut second, &CopyState::NoWorktree);
    assert!(!repo.path().exists());
    second.shut_down();
    fs::rename(&moved, repo.path()).unwrap();
}
