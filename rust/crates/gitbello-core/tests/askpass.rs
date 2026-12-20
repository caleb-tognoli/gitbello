//! Sign-in and passphrase prompts through gitbello's helper
//! (docs/ASKPASS.md): real git and ssh-keygen asking a [`PromptBroker`],
//! and the runtime's jobs asking (or not) against a local HTTP stub.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use gitbello_core::askpass::{
    self, PromptAnswer, PromptBroker, PromptEvent, PromptKind, PromptRequest, ScopeInfo, ScopeMode,
    Secret,
};
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::metered::Metered;
use gitbello_core::ops::AUTO_FETCH_JOB_LABEL;
use gitbello_core::runtime::{JobState, Runtime, RuntimeEvent};

use crate::support::http_stub::{HttpStub, Reply};
use crate::support::rt::poll_until;
use crate::support::TestRepo;

fn use_helper() {
    askpass::set_helper_path(Some(PathBuf::from(env!("CARGO_BIN_EXE_gitbello-askpass"))));
}

type Answer = Box<dyn Fn(&PromptRequest, &PromptBroker) -> Option<(PromptAnswer, bool)> + Send>;

/// The UI's part: answers each prompt as `answer` says, and keeps them.
struct Answerer {
    stop: Arc<AtomicBool>,
    asked: Arc<Mutex<Vec<PromptRequest>>>,
    thread: Option<JoinHandle<()>>,
}

impl Answerer {
    fn start(broker: &PromptBroker, answer: Answer) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let asked: Arc<Mutex<Vec<PromptRequest>>> = Arc::default();
        let (broker, flag, seen) = (broker.clone(), Arc::clone(&stop), Arc::clone(&asked));
        let thread = thread::spawn(move || {
            while !flag.load(Ordering::Acquire) {
                for event in broker.take_events() {
                    if let PromptEvent::Asked(request) = event {
                        seen.lock().expect("prompt list").push(request.clone());
                        if let Some((reply, remember)) = answer(&request, &broker) {
                            broker.answer(request.id, reply, remember);
                        }
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        Self {
            stop,
            asked,
            thread: Some(thread),
        }
    }

    /// The prompts asked since the last call.
    fn take(&self) -> Vec<PromptRequest> {
        std::mem::take(&mut *self.asked.lock().expect("prompt list"))
    }
}

impl Drop for Answerer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn text(answer: &str) -> Option<(PromptAnswer, bool)> {
    Some((PromptAnswer::Text(Secret::new(answer)), false))
}

fn fill(host: &str, user: Option<&str>) -> Vec<u8> {
    let user = user.map(|u| format!("username={u}\n")).unwrap_or_default();
    format!("protocol=https\nhost={host}\n{user}\n").into_bytes()
}

#[test]
fn git_and_ssh_ask_through_the_helper_share_retry_cancel_and_remember() {
    use_helper();
    let repo = TestRepo::init();
    let broker = PromptBroker::new(None);
    let answerer = Answerer::start(
        &broker,
        Box::new(
            |request, broker| match (&request.kind, request.kind.host()) {
                (PromptKind::Username { .. }, Some("example.com")) => text("ada"),
                (PromptKind::Password { user, .. }, Some("example.com")) if user == "ada" => {
                    text("s3cret")
                }
                (PromptKind::Username { .. }, Some("signin.example")) => {
                    let (user, pass) = (Secret::new("ada"), Secret::new("wrong"));
                    assert!(broker.answer_sign_in(request.id, user, pass, false));
                    None
                }
                (PromptKind::Password { .. }, Some("signin.example")) => {
                    text(if request.retry { "right" } else { "fresh" })
                }
                (PromptKind::Password { .. }, Some("retry.example")) => {
                    text(if request.retry { "right" } else { "wrong" })
                }
                (_, Some("cancel.example")) => Some((PromptAnswer::Cancel, false)),
                (_, Some("shared.example")) => {
                    // Answer once both runs wait on it.
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while broker.waiting(request.id) < 2 && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(5));
                    }
                    text(&format!("both-{}", broker.waiting(request.id)))
                }
                (_, Some("remember.example")) => {
                    Some((PromptAnswer::Text(Secret::new("kept")), true))
                }
                (PromptKind::Passphrase { .. }, None) => text("pass1234"),
                _ => Some((PromptAnswer::Cancel, false)),
            },
        ),
    );
    let scope = |mode| {
        broker.scope(ScopeInfo {
            job: None,
            label: String::new(),
            repo: Some(repo.path().to_path_buf()),
            cancel: CancelToken::new(),
            mode,
        })
    };
    let credential = ["-c", "credential.helper=", "credential", "fill"];

    // git asks for the username, then the password, through the helper.
    let run = scope(ScopeMode::Interactive);
    let out = repo
        .command()
        .prompts(run.handle())
        .args(credential)
        .stdin(fill("example.com", None))
        .run()
        .expect("credential fill")
        .stdout_text();
    assert!(out.contains("username=ada\npassword=s3cret\n"), "{out}");
    let asked = answerer.take();
    let texts: Vec<&str> = asked.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Username for 'https://example.com': ",
            "Password for 'https://ada@example.com': "
        ]
    );
    assert!(asked.iter().all(|r| !r.retry && r.job.is_none()));
    assert_eq!(asked[0].repo.as_deref(), Some(repo.path()));
    // Another git process of the same run is answered without asking.
    let out = repo
        .command()
        .prompts(run.handle())
        .args(credential)
        .stdin(fill("example.com", Some("ada")))
        .run()
        .unwrap()
        .stdout_text();
    assert!(out.contains("password=s3cret"), "{out}");
    assert!(answerer.take().is_empty());
    // Secrets never reach the command log (nor the tally: it counts the
    // same command text).
    for record in repo.runner().log().records_since(0) {
        assert!(!record.command.contains("s3cret"), "{}", record.command);
    }
    run.finish(Ok(()));

    // One dialog signs in: the username's answer carries the password,
    // which git's password prompt gets without asking. A wrong one is
    // asked again alone (the username kept), and it never outlives its run.
    let run = scope(ScopeMode::Interactive);
    let sign_in = "!f() { printf 'protocol=https\\nhost=signin.example\\n\\n' | git credential fill; printf 'protocol=https\\nhost=signin.example\\nusername=ada\\n\\n' | git credential fill; }; f";
    let out = repo
        .command()
        .prompts(run.handle())
        .args([
            "-c",
            &format!("alias.signin={sign_in}"),
            "-c",
            "credential.helper=",
        ])
        .arg("signin")
        .run()
        .expect("sign in")
        .stdout_text();
    assert!(
        out.contains("username=ada\npassword=wrong\n") && out.contains("password=right"),
        "{out}"
    );
    let asked = answerer.take();
    assert!(
        matches!(asked[0].kind, PromptKind::Username { .. }),
        "{asked:?}"
    );
    assert!(!asked[0].retry);
    assert!(
        matches!(&asked[1].kind, PromptKind::Password { user, .. } if user == "ada")
            && asked[1].retry,
        "{asked:?}"
    );
    assert_eq!(asked.len(), 2);
    run.finish(Ok(()));
    let run = scope(ScopeMode::Interactive);
    let out = repo
        .command()
        .prompts(run.handle())
        .args(credential)
        .stdin(fill("signin.example", Some("ada")))
        .run()
        .unwrap()
        .stdout_text();
    assert!(out.contains("password=fresh"), "{out}");
    assert_eq!(answerer.take().len(), 1);
    run.finish(Ok(()));

    // The same git process asking again: the answer did not work.
    let run = scope(ScopeMode::Interactive);
    let twice = "!f() { for n in 1 2; do printf 'protocol=https\\nhost=retry.example\\nusername=ada\\n\\n' | git credential fill; done; }; f";
    let out = repo
        .command()
        .prompts(run.handle())
        .args([
            "-c",
            &format!("alias.twice={twice}"),
            "-c",
            "credential.helper=",
        ])
        .arg("twice")
        .run()
        .expect("twice")
        .stdout_text();
    assert!(
        out.contains("password=wrong") && out.contains("password=right"),
        "{out}"
    );
    let retries: Vec<bool> = answerer.take().iter().map(|r| r.retry).collect();
    assert_eq!(retries, [false, true]);
    run.finish(Ok(()));

    // Cancel stops the run quietly.
    let token = CancelToken::new();
    let run = broker.scope(ScopeInfo {
        job: None,
        label: String::new(),
        repo: None,
        cancel: token.clone(),
        mode: ScopeMode::Interactive,
    });
    let err = repo
        .command()
        .prompts(run.handle())
        .args(credential)
        .stdin(fill("cancel.example", Some("ada")))
        .cancel_token(&token)
        .run()
        .unwrap_err();
    assert_eq!(err.kind, GitErrorKind::Cancelled, "{err}");
    assert!(token.is_cancelled());
    assert_eq!(answerer.take().len(), 1);
    assert!(broker.open_prompts().is_empty());
    drop(run);

    // Two runs asking the same thing share one prompt and its answer.
    let (one, two) = (scope(ScopeMode::Interactive), scope(ScopeMode::Interactive));
    let commands = [&one, &two].map(|run| {
        repo.command()
            .prompts(run.handle())
            .args(credential)
            .stdin(fill("shared.example", Some("ada")))
    });
    let outs: Vec<String> = thread::scope(|s| {
        let handles = commands.map(|cmd| s.spawn(move || cmd.run().unwrap().stdout_text()));
        handles.map(|h| h.join().unwrap()).to_vec()
    });
    for out in &outs {
        assert!(out.contains("password=both-2"), "{out}");
    }
    assert_eq!(answerer.take().len(), 1, "one prompt for both runs");
    drop((one, two));

    // Remember: a later run, even a background one, is answered from memory
    // until a run using it fails to sign in.
    let first = scope(ScopeMode::Interactive);
    let cmd = |run: &askpass::Scope| {
        repo.command()
            .prompts(run.handle())
            .args(credential)
            .stdin(fill("remember.example", Some("ada")))
    };
    assert!(cmd(&first)
        .run()
        .unwrap()
        .stdout_text()
        .contains("password=kept"));
    first.finish(Ok(()));
    let background = scope(ScopeMode::MemoryOnly);
    assert!(cmd(&background)
        .run()
        .unwrap()
        .stdout_text()
        .contains("password=kept"));
    background.finish(Ok(()));
    let failing = scope(ScopeMode::Interactive);
    cmd(&failing).run().unwrap();
    failing.finish(Err(GitErrorKind::AuthFailed));
    assert_eq!(answerer.take().len(), 1, "asked once, then from memory");
    // Forgotten: a background run gets no answer, and fails as without the
    // helper (not as cancelled).
    let background = scope(ScopeMode::MemoryOnly);
    let err = cmd(&background).run().unwrap_err();
    assert_eq!(err.kind, GitErrorKind::AuthFailed, "{err}");
    assert!(!err.stderr.contains("kept"));
    assert!(answerer.take().is_empty());
    drop(background);

    // ssh gets the helper only from OpenSSH 8.4 on (it names the account
    // before a server's prompts); git keeps GIT_ASKPASS either way.
    let dir = repo.path().to_string_lossy().replace('\\', "/");
    for (version, asks) in [("8.2p1", false), ("9.9p1", true)] {
        let stub = format!("{dir}/ssh-{version}.sh");
        let seen = format!("{dir}/seen-{version}");
        std::fs::write(
            &stub,
            format!(
                "if [ \"$1\" = -V ]; then echo 'OpenSSH_{version}, stub' >&2; exit 0; fi\n\
                 echo \"ssh=${{SSH_ASKPASS:+yes}} git=${{GIT_ASKPASS:+yes}}\" > '{seen}'\nexit 255\n"
            ),
        )
        .unwrap();
        repo.git(&["config", "core.sshCommand", &format!("sh '{stub}'")]);
        repo.git(&["config", "ssh.variant", "simple"]);
        let run = scope(ScopeMode::Interactive);
        let _ = repo
            .command()
            .prompts(run.handle())
            .args(["ls-remote", "git@stub.example:x.git"])
            .run();
        let env = std::fs::read_to_string(&seen).unwrap_or_default();
        let want = if asks {
            "ssh=yes git=yes"
        } else {
            "ssh= git=yes"
        };
        assert_eq!(env.trim(), want, "OpenSSH_{version}");
    }
    repo.git(&["config", "--unset", "core.sshCommand"]);

    // An encrypted key's passphrase, asked by ssh-keygen through
    // SSH_ASKPASS (Git for Windows' msys ssh-keygen on Windows).
    let made = repo
        .command()
        .args([
            "-c",
            "alias.keygen=!ssh-keygen -q -t ed25519 -N pass1234 -C t -f k",
        ])
        .arg("keygen")
        .run();
    if made.is_err() {
        eprintln!("ssh-keygen not found: skipping the passphrase case");
        return;
    }
    let run = scope(ScopeMode::Interactive);
    let out = repo
        .command()
        .prompts(run.handle())
        .args(["-c", "alias.public=!ssh-keygen -y -f k", "public"])
        .run()
        .expect("ssh-keygen -y")
        .stdout_text();
    assert!(out.starts_with("ssh-ed25519 "), "{out}");
    let asked = answerer.take();
    assert_eq!(asked.len(), 1);
    assert!(
        matches!(&asked[0].kind, PromptKind::Passphrase { key } if key.as_deref().is_none_or(|k| k == "k")),
        "{:?}",
        asked[0]
    );
    run.finish(Ok(()));
}

#[test]
fn user_fetches_ask_auto_fetch_never_does_and_a_fetch_replaces_an_auto_fetch() {
    use_helper();
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let origin = repo.add_remote();
    let stub = HttpStub::start(|_, _| Reply::sign_in());
    // Accepts and never answers: an auto-fetch hangs on it.
    let hang = TcpListener::bind("127.0.0.1:0").unwrap();
    let hang_url = format!("http://{}/x.git", hang.local_addr().unwrap());
    thread::spawn(move || {
        let held: Vec<_> = hang.incoming().flatten().collect();
        drop(held);
    });

    let (mut rt, key) = crate::support::rt::open(&repo);
    rt.set_metered_probe(|| Metered::No);
    let url = format!("{}/repo.git", stub.base());
    repo.git(&["remote", "set-url", "origin", &url]);

    // A fetch the user starts asks; a sign-in that still fails is forgotten.
    let job = rt.fetch(&key).expect("fetch");
    let mut asked = Vec::new();
    // Events are what poll_until saw so far: each prompt is answered once.
    fn answer(
        rt: &Runtime,
        events: &[RuntimeEvent],
        answers: &[&str],
        asked: &mut Vec<PromptRequest>,
    ) {
        for event in events {
            if let RuntimeEvent::PromptAsked { prompt } = event {
                if asked.iter().any(|p: &PromptRequest| p.id == prompt.id) {
                    continue;
                }
                asked.push(prompt.clone());
                let reply = answers.get(asked.len() - 1).copied().unwrap_or("");
                let reply = if reply.is_empty() {
                    PromptAnswer::Cancel
                } else {
                    PromptAnswer::Text(Secret::new(reply))
                };
                assert!(rt.answer_prompt(prompt.id, reply, true));
            }
        }
    }
    let events = poll_until(&mut rt, |rt, events| {
        answer(rt, events, &["ada", "pw"], &mut asked);
        crate::support::rt::result(events, job).is_some()
    });
    let err = crate::support::rt::result(&events, job)
        .flatten()
        .expect("401");
    assert_eq!(err.kind, GitErrorKind::AuthFailed, "{err}");
    assert!(
        matches!(asked[0].kind, PromptKind::Username { .. }),
        "{asked:?}"
    );
    assert!(
        matches!(asked[1].kind, PromptKind::Password { .. }),
        "{asked:?}"
    );
    assert_eq!(asked[0].job, Some(job));
    assert_eq!(asked[0].repo.as_deref(), Some(key.as_path()));
    let signed_in = stub
        .requests()
        .iter()
        .any(|r| r.header("authorization") == Some("Basic YWRhOnB3"));
    assert!(signed_in, "the answers reached git");
    assert_eq!(
        rt.repo(&key).unwrap().sign_in_host(),
        None,
        "asked: no mark"
    );
    // Asked again (nothing kept); Cancel ends the fetch as cancelled.
    asked.clear();
    let job = rt.fetch(&key).expect("fetch");
    let events = poll_until(&mut rt, |rt, events| {
        answer(rt, events, &[""], &mut asked);
        events.iter().any(|e| {
            matches!(e, RuntimeEvent::Job { job: j, state: JobState::Cancelled, .. } if *j == job)
        })
    });
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::PromptClosed { id } if *id == asked[0].id)));
    assert!(rt.open_prompts().is_empty());

    // Auto-fetch never asks: it fails as before.
    rt.set_auto_fetch_interval(Some(Duration::from_millis(100)));
    let events = poll_until(&mut rt, |_, events| {
        events.iter().any(|e| {
            matches!(e, RuntimeEvent::Job { label, state: JobState::Finished(Some(_)), .. }
                if label == AUTO_FETCH_JOB_LABEL)
        })
    });
    assert!(!events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::PromptAsked { .. })));
    let auto_err = events.iter().find_map(|e| match e {
        RuntimeEvent::Job {
            label,
            state: JobState::Finished(Some(err)),
            ..
        } if label == AUTO_FETCH_JOB_LABEL => Some(err.kind),
        _ => None,
    });
    assert_eq!(auto_err, Some(GitErrorKind::AuthFailed));
    // Sync's card asks to sign in until a fetch works.
    let host = rt.repo(&key).unwrap().sign_in_host().map(str::to_owned);
    assert!(
        host.as_deref().is_some_and(|h| h.starts_with("127.0.0.1:")),
        "{host:?}"
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::RemoteReach { repo } if *repo == key)));

    // An auto-fetch hanging on its remote: the user's Fetch stops it and
    // runs once it has ended.
    repo.git(&["remote", "set-url", "origin", &hang_url]);
    let events = poll_until(&mut rt, |_, events| {
        events.iter().any(|e| {
            matches!(e, RuntimeEvent::Job { label, state: JobState::Started, .. }
                if label == AUTO_FETCH_JOB_LABEL)
        })
    });
    let auto = events
        .iter()
        .rev()
        .find_map(|e| match e {
            RuntimeEvent::Job {
                job,
                label,
                state: JobState::Started,
                ..
            } if label == AUTO_FETCH_JOB_LABEL => Some(*job),
            _ => None,
        })
        .unwrap();
    rt.set_auto_fetch_interval(None);
    thread::sleep(Duration::from_millis(300));
    repo.git(&[
        "remote",
        "set-url",
        "origin",
        &crate::support::path_arg(&origin),
    ]);
    let job = rt.fetch(&key).expect("fetch");
    assert_ne!(job, auto, "a new fetch, not the auto-fetch");
    let events = poll_until(&mut rt, |_, events| {
        crate::support::rt::result(events, job).is_some()
    });
    assert!(events.iter().any(
        |e| matches!(e, RuntimeEvent::Job { job: j, state: JobState::Cancelled, .. } if *j == auto)
    ));
    assert_eq!(
        crate::support::rt::result(&events, job),
        Some(None),
        "the fetch works"
    );
    assert_eq!(rt.repo(&key).unwrap().sign_in_host(), None, "cleared");
    let locks: Vec<String> = repo
        .git(&["for-each-ref", "--format=%(refname)"])
        .lines()
        .map(str::to_owned)
        .collect();
    assert!(locks.iter().any(|r| r == "refs/remotes/origin/main"));
    let git_dir = repo.path().join(".git");
    let left = std::fs::read_dir(git_dir.join("refs/remotes/origin"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".lock"))
        .count();
    assert_eq!(left, 0, "no ref lock left behind");
}
