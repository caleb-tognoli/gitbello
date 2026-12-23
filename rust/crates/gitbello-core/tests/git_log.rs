//! The Git log through the runtime, on temporary repositories: what a job
//! leaves in it (its object, commands, output and result), the rows under a
//! filter, and what another run of the app reads back.

use crate::support;

use std::path::{Path, PathBuf};

use gitbello_core::action_log::{Filter, ObjectKind, RowKind, Run, RunState, FILE_NAME};
use gitbello_core::git::GitErrorKind;
use gitbello_core::runtime::{normalize, Runtime, RuntimeEvent};
use support::rt::{ok, open, outcome, poll_until};
use support::TestRepo;

/// The runs under `filter`, newest first, background ones left out.
fn actions(rt: &mut Runtime, filter: Filter) -> Vec<Run> {
    rt.set_git_log_filter(Filter {
        hide_background: true,
        ..filter
    });
    let count = rt.git_log().rows.len();
    let rows = rt.git_log_rows(0, count);
    rows.into_iter().filter_map(|(_, run)| run).collect()
}

/// `label object` per run.
fn told(runs: &[Run]) -> Vec<String> {
    let tell = |run: &Run| {
        let object = run.object.as_ref();
        format!("{} {}", run.label, object.map_or("", |o| o.name.as_str()))
    };
    runs.iter().map(tell).collect()
}

fn with_file(repo: &TestRepo, file: &Path) -> (Runtime, PathBuf) {
    let (rt, key) = open(repo);
    rt.set_git_log_file(file.to_path_buf());
    (rt, key)
}

#[test]
fn a_job_is_logged_with_its_commands_and_kept_for_the_next_run() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "first");
    let remote = repo.add_remote();
    let other = repo.clone_remote(&remote, "other");
    repo.push_from(&other, "b.txt", "b\n", "theirs");
    let tree = repo.add_worktree("feat", "feat tree");
    let file = repo.sibling("app data").join(FILE_NAME);
    let (mut rt, key) = with_file(&repo, &file);

    repo.write("a.txt", "mine\n");
    repo.write("c.txt", "mine\n");
    ok(&mut rt, &key, |rt| rt.stage(&key, None));
    ok(&mut rt, &key, |rt| {
        rt.commit(&key, "Say it\n\nWith a body".to_owned(), false)
    });
    let mut pushing = None;
    let error = outcome(&mut rt, &key, |rt| {
        pushing = rt.push(&key, None);
        pushing
    });
    assert_eq!(error.expect("rejected").kind, GitErrorKind::NonFastForward);

    let runs = actions(&mut rt, Filter::default());
    assert_eq!(told(&runs), ["push main", "commit Say it", "stage "]);
    let (push, commit) = (&runs[0], &runs[1]);
    let named = |run: &Run| run.object.as_ref().map(|o| (o.kind, o.count));
    assert_eq!(named(push), Some((ObjectKind::Branch, 1)));
    assert_eq!(named(commit), Some((ObjectKind::Commit, 1)));
    assert_eq!(rt.action_log().run_of_job(pushing.unwrap()), Some(push.id));

    // A write keeps what git said, a refused one git's reason too.
    let main = commit.main_command().expect("it ran git");
    assert!(main.command.starts_with("commit "), "{}", main.command);
    assert!(main.output.contains("Say it"), "{}", main.output);
    assert_eq!(commit.state, RunState::Succeeded);
    let main = push.main_command().expect("it ran git");
    assert!(main.command.starts_with("push "), "{}", main.command);
    assert!(main.output.contains("[rejected]"), "{}", main.output);
    let RunState::Failed { kind, message } = &push.state else {
        panic!("{:?}", push.state);
    };
    assert_eq!(*kind, GitErrorKind::NonFastForward);
    assert!(message.contains("failed to push"), "{message}");

    // The output is searched and failures stand alone; the background work
    // around them is there when asked for.
    let text = |text: &str| Filter {
        text: text.to_owned(),
        ..Filter::default()
    };
    assert_eq!(told(&actions(&mut rt, text("[REJECTED]"))), ["push main"]);
    let failed = Filter {
        failed: true,
        ..Filter::default()
    };
    assert_eq!(told(&actions(&mut rt, failed)), ["push main"]);
    rt.set_git_log_filter(Filter::default());
    assert!(rt.git_log().rows.iter().any(|r| r.kind == RowKind::Fold));

    // A linked worktree's actions are its repository's.
    let feat = rt.open(&tree);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&feat).is_some_and(|s| s.status().is_some())
    });
    std::fs::write(tree.join("d.txt"), "d\n").expect("write");
    ok(&mut rt, &feat, |rt| rt.stage(&feat, None));
    let here = Filter {
        repository: Some(normalize(repo.path())),
        ..Filter::default()
    };
    let runs = actions(&mut rt, here.clone());
    assert_eq!(runs.len(), 4);
    assert_eq!(runs[0].repo, feat);
    drop(rt);

    // Another run of the app reads them back, behind its own.
    let (mut rt, key) = with_file(&repo, &file);
    ok(&mut rt, &key, |rt| rt.stage(&key, None));
    rt.load_git_log().expect("not read yet");
    poll_until(&mut rt, |rt, events| {
        rt.action_log().is_loaded() && events.contains(&RuntimeEvent::CommandsLogged)
    });
    assert_eq!(rt.load_git_log(), None, "read once");
    let again = actions(&mut rt, here.clone());
    assert_eq!(
        told(&again),
        ["stage ", "stage ", "push main", "commit Say it", "stage "]
    );
    let same = |a: &Run, b: &Run| {
        (&a.state, &a.commands, a.started_ms) == (&b.state, &b.commands, b.started_ms)
    };
    assert!(same(&again[2], &runs[1]) && same(&again[3], &runs[2]));

    // Clear forgets both.
    rt.action_log().clear().expect("cleared");
    assert!(actions(&mut rt, here).is_empty());
    assert!(!file.exists());
}
