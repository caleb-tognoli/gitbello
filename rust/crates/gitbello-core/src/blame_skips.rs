//! Commits blame skips (`git blame --ignore-rev`): a reformat or a bulk
//! rename stops hiding who wrote each line.
//!
//! Two sources make the set:
//! - **Listed:** the repository's `.git-blame-ignore-revs` at the worktree
//!   root and every `blame.ignoreRevsFile` of git's config, read by
//!   gitbello (blame runs with `--no-ignore-revs-file` so git reads none
//!   itself) and resolved to full commit hashes.
//! - **Choices:** the user's own, in `<common dir>/gitbello/blame-skips`
//!   (shared by every worktree, never committed): `skip <oid>` lines add a
//!   commit, `keep <oid>` lines take a listed one back.
//!
//! The skipped set is the listed commits not kept, plus the skipped ones.

use crate::files;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::git::{GitError, GitErrorKind};

/// The ignore file git hosts read by convention, at the worktree root.
pub const IGNORE_REVS_FILE: &str = ".git-blame-ignore-revs";
/// gitbello's folder in the common dir.
const DIR: &str = "gitbello";
/// The user's choices, in [`DIR`].
const CHOICES_FILE: &str = "blame-skips";

/// The user's own skips and the listed commits they took back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkipChoices {
    pub skip: BTreeSet<String>,
    pub keep: BTreeSet<String>,
}

impl SkipChoices {
    /// Reads `skip <oid>` and `keep <oid>` lines; anything else is ignored.
    pub fn parse(text: &str) -> Self {
        let mut choices = Self::default();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let (Some(kind), Some(oid), None) = (words.next(), words.next(), words.next()) else {
                continue;
            };
            if !is_full_oid(oid) {
                continue;
            }
            match kind {
                "skip" => {
                    choices.skip.insert(oid.to_owned());
                }
                "keep" => {
                    choices.keep.insert(oid.to_owned());
                }
                _ => {}
            }
        }
        choices
    }

    pub fn encode(&self) -> String {
        let mut text = String::new();
        for oid in &self.skip {
            text.push_str(&format!("skip {oid}\n"));
        }
        for oid in &self.keep {
            text.push_str(&format!("keep {oid}\n"));
        }
        text
    }

    pub fn is_empty(&self) -> bool {
        self.skip.is_empty() && self.keep.is_empty()
    }

    /// Skips commit `oid` (`skip`) or takes it back. `listed`: an ignore
    /// file names it, so taking it back is a `keep`.
    pub fn set(&mut self, oid: &str, skip: bool, listed: bool) {
        self.skip.remove(oid);
        self.keep.remove(oid);
        if skip && !listed {
            self.skip.insert(oid.to_owned());
        } else if !skip && listed {
            self.keep.insert(oid.to_owned());
        }
    }
}

/// The commits a blame skips.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlameSkips {
    /// Every skipped commit, by full hash.
    pub oids: BTreeSet<String>,
    /// Those an ignore file names (the rest are the user's).
    pub listed: BTreeSet<String>,
    /// Commits an ignore file names, skipped or kept: un-skipping one is a
    /// `keep`.
    pub named: BTreeSet<String>,
}

impl BlameSkips {
    /// The listed commits not kept, plus the user's skips.
    pub fn new(named: BTreeSet<String>, choices: &SkipChoices) -> Self {
        let listed: BTreeSet<String> = named.difference(&choices.keep).cloned().collect();
        let oids = listed.union(&choices.skip).cloned().collect();
        Self {
            oids,
            listed,
            named,
        }
    }

    pub fn contains(&self, oid: &str) -> bool {
        self.oids.contains(oid)
    }

    pub fn is_empty(&self) -> bool {
        self.oids.is_empty()
    }
}

fn is_full_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The revisions an ignore file names: a revision per line, `#` comments
/// and blank lines left out (git's `oidset_parse_file` format).
pub fn parse_ignore_revs(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.split('#').next().unwrap_or_default().trim();
            (!line.is_empty() && !line.starts_with('-')).then(|| line.to_owned())
        })
        .collect()
}

fn choices_path(common_dir: &Path) -> PathBuf {
    common_dir.join(DIR).join(CHOICES_FILE)
}

fn io_error(what: &str, path: &Path, err: std::io::Error) -> GitError {
    GitError::new(
        format!("{what} {}", path.display()),
        GitErrorKind::Io,
        err.to_string(),
    )
}

/// The user's choices saved for the repository whose common dir is
/// `common_dir` (none when nothing is saved).
pub fn read_choices(common_dir: &Path) -> Result<SkipChoices, GitError> {
    let path = choices_path(common_dir);
    match files::read_to_string(&path) {
        Ok(text) => Ok(SkipChoices::parse(&text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(SkipChoices::default()),
        Err(err) => Err(io_error("read", &path, err)),
    }
}

/// Saves `choices`; with none left the file goes.
pub fn write_choices(common_dir: &Path, choices: &SkipChoices) -> Result<(), GitError> {
    let path = choices_path(common_dir);
    if choices.is_empty() {
        return match files::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                Err(io_error("remove", &path, err))
            }
            _ => Ok(()),
        };
    }
    let dir = common_dir.join(DIR);
    files::create_dir_all(&dir).map_err(|err| io_error("create", &dir, err))?;
    let temp = dir.join(format!("{CHOICES_FILE}.tmp"));
    files::write(&temp, choices.encode()).map_err(|err| io_error("write", &temp, err))?;
    files::rename(&temp, &path).map_err(|err| io_error("write", &path, err))
}

/// Skips commit `oid` in every blame of the repository, or takes it back
/// (`listed`: an ignore file names it).
pub fn set_skip(common_dir: &Path, oid: &str, skip: bool, listed: bool) -> Result<(), GitError> {
    if !is_full_oid(oid) {
        return Err(GitError::new(
            "skip blame commit",
            GitErrorKind::UnknownRevision,
            format!("not a full commit hash: `{oid}`"),
        ));
    }
    let mut choices = read_choices(common_dir)?;
    choices.set(oid, skip, listed);
    write_choices(common_dir, &choices)
}

/// Drops the user's skips and keeps: blame skips what the ignore files
/// name again.
pub fn clear(common_dir: &Path) -> Result<(), GitError> {
    write_choices(common_dir, &SkipChoices::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const A: &str = "fc1bac6b57a99cefe2c0febbe57bd19bd3e03ab9";
    const B: &str = "c50fbb2dd225e7e82abba4380423ae105089f4d7";
    const C: &str = "e9019fcafe0040228b8631c30f97ae1adb61bcdc";

    fn set(oids: &[&str]) -> BTreeSet<String> {
        oids.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn ignore_files_skip_comments_and_blank_lines() {
        let text = format!("# Reformat\n{A}\n\n  {B}  # rename\n-bad\nabc1234\n");
        assert_eq!(parse_ignore_revs(&text), [A, B, "abc1234"]);
    }

    #[test]
    fn choices_round_trip_and_ignore_bad_lines() {
        let text = format!("skip {A}\nkeep {B}\nskip short\nother {C}\nskip {C} extra\n");
        let choices = SkipChoices::parse(&text);
        assert_eq!(choices.skip, set(&[A]));
        assert_eq!(choices.keep, set(&[B]));
        assert_eq!(SkipChoices::parse(&choices.encode()), choices);
    }

    #[test]
    fn the_skipped_set_is_listed_not_kept_plus_skipped() {
        let mut choices = SkipChoices::default();
        choices.set(A, true, false);
        choices.set(B, false, true);
        let skips = BlameSkips::new(set(&[B, C]), &choices);
        assert_eq!(skips.oids, set(&[A, C]));
        assert_eq!(skips.listed, set(&[C]));
        assert!(skips.contains(A) && !skips.contains(B));
    }

    #[test]
    fn taking_a_commit_back_undoes_what_skipping_did() {
        let mut choices = SkipChoices::default();
        choices.set(A, true, false);
        choices.set(A, false, false);
        assert!(choices.is_empty(), "an own skip taken back leaves nothing");
        choices.set(B, false, true);
        choices.set(B, true, true);
        assert!(
            choices.is_empty(),
            "a listed commit skipped again drops its keep"
        );
    }

    #[test]
    fn choices_are_saved_in_the_common_dir() {
        let dir = std::env::temp_dir().join(format!("gitbello-skips-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        assert_eq!(read_choices(&dir).expect("read"), SkipChoices::default());
        set_skip(&dir, A, true, false).expect("skip");
        set_skip(&dir, B, false, true).expect("keep");
        let read = read_choices(&dir).expect("read");
        assert_eq!((read.skip, read.keep), (set(&[A]), set(&[B])));
        assert!(
            set_skip(&dir, "abc", true, false).is_err(),
            "only full hashes"
        );
        clear(&dir).expect("clear");
        assert!(!choices_path(&dir).exists(), "nothing left, no file");
        let _ = fs::remove_dir_all(&dir);
    }
}
