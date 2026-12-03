//! Folded files (docs/FOLDED_FILES.md) in the runtime: the Changes list, a
//! commit's files and Compare fold matching files under their groups, on
//! real temporary repositories.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::changes::ChangeFilter;
use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::folded::{FoldGroup, FoldList, FoldedRows, ListRow};
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{open, poll_until};
use support::TestRepo;

fn lockfiles() -> FoldGroup {
    FoldGroup::new("Lockfiles", &["*.lock"])
}

/// Each row as text: a file's path, or `[name count open|closed]`.
fn describe(rows: &FoldedRows, path_of: impl Fn(usize) -> PathBuf) -> Vec<String> {
    rows.rows()
        .iter()
        .map(|row| match *row {
            ListRow::Item(i) => path_of(i).to_string_lossy().replace('\\', "/"),
            ListRow::Group(g) => {
                let group = &rows.groups()[g];
                let state = if group.open { "open" } else { "closed" };
                format!("[{} {} {state}]", group.name, group.items.len())
            }
        })
        .collect()
}

fn changes_rows(rt: &Runtime, key: &Path) -> Vec<String> {
    let state = rt.repo(key).expect("open repository");
    let status = state.changes_status().expect("status");
    describe(state.changes().rows(), |i| status.changes[i].path.clone())
}

#[test]
fn changes_fold_files_after_the_others_and_open_on_demand() {
    let repo = TestRepo::init();
    repo.commit("a.rs", "a\n", "base");
    repo.write("a.rs", "b\n");
    repo.write("Cargo.lock", "lock\n");
    repo.write("web/yarn.lock", "lock\n");
    repo.write("z.rs", "z\n");
    let (mut rt, key) = open(&repo);
    assert_eq!(
        changes_rows(&rt, &key),
        ["Cargo.lock", "a.rs", "web/yarn.lock", "z.rs"]
    );

    rt.set_global_folded(vec![lockfiles()]).unwrap();
    let events = rt.poll();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::FoldedChanged { repo } if *repo == key)),
        "{events:#?}"
    );
    assert_eq!(
        changes_rows(&rt, &key),
        ["a.rs", "z.rs", "[Lockfiles 2 closed]"]
    );
    // Folding changes what is listed, not what is committed or counted.
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.changes().total(), 4);
    assert_eq!(state.changes().len(), 4);
    assert_eq!(state.pick_summary().total, 4);

    assert!(rt.set_fold_open(&key, FoldList::Changes, "Lockfiles", true));
    assert!(!rt.set_fold_open(&key, FoldList::Changes, "Lockfiles", true));
    assert_eq!(
        changes_rows(&rt, &key),
        [
            "a.rs",
            "z.rs",
            "[Lockfiles 2 open]",
            "Cargo.lock",
            "web/yarn.lock"
        ]
    );
    rt.set_fold_open(&key, FoldList::Changes, "Lockfiles", false);

    // A filter opens the groups holding matches, until it is cleared.
    let filter = ChangeFilter {
        text: "yarn".into(),
        ..ChangeFilter::default()
    };
    rt.set_change_filter(&key, filter);
    assert_eq!(
        changes_rows(&rt, &key),
        ["[Lockfiles 1 open]", "web/yarn.lock"]
    );
    rt.set_change_filter(&key, ChangeFilter::default());
    assert_eq!(
        changes_rows(&rt, &key),
        ["a.rs", "z.rs", "[Lockfiles 2 closed]"]
    );

    // The rows follow the next status.
    repo.write("go.sum.lock", "x\n");
    support::rt::settle(&mut rt, &key);
    assert_eq!(
        changes_rows(&rt, &key),
        ["a.rs", "z.rs", "[Lockfiles 3 closed]"]
    );
    assert_eq!(rt.repo(&key).unwrap().folded_count(&lockfiles()), 3);
}

#[test]
fn repository_groups_come_first_and_global_ones_can_be_off_here() {
    let repo = TestRepo::init();
    repo.commit("a.rs", "a\n", "base");
    repo.write("Cargo.lock", "lock\n");
    repo.write("yarn.lock", "lock\n");
    repo.write("a.snap", "snap\n");
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();
    let mine = FoldGroup::new("Mine", &["Cargo.lock", "*.snap"]);
    rt.set_repo_folded(&key, vec![mine.clone()], Vec::new())
        .unwrap();
    assert_eq!(
        changes_rows(&rt, &key),
        ["[Mine 2 closed]", "[Lockfiles 1 closed]"]
    );
    let settings = rt.folded_settings(&key);
    assert_eq!(settings.repo, std::slice::from_ref(&mine));
    assert_eq!(settings.global, [lockfiles()]);

    rt.set_repo_folded(&key, vec![mine], vec!["Lockfiles".into()])
        .unwrap();
    assert_eq!(changes_rows(&rt, &key), ["yarn.lock", "[Mine 2 closed]"]);
    assert_eq!(rt.folded_settings(&key).global_off, ["Lockfiles"]);

    let mut off = FoldGroup::new("Mine", &["*"]);
    off.on = false;
    rt.set_repo_folded(&key, vec![off], Vec::new()).unwrap();
    assert_eq!(changes_rows(&rt, &key), ["a.snap", "[Lockfiles 2 closed]"]);
}

#[test]
fn dont_fold_here_switches_the_folding_group_off_in_this_repository() {
    let repo = TestRepo::init();
    repo.commit(
        "a.rs", "a
", "base",
    );
    repo.write(
        "Cargo.lock",
        "lock
",
    );
    repo.write(
        "a.snap", "snap
",
    );
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();
    rt.set_repo_folded(
        &key,
        vec![FoldGroup::new("Snapshots", &["*.snap"])],
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        changes_rows(&rt, &key),
        ["[Snapshots 1 closed]", "[Lockfiles 1 closed]"]
    );

    // The repository's own group is switched off; a global one only here.
    assert!(rt.fold_off_here(&key, "Snapshots").unwrap());
    assert!(rt.fold_off_here(&key, "Lockfiles").unwrap());
    assert_eq!(changes_rows(&rt, &key), ["Cargo.lock", "a.snap"]);
    let settings = rt.folded_settings(&key);
    assert!(!settings.repo[0].on);
    assert_eq!(settings.global_off, ["Lockfiles"]);
    assert_eq!(settings.global, [lockfiles()]);
    assert!(!rt.fold_off_here(&key, "Lockfiles").unwrap());
}

#[test]
fn a_repositorys_groups_fold_in_every_worktree() {
    let repo = TestRepo::init();
    repo.commit("a.rs", "a\n", "base");
    let other = repo.add_worktree("task", "folded-task");
    std::fs::write(other.join("Cargo.lock"), "lock\n").unwrap();
    let (mut rt, key) = open(&repo);
    let task = rt.open(&other);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&task).is_some_and(|s| s.status().is_some())
    });
    rt.set_repo_folded(&key, vec![lockfiles()], Vec::new())
        .unwrap();
    assert_eq!(changes_rows(&rt, &task), ["[Lockfiles 1 closed]"]);
    assert_eq!(rt.folded_settings(&task).repo, [lockfiles()]);
}

#[test]
fn conflicted_files_never_fold() {
    let repo = TestRepo::init();
    repo.commit("a.rs", "a\n", "base");
    repo.start_conflicting_merge("Cargo.lock");
    repo.write("b.lock", "b\n");
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();
    assert_eq!(
        changes_rows(&rt, &key),
        ["Cargo.lock", "[Lockfiles 1 closed]"]
    );
}

#[test]
fn commit_files_and_compare_fold_too() {
    let repo = TestRepo::init();
    repo.commit("a.rs", "a\n", "base");
    repo.write("Cargo.lock", "lock\n");
    repo.write("b.rs", "b\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "second"]);
    let head = repo.head();
    let (mut rt, key) = open(&repo);
    rt.set_global_folded(vec![lockfiles()]).unwrap();

    rt.load_commit(&key, &head);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.commit()).is_some()
    });
    let commit_rows = |rt: &Runtime| {
        let state = rt.repo(&key).unwrap();
        let commit = state.commit().unwrap();
        describe(state.commit_rows(), |i| commit.files[i].path.clone())
    };
    assert_eq!(commit_rows(&rt), ["b.rs", "[Lockfiles 1 closed]"]);
    rt.set_fold_open(&key, FoldList::Commit, "Lockfiles", true);
    assert_eq!(
        commit_rows(&rt),
        ["b.rs", "[Lockfiles 1 open]", "Cargo.lock"]
    );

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
    let compare_rows = |rt: &Runtime| {
        let compare = rt.repo(&key).unwrap().compare().unwrap();
        describe(compare.rows(), |i| {
            compare.shown_file(i).unwrap().path.clone()
        })
    };
    // Each list keeps its own open groups.
    assert_eq!(compare_rows(&rt), ["b.rs", "[Lockfiles 1 closed]"]);
    rt.set_compare_filter(&key, "cargo");
    assert_eq!(compare_rows(&rt), ["[Lockfiles 1 open]", "Cargo.lock"]);
    let compare = rt.repo(&key).unwrap().compare().unwrap();
    assert_eq!(compare.row_of(Path::new("Cargo.lock")), Some(1));
    rt.set_compare_filter(&key, "");
    rt.set_fold_open(&key, FoldList::Compare, "Lockfiles", true);
    assert_eq!(
        compare_rows(&rt),
        ["b.rs", "[Lockfiles 1 open]", "Cargo.lock"]
    );

    // Switching the group off unfolds every list at once.
    rt.set_global_folded(Vec::new()).unwrap();
    assert_eq!(commit_rows(&rt), ["Cargo.lock", "b.rs"]);
    assert_eq!(compare_rows(&rt), ["Cargo.lock", "b.rs"]);
}
