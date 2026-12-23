//! Looks a name's definitions up when asked: `git grep` names the files that
//! have the word at a version, the rules read those, nearest first.

use std::path::{Path, PathBuf};

use super::{local_at, outline, rules, tokens, Definition};
use crate::backend::GitBackend;
use crate::diff::display_text;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::highlight::{detect, line_text, Language, LineState, Syntax};

/// Definitions a lookup gives, at most.
pub const MAX_DEFINITIONS: usize = 100;
/// Files a lookup reads, at most (nearest first).
const MAX_FILES: usize = 3000;
/// Files read together.
const READ_BATCH: usize = 64;
/// A larger file is generated or data.
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Lines of a definition kept to show.
const MAX_LINES: usize = 2000;
/// Threads that read a batch's definitions.
const MAX_THREADS: usize = 4;

/// Which files a lookup reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TreeVersion {
    /// The files on disk, untracked ones too.
    Working,
    Index,
    /// A commit's.
    Rev(String),
}

/// Where the name was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// Relative to the repository.
    pub path: PathBuf,
    /// From 1.
    pub line: u32,
    /// The name's first column in the shown text.
    pub column: usize,
    /// The file as shown when it is not what the version has (unsaved
    /// edits).
    pub text: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupRequest {
    pub name: String,
    pub version: TreeVersion,
    pub origin: Option<Origin>,
}

/// A definition and its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// `/`-separated, relative to the repository.
    pub path: String,
    pub definition: Definition,
    pub syntax: Syntax,
    /// The lines from `definition.first_line`, raw.
    pub lines: Vec<Vec<u8>>,
    /// Lines left out past [`MAX_LINES`].
    pub more: u32,
    /// The state each line is lexed from.
    pub states: Vec<LineState>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lookup {
    /// Best first.
    pub found: Vec<Found>,
    /// There are others past the caps.
    pub more: bool,
}

/// Answers where a name is defined.
pub trait CodeIntel {
    fn definitions(
        &self,
        request: &LookupRequest,
        cancel: &CancelToken,
    ) -> Result<Lookup, GitError>;
}

/// [`CodeIntel`] by the rules of this module, for the repository whose files
/// are under `toplevel`.
pub struct Heuristics<'a> {
    pub backend: &'a dyn GitBackend,
    pub toplevel: &'a Path,
}

/// `word` can be a name: letters, digits, `_`, and a dash inside.
pub fn is_name(word: &str) -> bool {
    word.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        && word
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
}

/// How near a file is to where the name was picked; the order they are read
/// and listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Near {
    File,
    Folder,
    Elsewhere,
}

struct Candidate {
    path: String,
    /// Another language than the origin's family.
    foreign: bool,
    near: Near,
}

impl CodeIntel for Heuristics<'_> {
    fn definitions(
        &self,
        request: &LookupRequest,
        cancel: &CancelToken,
    ) -> Result<Lookup, GitError> {
        if !is_name(&request.name) {
            return Ok(Lookup::default());
        }
        let files =
            self.backend
                .files_with_word(self.toplevel, &request.version, &request.name, cancel)?;
        let mut candidates = candidates(files, request.origin.as_ref());
        let mut more = candidates.len() > MAX_FILES;
        candidates.truncate(MAX_FILES);
        let mut found = Vec::new();
        for batch in candidates.chunks(READ_BATCH) {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            if found.len() > MAX_DEFINITIONS {
                more = true;
                break;
            }
            let texts = self.read(batch, request, cancel)?;
            found.extend(read_batch(batch, &texts, request));
        }
        found.sort_by(|(a, x), (b, y)| {
            let key = |rank: &Rank, f: &Found| (*rank, f.path.clone(), f.definition.line);
            key(a, x).cmp(&key(b, y))
        });
        more |= found.len() > MAX_DEFINITIONS;
        found.truncate(MAX_DEFINITIONS);
        Ok(Lookup {
            found: found.into_iter().map(|(_, f)| f).collect(),
            more,
        })
    }
}

/// The order definitions are listed in: a local first, then this language's
/// before the others', a body before a declaration, the nearest file first.
type Rank = (bool, bool, bool, Near);

impl Heuristics<'_> {
    fn read(
        &self,
        batch: &[Candidate],
        request: &LookupRequest,
        cancel: &CancelToken,
    ) -> Result<Vec<Option<Vec<u8>>>, GitError> {
        let mut texts = match &request.version {
            TreeVersion::Working => {
                let paths: Vec<PathBuf> = batch
                    .iter()
                    .map(|c| self.toplevel.join(Path::new(&c.path)))
                    .collect();
                crate::files::read_many_files(&paths, MAX_BYTES as u64)
                    .map_err(|err| GitError::new("read", GitErrorKind::Io, err.to_string()))?
                    .into_iter()
                    .map(|read| read.ok().filter(|(_, longer)| !longer).map(|(b, _)| b))
                    .collect()
            }
            TreeVersion::Index | TreeVersion::Rev(_) => {
                let rev = match &request.version {
                    TreeVersion::Rev(rev) => rev.as_str(),
                    _ => "",
                };
                let specs: Vec<String> =
                    batch.iter().map(|c| format!("{rev}:{}", c.path)).collect();
                self.backend
                    .blobs(self.toplevel, &specs, MAX_BYTES, cancel)?
            }
        };
        if let Some((origin, text)) = request
            .origin
            .as_ref()
            .and_then(|o| Some((o, o.text.as_ref()?)))
        {
            let own = slashed(&origin.path);
            if let Some(at) = batch.iter().position(|c| c.path == own) {
                texts[at] = Some(text.clone());
            }
        }
        Ok(texts)
    }
}

fn cancelled() -> GitError {
    GitError::new("definitions", GitErrorKind::Cancelled, "cancelled")
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The files whose language has rules, nearest to `origin` first. A file the
/// name says nothing about is kept: its first line may name a shell.
fn candidates(files: Vec<String>, origin: Option<&Origin>) -> Vec<Candidate> {
    let own = origin.map(|o| slashed(&o.path));
    let language = own.as_ref().and_then(|p| language_of(p, None));
    let mut paths = files;
    // Unsaved edits may be the only place that has the name.
    if let Some(own) = own
        .as_ref()
        .filter(|_| origin.is_some_and(|o| o.text.is_some()))
    {
        if !paths.contains(own) {
            paths.push(own.clone());
        }
    }
    let mut out: Vec<Candidate> = paths
        .into_iter()
        .filter(|path| !path.contains('\n'))
        .filter_map(|path| {
            let found = language_of(&path, None);
            if found.is_some_and(|l| !rules::supports(l)) {
                return None;
            }
            if found.is_none() && Path::new(&path).extension().is_some() {
                return None;
            }
            let near = if own.as_deref() == Some(path.as_str()) {
                Near::File
            } else if own.as_deref().is_some_and(|o| folder(o) == folder(&path)) {
                Near::Folder
            } else {
                Near::Elsewhere
            };
            let foreign = match (language, found) {
                (Some(a), Some(b)) => !rules::same_family(a, b),
                (Some(_), None) => true,
                _ => false,
            };
            Some(Candidate {
                path,
                foreign,
                near,
            })
        })
        .collect();
    out.sort_by(|a, b| (a.foreign, a.near, &a.path).cmp(&(b.foreign, b.near, &b.path)));
    out
}

fn language_of(path: &str, first_line: Option<&str>) -> Option<Language> {
    detect(Path::new(path), first_line)
}

/// The definitions of a batch's files, on a few threads.
fn read_batch(
    batch: &[Candidate],
    texts: &[Option<Vec<u8>>],
    request: &LookupRequest,
) -> Vec<(Rank, Found)> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(MAX_THREADS)
        .min(batch.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut out = Vec::new();
        loop {
            let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(candidate) = batch.get(at) else {
                return out;
            };
            if let Some(Some(text)) = texts.get(at) {
                out.extend(in_file(candidate, text, request));
            }
        }
    };
    std::thread::scope(|scope| {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
        let mut out = work();
        for other in others {
            out.extend(other.join().unwrap_or_default());
        }
        out
    })
}

/// The definitions of the name in one file.
fn in_file(candidate: &Candidate, text: &[u8], request: &LookupRequest) -> Vec<(Rank, Found)> {
    if text.contains(&0) {
        return Vec::new();
    }
    let first = text.split(|&b| b == b'\n').next().map(line_text);
    let Some(language) =
        language_of(&candidate.path, first.as_deref()).filter(|l| rules::supports(*l))
    else {
        return Vec::new();
    };
    let syntax = tokens::syntax_of(language, text);
    let all = outline(&syntax, text);
    let local = request
        .origin
        .as_ref()
        .filter(|o| candidate.near == Near::File && !after_dot(text, o))
        .and_then(|o| local_at(&all, &request.name, o.line));
    let picked: Vec<&Definition> = local
        .into_iter()
        .chain(
            all.iter()
                .filter(|d| !d.kind.is_local() && d.name == request.name),
        )
        .collect();
    if picked.is_empty() {
        return Vec::new();
    }
    let lines: Vec<&[u8]> = text.split(|&b| b == b'\n').collect();
    let last = picked.iter().map(|d| d.last_line).max().unwrap_or(0) as usize;
    let mut states = Vec::with_capacity(last.min(lines.len()));
    let mut state = LineState::default();
    for line in lines.iter().take(last) {
        states.push(state);
        state = syntax.next_state(line, state);
    }
    picked
        .into_iter()
        .map(|definition| {
            let from = (definition.first_line as usize - 1).min(lines.len());
            let to = (definition.last_line as usize).clamp(from, lines.len());
            let kept = to.min(from + MAX_LINES);
            let rank = (
                !definition.kind.is_local(),
                candidate.foreign,
                definition.declaration,
                candidate.near,
            );
            let found = Found {
                path: candidate.path.clone(),
                definition: definition.clone(),
                syntax,
                lines: lines[from..kept].iter().map(|l| l.to_vec()).collect(),
                more: u32::try_from(to - kept).unwrap_or(u32::MAX),
                states: states[from.min(states.len())..kept.min(states.len())].to_vec(),
            };
            (rank, found)
        })
        .collect()
}

/// The name follows a `.`, `->` or `::`: a member, never a local.
fn after_dot(text: &[u8], origin: &Origin) -> bool {
    let Some(line) = text
        .split(|&b| b == b'\n')
        .nth((origin.line as usize).saturating_sub(1))
    else {
        return false;
    };
    let before: String = display_text(line).chars().take(origin.column).collect();
    let before = before.trim_end();
    // `..x` is a range or a spread.
    (before.ends_with('.') && !before.ends_with(".."))
        || before.ends_with("->")
        || before.ends_with("::")
}
