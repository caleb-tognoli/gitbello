//! What Open on SSH host… offers (docs/SSH.md): host names from the user's
//! ssh config and known_hosts, and a pasted `user@host:/path` split into
//! its host and path.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::location::{Host, Location};

/// Host names in an ssh config's `Host` lines, without patterns (`*`, `?`,
/// `!`), in file order.
pub fn config_hosts(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let mut words = line.split_whitespace();
        let Some(keyword) = words.next() else {
            continue;
        };
        // `Host name`, or `Host=name`.
        let (keyword, first) = match keyword.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (keyword, None),
        };
        if !keyword.eq_ignore_ascii_case("host") {
            continue;
        }
        for name in first.into_iter().chain(words) {
            let name = name.trim_matches('"');
            if name.is_empty() || name.contains(['*', '?', '!']) {
                continue;
            }
            if !out.iter().any(|n: &String| n == name) {
                out.push(name.to_owned());
            }
        }
    }
    out
}

/// Host names in a known_hosts file: unhashed names only (hashed lines
/// name nothing readable), `[name]:port` as `name:port`; markers
/// (`@cert-authority`) and comments skipped.
pub fn known_hosts_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
            continue;
        }
        let Some(names) = line.split_whitespace().next() else {
            continue;
        };
        for name in names.split(',') {
            if name.starts_with('|') || name.contains(['*', '?', '!']) {
                continue;
            }
            let name = match name.strip_prefix('[').and_then(|n| n.split_once("]:")) {
                Some((host, "22")) => host.to_owned(),
                Some((host, port)) => format!("{host}:{port}"),
                None => name.to_owned(),
            };
            if Host::parse(&name).is_some() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// The host names the Host field suggests: `library` hosts first (the ones
/// used before), then the ssh config's, then known_hosts', each once.
pub fn suggestions(library: &[String], config: &str, known_hosts: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let all = library
        .iter()
        .cloned()
        .chain(config_hosts(config))
        .chain(known_hosts_names(known_hosts));
    for name in all {
        if Host::parse(&name).is_some() && seen.insert(name.to_lowercase()) {
            out.push(name);
        }
    }
    out
}

/// Reads the user's `~/.ssh/config` and `~/.ssh/known_hosts` (either may
/// be missing) and returns [`suggestions`] with `library`'s hosts first.
pub fn user_suggestions(library: &[String]) -> Vec<String> {
    let dir = home().map(|h| h.join(".ssh"));
    let read = |name: &str| {
        dir.as_ref()
            .and_then(|d| std::fs::read_to_string(d.join(name)).ok())
            .unwrap_or_default()
    };
    suggestions(library, &read("config"), &read("known_hosts"))
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// A pasted location split into the Host field's text and the Path field's:
/// `ssh://user@host:port/path`, scp's `user@host:/path` or `host:~/path`.
/// `None` when the text names no host with a path.
pub fn split_paste(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    if let Some(location) = Location::parse_str(text) {
        return Some((location.host.to_string(), location.path));
    }
    let (host, path) = text.split_once(':')?;
    // `C:/x` is a drive, not a host.
    if host.len() <= 1 || host.contains('/') || host.contains('\\') {
        return None;
    }
    if !(path.starts_with('/') || path.starts_with('~')) {
        return None;
    }
    let host = Host::parse(host)?;
    let path = path.trim_end_matches('/');
    let path = if path.is_empty() { "/" } else { path };
    Some((host.to_string(), path.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_host_names_from_config_and_known_hosts() {
        let config =
            "Host build-box dev\n  HostName 10.0.0.2\nHost *.corp !x\nhost=ci\nMatch all\n";
        assert_eq!(config_hosts(config), ["build-box", "dev", "ci"]);
        let known = "box,10.0.0.2 ssh-ed25519 AAAA\n[box]:2222 ssh-ed25519 AAAA\n[old]:22 ssh-rsa AAAA\n|1|abc=|def= ssh-ed25519 AAAA\n@revoked bad ssh-rsa AAAA\n# note\n";
        assert_eq!(
            known_hosts_names(known),
            ["box", "10.0.0.2", "box:2222", "old"]
        );
        assert_eq!(
            suggestions(&["me@box".to_owned(), "dev".to_owned()], config, known),
            [
                "me@box",
                "dev",
                "build-box",
                "ci",
                "box",
                "10.0.0.2",
                "box:2222",
                "old"
            ]
        );
    }

    #[test]
    fn splits_pasted_locations() {
        let split = |t: &str| split_paste(t).map(|(h, p)| format!("{h} {p}"));
        assert_eq!(
            split("me@box:/srv/app/").as_deref(),
            Some("me@box /srv/app")
        );
        assert_eq!(split(" box:~/code ").as_deref(), Some("box ~/code"));
        assert_eq!(
            split("ssh://me@box:2221/srv/my app").as_deref(),
            Some("me@box:2221 /srv/my app")
        );
        assert_eq!(split("ssh://box/~/r").as_deref(), Some("box ~/r"));
        assert_eq!(split("C:/Users/me"), None);
        assert_eq!(split("box:relative/path"), None);
        assert_eq!(split("-oProxyCommand=x:/tmp"), None);
        assert_eq!(split("/srv/app"), None);
    }
}
