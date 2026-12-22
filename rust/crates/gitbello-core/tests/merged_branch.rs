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

/// Merges into a `main` that moved on: not into another branch, then a
/// merge commit (gitbello's, then git's), a deleted branch and a squash.
#[test]
fn merges_squashes_and_deletes_name_the_branch_or_stop() {
    let repo = repo(false);
    let main_work = repo.head();
    let feat = repo.git(&["rev-parse", "feat"]);
    let (mut rt, key) = open(&repo);

    // Case: only merges into the default branch count.
    repo.git(&["switch", "-q", "-c", "topic"]);
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::NoFastForward, None, false)
    });
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), None, "into topic");
    repo.git(&["switch", "-q", "main"]);
    settle(&mut rt, &key);

    // Case: a merge commit names its branch until the next commit.
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::NoFastForward, None, false)
    });
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), merged("feat", false), "merge");
    let next = repo.commit("b.txt", "b\n", "after the merge");
    settle(&mut rt, &key);
    wait_head(&mut rt, &key, Some(&next));
    assert_eq!(rt.merged_branch(&key), None, "next commit");

    // Case: a merge made outside gitbello counts too, until the branch
    // is deleted.
    repo.git(&["reset", "-q", "--hard", &main_work]);
    let merge = repo.merge("feat", "Merge feat");
    settle(&mut rt, &key);
    wait_head(&mut rt, &key, Some(&merge));
    assert_eq!(rt.merged_branch(&key), merged("feat", false), "outside");
    repo.git(&["branch", "-q", "-D", "feat"]);
    settle(&mut rt, &key);
    assert_eq!(rt.merged_branch(&key), None, "deleted");

    // Case: a squash names its branch once committed.
    repo.git(&["branch", "-q", "feat", &feat]);
    repo.git(&["reset", "-q", "--hard", &main_work]);
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Squash, None, false)
    });
    wait_head(&mut rt, &key, Some(&main_work));
    assert_eq!(
        rt.merged_branch(&key),
        None,
        "squash: nothing committed yet"
    );
    repo.git(&["commit", "-q", "-m", "Squashed feat"]);
    settle(&mut rt, &key);
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), merged("feat", false), "squash");
}

/// Fast-forwards: one names its branch; one to a pushed branch does until
/// `main` is pushed.
#[test]
fn a_fast_forward_names_its_branch_until_main_is_pushed() {
    let repo = repo(true);
    let base = repo.head();
    let (mut rt, key) = open(&repo);

    // Case: a fast-forward names its branch.
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::Default, None, false)
    });
    wait_head(&mut rt, &key, Some(&repo.head()));
    assert_eq!(rt.merged_branch(&key), merged("feat", true), "fast-forward");

    // Case: to a pushed branch: HEAD is on origin/feat, nothing to undo,
    // but the branch is offered until main is pushed.
    repo.git(&["reset", "-q", "--hard", &base]);
    repo.add_remote();
    repo.git(&["push", "-q", "-u", "origin", "feat"]);
    settle(&mut rt, &key);
    ok(&mut rt, &key, |rt| {
        rt.merge(&key, "feat", MergeMode::FastForwardOnly, None, false)
    });
    // HEAD's info (whether it is pushed) follows the merge.
    poll_until(&mut rt, |rt, _| {
        rt.merged_branch(&key) == merged("feat", true)
            && rt.repo(&key).unwrap().undoable_commit().is_none()
    });
    repo.git(&["push", "-q", "origin", "main"]);
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| rt.merged_branch(&key).is_none());
}
