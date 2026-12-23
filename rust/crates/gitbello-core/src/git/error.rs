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
    /// The remote's host could not be reached: no network, a name that does
    /// not resolve, a refused or timed-out connection
    /// ([`GitError::remote_host`] names the host).
    #[error("connection failed")]
    Offline,
    /// The remote answered, but has no repository at that URL (or hides it
    /// from this account).
    #[error("repository not found")]
    RemoteNotFound,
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
    /// An SSH repository's host could not be reached, refused gitbello,
    /// or dropped the connection (`crate::ssh::state` says why).
    #[error("could not reach the SSH host")]
    SshConnect,
    #[error("git failed")]
    Other,
}

/// Each kind's id, for the UI and the action log's file.
const KIND_IDS: [(GitErrorKind, &str); 31] = [
    (GitErrorKind::GitNotFound, "git_not_found"),
    (GitErrorKind::VersionTooOld, "version_too_old"),
    (GitErrorKind::Spawn, "spawn"),
    (GitErrorKind::Io, "io"),
    (GitErrorKind::NotARepository, "not_a_repository"),
    (GitErrorKind::AuthFailed, "auth_failed"),
    (GitErrorKind::NonFastForward, "non_fast_forward"),
    (GitErrorKind::Offline, "offline"),
    (GitErrorKind::RemoteNotFound, "remote_not_found"),
    (GitErrorKind::Conflict, "conflict"),
    (GitErrorKind::LockExists, "lock_exists"),
    (GitErrorKind::Cancelled, "cancelled"),
    (GitErrorKind::UnexpectedOutput, "unexpected_output"),
    (GitErrorKind::Stale, "stale"),
    (GitErrorKind::LocalChanges, "local_changes"),
    (GitErrorKind::Diverged, "diverged"),
    (GitErrorKind::NoUpstream, "no_upstream"),
    (GitErrorKind::NoRemote, "no_remote"),
    (GitErrorKind::NotFullyMerged, "not_fully_merged"),
    (GitErrorKind::CheckedOutElsewhere, "checked_out_elsewhere"),
    (GitErrorKind::AlreadyExists, "already_exists"),
    (GitErrorKind::InUse, "in_use"),
    (GitErrorKind::FolderLeft, "folder_left"),
    (GitErrorKind::WrongWorktree, "wrong_worktree"),
    (GitErrorKind::TrackedMatches, "tracked_matches"),
    (GitErrorKind::UnknownRevision, "unknown_revision"),
    (GitErrorKind::HookRejected, "hook_rejected"),
    (GitErrorKind::SigningFailed, "signing_failed"),
    (GitErrorKind::UnsafeRepository, "unsafe_repository"),
    (GitErrorKind::IdentityUnknown, "identity_unknown"),
    (GitErrorKind::SshConnect, "ssh_connect"),
];

impl GitErrorKind {
    /// A fixed name; "other" for a kind without one.
    pub fn id(self) -> &'static str {
        KIND_IDS
            .iter()
            .find(|(kind, _)| *kind == self)
            .map_or("other", |(_, id)| id)
    }

    /// The kind named `id` ([`Self::Other`] for an unknown one).
    pub fn from_id(id: &str) -> Self {
        KIND_IDS
            .iter()
            .find(|(_, name)| *name == id)
            .map_or(Self::Other, |(kind, _)| *kind)
    }
}

/// What git, curl and ssh say when the remote's host cannot be reached.
const OFFLINE: [&str; 7] = [
    "Could not resolve host",
    "Failed to connect to ",
    "Connection timed out",
    "Operation timed out",
    "Network is unreachable",
    "No route to host",
    "unable to look up ",
];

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

    /// A file read or write that failed while doing `command`:
    /// [`GitErrorKind::SshConnect`] when the file's host could not be
    /// reached, else [`GitErrorKind::Io`].
    pub fn file(command: impl Into<String>, err: &std::io::Error) -> Self {
        let kind = if err.kind() == std::io::ErrorKind::NotConnected {
            GitErrorKind::SshConnect
        } else {
            GitErrorKind::Io
        };
        Self::new(command, kind, err.to_string())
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

    /// Whether git could not lock or replace the index, or replace a file,
    /// because another program had it open or locked: such a hold (an
    /// indexer, a virus scanner, another git command) mostly ends within
    /// moments.
    pub fn is_held(&self) -> bool {
        self.kind == GitErrorKind::LockExists
            || self.stderr.contains("unable to unlink old '")
            || self
                .stderr
                .to_ascii_lowercase()
                .contains("unable to write new index file")
    }

    /// The remote host a fetch, pull or push talked to (`github.com`,
    /// `git.example.com:2222`), as git, curl or ssh name it in stderr;
    /// `None` when stderr names none (a local remote, say).
    pub fn remote_host(&self) -> Option<String> {
        let text = self.stderr.as_str();
        let after = |prefix: &str, end: &[char]| -> Option<String> {
            let at = text.find(prefix)? + prefix.len();
            let rest = &text[at..];
            let host = rest[..rest.find(end).unwrap_or(rest.len())].trim();
            (!host.is_empty()).then(|| host.to_ascii_lowercase())
        };
        // A URL git quotes: `unable to access '…'`, `repository '…' not
        // found`, `could not read Username for '…'`, `Authentication failed
        // for '…'`.
        let quoted_url = || {
            ["unable to access '", "repository '", " for '"]
                .iter()
                .find_map(|prefix| {
                    let at = text.find(prefix)? + prefix.len();
                    let rest = &text[at..];
                    let url = &rest[..rest.find('\'')?];
                    crate::web_links::split_remote_url(url).map(|(_, host, _)| host)
                })
        };
        after("Could not resolve hostname ", &[':', '\n'])
            .or_else(|| after("Could not resolve host: ", &['\n', ' ', ';']))
            .or_else(|| after("Failed to connect to ", &[' ', '\n']))
            .or_else(|| after("connect to host ", &[' ', '\n']))
            .or_else(|| after("unable to look up ", &[' ', '\n']))
            .or_else(quoted_url)
            .or_else(|| {
                // `git@github.com: Permission denied (publickey).`
                let line = text.lines().find(|l| l.contains(": Permission denied"))?;
                let login = line.split(": Permission denied").next()?.trim();
                let host = login.rsplit('@').next()?;
                (!host.is_empty() && !host.contains(' ')).then(|| host.to_ascii_lowercase())
            })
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
        } else if OFFLINE.iter().any(|needle| has(needle))
            || (has("connect to host") && has("Connection refused"))
        {
            Self::Offline
        } else if has("Repository not found")
            || has("does not appear to be a git repository")
            || (has("fatal: repository '") && has("' not found"))
            || has("The project you were looking for could not be found")
        {
            Self::RemoteNotFound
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
    fn a_file_on_a_host_that_dropped_is_a_connect_error() {
        use std::io::ErrorKind::{NotConnected, PermissionDenied};
        for (kind, expected) in [
            (NotConnected, GitErrorKind::SshConnect),
            (PermissionDenied, GitErrorKind::Io),
        ] {
            assert_eq!(GitError::file("read", &kind.into()).kind, expected);
        }
    }

    #[test]
    fn a_file_or_index_another_program_has_open_is_held() {
        for (stderr, held) in [
            (
                "error: unable to unlink old 'b.txt': Invalid argument\n",
                true,
            ),
            ("fatal: unable to write new index file\n", true),
            (
                "fatal: Unable to create 'C:/r/.git/index.lock': File exists.\n",
                true,
            ),
            (
                "error: path 'b.txt' does not have all necessary versions\n",
                false,
            ),
        ] {
            let error = GitError::from_exit("checkout", Some(1), b"", stderr.as_bytes());
            assert_eq!(error.is_held(), held, "{stderr}");
        }
    }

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
            ("", HTTPS_NO_HOST, GitErrorKind::Offline),
            ("", SSH_NO_HOST, GitErrorKind::Offline),
            ("", HTTPS_REFUSED, GitErrorKind::Offline),
            ("", SSH_TIMED_OUT, GitErrorKind::Offline),
            ("", SSH_REFUSED, GitErrorKind::Offline),
            ("", GITHUB_HTTPS_NOT_FOUND, GitErrorKind::RemoteNotFound),
            ("", GITHUB_SSH_NOT_FOUND, GitErrorKind::RemoteNotFound),
            ("", GITLAB_NOT_FOUND, GitErrorKind::RemoteNotFound),
            ("", LOCAL_NOT_FOUND, GitErrorKind::RemoteNotFound),
            ("", GITHUB_BAD_TOKEN, GitErrorKind::AuthFailed),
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

    // Captured from git 2.5x (Windows and Linux) against real hosts.
    const HTTPS_NO_HOST: &str = "fatal: unable to access 'https://github.com/sam/tools.git/': Could not resolve host: github.com\n";
    const SSH_NO_HOST: &str = "ssh: Could not resolve hostname gitlab.com: Name or service not known\r\nfatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\nand the repository exists.\n";
    const HTTPS_REFUSED: &str = "fatal: unable to access 'https://git.example.com:8443/team/app.git/': Failed to connect to git.example.com port 8443 after 2031 ms: Couldn't connect to server\n";
    const SSH_TIMED_OUT: &str = "ssh: connect to host git.example.com port 22: Connection timed out\r\nfatal: Could not read from remote repository.\n";
    const SSH_REFUSED: &str = "ssh: connect to host 10.0.0.7 port 2222: Connection refused\r\nfatal: Could not read from remote repository.\n";
    const GITHUB_HTTPS_NOT_FOUND: &str = "remote: Repository not found.\nfatal: repository 'https://github.com/sam/gone.git/' not found\n";
    const GITHUB_SSH_NOT_FOUND: &str = "ERROR: Repository not found.\nfatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\nand the repository exists.\n";
    const GITLAB_NOT_FOUND: &str = "remote: The project you were looking for could not be found or you don't have permission to view it.\nfatal: repository 'https://gitlab.com/sam/gone.git/' not found\n";
    const LOCAL_NOT_FOUND: &str = "fatal: '../moved.git' does not appear to be a git repository\nfatal: Could not read from remote repository.\n";
    const GITHUB_BAD_TOKEN: &str = "remote: Invalid username or token. Password authentication is not supported for Git operations.\nfatal: Authentication failed for 'https://github.com/sam/tools.git/'\n";

    #[test]
    fn remote_host_is_the_host_stderr_names() {
        let cases = [
            (HTTPS_NO_HOST, Some("github.com")),
            (SSH_NO_HOST, Some("gitlab.com")),
            (HTTPS_REFUSED, Some("git.example.com")),
            (SSH_TIMED_OUT, Some("git.example.com")),
            (SSH_REFUSED, Some("10.0.0.7")),
            (GITHUB_HTTPS_NOT_FOUND, Some("github.com")),
            (GITLAB_NOT_FOUND, Some("gitlab.com")),
            (GITHUB_BAD_TOKEN, Some("github.com")),
            (
                "fatal: could not read Username for 'https://Codeberg.org': terminal prompts disabled\n",
                Some("codeberg.org"),
            ),
            (
                "git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.",
                Some("github.com"),
            ),
            (
                "fatal: unable to look up example.org (port 9418) (Name or service not known)\n",
                Some("example.org"),
            ),
            (GITHUB_SSH_NOT_FOUND, None),
            (LOCAL_NOT_FOUND, None),
        ];
        for (stderr, expected) in cases {
            let err = GitError::from_exit("fetch origin", Some(128), b"", stderr.as_bytes());
            assert_eq!(err.remote_host().as_deref(), expected, "{stderr}");
        }
    }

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
