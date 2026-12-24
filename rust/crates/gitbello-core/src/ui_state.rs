//! Per-repository UI state, such as panel widths (ARCHITECTURE §3.8): a TOML file in
//! the app's data dir with one table per repository, keyed by its normalised
//! path. Nothing is ever written into the repository.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::commit_groups::SavedGroups;
use crate::config::ConfigError;
use crate::runtime::normalize;

/// File name inside the data dir.
pub const FILE_NAME: &str = "repos.toml";

/// The table of app-wide lists (no repository path looks like it).
const APP_TABLE: &str = "*";

/// The key of a worktree's saved views inside its table.
const VIEWS_KEY: &str = "views";
/// The key of a worktree's commit groups inside its table.
const GROUPS_KEY: &str = "commit_groups";
/// The key of the open views' ids inside [`VIEWS_KEY`].
const OPEN_KEY: &str = "open";

/// A worktree's views as they were left: which views opened on demand are
/// open, and what each view that keeps content showed (its request and the
/// selection in it), as text values by name. The app reads the values; the
/// core only keeps them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedViews {
    /// Ids of the views open on demand, in no particular order.
    pub open: Vec<String>,
    /// Per view id, its values (empty views are left out).
    pub views: BTreeMap<String, BTreeMap<String, String>>,
}

impl SavedViews {
    fn from_table(table: &Table) -> Self {
        let mut saved = Self::default();
        for (name, value) in table {
            match value {
                Value::Array(items) if name == OPEN_KEY => {
                    saved.open = items
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect();
                }
                Value::Table(values) => {
                    let values: BTreeMap<String, String> = values
                        .iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                        .collect();
                    if !values.is_empty() {
                        saved.views.insert(name.clone(), values);
                    }
                }
                _ => {}
            }
        }
        saved
    }

    fn to_table(&self) -> Table {
        let mut table = Table::new();
        let open = self.open.iter().cloned().map(Value::String).collect();
        table.insert(OPEN_KEY.to_owned(), Value::Array(open));
        for (id, values) in &self.views {
            if id == OPEN_KEY || values.is_empty() {
                continue;
            }
            let values: Table = values
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect();
            table.insert(id.clone(), Value::Table(values));
        }
        table
    }
}

#[derive(Debug, Default, Clone)]
pub struct UiState {
    /// `None` keeps the state in memory only.
    path: Option<PathBuf>,
    repos: BTreeMap<String, BTreeMap<String, i64>>,
    /// Lists of strings per repository (Compare's recent comparisons).
    lists: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// The views each worktree was left with.
    views: BTreeMap<String, SavedViews>,
    /// The commit groups planned in each worktree (two or more).
    groups: BTreeMap<String, SavedGroups>,
}

impl UiState {
    /// Loads `path`; a missing or unreadable file gives an empty state (it is
    /// only a convenience, so a broken file is replaced on the next save).
    pub fn load(path: Option<PathBuf>) -> Self {
        let table = path
            .as_deref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|text| text.parse::<Table>().ok())
            .unwrap_or_default();
        let mut repos = BTreeMap::new();
        let mut lists = BTreeMap::new();
        let mut views = BTreeMap::new();
        let mut groups = BTreeMap::new();
        for (repo, values) in table {
            let Value::Table(values) = values else {
                continue;
            };
            let mut numbers = BTreeMap::new();
            let mut strings = BTreeMap::new();
            for (name, value) in values {
                match value {
                    Value::Integer(n) => {
                        numbers.insert(name, n);
                    }
                    Value::Array(items) => {
                        let items: Vec<String> = items
                            .into_iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect();
                        strings.insert(name, items);
                    }
                    Value::Table(table) if name == VIEWS_KEY => {
                        views.insert(repo.clone(), SavedViews::from_table(&table));
                    }
                    Value::Table(table) if name == GROUPS_KEY => {
                        groups.insert(repo.clone(), SavedGroups::from_table(&table));
                    }
                    _ => {}
                }
            }
            if !numbers.is_empty() {
                repos.insert(repo.clone(), numbers);
            }
            if !strings.is_empty() {
                lists.insert(repo, strings);
            }
        }
        Self {
            path,
            repos,
            lists,
            views,
            groups,
        }
    }

    /// The commit groups saved for `worktree`.
    pub fn commit_groups(&self, worktree: &Path) -> Option<SavedGroups> {
        self.groups.get(&key(worktree)).cloned()
    }

    /// Saves the commit groups of `worktree`, or removes them (`None`: back
    /// to one group); nothing is written when they did not change.
    pub fn set_commit_groups(
        &mut self,
        worktree: &Path,
        groups: Option<SavedGroups>,
    ) -> Result<(), ConfigError> {
        let key = key(worktree);
        if self.groups.get(&key) == groups.as_ref() {
            return Ok(());
        }
        match groups {
            Some(groups) => self.groups.insert(key, groups),
            None => self.groups.remove(&key),
        };
        self.save()
    }

    /// The views `worktree` was left with, or `None` when nothing is saved
    /// for it (a worktree never opened, or one whose tab was closed).
    pub fn views(&self, worktree: &Path) -> Option<SavedViews> {
        self.views.get(&key(worktree)).cloned()
    }

    /// Saves the views `worktree` is left with; nothing is written when they
    /// did not change.
    pub fn set_views(&mut self, worktree: &Path, views: SavedViews) -> Result<(), ConfigError> {
        let key = key(worktree);
        if self.views.get(&key) == Some(&views) {
            return Ok(());
        }
        self.views.insert(key, views);
        self.save()
    }

    /// Puts back what `snapshot` (a clone taken earlier) held, saving only
    /// when something differs. Returns whether it did (smoke tests start
    /// from the state the run began with).
    pub fn restore(&mut self, snapshot: &UiState) -> Result<bool, ConfigError> {
        if self.repos == snapshot.repos
            && self.lists == snapshot.lists
            && self.views == snapshot.views
            && self.groups == snapshot.groups
        {
            return Ok(false);
        }
        self.repos = snapshot.repos.clone();
        self.lists = snapshot.lists.clone();
        self.views = snapshot.views.clone();
        self.groups = snapshot.groups.clone();
        self.save().map(|()| true)
    }

    /// Forgets the views saved for every worktree (tests start like a
    /// first launch).
    pub fn forget_all_views(&mut self) -> Result<(), ConfigError> {
        if self.views.is_empty() {
            return Ok(());
        }
        self.views.clear();
        self.save()
    }

    /// Forgets the views saved for `worktree` (its tab or chip closed).
    pub fn forget_views(&mut self, worktree: &Path) -> Result<(), ConfigError> {
        if self.views.remove(&key(worktree)).is_none() {
            return Ok(());
        }
        self.save()
    }

    /// The list `name` saved for `repo` (empty when none).
    pub fn list(&self, repo: &Path, name: &str) -> Vec<String> {
        self.lists
            .get(&key(repo))
            .and_then(|lists| lists.get(name))
            .cloned()
            .unwrap_or_default()
    }

    /// Sets the list `name` for `repo` and saves the file.
    pub fn set_list(
        &mut self,
        repo: &Path,
        name: &str,
        items: Vec<String>,
    ) -> Result<(), ConfigError> {
        self.lists
            .entry(key(repo))
            .or_default()
            .insert(name.to_owned(), items);
        self.save()
    }

    /// Removes the list `name` of `repo` and saves the file when it was there.
    pub fn remove_list(&mut self, repo: &Path, name: &str) -> Result<(), ConfigError> {
        let key = key(repo);
        let Some(lists) = self.lists.get_mut(&key) else {
            return Ok(());
        };
        if lists.remove(name).is_none() {
            return Ok(());
        }
        if lists.is_empty() {
            self.lists.remove(&key);
        }
        self.save()
    }

    /// The app-wide list `name` (such as the folder patches were last
    /// saved to), empty when none.
    pub fn app_list(&self, name: &str) -> Vec<String> {
        self.lists
            .get(APP_TABLE)
            .and_then(|lists| lists.get(name))
            .cloned()
            .unwrap_or_default()
    }

    /// Sets the app-wide list `name` and saves the file.
    pub fn set_app_list(&mut self, name: &str, items: Vec<String>) -> Result<(), ConfigError> {
        self.lists
            .entry(APP_TABLE.to_owned())
            .or_default()
            .insert(name.to_owned(), items);
        self.save()
    }

    /// The values saved for `repo` (empty when none).
    pub fn get(&self, repo: &Path) -> BTreeMap<String, i64> {
        self.repos.get(&key(repo)).cloned().unwrap_or_default()
    }

    /// Sets one value for `repo` and saves the file (atomically: a temporary
    /// file, then a rename); nothing is written when it is that already.
    pub fn set(&mut self, repo: &Path, name: &str, value: i64) -> Result<(), ConfigError> {
        let values = self.repos.entry(key(repo)).or_default();
        if values.insert(name.to_owned(), value) == Some(value) {
            return Ok(());
        }
        self.save()
    }

    /// Moves the values of `old` to `new` (a repository moved on disk) and
    /// saves; values already saved for `new` win.
    pub fn rename(&mut self, old: &Path, new: &Path) -> Result<(), ConfigError> {
        let values = self.repos.remove(&key(old));
        let lists = self.lists.remove(&key(old));
        let views = self.views.remove(&key(old));
        let groups = self.groups.remove(&key(old));
        if values.is_none() && lists.is_none() && views.is_none() && groups.is_none() {
            return Ok(());
        }
        if let Some(groups) = groups {
            self.groups.entry(key(new)).or_insert(groups);
        }
        if let Some(views) = views {
            self.views.entry(key(new)).or_insert(views);
        }
        let target = self.repos.entry(key(new)).or_default();
        for (name, value) in values.unwrap_or_default() {
            target.entry(name).or_insert(value);
        }
        let target = self.lists.entry(key(new)).or_default();
        for (name, items) in lists.unwrap_or_default() {
            target.entry(name).or_insert(items);
        }
        self.save()
    }

    fn save(&self) -> Result<(), ConfigError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let write_err = |source| ConfigError::Write {
            path: path.clone(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(write_err)?;
        }
        let mut table = Table::new();
        for (repo, values) in &self.repos {
            let values: Table = values
                .iter()
                .map(|(k, v)| (k.clone(), Value::Integer(*v)))
                .collect();
            table.insert(repo.clone(), Value::Table(values));
        }
        for (repo, lists) in &self.lists {
            let entry = table
                .entry(repo.clone())
                .or_insert_with(|| Value::Table(Table::new()));
            if let Value::Table(values) = entry {
                for (name, items) in lists {
                    let items = items.iter().cloned().map(Value::String).collect();
                    values.insert(name.clone(), Value::Array(items));
                }
            }
        }
        for (repo, views) in &self.views {
            let entry = table
                .entry(repo.clone())
                .or_insert_with(|| Value::Table(Table::new()));
            if let Value::Table(values) = entry {
                values.insert(VIEWS_KEY.to_owned(), Value::Table(views.to_table()));
            }
        }
        for (repo, groups) in &self.groups {
            let entry = table
                .entry(repo.clone())
                .or_insert_with(|| Value::Table(Table::new()));
            if let Value::Table(values) = entry {
                values.insert(GROUPS_KEY.to_owned(), Value::Table(groups.to_table()));
            }
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, table.to_string()).map_err(write_err)?;
        fs::rename(&tmp, path).map_err(write_err)
    }
}

/// The repository's normalised path with forward slashes, so `C:\a` and
/// `C:/a/` share one entry.
fn key(repo: &Path) -> String {
    let text = normalize(repo).to_string_lossy().replace('\\', "/");
    let trimmed = text.trim_end_matches('/');
    if trimmed.is_empty() {
        text
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_values_per_repository() {
        let dir = std::env::temp_dir().join(format!("gitbello ui stäte {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let repo = dir.join("my repö");
        fs::create_dir_all(&repo).unwrap();
        let file = dir.join("data").join(FILE_NAME);

        let mut state = UiState::load(Some(file.clone()));
        assert!(state.get(&repo).is_empty());
        state.set(&repo, "history_width", 420).unwrap();
        state.set(&repo, "changes_width", 360).unwrap();
        state.set(&repo, "history_width", 440).unwrap();
        assert!(!file.with_extension("toml.tmp").exists());

        let loaded = UiState::load(Some(file.clone()));
        let values = loaded.get(&repo);
        assert_eq!(values.get("history_width"), Some(&440));
        assert_eq!(values.get("changes_width"), Some(&360));
        // The same folder written differently finds the same entry.
        let slashed = PathBuf::from(format!("{}/", repo.display()));
        assert_eq!(loaded.get(&slashed), values);
        assert!(loaded.get(&dir).is_empty());

        fs::write(&file, "not [toml").unwrap();
        assert!(UiState::load(Some(file)).get(&repo).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restores_a_snapshot_and_saves_it() {
        let dir = std::env::temp_dir().join(format!("gitbello ui restore {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join(FILE_NAME);
        let repo = dir.join("repo");
        let mut state = UiState::load(Some(file.clone()));
        state.set(&repo, "history_width", 420).unwrap();
        let snapshot = state.clone();
        assert!(!state.restore(&snapshot).unwrap(), "nothing changed");

        state.set(&repo, "history_width", 500).unwrap();
        state
            .set_list(&repo, "compare_recent", vec!["a..b".to_owned()])
            .unwrap();
        assert!(state.restore(&snapshot).unwrap());
        let loaded = UiState::load(Some(file));
        assert_eq!(loaded.get(&repo).get("history_width"), Some(&420));
        assert!(loaded.list(&repo, "compare_recent").is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn removes_a_list_and_its_empty_table() {
        let dir = std::env::temp_dir().join(format!("gitbello ui drafts {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join(FILE_NAME);
        let worktree = dir.join("wt");
        let mut state = UiState::load(Some(file.clone()));
        let draft = vec!["Fix login".to_owned(), "Body\nline".to_owned()];
        state
            .set_list(&worktree, "commit_draft", draft.clone())
            .unwrap();
        assert_eq!(
            UiState::load(Some(file.clone())).list(&worktree, "commit_draft"),
            draft
        );

        state.remove_list(&worktree, "commit_draft").unwrap();
        state.remove_list(&worktree, "commit_draft").unwrap();
        assert!(UiState::load(Some(file.clone()))
            .list(&worktree, "commit_draft")
            .is_empty());
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("wt"), "no empty table left: {text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn moves_values_with_a_relocated_repository() {
        let mut state = UiState::load(None);
        state.set(Path::new("/old/repo"), "w", 1).unwrap();
        state.set(Path::new("/old/repo"), "h", 2).unwrap();
        state.set(Path::new("/new/repo"), "h", 3).unwrap();
        state
            .rename(Path::new("/old/repo"), Path::new("/new/repo"))
            .unwrap();
        assert!(state.get(Path::new("/old/repo")).is_empty());
        let moved = state.get(Path::new("/new/repo"));
        assert_eq!((moved.get("w"), moved.get("h")), (Some(&1), Some(&3)));
    }

    #[test]
    fn saves_lists_beside_values() {
        let dir = std::env::temp_dir().join(format!("gitbello ui lists {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join(FILE_NAME);
        let repo = Path::new("/some/repö");
        let mut state = UiState::load(Some(file.clone()));
        state.set(repo, "w", 3).unwrap();
        let items = vec![
            "main\u{1f}feature x\u{1f}".to_owned(),
            "a\u{1f}\u{1f}exact".to_owned(),
        ];
        state
            .set_list(repo, "compare_recent", items.clone())
            .unwrap();
        state
            .set_app_list("patch_folder", vec!["C:/Users/ä/patches".to_owned()])
            .unwrap();
        let loaded = UiState::load(Some(file));
        assert_eq!(loaded.list(repo, "compare_recent"), items);
        assert_eq!(loaded.get(repo).get("w"), Some(&3));
        assert!(loaded.list(repo, "other").is_empty());
        assert_eq!(
            loaded.app_list("patch_folder"),
            vec!["C:/Users/ä/patches".to_owned()]
        );
        assert!(
            loaded.list(repo, "patch_folder").is_empty(),
            "app-wide lists stay apart"
        );
        let mut moved = loaded;
        moved.rename(repo, Path::new("/new/place")).unwrap();
        assert_eq!(moved.list(Path::new("/new/place"), "compare_recent"), items);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_views_per_worktree_and_forgets_them() {
        let dir = std::env::temp_dir().join(format!("gitbello ui views {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join(FILE_NAME);
        let worktree = Path::new("/repos/my repö-wt");
        let mut state = UiState::load(Some(file.clone()));
        assert_eq!(state.views(worktree), None);
        state.set(worktree, "history_width", 300).unwrap();
        let mut views = SavedViews {
            open: vec!["compare".to_owned(), "file".to_owned()],
            ..SavedViews::default()
        };
        let compare: BTreeMap<String, String> = [
            ("left", "main"),
            ("right", "feature/ä \"x\""),
            ("working", "false"),
            ("file", "src/a b.rs"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        views.views.insert("compare".to_owned(), compare);
        views.views.insert("search".to_owned(), BTreeMap::new());
        state.set_views(worktree, views.clone()).unwrap();

        let loaded = UiState::load(Some(file.clone()));
        let mut expected = views.clone();
        expected.views.remove("search");
        assert_eq!(loaded.views(worktree), Some(expected.clone()));
        assert_eq!(loaded.get(worktree).get("history_width"), Some(&300));
        assert_eq!(
            loaded.views(Path::new("/repos/my repö-wt/")),
            Some(expected.clone()),
            "the same folder written differently"
        );

        // Nothing open is still something saved (Shelves closed by hand).
        let empty = SavedViews::default();
        let mut state = loaded;
        state.set_views(worktree, empty.clone()).unwrap();
        assert_eq!(
            UiState::load(Some(file.clone())).views(worktree),
            Some(empty)
        );

        state.set_views(worktree, expected.clone()).unwrap();
        state.rename(worktree, Path::new("/repos/moved")).unwrap();
        assert_eq!(state.views(worktree), None);
        assert_eq!(state.views(Path::new("/repos/moved")), Some(expected));

        state.forget_views(Path::new("/repos/moved")).unwrap();
        state.forget_views(Path::new("/repos/moved")).unwrap();
        state.set_views(worktree, SavedViews::default()).unwrap();
        state.forget_all_views().unwrap();
        assert_eq!(state.views(worktree), None);
        let loaded = UiState::load(Some(file));
        assert_eq!(loaded.views(Path::new("/repos/moved")), None);
        assert_eq!(
            loaded.get(Path::new("/repos/moved")).get("history_width"),
            Some(&300)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_state_in_memory_without_a_file() {
        let mut state = UiState::load(None);
        state.set(Path::new("/nowhere/repo"), "w", 1).unwrap();
        assert_eq!(state.get(Path::new("/nowhere/repo")).get("w"), Some(&1));
    }
}
