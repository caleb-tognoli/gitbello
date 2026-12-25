//! Landing a worktree (docs/UX.md, Land): what the form starts from and its
//! preview, the merge where the target is checked out or in the landing
//! worktree, what is deleted then, where it stops, and its one undo, on
//! temporary repositories with a local bare remote.

use crate::support;
use crate::unsaved_gate::type_in;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::git::GitErrorKind;
use gitbello_core::jobs::RefreshSet;
use gitbello_core::merge::{MergeMode, MergePreview};
use gitbello_core::ops::WorktreeOp;
use gitbello_core::runtime::{
    LandBlock, LandSpec, LandStop, Landed, Runtime, RuntimeEvent, UNDO_LAND_JOB_LABEL,
};
use gitbello_core::undo_order::UndoKind;
use support::rt::{finish, ok, open, outcome, poll_until, settle};
use support::{path_arg, TestRepo};

/// Checks `branch` out in a new worktree in the folder of its name.
fn worktree(repo: &TestRepo, branch: &str) -> PathBuf {
    let path = repo.sibling(branch);
    repo.git(&["worktree", "add", "--quiet", &path_arg(&path), branch]);
    path
}

fn git_in(repo: &TestRepo, dir: &Path, args: &[&str]) -> String {
    let out = repo.command_in(dir).args(args).run();
    let out = out.unwrap_or_else(|err| panic!("git {args:?} in {}: {err}", dir.display()));
    out.stdout_text().trim().to_owned()
}

/// `main` two commits on from the base of each of `branches`, which have a
/// commit with a file of their own.
fn repo_with(branches: &[&str]) -> TestRepo {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "base");
    for name in branches {
        b.switch_new(name);
        b.commit(&format!("{name}.txt"), "1\n", &format!("{name} work"));
        b.switch("main");
    }
    b.commit("main.txt", "main\n", "main work");
    b.finish();
    repo
}

/// Lands `worktree` on `target` as a merge commit and deletes the folder
/// and the branch.
fn spec(worktree: &Path, target: &str) -> LandSpec {
    LandSpec {
        worktree: worktree.to_path_buf(),
        target: target.to_owned(),
        mode: MergeMode::NoFastForward,
        message: None,
        shelve: false,
        folder: true,
        branch: true,
        remote: false,
    }
}

fn land(rt: &mut Runtime, key: &Path, spec: LandSpec) -> Landed {
    let job = rt.land(key, spec);
    if let Some(err) = finish(rt, key, job) {
        panic!("land failed: {err}");
    }
    let done = rt.repo(key).expect("open").landed(job.expect("a job"));
    done.expect("the result").clone()
}

fn preview(rt: &mut Runtime, key: &Path, worktree: &Path, target: &str) -> MergePreview {
    rt.load_land_preview(key, worktree, target)
        .expect("preview starts");
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| s.merge_preview().is_some())
    });
    let state = rt.repo(key).expect("open");
    state.merge_preview().cloned().expect("preview arrived")
}

fn undo_error(rt: &mut Runtime, key: &Path) -> String {
    let err = outcome(rt, key, |rt| rt.undo_land(key)).expect("refused");
    assert_eq!(err.kind, GitErrorKind::Stale);
    assert_eq!(err.command, UNDO_LAND_JOB_LABEL);
    err.stderr
}

/// The target checked out in the main worktree: what the form starts from,
/// the preview, a land with everything deleted and its undo, files not
/// committed, a target that moved or was pushed, and a folder that stays.
#[test]
fn lands_where_the_target_is_checked_out_and_undoes_in_one_step() {
    let names = ["feat", "dirty", "plain", "child"];
    let repo = repo_with(&names);
    let remote = repo.add_remote();
    repo.git(&["push", "--quiet", "-u", "origin", "feat"]);
    repo.git(&["branch", "--quiet", "-u", "origin/main", "plain"]);
    repo.git(&["config", "branch.child.gitbelloParent", "feat"]);
    let feat = worktree(&repo, "feat");
    let dirty = worktree(&repo, "dirty");
    let plain = worktree(&repo, "plain");
    let child = worktree(&repo, "child");
    fs::write(dirty.join("a.txt"), "edited\n").expect("write");
    fs::write(dirty.join("new.txt"), "new\n").expect("write");
    let oid = |rev: &str| repo.git(&["rev-parse", rev]);
    let has = |rev: &str| repo.try_git(&["rev-parse", "-q", "--verify", rev]).is_ok();
    let git_dir = format!("--git-dir={}", path_arg(&remote));
    let on_remote = |name: &str| {
        let full = format!("refs/heads/{name}");
        repo.try_git(&[&git_dir, "rev-parse", "-q", "--verify", &full])
            .is_ok()
    };
    let (mut rt, key) = open(&repo);
    rt.load_stacks(&key).expect("reads the stacks");
    settle(&mut rt, &key);

    // Case: what the form starts from.
    let state = rt.repo(&key).expect("open");
    let info = state.land_info(&feat).expect("feat can land");
    assert_eq!(
        (info.branch.as_str(), info.target.as_str()),
        ("feat", "main")
    );
    let pushed_copy = info.remote.map(|r| r.short_name());
    assert_eq!(pushed_copy.as_deref(), Some("origin/feat"));
    assert_eq!((info.stacked, info.changed), (1, 0), "child is on it");
    let info = state.land_info(&child).expect("child can land");
    assert_eq!(info.target, "feat", "the branch below");
    let info = state.land_info(&plain).expect("plain can land");
    assert_eq!(info.remote, None, "origin/main is not its own");
    assert_eq!(state.land_info(repo.path()), Err(LandBlock::NotLinked));

    // Case: the preview into a branch that is not HEAD's, with the local
    // changes of the worktree it runs in.
    let p = preview(&mut rt, &key, &child, "feat");
    assert_eq!(
        (p.target.as_str(), p.into.as_str()),
        ("refs/heads/child", "feat")
    );
    assert_eq!((p.commit_count, p.conflicts.len()), (1, 0));
    assert_eq!(p.message, "Merge branch 'child' into feat");
    assert_eq!(p.files, [PathBuf::from("child.txt")]);
    repo.write("feat.txt", "in the way\n");
    let p = preview(&mut rt, &key, &feat, "main");
    assert_eq!(p.overlap, [PathBuf::from("feat.txt")]);

    // Case: refused by git, so nothing changed.
    let before = oid("main");
    let err = outcome(&mut rt, &key, |rt| rt.land(&key, spec(&feat, "main")));
    assert_eq!(err.expect("refused").kind, GitErrorKind::LocalChanges);
    assert!(feat.exists() && oid("main") == before, "refused");
    fs::remove_file(repo.path().join("feat.txt")).expect("remove");

    // Case: everything goes, and comes back but for the folder.
    let tip = oid("feat");
    let all = LandSpec {
        remote: true,
        ..spec(&feat, "main")
    };
    let done = land(&mut rt, &key, all);
    assert_eq!((done.stopped, done.cleaned.failed.len()), (None, 0));
    assert_eq!(oid("main^2"), tip, "a merge commit");
    assert!(!feat.exists() && !has("refs/heads/feat") && !on_remote("feat"));
    let newest = rt.repo(&key).expect("open").newest_undo();
    assert_eq!(newest, Some(UndoKind::Land));
    ok(&mut rt, &key, |rt| rt.undo_land(&key));
    assert_eq!((oid("main"), oid("feat")), (before.clone(), tip));
    assert!(on_remote("feat") && !feat.exists(), "undone");
    assert!(!repo.path().join("feat.txt").exists(), "its files too");
    let upstream = repo.git(&["rev-parse", "--abbrev-ref", "feat@{upstream}"]);
    assert_eq!(upstream, "origin/feat");
    assert_eq!(rt.repo(&key).expect("open").newest_undo(), None);

    // Case: files not committed go on a shelf, which an undo leaves.
    let done = land(&mut rt, &key, spec(&dirty, "main"));
    assert_eq!(done.cleaned.failed.len(), 0, "{:?}", done.cleaned.failed);
    assert!(!dirty.exists());
    let shelf = rt.deleted_worktree_shelf(&dirty).expect("a shelf");
    assert_eq!(shelf.files, 2);
    ok(&mut rt, &key, |rt| rt.undo_land(&key));
    assert_eq!(repo.git(&["stash", "list"]).lines().count(), 1, "stays");

    // Case: the folder kept, its branch with it; the undo refuses once the
    // target was pushed, then once it moved.
    let kept = LandSpec {
        folder: false,
        ..spec(&plain, "main")
    };
    land(&mut rt, &key, kept);
    assert!(plain.exists() && has("refs/heads/plain"), "kept");
    repo.git(&["push", "--quiet", "origin", "main"]);
    settle(&mut rt, &key);
    assert!(undo_error(&mut rt, &key).contains("'main' was pushed since"));
    let next = repo.commit("next.txt", "next\n", "next");
    settle(&mut rt, &key);
    assert!(undo_error(&mut rt, &key).contains("'main' moved since"));
    assert_eq!(oid("main"), next, "refused: untouched");

    // Case: no branch checked out.
    git_in(&repo, &plain, &["switch", "--quiet", "--detach"]);
    ok(&mut rt, &key, |rt| {
        let op = WorktreeOp::Lock {
            path: plain.clone(),
            reason: String::new(),
        };
        rt.worktree_op(&key, op)
    });
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.land_info(&plain), Err(LandBlock::Detached));

    // Case: unsaved edits in the folder.
    let there = rt.open(&child);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&there).is_some_and(|s| s.status().is_some())
    });
    fs::write(child.join("a.txt"), "changed\n").expect("write");
    settle(&mut rt, &there);
    type_in(&mut rt, &there, "a.txt");
    assert_eq!(rt.land(&key, spec(&child, "main")), None, "unsaved");
    let told = |e: &RuntimeEvent| matches!(e, RuntimeEvent::UnsavedInTheWay { .. });
    assert!(rt.poll().iter().any(told));
}

/// The target checked out nowhere: the landing worktree switches to it, with
/// its files; the folder deleted or kept, and both undone.
#[test]
fn lands_in_its_own_worktree_when_none_has_the_target() {
    let repo = repo_with(&["one", "two"]);
    repo.git(&["branch", "--quiet", "develop", "main"]);
    let one = worktree(&repo, "one");
    let two = worktree(&repo, "two");
    let oid = |rev: &str| repo.git(&["rev-parse", rev]);
    let has = |rev: &str| repo.try_git(&["rev-parse", "-q", "--verify", rev]).is_ok();
    let on = |dir: &Path| git_in(&repo, dir, &["branch", "--show-current"]);
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    let start = oid("develop");

    // Case: deleted with its folder.
    let done = land(&mut rt, &key, spec(&one, "develop"));
    assert_eq!(done.site.file_name(), one.file_name(), "in its own folder");
    assert!(!one.exists() && !has("refs/heads/one"));
    assert_ne!(oid("develop"), start);
    ok(&mut rt, &key, |rt| rt.undo_land(&key));
    assert_eq!(oid("develop"), start);
    assert!(has("refs/heads/one"));

    // Case: kept, with a file not committed: it stays on the target, and
    // the undo switches it back.
    fs::write(two.join("a.txt"), "edited\n").expect("write");
    let p = preview(&mut rt, &key, &two, "develop");
    assert_eq!(p.overlap, [PathBuf::from("a.txt")], "all of its files");
    let kept = LandSpec {
        shelve: true,
        folder: false,
        ..spec(&two, "develop")
    };
    land(&mut rt, &key, kept);
    let edited = || fs::read_to_string(two.join("a.txt")).expect("read");
    assert_eq!((on(&two).as_str(), edited().trim()), ("develop", "edited"));
    assert_eq!(repo.git(&["stash", "list"]), "", "restored");
    ok(&mut rt, &key, |rt| rt.undo_land(&key));
    assert_eq!((on(&two).as_str(), edited().trim()), ("two", "edited"));
    assert_eq!(oid("develop"), start);
}

/// The merges that stop with nothing deleted: a squash, whose commit offers
/// the branch, and a conflict.
#[test]
fn stops_at_a_squash_and_at_a_conflict() {
    let repo = repo_with(&["squashed", "clash"]);
    repo.git(&["branch", "--quiet", "develop", "main"]);
    let squashed = worktree(&repo, "squashed");
    let clash = worktree(&repo, "clash");
    fs::write(clash.join("a.txt"), "theirs\n").expect("write");
    git_in(&repo, &clash, &["commit", "-qam", "theirs"]);
    repo.commit("a.txt", "ours\n", "ours");
    let holder = worktree(&repo, "develop");
    let has = |rev: &str| repo.try_git(&["rev-parse", "-q", "--verify", rev]).is_ok();
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);

    // Case: a squash stops staged with nothing deleted; its commit offers
    // the branch, on a target that is not the default branch too.
    let squash = LandSpec {
        mode: MergeMode::Squash,
        ..spec(&squashed, "develop")
    };
    let done = land(&mut rt, &key, squash);
    assert_eq!(done.stopped, Some(LandStop::Squash));
    assert!(squashed.exists() && done.undo.is_none());
    assert_eq!(
        git_in(&repo, &holder, &["diff", "--cached", "--name-only"]),
        "squashed.txt"
    );
    let there = rt.open(&holder);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&there).is_some_and(|s| s.refs().is_some())
    });
    git_in(&repo, &holder, &["commit", "-qm", "squashed work"]);
    rt.refresh(&there, RefreshSet::all());
    let offered = |rt: &Runtime| rt.merged_branch(&there).map(|m| (m.branch, m.into));
    poll_until(&mut rt, |rt, _| offered(rt).is_some());
    let expected = ("squashed".to_owned(), "develop".to_owned());
    assert_eq!(offered(&rt), Some(expected));

    // Case: a conflict stops with the merge in progress and nothing deleted;
    // landing there again is refused.
    let done = land(&mut rt, &key, spec(&clash, "main"));
    assert_eq!(done.stopped, Some(LandStop::Conflict));
    assert!(clash.exists() && has("refs/heads/clash") && has("MERGE_HEAD"));
    let err = outcome(&mut rt, &key, |rt| rt.land(&key, spec(&squashed, "main")));
    assert!(err.expect("refused").stderr.contains("is in progress"));
}
