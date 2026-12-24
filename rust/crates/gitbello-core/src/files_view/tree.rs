//! The rows of the Files view's tree: a [`Listing`] with the folders the user
//! opened, or with a filter only the files whose path holds its text and the
//! folders leading to them. Rows are cut again on each change; only open
//! folders are visited, so a closed one costs nothing whatever it holds.

use std::collections::{HashMap, HashSet};

use super::listing::{parents, EntryKind, Listing, Node};

/// What reading an ignored folder's contents found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderRead {
    Loading,
    /// Sorted as the tree shows them; its folders are read when opened too.
    Read(Vec<Node>),
    /// Not readable (gone, no permission): the message.
    Failed(String),
}

/// A row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: EntryKind,
    /// From the repository's root; a joined folder's deepest.
    pub path: String,
    /// What the row shows: the name, or a joined folder's names
    /// (`rust/crates`).
    pub name: String,
    pub depth: usize,
    /// An open folder.
    pub open: bool,
    /// An open ignored folder whose contents are still being read.
    pub loading: bool,
    /// Why an open ignored folder could not be read.
    pub error: Option<String>,
    pub ignored: bool,
}

impl Row {
    /// The topmost of a joined folder's folders (else the row's path).
    pub fn top(&self) -> &str {
        let joined = self.name.split('/').count();
        parents(&self.path)
            .take(joined.saturating_sub(1))
            .last()
            .unwrap_or(&self.path)
    }
}

/// The tree's rows and what they were cut with.
#[derive(Debug, Clone, Default)]
pub struct FilesTree {
    /// Folders the user opened, or that following the current file did. Kept
    /// by path whatever the version, those it doesn't have included.
    open: HashSet<String>,
    /// Lowercase, `/`-separated; empty for none.
    filter: String,
    /// Folders closed by hand while the filter shows every folder open;
    /// dropped when its text changes.
    filter_closed: HashSet<String>,
    /// Contents of ignored folders, by path.
    read: HashMap<String, FolderRead>,
    rows: Vec<Row>,
    /// Files the filter shows.
    matches: usize,
}

impl FilesTree {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn row_of(&self, path: &str) -> Option<usize> {
        self.rows.iter().position(|r| r.path == path)
    }

    /// The row that stands for the file or folder `path`: its own, that of the
    /// folder joined with it (`a/b` for `a`), or the nearest folder over it.
    pub fn row_showing(&self, path: &str) -> Option<usize> {
        let path = path.trim_end_matches('/');
        let joined = |folder: &str| {
            self.rows.iter().position(|r| {
                r.kind == EntryKind::Folder
                    && r.path
                        .strip_prefix(folder)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        };
        std::iter::once(path)
            .chain(parents(path))
            .find_map(|p| self.row_of(p).or_else(|| joined(p)))
    }

    /// The row of the folder row `row` is in.
    pub fn parent_row(&self, row: usize) -> Option<usize> {
        let depth = self.rows.get(row)?.depth.checked_sub(1)?;
        self.rows[..row].iter().rposition(|r| r.depth == depth)
    }

    pub fn is_filtering(&self) -> bool {
        !self.filter.is_empty()
    }

    /// The files the filter shows (0 without one).
    pub fn matches(&self) -> usize {
        self.matches
    }

    /// The folders open without a filter, sorted (to save them).
    pub fn open_folders(&self) -> Vec<String> {
        let mut open: Vec<String> = self.open.iter().cloned().collect();
        open.sort();
        open
    }

    pub fn set_open_folders(&mut self, folders: impl IntoIterator<Item = String>) {
        self.open = folders.into_iter().collect();
    }

    /// Sets the filter; whether it changed.
    pub fn set_filter(&mut self, text: &str) -> bool {
        let filter = text.trim().replace('\\', "/").to_lowercase();
        if self.filter == filter {
            return false;
        }
        self.filter = filter;
        self.filter_closed.clear();
        true
    }

    /// Opens or closes the folder row `path` (every folder joined in it).
    pub fn set_open(&mut self, path: &str, open: bool) {
        let ignored = self.is_ignored_folder(path);
        if self.is_filtering() {
            if open {
                self.filter_closed.remove(path);
            } else {
                self.filter_closed.insert(path.to_owned());
            }
            // An ignored folder is only read once opened, filter or not.
            if !ignored || !open {
                return;
            }
        }
        if open {
            self.open.insert(path.to_owned());
        } else {
            self.open.remove(path);
            if ignored {
                // Read again when it is next opened.
                self.forget_under(path);
            }
        }
        // The folders joined with it follow, so that it stays as it was set
        // when another file splits the row.
        let joined = self
            .rows
            .iter()
            .find(|r| r.path == path)
            .map_or(1, |r| r.name.split('/').count());
        for folder in parents(path).take(joined.saturating_sub(1)) {
            if open {
                self.open.insert(folder.to_owned());
            } else {
                self.open.remove(folder);
            }
        }
    }

    fn is_ignored_folder(&self, path: &str) -> bool {
        self.rows
            .iter()
            .any(|r| r.path == path && r.ignored && r.kind == EntryKind::Folder)
    }

    fn forget_under(&mut self, path: &str) {
        self.read
            .retain(|p, _| p != path && !p.starts_with(&format!("{path}/")));
    }

    /// Closes every folder (those the filter shows open, while it is set).
    pub fn close_all(&mut self) {
        if self.is_filtering() {
            let shown = self
                .rows
                .iter()
                .filter(|r| r.kind == EntryKind::Folder)
                .map(|r| r.path.clone());
            self.filter_closed.extend(shown);
        } else {
            self.open.clear();
            self.read.clear();
        }
    }

    /// Opens every folder of `listing` but the ignored ones, which are read
    /// when opened.
    pub fn open_all(&mut self, listing: &Listing) {
        self.filter_closed.clear();
        self.open.extend(listing.folders().map(str::to_owned));
    }

    /// Opens the folders holding `path`; whether any was closed.
    pub fn reveal(&mut self, path: &str) -> bool {
        let mut changed = false;
        for folder in parents(path) {
            changed |= self.open.insert(folder.to_owned());
            changed |= self.filter_closed.remove(folder);
        }
        changed
    }

    /// The contents of ignored folder `path` as read.
    pub fn set_read(&mut self, path: String, read: FolderRead) {
        self.read.insert(path, read);
    }

    pub fn folder_read(&self, path: &str) -> Option<&FolderRead> {
        self.read.get(path)
    }

    /// Another version shows: nothing it ignores was read.
    pub fn forget_read(&mut self) {
        self.read.clear();
    }

    /// The ignored folders shown open: read, or to read (`unread` alone).
    pub fn ignored_open(&self, unread: bool) -> Vec<String> {
        self.rows
            .iter()
            .filter(|r| r.kind == EntryKind::Folder && r.ignored && r.open)
            .filter(|r| !unread || !self.read.contains_key(&r.path))
            .map(|r| r.path.clone())
            .collect()
    }

    /// Cuts the rows of `listing` again.
    pub fn rebuild(&mut self, listing: &Listing) {
        let mut cut = Cut {
            listing,
            open: &self.open,
            filter: &self.filter,
            closed: &self.filter_closed,
            read: &self.read,
            rows: Vec::with_capacity(self.rows.len()),
            shown: None,
            matches: 0,
        };
        if !self.filter.is_empty() {
            let mut shown = HashSet::new();
            let all = cut.find(listing.root(), &mut shown);
            cut.matches = all.1;
            cut.shown = Some(shown);
        }
        cut.folder(listing.root(), 0);
        let (rows, matches) = (cut.rows, cut.matches);
        self.rows = rows;
        self.matches = matches;
    }
}

struct Cut<'a> {
    listing: &'a Listing,
    open: &'a HashSet<String>,
    filter: &'a str,
    closed: &'a HashSet<String>,
    read: &'a HashMap<String, FolderRead>,
    rows: Vec<Row>,
    /// With a filter, the paths it shows.
    shown: Option<HashSet<&'a str>>,
    matches: usize,
}

impl<'a> Cut<'a> {
    /// What `node` holds, as far as it was read.
    fn contents(&self, node: &'a Node) -> Vec<&'a Node> {
        if node.is_unread_folder() {
            return match self.read.get(&node.path) {
                Some(FolderRead::Read(nodes)) if self.open.contains(&node.path) => {
                    nodes.iter().collect()
                }
                _ => Vec::new(),
            };
        }
        self.listing.children(node).collect()
    }

    /// Adds to `shown` what the filter shows under `node`; whether that is
    /// anything, and how many files.
    fn find(&self, node: &'a Node, shown: &mut HashSet<&'a str>) -> (bool, usize) {
        let mut found = (false, 0);
        for child in self.contents(node) {
            let (any, files) = if child.kind == EntryKind::Folder {
                self.find(child, shown)
            } else {
                (false, 0)
            };
            // A folder shows for its contents; an ignored one, which may
            // hold matches nobody read, for its own path too.
            let own =
                child.matches(self.filter) && (child.kind != EntryKind::Folder || child.ignored);
            if any || own {
                shown.insert(&child.path);
                found.0 = true;
            }
            found.1 += files + usize::from(own && child.kind != EntryKind::Folder);
        }
        found
    }

    fn visible(&self, node: &'a Node) -> Vec<&'a Node> {
        let mut nodes = self.contents(node);
        if let Some(shown) = &self.shown {
            nodes.retain(|n| shown.contains(n.path.as_str()));
        }
        nodes
    }

    fn folder(&mut self, node: &'a Node, depth: usize) {
        for child in self.visible(node) {
            if child.kind != EntryKind::Folder {
                self.push(child, child.name().to_owned(), depth, false);
                continue;
            }
            // A folder holding one folder only shows as one row with it.
            // An ignored one stays apart: opening it reads it.
            let mut last = child;
            let mut name = child.name().to_owned();
            while !last.ignored {
                match self.visible(last)[..] {
                    [only] if only.kind == EntryKind::Folder && !only.ignored => {
                        name = format!("{name}/{}", only.name());
                        last = only;
                    }
                    _ => break,
                }
            }
            let open = if self.shown.is_some() && !last.ignored {
                !self.closed.contains(&last.path)
            } else {
                self.open.contains(&last.path) && !self.closed.contains(&last.path)
            };
            self.push(last, name, depth, open);
            if open {
                self.folder(last, depth + 1);
            }
        }
    }

    fn push(&mut self, node: &Node, name: String, depth: usize, open: bool) {
        let read = self
            .read
            .get(&node.path)
            .filter(|_| open && node.is_unread_folder());
        self.rows.push(Row {
            kind: node.kind,
            path: node.path.clone(),
            name,
            depth,
            open,
            loading: open
                && node.is_unread_folder()
                && matches!(read, None | Some(FolderRead::Loading)),
            error: match read {
                Some(FolderRead::Failed(error)) => Some(error.clone()),
                _ => None,
            },
            ignored: node.ignored,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::listing::Entry;
    use super::*;

    fn listing() -> Listing {
        let file = |p: &str| Entry::new(p, EntryKind::File);
        Listing::build(
            &[
                file("rust/crates/core/lib.rs"),
                file("rust/crates/core/files.rs"),
                file("rust/crates/cli/main.rs"),
                file("docs/files.md"),
                file("README.md"),
                Entry::new("vendor/sub", EntryKind::Submodule),
            ],
            &[Entry::new("target", EntryKind::Folder)],
        )
    }

    fn describe(tree: &FilesTree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|r| {
                let mark = match (r.kind, r.open) {
                    (EntryKind::Folder, true) if r.loading => "/ …",
                    (EntryKind::Folder, true) => "/",
                    (EntryKind::Folder, false) => "/ +",
                    _ => "",
                };
                format!("{}{}{mark}", "  ".repeat(r.depth), r.name)
            })
            .collect()
    }

    #[test]
    fn folders_open_join_and_keep_their_state_when_split() {
        let listing = listing();
        let mut tree = FilesTree::default();
        tree.rebuild(&listing);
        assert_eq!(
            describe(&tree),
            [
                "docs/ +",
                "rust/crates/ +",
                "target/ +",
                "vendor/ +",
                "README.md"
            ]
        );
        tree.set_open("rust/crates", true);
        tree.rebuild(&listing);
        assert_eq!(
            describe(&tree)[1..4],
            ["rust/crates/", "  cli/ +", "  core/ +"]
        );
        assert_eq!(
            (tree.rows()[1].top(), tree.rows()[2].top()),
            ("rust", "rust/crates/cli")
        );
        assert_eq!(tree.parent_row(3), Some(1));
        assert_eq!(tree.parent_row(1), None);
        // A folder joined with another, one gone and a file never there.
        let showing = |path: &str| tree.row_showing(path).map(|r| tree.rows()[r].path.as_str());
        assert_eq!(showing("rust/"), Some("rust/crates"));
        assert_eq!(showing("rust/crates/core/"), Some("rust/crates/core"));
        assert_eq!(showing("rust/crates/gone/deep/a.rs"), Some("rust/crates"));
        assert_eq!(showing("gone/a.rs"), None);
        // A file beside `crates` splits the row: both folders stay open.
        let split = Listing::build(
            &[
                Entry::new("rust/Cargo.toml", EntryKind::File),
                Entry::new("rust/crates/a.rs", EntryKind::File),
            ],
            &[],
        );
        tree.rebuild(&split);
        assert_eq!(
            describe(&tree),
            ["rust/", "  crates/", "    a.rs", "  Cargo.toml"]
        );
        tree.close_all();
        tree.rebuild(&listing);
        assert_eq!(tree.rows().len(), 5);
        assert!(tree.reveal("rust/crates/core/lib.rs"));
        assert!(!tree.reveal("rust/crates/core/lib.rs"));
        tree.rebuild(&listing);
        assert_eq!(tree.row_of("rust/crates/core/lib.rs"), Some(5));
    }

    #[test]
    fn a_filter_shows_matches_with_their_folders_open() {
        let listing = listing();
        let mut tree = FilesTree::default();
        tree.set_open("docs", true);
        assert!(tree.set_filter(" FILES"));
        assert!(!tree.set_filter("files "));
        tree.rebuild(&listing);
        assert_eq!(
            describe(&tree),
            ["docs/", "  files.md", "rust/crates/core/", "  files.rs"]
        );
        assert_eq!(tree.matches(), 2);
        // Closed by hand while filtering only.
        tree.set_open("docs", false);
        tree.rebuild(&listing);
        assert_eq!(describe(&tree)[0], "docs/ +");
        // A folder's name matches every file under it; `\` reads as `/`.
        tree.set_filter("crates\\cli");
        tree.rebuild(&listing);
        assert_eq!(describe(&tree), ["rust/crates/cli/", "  main.rs"]);
        tree.set_filter("");
        tree.rebuild(&listing);
        assert_eq!(describe(&tree)[..2], ["docs/", "  files.md"]);
    }

    #[test]
    fn an_ignored_folder_is_read_once_opened() {
        let listing = listing();
        let mut tree = FilesTree::default();
        tree.rebuild(&listing);
        assert!(tree.ignored_open(true).is_empty());
        tree.set_open("target", true);
        tree.rebuild(&listing);
        assert_eq!(tree.ignored_open(true), ["target"]);
        assert!(tree.rows()[2].loading);
        let node = |p: &str, kind| Node::new(p.to_owned(), kind, true);
        tree.set_read(
            "target".to_owned(),
            FolderRead::Read(vec![
                node("target/debug", EntryKind::Folder),
                node("target/log.txt", EntryKind::File),
            ]),
        );
        tree.rebuild(&listing);
        assert_eq!(
            describe(&tree)[2..5],
            ["target/", "  debug/ +", "  log.txt"]
        );
        assert!(tree.ignored_open(true).is_empty());
        // The filter looks into it while it is open.
        tree.set_filter("log");
        tree.rebuild(&listing);
        assert_eq!(describe(&tree), ["target/", "  log.txt"]);
        tree.set_filter("");
        tree.rebuild(&listing);
        tree.set_open("target", false);
        tree.rebuild(&listing);
        assert_eq!(tree.folder_read("target"), None);
        tree.set_filter("log");
        tree.rebuild(&listing);
        assert!(tree.rows().is_empty());
        // A closed one shows for its own path.
        tree.set_filter("targ");
        tree.rebuild(&listing);
        assert_eq!(describe(&tree), ["target/ +"]);
    }
}
