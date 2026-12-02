//! Trust this folder: a repository git refuses for its owner
//! (`safe.directory`). git's `GIT_TEST_ASSUME_DIFFERENT_OWNER` makes it
//! refuse the fixture as if another account owned it; the global config is
//! the fixture's.

use crate::support;

use gitbello_core::config::Config;
use gitbello_core::git::GitErrorKind;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{poll_until, result};
use support::TestRepo;

/// A runtime on which git refuses every repository until it is trusted.
fn untrusting_runtime(repo: &TestRepo) -> Runtime {
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let runner = repo
        .app_runner()
        .with_env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1");
    Runtime::with_runner(config, None, runner)
}

fn safe_directories(repo: &TestRepo) -> Vec<String> {
    repo.try_git(&["config", "--global", "--get-all", "safe.directory"])
        .map(|out| out.stdout_text().lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

#[test]
fn trusting_a_refused_folder_opens_it_and_reads_its_summary() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let mut rt = untrusting_runtime(&repo);
    rt.library_add(repo.path());
    rt.load_summaries(&[repo.path().to_path_buf()]);
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.open_error().is_some()) && rt.summary(repo.path()).is_some()
    });
    let error = rt.repo(&key).unwrap().open_error().unwrap().clone();
    assert_eq!(error.kind, GitErrorKind::UnsafeRepository);
    assert!(error.safe_directory().is_some());
    let summary_error = rt.summary(repo.path()).unwrap().error.clone();
    assert_eq!(
        summary_error.map(|e| e.kind),
        Some(GitErrorKind::UnsafeRepository)
    );

    let job = rt.trust_folder(repo.path());
    let events = poll_until(&mut rt, |rt, events| {
        result(events, job).is_some()
            && rt.repo(&key).is_some_and(|s| s.status().is_some())
            && rt.summary(repo.path()).is_some_and(|s| s.error.is_none())
    });
    assert_eq!(result(&events, job), Some(None));
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::Opened { repo } if *repo == key)));
    assert_eq!(rt.repo(&key).unwrap().open_error(), None);
    let trusted = safe_directories(&repo);
    assert_eq!(trusted.len(), 1, "{trusted:?}");
    assert_eq!(
        rt.summary(repo.path()).unwrap().branch.as_deref(),
        Some("main")
    );
}

#[test]
fn trusting_a_folder_git_accepts_adds_nothing() {
    let repo = TestRepo::init();
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let job = rt.trust_folder(repo.path());
    let events = poll_until(&mut rt, |_, events| result(events, job).is_some());
    assert_eq!(result(&events, job), Some(None));
    assert!(safe_directories(&repo).is_empty());
}

#[test]
fn trusting_a_folder_that_is_no_repository_fails() {
    let repo = TestRepo::init();
    let mut rt = untrusting_runtime(&repo);
    let job = rt.trust_folder(&repo.non_repo_dir());
    let events = poll_until(&mut rt, |_, events| result(events, job).is_some());
    let error = result(&events, job).flatten().map(|e| e.kind);
    assert_eq!(error, Some(GitErrorKind::NotARepository));
    assert!(safe_directories(&repo).is_empty());
}
