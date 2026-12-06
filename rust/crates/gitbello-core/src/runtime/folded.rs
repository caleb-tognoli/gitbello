//! Folded files in the runtime (docs/FOLDED_FILES.md): each open
//! repository's rules, built from the global groups (config) and its own
//! (library entry of its main repository, shared by its worktrees), and the
//! groups opened in each list for the session.

use super::*;
use crate::folded::{FoldGroup, FoldList, FoldRules, FoldedRows};

/// The groups Folded files edits for one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldedSettings {
    /// The repository's own groups (tried first).
    pub repo: Vec<FoldGroup>,
    /// Every repository's groups.
    pub global: Vec<FoldGroup>,
    /// Global groups switched off in this repository.
    pub global_off: Vec<String>,
}

/// The rules of `state`'s repository (none until it is opened).
pub(super) fn fold_rules(config: &Config, library: &RepoLibrary, state: &RepoState) -> FoldRules {
    let settings = settings(config, library, state);
    FoldRules::new(&settings.repo, &settings.global, &settings.global_off)
}

fn settings(config: &Config, library: &RepoLibrary, state: &RepoState) -> FoldedSettings {
    let entry = library_key(state).and_then(|root| library.get(&root));
    FoldedSettings {
        repo: entry.map(|e| e.folded.clone()).unwrap_or_default(),
        global: config.folded_files.clone(),
        global_off: entry
            .map(|e| e.folded_global_off.clone())
            .unwrap_or_default(),
    }
}

/// The library entry a repository's groups live in: its main repository.
fn library_key(state: &RepoState) -> Option<PathBuf> {
    Some(library_root(state.toplevel()?, state.paths()?))
}

impl RepoState {
    /// The loaded commit's files as rows, with its folded groups (items are
    /// indices into [`CommitDetails::files`]).
    pub fn commit_rows(&self) -> &FoldedRows {
        &self.commit_rows
    }

    /// The groups that fold files here.
    pub fn fold_rules(&self) -> &FoldRules {
        &self.fold
    }

    pub(super) fn rebuild_commit_rows(&mut self) {
        self.commit_rows = match &self.commit {
            Some(commit) => FoldedRows::build(
                &[],
                commit
                    .files
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (i, f.path.as_path())),
                &[],
                &self.fold,
                &self.fold_open.commit,
                false,
            ),
            None => FoldedRows::default(),
        };
    }

    /// Rebuilds every list's rows after the rules or the open groups changed.
    fn apply_fold(&mut self) {
        self.rebuild_changes();
        self.rebuild_commit_rows();
        let (fold, open) = (self.fold.clone(), self.fold_open.compare.clone());
        if let Some(compare) = self.compare.as_mut() {
            compare.set_fold(fold, open);
        }
    }

    /// How many changed files (ignored ones left out) `group` folds on its
    /// own: the counts in Folded files and Fold file…'s preview.
    pub fn folded_count(&self, group: &FoldGroup) -> usize {
        self.status.as_ref().map_or(0, |status| {
            crate::folded::count_matches(
                group,
                status
                    .changes
                    .iter()
                    .filter(|c| c.state != FileState::Ignored)
                    .map(|c| c.path.as_path()),
            )
        })
    }
}

impl Runtime {
    /// The groups Folded files shows for the repository at `key`.
    pub fn folded_settings(&self, key: &Path) -> FoldedSettings {
        match self.repos.get(key) {
            Some(state) => settings(&self.config, &self.library, state),
            None => FoldedSettings {
                global: self.config.folded_files.clone(),
                ..FoldedSettings::default()
            },
        }
    }

    /// The name Folded files titles the repository's own groups with: its
    /// library name (the main repository's, for every worktree).
    pub fn folded_repo_name(&self, key: &Path) -> String {
        let Some(state) = self.repos.get(key) else {
            return String::new();
        };
        match library_key(state) {
            Some(root) => self.library.get(&root).map_or_else(
                || crate::library::RepoEntry::new(&root, 0).name(),
                |e| e.name(),
            ),
            None => state.display_name(),
        }
    }

    /// Saves the repository's own groups and the global groups switched off
    /// there (in the library, which it joins if it was not in it), then
    /// rebuilds every open worktree of it.
    pub fn set_repo_folded(
        &mut self,
        key: &Path,
        groups: Vec<FoldGroup>,
        global_off: Vec<String>,
    ) -> Result<(), ConfigError> {
        let Some(root) = self.repos.get(key).and_then(library_key) else {
            return Ok(());
        };
        if !self.library.contains(&root) {
            self.library.add(&root, crate::library::now());
        }
        if self.library.set_folded(&root, groups, global_off) {
            self.library.save()?;
            self.refresh_fold_rules();
        }
        Ok(())
    }

    /// Stops the group `name` folding in the repository at `key` (a group
    /// header's "Don't fold here"): its own group of that name is switched
    /// off, or else the global one is switched off there. Returns whether
    /// a group was.
    pub fn fold_off_here(&mut self, key: &Path, name: &str) -> Result<bool, ConfigError> {
        let FoldedSettings {
            mut repo,
            global,
            mut global_off,
        } = self.folded_settings(key);
        if let Some(group) = repo.iter_mut().find(|g| g.on && g.name == name) {
            group.on = false;
        } else if global.iter().any(|g| g.on && g.name == name)
            && !global_off.iter().any(|n| n == name)
        {
            global_off.push(name.to_owned());
        } else {
            return Ok(false);
        }
        self.set_repo_folded(key, repo, global_off)?;
        Ok(true)
    }

    /// Saves every repository's groups (in the config) and rebuilds every
    /// open repository.
    pub fn set_global_folded(&mut self, groups: Vec<FoldGroup>) -> Result<(), ConfigError> {
        if self.config.folded_files == groups {
            return Ok(());
        }
        self.config.folded_files = groups;
        self.save_config()?;
        self.refresh_fold_rules();
        Ok(())
    }

    /// Rebuilds each open repository's rules; those that changed rebuild
    /// their lists and report [`RuntimeEvent::FoldedChanged`].
    pub fn refresh_fold_rules(&mut self) {
        for (key, state) in &mut self.repos {
            if state.paths.is_none() {
                continue;
            }
            let rules = fold_rules(&self.config, &self.library, state);
            if *state.fold == rules {
                continue;
            }
            state.fold = Arc::new(rules);
            state.apply_fold();
            self.pending
                .push(RuntimeEvent::FoldedChanged { repo: key.clone() });
            stream_rows_changed(state, &mut self.pending);
        }
    }

    /// Opens or closes the group `name` in one list of the repository at
    /// `key`; whether its rows changed.
    pub fn set_fold_open(&mut self, key: &Path, list: FoldList, name: &str, open: bool) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        if !state.fold_open.set(list, name, open) {
            return false;
        }
        match list {
            FoldList::Changes => state.rebuild_changes(),
            FoldList::Commit => {
                state.rebuild_commit_rows();
                stream_rows_changed(state, &mut self.pending);
            }
            FoldList::Compare => {
                let open = state.fold_open.compare.clone();
                let fold = state.fold.clone();
                if let Some(compare) = state.compare.as_mut() {
                    compare.set_fold(fold, open);
                }
            }
        }
        true
    }
}
