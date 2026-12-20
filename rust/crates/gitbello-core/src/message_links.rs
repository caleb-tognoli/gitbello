//! Links in a commit message: web addresses, issue and pull (merge)
//! request references (`#12`, `!12`, `owner/repo#12`) on the repository's
//! host, and commit hashes that name a commit of the repository.
//!
//! The details find hash candidates with [`hash_candidates`] while the
//! commit loads (a job resolves them through git), then [`find_links`]
//! marks the links in whatever text they show, with offsets in characters
//! (Godot's strings index by code point).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::web_links::{WebHost, WebRepo};

/// More hash candidates than this in one message are not resolved.
pub const MAX_HASH_CANDIDATES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A web address, opened as written.
    Url,
    /// An issue or a pull (merge) request on the repository's host.
    Issue,
    /// A commit of the repository: `target` is its full hash.
    Commit,
}

impl LinkKind {
    pub fn id(self) -> &'static str {
        match self {
            LinkKind::Url => "url",
            LinkKind::Issue => "issue",
            LinkKind::Commit => "commit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageLink {
    /// Where the link is, in characters.
    pub start: usize,
    pub end: usize,
    pub kind: LinkKind,
    /// The address to open, or the commit's full hash.
    pub target: String,
}

static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bhttps?://[^\s<>\x22`]+").expect("url pattern"));

/// `owner/repo#12` and `group/sub/repo!12` (the slash-separated path is
/// checked against the host afterwards).
static QUALIFIED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^\w./-])([A-Za-z0-9][\w.-]*(?:/[\w.-]+)+)([#!])([0-9]+)\b")
        .expect("qualified pattern")
});

static LOCAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^\w&/#!])([#!])([0-9]+)\b").expect("local pattern"));

static HASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9a-fA-F]{7,40}\b").expect("hash pattern"));

/// The tokens of `text` that could be commit hashes (7 to 40 hex digits on
/// their own, outside web addresses), lowercased, each once, in order, at
/// most [`MAX_HASH_CANDIDATES`].
pub fn hash_candidates(text: &str) -> Vec<String> {
    let urls = url_ranges(text);
    let mut out: Vec<String> = Vec::new();
    for m in HASH.find_iter(text) {
        if overlaps(&urls, &m.range()) || !hash_bounded(text, m.range()) {
            continue;
        }
        let token = m.as_str().to_ascii_lowercase();
        if !out.contains(&token) {
            out.push(token);
            if out.len() == MAX_HASH_CANDIDATES {
                break;
            }
        }
    }
    out
}

/// The links in `text`: web addresses, references to issues and requests
/// on `web`'s host (none without one) and the hashes `commits` resolves
/// (lowercased candidate → full hash), in order, none overlapping.
pub fn find_links(
    text: &str,
    web: Option<&WebRepo>,
    commits: &HashMap<String, String>,
) -> Vec<MessageLink> {
    let mut found: Vec<(Range<usize>, LinkKind, String)> = Vec::new();
    for range in url_ranges(text) {
        let target = text[range.clone()].to_owned();
        found.push((range, LinkKind::Url, target));
    }
    if let Some(web) = web {
        for caps in QUALIFIED.captures_iter(text) {
            let (Some(path), Some(sign), Some(number)) = (caps.get(1), caps.get(2), caps.get(3))
            else {
                continue;
            };
            let range = path.start()..number.end();
            if overlaps_found(&found, &range) {
                continue;
            }
            let Some(repo) = sibling(web, path.as_str()) else {
                continue;
            };
            if let Some(url) = reference_url(&repo, sign.as_str(), number.as_str()) {
                found.push((range, LinkKind::Issue, url));
            }
        }
        for caps in LOCAL.captures_iter(text) {
            let (Some(sign), Some(number)) = (caps.get(1), caps.get(2)) else {
                continue;
            };
            let range = sign.start()..number.end();
            if overlaps_found(&found, &range) {
                continue;
            }
            if let Some(url) = reference_url(web, sign.as_str(), number.as_str()) {
                found.push((range, LinkKind::Issue, url));
            }
        }
    }
    if !commits.is_empty() {
        for m in HASH.find_iter(text) {
            let range = m.range();
            if overlaps_found(&found, &range) || !hash_bounded(text, range.clone()) {
                continue;
            }
            if let Some(oid) = commits.get(&m.as_str().to_ascii_lowercase()) {
                found.push((range, LinkKind::Commit, oid.clone()));
            }
        }
    }
    found.sort_by_key(|(range, _, _)| range.start);
    found
        .into_iter()
        .map(|(range, kind, target)| MessageLink {
            start: text[..range.start].chars().count(),
            end: text[..range.end].chars().count(),
            kind,
            target,
        })
        .collect()
}

/// The web addresses in `text`, without the punctuation that ends a
/// sentence or closes brackets the address did not open.
fn url_ranges(text: &str) -> Vec<Range<usize>> {
    URL.find_iter(text)
        .filter_map(|m| {
            let end = m.start() + trim_url(m.as_str()).len();
            // Only a scheme left (`https://.`) is no address.
            let (_, rest) = text[m.start()..end].split_once("://")?;
            (!rest.is_empty()).then_some(m.start()..end)
        })
        .collect()
}

fn trim_url(url: &str) -> &str {
    let mut url = url;
    loop {
        let Some(last) = url.chars().last() else {
            return url;
        };
        let closes = |open: char| url.matches(open).count() < url.matches(last).count();
        let drop = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_' => true,
            ')' => closes('('),
            ']' => closes('['),
            '}' => closes('{'),
            _ => false,
        };
        if !drop {
            return url;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
}

/// A hex token is a hash only between characters that are not path,
/// name or reference glue (`a/1234567`, `#1234567`, `x-1234567`,
/// `1234567.txt`).
fn hash_bounded(text: &str, range: Range<usize>) -> bool {
    let glue = |c: Option<char>| matches!(c, Some('/' | '#' | '!' | '-' | '_' | '@' | '=' | '\\'));
    let before = text[..range.start].chars().last();
    let mut after = text[range.end..].chars();
    let next = after.next();
    let extension = next == Some('.') && after.next().is_some_and(char::is_alphanumeric);
    !glue(before) && !glue(next) && !extension
}

fn overlaps(ranges: &[Range<usize>], range: &Range<usize>) -> bool {
    ranges
        .iter()
        .any(|r| r.start < range.end && range.start < r.end)
}

fn overlaps_found(found: &[(Range<usize>, LinkKind, String)], range: &Range<usize>) -> bool {
    found
        .iter()
        .any(|(r, _, _)| r.start < range.end && range.start < r.end)
}

/// The repository `path` (`owner/repo`, GitLab's `group/sub/repo`) on the
/// server of `web`.
fn sibling(web: &WebRepo, path: &str) -> Option<WebRepo> {
    let segments = path.split('/').count();
    let fits = match web.host {
        WebHost::GitLab => segments >= 2,
        WebHost::AzureDevOps => false,
        _ => segments == 2,
    };
    if !fits
        || path
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return None;
    }
    let (scheme, rest) = web.base.split_once("://")?;
    let server = rest.split('/').next()?;
    Some(WebRepo {
        host: web.host,
        base: format!("{scheme}://{server}/{path}"),
    })
}

/// The page of issue or request `number` (`sign` `#` or `!`) on `web`'s
/// host, `None` where the host gives that sign no meaning.
fn reference_url(web: &WebRepo, sign: &str, number: &str) -> Option<String> {
    let number = number.trim_start_matches('0');
    if number.is_empty() || number.len() > 9 {
        return None;
    }
    let base = &web.base;
    Some(match (web.host, sign) {
        (WebHost::GitHub | WebHost::Codeberg | WebHost::Gitea | WebHost::Bitbucket, "#") => {
            format!("{base}/issues/{number}")
        }
        (WebHost::GitLab, "#") => format!("{base}/-/issues/{number}"),
        (WebHost::GitLab, "!") => format!("{base}/-/merge_requests/{number}"),
        (WebHost::AzureDevOps, "#") => {
            let (project, _) = base.split_once("/_git/")?;
            format!("{project}/_workitems/edit/{number}")
        }
        (WebHost::AzureDevOps, "!") => format!("{base}/pullrequest/{number}"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(host: WebHost, base: &str) -> WebRepo {
        WebRepo {
            host,
            base: base.into(),
        }
    }

    fn texts(text: &str, links: &[MessageLink]) -> Vec<(String, LinkKind, String)> {
        let chars: Vec<char> = text.chars().collect();
        links
            .iter()
            .map(|l| {
                (
                    chars[l.start..l.end].iter().collect(),
                    l.kind,
                    l.target.clone(),
                )
            })
            .collect()
    }

    #[test]
    fn urls_drop_trailing_punctuation_and_unopened_brackets() {
        let text = "See https://x.test/a_(b). Or (https://x.test/c), <https://x.test/d>; \
                    https://x.test/e?q=1&r=2#frag! and https:// alone.";
        let links = find_links(text, None, &HashMap::new());
        let got: Vec<String> = texts(text, &links).into_iter().map(|t| t.0).collect();
        assert_eq!(
            got,
            [
                "https://x.test/a_(b)",
                "https://x.test/c",
                "https://x.test/d",
                "https://x.test/e?q=1&r=2#frag"
            ]
        );
        assert!(links.iter().all(|l| l.kind == LinkKind::Url));
    }

    #[test]
    fn references_follow_the_host() {
        let text = "Fix #12 and !7 (see other/lib#3, a/b/c#4)";
        let github = repo(WebHost::GitHub, "https://github.com/me/app");
        let got = texts(text, &find_links(text, Some(&github), &HashMap::new()));
        assert_eq!(
            got,
            [
                (
                    "#12".into(),
                    LinkKind::Issue,
                    "https://github.com/me/app/issues/12".into()
                ),
                (
                    "other/lib#3".into(),
                    LinkKind::Issue,
                    "https://github.com/other/lib/issues/3".into()
                ),
            ]
        );
        let gitlab = repo(WebHost::GitLab, "https://gitlab.com/group/app");
        let got = texts(text, &find_links(text, Some(&gitlab), &HashMap::new()));
        let targets: Vec<&str> = got.iter().map(|t| t.2.as_str()).collect();
        assert_eq!(
            targets,
            [
                "https://gitlab.com/group/app/-/issues/12",
                "https://gitlab.com/group/app/-/merge_requests/7",
                "https://gitlab.com/other/lib/-/issues/3",
                "https://gitlab.com/a/b/c/-/issues/4",
            ]
        );
        let azure = repo(
            WebHost::AzureDevOps,
            "https://dev.azure.com/org/proj/_git/app",
        );
        let got = texts(text, &find_links(text, Some(&azure), &HashMap::new()));
        let targets: Vec<&str> = got.iter().map(|t| t.2.as_str()).collect();
        assert_eq!(
            targets,
            [
                "https://dev.azure.com/org/proj/_workitems/edit/12",
                "https://dev.azure.com/org/proj/_git/app/pullrequest/7",
            ]
        );
        let gitea = repo(WebHost::Gitea, "https://git.example.org/me/app");
        let got = texts(
            "Closes #5",
            &find_links("Closes #5", Some(&gitea), &HashMap::new()),
        );
        assert_eq!(got[0].2, "https://git.example.org/me/app/issues/5");
        // Without a known host, references stay text.
        assert!(find_links(text, None, &HashMap::new()).is_empty());
    }

    #[test]
    fn references_need_their_own_word() {
        let github = repo(WebHost::GitHub, "https://github.com/me/app");
        for text in [
            "a#12",
            "&#38;",
            "x/#3",
            "#12a",
            "#0",
            "https://x.test/p#12",
            "##12",
        ] {
            let links = find_links(text, Some(&github), &HashMap::new());
            assert!(
                links.iter().all(|l| l.kind == LinkKind::Url),
                "{text}: {links:?}"
            );
        }
        let got = texts(
            "(#12), #13.",
            &find_links("(#12), #13.", Some(&github), &HashMap::new()),
        );
        let shown: Vec<&str> = got.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(shown, ["#12", "#13"]);
    }

    #[test]
    fn hashes_are_candidates_outside_addresses_and_link_when_resolved() {
        let full = "1a2b3c4d5e6f7a8b9c0d1a2b3c4d5e6f7a8b9c0d";
        let text = format!(
            "Revert 1A2B3C4. This reverts commit {full}.\n\
             Not cafe12 (6), not v1/abcdef0, not #abcdef1 or x-abcdef2, \
             https://x.test/commit/abcdef3 and 1a2b3c4 again; deadbeef9."
        );
        assert_eq!(hash_candidates(&text), ["1a2b3c4", full, "deadbeef9"]);
        let commits: HashMap<String, String> = [
            ("1a2b3c4".to_owned(), full.to_owned()),
            (full.to_owned(), full.to_owned()),
        ]
        .into();
        let got = texts(&text, &find_links(&text, None, &commits));
        let shown: Vec<(&str, LinkKind)> = got.iter().map(|t| (t.0.as_str(), t.1)).collect();
        assert_eq!(
            shown,
            [
                ("1A2B3C4", LinkKind::Commit),
                (full, LinkKind::Commit),
                ("https://x.test/commit/abcdef3", LinkKind::Url),
                ("1a2b3c4", LinkKind::Commit),
            ]
        );
        assert!(got
            .iter()
            .filter(|t| t.1 == LinkKind::Commit)
            .all(|t| t.2 == full));
    }

    #[test]
    fn offsets_count_characters() {
        let text = "Café ☕ fixes #9: https://x.test/é";
        let github = repo(WebHost::GitHub, "https://github.com/me/app");
        let links = find_links(text, Some(&github), &HashMap::new());
        let got = texts(text, &links);
        assert_eq!(got[0].0, "#9");
        assert_eq!(got[1].0, "https://x.test/é");
        assert_eq!(links[0].start, 13);
    }
}
