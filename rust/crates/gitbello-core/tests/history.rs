use crate::support;

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::graph::{HistoryScope, LoadState};
use gitbello_core::jobs::RefreshSet;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{open, poll_until, settle};
use support::TestRepo;

/// Outgoing commits are those the configured upstream lacks, in the
/// backend and in the runtime once the upstream moves.
#[test]
fn outgoing_is_relative_to_the_configured_upstream_and_follows_it() {
    let repo = TestRepo::init();
    let base = repo.commit("base", "base", "base");
    repo.add_remote();
    let first = repo.commit("a", "a", "first outgoing");
    let second = repo.commit("b", "b", "second outgoing");
    repo.git(&["update-ref", "refs/remotes/elsewhere/main", &second]);
    let backend = CliBackend::new(repo.app_runner());
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert_eq!(info.upstream.as_deref(), Some("refs/remotes/origin/main"));
    assert!(!info.upstream_gone);
    assert_eq!(info.outgoing.len(), 2);
    assert!(info.outgoing.contains(&first) && info.outgoing.contains(&second));
    assert!(!info.outgoing.contains(&base));

    // Pushed: nothing is outgoing, and the runtime refreshes to say so.
    let (mut rt, key) = open(&repo);
    poll_until(&mut rt, |rt, _| rt.repo(&key).unwrap().is_outgoing(&second));
    repo.git(&["push", "origin", "main"]);
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert!(info.outgoing.is_empty());
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .history_tracking()
            .is_some_and(|i| i.outgoing.is_empty())
    });
    assert!(!rt.repo(&key).unwrap().is_outgoing(&second));
}

/// Nothing is outgoing without a remote branch, detached or on an empty
/// repository; an unpublished branch, or one whose upstream is gone,
/// counts the commits on no remote.
#[test]
fn unpublished_and_gone_upstream_branches_count_commits_on_no_remote() {
    let repo = TestRepo::init();
    let backend = CliBackend::new(repo.app_runner());
    // Empty.
    assert!(backend
        .head_info(repo.path(), &CancelToken::new())
        .unwrap()
        .outgoing
        .is_empty());
    // No remote branches at all: not the whole history.
    let base = repo.commit("base", "base", "base");
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert!(info.upstream.is_none() && info.outgoing.is_empty());
    // Detached.
    repo.add_remote();
    let local = repo.commit("local", "local", "local");
    repo.git(&["checkout", "--quiet", "--detach", &local]);
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert!(info.upstream.is_none() && !info.upstream_gone && info.outgoing.is_empty());

    // An unpublished branch.
    repo.git(&["checkout", "--quiet", "-b", "topic", &base]);
    let first = repo.commit("a", "a", "first unpublished");
    let second = repo.commit("b", "b", "second unpublished");
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert!(info.upstream.is_none());
    assert_eq!(info.outgoing.len(), 2);
    assert!(info.outgoing.contains(&first) && info.outgoing.contains(&second));
    assert!(!info.outgoing.contains(&base));
    let status = backend.status(repo.path(), &CancelToken::new()).unwrap();
    assert!(status.unpublished);
    assert_eq!((status.ahead, status.behind), (2, 0));

    // On another remote branch counts as published.
    repo.git(&["update-ref", "refs/remotes/elsewhere/topic", &first]);
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert_eq!(info.outgoing.len(), 1);
    assert!(info.outgoing.contains(&second));
    assert_eq!(
        backend
            .status(repo.path(), &CancelToken::new())
            .unwrap()
            .ahead,
        1
    );

    // Pushed, then every remote copy is deleted: the upstream is gone and
    // both commits are unpublished again.
    repo.git(&["push", "--quiet", "-u", "origin", "topic"]);
    repo.git(&["update-ref", "-d", "refs/remotes/origin/topic"]);
    repo.git(&["update-ref", "-d", "refs/remotes/elsewhere/topic"]);
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert!(info.upstream_gone);
    assert_eq!(info.outgoing.len(), 2);
    let status = backend.status(repo.path(), &CancelToken::new()).unwrap();
    assert!(status.unpublished && status.upstream.is_some());
    assert_eq!(status.ahead, 2);
}

/// Whether any remote branch exists is read from the ref files (loose,
/// packed, gone): without one, nothing counts as published.
#[test]
fn remote_branches_are_found_loose_packed_or_not_at_all() {
    let repo = TestRepo::init();
    let base = repo.commit("base", "base", "base");
    repo.git(&["checkout", "--quiet", "-b", "topic"]);
    repo.commit("a", "a", "first");
    let backend = CliBackend::new(repo.app_runner());
    let ahead = || {
        backend
            .status(repo.path(), &CancelToken::new())
            .expect("status")
            .ahead
    };
    let seq = repo.runner().log().latest_seq();
    assert_eq!(ahead(), 0, "no remote branch: nothing to count");
    let probes = repo
        .runner()
        .log()
        .records_since(seq)
        .iter()
        .filter(|r| r.command.contains("for-each-ref"))
        .count();
    assert_eq!(probes, 0, "read from the files, not git");

    // A lock file left by a ref being written is not a ref.
    let remotes = repo.path().join(".git/refs/remotes/origin");
    std::fs::create_dir_all(&remotes).expect("dir");
    std::fs::write(remotes.join("main.lock"), "").expect("lock");
    assert_eq!(ahead(), 0);
    std::fs::remove_file(remotes.join("main.lock")).expect("unlock");

    // Loose: the commit on it is published.
    repo.git(&["update-ref", "refs/remotes/origin/main", &base]);
    assert_eq!(ahead(), 1);
    // Packed (the loose file and its folders removed).
    repo.git(&["pack-refs", "--all", "--prune"]);
    assert!(!remotes.join("main").exists());
    assert_eq!(ahead(), 1);
    // Deleted from packed-refs: none left.
    repo.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    assert_eq!(ahead(), 0);
    // A tag in packed-refs is not a remote branch.
    repo.git(&["tag", "-a", "-m", "v1", "v1", &base]);
    repo.git(&["pack-refs", "--all"]);
    assert_eq!(ahead(), 0);
}

#[test]
fn divergent_upstream_and_merged_work_are_classified_by_reachability() {
    let repo = TestRepo::init();
    let base = repo.commit("base", "base", "base");
    repo.add_remote();
    repo.branch("feature");
    let main = repo.commit("main", "main", "local work");
    repo.checkout("feature");
    let feature = repo.commit("feature", "feature", "merged work");
    repo.checkout("main");
    let merge = repo.merge("feature", "merge feature");
    repo.branch("remote-work");
    repo.checkout("remote-work");
    repo.git(&["reset", "--hard", &base]);
    let remote = repo.commit("remote", "remote", "incoming work");
    repo.checkout("main");
    repo.git(&["update-ref", "refs/remotes/origin/main", &remote]);
    let backend = CliBackend::new(repo.app_runner());
    let info = backend.head_info(repo.path(), &CancelToken::new()).unwrap();
    assert_eq!(info.outgoing.len(), 3);
    for oid in [main, feature, merge] {
        assert!(info.outgoing.contains(&oid));
    }
    assert!(!info.outgoing.contains(&remote) && !info.outgoing.contains(&base));
}

#[test]
fn switching_scope_rebuilds_the_graph_and_search_without_checkout() {
    let repo = TestRepo::init();
    repo.commit("base", "base", "base");
    repo.branch("other");
    let head = repo.commit("main", "main", "current work");
    repo.checkout("other");
    let other = repo.commit("other", "other", "unrelated work");
    repo.checkout("main");
    let (mut rt, key) = open(&repo);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .unwrap()
            .graph()
            .is_some_and(|g| g.progress().state == LoadState::Done)
    });
    assert_eq!(rt.repo(&key).unwrap().graph().unwrap().row_count(), 2);
    rt.search_commits(&key, "unrelated");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).unwrap().search().is_some_and(|s| s.is_done())
    });
    assert_eq!(rt.repo(&key).unwrap().search().unwrap().match_count(), 0);
    rt.set_history_scope(&key, HistoryScope::AllBranches);
    poll_until(&mut rt, |rt, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::GraphReset { .. }))
            && rt
                .repo(&key)
                .unwrap()
                .graph()
                .is_some_and(|g| g.progress().state == LoadState::Done)
            && rt
                .repo(&key)
                .unwrap()
                .search()
                .is_some_and(|s| s.is_done() && s.match_count() == 1)
    });
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.graph().unwrap().row_count(), 3);
    assert!(state.graph().unwrap().index().row_for_oid(&other).is_some());
    assert_eq!(repo.head(), head);

    // The commit HEAD lacks names its branches, following refs and HEAD.
    let others = |rt: &Runtime, oid: &str| -> Vec<String> {
        let labels = rt.repo(&key).unwrap().branches_outside_head(oid);
        labels.iter().map(|l| l.name.clone()).collect()
    };
    poll_until(&mut rt, |rt, _| others(rt, &other) == ["other"]);
    assert!(others(&rt, &head).is_empty(), "HEAD has its own commits");
    repo.git(&["branch", "copy", "other"]);
    rt.refresh(&key, RefreshSet::all());
    let events = poll_until(&mut rt, |rt, _| others(rt, &other) == ["copy", "other"]);
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::HeadInfoChanged { .. })));
    repo.checkout("other");
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        others(rt, &other).is_empty() && others(rt, &head) == ["main"]
    });
    // Detached on the commit before main's: main has the one above it.
    repo.git(&["checkout", "--quiet", "--detach", "main~1"]);
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        others(rt, &head) == ["main"] && others(rt, &other) == ["copy", "other"]
    });
    repo.checkout("main");
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| others(rt, &head).is_empty());
    rt.set_history_scope(&key, HistoryScope::CurrentBranch);
    poll_until(&mut rt, |rt, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::GraphReset { .. }))
            && rt
                .repo(&key)
                .unwrap()
                .graph()
                .is_some_and(|g| g.progress().state == LoadState::Done)
            && rt
                .repo(&key)
                .unwrap()
                .search()
                .is_some_and(|s| s.is_done() && s.match_count() == 0)
    });
    assert_eq!(rt.repo(&key).unwrap().graph().unwrap().row_count(), 2);
    assert!(others(&rt, &other).is_empty(), "only All branches has them");
    assert_eq!(repo.head(), head);
}
