//! `git stash list`, and shelves (UX.md Shelves): stashes tied to a
//! branch, identified by their commit.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::{parse_name_status, text, Change, CommitFile, ParseError};

pub const STASH_LIST_ARGS: &[&str] = &[
    "stash",
    "list",
    "-z",
    "--format=%gd%x1f%H%x1f%ct%x1f%P%x1f%gs",
];

const WHAT: &str = "stash list";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashEntry {
    /// `n` in `stash@{n}`.
    pub index: usize,
    pub oid: String,
    /// Unix seconds.
    pub time: i64,
    /// The stash message (`On main: <message>`) without the prefix.
    pub message: String,
    /// Branch the stash was made on, when git recorded it.
    pub branch: Option<String>,
    /// The stash commit's parents: the base, the index commit and, when it
    /// holds untracked files, their commit.
    pub parents: Vec<String>,
    /// How many files the shelf holds, once counted ([`count_stash_files`];
    /// the Shelves view's read).
    pub files: Option<usize>,
    /// The subject of the commit it was made on, read with the counts from
    /// the index commit's message, "" until then.
    pub base_subject: String,
}

pub fn parse_stash_list(output: &[u8]) -> Result<Vec<StashEntry>, ParseError> {
    let mut entries = Vec::new();
    for record in output
        .split(|&b| b == 0)
        .map(|r| r.strip_prefix(b"\n").unwrap_or(r))
        .filter(|r| !r.is_empty())
    {
        let fields: Vec<String> = record.split(|&b| b == 0x1f).map(text).collect();
        let [selector, oid, time, parents, subject] = fields.as_slice() else {
            return Err(ParseError::new(
                WHAT,
                format!("expected 5 fields in `{}`", text(record)),
            ));
        };
        let index = selector
            .strip_prefix("stash@{")
            .and_then(|s| s.strip_suffix('}'))
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| ParseError::new(WHAT, format!("bad selector `{selector}`")))?;
        let time = time
            .parse()
            .map_err(|_| ParseError::new(WHAT, format!("bad time `{time}`")))?;
        let (branch, message) = split_subject(subject);
        entries.push(StashEntry {
            index,
            oid: oid.clone(),
            time,
            message,
            branch,
            parents: parents.split_whitespace().map(str::to_owned).collect(),
            files: None,
            base_subject: String::new(),
        });
    }
    Ok(entries)
}

/// The log that lists, in one process, what each commit named on stdin
/// changed against its first parent (a root commit: all its files), for
/// [`count_stash_files`]. Each commit's record starts with
/// `\x01<hash>\x1f<subject>\0`.
pub const STASH_FILES_LOG_ARGS: &[&str] = &[
    "log",
    "--stdin",
    "--no-walk=unsorted",
    "--diff-merges=first-parent",
    "-M",
    "-z",
    "--name-status",
    "--format=%x01%H%x1f%s",
];

/// What [`STASH_FILES_LOG_ARGS`] reads for `entries`: each stash commit, its
/// index commit and its untracked files' commit, one per line.
pub fn stash_files_log_input(entries: &[StashEntry]) -> String {
    let mut input = String::new();
    for entry in entries {
        for oid in std::iter::once(&entry.oid).chain(entry.parents.iter().skip(1)) {
            input.push_str(oid);
            input.push('\n');
        }
    }
    input
}

/// Fills each entry's `files` from the output of [`STASH_FILES_LOG_ARGS`],
/// counting as the shelf's file list does (UX.md Shelves): the working
/// copy's changes (a rename once), the staged changes the working copy does
/// not show, then the untracked files. `base_subject` comes from the index
/// commit's message (`index on <branch>: <hash> <subject>`).
pub fn count_stash_files(entries: &mut [StashEntry], log: &[u8]) -> Result<(), ParseError> {
    let mut changed: HashMap<&[u8], Vec<CommitFile>> = HashMap::new();
    let mut subjects: HashMap<&[u8], &[u8]> = HashMap::new();
    for record in log.split(|&b| b == 1).filter(|r| !r.is_empty()) {
        let (head, rest) = match record.iter().position(|&b| b == 0) {
            Some(end) => (&record[..end], &record[end + 1..]),
            None => (record, &[][..]),
        };
        let (hash, subject) = match head.iter().position(|&b| b == 0x1f) {
            Some(end) => (&head[..end], &head[end + 1..]),
            None => (head, &[][..]),
        };
        let rest = rest.strip_prefix(b"\n").unwrap_or(rest);
        changed.insert(hash, parse_name_status(rest)?);
        subjects.insert(hash, subject);
    }
    let none: Vec<CommitFile> = Vec::new();
    let files_of = |oid: Option<&String>| -> &Vec<CommitFile> {
        oid.and_then(|o| changed.get(o.as_bytes())).unwrap_or(&none)
    };
    for entry in entries {
        let work = files_of(Some(&entry.oid));
        let staged = files_of(entry.parents.get(1));
        let untracked = files_of(entry.parents.get(2));
        let staged_only = staged
            .iter()
            .filter(|f| {
                !work.iter().any(|known| {
                    known.path == f.path
                        || (f.original_path.is_some() && known.original_path == f.original_path)
                })
            })
            .count();
        entry.files = Some(work.len() + staged_only + untracked.len());
        let index_subject = entry
            .parents
            .get(1)
            .and_then(|oid| subjects.get(oid.as_bytes()))
            .map(|subject| text(subject))
            .unwrap_or_default();
        entry.base_subject = base_subject(&index_subject);
    }
    Ok(())
}

/// The base commit's subject in an index commit's message, `index on
/// <branch>: <hash> <subject>` (a branch name has no `:`); "" otherwise.
fn base_subject(index_subject: &str) -> String {
    index_subject
        .strip_prefix("index on ")
        .and_then(|rest| rest.split_once(": "))
        .and_then(|(_, rest)| rest.split_once(' '))
        .map(|(_, subject)| subject.to_owned())
        .unwrap_or_default()
}

/// `On <branch>: <message>` (named) or `WIP on <branch>: <hash> <subject>`.
fn split_subject(subject: &str) -> (Option<String>, String) {
    let rest = subject
        .strip_prefix("WIP on ")
        .or_else(|| subject.strip_prefix("On "));
    match rest.and_then(|r| r.split_once(": ")) {
        Some((branch, message)) => (Some(branch.to_owned()), message.to_owned()),
        None => (None, subject.to_owned()),
    }
}

/// Messages of shelves made by gitbello: `<prefix><branch>: <name>`.
pub const SHELF_PREFIX: &str = "gitbello-shelf: ";
/// Shelves made when switching branch with "leave them".
pub const AUTO_SHELF_PREFIX: &str = "gitbello-shelf (auto): ";
/// Whether git's branch of a stash names no branch: one made on a detached
/// HEAD (`(no branch)`, or `HEAD`).
fn is_detached(branch: &str) -> bool {
    branch == "HEAD" || branch.starts_with('(')
}

/// A stash seen as a shelf of a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    /// The stash commit: a shelf's identity (indices shift).
    pub oid: String,
    /// The branch it belongs to, when known.
    pub branch: Option<String>,
    pub name: String,
    /// Made automatically when switching branch.
    pub auto: bool,
    /// Made by gitbello (else a stash made elsewhere).
    pub made_here: bool,
    /// Unix seconds.
    pub time: i64,
    /// The stash's reflog message, to store it again (rename, undo).
    pub subject: String,
    /// How many files it holds, when the stash list was counted.
    pub files: Option<usize>,
    /// The commit it was made on (its first parent; Restore in new worktree
    /// starts there), "" when unknown.
    pub base: String,
    /// `base`'s subject (New worktree's From shows it), "" until the files
    /// are counted or when unknown.
    pub base_subject: String,
    /// Whether a local branch named `branch` exists (the runtime sets it
    /// from its refs; true until they are read).
    pub branch_exists: bool,
}

/// The stash message of a shelf of `branch` called `name`.
pub fn shelf_message(branch: &str, name: &str, auto: bool) -> String {
    let prefix = if auto {
        AUTO_SHELF_PREFIX
    } else {
        SHELF_PREFIX
    };
    format!("{prefix}{branch}: {name}")
}

/// The stash list as shelves, newest first; an entry stored twice (in the
/// middle of a rename) is listed once.
pub fn shelves(entries: &[StashEntry]) -> Vec<Shelf> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        if !seen.insert(entry.oid.as_str()) {
            continue;
        }
        let subject = match &entry.branch {
            Some(branch) => format!("On {branch}: {}", entry.message),
            None => entry.message.clone(),
        };
        let ours = [(AUTO_SHELF_PREFIX, true), (SHELF_PREFIX, false)]
            .into_iter()
            .find_map(|(prefix, auto)| Some((entry.message.strip_prefix(prefix)?, auto)));
        let shelf = match ours.and_then(|(rest, auto)| Some((rest.split_once(": ")?, auto))) {
            Some(((branch, name), auto)) => Shelf {
                oid: entry.oid.clone(),
                branch: Some(branch.to_owned()),
                name: name.to_owned(),
                auto,
                made_here: true,
                time: entry.time,
                subject,
                files: entry.files,
                base: entry.parents.first().cloned().unwrap_or_default(),
                base_subject: entry.base_subject.clone(),
                branch_exists: true,
            },
            None => Shelf {
                oid: entry.oid.clone(),
                branch: entry.branch.clone().filter(|branch| !is_detached(branch)),
                name: entry.message.clone(),
                auto: false,
                made_here: false,
                time: entry.time,
                subject,
                files: entry.files,
                base: entry.parents.first().cloned().unwrap_or_default(),
                base_subject: entry.base_subject.clone(),
                branch_exists: true,
            },
        };
        out.push(shelf);
    }
    out
}

/// A file in a shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfFile {
    pub change: Change,
    pub path: PathBuf,
    pub original_path: Option<PathBuf>,
    /// Untracked when shelved (stored in the stash's third parent).
    pub untracked: bool,
    /// The worktree matches base; preview the staged version instead.
    pub index_only: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_and_wip_stashes() {
        let out =
            "stash@{0}\x1faaaa\x1f1700000100\x1fb0 i0 u0\x1fOn feature/x: half-done refactor\0\
                   stash@{1}\x1fbbbb\x1f1700000000\x1fb1 i1\x1fWIP on main: 1234567 Add parser\0";
        let entries = parse_stash_list(out.as_bytes()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].index, 0);
        assert_eq!(entries[0].branch.as_deref(), Some("feature/x"));
        assert_eq!(entries[0].message, "half-done refactor");
        assert_eq!(entries[1].index, 1);
        assert_eq!(entries[1].branch.as_deref(), Some("main"));
        assert_eq!(entries[1].message, "1234567 Add parser");
        assert_eq!(entries[1].time, 1_700_000_000);
        assert_eq!(entries[0].parents, ["b0", "i0", "u0"]);
        assert_eq!(entries[1].parents, ["b1", "i1"]);
        assert_eq!(entries[0].files, None);
    }

    #[test]
    fn keeps_unrecognised_subjects_and_rejects_bad_records() {
        let entries = parse_stash_list(b"stash@{3}\x1fcc\x1f1\x1fp q\x1fautostash\0").unwrap();
        assert_eq!(
            (entries[0].branch.as_ref(), entries[0].message.as_str()),
            (None, "autostash")
        );
        assert!(parse_stash_list(b"").unwrap().is_empty());
        assert!(parse_stash_list(b"stash@{x}\x1fa\x1f1\x1fp\x1fs\0").is_err());
        assert!(parse_stash_list(b"stash@{0}\x1fa\0").is_err());
    }

    fn entry(index: usize, oid: &str, subject: &str) -> StashEntry {
        let (branch, message) = split_subject(subject);
        StashEntry {
            index,
            oid: oid.into(),
            time: 1,
            message,
            branch,
            parents: Vec::new(),
            files: None,
            base_subject: String::new(),
        }
    }

    #[test]
    fn counts_files_as_the_shelf_lists_them() {
        let mut list = parse_stash_list(
            b"stash@{0}\x1fw0\x1f2\x1fb0 i0 u0\x1fOn main: one\0\
              stash@{1}\x1fw1\x1f1\x1fb1 i1\x1fOn main: two\0\
              stash@{2}\x1fw2\x1f1\x1fb2 i2\x1fOn main: three\0",
        )
        .unwrap();
        // The first: a.txt modified and b.txt renamed to c.txt; staged, the
        // same rename and d.txt; one untracked file. The second: only a
        // staged change. The third is missing from the log. The index
        // commits' subjects name the base commits'.
        let log = b"\x01w0\x1fOn main: one\0\nM\0a.txt\0R100\0b.txt\0c.txt\0\
                    \x01i0\x1findex on main: 1234567 Add the parser\0\nR100\0b.txt\0c.txt\0M\0d.txt\0\
                    \x01u0\x1funtracked files on main: 1234567 Add the parser\0\nA\0u.txt\0\
                    \x01w1\0\
                    \x01i1\x1findex on (no branch): 89abcde Fix: a: b\0\nM\0e.txt\0";
        assert_eq!(stash_files_log_input(&list), "w0\ni0\nu0\nw1\ni1\nw2\ni2\n");
        count_stash_files(&mut list, log).unwrap();
        assert_eq!(
            list.iter().map(|e| e.files).collect::<Vec<_>>(),
            [Some(4), Some(1), Some(0)]
        );
        assert_eq!(shelves(&list)[0].files, Some(4));
        assert_eq!(
            list.iter()
                .map(|e| e.base_subject.as_str())
                .collect::<Vec<_>>(),
            ["Add the parser", "Fix: a: b", ""]
        );
        assert_eq!(shelves(&list)[0].base_subject, "Add the parser");
        assert_eq!(base_subject("Some other message"), "");
    }

    #[test]
    fn reads_shelves_and_stashes_made_elsewhere() {
        let list = [
            entry(
                0,
                "aa",
                &format!("On main: {}", shelf_message("main", "half done", false)),
            ),
            entry(
                1,
                "bb",
                &shelf_message("feature/x", "Left when switching to main", true),
            ),
            entry(2, "aa", "On main: older copy"),
            entry(3, "cc", "WIP on main: 1234567 Add parser"),
            entry(4, "dd", "autostash"),
            entry(5, "ee", "WIP on (no branch): 1234567 Try it"),
        ];
        let shelves = shelves(&list);
        assert_eq!(shelves.len(), 5, "an entry stored twice is listed once");
        assert_eq!(
            (
                shelves[0].branch.as_deref(),
                shelves[0].name.as_str(),
                shelves[0].auto,
                shelves[0].made_here
            ),
            (Some("main"), "half done", false, true)
        );
        assert_eq!(
            (
                shelves[1].branch.as_deref(),
                shelves[1].auto,
                shelves[1].subject.as_str()
            ),
            (
                Some("feature/x"),
                true,
                "gitbello-shelf (auto): feature/x: Left when switching to main"
            )
        );
        assert_eq!(
            (
                shelves[2].branch.as_deref(),
                shelves[2].name.as_str(),
                shelves[2].made_here
            ),
            (Some("main"), "1234567 Add parser", false)
        );
        assert_eq!(shelves[2].subject, "On main: 1234567 Add parser");
        assert_eq!(
            (shelves[3].branch.as_deref(), shelves[3].name.as_str()),
            (None, "autostash")
        );
        assert_eq!(
            (shelves[4].branch.as_deref(), shelves[4].subject.as_str()),
            (None, "On (no branch): 1234567 Try it"),
            "a stash made on a detached HEAD has no branch, and keeps its subject"
        );
    }
}
