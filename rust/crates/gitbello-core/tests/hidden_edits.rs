//! "Hide my edits" (`skip-worktree`, docs/IGNORE_RULES.md): hiding a
//! tracked file's local edits, its undo (staged content included), Show
//! edits again, the list status carries, the Ignored files chip, a sparse
//! checkout's left-out files, and the error a pull or switch then gives, on
//! real temporary repositories.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::changes::ChangeFilter;
use gitbello_core::git::GitErrorKind;
use gitbello_core::ops::{CheckoutChanges, CheckoutTarget};
use gitbello_core::runtime::Runtime;
use support::rt::{finish, open, poll_until, succeed};
use support::TestRepo;

fn changed(rt: &Runtime, key: &Path) -> Vec<String> {
    let status = rt.repo(key).expect("open").status().expect("status");
    status
        .changes
        .iter()
        .map(|c| c.path.to_string_lossy().replace('\\', "/"))
        .collect()
}

fn hidden(rt: &Runtime, key: &Path) -> Vec<PathBuf> {
    rt.edits_hidden(key).to_vec()
}

fn flags(repo: &TestRepo) -> String {
    repo.git(&["ls-files", "-v"])
}

fn p(path: &str) -> Vec<PathBuf> {
    vec![PathBuf::from(path)]
}

/// A repository with a committed `config/local.json` and `readme.txt`.
fn project() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("readme.txt", "r\n", "readme");
    repo.commit("config/local.json", "{}\n", "config");
    repo
}

#[test]
fn hiding_edits_keeps_the_file_tracked_and_out_of_changes() {
    let repo = project();
    repo.write("config/local.json", "{\"mine\": 1}\n");
    repo.write("new.txt", "n\n");
    let (mut rt, key) = open(&repo);
    let files = p("config/local.json");
    assert!(rt.hideable_edits(&key, &files));
    assert!(!rt.hideable_edits(&key, &p("new.txt")), "untracked");
    assert!(
        !rt.hideable_edits(&key, &p("readme.txt")),
        "not changed: not in Changes"
    );
    let job = rt.hide_edits(&key, &files);
    succeed(&mut rt, &key, job);
    assert_eq!(changed(&rt, &key), vec!["new.txt"]);
    assert_eq!(hidden(&rt, &key), files);
    assert!(flags(&repo).contains("S config/local.json"));
    assert_eq!(
        std::fs::read_to_string(repo.path().join("config/local.json")).unwrap(),
        "{\"mine\": 1}\n",
        "the edits stay on disk"
    );

    assert_eq!(rt.ignore_undo_kind(&key), Some("hide"));
    // Show edits again, then undo that: hidden once more.
    let job = rt.show_edits(&key, &files);
    succeed(&mut rt, &key, job);
    assert_eq!(rt.ignore_undo_kind(&key), Some("show"));
    assert!(changed(&rt, &key).contains(&"config/local.json".to_owned()));
    assert!(hidden(&rt, &key).is_empty());
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(hidden(&rt, &key), files);
    // Undo the hide too: the edits are back in Changes.
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);
    assert!(hidden(&rt, &key).is_empty());
    assert!(changed(&rt, &key).contains(&"config/local.json".to_owned()));
    assert!(rt.show_edits(&key, &files).is_none(), "nothing hidden");
}

#[test]
fn staged_content_is_unstaged_and_undo_brings_it_back() {
    let repo = project();
    repo.write("config/local.json", "{\"staged\": 1}\n");
    repo.git(&["add", "config/local.json"]);
    repo.write("config/local.json", "{\"staged\": 1, \"more\": 2}\n");
    let staged_blob = repo.git(&["ls-files", "-s", "config/local.json"]);
    let (mut rt, key) = open(&repo);
    let job = rt.hide_edits(&key, &p("config/local.json"));
    succeed(&mut rt, &key, job);
    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]).trim(),
        "",
        "nothing staged: the next commit leaves the file as HEAD has it"
    );
    assert!(changed(&rt, &key).is_empty());
    let job = rt.undo_ignore(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(
        repo.git(&["ls-files", "-s", "config/local.json"]),
        staged_blob
    );
    assert!(!flags(&repo).contains("S config/local.json"));
}

#[test]
fn only_modified_files_head_has() {
    let repo = project();
    repo.write("added.txt", "a\n");
    repo.git(&["add", "added.txt"]);
    std::fs::remove_file(repo.path().join("readme.txt")).unwrap();
    repo.write("config/local.json", "x\n");
    let (rt, key) = open(&repo);
    assert!(!rt.hideable_edits(&key, &p("added.txt")), "added");
    assert!(!rt.hideable_edits(&key, &p("readme.txt")), "deleted");
    assert!(
        !rt.hideable_edits(
            &key,
            &[
                PathBuf::from("config/local.json"),
                PathBuf::from("added.txt")
            ]
        ),
        "all or none"
    );
    assert!(!rt.hideable_edits(&key, &[]));
}

#[test]
fn show_ignored_files_lists_hidden_edits() {
    let repo = project();
    repo.write("config/local.json", "x\n");
    let (mut rt, key) = open(&repo);
    let job = rt.hide_edits(&key, &p("config/local.json"));
    succeed(&mut rt, &key, job);
    rt.set_change_filter(
        &key,
        ChangeFilter {
            ignored: true,
            ..ChangeFilter::default()
        },
    );
    poll_until(&mut rt, |rt, _| rt.ignore_rules(&key).is_some());
    let state = rt.repo(&key).unwrap();
    let status = state.changes_status().unwrap();
    let rows: Vec<String> = state
        .changes()
        .indices()
        .iter()
        .map(|&i| status.changes[i].path.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(rows, vec!["config/local.json"]);
    assert!(state.edit_hidden(Path::new("config/local.json")));
    assert!(state.ignored_by(Path::new("config/local.json")).is_none());
}

#[test]
fn a_sparse_checkout_lists_no_left_out_files_and_refuses_to_hide() {
    let repo = project();
    repo.commit(
        "docs/guide.md",
        "g
",
        "docs",
    );
    repo.git(&["sparse-checkout", "set", "--no-cone", "/*.txt", "/config/"]);
    assert!(!repo.path().join("docs/guide.md").exists());
    repo.write(
        "config/local.json",
        "x
",
    );
    let (mut rt, key) = open(&repo);
    assert!(
        hidden(&rt, &key).is_empty(),
        "docs/guide.md is left out, not hidden"
    );
    // git clears the flag of files on disk there, so the hide would not last.
    let job = rt.hide_edits(&key, &p("config/local.json"));
    let err = finish(&mut rt, &key, job).expect("refused");
    assert!(err.stderr.contains("sparse checkout"), "{err}");
    assert!(changed(&rt, &key).contains(&"config/local.json".to_owned()));
    assert!(!rt.can_undo_ignore(&key));
}

#[test]
fn a_switch_that_would_overwrite_hidden_edits_names_them() {
    let repo = project();
    repo.branch("other");
    repo.checkout("other");
    repo.commit("config/local.json", "{\"theirs\": 1}\n", "theirs");
    repo.checkout("main");
    repo.write("config/local.json", "{\"mine\": 1}\n");
    let (mut rt, key) = open(&repo);
    let job = rt.hide_edits(&key, &p("config/local.json"));
    succeed(&mut rt, &key, job);
    let job = rt.checkout(
        &key,
        CheckoutTarget::Branch("other".into()),
        CheckoutChanges::Keep,
    );
    let err = finish(&mut rt, &key, job).expect("git refuses");
    assert_eq!(err.kind, GitErrorKind::LocalChanges, "{err}");
    assert_eq!(
        rt.edits_hidden_in(&key, &err.stderr),
        p("config/local.json")
    );
    // Show edits again: now they are a change Changes shows.
    let job = rt.show_edits(&key, &p("config/local.json"));
    succeed(&mut rt, &key, job);
    assert!(changed(&rt, &key).contains(&"config/local.json".to_owned()));
}

#[test]
fn status_skips_git_when_the_index_has_no_flags() {
    let repo = project();
    let (rt, key) = open(&repo);
    let index = std::fs::read(repo.path().join(".git/index")).unwrap();
    assert_eq!(&index[4..8], &[0, 0, 0, 2], "version 2: no extended flags");
    assert!(hidden(&rt, &key).is_empty());
}
