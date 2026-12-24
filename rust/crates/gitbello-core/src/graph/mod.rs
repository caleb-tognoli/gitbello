//! History graph: streamed log parsing, the compact index and lane layout.

mod filter;
mod index;
mod lanes;
mod loader;
mod log;
mod outside;
mod qualifiers;
mod search;

pub use filter::{FilteredGraph, FRONTIER_CAP};
pub use index::{to_hex, CommitRow, GraphIndex, IndexMemory, CHECKPOINT_INTERVAL, SHORT_HASH_LEN};
pub use lanes::{Lane, LaneState, NodeId, RowLayout, Segment, SegmentKind};
pub use loader::{
    GraphLoadError, GraphLoader, GraphReader, LoadProgress, LoadState, FIRST_PAGE_ROWS,
    GRAPH_JOB_LABEL,
};
pub use log::{LogParseError, LogRecord, RecordSplitter, ALL_REFS_ARGS, LOG_ARGS};
pub use outside::OutsideHead;
pub use qualifiers::{
    exclude_pathspec, filter_completions, split_text, split_text_keys, CompletionSource, DateSpec,
    FilterCompletion, HistoryFilter, DATE_PRESETS, FILTER_KEYS, MERGES_VALUES, PATH_KEYS,
};
pub(crate) use search::{contains_folded, named_commits, HashQuery};
pub use search::{
    CommitMatcher, CommitSearch, FilterMatcher, HistoryQuery, NamedCommits, PASS_JOB_LABEL,
    SEARCH_CHUNK_ROWS, SEARCH_JOB_LABEL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryScope {
    #[default]
    CurrentBranch,
    AllBranches,
}
