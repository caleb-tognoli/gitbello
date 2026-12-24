//! What a launch asks gitbello to open (docs/COMMAND.md): the arguments of
//! the `gitbello` command, read and resolved into an [`OpenRequest`] the
//! running app takes (`single_instance`) or a new one starts with.

use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::compare::CompareMode;
use crate::git::{GitError, GitErrorKind, GitRunner};
use crate::runtime::normalize;
use crate::ssh::Location;

/// The app's argument (after `--`) that a request's fields follow.
pub const OPEN_ARG: &str = "--open";

pub const HELP: &str = "\
Opens repositories and files in gitbello, in the window already open.

Usage: gitbello [<folder>]
       gitbello <file>[:<line>]
       gitbello --history <file>
       gitbello --blame <file>[:<line>]
       gitbello --compare <a>..<b> [<folder>]

Without arguments it opens the repository you are in, or just gitbello
outside one. <folder> may be an ssh:// URL.

  --history <file>     the commits that changed a file
  --blame <file>       who last changed each line of a file
  --compare <a>..<b>   the difference of two branches, tags or commits;
                       <a>...<b> starts from their merge base, and <a>
                       alone compares with the working copy
  -h, --help           this text
  -V, --version        gitbello's version
";

/// What to open. Repositories are absolute paths (or `ssh://` URLs), files
/// are relative to them with `/`; `line` counts from 1, 0 for none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenRequest {
    /// Only bring the window to the front.
    Focus,
    Repo {
        repo: String,
    },
    File {
        repo: String,
        file: String,
        line: u32,
    },
    History {
        repo: String,
        file: String,
    },
    Blame {
        repo: String,
        file: String,
        line: u32,
    },
    /// `right` `None` is the working copy; `mode` `None` the view's default.
    Compare {
        repo: String,
        left: String,
        right: Option<String>,
        mode: Option<CompareMode>,
    },
}

impl OpenRequest {
    /// The request as plain fields, its kind first: what goes over the wire
    /// and on a new app's command line.
    pub fn fields(&self) -> Vec<String> {
        let fields: Vec<&str> = match self {
            Self::Focus => vec!["focus"],
            Self::Repo { repo } => vec!["repo", repo],
            Self::File { repo, file, line } => {
                return vec!["file".into(), repo.clone(), file.clone(), line.to_string()]
            }
            Self::History { repo, file } => vec!["history", repo, file],
            Self::Blame { repo, file, line } => {
                return vec!["blame".into(), repo.clone(), file.clone(), line.to_string()]
            }
            Self::Compare {
                repo,
                left,
                right,
                mode,
            } => vec![
                "compare",
                repo,
                left,
                right.as_deref().unwrap_or_default(),
                mode.map_or("", CompareMode::id),
            ],
        };
        fields.into_iter().map(str::to_owned).collect()
    }

    /// The request [`Self::fields`] wrote; `None` for anything else.
    pub fn from_fields(fields: &[String]) -> Option<Self> {
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        // An empty repository or file never names anything.
        if fields.iter().skip(1).take(2).any(|f| f.is_empty()) {
            return None;
        }
        Some(match fields.as_slice() {
            ["focus"] => Self::Focus,
            ["repo", repo] => Self::Repo {
                repo: (*repo).into(),
            },
            ["file", repo, file, line] => Self::File {
                repo: (*repo).into(),
                file: (*file).into(),
                line: line.parse().ok()?,
            },
            ["history", repo, file] => Self::History {
                repo: (*repo).into(),
                file: (*file).into(),
            },
            ["blame", repo, file, line] => Self::Blame {
                repo: (*repo).into(),
                file: (*file).into(),
                line: line.parse().ok()?,
            },
            ["compare", repo, left, right, mode] => Self::Compare {
                repo: (*repo).into(),
                left: (*left).into(),
                right: (!right.is_empty()).then(|| (*right).into()),
                mode: if mode.is_empty() {
                    None
                } else {
                    Some(CompareMode::parse(mode)?)
                },
            },
            _ => return None,
        })
    }

    /// The arguments that start the app with this request. After `--`, so
    /// Godot leaves them alone (it runs a bare `x.tscn` as a scene).
    pub fn app_args(&self) -> Vec<String> {
        let mut args = vec!["--".to_owned(), OPEN_ARG.to_owned()];
        args.extend(self.fields());
        args
    }

    /// The request in the app's own arguments, if it was started with one.
    pub fn from_app_args(args: &[String]) -> Option<Self> {
        let user = args.iter().position(|a| a == "--")? + 1;
        let at = user + args[user..].iter().position(|a| a == OPEN_ARG)? + 1;
        Self::from_fields(&args[at..])
    }
}

/// What the `gitbello` command was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Open(Asked),
}

/// What to open, as typed: paths not looked at yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// No arguments: the repository around the current folder, if any.
    Here,
    Path(String),
    History(String),
    Blame(String),
    /// The revisions and the folder whose repository has them.
    Compare(String, Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommandError {
    #[error("unknown option {0}")]
    UnknownOption(String),
    #[error("{0} needs a value")]
    MissingValue(&'static str),
    #[error("only one of --history, --blame and --compare can be used")]
    TwoViews,
    #[error("only one path can be opened at a time")]
    TwoPaths,
    #[error("--compare needs two revisions, as in main..feature")]
    BadRange,
    #[error("no such file or folder: {0}")]
    NotFound(String),
    #[error("not a file: {0}")]
    NotAFile(String),
    #[error("not a folder: {0}")]
    NotAFolder(String),
    #[error("not in a git repository: {0}")]
    NotARepository(String),
    #[error("not an SSH URL gitbello can open: {0}")]
    BadSsh(String),
    #[error("{0}")]
    Git(GitError),
}

impl CommandError {
    /// Whether the arguments themselves are wrong, not what they name.
    pub fn is_usage(&self) -> bool {
        matches!(
            self,
            Self::UnknownOption(_)
                | Self::MissingValue(_)
                | Self::TwoViews
                | Self::TwoPaths
                | Self::BadRange
        )
    }
}

/// Reads the command's arguments (without the program's name).
pub fn parse_command(args: &[String]) -> Result<Command, CommandError> {
    let mut view: Option<(&'static str, String)> = None;
    let mut path: Option<String> = None;
    let mut rest = args.iter();
    let mut options = true;
    while let Some(arg) = rest.next() {
        if !options || !arg.starts_with('-') {
            if path.replace(arg.clone()).is_some() {
                return Err(CommandError::TwoPaths);
            }
            continue;
        }
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let name = match (name, &value) {
            ("--", None) => {
                options = false;
                continue;
            }
            ("-h" | "--help", None) => return Ok(Command::Help),
            ("-V" | "--version", None) => return Ok(Command::Version),
            ("--history", _) => "--history",
            ("--blame", _) => "--blame",
            ("--compare", _) => "--compare",
            _ => return Err(CommandError::UnknownOption(arg.clone())),
        };
        let value = value
            .or_else(|| rest.next().cloned())
            .filter(|v| !v.is_empty())
            .ok_or(CommandError::MissingValue(name))?;
        if view.replace((name, value)).is_some() {
            return Err(CommandError::TwoViews);
        }
    }
    let asked = match (view, path) {
        (None, None) => Asked::Here,
        (None, Some(path)) => Asked::Path(path),
        (Some(("--compare", range)), folder) => {
            split_range(&range)?;
            Asked::Compare(range, folder)
        }
        (Some(_), Some(_)) => return Err(CommandError::TwoPaths),
        (Some(("--history", file)), None) => Asked::History(file),
        (Some((_, file)), None) => Asked::Blame(file),
    };
    Ok(Command::Open(asked))
}

type Range<'a> = (&'a str, Option<&'a str>, Option<CompareMode>);

/// `a..b` and `a...b` as git reads them (an empty side is `HEAD`); `a`
/// alone is compared with the working copy.
fn split_range(range: &str) -> Result<Range<'_>, CommandError> {
    let (left, right, mode) = if let Some((left, right)) = range.split_once("...") {
        (left, right, CompareMode::SinceFork)
    } else if let Some((left, right)) = range.split_once("..") {
        (left, right, CompareMode::Exact)
    } else {
        return Ok((range, None, None));
    };
    if left.is_empty() && right.is_empty() || right.contains("..") {
        return Err(CommandError::BadRange);
    }
    let side = |s| if str::is_empty(s) { "HEAD" } else { s };
    Ok((side(left), Some(side(right)), Some(mode)))
}

/// Finds what `asked` names from the folder `cwd`. Reads only.
pub fn resolve(
    asked: &Asked,
    cwd: &Path,
    git: &Result<GitRunner, GitError>,
) -> Result<OpenRequest, CommandError> {
    match asked {
        Asked::Here => Ok(match repo_of_folder(cwd, git) {
            Some(repo) => OpenRequest::Repo { repo },
            None => OpenRequest::Focus,
        }),
        Asked::Path(typed) => {
            if Location::is_ssh(Path::new(typed)) {
                return ssh_repo(typed).map(|repo| OpenRequest::Repo { repo });
            }
            let (path, line) = path_and_line(cwd, typed);
            if path.is_dir() {
                return folder(&path, typed, git).map(|repo| OpenRequest::Repo { repo });
            }
            if !exists(&path) {
                return Err(CommandError::NotFound(typed.clone()));
            }
            let (repo, file) = file_in_repo(&path, typed, git)?;
            Ok(OpenRequest::File { repo, file, line })
        }
        Asked::History(typed) => {
            // A deleted file has a history too: it need not exist.
            let path = cwd.join(typed);
            if path.is_dir() {
                return Err(CommandError::NotAFile(typed.clone()));
            }
            let (repo, file) = file_in_repo(&path, typed, git)?;
            Ok(OpenRequest::History { repo, file })
        }
        Asked::Blame(typed) => {
            let (path, line) = path_and_line(cwd, typed);
            if path.is_dir() {
                return Err(CommandError::NotAFile(typed.clone()));
            }
            if !exists(&path) {
                return Err(CommandError::NotFound(typed.clone()));
            }
            let (repo, file) = file_in_repo(&path, typed, git)?;
            Ok(OpenRequest::Blame { repo, file, line })
        }
        Asked::Compare(range, in_folder) => {
            let (left, right, mode) = split_range(range)?;
            let typed = in_folder.as_deref().unwrap_or(".");
            let repo = if Location::is_ssh(Path::new(typed)) {
                ssh_repo(typed)?
            } else {
                let path = cwd.join(typed);
                if !path.is_dir() {
                    return Err(CommandError::NotAFolder(typed.to_owned()));
                }
                folder(&path, typed, git)?
            };
            Ok(OpenRequest::Compare {
                repo,
                left: left.to_owned(),
                right: right.map(str::to_owned),
                mode,
            })
        }
    }
}

fn ssh_repo(typed: &str) -> Result<String, CommandError> {
    match Location::parse_str(typed) {
        Some(_) => Ok(typed.to_owned()),
        None => Err(CommandError::BadSsh(typed.to_owned())),
    }
}

/// A link counts even when what it points to is gone.
fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// `src/main.rs:42` (or `:42:7`, as compilers print it) as a path and its
/// line; a file really called that wins.
fn path_and_line(cwd: &Path, typed: &str) -> (PathBuf, u32) {
    let whole = cwd.join(typed);
    if exists(&whole) {
        return (whole, 0);
    }
    let numbered = |text: &str| -> Option<(String, u32)> {
        let (path, number) = text.rsplit_once(':')?;
        Some((path.to_owned(), number.parse().ok()?))
    };
    let Some((path, last)) = numbered(typed) else {
        return (whole, 0);
    };
    let (path, line) = numbered(&path).unwrap_or((path, last));
    (cwd.join(path), line)
}

/// The top folder of the repository around `dir`, `None` outside one. One
/// git cannot read (another owner's, a bare one, no git) is left to the
/// app, which says what is wrong and what helps.
fn repo_of_folder(dir: &Path, git: &Result<GitRunner, GitError>) -> Option<String> {
    let dir = normalize(dir);
    match find_repo(&dir, git) {
        Ok((root, _)) => Some(root),
        Err(err) if err.kind == GitErrorKind::NotARepository => None,
        Err(_) => Some(dir.to_string_lossy().into_owned()),
    }
}

fn folder(
    dir: &Path,
    typed: &str,
    git: &Result<GitRunner, GitError>,
) -> Result<String, CommandError> {
    repo_of_folder(dir, git).ok_or_else(|| CommandError::NotARepository(typed.to_owned()))
}

/// The repository around `path` and the file's path in it, `/`-separated
/// and cased as on disk.
fn file_in_repo(
    path: &Path,
    typed: &str,
    git: &Result<GitRunner, GitError>,
) -> Result<(String, String), CommandError> {
    // git runs in the nearest folder still there; the rest is as typed.
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path
        .ancestors()
        .skip(1)
        .find(|p| p.is_dir())
        .ok_or_else(|| CommandError::NotFound(typed.to_owned()))?;
    let rest = path.strip_prefix(dir).unwrap_or(&path);
    let (root, prefix) = find_repo(&normalize(dir), git).map_err(|err| match err.kind {
        GitErrorKind::NotARepository => CommandError::NotARepository(typed.to_owned()),
        _ => CommandError::Git(err),
    })?;
    let rest = as_on_disk(dir, &rest.to_string_lossy().replace('\\', "/"));
    Ok((root, prefix + &rest))
}

/// `name` in `dir` with the case the disk has: on Windows and macOS it can
/// be typed in any case, and git knows only one.
fn as_on_disk(dir: &Path, name: &str) -> String {
    if !cfg!(any(windows, target_os = "macos")) {
        return name.to_owned();
    }
    let names: Vec<String> = dir
        .read_dir()
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    if names.iter().any(|n| n == name) {
        return name.to_owned();
    }
    names
        .into_iter()
        .find(|n| n.to_lowercase() == name.to_lowercase())
        .unwrap_or_else(|| name.to_owned())
}

/// The top folder of the repository around `dir`, and `dir` in it (empty,
/// or ending in `/`).
fn find_repo(dir: &Path, git: &Result<GitRunner, GitError>) -> Result<(String, String), GitError> {
    let git = git.as_ref().map_err(Clone::clone)?;
    let out = git
        .read(dir)
        .args(["rev-parse", "--show-toplevel", "--show-prefix"])
        .run()?;
    let text = out.stdout_text();
    let mut lines = text.lines();
    let root = lines.next().unwrap_or_default();
    let prefix = lines.next().unwrap_or_default().to_owned();
    let root = normalize(Path::new(root)).to_string_lossy().into_owned();
    Ok((root, prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn requests_survive_the_wire_and_the_app_s_arguments() {
        let repo = r"C:\my repo".to_owned();
        let file = "src/ä b.rs".to_owned();
        for request in [
            OpenRequest::Focus,
            OpenRequest::Repo { repo: repo.clone() },
            OpenRequest::File {
                repo: repo.clone(),
                file: file.clone(),
                line: 42,
            },
            OpenRequest::History {
                repo: repo.clone(),
                file: file.clone(),
            },
            OpenRequest::Blame {
                repo: repo.clone(),
                file,
                line: 0,
            },
            OpenRequest::Compare {
                repo: repo.clone(),
                left: "main".into(),
                right: Some("feature".into()),
                mode: Some(CompareMode::SinceFork),
            },
            OpenRequest::Compare {
                repo,
                left: "main".into(),
                right: None,
                mode: None,
            },
        ] {
            assert_eq!(
                OpenRequest::from_fields(&request.fields()),
                Some(request.clone())
            );
            let mut app = vec!["gitbello.exe".to_owned(), "--verbose".to_owned()];
            app.extend(request.app_args());
            assert_eq!(OpenRequest::from_app_args(&app), Some(request));
        }
        for bad in [
            "",
            "repo",
            "open x",
            "file r f x",
            "compare r a b sideways",
            "focus x",
        ] {
            assert_eq!(OpenRequest::from_fields(&args(bad)), None, "{bad}");
        }
        assert_eq!(OpenRequest::from_fields(&["repo".into(), "".into()]), None);
        // Only after `--`, and only with the option.
        assert_eq!(
            OpenRequest::from_app_args(&args("app --open repo /x")),
            None
        );
        assert_eq!(OpenRequest::from_app_args(&args("app -- --repo=/x")), None);
    }

    #[test]
    fn the_command_s_arguments() {
        let open = |line: &str| match parse_command(&args(line)) {
            Ok(Command::Open(asked)) => asked,
            other => panic!("{line}: {other:?}"),
        };
        assert_eq!(open(""), Asked::Here);
        assert_eq!(open("."), Asked::Path(".".into()));
        assert_eq!(open("-- --odd"), Asked::Path("--odd".into()));
        assert_eq!(open("--history a.rs"), Asked::History("a.rs".into()));
        assert_eq!(open("--blame=a.rs:3"), Asked::Blame("a.rs:3".into()));
        assert_eq!(open("--compare a..b"), Asked::Compare("a..b".into(), None));
        assert_eq!(
            open("sub --compare a"),
            Asked::Compare("a".into(), Some("sub".into()))
        );
        assert_eq!(parse_command(&args("--help x")), Ok(Command::Help));
        assert_eq!(parse_command(&args("-V")), Ok(Command::Version));

        for (line, error) in [
            ("--nope", CommandError::UnknownOption("--nope".into())),
            ("--help=1", CommandError::UnknownOption("--help=1".into())),
            ("--history", CommandError::MissingValue("--history")),
            ("--blame=", CommandError::MissingValue("--blame")),
            ("--history a --blame b", CommandError::TwoViews),
            ("a b", CommandError::TwoPaths),
            ("--history a b", CommandError::TwoPaths),
            ("--compare ..", CommandError::BadRange),
            ("--compare a..b..c", CommandError::BadRange),
        ] {
            let got = parse_command(&args(line)).unwrap_err();
            assert_eq!(got, error, "{line}");
            assert!(got.is_usage(), "{line}");
        }
    }

    #[test]
    fn ranges_read_as_git_does() {
        assert_eq!(
            split_range("a..b"),
            Ok(("a", Some("b"), Some(CompareMode::Exact)))
        );
        assert_eq!(
            split_range("a...b"),
            Ok(("a", Some("b"), Some(CompareMode::SinceFork)))
        );
        assert_eq!(
            split_range("a.."),
            Ok(("a", Some("HEAD"), Some(CompareMode::Exact)))
        );
        assert_eq!(split_range("v1.0"), Ok(("v1.0", None, None)));
    }
}
