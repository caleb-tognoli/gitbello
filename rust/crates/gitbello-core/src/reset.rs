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

    /// The flag that takes HEAD back after this reset with what is local
    /// now intact: `--soft` keeps the staged changes, `--mixed` brings back
    /// the left commits' tree as the index (local edits stay), and after a
    /// discard (a clean tree, the changes on a shelf) `--keep` moves the
    /// files too.
    pub fn undo_flag(self) -> &'static str {
        match self {
            Self::KeepStaged => "--soft",
            Self::KeepChanges => "--mixed",
            Self::Discard => "--keep",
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

/// The name of the shelf a discard leaves local changes on.
pub fn shelf_name(target: &str) -> String {
    let short: String = target.chars().take(7).collect();
    format!("Before reset to {short}")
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
        assert_eq!(ResetMode::Discard.undo_flag(), "--keep");
    }

    #[test]
    fn shelf_names_the_short_hash() {
        assert_eq!(
            shelf_name("0123456789abcdef0123456789abcdef01234567"),
            "Before reset to 0123456"
        );
    }
}
