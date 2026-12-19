//! Operation log through the runtime, on temporary repositories: what the
//! job worker records, changes made outside gitbello, restoring to before
//! an entry (across worktrees, keeping local changes) and its undo, the
//! restore's blocks and warnings, and the commits kept alive.

use crate::support;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::oplog::{OpEntry, RefAction, RestoreBlock, RestorePlan, KEEP_PREFIX};
use gitbello_core::ops::RefOp;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{ok, open, poll_until, settle};
use support::TestRepo;

fn oid(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev])
}

/// The log, newest first.
fn log(rt: &mut Runtime, key: &Path) -> Vec<OpEntry> {
    rt.load_oplog(key).expect("the log loads");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::OpLogLoaded { .. }))
    });
    rt.repo(key)
        .expect("open")
        .oplog()
        .expect("loaded")
        .to_vec()
}

fn labels(entries: &[OpEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.label.as_str()).collect()
}

fn plan(rt: &mut Runtime, key: &Path, id: u64) -> RestorePlan {
    rt.load_restore_plan(key, id).expect("the plan loads");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::RestorePlanLoaded { entry, .. } if *entry == id))
    });
    rt.repo(key)
        .expect("open")
        .restore_plan()
        .cloned()
        .expect("a plan")
}

fn restore(rt: &mut Runtime, key: &Path, id: u64) -> RestorePlan {
    let plan = plan(rt, key, id);
    ok(rt, key, |rt| rt.restore_operation(key, id));
    plan
}

fn commit(rt: &mut Runtime, key: &Path, repo: &TestRepo, file: &str, message: &str) {
    repo.write(file, &format!("{message}\n"));
    ok(rt, key, |rt| rt.stage(key, None));
    ok(rt, key, |rt| rt.commit(key, message.to_owned(), false));
}

fn branches(repo: &TestRepo) -> Vec<String> {
    let mut list: Vec<String> = repo
        .git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"])
        .lines()
        .map(str::to_owned)
        .collect();
    list.sort();
    list
}

#[test]
fn records_operations_and_restores_to_before_one() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    repo.branch("spike");
    let (mut rt, key) = open(&repo);
    let base = oid(&repo, "HEAD");

    commit(&mut rt, &key, &repo, "a.txt", "add a");
    ok(&mut rt, &key, |rt| {
        rt.ref_op(
            &key,
            RefOp::DeleteBranch {
                name: "spike".into(),
                force: true,
            },
        )
    });
    ok(&mut rt, &key, |rt| {
        rt.ref_op(
            &key,
            RefOp::CreateBranch {
                name: "topic".into(),
                start: "HEAD".into(),
                checkout: true,
            },
        )
    });
    commit(&mut rt, &key, &repo, "b.txt", "add b");
    let entries = log(&mut rt, &key);
    // Staging moves no ref: only the ref-changing writes are logged.
    assert_eq!(
        labels(&entries),
        ["commit", "create branch", "delete branch", "commit"]
    );
    let first = &entries[3];
    assert_eq!(first.refs.len(), 1);
    assert_eq!(first.refs[0].name, "refs/heads/main");
    assert_eq!(first.refs[0].before.as_deref(), Some(base.as_str()));
    let after = first.refs[0].after.clone().expect("moved");
    assert_eq!(
        first.subjects.get(&after).map(String::as_str),
        Some("add a")
    );

    // Back to before the first commit: main moves back, spike returns,
    // topic goes, and HEAD is on main again.
    let local = repo.path().join("notes.txt");
    fs::write(&local, "mine\n").expect("write");
    let planned = restore(&mut rt, &key, first.id);
    let actions: Vec<(&str, RefAction)> = planned
        .refs
        .iter()
        .map(|r| (r.name.as_str(), r.action))
        .collect();
    assert_eq!(
        actions,
        [
            ("refs/heads/main", RefAction::Move),
            ("refs/heads/spike", RefAction::Recreate),
            ("refs/heads/topic", RefAction::Delete),
        ]
    );
    assert_eq!(planned.heads.len(), 1);
    settle(&mut rt, &key);
    assert_eq!(oid(&repo, "HEAD"), base);
    assert_eq!(repo.git(&["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(branches(&repo), ["main", "spike"]);
    // Untracked work stays.
    assert!(local.exists());
    assert!(!repo.path().join("a.txt").exists());

    // The restore is logged; undoing it brings everything back.
    let entries = log(&mut rt, &key);
    assert_eq!(entries[0].label, "restore operation");
    ok(&mut rt, &key, |rt| rt.undo_restore(&key));
    settle(&mut rt, &key);
    assert_eq!(branches(&repo), ["main", "topic"]);
    assert_eq!(repo.git(&["symbolic-ref", "HEAD"]), "refs/heads/topic");
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "add b");
    assert_eq!(log(&mut rt, &key)[0].label, "undo restore");
}

/// One commit made in the app, then the restores and plans around it:
/// a reset made outside gitbello is logged and its dropped commit kept, a
/// restore warns about a pushed branch and never touches the remote, local
/// changes and a stopped merge block it, and a branch a new worktree has
/// checked out is kept.
#[test]
fn records_outside_changes_and_plans_restores_around_a_commit() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let base = oid(&repo, "HEAD");
    repo.add_remote();
    let (mut rt, key) = open(&repo);
    commit(&mut rt, &key, &repo, "a.txt", "add a");
    let dropped = oid(&repo, "HEAD");

    // Case: a reset in a terminal drops "add a".
    repo.git(&["reset", "--hard", "-q", "HEAD~1"]);
    repo.git(&["tag", "v1"]);
    let entries = log(&mut rt, &key);
    assert_eq!(labels(&entries), ["outside", "commit"], "outside");
    let names: Vec<&str> = entries[0].refs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["refs/heads/main", "refs/tags/v1"], "outside");
    // Nothing points at "add a" any more: the log keeps it.
    assert_eq!(
        oid(&repo, &format!("{KEEP_PREFIX}{dropped}")),
        dropped,
        "outside: kept"
    );
    assert_eq!(log(&mut rt, &key).len(), 2, "outside: read again");
    // Restoring to before the outside change brings the commit back.
    restore(&mut rt, &key, entries[0].id);
    settle(&mut rt, &key);
    assert_eq!(oid(&repo, "HEAD"), dropped, "outside: restored");
    assert!(
        repo.try_git(&["rev-parse", "--verify", "-q", "v1"])
            .is_err(),
        "outside: the tag goes"
    );
    let id = entries[1].id;

    // Case: a pushed branch is flagged.
    assert!(!plan(&mut rt, &key, id).refs[0].pushed, "pushed: not yet");
    repo.git(&["push", "-q", "origin", "main"]);
    settle(&mut rt, &key);
    assert!(plan(&mut rt, &key, id).refs[0].pushed, "pushed");

    // Case: an edit to the file the restore would remove blocks it.
    repo.write("a.txt", "mine\n");
    settle(&mut rt, &key);
    match plan(&mut rt, &key, id).block {
        Some(RestoreBlock::Changes { paths, .. }) => {
            assert_eq!(paths, [PathBuf::from("a.txt")], "clash");
        }
        other => panic!("expected a clash, got {other:?}"),
    }
    assert!(rt.restore_operation(&key, id).is_none(), "clash: refused");
    repo.git(&["checkout", "-q", "--", "a.txt"]);
    settle(&mut rt, &key);

    // Case: a branch and worktree made after the commit are kept; the
    // remote is never touched.
    let task = repo.sibling("task tree");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "task",
        &support::path_arg(&task),
    ]);
    let planned = restore(&mut rt, &key, id);
    let kept = planned
        .refs
        .iter()
        .find(|r| r.name == "refs/heads/task")
        .expect("task is listed");
    assert_eq!(kept.action, RefAction::Keep, "new worktree: kept");
    settle(&mut rt, &key);
    assert_eq!(branches(&repo), ["main", "task"], "new worktree");
    assert_eq!(oid(&repo, "main"), base, "new worktree: main restored");
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s", "origin/main"]),
        "add a",
        "pushed: the remote untouched"
    );

    // Case: a merge stopped on a conflict blocks it too.
    repo.branch("other");
    repo.write("base.txt", "main side\n");
    repo.git(&["commit", "-qam", "main side"]);
    repo.git(&["checkout", "-q", "other"]);
    repo.write("base.txt", "other side\n");
    repo.git(&["commit", "-qam", "other side"]);
    repo.git(&["checkout", "-q", "main"]);
    assert!(repo.try_git(&["merge", "other"]).is_err());
    settle(&mut rt, &key);
    assert!(
        matches!(
            plan(&mut rt, &key, id).block,
            Some(RestoreBlock::Operation { .. })
        ),
        "operation"
    );
    assert!(
        rt.restore_operation(&key, id).is_none(),
        "operation: refused"
    );
}

#[test]
fn moves_a_branch_in_another_worktree_and_keeps_its_changes() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let other = repo.add_worktree("side", "side tree");
    let (mut rt, key) = open(&repo);
    let other_key = rt.open(&other);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&other_key).is_some_and(|s| s.status().is_some())
    });
    let start = oid(&repo, "side");

    fs::write(other.join("side.txt"), "side\n").expect("write");
    ok(&mut rt, &other_key, |rt| rt.stage(&other_key, None));
    ok(&mut rt, &other_key, |rt| {
        rt.commit(&other_key, "on side".into(), false)
    });
    // A local edit in that worktree to a file the restore does not touch,
    // and a new file staged there.
    fs::write(other.join("base.txt"), "edited\n").expect("write");
    fs::write(other.join("staged.txt"), "staged\n").expect("write");
    repo.command_in(&other)
        .args(["add", "staged.txt"])
        .run()
        .expect("add");
    let entries = log(&mut rt, &key);
    assert_eq!(labels(&entries), ["commit"]);

    let planned = restore(&mut rt, &key, entries[0].id);
    assert_eq!(planned.refs[0].worktree.as_deref(), Some(other.as_path()));
    settle(&mut rt, &key);
    assert_eq!(oid(&repo, "side"), start);
    assert!(!other.join("side.txt").exists());
    assert_eq!(
        fs::read_to_string(other.join("base.txt")).expect("read"),
        "edited\n"
    );
    let status = repo
        .command_in(&other)
        .args(["status", "--porcelain"])
        .run();
    assert_eq!(
        status.expect("status").stdout_text().trim_end(),
        " M base.txt\nA  staged.txt",
        "the staged file stays staged"
    );
}

#[test]
fn blocks_on_untracked_files_the_checkout_would_overwrite() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let (mut rt, key) = open(&repo);
    repo.write("lib/b.txt", "b\n");
    commit(&mut rt, &key, &repo, "a.txt", "add a and lib");
    let added = oid(&repo, "HEAD");
    // Undone outside gitbello: restoring to before that brings both back.
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    settle(&mut rt, &key);
    let id = log(&mut rt, &key)[0].id;
    let blocked = |rt: &mut Runtime| plan(rt, &key, id).block;

    // Untracked files elsewhere, and an ignored one in the way, don't block.
    repo.write("notes.txt", "mine\n");
    fs::write(repo.path().join(".git/info/exclude"), "a.txt\n").expect("write");
    repo.write("a.txt", "ignored\n");
    settle(&mut rt, &key);
    assert_eq!(blocked(&mut rt), None);

    // An untracked file at a path the restore adds.
    fs::write(repo.path().join(".git/info/exclude"), "").expect("write");
    settle(&mut rt, &key);
    match blocked(&mut rt) {
        Some(RestoreBlock::Untracked { paths, .. }) => {
            assert_eq!(paths, [PathBuf::from("a.txt")]);
        }
        other => panic!("expected untracked files, got {other:?}"),
    }
    assert!(rt.restore_operation(&key, id).is_none());

    // A file where the restore adds a folder.
    fs::remove_file(repo.path().join("a.txt")).expect("remove");
    repo.write("lib", "a file\n");
    settle(&mut rt, &key);
    match blocked(&mut rt) {
        Some(RestoreBlock::Untracked { paths, .. }) => {
            assert_eq!(paths, [PathBuf::from("lib")]);
        }
        other => panic!("expected untracked files, got {other:?}"),
    }

    // Moved away: the restore runs and leaves the other file alone.
    fs::remove_file(repo.path().join("lib")).expect("remove");
    settle(&mut rt, &key);
    restore(&mut rt, &key, id);
    settle(&mut rt, &key);
    assert_eq!(oid(&repo, "main"), added);
    assert!(repo.path().join("lib/b.txt").exists());
    assert!(repo.path().join("notes.txt").exists());
}

#[test]
fn logs_fetched_tags_as_a_fetch_and_keeps_them_on_restore() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let remote = repo.add_remote();
    let other = repo.clone_remote(&remote, "other");
    let (mut rt, key) = open(&repo);
    commit(&mut rt, &key, &repo, "a.txt", "add a");
    // Someone else tags their commit and pushes both.
    repo.push_from(&other, "b.txt", "b\n", "add b");
    repo.command_in(&other)
        .args(["tag", "v1"])
        .run()
        .expect("tag");
    repo.command_in(&other)
        .args(["push", "-q", "origin", "v1"])
        .run()
        .expect("push tag");

    ok(&mut rt, &key, |rt| rt.fetch(&key));
    // A tag made outside gitbello after it.
    repo.git(&["tag", "mine"]);
    settle(&mut rt, &key);
    let entries = log(&mut rt, &key);
    assert_eq!(labels(&entries), ["outside", "fetch", "commit"]);
    let fetched: Vec<&str> = entries[1].refs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(fetched, ["refs/tags/v1"]);

    // Back to before the commit: the fetched tag stays, the outside one goes.
    let planned = restore(&mut rt, &key, entries[2].id);
    let action = |name: &str| {
        planned
            .refs
            .iter()
            .find(|r| r.name == name)
            .map(|r| (r.action, r.fetched))
    };
    assert_eq!(action("refs/tags/v1"), Some((RefAction::Keep, true)));
    assert_eq!(action("refs/tags/mine"), Some((RefAction::Delete, false)));
    settle(&mut rt, &key);
    let tags = repo.git(&["tag", "--list"]);
    assert_eq!(tags.lines().collect::<Vec<_>>(), ["v1"]);
}

#[test]
fn prunes_old_entries_and_their_kept_commits() {
    use gitbello_core::oplog::{encode_entry, now, RefChange};
    use std::collections::BTreeMap;

    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    let gone = repo.commit("gone.txt", "gone\n", "gone");
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let old_tip = repo.commit("old.txt", "old\n", "old");
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    // Commits kept for old entries, and 260 entries from a year ago: the
    // first 61 name `gone`, the rest `old`.
    for kept in [&gone, &old_tip] {
        repo.git(&["update-ref", &format!("{KEEP_PREFIX}{kept}"), kept]);
    }
    let (mut rt, key) = open(&repo);
    let common = repo.path().join(".git").join("gitbello");
    fs::create_dir_all(&common).expect("dir");
    let base = oid(&repo, "HEAD");
    let text: String = (1..=260)
        .map(|id| {
            encode_entry(&OpEntry {
                id,
                time: now() - 365 * 24 * 3600,
                label: "commit".into(),
                worktree: repo.path().to_path_buf(),
                refs: vec![RefChange {
                    name: "refs/heads/main".into(),
                    before: Some(if id <= 61 {
                        gone.clone()
                    } else {
                        old_tip.clone()
                    }),
                    after: Some(base.clone()),
                }],
                heads: Vec::new(),
                subjects: BTreeMap::new(),
            })
        })
        .collect();
    fs::write(common.join("oplog"), text).expect("write log");
    log(&mut rt, &key);
    let state = fs::read_to_string(common.join("oplog-state")).expect("state");
    fs::write(
        common.join("oplog-state"),
        state.replacen("N\t1", "N\t261", 1),
    )
    .expect("write state");

    commit(&mut rt, &key, &repo, "a.txt", "add a");
    let entries = log(&mut rt, &key);
    assert_eq!(entries.len(), 200);
    assert_eq!(entries[0].label, "commit");
    assert_eq!(entries[0].id, 261);
    // Only the commit no kept entry names is let go.
    assert!(repo
        .try_git(&[
            "rev-parse",
            "--verify",
            "-q",
            &format!("{KEEP_PREFIX}{gone}")
        ])
        .is_err());
    assert!(repo
        .try_git(&[
            "rev-parse",
            "--verify",
            "-q",
            &format!("{KEEP_PREFIX}{old_tip}")
        ])
        .is_ok());
}
