//! Pushing branches by name and Create pull request for GDScript: a
//! branch's Push, Repository → Push ▸, and the new pull request page with
//! what is pushed first. Conversion and forwarding only
//! (`gitbello_core::runtime::Runtime::push_branches`,
//! `RepoState::pull_request`).

use godot::prelude::*;

use crate::convert::gstr;
use crate::repo_session::RepoSession;
use crate::runtime_cell;
use crate::stack::{job_id, push_plan, push_result, push_skip};

#[godot_api(secondary)]
impl RepoSession {
    /// The local branches only ahead of their upstream, A–Z:
    /// `[{branch, upstream, ahead}]` (Repository → Push ▸).
    #[func]
    fn push_candidates(&self) -> Array<VarDictionary> {
        runtime_cell::with(|rt| {
            rt.repo(self.key()).map(|s| {
                s.push_candidates()
                    .iter()
                    .map(|c| {
                        vdict! {
                            "branch" => &gstr(&c.branch),
                            "upstream" => &gstr(&c.upstream),
                            "ahead" => i64::from(c.ahead),
                        }
                    })
                    .collect()
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// What pushing `names` would do, as the refs last read show them:
    /// `{branch, items, skipped, …}` as `stack_push_plan`.
    #[func]
    fn branch_push_plan(&self, names: PackedStringArray) -> VarDictionary {
        let names: Vec<String> = names.as_slice().iter().map(|n| n.to_string()).collect();
        runtime_cell::with(|rt| {
            rt.repo(self.key())
                .map(|s| push_plan(&s.branch_push_plan(&names)))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Pushes local branches `names` (each to its upstream, or published to
    /// the default remote). Label `push branches`; what it did is
    /// `branches_pushed(job)`. -1 when none has anything to push.
    #[func]
    fn push_branches(&self, names: PackedStringArray) -> i64 {
        let names: Vec<String> = names.as_slice().iter().map(|n| n.to_string()).collect();
        job_id(runtime_cell::with(|rt| rt.push_branches(self.key(), &names)).flatten())
    }

    /// What push job `job` did: `{pushed, skipped}` as `stack_pushed`,
    /// empty until it finished.
    #[func]
    fn branches_pushed(&self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        runtime_cell::with(|rt| {
            rt.repo(self.key())
                .and_then(|s| s.branches_pushed(job).map(push_result))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Create pull request for local branch `branch` into `base` (empty:
    /// its stack parent, else the default branch; else a local branch or a
    /// remote-tracking `origin/main`): `{host, url, base, push: [branches
    /// pushed first], publish: [those of them not on the remote yet],
    /// blocked: {branch, reason} or empty}`; empty when there is no page.
    #[func]
    fn pull_request(&self, branch: GString, base: GString) -> VarDictionary {
        let (branch, base) = (branch.to_string(), base.to_string());
        let base = (!base.is_empty()).then_some(base.as_str());
        runtime_cell::with(|rt| {
            let pr = rt.repo(self.key())?.pull_request(&branch, base)?;
            let push: PackedStringArray = pr.push.items.iter().map(|i| gstr(&i.branch)).collect();
            let publish: PackedStringArray = pr
                .push
                .items
                .iter()
                .filter(|i| i.action == gitbello_core::stack::PushAction::Publish)
                .map(|i| gstr(&i.branch))
                .collect();
            Some(vdict! {
                "host" => pr.host.name(),
                "url" => &gstr(&pr.url),
                "base" => &gstr(&pr.base),
                "push" => &push,
                "publish" => &publish,
                "blocked" => &pr.blocked.as_ref().map(push_skip).unwrap_or_default(),
            })
        })
        .flatten()
        .unwrap_or_default()
    }
}
