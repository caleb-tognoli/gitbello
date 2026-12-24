//! The commits of All branches that HEAD lacks, with the branches that have
//! each (or the tags, for a commit no branch reaches).
//!
//! The index lists children before their parents, so one walk down it knows
//! every ref above a commit by the time it gets there. Commits share few
//! distinct sets of refs, so each set is kept once.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::index::{GraphIndex, Oid};
use crate::repo::{Ref, RefKind};
use crate::sidebar::{commit_labels, RefLabel};

/// The empty set's id.
const NONE: u32 = 0;

/// Which refs have the commits HEAD lacks; kept by hash, so it goes on
/// serving while a reload changes the rows.
#[derive(Debug)]
pub struct OutsideHead {
    /// The set (an index in `sets`) of each commit HEAD lacks.
    commits: HashMap<Oid, u32>,
    sets: Vec<RefSet>,
    refs: Vec<Ref>,
}

#[derive(Debug)]
struct RefSet {
    /// Indices in `refs`.
    members: Box<[u32]>,
    /// Its labels, made when a row first asks.
    labels: OnceLock<Vec<RefLabel>>,
}

impl OutsideHead {
    /// Walks `index` (a whole history of all branches) from `refs`; `None`
    /// when it does not list the commit `head`.
    pub fn find(index: &GraphIndex, head: &str, refs: &[Ref]) -> Option<Self> {
        let head = Oid::from_hex(head).ok()?;
        let refs: Vec<Ref> = refs.iter().filter(|r| is_shown(r)).cloned().collect();
        let mut tips: HashMap<Oid, (Vec<u32>, Vec<u32>)> = HashMap::new();
        for (i, r) in (0u32..).zip(&refs) {
            if let Ok(oid) = Oid::from_hex(r.commit()) {
                let (branches, tags) = tips.entry(oid).or_default();
                let group = if r.kind == RefKind::Tag {
                    tags
                } else {
                    branches
                };
                group.push(i);
            }
        }

        let rows = index.row_count();
        let mut in_head = vec![false; rows];
        let mut branches = vec![NONE; rows];
        let mut tags = vec![NONE; rows];
        let mut sets = Sets::new();
        let mut commits = HashMap::new();
        let mut found_head = false;
        for row in 0..rows {
            let oid = index.oid(row);
            if oid == head {
                in_head[row] = true;
                found_head = true;
            }
            if in_head[row] {
                for parent in index.parent_rows(row) {
                    in_head[parent] = true;
                }
                continue;
            }
            if let Some((own_branches, own_tags)) = tips.get(&oid) {
                let own = sets.intern(own_branches);
                branches[row] = sets.union(branches[row], own);
                let own = sets.intern(own_tags);
                tags[row] = sets.union(tags[row], own);
            }
            // A branch above a commit has it: only without one do tags count.
            let by_tag = branches[row] == NONE;
            let set = if by_tag { tags[row] } else { branches[row] };
            for parent in index.parent_rows(row) {
                if by_tag {
                    tags[parent] = sets.union(tags[parent], set);
                } else {
                    branches[parent] = sets.union(branches[parent], set);
                }
            }
            if set != NONE {
                commits.insert(oid, set);
            }
        }
        found_head.then(|| Self {
            commits,
            sets: sets.into_sets(),
            refs,
        })
    }

    /// The branches that have commit `oid`, as the labels of a commit are
    /// sorted (a local branch and its remote branch are one), or the tags
    /// when no branch has it. Empty for a commit HEAD has, and for one only
    /// something else reaches (another worktree's detached HEAD, a fetched
    /// `refs/pull/*`).
    pub fn labels(&self, oid: &str) -> &[RefLabel] {
        let set = Oid::from_hex(oid)
            .ok()
            .and_then(|oid| self.commits.get(&oid))
            .and_then(|&set| self.sets.get(set as usize));
        let Some(set) = set else {
            return &[];
        };
        set.labels.get_or_init(|| {
            let refs: Vec<&Ref> = set
                .members
                .iter()
                .map(|&i| &self.refs[i as usize])
                .collect();
            commit_labels(&refs)
        })
    }

    /// How many commits HEAD lacks and some branch or tag has.
    pub fn commit_count(&self) -> usize {
        self.commits.len()
    }

    /// How many distinct sets of refs they are in.
    pub fn set_count(&self) -> usize {
        self.sets.len() - 1
    }
}

/// Whether `r` is a branch, a remote branch or a tag of its own.
fn is_shown(r: &Ref) -> bool {
    r.symref_target.is_none() && !matches!(r.kind, RefKind::Stash | RefKind::Other)
}

/// Sets of ref indices, each kept once, with the unions already made.
struct Sets {
    list: Vec<Box<[u32]>>,
    ids: HashMap<Box<[u32]>, u32>,
    unions: HashMap<(u32, u32), u32>,
}

impl Sets {
    fn new() -> Self {
        Self {
            list: vec![Box::default()],
            ids: HashMap::from([(Box::default(), NONE)]),
            unions: HashMap::new(),
        }
    }

    /// The id of `members` (ascending).
    fn intern(&mut self, members: &[u32]) -> u32 {
        if let Some(&id) = self.ids.get(members) {
            return id;
        }
        let id = u32::try_from(self.list.len()).unwrap_or(NONE);
        self.list.push(members.into());
        self.ids.insert(members.into(), id);
        id
    }

    fn union(&mut self, a: u32, b: u32) -> u32 {
        if a == b || b == NONE {
            return a;
        }
        if a == NONE {
            return b;
        }
        let key = (a.min(b), a.max(b));
        if let Some(&id) = self.unions.get(&key) {
            return id;
        }
        let mut members = self.list[a as usize].to_vec();
        members.extend_from_slice(&self.list[b as usize]);
        members.sort_unstable();
        members.dedup();
        let id = self.intern(&members);
        self.unions.insert(key, id);
        id
    }

    fn into_sets(self) -> Vec<RefSet> {
        self.list
            .into_iter()
            .map(|members| RefSet {
                members,
                labels: OnceLock::new(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::graph::LogRecord;
    use crate::repo::Tracking;

    fn hash(name: &str) -> String {
        let hex: String = name.bytes().map(|b| format!("{b:02x}")).collect();
        format!("{hex:0>40}")
    }

    /// An index of `(name, parents)` commits, children first.
    fn index(commits: &[(&str, &[&str])]) -> GraphIndex {
        let mut index = GraphIndex::new();
        for (name, parents) in commits {
            let parents: Vec<String> = parents.iter().map(|p| hash(p)).collect();
            index
                .push(&LogRecord {
                    hash: &hash(name),
                    parents: &parents.join(" "),
                    author_name: Cow::Borrowed("A"),
                    author_email: Cow::Borrowed("a@example.com"),
                    author_time: 0,
                    subject: Cow::Borrowed(name),
                    coauthors: Cow::Borrowed(""),
                })
                .expect("valid record");
        }
        index
    }

    /// The ref `name` (`heads/…`, `remotes/<remote>/…`, `tags/…`) at `commit`.
    fn at(name: &str, commit: &str) -> Ref {
        let (folder, short) = name.split_once('/').expect("a folder");
        let kind = match folder {
            "heads" => RefKind::Branch,
            "remotes" => RefKind::RemoteBranch {
                remote: short.split('/').next().unwrap_or_default().to_owned(),
            },
            "tags" => RefKind::Tag,
            _ => RefKind::Other,
        };
        Ref {
            name: format!("refs/{name}"),
            kind,
            short_name: short.to_owned(),
            target: hash(commit),
            peeled: None,
            upstream: None,
            tracking: Tracking::default(),
            is_head: false,
            symref_target: None,
            worktree: None,
            committed_at: None,
            checked_out_at: None,
        }
    }

    /// What has `commit`: `name`, or `name=remote` for a local branch whose
    /// remote branch has it too.
    fn has(found: &OutsideHead, commit: &str) -> Vec<String> {
        found
            .labels(&hash(commit))
            .iter()
            .map(|l| {
                let remotes = l.remotes.iter().map(|r| format!("={r}"));
                std::iter::once(l.name.clone()).chain(remotes).collect()
            })
            .collect()
    }

    #[test]
    fn commits_head_lacks_name_every_branch_above_them() {
        // base - h (HEAD); base - a1 - a2 (feat-a), feat-b stacked on a1,
        // origin/feat-a one behind; m merges both; t only tagged; p a pull ref.
        let index = index(&[
            ("p", &["base"]),
            ("t2", &["t1"]),
            ("t1", &["base"]),
            ("m", &["a2", "b1"]),
            ("b1", &["a1"]),
            ("a2", &["a1"]),
            ("a1", &["base"]),
            ("h", &["base"]),
            ("base", &[]),
        ]);
        let mut origin_head = at("remotes/origin/HEAD", "m");
        origin_head.symref_target = Some("refs/remotes/origin/main".to_owned());
        let refs = [
            at("heads/topic", "h"),
            at("heads/feat-a", "a2"),
            at("remotes/origin/feat-a", "a1"),
            at("heads/feat-b", "b1"),
            at("remotes/origin/main", "m"),
            at("tags/v1", "t2"),
            at("tags/v0", "a1"),
            at("pull/7/head", "p"),
            origin_head,
        ];
        let found = OutsideHead::find(&index, &hash("h"), &refs).expect("HEAD is listed");
        assert_eq!(has(&found, "m"), ["origin/main"]);
        assert_eq!(has(&found, "a2"), ["feat-a", "origin/main"]);
        assert_eq!(has(&found, "b1"), ["feat-b", "origin/main"]);
        assert_eq!(
            has(&found, "a1"),
            ["feat-a=origin/feat-a", "feat-b", "origin/main"],
            "a branch and its remote branch are one; tags don't count beside branches"
        );
        assert_eq!(has(&found, "t2"), ["v1"], "only a tag has it");
        assert_eq!(has(&found, "t1"), ["v1"]);
        assert!(has(&found, "p").is_empty(), "no branch or tag");
        assert!(has(&found, "h").is_empty() && has(&found, "base").is_empty());
        assert_eq!(found.commit_count(), 6);

        // HEAD on a merge has both sides; an unlisted HEAD finds nothing.
        let found = OutsideHead::find(&index, &hash("m"), &refs).expect("HEAD is listed");
        assert!(has(&found, "a1").is_empty() && has(&found, "b1").is_empty());
        assert_eq!(has(&found, "h"), ["topic"]);
        assert!(OutsideHead::find(&index, &hash("gone"), &refs).is_none());
    }
}
