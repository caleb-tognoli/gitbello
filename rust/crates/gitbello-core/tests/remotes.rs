//! Remotes: listed with their URLs, added, renamed, re-pointed and
//! removed through the runtime, on temporary repositories.

use crate::support;

use std::path::Path;

use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::ops::RefOp;
use gitbello_core::repo::Remote;
use gitbello_core::runtime::Runtime;
use support::rt::{finish, ok, open, open_keeping_tags, poll_until, settle};
use support::TestRepo;

fn remotes(rt: &Runtime, key: &Path) -> Vec<Remote> {
    rt.repo(key).expect("open").remote_list().to_vec()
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

/// The git commands `repo`'s runner ran after `seq` that contain `text`.
fn commands_since(repo: &TestRepo, seq: u64, text: &str) -> usize {
    repo.runner()
        .log()
        .records_since(seq)
        .iter()
        .filter(|r| r.command.contains(text))
        .count()
}

#[test]
fn remotes_and_paths_are_read_once_until_their_files_change() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let worktree = repo.add_worktree("side", "wörktree side");
    let backend = CliBackend::new(repo.runner().clone());
    let cancel = CancelToken::new();
    let names = |dir: &Path| -> Vec<String> {
        backend
            .remotes(dir, &cancel)
            .expect("remotes")
            .into_iter()
            .map(|r| r.name)
            .collect()
    };
    assert!(names(repo.path()).is_empty());

    // Read again: no git process for the remotes or the paths.
    let seq = repo.runner().log().latest_seq();
    assert!(names(repo.path()).is_empty());
    let paths = backend.repo_paths(repo.path(), &cancel).expect("paths");
    assert_eq!(commands_since(&repo, seq, "remote"), 0);
    assert_eq!(commands_since(&repo, seq, "rev-parse"), 0);

    // Changed outside gitbello (no watcher here): read again.
    let origin = support::path_arg(&repo.add_remote());
    assert_eq!(names(repo.path()), ["origin"]);
    assert_eq!(names(&worktree), ["origin"], "a worktree shares the config");
    repo.git(&["remote", "rename", "origin", "upstream"]);
    assert_eq!(names(&worktree), ["upstream"]);
    // A new URL of the same length still changes the file's time.
    let same_length: String = origin.chars().rev().collect();
    repo.git(&["remote", "set-url", "upstream", &same_length]);
    let urls = backend.remotes(repo.path(), &cancel).expect("remotes");
    assert_eq!(urls[0].fetch_url, same_length);
    repo.git(&["remote", "remove", "upstream"]);
    assert!(names(repo.path()).is_empty());
    assert!(names(&worktree).is_empty());

    // The paths stay as read (the worktree's since its first remotes read),
    // and a worktree's are its own.
    let seq = repo.runner().log().latest_seq();
    assert_eq!(
        backend.repo_paths(repo.path(), &cancel).expect("paths"),
        paths
    );
    let side = backend.repo_paths(&worktree, &cancel).expect("paths");
    assert_eq!(side.common_dir, paths.common_dir);
    assert_ne!(side.git_dir, paths.git_dir);
    assert_eq!(commands_since(&repo, seq, "rev-parse"), 0);

    // A subfolder is not cached.
    repo.write("sub/b.txt", "b\n");
    let sub = repo.path().join("sub");
    backend.repo_paths(&sub, &cancel).expect("paths");
    backend.repo_paths(&sub, &cancel).expect("paths");
    assert_eq!(commands_since(&repo, seq, "rev-parse"), 2);
}

fn remote(rt: &Runtime, key: &Path, name: &str) -> Remote {
    remotes(rt, key)
        .into_iter()
        .find(|r| r.name == name)
        .expect("listed")
}

fn has_ref(rt: &Runtime, key: &Path, name: &str) -> bool {
    rt.repo(key)
        .expect("open")
        .refs()
        .expect("refs read")
        .iter()
        .any(|r| r.name == name)
}

/// A bare repository beside `repo` holding `repo`'s main and a branch
/// `extra` of its own, pushed from a scratch clone.
fn bare_with_branch(repo: &TestRepo, name: &str, extra: &str) -> String {
    let bare = support::path_arg(&repo.sibling(&format!("{name}.git")));
    let scratch = support::path_arg(&repo.sibling(&format!("{name}-clone")));
    repo.git(&["init", "--quiet", "--bare", "--initial-branch=main", &bare]);
    repo.git(&["push", "--quiet", &bare, "main"]);
    repo.git(&["clone", "--quiet", &bare, &scratch]);
    let run = |args: &[&str]| {
        let mut all = vec!["-C", scratch.as_str()];
        all.extend_from_slice(args);
        repo.git(&all);
    };
    run(&["switch", "--quiet", "-c", extra]);
    run(&[
        "-c",
        "user.name=T",
        "-c",
        "user.email=t@example.com",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        extra,
    ]);
    run(&["push", "--quiet", "origin", extra]);
    bare
}

#[test]
fn fetching_one_remote_leaves_the_others() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let origin = bare_with_branch(&repo, "origin", "from-origin");
    let other = bare_with_branch(&repo, "other", "from-other");
    repo.git(&["remote", "add", "origin", &origin]);
    repo.git(&["remote", "add", "other", &other]);
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    assert!(!has_ref(&rt, &key, "refs/remotes/origin/from-origin"));

    ok(&mut rt, &key, |rt| rt.fetch_remote(&key, "other"));
    assert!(has_ref(&rt, &key, "refs/remotes/other/from-other"));
    assert!(
        !has_ref(&rt, &key, "refs/remotes/origin/from-origin"),
        "origin is left alone"
    );
    // Not the default remote: what is known of origin's tags is unchanged.
    assert_eq!(rt.repo(&key).expect("open").tag_on_remote("v1"), None);

    ok(&mut rt, &key, |rt| rt.fetch_remote(&key, "origin"));
    assert!(has_ref(&rt, &key, "refs/remotes/origin/from-origin"));
}

#[test]
fn an_added_remote_is_fetched_at_once() {
    use gitbello_core::runtime::TagOnRemote;
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    repo.git(&["tag", "v1"]);
    let up = bare_with_branch(&repo, "up", "feature");
    repo.git(&["push", "--quiet", &up, "v1"]);
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    assert!(rt.repo(&key).expect("open").remotes().is_empty());

    let started = std::time::Instant::now();
    ok(&mut rt, &key, |rt| rt.add_remote(&key, "upstream", &up));
    eprintln!("add + fetch of a local remote: {:?}", started.elapsed());
    assert_eq!(remote(&rt, &key, "upstream").fetch_url, up);
    assert!(
        has_ref(&rt, &key, "refs/remotes/upstream/feature"),
        "its branches are there"
    );
    // The only remote is the default one: its tags are known, as after a fetch.
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.default_remote().as_deref(), Some("upstream"));
    assert_eq!(state.tag_on_remote("v1"), Some(TagOnRemote::Same));

    // One sorting after it is fetched too, and leaves the default's tags.
    let later = bare_with_branch(&repo, "later", "topic");
    ok(&mut rt, &key, |rt| rt.add_remote(&key, "zeta", &later));
    assert!(has_ref(&rt, &key, "refs/remotes/zeta/topic"));
    assert_eq!(
        rt.repo(&key).expect("open").tag_on_remote("v1"),
        Some(TagOnRemote::Same)
    );

    // One sorting first becomes the default: its tags are read (it lacks v1).
    let first = bare_with_branch(&repo, "first", "other");
    ok(&mut rt, &key, |rt| rt.add_remote(&key, "alpha", &first));
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.default_remote().as_deref(), Some("alpha"));
    assert_eq!(state.tag_on_remote("v1"), Some(TagOnRemote::Missing));
}

#[test]
fn remotes_are_read_listed_edited_and_removed() {
    use gitbello_core::web_links::WebHost;
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let origin = support::path_arg(&repo.add_remote());
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);

    // Refs carry their commit date.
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
    assert_eq!(main.committed_at, Some(expected), "commit date");

    // A refs refresh reads only the refs: no remotes, no paths.
    let seq = repo.runner().log().latest_seq();
    rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Refs));
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    let commands: Vec<String> = repo
        .runner()
        .log()
        .records_since(seq)
        .into_iter()
        .map(|r| r.command)
        .collect();
    let count = |text: &str| commands.iter().filter(|c| c.contains(text)).count();
    // (At least once: the watcher can still report the repository's setup.)
    assert!(
        count("for-each-ref --format=%(refname)") >= 1,
        "refs refresh: {commands:?}"
    );
    assert_eq!(count("remote"), 0, "refs refresh: {commands:?}");
    assert_eq!(count("rev-parse"), 0, "refs refresh: {commands:?}");

    // Push URL: set, replaced and cleared.
    let push = |url: Option<&str>| RefOp::SetRemotePushUrl {
        name: "origin".into(),
        url: url.map(str::to_owned),
    };
    // Clearing when none is set does nothing (git exits 5).
    ok(&mut rt, &key, |rt| rt.ref_op(&key, push(None)));
    assert_eq!(
        remote(&rt, &key, "origin").push_urls,
        [origin.as_str()],
        "push URL: none to clear"
    );
    let fork = "git@example.com:me/fork.git";
    ok(&mut rt, &key, |rt| rt.ref_op(&key, push(Some(fork))));
    let listed = remote(&rt, &key, "origin");
    assert_eq!(
        (listed.fetch_url.as_str(), listed.push_url.as_str()),
        (origin.as_str(), fork),
        "push URL: set"
    );
    assert_eq!(listed.push_urls, [fork]);
    // Several push URLs: listed, the first shown, all replaced by a set.
    repo.git(&[
        "config",
        "--add",
        "remote.origin.pushurl",
        "git@example.com:me/mirror.git",
    ]);
    settle(&mut rt, &key);
    let listed = remote(&rt, &key, "origin");
    assert_eq!(listed.push_url, fork, "push URL: several");
    assert_eq!(listed.push_urls, [fork, "git@example.com:me/mirror.git"]);
    let other = "git@example.com:me/other.git";
    ok(&mut rt, &key, |rt| rt.ref_op(&key, push(Some(other))));
    assert_eq!(
        remote(&rt, &key, "origin").push_urls,
        [other],
        "push URL: replaced"
    );
    // Cleared, again with several: pushes go to the fetch URL.
    repo.git(&["config", "--add", "remote.origin.pushurl", fork]);
    ok(&mut rt, &key, |rt| rt.ref_op(&key, push(None)));
    let listed = remote(&rt, &key, "origin");
    assert_eq!(listed.push_url, origin, "push URL: cleared");
    assert_eq!(listed.push_urls, [origin.as_str()]);
    assert_eq!(
        repo.git(&["config", "--get-all", "remote.origin.url"])
            .trim(),
        origin
    );

    // A remote on a known host has a home page; a local path has none.
    repo.git(&["remote", "add", "hub", "git@github.com:owner/repo.git"]);
    settle(&mut rt, &key);
    let state = rt.repo(&key).expect("open");
    assert_eq!(
        state.remote_web_page("hub"),
        Some((WebHost::GitHub, "https://github.com/owner/repo".to_owned())),
        "home page"
    );
    assert_eq!(state.remote_web_page("origin"), None, "a local path");
    assert_eq!(state.remote_web_page("missing"), None);
    repo.git(&["remote", "remove", "hub"]);

    // A self-hosted server: no page until its kind is set, then https on
    // its host; `none` turns a known host's pages off; unset goes back.
    repo.git(&["remote", "add", "work", "git@git.corp.example:team/app.git"]);
    settle(&mut rt, &key);
    let page = |rt: &Runtime, name: &str| rt.repo(&key).expect("open").remote_web_page(name);
    assert_eq!(page(&rt, "work"), None, "self-hosted, unset");
    let web_host = |name: &str, kind: Option<&str>| RefOp::SetRemoteWebHost {
        name: name.to_owned(),
        kind: kind.map(str::to_owned),
    };
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, web_host("work", Some("gitlab")))
    });
    assert_eq!(
        page(&rt, "work"),
        Some((
            WebHost::GitLab,
            "https://git.corp.example/team/app".to_owned()
        )),
        "self-hosted, set"
    );
    assert_eq!(
        remote(&rt, &key, "work").web_host.as_deref(),
        Some("gitlab")
    );
    ok(&mut rt, &key, |rt| rt.ref_op(&key, web_host("work", None)));
    assert_eq!(page(&rt, "work"), None, "self-hosted, unset again");
    ok(&mut rt, &key, |rt| rt.ref_op(&key, web_host("work", None)));
    repo.git(&["remote", "set-url", "work", "git@github.com:o/r.git"]);
    ok(&mut rt, &key, |rt| {
        rt.ref_op(&key, web_host("work", Some("none")))
    });
    assert_eq!(page(&rt, "work"), None, "a known host turned off");
    repo.git(&["remote", "remove", "work"]);

    // An added remote stays when its fetch fails.
    let nowhere = support::path_arg(&repo.sibling("nowhere.git"));
    let job = rt.add_remote(&key, "gone", &nowhere);
    assert!(finish(&mut rt, &key, job).is_some(), "the fetch fails");
    assert_eq!(
        remote(&rt, &key, "gone").fetch_url,
        nowhere,
        "the remote stays"
    );
    repo.git(&["remote", "remove", "gone"]);
    settle(&mut rt, &key);

    // Listed with their URLs, added, renamed, re-pointed and removed.
    let listed = remotes(&rt, &key);
    assert_eq!(listed.len(), 1, "list: {listed:?}");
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
    assert_eq!(names, ["origin", "team/backup"], "added");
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
    let backup = remote(&rt, &key, "backup");
    assert_eq!(
        (backup.fetch_url.as_str(), backup.push_url.as_str()),
        (elsewhere.as_str(), elsewhere.as_str()),
        "renamed and re-pointed"
    );
    // Removing origin also drops its remote-tracking branches and main's upstream.
    let remove = RefOp::RemoveRemote {
        name: "origin".into(),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, remove));
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.remotes(), ["backup"], "removed");
    assert!(state
        .refs()
        .expect("refs read")
        .iter()
        .all(|r| !r.name.starts_with("refs/remotes/origin/")));
    assert_eq!(state.branch("main").and_then(|r| r.upstream.clone()), None);
}

#[test]
fn web_pages_follow_what_the_remote_has() {
    use gitbello_core::runtime::TagOnRemote;
    use gitbello_core::web_links::WebHost;
    let repo = TestRepo::init();
    let pushed = repo.commit("src/a b.txt", "a\n", "first");
    repo.add_remote();
    repo.branch("local-only");
    repo.git(&["tag", "v1"]);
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
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    let github = |rt: &mut Runtime| {
        let set = RefOp::SetRemoteUrl {
            name: "origin".into(),
            url: "git@github.com:owner/repo.git".into(),
        };
        ok(rt, &key, |rt| rt.ref_op(&key, set));
    };

    // A remote at a local path has no web page.
    let local_page = rt.repo(&key).expect("open").commit_web_page(&pushed, None);
    assert_eq!(local_page, None, "local path");

    // Pages follow the remote a ref is on.
    github(&mut rt);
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
        Some(format!("{base}/releases/tag/v1")),
        "a tag before the remote's tags are known"
    );
    assert_eq!(
        repo_state.commit_web_page(&pushed, None),
        Some((WebHost::GitHub, format!("{base}/commit/{pushed}")))
    );
    assert_eq!(
        repo_state.commit_web_page(&pushed, Some("src/a b.txt")),
        Some((
            WebHost::GitHub,
            format!("{base}/blob/{pushed}/src/a%20b.txt")
        ))
    );

    // Commits are known from the refs; tags only once a fetch asked.
    let back = RefOp::SetRemoteUrl {
        name: "origin".into(),
        url: support::path_arg(&repo.sibling("remöte.git")),
    };
    ok(&mut rt, &key, |rt| rt.ref_op(&key, back.clone()));
    let local = repo.commit("b.txt", "b\n", "second");
    repo.git(&["tag", "local"]);
    repo.git(&["tag", "-f", "moved"]);
    settle(&mut rt, &key);
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.commit_on_remote(&pushed), Some(true), "known");
    assert_eq!(state.commit_on_remote(&local), Some(false), "known");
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
    github(&mut rt);
    let state = rt.repo(&key).expect("open");
    assert!(state.commit_web_page(&pushed, None).is_some(), "lacks");
    assert!(state.commit_web_page(&hotfix, None).is_some(), "lacks");
    assert_eq!(state.commit_web_page(&local, None), None, "lacks");
    assert_eq!(state.commit_web_page(&local, Some("b.txt")), None);
    assert!(state.ref_web_page("refs/tags/light").is_some());
    assert!(state.ref_web_page("refs/tags/moved").is_some());
    assert_eq!(state.ref_web_page("refs/tags/local"), None, "lacks");

    // Pushing (here, and from outside the app) and deleting update them.
    ok(&mut rt, &key, |rt| rt.ref_op(&key, back));
    ok(&mut rt, &key, |rt| rt.push_tag(&key, "local"));
    assert_eq!(tag(&rt, "local"), Some(TagOnRemote::Same), "pushed");
    ok(&mut rt, &key, |rt| {
        rt.delete_tag(&key, "light", Some("origin".into()))
    });
    assert_eq!(tag(&rt, "light"), Some(TagOnRemote::Missing), "deleted");
    repo.git(&["push", "--quiet", "origin", "main"]);
    settle(&mut rt, &key);
    assert_eq!(
        rt.repo(&key).expect("open").commit_on_remote(&local),
        Some(true),
        "pushed from outside"
    );
}

#[test]
fn remote_tags_are_kept_for_the_next_run_under_the_remotes_name() {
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
    let rename = |rt: &mut Runtime, key: &Path, old: &str, new: &str| {
        let rename = RefOp::RenameRemote {
            old: old.into(),
            new: new.into(),
        };
        ok(rt, key, |rt| rt.ref_op(key, rename));
        settle(rt, key);
    };

    // A fetch, then a rename in the same run: known under the new name.
    let (mut rt, key) = run();
    assert_eq!(tag(&rt, &key, "v1"), None, "nothing saved yet");
    ok(&mut rt, &key, |rt| rt.fetch(&key));
    settle(&mut rt, &key);
    assert_eq!(tag(&rt, &key, "v1"), Some(TagOnRemote::Same), "fetched");
    rename(&mut rt, &key, "origin", "up");
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.default_remote().as_deref(), Some("up"));
    assert_eq!(
        state.tag_on_remote("v1"),
        Some(TagOnRemote::Same),
        "known under the new name"
    );
    drop(rt);

    // The next run knows them before any fetch, commits included, saved
    // under the new name.
    let (mut rt, key) = run();
    assert_eq!(tag(&rt, &key, "v1"), Some(TagOnRemote::Same), "next run");
    assert_eq!(tag(&rt, &key, "local"), Some(TagOnRemote::Missing));
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.commit_on_remote(&hotfix), Some(true), "next run");
    // A push before any fetch adds to them, and is kept too.
    ok(&mut rt, &key, |rt| rt.push_tag(&key, "local"));
    assert_eq!(tag(&rt, &key, "local"), Some(TagOnRemote::Same), "pushed");
    settle(&mut rt, &key);
    drop(rt);

    // Renamed again before any fetch in this run: the saved list follows.
    let (mut rt, key) = run();
    assert_eq!(
        tag(&rt, &key, "local"),
        Some(TagOnRemote::Same),
        "the push was kept"
    );
    rename(&mut rt, &key, "up", "main-remote");
    assert_eq!(
        tag(&rt, &key, "v1"),
        Some(TagOnRemote::Same),
        "renamed before a fetch"
    );
    drop(rt);
    let (rt, key) = run();
    assert_eq!(
        tag(&rt, &key, "v1"),
        Some(TagOnRemote::Same),
        "kept renamed"
    );
    drop(rt);

    // Pointed elsewhere since: the saved list is not used.
    let other = support::path_arg(&repo.sibling("other.git"));
    repo.git(&["remote", "set-url", "main-remote", &other]);
    let (rt, key) = run();
    assert_eq!(tag(&rt, &key, "v1"), None, "pointed elsewhere");
    assert_eq!(
        rt.repo(&key).expect("open").commit_on_remote(&hotfix),
        Some(false),
        "pointed elsewhere"
    );
}

#[test]
fn nothing_is_known_or_synced_without_a_remote() {
    let repo = TestRepo::init();
    let oid = repo.commit("a.txt", "a\n", "first");
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);
    let state = rt.repo(&key).expect("open");
    assert_eq!(state.commit_on_remote(&oid), None, "no remote");
    assert_eq!(state.tag_on_remote("v1"), None);
    assert!(!state.can_fetch() && !state.can_pull() && !state.can_push());
    assert_eq!(state.default_remote(), None);
    assert_eq!(rt.fetch(&key), None, "nothing to fetch");
    assert_eq!(rt.pull(&key, None), None, "nothing to pull");
    assert_eq!(rt.push(&key, None), None, "nothing to push");
}

#[test]
fn the_last_fetch_of_each_remote_is_shared_and_kept() {
    /// Sets the time of the last fetch in `git_dir` to `time`.
    fn date_fetch(git_dir: &Path, time: u64) {
        let file = std::fs::File::options()
            .write(true)
            .open(git_dir.join("FETCH_HEAD"))
            .expect("fetched");
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(time))
            .expect("date");
    }
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let origin = repo.add_remote();
    let fork = repo.clone_remote(&origin, "förk");
    repo.git(&["remote", "add", "fork", &support::path_arg(&fork)]);
    let worktree = repo.add_worktree("topic", "wörktree");
    let git_dir = repo.path().join(".git");
    let topic_dir = git_dir.join("worktrees").join("wörktree");
    let cache = support::TempDir::new("fetch times");
    let run = || {
        let (mut rt, key) = open_keeping_tags(&repo, Some(cache.path().join("remote-tags")));
        let other = rt.open(&worktree);
        poll_until(&mut rt, |rt, _| {
            rt.repo(&other)
                .is_some_and(|s| s.refs().is_some() && s.remote_list().len() == 2)
        });
        for key in [&key, &other, &key] {
            settle(&mut rt, key);
        }
        (rt, key, other)
    };
    let last = |rt: &Runtime, key: &Path, name: &str| rt.repo(key).expect("open").last_fetch(name);

    // Never fetched, then fetched here: the other worktree knows too.
    let (mut rt, key, other) = run();
    assert_eq!(last(&rt, &key, "origin"), None);
    ok(&mut rt, &key, |rt| rt.fetch_remote(&key, "origin"));
    settle(&mut rt, &key);
    let first = last(&rt, &key, "origin").expect("fetched");
    assert_eq!(last(&rt, &other, "origin"), Some(first), "shared");
    assert_eq!(last(&rt, &key, "fork"), None, "each remote has its own");
    // Another remote's fetch replaces what git wrote of this one, and a
    // fetch that fails empties it.
    ok(&mut rt, &key, |rt| rt.fetch_remote(&key, "fork"));
    settle(&mut rt, &key);
    assert!(last(&rt, &other, "fork").is_some());
    assert_eq!(last(&rt, &key, "origin"), Some(first));
    let away = fork.with_extension("away");
    std::fs::rename(&fork, &away).expect("move the fork away");
    let fork_time = last(&rt, &key, "fork");
    let failed = rt.fetch_remote(&key, "fork");
    assert!(finish(&mut rt, &key, failed).is_some());
    settle(&mut rt, &key);
    assert_eq!(last(&rt, &key, "fork"), fork_time, "a failed fetch");
    drop(rt);

    // The next run knows them, and a fetch in a terminal that finds nothing
    // new counts, whichever worktree it ran in.
    let (rt, key, _) = run();
    assert_eq!(last(&rt, &key, "origin"), Some(first), "kept");
    assert_eq!(last(&rt, &key, "fork"), fork_time, "kept");
    drop(rt);
    repo.command_in(&worktree)
        .args(["fetch", "--quiet", "origin"])
        .run()
        .expect("fetch in the worktree");
    let later = u64::try_from(first).expect("after 1970") + 1000;
    date_fetch(&topic_dir, later);
    let (rt, key, other) = run();
    assert_eq!(last(&rt, &key, "origin"), i64::try_from(later).ok());
    assert_eq!(last(&rt, &other, "origin"), last(&rt, &key, "origin"));
    drop(rt);

    // A clone counts as a fetch.
    std::fs::rename(&away, &fork).expect("put the fork back");
    let (mut rt, _, _) = run();
    let clone = rt.open(&fork);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&clone).is_some_and(|s| s.refs().is_some())
    });
    settle(&mut rt, &clone);
    assert!(last(&rt, &clone, "origin").is_some(), "cloned");
}
