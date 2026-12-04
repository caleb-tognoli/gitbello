//! Activity (docs/ACTIVITY.md): a week of your work and what is left
//! behind, read from real temporary repositories.

use crate::support;

use gitbello_core::activity::{
    read_activity, week_start, EventKind, LeftKind, RepoActivity, DAY, WEEK,
};
use gitbello_core::backend::CliBackend;
use gitbello_core::git::CancelToken;
use support::TestRepo;

/// The fixture clock starts at 1_700_000_000 (Tuesday 2023-11-14, UTC).
const NOW: i64 = 1_700_000_000;

fn read(repo: &TestRepo, start: i64) -> RepoActivity {
    let backend = CliBackend::new(repo.app_runner());
    read_activity(&backend, repo.path(), start, NOW + DAY, &CancelToken::new())
}

fn this_week() -> i64 {
    week_start(NOW, 0)
}

/// `(kind, branch, text)` of each event, oldest first.
fn events(activity: &RepoActivity) -> Vec<(EventKind, String, String)> {
    activity
        .events
        .iter()
        .rev()
        .map(|e| (e.kind, e.branch.clone().unwrap_or_default(), e.text.clone()))
        .collect()
}

/// A commit by someone else, or written at another time (`date`: author
/// and committer dates), or rewritten now (`authored`: the author date only,
/// as a rebase keeps it), through the fixture.
fn commit_as(repo: &TestRepo, email: &str, date: Option<i64>, message: &str) {
    commit_dated(repo, email, date, date, message);
}

fn commit_dated(
    repo: &TestRepo,
    email: &str,
    authored: Option<i64>,
    committed: Option<i64>,
    message: &str,
) {
    let mut command = repo.command().env("GIT_AUTHOR_EMAIL", email);
    if let Some(date) = authored {
        command = command.env("GIT_AUTHOR_DATE", format!("{date} +0000"));
    }
    if let Some(date) = committed {
        command = command.env("GIT_COMMITTER_DATE", format!("{date} +0000"));
    }
    command
        .args(["commit", "--quiet", "--allow-empty", "-m", message])
        .run()
        .expect("commit");
}

#[test]
fn lists_your_commits_and_branches_of_the_week_only() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "Start");
    commit_as(&repo, "bob@example.com", None, "Bob's change");
    commit_as(&repo, "ADA@example.com", None, "Case does not matter");
    repo.git(&["checkout", "--quiet", "-b", "feature/ä"]);
    repo.commit("b.txt", "b\n", "Add b");
    repo.checkout("main");
    repo.merge("feature/ä", "Merge feature/ä");
    // Merged, "Add b" stays on the branch it was committed on, whatever
    // ref the log walk reaches it from first.
    repo.git(&["branch", "aaa-later", "main"]);

    let week = read(&repo, this_week());
    assert!(week.error.is_none(), "{:?}", week.error);
    assert_eq!(week.email.as_deref(), Some("ada@example.com"));
    assert_eq!(
        events(&week),
        [
            (EventKind::Commit, "main".into(), "Start".into()),
            (
                EventKind::Commit,
                "main".into(),
                "Case does not matter".into()
            ),
            (EventKind::BranchCreated, "feature/ä".into(), String::new()),
            (EventKind::Commit, "feature/ä".into(), "Add b".into()),
            (EventKind::Merge, "main".into(), "Merge feature/ä".into()),
            (EventKind::BranchCreated, "aaa-later".into(), "main".into()),
        ]
    );
    // Tuesday, from the week's Monday.
    assert!(week.events.iter().all(|e| e.day == 1));
    assert!(
        week.events.windows(2).all(|w| w[0].time >= w[1].time),
        "newest first"
    );

    assert!(
        read(&repo, this_week() + WEEK).events.is_empty(),
        "next week is empty"
    );
    assert!(
        read(&repo, this_week() - WEEK).events.is_empty(),
        "last week is empty"
    );
}

#[test]
fn an_old_commit_rebased_this_week_counts_by_its_author_date() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "Start");
    commit_dated(
        &repo,
        "ada@example.com",
        Some(NOW - 3 * WEEK),
        None,
        "Long ago",
    );
    let week = read(&repo, this_week());
    assert_eq!(
        events(&week)
            .iter()
            .map(|e| e.2.as_str())
            .collect::<Vec<_>>(),
        ["Start"]
    );
    let then = read(&repo, week_start(NOW - 3 * WEEK, 0));
    assert_eq!(
        events(&then)
            .iter()
            .map(|e| e.2.as_str())
            .collect::<Vec<_>>(),
        ["Long ago"]
    );
}

#[test]
fn rebases_and_fast_forwards_come_from_the_branch_reflogs() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "Start");
    repo.git(&["checkout", "--quiet", "-b", "feat"]);
    repo.commit("b.txt", "b\n", "Feature");
    repo.checkout("main");
    let onto = repo.commit("c.txt", "c\n", "Main moves");
    repo.git(&["rebase", "--quiet", "main", "feat"]);
    repo.checkout("main");
    repo.git(&["merge", "--quiet", "--ff-only", "feat"]);

    let week = read(&repo, this_week());
    let moves: Vec<(EventKind, String, String)> = events(&week)
        .into_iter()
        .filter(|e| !matches!(e.0, EventKind::Commit))
        .collect();
    assert_eq!(
        moves,
        [
            (EventKind::BranchCreated, "feat".into(), String::new()),
            (EventKind::Rebase, "feat".into(), onto),
            (EventKind::FastForward, "main".into(), "feat".into()),
        ]
    );
}

#[test]
fn finds_the_work_left_behind() {
    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "Start");
    repo.add_remote();
    repo.commit("a.txt", "a2\n", "Not pushed yet");
    // A branch never pushed, and one too old to matter.
    repo.git(&["checkout", "--quiet", "-b", "solo"]);
    repo.commit("s.txt", "s\n", "Solo work");
    repo.checkout("main");
    repo.git(&["checkout", "--quiet", "-b", "stale"]);
    commit_as(&repo, "ada@example.com", Some(NOW - 60 * DAY), "Forgotten");
    repo.checkout("main");
    // Uncommitted work in a worktree, and a shelf.
    let wt = repo.add_worktree("wt-branch", "wörk tree 2");
    std::fs::write(wt.join("a.txt"), "edited\n").expect("edit");
    std::fs::write(wt.join("new.txt"), "new\n").expect("new");
    repo.stash("a.txt", "shelved\n", "gitbello-shelf: main: Try this later");

    let week = read(&repo, this_week());
    assert!(week.error.is_none(), "{:?}", week.error);
    let left: Vec<(LeftKind, String, u32)> = week
        .left
        .iter()
        .map(|l| (l.kind, l.branch.clone().unwrap_or_default(), l.count))
        .collect();
    assert!(
        left.contains(&(LeftKind::Uncommitted, "wt-branch".into(), 2)),
        "{left:?}"
    );
    assert!(
        left.contains(&(LeftKind::Unpushed, "main".into(), 1)),
        "{left:?}"
    );
    assert!(
        left.iter()
            .any(|l| l.0 == LeftKind::NeverPushed && l.1 == "solo" && l.2 == 1),
        "solo's own commit counts, not main's unpushed one: {left:?}"
    );
    assert!(
        left.iter()
            .any(|l| l.0 == LeftKind::NeverPushed && l.1 == "stale"),
        "an old branch never pushed is left behind too: {left:?}"
    );
    assert!(
        left.iter()
            .all(|l| l.1 != "wt-branch" || l.0 == LeftKind::Uncommitted),
        "a branch with only main's unpushed commit is not never pushed: {left:?}"
    );
    assert_eq!(
        left.iter().filter(|l| l.0 == LeftKind::Uncommitted).count(),
        1,
        "the main worktree is clean"
    );
    let uncommitted = &week.left[0];
    assert_eq!(
        uncommitted.kind,
        LeftKind::Uncommitted,
        "uncommitted work comes first"
    );
    // git names the worktree by its real path (macOS's /private/var, the
    // long form of a Windows 8.3 temp folder).
    assert_eq!(
        uncommitted
            .worktree
            .as_ref()
            .map(|p| p.canonicalize().unwrap()),
        Some(wt.canonicalize().unwrap())
    );
    assert!(uncommitted.since.is_some(), "dated by its newest file");
    let shelf = week.left.last().expect("a shelf");
    assert_eq!(
        (shelf.kind, shelf.name.as_str()),
        (LeftKind::Shelf, "Try this later")
    );
    assert!(
        week.events
            .iter()
            .any(|e| e.kind == EventKind::Shelf && e.text == "Try this later"),
        "a shelf made this week is on the timeline"
    );

    // A past week lists only the loose ends last touched in it.
    let then = read(&repo, week_start(NOW - 60 * DAY, 0));
    let left: Vec<(LeftKind, String)> = then
        .left
        .iter()
        .map(|l| (l.kind, l.branch.clone().unwrap_or_default()))
        .collect();
    assert_eq!(left, [(LeftKind::NeverPushed, "stale".to_owned())]);
}

#[test]
fn a_past_week_keeps_the_loose_ends_dated_in_it() {
    use gitbello_core::activity::{left_for_week, LeftBehind};
    let item = |name: &str, since: Option<i64>| LeftBehind {
        kind: LeftKind::Shelf,
        branch: None,
        worktree: None,
        count: 0,
        since,
        oid: None,
        name: name.into(),
    };
    let start = this_week() - 2 * WEEK;
    let all = [
        item("before", Some(start - 1)),
        item("first second", Some(start)),
        item("last second", Some(start + WEEK - 1)),
        item("after", Some(start + WEEK)),
        item("undated", None),
    ];
    let names = |left: Vec<LeftBehind>| left.into_iter().map(|l| l.name).collect::<Vec<_>>();
    assert_eq!(
        names(left_for_week(&all, start, NOW)),
        ["first second", "last second"]
    );
    assert_eq!(
        names(left_for_week(&all, this_week(), NOW)).len(),
        all.len(),
        "the current week shows everything still open"
    );
}

#[test]
fn a_missing_folder_or_an_empty_repository_reads_without_errors() {
    let repo = TestRepo::init();
    let empty = read(&repo, this_week());
    assert!(empty.error.is_none() && !empty.missing, "{:?}", empty.error);
    assert!(empty.events.is_empty() && empty.left.is_empty());

    let backend = CliBackend::new(repo.app_runner());
    let gone = read_activity(
        &backend,
        &repo.sibling("gone"),
        this_week(),
        NOW,
        &CancelToken::new(),
    );
    assert!(gone.missing && gone.error.is_none());
}

#[test]
fn the_runtime_reads_every_library_repository_for_the_week_asked() {
    use gitbello_core::config::Config;
    use gitbello_core::library::FILE_NAME;
    use gitbello_core::runtime::{normalize, Runtime, RuntimeEvent};
    use support::rt::poll_until;

    let repo = TestRepo::init();
    repo.commit("a.txt", "a\n", "Mine");
    let missing = repo.sibling("missing");
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, repo.app_runner());
    assert!(rt
        .load_library(Some(repo.sibling("dätä").join(FILE_NAME)))
        .is_none());
    rt.library_add(repo.path());
    rt.library_add(&missing);

    let repos = rt.load_activity(this_week() - WEEK, NOW, true);
    assert_eq!(repos.len(), 2);
    assert!(rt.activity_busy());
    // Another week asked for before the first arrives replaces it.
    let repos = rt.load_activity(this_week(), NOW, false);
    let mut left_early = false;
    let events = poll_until(&mut rt, |rt, _| {
        // Every repository's events arrive before any left-behind work.
        let reads: Vec<_> = repos
            .iter()
            .map(|p| rt.activity(p).unwrap_or_default())
            .collect();
        left_early |= reads.iter().any(|r| r.left_read) && reads.iter().any(|r| !r.events_read);
        !rt.activity_busy()
    });
    assert!(
        !left_early,
        "a left-behind read arrived before every week's events"
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, RuntimeEvent::ActivityLoaded { .. })));
    let mine = rt.activity(&normalize(repo.path())).expect("read");
    assert_eq!(mine.week_start, this_week());
    assert!(mine.events_read && mine.left_read);
    assert_eq!(mine.events.len(), 1, "{:?}", mine.events);
    assert!(rt.activity(&normalize(&missing)).is_some_and(|a| a.missing));

    // Paging keeps the work left behind and reads only the week's events.
    rt.load_activity(this_week() - WEEK, NOW, false);
    let kept = rt.activity(&normalize(repo.path())).expect("kept");
    assert!(kept.left_read && !kept.events_read, "{kept:?}");
    poll_until(&mut rt, |rt, _| !rt.activity_busy());
    let last = rt.activity(&normalize(repo.path())).expect("read");
    assert!(last.events_read && last.events.is_empty(), "{last:?}");
}
