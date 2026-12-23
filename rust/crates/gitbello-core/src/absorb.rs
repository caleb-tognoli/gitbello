//! Absorb (UX.md, History editing): folds changes into the commits of the
//! current branch that last touched their lines, as fixups run by one
//! history edit.
//!
//! The source is either the ticked changes (the tree the commit button
//! would commit, against HEAD) or a commit of the branch (against its
//! parent). It is read as `-U0` hunks, and each hunk walks the branch's
//! commits back from the source's parent, stopping at the newest one whose
//! changed lines it overlaps or touches (git-absorb's rule). No commit
//! after that one changes the hunk's lines or their neighbours, so the hunk
//! applies to its owner (shifted by the lines those commits added or
//! removed above it), and the rebase replays the later commits without
//! conflicts.

use std::collections::{BTreeMap, HashMap};

use crate::history_edit::{Rewritable, RewritePlan, RewriteStep};

/// `git log -z --name-status` format of [`parse_log_changes`].
pub const ABSORB_LOG_FORMAT: &str = "--format=%x01%H";

/// What Absorb takes its changes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbsorbSource {
    /// The ticked changes, against HEAD.
    Working,
    /// A commit of the current branch, against its parent.
    Commit(String),
}

/// A `-U0` hunk's ranges as git prints them (for a count of 0, the start
/// is the line before).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Range {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
}

/// The lines `start`/`count` cover as a 0-based `[from, to)` span; an
/// empty span sits between two lines.
fn span(start: u32, count: u32) -> (i64, i64) {
    let start = i64::from(start);
    if count > 0 {
        (start - 1, start - 1 + i64::from(count))
    } else {
        (start, start)
    }
}

impl Range {
    fn old_span(&self) -> (i64, i64) {
        span(self.old_start, self.old_count)
    }

    fn new_span(&self) -> (i64, i64) {
        span(self.new_start, self.new_count)
    }
}

/// Whether two spans overlap or touch.
fn meets(a: (i64, i64), b: (i64, i64)) -> bool {
    a.0 <= b.1 && b.0 <= a.1
}

/// One hunk of a `-U0` diff.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiffHunk {
    pub range: Range,
    /// The lines after the header as git printed them (`-`, `+` and `\`
    /// lines, each with its `\n`).
    pub body: Vec<u8>,
}

/// One file's `-U0` diff.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileHunks {
    pub binary: bool,
    pub hunks: Vec<DiffHunk>,
}

fn number(text: &[u8]) -> Option<u32> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

/// `a[,b]`: start and count (1 when left out).
fn start_count(text: &[u8]) -> Option<(u32, u32)> {
    match text.iter().position(|&b| b == b',') {
        Some(comma) => Some((number(&text[..comma])?, number(&text[comma + 1..])?)),
        None => Some((number(text)?, 1)),
    }
}

/// `@@ -a,b +c,d @@ …`.
fn parse_header(line: &[u8]) -> Option<Range> {
    let rest = line.strip_prefix(b"@@ -")?;
    let space = rest.iter().position(|&b| b == b' ')?;
    let (old_start, old_count) = start_count(&rest[..space])?;
    let rest = rest[space + 1..].strip_prefix(b"+")?;
    let end = rest.iter().position(|&b| b == b' ')?;
    let (new_start, new_count) = start_count(&rest[..end])?;
    Some(Range {
        old_start,
        old_count,
        new_start,
        new_count,
    })
}

/// Parses `git diff -U0` output for one file. Hunk bodies are read by
/// their counts, so a removed line that reads `--- x` stays a line.
pub fn parse_hunks(output: &[u8]) -> FileHunks {
    let mut out = FileHunks::default();
    // Lines of the current hunk still to read: (old, new).
    let mut left: Option<(u32, u32)> = None;
    for line in output.split_inclusive(|&b| b == b'\n') {
        if let Some((old, new)) = left {
            // A `\ No newline` line may follow the last one.
            let next = match line.first() {
                Some(b'\\') => Some((old, new)),
                Some(b'-') if old > 0 => Some((old - 1, new)),
                Some(b'+') if new > 0 => Some((old, new - 1)),
                _ => None,
            };
            left = next;
            if next.is_some() {
                if let Some(hunk) = out.hunks.last_mut() {
                    hunk.body.extend_from_slice(line);
                    if !line.ends_with(b"\n") {
                        hunk.body.push(b'\n');
                    }
                }
                continue;
            }
        }
        if line.starts_with(b"@@ ") {
            if let Some(range) = parse_header(line) {
                out.hunks.push(DiffHunk {
                    range,
                    body: Vec::new(),
                });
                left = Some((range.old_count, range.new_count));
            }
        } else if line.starts_with(b"Binary files ") || line.starts_with(b"GIT binary patch") {
            out.binary = true;
        }
    }
    out
}

/// A patch path as git prints it (quoted when it holds odd characters),
/// without its `a/` or `b/` prefix.
fn patch_path(bytes: &[u8]) -> String {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let bytes = bytes.strip_suffix(b"\t").unwrap_or(bytes);
    let path = crate::blame::unquote_path(bytes)
        .to_string_lossy()
        .replace('\\', "/");
    path.strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(&path)
        .to_owned()
}

/// The new path of one `diff --git` section.
fn section_path(section: &[u8]) -> Option<String> {
    let mut header = None;
    for line in section.split_inclusive(|&b| b == b'\n') {
        if line.starts_with(b"@@") {
            break;
        }
        if let Some(to) = line.strip_prefix(b"rename to ") {
            return Some(patch_path(&[b"b/", to].concat()));
        }
        if let Some(to) = line.strip_prefix(b"+++ ") {
            if !to.starts_with(b"/dev/null") {
                return Some(patch_path(to));
            }
        }
        if let Some(rest) = line.strip_prefix(b"diff --git ") {
            header = Some(rest.strip_suffix(b"\n").unwrap_or(rest).to_vec());
        }
    }
    // No `+++` line (binary or mode only): `a/P b/P`, the same path twice.
    let header = header?;
    if header.first() == Some(&b'"') {
        let end = header[1..].iter().position(|&b| b == b'"')? + 2;
        return Some(patch_path(header.get(end + 1..)?));
    }
    let half = header.len().checked_sub(5)? / 2;
    Some(patch_path(header.get(half + 3..)?))
}

/// Commits from `git log -p -U0` with [`ABSORB_LOG_FORMAT`]: each commit's
/// hunks per file (by its new path).
pub fn parse_log_patches(output: &[u8]) -> Vec<(String, Vec<(String, FileHunks)>)> {
    let mut out: Vec<(String, Vec<(String, FileHunks)>)> = Vec::new();
    let mut section: Vec<u8> = Vec::new();
    let flush = |out: &mut Vec<(String, Vec<(String, FileHunks)>)>, section: &mut Vec<u8>| {
        if section.is_empty() {
            return;
        }
        if let (Some(commit), Some(path)) = (out.last_mut(), section_path(section)) {
            commit.1.push((path, parse_hunks(section)));
        }
        section.clear();
    };
    for line in output.split_inclusive(|&b| b == b'\n') {
        if let Some(oid) = line.strip_prefix(b"\x01") {
            flush(&mut out, &mut section);
            let oid = String::from_utf8_lossy(oid).trim().to_owned();
            out.push((oid, Vec::new()));
            continue;
        }
        if line.starts_with(b"diff --git ") {
            flush(&mut out, &mut section);
        }
        if line.starts_with(b"diff --git ") || !section.is_empty() {
            section.extend_from_slice(line);
        }
    }
    flush(&mut out, &mut section);
    out
}

/// Every name the source's modified files had along `walk`, for a
/// pathspec that keeps their renames.
pub fn walk_names(files: &[SourceFile], walk: &[CommitChanges]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for file in files.iter().filter(|f| !f.diff.hunks.is_empty()) {
        let mut name = file.path.clone();
        names.push(name.clone());
        for commit in walk {
            let renamed = commit
                .files
                .iter()
                .find(|c| c.path == name)
                .and_then(|c| c.old_path.clone());
            if let Some(old) = renamed {
                names.push(old.clone());
                name = old;
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// A file a commit changed, from `--name-status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// `A`, `M`, `D`, `R`, `C`, `T`, …
    pub status: u8,
    pub path: String,
    /// The old path of a rename or copy.
    pub old_path: Option<String>,
}

/// A commit's changed files, from [`parse_log_changes`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitChanges {
    pub oid: String,
    pub files: Vec<FileChange>,
}

/// Commits from `git log -z --name-status` with [`ABSORB_LOG_FORMAT`].
pub fn parse_log_changes(output: &[u8]) -> Vec<CommitChanges> {
    let mut out: Vec<CommitChanges> = Vec::new();
    let mut fields = output
        .split(|&b| b == 0)
        .map(|f| f.strip_prefix(b"\n").unwrap_or(f))
        .filter(|f| !f.is_empty());
    let text = |f: &[u8]| String::from_utf8_lossy(f).into_owned();
    while let Some(field) = fields.next() {
        if let Some(oid) = field.strip_prefix(b"\x01") {
            out.push(CommitChanges {
                oid: text(oid).trim().to_owned(),
                files: Vec::new(),
            });
            continue;
        }
        let status = field[0];
        let Some(first) = fields.next() else { break };
        let change = if matches!(status, b'R' | b'C') {
            let Some(second) = fields.next() else { break };
            FileChange {
                status,
                path: text(second),
                old_path: Some(text(first)),
            }
        } else {
            FileChange {
                status,
                path: text(first),
                old_path: None,
            }
        };
        if let Some(commit) = out.last_mut() {
            commit.files.push(change);
        }
    }
    out
}

/// Where a hunk's walk back through the branch ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Walk {
    /// Commit `at` of the walk changed lines the hunk meets; `path` is the
    /// file's name there and `start` the hunk's first line (0-based; for
    /// an insertion, the line it goes before) after that commit.
    Owner { at: usize, path: String, start: i64 },
    /// No commit of the walk did.
    None,
}

/// Walks hunk `range` (old side) of file `path` back through `walk`
/// (newest first). `hunks(i, change)` reads commit `i`'s `-U0` diff of a
/// file it changed; a binary diff there ends the walk without an owner.
pub fn walk_back<E>(
    path: &str,
    range: Range,
    walk: &[CommitChanges],
    mut hunks: impl FnMut(usize, &FileChange) -> Result<FileHunks, E>,
) -> Result<Walk, E> {
    let mut path = path.to_owned();
    let mut at = range.old_span();
    for (i, commit) in walk.iter().enumerate() {
        let Some(change) = commit.files.iter().find(|f| f.path == path) else {
            continue;
        };
        if matches!(change.status, b'A' | b'C') {
            return Ok(Walk::Owner {
                at: i,
                path,
                start: at.0,
            });
        }
        let diff = hunks(i, change)?;
        if diff.binary {
            return Ok(Walk::None);
        }
        if diff.hunks.iter().any(|h| meets(at, h.range.new_span())) {
            return Ok(Walk::Owner {
                at: i,
                path,
                start: at.0,
            });
        }
        let shift: i64 = diff
            .hunks
            .iter()
            .filter(|h| h.range.new_span().1 < at.0)
            .map(|h| i64::from(h.range.old_count) - i64::from(h.range.new_count))
            .sum();
        at = (at.0 + shift, at.1 + shift);
        if let Some(old) = &change.old_path {
            path = old.clone();
        }
    }
    Ok(Walk::None)
}

/// Why a change stays where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StayReason {
    /// No commit of the branch changed those lines.
    NoOwner,
    /// Its owner is pushed and pushed commits are left alone.
    Pushed,
    /// A new file.
    Added,
    Deleted,
    Binary,
    /// The file's mode changed.
    Mode,
    /// Its owner would take it, but the preview left it out.
    Skipped,
}

impl StayReason {
    pub fn id(self) -> &'static str {
        match self {
            Self::NoOwner => "no_owner",
            Self::Pushed => "pushed",
            Self::Added => "added",
            Self::Deleted => "deleted",
            Self::Binary => "binary",
            Self::Mode => "mode",
            Self::Skipped => "skipped",
        }
    }
}

/// A file of the source, from `git diff-tree --raw`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub path: String,
    pub status: u8,
    pub mode_changed: bool,
    /// Its `-U0` diff (read for modified files only).
    pub diff: FileHunks,
}

/// `git diff-tree -r -z --raw --no-renames` output: `(status, path,
/// mode changed)` per file.
pub fn parse_raw(output: &[u8]) -> Vec<(u8, String, bool)> {
    let mut out = Vec::new();
    let mut fields = output.split(|&b| b == 0).filter(|f| !f.is_empty());
    while let Some(meta) = fields.next() {
        let Some(path) = fields.next() else { break };
        let meta = String::from_utf8_lossy(meta);
        let parts: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        if parts.len() < 5 {
            continue;
        }
        let status = parts[4].bytes().next().unwrap_or(b'M');
        let mode_changed = parts[0] != parts[1] && !matches!(status, b'A' | b'D');
        out.push((
            status,
            String::from_utf8_lossy(path).into_owned(),
            mode_changed,
        ));
    }
    out
}

/// A hunk placed in its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// The file's name at the owner.
    pub path: String,
    /// The hunk's first line at the owner (see [`Walk::Owner`]).
    pub start: i64,
    pub hunk: DiffHunk,
    /// The file's name in the source.
    pub source_path: String,
}

/// A commit that receives changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbsorbTarget {
    pub oid: String,
    pub subject: String,
    pub pushed: bool,
    /// Index in [`Rewritable::commits`].
    pub index: usize,
    pub hunks: Vec<Placed>,
}

impl AbsorbTarget {
    /// `(source path, hunks)` per file, in path order.
    pub fn files(&self) -> Vec<(String, u32)> {
        let mut files: BTreeMap<&str, u32> = BTreeMap::new();
        for placed in &self.hunks {
            *files.entry(placed.source_path.as_str()).or_default() += 1;
        }
        files.into_iter().map(|(p, n)| (p.to_owned(), n)).collect()
    }
}

/// A file (part) that stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbsorbStay {
    pub path: String,
    pub reason: StayReason,
    /// Hunks (0 for a whole-file reason such as a new file).
    pub hunks: u32,
    /// Those hunks, in the source.
    pub diff: Vec<DiffHunk>,
}

/// Where each change of the source goes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Absorption {
    /// HEAD when it was worked out.
    pub head: String,
    /// The source commit's index in [`Rewritable::commits`].
    pub source_index: Option<usize>,
    /// Newest first, pushed ones included.
    pub targets: Vec<AbsorbTarget>,
    /// Sorted by path, then reason (no [`StayReason::Pushed`]: see
    /// [`Absorption::stays`]).
    pub stays: Vec<AbsorbStay>,
}

impl Absorption {
    /// The targets that take changes.
    pub fn taken(&self, include_pushed: bool) -> impl Iterator<Item = &AbsorbTarget> {
        self.targets
            .iter()
            .filter(move |t| include_pushed || !t.pushed)
    }

    /// The hunks that move.
    pub fn changes(&self, include_pushed: bool) -> usize {
        self.taken(include_pushed).map(|t| t.hunks.len()).sum()
    }

    /// What stays, pushed owners' hunks included when they are left alone.
    pub fn stays(&self, include_pushed: bool) -> Vec<AbsorbStay> {
        let mut out = self.stays.clone();
        if !include_pushed {
            let mut pushed: BTreeMap<&str, Vec<DiffHunk>> = BTreeMap::new();
            for target in self.targets.iter().filter(|t| t.pushed) {
                for placed in &target.hunks {
                    pushed
                        .entry(placed.source_path.as_str())
                        .or_default()
                        .push(placed.hunk.clone());
                }
            }
            out.extend(pushed.into_iter().map(|(path, diff)| AbsorbStay {
                path: path.to_owned(),
                reason: StayReason::Pushed,
                hunks: count(diff.len()),
                diff: sorted(diff),
            }));
            out.sort_by(|a, b| a.path.cmp(&b.path).then(a.reason.cmp(&b.reason)));
        }
        out
    }

    /// Without the changes `skipped` leaves out (`(owner oid, source
    /// path)`): they stay ([`StayReason::Skipped`]), and an owner left with
    /// none takes nothing.
    pub fn without(mut self, skipped: &[(String, String)]) -> Self {
        if skipped.is_empty() {
            return self;
        }
        let mut left: BTreeMap<String, Vec<DiffHunk>> = BTreeMap::new();
        for target in &mut self.targets {
            target.hunks.retain(|placed| {
                let skip = skipped
                    .iter()
                    .any(|(oid, path)| *oid == target.oid && *path == placed.source_path);
                if skip {
                    left.entry(placed.source_path.clone())
                        .or_default()
                        .push(placed.hunk.clone());
                }
                !skip
            });
        }
        self.targets.retain(|t| !t.hunks.is_empty());
        self.stays
            .extend(left.into_iter().map(|(path, diff)| AbsorbStay {
                path,
                reason: StayReason::Skipped,
                hunks: count(diff.len()),
                diff: sorted(diff),
            }));
        self.stays
            .sort_by(|a, b| a.path.cmp(&b.path).then(a.reason.cmp(&b.reason)));
        self
    }

    /// Whether every change of a source commit moves, so it is dropped.
    pub fn empties_source(&self, include_pushed: bool) -> bool {
        self.stays(include_pushed).is_empty()
    }

    /// What the edit rewrites: `(commits, pushed)`.
    pub fn reach(&self, list: &Rewritable, include_pushed: bool) -> (usize, usize) {
        let Some(oldest) = self.taken(include_pushed).map(|t| t.index).max() else {
            return (0, 0);
        };
        let pushed = list.commits[..=oldest].iter().filter(|c| c.pushed).count();
        (oldest + 1, pushed)
    }
}

/// Places the hunks of `files` (the source against its parent) walking
/// `walk`, the commits after `walk_from` in `list` (newest first).
pub fn absorb<E>(
    list: &Rewritable,
    source_index: Option<usize>,
    files: &[SourceFile],
    walk: &[CommitChanges],
    mut hunks: impl FnMut(usize, &FileChange) -> Result<FileHunks, E>,
) -> Result<Absorption, E> {
    let walk_from = source_index.map_or(0, |i| i + 1);
    let mut out = Absorption {
        head: list.head.clone(),
        source_index,
        ..Absorption::default()
    };
    let mut targets: HashMap<usize, AbsorbTarget> = HashMap::new();
    let mut no_owner: BTreeMap<String, Vec<DiffHunk>> = BTreeMap::new();
    for file in files {
        let reason = match file.status {
            b'A' => Some(StayReason::Added),
            b'D' => Some(StayReason::Deleted),
            b'M' if file.diff.binary => Some(StayReason::Binary),
            b'M' => None,
            _ => Some(StayReason::Binary),
        };
        if let Some(reason) = reason {
            out.stays.push(AbsorbStay {
                path: file.path.clone(),
                reason,
                hunks: 0,
                diff: Vec::new(),
            });
            continue;
        }
        if file.mode_changed {
            out.stays.push(AbsorbStay {
                path: file.path.clone(),
                reason: StayReason::Mode,
                hunks: 0,
                diff: Vec::new(),
            });
        }
        for hunk in &file.diff.hunks {
            match walk_back(&file.path, hunk.range, walk, &mut hunks)? {
                Walk::Owner { at, path, start } => {
                    let index = walk_from + at;
                    let commit = &list.commits[index];
                    targets
                        .entry(index)
                        .or_insert_with(|| AbsorbTarget {
                            oid: commit.oid.clone(),
                            subject: commit.subject.clone(),
                            pushed: commit.pushed,
                            index,
                            hunks: Vec::new(),
                        })
                        .hunks
                        .push(Placed {
                            path,
                            start,
                            hunk: hunk.clone(),
                            source_path: file.path.clone(),
                        });
                }
                Walk::None => no_owner
                    .entry(file.path.clone())
                    .or_default()
                    .push(hunk.clone()),
            }
        }
    }
    out.stays
        .extend(no_owner.into_iter().map(|(path, diff)| AbsorbStay {
            path,
            reason: StayReason::NoOwner,
            hunks: count(diff.len()),
            diff,
        }));
    out.stays
        .sort_by(|a, b| a.path.cmp(&b.path).then(a.reason.cmp(&b.reason)));
    let mut targets: Vec<AbsorbTarget> = targets.into_values().collect();
    targets.sort_by_key(|t| t.index);
    out.targets = targets;
    Ok(out)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// `hunks` in the source's line order.
fn sorted(mut hunks: Vec<DiffHunk>) -> Vec<DiffHunk> {
    hunks.sort_by_key(|h| (h.range.old_start, h.range.new_start));
    hunks
}

/// A line of a change's card in the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardLine {
    /// A hunk's header, `@@ -12 +12,2 @@`.
    Hunk(String),
    /// An added line, as stored (without its `+` and `\n`).
    Added(Vec<u8>),
    Removed(Vec<u8>),
}

/// The card of `hunks` (one file's changes, in line order): each hunk's
/// header and lines, at most `cap` added and removed lines, with how many
/// more there are.
pub fn card_lines<'a>(
    hunks: impl IntoIterator<Item = &'a DiffHunk>,
    cap: usize,
) -> (Vec<CardLine>, usize) {
    let ranges = |start: u32, count: u32| {
        if count == 1 {
            start.to_string()
        } else {
            format!("{start},{count}")
        }
    };
    let mut out = Vec::new();
    let mut shown = 0usize;
    let mut more = 0usize;
    for hunk in hunks {
        let r = hunk.range;
        let mut header = Some(CardLine::Hunk(format!(
            "@@ -{} +{} @@",
            ranges(r.old_start, r.old_count),
            ranges(r.new_start, r.new_count)
        )));
        for line in hunk.body.split(|&b| b == b'\n') {
            let (kind, text) = match line.split_first() {
                Some((b'+', text)) => (true, text),
                Some((b'-', text)) => (false, text),
                _ => continue,
            };
            if shown == cap {
                more += 1;
                continue;
            }
            if let Some(header) = header.take() {
                out.push(header);
            }
            shown += 1;
            out.push(if kind {
                CardLine::Added(text.to_vec())
            } else {
                CardLine::Removed(text.to_vec())
            });
        }
    }
    (out, more)
}

/// The patch that adds `hunks` (each with its first line at the target,
/// see [`Walk::Owner`]) to one file, for `git apply --unidiff-zero`.
/// `path` is `/`-separated.
pub fn fixup_patch(path: &str, hunks: &[(i64, &DiffHunk)]) -> Vec<u8> {
    let a = crate::diff::quote_patch_path(&format!("a/{path}"));
    let b = crate::diff::quote_patch_path(&format!("b/{path}"));
    let mut out = format!("diff --git {a} {b}\n--- {a}\n+++ {b}\n").into_bytes();
    let mut sorted: Vec<&(i64, &DiffHunk)> = hunks.iter().collect();
    sorted.sort_by_key(|(start, _)| *start);
    let mut delta = 0i64;
    for (start, hunk) in sorted {
        let (old, new) = (
            i64::from(hunk.range.old_count),
            i64::from(hunk.range.new_count),
        );
        let old_start = if old > 0 { start + 1 } else { *start };
        let new_first = start + delta;
        let new_start = if new > 0 { new_first + 1 } else { new_first };
        out.extend_from_slice(format!("@@ -{old_start},{old} +{new_start},{new} @@\n").as_bytes());
        out.extend_from_slice(&hunk.body);
        delta += new - old;
    }
    out
}

/// The patches that add a target's hunks to its tree, one per file.
pub fn target_patches(target: &AbsorbTarget) -> Vec<Vec<u8>> {
    let mut files: BTreeMap<&str, Vec<(i64, &DiffHunk)>> = BTreeMap::new();
    for placed in &target.hunks {
        files
            .entry(placed.path.as_str())
            .or_default()
            .push((placed.start, &placed.hunk));
    }
    files
        .into_iter()
        .map(|(path, hunks)| fixup_patch(path, &hunks))
        .collect()
}

/// The patches that add every moved hunk to the source's parent (where
/// the source's lines are), one per file: the tree a working-copy absorb
/// must end with.
pub fn source_patches(absorption: &Absorption, include_pushed: bool) -> Vec<Vec<u8>> {
    let mut files: BTreeMap<&str, Vec<(i64, &DiffHunk)>> = BTreeMap::new();
    for placed in absorption.taken(include_pushed).flat_map(|t| &t.hunks) {
        files
            .entry(placed.source_path.as_str())
            .or_default()
            .push((placed.hunk.range.old_span().0, &placed.hunk));
    }
    files
        .into_iter()
        .map(|(path, hunks)| fixup_patch(path, &hunks))
        .collect()
}

/// The rebase that puts `fixups` (`(index in list, fixup commit)`) right
/// after their targets, from the oldest target to HEAD. A `drop` source
/// (its index) is dropped.
pub fn fixup_plan(
    list: &Rewritable,
    fixups: &[(usize, String)],
    drop: Option<usize>,
) -> Option<RewritePlan> {
    let oldest = fixups.iter().map(|(i, _)| *i).max()?;
    let base = list.commits.get(oldest)?.parent.clone();
    let mut steps = Vec::new();
    for i in (0..=oldest).rev() {
        let oid = list.commits[i].oid.clone();
        steps.push(if drop == Some(i) {
            RewriteStep::Drop(oid)
        } else {
            RewriteStep::Pick(oid)
        });
        for (_, fixup) in fixups.iter().filter(|(t, _)| *t == i) {
            steps.push(RewriteStep::Fixup(fixup.clone()));
        }
    }
    Some(RewritePlan {
        base,
        steps,
        keep_empty: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_edit::{RewritableCommit, RewriteStop};

    fn range(old_start: u32, old_count: u32, new_start: u32, new_count: u32) -> Range {
        Range {
            old_start,
            old_count,
            new_start,
            new_count,
        }
    }

    fn hunks(ranges: &[Range]) -> FileHunks {
        FileHunks {
            binary: false,
            hunks: ranges
                .iter()
                .map(|&range| DiffHunk {
                    range,
                    body: Vec::new(),
                })
                .collect(),
        }
    }

    fn modified(path: &str) -> FileChange {
        FileChange {
            status: b'M',
            path: path.to_owned(),
            old_path: None,
        }
    }

    fn commit(oid: &str, files: Vec<FileChange>) -> CommitChanges {
        CommitChanges {
            oid: oid.to_owned(),
            files,
        }
    }

    /// Walks `range` of `f.txt` through commits whose `f.txt` diffs are `diffs`.
    fn walk(range: Range, diffs: &[&[Range]]) -> Walk {
        let commits: Vec<CommitChanges> = (0..diffs.len())
            .map(|i| commit(&format!("c{i}"), vec![modified("f.txt")]))
            .collect();
        walk_back::<()>("f.txt", range, &commits, |i, _| Ok(hunks(diffs[i]))).unwrap()
    }

    fn owner(at: usize, start: i64) -> Walk {
        Walk::Owner {
            at,
            path: "f.txt".to_owned(),
            start,
        }
    }

    #[test]
    fn cards_show_headers_and_cap_their_lines() {
        let out = b"diff --git a/f b/f\n--- a/f\n+++ b/f\n\
@@ -3 +3 @@\n-old\n+new\n@@ -10,0 +11,3 @@\n+a\n+b\n+c\n\\ No newline at end of file\n";
        let parsed = parse_hunks(out);
        let (lines, more) = card_lines(&parsed.hunks, 12);
        assert_eq!(
            lines,
            vec![
                CardLine::Hunk("@@ -3 +3 @@".into()),
                CardLine::Removed(b"old".to_vec()),
                CardLine::Added(b"new".to_vec()),
                CardLine::Hunk("@@ -10,0 +11,3 @@".into()),
                CardLine::Added(b"a".to_vec()),
                CardLine::Added(b"b".to_vec()),
                CardLine::Added(b"c".to_vec()),
            ]
        );
        assert_eq!(more, 0);
        // Capped: the second hunk's header only comes with a line shown.
        let (lines, more) = card_lines(&parsed.hunks, 2);
        assert_eq!(lines.len(), 3);
        assert_eq!(more, 3);
        let (lines, more) = card_lines(&parsed.hunks, 3);
        assert_eq!(lines.len(), 5);
        assert_eq!(more, 2);
    }

    #[test]
    fn parses_u0_hunks_with_tricky_lines() {
        let out = b"diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n\
@@ -3 +3 @@ fn x\n--- old\n+++ new\n@@ -10,0 +11,2 @@\n+a\n+b\n\\ No newline at end of file\n\
@@ -20,2 +21,0 @@\n-x\n-y\n";
        let parsed = parse_hunks(out);
        assert!(!parsed.binary);
        assert_eq!(parsed.hunks.len(), 3);
        assert_eq!(parsed.hunks[0].range, range(3, 1, 3, 1));
        assert_eq!(parsed.hunks[0].body, b"--- old\n+++ new\n");
        assert_eq!(parsed.hunks[1].range, range(10, 0, 11, 2));
        assert_eq!(
            parsed.hunks[1].body,
            b"+a\n+b\n\\ No newline at end of file\n"
        );
        assert_eq!(parsed.hunks[2].range, range(20, 2, 21, 0));
    }

    #[test]
    fn parses_log_patches_by_file() {
        let out = b"\x01aaa\n\ndiff --git a/src/x y.rs b/src/x y.rs\nindex 1..2 100644\n\
--- a/src/x y.rs\n+++ b/src/x y.rs\n@@ -2 +2 @@\n-a\n+b\n\
diff --git a/old.rs b/new.rs\nsimilarity index 90%\nrename from old.rs\nrename to new.rs\n\
@@ -5,0 +6 @@\n+c\n\
diff --git \"a/t\\tq.txt\" \"b/t\\tq.txt\"\nold mode 100644\nnew mode 100755\n\
diff --git a/p.png b/p.png\nBinary files a/p.png and b/p.png differ\n\
\x01bbb\n\ndiff --git a/n.txt b/n.txt\nnew file mode 100644\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1 @@\n+n\n";
        let commits = parse_log_patches(out);
        assert_eq!(commits.len(), 2);
        let (oid, files) = &commits[0];
        assert_eq!(oid, "aaa");
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["src/x y.rs", "new.rs", "t\tq.txt", "p.png"]);
        assert_eq!(files[0].1.hunks[0].range, range(2, 1, 2, 1));
        assert_eq!(files[1].1.hunks[0].range, range(5, 0, 6, 1));
        assert!(files[2].1.hunks.is_empty());
        assert!(files[3].1.binary);
        assert_eq!(commits[1].1[0].0, "n.txt");
    }

    #[test]
    fn walk_names_follow_renames_back() {
        let files = vec![
            source("c.rs", b'M', &[range(1, 1, 1, 1)]),
            source("x.rs", b'A', &[]),
        ];
        let walk = vec![
            commit(
                "c0",
                vec![FileChange {
                    status: b'R',
                    path: "c.rs".to_owned(),
                    old_path: Some("b.rs".to_owned()),
                }],
            ),
            commit(
                "c1",
                vec![FileChange {
                    status: b'R',
                    path: "b.rs".to_owned(),
                    old_path: Some("a.rs".to_owned()),
                }],
            ),
        ];
        assert_eq!(walk_names(&files, &walk), ["a.rs", "b.rs", "c.rs"]);
    }

    #[test]
    fn parses_binary_diffs() {
        let out = b"diff --git a/p.png b/p.png\nindex 1..2 100644\nBinary files a/p.png and b/p.png differ\n";
        assert!(parse_hunks(out).binary);
    }

    #[test]
    fn parses_log_name_status() {
        let out = b"\x01aaa\0\0M\0src/a.rs\0R087\0old.rs\0new.rs\0\n\x01bbb\0\0A\0b.txt\0";
        let commits = parse_log_changes(out);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].oid, "aaa");
        assert_eq!(commits[0].files[0], modified("src/a.rs"));
        assert_eq!(commits[0].files[1].path, "new.rs");
        assert_eq!(commits[0].files[1].old_path.as_deref(), Some("old.rs"));
        assert_eq!(commits[1].files[0].status, b'A');
    }

    #[test]
    fn parses_raw_diff_tree() {
        let out = b":100644 100755 aaa bbb M\0run.sh\0:000000 100644 000 ccc A\0new.txt\0:100644 100644 ddd eee M\0f.txt\0";
        assert_eq!(
            parse_raw(out),
            vec![
                (b'M', "run.sh".to_owned(), true),
                (b'A', "new.txt".to_owned(), false),
                (b'M', "f.txt".to_owned(), false),
            ]
        );
    }

    #[test]
    fn overlapping_lines_find_their_commit() {
        // The hunk changes line 5; c0 changed line 9, c1 lines 4-6.
        let found = walk(
            range(5, 1, 5, 1),
            &[&[range(9, 1, 9, 1)], &[range(4, 0, 4, 3)]],
        );
        assert_eq!(found, owner(1, 4));
    }

    #[test]
    fn touching_lines_count() {
        // c0 changed line 6, right below the hunk's line 5.
        assert_eq!(
            walk(range(5, 1, 5, 1), &[&[range(6, 1, 6, 1)]]),
            owner(0, 4)
        );
        // An insertion after line 5 touches line 5's change.
        assert_eq!(
            walk(range(5, 0, 6, 1), &[&[range(5, 1, 5, 1)]]),
            owner(0, 5)
        );
        // Line 7 is one line away: no owner.
        assert_eq!(walk(range(5, 1, 5, 1), &[&[range(7, 1, 7, 1)]]), Walk::None);
    }

    #[test]
    fn lines_shift_through_later_commits() {
        // c0 added 3 lines at the top, so line 10 was line 7 before it; c1
        // changed line 7.
        let found = walk(
            range(10, 1, 10, 1),
            &[&[range(0, 0, 1, 3)], &[range(7, 1, 7, 1)]],
        );
        assert_eq!(found, owner(1, 6));
        // c0 removed 2 lines at the top: line 10 was line 12.
        let found = walk(
            range(10, 1, 10, 1),
            &[&[range(1, 2, 0, 0)], &[range(12, 1, 12, 1)]],
        );
        assert_eq!(found, owner(1, 11));
        // Changes below the hunk move nothing.
        let found = walk(
            range(3, 1, 3, 1),
            &[&[range(20, 0, 21, 5)], &[range(3, 1, 3, 1)]],
        );
        assert_eq!(found, owner(1, 2));
    }

    #[test]
    fn a_hunk_spanning_two_commits_goes_to_the_newer() {
        // Lines 4-6: c0 changed 6, c1 changed 4.
        let found = walk(
            range(4, 3, 4, 3),
            &[&[range(6, 1, 6, 1)], &[range(4, 1, 4, 1)]],
        );
        assert_eq!(found, owner(0, 3));
    }

    #[test]
    fn renames_are_followed_and_additions_own_everything() {
        let commits = vec![
            commit(
                "c0",
                vec![FileChange {
                    status: b'R',
                    path: "new.rs".to_owned(),
                    old_path: Some("old.rs".to_owned()),
                }],
            ),
            commit("c1", vec![modified("other.rs")]),
            commit(
                "c2",
                vec![FileChange {
                    status: b'A',
                    path: "old.rs".to_owned(),
                    old_path: None,
                }],
            ),
        ];
        let found =
            walk_back::<()>("new.rs", range(5, 1, 5, 1), &commits, |_, _| Ok(hunks(&[]))).unwrap();
        assert_eq!(
            found,
            Walk::Owner {
                at: 2,
                path: "old.rs".to_owned(),
                start: 4,
            }
        );
    }

    #[test]
    fn binary_history_ends_the_walk() {
        let commits = vec![commit("c0", vec![modified("f.txt")])];
        let found = walk_back::<()>("f.txt", range(1, 1, 1, 1), &commits, |_, _| {
            Ok(FileHunks {
                binary: true,
                hunks: Vec::new(),
            })
        })
        .unwrap();
        assert_eq!(found, Walk::None);
    }

    #[test]
    fn fixup_patches_recount_their_hunks() {
        let change = DiffHunk {
            range: range(9, 1, 9, 2),
            body: b"-x\n+y\n+z\n".to_vec(),
        };
        let insert = DiffHunk {
            range: range(30, 0, 31, 1),
            body: b"+new\n".to_vec(),
        };
        let delete = DiffHunk {
            range: range(40, 1, 41, 0),
            body: b"-gone\n".to_vec(),
        };
        let patch = fixup_patch("src/a b.rs", &[(20, &insert), (2, &change), (25, &delete)]);
        assert_eq!(
            String::from_utf8(patch).unwrap(),
            "diff --git a/src/a b.rs b/src/a b.rs\n--- a/src/a b.rs\n+++ b/src/a b.rs\n\
@@ -3,1 +3,2 @@\n-x\n+y\n+z\n\
@@ -20,0 +22,1 @@\n+new\n\
@@ -26,1 +27,0 @@\n-gone\n"
        );
    }

    fn list(n: usize, pushed_from: usize) -> Rewritable {
        Rewritable {
            head: "c0".to_owned(),
            commits: (0..n)
                .map(|i| RewritableCommit {
                    oid: format!("c{i}"),
                    parent: Some(format!("c{}", i + 1)),
                    subject: format!("subject {i}"),
                    body: String::new(),
                    pushed: i >= pushed_from,
                })
                .collect(),
            stop: RewriteStop::Base,
        }
    }

    fn source(path: &str, status: u8, ranges: &[Range]) -> SourceFile {
        SourceFile {
            path: path.to_owned(),
            status,
            mode_changed: false,
            diff: hunks(ranges),
        }
    }

    #[test]
    fn absorb_groups_by_target_and_lists_what_stays() {
        let list = list(4, 2);
        let files = vec![
            source(
                "f.txt",
                b'M',
                &[range(2, 1, 2, 1), range(50, 1, 50, 1), range(80, 1, 80, 1)],
            ),
            source("new.txt", b'A', &[]),
        ];
        // c0 changed line 2, c2 (pushed) line 50; nothing changed line 80.
        let walk: Vec<CommitChanges> = (0..4)
            .map(|i| commit(&format!("c{i}"), vec![modified("f.txt")]))
            .collect();
        let diffs: [&[Range]; 4] = [&[range(2, 1, 2, 1)], &[], &[range(50, 1, 50, 1)], &[]];
        let result = absorb::<()>(&list, None, &files, &walk, |i, _| Ok(hunks(diffs[i]))).unwrap();
        assert_eq!(result.targets.len(), 2);
        assert_eq!(result.targets[0].oid, "c0");
        assert_eq!(result.targets[1].oid, "c2");
        assert!(result.targets[1].pushed);
        assert_eq!(result.changes(false), 1);
        assert_eq!(result.changes(true), 2);
        let reasons = |stays: Vec<AbsorbStay>| -> Vec<(String, StayReason, u32)> {
            stays
                .into_iter()
                .map(|s| (s.path, s.reason, s.hunks))
                .collect()
        };
        assert_eq!(
            reasons(result.stays(false)),
            vec![
                ("f.txt".to_owned(), StayReason::NoOwner, 1),
                ("f.txt".to_owned(), StayReason::Pushed, 1),
                ("new.txt".to_owned(), StayReason::Added, 0),
            ]
        );
        assert_eq!(result.stays(true).len(), 2);
        assert_eq!(result.reach(&list, false), (1, 0));
        assert_eq!(result.reach(&list, true), (3, 1));
    }

    #[test]
    fn a_source_commit_walks_from_its_parent() {
        let list = list(3, 9);
        let files = vec![source("f.txt", b'M', &[range(2, 1, 2, 1)])];
        // The walk is c2 only (after source c1).
        let walk = vec![commit("c2", vec![modified("f.txt")])];
        let result = absorb::<()>(&list, Some(1), &files, &walk, |_, _| {
            Ok(hunks(&[range(2, 1, 2, 1)]))
        })
        .unwrap();
        assert_eq!(result.targets[0].index, 2);
        assert!(result.empties_source(false));
    }

    #[test]
    fn fixup_plans_follow_their_targets() {
        let list = list(4, 9);
        let plan = fixup_plan(
            &list,
            &[(2, "f2".to_owned()), (0, "f0".to_owned())],
            Some(1),
        )
        .unwrap();
        assert_eq!(plan.base.as_deref(), Some("c3"));
        assert_eq!(
            plan.steps,
            vec![
                RewriteStep::Pick("c2".to_owned()),
                RewriteStep::Fixup("f2".to_owned()),
                RewriteStep::Drop("c1".to_owned()),
                RewriteStep::Pick("c0".to_owned()),
                RewriteStep::Fixup("f0".to_owned()),
            ]
        );
        assert!(fixup_plan(&list, &[], None).is_none());
    }
}
