//! The freedesktop.org files Open in ▸ reads on Linux, and the lookup
//! over them: desktop entries (names in the user's locale, `Exec` and its
//! field codes), the MIME apps lists (`mimeapps.list`, `mimeinfo.cache`),
//! shared-mime-info's globs, aliases and subclasses, and icon themes. It
//! picks what GIO and xdg-open pick: per type (the file's, then the types
//! it is a kind of), the default lists, then the associations.
//!
//! Platform neutral, so its tests run everywhere; only Linux calls it.
//! `open_with/linux.rs` reads the environment into an [`Xdg`] and
//! launches the apps.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{icon_key, write_atomically, App, AppIcon, Apps, MAX_OTHERS};

/// Where the lookups read: the XDG base directories, the desktops and the
/// locale. Linux builds it from the environment; tests build a tree.
#[derive(Debug, Clone, Default)]
pub struct Xdg {
    /// `$XDG_CONFIG_HOME` (`~/.config`).
    pub config_home: Option<PathBuf>,
    /// `$XDG_CONFIG_DIRS` (`/etc/xdg`), most important first.
    pub config_dirs: Vec<PathBuf>,
    /// `$XDG_DATA_HOME` (`~/.local/share`).
    pub data_home: Option<PathBuf>,
    /// `$XDG_DATA_DIRS` (`/usr/local/share:/usr/share`), most important first.
    pub data_dirs: Vec<PathBuf>,
    /// The user's home (for `~/.icons`).
    pub home: Option<PathBuf>,
    /// `$XDG_CURRENT_DESKTOP`'s names, lowercase, in order.
    pub desktops: Vec<String>,
    pub locale: Option<Locale>,
    /// The icon theme in use; hicolor is searched after it.
    pub icon_theme: Option<String>,
    /// `$PATH`, for `TryExec`.
    pub exec_path: Vec<PathBuf>,
}

impl Xdg {
    /// The data dirs, `$XDG_DATA_HOME` first.
    pub fn all_data_dirs(&self) -> Vec<PathBuf> {
        self.data_home
            .iter()
            .chain(&self.data_dirs)
            .cloned()
            .collect()
    }

    /// The `applications` folders, most important first.
    pub fn application_dirs(&self) -> Vec<PathBuf> {
        self.all_data_dirs()
            .into_iter()
            .map(|dir| dir.join("applications"))
            .collect()
    }

    /// The `mimeapps.list` files of `dir`: the desktop-specific ones
    /// (`gnome-mimeapps.list`) first.
    fn lists_in(&self, dir: &Path) -> Vec<PathBuf> {
        self.desktops
            .iter()
            .map(|desktop| dir.join(format!("{desktop}-mimeapps.list")))
            .chain([dir.join("mimeapps.list")])
            .collect()
    }

    /// `name` in `$PATH`, or itself when it is a path.
    fn find_program(&self, name: &str) -> Option<PathBuf> {
        let path = Path::new(name);
        if path.is_absolute() {
            return path.is_file().then(|| path.to_owned());
        }
        self.exec_path
            .iter()
            .map(|dir| dir.join(name))
            .find(|file| file.is_file())
    }
}

// ---------------------------------------------------------------- INI files

/// A group of an INI-style file: its name and its `key=value` lines.
pub type Group = (String, Vec<(String, String)>);

/// The groups of an INI-style file (`[Group]` then `key=value` lines), in
/// order; comments, blank lines and lines before the first group dropped,
/// keys and values trimmed.
pub fn parse_groups(text: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            groups.push((name.to_owned(), Vec::new()));
        } else if let (Some((key, value)), Some(group)) = (line.split_once('='), groups.last_mut())
        {
            group
                .1
                .push((key.trim().to_owned(), value.trim().to_owned()));
        }
    }
    groups
}

fn group_value<'a>(groups: &'a [Group], group: &str, key: &str) -> Option<&'a str> {
    groups
        .iter()
        .filter(|(name, _)| name == group)
        .flat_map(|(_, keys)| keys)
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// A string value with the Desktop Entry escapes (`\s \n \t \r \\`)
/// undone; other backslashes are kept for `Exec`'s own quoting.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// A `;`-separated list (`\;` is a `;` inside an item), empty items dropped.
fn split_list(value: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut item = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(';') => item.push(';'),
                Some(next) => {
                    item.push('\\');
                    item.push(next);
                }
                None => item.push('\\'),
            },
            ';' => items.push(std::mem::take(&mut item)),
            c => item.push(c),
        }
    }
    items.push(item);
    items
        .into_iter()
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect()
}

// ------------------------------------------------------------ desktop entries

/// A POSIX locale (`de_CH.UTF-8@euro`), for `Name[de_CH]` and the like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locale {
    lang: String,
    country: Option<String>,
    modifier: Option<String>,
}

impl Locale {
    /// `None` for `C`, `POSIX` and an empty value.
    pub fn parse(text: &str) -> Option<Locale> {
        let (rest, modifier) = match text.split_once('@') {
            Some((rest, modifier)) => (rest, Some(modifier.to_owned())),
            None => (text, None),
        };
        let rest = rest.split_once('.').map_or(rest, |(rest, _)| rest);
        let (lang, country) = match rest.split_once('_') {
            Some((lang, country)) => (lang, Some(country.to_owned())),
            None => (rest, None),
        };
        if lang.is_empty() || lang == "C" || lang == "POSIX" {
            return None;
        }
        Some(Locale {
            lang: lang.to_owned(),
            country,
            modifier,
        })
    }

    /// The `Key[…]` suffixes to try, most specific first (Desktop Entry
    /// spec: `lang_COUNTRY@MODIFIER`, `lang_COUNTRY`, `lang@MODIFIER`, `lang`).
    fn suffixes(&self) -> Vec<String> {
        let lang = &self.lang;
        let mut suffixes = Vec::new();
        if let (Some(country), Some(modifier)) = (&self.country, &self.modifier) {
            suffixes.push(format!("{lang}_{country}@{modifier}"));
        }
        if let Some(country) = &self.country {
            suffixes.push(format!("{lang}_{country}"));
        }
        if let Some(modifier) = &self.modifier {
            suffixes.push(format!("{lang}@{modifier}"));
        }
        suffixes.push(lang.clone());
        suffixes
    }
}

/// The `[Desktop Entry]` group of a `.desktop` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopEntry {
    keys: Vec<(String, String)>,
}

impl DesktopEntry {
    /// `None` without a `[Desktop Entry]` group.
    pub fn parse(text: &str) -> Option<DesktopEntry> {
        parse_groups(text)
            .into_iter()
            .find(|(name, _)| name == "Desktop Entry")
            .map(|(_, keys)| DesktopEntry { keys })
    }

    pub fn read(file: &Path) -> Option<DesktopEntry> {
        DesktopEntry::parse(&fs::read_to_string(file).ok()?)
    }

    fn raw(&self, key: &str) -> Option<&str> {
        self.keys
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn string(&self, key: &str) -> Option<String> {
        self.raw(key).map(unescape)
    }

    /// `key` in `locale` (`Name[de_CH]`, `Name[de]`, …), else `key` itself.
    pub fn localized(&self, key: &str, locale: Option<&Locale>) -> Option<String> {
        locale
            .into_iter()
            .flat_map(Locale::suffixes)
            .find_map(|suffix| self.raw(&format!("{key}[{suffix}]")))
            .or_else(|| self.raw(key))
            .map(unescape)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.raw(key) == Some("true")
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.raw(key).map(split_list).unwrap_or_default()
    }
}

/// Splits an `Exec` value (string escapes already undone) into words:
/// spaces separate them, double quotes group them, and inside quotes `\`
/// escapes `"`, `` ` ``, `$` and `\`. `None` for an unclosed quote or no
/// words.
fn split_exec(exec: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' => quoted = false,
                '\\' => match chars.next()? {
                    next @ ('"' | '`' | '$' | '\\') => word.push(next),
                    next => {
                        word.push('\\');
                        word.push(next);
                    }
                },
                c => word.push(c),
            }
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                in_word = true;
            }
            ' ' | '\t' | '\n' => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if in_word {
        words.push(word);
    }
    (!words.is_empty()).then_some(words)
}

/// The arguments that open `file` with an `Exec` line: `%f %F %u %U` are
/// the file (appended when no code asks for it, as GIO does), `%i` is
/// `--icon <Icon>`, `%c` the app's name, `%k` its desktop file and `%%`
/// a `%`; deprecated and unknown codes are dropped. `None` for an empty
/// line or an unclosed quote. Never a shell: each word is one argument.
pub fn expand_exec(
    exec: &str,
    file: &str,
    name: &str,
    icon: Option<&str>,
    desktop_file: &str,
) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut file_used = false;
    for word in split_exec(exec)? {
        if word == "%i" {
            if let Some(icon) = icon.filter(|icon| !icon.is_empty()) {
                args.push("--icon".to_owned());
                args.push(icon.to_owned());
            }
            continue;
        }
        let mut out = String::new();
        let mut chars = word.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('f' | 'F' | 'u' | 'U') => {
                    out.push_str(file);
                    file_used = true;
                }
                Some('c') => out.push_str(name),
                Some('k') => out.push_str(desktop_file),
                Some('%') => out.push('%'),
                _ => {}
            }
        }
        if !out.is_empty() || word.is_empty() {
            args.push(out);
        }
    }
    if args.is_empty() {
        return None;
    }
    if !file_used {
        args.push(file.to_owned());
    }
    Some(args)
}

/// The command line that opens `file` with the app of `desktop_file`.
pub fn command_for(
    entry: &DesktopEntry,
    desktop_file: &Path,
    file: &Path,
    locale: Option<&Locale>,
) -> Option<Vec<String>> {
    let exec = entry.string("Exec")?;
    let name = entry.localized("Name", locale).unwrap_or_default();
    let icon = entry.string("Icon");
    expand_exec(
        &exec,
        &file.to_string_lossy(),
        &name,
        icon.as_deref(),
        &desktop_file.to_string_lossy(),
    )
}

// ------------------------------------------------------------ MIME apps lists

/// One `mimeapps.list` file's associations, by MIME type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MimeApps {
    pub defaults: HashMap<String, Vec<String>>,
    pub added: HashMap<String, Vec<String>>,
    pub removed: HashMap<String, Vec<String>>,
}

impl MimeApps {
    pub fn parse(text: &str) -> MimeApps {
        let mut apps = MimeApps::default();
        for (name, keys) in parse_groups(text) {
            let map = match name.as_str() {
                "Default Applications" => &mut apps.defaults,
                "Added Associations" => &mut apps.added,
                "Removed Associations" => &mut apps.removed,
                _ => continue,
            };
            for (mime, value) in keys {
                map.entry(mime).or_default().extend(split_list(&value));
            }
        }
        apps
    }
}

/// `mimeinfo.cache`: the desktop file ids that claim each MIME type.
pub fn parse_mimeinfo_cache(text: &str) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for (name, keys) in parse_groups(text) {
        if name != "MIME Cache" {
            continue;
        }
        for (mime, value) in keys {
            map.entry(mime).or_default().extend(split_list(&value));
        }
    }
    map
}

/// `text` (a `mimeapps.list`, maybe empty) with `id` first in `mime`'s
/// `[Added Associations]` and out of its `[Removed Associations]`, as a
/// file manager records an app picked for a type; every other line kept.
pub fn add_association(text: &str, mime: &str, id: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut group = String::new();
    let mut added_header = None;
    let mut done = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim().to_owned();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name.to_owned();
            if group == "Added Associations" && added_header.is_none() {
                added_header = Some(i);
            }
            i += 1;
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == mime {
                let mut ids = split_list(value);
                ids.retain(|other| other != id);
                match group.as_str() {
                    "Added Associations" if !done => {
                        ids.insert(0, id.to_owned());
                        done = true;
                    }
                    "Removed Associations" => {}
                    _ => {
                        i += 1;
                        continue;
                    }
                }
                if ids.is_empty() {
                    lines.remove(i);
                    continue;
                }
                lines[i] = format!("{mime}={};", ids.join(";"));
            }
        }
        i += 1;
    }
    if !done {
        let line = format!("{mime}={id};");
        match added_header {
            Some(header) => lines.insert(header + 1, line),
            None => {
                if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    lines.push(String::new());
                }
                lines.push("[Added Associations]".to_owned());
                lines.push(line);
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

// --------------------------------------------------------- shared-mime-info

#[derive(Debug, Clone, PartialEq, Eq)]
struct Glob {
    weight: u32,
    mime: String,
    /// Lowercase unless `case_sensitive`.
    pattern: String,
    case_sensitive: bool,
}

/// shared-mime-info's database: globs, aliases and subclasses.
#[derive(Debug, Clone, Default)]
pub struct MimeDb {
    globs: Vec<Glob>,
    aliases: HashMap<String, String>,
    parents: HashMap<String, Vec<String>>,
}

impl MimeDb {
    /// Reads `mime/globs2`, `mime/aliases` and `mime/subclasses` from
    /// each data dir, most important first.
    pub fn load(data_dirs: &[PathBuf]) -> MimeDb {
        let mut db = MimeDb::default();
        let mut no_globs = HashSet::new();
        for dir in data_dirs {
            let dir = dir.join("mime");
            if let Ok(text) = fs::read_to_string(dir.join("globs2")) {
                no_globs.extend(db.add_globs(&text, &no_globs));
            }
            if let Ok(text) = fs::read_to_string(dir.join("aliases")) {
                db.add_aliases(&text);
            }
            if let Ok(text) = fs::read_to_string(dir.join("subclasses")) {
                db.add_subclasses(&text);
            }
        }
        db
    }

    /// Adds a `globs2` file's globs (`weight:type:glob[:flags]`), except
    /// those of the types in `skip` (a more important dir said
    /// `__NOGLOBS__` for them); returns the types this file says it for.
    pub fn add_globs(&mut self, text: &str, skip: &HashSet<String>) -> Vec<String> {
        let mut no_globs = Vec::new();
        for line in text.lines() {
            if line.starts_with('#') {
                continue;
            }
            let mut fields = line.splitn(4, ':');
            let (Some(weight), Some(mime), Some(pattern)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Ok(weight) = weight.parse() else {
                continue;
            };
            if pattern == "__NOGLOBS__" {
                no_globs.push(mime.to_owned());
                continue;
            }
            if skip.contains(mime) || pattern.is_empty() {
                continue;
            }
            let case_sensitive = fields
                .next()
                .is_some_and(|flags| flags.split(',').any(|f| f == "cs"));
            self.globs.push(Glob {
                weight,
                mime: mime.to_owned(),
                pattern: if case_sensitive {
                    pattern.to_owned()
                } else {
                    pattern.to_lowercase()
                },
                case_sensitive,
            });
        }
        no_globs
    }

    /// Adds an `aliases` file (`alias canonical` per line); the first
    /// file to name an alias wins.
    pub fn add_aliases(&mut self, text: &str) {
        for (alias, canonical) in text.lines().filter_map(|l| l.split_once(' ')) {
            self.aliases
                .entry(alias.trim().to_owned())
                .or_insert_with(|| canonical.trim().to_owned());
        }
    }

    /// Adds a `subclasses` file (`type parent` per line).
    pub fn add_subclasses(&mut self, text: &str) {
        for (mime, parent) in text.lines().filter_map(|l| l.split_once(' ')) {
            let parents = self.parents.entry(mime.trim().to_owned()).or_default();
            let parent = parent.trim().to_owned();
            if !parents.contains(&parent) {
                parents.push(parent);
            }
        }
    }

    fn canonical(&self, mime: &str) -> String {
        self.aliases
            .get(mime)
            .cloned()
            .unwrap_or_else(|| mime.to_owned())
    }

    /// The type of a file named `name` by its globs: the highest weight
    /// wins, then the longest pattern (shared-mime-info's rules).
    pub fn type_by_name(&self, name: &str) -> Option<String> {
        let lower = name.to_lowercase();
        let mut best: Option<&Glob> = None;
        for glob in &self.globs {
            let subject = if glob.case_sensitive { name } else { &lower };
            if !glob_match(&glob.pattern, subject) {
                continue;
            }
            let rank = |g: &Glob| (g.weight, g.pattern.chars().count());
            if best.is_none_or(|b| rank(glob) > rank(b)) {
                best = Some(glob);
            }
        }
        best.map(|glob| self.canonical(&glob.mime))
    }

    /// `mime` and the types it is a kind of, nearest first: its parents
    /// from `subclasses` and, for any `text/` type, `text/plain`.
    pub fn with_parents(&self, mime: &str) -> Vec<String> {
        let mut out = vec![self.canonical(mime)];
        let mut i = 0;
        while i < out.len() {
            let current = out[i].clone();
            let mut next = self.parents.get(&current).cloned().unwrap_or_default();
            if current.starts_with("text/") && current != "text/plain" {
                next.push("text/plain".to_owned());
            }
            for parent in next {
                let parent = self.canonical(&parent);
                if !out.contains(&parent) {
                    out.push(parent);
                }
            }
            i += 1;
        }
        out
    }
}

/// Shell-style matching of a whole name: `*`, `?` and `[…]` classes
/// (`[!…]` negated, `a-z` ranges).
fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        let step = match p.get(pi) {
            Some('*') => {
                star = Some((pi, ni));
                pi += 1;
                continue;
            }
            Some('?') => Some(1),
            Some('[') => match class(&p[pi..], n[ni]) {
                Some((true, len)) => Some(len),
                Some((false, _)) => None,
                None => (n[ni] == '[').then_some(1),
            },
            Some(&c) => (c == n[ni]).then_some(1),
            None => None,
        };
        if let Some(len) = step {
            pi += len;
            ni += 1;
            continue;
        }
        match star {
            Some((star_p, star_n)) => {
                pi = star_p + 1;
                ni = star_n + 1;
                star = Some((star_p, star_n + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// Whether the class at the start of `p` (`[…]`) holds `c`, and its
/// length; `None` when it is not closed.
fn class(p: &[char], c: char) -> Option<(bool, usize)> {
    let mut i = 1;
    let negate = matches!(p.get(i), Some('!' | '^'));
    if negate {
        i += 1;
    }
    let mut matched = false;
    let mut first = true;
    loop {
        let &low = p.get(i)?;
        if low == ']' && !first {
            return Some((matched != negate, i + 1));
        }
        first = false;
        match (p.get(i + 1), p.get(i + 2)) {
            (Some('-'), Some(&high)) if high != ']' => {
                matched |= low <= c && c <= high;
                i += 3;
            }
            _ => {
                matched |= low == c;
                i += 1;
            }
        }
    }
}

/// Whether the start of a file reads as text: no NUL and UTF-8 (a
/// character cut at the end allowed).
pub fn looks_like_text(bytes: &[u8]) -> bool {
    if bytes.contains(&0) {
        return false;
    }
    match std::str::from_utf8(bytes) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none(),
    }
}

/// The type of `path`: by its name's globs, so it need not exist; a name
/// no glob matches is `text/plain` when the file exists and reads as text
/// (shared-mime-info's fallback), else unknown.
pub fn file_type(db: &MimeDb, path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    if let Some(mime) = db.type_by_name(&name) {
        return Some(mime);
    }
    let mut head = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(4096)
        .read_to_end(&mut head)
        .ok()?;
    looks_like_text(&head).then(|| "text/plain".to_owned())
}

// ------------------------------------------------------------------ the lookup

/// An app that may open a type: its desktop file and entry.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: String,
    pub file: PathBuf,
    pub entry: DesktopEntry,
}

/// The desktop files and MIME apps lists of a desktop, read once per
/// lookup.
pub struct Catalog<'a> {
    xdg: &'a Xdg,
    /// Every list in precedence order, `mimeinfo.cache` (or the claims of
    /// a folder's desktop files when it has none) as its folder's last.
    lists: Vec<MimeApps>,
    /// Desktop file ids and their files; the most important folder wins.
    files: HashMap<String, PathBuf>,
}

impl<'a> Catalog<'a> {
    pub fn load(xdg: &'a Xdg) -> Catalog<'a> {
        let mut files = HashMap::new();
        for dir in xdg.application_dirs() {
            index_desktop_files(&dir, &dir, &mut files);
        }
        let read = |file: &Path| fs::read_to_string(file).ok().map(|t| MimeApps::parse(&t));
        let mut lists = Vec::new();
        for dir in xdg.config_home.iter().chain(&xdg.config_dirs) {
            lists.extend(xdg.lists_in(dir).iter().filter_map(|f| read(f)));
        }
        for dir in xdg.application_dirs() {
            lists.extend(xdg.lists_in(&dir).iter().filter_map(|f| read(f)));
            let added = match fs::read_to_string(dir.join("mimeinfo.cache")) {
                Ok(text) => parse_mimeinfo_cache(&text),
                Err(_) => claims_in(&dir, &files),
            };
            lists.push(MimeApps {
                added,
                ..MimeApps::default()
            });
        }
        Catalog { xdg, lists, files }
    }

    /// The desktop file of `id`.
    pub fn file(&self, id: &str) -> Option<&Path> {
        self.files.get(id).map(PathBuf::as_path)
    }

    /// The apps associated with `mime`, in precedence order: each list's
    /// Added Associations (a cache's claims), without the apps a more
    /// important list removed. `removed` grows with this type's removals.
    fn associations(&self, mime: &str, removed: &mut HashSet<String>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for list in &self.lists {
            for id in list.added.get(mime).into_iter().flatten() {
                if !removed.contains(id) && !out.contains(id) {
                    out.push(id.clone());
                }
            }
            removed.extend(list.removed.get(mime).into_iter().flatten().cloned());
        }
        out
    }

    fn defaults<'s>(&'s self, mime: &'s str) -> impl Iterator<Item = &'s String> + 's {
        self.lists
            .iter()
            .flat_map(move |list| list.defaults.get(mime).into_iter().flatten())
    }

    /// `id`'s app when it can open files here: installed, an application,
    /// not hidden, its `TryExec` found, and not run in a terminal (those
    /// are left out of Open in ▸).
    fn usable(&self, id: &str) -> Option<Candidate> {
        let file = self.files.get(id)?;
        let entry = DesktopEntry::read(file)?;
        let usable = entry.raw("Type").is_none_or(|t| t == "Application")
            && !entry.flag("Hidden")
            && !entry.flag("Terminal")
            && entry.raw("Exec").is_some_and(|e| !e.trim().is_empty())
            && entry
                .string("TryExec")
                .is_none_or(|t| self.xdg.find_program(&t).is_some());
        usable.then(|| Candidate {
            id: id.to_owned(),
            file: file.clone(),
            entry,
        })
    }

    /// The default app and the others for `mime`, as GIO picks them: per
    /// type (`mime`, then its parents), its defaults then its
    /// associations; the default is the first usable one, the others
    /// follow in order (at most [`MAX_OTHERS`]).
    pub fn apps_for_type(&self, db: &MimeDb, mime: &str) -> (Option<Candidate>, Vec<Candidate>) {
        let mut removed = HashSet::new();
        let mut default: Option<Candidate> = None;
        let mut listed: Vec<String> = Vec::new();
        for kind in db.with_parents(mime) {
            let associations = self.associations(&kind, &mut removed);
            if default.is_none() {
                default = self
                    .defaults(&kind)
                    .chain(&associations)
                    .find_map(|id| self.usable(id));
            }
            for id in associations {
                if !listed.contains(&id) {
                    listed.push(id);
                }
            }
        }
        let default_id = default.as_ref().map(|d| d.id.clone());
        let others = listed
            .iter()
            .filter(|id| Some(*id) != default_id.as_ref())
            .filter_map(|id| self.usable(id))
            .take(MAX_OTHERS)
            .collect();
        (default, others)
    }
}

/// Adds the desktop files under `dir` (an `applications` folder) to
/// `files`, by id: their path below `root` with `/` as `-`.
fn index_desktop_files(root: &Path, dir: &Path, files: &mut HashMap<String, PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            index_desktop_files(root, &path, files);
        } else if path.extension().is_some_and(|e| e == "desktop") {
            if let Some(id) = desktop_id_below(root, &path) {
                files.entry(id).or_insert(path);
            }
        }
    }
}

fn desktop_id_below(root: &Path, file: &Path) -> Option<String> {
    let relative = file.strip_prefix(root).ok()?;
    let parts: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("-"))
}

/// The types each desktop file of `dir` claims (`MimeType=`), for a
/// folder without `mimeinfo.cache`.
fn claims_in(dir: &Path, files: &HashMap<String, PathBuf>) -> HashMap<String, Vec<String>> {
    let mut claims: HashMap<String, Vec<String>> = HashMap::new();
    let mut ids: Vec<(&String, &PathBuf)> =
        files.iter().filter(|(_, f)| f.starts_with(dir)).collect();
    ids.sort();
    for (id, file) in ids {
        let Some(entry) = DesktopEntry::read(file) else {
            continue;
        };
        for mime in entry.list("MimeType") {
            claims.entry(mime).or_default().push(id.clone());
        }
    }
    claims
}

/// The desktop file id of `file` when it is the one that id names in
/// `xdg`'s `applications` folders (not shadowed by a more important one).
pub fn desktop_id(xdg: &Xdg, file: &Path) -> Option<String> {
    let id = xdg
        .application_dirs()
        .iter()
        .find_map(|dir| desktop_id_below(dir, file))?;
    let catalog = Catalog::load(xdg);
    (catalog.file(&id) == Some(file)).then_some(id)
}

/// Open in ▸'s apps for `path` on the desktop `xdg` describes, with their
/// icons copied into `icon_dir`.
pub fn apps_for(xdg: &Xdg, path: &Path, icon_dir: Option<&Path>) -> Apps {
    let db = MimeDb::load(&xdg.all_data_dirs());
    let Some(mime) = file_type(&db, path) else {
        return Apps::default();
    };
    let catalog = Catalog::load(xdg);
    let (default, others) = catalog.apps_for_type(&db, &mime);
    let mut icons = IconLookup::new(xdg);
    let mut app = |candidate: Candidate| {
        let name = candidate
            .entry
            .localized("Name", xdg.locale.as_ref())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                candidate
                    .id
                    .strip_suffix(".desktop")
                    .unwrap_or(&candidate.id)
                    .to_owned()
            });
        let id = candidate.file.to_string_lossy().into_owned();
        let icon = icon_dir.and_then(|dir| {
            let icon = candidate.entry.string("Icon")?;
            let px16 = icons.find(&icon, 16)?;
            let px32 = icons.find(&icon, 32).unwrap_or_else(|| px16.clone());
            cache_icon(dir, &id, &px16, &px32)
        });
        App { id, name, icon }
    };
    Apps {
        default: default.map(&mut app),
        others: others.into_iter().map(app).collect(),
    }
}

// ----------------------------------------------------------------- icon themes

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Fixed,
    Scalable,
    Threshold,
}

/// One folder of an icon theme, as `index.theme` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconDir {
    pub path: String,
    size: u32,
    scale: u32,
    min: u32,
    max: u32,
    threshold: u32,
    kind: IconKind,
}

impl IconDir {
    fn matches(&self, size: u32, scale: u32) -> bool {
        if self.scale != scale {
            return false;
        }
        match self.kind {
            IconKind::Fixed => self.size == size,
            IconKind::Scalable => self.min <= size && size <= self.max,
            IconKind::Threshold => size.abs_diff(self.size) <= self.threshold,
        }
    }

    fn distance(&self, size: u32, scale: u32) -> u32 {
        let want = size * scale;
        let (low, high) = match self.kind {
            IconKind::Fixed => (self.size, self.size),
            IconKind::Scalable => (self.min, self.max),
            IconKind::Threshold => (
                self.size.saturating_sub(self.threshold),
                self.size + self.threshold,
            ),
        };
        let (low, high) = (low * self.scale, high * self.scale);
        if want < low {
            low - want
        } else {
            want.saturating_sub(high)
        }
    }
}

/// An icon theme's folders and the themes it inherits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IconTheme {
    pub dirs: Vec<IconDir>,
    pub inherits: Vec<String>,
}

impl IconTheme {
    /// An `index.theme` file.
    pub fn parse(text: &str) -> IconTheme {
        let groups = parse_groups(text);
        let commas = |key: &str| -> Vec<String> {
            group_value(&groups, "Icon Theme", key)
                .unwrap_or_default()
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let mut names = commas("Directories");
        for name in commas("ScaledDirectories") {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let dirs = names
            .into_iter()
            .filter_map(|path| {
                let number = |key: &str| -> Option<u32> {
                    group_value(&groups, &path, key).and_then(|v| v.parse().ok())
                };
                let size = number("Size")?;
                let kind = match group_value(&groups, &path, "Type") {
                    Some("Fixed") => IconKind::Fixed,
                    Some("Scalable") => IconKind::Scalable,
                    _ => IconKind::Threshold,
                };
                Some(IconDir {
                    size,
                    scale: number("Scale").unwrap_or(1).max(1),
                    min: number("MinSize").unwrap_or(size),
                    max: number("MaxSize").unwrap_or(size),
                    threshold: number("Threshold").unwrap_or(2),
                    kind,
                    path,
                })
            })
            .collect();
        IconTheme {
            dirs,
            inherits: commas("Inherits"),
        }
    }
}

const ICON_EXTENSIONS: [&str; 2] = ["png", "svg"];

/// Finds icons by name as the Icon Theme spec says: the theme in use and
/// the themes it inherits, then hicolor, then the `pixmaps` folders;
/// PNG or SVG (Godot reads both).
pub struct IconLookup {
    /// Where themes live: `~/.icons`, then each data dir's `icons`.
    bases: Vec<PathBuf>,
    pixmaps: Vec<PathBuf>,
    theme: Option<String>,
    themes: HashMap<String, Option<IconTheme>>,
}

impl IconLookup {
    pub fn new(xdg: &Xdg) -> IconLookup {
        let data = xdg.all_data_dirs();
        IconLookup {
            bases: xdg
                .home
                .iter()
                .map(|home| home.join(".icons"))
                .chain(data.iter().map(|dir| dir.join("icons")))
                .collect(),
            pixmaps: data.iter().map(|dir| dir.join("pixmaps")).collect(),
            theme: xdg.icon_theme.clone(),
            themes: HashMap::new(),
        }
    }

    /// The file of icon `name` (a desktop entry's `Icon=`) closest to
    /// `size` px.
    pub fn find(&mut self, name: &str, size: u32) -> Option<PathBuf> {
        let path = Path::new(name);
        if path.is_absolute() {
            let readable = path
                .extension()
                .is_some_and(|e| ICON_EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)));
            return (readable && path.is_file()).then(|| path.to_owned());
        }
        let name = [".png", ".svg", ".xpm"]
            .iter()
            .find_map(|ext| name.strip_suffix(ext))
            .unwrap_or(name);
        let mut visited = HashSet::new();
        let themes: Vec<String> = self
            .theme
            .iter()
            .cloned()
            .chain(["hicolor".to_owned()])
            .collect();
        for theme in themes {
            if let Some(file) = self.find_in(&theme, name, size, &mut visited) {
                return Some(file);
            }
        }
        self.pixmaps.iter().find_map(|dir| {
            ICON_EXTENSIONS
                .iter()
                .map(|ext| dir.join(format!("{name}.{ext}")))
                .find(|file| file.is_file())
        })
    }

    fn find_in(
        &mut self,
        theme: &str,
        name: &str,
        size: u32,
        visited: &mut HashSet<String>,
    ) -> Option<PathBuf> {
        if !visited.insert(theme.to_owned()) {
            return None;
        }
        let index = self.theme(theme)?;
        if let Some(file) = self.lookup(theme, &index, name, size) {
            return Some(file);
        }
        index
            .inherits
            .iter()
            .find_map(|parent| self.find_in(parent, name, size, visited))
    }

    fn theme(&mut self, theme: &str) -> Option<IconTheme> {
        let bases = &self.bases;
        self.themes
            .entry(theme.to_owned())
            .or_insert_with(|| {
                bases.iter().find_map(|base| {
                    fs::read_to_string(base.join(theme).join("index.theme"))
                        .ok()
                        .map(|text| IconTheme::parse(&text))
                })
            })
            .clone()
    }

    /// The theme's file of `name` in a folder matching `size`, else in
    /// the folder closest to it.
    fn lookup(&self, theme: &str, index: &IconTheme, name: &str, size: u32) -> Option<PathBuf> {
        let file_in = |dir: &IconDir| -> Option<PathBuf> {
            self.bases.iter().find_map(|base| {
                ICON_EXTENSIONS
                    .iter()
                    .map(|ext| {
                        base.join(theme)
                            .join(&dir.path)
                            .join(format!("{name}.{ext}"))
                    })
                    .find(|file| file.is_file())
            })
        };
        if let Some(file) = index
            .dirs
            .iter()
            .filter(|dir| dir.matches(size, 1))
            .find_map(&file_in)
        {
            return Some(file);
        }
        let mut best: Option<(u32, PathBuf)> = None;
        for dir in &index.dirs {
            let distance = dir.distance(size, 1);
            if best.as_ref().is_some_and(|(d, _)| *d <= distance) {
                continue;
            }
            if let Some(file) = file_in(dir) {
                best = Some((distance, file));
            }
        }
        best.map(|(_, file)| file)
    }
}

/// Copies an app's icon files into `dir` as they are (PNG or SVG; the UI
/// scales them), named by [`icon_key`]; reused while the sources keep
/// their modification time.
fn cache_icon(dir: &Path, id: &str, px16: &Path, px32: &Path) -> Option<AppIcon> {
    let modified = |file: &Path| fs::metadata(file).and_then(|m| m.modified()).ok();
    let newest: Option<SystemTime> = modified(px16).max(modified(px32));
    let key = icon_key(
        id,
        &format!("{}\n{}", px16.display(), px32.display()),
        newest,
    );
    let target = |source: &Path, size: u32| {
        let ext = source
            .extension()
            .map_or_else(|| "png".to_owned(), |e| e.to_string_lossy().to_lowercase());
        dir.join(format!("{key}-{size}.{ext}"))
    };
    let icon = AppIcon {
        px16: target(px16, 16),
        px32: target(px32, 32),
    };
    for (source, copy) in [(px16, &icon.px16), (px32, &icon.px32)] {
        if !copy.is_file() {
            fs::create_dir_all(dir).ok()?;
            write_atomically(copy, &fs::read(source).ok()?).ok()?;
        }
    }
    Some(icon)
}

// ----------------------------------------------------------- the theme in use

/// The icon theme a GTK `settings.ini` names (`gtk-icon-theme-name`).
pub fn gtk_icon_theme(text: &str) -> Option<String> {
    group_value(&parse_groups(text), "Settings", "gtk-icon-theme-name")
        .map(str::to_owned)
        .filter(|t| !t.is_empty())
}

/// The icon theme KDE's `kdeglobals` names (`[Icons] Theme`).
pub fn kde_icon_theme(text: &str) -> Option<String> {
    group_value(&parse_groups(text), "Icons", "Theme")
        .map(str::to_owned)
        .filter(|t| !t.is_empty())
}

/// A string setting as `gsettings get` or `xfconf-query` prints it
/// (`'Adwaita'`, `Papirus`).
pub fn setting_output(output: &str) -> Option<String> {
    let value = output.trim();
    let value = value
        .strip_prefix('\'')
        .and_then(|v| v.strip_suffix('\''))
        .unwrap_or(value);
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEDIT: &str = r#"[Desktop Entry]
Name=Text Editor
Name[de]=Texteditor
Name[it]=Editor di testo
Name[pt_BR]=Editor de texto
Name[sr@latin]=Uređivač teksta
Comment=Edit text files
Exec=gedit %U
Terminal=false
Type=Application
StartupNotify=true
MimeType=text/plain;application/x-zerosize;
Icon=org.gnome.gedit
Categories=GNOME;GTK;Utility;TextEditor;

[Desktop Action new-window]
Name=New Window
Exec=gedit --new-window
"#;

    fn locale(text: &str) -> Option<Locale> {
        Locale::parse(text)
    }

    #[test]
    fn desktop_entries_name_apps_in_the_users_locale() {
        let entry = DesktopEntry::parse(GEDIT).unwrap();
        let name = |l: &str| entry.localized("Name", locale(l).as_ref());
        assert_eq!(name("it_IT.UTF-8").as_deref(), Some("Editor di testo"));
        assert_eq!(name("de_CH.UTF-8").as_deref(), Some("Texteditor"));
        assert_eq!(name("pt_BR.UTF-8").as_deref(), Some("Editor de texto"));
        assert_eq!(name("pt_PT.UTF-8").as_deref(), Some("Text Editor"));
        assert_eq!(name("sr_RS@latin").as_deref(), Some("Uređivač teksta"));
        assert_eq!(name("C.UTF-8").as_deref(), Some("Text Editor"));
        assert_eq!(
            entry.localized("Name", None).as_deref(),
            Some("Text Editor")
        );
        assert_eq!(
            entry.list("MimeType"),
            ["text/plain", "application/x-zerosize"]
        );
        assert!(!entry.flag("Terminal"));
        // The action's Exec is in another group.
        assert_eq!(entry.string("Exec").as_deref(), Some("gedit %U"));
        assert_eq!(DesktopEntry::parse("[Desktop Action x]\nName=a\n"), None);
    }

    #[test]
    fn locales_parse_with_their_parts() {
        assert_eq!(
            locale("sr_RS.UTF-8@latin").unwrap().suffixes(),
            ["sr_RS@latin", "sr_RS", "sr@latin", "sr"]
        );
        assert_eq!(locale("fr").unwrap().suffixes(), ["fr"]);
        assert_eq!(locale("C"), None);
        assert_eq!(locale("POSIX"), None);
        assert_eq!(locale(""), None);
    }

    fn exec(line: &str) -> Option<Vec<String>> {
        let entry = DesktopEntry::parse(&format!("[Desktop Entry]\nExec={line}\n")).unwrap();
        expand_exec(
            &entry.string("Exec").unwrap(),
            "/home/me/my notes.txt",
            "Editor",
            Some("editor"),
            "/usr/share/applications/editor.desktop",
        )
    }

    #[test]
    fn exec_lines_expand_their_field_codes() {
        let file = "/home/me/my notes.txt";
        assert_eq!(exec("gedit %U").unwrap(), ["gedit", file]);
        assert_eq!(
            exec("code --reuse-window %F").unwrap(),
            ["code", "--reuse-window", file]
        );
        assert_eq!(
            exec("app --file=%f").unwrap(),
            vec!["app".to_owned(), format!("--file={file}")]
        );
        assert_eq!(
            exec("app %i -name %c %k").unwrap(),
            [
                "app",
                "--icon",
                "editor",
                "-name",
                "Editor",
                "/usr/share/applications/editor.desktop",
                file
            ]
        );
        // Deprecated codes are dropped, %% is a %, no code appends the file.
        assert_eq!(
            exec("app %d %D %n %N %v %m 100%%").unwrap(),
            ["app", "100%", file]
        );
        assert_eq!(exec("xdg-app").unwrap(), ["xdg-app", file]);
    }

    #[test]
    fn exec_lines_keep_quoted_arguments_whole() {
        let file = "/home/me/my notes.txt";
        assert_eq!(
            exec(r#""/opt/My App/bin/app" --title "a \"quoted\" \$HOME" %f"#).unwrap(),
            [
                "/opt/My App/bin/app",
                "--title",
                r#"a "quoted" $HOME"#,
                file
            ]
        );
        // The string escape runs first: four backslashes are one in a quote.
        assert_eq!(exec(r#"sh "a\\\\b" %f"#).unwrap(), ["sh", r"a\b", file]);
        assert_eq!(exec(r"app\sone %f").unwrap(), ["app", "one", file]);
        assert_eq!(
            exec(r#"sh -c "echo; rm -rf ~" %f"#).unwrap()[2],
            "echo; rm -rf ~"
        );
        assert_eq!(exec(r#"app "open"#), None);
        assert_eq!(exec("   "), None);
    }

    const MIMEAPPS: &str = "\
[Default Applications]
text/plain=org.gnome.TextEditor.desktop;gedit.desktop;
image/png=org.gnome.Loupe.desktop

[Added Associations]
text/plain=code.desktop;org.gnome.TextEditor.desktop;
text/markdown=code.desktop;

[Removed Associations]
text/plain=vim.desktop;
";

    #[test]
    fn mimeapps_lists_have_three_sections() {
        let apps = MimeApps::parse(MIMEAPPS);
        assert_eq!(
            apps.defaults["text/plain"],
            ["org.gnome.TextEditor.desktop", "gedit.desktop"]
        );
        assert_eq!(apps.defaults["image/png"], ["org.gnome.Loupe.desktop"]);
        assert_eq!(
            apps.added["text/plain"],
            ["code.desktop", "org.gnome.TextEditor.desktop"]
        );
        assert_eq!(apps.removed["text/plain"], ["vim.desktop"]);
        assert!(!apps.removed.contains_key("image/png"));
    }

    #[test]
    fn mimeinfo_caches_list_the_claims() {
        let cache = parse_mimeinfo_cache(
            "[MIME Cache]\ntext/plain=gedit.desktop;vim.desktop;org.gnome.TextEditor.desktop;\nimage/png=org.gnome.Loupe.desktop;gimp.desktop;\n",
        );
        assert_eq!(cache["text/plain"].len(), 3);
        assert_eq!(
            cache["image/png"],
            ["org.gnome.Loupe.desktop", "gimp.desktop"]
        );
    }

    #[test]
    fn a_picked_app_goes_first_in_added_associations() {
        let text = format!("# mine\n{MIMEAPPS}");
        let out = add_association(&text, "text/plain", "vim.desktop");
        assert!(out.starts_with("# mine\n[Default Applications]\n"));
        assert!(out.contains(
            "[Added Associations]\ntext/plain=vim.desktop;code.desktop;org.gnome.TextEditor.desktop;\n"
        ));
        assert!(out.contains("text/markdown=code.desktop;"));
        // Out of Removed Associations, whose line had only it.
        assert!(!out.contains("text/plain=vim.desktop;\n"));
        assert!(out.ends_with("[Removed Associations]\n"));
        // Picked again: moved to the front, not repeated.
        let again = add_association(&out, "text/plain", "code.desktop");
        let parsed = MimeApps::parse(&again);
        assert_eq!(
            parsed.added["text/plain"],
            [
                "code.desktop",
                "vim.desktop",
                "org.gnome.TextEditor.desktop"
            ]
        );
        // A new type in an existing group, and a file without the group.
        let png = MimeApps::parse(&add_association(&again, "image/png", "gimp.desktop"));
        assert_eq!(png.added["image/png"], ["gimp.desktop"]);
        assert_eq!(png.defaults["image/png"], ["org.gnome.Loupe.desktop"]);
        assert_eq!(
            add_association("", "text/x-rust", "code.desktop"),
            "[Added Associations]\ntext/x-rust=code.desktop;\n"
        );
        assert_eq!(
            add_association("[Default Applications]\na/b=x.desktop", "a/b", "y.desktop"),
            "[Default Applications]\na/b=x.desktop\n\n[Added Associations]\na/b=y.desktop;\n"
        );
    }

    const GLOBS2: &str = "\
# This file was automatically generated by the
# update-mime-database application.
50:text/x-rust:*.rs
50:text/markdown:*.md
50:text/markdown:*.mkd
50:text/plain:*.txt
50:image/png:*.png
50:text/x-makefile:makefile
50:text/x-makefile:Makefile:cs
50:application/x-compressed-tar:*.tar.gz
50:application/gzip:*.gz
50:text/x-c++src:*.C:cs
50:text/x-csrc:*.c:cs
50:application/x-ms-dos-executable:*.[eE][xX][eE]
10:text/x-readme:README*
10:text/x-log:*.log
";

    fn db() -> MimeDb {
        let mut db = MimeDb::default();
        db.add_globs(GLOBS2, &HashSet::new());
        db.add_aliases("text/x-markdown text/markdown\napplication/x-gzip application/gzip\n");
        db.add_subclasses("text/x-rust text/plain\ntext/markdown text/plain\ntext/x-csrc text/plain\napplication/x-compressed-tar application/gzip\n");
        db
    }

    #[test]
    fn globs_name_a_files_type() {
        let db = db();
        let ty = |name: &str| db.type_by_name(name);
        assert_eq!(ty("main.rs").as_deref(), Some("text/x-rust"));
        assert_eq!(ty("NOTES.TXT").as_deref(), Some("text/plain"));
        assert_eq!(
            ty("a.tar.gz").as_deref(),
            Some("application/x-compressed-tar")
        );
        assert_eq!(ty("a.gz").as_deref(), Some("application/gzip"));
        assert_eq!(ty("Makefile").as_deref(), Some("text/x-makefile"));
        assert_eq!(ty("x.C").as_deref(), Some("text/x-c++src"));
        assert_eq!(ty("x.c").as_deref(), Some("text/x-csrc"));
        assert_eq!(
            ty("setup.EXE").as_deref(),
            Some("application/x-ms-dos-executable")
        );
        assert_eq!(ty("README.md").as_deref(), Some("text/markdown"));
        assert_eq!(ty("README").as_deref(), Some("text/x-readme"));
        assert_eq!(ty("thing.xyzq"), None);
    }

    #[test]
    fn types_have_parents_and_aliases() {
        let db = db();
        assert_eq!(
            db.with_parents("text/x-rust"),
            ["text/x-rust", "text/plain"]
        );
        assert_eq!(
            db.with_parents("text/x-markdown"),
            ["text/markdown", "text/plain"]
        );
        assert_eq!(db.with_parents("text/x-log"), ["text/x-log", "text/plain"]);
        assert_eq!(
            db.with_parents("application/x-compressed-tar"),
            ["application/x-compressed-tar", "application/gzip"]
        );
        assert_eq!(db.with_parents("image/png"), ["image/png"]);
    }

    #[test]
    fn noglobs_drops_a_less_important_dirs_globs() {
        let mut db = MimeDb::default();
        let skip: HashSet<String> = db
            .add_globs(
                "50:text/x-mine:*.mine\n0:text/plain:__NOGLOBS__\n",
                &HashSet::new(),
            )
            .into_iter()
            .collect();
        db.add_globs("50:text/plain:*.txt\n50:text/x-mine:*.mn\n", &skip);
        assert_eq!(db.type_by_name("a.txt"), None);
        assert_eq!(db.type_by_name("a.mn").as_deref(), Some("text/x-mine"));
    }

    #[test]
    fn glob_patterns_match_whole_names() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(!glob_match("*.rs", "main.rs.bak"));
        assert!(glob_match("README*", "README"));
        assert!(glob_match("?.c", "a.c"));
        assert!(!glob_match("?.c", "ab.c"));
        assert!(glob_match("*.[ch]", "x.h"));
        assert!(!glob_match("*.[!ch]", "x.h"));
        assert!(glob_match("[a-c]*", "beta"));
        assert!(glob_match("*a*b*", "xaybz b"));
        assert!(glob_match("a[", "a["));
    }

    #[test]
    fn text_is_told_from_binary() {
        assert!(looks_like_text(b"#!/bin/sh\necho hi\n"));
        assert!(looks_like_text("caf\u{e9}".as_bytes()));
        assert!(looks_like_text(&"caf\u{e9}".as_bytes()[..4]));
        assert!(looks_like_text(b""));
        assert!(!looks_like_text(b"\x7fELF\x02\x01\x01\0\0"));
        assert!(!looks_like_text(b"\xff\xfe\xfd"));
    }

    const HICOLOR: &str = "\
[Icon Theme]
Name=Hicolor
Directories=16x16/apps,32x32/apps,48x48/apps,256x256/apps,scalable/apps,symbolic/apps
ScaledDirectories=16x16@2/apps

[16x16/apps]
Size=16
Context=Applications
Type=Threshold

[16x16@2/apps]
Size=16
Scale=2
Type=Threshold

[32x32/apps]
Size=32
Type=Fixed

[48x48/apps]
Size=48
Type=Threshold

[256x256/apps]
Size=256
MinSize=56
MaxSize=512
Type=Scalable

[scalable/apps]
MinSize=1
Size=128
MaxSize=256
Context=Applications
Type=Scalable

[symbolic/apps]
Size=16
MinSize=8
MaxSize=512
Type=Scalable
";

    #[test]
    fn icon_themes_list_their_folders() {
        let theme = IconTheme::parse(&format!("{HICOLOR}\n[broken]\nType=Fixed\n"));
        assert_eq!(theme.dirs.len(), 7);
        assert!(theme.inherits.is_empty());
        let dir = |path: &str| theme.dirs.iter().find(|d| d.path == path).unwrap();
        assert!(dir("16x16/apps").matches(16, 1));
        assert!(dir("16x16/apps").matches(18, 1));
        assert!(!dir("16x16/apps").matches(16, 2));
        assert!(dir("16x16@2/apps").matches(16, 2));
        assert!(dir("32x32/apps").matches(32, 1));
        assert!(!dir("32x32/apps").matches(31, 1));
        assert!(dir("scalable/apps").matches(16, 1));
        assert_eq!(dir("48x48/apps").distance(16, 1), 30);
        assert_eq!(dir("256x256/apps").distance(32, 1), 24);
        let papirus = IconTheme::parse("[Icon Theme]\nInherits=breeze, hicolor\nDirectories=\n");
        assert_eq!(papirus.inherits, ["breeze", "hicolor"]);
    }

    #[test]
    fn theme_settings_name_the_theme_in_use() {
        assert_eq!(
            gtk_icon_theme(
                "[Settings]\ngtk-theme-name=Adwaita\ngtk-icon-theme-name=Papirus-Dark\n"
            )
            .as_deref(),
            Some("Papirus-Dark")
        );
        assert_eq!(gtk_icon_theme("[Settings]\n"), None);
        assert_eq!(
            kde_icon_theme("[General]\nColorScheme=BreezeDark\n\n[Icons]\nTheme=breeze-dark\n")
                .as_deref(),
            Some("breeze-dark")
        );
        assert_eq!(
            setting_output("'Yaru-blue'\n").as_deref(),
            Some("Yaru-blue")
        );
        assert_eq!(
            setting_output("elementary\n").as_deref(),
            Some("elementary")
        );
        assert_eq!(setting_output("''\n"), None);
    }

    // ------------------------------------------------- a desktop in a temp dir

    struct Tree {
        root: PathBuf,
    }

    impl Tree {
        fn new(name: &str) -> Tree {
            let root = std::env::temp_dir()
                .join(format!("gitbello xdg öpen {name} {}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Tree { root }
        }

        fn write(&self, path: &str, text: &str) -> PathBuf {
            let file = self.root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, text).unwrap();
            file
        }

        /// An app at `rel` below `dir/applications`, named after its id
        /// (`kde/kate.desktop` is `kde-kate`), with an icon of that name.
        fn app(&self, dir: &str, rel: &str, extra: &str) -> PathBuf {
            let name = rel.trim_end_matches(".desktop").replace('/', "-");
            self.write(
                &format!("{dir}/applications/{rel}"),
                &format!(
                    "[Desktop Entry]\nType=Application\nName={name}\nExec={name} %F\nIcon={name}\n{extra}"
                ),
            )
        }

        fn xdg(&self) -> Xdg {
            Xdg {
                config_home: Some(self.root.join("home/.config")),
                config_dirs: vec![self.root.join("etc/xdg")],
                data_home: Some(self.root.join("home/.local/share")),
                data_dirs: vec![
                    self.root.join("usr/local/share"),
                    self.root.join("usr/share"),
                ],
                home: Some(self.root.join("home")),
                desktops: vec!["ubuntu".into(), "gnome".into()],
                locale: Locale::parse("it_IT.UTF-8"),
                icon_theme: Some("Yaru".into()),
                exec_path: vec![self.root.join("usr/bin")],
            }
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// A desktop as Ubuntu lays it out: the system's apps with a cache, a
    /// user app without one, the user's and the desktop's lists, the Yaru
    /// theme over hicolor.
    fn desktop(name: &str) -> Tree {
        let tree = Tree::new(name);
        tree.write("usr/share/mime/globs2", GLOBS2);
        tree.write(
            "usr/share/mime/subclasses",
            "text/x-rust text/plain\ntext/markdown text/plain\n",
        );
        tree.write("usr/share/mime/aliases", "text/x-markdown text/markdown\n");
        let sys = "usr/share";
        tree.app(
            sys,
            "gedit.desktop",
            "Name[it]=Editor di testo\nMimeType=text/plain;\n",
        );
        tree.app(
            sys,
            "org.gnome.TextEditor.desktop",
            "MimeType=text/plain;\n",
        );
        tree.app(sys, "vim.desktop", "Terminal=true\nMimeType=text/plain;\n");
        tree.app(sys, "hidden.desktop", "Hidden=true\nMimeType=text/plain;\n");
        tree.app(sys, "gone.desktop", "TryExec=gone\nMimeType=text/plain;\n");
        tree.app(
            sys,
            "present.desktop",
            "TryExec=present\nMimeType=text/x-rust;\n",
        );
        tree.write("usr/bin/present", "");
        tree.app(
            sys,
            "kde/kate.desktop",
            "MimeType=text/plain;text/x-rust;\n",
        );
        tree.app(sys, "org.gnome.Loupe.desktop", "MimeType=image/png;\n");
        tree.app(sys, "gimp.desktop", "MimeType=image/png;\n");
        tree.write(
            "usr/share/applications/mimeinfo.cache",
            "[MIME Cache]\ntext/plain=gedit.desktop;org.gnome.TextEditor.desktop;vim.desktop;hidden.desktop;gone.desktop;kde-kate.desktop;\ntext/x-rust=present.desktop;kde-kate.desktop;\nimage/png=org.gnome.Loupe.desktop;gimp.desktop;\n",
        );
        tree.write(
            "usr/share/applications/gnome-mimeapps.list",
            "[Default Applications]\ntext/plain=org.gnome.TextEditor.desktop;\nimage/png=org.gnome.Loupe.desktop;\n",
        );
        // The user's own app, no cache in its folder.
        tree.app(
            "home/.local/share",
            "code.desktop",
            "MimeType=text/plain;text/x-rust;\n",
        );
        tree.write(
            "home/.config/mimeapps.list",
            "[Added Associations]\ntext/markdown=code.desktop;\n\n[Removed Associations]\ntext/plain=kde-kate.desktop;\n",
        );
        // Icons: gedit in Yaru as PNGs, code only as SVG in hicolor.
        tree.write("usr/share/icons/Yaru/index.theme", "[Icon Theme]\nInherits=Humanity,hicolor\nDirectories=16x16/apps,32x32/apps\n[16x16/apps]\nSize=16\nType=Fixed\n[32x32/apps]\nSize=32\nType=Fixed\n");
        tree.write("usr/share/icons/Yaru/16x16/apps/gedit.png", "gedit 16");
        tree.write("usr/share/icons/Yaru/32x32/apps/gedit.png", "gedit 32");
        tree.write("usr/share/icons/hicolor/index.theme", HICOLOR);
        tree.write("usr/share/icons/hicolor/scalable/apps/code.svg", "<svg/>");
        tree.write(
            "usr/share/icons/hicolor/48x48/apps/org.gnome.TextEditor.png",
            "te 48",
        );
        tree.write("usr/share/pixmaps/kde-kate.png", "kate");
        tree
    }

    fn names(apps: &Apps) -> (Option<String>, Vec<String>) {
        (
            apps.default.as_ref().map(|a| a.name.clone()),
            apps.others.iter().map(|a| a.name.clone()).collect(),
        )
    }

    #[test]
    fn a_text_file_lists_the_desktops_apps() {
        let tree = desktop("a_text_file_lists_the_de");
        let xdg = tree.xdg();
        let apps = apps_for(&xdg, Path::new("/nowhere/notes.txt"), None);
        // The GNOME list's default; then the user's app and the cache's
        // claims; Vim (terminal), the hidden app, the missing TryExec and
        // Kate (removed by the user) are left out.
        assert_eq!(
            names(&apps),
            (
                Some("org.gnome.TextEditor".into()),
                vec!["code".into(), "Editor di testo".into()]
            )
        );
        let default = apps.default.unwrap();
        assert!(default.id.ends_with("org.gnome.TextEditor.desktop"));
        assert!(Path::new(&default.id).is_file());
    }

    #[test]
    fn a_subtype_lists_its_own_apps_then_its_parents() {
        let tree = desktop("a_subtype_lists_its_own_");
        let xdg = tree.xdg();
        // text/x-rust has no default: its first claimant is (the user's
        // app), before text/plain's default; Kate claims text/x-rust, so
        // the user removing it from text/plain doesn't hide it here.
        let apps = apps_for(&xdg, Path::new("main.rs"), None);
        assert_eq!(
            names(&apps),
            (
                Some("code".into()),
                vec![
                    "present".into(),
                    "kde-kate".into(),
                    "Editor di testo".into(),
                    "org.gnome.TextEditor".into()
                ]
            )
        );
        // text/markdown: the user's Added Associations, then text/plain's.
        let apps = apps_for(&xdg, Path::new("README.markdown.md"), None);
        assert_eq!(apps.default.unwrap().name, "code");
        assert_eq!(
            apps.others
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["Editor di testo", "org.gnome.TextEditor"]
        );
    }

    #[test]
    fn the_users_default_wins_and_unknown_types_list_nothing() {
        let tree = desktop("the_users_default_wins_a");
        tree.write(
            "home/.config/ubuntu-mimeapps.list",
            "[Default Applications]\nimage/png=gimp.desktop;\n",
        );
        let xdg = tree.xdg();
        let apps = apps_for(&xdg, Path::new("a.png"), None);
        assert_eq!(
            names(&apps),
            (Some("gimp".into()), vec!["org.gnome.Loupe".into()])
        );
        assert_eq!(
            apps_for(&xdg, Path::new("thing.xyzq"), None),
            Apps::default()
        );
        // An unknown name that exists and reads as text is plain text.
        let file = tree.write("work/LICENSE-x", "MIT License\n");
        assert!(apps_for(&xdg, &file, None).default.is_some());
        let binary = tree.write("work/blob", "\0\x01\x02");
        assert_eq!(apps_for(&xdg, &binary, None), Apps::default());
    }

    #[test]
    fn icons_come_from_the_theme_then_hicolor_then_pixmaps() {
        let tree = desktop("icons_come_from_the_them");
        let xdg = tree.xdg();
        let cache = tree.root.join("cache");
        let apps = apps_for(&xdg, Path::new("a.rs"), Some(&cache));
        let icon = |name: &str| {
            apps.default
                .iter()
                .chain(&apps.others)
                .find(|a| a.name == name)
                .and_then(|a| a.icon.clone())
        };
        let gedit = icon("Editor di testo").unwrap();
        assert_eq!(fs::read_to_string(&gedit.px16).unwrap(), "gedit 16");
        assert_eq!(fs::read_to_string(&gedit.px32).unwrap(), "gedit 32");
        assert!(gedit.px16.starts_with(&cache));
        let code = icon("code").unwrap();
        assert!(code.px16.extension().is_some_and(|e| e == "svg"));
        assert_eq!(fs::read_to_string(&code.px32).unwrap(), "<svg/>");
        assert_eq!(
            fs::read_to_string(icon("kde-kate").unwrap().px16).unwrap(),
            "kate"
        );
        // `present` has no icon file anywhere.
        assert_eq!(icon("present"), None);
        // Reused on a second lookup: same files.
        let again = apps_for(&xdg, Path::new("a.rs"), Some(&cache));
        let code_again = again.default.unwrap();
        assert_eq!(code_again.name, "code");
        assert_eq!(code_again.icon, Some(code));

        let mut lookup = IconLookup::new(&xdg);
        // Closest size: TextEditor has only a 48 px PNG in hicolor.
        let te = lookup.find("org.gnome.TextEditor", 16).unwrap();
        assert!(te.ends_with(Path::new("48x48/apps/org.gnome.TextEditor.png")));
        assert_eq!(lookup.find("gedit.png", 32), lookup.find("gedit", 32));
        let absolute = tree.write("opt/app/icon.svg", "<svg/>");
        assert_eq!(lookup.find(&absolute.to_string_lossy(), 16), Some(absolute));
        assert_eq!(lookup.find("nothing", 16), None);
    }

    #[test]
    fn launching_reads_the_desktop_file() {
        let tree = desktop("launching_reads_the_desk");
        let file = tree.root.join("usr/share/applications/gedit.desktop");
        let entry = DesktopEntry::read(&file).unwrap();
        let args = command_for(&entry, &file, Path::new("/w/a b.txt"), None).unwrap();
        assert_eq!(args, ["gedit", "/w/a b.txt"]);
    }

    #[test]
    fn picked_apps_are_known_by_their_desktop_id() {
        let tree = desktop("picked_apps_are_known_by");
        let xdg = tree.xdg();
        let kate = tree.root.join("usr/share/applications/kde/kate.desktop");
        assert!(kate.is_file());
        assert_eq!(desktop_id(&xdg, &kate).as_deref(), Some("kde-kate.desktop"));
        let code = tree
            .root
            .join("home/.local/share/applications/code.desktop");
        assert_eq!(desktop_id(&xdg, &code).as_deref(), Some("code.desktop"));
        // Shadowed by the user's copy: not the file the id names.
        let shadowed = tree.app("usr/share", "code.desktop", "");
        assert_eq!(desktop_id(&xdg, &shadowed), None);
        let elsewhere = tree.write("downloads/app.desktop", "[Desktop Entry]\n");
        assert_eq!(desktop_id(&xdg, &elsewhere), None);
    }
}
