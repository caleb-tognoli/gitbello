//! Commit profiles: saved identities (name, email, signing key, folders)
//! kept in gitbello's config and applied through git's own includes, so
//! terminals and other tools commit as the same people.
//!
//! Each profile has a git config file of its own in the profiles folder
//! (beside gitbello's config), and gitbello owns a root file there that
//! includes the global profile first, then every folder's
//! `includeIf "gitdir/i:<folder>/"`, shallowest first so the deepest folder
//! wins. The global config includes the root file once, in a section of its
//! own at its end (`[includeIf "gitdir:**"]`), so folder rules win over the
//! global config's own `[user]`. A repository linked to a profile includes
//! its file from its own config, which wins over both.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::git::CancelToken;
use crate::identity::{add_known, CommitIdentity, IdentitySource, KnownIdentity};

/// The root file's name in the profiles folder.
pub const ROOT_FILE: &str = "root.gitconfig";
/// A profile file's extension.
const PROFILE_EXTENSION: &str = "gitconfig";
/// The global config's key that includes the root file: an `includeIf`
/// every repository matches, which git always writes as a new section at
/// the end of the file (a plain `include.path` would join an existing
/// `[include]`, often above the file's own `[user]`).
pub const GLOBAL_INCLUDE_KEY: &str = "includeIf.gitdir:**.path";
/// The keys that say who commits and how they sign: linking a repository,
/// Use as global and clearing folder overrides remove them from a config's
/// own settings.
pub const IDENTITY_KEYS: [&str; 5] = [
    "user.name",
    "user.email",
    "user.signingkey",
    "gpg.format",
    "commit.gpgsign",
];
/// How long listing GPG keys may take (a gpg-agent can hang on startup).
pub const GPG_TIMEOUT: Duration = Duration::from_secs(5);

/// How a profile signs its commits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Signing {
    /// Not signed, even where a wider config signs (`commit.gpgsign=false`).
    #[default]
    Off,
    /// An SSH key: the path of its public key file.
    Ssh(String),
    /// A GPG key: its id.
    Gpg(String),
}

impl Signing {
    pub fn kind(&self) -> &'static str {
        match self {
            Signing::Off => "off",
            Signing::Ssh(_) => "ssh",
            Signing::Gpg(_) => "gpg",
        }
    }

    /// The key (empty when signing is off).
    pub fn key(&self) -> &str {
        match self {
            Signing::Off => "",
            Signing::Ssh(key) | Signing::Gpg(key) => key,
        }
    }

    /// `kind` as [`Signing::kind`] names it, with `key`; `None` for an
    /// unknown kind.
    pub fn from_parts(kind: &str, key: &str) -> Option<Self> {
        match kind {
            "off" | "" => Some(Signing::Off),
            "ssh" => Some(Signing::Ssh(key.to_owned())),
            "gpg" => Some(Signing::Gpg(key.to_owned())),
            _ => None,
        }
    }
}

/// A saved identity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    /// Names its file; made once from the label and never changed, so
    /// renaming a profile keeps every repository linked to it. Empty in a
    /// new profile not saved yet.
    pub id: String,
    pub label: String,
    pub name: String,
    pub email: String,
    pub signing: Signing,
    /// Folders whose repositories commit as this profile, with forward
    /// slashes and no slash at the end.
    pub folders: Vec<String>,
    /// The global identity (at most one profile).
    pub global: bool,
}

/// Why a profile cannot be saved or changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("a profile needs a label")]
    LabelMissing,
    #[error("a profile needs a name")]
    NameMissing,
    #[error("a profile needs an email")]
    EmailMissing,
    #[error("signing needs a key")]
    KeyMissing,
    #[error("another profile is called {0}")]
    LabelTaken(String),
    #[error("{folder} already belongs to {label}")]
    FolderTaken { folder: String, label: String },
    #[error("no such profile")]
    NotFound,
    /// The runtime has no config file, so no folder for profile files.
    #[error("profiles need a config folder")]
    NoFolder,
    #[error("{0}")]
    Config(String),
}

/// A label's id: lowercase ASCII letters, digits and dashes.
pub fn slug(label: &str) -> String {
    let mut slug = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-').to_owned();
    if slug.is_empty() {
        "profile".to_owned()
    } else {
        slug
    }
}

/// A new id for `label` that no profile in `profiles` has (nor the root
/// file's name): its slug, else the slug with `-2`, `-3`, ….
pub fn new_id(label: &str, profiles: &[Profile]) -> String {
    let base = slug(label);
    let taken = |id: &str| id == "root" || profiles.iter().any(|p| p.id.eq_ignore_ascii_case(id));
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken(id))
        .unwrap_or(base)
}

/// `folder` as a rule keeps it: forward slashes, no slash at the end
/// (`C:/` keeps its slash as `C:`).
pub fn normalize_folder(folder: &str) -> String {
    let folder = folder.trim().replace('\\', "/");
    folder.trim_end_matches('/').to_owned()
}

/// `profile` trimmed and checked against the `others` saved: label, name
/// and email set, a key when it signs, its label and folders not another
/// profile's. Folders are normalized and listed once.
pub fn validate(profile: &Profile, others: &[Profile]) -> Result<Profile, ProfileError> {
    let mut clean = profile.clone();
    clean.label = profile.label.trim().to_owned();
    clean.name = profile.name.trim().to_owned();
    clean.email = profile.email.trim().to_owned();
    if clean.label.is_empty() {
        return Err(ProfileError::LabelMissing);
    }
    if clean.name.is_empty() {
        return Err(ProfileError::NameMissing);
    }
    if clean.email.is_empty() {
        return Err(ProfileError::EmailMissing);
    }
    clean.signing = match &profile.signing {
        Signing::Off => Signing::Off,
        Signing::Ssh(key) | Signing::Gpg(key) if key.trim().is_empty() => {
            return Err(ProfileError::KeyMissing)
        }
        Signing::Ssh(key) => Signing::Ssh(key.trim().replace('\\', "/")),
        Signing::Gpg(key) => Signing::Gpg(key.trim().to_owned()),
    };
    let others: Vec<&Profile> = others
        .iter()
        .filter(|p| profile.id.is_empty() || p.id != profile.id)
        .collect();
    if let Some(other) = others.iter().find(|p| same_label(&p.label, &clean.label)) {
        return Err(ProfileError::LabelTaken(other.label.clone()));
    }
    let mut folders: Vec<String> = Vec::new();
    for folder in profile.folders.iter().map(|f| normalize_folder(f)) {
        if folder.is_empty() || folders.iter().any(|f| same_path(f, &folder)) {
            continue;
        }
        if let Some(other) = others
            .iter()
            .find(|p| p.folders.iter().any(|f| same_path(f, &folder)))
        {
            return Err(ProfileError::FolderTaken {
                folder,
                label: other.label.clone(),
            });
        }
        folders.push(folder);
    }
    clean.folders = folders;
    Ok(clean)
}

fn same_label(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether two paths name the same file or folder as git compares them
/// here: slashes either way, ignoring case on Windows.
pub fn same_path(a: &str, b: &str) -> bool {
    let (a, b) = (git_path_text(a), git_path_text(b));
    if cfg!(windows) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

fn git_path_text(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

/// `path` with forward slashes, as git config values hold paths.
pub fn git_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The file of profile `id` in the profiles folder `dir`.
pub fn profile_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.{PROFILE_EXTENSION}"))
}

/// The root file in the profiles folder `dir`.
pub fn root_file(dir: &Path) -> PathBuf {
    dir.join(ROOT_FILE)
}

/// The keys and values of a profile's file, in order.
pub fn profile_entries(profile: &Profile) -> Vec<(String, String)> {
    let mut entries = vec![
        ("user.name".to_owned(), profile.name.clone()),
        ("user.email".to_owned(), profile.email.clone()),
    ];
    let signing: &[(&str, &str)] = match &profile.signing {
        Signing::Off => &[("commit.gpgsign", "false")],
        Signing::Ssh(key) => &[
            ("gpg.format", "ssh"),
            ("user.signingkey", key),
            ("commit.gpgsign", "true"),
        ],
        Signing::Gpg(key) => &[
            ("gpg.format", "openpgp"),
            ("user.signingkey", key),
            ("commit.gpgsign", "true"),
        ],
    };
    entries.extend(
        signing
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    );
    entries
}

/// The `includeIf` condition of a folder rule: `gitdir/i:` on Windows
/// (paths ignore case there), `gitdir:` elsewhere, and a slash at the end
/// so every repository under the folder matches.
pub fn folder_condition(folder: &str) -> String {
    let prefix = if cfg!(windows) {
        "gitdir/i:"
    } else {
        "gitdir:"
    };
    format!("{prefix}{}/", normalize_folder(folder))
}

/// The root file's keys and values, in order: the global profile's
/// `include.path` first, then each folder's `includeIf`, shallowest first.
pub fn root_entries(profiles: &[Profile], dir: &Path) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    if let Some(global) = profiles.iter().find(|p| p.global) {
        entries.push((
            "include.path".to_owned(),
            git_path(&profile_file(dir, &global.id)),
        ));
    }
    let mut rules: Vec<(&str, &Profile)> = profiles
        .iter()
        .flat_map(|p| p.folders.iter().map(move |f| (f.as_str(), p)))
        .collect();
    rules.sort_by(|a, b| depth_order(a.0, b.0));
    for (folder, profile) in rules {
        entries.push((
            format!("includeIf.{}.path", folder_condition(folder)),
            git_path(&profile_file(dir, &profile.id)),
        ));
    }
    entries
}

/// Shallow folders first; folders as deep sorted by name.
fn depth_order(a: &str, b: &str) -> Ordering {
    let depth = |f: &str| {
        normalize_folder(f)
            .split('/')
            .filter(|s| !s.is_empty())
            .count()
    };
    depth(a).cmp(&depth(b)).then_with(|| a.cmp(b))
}

/// Whether the global config needs to include the root file: some profile
/// is global or has folders.
pub fn needs_global_include(profiles: &[Profile]) -> bool {
    profiles.iter().any(|p| p.global || !p.folders.is_empty())
}

/// Whether a folder rule for `folder` matches a repository whose git dir
/// (its common dir, `.git`) is `git_dir`, as git's `gitdir` condition does.
pub fn folder_matches(folder: &str, git_dir: &Path) -> bool {
    let folder = format!("{}/", normalize_folder(folder));
    let git_dir = git_path(git_dir);
    if cfg!(windows) {
        git_dir.to_lowercase().starts_with(&folder.to_lowercase())
    } else {
        git_dir.starts_with(&folder)
    }
}

/// The folder rule that applies to a repository whose common git dir is
/// `git_dir`: the deepest matching folder of any profile.
pub fn folder_rule<'a>(profiles: &'a [Profile], git_dir: &Path) -> Option<(&'a Profile, &'a str)> {
    profiles
        .iter()
        .flat_map(|p| p.folders.iter().map(move |f| (p, f.as_str())))
        .filter(|(_, f)| folder_matches(f, git_dir))
        .max_by(|a, b| depth_order(a.1, b.1))
}

/// The profile whose file is `path` (a file in the profiles folder `dir`).
pub fn profile_for_file<'a>(
    profiles: &'a [Profile],
    dir: &Path,
    path: &str,
) -> Option<&'a Profile> {
    profiles
        .iter()
        .find(|p| same_path(&git_path(&profile_file(dir, &p.id)), path))
}

/// The id of a profile file that an `include.path` value `value` names
/// (any `<id>.gitconfig` in `dir` except the root file), whether or not the
/// profile still exists.
pub fn included_profile_id(dir: &Path, value: &str) -> Option<String> {
    let value = git_path_text(value);
    let (folder, file) = value.rsplit_once('/')?;
    if !same_path(folder, &git_path(dir)) {
        return None;
    }
    let id = file.strip_suffix(&format!(".{PROFILE_EXTENSION}"))?;
    (!id.is_empty() && !file.eq_ignore_ascii_case(ROOT_FILE)).then(|| id.to_owned())
}

/// How the profile in effect applies to a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileHow {
    /// Linked from the repository's own config.
    Repository,
    /// A folder rule for this folder.
    Folder(String),
    /// The global identity.
    Global,
}

/// The profile a repository commits as, and how it applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileUse {
    pub id: String,
    pub label: String,
    pub how: ProfileHow,
}

/// The profile in effect for `identity` (read in a repository whose common
/// git dir is `git_dir`): the one whose file sets its email, if any.
pub fn profile_use(
    profiles: &[Profile],
    dir: &Path,
    identity: &CommitIdentity,
    git_dir: Option<&Path>,
) -> Option<ProfileUse> {
    let file = identity.origin_file.as_deref()?;
    let profile = profile_for_file(profiles, dir, &git_path(file))?;
    let how = if identity.source == IdentitySource::Repository {
        ProfileHow::Repository
    } else {
        let folder = git_dir.and_then(|git_dir| {
            profile
                .folders
                .iter()
                .filter(|f| folder_matches(f, git_dir))
                .max_by(|a, b| depth_order(a, b))
        });
        match folder {
            Some(folder) => ProfileHow::Folder(folder.clone()),
            None if profile.global => ProfileHow::Global,
            None => ProfileHow::Folder(profile.folders.first().cloned().unwrap_or_default()),
        }
    };
    Some(ProfileUse {
        id: profile.id.clone(),
        label: profile.label.clone(),
        how,
    })
}

/// Where a config key is read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigTarget {
    /// The global config file (`--global`).
    Global,
    /// A repository's own config (`--local`).
    Repository(PathBuf),
    /// A file (`--file`).
    File(PathBuf),
    /// Every config git reads outside a repository (system and global,
    /// with their includes); for reading only.
    Effective,
}

/// A key removed from a config, with every value it had, so undo can put
/// it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedKey {
    pub target: ConfigTarget,
    pub key: String,
    pub values: Vec<String>,
}

/// What undoing Use as global, removing a profile or clearing folder
/// overrides puts back: the profiles as they were (when they changed) and
/// the keys removed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileUndo {
    pub profiles: Option<Vec<Profile>>,
    pub removed: Vec<RemovedKey>,
}

/// A Home repository's identity as the identities job read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeIdentity {
    pub repo: PathBuf,
    /// Its common git dir (what folder rules match).
    pub git_dir: Option<PathBuf>,
    pub identity: Option<CommitIdentity>,
    /// Its own config's `include.path` values.
    pub includes: Vec<String>,
}

impl HomeIdentity {
    /// The profile the repository's own config links to, if any.
    pub fn linked(&self, dir: &Path) -> Option<String> {
        self.includes
            .iter()
            .rev()
            .find_map(|v| included_profile_id(dir, v))
    }
}

/// The identities in use across Home, as [`crate::runtime::Runtime::load_identities`] reads them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IdentityScan {
    pub known: Vec<KnownIdentity>,
    pub repos: Vec<HomeIdentity>,
}

impl IdentityScan {
    /// What the scan reads once `profile` is the global identity: the
    /// global config's own name and email are gone, and the repositories
    /// that took them commit as the profile.
    pub fn use_as_global(&mut self, dir: &Path, profile: &Profile) {
        for home in &mut self.repos {
            if home
                .identity
                .as_ref()
                .is_some_and(|i| i.source == IdentitySource::Global)
            {
                let file = profile_file(dir, &profile.id);
                home.identity = Some(CommitIdentity {
                    name: profile.name.clone(),
                    email: profile.email.clone(),
                    source: IdentitySource::Include(format!("{}.{PROFILE_EXTENSION}", profile.id)),
                    origin_file: Some(file),
                });
            }
        }
        self.known.clear();
        self.add_repo_identities();
    }

    /// What the scan reads once profile `id` is gone: no repository links
    /// to it, and those that committed as it fall back to the global
    /// identity.
    pub fn remove_profile(&mut self, dir: &Path, id: &str) {
        self.known.retain(|k| k.global);
        let global = self.known.first().cloned();
        for home in &mut self.repos {
            home.includes
                .retain(|v| included_profile_id(dir, v).as_deref() != Some(id));
            let from_it = home
                .identity
                .as_ref()
                .and_then(|i| i.origin_file.as_deref())
                .and_then(|file| included_profile_id(dir, &git_path(file)))
                .is_some_and(|from| from == id);
            if from_it {
                home.identity = global.as_ref().map(|g| CommitIdentity {
                    name: g.name.clone(),
                    email: g.email.clone(),
                    source: IdentitySource::Global,
                    origin_file: None,
                });
            }
        }
        self.add_repo_identities();
    }

    fn add_repo_identities(&mut self) {
        for identity in self.repos.iter().filter_map(|r| r.identity.as_ref()) {
            add_known(
                &mut self.known,
                KnownIdentity {
                    name: identity.name.clone(),
                    email: identity.email.clone(),
                    global: false,
                },
            );
        }
    }
}

/// A profile with the Home repositories linked to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRow {
    pub profile: Profile,
    pub linked: Vec<PathBuf>,
}

/// Commit as…'s list and the Commit profiles window's: the profiles, the
/// identities in use that no profile has, and each Home repository's link.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfilesOverview {
    pub profiles: Vec<ProfileRow>,
    pub in_use: Vec<KnownIdentity>,
    /// Each Home repository read, with the profile its config links to.
    pub links: Vec<(PathBuf, Option<String>)>,
}

/// Merges the profiles with a scan of Home's identities.
pub fn overview(
    profiles: &[Profile],
    dir: Option<&Path>,
    scan: Option<&IdentityScan>,
) -> ProfilesOverview {
    let links: Vec<(PathBuf, Option<String>)> = scan
        .map(|s| {
            s.repos
                .iter()
                .map(|r| (r.repo.clone(), dir.and_then(|d| r.linked(d))))
                .collect()
        })
        .unwrap_or_default();
    let rows = profiles
        .iter()
        .map(|p| ProfileRow {
            profile: p.clone(),
            linked: links
                .iter()
                .filter(|(_, id)| id.as_deref() == Some(p.id.as_str()))
                .map(|(repo, _)| repo.clone())
                .collect(),
        })
        .collect();
    let in_use = scan
        .map(|s| {
            s.known
                .iter()
                .filter(|k| {
                    !profiles
                        .iter()
                        .any(|p| p.name == k.name && p.email.eq_ignore_ascii_case(&k.email))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    ProfilesOverview {
        profiles: rows,
        in_use,
        links,
    }
}

/// Home repositories under one of a profile's folders that commit as
/// someone else through their own config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderOverride {
    pub folder: String,
    pub repos: Vec<PathBuf>,
}

/// The folder overrides of profile `id`: per folder, the Home repositories
/// the folder's rule applies to (no deeper rule wins there) whose own
/// config sets who commits (own keys, or another profile linked).
pub fn folder_overrides(
    profiles: &[Profile],
    dir: &Path,
    scan: &IdentityScan,
    id: &str,
) -> Vec<FolderOverride> {
    let Some(profile) = profiles.iter().find(|p| p.id == id) else {
        return Vec::new();
    };
    profile
        .folders
        .iter()
        .filter_map(|folder| {
            let repos: Vec<PathBuf> = scan
                .repos
                .iter()
                .filter(|r| {
                    let Some(git_dir) = r.git_dir.as_deref() else {
                        return false;
                    };
                    let rule = folder_rule(profiles, git_dir);
                    let ours = rule.is_some_and(|(p, f)| p.id == id && f == folder);
                    let own = r
                        .identity
                        .as_ref()
                        .is_some_and(|i| i.source == IdentitySource::Repository);
                    ours && own && r.linked(dir).as_deref() != Some(id)
                })
                .map(|r| r.repo.clone())
                .collect();
            (!repos.is_empty()).then(|| FolderOverride {
                folder: folder.clone(),
                repos,
            })
        })
        .collect()
}

/// An SSH public key in `~/.ssh`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshKey {
    /// The `.pub` file, with forward slashes (what `user.signingkey` takes).
    pub path: String,
    /// Its type (`ssh-ed25519`).
    pub kind: String,
    /// Its comment, usually an email.
    pub comment: String,
}

/// A GPG secret key that can sign.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpgKey {
    /// The long key id.
    pub id: String,
    /// Its first user id (`Name <email>`).
    pub user: String,
}

/// The keys Signing can pick from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SigningKeys {
    pub ssh: Vec<SshKey>,
    pub gpg: Vec<GpgKey>,
}

/// The public keys (`*.pub`) in the folder `dir`, by file name; none when
/// it does not exist.
pub fn ssh_keys(dir: &Path) -> Vec<SshKey> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut keys: Vec<SshKey> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "pub"))
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            let line = text.lines().find(|l| !l.trim().is_empty())?;
            let mut parts = line.split_whitespace();
            let kind = parts.next()?.to_owned();
            if !is_ssh_key_type(&kind) {
                return None;
            }
            parts.next()?;
            let comment = parts.collect::<Vec<_>>().join(" ");
            Some(SshKey {
                path: git_path(&path),
                kind,
                comment,
            })
        })
        .collect();
    keys.sort_by(|a, b| a.path.cmp(&b.path));
    keys
}

/// Whether `kind` names an SSH public key type (`ssh-ed25519`,
/// `ecdsa-sha2-nistp256`, `sk-ssh-ed25519@openssh.com`).
fn is_ssh_key_type(kind: &str) -> bool {
    ["ssh-", "ecdsa-", "sk-"]
        .iter()
        .any(|p| kind.starts_with(p))
}

/// The secret keys that can sign in `gpg --with-colons --list-secret-keys`
/// output: not expired, revoked, invalid or disabled, with a signing
/// capability on the key or a subkey.
pub fn parse_gpg_keys(colons: &str) -> Vec<GpgKey> {
    let mut keys: Vec<GpgKey> = Vec::new();
    // The key being read, while it can sign and has no user id yet.
    let mut current: Option<String> = None;
    for line in colons.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(':').collect();
        let field = |n: usize| fields.get(n).copied().unwrap_or("");
        match field(0) {
            "sec" => {
                let validity = field(1);
                let caps = field(11);
                let usable = !matches!(validity, "e" | "r" | "i" | "d")
                    && !caps.contains('D')
                    && caps.contains('S');
                current = usable
                    .then(|| field(4).to_owned())
                    .filter(|id| !id.is_empty());
            }
            "uid" if !matches!(field(1), "r" | "e" | "i") => {
                if let Some(id) = current.take() {
                    keys.push(GpgKey {
                        id,
                        user: unescape_colons(field(9)),
                    });
                }
            }
            _ => {}
        }
    }
    if let Some(id) = current {
        keys.push(GpgKey {
            id,
            user: String::new(),
        });
    }
    keys
}

/// gpg's `\xNN` escapes in a colon-listing field.
fn unescape_colons(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'x') {
            if let Some(byte) = text
                .get(i + 2..i + 4)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                out.push(byte);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The gpg programs to try: `gpg.program` when set, else `gpg` and, on
/// Windows, the one Git for Windows ships beside `git` (`git_exe`).
pub fn gpg_candidates(program: Option<&str>, git_exe: &Path) -> Vec<PathBuf> {
    if let Some(program) = program.map(str::trim).filter(|p| !p.is_empty()) {
        return vec![PathBuf::from(program)];
    }
    let mut candidates = vec![PathBuf::from("gpg")];
    if cfg!(windows) {
        // `<git>/cmd/git.exe` or `<git>/mingw64/bin/git.exe` → `<git>/usr/bin/gpg.exe`.
        for up in [2, 3] {
            let mut dir = git_exe.to_path_buf();
            for _ in 0..up {
                dir.pop();
            }
            let gpg = dir.join("usr").join("bin").join("gpg.exe");
            if gpg.is_file() && !candidates.contains(&gpg) {
                candidates.push(gpg);
            }
        }
    }
    candidates
}

/// The secret keys that can sign, from the first of `candidates` that runs
/// (no prompt, no console window, at most `limit`); none when gpg is
/// missing, fails or takes too long.
pub fn gpg_keys(candidates: &[PathBuf], cancel: &CancelToken, limit: Duration) -> Vec<GpgKey> {
    for program in candidates {
        let mut cmd = Command::new(program);
        cmd.args(["--batch", "--no-tty", "--with-colons", "--list-secret-keys"]);
        match crate::avatars::curl::run(cmd, None, cancel, limit) {
            Ok(out) if out.success => return parse_gpg_keys(&String::from_utf8_lossy(&out.stdout)),
            Ok(_) => return Vec::new(),
            Err(crate::avatars::curl::HttpError::NoCurl(_)) => continue,
            Err(_) => return Vec::new(),
        }
    }
    Vec::new()
}

/// The config's `[[profiles]]` array.
pub fn profiles_value(profiles: &[Profile]) -> toml::Value {
    use toml::Value;
    let items = profiles
        .iter()
        .map(|p| {
            let mut table = toml::Table::new();
            for (key, value) in [
                ("id", &p.id),
                ("label", &p.label),
                ("name", &p.name),
                ("email", &p.email),
            ] {
                table.insert(key.into(), Value::String(value.clone()));
            }
            table.insert("signing".into(), Value::String(p.signing.kind().into()));
            if !p.signing.key().is_empty() {
                table.insert("key".into(), Value::String(p.signing.key().into()));
            }
            if !p.folders.is_empty() {
                table.insert(
                    "folders".into(),
                    Value::Array(p.folders.iter().cloned().map(Value::String).collect()),
                );
            }
            if p.global {
                table.insert("global".into(), Value::Boolean(true));
            }
            Value::Table(table)
        })
        .collect();
    Value::Array(items)
}

/// Reads [`profiles_value`]'s form. An entry without an id or label, with
/// an id seen before or an unknown signing kind is skipped; only the first
/// global profile stays global.
pub fn parse_profiles(value: Option<toml::Value>) -> Vec<Profile> {
    let Some(toml::Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut profiles: Vec<Profile> = Vec::new();
    for item in items {
        let toml::Value::Table(mut table) = item else {
            continue;
        };
        let mut text = |key: &str| match table.remove(key) {
            Some(toml::Value::String(text)) => text.trim().to_owned(),
            _ => String::new(),
        };
        let (id, label, name, email) = (text("id"), text("label"), text("name"), text("email"));
        let (kind, key) = (text("signing"), text("key"));
        let Some(signing) = Signing::from_parts(&kind, &key) else {
            continue;
        };
        if id.is_empty() || label.is_empty() || profiles.iter().any(|p| p.id == id) {
            continue;
        }
        let folders = match table.remove("folders") {
            Some(toml::Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str().map(normalize_folder))
                .filter(|f| !f.is_empty())
                .collect(),
            _ => Vec::new(),
        };
        let global = matches!(table.remove("global"), Some(toml::Value::Boolean(true)))
            && !profiles.iter().any(|p| p.global);
        profiles.push(Profile {
            id,
            label,
            name,
            email,
            signing,
            folders,
            global,
        });
    }
    profiles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str, label: &str, folders: &[&str]) -> Profile {
        Profile {
            id: id.into(),
            label: label.into(),
            name: "Sam Lee".into(),
            email: format!("sam@{id}.example"),
            folders: folders.iter().map(|f| (*f).to_owned()).collect(),
            ..Profile::default()
        }
    }

    #[test]
    fn profiles_round_trip_through_the_config() {
        let mut work = profile("work", "Work", &["C:/wörk dir"]);
        work.signing = Signing::Ssh("C:/Users/sam/.ssh/id_ed25519.pub".into());
        work.global = true;
        let home = profile("home", "Home", &[]);
        let value = profiles_value(&[work.clone(), home.clone()]);
        assert_eq!(parse_profiles(Some(value)), vec![work, home]);
        let text = "[[p]]\nid = \"a\"\nlabel = \"A\"\nsigning = \"pgp\"\n\
                    [[p]]\nid = \"b\"\nlabel = \"B\"\nglobal = true\n\
                    [[p]]\nid = \"b\"\nlabel = \"B again\"\n\
                    [[p]]\nid = \"c\"\nlabel = \"C\"\nglobal = true\n";
        let mut table: toml::Table = text.parse().unwrap();
        let read = parse_profiles(table.remove("p"));
        let ids: Vec<(&str, bool)> = read.iter().map(|p| (p.id.as_str(), p.global)).collect();
        assert_eq!(ids, [("b", true), ("c", false)]);
    }

    #[test]
    fn ids_are_slugs_kept_apart() {
        assert_eq!(slug("Work"), "work");
        assert_eq!(slug("work!"), "work");
        assert_eq!(slug("  Ünï Côde  "), "n-c-de");
        assert_eq!(slug("!!!"), "profile");
        let work = profile("work", "Work", &[]);
        assert_eq!(new_id("work!", std::slice::from_ref(&work)), "work-2");
        assert_eq!(
            new_id("work", &[work, profile("work-2", "x", &[])]),
            "work-3"
        );
        assert_eq!(new_id("Root", &[]), "root-2");
    }

    #[test]
    fn validation_trims_and_refuses_what_clashes() {
        let work = profile("work", "Work", &["C:/work"]);
        let mut draft = Profile {
            label: " Home ".into(),
            name: " Sam ".into(),
            email: " sam@home.example ".into(),
            folders: vec!["C:\\home\\".into(), "C:/home".into()],
            ..Profile::default()
        };
        let clean = validate(&draft, std::slice::from_ref(&work)).unwrap();
        assert_eq!(
            (
                clean.label.as_str(),
                clean.name.as_str(),
                clean.folders.clone()
            ),
            ("Home", "Sam", vec!["C:/home".to_owned()])
        );
        draft.label = "WORK".into();
        assert_eq!(
            validate(&draft, std::slice::from_ref(&work)),
            Err(ProfileError::LabelTaken("Work".into()))
        );
        draft.label = "Home".into();
        draft.folders = vec!["C:/work/".into()];
        assert_eq!(
            validate(&draft, std::slice::from_ref(&work)),
            Err(ProfileError::FolderTaken {
                folder: "C:/work".into(),
                label: "Work".into()
            })
        );
        // Saving a profile again is not a clash with itself.
        assert!(validate(&work, std::slice::from_ref(&work)).is_ok());
        draft.folders.clear();
        draft.signing = Signing::Ssh(" ".into());
        assert_eq!(validate(&draft, &[]), Err(ProfileError::KeyMissing));
        draft.name = String::new();
        assert_eq!(validate(&draft, &[]), Err(ProfileError::NameMissing));
    }

    #[test]
    fn files_say_who_commits_and_how_they_sign() {
        let mut p = profile("work", "Work", &[]);
        let keys = |p: &Profile| -> Vec<String> {
            profile_entries(p)
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect()
        };
        assert_eq!(
            keys(&p),
            [
                "user.name=Sam Lee",
                "user.email=sam@work.example",
                "commit.gpgsign=false"
            ]
        );
        p.signing = Signing::Gpg("ABCD".into());
        assert_eq!(
            keys(&p)[2..],
            [
                "gpg.format=openpgp",
                "user.signingkey=ABCD",
                "commit.gpgsign=true"
            ]
        );
    }

    #[test]
    fn the_root_file_puts_the_global_profile_first_and_deep_folders_last() {
        let dir = Path::new("C:/cfg/profiles");
        let mut oss = profile("oss", "OSS", &["C:/work/oss"]);
        let work = profile("work", "Work", &["C:/work", "D:/clients/a/b"]);
        oss.global = true;
        let entries = root_entries(&[work, oss], dir);
        let cond = |f: &str| format!("includeIf.{}.path", folder_condition(f));
        assert_eq!(
            entries,
            vec![
                (
                    "include.path".to_owned(),
                    "C:/cfg/profiles/oss.gitconfig".to_owned()
                ),
                (cond("C:/work"), "C:/cfg/profiles/work.gitconfig".to_owned()),
                (
                    cond("C:/work/oss"),
                    "C:/cfg/profiles/oss.gitconfig".to_owned()
                ),
                (
                    cond("D:/clients/a/b"),
                    "C:/cfg/profiles/work.gitconfig".to_owned()
                ),
            ]
        );
        assert!(folder_condition("C:\\work\\").ends_with(":C:/work/"));
    }

    #[test]
    fn the_deepest_folder_rule_applies() {
        let profiles = [
            profile("work", "Work", &["/src/work"]),
            profile("oss", "OSS", &["/src/work/oss"]),
        ];
        let rule = |p: &str| folder_rule(&profiles, Path::new(p)).map(|(p, f)| (p.id.clone(), f));
        assert_eq!(
            rule("/src/work/oss/a/.git"),
            Some(("oss".into(), "/src/work/oss"))
        );
        assert_eq!(rule("/src/work/b/.git"), Some(("work".into(), "/src/work")));
        assert_eq!(rule("/src/workshop/.git"), None);
    }

    #[test]
    fn include_values_name_profiles_in_the_folder() {
        let dir = Path::new("C:/cfg/profiles");
        assert_eq!(
            included_profile_id(dir, "C:/cfg/profiles/work.gitconfig"),
            Some("work".into())
        );
        assert_eq!(
            included_profile_id(dir, "C:/cfg/profiles/root.gitconfig"),
            None
        );
        assert_eq!(
            included_profile_id(dir, "C:/elsewhere/work.gitconfig"),
            None
        );
        assert_eq!(included_profile_id(dir, "../work.inc"), None);
    }

    #[test]
    fn lists_gpg_keys_that_can_sign() {
        let colons = "\
sec:u:255:22:AAAA1111BBBB2222:1700000000:::u:::scESC:::+:::ed25519:::0:
fpr:::::::::0123456789ABCDEFAAAA1111BBBB2222:
uid:u::::1700000000::HASH::Sam Lee <sam@work.example>::::::::::0:
ssb:u:255:18:CCCC:1700000000::::::e:::+:::cv25519::
sec:e:255:22:EXPIRED0EXPIRED0:1600000000:1650000000::u:::sc:::+:::ed25519:::0:
uid:e::::1600000000::HASH::Old <old@example>::::::::::0:
sec:u:3072:1:ENCRYPTONLY00000:1700000000:::u:::eE:::+::::::0:
uid:u::::1700000000::HASH::Enc <enc@example>::::::::::0:
sec:u:255:22:DISABLED00000000:1700000000:::u:::scESCD:::+::::::0:
uid:u::::1700000000::HASH::Off <off@example>::::::::::0:
sec:u:255:22:SUBKEYSIGNS00000:1700000000:::u:::cS:::+::::::0:
uid:r::::1700000000::HASH::Revoked uid <r@example>::::::::::0:
uid:u::::1700000000::HASH::Zoë \\x3a Q <zq@example>::::::::::0:
";
        assert_eq!(
            parse_gpg_keys(colons),
            vec![
                GpgKey {
                    id: "AAAA1111BBBB2222".into(),
                    user: "Sam Lee <sam@work.example>".into()
                },
                GpgKey {
                    id: "SUBKEYSIGNS00000".into(),
                    user: "Zoë : Q <zq@example>".into()
                },
            ]
        );
        assert!(parse_gpg_keys("").is_empty());
    }

    #[test]
    fn gpg_program_comes_first_and_a_missing_one_lists_nothing() {
        let git = Path::new("C:/nowhere/cmd/git.exe");
        assert_eq!(
            gpg_candidates(Some(" /opt/gpg2 "), git),
            vec![PathBuf::from("/opt/gpg2")]
        );
        assert_eq!(gpg_candidates(None, git)[0], PathBuf::from("gpg"));
        let missing = [PathBuf::from("gitbello-no-such-gpg")];
        assert!(gpg_keys(&missing, &CancelToken::new(), GPG_TIMEOUT).is_empty());
    }
}
