//! Compare's Versions mode: the git reads behind [`crate::range_diff`].
//!
//! Each version's commits are counted from where it left the default
//! branch (its merge base with it), so a rebase onto a default branch that
//! moved does not list the default branch's new commits as added. Without a
//! default branch, or when a side is on it, the commits only on each side
//! are paired (`old...new`).

use std::path::Path;

use super::{unexpected, CliBackend, GitBackend};
use crate::compare::{
    parse_side_log, CompareFile, CompareMode, CompareRequest, CompareSide, Comparison, OnlyOn,
    ResolvedSide, SideKind, SIDE_LOG_FORMAT,
};
use crate::diff::{DiffTarget, FileDiff};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::range_diff::{
    parse_interdiff, parse_pairs, InterdiffSection, PairKind, VersionPair, FORCE_PAIR,
    RANGE_DIFF_ARGS, VERSIONS_LIMIT, WHOLE_CONTEXT,
};

fn not_versions(message: &str) -> GitError {
    GitError::new("range-diff", GitErrorKind::UnexpectedOutput, message)
}

impl CliBackend {
    /// Versions mode of `request` (left: the old version, right: the new
    /// one). `default_base` is the default branch's short name, if any.
    pub(super) fn compare_versions_impl(
        &self,
        toplevel: &Path,
        request: &CompareRequest,
        default_base: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        let CompareSide::Rev(new_spec) = &request.right else {
            return Err(not_versions("the working copy is not a version"));
        };
        let exact = CompareRequest {
            left: request.left.clone(),
            right: CompareSide::Rev(new_spec.clone()),
            mode: Some(CompareMode::Exact),
        };
        let mut comparison = self.compare_sides(toplevel, &exact, cancel)?;
        comparison.mode = CompareMode::Versions;
        comparison.commits.clear();
        comparison.commits_truncated = false;
        let (Some(old), Some(new)) = (comparison.left.oid.clone(), comparison.right.oid.clone())
        else {
            return Ok(comparison);
        };
        let (old_range, new_range) =
            self.version_ranges(toplevel, &old, &new, default_base, cancel)?;
        let old_count = self.count_range(toplevel, &old_range, cancel)?;
        let new_count = self.count_range(toplevel, &new_range, cancel)?;
        comparison.only_left = old_count;
        comparison.only_right = new_count;
        if old_count > VERSIONS_LIMIT || new_count > VERSIONS_LIMIT {
            comparison.versions_capped = true;
            return Ok(comparison);
        }
        let mut args = RANGE_DIFF_ARGS.to_vec();
        args.extend(["-s", &old_range, &new_range]);
        let out = self.read_diff(toplevel, &args, cancel)?;
        let mut pairs = parse_pairs(&out.stdout_text());
        // Newest first, as History lists them.
        pairs.reverse();
        let ranges = [old_range.as_str(), new_range.as_str()];
        let (commits, pairs) = self.pair_commits(toplevel, pairs, ranges, cancel)?;
        comparison.commits = commits;
        comparison.pairs = pairs;
        Ok(comparison)
    }

    /// The two ranges to pair: each version since it left the default
    /// branch, else the commits only on each side, else (unrelated
    /// histories) everything each side has.
    fn version_ranges(
        &self,
        toplevel: &Path,
        old: &str,
        new: &str,
        default_base: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<(String, String), GitError> {
        let base = match default_base {
            Some(base) if !base.starts_with('-') => self.resolve(toplevel, base, cancel)?,
            _ => None,
        };
        if let Some(base) = base {
            let old_fork = self.merge_base_of(toplevel, old, &base, cancel)?;
            let new_fork = self.merge_base_of(toplevel, new, &base, cancel)?;
            if let (Some(old_fork), Some(new_fork)) = (old_fork, new_fork) {
                // A side on the default branch has nothing of its own.
                if old_fork != old && new_fork != new {
                    return Ok((format!("{old_fork}..{old}"), format!("{new_fork}..{new}")));
                }
            }
        }
        Ok(match self.merge_base_of(toplevel, old, new, cancel)? {
            Some(fork) => (format!("{fork}..{old}"), format!("{fork}..{new}")),
            None => (old.to_owned(), new.to_owned()),
        })
    }

    fn merge_base_of(
        &self,
        toplevel: &Path,
        a: &str,
        b: &str,
        cancel: &CancelToken,
    ) -> Result<Option<String>, GitError> {
        match self.read(toplevel, &["merge-base", a, b], cancel) {
            Ok(out) => Ok(Some(out.stdout_text().trim().to_owned()).filter(|s| !s.is_empty())),
            Err(err) if err.exit_code == Some(1) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Commits of `range` that range-diff pairs (it leaves merges out).
    fn count_range(
        &self,
        toplevel: &Path,
        range: &str,
        cancel: &CancelToken,
    ) -> Result<u32, GitError> {
        let args = ["rev-list", "--count", "--no-merges", range, "--"];
        let out = self.read(toplevel, &args, cancel)?;
        let text = out.stdout_text();
        text.trim()
            .parse()
            .map_err(|_| GitError::new(args.join(" "), GitErrorKind::UnexpectedOutput, text.trim()))
    }

    /// Each pair's commit as Compare lists it (the new version's, or the
    /// old one's when dropped), with the pairs whose commit could be read.
    fn pair_commits(
        &self,
        toplevel: &Path,
        pairs: Vec<VersionPair>,
        ranges: [&str; 2],
        cancel: &CancelToken,
    ) -> Result<(Vec<crate::compare::CompareCommit>, Vec<VersionPair>), GitError> {
        if pairs.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        // Every listed commit as a right-side entry of the side log.
        let format = SIDE_LOG_FORMAT.replacen("%m", ">", 1);
        let mut args: Vec<&str> = vec![
            "log",
            "-z",
            "--no-walk=unsorted",
            "--no-color",
            "--no-show-signature",
            "--encoding=UTF-8",
            &format,
        ];
        args.extend(pairs.iter().map(VersionPair::shown));
        args.push("--");
        let out = self.read(toplevel, &args, cancel)?;
        let read = parse_side_log(&out.stdout);
        // What HEAD lacks among them (Cherry-pick and Revert need it).
        let missing: std::collections::HashSet<String> =
            match self.resolve(toplevel, "HEAD", cancel)? {
                Some(head) => {
                    let not_head = format!("^{head}");
                    let args = ["rev-list", ranges[0], ranges[1], &not_head, "--"];
                    let out = self.read(toplevel, &args, cancel)?;
                    out.stdout_text().lines().map(str::to_owned).collect()
                }
                None => read.iter().map(|c| c.oid.clone()).collect(),
            };
        let mut commits = Vec::with_capacity(pairs.len());
        let mut kept = Vec::with_capacity(pairs.len());
        for pair in pairs {
            let Some(mut commit) = read.iter().find(|c| c.oid == pair.shown()).cloned() else {
                continue;
            };
            commit.only = if pair.kind == PairKind::Dropped {
                OnlyOn::Left
            } else {
                OnlyOn::Right
            };
            commit.in_head = !missing.contains(&commit.oid);
            commits.push(commit);
            kept.push(pair);
        }
        Ok((commits, kept))
    }

    /// An edited commit's interdiff between versions `old` and `new`: one
    /// file per section whose patches differ (the message first, at
    /// [`crate::range_diff::MESSAGE_PATH`]).
    pub(super) fn compare_interdiff_impl(
        &self,
        toplevel: &Path,
        old: &str,
        new: &str,
        cancel: &CancelToken,
    ) -> Result<Comparison, GitError> {
        let side = |oid: &str| ResolvedSide {
            spec: oid.to_owned(),
            kind: SideKind::Commit,
            full_name: None,
            oid: Some(oid.to_owned()),
            subject: None,
        };
        let sections = self.interdiff_sections(toplevel, old, new, cancel)?;
        let files: Vec<CompareFile> = sections
            .iter()
            .filter(|s| s.changed())
            .map(|s| CompareFile {
                change: s.change,
                path: s.path.clone(),
                original_path: s.original_path.clone(),
                stats: Some(s.counts()),
                untracked: false,
            })
            .collect();
        let mut comparison = Comparison {
            left: side(old),
            right: side(new),
            mode: CompareMode::Versions,
            default_mode: CompareMode::Versions,
            merge_base: None,
            base: old.to_owned(),
            only_right: 1,
            only_left: 1,
            files,
            additions: 0,
            deletions: 0,
            commits: Vec::new(),
            commits_truncated: false,
            pairs: Vec::new(),
            versions_capped: false,
            interdiff: true,
        };
        comparison.count_lines();
        Ok(comparison)
    }

    pub(super) fn interdiff_sections(
        &self,
        toplevel: &Path,
        old: &str,
        new: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<InterdiffSection>, GitError> {
        for oid in [old, new] {
            if oid.is_empty() || oid.starts_with('-') {
                return Err(not_versions("missing commit"));
            }
        }
        let (old_range, new_range) = (format!("{old}^!"), format!("{new}^!"));
        let mut args = RANGE_DIFF_ARGS.to_vec();
        args.extend([FORCE_PAIR, WHOLE_CONTEXT, &old_range, &new_range]);
        let out = self.read_diff(toplevel, &args, cancel)?;
        Ok(parse_interdiff(&out.stdout_text()))
    }

    /// The diff of [`crate::diff::DiffKind::Interdiff`]: one section of the
    /// interdiff (an empty one when the patches agree there).
    pub(super) fn interdiff_diff(
        &self,
        toplevel: &Path,
        target: &DiffTarget,
        limit: Option<usize>,
        cancel: &CancelToken,
    ) -> Result<FileDiff, GitError> {
        let (new, old) = match &target.commit {
            Some(side) => (
                side.oid.as_str(),
                side.parent.as_deref().unwrap_or_default(),
            ),
            None => ("", ""),
        };
        let sections = self.interdiff_sections(toplevel, old, new, cancel)?;
        let Some(section) = sections.into_iter().find(|s| s.path == target.path) else {
            return Ok(FileDiff::default());
        };
        let bytes: usize = section.lines.iter().map(|l| l.text.len() + 2).sum();
        if limit.is_some_and(|limit| bytes > limit) {
            return Ok(FileDiff::too_large(bytes));
        }
        section
            .file_diff()
            .map_err(|err| unexpected(&["range-diff"], err))
    }
}
