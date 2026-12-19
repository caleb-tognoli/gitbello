//! History's search qualifiers (docs/HISTORY.md, Search): the chips beside
//! the free text, written `key:value` — `author:`, `since:`, `until:`, `on:`,
//! `merges:`, `path:` and `-path:` (a path left out). [`HistoryFilter::parse`] reads one, [`split_text`]
//! the known ones out of pasted text, [`HistoryQuery::with_filters`] turns
//! them into a query, and [`filter_completions`] offers keys and values for
//! what is typed.
//!
//! Chips of one kind widen each other (two authors: either), chips of
//! different kinds narrow (an author and a date: both).

use super::index::GraphIndex;
use super::search::{contains_folded, HistoryQuery};
use crate::activity::{date_start, week_start, DAY, WEEK};
use crate::repo::{Ref, RefKind};

/// The qualifiers' keys, in the order the kinds menu and the completion
/// list show them.
pub const FILTER_KEYS: [&str; 7] = ["author", "since", "until", "on", "merges", "path", "-path"];

/// The keys Search's field reads: paths in and paths left out.
pub const PATH_KEYS: [&str; 2] = ["path", "-path"];

/// The date values the completion list offers for `since:` and `until:`.
pub const DATE_PRESETS: [&str; 6] = ["today", "yesterday", "week", "2w", "month", "year"];

/// The values of `merges:`.
pub const MERGES_VALUES: [&str; 2] = ["only", "none"];

/// A date a `since:` or `until:` chip names, read against the local day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateSpec {
    Today,
    Yesterday,
    /// The week holding today (from Monday).
    ThisWeek,
    ThisMonth,
    ThisYear,
    /// `count` days, weeks, months (30 days) or years (365 days) back from
    /// now; `unit` is `d`, `w`, `m` or `y`.
    Ago {
        count: u32,
        unit: u8,
    },
    /// A civil date (`2026-03-01`).
    Date {
        year: i32,
        month: u32,
        day: u32,
    },
}

impl DateSpec {
    /// `today`, `yesterday`, `week`, `month`, `year`, a span (`3d`, `2w`,
    /// `6m`, `1y`) or a date (`2026-03-01`); any case.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        match value.as_str() {
            "today" => return Some(Self::Today),
            "yesterday" => return Some(Self::Yesterday),
            "week" => return Some(Self::ThisWeek),
            "month" => return Some(Self::ThisMonth),
            "year" => return Some(Self::ThisYear),
            _ => {}
        }
        let (digits, unit) = value.split_at(value.len().saturating_sub(1));
        if matches!(unit, "d" | "w" | "m" | "y")
            && !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
        {
            let count = digits.parse::<u32>().ok().filter(|&c| c <= 100_000)?;
            return Some(Self::Ago {
                count,
                unit: unit.as_bytes()[0],
            });
        }
        let mut parts = value.split('-');
        let (Some(year), Some(month), Some(day), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let digits = |s: &str, len: std::ops::RangeInclusive<usize>| {
            len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
        };
        if !digits(year, 4..=4) || !digits(month, 1..=2) || !digits(day, 1..=2) {
            return None;
        }
        let (year, month, day) = (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
        date_start(i64::from(year), month, day, 0)?;
        Some(Self::Date { year, month, day })
    }

    /// The value as written back into a chip (`week`, `2w`, `2026-03-01`).
    pub fn value(&self) -> String {
        match self {
            Self::Today => "today".into(),
            Self::Yesterday => "yesterday".into(),
            Self::ThisWeek => "week".into(),
            Self::ThisMonth => "month".into(),
            Self::ThisYear => "year".into(),
            Self::Ago { count, unit } => format!("{count}{}", char::from(*unit)),
            Self::Date { year, month, day } => format!("{year:04}-{month:02}-{day:02}"),
        }
    }

    /// The span the date names, as Unix seconds `start..end`, at `now` in
    /// a local time `offset` seconds east of UTC. A span back from now
    /// (`2w`) is the instant then, `start == end`.
    pub fn span(&self, now: i64, offset: i64) -> (i64, i64) {
        let today = (now + offset).div_euclid(DAY) * DAY - offset;
        match *self {
            Self::Today => (today, today + DAY),
            Self::Yesterday => (today - DAY, today),
            Self::ThisWeek => {
                let start = week_start(now, offset);
                (start, start + WEEK)
            }
            Self::ThisMonth => {
                let (year, month, _) = civil_from_days((now + offset).div_euclid(DAY));
                let next = if month == 12 {
                    (year + 1, 1)
                } else {
                    (year, month + 1)
                };
                (
                    date_start(year, month, 1, offset).unwrap_or(today),
                    date_start(next.0, next.1, 1, offset).unwrap_or(today + DAY),
                )
            }
            Self::ThisYear => {
                let (year, _, _) = civil_from_days((now + offset).div_euclid(DAY));
                (
                    date_start(year, 1, 1, offset).unwrap_or(today),
                    date_start(year + 1, 1, 1, offset).unwrap_or(today + DAY),
                )
            }
            Self::Ago { count, unit } => {
                let days = match unit {
                    b'w' => 7,
                    b'm' => 30,
                    b'y' => 365,
                    _ => 1,
                };
                let at = now - i64::from(count) * days * DAY;
                (at, at)
            }
            Self::Date { year, month, day } => {
                let start = date_start(i64::from(year), month, day, offset).unwrap_or(today);
                (start, start + DAY)
            }
        }
    }
}

/// `(year, month, day)` of a day counted from 1970-01-01 (H. Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

/// One qualifier chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryFilter {
    /// Author or co-author name or email containing the text (any case).
    Author(String),
    /// Authored at or after the date's start.
    Since(DateSpec),
    /// Authored before the date's end (before the instant for a span).
    Until(DateSpec),
    /// Reachable from this branch or tag.
    On(String),
    /// Only merges (`true`) or no merges (`false`).
    Merges(bool),
    /// Touched this path (from the top of the worktree; globs allowed).
    Path(String),
    /// Leaves this path out (`-path:`): as git reads an excluding pathspec.
    NotPath(String),
}

impl HistoryFilter {
    /// Reads `key:value` (key in any case; the value trimmed, quotes around
    /// it dropped). `None` for an unknown key, an empty or invalid value.
    pub fn parse(token: &str) -> Option<Self> {
        let (key, value) = token.split_once(':')?;
        let key = key.trim().to_ascii_lowercase();
        let value = unquote(value.trim());
        if value.is_empty() {
            return None;
        }
        match key.as_str() {
            "author" => Some(Self::Author(value.to_owned())),
            "since" => DateSpec::parse(value).map(Self::Since),
            "until" => DateSpec::parse(value).map(Self::Until),
            "on" => ref_like(value).then(|| Self::On(value.to_owned())),
            "merges" => match value.to_ascii_lowercase().as_str() {
                "only" | "yes" => Some(Self::Merges(true)),
                "none" | "no" => Some(Self::Merges(false)),
                _ => None,
            },
            "path" => Some(Self::Path(value.replace('\\', "/"))),
            "-path" => Some(Self::NotPath(value.replace('\\', "/"))),
            _ => None,
        }
    }

    pub fn key(&self) -> &'static str {
        match self {
            Self::Author(_) => "author",
            Self::Since(_) => "since",
            Self::Until(_) => "until",
            Self::On(_) => "on",
            Self::Merges(_) => "merges",
            Self::Path(_) => "path",
            Self::NotPath(_) => "-path",
        }
    }

    /// The value as the chip shows it (`week` for This week, `only`).
    pub fn value(&self) -> String {
        match self {
            Self::Author(text) | Self::On(text) | Self::Path(text) | Self::NotPath(text) => {
                text.clone()
            }
            Self::Since(date) | Self::Until(date) => date.value(),
            Self::Merges(only) => MERGES_VALUES[usize::from(!only)].into(),
        }
    }

    /// `key:value`, which [`HistoryFilter::parse`] reads back.
    pub fn token(&self) -> String {
        format!("{}:{}", self.key(), self.value())
    }
}

/// `value` without one pair of double quotes around it.
fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
        .trim()
}

/// Whether `value` can name a branch or tag: one word that is not an option.
fn ref_like(value: &str) -> bool {
    !value.starts_with('-') && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The known qualifiers in `text` (each a key at a word start, its value up
/// to the next space or in double quotes) and the text left, its words
/// joined by single spaces. `fix: crash` keeps its text (no such key);
/// `since:soon` too (no such date).
pub fn split_text(text: &str) -> (Vec<HistoryFilter>, String) {
    split_text_keys(text, &FILTER_KEYS)
}

/// [`split_text`] reading only the qualifiers of `keys` (Search's field:
/// [`PATH_KEYS`]); the others stay in the text.
pub fn split_text_keys(text: &str, keys: &[&str]) -> (Vec<HistoryFilter>, String) {
    let mut filters = Vec::new();
    let mut rest: Vec<&str> = Vec::new();
    let mut at = text;
    loop {
        at = at.trim_start();
        if at.is_empty() {
            break;
        }
        let word_end = at.find(char::is_whitespace).unwrap_or(at.len());
        let colon = at[..word_end].find(':');
        let known = colon.is_some_and(|c| keys.contains(&at[..c].to_ascii_lowercase().as_str()));
        if let (true, Some(colon)) = (known, colon) {
            let after = &at[colon + 1..];
            let end = if let Some(quoted) = after.strip_prefix('"') {
                quoted.find('"').map_or(after.len(), |q| q + 2)
            } else {
                after.find(char::is_whitespace).unwrap_or(after.len())
            };
            let token = &at[..colon + 1 + end];
            if let Some(filter) = HistoryFilter::parse(token) {
                filters.push(filter);
                at = &at[token.len()..];
                continue;
            }
        }
        rest.push(&at[..word_end]);
        at = &at[word_end..];
    }
    (filters, rest.join(" "))
}

impl HistoryQuery {
    /// The query for `text` and `filters`, dates read at `now` (Unix
    /// seconds) in a local time `offset` seconds east of UTC.
    pub fn with_filters(text: &str, filters: &[HistoryFilter], now: i64, offset: i64) -> Self {
        let mut query = Self::text(text);
        // Seen: [no merges, only merges].
        let mut merges = [false; 2];
        for filter in filters {
            match filter {
                HistoryFilter::Author(author) => {
                    let author = author.to_lowercase();
                    if !query.authors.contains(&author) {
                        query.authors.push(author);
                    }
                }
                HistoryFilter::Since(date) => {
                    let start = date.span(now, offset).0;
                    query.since = Some(query.since.map_or(start, |s| s.min(start)));
                }
                HistoryFilter::Until(date) => {
                    let end = date.span(now, offset).1;
                    query.until = Some(query.until.map_or(end, |u| u.max(end)));
                }
                HistoryFilter::On(name) => {
                    if !query.refs.contains(name) {
                        query.refs.push(name.clone());
                    }
                }
                HistoryFilter::Merges(only) => merges[usize::from(*only)] = true,
                HistoryFilter::Path(path) => {
                    if !query.paths.contains(path) {
                        query.paths.push(path.clone());
                    }
                }
                HistoryFilter::NotPath(path) => {
                    let spec = exclude_pathspec(path);
                    if !query.paths.contains(&spec) {
                        query.paths.push(spec);
                    }
                }
            }
        }
        // Both chips widen to every commit, as if neither were there.
        query.merges = match merges {
            [false, true] => Some(true),
            [true, false] => Some(false),
            _ => None,
        };
        query
    }
}

/// `path` as a pathspec git reads as left out, from the top of the worktree.
pub fn exclude_pathspec(path: &str) -> String {
    format!(":(top,exclude){}", path.trim().replace('\\', "/"))
}

/// One row of the completion list under History's field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterCompletion {
    /// What a pick adds: `key:` alone for a key (the field then waits for
    /// its value), `key:value` for a chip.
    pub token: String,
    /// The qualifier's key.
    pub key: &'static str,
    /// The value ("" for a key).
    pub value: String,
    /// A quieter detail: an author's email, how many commits.
    pub detail: String,
    /// What an `on:` value names: `branch`, `tag` or `remote` ("" for the
    /// other keys).
    pub kind: &'static str,
}

impl FilterCompletion {
    fn key(key: &'static str) -> Self {
        Self {
            token: format!("{key}:"),
            key,
            value: String::new(),
            detail: String::new(),
            kind: "",
        }
    }

    fn value(key: &'static str, value: &str, detail: String) -> Self {
        Self {
            token: format!("{key}:{value}"),
            key,
            value: value.to_owned(),
            detail,
            kind: "",
        }
    }
}

/// What the completion list reads: the loaded commits, the refs and the
/// tracked paths' completions.
pub struct CompletionSource<'a> {
    pub index: Option<&'a GraphIndex>,
    pub refs: &'a [Ref],
    /// The tracked paths completing a text (History's path completion).
    pub paths: &'a dyn Fn(&str, usize) -> Vec<String>,
}

/// At most `limit` completions for `typed`, the word being typed in
/// History's or Search's field, among the qualifiers of `keys`
/// ([`FILTER_KEYS`], [`PATH_KEYS`]): with a known key (`author:ma`), its
/// values; otherwise the keys it starts, then the tracked paths it
/// completes (`path:` chips).
pub fn filter_completions(
    typed: &str,
    keys: &[&'static str],
    source: &CompletionSource<'_>,
    limit: usize,
) -> Vec<FilterCompletion> {
    let typed = typed.trim_start();
    if let Some((key, value)) = typed.split_once(':') {
        let lower = key.to_ascii_lowercase();
        if let Some(&key) = keys.iter().find(|k| **k == lower) {
            let mut out = value_completions(key, unquote(value.trim()), source, limit);
            out.truncate(limit);
            return out;
        }
    }
    let mut out = Vec::new();
    if !typed.is_empty() {
        let lower = typed.to_ascii_lowercase();
        out.extend(
            keys.iter()
                .filter(|key| key.starts_with(&lower) && **key != "path")
                .map(|&key| FilterCompletion::key(key)),
        );
    }
    let room = limit.saturating_sub(out.len());
    if !typed.is_empty() && room > 0 {
        out.extend(
            (source.paths)(typed, room)
                .iter()
                .map(|path| FilterCompletion::value("path", path, String::new())),
        );
    }
    out.truncate(limit);
    out
}

fn value_completions(
    key: &'static str,
    value: &str,
    source: &CompletionSource<'_>,
    limit: usize,
) -> Vec<FilterCompletion> {
    let lower = value.to_lowercase();
    match key {
        "author" => author_completions(source.index, &lower, limit),
        "on" => ref_completions(source.refs, &lower, limit),
        "since" | "until" => {
            let mut out: Vec<FilterCompletion> = Vec::new();
            if let Some(date) = DateSpec::parse(value) {
                if !DATE_PRESETS.contains(&date.value().as_str()) {
                    out.push(FilterCompletion::value(key, &date.value(), String::new()));
                }
            }
            out.extend(
                DATE_PRESETS
                    .iter()
                    .filter(|preset| preset.starts_with(&lower))
                    .map(|preset| FilterCompletion::value(key, preset, String::new())),
            );
            out
        }
        "merges" => MERGES_VALUES
            .iter()
            .filter(|v| v.starts_with(&lower))
            .map(|v| FilterCompletion::value(key, v, String::new()))
            .collect(),
        _ if value.is_empty() => Vec::new(),
        _ => (source.paths)(value, limit)
            .iter()
            .map(|path| FilterCompletion::value(key, path, String::new()))
            .collect(),
    }
}

/// The people (authors and co-authors) whose name or email contains
/// `needle`, by name, most commits first; the detail is their most used
/// email.
fn author_completions(
    index: Option<&GraphIndex>,
    needle: &str,
    limit: usize,
) -> Vec<FilterCompletion> {
    let Some(index) = index else {
        return Vec::new();
    };
    let counts = index.identity_commit_counts();
    // Per name: (commits, most used email and its count).
    let mut people: Vec<(&str, u32, &str, u32)> = Vec::new();
    let mut by_name: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (id, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let (name, email) = index.identity(u32::try_from(id).unwrap_or(u32::MAX));
        if !contains_folded(name, needle) && !contains_folded(email, needle) {
            continue;
        }
        let shown = if name.is_empty() { email } else { name };
        match by_name.get(shown) {
            Some(&at) => {
                let person = &mut people[at];
                person.1 += count;
                if count > person.3 {
                    (person.2, person.3) = (email, count);
                }
            }
            None => {
                by_name.insert(shown, people.len());
                people.push((shown, count, email, count));
            }
        }
    }
    people.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    people
        .into_iter()
        .take(limit)
        .map(|(name, _, email, _)| {
            let detail = if email == name {
                String::new()
            } else {
                email.to_owned()
            };
            FilterCompletion::value("author", name, detail)
        })
        .collect()
}

/// Branches and tags whose short name contains `needle`: the current
/// branch, the local branches, the tags (newest first), the remote
/// branches.
fn ref_completions(refs: &[Ref], needle: &str, limit: usize) -> Vec<FilterCompletion> {
    let rank = |r: &Ref| match r.kind {
        _ if r.is_head => Some(0),
        RefKind::Branch => Some(1),
        RefKind::Tag => Some(2),
        RefKind::RemoteBranch { .. } if r.symref_target.is_none() => Some(3),
        _ => None,
    };
    let mut found: Vec<(u8, i64, &str)> = refs
        .iter()
        .filter(|r| contains_folded(&r.short_name, needle))
        .filter_map(|r| Some((rank(r)?, r.committed_at.unwrap_or(0), r.short_name.as_str())))
        .collect();
    found.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| {
                if a.0 == 2 {
                    b.1.cmp(&a.1)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| a.2.cmp(b.2))
    });
    found.dedup_by(|a, b| a.2 == b.2);
    found
        .into_iter()
        .take(limit)
        .map(|(rank, _, name)| FilterCompletion {
            kind: match rank {
                2 => "tag",
                3 => "remote",
                _ => "branch",
            },
            ..FilterCompletion::value("on", name, String::new())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_765_454_400; // 2025-12-11 12:00 UTC, a Thursday.

    #[test]
    fn parses_each_key_and_writes_it_back() {
        for (token, back) in [
            ("author:Max Rossi", "author:Max Rossi"),
            ("AUTHOR: \"Max\" ", "author:Max"),
            ("since:2W", "since:2w"),
            ("until:2026-3-1", "until:2026-03-01"),
            ("since:week", "since:week"),
            ("on:origin/main", "on:origin/main"),
            ("merges:only", "merges:only"),
            ("merges:no", "merges:none"),
            ("path:src\\audio/", "path:src/audio/"),
            ("-PATH:tests/", "-path:tests/"),
        ] {
            let filter = HistoryFilter::parse(token).unwrap_or_else(|| panic!("{token}"));
            assert_eq!(filter.token(), back, "{token}");
            assert_eq!(HistoryFilter::parse(&filter.token()), Some(filter));
        }
        for token in [
            "fix: crash",
            "author:",
            "author:  ",
            "since:soon",
            "since:2026-02-30",
            "until:12x",
            "on:two words",
            "on:--all",
            "merges:maybe",
            "plain",
        ] {
            assert_eq!(HistoryFilter::parse(token), None, "{token}");
        }
    }

    #[test]
    fn splits_known_keys_out_of_text() {
        let (filters, rest) = split_text("author:max  fix: crash since:2w on:\"main\" since:soon");
        assert_eq!(
            filters.iter().map(HistoryFilter::token).collect::<Vec<_>>(),
            ["author:max", "since:2w", "on:main"]
        );
        assert_eq!(rest, "fix: crash since:soon");
        let (filters, rest) = split_text("author:\"Max Rossi\" crash");
        assert_eq!(filters, [HistoryFilter::Author("Max Rossi".into())]);
        assert_eq!(rest, "crash");
        assert_eq!(split_text("  "), (Vec::new(), String::new()));
        // Search's field reads paths alone: the rest is what it searches.
        let (filters, rest) = split_text_keys("author:max seen -path:tests/ path:src/", &PATH_KEYS);
        assert_eq!(
            filters,
            [
                HistoryFilter::NotPath("tests/".into()),
                HistoryFilter::Path("src/".into())
            ]
        );
        assert_eq!(rest, "author:max seen");
    }

    #[test]
    fn dates_name_local_spans() {
        let offset = 3600; // UTC+1: 13:00 local.
        let today = date_start(2025, 12, 11, offset).expect("a date");
        assert_eq!(DateSpec::Today.span(NOW, offset), (today, today + DAY));
        assert_eq!(DateSpec::Yesterday.span(NOW, offset), (today - DAY, today));
        let monday = date_start(2025, 12, 8, offset).expect("a date");
        assert_eq!(
            DateSpec::ThisWeek.span(NOW, offset),
            (monday, monday + WEEK)
        );
        assert_eq!(
            DateSpec::ThisMonth.span(NOW, offset),
            (
                date_start(2025, 12, 1, offset).expect("a date"),
                date_start(2026, 1, 1, offset).expect("a date")
            )
        );
        assert_eq!(
            DateSpec::ThisYear.span(NOW, offset).0,
            date_start(2025, 1, 1, offset).expect("a date")
        );
        let two_weeks = NOW - 14 * DAY;
        assert_eq!(
            DateSpec::parse("2w").map(|d| d.span(NOW, offset)),
            Some((two_weeks, two_weeks))
        );
        assert_eq!(
            DateSpec::parse("1m").map(|d| d.span(NOW, 0).0),
            Some(NOW - 30 * DAY)
        );
        let march = date_start(2026, 3, 1, offset).expect("a date");
        assert_eq!(
            DateSpec::parse("2026-03-01").map(|d| d.span(NOW, offset)),
            Some((march, march + DAY))
        );
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(20_513), (2026, 3, 1));
    }

    #[test]
    fn filters_make_a_query() {
        let filters: Vec<HistoryFilter> = [
            "author:Max",
            "author:ada",
            "since:2w",
            "since:3d",
            "until:2w",
            "on:main",
            "path:src/",
            "-path:src/gen/",
        ]
        .iter()
        .filter_map(|t| HistoryFilter::parse(t))
        .collect();
        let query = HistoryQuery::with_filters("crash", &filters, NOW, 0);
        assert_eq!(query.text, "crash");
        assert_eq!(query.authors, ["max", "ada"]);
        assert_eq!(query.since, Some(NOW - 14 * DAY), "the earlier since");
        assert_eq!(query.until, Some(NOW - 14 * DAY));
        assert_eq!(query.refs, ["main"]);
        assert_eq!(query.paths, ["src/", ":(top,exclude)src/gen/"]);
        assert_eq!(query.merges, None);
        let both = [
            HistoryFilter::Merges(true),
            HistoryFilter::Merges(false),
            HistoryFilter::Merges(true),
        ];
        assert_eq!(HistoryQuery::with_filters("", &both, NOW, 0).merges, None);
        let only = HistoryQuery::with_filters("", &[HistoryFilter::Merges(true)], NOW, 0);
        assert_eq!(only.merges, Some(true));
        assert!(!only.is_empty());
    }

    #[test]
    fn completes_keys_then_paths() {
        let paths = |typed: &str, limit: usize| -> Vec<String> {
            ["src/audio/", "src/auth.rs"]
                .iter()
                .filter(|p| p.contains(typed))
                .take(limit)
                .map(|p| (*p).to_owned())
                .collect()
        };
        let source = CompletionSource {
            index: None,
            refs: &[],
            paths: &paths,
        };
        let tokens = |typed: &str| {
            filter_completions(typed, &FILTER_KEYS, &source, 8)
                .into_iter()
                .map(|c| c.token)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            tokens("au"),
            ["author:", "path:src/audio/", "path:src/auth.rs"]
        );
        assert_eq!(
            tokens("s"),
            ["since:", "path:src/audio/", "path:src/auth.rs"]
        );
        assert_eq!(tokens(""), Vec::<String>::new());
        assert_eq!(
            tokens("since:"),
            [
                "since:today",
                "since:yesterday",
                "since:week",
                "since:2w",
                "since:month",
                "since:year"
            ]
        );
        assert_eq!(tokens("until:3d"), ["until:3d"]);
        assert_eq!(tokens("until:y"), ["until:yesterday", "until:year"]);
        assert_eq!(tokens("merges:"), ["merges:only", "merges:none"]);
        assert_eq!(tokens("path:auth"), ["path:src/auth.rs"]);
        assert_eq!(tokens("fix: a"), Vec::<String>::new());
        assert_eq!(tokens("-"), ["-path:"]);
        assert_eq!(tokens("-path:auth"), ["-path:src/auth.rs"]);
        // Search's keys: paths alone.
        let search = |typed: &str| {
            filter_completions(typed, &PATH_KEYS, &source, 8)
                .into_iter()
                .map(|c| c.token)
                .collect::<Vec<_>>()
        };
        assert_eq!(search("au"), ["path:src/audio/", "path:src/auth.rs"]);
        assert_eq!(search("author:"), Vec::<String>::new());
        assert_eq!(search("-p"), ["-path:"]);
    }
}
