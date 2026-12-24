//! Deleting branches with their remote branch and worktree, what the delete
//! dialog is told first, undo, deleting remote branches and tags on the
//! remote, and cleanup with remote branches, on temporary repositories with
//! a local bare remote.

use crate::support;

use std::path::Path;

use gitbello_core::git::GitErrorKind;
use gitbello_core::runtime::{
    BranchDelete, BranchDeleteInfo, JobState, RemoteBranch, Runtime, RuntimeEvent, WorktreeRemoval,
};
use support::rt::{finish, ok, open, poll_until, result};
use support::{path_arg, TestRepo};

fn has_ref(rt: &Runtime, key: &Path, name: &str) -> bool {
    rt.repo(key)
        .and_then(|s| s.refs())
        .is_some_and(|refs| refs.iter().any(|r| r.name == name))
}

/// Whether the bare `remote` has branch `name`.
fn remote_has(repo: &TestRepo, remote: &Path, name: &str) -> Option<String> {
    let git_dir = format!("--git-dir={}", path_arg(remote));
    repo.try_git(&[
        &git_dir,
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("refs/heads/{name}"),
    ])
    .ok()
    .map(|out| out.stdout_text().trim().to_owned())
    .filter(|oid| !oid.is_empty())
}

fn origin(branch: &str) -> RemoteBranch {
    RemoteBranch {
        remote: "origin".into(),
        branch: branch.into(),
    }
}

/// `main` pushed to `origin`, and `topic` with one commit of its own,
/// pushed with its upstream, plus one more commit not pushed.
fn repo_with_topic() -> (TestRepo, std::path::PathBuf, String) {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let remote = repo.add_remote();
    let mut b = repo.build();
    b.switch_new("topic");
    let pushed = b.commit("t.txt", "1\n", "topic 1");
    let built = b.finish();
    let pushed = built.oid(pushed);
    repo.git(&["push", "--quiet", "-u", "origin", "topic"]);
    let mut b = repo.build();
    b.commit("t.txt", "2\n", "topic 2");
    b.switch("main");
    b.finish();
    (repo, remote, pushed)
}

fn load_info(rt: &mut Runtime, key: &Path, branch: &str) -> BranchDeleteInfo {
    let job = rt.load_branch_delete_info(key, branch).expect("info job");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::BranchDeleteInfoLoaded { job: j, .. } if *j == job))
    });
    rt.repo(key)
        .and_then(|s| s.branch_delete_info())
        .cloned()
        .expect("the info")
}

/// Deletes `branch` with its remote branch on `origin`.
fn both(branch: &str) -> BranchDelete {
    BranchDelete {
        branch: Some(branch.into()),
        remote: Some(origin(branch)),
        worktree: None,
    }
}

/// `topic` deleted with its remote branch and undone; its remote branch
/// alone and undone; a remote that lost it already; tags on the remote;
/// and a remote delete that fails, keeping the local branch.
#[test]
fn deletes_branches_remote_branches_and_tags_and_undoes() {
    let (repo, remote, pushed) = repo_with_topic();
    let local = repo.git(&["rev-parse", "topic"]);
    let (mut rt, key) = open(&repo);

    // Case: local and remote. Not merged anywhere: deleted all the same
    // (the dialog said so).
    ok(&mut rt, &key, |rt| rt.delete_branch(&key, both("topic")));
    assert!(!has_ref(&rt, &key, "refs/heads/topic"), "both: local");
    assert!(!has_ref(&rt, &key, "refs/remotes/origin/topic"), "both");
    assert_eq!(remote_has(&repo, &remote, "topic"), None, "both: remote");
    assert!(rt.repo(&key).unwrap().can_undo_branch_delete("topic"));
    ok(&mut rt, &key, |rt| rt.undo_branch_delete(&key, "topic"));
    assert_eq!(repo.git(&["rev-parse", "topic"]), local, "both: undone");
    assert_eq!(
        remote_has(&repo, &remote, "topic").as_deref(),
        Some(pushed.as_str()),
        "both: pushed back"
    );
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "topic@{upstream}"]),
        "origin/topic",
        "both: upstream back"
    );
    assert!(!rt.repo(&key).unwrap().can_undo_branch_delete("topic"));

    // Case: the remote branch alone.
    let delete = BranchDelete {
        branch: None,
        remote: Some(origin("topic")),
        worktree: None,
    };
    ok(&mut rt, &key, |rt| rt.delete_branch(&key, delete));
    assert!(has_ref(&rt, &key, "refs/heads/topic"), "remote alone");
    assert_eq!(remote_has(&repo, &remote, "topic"), None, "remote alone");
    assert!(rt
        .repo(&key)
        .unwrap()
        .can_undo_branch_delete("origin/topic"));
    ok(&mut rt, &key, |rt| {
        rt.undo_branch_delete(&key, "origin/topic")
    });
    assert_eq!(
        remote_has(&repo, &remote, "topic").as_deref(),
        Some(pushed.as_str()),
        "remote alone: undone"
    );

    // Case: the remote lost the branch already.
    let git_dir = format!("--git-dir={}", path_arg(&remote));
    repo.git(&[&git_dir, "branch", "-D", "topic"]);
    assert!(has_ref(&rt, &key, "refs/remotes/origin/topic"), "lost");
    ok(&mut rt, &key, |rt| rt.delete_branch(&key, both("topic")));
    assert!(!has_ref(&rt, &key, "refs/heads/topic"), "lost");
    assert!(!has_ref(&rt, &key, "refs/remotes/origin/topic"), "lost");
    // Undo puts back what this repository showed: both.
    ok(&mut rt, &key, |rt| rt.undo_branch_delete(&key, "topic"));
    assert!(has_ref(&rt, &key, "refs/heads/topic"), "lost: undone");
    assert!(
        remote_has(&repo, &remote, "topic").is_some(),
        "lost: undone"
    );

    // Case: tags on the remote too, and one never pushed.
    repo.git(&["tag", "v1", "main"]);
    repo.git(&["tag", "v2", "main"]);
    repo.git(&["push", "--quiet", "origin", "v1"]);
    let remote_tags = || repo.git(&[&git_dir, "tag", "--list"]);
    ok(&mut rt, &key, |rt| {
        rt.delete_tag(&key, "v1", Some("origin".into()))
    });
    assert!(!has_ref(&rt, &key, "refs/tags/v1"), "tag");
    assert!(!remote_tags().contains("v1"), "tag: on the remote");
    ok(&mut rt, &key, |rt| {
        rt.delete_tag(&key, "v2", Some("origin".into()))
    });
    assert!(!has_ref(&rt, &key, "refs/tags/v2"), "tag never pushed");

    // Case: the remote delete fails: the local branch stays.
    repo.git(&["remote", "set-url", "origin", "../no such remote.git"]);
    let job = rt.delete_branch(&key, both("topic"));
    assert!(finish(&mut rt, &key, job).is_some(), "failed remote delete");
    assert!(
        has_ref(&rt, &key, "refs/heads/topic"),
        "failed remote delete: local kept"
    );
}

/// What the delete dialog is told first; a worktree deleted with its
/// branch and remote branch; cleanup with remote branches; and an undo
/// that never overwrites a branch made since.
#[test]
fn tells_what_is_lost_deletes_worktrees_and_never_overwrites_on_undo() {
    let (repo, remote, _) = repo_with_topic();
    let worktree = repo.add_worktree("wt", "wört tree");
    let (mut rt, key) = open(&repo);

    // Case: what would be lost.
    let info = load_info(&mut rt, &key, "topic");
    assert_eq!(info.base.as_deref(), Some("main"), "info: topic");
    assert_eq!(info.not_in_base, 2, "info: topic");
    assert_eq!(info.ahead, 1, "info: topic");
    assert_eq!(info.remote, Some(origin("topic")), "info: topic");
    assert_eq!(info.worktree, None, "info: topic");
    assert!(!info.is_head, "info: topic");
    // Merged into a local main that is ahead of origin/main: nothing lost.
    repo.commit("a.txt", "local\n", "not pushed");
    repo.git(&["branch", "merged-locally", "main"]);
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    support::rt::settle(&mut rt, &key);
    let info = load_info(&mut rt, &key, "merged-locally");
    assert_eq!(info.not_in_base, 0, "info: merged locally");
    let info = load_info(&mut rt, &key, "wt");
    assert_eq!(info.not_in_base, 0, "info: wt");
    assert_eq!(info.remote, None, "info: wt");
    assert_eq!(
        info.worktree.map(|p| p.canonicalize().unwrap()),
        Some(worktree.canonicalize().unwrap()),
        "info: wt's worktree"
    );
    let info = load_info(&mut rt, &key, "main");
    assert!(info.is_head, "info: main");
    assert_eq!(info.remote, Some(origin("main")), "info: main");

    // Case: a worktree with its branch and remote branch; the branch comes
    // back, the folder does not.
    repo.git(&["push", "--quiet", "-u", "origin", "wt"]);
    let delete = BranchDelete {
        branch: Some("wt".into()),
        remote: Some(origin("wt")),
        worktree: Some(WorktreeRemoval::new(worktree.clone(), false)),
    };
    ok(&mut rt, &key, |rt| rt.delete_branch(&key, delete));
    assert!(!worktree.exists(), "worktree: deleted");
    assert!(!has_ref(&rt, &key, "refs/heads/wt"), "worktree");
    assert_eq!(remote_has(&repo, &remote, "wt"), None, "worktree");
    ok(&mut rt, &key, |rt| rt.undo_branch_delete(&key, "wt"));
    assert!(has_ref(&rt, &key, "refs/heads/wt"), "worktree: undone");
    assert!(
        remote_has(&repo, &remote, "wt").is_some(),
        "worktree: undone"
    );
    assert!(!worktree.exists(), "worktree: the folder stays gone");

    // Case: cleanup deletes remote branches too.
    let merged = repo.add_worktree("merged", "mérged");
    repo.git(&["push", "--quiet", "-u", "origin", "merged"]);
    support::rt::settle(&mut rt, &key);
    let items = vec![(
        WorktreeRemoval::new(merged.clone(), false),
        "merged".to_owned(),
    )];
    ok(&mut rt, &key, |rt| rt.cleanup(&key, items, true, true));
    assert!(!merged.exists(), "cleanup");
    assert!(!has_ref(&rt, &key, "refs/heads/merged"), "cleanup");
    assert_eq!(remote_has(&repo, &remote, "merged"), None, "cleanup");

    // Case: the form's check of unmerged `topic`, still running when the
    // delete starts, is cancelled rather than failing on the deleted branch.
    let check = rt.load_branch_delete_info(&key, "topic").expect("check");
    let delete = rt.delete_branch(&key, both("topic"));
    let events = poll_until(&mut rt, |_, events| {
        let ended = |job: u64| {
            events.iter().any(|e| {
                matches!(e, RuntimeEvent::Job { job: j, state: JobState::Finished(_) | JobState::Cancelled, .. } if *j == job)
            })
        };
        ended(check) && ended(delete.expect("delete"))
    });
    assert_eq!(
        result(&events, delete.unwrap()),
        Some(None),
        "check cancelled: delete"
    );
    if let Some(Some(err)) = result(&events, check) {
        assert_eq!(err.kind, GitErrorKind::Cancelled, "check cancelled: {err}");
    }
    support::rt::settle(&mut rt, &key);

    // Case: someone pushes another `topic` after the delete and a local
    // `topic` is made too: undo is refused.
    let other = repo.clone_remote(&remote, "other");
    repo.command_in(&other)
        .args(["switch", "--quiet", "-c", "topic"])
        .run()
        .unwrap();
    repo.push_from(&other, "o.txt", "o\n", "someone else's topic");
    repo.command_in(&other)
        .args(["push", "--quiet", "origin", "topic"])
        .run()
        .unwrap();
    let theirs = remote_has(&repo, &remote, "topic").unwrap();
    repo.git(&["branch", "topic", "main"]);
    let job = rt.undo_branch_delete(&key, "topic");
    let err = finish(&mut rt, &key, job).expect("refused");
    assert_eq!(err.kind, GitErrorKind::AlreadyExists, "made since: {err}");
    assert_eq!(
        remote_has(&repo, &remote, "topic"),
        Some(theirs.clone()),
        "made since"
    );
    // Without the local one in the way, the push back is refused instead.
    repo.git(&["branch", "-D", "topic"]);
    let job = rt.undo_branch_delete(&key, "topic");
    assert!(finish(&mut rt, &key, job).is_some(), "push back refused");
    assert_eq!(
        remote_has(&repo, &remote, "topic"),
        Some(theirs),
        "made since"
    );
}
