//! The git reads behind Activity (docs/ACTIVITY.md): who commits in a
//! repository, their commits since a time on every branch, and the
//! branches' reflogs. Read-only.

use std::path::Path;

use super::CliBackend;
use crate::git::{CancelToken, GitError};
use crate::repo::ParseError;

/// A commit of yours `git log` listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedCommit {
    pub oid: String,
    /// Author date, Unix seconds.
    pub time: i64,
    pub email: String,
    /// It has more than one parent.
    pub merge: bool,
    /// The ref the walk reached it from (`refs/heads/x`, `refs/remotes/o/x`).
    pub source: Option<String>,
    pub subject: String,
}

/// One entry of a local branch's reflog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflogEntry {
    /// Short name (`feature/x`).
    pub branch: String,
    /// Unix seconds.
    pub time: i64,
    /// What moved it: `branch: Created from main`, `merge x: Fast-forward`.
    pub subject: String,
    pub oid: String,
}

/// What [`super::GitBackend::activity_log`] reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityLog {
    /// The author email git uses here (`user.email`), `None` when git has
    /// no identity; then no commit counts as yours.
    pub email: Option<String>,
    /// Your commits whose committer date is `since` or later, newest first.
    pub commits: Vec<LoggedCommit>,
    /// Every local branch's reflog.
    pub reflog: Vec<ReflogEntry>,
}

/// Unit and record separators keep subjects and names whole.
const LOG_FORMAT: &str = "--format=%H%x1f%at%x1f%ae%x1f%P%x1f%S%x1f%s%x1e";
const REFLOG_FORMAT: &str = "--format=%gd%x1f%gs%x1f%H%x1e";

impl CliBackend {
    pub(super) fn activity_log_impl(
        &self,
        repo: &Path,
        since: i64,
        cancel: &CancelToken,
    ) -> Result<ActivityLog, GitError> {
        let email = self.author_email(repo, cancel);
        // Without a branch (a new repository) both walks would fail on HEAD.
        let any = self.read(
            repo,
            &["for-each-ref", "--count=1", "--format=x", "refs/heads/"],
            cancel,
        )?;
        if any.stdout_text().trim().is_empty() {
            return Ok(ActivityLog {
                email,
                ..ActivityLog::default()
            });
        }
        let mut commits = Vec::new();
        if let Some(email) = &email {
            // `--max-age` is the committer date, never older than the author
            // date; the caller keeps the author dates it wants.
            let max_age = format!("--max-age={since}");
            let author = format!("--author={email}");
            let args = [
                "log",
                "--branches",
                // A remote's default-branch pointer is not a branch.
                "--exclude=refs/remotes/*/HEAD",
                "--remotes",
                "--source",
                "--fixed-strings",
                "--regexp-ignore-case",
                &author,
                &max_age,
                LOG_FORMAT,
                "--",
            ];
            let out = self.read(repo, &args, cancel)?;
            commits = parse_log(&out.stdout)
                .map_err(|e| super::unexpected(&args, e))?
                .into_iter()
                .filter(|c| c.email.eq_ignore_ascii_case(email))
                .collect();
        }
        let args = [
            "log",
            "--walk-reflogs",
            "--branches",
            "--date=unix",
            REFLOG_FORMAT,
            "--",
        ];
        let out = self.read(repo, &args, cancel)?;
        let reflog = parse_reflog(&out.stdout).map_err(|e| super::unexpected(&args, e))?;
        Ok(ActivityLog {
            email,
            commits,
            reflog,
        })
    }

    /// `user.email` as git resolves it (`GIT_AUTHOR_EMAIL` included); `None`
    /// when git has no identity.
    fn author_email(&self, repo: &Path, cancel: &CancelToken) -> Option<String> {
        let ident = self.read(repo, &["var", "GIT_AUTHOR_IDENT"], cancel).ok()?;
        parse_ident_email(&ident.stdout_text())
    }
}

/// The email in `Name <email> 1700000000 +0100`.
pub fn parse_ident_email(ident: &str) -> Option<String> {
    let (_, rest) = ident.split_once('<')?;
    let (email, _) = rest.split_once('>')?;
    let email = email.trim();
    (!email.is_empty()).then(|| email.to_owned())
}

fn records(output: &[u8]) -> impl Iterator<Item = Vec<String>> + '_ {
    output
        .split(|&b| b == 0x1e)
        .map(|r| r.strip_prefix(b"\n").unwrap_or(r))
        .filter(|r| !r.is_empty())
        .map(|r| {
            r.split(|&b| b == 0x1f)
                .map(|f| String::from_utf8_lossy(f).into_owned())
                .collect()
        })
}

/// `git log` in [`LOG_FORMAT`].
pub fn parse_log(output: &[u8]) -> Result<Vec<LoggedCommit>, ParseError> {
    let mut commits = Vec::new();
    for fields in records(output) {
        let [oid, time, email, parents, source, subject] = fields.as_slice() else {
            return Err(ParseError::new("log", "a commit without six fields"));
        };
        commits.push(LoggedCommit {
            oid: oid.clone(),
            time: time
                .parse()
                .map_err(|_| ParseError::new("log", "a bad author date"))?,
            email: email.clone(),
            merge: parents.split_whitespace().count() > 1,
            source: (!source.is_empty()).then(|| source.clone()),
            subject: subject.clone(),
        });
    }
    Ok(commits)
}

/// `git log --walk-reflogs --date=unix` in [`REFLOG_FORMAT`]: the selector
/// is `<branch>@{<unix seconds>}`.
pub fn parse_reflog(output: &[u8]) -> Result<Vec<ReflogEntry>, ParseError> {
    let mut entries = Vec::new();
    for fields in records(output) {
        let [selector, subject, oid] = fields.as_slice() else {
            return Err(ParseError::new("reflog", "an entry without three fields"));
        };
        let (branch, time) = selector
            .strip_suffix('}')
            .and_then(|s| s.rsplit_once("@{"))
            .ok_or_else(|| ParseError::new("reflog", "a selector without a time"))?;
        entries.push(ReflogEntry {
            branch: branch
                .strip_prefix("refs/heads/")
                .unwrap_or(branch)
                .to_owned(),
            time: time
                .parse()
                .map_err(|_| ParseError::new("reflog", "a bad reflog time"))?,
            subject: subject.clone(),
            oid: oid.clone(),
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commits_with_their_source_and_merges() {
        let output = b"aaa\x1f1795826390\x1ft@x.io\x1fp1\x1frefs/heads/feat\x1fAdd the thing\x1e\n\
bbb\x1f1795826300\x1fT@X.io\x1fp1 p2\x1frefs/remotes/origin/main\x1fMerge branch 'x'\x1e\n\
ccc\x1f1795826200\x1ft@x.io\x1f\x1f\x1fFirst: with a colon \x1f inside?\x1e\n";
        let commits = parse_log(output);
        // A unit separator inside a subject cannot happen (git prints
        // the subject as one line without control characters); one too
        // many fields is an error, not a silent cut.
        assert!(commits.is_err());
        let output = b"aaa\x1f1795826390\x1ft@x.io\x1fp1\x1frefs/heads/feat\x1fAdd the thing\x1e\n\
bbb\x1f1795826300\x1fT@X.io\x1fp1 p2\x1frefs/remotes/origin/main\x1fMerge branch 'x'\x1e\n\
ccc\x1f1795826200\x1ft@x.io\x1f\x1f\x1fFirst: \xc3\xa4\x1e\n";
        let commits = parse_log(output).unwrap();
        assert_eq!(commits.len(), 3);
        assert_eq!(commits[0].source.as_deref(), Some("refs/heads/feat"));
        assert!(!commits[0].merge && commits[1].merge && !commits[2].merge);
        assert_eq!(commits[1].time, 1_795_826_300);
        assert_eq!(commits[2].source, None);
        assert_eq!(commits[2].subject, "First: ä");
    }

    #[test]
    fn parses_reflog_selectors_with_slashes_and_braces() {
        let output = b"feature/a@{x}@{1795826390}\x1fbranch: Created from main\x1fe9e4\x1e\n\
main@{1795826389}\x1fmerge feat: Fast-forward\x1f433f\x1e\n";
        let entries = parse_reflog(output).unwrap();
        assert_eq!(entries[0].branch, "feature/a@{x}");
        assert_eq!(entries[0].time, 1_795_826_390);
        assert_eq!(entries[0].subject, "branch: Created from main");
        assert_eq!(entries[1].branch, "main");
        assert!(parse_reflog(b"main\x1fcommit: x\x1fabc\x1e").is_err());
    }

    #[test]
    fn reads_the_email_of_an_ident() {
        assert_eq!(
            parse_ident_email("Ädä Lovelace <ada@x.io> 1795826390 +0100\n").as_deref(),
            Some("ada@x.io")
        );
        assert_eq!(parse_ident_email("Nobody <> 1 +0000"), None);
        assert_eq!(parse_ident_email("garbage"), None);
    }
}
