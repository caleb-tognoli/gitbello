//! Commit groups (ARCHITECTURE §3.10, `commit_groups.rs`) through the
//! runtime on a real repository: groups planned, saved to `repos.toml`, the
//! app closed while the files change, and the groups restored and checked
//! against the new diffs; and a run of groups committed in order with its
//! stop, Commit anyway, undo, Commit this group only and push; and the
//! group views: their files and lines, moves, discard, shelve, typing,
//! line counts and Delete group's undo.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::backend::CommitOptions;
use gitbello_core::commit_groups::{GroupView, MoveTarget, UngroupedFile};
use gitbello_core::diff::{FileDiff, LineKind};
use gitbello_core::draft::EditKind;
use gitbello_core::git::GitErrorKind;
use gitbello_core::merge::UndoMode;
use gitbello_core::runtime::{
    DiffSlot, DraftOp, GroupRun, JobState, LineView, Runtime, RuntimeEvent,
};
use gitbello_core::search::{PreviewLoad, SearchQuery};
use gitbello_core::ui_state::UiState;
use gitbello_core::undo_order::UndoKind;
use support::rt::{finish, open, poll_until, result, settle, succeed};
use support::{TempDir, TestRepo};

const BASE: &str = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\n";

/// Selects `path` in the Changes view and waits for its diff.
fn show(rt: &mut Runtime, key: &Path, path: &str) -> FileDiff {
    rt.select_change(key, Path::new(path), false);
    let wanted = PathBuf::from(path);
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

/// Each changed line of f.txt with its group (`0`: ungrouped), as `+B:1`
/// (the whole diff, also while a view shows part of it).
fn owned(rt: &mut Runtime, key: &Path) -> Vec<String> {
    let shown = show(rt, key, "f.txt");
    let state = rt.repo(key).expect("open");
    let diff = state
        .diff()
        .and_then(|d| d.group_view())
        .map_or(shown, |v| (*v.full).clone());
    let selection = state.selection();
    let groups = selection.line_groups(Path::new("f.txt"), &diff);
    (0..diff.line_count())
        .filter_map(|i| {
            let line = diff.line(i)?;
            let sign = match line.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                _ => return None,
            };
            let text = String::from_utf8_lossy(line.text);
            Some(format!("{sign}{text}:{}", groups[i].unwrap_or(0)))
        })
        .collect()
}

#[test]
fn groups_survive_a_restart_and_changed_lines_follow_the_rules() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "base");
    repo.commit("g.txt", "one\n", "g");
    repo.write(
        "f.txt",
        &BASE.replace("b\n", "B\n").replace("k\n", "k\nx\nx\n"),
    );
    repo.write("g.txt", "two\n");
    let ui_dir = TempDir::new("ui");
    let ui_file = ui_dir.path().join("repos.toml");

    // Group 1: B and g.txt; group 2: the two x.
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    let x = line(&diff, LineKind::Added, "x");
    let x_hunk = (0..x)
        .rev()
        .find(|&i| diff.line(i).is_some_and(|l| l.kind == LineKind::Hunk));
    assert!(rt.pick_lines(&key, &[x_hunk.expect("hunk")], false));
    rt.set_commit_group_message(&key, 1, "First", "");
    let second = rt.new_commit_group(&key).expect("a group");
    rt.set_commit_group_message(&key, second, "Second", "Why");
    // The new group's view holds nothing yet: tick the x in Ungrouped's.
    assert!(rt.set_group_view(&key, GroupView::Ungrouped));
    let diff = show(&mut rt, &key, "f.txt");
    let x = line(&diff, LineKind::Added, "x");
    let x_hunk = (0..x)
        .rev()
        .find(|&i| diff.line(i).is_some_and(|l| l.kind == LineKind::Hunk));
    assert!(rt.pick_lines(&key, &[x_hunk.expect("hunk")], true));
    settle(&mut rt, &key);
    assert_eq!(owned(&mut rt, &key), ["-b:1", "+B:1", "+x:2", "+x:2"]);

    let mut ui = UiState::load(Some(ui_file.clone()));
    let saved = rt.saved_commit_groups(&key).expect("two groups");
    ui.set_commit_groups(repo.path(), Some(saved))
        .expect("save");
    drop(rt);

    // While the app is closed: a line typed in group 1's block, the x
    // retyped as one y, a new block, and g.txt staged elsewhere.
    repo.write(
        "f.txt",
        &BASE
            .replace("b\n", "B\nB2\n")
            .replace("f\n", "F\n")
            .replace("k\n", "k\ny\n"),
    );
    repo.git(&["add", "g.txt"]);

    let ui = UiState::load(Some(ui_file));
    let saved = ui.commit_groups(repo.path()).expect("saved");
    let (mut rt, key) = open(&repo);
    assert!(rt.restore_commit_groups(&key, &saved));
    settle(&mut rt, &key);
    let selection = rt.repo(&key).expect("open").selection();
    let names: Vec<&str> = selection
        .groups()
        .iter()
        .map(|g| g.summary.as_str())
        .collect();
    assert_eq!(names, ["First", "Second"]);
    assert_eq!(selection.selected_group().body, "Why");
    assert_eq!(
        selection.ungrouped(),
        [
            UngroupedFile {
                path: PathBuf::from("f.txt"),
                whole: false
            },
            UngroupedFile {
                path: PathBuf::from("g.txt"),
                whole: true
            },
        ],
        "the new block, and g.txt staged outside gitbello"
    );
    assert_eq!(
        owned(&mut rt, &key),
        ["-b:1", "+B:1", "+B2:1", "-f:0", "+F:0", "+y:2"]
    );

    // Back to one group: nothing is saved.
    assert!(rt.delete_commit_group(&key, 1));
    assert_eq!(rt.saved_commit_groups(&key), None);
}

/// The commit-msg hook of the run: it logs each message's first line,
/// rejects "Second" and, on "First", rewrites `n.txt` (a later group's
/// whole file) on disk, as a formatter would.
const HOOK: &str = r#"#!/bin/sh
msg=$(head -n1 "$1")
echo "$msg" >> .git/hook.log
case "$msg" in
Second) echo 'second rejected' >&2; exit 1;;
First) echo rewritten > n.txt;;
esac
exit 0
"#;

fn set_hook(repo: &TestRepo, script: Option<&str>) {
    let hooks = repo.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).expect("hooks dir");
    let path = hooks.join("commit-msg");
    let Some(script) = script else {
        let _ = std::fs::remove_file(path);
        return;
    };
    std::fs::write(&path, script).expect("hook");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
}

/// The run the undo strip offers, once HEAD's details (read after the
/// refs) say its last commit is unpushed.
fn undo_offered(rt: &mut Runtime, key: &Path) -> Option<GroupRun> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        rt.poll();
        let state = rt.repo(key).expect("open");
        if let Some(run) = state.group_run_undo() {
            return Some(run.clone());
        }
        if std::time::Instant::now() > deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn names(rt: &Runtime, key: &Path) -> Vec<String> {
    let selection = rt.repo(key).expect("open").selection();
    selection
        .groups()
        .iter()
        .map(|g| g.summary.clone())
        .collect()
}

/// The subjects from `start` (exclusive) to HEAD, oldest first.
fn subjects(repo: &TestRepo, start: &str) -> Vec<String> {
    repo.git(&["log", "--reverse", "--format=%s", &format!("{start}..HEAD")])
        .lines()
        .map(str::to_owned)
        .collect()
}

fn at(repo: &TestRepo, rev: &str, path: &str) -> String {
    repo.try_git(&["show", &format!("{rev}:{path}")])
        .map(|o| o.stdout_text())
        .unwrap_or_default()
}

/// The f.txt lines of the working copy as `<sign><text>:<group>` (see
/// [`owned`]) and each group's name.
fn plan(rt: &mut Runtime, key: &Path) -> (Vec<String>, Vec<String>) {
    (owned(rt, key), names(rt, key))
}

#[test]
fn groups_commit_as_a_run_with_one_undo() {
    let repo = TestRepo::init();
    repo.commit("f.txt", BASE, "f");
    repo.commit("w.txt", "w\n", "w");
    let remote = repo.add_remote();
    let start = repo.head();
    // f.txt: b→B (group 1), f→F (ungrouped), two x (group 2); w.txt
    // whole (group 1); n.txt new (group 3); group 4 empty.
    repo.write(
        "f.txt",
        &BASE
            .replace("b\n", "B\n")
            .replace("f\n", "F\n")
            .replace("k\n", "k\nx\nx\n"),
    );
    repo.write("w.txt", "W\n");
    repo.write("n.txt", "new\n");
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    let f_lines = [
        line(&diff, LineKind::Removed, "f"),
        line(&diff, LineKind::Added, "F"),
    ];
    let x = line(&diff, LineKind::Added, "x");
    let x_lines = [x, x + 1];
    assert!(rt.pick_lines(&key, &f_lines, false));
    assert!(rt.pick_lines(&key, &x_lines, false));
    assert!(rt.pick_files(&key, &[PathBuf::from("n.txt")], false));
    rt.set_commit_group_message(&key, 1, "First", "");
    let second = rt.new_commit_group(&key).expect("group");
    rt.set_commit_group_message(&key, second, "Second", "");
    assert!(rt.set_group_view(&key, GroupView::Ungrouped));
    let diff = show(&mut rt, &key, "f.txt");
    let x = line(&diff, LineKind::Added, "x");
    assert!(rt.pick_lines(&key, &[x, x + 1], true));
    let third = rt.new_commit_group(&key).expect("group");
    rt.set_commit_group_message(&key, third, "Third", "");
    assert!(rt.pick_files(&key, &[PathBuf::from("n.txt")], true));
    rt.new_commit_group(&key).expect("an empty group");
    settle(&mut rt, &key);
    let planned = plan(&mut rt, &key);
    assert_eq!(
        planned,
        (
            vec!["-b:1", "+B:1", "-f:0", "+F:0", "+x:2", "+x:2"]
                .into_iter()
                .map(String::from)
                .collect(),
            vec!["First", "Second", "Third", ""]
                .into_iter()
                .map(String::from)
                .collect()
        )
    );
    let state = rt.repo(&key).expect("open");
    assert_eq!(
        state.run_groups(),
        [1, second, third],
        "the empty one skipped"
    );
    assert_eq!(state.run_block(Some("")), None);

    // The hook rejects group 2: group 1 landed and left, group 2 is
    // selected with the hook's output, group 3 waits.
    set_hook(&repo, Some(HOOK));
    let job = rt.commit(&key, String::new(), false);
    let error = finish(&mut rt, &key, job).expect("stopped");
    assert_eq!(error.kind, GitErrorKind::HookRejected);
    assert!(error.stderr.contains("second rejected"), "{error:?}");
    assert_eq!(subjects(&repo, &start), ["First"]);
    assert_eq!(at(&repo, "HEAD", "f.txt"), BASE.replace("b\n", "B\n"));
    assert_eq!(at(&repo, "HEAD", "w.txt"), "W\n");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("n.txt")).unwrap(),
        "rewritten\n",
        "the hook of First rewrote n.txt"
    );
    let state = rt.repo(&key).expect("open");
    assert_eq!(names(&rt, &key), ["Second", "Third", ""]);
    assert_eq!(state.selection().selected_group().id, second);
    let run = undo_offered(&mut rt, &key).expect("the run so far");
    assert_eq!(
        (run.landed.len(), run.total, run.stopped),
        (1, 3, Some(second))
    );
    assert_eq!(run.landed[0].summary, "First");

    // Commit anyway: group 2 skips the hook, group 3 runs it (this run
    // read n.txt after First's hook had rewritten it).
    let job = rt.commit_with(
        &key,
        "Second\n".into(),
        CommitOptions {
            skip_hooks: true,
            ..CommitOptions::default()
        },
    );
    let events = poll_until(&mut rt, |_, ev| result(ev, job.expect("job")).is_some());
    let finished: Vec<&JobState> = events
        .iter()
        .filter_map(|e| match e {
            RuntimeEvent::Job { job: j, state, .. } if Some(*j) == job => Some(state),
            _ => None,
        })
        .filter(|s| matches!(s, JobState::Finished(_)))
        .collect();
    assert_eq!(
        finished,
        [&JobState::Finished(None)],
        "one success, after all"
    );
    settle(&mut rt, &key);
    assert_eq!(subjects(&repo, &start), ["First", "Second", "Third"]);
    assert_eq!(
        at(&repo, "HEAD~1", "f.txt"),
        BASE.replace("b\n", "B\n").replace("k\n", "k\nx\nx\n")
    );
    assert_eq!(at(&repo, "HEAD~1", "n.txt"), "");
    assert_eq!(at(&repo, "HEAD", "n.txt"), "rewritten\n");
    let log = std::fs::read_to_string(repo.path().join(".git/hook.log")).unwrap();
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        ["First", "Second", "Third"]
    );
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    assert_eq!(
        repo.git(&["diff", "--name-only"]),
        "f.txt",
        "f→F left as a local change"
    );
    assert_eq!(names(&rt, &key), [""], "the empty group is left");
    let run = undo_offered(&mut rt, &key).expect("the whole run");
    assert_eq!((run.landed.len(), run.total, run.stopped), (3, 3, None));

    // Undo: back to the start, every group as before the run.
    let job = rt.undo_commit_groups(&key);
    succeed(&mut rt, &key, job);
    assert_eq!(repo.head(), start);
    assert_eq!(plan(&mut rt, &key), planned);
    assert!(rt.repo(&key).expect("open").group_run().is_none());
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        "M f.txt\n M w.txt\n?? n.txt"
    );

    // Commit this group only: group 2 alone, the others matched onto the
    // new HEAD; its Undo commit puts the group back.
    set_hook(&repo, None);
    let job = rt.commit_group_only(&key, second, "", CommitOptions::default());
    succeed(&mut rt, &key, job);
    assert_eq!(subjects(&repo, &start), ["Second"]);
    assert_eq!(at(&repo, "HEAD", "f.txt"), BASE.replace("k\n", "k\nx\nx\n"));
    assert_eq!(names(&rt, &key), ["First", "Third", ""]);
    // The diff reloads after the commit.
    settle(&mut rt, &key);
    assert_eq!(owned(&mut rt, &key), ["-b:1", "+B:1", "-f:0", "+F:0"]);
    // Undo commit waits for HEAD's info.
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.undoable_commit().is_some())
    });
    let head = repo.head();
    let job = rt.undo_commit(&key, &head, UndoMode::KeepChanges);
    let events = poll_until(&mut rt, |_, ev| result(ev, job.expect("job")).is_some());
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::CommitUndone { message, .. } if message.is_empty())));
    settle(&mut rt, &key);
    assert_eq!(repo.head(), start);
    assert_eq!(plan(&mut rt, &key), planned);

    // Again, then the rest as a run whose First hook rewrites n.txt
    // between its commits: Third still takes n.txt as the run read it.
    let job = rt.commit_group_only(&key, second, "", CommitOptions::default());
    succeed(&mut rt, &key, job);
    repo.write("n.txt", "new\n");
    settle(&mut rt, &key);
    set_hook(&repo, Some(HOOK));
    // Sign off covers every commit of a run.
    assert!(rt.set_sign_off(&key, true));
    let job = rt.commit(&key, String::new(), false);
    succeed(&mut rt, &key, job);
    assert_eq!(subjects(&repo, &start), ["Second", "First", "Third"]);
    let signed =
        |rev: &str| repo.git(&["show", "-s", "--format=%(trailers:key=Signed-off-by)", rev]);
    assert!(!signed("HEAD").is_empty(), "Third");
    assert!(!signed("HEAD~1").is_empty(), "First");
    assert!(signed("HEAD~2").is_empty(), "Second, before it was on");
    assert_eq!(at(&repo, "HEAD", "n.txt"), "new\n", "the run's snapshot");
    assert_eq!(
        repo.git(&["diff", "--name-only"]),
        "f.txt\nn.txt",
        "the rewrite stays a local change"
    );
    assert_eq!(undo_offered(&mut rt, &key).map(|r| r.total), Some(2));

    // HEAD moved: no undo; back on the run's last commit, it is offered.
    repo.git(&["commit", "--allow-empty", "-q", "-m", "outside"]);
    settle(&mut rt, &key);
    assert!(rt.repo(&key).expect("open").group_run().is_none());
    assert_eq!(rt.undo_commit_groups(&key), None);
    repo.git(&["reset", "-q", "--soft", "HEAD~1"]);
    settle(&mut rt, &key);
    assert!(undo_offered(&mut rt, &key).is_some());

    // Commit and push pushes once, after the run: all of it reaches the
    // remote, and the pushed run is no longer offered as an undo.
    let job = rt.push(&key, None);
    succeed(&mut rt, &key, job);
    let pushed = repo.git(&[
        "--git-dir",
        &support::path_arg(&remote),
        "rev-parse",
        "main",
    ]);
    assert_eq!(pushed, repo.head());
    // Once HEAD's details are read again after the push.
    settle(&mut rt, &key);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.group_run_undo().is_none())
    });
}

/// `l1`..`l20`.
fn twenty() -> String {
    (1..=20).map(|i| format!("l{i}\n")).collect()
}

/// The files the Changes list shows, sorted.
fn listed(rt: &Runtime, key: &Path) -> Vec<String> {
    let state = rt.repo(key).expect("open");
    let status = state.status().expect("status");
    let mut paths: Vec<String> = state
        .changes()
        .indices()
        .iter()
        .map(|&i| status.changes[i].path.to_string_lossy().replace('\\', "/"))
        .collect();
    paths.sort();
    paths
}

/// The diff's rows as `@@ …`, ` ctx`, `-old`, `+new`.
fn rows(diff: &FileDiff) -> Vec<String> {
    (0..diff.line_count())
        .filter_map(|i| diff.line(i))
        .map(|line| {
            let text = String::from_utf8_lossy(line.text);
            match line.kind {
                LineKind::Hunk => text.split(" @@").next().unwrap_or("").to_owned() + " @@",
                LineKind::Context => format!(" {text}"),
                LineKind::Added => format!("+{text}"),
                LineKind::Removed => format!("-{text}"),
            }
        })
        .collect()
}

/// Shows `view`, then f.txt in it.
fn view(rt: &mut Runtime, key: &Path, view: GroupView) -> FileDiff {
    rt.set_group_view(key, view);
    show(rt, key, "f.txt")
}

fn counts(rt: &Runtime, key: &Path, view: GroupView) -> (usize, Option<u32>) {
    let c = rt.repo(key).expect("open").group_counts(view);
    (c.files, c.lines)
}

fn draft_ready(rt: &Runtime, key: &Path) -> bool {
    rt.repo(key).is_some_and(|s| s.draft_status().ready)
}

/// Types `text` at `at` (line, column) in f.txt's draft and saves it.
fn type_and_save(rt: &mut Runtime, key: &Path, text: &str, at: (usize, usize)) {
    poll_until(rt, |rt, _| draft_ready(rt, key));
    rt.edit_draft(
        key,
        DraftOp::Replace {
            from: at,
            to: at,
            text: text.to_owned(),
            kind: EditKind::Type,
        },
    )
    .expect("typed");
    let job = rt.save_draft(key, false);
    succeed(rt, key, job);
    settle(rt, key);
}

#[test]
fn group_views_show_their_lines_and_act_on_them() {
    use GroupView::{Group, Ungrouped};
    let repo = TestRepo::init();
    repo.commit("f.txt", &twenty(), "f");
    repo.commit("w.txt", "w\n", "w");
    repo.commit("g.txt", "g\n", "g");
    // f.txt: A2 (group 1), B4 (2), C6 (3) in one hunk, U16 ungrouped;
    // w.txt whole in 2, n.txt new in 3, g.txt whole ungrouped, u.txt new
    // with u1 in 1 and u2 ungrouped.
    repo.write(
        "f.txt",
        &twenty()
            .replace("l2\n", "A2\n")
            .replace("l4\n", "B4\n")
            .replace("l6\n", "C6\n")
            .replace("l16\n", "U16\n"),
    );
    repo.write("w.txt", "W\n");
    repo.write("n.txt", "n1\nn2\n");
    repo.write("g.txt", "G\n");
    repo.write("u.txt", "u1\nu2\n");
    let (mut rt, key) = open(&repo);
    let changes = DiffSlot::Changes;

    // Moves by the rows shown: one group's f.txt, then group 1's view.
    let diff = show(&mut rt, &key, "f.txt");
    let b4 = [
        line(&diff, LineKind::Removed, "l4"),
        line(&diff, LineKind::Added, "B4"),
    ];
    assert!(rt.move_lines_in(&key, changes, MoveTarget::NewGroup, &b4));
    assert_eq!(
        rt.repo(&key).expect("open").group_view(),
        Some(Group(1)),
        "1 stays"
    );
    let diff = show(&mut rt, &key, "f.txt");
    assert_eq!(
        rows(&diff)[..9],
        [
            "@@ -1,9 +1,9 @@",
            " l1",
            "-l2",
            "+A2",
            " l3",
            " B4",
            " l5",
            "-l6",
            "+C6"
        ]
    );
    let c6 = [
        line(&diff, LineKind::Removed, "l6"),
        line(&diff, LineKind::Added, "C6"),
    ];
    assert!(rt.move_lines_in(&key, changes, MoveTarget::NewGroup, &c6));
    let diff = show(&mut rt, &key, "f.txt");
    let u16 = (0..diff.line_count())
        .rev()
        .find(|&i| diff.line(i).is_some_and(|l| l.kind == LineKind::Hunk))
        .expect("U16's hunk");
    assert!(rt.move_lines_in(&key, changes, MoveTarget::Ungrouped, &[u16]));
    assert!(rt.move_files_in(&key, MoveTarget::Group(2), &[PathBuf::from("w.txt")]));
    assert!(rt.move_files_in(&key, MoveTarget::Group(3), &[PathBuf::from("n.txt")]));
    assert!(rt.move_files_in(&key, MoveTarget::Ungrouped, &[PathBuf::from("g.txt")]));
    let diff = show(&mut rt, &key, "u.txt");
    let u2 = [line(&diff, LineKind::Added, "u2")];
    assert!(rt.move_lines_in(&key, changes, MoveTarget::Ungrouped, &u2));
    for (id, name) in [(1, "One"), (2, "Two"), (3, "Three")] {
        rt.set_commit_group_message(&key, id, name, "");
    }
    settle(&mut rt, &key);
    assert_eq!(
        owned(&mut rt, &key),
        ["-l2:1", "+A2:1", "-l4:2", "+B4:2", "-l6:3", "+C6:3", "-l16:0", "+U16:0"]
    );

    // Each view: its files, and f.txt's lines on the others' changes.
    let diff = view(&mut rt, &key, Group(2));
    assert_eq!(listed(&rt, &key), ["f.txt", "w.txt"]);
    assert_eq!(
        rows(&diff),
        [
            "@@ -1,7 +1,7 @@",
            " l1",
            " A2",
            " l3",
            "-l4",
            "+B4",
            " l5",
            " C6",
            " l7"
        ]
    );
    let state = rt.repo(&key).expect("open");
    let old = state
        .diff()
        .and_then(|d| d.old_file())
        .expect("the view's old side");
    assert_eq!(
        old.line(16),
        Some(&b"U16"[..]),
        "a gap reads the others' lines"
    );
    let groups = state.line_groups(changes);
    assert_eq!((groups[4], groups[5], groups[6]), (Some(2), Some(2), None));
    // Which view shows a line's change (from group 2's), as Show changes
    // in Files asks.
    let f = Path::new("f.txt");
    let place = |path: &Path, line: u32| state.line_view(changes, path, line);
    assert_eq!(place(f, 4), LineView::Shown);
    assert_eq!(place(f, 2), LineView::In(Group(1)));
    assert_eq!(place(f, 6), LineView::In(Group(3)));
    assert_eq!(place(f, 15), LineView::In(Ungrouped), "the nearest change");
    assert_eq!(place(Path::new("n.txt"), 1), LineView::In(Group(3)));
    assert_eq!(place(Path::new("g.txt"), 1), LineView::In(Ungrouped));
    assert_eq!(place(Path::new("w.txt"), 1), LineView::Wait, "not read");
    view(&mut rt, &key, Group(3));
    assert_eq!(listed(&rt, &key), ["f.txt", "n.txt"]);
    let diff = view(&mut rt, &key, Ungrouped);
    assert_eq!(listed(&rt, &key), ["f.txt", "g.txt", "u.txt"]);
    assert_eq!(rows(&diff)[4..6], ["-l16", "+U16"]);
    assert_eq!(counts(&rt, &key, Group(1)), (2, Some(3)));
    assert_eq!(counts(&rt, &key, Group(2)), (2, Some(4)));
    assert_eq!(counts(&rt, &key, Group(3)), (2, Some(4)));
    assert_eq!(counts(&rt, &key, Ungrouped), (3, Some(5)));

    // Discard in Ungrouped's view: U16 alone of f.txt, g.txt whole, u2
    // alone of the new u.txt.
    let paths = ["f.txt", "g.txt", "u.txt"].map(PathBuf::from).to_vec();
    let job = rt.discard_files(&key, paths);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    let disk = |p: &str| std::fs::read_to_string(repo.path().join(p)).expect("file");
    assert_eq!(disk("g.txt"), "g\n");
    assert_eq!(disk("u.txt"), "u1\n");
    assert_eq!(
        disk("f.txt"),
        twenty()
            .replace("l2\n", "A2\n")
            .replace("l4\n", "B4\n")
            .replace("l6\n", "C6\n")
    );
    assert_eq!(
        rt.repo(&key).expect("open").group_view(),
        Some(Group(3)),
        "Ungrouped emptied: the selected group's view"
    );
    // An edit of a whole file recounts it.
    repo.write("w.txt", "W\nW2\n");
    settle(&mut rt, &key);
    assert_eq!(counts(&rt, &key, Group(2)), (2, Some(5)));

    // Typing in group 1's view: a new block joins 1, one touching only
    // group 3's C6 joins 3.
    view(&mut rt, &key, Group(1));
    type_and_save(&mut rt, &key, "\nT1", (10, 3));
    view(&mut rt, &key, Group(1));
    type_and_save(&mut rt, &key, "\nT2", (5, 2));
    assert_eq!(
        owned(&mut rt, &key),
        ["-l2:1", "+A2:1", "-l4:2", "+B4:2", "-l6:3", "+C6:3", "+T2:3", "+T1:1"]
    );

    // Delete group 3, move n.txt into 1, Edit → Undo: 3 is back between
    // 2 and nothing, with C6 and T2 (still ungrouped) but not n.txt.
    assert_eq!(
        rt.repo(&key).expect("open").newest_undo(),
        Some(UndoKind::Save)
    );
    assert!(rt.delete_commit_group(&key, 3));
    assert!(rt.move_files_in(&key, MoveTarget::Group(1), &[PathBuf::from("n.txt")]));
    assert_eq!(
        rt.repo(&key).expect("open").newest_undo(),
        Some(UndoKind::DeleteGroup)
    );
    assert!(rt.undo_delete_commit_group(&key));
    assert_eq!(
        rt.repo(&key).expect("open").newest_undo(),
        Some(UndoKind::Save)
    );
    settle(&mut rt, &key);
    assert_eq!(names(&rt, &key), ["One", "Two", "Three"]);
    assert_eq!(
        owned(&mut rt, &key),
        ["-l2:1", "+A2:1", "-l4:2", "+B4:2", "-l6:3", "+C6:3", "+T2:3", "+T1:1"]
    );
    assert_eq!(counts(&rt, &key, Group(3)), (1, Some(3)));
    assert_eq!(counts(&rt, &key, Group(1)), (3, Some(6)));

    // Shelve in a view: group 2's B4 by its rows, group 3's part of f.txt.
    let diff = view(&mut rt, &key, Group(2));
    let b4 = [
        line(&diff, LineKind::Removed, "l4"),
        line(&diff, LineKind::Added, "B4"),
    ];
    let job = rt.shelve_lines(&key, &b4, "b4");
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    view(&mut rt, &key, Group(3));
    let job = rt.shelve_picked(&key, vec![PathBuf::from("f.txt")], "three");
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(
        disk("f.txt"),
        twenty()
            .replace("l2\n", "A2\n")
            .replace("l11\n", "l11\nT1\n")
    );
    assert_eq!(
        repo.git(&["stash", "list", "--format=%s"]).lines().count(),
        2
    );

    // A run stopped on its last group (one group left) goes on with Commit
    // anyway, so its one undo covers every commit.
    repo.write("z.txt", "z\n");
    settle(&mut rt, &key);
    assert!(rt.move_files_in(&key, MoveTarget::Group(3), &[PathBuf::from("z.txt")]));
    rt.select_commit_group(&key, 3);
    let start = repo.head();
    set_hook(&repo, Some(REJECT_THREE));
    let job = rt.commit(&key, "Three".into(), false);
    let error = finish(&mut rt, &key, job).expect("stopped");
    assert_eq!(error.kind, GitErrorKind::HookRejected);
    settle(&mut rt, &key);
    assert_eq!(subjects(&repo, &start), ["One", "Two"]);
    assert_eq!(names(&rt, &key), ["Three"]);
    let options = CommitOptions {
        skip_hooks: true,
        ..CommitOptions::default()
    };
    let job = rt.commit_with(&key, "Three".into(), options);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(subjects(&repo, &start), ["One", "Two", "Three"]);
    let run = undo_offered(&mut rt, &key).expect("the whole run");
    assert_eq!((run.landed.len(), run.total, run.stopped), (3, 3, None));
    let job = rt.undo_commit_groups(&key);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(repo.head(), start);
    assert_eq!(names(&rt, &key), ["One", "Two", "Three"]);
    set_hook(&repo, None);
}

/// A commit-msg hook that rejects "Three".
const REJECT_THREE: &str = r#"#!/bin/sh
case "$(head -n1 "$1")" in
Three) echo 'three rejected' >&2; exit 1;;
esac
exit 0
"#;

/// One draft typed in two groups' views and in Search: saved at once, each
/// line goes by where it was typed, also when a first save was refused.
#[test]
fn lines_join_the_group_whose_view_they_were_typed_in() {
    use GroupView::Group;
    let repo = TestRepo::init();
    repo.commit("f.txt", &twenty(), "f");
    let edited = twenty().replace("l2\n", "A2\n").replace("l4\n", "B4\n");
    repo.write("f.txt", &edited);
    let (mut rt, key) = open(&repo);
    let diff = show(&mut rt, &key, "f.txt");
    let b4 = [
        line(&diff, LineKind::Removed, "l4"),
        line(&diff, LineKind::Added, "B4"),
    ];
    assert!(rt.move_lines_in(&key, DiffSlot::Changes, MoveTarget::NewGroup, &b4));
    settle(&mut rt, &key);

    let edit = |rt: &mut Runtime, slot: DiffSlot, text: &str, at: (usize, usize)| {
        poll_until(rt, |rt, _| {
            rt.repo(&key).is_some_and(|s| {
                s.draft_status_in(slot).ready && s.draft_status_in(slot).path == Path::new("f.txt")
            })
        });
        let op = DraftOp::Replace {
            from: at,
            to: at,
            text: text.to_owned(),
            kind: EditKind::Other,
        };
        assert!(rt.edit_draft_in(&key, slot, op).is_some(), "{text}");
    };
    // After l11, l14 and l17, each on its own.
    view(&mut rt, &key, Group(1));
    edit(&mut rt, DiffSlot::Changes, "\nT1", (10, 3));
    rt.set_group_view(&key, Group(2));
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    edit(&mut rt, DiffSlot::Changes, "\nT2", (14, 3));
    let query = SearchQuery {
        text: "l20".to_owned(),
        ..SearchQuery::default()
    };
    rt.search_repo(&key, query);
    poll_until(&mut rt, |rt, _| {
        let search = rt.repo(&key).and_then(|s| s.repo_search());
        search
            .and_then(|s| s.preview())
            .is_some_and(|p| p.load() == PreviewLoad::Text)
    });
    assert!(rt.begin_draft(&key, DiffSlot::Search));
    edit(&mut rt, DiffSlot::Search, "\nS", (18, 3));

    // Changed outside meanwhile: the save writes nothing.
    repo.write("f.txt", &edited.replace("l20\n", "l20\nOUT\n"));
    let paths = [PathBuf::from("f.txt")];
    let job = rt.save_drafts(&key, &paths, false);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert!(rt.repo(&key).expect("open").has_unsaved_draft());
    let job = rt.save_drafts(&key, &paths, true);
    succeed(&mut rt, &key, job);
    settle(&mut rt, &key);
    assert_eq!(
        owned(&mut rt, &key),
        ["-l2:1", "+A2:1", "-l4:2", "+B4:2", "+T1:1", "+T2:2", "+S:0"]
    );
}
