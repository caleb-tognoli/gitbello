//! Looks after the copies of [`super::Store`] on a thread of its own: once a
//! second it checks each copy's size and time and, when they have held still,
//! reports the text's hash. One process at a time does (a lock in the
//! folder); another takes over when that one quits.
//!
//! Looking, rather than watching the folder, sees every way editors save (in
//! place, or a new file moved over the old one) alike, and gives the wait an
//! editor that saves in several steps needs.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use super::{Copy, Store};
use crate::files;
use crate::git::CancelToken;

/// How often the keeper looks, and how long a copy must hold still.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub look: Duration,
    pub still: Duration,
    /// For an empty copy: many programs empty a file, then write it.
    pub still_empty: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            look: Duration::from_secs(1),
            still: Duration::from_millis(900),
            still_empty: Duration::from_secs(5),
        }
    }
}

/// A copy whose text is new to the keeper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Its record as it is now.
    pub copy: Copy,
    /// SHA-256 of its text.
    pub text: String,
    /// It was like this when the keeper started: saved in an earlier run, or
    /// while no gitbello ran.
    pub found: bool,
}

/// The running thread; dropping it ends it.
#[derive(Debug)]
pub struct Keeper {
    reports: Receiver<Report>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    pub fn start(store: Store, pace: Pace) -> io::Result<Self> {
        let (stop, stopped) = mpsc::channel();
        let (out, reports) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("host copies".to_owned())
            .spawn(move || keep(&store, pace, &stopped, &out))?;
        Ok(Self {
            reports,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    pub fn reports(&self) -> impl Iterator<Item = Report> + '_ {
        self.reports.try_iter()
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Stamp = (u64, Option<SystemTime>);

struct Watched {
    file: PathBuf,
    seen: Option<Stamp>,
    since: Instant,
    /// The stamp of the text last reported.
    reported: Option<Stamp>,
    found: bool,
}

fn keep(store: &Store, pace: Pace, stopped: &Receiver<()>, out: &Sender<Report>) {
    let mut lock: Option<fs::File> = None;
    let mut watched: HashMap<String, Watched> = HashMap::new();
    let mut listed: Option<SystemTime> = None;
    // Copies there before this process: nobody looked at them until now.
    let mut found = true;
    loop {
        // Nothing to look after until a first copy makes the folder.
        let changed = fs::metadata(store.dir()).and_then(|m| m.modified()).ok();
        if changed.is_none() {
            found = false;
        } else {
            let taking_over = lock.is_none();
            if taking_over {
                lock = take_lock(store);
                match &lock {
                    Some(_) => store.clean_up(),
                    None => found = true,
                }
            }
            if lock.is_some() {
                if taking_over || changed != listed {
                    listed = changed;
                    list(store, &mut watched, taking_over && found);
                }
                for (id, copy) in &mut watched {
                    if let Some(report) = look(store, id, copy, pace) {
                        if out.send(report).is_err() {
                            return;
                        }
                    }
                }
            }
        }
        match stopped.recv_timeout(pace.look) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
    }
}

/// The lock on the folder, unless another process holds it. It goes with the
/// process, however that ends.
fn take_lock(store: &Store) -> Option<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(store.dir().join("lock"))
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

fn list(store: &Store, watched: &mut HashMap<String, Watched>, found: bool) {
    let ids = store.ids();
    watched.retain(|id, _| ids.contains(id));
    for id in ids {
        if watched.contains_key(&id) {
            continue;
        }
        if let Some(copy) = store.load(&id) {
            let new = Watched {
                file: store.file(&copy),
                seen: None,
                since: Instant::now(),
                reported: None,
                found,
            };
            watched.insert(id, new);
        }
    }
}

/// The copy's text, once it is new and has held still.
fn look(store: &Store, id: &str, watched: &mut Watched, pace: Pace) -> Option<Report> {
    let file = &watched.file;
    let stamp = || -> Option<Stamp> {
        let found = fs::metadata(file).ok()?;
        Some((found.len(), found.modified().ok()))
    };
    // A copy that is not there is being replaced by a save, or was cleaned
    // up: never something to send.
    let seen = stamp()?;
    if watched.seen != Some(seen) {
        watched.seen = Some(seen);
        watched.since = Instant::now();
        return None;
    }
    let still = if seen.0 == 0 {
        pace.still_empty
    } else {
        pace.still
    };
    if watched.reported == Some(seen) || watched.since.elapsed() < still {
        return None;
    }
    // Unreadable while a program holds it: the next look tries again.
    let text = files::sha256(file, &CancelToken::new()).ok()?;
    if stamp() != Some(seen) {
        return None;
    }
    let copy = store.load(id)?;
    watched.reported = Some(seen);
    let found = std::mem::replace(&mut watched.found, false);
    Some(Report { copy, text, found })
}
