//! Reads for All files mode that cover many files with one git process
//! each: the diffs of a chunk of files that share their two sides (one
//! `git diff-tree` between two commits or trees, split per file; for
//! Compare's Versions pairs one interdiff read, split per path) and a list
//! of blobs (one `git cat-file --batch`). They read git's output as it
//! streams, so a large chunk is never held twice.

use std::io::Read;
use std::path::Path;

use super::{CliBackend, DIFF_TREE_ARGS};
use crate::diff::{parse_diff, DiffContent, DiffKind, DiffTarget, FileDiff};
use crate::git::{CancelToken, GitError, GitErrorKind, GitStream};

/// One file's diff out of a chunk read (see
/// [`super::GitBackend::commit_file_diffs`]).
#[derive(Debug, Clone)]
pub enum ChunkDiff {
    /// Its section of the chunk's output: the diff, or
    /// [`FileDiff::too_large`] when the section passed the limit.
    Read(Box<FileDiff>),
    /// It has to be read alone, and why: no section matched it, it is
    /// binary (read alone, it may be decoded), or the chunk was too large.
    Alone(&'static str),
}

/// Why a file of a chunk is read alone.
pub const ALONE_UNMATCHED: &str = "no section matched";
pub const ALONE_BINARY: &str = "binary";
pub const ALONE_CHUNK_TOO_LARGE: &str = "chunk too large";
pub const ALONE_NOT_COMMIT: &str = "not a commit file";

const READ_CHUNK: usize = 64 * 1024;

impl CliBackend {
    pub(super) fn read_commit_file_diffs(
        &self,
        toplevel: &Path,
        targets: &[DiffTarget],
        limit: usize,
        cap: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<ChunkDiff>, GitError> {
        let Some(first) = targets.first() else {
            return Ok(Vec::new());
        };
        if first.kind == DiffKind::Interdiff {
            return self.read_interdiff_chunk(toplevel, targets, limit, cancel);
        }
        if first.kind == DiffKind::Head {
            return self.read_head_chunk(toplevel, targets, limit, cap, cancel);
        }
        let Some(side) = first.commit.as_ref() else {
            return Ok(alone(targets.len(), ALONE_NOT_COMMIT));
        };
        let ignore_whitespace = first.ignore_whitespace && first.kind.ignores_whitespace();
        // One read covers files of one commit diffed the same way.
        let same = |t: &DiffTarget| {
            t.kind == DiffKind::Commit
                && t.commit.as_ref() == Some(side)
                && (t.ignore_whitespace && t.kind.ignores_whitespace()) == ignore_whitespace
        };
        if !targets.iter().all(same) {
            return Ok(alone(targets.len(), ALONE_NOT_COMMIT));
        }
        let algorithm = self.algorithm(toplevel, cancel).arg();
        let mut cmd = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(DIFF_TREE_ARGS)
            .args(algorithm);
        cmd = match &side.parent {
            Some(parent) => cmd.args([parent, &side.oid]),
            None => cmd.args(["--root", &side.oid]),
        };
        if ignore_whitespace {
            cmd = cmd.arg("-w");
        }
        self.read_sections(cmd, targets, limit, cap, ignore_whitespace, cancel)
    }

    /// The diffs of tracked files against HEAD in the working tree (not
    /// moves, whose new path git does not see): one `git diff HEAD`.
    fn read_head_chunk(
        &self,
        toplevel: &Path,
        targets: &[DiffTarget],
        limit: usize,
        cap: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<ChunkDiff>, GitError> {
        let plain = |t: &DiffTarget| {
            t.kind == DiffKind::Head && t.original_path.is_none() && !t.ignore_whitespace
        };
        if !targets.iter().all(plain) {
            return Ok(alone(targets.len(), ALONE_NOT_COMMIT));
        }
        let algorithm = self.algorithm(toplevel, cancel).arg();
        let cmd = self
            .runner
            .read(toplevel)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(super::DIFF_ARGS)
            .args(algorithm)
            .arg("HEAD");
        self.read_sections(cmd, targets, limit, cap, false, cancel)
    }

    /// Runs `cmd` over `targets`' paths and splits its output per file.
    fn read_sections(
        &self,
        mut cmd: crate::git::GitCommand,
        targets: &[DiffTarget],
        limit: usize,
        cap: usize,
        ignore_whitespace: bool,
        cancel: &CancelToken,
    ) -> Result<Vec<ChunkDiff>, GitError> {
        cmd = cmd.arg("--");
        for target in targets {
            if let Some(original) = &target.original_path {
                cmd = cmd.arg(original);
            }
            cmd = cmd.arg(&target.path);
        }
        let mut stream = cmd.stream()?;
        let mut sections = Sections::new(limit);
        let mut found: Vec<Option<ChunkDiff>> = vec![None; targets.len()];
        let headers: Vec<Vec<u8>> = targets.iter().map(header_line).collect();
        let mut chunk = vec![0u8; READ_CHUNK];
        let mut total = 0usize;
        loop {
            if cancel.is_cancelled() {
                return cancelled(&mut stream);
            }
            let n = stream.read(&mut chunk).map_err(|err| {
                GitError::new(stream.command(), GitErrorKind::Io, err.to_string())
            })?;
            if n == 0 {
                break;
            }
            total += n;
            if total > cap {
                // Stopped on purpose: how git ends does not matter.
                stream.kill();
                let _ = stream.finish();
                return Ok(alone(targets.len(), ALONE_CHUNK_TOO_LARGE));
            }
            sections.feed(&chunk[..n]);
            place(&mut sections, &headers, &mut found, ignore_whitespace);
        }
        stream.finish()?;
        sections.end();
        place(&mut sections, &headers, &mut found, ignore_whitespace);
        Ok(found
            .into_iter()
            .map(|f| f.unwrap_or(ChunkDiff::Alone(ALONE_UNMATCHED)))
            .collect())
    }

    /// The interdiffs of a Versions pair's files: one `git range-diff` of
    /// the pair, split per file (an empty diff where the patches agree).
    fn read_interdiff_chunk(
        &self,
        toplevel: &Path,
        targets: &[DiffTarget],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<ChunkDiff>, GitError> {
        let side = targets.first().and_then(|t| t.commit.as_ref());
        let same = |t: &DiffTarget| t.kind == DiffKind::Interdiff && t.commit.as_ref() == side;
        let Some(side) = side.filter(|_| targets.iter().all(same)) else {
            return Ok(alone(targets.len(), ALONE_NOT_COMMIT));
        };
        let old = side.parent.as_deref().unwrap_or_default();
        let sections = self.interdiff_sections(toplevel, old, &side.oid, cancel)?;
        Ok(targets
            .iter()
            .map(|target| {
                let Some(section) = sections.iter().find(|s| s.path == target.path) else {
                    return ChunkDiff::Read(Box::default());
                };
                let bytes: usize = section.lines.iter().map(|l| l.text.len() + 2).sum();
                if bytes > limit {
                    return ChunkDiff::Read(Box::new(FileDiff::too_large(bytes)));
                }
                match section.file_diff() {
                    Ok(diff) => ChunkDiff::Read(Box::new(diff)),
                    Err(_) => ChunkDiff::Alone(ALONE_UNMATCHED),
                }
            })
            .collect())
    }

    pub(super) fn read_blobs(
        &self,
        repo: &Path,
        oids: &[String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<Option<Vec<u8>>>, GitError> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        // One object a line: an oid never holds a line break.
        let mut input = String::with_capacity(oids.len() * 41);
        for oid in oids {
            input.push_str(oid);
            input.push('\n');
        }
        let mut stream = self
            .runner
            .read(repo)
            .args(["cat-file", "--batch"])
            .stdin(input)
            .stream()?;
        let mut batch = Batch::new(limit);
        let mut chunk = vec![0u8; READ_CHUNK];
        loop {
            if cancel.is_cancelled() {
                return cancelled(&mut stream);
            }
            let n = stream.read(&mut chunk).map_err(|err| {
                GitError::new(stream.command(), GitErrorKind::Io, err.to_string())
            })?;
            if n == 0 {
                break;
            }
            if let Err(detail) = batch.feed(&chunk[..n]) {
                let command = stream.command().to_owned();
                stream.kill();
                let _ = stream.finish();
                return Err(GitError::new(
                    command,
                    GitErrorKind::UnexpectedOutput,
                    detail,
                ));
            }
        }
        let command = stream.command().to_owned();
        stream.finish()?;
        if batch.blobs.len() != oids.len() || !batch.at_header() {
            return Err(GitError::new(
                command,
                GitErrorKind::UnexpectedOutput,
                "cat-file output cut short",
            ));
        }
        Ok(batch.blobs)
    }
}

fn alone(count: usize, why: &'static str) -> Vec<ChunkDiff> {
    vec![ChunkDiff::Alone(why); count]
}

fn cancelled<T>(stream: &mut GitStream) -> Result<T, GitError> {
    stream.kill();
    let command = stream.command().to_owned();
    Err(GitError::new(command, GitErrorKind::Cancelled, "cancelled"))
}

/// The `diff --git` line git prints for `target` (with
/// `core.quotepath=false`; a path git quotes matches no section and is
/// read alone).
fn header_line(target: &DiffTarget) -> Vec<u8> {
    let source = target.original_path.as_deref().unwrap_or(&target.path);
    let mut line = b"diff --git a/".to_vec();
    line.extend_from_slice(&path_bytes(source));
    line.extend_from_slice(b" b/");
    line.extend_from_slice(&path_bytes(&target.path));
    line
}

fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().replace('\\', "/").into_bytes()
    }
}

/// Parses the finished sections and stores each with the target its
/// header names.
fn place(
    sections: &mut Sections,
    headers: &[Vec<u8>],
    found: &mut [Option<ChunkDiff>],
    ignore_whitespace: bool,
) {
    for section in sections.done.drain(..) {
        let Some(i) = headers
            .iter()
            .zip(found.iter())
            .position(|(h, f)| f.is_none() && *h == section.first_line)
        else {
            continue;
        };
        found[i] = Some(match section.bytes {
            None => ChunkDiff::Read(Box::new(FileDiff::too_large(section.len))),
            Some(bytes) => match parse_diff(&bytes) {
                Ok(mut diff) => match diff.content {
                    DiffContent::Binary { .. } => ChunkDiff::Alone(ALONE_BINARY),
                    _ => {
                        if ignore_whitespace && diff.content == DiffContent::Text {
                            diff.forget_endings();
                        }
                        ChunkDiff::Read(Box::new(diff))
                    }
                },
                Err(_) => ChunkDiff::Alone(ALONE_UNMATCHED),
            },
        });
    }
}

/// A file's part of a multi-file diff.
#[derive(Debug, PartialEq, Eq)]
struct Section {
    /// Its `diff --git` line, without the line break.
    first_line: Vec<u8>,
    /// Its bytes; `None` once they passed the limit (then only counted).
    bytes: Option<Vec<u8>>,
    len: usize,
}

/// Splits a multi-file diff as it streams in, at each `diff --git` line.
struct Sections {
    limit: usize,
    /// The unfinished last line.
    line: Vec<u8>,
    current: Option<Section>,
    done: Vec<Section>,
}

impl Sections {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            line: Vec::new(),
            current: None,
            done: Vec::new(),
        }
    }

    fn feed(&mut self, mut bytes: &[u8]) {
        while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
            if self.line.is_empty() {
                self.push_line(&bytes[..=end]);
            } else {
                let mut line = std::mem::take(&mut self.line);
                line.extend_from_slice(&bytes[..=end]);
                self.push_line(&line);
            }
            bytes = &bytes[end + 1..];
        }
        self.line.extend_from_slice(bytes);
    }

    /// The output ended: the last line and section are done.
    fn end(&mut self) {
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.push_line(&line);
        }
        if let Some(section) = self.current.take() {
            self.done.push(section);
        }
    }

    fn push_line(&mut self, line: &[u8]) {
        if line.starts_with(b"diff --git ") {
            if let Some(section) = self.current.take() {
                self.done.push(section);
            }
            let first = line.strip_suffix(b"\n").unwrap_or(line);
            let first = first.strip_suffix(b"\r").unwrap_or(first);
            self.current = Some(Section {
                first_line: first.to_vec(),
                bytes: Some(Vec::new()),
                len: 0,
            });
        }
        // Anything before the first section (nothing, in practice) is left.
        let Some(section) = self.current.as_mut() else {
            return;
        };
        section.len += line.len();
        if section.len > self.limit {
            section.bytes = None;
        } else if let Some(bytes) = section.bytes.as_mut() {
            bytes.extend_from_slice(line);
        }
    }
}

/// Reads `cat-file --batch` output as it streams in: each object's
/// `<oid> <type> <size>` line (or `<oid> missing`), its bytes and a line
/// break.
struct Batch {
    limit: usize,
    header: Vec<u8>,
    /// Bytes of the current object still to come, and what is kept of it
    /// (nothing past the limit, or for anything but a blob).
    body: Option<(usize, Option<Vec<u8>>)>,
    /// The line break after an object's bytes is next.
    newline: bool,
    blobs: Vec<Option<Vec<u8>>>,
}

impl Batch {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            header: Vec::new(),
            body: None,
            newline: false,
            blobs: Vec::new(),
        }
    }

    fn at_header(&self) -> bool {
        self.body.is_none() && !self.newline && self.header.is_empty()
    }

    fn feed(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        while !bytes.is_empty() {
            if self.newline {
                if bytes[0] != b'\n' {
                    return Err("cat-file: no line break after an object".to_owned());
                }
                self.newline = false;
                bytes = &bytes[1..];
                continue;
            }
            if let Some((remaining, kept)) = self.body.as_mut() {
                let n = (*remaining).min(bytes.len());
                if let Some(kept) = kept.as_mut() {
                    kept.extend_from_slice(&bytes[..n]);
                }
                *remaining -= n;
                bytes = &bytes[n..];
                if *remaining == 0 {
                    let (_, kept) = self.body.take().unwrap_or((0, None));
                    self.blobs.push(kept);
                    self.newline = true;
                }
                continue;
            }
            let Some(end) = bytes.iter().position(|&b| b == b'\n') else {
                self.header.extend_from_slice(bytes);
                return Ok(());
            };
            self.header.extend_from_slice(&bytes[..end]);
            bytes = &bytes[end + 1..];
            let header = String::from_utf8_lossy(&std::mem::take(&mut self.header)).into_owned();
            let mut fields = header.split(' ');
            let (_oid, kind, size) = (fields.next(), fields.next(), fields.next());
            let (Some(kind), Some(size)) = (kind, size) else {
                // `<oid> missing` (or `ambiguous`).
                self.blobs.push(None);
                continue;
            };
            let size: usize = size
                .trim()
                .parse()
                .map_err(|_| format!("cat-file: bad header {header:?}"))?;
            let keep = kind == "blob" && size <= self.limit;
            if size == 0 {
                self.blobs.push(keep.then(Vec::new));
                self.newline = true;
                continue;
            }
            self.body = Some((size, keep.then(|| Vec::with_capacity(size))));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &[u8] = b"diff --git a/a.txt b/a.txt
index 1111111..2222222 100644
--- a/a.txt
+++ b/a.txt
@@ -1 +1 @@
-one
+two
diff --git a/old name.txt b/new name.txt
similarity index 90%
rename from old name.txt
rename to new name.txt
";

    fn split(bytes: &[u8], step: usize, limit: usize) -> Vec<Section> {
        let mut sections = Sections::new(limit);
        for part in bytes.chunks(step) {
            sections.feed(part);
        }
        sections.end();
        sections.done
    }

    #[test]
    fn sections_split_at_each_file_whatever_the_reads() {
        for step in [1, 3, 7, 64, TWO.len()] {
            let sections = split(TWO, step, usize::MAX);
            assert_eq!(sections.len(), 2, "step {step}");
            assert_eq!(sections[0].first_line, b"diff --git a/a.txt b/a.txt");
            assert_eq!(
                sections[1].first_line,
                b"diff --git a/old name.txt b/new name.txt"
            );
            let joined: Vec<u8> = sections
                .iter()
                .flat_map(|s| s.bytes.clone().unwrap_or_default())
                .collect();
            assert_eq!(joined, TWO, "step {step}");
        }
    }

    #[test]
    fn a_section_past_the_limit_keeps_only_its_size() {
        // TWO with its first file grown past the second.
        let at = TWO
            .windows(15)
            .position(|w| w == b"diff --git a/ol")
            .unwrap();
        let mut bytes = TWO[..at].to_vec();
        bytes.extend_from_slice(
            &b"+more
"
            .repeat(30),
        );
        let first_len = bytes.len();
        bytes.extend_from_slice(&TWO[at..]);
        let second_len = bytes.len() - first_len;
        assert!(first_len > second_len);
        // The limit lets the second section in and not the first.
        let sections = split(&bytes, 5, second_len);
        assert_eq!(sections[0].bytes, None, "the first file is over the limit");
        assert_eq!(sections[0].len, first_len);
        assert_eq!(sections[1].bytes.as_deref(), Some(&bytes[first_len..]));
    }

    #[test]
    fn header_lines_name_the_rename_source_first() {
        let target = DiffTarget {
            kind: DiffKind::Commit,
            path: "new name.txt".into(),
            original_path: Some("old name.txt".into()),
            commit: None,
            ignore_whitespace: false,
        };
        assert_eq!(
            header_line(&target),
            b"diff --git a/old name.txt b/new name.txt"
        );
    }

    #[test]
    fn batch_reads_blobs_missing_ones_and_skips_large_ones() {
        let output = b"aaa blob 3\none\nbbb missing\nccc blob 12\nhello world!\nddd tree 4\nxxxx\neee blob 0\n\n";
        for step in [1, 2, 5, output.len()] {
            let mut batch = Batch::new(5);
            for part in output.chunks(step) {
                batch.feed(part).unwrap();
            }
            assert!(batch.at_header(), "step {step}");
            assert_eq!(
                batch.blobs,
                [Some(b"one".to_vec()), None, None, None, Some(Vec::new())],
                "step {step}"
            );
        }
    }
}
