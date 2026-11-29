//! Remotes: listed with their URLs, added, renamed, re-pointed and
//! removed through the runtime, on temporary repositories.

use crate::support;

use std::path::Path;

use gitbello_core::ops::RefOp;
use gitbello_core::repo::Remote;
use gitbello_core::runtime::Runtime;
use support::rt::{finish, ok, open, open_keeping_tags, settle};
use support::TestRepo;

fn remotes(rt: &Runtime, key: &Path) -> Vec<Remote> {
    rt.repo(key).expect("open").remote_list().to_vec()
}

#[test]
fn lists_adds_renames_repoints_and_removes_remotes() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let origin = support::path_arg(&repo.add_remote());
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    let listed = remotes(&rt, &key);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "origin");
    assert_eq!(listed[0].fetch_url, origin);
    assert_eq!(listed[0].push_url, origin);

    let mirror = support::path_arg(&repo.sibling("mïrror with space.git"));
    let add = RefOp::AddRemote {
        name: "team/backup".into(),
        url: mirror.clone(),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, add));
    let names: Vec<String> = remotes(&rt, &key).into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["origin", "team/backup"]);
    assert_eq!(
        rt.repo(&key).expect("open").remotes(),
        ["origin", "team/backup"]
    );

    let job = rt.ref_op(
        &key,
        RefOp::AddRemote {
            name: "origin".into(),
            url: mirror.clone(),
        },
    );
    assert!(
        finish(&mut rt, &key, job).is_some(),
        "an existing name is refused"
    );

    let rename = RefOp::RenameRemote {
        old: "team/backup".into(),
        new: "backup".into(),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, rename));
    let elsewhere = support::path_arg(&repo.sibling("elsewhere.git"));
    let repoint = RefOp::SetRemoteUrl {
        name: "backup".into(),
        url: elsewhere.clone(),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, repoint));
    let backup = remotes(&rt, &key)
        .into_iter()
        .find(|r| r.name == "backup")
        .expect("renamed");
    assert_eq!(
        (backup.fetch_url.as_str(), backup.push_url.as_str()),
        (elsewhere.as_str(), elsewhere.as_str())
    );

    // Removing origin also drops its remote-tracking branches and main's upstream.
    let remove = RefOp::RemoveRemote {
        name: "origin".into(),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, remove));
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.remotes(), ["backup"]);
    assert!(state
        .refs()
        .expect("refs read")
        .iter()
        .all(|r| !r.name.starts_with("refs/remotes/origin/")));
    assert_eq!(state.branch("main").and_then(|r| r.upstream.clone()), None);
}

#[test]
fn refs_carry_their_commit_date() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    let expected: i64 = repo
        .git(&["log", "-1", "--format=%ct"])
        .trim()
        .parse()
        .unwrap();
    let main = rt
        .repo(&key)
        .expect("open")
        .branch("main")
        .cloned()
        .expect("main");
    assert_eq!(main.committed_at, Some(expected));
}

#[test]
fn web_pages_follow_the_remote_a_ref_is_on() {
    use gitbello_core::web_links::WebHost;
    let repo = TestRepo::init();
    let oid = repo.commit("src/a b.txt", "a\n", "first");
    repo.add_remote();
    repo.branch("local-only");
    repo.git(&["tag", "v1"]);
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    // A remote at a local path has no web page.
    let local = rt.repo(&key).expect("open").commit_web_page(&oid, None);
    assert_eq!(local, None);

    let set = RefOp::SetRemoteUrl {
        name: "origin".into(),
        url: "git@github.com:owner/repo.git".into(),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, set));
    let repo_state = rt.repo(&key).expect("open");
    let page = |name: &str| repo_state.ref_web_page(name).map(|(_, url)| url);
    let base = "https://github.com/owner/repo";
    assert_eq!(page("refs/heads/main"), Some(format!("{base}/tree/main")));
    assert_eq!(
        page("refs/remotes/origin/main"),
        Some(format!("{base}/tree/main"))
    );
    assert_eq!(page("refs/heads/local-only"), None, "never pushed");
    assert_eq!(
        page("refs/tags/v1"),
        Some(format!("{base}/releases/tag/v1"))
    );
    assert_eq!(
        repo_state.commit_web_page(&oid, None),
        Some((WebHost::GitHub, format!("{base}/commit/{oid}")))
    );
    assert_eq!(
        repo_state.commit_web_page(&oid, Some("src/a b.txt")),
        Some((WebHost::GitHub, format!("{base}/blob/{oid}/src/a%20b.txt")))
    );
}

#[test]
fn web_pages_hide_for_commits_and_tags_the_remote_lacks() {
    use gitbello_core::runtime::TagOnRemote;
    let repo = TestRepo::init();
    let pushed = repo.commit("a.txt", "a\n", "first");
    repo.add_remote();
    repo.git(&["tag", "light"]);
    repo.git(&["tag", "-a", "annotated", "-m", "a release"]);
    repo.git(&["tag", "moved"]);
    repo.git(&["push", "--quiet", "origin", "light", "annotated", "moved"]);
    // A commit only a pushed tag holds (its branch is gone).
    repo.git(&["checkout", "--quiet", "-b", "fix"]);
    let hotfix = repo.commit("c.txt", "c\n", "hotfix");
    repo.git(&["tag", "hotfix"]);
    repo.git(&["push", "--quiet", "origin", "hotfix"]);
    repo.git(&["checkout", "--quiet", "-"]);
    repo.git(&["branch", "--quiet", "-D", "fix"]);
    let local = repo.commit("b.txt", "b\n", "second");
    repo.git(&["tag", "local"]);
    repo.git(&["tag", "-f", "moved"]);
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);

    // Commits are known from the refs; tags only once a fetch asked.
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.commit_on_remote(&pushed), Some(true));
    assert_eq!(state.commit_on_remote(&local), Some(false));
    assert_eq!(state.commit_on_remote(&local[..10]), Some(false));
    assert_eq!(state.tag_on_remote("local"), None, "unknown before a fetch");
    assert_eq!(state.commit_on_remote(&hotfix), Some(false), "tags unknown");

    ok(&mut rt, &key, |rt| rt.fetch(&key));
    settle(&mut rt, &key);
    settle(&mut rt, &key);
    assert_eq!(
        rt.repo(&key).expect("open").commit_on_remote(&hotfix),
        Some(true),
        "on the remote through its tag"
    );
    let tag = |rt: &Runtime, name: &str| rt.repo(&key).expect("open").tag_on_remote(name);
    assert_eq!(tag(&rt, "light"), Some(TagOnRemote::Same));
    assert_eq!(tag(&rt, "annotated"), Some(TagOnRemote::Same), "peeled");
    assert_eq!(tag(&rt, "moved"), Some(TagOnRemote::Different));
    assert_eq!(tag(&rt, "local"), Some(TagOnRemote::Missing));

    // On a known host the pages follow: none for what the remote lacks.
    let set = RefOp::SetRemoteUrl {
        name: "origin".into(),
        url: "git@github.com:owner/repo.git".into(),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, set));
    let state = rt.repo(&key).expect("open");
    assert!(state.commit_web_page(&pushed, None).is_some());
    assert!(state.commit_web_page(&hotfix, None).is_some());
    assert_eq!(state.commit_web_page(&local, None), None);
    assert_eq!(state.commit_web_page(&local, Some("b.txt")), None);
    assert!(state.ref_web_page("refs/tags/light").is_some());
    assert!(state.ref_web_page("refs/tags/moved").is_some());
    assert_eq!(state.ref_web_page("refs/tags/local"), None);

    // Pushing (here, and from outside the app) and deleting update them.
    let back = RefOp::SetRemoteUrl {
        name: "origin".into(),
        url: support::path_arg(&repo.sibling("remöte.git")),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, back));
    ok(&mut rt, &key, |rt| rt.push_tag(&key, "local"));
    assert_eq!(tag(&rt, "local"), Some(TagOnRemote::Same));
    ok(&mut rt, &key, |rt| {
        rt.delete_tag(&key, "light", Some("origin".into()))
    });
    assert_eq!(tag(&rt, "light"), Some(TagOnRemote::Missing));
    repo.git(&["push", "--quiet", "origin", "main"]);
    settle(&mut rt, &key);
    assert_eq!(
        rt.repo(&key).expect("open").commit_on_remote(&local),
        Some(true)
    );
}

#[test]
fn remote_tags_are_kept_for_the_next_run() {
    use gitbello_core::runtime::TagOnRemote;
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.add_remote();
    repo.git(&["tag", "v1"]);
    // A commit only a pushed tag holds.
    repo.git(&["checkout", "--quiet", "--detach"]);
    let hotfix = repo.commit("b.txt", "b\n", "hotfix");
    repo.git(&["tag", "hotfix"]);
    repo.git(&["checkout", "--quiet", "-"]);
    repo.git(&["push", "--quiet", "origin", "v1", "hotfix"]);
    repo.git(&["tag", "local"]);
    let cache = support::TempDir::new("tags");
    let dir = || Some(cache.path().join("remote-tags"));
    let run = || {
        let (mut rt, key) = open_keeping_tags(&repo, dir());
        settle(&mut rt, &key);
        settle(&mut rt, &key);
        (rt, key)
    };
    let tag =
        |rt: &Runtime, key: &Path, name: &str| rt.repo(key).expect("open").tag_on_remote(name);

    let (mut rt, key) = run();
    assert_eq!(tag(&rt, &key, "v1"), None, "nothing saved yet");
    ok(&mut rt, &key, |rt| rt.fetch(&key));
    settle(&mut rt, &key);
    drop(rt);

    // The next run knows them before any fetch, commits included.
    let (mut rt, key) = run();
    assert_eq!(tag(&rt, &key, "v1"), Some(TagOnRemote::Same));
    assert_eq!(tag(&rt, &key, "local"), Some(TagOnRemote::Missing));
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.commit_on_remote(&hotfix), Some(true));

    // A push before any fetch adds to them, and is kept too.
    ok(&mut rt, &key, |rt| rt.push_tag(&key, "local"));
    assert_eq!(tag(&rt, &key, "local"), Some(TagOnRemote::Same));
    settle(&mut rt, &key);
    drop(rt);
    let (rt, key) = run();
    assert_eq!(tag(&rt, &key, "local"), Some(TagOnRemote::Same));
    drop(rt);

    // Pointed elsewhere since: the saved list is not used.
    let other = support::path_arg(&repo.sibling("other.git"));
    repo.git(&["remote", "set-url", "origin", &other]);
    let (rt, key) = run();
    assert_eq!(tag(&rt, &key, "v1"), None);
    assert_eq!(
        rt.repo(&key).expect("open").commit_on_remote(&hotfix),
        Some(false)
    );
}

#[test]
fn remote_knowledge_is_unknown_without_a_remote() {
    let repo = TestRepo::init();
    let oid = repo.commit("a.txt", "a\n", "first");
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.commit_on_remote(&oid), None, "no remote");
    assert_eq!(state.tag_on_remote("v1"), None);
}

#[test]
fn a_fetch_shares_the_remote_tags_with_the_other_open_worktrees() {
    use gitbello_core::runtime::TagOnRemote;
    use support::rt::poll_until;
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.add_remote();
    repo.git(&["tag", "v1"]);
    repo.git(&["push", "--quiet", "origin", "v1"]);
    repo.git(&["tag", "local"]);
    let worktree = repo.add_worktree("topic", "wörktree");
    let (mut rt, key) = open(&repo);
    let other = rt.open(&worktree);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&other)
            .is_some_and(|s| s.refs().is_some() && s.remote_list().len() == 1)
    });
    settle(&mut rt, &other);
    let tag =
        |rt: &Runtime, key: &Path, name: &str| rt.repo(key).expect("open").tag_on_remote(name);
    assert_eq!(tag(&rt, &other, "v1"), None, "unknown before a fetch");

    // A fetch in one worktree: the other knows the tags without fetching.
    ok(&mut rt, &key, |rt| rt.fetch(&key));
    settle(&mut rt, &other);
    assert_eq!(tag(&rt, &other, "v1"), Some(TagOnRemote::Same));
    assert_eq!(tag(&rt, &other, "local"), Some(TagOnRemote::Missing));

    // So does a tag push.
    ok(&mut rt, &key, |rt| rt.push_tag(&key, "local"));
    settle(&mut rt, &other);
    assert_eq!(tag(&rt, &other, "local"), Some(TagOnRemote::Same));
}
