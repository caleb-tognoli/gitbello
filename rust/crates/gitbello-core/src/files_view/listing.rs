//! The files of a version of the repository, as a tree of folders built once
//! in a job: the working copy's tracked, untracked and ignored files, or the
//! files of a commit's tree. Folders come before files, both by name ignoring
//! case. The rows are cut from it by [`super::tree`].

use std::collections::{HashMap, HashSet};

use crate::changes::change_code;
use crate::repo::{Change, FileState, RepoStatus};

/// What a path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Folder,
    File,
    /// A symbolic link, which opens as the path it points to. Untracked and
    /// ignored links directly in listed folders read as files here (telling
    /// would take a stat each); they open as links all the same.
    Link,
    /// Another repository's commit; never opens as a folder.
    Submodule,
    /// A repository inside this one that is no submodule of it; never opens
    /// as a folder either.
    Repository,
}

impl EntryKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::File => "file",
            Self::Link => "link",
            Self::Submodule => "submodule",
            Self::Repository => "repo",
        }
    }

    /// The kind git's mode for a tree or index entry names.
    pub fn of_mode(mode: &[u8]) -> Self {
        match mode {
            b"120000" => Self::Link,
            b"160000" => Self::Submodule,
            _ => Self::File,
        }
    }
}

/// One path of a version. A [`EntryKind::Folder`] here is an ignored folder,
/// whose contents are read when it is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// From the repository's root, `/`-separated.
    pub path: String,
    pub kind: EntryKind,
}

impl Entry {
    pub fn new(path: impl Into<String>, kind: EntryKind) -> Self {
        Self {
            path: path.into(),
            kind,
        }
    }
}

/// The index's entries (`git ls-files -z -t --stage`), a conflicted path once,
/// and the paths among them git skips in the worktree (`S`: hidden edits, or
/// not checked out by a sparse checkout).
pub fn parse_index(output: &[u8]) -> (Vec<Entry>, HashSet<String>) {
    let mut entries: Vec<Entry> = Vec::new();
    let mut skipped = HashSet::new();
    for record in output.split(|&b| b == 0) {
        // `<tag> <mode> <oid> <stage>\t<path>`
        let Some(tab) = record.iter().position(|&b| b == b'\t') else {
            continue;
        };
        let mut fields = record[..tab].split(|&b| b == b' ');
        let (Some(tag), Some(mode)) = (fields.next(), fields.next()) else {
            continue;
        };
        let path = String::from_utf8_lossy(&record[tab + 1..]).into_owned();
        // A conflicted path's stages follow one another.
        if path.is_empty() || entries.last().is_some_and(|e| e.path == path) {
            continue;
        }
        if tag == b"S" {
            skipped.insert(path.clone());
        }
        entries.push(Entry::new(path, EntryKind::of_mode(mode)));
    }
    (entries, skipped)
}

/// A commit's files (`git ls-tree -r -z`): `<mode> <type> <oid>\t<path>`.
pub fn parse_commit_tree(output: &[u8]) -> Vec<Entry> {
    output
        .split(|&b| b == 0)
        .filter_map(|record| {
            let tab = record.iter().position(|&b| b == b'\t')?;
            let mode = record[..tab].split(|&b| b == b' ').next()?;
            let path = String::from_utf8_lossy(&record[tab + 1..]).into_owned();
            (!path.is_empty()).then(|| Entry::new(path, EntryKind::of_mode(mode)))
        })
        .collect()
}

/// The entry of `path` alone (`git ls-files -z --stage` or `git ls-tree -z`):
/// what it is, not a folder, and its object id.
pub fn parse_entry(output: &[u8], path: &str) -> Option<(EntryKind, String)> {
    output.split(|&b| b == 0).find_map(|record| {
        let record = String::from_utf8_lossy(record);
        let (fields, of) = record.split_once('\t')?;
        if of != path {
            return None;
        }
        // `<mode> <oid> <stage>` or `<mode> <type> <oid>`
        let mut fields = fields.split(' ');
        let mode = fields.next().filter(|m| !m.starts_with("04"))?;
        let oid = fields.find(|f| f.len() >= 40)?;
        Some((EntryKind::of_mode(mode.as_bytes()), oid.to_owned()))
    })
}

/// How a path stands in the status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// As [`change_code`]: `M`, `A`, `?`, `R`, `U`…
    pub code: &'static str,
    /// Where an uncommitted rename or copy comes from.
    pub original_path: Option<String>,
}

/// What the status says of the working copy's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    by_path: HashMap<String, Mark>,
    /// Changed files under each folder, deleted ones included.
    folders: HashMap<String, usize>,
}

impl Marks {
    pub fn of(status: &RepoStatus) -> Self {
        let mut marks = Self::default();
        for change in &status.changes {
            if change.state == FileState::Ignored {
                continue;
            }
            let path = slashed(&change.path);
            let path = path.trim_end_matches('/');
            let code = change_code(change);
            // A file taken out of the index but left on disk is listed twice:
            // the tree has the one on disk.
            if code == "D" && marks.by_path.contains_key(path) {
                continue;
            }
            let mark = Mark {
                code,
                original_path: change.original_path.as_deref().map(slashed),
            };
            if marks.by_path.insert(path.to_owned(), mark).is_none() {
                for folder in parents(path) {
                    *marks.folders.entry(folder.to_owned()).or_default() += 1;
                }
            }
        }
        marks
    }

    /// The marks of a shelf's new files.
    pub fn of_new<'a>(paths: impl IntoIterator<Item = &'a String>) -> Self {
        let mut marks = Self::default();
        for path in paths {
            let mark = Mark {
                code: "?",
                original_path: None,
            };
            marks.by_path.insert(path.clone(), mark);
            for folder in parents(path) {
                *marks.folders.entry(folder.to_owned()).or_default() += 1;
            }
        }
        marks
    }

    pub fn of_path(&self, path: &str) -> Option<&Mark> {
        self.by_path.get(path)
    }

    /// How many changed files are under the folder `path`.
    pub fn changed_under(&self, path: &str) -> usize {
        self.folders.get(path).copied().unwrap_or(0)
    }
}

/// The working copy's paths besides the ignored ones: the index's entries
/// that are still on disk (`gone`: paths known not to be) and the untracked
/// files `status` lists.
pub fn working_entries(
    index: Vec<Entry>,
    status: &RepoStatus,
    gone: &HashSet<String>,
) -> Vec<Entry> {
    let mut missing: HashSet<String> = status
        .changes
        .iter()
        .filter(|c| {
            matches!(
                c.state,
                FileState::Tracked {
                    worktree: Change::Deleted,
                    ..
                }
            )
        })
        .map(|c| slashed(&c.path))
        .collect();
    missing.extend(gone.iter().cloned());
    let mut entries = index;
    if !missing.is_empty() {
        entries.retain(|e| !missing.contains(&e.path));
    }
    for change in &status.changes {
        if change.state != FileState::Untracked {
            continue;
        }
        let path = slashed(&change.path);
        // git lists a repository inside this one as a folder.
        entries.push(match path.strip_suffix('/') {
            Some(folder) => Entry::new(folder, EntryKind::Repository),
            None => Entry::new(path, EntryKind::File),
        });
    }
    entries
}

/// A node of a [`Listing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub path: String,
    /// `path` in lowercase, for the filter.
    lower: String,
    /// Where the name starts in `path`.
    name_at: usize,
    pub kind: EntryKind,
    pub ignored: bool,
    children: Vec<u32>,
}

impl Node {
    pub fn new(path: String, kind: EntryKind, ignored: bool) -> Self {
        Self {
            lower: path.to_lowercase(),
            name_at: path.rfind('/').map_or(0, |i| i + 1),
            path,
            kind,
            ignored,
            children: Vec::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.path[self.name_at..]
    }

    /// Whether the path holds `text` (in lowercase).
    pub fn matches(&self, text: &str) -> bool {
        self.lower.contains(text)
    }

    /// An ignored folder: its contents are read apart, when it is opened.
    pub fn is_unread_folder(&self) -> bool {
        self.kind == EntryKind::Folder && self.ignored
    }

    /// Folders first, then by name ignoring case.
    fn order(&self, other: &Self) -> std::cmp::Ordering {
        let folder = |n: &Self| n.kind != EntryKind::Folder;
        let (a, b) = (&self.lower[..], &other.lower[..]);
        // Siblings share their folder, so whole paths compare as names do.
        folder(self)
            .cmp(&folder(other))
            .then_with(|| a.cmp(b))
            .then_with(|| self.path.cmp(&other.path))
    }
}

/// Sorts a folder's contents as the tree shows them.
pub fn sort_nodes(nodes: &mut [Node]) {
    nodes.sort_by(Node::order);
}

/// A version's files as a tree of folders. Immutable: a refresh builds
/// another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The root first, every folder before what it holds.
    nodes: Vec<Node>,
    files: usize,
}

impl Default for Listing {
    fn default() -> Self {
        Self::build(&[], &[])
    }
}

impl Listing {
    /// The tree of `entries` and the `ignored` ones (whose folders are
    /// closed boxes, see [`Node::is_unread_folder`]).
    pub fn build(entries: &[Entry], ignored: &[Entry]) -> Self {
        let mut nodes = vec![Node::new(String::new(), EntryKind::Folder, false)];
        let mut folders: HashMap<&str, u32> = HashMap::new();
        folders.insert("", 0);
        let all = entries
            .iter()
            .map(|e| (e, false))
            .chain(ignored.iter().map(|e| (e, true)));
        for (entry, ignored) in all {
            // Listed as ignored while a file in it was added: it has a node.
            if entry.kind == EntryKind::Folder && folders.contains_key(entry.path.as_str()) {
                continue;
            }
            let parent = folder_of(&entry.path);
            let parent = match folders.get(parent) {
                Some(&at) => at,
                None => add_folders(&mut nodes, &mut folders, parent),
            };
            let at = index(nodes.len());
            nodes.push(Node::new(entry.path.clone(), entry.kind, ignored));
            nodes[parent as usize].children.push(at);
        }
        let mut files = 0;
        for at in 0..nodes.len() {
            let mut children = std::mem::take(&mut nodes[at].children);
            children.sort_by(|&a, &b| nodes[a as usize].order(&nodes[b as usize]));
            // Staged between the index's and the status's reads: in both.
            children.dedup_by(|a, b| {
                let (a, b) = (&nodes[*a as usize], &nodes[*b as usize]);
                a.path == b.path && a.kind != EntryKind::Folder
            });
            files += children
                .iter()
                .filter(|&&c| nodes[c as usize].kind != EntryKind::Folder)
                .count();
            nodes[at].children = children;
        }
        Self { nodes, files }
    }

    pub fn root(&self) -> &Node {
        &self.nodes[0]
    }

    /// The contents of `node`, sorted.
    pub fn children<'a>(&'a self, node: &'a Node) -> impl Iterator<Item = &'a Node> + 'a {
        node.children.iter().map(|&at| &self.nodes[at as usize])
    }

    /// How many files it holds; ignored folders' contents are not known.
    pub fn file_count(&self) -> usize {
        self.files
    }

    /// What `path` is; `None` when the version has no such file, or it is
    /// in an ignored folder.
    pub fn kind_of(&self, path: &str) -> Option<EntryKind> {
        let node = self.nearest(path);
        (node.path == path && !path.is_empty()).then_some(node.kind)
    }

    /// Whether `path` is an ignored file, or in an ignored folder; `None`
    /// when the listing doesn't know it.
    pub fn is_ignored(&self, path: &str) -> Option<bool> {
        let node = self.nearest(path);
        (node.ignored || (node.path == path && !path.is_empty())).then_some(node.ignored)
    }

    /// The node of `path`, else the deepest folder listed on the way to it.
    fn nearest(&self, path: &str) -> &Node {
        let mut at = self.root();
        while let Some(next) = self.children(at).find(|n| {
            path.strip_prefix(n.path.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        }) {
            at = next;
        }
        at
    }

    /// Every folder's path but the root's and the ignored ones'.
    pub fn folders(&self) -> impl Iterator<Item = &str> {
        self.nodes
            .iter()
            .skip(1)
            .filter(|n| n.kind == EntryKind::Folder && !n.ignored)
            .map(|n| n.path.as_str())
    }
}

/// Adds the folder `path` and its missing parents; its index.
fn add_folders<'a>(
    nodes: &mut Vec<Node>,
    folders: &mut HashMap<&'a str, u32>,
    path: &'a str,
) -> u32 {
    let mut missing = Vec::new();
    let mut at = path;
    let mut parent = loop {
        if let Some(&found) = folders.get(at) {
            break found;
        }
        missing.push(at);
        at = folder_of(at);
    };
    for folder in missing.into_iter().rev() {
        let child = index(nodes.len());
        nodes.push(Node::new(folder.to_owned(), EntryKind::Folder, false));
        nodes[parent as usize].children.push(child);
        folders.insert(folder, child);
        parent = child;
    }
    parent
}

fn index(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

/// The folder holding `path` (`""` at the root).
pub fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// The folders holding `path`, deepest first, the root left out.
pub fn parents(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(folder_of(path)), |p| Some(folder_of(p)))
        .take_while(|p| !p.is_empty())
}

/// `path` with `/` separators.
pub fn slashed(path: impl AsRef<std::path::Path>) -> String {
    path.as_ref().to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_entry_of_one_path() {
        let oid = "a1".repeat(20);
        let index = format!("100644 {oid} 0\tsub/a\x00160000 {oid} 0\tsub\x00");
        let commit = format!("040000 tree {oid}\tdir\x00120000 blob {oid}\tlink\x00");
        let found = |out: &str, path: &str| parse_entry(out.as_bytes(), path).map(|(k, _)| k);
        assert_eq!(found(&index, "sub"), Some(EntryKind::Submodule));
        assert_eq!(found(&index, "sub/a"), Some(EntryKind::File));
        assert_eq!(found(&index, "sub/b"), None);
        assert_eq!(found(&commit, "link"), Some(EntryKind::Link));
        assert_eq!(found(&commit, "dir"), None);
        assert_eq!(parse_entry(commit.as_bytes(), "link").unwrap().1, oid);
    }

    #[test]
    fn reads_the_index_with_a_conflicted_path_once() {
        let out = b"H 100644 aa 0\ta b.txt\0M 100644 bb 1\tc.txt\0M 100644 bc 2\tc.txt\0\
                    M 100644 bd 3\tc.txt\0S 100755 cc 0\t\xc3\xa9/run.sh\0\
                    H 120000 dd 0\tlink\0H 160000 ee 0\tsub\0";
        let (entries, skipped) = parse_index(out);
        assert_eq!(
            entries,
            [
                Entry::new("a b.txt", EntryKind::File),
                Entry::new("c.txt", EntryKind::File),
                Entry::new("é/run.sh", EntryKind::File),
                Entry::new("link", EntryKind::Link),
                Entry::new("sub", EntryKind::Submodule),
            ]
        );
        assert_eq!(skipped, HashSet::from(["é/run.sh".to_owned()]));
    }

    #[test]
    fn reads_a_commits_tree() {
        let out = b"100644 blob aa\tsrc/a b.rs\x00120000 blob bb\tlink\x00160000 commit cc\tsub\0";
        assert_eq!(
            parse_commit_tree(out),
            [
                Entry::new("src/a b.rs", EntryKind::File),
                Entry::new("link", EntryKind::Link),
                Entry::new("sub", EntryKind::Submodule),
            ]
        );
        assert!(parse_commit_tree(b"").is_empty());
    }

    #[test]
    fn folders_come_first_and_names_ignore_case() {
        let file = |p: &str| Entry::new(p, EntryKind::File);
        let listing = Listing::build(
            &[
                file("b.txt"),
                file("A.txt"),
                file("src/z.rs"),
                file("src/Core/x.rs"),
                file("docs/a.md"),
            ],
            &[
                Entry::new("build", EntryKind::Folder),
                Entry::new("src/z.log", EntryKind::File),
            ],
        );
        let names = |node: &Node| -> Vec<String> {
            listing
                .children(node)
                .map(|n| n.name().to_owned())
                .collect()
        };
        assert_eq!(
            names(listing.root()),
            ["build", "docs", "src", "A.txt", "b.txt"]
        );
        let src = listing.children(listing.root()).nth(2).unwrap();
        assert_eq!(names(src), ["Core", "z.log", "z.rs"]);
        assert_eq!(listing.file_count(), 6);
        assert_eq!(
            listing.folders().collect::<Vec<_>>(),
            ["src", "src/Core", "docs"]
        );
    }

    #[test]
    fn a_path_listed_twice_shows_once() {
        let file = |p: &str| Entry::new(p, EntryKind::File);
        let listing = Listing::build(
            &[file("a.txt"), file("out/kept.txt"), file("a.txt")],
            &[Entry::new("out", EntryKind::Folder)],
        );
        assert_eq!(listing.children(listing.root()).count(), 2);
        assert_eq!(listing.file_count(), 2);
    }

    #[test]
    fn parents_go_up_to_the_root() {
        assert_eq!(parents("a/b/c.txt").collect::<Vec<_>>(), ["a/b", "a"]);
        assert_eq!(parents("c.txt").count(), 0);
    }
}
