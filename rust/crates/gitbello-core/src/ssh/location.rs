//! Where a repository on an SSH host lives: `ssh://[user@]host[:port]/path`.
//!
//! A repository stays a string (a `Path`) everywhere in gitbello; one that
//! starts with `ssh://` is parsed here. `\` reads as `/`, so a `Path::join`
//! on Windows (`ssh://box/srv/repo\.git`) still names a host path.

use std::fmt;
use std::path::{Path, PathBuf};

/// An SSH host as ssh is asked for it: `[user@]host[:port]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Host {
    pub user: Option<String>,
    /// The name (or address) without IPv6 brackets.
    pub name: String,
    /// `None` for the default port (22).
    pub port: Option<u16>,
}

impl Host {
    /// `[user@]host[:port]`, `[user@][::1]:port` or an `ssh://` URL (its
    /// path, if any, is ignored). `None` when it names no host, or when the
    /// host or user would read as an ssh option (starts with `-`).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().replace('\\', "/");
        let authority = match strip_scheme(&text) {
            Some(rest) => rest.split('/').next().unwrap_or(""),
            None => text.as_str(),
        };
        parse_authority(authority)
    }

    /// `user@host:port` with the host lowercased and the default port left
    /// out: the pool's and per-host settings' key.
    pub fn key(&self) -> String {
        let mut key = String::new();
        if let Some(user) = &self.user {
            key.push_str(user);
            key.push('@');
        }
        key.push_str(&bracketed(&self.name.to_lowercase()));
        if let Some(port) = self.port {
            key.push_str(&format!(":{port}"));
        }
        key
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(user) = &self.user {
            write!(f, "{user}@")?;
        }
        write!(f, "{}", bracketed(&self.name))?;
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        Ok(())
    }
}

/// A repository (or any file) on an SSH host.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    pub host: Host,
    /// An absolute host path (`/srv/repo`), or one under the login's home
    /// (`~`, `~/repo`: written `ssh://host/~/repo`, as git writes them).
    pub path: String,
}

impl Location {
    /// The location a repository path names, if it is an `ssh://` URL.
    pub fn parse(path: &Path) -> Option<Self> {
        Self::parse_str(&path.to_string_lossy())
    }

    pub fn parse_str(text: &str) -> Option<Self> {
        let text = text.trim().replace('\\', "/");
        let rest = strip_scheme(&text)?;
        let slash = rest.find('/')?;
        let host = parse_authority(&rest[..slash])?;
        let mut path = rest[slash..].to_owned();
        while path.contains("//") {
            path = path.replace("//", "/");
        }
        if path == "/~" || path.starts_with("/~/") {
            path.remove(0);
        }
        if path.len() > 1 {
            path = path.trim_end_matches('/').to_owned();
        }
        if path.is_empty() || path == "~/" {
            return None;
        }
        Some(Self { host, path })
    }

    /// Whether a repository path is an `ssh://` URL.
    pub fn is_ssh(path: &Path) -> bool {
        strip_scheme(&path.to_string_lossy().replace('\\', "/")).is_some()
    }

    /// `ssh://user@host:port/path`, the string gitbello stores.
    pub fn url(&self) -> String {
        format!("ssh://{}{}", self.host, self.url_path())
    }

    pub fn to_path_buf(&self) -> PathBuf {
        PathBuf::from(self.url())
    }

    /// The library's key (`library::path_key`): the URL with the host
    /// lowercased and the default port left out; the path keeps its case.
    pub fn path_key(&self) -> String {
        format!("ssh://{}{}", self.host.key(), self.url_path())
    }

    /// The same host with another path.
    pub fn with_path(&self, path: impl Into<String>) -> Self {
        Self {
            host: self.host.clone(),
            path: path.into(),
        }
    }

    /// The folder this one is in; `None` for `/` and for the login's home
    /// (`~`), whose parent its text does not tell.
    pub fn parent(&self) -> Option<Self> {
        let (parent, name) = self.path.rsplit_once('/')?;
        if name.is_empty() {
            return None;
        }
        Some(self.with_path(if parent.is_empty() { "/" } else { parent }))
    }

    /// The location of `relative` (`/`-separated) under this one.
    pub fn join(&self, relative: &str) -> Self {
        let relative = relative.replace('\\', "/");
        let relative = relative.trim_matches('/');
        if relative.is_empty() {
            return self.clone();
        }
        let base = self.path.trim_end_matches('/');
        self.with_path(format!("{base}/{relative}"))
    }

    /// A path git printed on this location's host (`--show-toplevel`,
    /// `worktree list`) as a location on the same host. Git for Windows on
    /// the stand-in prints `C:/x`, which is `/c/x` to its `sh`.
    pub fn printed(&self, printed: &str) -> Self {
        let bytes = printed.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let rest = printed[2..].replace('\\', "/");
            let rest = rest.trim_start_matches('/');
            let drive = (bytes[0] as char).to_ascii_lowercase();
            let path = if rest.is_empty() {
                format!("/{drive}")
            } else {
                format!("/{drive}/{rest}")
            };
            return self.with_path(path);
        }
        self.with_path(printed.trim_end_matches('/').to_owned())
            .normalized()
    }

    fn normalized(mut self) -> Self {
        if self.path.is_empty() {
            self.path = "/".to_owned();
        }
        self
    }

    fn url_path(&self) -> String {
        if self.path.starts_with('~') {
            format!("/{}", self.path)
        } else {
            self.path.clone()
        }
    }
}

impl fmt::Display for Location {
    /// `user@host:/path` (scp's form, what ssh users paste); a host on
    /// another port shows as its URL, since `host:port:/path` reads badly.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.port.is_some() {
            return write!(f, "{}", self.url());
        }
        let mut host = self.host.clone();
        host.port = None;
        write!(f, "{host}:{}", self.path)
    }
}

/// `printed`, a path git printed for repository `repo`, as gitbello names
/// it: for an SSH repository the same host's `ssh://` URL, otherwise
/// unchanged.
pub fn on_host_of(repo: &Path, printed: PathBuf) -> PathBuf {
    match Location::parse(repo) {
        Some(location) if !Location::is_ssh(&printed) => {
            location.printed(&printed.to_string_lossy()).to_path_buf()
        }
        _ => printed,
    }
}

/// The text after `ssh://` (case ignored); `ssh:/` too, since a path's
/// components collapse a doubled separator.
fn strip_scheme(text: &str) -> Option<&str> {
    let head = text.get(..4)?;
    if !head.eq_ignore_ascii_case("ssh:") {
        return None;
    }
    let rest = &text[4..];
    let rest = rest.strip_prefix("//").or_else(|| rest.strip_prefix('/'))?;
    (!rest.is_empty()).then_some(rest)
}

fn parse_authority(authority: &str) -> Option<Host> {
    let (user, hostport) = match authority.rsplit_once('@') {
        Some((user, rest)) => (Some(user), rest),
        None => (None, authority),
    };
    if user.is_some_and(|u| u.is_empty() || u.starts_with('-') || u.contains(char::is_whitespace)) {
        return None;
    }
    let (name, port) = if let Some(rest) = hostport.strip_prefix('[') {
        let (name, after) = rest.split_once(']')?;
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':')?),
        };
        (name, port)
    } else {
        match hostport.rsplit_once(':') {
            Some((name, port)) if !name.contains(':') => (name, Some(port)),
            Some(_) => return None,
            None => (hostport, None),
        }
    };
    if name.is_empty() || name.starts_with('-') || name.contains(char::is_whitespace) {
        return None;
    }
    let port = match port {
        None | Some("") => None,
        Some(text) => match text.parse::<u16>().ok()? {
            22 => None,
            0 => return None,
            port => Some(port),
        },
    };
    Some(Host {
        user: user.map(str::to_owned),
        name: name.to_owned(),
        port,
    })
}

fn bracketed(name: &str) -> String {
    if name.contains(':') {
        format!("[{name}]")
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_urls_into_host_and_path() {
        let loc = Location::parse_str("ssh://me@Box.example:2221/srv/my repo/").unwrap();
        assert_eq!(loc.host.user.as_deref(), Some("me"));
        assert_eq!(loc.host.name, "Box.example");
        assert_eq!(loc.host.port, Some(2221));
        assert_eq!(loc.path, "/srv/my repo");
        assert_eq!(loc.url(), "ssh://me@Box.example:2221/srv/my repo");
        assert_eq!(loc.path_key(), "ssh://me@box.example:2221/srv/my repo");
        assert_eq!(loc.to_string(), "ssh://me@Box.example:2221/srv/my repo");
        assert_eq!(loc.host.key(), "me@box.example:2221");

        let loc = Location::parse_str("SSH://box:22/srv/Repo").unwrap();
        assert_eq!(loc.host.port, None);
        assert_eq!(loc.to_string(), "box:/srv/Repo");
        assert_eq!(loc.path_key(), "ssh://box/srv/Repo");

        let loc = Location::parse_str("ssh://git@[::1]:2222/r").unwrap();
        assert_eq!(loc.host.name, "::1");
        assert_eq!(loc.url(), "ssh://git@[::1]:2222/r");
        assert_eq!(
            Location::parse_str("ssh://[fe80::1]/r")
                .unwrap()
                .to_string(),
            "[fe80::1]:/r"
        );

        let home = Location::parse_str("ssh://box/~/code/r").unwrap();
        assert_eq!(home.path, "~/code/r");
        assert_eq!(home.url(), "ssh://box/~/code/r");
        assert_eq!(home.to_string(), "box:~/code/r");
        assert_eq!(Location::parse_str("ssh://box/~").unwrap().path, "~");
        let parent = |url: &str| {
            let parent = Location::parse_str(url).unwrap().parent();
            parent.map(|p| p.url())
        };
        assert_eq!(parent("ssh://box/~/r").as_deref(), Some("ssh://box/~"));
        assert_eq!(parent("ssh://box/srv/r").as_deref(), Some("ssh://box/srv"));
        assert_eq!(parent("ssh://box/srv").as_deref(), Some("ssh://box/"));
        assert_eq!(parent("ssh://box/~"), None);
        assert_eq!(parent("ssh://box/"), None);
        assert_eq!(Location::parse_str("ssh://box/").unwrap().path, "/");
    }

    #[test]
    fn printed_host_paths_become_urls_on_the_same_host() {
        let repo = Path::new("ssh://me@box:2221/srv/repo");
        let url = |p: &str| on_host_of(repo, PathBuf::from(p));
        assert_eq!(
            url("/srv/repo/"),
            PathBuf::from("ssh://me@box:2221/srv/repo")
        );
        assert_eq!(
            url("/srv/wt b"),
            PathBuf::from("ssh://me@box:2221/srv/wt b")
        );
        assert_eq!(
            url("C:/Users/x"),
            PathBuf::from("ssh://me@box:2221/c/Users/x")
        );
        assert_eq!(url("/"), PathBuf::from("ssh://me@box:2221/"));
        // Local repositories and URLs already mapped stay as they are.
        assert_eq!(
            on_host_of(Path::new("C:/r"), PathBuf::from("C:/r/.git")),
            PathBuf::from("C:/r/.git")
        );
        assert_eq!(
            url("ssh://box/srv/repo"),
            PathBuf::from("ssh://box/srv/repo")
        );
    }

    #[test]
    fn a_joined_windows_path_still_names_the_host_path() {
        let repo = Path::new("ssh://box/srv/repo").join(".git").join("HEAD");
        let loc = Location::parse(&repo).unwrap();
        assert_eq!(loc.path, "/srv/repo/.git/HEAD");
        let collapsed = Location::parse_str(r"ssh:\box\srv\repo").unwrap();
        assert_eq!(collapsed.path, "/srv/repo");
        assert_eq!(
            Location::parse_str("ssh://box/srv")
                .unwrap()
                .join("a\\b/")
                .path,
            "/srv/a/b"
        );
        assert!(Location::is_ssh(Path::new("ssh://box/x")));
        assert!(!Location::is_ssh(Path::new("/srv/ssh://x")));
        assert!(!Location::is_ssh(Path::new(r"C:\ssh\repo")));
    }

    #[test]
    fn refuses_what_is_not_a_host_path() {
        for bad in [
            "ssh://box",
            "ssh://box:",
            "ssh:///srv",
            "ssh://-oProxyCommand=x/srv",
            "ssh://-l@box/srv",
            "ssh://box:99999/srv",
            "ssh://box:x/srv",
            "ssh://a b/srv",
            "/srv/repo",
            "C:/repo",
            "https://box/srv",
        ] {
            assert_eq!(Location::parse_str(bad), None, "{bad}");
        }
    }

    #[test]
    fn hosts_parse_from_names_and_urls() {
        let host = Host::parse("me@Box:2221").unwrap();
        assert_eq!((host.user.as_deref(), host.port), (Some("me"), Some(2221)));
        assert_eq!(host.key(), "me@box:2221");
        assert_eq!(Host::parse("ssh://box/srv/x").unwrap().key(), "box");
        assert_eq!(Host::parse("[::1]:2200").unwrap().to_string(), "[::1]:2200");
        assert_eq!(Host::parse("box:22").unwrap().to_string(), "box");
        assert_eq!(Host::parse("-oFoo"), None);
        assert_eq!(Host::parse(""), None);
    }
}
