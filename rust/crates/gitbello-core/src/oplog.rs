//! Operation log (UX.md Operation log): what gitbello (and anything else)
//! did to a repository's local branches, tags and worktree HEADs, and
//! Restore, which puts every one of them back to how it was just before an
//! entry.
//!
//! - **Capture.** The job worker snapshots the refs around every write job
//!   that can move them, and around fetches ([`OpLog::begin`],
//!   [`OpLog::finish`]); an entry is
//!   written only when something moved. A difference between the last
//!   recorded state and a fresh snapshot, found before a write or when the
//!   log is read, becomes an [`OUTSIDE_LABEL`] entry.
//! - **Store.** `<common dir>/gitbello/oplog` holds the entries (one line per
//!   field, see [`encode_entry`]), `oplog-state` the last recorded state.
//!   Both are shared by every worktree of the repository.
//! - **Keeping commits.** A commit that an entry's change left without a ref
//!   is kept alive under [`KEEP_PREFIX`] for as long as an entry names it,
//!   so Restore can always bring it back.
//! - **Retention.** The newest [`KEEP_ENTRIES`] entries and every entry of
//!   the last [`KEEP_DAYS`] days are kept, whichever keeps more.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::backend::GitBackend;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::ops::{AUTO_FETCH_JOB_LABEL, FETCH_JOB_LABEL, PULL_JOB_LABEL};
use crate::repo::Operation;

/// Label of the restore's own write job (and of its entry).
pub const RESTORE_JOB_LABEL: &str = "restore operation";
/// Label of an entry for changes made outside gitbello.
pub const OUTSIDE_LABEL: &str = "outside";
/// Refs that keep commits only the log still names.
pub const KEEP_PREFIX: &str = "refs/gitbello/oplog/";
/// Entries kept whatever their age.
pub const KEEP_ENTRIES: usize = 200;
/// Days an entry is kept whatever the count.
pub const KEEP_DAYS: i64 = 90;
/// Entries past retention tolerated before the log is rewritten.
const PRUNE_SLACK: usize = 50;
const DIR: &str = "gitbello";
const LOG_FILE: &str = "oplog";
const STATE_FILE: &str = "oplog-state";

/// Write jobs that never move a local branch, a tag or a HEAD: they are not
/// captured (a capture costs two snapshots).
const NOT_CAPTURED: &[&str] = &[
    "stage",
    "unstage",
    "discard",
    "undo discard",
    "save file",
    "undo save",
    "ignore",
    "undo ignore",
    "remove ignore rule",
    "stop ignoring",
    "stop tracking ignored files",
    "hide edits",
    "show edits",
    "resolve conflict",
    "undo conflict choice",
    "mark resolved",
    "reopen conflicts",
    "restore line endings",
    "restore from revision",
    "shelve",
    "restore shelf",
    "discard shelf",
    "rename shelf",
    "restore shelf file",
    "discard shelf file",
    "undo shelf discard",
    "forget shelf undo",
    "trust folder",
    "skip blame commit",
    "set commit identity",
    "clone repository",
    "create repository",
    "initialize folder",
    "push",
    "push tag",
    "push tags",
    "delete remote tag",
    "write commit-graph",
    "save remote tags",
    "set upstream",
    "add remote",
    "rename remote",
    "remove remote",
    "set remote URL",
    "delete remote branch",
    "lock worktree",
    "unlock worktree",
    "prune worktrees",
    "worktree setup",
    "prepare amend",
];

/// Read jobs that are captured all the same: fetches run as reads so
/// commits need not wait for the network, but the tags they follow in
/// belong to them, not to the next outside entry.
const CAPTURED_READS: &[&str] = &[FETCH_JOB_LABEL, AUTO_FETCH_JOB_LABEL];

/// Jobs whose new tags came from a remote: Restore keeps those tags (the
/// next fetch would bring them back).
const FETCHING: &[&str] = &[
    FETCH_JOB_LABEL,
    AUTO_FETCH_JOB_LABEL,
    PULL_JOB_LABEL,
    crate::runtime::FETCH_TAG_JOB_LABEL,
];

/// Whether write jobs labelled `label` are captured.
pub fn captures(label: &str) -> bool {
    !NOT_CAPTURED.contains(&label)
}

/// Whether read jobs labelled `label` are captured.
pub fn captures_read(label: &str) -> bool {
    CAPTURED_READS.contains(&label)
}

/// What a worktree has checked out.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Head {
    /// A branch, by full ref (`refs/heads/main`); it may be unborn.
    Branch(String),
    /// A commit, HEAD detached.
    Detached(String),
}

impl Head {
    fn encode(&self) -> String {
        match self {
            Self::Branch(name) => format!("b:{name}"),
            Self::Detached(oid) => format!("d:{oid}"),
        }
    }

    fn decode(text: &str) -> Option<Self> {
        match text.split_once(':')? {
            ("b", name) if !name.is_empty() => Some(Self::Branch(name.to_owned())),
            ("d", oid) if !oid.is_empty() => Some(Self::Detached(oid.to_owned())),
            _ => None,
        }
    }

    /// The branch's full ref, when one is checked out.
    pub fn branch(&self) -> Option<&str> {
        match self {
            Self::Branch(name) => Some(name),
            Self::Detached(_) => None,
        }
    }
}

/// Local branches and tags (full ref → object) and every worktree's HEAD.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefSnapshot {
    pub refs: BTreeMap<String, String>,
    pub heads: BTreeMap<PathBuf, Head>,
}

impl RefSnapshot {
    /// The commit `head` is at in this snapshot (`None`: an unborn branch).
    pub fn head_oid(&self, head: &Head) -> Option<String> {
        match head {
            Head::Branch(name) => self.refs.get(name).cloned(),
            Head::Detached(oid) => Some(oid.clone()),
        }
    }

    /// The worktree that has branch `name` (full ref) checked out.
    pub fn checked_out(&self, name: &str) -> Option<&Path> {
        self.heads
            .iter()
            .find(|(_, head)| head.branch() == Some(name))
            .map(|(path, _)| path.as_path())
    }
}

/// `for-each-ref --format=%(objectname) %(refname)` output as a map.
pub fn parse_ref_lines(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (oid, name) = line.trim_end_matches('\r').split_once(' ')?;
            (!oid.is_empty() && !name.is_empty()).then(|| (name.to_owned(), oid.to_owned()))
        })
        .collect()
}

/// A ref an entry moved: `None` before when it was created, after when it
/// was deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefChange {
    pub name: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A worktree's HEAD an entry changed: `None` before when the worktree was
/// added, after when it was removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadChange {
    pub worktree: PathBuf,
    pub before: Option<Head>,
    pub after: Option<Head>,
}

/// One logged operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpEntry {
    pub id: u64,
    /// Unix seconds, when it was recorded.
    pub time: i64,
    /// The job's label ([`OUTSIDE_LABEL`] for changes made elsewhere).
    pub label: String,
    /// The worktree it ran in (empty for outside changes).
    pub worktree: PathBuf,
    pub refs: Vec<RefChange>,
    pub heads: Vec<HeadChange>,
    /// Subjects of the commits it names, by oid (for showing it).
    pub subjects: BTreeMap<String, String>,
}

impl OpEntry {
    /// The commits (and tag objects) this entry's refs and HEADs pointed
    /// at before it.
    fn before_oids(&self) -> impl Iterator<Item = &str> {
        let refs = self.refs.iter().filter_map(|c| c.before.as_deref());
        let heads = self.heads.iter().filter_map(|c| match &c.before {
            Some(Head::Detached(oid)) => Some(oid.as_str()),
            _ => None,
        });
        refs.chain(heads)
    }
}

/// What moved between two snapshots.
pub fn diff(before: &RefSnapshot, after: &RefSnapshot) -> (Vec<RefChange>, Vec<HeadChange>) {
    let mut refs = Vec::new();
    let names: BTreeSet<&String> = before.refs.keys().chain(after.refs.keys()).collect();
    for name in names {
        let (b, a) = (before.refs.get(name), after.refs.get(name));
        if b != a {
            refs.push(RefChange {
                name: name.clone(),
                before: b.cloned(),
                after: a.cloned(),
            });
        }
    }
    let mut heads = Vec::new();
    let paths: BTreeSet<&PathBuf> = before.heads.keys().chain(after.heads.keys()).collect();
    for path in paths {
        let (b, a) = (before.heads.get(path), after.heads.get(path));
        if b != a {
            heads.push(HeadChange {
                worktree: path.clone(),
                before: b.cloned(),
                after: a.cloned(),
            });
        }
    }
    (refs, heads)
}

/// Whether the changes are worth an entry: a ref moved, or a worktree that
/// stayed checked out something else (added and removed worktrees alone
/// are not operations on refs).
fn meaningful(refs: &[RefChange], heads: &[HeadChange]) -> bool {
    !refs.is_empty()
        || heads
            .iter()
            .any(|h| h.before.is_some() && h.after.is_some())
}

// --- The files -----------------------------------------------------------

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn opt(value: Option<&str>) -> &str {
    value.unwrap_or("-")
}

fn unopt(text: &str) -> Option<String> {
    (text != "-" && !text.is_empty()).then(|| text.to_owned())
}

/// An entry as lines: `E id time label worktree`, then `R before after
/// name`, `H before after worktree` and `S oid subject` lines, then `.`.
/// Fields are tab-separated; tabs, newlines and backslashes in them are
/// escaped. A missing value is `-`.
pub fn encode_entry(entry: &OpEntry) -> String {
    let mut out = format!(
        "E\t{}\t{}\t{}\t{}\n",
        entry.id,
        entry.time,
        escape(&entry.label),
        escape(&entry.worktree.to_string_lossy())
    );
    for change in &entry.refs {
        out.push_str(&format!(
            "R\t{}\t{}\t{}\n",
            opt(change.before.as_deref()),
            opt(change.after.as_deref()),
            escape(&change.name)
        ));
    }
    for change in &entry.heads {
        out.push_str(&format!(
            "H\t{}\t{}\t{}\n",
            change.before.as_ref().map_or("-".into(), Head::encode),
            change.after.as_ref().map_or("-".into(), Head::encode),
            escape(&change.worktree.to_string_lossy())
        ));
    }
    for (oid, subject) in &entry.subjects {
        out.push_str(&format!("S\t{oid}\t{}\n", escape(subject)));
    }
    out.push_str(".\n");
    out
}

/// The entries in a log file's text, oldest first. An entry cut short (no
/// closing `.`) and lines it does not know are skipped.
pub fn parse_entries(text: &str) -> Vec<OpEntry> {
    let mut entries = Vec::new();
    let mut current: Option<OpEntry> = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["E", id, time, label, worktree] => {
                current = match (id.parse(), time.parse()) {
                    (Ok(id), Ok(time)) => Some(OpEntry {
                        id,
                        time,
                        label: unescape(label),
                        worktree: PathBuf::from(unescape(worktree)),
                        refs: Vec::new(),
                        heads: Vec::new(),
                        subjects: BTreeMap::new(),
                    }),
                    _ => None,
                };
            }
            ["R", before, after, name] => {
                if let Some(entry) = current.as_mut() {
                    entry.refs.push(RefChange {
                        name: unescape(name),
                        before: unopt(before),
                        after: unopt(after),
                    });
                }
            }
            ["H", before, after, worktree] => {
                if let Some(entry) = current.as_mut() {
                    entry.heads.push(HeadChange {
                        worktree: PathBuf::from(unescape(worktree)),
                        before: Head::decode(before),
                        after: Head::decode(after),
                    });
                }
            }
            ["S", oid, subject] => {
                if let Some(entry) = current.as_mut() {
                    entry.subjects.insert((*oid).to_owned(), unescape(subject));
                }
            }
            ["."] => entries.extend(current.take()),
            _ => {}
        }
    }
    entries
}

/// The state file's text: `N next-id`, then `R oid name` and `H head
/// worktree` lines.
pub fn encode_state(state: &RefSnapshot, next_id: u64) -> String {
    let mut out = format!("N\t{next_id}\n");
    for (name, oid) in &state.refs {
        out.push_str(&format!("R\t{oid}\t{}\n", escape(name)));
    }
    for (path, head) in &state.heads {
        out.push_str(&format!(
            "H\t{}\t{}\n",
            head.encode(),
            escape(&path.to_string_lossy())
        ));
    }
    out
}

/// The state and next entry id in a state file's text.
pub fn parse_state(text: &str) -> (RefSnapshot, u64) {
    let mut state = RefSnapshot::default();
    let mut next_id = 1;
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        match fields.as_slice() {
            ["N", id] => next_id = id.parse().unwrap_or(1),
            ["R", oid, name] => {
                state.refs.insert(unescape(name), (*oid).to_owned());
            }
            ["H", head, path] => {
                if let Some(head) = Head::decode(head) {
                    state.heads.insert(PathBuf::from(unescape(path)), head);
                }
            }
            _ => {}
        }
    }
    (state, next_id)
}

fn io_error(what: &str, path: &Path, err: std::io::Error) -> GitError {
    GitError::new(
        format!("{what} {}", path.display()),
        GitErrorKind::Io,
        err.to_string(),
    )
}

/// The log's files in one repository's common git dir.
#[derive(Debug, Clone)]
pub struct LogFiles {
    dir: PathBuf,
}

impl LogFiles {
    pub fn new(common_dir: &Path) -> Self {
        Self {
            dir: common_dir.join(DIR),
        }
    }

    fn log_path(&self) -> PathBuf {
        self.dir.join(LOG_FILE)
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join(STATE_FILE)
    }

    /// Every entry, oldest first (none when there is no log yet).
    pub fn entries(&self) -> Result<Vec<OpEntry>, GitError> {
        match fs::read(self.log_path()) {
            Ok(bytes) => Ok(parse_entries(&String::from_utf8_lossy(&bytes))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(io_error("read", &self.log_path(), err)),
        }
    }

    /// The last recorded state and the next entry id; `None` before the
    /// first capture.
    pub fn state(&self) -> Result<Option<(RefSnapshot, u64)>, GitError> {
        match fs::read(self.state_path()) {
            Ok(bytes) => Ok(Some(parse_state(&String::from_utf8_lossy(&bytes)))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(io_error("read", &self.state_path(), err)),
        }
    }

    fn write_state(&self, state: &RefSnapshot, next_id: u64) -> Result<(), GitError> {
        self.replace(&self.state_path(), encode_state(state, next_id).as_bytes())
    }

    fn append(&self, entry: &OpEntry) -> Result<(), GitError> {
        fs::create_dir_all(&self.dir).map_err(|e| io_error("create", &self.dir, e))?;
        let path = self.log_path();
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| io_error("open", &path, e))?;
        file.write_all(encode_entry(entry).as_bytes())
            .map_err(|e| io_error("write", &path, e))
    }

    /// Writes `path` through a temporary file, so a crash never leaves it
    /// half written.
    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), GitError> {
        fs::create_dir_all(&self.dir).map_err(|e| io_error("create", &self.dir, e))?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, bytes).map_err(|e| io_error("write", &tmp, e))?;
        fs::rename(&tmp, path).map_err(|e| io_error("write", path, e))
    }

    fn rewrite(&self, entries: &[OpEntry]) -> Result<(), GitError> {
        let text: String = entries.iter().map(encode_entry).collect();
        self.replace(&self.log_path(), text.as_bytes())
    }
}

/// The entries retention keeps: the newest [`KEEP_ENTRIES`] and those of
/// the last [`KEEP_DAYS`] days. `entries` is oldest first.
pub fn retained(entries: &[OpEntry], now: i64) -> usize {
    let cutoff = now - KEEP_DAYS * 24 * 3600;
    let by_count = entries.len().saturating_sub(KEEP_ENTRIES);
    let by_age = entries
        .iter()
        .position(|e| e.time >= cutoff)
        .unwrap_or(entries.len());
    // Index of the first kept entry.
    by_count.min(by_age)
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

// --- Restore ---------------------------------------------------------------

/// What Restore does to a ref.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefAction {
    /// Points it at another object.
    Move,
    /// Creates it again.
    Recreate,
    /// Deletes it.
    Delete,
    /// Would delete it, but a worktree has it checked out, or it is a tag
    /// a fetch brought in ([`PlannedRef::fetched`]): left as it is.
    Keep,
}

impl RefAction {
    pub fn id(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Recreate => "recreate",
            Self::Delete => "delete",
            Self::Keep => "keep",
        }
    }
}

/// A ref Restore changes (or keeps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedRef {
    pub name: String,
    pub action: RefAction,
    /// Where it points now.
    pub from: Option<String>,
    /// Where it will point.
    pub to: Option<String>,
    /// The worktree that has it checked out (it moves there as a checkout
    /// would, keeping the index, or is kept).
    pub worktree: Option<PathBuf>,
    /// A local branch whose upstream has commits `to` lacks and `from` has:
    /// the next push needs force.
    pub pushed: bool,
    /// A tag a fetch or pull brought in since: kept, as the next fetch
    /// would bring it back.
    pub fetched: bool,
}

/// A worktree whose checkout Restore changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedHead {
    pub worktree: PathBuf,
    pub from: Head,
    pub to: Head,
}

/// Why Restore cannot run now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreBlock {
    /// A merge, rebase, cherry-pick or revert is in progress there.
    Operation {
        worktree: PathBuf,
        operation: Operation,
    },
    /// Local changes there to files the restore would change.
    Changes {
        worktree: PathBuf,
        paths: Vec<PathBuf>,
    },
    /// Untracked files there that the restore's checkout would overwrite
    /// (a path, or a folder or file in its way, that the target adds).
    Untracked {
        worktree: PathBuf,
        paths: Vec<PathBuf>,
    },
    /// A branch to check out is checked out in another worktree.
    CheckedOut { worktree: PathBuf, branch: String },
}

/// What restoring to just before entry `entry` does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RestorePlan {
    pub entry: u64,
    pub refs: Vec<PlannedRef>,
    pub heads: Vec<PlannedHead>,
    pub block: Option<RestoreBlock>,
    /// Subjects of the commits it names, by oid.
    pub subjects: BTreeMap<String, String>,
}

impl RestorePlan {
    /// Nothing would change.
    pub fn is_empty(&self) -> bool {
        self.heads.is_empty() && self.refs.iter().all(|r| r.action == RefAction::Keep)
    }

    /// The same changes as `other` (what was confirmed is still what runs).
    fn same_changes(&self, other: &RestorePlan) -> bool {
        let key = |p: &RestorePlan| {
            let refs: Vec<_> = p
                .refs
                .iter()
                .map(|r| (r.name.clone(), r.action, r.from.clone(), r.to.clone()))
                .collect();
            (refs, p.heads.clone())
        };
        key(self) == key(other)
    }
}

/// Where each ref and HEAD the entries from `id` on touched stood just
/// before entry `id`. `None` for a ref that did not exist.
pub fn targets(
    entries: &[OpEntry],
    id: u64,
) -> (BTreeMap<String, Option<String>>, BTreeMap<PathBuf, Head>) {
    let mut refs = BTreeMap::new();
    let mut heads = BTreeMap::new();
    // Newest first, so the oldest entry's "before" wins.
    for entry in entries.iter().rev().take_while(|e| e.id >= id) {
        for change in &entry.refs {
            refs.insert(change.name.clone(), change.before.clone());
        }
        for change in &entry.heads {
            match &change.before {
                Some(head) => {
                    heads.insert(change.worktree.clone(), head.clone());
                }
                // The worktree did not exist yet: Restore leaves it alone.
                None => {
                    heads.remove(&change.worktree);
                }
            }
        }
    }
    (refs, heads)
}

/// Keeps the tags `plan` would delete that a fetch or pull from entry `id`
/// on created (the first entry to name them did, out of nothing).
pub fn keep_fetched_tags(plan: &mut RestorePlan, entries: &[OpEntry], id: u64) {
    let mut first: BTreeMap<&str, bool> = BTreeMap::new();
    // Oldest first: the entry whose "before" Restore goes back to.
    for entry in entries.iter().filter(|e| e.id >= id) {
        let fetching = FETCHING.contains(&entry.label.as_str());
        for change in &entry.refs {
            first
                .entry(change.name.as_str())
                .or_insert(fetching && change.before.is_none());
        }
    }
    for planned in &mut plan.refs {
        let fetched = planned.name.starts_with("refs/tags/")
            && first.get(planned.name.as_str()) == Some(&true);
        if fetched && planned.action == RefAction::Delete {
            planned.action = RefAction::Keep;
            planned.fetched = true;
        }
    }
}

/// The plan for `targets` from `current`, before the checks that need git
/// (blocks, pushed branches, subjects).
pub fn plan_changes(
    entry: u64,
    targets: &(BTreeMap<String, Option<String>>, BTreeMap<PathBuf, Head>),
    current: &RefSnapshot,
) -> RestorePlan {
    let (ref_targets, head_targets) = targets;
    let mut heads = Vec::new();
    for (path, to) in head_targets {
        // A worktree removed since is gone: nothing to check out there.
        let Some(from) = current.heads.get(path) else {
            continue;
        };
        if from != to {
            heads.push(PlannedHead {
                worktree: path.clone(),
                from: from.clone(),
                to: to.clone(),
            });
        }
    }
    // What each worktree has checked out once the heads changed.
    let mut final_heads = current.heads.clone();
    for head in &heads {
        final_heads.insert(head.worktree.clone(), head.to.clone());
    }
    let checked_out_at = |name: &str| {
        final_heads
            .iter()
            .find(|(_, h)| h.branch() == Some(name))
            .map(|(p, _)| p.clone())
    };
    let mut refs = Vec::new();
    for (name, to) in ref_targets {
        let from = current.refs.get(name).cloned();
        if &from == to {
            continue;
        }
        let worktree = checked_out_at(name);
        let action = match (&from, to) {
            (Some(_), Some(_)) => RefAction::Move,
            (None, Some(_)) => RefAction::Recreate,
            (Some(_), None) if worktree.is_some() => RefAction::Keep,
            (Some(_), None) => RefAction::Delete,
            (None, None) => continue,
        };
        refs.push(PlannedRef {
            name: name.clone(),
            action,
            from,
            to: to.clone(),
            worktree,
            pushed: false,
            fetched: false,
        });
    }
    RestorePlan {
        entry,
        refs,
        heads,
        block: None,
        subjects: BTreeMap::new(),
    }
}

// --- Capture -------------------------------------------------------------

/// One repository's log: its files and the captures running in it.
struct Family {
    files: LogFiles,
    in_flight: usize,
}

/// A write job being captured ([`OpLog::begin`]).
pub struct Capture {
    family: Arc<Mutex<Family>>,
    repo: PathBuf,
    label: String,
}

/// The operation logs of every repository gitbello writes to. Shared by the
/// job worker (capture) and the jobs that read the log and restore.
#[derive(Default)]
pub struct OpLog {
    /// By common git dir.
    families: Mutex<HashMap<PathBuf, Arc<Mutex<Family>>>>,
    /// Common git dir by worktree path, so a capture costs no extra git call.
    commons: Mutex<HashMap<PathBuf, PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl OpLog {
    pub fn new() -> Self {
        Self::default()
    }

    fn family(
        &self,
        backend: &dyn GitBackend,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Arc<Mutex<Family>>, GitError> {
        let known = lock(&self.commons).get(repo).cloned();
        let common = match known {
            Some(common) => common,
            None => {
                let paths = backend.repo_paths(repo, cancel)?;
                let common = if paths.common_dir.is_absolute() {
                    paths.common_dir
                } else {
                    repo.join(paths.common_dir)
                };
                lock(&self.commons).insert(repo.to_path_buf(), common.clone());
                common
            }
        };
        let mut families = lock(&self.families);
        let family = families.entry(common.clone()).or_insert_with(|| {
            Arc::new(Mutex::new(Family {
                files: LogFiles::new(&common),
                in_flight: 0,
            }))
        });
        Ok(Arc::clone(family))
    }

    /// Before captured job `label` (a write, or a fetch: [`captures_read`])
    /// runs in `repo`: records changes made since
    /// the last entry as an outside entry (unless another capture is
    /// running there, whose entry takes them). `None` when the job is not
    /// captured or the refs cannot be read; the job runs either way.
    pub fn begin(&self, backend: &dyn GitBackend, repo: &Path, label: &str) -> Option<Capture> {
        if !captures(label) {
            return None;
        }
        let cancel = CancelToken::new();
        let family = self.family(backend, repo, &cancel).ok()?;
        {
            let mut guard = lock(&family);
            if guard.in_flight == 0 {
                // A failed read only loses the outside entry.
                let _ = catch_up(&guard.files, backend, repo, &cancel);
            }
            guard.in_flight += 1;
        }
        Some(Capture {
            family,
            repo: repo.to_path_buf(),
            label: label.to_owned(),
        })
    }

    /// After a captured job, successful or not (a rebase stopped on a
    /// conflict has moved HEAD): records what moved. Returns the entry.
    pub fn finish(&self, backend: &dyn GitBackend, capture: Capture) -> Option<OpEntry> {
        let cancel = CancelToken::new();
        let mut guard = lock(&capture.family);
        guard.in_flight = guard.in_flight.saturating_sub(1);
        let snapshot = backend.ref_snapshot(&capture.repo, &cancel).ok()?;
        record(
            &guard.files,
            backend,
            &capture.repo,
            Some(&capture.repo),
            &capture.label,
            snapshot,
            &cancel,
        )
        .ok()
        .flatten()
    }

    /// Every entry of `repo`'s log, oldest first, after recording changes
    /// made outside gitbello since the last one.
    pub fn entries(
        &self,
        backend: &dyn GitBackend,
        repo: &Path,
        cancel: &CancelToken,
    ) -> Result<Vec<OpEntry>, GitError> {
        let family = self.family(backend, repo, cancel)?;
        let guard = lock(&family);
        if guard.in_flight == 0 {
            catch_up(&guard.files, backend, repo, cancel)?;
        }
        guard.files.entries()
    }

    /// What restoring `repo`'s refs to just before entry `id` would do.
    pub fn plan(
        &self,
        backend: &dyn GitBackend,
        repo: &Path,
        id: u64,
        cancel: &CancelToken,
    ) -> Result<RestorePlan, GitError> {
        let entries = self.entries(backend, repo, cancel)?;
        if !entries.iter().any(|e| e.id == id) {
            return Err(GitError::new(
                "restore",
                GitErrorKind::Stale,
                "that entry is no longer in the operation log",
            ));
        }
        let current = backend.ref_snapshot(repo, cancel)?;
        let mut plan = plan_changes(id, &targets(&entries, id), &current);
        keep_fetched_tags(&mut plan, &entries, id);
        check_plan(backend, repo, &current, &mut plan, cancel)?;
        for entry in entries.iter().filter(|e| e.id >= id) {
            for (oid, subject) in &entry.subjects {
                plan.subjects.insert(oid.clone(), subject.clone());
            }
        }
        let missing: Vec<String> = plan
            .refs
            .iter()
            .filter(|r| r.name.starts_with("refs/heads/"))
            .flat_map(|r| [r.from.clone(), r.to.clone()])
            .flatten()
            .filter(|oid| !plan.subjects.contains_key(oid))
            .collect();
        if !missing.is_empty() {
            if let Ok(found) = backend.commit_subjects(repo, &missing, cancel) {
                plan.subjects.extend(found);
            }
        }
        Ok(plan)
    }

    /// Restores `repo`'s refs to just before entry `expected.entry`, when
    /// that still does what `expected` (the plan the user confirmed) says.
    /// Run as a write job labelled [`RESTORE_JOB_LABEL`], so it is logged.
    pub fn restore(
        &self,
        backend: &dyn GitBackend,
        repo: &Path,
        expected: &RestorePlan,
        cancel: &CancelToken,
    ) -> Result<(), GitError> {
        let plan = self.plan(backend, repo, expected.entry, cancel)?;
        if !plan.same_changes(expected) {
            return Err(GitError::new(
                "restore",
                GitErrorKind::Stale,
                "branches moved since; review the restore again",
            ));
        }
        if let Some(block) = &plan.block {
            return Err(GitError::new(
                "restore",
                GitErrorKind::Stale,
                block_message(block),
            ));
        }
        apply(backend, repo, &plan, cancel)
    }
}

/// Whether untracked `path` is in the way of a checkout that changes
/// `changed`: the same path, a path under it (`path` stands where the
/// target has a folder) or a folder of it (the target has a file there).
fn in_the_way(path: &Path, changed: &BTreeSet<&PathBuf>) -> bool {
    path.ancestors()
        .filter(|a| !a.as_os_str().is_empty())
        .any(|a| changed.contains(&a.to_path_buf()))
        || changed.iter().any(|c| c.starts_with(path))
}

/// The reason a blocked restore gives.
pub fn block_message(block: &RestoreBlock) -> String {
    match block {
        RestoreBlock::Operation { worktree, .. } => format!(
            "finish or abort the operation in progress in {} first",
            worktree.display()
        ),
        RestoreBlock::Changes { worktree, paths } => format!(
            "local changes in {} to files the restore changes: {}",
            worktree.display(),
            paths
                .iter()
                .take(3)
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        RestoreBlock::Untracked { worktree, paths } => format!(
            "untracked files in {} would be overwritten: {}",
            worktree.display(),
            paths
                .iter()
                .take(3)
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        RestoreBlock::CheckedOut { worktree, branch } => format!(
            "{} is checked out in {}",
            branch.strip_prefix("refs/heads/").unwrap_or(branch),
            worktree.display()
        ),
    }
}

/// Records the difference between the last recorded state and a fresh
/// snapshot as an outside entry.
fn catch_up(
    files: &LogFiles,
    backend: &dyn GitBackend,
    repo: &Path,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let snapshot = backend.ref_snapshot(repo, cancel)?;
    record(files, backend, repo, None, OUTSIDE_LABEL, snapshot, cancel).map(drop)
}

/// Writes an entry for what moved between the last recorded state and
/// `now` (none when nothing did, or before the first state), then `now` as
/// the state. git runs in `repo`; `worktree` is where the operation ran
/// (`None` for outside changes).
fn record(
    files: &LogFiles,
    backend: &dyn GitBackend,
    repo: &Path,
    worktree: Option<&Path>,
    label: &str,
    snapshot: RefSnapshot,
    cancel: &CancelToken,
) -> Result<Option<OpEntry>, GitError> {
    let Some((last, next_id)) = files.state()? else {
        files.write_state(&snapshot, 1)?;
        return Ok(None);
    };
    if last == snapshot {
        return Ok(None);
    }
    let (refs, heads) = diff(&last, &snapshot);
    if !meaningful(&refs, &heads) {
        files.write_state(&snapshot, next_id)?;
        return Ok(None);
    }
    let mut entry = OpEntry {
        id: next_id,
        time: now(),
        label: label.to_owned(),
        worktree: worktree.map(Path::to_path_buf).unwrap_or_default(),
        refs,
        heads,
        subjects: BTreeMap::new(),
    };
    // Keep alive what nothing points at any more.
    let pointed: BTreeSet<&String> = snapshot
        .refs
        .values()
        .chain(snapshot.heads.values().filter_map(|h| match h {
            Head::Detached(oid) => Some(oid),
            Head::Branch(_) => None,
        }))
        .collect();
    let dropped: BTreeSet<String> = entry
        .before_oids()
        .filter(|oid| !pointed.contains(&(*oid).to_owned()))
        .map(str::to_owned)
        .collect();
    if !dropped.is_empty() {
        let updates: Vec<RefUpdate> = dropped
            .iter()
            .map(|oid| RefUpdate::Set {
                name: format!("{KEEP_PREFIX}{oid}"),
                to: oid.clone(),
                from: None,
            })
            .collect();
        backend.update_refs(repo, &updates, "gitbello: operation log", cancel)?;
    }
    // Branches and detached HEADs name commits (a tag may name anything,
    // which `log --no-walk` refuses).
    let oids: Vec<String> = entry
        .refs
        .iter()
        .filter(|c| c.name.starts_with("refs/heads/"))
        .flat_map(|c| [c.before.clone(), c.after.clone()])
        .chain(entry.heads.iter().flat_map(|c| {
            [&c.before, &c.after].map(|h| match h {
                Some(Head::Detached(oid)) => Some(oid.clone()),
                _ => None,
            })
        }))
        .flatten()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if let Ok(subjects) = backend.commit_subjects(repo, &oids, cancel) {
        entry.subjects = subjects.into_iter().collect();
    }
    files.append(&entry)?;
    files.write_state(&snapshot, next_id + 1)?;
    prune(files, backend, repo, cancel)?;
    Ok(Some(entry))
}

/// Drops entries past retention once there are [`PRUNE_SLACK`] of them,
/// and the keep refs only they needed.
fn prune(
    files: &LogFiles,
    backend: &dyn GitBackend,
    repo: &Path,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let entries = files.entries()?;
    let first = retained(&entries, now());
    if first < PRUNE_SLACK {
        return Ok(());
    }
    let kept = &entries[first..];
    files.rewrite(kept)?;
    let needed: BTreeSet<&str> = kept.iter().flat_map(OpEntry::before_oids).collect();
    let stale: Vec<RefUpdate> = backend
        .list_refs(repo, KEEP_PREFIX, cancel)?
        .into_iter()
        .filter(|(_, oid)| !needed.contains(oid.as_str()))
        .map(|(name, oid)| RefUpdate::Delete { name, from: oid })
        .collect();
    if !stale.is_empty() {
        backend.update_refs(repo, &stale, "gitbello: operation log", cancel)?;
    }
    Ok(())
}

/// One change of `git update-ref --stdin` (all applied or none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefUpdate {
    /// Points `name` at `to`; with `from`, only while it points there.
    Set {
        name: String,
        to: String,
        from: Option<String>,
    },
    /// Creates `name`, failing if it exists.
    Create { name: String, to: String },
    /// Deletes `name` while it points at `from`.
    Delete { name: String, from: String },
}

/// Fills in what needs git: operations in progress and local changes in
/// the worktrees the restore checks out or resets, and pushed branches.
fn check_plan(
    backend: &dyn GitBackend,
    repo: &Path,
    current: &RefSnapshot,
    plan: &mut RestorePlan,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    // Each worktree the restore touches: from which commit to which.
    let mut moves: BTreeMap<PathBuf, (Option<String>, Option<String>)> = BTreeMap::new();
    let target_of = |name: &str| -> Option<String> {
        plan.refs
            .iter()
            .find(|r| r.name == name && r.action != RefAction::Keep)
            .map_or_else(|| current.refs.get(name).cloned(), |r| r.to.clone())
    };
    for head in &plan.heads {
        let to = match &head.to {
            Head::Branch(name) => target_of(name),
            Head::Detached(oid) => Some(oid.clone()),
        };
        moves.insert(head.worktree.clone(), (current.head_oid(&head.from), to));
        if let Head::Branch(name) = &head.to {
            let elsewhere = current.checked_out(name).filter(|p| *p != head.worktree);
            let still = elsewhere.is_some_and(|p| {
                !plan
                    .heads
                    .iter()
                    .any(|h| h.worktree == p && h.to.branch() != Some(name))
            });
            if let (true, Some(path)) = (still, elsewhere) {
                plan.block = Some(RestoreBlock::CheckedOut {
                    worktree: path.to_path_buf(),
                    branch: name.clone(),
                });
                return Ok(());
            }
        }
    }
    for planned in &plan.refs {
        if planned.action != RefAction::Move {
            continue;
        }
        let Some(path) = &planned.worktree else {
            continue;
        };
        if !moves.contains_key(path) {
            moves.insert(path.clone(), (planned.from.clone(), planned.to.clone()));
        }
    }
    for (path, (from, to)) in &moves {
        if let Some(operation) = backend.operation(path, cancel)? {
            plan.block = Some(RestoreBlock::Operation {
                worktree: path.clone(),
                operation,
            });
            return Ok(());
        }
        let (Some(from), Some(to)) = (from, to) else {
            continue;
        };
        if from == to {
            continue;
        }
        let changed = backend.changed_paths(path, from, to, cancel)?;
        if changed.is_empty() {
            continue;
        }
        let status = backend.status(path, cancel)?;
        let changed: BTreeSet<&PathBuf> = changed.iter().collect();
        let clashing: Vec<PathBuf> = status
            .changes
            .iter()
            .filter(|c| {
                matches!(
                    c.state,
                    crate::repo::FileState::Tracked { .. } | crate::repo::FileState::Unmerged(_)
                )
            })
            .filter(|c| {
                changed.contains(&c.path)
                    || c.original_path
                        .as_ref()
                        .is_some_and(|p| changed.contains(p))
            })
            .map(|c| c.path.clone())
            .collect();
        if !clashing.is_empty() {
            plan.block = Some(RestoreBlock::Changes {
                worktree: path.clone(),
                paths: clashing,
            });
            return Ok(());
        }
        // git stops at these after the first refs moved, so they block up
        // front. Ignored files are expendable to git and not checked.
        let untracked: Vec<PathBuf> = status
            .changes
            .iter()
            .filter(|c| matches!(c.state, crate::repo::FileState::Untracked))
            .map(|c| &c.path)
            .filter(|p| in_the_way(p, &changed))
            .cloned()
            .collect();
        if !untracked.is_empty() {
            plan.block = Some(RestoreBlock::Untracked {
                worktree: path.clone(),
                paths: untracked,
            });
            return Ok(());
        }
    }
    // Branches whose upstream the restore leaves behind.
    let upstreams: HashMap<String, String> = backend
        .refs(repo, cancel)?
        .into_iter()
        .filter_map(|r| Some((r.name, r.upstream?)))
        .collect();
    for planned in &mut plan.refs {
        let (Some(upstream), Some(from)) = (upstreams.get(&planned.name), &planned.from) else {
            continue;
        };
        if !matches!(planned.action, RefAction::Move | RefAction::Delete) {
            continue;
        }
        let Some(tip) = backend.resolve(repo, upstream, cancel)? else {
            continue;
        };
        let lost = match &planned.to {
            Some(to) => backend.count_commits(repo, std::slice::from_ref(to), &tip, cancel)?,
            None => 0,
        };
        let had = backend.count_commits(repo, std::slice::from_ref(from), &tip, cancel)?;
        planned.pushed = lost > 0 && had == 0;
    }
    Ok(())
}

/// Carries out a checked plan: refs nobody has checked out first (all or
/// none), then the checkouts, then the branches that were checked out.
fn apply(
    backend: &dyn GitBackend,
    repo: &Path,
    plan: &RestorePlan,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let message = "gitbello: restore";
    let leaving: BTreeSet<&Path> = plan.heads.iter().map(|h| h.worktree.as_path()).collect();
    let mut first = Vec::new();
    let mut later = Vec::new();
    let mut resets = Vec::new();
    for planned in &plan.refs {
        let update = match (planned.action, &planned.from, &planned.to) {
            (RefAction::Move, Some(from), Some(to)) => RefUpdate::Set {
                name: planned.name.clone(),
                to: to.clone(),
                from: Some(from.clone()),
            },
            (RefAction::Recreate, _, Some(to)) => RefUpdate::Create {
                name: planned.name.clone(),
                to: to.clone(),
            },
            (RefAction::Delete, Some(from), _) => RefUpdate::Delete {
                name: planned.name.clone(),
                from: from.clone(),
            },
            _ => continue,
        };
        // Checked out where it stays checked out: moved there, keeping
        // local changes and the index (`GitBackend::reset_keep`).
        let current = plan
            .heads
            .iter()
            .find(|h| h.from.branch() == Some(planned.name.as_str()));
        match (&planned.worktree, current) {
            (Some(path), _) if !leaving.contains(path.as_path()) => {
                if let Some(to) = &planned.to {
                    resets.push((path.clone(), to.clone()));
                }
            }
            // Checked out now, by a worktree that checks out something else.
            (_, Some(_)) => later.push(update),
            _ => first.push(update),
        }
    }
    let updates = |updates: &[RefUpdate]| -> Result<(), GitError> {
        if updates.is_empty() {
            return Ok(());
        }
        backend.update_refs(repo, updates, message, cancel)
    };
    updates(&first)?;
    for head in &plan.heads {
        backend.restore_checkout(&head.worktree, &head.to, cancel)?;
    }
    updates(&later)?;
    for (path, to) in &resets {
        backend.reset_keep(path, to, cancel)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(refs: &[(&str, &str)], heads: &[(&str, Head)]) -> RefSnapshot {
        RefSnapshot {
            refs: refs
                .iter()
                .map(|(n, o)| ((*n).to_owned(), (*o).to_owned()))
                .collect(),
            heads: heads
                .iter()
                .map(|(p, h)| (PathBuf::from(p), h.clone()))
                .collect(),
        }
    }

    fn branch(name: &str) -> Head {
        Head::Branch(format!("refs/heads/{name}"))
    }

    fn entry(id: u64, before: &RefSnapshot, after: &RefSnapshot) -> OpEntry {
        let (refs, heads) = diff(before, after);
        OpEntry {
            id,
            time: 1_700_000_000,
            label: "commit".into(),
            worktree: PathBuf::from("/w"),
            refs,
            heads,
            subjects: BTreeMap::new(),
        }
    }

    #[test]
    fn parses_ref_lines() {
        let refs = parse_ref_lines("aaa refs/heads/main\r\nbbb refs/tags/v1\n\nbad\n");
        assert_eq!(refs.len(), 2);
        assert_eq!(refs["refs/heads/main"], "aaa");
        assert_eq!(refs["refs/tags/v1"], "bbb");
    }

    #[test]
    fn diffs_refs_and_heads() {
        let a = snap(
            &[("refs/heads/main", "1"), ("refs/heads/old", "2")],
            &[("/w", branch("main"))],
        );
        let b = snap(
            &[("refs/heads/main", "3"), ("refs/tags/v1", "4")],
            &[("/w", Head::Detached("3".into())), ("/x", branch("main"))],
        );
        let (refs, heads) = diff(&a, &b);
        assert_eq!(
            refs,
            vec![
                RefChange {
                    name: "refs/heads/main".into(),
                    before: Some("1".into()),
                    after: Some("3".into())
                },
                RefChange {
                    name: "refs/heads/old".into(),
                    before: Some("2".into()),
                    after: None
                },
                RefChange {
                    name: "refs/tags/v1".into(),
                    before: None,
                    after: Some("4".into())
                },
            ]
        );
        assert_eq!(heads.len(), 2);
        assert!(meaningful(&refs, &heads));
        // A worktree added alone is not an operation.
        let c = snap(&[], &[("/x", branch("main"))]);
        let (refs, heads) = diff(&RefSnapshot::default(), &c);
        assert!(!meaningful(&refs, &heads));
    }

    #[test]
    fn encodes_and_parses_entries_with_odd_text() {
        let mut e = entry(
            7,
            &snap(&[("refs/heads/a", "1")], &[("/w", branch("a"))]),
            &snap(
                &[("refs/heads/b", "2")],
                &[("/w", Head::Detached("2".into()))],
            ),
        );
        e.label = "edit\thistory".into();
        e.worktree = PathBuf::from("C:\\work\\tab\there");
        e.subjects.insert("2".into(), "Fix \\n\nthings".into());
        let mut text = encode_entry(&e);
        // A second entry cut short is skipped.
        text.push_str("E\t8\t1\tcommit\t/w\nR\t-\t1\trefs/heads/c\n");
        assert_eq!(parse_entries(&text), vec![e]);
    }

    #[test]
    fn encodes_and_parses_state() {
        let s = snap(
            &[("refs/heads/main", "1"), ("refs/tags/v1", "2")],
            &[
                ("/w one", branch("main")),
                ("/x", Head::Detached("2".into())),
            ],
        );
        assert_eq!(parse_state(&encode_state(&s, 42)), (s, 42));
    }

    #[test]
    fn retains_the_newest_or_the_recent() {
        let now = 1_000_000_000;
        let day = 24 * 3600;
        let old = |id| OpEntry {
            id,
            time: now - 100 * day,
            label: "commit".into(),
            worktree: PathBuf::new(),
            refs: Vec::new(),
            heads: Vec::new(),
            subjects: BTreeMap::new(),
        };
        let entries: Vec<OpEntry> = (0..250).map(old).collect();
        assert_eq!(retained(&entries, now), 50);
        let mut recent = entries.clone();
        for e in recent.iter_mut().skip(10) {
            e.time = now - day;
        }
        // Every recent entry is kept, even past the count.
        assert_eq!(retained(&recent, now), 10);
        assert_eq!(retained(&entries[..100], now), 0);
    }

    #[test]
    fn plans_back_to_before_an_entry() {
        let s0 = snap(
            &[("refs/heads/main", "1"), ("refs/heads/spike", "5")],
            &[("/w", branch("main")), ("/x", branch("topic-x"))],
        );
        // 1: commit on main; 2: delete spike, create topic; 3: checkout topic.
        let mut s1 = s0.clone();
        s1.refs.insert("refs/heads/main".into(), "2".into());
        let mut s2 = s1.clone();
        s2.refs.remove("refs/heads/spike");
        s2.refs.insert("refs/heads/topic".into(), "2".into());
        let mut s3 = s2.clone();
        s3.heads.insert("/w".into(), branch("topic"));
        let entries = vec![entry(1, &s0, &s1), entry(2, &s1, &s2), entry(3, &s2, &s3)];

        let plan = plan_changes(1, &targets(&entries, 1), &s3);
        assert_eq!(
            plan.heads,
            vec![PlannedHead {
                worktree: "/w".into(),
                from: branch("topic"),
                to: branch("main"),
            }]
        );
        let actions: Vec<(&str, RefAction)> = plan
            .refs
            .iter()
            .map(|r| (r.name.as_str(), r.action))
            .collect();
        assert_eq!(
            actions,
            vec![
                ("refs/heads/main", RefAction::Move),
                ("refs/heads/spike", RefAction::Recreate),
                ("refs/heads/topic", RefAction::Delete),
            ]
        );
        // main stays checked out in /w after the checkout: it moves there.
        assert_eq!(plan.refs[0].worktree, Some(PathBuf::from("/w")));

        // Back to before 3 only: just the checkout.
        let plan = plan_changes(3, &targets(&entries, 3), &s3);
        assert!(plan.refs.is_empty());
        assert_eq!(plan.heads.len(), 1);
    }

    #[test]
    fn keeps_a_branch_a_worktree_has_checked_out() {
        let s0 = snap(&[("refs/heads/main", "1")], &[("/w", branch("main"))]);
        let mut s1 = s0.clone();
        s1.refs.insert("refs/heads/task".into(), "1".into());
        s1.heads.insert("/t".into(), branch("task"));
        let entries = vec![entry(1, &s0, &s1)];
        let plan = plan_changes(1, &targets(&entries, 1), &s1);
        assert_eq!(plan.refs.len(), 1);
        assert_eq!(plan.refs[0].action, RefAction::Keep);
        assert_eq!(plan.refs[0].worktree, Some(PathBuf::from("/t")));
        // The new worktree's HEAD is left alone.
        assert!(plan.heads.is_empty());
        assert!(plan.is_empty());
    }

    #[test]
    fn captures_ref_moving_writes_only() {
        assert!(captures("commit"));
        assert!(captures("rebase"));
        assert!(captures(RESTORE_JOB_LABEL));
        assert!(captures("some new write"));
        assert!(!captures("stage"));
        assert!(!captures("push"));
    }
}
