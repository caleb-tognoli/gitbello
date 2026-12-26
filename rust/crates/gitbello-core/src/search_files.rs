//! Search in repo with Regex: the files are read and matched in Rust with
//! Find in file's matcher ([`FindQuery::regex`]), so the matches shown are
//! the ones Replace writes (docs/SEARCH.md § Regex).
//!
//! The working copy's files are the ones `git grep --untracked` reads (`git
//! ls-files`, with Include ignored and the Files filter), read from disk a
//! batch at a time across a few threads; a commit's come from its tree
//! through one `cat-file --batch` ([`GitBackend::search_blobs`]). Binary
//! files are skipped as `-I` skips them. Each file's lines become
//! [`GrepRecord`]s, matches and context lines, in path order, as `git grep`
//! would print them.
//!
//! Replace re-reads each file and replaces a listed match only where its
//! line still reads as listed ([`replace_bytes`]), keeping line endings and
//! a byte order mark; [`preview_replace`] shows a line with each match's
//! replacement beside it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::thread;

use crate::backend::GitBackend;
use crate::diff::find::{line_body, FindQuery};
use crate::diff::looks_binary;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::repo::git_path;
use crate::search::{SearchQuery, SearchResults, MAX_CONTEXT};

pub use crate::search::GrepRecord;

/// Files read and matched per batch.
const BATCH_FILES: usize = 256;
/// A commit's batch also ends past this many bytes.
const BATCH_BYTES: usize = 16 << 20;
/// Threads matching a batch at most.
const MAX_THREADS: usize = 6;

/// The matcher of a Regex query, or the pattern's error as one line.
pub fn regex_query(query: &SearchQuery) -> Result<Option<FindQuery>, GitError> {
    FindQuery::regex(&query.text, query.match_case, query.whole_word)
        .map_err(|err| GitError::new("search", GitErrorKind::Other, err.0))
}

/// The matcher of `query` in Rust, for a file's text typed in: its Regex,
/// or its fixed string as `git grep -F` matches it; `None` for an empty
/// text or a pattern that does not compile.
pub fn query_matcher(query: &SearchQuery) -> Option<FindQuery> {
    if query.regex {
        regex_query(query).ok().flatten()
    } else {
        FindQuery::new(&query.text, query.match_case, query.whole_word)
    }
}

/// Searches the files `query` names with its Regex, handing each line to
/// `sink` as `git grep` would ([`GitBackend::grep`]'s contract); `sink`
/// returns false to stop.
pub fn grep_regex(
    backend: &dyn GitBackend,
    toplevel: &Path,
    query: &SearchQuery,
    cancel: &CancelToken,
    sink: &mut dyn FnMut(GrepRecord) -> bool,
) -> Result<(), GitError> {
    let Some(matcher) = regex_query(query)? else {
        return Ok(());
    };
    let context = query.context.min(MAX_CONTEXT);
    let mut emit = |found: Vec<Vec<GrepRecord>>| -> bool {
        for record in found.into_iter().flatten() {
            if !sink(record) {
                return false;
            }
        }
        true
    };
    if query.rev.is_some() {
        let mut batch: Vec<(String, Vec<u8>)> = Vec::new();
        let mut bytes = 0;
        let mut stopped = false;
        backend.search_blobs(toplevel, query, cancel, &mut |path, blob| {
            bytes += blob.len();
            batch.push((path, blob));
            if batch.len() < BATCH_FILES && bytes < BATCH_BYTES {
                return true;
            }
            bytes = 0;
            let found = match_files(std::mem::take(&mut batch), &matcher, context, cancel);
            stopped = !emit(found);
            !stopped
        })?;
        if !stopped && !batch.is_empty() {
            emit(match_files(batch, &matcher, context, cancel));
        }
        return check_cancel(cancel);
    }
    let mut paths = backend.list_search_paths(toplevel, query, cancel)?;
    paths.sort_unstable();
    paths.dedup();
    let remote = crate::files::is_remote(toplevel);
    for chunk in paths.chunks(BATCH_FILES) {
        check_cancel(cancel)?;
        if remote {
            // One round trip per chunk on an SSH host.
            let full: Vec<PathBuf> = chunk
                .iter()
                .map(|path| toplevel.join(git_path(path.as_bytes())))
                .collect();
            let read = crate::files::read_many_files(&full, REMOTE_FILE_MAX)
                .map_err(|err| GitError::new("search", GitErrorKind::Io, err.to_string()))?;
            let files: Vec<(String, Vec<u8>)> = chunk
                .iter()
                .zip(read)
                .filter_map(|(path, read)| read.ok().map(|(bytes, _)| (path.clone(), bytes)))
                .collect();
            if !emit(match_files(files, &matcher, context, cancel)) {
                return Ok(());
            }
            continue;
        }
        let found = parallel(chunk.to_vec(), |path| {
            if cancel.is_cancelled() {
                return Vec::new();
            }
            match read_file(&toplevel.join(git_path(path.as_bytes()))) {
                Some(bytes) => file_records(&path, &bytes, &matcher, context),
                None => Vec::new(),
            }
        });
        if !emit(found) {
            return Ok(());
        }
    }
    check_cancel(cancel)
}

fn check_cancel(cancel: &CancelToken) -> Result<(), GitError> {
    if cancel.is_cancelled() {
        Err(GitError::new(
            "search",
            GitErrorKind::Cancelled,
            "cancelled",
        ))
    } else {
        Ok(())
    }
}

/// The most read of one file on an SSH host (local reads are whole).
const REMOTE_FILE_MAX: u64 = 1 << 32;

/// A working-copy file's bytes; `None` for one that is gone, a folder (a
/// submodule) or a link.
fn read_file(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path).ok()?; // fs: local (Search reads SSH hosts in batches)
                                                      // fs: local (Search reads SSH hosts in batches)
    if !meta.is_file() {
        return None;
    }
    std::fs::read(path).ok() // fs: local (Search reads SSH hosts in batches)
}

fn match_files(
    files: Vec<(String, Vec<u8>)>,
    matcher: &FindQuery,
    context: u32,
    cancel: &CancelToken,
) -> Vec<Vec<GrepRecord>> {
    parallel(files, |(path, bytes)| {
        if cancel.is_cancelled() {
            return Vec::new();
        }
        file_records(&path, &bytes, matcher, context)
    })
}

/// `work` over `items` on a few threads; the results in `items`' order.
fn parallel<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let threads = thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, MAX_THREADS)
        .min(items.len().max(1));
    if threads <= 1 {
        return items.into_iter().map(work).collect();
    }
    let mut lanes: Vec<Vec<(usize, T)>> = (0..threads).map(|_| Vec::new()).collect();
    for (index, item) in items.into_iter().enumerate() {
        lanes[index % threads].push((index, item));
    }
    let work = &work;
    let mut out: Vec<(usize, R)> = thread::scope(|scope| {
        let handles: Vec<_> = lanes
            .into_iter()
            .map(|lane| {
                scope.spawn(crate::git::carry_run(move || {
                    lane.into_iter()
                        .map(|(index, item)| (index, work(item)))
                        .collect::<Vec<_>>()
                }))
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    out.sort_unstable_by_key(|(index, _)| *index);
    out.into_iter().map(|(_, r)| r).collect()
}

/// A matching line: its index, text and matches (characters).
type Found = (usize, String, Vec<(u32, u32)>);

/// The records of one file (`path` `/`-separated): its matching lines and,
/// with `context`, the lines around them; none for a binary file.
pub fn file_records(
    path: &str,
    bytes: &[u8],
    matcher: &FindQuery,
    context: u32,
) -> Vec<GrepRecord> {
    if looks_binary(bytes) {
        return Vec::new();
    }
    let mut lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    if bytes.ends_with(b"\n") {
        lines.pop();
    }
    let mut found: Vec<Found> = Vec::new();
    for (index, raw) in lines.iter().enumerate() {
        let text = String::from_utf8_lossy(line_body(raw));
        let ranges = matcher.byte_ranges(&text);
        if !ranges.is_empty() {
            let ranges = char_ranges(&text, &ranges);
            found.push((index, text.into_owned(), ranges));
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let path = git_path(path.as_bytes());
    let record = |index: usize, text: String, ranges: Vec<(u32, u32)>| GrepRecord {
        path: path.clone(),
        number: u32::try_from(index + 1).unwrap_or(u32::MAX),
        context: ranges.is_empty(),
        text,
        ranges,
    };
    if context == 0 {
        return found
            .into_iter()
            .map(|(index, text, ranges)| record(index, text, ranges))
            .collect();
    }
    let context = context as usize;
    let mut out = Vec::new();
    // The next line not yet given.
    let mut next = 0;
    let mut matches = found.into_iter().peekable();
    while let Some((index, text, ranges)) = matches.next() {
        let first = next.max(index.saturating_sub(context));
        for (before, raw) in lines.iter().enumerate().take(index).skip(first) {
            let text = String::from_utf8_lossy(line_body(raw)).into_owned();
            out.push(record(before, text, Vec::new()));
        }
        out.push(record(index, text, ranges));
        next = index + 1;
        // The lines after, up to the next match.
        let until = matches
            .peek()
            .map_or(lines.len(), |(n, _, _)| *n)
            .min(index + 1 + context);
        for (after, raw) in lines.iter().enumerate().take(until).skip(next) {
            let text = String::from_utf8_lossy(line_body(raw)).into_owned();
            out.push(record(after, text, Vec::new()));
        }
        next = next.max(until);
    }
    out
}

/// `ranges` (byte offsets in `text`, in order) as character offsets.
fn char_ranges(text: &str, ranges: &[(usize, usize)]) -> Vec<(u32, u32)> {
    let mut out = Vec::with_capacity(ranges.len());
    let mut chars = 0usize;
    let mut at = 0usize;
    let count_to = |to: usize, chars: &mut usize, at: &mut usize| {
        *chars += text[*at..to].chars().count();
        *at = to;
    };
    for &(start, end) in ranges {
        count_to(start, &mut chars, &mut at);
        let from = chars;
        count_to(end, &mut chars, &mut at);
        out.push((to_u32(from), to_u32(chars)));
    }
    out
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

// --- Replace ----------------------------------------------------------------

/// The hash a listed line keeps of its whole text (as the results read it:
/// without its ending, a first line without its byte order mark), so a
/// replace can tell the line still reads as listed.
pub fn line_hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The hash a replace keeps of a file it wrote (its undo checks the file
/// still holds what was written).
pub fn bytes_hash(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// What a match becomes: the replacement as typed, or with a Regex search
/// its groups expanded, `\n`, `\t` and `\\` read (Find in file's rules,
/// [`FindQuery::replacement`]).
#[derive(Debug, Clone)]
pub struct Replacer {
    template: String,
    matcher: Option<FindQuery>,
}

impl Replacer {
    /// The replacer of `query`'s matches; the pattern's error when it does
    /// not compile.
    pub fn new(query: &SearchQuery, template: &str) -> Result<Self, GitError> {
        let matcher = if query.regex {
            regex_query(query)?
        } else {
            None
        };
        Ok(Self {
            template: template.to_owned(),
            matcher,
        })
    }

    pub fn template(&self) -> &str {
        &self.template
    }

    /// What the match starting at byte `start` of `text` becomes.
    pub fn replacement(&self, text: &str, start: usize) -> String {
        match &self.matcher {
            Some(matcher) => matcher.replacement(text, start, &self.template),
            None => self.template.clone(),
        }
    }
}

/// A line with its matches' replacements shown beside them: `text` holds
/// each match followed by what it becomes (a line break in it as `↵`);
/// `old` and `new` are where those are, as `[start, end)` character offsets
/// in `text`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplacePreview {
    pub text: String,
    pub old: Vec<(u32, u32)>,
    pub new: Vec<(u32, u32)>,
}

impl ReplacePreview {
    /// Where `ranges` of the line without the replacements (character
    /// offsets, in order) are in `text`: each as its pieces around the
    /// replacements in it, with the range it is a piece of.
    pub fn place(&self, ranges: &[(u32, u32)]) -> Vec<((u32, u32), usize)> {
        let mut out = Vec::new();
        for (index, &(start, end)) in ranges.iter().enumerate() {
            let mut from = start;
            // Characters inserted before `from`.
            let mut shift = 0;
            for &(new_start, new_end) in &self.new {
                let at = new_start - shift;
                if at >= end {
                    break;
                }
                if at > from {
                    out.push(((from + shift, at + shift), index));
                    from = at;
                }
                shift += new_end - new_start;
            }
            if end > from {
                out.push(((from + shift, end + shift), index));
            }
        }
        out
    }
}

/// `text` with the replacement of each match of `ranges` (character
/// offsets, in order) inserted after it.
pub fn preview_replace(text: &str, ranges: &[(u32, u32)], replacer: &Replacer) -> ReplacePreview {
    let bytes = byte_ranges(text, ranges);
    let mut out = ReplacePreview::default();
    let mut chars = 0u32;
    let mut done = 0;
    let push = |out: &mut ReplacePreview, piece: &str, chars: &mut u32| {
        out.text.push_str(piece);
        *chars += to_u32(piece.chars().count());
    };
    for (start, end) in bytes {
        push(&mut out, &text[done..start], &mut chars);
        let from = chars;
        push(&mut out, &text[start..end], &mut chars);
        out.old.push((from, chars));
        let new: String = replacer
            .replacement(text, start)
            .chars()
            .filter(|&c| c != '\r')
            .map(|c| if c == '\n' { '↵' } else { c })
            .collect();
        let from = chars;
        push(&mut out, &new, &mut chars);
        if chars > from {
            out.new.push((from, chars));
        }
        done = end;
    }
    push(&mut out, &text[done..], &mut chars);
    out
}

/// `ranges` (character offsets in `text`, in order, not overlapping) as
/// byte offsets; ranges past the text's end are left out.
fn byte_ranges(text: &str, ranges: &[(u32, u32)]) -> Vec<(usize, usize)> {
    let mut starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    starts.push(text.len());
    let mut out = Vec::with_capacity(ranges.len());
    let mut last = 0;
    for &(from, to) in ranges {
        let (Some(&start), Some(&end)) = (starts.get(from as usize), starts.get(to as usize))
        else {
            break;
        };
        if start < last || end <= start {
            continue;
        }
        out.push((start, end));
        last = end;
    }
    out
}

/// Which listed matches a replace takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceScope {
    /// Every listed match.
    All,
    /// File `index`'s ([`SearchResults::file`]).
    File(usize),
    /// Matching line `index`'s ([`SearchResults::line`]).
    Line(usize),
}

/// The files and lines `scope` takes from `results` (lines without a
/// match, a file's name, left out).
pub fn edits_of(results: &SearchResults, scope: ReplaceScope) -> Vec<FileEdit> {
    let lines = |range: std::ops::Range<usize>| -> Vec<LineEdit> {
        results.lines()[range]
            .iter()
            .filter(|l| !l.ranges.is_empty())
            .map(|l| LineEdit {
                number: l.number,
                hash: l.hash,
                ranges: l.ranges.clone(),
            })
            .collect()
    };
    let file_edit = |index: usize, range: std::ops::Range<usize>| {
        let file = results.file(index)?;
        let lines = lines(range);
        (!lines.is_empty()).then(|| FileEdit {
            path: file.path.clone(),
            lines,
        })
    };
    match scope {
        ReplaceScope::All => (0..results.files().len())
            .filter_map(|index| file_edit(index, results.files()[index].lines.clone()))
            .collect(),
        ReplaceScope::File(index) => results
            .file(index)
            .and_then(|f| file_edit(index, f.lines.clone()))
            .into_iter()
            .collect(),
        ReplaceScope::Line(index) => results
            .line(index)
            .and_then(|l| file_edit(l.file, index..index + 1))
            .into_iter()
            .collect(),
    }
}

/// A listed line to replace in: its number, the hash of its text as listed
/// ([`line_hash`]) and its matches (character offsets in the whole line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    pub number: u32,
    pub hash: u64,
    pub ranges: Vec<(u32, u32)>,
}

/// A file's listed lines to replace in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    pub path: PathBuf,
    pub lines: Vec<LineEdit>,
}

/// A file a replace wrote: its bytes before and the hash of what it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoFile {
    pub path: PathBuf,
    pub before: Vec<u8>,
    pub after: u64,
}

/// What a replace did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceOutcome {
    /// Matches replaced.
    pub replaced: usize,
    /// Files written, with what puts each back.
    pub written: Vec<UndoFile>,
    /// Files with a listed line that no longer reads as listed (or gone):
    /// those lines were left.
    pub changed: Vec<PathBuf>,
    /// Files that are not UTF-8 text: left whole.
    pub not_text: Vec<PathBuf>,
    /// All files mode: counted matches left because they are not on a
    /// file's lines (removed lines, a deleted file).
    pub removed: usize,
    /// All files mode: counted matches left inside conflict blocks.
    pub in_blocks: usize,
    /// What stopped it before the last file, after it wrote some.
    pub stopped: Option<GitError>,
    /// Files being written when their SSH host dropped: they hold their old
    /// or their new bytes. An undo puts back those that were written.
    pub unsure: Vec<UndoFile>,
}

/// What an undone replace did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UndoReplaceOutcome {
    /// Files given their bytes back.
    pub restored: Vec<PathBuf>,
    /// Files edited since the replace: left as they are.
    pub left: Vec<PathBuf>,
}

/// A file's bytes after replacing the matches of `lines` in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileReplace {
    /// Not UTF-8: nothing replaced.
    NotText,
    /// `bytes` with `count` matches replaced; `skipped` when a listed line
    /// no longer reads as listed (it was left).
    Done {
        bytes: Vec<u8>,
        count: usize,
        skipped: bool,
    },
}

/// Replaces the matches of `lines` (in line order) in a file's `bytes`:
/// each line only where it still reads as listed, its ending and a byte
/// order mark kept, a line break in a replacement written as the line's
/// own ending.
pub fn replace_bytes(bytes: &[u8], lines: &[LineEdit], replacer: &Replacer) -> FileReplace {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return FileReplace::NotText;
    };
    let mut edits = lines.iter().peekable();
    let mut out = String::with_capacity(text.len() + 64);
    let mut count = 0;
    let mut skipped = false;
    for (index, segment) in text.split_inclusive('\n').enumerate() {
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        while edits.next_if(|e| e.number < number).is_some() {
            skipped = true;
        }
        let Some(edit) = edits.next_if(|e| e.number == number) else {
            out.push_str(segment);
            continue;
        };
        let (body, ending) = if let Some(body) = segment.strip_suffix("\r\n") {
            (body, "\r\n")
        } else if let Some(body) = segment.strip_suffix('\n') {
            (body, "\n")
        } else {
            (segment, "")
        };
        let (bom, body) = match body.strip_prefix('\u{feff}') {
            Some(rest) if index == 0 => ("\u{feff}", rest),
            _ => ("", body),
        };
        if line_hash(body) != edit.hash {
            skipped = true;
            out.push_str(segment);
            continue;
        }
        out.push_str(bom);
        let mut done = 0;
        for (start, end) in byte_ranges(body, &edit.ranges) {
            out.push_str(&body[done..start]);
            let new = replacer.replacement(body, start);
            if ending == "\r\n" {
                out.push_str(&new.replace("\r\n", "\n").replace('\n', "\r\n"));
            } else {
                out.push_str(&new);
            }
            count += 1;
            done = end;
        }
        out.push_str(&body[done..]);
        out.push_str(ending);
    }
    // Lines listed past the file's end.
    skipped |= edits.next().is_some();
    FileReplace::Done {
        bytes: out.into_bytes(),
        count,
        skipped,
    }
}

/// Files a replace reads, then writes, at a time on an SSH host (each batch
/// in few round trips). On this computer files go one by one.
const REPLACE_BATCH_FILES: usize = 64;

fn replace_batch(toplevel: &Path) -> usize {
    if crate::files::is_remote(toplevel) {
        REPLACE_BATCH_FILES
    } else {
        1
    }
}

/// The bytes of each file at `paths` under `toplevel`, `None` for one that
/// can't be read; an error when their SSH host can't be reached.
fn read_batch(
    toplevel: &Path,
    paths: &[&Path],
    what: &str,
) -> Result<Vec<Option<Vec<u8>>>, GitError> {
    if !crate::files::is_remote(toplevel) {
        return Ok(paths
            .iter()
            .map(|path| crate::files::read(toplevel.join(path)).ok())
            .collect());
    }
    let full: Vec<PathBuf> = paths.iter().map(|path| toplevel.join(path)).collect();
    let read = crate::files::read_many(&full, REMOTE_FILE_MAX)
        .map_err(|err| GitError::file(what, &err))?;
    Ok(read
        .into_iter()
        .map(|file| file.ok().filter(|(_, longer)| !longer).map(|(b, _)| b))
        .collect())
}

/// A file's bytes before and after a replace of `count` matches.
struct Replaced {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
    count: usize,
}

/// Writes a batch of replaced files into `outcome`: what was written, and
/// what failed (which stops the replace).
fn write_batch(toplevel: &Path, batch: Vec<Replaced>, outcome: &mut ReplaceOutcome) {
    let mut undo = Vec::with_capacity(batch.len());
    let mut files = Vec::with_capacity(batch.len());
    for file in batch {
        files.push((toplevel.join(&file.path), file.after));
        undo.push((file.path, file.before, file.count));
    }
    let results = crate::files::write_many(&files);
    for (((path, before, count), (_, after)), result) in undo.into_iter().zip(files).zip(results) {
        let undo = UndoFile {
            path,
            before,
            after: bytes_hash(&after),
        };
        match result {
            Ok(()) => {
                outcome.replaced += count;
                outcome.written.push(undo);
            }
            Err(err) => {
                let what = format!("replace in {}", undo.path.display());
                outcome.unsure.push(undo);
                outcome
                    .stopped
                    .get_or_insert_with(|| GitError::file(what, &err));
            }
        }
    }
}

/// A replace that stopped before it wrote anything failed; one that wrote
/// files says so with what stopped it, so they can be undone.
fn replace_result(mut outcome: ReplaceOutcome) -> Result<ReplaceOutcome, GitError> {
    let lost = outcome
        .stopped
        .as_ref()
        .is_some_and(|err| err.kind == GitErrorKind::SshConnect);
    if !lost {
        // Only a dropped host leaves a write in doubt.
        outcome.unsure.clear();
    }
    if outcome.written.is_empty() && outcome.unsure.is_empty() {
        if let Some(err) = outcome.stopped.take() {
            return Err(err);
        }
    }
    Ok(outcome)
}

/// Replaces the matches of `edits` in the files under `toplevel`, writing
/// each file that changed. Stops before the next batch once `cancel` is set
/// or a file can't be written.
pub fn replace_files(
    toplevel: &Path,
    edits: &[FileEdit],
    replacer: &Replacer,
    cancel: &CancelToken,
) -> Result<ReplaceOutcome, GitError> {
    let mut outcome = ReplaceOutcome::default();
    for chunk in edits.chunks(replace_batch(toplevel)) {
        if cancel.is_cancelled() || outcome.stopped.is_some() {
            break;
        }
        let paths: Vec<&Path> = chunk.iter().map(|edit| edit.path.as_path()).collect();
        let read = match read_batch(toplevel, &paths, "replace in files") {
            Ok(read) => read,
            Err(err) => {
                outcome.stopped = Some(err);
                break;
            }
        };
        let mut batch = Vec::new();
        for (edit, before) in chunk.iter().zip(read) {
            let Some(before) = before else {
                outcome.changed.push(edit.path.clone());
                continue;
            };
            match replace_bytes(&before, &edit.lines, replacer) {
                FileReplace::NotText => outcome.not_text.push(edit.path.clone()),
                FileReplace::Done {
                    bytes,
                    count,
                    skipped,
                } => {
                    if skipped {
                        outcome.changed.push(edit.path.clone());
                    }
                    if bytes != before {
                        batch.push(Replaced {
                            path: edit.path.clone(),
                            before,
                            after: bytes,
                            count,
                        });
                    }
                }
            }
        }
        write_batch(toplevel, batch, &mut outcome);
    }
    replace_result(outcome)
}

/// A file Replace all in All files mode takes: its path, whether it is
/// conflicted (the lines inside its conflict markers are left) and how many
/// matches Find counted in its card (those not on the file's lines are
/// counted as left).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WholeFileEdit {
    pub path: PathBuf,
    pub conflicted: bool,
    pub counted: usize,
}

/// A file's bytes with every match of `query` replaced by `template` (Find
/// in file's rules for each line, its ending and a byte order mark kept, a
/// line break in a replacement written as the line's own ending), and how
/// many it replaced; with `skip_blocks`, the lines from a `<<<<<<<` marker to
/// its `>>>>>>>` are left. `None` when the bytes are not UTF-8 text.
pub fn replace_all_bytes(
    bytes: &[u8],
    query: &FindQuery,
    template: &str,
    skip_blocks: bool,
) -> Option<(Vec<u8>, usize)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = String::with_capacity(text.len() + 64);
    let mut count = 0;
    let mut in_block = false;
    for (index, segment) in text.split_inclusive('\n').enumerate() {
        let (body, ending) = if let Some(body) = segment.strip_suffix("\r\n") {
            (body, "\r\n")
        } else if let Some(body) = segment.strip_suffix('\n') {
            (body, "\n")
        } else {
            (segment, "")
        };
        let (bom, body) = match body.strip_prefix('\u{feff}') {
            Some(rest) if index == 0 => ("\u{feff}", rest),
            _ => ("", body),
        };
        if skip_blocks {
            if is_marker(body, '<') {
                in_block = true;
            }
            if in_block {
                in_block = !is_marker(body, '>');
                out.push_str(segment);
                continue;
            }
        }
        let Some(replaced) = query.replace_in(body, template, None) else {
            out.push_str(segment);
            continue;
        };
        count += replaced.count;
        out.push_str(bom);
        if ending == "\r\n" {
            out.push_str(&replaced.text.replace("\r\n", "\n").replace('\n', "\r\n"));
        } else {
            out.push_str(&replaced.text);
        }
        out.push_str(ending);
    }
    Some((out.into_bytes(), count))
}

/// Whether `line` is a conflict marker made of seven `c`s (alone, or
/// followed by a space and a label).
fn is_marker(line: &str, c: char) -> bool {
    let mut chars = line.chars();
    (0..7).all(|_| chars.next() == Some(c)) && matches!(chars.next(), None | Some(' '))
}

/// Replaces every match of `query` in `files` under `toplevel` with
/// `template`, writing each file that changed. A missing file (deleted)
/// leaves its counted matches, as do matches Find counted that are not on
/// the file's lines: `removed` counts them, or `in_blocks` in a conflicted
/// file. Stops before the next batch once `cancel` is set or a file can't
/// be written.
pub fn replace_all_in_files(
    toplevel: &Path,
    files: &[WholeFileEdit],
    query: &FindQuery,
    template: &str,
    cancel: &CancelToken,
) -> Result<ReplaceOutcome, GitError> {
    let mut outcome = ReplaceOutcome::default();
    for chunk in files.chunks(replace_batch(toplevel)) {
        if cancel.is_cancelled() || outcome.stopped.is_some() {
            break;
        }
        let paths: Vec<&Path> = chunk.iter().map(|edit| edit.path.as_path()).collect();
        let read = match read_batch(toplevel, &paths, "replace in files") {
            Ok(read) => read,
            Err(err) => {
                outcome.stopped = Some(err);
                break;
            }
        };
        let mut batch = Vec::new();
        for (edit, before) in chunk.iter().zip(read) {
            let mut count = 0;
            if let Some(before) = before {
                match replace_all_bytes(&before, query, template, edit.conflicted) {
                    None => outcome.not_text.push(edit.path.clone()),
                    Some((bytes, replaced)) => {
                        count = replaced;
                        if bytes != before {
                            batch.push(Replaced {
                                path: edit.path.clone(),
                                before,
                                after: bytes,
                                count,
                            });
                        }
                    }
                }
            }
            let left = edit.counted.saturating_sub(count);
            if edit.conflicted {
                outcome.in_blocks += left;
            } else {
                outcome.removed += left;
            }
        }
        write_batch(toplevel, batch, &mut outcome);
    }
    replace_result(outcome)
}

/// Puts back the files a replace wrote, each one still holding what it
/// wrote; the others are left (one that already holds its old bytes needs
/// nothing). On an error the files put back so far stay so: running it
/// again does the rest.
pub fn undo_replace(toplevel: &Path, files: &[UndoFile]) -> Result<UndoReplaceOutcome, GitError> {
    let mut outcome = UndoReplaceOutcome::default();
    for chunk in files.chunks(replace_batch(toplevel)) {
        let paths: Vec<&Path> = chunk.iter().map(|undo| undo.path.as_path()).collect();
        let read = read_batch(toplevel, &paths, "undo replace in files")?;
        let mut batch = Vec::new();
        for (undo, current) in chunk.iter().zip(read) {
            if current.as_ref() == Some(&undo.before) {
                continue;
            }
            if current.as_deref().map(bytes_hash) == Some(undo.after) {
                batch.push((toplevel.join(&undo.path), undo.before.clone()));
                outcome.restored.push(undo.path.clone());
            } else {
                outcome.left.push(undo.path.clone());
            }
        }
        let results = crate::files::write_many(&batch);
        for ((file, _), result) in batch.iter().zip(results) {
            result.map_err(|err| {
                let path = file.strip_prefix(toplevel).unwrap_or(file);
                GitError::file(format!("undo replace in {}", path.display()), &err)
            })?;
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regex(pattern: &str) -> FindQuery {
        FindQuery::regex(pattern, false, false).unwrap().unwrap()
    }

    type Summary<'a> = (u32, bool, &'a str, Vec<(u32, u32)>);

    fn summary(records: &[GrepRecord]) -> Vec<Summary<'_>> {
        records
            .iter()
            .map(|r| (r.number, r.context, r.text.as_str(), r.ranges.clone()))
            .collect()
    }

    #[test]
    fn a_match_goes_around_the_replacements_in_it() {
        // `ab` replaced twice in `xabyab`: shown `xab--yab--`.
        let shown = ReplacePreview {
            text: "xab--yab--".into(),
            old: vec![(1, 3), (6, 8)],
            new: vec![(3, 5), (8, 10)],
        };
        // Before, up to, over and from the first replacement on.
        assert_eq!(shown.place(&[(0, 1), (1, 3)]), [((0, 1), 0), ((1, 3), 1)]);
        assert_eq!(shown.place(&[(2, 4)]), [((2, 3), 0), ((5, 6), 0)]);
        assert_eq!(shown.place(&[(3, 6)]), [((5, 8), 0)]);
        // The whole line, in the pieces around both.
        assert_eq!(shown.place(&[(0, 6)]), [((0, 3), 0), ((5, 8), 0)]);
        // Without replacements (each match deleted) nothing moves.
        assert_eq!(ReplacePreview::default().place(&[(2, 4)]), [((2, 4), 0)]);
    }

    #[test]
    fn matches_lines_in_characters() {
        let bytes = "\u{feff}né x1\r\nnone\nx22 x3\n".as_bytes();
        let out = file_records("a/b.txt", bytes, &regex(r"x\d+"), 0);
        assert_eq!(
            summary(&out),
            [
                (1, false, "né x1", vec![(3, 5)]),
                (3, false, "x22 x3", vec![(0, 3), (4, 6)])
            ]
        );
        assert_eq!(out[0].path, git_path(b"a/b.txt"));
        // Lazy and greedy differ.
        let lazy = file_records("f", b"<a><b>\n", &regex("<.*?>"), 0);
        assert_eq!(lazy[0].ranges, [(0, 3), (3, 6)]);
        let greedy = file_records("f", b"<a><b>\n", &regex("<.*>"), 0);
        assert_eq!(greedy[0].ranges, [(0, 6)]);
        // Binary files are skipped.
        assert!(file_records("f", b"x1\0", &regex("x"), 0).is_empty());
    }

    #[test]
    fn context_lines_join_and_stop_at_the_ends() {
        let bytes = b"1\nm\n3\n4\n5\nm\n7\n8\n9\nm";
        let out = file_records("f", bytes, &regex("m"), 1);
        let numbers: Vec<(u32, bool)> = out.iter().map(|r| (r.number, r.context)).collect();
        assert_eq!(
            numbers,
            [
                (1, true),
                (2, false),
                (3, true),
                (5, true),
                (6, false),
                (7, true),
                (9, true),
                (10, false)
            ]
        );
        // Matches closer than the context share the lines between them.
        let out = file_records("f", b"m\nx\nm\n", &regex("m"), 3);
        let numbers: Vec<(u32, bool)> = out.iter().map(|r| (r.number, r.context)).collect();
        assert_eq!(numbers, [(1, false), (2, true), (3, false)]);
    }

    fn edit(number: u32, text: &str, ranges: &[(u32, u32)]) -> LineEdit {
        LineEdit {
            number,
            hash: line_hash(text),
            ranges: ranges.to_vec(),
        }
    }

    fn plain(template: &str) -> Replacer {
        Replacer {
            template: template.to_owned(),
            matcher: None,
        }
    }

    fn replaced(bytes: &[u8], lines: &[LineEdit], replacer: &Replacer) -> (String, usize, bool) {
        match replace_bytes(bytes, lines, replacer) {
            FileReplace::Done {
                bytes,
                count,
                skipped,
            } => (String::from_utf8(bytes).unwrap(), count, skipped),
            FileReplace::NotText => panic!("not text"),
        }
    }

    #[test]
    fn replaces_listed_matches_keeping_endings_and_the_bom() {
        let file = "\u{feff}a x b x\r\nkeep x\r\nlast x";
        let lines = [
            edit(1, "a x b x", &[(2, 3), (6, 7)]),
            edit(3, "last x", &[(5, 6)]),
        ];
        let (out, count, skipped) = replaced(file.as_bytes(), &lines, &plain("yy"));
        assert_eq!(out, "\u{feff}a yy b yy\r\nkeep x\r\nlast yy");
        assert_eq!((count, skipped), (3, false));
        // A line break in the replacement takes the line's ending.
        let (out, _, _) = replaced(b"a x\r\nb\n", &[edit(1, "a x", &[(2, 3)])], &plain("1\n2"));
        assert_eq!(out, "a 1\r\n2\r\nb\n");
        // An empty replacement deletes.
        let (out, _, _) = replaced(b"a x\n", &[edit(1, "a x", &[(1, 3)])], &plain(""));
        assert_eq!(out, "a\n");
    }

    #[test]
    fn a_line_that_changed_or_is_gone_is_left() {
        let lines = [
            edit(1, "a x", &[(2, 3)]),
            edit(2, "b x", &[(2, 3)]),
            edit(9, "z", &[(0, 1)]),
        ];
        let (out, count, skipped) = replaced(b"a x\nb x!\n", &lines, &plain("y"));
        assert_eq!(out, "a y\nb x!\n");
        assert_eq!((count, skipped), (1, true));
        assert_eq!(
            replace_bytes(
                b"\xff x\n",
                &[edit(1, "\u{fffd} x", &[(2, 3)])],
                &plain("y")
            ),
            FileReplace::NotText
        );
    }

    #[test]
    fn a_regex_expands_its_groups_per_match() {
        let query = SearchQuery {
            text: r"(?<k>\w+)=(\d+)".to_owned(),
            regex: true,
            ..SearchQuery::default()
        };
        let replacer = Replacer::new(&query, r"$2:${k}\t$$").unwrap();
        let text = "a=1 bé=22";
        let ranges = char_ranges(
            text,
            &regex_query(&query).unwrap().unwrap().byte_ranges(text),
        );
        assert_eq!(ranges, [(0, 3), (4, 9)]);
        let (out, count, _) = replaced(text.as_bytes(), &[edit(1, text, &ranges)], &replacer);
        assert_eq!(out, "1:a\t$ 22:bé\t$");
        assert_eq!(count, 2);
        // The preview: each match, then what it becomes.
        let preview = preview_replace(text, &ranges, &replacer);
        assert_eq!(preview.text, "a=11:a\t$ bé=2222:bé\t$");
        assert_eq!(preview.old, [(0, 3), (9, 14)]);
        assert_eq!(preview.new, [(3, 8), (14, 21)]);
        // A line break shows as ↵; an empty replacement has no new range.
        let preview = preview_replace("x", &[(0, 1)], &plain("a\r\nb"));
        assert_eq!(preview.text, "xa↵b");
        assert!(preview_replace("x", &[(0, 1)], &plain("")).new.is_empty());
    }

    #[test]
    fn runs_in_order_across_threads() {
        let items: Vec<usize> = (0..1000).collect();
        assert_eq!(parallel(items.clone(), |n| n * 2), {
            items.iter().map(|n| n * 2).collect::<Vec<_>>()
        });
    }

    #[test]
    fn replace_all_bytes_keeps_endings_and_leaves_conflict_blocks() {
        let plain = FindQuery::new("x", true, false).unwrap();
        // Endings, a byte order mark and a line break in the replacement.
        let (out, count) = replace_all_bytes(
            "\u{feff}x one\r\ntwo x x\nx".as_bytes(),
            &plain,
            "a\nb",
            false,
        )
        .unwrap();
        assert_eq!(count, 4);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\u{feff}a\r\nb one\r\ntwo a\nb a\nb\na\nb"
        );
        // Conflict blocks (diff3's base included) are left, the lines
        // between them replaced; a marker needs seven characters.
        let text = "x\n<<<<<<< ours\nx\n||||||| base\nx\n=======\nx\n>>>>>>> theirs\nx\n<<<<<< x\n";
        let (out, count) = replace_all_bytes(text.as_bytes(), &plain, "y", true).unwrap();
        assert_eq!(count, 3);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "y\n<<<<<<< ours\nx\n||||||| base\nx\n=======\nx\n>>>>>>> theirs\ny\n<<<<<< y\n"
        );
        // A regex's groups; bytes that are not UTF-8.
        let (out, _) = replace_all_bytes(b"ab-cd\n", &regex("(\\w)(\\w)"), "$2$1", false).unwrap();
        assert_eq!(out, b"ba-dc\n");
        assert!(replace_all_bytes(&[0xff, b'x'], &plain, "y", false).is_none());
    }
}
