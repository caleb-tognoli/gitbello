//! Reads that change only with a file, kept per repository so a refresh
//! starts no git process for them: the repository's paths (they change only
//! with its `.git`) and its remotes (only with its config files).
//!
//! Each entry carries the stamp (modified time and size) of the files it
//! depends on and is read again once the stamp differs, so a change made
//! outside gitbello is seen at the next read even when the watcher missed it.
//! Remotes defined in the global or system config are not stamped: a change
//! there shows after a restart.
//!
//! [`remote_refs_on_disk`] answers "is there any remote-tracking ref" from
//! the ref files themselves, without a process either.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::repo::{Remote, RepoPaths};

#[derive(Debug, Clone, Default)]
pub(super) struct ReadCache(Arc<Mutex<Entries>>);

#[derive(Debug, Default)]
struct Entries {
    /// By the path asked with.
    paths: HashMap<PathBuf, (DotGit, RepoPaths)>,
    /// By the common git dir.
    remotes: HashMap<PathBuf, (Vec<Stamp>, Vec<Remote>)>,
}

/// A file's modified time and size, or `None` when it does not exist.
type Stamp = Option<(SystemTime, u64)>;

/// What a worktree's `.git` is: the git dir itself (its paths never change)
/// or a file pointing at it (stamped).
#[derive(Debug, Clone, PartialEq, Eq)]
enum DotGit {
    Dir,
    File(Stamp),
}

fn stamp(path: &Path) -> Stamp {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// `repo`'s `.git`, or `None` when `repo` is not a worktree's top level (a
/// subfolder, a bare repository, a missing folder): those are not cached.
fn dot_git(repo: &Path) -> Option<DotGit> {
    // On an SSH host each stamp would cost a round trip, as much as the git
    // call the cache saves: those repositories are not cached.
    if crate::files::is_remote(repo) {
        return None;
    }
    let path = repo.join(".git");
    let meta = fs::symlink_metadata(&path).ok()?;
    if meta.is_dir() {
        Some(DotGit::Dir)
    } else if meta.is_file() {
        Some(DotGit::File(stamp(&path)))
    } else {
        None
    }
}

/// The config files `paths`' remotes are read from, besides the global ones.
fn config_stamps(paths: &RepoPaths) -> Vec<Stamp> {
    vec![
        stamp(&paths.common_dir.join("config")),
        stamp(&paths.git_dir.join("config.worktree")),
    ]
}

impl ReadCache {
    /// `repo`'s paths, from the cache or from `read` (kept when it succeeds).
    pub(super) fn paths<E>(
        &self,
        repo: &Path,
        read: impl FnOnce() -> Result<RepoPaths, E>,
    ) -> Result<RepoPaths, E> {
        let Some(dot_git) = dot_git(repo) else {
            return read();
        };
        if let Some(found) = self.0.lock().ok().and_then(|e| {
            e.paths
                .get(repo)
                .filter(|(kept, _)| *kept == dot_git)
                .map(|(_, paths)| paths.clone())
        }) {
            return Ok(found);
        }
        let paths = read()?;
        if let Ok(mut entries) = self.0.lock() {
            entries
                .paths
                .insert(repo.to_path_buf(), (dot_git, paths.clone()));
        }
        Ok(paths)
    }

    /// The remotes of the repository at `paths`, from the cache or from
    /// `read` (kept when it succeeds).
    pub(super) fn remotes<E>(
        &self,
        paths: &RepoPaths,
        read: impl FnOnce() -> Result<Vec<Remote>, E>,
    ) -> Result<Vec<Remote>, E> {
        if crate::files::is_remote(&paths.common_dir) {
            return read();
        }
        let stamps = config_stamps(paths);
        if let Some(found) = self.0.lock().ok().and_then(|e| {
            e.remotes
                .get(&paths.common_dir)
                .filter(|(kept, _)| *kept == stamps)
                .map(|(_, remotes)| remotes.clone())
        }) {
            return Ok(found);
        }
        let remotes = read()?;
        if let Ok(mut entries) = self.0.lock() {
            entries
                .remotes
                .insert(paths.common_dir.clone(), (stamps, remotes.clone()));
        }
        Ok(remotes)
    }
}

/// Whether the repository with `common_dir` has any ref under
/// `refs/remotes/` (what `git for-each-ref --count=1 refs/remotes/` finds),
/// read from its loose refs and `packed-refs`; `None` when the files cannot
/// answer (a reftable repository, an unreadable file): ask git.
pub(super) fn remote_refs_on_disk(common_dir: &Path) -> Option<bool> {
    // On an SSH host, git answers in one round trip.
    if crate::files::is_remote(common_dir) || common_dir.join("reftable").exists() {
        return None;
    }
    if has_loose_ref(&common_dir.join("refs").join("remotes"))? {
        return Some(true);
    }
    match fs::read(common_dir.join("packed-refs")) {
        Ok(packed) => Some(packed.split(|&b| b == b'\n').any(|line| {
            // `<oid> <refname>`; `#` starts the header, `^` a peeled oid.
            !line.starts_with(b"#")
                && !line.starts_with(b"^")
                && line
                    .splitn(2, |&b| b == b' ')
                    .nth(1)
                    .is_some_and(|name| name.starts_with(b"refs/remotes/"))
        })),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// Whether `dir` (a folder of loose refs) holds a ref at any depth; lock
/// files of a ref being written are not refs. `None` when it cannot be read.
fn has_loose_ref(dir: &Path) -> Option<bool> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    for entry in entries {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            if has_loose_ref(&entry.path())? {
                return Some(true);
            }
        } else if !entry.file_name().to_string_lossy().ends_with(".lock") {
            return Some(true);
        }
    }
    Some(false)
}
