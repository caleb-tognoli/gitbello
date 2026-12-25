//! Polls of a repository on an SSH host that find nothing new (docs/SSH.md),
//! over the stand-in: they read nothing beyond the status, refs and
//! operation, and still see an edit that leaves the status as it was.

use crate::support;

use std::fs::File;
use std::path::Path;
use std::time::{Duration, Instant};

use gitbello_core::config::Config;
use gitbello_core::draft::EditKind;
use gitbello_core::git::GitRunner;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::runtime::{DiffSlot, DraftOp, PollIntervals, Runtime, WindowFocus};
use gitbello_core::search::{PathFilter, SearchQuery};
use gitbello_core::ssh::{self, Host};
use support::rt::{poll_until, succeed};
use support::{host_url as url, TestRepo};

/// The git commands run after `since`, by name.
fn commands(runner: &GitRunner, since: u64) -> Vec<String> {
    runner
        .log()
        .records_since(since)
        .iter()
        .filter_map(|r| r.command.split_whitespace().next().map(str::to_owned))
        .collect()
}

fn count(commands: &[String], name: &str) -> usize {
    commands.iter().filter(|c| *c == name).count()
}

/// Polls until two statuses in a row leave the open diff alone: how often it
/// was read before, and the commands of the quiet stretch.
fn until_quiet(rt: &mut Runtime, runner: &GitRunner) -> (usize, Vec<String>) {
    let mut diffs = (0, runner.log().latest_seq());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        rt.poll();
        let ran = commands(runner, diffs.1);
        if count(&ran, "diff") > 0 {
            diffs = (diffs.0 + 1, runner.log().latest_seq());
        } else if count(&ran, "status") >= 2 {
            return (diffs.0, ran);
        }
        assert!(Instant::now() < deadline, "never quiet: {ran:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_poll_that_finds_nothing_new_reads_nothing_more() {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    repo.commit("guide.md", "one\ntwo\n", "first");
    repo.write("guide.md", "one\nTWO\n");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let runner = repo.app_runner();
    let mut rt = Runtime::with_runner(config, None, runner.clone());
    rt.set_poll_intervals(PollIntervals {
        ssh_focused: Duration::from_millis(100),
        ssh_unfocused: Duration::from_secs(3600),
        background: Duration::from_secs(3600),
        ..PollIntervals::default()
    });
    let key = rt.open(&url("quiet.standin", repo.path()));
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    });
    rt.select_change(&key, Path::new("guide.md"), false);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .is_some_and(|d| d.diff().is_some())
            && rt.pending_jobs() == 0
    });

    // The edit is a moment old: polls read the diff again until its time
    // can tell a later edit, then they leave it alone.
    rt.set_foreground(Some(&key), WindowFocus::Focused);
    let (diffs, ran) = until_quiet(&mut rt, &runner);
    assert!(diffs > 0, "the first polls read the diff");
    // Its folders' paths are not asked for again by each of its jobs.
    assert!(count(&ran, "rev-parse") <= 1, "{ran:?}");

    // As long as before, with its modification time put back: the status
    // says the same, the diff shows it.
    let path = repo.path().join("guide.md");
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, "one\n2nd\n").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let shows = |rt: &Runtime, text: &str| {
        rt.repo(&key)
            .and_then(|s| s.diff())
            .and_then(|d| d.diff())
            .is_some_and(|d| {
                d.lines(0, d.line_count())
                    .any(|line| line.text == text.as_bytes())
            })
    };
    assert!(shows(&rt, "TWO") && !shows(&rt, "2nd"));
    poll_until(&mut rt, |rt, _| shows(rt, "2nd"));

    // The Files view still finds what no status tells of: a new ignored file.
    repo.write(".git/info/exclude", "*.log\n");
    rt.set_files_visible(&key, true);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.files_view())
            .is_some_and(|f| f.is_settled())
            && rt.pending_jobs() == 0
    });
    until_quiet(&mut rt, &runner);
    repo.write("build.log", "done\n");
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key)
            .and_then(|s| s.files_view())
            .is_some_and(|f| f.row_of("build.log").is_some())
    });
}

/// Two files typed in and saved, held for their undo history: a status after
/// one changed reads that one again, and after another file did, neither.
/// Unsaved edits on top of one stay, over a file that changed on disk (that
/// polls ask for its time: `only_files_edited_out_of_sight_join_a_poll`).
#[test]
fn a_status_reads_only_the_held_files_that_changed() {
    ssh::enable_stand_in();
    let repo = TestRepo::init();
    repo.commit(".gitignore", "*.log\n", "ignore");
    repo.commit("guide.md", "one\n", "first");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    rt.set_poll_intervals(PollIntervals {
        ssh_focused: Duration::from_secs(3600),
        ssh_unfocused: Duration::from_secs(3600),
        background: Duration::from_secs(3600),
        ..PollIntervals::default()
    });
    for name in ["a.log", "b.log"] {
        repo.write(name, "needle\n");
    }
    let root = url("heldfiles.standin", repo.path());
    let host = Host::parse("heldfiles.standin").expect("a host name");
    let key = rt.open(&root);
    poll_until(&mut rt, |rt, _| {
        rt.repo(&key).is_some_and(|s| s.status().is_some())
    });
    for name in ["a.log", "b.log"] {
        rt.search_repo(
            &key,
            SearchQuery {
                text: "needle".into(),
                ignored: true,
                paths: vec![PathFilter {
                    path: name.into(),
                    exclude: false,
                }],
                ..SearchQuery::default()
            },
        );
        poll_until(&mut rt, |rt, _| {
            let search = rt.repo(&key).and_then(|s| s.repo_search());
            let shown = search.and_then(|s| s.preview());
            shown.is_some_and(|p| p.path() == Path::new(name))
                && rt.repo(&key).is_some_and(|s| s.search_editable())
        });
        assert!(rt.begin_draft(&key, DiffSlot::Search));
        poll_until(&mut rt, |rt, _| {
            rt.repo(&key)
                .is_some_and(|s| s.draft_status_in(DiffSlot::Search).ready)
        });
        let typed = DraftOp::Replace {
            from: (0, 0),
            to: (0, 0),
            text: "!".into(),
            kind: EditKind::Type,
        };
        assert!(rt.edit_draft(&key, typed.clone()).is_some());
        let job = rt.save_draft(&key, false);
        succeed(&mut rt, &key, job);
        if name == "b.log" {
            assert!(rt.edit_draft(&key, typed).is_some());
        }
    }
    rt.close_search(&key);
    poll_until(&mut rt, |rt, _| rt.pending_jobs() == 0);
    let held = |rt: &Runtime, name: &str| {
        rt.repo(&key)
            .and_then(|s| s.draft_of(Path::new(name)))
            .map(|d| String::from_utf8_lossy(&d.file_bytes()).into_owned())
    };
    assert_eq!(held(&rt, "a.log").as_deref(), Some("!needle\n"));

    // What a status after `change` read of the held files.
    let read = |rt: &mut Runtime| -> Vec<&str> {
        ssh::take_stand_in_requests(&host);
        rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
        poll_until(rt, |rt, _| rt.pending_jobs() == 0);
        let requests = ssh::take_stand_in_requests(&host);
        let stamps = requests.iter().filter(|r| r.starts_with("gb_stampeach"));
        assert_eq!(stamps.count(), 1, "{requests:?}");
        ["a.log", "b.log"]
            .into_iter()
            .filter(|name| {
                let mut reads = requests.iter().filter(|r| r.starts_with("gb_readmany"));
                reads.any(|r| r.contains(name))
            })
            .collect()
    };
    // Just written, their times can't tell a later change yet.
    std::thread::sleep(Duration::from_millis(3100));
    read(&mut rt);
    repo.write("guide.md", "two\n");
    assert_eq!(read(&mut rt), Vec::<&str>::new());
    repo.write("a.log", "outside\n");
    assert_eq!(read(&mut rt), ["a.log"]);
    assert_eq!(held(&rt, "a.log"), None, "no view shows it: it went");
    let conflicts = |rt: &Runtime| -> Vec<bool> {
        let files = rt.repo(&key).expect("open").unsaved_files();
        files.iter().map(|f| f.changed_on_disk).collect()
    };
    assert_eq!(conflicts(&rt), [false], "b.log");
    repo.write("b.log", "outside\n");
    assert_eq!(read(&mut rt), ["b.log"]);
    assert_eq!(conflicts(&rt), [true], "b.log");
    assert_eq!(held(&rt, "b.log").as_deref(), Some("!!needle\n"));
}
