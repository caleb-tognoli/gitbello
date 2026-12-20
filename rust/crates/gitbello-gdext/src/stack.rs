//! Stacked branches for GDScript: the stack bar's chain, Restack (check,
//! apply, undo, paused), Push stack and the link edits (Stack on…, Remove
//! from stack). Conversion and forwarding only; the stacks are read and kept
//! by the core runtime (`gitbello_core::runtime::Runtime::load_stacks`).

use std::path::{Path, PathBuf};

use gitbello_core::restack::{
    BlockReason, RestackBlocker, RestackCheck, RestackPaused, RestackScope, Restacked, RowState,
};
use gitbello_core::runtime::{
    CHECK_STACKS_MERGED_JOB_LABEL, CONTINUE_RESTACK_JOB_LABEL, READ_RESTACK_JOB_LABEL,
    READ_STACKS_JOB_LABEL, RESTACK_CHECK_JOB_LABEL, RESTACK_JOB_LABEL, STACK_PUSH_PLAN_JOB_LABEL,
    UNDO_RESTACK_JOB_LABEL,
};
use gitbello_core::stack::{
    MergeKind, Parent, PushAction, PushSkipReason, Stack, StackPushItem, StackPushPlan,
    StackPushResult, StackPushSkip,
};
use godot::prelude::*;

use crate::convert::{gstr, operation_id, path_str, to_i64};
use crate::repo_session::RepoSession;
use crate::runtime_cell;

#[godot_api(secondary)]
impl RepoSession {
    /// Reads the stacks and keeps them read as refs change, fetches end and
    /// links are edited; `stacks_changed()` follows each read.
    #[func]
    fn load_stacks(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_stacks(self.key())).flatten())
    }

    /// The stack bar of the checked-out branch (`stack_info`), empty when it
    /// is in no stack.
    #[func]
    fn stack(&self) -> VarDictionary {
        let branch = self
            .with_state(|s| s.current_branch().map(str::to_owned))
            .flatten()
            .unwrap_or_default();
        self.stack_of(&branch)
    }

    /// `branch`'s place in its stack, empty when it is in no stack (the base
    /// is not a member): `{branch, base, onto, up_to_date, squash_checked,
    /// chain: [member…] (bottom to top while each has one child),
    /// members: [branch names of the whole stack], worktrees: [their
    /// worktrees' paths]}`. A member is `{branch, tip, parent, current,
    /// ahead, merged ("plain", "squash" or ""), out_of_date, parent_merged,
    /// base_moved, up_to_date, worktree, upstream, others: [the other
    /// branches sitting on it, at a fork]}`.
    #[func]
    fn stack_info(&self, branch: GString) -> VarDictionary {
        self.stack_of(&branch.to_string())
    }

    /// Whether `branch` is a base stacks go on (the default branch, a
    /// shared-looking name or a stack's base) rather than a branch to stack.
    #[func]
    fn is_stack_base(&self, branch: GString) -> bool {
        self.with_state(|s| s.is_stack_base(&branch.to_string()))
            .unwrap_or(false)
    }

    /// Links `branch` to `parent` (Stack on…). Label `stack on`.
    #[func]
    fn set_stack_parent(&self, branch: GString, parent: GString) -> i64 {
        let (branch, parent) = (branch.to_string(), parent.to_string());
        job_id(runtime_cell::with(|rt| rt.set_stack_parent(self.key(), &branch, &parent)).flatten())
    }

    /// Takes `branch` out of its stack. Label `remove from stack`.
    #[func]
    fn remove_from_stack(&self, branch: GString) -> i64 {
        let branch = branch.to_string();
        job_id(runtime_cell::with(|rt| rt.remove_from_stack(self.key(), &branch)).flatten())
    }

    /// Checks what Restack would do for `branch`'s stack (`scope` `stack`, or
    /// `branch` for that branch alone); `restack_check_ready()` follows.
    #[func]
    fn load_restack_check(&self, branch: GString, scope: GString) -> i64 {
        let branch = branch.to_string();
        let scope = RestackScope::from_id(&scope.to_string()).unwrap_or_default();
        job_id(runtime_cell::with(|rt| rt.load_restack_check(self.key(), &branch, scope)).flatten())
    }

    /// The last check (`restack_check` below), empty until it arrived.
    #[func]
    fn restack_check(&self) -> VarDictionary {
        self.with_state(|s| s.restack_check().map(restack_check))
            .flatten()
            .unwrap_or_default()
    }

    /// Restacks as the last check found; -1 when it can't apply. Label
    /// `restack`; what it did is `restacked(job)`.
    #[func]
    fn restack(&self) -> i64 {
        job_id(
            runtime_cell::with(|rt| {
                let check = rt.repo(self.key())?.restack_check()?.clone();
                rt.restack(self.key(), check)
            })
            .flatten(),
        )
    }

    /// What Restack job `job` did (`restacked` below), empty until it
    /// finished or once undone.
    #[func]
    fn restacked(&self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        self.with_state(|s| {
            s.restacked(job)
                .map(|r| restacked(r, s.can_undo_restack(job)))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The newest Restack that finished here: `restacked` plus its `job`,
    /// empty when none.
    #[func]
    fn last_restack(&self) -> VarDictionary {
        self.with_state(|s| {
            s.last_restack().map(|(job, r)| {
                let mut out = restacked(r, s.can_undo_restack(job));
                out.set("job", i64::try_from(job).unwrap_or(i64::MAX));
                out
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Whether Undo can put back what Restack job `job` did.
    #[func]
    fn can_undo_restack(&self, job: i64) -> bool {
        u64::try_from(job).is_ok_and(|job| {
            self.with_state(|s| s.can_undo_restack(job))
                .unwrap_or(false)
        })
    }

    /// Puts back what Restack job `job` did. Label `undo restack`.
    #[func]
    fn undo_restack(&self, job: i64) -> i64 {
        let Ok(job) = u64::try_from(job) else {
            return -1;
        };
        job_id(runtime_cell::with(|rt| rt.undo_restack(self.key(), job)).flatten())
    }

    /// Reads whether a Restack of this repository is paused;
    /// `restack_paused_changed()` follows.
    #[func]
    fn load_restack_paused(&self) -> i64 {
        job_id(runtime_cell::with(|rt| rt.load_restack_paused(self.key())).flatten())
    }

    /// The paused Restack of this repository as last read in any of its
    /// worktrees: `{branch, worktree, oid, subject, started_in, onto (what
    /// the branch goes onto), remaining (the branches restacked after
    /// it)}`, empty when none.
    #[func]
    fn restack_paused(&self) -> VarDictionary {
        runtime_cell::with(|rt| rt.restack_paused(self.key()).map(restack_paused))
            .flatten()
            .unwrap_or_default()
    }

    /// Plans pushing `branch`'s stack; `stack_push_plan_ready()` follows.
    #[func]
    fn load_stack_push_plan(&self, branch: GString) -> i64 {
        let branch = branch.to_string();
        job_id(runtime_cell::with(|rt| rt.load_stack_push_plan(self.key(), &branch)).flatten())
    }

    /// The last plan: `{branch, items: [item…], skipped: [skip…], force:
    /// [branches needing a force push], needs_confirmation}`. An item is
    /// `{branch, remote, remote_branch, action ("push", "publish" or
    /// "force"), commits}`; a skip `{branch, reason, operation}`.
    #[func]
    fn stack_push_plan(&self) -> VarDictionary {
        self.with_state(|s| s.stack_push_plan().map(push_plan))
            .flatten()
            .unwrap_or_default()
    }

    /// Pushes as the last plan says, its force pushes left out with
    /// `skip_force`. Label `push stack`; what it did is `stack_pushed(job)`.
    /// -1 when nothing is left to push.
    #[func]
    fn push_stack(&self, skip_force: bool) -> i64 {
        job_id(
            runtime_cell::with(|rt| {
                let mut plan = rt.repo(self.key())?.stack_push_plan()?.clone();
                if skip_force {
                    plan.items
                        .retain(|i| !matches!(i.action, PushAction::Force { .. }));
                }
                rt.push_stack(self.key(), plan)
            })
            .flatten(),
        )
    }

    /// What push job `job` did: `{pushed: [item…], skipped: [skip…]}`,
    /// empty until it finished.
    #[func]
    fn stack_pushed(&self, job: i64) -> VarDictionary {
        let Ok(job) = u64::try_from(job) else {
            return VarDictionary::new();
        };
        self.with_state(|s| s.stack_pushed(job).map(push_result))
            .flatten()
            .unwrap_or_default()
    }
}

impl RepoSession {
    fn with_state<R>(&self, f: impl FnOnce(&gitbello_core::runtime::RepoState) -> R) -> Option<R> {
        runtime_cell::with(|rt| rt.repo(self.key()).map(f)).flatten()
    }

    fn stack_of(&self, branch: &str) -> VarDictionary {
        if branch.is_empty() {
            return VarDictionary::new();
        }
        self.with_state(|s| {
            let stacks = s.stacks()?;
            let stack = stacks.stack_of(branch)?;
            let current = s.current_branch().unwrap_or_default();
            Some(stack_info(stack, branch, current, stacks.squash_checked))
        })
        .flatten()
        .unwrap_or_default()
    }
}

/// The stack signals a finished job brings: to its own worktree's session,
/// or to every session (the squash check's answers and a Restack's pause
/// reach the repository's other worktrees too).
pub(crate) fn after_job(sessions: &[(PathBuf, Gd<RepoSession>)], repo: &Path, label: &str) {
    let (signal, everywhere) = match label {
        READ_STACKS_JOB_LABEL => ("stacks_changed", false),
        CHECK_STACKS_MERGED_JOB_LABEL => ("stacks_changed", true),
        RESTACK_CHECK_JOB_LABEL => ("restack_check_ready", false),
        STACK_PUSH_PLAN_JOB_LABEL => ("stack_push_plan_ready", false),
        RESTACK_JOB_LABEL
        | CONTINUE_RESTACK_JOB_LABEL
        | READ_RESTACK_JOB_LABEL
        | UNDO_RESTACK_JOB_LABEL => ("restack_paused_changed", true),
        _ => return,
    };
    for (key, session) in sessions {
        if (everywhere || key == repo) && session.is_instance_valid() {
            session.clone().emit_signal(signal, &[]);
        }
    }
}

pub(crate) fn job_id(job: Option<u64>) -> i64 {
    job.map_or(-1, |id| i64::try_from(id).unwrap_or(i64::MAX))
}

fn merge_id(kind: Option<MergeKind>) -> &'static str {
    match kind {
        None => "",
        Some(MergeKind::Plain) => "plain",
        Some(MergeKind::Squash) => "squash",
    }
}

fn opt_path(path: Option<&Path>) -> GString {
    path.map_or_else(GString::new, path_str)
}

fn names<'a>(list: impl IntoIterator<Item = &'a String>) -> PackedStringArray {
    list.into_iter().map(|n| gstr(n)).collect()
}

fn stack_info(stack: &Stack, branch: &str, current: &str, squash_checked: bool) -> VarDictionary {
    let Some(chain) = stack.chain(branch) else {
        return VarDictionary::new();
    };
    let in_chain: Vec<&String> = chain.below.iter().chain(chain.above.iter()).collect();
    let mut members: Array<VarDictionary> = Array::new();
    for name in &in_chain {
        let Some(m) = stack.member(name) else {
            continue;
        };
        let others = m.children.iter().filter(|c| !in_chain.contains(c));
        let parent = match &m.parent {
            Parent::Base => stack.base.as_str(),
            Parent::Branch(p) | Parent::Gone(p) => p.as_str(),
        };
        members.push(&vdict! {
            "branch" => &gstr(&m.branch),
            "tip" => &gstr(&m.tip),
            "parent" => &gstr(parent),
            "parent_gone" => matches!(m.parent, Parent::Gone(_)),
            "current" => m.branch == current,
            "ahead" => i64::from(m.ahead_of_parent),
            "merged" => &gstr(merge_id(m.state.merged)),
            "out_of_date" => m.state.out_of_date,
            "parent_merged" => &gstr(merge_id(m.state.parent_merged)),
            "base_moved" => m.state.base_moved,
            "up_to_date" => m.state.up_to_date(),
            "worktree" => &opt_path(m.worktree.as_deref()),
            "upstream" => &gstr(m.upstream.as_deref().unwrap_or_default()),
            "others" => &names(others),
        });
    }
    let worktrees: PackedStringArray = stack
        .members
        .iter()
        .filter_map(|m| m.worktree.as_deref())
        .map(path_str)
        .collect();
    vdict! {
        "branch" => &gstr(branch),
        "base" => &gstr(&stack.base),
        "onto" => &gstr(&stack.onto),
        "up_to_date" => stack.members.iter().all(|m| m.merged_or_up_to_date()),
        "squash_checked" => squash_checked,
        "chain" => &members,
        "members" => &names(stack.members.iter().map(|m| &m.branch)),
        "worktrees" => &worktrees,
    }
}

/// A member nothing has to move for: up to date, or itself merged (it
/// leaves the stack; what sits on it reads `parent_merged`).
trait MemberDone {
    fn merged_or_up_to_date(&self) -> bool;
}

impl MemberDone for gitbello_core::stack::StackMember {
    fn merged_or_up_to_date(&self) -> bool {
        self.state.merged.is_some() || self.state.up_to_date()
    }
}

fn blocker(b: &RestackBlocker) -> VarDictionary {
    let (operation, text) = match &b.reason {
        BlockReason::Operation(op) => (operation_id(Some(*op)), ""),
        BlockReason::Failed(text) => ("", text.as_str()),
        _ => ("", ""),
    };
    vdict! {
        "worktree" => &path_str(&b.worktree),
        "branch" => &gstr(&b.branch),
        "reason" => &gstr(b.reason.id()),
        "operation" => &gstr(operation),
        "text" => &gstr(text),
    }
}

/// `{branch, scope, base, onto, rows: [{branch, worktree, onto, state
/// ("up_to_date", "moves", "conflict" or "waits"), stop: {oid, subject}
/// (conflict), waits_for, commits, dropped, pushed, leaves_parent}],
/// merged, conflict: {branch, oid, subject, worktree, switches} or empty,
/// blockers: [{worktree, branch, reason, operation, text}], worktree,
/// worktrees_moving, pushed_total, up_to_date, can_apply}`.
fn restack_check(check: &RestackCheck) -> VarDictionary {
    let mut rows: Array<VarDictionary> = Array::new();
    for row in &check.rows {
        let (state, stop, waits) = match &row.state {
            RowState::UpToDate => ("up_to_date", VarDictionary::new(), ""),
            RowState::Moves => ("moves", VarDictionary::new(), ""),
            RowState::Conflict(stop) => (
                "conflict",
                vdict! { "oid" => &gstr(&stop.oid), "subject" => &gstr(&stop.subject) },
                "",
            ),
            RowState::Waits(on) => ("waits", VarDictionary::new(), on.as_str()),
        };
        rows.push(&vdict! {
            "branch" => &gstr(&row.branch),
            "worktree" => &opt_path(row.worktree.as_deref()),
            "onto" => &gstr(&row.onto),
            "state" => &gstr(state),
            "stop" => &stop,
            "waits_for" => &gstr(waits),
            "commits" => to_i64(row.commits),
            "dropped" => to_i64(row.dropped),
            "pushed" => i64::from(row.pushed),
            "leaves_parent" => &gstr(row.leaves_parent.as_deref().unwrap_or_default()),
        });
    }
    let conflict = check
        .conflict
        .as_ref()
        .map_or_else(VarDictionary::new, |c| {
            vdict! {
                "branch" => &gstr(&c.branch),
                "oid" => &gstr(&c.oid),
                "subject" => &gstr(&c.subject),
                "worktree" => &path_str(&c.worktree),
                "switches" => c.switches,
            }
        });
    let mut blockers: Array<VarDictionary> = Array::new();
    for b in &check.blockers {
        blockers.push(&blocker(b));
    }
    let moving: PackedStringArray = check
        .worktrees_moving()
        .into_iter()
        .map(|p: &PathBuf| path_str(p))
        .collect();
    vdict! {
        "branch" => &gstr(&check.branch),
        "scope" => &gstr(check.scope.id()),
        "base" => &gstr(&check.base),
        "onto" => &gstr(&check.onto),
        "rows" => &rows,
        "merged" => &names(&check.merged),
        "conflict" => &conflict,
        "blockers" => &blockers,
        "worktree" => &path_str(&check.worktree),
        "worktrees_moving" => &moving,
        "pushed_total" => i64::from(check.pushed_total()),
        "up_to_date" => check.up_to_date(),
        "can_apply" => check.can_apply(),
    }
}

/// `{branch, worktree, oid, subject, started_in, onto, remaining}`.
fn restack_paused(p: &RestackPaused) -> VarDictionary {
    vdict! {
        "branch" => &gstr(&p.branch),
        "worktree" => &path_str(&p.worktree),
        "oid" => &gstr(&p.oid),
        "subject" => &gstr(&p.subject),
        "started_in" => &path_str(&p.started_in),
        "onto" => &gstr(&p.onto),
        "remaining" => &names(&p.remaining),
    }
}

/// `{branch, scope, base, onto, moves: [{branch, from, to, worktree}],
/// merged, paused (`restack_paused`, or empty), aborted, blocked: [blocker],
/// stayed: [{worktree, branch}], can_undo}`.
fn restacked(r: &Restacked, can_undo: bool) -> VarDictionary {
    let mut moves: Array<VarDictionary> = Array::new();
    for m in &r.moves {
        moves.push(&vdict! {
            "branch" => &gstr(&m.branch),
            "from" => &gstr(&m.from),
            "to" => &gstr(&m.to),
            "worktree" => &opt_path(m.worktree.as_deref()),
        });
    }
    let mut blocked: Array<VarDictionary> = Array::new();
    for b in &r.blocked {
        blocked.push(&blocker(b));
    }
    let mut stayed: Array<VarDictionary> = Array::new();
    for (worktree, branch) in &r.stayed {
        stayed.push(&vdict! { "worktree" => &path_str(worktree), "branch" => &gstr(branch) });
    }
    vdict! {
        "branch" => &gstr(&r.branch),
        "scope" => &gstr(r.scope.id()),
        "base" => &gstr(&r.base),
        "onto" => &gstr(&r.onto),
        "moves" => &moves,
        "merged" => &names(&r.merged),
        "paused" => &r.paused.as_ref().map_or_else(VarDictionary::new, restack_paused),
        "aborted" => r.aborted,
        "blocked" => &blocked,
        "stayed" => &stayed,
        "can_undo" => can_undo,
    }
}

fn push_item(item: &StackPushItem) -> VarDictionary {
    let action = match item.action {
        PushAction::Push => "push",
        PushAction::Publish => "publish",
        PushAction::Force { .. } => "force",
    };
    vdict! {
        "branch" => &gstr(&item.branch),
        "remote" => &gstr(&item.remote),
        "remote_branch" => &gstr(&item.remote_branch),
        "action" => &gstr(action),
        "commits" => i64::from(item.commits),
    }
}

pub(crate) fn push_skip(skip: &StackPushSkip) -> VarDictionary {
    let operation = match &skip.reason {
        PushSkipReason::Operation(op) => operation_id(Some(*op)),
        _ => "",
    };
    vdict! {
        "branch" => &gstr(&skip.branch),
        "reason" => &gstr(skip.reason.id()),
        "operation" => &gstr(operation),
    }
}

fn push_lists(
    items: &[StackPushItem],
    skipped: &[StackPushSkip],
) -> (Array<VarDictionary>, Array<VarDictionary>) {
    let mut a: Array<VarDictionary> = Array::new();
    for item in items {
        a.push(&push_item(item));
    }
    let mut b: Array<VarDictionary> = Array::new();
    for skip in skipped {
        b.push(&push_skip(skip));
    }
    (a, b)
}

pub(crate) fn push_plan(plan: &StackPushPlan) -> VarDictionary {
    let (items, skipped) = push_lists(&plan.items, &plan.skipped);
    vdict! {
        "branch" => &gstr(&plan.branch),
        "items" => &items,
        "skipped" => &skipped,
        "force" => &names(plan.force_list().into_iter().map(|i| &i.branch)),
        "needs_confirmation" => plan.needs_confirmation(),
    }
}

pub(crate) fn push_result(result: &StackPushResult) -> VarDictionary {
    let (pushed, skipped) = push_lists(&result.pushed, &result.skipped);
    vdict! { "pushed" => &pushed, "skipped" => &skipped }
}
