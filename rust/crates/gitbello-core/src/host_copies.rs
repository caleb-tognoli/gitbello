//! Copies of files on SSH hosts, for apps on this computer (docs/SSH.md,
//! Opening files in apps). A copy is downloaded once; what an app saves in it
//! goes back to the host when the host's file is still the one the copy was
//! made from.
//!
//! [`Store`] keeps the copies and what is known of each on disk, so a save
//! that never reached its host is still there after a restart:
//!
//! - `<id>/<name>`: the copy, alone in its folder (apps show its name, and
//!   save beside it)
//! - `<id>.toml`: its record ([`Copy`])
//! - `<id>.used`: when it was last used (seconds), apart from the record so
//!   opening a copy never races a send that writes the record
//! - `<id>.part`: a download under way
//! - `lock`: held by the process that looks after the copies ([`keeper`])
//!
//! Content is compared by SHA-256, never by time or size: a host's clock and
//! a copy's say nothing about each other.

pub mod keeper;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use toml::{Table, Value};

use crate::files;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::open_with::write_atomically;
use crate::ssh::Location;

/// Folder name inside the data dir.
pub const DIR_NAME: &str = "host-copies";
/// A copy with nothing unsent goes this long after its last use.
pub const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
/// The folder and record of a deleted copy stay this much longer: an app left
/// open can still save there.
pub const KEEP_RECORD: Duration = Duration::from_secs(90 * 24 * 3600);
/// A download this old is a leftover.
const STALE_PART: Duration = Duration::from_secs(3600);

/// Why an undo wrote nothing.
pub const CHANGED_SINCE: &str = "The file changed on the host since";

/// What is known of one copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub id: String,
    /// The host's file (`ssh://…`).
    pub url: PathBuf,
    /// The worktree it was opened from (`ssh://…`).
    pub toplevel: PathBuf,
    /// The copy's file name on this computer.
    pub name: String,
    /// SHA-256 of the text last downloaded or sent: what the host's file has
    /// to be for a save to go out.
    pub base: String,
    /// SHA-256 of a text whose sending was discarded.
    pub discarded: Option<String>,
}

impl Copy {
    /// Whether a copy whose text hashes to `text` holds something to send.
    pub fn is_unsent(&self, text: &str) -> bool {
        text != self.base && self.discarded.as_deref() != Some(text)
    }

    /// The host as shown (`user@host`), and the file's path on it.
    pub fn location(&self) -> Option<Location> {
        Location::parse(&self.url)
    }

    fn from_table(id: &str, table: &Table) -> Option<Self> {
        let text = |key: &str| table.get(key).and_then(Value::as_str).map(str::to_owned);
        let copy = Self {
            id: id.to_owned(),
            url: PathBuf::from(text("url")?),
            toplevel: PathBuf::from(text("toplevel")?),
            name: text("name")?,
            base: text("base")?,
            discarded: text("discarded"),
        };
        // The name is joined to a folder: never one that leads elsewhere.
        let plain = Path::new(&copy.name).file_name() == Some(copy.name.as_ref());
        (plain && files::is_remote(&copy.url)).then_some(copy)
    }

    fn to_table(&self) -> Table {
        let mut table = Table::new();
        let mut set = |key: &str, value: String| {
            table.insert(key.to_owned(), Value::String(value));
        };
        set("url", self.url.to_string_lossy().into_owned());
        set("toplevel", self.toplevel.to_string_lossy().into_owned());
        set("name", self.name.clone());
        set("base", self.base.clone());
        if let Some(discarded) = &self.discarded {
            set("discarded", discarded.clone());
        }
        table
    }
}

/// What sending a copy may do beyond the plain check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    /// Write only over the file the copy was made from.
    Check,
    /// Write over a file that changed on the host.
    Overwrite,
    /// Create the file again where it is gone.
    Recreate,
}

/// What a send did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    /// The host has the copy's text; `undo` after an Overwrite or Recreate
    /// that wrote.
    Done { undo: Option<HostWrite> },
    /// Nothing written: the host's file is not the one the copy was made from.
    Changed,
    /// Nothing written: the host's file is gone.
    Gone,
    /// Nothing created: the worktree the file belongs to is gone.
    NoWorktree,
    /// The copy is being saved right now, or gone: nothing was sent.
    Unsettled,
}

/// A write over (or in place of) another text, to take back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostWrite {
    pub id: String,
    /// The host's bytes before; `None` when there was no file.
    before: Option<Vec<u8>>,
    /// SHA-256 of what was written.
    after: String,
    /// The copy's base before.
    base: String,
}

impl HostWrite {
    /// Whether it created the file.
    pub fn created(&self) -> bool {
        self.before.is_none()
    }
}

/// The copies' folder.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Creates the folder, on Unix for this user alone: copies can hold what
    /// the host keeps to itself.
    fn create(&self) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    /// The copy's file (it may be gone).
    pub fn file(&self, copy: &Copy) -> PathBuf {
        self.dir.join(&copy.id).join(&copy.name)
    }

    fn beside(&self, id: &str, extension: &str) -> PathBuf {
        self.dir.join(format!("{id}.{extension}"))
    }

    /// The ids of every record.
    pub fn ids(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                name.strip_suffix(".toml").map(str::to_owned)
            })
            .collect()
    }

    pub fn load(&self, id: &str) -> Option<Copy> {
        let text = fs::read_to_string(self.beside(id, "toml")).ok()?;
        Copy::from_table(id, &text.parse::<Table>().ok()?)
    }

    fn save(&self, copy: &Copy) -> io::Result<()> {
        write_atomically(
            &self.beside(&copy.id, "toml"),
            copy.to_table().to_string().as_bytes(),
        )
    }

    /// Marks a copy as used now (opened, saved, sent or discarded).
    pub fn touch(&self, id: &str) {
        let _ = fs::write(self.beside(id, "used"), now().as_secs().to_string());
    }

    /// When a copy was last used.
    fn used(&self, id: &str) -> Duration {
        fs::read_to_string(self.beside(id, "used"))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .map_or(Duration::ZERO, Duration::from_secs)
    }

    /// The copy to open for the host's file `url`, of the worktree at
    /// `toplevel`: one with something unsent, else one that is the same as
    /// the host's file, else a new one.
    pub fn open(
        &self,
        url: &Path,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Copy, GitError> {
        const DOING: &str = "open file";
        let key = url_key(url);
        let mut same: Vec<(Duration, Copy)> = self
            .ids()
            .iter()
            .filter_map(|id| self.load(id))
            .filter(|copy| url_key(&copy.url) == key)
            .map(|copy| (self.used(&copy.id), copy))
            .collect();
        same.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
        let mut clean = Vec::new();
        for (_, copy) in same {
            let Ok(text) = files::sha256(self.file(&copy), cancel) else {
                continue;
            };
            if copy.is_unsent(&text) {
                self.touch(&copy.id);
                return Ok(copy);
            }
            if text == copy.base {
                clean.push(copy);
            }
        }
        if !clean.is_empty() {
            let host = files::sha256(url, cancel).map_err(|err| file_error(DOING, &err))?;
            if let Some(copy) = clean.into_iter().find(|copy| copy.base == host) {
                self.touch(&copy.id);
                return Ok(copy);
            }
        }
        self.download(url, toplevel, cancel)
            .map_err(|err| file_error(DOING, &err))
    }

    /// Downloads `url` as a new copy. Its file appears whole or not at all.
    fn download(&self, url: &Path, toplevel: &Path, cancel: &CancelToken) -> io::Result<Copy> {
        self.create()?;
        let id = new_id(url);
        let part = self.beside(&id, "part");
        let made = self.download_part(&id, &part, url, toplevel, cancel);
        if made.is_err() {
            let _ = fs::remove_file(&part);
            let _ = fs::remove_file(self.beside(&id, "toml"));
            let _ = fs::remove_file(self.beside(&id, "used"));
            let _ = fs::remove_dir(self.dir.join(&id));
        }
        made
    }

    fn download_part(
        &self,
        id: &str,
        part: &Path,
        url: &Path,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> io::Result<Copy> {
        let mut file = fs::File::create(part)?;
        files::read_to(url, &mut file, cancel)?;
        drop(file);
        let host_name = Location::parse(url)
            .and_then(|l| l.path.rsplit('/').next().map(str::to_owned))
            .unwrap_or_default();
        let copy = Copy {
            id: id.to_owned(),
            url: url.to_path_buf(),
            toplevel: toplevel.to_path_buf(),
            name: local_name(&host_name),
            base: files::sha256(part, cancel)?,
            discarded: None,
        };
        fs::create_dir(self.dir.join(id))?;
        self.touch(id);
        // Known before it is there, so no save in it goes unseen.
        self.save(&copy)?;
        fs::rename(part, self.file(&copy))?;
        Ok(copy)
    }

    /// Sends copy `id` to its host, when its text is still the one that
    /// hashes to `text`.
    pub fn send(
        &self,
        id: &str,
        text: &str,
        mode: SendMode,
        cancel: &CancelToken,
    ) -> Result<Sent, GitError> {
        const DOING: &str = "send file";
        let failed = |err: io::Error| file_error(DOING, &err);
        let Some(mut copy) = self.load(id) else {
            return Ok(Sent::Unsettled);
        };
        let Ok(bytes) = fs::read(self.file(&copy)) else {
            return Ok(Sent::Unsettled);
        };
        if files::sha256_of(&bytes) != text {
            return Ok(Sent::Unsettled);
        }
        let host = files::absent_as_none(files::sha256(&copy.url, cancel)).map_err(failed)?;
        let mut undo = None;
        match (host, mode) {
            (Some(host), _) if host == text => {}
            (Some(host), SendMode::Check) if host == copy.base => {
                files::write(&copy.url, &bytes).map_err(failed)?;
            }
            (Some(_), SendMode::Overwrite) => {
                // Read again: the undo gives back what is written over, not
                // what was there when the question was asked.
                let before = files::read(&copy.url).map_err(failed)?;
                files::write(&copy.url, &bytes).map_err(failed)?;
                undo = Some(Some(before));
            }
            (None, SendMode::Recreate) => {
                if !self.worktree_there(&copy).map_err(failed)? {
                    return Ok(Sent::NoWorktree);
                }
                if let Some(parent) = copy.location().and_then(|l| l.parent()) {
                    files::create_dir_all(parent.to_path_buf()).map_err(failed)?;
                }
                files::create_new(&copy.url, &bytes).map_err(failed)?;
                undo = Some(None);
            }
            (Some(_), _) => return Ok(Sent::Changed),
            (None, _) => return Ok(Sent::Gone),
        }
        let undo = undo.map(|before| HostWrite {
            id: id.to_owned(),
            before,
            after: text.to_owned(),
            base: copy.base.clone(),
        });
        copy.base = text.to_owned();
        copy.discarded = None;
        // Not kept: the next look finds the host equal to the copy.
        let _ = self.save(&copy);
        self.touch(id);
        Ok(Sent::Done { undo })
    }

    /// Whether the worktree a file inside it was opened from is still there.
    fn worktree_there(&self, copy: &Copy) -> io::Result<bool> {
        let (Some(file), Some(top)) = (copy.location(), Location::parse(&copy.toplevel)) else {
            return Ok(true);
        };
        let inside = file
            .path
            .strip_prefix(&top.path)
            .is_some_and(|rest| rest.starts_with('/'));
        if !inside {
            return Ok(true);
        }
        let found = files::absent_as_none(files::metadata(&copy.toplevel))?;
        Ok(found.is_some_and(|m| m.is_folder()))
    }

    /// Takes back an Overwrite or a Recreate, unless the host's file changed
    /// since. The copy is unsent again.
    pub fn take_back(&self, write: &HostWrite, cancel: &CancelToken) -> Result<(), GitError> {
        const DOING: &str = "undo send file";
        let failed = |err: io::Error| file_error(DOING, &err);
        let Some(mut copy) = self.load(&write.id) else {
            return Err(GitError::new(DOING, GitErrorKind::Io, CHANGED_SINCE));
        };
        let host = files::absent_as_none(files::sha256(&copy.url, cancel)).map_err(failed)?;
        if host.as_deref() != Some(write.after.as_str()) {
            return Err(GitError::new(DOING, GitErrorKind::Io, CHANGED_SINCE));
        }
        match &write.before {
            Some(before) => files::write(&copy.url, before),
            None => files::remove_file(&copy.url),
        }
        .map_err(failed)?;
        copy.base = write.base.clone();
        let _ = self.save(&copy);
        Ok(())
    }

    /// Leaves the copy's text `text` unsent for good, or (`None`) takes that
    /// back. Returns what was discarded before.
    pub fn set_discarded(&self, id: &str, text: Option<String>) -> Option<String> {
        let mut copy = self.load(id)?;
        if copy.discarded == text {
            return text;
        }
        let before = std::mem::replace(&mut copy.discarded, text);
        let _ = self.save(&copy);
        self.touch(id);
        before
    }

    /// Deletes the copies not used for [`KEEP`] with nothing unsent, the
    /// records left of them after [`KEEP_RECORD`] more, and leftovers.
    pub fn clean_up(&self) {
        self.clean_up_at(now());
    }

    fn clean_up_at(&self, now: Duration) {
        let idle = |id: &str| now.saturating_sub(self.used(id));
        let ids = self.ids();
        for id in &ids {
            let Some(copy) = self.load(id) else {
                continue;
            };
            let file = self.file(&copy);
            if file.exists() {
                if idle(id) < KEEP {
                    continue;
                }
                // Read just before it goes: an unsent text never does.
                match files::sha256(&file, &CancelToken::new()) {
                    Ok(text) if !copy.is_unsent(&text) => {
                        let _ = fs::remove_file(&file);
                    }
                    _ => {}
                }
            } else if idle(id) >= KEEP + KEEP_RECORD {
                // Only an empty folder: a program may keep files of its own.
                let _ = fs::remove_dir(self.dir.join(id));
                let _ = fs::remove_file(self.beside(id, "toml"));
                let _ = fs::remove_file(self.beside(id, "used"));
            }
        }
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|at| SystemTime::now().duration_since(at).ok())
                .is_some_and(|age| age >= STALE_PART);
            if stale && path.extension().is_some_and(|e| e == "part" || e == "tmp") {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

/// `io::Error`s of the file layer as a job's: a cancel stays one.
fn file_error(doing: &str, err: &io::Error) -> GitError {
    if err.kind() == io::ErrorKind::Interrupted {
        return GitError::new(doing, GitErrorKind::Cancelled, "cancelled");
    }
    GitError::file(doing, err)
}

/// One spelling per host file: two worktrees never share a copy, two
/// spellings of a host do.
fn url_key(url: &Path) -> String {
    Location::parse(url).map_or_else(|| url.to_string_lossy().into_owned(), |l| l.path_key())
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn new_id(url: &Path) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seed = format!(
        "{} {} {} {}",
        url_key(url),
        now().as_nanos(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    files::sha256_of(seed.as_bytes())[..12].to_owned()
}

/// `name` as this computer can hold it.
pub fn local_name(name: &str) -> String {
    if cfg!(windows) {
        windows_name(name)
    } else if name.is_empty() {
        "file".to_owned()
    } else {
        name.to_owned()
    }
}

/// `name` with what Windows refuses in a file name replaced by `_`.
fn windows_name(name: &str) -> String {
    const DEVICES: &[&str] = &["con", "prn", "aux", "nul"];
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if out.ends_with(['.', ' ']) {
        out.pop();
        out.push('_');
    }
    let stem = out.split('.').next().unwrap_or("").trim_end();
    let stem = stem.to_lowercase();
    let numbered = ["com", "lpt"].iter().any(|port| {
        stem.strip_prefix(port)
            .is_some_and(|n| n.chars().count() == 1 && n != "0" && n.chars().all(char::is_numeric))
    });
    if out.is_empty() || DEVICES.contains(&stem.as_str()) || numbered {
        out.insert(0, '_');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_refuses_are_cleaned() {
        for (name, cleaned) in [
            ("ä b.txt", "ä b.txt"),
            ("a:b?.txt", "a_b_.txt"),
            ("aux.c", "_aux.c"),
            ("COM1", "_COM1"),
            ("com10.txt", "com10.txt"),
            ("console.log", "console.log"),
            ("trailing.", "trailing_"),
            (".env", ".env"),
            ("", "_"),
        ] {
            assert_eq!(windows_name(name), cleaned, "{name:?}");
        }
    }

    #[test]
    fn a_record_reads_back_and_one_that_leads_elsewhere_is_refused() {
        let copy = Copy {
            id: "a1".into(),
            url: "ssh://box/srv/repo/ä \"b\".txt".into(),
            toplevel: "ssh://box/srv/repo".into(),
            name: "ä b.txt".into(),
            base: "1".into(),
            discarded: Some("2".into()),
        };
        let table: Table = copy.to_table().to_string().parse().unwrap();
        assert_eq!(Copy::from_table("a1", &table), Some(copy.clone()));
        assert!(!copy.is_unsent("1") && !copy.is_unsent("2") && copy.is_unsent("3"));
        for (key, value) in [("name", "../x"), ("name", ""), ("url", "/etc/passwd")] {
            let mut bad = table.clone();
            bad.insert(key.into(), Value::String(value.into()));
            assert_eq!(Copy::from_table("a1", &bad), None, "{key} {value:?}");
        }
    }

    /// Copies go 7 days after their last use, never with something unsent;
    /// their records stay for a late save.
    #[test]
    fn clean_up_keeps_what_is_unsent_and_the_records() {
        let dir = std::env::temp_dir().join(format!("gitbello copies {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = Store::new(dir.clone());
        store.create().unwrap();
        let add = |id: &str, text: &str| {
            let copy = Copy {
                id: id.into(),
                url: format!("ssh://box/srv/{id}.txt").into(),
                toplevel: "ssh://box/srv".into(),
                name: format!("{id}.txt"),
                base: files::sha256_of(b"base"),
                discarded: Some(files::sha256_of(b"dropped")),
            };
            fs::create_dir(dir.join(id)).unwrap();
            fs::write(store.file(&copy), text).unwrap();
            store.save(&copy).unwrap();
            store.touch(id);
            store.file(&copy)
        };
        let sent = add("sent", "base");
        let dropped = add("dropped", "dropped");
        let unsent = add("unsent", "mine");
        store.clean_up_at(now() + KEEP - Duration::from_secs(60));
        assert!(sent.exists() && dropped.exists() && unsent.exists());
        store.clean_up_at(now() + KEEP + Duration::from_secs(1));
        assert!(!sent.exists() && !dropped.exists() && unsent.exists());
        assert!(sent.parent().is_some_and(Path::exists));
        assert_eq!(store.ids().len(), 3);
        store.clean_up_at(now() + KEEP + KEEP_RECORD + Duration::from_secs(1));
        assert_eq!(store.ids(), ["unsent"]);
        assert!(unsent.exists() && !dir.join("sent").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
