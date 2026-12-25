//! Repository → Clean up… (docs/CLEANUP.md): what the scan offers and what
//! starts selected, folder sizes, and the delete with its one undo and what
//! it does about unsaved edits, on temporary repositories with a local bare remote.

use crate::support;
use crate::unsaved_gate::type_in;

use std::fs;
use std::path::{Path, PathBuf};

use gitbello_core::backend::CliBackend;
use gitbello_core::git::{CancelToken, GitErrorKind};
use gitbello_core::repo::Shelf;
use gitbello_core::runtime::{
    folder_size, scan_cleanup, unix_now, CleanedUp, CleanupPick, CleanupRow, CleanupScope, Runtime,
    RuntimeEvent, IDLE_SECONDS,
};
use gitbello_core::undo_order::UndoKind;
use support::rt::{finish, ok, open, poll_until, settle};
use support::{path_arg, TestRepo};

/// `*` after a part that starts selected.
fn mark(on: bool) -> &'static str {
    if on {
        "*"
    } else {
        ""
    }
}

/// A row on one line: `finished merged | topic* | folder* | origin/topic* | shelf`.
fn line(row: &CleanupRow) -> String {
    let mut out = format!("{} {}", row.section.id(), row.why.id());
    if let Some(b) = &row.branch {
        out += &format!(" | {}{}", b.name, mark(b.on));
        if b.not_in_base > 0 {
            out += &format!(" -{}", b.not_in_base);
        }
    }
    if let Some(f) = &row.folder {
        let name = f.path.file_name().expect("a folder name").to_string_lossy();
        out += &format!(" | [{name}]{}", mark(f.on));
        if f.changed > 0 {
            out += &format!(" {} changed", f.changed);
        }
        if f.conflicts > 0 {
            out += &format!(" {} conflicts", f.conflicts);
        }
        if f.locked {
            out += " locked";
        }
    }
    if let Some(r) = &row.remote {
        out += &format!(" | {}{}", r.branch.short_name(), mark(r.on));
        if r.extra > 0 {
            out += &format!(" +{}", r.extra);
        }
    }
    for s in &row.shelves {
        out += &format!(" | ({} {}){}", s.name, s.files, mark(s.on));
    }
    out
}

fn lines(rows: &[CleanupRow]) -> Vec<String> {
    rows.iter().map(line).collect()
}

fn git_in(repo: &TestRepo, dir: &Path, args: &[&str]) {
    repo.command_in(dir)
        .args(args)
        .run()
        .unwrap_or_else(|err| panic!("git {args:?} in {}: {err}", dir.display()));
}

/// Checks `branch` out in a new worktree in the folder of its name.
fn worktree(repo: &TestRepo, branch: &str) -> PathBuf {
    let path = repo.sibling(branch);
    repo.git(&["worktree", "add", "--quiet", &path_arg(&path), branch]);
    path
}

/// Stashes a change of `a.txt` with `message`, dated now, or on the
/// fixture's clock (2023) when `old`.
fn shelve(repo: &TestRepo, message: &str, old: bool) {
    repo.write("a.txt", &format!("{message}\n"));
    let args = ["stash", "push", "--quiet", "-m", message];
    if old {
        repo.git(&args);
        return;
    }
    repo.app_runner()
        .write(repo.path())
        .args(args)
        .run()
        .unwrap_or_else(|err| panic!("stash failed: {err}"));
}

/// Every kind of branch, with and without a worktree and a remote branch;
/// the same repository again two weeks on; and with nothing to compare with.
#[test]
fn offers_what_is_left_over_and_selects_what_is_safe() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "base");
    b.branch("in-line");
    b.branch("develop");
    b.commit("b.txt", "b\n", "second");
    for name in [
        "merged",
        "mine",
        "ahead",
        "shared",
        "tree",
        "changed",
        "locked",
        "gone-tree",
        "landed",
        "develop-2",
        "parent",
    ] {
        b.switch_new(name);
        b.commit(&format!("{name}.txt"), "1\n", name);
        b.switch("main");
        b.merge(name, &format!("Merge {name}"), &[]);
    }
    // Unmerged: with a worktree, on top of `parent`, upstream gone.
    for name in ["active", "child", "gone"] {
        b.switch_new(name);
        b.commit(&format!("{name}.txt"), "1\n", name);
        b.switch("main");
    }
    // Squash-merged: two commits, one on main.
    b.switch_new("squashed");
    b.commit("s1.txt", "1\n", "s1");
    b.commit("s2.txt", "2\n", "s2");
    b.switch("main");
    b.finish();
    repo.git(&["merge", "--squash", "--quiet", "squashed"]);
    git_in(
        &repo,
        repo.path(),
        &["commit", "--quiet", "-m", "Squashed (#1)"],
    );
    let remote = repo.add_remote();
    repo.git(&[
        "push",
        "--quiet",
        "-u",
        "origin",
        "merged",
        "mine:theirs",
        "ahead",
        "shared",
        "gone",
        "landed",
        "tree",
        "develop",
    ]);
    // Two branches push to one; a branch made from origin/main tracks it.
    repo.git(&["branch", "--quiet", "shared-2", "active"]);
    repo.git(&["branch", "--quiet", "-u", "origin/shared", "shared-2"]);
    repo.git(&["branch", "--quiet", "-u", "origin/main", "squashed"]);
    // `child` keeps its parent; `mine`, stacked on `merged`, goes with it.
    repo.git(&["config", "branch.child.gitbelloParent", "parent"]);
    repo.git(&["config", "branch.mine.gitbelloParent", "merged"]);
    // The remote has a commit `ahead` lacks, and lost two branches.
    let other = repo.clone_remote(&remote, "other");
    git_in(&repo, &other, &["switch", "--quiet", "ahead"]);
    repo.push_from(&other, "more.txt", "more\n", "more");
    repo.git(&["push", "--quiet", "origin", "--delete", "gone", "landed"]);
    repo.git(&["fetch", "--quiet", "--prune", "origin"]);
    // `fresh` was switched to just now and has nothing of its own yet.
    for args in [
        ["switch", "--quiet", "-c", "fresh"].as_slice(),
        &["switch", "--quiet", "main"],
    ] {
        let run = repo.app_runner().write(repo.path()).args(args).run();
        run.unwrap_or_else(|err| panic!("{args:?}: {err}"));
    }

    worktree(&repo, "tree");
    fs::write(worktree(&repo, "changed").join("a.txt"), "edit\n").unwrap();
    let locked = worktree(&repo, "locked");
    repo.git(&["worktree", "lock", &path_arg(&locked)]);
    fs::remove_dir_all(worktree(&repo, "gone-tree")).unwrap();
    worktree(&repo, "active");
    // Detached: on a branch's commit, and with a commit of its own.
    let detached = repo.sibling("detached");
    repo.git(&[
        "worktree",
        "add",
        "--quiet",
        "--detach",
        &path_arg(&detached),
        "main",
    ]);
    let lost = repo.sibling("lost");
    repo.git(&[
        "worktree",
        "add",
        "--quiet",
        "--detach",
        &path_arg(&lost),
        "main",
    ]);
    git_in(
        &repo,
        &lost,
        &["commit", "--quiet", "--allow-empty", "-m", "on no branch"],
    );

    // Shelves: of a finished branch, of deleted ones (automatic or not), of
    // one that is only on the remote, of an active one.
    shelve(&repo, "gitbello-shelf: merged: of merged", false);
    shelve(&repo, "gitbello-shelf (auto): deleted: auto", false);
    shelve(&repo, "gitbello-shelf: deleted: by hand", true);
    shelve(&repo, "gitbello-shelf: theirs: on the remote", false);
    shelve(&repo, "gitbello-shelf: active: fresh", false);
    shelve(&repo, "gitbello-shelf: active: old", true);
    shelve(&repo, "gitbello-shelf: HEAD: old detached", true);

    let backend = CliBackend::new(repo.runner().clone());
    let mut scope = CleanupScope {
        current: repo.path().to_path_buf(),
        bases: vec!["origin/main".into(), "main".into()],
        remotes: vec!["origin".into()],
        now: unix_now(),
    };
    let scan = |scope: &CleanupScope| {
        let rows = scan_cleanup(&backend, repo.path(), scope, &CancelToken::new());
        rows.expect("the scan")
    };
    let finished = [
        "finished merged | ahead* | origin/ahead +1",
        "finished merged | changed | [changed] 1 changed",
        "finished merged | develop-2*",
        "finished upstream_gone | gone -1",
        "finished merged | in-line*",
        "finished merged | landed*",
        "finished merged | locked | [locked] locked",
        "finished merged | merged* | origin/merged* | (of merged 1)",
        "finished merged | mine* | origin/theirs",
        "finished merged | shared*",
        "finished squashed | squashed*",
        "finished merged | tree* | [tree]* | origin/tree*",
    ];
    let shelves = [
        "shelves branch_gone | (auto 1)*",
        "shelves old | (old detached 1)",
        "shelves old | (old 1)",
        "shelves branch_gone | (by hand 1)*",
    ];
    let missing = ["missing missing | gone-tree* | [gone-tree]*"];
    let want = |idle: &[&'static str], fresh: &[&'static str]| {
        let mut list = finished.to_vec();
        for name in fresh {
            let at = list.iter().position(|l| l.contains("| gone -1")).unwrap();
            list.insert(at, name);
        }
        list.extend(idle);
        list.extend(missing);
        list.extend(shelves);
        list
    };
    assert_eq!(
        lines(&scan(&scope)),
        want(&["idle detached | [detached]"], &[])
    );

    // Two weeks on: the worktrees nobody used, and `fresh`.
    scope.now += IDLE_SECONDS + 60;
    let rows = scan(&scope);
    let mut found = lines(&rows);
    let idle = found.iter().position(|l| l.starts_with("idle")).unwrap();
    found[idle..idle + 2].sort();
    assert_eq!(
        found,
        want(
            &["idle detached | [detached]", "idle idle | [active]"],
            &["finished merged | fresh*"]
        )
    );
    assert!(rows[idle].since.is_some(), "when it was used");

    // Case: seen from another worktree, whose branch stays; the main
    // worktree's does too. Nothing to compare with: no branch is finished.
    scope.current = repo.sibling("tree");
    let rows = lines(&scan(&scope));
    assert!(
        !rows
            .iter()
            .any(|l| l.contains("tree*]") || l.contains("| tree")),
        "{rows:?}"
    );
    scope.bases.clear();
    let rows = lines(&scan(&scope));
    assert!(!rows.iter().any(|l| l.starts_with("finished")), "{rows:?}");
    assert!(
        rows.iter().any(|l| l == "missing missing | [gone-tree]*"),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|l| l == "idle idle | [locked] locked"),
        "{rows:?}"
    );
}

/// Loads the scan and waits for it and every folder's size.
fn load(rt: &mut Runtime, key: &Path) -> Vec<CleanupRow> {
    settle(rt, key);
    rt.load_cleanup(key).expect("the scan starts");
    poll_until(rt, |rt, ev| {
        ev.iter()
            .any(|e| matches!(e, RuntimeEvent::CleanupLoaded { .. }))
            && !rt.repo(key).expect("open").cleanup_measuring()
    });
    rt.repo(key)
        .expect("open")
        .cleanup_rows()
        .expect("scanned")
        .to_vec()
}

/// Everything in `rows` that is on or named in `also`.
fn pick(rows: &[CleanupRow], also: &[&str]) -> CleanupPick {
    let mut pick = CleanupPick::default();
    for row in rows {
        if let Some(b) = &row.branch {
            if b.on || also.contains(&b.name.as_str()) {
                pick.branches.push(b.name.clone());
            }
        }
        if let Some(f) = &row.folder {
            let name = row.branch.as_ref().map_or("", |b| b.name.as_str());
            if f.on || also.contains(&name) {
                pick.folders.push(f.path.clone());
                if f.changed > 0 {
                    pick.changed.push(f.path.clone());
                }
            }
        }
        if let Some(r) = &row.remote {
            if r.on {
                pick.remotes.push(r.branch.short_name());
            }
        }
        for s in &row.shelves {
            if s.on || also.contains(&s.name.as_str()) {
                pick.shelves.push(s.oid.clone());
            }
        }
    }
    pick
}

fn clean_up(rt: &mut Runtime, key: &Path, pick: CleanupPick) -> CleanedUp {
    let job = rt.clean_up(key, pick);
    if let Some(err) = finish(rt, key, job) {
        panic!("clean up failed: {err}");
    }
    let done = rt.repo(key).expect("open").cleaned_up(job.expect("a job"));
    done.expect("the result").clone()
}

fn failed(done: &CleanedUp) -> Vec<(&str, GitErrorKind)> {
    done.failed
        .iter()
        .map(|(name, err)| (name.as_str(), err.kind))
        .collect()
}

fn shelves(rt: &Runtime, key: &Path) -> Vec<Shelf> {
    rt.repo(key).expect("open").shelves().to_vec()
}

/// One delete over branches, worktrees, remote branches and shelves, its
/// undo, and deletes where a part has to stay.
#[test]
fn deletes_in_one_step_and_undoes_all_but_the_folders() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "base");
    let names = [
        "one",
        "two",
        "moved",
        "lost",
        "edited",
        "dropped",
        "conflicted",
        "late",
        "missing",
    ];
    for name in names {
        b.switch_new(name);
        b.commit(&format!("{name}.txt"), "1\n", name);
        b.switch("main");
        b.merge(name, &format!("Merge {name}"), &[]);
    }
    b.finish();
    let remote = repo.add_remote();
    repo.git(&[
        "push", "--quiet", "-u", "origin", "one", "two", "moved", "lost", "late",
    ]);
    let one = worktree(&repo, "one");
    let edited = worktree(&repo, "edited");
    let dropped = worktree(&repo, "dropped");
    let conflicted = worktree(&repo, "conflicted");
    let late = worktree(&repo, "late");
    fs::remove_dir_all(worktree(&repo, "missing")).unwrap();
    shelve(&repo, "gitbello-shelf: gone: first", false);
    shelve(&repo, "gitbello-shelf: main: kept", false);
    shelve(&repo, "gitbello-shelf (auto): gone: second", false);
    let oid = |rev: &str| repo.git(&["rev-parse", rev]);
    let has = |rev: &str| repo.try_git(&["rev-parse", "-q", "--verify", rev]).is_ok();
    let git_dir = format!("--git-dir={}", path_arg(&remote));
    let on_remote = |name: &str| {
        let full = format!("refs/heads/{name}");
        repo.try_git(&[&git_dir, "rev-parse", "-q", "--verify", &full])
            .ok()
            .map(|out| out.stdout_text().trim().to_owned())
    };
    let (mut rt, key) = open(&repo);

    // Case: everything selected at first, sizes read; then its undo.
    let rows = load(&mut rt, &key);
    let row = |name: &str| {
        let named = |r: &&CleanupRow| r.branch.as_ref().is_some_and(|b| b.name == name);
        rows.iter().find(named).cloned().expect(name)
    };
    let path = row("one").folder.unwrap().path;
    let size = rt.repo(&key).unwrap().cleanup_size(&path);
    assert_eq!(size, folder_size(&one, &CancelToken::new()).ok(), "size");
    assert!(size.is_some_and(|bytes| bytes > 0), "size");
    let first = CleanupPick {
        folders: vec![path, row("missing").folder.unwrap().path],
        changed: Vec::new(),
        branches: vec!["one".into(), "two".into(), "missing".into()],
        remotes: vec!["origin/one".into(), "origin/two".into()],
        shelves: pick(&rows, &[]).shelves,
        shelve: false,
    };
    assert_eq!(first.shelves.len(), 2, "the deleted branch's");
    let before: Vec<Shelf> = shelves(&rt, &key);
    let tip = oid("one");
    let done = clean_up(&mut rt, &key, first);
    assert_eq!(failed(&done), [], "everything went");
    assert!(!one.exists() && done.folders.len() == 2, "the worktrees");
    for name in ["one", "two", "missing"] {
        assert!(!has(&format!("refs/heads/{name}")), "{name}");
    }
    assert!(on_remote("one").is_none() && on_remote("two").is_none());
    assert!(!has("refs/remotes/origin/one"), "its remote branch here");
    let left: Vec<String> = shelves(&rt, &key).into_iter().map(|s| s.name).collect();
    assert_eq!(left, ["kept"]);
    let state = rt.repo(&key).unwrap();
    assert_eq!(state.newest_undo(), Some(UndoKind::Cleanup));

    ok(&mut rt, &key, |rt| rt.undo_cleanup(&key));
    assert_eq!(oid("one"), tip, "undone: the branch");
    assert!(has("refs/heads/missing") && !one.exists(), "undone");
    assert_eq!(on_remote("one").as_ref(), Some(&tip), "undone: pushed back");
    let upstream = repo.git(&["rev-parse", "--abbrev-ref", "one@{upstream}"]);
    assert_eq!(upstream, "origin/one", "undone: the upstream");
    let mut back: Vec<String> = shelves(&rt, &key).into_iter().map(|s| s.oid).collect();
    let mut all: Vec<String> = before.into_iter().map(|s| s.oid).collect();
    back.sort();
    all.sort();
    assert_eq!(back, all, "undone: the shelves");
    assert_eq!(rt.repo(&key).unwrap().newest_undo(), None);

    // Case: what stays and why, the rest going: a remote branch that moved
    // since the fetch (with its branch), a conflicted worktree that can't
    // be shelved, one that changed after the scan, a branch that moved.
    let other = repo.clone_remote(&remote, "other");
    git_in(&repo, &other, &["switch", "--quiet", "moved"]);
    repo.push_from(&other, "m.txt", "m\n", "someone else's");
    repo.git(&[&git_dir, "branch", "-D", "lost"]);
    fs::write(edited.join("a.txt"), "edited\n").unwrap();
    fs::write(dropped.join("new.txt"), "new\n").unwrap();
    let blob = oid("main:a.txt");
    let mut index = format!("0 {}\ta.txt\n", "0".repeat(blob.len()));
    for stage in 1..=3 {
        index += &format!("100644 {blob} {stage}\ta.txt\n");
    }
    repo.command_in(&conflicted)
        .args(["update-index", "--index-info"])
        .stdin(index)
        .run()
        .unwrap_or_else(|err| panic!("update-index: {err}"));
    let rows = load(&mut rt, &key);
    let also = ["edited", "dropped", "conflicted"];
    let mut second = pick(&rows, &also);
    second.shelve = true;
    second.shelves.clear();
    fs::write(late.join("a.txt"), "after the scan\n").unwrap();
    let moved_to = oid("main~1");
    repo.git(&["branch", "--quiet", "-f", "two", &moved_to]);
    let count = shelves(&rt, &key).len();
    let done = clean_up(&mut rt, &key, second);
    let mut stayed: Vec<&str> = failed(&done).into_iter().map(|(name, _)| name).collect();
    stayed.sort_unstable();
    assert_eq!(
        stayed,
        ["conflicted", "late", "origin/moved", "two"],
        "{done:#?}"
    );
    let moved = failed(&done).into_iter().find(|f| f.0 == "origin/moved");
    assert_eq!(moved.map(|f| f.1), Some(GitErrorKind::Stale));
    assert!(conflicted.exists() && late.exists());
    assert!(!edited.exists() && !dropped.exists());
    for name in ["conflicted", "late", "moved", "two"] {
        assert!(has(&format!("refs/heads/{name}")), "{name} stays");
    }
    assert!(on_remote("moved").is_some() && on_remote("late").is_some());
    for name in ["edited", "dropped", "one", "lost"] {
        assert!(!has(&format!("refs/heads/{name}")), "{name} went");
    }
    assert!(!has("refs/remotes/origin/lost"), "lost already: forgotten");
    let now = shelves(&rt, &key);
    assert_eq!(now.len(), count + 2, "the changes of both are shelved");
    assert!(now[..2]
        .iter()
        .all(|s| s.name.starts_with("Left when deleting")));

    // Case: nothing went: the clean up fails and leaves no undo.
    let undos = rt.repo(&key).unwrap().newest_undo();
    let rows = load(&mut rt, &key);
    let mut folders = pick(&rows, &["conflicted"]).folders;
    folders.retain(|p| p.ends_with("conflicted"));
    let only = CleanupPick {
        changed: folders.clone(),
        folders,
        shelve: true,
        ..CleanupPick::default()
    };
    let job = rt.clean_up(&key, only);
    let err = finish(&mut rt, &key, job).expect("a conflict can't be shelved");
    assert_eq!(err.kind, GitErrorKind::Conflict, "{err}");
    assert_eq!(rt.repo(&key).unwrap().newest_undo(), undos);
    assert!(rt.clean_up(&key, CleanupPick::default()).is_none(), "empty");
}

/// Unsaved edits in a worktree it would delete stop it, also in a missing
/// one. Saved, they count as changes of a folder that was clean when looked
/// at: it stays unless the user was asked about them.
#[test]
fn waits_for_unsaved_edits_and_shelves_what_they_saved() {
    let repo = TestRepo::init();
    let mut b = repo.build();
    b.commit("a.txt", "a\n", "base");
    for name in ["typed", "gone"] {
        b.switch_new(name);
        b.commit(&format!("{name}.txt"), "1\n", name);
        b.switch("main");
        b.merge(name, &format!("Merge {name}"), &[]);
    }
    b.finish();
    let typed = worktree(&repo, "typed");
    let gone = worktree(&repo, "gone");
    let (mut rt, key) = open(&repo);
    let (there, lost) = (rt.open(&typed), rt.open(&gone));
    for session in [&there, &lost] {
        poll_until(&mut rt, |rt, _| {
            rt.repo(session).is_some_and(|s| s.status().is_some())
        });
        type_in(&mut rt, session, "a.txt");
    }
    // No git left running in it: Windows would keep the folder.
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    fs::remove_dir_all(&gone).unwrap();
    let rows = load(&mut rt, &key);
    let texts = lines(&rows);
    assert!(texts.iter().any(|l| l.contains("[typed]*")), "{texts:?}");
    assert!(texts.iter().any(|l| l.contains("[gone]*")), "{texts:?}");
    let all = pick(&rows, &[]);
    let folder = |name: &str| {
        let named = |p: &&PathBuf| p.ends_with(name);
        all.folders.iter().find(named).cloned().expect(name)
    };

    // Refused, naming the sessions whose typing would go.
    let refused = |rt: &mut Runtime, pick: CleanupPick| -> Vec<PathBuf> {
        poll_until(rt, |rt, _| rt.pending_jobs() == 0);
        rt.poll();
        assert_eq!(rt.clean_up(&key, pick), None);
        let named = |e| match e {
            RuntimeEvent::UnsavedInTheWay { files, .. } => files,
            _ => Vec::new(),
        };
        let files = rt.poll().into_iter().flat_map(named);
        files.map(|f| f.repo).collect()
    };
    let mut both = vec![there.clone(), lost.clone()];
    both.sort();
    assert_eq!(refused(&mut rt, all.clone()), both);
    let missing = CleanupPick {
        folders: vec![folder("gone")],
        ..CleanupPick::default()
    };
    assert_eq!(
        refused(&mut rt, missing.clone()),
        std::slice::from_ref(&lost)
    );
    assert!(typed.exists() && repo.git(&["worktree", "list"]).contains("gone"));

    // The missing one's typing let go, git forgets it.
    rt.discard_drafts(&lost, &["a.txt".into()]);
    let done = clean_up(&mut rt, &key, missing);
    assert_eq!(done.folders, [folder("gone")]);
    assert!(!repo.git(&["worktree", "list"]).contains("gone"));

    // Saved: not asked about it stays, else it goes with a shelf of it.
    let save = rt.save_drafts(&there, &["a.txt".into()], false);
    assert!(finish(&mut rt, &there, save).is_none());
    settle(&mut rt, &there);
    rt.close(&there);
    let mut saved = CleanupPick {
        folders: vec![folder("typed")],
        shelve: true,
        ..CleanupPick::default()
    };
    let job = rt.clean_up(&key, saved.clone());
    assert!(finish(&mut rt, &key, job).is_some(), "git refuses");
    assert_eq!(fs::read_to_string(typed.join("a.txt")).unwrap(), "!a\n");
    saved.changed = saved.folders.clone();
    let done = clean_up(&mut rt, &key, saved);
    assert_eq!(failed(&done), []);
    assert!(!typed.exists());
    let shelf = &shelves(&rt, &key)[0];
    assert_eq!(repo.git(&["show", &format!("{}:a.txt", shelf.oid)]), "!a");
}
