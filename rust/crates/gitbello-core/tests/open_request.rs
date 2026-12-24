//! The `gitbello` command and the one running app (docs/COMMAND.md): what
//! arguments resolve to in a real repository, and launches handing their
//! request over, with this process standing in for the app.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gitbello_core::compare::CompareMode;
use gitbello_core::git::GitRunner;
use gitbello_core::open_request::{self, parse_command, resolve, CommandError, OpenRequest};
use gitbello_core::single_instance::{launch, send, Instance, Launch, Place, Sent};

use crate::support::{TempDir, TestRepo};

const SOON: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(20);

fn asked(args: &[&str], cwd: &Path) -> Result<OpenRequest, CommandError> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match parse_command(&args)? {
        open_request::Command::Open(asked) => resolve(&asked, cwd, &GitRunner::discover()),
        other => panic!("{args:?}: {other:?}"),
    }
}

#[test]
fn arguments_resolve_in_a_repository() {
    let repo = TestRepo::init();
    let root = repo.path().to_path_buf();
    let top = root.to_string_lossy().into_owned();
    let sub = root.join("src").join("dëep one");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("Main.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("README.md"), "hi\n").unwrap();
    let outside = TempDir::new("outside");

    // The repository, from anywhere in it, and nothing to open outside one.
    let whole = OpenRequest::Repo { repo: top.clone() };
    assert_eq!(asked(&[], &root).unwrap(), whole);
    assert_eq!(asked(&[], &sub).unwrap(), whole);
    assert_eq!(asked(&["."], &sub).unwrap(), whole);
    assert_eq!(asked(&["src"], &root).unwrap(), whole);
    assert_eq!(asked(&[&top], outside.path()).unwrap(), whole);
    assert_eq!(asked(&[], outside.path()).unwrap(), OpenRequest::Focus);
    assert!(matches!(
        asked(&["."], outside.path()),
        Err(CommandError::NotARepository(_))
    ));

    // Files, relative to the repository whatever folder they are named from.
    let file = "src/dëep one/Main.rs".to_owned();
    let opened = |line| OpenRequest::File {
        repo: top.clone(),
        file: file.clone(),
        line,
    };
    assert_eq!(asked(&["Main.rs"], &sub).unwrap(), opened(0));
    assert_eq!(asked(&[&file], &root).unwrap(), opened(0));
    assert_eq!(asked(&["./Main.rs:12"], &sub).unwrap(), opened(12));
    assert_eq!(asked(&["Main.rs:12:7"], &sub).unwrap(), opened(12));
    assert_eq!(
        asked(&["../../README.md"], &sub).unwrap(),
        OpenRequest::File {
            repo: top.clone(),
            file: "README.md".into(),
            line: 0
        }
    );
    // Windows and macOS find a file typed in another case; git wouldn't.
    if sub.join("MAIN.RS").exists() {
        assert_eq!(asked(&["MAIN.RS:3"], &sub).unwrap(), opened(3));
    }
    assert!(matches!(
        asked(&["gone.rs"], &sub),
        Err(CommandError::NotFound(name)) if name == "gone.rs"
    ));

    assert_eq!(
        asked(&["--blame", "Main.rs:2"], &sub).unwrap(),
        OpenRequest::Blame {
            repo: top.clone(),
            file: file.clone(),
            line: 2
        }
    );
    // A deleted file still has a history, its folder gone too.
    for (typed, file) in [
        ("Main.rs", file.as_str()),
        ("old/gone.rs", "src/dëep one/old/gone.rs"),
    ] {
        assert_eq!(
            asked(&["--history", typed], &sub).unwrap(),
            OpenRequest::History {
                repo: top.clone(),
                file: file.into()
            }
        );
    }
    assert!(matches!(
        asked(&["--history", "src"], &root),
        Err(CommandError::NotAFile(_))
    ));

    let compared = |right: Option<&str>, mode| OpenRequest::Compare {
        repo: top.clone(),
        left: "main".into(),
        right: right.map(str::to_owned),
        mode,
    };
    assert_eq!(
        asked(&["--compare", "main...topic"], &sub).unwrap(),
        compared(Some("topic"), Some(CompareMode::SinceFork))
    );
    assert_eq!(
        asked(&["--compare", "main", &top], outside.path()).unwrap(),
        compared(None, None)
    );

    // An SSH folder is left to the app; a bare repository too.
    assert_eq!(
        asked(&["ssh://box/srv/app"], outside.path()).unwrap(),
        OpenRequest::Repo {
            repo: "ssh://box/srv/app".into()
        }
    );
}

/// A request sent over the wire by hand, and whether it was answered: the
/// app hangs up on a wrong one, maybe before all of it is sent.
fn raw(addr: &str, fields: &[&str]) -> bool {
    let addr: SocketAddr = addr.parse().expect("an address");
    let mut stream = TcpStream::connect(addr).expect("the app listens");
    stream.set_read_timeout(Some(LONG)).expect("a timeout");
    let mut sent = Vec::new();
    for field in fields {
        let len = u32::try_from(field.len()).expect("a short field");
        sent.extend(len.to_le_bytes());
        sent.extend(field.as_bytes());
    }
    let mut answer = [0u8; 1];
    stream.write_all(&sent).is_ok()
        && stream.shutdown(Shutdown::Write).is_ok()
        && stream.read_exact(&mut answer).is_ok()
}

#[test]
fn one_app_runs_and_takes_the_requests() {
    let dir = TempDir::new("instance");
    let config = dir.path().join("config.toml");
    let place = Place::beside(&config);
    let info = dir.path().join("config.toml.instance");
    let request = OpenRequest::Repo {
        repo: "/some/repo".into(),
    };

    assert_eq!(send(&place, &request, SOON), Sent::NotRunning);
    let app = Instance::claim(&place).unwrap().expect("the first app");
    assert!(Instance::claim(&place).unwrap().is_none(), "only one");
    assert!(app.take().is_empty());
    assert_eq!(send(&place, &request, LONG), Sent::Taken);
    assert_eq!(send(&place, &OpenRequest::Focus, LONG), Sent::Taken);
    assert_eq!(app.take(), [request.clone(), OpenRequest::Focus]);
    assert!(app.take().is_empty(), "taken once");

    // Only with the token from the file, and only what this build knows.
    let text = fs::read_to_string(&info).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let (addr, token) = (lines[0], lines[2]);
    assert_eq!(token.len(), 32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&info).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let version = "gitbello-open 1";
    let wrong = "0".repeat(32);
    assert!(raw(addr, &[version, token, "1", "focus"]));
    assert!(!raw(addr, &[version, &wrong, "1", "focus"]));
    assert!(!raw(addr, &["gitbello-open 0", token, "1", "focus"]));
    assert!(!raw(addr, &[version, token, "2", "dance", "/x"]));
    assert!(!raw(addr, &[version, token, "9999999", "focus"]));
    assert!(!raw(addr, &[version]));
    assert_eq!(app.take(), [OpenRequest::Focus]);

    // A quitting app takes nothing; the launch waits until it has saved, not
    // for its process to end.
    app.close();
    assert_eq!(send(&place, &request, SOON), Sent::NoAnswer);
    let quitting = thread::spawn(move || {
        thread::sleep(SOON);
        app.release();
        app
    });
    let started = Instant::now();
    let Launch::Run(Some(app)) = launch(&place, &request, LONG) else {
        panic!("the next launch runs");
    };
    assert!(started.elapsed() < LONG);
    let ending = quitting.join().unwrap();
    drop(ending);
    assert!(info.exists(), "the ending app leaves the new one's file");
    assert_eq!(send(&place, &request, LONG), Sent::Taken);

    // One that crashed leaves its file, whose port another program has now.
    drop(app);
    let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    fs::write(
        &info,
        format!("{}\n1\n{token}\n", other.local_addr().unwrap()),
    )
    .unwrap();
    assert_eq!(send(&place, &request, LONG), Sent::NotRunning);
}

#[test]
fn launches_at_once_end_in_one_app() {
    let dir = TempDir::new("race");
    let place = Place::beside(&dir.path().join("config.toml"));
    let handed = AtomicUsize::new(0);
    let running = thread::scope(|scope| {
        let launches: Vec<_> = (0..8)
            .map(|n| {
                let (place, handed) = (&place, &handed);
                scope.spawn(move || {
                    let repo = format!("/repo/{n}");
                    match launch(place, &OpenRequest::Repo { repo }, LONG) {
                        Launch::Run(app) => Some(app.expect("a listener")),
                        Launch::HandedOver => {
                            handed.fetch_add(1, Ordering::Relaxed);
                            None
                        }
                        Launch::NoAnswer => panic!("launch {n} got no answer"),
                    }
                })
            })
            .collect();
        launches
            .into_iter()
            .filter_map(|launch| launch.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(running.len(), 1);
    assert_eq!(handed.into_inner(), 7);
    assert_eq!(running[0].take().len(), 7, "every request arrived");
}

#[test]
fn the_command_reaches_the_app() {
    let dir = TempDir::new("command");
    let config = dir.path().join("config.toml");
    let repo = TestRepo::init();
    fs::write(repo.path().join("a.txt"), "one\n").unwrap();
    let run = |args: &[&str], cwd: &Path| -> Output {
        Command::new(env!("CARGO_BIN_EXE_gitbello"))
            .args(args)
            .current_dir(cwd)
            .env("GITBELLO_CONFIG", &config)
            .env("GITBELLO_APP", dir.path().join("no such app"))
            .output()
            .unwrap()
    };
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();

    let help = run(&["--help"], repo.path());
    assert!(help.status.success());
    assert!(text(&help.stdout).contains("--compare"));
    let version = run(&["--version"], repo.path());
    assert_eq!(
        text(&version.stdout).trim(),
        format!("gitbello {}", gitbello_core::VERSION)
    );
    let unknown = run(&["--nope"], repo.path());
    assert_eq!(unknown.status.code(), Some(2));
    assert!(text(&unknown.stderr).contains("unknown option --nope"));
    let outside = run(&["."], dir.path());
    assert_eq!(outside.status.code(), Some(1));
    assert!(text(&outside.stderr).contains("not in a git repository: ."));
    // Nothing runs: it starts the app, which isn't there.
    let alone = run(&[], repo.path());
    assert_eq!(alone.status.code(), Some(1));
    assert!(text(&alone.stderr).contains("can't start"), "{alone:?}");

    // The app it starts goes on without the command's output: whoever reads
    // that isn't left waiting for the app to quit.
    let (name, script) = if cfg!(windows) {
        (
            "app.cmd",
            "@echo off\r\n\
             for /l %%i in (1,1,40) do (if exist stop goto end & ping -n 2 127.0.0.1 >nul)\r\n\
             :end\r\n\
             echo ended>ended\r\n",
        )
    } else {
        (
            "app.sh",
            "#!/bin/sh\n\
             for i in $(seq 200); do [ -e stop ] && break; sleep 0.2; done\n\
             echo ended > ended\n",
        )
    };
    let stand_in = dir.path().join(name);
    fs::write(&stand_in, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let sent = Command::new(env!("CARGO_BIN_EXE_gitbello"))
        .current_dir(repo.path())
        .env("GITBELLO_CONFIG", &config)
        .env("GITBELLO_APP", &stand_in)
        .output()
        .unwrap();
    assert!(sent.status.success(), "{sent:?}");
    let ended = dir.path().join("ended");
    assert!(!ended.exists(), "the command returned while the app runs");
    fs::write(dir.path().join("stop"), "").unwrap();
    let deadline = Instant::now() + LONG;
    while !ended.exists() {
        assert!(Instant::now() < deadline, "the app was started");
        thread::sleep(Duration::from_millis(50));
    }

    let app = Instance::claim(&Place::beside(&config)).unwrap().unwrap();
    for args in [&[][..], &["a.txt:1"][..]] {
        let sent = run(args, repo.path());
        assert!(sent.status.success(), "{sent:?}");
        assert!(sent.stdout.is_empty() && sent.stderr.is_empty(), "{sent:?}");
    }
    let top = repo.path().to_string_lossy().into_owned();
    assert_eq!(
        app.take(),
        [
            OpenRequest::Repo { repo: top.clone() },
            OpenRequest::File {
                repo: top,
                file: "a.txt".into(),
                line: 1
            }
        ]
    );
}
