//! A new worktree's setup in a repository on an SSH host (the stand-in):
//! the files copied there, the command, cancelling and undoing it, and a
//! connection that drops while it runs. What needs a real host (the login's
//! environment, a command that ignores TERM, sshd's own drop) is in
//! `ssh_docker.rs`.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gitbello_core::config::Config;
use gitbello_core::git::{CancelToken, GitError, GitErrorKind};
use gitbello_core::ops::{NewWorktree, WorktreeStart};
use gitbello_core::runtime::Runtime;
use gitbello_core::ssh::{self, Host, Location, OwnSession};
use gitbello_core::worktree_setup::{HostSetup, WorktreeSetup, OUTPUT_LIMIT};
use support::rt::{finish, outcome, poll_until};
use support::{host_url, TempDir, TestRepo};

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("test setup");
    fs::write(path, text).expect("test setup");
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn create(rt: &mut Runtime, key: &Path, branch: &str, path: &Path) {
    let request = NewWorktree {
        branch: branch.into(),
        start: WorktreeStart::NewBranch {
            base: "main".into(),
        },
        path: path.to_path_buf(),
    };
    let job = rt.create_worktree(key, request);
    assert_eq!(finish(rt, key, job), None, "the worktree is made");
}

/// Waits for `file`, which a command writes once it runs, and reads it.
fn wait_for(file: &Path) -> String {
    let started = Instant::now();
    loop {
        match fs::read_to_string(file) {
            Ok(text) if text.ends_with('\n') => return text.trim().to_owned(),
            _ => assert!(started.elapsed() < Duration::from_secs(20), "{file:?}"),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether process `pid` still runs on stand-in `host` (this computer).
fn alive(host: &Host, pid: &str) -> bool {
    let code = format!("kill -0 {pid} 2>/dev/null");
    ssh::run(host, &code, b"", None, &mut |_| {})
        .expect("runs")
        .code
        == 0
}

fn wait_until_gone(host: &Host, pid: &str, what: &str) {
    let started = Instant::now();
    while alive(host, pid) {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Copies keep the local rules, and the command's output and exit code come
/// back as they do locally.
#[test]
fn a_host_setup_copies_and_runs() {
    ssh::enable_stand_in();
    let dir = TempDir::new("host-setup");
    let (from, to) = (dir.path().join("main it's"), dir.path().join("new wörk"));
    write(&from.join(".env"), "SECRET=1\n");
    write(&from.join(".env.local"), "LOCAL=1\n");
    write(&from.join(".vscode/settings.json"), "{}\n");
    write(&from.join(".vscode/.hidden/deep one.json"), "{}\n");
    write(&from.join("cache/a/b.txt"), "b\n");
    write(&to.join(".env.local"), "MINE=1\n");
    write(&to.join(".vscode/settings.json"), "mine\n");
    let many: Vec<PathBuf> = (0..300)
        .map(|i| PathBuf::from(format!("many/$file 'n' {i}.txt")))
        .collect();
    for file in &many {
        write(&from.join(file), "x\n");
    }

    let at = |path: &Path| Location::parse(&host_url("copies.standin", path)).expect("a location");
    let (a, b) = (at(&from), at(&to));
    let cancel = CancelToken::new();
    let mut host = HostSetup::open(&b, &cancel).expect("connects");
    let mut entries: Vec<PathBuf> = [".env", ".env.local", ".vscode/", "cache/"]
        .map(PathBuf::from)
        .to_vec();
    entries.extend(many.iter().cloned());
    let copied = host.copy(&a, &b, &entries, &cancel).expect("copies");
    assert_eq!(copied, 3 + many.len(), "kept files are not counted");
    assert_eq!(read(&to.join(".env")), "SECRET=1\n");
    assert_eq!(read(&to.join(".env.local")), "MINE=1\n", "kept");
    assert_eq!(read(&to.join(".vscode/settings.json")), "mine\n", "kept");
    assert_eq!(read(&to.join(".vscode/.hidden/deep one.json")), "{}\n");
    assert_eq!(read(&to.join("cache/a/b.txt")), "b\n");
    assert!(many.iter().all(|file| to.join(file).is_file()));
    assert_eq!(host.copy(&a, &b, &entries, &cancel), Ok(0), "all there");
    let error = host
        .copy(&a, &b, &["gone".into(), "never".into()], &cancel)
        .expect_err("a missing file");
    assert_eq!(error.command, "worktree setup: copy gone");
    assert_eq!(error.kind, GitErrorKind::Io);
    assert!(error.stderr.contains("gone"), "{error}");
    let left: Vec<_> = fs::read_dir(&to)
        .expect("the worktree")
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".gb-"))
        .collect();
    assert!(left.is_empty(), "no parts left: {left:?}");

    // The command: in the worktree, with CI set, both streams in order.
    let run = |host: &mut HostSetup, command: &str| host.command(&b, command, &cancel);
    let output = run(
        &mut host,
        "echo \"ci $CI ${GB_LIB:-none}\"; echo 'it'\\''s err' >&2; cat .env; cat",
    );
    assert_eq!(output.as_deref(), Ok("ci 1 none\nit's err\nSECRET=1\n"));
    let error = run(&mut host, "echo oops && exit 3").expect_err("fails");
    assert_eq!(error.exit_code, Some(3));
    assert_eq!(error.stderr, "oops\n");
    assert_eq!(error.command, "worktree setup: echo oops && exit 3");
    let long = "i=0; while [ $i -lt 4000 ]; do echo \"line number $i\"; i=$((i+1)); done";
    let output = run(&mut host, long).expect("runs");
    assert!(output.len() <= OUTPUT_LIMIT && output.len() > OUTPUT_LIMIT / 2);
    assert!(output.starts_with("line number ") && output.ends_with("line number 3999\n"));
    // Longer than a heartbeat: its bytes are no part of the answer.
    assert_eq!(
        run(&mut host, "sleep 3; echo late").as_deref(),
        Ok("late\n")
    );
}

/// Setups take none of the sessions the rest of the app uses.
#[test]
fn setups_leave_the_hosts_sessions_free() {
    ssh::enable_stand_in();
    let host = Host::parse("own.standin").expect("a host");
    let cancel = CancelToken::new();
    let own: Vec<OwnSession> = (0..ssh::MAX_SESSIONS + 1)
        .map(|_| OwnSession::open(&host, &cancel).expect("connects"))
        .collect();
    std::thread::scope(|scope| {
        let started = Instant::now();
        let slow: Vec<_> = (0..ssh::MAX_SESSIONS)
            .map(|_| scope.spawn(|| ssh::run(&host, "sleep 1", b"", None, &mut |_| {})))
            .collect();
        for run in slow {
            assert_eq!(run.join().expect("no panic").expect("runs").code, 0);
        }
        assert!(started.elapsed() < Duration::from_secs(20));
    });
    drop(own);
    cancel.cancel();
    assert!(matches!(
        OwnSession::open(&host, &cancel),
        Err(ssh::RemoteError::Cancelled { .. })
    ));
}

/// Through the runtime: a setup, a connection dropped under it, Run again
/// and Undo while it runs.
#[test]
fn a_host_setup_ends_with_its_connection_and_on_undo() {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    repo.commit(".gitignore", ".env*\npid*\n", "ignore");
    fs::write(repo.path().join(".env"), "SECRET=1\n").expect("test setup");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(&host_url("drops.standin", repo.path()));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some() && s.worktrees().is_some())
    });
    let local = repo.sibling("new task");
    let path = host_url("drops.standin", &local);
    create(&mut rt, &key, "task", &path);

    let setup = |rt: &mut Runtime, command: &str| {
        rt.set_worktree_setup(&key, WorktreeSetup::cleaned(&[".env*".into()], command));
        rt.run_worktree_setup(&key, &path)
    };
    let job = setup(&mut rt, "echo done > pid0");
    assert!(rt.repo(&key).expect("open").setup_running(&path));
    assert_eq!(finish(&mut rt, &key, job), None);
    assert_eq!(read(&local.join(".env")), "SECRET=1\n");
    assert_eq!(wait_for(&local.join("pid0")), "done");

    // The host drops: the setup fails as disconnected, and the command,
    // which prints nothing, is stopped on the host.
    let host = Host::parse("drops.standin").expect("a host");
    let job = setup(&mut rt, "echo $$ > pid1; sleep 60; echo late > pid2").expect("a setup");
    let pid = wait_for(&local.join("pid1"));
    ssh::set_stand_in_down(&host, true);
    let events = poll_until(&mut rt, |_, ev| support::rt::result(ev, job).is_some());
    let error: GitError = support::rt::result(&events, job).flatten().expect("fails");
    assert_eq!(error.kind, GitErrorKind::SshConnect, "{error}");
    assert!(error.command.starts_with("worktree setup"), "{error}");
    ssh::set_stand_in_down(&host, false);
    wait_until_gone(&host, &pid, "a dropped setup's command stops");
    assert!(!local.join("pid2").exists(), "it never went on");

    // Run again works at once, and Undo stops it, then deletes everything.
    let job = setup(&mut rt, "echo $$ > pid3; sleep 60").expect("a setup");
    let pid = wait_for(&local.join("pid3"));
    let error = outcome(&mut rt, &key, |rt| rt.undo_new_worktree(&key, &path));
    assert_eq!(error, None, "undone");
    assert!(!local.exists(), "undone");
    assert!(!alive(&host, &pid), "undo waits for the setup to end");
    assert!(!rt.repo(&key).expect("open").setup_running(&path), "{job}");
    assert!(rt.repo(&key).expect("open").branch("task").is_none());
}
