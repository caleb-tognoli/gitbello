//! File lists as a folder tree in the runtime: Changes, a commit's files,
//! Compare and a shelf's files, on real temporary repositories.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::changes::ChangeFilter;
use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::config::Config;
use gitbello_core::file_tree::{FileTree, TreeBlock, TreeList, TreeRow};
use gitbello_core::folded::{FoldGroup, FoldList, FoldedRows};
use gitbello_core::runtime::{PageOf, RepoState, Runtime, RuntimeEvent};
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

/// The files of a page with their counts (`path +a -r`, the path alone
/// without a count), then its totals.
fn page(
    rt: &Runtime,
    key: &Path,
    list: TreeList,
    shelf: Option<&str>,
    of: &PageOf,
) -> (Vec<String>, Option<(u64, u64)>) {
    let state = rt.repo(key).expect("open repository");
    let rows = state
        .page_items(list, shelf, of)
        .iter()
        .map(|&item| {
            let path = state.tree_item_path(list, shelf, item).expect("path");
            let path = path.to_string_lossy().replace('\\', "/");
            match state.page_count(list, shelf, item) {
                Some((a, r)) => format!("{path} +{a} -{r}"),
                None => path,
            }
        })
        .collect();
    (rows, state.page_totals(list, shelf, of))
}

/// Counts the page's lines and waits for them.
fn count_page(rt: &mut Runtime, key: &Path, list: TreeList, shelf: Option<&str>, of: &PageOf) {
    rt.load_page_counts(key, list, shelf, of).expect("counting");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::PageCounted { list: l, .. } if *l == list))
    });
}

#[test]
fn a_group_and_a_folder_list_their_files_with_line_counts() {
    let repo = TestRepo::init();
    repo.write("src/ui/a.txt", "one\ntwo\n");
    repo.write("src/staged.txt", "s\n");
    repo.write("web/yarn.lock", "l1\nl2\n");
    repo.write("top.txt", "t\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Base"]);
    repo.write("src/ui/a.txt", "one\nTWO\nthree\n");
    repo.write("web/yarn.lock", "l1\n");
    repo.write("top.txt", "T\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "Edit"]);
    let edit = repo.head();
    repo.write("src/ui/a.txt", "one\n");
    repo.write("src/ui/new.txt", "n1\nn2\nno newline");
    std::fs::write(repo.path().join("src/logo.bin"), b"\0\0").unwrap();
    repo.write("web/yarn.lock", "l1\nl2\nl3\n");
    repo.write("top.txt", "again\n");
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![FoldGroup::new("Lockfiles", &["*.lock"])])
        .unwrap();
    for list in TreeList::ALL {
        rt.set_list_tree(list, true).unwrap();
    }
    let locks = PageOf::Group("Lockfiles".to_owned());
    let src = PageOf::Folder(TreeBlock::Files, "src".to_owned());

    // Changes: the files show before their lines are counted, a closed
    // group's and a closed folder's too.
    let changes = TreeList::Changes;
    let shown = ["src/ui/a.txt", "src/ui/new.txt", "src/logo.bin"];
    assert_eq!(
        page(&rt, &key, changes, None, &src),
        (shown.map(str::to_owned).to_vec(), None)
    );
    count_page(&mut rt, &key, changes, None, &src);
    rt.set_tree_folder_open(&key, changes, None, &TreeBlock::Files, "src", false);
    let counted = |rows: &[&str], totals| {
        let rows: Vec<String> = rows.iter().map(|r| (*r).to_owned()).collect();
        (rows, Some(totals))
    };
    assert_eq!(
        page(&rt, &key, changes, None, &src),
        counted(
            &["src/ui/a.txt +0 -2", "src/ui/new.txt +3 -0", "src/logo.bin"],
            (3, 2)
        )
    );
    assert_eq!(
        page(&rt, &key, changes, None, &locks),
        counted(&["web/yarn.lock +2 -0"], (2, 0))
    );
    // Everything under a folder, in a closed group too, as a tree or not.
    let under = |folder: &str| PageOf::Under(folder.to_owned());
    for tree in [false, true] {
        rt.set_list_tree(changes, tree).unwrap();
        let (mut rows, totals) = page(&rt, &key, changes, None, &under("src/"));
        rows.sort();
        assert_eq!(
            (rows, totals),
            counted(
                &["src/logo.bin", "src/ui/a.txt +0 -2", "src/ui/new.txt +3 -0"],
                (3, 2)
            )
        );
        assert_eq!(
            page(&rt, &key, changes, None, &under("web")),
            counted(&["web/yarn.lock +2 -0"], (2, 0))
        );
        assert_eq!(page(&rt, &key, changes, None, &under("we")).0.len(), 0);
    }
    // A page of nothing listed any more is empty.
    let gone = PageOf::Folder(TreeBlock::Files, "gone".to_owned());
    assert_eq!(page(&rt, &key, changes, None, &gone), (Vec::new(), None));

    // A commit's and a comparison's files carry their counts.
    load_commit(&mut rt, &key, &edit);
    rt.open_compare(
        &key,
        CompareRequest {
            left: format!("{edit}^"),
            right: CompareSide::Rev(edit.clone()),
            mode: None,
        },
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.file_tree(TreeList::Compare, None))
            .is_some_and(|t| !t.is_empty())
    });
    for list in [TreeList::Commit, TreeList::Compare] {
        assert_eq!(rt.load_page_counts(&key, list, None, &src), None);
        assert_eq!(
            page(&rt, &key, list, None, &src),
            counted(&["src/ui/a.txt +2 -1"], (2, 1)),
            "{list:?}"
        );
        assert_eq!(
            page(&rt, &key, list, None, &locks),
            counted(&["web/yarn.lock +0 -1"], (0, 1)),
            "{list:?}"
        );
    }

    // A shelf's: its new files, and one whose staged edit the working copy
    // took back.
    repo.write("src/staged.txt", "s\nmore\n");
    repo.git(&["add", "src/staged.txt"]);
    repo.write("src/staged.txt", "s\n");
    repo.git(&["stash", "push", "--quiet", "--include-untracked"]);
    let oid = repo.git(&["rev-parse", "stash@{0}"]).trim().to_owned();
    rt.load_shelf_files(&key, &oid).expect("load");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.shelf_files(&oid)).is_some()
    });
    let shelf = TreeList::Shelf;
    count_page(&mut rt, &key, shelf, Some(&oid), &src);
    assert_eq!(
        page(&rt, &key, shelf, Some(&oid), &src),
        counted(
            &[
                "src/ui/a.txt +0 -2",
                "src/ui/new.txt +3 -0",
                "src/logo.bin",
                "src/staged.txt +1 -0"
            ],
            (4, 2)
        )
    );
    assert_eq!(
        page(&rt, &key, shelf, Some(&oid), &under("src/ui/")),
        counted(&["src/ui/a.txt +0 -2", "src/ui/new.txt +3 -0"], (3, 2))
    );
    assert_eq!(
        rt.load_page_counts(&key, shelf, Some(&oid), &src),
        None,
        "a shelf is counted once"
    );
}
