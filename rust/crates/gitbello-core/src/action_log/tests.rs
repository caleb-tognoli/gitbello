use std::collections::HashSet;
use std::time::Duration;

use super::*;
use crate::git::GitErrorKind;

const DAY: i64 = 86_400_000;

fn run(id: u64, at: i64, label: &str, action: bool) -> Run {
    Run {
        id,
        label: label.to_owned(),
        object: None,
        repo: PathBuf::from("/r/app"),
        repository: PathBuf::from("/r/app"),
        action,
        started_ms: at,
        duration_ms: 5,
        state: RunState::Succeeded,
        commands: vec![command("status", false, CommandOutcome::Succeeded, "")],
        current: Vec::new(),
        job: None,
    }
}

fn failing(mut run: Run, message: &str) -> Run {
    run.state = RunState::Failed {
        kind: GitErrorKind::Offline,
        message: message.to_owned(),
    };
    run
}

fn command(text: &str, writes: bool, outcome: CommandOutcome, output: &str) -> RunCommand {
    RunCommand {
        command: text.to_owned(),
        writes,
        duration_ms: 1,
        exit_code: Some(0),
        outcome,
        output: output.to_owned(),
    }
}

/// `runs` oldest first, as rows: kind initial, id, ×count.
fn rows(runs: &[Run], filter: &Filter) -> Vec<String> {
    let timeline = Timeline::build(runs.iter().rev(), filter);
    let rows = timeline.rows.iter().map(|row| {
        let kind = match row.kind {
            RowKind::Running => "running",
            RowKind::Day => return "day".to_owned(),
            RowKind::Run => "run",
            RowKind::Fold => "fold",
            RowKind::Background => "background",
        };
        match row.count {
            1 => format!("{kind} {}", row.id),
            n => format!("{kind} {} x{n}", row.id),
        }
    });
    rows.collect()
}

#[test]
fn background_work_folds_between_the_actions_of_a_day() {
    let mut runs = vec![
        run(1, 10, "status", false),
        run(2, 20, "commit", true),
        run(3, 30, "status", false),
        run(4, 40, "status", false),
        run(5, DAY + 10, "status", false),
        run(6, DAY + 20, "push", true),
    ];
    let mut pushing = run(7, DAY + 30, "push", true);
    pushing.state = RunState::Running;
    runs.push(pushing);
    let mut filter = Filter::default();
    assert_eq!(
        rows(&runs, &filter),
        [
            "running 7",
            "day",
            "run 6",
            "fold 5",
            "day",
            "fold 3 x2",
            "run 2",
            "fold 1"
        ]
    );
    filter.open.insert(3);
    assert_eq!(
        rows(&runs, &filter)[4..8],
        ["day", "fold 3 x2", "background 4", "background 3"]
    );
    filter.hide_background = true;
    assert_eq!(
        rows(&runs, &filter),
        ["running 7", "day", "run 6", "day", "run 2"]
    );
    // Local midnight splits the days, not UTC's.
    let around = [
        run(1, DAY - 10, "commit", true),
        run(2, DAY + 10, "push", true),
    ];
    assert_eq!(rows(&around, &filter), ["day", "run 2", "day", "run 1"]);
    filter.utc_offset_minutes = -1;
    assert_eq!(rows(&around, &filter), ["day", "run 2", "run 1"]);
}

#[test]
fn a_failure_that_repeats_is_one_row_until_something_else_happens() {
    let offline = |id, at| failing(run(id, at, "auto-fetch", false), "no network");
    let runs = [
        offline(1, 1),
        run(2, 2, "status", false),
        offline(3, 3),
        run(4, 4, "commit", true),
        offline(5, 5),
        offline(6, 6),
        run(7, 7, "auto-fetch", false),
        offline(8, 8),
        failing(run(9, 9, "auto-fetch", false), "refused"),
        failing(run(10, 10, "push", true), "no network"),
        failing(run(11, 11, "push", true), "no network"),
    ];
    let mut filter = Filter {
        hide_background: true,
        ..Filter::default()
    };
    let all = [
        "day", "run 11", "run 10", "run 9", "run 8", "run 6 x2", "run 4", "run 3 x2",
    ];
    assert_eq!(rows(&runs, &filter), all);
    let failed: Vec<&str> = all.into_iter().filter(|r| *r != "run 4").collect();
    filter.failed = true;
    assert_eq!(rows(&runs, &filter), failed);
    let timeline = Timeline::build(runs.iter().rev(), &filter);
    assert_eq!(timeline.failed, 6);
    assert_eq!(
        (timeline.rows[5].first_ms, timeline.rows[5].last_ms),
        (5, 6)
    );
    assert_eq!((timeline.row_of(8), timeline.row_of(5)), (Some(4), Some(5)));
}

#[test]
fn the_filter_looks_in_objects_repositories_commands_and_output() {
    let mut push = failing(run(1, 1, "push", true), "failed to push some refs");
    push.object = Some(Object::one(ObjectKind::Branch, "Feat-Search"));
    push.commands = vec![command(
        "push origin feat-search",
        true,
        CommandOutcome::Failed(GitErrorKind::NonFastForward),
        "! [rejected] (fetch first)",
    )];
    let mut other = run(2, DAY, "commit", true);
    other.repository = PathBuf::from("/r/website");
    let runs = [push, other];
    let shown = |filter: Filter| rows(&runs, &filter);
    let text = |text: &str| Filter {
        text: text.to_owned(),
        ..Filter::default()
    };
    for found in ["feat-search", "rejected", "git push", "some refs"] {
        assert_eq!(shown(text(found)), ["day", "run 1"], "{found}");
    }
    assert_eq!(shown(text("website")), ["day", "run 2"]);
    assert!(shown(text("rebase")).is_empty());
    // The UI's word for a job, which core doesn't know.
    let worded = Filter {
        labels: HashSet::from(["commit".to_owned()]),
        ..text("registra")
    };
    assert_eq!(shown(worded), ["day", "run 2"]);
    let one = Filter {
        repository: Some(PathBuf::from("/r/app")),
        ..Filter::default()
    };
    assert_eq!(shown(one), ["day", "run 1"]);
    let failed = Filter {
        failed: true,
        ..Filter::default()
    };
    assert_eq!(shown(failed), ["day", "run 1"]);
}

#[test]
fn details_single_out_what_changes_something_and_what_failed() {
    let bad = CommandOutcome::Failed(GitErrorKind::Other);
    let mut run = run(1, 1, "push", true);
    run.commands = vec![
        command("rev-parse --verify x", false, bad, "not there"),
        command("push origin main", true, CommandOutcome::Succeeded, "done"),
        command("status", false, bad, "broken"),
        command("for-each-ref", false, CommandOutcome::Succeeded, ""),
    ];
    let standing = |run: &Run| (0..4).filter(|i| run.stands_out(*i)).collect::<Vec<_>>();
    // A check that finds nothing exits with 1 in a run that went well.
    assert_eq!(standing(&run), [1]);
    let run = failing(run, "broken");
    assert_eq!(standing(&run), [1, 2]);
    assert_eq!(
        run.main_command().map(|c| c.command.as_str()),
        Some("push origin main")
    );
    assert_eq!(run.output_text(), "not there\ndone\nbroken");
    assert!(run.transcript().starts_with(
        "$ git rev-parse --verify x\nnot there\n(exit 0)\n$ git push origin main\ndone\n"
    ));
}

#[test]
fn output_is_kept_as_a_terminal_leaves_it() {
    assert_eq!(
        clean_output("Counting: 10%\rCounting: 100%, done.\r\nTo host\n\n"),
        "Counting: 100%, done.\nTo host"
    );
    let long = clean_output(&"é line\n".repeat(10_000));
    assert!(
        long.len() < 17 * 1024 && long.contains(" lines …\n"),
        "{}",
        long.len()
    );
}

#[test]
fn secrets_are_masked_and_the_rest_is_left_alone() {
    for (text, masked) in [
        (
            "push https://me:hunter2@host.com/r.git",
            "push https://***@host.com/r.git",
        ),
        (
            "fetch https://TOKEN@github.com/a/b",
            "fetch https://***@github.com/a/b",
        ),
        ("ssh://git:pw@host/r", "ssh://git:***@host/r"),
        (
            "-c http.extraHeader=Authorization: Bearer abc.def",
            "-c http.extraHeader=Authorization: Bearer ***",
        ),
        (
            "https://h/r?private_token=abc&x=1",
            "https://h/r?private_token=***&x=1",
        ),
        ("token ghp_0123456789abcdefABCDEF", "token ***"),
    ] {
        assert_eq!(mask_secrets(text), masked);
    }
    for plain in [
        "clone git@github.com:a/b.git",
        "fetch ssh://git@host.com:22/r.git",
        "log --format=%an@%ae https://github.com/a/b",
    ] {
        assert_eq!(mask_secrets(plain), plain);
    }
}

fn finished(run: u64, text: &str, access: Access, output: &str) -> CommandFinished {
    CommandFinished {
        repo: PathBuf::from("/r/app"),
        command: text.to_owned(),
        access,
        started: SystemTime::now(),
        duration: Duration::from_millis(3),
        exit_code: Some(1),
        outcome: CommandOutcome::Failed(GitErrorKind::Other),
        output: output.to_owned(),
        run: Some(run),
    }
}

fn begin(log: &ActionLog, label: &str, action: bool) -> u64 {
    let id = log.begin(NewRun {
        job: 7,
        label,
        repo: Path::new("/r/app"),
        action,
    });
    log.set_object(id, Object::one(ObjectKind::Branch, "a\tb"));
    id
}

#[test]
fn actions_and_failures_survive_a_restart_without_their_secrets() {
    let dir = std::env::temp_dir().join(format!("gitbello-action-log-{}", std::process::id()));
    let path = dir.join(FILE_NAME);
    let _ = std::fs::remove_dir_all(&dir);
    let log = ActionLog::default();
    log.set_file(path.clone());
    let push = begin(&log, "push", true);
    assert_eq!(log.run_of_job(7), Some(push));
    let secret = "push https://me:hunter2@host/r";
    log.start_command(push, secret);
    let current = log.run(push).expect("running").current;
    assert!(current.len() == 1 && !current[0].contains("hunter2"));
    log.add_command(push, &finished(push, secret, Access::Write, "no\n\tway"));
    assert!(log.run(push).expect("running").current.is_empty());
    let err = GitError::new(
        "push",
        GitErrorKind::Offline,
        "hint: x\nfatal: no network\n",
    );
    log.finish(push, Some(Err(&err)));
    let status = begin(&log, "status", false);
    log.add_command(status, &finished(status, "status", Access::Read, ""));
    log.finish(status, Some(Ok(())));
    // Work that never ran git leaves nothing behind.
    let idle = begin(&log, "read avatar", false);
    log.finish(idle, Some(Ok(())));
    assert_eq!(log.run(idle), None);
    let stopped = begin(&log, "fetch", true);
    log.finish(stopped, None);

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains("hunter2") && !text.contains("status"),
        "{text}"
    );
    // Its own entries are in memory already.
    log.load();
    assert_eq!(log.timeline(&Filter::default()).rows.len(), 4);

    // Another session's: the same entries, a cut one, an old one and noise.
    let session = text.split('\t').nth(1).unwrap().to_owned();
    let mut theirs = text.replace(&session, "other");
    theirs.push_str("A\tother\t5\t1\t1\tpush\t/r/app\t/r/app\n.\n???\nA\tother\tcut");
    std::fs::write(&path, theirs).unwrap();
    let log = ActionLog::default();
    log.set_file(path.clone());
    log.set_repository(Path::new("/r/app"), Path::new("/r/main"));
    assert!(!log.is_loaded());
    log.load();
    assert!(log.is_loaded());
    let rows = log.timeline(&Filter::default()).rows;
    assert_eq!(rows.len(), 3, "{rows:?}");
    let push = log.run(rows[2].id).unwrap();
    assert_eq!(push.object, Some(Object::one(ObjectKind::Branch, "a\tb")));
    assert_eq!(push.repository, Path::new("/r/main"));
    assert_eq!(push.commands[0].command, "push https://***@host/r");
    assert_eq!(push.commands[0].output, "no\n\tway");
    assert_eq!(
        push.state,
        RunState::Failed {
            kind: GitErrorKind::Offline,
            message: "no network".to_owned()
        }
    );
    assert_eq!(log.run(rows[1].id).unwrap().state, RunState::Cancelled);
    // What was too old is gone from the file as well.
    assert!(!std::fs::read_to_string(&path)
        .unwrap()
        .contains("\t5\t1\t1\t"));

    log.clear().unwrap();
    assert!(log.timeline(&Filter::default()).rows.is_empty() && !path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn background_runs_are_kept_up_to_a_limit() {
    let log = ActionLog::default();
    let action = begin(&log, "commit", true);
    log.finish(action, Some(Ok(())));
    for _ in 0..MAX_BACKGROUND + 10 {
        let id = begin(&log, "status", false);
        log.add_command(id, &finished(id, "status", Access::Read, ""));
        log.finish(id, Some(Ok(())));
    }
    let rows = log.timeline(&Filter::default()).rows;
    assert_eq!(rows[1].count, MAX_BACKGROUND);
    assert_eq!(rows[2].id, action);
}
