//! The Git log tab's rows, newest first: running actions, then a header per
//! day over its actions and failures, with the background work between them
//! folded into one row.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::{Run, RunState};

/// What the tab shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Looked for in what a run acted on, its repository, its commands and
    /// what they printed, whatever the case.
    pub text: String,
    /// Labels whose verb, as the UI words it, matches `text` too.
    pub labels: HashSet<String>,
    /// Only this repository's (its main worktree).
    pub repository: Option<PathBuf>,
    pub failed: bool,
    /// Leave successful background work out instead of folding it.
    pub hide_background: bool,
    /// The folds that are open, by [`Row::id`].
    pub open: HashSet<u64>,
    /// The local time's offset from UTC, for the days.
    pub utc_offset_minutes: i64,
}

impl Filter {
    fn takes(&self, run: &Run) -> bool {
        if self.failed && !run.failed() {
            return false;
        }
        if self
            .repository
            .as_ref()
            .is_some_and(|r| *r != run.repository)
        {
            return false;
        }
        self.text.is_empty() || self.labels.contains(&run.label) || matches(run, &self.text)
    }

    fn day(&self, run: &Run) -> i64 {
        (run.started_ms + self.utc_offset_minutes * 60_000).div_euclid(86_400_000)
    }
}

/// Whether `text` (lower case) is in anything the run shows.
fn matches(run: &Run, text: &str) -> bool {
    let has = |value: &str| value.to_lowercase().contains(text);
    let folder = |path: &Path| path.file_name().is_some_and(|n| has(&n.to_string_lossy()));
    run.object.as_ref().is_some_and(|o| has(&o.name))
        || folder(&run.repo)
        || folder(&run.repository)
        || matches!(&run.state, RunState::Failed { message, .. } if has(message))
        || run
            .commands
            .iter()
            .any(|c| has(&format!("git {}", c.command)) || has(&c.output))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Running,
    /// A header; `Row::id` is the day (days since 1970, local time).
    Day,
    /// An action, or background work that failed (`Row::count` times).
    Run,
    /// `Row::count` background runs; `Row::id` is the oldest one's.
    Fold,
    /// A background run of the open fold above.
    Background,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub id: u64,
    pub count: usize,
    /// Unix milliseconds of the oldest and the newest run it stands for.
    pub first_ms: i64,
    pub last_ms: i64,
}

impl Row {
    fn of(kind: RowKind, run: &Run) -> Self {
        Self {
            kind,
            id: run.id,
            count: 1,
            first_ms: run.started_ms,
            last_ms: run.started_ms,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline {
    pub rows: Vec<Row>,
    /// Failed runs under the filter's text and repository, whether or not
    /// it asks for them alone (repeats counted once).
    pub failed: usize,
    /// The row of each background failure counted in another's.
    repeats: HashMap<u64, usize>,
}

impl Timeline {
    /// `runs` come newest first.
    pub(super) fn build<'a>(runs: impl Iterator<Item = &'a Run>, filter: &Filter) -> Self {
        let mut running = Vec::new();
        let mut rows: Vec<Row> = Vec::new();
        let mut failed = 0;
        let mut day = None;
        let mut fold: Vec<&Run> = Vec::new();
        // Where each background failure's row is, to count its repeats
        // there: until an action, a new day or a success of the same job.
        let mut repeats: HashMap<(&str, &Path, &str), usize> = HashMap::new();
        let mut counted: HashMap<u64, usize> = HashMap::new();
        let any = Filter {
            failed: false,
            ..filter.clone()
        };
        for run in runs {
            if !any.takes(run) {
                if !run.action && !run.failed() {
                    repeats.retain(|(label, repo, _), _| {
                        (*label, *repo) != (run.label.as_str(), run.repo.as_path())
                    });
                }
                continue;
            }
            if run.running() {
                if run.action && !filter.failed {
                    running.push(Row::of(RowKind::Running, run));
                }
                continue;
            }
            let today = filter.day(run);
            let new_day = day != Some(today);
            if new_day {
                repeats.clear();
            }
            if !run.action && !run.failed() {
                repeats.retain(|(label, repo, _), _| {
                    (*label, *repo) != (run.label.as_str(), run.repo.as_path())
                });
                if filter.failed || filter.hide_background {
                    continue;
                }
            }
            if new_day {
                close(&mut rows, &mut fold, filter);
                day = Some(today);
                rows.push(Row {
                    kind: RowKind::Day,
                    id: u64::try_from(today).unwrap_or(0),
                    count: 0,
                    first_ms: run.started_ms,
                    last_ms: run.started_ms,
                });
            }
            match &run.state {
                RunState::Failed { message, .. } if !run.action => {
                    let key = (run.label.as_str(), run.repo.as_path(), message.as_str());
                    if let Some(at) = repeats.get(&key).copied() {
                        if let Some(row) = rows.get_mut(at) {
                            row.count += 1;
                            row.first_ms = run.started_ms;
                            counted.insert(run.id, at);
                        }
                        continue;
                    }
                    close(&mut rows, &mut fold, filter);
                    failed += 1;
                    repeats.insert(key, rows.len());
                    rows.push(Row::of(RowKind::Run, run));
                }
                _ if run.action => {
                    let wrong = run.failed();
                    failed += usize::from(wrong);
                    if filter.failed && !wrong {
                        // Not shown, so the days without a failure have no
                        // header either.
                        if new_day {
                            rows.pop();
                            day = None;
                        }
                        repeats.clear();
                        continue;
                    }
                    repeats.clear();
                    close(&mut rows, &mut fold, filter);
                    rows.push(Row::of(RowKind::Run, run));
                }
                _ => fold.push(run),
            }
        }
        close(&mut rows, &mut fold, filter);
        counted.values_mut().for_each(|at| *at += running.len());
        running.append(&mut rows);
        Self {
            rows: running,
            failed,
            repeats: counted,
        }
    }

    /// The row that shows run `id` (alone or counted with others), if any.
    pub fn row_of(&self, id: u64) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| r.id == id && !matches!(r.kind, RowKind::Day | RowKind::Fold))
            .or_else(|| self.repeats.get(&id).copied())
    }
}

/// Ends the background work collected in `fold` with its row, and the runs
/// themselves when it is open.
fn close(rows: &mut Vec<Row>, fold: &mut Vec<&Run>, filter: &Filter) {
    let (Some(newest), Some(oldest)) = (fold.first(), fold.last()) else {
        return;
    };
    rows.push(Row {
        kind: RowKind::Fold,
        id: oldest.id,
        count: fold.len(),
        first_ms: oldest.started_ms,
        last_ms: newest.started_ms,
    });
    if filter.open.contains(&oldest.id) {
        rows.extend(fold.iter().map(|run| Row::of(RowKind::Background, run)));
    }
    fold.clear();
}
