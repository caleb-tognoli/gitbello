//! Stacked branches: which local branches sit on which, and how each
//! stands against the branch below it.
//!
//! A link (branch → parent, plus the parent's tip when last seen inside the
//! branch) lives in the repository's local git config as
//! `branch.<name>.gitbelloParent` / `branch.<name>.gitbelloParentTip`, so
//! `git branch -m` carries it and `git branch -d` drops it. An empty
//! `gitbelloParent` marks a branch taken out of its stack by hand.
//!
//! Links are recorded by hand (Stack on…) or inferred from where a branch
//! was created: its reflog's first entry, `branch: Created from feat-a`,
//! when `feat-a` is an unmerged local branch that is not a base and the
//! commit the branch started at is still in its history. A branch that
//! merely contains another's commits gets no link. A stack's base (the
//! default branch, or a shared-looking one such as `develop`) is not a
//! member.
//!
//! This module is the model and the pure logic that builds it from what
//! [`crate::runtime::read_stacks`] reads; it runs no git itself.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::git::GitError;
use crate::ops::is_shared_branch_name;
use crate::repo::{Ref, RefKind, Tracking};

/// The config key (under `branch.<name>.`) holding a branch's parent.
pub const PARENT_KEY: &str = "gitbelloParent";
/// The config key holding the parent's tip as last seen in the branch.
pub const PARENT_TIP_KEY: &str = "gitbelloParentTip";

/// Commits the ancestry walk reads at most; past that, ancestry is asked of
/// git pair by pair.
pub const STACK_WALK_LIMIT: usize = 20_000;

/// A link as the config stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLink {
    pub branch: String,
    /// `Some("")` marks a branch removed from its stack by hand.
    pub parent: Option<String>,
    pub tip: Option<String>,
}

/// One reflog entry the stack read looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflogLine {
    /// The commit the ref moved to.
    pub oid: String,
    /// Unix seconds.
    pub time: i64,
    /// `branch: Created from feat-a`, `checkout: moving from a to b`.
    pub subject: String,
}

/// What the reflogs say about where branches came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackReflogs {
    /// Each local branch's first reflog entry, by short name.
    pub created: HashMap<String, ReflogLine>,
    /// The `checkout: moving from … to …` entries of every worktree's HEAD
    /// reflog (to tell what `Created from HEAD` meant).
    pub checkouts: Vec<ReflogLine>,
    /// `(old, new)` short names of branch renames, oldest first; read only
    /// when a link names a branch that is gone.
    pub renames: Vec<(String, String)>,
}

/// Where a link came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSource {
    /// Stored in the config.
    Recorded,
    /// Inferred from the branch's creation entry; not stored yet.
    Inferred,
    /// Stored under the parent's old name, repaired from its rename.
    Renamed,
}

/// How a branch's commits are in the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeKind {
    /// Its tip is in the base.
    Plain,
    /// The base has its whole change in one commit, or each commit's change
    /// (squash or rebase merge; the Delete worktree check).
    Squash,
}

/// What a member sits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parent {
    /// The stack's base: the member is a stack's bottom.
    Base,
    /// Another member.
    Branch(String),
    /// A branch that no longer exists (deleted, no rename found); the
    /// member counts as a bottom.
    Gone(String),
}

impl Parent {
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Base => None,
            Self::Branch(name) | Self::Gone(name) => Some(name),
        }
    }
}

/// How a member stands against what it sits on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BranchState {
    /// Its parent's tip is no longer in its history (the parent was edited,
    /// rebased or moved on): Restack replays it onto the parent.
    pub out_of_date: bool,
    /// A bottom whose history lacks the stack's onto: the base moved.
    pub base_moved: bool,
    /// The member itself is merged into the base. `Squash` is known only
    /// once the merged check ran ([`Stacks::squash_checked`]).
    pub merged: Option<MergeKind>,
    /// Its parent is merged (also a gone parent whose last seen tip is).
    pub parent_merged: Option<MergeKind>,
    /// Its parent is gone and not known to be merged yet: the merged check
    /// decides (merged, or the link is dropped and it stays a bottom).
    pub parent_missing: bool,
}

impl BranchState {
    /// Nothing for Restack to do here.
    pub fn up_to_date(&self) -> bool {
        !self.out_of_date && !self.base_moved && self.parent_merged.is_none()
    }
}

/// A branch in a stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackMember {
    /// Short name.
    pub branch: String,
    pub tip: String,
    pub parent: Parent,
    /// The parent's tip as last seen in this branch (recorded, or found):
    /// Restack's old base (`rebase --onto <new> <old>`). `None` for a
    /// bottom on the base.
    pub parent_tip: Option<String>,
    pub source: Option<LinkSource>,
    /// Members sitting on it, A–Z.
    pub children: Vec<String>,
    /// The worktree it is checked out in.
    pub worktree: Option<PathBuf>,
    /// Full name of its upstream.
    pub upstream: Option<String>,
    pub tracking: Tracking,
    /// Commits it has that its parent (a bottom: the base) lacks.
    pub ahead_of_parent: u32,
    pub state: BranchState,
}

/// Branches sitting on each other above one base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    /// The base as the bar shows it: `main` (or `origin/main` without a
    /// local branch).
    pub base: String,
    /// What the stack goes onto: the newer of the local base and its
    /// upstream as last fetched (`origin/main` when `main` is only behind
    /// it, else `main`).
    pub onto: String,
    pub onto_oid: String,
    /// Bottoms first; every member after its parent.
    pub members: Vec<StackMember>,
}

/// A branch's place in its stack, as the bar shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    /// From the bottom up to the branch itself.
    pub below: Vec<String>,
    /// Above the branch while each member has one child.
    pub above: Vec<String>,
    /// Members of the chain with more than one child, and how many others
    /// sit on them besides the chain's next member.
    pub forks: Vec<(String, usize)>,
}

impl Stack {
    pub fn member(&self, branch: &str) -> Option<&StackMember> {
        self.members.iter().find(|m| m.branch == branch)
    }

    /// Members with nothing on them.
    pub fn tips(&self) -> Vec<&StackMember> {
        self.members
            .iter()
            .filter(|m| m.children.is_empty())
            .collect()
    }

    /// `branch`'s chain: down to the bottom, and up while there is one
    /// child.
    pub fn chain(&self, branch: &str) -> Option<Chain> {
        let mut below = vec![self.member(branch)?.branch.clone()];
        while let Some(Parent::Branch(parent)) = self.member(&below[0]).map(|m| &m.parent) {
            if below.contains(parent) {
                break;
            }
            below.insert(0, parent.clone());
        }
        let mut above = Vec::new();
        let mut at = branch.to_owned();
        while let Some(member) = self.member(&at) {
            match member.children.as_slice() {
                [only] if !below.contains(only) && !above.contains(only) => {
                    above.push(only.clone());
                    at = only.clone();
                }
                _ => break,
            }
        }
        let forks = below
            .iter()
            .chain(above.iter())
            .filter_map(|name| {
                let member = self.member(name)?;
                let next_in_chain = member
                    .children
                    .iter()
                    .filter(|c| below.contains(c) || above.contains(c))
                    .count();
                let others = member.children.len() - next_in_chain;
                (member.children.len() > 1).then(|| (name.clone(), others))
            })
            .collect();
        Some(Chain {
            below,
            above,
            forks,
        })
    }
}

/// A change to the stored links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkEdit {
    /// Links `branch` to `parent`, last seen at `tip`.
    Set {
        branch: String,
        parent: String,
        tip: String,
    },
    /// The parent's tip moved on and is still in the branch.
    Tip { branch: String, tip: String },
    /// Taken out by hand: an empty parent, so nothing infers it again.
    Remove { branch: String },
    /// Forgets the link (its parent is gone and not merged).
    Forget { branch: String },
}

impl LinkEdit {
    pub fn branch(&self) -> &str {
        match self {
            Self::Set { branch, .. }
            | Self::Tip { branch, .. }
            | Self::Remove { branch }
            | Self::Forget { branch } => branch,
        }
    }
}

/// Every stack of a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stacks {
    pub stacks: Vec<Stack>,
    /// What the read found that the config does not say yet (inferred
    /// links, tips that moved on, repaired renames): recorded silently by
    /// [`crate::runtime::record_stack_links`].
    pub pending: Vec<LinkEdit>,
    /// Squash merges were looked for ([`crate::runtime::check_stacks_merged`]).
    pub squash_checked: bool,
}

impl Stacks {
    /// The stack `branch` is a member of.
    pub fn stack_of(&self, branch: &str) -> Option<&Stack> {
        self.stacks.iter().find(|s| s.member(branch).is_some())
    }

    pub fn member(&self, branch: &str) -> Option<&StackMember> {
        self.stack_of(branch).and_then(|s| s.member(branch))
    }
}

/// The base a repository's stacks go on by default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultBase {
    /// The local default branch (`main`), when there is one.
    pub local: Option<String>,
    /// Its remote counterpart (`origin/main`), when there is one.
    pub remote: Option<String>,
}

/// The git `rev-list --parents` walk of the stacks' commits above their
/// bases: each commit with its parents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walk {
    pub parents: HashMap<String, Vec<String>>,
    /// The walk stopped at [`STACK_WALK_LIMIT`].
    pub truncated: bool,
}

/// The git questions the walk cannot answer, asked pair by pair.
pub trait AncestryCheck {
    /// Whether `ancestor` is in `of`'s history.
    fn is_ancestor(&mut self, ancestor: &str, of: &str) -> Result<bool, GitError>;
    /// The best common ancestor of `a` and `b`.
    fn merge_base(&mut self, a: &str, b: &str) -> Result<Option<String>, GitError>;
}

/// What [`build_stacks`] works from.
pub struct StackInput<'a> {
    pub refs: &'a [Ref],
    pub links: &'a [StoredLink],
    pub reflogs: &'a StackReflogs,
    pub default_base: &'a DefaultBase,
    pub walk: &'a Walk,
    /// Every stack has the same base, so the walk tells which bottoms have
    /// it (else git is asked).
    pub single_base: bool,
}

/// `branch: Created from X` → `X`.
pub fn created_from(subject: &str) -> Option<&str> {
    subject
        .strip_prefix("branch: Created from ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// `branch: renamed refs/heads/a to refs/heads/b` → `(a, b)`.
pub fn renamed(subject: &str) -> Option<(String, String)> {
    let rest = subject
        .strip_prefix("branch: renamed ")
        .or_else(|| subject.strip_prefix("Branch: renamed "))?;
    let (old, new) = rest.split_once(" to ")?;
    let short = |s: &str| s.trim().strip_prefix("refs/heads/").map(str::to_owned);
    Some((short(old)?, short(new)?))
}

/// `checkout: moving from a to b` → `(a, b)`.
pub fn moved(subject: &str) -> Option<(&str, &str)> {
    subject
        .strip_prefix("checkout: moving from ")?
        .split_once(" to ")
}

/// A reflog file's line: `<old> <new> <name> <email> <time> <tz>\t<subject>`.
pub fn parse_reflog_line(line: &str) -> Option<ReflogLine> {
    let (head, subject) = line.split_once('\t')?;
    let mut fields = head.split_whitespace();
    let _old = fields.next()?;
    let new = fields.next()?;
    let rest: Vec<&str> = fields.collect();
    let time = rest.get(rest.len().checked_sub(2)?)?.parse().ok()?;
    Some(ReflogLine {
        oid: new.to_owned(),
        time,
        subject: subject.trim_end_matches(['\r', '\n']).to_owned(),
    })
}

/// `git config --null --get-regexp` output of the link keys.
pub fn parse_links(output: &[u8]) -> Vec<StoredLink> {
    let parent_suffix = format!(".{}", PARENT_KEY.to_ascii_lowercase());
    let tip_suffix = format!(".{}", PARENT_TIP_KEY.to_ascii_lowercase());
    let mut links: Vec<StoredLink> = Vec::new();
    for entry in output.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let text = String::from_utf8_lossy(entry);
        let (key, value) = text.split_once('\n').unwrap_or((&text, ""));
        let Some(rest) = key.strip_prefix("branch.") else {
            continue;
        };
        let (branch, is_tip) = if let Some(b) = rest.strip_suffix(&tip_suffix) {
            (b, true)
        } else if let Some(b) = rest.strip_suffix(&parent_suffix) {
            (b, false)
        } else {
            continue;
        };
        let at = match links.iter().position(|l| l.branch == branch) {
            Some(at) => at,
            None => {
                links.push(StoredLink {
                    branch: branch.to_owned(),
                    parent: None,
                    tip: None,
                });
                links.len() - 1
            }
        };
        if is_tip {
            links[at].tip = Some(value.to_owned()).filter(|v| !v.is_empty());
        } else {
            links[at].parent = Some(value.to_owned());
        }
    }
    links
}

/// The local default branch and its remote counterpart from the refs:
/// `remote_base` is the default base as [`crate::worktrees::default_base`]
/// gives it (`origin/main`, or `main` without a remote); `fallback` names a
/// local branch to use when there is none (`init.defaultBranch`).
pub fn default_base(
    refs: &[Ref],
    remote_base: Option<&str>,
    fallback: Option<&str>,
) -> DefaultBase {
    let local_exists = |name: &str| {
        refs.iter()
            .any(|r| r.kind == RefKind::Branch && r.short_name == name)
    };
    let remote_ref = |short: &str| {
        refs.iter()
            .find(|r| matches!(r.kind, RefKind::RemoteBranch { .. }) && r.short_name == short)
    };
    match remote_base {
        Some(base) if remote_ref(base).is_some() => {
            let local = remote_ref(base)
                .and_then(|r| r.remote_branch_name())
                .filter(|l| local_exists(l))
                .map(str::to_owned);
            DefaultBase {
                local,
                remote: Some(base.to_owned()),
            }
        }
        Some(base) if local_exists(base) => DefaultBase {
            local: Some(base.to_owned()),
            remote: None,
        },
        _ => DefaultBase {
            local: fallback.filter(|f| local_exists(f)).map(str::to_owned),
            remote: None,
        },
    }
}

/// Whether short name `name` is a base rather than a member: the default
/// branch, a shared-looking name, or a remote branch.
fn is_base_name(name: &str, refs: &[Ref], default: &DefaultBase) -> bool {
    if default.local.as_deref() == Some(name) || default.remote.as_deref() == Some(name) {
        return true;
    }
    if is_shared_branch_name(name) {
        return true;
    }
    let local = refs
        .iter()
        .any(|r| r.kind == RefKind::Branch && r.short_name == name);
    !local
        && refs
            .iter()
            .any(|r| matches!(r.kind, RefKind::RemoteBranch { .. }) && r.short_name == name)
}

/// The base named by a creation entry's `X` or a link to a base, as a
/// short name: `main`, `origin/main`, `develop`.
fn base_named(x: &str, refs: &[Ref], default: &DefaultBase) -> Option<String> {
    let name = x
        .strip_prefix("refs/heads/")
        .or_else(|| x.strip_prefix("refs/remotes/"))
        .unwrap_or(x);
    is_base_name(name, refs, default).then(|| name.to_owned())
}

/// The local branch a creation entry `X` names, resolving `HEAD` through
/// the HEAD reflogs and a commit through the branch tips (only when one
/// branch matches).
fn creation_parent(
    branch: &str,
    entry: &ReflogLine,
    x: &str,
    tips: &HashMap<&str, &str>,
    reflogs: &StackReflogs,
) -> Option<String> {
    let unique_tip = |oid: &str| {
        let mut found = tips
            .iter()
            .filter(|(name, tip)| **name != branch && **tip == oid)
            .map(|(name, _)| *name);
        let first = found.next()?;
        found.next().is_none().then(|| first.to_owned())
    };
    if x == "HEAD" {
        let from = reflogs
            .checkouts
            .iter()
            .filter(|c| c.oid == entry.oid && c.time >= entry.time)
            .find_map(|c| moved(&c.subject).filter(|(_, to)| *to == branch))
            .map(|(from, _)| from.to_owned());
        return match from {
            Some(from) if tips.contains_key(from.as_str()) => Some(from),
            Some(from) if is_oid(&from) => unique_tip(&from),
            _ => unique_tip(&entry.oid),
        };
    }
    if is_oid(x) {
        return unique_tip(x);
    }
    let name = x.strip_prefix("refs/heads/").unwrap_or(x);
    tips.contains_key(name).then(|| name.to_owned())
}

fn is_oid(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The bases the stacks may sit on, each as `(onto, refs to exclude from
/// the walk)`: the default base, and every base a link or a creation entry
/// names (`develop`). Onto is a short name; the refs are full names.
pub fn ontos(
    refs: &[Ref],
    links: &[StoredLink],
    reflogs: &StackReflogs,
    default: &DefaultBase,
) -> Vec<(String, Vec<String>)> {
    let mut hints: Vec<Option<String>> = vec![None];
    for link in links {
        if let Some(parent) = link.parent.as_deref().filter(|p| !p.is_empty()) {
            hints.extend(base_named(parent, refs, default).map(Some));
        }
    }
    for entry in reflogs.created.values() {
        if let Some(x) = created_from(&entry.subject) {
            hints.extend(base_named(x, refs, default).map(Some));
        }
    }
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for hint in hints {
        let Some((base, onto)) = stack_base(hint.as_deref(), refs, default) else {
            continue;
        };
        if out.iter().any(|(o, _)| *o == onto) {
            continue;
        }
        let mut exclude = Vec::new();
        for name in [&base, &onto] {
            let full = refs
                .iter()
                .find(|r| r.short_name == *name && r.kind != RefKind::Tag)
                .map(|r| r.name.clone());
            if let Some(full) = full {
                if !exclude.contains(&full) {
                    exclude.push(full);
                }
            }
        }
        out.push((onto, exclude));
    }
    out
}

/// The tips the ancestry walk starts from: every branch that may be in a
/// stack, with the parents it may sit on.
pub fn walk_tips(refs: &[Ref], links: &[StoredLink], reflogs: &StackReflogs) -> Vec<String> {
    let tips: HashMap<&str, &str> = branch_tips(refs);
    let mut names: HashSet<&str> = HashSet::new();
    for link in links {
        if tips.contains_key(link.branch.as_str()) {
            names.insert(&link.branch);
        }
        if let Some(parent) = link.parent.as_deref().filter(|p| tips.contains_key(p)) {
            names.insert(parent);
        }
    }
    for (branch, entry) in &reflogs.created {
        let Some(x) = created_from(&entry.subject) else {
            continue;
        };
        if !tips.contains_key(branch.as_str()) {
            continue;
        }
        if let Some(parent) = creation_parent(branch, entry, x, &tips, reflogs) {
            names.insert(branch);
            if let Some((name, _)) = tips.get_key_value(parent.as_str()) {
                names.insert(name);
            }
        }
    }
    let mut out: Vec<String> = names
        .into_iter()
        .filter_map(|n| tips.get(n).map(|t| (*t).to_owned()))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn branch_tips(refs: &[Ref]) -> HashMap<&str, &str> {
    refs.iter()
        .filter(|r| r.kind == RefKind::Branch)
        .map(|r| (r.short_name.as_str(), r.target.as_str()))
        .collect()
}

/// Ancestry and counts over the walk, asking git for pairs it cannot answer.
struct Ancestry<'a> {
    walk: &'a Walk,
    check: &'a mut dyn AncestryCheck,
    reach: HashMap<String, HashSet<String>>,
}

impl Ancestry<'_> {
    /// The walk's commits `tip` reaches (empty when the walk lacks it).
    fn reach(&mut self, tip: &str) -> &HashSet<String> {
        if !self.reach.contains_key(tip) {
            let mut seen: HashSet<String> = HashSet::new();
            let mut todo = vec![tip.to_owned()];
            while let Some(oid) = todo.pop() {
                if let Some(parents) = self.walk.parents.get(&oid) {
                    if seen.insert(oid) {
                        todo.extend(parents.iter().cloned());
                    }
                }
            }
            self.reach.insert(tip.to_owned(), seen);
        }
        &self.reach[tip]
    }

    /// Whether `tip` is in a base (outside the walk); only meaningful when
    /// it was one of the walk's tips.
    fn in_base(&self, tip: &str) -> bool {
        !self.walk.truncated && !self.walk.parents.contains_key(tip)
    }

    /// Whether `ancestor` is in `of`'s history.
    fn is_ancestor(&mut self, ancestor: &str, of: &str) -> Result<bool, GitError> {
        if ancestor == of {
            return Ok(true);
        }
        let in_walk = self.walk.parents.contains_key(ancestor);
        let of_in_walk = self.walk.parents.contains_key(of);
        if in_walk && of_in_walk {
            if self.reach(of).contains(ancestor) {
                return Ok(true);
            }
            if !self.walk.truncated {
                return Ok(false);
            }
        }
        // In a base, or past the walk's end.
        if in_walk && !of_in_walk && !self.walk.truncated {
            // `of` is in a base; a commit outside every base is not in it.
            return Ok(false);
        }
        self.check.is_ancestor(ancestor, of)
    }

    /// Whether `tip`'s history has `onto` (excluded from the walk): it does
    /// exactly when one of its walk commits has `onto` as a parent, as long
    /// as `onto` is the walk's only base.
    fn contains(&mut self, onto: &str, tip: &str, single_base: bool) -> Result<bool, GitError> {
        if onto.is_empty() || tip == onto {
            return Ok(tip == onto);
        }
        if single_base && !self.walk.truncated {
            let walk = self.walk;
            return Ok(self.reach(tip).iter().any(|oid| {
                walk.parents
                    .get(oid)
                    .is_some_and(|p| p.iter().any(|p| p == onto))
            }));
        }
        self.check.is_ancestor(onto, tip)
    }

    /// Commits `tip` has that `base` lacks, among the walk's commits.
    fn ahead(&mut self, tip: &str, base: Option<&str>) -> u32 {
        let mine = self.reach(tip).clone();
        let theirs = match base {
            Some(base) => self.reach(base).clone(),
            None => HashSet::new(),
        };
        u32::try_from(mine.difference(&theirs).count()).unwrap_or(u32::MAX)
    }
}

/// A link once resolved: the parent exists, or it is gone.
struct Resolved {
    parent: Parent,
    tip: Option<String>,
    source: LinkSource,
    base_hint: Option<String>,
}

/// Builds every stack from what the read found. `check` asks git for the
/// ancestry the walk cannot answer.
pub fn build_stacks(input: &StackInput, check: &mut dyn AncestryCheck) -> Result<Stacks, GitError> {
    let refs = input.refs;
    let tips = branch_tips(refs);
    let default = input.default_base;
    let mut ancestry = Ancestry {
        walk: input.walk,
        check,
        reach: HashMap::new(),
    };
    let mut pending: Vec<LinkEdit> = Vec::new();
    let stored: HashMap<&str, &StoredLink> =
        input.links.iter().map(|l| (l.branch.as_str(), l)).collect();
    // Taken out by hand: never inferred as a parent either.
    let removed: HashSet<&str> = input
        .links
        .iter()
        .filter(|l| l.parent.as_deref() == Some(""))
        .map(|l| l.branch.as_str())
        .collect();
    let mut resolved: HashMap<String, Resolved> = HashMap::new();
    let mut base_hints: HashMap<String, String> = HashMap::new();

    let mut names: Vec<&str> = tips.keys().copied().collect();
    names.sort_unstable();
    for &branch in &names {
        if is_base_name(branch, refs, default) {
            continue;
        }
        let tip = tips[branch];
        // The creation entry: where it came from, and a base it names.
        let created = input.reflogs.created.get(branch);
        if let Some(x) = created.and_then(|e| created_from(&e.subject)) {
            if let Some(base) = base_named(x, refs, default) {
                base_hints.insert(branch.to_owned(), base);
            }
        }
        match stored
            .get(branch)
            .map(|l| (l.parent.as_deref(), l.tip.clone()))
        {
            Some((Some(""), _)) => continue,
            Some((Some(parent), recorded)) => {
                if let Some(base) = base_named(parent, refs, default) {
                    base_hints.insert(branch.to_owned(), base);
                    continue;
                }
                if tips.contains_key(parent) && parent != branch {
                    resolved.insert(
                        branch.to_owned(),
                        Resolved {
                            parent: Parent::Branch(parent.to_owned()),
                            tip: recorded,
                            source: LinkSource::Recorded,
                            base_hint: None,
                        },
                    );
                    continue;
                }
                match renamed_to(parent, &input.reflogs.renames, &tips) {
                    Some(new) if new != branch => {
                        resolved.insert(
                            branch.to_owned(),
                            Resolved {
                                parent: Parent::Branch(new.clone()),
                                tip: recorded,
                                source: LinkSource::Renamed,
                                base_hint: None,
                            },
                        );
                    }
                    _ => {
                        resolved.insert(
                            branch.to_owned(),
                            Resolved {
                                parent: Parent::Gone(parent.to_owned()),
                                tip: recorded,
                                source: LinkSource::Recorded,
                                base_hint: None,
                            },
                        );
                    }
                }
            }
            Some((None, _)) | None => {
                let Some(entry) = created else { continue };
                let Some(x) = created_from(&entry.subject) else {
                    continue;
                };
                let Some(parent) = creation_parent(branch, entry, x, &tips, input.reflogs) else {
                    continue;
                };
                if is_base_name(&parent, refs, default) {
                    base_hints.insert(branch.to_owned(), parent);
                    continue;
                }
                if removed.contains(parent.as_str()) {
                    continue;
                }
                let parent_tip = tips[parent.as_str()];
                // An unmerged parent, and the branch still has the commit
                // it started at (not rebased away since).
                if ancestry.in_base(parent_tip) || !ancestry.is_ancestor(&entry.oid, tip)? {
                    continue;
                }
                let seen = if ancestry.is_ancestor(parent_tip, tip)? {
                    parent_tip.to_owned()
                } else {
                    entry.oid.clone()
                };
                resolved.insert(
                    branch.to_owned(),
                    Resolved {
                        parent: Parent::Branch(parent),
                        tip: Some(seen),
                        source: LinkSource::Inferred,
                        base_hint: None,
                    },
                );
            }
        }
    }
    for (branch, hint) in &base_hints {
        if let Some(r) = resolved.get_mut(branch) {
            r.base_hint = Some(hint.clone());
        }
    }
    break_cycles(&mut resolved);

    // Tips refresh while the parent's tip is still in the branch; renames
    // and inferences get recorded.
    let mut keys: Vec<String> = resolved.keys().cloned().collect();
    keys.sort();
    for branch in &keys {
        let tip = tips[branch.as_str()].to_owned();
        let link = resolved.get_mut(branch).expect("key");
        match link.parent.clone() {
            Parent::Branch(parent) => {
                let parent_tip = tips[parent.as_str()].to_owned();
                let holds = ancestry.is_ancestor(&parent_tip, &tip)?;
                let old = link.tip.clone();
                if holds && old.as_deref() != Some(parent_tip.as_str()) {
                    link.tip = Some(parent_tip.clone());
                }
                if link.tip.is_none() {
                    link.tip = ancestry.check.merge_base(&parent_tip, &tip)?;
                }
                let new_tip = link.tip.clone().unwrap_or_default();
                match link.source {
                    LinkSource::Inferred | LinkSource::Renamed => pending.push(LinkEdit::Set {
                        branch: branch.clone(),
                        parent,
                        tip: new_tip,
                    }),
                    LinkSource::Recorded if old.as_deref() != Some(new_tip.as_str()) => {
                        pending.push(LinkEdit::Tip {
                            branch: branch.clone(),
                            tip: new_tip,
                        });
                    }
                    LinkSource::Recorded => {}
                }
            }
            Parent::Gone(_) if link.tip.is_none() => {
                // Nothing to tell a merged parent by: it stays a bottom.
                pending.push(LinkEdit::Forget {
                    branch: branch.clone(),
                });
            }
            Parent::Gone(_) => {}
            Parent::Base => {}
        }
    }

    // Members: every linked branch and every branch something sits on.
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for (branch, link) in &resolved {
        if let Parent::Branch(parent) = &link.parent {
            children
                .entry(parent.clone())
                .or_default()
                .push(branch.clone());
        }
    }
    for list in children.values_mut() {
        list.sort();
    }
    let is_member = |name: &str| resolved.contains_key(name) || children.contains_key(name);
    let root_of = |name: &str| -> String {
        let mut at = name.to_owned();
        let mut steps = 0;
        while let Some(Parent::Branch(parent)) = resolved.get(&at).map(|r| &r.parent) {
            at = parent.clone();
            steps += 1;
            if steps > resolved.len() {
                break;
            }
        }
        at
    };
    let mut roots: Vec<String> = names
        .iter()
        .filter(|n| is_member(n))
        .map(|n| root_of(n))
        .collect();
    roots.sort();
    roots.dedup();

    let mut stacks = Vec::new();
    for root in roots {
        let hint = resolved
            .get(&root)
            .and_then(|r| r.base_hint.clone())
            .or_else(|| base_hints.get(&root).cloned());
        let Some((base, onto)) = stack_base(hint.as_deref(), refs, default) else {
            continue;
        };
        let onto_oid = refs
            .iter()
            .find(|r| r.short_name == onto && r.kind != RefKind::Tag)
            .map(|r| r.target.clone())
            .unwrap_or_default();
        let mut order = vec![root.clone()];
        let mut at = 0;
        while at < order.len() {
            if let Some(list) = children.get(&order[at]) {
                for child in list {
                    if !order.contains(child) {
                        order.push(child.clone());
                    }
                }
            }
            at += 1;
        }
        let mut members = Vec::new();
        for name in &order {
            let Some(r) = refs
                .iter()
                .find(|r| r.kind == RefKind::Branch && &r.short_name == name)
            else {
                continue;
            };
            let link = resolved.get(name);
            let parent = link.map_or(Parent::Base, |l| l.parent.clone());
            let merged = ancestry.in_base(&r.target).then_some(MergeKind::Plain);
            let mut state = BranchState {
                merged,
                ..BranchState::default()
            };
            let parent_tip = link.and_then(|l| l.tip.clone());
            let ahead = match &parent {
                Parent::Branch(p) => {
                    let p_tip = tips[p.as_str()];
                    state.out_of_date = !ancestry.is_ancestor(p_tip, &r.target)?;
                    state.parent_merged = ancestry.in_base(p_tip).then_some(MergeKind::Plain);
                    ancestry.ahead(&r.target, Some(p_tip))
                }
                Parent::Gone(_) => {
                    // Its last seen tip in the base: the parent was merged.
                    match parent_tip.as_deref() {
                        Some(old)
                            if !onto_oid.is_empty() && ancestry.is_ancestor(old, &onto_oid)? =>
                        {
                            state.parent_merged = Some(MergeKind::Plain);
                        }
                        Some(_) => state.parent_missing = true,
                        None => {}
                    }
                    state.base_moved =
                        !ancestry.contains(&onto_oid, &r.target, input.single_base)?;
                    ancestry.ahead(&r.target, parent_tip.as_deref())
                }
                Parent::Base => {
                    state.base_moved =
                        !ancestry.contains(&onto_oid, &r.target, input.single_base)?;
                    ancestry.ahead(&r.target, None)
                }
            };
            members.push(StackMember {
                branch: name.clone(),
                tip: r.target.clone(),
                parent,
                parent_tip,
                source: link.map(|l| l.source),
                children: children.get(name).cloned().unwrap_or_default(),
                worktree: r.worktree.clone(),
                upstream: r.upstream.clone(),
                tracking: r.tracking,
                ahead_of_parent: ahead,
                state,
            });
        }
        stacks.push(Stack {
            base,
            onto,
            onto_oid,
            members,
        });
    }
    Ok(Stacks {
        stacks,
        pending,
        squash_checked: false,
    })
}

/// The branch a gone `name` was renamed to, following renames to one that
/// exists.
fn renamed_to(
    name: &str,
    renames: &[(String, String)],
    tips: &HashMap<&str, &str>,
) -> Option<String> {
    let mut at = name.to_owned();
    for _ in 0..16 {
        let (_, new) = renames.iter().rev().find(|(old, _)| *old == at)?;
        if tips.contains_key(new.as_str()) {
            return Some(new.clone());
        }
        at = new.clone();
    }
    None
}

/// Drops the link that closes a cycle (hand-made: a → b → a); the A–Z first
/// branch of the cycle becomes its bottom.
fn break_cycles(resolved: &mut HashMap<String, Resolved>) {
    let mut keys: Vec<String> = resolved.keys().cloned().collect();
    keys.sort();
    for start in keys {
        let mut path: Vec<String> = vec![start.clone()];
        let mut at = start.clone();
        while let Some(Parent::Branch(parent)) = resolved.get(&at).map(|r| r.parent.clone()) {
            if let Some(pos) = path.iter().position(|p| *p == parent) {
                let mut cycle: Vec<String> = path[pos..].to_vec();
                cycle.sort();
                resolved.remove(&cycle[0]);
                break;
            }
            path.push(parent.clone());
            at = parent;
        }
    }
}

/// A stack's base and onto from the base its bottom names (else the
/// default): `(base, onto)` short names.
fn stack_base(hint: Option<&str>, refs: &[Ref], default: &DefaultBase) -> Option<(String, String)> {
    let local = |name: &str| {
        refs.iter()
            .find(|r| r.kind == RefKind::Branch && r.short_name == name)
    };
    let remote = |name: &str| {
        refs.iter()
            .find(|r| matches!(r.kind, RefKind::RemoteBranch { .. }) && r.short_name == name)
    };
    // The local branch and its remote counterpart.
    let (local_name, remote_name) = match hint {
        Some(name) if local(name).is_some() => {
            let upstream = local(name)
                .and_then(|r| r.upstream.as_deref())
                .and_then(|u| u.strip_prefix("refs/remotes/"))
                .map(str::to_owned);
            (Some(name.to_owned()), upstream)
        }
        Some(name) if remote(name).is_some() => {
            let local_name = remote(name)
                .and_then(|r| r.remote_branch_name())
                .filter(|l| local(l).is_some())
                .map(str::to_owned);
            (local_name, Some(name.to_owned()))
        }
        _ => (default.local.clone(), default.remote.clone()),
    };
    match (local_name, remote_name.filter(|r| remote(r).is_some())) {
        (Some(l), Some(r)) => {
            let behind_only = local(&l)
                .is_some_and(|b| b.tracking.ahead == 0 && b.tracking.behind > 0)
                && local(&l).and_then(|b| b.upstream.as_deref())
                    == Some(format!("refs/remotes/{r}").as_str());
            let onto = if behind_only { r } else { l.clone() };
            Some((l, onto))
        }
        (Some(l), None) => Some((l.clone(), l)),
        (None, Some(r)) => Some((r.clone(), r)),
        (None, None) => None,
    }
}

/// How Push stack sends a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushAction {
    /// Its remote branch is behind it: a plain push.
    Push,
    /// It has no remote branch (never pushed, or the remote branch was
    /// deleted): pushed with its upstream set.
    Publish,
    /// You rewrote commits you had pushed: force pushed, refused unless the
    /// remote branch is still at `expected` (where the last fetch saw it).
    Force { expected: String },
}

/// Why Push stack leaves a branch out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushSkipReason {
    /// Its remote branch has it all.
    UpToDate,
    /// Merged into the base: nothing to send, and publishing it would bring
    /// back a remote branch deleted after the merge.
    Merged(MergeKind),
    /// Its remote branch has commits it lacks and it has none to send: pull.
    Behind,
    /// Its remote branch has commits that are not yours, or that it never
    /// had: pull first (never force pushed).
    Diverged,
    /// A worktree is in the middle of this operation on it (the branch still
    /// points at its old commits).
    Operation(crate::repo::Operation),
    /// The repository has no remote.
    NoRemote,
}

impl PushSkipReason {
    /// The id GDScript maps to its text.
    pub fn id(&self) -> &'static str {
        match self {
            Self::UpToDate => "up_to_date",
            Self::Merged(_) => "merged",
            Self::Behind => "behind",
            Self::Diverged => "diverged",
            Self::Operation(_) => "operation",
            Self::NoRemote => "no_remote",
        }
    }
}

/// A branch Push stack sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackPushItem {
    pub branch: String,
    pub remote: String,
    /// Its name on the remote.
    pub remote_branch: String,
    pub action: PushAction,
    /// Commits its remote branch lacks (all of its commits above the base
    /// when it is published).
    pub commits: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackPushSkip {
    pub branch: String,
    pub reason: PushSkipReason,
}

/// What Push stack would do for every branch of a stack, bottom up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackPushPlan {
    /// The branch it was asked for.
    pub branch: String,
    pub items: Vec<StackPushItem>,
    pub skipped: Vec<StackPushSkip>,
}

impl StackPushPlan {
    /// The force pushes: the confirmation lists them (none: no question).
    pub fn force_list(&self) -> Vec<&StackPushItem> {
        self.items
            .iter()
            .filter(|i| matches!(i.action, PushAction::Force { .. }))
            .collect()
    }

    pub fn needs_confirmation(&self) -> bool {
        !self.force_list().is_empty()
    }
}

/// What Push stack did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackPushResult {
    pub pushed: Vec<StackPushItem>,
    pub skipped: Vec<StackPushSkip>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_creation_rename_and_checkout_subjects() {
        assert_eq!(created_from("branch: Created from feat-a"), Some("feat-a"));
        assert_eq!(
            created_from("branch: Created from refs/heads/fé/ü"),
            Some("refs/heads/fé/ü")
        );
        assert_eq!(created_from("commit: x"), None);
        assert_eq!(
            renamed("branch: renamed refs/heads/a to refs/heads/b/c"),
            Some(("a".to_owned(), "b/c".to_owned()))
        );
        assert_eq!(
            moved("checkout: moving from feat-a to feat-b"),
            Some(("feat-a", "feat-b"))
        );
    }

    #[test]
    fn parses_reflog_lines() {
        let line = "0000000000000000000000000000000000000000 \
2861b50d22726a39c7f4f705f404e0194323c1e1 A B <a@b> 1796514822 +0100\tbranch: Created from HEAD\n";
        let parsed = parse_reflog_line(line).unwrap();
        assert_eq!(parsed.oid, "2861b50d22726a39c7f4f705f404e0194323c1e1");
        assert_eq!(parsed.time, 1_796_514_822);
        assert_eq!(parsed.subject, "branch: Created from HEAD");
        assert_eq!(parse_reflog_line("no tab here"), None);
    }

    #[test]
    fn parses_link_config() {
        let out = b"branch.feat-b.gitbelloparent\nfeat-a\0branch.feat-b.gitbelloparenttip\nabc\0\
branch.f\xc3\xa9/\xc3\xbc.gitbelloparent\n\0branch.x.y.gitbelloparent\nfeat-a\0";
        let links = parse_links(out);
        assert_eq!(links.len(), 3);
        assert_eq!(links[0].branch, "feat-b");
        assert_eq!(links[0].parent.as_deref(), Some("feat-a"));
        assert_eq!(links[0].tip.as_deref(), Some("abc"));
        assert_eq!(links[1].branch, "fé/ü");
        assert_eq!(links[1].parent.as_deref(), Some(""));
        assert_eq!(links[2].branch, "x.y");
    }
}
