//! The opt-in real-ssh test: a throwaway sshd in Docker started by
//! `tools/ssh_test_host.sh up`, which writes a scratch dir (client key,
//! ssh_config, known_hosts files) and an `env.sh` setting
//! `GITBELLO_SSH_DOCKER` to it. Without that variable the test does nothing.
//!
//! It covers what the stand-in cannot: ssh's own messages for an unknown
//! and a changed host key, trusting a key (plain and hashed), bytes through
//! the real ssh (Windows' OpenSSH included: NUL, CRLF, more than 64 KiB),
//! a cancelled request's process group on a Linux host, a clone and a scan
//! there, a worktree's setup (the login's environment, commands that ignore
//! TERM, a connection dropped under one), and agent forwarding.

use crate::support;

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::config::Config;
use gitbello_core::files;
use gitbello_core::git::{CancelToken, GitErrorKind, MIN_GIT_VERSION};
use gitbello_core::new_repo::CloneOptions;
use gitbello_core::ops::{NewWorktree, WorktreeStart};
use gitbello_core::runtime::Runtime;
use gitbello_core::scan;
use gitbello_core::ssh::{self, ConnectClass, Host, HostConfig, Location, Settings};
use gitbello_core::worktree_setup::{stop_lost, HostSetup, WorktreeSetup};
use support::rt::{finish, outcome, poll_until};

const ENV: &str = "GITBELLO_SSH_DOCKER";

fn settings(dir: &Path, ssh: Option<PathBuf>, env: Vec<(OsString, OsString)>) -> Settings {
    Settings {
        ssh,
        args: vec!["-F".into(), dir.join("ssh_config").into()],
        env,
    }
}

fn port() -> String {
    std::env::var("GB_SSH_PORT").unwrap_or_else(|_| "2221".to_owned())
}

fn container() -> String {
    std::env::var("GB_SSH_CONTAINER").unwrap_or_else(|_| "gb-ssh-b1-sshd".to_owned())
}

/// Stdout of `code` on the host.
fn sh(host: &Host, code: &str) -> String {
    let out = ssh::run(host, code, b"", None, &mut |_| {}).expect("the code runs");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Git for Windows' own `usr/bin` (its ssh, ssh-agent and ssh-add), or
/// nothing elsewhere (the system's are used).
fn git_usr_bin() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let git = support::runner().executable().to_path_buf();
    git.ancestors()
        .skip(1)
        .take(3)
        .map(|dir| dir.join("usr").join("bin"))
        .find(|dir| dir.join("ssh.exe").is_file())
}

fn tool(name: &str) -> PathBuf {
    match git_usr_bin() {
        Some(dir) => dir.join(format!("{name}.exe")),
        None => PathBuf::from(name),
    }
}

#[test]
fn a_real_ssh_host_in_docker() {
    let Some(dir) = std::env::var_os(ENV).map(PathBuf::from) else {
        eprintln!("ssh_docker: {ENV} is not set; skipped (see tools/ssh_test_host.sh)");
        return;
    };
    // Every run starts with nothing trusted.
    for file in ["known_hosts", "known_hosts_hashed"] {
        std::fs::write(dir.join(file), "").expect("empty known_hosts");
    }
    let quick = ssh::CONNECT_TIMEOUT;
    ssh::configure(settings(&dir, None, Vec::new()));
    let host = Host::parse("gbdocker").expect("host");

    // An unknown key: classified, with the fingerprint ssh saw.
    let started = Instant::now();
    let err = ssh::connect(&host, quick).unwrap_err();
    let ConnectClass::UnknownHostKey {
        key_type,
        fingerprint,
    } = err.class.clone()
    else {
        panic!("{err:?}");
    };
    assert_eq!(key_type, "ED25519");
    assert!(fingerprint.starts_with("SHA256:"), "{err:?}");
    eprintln!("unknown key reported in {:?}", started.elapsed());

    // Trust writes exactly that key to the configured known_hosts.
    assert!(ssh::trust(&host, "SHA256:AAAA").is_err());
    let file = ssh::trust(&host, &fingerprint).unwrap();
    let known = std::fs::read_to_string(&file).unwrap();
    assert!(
        known.starts_with(&format!("[127.0.0.1]:{} ssh-ed25519 ", port())),
        "{known}"
    );
    assert_eq!(known.lines().count(), 1);

    let started = Instant::now();
    let info = ssh::connect(&host, quick).unwrap();
    eprintln!(
        "connect: {:?} ({} {} on {})",
        started.elapsed(),
        info.git,
        info.git_version,
        info.system
    );
    assert!(info.git_version >= MIN_GIT_VERSION);
    assert_eq!(info.system, "Linux");
    let trips: Vec<Duration> = (0..5)
        .map(|_| {
            let t = Instant::now();
            sh(&host, ":");
            t.elapsed()
        })
        .collect();
    eprintln!("round trips: {trips:?}");

    // Hashed known_hosts: the entry is hashed, and ssh-keygen finds it.
    let hashed = Host::parse("gbdocker-hashed").expect("host");
    let err = ssh::connect(&hashed, quick).unwrap_err();
    let ConnectClass::UnknownHostKey {
        fingerprint: shown, ..
    } = err.class
    else {
        panic!("{err:?}");
    };
    let hashed_file = ssh::trust(&hashed, &shown).unwrap();
    let text = std::fs::read_to_string(&hashed_file).unwrap();
    assert!(text.starts_with("|1|"), "{text}");
    let found = Command::new(tool("ssh-keygen"))
        .arg("-F")
        .arg(format!("[127.0.0.1]:{}", port()))
        .arg("-f")
        .arg(&hashed_file)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&found.stdout).contains("ssh-ed25519"),
        "{found:?}"
    );
    ssh::connect(&hashed, quick).unwrap();

    // A git round trip through GitRunner, bytes intact both ways.
    let repo = PathBuf::from("ssh://gbdocker/home/git/wörk tree");
    sh(&host, "rm -rf ~/'wörk tree' ~/clones");
    files::create_dir_all(&repo).unwrap();
    let runner = support::runner()
        .with_env("GIT_AUTHOR_NAME", "Ada Lövelace")
        .with_env("GIT_AUTHOR_EMAIL", "ada@example.com")
        .with_env("GIT_COMMITTER_NAME", "Ada Lövelace")
        .with_env("GIT_COMMITTER_EMAIL", "ada@example.com");
    runner
        .write(&repo)
        .args(["init", "--quiet", "--initial-branch=main"])
        .run()
        .unwrap();
    let bytes: Vec<u8> = (0..300_000u32)
        .map(|i| (i % 251) as u8)
        .chain(*b"\r\n\0\r\n")
        .collect();
    files::write(repo.join("data.bin"), &bytes).unwrap();
    assert_eq!(files::read(repo.join("data.bin")).unwrap(), bytes);
    let cancel = CancelToken::new();
    let hash = files::sha256(repo.join("data.bin"), &cancel).unwrap();
    assert_eq!(hash, files::sha256_of(&bytes));
    let mut streamed = Vec::new();
    files::read_to(repo.join("data.bin"), &mut streamed, &cancel).unwrap();
    assert_eq!(streamed, bytes);
    // Execute bits on a Linux host (the Windows stand-in can't set them):
    // set, kept by an atomic rewrite, cleared.
    let script = repo.join("hook.sh");
    files::write(&script, "#!/bin/sh\n").unwrap();
    files::set_executable(&script, true).unwrap();
    assert!(files::metadata(&script).unwrap().executable);
    files::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    assert!(files::metadata(&script).unwrap().executable);
    files::set_executable(&script, false).unwrap();
    assert!(!files::metadata(&script).unwrap().executable);
    files::remove_file(&script).unwrap();
    // A link stays one, its target written (made when missing). A file in a
    // folder that can't be written, or another user's, is written in place.
    let inode = |path: &str| sh(&host, &format!("stat -c %i '/home/git/{path}'"));
    sh(
        &host,
        "cd /home/git && rm -rf links && mkdir -p links/shut && cd links && \
         ln -s shut/target hop && ln -s /home/git/links/hop link && echo old > shut/fixed && \
         echo old > swapped",
    );
    let links = PathBuf::from("ssh://gbdocker/home/git/links");
    files::write(links.join("link"), "new\n").unwrap();
    files::write(links.join("link"), "newer\n").unwrap();
    assert_eq!(
        sh(
            &host,
            "cd /home/git/links && readlink link && readlink hop && cat shut/target"
        ),
        "/home/git/links/hop\nshut/target\nnewer"
    );
    let swapped = inode("links/swapped");
    files::write(links.join("swapped"), "new\n").unwrap();
    assert_ne!(
        inode("links/swapped"),
        swapped,
        "written beside, then moved"
    );
    let fixed = inode("links/shut/fixed");
    sh(&host, "chmod a-w /home/git/links/shut");
    files::write(links.join("shut/fixed"), "new\n").unwrap();
    assert_eq!(
        files::write(links.join("shut/more"), "")
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
    sh(&host, "chmod u+w /home/git/links/shut");
    assert_eq!(inode("links/shut/fixed"), fixed);
    assert_eq!(files::read(links.join("shut/fixed")).unwrap(), b"new\n");
    let made = Command::new("docker")
        .args(["exec", &container(), "sh", "-c"])
        .arg("echo old > /home/git/links/theirs && chmod 666 /home/git/links/theirs")
        .status()
        .unwrap();
    assert!(made.success());
    let many: Vec<(PathBuf, Vec<u8>)> = (0..200)
        .map(|i| (links.join(format!("many {i}")), vec![b'a'; i * 7]))
        .chain([(links.join("theirs"), b"ours\n".to_vec())])
        .collect();
    let started = Instant::now();
    for result in files::write_many(&many) {
        result.unwrap();
    }
    eprintln!("201 files written in {:?}", started.elapsed());
    assert_eq!(
        sh(
            &host,
            "cd /home/git/links && stat -c '%U %a' theirs && cat theirs"
        ),
        "root 666\nours"
    );
    let paths: Vec<PathBuf> = many.iter().map(|(path, _)| path.clone()).collect();
    for (read, (path, bytes)) in files::read_many(&paths, 1 << 20).unwrap().iter().zip(&many) {
        assert_eq!(&read.as_ref().unwrap().0, bytes, "{path:?}");
    }
    runner.write(&repo).args(["add", "data.bin"]).run().unwrap();
    let message = "fïrst\r\n\r\nwith CRLF\r\n";
    runner
        .write(&repo)
        .args(["commit", "--quiet", "--cleanup=verbatim", "-F", "-"])
        .stdin(message)
        .run()
        .unwrap();
    let raw = runner
        .read(&repo)
        .args(["cat-file", "commit", "HEAD"])
        .run()
        .unwrap();
    assert!(
        raw.stdout.ends_with(message.as_bytes()),
        "{}",
        raw.stdout_text()
    );
    let blob = runner
        .read(&repo)
        .args(["cat-file", "blob", "HEAD:data.bin"])
        .run()
        .unwrap();
    assert!(blob.stdout == bytes, "blob changed on the way");
    let oid = runner
        .write(&repo)
        .args(["hash-object", "-w", "--stdin"])
        .stdin(bytes.clone())
        .run()
        .unwrap()
        .stdout_text();
    assert_eq!(
        oid.trim(),
        runner
            .read(&repo)
            .args(["rev-parse", "HEAD:data.bin"])
            .run()
            .unwrap()
            .stdout_text()
            .trim()
    );
    let mut log = String::new();
    let mut stream = runner
        .read(&repo)
        .args(["log", "--format=%s"])
        .stream()
        .unwrap();
    stream.read_to_string(&mut log).unwrap();
    stream.finish().unwrap();
    assert_eq!(log, "fïrst\n");
    let started = Instant::now();
    let status = runner
        .read(&repo)
        .args(["status", "--porcelain=v2", "--branch"])
        .run()
        .unwrap();
    eprintln!("status: {:?}", started.elapsed());
    assert!(status.stdout_text().contains("# branch.head main"));

    // Cancel stops git and its children (the alias's shell) on the host.
    let token = CancelToken::new();
    let canceller = token.clone();
    let watch = host.clone();
    let waiter = std::thread::spawn(move || {
        let started = Instant::now();
        while sh(&watch, "cat /tmp/alias.pid 2>/dev/null").is_empty()
            && started.elapsed() < Duration::from_secs(20)
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        canceller.cancel();
    });
    let started = Instant::now();
    let err = runner
        .read(&repo)
        .args([
            "-c",
            "alias.slow=!echo $$ > /tmp/alias.pid; exec sleep 30",
            "slow",
        ])
        .cancel_token(&token)
        .run()
        .unwrap_err();
    waiter.join().unwrap();
    assert_eq!(err.kind, GitErrorKind::Cancelled);
    eprintln!("cancel: {:?}", started.elapsed());
    let pid = sh(&host, "cat /tmp/alias.pid");
    assert_eq!(
        sh(
            &host,
            &format!("kill -0 {pid} 2>/dev/null && echo alive || echo gone")
        ),
        "gone"
    );

    clones_and_scans(&host, &repo);
    worktree_setups(&host);

    // Agent forwarding: off by default; on, the host sees the agent's key.
    assert_eq!(sh(&host, "echo ${SSH_AUTH_SOCK:-none}"), "none");
    let agent = Command::new(tool("ssh-agent")).arg("-s").output().unwrap();
    let agent_text = String::from_utf8_lossy(&agent.stdout).into_owned();
    let var = |name: &str| -> String {
        let at = agent_text.find(&format!("{name}=")).expect("agent output") + name.len() + 1;
        agent_text[at..].split(';').next().unwrap_or("").to_owned()
    };
    let (sock, pid) = (var("SSH_AUTH_SOCK"), var("SSH_AGENT_PID"));
    let add = Command::new(tool("ssh-add"))
        .env("SSH_AUTH_SOCK", &sock)
        .arg(dir.join("id_ed25519"))
        .output()
        .unwrap();
    assert!(add.status.success(), "{add:?}");
    let agent_env = vec![(OsString::from("SSH_AUTH_SOCK"), OsString::from(&sock))];
    ssh::configure(settings(
        &dir,
        git_usr_bin().map(|d| d.join("ssh.exe")),
        agent_env,
    ));
    ssh::configure_host(
        &host,
        HostConfig {
            forward_agent: true,
        },
    );
    let listed = sh(&host, "ssh-add -l 2>&1");
    let _ = Command::new(tool("ssh-agent"))
        .arg("-k")
        .env("SSH_AGENT_PID", &pid)
        .env("SSH_AUTH_SOCK", &sock)
        .output();
    assert!(listed.contains("gitbello-test"), "{listed}");
    ssh::configure_host(&host, HostConfig::default());
    ssh::configure(settings(&dir, None, Vec::new()));

    // A changed host key is refused, and nothing is written.
    let rekey = Command::new("docker")
        .args(["exec", &container(), "sh", "-c"])
        .arg(r#"rm -f /etc/ssh/ssh_host_ed25519_key* && ssh-keygen -q -t ed25519 -N "" -f /etc/ssh/ssh_host_ed25519_key && kill -HUP 1"#)
        .output()
        .unwrap();
    assert!(rekey.status.success(), "{rekey:?}");
    std::thread::sleep(Duration::from_secs(1));
    ssh::configure(settings(&dir, None, Vec::new()));
    let err = ssh::connect(&host, quick).unwrap_err();
    assert!(
        matches!(err.class, ConnectClass::ChangedHostKey { .. }),
        "{err:?}"
    );
    assert!(
        err.message
            .contains("REMOTE HOST IDENTIFICATION HAS CHANGED"),
        "{err:?}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), known);
}

/// Clone and scan on the real host: into `~` with missing parents, over a
/// taken folder, a clone cancelled while it waits for the remote (git removes
/// its folder), and a scan that folds a linked worktree.
fn clones_and_scans(host: &Host, source: &Path) {
    let backend = CliBackend::new(support::runner());
    let clone = |url: &str, path: &Path, cancel: &CancelToken| {
        let options = CloneOptions::default();
        GitBackend::clone(&backend, url, path, &options, Box::new(|_| {}), cancel)
    };
    let from = files::host_path(source).to_string_lossy().into_owned();
    let target = Path::new("ssh://gbdocker/~/clones/deep/it's here");
    clone(&from, target, &CancelToken::new()).expect("ssh host");
    assert!(files::exists(target.join("data.bin")));
    let taken = clone(&from, target, &CancelToken::new()).expect_err("ssh host");
    assert_eq!(taken.kind, GitErrorKind::AlreadyExists);

    let slow = Path::new("ssh://gbdocker/~/clones/slow");
    sh(host, "git config --global protocol.ext.allow always");
    let token = CancelToken::new();
    let canceller = token.clone();
    let waiter = std::thread::spawn(move || {
        let started = Instant::now();
        while !files::exists(slow.join(".git")) && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let seen = files::exists(slow);
        canceller.cancel();
        seen
    });
    let stopped = clone("ext::sleep 30", slow, &token).expect_err("ssh host");
    assert!(
        waiter.join().expect("ssh host"),
        "the clone made its folder"
    );
    assert_eq!(stopped.kind, GitErrorKind::Cancelled);
    let left = || files::exists(slow);
    let started = Instant::now();
    while left() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!left(), "a cancelled clone leaves nothing");

    let linked = "git -C \"$HOME/clones/deep/it's here\" worktree add -q ../linked -b linked";
    sh(host, linked);
    let started = Instant::now();
    let root = Path::new("ssh://gbdocker/~/clones");
    let hits = scan::scan(root, 3, &CancelToken::new(), |_, _| {}).expect("ssh host");
    eprintln!("scan: {:?}", started.elapsed());
    let url = |path: &str| PathBuf::from(format!("ssh://gbdocker/home/git/clones/deep/{path}"));
    assert_eq!(hits.len(), 1, "{hits:#?}");
    assert_eq!(hits[0].path, url("it's here"));
    assert_eq!(hits[0].worktrees, [url("linked")]);
}

/// Whether a `sleep <seconds>` runs on the host.
fn sleeping(host: &Host, seconds: u32) -> bool {
    let code = format!("ps -o args | grep -c '^sleep {seconds}$'");
    sh(host, &code) != "0"
}

fn wait_for(what: &str, limit: Duration, mut done: impl FnMut() -> bool) -> Duration {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
    started.elapsed()
}

/// A worktree's setup on a real host: files copied with their modes, the
/// environment of the login's interactive shell, a cancel that a command
/// ignoring TERM can't outlive, and a quiet command that ends with its
/// connection, or by the next setup when sshd hasn't noticed.
fn worktree_setups(host: &Host) {
    sh(
        host,
        "cd ~ && rm -rf setup slow-login tools && mkdir -p setup/main/dir setup/new tools && \
         printf '#!/bin/sh\necho tool ran\n' > tools/hosttool && chmod 755 tools/hosttool && \
         cd setup/main && echo S=1 > .env && chmod 600 .env && \
         printf 'x' > dir/run.sh && chmod 750 dir/run.sh && ln -s ../.env dir/link",
    );
    let at = |path: &str| {
        Location::parse(Path::new(&format!("ssh://gbdocker/home/git/setup/{path}")))
            .expect("a location")
    };
    let (main, new) = (at("main"), at("new"));
    let never = CancelToken::new();
    let mut setup = HostSetup::open(&new, &never).expect("connects");
    let entries = [PathBuf::from(".env"), PathBuf::from("dir/")];
    assert_eq!(setup.copy(&main, &new, &entries, &never), Ok(3));
    assert_eq!(
        sh(
            host,
            "cd ~/setup/new && stat -c '%a %F' .env dir/run.sh dir/link && cat dir/link"
        ),
        "600 regular file\n750 regular file\n600 regular file\nS=1",
        "modes stay, links are followed"
    );

    // A tool only the interactive login shell has on PATH, and no greeting.
    let started = Instant::now();
    let ran = setup.command(&new, "hosttool; pwd", &never);
    eprintln!("setup command: {:?}", started.elapsed());
    assert_eq!(ran.as_deref(), Ok("tool ran\n/home/git/setup/new\n"));
    sh(host, "touch ~/slow-login");
    let started = Instant::now();
    let ran = setup.command(&new, "echo ran anyway", &never);
    eprintln!("with a login shell that hangs: {:?}", started.elapsed());
    assert_eq!(ran.as_deref(), Ok("ran anyway\n"));
    assert!(started.elapsed() < Duration::from_secs(15));
    sh(host, "rm ~/slow-login; pkill -x sleep; true");

    // A command that ignores TERM.
    let token = CancelToken::new();
    let (canceller, watched) = (token.clone(), host.clone());
    let waiter = std::thread::spawn(move || {
        wait_for("it starts", Duration::from_secs(20), || {
            sleeping(&watched, 71)
        });
        canceller.cancel();
        Instant::now()
    });
    let stubborn = "trap '' TERM; sleep 71; sleep 72";
    let error = setup
        .command(&new, stubborn, &token)
        .expect_err("cancelled");
    let took = waiter.join().expect("no panic").elapsed();
    eprintln!("cancel of a command ignoring TERM: {took:?}");
    assert_eq!(error.kind, GitErrorKind::Cancelled);
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(!sleeping(host, 71) && !sleeping(host, 72));

    // The connection dies (its sshd process is killed) under a quiet command.
    let dropped = |seconds: u32, freeze: bool| {
        let mut setup = HostSetup::open(&new, &never).expect("connects");
        let watched = host.clone();
        let waiter = std::thread::spawn(move || {
            wait_for("it starts", Duration::from_secs(20), || {
                sleeping(&watched, seconds)
            });
            // The sshd process above the command, from its parents.
            let find = format!(
                "p=$(ps -o pid,args | awk '$2 == \"sleep\" && $3 == {seconds} {{ print $1 }}'); \
                 while [ \"$p\" -gt 1 ]; do \
                   case $(cat /proc/$p/comm) in sshd*) echo $p; break ;; esac; \
                   p=$(awk '/^PPid/ {{ print $2 }}' /proc/$p/status); done"
            );
            let sshd = sh(&watched, &find);
            let signal = if freeze { "STOP" } else { "KILL" };
            let done = Command::new("docker")
                .args(["exec", &container(), "kill", &format!("-{signal}"), &sshd])
                .status()
                .expect("docker");
            assert!(done.success(), "{sshd}");
            Instant::now()
        });
        let error = setup
            .command(
                &new,
                &format!("sleep {seconds}; echo late > ../late"),
                &never,
            )
            .expect_err("the connection drops");
        let at = waiter.join().expect("no panic");
        assert_eq!(error.kind, GitErrorKind::SshConnect, "{error}");
        (setup.take_lost(), at)
    };
    let (lost, at) = dropped(73, false);
    ssh::retry(host);
    wait_for("the command ends", Duration::from_secs(10), || {
        !sleeping(host, 73)
    });
    eprintln!("a dropped connection's command ended in {:?}", at.elapsed());
    let lost = lost.expect("what was running");
    stop_lost(&lost).expect("nothing left to stop");

    // sshd frozen: a network that is gone without a word. ssh gives up after
    // 45 s, the command runs on, and the next setup or undo stops it.
    let (lost, at) = dropped(1074, true);
    eprintln!("a silent connection was given up on in {:?}", at.elapsed());
    ssh::retry(host);
    assert!(sleeping(host, 1074), "sshd has not noticed");
    stop_lost(&lost.expect("what was running")).expect("stopped");
    assert!(!sleeping(host, 1074));
    assert_eq!(sh(host, "ls ~/setup/late 2>/dev/null"), "");

    // Through the app's runtime: a worktree made there, its setup, and Undo.
    sh(
        host,
        "cd ~ && rm -rf app app-task && git init -q -b main app && cd app && \
         echo .env > .gitignore && git add . && \
         git -c user.name=Ada -c user.email=ada@example.com commit -qm one && echo S=1 > .env",
    );
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::new(config, None).expect("a runtime");
    let key = rt.open(Path::new("ssh://gbdocker/home/git/app"));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some() && s.worktrees().is_some())
    });
    let path = PathBuf::from("ssh://gbdocker/home/git/app-task");
    let request = NewWorktree {
        branch: "task".into(),
        start: WorktreeStart::NewBranch {
            base: "main".into(),
        },
        path: path.clone(),
    };
    let error = outcome(&mut rt, &key, |rt| rt.create_worktree(&key, request));
    assert_eq!(error, None, "the worktree is made");
    rt.set_worktree_setup(
        &key,
        WorktreeSetup::cleaned(&[".env".into()], "hosttool > ran"),
    );
    let job = rt.run_worktree_setup(&key, &path);
    assert_eq!(finish(&mut rt, &key, job), None);
    assert_eq!(
        sh(host, "cat ~/app-task/.env ~/app-task/ran"),
        "S=1\ntool ran"
    );
    let error = outcome(&mut rt, &key, |rt| rt.undo_new_worktree(&key, &path));
    assert_eq!(error, None, "undone");
    assert_eq!(
        sh(host, "ls -d ~/app-task 2>/dev/null; git -C ~/app branch"),
        "* main"
    );
}
