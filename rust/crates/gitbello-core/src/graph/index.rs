//! Compact, append-only index of the commit graph (ARCHITECTURE §3.9).
//!
//! Rows are stored column-wise in flat vectors. Lane layouts are not stored per
//! row: the lane state is checkpointed every [`CHECKPOINT_INTERVAL`] rows and a
//! requested slice is replayed from the nearest checkpoint.

use std::collections::HashMap;
use std::mem::size_of;

use super::lanes::{LaneState, NodeId, RowLayout};
use super::log::{LogParseError, LogRecord};

/// Rows between lane-state checkpoints. A slice query replays at most this many
/// extra rows.
pub const CHECKPOINT_INTERVAL: usize = 256;

const NO_ROW: u32 = u32::MAX;

/// Raw object id bytes (20 for SHA-1, 32 for SHA-256).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Oid {
    len: u8,
    bytes: [u8; 32],
}

impl Oid {
    pub(crate) fn from_hex(hex: &str) -> Result<Self, LogParseError> {
        let bad = || LogParseError::BadObjectId(hex.to_owned());
        let len = hex.len() / 2;
        if !hex.len().is_multiple_of(2) || !(len == 20 || len == 32) {
            return Err(bad());
        }
        let mut bytes = [0u8; 32];
        let (pairs, _) = hex.as_bytes().as_chunks::<2>();
        for (i, [hi, lo]) in pairs.iter().enumerate() {
            let hi = hex_digit(*hi).ok_or_else(bad)?;
            let lo = hex_digit(*lo).ok_or_else(bad)?;
            bytes[i] = (hi << 4) | lo;
        }
        Ok(Self {
            len: len as u8,
            bytes,
        })
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

fn hex_digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// One commit, borrowed from the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRow<'a> {
    pub row: usize,
    pub hash: &'a [u8],
    pub author_name: &'a str,
    pub author_email: &'a str,
    pub author_time: i64,
    pub subject: &'a str,
    /// `Co-authored-by` identities (name, email), without the author.
    pub coauthors: Vec<(&'a str, &'a str)>,
    /// Rows of the parents that are loaded (missing ones are not loaded yet or
    /// lie outside a shallow clone).
    pub parent_rows: Vec<usize>,
    /// How many parents the commit has, loaded or not (2+ for a merge).
    pub parent_count: usize,
}

impl CommitRow<'_> {
    pub fn hash_hex(&self) -> String {
        to_hex(self.hash)
    }

    pub fn short_hash(&self) -> String {
        let mut hex = self.hash_hex();
        hex.truncate(SHORT_HASH_LEN);
        hex
    }
}

/// Characters in a short commit hash, wherever one is shown. Keep it equal to
/// `ShortHash.LENGTH` in `godot/ui/short_hash/short_hash.gd`.
pub const SHORT_HASH_LEN: usize = 7;

pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0xf)]));
    }
    out
}

/// Heap usage, split as in the ARCHITECTURE §3.9 memory target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndexMemory {
    /// Commit table, parents, checkpoints and build state.
    pub index_bytes: usize,
    /// Subjects and interned author identities.
    pub string_bytes: usize,
}

#[derive(Debug, Default)]
pub struct GraphIndex {
    hash_len: usize,
    /// `hash_len` bytes per row.
    hashes: Vec<u8>,
    /// Node id of each row.
    row_node: Vec<NodeId>,
    /// Row of each node id, or `NO_ROW` until the commit is loaded.
    node_row: Vec<u32>,
    /// `parent_start[row]..parent_start[row + 1]` indexes `parents`.
    parent_start: Vec<u32>,
    parents: Vec<NodeId>,
    /// Per entry of `parents`: the edge skips commits left out of a filtered
    /// history ([`GraphIndex::subset`]). Empty for a full history.
    gaps: Vec<bool>,
    author: Vec<u32>,
    author_time: Vec<i64>,
    /// `subject_start[row]..subject_start[row + 1]` indexes `subjects`.
    subject_start: Vec<u32>,
    subjects: String,
    identities: Interner,
    /// Rows that have co-authors, ascending (most have none, so this is sparse).
    coauthor_rows: Vec<u32>,
    /// `coauthor_start[i]..coauthor_start[i + 1]` indexes `coauthor_ids` for
    /// `coauthor_rows[i]`.
    coauthor_start: Vec<u32>,
    coauthor_ids: Vec<u32>,

    /// Hashes seen as parents whose commit has not been loaded yet. In topological
    /// order a commit never appears after its own row, so this is only the frontier.
    pending: HashMap<Oid, NodeId>,
    lanes: LaneState,
    /// `checkpoints[i]` is the lane state before row `i * CHECKPOINT_INTERVAL`.
    checkpoints: Vec<LaneState>,
    max_width: usize,
}

impl GraphIndex {
    pub fn new() -> Self {
        Self {
            parent_start: vec![0],
            subject_start: vec![0],
            coauthor_start: vec![0],
            ..Self::default()
        }
    }

    pub fn row_count(&self) -> usize {
        self.row_node.len()
    }

    pub fn is_empty(&self) -> bool {
        self.row_node.is_empty()
    }

    /// Widest the lane set has been, in columns.
    pub fn max_width(&self) -> usize {
        self.max_width
    }

    /// Appends the next commit in topological order.
    pub fn push(&mut self, record: &LogRecord<'_>) -> Result<(), LogParseError> {
        let oid = Oid::from_hex(record.hash)?;
        self.check_hash_len(&oid)?;
        let mut parent_oids = Vec::with_capacity(2);
        for hex in record.parent_hashes() {
            let parent = Oid::from_hex(hex)?;
            self.check_hash_len(&parent)?;
            parent_oids.push(parent);
        }
        self.push_parts(
            oid,
            &parent_oids,
            (&record.author_name, &record.author_email),
            record.author_time,
            &record.subject,
            &record.coauthor_identities(),
        );
        Ok(())
    }

    /// Appends every row of `other` after the rows here, in its order: an
    /// index of newer commits followed by an older load (none of whose
    /// commits can have a newer commit as parent).
    pub fn extend_from(&mut self, other: &GraphIndex) -> Result<(), LogParseError> {
        let unresolved: HashMap<NodeId, Oid> = other
            .pending
            .iter()
            .map(|(oid, node)| (*node, *oid))
            .collect();
        let oid_of = |bytes: &[u8]| {
            let mut oid = Oid {
                len: bytes.len() as u8,
                bytes: [0u8; 32],
            };
            oid.bytes[..bytes.len()].copy_from_slice(bytes);
            oid
        };
        let mut parents = Vec::with_capacity(2);
        for row in 0..other.row_count() {
            let oid = oid_of(other.hash(row));
            self.check_hash_len(&oid)?;
            parents.clear();
            for &node in other.parent_nodes(row) {
                match other.node_row[node as usize] {
                    NO_ROW => parents.extend(unresolved.get(&node).copied()),
                    r => parents.push(oid_of(other.hash(r as usize))),
                }
            }
            let coauthors: Vec<(&str, &str)> = other
                .coauthor_ids(row)
                .iter()
                .map(|&id| other.identities.get(id))
                .collect();
            self.push_parts(
                oid,
                &parents,
                other.identities.get(other.author[row]),
                other.author_time[row],
                other.subject(row),
                &coauthors,
            );
        }
        Ok(())
    }

    fn push_parts(
        &mut self,
        oid: Oid,
        parent_oids: &[Oid],
        (author_name, author_email): (&str, &str),
        author_time: i64,
        subject: &str,
        coauthors: &[(&str, &str)],
    ) {
        let row = self.row_node.len();
        if row.is_multiple_of(CHECKPOINT_INTERVAL) {
            self.checkpoints.push(self.lanes.clone());
        }

        let node = match self.pending.remove(&oid) {
            Some(node) => node,
            None => self.new_node(),
        };
        self.node_row[node as usize] = u32::try_from(row).unwrap_or(NO_ROW);
        let first_parent = self.parents.len();
        for parent in parent_oids {
            let id = match self.pending.get(parent) {
                Some(&id) => id,
                None => {
                    let id = self.new_node();
                    self.pending.insert(*parent, id);
                    id
                }
            };
            self.parents.push(id);
        }

        self.hashes.extend_from_slice(oid.as_bytes());
        self.row_node.push(node);
        self.parent_start.push(offset(self.parents.len()));
        self.author
            .push(self.identities.intern(author_name, author_email));
        self.author_time.push(author_time);
        self.subjects.push_str(subject);
        self.subject_start.push(offset(self.subjects.len()));
        if !coauthors.is_empty() {
            for &(name, email) in coauthors {
                let id = self.identities.intern(name, email);
                self.coauthor_ids.push(id);
            }
            self.coauthor_rows.push(offset(row));
            self.coauthor_start.push(offset(self.coauthor_ids.len()));
        }

        self.lanes
            .step(node, &self.parents[first_parent..], &[], None);
        self.max_width = self.max_width.max(self.lanes.width());
    }

    pub fn commit(&self, row: usize) -> Option<CommitRow<'_>> {
        if row >= self.row_count() {
            return None;
        }
        let (author_name, author_email) = self.identities.get(self.author[row]);
        Some(CommitRow {
            row,
            hash: self.hash(row),
            author_name,
            author_email,
            author_time: self.author_time[row],
            subject: self.subject(row),
            coauthors: self
                .coauthor_ids(row)
                .iter()
                .map(|&id| self.identities.get(id))
                .collect(),
            parent_count: self.parent_nodes(row).len(),
            parent_rows: self
                .parent_nodes(row)
                .iter()
                .filter_map(|&node| match self.node_row[node as usize] {
                    NO_ROW => None,
                    r => Some(r as usize),
                })
                .collect(),
        })
    }

    pub fn row_for_oid(&self, hex: &str) -> Option<usize> {
        let oid = Oid::from_hex(hex).ok()?;
        if self.hash_len != usize::from(oid.len) {
            return None;
        }
        self.hashes
            .chunks_exact(self.hash_len)
            .position(|hash| hash == oid.as_bytes())
    }

    /// Object id bytes of `row` (which must be loaded).
    pub fn hash(&self, row: usize) -> &[u8] {
        &self.hashes[row * self.hash_len..(row + 1) * self.hash_len]
    }

    /// Object id of `row` (which must be loaded), as a key.
    pub(crate) fn oid(&self, row: usize) -> Oid {
        let hash = self.hash(row);
        let mut bytes = [0u8; 32];
        bytes[..hash.len()].copy_from_slice(hash);
        Oid {
            len: hash.len() as u8,
            bytes,
        }
    }

    /// Subject of `row` (which must be loaded).
    pub fn subject(&self, row: usize) -> &str {
        &self.subjects[self.subject_start[row] as usize..self.subject_start[row + 1] as usize]
    }

    /// Author identity of `row` (which must be loaded), for [`GraphIndex::identity`].
    pub fn author_id(&self, row: usize) -> u32 {
        self.author[row]
    }

    /// Co-author identities of `row`, for [`GraphIndex::identity`].
    pub fn coauthor_ids(&self, row: usize) -> &[u32] {
        let Ok(row) = u32::try_from(row) else {
            return &[];
        };
        match self.coauthor_rows.binary_search(&row) {
            Ok(i) => {
                &self.coauthor_ids
                    [self.coauthor_start[i] as usize..self.coauthor_start[i + 1] as usize]
            }
            Err(_) => &[],
        }
    }

    /// Name and email of an author identity.
    pub fn identity(&self, id: u32) -> (&str, &str) {
        self.identities.get(id)
    }

    /// Author time of `row` (which must be loaded), Unix seconds.
    pub fn author_time(&self, row: usize) -> i64 {
        self.author_time[row]
    }

    /// Per identity: the loaded commits it authored or co-authored.
    pub fn identity_commit_counts(&self) -> Vec<u32> {
        let mut counts = vec![0u32; self.identities.entries.len()];
        let mut bump = |id: u32| {
            if let Some(count) = counts.get_mut(id as usize) {
                *count += 1;
            }
        };
        for &id in &self.author {
            bump(id);
        }
        for &id in &self.coauthor_ids {
            bump(id);
        }
        counts
    }

    /// Lane layouts for `start..start + count`, clamped to the loaded rows.
    pub fn layouts(&self, start: usize, count: usize) -> Vec<RowLayout> {
        let end = start.saturating_add(count).min(self.row_count());
        if start >= end {
            return Vec::new();
        }
        let checkpoint = start / CHECKPOINT_INTERVAL;
        let mut state = self.checkpoints[checkpoint].clone();
        for row in checkpoint * CHECKPOINT_INTERVAL..start {
            state.step(
                self.row_node[row],
                self.parent_nodes(row),
                self.parent_gaps(row),
                None,
            );
        }
        (start..end)
            .map(|row| {
                let mut layout = RowLayout::default();
                state.step(
                    self.row_node[row],
                    self.parent_nodes(row),
                    self.parent_gaps(row),
                    Some(&mut layout),
                );
                layout
            })
            .collect()
    }

    /// Rows of `row`'s loaded parents, in parent order (parents not loaded
    /// are left out).
    pub(crate) fn parent_rows(&self, row: usize) -> impl Iterator<Item = usize> + '_ {
        self.parent_nodes(row)
            .iter()
            .filter_map(|&node| match self.node_row[node as usize] {
                NO_ROW => None,
                r => Some(r as usize),
            })
    }

    /// An index of rows `keep` (ascending) of this one, in the same order,
    /// for a filtered history: `parents[i]` lists the parents of row
    /// `keep[i]` as positions in `keep`, each with whether its edge skips
    /// rows left out. Identities keep their ids.
    pub(crate) fn subset(&self, keep: &[u32], parents: &[Vec<(u32, bool)>]) -> GraphIndex {
        let mut out = GraphIndex {
            hash_len: self.hash_len,
            identities: self.identities.clone(),
            ..GraphIndex::new()
        };
        out.node_row = (0..offset(keep.len())).collect();
        for (i, (&row, edges)) in keep.iter().zip(parents).enumerate() {
            let row = row as usize;
            if i.is_multiple_of(CHECKPOINT_INTERVAL) {
                out.checkpoints.push(out.lanes.clone());
            }
            let first_parent = out.parents.len();
            for &(parent, gap) in edges {
                out.parents.push(parent);
                out.gaps.push(gap);
            }
            out.hashes.extend_from_slice(self.hash(row));
            out.row_node.push(offset(i));
            out.parent_start.push(offset(out.parents.len()));
            out.author.push(self.author[row]);
            out.author_time.push(self.author_time[row]);
            out.subjects.push_str(self.subject(row));
            out.subject_start.push(offset(out.subjects.len()));
            let coauthors = self.coauthor_ids(row);
            if !coauthors.is_empty() {
                out.coauthor_ids.extend_from_slice(coauthors);
                out.coauthor_rows.push(offset(i));
                out.coauthor_start.push(offset(out.coauthor_ids.len()));
            }
            out.lanes.step(
                offset(i),
                &out.parents[first_parent..],
                &out.gaps[first_parent..],
                None,
            );
            out.max_width = out.max_width.max(out.lanes.width());
        }
        out.shrink_to_fit();
        out
    }

    pub fn memory(&self) -> IndexMemory {
        let vec_bytes = |len: usize, elem: usize| len * elem;
        let checkpoints: usize = self
            .checkpoints
            .iter()
            .map(|state| size_of::<LaneState>() + state.heap_bytes())
            .sum();
        let index_bytes = self.hashes.capacity()
            + vec_bytes(self.row_node.capacity(), size_of::<NodeId>())
            + vec_bytes(self.node_row.capacity(), size_of::<u32>())
            + vec_bytes(self.parent_start.capacity(), size_of::<u32>())
            + vec_bytes(self.parents.capacity(), size_of::<NodeId>())
            + self.gaps.capacity()
            + vec_bytes(self.author.capacity(), size_of::<u32>())
            + vec_bytes(self.author_time.capacity(), size_of::<i64>())
            + vec_bytes(self.subject_start.capacity(), size_of::<u32>())
            + vec_bytes(
                self.coauthor_rows.capacity()
                    + self.coauthor_start.capacity()
                    + self.coauthor_ids.capacity(),
                size_of::<u32>(),
            )
            // hashbrown: one control byte plus the entry per bucket.
            + self.pending.capacity() * (size_of::<(Oid, NodeId)>() + 1)
            + checkpoints;
        IndexMemory {
            index_bytes,
            string_bytes: self.subjects.capacity() + self.identities.heap_bytes(),
        }
    }

    /// Releases spare capacity once loading is complete.
    pub fn shrink_to_fit(&mut self) {
        self.hashes.shrink_to_fit();
        self.row_node.shrink_to_fit();
        self.node_row.shrink_to_fit();
        self.parent_start.shrink_to_fit();
        self.parents.shrink_to_fit();
        self.gaps.shrink_to_fit();
        self.author.shrink_to_fit();
        self.author_time.shrink_to_fit();
        self.subject_start.shrink_to_fit();
        self.subjects.shrink_to_fit();
        self.coauthor_rows.shrink_to_fit();
        self.coauthor_start.shrink_to_fit();
        self.coauthor_ids.shrink_to_fit();
        self.pending.shrink_to_fit();
        self.checkpoints.shrink_to_fit();
    }

    fn parent_nodes(&self, row: usize) -> &[NodeId] {
        &self.parents[self.parent_start[row] as usize..self.parent_start[row + 1] as usize]
    }

    /// How many parents `row` has, loaded or not.
    pub(crate) fn parent_count(&self, row: usize) -> usize {
        self.parent_nodes(row).len()
    }

    /// Which of `row`'s parent edges are gaps; empty for a full history.
    pub(crate) fn parent_gaps(&self, row: usize) -> &[bool] {
        if self.gaps.is_empty() {
            return &[];
        }
        &self.gaps[self.parent_start[row] as usize..self.parent_start[row + 1] as usize]
    }

    fn new_node(&mut self) -> NodeId {
        let id = NodeId::try_from(self.node_row.len()).unwrap_or(NodeId::MAX);
        self.node_row.push(NO_ROW);
        id
    }

    fn check_hash_len(&mut self, oid: &Oid) -> Result<(), LogParseError> {
        let len = usize::from(oid.len);
        if self.hash_len == 0 {
            self.hash_len = len;
        }
        if self.hash_len == len {
            Ok(())
        } else {
            Err(LogParseError::MixedHashLength {
                expected: self.hash_len,
                found: len,
            })
        }
    }
}

fn offset(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// Interned `(name, email)` pairs, keyed as `name  email`.
#[derive(Debug, Default, Clone)]
struct Interner {
    ids: HashMap<Box<str>, u32>,
    /// Key and the byte length of the name part.
    entries: Vec<(Box<str>, usize)>,
    scratch: String,
}

impl Interner {
    fn intern(&mut self, name: &str, email: &str) -> u32 {
        self.scratch.clear();
        self.scratch.push_str(name);
        self.scratch.push('');
        self.scratch.push_str(email);
        if let Some(&id) = self.ids.get(self.scratch.as_str()) {
            return id;
        }
        let id = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let key: Box<str> = self.scratch.as_str().into();
        self.entries.push((key.clone(), name.len()));
        self.ids.insert(key, id);
        id
    }

    fn get(&self, id: u32) -> (&str, &str) {
        self.entries
            .get(id as usize)
            .map_or(("", ""), |(key, name_len)| {
                (&key[..*name_len], &key[*name_len + 1..])
            })
    }

    fn heap_bytes(&self) -> usize {
        let strings: usize = self.entries.iter().map(|(key, _)| key.len()).sum();
        // Keys are stored twice (map and entries).
        2 * strings
            + self.scratch.capacity()
            + self.entries.capacity() * size_of::<(Box<str>, usize)>()
            + self.ids.capacity() * (size_of::<(Box<str>, u32)>() + 1)
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;

    fn hex_id(i: usize) -> String {
        format!("{i:040x}")
    }

    /// Deterministic DAG with several branches and merges, returned children
    /// first (a valid topological order).
    fn synthetic_history(commits: usize) -> Vec<(String, Vec<String>)> {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut rand = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut heads: Vec<usize> = Vec::new();
        let mut created = Vec::with_capacity(commits);
        for i in 0..commits {
            let mut parents = Vec::new();
            if !heads.is_empty() {
                let branch = rand(heads.len());
                parents.push(heads[branch]);
                if heads.len() > 1 && rand(5) == 0 {
                    let other = (branch + 1 + rand(heads.len() - 1)) % heads.len();
                    parents.push(heads[other]);
                }
                if rand(6) == 0 {
                    heads.push(i);
                } else {
                    heads[branch] = i;
                }
                if let Some(merged) = parents
                    .get(1)
                    .and_then(|p| heads.iter().position(|h| h == p))
                {
                    heads.swap_remove(merged);
                }
            } else {
                heads.push(i);
            }
            created.push((hex_id(i), parents.iter().map(|&p| hex_id(p)).collect()));
        }
        created.reverse();
        created
    }

    fn build(history: &[(String, Vec<String>)]) -> GraphIndex {
        let mut index = GraphIndex::new();
        for (i, (hash, parents)) in history.iter().enumerate() {
            let parents = parents.join(" ");
            let record = LogRecord {
                hash,
                parents: &parents,
                author_name: Cow::Owned(format!("Author {}", i % 7)),
                author_email: Cow::Borrowed("a@example.com"),
                author_time: 1_700_000_000 - i as i64,
                subject: Cow::Owned(format!("commit {i}")),
                coauthors: Cow::Borrowed(""),
            };
            index.push(&record).unwrap();
        }
        index
    }

    #[test]
    fn slices_match_a_full_layout_from_any_start() {
        let history = synthetic_history(3 * CHECKPOINT_INTERVAL + 41);
        let index = build(&history);
        let full = index.layouts(0, index.row_count());
        assert_eq!(full.len(), history.len());
        for start in (0..index.row_count()).step_by(37) {
            for count in [1, 13, 50, CHECKPOINT_INTERVAL + 3] {
                let slice = index.layouts(start, count);
                let end = (start + count).min(full.len());
                assert_eq!(slice, full[start..end], "start {start} count {count}");
            }
        }
        assert!(index.layouts(index.row_count(), 10).is_empty());
        assert!(index.max_width() > 1, "fixture should branch");
    }

    #[test]
    fn commit_rows_resolve_parents_and_strings() {
        let history = synthetic_history(500);
        let index = build(&history);
        for (row, (hash, parents)) in history.iter().enumerate() {
            let commit = index.commit(row).unwrap();
            assert_eq!(&commit.hash_hex(), hash);
            assert_eq!(commit.subject, format!("commit {row}"));
            assert_eq!(commit.author_name, format!("Author {}", row % 7));
            assert_eq!(commit.author_email, "a@example.com");
            let expected: Vec<usize> = parents
                .iter()
                .map(|p| history.iter().position(|(h, _)| h == p).unwrap())
                .collect();
            assert_eq!(commit.parent_rows, expected);
        }
        assert!(index.commit(500).is_none());
    }

    #[test]
    fn every_row_has_a_dot_inside_its_segments() {
        let index = build(&synthetic_history(800));
        for (row, layout) in index.layouts(0, 800).iter().enumerate() {
            let touches = layout.segments.iter().any(|s| {
                (s.kind != super::super::lanes::SegmentKind::Pass)
                    && (s.from == layout.column || s.to == layout.column)
            });
            let is_lone_root = layout.segments.is_empty();
            assert!(touches || is_lone_root, "row {row}: {layout:?}");
        }
    }

    #[test]
    fn coauthors_are_kept_only_for_the_rows_that_have_them() {
        let mut index = GraphIndex::new();
        let hashes: Vec<String> = (0..4).map(|i| format!("{i:0>40}")).collect();
        let trailers = [
            "",
            "Ada <ada@example.com>\x1eBob <bob@example.com>",
            "",
            "Ada Again <ADA@example.com>\x1eMe <me@example.com>",
        ];
        for (hash, coauthors) in hashes.iter().zip(trailers) {
            index
                .push(&LogRecord {
                    hash,
                    parents: "",
                    author_name: Cow::Borrowed("Me"),
                    author_email: Cow::Borrowed("me@example.com"),
                    author_time: 0,
                    subject: Cow::Borrowed("s"),
                    coauthors: Cow::Borrowed(coauthors),
                })
                .unwrap();
        }
        assert!(index.commit(0).unwrap().coauthors.is_empty());
        assert_eq!(
            index.commit(1).unwrap().coauthors,
            vec![("Ada", "ada@example.com"), ("Bob", "bob@example.com")]
        );
        assert!(index.coauthor_ids(2).is_empty());
        // The author is left out; another spelling of an identity is its own.
        assert_eq!(
            index.commit(3).unwrap().coauthors,
            vec![("Ada Again", "ADA@example.com")]
        );
        assert!(index.coauthor_ids(99).is_empty());
    }

    #[test]
    fn index_stays_under_the_memory_target() {
        let mut index = build(&synthetic_history(20_000));
        index.shrink_to_fit();
        let memory = index.memory();
        let per_commit = memory.index_bytes as f64 / index.row_count() as f64;
        assert!(per_commit < 150.0, "{per_commit:.1} bytes per commit");
    }

    #[test]
    fn rejects_bad_and_mixed_hashes() {
        let mut index = GraphIndex::new();
        let record = |hash: &'static str| LogRecord {
            hash,
            parents: "",
            author_name: Cow::Borrowed("n"),
            author_email: Cow::Borrowed("e"),
            author_time: 0,
            subject: Cow::Borrowed("s"),
            coauthors: Cow::Borrowed(""),
        };
        assert!(matches!(
            index.push(&record("xyz")),
            Err(LogParseError::BadObjectId(_))
        ));
        index.push(&record("aa".repeat(20).leak())).unwrap();
        assert_eq!(
            index.push(&record("bb".repeat(32).leak())),
            Err(LogParseError::MixedHashLength {
                expected: 20,
                found: 32
            })
        );
    }
}
