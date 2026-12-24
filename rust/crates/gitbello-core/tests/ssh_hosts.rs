//! Repositories on SSH hosts in the library, on Home and in a tab, over the
//! stand-in (docs/SSH.md): summaries in their own lane, opening with the
//! host's paths mapped back to URLs, polling, Open on SSH host…'s check
//! and folder completion, Forward my ssh agent, a dropped connection, and
//! opening while the host is away.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::config::Config;
use gitbello_core::git::GitErrorKind;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::library::FILE_NAME;
use gitbello_core::new_repo::CloneOptions;
use gitbello_core::runtime::{
    host_state, JobState, Runtime, RuntimeEvent, SshFolder, SshOutput, WatchMode,
};
use gitbello_core::ssh::folder::FolderState;
use gitbello_core::ssh::{self, ConnState, ConnectClass, Host};
use support::rt::{poll_until, result};
use support::{host_path, host_url as url, TestRepo};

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

    // A host's linked worktrees are read too, in its lane.
    poll_until(&mut rt, |rt, _| {
        let rows = rt.home_worktrees(&on_box);
        !rows.is_empty() && rows.iter().all(|w| w.badge.is_some())
    });
    let rows = rt.home_worktrees(&on_box);
    assert!(
        rows.iter().all(|w| w.path.starts_with("ssh://box.standin")),
        "{rows:?}"
    );
    assert!(rt.home_worktrees(&offline).is_empty());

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

fn look(rt: &mut Runtime, host: &str, path: &str) -> SshFolder {
    let job = rt.check_ssh_folder(host, path);
    match ssh_output(rt, job) {
        SshOutput::Folder(folder) => folder,
        other => panic!("not a folder: {other:?}"),
    }
}

/// Clone onto a host: what is at the folder, the clone with its progress
/// and parent folders, the folder remembered, a taken folder and a refusing
/// host.
#[test]
fn clones_onto_an_ssh_host() {
    ssh::enable_stand_in();
    let source = TestRepo::init();
    source.commit("a.txt", "a\n", "first");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    config.last_clone_folder = Some(PathBuf::from("/here"));
    let mut rt = Runtime::with_runner(config, None, source.app_runner());
    let library = source.sibling("dätä").join(FILE_NAME);
    assert!(rt.load_library(Some(library.clone())).is_none());
    let host = "clones.standin";
    assert_eq!(rt.host_clone_folder(host), "~");

    // The folder field's check: the host's git and what is there, `~` and
    // missing parents included.
    let target = source.sibling("new dir").join("it's cloned");
    let found = look(&mut rt, host, &host_path(&target));
    assert_eq!(found.state, Some(FolderState::Missing));
    assert_eq!(Path::new(&found.location), url(host, &target));
    assert!(found.git_version.is_some() && found.connect_error.is_none());
    let state = |rt: &mut Runtime, path: &Path| look(rt, host, &host_path(path)).state;
    assert_eq!(state(&mut rt, source.path()), Some(FolderState::Taken));
    let file = source.path().join("a.txt");
    assert_eq!(state(&mut rt, &file), Some(FolderState::NotAFolder));
    let under_file = file.join("sub");
    assert_eq!(state(&mut rt, &under_file), Some(FolderState::NotAFolder));
    let empty = source.sibling("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert_eq!(state(&mut rt, &empty), Some(FolderState::Empty));
    let home = look(&mut rt, host, "~");
    assert!(!home.location.contains('~'), "{home:?}");
    let refused = look(&mut rt, "nokey.standin", "/srv/app");
    assert_eq!(refused.state, None);
    let class = refused.connect_error.map(|e| e.class);
    assert_eq!(class, Some(ConnectClass::PasswordOnly));

    let from = support::path_arg(source.path());
    let clone = |rt: &mut Runtime, path: &Path| {
        let job = rt.clone_repository(&from, path, CloneOptions::default());
        let events = poll_until(rt, |_, ev| result(ev, job).is_some());
        let error = result(&events, job).flatten();
        let progress = events.iter().any(|e| {
            matches!(e, RuntimeEvent::Job { job: j, state: JobState::Progress(_), .. } if *j == job)
        });
        (error.map(|e| e.kind), progress)
    };
    let on_host = url(host, &target);
    assert_eq!(clone(&mut rt, &on_host), (None, true));
    assert_eq!(
        std::fs::read_to_string(target.join("a.txt"))
            .unwrap()
            .trim(),
        "a"
    );
    assert!(rt.library().get(&on_host).is_some());

    // Remembered for that host alone, across restarts.
    let parent = host_path(target.parent().unwrap());
    assert_eq!(rt.host_clone_folder(host), parent);
    assert_eq!(rt.host_clone_folder("nokey.standin"), "~");
    assert_eq!(
        rt.config().last_clone_folder.as_deref(),
        Some(Path::new("/here"))
    );
    let mut other = Runtime::with_runner(Config::default(), None, source.app_runner());
    assert!(other.load_library(Some(library)).is_none());
    assert_eq!(other.host_clone_folder(host), parent);

    // Nothing is cloned over files, or where the host refuses.
    let taken = clone(&mut rt, &on_host);
    assert_eq!(taken, (Some(GitErrorKind::AlreadyExists), false));
    let refused = clone(&mut rt, Path::new("ssh://offline.standin/srv/new"));
    assert_eq!(refused, (Some(GitErrorKind::SshConnect), false));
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

/// Tabs restored while their host is away (`reopen.standin`): each says why
/// once, keeps trying at the pool's backoff without holding up a local one,
/// and opens once the host answers.
#[test]
fn opens_once_an_unreachable_host_answers() {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let linked = repo.add_worktree("topic", "linked");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let host = Host::parse("reopen.standin").unwrap();
    ssh::set_stand_in_down(&host, true);

    let keys = [
        rt.open(&url("reopen.standin", repo.path())),
        rt.open(&url("reopen.standin", &linked)),
    ];
    let local = rt.open(repo.path());
    let failures = |events: &[RuntimeEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, RuntimeEvent::OpenFailed { .. }))
            .count()
    };
    let failed = |rt: &Runtime, key: &Path| {
        rt.repo(key)
            .and_then(|s| s.open_error())
            .is_some_and(|e| e.kind == GitErrorKind::SshConnect)
    };
    let events = poll_until(&mut rt, |rt, _| {
        keys.iter().all(|key| failed(rt, key)) && rt.repo(&local).is_some_and(|s| s.is_ready())
    });
    assert_eq!(failures(&events), 2, "{events:#?}");
    assert_eq!(rt.watch_mode(&keys[0]), WatchMode::Ssh);

    // Retry while it is still away: tried again, nothing new to say.
    ssh::retry(&host);
    let events = poll_until(&mut rt, |rt, _| {
        matches!(
            host_state(&keys[0]),
            Some((_, ConnState::Disconnected { retry_in, .. })) if !retry_in.is_zero()
        ) && rt.pending_jobs() == 0
    });
    assert_eq!(failures(&events), 0, "{events:#?}");
    assert!(keys.iter().all(|key| failed(&rt, key)));

    // It answers: both open by themselves.
    ssh::set_stand_in_down(&host, false);
    ssh::retry(&host);
    poll_until(&mut rt, |rt, _| {
        keys.iter()
            .all(|key| rt.repo(key).is_some_and(|s| s.status().is_some()))
    });
    assert!(keys
        .iter()
        .all(|key| rt.repo(key).unwrap().open_error().is_none()));
}
