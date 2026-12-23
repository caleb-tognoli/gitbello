//! Stacked branches in the runtime (see [`crate::stack`]): reading every
//! stack, recording what the read inferred, the slower squash-merge check,
//! Stack on… and Remove from stack, and Push stack.
//!
//! What reads the stacks again: a refs read that found the refs changed (a
//! commit, a branch moved, created, renamed or deleted, a fetch), the end of
//! a link edit or a push, and [`Runtime::load_stacks`]. Status refreshes do
//! not, and neither does recording links: it writes only what changed, and
//! the config write it makes leaves the refs as they were.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::backend::ProgressSink;
use crate::ops::{is_shared_branch_name, AtomicPush};
use crate::stack::{
    build_stacks, default_base as stack_default_base, ontos, walk_tips, AncestryCheck, LinkEdit,
    MergeKind, Parent, PushAction, PushSkipReason, StackInput, StackPushItem, StackPushPlan,
    StackPushResult, StackPushSkip, Stacks, STACK_WALK_LIMIT,
};

pub const READ_STACKS_JOB_LABEL: &str = "read stacks";
pub const RECORD_STACK_LINKS_JOB_LABEL: &str = "record stack links";
pub const CHECK_STACKS_MERGED_JOB_LABEL: &str = "check stacks merged";
pub const SET_STACK_PARENT_JOB_LABEL: &str = "stack on";
pub const REMOVE_FROM_STACK_JOB_LABEL: &str = "remove from stack";
pub const STACK_PUSH_PLAN_JOB_LABEL: &str = "plan stack push";
pub const PUSH_STACK_JOB_LABEL: &str = "push stack";

/// Pushes remembered, per repository.
const MAX_STACK_PUSHES: usize = 20;

/// The stacks of one repository and the jobs that keep them.
#[derive(Default)]
pub(super) struct StackState {
    stacks: Option<Stacks>,
    /// Someone asked for the stacks: they are read again when refs change.
    wanted: bool,
    /// The refs changed since the last read.
    stale: bool,
    read_job: Option<JobId>,
    record_job: Option<JobId>,
    /// The squash check's answers (true: merged by content) by base and
    /// commit (see [`squash_key`]): asked again only when either moves.
    squash: HashMap<String, bool>,
    merged_job: Option<JobId>,
    /// The squash keys `merged_job` asks about: the other worktrees of the
    /// repository wait for its answers instead of asking again.
    asking: HashSet<String>,
    plan: Option<StackPushPlan>,
    plan_job: Option<JobId>,
    pushed: Vec<(JobId, StackPushResult)>,
}

impl StackState {
    /// A refs read found them changed.
    pub(super) fn refs_changed(&mut self) {
        self.stale = true;
    }

    /// A fetch finished: the stacks are read again (a base that moved has
    /// its squash merges looked for again).
    pub(super) fn fetched(&mut self) {
        self.stale = true;
    }
}

impl RepoState {
    /// The stacks as last read ([`Runtime::load_stacks`]).
    pub fn stacks(&self) -> Option<&Stacks> {
        self.stack.stacks.as_ref()
    }

    /// The plan of the last [`Runtime::load_stack_push_plan`].
    pub fn stack_push_plan(&self) -> Option<&StackPushPlan> {
        self.stack.plan.as_ref()
    }

    /// What push job `job` did, once it finished.
    pub fn stack_pushed(&self, job: JobId) -> Option<&StackPushResult> {
        self.stack
            .pushed
            .iter()
            .find(|(id, _)| *id == job)
            .map(|(_, r)| r)
    }

    /// The local default branch (`main`), for telling bases from members.
    pub fn local_default(&self) -> Option<String> {
        let base = self.default_base()?;
        Some(
            self.split_remote_branch(&base)
                .map(|r| r.branch)
                .unwrap_or(base),
        )
    }

    /// The parent a gitbello create links the new branch to: the local
    /// branch `start` names (`HEAD`: the current one), unless it is a base.
    pub(super) fn created_parent(&self, start: &str) -> Option<String> {
        let name = match start {
            "HEAD" => self.current_branch()?.to_owned(),
            other => other
                .strip_prefix("refs/heads/")
                .unwrap_or(other)
                .to_owned(),
        };
        self.branch(&name)?;
        (!self.is_stack_base(&name)).then_some(name)
    }

    /// Whether `branch` is a base stacks go on rather than a member: the
    /// default branch, a shared-looking name (`develop`) or a stack's base.
    pub fn is_stack_base(&self, branch: &str) -> bool {
        is_shared_branch_name(branch)
            || self.local_default().as_deref() == Some(branch)
            || self
                .stack
                .stacks
                .as_ref()
                .is_some_and(|s| s.stacks.iter().any(|stack| stack.base == branch))
    }
}

impl Runtime {
    /// Reads every stack (and keeps them read as refs change); the result is
    /// [`RepoState::stacks`]. What the read inferred is then recorded, and
    /// squash merges are looked for where a base or a tip moved. Label
    /// [`READ_STACKS_JOB_LABEL`].
    pub fn load_stacks(&mut self, key: &Path) -> Option<JobId> {
        let state = self.repos.get_mut(key)?;
        state.stack.wanted = true;
        if let Some(old) = state.stack.read_job.take() {
            self.scheduler.cancel(old);
        }
        self.submit_stack_read(key)
    }

    /// Reads the stacks from the refs as last read (none yet: once they
    /// arrive).
    fn submit_stack_read(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key).filter(|s| s.is_ready())?;
        let (Some(refs), Some(paths)) = (state.refs.clone(), state.paths.clone()) else {
            state.stack.stale = true;
            return None;
        };
        state.stack.stale = false;
        let job = self
            .scheduler
            .submit(JobSpec::read(key, READ_STACKS_JOB_LABEL, move |ctx| {
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                read_stacks_from(backend, &toplevel, &refs, &paths.common_dir, cancel)
                    .map(|s| JobOutput::Stacks(Box::new(s)))
            }));
        state.stack.read_job = Some(job);
        Some(job)
    }

    /// Links `branch` to `parent` by hand (Stack on…): refused when it would
    /// make a cycle; on a parent its history lacks, the old parent tip is
    /// where they meet, so the branch reads as out of date. Label
    /// [`SET_STACK_PARENT_JOB_LABEL`].
    pub fn set_stack_parent(&self, key: &Path, branch: &str, parent: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key).filter(|s| s.is_ready())?;
        let (branch, parent) = (branch.to_owned(), parent.to_owned());
        Some(self.scheduler.submit(JobSpec::write(
            key,
            SET_STACK_PARENT_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, branch.as_str()));
                set_stack_parent_job(
                    ctx.backend(),
                    &toplevel,
                    &branch,
                    &parent,
                    ctx.cancel_token(),
                )
                .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Takes `branch` out of its stack (Remove from stack): the branches on
    /// it move onto its parent, keeping the tip it recorded, and nothing
    /// infers its link again. Label [`REMOVE_FROM_STACK_JOB_LABEL`].
    pub fn remove_from_stack(&self, key: &Path, branch: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key).filter(|s| s.is_ready())?;
        let branch = branch.to_owned();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            REMOVE_FROM_STACK_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                ctx.about(Object::one(ObjectKind::Branch, branch.as_str()));
                remove_from_stack_job(ctx.backend(), &toplevel, &branch, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        )))
    }

    /// Works out what Push stack would do for the stack `branch` is in; the
    /// result is [`RepoState::stack_push_plan`]. Label
    /// [`STACK_PUSH_PLAN_JOB_LABEL`].
    pub fn load_stack_push_plan(&mut self, key: &Path, branch: &str) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key).filter(|s| s.is_ready())?;
        if let Some(old) = state.stack.plan_job.take() {
            self.scheduler.cancel(old);
        }
        state.stack.plan = None;
        let branch = branch.to_owned();
        let job =
            self.scheduler
                .submit(JobSpec::read(key, STACK_PUSH_PLAN_JOB_LABEL, move |ctx| {
                    plan_stack_push(ctx.backend(), &toplevel, &branch, ctx.cancel_token())
                        .map(|p| JobOutput::StackPushPlan(Box::new(p)))
                }));
        state.stack.plan_job = Some(job);
        Some(job)
    }

    /// Pushes what `plan` lists, all or nothing per remote; `None` when it
    /// lists nothing. The result is [`RepoState::stack_pushed`]. Label
    /// [`PUSH_STACK_JOB_LABEL`].
    pub fn push_stack(&self, key: &Path, plan: StackPushPlan) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        self.repos.get(key).filter(|s| s.is_ready())?;
        if plan.items.is_empty() {
            return None;
        }
        let refresh = RefreshSet::EMPTY
            .with(RefreshKind::Refs)
            .with(RefreshKind::Status);
        Some(self.scheduler.submit(JobSpec::write(
            key,
            PUSH_STACK_JOB_LABEL,
            refresh,
            move |ctx| {
                let branches: Vec<&str> = plan.items.iter().map(|i| i.branch.as_str()).collect();
                ctx.about(Object::many(ObjectKind::Branch, &branches));
                let progress = || -> ProgressSink { Box::new(ctx.progress_sink()) };
                push_stack_job(
                    ctx.backend(),
                    &toplevel,
                    &plan,
                    &progress,
                    ctx.cancel_token(),
                )
                .map(|r| JobOutput::StackPushed(Box::new(r)))
            },
        )))
    }

    /// Reads the stacks again where they are wanted and the refs changed.
    pub(super) fn advance_stacks(&mut self) {
        let due: Vec<PathBuf> = self
            .repos
            .iter()
            .filter(|(_, s)| s.stack.wanted && s.stack.stale && s.stack.read_job.is_none())
            .filter(|(_, s)| s.is_ready())
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            self.submit_stack_read(&key);
        }
    }

    /// Keeps the stack jobs' results; their job events go out as usual.
    pub(super) fn apply_stack_event(
        &mut self,
        job: JobId,
        label: &str,
        kind: &EventKind,
        repo: &Path,
    ) {
        let Some(state) = self.repos.get_mut(repo) else {
            return;
        };
        if !matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
            return;
        }
        match label {
            READ_STACKS_JOB_LABEL if state.stack.read_job == Some(job) => {
                state.stack.read_job = None;
                if let EventKind::Finished(Ok(JobOutput::Stacks(stacks))) = kind {
                    let stacks = stacks.as_ref().clone();
                    self.take_stacks(repo, stacks);
                }
            }
            CHECK_STACKS_MERGED_JOB_LABEL if state.stack.merged_job == Some(job) => {
                state.stack.merged_job = None;
                state.stack.asking.clear();
                let found = match kind {
                    EventKind::Finished(Ok(JobOutput::StacksMerged(found))) => {
                        Some(found.as_ref().clone())
                    }
                    _ => None,
                };
                self.share_squash(repo, found);
            }
            RECORD_STACK_LINKS_JOB_LABEL if state.stack.record_job == Some(job) => {
                state.stack.record_job = None;
                if let (EventKind::Finished(Ok(_)), Some(stacks)) = (kind, &mut state.stack.stacks)
                {
                    stacks.pending.clear();
                }
            }
            STACK_PUSH_PLAN_JOB_LABEL if state.stack.plan_job == Some(job) => {
                state.stack.plan_job = None;
                if let EventKind::Finished(Ok(JobOutput::StackPushPlan(plan))) = kind {
                    state.stack.plan = Some(plan.as_ref().clone());
                }
            }
            SET_STACK_PARENT_JOB_LABEL | REMOVE_FROM_STACK_JOB_LABEL => {
                // The links live in the repository's config: every worktree
                // reads them again.
                for key in self.stack_siblings(repo) {
                    if let Some(sibling) = self.repos.get_mut(&key) {
                        sibling.stack.stale = true;
                    }
                }
            }
            PUSH_STACK_JOB_LABEL => {
                state.stack.stale = true;
                if let EventKind::Finished(Ok(JobOutput::StackPushed(result))) = kind {
                    let pushed = &mut state.stack.pushed;
                    pushed.push((job, result.as_ref().clone()));
                    let excess = pushed.len().saturating_sub(MAX_STACK_PUSHES);
                    pushed.drain(..excess);
                }
            }
            _ => {}
        }
    }

    /// The worktrees of `key`'s repository that are open, `key` included.
    fn stack_siblings(&self, key: &Path) -> Vec<PathBuf> {
        let common = self
            .repos
            .get(key)
            .and_then(|s| s.paths.as_ref())
            .map(|p| p.common_dir.clone());
        let Some(common) = common else {
            return vec![key.to_path_buf()];
        };
        self.repos
            .iter()
            .filter(|(_, s)| s.paths.as_ref().is_some_and(|p| p.common_dir == common))
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Keeps a read's stacks with every squash answer the repository's
    /// worktrees know, records what it inferred and asks what nobody has.
    fn take_stacks(&mut self, repo: &Path, mut stacks: Stacks) {
        let siblings = self.stack_siblings(repo);
        let known: Vec<(String, bool)> = siblings
            .iter()
            .filter(|k| k.as_path() != repo)
            .filter_map(|k| self.repos.get(k))
            .flat_map(|s| s.stack.squash.iter().map(|(k, v)| (k.clone(), *v)))
            .collect();
        let Some(state) = self.repos.get_mut(repo) else {
            return;
        };
        state.stack.squash.extend(known);
        let ontos: Vec<&str> = stacks.stacks.iter().map(|s| s.onto_oid.as_str()).collect();
        state
            .stack
            .squash
            .retain(|key, _| ontos.iter().any(|o| key.starts_with(o)));
        apply_squash(&mut stacks, &state.stack.squash);
        stacks.squash_checked = squash_candidates(&stacks, &state.stack.squash).is_empty();
        state.stack.stacks = Some(stacks);
        self.record_pending(repo);
        self.ask_squash(repo);
    }

    /// Runs the squash check on what `repo`'s stacks still lack, leaving
    /// out what another worktree of the repository is asking already.
    fn ask_squash(&mut self, repo: &Path) {
        let others: HashSet<String> = self
            .stack_siblings(repo)
            .iter()
            .filter(|k| k.as_path() != repo)
            .filter_map(|k| self.repos.get(k))
            .flat_map(|s| s.stack.asking.iter().cloned())
            .collect();
        let Some(state) = self.repos.get(repo) else {
            return;
        };
        let Some(stacks) = &state.stack.stacks else {
            return;
        };
        let tips: Vec<SquashTip> = squash_candidates(stacks, &state.stack.squash)
            .into_iter()
            .filter(|(_, _, key)| !others.contains(key))
            .collect();
        let asked = state.stack.merged_job.is_some()
            && tips
                .iter()
                .all(|(_, _, key)| state.stack.asking.contains(key));
        if !tips.is_empty() && !asked {
            self.submit_merged_check(repo, tips);
        }
    }

    /// Hands a squash check's answers to every worktree of the repository
    /// (none when it was cancelled), then asks what is still unknown.
    fn share_squash(&mut self, repo: &Path, found: Option<HashMap<String, bool>>) {
        let siblings = self.stack_siblings(repo);
        for key in &siblings {
            let Some(state) = self.repos.get_mut(key) else {
                continue;
            };
            let stack = &mut state.stack;
            if let Some(found) = &found {
                stack
                    .squash
                    .extend(found.iter().map(|(k, v)| (k.clone(), *v)));
            }
            if let Some(stacks) = &mut stack.stacks {
                apply_squash(stacks, &stack.squash);
                stacks.squash_checked = squash_candidates(stacks, &stack.squash).is_empty();
            }
        }
        self.record_pending(repo);
        for key in siblings.iter().filter(|k| k.as_path() != repo) {
            self.ask_squash(key);
        }
    }

    /// Records what the last read found, unless a record is running.
    fn record_pending(&mut self, key: &Path) {
        let Some(toplevel) = self.toplevel_of(key) else {
            return;
        };
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if state.stack.record_job.is_some() {
            return;
        }
        let edits = match &state.stack.stacks {
            Some(stacks) if !stacks.pending.is_empty() => stacks.pending.clone(),
            _ => return,
        };
        let job = self.scheduler.submit(JobSpec::write(
            key,
            RECORD_STACK_LINKS_JOB_LABEL,
            RefreshSet::EMPTY,
            move |ctx| {
                record_stack_links(ctx.backend(), &toplevel, &edits, ctx.cancel_token())
                    .map(|()| JobOutput::Done)
            },
        ));
        state.stack.record_job = Some(job);
    }

    fn submit_merged_check(&mut self, key: &Path, tips: Vec<SquashTip>) {
        let Some(toplevel) = self.toplevel_of(key) else {
            return;
        };
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        if let Some(old) = state.stack.merged_job.take() {
            self.scheduler.cancel(old);
        }
        state.stack.asking = tips.iter().map(|(_, _, key)| key.clone()).collect();
        let job = self.scheduler.submit(JobSpec::read(
            key,
            CHECK_STACKS_MERGED_JOB_LABEL,
            move |ctx| {
                check_merged(ctx.backend(), &toplevel, &tips, ctx.cancel_token())
                    .map(|found| JobOutput::StacksMerged(Box::new(found)))
            },
        ));
        state.stack.merged_job = Some(job);
    }
}

/// Asks git the ancestry the walk cannot answer.
struct GitAncestry<'a> {
    backend: &'a dyn GitBackend,
    toplevel: &'a Path,
    cancel: &'a CancelToken,
}

impl AncestryCheck for GitAncestry<'_> {
    fn is_ancestor(&mut self, ancestor: &str, of: &str) -> Result<bool, GitError> {
        match self
            .backend
            .is_ancestor(self.toplevel, ancestor, of, self.cancel)
        {
            // A commit no longer there (gc'd after a rewrite) is in nothing.
            Err(err) if err.kind != GitErrorKind::Cancelled && err.exit_code == Some(128) => {
                Ok(false)
            }
            other => other,
        }
    }

    fn merge_base(&mut self, a: &str, b: &str) -> Result<Option<String>, GitError> {
        self.backend
            .stack_merge_base(self.toplevel, a, b, self.cancel)
    }
}

/// The default remote as the refs show it: `origin`, else the first one.
fn default_remote(refs: &[Ref]) -> Option<String> {
    let mut remotes: Vec<&str> = refs
        .iter()
        .filter_map(|r| match &r.kind {
            RefKind::RemoteBranch { remote } => Some(remote.as_str()),
            _ => None,
        })
        .collect();
    remotes.sort_unstable();
    remotes.dedup();
    remotes
        .iter()
        .find(|r| **r == "origin")
        .or_else(|| remotes.first())
        .map(|r| (*r).to_owned())
}

/// Reads every stack of the repository at `toplevel`, reading its refs
/// first (see [`read_stacks_from`]).
pub fn read_stacks(
    backend: &dyn GitBackend,
    toplevel: &Path,
    cancel: &CancelToken,
) -> Result<Stacks, GitError> {
    let refs = backend.refs(toplevel, cancel)?;
    let paths = backend.repo_paths(toplevel, cancel)?;
    read_stacks_from(backend, toplevel, &refs, &paths.common_dir, cancel)
}

/// Reads every stack from `refs` as last read: two git processes whatever
/// the number of branches (the link config and the ancestry walk; a third
/// for `init.defaultBranch` without a remote), the reflogs read as files
/// under `common_dir`. Read-only: what it infers is in [`Stacks::pending`].
pub fn read_stacks_from(
    backend: &dyn GitBackend,
    toplevel: &Path,
    refs: &[Ref],
    common_dir: &Path,
    cancel: &CancelToken,
) -> Result<Stacks, GitError> {
    let links = backend.stack_links(toplevel, cancel)?;
    let branches: Vec<String> = refs
        .iter()
        .filter(|r| r.kind == RefKind::Branch)
        .map(|r| r.short_name.clone())
        .collect();
    let local: HashSet<&str> = branches.iter().map(String::as_str).collect();
    let remote_branch = |name: &str| {
        refs.iter()
            .any(|r| r.short_name == name && r.kind != RefKind::Branch)
    };
    // A link naming a branch that is gone: look for its rename.
    let renames = links.iter().any(|l| {
        l.parent
            .as_deref()
            .is_some_and(|p| !p.is_empty() && !local.contains(p) && !remote_branch(p))
    });
    let reflogs = backend.stack_reflogs(toplevel, common_dir, &branches, renames, cancel)?;
    let tips = walk_tips(refs, &links, &reflogs);
    if tips.is_empty() {
        return Ok(Stacks::default());
    }
    let remote = default_remote(refs);
    let remote_base = crate::worktrees::default_base(refs, remote.as_deref());
    let fallback = if remote_base.is_none() {
        backend.global_default_branch(cancel)?
    } else {
        None
    };
    let default = stack_default_base(refs, remote_base.as_deref(), fallback.as_deref());
    let bases = ontos(refs, &links, &reflogs, &default);
    let exclude: Vec<String> = bases.iter().flat_map(|(_, e)| e.iter().cloned()).collect();
    let walk = backend.stack_walk(toplevel, &tips, &exclude, STACK_WALK_LIMIT, cancel)?;
    let input = StackInput {
        refs,
        links: &links,
        reflogs: &reflogs,
        default_base: &default,
        walk: &walk,
        single_base: bases.len() == 1,
    };
    let mut check = GitAncestry {
        backend,
        toplevel,
        cancel,
    };
    build_stacks(&input, &mut check)
}

/// A tip for the squash check: the bases, the tip and its [`squash_key`].
type SquashTip = (Vec<String>, String, String);

/// The squash cache's key of `tip` against a stack's onto at `onto_oid`.
fn squash_key(onto_oid: &str, tip: &str) -> String {
    format!("{onto_oid} {tip}")
}

/// What the squash check still has to look at: each member not merged as
/// far as is known, and each gone parent's last seen tip, minus what
/// `known` answers. About six git processes each.
fn squash_candidates(stacks: &Stacks, known: &HashMap<String, bool>) -> Vec<SquashTip> {
    let mut out: Vec<SquashTip> = Vec::new();
    for stack in &stacks.stacks {
        let mut bases = vec![stack.onto.clone()];
        if stack.base != stack.onto {
            bases.push(stack.base.clone());
        }
        for member in &stack.members {
            let mut tips = Vec::new();
            if member.state.merged.is_none() {
                tips.push(member.tip.clone());
            }
            if member.state.parent_missing {
                tips.extend(member.parent_tip.clone());
            }
            for tip in tips {
                let key = squash_key(&stack.onto_oid, &tip);
                if !known.contains_key(&key) && !out.iter().any(|(_, _, k)| *k == key) {
                    out.push((bases.clone(), tip, key));
                }
            }
        }
    }
    out
}

/// The squash check of each tip: whether its bases have the tip's change
/// (in one commit, or commit by commit), by [`squash_key`].
fn check_merged(
    backend: &dyn GitBackend,
    toplevel: &Path,
    tips: &[SquashTip],
    cancel: &CancelToken,
) -> Result<HashMap<String, bool>, GitError> {
    let mut found = HashMap::new();
    let mut by_bases: Vec<(&Vec<String>, Vec<String>, Vec<String>)> = Vec::new();
    for (bases, tip, key) in tips {
        match by_bases.iter_mut().find(|(b, _, _)| *b == bases) {
            Some((_, list, keys)) => {
                list.push(tip.clone());
                keys.push(key.clone());
            }
            None => by_bases.push((bases, vec![tip.clone()], vec![key.clone()])),
        }
    }
    for (bases, list, keys) in by_bases {
        let merges =
            backend.merged_by_content(toplevel, bases, &list, CONTENT_MERGE_LIMIT, cancel)?;
        for (key, merge) in keys.into_iter().zip(merges) {
            found.insert(key, merge.missing == 0);
        }
    }
    Ok(found)
}

/// Fills in what the squash check found: merged members and the branches
/// below them (a branch's change holds theirs: a stack squash merged whole
/// shows on its top only), their children's merged parent, and gone parents
/// (merged; else the link is forgotten and the branch stays a bottom).
fn apply_squash(stacks: &mut Stacks, known: &HashMap<String, bool>) {
    let mut forget = Vec::new();
    for stack in &mut stacks.stacks {
        let onto = stack.onto_oid.clone();
        let mut below: Vec<String> = Vec::new();
        for member in &mut stack.members {
            if member.state.merged.is_none()
                && known.get(&squash_key(&onto, &member.tip)) == Some(&true)
            {
                member.state.merged = Some(MergeKind::Squash);
                if let Parent::Branch(parent) = &member.parent {
                    below.push(parent.clone());
                }
            }
        }
        while let Some(name) = below.pop() {
            let Some(member) = stack.members.iter_mut().find(|m| m.branch == name) else {
                continue;
            };
            if member.state.merged.is_none() {
                member.state.merged = Some(MergeKind::Squash);
                if let Parent::Branch(parent) = &member.parent {
                    below.push(parent.clone());
                }
            }
        }
        let merged: HashMap<String, Option<MergeKind>> = stack
            .members
            .iter()
            .map(|m| (m.branch.clone(), m.state.merged))
            .collect();
        for member in &mut stack.members {
            match &member.parent {
                Parent::Branch(parent) => {
                    if member.state.parent_merged.is_none() {
                        member.state.parent_merged = merged.get(parent).copied().flatten();
                    }
                }
                Parent::Gone(_) if member.state.parent_missing => {
                    let key = member.parent_tip.as_ref().map(|t| squash_key(&onto, t));
                    match key.and_then(|k| known.get(&k)) {
                        Some(true) => {
                            member.state.parent_missing = false;
                            member.state.parent_merged = Some(MergeKind::Squash);
                        }
                        Some(false) => {
                            member.state.parent_missing = false;
                            member.parent = Parent::Base;
                            member.parent_tip = None;
                            forget.push(member.branch.clone());
                        }
                        None => {}
                    }
                }
                _ => {}
            }
        }
    }
    for branch in forget {
        if !stacks.pending.iter().any(|e| e.branch() == branch) {
            stacks.pending.push(LinkEdit::Forget { branch });
        }
    }
}

/// Reads the stacks and runs the squash check on them (the CLI's `stack
/// --squash`, and what a fetch triggers in the app).
pub fn check_stacks_merged(
    backend: &dyn GitBackend,
    toplevel: &Path,
    stacks: &mut Stacks,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let tips = squash_candidates(stacks, &HashMap::new());
    let found = check_merged(backend, toplevel, &tips, cancel)?;
    apply_squash(stacks, &found);
    stacks.squash_checked = true;
    Ok(())
}

/// Writes `edits` to the config (what a read inferred, tips that moved on,
/// repaired renames, forgotten links).
pub fn record_stack_links(
    backend: &dyn GitBackend,
    toplevel: &Path,
    edits: &[LinkEdit],
    cancel: &CancelToken,
) -> Result<(), GitError> {
    if edits.is_empty() {
        return Ok(());
    }
    backend.write_stack_links(toplevel, edits, cancel)
}

fn not_found(what: &str, name: &str) -> GitError {
    GitError::new(
        what,
        GitErrorKind::Other,
        format!("error: branch '{name}' not found"),
    )
}

/// The work of [`Runtime::set_stack_parent`].
pub fn set_stack_parent_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: &str,
    parent: &str,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let label = SET_STACK_PARENT_JOB_LABEL;
    let tip = backend
        .resolve(toplevel, &format!("refs/heads/{branch}"), cancel)?
        .ok_or_else(|| not_found(label, branch))?;
    let parent_tip = backend
        .resolve(toplevel, &format!("refs/heads/{parent}"), cancel)?
        .ok_or_else(|| not_found(label, parent))?;
    if branch == parent {
        return Err(GitError::new(
            label,
            GitErrorKind::Other,
            "A branch cannot sit on itself",
        ));
    }
    // A cycle: the parent sits on the branch, directly or further down.
    let stacks = read_stacks(backend, toplevel, cancel)?;
    if let Some(stack) = stacks.stack_of(parent) {
        let mut at = Some(parent.to_owned());
        let mut steps = 0;
        while let Some(name) = at {
            if name == branch {
                return Err(GitError::new(
                    label,
                    GitErrorKind::Other,
                    format!("{parent} already sits on {branch}"),
                ));
            }
            at = match stack.member(&name).map(|m| &m.parent) {
                Some(Parent::Branch(p)) => Some(p.clone()),
                _ => None,
            };
            steps += 1;
            if steps > stack.members.len() {
                break;
            }
        }
    }
    let seen = if backend.is_ancestor(toplevel, &parent_tip, &tip, cancel)? {
        parent_tip
    } else {
        backend
            .stack_merge_base(toplevel, &parent_tip, &tip, cancel)?
            .ok_or_else(|| {
                GitError::new(
                    label,
                    GitErrorKind::Other,
                    format!("{branch} and {parent} share no history"),
                )
            })?
    };
    let edit = LinkEdit::Set {
        branch: branch.to_owned(),
        parent: parent.to_owned(),
        tip: seen,
    };
    backend.write_stack_links(toplevel, &[edit], cancel)
}

/// The work of [`Runtime::remove_from_stack`].
pub fn remove_from_stack_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: &str,
    cancel: &CancelToken,
) -> Result<(), GitError> {
    let stacks = read_stacks(backend, toplevel, cancel)?;
    let mut edits = vec![LinkEdit::Remove {
        branch: branch.to_owned(),
    }];
    if let Some(member) = stacks.member(branch) {
        for child in &member.children {
            edits.push(match (&member.parent, &member.parent_tip) {
                (Parent::Branch(parent), Some(tip)) => LinkEdit::Set {
                    branch: child.clone(),
                    parent: parent.clone(),
                    tip: tip.clone(),
                },
                // On the base: the child becomes a bottom.
                _ => LinkEdit::Forget {
                    branch: child.clone(),
                },
            });
        }
    }
    backend.write_stack_links(toplevel, &edits, cancel)
}

/// Links a branch gitbello just created from local branch `parent` (New
/// branch, New worktree from a branch), at the parent's tip. A failure is
/// not the create's: the read infers it again from the creation entry.
pub fn link_created_branch(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: &str,
    parent: &str,
    cancel: &CancelToken,
) {
    let Ok(Some(tip)) = backend.resolve(toplevel, &format!("refs/heads/{parent}"), cancel) else {
        return;
    };
    let edit = LinkEdit::Set {
        branch: branch.to_owned(),
        parent: parent.to_owned(),
        tip,
    };
    let _ = backend.write_stack_links(toplevel, &[edit], cancel);
}

/// `(remote, branch on the remote)` of upstream `refs/remotes/<remote>/<b>`,
/// the longest matching remote name winning.
fn split_upstream(upstream: &str, remotes: &[String]) -> Option<(String, String)> {
    let short = upstream.strip_prefix("refs/remotes/")?;
    let remote = remotes
        .iter()
        .filter(|r| short.len() > r.len() + 1 && short.starts_with(r.as_str()))
        .filter(|r| short[r.len()..].starts_with('/'))
        .max_by_key(|r| r.len())?;
    Some((remote.clone(), short[remote.len() + 1..].to_owned()))
}

/// What Push stack would do for every branch of the stack `branch` is in,
/// bottom up: plain pushes, publishes, force pushes pinned to where the last
/// fetch saw the remote branch, and what is skipped and why.
pub fn plan_stack_push(
    backend: &dyn GitBackend,
    toplevel: &Path,
    branch: &str,
    cancel: &CancelToken,
) -> Result<StackPushPlan, GitError> {
    let stacks = read_stacks(backend, toplevel, cancel)?;
    let stack = stacks.stack_of(branch).ok_or_else(|| {
        GitError::new(
            STACK_PUSH_PLAN_JOB_LABEL,
            GitErrorKind::Other,
            format!("{branch} is not in a stack"),
        )
    })?;
    let mut plan = StackPushPlan {
        branch: branch.to_owned(),
        ..StackPushPlan::default()
    };
    let skip = |plan: &mut StackPushPlan, branch: &str, reason: PushSkipReason| {
        plan.skipped.push(StackPushSkip {
            branch: branch.to_owned(),
            reason,
        });
    };
    let remotes: Vec<String> = backend
        .remotes(toplevel, cancel)?
        .into_iter()
        .map(|r| r.name)
        .collect();
    if remotes.is_empty() {
        for member in &stack.members {
            skip(&mut plan, &member.branch, PushSkipReason::NoRemote);
        }
        return Ok(plan);
    }
    let refs = backend.refs(toplevel, cancel)?;
    let remote_tip = |full: &str| {
        refs.iter()
            .find(|r| r.name == full)
            .map(|r| r.target.clone())
    };
    let default = remotes
        .iter()
        .find(|r| *r == "origin")
        .unwrap_or(&remotes[0])
        .clone();
    // A worktree mid-operation on a member (a rebase shows it detached).
    let mut busy: HashMap<String, crate::repo::Operation> = HashMap::new();
    for wt in backend.worktrees(toplevel, cancel)? {
        if wt.bare || wt.prunable.is_some() {
            continue;
        }
        if let Some(details) = backend.operation_details(&wt.path, cancel)? {
            if let Some(name) = details
                .head_name
                .or_else(|| wt.branch_name().map(str::to_owned))
            {
                busy.insert(name, details.kind);
            }
        }
    }
    // Branches it would publish: merged by content (a squash-merged branch
    // whose remote branch was deleted) are left out.
    let publishing: Vec<&crate::stack::StackMember> = stack
        .members
        .iter()
        .filter(|m| m.state.merged.is_none())
        .filter(|m| m.tracking.gone || m.upstream.as_deref().and_then(remote_tip).is_none())
        .collect();
    let mut squashed: HashSet<String> = HashSet::new();
    if !publishing.is_empty() {
        let mut bases = vec![stack.onto.clone()];
        if stack.base != stack.onto {
            bases.push(stack.base.clone());
        }
        let tips: Vec<String> = publishing
            .iter()
            .map(|m| format!("refs/heads/{}", m.branch))
            .collect();
        let merges =
            backend.merged_by_content(toplevel, &bases, &tips, CONTENT_MERGE_LIMIT, cancel)?;
        for (member, merge) in publishing.iter().zip(merges) {
            if merge.missing == 0 {
                squashed.insert(member.branch.clone());
            }
        }
    }
    for member in &stack.members {
        let name = &member.branch;
        if let Some(op) = busy.get(name) {
            skip(&mut plan, name, PushSkipReason::Operation(*op));
            continue;
        }
        if let Some(kind) = member.state.merged {
            skip(&mut plan, name, PushSkipReason::Merged(kind));
            continue;
        }
        if squashed.contains(name) {
            skip(&mut plan, name, PushSkipReason::Merged(MergeKind::Squash));
            continue;
        }
        let upstream = member.upstream.as_deref();
        let upstream_oid = upstream
            .filter(|_| !member.tracking.gone)
            .and_then(remote_tip);
        let target = upstream.and_then(|u| split_upstream(u, &remotes));
        let Some(upstream_oid) = upstream_oid else {
            let (remote, remote_branch) = target.unwrap_or_else(|| (default.clone(), name.clone()));
            plan.items.push(StackPushItem {
                branch: name.clone(),
                remote,
                remote_branch,
                action: PushAction::Publish,
                commits: member.ahead_of_parent,
            });
            continue;
        };
        let Some((remote, remote_branch)) = target else {
            continue;
        };
        let (ahead, behind) = (member.tracking.ahead, member.tracking.behind);
        let action = match (ahead > 0, behind > 0) {
            (false, false) => {
                skip(&mut plan, name, PushSkipReason::UpToDate);
                continue;
            }
            (true, false) => PushAction::Push,
            (false, true) => {
                skip(&mut plan, name, PushSkipReason::Behind);
                continue;
            }
            (true, true) => {
                let full = format!("refs/heads/{name}");
                if backend.rewrote_upstream(toplevel, &full, &upstream_oid, &member.tip, cancel)? {
                    PushAction::Force {
                        expected: upstream_oid,
                    }
                } else {
                    skip(&mut plan, name, PushSkipReason::Diverged);
                    continue;
                }
            }
        };
        plan.items.push(StackPushItem {
            branch: name.clone(),
            remote,
            remote_branch,
            action,
            commits: ahead,
        });
    }
    Ok(plan)
}

/// The work of [`Runtime::push_stack`]: one `git push --atomic` per remote,
/// leases pinned to the plan's commits. A refusal fails that remote's whole
/// push, naming the branches refused.
pub fn push_stack_job(
    backend: &dyn GitBackend,
    toplevel: &Path,
    plan: &StackPushPlan,
    progress: &dyn Fn() -> ProgressSink,
    cancel: &CancelToken,
) -> Result<StackPushResult, GitError> {
    let mut remotes: Vec<&str> = Vec::new();
    for item in &plan.items {
        if !remotes.contains(&item.remote.as_str()) {
            remotes.push(&item.remote);
        }
    }
    let mut pushed = Vec::new();
    for remote in remotes {
        let items: Vec<&StackPushItem> = plan.items.iter().filter(|i| i.remote == remote).collect();
        let spec = AtomicPush {
            remote: remote.to_owned(),
            refspecs: items
                .iter()
                .map(|i| format!("refs/heads/{}:refs/heads/{}", i.branch, i.remote_branch))
                .collect(),
            leases: items
                .iter()
                .filter_map(|i| match &i.action {
                    PushAction::Force { expected } => {
                        Some((format!("refs/heads/{}", i.remote_branch), expected.clone()))
                    }
                    _ => None,
                })
                .collect(),
            set_upstream: items.iter().any(|i| i.action == PushAction::Publish),
        };
        if let Err(err) = backend.sync(toplevel, &SyncOp::PushAtomic(spec), progress(), cancel) {
            return Err(name_refused(err, &items));
        }
        pushed.extend(items.into_iter().cloned());
    }
    Ok(StackPushResult {
        pushed,
        skipped: plan.skipped.clone(),
    })
}

/// Puts the branches git refused (` ! [rejected] a -> a (stale info)`) on
/// the error's first line.
fn name_refused(mut err: GitError, items: &[&StackPushItem]) -> GitError {
    let refused: Vec<String> = err
        .stderr
        .lines()
        .filter(|l| l.trim_start().starts_with('!'))
        .filter(|l| l.contains("rejected"))
        .filter_map(|l| {
            let (_, rest) = l.split_once(']')?;
            let (from, _) = rest.trim().split_once(" -> ")?;
            let reason = l.rsplit_once('(').map(|(_, r)| r.trim_end_matches(')'));
            let branch = items.iter().find(|i| i.branch == from.trim())?;
            Some(match reason {
                Some(r) if r != "atomic push failed" => format!("{} ({r})", branch.branch),
                _ => branch.branch.clone(),
            })
        })
        .filter(|s| !s.ends_with("(atomic push failed)"))
        .collect();
    if !refused.is_empty() {
        err.stderr = format!("Refused: {}\n{}", refused.join(", "), err.stderr);
    }
    err
}
