//! Folded files (docs/FOLDED_FILES.md): named groups of `.gitignore`-style
//! patterns whose files a file list (Changes, a commit's files, Compare)
//! moves into a collapsed group after the other files. Folding only changes
//! what a list shows: a folded file is committed, staged and compared as
//! before. Groups are the user's: global ones in the config, a repository's
//! own in the library; nothing is written into the repository.

mod attributes;

pub use attributes::{Generated, GeneratedSource, GENERATED_GROUP};

use std::collections::HashSet;
use std::path::Path;

/// One named group of patterns, as saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldGroup {
    pub name: String,
    /// `.gitignore` lines: blank lines and `#` comments are skipped, `!`
    /// brings a file back.
    pub patterns: Vec<String>,
    /// Off: kept but folds nothing (a global group switched off everywhere,
    /// or a repository's own group switched off).
    pub on: bool,
}

impl FoldGroup {
    pub fn new(name: &str, patterns: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            patterns: patterns.iter().map(|p| (*p).to_owned()).collect(),
            on: true,
        }
    }

    /// Whether this group folds `path` (repository-relative, `/` or the
    /// platform's separators): the last pattern matching it decides, as in
    /// `.gitignore`.
    pub fn matches(&self, path: &Path) -> bool {
        Compiled::new(self).matches(&slash_path(path))
    }
}

/// The templates Folded files offers (opt-in: none is on until added).
pub fn templates() -> Vec<FoldGroup> {
    vec![
        FoldGroup::new(
            "Lockfiles",
            &[
                "Cargo.lock",
                "package-lock.json",
                "yarn.lock",
                "pnpm-lock.yaml",
                "poetry.lock",
                "go.sum",
                "composer.lock",
                "Gemfile.lock",
                "packages.lock.json",
            ],
        ),
        FoldGroup::new("Godot metadata", &["*.import", "*.uid", ".godot/"]),
        FoldGroup::new(
            "Generated and minified",
            &[
                "*.min.js",
                "*.min.css",
                "*.map",
                "*.g.cs",
                "*.designer.cs",
                "*.pb.go",
                "*_pb2.py",
            ],
        ),
        FoldGroup::new("Unity meta files", &["*.meta"]),
    ]
}

/// The groups that fold files in one repository, in the order they are
/// tried: the repository's own, then the global ones, each in their saved
/// order; groups that are off (or off in this repository) are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldRules {
    groups: Vec<Compiled>,
}

impl FoldRules {
    pub fn new(repo: &[FoldGroup], global: &[FoldGroup], global_off_here: &[String]) -> Self {
        Self::with_generated(repo, None, global, global_off_here)
    }

    /// [`Self::new`] with the Generated group (`None` when it is off here)
    /// tried after the repository's own groups and before the global ones.
    pub fn with_generated(
        repo: &[FoldGroup],
        generated: Option<&Generated>,
        global: &[FoldGroup],
        global_off_here: &[String],
    ) -> Self {
        let generated = generated.filter(|g| !g.is_empty()).map(Compiled::generated);
        let mut names: HashSet<String> = HashSet::new();
        let groups = repo
            .iter()
            .filter(|g| g.on)
            .map(Compiled::new)
            .chain(generated)
            .chain(
                global
                    .iter()
                    .filter(|g| g.on && !global_off_here.contains(&g.name))
                    .map(Compiled::new),
            )
            // A name shared by a repository group and a global one stays one
            // group in the lists: the first (the repository's) wins.
            .filter(|g| names.insert(g.name.clone()))
            .filter(|g| !g.list.is_empty())
            .collect();
        Self { groups }
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The group (an index into [`Self::names`]) that folds `path`, if any.
    pub fn group_of(&self, path: &Path) -> Option<usize> {
        if self.groups.is_empty() {
            return None;
        }
        let path = slash_path(path);
        self.groups.iter().position(|g| g.matches(&path))
    }

    /// The groups' names, in the order they are tried.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.groups.iter().map(|g| g.name.as_str())
    }

    pub fn name(&self, group: usize) -> Option<&str> {
        self.groups.get(group).map(|g| g.name.as_str())
    }
}

/// How many of `paths` `group` folds (the window's counts and Fold file…'s
/// preview: the group on its own, whatever the other groups take).
pub fn count_matches<'a>(group: &FoldGroup, paths: impl IntoIterator<Item = &'a Path>) -> usize {
    let compiled = Compiled::new(group);
    if compiled.list.is_empty() {
        return 0;
    }
    paths
        .into_iter()
        .filter(|p| compiled.matches(&slash_path(p)))
        .count()
}

/// How many of `paths` the Generated group folds on its own.
pub fn count_generated<'a>(
    generated: &Generated,
    paths: impl IntoIterator<Item = &'a Path>,
) -> usize {
    let compiled = Compiled::generated(generated);
    if compiled.list.is_empty() {
        return 0;
    }
    paths
        .into_iter()
        .filter(|p| compiled.matches(&slash_path(p)))
        .count()
}

/// A row of a file list with folded groups: an item (an index into the
/// list's own files) or a group's header (an index into
/// [`FoldedRows::groups`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRow {
    Item(usize),
    Group(usize),
}

/// A folded group in one list: the items it holds (in list order) and
/// whether its files are listed under its header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedGroup {
    pub name: String,
    pub items: Vec<usize>,
    pub open: bool,
}

/// The rows a list shows: the items no group folds, then each group with
/// items (its header, then its items when open), then the tail (items that
/// never fold, such as ignored files).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldedRows {
    rows: Vec<ListRow>,
    groups: Vec<FoldedGroup>,
    /// How many of the first rows are the head's items (they never fold).
    head: usize,
    /// How many of the last rows are the tail's items (they never fold).
    tail: usize,
}

impl FoldedRows {
    /// Every item as its own row, in order (no groups).
    pub fn plain(items: impl IntoIterator<Item = usize>) -> Self {
        Self {
            rows: items.into_iter().map(ListRow::Item).collect(),
            groups: Vec::new(),
            head: 0,
            tail: 0,
        }
    }

    /// `head` and `tail` never fold; each of `body` goes to the first group
    /// of `rules` that matches its path, or stays among the unfolded items.
    /// A group is open when `open` holds its name, or with `all_open` (a
    /// filter is narrowing the list: every group left holds matches).
    pub fn build<'a>(
        head: &[usize],
        body: impl IntoIterator<Item = (usize, &'a Path)>,
        tail: &[usize],
        rules: &FoldRules,
        open: &HashSet<String>,
        all_open: bool,
    ) -> Self {
        let mut rows: Vec<ListRow> = head.iter().copied().map(ListRow::Item).collect();
        let mut folded: Vec<Vec<usize>> = vec![Vec::new(); rules.groups.len()];
        for (item, path) in body {
            match rules.group_of(path) {
                Some(group) => folded[group].push(item),
                None => rows.push(ListRow::Item(item)),
            }
        }
        let mut groups = Vec::new();
        for (index, items) in folded.into_iter().enumerate() {
            if items.is_empty() {
                continue;
            }
            let name = rules.groups[index].name.clone();
            let is_open = all_open || open.contains(&name);
            rows.push(ListRow::Group(groups.len()));
            if is_open {
                rows.extend(items.iter().copied().map(ListRow::Item));
            }
            groups.push(FoldedGroup {
                name,
                items,
                open: is_open,
            });
        }
        rows.extend(tail.iter().copied().map(ListRow::Item));
        Self {
            rows,
            groups,
            head: head.len(),
            tail: tail.len(),
        }
    }

    /// How many of the first rows are the head's items (conflicts in
    /// Changes), and how many of the last the tail's (ignored files).
    pub fn bounds(&self) -> (usize, usize) {
        (self.head, self.tail)
    }

    pub fn rows(&self) -> &[ListRow] {
        &self.rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, index: usize) -> Option<ListRow> {
        self.rows.get(index).copied()
    }

    pub fn groups(&self) -> &[FoldedGroup] {
        &self.groups
    }

    pub fn group(&self, index: usize) -> Option<&FoldedGroup> {
        self.groups.get(index)
    }

    /// The group folding `item`, if any.
    pub fn group_of_item(&self, item: usize) -> Option<&FoldedGroup> {
        self.groups.iter().find(|g| g.items.contains(&item))
    }

    /// The row showing `item` (none while its group is closed).
    pub fn row_of_item(&self, item: usize) -> Option<usize> {
        self.rows.iter().position(|r| *r == ListRow::Item(item))
    }

    /// The row of the header of the group named `name`.
    pub fn row_of_group(&self, name: &str) -> Option<usize> {
        let group = self.groups.iter().position(|g| g.name == name)?;
        self.rows.iter().position(|r| *r == ListRow::Group(group))
    }
}

/// The groups opened in each list of a repository, for this session.
#[derive(Debug, Clone, Default)]
pub struct OpenGroups {
    pub changes: HashSet<String>,
    pub commit: HashSet<String>,
    pub compare: HashSet<String>,
}

/// Which list [`OpenGroups`] means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldList {
    Changes,
    Commit,
    Compare,
}

impl FoldList {
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "changes" => Some(Self::Changes),
            "commit" => Some(Self::Commit),
            "compare" => Some(Self::Compare),
            _ => None,
        }
    }
}

impl OpenGroups {
    pub fn of(&self, list: FoldList) -> &HashSet<String> {
        match list {
            FoldList::Changes => &self.changes,
            FoldList::Commit => &self.commit,
            FoldList::Compare => &self.compare,
        }
    }

    /// Opens or closes `name` in `list`; whether that changed anything.
    pub fn set(&mut self, list: FoldList, name: &str, open: bool) -> bool {
        let set = match list {
            FoldList::Changes => &mut self.changes,
            FoldList::Commit => &mut self.commit,
            FoldList::Compare => &mut self.compare,
        };
        if open {
            set.insert(name.to_owned())
        } else {
            set.remove(name)
        }
    }
}

/// Groups as saved in the config and the library: an array of tables
/// `{name, patterns, off}` (`off` only when switched off).
pub fn groups_value(groups: &[FoldGroup]) -> toml::Value {
    toml::Value::Array(
        groups
            .iter()
            .map(|group| {
                let mut table = toml::Table::new();
                table.insert("name".into(), toml::Value::String(group.name.clone()));
                table.insert(
                    "patterns".into(),
                    toml::Value::Array(
                        group
                            .patterns
                            .iter()
                            .cloned()
                            .map(toml::Value::String)
                            .collect(),
                    ),
                );
                if !group.on {
                    table.insert("off".into(), toml::Value::Boolean(true));
                }
                toml::Value::Table(table)
            })
            .collect(),
    )
}

/// Reads [`groups_value`]'s form; entries without a name are skipped, and
/// a name seen before too (names identify groups).
pub fn parse_groups(value: Option<toml::Value>) -> Vec<FoldGroup> {
    let Some(toml::Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut names: HashSet<String> = HashSet::new();
    items
        .into_iter()
        .filter_map(|item| {
            let toml::Value::Table(mut table) = item else {
                return None;
            };
            let name = match table.remove("name") {
                Some(toml::Value::String(name)) if !name.trim().is_empty() => {
                    name.trim().to_owned()
                }
                _ => return None,
            };
            if !names.insert(name.clone()) {
                return None;
            }
            let patterns = match table.remove("patterns") {
                Some(toml::Value::Array(items)) => items
                    .into_iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
                _ => Vec::new(),
            };
            let on = !matches!(table.remove("off"), Some(toml::Value::Boolean(true)));
            Some(FoldGroup { name, patterns, on })
        })
        .collect()
}

fn slash_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if std::path::MAIN_SEPARATOR == '/' {
        text.into_owned()
    } else {
        text.replace(std::path::MAIN_SEPARATOR, "/")
    }
}

/// A list of `.gitignore` lines matched as Folded files matches a group's
/// (§4 of docs/FOLDED_FILES.md): the last pattern matching a path decides.
/// Other features that pick files by pattern (the diff's change counts)
/// share it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PatternList {
    patterns: Vec<Pattern>,
    /// Matched as `.gitattributes` patterns: the file itself, never
    /// through a folder it is in (the Generated group).
    files_only: bool,
}

impl PatternList {
    /// The list of `lines`; blank lines and `#` comments are skipped.
    pub fn new<S: AsRef<str>>(lines: &[S]) -> Self {
        Self {
            patterns: lines
                .iter()
                .filter_map(|line| Pattern::parse(line.as_ref()))
                .collect(),
            files_only: false,
        }
    }

    /// Whether `path` (repository-relative, `/` or the platform's
    /// separators) matches.
    pub fn matches(&self, path: &Path) -> bool {
        self.matches_slashed(&slash_path(path))
    }

    /// No pattern: matches nothing.
    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// The last pattern matching `path` (with `/` separators) decides; none
    /// matching: no match.
    fn matches_slashed(&self, path: &str) -> bool {
        let mut matched = false;
        for pattern in &self.patterns {
            if pattern.negated == matched && pattern.matches(path, self.files_only) {
                matched = !pattern.negated;
            }
        }
        matched
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Compiled {
    name: String,
    list: PatternList,
}

impl Compiled {
    fn new(group: &FoldGroup) -> Self {
        Self {
            name: group.name.clone(),
            list: PatternList::new(&group.patterns),
        }
    }

    fn generated(generated: &Generated) -> Self {
        Self {
            name: GENERATED_GROUP.to_owned(),
            list: PatternList {
                files_only: true,
                ..PatternList::new(&generated.patterns)
            },
        }
    }

    /// Whether the group folds `path` (with `/` separators).
    fn matches(&self, path: &str) -> bool {
        self.list.matches_slashed(path)
    }
}

/// One `.gitignore` line: `!` negates, a trailing `/` matches folders only
/// (the files under them), a `/` before the end anchors it at the root, and
/// without one it matches a name at any depth.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pattern {
    tokens: Vec<Token>,
    negated: bool,
    dir_only: bool,
    anchored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Char(char),
    /// `?`: one character but `/`.
    One,
    /// `*`: any characters but `/`.
    Star,
    /// `**/` (at the start or after a `/`): nothing, or folders and a `/`.
    Dirs,
    /// `/**` at the end: everything under the folder.
    Rest,
    /// `[...]`: one character in (or, negated, not in) the ranges.
    Class(Vec<(char, char)>, bool),
}

impl Pattern {
    fn parse(line: &str) -> Option<Self> {
        let mut text = line.trim_end_matches(['\r', '\n']);
        // Trailing spaces are dropped unless escaped.
        while text.ends_with(' ') && !text.ends_with("\\ ") {
            text = &text[..text.len() - 1];
        }
        if text.is_empty() || text.starts_with('#') {
            return None;
        }
        let negated = text.starts_with('!');
        if negated {
            text = &text[1..];
        }
        let dir_only = text.ends_with('/');
        let text = text.trim_end_matches('/');
        if text.is_empty() {
            return None;
        }
        let anchored = text.contains('/');
        let text = text.strip_prefix('/').unwrap_or(text);
        Some(Self {
            tokens: tokenize(text),
            negated,
            dir_only,
            anchored,
        })
    }

    /// Whether it matches the file `path`, or one of the folders it is in
    /// (a folder rule folds everything under it) unless `files_only`.
    fn matches(&self, path: &str, files_only: bool) -> bool {
        let mut start = 0;
        for (end, _) in path.match_indices('/') {
            if !files_only && self.matches_entry(path, start, end) {
                return true;
            }
            start = end + 1;
        }
        !self.dir_only && self.matches_entry(path, start, path.len())
    }

    /// Whether it matches the entry `path[..end]` whose name starts at
    /// `name_start`.
    fn matches_entry(&self, path: &str, name_start: usize, end: usize) -> bool {
        let subject: Vec<char> = if self.anchored {
            path[..end].chars().collect()
        } else {
            path[name_start..end].chars().collect()
        };
        wildmatch(&self.tokens, &subject)
    }
}

fn tokenize(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' if i + 1 < chars.len() => {
                tokens.push(Token::Char(chars[i + 1]));
                i += 2;
            }
            '?' => {
                tokens.push(Token::One);
                i += 1;
            }
            '*' if chars.get(i + 1) == Some(&'*') => {
                let at_start = i == 0 || chars[i - 1] == '/';
                let next = chars.get(i + 2);
                if at_start && next == Some(&'/') {
                    tokens.push(Token::Dirs);
                    i += 3;
                } else if at_start && next.is_none() && i > 0 {
                    // `folder/**`: drop the `/` before it.
                    tokens.pop();
                    tokens.push(Token::Rest);
                    i += 2;
                } else if at_start && next.is_none() {
                    // A pattern of only `**` matches everything.
                    tokens.push(Token::Dirs);
                    tokens.push(Token::Star);
                    i += 2;
                } else {
                    // Elsewhere `**` is an ordinary `*`.
                    tokens.push(Token::Star);
                    i += 2;
                }
            }
            '*' => {
                tokens.push(Token::Star);
                i += 1;
            }
            '[' => match class(&chars[i + 1..]) {
                Some((token, used)) => {
                    tokens.push(token);
                    i += 1 + used;
                }
                None => {
                    tokens.push(Token::Char('['));
                    i += 1;
                }
            },
            _ => {
                tokens.push(Token::Char(c));
                i += 1;
            }
        }
    }
    tokens
}

/// A `[...]` class after its `[`: the token and how many characters it
/// used, `]` included; `None` when it is not closed.
fn class(chars: &[char]) -> Option<(Token, usize)> {
    let mut i = 0;
    let negated = matches!(chars.first(), Some('!' | '^'));
    if negated {
        i += 1;
    }
    let mut ranges = Vec::new();
    let mut first = true;
    while i < chars.len() {
        let c = chars[i];
        if c == ']' && !first {
            return Some((Token::Class(ranges, negated), i + 1));
        }
        first = false;
        let low = if c == '\\' && i + 1 < chars.len() {
            i += 1;
            chars[i]
        } else {
            c
        };
        if chars.get(i + 1) == Some(&'-') && chars.get(i + 2).is_some_and(|&h| h != ']') {
            ranges.push((low, chars[i + 2]));
            i += 3;
        } else {
            ranges.push((low, low));
            i += 1;
        }
    }
    None
}

fn wildmatch(tokens: &[Token], text: &[char]) -> bool {
    let Some((token, rest)) = tokens.split_first() else {
        return text.is_empty();
    };
    match token {
        Token::Char(c) => text.first() == Some(c) && wildmatch(rest, &text[1..]),
        Token::One => text.first().is_some_and(|&c| c != '/') && wildmatch(rest, &text[1..]),
        Token::Class(ranges, negated) => {
            text.first().is_some_and(|&c| {
                c != '/' && ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi) != *negated
            }) && wildmatch(rest, &text[1..])
        }
        Token::Star => {
            let mut i = 0;
            loop {
                if wildmatch(rest, &text[i..]) {
                    return true;
                }
                if i >= text.len() || text[i] == '/' {
                    return false;
                }
                i += 1;
            }
        }
        Token::Dirs => {
            if wildmatch(rest, text) {
                return true;
            }
            text.iter()
                .enumerate()
                .filter(|(_, &c)| c == '/')
                .any(|(i, _)| wildmatch(rest, &text[i + 1..]))
        }
        Token::Rest => text.first() == Some(&'/') && text.len() > 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn folds(patterns: &[&str], path: &str) -> bool {
        FoldGroup::new("g", patterns).matches(Path::new(path))
    }

    #[test]
    fn a_name_matches_at_any_depth() {
        assert!(folds(&["Cargo.lock"], "Cargo.lock"));
        assert!(folds(&["Cargo.lock"], "rust/Cargo.lock"));
        assert!(!folds(&["Cargo.lock"], "rust/Cargo.lock.bak"));
        assert!(folds(&["*.import"], "godot/icons/a.svg.import"));
        assert!(!folds(&["*.import"], "godot/import/readme.md"));
    }

    #[test]
    fn a_slash_anchors_at_the_root() {
        assert!(folds(&["/Cargo.lock"], "Cargo.lock"));
        assert!(!folds(&["/Cargo.lock"], "rust/Cargo.lock"));
        assert!(folds(&["docs/*.md"], "docs/a.md"));
        assert!(!folds(&["docs/*.md"], "docs/x/a.md"));
        assert!(!folds(&["docs/*.md"], "x/docs/a.md"));
    }

    #[test]
    fn folders_fold_what_they_hold() {
        assert!(folds(&[".godot/"], ".godot/editor/cache.cfg"));
        assert!(folds(&[".godot/"], "game/.godot/x"));
        assert!(
            !folds(&[".godot/"], ".godot"),
            "a file named like the folder"
        );
        assert!(
            folds(&["build"], "build/out.o"),
            "a name rule folds its folder too"
        );
        assert!(folds(&["vendor/**"], "vendor/a/b.go"));
        assert!(!folds(&["vendor/**"], "vendor"));
    }

    #[test]
    fn double_stars_cross_folders() {
        assert!(folds(&["**/snapshots/*.snap"], "snapshots/a.snap"));
        assert!(folds(&["**/snapshots/*.snap"], "src/x/snapshots/a.snap"));
        assert!(folds(&["src/**/gen.rs"], "src/gen.rs"));
        assert!(folds(&["src/**/gen.rs"], "src/a/b/gen.rs"));
        assert!(!folds(&["src/**/gen.rs"], "lib/src/gen.rs"));
        assert!(folds(&["**"], "anything/at/all.txt"));
    }

    #[test]
    fn question_marks_classes_and_escapes() {
        assert!(folds(&["a?.txt"], "ab.txt"));
        assert!(!folds(&["a?.txt"], "a/.txt"));
        assert!(folds(&["*.[ch]"], "src/x.c"));
        assert!(!folds(&["*.[ch]"], "src/x.o"));
        assert!(folds(&["*.[!o]"], "src/x.c"));
        assert!(folds(&["file[0-9].txt"], "file7.txt"));
        assert!(folds(&["\\#notes"], "#notes"));
        assert!(folds(&["[unclosed"], "[unclosed"));
    }

    #[test]
    fn negations_bring_files_back_and_comments_are_skipped() {
        let patterns = ["# lockfiles", "", "*.lock", "!keep.lock"];
        assert!(folds(&patterns, "a/Cargo.lock"));
        assert!(!folds(&patterns, "a/keep.lock"));
        assert!(!folds(&["!*.lock"], "a.lock"));
        assert!(folds(&["trailing.txt   "], "trailing.txt"));
    }

    #[test]
    fn backslash_paths_match_on_windows() {
        let path = PathBuf::from("godot").join("icon.svg.import");
        assert!(FoldGroup::new("g", &["godot/*.import"]).matches(&path));
    }

    fn rules() -> FoldRules {
        let mut off = FoldGroup::new("Off", &["*.txt"]);
        off.on = false;
        FoldRules::new(
            &[FoldGroup::new("Snapshots", &["*.snap"]), off],
            &[
                FoldGroup::new("Lockfiles", &["*.lock"]),
                FoldGroup::new("Everything", &["*"]),
                FoldGroup::new("Snapshots", &["*.never"]),
                FoldGroup::new("Empty", &["# nothing"]),
            ],
            &["Everything".to_owned()],
        )
    }

    #[test]
    fn repository_groups_come_first_and_off_groups_fold_nothing() {
        let rules = rules();
        let names: Vec<&str> = rules.names().collect();
        assert_eq!(names, ["Snapshots", "Lockfiles"]);
        assert_eq!(rules.group_of(Path::new("a/x.snap")), Some(0));
        assert_eq!(rules.group_of(Path::new("Cargo.lock")), Some(1));
        assert_eq!(rules.group_of(Path::new("notes.txt")), None);
        assert_eq!(rules.group_of(Path::new("main.rs")), None);
    }

    #[test]
    fn rows_put_groups_after_the_files_and_before_the_tail() {
        let rules = rules();
        let paths = ["a.rs", "Cargo.lock", "b.snap", "c.rs", "d.lock"];
        let body = paths
            .iter()
            .enumerate()
            .map(|(i, p)| (i + 1, Path::new(*p)));
        let closed = FoldedRows::build(&[0], body.clone(), &[9], &rules, &HashSet::new(), false);
        assert_eq!(
            closed.rows(),
            [
                ListRow::Item(0),
                ListRow::Item(1),
                ListRow::Item(4),
                ListRow::Group(0),
                ListRow::Group(1),
                ListRow::Item(9),
            ]
        );
        assert_eq!(closed.groups()[0].name, "Snapshots");
        assert_eq!(closed.groups()[1].items, [2, 5]);
        assert!(!closed.groups()[1].open);
        assert_eq!(closed.row_of_item(2), None);
        assert_eq!(
            closed.group_of_item(5).map(|g| g.name.as_str()),
            Some("Lockfiles")
        );

        let open: HashSet<String> = ["Lockfiles".to_owned()].into();
        let opened = FoldedRows::build(&[0], body.clone(), &[9], &rules, &open, false);
        assert_eq!(
            &opened.rows()[3..],
            [
                ListRow::Group(0),
                ListRow::Group(1),
                ListRow::Item(2),
                ListRow::Item(5),
                ListRow::Item(9),
            ]
        );
        assert_eq!(opened.row_of_group("Lockfiles"), Some(4));
        let filtering = FoldedRows::build(&[], body, &[], &rules, &HashSet::new(), true);
        assert!(filtering.groups().iter().all(|g| g.open));
        assert_eq!(filtering.len(), 7);
    }

    #[test]
    fn counts_and_templates() {
        let lockfiles = &templates()[0];
        let paths = [
            Path::new("Cargo.lock"),
            Path::new("web/package-lock.json"),
            Path::new("src/main.rs"),
        ];
        assert_eq!(count_matches(lockfiles, paths), 2);
        let names: Vec<String> = templates().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "Lockfiles",
                "Godot metadata",
                "Generated and minified",
                "Unity meta files"
            ]
        );
    }

    #[test]
    fn groups_round_trip_through_toml() {
        let mut off = FoldGroup::new("Off", &["*.txt"]);
        off.on = false;
        let groups = vec![FoldGroup::new("Lockfiles", &["*.lock", "!keep.lock"]), off];
        let value = groups_value(&groups);
        assert_eq!(parse_groups(Some(value)), groups);
        let text = "folded = [{ name = \"A\", patterns = [\"x\"] }, { name = \"A\" }, \
                    { patterns = [\"y\"] }, 3]";
        let mut table: toml::Table = text.parse().unwrap();
        let parsed = parse_groups(table.remove("folded"));
        assert_eq!(parsed, [FoldGroup::new("A", &["x"])]);
        assert!(parse_groups(None).is_empty());
    }

    #[test]
    fn open_groups_per_list() {
        let mut open = OpenGroups::default();
        assert!(open.set(FoldList::Commit, "Lockfiles", true));
        assert!(!open.set(FoldList::Commit, "Lockfiles", true));
        assert!(open.of(FoldList::Commit).contains("Lockfiles"));
        assert!(open.of(FoldList::Changes).is_empty());
        assert!(open.set(FoldList::Commit, "Lockfiles", false));
        assert_eq!(FoldList::parse("compare"), Some(FoldList::Compare));
    }
}
