//! File lists as a folder tree in the runtime: Changes, a commit's files,
//! Compare and a shelf's files, on real temporary repositories.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::changes::ChangeFilter;
use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::config::Config;
use gitbello_core::file_tree::{FileTree, TreeBlock, TreeList, TreeRow};
use gitbello_core::folded::{FoldGroup, FoldList, FoldedRows};
use gitbello_core::runtime::{RepoState, Runtime, RuntimeEvent};
use support::rt::{open, poll_until};
use support::TestRepo;

/// Each row as `depth + text`: a folder `name/ (count)` (`+` when
/// closed), a file by path, a group `[name count]`.
fn describe(
    tree: &FileTree,
    folded: Option<&FoldedRows>,
    path_of: impl Fn(usize) -> PathBuf,
) -> Vec<String> {
    (0..tree.len())
        .map(|r| {
            let text = match tree.row(r).expect("row") {
                TreeRow::Item(i) => path_of(i).to_string_lossy().replace('\\', "/"),
                TreeRow::Group(g) => {
                    let group = folded.and_then(|f| f.group(g)).expect("group");
                    format!("[{} {}]", group.name, group.items.len())
                }
                TreeRow::Folder(f) => {
                    let f = tree.folder(f).expect("folder");
                    let mark = if f.open { "" } else { " +" };
                    format!("{}/ ({}){mark}", f.name, f.items.len())
                }
            };
            format!("{}{text}", "  ".repeat(tree.depth(r)))
        })
        .collect()
}

fn changes(rt: &Runtime, key: &Path) -> Vec<String> {
    let state = rt.repo(key).expect("open repository");
    let status = state.changes_status().expect("status");
    describe(state.changes().tree(), Some(state.changes().rows()), |i| {
        status.changes[i].path.clone()
    })
}

fn commit(rt: &Runtime, key: &Path) -> Vec<String> {
    let state = rt.repo(key).expect("open repository");
    let commit = state.commit().expect("commit");
    describe(state.commit_tree(), Some(state.commit_rows()), |i| {
        commit.files[i].path.clone()
    })
}

fn load_commit(rt: &mut Runtime, key: &Path, oid: &str) {
    rt.load_commit(key, oid);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(RepoState::commit)
            .is_some_and(|c| c.oid == oid)
    });
}

#[test]
fn changes_show_each_block_as_a_tree() {
    let repo = TestRepo::init();
    repo.commit(".gitignore", "build/\n", "ignore");
    repo.commit("src/main.rs", "a\n", "base");
    repo.start_conflicting_merge("src/core/merge.rs");
    repo.write("src/main.rs", "b\n");
    repo.write("src/ui/view.rs", "v\n");
    repo.write("docs/guide.md", "g\n");
    repo.write("web/yarn.lock", "l\n");
    repo.write("readme.md", "r\n");
    repo.write("build/out.o", "o\n");
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![FoldGroup::new("Lockfiles", &["*.lock"])])
        .unwrap();
    rt.set_fold_open(&key, FoldList::Changes, "Lockfiles", true);
    rt.set_change_filter(
        &key,
        ChangeFilter {
            ignored: true,
            ..ChangeFilter::default()
        },
    );
    poll_until(&mut rt, |rt, _| rt.ignore_rules(&key).is_some());
    let flat = changes(&rt, &key);
    assert_eq!(
        flat,
        [
            "src/core/merge.rs",
            "docs/guide.md",
            "readme.md",
            "src/main.rs",
            "src/ui/view.rs",
            "[Lockfiles 1]",
            "web/yarn.lock",
            "build",
        ]
    );

    rt.set_list_tree(TreeList::Changes, true).unwrap();
    let events = rt.poll();
    assert!(events.iter().any(|e| matches!(
        e,
        RuntimeEvent::FileTreeChanged { repo, list: TreeList::Changes } if *repo == key
    )));
    assert_eq!(
        changes(&rt, &key),
        [
            "src/core/ (1)",
            "  src/core/merge.rs",
            "docs/ (1)",
            "  docs/guide.md",
            "src/ (2)",
            "  ui/ (1)",
            "    src/ui/view.rs",
            "  src/main.rs",
            "readme.md",
            "[Lockfiles 1]",
            "  web/ (1)",
            "    web/yarn.lock",
            "build",
        ]
    );

    // Closing src among the files leaves the conflicts' src/core open, and
    // the next status keeps it closed.
    assert!(rt.set_tree_folder_open(
        &key,
        TreeList::Changes,
        None,
        &TreeBlock::Files,
        "src",
        false
    ));
    repo.write("src/new.rs", "n\n");
    support::rt::settle(&mut rt, &key);
    let rows = changes(&rt, &key);
    assert_eq!(
        rows[..5],
        [
            "src/core/ (1)",
            "  src/core/merge.rs",
            "docs/ (1)",
            "  docs/guide.md",
            "src/ (3) +"
        ]
    );
    let state = rt.repo(&key).unwrap();
    let tree = state.changes().tree();
    let main = state
        .tree_item_of(TreeList::Changes, None, Path::new("src/main.rs"))
        .unwrap();
    assert_eq!(tree.row_of_item(main), None);

    // Revealing a file opens its folders.
    assert!(rt.reveal_tree_path(&key, TreeList::Changes, None, Path::new("src/ui/view.rs")));
    let state = rt.repo(&key).unwrap();
    assert!(state.changes().tree().row_of_item(main).is_some());

    // Tree off gives the flat rows back.
    rt.set_list_tree(TreeList::Changes, false).unwrap();
    assert_eq!(
        changes(&rt, &key)[..2],
        ["src/core/merge.rs", "docs/guide.md"]
    );
    assert!(!rt.list_tree(TreeList::Changes));
}

#[test]
fn a_filter_opens_every_folder_until_it_is_cleared() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.write("src/ui/view.rs", "v\n");
    repo.write("src/main.rs", "m\n");
    let (mut rt, key) = open(&repo);
    rt.set_list_tree(TreeList::Changes, true).unwrap();
    rt.set_tree_folder_open(
        &key,
        TreeList::Changes,
        None,
        &TreeBlock::Files,
        "src",
        false,
    );
    assert_eq!(changes(&rt, &key), ["src/ (2) +"]);

    let filter = |text: &str| ChangeFilter {
        text: text.into(),
        ..ChangeFilter::default()
    };
    rt.set_change_filter(&key, filter("view"));
    assert_eq!(changes(&rt, &key), ["src/ui/ (1)", "  src/ui/view.rs"]);
    // A closing during the filter lasts until the text changes.
    rt.set_tree_folder_open(
        &key,
        TreeList::Changes,
        None,
        &TreeBlock::Files,
        "src/ui",
        false,
    );
    assert_eq!(changes(&rt, &key), ["src/ui/ (1) +"]);
    rt.set_change_filter(&key, filter("vie"));
    assert_eq!(changes(&rt, &key), ["src/ui/ (1)", "  src/ui/view.rs"]);
    // Cleared, the folders closed before come back.
    rt.set_change_filter(&key, filter(""));
    assert_eq!(changes(&rt, &key), ["src/ (2) +"]);
}

#[test]
fn a_commits_closed_folders_are_kept_across_commits() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.write("src/one.rs", "1\n");
    repo.write("lib/x.rs", "x\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "first"]);
    let first = repo.head();
    repo.write("src/two.rs", "2\n");
    repo.write("docs/y.md", "y\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "second"]);
    let second = repo.head();

    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    config.file_tree.commit = true;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    let key = rt.open(repo.path());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    });
    assert!(rt.list_tree(TreeList::Commit));
    load_commit(&mut rt, &key, &first);
    assert_eq!(
        commit(&rt, &key),
        ["lib/ (1)", "  lib/x.rs", "src/ (1)", "  src/one.rs"]
    );
    rt.set_tree_folder_open(
        &key,
        TreeList::Commit,
        None,
        &TreeBlock::Files,
        "src",
        false,
    );
    load_commit(&mut rt, &key, &second);
    assert_eq!(
        commit(&rt, &key),
        ["docs/ (1)", "  docs/y.md", "src/ (1) +"]
    );

    // Collapse all and Expand all act on the folders shown now.
    assert!(rt.set_tree_folders_open(&key, TreeList::Commit, None, false));
    assert_eq!(commit(&rt, &key), ["docs/ (1) +", "src/ (1) +"]);
    load_commit(&mut rt, &key, &first);
    assert_eq!(commit(&rt, &key)[..2], ["lib/ (1)", "  lib/x.rs"]);
    assert!(rt.set_tree_folders_open(&key, TreeList::Commit, None, true));
    assert_eq!(commit(&rt, &key).len(), 4);

    // The stream's entries keep the flat rows in this batch.
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.commit_rows().len(), 2);
    assert_eq!(state.commit_tree().ordered_entries().len(), 2);
}

#[test]
fn compare_and_shelf_files_show_as_trees() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    repo.write("src/ui/view.rs", "v\n");
    repo.write("src/main.rs", "m\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "second"]);
    repo.write("src/main.rs", "changed\n");
    repo.write("notes/todo.md", "t\n");
    repo.git(&["add", "-A"]);
    repo.git(&["stash", "push", "--quiet", "-m", "wip"]);
    let (mut rt, key) = open(&repo);
    rt.set_list_tree(TreeList::Compare, true).unwrap();
    rt.set_list_tree(TreeList::Shelf, true).unwrap();

    rt.open_compare(
        &key,
        CompareRequest {
            left: "HEAD~1".to_owned(),
            right: CompareSide::Rev("HEAD".to_owned()),
            mode: None,
        },
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.compare())
            .is_some_and(|c| !c.is_loading() && c.comparison().is_some())
    });
    let compare = |rt: &Runtime| {
        let compare = rt.repo(&key).unwrap().compare().unwrap();
        describe(compare.tree(), Some(compare.rows()), |i| {
            compare.shown_file(i).unwrap().path.clone()
        })
    };
    assert_eq!(
        compare(&rt),
        [
            "src/ (2)",
            "  ui/ (1)",
            "    src/ui/view.rs",
            "  src/main.rs"
        ]
    );
    rt.set_tree_folder_open(
        &key,
        TreeList::Compare,
        None,
        &TreeBlock::Files,
        "src/ui",
        false,
    );
    assert_eq!(compare(&rt), ["src/ (2)", "  ui/ (1) +", "  src/main.rs"]);
    rt.set_compare_filter(&key, "view");
    assert_eq!(compare(&rt), ["src/ui/ (1)", "  src/ui/view.rs"]);
    rt.set_compare_filter(&key, "");
    assert_eq!(compare(&rt), ["src/ (2)", "  ui/ (1) +", "  src/main.rs"]);

    let oid = rt.repo(&key).unwrap().shelves()[0].oid.clone();
    rt.load_shelf_files(&key, &oid).expect("load");
    poll_until(&mut rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::ShelfLoaded { oid: id, .. } if *id == oid))
    });
    let shelf = |rt: &Runtime| {
        let state = rt.repo(&key).unwrap();
        let files = state.shelf_files(&oid).unwrap();
        describe(state.shelf_tree(&oid).unwrap(), None, |i| {
            files[i].path.clone()
        })
    };
    assert_eq!(
        shelf(&rt),
        ["notes/ (1)", "  notes/todo.md", "src/ (1)", "  src/main.rs"]
    );
    rt.set_tree_folder_open(
        &key,
        TreeList::Shelf,
        Some(&oid),
        &TreeBlock::Files,
        "notes",
        false,
    );
    assert_eq!(shelf(&rt), ["notes/ (1) +", "src/ (1)", "  src/main.rs"]);
    rt.set_list_tree(TreeList::Shelf, false).unwrap();
    assert_eq!(shelf(&rt), ["notes/todo.md", "src/main.rs"]);
}

#[test]
fn tree_modes_are_saved_in_the_config() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "base");
    let dir = support::TempDir::new("tree-config");
    let path = dir.path().join("config.toml");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, Some(path.clone()), repo.app_runner());
    rt.set_list_tree(TreeList::Compare, true).unwrap();
    let saved = Config::load(&path).unwrap();
    assert!(saved.file_tree.compare);
    assert!(!saved.file_tree.changes);
}
