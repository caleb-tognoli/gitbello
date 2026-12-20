//! One commit's details: `git show -s --format=...` for the header,
//! `git diff-tree -r -z -M --name-status` for its files and
//! `git diff-tree -r -z -M --numstat` for its line counts.

use std::path::{Path, PathBuf};

use super::Change;
use super::{git_path, text, ParseError};

/// `git show -s -z` format: NUL-separated fields, the raw message last.
pub const COMMIT_SHOW_FORMAT: &str =
    "--format=%H%x00%P%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%B";

const WHAT: &str = "commit";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitDetails {
    pub oid: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    /// Unix seconds.
    pub author_time: i64,
    pub committer_name: String,
    pub committer_email: String,
    pub committer_time: i64,
    /// Full message as written (summary, blank line, body).
    pub message: String,
    /// Files changed against the first parent (all files for a root commit).
    pub files: Vec<CommitFile>,
    /// Lines added and removed in those files (binary files count none).
    pub additions: u32,
    pub deletions: u32,
    /// The message's hash candidates ([`crate::message_links::hash_candidates`])
    /// that name a commit, each with that commit's full hash.
    pub linked_commits: std::collections::HashMap<String, String>,
}

impl CommitDetails {
    /// First line of the message.
    pub fn summary(&self) -> &str {
        self.message.lines().next().unwrap_or_default().trim_end()
    }

    /// The message after the summary, without surrounding blank lines.
    pub fn body(&self) -> &str {
        let mut parts = self.message.splitn(2, '\n');
        parts.next();
        parts
            .next()
            .unwrap_or_default()
            .trim_matches(|c: char| c == '\n' || c == '\r')
            .trim_end()
    }

    /// The body as the details show it: its text without the trailer
    /// block, and that block's trailers without the `Co-authored-by` ones
    /// (the details show co-authors as people).
    pub fn description(&self) -> (&str, Vec<super::Trailer>) {
        let (text, mut trailers) = super::split_trailers(self.body());
        trailers.retain(|t| !t.key.eq_ignore_ascii_case(super::COAUTHOR_KEY));
        (text, trailers)
    }

    /// The `Co-authored-by` identities (name, email), without the author.
    pub fn coauthors(&self) -> Vec<(&str, &str)> {
        super::distinct_coauthors(super::coauthor_values(&self.message), &self.author_email)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitFile {
    pub change: Change,
    pub path: PathBuf,
    /// Source of a rename or copy.
    pub original_path: Option<PathBuf>,
    /// Lines added and removed (`None` for a binary file, or when unknown).
    pub stat: Option<(u32, u32)>,
}

/// Parses `git log -z --format=%H%x1f%s%x1f%an` output: `(hash, subject,
/// author)` per commit, newest first.
pub fn parse_recent_commits(output: &[u8]) -> Vec<(String, String, String)> {
    output
        .split(|&b| b == 0)
        .filter_map(|record| {
            let record = text(record);
            let mut fields = record.trim_start_matches('\n').splitn(3, '\x1f');
            let hash = fields.next()?.trim().to_owned();
            let subject = fields.next()?.to_owned();
            let author = fields.next()?.to_owned();
            (!hash.is_empty()).then_some((hash, subject, author))
        })
        .collect()
}

/// Parses `git show -s` output in [`COMMIT_SHOW_FORMAT`] (files left empty).
pub fn parse_commit_header(output: &[u8]) -> Result<CommitDetails, ParseError> {
    let mut fields = output.splitn(9, |&b| b == 0);
    let mut next = |name: &str| {
        fields
            .next()
            .map(text)
            .ok_or_else(|| ParseError::new(WHAT, format!("missing {name}")))
    };
    let oid = next("hash")?;
    let parents = next("parents")?;
    let author_name = next("author")?;
    let author_email = next("author email")?;
    let author_time = next("author time")?;
    let committer_name = next("committer")?;
    let committer_email = next("committer email")?;
    let committer_time = next("committer time")?;
    let message = next("message")?;
    let time = |t: &str| {
        t.trim()
            .parse::<i64>()
            .map_err(|_| ParseError::new(WHAT, format!("bad time `{t}`")))
    };
    Ok(CommitDetails {
        oid: oid.trim().to_owned(),
        parents: parents.split_whitespace().map(str::to_owned).collect(),
        author_name,
        author_email,
        author_time: time(&author_time)?,
        committer_name,
        committer_email,
        committer_time: time(&committer_time)?,
        message: message.trim_end_matches('\0').to_owned(),
        ..CommitDetails::default()
    })
}

/// Lines added and removed from `git diff --shortstat` output, such as
/// ` 3 files changed, 10 insertions(+), 2 deletions(-)` (git leaves out a
/// count that is zero, and prints nothing for no changes). Needs `LC_ALL=C`.
pub fn parse_shortstat(output: &[u8]) -> (u32, u32) {
    let line = text(output);
    let mut totals = (0, 0);
    for part in line.split(',') {
        let mut words = part.split_whitespace();
        let (Some(count), Some(what)) = (words.next(), words.next()) else {
            continue;
        };
        let count: u32 = count.parse().unwrap_or(0);
        if what.starts_with("insertion") {
            totals.0 = count;
        } else if what.starts_with("deletion") {
            totals.1 = count;
        }
    }
    totals
}

/// A file's path with its lines added and removed (`None` for a binary file).
pub type FileStat = (PathBuf, Option<(u32, u32)>);

/// Parses `git diff-tree -r -z --numstat` output: each file's path (the new
/// one of a rename or copy) with its lines added and removed, `None` for a
/// binary file.
pub fn parse_commit_numstat(output: &[u8]) -> Result<Vec<FileStat>, ParseError> {
    let mut stats = Vec::new();
    let mut fields = output.split(|&b| b == 0);
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        // `<added>\t<removed>\t<path>`, or `<added>\t<removed>\t` then the
        // source and the new path as fields of their own.
        let mut parts = field.splitn(3, |&b| b == b'\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(ParseError::new(
                WHAT,
                format!("bad numstat entry `{}`", text(field)),
            ));
        };
        let path = if path.is_empty() {
            let _source = fields.next();
            fields
                .next()
                .filter(|p| !p.is_empty())
                .ok_or_else(|| ParseError::new(WHAT, "numstat rename without its paths"))?
        } else {
            path
        };
        let count = |n: &[u8]| text(n).parse::<u32>().ok();
        let stat = match (count(added), count(removed)) {
            (Some(a), Some(r)) => Some((a, r)),
            _ => None,
        };
        stats.push((git_path(path), stat));
    }
    Ok(stats)
}

/// Sets each file's [`CommitFile::stat`] from [`parse_commit_numstat`]'s output and
/// returns the lines added and removed in all (binary files count none).
pub fn apply_numstat(files: &mut [CommitFile], stats: &[FileStat]) -> (u32, u32) {
    let by_path: std::collections::HashMap<&Path, Option<(u32, u32)>> =
        stats.iter().map(|(p, s)| (p.as_path(), *s)).collect();
    for file in files.iter_mut() {
        file.stat = by_path.get(file.path.as_path()).copied().flatten();
    }
    stats.iter().fold((0, 0), |(a, r), (_, s)| {
        let (sa, sr) = s.unwrap_or((0, 0));
        (a.saturating_add(sa), r.saturating_add(sr))
    })
}

/// Parses `git diff-tree -r -z --name-status` output.
pub fn parse_name_status(output: &[u8]) -> Result<Vec<CommitFile>, ParseError> {
    let mut files = Vec::new();
    let mut fields = output.split(|&b| b == 0).filter(|f| !f.is_empty());
    while let Some(status) = fields.next() {
        let code = status.first().copied().unwrap_or(b'?');
        let change = match code {
            b'M' => Change::Modified,
            b'A' => Change::Added,
            b'D' => Change::Deleted,
            b'R' => Change::Renamed,
            b'C' => Change::Copied,
            b'T' => Change::TypeChanged,
            _ => {
                return Err(ParseError::new(
                    WHAT,
                    format!("unknown file status `{}`", text(status)),
                ))
            }
        };
        let mut path = || {
            fields
                .next()
                .map(git_path)
                .ok_or_else(|| ParseError::new(WHAT, "file status without a path"))
        };
        let (original_path, path) = if matches!(change, Change::Renamed | Change::Copied) {
            let from = path()?;
            (Some(from), path()?)
        } else {
            (None, path()?)
        };
        files.push(CommitFile {
            change,
            path,
            original_path,
            stat: None,
        });
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `git diff-tree -r -z -C -C --numstat` of a commit that changes a
    /// binary file, copies one file, edits it and renames another with an
    /// added line (captured).
    const NUMSTAT: &[u8] = b"-\t-\tbin.dat\x000\t0\t\x00keep.txt\x00copy.txt\x001\t1\tkeep.txt\x001\t0\t\x00old.txt\x00new.txt\x00";

    #[test]
    fn numstat_reads_renames_copies_and_binary_files() {
        let stats = parse_commit_numstat(NUMSTAT).unwrap();
        assert_eq!(
            stats,
            [
                (PathBuf::from("bin.dat"), None),
                (PathBuf::from("copy.txt"), Some((0, 0))),
                (PathBuf::from("keep.txt"), Some((1, 1))),
                (PathBuf::from("new.txt"), Some((1, 0))),
            ]
        );
        let file = |path: &str| CommitFile {
            change: Change::Modified,
            path: path.into(),
            original_path: None,
            stat: Some((9, 9)),
        };
        let mut files = vec![file("new.txt"), file("bin.dat"), file("gone.txt")];
        assert_eq!(apply_numstat(&mut files, &stats), (2, 1));
        let got: Vec<_> = files.iter().map(|f| f.stat).collect();
        assert_eq!(got, [Some((1, 0)), None, None]);
        assert!(parse_commit_numstat(b"3\t").is_err());
        assert_eq!(parse_commit_numstat(b"").unwrap(), []);
    }

    /// Joins fields with NUL, as `%x00` in the format does.
    fn fields(parts: &[&str]) -> Vec<u8> {
        parts.join("\u{0}").into_bytes()
    }

    #[test]
    fn parses_shortstat_totals() {
        assert_eq!(
            parse_shortstat(b" 3 files changed, 10 insertions(+), 2 deletions(-)\n"),
            (10, 2)
        );
        assert_eq!(
            parse_shortstat(b" 1 file changed, 1 insertion(+)\n"),
            (1, 0)
        );
        assert_eq!(
            parse_shortstat(b" 1 file changed, 4 deletions(-)\n"),
            (0, 4)
        );
        assert_eq!(
            parse_shortstat(b" 1 file changed, 0 insertions(+), 0 deletions(-)\n"),
            (0, 0)
        );
        assert_eq!(parse_shortstat(b""), (0, 0));
    }

    #[test]
    fn parses_the_header() {
        let out = fields(&[
            "abc123",
            "p1 p2",
            "Ada Lövelace",
            "ada@example.com",
            "1700000000",
            "Bob",
            "bob@example.com",
            "1700000060",
            "Fix it\n\nWhy it broke.\nMore.\n\n",
        ]);
        let c = parse_commit_header(&out).unwrap();
        assert_eq!(c.oid, "abc123");
        assert_eq!(c.parents, ["p1", "p2"]);
        assert_eq!(c.author_name, "Ada Lövelace");
        assert_eq!(
            (c.author_time, c.committer_time),
            (1_700_000_000, 1_700_000_060)
        );
        assert_eq!(c.summary(), "Fix it");
        assert_eq!(c.body(), "Why it broke.\nMore.");
        let root = parse_commit_header(&fields(&[
            "abc", "", "a", "a@x", "1", "a", "a@x", "1", "Only\n",
        ]))
        .unwrap();
        assert!(root.parents.is_empty());
        assert_eq!(root.body(), "");
        assert!(parse_commit_header(&fields(&["abc", "p", "a"])).is_err());
        let recent =
            parse_recent_commits(b"aaa\x1fFix it\x1fAda\0bbb\x1fRoot\x1fGrace L\xc3\xb6\0");
        assert_eq!(
            recent,
            [
                ("aaa".into(), "Fix it".into(), "Ada".into()),
                ("bbb".into(), "Root".into(), "Grace L\u{f6}".into())
            ]
        );
        assert!(parse_recent_commits(b"").is_empty());
    }

    #[test]
    fn parses_name_status() {
        let out = fields(&[
            "M",
            "src/a.rs",
            "R087",
            "old name.txt",
            "new name.txt",
            "A",
            "dïr/n.txt",
            "D",
            "gone",
            "",
        ]);
        let files = parse_name_status(&out).unwrap();
        assert_eq!(files.len(), 4);
        assert_eq!(files[0].change, Change::Modified);
        assert_eq!(files[1].change, Change::Renamed);
        assert_eq!(files[1].original_path, Some(PathBuf::from("old name.txt")));
        assert_eq!(files[1].path, PathBuf::from("new name.txt"));
        assert_eq!(files[2].path, PathBuf::from("dïr/n.txt"));
        assert_eq!(files[3].change, Change::Deleted);
        assert!(parse_name_status(&fields(&["X", "f"])).is_err());
        assert!(parse_name_status(&fields(&["R100", "only-one"])).is_err());
        assert!(parse_name_status(b"").unwrap().is_empty());
    }
}
