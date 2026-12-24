//! Repositories on SSH hosts, over the stand-in (a local sh speaking the
//! same protocol): git through `GitRunner`, connect failures and trust,
//! and the file-access layer.

use crate::support;

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gitbello_core::files::{self, FileKind};
use gitbello_core::git::{CancelToken, GitErrorKind, GitVersion};
use gitbello_core::ssh::{self, ConnState, ConnectClass, Host, RemoteError};
use support::{TempDir, TestRepo};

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

fn standin_url(host: &str, path: &Path) -> PathBuf {
    PathBuf::from(format!("ssh://{host}{}", host_path(path)))
}

/// `code`'s stdout on a stand-in host.
fn sh(host: &str, code: &str) -> String {
    let host = Host::parse(host).expect("a host name");
    let out = ssh::run(&host, code, b"", None, &mut |_| {}).expect("the code runs");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A token cancelled once `file` is there (or after 20 s).
fn cancel_once_there(file: &Path) -> (CancelToken, JoinHandle<()>) {
    let token = CancelToken::new();
    let (canceller, watched) = (token.clone(), file.to_owned());
    let started = Instant::now();
    let thread = std::thread::spawn(move || {
        while !watched.exists() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        canceller.cancel();
    });
    (token, thread)
}

/// The tests run side by side over one pool of sessions per host: one that
/// changes a host's settings closes the sessions another counts on there.
/// So each host that answers is named by one test only.
#[test]
fn each_answering_stand_in_host_belongs_to_one_test() {
    const REFUSING: &[&str] = &["offline", "changed", "nokey", "oldgit"];
    let mut owners: HashMap<String, String> = HashMap::new();
    for source in [
        include_str!("ssh.rs"),
        include_str!("ssh_editing.rs"),
        include_str!("ssh_files.rs"),
        include_str!("ssh_hosts.rs"),
        include_str!("ssh_setup.rs"),
        include_str!("files_view.rs"),
        include_str!("library.rs"),
    ] {
        let code: String = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(|line| [line, "\n"])
            .collect();
        for test in code.split("#[test]\nfn ").skip(1) {
            let name = test.split('(').next().unwrap_or_default();
            for (at, _) in test.match_indices(".standin") {
                let host = test[..at]
                    .rsplit(|c: char| !c.is_ascii_alphanumeric())
                    .next()
                    .unwrap_or_default()
                    .to_lowercase();
                if host.is_empty() || REFUSING.contains(&host.as_str()) {
                    continue;
                }
                let owner = owners.entry(host.clone()).or_insert_with(|| name.into());
                assert_eq!(owner, name, "both use {host}.standin");
            }
        }
    }
    assert!(owners.len() > 5, "{owners:?}");
}

#[test]
fn git_runs_on_a_stand_in_host() {
    ssh::enable_stand_in();
    // The source: a repository with enough history for fetch to report
    // progress, and an empty one to work in on the "host".
    let source = TestRepo::init();
    let commits: Vec<_> = (0..20)
        .map(|i| (format!("f{i}.txt"), "x".repeat(1000 + i), format!("c{i}")))
        .collect();
    source.commit_many(&commits);
    let work = source.sibling("höst wörk");
    source.git(&[
        "init",
        "--quiet",
        "--initial-branch=main",
        &support::path_arg(&work),
    ]);
    let repo = standin_url("git.standin", &work);
    let runner = source.app_runner();

    // Fetch, with progress lines as they come.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let url = format!(
        "file:///{}",
        support::path_arg(source.path()).trim_start_matches('/')
    );
    runner
        .write(&repo)
        .args(["fetch", "--progress", "--no-tags", &url, "main"])
        .on_progress(move |p| sink.lock().unwrap().push(p))
        .run()
        .unwrap();
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|p| p.phase.contains("objects") && p.percent == Some(100)),
        "{:#?}",
        seen.lock().unwrap()
    );
    runner
        .write(&repo)
        .args(["reset", "--quiet", "--hard", "FETCH_HEAD"])
        .run()
        .unwrap();

    // Status, through the same flags and environment as a local call.
    std::fs::write(work.join("new.txt"), "new\n").unwrap();
    let status = runner
        .read(&repo)
        .args(["status", "--porcelain=v2", "-z", "--branch"])
        .run()
        .unwrap()
        .stdout_text();
    assert!(
        status.contains("# branch.head main") && status.contains("? new.txt"),
        "{status}"
    );

    // A commit whose message goes through stdin: CRLF and non-ASCII intact.
    runner.write(&repo).args(["add", "new.txt"]).run().unwrap();
    let message = "sëcond\r\n\r\nbody line\r\n";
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

    // Binary both ways: every byte value, more than 64 KiB, in and out.
    let blob: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let oid = runner
        .write(&repo)
        .args(["hash-object", "-w", "--stdin"])
        .stdin(blob.clone())
        .run()
        .unwrap()
        .stdout_text();
    let back = runner
        .read(&repo)
        .args(["cat-file", "blob", oid.trim()])
        .run()
        .unwrap();
    assert!(back.stdout == blob, "binary round trip changed the bytes");

    // The log, streamed.
    let mut stream = runner
        .read(&repo)
        .args(["log", "--format=%s"])
        .stream()
        .unwrap();
    let mut log = String::new();
    stream.read_to_string(&mut log).unwrap();
    stream.finish().unwrap();
    assert_eq!(log.lines().count(), 21);
    assert!(log.starts_with("sëcond\nc19\n"), "{log}");
    // A stream dropped half read cancels on the host; the next call works.
    let mut half = runner
        .read(&repo)
        .args(["log", "--format=%H"])
        .stream()
        .unwrap();
    let mut first = [0u8; 8];
    half.read_exact(&mut first).unwrap();
    drop(half);

    // A failing command keeps git's classification.
    let err = runner
        .read(&repo)
        .args(["rev-parse", "--verify", "nope^{commit}"])
        .run()
        .unwrap_err();
    assert_eq!(err.exit_code, Some(128));

    // Cancel: the alias (a child of git) writes its pid, then sleeps. Wait
    // for the pid, cancel, and the whole process group is gone at once.
    // Git Bash's `kill` can take longer on a busy machine than the 10 s a
    // cancel waits (3 to 55 s measured; it is slow on programs that are not
    // MSYS ones, such as git.exe): the session is then rightly dropped, so
    // Windows allows for that wait here and checks reuse below.
    let pid_file = source.sibling("alias.pid");
    let started = Instant::now();
    let (token, cancel) = cancel_once_there(&pid_file);
    let alias = format!(
        "alias.slow=!echo $$ > '{}'; exec sleep 30",
        host_path(&pid_file)
    );
    let err = runner
        .read(&repo)
        .args(["-c", &alias, "slow"])
        .cancel_token(&token)
        .run()
        .unwrap_err();
    cancel.join().unwrap();
    assert_eq!(err.kind, GitErrorKind::Cancelled);
    let limit = Duration::from_secs(if cfg!(windows) { 25 } else { 10 });
    assert!(started.elapsed() < limit, "{:?}", started.elapsed());
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    // Git for Windows starts the alias's shell outside the request's
    // process group, so only a Unix host is checked here (the Docker test
    // checks a Linux host from Windows).
    if cfg!(unix) {
        assert_eq!(
            sh(
                "git.standin",
                &format!(
                    "kill -0 {} 2>/dev/null && echo alive || echo gone",
                    pid.trim()
                )
            ),
            "gone"
        );
    }

    // A cancelled request's session is used again, not replaced: here one
    // that Git Bash's `kill` stops at once too.
    let session_before = sh("git.standin", "echo $PPID");
    let ready = source.sibling("sleep.pid");
    let (token, cancel) = cancel_once_there(&ready);
    let code = format!(
        "echo $$ > {}; exec sleep 30",
        ssh::quote(&host_path(&ready))
    );
    let host = Host::parse("git.standin").unwrap();
    let err = ssh::run(&host, &code, b"", Some(&token), &mut |_| {}).unwrap_err();
    cancel.join().unwrap();
    assert!(matches!(err, RemoteError::Cancelled { .. }), "{err:?}");
    assert_eq!(sh("git.standin", "echo $PPID"), session_before);

    // Every call is in the command log, under the repository's URL.
    assert!(runner
        .log()
        .records_since(0)
        .iter()
        .any(|r| r.repo == repo && r.command.starts_with("commit")));
}

#[test]
fn stand_in_hosts_fail_like_ssh_and_take_a_trusted_key() {
    ssh::enable_stand_in();
    let quick = Duration::from_secs(4);
    let class = |name: &str| {
        ssh::connect(&Host::parse(name).unwrap(), quick)
            .map(|_| ())
            .unwrap_err()
            .class
    };

    let offline = Host::parse("offline.standin").unwrap();
    assert_eq!(class("offline.standin"), ConnectClass::Unreachable);
    match ssh::state(&offline) {
        ConnState::Disconnected { retry_in, .. } => assert!(retry_in > Duration::ZERO),
        other => panic!("{other:?}"),
    }
    // Inside the backoff the last error comes back without a new try.
    let started = Instant::now();
    assert_eq!(class("offline.standin"), ConnectClass::Unreachable);
    assert!(started.elapsed() < Duration::from_millis(50));
    ssh::retry(&offline);
    assert!(
        matches!(ssh::state(&offline), ConnState::Disconnected { retry_in, .. } if retry_in == Duration::ZERO)
    );

    assert_eq!(class("me@nokey.standin"), ConnectClass::PasswordOnly);
    assert!(
        matches!(class("changed.standin"), ConnectClass::ChangedHostKey { fingerprint } if fingerprint.starts_with("SHA256:"))
    );
    assert_eq!(
        class("oldgit.standin"),
        ConnectClass::GitTooOld {
            version: GitVersion::new(2, 39, 5)
        }
    );

    // An unknown key: its fingerprint, a refused wrong one, then trust.
    let newkey = Host::parse("newkey.standin").unwrap();
    let shown = ssh::stand_in_fingerprint();
    assert_eq!(
        class("newkey.standin"),
        ConnectClass::UnknownHostKey {
            key_type: "ED25519".to_owned(),
            fingerprint: shown.clone()
        }
    );
    assert!(ssh::trust(&newkey, "SHA256:not-the-key").is_err());
    let file = ssh::trust(&newkey, &shown).unwrap();
    let info = ssh::connect(&newkey, quick).unwrap();
    assert!(info.git_version >= gitbello_core::git::MIN_GIT_VERSION);
    assert_eq!(ssh::state(&newkey), ConnState::Connected);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());

    // Through GitRunner a connect failure is its own kind.
    let err = support::runner()
        .read(Path::new("ssh://offline.standin/srv/repo"))
        .args(["status"])
        .run()
        .unwrap_err();
    assert_eq!(err.kind, GitErrorKind::SshConnect);
}

#[test]
fn files_work_the_same_on_disk_and_on_a_host() {
    ssh::enable_stand_in();
    let dir = TempDir::new("files");
    let bytes: Vec<u8> = (0..70_000u32)
        .map(|i| (i % 256) as u8)
        .chain(*b"\r\nend")
        .collect();
    for (label, base) in [
        ("local", dir.path().join("local")),
        (
            "host",
            standin_url("files.standin", &dir.path().join("host")),
        ),
    ] {
        let path = |rel: &str| base.join(rel);
        files::create_dir_all(path("a b/c")).unwrap();
        files::create_dir_all(path("a b/c")).unwrap();
        files::write(path("a b/c/f ü.bin"), &bytes).unwrap();
        assert_eq!(
            files::read(path("a b/c/f ü.bin")).unwrap(),
            bytes,
            "{label}"
        );
        assert_eq!(
            files::read_limited(path("a b/c/f ü.bin"), 10).unwrap(),
            (bytes[..10].to_vec(), true),
            "{label}"
        );
        files::write(path("a b/small.txt"), "it's\n").unwrap();
        assert_eq!(
            files::read_to_string(path("a b/small.txt")).unwrap(),
            "it's\n"
        );
        assert_eq!(
            files::read_limited(path("a b/small.txt"), 10).unwrap(),
            (b"it's\n".to_vec(), false)
        );

        let meta = files::metadata(path("a b/c/f ü.bin")).unwrap();
        assert_eq!(
            (meta.kind, meta.len, meta.symlink),
            (FileKind::File, bytes.len() as u64, false),
            "{label}"
        );
        assert!(meta.modified.is_some());
        assert!(files::metadata(path("a b")).unwrap().is_folder());

        let mut names: Vec<(String, FileKind)> = files::read_dir(path("a b"))
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.kind))
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                ("c".to_owned(), FileKind::Dir),
                ("small.txt".to_owned(), FileKind::File)
            ],
            "{label}"
        );

        files::rename(path("a b/small.txt"), path("a b/c/moved.txt")).unwrap();
        assert!(!files::exists(path("a b/small.txt")) && files::exists(path("a b/c/moved.txt")));
        files::remove_file(path("a b/c/moved.txt")).unwrap();

        // Errors keep std's kinds.
        let missing = path("a b/missing.txt");
        assert_eq!(
            files::read(&missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound,
            "{label}"
        );
        assert_eq!(
            files::metadata(&missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            files::remove_file(&missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            files::read_dir(missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        if label == "host" {
            assert_eq!(
                files::read(path("a b")).unwrap_err().kind(),
                std::io::ErrorKind::IsADirectory
            );
            assert_eq!(
                files::read_dir(path("a b/c/f ü.bin")).unwrap_err().kind(),
                std::io::ErrorKind::NotADirectory
            );
        }

        let canonical = files::canonicalize(path("a b/c/../c")).unwrap();
        assert!(files::is_remote(&canonical) == (label == "host"));
        assert!(
            support::path_arg(&canonical).ends_with("a b/c"),
            "{label}: {canonical:?}"
        );

        files::remove_dir_all(path("a b")).unwrap();
        assert!(!files::exists(path("a b")), "{label}");
    }
    // `~` resolves to the login's home on the host.
    let home = files::canonicalize(Path::new("ssh://files.standin/~")).unwrap();
    assert!(
        home.to_string_lossy().starts_with("ssh://files.standin/"),
        "{home:?}"
    );
}

#[test]
fn files_append_lock_and_batch_on_disk_and_on_a_host() {
    ssh::enable_stand_in();
    let dir = TempDir::new("files-batch");
    let bytes: Vec<u8> = (0..1_000u32).map(|i| (i % 256) as u8).collect();
    for (label, base) in [
        ("local", dir.path().join("local")),
        (
            "host",
            standin_url("batch.standin", &dir.path().join("host")),
        ),
    ] {
        let path = |rel: &str| base.join(rel);
        files::create_dir_all(path("a b/c")).unwrap();
        files::write(path("a b/c/f ü.bin"), &bytes).unwrap();

        // Appends, lock files, execute bits and batched reads.
        files::append(path("a b/log"), "one\n").unwrap();
        files::append(path("a b/log"), "two\n").unwrap();
        assert_eq!(
            files::read(path("a b/log")).unwrap(),
            b"one\ntwo\n",
            "{label}"
        );
        files::copy(path("a b/log"), path("a b/copy")).unwrap();
        assert_eq!(
            files::read(path("a b/copy")).unwrap(),
            b"one\ntwo\n",
            "{label}"
        );
        files::remove_file(path("a b/copy")).unwrap();
        files::create_new(path("a b/lock"), "me").unwrap();
        assert_eq!(
            files::create_new(path("a b/lock"), "you")
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AlreadyExists,
            "{label}"
        );
        assert_eq!(files::read(path("a b/lock")).unwrap(), b"me");
        // Git Bash (the Windows stand-in) can't set execute bits.
        if cfg!(unix) {
            files::set_executable(path("a b/lock"), true).unwrap();
            assert!(
                files::metadata(path("a b/lock")).unwrap().executable,
                "{label}"
            );
            // A rewrite keeps the mode.
            files::write(path("a b/lock"), "again").unwrap();
            assert!(
                files::metadata(path("a b/lock")).unwrap().executable,
                "{label}"
            );
            files::set_executable(path("a b/lock"), false).unwrap();
            assert!(!files::metadata(path("a b/lock")).unwrap().executable);
        }
        let many = [
            path("a b/log"),
            path("a b/missing"),
            path("a b/c"),
            path("a b/c/f ü.bin"),
        ];
        let read = files::read_many(&many, 8).unwrap();
        assert_eq!(
            read[0].as_ref().unwrap(),
            &(b"one\ntwo\n".to_vec(), false),
            "{label}"
        );
        assert_eq!(
            read[1].as_ref().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert!(read[2].is_err(), "{label}: a folder");
        assert_eq!(read[3].as_ref().unwrap(), &(bytes[..8].to_vec(), true));
        let metas = files::metadata_many(&many).unwrap();
        assert_eq!(metas[0].as_ref().unwrap().len, 8, "{label}");
        assert_eq!(
            metas[1].as_ref().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert!(metas[2].as_ref().unwrap().is_folder());
        assert!(files::try_exists(path("a b/log")).unwrap());
        assert!(!files::try_exists(path("a b/missing")).unwrap(), "{label}");
        let slashed = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
        assert_eq!(
            slashed(files::host_path(path("a b/log"))),
            if label == "host" {
                format!("{}/a b/log", host_path(&dir.path().join("host")))
            } else {
                slashed(path("a b/log"))
            },
        );

        // Many files at once: a missing folder fails alone, and a file too
        // large to share a request follows in the next.
        files::write(path("a b/log"), "old").unwrap();
        let large = vec![b'z'; 5 << 20];
        let batch = [
            (path("a b/log"), b"new\r\n".to_vec()),
            (path("a b/empty ü"), Vec::new()),
            (path("nowhere/f"), b"lost".to_vec()),
            (path("a b/bytes"), bytes.clone()),
            (path("a b/large"), large),
            (path("a b/last"), b"it's".to_vec()),
        ];
        let written = files::write_many(&batch);
        assert_eq!(written.len(), batch.len());
        for ((file, contents), result) in batch.iter().zip(written) {
            if file.ends_with("nowhere/f") {
                assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
                continue;
            }
            result.unwrap();
            assert!(files::read(file).unwrap() == *contents, "{label}: {file:?}");
        }
        // Git Bash (the Windows stand-in) makes no real links.
        // A file that can't be moved over (here one open in another program)
        // is written in place.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let name = path("a b/held");
            files::write(&name, "old and longer\n").unwrap();
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0x3) // reads and writes, no delete
                .open(dir.path().join(label).join("a b/held"))
                .unwrap();
            files::write(&name, "new\n").unwrap();
            drop(held);
            assert_eq!(files::read(&name).unwrap(), b"new\n", "{label}");
        }
        #[cfg(unix)]
        {
            // A link stays one: the file it leads to is written.
            let at = |rel: &str| {
                let folder = if label == "host" { "host" } else { "local" };
                dir.path().join(folder).join(rel)
            };
            std::os::unix::fs::symlink("c/target", at("a b/hop")).unwrap();
            std::os::unix::fs::symlink(at("a b/hop"), at("a b/link")).unwrap();
            for text in ["made through the link", "again"] {
                files::write(path("a b/link"), text).unwrap();
                assert_eq!(std::fs::read_to_string(at("a b/c/target")).unwrap(), text);
            }
            assert!(at("a b/link").is_symlink() && at("a b/hop").is_symlink());
        }
    }
    // A host that can't be reached is an error, never "not there".
    let lost = ["a", "b"].map(|f| (PathBuf::from("ssh://offline.standin/srv").join(f), vec![]));
    let kinds: Vec<_> = files::write_many(&lost)
        .into_iter()
        .map(|r| r.unwrap_err().kind())
        .collect();
    assert_eq!(kinds, [std::io::ErrorKind::NotConnected; 2]);
    let offline = PathBuf::from("ssh://offline.standin/srv/repo/file");
    assert!(files::try_exists(&offline).is_err());
    assert!(files::read(&offline).is_err());
    assert!(files::read_many(std::slice::from_ref(&offline), 10).is_err());
    assert!(files::metadata_many(std::slice::from_ref(&offline)).is_err());
    assert_ne!(
        files::absent_as_none(files::metadata(&offline))
            .map(|m| m.is_some())
            .ok(),
        Some(false)
    );
}
