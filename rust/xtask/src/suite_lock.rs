//! Test runs (`check`'s tests, `smoke`, `quick`'s tests) share the machine's
//! test slots, first come first served.
//!
//! Two full suites at once, from two worktrees say, starve each other's git
//! processes: core tests then hit their 20 s waits and smoke shards their
//! timeouts. Small runs fit beside each other. So the machine has a few slots
//! (`$TESTQ_SLOTS`, default 4), a full suite takes them all and a small run as
//! many as the processes it starts.
//!
//! The queue is the machine's, not this repository's: any tool that follows
//! these files shares it, other projects' test runs included. They live in
//! `$TESTQ_DIR`, else `testq` in the temp folder:
//!
//! - `slots/<k>.lock`, k from 0: a running run holds as many as it needs,
//!   each locked whole; the OS releases them when the process ends, however
//!   it ends.
//! - `runs/<arrival ns, 24 digits>-<pid>.txt`: one ticket per run, three
//!   lines: who, unix seconds when it arrived, slots it needs. Its `.lock` is
//!   held for the run's life and its `.running` (unix seconds) appears once it
//!   runs. A ticket at least 10 s old whose `.lock` nobody holds was left by a
//!   run that was killed, and the next reader deletes it.
//!
//! Only the oldest waiting ticket takes slots, keeping the ones it gets until
//! it has enough, so runs start in arrival order and a full suite is not
//! starved by small ones. `cargo xtask queue` prints the runs and the queue.

use std::env;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};

/// Every slot: a full suite.
pub const ALL: usize = usize::MAX;

/// How often a waiting run looks at the queue.
const POLL: Duration = Duration::from_secs(1);
/// How often a waiting run says it is still waiting when nothing changed.
const REMIND: Duration = Duration::from_secs(300);
/// A ticket younger than this is never taken for a dead one: its `.lock`
/// may not be held yet.
const GRACE_NANOS: u128 = 10_000_000_000;
const DEFAULT_SLOTS: usize = 4;

/// A run's slots and ticket, held until it is dropped.
pub struct SuiteLock {
    _slots: Vec<File>,
    _ticket: Ticket,
}

/// Waits for this run's turn and `slots` free slots (`ALL`: every one), then
/// holds them for this `cargo xtask` command.
pub fn acquire(slots: usize) -> Result<SuiteLock> {
    let args: Vec<String> = env::args().skip(1).collect();
    let who = format!(
        "`cargo xtask {}` in {} (pid {})",
        args.join(" "),
        crate::repo_dir().display(),
        std::process::id()
    );
    acquire_in(&queue_dir(), capacity(), &who, slots)
}

/// Prints the slots, the runs and the queue (`cargo xtask queue`).
pub fn print_queue() -> Result<()> {
    let dir = queue_dir();
    let capacity = capacity();
    let busy = busy_slots(&dir, capacity)?;
    println!("slots: {busy} of {capacity} busy");
    let runs = runs(&dir.join("runs"))?;
    let now = unix_now();
    for run in runs.iter().filter(|r| r.started.is_some()) {
        println!("running: {}", run.describe(now));
    }
    let mut waiting = runs.iter().filter(|r| r.started.is_none()).peekable();
    if waiting.peek().is_none() {
        println!("waiting: nobody");
    }
    for (n, run) in waiting.enumerate() {
        println!("waiting {}: {}", n + 1, run.describe(now));
    }
    Ok(())
}

fn queue_dir() -> PathBuf {
    env::var_os("TESTQ_DIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| env::temp_dir().join("testq"), PathBuf::from)
}

fn capacity() -> usize {
    env::var("TESTQ_SLOTS")
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_SLOTS)
}

fn acquire_in(dir: &Path, capacity: usize, who: &str, slots: usize) -> Result<SuiteLock> {
    let need = slots.clamp(1, capacity);
    let runs_dir = dir.join("runs");
    let slots_dir = dir.join("slots");
    for d in [&runs_dir, &slots_dir] {
        fs::create_dir_all(d).with_context(|| format!("failed to create {}", d.display()))?;
    }
    let ticket = Ticket::take(&runs_dir, who, need)?;
    let started = Instant::now();
    let mut held: Vec<(usize, File)> = Vec::new();
    // Said again when the runs or the place change, and every few minutes
    // otherwise.
    let mut said: Option<((Vec<String>, usize), Instant)> = None;
    loop {
        let runs = runs(&runs_dir)?;
        let ahead = runs
            .iter()
            .filter(|r| r.started.is_none() && r.id < ticket.id)
            .count();
        if ahead == 0 {
            for k in 0..capacity {
                if held.len() == need {
                    break;
                }
                if held.iter().any(|(h, _)| *h == k) {
                    continue;
                }
                let path = slots_dir.join(format!("{k}.lock"));
                let file = open_lock(&path)?;
                if try_lock(&file, &path)? {
                    held.push((k, file));
                }
            }
            if held.len() == need {
                break;
            }
        }
        let running: Vec<&Run> = runs.iter().filter(|r| r.started.is_some()).collect();
        let key = (running.iter().map(|r| r.who.clone()).collect(), ahead);
        let due = match &said {
            Some((said, at)) => *said != key || at.elapsed() >= REMIND,
            None => true,
        };
        if due {
            eprintln!(
                "xtask: waiting for test slots ({} min): {}",
                started.elapsed().as_secs() / 60,
                status(&running, ahead, need, capacity, unix_now())
            );
            said = Some((key, Instant::now()));
        }
        thread::sleep(POLL);
    }
    ticket.mark_running();
    if said.is_some() {
        eprintln!(
            "xtask: waited {:.0} s for test slots",
            started.elapsed().as_secs_f64()
        );
    }
    Ok(SuiteLock {
        _slots: held.into_iter().map(|(_, file)| file).collect(),
        _ticket: ticket,
    })
}

/// "running `cargo xtask check` in <dir> (pid 7), 4 slots, started 3 min
/// ago; next in line, for 4 of 4 slots (cargo xtask queue)".
fn status(running: &[&Run], ahead: usize, need: usize, capacity: usize, now: u64) -> String {
    let running = if running.is_empty() {
        "the runs holding the slots just finished".to_owned()
    } else {
        let runs: Vec<String> = running.iter().map(|r| r.describe(now)).collect();
        format!("running {}", runs.join("; "))
    };
    let place = match ahead {
        0 => "next in line".to_owned(),
        1 => "1 run ahead of this one".to_owned(),
        n => format!("{n} runs ahead of this one"),
    };
    format!("{running}; {place}, for {need} of {capacity} slots (cargo xtask queue)")
}

/// How many slots are held; holds each free one for a moment, which costs
/// a waiting run at most one poll.
fn busy_slots(dir: &Path, capacity: usize) -> Result<usize> {
    let mut busy = 0;
    for k in 0..capacity {
        let path = dir.join("slots").join(format!("{k}.lock"));
        if path.exists() && !try_lock(&open_lock(&path)?, &path)? {
            busy += 1;
        }
    }
    Ok(busy)
}

fn open_lock(path: &Path) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .with_context(|| format!("failed to open {}", path.display()))
}

/// Takes the lock if it is free; false when another holds it.
fn try_lock(file: &File, path: &Path) -> Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(err)) => {
            Err(err).with_context(|| format!("failed to lock {}", path.display()))
        }
    }
}

/// A run's ticket: its `.lock` held, its `.txt` saying who.
struct Ticket {
    id: String,
    dir: PathBuf,
    lock: Option<File>,
}

impl Ticket {
    fn take(dir: &Path, who: &str, need: usize) -> Result<Ticket> {
        let id = format!("{:024}-{}", unix_nanos(), std::process::id());
        let path = dir.join(format!("{id}.lock"));
        let lock = open_lock(&path)?;
        if !try_lock(&lock, &path)? {
            bail!("{} is locked by another run", path.display());
        }
        let txt = dir.join(format!("{id}.txt"));
        fs::write(&txt, format!("{who}\n{}\n{need}\n", unix_now()))
            .with_context(|| format!("failed to write {}", txt.display()))?;
        Ok(Ticket {
            id,
            dir: dir.to_owned(),
            lock: Some(lock),
        })
    }

    /// Best effort: without it the others show this run as waiting.
    fn mark_running(&self) {
        let _ = fs::write(self.path("running"), format!("{}\n", unix_now()));
    }

    fn path(&self, ext: &str) -> PathBuf {
        self.dir.join(format!("{}.{ext}", self.id))
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path("running"));
        let _ = fs::remove_file(self.path("txt"));
        drop(self.lock.take());
        let _ = fs::remove_file(self.path("lock"));
    }
}

/// A live ticket as read from `runs`.
#[derive(Debug, PartialEq)]
struct Run {
    id: String,
    who: String,
    arrived: u64,
    slots: usize,
    /// When it started running; None while it waits.
    started: Option<u64>,
}

impl Run {
    /// "`cargo xtask check` in <dir> (pid 7), 4 slots, started 3 min ago".
    fn describe(&self, now: u64) -> String {
        let slots = match self.slots {
            1 => "1 slot".to_owned(),
            n => format!("{n} slots"),
        };
        match self.started {
            Some(at) => format!(
                "{}, {slots}, started {} min ago",
                self.who,
                now.saturating_sub(at) / 60
            ),
            None => format!(
                "{}, {slots}, for {} min",
                self.who,
                now.saturating_sub(self.arrived) / 60
            ),
        }
    }
}

/// The live tickets, oldest first; deletes the ones whose run is gone.
fn runs(dir: &Path) -> Result<Vec<Run>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).with_context(|| format!("failed to read {}", dir.display())),
    };
    let now = unix_nanos();
    let mut live = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".txt") else {
            continue;
        };
        let lock_path = dir.join(format!("{id}.lock"));
        let held = match OpenOptions::new().write(true).open(&lock_path) {
            Ok(file) => !try_lock(&file, &lock_path).unwrap_or(false),
            Err(_) => false,
        };
        let young = id
            .split('-')
            .next()
            .and_then(|n| n.parse::<u128>().ok())
            .is_some_and(|at| now.saturating_sub(at) < GRACE_NANOS);
        if !held && !young {
            for ext in ["running", "txt", "lock"] {
                let _ = fs::remove_file(dir.join(format!("{id}.{ext}")));
            }
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let mut lines = text.lines().map(str::trim);
        let (Some(who), Some(arrived), Some(slots)) = (
            lines.next(),
            lines.next().and_then(|n| n.parse().ok()),
            lines.next().and_then(|n| n.parse().ok()),
        ) else {
            // Still being written: it is the newest, so skipping it is safe.
            continue;
        };
        let started = fs::read_to_string(dir.join(format!("{id}.running")))
            .ok()
            .map(|t| t.trim().parse().unwrap_or(arrived));
        live.push(Run {
            id: id.to_owned(),
            who: who.to_owned(),
            arrived,
            slots,
            started,
        });
    }
    live.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(live)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("gitbello-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn small_runs_share_the_slots_and_a_full_one_waits_for_all() {
        let dir = scratch("testq-share");
        let runs_dir = dir.join("runs");
        let a = acquire_in(&dir, 4, "`a` (pid 1)", 1).unwrap();
        let b = acquire_in(&dir, 4, "`b` (pid 2)", 2).unwrap();
        assert_eq!(busy_slots(&dir, 4).unwrap(), 3);

        let full = {
            let dir = dir.clone();
            thread::spawn(move || acquire_in(&dir, 4, "`full` (pid 3)", ALL))
        };
        wait_for("the full run took no ticket", || {
            runs(&runs_dir)
                .unwrap()
                .iter()
                .any(|r| r.who == "`full` (pid 3)")
        });
        // A small run behind the full one waits its turn, free slots or not.
        let small = {
            let dir = dir.clone();
            thread::spawn(move || acquire_in(&dir, 4, "`small` (pid 4)", 1))
        };
        wait_for("the small run took no ticket", || {
            runs(&runs_dir).unwrap().len() == 4
        });
        drop(a);
        thread::sleep(Duration::from_millis(1500));
        assert!(!full.is_finished() && !small.is_finished());
        let started: Vec<bool> = runs(&runs_dir)
            .unwrap()
            .iter()
            .map(|r| r.started.is_some())
            .collect();
        assert_eq!(started, [true, false, false], "b runs; full and small wait");

        drop(b);
        let full = full.join().unwrap().unwrap();
        assert_eq!(busy_slots(&dir, 4).unwrap(), 4);
        assert!(!small.is_finished());
        drop(full);
        let small = small.join().unwrap().unwrap();
        assert_eq!(busy_slots(&dir, 4).unwrap(), 1);
        drop(small);
        assert!(runs(&runs_dir).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dead_ticket_is_dropped() {
        let dir = scratch("testq-dead");
        let runs_dir = dir.join("runs");
        fs::create_dir_all(&runs_dir).unwrap();
        let dead = format!("{:024}-9", 1);
        fs::write(
            runs_dir.join(format!("{dead}.txt")),
            "`dead` (pid 9)\n1\n4\n",
        )
        .unwrap();
        fs::write(runs_dir.join(format!("{dead}.lock")), "").unwrap();
        fs::write(runs_dir.join(format!("{dead}.running")), "1\n").unwrap();
        let live = acquire_in(&dir, 4, "`live` (pid 1)", ALL).unwrap();
        let runs = runs(&runs_dir).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].who, "`live` (pid 1)");
        assert!(runs[0].started.is_some());
        assert!(!runs_dir.join(format!("{dead}.txt")).exists());
        drop(live);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_names_the_runs_and_the_place() {
        let run = Run {
            id: "1-1".to_owned(),
            who: "`cargo xtask check` in C:/a (pid 1)".to_owned(),
            arrived: 0,
            slots: 4,
            started: Some(1000),
        };
        assert_eq!(
            status(&[&run], 1, 2, 4, 1125),
            "running `cargo xtask check` in C:/a (pid 1), 4 slots, started 2 min ago; \
             1 run ahead of this one, for 2 of 4 slots (cargo xtask queue)"
        );
        assert_eq!(
            status(&[], 0, 4, 4, 0),
            "the runs holding the slots just finished; next in line, for 4 of 4 slots \
             (cargo xtask queue)"
        );
    }
}
