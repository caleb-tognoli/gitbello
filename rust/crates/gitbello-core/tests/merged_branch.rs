//! The branch a merge into the default branch just brought in
//! (`Runtime::merged_branch`), which the undo strip offers to delete: after
//! a merge commit (gitbello's or git's), a squash commit and a fast-forward,
//! and not into another branch, after another commit or after a push.

use crate::support;

use std::path::Path;

use gitbello_core::merge::MergeMode;
use gitbello_core::runtime::{MergedBranch, Runtime};
use support::rt::{ok, open, poll_until, settle};
use support::TestRepo;

/// `main` with `feat` one commit ahead of it (with a file of its own), and
/// `main` moved on too unless `ff`. Leaves `main` checked out.
fn repo(ff: bool) -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.branch("feat");
    repo.checkout("feat");
    repo.commit("feat.txt", "feat\n", "feat work");
    repo.checkout("main");
    if !ff {
        repo.commit("main.txt", "main\n", "main work");
    }
    repo
}

fn merged(branch: &str, fast_forward: bool) -> Option<MergedBranch> {
    Some(MergedBranch {
        branch: branch.to_owned(),
        into: "main".to_owned(),
        fast_forward,
    })
}

/// Waits until the undo strip's commit is HEAD (or there is none, `None`),
/// so `merged_branch` reads the state after the last change.
fn wait_head(rt: &mut Runtime, key: &Path, head: Option<&str>) {
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .map(|s| s.undoable_commit().map(|c| c.oid.clone()))
            .is_some_and(|oid| oid.as_deref() == head)
    });
}

#[test]
fn a_merge_commit_names_its_branch_until_the_next_commit() {
    let repo = repo(false);
    let (mut rt, key) = open(&repo);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::NoFastForward, None, false)
    });
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), merged("feat", false));

    let next = repo.commit("b.txt", "b\n", "after the merge");
    settle(&mut rt, &key);
    wait_head(&mut rt, &key, Some(&next));
    assert_eq!(rt.merged_branch(&key), None);
}

#[test]
fn a_merge_made_outside_gitbello_counts_too() {
    let repo = repo(false);
    let (mut rt, key) = open(&repo);
    let merge = repo.merge("feat", "Merge feat");
    settle(&mut rt, &key);
    wait_head(&mut rt, &key, Some(&merge));
    assert_eq!(rt.merged_branch(&key), merged("feat", false));
}

#[test]
fn a_squash_names_its_branch_once_committed() {
    let repo = repo(false);
    let (mut rt, key) = open(&repo);
    let before = repo.head();
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Squash, None, false)
    });
    wait_head(&mut rt, &key, Some(&before));
    assert_eq!(rt.merged_branch(&key), None, "nothing is committed yet");

    repo.git(&["commit", "-q", "-m", "Squashed feat"]);
    settle(&mut rt, &key);
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), merged("feat", false));
}

#[test]
fn a_fast_forward_names_its_branch() {
    let repo = repo(true);
    let (mut rt, key) = open(&repo);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Default, None, false)
    });
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), merged("feat", true));
}

#[test]
fn a_fast_forward_to_a_pushed_branch_until_main_is_pushed() {
    let repo = repo(true);
    repo.add_remote();
    repo.git(&["push", "-q", "-u", "origin", "feat"]);
    let (mut rt, key) = open(&repo);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::FastForwardOnly, None, false)
    });
    // HEAD is on origin/feat: nothing to undo, but the branch is offered.
    poll_until(&mut rt, |rt, _| {
        rt.merged_branch(&key) == merged("feat", true)
    });
    assert!(rt.repo(&key).unwrap().undoable_commit().is_none());

    repo.git(&["push", "-q", "origin", "main"]);
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| rt.merged_branch(&key).is_none());
}

#[test]
fn only_merges_into_the_default_branch() {
    let repo = repo(false);
    repo.git(&["switch", "-q", "-c", "topic"]);
    let (mut rt, key) = open(&repo);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::NoFastForward, None, false)
    });
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), None);
}

#[test]
fn a_deleted_branch_is_no_longer_offered() {
    let repo = repo(false);
    let (mut rt, key) = open(&repo);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::NoFastForward, None, false)
    });
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert!(rt.merged_branch(&key).is_some());
    repo.git(&["branch", "-q", "-D", "feat"]);
    settle(&mut rt, &key);
    assert_eq!(rt.merged_branch(&key), None);
}
