//! Apply patch (docs/APPLY_PATCH.md): reading a patch file back. A plain
//! diff (`git diff`, Save as patch of a comparison) goes to the working copy
//! with `git apply`; a mailbox (`git format-patch`, Save as patch of
//! commits) becomes commits with `git am`, or its changes alone with
//! `git apply`. This module reads what a patch holds and what git's checks
//! said; the git calls live in the backend.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::repo::{git_path, text};

/// Job label of [`crate::runtime::Runtime::load_patch_check`].
pub const PATCH_CHECK_JOB_LABEL: &str = "check patch";
/// Job label of [`crate::runtime::Runtime::apply_patch_file`].
pub const APPLY_PATCH_JOB_LABEL: &str = "apply patch";

/// The largest patch read (all dropped files together).
pub const MAX_PATCH_BYTES: u64 = 64 * 1024 * 1024;

/// Bytes of a file [`looks_like_patch`] needs.
pub const SNIFF_BYTES: usize = 64 * 1024;

/// How a patch is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchFormat {
    /// A plain diff: changes only.
    Diff,
    /// One or more mails from `git format-patch`: commits with their
    /// authors and messages.
    Mailbox,
}

/// How to apply a patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyHow {
    /// The changes go into the working copy (`git apply`).
    Changes,
    /// Each mail becomes a commit on HEAD (`git am --3way`).
    Commits,
}

/// What a file of the patch does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchFileChange {
    Added,
    Deleted,
    Modified,
    Renamed,
    Copied,
}

/// One file the patch changes (several mails touching it count once).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchFile {
    /// Repository-relative, `/`-separated, as the patch names it after
    /// `-p1`.
    pub path: PathBuf,
    /// The name it had before a rename or copy.
    pub old_path: Option<PathBuf>,
    pub change: PatchFileChange,
    pub added: u32,
    pub removed: u32,
    pub binary: bool,
}

/// One mail of a mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchCommit {
    /// The subject without `[PATCH n/m]`.
    pub subject: String,
    /// The author's name (or address when the mail has no name).
    pub author: String,
}

/// What a patch holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPatch {
    pub format: PatchFormat,
    /// The mails, in order (empty for a plain diff).
    pub commits: Vec<PatchCommit>,
    pub files: Vec<PatchFile>,
}

impl ParsedPatch {
    /// Every path the patch touches, renamed files under both names.
    pub fn paths(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for file in &self.files {
            for path in std::iter::once(&file.path).chain(&file.old_path) {
                if !out.contains(path) {
                    out.push(path.clone());
                }
            }
        }
        out
    }
}

/// Why `git apply --check` refused a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchFailure {
    /// Its lines are not where the patch expects them.
    DoesNotApply,
    /// The patch adds it but it is already there.
    AlreadyExists,
    /// The patch changes it but it is not there.
    Missing,
    /// The working copy differs from the index (3-way needs them equal).
    DiffersFromIndex,
    /// git's own words.
    Other(String),
}

/// What git's checks said about applying a patch to the working copy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApplyCheck {
    /// Files `git apply --check` refused, with why; empty when it applies.
    pub failing: Vec<(PathBuf, PatchFailure)>,
    /// git's error that names no file (a corrupt patch), if any.
    pub error: Option<String>,
    /// When it does not apply cleanly: `Some(files left conflicted)` when
    /// `git apply --3way` can apply it (with conflicts), `None` when that
    /// fails too.
    pub three_way: Option<Vec<PathBuf>>,
}

impl ApplyCheck {
    pub fn is_clean(&self) -> bool {
        self.failing.is_empty() && self.error.is_none()
    }

    /// Whether it can be applied at all (cleanly or with conflicts).
    pub fn applies(&self) -> bool {
        self.is_clean() || self.three_way.is_some()
    }
}

/// A patch read and checked (the form's contents).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchCheck {
    /// The files it was read from, in the order applied.
    pub sources: Vec<PathBuf>,
    pub patch: ParsedPatch,
    pub check: ApplyCheck,
}

/// Why a mailbox cannot become commits now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitsBlock {
    /// `git am` refuses a dirty index.
    StagedChanges,
    /// Uncommitted edits to files the patch changes.
    EditedFiles(Vec<PathBuf>),
}

/// Whether the start of a file reads as a diff or a mailbox (any extension).
pub fn looks_like_patch(head: &[u8]) -> bool {
    let head = &head[..head.len().min(SNIFF_BYTES)];
    let mut previous: &[u8] = b"";
    for line in head.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b"diff --git ") || is_mbox_separator(line) {
            return true;
        }
        if line.starts_with(b"+++ ") && previous.starts_with(b"--- ") {
            return true;
        }
        previous = line;
    }
    false
}

/// Reads the files of a patch, in file-name order, as one patch (the way
/// `git am *.patch` reads a series). An error names the file.
pub fn read_patch_files(paths: &[PathBuf]) -> Result<(Vec<PathBuf>, Vec<u8>), String> {
    let mut sorted = paths.to_vec();
    sorted.sort_by(|a, b| file_name(a).cmp(&file_name(b)).then_with(|| a.cmp(b)));
    sorted.dedup();
    let mut bytes = Vec::new();
    for path in &sorted {
        let size = std::fs::metadata(path)
            .map_err(|err| format!("{}: {err}", path.display()))?
            .len();
        if bytes.len() as u64 + size > MAX_PATCH_BYTES {
            return Err(format!(
                "{}: the patch is larger than {} MB",
                path.display(),
                MAX_PATCH_BYTES / (1024 * 1024)
            ));
        }
        let content = std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
        if !bytes.is_empty() && !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        bytes.extend_from_slice(&content);
    }
    Ok((sorted, bytes))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// What `bytes` holds; `None` when it is not a patch (no file in it).
pub fn parse_patch(bytes: &[u8]) -> Option<ParsedPatch> {
    let lines: Vec<&[u8]> = split_lines(bytes).collect();
    let mails = split_mails(&lines);
    let format = if mails.is_empty() {
        PatchFormat::Diff
    } else {
        PatchFormat::Mailbox
    };
    let commits = mails.iter().map(|mail| read_mail(mail)).collect();
    let files = read_files(&lines);
    (!files.is_empty()).then_some(ParsedPatch {
        format,
        commits,
        files,
    })
}

fn split_lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let trimmed = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let empty = bytes.is_empty();
    trimmed
        .split(|&b| b == b'\n')
        .filter(move |_| !empty)
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
}

/// `From <commit id> <date>`: the line that starts each mail of
/// `git format-patch`.
fn is_mbox_separator(line: &[u8]) -> bool {
    let Some(rest) = line.strip_prefix(b"From ") else {
        return false;
    };
    rest.len() > 40 && rest[..40].iter().all(u8::is_ascii_hexdigit) && rest[40] == b' '
}

/// The mails' header lines, each mail from its separator (or, for a single
/// mail saved without one, from the start) to its first empty line.
fn split_mails<'a>(lines: &[&'a [u8]]) -> Vec<Vec<&'a [u8]>> {
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| is_mbox_separator(line))
        .map(|(i, _)| i + 1)
        .collect();
    let starts = if starts.is_empty() {
        // A single mail without its separator (an .eml): headers first.
        let first = lines.iter().position(|l| !l.is_empty());
        match first {
            Some(i) if is_header(lines[i]) => vec![i],
            _ => Vec::new(),
        }
    } else {
        starts
    };
    starts
        .into_iter()
        .map(|start| {
            lines[start.min(lines.len())..]
                .iter()
                .take_while(|line| !line.is_empty())
                .copied()
                .collect()
        })
        .collect()
}

fn is_header(line: &[u8]) -> bool {
    ["From:", "Subject:", "Date:", "Message-Id:", "Message-ID:"]
        .iter()
        .any(|name| line.starts_with(name.as_bytes()))
}

fn read_mail(headers: &[&[u8]]) -> PatchCommit {
    // Folded headers continue on lines that start with white space.
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in headers {
        if line.first().is_some_and(|b| *b == b' ' || *b == b'\t') {
            if let Some((_, value)) = fields.last_mut() {
                value.push_str(&text(line));
            }
            continue;
        }
        if let Some((name, value)) = text(line).split_once(':') {
            fields.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let field = |name: &str| {
        fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| decode_words(v))
            .unwrap_or_default()
    };
    PatchCommit {
        subject: strip_subject(&field("subject")),
        author: author_name(&field("from")),
    }
}

/// The subject as `git am` keeps it: `Re:` and leading `[...]` groups
/// (`[PATCH 2/3]`) removed.
fn strip_subject(subject: &str) -> String {
    let mut rest = subject.trim();
    loop {
        if let Some(after) = rest.strip_prefix('[') {
            match after.find(']') {
                Some(end) => rest = after[end + 1..].trim_start(),
                None => break,
            }
        } else if rest.len() >= 3 && rest[..3].eq_ignore_ascii_case("re:") {
            rest = rest[3..].trim_start();
        } else {
            break;
        }
    }
    rest.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Name <address>` → `Name`; an address alone stays.
fn author_name(from: &str) -> String {
    let from = from.trim();
    match from.split_once('<') {
        Some((name, address)) => {
            let name = name.trim().trim_matches('"').trim();
            if name.is_empty() {
                address.trim_end_matches('>').trim().to_owned()
            } else {
                name.to_owned()
            }
        }
        None => from.to_owned(),
    }
}

/// Decodes RFC 2047 encoded words (`=?UTF-8?q?...?=`, `=?UTF-8?b?...?=`),
/// which `git format-patch` writes for non-ASCII subjects and names. White
/// space between two encoded words is dropped.
fn decode_words(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    let mut after_word = false;
    while let Some(start) = rest.find("=?") {
        let (before, word) = rest.split_at(start);
        let decoded = parse_word(word);
        let Some((bytes, len)) = decoded else {
            out.push_str(before);
            out.push_str("=?");
            rest = &word[2..];
            after_word = false;
            continue;
        };
        if !(after_word && before.trim().is_empty()) {
            out.push_str(before);
        }
        out.push_str(&String::from_utf8_lossy(&bytes));
        rest = &word[len..];
        after_word = true;
    }
    out.push_str(rest);
    out
}

/// One encoded word at the start of `word`: its bytes and its length.
fn parse_word(word: &str) -> Option<(Vec<u8>, usize)> {
    let inner = word.strip_prefix("=?")?;
    let (_charset, rest) = inner.split_once('?')?;
    let (encoding, rest) = rest.split_once('?')?;
    let end = rest.find("?=")?;
    let payload = &rest[..end];
    let len = word.len() - rest.len() + end + 2;
    let bytes = match encoding {
        "q" | "Q" => decode_q(payload)?,
        "b" | "B" => decode_base64(payload)?,
        _ => return None,
    };
    Some((bytes, len))
}

fn decode_q(payload: &str) -> Option<Vec<u8>> {
    let bytes = payload.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'_' => out.push(b' '),
            b'=' => {
                let hex = payload.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    Some(out)
}

fn decode_base64(payload: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in payload.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// A file section being read.
struct Section {
    path: Option<PathBuf>,
    old_path: Option<PathBuf>,
    change: PatchFileChange,
    added: u32,
    removed: u32,
    binary: bool,
}

impl Section {
    fn new() -> Self {
        Self {
            path: None,
            old_path: None,
            change: PatchFileChange::Modified,
            added: 0,
            removed: 0,
            binary: false,
        }
    }
}

/// The files of every diff in the patch, merged by path.
fn read_files(lines: &[&[u8]]) -> Vec<PatchFile> {
    let mut files: Vec<PatchFile> = Vec::new();
    let mut current: Option<Section> = None;
    let (mut old_left, mut new_left) = (0u32, 0u32);
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if old_left > 0 || new_left > 0 {
            let section = current.as_mut();
            match line.first() {
                Some(b'+') => {
                    new_left = new_left.saturating_sub(1);
                    if let Some(s) = section {
                        s.added += 1;
                    }
                    continue;
                }
                Some(b'-') => {
                    old_left = old_left.saturating_sub(1);
                    if let Some(s) = section {
                        s.removed += 1;
                    }
                    continue;
                }
                Some(b' ') | None => {
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                    continue;
                }
                Some(b'\\') => continue,
                // A hunk shorter than its header: read on as headers.
                Some(_) => (old_left, new_left) = (0, 0),
            }
        }
        if line.starts_with(b"\\") {
            continue;
        }
        if let Some(rest) = line.strip_prefix(b"diff --git ") {
            finish(&mut files, current.take());
            let mut section = Section::new();
            section.path = git_header_path(rest);
            current = Some(section);
        } else if is_mbox_separator(line) {
            finish(&mut files, current.take());
        } else if line.starts_with(b"--- ") && lines.get(i).is_some_and(|n| n.starts_with(b"+++ "))
        {
            let section = current.get_or_insert_with(Section::new);
            let old = side_path(&line[4..]);
            let new = side_path(&lines[i][4..]);
            i += 1;
            match (old, new) {
                (None, Some(new)) => {
                    section.change = PatchFileChange::Added;
                    section.path = Some(new);
                }
                (Some(old), None) => {
                    section.change = PatchFileChange::Deleted;
                    section.path = Some(old);
                }
                (Some(old), Some(new)) => {
                    if section.old_path.is_none() && old != new {
                        section.old_path = Some(old);
                        section.change = PatchFileChange::Renamed;
                    }
                    section.path = Some(new);
                }
                (None, None) => {}
            }
        } else if let Some(rest) = line.strip_prefix(b"@@ ") {
            if let Some((old, new)) = hunk_counts(rest) {
                (old_left, new_left) = (old, new);
            }
        } else if let Some(section) = current.as_mut() {
            header_line(section, line);
        }
    }
    finish(&mut files, current.take());
    files
}

fn header_line(section: &mut Section, line: &[u8]) {
    let path = |rest: &[u8]| crate::blame::unquote_path(rest);
    if line.starts_with(b"new file mode ") {
        section.change = PatchFileChange::Added;
    } else if line.starts_with(b"deleted file mode ") {
        section.change = PatchFileChange::Deleted;
    } else if let Some(rest) = line.strip_prefix(b"rename from ") {
        section.old_path = Some(path(rest));
        section.change = PatchFileChange::Renamed;
    } else if let Some(rest) = line.strip_prefix(b"rename to ") {
        section.path = Some(path(rest));
    } else if let Some(rest) = line.strip_prefix(b"copy from ") {
        section.old_path = Some(path(rest));
        section.change = PatchFileChange::Copied;
    } else if let Some(rest) = line.strip_prefix(b"copy to ") {
        section.path = Some(path(rest));
    } else if line.starts_with(b"GIT binary patch")
        || (line.starts_with(b"Binary files ") && line.ends_with(b" differ"))
    {
        section.binary = true;
    }
}

/// Adds a finished section, merged with an earlier one of the same file
/// (a series touching it twice, a rename of a file changed before).
fn finish(files: &mut Vec<PatchFile>, section: Option<Section>) {
    let Some(section) = section else { return };
    let Some(path) = section.path else { return };
    let earlier = files
        .iter()
        .position(|f| f.path == path || section.old_path.as_ref() == Some(&f.path));
    let Some(index) = earlier else {
        files.push(PatchFile {
            path,
            old_path: section.old_path,
            change: section.change,
            added: section.added,
            removed: section.removed,
            binary: section.binary,
        });
        return;
    };
    let file = &mut files[index];
    file.added += section.added;
    file.removed += section.removed;
    file.binary |= section.binary;
    match (file.change, section.change) {
        // Added, then deleted again: nothing left to show.
        (PatchFileChange::Added, PatchFileChange::Deleted) => {
            files.remove(index);
            return;
        }
        (PatchFileChange::Added, _) => {}
        (_, PatchFileChange::Renamed | PatchFileChange::Copied) => {
            if file.old_path.is_none() {
                file.old_path = Some(file.path.clone());
            }
            file.change = section.change;
        }
        (_, PatchFileChange::Deleted | PatchFileChange::Added) => file.change = section.change,
        _ => {}
    }
    file.path = path;
    if file.old_path.as_ref() == Some(&file.path) {
        file.old_path = None;
        if matches!(
            file.change,
            PatchFileChange::Renamed | PatchFileChange::Copied
        ) {
            file.change = PatchFileChange::Modified;
        }
    }
}

/// The path of `diff --git a/P b/P` when both sides name the same file
/// (renames name it in their own lines).
fn git_header_path(rest: &[u8]) -> Option<PathBuf> {
    if rest.first() == Some(&b'"') {
        // `"a/x y" "b/x y"`: the second quoted name.
        let close = rest[1..].iter().position(|&b| b == b'"')? + 2;
        let second = rest.get(close..)?.strip_prefix(b" ")?;
        return side_path(second);
    }
    let n = rest.len().checked_sub(5)? / 2;
    let (old, new) = (rest.get(..n + 2)?, rest.get(n + 3..)?);
    (rest.get(n + 2) == Some(&b' ') && old.get(2..) == new.get(2..))
        .then(|| strip_component(new))
        .flatten()
}

/// A `---`/`+++` side's path after `-p1`; `None` for `/dev/null`. A
/// non-git diff may add a tab and a date.
fn side_path(side: &[u8]) -> Option<PathBuf> {
    let side = if side.first() == Some(&b'"') {
        side
    } else {
        side.split(|&b| b == b'\t').next().unwrap_or(side)
    };
    if side == b"/dev/null" {
        return None;
    }
    let path = crate::blame::unquote_path(side);
    strip_component(path.to_string_lossy().as_bytes())
}

/// Drops the first path component (`git apply -p1`).
fn strip_component(path: &[u8]) -> Option<PathBuf> {
    let slash = path.iter().position(|&b| b == b'/')?;
    let rest = &path[slash + 1..];
    (!rest.is_empty()).then(|| git_path(rest))
}

/// The line counts of a hunk header `-a,b +c,d @@`.
fn hunk_counts(rest: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(rest).ok()?;
    let mut parts = text.split_whitespace();
    let count = |part: &str| -> Option<u32> {
        let range = part.get(1..)?;
        Some(match range.split_once(',') {
            Some((_, count)) => count.parse().ok()?,
            None => 1,
        })
    };
    let old = parts
        .next()
        .filter(|p| p.starts_with('-'))
        .and_then(count)?;
    let new = parts
        .next()
        .filter(|p| p.starts_with('+'))
        .and_then(count)?;
    Some((old, new))
}

/// The files `git apply --check` refused, and an error that names none.
pub fn parse_apply_errors(stderr: &str) -> (Vec<(PathBuf, PatchFailure)>, Option<String>) {
    let mut failing: Vec<(PathBuf, PatchFailure)> = Vec::new();
    let mut general: Option<String> = None;
    for line in stderr.lines() {
        let Some(message) = line.strip_prefix("error: ") else {
            continue;
        };
        // "patch failed: f.txt:3" comes before "f.txt: patch does not apply".
        if message.starts_with("patch failed: ") {
            continue;
        }
        let known = [
            ("patch does not apply", PatchFailure::DoesNotApply),
            (
                "already exists in working directory",
                PatchFailure::AlreadyExists,
            ),
            ("already exists in index", PatchFailure::AlreadyExists),
            ("does not exist in index", PatchFailure::Missing),
            ("No such file or directory", PatchFailure::Missing),
            ("does not match index", PatchFailure::DiffersFromIndex),
        ];
        let parsed = known.into_iter().find_map(|(reason, failure)| {
            message
                .strip_suffix(reason)
                .and_then(|p| p.strip_suffix(": "))
                .map(|path| (PathBuf::from(path), failure))
        });
        let (path, failure) = match parsed {
            Some(found) => found,
            None => match message.rsplit_once(": ") {
                Some((path, reason))
                    if !path.contains(' ') || Path::new(path).extension().is_some() =>
                {
                    (PathBuf::from(path), PatchFailure::Other(reason.to_owned()))
                }
                _ => {
                    general.get_or_insert_with(|| message.to_owned());
                    continue;
                }
            },
        };
        if !failing.iter().any(|(p, _)| *p == path) {
            failing.push((path, failure));
        }
    }
    (failing, general)
}

/// The files `git apply --3way` left (or would leave) conflicted:
/// `Applied patch to 'f.txt' with conflicts.`
pub fn parse_three_way_conflicts(output: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for line in output.lines() {
        let Some(rest) = line.strip_prefix("Applied patch to '") else {
            continue;
        };
        if let Some(path) = rest.strip_suffix("' with conflicts.") {
            let path = PathBuf::from(path);
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

/// Files listed by both: what a patch shares with a set of changed paths.
pub fn touched<'a>(patch: &ParsedPatch, changed: impl Iterator<Item = &'a Path>) -> Vec<PathBuf> {
    let paths: HashSet<PathBuf> = patch.paths().into_iter().collect();
    let mut out: Vec<PathBuf> = changed
        .filter(|p| paths.contains(*p))
        .map(Path::to_path_buf)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &[u8] = b"diff --git a/src/a.txt b/src/a.txt\n\
index 1111111..2222222 100644\n\
--- a/src/a.txt\n\
+++ b/src/a.txt\n\
@@ -1,3 +1,3 @@\n\
\x20a\n\
-b\n\
+B\n\
\x20c\n\
diff --git a/new file.txt b/new file.txt\n\
new file mode 100644\n\
index 0000000..3333333\n\
--- /dev/null\n\
+++ b/new file.txt\n\
@@ -0,0 +1,2 @@\n\
+--- not a header\n\
+two\n\
diff --git a/old.rs b/moved.rs\n\
similarity index 90%\n\
rename from old.rs\n\
rename to moved.rs\n\
--- a/old.rs\n\
+++ b/moved.rs\n\
@@ -1 +1 @@\n\
-x\n\
+y\n\
diff --git a/gone.txt b/gone.txt\n\
deleted file mode 100644\n\
--- a/gone.txt\n\
+++ /dev/null\n\
@@ -1 +0,0 @@\n\
-bye\n\
diff --git a/img.png b/img.png\n\
index 4444444..5555555 100644\n\
GIT binary patch\n\
literal 3\n\
KcmZ?wbY@\n\
\n";

    #[test]
    fn plain_diffs_list_their_files() {
        let patch = parse_patch(PLAIN).expect("a patch");
        assert_eq!(patch.format, PatchFormat::Diff);
        assert!(patch.commits.is_empty());
        let summary: Vec<(String, Option<String>, PatchFileChange, u32, u32, bool)> = patch
            .files
            .iter()
            .map(|f| {
                (
                    f.path.to_string_lossy().into_owned(),
                    f.old_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    f.change,
                    f.added,
                    f.removed,
                    f.binary,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "src/a.txt".into(),
                    None,
                    PatchFileChange::Modified,
                    1,
                    1,
                    false
                ),
                (
                    "new file.txt".into(),
                    None,
                    PatchFileChange::Added,
                    2,
                    0,
                    false
                ),
                (
                    "moved.rs".into(),
                    Some("old.rs".into()),
                    PatchFileChange::Renamed,
                    1,
                    1,
                    false
                ),
                (
                    "gone.txt".into(),
                    None,
                    PatchFileChange::Deleted,
                    0,
                    1,
                    false
                ),
                (
                    "img.png".into(),
                    None,
                    PatchFileChange::Modified,
                    0,
                    0,
                    true
                ),
            ]
        );
        assert_eq!(patch.paths().len(), 6);
    }

    const SERIES: &[u8] =
        b"From 1234567890123456789012345678901234567890 Mon Sep 17 00:00:00 2001\n\
From: Ada Lovelace <ada@example.com>\n\
Date: Tue, 1 Dec 2026 10:00:00 +0100\n\
Subject: [PATCH 1/2] Change b\n\
\n\
Body line\n\
---\n\
\x20f.txt | 2 +-\n\
\n\
diff --git a/f.txt b/f.txt\n\
--- a/f.txt\n\
+++ b/f.txt\n\
@@ -1,3 +1,3 @@\n\
\x20a\n\
-b\n\
+B\n\
\x20c\n\
-- \n\
2.47.0\n\
\n\
From abcdefabcdefabcdefabcdefabcdefabcdefabcd Mon Sep 17 00:00:00 2001\n\
From: =?UTF-8?q?Ren=C3=A9e?= <renee@example.com>\n\
Date: Tue, 1 Dec 2026 10:01:00 +0100\n\
Subject: [PATCH 2/2] =?UTF-8?q?Caf=C3=A9=20and?=\n\
\x20=?UTF-8?q?=20more?=\n\
\n\
---\n\
diff --git a/f.txt b/f.txt\n\
--- a/f.txt\n\
+++ b/f.txt\n\
@@ -1,3 +1,3 @@\n\
\x20a\n\
\x20B\n\
-c\n\
+C\n\
diff --git a/g.txt b/g.txt\n\
new file mode 100644\n\
--- /dev/null\n\
+++ b/g.txt\n\
@@ -0,0 +1 @@\n\
+new\n\
-- \n\
2.47.0\n";

    #[test]
    fn mailboxes_list_commits_and_merge_files() {
        let patch = parse_patch(SERIES).expect("a patch");
        assert_eq!(patch.format, PatchFormat::Mailbox);
        assert_eq!(
            patch.commits,
            vec![
                PatchCommit {
                    subject: "Change b".into(),
                    author: "Ada Lovelace".into()
                },
                PatchCommit {
                    subject: "Café and more".into(),
                    author: "Renée".into()
                },
            ]
        );
        assert_eq!(patch.files.len(), 2);
        assert_eq!(patch.files[0].path, PathBuf::from("f.txt"));
        assert_eq!((patch.files[0].added, patch.files[0].removed), (2, 2));
        assert_eq!(patch.files[1].change, PatchFileChange::Added);
    }

    #[test]
    fn non_git_diffs_and_crlf_read() {
        let diff = b"--- orig/x.c\t2026-01-01 10:00:00\r\n+++ new/x.c\t2026-01-02 10:00:00\r\n@@ -1 +1,2 @@\r\n-a\r\n+b\r\n+c\r\n";
        let patch = parse_patch(diff).expect("a patch");
        assert_eq!(patch.files.len(), 1);
        assert_eq!(patch.files[0].path, PathBuf::from("x.c"));
        assert_eq!(patch.files[0].change, PatchFileChange::Modified);
        assert_eq!((patch.files[0].added, patch.files[0].removed), (2, 1));
    }

    #[test]
    fn other_text_is_not_a_patch() {
        assert!(parse_patch(b"hello\nworld\n").is_none());
        assert!(parse_patch(b"").is_none());
        assert!(!looks_like_patch(b"# Title\n\nSome --- text\n"));
        assert!(looks_like_patch(PLAIN));
        assert!(looks_like_patch(SERIES));
        assert!(looks_like_patch(b"intro\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n"));
    }

    #[test]
    fn subjects_and_names_are_cleaned() {
        assert_eq!(strip_subject("[PATCH v2 3/7] Fix it"), "Fix it");
        assert_eq!(strip_subject("Re: [PATCH] Fix  it"), "Fix it");
        assert_eq!(strip_subject("Plain"), "Plain");
        assert_eq!(author_name("\"Doe, Jane\" <j@d.org>"), "Doe, Jane");
        assert_eq!(author_name("<j@d.org>"), "j@d.org");
        assert_eq!(decode_words("=?utf-8?b?w6k=?= x"), "é x");
        assert_eq!(decode_words("no =? words"), "no =? words");
    }

    #[test]
    fn a_rename_after_an_edit_keeps_one_row() {
        let patch = parse_patch(
            b"diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-1\n+2\n\
diff --git a/a b/b\nrename from a\nrename to b\n",
        )
        .expect("a patch");
        assert_eq!(patch.files.len(), 1);
        assert_eq!(patch.files[0].path, PathBuf::from("b"));
        assert_eq!(patch.files[0].old_path, Some(PathBuf::from("a")));
        assert_eq!(patch.files[0].change, PatchFileChange::Renamed);
    }

    #[test]
    fn apply_errors_name_files() {
        let (failing, general) = parse_apply_errors(
            "error: patch failed: f.txt:1\nerror: f.txt: patch does not apply\n\
error: g.txt: already exists in working directory\nerror: h.txt: does not exist in index\n\
error: d/i j.txt: does not match index\n",
        );
        assert_eq!(
            failing,
            vec![
                (PathBuf::from("f.txt"), PatchFailure::DoesNotApply),
                (PathBuf::from("g.txt"), PatchFailure::AlreadyExists),
                (PathBuf::from("h.txt"), PatchFailure::Missing),
                (PathBuf::from("d/i j.txt"), PatchFailure::DiffersFromIndex),
            ]
        );
        assert_eq!(general, None);
        let (failing, general) = parse_apply_errors("error: corrupt patch at line 7\n");
        assert!(failing.is_empty());
        assert_eq!(general.as_deref(), Some("corrupt patch at line 7"));
    }

    #[test]
    fn three_way_conflicts_are_read() {
        assert_eq!(
            parse_three_way_conflicts(
                "Applied patch to 'f.txt' with conflicts.\nFalling back to direct application...\n\
Applied patch to 'a b.txt' with conflicts.\nU f.txt\n"
            ),
            vec![PathBuf::from("f.txt"), PathBuf::from("a b.txt")]
        );
    }
}
