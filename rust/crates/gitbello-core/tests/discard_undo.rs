//! Undoing a discard (and what shares its undo) over files edited since:
//! edits on other lines stay beside the old ones, and files where they clash
//! are left until asked for.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::apply_patch::ApplyHow;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{finish, ok, open, poll_until, result, settle};
use support::TestRepo;

use crate::unsaved_gate::type_in;

fn read(repo: &TestRepo, path: &str) -> String {
    std::fs::read_to_string(repo.path().join(path)).unwrap_or_else(|_| "(gone)".to_owned())
}

fn discard(rt: &mut Runtime, key: &Path, paths: &[&str]) {
    settle(rt, key);
    let paths = paths.iter().map(PathBuf::from).collect();
    ok(rt, key, |rt| rt.discard_files(key, paths));
}

/// Undoes the newest discard: its job, how many files it wrote and those it
/// left.
fn undo(rt: &mut Runtime, key: &Path) -> (u64, Option<(usize, Vec<PathBuf>)>) {
    let job = rt.undo_discard(key).expect("the undo starts");
    let events = poll_until(rt, |_, ev| result(ev, job).is_some());
    assert_eq!(result(&events, job).flatten(), None);
    settle(rt, key);
    let left = events.into_iter().find_map(|e| match e {
        RuntimeEvent::DiscardLeft {
            job: j,
            written,
            files,
            ..
        } => {
            assert_eq!(j, job);
            Some((written, files))
        }
        _ => None,
    });
    (job, left)
}

fn unsaved(rt: &Runtime, key: &Path, path: &str) -> Option<String> {
    let draft = rt.repo(key)?.draft_of(Path::new(path))?;
    draft
        .is_dirty()
        .then(|| String::from_utf8_lossy(&draft.file_bytes()).into_owned())
}

#[test]
fn undoing_a_discard_keeps_later_edits() {
    let repo = TestRepo::init();
    for name in ["f.txt", "g.txt"] {
        repo.write(name, "a\nb\nc\nd\ne\n");
    }
    repo.write("bin.dat", "a\0b\nc\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "--quiet", "-m", "base"]);
    let (mut rt, key) = open(&repo);

    // Edited on another line since: both edits.
    repo.write("f.txt", "a\nB\nc\nd\ne\n");
    discard(&mut rt, &key, &["f.txt"]);
    repo.write("f.txt", "a\nb\nc\nd\ne\nnew\n");
    assert_eq!(undo(&mut rt, &key).1, None);
    assert_eq!(read(&repo, "f.txt"), "a\nB\nc\nd\ne\nnew\n");

    // Deleted since: nothing newer to keep.
    repo.write("g.txt", "a\nG\nc\nd\ne\n");
    discard(&mut rt, &key, &["g.txt"]);
    std::fs::remove_file(repo.path().join("g.txt")).expect("removed");
    assert_eq!(undo(&mut rt, &key).1, None);
    assert_eq!(read(&repo, "g.txt"), "a\nG\nc\nd\ne\n");

    // On the same line, a binary file edited, a new file made again: left.
    // The file nobody touched comes back beside them.
    repo.write("f.txt", "a\nB\nc\nd\ne\n");
    repo.write("g.txt", "a\nG\nc\nd\ne\n");
    repo.write("bin.dat", "a\0B\nc\n");
    repo.write("new.txt", "old\n");
    let all = ["f.txt", "g.txt", "bin.dat", "new.txt"];
    discard(&mut rt, &key, &all);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    repo.write("f.txt", "a\nmine\nc\nd\ne\n");
    repo.write("bin.dat", "a\0b\nC\n");
    repo.write("new.txt", "mine\n");
    let (job, left) = undo(&mut rt, &key);
    let (written, mut files) = left.expect("files left");
    files.sort();
    assert_eq!(written, 1);
    let named: Vec<PathBuf> = ["bin.dat", "f.txt", "new.txt"].map(PathBuf::from).into();
    assert_eq!(files, named);
    let mine = |repo: &TestRepo| {
        assert_eq!(read(repo, "f.txt"), "a\nmine\nc\nd\ne\n");
        assert_eq!(read(repo, "bin.dat"), "a\0b\nC\n");
        assert_eq!(read(repo, "new.txt"), "mine\n");
    };
    mine(&repo);
    assert_eq!(read(&repo, "g.txt"), "a\nG\nc\nd\ne\n");
    assert!(!rt.repo(&key).expect("open").can_undo_discard());

    // Restored anyway, once; undoing that brings the later edits back.
    ok(&mut rt, &key, |rt| rt.restore_left(&key, job));
    assert_eq!(read(&repo, "f.txt"), "a\nB\nc\nd\ne\n");
    assert_eq!(read(&repo, "bin.dat"), "a\0B\nc\n");
    assert_eq!(read(&repo, "new.txt"), "old\n");
    assert_eq!(rt.restore_left(&key, job), None);
    assert_eq!(undo(&mut rt, &key).1, None);
    mine(&repo);
}

/// Unsaved typing the discard dropped waits with its file while that is
/// left, and comes back with it.
#[test]
fn typing_comes_back_with_the_file_it_was_on() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "a\nb\nc\n", "base");
    repo.write("f.txt", "a\nB\nc\n");
    let (mut rt, key) = open(&repo);
    type_in(&mut rt, &key, "f.txt");
    ok(&mut rt, &key, |rt| {
        rt.discard_files(&key, vec!["f.txt".into()])
    });
    repo.write("f.txt", "a\nmine\nc\n");
    settle(&mut rt, &key);
    let (job, left) = undo(&mut rt, &key);
    assert_eq!(left, Some((0, vec!["f.txt".into()])));
    assert_eq!(unsaved(&rt, &key, "f.txt"), None);
    assert_eq!(read(&repo, "f.txt"), "a\nmine\nc\n");

    ok(&mut rt, &key, |rt| rt.restore_left(&key, job));
    assert_eq!(read(&repo, "f.txt"), "a\nB\nc\n");
    assert_eq!(unsaved(&rt, &key, "f.txt").as_deref(), Some("!a\nB\nc\n"));
}

/// A 3-way patch's undo: a conflict edited since is left with its index
/// entries, and restoring it puts both back.
#[test]
fn a_patch_conflict_edited_since_is_left_with_its_index_entries() {
    let repo = TestRepo::init();
    repo.commit("f.txt", "a\nb\nc\n", "base");
    repo.write("f.txt", "a\nB\nc\n");
    repo.write("g.txt", "new\n");
    repo.git(&["add", "-A"]);
    let patch = repo.sibling("topic.diff");
    std::fs::write(&patch, repo.git(&["diff", "--cached"]) + "\n").expect("patch");
    repo.git(&["reset", "--quiet", "--hard"]);
    repo.commit("f.txt", "a\nX\nc\n", "other");
    let index = repo.git(&["ls-files", "-s"]);
    let (mut rt, key) = open(&repo);
    rt.load_patch_check(&key, vec![patch]);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.patch_check().is_some())
    });
    ok(&mut rt, &key, |rt| {
        rt.apply_patch_file(&key, ApplyHow::Changes)
    });
    let conflict = read(&repo, "f.txt");
    assert!(conflict.contains("<<<<<<<"));
    let mine = conflict.replace("B\n", "X and B\n");
    repo.write("f.txt", &mine);
    settle(&mut rt, &key);

    let (job, left) = undo(&mut rt, &key);
    assert_eq!(left, Some((1, vec!["f.txt".into()])));
    assert_eq!(read(&repo, "f.txt"), mine);
    assert_eq!(read(&repo, "g.txt"), "(gone)");
    let status = repo.git(&["status", "--porcelain"]);
    assert!(status.contains("UU f.txt"), "{status}");

    let restore = rt.restore_left(&key, job);
    assert_eq!(finish(&mut rt, &key, restore), None);
    assert_eq!(read(&repo, "f.txt"), "a\nX\nc\n");
    assert_eq!(repo.git(&["ls-files", "-s"]), index);
}
