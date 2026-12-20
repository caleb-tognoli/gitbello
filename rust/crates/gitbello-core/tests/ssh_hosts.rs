//! Repositories on SSH hosts in the library, on Home and in a tab, over the
//! stand-in (docs/SSH.md): summaries in their own lane, opening with the
//! host's paths mapped back to URLs, polling, Open on SSH host…'s check
//! and folder completion, Forward my ssh agent, and a dropped connection.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::config::Config;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::library::FILE_NAME;
use gitbello_core::runtime::{host_state, Runtime, RuntimeEvent, SshOutput, WatchMode};
use gitbello_core::ssh::{self, ConnState, ConnectClass, Host};
use support::rt::{poll_until, result};
use support::TestRepo;

/// A local folder as a stand-in host path (`/c/…` on Windows, for Git Bash).
fn host_path(path: &Path) -> String {
    let text = support::path_arg(path);
    match text.as_bytes() {
        [drive, b':', rest @ ..] if cfg!(windows) => format!(
            "/{}{}",
            char::from(*drive).to_ascii_lowercase(),
            String::from_utf8_lossy(rest)
        ),
        _ => text,
    }
}

fn url(host: &str, path: &Path) -> PathBuf {
    PathBuf::from(format!("ssh://{host}{}", host_path(path)))
}

/// Runs an SSH job of Open on SSH host… to its output.
fn ssh_output(rt: &mut Runtime, job: Option<u64>) -> SshOutput {
    let job = job.expect("the job starts");
    let events = poll_until(rt, |_, ev| result(ev, job).is_some());
    assert_eq!(result(&events, job), Some(None), "{events:#?}");
    rt.take_ssh_output(job).expect("an output")
}

fn check(rt: &mut Runtime, host: &str, path: &str) -> gitbello_core::runtime::SshCheck {
    let job = rt.check_ssh(host, path);
    match ssh_output(rt, job) {
        SshOutput::Check(check) => check,
        other => panic!("not a check: {other:?}"),
    }
}

#[test]
fn ssh_rows_and_open_on_ssh_host() {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    repo.write("sub dir/a.txt", "a\n");
    std::fs::write(
        repo.path().join("logo.png"),
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x02\x08\x06\0\0\0",
    )
    .unwrap();
    repo.git(&["add", "logo.png"]);
    repo.commit("guide.md", "# Guide\n", "first");
    let linked = repo.add_worktree("topic", "linked wt");
    let local = TestRepo::init();
    local.commit("l.txt", "l\n", "local");

    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let file = repo.sibling("dätä").join(FILE_NAME);
    assert!(rt.load_library(Some(file.clone())).is_none());

    // Home: a host that answers, one that refuses, and a local repository,
    // read in their own lanes.
    let on_box = url("box.standin", repo.path());
    let offline = PathBuf::from("ssh://offline.standin/srv/app");
    let changed = PathBuf::from("ssh://changed.standin/srv/app");
    for path in [&on_box, &offline, &changed, local.path()] {
        assert!(rt.library_add(path), "{path:?}");
    }
    let paths: Vec<PathBuf> = rt
        .library()
        .entries()
        .iter()
        .map(|e| e.path.clone())
        .collect();
    assert!(paths.contains(&on_box), "kept as given: {paths:?}");
    rt.load_summaries(&paths);
    poll_until(&mut rt, |rt, _| {
        paths.iter().all(|p| rt.summary(p).is_some())
    });
    let summary = rt.summary(&on_box).unwrap();
    assert_eq!(summary.branch.as_deref(), Some("main"));
    assert!(!summary.missing && summary.error.is_none() && summary.connect_error.is_none());
    let class = |p: &Path| {
        rt.summary(p)
            .unwrap()
            .connect_error
            .clone()
            .map(|e| e.class)
    };
    assert_eq!(class(&offline), Some(ConnectClass::Unreachable));
    assert!(matches!(
        class(&changed),
        Some(ConnectClass::ChangedHostKey { .. })
    ));
    assert!(!rt.summary(&offline).unwrap().missing);
    assert_eq!(
        rt.summary(local.path()).unwrap().branch.as_deref(),
        Some("main")
    );
    // The root commit is recorded as for a local entry.
    assert!(rt.library().get(&on_box).unwrap().root_commit.is_some());

    // Retry reads the host's rows again.
    rt.retry_ssh_host("offline.standin");
    let events = poll_until(&mut rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::SummaryLoaded { repo } if *repo == offline))
    });
    assert!(!events.is_empty());

    // Forward my ssh agent is kept per host, saved, and given to the pool.
    let host = Host::parse("box.standin").unwrap();
    assert!(!rt.forward_agent("box.standin"));
    rt.set_forward_agent("Box.standin", true);
    assert!(rt.forward_agent("box.standin"));
    assert!(ssh::host_config(&host).forward_agent);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("[hosts.\"box.standin\"]"), "{saved}");
    let mut other = Runtime::with_runner(Config::default(), None, repo.app_runner());
    assert!(other.load_library(Some(file.clone())).is_none());
    assert!(other.forward_agent("box.standin"));
    rt.set_forward_agent("box.standin", false);
    assert!(rt.ssh_suggestions().iter().any(|h| h == "box.standin"));

    // Open on SSH host…: a subfolder resolves to its repository, with the
    // branch; a linked worktree to the main one; a folder that is no
    // repository, a missing one and a refusing host say so.
    let sub = check(
        &mut rt,
        "box.standin",
        &host_path(&repo.path().join("sub dir")),
    );
    assert_eq!(sub.root.as_deref(), Some(on_box.as_path()));
    assert_eq!(sub.branch.as_deref(), Some("main"));
    let from_linked = check(&mut rt, "box.standin", &host_path(&linked));
    assert_eq!(from_linked.root.as_deref(), Some(on_box.as_path()));
    let plain = check(&mut rt, "box.standin", &host_path(&repo.non_repo_dir()));
    assert_eq!(plain.root, None);
    assert!(plain.error.is_none() && !plain.not_found);
    let gone = check(&mut rt, "box.standin", &host_path(&repo.sibling("nowhere")));
    assert!(gone.not_found);
    let refused = check(&mut rt, "nokey.standin", "/srv/app");
    assert_eq!(
        refused.connect_error.map(|e| e.class),
        Some(ConnectClass::PasswordOnly)
    );

    // Completion lists the host's folders, repositories marked.
    let parent = repo.path().parent().unwrap();
    let job = rt.ssh_folders("box.standin", &host_path(parent));
    match ssh_output(&mut rt, job) {
        SshOutput::Folders { folders, .. } => {
            let name = repo
                .path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert!(folders.contains(&(name, true)), "{folders:?}");
            assert!(folders.contains(&("dätä".to_owned(), false)), "{folders:?}");
        }
        other => panic!("not folders: {other:?}"),
    }
}

/// A tab on its own stand-in host (`tab.standin`): the dropped connection
/// it fakes must not reach the hosts of the test above, running beside it.
#[test]
fn ssh_tab_polls_and_reconnects() {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    std::fs::write(
        repo.path().join("logo.png"),
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x02\x08\x06\0\0\0",
    )
    .unwrap();
    repo.git(&["add", "logo.png"]);
    repo.commit("guide.md", "# Guide\n", "first");
    let linked = repo.add_worktree("topic", "linked wt");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let on_tab = url("tab.standin", repo.path());
    let host = Host::parse("tab.standin").unwrap();

    // The tab: worktrees as the host's URLs, polled as an SSH host.
    let key = rt.open(&on_tab);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.worktrees().is_some())
    });
    assert_eq!(rt.watch_mode(&key), WatchMode::Ssh);
    let worktrees: Vec<PathBuf> = rt
        .repo(&key)
        .unwrap()
        .worktrees()
        .unwrap()
        .iter()
        .map(|w| w.path.clone())
        .collect();
    assert_eq!(worktrees, [on_tab.clone(), url("tab.standin", &linked)]);

    // An open diff loads again on each refresh (its file stamps would wait
    // on the network): one that found the same keeps its pictures and draws
    // nothing again; an edit on the host shows.
    std::fs::write(
        repo.path().join("guide.md"),
        "# Guide\n\n![Logo](logo.png)\n",
    )
    .unwrap();
    let status = RefreshSet::EMPTY.with(RefreshKind::Status);
    rt.select_change(&key, Path::new("guide.md"), false);
    let loaded = |rt: &Runtime| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| !d.is_loading() && d.markdown_image(0).is_some())
    };
    poll_until(&mut rt, |rt, _| loaded(rt) && rt.pending_jobs() == 0);
    rt.poll();
    rt.refresh(&key, status);
    let drew = |events: &[RuntimeEvent]| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::DiffChanged { .. }))
    };
    let events = poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    assert!(loaded(&rt));
    assert!(!drew(&events), "{events:#?}");
    // An option's load of the same text (here the file in full) shows
    // again; the next refresh is quiet once more.
    rt.select_change(&key, Path::new("guide.md"), true);
    let events = poll_until(&mut rt, |rt, _| loaded(rt) && rt.pending_jobs() == 0);
    assert!(drew(&events), "{events:#?}");
    rt.poll();
    rt.refresh(&key, status);
    let events = poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    assert!(loaded(&rt));
    assert!(!drew(&events), "{events:#?}");
    std::fs::write(
        repo.path().join("guide.md"),
        "# Guide\n\n![Logo](logo.png)\n\nMore.\n",
    )
    .unwrap();
    rt.refresh(&key, status);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .and_then(|d| d.diff())
            .is_some_and(|d| d.additions == 4)
    });
    assert!(loaded(&rt));

    // A dropped connection: the tab keeps its state (not a missing folder)
    // and the host says it is disconnected; back up, it connects again.
    ssh::set_stand_in_down(&host, true);
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    poll_until(&mut rt, |_, _| {
        matches!(host_state(&key), Some((_, ConnState::Disconnected { .. })))
    });
    let state = rt.repo(&key).unwrap();
    assert!(!state.is_missing() && state.status().is_some());
    ssh::set_stand_in_down(&host, false);
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    poll_until(&mut rt, |_, _| {
        matches!(host_state(&key), Some((_, ConnState::Connected)))
    });
}
