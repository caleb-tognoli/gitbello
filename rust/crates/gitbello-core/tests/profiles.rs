//! Commit profiles: saved identities written as git config files and
//! applied through git's own includes (a folder rule, a repository link,
//! Use as global), removing one, folder overrides, undo, the merged list,
//! the signing keys and Commit unsigned, on real repositories with a
//! scratch global config and config folder (paths with spaces and
//! non-ASCII characters throughout).

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::backend::CommitOptions;
use gitbello_core::config::Config;
use gitbello_core::git::{GitErrorKind, GitRunner};
use gitbello_core::identity::IdentitySource;
use gitbello_core::profiles::{
    profile_file, root_file, FolderOverride, Profile, ProfileError, ProfileHow, ProfileUndo,
    ProfileUse, Signing,
};
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{finish, poll_until, result, settle, succeed};
use support::{TempDir, TestRepo};

/// A runner reading `global` as the global config, without the fixtures'
/// author environment or their `commit.gpgsign=false`.
fn runner(global: &Path) -> GitRunner {
    support::runner()
        .with_env("GIT_CONFIG_GLOBAL", global)
        .with_env("GIT_CONFIG_NOSYSTEM", "1")
}

/// A runtime whose config file sits in `dir/cönfig dir`.
fn runtime(dir: &Path, global: &Path) -> Runtime {
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    Runtime::with_runner(config, Some(config_file(dir)), runner(global))
}

fn config_file(dir: &Path) -> PathBuf {
    dir.join("cönfig dir").join("config.toml")
}

/// The global config `text` in `dir`.
fn global_config(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("global.gitconfig");
    fs::write(&path, text).expect("write global config");
    path
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn profile(label: &str, email: &str, folders: &[&str]) -> Profile {
    Profile {
        label: label.into(),
        name: format!("Sam {label}"),
        email: email.into(),
        folders: folders.iter().map(|f| (*f).to_owned()).collect(),
        ..Profile::default()
    }
}

/// Runs `job` to its end; its undo data when it sent some.
fn wait(rt: &mut Runtime, job: u64) -> Option<ProfileUndo> {
    let events = poll_until(rt, |_, events| result(events, job).is_some());
    if let Some(Some(err)) = result(&events, job) {
        panic!("job failed: {err}");
    }
    events.into_iter().find_map(|e| match e {
        RuntimeEvent::ProfileUndo { job: j, undo } if j == job => Some(*undo),
        _ => None,
    })
}

/// The email git commits with in `repo`, asked of git itself as a
/// terminal would (`None` when none is set).
fn git_email(global: &Path, repo: &Path) -> Option<String> {
    runner(global)
        .read(repo)
        .args(["config", "user.email"])
        .run()
        .ok()
        .map(|out| out.stdout_text().trim().to_owned())
}

/// A key of the global config file itself (no includes).
fn global_key(global: &Path, key: &str) -> Vec<String> {
    runner(global)
        .read(&std::env::temp_dir())
        .args(["config", "--global", "--get-all", key])
        .run()
        .map(|out| out.stdout_text().lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn local_includes(global: &Path, repo: &Path) -> Vec<String> {
    runner(global)
        .read(repo)
        .args(["config", "--local", "--get-all", "include.path"])
        .run()
        .map(|out| out.stdout_text().lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Opens `path` and waits for its identity.
fn open(rt: &mut Runtime, path: &Path) -> PathBuf {
    let key = rt.open(path);
    poll_until(rt, |rt, _| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.commit_identity().is_some())
    });
    key
}

/// Waits until `key` commits as `email`.
fn wait_for_email(rt: &mut Runtime, key: &Path, email: &str) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.commit_identity().flatten())
            .is_some_and(|i| i.email == email)
    });
}

/// `git init` in `path` (a folder of its own under a test's temp dir).
fn init(global: &Path, path: &Path) -> PathBuf {
    fs::create_dir_all(path).expect("repo folder");
    runner(global)
        .write(path)
        .args(["init", "--quiet", "--initial-branch=main"])
        .run()
        .expect("git init");
    path.to_path_buf()
}

#[test]
fn a_folder_rule_and_a_repository_link_win_where_git_says() {
    let dir = TempDir::new("profiles");
    let other = dir.path().join("other.inc");
    fs::write(&other, "[core]\n\tautocrlf = false\n").unwrap();
    // An [include] above [user]: a plain include.path would land in it and
    // lose to the [user] below.
    let global = global_config(
        dir.path(),
        &format!(
            "[include]\n\tpath = {}\n[user]\n\tname = Sam Global\n\temail = sam@global.example\n",
            slash(&other)
        ),
    );
    let (a, b) = (TestRepo::init(), TestRepo::init());
    let folder = slash(a.path().parent().unwrap());
    let mut rt = runtime(dir.path(), &global);

    let (work, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[&folder]))
        .unwrap();
    wait(&mut rt, job);
    assert_eq!(
        git_email(&global, a.path()).as_deref(),
        Some("sam@work.example")
    );
    assert_eq!(
        git_email(&global, b.path()).as_deref(),
        Some("sam@global.example")
    );
    let root = slash(&root_file(&rt.profiles_dir().unwrap()));
    assert_eq!(
        global_key(&global, "includeIf.gitdir:**.path"),
        std::slice::from_ref(&root)
    );
    let text = fs::read_to_string(&global).unwrap();
    assert!(text.trim_end().ends_with(&root), "{text}");

    let key = open(&mut rt, a.path());
    let identity = rt
        .repo(&key)
        .unwrap()
        .commit_identity()
        .unwrap()
        .unwrap()
        .clone();
    assert_eq!(identity.name, "Sam Work");
    assert_eq!(
        rt.identity_profile(&key),
        Some(ProfileUse {
            id: work.clone(),
            label: "Work".into(),
            how: ProfileHow::Folder(folder.clone()),
        })
    );
    let key_b = open(&mut rt, b.path());
    assert_eq!(rt.identity_profile(&key_b), None);
    assert_eq!(
        rt.repo(&key_b)
            .unwrap()
            .commit_identity()
            .unwrap()
            .unwrap()
            .source,
        IdentitySource::Global
    );

    // Saving again adds no second include; a second profile, no folders.
    let (home, job) = rt
        .save_profile(&profile("Home", "sam@home.example", &[]))
        .unwrap();
    wait(&mut rt, job);
    assert_eq!(global_key(&global, "includeIf.gitdir:**.path").len(), 1);

    // A link from the repository's own config wins over the folder rule.
    let job = rt.link_profile(&key, &home).expect("link");
    wait(&mut rt, job);
    wait_for_email(&mut rt, &key, "sam@home.example");
    assert_eq!(
        git_email(&global, a.path()).as_deref(),
        Some("sam@home.example")
    );
    assert_eq!(
        rt.identity_profile(&key).map(|u| (u.id, u.how)),
        Some((home.clone(), ProfileHow::Repository))
    );
    // Linking another profile replaces the link.
    let job = rt.link_profile(&key, &work).expect("link");
    wait(&mut rt, job);
    wait_for_email(&mut rt, &key, "sam@work.example");
    assert_eq!(local_includes(&global, a.path()).len(), 1);

    // Commit as… the global identity unlinks; the folder rule still wins,
    // so the repository gets its own name and email (as before profiles).
    let job = rt
        .use_identity(&key, "Sam Global", "sam@global.example", true)
        .expect("use");
    wait(&mut rt, job);
    wait_for_email(&mut rt, &key, "sam@global.example");
    assert!(local_includes(&global, a.path()).is_empty());
}

#[test]
fn profiles_are_saved_with_their_own_files_and_checked() {
    let dir = TempDir::new("profiles");
    let global = global_config(dir.path(), "");
    let mut rt = runtime(dir.path(), &global);
    let (a, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[]))
        .unwrap();
    wait(&mut rt, job);
    let mut signed = profile("work!", "sam@other.example", &[]);
    signed.signing = Signing::Ssh("C:\\keys\\id ed25519.pub".into());
    let (b, job) = rt.save_profile(&signed).unwrap();
    wait(&mut rt, job);
    assert_eq!((a.as_str(), b.as_str()), ("work", "work-2"));
    let profiles_dir = rt.profiles_dir().unwrap();
    let file = profile_file(&profiles_dir, &b);
    let get = |key: &str| {
        runner(&global)
            .read(&std::env::temp_dir())
            .args(["config", "--file"])
            .arg(&file)
            .args(["--get", key])
            .run()
            .unwrap()
            .stdout_text()
            .trim()
            .to_owned()
    };
    assert_eq!(get("user.email"), "sam@other.example");
    assert_eq!(get("gpg.format"), "ssh");
    assert_eq!(get("user.signingkey"), "C:/keys/id ed25519.pub");
    assert_eq!(get("commit.gpgsign"), "true");
    // No folder or global profile: the global config is left alone.
    assert_eq!(fs::read_to_string(&global).unwrap(), "");
    // The profiles are in the config file.
    let saved = Config::load(&config_file(dir.path())).unwrap();
    assert_eq!(saved.profiles, rt.profiles());

    // A rename keeps the id (and so every link).
    let mut renamed = rt.profiles()[0].clone();
    renamed.label = "Day job".into();
    assert_eq!(rt.save_profile(&renamed).unwrap().0, "work");
    let mut bad = profile("Home", "", &[]);
    assert_eq!(
        rt.save_profile(&bad).unwrap_err(),
        ProfileError::EmailMissing
    );
    bad.email = "x@example.com".into();
    bad.label = "DAY JOB".into();
    assert_eq!(
        rt.save_profile(&bad).unwrap_err(),
        ProfileError::LabelTaken("Day job".into())
    );
    let mut none = Runtime::with_runner(Config::default(), None, runner(&global));
    assert_eq!(
        none.save_profile(&profile("Home", "x@example.com", &[]))
            .unwrap_err(),
        ProfileError::NoFolder
    );
}

#[test]
fn the_deepest_folder_wins_and_a_folder_belongs_to_one_profile() {
    let dir = TempDir::new("profiles");
    let global = global_config(dir.path(), "");
    let repo = TestRepo::init();
    let parent = slash(repo.path().parent().unwrap());
    let own = slash(repo.path());
    let mut rt = runtime(dir.path(), &global);
    let (_, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[&parent]))
        .unwrap();
    wait(&mut rt, job);
    let (oss, job) = rt
        .save_profile(&profile("OSS", "sam@oss.example", &[&own]))
        .unwrap();
    wait(&mut rt, job);
    assert_eq!(
        git_email(&global, repo.path()).as_deref(),
        Some("sam@oss.example")
    );
    let key = open(&mut rt, repo.path());
    assert_eq!(
        rt.identity_profile(&key).map(|u| (u.id, u.how)),
        Some((oss, ProfileHow::Folder(own.clone())))
    );
    assert_eq!(
        rt.save_profile(&profile("Other", "x@example.com", &[&format!("{parent}/")]))
            .unwrap_err(),
        ProfileError::FolderTaken {
            folder: parent,
            label: "Work".into()
        }
    );
}

#[cfg(windows)]
#[test]
fn a_folder_in_another_case_matches_on_windows() {
    let dir = TempDir::new("profiles");
    let global = global_config(dir.path(), "");
    let repo = TestRepo::init();
    let folder = slash(repo.path().parent().unwrap()).to_ascii_uppercase();
    let mut rt = runtime(dir.path(), &global);
    let (_, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[&folder]))
        .unwrap();
    wait(&mut rt, job);
    assert_eq!(
        git_email(&global, repo.path()).as_deref(),
        Some("sam@work.example")
    );
    let key = open(&mut rt, repo.path());
    assert_eq!(
        rt.identity_profile(&key).map(|u| u.how),
        Some(ProfileHow::Folder(folder))
    );
}

#[test]
fn a_profile_linked_while_it_is_still_being_saved_is_linked() {
    let dir = TempDir::new("profiles");
    let global = global_config(dir.path(), "");
    let repo = TestRepo::init();
    let mut rt = runtime(dir.path(), &global);
    let key = open(&mut rt, repo.path());
    // Both jobs write the new profile's file, under different keys.
    for (n, label) in ["One", "Two", "Three", "Four"].into_iter().enumerate() {
        let email = format!("sam@{n}.example");
        let (id, save) = rt.save_profile(&profile(label, &email, &[])).unwrap();
        let link = rt.link_profile(&key, &id).expect("link");
        let events = poll_until(&mut rt, |_, events| {
            result(events, save).is_some() && result(events, link).is_some()
        });
        assert_eq!(result(&events, save), Some(None), "{label} saved");
        assert_eq!(result(&events, link), Some(None), "{label} linked");
        wait_for_email(&mut rt, &key, &email);
        assert_eq!(git_email(&global, repo.path()), Some(email), "{label}");
    }
    let names: Vec<String> = fs::read_dir(config_file(dir.path()).with_file_name("profiles"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(!names.iter().any(|n| n.ends_with(".tmp")), "{names:?}");
}

#[test]
fn use_as_global_moves_the_global_identity_and_undo_restores_every_key() {
    let dir = TempDir::new("profiles");
    let global = global_config(
        dir.path(),
        "[user]\n\tname = Sam Global\n\temail = sam@global.example\n\
         \tsigningkey = ABCD1234\n[gpg]\n\tformat = openpgp\n[commit]\n\tgpgsign = true\n\
         [alias]\n\tst = status\n",
    );
    let repo = TestRepo::init();
    let mut rt = runtime(dir.path(), &global);
    let (work, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[]))
        .unwrap();
    wait(&mut rt, job);

    let job = rt.use_profile_as_global(&work).unwrap();
    let undo = wait(&mut rt, job).expect("undo data");
    for key in [
        "user.name",
        "user.email",
        "user.signingkey",
        "gpg.format",
        "commit.gpgsign",
    ] {
        assert!(global_key(&global, key).is_empty(), "{key} is still set");
    }
    assert_eq!(global_key(&global, "alias.st"), ["status"]);
    assert!(rt.profiles()[0].global);
    assert_eq!(
        git_email(&global, repo.path()).as_deref(),
        Some("sam@work.example")
    );
    let key = open(&mut rt, repo.path());
    assert_eq!(
        rt.identity_profile(&key).map(|u| u.how),
        Some(ProfileHow::Global)
    );

    let job = rt.undo_profiles(undo).unwrap();
    wait(&mut rt, job);
    for (key, value) in [
        ("user.name", "Sam Global"),
        ("user.email", "sam@global.example"),
        ("user.signingkey", "ABCD1234"),
        ("gpg.format", "openpgp"),
        ("commit.gpgsign", "true"),
    ] {
        assert_eq!(global_key(&global, key), [value], "{key}");
    }
    assert!(!rt.profiles()[0].global);
    assert_eq!(
        git_email(&global, repo.path()).as_deref(),
        Some("sam@global.example")
    );
}

#[test]
fn a_profile_change_shows_at_once_and_an_older_read_never_undoes_it() {
    let dir = TempDir::new("profiles");
    let global = global_config(
        dir.path(),
        "[user]\n\tname = Sam Global\n\temail = sam@global.example\n",
    );
    let plain = init(&global, &dir.path().join("plain"));
    let own = init(&global, &dir.path().join("own"));
    runner(&global)
        .write(&own)
        .args(["config", "user.email", "sam@own.example"])
        .run()
        .unwrap();
    let mut rt = runtime(dir.path(), &global);
    for repo in [&plain, &own] {
        rt.library_add(repo);
    }
    let (work, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[]))
        .unwrap();
    wait(&mut rt, job);
    let in_use = |rt: &Runtime| -> Vec<String> {
        rt.profiles_overview()
            .in_use
            .into_iter()
            .map(|k| k.email)
            .collect()
    };

    // The first read has not ended when the write starts: it is dropped,
    // and the write starts one of its own.
    rt.load_identities();
    let job = rt.use_profile_as_global(&work).unwrap();
    assert!(rt.profiles_overview().profiles[0].profile.global);
    let undo = wait(&mut rt, job).expect("undo data");
    poll_until(&mut rt, |rt, _| {
        let emails = in_use(rt);
        assert!(!emails.contains(&"sam@global.example".to_owned()));
        rt.home_identities().is_some()
    });
    assert_eq!(in_use(&rt), ["sam@own.example"]);
    let job = rt.undo_profiles(undo).unwrap();
    assert!(!rt.profiles_overview().profiles[0].profile.global);
    wait(&mut rt, job);
    poll_until(&mut rt, |rt, _| in_use(rt).len() == 2);

    // With a read done, the old global identity goes with the change, and
    // the reads around it never bring it back.
    rt.load_identities();
    let job = rt.use_profile_as_global(&work).unwrap();
    assert_eq!(in_use(&rt), ["sam@own.example"]);
    let mut done = false;
    let mut reads = 0;
    poll_until(&mut rt, |rt, events| {
        assert_eq!(in_use(rt), ["sam@own.example"]);
        done = result(events, job).is_some();
        reads = events
            .iter()
            .filter(|e| matches!(e, RuntimeEvent::IdentitiesLoaded))
            .count();
        done && reads >= 2
    });

    // Removing the profile in use leaves no row of its identity behind.
    let job = rt.remove_profile(&work).unwrap();
    assert_eq!(in_use(&rt), ["sam@own.example"]);
    wait(&mut rt, job);
    assert_eq!(in_use(&rt), ["sam@own.example"]);
}

#[test]
fn removing_a_profile_unlinks_it_everywhere_and_undo_puts_it_back() {
    let dir = TempDir::new("profiles");
    let global = global_config(dir.path(), "");
    let (a, b) = (TestRepo::init(), TestRepo::init());
    let folder = slash(b.path().parent().unwrap());
    let mut rt = runtime(dir.path(), &global);
    rt.library_add(a.path());
    let (work, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[&folder]))
        .unwrap();
    wait(&mut rt, job);
    let job = rt.use_profile_as_global(&work).unwrap();
    wait(&mut rt, job);
    let key = open(&mut rt, a.path());
    let job = rt.link_profile(&key, &work).unwrap();
    wait(&mut rt, job);
    let file = profile_file(&rt.profiles_dir().unwrap(), &work);
    assert_eq!(local_includes(&global, a.path()), [slash(&file)]);

    let job = rt.remove_profile(&work).unwrap();
    let undo = wait(&mut rt, job).expect("undo data");
    assert!(rt.profiles().is_empty());
    assert!(local_includes(&global, a.path()).is_empty());
    assert!(!file.exists());
    let root = fs::read_to_string(root_file(&rt.profiles_dir().unwrap())).unwrap();
    assert!(!root.contains("work"), "{root}");
    assert_eq!(git_email(&global, a.path()), None);
    assert_eq!(git_email(&global, b.path()), None);
    assert_eq!(
        rt.remove_profile(&work).unwrap_err(),
        ProfileError::NotFound
    );

    let job = rt.undo_profiles(undo).unwrap();
    wait(&mut rt, job);
    assert_eq!(rt.profiles().len(), 1);
    assert!(rt.profiles()[0].global);
    assert_eq!(rt.profiles()[0].folders, [folder]);
    assert!(file.exists());
    assert_eq!(local_includes(&global, a.path()), [slash(&file)]);
    assert_eq!(
        git_email(&global, a.path()).as_deref(),
        Some("sam@work.example")
    );
    assert_eq!(
        git_email(&global, b.path()).as_deref(),
        Some("sam@work.example")
    );
    wait_for_email(&mut rt, &key, "sam@work.example");
}

#[test]
fn folder_overrides_are_listed_cleared_and_put_back() {
    let dir = TempDir::new("profiles");
    let global = global_config(
        dir.path(),
        "[user]\n\tname = Sam Global\n\temail = sam@global.example\n",
    );
    let folder = dir.path().join("wörk répos");
    let own = init(&global, &folder.join("own"));
    let linked = init(&global, &folder.join("linked"));
    let plain = init(&global, &folder.join("plain"));
    let outside = init(&global, &dir.path().join("elsewhere").join("own"));
    for repo in [&own, &outside] {
        runner(&global)
            .write(repo)
            .args(["config", "user.email", "sam@own.example"])
            .run()
            .unwrap();
    }
    let mut rt = runtime(dir.path(), &global);
    let (work, job) = rt
        .save_profile(&profile("Work", "sam@work.example", &[&slash(&folder)]))
        .unwrap();
    wait(&mut rt, job);
    let (home, job) = rt
        .save_profile(&profile("Home", "sam@home.example", &[]))
        .unwrap();
    wait(&mut rt, job);
    let home_file = slash(&profile_file(&rt.profiles_dir().unwrap(), &home));
    runner(&global)
        .write(&linked)
        .args(["config", "--add", "include.path", &home_file])
        .run()
        .unwrap();
    for repo in [&own, &linked, &plain, &outside] {
        rt.library_add(repo);
    }
    rt.load_identities();
    poll_until(&mut rt, |rt, _| rt.identities().is_some());

    let names = |overrides: &[FolderOverride]| -> Vec<(String, Vec<String>)> {
        overrides
            .iter()
            .map(|o| {
                let mut repos: Vec<String> = o
                    .repos
                    .iter()
                    .map(|r| r.file_name().unwrap().to_string_lossy().into_owned())
                    .collect();
                repos.sort();
                (o.folder.clone(), repos)
            })
            .collect()
    };
    assert_eq!(
        names(&rt.folder_overrides(&work)),
        [(slash(&folder), vec!["linked".to_owned(), "own".to_owned()])]
    );
    assert!(rt.folder_overrides(&home).is_empty());

    // The merged list: profiles with their links, identities in use that
    // no profile has, each Home repository's link.
    let overview = rt.profiles_overview();
    let labels: Vec<(&str, usize)> = overview
        .profiles
        .iter()
        .map(|r| (r.profile.label.as_str(), r.linked.len()))
        .collect();
    assert_eq!(labels, [("Work", 0), ("Home", 1)]);
    // The repository under Work's folder takes its name from the rule.
    let mut in_use: Vec<String> = overview
        .in_use
        .iter()
        .map(|k| format!("{} <{}>", k.name, k.email))
        .collect();
    in_use.sort_unstable();
    assert_eq!(
        in_use,
        [
            "Sam Global <sam@global.example>",
            "Sam Global <sam@own.example>",
            "Sam Work <sam@own.example>"
        ]
    );
    assert_eq!(overview.links.len(), 4);

    let job = rt
        .clear_folder_overrides(&work)
        .expect("something to clear");
    let undo = wait(&mut rt, job).expect("undo data");
    for repo in [&own, &linked, &plain] {
        assert_eq!(
            git_email(&global, repo).as_deref(),
            Some("sam@work.example")
        );
    }
    assert_eq!(
        git_email(&global, &outside).as_deref(),
        Some("sam@own.example")
    );
    poll_until(&mut rt, |rt, _| rt.folder_overrides(&work).is_empty());

    let job = rt.undo_profiles(undo).unwrap();
    wait(&mut rt, job);
    assert_eq!(git_email(&global, &own).as_deref(), Some("sam@own.example"));
    assert_eq!(
        git_email(&global, &linked).as_deref(),
        Some("sam@home.example")
    );
    assert_eq!(local_includes(&global, &linked), [home_file]);
}

#[test]
fn lists_ssh_keys_and_no_gpg_keys_without_gpg() {
    let dir = TempDir::new("profiles");
    let missing = dir.path().join("no gpg here.exe");
    let global = global_config(
        dir.path(),
        &format!("[gpg]\n\tprogram = {}\n", slash(&missing)),
    );
    let ssh = dir.path().join("ssh kéys");
    fs::create_dir_all(&ssh).unwrap();
    fs::write(
        ssh.join("id_ed25519.pub"),
        "ssh-ed25519 AAAAC3Nza sam@work.example\n",
    )
    .unwrap();
    fs::write(ssh.join("id_rsa.pub"), "ssh-rsa AAAAB3Nza\n").unwrap();
    fs::write(ssh.join("id_rsa"), "secret\n").unwrap();
    fs::write(ssh.join("notes.pub"), "not a key\n").unwrap();
    let mut rt = runtime(dir.path(), &global);
    rt.set_ssh_dir(Some(ssh.clone()));
    rt.load_signing_keys();
    let events = poll_until(&mut rt, |rt, _| rt.signing_keys().is_some());
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::SigningKeysLoaded)));
    let keys = rt.signing_keys().unwrap();
    let ssh_keys: Vec<(String, &str, &str)> = keys
        .ssh
        .iter()
        .map(|k| {
            let name = k.path.rsplit('/').next().unwrap().to_owned();
            (name, k.kind.as_str(), k.comment.as_str())
        })
        .collect();
    assert_eq!(
        ssh_keys,
        [
            (
                "id_ed25519.pub".to_owned(),
                "ssh-ed25519",
                "sam@work.example"
            ),
            ("id_rsa.pub".to_owned(), "ssh-rsa", ""),
        ]
    );
    assert!(keys.ssh[0].path.starts_with(&slash(&ssh)));
    assert!(keys.gpg.is_empty());
}

/// A repository whose global config signs with gpg that cannot run.
fn signing_repo() -> (TestRepo, TempDir, PathBuf) {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    let dir = TempDir::new("profiles");
    let missing = slash(&dir.path().join("no gpg here.exe"));
    let global = global_config(
        dir.path(),
        &format!(
            "[user]\n\tname = Sam Lee\n\temail = sam@work.example\n\tsigningkey = BOGUS0KEY\n\
             [gpg]\n\tprogram = {missing}\n[commit]\n\tgpgsign = true\n"
        ),
    );
    (repo, dir, global)
}

fn signing_runtime(dir: &Path, global: &Path, repo: &TestRepo) -> (Runtime, PathBuf) {
    let mut rt = runtime(dir, global);
    let key = open(&mut rt, repo.path());
    (rt, key)
}

#[test]
fn a_commit_or_merge_that_cannot_be_signed_commits_unsigned() {
    let (repo, dir, global) = signing_repo();
    repo.write("a.txt", "a2\n");
    let (mut rt, key) = signing_runtime(dir.path(), &global, &repo);
    let options = CommitOptions {
        unsigned: true,
        ..CommitOptions::default()
    };

    // A commit: signing fails, Commit unsigned commits.
    let job = rt.commit(&key, "Signed?\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("signing fails");
    assert_eq!(err.kind, GitErrorKind::SigningFailed, "commit: {err:?}");
    assert_eq!(repo.git(&["show", "-s", "--format=%s", "HEAD"]), "base");
    let job = rt.commit_with(&key, "Unsigned\n".into(), options);
    succeed(&mut rt, &key, job);
    assert_eq!(repo.git(&["show", "-s", "--format=%s", "HEAD"]), "Unsigned");
    assert_eq!(repo.git(&["show", "-s", "--format=%G?", "HEAD"]), "N");
    // Nothing standing: the next commit tries to sign again.
    repo.write("a.txt", "a3\n");
    settle(&mut rt, &key);
    let job = rt.commit(&key, "Signed again?\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("signing fails");
    assert_eq!(err.kind, GitErrorKind::SigningFailed, "commit again");
    repo.git(&["reset", "--quiet", "--hard"]);

    // A merge: the same, and the merge is committed.
    repo.start_conflicting_merge("c.txt");
    repo.write("c.txt", "both\n");
    repo.git(&["add", "c.txt"]);
    settle(&mut rt, &key);
    let job = rt.commit(&key, "Merge conflict\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("signing fails");
    assert_eq!(err.kind, GitErrorKind::SigningFailed, "merge: {err:?}");
    let job = rt.commit_with(&key, "Merge conflict\n".into(), options);
    succeed(&mut rt, &key, job);
    assert_eq!(
        repo.git(&["show", "-s", "--format=%s", "HEAD"]),
        "Merge conflict",
        "merge"
    );
    assert_eq!(
        repo.git(&["rev-list", "--count", "--merges", "HEAD"]),
        "1",
        "merge committed"
    );
}
