//! Folded files in the runtime (docs/FOLDED_FILES.md): each open
//! repository's rules, built from the global groups (config) and its own
//! (library entry of its main repository, shared by its worktrees), and the
//! groups opened in each list for the session.

use super::*;
use crate::folded::{
    FoldGroup, FoldList, FoldRules, FoldedRows, Generated, GeneratedSource, GENERATED_GROUP,
};

/// The groups Folded files edits for one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldedSettings {
    /// The repository's own groups (tried first).
    pub repo: Vec<FoldGroup>,
    /// Every repository's groups.
    pub global: Vec<FoldGroup>,
    /// Global groups switched off in this repository.
    pub global_off: Vec<String>,
    /// The files the working copy's attributes mark `linguist-generated`
    /// (empty: no Generated group here).
    pub generated: Generated,
    /// Whether the Generated group folds here.
    pub generated_on: bool,
}

/// The rules of `state`'s repository (none until it is opened).
pub(super) fn fold_rules(config: &Config, library: &RepoLibrary, state: &RepoState) -> FoldRules {
    let settings = settings(config, library, state);
    FoldRules::with_generated(
        &settings.repo,
        settings.generated_on.then_some(&settings.generated),
        &settings.global,
        &settings.global_off,
    )
}

fn settings(config: &Config, library: &RepoLibrary, state: &RepoState) -> FoldedSettings {
    let entry = library_key(state).and_then(|root| library.get(&root));
    FoldedSettings {
        repo: entry.map(|e| e.folded.clone()).unwrap_or_default(),
        global: config.folded_files.clone(),
        global_off: entry
            .map(|e| e.folded_global_off.clone())
            .unwrap_or_default(),
        generated: (*state.generated).clone(),
        generated_on: !entry.is_some_and(|e| e.folded_generated_off),
    }
}

/// A hash of what the Generated group is read from: HEAD, the attribute
/// files the last read used, those in the status (new or edited ones) and
/// `info/attributes`, with their sizes and modification times. A change
/// reads them again.
fn generated_inputs(state: &RepoState, toplevel: &Path, common: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut files: Vec<PathBuf> = state
        .generated
        .sources
        .iter()
        .map(|s| s.file.clone())
        .collect();
    files.push(toplevel.join(".gitattributes"));
    files.push(common.join("info").join("attributes"));
    if let Some(status) = &state.status {
        status.oid.hash(&mut hasher);
        files.extend(
            status
                .changes
                .iter()
                .filter(|c| c.path.file_name() == Some(std::ffi::OsStr::new(".gitattributes")))
                .map(|c| toplevel.join(&c.path)),
        );
    }
    files.sort();
    files.dedup();
    // On an SSH host only the paths count: this runs on the main thread,
    // which never waits on the network.
    let remote = crate::files::is_remote(toplevel);
    for file in files {
        file.hash(&mut hasher);
        if remote {
            continue;
        }
        // fs: local (SSH hosts skip the stamps above)
        if let Ok(meta) = fs::metadata(&file) {
            meta.len().hash(&mut hasher);
            meta.modified().ok().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Reads the attributes again when what they come from changed (on open,
/// and after each status refresh).
pub(super) fn submit_generated_scan(scheduler: &JobScheduler, state: &mut RepoState) {
    let (Some(toplevel), Some(paths)) = (state.toplevel.clone(), state.paths.clone()) else {
        return;
    };
    if paths.bare {
        return;
    }
    let inputs = generated_inputs(state, &toplevel, &paths.common_dir);
    if state.generated_inputs == Some(inputs) {
        return;
    }
    state.generated_inputs = Some(inputs);
    let key = state.key.clone();
    let common = paths.common_dir;
    scheduler.submit(JobSpec::read(&key, GENERATED_SCAN_JOB_LABEL, move |ctx| {
        let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
        Ok(JobOutput::Generated(read_generated(
            backend, &toplevel, &common, cancel,
        )?))
    }));
}

/// The Generated group of the working copy at `toplevel`: its
/// `.gitattributes` files, shallower first, then `info/attributes`. A file
/// that can't be read is left out.
fn read_generated(
    backend: &dyn GitBackend,
    toplevel: &Path,
    common: &Path,
    cancel: &CancelToken,
) -> Result<Generated, GitError> {
    let mut names: Vec<String> = backend
        .attribute_files(toplevel, cancel)?
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    names.sort_by(|a, b| {
        a.matches('/')
            .count()
            .cmp(&b.matches('/').count())
            .then_with(|| a.cmp(b))
    });
    let mut files: Vec<(GeneratedSource, String)> = names
        .into_iter()
        .map(|name| {
            let dir = name
                .strip_suffix(".gitattributes")
                .unwrap_or("")
                .trim_end_matches('/')
                .to_owned();
            let file = toplevel.join(&name);
            (GeneratedSource { name, file }, dir)
        })
        .collect();
    files.push((
        GeneratedSource {
            name: "info/attributes".into(),
            file: common.join("info").join("attributes"),
        },
        String::new(),
    ));
    Ok(Generated::build(files.into_iter().filter_map(
        |(source, dir)| {
            let text = crate::files::read(&source.file).ok()?;
            let text = String::from_utf8_lossy(&text).into_owned();
            Some((source, dir, text))
        },
    )))
}

/// Takes a new read of the Generated group; whether the rules changed (the
/// lists were rebuilt).
pub(super) fn apply_generated(
    config: &Config,
    library: &RepoLibrary,
    state: &mut RepoState,
    generated: Generated,
) -> bool {
    if *state.generated == generated {
        return false;
    }
    state.generated = Arc::new(generated);
    // The sources moved: hash them again, so the next status doesn't read
    // the same files twice.
    if let (Some(toplevel), Some(paths)) = (state.toplevel.clone(), state.paths.clone()) {
        state.generated_inputs = Some(generated_inputs(state, &toplevel, &paths.common_dir));
    }
    let rules = fold_rules(config, library, state);
    if *state.fold == rules {
        return false;
    }
    state.fold = Arc::new(rules);
    state.apply_fold();
    true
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
        self.rebuild_commit_tree();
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

    /// How many changed files (ignored ones left out) the Generated group
    /// folds on its own.
    pub fn generated_count(&self) -> usize {
        self.status.as_ref().map_or(0, |status| {
            crate::folded::count_generated(
                &self.generated,
                status
                    .changes
                    .iter()
                    .filter(|c| c.state != FileState::Ignored)
                    .map(|c| c.path.as_path()),
            )
        })
    }

    /// The files the working copy's attributes mark generated.
    pub fn generated(&self) -> &Generated {
        &self.generated
    }
}

impl Runtime {
    /// The groups Folded files shows for the repository at `key`.
    pub fn folded_settings(&self, key: &Path) -> FoldedSettings {
        match self.repos.get(key) {
            Some(state) => settings(&self.config, &self.library, state),
            None => FoldedSettings {
                global: self.config.folded_files.clone(),
                generated_on: true,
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
            generated,
            generated_on,
        } = self.folded_settings(key);
        let own_generated = !repo.iter().any(|g| g.on && g.name == name);
        if name == GENERATED_GROUP && own_generated && generated_on && !generated.is_empty() {
            self.set_generated_folded(key, false)?;
            return Ok(true);
        }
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

    /// Switches the Generated group on or off in the repository at `key`
    /// (in the library, which it joins if it was not in it), then rebuilds
    /// every open worktree of it.
    pub fn set_generated_folded(&mut self, key: &Path, on: bool) -> Result<(), ConfigError> {
        let Some(root) = self.repos.get(key).and_then(library_key) else {
            return Ok(());
        };
        if !self.library.contains(&root) {
            self.library.add(&root, crate::library::now());
        }
        if self.library.set_folded_generated_off(&root, !on) {
            self.library.save()?;
            self.refresh_fold_rules();
        }
        Ok(())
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
            refresh_streams(
                &self.scheduler,
                &self.config,
                state,
                &mut self.diff_generation,
                &mut self.pending,
            );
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
                refresh_streams(
                    &self.scheduler,
                    &self.config,
                    state,
                    &mut self.diff_generation,
                    &mut self.pending,
                );
            }
            FoldList::Compare => {
                let open = state.fold_open.compare.clone();
                let fold = state.fold.clone();
                if let Some(compare) = state.compare.as_mut() {
                    compare.set_fold(fold, open);
                }
                refresh_streams(
                    &self.scheduler,
                    &self.config,
                    state,
                    &mut self.diff_generation,
                    &mut self.pending,
                );
            }
        }
        true
    }
}
