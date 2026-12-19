//! Reset to here (UX.md Reset to here): moving the current branch (or a
//! detached HEAD) to another commit, keeping or discarding the changes it
//! leaves, and what undoing it needs.

/// What happens to the changes the reset leaves behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetMode {
    /// `--soft`: the left commits' changes stay staged.
    KeepStaged,
    /// `--mixed`: they become local (unstaged) changes.
    KeepChanges,
    /// `--hard`: the working tree matches the commit; local changes go on a
    /// shelf first.
    Discard,
}

impl ResetMode {
    pub fn id(self) -> &'static str {
        match self {
            Self::KeepStaged => "keep_staged",
            Self::KeepChanges => "keep_changes",
            Self::Discard => "discard",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "keep_staged" => Some(Self::KeepStaged),
            "keep_changes" => Some(Self::KeepChanges),
            "discard" => Some(Self::Discard),
            _ => None,
        }
    }

    /// git's `reset` flag.
    pub fn flag(self) -> &'static str {
        match self {
            Self::KeepStaged => "--soft",
            Self::KeepChanges => "--mixed",
            Self::Discard => "--hard",
        }
    }

    /// The `reset` flag that takes HEAD back after this reset with what is
    /// local now intact: `--soft` keeps the staged changes and `--mixed`
    /// brings back the left commits' tree as the index (local edits stay).
    /// `None` after a discard (a clean tree, the changes on a shelf): HEAD
    /// moves back as a checkout would, files too, keeping what was staged
    /// since (`GitBackend::reset_keep`).
    pub fn undo_flag(self) -> Option<&'static str> {
        match self {
            Self::KeepStaged => Some("--soft"),
            Self::KeepChanges => Some("--mixed"),
            Self::Discard => None,
        }
    }
}

/// What resetting HEAD to a commit would do, for the dialog.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResetCheck {
    /// The commit-ish asked about, as given.
    pub target: String,
    /// The commit it names.
    pub oid: String,
    /// Commits HEAD has that the target lacks (the branch leaves them).
    pub leaving: u32,
    /// Commits the target has that HEAD lacks (the branch gains them).
    pub gaining: u32,
    /// Of the left commits, those on the branch's upstream (a force push
    /// follows).
    pub pushed: u32,
}

/// A reset made here, for the undo strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetDone {
    pub mode: ResetMode,
    /// The shelf a discard left local changes on, restored by undo.
    pub shelf: Option<String>,
    /// The branch's upstream commit when the reset ran: the undo is offered
    /// until it moves (a push).
    pub upstream: Option<String>,
}

/// Longer subjects are cut with "…" where a commit is named in a line
/// (as `ShortHash.SUBJECT_LENGTH` in the UI).
pub const SUBJECT_LENGTH: usize = 50;

/// How a reset names its target: its subject's first line cut to
/// [`SUBJECT_LENGTH`] with "…", or the short hash when it has none.
pub fn target_name(target: &str, subject: &str) -> String {
    let line = subject.trim().lines().next().unwrap_or_default().trim();
    if line.is_empty() {
        return target.chars().take(7).collect();
    }
    if line.chars().count() <= SUBJECT_LENGTH {
        return line.to_owned();
    }
    let cut: String = line.chars().take(SUBJECT_LENGTH - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The name of the shelf a discard leaves local changes on: "Before reset
/// to “subject”", or the short hash without a subject.
pub fn shelf_name(target: &str, subject: &str) -> String {
    let name = target_name(target, subject);
    if subject.trim().is_empty() {
        format!("Before reset to {name}")
    } else {
        format!("Before reset to “{name}”")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip_and_map_to_flags() {
        for mode in [
            ResetMode::KeepStaged,
            ResetMode::KeepChanges,
            ResetMode::Discard,
        ] {
            assert_eq!(ResetMode::from_id(mode.id()), Some(mode));
        }
        assert_eq!(ResetMode::from_id("hard"), None);
        assert_eq!(ResetMode::KeepStaged.flag(), "--soft");
        assert_eq!(ResetMode::KeepChanges.flag(), "--mixed");
        assert_eq!(ResetMode::Discard.flag(), "--hard");
        assert_eq!(ResetMode::KeepStaged.undo_flag(), Some("--soft"));
        assert_eq!(ResetMode::Discard.undo_flag(), None);
    }

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn shelf_names_the_subject() {
        assert_eq!(
            shelf_name(OID, "Fix the login timeout\n\nBody"),
            "Before reset to “Fix the login timeout”"
        );
    }

    #[test]
    fn shelf_without_a_subject_names_the_short_hash() {
        assert_eq!(shelf_name(OID, "  "), "Before reset to 0123456");
    }

    #[test]
    fn long_subjects_are_cut() {
        let long = "word ".repeat(20);
        let name = target_name(OID, &long);
        assert_eq!(name.chars().count(), SUBJECT_LENGTH);
        assert!(name.ends_with("word…"), "{name}");
        assert_eq!(target_name(OID, "Short"), "Short");
    }
}
