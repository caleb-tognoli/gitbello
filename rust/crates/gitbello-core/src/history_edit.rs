//! History editing: reword, squash, fixup, move and drop commits of the
//! current branch, run as an interactive rebase whose todo gitbello writes
//! (git never opens an editor).
//!
//! [`Rewritable`] lists the commits that can be edited, newest first: HEAD
//! back to the first merge commit, the default branch (unless HEAD is on
//! it), the root or [`REWRITABLE_LIMIT`]. A one-shot action on one of them
//! becomes a [`RewritePlan`]: a base and the steps from the oldest commit it
//! touches up to HEAD. An [`Arrange`] (a drop in History) moves several
//! commits to any place among them, or squashes them into any of them, as
//! one plan. The same plan job serves a future planner view.

use std::collections::HashSet;

use crate::merge::RebaseStop;
use crate::repo::text;

/// Commits listed in [`Rewritable`]; older ones cannot be edited.
pub const REWRITABLE_LIMIT: usize = 1000;

/// An edit that rewrites more commits than this, or any pushed one, asks first.
pub const REWRITE_CONFIRM_FROM: usize = 50;

/// `git log -z` format of [`parse_rewritable`].
pub const REWRITABLE_LOG_FORMAT: &str = "--format=%H%x00%P%x00%B";

/// A commit that can be edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewritableCommit {
    pub oid: String,
    /// First parent; `None` for a root commit.
    pub parent: Option<String>,
    pub subject: String,
    pub body: String,
    /// On the upstream (or, with none, on a remote branch): rewriting it
    /// means a force push.
    pub pushed: bool,
}

/// What lies past the oldest listed commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RewriteStop {
    /// The oldest listed commit is the root.
    Root,
    /// The default branch has the older commits.
    #[default]
    Base,
    /// A merge commit.
    Merge,
    /// [`REWRITABLE_LIMIT`] commits were listed.
    Limit,
}

/// The commits of the current branch that can be edited, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rewritable {
    /// HEAD when this was read.
    pub head: String,
    pub commits: Vec<RewritableCommit>,
    pub stop: RewriteStop,
}

/// A one-shot edit of one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RewriteAction {
    /// New message.
    Reword(String),
    /// Into its parent, with the message of the result.
    Squash(String),
    /// Into its parent, keeping the parent's message.
    Fixup,
    Drop,
    /// Swaps it with its child (newer).
    MoveUp,
    /// Swaps it with its parent (older).
    MoveDown,
}

impl RewriteAction {
    pub fn kind(&self) -> RewriteKind {
        match self {
            Self::Reword(_) => RewriteKind::Reword,
            Self::Squash(_) => RewriteKind::Squash,
            Self::Fixup => RewriteKind::Fixup,
            Self::Drop => RewriteKind::Drop,
            Self::MoveUp => RewriteKind::MoveUp,
            Self::MoveDown => RewriteKind::MoveDown,
        }
    }

    /// From the ids GDScript uses; `message` is for reword and squash.
    pub fn from_id(id: &str, message: &str) -> Option<Self> {
        Some(match id {
            "reword" => Self::Reword(message.to_owned()),
            "squash" => Self::Squash(message.to_owned()),
            "fixup" => Self::Fixup,
            "drop" => Self::Drop,
            "move_up" => Self::MoveUp,
            "move_down" => Self::MoveDown,
            _ => return None,
        })
    }
}

/// Where an [`Arrange`] puts its commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArrangePlace {
    /// Just above (newer than) this commit.
    Above(String),
    /// Just below (older than) this commit.
    Below(String),
    /// Squashed into this commit, where it is.
    Into(String),
}

impl ArrangePlace {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Above(_) => "above",
            Self::Below(_) => "below",
            Self::Into(_) => "into",
        }
    }

    /// From the ids GDScript uses.
    pub fn from_id(id: &str, target: &str) -> Option<Self> {
        let target = target.to_owned();
        Some(match id {
            "above" => Self::Above(target),
            "below" => Self::Below(target),
            "into" => Self::Into(target),
            _ => return None,
        })
    }

    pub fn target(&self) -> &str {
        match self {
            Self::Above(oid) | Self::Below(oid) | Self::Into(oid) => oid,
        }
    }

    pub fn kind(&self) -> RewriteKind {
        match self {
            Self::Above(_) | Self::Below(_) => RewriteKind::Move,
            Self::Into(_) => RewriteKind::SquashInto,
        }
    }
}

/// Commits of the current branch moved together, in the order they have
/// there, or squashed into another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrange {
    /// In any order.
    pub oids: Vec<String>,
    pub place: ArrangePlace,
}

/// What an [`Arrange`] would do, worked out without touching the working
/// tree (each commit replayed in the new order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrangeCheck {
    pub arrange: Arrange,
    /// HEAD when it was checked.
    pub head: String,
    /// The first commit that would stop on conflicts.
    pub stop: Option<RebaseStop>,
    /// The squashed commit would change nothing (a commit and its revert):
    /// git would stop on it.
    pub cancels_out: bool,
}

/// [`RewriteAction`] without its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RewriteKind {
    Reword,
    Squash,
    Fixup,
    Drop,
    MoveUp,
    MoveDown,
    /// Commits moved to any place ([`Arrange`]).
    Move,
    /// Commits squashed into any other ([`Arrange`]).
    SquashInto,
    /// Changes folded into the commits that last touched their lines
    /// (`crate::absorb`).
    Absorb,
    /// The ticked changes folded into one commit.
    FoldIn,
}

impl RewriteKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Reword => "reword",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
            Self::MoveUp => "move_up",
            Self::MoveDown => "move_down",
            Self::Move => "move",
            Self::SquashInto => "squash_into",
            Self::Absorb => "absorb",
            Self::FoldIn => "fold_in",
        }
    }
}

/// Why an action cannot run on a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewriteBlock {
    /// No branch checked out.
    NoBranch,
    /// On a branch, but its commits are not read yet for where HEAD is
    /// now (the repository just opened, or HEAD just moved).
    Loading,
    /// A merge commit sits between it and HEAD (or it is one).
    PastMerge,
    /// The default branch has it.
    OnBase,
    /// Older than [`REWRITABLE_LIMIT`] commits.
    TooFar,
    /// Squash, fixup or move down on a commit whose parent cannot be edited.
    NoParent,
    /// Move up on HEAD.
    AtHead,
    /// Reword or squash with an empty message.
    NoMessage,
    /// An [`Arrange`] that leaves the commits as they are.
    Unchanged,
}

impl RewriteBlock {
    pub fn id(self) -> &'static str {
        match self {
            Self::NoBranch => "no_branch",
            Self::Loading => "loading",
            Self::PastMerge => "past_merge",
            Self::OnBase => "on_base",
            Self::TooFar => "too_far",
            Self::NoParent => "no_parent",
            Self::AtHead => "at_head",
            Self::NoMessage => "no_message",
            Self::Unchanged => "unchanged",
        }
    }
}

/// One line of the rebase todo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RewriteStep {
    Pick(String),
    Reword {
        oid: String,
        message: String,
    },
    /// Fixed up into the step before, then that commit gets `message`.
    Squash {
        oid: String,
        message: String,
    },
    Fixup(String),
    Drop(String),
}

impl RewriteStep {
    pub fn oid(&self) -> &str {
        match self {
            Self::Pick(oid) | Self::Fixup(oid) | Self::Drop(oid) => oid,
            Self::Reword { oid, .. } | Self::Squash { oid, .. } => oid,
        }
    }

    fn message(&self) -> Option<&str> {
        match self {
            Self::Reword { message, .. } | Self::Squash { message, .. } => Some(message),
            _ => None,
        }
    }
}

/// A rebase of everything after `base` (`None`: from the root), steps in
/// order, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewritePlan {
    pub base: Option<String>,
    pub steps: Vec<RewriteStep>,
    /// Keeps a commit the new order leaves without changes, instead of
    /// stopping on it.
    pub keep_empty: bool,
}

impl RewritePlan {
    /// How many messages the todo reads (see [`RewritePlan::todo`]).
    pub fn message_count(&self) -> usize {
        self.steps.iter().filter(|s| s.message().is_some()).count()
    }

    /// The messages, in the order [`RewritePlan::todo`] numbers them.
    pub fn messages(&self) -> impl Iterator<Item = &str> {
        self.steps.iter().filter_map(RewriteStep::message)
    }

    /// The todo for `git rebase -i`; message `n` (0-based) is read from
    /// `message_file(n)` (an absolute path) by an `exec` line that amends
    /// the commit just made.
    pub fn todo(&self, message_file: impl Fn(usize) -> String) -> String {
        let mut out = String::new();
        let mut n = 0;
        for step in &self.steps {
            let (command, oid) = match step {
                RewriteStep::Pick(oid) | RewriteStep::Reword { oid, .. } => ("pick", oid),
                RewriteStep::Squash { oid, .. } | RewriteStep::Fixup(oid) => ("fixup", oid),
                RewriteStep::Drop(oid) => ("drop", oid),
            };
            out.push_str(&format!("{command} {oid}\n"));
            if step.message().is_some() {
                out.push_str(&format!(
                    "exec git commit --amend --allow-empty --no-verify -q -F {}\n",
                    sh_quote(&message_file(n))
                ));
                n += 1;
            }
        }
        out
    }
}

/// `value` in single quotes for the shell git runs `exec` lines and the
/// sequence editor with (Windows paths with forward slashes).
pub fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\\', "/").replace('\'', r"'\''"))
}

impl Rewritable {
    pub fn index(&self, oid: &str) -> Option<usize> {
        self.commits.iter().position(|c| c.oid == oid)
    }

    pub fn commit(&self, oid: &str) -> Option<&RewritableCommit> {
        self.commits.iter().find(|c| c.oid == oid)
    }

    /// Why a commit that is in HEAD but not listed cannot be edited.
    fn past_stop(&self) -> RewriteBlock {
        match self.stop {
            RewriteStop::Merge => RewriteBlock::PastMerge,
            RewriteStop::Limit => RewriteBlock::TooFar,
            RewriteStop::Base | RewriteStop::Root => RewriteBlock::OnBase,
        }
    }

    /// The plan for `action` on `oid`, or why it cannot run. `oid` must be
    /// in HEAD (the caller checks: commits of other branches are not listed).
    pub fn plan(&self, oid: &str, action: &RewriteAction) -> Result<RewritePlan, RewriteBlock> {
        if self.head.is_empty() {
            return Err(RewriteBlock::NoBranch);
        }
        let i = self.index(oid).ok_or_else(|| self.past_stop())?;
        if let RewriteAction::Reword(m) | RewriteAction::Squash(m) = action {
            if m.trim().is_empty() {
                return Err(RewriteBlock::NoMessage);
            }
        }
        let parent_listed = i + 1 < self.commits.len();
        let needs_parent = matches!(
            action,
            RewriteAction::Squash(_) | RewriteAction::Fixup | RewriteAction::MoveDown
        );
        if needs_parent && !parent_listed {
            return Err(if self.commits[i].parent.is_none() {
                RewriteBlock::NoParent
            } else {
                match self.past_stop() {
                    RewriteBlock::OnBase => RewriteBlock::NoParent,
                    other => other,
                }
            });
        }
        if *action == RewriteAction::MoveUp && i == 0 {
            return Err(RewriteBlock::AtHead);
        }
        // The oldest commit the plan replays.
        let oldest = if needs_parent { i + 1 } else { i };
        let base = self.commits[oldest].parent.clone();
        // Oldest first.
        let mut order: Vec<usize> = (0..=oldest).rev().collect();
        match action {
            RewriteAction::MoveUp => {
                // [i, i-1] becomes [i-1, i].
                let at = order.iter().position(|&x| x == i).unwrap_or(0);
                order.swap(at, at + 1);
            }
            RewriteAction::MoveDown => order.swap(0, 1),
            _ => {}
        }
        let steps = order
            .into_iter()
            .map(|x| {
                let commit = self.commits[x].oid.clone();
                if x != i {
                    return RewriteStep::Pick(commit);
                }
                match action {
                    RewriteAction::Reword(message) => RewriteStep::Reword {
                        oid: commit,
                        message: message.clone(),
                    },
                    RewriteAction::Squash(message) => RewriteStep::Squash {
                        oid: commit,
                        message: message.clone(),
                    },
                    RewriteAction::Fixup => RewriteStep::Fixup(commit),
                    RewriteAction::Drop => RewriteStep::Drop(commit),
                    RewriteAction::MoveUp | RewriteAction::MoveDown => RewriteStep::Pick(commit),
                }
            })
            .collect();
        Ok(RewritePlan {
            base,
            steps,
            keep_empty: false,
        })
    }

    /// The indices of `arrange`'s commits, newest first, without the commit
    /// they are squashed into, and the index of its target.
    fn arranged(&self, arrange: &Arrange) -> Result<(Vec<usize>, usize), RewriteBlock> {
        if self.head.is_empty() {
            return Err(RewriteBlock::NoBranch);
        }
        let find = |oid: &str| self.index(oid).ok_or_else(|| self.past_stop());
        let target = find(arrange.place.target())?;
        let mut moved = arrange
            .oids
            .iter()
            .map(|oid| find(oid))
            .collect::<Result<Vec<_>, _>>()?;
        moved.sort_unstable();
        moved.dedup();
        if matches!(arrange.place, ArrangePlace::Into(_)) {
            moved.retain(|&i| i != target);
        }
        if moved.is_empty() {
            return Err(RewriteBlock::Unchanged);
        }
        Ok((moved, target))
    }

    /// The commits' indices, newest first, once `moved` sit in the gap
    /// above index `gap`.
    fn reordered(&self, moved: &[usize], gap: usize) -> Vec<usize> {
        let is_moved = |i: &usize| moved.binary_search(i).is_ok();
        let above = (0..gap).filter(|i| !is_moved(i));
        let below = (gap..self.commits.len()).filter(|i| !is_moved(i));
        above.chain(moved.iter().copied()).chain(below).collect()
    }

    /// The plan for `arrange`, or why it cannot run; a squash's result gets
    /// `message` ([`Self::squash_message`] suggests one). Every commit must
    /// be in HEAD, as for [`Self::plan`].
    pub fn plan_arrange(
        &self,
        arrange: &Arrange,
        message: &str,
    ) -> Result<RewritePlan, RewriteBlock> {
        let (moved, target) = self.arranged(arrange)?;
        let oid = |i: usize| self.commits[i].oid.clone();
        let (oldest, steps) = match arrange.place {
            ArrangePlace::Above(_) | ArrangePlace::Below(_) => {
                let below = matches!(arrange.place, ArrangePlace::Below(_));
                let order = self.reordered(&moved, target + usize::from(below));
                // The oldest commits that stay where they are are not replayed.
                let oldest = (0..order.len())
                    .rev()
                    .find(|&at| order[at] != at)
                    .ok_or(RewriteBlock::Unchanged)?;
                let steps = order[..=oldest]
                    .iter()
                    .rev()
                    .map(|&i| RewriteStep::Pick(oid(i)))
                    .collect();
                (oldest, steps)
            }
            ArrangePlace::Into(_) => {
                if message.trim().is_empty() {
                    return Err(RewriteBlock::NoMessage);
                }
                let newest_moved = moved[0];
                let oldest = target.max(moved[moved.len() - 1]);
                let mut steps = Vec::with_capacity(oldest + 1);
                for i in (0..=oldest).rev() {
                    if moved.binary_search(&i).is_ok() {
                        continue;
                    }
                    steps.push(RewriteStep::Pick(oid(i)));
                    if i != target {
                        continue;
                    }
                    // Oldest first, the message once they are all in.
                    steps.extend(moved.iter().rev().map(|&m| {
                        if m == newest_moved {
                            RewriteStep::Squash {
                                oid: oid(m),
                                message: message.to_owned(),
                            }
                        } else {
                            RewriteStep::Fixup(oid(m))
                        }
                    }));
                }
                (oldest, steps)
            }
        };
        Ok(RewritePlan {
            base: self.commits[oldest].parent.clone(),
            steps,
            keep_empty: true,
        })
    }

    /// How far below HEAD the newest moved commit, or the one squashed
    /// into, is after `arrange`.
    pub fn arranged_depth(&self, arrange: &Arrange) -> Option<usize> {
        let (moved, target) = self.arranged(arrange).ok()?;
        Some(match arrange.place {
            ArrangePlace::Into(_) => target - moved.iter().filter(|&&i| i < target).count(),
            ArrangePlace::Above(_) | ArrangePlace::Below(_) => {
                let gap = target + usize::from(matches!(arrange.place, ArrangePlace::Below(_)));
                gap - moved.iter().filter(|&&i| i < gap).count()
            }
        })
    }

    /// Where a drop in the gap above row `row` of a list goes: above the
    /// next commit of this branch below the gap, whatever other rows are
    /// between, or below the oldest. `rows` are the commits' rows (`None`:
    /// not in the list) and `base_row` that of the oldest one's parent.
    pub fn place_in_gap(
        &self,
        row: usize,
        rows: &[Option<usize>],
        base_row: Option<usize>,
    ) -> Result<ArrangePlace, RewriteBlock> {
        let below = rows.iter().position(|r| r.is_some_and(|r| r >= row));
        if let Some(commit) = below.and_then(|i| self.commits.get(i)) {
            return Ok(ArrangePlace::Above(commit.oid.clone()));
        }
        match self.commits.last() {
            Some(oldest) if base_row.is_none_or(|base| row <= base) => {
                Ok(ArrangePlace::Below(oldest.oid.clone()))
            }
            Some(_) => Err(self.past_stop()),
            None => Err(if self.head.is_empty() {
                RewriteBlock::NoBranch
            } else {
                self.past_stop()
            }),
        }
    }

    /// The suggested message for squashing `arrange`'s commits, `(summary,
    /// body)`: the target's, then each squashed commit's, oldest first.
    pub fn squash_message(&self, arrange: &Arrange) -> Option<(String, String)> {
        let (moved, target) = self.arranged(arrange).ok()?;
        let into = &self.commits[target];
        let mut parts = vec![into.body.trim().to_owned()];
        for &i in moved.iter().rev() {
            parts.push(self.commits[i].subject.trim().to_owned());
            parts.push(self.commits[i].body.trim().to_owned());
        }
        parts.retain(|p| !p.is_empty());
        Some((into.subject.clone(), parts.join("\n\n")))
    }

    /// What `arrange` would rewrite: `(commits, pushed)`.
    pub fn arrange_reach(&self, arrange: &Arrange) -> Result<(usize, usize), RewriteBlock> {
        // The message does not change what is rewritten.
        self.plan_arrange(arrange, "-").map(|p| self.reach_of(&p))
    }

    /// What `action` on `oid` would rewrite: `(commits, pushed)`.
    pub fn reach(&self, oid: &str, action: &RewriteAction) -> Result<(usize, usize), RewriteBlock> {
        self.plan(oid, action).map(|p| self.reach_of(&p))
    }

    fn reach_of(&self, plan: &RewritePlan) -> (usize, usize) {
        let oids: HashSet<&str> = plan.steps.iter().map(RewriteStep::oid).collect();
        let pushed = self
            .commits
            .iter()
            .filter(|c| c.pushed && oids.contains(c.oid.as_str()))
            .count();
        (plan.steps.len(), pushed)
    }
}

/// Whether an edit that rewrites `commits`, `pushed` of them pushed, asks first.
pub fn needs_confirm(commits: usize, pushed: usize) -> bool {
    pushed > 0 || commits > REWRITE_CONFIRM_FROM
}

/// Commits from `git log -z --first-parent` with [`REWRITABLE_LOG_FORMAT`],
/// newest first, read with `-n` one past [`REWRITABLE_LIMIT`]. `outgoing`
/// holds the commits not pushed.
/// Stops before the first merge, after the root or at the limit.
pub fn parse_rewritable(output: &[u8], head: &str, outgoing: &HashSet<String>) -> Rewritable {
    let fields: Vec<&[u8]> = output.split(|&b| b == 0).collect();
    let mut out = Rewritable {
        head: head.to_owned(),
        ..Rewritable::default()
    };
    for chunk in fields.chunks(3).filter(|c| c.len() == 3) {
        // `log -z` separates commits with a NUL: the next hash may start
        // with a newline left from the message.
        let oid = text(chunk[0]).trim().to_owned();
        if oid.is_empty() {
            continue;
        }
        let parents: Vec<String> = text(chunk[1])
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if parents.len() > 1 {
            out.stop = RewriteStop::Merge;
            return out;
        }
        if out.commits.len() == REWRITABLE_LIMIT {
            out.stop = RewriteStop::Limit;
            return out;
        }
        let (subject, body) = crate::changes::split_message(&text(chunk[2]));
        let root = parents.is_empty();
        out.commits.push(RewritableCommit {
            pushed: !outgoing.contains(&oid),
            oid,
            parent: parents.into_iter().next(),
            subject,
            body,
        });
        if root {
            out.stop = RewriteStop::Root;
            return out;
        }
    }
    out.stop = RewriteStop::Base;
    out
}

/// A history edit made here, for the undo strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteDone {
    pub kind: RewriteKind,
    /// The edited commit's subject (the new one after a reword or squash).
    pub subject: String,
    /// The branch's upstream commit when the edit ran: the undo is offered
    /// until it moves (a push).
    pub upstream: Option<String>,
    /// Absorb: the changes (hunks) moved and the commits they went into.
    /// An [`Arrange`]: `commits` moved or squashed.
    pub changes: u32,
    pub commits: u32,
    /// The edit took changes from the working copy: its undo keeps every
    /// file as it is, so they show as changes again.
    pub keep_files: bool,
    /// The edited commit as it is after the edit, when the edit keeps it (a
    /// reword's new commit, the newest one moved, the one squashed into), so the history can keep it selected.
    pub oid: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(oid: &str, parent: Option<&str>, pushed: bool) -> RewritableCommit {
        RewritableCommit {
            oid: oid.to_owned(),
            parent: parent.map(str::to_owned),
            subject: format!("subject {oid}"),
            body: String::new(),
            pushed,
        }
    }

    /// d (HEAD) → c → b → a, `a`'s parent `base` on the default branch;
    /// `a` and `b` pushed.
    fn list() -> Rewritable {
        Rewritable {
            head: "d".to_owned(),
            commits: vec![
                commit("d", Some("c"), false),
                commit("c", Some("b"), false),
                commit("b", Some("a"), true),
                commit("a", Some("base"), true),
            ],
            stop: RewriteStop::Base,
        }
    }

    fn oids(plan: &RewritePlan) -> Vec<String> {
        plan.steps
            .iter()
            .map(|s| {
                let tag = match s {
                    RewriteStep::Pick(_) => "pick",
                    RewriteStep::Reword { .. } => "reword",
                    RewriteStep::Squash { .. } => "squash",
                    RewriteStep::Fixup(_) => "fixup",
                    RewriteStep::Drop(_) => "drop",
                };
                format!("{tag} {}", s.oid())
            })
            .collect()
    }

    #[test]
    fn plans_each_action() {
        let list = list();
        let plan = list
            .plan("c", &RewriteAction::Reword("new".into()))
            .unwrap();
        assert_eq!(plan.base.as_deref(), Some("b"));
        assert_eq!(oids(&plan), ["reword c", "pick d"]);
        let plan = list.plan("c", &RewriteAction::Drop).unwrap();
        assert_eq!(oids(&plan), ["drop c", "pick d"]);
        let plan = list.plan("c", &RewriteAction::Fixup).unwrap();
        assert_eq!(plan.base.as_deref(), Some("a"));
        assert_eq!(oids(&plan), ["pick b", "fixup c", "pick d"]);
        let plan = list
            .plan("c", &RewriteAction::Squash("both".into()))
            .unwrap();
        assert_eq!(oids(&plan), ["pick b", "squash c", "pick d"]);
        let plan = list.plan("b", &RewriteAction::MoveUp).unwrap();
        assert_eq!(plan.base.as_deref(), Some("a"));
        assert_eq!(oids(&plan), ["pick c", "pick b", "pick d"]);
        let plan = list.plan("b", &RewriteAction::MoveDown).unwrap();
        assert_eq!(plan.base.as_deref(), Some("base"));
        assert_eq!(oids(&plan), ["pick b", "pick a", "pick c", "pick d"]);
        let plan = list.plan("d", &RewriteAction::Drop).unwrap();
        assert_eq!(oids(&plan), ["drop d"]);
    }

    #[test]
    fn blocks_what_cannot_run() {
        let list = list();
        assert_eq!(
            list.plan("d", &RewriteAction::MoveUp),
            Err(RewriteBlock::AtHead)
        );
        assert_eq!(
            list.plan("a", &RewriteAction::Fixup),
            Err(RewriteBlock::NoParent)
        );
        assert_eq!(
            list.plan("a", &RewriteAction::MoveDown),
            Err(RewriteBlock::NoParent)
        );
        assert_eq!(
            list.plan("base", &RewriteAction::Drop),
            Err(RewriteBlock::OnBase)
        );
        assert_eq!(
            list.plan("c", &RewriteAction::Reword("  ".into())),
            Err(RewriteBlock::NoMessage)
        );
        let merged = Rewritable {
            stop: RewriteStop::Merge,
            ..list.clone()
        };
        assert_eq!(
            merged.plan("old", &RewriteAction::Drop),
            Err(RewriteBlock::PastMerge)
        );
        assert_eq!(
            merged.plan("a", &RewriteAction::Fixup),
            Err(RewriteBlock::PastMerge)
        );
        assert_eq!(
            Rewritable::default().plan("a", &RewriteAction::Drop),
            Err(RewriteBlock::NoBranch)
        );
    }

    #[test]
    fn plans_from_the_root() {
        let list = Rewritable {
            head: "b".into(),
            commits: vec![commit("b", Some("a"), false), commit("a", None, false)],
            stop: RewriteStop::Root,
        };
        let plan = list.plan("b", &RewriteAction::Fixup).unwrap();
        assert_eq!(plan.base, None);
        assert_eq!(oids(&plan), ["pick a", "fixup b"]);
        assert_eq!(
            list.plan("a", &RewriteAction::Fixup),
            Err(RewriteBlock::NoParent)
        );
    }

    fn arrange(oids: &[&str], id: &str, target: &str) -> Arrange {
        Arrange {
            oids: oids.iter().map(|&o| o.to_owned()).collect(),
            place: ArrangePlace::from_id(id, target).unwrap(),
        }
    }

    /// The plan's base and steps, and where the edited commit ends up.
    fn arranged(list: &Rewritable, a: &Arrange) -> (String, Vec<String>, usize) {
        let plan = list.plan_arrange(a, "msg").unwrap();
        let base = plan.base.clone().unwrap_or_else(|| "root".to_owned());
        (base, oids(&plan), list.arranged_depth(a).unwrap())
    }

    #[test]
    fn arranges_moves() {
        let list = list();
        let case = |oids: &[&str], id: &str, target: &str| {
            let (base, steps, depth) = arranged(&list, &arrange(oids, id, target));
            format!("{base}: {} @{depth}", steps.join(" ").replace("pick ", ""))
        };
        assert_eq!(case(&["a"], "above", "c"), "base: b c a d @1");
        assert_eq!(case(&["a"], "above", "d"), "base: b c d a @0", "to HEAD");
        assert_eq!(case(&["d"], "below", "a"), "base: d a b c @3", "to the end");
        // The commits below the change are not replayed.
        assert_eq!(case(&["d"], "above", "b"), "b: d c @1");
        // Several keep their order, wherever they were.
        assert_eq!(case(&["b", "d"], "below", "a"), "base: b d a c @2");
        assert_eq!(case(&["b", "d"], "above", "c"), "a: c b d @0");
        let blocked = |oids: &[&str], id: &str, target: &str| {
            list.plan_arrange(&arrange(oids, id, target), "msg")
                .expect_err("blocked")
        };
        assert_eq!(blocked(&["d"], "above", "c"), RewriteBlock::Unchanged);
        assert_eq!(blocked(&["c"], "above", "c"), RewriteBlock::Unchanged);
        assert_eq!(blocked(&["c", "b"], "below", "c"), RewriteBlock::Unchanged);
        assert_eq!(blocked(&[], "above", "c"), RewriteBlock::Unchanged);
        assert_eq!(blocked(&["base"], "above", "c"), RewriteBlock::OnBase);
        assert_eq!(blocked(&["c"], "above", "base"), RewriteBlock::OnBase);
        assert_eq!(
            Rewritable::default().plan_arrange(&arrange(&["a"], "above", "b"), ""),
            Err(RewriteBlock::NoBranch)
        );
        assert_eq!(
            list.arrange_reach(&arrange(&["d"], "above", "a")),
            Ok((3, 1))
        );
    }

    #[test]
    fn finds_the_place_of_a_gap() {
        let list = list();
        // Row 0 and 3 are another branch's; `b` is filtered out.
        let rows = [Some(1), Some(2), None, Some(4)];
        let place = |row: usize| list.place_in_gap(row, &rows, Some(6));
        assert_eq!(place(0), Ok(ArrangePlace::Above("d".into())));
        assert_eq!(place(2), Ok(ArrangePlace::Above("c".into())));
        assert_eq!(place(3), Ok(ArrangePlace::Above("a".into())));
        assert_eq!(place(4), Ok(ArrangePlace::Above("a".into())));
        assert_eq!(place(6), Ok(ArrangePlace::Below("a".into())));
        assert_eq!(place(7), Err(RewriteBlock::OnBase));
        assert_eq!(
            list.place_in_gap(9, &rows, None),
            Ok(ArrangePlace::Below("a".into()))
        );
    }

    #[test]
    fn arranges_squashes() {
        let mut list = list();
        list.commits[1].body = "body c".into();
        list.commits[2].body = "body b".into();
        let case = |oids: &[&str], target: &str| {
            let (base, steps, depth) = arranged(&list, &arrange(oids, "into", target));
            format!("{base}: {} @{depth}", steps.join(", "))
        };
        assert_eq!(case(&["d"], "b"), "a: pick b, squash d, pick c @1");
        // Into a newer commit: the result stays where that one is.
        assert_eq!(
            case(&["a", "c"], "d"),
            "base: pick b, pick d, fixup a, squash c @0"
        );
        // The target may be among them (a selection into its oldest).
        assert_eq!(case(&["c", "b"], "b"), "a: pick b, squash c, pick d @1");
        let into = |oids: &[&str], target: &str| arrange(oids, "into", target);
        assert_eq!(
            list.plan_arrange(&into(&["b"], "b"), "msg"),
            Err(RewriteBlock::Unchanged)
        );
        assert_eq!(
            list.plan_arrange(&into(&["c"], "b"), " "),
            Err(RewriteBlock::NoMessage)
        );
        assert_eq!(
            list.squash_message(&into(&["d", "c"], "b")),
            Some((
                "subject b".to_owned(),
                "body b\n\nsubject c\n\nbody c\n\nsubject d".to_owned()
            ))
        );
    }

    #[test]
    fn counts_what_is_rewritten() {
        let list = list();
        assert_eq!(list.reach("d", &RewriteAction::Drop), Ok((1, 0)));
        assert_eq!(list.reach("c", &RewriteAction::Fixup), Ok((3, 1)));
        assert_eq!(list.reach("a", &RewriteAction::Drop), Ok((4, 2)));
        assert!(!needs_confirm(3, 0));
        assert!(needs_confirm(3, 1));
        assert!(needs_confirm(51, 0));
    }

    #[test]
    fn writes_the_todo() {
        let list = list();
        let plan = list
            .plan("c", &RewriteAction::Squash("both".into()))
            .unwrap();
        let todo = plan.todo(|n| format!("C:\\it's\\msg-{n}"));
        assert_eq!(
            todo,
            "pick b\nfixup c\nexec git commit --amend --allow-empty --no-verify -q -F 'C:/it'\\''s/msg-0'\npick d\n"
        );
        assert_eq!(plan.messages().collect::<Vec<_>>(), ["both"]);
    }

    #[test]
    fn parses_the_log() {
        let outgoing: HashSet<String> = ["d".to_owned()].into();
        let log = b"d\0c\0Fix it\n\nBody\n\0\nc\0b\0Two\n\0\nb\0m1 m2\0Merge\n\0";
        let list = parse_rewritable(log, "d", &outgoing);
        assert_eq!(list.stop, RewriteStop::Merge);
        assert_eq!(list.commits.len(), 2);
        assert_eq!(list.commits[0].subject, "Fix it");
        assert_eq!(list.commits[0].body, "Body");
        assert!(!list.commits[0].pushed);
        assert!(list.commits[1].pushed);
        let root = parse_rewritable(b"a\0\0Root\n\0", "a", &outgoing);
        assert_eq!(root.stop, RewriteStop::Root);
        assert_eq!(root.commits[0].parent, None);
        let base = parse_rewritable(b"a\0z\0One\n\0", "a", &outgoing);
        assert_eq!(base.stop, RewriteStop::Base);
    }
}
