//! A filtered history: only the commits a search matches ("only matches"),
//! each linked to its nearest shown ancestors so the graph stays connected.
//!
//! An edge that skips hidden commits is a gap ([`super::Segment::gap`]): the
//! UI draws it dotted. Each commit keeps at most [`FRONTIER_CAP`] links per
//! hidden parent, so a sparse match over many branches stays cheap, and a gap
//! to a commit its other links already reach is left out (a hidden side
//! branch that rejoins draws no extra lane).

use super::index::GraphIndex;

/// Most shown ancestors a hidden commit passes on to the commits above it.
pub const FRONTIER_CAP: usize = 4;

/// Most shown commits walked to tell whether a gap is redundant; past it the
/// gap stays.
const REACH_CAP: usize = 512;

const NONE: u32 = u32::MAX;

/// A history of some rows of a full one, laid out on its own.
#[derive(Debug, Default)]
pub struct FilteredGraph {
    index: GraphIndex,
    /// Row in the full history of each row here, ascending.
    source: Vec<u32>,
    /// Rows here whose commit has two or more parents in the full history.
    merges: Vec<bool>,
}

impl FilteredGraph {
    /// The rows `keep` (ascending; rows past `full`'s are dropped) of `full`,
    /// each linked to its nearest kept ancestors.
    pub fn build(full: &GraphIndex, keep: &[u32]) -> Self {
        let rows = full.row_count();
        let keep: Vec<u32> = keep
            .iter()
            .copied()
            .take_while(|&row| (row as usize) < rows)
            .collect();
        let Some(&first) = keep.first() else {
            return Self::default();
        };
        let first = first as usize;
        let mut position = vec![NONE; rows - first];
        for (i, &row) in keep.iter().enumerate() {
            position[row as usize - first] = u32::try_from(i).unwrap_or(NONE);
        }
        // Bottom up (parents come after their children): each row's nearest
        // kept ancestors, or the row itself when kept.
        let mut frontier = vec![[NONE; FRONTIER_CAP]; rows - first];
        for row in (first..rows).rev() {
            let at = row - first;
            if position[at] != NONE {
                frontier[at][0] = position[at];
                continue;
            }
            let mut found = [NONE; FRONTIER_CAP];
            for parent in full.parent_rows(row).filter(|&p| p > row) {
                for &kept in frontier[parent - first].iter().take_while(|&&k| k != NONE) {
                    add_unique(&mut found, kept);
                }
            }
            frontier[at] = found;
        }
        // Bottom up again, so the links below are known when a gap is
        // checked against them.
        let mut parents: Vec<Vec<(u32, bool)>> = vec![Vec::new(); keep.len()];
        for (i, &row) in keep.iter().enumerate().rev() {
            let row = row as usize;
            let mut edges: Vec<(u32, bool)> = Vec::new();
            for parent in full.parent_rows(row).filter(|&p| p > row) {
                let at = parent - first;
                if position[at] != NONE {
                    link(&mut edges, position[at], false);
                } else {
                    for &kept in frontier[at].iter().take_while(|&&k| k != NONE) {
                        link(&mut edges, kept, true);
                    }
                }
            }
            if edges.len() > 1 {
                drop_reached_gaps(&mut edges, &parents);
            }
            parents[i] = edges;
        }
        let merges = keep
            .iter()
            .map(|&row| full.parent_count(row as usize) > 1)
            .collect();
        Self {
            index: full.subset(&keep, &parents),
            source: keep,
            merges,
        }
    }

    pub fn index(&self) -> &GraphIndex {
        &self.index
    }

    pub fn row_count(&self) -> usize {
        self.source.len()
    }

    /// The full history's row of `row`.
    pub fn source_row(&self, row: usize) -> Option<usize> {
        self.source.get(row).map(|&r| r as usize)
    }

    /// The row here of the full history's row `source`, if it is shown.
    pub fn row_of_source(&self, source: usize) -> Option<usize> {
        let source = u32::try_from(source).ok()?;
        self.source.binary_search(&source).ok()
    }

    /// Whether `row`'s commit is a merge (in the full history: a merge whose
    /// other side is hidden still is one).
    pub fn is_merge(&self, row: usize) -> bool {
        self.merges.get(row).copied().unwrap_or(false)
    }
}

/// Adds `kept` to the first free slot of `found` unless it is there or full.
fn add_unique(found: &mut [u32; FRONTIER_CAP], kept: u32) {
    for slot in found.iter_mut() {
        if *slot == kept {
            return;
        }
        if *slot == NONE {
            *slot = kept;
            return;
        }
    }
}

/// Drops the gaps of `edges` to a commit another of its links reaches through
/// `parents` (the links of the rows below, by position).
fn drop_reached_gaps(edges: &mut Vec<(u32, bool)>, parents: &[Vec<(u32, bool)>]) {
    let targets: Vec<u32> = edges.iter().map(|&(p, _)| p).collect();
    edges.retain(|&(target, gap)| {
        !gap || !targets
            .iter()
            .any(|&from| from != target && reaches(parents, from, target))
    });
}

/// Whether `to` is `from` or one of its ancestors through `parents`; false
/// once [`REACH_CAP`] commits were walked.
fn reaches(parents: &[Vec<(u32, bool)>], from: u32, to: u32) -> bool {
    let mut stack = vec![from];
    let mut seen = std::collections::HashSet::new();
    while let Some(at) = stack.pop() {
        if at == to {
            return true;
        }
        // Ancestors sit below: nothing under `to` leads back up to it.
        if at > to || !seen.insert(at) || seen.len() > REACH_CAP {
            continue;
        }
        if let Some(edges) = parents.get(at as usize) {
            stack.extend(edges.iter().map(|&(p, _)| p));
        }
    }
    false
}

/// Links to `parent` once; a direct link wins over a gap to the same commit.
fn link(edges: &mut Vec<(u32, bool)>, parent: u32, gap: bool) {
    match edges.iter_mut().find(|(p, _)| *p == parent) {
        Some(edge) => edge.1 &= gap,
        None => edges.push((parent, gap)),
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::graph::{LogRecord, Segment, SegmentKind};

    /// An index of `(name, parents)` commits, children first; names become
    /// hashes and subjects.
    fn index(commits: &[(&str, &[&str])]) -> GraphIndex {
        let hash = |name: &str| format!("{:0>40}", hex(name));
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

    fn hex(name: &str) -> String {
        name.bytes().map(|b| format!("{b:02x}")).collect()
    }

    /// Each shown row's subject with its parents' subjects and gap flags.
    fn links(graph: &FilteredGraph) -> Vec<(String, Vec<(String, bool)>)> {
        let index = graph.index();
        (0..graph.row_count())
            .map(|row| {
                let commit = index.commit(row).expect("row");
                let gaps = index.parent_gaps(row);
                let parents = index
                    .parent_rows(row)
                    .enumerate()
                    .map(|(i, p)| {
                        let gap = gaps.get(i).copied().unwrap_or(false);
                        (index.subject(p).to_owned(), gap)
                    })
                    .collect();
                (commit.subject.to_owned(), parents)
            })
            .collect()
    }

    fn owned(rows: &[(&str, &[(&str, bool)])]) -> Vec<(String, Vec<(String, bool)>)> {
        rows.iter()
            .map(|(name, parents)| {
                let parents = parents.iter().map(|(p, g)| ((*p).to_owned(), *g)).collect();
                ((*name).to_owned(), parents)
            })
            .collect()
    }

    #[test]
    fn a_linear_history_links_over_hidden_commits() {
        let full = index(&[("d", &["c"]), ("c", &["b"]), ("b", &["a"]), ("a", &[])]);
        let graph = FilteredGraph::build(&full, &[0, 2, 3]);
        assert_eq!(
            links(&graph),
            owned(&[("d", &[("b", true)]), ("b", &[("a", false)]), ("a", &[])])
        );
        assert_eq!(graph.source_row(1), Some(2));
        assert_eq!(graph.row_of_source(2), Some(1));
        assert_eq!(graph.row_of_source(1), None);
    }

    #[test]
    fn a_hidden_side_branch_that_rejoins_draws_no_lane() {
        // m merges b (side, hidden) into a; both sides start from base.
        let full = index(&[
            ("m", &["a", "b"]),
            ("b", &["base"]),
            ("a", &["base"]),
            ("base", &[]),
        ]);
        let graph = FilteredGraph::build(&full, &[0, 2, 3]);
        assert_eq!(
            links(&graph),
            owned(&[
                ("m", &[("a", false)]),
                ("a", &[("base", false)]),
                ("base", &[]),
            ])
        );
        assert!(graph.is_merge(0));
        assert!(!graph.is_merge(1));
    }

    #[test]
    fn a_direct_link_wins_over_a_gap_to_the_same_commit() {
        // m's first parent is base itself, its second reaches base through x.
        let full = index(&[("m", &["base", "x"]), ("x", &["base"]), ("base", &[])]);
        let graph = FilteredGraph::build(&full, &[0, 2]);
        assert_eq!(
            links(&graph),
            owned(&[("m", &[("base", false)]), ("base", &[])])
        );
    }

    #[test]
    fn a_hidden_merge_passes_on_both_sides() {
        // top -> m (hidden) merges a and b, both shown.
        let full = index(&[
            ("top", &["m"]),
            ("m", &["a", "b"]),
            ("b", &["root"]),
            ("a", &["root"]),
            ("root", &[]),
        ]);
        let graph = FilteredGraph::build(&full, &[0, 2, 3]);
        assert_eq!(
            links(&graph),
            owned(&[("top", &[("a", true), ("b", true)]), ("b", &[]), ("a", &[])])
        );
    }

    #[test]
    fn a_gap_its_other_gap_reaches_is_left_out() {
        // top -> m (hidden) merges a (hidden, over x) and b (hidden, over
        // root); x is shown and reaches root.
        let full = index(&[
            ("top", &["m"]),
            ("m", &["a", "b"]),
            ("b", &["root"]),
            ("a", &["x"]),
            ("x", &["root"]),
            ("root", &[]),
        ]);
        let graph = FilteredGraph::build(&full, &[0, 4, 5]);
        assert_eq!(
            links(&graph),
            owned(&[
                ("top", &[("x", true)]),
                ("x", &[("root", false)]),
                ("root", &[])
            ])
        );
    }

    #[test]
    fn nothing_kept_is_an_empty_history() {
        let full = index(&[("b", &["a"]), ("a", &[])]);
        assert_eq!(FilteredGraph::build(&full, &[]).row_count(), 0);
        assert_eq!(FilteredGraph::build(&full, &[7]).row_count(), 0);
    }

    #[test]
    fn gap_edges_lay_out_as_gap_segments() {
        let full = index(&[("c", &["b"]), ("b", &["a"]), ("a", &[])]);
        let graph = FilteredGraph::build(&full, &[0, 2]);
        let layouts = graph.index().layouts(0, 2);
        let out = Segment {
            kind: SegmentKind::Out,
            from: 0,
            to: 0,
            color: 0,
            gap: true,
        };
        assert_eq!(layouts[0].segments, vec![out]);
        assert_eq!(
            layouts[1].segments,
            vec![Segment {
                kind: SegmentKind::In,
                ..out
            }]
        );
    }

    #[test]
    fn identities_and_coauthors_carry_over() {
        let full = index(&[("b", &["a"]), ("a", &[])]);
        let graph = FilteredGraph::build(&full, &[1]);
        let commit = graph.index().commit(0).expect("row");
        assert_eq!(commit.subject, "a");
        assert_eq!(commit.author_email, "a@example.com");
        assert_eq!(commit.hash, full.hash(1));
    }
}
