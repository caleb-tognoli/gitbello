//! Save as patch: a diff or commits as the text `git apply` and `git am`
//! read, written to a file (see `docs/COMPARE.md` § Actions). Commits are
//! `git format-patch` mails (author, date and message kept); a comparison or
//! one file is a plain `git diff`. Both carry binary files in full.

use std::path::PathBuf;

/// What a patch holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchSource {
    /// `git diff` from `base` to `right`, or to the working tree when
    /// `right` is `None` (its untracked files as new files); only `paths`
    /// unless empty.
    Diff {
        base: String,
        right: Option<String>,
        paths: Vec<PathBuf>,
    },
    /// The `git format-patch` mails of these commits, in this order (merge
    /// commits have none and are refused).
    Commits(Vec<String>),
}

/// What Compare saves as a patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComparePatch {
    /// Everything the comparison shows (All changes).
    All,
    /// Files (one, or a folder's) as the shown comparison (or the commit
    /// narrowed to) has them.
    Files(Vec<PathBuf>),
}

/// Job label of a save.
pub const SAVE_PATCH_JOB_LABEL: &str = "save patch";

/// Characters of a subject kept in a commit patch's file name, as
/// `git format-patch` keeps.
const NAME_CHARS: usize = 52;

/// The file name `git format-patch` gives the first commit of a series:
/// `0001-<subject as a slug>.patch`.
pub fn commit_file_name(subject: &str) -> String {
    let slug = slug(subject);
    if slug.is_empty() {
        return "0001.patch".to_owned();
    }
    format!("0001-{slug}.patch")
}

/// A comparison's file name: `<left>-vs-<right>.patch`.
pub fn comparison_file_name(left: &str, right: &str) -> String {
    let (left, right) = (slug(left), slug(right));
    match (left.is_empty(), right.is_empty()) {
        (true, true) => "changes.patch".to_owned(),
        (false, true) => format!("{left}.patch"),
        (true, false) => format!("{right}.patch"),
        (false, false) => format!("{left}-vs-{right}.patch"),
    }
}

/// One file's patch name: its name with `.patch` added.
pub fn file_patch_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name: String = name
        .chars()
        .map(|c| if unsafe_in_name(c) { '-' } else { c })
        .collect();
    if name.is_empty() {
        return "changes.patch".to_owned();
    }
    format!("{name}.patch")
}

/// Letters, digits, `.` and `_` kept, every other run as one `-`, with no
/// `-` or `.` at either end, at most [`NAME_CHARS`] characters (like
/// `git format-patch`; non-ASCII letters are kept).
fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in text.chars() {
        if c.is_alphanumeric() || c == '.' || c == '_' {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
        if out.chars().count() >= NAME_CHARS {
            break;
        }
    }
    out.trim_matches(['-', '.']).to_owned()
}

/// Characters Windows, macOS or Linux refuse in a file name.
fn unsafe_in_name(c: char) -> bool {
    c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_names_follow_format_patch() {
        assert_eq!(
            commit_file_name("Improve login"),
            "0001-Improve-login.patch"
        );
        assert_eq!(
            commit_file_name("fix(core): keep the stash order"),
            "0001-fix-core-keep-the-stash-order.patch"
        );
        assert_eq!(commit_file_name("Ünïcode ok"), "0001-Ünïcode-ok.patch");
        assert_eq!(commit_file_name("...!!"), "0001.patch");
        let long = commit_file_name(&"word ".repeat(30));
        assert!(
            long.chars().count() <= "0001-.patch".len() + NAME_CHARS,
            "{long}"
        );
        assert!(!long.contains("-.patch"), "{long}");
    }

    #[test]
    fn comparison_names_name_both_sides() {
        assert_eq!(
            comparison_file_name("main", "feature/login"),
            "main-vs-feature-login.patch"
        );
        assert_eq!(
            comparison_file_name("main", "Working copy"),
            "main-vs-Working-copy.patch"
        );
        assert_eq!(comparison_file_name("", "topic"), "topic.patch");
        assert_eq!(comparison_file_name("", ""), "changes.patch");
    }

    #[test]
    fn file_names_keep_the_name() {
        assert_eq!(file_patch_name("src/login.rs"), "login.rs.patch");
        assert_eq!(file_patch_name("docs\\a b.md"), "a b.md.patch");
        assert_eq!(file_patch_name("odd:name?.txt"), "odd-name-.txt.patch");
        assert_eq!(file_patch_name(""), "changes.patch");
    }
}
