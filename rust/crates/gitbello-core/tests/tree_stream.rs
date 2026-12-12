//! All files mode with the host's list shown as a folder tree, on real
//! throwaway repositories: the cards follow the tree's order (folders
//! first) in History, Compare (filtered too) and a shelf, closed folders
//! keep their cards, closed Folded files groups still hide theirs, and a
//! mode flip orders them again.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::file_tree::{TreeBlock, TreeList};
use gitbello_core::folded::FoldGroup;
use gitbello_core::runtime::{Runtime, StreamEntry, StreamHost};
use support::rt::{open, poll_until, succeed};
use support::TestRepo;

const H: StreamHost = StreamHost::Commit;
const C: StreamHost = StreamHost::Compare;
const S: StreamHost = StreamHost::Shelf;

/// The flat lists' order (git's, by path).
const FLAT: [&str; 4] = ["a.txt", "b/x.txt", "c.txt", "c/y.txt"];
/// The tree's: folders first, then files.
const TREE: [&str; 4] = ["b/x.txt", "c/y.txt", "a.txt", "c.txt"];

/// `main` with the four files, then `topic` changing them all.
fn repo() -> (TestRepo, String) {
    let repo = TestRepo::init();
    for path in FLAT {
        repo.write(path, "base\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Base"]);
    repo.branch("topic");
    repo.checkout("topic");
    for path in FLAT {
        repo.write(path, "topic\n");
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Topic"]);
    let head = repo.head();
    (repo, head)
}

/// The host's entries as paths, groups as `[group N]`.
fn entries(rt: &Runtime, key: &Path, host: StreamHost) -> Vec<String> {
    let state = rt.repo(key).expect("test setup");
    let Some(list) = state.stream_list(host) else {
        return Vec::new();
    };
    (0..state.stream_entry_count(host))
        .map(
            |row| match state.stream_entry(host, row).expect("test setup") {
                StreamEntry::File { file, .. } => {
                    list.files()[file].path.to_string_lossy().replace('\\', "/")
                }
                StreamEntry::Group(g) => format!("[group {g}]"),
            },
        )
        .collect()
}

fn show_commit(rt: &mut Runtime, key: &Path, oid: &str) {
    rt.set_stream(key, H, true);
    rt.load_commit(key, oid);
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| {
            s.commit().is_some_and(|c| c.oid == oid) && s.stream_entry_count(H) > 0
        })
    });
}

fn compare(rt: &mut Runtime, key: &Path) {
    rt.set_stream(key, C, true);
    rt.open_compare(
        key,
        CompareRequest {
            left: "main".to_owned(),
            right: CompareSide::Rev("topic".to_owned()),
            mode: None,
        },
    );
    poll_until(rt, |rt, _| {
        rt.repo(key).is_some_and(|s| {
            s.compare().is_some_and(|c| !c.is_loading()) && s.stream_entry_count(C) > 0
        })
    });
}

#[test]
fn commit_cards_follow_the_tree_and_a_mode_flip() {
    let (repo, head) = repo();
    let (mut rt, key) = open(&repo);
    show_commit(&mut rt, &key, &head);
    assert_eq!(entries(&rt, &key, H), FLAT);
    let generation = rt.repo(&key).unwrap().stream_generation(H);

    rt.set_list_tree(TreeList::Commit, true).unwrap();
    assert_eq!(entries(&rt, &key, H), TREE, "the tree's order");
    assert_eq!(
        rt.repo(&key).unwrap().stream_generation(H),
        generation,
        "the same files keep their cards"
    );
    let order: Vec<String> = {
        let state = rt.repo(&key).unwrap();
        let list = state.stream_list(H).unwrap();
        state
            .stream_order(H)
            .iter()
            .map(|&f| list.files()[f].path.to_string_lossy().replace('\\', "/"))
            .collect()
    };
    assert_eq!(order, TREE, "Find and F7 step in the tree's order");

    // A closed folder keeps its card.
    assert!(rt.set_tree_folder_open(&key, TreeList::Commit, None, &TreeBlock::Files, "c", false));
    assert_eq!(entries(&rt, &key, H), TREE);

    rt.set_list_tree(TreeList::Commit, false).unwrap();
    assert_eq!(entries(&rt, &key, H), FLAT, "a list again");
}

#[test]
fn compare_cards_follow_the_tree_with_a_filter_on() {
    let (repo, _) = repo();
    let (mut rt, key) = open(&repo);
    rt.set_list_tree(TreeList::Compare, true).unwrap();
    compare(&mut rt, &key);
    assert_eq!(entries(&rt, &key, C), TREE);

    // The filter's items are positions among the files it shows: each
    // names its own file once.
    rt.set_compare_filter(&key, "c");
    assert_eq!(entries(&rt, &key, C), ["c/y.txt", "c.txt"]);
    rt.set_compare_filter(&key, "b/x");
    assert_eq!(entries(&rt, &key, C), ["b/x.txt"]);
    rt.set_compare_filter(&key, "");
    assert_eq!(entries(&rt, &key, C), TREE);

    // Off again: the cards follow the list's own order (Compare's files
    // come in git's diff order).
    rt.set_list_tree(TreeList::Compare, false).unwrap();
    assert_eq!(
        entries(&rt, &key, C),
        ["a.txt", "b/x.txt", "c/y.txt", "c.txt"]
    );
}

#[test]
fn a_closed_group_hides_its_cards_in_the_tree() {
    let (repo, _) = repo();
    repo.write("b/deps.lock", "lock\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Lock"]);
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![FoldGroup::new("Lockfiles", &["*.lock"])])
        .unwrap();
    rt.set_list_tree(TreeList::Compare, true).unwrap();
    compare(&mut rt, &key);
    assert_eq!(
        entries(&rt, &key, C),
        ["b/x.txt", "c/y.txt", "a.txt", "c.txt", "[group 0]"]
    );
}

#[test]
fn shelf_cards_follow_the_tree() {
    let (repo, _) = repo();
    for path in FLAT {
        repo.write(path, "shelved\n");
    }
    let (mut rt, key) = open(&repo);
    let job = rt.shelve(&key, FLAT.iter().map(PathBuf::from).collect(), "work");
    succeed(&mut rt, &key, job);
    let oid = rt.repo(&key).unwrap().shelves()[0].oid.clone();
    rt.set_list_tree(TreeList::Shelf, true).unwrap();
    rt.set_stream(&key, S, true);
    rt.set_stream_shelf(&key, Some(&oid));
    rt.load_shelf_files(&key, &oid).expect("load");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).unwrap().stream_entry_count(S) == 4
    });
    assert_eq!(entries(&rt, &key, S), TREE);
    rt.set_list_tree(TreeList::Shelf, false).unwrap();
    assert_eq!(entries(&rt, &key, S), FLAT);
}
