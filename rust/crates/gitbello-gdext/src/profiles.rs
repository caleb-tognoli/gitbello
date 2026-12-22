//! Commit profiles for GDScript (UX.md Commit identity): the Commit profiles
//! window's list, saving, Use as global, Remove, folder overrides and their
//! undo, the signing keys, linking a repository (Commit as…), the profile in
//! effect and Commit unsigned. Conversion and forwarding only; the profiles
//! and their git config files are the core's (`gitbello_core::profiles`,
//! `gitbello_core::runtime::Runtime::save_profile`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use gitbello_core::backend::CommitOptions;
use gitbello_core::changes::commit_message;
use gitbello_core::identity::KnownIdentity;
use gitbello_core::jobs::JobId;
use gitbello_core::profiles::{Profile, ProfileError, ProfileHow, ProfileUndo, Signing};
use godot::prelude::*;

use crate::app_core::AppCore;
use crate::convert::{gstr, path_str};
use crate::repo_session::RepoSession;
use crate::runtime_cell;

thread_local! {
    /// What each finished Use as global, Remove or Use <label> can undo,
    /// by job id, until `undo_profiles` takes it.
    static UNDOS: RefCell<HashMap<JobId, ProfileUndo>> = RefCell::new(HashMap::new());
}

/// Keeps `undo` for job `job` (`RuntimeEvent::ProfileUndo`).
pub(crate) fn keep_undo(job: JobId, undo: ProfileUndo) {
    UNDOS.with(|u| u.borrow_mut().insert(job, undo));
}

#[godot_api(secondary)]
impl AppCore {
    /// The folder the profiles' git config files go to; "" when there is no
    /// config file (profiles cannot be saved).
    #[func]
    fn profiles_dir(&self) -> GString {
        runtime_cell::with(|rt| rt.profiles_dir())
            .flatten()
            .map(|dir| path_str(&dir))
            .unwrap_or_default()
    }

    /// The Commit profiles window's list (from the last `load_identities`):
    /// `{profiles: [profile + {linked: [path]}], in_use: [{name, email,
    /// global}]}`, a profile being `{id, label, name, email, signing (off,
    /// ssh, gpg), key, folders: [folder], global}`.
    #[func]
    fn profiles_overview(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            let overview = rt.profiles_overview();
            let mut profiles: Array<VarDictionary> = Array::new();
            for row in &overview.profiles {
                let mut dict = profile_dict(&row.profile);
                let linked: PackedStringArray = row.linked.iter().map(|p| path_str(p)).collect();
                dict.set("linked", &linked);
                profiles.push(&dict);
            }
            let in_use: Array<VarDictionary> = overview.in_use.iter().map(known_dict).collect();
            vdict! { "profiles" => &profiles, "in_use" => &in_use }
        })
        .unwrap_or_default()
    }

    /// Saves `profile` (`{id ("" for a new one), label, name, email,
    /// signing, key, folders}`) and writes its file: `{id, job, error,
    /// error_arg}`. `error` is "" when it saved, else `label_missing`,
    /// `name_missing`, `email_missing`, `key_missing`, `label_taken` (the
    /// other label in `error_arg`), `folder_taken` (`error_arg`: the folder,
    /// `error_owner`: the profile it belongs to), `not_found`, `no_folder` or
    /// `config` (why in `error_arg`). Label `write commit profiles` on
    /// `Core.repository_job_*`.
    #[func]
    fn save_profile(&self, profile: VarDictionary) -> VarDictionary {
        let profile = profile_from(&profile);
        let result = runtime_cell::with(|rt| rt.save_profile(&profile))
            .unwrap_or(Err(ProfileError::Config("not running".to_owned())));
        match result {
            Ok((id, job)) => vdict! {
                "id" => &gstr(&id), "job" => job_id(Some(job)),
                "error" => "", "error_arg" => "", "error_owner" => "",
            },
            Err(err) => {
                let (kind, arg, owner) = error_parts(&err);
                vdict! {
                    "id" => "", "job" => -1_i64,
                    "error" => kind, "error_arg" => &gstr(&arg), "error_owner" => &gstr(&owner),
                }
            }
        }
    }

    /// Use as global: profile `id` becomes the global identity and the
    /// global config's own name, email and signing keys go. Returns the job
    /// id (-1 when there is no such profile); `profile_undo_ready(job)`
    /// follows when it finished.
    #[func]
    fn use_profile_as_global(&self, id: GString) -> i64 {
        let id = id.to_string();
        job_id(runtime_cell::with(|rt| rt.use_profile_as_global(&id).ok()).flatten())
    }

    /// Removes profile `id` (its folders, Global, the Home repositories
    /// linked to it, its file). Returns the job id or -1;
    /// `profile_undo_ready(job)` follows.
    #[func]
    fn remove_profile(&self, id: GString) -> i64 {
        let id = id.to_string();
        job_id(runtime_cell::with(|rt| rt.remove_profile(&id).ok()).flatten())
    }

    /// The Home repositories under profile `id`'s folders that commit as
    /// someone else: `[{folder, repos: [path]}]`.
    #[func]
    fn folder_overrides(&self, id: GString) -> Array<VarDictionary> {
        let id = id.to_string();
        runtime_cell::with(|rt| {
            rt.folder_overrides(&id)
                .iter()
                .map(|o| {
                    let repos: PackedStringArray = o.repos.iter().map(|p| path_str(p)).collect();
                    vdict! { "folder" => &gstr(&o.folder), "repos" => &repos }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Use <label>: removes the own identity of the repositories
    /// `folder_overrides(id)` lists. Returns the job id or -1 (nothing to
    /// clear); `profile_undo_ready(job)` follows.
    #[func]
    fn clear_folder_overrides(&self, id: GString) -> i64 {
        let id = id.to_string();
        job_id(runtime_cell::with(|rt| rt.clear_folder_overrides(&id)).flatten())
    }

    /// Whether job `job`'s change can be undone (`profile_undo_ready` came
    /// and `undo_profiles` has not taken it).
    #[func]
    fn can_undo_profiles(&self, job: i64) -> bool {
        let Ok(job) = JobId::try_from(job) else {
            return false;
        };
        UNDOS.with(|u| u.borrow().contains_key(&job))
    }

    /// Puts back what job `job` (Use as global, Remove, Use <label>)
    /// changed. Returns the undo's job id, or -1 when there is nothing to
    /// undo.
    #[func]
    fn undo_profiles(&self, job: i64) -> i64 {
        let Ok(job) = JobId::try_from(job) else {
            return -1;
        };
        let Some(undo) = UNDOS.with(|u| u.borrow_mut().remove(&job)) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.undo_profiles(undo).ok()).flatten())
    }

    /// Lists the SSH and GPG keys signing can use in the background;
    /// `signing_keys_loaded()` follows.
    #[func]
    fn load_signing_keys(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_signing_keys()))
    }

    /// The keys `load_signing_keys` listed last: `{loaded, ssh: [{path,
    /// kind, comment}], gpg: [{id, user}]}`.
    #[func]
    fn signing_keys(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            let Some(keys) = rt.signing_keys() else {
                return vdict! { "loaded" => false, "ssh" => &Array::<VarDictionary>::new(),
                "gpg" => &Array::<VarDictionary>::new() };
            };
            let ssh: Array<VarDictionary> = keys
                .ssh
                .iter()
                .map(|k| {
                    vdict! { "path" => &gstr(&k.path), "kind" => &gstr(&k.kind),
                    "comment" => &gstr(&k.comment) }
                })
                .collect();
            let gpg: Array<VarDictionary> = keys
                .gpg
                .iter()
                .map(|k| vdict! { "id" => &gstr(&k.id), "user" => &gstr(&k.user) })
                .collect();
            vdict! { "loaded" => true, "ssh" => &ssh, "gpg" => &gpg }
        })
        .unwrap_or_default()
    }

    /// Lists SSH keys from `dir` instead of `~/.ssh` ("" for `~/.ssh`;
    /// tests and screenshots).
    #[func]
    fn set_ssh_dir(&self, dir: GString) {
        let dir = dir.to_string();
        let dir = (!dir.is_empty()).then(|| Path::new(&dir).to_path_buf());
        runtime_cell::with(|rt| rt.set_ssh_dir(dir));
    }
}

#[godot_api(secondary)]
impl RepoSession {
    /// Commit as… a profile: this repository includes profile `id`'s file
    /// and its own identity goes. Returns the job id (label `link commit
    /// profile`), or -1.
    #[func]
    fn link_profile(&self, id: GString) -> i64 {
        let id = id.to_string();
        job_id(runtime_cell::with(|rt| rt.link_profile(self.key(), &id)).flatten())
    }

    /// The profile this worktree commits as and how it applies: `{id,
    /// label, how (repository, folder, global), folder}`, or {} when no
    /// profile's file sets its email.
    #[func]
    fn commit_profile(&self) -> VarDictionary {
        let Some(found) = runtime_cell::with(|rt| rt.identity_profile(self.key())).flatten() else {
            return VarDictionary::new();
        };
        let (how, folder) = match &found.how {
            ProfileHow::Repository => ("repository", ""),
            ProfileHow::Folder(folder) => ("folder", folder.as_str()),
            ProfileHow::Global => ("global", ""),
        };
        vdict! {
            "id" => &gstr(&found.id), "label" => &gstr(&found.label),
            "how" => how, "folder" => &gstr(folder),
        }
    }

    /// Commit unsigned: [`RepoSession::commit`] once more without signing
    /// (`-c commit.gpgsign=false`) after signing failed (error kind
    /// `signing_failed`), without hooks too with `skip_hooks`. It also
    /// finishes a merge, cherry-pick or revert. Label `commit`.
    #[func]
    fn commit_unsigned(&self, summary: GString, body: GString, skip_hooks: bool) -> i64 {
        let Some(message) = commit_message(&summary.to_string(), &body.to_string()) else {
            return -1;
        };
        let options = CommitOptions {
            skip_hooks,
            unsigned: true,
            ..CommitOptions::default()
        };
        job_id(runtime_cell::with(|rt| rt.commit_with(self.key(), message, options)).flatten())
    }
}

fn profile_dict(profile: &Profile) -> VarDictionary {
    let folders: PackedStringArray = profile.folders.iter().map(|f| gstr(f)).collect();
    vdict! {
        "id" => &gstr(&profile.id),
        "label" => &gstr(&profile.label),
        "name" => &gstr(&profile.name),
        "email" => &gstr(&profile.email),
        "signing" => profile.signing.kind(),
        "key" => &gstr(profile.signing.key()),
        "folders" => &folders,
        "global" => profile.global,
    }
}

fn known_dict(known: &KnownIdentity) -> VarDictionary {
    vdict! {
        "name" => &gstr(&known.name),
        "email" => &gstr(&known.email),
        "global" => known.global,
    }
}

/// A profile from `profile_dict`'s shape (`linked` and `global` ignored).
fn profile_from(dict: &VarDictionary) -> Profile {
    let text = |key: &str| -> String {
        dict.get(key)
            .and_then(|v| v.try_to::<GString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let folders = dict
        .get("folders")
        .and_then(|v| v.try_to::<PackedStringArray>().ok())
        .map(|list| list.as_slice().iter().map(GString::to_string).collect())
        .unwrap_or_default();
    Profile {
        id: text("id"),
        label: text("label"),
        name: text("name"),
        email: text("email"),
        signing: Signing::from_parts(&text("signing"), &text("key")).unwrap_or_default(),
        folders,
        global: false,
    }
}

/// `(kind, argument, owner)` of a save's error, for GDScript to word.
fn error_parts(err: &ProfileError) -> (&'static str, String, String) {
    match err {
        ProfileError::LabelMissing => ("label_missing", String::new(), String::new()),
        ProfileError::NameMissing => ("name_missing", String::new(), String::new()),
        ProfileError::EmailMissing => ("email_missing", String::new(), String::new()),
        ProfileError::KeyMissing => ("key_missing", String::new(), String::new()),
        ProfileError::LabelTaken(label) => ("label_taken", label.clone(), String::new()),
        ProfileError::FolderTaken { folder, label } => {
            ("folder_taken", folder.clone(), label.clone())
        }
        ProfileError::NotFound => ("not_found", String::new(), String::new()),
        ProfileError::NoFolder => ("no_folder", String::new(), String::new()),
        ProfileError::Config(why) => ("config", why.clone(), String::new()),
    }
}

fn job_id(job: Option<JobId>) -> i64 {
    job.map_or(-1, |id| i64::try_from(id).unwrap_or(i64::MAX))
}
