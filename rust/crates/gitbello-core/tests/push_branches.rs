//! Pushing local branches by name: Repository → Push ▸'s candidates, a
//! branch pushed while another is checked out, a branch never pushed
//! published with its upstream set, and nothing left to push, on a
//! temporary repository with a local bare remote.

use crate::support;

use gitbello_core::runtime::Runtime;
use support::rt::{finish, open, settle};
use support::TestRepo;

fn candidates(rt: &Runtime, key: &std::path::Path) -> Vec<(String, u32)> {
    rt.repo(key)
        .expect("open")
        .push_candidates()
        .into_iter()
        .map(|c| (c.branch, c.ahead))
        .collect()
}

#[test]
fn pushes_and_publishes_branches_not_checked_out() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.add_remote();
    repo.git(&["branch", "ahead"]);
    repo.git(&["push", "--quiet", "-u", "origin", "ahead"]);
    let mut b = repo.build();
    b.switch("ahead");
    b.commit("b.txt", "b\n", "ahead's commit");
    b.switch_new_at("fresh", "main");
    b.commit("c.txt", "c\n", "fresh's commit");
    b.switch("main");
    b.finish();
    let (mut rt, key) = open(&repo);
    assert_eq!(candidates(&rt, &key), vec![("ahead".to_owned(), 1)]);

    let names = vec!["ahead".to_owned(), "fresh".to_owned(), "main".to_owned()];
    let job = rt.push_branches(&key, &names).expect("a push job");
    assert_eq!(finish(&mut rt, &key, Some(job)).map(|e| e.stderr), None);
    settle(&mut rt, &key);
    let done = rt
        .repo(&key)
        .expect("open")
        .branches_pushed(job)
        .cloned()
        .expect("the result is kept");
    let pushed: Vec<&str> = done.pushed.iter().map(|i| i.branch.as_str()).collect();
    assert_eq!(pushed, vec!["ahead", "fresh"]);
    let skipped: Vec<(&str, &str)> = done
        .skipped
        .iter()
        .map(|s| (s.branch.as_str(), s.reason.id()))
        .collect();
    assert_eq!(skipped, vec![("main", "up_to_date")]);
    let on_remote = repo.git(&[
        "ls-remote",
        "origin",
        "refs/heads/ahead",
        "refs/heads/fresh",
    ]);
    for local in repo.git(&["rev-parse", "ahead", "fresh"]).lines() {
        assert!(on_remote.contains(local), "{local} is on the remote");
    }
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "fresh@{upstream}"]),
        "origin/fresh"
    );
    assert!(candidates(&rt, &key).is_empty());
    assert_eq!(rt.push_branches(&key, &names), None, "nothing left to push");
}

/// Create pull request's plan, on a repository whose `origin` reads as
/// github.com/me/app and pushes to a local bare remote: a pushed branch, a
/// branch never pushed, a stacked branch whose parent is not pushed (both
/// pushed first), a branch behind its upstream, Compare's base, the
/// default branch itself, a remote branch, then a fork's `upstream` remote.
#[test]
fn plans_pull_requests() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let bare = repo.add_remote();
    repo.git(&["branch", "pushed"]);
    repo.git(&["branch", "behind"]);
    repo.git(&["push", "--quiet", "-u", "origin", "pushed", "behind"]);
    let mut b = repo.build();
    b.switch_new_at("fresh", "main");
    b.commit("f.txt", "f\n", "fresh");
    b.switch_new_at("child", "fresh");
    b.commit("c.txt", "c\n", "child");
    b.switch("main");
    b.finish();
    repo.git(&["push", "--quiet", "origin", "child:behind"]);
    repo.git(&["fetch", "--quiet", "origin"]);
    repo.git(&["config", "branch.child.gitbelloParent", "fresh"]);
    let fresh = repo.git(&["rev-parse", "fresh"]);
    repo.git(&["config", "branch.child.gitbelloParentTip", fresh.trim()]);
    repo.git(&["remote", "set-url", "origin", "git@github.com:me/app.git"]);
    repo.git(&["config", "remote.origin.pushurl", &support::path_arg(&bare)]);
    let (mut rt, key) = open(&repo);
    let stacks = rt.load_stacks(&key);
    finish(&mut rt, &key, stacks);
    settle(&mut rt, &key);

    let plan = |rt: &Runtime, branch: &str, base: Option<&str>| {
        let pr = rt.repo(&key).expect("open").pull_request(branch, base)?;
        let push: Vec<String> = pr
            .push
            .items
            .iter()
            .map(|i| format!("{} {:?}", i.branch, i.action))
            .collect();
        let blocked = pr.blocked.map(|s| s.reason.id());
        Some((pr.url, push, blocked))
    };
    let compare = "https://github.com/me/app/compare/";
    assert_eq!(
        plan(&rt, "pushed", None),
        Some((format!("{compare}main...pushed?expand=1"), vec![], None)),
        "pushed"
    );
    assert_eq!(
        plan(&rt, "fresh", None),
        Some((
            format!("{compare}main...fresh?expand=1"),
            vec!["fresh Publish".to_owned()],
            None
        )),
        "never pushed"
    );
    assert_eq!(
        plan(&rt, "child", None),
        Some((
            format!("{compare}fresh...child?expand=1"),
            vec!["fresh Publish".to_owned(), "child Publish".to_owned()],
            None
        )),
        "stacked, parent not pushed"
    );
    assert_eq!(
        plan(&rt, "behind", None).and_then(|p| p.2),
        Some("behind"),
        "behind its upstream"
    );
    assert_eq!(
        plan(&rt, "fresh", Some("origin/pushed")).map(|p| p.0),
        Some(format!("{compare}pushed...fresh?expand=1")),
        "Compare's base"
    );
    assert_eq!(plan(&rt, "main", None), None, "the default branch itself");
    assert_eq!(
        plan(&rt, "origin/behind", None),
        Some((format!("{compare}main...behind?expand=1"), vec![], None)),
        "a remote branch"
    );

    // A fork: upstream on the same server gets the request, head `me:pushed`.
    repo.git(&[
        "remote",
        "add",
        "upstream",
        "https://github.com/org/app.git",
    ]);
    repo.git(&["update-ref", "refs/remotes/upstream/main", "HEAD"]);
    settle(&mut rt, &key);
    assert_eq!(
        plan(&rt, "pushed", None).map(|p| p.0),
        Some("https://github.com/org/app/compare/main...me:pushed?expand=1".to_owned()),
        "fork"
    );
}
