//! Find in the history: which commits match a [`HistoryQuery`].
//!
//! The text matches subjects, author names and emails (ignoring case) and
//! hash prefixes from the graph index, with no git call: a [`CommitSearch`]
//! scans the index in chunks of [`SEARCH_CHUNK_ROWS`] under short read locks
//! (loading and the UI's slice reads go on in between) as read jobs on the
//! scheduler; while the graph is still loading, the owner submits another
//! job whenever rows arrived that are not searched yet. Once the graph has
//! finished loading, git passes add what the index does not hold: commits
//! whose whole message contains the text (`git log --grep`), for paths the
//! commits that touched them (`git log -- <paths>`) and for `on:` refs the
//! commits they reach (`git rev-list`). The qualifiers the index holds
//! (author, dates, merges; [`super::qualifiers`]) are matched in the same
//! scan as the text, by a [`FilterMatcher`].

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::index::GraphIndex;
use super::loader::GraphReader;
use crate::git::{CancelToken, GitError, GitRunner};
use crate::jobs::{JobOutput, JobScheduler, JobSpec};

/// Label of search jobs on the scheduler.
pub const SEARCH_JOB_LABEL: &str = "search commits";

/// Label of the git passes (messages, paths) of a search.
pub const PASS_JOB_LABEL: &str = "search commit messages and paths";

/// Rows scanned per read lock.
pub const SEARCH_CHUNK_ROWS: usize = 4096;

/// Shortest query that matches hash prefixes like any other field (shorter
/// hex runs are common words and numbers in subjects; see [`HashQuery`]).
const MIN_HASH_DIGITS: usize = 4;

/// How a query (trimmed, lowercased) matches commit hashes. History's
/// search and File history's filter follow the same rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HashQuery {
    /// Not all hex digits: hashes never match.
    No,
    /// [`MIN_HASH_DIGITS`] or more hex digits: a hash prefix matches like
    /// a subject or an author.
    Prefix,
    /// Fewer hex digits: a hash prefix matches only when no commit matches
    /// otherwise (`add`, `bad` or `1` find subjects, `a1f` its commit).
    ShortPrefix,
}

impl HashQuery {
    pub(crate) fn of(text: &str) -> Self {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            Self::No
        } else if text.len() >= MIN_HASH_DIGITS {
            Self::Prefix
        } else {
            Self::ShortPrefix
        }
    }
}

/// Matches rows of a graph index against one query. Remembers which author
/// identities match, so each is checked once.
#[derive(Debug, Clone)]
pub struct CommitMatcher {
    /// The query, trimmed and lowercased.
    text: String,
    /// The query's hex digit values, when it can be a hash prefix.
    hash_digits: Option<Vec<u8>>,
    /// How the query matches hashes.
    hash_query: HashQuery,
    /// Per identity: 0 not checked yet, 1 no match, 2 match.
    authors: Vec<u8>,
}

impl CommitMatcher {
    /// `None` for a blank query.
    pub fn new(query: &str) -> Option<Self> {
        let text = query.trim().to_lowercase();
        if text.is_empty() {
            return None;
        }
        let hash_query = HashQuery::of(&text);
        let hash_digits = (hash_query != HashQuery::No)
            .then(|| {
                text.bytes()
                    .map(|c| (c as char).to_digit(16).map(|d| d as u8))
                    .collect::<Option<Vec<u8>>>()
            })
            .flatten();
        Some(Self {
            text,
            hash_digits,
            hash_query,
            authors: Vec::new(),
        })
    }

    /// The query as matched (trimmed, lowercased).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether row `row` matches: its subject, author or a co-author, or
    /// its hash for a query of [`MIN_HASH_DIGITS`] or more hex digits.
    /// Shorter hex queries match hashes through
    /// [`CommitMatcher::scan_short_hashes`].
    pub fn matches(&mut self, index: &GraphIndex, row: usize) -> bool {
        if self.hash_query == HashQuery::Prefix && self.hash_prefix_matches(index, row) {
            return true;
        }
        if contains_folded(index.subject(row), &self.text) {
            return true;
        }
        if self.identity_matches(index, index.author_id(row)) {
            return true;
        }
        index
            .coauthor_ids(row)
            .iter()
            .any(|&id| self.identity_matches(index, id))
    }

    /// Whether an author or co-author identity matches, checked once each.
    fn identity_matches(&mut self, index: &GraphIndex, id: u32) -> bool {
        let slot = id as usize;
        if slot >= self.authors.len() {
            self.authors.resize(slot + 1, 0);
        }
        if self.authors[slot] == 0 {
            let (name, email) = index.identity(id);
            let hit = contains_folded(name, &self.text) || contains_folded(email, &self.text);
            self.authors[slot] = if hit { 2 } else { 1 };
        }
        self.authors[slot] == 2
    }

    fn hash_prefix_matches(&self, index: &GraphIndex, row: usize) -> bool {
        self.hash_digits
            .as_ref()
            .is_some_and(|digits| hash_starts_with(index.hash(row), digits))
    }

    /// Whether the query is a short hash ([`HashQuery::ShortPrefix`]), whose
    /// hash matches count only when nothing else matches.
    pub fn is_short_hash(&self) -> bool {
        self.hash_query == HashQuery::ShortPrefix
    }

    /// Appends the matching rows of `rows` (clamped to the loaded rows) to `out`.
    pub fn scan(&mut self, index: &GraphIndex, rows: Range<usize>, out: &mut Vec<u32>) {
        let end = rows.end.min(index.row_count());
        for row in rows.start..end {
            if self.matches(index, row) {
                out.push(u32::try_from(row).unwrap_or(u32::MAX));
            }
        }
    }

    /// For a short hash query, appends the rows of `rows` (clamped to the
    /// loaded rows) whose hash starts with it to `out`; nothing for other
    /// queries. They are the matches only when [`CommitMatcher::scan`]
    /// finds none.
    pub fn scan_short_hashes(&self, index: &GraphIndex, rows: Range<usize>, out: &mut Vec<u32>) {
        if !self.is_short_hash() {
            return;
        }
        let end = rows.end.min(index.row_count());
        for row in rows.start..end {
            if self.hash_prefix_matches(index, row) {
                out.push(u32::try_from(row).unwrap_or(u32::MAX));
            }
        }
    }
}

/// Matches rows against a query's qualifiers that the index holds: authors
/// (or co-authors; any of them), the author date range and merges.
#[derive(Debug, Clone)]
pub struct FilterMatcher {
    /// Lowercase; a row matches when any is in a name or email.
    authors: Vec<String>,
    since: Option<i64>,
    until: Option<i64>,
    merges: Option<bool>,
    /// Per identity: 0 not checked yet, 1 no match, 2 match.
    identities: Vec<u8>,
}

impl FilterMatcher {
    /// `None` when the query has none of these qualifiers.
    pub fn new(query: &HistoryQuery) -> Option<Self> {
        query.has_index_filters().then(|| Self {
            authors: query.authors.iter().map(|a| a.to_lowercase()).collect(),
            since: query.since,
            until: query.until,
            merges: query.merges,
            identities: Vec::new(),
        })
    }

    pub fn matches(&mut self, index: &GraphIndex, row: usize) -> bool {
        let time = index.author_time(row);
        if self.since.is_some_and(|since| time < since)
            || self.until.is_some_and(|until| time >= until)
        {
            return false;
        }
        if self
            .merges
            .is_some_and(|only| (index.parent_count(row) >= 2) != only)
        {
            return false;
        }
        self.authors.is_empty()
            || self.identity_matches(index, index.author_id(row))
            || index
                .coauthor_ids(row)
                .iter()
                .any(|&id| self.identity_matches(index, id))
    }

    fn identity_matches(&mut self, index: &GraphIndex, id: u32) -> bool {
        let slot = id as usize;
        if slot >= self.identities.len() {
            self.identities.resize(slot + 1, 0);
        }
        if self.identities[slot] == 0 {
            let (name, email) = index.identity(id);
            let hit = self
                .authors
                .iter()
                .any(|a| contains_folded(name, a) || contains_folded(email, a));
            self.identities[slot] = if hit { 2 } else { 1 };
        }
        self.identities[slot] == 2
    }

    /// Appends the matching rows of `rows` (clamped to the loaded rows) to `out`.
    pub fn scan(&mut self, index: &GraphIndex, rows: Range<usize>, out: &mut Vec<u32>) {
        let end = rows.end.min(index.row_count());
        for row in rows.start..end {
            if self.matches(index, row) {
                out.push(u32::try_from(row).unwrap_or(u32::MAX));
            }
        }
    }
}

/// One byte per bucket of `buckets` equal slices of `rows` rows from the
/// top: 1 where a row of `matches` (ascending) falls, else 0. Matches past
/// `rows` are left out. Fewer rows than buckets spread each row over the
/// buckets it covers.
pub fn match_overview(matches: &[u32], rows: usize, buckets: usize) -> Vec<u8> {
    let mut out = vec![0; buckets];
    if rows == 0 || buckets == 0 {
        return out;
    }
    for &row in matches {
        let row = row as usize;
        if row >= rows {
            break;
        }
        let from = row * buckets / rows;
        let to = ((row + 1) * buckets).div_ceil(rows).max(from + 1);
        for bucket in &mut out[from..to.min(buckets)] {
            *bucket = 1;
        }
    }
    out
}

/// Whether the hex form of `hash` starts with `digits` (nibble values).
fn hash_starts_with(hash: &[u8], digits: &[u8]) -> bool {
    digits.len() <= hash.len() * 2
        && digits.iter().enumerate().all(|(i, &digit)| {
            let byte = hash[i / 2];
            let nibble = if i % 2 == 0 { byte >> 4 } else { byte & 0xf };
            nibble == digit
        })
}

/// Whether `haystack` contains `needle` (already lowercase), ignoring case;
/// an empty needle is in every haystack.
pub(crate) fn contains_folded(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        true
    } else if needle.is_ascii() {
        // No allocation: non-ASCII bytes never equal an ASCII needle's.
        let needle = needle.as_bytes();
        haystack.len() >= needle.len()
            && haystack
                .as_bytes()
                .windows(needle.len())
                .any(|window| window.eq_ignore_ascii_case(needle))
    } else {
        haystack.to_lowercase().contains(needle)
    }
}

/// The commits a search text names besides subjects: the one git resolves it
/// to as a revision (a branch, a tag, `HEAD~3`, `main@{1}`, a hash) or that a
/// commit link on a host names, and those of the branches and tags whose
/// short names contain it (ignoring case).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamedCommits {
    /// The commit git resolved the text (or its link's hash) to.
    pub resolved: Option<String>,
    /// The commits of the matching branches and tags, without repeats.
    pub ref_tips: Vec<String>,
}

impl NamedCommits {
    /// Every commit named, the resolved one first, without repeats.
    pub fn oids(&self) -> Vec<String> {
        let mut out: Vec<String> = self.resolved.iter().cloned().collect();
        for oid in &self.ref_tips {
            if !out.contains(oid) {
                out.push(oid.clone());
            }
        }
        out
    }

    /// Whether the text names no commit.
    pub fn is_empty(&self) -> bool {
        self.resolved.is_none() && self.ref_tips.is_empty()
    }
}

/// Branches and tags whose names are matched; remote `HEAD`s are left out.
const NAMED_REF_PREFIXES: [&str; 3] = ["refs/heads/", "refs/remotes/", "refs/tags/"];

/// The hash a commit link names (`…/commit/<hash>`, `…/commits/<hash>` as
/// GitHub, GitLab, Bitbucket, Azure DevOps, Gitea and Codeberg write them),
/// or `None` for text that is not such a link.
pub(crate) fn commit_link_hash(text: &str) -> Option<&str> {
    let text = text.trim();
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))?;
    let path = rest.split(['?', '#']).next()?;
    let mut segments = path.split('/');
    while let Some(segment) = segments.next() {
        if segment == "commit" || segment == "commits" {
            let hash = segments.next()?;
            let hex =
                hash.len() >= 7 && hash.len() <= 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
            if hex {
                return Some(hash);
            }
        }
    }
    None
}

/// Whether `text` can be a revision git resolves: one word that is not an
/// option.
fn revision_like(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 256
        && !text.starts_with('-')
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The commits `text` names (see [`NamedCommits`]): `git rev-parse` on the
/// text (or its commit link's hash) and the repository's branch and tag names.
pub(crate) fn named_commits(
    runner: &GitRunner,
    repo: &Path,
    text: &str,
    cancel: &CancelToken,
) -> Result<NamedCommits, GitError> {
    let text = text.trim();
    let mut named = NamedCommits::default();
    if text.is_empty() {
        return Ok(named);
    }
    let rev = commit_link_hash(text).unwrap_or(text);
    if revision_like(rev) {
        let spec = format!("{rev}^{{commit}}");
        let found = runner
            .read(repo)
            .args([
                "rev-parse",
                "--quiet",
                "--verify",
                "--end-of-options",
                &spec,
            ])
            .cancel_token(cancel)
            .run();
        match found {
            Ok(out) => {
                let oid = out.stdout_text().trim().to_owned();
                named.resolved = (!oid.is_empty()).then_some(oid);
            }
            Err(error) if error.exit_code.is_some() => {}
            Err(error) => return Err(error),
        }
    }
    let needle = text.to_lowercase();
    let refs = runner
        .read(repo)
        .args([
            "for-each-ref",
            "--format=%(objectname) %(*objectname) %(refname)",
        ])
        .args(NAMED_REF_PREFIXES)
        .cancel_token(cancel)
        .run()?;
    for line in refs.stdout_text().lines() {
        let mut fields = line.splitn(3, ' ');
        let (Some(target), Some(peeled), Some(name)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some(short) = NAMED_REF_PREFIXES.iter().find_map(|p| name.strip_prefix(p)) else {
            continue;
        };
        if short.ends_with("/HEAD") || !contains_folded(short, &needle) {
            continue;
        }
        let oid = if peeled.is_empty() { target } else { peeled };
        if !named.ref_tips.iter().any(|o| o == oid) {
            named.ref_tips.push(oid.to_owned());
        }
    }
    Ok(named)
}

/// Whether a branch or tag reaches commit `oid`.
fn on_a_ref(
    runner: &GitRunner,
    repo: &Path,
    oid: &str,
    cancel: &CancelToken,
) -> Result<bool, GitError> {
    let out = runner
        .read(repo)
        .args(["for-each-ref", "--count=1", "--format=x", "--contains", oid])
        .args(NAMED_REF_PREFIXES)
        .cancel_token(cancel)
        .run()?;
    Ok(!out.stdout_text().trim().is_empty())
}

/// What History looks for: text (subject, author, hash prefix in the index;
/// the whole message through git; the commits it names as a revision or a
/// branch or tag name, [`NamedCommits`]), paths (commits that touched any of
/// them, as `git log -- <paths>` lists them) and the qualifiers
/// ([`super::qualifiers`]). Each part given narrows the matches: commits
/// matching all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryQuery {
    pub text: String,
    /// Pathspecs relative to the top of the worktree (globs allowed).
    pub paths: Vec<String>,
    /// Author or co-author name or email contains any of these (any case).
    pub authors: Vec<String>,
    /// Authored at or after (Unix seconds).
    pub since: Option<i64>,
    /// Authored before (Unix seconds).
    pub until: Option<i64>,
    /// Reachable from any of these branches or tags.
    pub refs: Vec<String>,
    /// Only merges (`Some(true)`) or no merges (`Some(false)`).
    pub merges: Option<bool>,
}

impl HistoryQuery {
    pub fn text(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            ..Self::default()
        }
    }

    /// Text and paths alone.
    pub fn text_and_paths(text: &str, paths: Vec<String>) -> Self {
        Self {
            paths,
            ..Self::text(text)
        }
    }

    /// No text (blank), no paths and no qualifiers: nothing to look for.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
            && self.paths.is_empty()
            && self.refs.is_empty()
            && !self.has_index_filters()
    }

    /// Qualifiers the index matches ([`FilterMatcher`]).
    pub fn has_index_filters(&self) -> bool {
        !self.authors.is_empty()
            || self.since.is_some()
            || self.until.is_some()
            || self.merges.is_some()
    }

    /// Anything besides the text that narrows the matches.
    pub fn narrows(&self) -> bool {
        !self.paths.is_empty() || !self.refs.is_empty() || self.has_index_filters()
    }
}

/// A git pass over the whole history: the rows it listed, once done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Pass {
    /// Not needed for this query.
    #[default]
    Unused,
    /// Waits for the graph to finish loading.
    Waiting,
    Running,
    /// The rows git listed, ascending.
    Done(Vec<u32>),
    /// git failed (the error); it counts as matching nothing.
    Failed(String),
}

impl Pass {
    fn needed(used: bool) -> Self {
        if used {
            Self::Waiting
        } else {
            Self::Unused
        }
    }

    fn is_settled(&self) -> bool {
        matches!(self, Self::Unused | Self::Done(_) | Self::Failed(_))
    }

    fn rows(&self) -> &[u32] {
        match self {
            Self::Done(rows) => rows,
            _ => &[],
        }
    }
}

#[derive(Debug)]
struct Shared {
    /// `None` without text: every commit matches the text then.
    matcher: Mutex<Option<CommitMatcher>>,
    /// There is text (`matcher` is set).
    has_text: bool,
    /// `None` without index qualifiers (author, dates, merges).
    filters: Mutex<Option<FilterMatcher>>,
    /// There are index qualifiers (`filters` is set).
    has_filters: bool,
    /// Rows the index qualifiers match, ascending.
    filter_rows: Mutex<Vec<u32>>,
    /// Rows the index matches (subject, author, hash), ascending.
    text_rows: Mutex<Vec<u32>>,
    /// For a short hash query, the rows whose hash starts with it,
    /// ascending: the text's matches while `text_rows` is empty.
    short_hash_rows: Mutex<Vec<u32>>,
    /// Message pass (`git log --grep`), path pass (`git log -- <paths>`)
    /// and the pass of the commits the text names ([`NamedCommits`]).
    body: Mutex<Pass>,
    paths: Mutex<Pass>,
    named: Mutex<Pass>,
    /// The commits the `on:` refs reach (`git rev-list`).
    refs: Mutex<Pass>,
    /// The `on:` names that are no branch, tag or commit.
    unknown_refs: Mutex<Vec<String>>,
    /// What the named pass found that the history does not list.
    outside: Mutex<Outside>,
    /// The matches: text rows and body rows, within the rows of each part
    /// that narrows (paths, refs, index qualifiers).
    matches: Mutex<Vec<u32>>,
    /// Rows `0..searched` are searched.
    searched: AtomicUsize,
    /// An index scan is queued or running.
    running: AtomicBool,
    /// Bumped whenever `matches`, `searched` or a pass change.
    version: AtomicU64,
    cancel: CancelToken,
}

impl Shared {
    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Rebuilds `matches` from the text rows and the passes.
    fn combine(&self) {
        // Not `matcher`: the index scan holds it while it calls this.
        let has_text = self.has_text;
        let body = Self::lock(&self.body).clone();
        let paths = Self::lock(&self.paths).clone();
        let named = Self::lock(&self.named).clone();
        let refs = Self::lock(&self.refs).clone();
        let text = has_text.then(|| {
            let passes = union(body.rows(), named.rows());
            let text_rows = Self::lock(&self.text_rows);
            if text_rows.is_empty() {
                union(&Self::lock(&self.short_hash_rows), &passes)
            } else {
                union(&text_rows, &passes)
            }
        });
        let filters = self
            .has_filters
            .then(|| Self::lock(&self.filter_rows).clone());
        let mut combined = text;
        let narrowing = [
            (paths != Pass::Unused).then(|| paths.rows()),
            (refs != Pass::Unused).then(|| refs.rows()),
            filters.as_deref(),
        ];
        for rows in narrowing.into_iter().flatten() {
            combined = Some(match combined {
                Some(sofar) => intersect(&sofar, rows),
                None => rows.to_vec(),
            });
        }
        let combined = combined.unwrap_or_default();
        *Self::lock(&self.matches) = combined;
        self.version.fetch_add(1, Ordering::AcqRel);
    }
}

/// Sorted union of two ascending lists.
fn union(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

/// Sorted intersection of two ascending lists.
fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

/// A search of one graph load, filled by read jobs. Dropping it cancels them.
#[derive(Debug)]
pub struct CommitSearch {
    query: HistoryQuery,
    graph: GraphReader,
    shared: Arc<Shared>,
}

impl CommitSearch {
    /// A search for `query` over `graph`; `None` for an empty query. Nothing
    /// is searched until [`CommitSearch::submit_if_behind`] or [`CommitSearch::run_now`].
    pub fn new(query: &HistoryQuery, graph: GraphReader) -> Option<Self> {
        if query.is_empty() {
            return None;
        }
        let matcher = CommitMatcher::new(&query.text);
        let has_text = matcher.is_some();
        let filters = FilterMatcher::new(query);
        let has_filters = filters.is_some();
        let search = Self {
            query: query.clone(),
            graph,
            shared: Arc::new(Shared {
                matcher: Mutex::new(matcher),
                has_text,
                filters: Mutex::new(filters),
                has_filters,
                filter_rows: Mutex::new(Vec::new()),
                text_rows: Mutex::new(Vec::new()),
                short_hash_rows: Mutex::new(Vec::new()),
                body: Mutex::new(Pass::needed(has_text)),
                paths: Mutex::new(Pass::needed(!query.paths.is_empty())),
                named: Mutex::new(Pass::needed(has_text)),
                refs: Mutex::new(Pass::needed(!query.refs.is_empty())),
                unknown_refs: Mutex::new(Vec::new()),
                outside: Mutex::new(Outside::default()),
                matches: Mutex::new(Vec::new()),
                searched: AtomicUsize::new(0),
                running: AtomicBool::new(false),
                version: AtomicU64::new(next_version_base()),
                cancel: CancelToken::new(),
            }),
        };
        if !has_text && !has_filters {
            // Nothing to scan in the index: only the git passes decide.
            search.shared.searched.store(usize::MAX, Ordering::Release);
        }
        Some(search)
    }

    /// The query's text as given.
    pub fn query(&self) -> &str {
        &self.query.text
    }

    pub fn history_query(&self) -> &HistoryQuery {
        &self.query
    }

    /// Rows searched so far (from the top).
    pub fn searched(&self) -> usize {
        self.shared
            .searched
            .load(Ordering::Acquire)
            .min(self.graph.row_count())
    }

    /// Whether the index scan has reached every row of a finished graph.
    fn scan_done(&self) -> bool {
        // Read `running` first: a job clears it only after storing `searched`.
        !self.shared.running.load(Ordering::Acquire)
            && self.graph.is_finished()
            && self.shared.searched.load(Ordering::Acquire) >= self.graph.row_count()
    }

    /// Whether every row is searched, the graph has finished loading and
    /// the git passes are done.
    pub fn is_done(&self) -> bool {
        self.scan_done()
            && Shared::lock(&self.shared.body).is_settled()
            && Shared::lock(&self.shared.paths).is_settled()
            && Shared::lock(&self.shared.named).is_settled()
            && Shared::lock(&self.shared.refs).is_settled()
    }

    /// Whether the matches are whole enough to show only them: the index
    /// scan is done and so are the path and ref passes (which decide every
    /// row). The message pass may still add rows.
    pub fn is_filterable(&self) -> bool {
        self.scan_done()
            && Shared::lock(&self.shared.paths).is_settled()
            && Shared::lock(&self.shared.refs).is_settled()
    }

    /// A git pass that failed: its error.
    pub fn pass_error(&self) -> Option<String> {
        [
            &self.shared.paths,
            &self.shared.refs,
            &self.shared.body,
            &self.shared.named,
        ]
        .iter()
        .find_map(|pass| match &*Shared::lock(pass) {
            Pass::Failed(error) => Some(error.clone()),
            _ => None,
        })
    }

    /// The `on:` names that are no branch, tag or commit, once their pass is
    /// done.
    pub fn unknown_refs(&self) -> Vec<String> {
        Shared::lock(&self.shared.unknown_refs).clone()
    }

    /// Changes whenever matches or progress change; never the same for
    /// two searches.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    pub fn match_count(&self) -> usize {
        self.lock_matches().len()
    }

    /// Commits the text names (see [`NamedCommits`]) that the history does
    /// not list but a branch or tag reaches (on another branch while History
    /// shows the current one), in the order named; none with paths or
    /// qualifiers.
    pub fn elsewhere(&self) -> Vec<String> {
        Shared::lock(&self.shared.outside).elsewhere.clone()
    }

    /// Whether the text resolves to a commit that neither the history nor
    /// any branch or tag has (`main@{1}` after a reset).
    pub fn unreachable(&self) -> bool {
        Shared::lock(&self.shared.outside).unreachable
    }

    /// Matching rows `start..start + count` of all matches, ascending.
    pub fn matches(&self, start: usize, count: usize) -> Vec<usize> {
        self.lock_matches()
            .iter()
            .skip(start)
            .take(count)
            .map(|&row| row as usize)
            .collect()
    }

    /// Every matching row, ascending.
    pub fn match_rows(&self) -> Vec<u32> {
        self.lock_matches().clone()
    }

    pub fn is_match(&self, row: usize) -> bool {
        u32::try_from(row).is_ok_and(|row| self.lock_matches().binary_search(&row).is_ok())
    }

    /// Position of `row` among the matches, if it is one.
    pub fn match_index(&self, row: usize) -> Option<usize> {
        let row = u32::try_from(row).ok()?;
        self.lock_matches().binary_search(&row).ok()
    }

    /// Where the matches among the first `rows` rows are, in `buckets` equal
    /// slices from the top (see [`match_overview`]).
    pub fn overview(&self, rows: usize, buckets: usize) -> Vec<u8> {
        match_overview(&self.lock_matches(), rows, buckets)
    }

    /// The first match after `row` (or before it when not `forward`),
    /// wrapping around; `None` without matches. `row` need not be a match.
    pub fn next_match(&self, row: usize, forward: bool) -> Option<usize> {
        let matches = self.lock_matches();
        let row = u32::try_from(row).unwrap_or(u32::MAX);
        let found = if forward {
            let after = matches.partition_point(|&m| m <= row);
            matches.get(after).or_else(|| matches.first())
        } else {
            let before = matches.partition_point(|&m| m < row);
            before
                .checked_sub(1)
                .and_then(|i| matches.get(i))
                .or_else(|| matches.last())
        };
        found.map(|&m| m as usize)
    }

    /// Submits a read job for the loaded rows not searched yet, unless one is
    /// queued or running or nothing is left, and the git passes once the
    /// graph has finished loading. Call each poll while loading.
    pub fn submit_if_behind(&self, scheduler: &JobScheduler, runner: &GitRunner, repo: PathBuf) {
        if self.shared.cancel.is_cancelled() {
            return;
        }
        if self.graph.is_finished() {
            for (pass, kind) in self.passes() {
                let mut state = Shared::lock(pass);
                if *state != Pass::Waiting {
                    continue;
                }
                *state = Pass::Running;
                drop(state);
                let (shared, graph, runner) =
                    (Arc::clone(&self.shared), self.graph.clone(), runner.clone());
                let query = self.query.clone();
                let spec = JobSpec::read(repo.clone(), PASS_JOB_LABEL, move |ctx| {
                    run_pass(&shared, &graph, &runner, ctx.repo(), &query, kind);
                    Ok(JobOutput::Done)
                })
                .with_cancel(self.shared.cancel.clone());
                scheduler.submit(spec);
            }
        }
        if self.shared.searched.load(Ordering::Acquire) >= self.graph.row_count()
            || self.shared.running.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let shared = Arc::clone(&self.shared);
        let graph = self.graph.clone();
        let spec = JobSpec::read(repo, SEARCH_JOB_LABEL, move |_| {
            run(&shared, &graph);
            Ok(JobOutput::Done)
        })
        .with_cancel(self.shared.cancel.clone());
        scheduler.submit(spec);
    }

    /// Searches the loaded rows not searched yet on this thread, and runs
    /// the git passes when `runner` is given and the graph has finished
    /// loading (CLI, tests). The passes run at once, as the app's jobs do.
    pub fn run_now(&self, runner: Option<(&GitRunner, &Path)>) {
        if !self.shared.running.swap(true, Ordering::AcqRel) {
            run(&self.shared, &self.graph);
        }
        let Some((runner, repo)) = runner.filter(|_| self.graph.is_finished()) else {
            return;
        };
        std::thread::scope(|scope| {
            for (pass, kind) in self.passes() {
                let mut state = Shared::lock(pass);
                if *state != Pass::Waiting {
                    continue;
                }
                *state = Pass::Running;
                drop(state);
                scope.spawn(move || {
                    run_pass(&self.shared, &self.graph, runner, repo, &self.query, kind);
                });
            }
        });
    }

    pub fn cancel(&self) {
        self.shared.cancel.cancel();
    }

    fn passes(&self) -> [(&Mutex<Pass>, PassKind); 4] {
        [
            (&self.shared.paths, PassKind::Paths),
            (&self.shared.refs, PassKind::Refs),
            (&self.shared.body, PassKind::Body),
            (&self.shared.named, PassKind::Named),
        ]
    }

    fn lock_matches(&self) -> std::sync::MutexGuard<'_, Vec<u32>> {
        Shared::lock(&self.shared.matches)
    }
}

impl Drop for CommitSearch {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Scans from `searched` to the rows loaded now, one chunk per read lock,
/// then clears `running`.
fn run(shared: &Shared, graph: &GraphReader) {
    let mut matcher = Shared::lock(&shared.matcher);
    let mut filters = Shared::lock(&shared.filters);
    if matcher.is_none() && filters.is_none() {
        shared.running.store(false, Ordering::Release);
        return;
    }
    let (mut found, mut short, mut kept) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        if shared.cancel.is_cancelled() {
            break;
        }
        let start = shared.searched.load(Ordering::Acquire);
        let end = {
            let index = graph.index();
            let end = index.row_count().min(start + SEARCH_CHUNK_ROWS);
            found.clear();
            short.clear();
            kept.clear();
            if let Some(matcher) = matcher.as_mut() {
                matcher.scan(&index, start..end, &mut found);
                matcher.scan_short_hashes(&index, start..end, &mut short);
            }
            if let Some(filters) = filters.as_mut() {
                filters.scan(&index, start..end, &mut kept);
            }
            end
        };
        if end <= start {
            break;
        }
        Shared::lock(&shared.text_rows).extend_from_slice(&found);
        Shared::lock(&shared.short_hash_rows).extend_from_slice(&short);
        Shared::lock(&shared.filter_rows).extend_from_slice(&kept);
        shared.searched.store(end, Ordering::Release);
        shared.combine();
    }
    shared.running.store(false, Ordering::Release);
}

#[derive(Debug, Clone, Copy)]
enum PassKind {
    Paths,
    Refs,
    Body,
    Named,
}

/// The commits the text names that the history does not list.
#[derive(Debug, Clone, Default)]
struct Outside {
    /// On a branch or tag (another branch than the one shown).
    elsewhere: Vec<String>,
    /// The resolved commit is on no branch or tag.
    unreachable: bool,
}

/// Runs one git pass over the graph's tips and stores the rows it listed.
fn run_pass(
    shared: &Shared,
    graph: &GraphReader,
    runner: &GitRunner,
    repo: &Path,
    query: &HistoryQuery,
    kind: PassKind,
) {
    let result = match kind {
        PassKind::Named => named_rows(shared, graph, runner, repo, query),
        PassKind::Refs => ref_rows(shared, graph, runner, repo, query),
        PassKind::Paths | PassKind::Body => {
            pass_rows(graph, runner, repo, query, kind, &shared.cancel)
        }
    };
    if shared.cancel.is_cancelled() {
        return;
    }
    let pass = match kind {
        PassKind::Paths => &shared.paths,
        PassKind::Refs => &shared.refs,
        PassKind::Body => &shared.body,
        PassKind::Named => &shared.named,
    };
    *Shared::lock(pass) = match result {
        Ok(rows) => Pass::Done(rows),
        Err(error) => Pass::Failed(error.to_string()),
    };
    shared.combine();
}

/// The rows of the commits `git log` lists for the pass: those that touched
/// the paths (git's default history simplification, as File history), or
/// whose message contains the text (any case).
fn pass_rows(
    graph: &GraphReader,
    runner: &GitRunner,
    repo: &Path,
    query: &HistoryQuery,
    kind: PassKind,
    cancel: &CancelToken,
) -> Result<Vec<u32>, GitError> {
    let tips = graph.tips();
    if tips.is_empty() {
        return Ok(Vec::new());
    }
    let mut args: Vec<String> = vec!["log".into(), "--format=%H".into(), "--stdin".into()];
    match kind {
        PassKind::Body => {
            args.push("--regexp-ignore-case".into());
            args.push("--fixed-strings".into());
            args.push(format!("--grep={}", query.text.trim()));
        }
        PassKind::Paths => {
            args.push("--".into());
            args.extend(query.paths.iter().map(|path| top_pathspec(path)));
        }
        PassKind::Named | PassKind::Refs => return Ok(Vec::new()),
    }
    let mut input = tips.join("\n");
    input.push('\n');
    let output = runner
        .read(repo)
        .args(&args)
        .stdin(input)
        .cancel_token(cancel)
        .run()?;
    Ok(listed_rows(graph, &output.stdout_text()))
}

/// The rows of the commits the `on:` refs reach (`git rev-list`); a name
/// that is no branch, tag or commit reaches nothing and is kept in
/// `unknown_refs`.
fn ref_rows(
    shared: &Shared,
    graph: &GraphReader,
    runner: &GitRunner,
    repo: &Path,
    query: &HistoryQuery,
) -> Result<Vec<u32>, GitError> {
    let cancel = &shared.cancel;
    let mut revs = Vec::new();
    let mut unknown = Vec::new();
    for name in &query.refs {
        let spec = format!("{name}^{{commit}}");
        let found = runner
            .read(repo)
            .args([
                "rev-parse",
                "--quiet",
                "--verify",
                "--end-of-options",
                &spec,
            ])
            .cancel_token(cancel)
            .run();
        match found {
            Ok(out) => revs.push(out.stdout_text().trim().to_owned()),
            // `--quiet`: 1 for a name that doesn't exist, 128 when git fails.
            Err(error) if error.exit_code == Some(1) => unknown.push(name.clone()),
            Err(error) => return Err(error),
        }
    }
    *Shared::lock(&shared.unknown_refs) = unknown;
    revs.retain(|rev| !rev.is_empty());
    if revs.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = revs.join("\n");
    input.push('\n');
    let output = runner
        .read(repo)
        .args(["rev-list", "--stdin"])
        .stdin(input)
        .cancel_token(cancel)
        .run()?;
    Ok(listed_rows(graph, &output.stdout_text()))
}

/// The rows, ascending, of the commits `listed` names (a hash per line).
fn listed_rows(graph: &GraphReader, listed: &str) -> Vec<u32> {
    let listed: HashSet<Vec<u8>> = listed
        .lines()
        .filter_map(|line| from_hex(line.trim()))
        .collect();
    let index = graph.index();
    (0..index.row_count())
        .filter(|&row| listed.contains(index.hash(row)))
        .filter_map(|row| u32::try_from(row).ok())
        .collect()
}

/// The rows of the commits the text names ([`NamedCommits`]); keeps those
/// the history does not list in `shared.outside` (none with paths or
/// qualifiers, which narrow the rows anyway).
fn named_rows(
    shared: &Shared,
    graph: &GraphReader,
    runner: &GitRunner,
    repo: &Path,
    query: &HistoryQuery,
) -> Result<Vec<u32>, GitError> {
    let cancel = &shared.cancel;
    let named = named_commits(runner, repo, &query.text, cancel)?;
    let oids = named.oids();
    let wanted: HashSet<Vec<u8>> = oids.iter().filter_map(|oid| from_hex(oid)).collect();
    let mut listed: HashSet<Vec<u8>> = HashSet::new();
    let mut rows = Vec::new();
    if !wanted.is_empty() {
        let index = graph.index();
        for row in 0..index.row_count() {
            if wanted.contains(index.hash(row)) {
                listed.insert(index.hash(row).to_vec());
                rows.extend(u32::try_from(row).ok());
            }
        }
    }
    let mut outside = Outside::default();
    if !query.narrows() {
        for oid in &oids {
            if from_hex(oid).is_some_and(|hash| listed.contains(&hash)) {
                continue;
            }
            // A matching branch or tag is on a ref; only the resolved
            // commit may be on none.
            let on_ref = named.ref_tips.contains(oid) || on_a_ref(runner, repo, oid, cancel)?;
            if on_ref {
                outside.elsewhere.push(oid.clone());
            } else {
                outside.unreachable = true;
            }
        }
    }
    *Shared::lock(&shared.outside) = outside;
    Ok(rows)
}

/// A path typed in History as a pathspec from the top of the worktree; one
/// with its own magic (`:(…)`) is kept as typed.
fn top_pathspec(path: &str) -> String {
    let path = path.trim().replace('\\', "/");
    if path.starts_with(':') {
        path
    } else {
        format!(":(top){path}")
    }
}

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Where a new search's versions start: far from every earlier search's, so
/// a version names one state of one search.
fn next_version_base() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 32);
    NEXT.fetch_add(1 << 32, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::LogRecord;
    use std::borrow::Cow;

    fn index(commits: &[(&str, &str, &str, &str)]) -> GraphIndex {
        let mut index = GraphIndex::new();
        let mut parent = String::new();
        for (hash, name, email, subject) in commits {
            let hash = format!("{hash:0<40}");
            index
                .push(&LogRecord {
                    hash: &hash,
                    parents: &parent,
                    author_name: Cow::Borrowed(name),
                    author_email: Cow::Borrowed(email),
                    author_time: 0,
                    subject: Cow::Borrowed(subject),
                    coauthors: Cow::Borrowed(""),
                })
                .expect("valid record");
            parent = hash;
        }
        index
    }

    fn found(index: &GraphIndex, query: &str) -> Vec<u32> {
        let mut out = Vec::new();
        if let Some(mut matcher) = CommitMatcher::new(query) {
            matcher.scan(index, 0..usize::MAX, &mut out);
        }
        out
    }

    #[test]
    fn the_overview_places_matches_in_buckets() {
        assert_eq!(match_overview(&[0, 5, 99], 100, 10), {
            let mut out = vec![0; 10];
            out[0] = 1;
            out[9] = 1;
            out
        });
        assert_eq!(match_overview(&[1], 4, 8), vec![0, 0, 1, 1, 0, 0, 0, 0]);
        assert_eq!(
            match_overview(&[3, 50], 10, 5),
            vec![0, 1, 0, 0, 0],
            "rows past the end"
        );
        assert_eq!(match_overview(&[1], 0, 4), vec![0; 4]);
        assert!(match_overview(&[1], 10, 0).is_empty());
    }

    #[test]
    fn matches_co_authors_by_name_and_email() {
        let mut index = GraphIndex::new();
        for (hash, coauthors) in [("aa", "Grace Hopper <grace@navy.mil>"), ("bb", "")] {
            index
                .push(&LogRecord {
                    hash: &format!("{hash:0<40}"),
                    parents: "",
                    author_name: Cow::Borrowed("Ada"),
                    author_email: Cow::Borrowed("ada@example.com"),
                    author_time: 0,
                    subject: Cow::Borrowed("work"),
                    coauthors: Cow::Borrowed(coauthors),
                })
                .expect("valid record");
        }
        assert_eq!(found(&index, "hopper"), [0]);
        assert_eq!(found(&index, "NAVY"), [0]);
        assert_eq!(found(&index, "ada"), [0, 1]);
    }

    #[test]
    fn matches_subject_author_and_hash_prefix() {
        let index = index(&[
            ("ab12", "Ada Lovelace", "ada@example.com", "Fix the Parser"),
            ("cd34", "Grace", "grace@navy.mil", "Add cafe menu"),
            (
                "ef56",
                "Ada Lovelace",
                "ada@example.com",
                "Résumé: ÉTÉ notes",
            ),
            ("ab99", "Linus", "linus@kernel.org", "Merge branch 'dead'"),
        ]);
        assert_eq!(found(&index, "  parser "), [0]);
        assert_eq!(found(&index, "ADA"), [0, 2]);
        assert_eq!(found(&index, "navy.mil"), [1]);
        assert_eq!(found(&index, "été"), [2]);
        // Four or more hex digits also match hash prefixes ("cafe" and
        // "dead" are words in subjects too).
        assert_eq!(found(&index, "ab12"), [0]);
        assert_eq!(found(&index, "AB9"), Vec::<u32>::new());
        assert_eq!(found(&index, "cafe"), [1]);
        assert_eq!(found(&index, "dead"), [3]);
        assert_eq!(found(&index, "ab990000"), [3]);
        assert!(CommitMatcher::new("   ").is_none());
    }

    #[test]
    fn short_hex_queries_match_hashes_on_their_own() {
        assert_eq!(HashQuery::of("a1f"), HashQuery::ShortPrefix);
        assert_eq!(HashQuery::of("7"), HashQuery::ShortPrefix);
        assert_eq!(HashQuery::of("cafe"), HashQuery::Prefix);
        assert_eq!(HashQuery::of("fix"), HashQuery::No);
        assert_eq!(HashQuery::of(""), HashQuery::No);

        let index = index(&[
            ("ab12", "Ada", "ada@example.com", "Fix the parser"),
            ("cd34", "Grace", "grace@navy.mil", "Add cafe menu"),
            ("ab99", "Linus", "linus@kernel.org", "Merge"),
        ]);
        let short = |query: &str| {
            let mut out = Vec::new();
            let matcher = CommitMatcher::new(query).expect("a query");
            matcher.scan_short_hashes(&index, 0..usize::MAX, &mut out);
            (matcher.is_short_hash(), out)
        };
        // `scan` leaves them out; `scan_short_hashes` finds them.
        assert_eq!(found(&index, "ab"), Vec::<u32>::new());
        assert_eq!(short("AB"), (true, vec![0, 2]));
        assert_eq!(short("cd3"), (true, vec![1]));
        assert_eq!(short("add"), (true, Vec::new()));
        assert_eq!(found(&index, "add"), [1]);
        assert_eq!(short("ab12"), (false, Vec::new()), "4+ digits: `scan`");
        assert_eq!(short("parser"), (false, Vec::new()));
    }

    #[test]
    fn commit_links_name_their_hash() {
        let hash = "3f2a91c0d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9";
        for link in [
            format!("https://github.com/o/r/commit/{hash}"),
            format!("https://github.com/o/r/pull/12/commits/{hash}?w=1"),
            format!("https://gitlab.com/g/sub/r/-/commit/{hash}#note"),
            format!("https://bitbucket.org/o/r/commits/{hash}"),
            format!("https://dev.azure.com/o/p/_git/r/commit/{hash}?refName=main"),
            format!("http://gitea.local/o/r/commit/{hash}"),
        ] {
            assert_eq!(commit_link_hash(&format!(" {link} ")), Some(hash), "{link}");
        }
        assert_eq!(
            commit_link_hash("https://github.com/o/r/commit/3f2a91c"),
            Some("3f2a91c")
        );
        for text in [
            "3f2a91c",
            "https://github.com/o/r/commit/3f2a",
            "https://github.com/o/r/commits/main",
            "https://github.com/o/r/blob/3f2a91c/a.txt",
            "ftp://host/commit/3f2a91c0",
        ] {
            assert_eq!(commit_link_hash(text), None, "{text}");
        }
        assert!(revision_like("HEAD~3") && revision_like("main@{1}"));
        assert!(!revision_like("--all") && !revision_like("two words") && !revision_like(""));
    }

    #[test]
    fn hash_prefixes_compare_nibbles() {
        let hash = [0xab, 0xc0];
        assert!(hash_starts_with(&hash, &[0xa, 0xb, 0xc]));
        assert!(!hash_starts_with(&hash, &[0xa, 0xc]));
        assert!(!hash_starts_with(&hash, &[0xa, 0xb, 0xc, 0x0, 0x0]));
        assert!(contains_folded("Hello World", "lo w"));
        assert!(!contains_folded("Hi", "hello"));
        assert!(contains_folded("Hi", ""));
    }
}
