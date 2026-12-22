//! What the commit box starts with and how a commit gets past hooks: the
//! commit message template (`commit.template`), a hook's rejection named as
//! one, and committing again without hooks; signing commits off and empty
//! commits, on real temporary repositories.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::backend::CommitOptions;
use gitbello_core::commit_message::TEMPLATE_LIMIT;
use gitbello_core::git::GitErrorKind;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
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

/// Refreshes the status until it lists `count` changes.
fn wait_changes(rt: &mut Runtime, key: &Path, count: usize) {
    rt.refresh(key, RefreshSet::EMPTY.with(RefreshKind::Status));
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.status())
            .is_some_and(|st| st.changes.len() == count)
    });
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

/// One repository through the commit box: the template, a rejecting
/// pre-commit hook and committing without hooks, failures git explains,
/// then a commit-msg hook under `core.hooksPath` on an amend.
#[test]
fn the_template_hook_rejections_and_skipping_hooks() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    let (mut rt, key) = open(&repo);

    // The template, without comments.
    assert_eq!(template(&mut rt, &key), None, "unset");
    // Ignored, so the commits below never stage it.
    fs::write(repo.path().join(".git/info/exclude"), "tmpl.txt\n").expect("exclude");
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
    fs::remove_file(repo.path().join("tmpl.txt")).expect("remove");
    repo.git(&["config", "--unset", "commit.template"]);

    // A rejecting hook is named; skipping hooks commits.
    repo.write("a.txt", "a2\n");
    wait_changes(&mut rt, &key, 1);
    let hooks = repo.path().join(".git/hooks");
    hook(&hooks, "pre-commit", "echo 'lint failed' >&2\nexit 1");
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

    // Failures git explains are not hook rejections: the branch can't be
    // moved, and git says so itself after the hook passed.
    repo.write("a.txt", "a3\n");
    wait_changes(&mut rt, &key, 1);
    hook(&hooks, "pre-commit", "exit 0");
    let lock = repo.path().join(".git/refs/heads/main.lock");
    fs::write(&lock, "").expect("lock");
    let job = rt.commit(&key, "Locked\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("the ref is locked");
    assert_ne!(err.kind, GitErrorKind::HookRejected, "{err:?}");
    fs::remove_file(&lock).expect("unlock");
    // No hook installed: a failure is never a hook's.
    fs::remove_file(hooks.join("pre-commit")).expect("hook");
    fs::write(&lock, "").expect("lock");
    let job = rt.commit(&key, "Locked\n".into(), false);
    let err = finish(&mut rt, &key, job).expect("the ref is locked");
    assert_ne!(err.kind, GitErrorKind::HookRejected, "{err:?}");
    fs::remove_file(&lock).expect("unlock");
    repo.git(&["checkout", "--", "a.txt"]);

    // A commit-msg hook under core.hooksPath rejects an amend; skipping
    // hooks amends.
    repo.git(&["config", "core.hooksPath", "team-hooks"]);
    hook(
        &repo.path().join("team-hooks"),
        "commit-msg",
        "echo 'needs a ticket' >&2\nexit 1",
    );
    let job = rt.begin_amend(&key, &repo.head());
    succeed(&mut rt, &key, job);
    let job = rt.commit(&key, "Reworded\n".into(), true);
    let err = finish(&mut rt, &key, job).expect("the hook rejects it");
    assert_eq!(err.kind, GitErrorKind::HookRejected, "{err:?}");
    assert_eq!(subject(&repo), "Past the hook");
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

/// HEAD's `Signed-off-by` lines.
fn sign_offs(repo: &TestRepo) -> Vec<String> {
    repo.git(&[
        "show",
        "-s",
        "--format=%(trailers:key=Signed-off-by,valueonly)",
        "HEAD",
    ])
    .lines()
    .filter(|l| !l.is_empty())
    .map(str::to_owned)
    .collect()
}

/// Sign off, kept per repository and shared by its worktrees: a commit, an
/// amend of a signed-off one (still one line), the commit that finishes a
/// merge; and Commit empty, refused while something is ticked, amending or
/// finishing a merge.
#[test]
fn signs_off_every_commit_and_commits_empty() {
    use gitbello_core::merge::{FileChoice, MergeMode};
    use support::rt::{ok, outcome, settle};

    let repo = TestRepo::init();
    repo.commit("f.txt", "base\n", "base");
    repo.branch("other");
    let linked = repo.add_worktree("task", "task");
    let me = format!(
        "{} <{}>",
        repo.git(&["show", "-s", "--format=%cn", "HEAD"]),
        repo.git(&["show", "-s", "--format=%ce", "HEAD"])
    );
    let (mut rt, key) = open(&repo);

    // Off until it is turned on, for every worktree of the repository.
    repo.write("f.txt", "one\n");
    wait_changes(&mut rt, &key, 1);
    let job = rt.commit(&key, "One\n".into(), false);
    succeed(&mut rt, &key, job);
    assert!(sign_offs(&repo).is_empty());
    assert!(rt.set_sign_off(&key, true));
    assert!(!rt.set_sign_off(&key, true), "already on");
    let sibling = rt.open(&linked);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&sibling).is_some_and(|s| s.is_ready())
    });
    assert!(rt.sign_off(&sibling), "shared by the worktrees");

    // An amend adds the line to a commit made without it; again, still once.
    for subject in ["One, signed", "One, again"] {
        let job = rt.begin_amend(&key, &repo.head());
        succeed(&mut rt, &key, job);
        settle(&mut rt, &key);
        let message = repo.git(&["show", "-s", "--format=%b", "HEAD"]);
        let job = rt.commit(&key, format!("{subject}\n\n{message}\n"), true);
        succeed(&mut rt, &key, job);
        assert_eq!(self::subject(&repo), subject);
        assert_eq!(sign_offs(&repo), [me.as_str()], "{subject}");
    }

    // An empty commit: refused with a ticked file, which it leaves alone
    // once unticked.
    let empty = CommitOptions {
        empty: true,
        ..CommitOptions::default()
    };
    let why = |rt: &Runtime| rt.repo(&key).expect("open").commit_empty_block_reason();
    repo.write("f.txt", "two\n");
    wait_changes(&mut rt, &key, 1);
    assert_eq!(why(&rt), Some("Untick every file first"));
    assert!(rt.commit_with(&key, "Empty\n".into(), empty).is_none());
    assert!(rt.pick_all(&key, false));
    assert_eq!(why(&rt), None);
    assert!(rt.commit(&key, "Not empty\n".into(), false).is_none());
    let job = rt.commit_with(&key, "Empty\n".into(), empty);
    succeed(&mut rt, &key, job);
    assert_eq!(subject(&repo), "Empty");
    assert_eq!(repo.git(&["diff", "--name-only", "HEAD~1", "HEAD"]), "");
    assert_eq!(sign_offs(&repo), [me.as_str()]);
    assert_eq!(repo.git(&["diff", "--name-only"]), "f.txt");
    let job = rt.begin_amend(&key, &repo.head());
    succeed(&mut rt, &key, job);
    assert_eq!(why(&rt), Some("Finish or cancel amend first"));
    rt.cancel_amend(&key);
    repo.git(&["checkout", "--", "f.txt"]);
    settle(&mut rt, &key);

    // A merge that stopped on a conflict: its commit is signed off.
    repo.checkout("other");
    repo.commit("f.txt", "theirs\n", "theirs");
    repo.checkout("main");
    settle(&mut rt, &key);
    outcome(&mut rt, &key, |rt| {
        rt.merge(&key, "other", MergeMode::NoFastForward, None, false)
    })
    .expect("conflict");
    ok(&mut rt, &key, |rt| {
        rt.resolve_file(&key, Path::new("f.txt"), FileChoice::Theirs)
    });
    settle(&mut rt, &key);
    assert_eq!(why(&rt), Some("Commit the merge first"));
    let job = rt.commit(&key, "Merge other\n".into(), false);
    succeed(&mut rt, &key, job);
    assert_eq!(sign_offs(&repo), [me.as_str()]);
    assert_eq!(repo.git(&["rev-list", "--count", "--merges", "HEAD"]), "1");
}
