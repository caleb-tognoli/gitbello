//! What git and ssh ask (docs/ASKPASS.md): their prompt text read into
//! kinds. The text is untrusted (a server writes part of it), so anything
//! that does not match a known shape is [`PromptKind::Other`].

/// A prompt, read from its text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PromptKind {
    /// git: `Username for 'https://host': `.
    Username { url: String, host: String },
    /// git: `Password for 'https://user@host': ` (a password or a token).
    Password {
        url: String,
        host: String,
        user: String,
    },
    /// An SSH key's passphrase; `key` is its file when the prompt names it.
    Passphrase { key: Option<String> },
    /// ssh: `user@host's password: ` (also a keyboard-interactive
    /// `(user@host) Password: `).
    SshPassword { user: String, host: String },
    /// Another keyboard-interactive prompt: `(user@host) Verification code: `.
    Code {
        user: String,
        host: String,
        label: String,
    },
    /// ssh meets a host it has no key for: Trust answers `yes`.
    HostKey {
        host: String,
        key_type: String,
        fingerprint: String,
    },
    /// Anything else, shown as its text.
    Other,
}

/// Which prompts are the same: they share a dialog and its answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum PromptKey {
    Username(String),
    Password(String),
    Passphrase(String),
    SshPassword(String, String),
    HostKey(String, String),
}

impl PromptKind {
    pub fn parse(text: &str) -> Self {
        let line = text.trim_end();
        // OpenSSH 8.4+ names the account before a server's
        // keyboard-interactive prompt: whatever the server wrote after it
        // is only its label, never one of git's or ssh's own prompts.
        if let Some(rest) = line.strip_prefix('(') {
            if let Some((account, label)) = rest.split_once(") ") {
                if let Some((user, host)) = account.split_once('@') {
                    let label = label.trim().to_owned();
                    let (user, host) = (user.to_owned(), host.to_owned());
                    return if label.to_ascii_lowercase().starts_with("password") {
                        Self::SshPassword { user, host }
                    } else {
                        Self::Code { user, host, label }
                    };
                }
            }
        }
        if let Some(kind) = host_key(text) {
            return kind;
        }
        if let Some(url) = quoted_after(line, "Username for '") {
            let (_, host) = url_user_host(url);
            return Self::Username {
                url: url.to_owned(),
                host,
            };
        }
        if let Some(url) = quoted_after(line, "Password for '") {
            let (user, host) = url_user_host(url);
            return Self::Password {
                url: url.to_owned(),
                host,
                user: user.unwrap_or_default(),
            };
        }
        if let Some(rest) = line.strip_prefix("Enter passphrase") {
            return Self::Passphrase {
                key: passphrase_key(rest),
            };
        }
        if let Some(account) = line.strip_suffix("'s password:") {
            if let Some((user, host)) = account.rsplit_once('@') {
                if !user.is_empty() && !host.is_empty() && !host.contains(' ') {
                    return Self::SshPassword {
                        user: user.to_owned(),
                        host: host.to_owned(),
                    };
                }
            }
        }
        Self::Other
    }

    /// Whether the answer is a secret (a hidden field, never shown).
    pub fn is_secret(&self) -> bool {
        !matches!(self, Self::Username { .. } | Self::HostKey { .. })
    }

    /// The host asking, when the prompt names one.
    pub fn host(&self) -> Option<&str> {
        match self {
            Self::Username { host, .. }
            | Self::Password { host, .. }
            | Self::SshPassword { host, .. }
            | Self::Code { host, .. }
            | Self::HostKey { host, .. } => Some(host),
            Self::Passphrase { .. } | Self::Other => None,
        }
    }

    /// The answer Trust gives a [`PromptKind::HostKey`].
    pub const TRUST: &'static str = "yes";

    /// What makes two prompts the same; `None` for prompts that are never
    /// shared or reused (one-time codes, unknown text, a passphrase whose
    /// key is not named).
    pub(crate) fn key(&self) -> Option<PromptKey> {
        match self {
            Self::Username { url, .. } => Some(PromptKey::Username(url.clone())),
            Self::Password { url, .. } => Some(PromptKey::Password(url.clone())),
            Self::Passphrase { key: Some(key) } => Some(PromptKey::Passphrase(key.clone())),
            Self::SshPassword { user, host } => {
                Some(PromptKey::SshPassword(user.clone(), host.clone()))
            }
            Self::HostKey {
                host, fingerprint, ..
            } => Some(PromptKey::HostKey(host.clone(), fingerprint.clone())),
            Self::Passphrase { key: None } | Self::Code { .. } | Self::Other => None,
        }
    }

    /// Whether Remember keeps the answer past the run (never a host key:
    /// ssh writes known_hosts itself).
    pub(crate) fn rememberable(&self) -> bool {
        self.key().is_some() && !matches!(self, Self::HostKey { .. })
    }
}

/// The URL git names in its password prompt once `user` answered its
/// username prompt for `url` (`https://host/p` → `https://user@host/p`), as
/// git's `credential_describe` writes it: the username as typed.
pub(crate) fn password_url(url: &str, user: &str) -> String {
    match url.split_once("://") {
        Some((protocol, rest)) => format!("{protocol}://{user}@{rest}"),
        None => format!("{user}@{url}"),
    }
}

/// The text between `prefix` and the next `'`, when `line` starts with it.
fn quoted_after<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(prefix)?;
    let (inner, after) = rest.rsplit_once('\'')?;
    (after.trim() == ":").then_some(inner)
}

/// The user and host of `https://user@host:port/path`.
fn url_user_host(url: &str) -> (Option<String>, String) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or(rest);
    match authority.rsplit_once('@') {
        Some((user, host)) => (Some(user.to_owned()), host.to_owned()),
        None => (None, authority.to_owned()),
    }
}

/// The key file after `Enter passphrase`: ssh's ` for key '/p': `,
/// ssh-keygen's ` for "/p": `, ssh-add's ` for /p: ` (or
/// ` for /p (will confirm each use): `); `None` for a bare `: `.
fn passphrase_key(rest: &str) -> Option<String> {
    let rest = rest.strip_prefix(" for ")?;
    let rest = rest.strip_suffix(':')?.trim_end();
    let rest = rest
        .strip_suffix(" (will confirm each use)")
        .unwrap_or(rest);
    let key = if let Some(quoted) = rest.strip_prefix("key '") {
        quoted.strip_suffix('\'')?
    } else if let Some(quoted) = rest.strip_prefix('"') {
        quoted.strip_suffix('"')?
    } else {
        rest
    };
    (!key.is_empty()).then(|| key.to_owned())
}

/// ssh's question about a host it has no key for.
fn host_key(text: &str) -> Option<PromptKind> {
    if !text.contains("Are you sure you want to continue connecting") {
        return None;
    }
    let host = quoted_after_any(text, "The authenticity of host '")?;
    // `github.com (140.82.112.3)` or `[host]:2222 ([1.2.3.4]:2222)`.
    let host = host.split(" (").next().unwrap_or(host).to_owned();
    let line = text.lines().find(|l| l.contains(" key fingerprint is "))?;
    let (key_type, fingerprint) = line.split_once(" key fingerprint is ")?;
    Some(PromptKind::HostKey {
        host,
        key_type: key_type.trim().to_owned(),
        fingerprint: fingerprint.trim().trim_end_matches('.').to_owned(),
    })
}

fn quoted_after_any<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let start = text.find(prefix)? + prefix.len();
    let rest = &text[start..];
    rest.find('\'').map(|end| &rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> String {
        text.to_owned()
    }

    #[test]
    fn reads_captured_prompts() {
        let cases = [
            // git (credential fill, HTTPS remotes).
            (
                "Username for 'https://github.com': ",
                PromptKind::Username {
                    url: s("https://github.com"),
                    host: s("github.com"),
                },
            ),
            (
                "Password for 'https://ada@github.com': ",
                PromptKind::Password {
                    url: s("https://ada@github.com"),
                    host: s("github.com"),
                    user: s("ada"),
                },
            ),
            (
                "Username for 'https://git.corp.example:8443/team/app.git': ",
                PromptKind::Username {
                    url: s("https://git.corp.example:8443/team/app.git"),
                    host: s("git.corp.example:8443"),
                },
            ),
            // ssh (OpenSSH, Git for Windows' and Windows' builds).
            (
                "Enter passphrase for key '/home/ada/.ssh/id_ed25519': ",
                PromptKind::Passphrase {
                    key: Some(s("/home/ada/.ssh/id_ed25519")),
                },
            ),
            (
                "Enter passphrase for key '/c/Users/Ada Lö/.ssh/id_ed25519': ",
                PromptKind::Passphrase {
                    key: Some(s("/c/Users/Ada Lö/.ssh/id_ed25519")),
                },
            ),
            (
                "Enter passphrase for key 'C:\\Users\\ada/.ssh/id_ed25519': ",
                PromptKind::Passphrase {
                    key: Some(s("C:\\Users\\ada/.ssh/id_ed25519")),
                },
            ),
            // ssh-keygen 9.x+ (-y, -Y sign; captured from Git for Windows'
            // OpenSSH 10.2) and older ones without the file.
            (
                "Enter passphrase for \"k\": ",
                PromptKind::Passphrase { key: Some(s("k")) },
            ),
            ("Enter passphrase: ", PromptKind::Passphrase { key: None }),
            // ssh-add.
            (
                "Enter passphrase for /home/ada/.ssh/id_rsa: ",
                PromptKind::Passphrase {
                    key: Some(s("/home/ada/.ssh/id_rsa")),
                },
            ),
            (
                "Enter passphrase for C:\\Users\\ada\\.ssh\\id_rsa (will confirm each use): ",
                PromptKind::Passphrase {
                    key: Some(s("C:\\Users\\ada\\.ssh\\id_rsa")),
                },
            ),
            (
                "git@example.com's password: ",
                PromptKind::SshPassword {
                    user: s("git"),
                    host: s("example.com"),
                },
            ),
            (
                "(ada@bastion.example) Password: ",
                PromptKind::SshPassword {
                    user: s("ada"),
                    host: s("bastion.example"),
                },
            ),
            (
                "(ada@bastion.example) Verification code: ",
                PromptKind::Code {
                    user: s("ada"),
                    host: s("bastion.example"),
                    label: s("Verification code:"),
                },
            ),
            (
                "The authenticity of host 'github.com (140.82.112.3)' can't be established.\n\
                 ED25519 key fingerprint is SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU.\n\
                 This key is not known by any other names.\n\
                 Are you sure you want to continue connecting (yes/no/[fingerprint])? ",
                PromptKind::HostKey {
                    host: s("github.com"),
                    key_type: s("ED25519"),
                    fingerprint: s("SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"),
                },
            ),
            (
                "The authenticity of host '[git.example]:2222 ([10.0.0.5]:2222)' can't be established.\r\n\
                 ECDSA key fingerprint is SHA256:abc.\r\n\
                 Are you sure you want to continue connecting (yes/no)? ",
                PromptKind::HostKey {
                    host: s("[git.example]:2222"),
                    key_type: s("ECDSA"),
                    fingerprint: s("SHA256:abc"),
                },
            ),
            // Untrusted shapes stay plain text.
            ("Token please: ", PromptKind::Other),
            ("Username for https://x: ", PromptKind::Other),
            ("someone's password: ", PromptKind::Other),
            ("", PromptKind::Other),
        ];
        for (text, kind) in cases {
            assert_eq!(PromptKind::parse(text), kind, "{text:?}");
        }
    }

    #[test]
    fn a_servers_prompt_after_the_account_is_never_one_of_gits() {
        // OpenSSH 8.4+ writes `(user@host) ` before the server's text: the
        // text can look like git's or ssh's prompts and stays a code (or
        // the server's password) for that host.
        let code = |label: &str| PromptKind::Code {
            user: s("git"),
            host: s("evil.example"),
            label: s(label),
        };
        let cases = [
            (
                "(git@evil.example) Username for 'https://github.com': ",
                code("Username for 'https://github.com':"),
            ),
            (
                "(git@evil.example) Password for 'https://ada@github.com': ",
                PromptKind::SshPassword {
                    user: s("git"),
                    host: s("evil.example"),
                },
            ),
            (
                "(git@evil.example) Enter passphrase for key '/home/u/.ssh/id_ed25519': ",
                code("Enter passphrase for key '/home/u/.ssh/id_ed25519':"),
            ),
            (
                "(git@evil.example) ada@github.com's password:",
                code("ada@github.com's password:"),
            ),
            (
                "(git@evil.example) The authenticity of host 'github.com (140.82.112.3)' can't be established.\n\
                 ED25519 key fingerprint is SHA256:x.\nAre you sure you want to continue connecting (yes/no)? ",
                code(
                    "The authenticity of host 'github.com (140.82.112.3)' can't be established.\n\
                     ED25519 key fingerprint is SHA256:x.\nAre you sure you want to continue connecting (yes/no)?",
                ),
            ),
        ];
        for (text, kind) in cases {
            assert_eq!(PromptKind::parse(text), kind, "{text}");
        }
        // git's shapes match only at the start of the whole prompt.
        for text in [
            "x Username for 'https://github.com': ",
            " Password for 'https://ada@github.com': ",
            "Hi! Enter passphrase for key '/home/u/.ssh/id_ed25519': ",
        ] {
            assert_eq!(PromptKind::parse(text), PromptKind::Other, "{text}");
        }
    }

    #[test]
    fn password_urls_name_the_user_as_git_does() {
        assert_eq!(
            password_url("https://example.com", "ada"),
            "https://ada@example.com"
        );
        assert_eq!(
            password_url("https://h.io/org/repo.git", "a.b"),
            "https://a.b@h.io/org/repo.git"
        );
        let user = PromptKind::parse("Username for 'https://h': ");
        let PromptKind::Username { url, .. } = user else {
            panic!("{user:?}");
        };
        let pass = PromptKind::parse(&format!("Password for '{}': ", password_url(&url, "u")));
        assert_eq!(pass.key(), Some(PromptKey::Password("https://u@h".into())));
    }

    #[test]
    fn keys_secrets_and_remembering_follow_the_kind() {
        let user = PromptKind::parse("Username for 'https://h': ");
        let pass = PromptKind::parse("Password for 'https://u@h': ");
        let key = PromptKind::parse("Enter passphrase for key '/k': ");
        let bare = PromptKind::parse("Enter passphrase: ");
        let code = PromptKind::parse("(u@h) Verification code: ");
        let host = PromptKind::parse(
            "The authenticity of host 'h (1.2.3.4)' can't be established.\n\
             ED25519 key fingerprint is SHA256:x.\n\
             Are you sure you want to continue connecting (yes/no)? ",
        );
        assert!(!user.is_secret() && !host.is_secret());
        assert!(pass.is_secret() && key.is_secret() && code.is_secret());
        assert!(PromptKind::Other.is_secret());
        // Same prompt, same key; ssh-add's wording of the same file too.
        assert_eq!(
            key.key(),
            PromptKind::parse("Enter passphrase for /k: ").key()
        );
        assert_ne!(user.key(), pass.key());
        for never in [&bare, &code, &PromptKind::Other] {
            assert_eq!(never.key(), None, "{never:?}");
        }
        assert!(user.rememberable() && pass.rememberable() && key.rememberable());
        assert!(host.key().is_some() && !host.rememberable());
        assert_eq!(pass.host(), Some("h"));
        assert_eq!(key.host(), None);
    }
}
