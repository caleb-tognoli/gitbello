//! File access that works the same on local disk and on an SSH host
//! (docs/SSH.md). Each call takes a path as `std::fs` does and returns an
//! `io::Result` of the same shape: a local path goes to `std::fs`, an
//! `ssh://` path to its host over the pool's sessions, with portable sh
//! (Linux, the BSDs, macOS, busybox).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::git::CancelToken;
use crate::ssh::{self, quote_path, Location, RemoteError};

/// What a path is (links followed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileKind {
    File,
    Dir,
    /// A device, socket or pipe, or a link to nothing (in a listing).
    Other,
}

/// A file's metadata (links followed, as `std::fs::metadata`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub kind: FileKind,
    pub len: u64,
    /// To the second on SSH hosts.
    pub modified: Option<SystemTime>,
    /// Any execute bit set (the bit git records).
    pub executable: bool,
    /// The path itself is a symbolic link.
    pub symlink: bool,
}

// Named apart from `Path::is_file` and `Path::is_dir`, which xtask's
// fs-access check forbids on repository paths.
impl Metadata {
    pub fn is_regular_file(&self) -> bool {
        self.kind == FileKind::File
    }

    pub fn is_folder(&self) -> bool {
        self.kind == FileKind::Dir
    }
}

/// One name in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    /// What it is with links followed.
    pub kind: FileKind,
    pub symlink: bool,
}

/// Whether `path` is on an SSH host.
pub fn is_remote(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    Location::is_ssh(path)
}

fn remote(path: &Path) -> Option<io::Result<Location>> {
    Location::is_ssh(path).then(|| {
        Location::parse(path).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("not an SSH location: {}", path.display()),
            )
        })
    })
}

/// Runs a library call on the host; exit codes map to `io::ErrorKind`.
fn call(location: &Location, code: &str, stdin: &[u8]) -> io::Result<Vec<u8>> {
    let output = ssh::run(&location.host, code, stdin, None, &mut |_| {}).map_err(|err| {
        let kind = match err {
            RemoteError::Connect(_) | RemoteError::Lost(_) => io::ErrorKind::NotConnected,
            RemoteError::Cancelled { .. } => io::ErrorKind::Interrupted,
        };
        io::Error::new(kind, err.to_string())
    })?;
    if output.code == 0 {
        return Ok(output.stdout);
    }
    let kind = exit_kind(output.code);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = match (stderr.trim(), kind) {
        ("", io::ErrorKind::Other) => format!("exit {}", output.code),
        // "permission denied", "is a directory"…
        ("", _) => kind.to_string(),
        (said, _) => said.to_owned(),
    };
    Err(io::Error::new(kind, format!("{location}: {detail}")))
}

/// The `io::ErrorKind` of a library call's exit code.
fn exit_kind(code: i32) -> io::ErrorKind {
    match code {
        2 => io::ErrorKind::NotFound,
        3 => io::ErrorKind::PermissionDenied,
        4 => io::ErrorKind::IsADirectory,
        5 => io::ErrorKind::AlreadyExists,
        6 => io::ErrorKind::NotADirectory,
        7 => io::ErrorKind::InvalidInput,
        _ => io::ErrorKind::Other,
    }
}

/// The whole file.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    match remote(path) {
        None => fs::read(path),
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_read {}", quote_path(&location.path)),
                b"",
            )
        }
    }
}

/// The whole file as text (invalid UTF-8 is an error, as in `std::fs`).
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let path = path.as_ref();
    String::from_utf8(read(path)?).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

/// At most `max` bytes from the start, and whether the file is longer.
pub fn read_limited(path: impl AsRef<Path>, max: u64) -> io::Result<(Vec<u8>, bool)> {
    let path = path.as_ref();
    let want = max.saturating_add(1);
    let mut bytes = match remote(path) {
        None => {
            use std::io::Read;
            let mut bytes = Vec::new();
            fs::File::open(path)?.take(want).read_to_end(&mut bytes)?;
            bytes
        }
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_head {} {want}", quote_path(&location.path)),
                b"",
            )?
        }
    };
    let longer = u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max;
    bytes.truncate(usize::try_from(max).unwrap_or(usize::MAX));
    Ok((bytes, longer))
}

/// At most the last `max` bytes.
pub fn read_tail(path: impl AsRef<Path>, max: u64) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    match remote(path) {
        None => {
            use std::io::{Read, Seek, SeekFrom};
            let mut file = fs::File::open(path)?;
            let len = file.metadata()?.len();
            file.seek(SeekFrom::Start(len.saturating_sub(max)))?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(bytes)
        }
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_tail {} {max}", quote_path(&location.path)),
                b"",
            )
        }
    }
}

/// How long a write here keeps trying while another program (an indexer, a
/// virus scanner, a git read of ours) has the file open or mapped.
const HELD_RETRY: Duration = Duration::from_secs(2);

/// Whether Windows refused a write because another program has the file open
/// or mapped: a sharing violation, a lock violation, a user-mapped section.
fn is_held(err: &io::Error) -> bool {
    cfg!(windows) && matches!(err.raw_os_error(), Some(32 | 33 | 1224))
}

/// `fs::write`, again while the file is held, for [`HELD_RETRY`].
fn write_local(path: &Path, contents: &[u8]) -> io::Result<()> {
    let started = Instant::now();
    loop {
        match fs::write(path, contents) {
            Err(err) if is_held(&err) && started.elapsed() < HELD_RETRY => {
                thread::sleep(Duration::from_millis(25));
            }
            result => return result,
        }
    }
}

/// The whole file, written to `to` as it comes: for files of any size.
/// `cancel` stops it (`Interrupted`); `to` then holds a part.
pub fn read_to(
    path: impl AsRef<Path>,
    to: &mut dyn io::Write,
    cancel: &CancelToken,
) -> io::Result<()> {
    let path = path.as_ref();
    let Some(location) = remote(path) else {
        let mut file = fs::File::open(path)?;
        return copy_until(&mut file, to, cancel);
    };
    let location = location?;
    let lost = |err: RemoteError| {
        let kind = match err {
            RemoteError::Connect(_) | RemoteError::Lost(_) => io::ErrorKind::NotConnected,
            RemoteError::Cancelled { .. } => io::ErrorKind::Interrupted,
        };
        io::Error::new(kind, err.to_string())
    };
    let code = format!("gb_read {}", quote_path(&location.path));
    let mut stream = ssh::stream(&location.host, &code, b"")
        .map_err(lost)?
        .cancel_with(cancel.clone());
    let copied = copy_until(&mut stream, to, cancel);
    // A write that failed here (the disk is full) stops the host's side; a
    // read that failed says why below.
    if copied.is_err() {
        stream.kill();
    }
    let ended = stream.finish();
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
    }
    match ended {
        Err(err @ (RemoteError::Lost(_) | RemoteError::Connect(_))) => Err(lost(err)),
        Err(err @ RemoteError::Cancelled { .. }) => copied.and(Err(lost(err))),
        Ok((0, _)) => copied,
        Ok((code, stderr)) => Err(io::Error::new(
            exit_kind(code),
            format!("{location}: {}", String::from_utf8_lossy(&stderr).trim()),
        )),
    }
}

fn copy_until(
    from: &mut dyn io::Read,
    to: &mut dyn io::Write,
    cancel: &CancelToken,
) -> io::Result<()> {
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        match from.read(&mut buffer)? {
            0 => return Ok(()),
            n => to.write_all(&buffer[..n])?,
        }
    }
}

/// The SHA-256 of `bytes`, in hex.
pub fn sha256_of(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Takes what is written to it as a hash.
struct HashWriter(Sha256);

impl io::Write for HashWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The SHA-256 of the file's content, in hex. A host works it out itself
/// where it has a tool for it (`sha256sum` or `shasum`), else sends the file.
pub fn sha256(path: impl AsRef<Path>, cancel: &CancelToken) -> io::Result<String> {
    let path = path.as_ref();
    if let Some(location) = remote(path) {
        let location = location?;
        let code = format!("gb_sha256 {}", quote_path(&location.path));
        let printed = call(&location, &code, b"")?;
        let printed = String::from_utf8_lossy(&printed);
        let hash = printed.split_whitespace().next().unwrap_or("");
        if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    let mut hash = HashWriter(Sha256::new());
    read_to(path, &mut hash, cancel)?;
    Ok(hex(&hash.0.finalize()))
}

/// Writes the whole file, creating or truncating it (its folder must
/// exist). A link stays one: the file it leads to is written. A file another
/// program holds for a moment (Windows) is tried again for two seconds.
pub fn write(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    match remote(path) {
        None => write_local(path, contents.as_ref()),
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_write {}", quote_path(&location.path)),
                contents.as_ref(),
            )
            .map(drop)
        }
    }
}

/// The folder programs keep their settings in on the host `repo` is on:
/// `$XDG_CONFIG_HOME`, else `~/.config`, of the login there.
pub fn host_config_dir(repo: &Path) -> io::Result<PathBuf> {
    let location = Location::parse(repo)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not on an SSH host"))?;
    let code = r#"printf '%s' "${XDG_CONFIG_HOME:-$HOME/.config}""#;
    let dir = call(&location, code, b"")?;
    let dir = PathBuf::from(String::from_utf8_lossy(&dir).into_owned());
    Ok(ssh::on_host_of(repo, dir))
}

/// The most files and bytes [`write_many`] sends a host in one request (a
/// larger file goes alone).
const WRITE_BATCH_FILES: usize = 64;
const WRITE_BATCH_BYTES: usize = 4 << 20;

/// [`write()`] of each file, in order, with a result per file; files on one
/// host go in few round trips. Once a host can't be reached, every file not
/// known to be written is `NotConnected`: those of the request it dropped in
/// may have been written.
pub fn write_many(files: &[(PathBuf, Vec<u8>)]) -> Vec<io::Result<()>> {
    let mut out: Vec<io::Result<()>> = Vec::with_capacity(files.len());
    while out.len() < files.len() {
        let rest = &files[out.len()..];
        let Some(first) = remote(&rest[0].0) else {
            out.push(write(&rest[0].0, &rest[0].1));
            continue;
        };
        let location = match first {
            Ok(location) => location,
            Err(err) => {
                out.push(Err(err));
                continue;
            }
        };
        let mut code = "gb_writemany".to_owned();
        let mut stdin = Vec::new();
        let mut count = 0;
        for (path, bytes) in rest.iter().take(WRITE_BATCH_FILES) {
            let same = Location::parse(path).filter(|l| l.host.key() == location.host.key());
            let Some(same) = same else { break };
            if count > 0 && stdin.len() + bytes.len() > WRITE_BATCH_BYTES {
                break;
            }
            code.push_str(&format!(" {} {}", quote_path(&same.path), bytes.len()));
            stdin.extend_from_slice(bytes);
            count += 1;
        }
        let done = call(&location, &code, &stdin);
        let codes: Vec<i32> = match &done {
            Ok(text) => String::from_utf8_lossy(text)
                .lines()
                .filter_map(|line| line.trim().parse().ok())
                .collect(),
            Err(_) => Vec::new(),
        };
        for (i, (path, _)) in rest.iter().take(count).enumerate() {
            out.push(match (&done, codes.get(i)) {
                (Err(err), _) => Err(io::Error::new(err.kind(), err.to_string())),
                (Ok(_), Some(0)) => Ok(()),
                (Ok(_), code) => {
                    let code = code.copied().unwrap_or(1);
                    Err(io::Error::new(
                        exit_kind(code),
                        format!("{}: exit {code}", path.display()),
                    ))
                }
            });
        }
        if done.is_err_and(|err| err.kind() == io::ErrorKind::NotConnected) {
            // The host is gone: don't wait for it once per batch.
            let gone = files[out.len()..]
                .iter()
                .take_while(|(path, _)| {
                    Location::parse(path).is_some_and(|l| l.host.key() == location.host.key())
                })
                .count();
            out.extend((0..gone).map(|_| {
                Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    format!("{location}: disconnected"),
                ))
            }));
        }
    }
    out
}

/// Metadata with links followed.
pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let path = path.as_ref();
    let Some(location) = remote(path) else {
        let meta = fs::metadata(path)?;
        let symlink = fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
        return Ok(Metadata {
            kind: if meta.is_dir() {
                FileKind::Dir
            } else if meta.is_file() {
                FileKind::File
            } else {
                FileKind::Other
            },
            len: meta.len(),
            modified: meta.modified().ok(),
            executable: local_executable(&meta),
            symlink,
        });
    };
    let location = location?;
    let out = call(
        &location,
        &format!("gb_stat {}", quote_path(&location.path)),
        b"",
    )?;
    parse_stat(&String::from_utf8_lossy(&out)).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{location}: unexpected stat output"),
        )
    })
}

#[cfg(unix)]
fn local_executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.is_file() && meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn local_executable(_meta: &fs::Metadata) -> bool {
    false
}

/// `gb_stat`'s line: `kind symlink size mtime mode` (mode in octal).
fn parse_stat(line: &str) -> Option<Metadata> {
    let mut words = line.split_whitespace();
    let kind = match words.next()? {
        "d" => FileKind::Dir,
        "f" => FileKind::File,
        _ => FileKind::Other,
    };
    let symlink = words.next()? == "1";
    let len = words.next()?.parse().ok()?;
    let seconds: u64 = words.next()?.parse().ok()?;
    let mode = u32::from_str_radix(words.next()?, 8).ok()?;
    Some(Metadata {
        kind,
        len,
        modified: UNIX_EPOCH.checked_add(Duration::from_secs(seconds)),
        executable: kind == FileKind::File && mode & 0o111 != 0,
        symlink,
    })
}

/// Where the symbolic link (or junction) `path` points, as it is written,
/// `/`-separated; an error when it is not a link.
pub fn link_target(path: impl AsRef<Path>) -> io::Result<String> {
    let path = path.as_ref();
    match remote(path) {
        None => {
            let target = fs::read_link(path)?.to_string_lossy().into_owned();
            Ok(if cfg!(windows) {
                let target = target.strip_prefix(r"\\?\").unwrap_or(&target);
                target.replace('\\', "/")
            } else {
                target
            })
        }
        Some(location) => {
            let location = location?;
            let path = quote_path(&location.path);
            let code = format!("[ -L {path} ] || exit 2; readlink {path}");
            let out = call(&location, &code, b"")?;
            let target = String::from_utf8_lossy(&out);
            Ok(target.strip_suffix('\n').unwrap_or(&target).to_owned())
        }
    }
}

/// The names in a folder (without `.` and `..`), in no set order.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<Vec<DirEntry>> {
    let path = path.as_ref();
    let Some(location) = remote(path) else {
        let mut entries = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let symlink = entry.file_type().is_ok_and(|t| t.is_symlink());
            let kind = match fs::metadata(entry.path()) {
                Ok(meta) if meta.is_dir() => FileKind::Dir,
                Ok(meta) if meta.is_file() => FileKind::File,
                _ => FileKind::Other,
            };
            entries.push(DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                kind,
                symlink,
            });
        }
        return Ok(entries);
    };
    let location = location?;
    let out = call(
        &location,
        &format!("gb_ls {}", quote_path(&location.path)),
        b"",
    )?;
    Ok(parse_listing(&out))
}

/// The folders in `path` (links to folders included), each with whether it
/// holds a repository (a `.git`, or a bare repository's `HEAD` and
/// `objects`), sorted by name: what Open on SSH host… completes. One round
/// trip on a host.
pub fn folders(path: impl AsRef<Path>) -> io::Result<Vec<(String, bool)>> {
    let path = path.as_ref();
    let mut out = match remote(path) {
        None => {
            let mut out = Vec::new();
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let full = entry.path();
                if full.is_dir() {
                    let repo = full.join(".git").exists()
                        || (full.join("HEAD").is_file() && full.join("objects").is_dir());
                    out.push((entry.file_name().to_string_lossy().into_owned(), repo));
                }
            }
            out
        }
        Some(location) => {
            let location = location?;
            let code = format!(
                r#"cd {} 2>/dev/null || exit 2
for d in * .[!.]* ..?*; do
  [ -d "$d" ] || continue
  if [ -e "$d/.git" ] || {{ [ -f "$d/HEAD" ] && [ -d "$d/objects" ]; }}; then
    printf 'r%s\000' "$d"
  else
    printf 'd%s\000' "$d"
  fi
done"#,
                quote_path(&location.path)
            );
            call(&location, &code, b"")?
                .split(|&b| b == 0)
                .filter(|record| record.len() > 1)
                .map(|record| {
                    (
                        String::from_utf8_lossy(&record[1..]).into_owned(),
                        record[0] == b'r',
                    )
                })
                .collect()
        }
    };
    out.sort();
    Ok(out)
}

/// `gb_ls`'s records: `<kind><l or -><name>\0`.
fn parse_listing(out: &[u8]) -> Vec<DirEntry> {
    out.split(|&b| b == 0)
        .filter(|record| record.len() > 2)
        .map(|record| DirEntry {
            kind: match record[0] {
                b'd' => FileKind::Dir,
                b'f' => FileKind::File,
                _ => FileKind::Other,
            },
            symlink: record[1] == b'l',
            name: String::from_utf8_lossy(&record[2..]).into_owned(),
        })
        .collect()
}

/// Deletes a file (or link); a folder is refused.
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    match remote(path) {
        None => fs::remove_file(path),
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_rm {}", quote_path(&location.path)),
                b"",
            )
            .map(drop)
        }
    }
}

/// Deletes a folder and everything in it.
pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    match remote(path) {
        None => fs::remove_dir_all(path),
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_rmtree {}", quote_path(&location.path)),
                b"",
            )
            .map(drop)
        }
    }
}

/// Renames `from` to `to`, replacing a file (or an empty folder) there.
/// Both must be on the same host.
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    match (remote(from), remote(to)) {
        (None, None) => fs::rename(from, to),
        (Some(a), Some(b)) => {
            let (a, b) = (a?, b?);
            if a.host.key() != b.host.key() {
                return Err(io::Error::new(
                    io::ErrorKind::CrossesDevices,
                    "a rename cannot move between hosts",
                ));
            }
            call(
                &a,
                &format!("gb_mv {} {}", quote_path(&a.path), quote_path(&b.path)),
                b"",
            )
            .map(drop)
        }
        _ => Err(io::Error::new(
            io::ErrorKind::CrossesDevices,
            "a rename cannot move between a host and this computer",
        )),
    }
}

/// Makes a folder and any missing parents.
pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    match remote(path) {
        None => fs::create_dir_all(path),
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_mkdir {}", quote_path(&location.path)),
                b"",
            )
            .map(drop)
        }
    }
}

/// The absolute path with links in its folders resolved; on a host, `~`
/// paths become absolute (`ssh://box/~/r` → `ssh://box/home/me/r`).
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let path = path.as_ref();
    match remote(path) {
        None => fs::canonicalize(path),
        Some(location) => {
            let location = location?;
            let out = call(
                &location,
                &format!("gb_real {}", quote_path(&location.path)),
                b"",
            )?;
            let resolved = String::from_utf8_lossy(&out)
                .trim_end_matches('\n')
                .to_owned();
            Ok(location.with_path(resolved).to_path_buf())
        }
    }
}

/// Whether the path exists (links followed); errors read as no. Where a
/// missing path means something (a file deleted, a worktree gone), use
/// [`try_exists`]: on a host that can't be reached it fails instead.
pub fn exists(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    metadata(path).is_ok()
}

/// Whether the path exists (links followed): `Ok(false)` only when it is
/// not there, an error when it can't be told (a host that can't be reached).
pub fn try_exists(path: impl AsRef<Path>) -> io::Result<bool> {
    absent_as_none(metadata(path)).map(|meta| meta.is_some())
}

/// `Ok(None)` for a path that is not there (or a link to nothing), the
/// value otherwise; other errors (no connection, no permission) stay errors.
pub fn absent_as_none<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Whether `path` is absolute: an `ssh://` URL always is (Windows takes one
/// for relative).
pub fn is_absolute(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    is_remote(path) || path.is_absolute()
}

/// The path as git on its machine sees it: a local path as it is, an
/// `ssh://` URL as its path on the host. For paths handed to git (in
/// `GIT_INDEX_FILE`, `-F <file>`, an editor command) when the files layer
/// wrote them.
pub fn host_path(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    match Location::parse(path) {
        Some(location) => PathBuf::from(location.path),
        None => path.to_path_buf(),
    }
}

/// Appends to the file, creating it (its folder must exist). On a host the
/// bytes arrive whole before one append is made, so a dropped connection
/// never leaves half of them.
pub fn append(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    match remote(path) {
        None => {
            use std::io::Write;
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?
                .write_all(contents.as_ref())
        }
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_append {}", quote_path(&location.path)),
                contents.as_ref(),
            )
            .map(drop)
        }
    }
}

/// Creates the file with `contents`, failing with `AlreadyExists` when it is
/// there (atomic: a lock file).
pub fn create_new(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    match remote(path) {
        None => {
            use std::io::Write;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?
                .write_all(contents.as_ref())
        }
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!("gb_create {}", quote_path(&location.path)),
                contents.as_ref(),
            )
            .map(drop)
        }
    }
}

/// Copies a file's bytes to `to`, replacing it. Both must be on the same
/// host; there the bytes stay on the host.
pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    match (remote(from), remote(to)) {
        (None, None) => fs::copy(from, to).map(drop),
        (Some(a), Some(b)) => {
            let (a, b) = (a?, b?);
            if a.host.key() != b.host.key() {
                return Err(io::Error::new(
                    io::ErrorKind::CrossesDevices,
                    "a copy cannot go between hosts",
                ));
            }
            call(
                &a,
                &format!("gb_cp {} {}", quote_path(&a.path), quote_path(&b.path)),
                b"",
            )
            .map(drop)
        }
        _ => Err(io::Error::new(
            io::ErrorKind::CrossesDevices,
            "a copy cannot go between a host and this computer",
        )),
    }
}

/// Sets or clears the execute bits (nothing on Windows).
pub fn set_executable(path: impl AsRef<Path>, executable: bool) -> io::Result<()> {
    let path = path.as_ref();
    match remote(path) {
        None => set_local_executable(path, executable),
        Some(location) => {
            let location = location?;
            call(
                &location,
                &format!(
                    "gb_chmodx {} {}",
                    quote_path(&location.path),
                    u8::from(executable)
                ),
                b"",
            )
            .map(drop)
        }
    }
}

#[cfg(unix)]
fn set_local_executable(path: &Path, executable: bool) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    let mode = perms.mode();
    perms.set_mode(if executable {
        mode | 0o111
    } else {
        mode & !0o111
    });
    fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
fn set_local_executable(path: &Path, _executable: bool) -> io::Result<()> {
    fs::metadata(path).map(drop)
}

/// A read of at most so many bytes: the bytes and whether more followed.
pub type Limited = (Vec<u8>, bool);

/// The files at `paths`, each its first `max` bytes and whether it is
/// longer (as [`read_limited`]), in order. Paths on one host take one round
/// trip together; an unreachable host fails the whole call.
pub fn read_many(paths: &[PathBuf], max: u64) -> io::Result<Vec<io::Result<Limited>>> {
    read_many_impl(paths, max, true)
}

/// [`read_many`] of regular files only: a symbolic link (followed or not)
/// is `InvalidInput`, as a folder is an error.
pub fn read_many_files(paths: &[PathBuf], max: u64) -> io::Result<Vec<io::Result<Limited>>> {
    read_many_impl(paths, max, false)
}

fn read_many_impl(
    paths: &[PathBuf],
    max: u64,
    links: bool,
) -> io::Result<Vec<io::Result<Limited>>> {
    let mut out: Vec<Option<io::Result<Limited>>> = paths.iter().map(|_| None).collect();
    for (location, group) in by_host(paths)? {
        let Some(location) = location else {
            for i in group {
                let path = &paths[i];
                out[i] = Some(
                    if !links
                        && fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
                    {
                        Err(io::Error::new(io::ErrorKind::InvalidInput, "a link"))
                    } else {
                        read_limited(path, max)
                    },
                );
            }
            continue;
        };
        let want = max.saturating_add(1);
        let mut code = format!("gb_readmany {} {want}", u8::from(links));
        let mut names = Vec::new();
        for &i in &group {
            let path = Location::parse(&paths[i])
                .map(|l| l.path)
                .unwrap_or_default();
            code.push(' ');
            code.push_str(&quote_path(&path));
            names.push(i);
        }
        let bytes = call(&location, &code, b"")?;
        let parsed = parse_many(&bytes, names.len()).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{location}: unexpected read output"),
            )
        })?;
        for (i, (code, mut data)) in names.into_iter().zip(parsed) {
            out[i] = Some(match code {
                0 => {
                    let longer = u64::try_from(data.len()).unwrap_or(u64::MAX) > max;
                    data.truncate(usize::try_from(max).unwrap_or(usize::MAX));
                    Ok((data, longer))
                }
                code => Err(io::Error::new(
                    exit_kind(code),
                    format!("{}: exit {code}", paths[i].display()),
                )),
            });
        }
    }
    Ok(out
        .into_iter()
        .map(|item| item.unwrap_or_else(|| Err(io::Error::other("not read"))))
        .collect())
}

/// [`metadata`] of each path, in order; paths on one host take one round
/// trip together, and an unreachable host fails the whole call.
pub fn metadata_many(paths: &[PathBuf]) -> io::Result<Vec<io::Result<Metadata>>> {
    let mut out: Vec<Option<io::Result<Metadata>>> = paths.iter().map(|_| None).collect();
    for (location, group) in by_host(paths)? {
        let Some(location) = location else {
            for i in group {
                out[i] = Some(metadata(&paths[i]));
            }
            continue;
        };
        let mut code = "gb_statmany".to_owned();
        for &i in &group {
            let path = Location::parse(&paths[i])
                .map(|l| l.path)
                .unwrap_or_default();
            code.push(' ');
            code.push_str(&quote_path(&path));
        }
        let text = call(&location, &code, b"")?;
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() != group.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{location}: unexpected stat output"),
            ));
        }
        for (i, line) in group.into_iter().zip(lines) {
            out[i] = Some(match line.strip_prefix("e ") {
                Some(code) => {
                    let code = code.trim().parse().unwrap_or(1);
                    Err(io::Error::new(
                        exit_kind(code),
                        format!("{}: exit {code}", paths[i].display()),
                    ))
                }
                None => parse_stat(line).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "unexpected stat output")
                }),
            });
        }
    }
    Ok(out
        .into_iter()
        .map(|item| item.unwrap_or_else(|| Err(io::Error::other("not read"))))
        .collect())
}

/// How files on a host looked at one moment (see [`host_stamp`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostStamp {
    paths: u64,
    stats: String,
}

/// A file changed this many seconds ago or less can change again without its
/// times (whole seconds) showing it.
const FRESH_SECONDS: u64 = 2;

/// The sizes, times and inodes of `paths` (all on one SSH host) in one round
/// trip: while it stays equal, none of them changed. `None` when they can't
/// say so: one is a folder (a submodule, a nested repository) or changed a
/// moment ago. A path that isn't there is left out.
pub fn host_stamp(paths: &[PathBuf]) -> io::Result<Option<HostStamp>> {
    use std::hash::{Hash, Hasher};
    let Some(text) = call_on_host("gb_stamps", paths)? else {
        return Ok(None);
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    paths.hash(&mut hasher);
    Ok(
        settled_stats(&String::from_utf8_lossy(&text)).map(|stats| HostStamp {
            paths: hasher.finish(),
            stats,
        }),
    )
}

/// Runs library call `name` with `paths` (all on one SSH host); `None`
/// without any.
fn call_on_host(name: &str, paths: &[PathBuf]) -> io::Result<Option<Vec<u8>>> {
    let mut host: Option<Location> = None;
    let mut code = name.to_owned();
    for path in paths {
        let location = remote(path).unwrap_or_else(|| {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("not on an SSH host: {}", path.display()),
            ))
        })?;
        code.push(' ');
        code.push_str(&quote_path(&location.path));
        host.get_or_insert(location);
    }
    host.map(|host| call(&host, &code, b"")).transpose()
}

/// How one file on a host looked at one moment (see [`host_file_stamps`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostFileStamp {
    /// No file is there.
    Gone,
    /// Its size, times and inode.
    At(String),
}

/// [`host_stamp`] of each of `paths` alone, in one round trip: `None` for
/// one whose stamp can't tell a later change.
pub fn host_file_stamps(paths: &[PathBuf]) -> io::Result<Vec<Option<HostFileStamp>>> {
    let text = call_on_host("gb_stampeach", paths)?.unwrap_or_default();
    Ok(file_stamps(&String::from_utf8_lossy(&text), paths.len()))
}

/// `gb_stampeach`'s output for `count` files: the host's time, a mark per
/// file (`1` a file, `0` none there, `x` something else), then
/// `size mtime ctime inode` per file marked `1`.
fn file_stamps(text: &str, count: usize) -> Vec<Option<HostFileStamp>> {
    let mut lines = text.lines();
    let now: Option<u64> = lines.next().and_then(|l| l.trim().parse().ok());
    let marks = lines.next().unwrap_or_default().as_bytes();
    let stats: Vec<&str> = lines.collect();
    let files = marks.iter().filter(|&&m| m == b'1').count();
    let Some(now) = now.filter(|_| marks.len() == count) else {
        return vec![None; count];
    };
    // One that went in between has no line: which one is not known.
    let complete = stats.len() == files;
    let mut stats = stats.into_iter().filter(|_| complete);
    marks
        .iter()
        .map(|mark| match mark {
            b'0' => Some(HostFileStamp::Gone),
            b'1' => {
                let line = stats.next()?;
                let changed: u64 = line.split_whitespace().nth(2)?.parse().ok()?;
                (changed.saturating_add(FRESH_SECONDS) < now)
                    .then(|| HostFileStamp::At(line.to_owned()))
            }
            _ => None,
        })
        .collect()
}

/// `gb_stamps`' lines after the first (the host's time): `size mtime ctime
/// inode` per file. `None` when a file is a folder (`d`), changed within
/// [`FRESH_SECONDS`] of the host's time or can't be read. The change time
/// decides: unlike the modification time, no program can set it back.
fn settled_stats(text: &str) -> Option<String> {
    let (now, stats) = text.split_once('\n')?;
    let now: u64 = now.trim().parse().ok()?;
    for line in stats.lines() {
        let changed: u64 = line.split_whitespace().nth(2)?.parse().ok()?;
        if changed.saturating_add(FRESH_SECONDS) >= now {
            return None;
        }
    }
    Some(stats.to_owned())
}

/// The paths' indexes grouped by host (`None`: local), in first-seen order.
type HostGroups = Vec<(Option<Location>, Vec<usize>)>;

fn by_host(paths: &[PathBuf]) -> io::Result<HostGroups> {
    let mut groups: HostGroups = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let location = remote(path).transpose()?;
        let key = location.as_ref().map(|l| l.host.key());
        match groups
            .iter_mut()
            .find(|(l, _)| l.as_ref().map(|l| l.host.key()) == key)
        {
            Some((_, group)) => group.push(i),
            None => groups.push((location, vec![i])),
        }
    }
    Ok(groups)
}

/// `gb_readmany`'s records: `<code> <length>\n<bytes>` per file.
fn parse_many(mut bytes: &[u8], count: usize) -> Option<Vec<(i32, Vec<u8>)>> {
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let newline = bytes.iter().position(|&b| b == b'\n')?;
        let head = std::str::from_utf8(&bytes[..newline]).ok()?;
        let (code, len) = head.split_once(' ')?;
        let (code, len): (i32, usize) = (code.parse().ok()?, len.parse().ok()?);
        let rest = &bytes[newline + 1..];
        if rest.len() < len {
            return None;
        }
        out.push((code, rest[..len].to_vec()));
        bytes = &rest[len..];
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_settle_once_their_change_times_are_old() {
        let old = "12 990 990 7\n0 2000 997 8\n";
        assert_eq!(settled_stats(&format!("1000\n{old}")).as_deref(), Some(old));
        assert_eq!(settled_stats("1000\n").as_deref(), Some(""));
        // Changed a moment ago (its modification time set back), a folder,
        // a clock that can't be read.
        assert_eq!(settled_stats("1000\n12 5 998 7\n"), None);
        assert_eq!(settled_stats("1000\nd\n12 990 990 7\n"), None);
        assert_eq!(settled_stats("?\n12 990 990 7\n"), None);
    }

    /// A git read of ours maps the file for a moment while a save, an undo
    /// or Replace all writes it.
    #[cfg(windows)]
    #[test]
    fn a_write_waits_for_a_file_held_for_a_moment() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("gitbello held ü {}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("held.txt");
        fs::write(&path, "before").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(is_held(&fs::write(&path, "refused").unwrap_err()));
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        write(&path, "after").unwrap();
        release.join().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "after");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn each_file_on_a_host_has_its_own_stamp() {
        let at = |line: &str| Some(HostFileStamp::At(line.to_owned()));
        // A file, none there, one changed a moment ago, a folder, a file.
        assert_eq!(
            file_stamps("1000\n101x1\n12 5 990 7\n4 5 998 8\n0 5 997 9\n", 5),
            [
                at("12 5 990 7"),
                Some(HostFileStamp::Gone),
                None,
                None,
                at("0 5 997 9")
            ]
        );
        assert_eq!(file_stamps("1000\n0\n", 1), [Some(HostFileStamp::Gone)]);
        // One went before its line, a clock that can't be read, no answer.
        assert_eq!(file_stamps("1000\n11\n12 5 990 7\n", 2), [None, None]);
        assert_eq!(file_stamps("?\n1\n12 5 990 7\n", 1), [None]);
        assert_eq!(file_stamps("", 1), [None]);
    }

    #[test]
    fn parses_stat_lines_and_listings() {
        let meta = parse_stat("f 0 1234 1700000000 755\n").unwrap();
        assert_eq!(meta.kind, FileKind::File);
        assert_eq!(meta.len, 1234);
        assert!(meta.executable && !meta.symlink);
        assert_eq!(
            meta.modified,
            UNIX_EPOCH.checked_add(Duration::from_secs(1_700_000_000))
        );
        let dir = parse_stat("d 1 4096 1 755").unwrap();
        assert!(dir.is_folder() && dir.symlink && !dir.executable);
        assert_eq!(parse_stat("f 0 x 1 644"), None);

        let listing = parse_listing(b"f-a b\0dlsrc\0o-\xff\0d-.git\0");
        assert_eq!(
            listing,
            vec![
                DirEntry {
                    name: "a b".to_owned(),
                    kind: FileKind::File,
                    symlink: false
                },
                DirEntry {
                    name: "src".to_owned(),
                    kind: FileKind::Dir,
                    symlink: true
                },
                DirEntry {
                    name: "\u{fffd}".to_owned(),
                    kind: FileKind::Other,
                    symlink: false
                },
                DirEntry {
                    name: ".git".to_owned(),
                    kind: FileKind::Dir,
                    symlink: false
                },
            ]
        );
    }
}
