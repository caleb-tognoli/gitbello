//! Commit identity: who a worktree commits as, where it is set, Commit as…
//! and Edit name and email…, on real repositories with their own global
//! config (no `GIT_AUTHOR_*` in the environment, unlike the other fixtures).

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::config::Config;
use gitbello_core::git::GitRunner;
use gitbello_core::identity::{IdentityScope, IdentitySource, KnownIdentity};
use gitbello_core::runtime::{Runtime, RuntimeEvent, IDENTITY_MISSING_REASON};
use support::rt::{poll_until, result};
use support::{TempDir, TestRepo};

/// A runner reading `global` as the global config, without the fixtures'
/// author environment.
fn runner(global: &Path) -> GitRunner {
    support::runner()
        .with_env("GIT_CONFIG_GLOBAL", global)
        .with_env("GIT_CONFIG_NOSYSTEM", "1")
}

fn runtime(global: &Path) -> Runtime {
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    Runtime::with_runner(config, None, runner(global))
}

/// A global config file with `text` in a temp dir.
fn global_config(dir: &TempDir, text: &str) -> PathBuf {
    let path = dir.path().join("global.gitconfig");
    fs::write(&path, text).expect("write global config");
    path
}

fn open_with_identity(rt: &mut Runtime, path: &Path) -> PathBuf {
    let key = rt.open(path);
    poll_until(rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.commit_identity().is_some())
    });
    key
}

/// Who `key` commits as once the next read lands: `(name, email, source)`.
fn identity(rt: &Runtime, key: &Path) -> Option<(String, String, IdentitySource)> {
    let identity = rt.repo(key)?.commit_identity()??;
    Some((
        identity.name.clone(),
        identity.email.clone(),
        identity.source.clone(),
    ))
}

#[test]
fn says_where_the_identity_is_set_and_changes_it() {
    let repo = TestRepo::init();
    let dir = TempDir::new("identity");
    // Without it git may guess an email from the machine's name.
    let global = global_config(&dir, "[user]\n\tuseConfigOnly = true\n");
    let mut rt = runtime(&global);
    let key = open_with_identity(&mut rt, repo.path());

    // Without a name and email, commit asks for them.
    let state = rt.repo(&key).unwrap();
    assert!(state.identity_missing());
    assert_eq!(
        state.commit_block_reason(false),
        Some(IDENTITY_MISSING_REASON)
    );

    // Edit name and email… globally: the worktree reads it again.
    let job = rt
        .set_identity(&key, "Sam Lee", "sam@home.example", IdentityScope::Global)
        .expect("set");
    poll_until(&mut rt, |rt, events| {
        result(events, job).is_some() && identity(rt, &key).is_some()
    });
    assert_eq!(
        identity(&rt, &key),
        Some((
            "Sam Lee".into(),
            "sam@home.example".into(),
            IdentitySource::Global
        ))
    );
    assert!(!rt.repo(&key).unwrap().identity_missing());

    // Edit name and email… for this repository.
    let job = rt
        .set_identity(
            &key,
            " Sam Lee ",
            "sam@work.example",
            IdentityScope::Repository,
        )
        .expect("set");
    let events = poll_until(&mut rt, |rt, events| {
        result(events, job).is_some()
            && identity(rt, &key).is_some_and(|i| i.2 == IdentitySource::Repository)
    });
    assert_eq!(result(&events, job), Some(None));
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::IdentityChanged { repo } if *repo == key)));
    assert_eq!(
        repo.git(&["config", "--local", "user.email"]),
        "sam@work.example"
    );

    // Commit as… the global identity removes the repository's own setting.
    let job = rt
        .use_identity(&key, "Sam Lee", "sam@home.example", true)
        .expect("use");
    poll_until(&mut rt, |rt, events| {
        result(events, job).is_some()
            && identity(rt, &key).is_some_and(|i| i.2 == IdentitySource::Global)
    });
    assert!(repo
        .try_git(&["config", "--local", "--get", "user.email"])
        .is_err());

    // Commit as… another identity sets it here.
    let job = rt
        .use_identity(&key, "Sam Lee", "sam@work.example", false)
        .expect("use");
    poll_until(&mut rt, |rt, events| {
        result(events, job).is_some()
            && identity(rt, &key).is_some_and(|i| i.1 == "sam@work.example")
    });
    assert_eq!(identity(&rt, &key).unwrap().2, IdentitySource::Repository);

    // An included file is named; picking the global identity there writes
    // one of its own, since the include would still win.
    let other = TestRepo::init();
    let include = dir.path().join("work.inc");
    fs::write(&include, "[user]\n\temail = sam@work.example\n").unwrap();
    // `gitdir:<worktree>/` matches the `.git` inside it (git adds `**`).
    let gitdir = other.path().to_string_lossy().replace('\\', "/");
    let include_path = include.to_string_lossy().replace('\\', "/");
    let mut text = fs::read_to_string(&global).unwrap();
    text.push_str(&format!(
        "[includeIf \"gitdir/i:{gitdir}/\"]\n\tpath = {include_path}\n"
    ));
    fs::write(&global, text).unwrap();
    let other_key = open_with_identity(&mut rt, other.path());
    assert_eq!(
        identity(&rt, &other_key),
        Some((
            "Sam Lee".into(),
            "sam@work.example".into(),
            IdentitySource::Include("work.inc".into())
        ))
    );
    let job = rt
        .use_identity(&other_key, "Sam Lee", "sam@home.example", true)
        .expect("use");
    poll_until(&mut rt, |rt, events| {
        result(events, job).is_some()
            && identity(rt, &other_key).is_some_and(|i| i.1 == "sam@home.example")
    });
    assert_eq!(
        identity(&rt, &other_key).unwrap().2,
        IdentitySource::Repository
    );

    // Edit name and email… globally rewrites the global file; an empty name is refused.
    let job = rt
        .set_identity(&key, "Sam Q. Lee", "sam@new.example", IdentityScope::Global)
        .expect("set");
    poll_until(&mut rt, |_, events| result(events, job).is_some());
    let text = fs::read_to_string(&global).unwrap();
    assert!(
        text.contains("sam@new.example") && text.contains("Sam Q. Lee"),
        "{text}"
    );
    assert!(rt
        .set_identity(&key, "", "x@example.com", IdentityScope::Global)
        .is_none());
}

#[test]
fn lists_the_identities_of_home_repositories_once() {
    let (a, b, c) = (TestRepo::init(), TestRepo::init(), TestRepo::init());
    let dir = TempDir::new("identity");
    let global = global_config(
        &dir,
        "[user]\n\tname = Sam Lee\n\temail = sam@home.example\n",
    );
    a.git(&["config", "user.email", "sam@work.example"]);
    c.git(&["config", "user.email", "sam@work.example"]);
    let mut rt = runtime(&global);
    for repo in [&a, &b, &c] {
        rt.library_add(repo.path());
    }
    let job = rt.load_identities();
    let events = poll_until(&mut rt, |rt, _| rt.identities().is_some());
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::IdentitiesLoaded)));
    let _ = job;
    let known = |email: &str, global: bool| KnownIdentity {
        name: "Sam Lee".into(),
        email: email.into(),
        global,
    };
    assert_eq!(
        rt.identities().unwrap(),
        &[
            known("sam@home.example", true),
            known("sam@work.example", false)
        ]
    );
}
