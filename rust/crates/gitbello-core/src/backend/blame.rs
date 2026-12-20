//! Blame's git reads: the text to blame, the blocks
//! `git blame --incremental` reports, and the last commit that changed
//! some paths before a revision.

use crate::files;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{read_limited, unexpected, CliBackend, Limited};
use crate::blame::{BlameBlock, BlameOptions, BlameParser, BlameSource, BLAME_ARGS};
use crate::blame_skips::{parse_ignore_revs, IGNORE_REVS_FILE};
use crate::git::{CancelToken, GitError, GitErrorKind};

const READ_CHUNK: usize = 64 * 1024;
/// More skipped commits than this go to git in a file, not as arguments
/// (Windows caps a command line at 32,767 characters).
const SKIP_ARGS_MAX: usize = 200;

/// A file of skipped commits for one blame, removed when dropped.
struct SkipFile(PathBuf);

impl SkipFile {
    /// In the local temp folder, or in the git dir on the repository's
    /// host (git reads it there).
    fn write(
        backend: &CliBackend,
        toplevel: &Path,
        skip: &[String],
        cancel: &CancelToken,
    ) -> Result<Self, GitError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "gitbello-blame-skips-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = if crate::files::is_remote(toplevel) {
            backend.git_file(toplevel, &name, cancel)?
        } else {
            std::env::temp_dir().join(name)
        };
        let mut text = skip.join("\n");
        text.push('\n');
        files::write(&path, text).map_err(|err| {
            GitError::new(
                format!("write {}", path.display()),
                GitErrorKind::Io,
                err.to_string(),
            )
        })?;
        Ok(Self(path))
    }
}

impl Drop for SkipFile {
    fn drop(&mut self) {
        let _ = files::remove_file(&self.0);
    }
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A revision never reaches git as a flag.
fn checked_rev<'a>(command: &str, rev: &'a str) -> Result<&'a str, GitError> {
    let rev = rev.trim();
    if rev.is_empty() || rev.starts_with('-') {
        return Err(GitError::new(
            format!("{command} {rev}"),
            GitErrorKind::UnknownRevision,
            format!("unknown revision `{rev}`"),
        ));
    }
    Ok(rev)
}

impl CliBackend {
    pub(super) fn read_blame_source(
        &self,
        toplevel: &Path,
        rev: Option<&str>,
        path: &Path,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<BlameSource, GitError> {
        let Some(rev) = rev else {
            let file = toplevel.join(path);
            let io_error = |err: std::io::Error| {
                GitError::new(
                    format!("read {}", file.display()),
                    GitErrorKind::Io,
                    err.to_string(),
                )
            };
            let meta = match files::metadata(&file) {
                Ok(meta) if meta.is_regular_file() => meta,
                Ok(_) => return Ok(BlameSource::Missing),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(BlameSource::Missing)
                }
                Err(err) => return Err(io_error(err)),
            };
            if meta.len > limit as u64 {
                return Ok(BlameSource::TooLarge(meta.len));
            }
            return files::read(&file).map(BlameSource::Text).map_err(io_error);
        };
        let rev = checked_rev("cat-file", rev)?;
        let object = format!("{rev}:{}", slashed(path));
        let stream = self
            .runner
            .read(toplevel)
            .args(["cat-file", "blob", &object])
            .stream()?;
        Ok(match read_limited(stream, limit, cancel)? {
            Limited::Read(text) => BlameSource::Text(text),
            Limited::TooLarge(bytes) => BlameSource::TooLarge(bytes as u64),
            Limited::Cancelled => {
                return Err(GitError::new(
                    "cat-file",
                    GitErrorKind::Cancelled,
                    "cancelled",
                ))
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn stream_blame(
        &self,
        toplevel: &Path,
        rev: Option<&str>,
        path: &Path,
        options: BlameOptions,
        skip: &[String],
        cancel: &CancelToken,
        sink: &mut dyn FnMut(BlameBlock),
    ) -> Result<(), GitError> {
        // gitbello reads the ignore files itself: `--no-ignore-revs-file`
        // drops the ones git's config names before git opens them (an
        // empty `--ignore-revs-file=` doesn't: git sorts its list, so the
        // empty name comes first and clears nothing, and a missing or
        // broken configured file fails the blame). The line diff is the
        // one the app's diffs run, so a line's blame agrees with its hunk.
        let mut cmd = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(BLAME_ARGS)
            .args(options.args())
            .args(self.algorithm(toplevel, cancel).arg())
            .arg("--no-ignore-revs-file");
        let mut _skip_file = None;
        if skip.len() > SKIP_ARGS_MAX {
            let file = SkipFile::write(self, toplevel, skip, cancel)?;
            cmd = cmd.arg(format!(
                "--ignore-revs-file={}",
                files::host_path(&file.0).display()
            ));
            _skip_file = Some(file);
        } else {
            for oid in skip {
                cmd = cmd.arg(format!("--ignore-rev={}", checked_rev("blame", oid)?));
            }
        }
        if let Some(rev) = rev {
            cmd = cmd.arg(checked_rev("blame", rev)?);
        }
        let mut stream = cmd.arg("--").arg(path).stream()?;
        let command = stream.command().to_owned();
        let mut parser = BlameParser::new();
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            if cancel.is_cancelled() {
                stream.kill();
                return stream.finish();
            }
            let n = match stream.read(&mut buf) {
                Ok(n) => n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(GitError::new(&command, GitErrorKind::Io, err.to_string())),
            };
            if n == 0 {
                break;
            }
            if let Err(err) = parser.feed(&buf[..n], sink) {
                stream.kill();
                return Err(unexpected(&[command.as_str()], err));
            }
        }
        // git's own error first: a failed blame ends mid-block.
        stream.finish()?;
        parser
            .finish()
            .map_err(|err| unexpected(&[command.as_str()], err))
    }

    pub(super) fn read_blame_ignore_revs(
        &self,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<BTreeSet<String>, GitError> {
        let mut files = vec![toplevel.join(IGNORE_REVS_FILE)];
        let configured = match self
            .runner
            .read(toplevel)
            .args(["config", "--get-all", "--type=path", "blame.ignoreRevsFile"])
            .cancel_token(cancel)
            .run()
        {
            Ok(out) => out.stdout_text(),
            // Exit code 1: not set.
            Err(err) if err.exit_code == Some(1) => String::new(),
            Err(err) => return Err(err),
        };
        for line in configured.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let file = toplevel.join(line);
            if !files.contains(&file) {
                files.push(file);
            }
        }
        let mut revs = Vec::new();
        for file in &files {
            if let Ok(text) = files::read_to_string(file) {
                revs.extend(parse_ignore_revs(&text));
            }
        }
        if revs.is_empty() {
            return Ok(BTreeSet::new());
        }
        // Abbreviated hashes and tags become full commit hashes.
        let mut input = String::new();
        for rev in &revs {
            input.push_str(rev);
            input.push_str("^{commit}\n");
        }
        let out = self
            .runner
            .read(toplevel)
            .args(["cat-file", "--batch-check=%(objectname) %(objecttype)"])
            .stdin(input.into_bytes())
            .cancel_token(cancel)
            .run()?;
        Ok(out
            .stdout_text()
            .lines()
            .filter_map(|line| {
                let (oid, kind) = line.split_once(' ')?;
                (kind.trim() == "commit").then(|| oid.to_owned())
            })
            .collect())
    }

    pub(super) fn find_last_change(
        &self,
        toplevel: &Path,
        rev: &str,
        paths: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        let rev = checked_rev("log", rev)?;
        if paths.is_empty() {
            return Ok(None);
        }
        let mut cmd = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["log", "-1", "--format=%H", "--no-follow", rev, "--"]);
        for path in paths {
            cmd = cmd.arg(path);
        }
        let out = cmd.cancel_token(cancel).run()?;
        let oid = out.stdout_text().trim().to_owned();
        Ok((!oid.is_empty()).then_some(oid))
    }
}
