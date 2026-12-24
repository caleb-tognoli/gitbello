//! The repository library (ARCHITECTURE §3.8, D13): every repository the user added,
//! with its display name, pin and last-opened time, as a TOML file in the
//! app's data dir. Keys this version does not know are kept and written back.
//!
//! Entries are repositories, never linked worktrees or subfolders: see
//! [`library_root`]. Paths are stored normalised and compare by [`path_key`],
//! so `C:\a` and `C:/a/` are one entry.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use toml::{Table, Value};

use crate::backend::GitBackend;
use crate::config::ConfigError;
use crate::folded::FoldGroup;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::repo::{FileState, Head, RepoPaths, Worktree};
use crate::runtime::normalize;
use crate::sidebar::Badge;
use crate::ssh::{self, ConnectError, Host, HostConfig, Location};
use crate::worktree_setup::WorktreeSetup;

/// File name inside the data dir.
pub const FILE_NAME: &str = "library.toml";

/// Removals remembered for undo.
pub const MAX_UNDO: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct RepoEntry {
    pub path: PathBuf,
    /// Shown instead of the folder name; never renames the folder.
    pub display_name: Option<String>,
    pub pinned: bool,
    /// Unix seconds.
    pub added_at: i64,
    /// Unix seconds; `None` until it is opened (scanned repositories).
    pub last_opened_at: Option<i64>,
    /// The repository's first root commit, once read, to tell whether a
    /// new location holds the same repository.
    pub root_commit: Option<String>,
    /// What new worktrees of this repository get (UX.md New task).
    pub setup: WorktreeSetup,
    /// Every commit made here gets your `Signed-off-by` line (Sign off).
    pub sign_off: bool,
    /// This repository's own Folded files groups (docs/FOLDED_FILES.md).
    pub folded: Vec<FoldGroup>,
    /// Global Folded files groups switched off in this repository.
    pub folded_global_off: Vec<String>,
    /// The Generated group (files marked `linguist-generated`) switched
    /// off in this repository.
    pub folded_generated_off: bool,
    extra: Table,
}

impl RepoEntry {
    pub fn new(path: &Path, now: i64) -> Self {
        Self {
            path: path.to_path_buf(),
            display_name: None,
            pinned: false,
            added_at: now,
            last_opened_at: None,
            root_commit: None,
            setup: WorktreeSetup::default(),
            sign_off: false,
            folded: Vec::new(),
            folded_global_off: Vec::new(),
            folded_generated_off: false,
            extra: Table::new(),
        }
    }

    /// The display name, or the folder name.
    pub fn name(&self) -> String {
        if let Some(name) = &self.display_name {
            return name.clone();
        }
        folder_name(&self.path)
    }

    fn parse(value: Value) -> Option<Self> {
        let Value::Table(mut table) = value else {
            return None;
        };
        let path = match table.remove("path") {
            // Shares were once saved as `\\?\UNC\…`.
            Some(Value::String(path)) if !path.is_empty() => {
                PathBuf::from(without_verbatim(&path).unwrap_or(path))
            }
            _ => return None,
        };
        let text = |table: &mut Table, key: &str| match table.remove(key) {
            Some(Value::String(s)) if !s.is_empty() => Some(s),
            _ => None,
        };
        let display_name = text(&mut table, "name");
        let root_commit = text(&mut table, "root_commit");
        let pinned = matches!(table.remove("pinned"), Some(Value::Boolean(true)));
        let added_at = table
            .remove("added")
            .and_then(|v| v.as_integer())
            .unwrap_or(0);
        let last_opened_at = table.remove("opened").and_then(|v| v.as_integer());
        let setup = match table.remove("setup") {
            Some(Value::Table(mut setup)) => {
                let copy: Vec<String> = match setup.remove("copy") {
                    Some(Value::Array(items)) => items
                        .into_iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect(),
                    _ => Vec::new(),
                };
                let command = text(&mut setup, "command").unwrap_or_default();
                WorktreeSetup::cleaned(&copy, &command)
            }
            _ => WorktreeSetup::default(),
        };
        let sign_off = matches!(table.remove("sign_off"), Some(Value::Boolean(true)));
        let folded = crate::folded::parse_groups(table.remove("folded"));
        let folded_global_off = match table.remove("folded_global_off") {
            Some(Value::Array(items)) => items
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        };
        let folded_generated_off = matches!(
            table.remove("folded_generated_off"),
            Some(Value::Boolean(true))
        );
        Some(Self {
            path,
            display_name,
            pinned,
            added_at,
            last_opened_at,
            root_commit,
            setup,
            sign_off,
            folded,
            folded_global_off,
            folded_generated_off,
            extra: table,
        })
    }

    fn to_value(&self) -> Value {
        let mut table = Table::new();
        table.insert(
            "path".into(),
            Value::String(self.path.to_string_lossy().into_owned()),
        );
        if let Some(name) = &self.display_name {
            table.insert("name".into(), Value::String(name.clone()));
        }
        if self.pinned {
            table.insert("pinned".into(), Value::Boolean(true));
        }
        table.insert("added".into(), Value::Integer(self.added_at));
        if let Some(opened) = self.last_opened_at {
            table.insert("opened".into(), Value::Integer(opened));
        }
        if let Some(root) = &self.root_commit {
            table.insert("root_commit".into(), Value::String(root.clone()));
        }
        if self.sign_off {
            table.insert("sign_off".into(), Value::Boolean(true));
        }
        if !self.setup.is_empty() {
            let mut setup = Table::new();
            if !self.setup.copy.is_empty() {
                let copy = self.setup.copy.iter().cloned().map(Value::String);
                setup.insert("copy".into(), Value::Array(copy.collect()));
            }
            if !self.setup.command.is_empty() {
                setup.insert("command".into(), Value::String(self.setup.command.clone()));
            }
            table.insert("setup".into(), Value::Table(setup));
        }
        if !self.folded.is_empty() {
            table.insert("folded".into(), crate::folded::groups_value(&self.folded));
        }
        if !self.folded_global_off.is_empty() {
            let off = self.folded_global_off.iter().cloned().map(Value::String);
            table.insert("folded_global_off".into(), Value::Array(off.collect()));
        }
        if self.folded_generated_off {
            table.insert("folded_generated_off".into(), Value::Boolean(true));
        }
        for (key, value) in &self.extra {
            table.entry(key.clone()).or_insert_with(|| value.clone());
        }
        Value::Table(table)
    }
}

/// What the library keeps for an SSH host (`[hosts."<key>"]`, keyed by
/// [`Host::key`]).
#[derive(Debug, Clone, Default, PartialEq)]
struct HostEntry {
    config: HostConfig,
    /// The folder last cloned into there.
    clone_folder: Option<String>,
    extra: Table,
}

#[derive(Debug, Default)]
pub struct RepoLibrary {
    /// `None` keeps the library in memory only.
    path: Option<PathBuf>,
    entries: Vec<RepoEntry>,
    /// Per-host settings, by [`Host::key`].
    hosts: BTreeMap<String, HostEntry>,
    /// Top-level keys this version does not know.
    extra: Table,
    /// Removals, newest last: the entries of each with their index at the
    /// time.
    removed: Vec<Vec<(usize, RepoEntry)>>,
}

impl RepoLibrary {
    /// Loads `path`. A missing file imports `known` (the config's old recent
    /// list, most recent first) and saves it. A broken file gives an empty
    /// library; it is kept as `<name>.broken` and its error returned, so the
    /// next save does not lose it silently.
    pub fn load(path: Option<PathBuf>, known: &[PathBuf]) -> (Self, Option<ConfigError>) {
        let mut library = Self {
            path: path.clone(),
            ..Self::default()
        };
        let Some(path) = path else {
            library.import(known, now());
            return (library, None);
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                library.import(known, now());
                let error = if library.entries.is_empty() {
                    None
                } else {
                    library.save().err()
                };
                return (library, error);
            }
            Err(source) => return (library, Some(ConfigError::Read { path, source })),
        };
        match parse(&text) {
            Ok((entries, mut extra)) => {
                library.entries = entries;
                library.hosts = parse_hosts(extra.remove("hosts"));
                library.extra = extra;
                library.apply_hosts();
                (library, None)
            }
            Err(error) => {
                let _ = fs::rename(&path, path.with_extension("toml.broken"));
                (library, Some(error))
            }
        }
    }

    /// `host`'s settings as the library keeps them (the defaults when
    /// none are kept).
    pub fn host_config(&self, host: &Host) -> HostConfig {
        self.hosts
            .get(&host.key())
            .map(|h| h.config)
            .unwrap_or_default()
    }

    /// Sets whether ssh forwards the local agent to `host`; the pool takes
    /// it at once (its open sessions reconnect). Returns whether it changed.
    pub fn set_forward_agent(&mut self, host: &Host, forward: bool) -> bool {
        let entry = self.hosts.entry(host.key()).or_default();
        if entry.config.forward_agent == forward {
            return false;
        }
        entry.config.forward_agent = forward;
        ssh::configure_host(host, entry.config);
        true
    }

    /// The folder last cloned into on `host` (a host path).
    pub fn clone_folder(&self, host: &Host) -> Option<&str> {
        self.hosts.get(&host.key())?.clone_folder.as_deref()
    }

    /// Keeps `folder` as the one last cloned into on `host`. Returns whether
    /// it changed.
    pub fn set_clone_folder(&mut self, host: &Host, folder: &str) -> bool {
        let entry = self.hosts.entry(host.key()).or_default();
        if entry.clone_folder.as_deref() == Some(folder) {
            return false;
        }
        entry.clone_folder = Some(folder.to_owned());
        true
    }

    /// Hands every kept host's settings to the ssh pool.
    fn apply_hosts(&self) {
        for (key, entry) in &self.hosts {
            if let Some(host) = Host::parse(key) {
                ssh::configure_host(&host, entry.config);
            }
        }
    }

    /// Entries in the order they were added.
    pub fn entries(&self) -> &[RepoEntry] {
        &self.entries
    }

    pub fn get(&self, path: &Path) -> Option<&RepoEntry> {
        self.index(path).map(|i| &self.entries[i])
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.index(path).is_some()
    }

    /// Opened entries, most recently opened first (at most `count`).
    pub fn recent(&self, count: usize) -> Vec<&RepoEntry> {
        let mut opened: Vec<&RepoEntry> = self
            .entries
            .iter()
            .filter(|e| e.last_opened_at.is_some())
            .collect();
        opened.sort_by_key(|e| std::cmp::Reverse(e.last_opened_at));
        opened.truncate(count);
        opened
    }

    /// Adds `path` unless it is there. Returns whether it was added.
    pub fn add(&mut self, path: &Path, now: i64) -> bool {
        if self.contains(path) {
            return false;
        }
        self.entries.push(RepoEntry::new(&normalize(path), now));
        true
    }

    /// Adds `path` if needed and marks it opened now.
    pub fn touch(&mut self, path: &Path, now: i64) {
        self.add(path, now);
        if let Some(i) = self.index(path) {
            self.entries[i].last_opened_at = Some(now);
        }
    }

    /// Removes `path`; [`RepoLibrary::undo_remove`] brings it back.
    pub fn remove(&mut self, path: &Path) -> bool {
        self.remove_all(&[path.to_path_buf()]) > 0
    }

    /// Removes every entry of `paths` as one removal: one
    /// [`RepoLibrary::undo_remove`] brings them all back. Returns how many
    /// were there.
    pub fn remove_all(&mut self, paths: &[PathBuf]) -> usize {
        let mut group = Vec::new();
        for path in paths {
            if let Some(i) = self.index(path) {
                group.push((i, self.entries.remove(i)));
            }
        }
        let count = group.len();
        if count > 0 {
            self.removed.push(group);
            if self.removed.len() > MAX_UNDO {
                self.removed.remove(0);
            }
        }
        count
    }

    pub fn can_undo_remove(&self) -> bool {
        !self.removed.is_empty()
    }

    /// Puts the entries of the last removal back where they were. Returns
    /// the path of the first, or `None` when there is nothing to undo (or
    /// all of them were added again since).
    pub fn undo_remove(&mut self) -> Option<PathBuf> {
        let mut first = None;
        for (i, entry) in self.removed.pop()?.into_iter().rev() {
            if !self.contains(&entry.path) {
                first = Some(entry.path.clone());
                self.entries.insert(i.min(self.entries.len()), entry);
            }
        }
        first
    }

    /// Sets (or with an empty `name`, clears) the display name.
    pub fn rename(&mut self, path: &Path, name: &str) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        let name = name.trim();
        self.entries[i].display_name =
            (!name.is_empty() && name != folder_name(&self.entries[i].path)).then(|| name.into());
        true
    }

    pub fn set_pinned(&mut self, path: &Path, pinned: bool) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        self.entries[i].pinned = pinned;
        true
    }

    /// Sets what new worktrees of `path` get. Returns whether it changed.
    pub fn set_setup(&mut self, path: &Path, setup: WorktreeSetup) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        if self.entries[i].setup == setup {
            return false;
        }
        self.entries[i].setup = setup;
        true
    }

    /// Sets whether commits made in `path` are signed off. Returns whether
    /// it changed.
    pub fn set_sign_off(&mut self, path: &Path, on: bool) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        if self.entries[i].sign_off == on {
            return false;
        }
        self.entries[i].sign_off = on;
        true
    }

    /// Sets `path`'s own Folded files groups and the global ones switched off
    /// there. Returns whether it changed.
    pub fn set_folded(
        &mut self,
        path: &Path,
        groups: Vec<FoldGroup>,
        global_off: Vec<String>,
    ) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        let entry = &mut self.entries[i];
        if entry.folded == groups && entry.folded_global_off == global_off {
            return false;
        }
        entry.folded = groups;
        entry.folded_global_off = global_off;
        true
    }

    /// Switches the Generated group off (or back on) in `path`. Returns
    /// whether it changed.
    pub fn set_folded_generated_off(&mut self, path: &Path, off: bool) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        if self.entries[i].folded_generated_off == off {
            return false;
        }
        self.entries[i].folded_generated_off = off;
        true
    }

    /// Records the root commit read for `path`. Returns whether it changed.
    pub fn set_root_commit(&mut self, path: &Path, root: &str) -> bool {
        let Some(i) = self.index(path) else {
            return false;
        };
        if self.entries[i].root_commit.as_deref() == Some(root) {
            return false;
        }
        self.entries[i].root_commit = Some(root.to_owned());
        true
    }

    /// Moves the entry of `old` to `new`, keeping its name, pin and times. An
    /// entry already at `new` is merged into it (the later opening wins).
    pub fn relocate(&mut self, old: &Path, new: &Path) -> bool {
        let Some(i) = self.index(old) else {
            return false;
        };
        let new = normalize(new);
        if path_key(old) == path_key(&new) {
            self.entries[i].path = new;
            return true;
        }
        let mut entry = self.entries.remove(i);
        if let Some(j) = self.index(&new) {
            let other = self.entries.remove(j);
            entry.last_opened_at = entry.last_opened_at.max(other.last_opened_at);
            entry.added_at = entry.added_at.min(other.added_at);
            entry.pinned |= other.pinned;
            entry.sign_off |= other.sign_off;
            entry.display_name = entry.display_name.or(other.display_name);
            if entry.setup.is_empty() {
                entry.setup = other.setup;
            }
            if entry.folded.is_empty()
                && entry.folded_global_off.is_empty()
                && !entry.folded_generated_off
            {
                entry.folded = other.folded;
                entry.folded_global_off = other.folded_global_off;
                entry.folded_generated_off = other.folded_generated_off;
            }
        }
        entry.path = new;
        // A different repository's root commit is read again.
        entry.root_commit = None;
        let at = i.min(self.entries.len());
        self.entries.insert(at, entry);
        true
    }

    /// Writes the file (atomically: a temporary file, then a rename).
    pub fn save(&self) -> Result<(), ConfigError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let write_err = |source| ConfigError::Write {
            path: path.clone(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(write_err)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, self.to_toml()).map_err(write_err)?;
        fs::rename(&tmp, path).map_err(write_err)
    }

    fn to_toml(&self) -> String {
        let mut table = Table::new();
        table.insert(
            "repo".into(),
            Value::Array(self.entries.iter().map(RepoEntry::to_value).collect()),
        );
        let mut hosts = Table::new();
        for (key, entry) in &self.hosts {
            let mut table = entry.extra.clone();
            table.insert(
                "forward_agent".into(),
                Value::Boolean(entry.config.forward_agent),
            );
            if let Some(folder) = &entry.clone_folder {
                table.insert("clone_folder".into(), Value::String(folder.clone()));
            }
            hosts.insert(key.clone(), Value::Table(table));
        }
        if !hosts.is_empty() {
            table.insert("hosts".into(), Value::Table(hosts));
        }
        for (key, value) in &self.extra {
            table.entry(key.clone()).or_insert_with(|| value.clone());
        }
        table.to_string()
    }

    fn import(&mut self, known: &[PathBuf], now: i64) {
        // Most recent first: older entries get earlier times.
        for (age, path) in (0i64..).zip(known) {
            if self.add(path, now) {
                self.touch(path, now - age);
            }
        }
    }

    fn index(&self, path: &Path) -> Option<usize> {
        let key = path_key(&normalize(path));
        self.entries.iter().position(|e| path_key(&e.path) == key)
    }
}

/// The `[hosts]` table: host keys that do not parse are dropped.
fn parse_hosts(value: Option<Value>) -> BTreeMap<String, HostEntry> {
    let Some(Value::Table(table)) = value else {
        return BTreeMap::new();
    };
    table
        .into_iter()
        .filter_map(|(key, value)| {
            let host = Host::parse(&key)?;
            let Value::Table(mut extra) = value else {
                return None;
            };
            let forward_agent = matches!(extra.remove("forward_agent"), Some(Value::Boolean(true)));
            let clone_folder = match extra.remove("clone_folder") {
                Some(Value::String(folder)) if !folder.trim().is_empty() => Some(folder),
                _ => None,
            };
            Some((
                host.key(),
                HostEntry {
                    config: HostConfig { forward_agent },
                    clone_folder,
                    extra,
                },
            ))
        })
        .collect()
}

fn parse(text: &str) -> Result<(Vec<RepoEntry>, Table), ConfigError> {
    let mut table: Table = text
        .parse()
        .map_err(|err: toml::de::Error| ConfigError::Syntax(err.to_string()))?;
    let entries = match table.remove("repo") {
        None => Vec::new(),
        Some(Value::Array(items)) => items.into_iter().filter_map(RepoEntry::parse).collect(),
        Some(_) => {
            return Err(ConfigError::Invalid {
                key: "repo",
                expected: "an array of tables",
            })
        }
    };
    Ok((entries, table))
}

/// The folder a repository is listed under: the main worktree of a linked
/// worktree, the repository itself otherwise (a bare repository's own
/// folder, a submodule's worktree).
pub fn library_root(toplevel: &Path, paths: &RepoPaths) -> PathBuf {
    if paths.bare {
        return paths.common_dir.clone();
    }
    if paths.git_dir == paths.common_dir {
        return toplevel.to_path_buf();
    }
    // A linked worktree: the common dir is `<main>/.git`, or a bare
    // repository that the worktree belongs to.
    if paths.common_dir.file_name().is_some_and(|n| n == ".git") {
        if let Some(main) = paths.common_dir.parent() {
            return main.to_path_buf();
        }
    }
    paths.common_dir.clone()
}

/// What Home shows of a repository without a tab (UX.md Home): read with
/// [`read_summary`], never fetched or watched.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepoSummary {
    /// The folder is gone.
    pub missing: bool,
    /// Why it could not be read (not a repository any more, for example).
    pub error: Option<GitError>,
    pub branch: Option<String>,
    pub detached: bool,
    pub changes: usize,
    /// Conflicts, or an operation (a merge, a rebase, …) in progress.
    pub conflicts: bool,
    pub upstream: bool,
    pub ahead: u32,
    pub behind: u32,
    pub root_commit: Option<String>,
    /// An SSH repository's host could not be reached or refused gitbello.
    pub connect_error: Option<ConnectError>,
}

/// Reads the summary of `path`; `root` also reads its root commit. An SSH
/// repository's host gets [`ssh::QUICK_CONNECT_TIMEOUT`] to answer.
pub fn read_summary(
    backend: &dyn GitBackend,
    path: &Path,
    root: bool,
    cancel: &CancelToken,
) -> RepoSummary {
    let location = Location::parse(path);
    match reach(path) {
        Reach::Ready => {}
        Reach::Missing => {
            return RepoSummary {
                missing: true,
                ..RepoSummary::default()
            }
        }
        Reach::Unreachable(error) => {
            return RepoSummary {
                connect_error: Some(error),
                ..RepoSummary::default()
            }
        }
    }
    let status = match backend.status(path, cancel) {
        Ok(status) => status,
        Err(error) => {
            // The connection dropped after the connect: say why.
            let connect_error = match (&location, error.kind) {
                (Some(location), GitErrorKind::SshConnect) => host_error(&location.host),
                _ => None,
            };
            return RepoSummary {
                error: connect_error.is_none().then_some(error),
                connect_error,
                ..RepoSummary::default()
            };
        }
    };
    let (branch, detached) = match &status.head {
        Head::Branch(name) => (Some(name.clone()), false),
        Head::Detached => (None, true),
        Head::Unknown => (None, false),
    };
    RepoSummary {
        missing: false,
        error: None,
        branch,
        detached,
        changes: status
            .changes
            .iter()
            .filter(|c| !matches!(c.state, FileState::Ignored))
            .count(),
        conflicts: status.has_conflicts() || crate::jobs::worktree_operation(path).is_some(),
        upstream: status.upstream.is_some(),
        ahead: status.ahead,
        behind: status.behind,
        root_commit: if root {
            backend.root_commit(path, cancel).ok().flatten()
        } else {
            None
        },
        connect_error: None,
    }
}

/// Why `host` is not connected, if its last connect failed.
pub fn host_error(host: &Host) -> Option<ConnectError> {
    match ssh::state(host) {
        ssh::ConnState::Reconnecting { error } | ssh::ConnState::Disconnected { error, .. } => {
            Some(error)
        }
        _ => None,
    }
}

/// Whether a library entry can be read now ([`reach`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    Ready,
    /// A local folder that is gone.
    Missing,
    /// An SSH host that did not answer in [`ssh::QUICK_CONNECT_TIMEOUT`],
    /// or refused gitbello.
    Unreachable(ConnectError),
}

/// Checks that `path` can be read before Home or Activity read it: a local
/// folder must exist, an SSH host must connect quickly (an open session
/// answers at once; a host waiting out its backoff fails at once).
pub fn reach(path: &Path) -> Reach {
    match Location::parse(path) {
        Some(location) => match ssh::connect(&location.host, ssh::QUICK_CONNECT_TIMEOUT) {
            Ok(_) => Reach::Ready,
            Err(error) => Reach::Unreachable(error),
        },
        None if path.is_dir() => Reach::Ready,
        None => Reach::Missing,
    }
}

/// Whether `path` names a local folder that is gone. A host's folders are
/// never missing here: an unreachable host is not a deleted folder.
pub fn folder_missing(path: &Path) -> bool {
    !Location::is_ssh(path) && !path.is_dir()
}

/// A linked worktree as Home lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeWorktree {
    pub path: PathBuf,
    /// What the worktree row calls it ([`crate::worktrees::short_name`]).
    pub name: String,
    /// The checked-out branch; `None` when detached.
    pub branch: Option<String>,
    /// Its folder is gone (git calls it prunable).
    pub missing: bool,
    /// `None` until it is read, or when it can't be.
    pub badge: Option<Badge>,
}

impl HomeWorktree {
    /// Conflicts, or an operation in progress.
    pub fn conflict(&self) -> bool {
        self.badge
            .as_ref()
            .is_some_and(|b| b.conflicts > 0 || b.operation.is_some())
    }

    /// Changed files.
    pub fn changed(&self) -> usize {
        self.badge.as_ref().map_or(0, |b| b.changed)
    }

    /// Its place on Home, most urgent first: a missing folder, a conflict,
    /// changes, the rest.
    pub fn rank(&self) -> u8 {
        if self.missing {
            0
        } else if self.conflict() {
            1
        } else if self.changed() > 0 {
            2
        } else {
            3
        }
    }
}

/// The linked worktrees among `worktrees`, not read yet.
pub fn linked_worktrees(worktrees: &[Worktree]) -> Vec<HomeWorktree> {
    let main = worktrees.iter().find(|w| w.is_main);
    worktrees
        .iter()
        .filter(|w| !w.is_main && !w.bare)
        .map(|w| HomeWorktree {
            path: w.path.clone(),
            name: crate::worktrees::short_name(&w.path, main.map(|m| m.path.as_path())),
            branch: w.branch_name().map(str::to_owned),
            missing: w.prunable.is_some(),
            badge: None,
        })
        .collect()
}

/// A library entry whose folder is gone from this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingRepo {
    pub path: PathBuf,
    /// The drive, share or volume it is on, when that is not connected: the
    /// folder may well be there.
    pub drive: Option<String>,
}

/// The entries among `paths` whose folder is gone. An SSH host's are left
/// out: a host that does not answer says nothing about its folders.
pub fn missing_repos(paths: &[PathBuf]) -> Vec<MissingRepo> {
    paths
        .iter()
        .filter(|p| folder_missing(p))
        .map(|p| MissingRepo {
            path: p.clone(),
            drive: missing_drive(p, |d| d.exists()),
        })
        .collect()
}

/// The drive (`E:`), share (`//server/share`) or volume (a folder under
/// `/Volumes`, `/media/<user>`, `/run/media/<user>` or `/mnt`) `path` is on,
/// when `exists` says it is not there.
fn missing_drive(path: &Path, exists: impl Fn(&Path) -> bool) -> Option<String> {
    let text = path.to_string_lossy().replace('\\', "/");
    let parts: Vec<&str> = text.split('/').collect();
    let (root, label) = match parts.as_slice() {
        [drive, ..] if drive.len() == 2 && drive.ends_with(':') => {
            (format!("{drive}/"), (*drive).to_owned())
        }
        ["", "", server, share, ..] => {
            let root = format!("//{server}/{share}");
            (format!("{root}/"), root)
        }
        ["", "Volumes" | "mnt", volume, _, ..] => {
            (format!("/{}/{volume}", parts[1]), (*volume).to_owned())
        }
        ["", "media", user, volume, _, ..] => {
            (format!("/media/{user}/{volume}"), (*volume).to_owned())
        }
        ["", "run", "media", user, volume, _, ..] => {
            (format!("/run/media/{user}/{volume}"), (*volume).to_owned())
        }
        _ => return None,
    };
    (!exists(Path::new(&root))).then_some(label)
}

/// Where a folder chosen for Add existing folder or Change location leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationCheck {
    /// The folder as chosen.
    pub path: PathBuf,
    /// The repository it belongs to ([`library_root`]); `None` when it is
    /// not in a repository.
    pub root: Option<PathBuf>,
    /// Whether the repository has the expected root commit; `None` when
    /// there was nothing to compare.
    pub same_root: Option<bool>,
}

/// Resolves `path` (see [`LocationCheck`]), comparing root commits with
/// `expected` when given.
pub fn check_location(
    backend: &dyn GitBackend,
    path: &Path,
    expected: Option<&str>,
    cancel: &CancelToken,
) -> Result<LocationCheck, GitError> {
    let mut check = LocationCheck {
        path: path.to_path_buf(),
        root: None,
        same_root: None,
    };
    let paths = match backend.repo_paths(path, cancel) {
        Ok(paths) => paths,
        Err(err) if err.kind == GitErrorKind::NotARepository => return Ok(check),
        Err(err) => return Err(err),
    };
    let toplevel = if paths.bare {
        path.to_path_buf()
    } else {
        backend.toplevel(path, cancel)?
    };
    let root = normalize(&library_root(&toplevel, &paths));
    if let Some(expected) = expected {
        check.same_root = backend
            .root_commit(&root, cancel)?
            .map(|found| found == expected);
    }
    check.root = Some(root);
    Ok(check)
}

/// How paths compare: forward slashes, no trailing slash, and on Windows
/// in any case. No file system access (stored paths are normalised already).
/// An `ssh://` path's key lowercases only the host (`ssh::Location::path_key`).
pub fn path_key(path: &Path) -> String {
    if let Some(location) = crate::ssh::Location::parse(path) {
        return location.path_key();
    }
    let text = path.to_string_lossy().replace('\\', "/");
    let trimmed = text.trim_end_matches('/');
    let key = if trimmed.is_empty() {
        text.as_str()
    } else {
        trimmed
    };
    if cfg!(windows) {
        key.to_lowercase()
    } else {
        key.to_owned()
    }
}

/// A Windows path without its `\\?\` prefix: `\\?\C:\x` → `C:\x`,
/// `\\?\UNC\srv\share\x` → `\\srv\share\x`. `None` for any other path.
pub fn without_verbatim(text: &str) -> Option<String> {
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{share}"));
    }
    let rest = text.strip_prefix(r"\\?\")?;
    (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_owned())
}

/// Whether `path` starts with a drive letter (`Z:`), as a folder opened
/// through a mapped drive does.
pub fn has_drive_letter(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Unix seconds now.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gitbello librärY {label} {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_folder_names_the_drive_that_is_not_connected() {
        let gone = |path: &str| missing_drive(Path::new(path), |_| false);
        let there = |path: &str| missing_drive(Path::new(path), |_| true);
        let cases = [
            ("E:/repos/backup", Some("E:")),
            ("E:\\repos\\backup", Some("E:")),
            ("//nas/git/app", Some("//nas/git")),
            ("/Volumes/Disk/app", Some("Disk")),
            ("/media/ana/USB stick/app", Some("USB stick")),
            ("/run/media/ana/USB/app", Some("USB")),
            ("/mnt/data/app", Some("data")),
            // A folder right under /mnt is no volume of its own.
            ("/mnt/app", None),
            ("/home/ana/app", None),
        ];
        for (path, drive) in cases {
            assert_eq!(gone(path).as_deref(), drive, "{path}");
            assert_eq!(there(path), None, "{path}");
        }
        assert_eq!(
            missing_repos(&[PathBuf::from("ssh://box/srv/app"), std::env::temp_dir()]),
            []
        );
    }

    #[test]
    fn a_removal_of_several_comes_back_with_one_undo() {
        let mut library = RepoLibrary::default();
        let paths: Vec<PathBuf> = ["a", "b", "c", "d"]
            .iter()
            .map(|n| std::env::temp_dir().join(format!("gitbello-remove-{n}")))
            .collect();
        for path in &paths {
            library.add(path, 1);
        }
        library.set_pinned(&paths[1], true);
        library.rename(&paths[3], "Dee");
        let before = library.entries().to_vec();
        let gone = [paths[3].clone(), paths[1].clone(), paths[0].join("none")];
        assert_eq!(library.remove_all(&gone), 2);
        assert_eq!(library.entries().len(), 2);
        assert!(library.undo_remove().is_some());
        assert_eq!(library.entries(), before);
        assert!(!library.can_undo_remove());
        assert_eq!(library.remove_all(&[]), 0);
        assert!(!library.can_undo_remove());
    }

    #[test]
    fn round_trips_entries_and_unknown_keys() {
        let dir = temp("round trip");
        let file = dir.join("data").join(FILE_NAME);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            &file,
            "future = 3\n\n[[repo]]\npath = \"/r/a\"\nname = \"Alpha\"\npinned = true\nadded = 5\nopened = 9\ncolour = \"red\"\n\n[[repo]]\npath = \"/r/b\"\nadded = 6\n",
        )
        .unwrap();
        let (mut library, error) = RepoLibrary::load(Some(file.clone()), &[]);
        assert!(error.is_none());
        assert_eq!(library.entries().len(), 2);
        let a = library.get(Path::new("/r/a/")).unwrap();
        assert_eq!(a.name(), "Alpha");
        assert!(a.pinned);
        assert_eq!((a.added_at, a.last_opened_at), (5, Some(9)));
        assert_eq!(library.get(Path::new("/r/b")).unwrap().name(), "b");

        library.touch(Path::new("/r/c"), 20);
        library.save().unwrap();
        assert!(!file.with_extension("toml.tmp").exists());
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("future = 3"), "{text}");
        assert!(text.contains("colour = \"red\""), "{text}");
        let (loaded, _) = RepoLibrary::load(Some(file), &[]);
        assert_eq!(loaded.entries(), library.entries());
        let recent: Vec<String> = loaded.recent(5).iter().map(|e| e.name()).collect();
        assert_eq!(recent, ["c", "Alpha"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_each_repositorys_folded_groups() {
        let dir = temp("folded");
        let file = dir.join(FILE_NAME);
        let (mut library, _) = RepoLibrary::load(Some(file.clone()), &[]);
        library.touch(Path::new("/r/a"), 1);
        library.touch(Path::new("/r/b"), 2);
        let groups = vec![FoldGroup::new("Snapshots", &["*.snap"])];
        let off = vec!["Lockfiles".to_owned()];
        assert!(library.set_folded(Path::new("/r/a"), groups.clone(), off.clone()));
        assert!(!library.set_folded(Path::new("/r/a"), groups.clone(), off.clone()));
        assert!(!library.set_folded(Path::new("/r/x"), groups.clone(), off.clone()));
        assert!(library.set_folded_generated_off(Path::new("/r/a"), true));
        assert!(!library.set_folded_generated_off(Path::new("/r/a"), true));
        library.save().unwrap();
        let (loaded, _) = RepoLibrary::load(Some(file), &[]);
        let a = loaded.get(Path::new("/r/a")).unwrap();
        assert_eq!((&a.folded, &a.folded_global_off), (&groups, &off));
        assert!(a.folded_generated_off);
        let b = loaded.get(Path::new("/r/b")).unwrap();
        assert!(b.folded.is_empty() && !b.folded_generated_off);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_each_repositorys_worktree_setup_and_sign_off() {
        let dir = temp("setup");
        let file = dir.join(FILE_NAME);
        let (mut library, _) = RepoLibrary::load(Some(file.clone()), &[]);
        library.add(Path::new("/r/a"), 1);
        library.add(Path::new("/r/b"), 1);
        let setup = WorktreeSetup::cleaned(&[".env*".into(), ".vscode/".into()], "npm ci");
        assert!(library.set_setup(Path::new("/r/a"), setup.clone()));
        assert!(
            !library.set_setup(Path::new("/r/a"), setup.clone()),
            "unchanged"
        );
        assert!(
            !library.set_setup(Path::new("/r/x"), setup.clone()),
            "not listed"
        );
        assert!(library.set_sign_off(Path::new("/r/b"), true));
        assert!(!library.set_sign_off(Path::new("/r/b"), true), "unchanged");
        assert!(!library.set_sign_off(Path::new("/r/x"), true), "not listed");
        library.save().unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("command = \"npm ci\""), "{text}");
        assert_eq!(text.matches("sign_off = true").count(), 1, "{text}");
        assert_eq!(text.matches("[repo.setup]").count(), 1, "{text}");
        let (loaded, _) = RepoLibrary::load(Some(file), &[]);
        assert_eq!(loaded.get(Path::new("/r/a")).unwrap().setup, setup);
        assert!(loaded.get(Path::new("/r/b")).unwrap().setup.is_empty());
        assert!(!loaded.get(Path::new("/r/a")).unwrap().sign_off);
        assert!(loaded.get(Path::new("/r/b")).unwrap().sign_off);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_the_old_recent_list_once() {
        let dir = temp("import");
        let file = dir.join(FILE_NAME);
        let known = [PathBuf::from("/r/new"), PathBuf::from("/r/old")];
        let (library, error) = RepoLibrary::load(Some(file.clone()), &known);
        assert!(error.is_none());
        let recent: Vec<String> = library.recent(5).iter().map(|e| e.name()).collect();
        assert_eq!(recent, ["new", "old"]);
        assert!(file.exists());

        // Later loads read the file; the old list is not imported again.
        let mut library = library;
        library.remove(Path::new("/r/old"));
        library.save().unwrap();
        let (loaded, _) = RepoLibrary::load(Some(file), &known);
        assert_eq!(loaded.entries().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_a_broken_file_aside() {
        let dir = temp("broken");
        let file = dir.join(FILE_NAME);
        fs::write(&file, "not [toml").unwrap();
        let (library, error) = RepoLibrary::load(Some(file.clone()), &[PathBuf::from("/x")]);
        assert!(matches!(error, Some(ConfigError::Syntax(_))));
        assert!(library.entries().is_empty());
        assert!(file.with_extension("toml.broken").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn removes_with_undo_renames_pins_and_relocates() {
        let mut library = RepoLibrary::default();
        for (i, name) in ["a", "b", "c"].iter().enumerate() {
            library.touch(&Path::new("/r").join(name), i64::try_from(i).unwrap());
        }
        assert!(library.remove(Path::new("/r/b")));
        assert!(!library.remove(Path::new("/r/b")));
        assert_eq!(library.undo_remove(), Some(PathBuf::from("/r/b")));
        let names: Vec<String> = library.entries().iter().map(RepoEntry::name).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert!(!library.can_undo_remove());

        library.rename(Path::new("/r/a"), "  Alpha ");
        assert_eq!(library.get(Path::new("/r/a")).unwrap().name(), "Alpha");
        library.rename(Path::new("/r/a"), "a");
        assert_eq!(library.get(Path::new("/r/a")).unwrap().display_name, None);
        library.set_pinned(Path::new("/r/c"), true);
        library.set_root_commit(Path::new("/r/c"), "abc");

        // Moved: name, pin and times follow; the root commit is read again.
        assert!(library.relocate(Path::new("/r/c"), Path::new("/moved/c")));
        let moved = library.get(Path::new("/moved/c")).unwrap();
        assert!(moved.pinned);
        assert_eq!(moved.last_opened_at, Some(2));
        assert_eq!(moved.root_commit, None);
        assert!(!library.contains(Path::new("/r/c")));

        // Onto an existing entry: one entry remains.
        assert!(library.relocate(Path::new("/r/a"), Path::new("/r/b")));
        assert_eq!(library.entries().len(), 2);
        assert_eq!(
            library.get(Path::new("/r/b")).unwrap().last_opened_at,
            Some(1)
        );
    }

    #[test]
    fn lists_linked_worktrees_under_their_repository() {
        let plain = RepoPaths {
            git_dir: PathBuf::from("/r/a/.git"),
            common_dir: PathBuf::from("/r/a/.git"),
            bare: false,
        };
        assert_eq!(library_root(Path::new("/r/a"), &plain), Path::new("/r/a"));
        let linked = RepoPaths {
            git_dir: PathBuf::from("/r/a/.git/worktrees/task"),
            common_dir: PathBuf::from("/r/a/.git"),
            bare: false,
        };
        assert_eq!(
            library_root(Path::new("/r/a/.worktrees/task"), &linked),
            Path::new("/r/a")
        );
        let of_bare = RepoPaths {
            git_dir: PathBuf::from("/r/b.git/worktrees/main"),
            common_dir: PathBuf::from("/r/b.git"),
            bare: false,
        };
        assert_eq!(
            library_root(Path::new("/r/main"), &of_bare),
            Path::new("/r/b.git")
        );
        let submodule = RepoPaths {
            git_dir: PathBuf::from("/r/a/.git/modules/sub"),
            common_dir: PathBuf::from("/r/a/.git/modules/sub"),
            bare: false,
        };
        assert_eq!(
            library_root(Path::new("/r/a/sub"), &submodule),
            Path::new("/r/a/sub")
        );
    }

    #[test]
    fn spells_shares_without_the_verbatim_prefix() {
        assert_eq!(
            without_verbatim(r"\\?\UNC\nas\projects\site").as_deref(),
            Some(r"\\nas\projects\site")
        );
        assert_eq!(without_verbatim(r"\\?\C:\r\a").as_deref(), Some(r"C:\r\a"));
        assert_eq!(without_verbatim(r"\\nas\projects"), None);
        assert_eq!(without_verbatim("/r/a"), None);
        assert!(has_drive_letter(Path::new(r"Z:\site")));
        assert!(has_drive_letter(Path::new("z:/site")));
        assert!(!has_drive_letter(Path::new(r"\\nas\projects")));
        assert!(!has_drive_letter(Path::new("/r/a")));

        // A share saved by an older version loads without the prefix.
        let (entries, _) = parse("[[repo]]\npath = '\\\\?\\UNC\\nas\\projects\\site'\n").unwrap();
        assert_eq!(entries[0].path, Path::new(r"\\nas\projects\site"));
    }
}
