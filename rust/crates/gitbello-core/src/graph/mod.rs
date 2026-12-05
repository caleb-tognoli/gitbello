//! History graph: streamed log parsing, the compact index and lane layout.

mod filter;
mod index;
mod lanes;
mod loader;
mod log;
mod search;

pub use filter::{FilteredGraph, FRONTIER_CAP};
pub use index::{to_hex, CommitRow, GraphIndex, IndexMemory, CHECKPOINT_INTERVAL, SHORT_HASH_LEN};
pub use lanes::{Lane, LaneState, NodeId, RowLayout, Segment, SegmentKind};
pub use loader::{
    GraphLoadError, GraphLoader, GraphReader, LoadProgress, LoadState, FIRST_PAGE_ROWS,
    GRAPH_JOB_LABEL,
};
pub use log::{LogParseError, LogRecord, RecordSplitter, ALL_REFS_ARGS, LOG_ARGS};
pub(crate) use search::{contains_folded, named_commits, HashQuery, MIN_HASH_DIGITS};
pub use search::{
    CommitMatcher, CommitSearch, HistoryQuery, NamedCommits, PASS_JOB_LABEL, SEARCH_CHUNK_ROWS,
    SEARCH_JOB_LABEL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryScope {
    #[default]
    CurrentBranch,
    AllBranches,
}
