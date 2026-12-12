//! File lists as a folder tree in the runtime (see [`crate::file_tree`]):
//! which lists show as a tree (saved in the config), the folders closed in
//! each list of a repository for the session, and each list's
//! [`FileTree`]: Changes' in its [`ChangeList`], Compare's in its
//! [`CompareState`], the loaded commit's and each loaded shelf's here.

use super::*;
use crate::file_tree::{ClosedFolders, FileTree, TreeBlock, TreeList};
use crate::folded::FoldedRows;

impl RepoState {
    /// The rows of `list` (for a shelf, of shelf `shelf`'s files), if it
    /// has any yet.
    pub fn file_tree(&self, list: TreeList, shelf: Option<&str>) -> Option<&FileTree> {
        match list {
            TreeList::Changes => Some(self.changes.tree()),
            TreeList::Commit => Some(&self.commit_tree),
            TreeList::Compare => self.compare.as_ref().map(CompareState::tree),
            TreeList::Shelf => self.shelf_trees.get(shelf?),
        }
    }

    /// The folded rows `list`'s tree is built on (shelves have no groups).
    pub fn folded_rows(&self, list: TreeList) -> Option<&FoldedRows> {
        match list {
            TreeList::Changes => Some(self.changes.rows()),
            TreeList::Commit => Some(&self.commit_rows),
            TreeList::Compare => self.compare.as_ref().map(CompareState::rows),
            TreeList::Shelf => None,
        }
    }

    /// The loaded commit's files as rows (a tree in tree mode).
    pub fn commit_tree(&self) -> &FileTree {
        &self.commit_tree
    }

    /// Shelf `oid`'s files as rows, once loaded.
    pub fn shelf_tree(&self, oid: &str) -> Option<&FileTree> {
        self.shelf_trees.get(oid)
    }

    /// Whether `list` shows as a tree here.
    pub fn tree_mode(&self, list: TreeList) -> bool {
        self.tree_modes.get(list)
    }

    /// The item of `list` showing `path` (an index into the list's own
    /// files), whether its row is shown or not.
    pub fn tree_item_of(&self, list: TreeList, shelf: Option<&str>, path: &Path) -> Option<usize> {
        match list {
            TreeList::Changes => {
                let status = self.changes_status()?;
                self.changes
                    .indices()
                    .iter()
                    .copied()
                    .find(|&i| status.changes[i].path == path)
            }
            TreeList::Commit => self.commit()?.files.iter().position(|f| f.path == path),
            TreeList::Compare => self.compare.as_ref()?.shown_index(path),
            TreeList::Shelf => self
                .shelf_files(shelf?)?
                .iter()
                .position(|f| f.path == path),
        }
    }

    /// The path of `list`'s item `item`.
    pub fn tree_item_path(
        &self,
        list: TreeList,
        shelf: Option<&str>,
        item: usize,
    ) -> Option<&Path> {
        match list {
            TreeList::Changes => Some(self.changes_status()?.changes.get(item)?.path.as_path()),
            TreeList::Commit => Some(self.commit()?.files.get(item)?.path.as_path()),
            TreeList::Compare => Some(self.compare.as_ref()?.shown_file(item)?.path.as_path()),
            TreeList::Shelf => Some(self.shelf_files(shelf?)?.get(item)?.path.as_path()),
        }
    }

    /// Changes' tree, on rows just folded (from `rebuild_changes`).
    pub(super) fn build_changes_tree(&self, status: &RepoStatus, changes: &mut ChangeList) {
        let tree = FileTree::build(
            changes.rows(),
            |i| status.changes.get(i).map(|c| c.path.as_path()),
            &self.tree_closed.changes,
            self.tree_modes.changes,
        );
        changes.set_tree(tree);
    }

    pub(super) fn rebuild_commit_tree(&mut self) {
        self.commit_tree = match &self.commit {
            Some(commit) => FileTree::build(
                &self.commit_rows,
                |i| commit.files.get(i).map(|f| f.path.as_path()),
                &self.tree_closed.commit,
                self.tree_modes.commit,
            ),
            None => FileTree::default(),
        };
    }

    /// Builds shelf `oid`'s rows (when its files arrive), dropping those of
    /// shelves no longer loaded.
    pub(super) fn rebuild_shelf_tree(&mut self, oid: &str) {
        let files = &self.shelf_files;
        self.shelf_trees.retain(|oid, _| files.contains_key(oid));
        let Some(files) = self.shelf_files.get(oid) else {
            return;
        };
        let tree = FileTree::build(
            &FoldedRows::plain(0..files.len()),
            |i| files.get(i).map(|f| f.path.as_path()),
            &self.tree_closed.shelf,
            self.tree_modes.shelf,
        );
        self.shelf_trees.insert(oid.to_owned(), tree);
    }

    fn sync_compare_tree(&mut self) {
        let (on, closed) = (self.tree_modes.compare, self.tree_closed.compare.clone());
        if let Some(compare) = self.compare.as_mut() {
            compare.set_tree(on, closed);
        }
    }

    /// Rebuilds `list`'s rows after its mode or its closed folders changed.
    fn rebuild_tree(&mut self, list: TreeList) {
        match list {
            TreeList::Changes => self.rebuild_changes(),
            TreeList::Commit => self.rebuild_commit_tree(),
            TreeList::Compare => self.sync_compare_tree(),
            TreeList::Shelf => {
                let oids: Vec<String> = self.shelf_files.keys().cloned().collect();
                for oid in oids {
                    self.rebuild_shelf_tree(&oid);
                }
            }
        }
    }

    /// Changes' filter text changes from `old` to `new`: closings made
    /// under the old text are dropped.
    pub(super) fn change_filter_text(&mut self, old: &str, new: &str) {
        if old.trim() != new.trim() {
            self.tree_closed
                .changes
                .filter_changed(!new.trim().is_empty());
        }
    }

    /// Compare's filter text changed (or a comparison opened with none).
    pub(super) fn compare_filter_text(&mut self, text: &str) {
        self.tree_closed
            .compare
            .filter_changed(!text.trim().is_empty());
        self.sync_compare_tree();
    }
}

impl CompareState {
    /// The file list's rows (a tree in tree mode).
    pub fn tree(&self) -> &FileTree {
        &self.tree
    }

    pub(super) fn set_tree(&mut self, on: bool, closed: ClosedFolders) {
        self.tree_on = on;
        self.tree_closed = closed;
        self.build_tree();
    }

    pub(super) fn build_tree(&mut self) {
        let tree = match self.shown_comparison() {
            Some(_) => FileTree::build(
                self.rows(),
                |i| self.shown_file(i).map(|f| f.path.as_path()),
                &self.tree_closed,
                self.tree_on,
            ),
            None => FileTree::default(),
        };
        self.tree = tree;
    }
}

impl Runtime {
    /// Whether `list` shows as a folder tree (saved in the config).
    pub fn list_tree(&self, list: TreeList) -> bool {
        self.config.file_tree.get(list)
    }

    /// Shows `list` as a folder tree or a flat list in every repository and
    /// saves it; each open repository rebuilds that list, reports
    /// [`RuntimeEvent::FileTreeChanged`] and orders its All files cards
    /// again.
    pub fn set_list_tree(&mut self, list: TreeList, on: bool) -> Result<(), ConfigError> {
        if !self.config.file_tree.set(list, on) {
            return Ok(());
        }
        for (key, state) in &mut self.repos {
            state.tree_modes.set(list, on);
            state.rebuild_tree(list);
            self.pending.push(RuntimeEvent::FileTreeChanged {
                repo: key.clone(),
                list,
            });
            // All files' cards follow the list's order.
            if list != TreeList::Changes {
                refresh_streams(
                    &self.scheduler,
                    &self.config,
                    state,
                    &mut self.diff_generation,
                    &mut self.pending,
                );
            }
        }
        self.save_config()
    }

    /// Opens or closes the folder `path` of `block` in `list` (for a shelf,
    /// as shelf `shelf` shows it) for the session; whether its rows changed.
    pub fn set_tree_folder_open(
        &mut self,
        key: &Path,
        list: TreeList,
        shelf: Option<&str>,
        block: &TreeBlock,
        path: &str,
        open: bool,
    ) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        let chain = state
            .file_tree(list, shelf)
            .and_then(|t| t.folder_at(block, path))
            .map_or_else(|| vec![path.to_owned()], |(_, f)| f.chain.clone());
        if !state.tree_closed.of_mut(list).set(block, &chain, open) {
            return false;
        }
        state.rebuild_tree(list);
        true
    }

    /// Opens or closes every folder `list` shows now (Expand all, Collapse
    /// all); whether its rows changed.
    pub fn set_tree_folders_open(
        &mut self,
        key: &Path,
        list: TreeList,
        shelf: Option<&str>,
        open: bool,
    ) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        let folders: Vec<_> = match state.file_tree(list, shelf) {
            Some(tree) => tree.folders().to_vec(),
            None => return false,
        };
        if !state.tree_closed.of_mut(list).set_all(&folders, open) {
            return false;
        }
        state.rebuild_tree(list);
        true
    }

    /// Opens the closed folders holding `path` in `list`, so its row
    /// shows; whether the rows changed.
    pub fn reveal_tree_path(
        &mut self,
        key: &Path,
        list: TreeList,
        shelf: Option<&str>,
        path: &Path,
    ) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        let Some(item) = state.tree_item_of(list, shelf, path) else {
            return false;
        };
        let folders: Vec<_> = match state.file_tree(list, shelf) {
            Some(tree) => tree.closed_folders_of(item).into_iter().cloned().collect(),
            None => return false,
        };
        if !state.tree_closed.of_mut(list).set_all(&folders, true) {
            return false;
        }
        state.rebuild_tree(list);
        true
    }
}
