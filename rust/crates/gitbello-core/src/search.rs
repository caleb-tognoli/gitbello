//! Search in repo: the lines of a repository's files that contain a text
//! (`git grep`), in the working copy or in a commit's tree.
//!
//! git prints one record per matching line, `<path>\0<line>\0<column>\0<text>\n`,
//! and, with context lines asked for, `<path>\0<line>\0<text>\n` for each
//! line around them (only a match has a column) and `--` between groups; a
//! commit's paths are prefixed with `<commit>:`. The matches in the text are
//! wrapped in the colour codes of `color.grep.match`, set to `reverse` with
//! every other colour off, so each match's place in the line is read from
//! the output itself, whatever the pattern ([`GrepParser`]).
//!
//! Before the lines, a name pass lists the files searched (`git ls-files`,
//! or a diff of a commit's tree from the empty tree) and ranks the best
//! [`MAX_NAME_MATCHES`] whose path matches the text as the command palette
//! ranks files ([`crate::palette::match_names`]). The files whose path
//! contains the text come first; those with only its letters in order are
//! listed when nothing else matches.
//!
//! With Regex on, the lines come from Rust instead, matched with Find in
//! file's matcher ([`crate::search_files`]), as the same records.
//!
//! A [`SearchLoader`] reads that stream on a job into a [`SearchResults`]
//! table, each file with its lines in order (the context lines apart from
//! the matches), while readers take short read locks. The files are listed
//! ([`SearchResults::order`]) by name match first, then those with a match
//! that is a whole word, then the others, each group in git's order. It
//! stops at [`MAX_MATCHES`]. A [`PreviewLoader`] reads
//! one file's text, coloured, for the preview beside the results.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use crate::backend::GitBackend;
use crate::blame::{BlameSource, LARGE_BLAME_BYTES};
use crate::diff::looks_binary;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::highlight::hints::HINT_LINES;
use crate::highlight::{detect, line_text, LineState, LineStates, Syntax};
use crate::jobs::{JobId, JobOutput, JobScheduler, JobSpec};
use crate::palette::{match_names, NameMatch, NameOptions};
use crate::repo::{git_path, ParseError};

/// Label of search jobs on the scheduler.
pub const SEARCH_JOB_LABEL: &str = "search in repo";
/// Label of the jobs that read the previewed file.
pub const SEARCH_PREVIEW_JOB_LABEL: &str = "load search preview";

/// A search stops reading once it found this many matches.
pub const MAX_MATCHES: usize = 10_000;
/// The most files a search lists for matching by name.
pub const MAX_NAME_MATCHES: usize = 20;
/// Files listed at most for path chips without text ([`SearchQuery::lists_files`]).
pub const MAX_LISTED_FILES: usize = 1_000;
/// A matching line longer than this many characters is kept as a window of
/// this many around its first match.
pub const LINE_CHARS: usize = 500;
/// How much of a long line the window keeps before its first match.
const LEAD_CHARS: usize = 100;
/// The most context lines a search shows above and below each match.
pub const MAX_CONTEXT: u32 = 10;

/// `git -c …` settings for a search: every colour off but the matches',
/// which are drawn reversed (`ESC[7m` … `ESC[m`), and no fallback to
/// searching outside the repository.
pub const GREP_CONFIG: &[&str] = &[
    "color.grep.match=reverse",
    "color.grep.matchSelected=reverse",
    "color.grep.matchContext=reverse",
    "color.grep.filename=normal",
    "color.grep.lineNumber=normal",
    "color.grep.column=normal",
    "color.grep.separator=normal",
    "color.grep.selected=normal",
    "color.grep.context=normal",
    "color.grep.function=normal",
    "grep.fallbackToNoIndex=false",
];

/// `git grep` arguments before the options of a [`SearchQuery`].
pub const GREP_ARGS: &[&str] = &["grep", "--color=always", "-n", "--column", "-I", "--null"];

const MATCH_START: &[u8] = b"\x1b[7m";
const MATCH_END: &[u8] = b"\x1b[m";

/// What to look for, and where.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct SearchQuery {
    /// The text, as typed.
    pub text: String,
    pub match_case: bool,
    /// `text` is a regular expression (the `regex` crate's syntax, matched
    /// in Rust as Find in file matches: [`crate::search_files`]); otherwise
    /// a fixed string (`git grep -F`).
    pub regex: bool,
    /// Only matches that are whole words.
    pub whole_word: bool,
    /// Also the files `.gitignore` and the other exclude files hide (the
    /// working copy only; its untracked files are always searched).
    pub ignored: bool,
    /// Lines shown above and below each match (at most [`MAX_CONTEXT`]).
    pub context: u32,
    /// Which files: the path chips, each a pathspec in or left out.
    pub paths: Vec<PathFilter>,
    /// The commit whose tree is searched; `None` for the working copy.
    pub rev: Option<String>,
    /// Also the files whose path matches the text (not with `regex`).
    pub names: bool,
    /// The bare names of `paths` matched in any folder: the search fills it
    /// in ([`place_bare_names`]), a query asked for leaves it empty.
    pub anywhere: Vec<String>,
}

/// One of Search's path chips: a pathspec (globs allowed, from the top of
/// the worktree), the files it names searched or left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct PathFilter {
    pub path: String,
    pub exclude: bool,
}

impl PathFilter {
    /// Reads a chip's token, `path:src/` or `-path:tests/` (any case, `\`
    /// as `/`); `None` for another token or an empty path.
    pub fn from_token(token: &str) -> Option<Self> {
        match crate::graph::HistoryFilter::parse(token)? {
            crate::graph::HistoryFilter::Path(path) => Some(Self {
                path,
                exclude: false,
            }),
            crate::graph::HistoryFilter::NotPath(path) => Some(Self {
                path,
                exclude: true,
            }),
            _ => None,
        }
    }

    /// The token [`PathFilter::from_token`] reads back.
    pub fn token(&self) -> String {
        format!("{}path:{}", if self.exclude { "-" } else { "" }, self.path)
    }

    /// Reads the CLI's `--paths` text: comma- or space-separated pathspecs,
    /// `!` before one leaves it out (`*.rs, !tests/`).
    pub fn parse_list(text: &str) -> Vec<Self> {
        text.split(|c: char| c == ',' || c.is_whitespace())
            .map(str::trim)
            .filter(|word| !word.is_empty() && *word != "!")
            .map(|word| match word.strip_prefix('!') {
                Some(rest) => Self {
                    path: rest.to_owned(),
                    exclude: true,
                },
                None => Self {
                    path: word.to_owned(),
                    exclude: false,
                },
            })
            .collect()
    }

    /// The pathspec git reads.
    pub fn pathspec(&self) -> String {
        if self.exclude {
            format!(":(exclude){}", self.path)
        } else {
            self.path.clone()
        }
    }

    /// Whether the path is a name alone: no folder, glob or pathspec magic.
    /// It means the file or folder of that name at the top of the worktree,
    /// or that name in any folder when there is none ([`place_bare_names`]).
    pub fn is_bare_name(&self) -> bool {
        !self.path.is_empty()
            && !self.path.starts_with(':')
            && !self.path.contains(['/', '\\', '*', '?', '['])
    }

    /// The pathspecs of a bare name in any folder: the files called so, and
    /// what is in the folders called so (`*` crosses folders).
    fn anywhere(&self) -> [String; 2] {
        let magic = if self.exclude { ":(exclude)" } else { "" };
        [
            format!("{magic}*/{}", self.path),
            format!("{magic}*/{}/*", self.path),
        ]
    }
}

/// Reads which of `query`'s bare names ([`PathFilter::is_bare_name`]) are at
/// the top of the worktree (or of the commit's tree), in one listing, and
/// returns the query with the others matching in any folder.
fn place_bare_names(
    backend: &dyn GitBackend,
    toplevel: &Path,
    query: &SearchQuery,
    cancel: &CancelToken,
) -> Result<SearchQuery, GitError> {
    let mut placed = query.clone();
    let bare: Vec<PathFilter> = query
        .paths
        .iter()
        .filter(|p| p.is_bare_name())
        .map(|p| PathFilter {
            path: format!(":(literal){}", p.path),
            exclude: false,
        })
        .collect();
    if bare.is_empty() {
        return Ok(placed);
    }
    let asked = SearchQuery {
        paths: bare,
        ..query.clone()
    };
    let listed = backend.list_search_paths(toplevel, &asked, cancel)?;
    let top: HashSet<&str> = listed
        .iter()
        .filter_map(|path| path.split('/').next())
        .collect();
    placed.anywhere = query
        .paths
        .iter()
        .filter(|p| p.is_bare_name() && !top.contains(p.path.as_str()))
        .map(|p| p.path.clone())
        .collect();
    Ok(placed)
}

impl SearchQuery {
    /// A query without text or files to list searches nothing.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && !self.lists_files()
    }

    /// Without text, a path chip that picks files lists them (chips that
    /// only leave files out list nothing).
    pub fn lists_files(&self) -> bool {
        self.text.is_empty() && self.paths.iter().any(|p| !p.exclude)
    }

    /// Whether files are matched by name too.
    pub fn matches_names(&self) -> bool {
        self.names && !self.regex && !self.text.trim().is_empty()
    }

    /// How names are compared: Match case and Whole word.
    pub fn name_options(&self) -> NameOptions {
        NameOptions {
            match_case: self.match_case,
            whole_word: self.whole_word,
        }
    }

    /// The path filter as pathspecs: each path as git reads it, one left
    /// out as `:(exclude)path`, a name of `anywhere` in any folder.
    pub fn pathspecs(&self) -> Vec<String> {
        self.paths
            .iter()
            .flat_map(|p| {
                if self.anywhere.contains(&p.path) {
                    p.anywhere().to_vec()
                } else {
                    vec![p.pathspec()]
                }
            })
            .collect()
    }

    /// [`Self::pathspecs`] for `git ls-files`. It matches what is after the
    /// folder the searched pathspecs share, so with `src/` a left-out
    /// `*/gen/*` would keep `src/gen/`: a pathspec that names nothing keeps
    /// them from sharing one.
    pub fn listing_pathspecs(&self) -> Vec<String> {
        let mut specs = self.pathspecs();
        let left_out = |spec: &String| spec.starts_with(":(exclude)");
        if specs.iter().any(|s| left_out(s) && s.contains('*')) && !specs.iter().all(left_out) {
            specs.push("*/.git/none".to_owned());
        }
        specs
    }

    /// The options after [`GREP_ARGS`]: case, pattern kind, words, the
    /// working copy's untracked and ignored files, context lines and the
    /// pattern (never read as a flag: `-e`).
    pub fn options(&self) -> Vec<String> {
        let mut args: Vec<String> = Vec::new();
        if !self.match_case {
            args.push("-i".to_owned());
        }
        args.push(if self.regex { "-E" } else { "-F" }.to_owned());
        if self.whole_word {
            args.push("-w".to_owned());
        }
        if self.rev.is_none() {
            args.push("--untracked".to_owned());
            if self.ignored {
                args.push("--no-exclude-standard".to_owned());
            }
        }
        let context = self.context.min(MAX_CONTEXT);
        if context > 0 {
            args.push(format!("-C{context}"));
        }
        args.push("-e".to_owned());
        args.push(self.text.clone());
        args
    }
}

/// Whether `git grep -P` finds every file the Rust matcher would match
/// `query`'s pattern in, so it can narrow a commit's files: an ASCII
/// pattern with case on, without the classes, dot or negated sets PCRE may
/// read as ASCII or bytes where Rust reads Unicode (`\w`, `\b`, `.`, `[^…]`)
/// and without inline flags. Whole word is left to Rust (`-P` finds more).
pub fn pcre_prefilter_safe(query: &SearchQuery) -> bool {
    let text = &query.text;
    if !query.regex || !query.match_case || text.is_empty() || !text.is_ascii() {
        return false;
    }
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            // An escape: only of punctuation (a letter may be a class).
            b'\\' => match bytes.get(at + 1) {
                Some(next) if next.is_ascii_alphanumeric() => return false,
                Some(_) => at += 1,
                None => return false,
            },
            b'.' => return false,
            b'[' if bytes.get(at + 1) == Some(&b'^') => return false,
            b'(' if bytes.get(at + 1) == Some(&b'?') && bytes.get(at + 2) != Some(&b':') => {
                return false
            }
            _ => {}
        }
        at += 1;
    }
    true
}

/// One line as git printed it: a matching line, or a context line around
/// matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrepRecord {
    pub path: PathBuf,
    /// 1-based.
    pub number: u32,
    /// The whole line, without its line ending.
    pub text: String,
    /// The matches, as `[start, end)` character offsets in `text`; none
    /// for a context line.
    pub ranges: Vec<(u32, u32)>,
    /// A line around the matches, not a match.
    pub context: bool,
}

impl GrepRecord {
    /// Reads a match, `<path>\0<line>\0<column>\0<text>`, or a context
    /// line, `<path>\0<line>\0<text>` (`-I` leaves out files with NULs, so
    /// a text never holds one); `prefix` (`<commit>:`) is cut from the path
    /// of a commit's search.
    pub fn parse(record: &[u8], prefix: &[u8]) -> Result<Self, ParseError> {
        let bad = || ParseError::new("grep", String::from_utf8_lossy(record));
        let number_of =
            |field: &[u8]| -> Option<u32> { std::str::from_utf8(field).ok()?.parse().ok() };
        let fields: Vec<&[u8]> = record.splitn(4, |&b| b == 0).collect();
        let (path, number, text, context) = match fields.as_slice() {
            [path, number, column, text] => {
                number_of(column).ok_or_else(bad)?;
                (*path, *number, *text, false)
            }
            [path, number, text] => (*path, *number, *text, true),
            _ => return Err(bad()),
        };
        let path = path.strip_prefix(prefix).unwrap_or(path);
        if path.is_empty() {
            return Err(bad());
        }
        let number = number_of(number).ok_or_else(bad)?;
        let (text, ranges) = read_marked(text);
        Ok(Self {
            path: git_path(path),
            number,
            text,
            ranges: if context { Vec::new() } else { ranges },
            context,
        })
    }
}

/// The text of a line whose matches git wrapped in [`MATCH_START`] and
/// [`MATCH_END`], and where those matches are (in characters).
fn read_marked(bytes: &[u8]) -> (String, Vec<(u32, u32)>) {
    let bytes = crate::diff::strip_bom(bytes.strip_suffix(b"\r").unwrap_or(bytes));
    let mut text = String::new();
    let mut chars: u32 = 0;
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    let mut start: Option<u32> = None;
    let mut rest = bytes;
    let push = |segment: &[u8], text: &mut String, chars: &mut u32| {
        let decoded = String::from_utf8_lossy(segment);
        *chars = chars.saturating_add(u32::try_from(decoded.chars().count()).unwrap_or(u32::MAX));
        text.push_str(&decoded);
    };
    loop {
        let marker = if start.is_none() {
            MATCH_START
        } else {
            MATCH_END
        };
        match find(rest, marker) {
            Some(at) => {
                push(&rest[..at], &mut text, &mut chars);
                rest = &rest[at + marker.len()..];
                match start.take() {
                    None => start = Some(chars),
                    Some(from) if chars > from => ranges.push((from, chars)),
                    Some(_) => {}
                }
            }
            None => {
                push(rest, &mut text, &mut chars);
                if let Some(from) = start.filter(|&from| chars > from) {
                    ranges.push((from, chars));
                }
                break;
            }
        }
    }
    // The line ending may sit inside the last match's colour.
    if text.ends_with('\r') {
        text.pop();
        let end = chars.saturating_sub(1);
        if let Some(last) = ranges.last_mut() {
            last.1 = last.1.min(end);
        }
        ranges.retain(|(from, to)| to > from);
    }
    (text, ranges)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Splits `git grep` output into records (lines), across chunks.
#[derive(Debug, Default)]
pub struct GrepParser {
    pending: Vec<u8>,
    prefix: Vec<u8>,
}

impl GrepParser {
    /// A parser of the output of a search of `rev`'s tree (paths start with
    /// `<rev>:`) or of the working copy (`None`).
    pub fn new(rev: Option<&str>) -> Self {
        Self {
            pending: Vec::new(),
            prefix: rev
                .map(|r| format!("{r}:").into_bytes())
                .unwrap_or_default(),
        }
    }

    pub fn feed(
        &mut self,
        chunk: &[u8],
        sink: &mut dyn FnMut(GrepRecord),
    ) -> Result<(), ParseError> {
        let mut rest = chunk;
        while let Some(at) = rest.iter().position(|&b| b == b'\n') {
            if self.pending.is_empty() {
                self.record(&rest[..at], sink)?;
            } else {
                self.pending.extend_from_slice(&rest[..at]);
                let line = std::mem::take(&mut self.pending);
                self.record(&line, sink)?;
            }
            rest = &rest[at + 1..];
        }
        self.pending.extend_from_slice(rest);
        Ok(())
    }

    pub fn finish(mut self, sink: &mut dyn FnMut(GrepRecord)) -> Result<(), ParseError> {
        let line = std::mem::take(&mut self.pending);
        if line.is_empty() {
            return Ok(());
        }
        self.record(&line, sink)
    }

    fn record(&self, line: &[u8], sink: &mut dyn FnMut(GrepRecord)) -> Result<(), ParseError> {
        // `--` parts groups of context lines.
        if line.is_empty() || line == b"--" {
            return Ok(());
        }
        sink(GrepRecord::parse(line, &self.prefix)?);
        Ok(())
    }
}

/// A file with matches: by name, in its lines, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchFile {
    pub path: PathBuf,
    /// Where its path matches the text by name, as `[start, end)`
    /// character offsets in the `/`-separated path; empty when only its
    /// lines match.
    pub name_ranges: Vec<(u32, u32)>,
    /// Its name is a result of its own: it matches the text, or the path
    /// chips alone list it.
    pub named: bool,
    /// Its lines among [`SearchResults::line`].
    pub lines: Range<usize>,
    /// Matches in those lines, and one for its name when it matches.
    pub matches: usize,
    /// Its context lines among [`SearchResults::context_line`].
    pub context: Range<usize>,
    /// Listed before the files with only partial matches: its name matches,
    /// or a match in its lines is a whole word.
    pub leads: bool,
}

/// A line of a file's results: a match or a context line, by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultLine {
    /// [`SearchResults::line`] `index`.
    Match(usize),
    /// [`SearchResults::context_line`] `index`.
    Context(usize),
}

/// A line shown around matches, kept short.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextLine {
    /// Index of its file.
    pub file: usize,
    /// 1-based.
    pub number: u32,
    /// The line, or its first [`LINE_CHARS`] characters.
    pub text: String,
    /// The line goes on after `text`.
    pub cut_end: bool,
}

impl ContextLine {
    fn new(file: usize, record: GrepRecord) -> Self {
        let cut_end = record.text.chars().count() > LINE_CHARS;
        let text = if cut_end {
            record.text.chars().take(LINE_CHARS).collect()
        } else {
            record.text
        };
        Self {
            file,
            number: record.number,
            text,
            cut_end,
        }
    }
}

/// A matching line, kept short.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchLine {
    /// Index of its file.
    pub file: usize,
    /// 1-based.
    pub number: u32,
    /// The line, or a window of [`LINE_CHARS`] characters of it.
    pub text: String,
    /// Characters of the line before `text` (0 unless the line was cut).
    pub clip: u32,
    /// The line goes on after `text`.
    pub cut_end: bool,
    /// The matches, as `[start, end)` character offsets in the whole line.
    pub ranges: Vec<(u32, u32)>,
    /// [`crate::search_files::line_hash`] of the whole line, as read: a
    /// replace only touches a line that still reads the same.
    pub hash: u64,
}

impl SearchLine {
    fn new(file: usize, record: GrepRecord) -> Self {
        let hash = crate::search_files::line_hash(&record.text);
        let length = record.text.chars().count();
        if length <= LINE_CHARS {
            return Self {
                file,
                number: record.number,
                text: record.text,
                clip: 0,
                cut_end: false,
                ranges: record.ranges,
                hash,
            };
        }
        let first = record.ranges.first().map_or(0, |r| r.0 as usize);
        let start = first.saturating_sub(LEAD_CHARS).min(length - LINE_CHARS);
        let text: String = record.text.chars().skip(start).take(LINE_CHARS).collect();
        Self {
            file,
            number: record.number,
            text,
            clip: u32::try_from(start).unwrap_or(u32::MAX),
            cut_end: start + LINE_CHARS < length,
            ranges: record.ranges,
            hash,
        }
    }

    /// The matches that show in `text`, as offsets in it.
    pub fn shown_ranges(&self) -> Vec<(u32, u32)> {
        let shown = u32::try_from(self.text.chars().count()).unwrap_or(u32::MAX);
        self.ranges
            .iter()
            .filter_map(|&(from, to)| {
                let from = from.saturating_sub(self.clip).min(shown);
                let to = to.saturating_sub(self.clip).min(shown);
                (to > from).then_some((from, to))
            })
            .collect()
    }
}

/// What Copy results and Copy file paths take out of a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultsText {
    /// `path:line: text` for each matching line, `path-line- text` for each
    /// context line.
    Lines,
    /// Each file with matches, once.
    Paths,
}

/// A place F3 stops at: a file's name or a matching line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchStop {
    /// The header of file `index`, whose name matches.
    Name(usize),
    /// Matching line `index`.
    Line(usize),
}

/// What a search found so far.
#[derive(Debug, Default)]
pub struct SearchResults {
    /// In the order they were found.
    files: Vec<SearchFile>,
    /// Indices of `files` as they are listed: those that lead, then the
    /// others.
    order: Vec<usize>,
    /// How many of `order` lead ([`SearchFile::leads`]).
    leading: usize,
    lines: Vec<SearchLine>,
    context: Vec<ContextLine>,
    matches: usize,
    capped: bool,
    /// Files matching by name, by path: their lines join them as they come.
    named: HashMap<PathBuf, usize>,
    /// The file the last line went to.
    current: Option<usize>,
    /// Files listed for the name pass, for the CLI.
    names_listed: usize,
}

impl SearchResults {
    /// Lists the files matching by name, best first, before the files with
    /// only lines; each counts as a match.
    pub fn set_names(&mut self, names: Vec<NameMatch>, listed: usize) {
        self.names_listed = listed;
        for name in names {
            let path = PathBuf::from(&name.path);
            self.named.insert(path.clone(), self.files.len());
            self.files.push(SearchFile {
                path,
                name_ranges: name.ranges,
                named: true,
                lines: 0..0,
                matches: 1,
                context: 0..0,
                leads: true,
            });
            self.order.insert(self.leading, self.files.len() - 1);
            self.leading += 1;
            self.matches += 1;
        }
    }

    /// Lists `paths`, in order, as a query without text finds them, capped
    /// when `total` files are there in all.
    fn set_files(&mut self, paths: Vec<String>, total: usize) {
        self.capped = total > paths.len();
        let names = paths
            .into_iter()
            .map(|path| NameMatch {
                path,
                ranges: Vec::new(),
                score: 0,
                contains: true,
            })
            .collect();
        self.set_names(names, total);
    }

    /// Files listed for matching by name.
    pub fn names_listed(&self) -> usize {
        self.names_listed
    }

    /// Adds a line; a file's lines come together, so a new path is a new
    /// file (or one already listed by name). A file moves before those with
    /// only partial matches at its first whole word. Past the cap nothing is added
    /// (the context after the last match).
    pub fn push(&mut self, record: GrepRecord) {
        if self.capped {
            return;
        }
        let same = self
            .current
            .is_some_and(|at| self.files[at].path == record.path);
        if !same {
            let (at, context) = (self.lines.len(), self.context.len());
            let file = match self.named.get(&record.path) {
                Some(&file) => file,
                None => {
                    self.files.push(SearchFile {
                        path: record.path.clone(),
                        name_ranges: Vec::new(),
                        named: false,
                        lines: 0..0,
                        matches: 0,
                        context: 0..0,
                        leads: false,
                    });
                    self.order.push(self.files.len() - 1);
                    self.files.len() - 1
                }
            };
            let entry = &mut self.files[file];
            entry.lines = at..at;
            entry.context = context..context;
            self.current = Some(file);
        }
        let Some(file) = self.current else {
            return;
        };
        if record.context {
            self.context.push(ContextLine::new(file, record));
            self.files[file].context.end = self.context.len();
            return;
        }
        if !self.files[file].leads && has_whole_word(&record) {
            self.lead(file);
        }
        let count = record.ranges.len().max(1);
        self.lines.push(SearchLine::new(file, record));
        let entry = &mut self.files[file];
        entry.lines.end = self.lines.len();
        entry.matches += count;
        self.matches += count;
        if self.matches >= MAX_MATCHES {
            self.capped = true;
        }
    }

    /// Lists file `file` after the files that lead, before the others.
    fn lead(&mut self, file: usize) {
        if let Some(at) = self.order.iter().rposition(|&index| index == file) {
            self.order.remove(at);
            self.order.insert(self.leading, file);
            self.leading += 1;
            self.files[file].leads = true;
        }
    }

    /// Replaces the lines and context lines of the file at `path` with
    /// `records` (its lines as the text typed in it has them, in line
    /// order): the file keeps its place and its name's match, listed even
    /// with none of its lines left; a file not listed yet goes last. The
    /// cap is not applied to them.
    pub fn replace_file(&mut self, path: &Path, records: Vec<GrepRecord>) {
        let file = match self.file_index(path) {
            Some(file) => file,
            None => {
                self.files.push(SearchFile {
                    path: path.to_path_buf(),
                    name_ranges: Vec::new(),
                    named: false,
                    lines: self.lines.len()..self.lines.len(),
                    matches: 0,
                    context: self.context.len()..self.context.len(),
                    leads: false,
                });
                self.order.push(self.files.len() - 1);
                self.files.len() - 1
            }
        };
        let mut lines = Vec::new();
        let mut context = Vec::new();
        let mut matches = 0;
        for record in records {
            if record.context {
                context.push(ContextLine::new(file, record));
            } else {
                matches += record.ranges.len().max(1);
                lines.push(SearchLine::new(file, record));
            }
        }
        let entry = &self.files[file];
        let named = usize::from(entry.named);
        let old_matches = entry.matches.saturating_sub(named);
        let old_lines = entry.lines.clone();
        let old_context = entry.context.clone();
        let new_lines = splice_ranges(&mut self.lines, old_lines.clone(), lines);
        let new_context = splice_ranges(&mut self.context, old_context.clone(), context);
        for (index, entry) in self.files.iter_mut().enumerate() {
            if index == file {
                entry.lines = new_lines.clone();
                entry.context = new_context.clone();
                entry.matches = matches + named;
            } else {
                entry.lines = shifted(&entry.lines, &old_lines, &new_lines);
                entry.context = shifted(&entry.context, &old_context, &new_context);
            }
        }
        self.matches = self.matches - old_matches + matches;
        self.current = None;
    }

    /// The first of [`Self::stops`].
    pub fn first_stop(&self) -> Option<SearchStop> {
        let file = self.order.iter().copied().find(|&index| {
            let file = &self.files[index];
            file.named || !file.lines.is_empty()
        })?;
        let entry = &self.files[file];
        Some(if entry.named {
            SearchStop::Name(file)
        } else {
            SearchStop::Line(entry.lines.start)
        })
    }

    /// Where F3 stops, in list order: each file's name when it matches,
    /// then its matching lines.
    pub fn stops(&self) -> Vec<SearchStop> {
        let mut out = Vec::with_capacity(self.files.len() + self.lines.len());
        for (index, file) in self.listed() {
            if file.named {
                out.push(SearchStop::Name(index));
            }
            out.extend(file.lines.clone().map(SearchStop::Line));
        }
        out
    }

    /// The files in the order they were found, which their indices follow;
    /// [`Self::order`] is how they are listed.
    pub fn files(&self) -> &[SearchFile] {
        &self.files
    }

    /// The files' indices as they are listed: those matching by name, those
    /// with a match that is a whole word, then the others.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// The files as they are listed, with their indices.
    pub fn listed(&self) -> impl Iterator<Item = (usize, &SearchFile)> {
        self.order.iter().map(|&index| (index, &self.files[index]))
    }

    pub fn context_line(&self, index: usize) -> Option<&ContextLine> {
        self.context.get(index)
    }

    /// Context lines kept around the matches.
    pub fn context_line_count(&self) -> usize {
        self.context.len()
    }

    /// File `file`'s matches and context lines, in line order.
    pub fn file_lines(&self, file: usize) -> Vec<ResultLine> {
        let Some(entry) = self.files.get(file) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(entry.lines.len() + entry.context.len());
        let mut context = entry.context.clone().peekable();
        for at in entry.lines.clone() {
            let number = self.lines[at].number;
            while let Some(c) = context.next_if(|&c| self.context[c].number < number) {
                out.push(ResultLine::Context(c));
            }
            out.push(ResultLine::Match(at));
        }
        out.extend(context.map(ResultLine::Context));
        out
    }

    /// The line number of `line`.
    pub fn number_of(&self, line: ResultLine) -> Option<u32> {
        match line {
            ResultLine::Match(at) => self.lines.get(at).map(|l| l.number),
            ResultLine::Context(at) => self.context.get(at).map(|l| l.number),
        }
    }

    /// The match context line `index` goes with: the nearest one in its
    /// file.
    pub fn match_of_context(&self, index: usize) -> Option<usize> {
        let line = self.context.get(index)?;
        self.nearest_line(line.file, line.number)
    }

    pub fn file(&self, index: usize) -> Option<&SearchFile> {
        self.files.get(index)
    }

    pub fn lines(&self) -> &[SearchLine] {
        &self.lines
    }

    pub fn line(&self, index: usize) -> Option<&SearchLine> {
        self.lines.get(index)
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Matches found (a line counts each of its matches).
    pub fn match_count(&self) -> usize {
        self.matches
    }

    /// The search stopped at [`MAX_MATCHES`], or the files listed at
    /// [`MAX_LISTED_FILES`].
    pub fn is_capped(&self) -> bool {
        self.capped
    }

    /// The file at `path`.
    pub fn file_index(&self, path: &Path) -> Option<usize> {
        self.files.iter().position(|f| f.path == path)
    }

    /// The line of file `file` nearest to line `number`.
    pub fn nearest_line(&self, file: usize, number: u32) -> Option<usize> {
        let range = self.files.get(file)?.lines.clone();
        range.min_by_key(|&at| self.lines[at].number.abs_diff(number))
    }

    /// The matches of `path` in its line `number`, as offsets in the whole
    /// line; empty when that line did not match.
    pub fn ranges_of(&self, file: usize, number: u32) -> &[(u32, u32)] {
        let Some(entry) = self.files.get(file) else {
            return &[];
        };
        let lines = &self.lines[entry.lines.clone()];
        match lines.binary_search_by_key(&number, |l| l.number) {
            Ok(at) => &lines[at].ranges,
            Err(_) => &[],
        }
    }

    /// The results as text, one entry per line, paths relative to the
    /// root with `/` (as `git grep` prints them): `path:line: text` for
    /// [`ResultsText::Lines`] (a long line's window, `…` where it was cut),
    /// or each file's path once for [`ResultsText::Paths`]. Returns the
    /// text and how many entries it has.
    pub fn to_text(&self, kind: ResultsText) -> (String, usize) {
        let slashed = |file: &SearchFile| file.path.to_string_lossy().replace('\\', "/");
        let mut out = String::new();
        let count = match kind {
            ResultsText::Paths => {
                for (_, file) in self.listed() {
                    out.push_str(&slashed(file));
                    out.push('\n');
                }
                self.files.len()
            }
            ResultsText::Lines => {
                let mut names = 0;
                for (index, file) in self.listed() {
                    let path = slashed(file);
                    if file.lines.is_empty() && file.named {
                        out.push_str(&path);
                        out.push('\n');
                        names += 1;
                    }
                    for entry in self.file_lines(index) {
                        match entry {
                            ResultLine::Match(at) => {
                                let line = &self.lines[at];
                                let lead = if line.clip > 0 { "…" } else { "" };
                                let tail = if line.cut_end { "…" } else { "" };
                                out.push_str(&format!(
                                    "{path}:{}: {lead}{}{tail}\n",
                                    line.number, line.text
                                ));
                            }
                            ResultLine::Context(at) => {
                                let line = &self.context[at];
                                let tail = if line.cut_end { "…" } else { "" };
                                out.push_str(&format!(
                                    "{path}-{}- {}{tail}\n",
                                    line.number, line.text
                                ));
                            }
                        }
                    }
                }
                names + self.lines.len() + self.context.len()
            }
        };
        (out, count)
    }
}

/// Whether a match of `record` is a whole word, as Whole word takes it: no
/// letter, digit or `_` goes on past a word character at its ends.
fn has_whole_word(record: &GrepRecord) -> bool {
    let chars: Vec<char> = record.text.chars().collect();
    let word = |at: Option<usize>| {
        at.and_then(|at| chars.get(at))
            .is_some_and(|&c| crate::diff::find::is_word(c))
    };
    record.ranges.iter().any(|&(from, to)| {
        let (from, to) = (from as usize, to as usize);
        from < to
            && !(word(Some(from)) && word(from.checked_sub(1)))
            && !(word(Some(to - 1)) && word(Some(to)))
    })
}

/// Puts `items` in place of `items[old]` (at the end when `old` is empty)
/// and returns where they are.
fn splice_ranges<T>(list: &mut Vec<T>, old: Range<usize>, items: Vec<T>) -> Range<usize> {
    let count = items.len();
    if old.is_empty() {
        let start = list.len();
        list.extend(items);
        return start..start + count;
    }
    let start = old.start;
    list.splice(old, items);
    start..start + count
}

/// `range` after `old` became `new` in its list: moved when it comes after.
fn shifted(range: &Range<usize>, old: &Range<usize>, new: &Range<usize>) -> Range<usize> {
    if range.is_empty() || old.is_empty() || range.start < old.end {
        return range.clone();
    }
    let start = range.start - old.len() + new.len();
    start..start + range.len()
}

/// Where a search stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchLoad {
    Loading,
    /// Read to the end, or to [`MAX_MATCHES`].
    Done,
    Cancelled,
    Failed(GitError),
}

/// Timings and counts of a search, for the CLI and `docs/perf.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchProgress {
    pub files: usize,
    pub lines: usize,
    pub matches: usize,
    pub capped: bool,
    pub state: SearchLoad,
    /// Time from the start until the first line arrived.
    pub first_line: Option<Duration>,
    /// Time from the start until the search ended.
    pub total: Option<Duration>,
    /// Files matching by name, and how many were listed for it.
    pub names: usize,
    pub names_listed: usize,
    /// Time the name pass took, when it ran.
    pub names_time: Option<Duration>,
}

#[derive(Debug)]
struct Status {
    state: SearchLoad,
    first_line: Option<Duration>,
    total: Option<Duration>,
    names_time: Option<Duration>,
}

#[derive(Debug)]
struct Shared {
    results: RwLock<SearchResults>,
    /// Bumped whenever the results or the state change.
    version: AtomicU64,
    status: Mutex<Status>,
    cancel: CancelToken,
    started: Instant,
}

impl Shared {
    fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn bump(&self) {
        self.version.fetch_add(1, Ordering::AcqRel);
    }
}

/// Handle to a running or finished search. Dropping it cancels the search.
#[derive(Debug)]
pub struct SearchLoader {
    shared: Arc<Shared>,
    query: SearchQuery,
}

impl SearchLoader {
    /// Searches as `query` says, as a read job on `scheduler`.
    pub fn submit(
        scheduler: &JobScheduler,
        key: &Path,
        toplevel: PathBuf,
        query: SearchQuery,
    ) -> (Self, JobId) {
        let loader = Self::unstarted(query.clone());
        let shared = Arc::clone(&loader.shared);
        let spec = JobSpec::read(key, SEARCH_JOB_LABEL, move |ctx| {
            run(ctx.backend(), &toplevel, &query, &shared);
            Ok(JobOutput::Done)
        })
        .with_cancel(loader.shared.cancel.clone());
        let id = scheduler.submit(spec);
        (loader, id)
    }

    /// Searches on the calling thread. For the CLI and tests, never the UI.
    pub fn load(backend: &dyn GitBackend, toplevel: &Path, query: &SearchQuery) -> Self {
        let loader = Self::unstarted(query.clone());
        run(backend, toplevel, query, &loader.shared);
        loader
    }

    fn unstarted(query: SearchQuery) -> Self {
        Self {
            shared: Arc::new(Shared {
                results: RwLock::new(SearchResults::default()),
                version: AtomicU64::new(0),
                status: Mutex::new(Status {
                    state: SearchLoad::Loading,
                    first_line: None,
                    total: None,
                    names_time: None,
                }),
                cancel: CancelToken::new(),
                started: Instant::now(),
            }),
            query,
        }
    }

    pub fn query(&self) -> &SearchQuery {
        &self.query
    }

    /// Read access to the results. Keep the guard short-lived: the search
    /// waits on it.
    pub fn results(&self) -> RwLockReadGuard<'_, SearchResults> {
        self.shared
            .results
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes whenever the results or the state do.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    /// Changes the results of a finished search (see
    /// [`SearchResults::replace_file`]); false while it runs.
    pub fn edit_results(&self, edit: impl FnOnce(&mut SearchResults)) -> bool {
        if self.is_loading() {
            return false;
        }
        edit(
            &mut self
                .shared
                .results
                .write()
                .unwrap_or_else(PoisonError::into_inner),
        );
        self.shared.bump();
        true
    }

    pub fn state(&self) -> SearchLoad {
        self.shared.status().state.clone()
    }

    pub fn is_loading(&self) -> bool {
        self.state() == SearchLoad::Loading
    }

    pub fn progress(&self) -> SearchProgress {
        let (files, lines, matches, capped, names, names_listed) = {
            let results = self.results();
            (
                results.files().len(),
                results.line_count(),
                results.match_count(),
                results.is_capped(),
                results.files().iter().filter(|f| f.named).count(),
                results.names_listed(),
            )
        };
        let status = self.shared.status();
        SearchProgress {
            files,
            lines,
            matches,
            capped,
            state: status.state.clone(),
            first_line: status.first_line,
            total: status.total,
            names,
            names_listed,
            names_time: status.names_time,
        }
    }

    pub fn cancel(&self) {
        self.shared.cancel.cancel();
    }
}

impl Drop for SearchLoader {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The best files matching `query` by name, and how many were listed:
/// those whose path matches among the files searched (a working copy's
/// listed files that are not there, deleted ones and submodules, left out).
fn name_pass(
    backend: &dyn GitBackend,
    toplevel: &Path,
    query: &SearchQuery,
    cancel: &CancelToken,
) -> Result<(Vec<NameMatch>, usize), GitError> {
    let paths = backend.list_search_paths(toplevel, query, cancel)?;
    let options = query.name_options();
    if query.rev.is_some() {
        let found = match_names(
            &query.text,
            paths.iter().map(String::as_str),
            options,
            MAX_NAME_MATCHES,
        );
        return Ok((found, paths.len()));
    }
    // A few spare for the paths that turn out not to be files.
    let mut found = match_names(
        &query.text,
        paths.iter().map(String::as_str),
        options,
        MAX_NAME_MATCHES * 2,
    );
    // One round trip on an SSH host.
    let full: Vec<PathBuf> = found.iter().map(|name| toplevel.join(&name.path)).collect();
    let mut kinds = crate::files::metadata_many(&full)
        .map_err(|err| GitError::new("search", GitErrorKind::Io, err.to_string()))?
        .into_iter();
    found.retain(|_| {
        kinds
            .next()
            .is_some_and(|meta| meta.is_ok_and(|m| m.is_regular_file()))
    });
    found.truncate(MAX_NAME_MATCHES);
    Ok((found, paths.len()))
}

/// The files the path chips of `query` list, in path order, at most
/// [`MAX_LISTED_FILES`], and how many there are (a working copy's listed
/// files that are not there, deleted ones and submodules, left out of what
/// is read).
fn file_pass(
    backend: &dyn GitBackend,
    toplevel: &Path,
    query: &SearchQuery,
    cancel: &CancelToken,
) -> Result<(Vec<String>, usize), GitError> {
    let mut paths = backend.list_search_paths(toplevel, query, cancel)?;
    paths.sort_unstable();
    paths.dedup();
    let mut total = paths.len();
    if query.rev.is_some() {
        paths.truncate(MAX_LISTED_FILES);
        return Ok((paths, total));
    }
    let mut found = Vec::new();
    for chunk in paths.chunks(MAX_LISTED_FILES) {
        let full: Vec<PathBuf> = chunk.iter().map(|path| toplevel.join(path)).collect();
        let kinds = crate::files::metadata_many(&full)
            .map_err(|err| GitError::new("search", GitErrorKind::Io, err.to_string()))?;
        for (path, meta) in chunk.iter().zip(kinds) {
            if !meta.is_ok_and(|m| m.is_regular_file()) {
                total -= 1;
            } else if found.len() < MAX_LISTED_FILES {
                found.push(path.clone());
            }
        }
        if found.len() >= MAX_LISTED_FILES || cancel.is_cancelled() {
            break;
        }
    }
    Ok((found, total))
}

/// Ends a search that stopped before its lines.
fn end(shared: &Shared, result: Result<(), GitError>) {
    let mut status = shared.status();
    status.state = match result {
        Ok(()) if shared.cancel.is_cancelled() => SearchLoad::Cancelled,
        Ok(()) => SearchLoad::Done,
        Err(err) if err.kind == GitErrorKind::Cancelled => SearchLoad::Cancelled,
        Err(err) => SearchLoad::Failed(err),
    };
    status.total = Some(shared.started.elapsed());
    drop(status);
    shared.bump();
}

fn run(backend: &dyn GitBackend, toplevel: &Path, query: &SearchQuery, shared: &Shared) {
    let query = &match place_bare_names(backend, toplevel, query, &shared.cancel) {
        Ok(placed) => placed,
        Err(err) => return end(shared, Err(err)),
    };
    if query.lists_files() {
        let listed = file_pass(backend, toplevel, query, &shared.cancel);
        shared.status().names_time = Some(shared.started.elapsed());
        let result = listed.map(|(files, total)| {
            shared
                .results
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .set_files(files, total);
        });
        return end(shared, result);
    }
    // Names with only the text's letters in order, for a search that finds
    // nothing else.
    let mut scattered = Vec::new();
    if query.matches_names() {
        let named = name_pass(backend, toplevel, query, &shared.cancel);
        let mut status = shared.status();
        status.names_time = Some(shared.started.elapsed());
        drop(status);
        match named {
            Ok((mut found, listed)) => {
                scattered = found.split_off(found.partition_point(|name| name.contains));
                shared
                    .results
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_names(found, listed);
                shared.bump();
            }
            Err(err) => return end(shared, Err(err)),
        }
    }
    let capped = || {
        shared
            .results
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_capped()
    };
    let mut sink = |record: GrepRecord| {
        let mut results = shared
            .results
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        results.push(record);
        let stop = results.is_capped();
        drop(results);
        let mut status = shared.status();
        if status.first_line.is_none() {
            status.first_line = Some(shared.started.elapsed());
        }
        drop(status);
        shared.bump();
        !stop
    };
    let result = if query.regex {
        crate::search_files::grep_regex(backend, toplevel, query, &shared.cancel, &mut sink)
    } else {
        backend.grep(toplevel, query, &shared.cancel, &mut sink)
    };
    let state = match result {
        Ok(()) if shared.cancel.is_cancelled() => SearchLoad::Cancelled,
        Ok(()) => SearchLoad::Done,
        Err(err) if err.kind == GitErrorKind::Cancelled && !shared.cancel.is_cancelled() => {
            if capped() {
                SearchLoad::Done
            } else {
                SearchLoad::Cancelled
            }
        }
        Err(err) if err.kind == GitErrorKind::Cancelled => SearchLoad::Cancelled,
        Err(err) => SearchLoad::Failed(err),
    };
    if state == SearchLoad::Done && !scattered.is_empty() {
        let mut results = shared
            .results
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if results.match_count() == 0 {
            let listed = results.names_listed();
            results.set_names(scattered, listed);
        }
    }
    let mut status = shared.status();
    status.state = state;
    status.total = Some(shared.started.elapsed());
    drop(status);
    shared.bump();
}

/// The previewed file: its lines, coloured.
#[derive(Debug, Default)]
pub struct PreviewText {
    text: Vec<u8>,
    /// Each line's bytes in `text`, without its newline.
    lines: Vec<Range<usize>>,
    syntax: Syntax,
    states: LineStates,
}

impl PreviewText {
    fn new(path: &Path, text: Vec<u8>, stop: impl Fn() -> bool) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for (at, &byte) in text.iter().enumerate() {
            if byte == b'\n' {
                lines.push(start..at);
                start = at + 1;
            }
        }
        if start < text.len() {
            lines.push(start..text.len());
        }
        let hints: Vec<String> = lines
            .iter()
            .take(HINT_LINES)
            .map(|range| line_text(&text[range.clone()]))
            .collect();
        let syntax = Syntax::new(detect(path, hints.first().map(String::as_str)), &hints);
        let states = LineStates::of_text(&syntax, &text, stop).unwrap_or_default();
        Self {
            text,
            lines,
            syntax,
            states,
        }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The bytes of line `line` (0-based), without its newline.
    pub fn line_text(&self, line: usize) -> &[u8] {
        self.lines
            .get(line)
            .and_then(|range| self.text.get(range.clone()))
            .unwrap_or_default()
    }

    pub fn syntax(&self) -> Syntax {
        self.syntax
    }

    /// The state line `line` (0-based) starts in.
    pub fn line_state(&self, line: usize) -> LineState {
        self.states.before(line)
    }
}

/// Where the preview's text stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewLoad {
    Loading,
    Text,
    Binary,
    /// Larger than [`LARGE_BLAME_BYTES`], by this many bytes at least.
    TooLarge(u64),
    /// The file is gone (the working copy changed).
    Missing,
    Failed(GitError),
}

#[derive(Debug)]
struct PreviewShared {
    text: RwLock<PreviewText>,
    state: Mutex<PreviewLoad>,
    version: AtomicU64,
    cancel: CancelToken,
}

/// Handle to the reading of the previewed file. Dropping it cancels it.
#[derive(Debug)]
pub struct PreviewLoader {
    shared: Arc<PreviewShared>,
}

impl PreviewLoader {
    /// Reads `path` as commit `rev` has it (the working copy without one)
    /// as a read job on `scheduler`.
    pub fn submit(
        scheduler: &JobScheduler,
        key: &Path,
        toplevel: PathBuf,
        rev: Option<String>,
        path: PathBuf,
    ) -> Self {
        let loader = Self::unstarted();
        let shared = Arc::clone(&loader.shared);
        let spec = JobSpec::read(key, SEARCH_PREVIEW_JOB_LABEL, move |ctx| {
            preview(ctx.backend(), &toplevel, rev.as_deref(), &path, &shared);
            Ok(JobOutput::Done)
        })
        .with_cancel(loader.shared.cancel.clone());
        scheduler.submit(spec);
        loader
    }

    /// Colours `text`, the file at `path` as typed in, as a read job on
    /// `scheduler` (its lines' states).
    pub fn submit_text(scheduler: &JobScheduler, key: &Path, path: PathBuf, text: Vec<u8>) -> Self {
        let loader = Self::unstarted();
        let shared = Arc::clone(&loader.shared);
        let spec = JobSpec::read(key, SEARCH_PREVIEW_JOB_LABEL, move |_ctx| {
            let cancel = &shared.cancel;
            let text = PreviewText::new(&path, text, || cancel.is_cancelled());
            *shared.text.write().unwrap_or_else(PoisonError::into_inner) = text;
            *shared.state.lock().unwrap_or_else(PoisonError::into_inner) = PreviewLoad::Text;
            shared.version.fetch_add(1, Ordering::AcqRel);
            Ok(JobOutput::Done)
        })
        .with_cancel(loader.shared.cancel.clone());
        scheduler.submit(spec);
        loader
    }

    /// Reads on the calling thread. For the CLI and tests, never the UI.
    pub fn load(backend: &dyn GitBackend, toplevel: &Path, rev: Option<&str>, path: &Path) -> Self {
        let loader = Self::unstarted();
        preview(backend, toplevel, rev, path, &loader.shared);
        loader
    }

    fn unstarted() -> Self {
        Self {
            shared: Arc::new(PreviewShared {
                text: RwLock::new(PreviewText::default()),
                state: Mutex::new(PreviewLoad::Loading),
                version: AtomicU64::new(0),
                cancel: CancelToken::new(),
            }),
        }
    }

    /// The text. Keep the guard short-lived.
    pub fn text(&self) -> RwLockReadGuard<'_, PreviewText> {
        self.shared
            .text
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn state(&self) -> PreviewLoad {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Changes when the text or the state does.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }
}

impl Drop for PreviewLoader {
    fn drop(&mut self) {
        self.shared.cancel.cancel();
    }
}

fn preview(
    backend: &dyn GitBackend,
    toplevel: &Path,
    rev: Option<&str>,
    path: &Path,
    shared: &PreviewShared,
) {
    let cancel = &shared.cancel;
    let state = match backend.blame_source(toplevel, rev, path, LARGE_BLAME_BYTES, cancel) {
        Ok(BlameSource::Text(text)) if looks_binary(&text) => PreviewLoad::Binary,
        Ok(BlameSource::Text(text)) => {
            let text = PreviewText::new(path, text, || cancel.is_cancelled());
            *shared.text.write().unwrap_or_else(PoisonError::into_inner) = text;
            PreviewLoad::Text
        }
        Ok(BlameSource::TooLarge(bytes)) => PreviewLoad::TooLarge(bytes),
        Ok(BlameSource::Missing) => PreviewLoad::Missing,
        Err(err) => PreviewLoad::Failed(err),
    };
    *shared.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
    shared.version.fetch_add(1, Ordering::AcqRel);
}

/// `ranges` (character offsets in `text`) as columns of
/// [`crate::diff::display_text`]`(text)`: tabs expanded, the text cut at
/// [`crate::diff::MAX_DISPLAY_CHARS`].
pub fn display_ranges(text: &str, ranges: &[(u32, u32)]) -> Vec<(u32, u32)> {
    use crate::diff::{MAX_DISPLAY_CHARS, TAB_WIDTH};
    let text = text.strip_suffix('\r').unwrap_or(text);
    // Ranges count from after a byte order mark, as `read_marked` reads.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Column of each character, and of the end.
    let mut columns: Vec<u32> = Vec::new();
    let mut column = 0usize;
    for ch in text.chars() {
        if column >= MAX_DISPLAY_CHARS {
            break;
        }
        columns.push(u32::try_from(column).unwrap_or(u32::MAX));
        column += if ch == '\t' {
            TAB_WIDTH - column % TAB_WIDTH
        } else {
            1
        };
    }
    let end = u32::try_from(column).unwrap_or(u32::MAX);
    let at = |offset: u32| columns.get(offset as usize).copied().unwrap_or(end);
    ranges
        .iter()
        .map(|&(from, to)| (at(from), at(to)))
        .filter(|(from, to)| to > from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(output: &[u8], rev: Option<&str>) -> Vec<GrepRecord> {
        let mut out = Vec::new();
        // Fed a few bytes at a time: records span chunks.
        let mut parser = GrepParser::new(rev);
        for chunk in output.chunks(7) {
            parser.feed(chunk, &mut |r| out.push(r)).unwrap();
        }
        parser.finish(&mut |r| out.push(r)).unwrap();
        out
    }

    #[test]
    fn reads_matches_from_the_colours() {
        // Captured from `git grep --color=always -n --column --null -i -e
        // foo` with GREP_CONFIG.
        let output = b"a b.txt\x001\x001\x00\x1b[7mfoo\x1b[m bar \x1b[7mfoo\x1b[m\n\
                       a b.txt\x003\x001\x00\x1b[7mFoo\x1b[m end\n\
                       \xc3\xbc.txt\x001\x003\x00x \x1b[7mfoo\x1b[m\n";
        let out = records(output, None);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].path, git_path(b"a b.txt"));
        assert_eq!(out[0].number, 1);
        assert_eq!(out[0].text, "foo bar foo");
        assert_eq!(out[0].ranges, vec![(0, 3), (8, 11)]);
        assert_eq!(out[1].number, 3);
        assert_eq!(out[1].ranges, vec![(0, 3)]);
        assert_eq!(out[2].path, git_path("ü.txt".as_bytes()));
        assert_eq!(out[2].ranges, vec![(2, 5)]);
    }

    #[test]
    fn counts_characters_not_bytes() {
        let out = records("p\x002\x005\x00héé \x1b[7mñ\x1b[m!\n".as_bytes(), None);
        assert_eq!(out[0].text, "héé ñ!");
        assert_eq!(out[0].ranges, vec![(4, 5)]);
    }

    #[test]
    fn cuts_a_commits_prefix_and_crlf() {
        let output = b"0123abc:src/x.rs\x0010\x005\x00let \x1b[7mx\x1b[m = 1;\r\n";
        let out = records(output, Some("0123abc"));
        assert_eq!(out[0].path, git_path(b"src/x.rs"));
        assert_eq!(out[0].text, "let x = 1;");
        assert_eq!(out[0].ranges, vec![(4, 5)]);
        // A match running into the line ending.
        let out = records(b"p\x001\x005\x00end \x1b[7mx\r\x1b[m\n", None);
        assert_eq!(out[0].text, "end x");
        assert_eq!(out[0].ranges, vec![(4, 5)]);
    }

    #[test]
    fn a_broken_record_is_an_error() {
        let mut parser = GrepParser::new(None);
        assert!(parser.feed(b"no fields\n", &mut |_| {}).is_err());
        let mut parser = GrepParser::new(None);
        assert!(parser.feed(b"p\x00x\x00text\n", &mut |_| {}).is_err());
        let mut parser = GrepParser::new(None);
        assert!(parser.feed(b"p\x001\x00x\x00text\n", &mut |_| {}).is_err());
    }

    #[test]
    fn keeps_a_window_of_a_long_line() {
        let mut text = "a".repeat(1000);
        text.push_str("\x1b[7mneedle\x1b[m");
        text.push_str(&"b".repeat(1000));
        let out = records(format!("p\x001\x001001\x00{text}\n").as_bytes(), None);
        let line = SearchLine::new(0, out[0].clone());
        assert_eq!(line.text.chars().count(), LINE_CHARS);
        assert_eq!(line.clip, 900);
        assert!(line.cut_end);
        assert_eq!(line.ranges, vec![(1000, 1006)]);
        assert_eq!(line.shown_ranges(), vec![(100, 106)]);
        assert!(line.text[100..106].eq("needle"));
    }

    #[test]
    fn groups_lines_by_file_and_caps() {
        let mut results = SearchResults::default();
        let record = |path: &str, number: u32| GrepRecord {
            path: PathBuf::from(path),
            number,
            text: "x".to_owned(),
            ranges: vec![(0, 1)],
            context: false,
        };
        results.push(record("a", 1));
        results.push(record("a", 5));
        results.push(record("b", 2));
        assert_eq!(results.files().len(), 2);
        assert_eq!(results.files()[0].lines, 0..2);
        assert_eq!(results.files()[1].matches, 1);
        assert_eq!(results.nearest_line(0, 4), Some(1));
        assert_eq!(results.ranges_of(0, 5), &[(0, 1)]);
        assert!(results.ranges_of(0, 2).is_empty());
        assert!(!results.is_capped());
        for n in 0..MAX_MATCHES {
            results.push(record("c", u32::try_from(n).unwrap()));
        }
        assert!(results.is_capped());
    }

    #[test]
    fn files_with_a_whole_word_come_before_partial_matches() {
        let mut results = SearchResults::default();
        results.set_names(
            vec![NameMatch {
                path: "stop.rs".to_owned(),
                score: 1,
                contains: true,
                ranges: vec![(0, 4)],
            }],
            9,
        );
        let mut push = |path: &str, number: u32, text: &str| {
            let at = u32::try_from(text.find("stop").unwrap()).unwrap();
            results.push(GrepRecord {
                path: PathBuf::from(path),
                number,
                text: text.to_owned(),
                ranges: vec![(at, at + 4)],
                context: false,
            });
        };
        push("a", 1, "stopped");
        push("b", 1, "stop_all()");
        push("c", 1, "unstoppable");
        push("c", 7, "if (stop) {");
        push("d", 1, "stop");
        push("e", 1, "nonstop");
        push("stop.rs", 3, "stops");
        let paths = |results: &SearchResults| -> Vec<String> {
            let path = |(_, f): (usize, &SearchFile)| f.path.to_string_lossy().into_owned();
            results.listed().map(path).collect()
        };
        assert_eq!(paths(&results), ["stop.rs", "c", "d", "a", "b", "e"]);
        // Indices and lines stay as found; stops and texts follow the list.
        assert_eq!(results.files()[1].path, Path::new("a"));
        assert_eq!(results.files()[3].lines, 2..4);
        assert_eq!(
            results.stops()[..5],
            [
                SearchStop::Name(0),
                SearchStop::Line(6),
                SearchStop::Line(2),
                SearchStop::Line(3),
                SearchStop::Line(4)
            ]
        );
        let (text, _) = results.to_text(ResultsText::Paths);
        assert_eq!(text, "stop.rs\nc\nd\na\nb\ne\n");
        // Typed away: the file keeps its place, a new one goes last.
        results.replace_file(Path::new("c"), Vec::new());
        results.replace_file(Path::new("z"), vec![record("z", 1, "stop")]);
        assert_eq!(paths(&results), ["stop.rs", "c", "d", "a", "b", "e", "z"]);
    }

    #[test]
    fn a_whole_word_ends_at_other_characters() {
        let whole = |text: &str, from: u32, to: u32| {
            let mut line = record("a", 1, text);
            line.ranges = vec![(from, to)];
            has_whole_word(&line)
        };
        assert!(whole("stop", 0, 4));
        assert!(whole("é stop.", 2, 6));
        assert!(!whole("éstop", 1, 5));
        assert!(!whole("stop2", 0, 4));
        assert!(!whole("stop_x", 0, 4));
        // A text that ends with punctuation ends there.
        assert!(whole("stop(x)", 0, 5));
        assert!(!whole("x", 0, 0), "an empty regex match");
        // Any of a line's matches will do.
        let mut line = record("a", 1, "stops stop");
        line.ranges = vec![(0, 4), (6, 10)];
        assert!(has_whole_word(&line));
    }

    #[test]
    fn ranges_follow_expanded_tabs() {
        assert_eq!(
            display_ranges("\tab\tx", &[(1, 3), (4, 5)]),
            vec![(4, 6), (8, 9)]
        );
        assert_eq!(display_ranges("plain", &[(0, 5)]), vec![(0, 5)]);
    }

    #[test]
    fn a_byte_order_mark_is_not_a_column() {
        // Godot drops it, so the text and its matches count from after it.
        let marked = [
            b"\xEF\xBB\xBFusing ".as_slice(),
            MATCH_START,
            b"System",
            MATCH_END,
        ]
        .concat();
        let (text, ranges) = read_marked(&marked);
        assert_eq!(text, "using System");
        assert_eq!(ranges, [(6, 12)]);
        assert_eq!(display_ranges("\u{feff}using System", &ranges), [(6, 12)]);
    }

    #[test]
    fn reads_the_path_filter() {
        let query = SearchQuery {
            paths: PathFilter::parse_list("*.rs, !tests/ src/ui ,!"),
            ..SearchQuery::default()
        };
        assert_eq!(
            query.pathspecs(),
            vec!["*.rs", ":(exclude)tests/", "src/ui"]
        );
        for (token, back) in [
            ("path:src\\ui/", "path:src/ui/"),
            ("-Path: tests/", "-path:tests/"),
        ] {
            let filter = PathFilter::from_token(token).unwrap_or_else(|| panic!("{token}"));
            assert_eq!(filter.token(), back);
            assert_eq!(PathFilter::from_token(&filter.token()), Some(filter));
        }
        assert_eq!(PathFilter::from_token("author:max"), None);
        assert_eq!(PathFilter::from_token("path: "), None);
    }

    #[test]
    fn builds_the_options() {
        let mut query = SearchQuery {
            text: "-x".to_owned(),
            ..SearchQuery::default()
        };
        // The working copy's untracked files are always searched.
        assert_eq!(query.options(), vec!["-i", "-F", "--untracked", "-e", "-x"]);
        query.match_case = true;
        query.regex = true;
        query.whole_word = true;
        query.rev = Some("abc".to_owned());
        assert_eq!(query.options(), vec!["-E", "-w", "-e", "-x"]);
        query.context = 2;
        assert_eq!(query.options(), vec!["-E", "-w", "-C2", "-e", "-x"]);
        query.context = 99;
        assert_eq!(query.options(), vec!["-E", "-w", "-C10", "-e", "-x"]);
    }

    fn record(path: &str, number: u32, text: &str) -> GrepRecord {
        GrepRecord {
            path: PathBuf::from(path),
            number,
            text: text.to_owned(),
            ranges: vec![(0, 1)],
            context: false,
        }
    }

    #[test]
    fn results_as_text() {
        let mut results = SearchResults::default();
        results.push(record("src/main.rs", 2, "let needle = 1;"));
        results.push(record("src/main.rs", 9, "needle()"));
        let long = format!("{}needle{}", "a".repeat(300), "b".repeat(600));
        let mut cut = record("docs/a file è.txt", 1, &long);
        cut.ranges = vec![(300, 306)];
        results.push(cut);
        let (lines, count) = results.to_text(ResultsText::Lines);
        assert_eq!(count, 3);
        let lines: Vec<&str> = lines.lines().collect();
        assert_eq!(lines[0], "src/main.rs:2: let needle = 1;");
        assert_eq!(lines[1], "src/main.rs:9: needle()");
        // A long line: its window, cut at both ends.
        let window = format!("{}needle{}", "a".repeat(100), "b".repeat(394));
        assert_eq!(lines[2], format!("docs/a file è.txt:1: …{window}…"));
        let (paths, count) = results.to_text(ResultsText::Paths);
        assert_eq!(count, 2);
        assert_eq!(paths, "src/main.rs\ndocs/a file è.txt\n");
        assert_eq!(
            SearchResults::default().to_text(ResultsText::Paths),
            (String::new(), 0)
        );
    }

    #[test]
    fn reads_context_lines_and_group_separators() {
        // Captured from `git grep --color=always -n --column -I --null -C 1
        // -E -e 'foo|^$'` with GREP_CONFIG (git 2.53): only a match has a
        // column, an empty line can match, `--` parts the groups.
        let output = b"x.txt\x001\x00a\n\
                       x.txt\x002\x001\x00\n\
                       x.txt\x003\x001\x00\x1b[7mfoo\x1b[m\n\
                       x.txt\x004\x00\n\
                       --\n\
                       x.txt\x009\x002\x00f\x1b[7mo\x1b[m\x1b[7mo\x1b[m\n\
                       x.txt\x0010\x00h\n";
        let out = records(output, None);
        let summary: Vec<(u32, bool, &str)> = out
            .iter()
            .map(|r| (r.number, r.context, r.text.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                (1, true, "a"),
                (2, false, ""),
                (3, false, "foo"),
                (4, true, ""),
                (9, false, "foo"),
                (10, true, "h")
            ]
        );
        assert_eq!(out[4].ranges, vec![(1, 2), (2, 3)]);
        assert!(out[0].ranges.is_empty());
        // A commit's context lines lose its prefix too.
        let out = records(b"abc:y.rs\x007\x00// near\n", Some("abc"));
        assert_eq!(out[0].path, git_path(b"y.rs"));
        assert!(out[0].context);
    }

    #[test]
    fn keeps_context_lines_apart_from_matches() {
        let mut results = SearchResults::default();
        let line = |path: &str, number: u32, context: bool| GrepRecord {
            path: PathBuf::from(path),
            number,
            text: format!("line {number}"),
            ranges: if context { Vec::new() } else { vec![(0, 4)] },
            context,
        };
        // A file that starts with context, two groups, then another file.
        for (number, context) in [(1, true), (2, false), (3, true), (7, true), (8, false)] {
            results.push(line("a", number, context));
        }
        results.push(line("b", 4, true));
        results.push(line("b", 5, false));
        assert_eq!(results.files().len(), 2);
        assert_eq!(results.line_count(), 3);
        assert_eq!(results.match_count(), 3);
        assert_eq!(results.files()[0].context, 0..3);
        assert_eq!(results.files()[1].context, 3..4);
        assert_eq!(
            results.file_lines(0),
            [
                ResultLine::Context(0),
                ResultLine::Match(0),
                ResultLine::Context(1),
                ResultLine::Context(2),
                ResultLine::Match(1)
            ]
        );
        assert_eq!(results.number_of(ResultLine::Context(2)), Some(7));
        // Each context line goes with the nearest match of its file.
        assert_eq!(results.match_of_context(1), Some(0));
        assert_eq!(results.match_of_context(2), Some(1));
        assert_eq!(results.match_of_context(3), Some(2));
        // Matches still find their ranges among the lines.
        assert_eq!(results.ranges_of(0, 8), &[(0, 4)]);
        assert!(results.ranges_of(0, 7).is_empty());
        let (text, count) = results.to_text(ResultsText::Lines);
        assert_eq!(count, 7);
        assert_eq!(
            text.lines().take(3).collect::<Vec<_>>(),
            ["a-1- line 1", "a:2: line 2", "a-3- line 3"]
        );
    }

    #[test]
    fn context_after_the_cap_is_dropped() {
        let mut results = SearchResults::default();
        for n in 0..MAX_MATCHES {
            results.push(GrepRecord {
                path: PathBuf::from("a"),
                number: u32::try_from(n).unwrap() + 1,
                text: "x".to_owned(),
                ranges: vec![(0, 1)],
                context: false,
            });
        }
        assert!(results.is_capped());
        results.push(GrepRecord {
            path: PathBuf::from("b"),
            number: 1,
            text: "near".to_owned(),
            ranges: Vec::new(),
            context: true,
        });
        assert_eq!(results.files().len(), 1);
        assert!(results.context_line(0).is_none());
    }

    #[test]
    fn the_pcre_prefilter_takes_only_patterns_it_cannot_narrow_wrongly() {
        let safe = |text: &str, case: bool| {
            pcre_prefilter_safe(&SearchQuery {
                text: text.to_owned(),
                regex: true,
                match_case: case,
                ..SearchQuery::default()
            })
        };
        assert!(safe("fn (foo|bar)\\(", true));
        assert!(safe("a+b*[0-9]{2}(?:x)", true));
        assert!(!safe("fn (foo|bar)", false), "case folding differs");
        for unsafe_pattern in [r"\w+", r"\bx", r"a\d", "a.b", "[^x]", "(?i)x", "é", r"x\"] {
            assert!(!safe(unsafe_pattern, true), "{unsafe_pattern}");
        }
        // Not a regex: git grep -F runs, no prefilter.
        assert!(!pcre_prefilter_safe(&SearchQuery {
            text: "x".to_owned(),
            match_case: true,
            ..SearchQuery::default()
        }));
    }

    #[test]
    fn ignored_files_imply_untracked_ones() {
        let mut query = SearchQuery {
            text: "x".to_owned(),
            ignored: true,
            ..SearchQuery::default()
        };
        assert_eq!(
            query.options(),
            vec![
                "-i",
                "-F",
                "--untracked",
                "--no-exclude-standard",
                "-e",
                "x"
            ]
        );
        query.rev = Some("abc".to_owned());
        assert_eq!(query.options(), vec!["-i", "-F", "-e", "x"]);
    }
}
