//! Absorb and Fold in changes through the runtime, on temporary
//! repositories: where the ticked changes and a commit's changes go, line
//! picks, pushed commits, the working copy kept exactly, conflicts, a
//! stale HEAD and undo.

use crate::support;

use std::fs;
use std::path::Path;

use gitbello_core::absorb::{AbsorbSource, Absorption, StayReason};
use gitbello_core::diff::{FileDiff, LineKind};
use gitbello_core::git::GitErrorKind;
use gitbello_core::history_edit::RewriteKind;
use gitbello_core::repo::Operation;
use gitbello_core::runtime::{Runtime, RuntimeEvent};
use support::rt::{ok, open, outcome, poll_until, settle};
use support::TestRepo;

/// `1\n2\n…n\n` with `edits` (line number, text) applied.
fn lines(n: usize, edits: &[(usize, &str)]) -> String {
    (1..=n)
        .map(|i| {
            edits
                .iter()
                .find(|(at, _)| *at == i)
                .map_or_else(|| format!("{i}\n"), |(_, t)| format!("{t}\n"))
        })
        .collect()
}

/// `main` with `base.txt` pushed; `feat` adds `f.txt` (30 lines), edits
/// its line 3, then adds `g.txt` (10 lines), and is checked out.
fn branch() -> TestRepo {
    let repo = TestRepo::init();
    repo.commit("base.txt", &lines(5, &[]), "base");
    repo.add_remote();
    let mut b = repo.build();
    b.branch("feat");
    b.switch("feat");
    b.commit("f.txt", &lines(30, &[]), "add f");
    b.commit("f.txt", &lines(30, &[(3, "three")]), "edit f top");
    b.commit("g.txt", &lines(10, &[]), "add g");
    b.finish();
    repo
}

fn subjects(repo: &TestRepo) -> Vec<String> {
    repo.git(&["log", "--format=%s", "main..HEAD"])
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A file at `rev` (as `TestRepo::git` prints it, without the last newline).
fn show_file(repo: &TestRepo, rev: &str, path: &str) -> String {
    repo.git(&["show", &format!("{rev}:{path}")])
        + "
"
}

fn read(repo: &TestRepo, file: &str) -> String {
    fs::read_to_string(repo.path().join(file))
        .unwrap_or_default()
        .replace("\r\n", "\n")
}

/// Waits until the rewritable commits are read for the current HEAD.
fn ready(rt: &mut Runtime, key: &Path, repo: &TestRepo) {
    let head = repo.head();
    settle(rt, key);
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.rewritable())
            .is_some_and(|l| l.head == head)
    });
}

/// Loads the check of `source` and returns it.
fn check(rt: &mut Runtime, key: &Path, repo: &TestRepo, source: AbsorbSource) -> Absorption {
    ready(rt, key, repo);
    rt.load_absorb_check(key, source).expect("the check starts");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::AbsorbCheckLoaded { .. }))
    });
    let state = rt.repo(key).expect("the repository is open");
    assert_eq!(state.absorb_check_error(), None);
    state.absorb_check().expect("a check").1.clone()
}

fn show(rt: &mut Runtime, key: &Path, path: &str) -> FileDiff {
    rt.select_change(key, Path::new(path), false);
    let wanted = Path::new(path).to_path_buf();
    poll_until(rt, |rt, _| {
        rt.repo(key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.target().path == wanted && !d.is_loading() && d.diff().is_some())
    });
    rt.repo(key)
        .and_then(|s| s.diff())
        .and_then(|d| d.diff())
        .cloned()
        .expect("diff")
}

fn line(diff: &FileDiff, kind: LineKind, text: &str) -> usize {
    (0..diff.line_count())
        .find(|&i| {
            diff.line(i)
                .is_some_and(|l| l.kind == kind && l.text == text.as_bytes())
        })
        .unwrap_or_else(|| panic!("no {kind:?} line {text:?}"))
}

fn stays(check: &Absorption, include_pushed: bool) -> Vec<(String, StayReason, u32)> {
    check
        .stays(include_pushed)
        .into_iter()
        .map(|s| (s.path, s.reason, s.hunks))
        .collect()
}

/// Absorbs the ticked changes, keeps every file and undoes; then absorbs
/// again with changes left out in the preview, which stay.
#[test]
fn absorbs_the_ticked_changes_and_keeps_every_file() {
    let repo = branch();
    // Line 3 belongs to "edit f top", line 25 to "add f", g's line 5 to
    // "add g"; base.txt is the default branch's, new.txt is new.
    let f = lines(30, &[(3, "THREE"), (25, "twenty-five")]);
    let g = lines(10, &[(5, "five")]);
    let base = lines(5, &[(2, "two")]);
    repo.write("f.txt", &f);
    repo.write("g.txt", &g);
    repo.write("base.txt", &base);
    repo.write("new.txt", "new\n");
    let before = repo.head();
    let (mut rt, key) = open(&repo);
    let found = check(&mut rt, &key, &repo, AbsorbSource::Working);
    let targets: Vec<(&str, Vec<(String, u32)>)> = found
        .targets
        .iter()
        .map(|t| (t.subject.as_str(), t.files()))
        .collect();
    assert_eq!(
        targets,
        [
            ("add g", vec![("g.txt".to_owned(), 1)]),
            ("edit f top", vec![("f.txt".to_owned(), 1)]),
            ("add f", vec![("f.txt".to_owned(), 1)]),
        ]
    );
    assert_eq!(
        stays(&found, false),
        [
            ("base.txt".to_owned(), StayReason::NoOwner, 1),
            ("new.txt".to_owned(), StayReason::Added, 0),
        ]
    );

    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Working, false, Vec::new())
    });
    assert_eq!(subjects(&repo), ["add g", "edit f top", "add f"]);
    assert_eq!(
        show_file(&repo, "HEAD~2", "f.txt"),
        lines(30, &[(25, "twenty-five")])
    );
    assert_eq!(
        show_file(&repo, "HEAD~1", "f.txt"),
        lines(30, &[(3, "THREE"), (25, "twenty-five")])
    );
    assert_eq!(show_file(&repo, "HEAD", "g.txt"), g);
    // Every file as it was; only what stayed is still a change.
    assert_eq!(
        (read(&repo, "f.txt"), read(&repo, "g.txt")),
        (f.clone(), g.clone())
    );
    assert_eq!(read(&repo, "base.txt"), base);
    assert_eq!(read(&repo, "new.txt"), "new\n");
    assert_eq!(
        repo.git(&["diff", "HEAD", "--name-only"]).trim(),
        "base.txt"
    );
    assert!(repo.git(&["stash", "list"]).trim().is_empty());

    // The undo strip offers it; undo keeps the files.
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    let undo = rt.repo(&key).unwrap().rebase_undo().cloned().unwrap();
    let done = undo.rewrite.expect("a history edit");
    assert_eq!(
        (done.kind, done.changes, done.commits, done.keep_files),
        (RewriteKind::Absorb, 3, 3, true)
    );
    ok(&mut rt, &key, |rt| rt.undo_rebase(&key));
    assert_eq!(repo.head(), before, "undo");
    assert_eq!(
        (read(&repo, "f.txt"), read(&repo, "g.txt")),
        (f.clone(), g.clone()),
        "undo keeps the files"
    );
    assert_eq!(
        repo.git(&["diff", "HEAD", "--name-only"]).trim(),
        "base.txt\nf.txt\ng.txt"
    );

    // Case: changes left out in the preview stay. With only f and g
    // changed, "edit f top" would take f's line 3, "add g" g's line 5 and
    // "add f" f's line 25; the preview leaves out g and all of "add f".
    repo.write("base.txt", &lines(5, &[]));
    fs::remove_file(repo.path().join("new.txt")).expect("remove new.txt");
    let found = check(&mut rt, &key, &repo, AbsorbSource::Working);
    let oid = |subject: &str| {
        found
            .targets
            .iter()
            .find(|t| t.subject == subject)
            .map(|t| t.oid.clone())
            .expect("a target")
    };
    let skipped = vec![
        (oid("add g"), "g.txt".to_owned()),
        (oid("add f"), "f.txt".to_owned()),
    ];
    let left = found.clone().without(&skipped);
    assert_eq!(
        left.targets
            .iter()
            .map(|t| t.subject.as_str())
            .collect::<Vec<_>>(),
        ["edit f top"],
        "left out: targets"
    );
    assert_eq!(
        stays(&left, false),
        [
            ("f.txt".to_owned(), StayReason::Skipped, 1),
            ("g.txt".to_owned(), StayReason::Skipped, 1),
        ],
        "left out: stays"
    );
    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Working, false, skipped.clone())
    });
    assert_eq!(subjects(&repo), ["add g", "edit f top", "add f"]);
    assert_eq!(
        show_file(&repo, "HEAD~1", "f.txt"),
        lines(30, &[(3, "THREE")]),
        "left out: line 3 absorbed"
    );
    assert_eq!(show_file(&repo, "HEAD", "g.txt"), lines(10, &[]));
    assert_eq!((read(&repo, "f.txt"), read(&repo, "g.txt")), (f, g));
    assert_eq!(
        repo.git(&["diff", "HEAD", "--name-only"]).trim(),
        "f.txt\ng.txt",
        "left out: still changes"
    );
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.rebase_undo())
            .and_then(|u| u.rewrite.as_ref())
            .is_some_and(|r| r.changes == 1)
    });
    let undo = rt.repo(&key).and_then(|s| s.rebase_undo()).cloned();
    let done = undo.and_then(|u| u.rewrite).expect("a history edit");
    assert_eq!((done.changes, done.commits), (1, 1), "left out: one change");
}

#[test]
fn absorbs_ticked_lines_only() {
    let repo = branch();
    // Line 3 changes and a line is added right after it, in one hunk;
    // only line 3's change is ticked. (Putting the rest back with a
    // three-way merge, as an autostash would, conflicts here.)
    let f = lines(
        30,
        &[(
            3,
            "THREE
extra",
        )],
    );
    repo.write("f.txt", &f);
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    assert!(rt.pick_lines(&key, &[line(&diff, LineKind::Added, "extra")], false));
    let found = check(&mut rt, &key, &repo, AbsorbSource::Working);
    assert_eq!(found.targets.len(), 1, "{found:#?}");
    assert_eq!(found.targets[0].subject, "edit f top");

    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Working, false, Vec::new())
    });
    assert_eq!(
        show_file(&repo, "HEAD~1", "f.txt"),
        lines(30, &[(3, "THREE")])
    );
    assert_eq!(read(&repo, "f.txt"), f);
    let left = repo.git(&["diff", "-U0", "HEAD", "--", "f.txt"]);
    assert!(left.contains("+extra"), "{left}");
    assert!(!left.contains("+THREE"), "{left}");
    assert!(repo.git(&["stash", "list"]).trim().is_empty());
}

#[test]
fn pushed_commits_take_changes_only_when_asked() {
    let repo = branch();
    repo.git(&["push", "--quiet", "-u", "origin", "feat"]);
    repo.commit("g.txt", &lines(10, &[(9, "nine")]), "edit g end");
    repo.write("f.txt", &lines(30, &[(3, "three"), (25, "twenty-five")]));
    repo.write("g.txt", &lines(10, &[(9, "NINE")]));
    let (mut rt, key) = open(&repo);
    let found = check(&mut rt, &key, &repo, AbsorbSource::Working);
    let list = rt.repo(&key).unwrap().rewritable().unwrap().clone();
    assert_eq!(found.changes(false), 1);
    assert_eq!(found.reach(&list, false), (1, 0));
    assert_eq!(found.reach(&list, true), (4, 3));
    assert_eq!(
        stays(&found, false),
        [("f.txt".to_owned(), StayReason::Pushed, 1)]
    );

    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Working, false, Vec::new())
    });
    assert_eq!(
        subjects(&repo),
        ["edit g end", "add g", "edit f top", "add f"]
    );
    assert_eq!(show_file(&repo, "HEAD", "g.txt"), lines(10, &[(9, "NINE")]));
    assert_eq!(
        show_file(&repo, "HEAD", "f.txt"),
        lines(30, &[(3, "three")])
    );
    assert_eq!(repo.git(&["diff", "HEAD", "--name-only"]).trim(), "f.txt");

    ready(&mut rt, &key, &repo);
    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Working, true, Vec::new())
    });
    assert_eq!(
        show_file(&repo, "HEAD~3", "f.txt"),
        lines(30, &[(25, "twenty-five")])
    );
    assert_eq!(
        show_file(&repo, "HEAD", "f.txt"),
        lines(30, &[(3, "three"), (25, "twenty-five")])
    );
    assert!(repo.git(&["diff", "HEAD", "--name-only"]).trim().is_empty());
}

#[test]
fn absorbs_a_commit_into_older_ones() {
    let repo = branch();
    repo.write("new.txt", "new\n");
    repo.write("f.txt", &lines(30, &[(3, "three"), (28, "twenty-eight")]));
    repo.write("g.txt", &lines(10, &[(1, "one")]));
    repo.git(&["add", "f.txt", "g.txt"]);
    repo.git(&["commit", "--quiet", "-m", "fix review"]);
    // A local change is kept around the edit.
    repo.write("base.txt", &lines(5, &[(1, "local")]));
    let (mut rt, key) = open(&repo);
    let fix = repo.head();
    let found = check(&mut rt, &key, &repo, AbsorbSource::Commit(fix.clone()));
    let subjects_found: Vec<&str> = found.targets.iter().map(|t| t.subject.as_str()).collect();
    assert_eq!(subjects_found, ["add g", "add f"]);
    assert!(found.empties_source(false));

    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Commit(fix.clone()), false, Vec::new())
    });
    assert_eq!(subjects(&repo), ["add g", "edit f top", "add f"]);
    assert_eq!(
        show_file(&repo, "HEAD~2", "f.txt"),
        lines(30, &[(28, "twenty-eight")])
    );
    assert_eq!(show_file(&repo, "HEAD", "g.txt"), lines(10, &[(1, "one")]));
    assert_eq!(read(&repo, "base.txt"), lines(5, &[(1, "local")]));

    // A commit with a new file keeps it and loses the rest.
    repo.commit("h.txt", "h\n", "add h");
    repo.write("g.txt", &lines(10, &[(1, "ONE")]));
    repo.git(&["add", "g.txt", "new.txt"]);
    repo.git(&["commit", "--quiet", "-m", "more"]);
    let more = repo.head();
    let found = check(&mut rt, &key, &repo, AbsorbSource::Commit(more.clone()));
    assert!(!found.empties_source(false));
    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Commit(more.clone()), false, Vec::new())
    });
    assert_eq!(subjects(&repo)[0], "more");
    assert_eq!(
        repo.git(&["show", "--name-only", "--format=", "HEAD"])
            .trim(),
        "new.txt"
    );
    assert_eq!(
        show_file(&repo, "HEAD~2", "g.txt"),
        lines(10, &[(1, "ONE")])
    );
}

/// Loads Fold in's check of commit `oid` and returns the conflicting commits.
fn fold_check(rt: &mut Runtime, key: &Path, repo: &TestRepo, oid: &str) -> Vec<String> {
    ready(rt, key, repo);
    rt.load_fold_in_check(key, oid).expect("the check starts");
    poll_until(rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::FoldInCheckLoaded { .. }))
    });
    rt.repo(key)
        .and_then(|s| s.fold_in_check(oid))
        .expect("a check")
        .to_vec()
}

/// Fold in's check finds the later commit a fold-in conflicts with and
/// writes nothing; a conflicting fold-in stops for the banner with the
/// changes on a shelf; a clean one folds them into the chosen commit.
#[test]
fn fold_in_checks_for_conflicts_then_stops_or_folds() {
    let repo = branch();
    let edit_f = repo.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
    let add_f = repo.git(&["rev-parse", "HEAD~2"]).trim().to_owned();
    let add_g = repo.head();
    // Line 3 changed in "edit f top", after "add f".
    repo.write("f.txt", &lines(30, &[(3, "THREE")]));
    let (mut rt, key) = open(&repo);

    // Case: the check, into "add f" and into "edit f top" itself (no later
    // commit changed f.txt).
    assert_eq!(
        fold_check(&mut rt, &key, &repo, &add_f),
        [edit_f.as_str()],
        "check: add f conflicts"
    );
    assert!(
        fold_check(&mut rt, &key, &repo, &edit_f).is_empty(),
        "check: edit f top is clean"
    );

    // Case: folding into "add f" anyway conflicts and stops for the banner;
    // the changes wait on an automatic shelf.
    let err = outcome(&mut rt, &key, |rt| rt.fold_in(&key, &add_f)).expect("conflicts");
    assert_eq!(err.kind, GitErrorKind::Conflict, "conflicting: {err}");
    settle(&mut rt, &key);
    assert!(
        matches!(
            rt.repo(&key).unwrap().operation(),
            Some(Operation::Rebase { interactive: true })
        ),
        "conflicting: the rebase waits"
    );
    let list = repo.git(&["stash", "list"]);
    assert!(
        list.contains("Kept while absorbing changes"),
        "conflicting: {list}"
    );
    repo.git(&["rebase", "--abort"]);
    repo.git(&["stash", "clear"]);

    // Case: far from line 3, "add f" takes it cleanly too; nothing was
    // written by the checks.
    let f = lines(30, &[(3, "three"), (25, "x")]);
    repo.write("f.txt", &f);
    rt.refresh(&key, gitbello_core::jobs::RefreshSet::all());
    settle(&mut rt, &key);
    assert!(
        fold_check(&mut rt, &key, &repo, &add_f).is_empty(),
        "check: far from line 3"
    );
    assert_eq!(subjects(&repo), ["add g", "edit f top", "add f"]);
    assert_eq!(
        rt.repo(&key).unwrap().operation(),
        None,
        "check: no operation"
    );

    // Case: fold into "add g".
    ready(&mut rt, &key, &repo);
    ok(&mut rt, &key, |rt| rt.fold_in(&key, &add_g));
    assert_eq!(subjects(&repo), ["add g", "edit f top", "add f"]);
    assert_eq!(show_file(&repo, "HEAD", "f.txt"), f, "fold: committed");
    assert_eq!(read(&repo, "f.txt"), f, "fold: the file kept");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).and_then(|s| s.rebase_undo()).is_some()
    });
    let done = rt
        .repo(&key)
        .unwrap()
        .rebase_undo()
        .unwrap()
        .rewrite
        .clone()
        .unwrap();
    assert_eq!(done.kind, RewriteKind::FoldIn, "fold: the undo strip");
    assert_eq!(done.subject, "add g", "fold: the undo strip");
}

#[test]
fn follows_renames_and_odd_names() {
    let repo = TestRepo::init();
    repo.commit("base.txt", "base\n", "base");
    repo.add_remote();
    let mut b = repo.build();
    b.branch("feat");
    b.switch("feat");
    b.commit("dir/ünï space.txt", &lines(20, &[]), "add file");
    b.finish();
    repo.git(&["mv", "dir/ünï space.txt", "dir/rénamed file.txt"]);
    repo.git(&["commit", "--quiet", "-m", "rename"]);
    repo.write("dir/rénamed file.txt", &lines(20, &[(10, "ten")]));
    let (mut rt, key) = open(&repo);
    let found = check(&mut rt, &key, &repo, AbsorbSource::Working);
    let subjects_found: Vec<&str> = found.targets.iter().map(|t| t.subject.as_str()).collect();
    assert_eq!(subjects_found, ["add file"]);
    ok(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Working, false, Vec::new())
    });
    assert_eq!(subjects(&repo), ["rename", "add file"]);
    assert_eq!(
        show_file(&repo, "HEAD~1", "dir/ünï space.txt"),
        lines(20, &[(10, "ten")])
    );
    assert!(repo.git(&["status", "--porcelain"]).trim().is_empty());
}

/// A HEAD moved since the check is refused; edits wait for the history
/// after HEAD moves, and a detached HEAD has no branch.
#[test]
fn a_moved_head_is_refused_and_edits_wait_for_the_history() {
    use gitbello_core::history_edit::{RewriteAction, RewriteBlock};
    use gitbello_core::jobs::RefreshSet;

    let repo = branch();
    repo.write("g.txt", &lines(10, &[(5, "five")]));
    let (mut rt, key) = open(&repo);

    // Case: another tool commits after the check, before the status
    // refreshes: Absorb is refused and the files stay.
    check(&mut rt, &key, &repo, AbsorbSource::Working);
    let before = repo.head();
    repo.commit("other.txt", "x\n", "elsewhere");
    let err = outcome(&mut rt, &key, |rt| {
        rt.absorb(&key, AbsorbSource::Working, false, Vec::new())
    });
    let err = err.expect("refused");
    assert_eq!(err.kind, GitErrorKind::Stale, "moved HEAD: {err}");
    assert_ne!(repo.head(), before, "moved HEAD");
    assert_eq!(
        read(&repo, "g.txt"),
        lines(10, &[(5, "five")]),
        "moved HEAD"
    );

    // Case: HEAD moves: until its commits are read again, the edits wait for
    // them; they never say there is no branch.
    ready(&mut rt, &key, &repo);
    repo.commit("h.txt", "h\n", "add h");
    let head = repo.head();
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        let state = rt.repo(&key).expect("the repository is open");
        if state.status().and_then(|s| s.oid.as_deref()) != Some(head.as_str()) {
            return false;
        }
        let reach = state.rewrite_reach(&head, &RewriteAction::Drop);
        assert_ne!(reach, Err(RewriteBlock::NoBranch));
        if reach == Err(RewriteBlock::Loading) {
            assert_eq!(state.absorb_block_reason(), Some("History still loading"));
        }
        reach.is_ok()
    });

    repo.git(&["checkout", "-q", "--detach"]);
    rt.refresh(&key, RefreshSet::all());
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.current_branch().is_none())
    });
    let state = rt.repo(&key).expect("the repository is open");
    assert_eq!(
        state.rewrite_reach(&head, &RewriteAction::Drop),
        Err(RewriteBlock::NoBranch)
    );
    assert_eq!(state.absorb_block_reason(), Some("No branch checked out"));
}
