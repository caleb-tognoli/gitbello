//! Repository → Tags…: the tag listing with its messages and remote states,
//! tags only the remote has, fetching one tag, pushing several and deleting
//! one on the remote only, on temporary repositories with a bare remote.

use crate::support;

use std::path::Path;

use gitbello_core::runtime::{Runtime, RuntimeEvent, TagRow, TagState};
use support::rt::{ok, open, poll_until, settle};
use support::TestRepo;

/// Reads the listing and waits for it.
fn rows(rt: &mut Runtime, key: &Path) -> Vec<TagRow> {
    rt.load_tags(key).expect("the read should start");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::TagsLoaded { .. }))
    });
    rt.repo(key).expect("open").tag_rows().expect("loaded")
}

fn row<'a>(rows: &'a [TagRow], name: &str) -> &'a TagRow {
    rows.iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no row {name} in {rows:?}"))
}

fn names(rows: &[TagRow]) -> Vec<&str> {
    rows.iter().map(|r| r.name.as_str()).collect()
}

/// The tags the bare remote has.
fn remote_tags(repo: &TestRepo) -> String {
    repo.git(&["ls-remote", "--tags", "origin"])
}

#[test]
fn tags_list_their_kind_date_message_and_tagger_newest_first() {
    let repo = TestRepo::init();
    let first = repo.commit("a.txt", "a\n", "First commit");
    repo.git(&["tag", "light"]);
    repo.commit("b.txt", "b\n", "Second commit");
    repo.git(&[
        "tag",
        "-a",
        "v1.0",
        "-m",
        "Release one",
        "-m",
        "Notes\nmore",
    ]);
    // A lightweight tag on the older commit, made last: its commit's date counts.
    repo.git(&["tag", "old-light", &first]);
    let (mut rt, key) = open(&repo);
    let rows = rows(&mut rt, &key);
    assert_eq!(names(&rows), ["v1.0", "old-light", "light"], "{rows:?}");
    let annotated = row(&rows, "v1.0");
    assert!(annotated.annotated);
    assert_eq!(annotated.subject, "Release one");
    assert_eq!(annotated.tagger, "Ada Lövelace");
    assert_eq!(
        annotated.commit,
        repo.head(),
        "the commit, not the tag object"
    );
    let light = row(&rows, "light");
    assert!(!light.annotated);
    assert_eq!(light.subject, "First commit");
    assert!(light.tagger.is_empty());
    assert_eq!(light.date, row(&rows, "old-light").date);
    assert!(annotated.date > light.date, "the tagger's date");

    let state = rt.repo(&key).expect("open");
    let info = state.tag_info("v1.0").expect("listed");
    assert_eq!(info.body, "Notes\nmore");
    assert_eq!(info.tagger_email, "ada@example.com");
    // No remote: nothing is known of one.
    assert!(rows.iter().all(|r| r.state == TagState::Unknown));
    assert!(!state.remote_tags_known());
    assert_eq!(state.local_only_tags(), None);
}

/// A repository with a remote holding `pushed` (as here), `moved` (at an
/// older commit), `gone` (deleted here, its commit here) and `far` (made in
/// another clone on a commit this repository lacks), and local tags
/// `local` and `local2`.
fn with_remote_tags() -> TestRepo {
    let repo = TestRepo::init();
    let older = repo.commit("a.txt", "a\n", "Older commit");
    let remote = repo.add_remote();
    // Without this a fetch brings back every remote tag whose commit is here.
    repo.git(&["config", "remote.origin.tagOpt", "--no-tags"]);
    repo.commit("b.txt", "b\n", "Newer commit");
    repo.git(&["push", "--quiet", "origin", "main"]);
    repo.git(&["tag", "-a", "pushed", "-m", "Pushed release"]);
    repo.git(&["tag", "moved", &older]);
    repo.git(&["tag", "gone"]);
    repo.git(&["push", "--quiet", "origin", "pushed", "moved", "gone"]);
    repo.git(&["tag", "-f", "moved"]);
    repo.git(&["tag", "-d", "gone"]);
    repo.git(&["tag", "local"]);
    repo.git(&["tag", "local2", &older]);
    // A tag on a commit only another clone made.
    let other = repo.sibling("other clone");
    repo.git(&[
        "clone",
        "--quiet",
        &support::path_arg(&remote),
        &support::path_arg(&other),
    ]);
    let other_git = |args: &[&str]| {
        let mut all = vec!["-C", other.to_str().expect("utf-8 path")];
        all.extend_from_slice(args);
        repo.git(&all);
    };
    other_git(&["commit", "--quiet", "--allow-empty", "-m", "Far commit"]);
    other_git(&["tag", "far"]);
    other_git(&["push", "--quiet", "origin", "far"]);
    repo
}

#[test]
fn remote_states_follow_fetches_pushes_and_deletes() {
    let repo = with_remote_tags();
    let (mut rt, key) = open(&repo);
    settle(&mut rt, &key);

    // Before a fetch: no states, and Push all has nothing to go on.
    let before = rows(&mut rt, &key);
    assert!(
        before.iter().all(|r| r.state == TagState::Unknown),
        "before a fetch"
    );
    assert_eq!(names(&before), ["pushed", "moved", "local", "local2"]);
    assert_eq!(
        rt.push_tags(&key, &["local".to_owned()]),
        None,
        "not before the remote's tags are known"
    );

    // Fetched: states follow the remote, remote-only tags are listed.
    ok(&mut rt, &key, |rt| rt.fetch(&key));
    let rows_now = rows(&mut rt, &key);
    assert_eq!(row(&rows_now, "pushed").state, TagState::Pushed, "peeled");
    assert_eq!(row(&rows_now, "local").state, TagState::Local);
    assert_eq!(row(&rows_now, "local2").state, TagState::Local);
    assert_eq!(row(&rows_now, "moved").state, TagState::Differs);
    let gone = row(&rows_now, "gone");
    assert_eq!(gone.state, TagState::RemoteOnly, "remote only");
    assert_eq!(gone.subject, "Newer commit", "its commit is here");
    assert!(gone.date.is_some());
    // `far`'s commit is on no branch: the fetch did not bring it.
    let far = row(&rows_now, "far");
    assert_eq!(far.state, TagState::RemoteOnly, "remote only, far");
    assert!(far.subject.is_empty() && far.date.is_none(), "{far:?}");
    assert_eq!(
        rows_now.last().map(|r| r.name.as_str()),
        Some("far"),
        "undated last"
    );
    let state = rt.repo(&key).expect("open");
    assert!(state.remote_tags_known());
    assert_eq!(
        state.local_only_tags(),
        Some(vec!["local".to_owned(), "local2".to_owned()])
    );

    // Fetching one tag brings only it.
    ok(&mut rt, &key, |rt| rt.fetch_tag(&key, "far"));
    assert!(repo.git(&["tag", "--list"]).contains("far"), "fetch one");
    assert!(
        !repo.git(&["tag", "--list"]).contains("gone"),
        "fetch one: only the one"
    );
    let rows_now = rows(&mut rt, &key);
    let far = row(&rows_now, "far");
    assert_eq!(far.state, TagState::Pushed, "fetch one");
    assert_eq!(far.subject, "Far commit", "fetch one");
    assert_eq!(row(&rows_now, "gone").state, TagState::RemoteOnly);

    // Push all pushes the local tags in one push and never forces one that
    // differs.
    let moved_there = repo.git(&["ls-remote", "origin", "refs/tags/moved"]);
    let wanted = ["local", "local2", "moved", "pushed"].map(str::to_owned);
    ok(&mut rt, &key, |rt| rt.push_tags(&key, &wanted));
    let there = remote_tags(&repo);
    assert!(
        there.contains("refs/tags/local\n") || there.contains("refs/tags/local\r"),
        "push all: {there}"
    );
    assert!(there.contains("refs/tags/local2"), "push all: {there}");
    assert_eq!(
        repo.git(&["ls-remote", "origin", "refs/tags/moved"]),
        moved_there,
        "never forced"
    );
    let rows_now = rows(&mut rt, &key);
    assert_eq!(row(&rows_now, "local").state, TagState::Pushed, "push all");
    assert_eq!(row(&rows_now, "local2").state, TagState::Pushed, "push all");
    assert_eq!(row(&rows_now, "moved").state, TagState::Differs, "push all");
    assert_eq!(rt.repo(&key).expect("open").local_only_tags(), Some(vec![]));
    assert_eq!(
        rt.push_tags(&key, &["moved".to_owned()]),
        None,
        "nothing left"
    );

    // Deleting on the remote only keeps the local tag.
    ok(&mut rt, &key, |rt| rt.delete_remote_tag(&key, "gone"));
    ok(&mut rt, &key, |rt| rt.delete_remote_tag(&key, "pushed"));
    let there = remote_tags(&repo);
    assert!(!there.contains("refs/tags/gone"), "delete: {there}");
    assert!(!there.contains("refs/tags/pushed"), "delete: {there}");
    assert!(
        repo.git(&["tag", "--list"]).contains("pushed"),
        "delete: local kept"
    );
    let rows_now = rows(&mut rt, &key);
    assert!(!names(&rows_now).contains(&"gone"), "delete");
    assert_eq!(row(&rows_now, "pushed").state, TagState::Local, "delete");
}
