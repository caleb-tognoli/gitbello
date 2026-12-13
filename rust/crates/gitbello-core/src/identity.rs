//! Who commits: the name and email git puts on a new commit, and where they
//! are set (UX.md Commit identity). Parsers for `git var GIT_AUTHOR_IDENT`
//! and `git config --show-origin --show-scope`.

/// Where the email git commits with is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentitySource {
    /// This repository's config (`.git/config`, or a worktree's).
    Repository,
    /// The global config file itself (`~/.gitconfig`).
    Global,
    /// A file the global or system config includes (`includeIf`): its name.
    Include(String),
    /// The system config.
    System,
    /// `GIT_AUTHOR_EMAIL`, `-c` or `GIT_CONFIG_*`: nothing gitbello can change.
    Environment,
}

/// The name and email git commits with in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitIdentity {
    pub name: String,
    pub email: String,
    pub source: IdentitySource,
    /// The config file that sets the email (a profile's file when a
    /// profile is in effect); `None` when no file sets it.
    pub origin_file: Option<std::path::PathBuf>,
}

/// A name and email in use somewhere (Commit as…'s list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownIdentity {
    pub name: String,
    pub email: String,
    /// The global config's own `user.name` and `user.email`.
    pub global: bool,
}

/// Where Edit name and email… saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityScope {
    Repository,
    Global,
}

/// `Name <email> 1700000000 +0100` → `(Name, email)`.
pub fn parse_ident(ident: &str) -> Option<(String, String)> {
    let (name, rest) = ident.split_once('<')?;
    let (email, _) = rest.split_once('>')?;
    let (name, email) = (name.trim(), email.trim());
    (!name.is_empty() && !email.is_empty()).then(|| (name.to_owned(), email.to_owned()))
}

/// One line of `git config --show-origin --show-scope --get`:
/// `scope\tfile:path\tvalue` → `(scope, path, value)`; the path is empty
/// for an origin that is not a file (`command line:`).
pub fn parse_origin(line: &str) -> Option<(String, String, String)> {
    let mut parts = line.trim_end_matches(['\r', '\n']).splitn(3, '\t');
    let scope = parts.next()?.to_owned();
    let origin = parts.next()?;
    let value = parts.next()?.to_owned();
    Some((scope, origin_path(origin), value))
}

/// The file of an origin `git config --show-origin` prints (`file:path`,
/// the path in C quotes when it has spaces or non-ASCII characters); empty
/// for an origin that is not a file.
pub fn origin_path(origin: &str) -> String {
    origin
        .strip_prefix("file:")
        .map_or_else(String::new, |path| {
            crate::blame::unquote_path(path.as_bytes())
                .to_string_lossy()
                .into_owned()
        })
}

/// Where `email` comes from: `origin` is `user.email`'s line as git reads it
/// (`None` when no config sets it), `global_file` the global config file's
/// own origin of it (`git config --global --no-includes`), when it has one.
pub fn identity_source(
    email: &str,
    origin: Option<&(String, String, String)>,
    global_file: Option<&str>,
) -> IdentitySource {
    let Some((scope, path, value)) = origin else {
        return IdentitySource::Environment;
    };
    if value != email {
        // GIT_AUTHOR_EMAIL wins over every config.
        return IdentitySource::Environment;
    }
    match scope.as_str() {
        "local" | "worktree" => IdentitySource::Repository,
        "global" if global_file == Some(path.as_str()) => IdentitySource::Global,
        "system" if path.is_empty() || is_system_file(path) => IdentitySource::System,
        // A file the global or system config includes.
        "global" | "system" if !path.is_empty() => IdentitySource::Include(file_name(path)),
        _ => IdentitySource::Environment,
    }
}

/// Whether `path` looks like git's system config file itself.
fn is_system_file(path: &str) -> bool {
    path.replace('\\', "/").ends_with("etc/gitconfig")
}

fn file_name(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.rsplit('/').next().unwrap_or(&path).to_owned()
}

/// Adds `identity` to `list` unless the same name and email are there
/// (a global one marks the one already there as global).
pub fn add_known(list: &mut Vec<KnownIdentity>, identity: KnownIdentity) {
    match list
        .iter_mut()
        .find(|k| k.name == identity.name && k.email.eq_ignore_ascii_case(&identity.email))
    {
        Some(known) => known.global |= identity.global,
        None => list.push(identity),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_an_ident() {
        assert_eq!(
            parse_ident("Ada Lövelace <ada@example.com> 1796064869 +0100"),
            Some(("Ada Lövelace".into(), "ada@example.com".into()))
        );
        assert_eq!(parse_ident(" <ada@example.com> 1 +0000"), None);
        assert_eq!(parse_ident("Ada"), None);
    }

    #[test]
    fn parses_an_origin_line() {
        assert_eq!(
            parse_origin("global\tfile:C:/Users/sam/.gitconfig\tsam@example.com\n"),
            Some((
                "global".into(),
                "C:/Users/sam/.gitconfig".into(),
                "sam@example.com".into()
            ))
        );
        assert_eq!(
            parse_origin("command\tcommand line:\tsam@example.com"),
            Some(("command".into(), String::new(), "sam@example.com".into()))
        );
        assert_eq!(parse_origin("nonsense"), None);
        // git quotes a path with spaces or non-ASCII characters.
        let line = r#"global	file:"C:/t\303\251st dir/work.inc"	sam@example.com"#;
        let (_, path, _) = parse_origin(line).unwrap();
        assert_eq!(file_name(&path), "work.inc");
        assert!(path.contains("tést dir"), "{path}");
    }

    #[test]
    fn names_where_the_email_is_set() {
        let line = |scope: &str, path: &str, value: &str| {
            (scope.to_owned(), path.to_owned(), value.to_owned())
        };
        let global = "C:/Users/sam/.gitconfig";
        let source = |origin: (String, String, String), global_file: Option<&str>| {
            identity_source("s@x.example", Some(&origin), global_file)
        };
        assert_eq!(
            source(line("local", ".git/config", "s@x.example"), None),
            IdentitySource::Repository
        );
        assert_eq!(
            source(line("global", global, "s@x.example"), Some(global)),
            IdentitySource::Global
        );
        assert_eq!(
            source(
                line("global", "C:/Users/sam/work.inc", "s@x.example"),
                Some(global)
            ),
            IdentitySource::Include("work.inc".into())
        );
        assert_eq!(
            source(line("global", global, "other@x.example"), Some(global)),
            IdentitySource::Environment
        );
        assert_eq!(
            source(line("command", "", "s@x.example"), None),
            IdentitySource::Environment
        );
        assert_eq!(
            source(
                line(
                    "system",
                    "C:/Program Files/Git/etc/gitconfig",
                    "s@x.example"
                ),
                None
            ),
            IdentitySource::System
        );
        assert_eq!(
            identity_source("s@x.example", None, None),
            IdentitySource::Environment
        );
    }

    #[test]
    fn known_identities_are_listed_once() {
        let known = |name: &str, email: &str, global: bool| KnownIdentity {
            name: name.into(),
            email: email.into(),
            global,
        };
        let mut list = Vec::new();
        add_known(&mut list, known("Sam", "sam@work.example", false));
        add_known(&mut list, known("Sam", "SAM@work.example", true));
        add_known(&mut list, known("Sam", "sam@home.example", false));
        assert_eq!(
            list,
            vec![
                known("Sam", "sam@work.example", true),
                known("Sam", "sam@home.example", false)
            ]
        );
    }
}
