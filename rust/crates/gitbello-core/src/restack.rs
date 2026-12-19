//! Restack (see [`crate::stack`]): moving a stack's branches back onto
//! what they sit on, as one operation. It does whatever the stack needs:
//! moves the bottoms onto the newer base when the base moved, replays a
//! branch whose parent was edited `--onto` the parent's new tip from the
//! tip it last saw, and drops merged parents (their children go onto the
//! base and are linked to it).
//!
//! - **Check.** Every moving branch is replayed bottom up on throwaway
//!   commits ([`RestackCheck`]): what it moves, where it would stop, how
//!   many pushed commits it rewrites, which worktrees move and what blocks.
//! - **Apply.** Replayed again for real (author and message kept, you as
//!   committer); branches checked out nowhere move in one guarded ref
//!   update, a branch checked out in a clean worktree as a checkout moves
//!   it there ([`crate::backend::GitBackend::reset_keep`]). A branch whose
//!   replay conflicts is rebased in its worktree (or in the worktree
//!   Restack started from, switched to it) after the
//!   branches below it moved; [`RestackState`] under the git dir lets
//!   Continue carry on with the branches above it.
//! - **Undo.** All or nothing: every branch goes back while each is still
//!   where Restack left it ([`Restacked`]).
//!
//! This module is the model and the pure planning; the git work is in
//! [`crate::runtime`] (`runtime/restack.rs`).

use std::path::PathBuf;

use crate::merge::RebaseStop;
use crate::repo::Operation;
use crate::stack::{LinkEdit, Parent, Stack};

/// The file under `<common dir>/gitbello/` holding a paused Restack.
pub const STATE_FILE: &str = "restack";

/// Which branches a Restack moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RestackScope {
    /// Every member of the stack that needs it, forks included.
    #[default]
    Stack,
    /// Only the named branch, its own commits onto the stack's onto; the
    /// branches above it are left out of date (the merge dialog's "Move
    /// branches above" box off).
    Branch,
}

impl RestackScope {
    pub fn id(self) -> &'static str {
        match self {
            Self::Stack => "stack",
            Self::Branch => "branch",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "stack" => Some(Self::Stack),
            "branch" => Some(Self::Branch),
            _ => None,
        }
    }
}

/// What a branch goes onto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewBase {
    /// The stack's onto (`main`, or `origin/main` when `main` is only
    /// behind it).
    Onto,
    /// Its parent's new tip (or its tip when the parent does not move).
    Branch(String),
}

/// A branch Restack looks at, bottom up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    pub branch: String,
    pub tip: String,
    pub worktree: Option<PathBuf>,
    /// Full name of its upstream.
    pub upstream: Option<String>,
    pub new_base: NewBase,
    /// Its own commits start above this commit (the parent's tip as it last
    /// saw it). `None`: a bottom on the base, whose commits are those the
    /// onto lacks, cherry-picks left out (git's rule).
    pub old_base: Option<String>,
    /// Linked to the stack's base afterwards: its parent was merged (or
    /// scope [`RestackScope::Branch`] moved a middle branch onto the base).
    pub relink_to_base: bool,
}

/// What Restack works through for one stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestackPlan {
    pub scope: RestackScope,
    /// The branch it was asked for.
    pub branch: String,
    /// The stack's base as shown (`main`).
    pub base: String,
    pub onto: String,
    pub onto_oid: String,
    /// Parents before children.
    pub items: Vec<PlanItem>,
    /// Merged members, left where they are (they leave the stack: the undo
    /// strip offers to delete them).
    pub merged: Vec<String>,
    /// Every member's tip as read: Restack refuses to apply once one moved.
    pub tips: Vec<(String, String)>,
}

impl RestackPlan {
    pub fn item(&self, branch: &str) -> Option<&PlanItem> {
        self.items.iter().find(|i| i.branch == branch)
    }

    /// Whether `branch` sits on `below`, directly or further down.
    pub fn is_above(&self, branch: &str, below: &str) -> bool {
        let mut at = branch.to_owned();
        for _ in 0..=self.items.len() {
            match self.item(&at).map(|i| &i.new_base) {
                Some(NewBase::Branch(parent)) if parent == below => return true,
                Some(NewBase::Branch(parent)) => at = parent.clone(),
                _ => return false,
            }
        }
        false
    }

    /// Keeps only `names` (and the order).
    pub fn retain(&mut self, names: &[String]) {
        self.items.retain(|i| names.contains(&i.branch));
    }
}

/// Plans a Restack of the stack `branch` is in; `None` when `branch` is not
/// a member. Run the squash check first ([`crate::runtime::check_stacks_merged`]),
/// so squash-merged parents are known.
pub fn plan_restack(stack: &Stack, branch: &str, scope: RestackScope) -> Option<RestackPlan> {
    stack.member(branch)?;
    let merged: Vec<String> = stack
        .members
        .iter()
        .filter(|m| m.state.merged.is_some())
        .map(|m| m.branch.clone())
        .collect();
    let mut items = Vec::new();
    for member in &stack.members {
        if member.state.merged.is_some() {
            continue;
        }
        if scope == RestackScope::Branch && member.branch != branch {
            continue;
        }
        let parent_merged = member.state.parent_merged.is_some();
        let (new_base, old_base, relink) = match &member.parent {
            _ if scope == RestackScope::Branch => {
                let own = match &member.parent {
                    Parent::Base => None,
                    Parent::Branch(_) => member.parent_tip.clone(),
                    // A gone parent's commits are only in the branch unless
                    // it was merged: keep them.
                    Parent::Gone(_) if parent_merged => member.parent_tip.clone(),
                    Parent::Gone(_) => None,
                };
                let relink = !matches!(member.parent, Parent::Base);
                (NewBase::Onto, own, relink)
            }
            Parent::Base => (NewBase::Onto, None, false),
            Parent::Branch(_) | Parent::Gone(_) if parent_merged => {
                (NewBase::Onto, member.parent_tip.clone(), true)
            }
            Parent::Branch(parent) => (
                NewBase::Branch(parent.clone()),
                member.parent_tip.clone(),
                false,
            ),
            // Gone and not known to be merged: its commits stay.
            Parent::Gone(_) => (NewBase::Onto, None, false),
        };
        items.push(PlanItem {
            branch: member.branch.clone(),
            tip: member.tip.clone(),
            worktree: member.worktree.clone(),
            upstream: member.upstream.clone(),
            new_base,
            old_base,
            relink_to_base: relink,
        });
    }
    Some(RestackPlan {
        scope,
        branch: branch.to_owned(),
        base: stack.base.clone(),
        onto: stack.onto.clone(),
        onto_oid: stack.onto_oid.clone(),
        items,
        merged,
        tips: stack
            .members
            .iter()
            .map(|m| (m.branch.clone(), m.tip.clone()))
            .collect(),
    })
}

/// How a branch fares in the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowState {
    /// Already on its new base.
    UpToDate,
    /// Replays cleanly.
    Moves,
    /// Its replay stops on conflicts at this commit: it is rebased in a
    /// worktree ([`RestackConflict`]).
    Conflict(RebaseStop),
    /// Sits above the conflicting branch (or conflicts after it): checked
    /// again once that rebase is done.
    Waits(String),
}

/// A branch of the check, bottom up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestackRow {
    pub branch: String,
    /// The worktree it is checked out in (moves with it).
    pub worktree: Option<PathBuf>,
    /// What it goes onto, as shown: its parent, or the onto (`main`).
    pub onto: String,
    pub state: RowState,
    /// Its commits that are replayed (merges left out); for a conflict, up
    /// to and with the stopping one.
    pub commits: usize,
    /// Commits that would become empty (their change is already there) and
    /// are dropped, as `git rebase` drops them.
    pub dropped: usize,
    /// Of `commits`, those its upstream has: rewriting them needs a force
    /// push.
    pub pushed: u32,
    /// Its parent was merged: it goes onto the base and is linked to it.
    pub leaves_parent: Option<String>,
}

impl RestackRow {
    pub fn moves(&self) -> bool {
        matches!(
            self.state,
            RowState::Moves | RowState::Conflict(_) | RowState::Waits(_)
        )
    }
}

/// Where a conflicting branch's rebase runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestackConflict {
    pub branch: String,
    /// The commit it would stop at.
    pub oid: String,
    pub subject: String,
    /// The worktree the rebase runs in: the branch's own, or the one
    /// Restack started from.
    pub worktree: PathBuf,
    /// The branch is checked out nowhere: Restack switches `worktree` to
    /// it ("Runs here: switches this worktree to feat-b") and back at the
    /// end.
    pub switches: bool,
}

/// Why a worktree blocks Restack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockReason {
    /// Staged or modified tracked files (untracked ones alone don't
    /// block).
    LocalChanges,
    /// A merge, rebase, … in progress.
    Operation(Operation),
    /// Another Restack of this repository is paused on a conflict.
    Paused,
    /// The conflicting branch's rebase could not start there (git's
    /// message): Restack stopped, what moved stays.
    Failed(String),
}

impl BlockReason {
    /// The id GDScript maps to its text.
    pub fn id(&self) -> &'static str {
        match self {
            Self::LocalChanges => "local_changes",
            Self::Operation(_) => "operation",
            Self::Paused => "paused",
            Self::Failed(_) => "failed",
        }
    }
}

/// A worktree that keeps Restack from running, named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestackBlocker {
    pub worktree: PathBuf,
    /// The branch checked out there (empty when detached).
    pub branch: String,
    pub reason: BlockReason,
}

/// What Restack would do (the check dialog's rows), from one check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestackCheck {
    pub branch: String,
    pub scope: RestackScope,
    pub base: String,
    pub onto: String,
    /// The onto's commit as checked (part of the stale guard).
    pub onto_oid: String,
    pub rows: Vec<RestackRow>,
    /// Merged members left behind (the undo strip offers Delete).
    pub merged: Vec<String>,
    /// The first branch that stops on conflicts, and where it runs.
    pub conflict: Option<RestackConflict>,
    pub blockers: Vec<RestackBlocker>,
    /// The worktree it was checked from ("this worktree").
    pub worktree: PathBuf,
    /// Every member's tip as checked.
    pub tips: Vec<(String, String)>,
}

impl RestackCheck {
    /// Nothing to do: "Stack is up to date".
    pub fn up_to_date(&self) -> bool {
        !self
            .rows
            .iter()
            .any(|r| r.moves() || r.leaves_parent.is_some())
    }

    /// Whether Restack can run as checked.
    pub fn can_apply(&self) -> bool {
        !self.up_to_date() && self.blockers.is_empty()
    }

    /// The worktrees whose files move with their branch, in row order.
    pub fn worktrees_moving(&self) -> Vec<&PathBuf> {
        let mut out: Vec<&PathBuf> = Vec::new();
        for row in self.rows.iter().filter(|r| r.moves()) {
            if let Some(wt) = &row.worktree {
                if !out.contains(&wt) {
                    out.push(wt);
                }
            }
        }
        if let Some(c) = self.conflict.as_ref().filter(|c| c.switches) {
            if !out.contains(&&c.worktree) {
                out.push(&c.worktree);
            }
        }
        out
    }

    /// Pushed commits it rewrites, over every branch.
    pub fn pushed_total(&self) -> u32 {
        self.rows
            .iter()
            .filter(|r| r.moves())
            .map(|r| r.pushed)
            .sum()
    }

    pub fn row(&self, branch: &str) -> Option<&RestackRow> {
        self.rows.iter().find(|r| r.branch == branch)
    }
}

/// A branch Restack moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestackMove {
    pub branch: String,
    pub from: String,
    pub to: String,
    /// The worktree it was checked out in when it moved.
    pub worktree: Option<PathBuf>,
}

/// A branch's stored link before Restack changed it (for undo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkBefore {
    pub branch: String,
    /// `None`: no link; `Some("")`: taken out by hand.
    pub parent: Option<String>,
    pub tip: Option<String>,
}

impl LinkBefore {
    /// The edit that puts it back.
    pub fn restore(&self) -> LinkEdit {
        let branch = self.branch.clone();
        match self.parent.as_deref() {
            None => LinkEdit::Forget { branch },
            Some("") => LinkEdit::Remove { branch },
            Some(parent) => LinkEdit::Set {
                branch,
                parent: parent.to_owned(),
                tip: self.tip.clone().unwrap_or_default(),
            },
        }
    }
}

/// A worktree Restack switched to run a rebase, and what it was on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchedWorktree {
    pub worktree: PathBuf,
    /// The branch it was on (short name); `None`: detached at `oid`.
    pub branch: Option<String>,
    pub oid: String,
}

/// Where a Restack is paused: the rebase of `branch` in `worktree`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestackPaused {
    pub branch: String,
    pub worktree: PathBuf,
    /// The commit it stopped at, as the check found it.
    pub oid: String,
    pub subject: String,
    /// The worktree Restack was started from.
    pub started_in: PathBuf,
    /// What the branch goes onto, as shown: its parent, or the onto.
    pub onto: String,
    /// The members still to restack once its rebase is done.
    pub remaining: Vec<String>,
}

/// What a Restack did, from its start (a Restack that went through
/// conflicts reports everything since it started once it ends).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restacked {
    pub branch: String,
    pub scope: RestackScope,
    pub base: String,
    pub onto: String,
    /// Bottom up.
    pub moves: Vec<RestackMove>,
    /// The links as they were before Restack changed them.
    pub links_before: Vec<LinkBefore>,
    /// Merged members left behind (Delete is offered).
    pub merged: Vec<String>,
    /// Stopped on conflicts: the rebase to resolve, then Continue.
    pub paused: Option<RestackPaused>,
    /// It was aborted there: the branches above did not move.
    pub aborted: bool,
    /// Branches that did not move because a worktree blocked them when
    /// their turn came (after a conflict).
    pub blocked: Vec<RestackBlocker>,
    /// Worktrees switched to run a rebase that could not switch back
    /// (changes left there), with the branch they are on.
    pub stayed: Vec<(PathBuf, String)>,
}

impl Restacked {
    /// Whether Undo has anything to put back.
    pub fn can_undo(&self) -> bool {
        self.paused.is_none() && (!self.moves.is_empty() || !self.links_before.is_empty())
    }
}

/// One branch's commits replayed onto a new base.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replay {
    /// The last commit made (the new base when nothing was replayed).
    pub tip: String,
    /// Commits replayed.
    pub replayed: usize,
    /// Commits dropped: their change was already there.
    pub dropped: usize,
    /// The first commit that stops on conflicts.
    pub stop: Option<RebaseStop>,
}

/// A paused Restack, kept under the git dir until the rebase it waits for
/// is done (Continue / Skip carry on) or aborted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestackState {
    pub scope: RestackScope,
    pub branch: String,
    pub base: String,
    pub onto: String,
    /// The worktree Restack was started from.
    pub started_in: PathBuf,
    /// The branch being rebased, the worktree it runs in, its tip before,
    /// where it stopped.
    pub rebasing: String,
    pub worktree: PathBuf,
    pub rebasing_from: String,
    pub stop_oid: String,
    pub stop_subject: String,
    /// What it goes onto once done: its parent, or `None` for the onto.
    pub rebasing_parent: Option<String>,
    /// Linked to the base once done.
    pub rebasing_relink: bool,
    /// The members still to restack after it.
    pub remaining: Vec<String>,
    pub moves: Vec<RestackMove>,
    pub links_before: Vec<LinkBefore>,
    pub merged: Vec<String>,
    pub switched: Vec<SwitchedWorktree>,
}

impl RestackState {
    pub fn paused(&self) -> RestackPaused {
        RestackPaused {
            branch: self.rebasing.clone(),
            worktree: self.worktree.clone(),
            oid: self.stop_oid.clone(),
            subject: self.stop_subject.clone(),
            started_in: self.started_in.clone(),
            onto: self
                .rebasing_parent
                .clone()
                .unwrap_or_else(|| self.onto.clone()),
            remaining: self.remaining.clone(),
        }
    }

    /// One `key value` line per field; lists repeat their key. Values are
    /// escaped (`\\`, `\n`) so paths and names with spaces survive.
    pub fn encode(&self) -> String {
        let mut out = String::from("version 1\n");
        let mut put = |key: &str, value: &str| {
            out.push_str(key);
            out.push(' ');
            out.push_str(&escape(value));
            out.push('\n');
        };
        put("scope", self.scope.id());
        put("branch", &self.branch);
        put("base", &self.base);
        put("onto", &self.onto);
        put("started_in", &path_text(&self.started_in));
        put("rebasing", &self.rebasing);
        put("worktree", &path_text(&self.worktree));
        put("rebasing_from", &self.rebasing_from);
        put("stop_oid", &self.stop_oid);
        put("stop_subject", &self.stop_subject);
        if let Some(parent) = &self.rebasing_parent {
            put("rebasing_parent", parent);
        }
        put(
            "rebasing_relink",
            if self.rebasing_relink { "1" } else { "0" },
        );
        for name in &self.remaining {
            put("remaining", name);
        }
        for m in &self.moves {
            let wt = m.worktree.as_deref().map(path_text).unwrap_or_default();
            put("move", &[m.branch.as_str(), &m.from, &m.to, &wt].join("\t"));
        }
        for l in &self.links_before {
            let parent = match l.parent.as_deref() {
                None => "-".to_owned(),
                Some(p) => format!("={p}"),
            };
            let tip = l.tip.clone().unwrap_or_default();
            put("link", &[l.branch.as_str(), &parent, &tip].join("\t"));
        }
        for name in &self.merged {
            put("merged", name);
        }
        for s in &self.switched {
            let branch = s
                .branch
                .as_deref()
                .map_or("-".to_owned(), |b| format!("={b}"));
            put(
                "switched",
                &[path_text(&s.worktree).as_str(), &branch, &s.oid].join("\t"),
            );
        }
        out
    }

    /// Reads [`Self::encode`]'s text; `None` when it is not one.
    pub fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != "version 1" {
            return None;
        }
        let mut state = Self::default();
        for line in lines.filter(|l| !l.is_empty()) {
            let (key, raw) = line.split_once(' ').unwrap_or((line, ""));
            let value = unescape(raw);
            match key {
                "scope" => state.scope = RestackScope::from_id(&value)?,
                "branch" => state.branch = value,
                "base" => state.base = value,
                "onto" => state.onto = value,
                "started_in" => state.started_in = PathBuf::from(value),
                "rebasing" => state.rebasing = value,
                "worktree" => state.worktree = PathBuf::from(value),
                "rebasing_from" => state.rebasing_from = value,
                "stop_oid" => state.stop_oid = value,
                "stop_subject" => state.stop_subject = value,
                "rebasing_parent" => state.rebasing_parent = Some(value),
                "rebasing_relink" => state.rebasing_relink = value == "1",
                "remaining" => state.remaining.push(value),
                "move" => {
                    let f: Vec<&str> = value.split('\t').collect();
                    let [branch, from, to, wt] = f.as_slice() else {
                        return None;
                    };
                    state.moves.push(RestackMove {
                        branch: (*branch).to_owned(),
                        from: (*from).to_owned(),
                        to: (*to).to_owned(),
                        worktree: (!wt.is_empty()).then(|| PathBuf::from(wt)),
                    });
                }
                "link" => {
                    let f: Vec<&str> = value.split('\t').collect();
                    let [branch, parent, tip] = f.as_slice() else {
                        return None;
                    };
                    state.links_before.push(LinkBefore {
                        branch: (*branch).to_owned(),
                        parent: parent.strip_prefix('=').map(str::to_owned),
                        tip: (!tip.is_empty()).then(|| (*tip).to_owned()),
                    });
                }
                "merged" => state.merged.push(value),
                "switched" => {
                    let f: Vec<&str> = value.split('\t').collect();
                    let [wt, branch, oid] = f.as_slice() else {
                        return None;
                    };
                    state.switched.push(SwitchedWorktree {
                        worktree: PathBuf::from(wt),
                        branch: branch.strip_prefix('=').map(str::to_owned),
                        oid: (*oid).to_owned(),
                    });
                }
                _ => {}
            }
        }
        (!state.rebasing.is_empty()).then_some(state)
    }
}

fn path_text(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Tracking;
    use crate::stack::{BranchState, MergeKind, StackMember};

    fn member(name: &str, parent: Parent, parent_tip: Option<&str>) -> StackMember {
        StackMember {
            branch: name.to_owned(),
            tip: format!("{name}-tip"),
            parent,
            parent_tip: parent_tip.map(str::to_owned),
            source: None,
            children: Vec::new(),
            worktree: None,
            upstream: None,
            tracking: Tracking::default(),
            ahead_of_parent: 1,
            state: BranchState::default(),
        }
    }

    /// main → a → {b → d, c}
    fn fork() -> Stack {
        let mut a = member("a", Parent::Base, None);
        a.children = vec!["b".into(), "c".into()];
        let mut b = member("b", Parent::Branch("a".into()), Some("a-old"));
        b.children = vec!["d".into()];
        let c = member("c", Parent::Branch("a".into()), Some("a-old"));
        let d = member("d", Parent::Branch("b".into()), Some("b-tip"));
        Stack {
            base: "main".into(),
            onto: "main".into(),
            onto_oid: "main-tip".into(),
            members: vec![a, b, c, d],
        }
    }

    #[test]
    fn plans_the_whole_stack_bottom_up_over_forks() {
        let plan = plan_restack(&fork(), "c", RestackScope::Stack).unwrap();
        let order: Vec<&str> = plan.items.iter().map(|i| i.branch.as_str()).collect();
        assert_eq!(order, ["a", "b", "c", "d"]);
        assert_eq!(plan.item("a").unwrap().new_base, NewBase::Onto);
        assert_eq!(plan.item("a").unwrap().old_base, None);
        let b = plan.item("b").unwrap();
        assert_eq!(b.new_base, NewBase::Branch("a".into()));
        assert_eq!(b.old_base.as_deref(), Some("a-old"));
        assert!(plan.is_above("d", "a"));
        assert!(plan.is_above("d", "b"));
        assert!(!plan.is_above("c", "b"));
        assert!(!plan.is_above("a", "a"));
        assert_eq!(plan.tips.len(), 4);
    }

    #[test]
    fn a_merged_parent_sends_its_children_onto_the_base() {
        let mut stack = fork();
        stack.members[0].state.merged = Some(MergeKind::Squash);
        stack.members[1].state.parent_merged = Some(MergeKind::Squash);
        stack.members[2].state.parent_merged = Some(MergeKind::Squash);
        let plan = plan_restack(&stack, "b", RestackScope::Stack).unwrap();
        assert_eq!(plan.merged, ["a"]);
        assert!(plan.item("a").is_none());
        let b = plan.item("b").unwrap();
        assert_eq!(b.new_base, NewBase::Onto);
        assert_eq!(b.old_base.as_deref(), Some("a-old"));
        assert!(b.relink_to_base);
        assert_eq!(
            plan.item("d").unwrap().new_base,
            NewBase::Branch("b".into())
        );
    }

    #[test]
    fn scope_branch_moves_only_its_own_commits_onto_the_base() {
        let plan = plan_restack(&fork(), "b", RestackScope::Branch).unwrap();
        assert_eq!(plan.items.len(), 1);
        let b = &plan.items[0];
        assert_eq!(b.new_base, NewBase::Onto);
        assert_eq!(b.old_base.as_deref(), Some("a-old"));
        assert!(b.relink_to_base);
        let bottom = plan_restack(&fork(), "a", RestackScope::Branch).unwrap();
        assert!(!bottom.items[0].relink_to_base);
        assert_eq!(bottom.items[0].old_base, None);
    }

    #[test]
    fn a_gone_parent_not_known_merged_keeps_its_commits() {
        let mut stack = fork();
        stack.members[2].parent = Parent::Gone("x".into());
        stack.members[2].state.parent_missing = true;
        let plan = plan_restack(&stack, "c", RestackScope::Stack).unwrap();
        let c = plan.item("c").unwrap();
        assert_eq!(c.new_base, NewBase::Onto);
        assert_eq!(c.old_base, None);
    }

    #[test]
    fn the_state_file_round_trips() {
        let state = RestackState {
            scope: RestackScope::Stack,
            branch: "feat b".into(),
            base: "main".into(),
            onto: "origin/main".into(),
            started_in: PathBuf::from("C:/wörk tree"),
            rebasing: "feat-b".into(),
            worktree: PathBuf::from("/tmp/wt b"),
            rebasing_from: "abc".into(),
            stop_oid: "def".into(),
            stop_subject: "a\\b\nc".into(),
            rebasing_parent: Some("feat-a".into()),
            rebasing_relink: false,
            remaining: vec!["feat-c".into(), "feat-d".into()],
            moves: vec![RestackMove {
                branch: "feat-a".into(),
                from: "1".into(),
                to: "2".into(),
                worktree: Some(PathBuf::from("/w a")),
            }],
            links_before: vec![
                LinkBefore {
                    branch: "feat-b".into(),
                    parent: Some("feat-a".into()),
                    tip: Some("1".into()),
                },
                LinkBefore {
                    branch: "feat-c".into(),
                    parent: None,
                    tip: None,
                },
                LinkBefore {
                    branch: "feat-d".into(),
                    parent: Some(String::new()),
                    tip: None,
                },
            ],
            merged: vec!["old".into()],
            switched: vec![SwitchedWorktree {
                worktree: PathBuf::from("/here"),
                branch: None,
                oid: "9".into(),
            }],
        };
        assert_eq!(RestackState::decode(&state.encode()), Some(state));
        assert_eq!(RestackState::decode("nonsense"), None);
    }
}
