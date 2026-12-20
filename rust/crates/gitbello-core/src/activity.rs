//! Activity (docs/ACTIVITY.md): what you did in a repository during one
//! week (your commits on every branch, branches created, rebases,
//! fast-forward merges, shelves made) and the work left behind in it
//! (uncommitted worktrees, branches ahead of their upstream or never
//! pushed, shelves). Read in two parts, so the week shows before the slow
//! part: [`read_events`] (a week's events, tens of milliseconds) and
//! [`read_left`] (the work left behind as of now: a status of every
//! worktree), kept to a week by [`left_for_week`]; [`read_activity`] does
//! both. Never fetched or watched.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::backend::{ActivityLog, GitBackend, ReflogEntry};
use crate::git::{CancelToken, GitError};
use crate::library::{folder_missing, reach, Reach};
use crate::repo::{shelves, FileState, RefKind};
use crate::ssh::ConnectError;

pub const DAY: i64 = 86_400;
pub const WEEK: i64 = 7 * DAY;
/// Changed files whose modification times give an uncommitted worktree's age.
const MTIME_FILES: usize = 200;

/// Monday 00:00 of the week holding `time`, in a local time `offset` seconds
/// east of UTC (as Unix seconds). A daylight-saving change inside the week
/// shifts its days by that hour.
pub fn week_start(time: i64, offset: i64) -> i64 {
    let days = (time + offset).div_euclid(DAY);
    // 1970-01-01 was a Thursday.
    let weekday = (days + 3).rem_euclid(7);
    (days - weekday) * DAY - offset
}

/// Midnight of a civil date, local as in [`week_start`]; `None` for a date
/// that does not exist.
pub fn date_start(year: i64, month: u32, day: u32, offset: i64) -> Option<i64> {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month[month as usize - 1] {
        return None;
    }
    // Days from civil (H. Hinnant), with March as the first month.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * DAY - offset)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Commit,
    /// A merge commit of yours.
    Merge,
    BranchCreated,
    /// A rebase of the branch finished.
    Rebase,
    /// The branch was fast-forwarded to another (`merge x: Fast-forward`).
    FastForward,
    Shelf,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Merge => "merge",
            Self::BranchCreated => "branch_created",
            Self::Rebase => "rebase",
            Self::FastForward => "fast_forward",
            Self::Shelf => "shelf",
        }
    }
}

/// Something you did, at `time`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEvent {
    /// Unix seconds: the author date of a commit.
    pub time: i64,
    /// 0 (Monday) to 6 (Sunday) of the week read.
    pub day: u8,
    pub kind: EventKind,
    /// Short name (`feature/x`; `origin/x` for a commit only a remote branch
    /// has); `None` when unknown.
    pub branch: Option<String>,
    /// The commit; a shelf's stash commit.
    pub oid: String,
    /// A commit's subject, a shelf's name, the branch a branch was created
    /// from or fast-forwarded to, the commit a rebase went onto.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftKind {
    /// A worktree with uncommitted changes.
    Uncommitted,
    /// A branch ahead of its upstream (as of the last fetch).
    Unpushed,
    /// A branch without an upstream with commits that no remote branch and
    /// no branch with an upstream has.
    NeverPushed,
    Shelf,
}

impl LeftKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Uncommitted => "uncommitted",
            Self::Unpushed => "unpushed",
            Self::NeverPushed => "never_pushed",
            Self::Shelf => "shelf",
        }
    }
}

/// Work left behind, as of the read ([`left_for_week`] keeps a week's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftBehind {
    pub kind: LeftKind,
    pub branch: Option<String>,
    /// The worktree with the changes (uncommitted work only).
    pub worktree: Option<PathBuf>,
    /// Changed files, or commits not pushed; 0 for a shelf.
    pub count: u32,
    /// When it was last touched (Unix seconds): the newest changed file,
    /// the branch's last commit, the shelf.
    pub since: Option<i64>,
    /// The branch tip or the shelf's stash commit.
    pub oid: Option<String>,
    /// A shelf's name.
    pub name: String,
}

/// What [`read_activity`] found in one repository, or what has arrived
/// of its two reads (see `events_read` and `left_read`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoActivity {
    /// The week read (see [`week_start`]).
    pub week_start: i64,
    /// The folder is gone.
    pub missing: bool,
    /// The first read that failed; what the others found is still here.
    pub error: Option<GitError>,
    /// An SSH repository's host could not be reached or refused gitbello.
    pub connect_error: Option<ConnectError>,
    /// Who your commits are by here; `None` without a git identity.
    pub email: Option<String>,
    /// Newest first.
    pub events: Vec<ActivityEvent>,
    /// Uncommitted work first, then unpushed and never-pushed branches,
    /// then shelves; each newest first. Only the week's (see
    /// [`left_for_week`]).
    pub left: Vec<LeftBehind>,
    /// The week's events have been read.
    pub events_read: bool,
    /// The work left behind has been read.
    pub left_read: bool,
}

/// A week's events in one repository ([`read_events`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoEvents {
    /// The week read (see [`week_start`]).
    pub week_start: i64,
    pub missing: bool,
    pub error: Option<GitError>,
    pub connect_error: Option<ConnectError>,
    pub email: Option<String>,
    /// Newest first.
    pub events: Vec<ActivityEvent>,
}

/// The work left behind in one repository as of the read ([`read_left`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoLeft {
    pub missing: bool,
    pub error: Option<GitError>,
    pub connect_error: Option<ConnectError>,
    /// As [`RepoActivity::left`], whatever the week.
    pub left: Vec<LeftBehind>,
}

/// Reads the week from `start` (see [`week_start`]) of repository `repo`
/// and the work left behind in it, kept to the week by [`left_for_week`]
/// (`now` tells whether `start` is the current week).
pub fn read_activity(
    backend: &dyn GitBackend,
    repo: &Path,
    start: i64,
    now: i64,
    cancel: &CancelToken,
) -> RepoActivity {
    let events = read_events(backend, repo, start, cancel);
    let left = read_left(backend, repo, cancel);
    combine(Some(&events), Some(&left), start, now)
}

/// What has arrived of a repository's two reads as one [`RepoActivity`]
/// of the week from `start`; the left-behind work is [`left_for_week`]'s.
pub fn combine(
    events: Option<&RepoEvents>,
    left: Option<&RepoLeft>,
    start: i64,
    now: i64,
) -> RepoActivity {
    let mut out = RepoActivity {
        week_start: start,
        ..RepoActivity::default()
    };
    if let Some(read) = events {
        out.events_read = true;
        out.missing = read.missing;
        out.error.clone_from(&read.error);
        out.connect_error.clone_from(&read.connect_error);
        out.email.clone_from(&read.email);
        out.events.clone_from(&read.events);
    }
    if let Some(read) = left {
        out.left_read = true;
        out.missing |= read.missing;
        if out.error.is_none() {
            out.error.clone_from(&read.error);
        }
        if out.connect_error.is_none() {
            out.connect_error.clone_from(&read.connect_error);
        }
        out.left = left_for_week(&read.left, start, now);
    }
    out
}

/// The work left behind that the week from `start` shows: in the current
/// week (the one holding `now`, or a later one) all of it; in a past week
/// only what was last touched in it (an item with no date only in the
/// current week).
pub fn left_for_week(left: &[LeftBehind], start: i64, now: i64) -> Vec<LeftBehind> {
    if now < start + WEEK {
        return left.to_vec();
    }
    left.iter()
        .filter(|l| l.since.is_some_and(|t| (start..start + WEEK).contains(&t)))
        .cloned()
        .collect()
}

/// Reads your events of the week from `start` in `repo`: commits and the
/// branch moves of the reflogs, and the shelves made.
pub fn read_events(
    backend: &dyn GitBackend,
    repo: &Path,
    start: i64,
    cancel: &CancelToken,
) -> RepoEvents {
    let mut out = RepoEvents {
        week_start: start,
        ..RepoEvents::default()
    };
    match reach(repo) {
        Reach::Ready => {}
        Reach::Missing => {
            out.missing = true;
            return out;
        }
        Reach::Unreachable(error) => {
            out.connect_error = Some(error);
            return out;
        }
    }
    let end = start + WEEK;
    match backend.activity_log(repo, start, cancel) {
        Ok(log) => {
            out.email = log.email.clone();
            out.events = week_events(&log, start, end);
        }
        Err(error) => keep_first(&mut out.error, error),
    }
    match backend.stashes(repo, cancel) {
        Ok(entries) => {
            for shelf in shelves(&entries) {
                if (start..end).contains(&shelf.time) {
                    out.events.push(event(
                        start,
                        shelf.time,
                        EventKind::Shelf,
                        shelf.branch,
                        shelf.oid,
                        shelf.name,
                    ));
                }
            }
        }
        Err(error) => keep_first(&mut out.error, error),
    }
    out.events
        .sort_by(|a, b| b.time.cmp(&a.time).then(a.oid.cmp(&b.oid)));
    out
}

/// Reads the work left behind in `repo` now: every worktree with
/// uncommitted changes, every branch ahead of its upstream or with commits
/// never pushed, every shelf.
pub fn read_left(backend: &dyn GitBackend, repo: &Path, cancel: &CancelToken) -> RepoLeft {
    let mut out = RepoLeft::default();
    match reach(repo) {
        Reach::Ready => {}
        Reach::Missing => {
            out.missing = true;
            return out;
        }
        Reach::Unreachable(error) => {
            out.connect_error = Some(error);
            return out;
        }
    }
    match backend.stashes(repo, cancel) {
        Ok(entries) => {
            for shelf in shelves(&entries) {
                out.left.push(LeftBehind {
                    kind: LeftKind::Shelf,
                    branch: shelf.branch,
                    worktree: None,
                    count: 0,
                    since: Some(shelf.time),
                    oid: Some(shelf.oid),
                    name: shelf.name,
                });
            }
        }
        Err(error) => keep_first(&mut out.error, error),
    }
    match backend.worktrees(repo, cancel) {
        Ok(worktrees) => {
            for wt in worktrees {
                if wt.bare || wt.prunable.is_some() || folder_missing(&wt.path) {
                    continue;
                }
                match backend.status(&wt.path, cancel) {
                    Ok(status) => {
                        let changed: Vec<&Path> = status
                            .changes
                            .iter()
                            .filter(|c| !matches!(c.state, FileState::Ignored))
                            .map(|c| c.path.as_path())
                            .collect();
                        if changed.is_empty() {
                            continue;
                        }
                        out.left.push(LeftBehind {
                            kind: LeftKind::Uncommitted,
                            branch: wt.branch_name().map(str::to_owned),
                            since: newest_mtime(&wt.path, &changed),
                            worktree: Some(wt.path),
                            count: u32::try_from(changed.len()).unwrap_or(u32::MAX),
                            oid: wt.head,
                            name: String::new(),
                        });
                    }
                    Err(error) => keep_first(&mut out.error, error),
                }
            }
        }
        Err(error) => keep_first(&mut out.error, error),
    }
    match backend.refs(repo, cancel) {
        Ok(refs) => {
            let tracked: Vec<String> = refs
                .iter()
                .filter(|r| r.kind == RefKind::Branch && r.upstream.is_some() && !r.tracking.gone)
                .map(|r| r.name.clone())
                .collect();
            let branches: Vec<_> = refs.iter().filter(|r| r.kind == RefKind::Branch).collect();
            let has_upstream = |r: &crate::repo::Ref| r.upstream.is_some() && !r.tracking.gone;
            // Never-pushed counts of every branch without an upstream, in one call.
            let solo: Vec<String> = branches
                .iter()
                .filter(|r| !has_upstream(r))
                .map(|r| r.commit().to_owned())
                .collect();
            let mut solo_counts = match backend.never_pushed(repo, &solo, &tracked, cancel) {
                Ok(counts) => counts.into_iter(),
                Err(error) => {
                    keep_first(&mut out.error, error);
                    Vec::new().into_iter()
                }
            };
            for r in branches {
                let (kind, count) = if has_upstream(r) {
                    (LeftKind::Unpushed, r.tracking.ahead)
                } else {
                    (LeftKind::NeverPushed, solo_counts.next().unwrap_or(0))
                };
                if count > 0 {
                    out.left.push(LeftBehind {
                        kind,
                        branch: Some(r.short_name.clone()),
                        worktree: None,
                        count,
                        since: r.committed_at,
                        oid: Some(r.commit().to_owned()),
                        name: String::new(),
                    });
                }
            }
        }
        Err(error) => keep_first(&mut out.error, error),
    }
    out.left
        .sort_by(|a, b| a.kind.cmp(&b.kind).then(b.since.cmp(&a.since)));
    out
}

/// Keeps the first error.
fn keep_first(slot: &mut Option<GitError>, error: GitError) {
    if slot.is_none() {
        *slot = Some(error);
    }
}

fn event(
    start: i64,
    time: i64,
    kind: EventKind,
    branch: Option<String>,
    oid: String,
    text: String,
) -> ActivityEvent {
    ActivityEvent {
        time,
        day: u8::try_from((time - start).div_euclid(DAY).clamp(0, 6)).unwrap_or(0),
        kind,
        branch,
        oid,
        text,
    }
}

/// Your commits and the branch moves of the reflogs in `[start, end)`. A
/// commit made here is on the branch whose reflog recorded it; else on the
/// ref the log walk reached it from (a merged commit may show on any branch
/// that has it).
fn week_events(log: &ActivityLog, start: i64, end: i64) -> Vec<ActivityEvent> {
    let committed_on: HashMap<&str, &str> = log
        .reflog
        .iter()
        // A commit, a merge commit (a fast-forward moves to a commit made
        // elsewhere) or a cherry-pick.
        .filter(|e| {
            let s = e.subject.as_str();
            s.starts_with("commit")
                || s.starts_with("cherry-pick")
                || (s.starts_with("merge ") && !s.ends_with(": Fast-forward"))
        })
        .map(|e| (e.oid.as_str(), e.branch.as_str()))
        .collect();
    let mut events = Vec::new();
    for c in log
        .commits
        .iter()
        .filter(|c| (start..end).contains(&c.time))
    {
        let branch = committed_on
            .get(c.oid.as_str())
            .map(|b| (*b).to_owned())
            .or_else(|| {
                c.source.as_deref().map(|s| {
                    s.strip_prefix("refs/heads/")
                        .or_else(|| s.strip_prefix("refs/remotes/"))
                        .unwrap_or(s)
                        .to_owned()
                })
            });
        let kind = if c.merge {
            EventKind::Merge
        } else {
            EventKind::Commit
        };
        events.push(event(
            start,
            c.time,
            kind,
            branch,
            c.oid.clone(),
            c.subject.clone(),
        ));
    }
    for entry in log.reflog.iter().filter(|e| (start..end).contains(&e.time)) {
        if let Some((kind, text)) = reflog_event(entry) {
            events.push(event(
                start,
                entry.time,
                kind,
                Some(entry.branch.clone()),
                entry.oid.clone(),
                text,
            ));
        }
    }
    events
}

/// A reflog entry Activity shows: a branch created (from what; empty for
/// the checked-out commit), a rebase finished (onto what) or a fast-forward
/// merge (of what). Commits come from the log instead.
fn reflog_event(entry: &ReflogEntry) -> Option<(EventKind, String)> {
    let subject = entry.subject.as_str();
    if let Some(from) = subject.strip_prefix("branch: Created from ") {
        let from = if from == "HEAD" { "" } else { from };
        return Some((EventKind::BranchCreated, from.to_owned()));
    }
    if subject.starts_with("rebase") {
        let (_, rest) = subject.split_once("(finish): ")?;
        let onto = rest.rsplit_once(" onto ").map_or("", |(_, onto)| onto);
        return Some((EventKind::Rebase, onto.to_owned()));
    }
    if let Some(rest) = subject.strip_prefix("merge ") {
        let (of, how) = rest.rsplit_once(": ")?;
        return (how == "Fast-forward").then(|| (EventKind::FastForward, of.to_owned()));
    }
    None
}

/// The newest modification time among the first [`MTIME_FILES`] of
/// `changed` (relative to `root`); deleted files have none.
fn newest_mtime(root: &Path, changed: &[&Path]) -> Option<i64> {
    // One round trip on an SSH host.
    let paths: Vec<std::path::PathBuf> = changed
        .iter()
        .take(MTIME_FILES)
        .map(|path| root.join(path))
        .collect();
    crate::files::metadata_many(&paths)
        .ok()?
        .into_iter()
        .filter_map(|meta| meta.ok()?.modified)
        .filter_map(|time| time.duration_since(UNIX_EPOCH).ok())
        .filter_map(|age| i64::try_from(age.as_secs()).ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-23 is a Monday.
    const MONDAY_UTC: i64 = 1_795_392_000;

    #[test]
    fn finds_monday_in_any_offset() {
        assert_eq!(date_start(2026, 11, 23, 0), Some(MONDAY_UTC));
        assert_eq!(week_start(MONDAY_UTC, 0), MONDAY_UTC);
        assert_eq!(week_start(MONDAY_UTC + WEEK - 1, 0), MONDAY_UTC);
        assert_eq!(week_start(MONDAY_UTC - 1, 0), MONDAY_UTC - WEEK);
        // 23:30 UTC on Sunday is already Monday in Rome (UTC+1).
        let rome = 3600;
        assert_eq!(week_start(MONDAY_UTC - 1800, rome), MONDAY_UTC - rome);
        // ... and still Sunday in New York (UTC-5).
        let new_york = -5 * 3600;
        assert_eq!(
            week_start(MONDAY_UTC + 3 * 3600, new_york),
            MONDAY_UTC - WEEK - new_york
        );
        assert_eq!(date_start(2024, 2, 29, 0).map(|t| t % DAY), Some(0));
        assert_eq!(date_start(2026, 2, 29, 0), None);
        assert_eq!(date_start(2026, 13, 1, 0), None);
        assert_eq!(date_start(1970, 1, 1, 0), Some(0));
    }

    fn entry(subject: &str) -> ReflogEntry {
        ReflogEntry {
            branch: "feat".into(),
            time: 0,
            subject: subject.into(),
            oid: "abc".into(),
        }
    }

    #[test]
    fn keeps_the_branch_moves_worth_showing() {
        let cases = [
            (
                "branch: Created from main",
                Some((EventKind::BranchCreated, "main")),
            ),
            (
                "branch: Created from HEAD",
                Some((EventKind::BranchCreated, "")),
            ),
            (
                "rebase (finish): refs/heads/feat onto bc33",
                Some((EventKind::Rebase, "bc33")),
            ),
            (
                "rebase -i (finish): refs/heads/feat onto bc33",
                Some((EventKind::Rebase, "bc33")),
            ),
            ("rebase (pick): two", None),
            (
                "merge feat: Fast-forward",
                Some((EventKind::FastForward, "feat")),
            ),
            (
                "merge origin/a: b: Fast-forward",
                Some((EventKind::FastForward, "origin/a: b")),
            ),
            ("merge feat: Merge made by the 'ort' strategy.", None),
            ("commit: two", None),
            ("pull: Fast-forward", None),
            ("reset: moving to HEAD~1", None),
        ];
        for (subject, expected) in cases {
            let got = reflog_event(&entry(subject));
            assert_eq!(
                got.as_ref().map(|(k, t)| (*k, t.as_str())),
                expected,
                "{subject}"
            );
        }
    }

    #[test]
    fn days_count_from_the_week_start() {
        let e = event(
            MONDAY_UTC,
            MONDAY_UTC + 2 * DAY + 5,
            EventKind::Commit,
            None,
            "a".into(),
            "x".into(),
        );
        assert_eq!(e.day, 2);
        let late = event(
            MONDAY_UTC,
            MONDAY_UTC + WEEK + 5,
            EventKind::Commit,
            None,
            "a".into(),
            "x".into(),
        );
        assert_eq!(late.day, 6);
    }
}
