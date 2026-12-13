//! What the commit box starts with and how a commit gets past hooks: the
//! commit message template (`commit.template`), a hook's rejection named as
//! one, and committing again without hooks, on real temporary repositories.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::backend::CommitOptions;
use gitbello_core::commit_message::TEMPLATE_LIMIT;
use gitbello_core::git::GitErrorKind;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{finish, open, poll_until, succeed};
use support::TestRepo;

fn hook(dir: &Path, name: &str, script: &str) {
    fs::create_dir_all(dir).expect("hooks dir");
    fs::write(dir.join(name), format!("#!/bin/sh\n{script}\n")).expect("hook");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).expect("chmod");
    }
}

fn subject(repo: &TestRepo) -> String {
    repo.git(&["show", "-s", "--format=%s", "HEAD"])
}

fn template(rt: &mut Runtime, key: &Path) -> Option<String> {
    let job = rt.load_commit_template(key);
    assert!(job.is_some(), "the read starts");
    let events = poll_until(rt, |_, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::CommitTemplate { .. }))
    });
    events.into_iter().find_map(|e| match e {
        RuntimeEvent::CommitTemplate { template, .. } => Some(template),
        _ => None,
    })?
}

#[test]
fn a_rejecting_hook_is_named_and_skipping_hooks_commits() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.write("a.txt", "a2\n");
    hook(
        &repo.path().join(".git/hooks"),
        "pre-commit",
        "echo 'lint failed' >&2\nexit 1",
    );
    let (mut rt, key) = open(&repo);
    let job = rt.commit(&key, "Blocked\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("the hook rejects it");
    assert_eq!(err.kind, GitErrorKind::HookRejected, "{err:?}");
    assert!(err.stderr.contains("lint failed"), "{err:?}");
    assert_eq!(subject(&repo), "base");

    let options = CommitOptions {
        amend: false,
        skip_hooks: true,
        ..CommitOptions::default()
    };
    let job = rt.commit_with(&key, "Past the hook\n".into(), options);
    succeed(&mut rt, &key, job);
    assert_eq!(subject(&repo), "Past the hook");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn commit_msg_hooks_under_core_hooks_path_and_amend() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.commit("a.txt", "b\n", "last");
    repo.git(&["config", "core.hooksPath", "team-hooks"]);
    hook(
        &repo.path().join("team-hooks"),
        "commit-msg",
        "echo 'needs a ticket' >&2\nexit 1",
    );
    let (mut rt, key) = open(&repo);
    let job = rt.begin_amend(&key, &repo.head());
    succeed(&mut rt, &key, job);
    let job = rt.commit(&key, "Reworded\n".into(), true);
    let err = finish(&mut rt, &key, job).expect("the hook rejects it");
    assert_eq!(err.kind, GitErrorKind::HookRejected, "{err:?}");
    assert_eq!(subject(&repo), "last");

    let options = CommitOptions {
        amend: true,
        skip_hooks: true,
        ..CommitOptions::default()
    };
    let job = rt.commit_with(&key, "Reworded\n".into(), options);
    succeed(&mut rt, &key, job);
    assert_eq!(subject(&repo), "Reworded");
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn failures_git_explains_are_not_hook_rejections() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.write("a.txt", "a2\n");
    hook(&repo.path().join(".git/hooks"), "pre-commit", "exit 0");
    let (mut rt, key) = open(&repo);
    // The branch can't be moved: git says so itself, after the hook passed.
    let lock = repo.path().join(".git/refs/heads/main.lock");
    fs::write(&lock, "").expect("lock");
    let job = rt.commit(&key, "Locked\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("the ref is locked");
    assert_ne!(err.kind, GitErrorKind::HookRejected, "{err:?}");
    fs::remove_file(&lock).expect("unlock");

    // No hook installed: a failure is never a hook's.
    fs::remove_file(repo.path().join(".git/hooks/pre-commit")).expect("hook");
    fs::write(&lock, "").expect("lock");
    let job = rt.commit(&key, "Locked\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("the ref is locked");
    assert_ne!(err.kind, GitErrorKind::HookRejected, "{err:?}");
}

#[test]
fn the_template_without_comments() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    let (mut rt, key) = open(&repo);
    assert_eq!(template(&mut rt, &key), None, "unset");

    repo.write(
        "tmpl.txt",
        "; Summary: TICKET-123 what changed\n\nWhy:\n\n; trailers\nRefs: \n",
    );
    repo.git(&["config", "commit.template", "tmpl.txt"]);
    repo.git(&["config", "core.commentChar", ";"]);
    assert_eq!(
        template(&mut rt, &key).as_deref(),
        Some("Why:\n\nRefs:"),
        "relative to the worktree, with its comment character"
    );

    repo.write("tmpl.txt", "# only comments\n");
    repo.git(&["config", "--unset", "core.commentChar"]);
    assert_eq!(template(&mut rt, &key), None, "only comments");

    repo.write("tmpl.txt", &"x".repeat(TEMPLATE_LIMIT + 1));
    assert_eq!(template(&mut rt, &key), None, "too large");

    repo.git(&["config", "commit.template", "missing.txt"]);
    assert_eq!(template(&mut rt, &key), None, "missing file");
}

/// A merge stopped on a conflict, then a cherry-pick: once resolved, a
/// rejecting hook is named as one on the commit that finishes each, and
/// skipping hooks commits it.
#[test]
fn skipping_hooks_finishes_a_merge_and_a_cherry_pick() {
    use gitbello_core::merge::{FileChoice, MergeMode};
    use gitbello_core::repo::Operation;
    use support::rt::{ok, outcome, settle};

    let repo = TestRepo::init();
    repo.commit("f.txt", "base\n", "base");
    repo.branch("other");
    repo.commit("f.txt", "ours\n", "ours");
    repo.checkout("other");
    let theirs = repo.commit("f.txt", "theirs\n", "theirs");
    repo.checkout("main");
    hook(
        &repo.path().join(".git/hooks"),
        "pre-commit",
        "echo 'lint failed' >&2\nexit 1",
    );
    let (mut rt, key) = open(&repo);
    let skip = CommitOptions {
        amend: false,
        skip_hooks: true,
        ..CommitOptions::default()
    };
    for operation in [Operation::Merge, Operation::CherryPick] {
        outcome(&mut rt, &key, |rt| match operation {
            Operation::Merge => rt.merge(&key, "other", MergeMode::NoFastForward, None, false),
            _ => rt.cherry_pick(&key, vec![theirs.clone()], false, false),
        })
        .expect("conflict");
        ok(&mut rt, &key, |rt| {
            rt.resolve_file(&key, Path::new("f.txt"), FileChoice::Theirs)
        });
        settle(&mut rt, &key);
        assert_eq!(rt.repo(&key).unwrap().operation(), Some(operation));
        let job = rt.commit(&key, "Finish\n".into(), false);
        let err = finish(&mut rt, &key, job).expect("the hook rejects it");
        assert_eq!(
            err.kind,
            GitErrorKind::HookRejected,
            "{operation:?}: {err:?}"
        );
        assert!(err.stderr.contains("lint failed"), "{err:?}");
        let job = rt.commit_with(&key, "Finish\n".into(), skip);
        assert!(
            finish(&mut rt, &key, job).is_none(),
            "{operation:?} commits"
        );
        assert_eq!(subject(&repo), "Finish");
        assert_eq!(rt.repo(&key).unwrap().operation(), None);
        repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
        settle(&mut rt, &key);
    }
}
