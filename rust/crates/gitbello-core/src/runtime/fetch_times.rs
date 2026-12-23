//! When each remote was last fetched ("Fetched 3 min ago" on Sync's card,
//! Push stack's warning, the ages in Repository → Remotes…): one time per
//! remote of a repository, shared by its worktrees.
//!
//! git keeps no such time, but every fetch, a terminal's too, writes a
//! `FETCH_HEAD` in its worktree's git dir naming the URLs it reached: the
//! file's time is the fetch's. A fetch that fails leaves it empty, and the
//! next fetch replaces it, so what was read is kept in the cache folder. A
//! clone writes none; the first line of HEAD's reflog has its time. (The
//! reflogs of the remote-tracking branches don't do: git writes there only
//! when a branch moves.)

use std::collections::{BTreeMap, BTreeSet};
use std::time::UNIX_EPOCH;

use super::web_pages::{saved_tags_file, write_replacing};
use super::*;
use crate::files;

pub const FETCH_TIMES_JOB_LABEL: &str = "read fetch times";

/// At most this much of a `FETCH_HEAD` is read (a line per branch).
const FETCH_HEAD_LIMIT: u64 = 4 * 1024 * 1024;
/// Enough for a reflog's first line.
const REFLOG_LIMIT: u64 = 4096;

/// Unix seconds of the last fetch by the remote's URL ([`url_key`]).
pub type FetchTimes = BTreeMap<String, i64>;

impl RepoState {
    /// When remote `name` was last fetched, by any worktree of the
    /// repository or outside gitbello (Unix seconds), or `None` when that
    /// is not known.
    pub fn last_fetch(&self, name: &str) -> Option<i64> {
        let remote = self.remote_list().iter().find(|r| r.name == name)?;
        self.fetch_times.get(&url_key(&remote.fetch_url)).copied()
    }
}

impl Runtime {
    /// Reads the fetch times again after a job that may have fetched.
    pub(super) fn fetch_times_after(&self, label: &str, kind: &EventKind, repo: &Path) {
        let fetches = [
            FETCH_JOB_LABEL,
            AUTO_FETCH_JOB_LABEL,
            PULL_JOB_LABEL,
            remotes::ADD_REMOTE_JOB_LABEL,
        ];
        if !fetches.contains(&label) || !matches!(kind, EventKind::Finished(_)) {
            return;
        }
        if let Some(state) = self.repos.get(repo) {
            submit_fetch_times(&self.scheduler, state, self.remote_tags_dir.as_deref());
        }
    }

    /// Takes the times a read found, for `repo` and the repository's other
    /// open worktrees, with a [`RuntimeEvent::FetchTimes`] for each one they
    /// changed. Returns whether `label`'s events end here.
    pub(super) fn apply_fetch_times(
        &mut self,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label != FETCH_TIMES_JOB_LABEL {
            return false;
        }
        let EventKind::Finished(Ok(JobOutput::FetchTimes(times))) = kind else {
            return true;
        };
        let common = self
            .repos
            .get(repo)
            .and_then(|s| s.paths.as_ref())
            .map(|p| p.common_dir.clone());
        for (key, state) in &mut self.repos {
            let sibling = key == repo
                || (common.is_some()
                    && state.paths.as_ref().map(|p| &p.common_dir) == common.as_ref());
            if sibling && merge(&mut state.fetch_times, times) {
                out.push(RuntimeEvent::FetchTimes { repo: key.clone() });
            }
        }
        true
    }
}

/// Reads when the remotes were last fetched, keeping it in `dir` for the
/// next run. Label [`FETCH_TIMES_JOB_LABEL`].
pub(super) fn submit_fetch_times(scheduler: &JobScheduler, state: &RepoState, dir: Option<&Path>) {
    let Some(paths) = state.paths.as_ref() else {
        return;
    };
    let common_dir = paths.common_dir.clone();
    let file = dir.map(|dir| saved_tags_file(dir, &common_dir).with_extension("fetched"));
    scheduler.submit(JobSpec::read(
        &state.key,
        FETCH_TIMES_JOB_LABEL,
        move |_| {
            let saved = file
                .as_deref()
                .and_then(|file| fs::read_to_string(file).ok()) // fs: local (the cache folder)
                .map(|text| parse_saved(&text))
                .unwrap_or_default();
            let mut times = saved.clone();
            // A host that can't be reached: what is known stays.
            if let Ok(read) = read_times(&common_dir) {
                merge(&mut times, &read);
            }
            if let Some(file) = file.filter(|_| times != saved) {
                // Best effort: without the file the next run knows what the
                // repository's own files say.
                let _ = write_replacing(&file, &saved_text(&times));
            }
            Ok(JobOutput::FetchTimes(Box::new(times)))
        },
    ));
}

/// What the `FETCH_HEAD`s of the repository's worktrees and its clone's
/// reflog entry say.
fn read_times(common_dir: &Path) -> std::io::Result<FetchTimes> {
    let mut heads = vec![common_dir.join("FETCH_HEAD")];
    let worktrees = common_dir.join("worktrees");
    let entries = files::absent_as_none(files::read_dir(&worktrees))?.unwrap_or_default();
    heads.extend(
        entries
            .iter()
            .map(|e| worktrees.join(&e.name).join("FETCH_HEAD")),
    );
    let mut times = FetchTimes::new();
    let written = files::metadata_many(&heads)?;
    let (heads, written): (Vec<PathBuf>, Vec<i64>) = heads
        .into_iter()
        .zip(written)
        .filter_map(|(head, meta)| {
            let meta = meta.ok().filter(|m| m.is_regular_file() && m.len > 0)?;
            let time = meta.modified?.duration_since(UNIX_EPOCH).ok()?;
            Some((head, i64::try_from(time.as_secs()).ok()?))
        })
        .unzip();
    for (read, time) in files::read_many(&heads, FETCH_HEAD_LIMIT)?
        .into_iter()
        .zip(written)
    {
        let Ok((bytes, _)) = read else {
            continue;
        };
        for url in fetched_urls(&String::from_utf8_lossy(&bytes)) {
            keep_newest(&mut times, url, time);
        }
    }
    let reflog = common_dir.join("logs").join("HEAD");
    if let Ok((bytes, _)) = files::read_limited(&reflog, REFLOG_LIMIT) {
        if let Some((url, time)) = cloned_from(&String::from_utf8_lossy(&bytes)) {
            keep_newest(&mut times, url, time);
        }
    }
    Ok(times)
}

fn keep_newest(times: &mut FetchTimes, url: String, time: i64) {
    let known = times.entry(url).or_insert(time);
    *known = (*known).max(time);
}

/// Takes `from`'s newer times; whether any was.
fn merge(times: &mut FetchTimes, from: &FetchTimes) -> bool {
    let before = times.clone();
    for (url, time) in from {
        keep_newest(times, url.clone(), *time);
    }
    *times != before
}

/// The URLs a `FETCH_HEAD` fetched branches from: lines
/// `<oid>\t[not-for-merge]\tbranch '<name>' of <url>`. One that fetched
/// only a tag or another ref says nothing about the branches.
fn fetched_urls(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| line.splitn(3, '\t').nth(2))
        .filter_map(|note| note.strip_prefix("branch '")?.split_once("' of "))
        .map(|(_, url)| url_key(url))
        .collect()
}

/// The URL and time of a clone, from the first line of HEAD's reflog:
/// `<old> <new> <name> <email> <time> <zone>\tclone: from <url>`.
fn cloned_from(reflog: &str) -> Option<(String, i64)> {
    let (who, message) = reflog.lines().next()?.split_once('\t')?;
    let url = message.strip_prefix("clone: from ")?;
    let time = who.rsplit(' ').nth(1)?.parse().ok()?;
    Some((url_key(url), time))
}

/// `url` as `FETCH_HEAD` writes it: without the user and password, a
/// trailing slash or `.git` (and with one kind of slash).
fn url_key(url: &str) -> String {
    let url = url.trim().replace('\\', "/");
    let (scheme, rest) = match url.find("://") {
        Some(at) => url.split_at(at + 3),
        None => ("", url.as_str()),
    };
    // `user@host/path`, or `user@host:path` without a scheme; an `@` in the
    // path is the path's own.
    let end = if scheme.is_empty() {
        rest.find(':').unwrap_or(0)
    } else {
        rest.find('/').unwrap_or(rest.len())
    };
    let rest = match rest[..end].rfind('@') {
        Some(at) => &rest[at + 1..],
        None => rest,
    };
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    format!("{scheme}{}", rest.trim_end_matches('/'))
}

/// A line per remote: `<time>\t<url>`.
fn saved_text(times: &FetchTimes) -> String {
    times
        .iter()
        .map(|(url, time)| format!("{time}\t{url}\n"))
        .collect()
}

fn parse_saved(text: &str) -> FetchTimes {
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .filter_map(|(time, url)| Some((url.to_owned(), time.parse().ok()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fetch_head_names_the_urls_whose_branches_it_fetched() {
        let text = "\
1111111111111111111111111111111111111111\t\tbranch 'main' of github.com:acme/api
2222222222222222222222222222222222222222\tnot-for-merge\tbranch 'a' of github.com:acme/api
3333333333333333333333333333333333333333\tnot-for-merge\tbranch 'x' of https://example.com/fork
4444444444444444444444444444444444444444\tnot-for-merge\ttag 'v1' of https://example.com/tags
5555555555555555555555555555555555555555\t\t'refs/pull/1/head' of https://example.com/pulls
6666666666666666666666666666666666666666\t\thttps://example.com/head
";
        let urls: Vec<String> = fetched_urls(text).into_iter().collect();
        assert_eq!(urls, ["github.com:acme/api", "https://example.com/fork"]);
        assert!(fetched_urls("").is_empty(), "a failed fetch");
    }

    #[test]
    fn a_remotes_url_matches_the_way_git_writes_it() {
        for (url, key) in [
            ("git@github.com:acme/api.git", "github.com:acme/api"),
            (
                "https://me:secret@example.com/a/b.git/",
                "https://example.com/a/b",
            ),
            ("ssh://git@host:2222/srv/a.git", "ssh://host:2222/srv/a"),
            (
                "https://example.com/@scope/a",
                "https://example.com/@scope/a",
            ),
            ("C:\\repos\\me@home\\a.git", "C:/repos/me@home/a"),
            ("/srv/me@home/a", "/srv/me@home/a"),
            ("../origin.git", "../origin"),
        ] {
            assert_eq!(url_key(url), key, "{url}");
            assert_eq!(url_key(key), key, "{url}: what git wrote stays");
        }
    }

    #[test]
    fn a_clones_reflog_has_its_time() {
        let zero = "0".repeat(40);
        let one = "1".repeat(40);
        let line = |message: &str| {
            format!("{zero} {one} Ada Love <ada@example.com> 1700000000 +0100\t{message}\nmore\n")
        };
        assert_eq!(
            cloned_from(&line("clone: from git@github.com:acme/api.git")),
            Some(("github.com:acme/api".to_owned(), 1_700_000_000))
        );
        assert_eq!(cloned_from(&line("commit (initial): first")), None);
        assert_eq!(cloned_from(""), None);
    }

    #[test]
    fn saved_times_read_back_and_only_newer_ones_replace_them() {
        let mut times = FetchTimes::from([("a b".to_owned(), 5), ("c".to_owned(), 7)]);
        assert_eq!(parse_saved(&saved_text(&times)), times);
        assert_eq!(parse_saved("junk\nx\ty\n"), FetchTimes::new());
        let older = FetchTimes::from([("c".to_owned(), 6)]);
        assert!(!merge(&mut times, &older));
        let newer = FetchTimes::from([("c".to_owned(), 9)]);
        assert!(merge(&mut times, &newer));
        assert_eq!(times["c"], 9);
    }
}
