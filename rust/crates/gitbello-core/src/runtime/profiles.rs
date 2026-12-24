//! Commit profiles (`crate::profiles`): saving them and writing their git
//! config files, linking repositories, Use as global, removing a profile,
//! folder overrides, undo, Commit as…'s merged list and the signing keys.
//!
//! Every write that touches a shared file (the profiles' files, the root
//! file, the global config, gitbello's config) runs as a job keyed on the
//! profiles folder, so two of them never interleave; a link only writes the
//! repository's own config and is keyed on the repository.

use super::*;
use crate::git::CancelToken;
use crate::profiles::{
    self, folder_overrides, included_profile_id, profile_file, profile_use, root_file,
    ConfigTarget, FolderOverride, HomeIdentity, IdentityScan, Profile, ProfileError, ProfileUndo,
    ProfileUse, ProfilesOverview, RemovedKey, SigningKeys, IDENTITY_KEYS,
};

/// Writes profile files, the root file and the global config.
pub const PROFILES_WRITE_JOB_LABEL: &str = "write commit profiles";
/// Links a repository to a profile.
pub const PROFILE_LINK_JOB_LABEL: &str = "link commit profile";
/// Lists the SSH and GPG keys signing can use.
pub const SIGNING_KEYS_JOB_LABEL: &str = "read signing keys";
/// The profiles folder's name beside the config file.
const PROFILES_FOLDER: &str = "profiles";

/// What the runtime keeps for profiles.
#[derive(Debug, Default)]
pub(super) struct ProfileState {
    /// The last read of Home's identities, with what the profile changes
    /// since then do to it.
    scan: Option<IdentityScan>,
    /// The read of Home's identities asked for last (0: none yet).
    last_scan: JobId,
    /// The last write of the profiles: a read started before it may have
    /// read the old files.
    last_write: JobId,
    signing_keys: Option<SigningKeys>,
    /// Where SSH keys are listed from; `None` uses `~/.ssh`.
    ssh_dir: Option<PathBuf>,
}

impl ProfileState {
    pub(super) fn set_scan(&mut self, scan: IdentityScan) {
        self.scan = Some(scan);
    }

    /// Notes identities read `job`; the one it replaces, if any.
    pub(super) fn start_scan(&mut self, job: JobId) -> Option<JobId> {
        let before = std::mem::replace(&mut self.last_scan, job);
        (before != 0).then_some(before)
    }

    /// Whether identities read `job` is the newest and saw the last write.
    pub(super) fn takes_scan(&self, job: JobId) -> bool {
        job == self.last_scan && job > self.last_write
    }
}

impl Runtime {
    /// The saved profiles, in the order they were added.
    pub fn profiles(&self) -> &[Profile] {
        &self.config.profiles
    }

    /// Where the profiles' files go: a folder beside the config file.
    /// `None` without a config file.
    pub fn profiles_dir(&self) -> Option<PathBuf> {
        Some(self.config_path.as_ref()?.parent()?.join(PROFILES_FOLDER))
    }

    /// Saves `profile` (new when its id is empty, else replacing the one
    /// with that id) and writes its file; its id. Whether it is global is
    /// kept from the saved one (Use as global changes that).
    pub fn save_profile(&mut self, profile: &Profile) -> Result<(String, JobId), ProfileError> {
        self.profiles_dir().ok_or(ProfileError::NoFolder)?;
        let mut clean = profiles::validate(profile, &self.config.profiles)?;
        let mut list = self.config.profiles.clone();
        if clean.id.is_empty() {
            clean.id = profiles::new_id(&clean.label, &list);
            clean.global = false;
            list.push(clean.clone());
        } else {
            let saved = list
                .iter_mut()
                .find(|p| p.id == clean.id)
                .ok_or(ProfileError::NotFound)?;
            clean.global = saved.global;
            *saved = clean.clone();
        }
        let job = self.write_profiles(list, false, |_, _, _| Ok(ProfileUndo::default()))?;
        Ok((clean.id, job))
    }

    /// Use as global: the global identity is profile `id`, through the root
    /// file, and the global config's own name, email and signing keys are
    /// removed. The job's [`RuntimeEvent::ProfileUndo`] puts them back.
    pub fn use_profile_as_global(&mut self, id: &str) -> Result<JobId, ProfileError> {
        if !self.config.profiles.iter().any(|p| p.id == id) {
            return Err(ProfileError::NotFound);
        }
        let list: Vec<Profile> = self
            .config
            .profiles
            .iter()
            .map(|p| Profile {
                global: p.id == id,
                ..p.clone()
            })
            .collect();
        let global = list.iter().find(|p| p.global).cloned();
        let job = self.write_profiles(list, true, |backend, _, cancel| {
            let mut undo = ProfileUndo::default();
            remove_keys(backend, &ConfigTarget::Global, &mut undo, cancel)?;
            Ok(undo)
        })?;
        // Shown at once: reading every Home repository again takes a while.
        let dir = self.profiles_dir();
        if let (Some(profile), Some(dir)) = (global, dir) {
            self.change_scan(|scan| scan.use_as_global(&dir, &profile));
        }
        Ok(job)
    }

    /// Applies a profile change to the last read of Home's identities.
    fn change_scan(&mut self, change: impl FnOnce(&mut IdentityScan)) {
        if let Some(scan) = &mut self.profile_state.scan {
            change(scan);
            self.identities = Some(scan.known.clone());
        }
    }

    /// Removes profile `id`: its folders and the global identity, if it
    /// was, drop out of the root file, Home repositories linked to it are
    /// unlinked and its file is deleted. They fall back to the global
    /// identity. The job's [`RuntimeEvent::ProfileUndo`] puts it all back.
    pub fn remove_profile(&mut self, id: &str) -> Result<JobId, ProfileError> {
        if !self.config.profiles.iter().any(|p| p.id == id) {
            return Err(ProfileError::NotFound);
        }
        let list: Vec<Profile> = self
            .config
            .profiles
            .iter()
            .filter(|p| p.id != id)
            .cloned()
            .collect();
        let repos = self.home_repos();
        let id = id.to_owned();
        let removed = id.clone();
        let job = self.write_profiles(list, true, move |backend, dir, cancel| {
            let mut undo = ProfileUndo::default();
            let file = profile_file(dir, &id);
            for repo in &repos {
                let target = ConfigTarget::Repository(repo.clone());
                for value in backend.config_values(&target, "include.path", cancel)? {
                    if included_profile_id(dir, &value).as_deref() == Some(id.as_str()) {
                        unset_value(backend, &target, "include.path", &value, &mut undo, cancel)?;
                    }
                }
            }
            match fs::remove_file(&file) {
                Ok(()) => Ok(undo),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(undo),
                Err(err) => Err(io_error(&err)),
            }
        })?;
        if let Some(dir) = self.profiles_dir() {
            self.change_scan(|scan| scan.remove_profile(&dir, &removed));
        }
        Ok(job)
    }

    /// The Home repositories under profile `id`'s folders that commit as
    /// someone else through their own config, per folder (from the last
    /// [`Runtime::load_identities`]).
    pub fn folder_overrides(&self, id: &str) -> Vec<FolderOverride> {
        match (self.profiles_dir(), &self.profile_state.scan) {
            (Some(dir), Some(scan)) => folder_overrides(&self.config.profiles, &dir, scan, id),
            _ => Vec::new(),
        }
    }

    /// Use <label> on a folder's overrides: removes those repositories' own
    /// name, email, signing keys and profile links, so profile `id`'s folder
    /// rule applies there. `None` when there is nothing to clear. The job's
    /// [`RuntimeEvent::ProfileUndo`] puts them back.
    pub fn clear_folder_overrides(&mut self, id: &str) -> Option<JobId> {
        let dir = self.profiles_dir()?;
        let repos: Vec<PathBuf> = self
            .folder_overrides(id)
            .into_iter()
            .flat_map(|o| o.repos)
            .collect();
        if repos.is_empty() {
            return None;
        }
        Some(self.submit_profiles_job(&dir, move |backend, dir, cancel| {
            let mut undo = ProfileUndo::default();
            for repo in &repos {
                unlink(backend, repo, dir, &mut undo, cancel)?;
                remove_keys(
                    backend,
                    &ConfigTarget::Repository(repo.clone()),
                    &mut undo,
                    cancel,
                )?;
            }
            Ok(JobOutput::ProfileUndo(Box::new(undo)))
        }))
    }

    /// Puts back what `undo` (from [`RuntimeEvent::ProfileUndo`]) holds:
    /// the profiles as they were, their files, and every key removed.
    pub fn undo_profiles(&mut self, undo: ProfileUndo) -> Result<JobId, ProfileError> {
        let list = undo
            .profiles
            .clone()
            .unwrap_or_else(|| self.config.profiles.clone());
        self.write_profiles(list, false, move |backend, _, cancel| {
            for removed in &undo.removed {
                for value in &removed.values {
                    backend.config_add(&removed.target, &removed.key, value, cancel)?;
                }
            }
            Ok(ProfileUndo::default())
        })
    }

    /// Commit as… a profile: `key`'s repository includes profile `id`'s
    /// file from its own config, and its own name, email, signing keys and
    /// other profile links are removed.
    pub fn link_profile(&mut self, key: &Path, id: &str) -> Option<JobId> {
        let dir = self.profiles_dir()?;
        let profile = self.config.profiles.iter().find(|p| p.id == id)?.clone();
        self.repos.get(key)?;
        let spec = JobSpec::write(key, PROFILE_LINK_JOB_LABEL, RefreshSet::EMPTY, move |ctx| {
            let (backend, repo, cancel) = (ctx.backend(), ctx.repo(), ctx.cancel_token());
            let file = profile_file(&dir, &profile.id);
            if !file.exists() {
                // A profiles write may be writing it right now: only fill
                // the gap, never replace what that write put there.
                write_config_file(
                    backend,
                    &file,
                    &profiles::profile_entries(&profile),
                    false,
                    cancel,
                )?;
            }
            let mut undo = ProfileUndo::default();
            unlink(backend, repo, &dir, &mut undo, cancel)?;
            let target = ConfigTarget::Repository(repo.to_path_buf());
            remove_keys(backend, &target, &mut undo, cancel)?;
            backend.config_add(&target, "include.path", &profiles::git_path(&file), cancel)?;
            Ok(JobOutput::Done)
        })
        .with_priority(JobPriority::Interactive);
        Some(self.scheduler.submit(spec))
    }

    /// The profile `key` commits as and how it applies; `None` when no
    /// profile's file sets its email.
    pub fn identity_profile(&self, key: &Path) -> Option<ProfileUse> {
        let state = self.repos.get(key)?;
        let identity = state.commit_identity()??;
        let git_dir = state.paths.as_ref().map(|p| p.common_dir.as_path());
        profile_use(
            &self.config.profiles,
            &self.profiles_dir()?,
            identity,
            git_dir,
        )
    }

    /// Commit as…'s and the Commit profiles window's list: the profiles
    /// with their linked Home repositories, the identities in use that no
    /// profile has, and each Home repository's link (from the last
    /// [`Runtime::load_identities`]).
    pub fn profiles_overview(&self) -> ProfilesOverview {
        profiles::overview(
            &self.config.profiles,
            self.profiles_dir().as_deref(),
            self.profile_state.scan.as_ref(),
        )
    }

    /// Each Home repository's identity, git dir and includes, from the last
    /// [`Runtime::load_identities`].
    pub fn home_identities(&self) -> Option<&[HomeIdentity]> {
        self.profile_state.scan.as_ref().map(|s| s.repos.as_slice())
    }

    /// Lists, in the background, the SSH public keys in `~/.ssh` and the GPG
    /// secret keys that can sign ([`RuntimeEvent::SigningKeysLoaded`], then
    /// [`Runtime::signing_keys`]).
    pub fn load_signing_keys(&mut self) -> JobId {
        let ssh_dir = self
            .profile_state
            .ssh_dir
            .clone()
            .or_else(crate::paths::ssh_dir);
        let git = self.runner.executable().to_path_buf();
        let spec = JobSpec::read(std::env::temp_dir(), SIGNING_KEYS_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let ssh = ssh_dir
                .as_deref()
                .map(profiles::ssh_keys)
                .unwrap_or_default();
            let program = backend
                .config_values(&ConfigTarget::Effective, "gpg.program", cancel)?
                .pop();
            let candidates = profiles::gpg_candidates(program.as_deref(), &git);
            let gpg = profiles::gpg_keys(&candidates, cancel, profiles::GPG_TIMEOUT);
            Ok(JobOutput::SigningKeys(Box::new(SigningKeys { ssh, gpg })))
        })
        .with_priority(JobPriority::Interactive);
        self.scheduler.submit(spec)
    }

    /// The keys [`Runtime::load_signing_keys`] listed last.
    pub fn signing_keys(&self) -> Option<&SigningKeys> {
        self.profile_state.signing_keys.as_ref()
    }

    /// Lists SSH keys from `dir` instead of `~/.ssh` (tests).
    pub fn set_ssh_dir(&mut self, dir: Option<PathBuf>) {
        self.profile_state.ssh_dir = dir;
    }

    /// Saves `list` as the profiles and submits a job that writes every
    /// profile's file and the root file, adds the global include when it is
    /// needed, after running `then` first. When `undoable`,
    /// [`RuntimeEvent::ProfileUndo`] reports what `then` removed with the
    /// profiles as they were.
    fn write_profiles(
        &mut self,
        list: Vec<Profile>,
        undoable: bool,
        then: impl FnOnce(&dyn GitBackend, &Path, &CancelToken) -> Result<ProfileUndo, GitError>
            + Send
            + 'static,
    ) -> Result<JobId, ProfileError> {
        let dir = self.profiles_dir().ok_or(ProfileError::NoFolder)?;
        let before = std::mem::replace(&mut self.config.profiles, list.clone());
        if let Err(err) = self.save_config() {
            self.config.profiles = before;
            return Err(ProfileError::Config(err.to_string()));
        }
        Ok(self.submit_profiles_job(&dir, move |backend, dir, cancel| {
            let mut undo = then(backend, dir, cancel)?;
            sync_files(backend, dir, &list, cancel)?;
            if !undoable {
                return Ok(JobOutput::Done);
            }
            undo.profiles = Some(before);
            Ok(JobOutput::ProfileUndo(Box::new(undo)))
        }))
    }

    fn submit_profiles_job(
        &mut self,
        dir: &Path,
        run: impl FnOnce(&dyn GitBackend, &Path, &CancelToken) -> Result<JobOutput, GitError>
            + Send
            + 'static,
    ) -> JobId {
        let folder = dir.to_path_buf();
        let spec = JobSpec::write(
            dir,
            PROFILES_WRITE_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                fs::create_dir_all(&folder).map_err(|err| io_error(&err))?;
                run(ctx.backend(), &folder, ctx.cancel_token())
            },
        )
        .with_priority(JobPriority::Interactive);
        let job = self.scheduler.submit(spec);
        self.profile_state.last_write = job;
        job
    }

    /// Home's repository folders that exist.
    pub(super) fn home_repos(&self) -> Vec<PathBuf> {
        self.library
            .entries()
            .iter()
            .map(|e| e.path.clone())
            .filter(|p| p.is_dir())
            .collect()
    }

    /// Handles the profile jobs' events; `true` when it took the event.
    pub(super) fn apply_profile_event(
        &mut self,
        job: JobId,
        repo: &Path,
        label: &str,
        kind: &EventKind,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        match label {
            SIGNING_KEYS_JOB_LABEL => {
                if let EventKind::Finished(Ok(JobOutput::SigningKeys(keys))) = kind {
                    self.profile_state.signing_keys = Some(keys.as_ref().clone());
                    out.push(RuntimeEvent::SigningKeysLoaded);
                }
                true
            }
            PROFILES_WRITE_JOB_LABEL | PROFILE_LINK_JOB_LABEL => {
                // The profiles changed when the write was asked for: lists
                // on screen follow without waiting for Home's repositories.
                if label == PROFILES_WRITE_JOB_LABEL && matches!(kind, EventKind::Started) {
                    out.push(RuntimeEvent::IdentitiesLoaded);
                }
                if let EventKind::Finished(Ok(JobOutput::ProfileUndo(undo))) = kind {
                    out.push(RuntimeEvent::ProfileUndo {
                        job,
                        undo: undo.clone(),
                    });
                }
                // A failed write may have changed some files too.
                if matches!(kind, EventKind::Finished(_)) {
                    self.reread_identities();
                    if self.profile_state.last_scan != 0 {
                        self.load_identities();
                    }
                }
                if label == PROFILE_LINK_JOB_LABEL {
                    // Reported as the repository's job too: not taken.
                    return false;
                }
                // The profiles folder is no open repository: report it here.
                let state = match kind {
                    EventKind::Started => JobState::Started,
                    EventKind::Progress(progress) => JobState::Progress(progress.clone()),
                    EventKind::Finished(result) => JobState::Finished(result.clone().err()),
                    EventKind::Cancelled => JobState::Cancelled,
                };
                out.push(RuntimeEvent::Job {
                    repo: repo.to_path_buf(),
                    job,
                    label: label.to_owned(),
                    state,
                });
                true
            }
            _ => false,
        }
    }
}

/// Writes every profile's file and the root file, and adds the global
/// include when a profile is global or has folders.
fn sync_files(
    backend: &dyn GitBackend,
    dir: &Path,
    list: &[Profile],
    cancel: &CancelToken,
) -> Result<(), GitError> {
    for profile in list {
        let file = profile_file(dir, &profile.id);
        write_config_file(
            backend,
            &file,
            &profiles::profile_entries(profile),
            true,
            cancel,
        )?;
    }
    let root = root_file(dir);
    write_config_file(
        backend,
        &root,
        &profiles::root_entries(list, dir),
        true,
        cancel,
    )?;
    if profiles::needs_global_include(list) {
        ensure_global_include(backend, &root, cancel)?;
    }
    Ok(())
}

/// Adds the root file's include to the global config unless it has it.
fn ensure_global_include(
    backend: &dyn GitBackend,
    root: &Path,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let root = profiles::git_path(root);
    for key in [profiles::GLOBAL_INCLUDE_KEY, "include.path"] {
        let values = backend.config_values(&ConfigTarget::Global, key, cancel)?;
        if values.iter().any(|v| profiles::same_path(v, &root)) {
            return Ok(());
        }
    }
    backend.config_add(
        &ConfigTarget::Global,
        profiles::GLOBAL_INCLUDE_KEY,
        &root,
        cancel,
    )
}

/// Writes `entries` as the config file `path`, whole: through a temporary
/// file beside it, renamed over it.
fn write_config_file(
    backend: &dyn GitBackend,
    path: &Path,
    entries: &[(String, String)],
    replace: bool,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    // A name of its own per write: a link job and a profiles write can
    // write the same profile's file at once (they run under different keys).
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("gitconfig.{}-{n}.tmp", std::process::id()));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| io_error(&err))?;
    }
    let written = write_tmp(backend, &tmp, entries, cancel).and_then(|()| {
        if replace {
            return fs::rename(&tmp, path).map_err(|err| io_error(&err));
        }
        // Creates `path` only if it is still missing.
        match fs::hard_link(&tmp, path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(_) if !path.exists() => fs::rename(&tmp, path).map_err(|err| io_error(&err)),
            Err(err) => Err(io_error(&err)),
        }
    });
    let _ = fs::remove_file(&tmp);
    written
}

fn write_tmp(
    backend: &dyn GitBackend,
    tmp: &Path,
    entries: &[(String, String)],
    cancel: &CancelToken,
) -> Result<(), GitError> {
    fs::write(tmp, "").map_err(|err| io_error(&err))?;
    for (key, value) in entries {
        backend.config_add(&ConfigTarget::File(tmp.to_path_buf()), key, value, cancel)?;
    }
    Ok(())
}

/// Removes [`IDENTITY_KEYS`] from `target`, recording each in `undo`.
fn remove_keys(
    backend: &dyn GitBackend,
    target: &ConfigTarget,
    undo: &mut ProfileUndo,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    for key in IDENTITY_KEYS {
        let values = backend.config_values(target, key, cancel)?;
        if values.is_empty() {
            continue;
        }
        backend.config_unset(target, key, None, cancel)?;
        undo.removed.push(RemovedKey {
            target: target.clone(),
            key: key.to_owned(),
            values,
        });
    }
    Ok(())
}

/// Removes the profile links (`include.path` to a profile file) from
/// `repo`'s own config, recording each in `undo`.
pub(super) fn unlink(
    backend: &dyn GitBackend,
    repo: &Path,
    dir: &Path,
    undo: &mut ProfileUndo,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let target = ConfigTarget::Repository(repo.to_path_buf());
    for value in backend.config_values(&target, "include.path", cancel)? {
        if included_profile_id(dir, &value).is_some() {
            unset_value(backend, &target, "include.path", &value, undo, cancel)?;
        }
    }
    Ok(())
}

fn unset_value(
    backend: &dyn GitBackend,
    target: &ConfigTarget,
    key: &str,
    value: &str,
    undo: &mut ProfileUndo,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    backend.config_unset(target, key, Some(value), cancel)?;
    undo.removed.push(RemovedKey {
        target: target.clone(),
        key: key.to_owned(),
        values: vec![value.to_owned()],
    });
    Ok(())
}

fn io_error(err: &std::io::Error) -> GitError {
    GitError::new("write commit profiles", GitErrorKind::Io, err.to_string())
}
