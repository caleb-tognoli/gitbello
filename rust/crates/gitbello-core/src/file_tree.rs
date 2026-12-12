//! File lists as a folder tree: a list's rows ([`FoldedRows`]: conflicts,
//! the other files, each Folded files group, ignored files) with each
//! block's files nested under folder rows. Folders come before files, both
//! sorted by name ignoring case; a folder holding only one folder shows as
//! one row with both names (`rust/crates/src`). Folders start open; the
//! ones closed by hand are kept per list and repository for the session by
//! block and path ([`ClosedFolders`]).
//!
//! With the list's tree mode off, [`FileTree::flat`] mirrors the folded rows
//! row for row, so callers read every list through a [`FileTree`].

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::folded::{FoldedRows, ListRow};

/// The file lists that can show as a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeList {
    Changes,
    /// A History commit's files.
    Commit,
    Compare,
    /// A shelf's files.
    Shelf,
}

impl TreeList {
    pub const ALL: [TreeList; 4] = [Self::Changes, Self::Commit, Self::Compare, Self::Shelf];

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "changes" => Some(Self::Changes),
            "commit" => Some(Self::Commit),
            "compare" => Some(Self::Compare),
            "shelf" => Some(Self::Shelf),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Changes => "changes",
            Self::Commit => "commit",
            Self::Compare => "compare",
            Self::Shelf => "shelf",
        }
    }
}

/// One block of a list: each is its own tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TreeBlock {
    /// The list's head: conflicted (and resolved) files in Changes.
    Conflicts,
    /// The files no group folds.
    Files,
    /// A Folded files group's files, by the group's name.
    Group(String),
    /// The list's tail: ignored files in Changes.
    Ignored,
}

impl TreeBlock {
    /// `conflicts`, `files`, `group:<name>` or `ignored`.
    pub fn id(&self) -> String {
        match self {
            Self::Conflicts => "conflicts".into(),
            Self::Files => "files".into(),
            Self::Group(name) => format!("group:{name}"),
            Self::Ignored => "ignored".into(),
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "conflicts" => Some(Self::Conflicts),
            "files" => Some(Self::Files),
            "ignored" => Some(Self::Ignored),
            _ => id.strip_prefix("group:").map(|n| Self::Group(n.to_owned())),
        }
    }
}

/// A row of a list: an item (an index into the list's own files), a
/// Folded files group's header (an index into [`FoldedRows::groups`]) or a
/// folder (an index into [`FileTree::folders`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeRow {
    Item(usize),
    Group(usize),
    Folder(usize),
}

/// A folder row (one row for a compacted chain of folders).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeFolder {
    pub block: TreeBlock,
    /// The deepest folder's path from the repository's root, `/`-separated.
    pub path: String,
    /// The paths of the folders the row shows, shallowest first (the last
    /// is `path`); one unless the chain was compacted.
    pub chain: Vec<String>,
    /// What the row shows: the chain's names joined with `/`.
    pub name: String,
    pub depth: usize,
    pub open: bool,
    /// Every file under it, in the tree's order.
    pub items: Vec<usize>,
}

/// The rows a list shows (see the module docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileTree {
    tree: bool,
    rows: Vec<TreeRow>,
    depths: Vec<usize>,
    /// Every folder of the open blocks, shown or inside a closed folder.
    folders: Vec<TreeFolder>,
    /// Items and group headers in the tree's order, closed folders ignored.
    entries: Vec<ListRow>,
}

impl FileTree {
    /// The folded rows as they are (tree mode off): every row at depth 0.
    pub fn flat(folded: &FoldedRows) -> Self {
        let rows: Vec<TreeRow> = folded
            .rows()
            .iter()
            .map(|r| match *r {
                ListRow::Item(i) => TreeRow::Item(i),
                ListRow::Group(g) => TreeRow::Group(g),
            })
            .collect();
        Self {
            tree: false,
            depths: vec![0; rows.len()],
            rows,
            folders: Vec::new(),
            entries: folded.rows().to_vec(),
        }
    }

    /// The tree of `folded` (`path_of` gives an item's repository-relative
    /// path), or [`Self::flat`] when `tree` is off.
    pub fn build<'a>(
        folded: &FoldedRows,
        path_of: impl Fn(usize) -> Option<&'a Path>,
        closed: &ClosedFolders,
        tree: bool,
    ) -> Self {
        if !tree {
            return Self::flat(folded);
        }
        let mut out = Self {
            tree: true,
            ..Self::default()
        };
        let rows = folded.rows();
        let (head, tail) = folded.bounds();
        let tail_start = rows.len().saturating_sub(tail).max(head.min(rows.len()));
        let head_end = head.min(tail_start);
        let items = |rows: &[ListRow]| -> Vec<usize> {
            rows.iter()
                .filter_map(|r| match *r {
                    ListRow::Item(i) => Some(i),
                    ListRow::Group(_) => None,
                })
                .collect()
        };
        let mut builder = Builder {
            out: &mut out,
            closed,
            path_of: &path_of,
        };
        builder.block(TreeBlock::Conflicts, &items(&rows[..head_end]), 0);
        let middle = &rows[head_end..tail_start];
        let first_group = middle
            .iter()
            .position(|r| matches!(r, ListRow::Group(_)))
            .unwrap_or(middle.len());
        builder.block(TreeBlock::Files, &items(&middle[..first_group]), 0);
        for row in &middle[first_group..] {
            let ListRow::Group(g) = *row else {
                // An open group's items: its block below.
                continue;
            };
            builder.out.push(TreeRow::Group(g), 0);
            builder.out.entries.push(ListRow::Group(g));
            if let Some(group) = folded.group(g).filter(|g| g.open) {
                builder.block(TreeBlock::Group(group.name.clone()), &group.items, 1);
            }
        }
        builder.block(TreeBlock::Ignored, &items(&rows[tail_start..]), 0);
        out
    }

    fn push(&mut self, row: TreeRow, depth: usize) {
        self.rows.push(row);
        self.depths.push(depth);
    }

    /// Whether it is a tree (the list's tree mode is on).
    pub fn is_tree(&self) -> bool {
        self.tree
    }

    pub fn rows(&self) -> &[TreeRow] {
        &self.rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, index: usize) -> Option<TreeRow> {
        self.rows.get(index).copied()
    }

    /// How deep row `index` is: 0 at a block's top, 1 more under each
    /// folder (and under a group's header).
    pub fn depth(&self, index: usize) -> usize {
        self.depths.get(index).copied().unwrap_or(0)
    }

    /// Every folder of the list, those inside closed folders too.
    pub fn folders(&self) -> &[TreeFolder] {
        &self.folders
    }

    pub fn folder(&self, index: usize) -> Option<&TreeFolder> {
        self.folders.get(index)
    }

    /// The folder row of `path` in `block` (any folder of a compacted
    /// chain names its row).
    pub fn folder_at(&self, block: &TreeBlock, path: &str) -> Option<(usize, &TreeFolder)> {
        self.folders
            .iter()
            .enumerate()
            .find(|(_, f)| f.block == *block && f.chain.iter().any(|p| p == path))
    }

    /// The row showing `item` (none while its folder or group is closed).
    pub fn row_of_item(&self, item: usize) -> Option<usize> {
        self.rows.iter().position(|r| *r == TreeRow::Item(item))
    }

    /// The row standing for `item`: its own, or while closed folders hold
    /// it, the row of the outermost one (the one the list shows). None
    /// while a closed group hides it.
    pub fn shown_row_of_item(&self, item: usize) -> Option<usize> {
        self.row_of_item(item).or_else(|| {
            // Folders are kept outermost first.
            self.folders
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.open && f.items.contains(&item))
                .find_map(|(index, _)| self.rows.iter().position(|r| *r == TreeRow::Folder(index)))
        })
    }

    /// The row of group `group`'s header.
    pub fn row_of_group(&self, group: usize) -> Option<usize> {
        self.rows.iter().position(|r| *r == TreeRow::Group(group))
    }

    /// The row of the folder `path` in `block` (none inside a closed one).
    pub fn row_of_folder(&self, block: &TreeBlock, path: &str) -> Option<usize> {
        let (index, _) = self.folder_at(block, path)?;
        self.rows.iter().position(|r| *r == TreeRow::Folder(index))
    }

    /// The items of `rows`: a folder's files, a group's (from `folded`),
    /// in row order, each once.
    pub fn row_items(&self, rows: &[usize], folded: &FoldedRows) -> Vec<usize> {
        let mut sorted = rows.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for row in sorted {
            let single: [usize; 1];
            let items: &[usize] = match self.row(row) {
                Some(TreeRow::Item(i)) => {
                    single = [i];
                    &single
                }
                Some(TreeRow::Folder(f)) => &self.folders[f].items,
                Some(TreeRow::Group(g)) => folded.group(g).map_or(&[], |g| &g.items),
                None => &[],
            };
            for &item in items {
                if seen.insert(item) {
                    out.push(item);
                }
            }
        }
        out
    }

    /// The items and group headers in the tree's order with every folder
    /// open (closed groups' items left out): the order of All files' cards.
    pub fn ordered_entries(&self) -> &[ListRow] {
        &self.entries
    }

    /// The closed folders holding `item`, shallowest first.
    pub fn closed_folders_of(&self, item: usize) -> Vec<&TreeFolder> {
        self.folders
            .iter()
            .filter(|f| !f.open && f.items.contains(&item))
            .collect()
    }
}

/// The folders closed by hand in one list, by block and folder path. While
/// a filter text is set, closings go to a set of their own, dropped when
/// the text changes; the ones from before come back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClosedFolders {
    saved: HashSet<(TreeBlock, String)>,
    filtering: Option<HashSet<(TreeBlock, String)>>,
}

impl ClosedFolders {
    fn active(&self) -> &HashSet<(TreeBlock, String)> {
        self.filtering.as_ref().unwrap_or(&self.saved)
    }

    fn active_mut(&mut self) -> &mut HashSet<(TreeBlock, String)> {
        self.filtering.as_mut().unwrap_or(&mut self.saved)
    }

    /// Whether a folder row showing `chain` in `block` is closed: any folder
    /// of the chain closed closes it.
    pub fn is_closed(&self, block: &TreeBlock, chain: &[String]) -> bool {
        let set = self.active();
        !set.is_empty()
            && chain
                .iter()
                .any(|p| set.contains(&(block.clone(), p.clone())))
    }

    /// Opens or closes the row showing `chain`: opening opens every folder
    /// of the chain, closing closes its deepest. Whether that changed it.
    pub fn set(&mut self, block: &TreeBlock, chain: &[String], open: bool) -> bool {
        let was_closed = self.is_closed(block, chain);
        let set = self.active_mut();
        if open {
            for path in chain {
                set.remove(&(block.clone(), path.clone()));
            }
        } else if let Some(path) = chain.last() {
            set.insert((block.clone(), path.clone()));
        }
        was_closed != self.is_closed(block, chain)
    }

    /// Opens or closes every folder of `folders` (Expand all, Collapse
    /// all); whether any changed.
    pub fn set_all<'a>(
        &mut self,
        folders: impl IntoIterator<Item = &'a TreeFolder>,
        open: bool,
    ) -> bool {
        let mut changed = false;
        for folder in folders {
            changed |= self.set(&folder.block, &folder.chain, open);
        }
        changed
    }

    /// The list's filter text changed: closings made under the old text
    /// are dropped; with text set (`active`), every folder starts open.
    pub fn filter_changed(&mut self, active: bool) {
        self.filtering = active.then(HashSet::new);
    }

    /// Whether a filter text is set.
    pub fn is_filtering(&self) -> bool {
        self.filtering.is_some()
    }
}

/// Which lists show as a tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeModes {
    pub changes: bool,
    pub commit: bool,
    pub compare: bool,
    pub shelf: bool,
}

impl TreeModes {
    pub fn get(&self, list: TreeList) -> bool {
        match list {
            TreeList::Changes => self.changes,
            TreeList::Commit => self.commit,
            TreeList::Compare => self.compare,
            TreeList::Shelf => self.shelf,
        }
    }

    /// Sets `list`'s mode; whether it changed.
    pub fn set(&mut self, list: TreeList, on: bool) -> bool {
        let mode = match list {
            TreeList::Changes => &mut self.changes,
            TreeList::Commit => &mut self.commit,
            TreeList::Compare => &mut self.compare,
            TreeList::Shelf => &mut self.shelf,
        };
        let changed = *mode != on;
        *mode = on;
        changed
    }
}

/// The folders closed in each list of a repository, for the session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeClosed {
    pub changes: ClosedFolders,
    pub commit: ClosedFolders,
    pub compare: ClosedFolders,
    pub shelf: ClosedFolders,
}

impl TreeClosed {
    pub fn of(&self, list: TreeList) -> &ClosedFolders {
        match list {
            TreeList::Changes => &self.changes,
            TreeList::Commit => &self.commit,
            TreeList::Compare => &self.compare,
            TreeList::Shelf => &self.shelf,
        }
    }

    pub fn of_mut(&mut self, list: TreeList) -> &mut ClosedFolders {
        match list {
            TreeList::Changes => &mut self.changes,
            TreeList::Commit => &mut self.commit,
            TreeList::Compare => &mut self.compare,
            TreeList::Shelf => &mut self.shelf,
        }
    }
}

/// Sorts names A–Z ignoring case; byte order breaks ties.
fn by_name(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

#[derive(Default)]
struct Node {
    folders: Vec<(String, Node)>,
    index: HashMap<String, usize>,
    files: Vec<(String, usize)>,
}

impl Node {
    fn folder(&mut self, name: &str) -> &mut Node {
        let at = match self.index.get(name) {
            Some(&at) => at,
            None => {
                self.folders.push((name.to_owned(), Node::default()));
                self.index.insert(name.to_owned(), self.folders.len() - 1);
                self.folders.len() - 1
            }
        };
        &mut self.folders[at].1
    }

    fn sort(&mut self) {
        self.folders.sort_by(|a, b| by_name(&a.0, &b.0));
        self.index.clear();
        self.files
            .sort_by(|a, b| by_name(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, child) in &mut self.folders {
            child.sort();
        }
    }
}

struct Builder<'b, 'a, F: Fn(usize) -> Option<&'a Path>> {
    out: &'b mut FileTree,
    closed: &'b ClosedFolders,
    path_of: &'b F,
}

impl<'a, F: Fn(usize) -> Option<&'a Path>> Builder<'_, 'a, F> {
    /// Adds the tree of `items` (one block) at `depth`.
    fn block(&mut self, block: TreeBlock, items: &[usize], depth: usize) {
        if items.is_empty() {
            return;
        }
        let mut root = Node::default();
        for &item in items {
            let path = (self.path_of)(item).map(slash_path).unwrap_or_default();
            let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            let name = parts.pop().unwrap_or_default().to_owned();
            let mut node = &mut root;
            for part in parts {
                node = node.folder(part);
            }
            node.files.push((name, item));
        }
        root.sort();
        self.node(&block, &root, "", depth, true);
    }

    /// Emits `node`'s contents under the folder `parent` (`""` at the
    /// root); returns its items in order.
    fn node(
        &mut self,
        block: &TreeBlock,
        node: &Node,
        parent: &str,
        depth: usize,
        shown: bool,
    ) -> Vec<usize> {
        let mut items = Vec::new();
        for (name, child) in &node.folders {
            let mut path = join(parent, name);
            let mut chain = vec![path.clone()];
            let mut names = vec![name.as_str()];
            let mut inner = child;
            while inner.files.is_empty() && inner.folders.len() == 1 {
                let (next_name, next) = &inner.folders[0];
                path = join(&path, next_name);
                chain.push(path.clone());
                names.push(next_name);
                inner = next;
            }
            let open = !self.closed.is_closed(block, &chain);
            let index = self.out.folders.len();
            self.out.folders.push(TreeFolder {
                block: block.clone(),
                path: path.clone(),
                chain,
                name: names.join("/"),
                depth,
                open,
                items: Vec::new(),
            });
            if shown {
                self.out.push(TreeRow::Folder(index), depth);
            }
            let under = self.node(block, inner, &path, depth + 1, shown && open);
            items.extend_from_slice(&under);
            self.out.folders[index].items = under;
        }
        for &(_, item) in &node.files {
            if shown {
                self.out.push(TreeRow::Item(item), depth);
            }
            self.out.entries.push(ListRow::Item(item));
            items.push(item);
        }
        items
    }
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn slash_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if std::path::MAIN_SEPARATOR == '/' {
        text.into_owned()
    } else {
        text.replace(std::path::MAIN_SEPARATOR, "/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folded::{FoldGroup, FoldRules};
    use std::path::PathBuf;

    /// A tree over `paths` (items are their indices), no blocks.
    fn build_tree(paths: &[&str], closed: &ClosedFolders) -> FileTree {
        let folded = FoldedRows::plain(0..paths.len());
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        FileTree::build(
            &folded,
            |i| paths.get(i).map(PathBuf::as_path),
            closed,
            true,
        )
    }

    /// Each row as `depth + text`: folders `name/ (count)` or `name/ +`
    /// when closed, files by path, groups `[g<index>]`.
    fn lines(tree: &FileTree, paths: &[&str]) -> Vec<String> {
        (0..tree.len())
            .map(|r| {
                let text = match tree.row(r).unwrap() {
                    TreeRow::Item(i) => paths[i].to_owned(),
                    TreeRow::Group(g) => format!("[g{g}]"),
                    TreeRow::Folder(f) => {
                        let f = tree.folder(f).unwrap();
                        let mark = if f.open { "" } else { " +" };
                        format!("{}/ ({}){mark}", f.name, f.items.len())
                    }
                };
                format!("{}{text}", "  ".repeat(tree.depth(r)))
            })
            .collect()
    }

    #[test]
    fn folders_nest_before_files_sorted_ignoring_case() {
        let paths = [
            "readme.md",
            "src/main.rs",
            "src/Lib.rs",
            "src/ui/view.rs",
            "Build.rs",
            "docs/a.md",
            "src/b/x.rs",
            "src/B/y.rs",
        ];
        let tree = build_tree(&paths, &ClosedFolders::default());
        assert_eq!(
            lines(&tree, &paths),
            [
                "docs/ (1)",
                "  docs/a.md",
                "src/ (5)",
                "  B/ (1)",
                "    src/B/y.rs",
                "  b/ (1)",
                "    src/b/x.rs",
                "  ui/ (1)",
                "    src/ui/view.rs",
                "  src/Lib.rs",
                "  src/main.rs",
                "Build.rs",
                "readme.md",
            ]
        );
        let (_, src) = tree.folder_at(&TreeBlock::Files, "src").unwrap();
        assert_eq!(src.items, [7, 6, 3, 2, 1]);
        assert_eq!(src.depth, 0);
        assert!(tree.is_tree());
    }

    #[test]
    fn chains_of_single_folders_compact_into_one_row() {
        let paths = [
            "rust/crates/core/src/a.rs",
            "rust/crates/core/src/b.rs",
            "rust/crates/cli/main.rs",
        ];
        let tree = build_tree(&paths, &ClosedFolders::default());
        assert_eq!(
            lines(&tree, &paths),
            [
                "rust/crates/ (3)",
                "  cli/ (1)",
                "    rust/crates/cli/main.rs",
                "  core/src/ (2)",
                "    rust/crates/core/src/a.rs",
                "    rust/crates/core/src/b.rs",
            ]
        );
        let (_, core) = tree
            .folder_at(&TreeBlock::Files, "rust/crates/core")
            .unwrap();
        assert_eq!(core.path, "rust/crates/core/src");
        assert_eq!(core.chain, ["rust/crates/core", "rust/crates/core/src"]);

        // A file beside the chain splits it.
        let split = ["rust/crates/core/src/a.rs", "rust/Cargo.toml", "top.txt"];
        assert_eq!(
            lines(&tree_of(&split), &split),
            [
                "rust/ (2)",
                "  crates/core/src/ (1)",
                "    rust/crates/core/src/a.rs",
                "  rust/Cargo.toml",
                "top.txt",
            ]
        );
    }

    fn tree_of(paths: &[&str]) -> FileTree {
        build_tree(paths, &ClosedFolders::default())
    }

    #[test]
    fn a_file_in_closed_folders_is_shown_by_the_outermost() {
        let paths = ["src/a.rs", "src/ui/w/b.rs", "src/ui/c.rs", "z.txt"];
        let mut closed = ClosedFolders::default();
        let chain = |p: &str| vec![p.to_owned()];
        closed.set(&TreeBlock::Files, &chain("src/ui/w"), false);
        let tree = build_tree(&paths, &closed);
        let ui = tree.row_of_folder(&TreeBlock::Files, "src/ui").unwrap();
        let w = tree.row_of_folder(&TreeBlock::Files, "src/ui/w").unwrap();
        assert_eq!(tree.shown_row_of_item(1), Some(w));
        assert_eq!(tree.shown_row_of_item(2), tree.row_of_item(2));
        closed.set(&TreeBlock::Files, &chain("src/ui"), false);
        let tree = build_tree(&paths, &closed);
        assert_eq!(tree.row_of_folder(&TreeBlock::Files, "src/ui"), Some(ui));
        assert_eq!(tree.shown_row_of_item(1), Some(ui));
        assert_eq!(tree.shown_row_of_item(2), Some(ui));
        assert_eq!(tree.shown_row_of_item(3), tree.row_of_item(3));
    }

    #[test]
    fn closing_a_folder_hides_what_it_holds_and_keeps_its_count() {
        let paths = ["src/a.rs", "src/ui/b.rs", "src/ui/c.rs", "z.txt"];
        let mut closed = ClosedFolders::default();
        let ui = vec!["src/ui".to_owned()];
        assert!(closed.set(&TreeBlock::Files, &ui, false));
        assert!(!closed.set(&TreeBlock::Files, &ui, false));
        let tree = build_tree(&paths, &closed);
        assert_eq!(
            lines(&tree, &paths),
            ["src/ (3)", "  ui/ (2) +", "  src/a.rs", "z.txt"]
        );
        assert_eq!(tree.row_of_item(1), None);
        assert_eq!(tree.row_of_item(0), Some(2));
        assert_eq!(tree.row_of_folder(&TreeBlock::Files, "src/ui"), Some(1));
        assert_eq!(
            tree.closed_folders_of(2)
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            ["src/ui"]
        );
        // Every item stays in the tree's order, closed folders or not.
        assert_eq!(
            tree.ordered_entries(),
            [
                ListRow::Item(1),
                ListRow::Item(2),
                ListRow::Item(0),
                ListRow::Item(3)
            ]
        );

        let src = vec!["src".to_owned()];
        closed.set(&TreeBlock::Files, &src, false);
        let tree2 = build_tree(&paths, &closed);
        assert_eq!(lines(&tree2, &paths), ["src/ (3) +", "z.txt"]);
        // The folder inside a closed one is still known, closed or not.
        assert!(tree2.folder_at(&TreeBlock::Files, "src/ui").is_some());
        assert_eq!(tree2.row_of_folder(&TreeBlock::Files, "src/ui"), None);
    }

    #[test]
    fn a_chain_closes_through_any_of_its_folders_and_opens_whole() {
        let mut closed = ClosedFolders::default();
        // Closed while it was a row of its own…
        closed.set(&TreeBlock::Files, &["a".to_owned()], false);
        let paths = ["a/b/c/x.rs"];
        let tree = build_tree(&paths, &closed);
        // …it closes the chain it joined.
        assert_eq!(lines(&tree, &paths), ["a/b/c/ (1) +"]);
        let chain = tree.folders()[0].chain.clone();
        assert!(closed.set(&TreeBlock::Files, &chain, true));
        assert!(!closed.is_closed(&TreeBlock::Files, &["a".to_owned()]));
        closed.set(&TreeBlock::Files, &chain, false);
        assert!(closed.is_closed(&TreeBlock::Files, &["a/b/c".to_owned()]));
        assert!(!closed.is_closed(&TreeBlock::Files, &["a".to_owned()]));
    }

    fn rules() -> FoldRules {
        FoldRules::new(&[FoldGroup::new("Lockfiles", &["*.lock"])], &[], &[])
    }

    /// Changes-like rows: item 0 a conflict, 1..=4 the body, 5 ignored.
    fn blocks(
        open_group: bool,
        closed: &ClosedFolders,
    ) -> (FileTree, FoldedRows, Vec<&'static str>) {
        let paths = vec![
            "src/conflict.rs",
            "src/a.rs",
            "web/yarn.lock",
            "src/sub/Cargo.lock",
            "src/b.rs",
            "src/build.log",
        ];
        let body = (1..=4).map(|i| (i, Path::new(paths[i])));
        let open: HashSet<String> = if open_group {
            ["Lockfiles".to_owned()].into()
        } else {
            HashSet::new()
        };
        let folded = FoldedRows::build(&[0], body, &[5], &rules(), &open, false);
        let owned: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let tree = FileTree::build(
            &folded,
            |i| owned.get(i).map(PathBuf::as_path),
            closed,
            true,
        );
        (tree, folded, paths)
    }

    #[test]
    fn each_block_is_its_own_tree() {
        let (tree, folded, paths) = blocks(true, &ClosedFolders::default());
        assert_eq!(
            lines(&tree, &paths),
            [
                "src/ (1)",
                "  src/conflict.rs",
                "src/ (2)",
                "  src/a.rs",
                "  src/b.rs",
                "[g0]",
                "  src/sub/ (1)",
                "    src/sub/Cargo.lock",
                "  web/ (1)",
                "    web/yarn.lock",
                "src/ (1)",
                "  src/build.log",
            ]
        );
        let ids: Vec<String> = tree.folders().iter().map(|f| f.block.id()).collect();
        assert_eq!(
            ids,
            [
                "conflicts",
                "files",
                "group:Lockfiles",
                "group:Lockfiles",
                "ignored"
            ]
        );
        assert_eq!(tree.row_of_group(0), Some(5));
        // A group's header gives its files; a folder its own.
        assert_eq!(tree.row_items(&[5, 2, 3], &folded), [1, 4, 2, 3]);
        assert_eq!(tree.row_items(&[10, 0, 1], &folded), [0, 5]);

        // Closing src among the files leaves the other blocks' src open.
        let mut closed = ClosedFolders::default();
        closed.set(&TreeBlock::Files, &["src".to_owned()], false);
        let (tree, _, paths) = blocks(true, &closed);
        assert_eq!(
            lines(&tree, &paths)[..4],
            ["src/ (1)", "  src/conflict.rs", "src/ (2) +", "[g0]"]
        );
        assert_eq!(*lines(&tree, &paths).last().unwrap(), "  src/build.log");
    }

    #[test]
    fn a_closed_group_shows_its_header_only() {
        let (tree, _, paths) = blocks(false, &ClosedFolders::default());
        assert_eq!(
            lines(&tree, &paths),
            [
                "src/ (1)",
                "  src/conflict.rs",
                "src/ (2)",
                "  src/a.rs",
                "  src/b.rs",
                "[g0]",
                "src/ (1)",
                "  src/build.log",
            ]
        );
        // A closed group hides its cards too.
        assert_eq!(
            tree.ordered_entries(),
            [
                ListRow::Item(0),
                ListRow::Item(1),
                ListRow::Item(4),
                ListRow::Group(0),
                ListRow::Item(5)
            ]
        );
        assert!(tree
            .folders()
            .iter()
            .all(|f| f.block != TreeBlock::Group("Lockfiles".into())));
    }

    #[test]
    fn flat_mode_mirrors_the_folded_rows() {
        for open in [false, true] {
            let (_, folded, paths) = blocks(open, &ClosedFolders::default());
            let owned: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            let flat = FileTree::build(
                &folded,
                |i| owned.get(i).map(PathBuf::as_path),
                &ClosedFolders::default(),
                false,
            );
            assert!(!flat.is_tree());
            assert_eq!(flat.len(), folded.len());
            for (r, row) in folded.rows().iter().enumerate() {
                let expected = match *row {
                    ListRow::Item(i) => TreeRow::Item(i),
                    ListRow::Group(g) => TreeRow::Group(g),
                };
                assert_eq!(flat.row(r), Some(expected));
                assert_eq!(flat.depth(r), 0);
            }
            assert_eq!(flat.ordered_entries(), folded.rows());
            assert!(flat.folders().is_empty());
        }
    }

    #[test]
    fn a_filter_opens_every_folder_and_its_closings_are_temporary() {
        let paths = ["src/a.rs", "src/ui/b.rs", "lib/c.rs"];
        let mut closed = ClosedFolders::default();
        let src = vec!["src".to_owned()];
        closed.set(&TreeBlock::Files, &src, false);

        closed.filter_changed(true);
        assert!(closed.is_filtering());
        let filtered = build_tree(&paths, &closed);
        assert!(filtered.folders().iter().all(|f| f.open));
        // Closing during the filter…
        closed.set(&TreeBlock::Files, &["lib".to_owned()], false);
        assert_eq!(
            lines(&build_tree(&paths, &closed), &paths)[..2],
            ["lib/ (1) +", "src/ (2)"]
        );
        // …lasts until the text changes…
        closed.filter_changed(true);
        assert!(build_tree(&paths, &closed).folders().iter().all(|f| f.open));
        // …and clearing it brings back the folders closed before.
        closed.set(&TreeBlock::Files, &["lib".to_owned()], false);
        closed.filter_changed(false);
        let after = build_tree(&paths, &closed);
        assert_eq!(
            lines(&after, &paths),
            ["lib/ (1)", "  lib/c.rs", "src/ (2) +"]
        );
    }

    #[test]
    fn collapse_and_expand_all_act_on_the_folders_shown_now() {
        let paths = ["src/a.rs", "src/ui/b.rs", "lib/c.rs"];
        let mut closed = ClosedFolders::default();
        let t = build_tree(&paths, &closed);
        assert!(closed.set_all(t.folders(), false));
        let collapsed = build_tree(&paths, &closed);
        assert_eq!(lines(&collapsed, &paths), ["lib/ (1) +", "src/ (2) +"]);
        assert!(collapsed.folders().iter().all(|f| !f.open));
        // A folder first seen later starts open.
        let more = ["src/a.rs", "docs/x.md"];
        assert_eq!(lines(&build_tree(&more, &closed), &more)[0], "docs/ (1)");
        assert!(closed.set_all(collapsed.folders(), true));
        assert!(build_tree(&paths, &closed).folders().iter().all(|f| f.open));
        assert!(!closed.set_all(collapsed.folders(), true));
    }

    #[test]
    fn a_rename_across_folders_sits_under_its_new_folder() {
        // Items carry the new path; the old one is only shown on the row.
        let paths = ["new/place/file.rs", "old/other.rs"];
        let tree = tree_of(&paths);
        assert_eq!(
            lines(&tree, &paths),
            [
                "new/place/ (1)",
                "  new/place/file.rs",
                "old/ (1)",
                "  old/other.rs"
            ]
        );
        assert!(tree.folder_at(&TreeBlock::Files, "old/place").is_none());
    }

    #[test]
    fn ids_round_trip() {
        for list in TreeList::ALL {
            assert_eq!(TreeList::parse(list.id()), Some(list));
        }
        for block in [
            TreeBlock::Conflicts,
            TreeBlock::Files,
            TreeBlock::Group("Lock: files".into()),
            TreeBlock::Ignored,
        ] {
            assert_eq!(TreeBlock::parse(&block.id()), Some(block));
        }
        let mut modes = TreeModes::default();
        assert!(modes.set(TreeList::Shelf, true));
        assert!(!modes.set(TreeList::Shelf, true));
        assert!(modes.get(TreeList::Shelf) && !modes.get(TreeList::Changes));
    }

    #[test]
    fn backslash_paths_nest_on_windows() {
        let path = PathBuf::from("a").join("b.rs");
        let folded = FoldedRows::plain([0]);
        let tree = FileTree::build(
            &folded,
            |_| Some(path.as_path()),
            &ClosedFolders::default(),
            true,
        );
        assert_eq!(tree.folders()[0].path, "a");
    }
}
