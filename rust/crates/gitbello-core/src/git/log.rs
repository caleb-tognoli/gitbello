//! In-memory log of every git command. Commands run by a job also go to the
//! action that ran them ([`crate::action_log`], docs/GIT_LOG.md).

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use super::error::GitErrorKind;
use super::runner::Access;
use crate::action_log::ActionLog;

const DEFAULT_CAPACITY: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOutcome {
    Succeeded,
    Failed(GitErrorKind),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    /// Increases by one per command; use it to fetch only new records.
    pub seq: u64,
    pub repo: PathBuf,
    /// The git arguments (without the global flags).
    pub command: String,
    pub started: SystemTime,
    pub duration: Duration,
    pub exit_code: Option<i32>,
    pub outcome: CommandOutcome,
}

/// A finished command as the runner reports it.
pub(crate) struct CommandFinished {
    pub repo: PathBuf,
    pub command: String,
    pub access: Access,
    pub started: SystemTime,
    pub duration: Duration,
    pub exit_code: Option<i32>,
    pub outcome: CommandOutcome,
    /// What git printed, when it is worth keeping: a failed command's error,
    /// a changing command's messages. Empty for reads that worked.
    pub output: String,
    /// The action it belongs to ([`current_run`] when it was made).
    pub run: Option<u64>,
}

thread_local! {
    static CURRENT_RUN: Cell<Option<u64>> = const { Cell::new(None) };
}

/// The action (`action_log`) whose commands this thread runs, to carry it
/// into another thread with [`enter_run`].
pub fn current_run() -> Option<u64> {
    CURRENT_RUN.get()
}

/// Counts this thread's commands as `run`'s until the guard drops.
pub fn enter_run(run: Option<u64>) -> EnteredRun {
    EnteredRun {
        previous: CURRENT_RUN.replace(run),
    }
}

/// `work` for another thread, its commands counted as this thread's action's.
pub fn carry_run<R>(work: impl FnOnce() -> R) -> impl FnOnce() -> R {
    let run = current_run();
    move || {
        let _run = enter_run(run);
        work()
    }
}

/// Puts the thread's previous action back when dropped.
pub struct EnteredRun {
    previous: Option<u64>,
}

impl Drop for EnteredRun {
    fn drop(&mut self) {
        CURRENT_RUN.set(self.previous);
    }
}

/// Bounded, shared command log. Clones share the same log.
#[derive(Debug, Clone)]
pub struct CommandLog {
    inner: Arc<Mutex<Inner>>,
    actions: ActionLog,
}

#[derive(Debug)]
struct Inner {
    capacity: usize,
    next_seq: u64,
    records: VecDeque<CommandRecord>,
}

impl Default for CommandLog {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_CAPACITY)
    }
}

impl CommandLog {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                capacity: capacity.max(1),
                next_seq: 1,
                records: VecDeque::new(),
            })),
            actions: ActionLog::default(),
        }
    }

    /// The jobs that ran the commands (the Git log tab).
    pub fn actions(&self) -> &ActionLog {
        &self.actions
    }

    /// Sequence number of the newest record (0 when empty).
    pub fn latest_seq(&self) -> u64 {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.next_seq - 1
    }

    /// Records with `seq > after`, oldest first. Pass 0 for everything kept.
    pub fn records_since(&self, after: u64) -> Vec<CommandRecord> {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner
            .records
            .iter()
            .filter(|record| record.seq > after)
            .cloned()
            .collect()
    }

    /// `command` starts for action `run`; [`Self::push`] ends it.
    pub(crate) fn start(&self, run: Option<u64>, command: &str) {
        if let Some(run) = run {
            self.actions.start_command(run, command);
        }
    }

    pub(crate) fn push(&self, command: CommandFinished) {
        if let Some(run) = command.run {
            self.actions.add_command(run, &command);
        }
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let seq = inner.next_seq;
        inner.next_seq += 1;
        if inner.records.len() == inner.capacity {
            inner.records.pop_front();
        }
        inner.records.push_back(CommandRecord {
            seq,
            repo: command.repo,
            command: command.command,
            started: command.started,
            duration: command.duration,
            exit_code: command.exit_code,
            outcome: command.outcome,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_records_and_numbers_them() {
        let log = CommandLog::with_capacity(2);
        for i in 0..3 {
            log.push(CommandFinished {
                repo: PathBuf::from("r"),
                command: format!("cmd {i}"),
                access: Access::Read,
                started: SystemTime::UNIX_EPOCH,
                duration: Duration::ZERO,
                exit_code: Some(0),
                outcome: CommandOutcome::Succeeded,
                output: String::new(),
                run: None,
            });
        }
        let all = log.records_since(0);
        assert_eq!(
            all.iter()
                .map(|r| (r.seq, r.command.as_str()))
                .collect::<Vec<_>>(),
            [(2, "cmd 1"), (3, "cmd 2")]
        );
        assert_eq!(log.records_since(2).len(), 1);
        assert!(log.records_since(3).is_empty());
    }

    #[test]
    fn a_threads_run_goes_back_to_the_one_before() {
        assert_eq!(current_run(), None);
        let outer = enter_run(Some(1));
        {
            let _inner = enter_run(Some(2));
            assert_eq!(current_run(), Some(2));
        }
        assert_eq!(current_run(), Some(1));
        drop(outer);
        assert_eq!(current_run(), None);
    }
}
