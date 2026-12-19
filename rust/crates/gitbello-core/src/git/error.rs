use thiserror::Error;

/// A failed git invocation (ARCHITECTURE §3.2). `kind` lets the UI offer specific fixes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("git {command}: {kind}{}", stderr_suffix(.stderr))]
pub struct GitError {
    /// The git arguments, for display and logging (without the global flags).
    pub command: String,
    /// Exit code, when the process ran and exited normally.
    pub exit_code: Option<i32>,
    /// Captured stderr, or a description of the I/O failure.
    pub stderr: String,
    pub kind: GitErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Error)]
#[non_exhaustive]
pub enum GitErrorKind {
    #[error("git executable not found")]
    GitNotFound,
    #[error("git is older than the supported minimum")]
    VersionTooOld,
    #[error("could not start git")]
    Spawn,
    #[error("I/O error while talking to git")]
    Io,
    #[error("not a git repository")]
    NotARepository,
    #[error("authentication failed")]
    AuthFailed,
    #[error("rejected: not a fast-forward")]
    NonFastForward,
    #[error("conflict")]
    Conflict,
    #[error("another git process holds a lock")]
    LockExists,
    #[error("cancelled")]
    Cancelled,
    #[error("unexpected git output")]
    UnexpectedOutput,
    #[error("the file changed since it was shown")]
    Stale,
    #[error("local changes would be overwritten")]
    LocalChanges,
    #[error("branches have diverged")]
    Diverged,
    #[error("no upstream branch")]
    NoUpstream,
    #[error("no remote configured")]
    NoRemote,
    #[error("branch is not fully merged")]
    NotFullyMerged,
    #[error("branch is checked out in another worktree")]
    CheckedOutElsewhere,
    #[error("already exists")]
    AlreadyExists,
    /// A program runs files from a worktree being deleted; nothing was
    /// deleted (Windows only).
    #[error("a program is running files from the worktree")]
    InUse,
    /// git unregistered a worktree but could not delete all of its folder.
    #[error("the worktree's folder could not be fully deleted")]
    FolderLeft,
    /// An ignore rule matches tracked files and the caller asked to decide
    /// about them first; nothing was written.
    #[error("the rule matches tracked files")]
    TrackedMatches,
    /// A revision that does not name a commit (Compare's sides).
    #[error("unknown revision")]
    UnknownRevision,
    /// A pre-commit or commit-msg hook refused the commit (its output is
    /// in stderr); committing again with `--no-verify` skips it.
    #[error("a hook rejected the commit")]
    HookRejected,
    /// git could not sign the commit (gpg or ssh-keygen failed: a missing
    /// or locked key, no gpg); committing again with `-c
    /// commit.gpgsign=false` makes it unsigned.
    #[error("the commit could not be signed")]
    SigningFailed,
    /// git refuses a repository owned by another account
    /// (`safe.directory`); [`GitError::safe_directory`] is the folder to trust.
    #[error("the folder is not trusted")]
    UnsafeRepository,
    /// A folder picked as a worktree's new place is not that worktree
    /// (stderr says what it is instead); nothing was changed.
    #[error("wrong folder")]
    WrongWorktree,
    /// git has no name or email to commit with.
    #[error("no name and email to commit with")]
    IdentityUnknown,
    #[error("git failed")]
    Other,
}

/// Whether git says it could not sign a commit: gpg's own words, or a
/// commit object it could not write with a signing tool named beside it.
fn signing_failed(stdout: &str, stderr: &str) -> bool {
    let text = format!("{stdout}\n{stderr}");
    if text.contains("failed to sign the data") {
        return true;
    }
    let lower = text.to_lowercase();
    lower.contains("failed to write commit object")
        && ["sign", "ssh-keygen", "public key", "gpg"]
            .iter()
            .any(|word| lower.contains(word))
}

/// `'a b'` → `a b` (git quotes a path for the shell when it needs to,
/// `'\''` standing for a quote); anything else as it is.
fn shell_unquote(value: &str) -> String {
    match value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        Some(inner) => inner.replace("'\''", "'"),
        None => value.to_owned(),
    }
}

fn stderr_suffix(stderr: &str) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!(": {trimmed}")
    }
}

impl GitError {
    pub fn new(command: impl Into<String>, kind: GitErrorKind, stderr: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            exit_code: None,
            stderr: stderr.into(),
            kind,
        }
    }

    /// The `safe.directory` value git suggests for an
    /// [`GitErrorKind::UnsafeRepository`] error (the folder as git spells it),
    /// else the folder named in "dubious ownership in repository at '…'".
    pub fn safe_directory(&self) -> Option<String> {
        if self.kind != GitErrorKind::UnsafeRepository {
            return None;
        }
        let suggested = self.stderr.lines().find_map(|line| {
            line.trim()
                .strip_prefix("git config --global --add safe.directory ")
                .map(|v| shell_unquote(v.trim()))
        });
        suggested
            .or_else(|| {
                let at = self.stderr.find("repository at '")? + "repository at '".len();
                let rest = &self.stderr[at..];
                Some(rest[..rest.find('\'')?].to_owned())
            })
            .filter(|v| !v.is_empty())
    }

    /// Builds the error for a git process that exited unsuccessfully.
    pub fn from_exit(
        command: impl Into<String>,
        exit_code: Option<i32>,
        stdout: &[u8],
        stderr: &[u8],
    ) -> Self {
        let stderr = String::from_utf8_lossy(stderr).into_owned();
        let kind = GitErrorKind::classify(&String::from_utf8_lossy(stdout), &stderr);
        Self {
            command: command.into(),
            exit_code,
            stderr,
            kind,
        }
    }
}

impl GitErrorKind {
    /// Classifies a failure from git's output. Relies on `LC_ALL=C`, which the
    /// runner always sets.
    pub fn classify(stdout: &str, stderr: &str) -> Self {
        let has = |needle: &str| stderr.contains(needle) || stdout.contains(needle);
        if has("detected dubious ownership in repository") {
            Self::UnsafeRepository
        } else if has("Author identity unknown")
            || has("empty ident name")
            || has("unable to auto-detect email address")
        {
            Self::IdentityUnknown
        } else if signing_failed(stdout, stderr) {
            Self::SigningFailed
        } else if has("not a git repository") {
            Self::NotARepository
        } else if has(".lock': File exists") || has(".lock': file exists") {
            Self::LockExists
        } else if has("Authentication failed")
            || has("could not read Username")
            || has("could not read Password")
            || has("terminal prompts disabled")
            || has("Permission denied (publickey")
        {
            Self::AuthFailed
        } else if has("[rejected]") && (has("non-fast-forward") || has("fetch first")) {
            Self::NonFastForward
        } else if has("CONFLICT")
            || has("needs merge")
            || has("you need to resolve your current index first")
        {
            Self::Conflict
        } else if has("would be overwritten by")
            || has("not uptodate. Cannot merge")
            || has("Please commit your changes or stash them")
            || has("You have unstaged changes")
            || has("Your index contains uncommitted changes")
        {
            Self::LocalChanges
        } else if has("Not possible to fast-forward") || has("Diverging branches") {
            Self::Diverged
        } else if has("has no upstream branch") || has("There is no tracking information") {
            Self::NoUpstream
        } else if has("No configured push destination") {
            Self::NoRemote
        } else if has("is not fully merged") {
            Self::NotFullyMerged
        } else if has("checked out at '") || has("used by worktree at '") {
            Self::CheckedOutElsewhere
        } else if has("already exists") {
            Self::AlreadyExists
        } else {
            Self::Other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_captured_output() {
        let cases = [
            (
                "",
                "error: cannot run gitbello-no-gpg: No such file or directory\nerror: gpg failed to sign the data\nfatal: failed to write commit object\n",
                GitErrorKind::SigningFailed,
            ),
            (
                "",
                "error: Couldn't load public key C:/k.pub: No such file or directory?\n\nfatal: failed to write commit object\n",
                GitErrorKind::SigningFailed,
            ),
            (
                "",
                "error: insufficient permission for adding an object to repository database .git/objects\nfatal: failed to write commit object\n",
                GitErrorKind::Other,
            ),
            (
                "",
                "fatal: not a git repository (or any of the parent directories): .git\n",
                GitErrorKind::NotARepository,
            ),
            (
                "",
                "fatal: Unable to create '/r/.git/index.lock': File exists.\n\nAnother git process seems to be running",
                GitErrorKind::LockExists,
            ),
            (
                "",
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled\n",
                GitErrorKind::AuthFailed,
            ),
            (
                "",
                "git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.",
                GitErrorKind::AuthFailed,
            ),
            (
                "",
                "To ../remote.git\n ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs",
                GitErrorKind::NonFastForward,
            ),
            (
                "",
                " ! [rejected]        main -> main (non-fast-forward)\n",
                GitErrorKind::NonFastForward,
            ),
            (
                "Auto-merging a.txt\nCONFLICT (content): Merge conflict in a.txt\nAutomatic merge failed",
                "",
                GitErrorKind::Conflict,
            ),
            (
                "",
                "error: Your local changes to the following files would be overwritten by checkout:\n\tapp.txt\nPlease commit your changes or stash them before you switch branches.\nAborting\n",
                GitErrorKind::LocalChanges,
            ),
            (
                "",
                "error: The following untracked working tree files would be overwritten by checkout:\n\tnew.txt\n",
                GitErrorKind::LocalChanges,
            ),
            (
                "",
                "error: Entry 'app.txt' not uptodate. Cannot merge.\n",
                GitErrorKind::LocalChanges,
            ),
            (
                "",
                "hint: Diverging branches can't be fast-forwarded, you need to either:\nfatal: Not possible to fast-forward, aborting.\n",
                GitErrorKind::Diverged,
            ),
            (
                "",
                "fatal: The current branch topic has no upstream branch.\nTo push the current branch and set the remote as upstream, use\n",
                GitErrorKind::NoUpstream,
            ),
            (
                "",
                "There is no tracking information for the current branch.\nPlease specify which branch you want to merge with.\n",
                GitErrorKind::NoUpstream,
            ),
            (
                "",
                "fatal: No configured push destination.\n",
                GitErrorKind::NoRemote,
            ),
            (
                "",
                "error: the branch 'topic' is not fully merged.\nhint: If you are sure you want to delete it, run 'git branch -D topic'\n",
                GitErrorKind::NotFullyMerged,
            ),
            (
                "",
                "fatal: 'feature/login' is already used by worktree at '/tmp/repo-1-feature'\n",
                GitErrorKind::CheckedOutElsewhere,
            ),
            (
                "",
                "error: cannot delete branch 'feature/login' used by worktree at '/tmp/x'\n",
                GitErrorKind::CheckedOutElsewhere,
            ),
            (
                "",
                "fatal: 'feature/login' is already checked out at '/tmp/x'\n",
                GitErrorKind::CheckedOutElsewhere,
            ),
            (
                "",
                "fatal: a branch named 'topic' already exists\n",
                GitErrorKind::AlreadyExists,
            ),
            ("", "fatal: tag 'v1.0' already exists\n", GitErrorKind::AlreadyExists),
            ("", "fatal: bad revision 'nope'\n", GitErrorKind::Other),
            ("", WINDOWS_DUBIOUS, GitErrorKind::UnsafeRepository),
            ("", LINUX_DUBIOUS, GitErrorKind::UnsafeRepository),
            ("", NO_IDENTITY, GitErrorKind::IdentityUnknown),
            (
                "",
                "fatal: empty ident name (for <sam@example.com>) not allowed\n",
                GitErrorKind::IdentityUnknown,
            ),
        ];
        for (stdout, stderr, expected) in cases {
            assert_eq!(
                GitErrorKind::classify(stdout, stderr),
                expected,
                "{stderr}{stdout}"
            );
        }
    }

    /// git 2.53 on Windows, `git status` in a folder another account owns.
    const WINDOWS_DUBIOUS: &str =
        "fatal: detected dubious ownership in repository at 'D:/shared/tools'
'D:/shared/tools' is owned by:
	BUILTIN/Administrators (S-1-5-32-544)
but the current user is:
	PC/sam (S-1-5-21-1-2-3-1001)
To add an exception for this directory, call:

	git config --global --add safe.directory D:/shared/tools
";
    /// git 2.43 on Linux, a folder another user owns.
    const LINUX_DUBIOUS: &str =
        "fatal: detected dubious ownership in repository at '/srv/repos/my tools'
To add an exception for this directory, call:

	git config --global --add safe.directory '/srv/repos/my tools'
";
    const NO_IDENTITY: &str = "Author identity unknown

*** Please tell me who you are.

Run

  git config --global user.email \"you@example.com\"
  git config --global user.name \"Your Name\"

to set your account's default identity.
Omit --global to set the identity only in this repository.

fatal: unable to auto-detect email address (got 'sam@PC.(none)')
";

    #[test]
    fn safe_directory_is_the_value_git_suggests() {
        let err = GitError::from_exit("status", Some(128), b"", WINDOWS_DUBIOUS.as_bytes());
        assert_eq!(err.safe_directory().as_deref(), Some("D:/shared/tools"));
        // git quotes a path with spaces for the shell; the folder is inside.
        let err = GitError::from_exit("status", Some(128), b"", LINUX_DUBIOUS.as_bytes());
        assert_eq!(err.safe_directory().as_deref(), Some("/srv/repos/my tools"));
        let err = GitError::new(
            "status",
            GitErrorKind::UnsafeRepository,
            "fatal: detected dubious ownership in repository at '/a/b'
",
        );
        assert_eq!(err.safe_directory().as_deref(), Some("/a/b"));
        let err = GitError::from_exit(
            "status",
            Some(128),
            b"",
            b"fatal: not a git repository
",
        );
        assert_eq!(err.safe_directory(), None);
    }

    #[test]
    fn display_includes_command_kind_and_stderr() {
        let err = GitError::from_exit(
            "log --all",
            Some(128),
            b"",
            b"fatal: not a git repository\n",
        );
        assert_eq!(err.kind, GitErrorKind::NotARepository);
        assert_eq!(err.exit_code, Some(128));
        assert_eq!(
            err.to_string(),
            "git log --all: not a git repository: fatal: not a git repository"
        );
    }
}
