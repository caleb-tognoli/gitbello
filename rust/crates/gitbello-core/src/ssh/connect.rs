//! Why a connection to a host failed, from what ssh printed.

use std::fmt;

use crate::git::{GitVersion, MIN_GIT_VERSION};

/// The kinds of connect failure the UI offers specific help for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectClass {
    /// The host's key is not in known_hosts. `fingerprint` (`SHA256:…`) is
    /// the key ssh was offered, empty when it could not be read; trusting
    /// it ([`crate::ssh::trust`]) adds exactly that key.
    UnknownHostKey {
        key_type: String,
        fingerprint: String,
    },
    /// The host offers a key other than the one in known_hosts: refused
    /// (the message carries ssh's warning). `fingerprint` is the new key's.
    ChangedHostKey {
        fingerprint: String,
    },
    /// No key or agent identity was accepted.
    AuthFailed,
    /// The host only takes passwords (or keyboard-interactive login),
    /// which gitbello never answers: set up a key or an agent.
    PasswordOnly,
    /// The name did not resolve, or the host could not be reached in time.
    Unreachable,
    /// No git on the host.
    GitMissing,
    /// The newest git found on the host is older than gitbello supports.
    GitTooOld {
        version: GitVersion,
    },
    Other,
}

impl ConnectClass {
    /// A stable name for the UI: `unknown_host_key`, `changed_host_key`,
    /// `auth_failed`, `password_only`, `unreachable`, `git_missing`,
    /// `git_too_old`, `other`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::UnknownHostKey { .. } => "unknown_host_key",
            Self::ChangedHostKey { .. } => "changed_host_key",
            Self::AuthFailed => "auth_failed",
            Self::PasswordOnly => "password_only",
            Self::Unreachable => "unreachable",
            Self::GitMissing => "git_missing",
            Self::GitTooOld { .. } => "git_too_old",
            Self::Other => "other",
        }
    }
}

/// A failed connection: its class and what ssh (or the host) said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectError {
    /// The host as written (`user@host:port`).
    pub host: String,
    pub class: ConnectClass,
    /// ssh's own words (trimmed), or gitbello's when ssh said nothing.
    pub message: String,
}

impl ConnectError {
    pub fn new(host: impl Into<String>, class: ConnectClass, message: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            class,
            message: message.into().trim().to_owned(),
        }
    }

    /// The class read from ssh's stderr, with that text as the message.
    pub fn from_ssh(host: &str, stderr: &str) -> Self {
        Self::new(host, classify(stderr), stderr)
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = &self.host;
        match &self.class {
            ConnectClass::UnknownHostKey {
                key_type,
                fingerprint,
            } if !fingerprint.is_empty() => {
                write!(
                    f,
                    "{host}'s host key is not known ({key_type} {fingerprint})"
                )
            }
            ConnectClass::UnknownHostKey { .. } => write!(f, "{host}'s host key is not known"),
            ConnectClass::ChangedHostKey { .. } => {
                write!(f, "{host}'s host key has changed")?;
                if !self.message.is_empty() {
                    write!(f, ": {}", self.message)?;
                }
                Ok(())
            }
            ConnectClass::AuthFailed => write!(f, "{host} refused the ssh keys offered"),
            ConnectClass::PasswordOnly => write!(
                f,
                "{host} only takes passwords: set up an ssh key or agent for it"
            ),
            ConnectClass::Unreachable => write!(f, "can't reach {host}: {}", self.message),
            ConnectClass::GitMissing => write!(f, "git was not found on {host}"),
            ConnectClass::GitTooOld { version } => write!(
                f,
                "git {version} found on {host}; gitbello needs {MIN_GIT_VERSION} or newer"
            ),
            ConnectClass::Other if self.message.is_empty() => {
                write!(f, "could not connect to {host}")
            }
            ConnectClass::Other => write!(f, "could not connect to {host}: {}", self.message),
        }
    }
}

impl std::error::Error for ConnectError {}

/// What kind of failure ssh's stderr describes (OpenSSH on Linux, macOS
/// and Windows word these the same, apart from the system's own network
/// errors).
pub fn classify(stderr: &str) -> ConnectClass {
    let lower = stderr.to_lowercase();
    if lower.contains("remote host identification has changed") {
        return ConnectClass::ChangedHostKey {
            fingerprint: changed_fingerprint(stderr).unwrap_or_default(),
        };
    }
    if lower.contains("host key verification failed")
        || (lower.contains("host key is known for") && lower.contains("strict checking"))
    {
        let (key_type, fingerprint) = server_host_key(stderr).unwrap_or_default();
        return ConnectClass::UnknownHostKey {
            key_type,
            fingerprint,
        };
    }
    if let Some(methods) = denied_methods(&lower) {
        return if methods.contains(&"publickey") || methods.is_empty() {
            ConnectClass::AuthFailed
        } else {
            ConnectClass::PasswordOnly
        };
    }
    if lower.contains("too many authentication failures")
        || lower.contains("no more authentication methods")
    {
        return ConnectClass::AuthFailed;
    }
    const UNREACHABLE: &[&str] = &[
        "could not resolve hostname",
        "name or service not known",
        "nodename nor servname",
        "no such host is known",
        "temporary failure in name resolution",
        "connection refused",
        "connection timed out",
        "operation timed out",
        "timed out",
        "no route to host",
        "network is unreachable",
        "host is down",
        "connection reset",
        "connection closed by remote host",
        "kex_exchange_identification",
        "a socket operation was attempted to an unreachable",
        "the requested address is not valid",
    ];
    if UNREACHABLE.iter().any(|needle| lower.contains(needle)) {
        return ConnectClass::Unreachable;
    }
    ConnectClass::Other
}

/// The methods in `Permission denied (publickey,password).`
fn denied_methods(lower: &str) -> Option<Vec<&str>> {
    let at = lower.find("permission denied")?;
    let rest = &lower[at..];
    let open = rest.find('(');
    let Some(open) = open.filter(|&o| o < rest.find('\n').unwrap_or(rest.len())) else {
        return Some(Vec::new());
    };
    let close = rest[open..].find(')')? + open;
    Some(rest[open + 1..close].split(',').map(str::trim).collect())
}

/// The key ssh was offered, from `ssh -v`'s
/// `debug1: Server host key: ssh-ed25519 SHA256:…`: (`ED25519`, `SHA256:…`).
pub fn server_host_key(text: &str) -> Option<(String, String)> {
    let line = text.lines().find(|l| l.contains("Server host key:"))?;
    let rest = line.split("Server host key:").nth(1)?.trim();
    let mut words = rest.split_whitespace();
    let algorithm = words.next()?;
    let fingerprint = words.find(|w| w.starts_with("SHA256:"))?;
    Some((key_type_name(algorithm), fingerprint.to_owned()))
}

/// `ssh-ed25519` → `ED25519`, `ecdsa-sha2-nistp256` → `ECDSA`, `ssh-rsa`
/// (and `rsa-sha2-*`) → `RSA`, as ssh names them in its messages.
pub fn key_type_name(algorithm: &str) -> String {
    let lower = algorithm.to_lowercase();
    if lower.contains("ed25519") {
        "ED25519".to_owned()
    } else if lower.contains("ecdsa") {
        "ECDSA".to_owned()
    } else if lower.contains("rsa") {
        "RSA".to_owned()
    } else if lower.contains("dss") {
        "DSA".to_owned()
    } else {
        algorithm.to_owned()
    }
}

/// The fingerprint in a changed-key warning (`The fingerprint for the
/// ED25519 key sent by the remote host is\nSHA256:….`).
fn changed_fingerprint(text: &str) -> Option<String> {
    let at = text.find("sent by the remote host is")?;
    let word = text[at..]
        .split_whitespace()
        .find(|w| w.starts_with("SHA256:"))?;
    Some(word.trim_end_matches('.').to_owned())
}

/// Picks the git to run from the bootstrap's report: the first at least
/// [`MIN_GIT_VERSION`]; else why none will do.
pub fn pick_git(gits: &[(String, String)]) -> Result<(String, GitVersion), ConnectClass> {
    let mut newest: Option<GitVersion> = None;
    for (path, text) in gits {
        let Some(version) = GitVersion::parse(text) else {
            continue;
        };
        if version >= MIN_GIT_VERSION {
            return Ok((path.clone(), version));
        }
        newest = newest.max(Some(version));
    }
    Err(match newest {
        Some(version) => ConnectClass::GitTooOld { version },
        None => ConnectClass::GitMissing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_what_openssh_prints() {
        let unknown = "No ED25519 host key is known for box.example and you have requested strict checking.\r\nHost key verification failed.\r\n";
        assert_eq!(
            classify(unknown),
            ConnectClass::UnknownHostKey {
                key_type: String::new(),
                fingerprint: String::new()
            }
        );
        let probe = "debug1: Connecting to box.example [10.0.0.5] port 22.\r\ndebug1: Server host key: ssh-ed25519 SHA256:H8lt5kQXh0zv8J8wW1M3kLzvO0ZsVpMHAaD2XfZz1gE\r\ndebug1: checking without port identifier\r\nHost key verification failed.\r\n";
        assert_eq!(
            classify(probe),
            ConnectClass::UnknownHostKey {
                key_type: "ED25519".to_owned(),
                fingerprint: "SHA256:H8lt5kQXh0zv8J8wW1M3kLzvO0ZsVpMHAaD2XfZz1gE".to_owned()
            }
        );
        let changed = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\nIT IS POSSIBLE THAT SOMEONE IS DOING SOMETHING NASTY!\nSomeone could be eavesdropping on you right now (man-in-the-middle attack)!\nIt is also possible that a host key has just been changed.\nThe fingerprint for the ED25519 key sent by the remote host is\nSHA256:q2CsT0dlAbvC6GZ8AAvtMeO9+f1uiZUvKAPh0pdPBUo.\nPlease contact your system administrator.\nAdd correct host key in /home/me/.ssh/known_hosts to get rid of this message.\nOffending ED25519 key in /home/me/.ssh/known_hosts:3\nHost key for [127.0.0.1]:2221 has changed and you have requested strict checking.\nHost key verification failed.\n";
        assert_eq!(
            classify(changed),
            ConnectClass::ChangedHostKey {
                fingerprint: "SHA256:q2CsT0dlAbvC6GZ8AAvtMeO9+f1uiZUvKAPh0pdPBUo".to_owned()
            }
        );
        for (stderr, class) in [
            ("git@box: Permission denied (publickey).\r\n", ConnectClass::AuthFailed),
            ("me@box: Permission denied (publickey,password).", ConnectClass::AuthFailed),
            ("me@box: Permission denied (password).", ConnectClass::PasswordOnly),
            (
                "me@box: Permission denied (keyboard-interactive,password).",
                ConnectClass::PasswordOnly,
            ),
            ("Received disconnect from 1.2.3.4 port 22:2: Too many authentication failures", ConnectClass::AuthFailed),
            ("ssh: Could not resolve hostname nowhere: Name or service not known", ConnectClass::Unreachable),
            ("ssh: Could not resolve hostname nowhere: nodename nor servname provided, or not known", ConnectClass::Unreachable),
            ("ssh: Could not resolve hostname nowhere: No such host is known. ", ConnectClass::Unreachable),
            ("ssh: connect to host box port 22: Connection refused", ConnectClass::Unreachable),
            ("ssh: connect to host box port 22: Connection timed out", ConnectClass::Unreachable),
            ("ssh: connect to host box port 22: Operation timed out", ConnectClass::Unreachable),
            ("ssh: connect to host 10.9.9.9 port 22: No route to host", ConnectClass::Unreachable),
            ("ssh: connect to host box port 22: Network is unreachable", ConnectClass::Unreachable),
            ("kex_exchange_identification: read: Connection reset by peer", ConnectClass::Unreachable),
            ("Bad owner or permissions on /home/me/.ssh/config", ConnectClass::Other),
        ] {
            assert_eq!(classify(stderr), class, "{stderr}");
        }
    }

    #[test]
    fn picks_the_first_git_new_enough() {
        let gits = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter()
                .map(|(p, v)| ((*p).to_owned(), (*v).to_owned()))
                .collect()
        };
        assert_eq!(
            pick_git(&gits(&[
                ("/usr/bin/git", "git version 2.39.5 (Apple Git-154)"),
                ("/opt/homebrew/bin/git", "git version 2.47.1"),
                ("/usr/local/bin/git", "git version 2.50.0"),
            ])),
            Ok((
                "/opt/homebrew/bin/git".to_owned(),
                GitVersion::new(2, 47, 1)
            ))
        );
        assert_eq!(
            pick_git(&gits(&[("/usr/bin/git", "git version 2.39.5"), ("/x", "")])),
            Err(ConnectClass::GitTooOld {
                version: GitVersion::new(2, 39, 5)
            })
        );
        assert_eq!(pick_git(&[]), Err(ConnectClass::GitMissing));
        let error = ConnectError::new(
            "box",
            ConnectClass::GitTooOld {
                version: GitVersion::new(2, 39, 5),
            },
            "",
        );
        assert_eq!(
            error.to_string(),
            "git 2.39.5 found on box; gitbello needs 2.40.0 or newer"
        );
    }
}
