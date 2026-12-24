//! Which branches have the commits of All branches that HEAD lacks
//! ([`OutsideHead`]), for the icon History puts on them.
//!
//! A read job finds them once the graph has loaded, and again whenever the
//! graph, the refs or HEAD change. What an older one found serves until the
//! new one lands (reported as [`RuntimeEvent::HeadInfoChanged`]).

use std::sync::{Arc, Mutex, PoisonError};

use super::*;
use crate::graph::{GraphReader, HistoryScope, OutsideHead};

/// Label of the job that finds them.
pub const OUTSIDE_HEAD_JOB_LABEL: &str = "find other branches' commits";

/// What one job leaves: nothing when its graph does not list HEAD (a reload
/// that has it is on its way).
type Found = Arc<Mutex<Option<Option<OutsideHead>>>>;

#[derive(Debug, Default)]
pub(super) struct OutsideHeadState {
    found: Option<OutsideHead>,
    /// What the last job started read.
    read: Option<Inputs>,
    /// A job running: where it leaves its result.
    finding: Option<Found>,
    /// Bumped when the refs change.
    refs_version: u64,
}

#[derive(Debug)]
struct Inputs {
    graph: GraphReader,
    head: String,
    refs_version: u64,
}

impl OutsideHeadState {
    pub(super) fn refs_changed(&mut self) {
        self.refs_version += 1;
    }
}

impl RepoState {
    /// The branches that have commit `oid`, which HEAD lacks, or the tags
    /// when no branch has it ([`OutsideHead::labels`]); empty for HEAD's own
    /// commits and until the graph of all branches has loaded.
    pub fn branches_outside_head(&self, oid: &str) -> &[RefLabel] {
        self.outside_head
            .found
            .as_ref()
            .map_or(&[], |found| found.labels(oid))
    }
}

impl Runtime {
    /// Starts and lands the jobs as the graphs, refs and HEADs change.
    pub(super) fn advance_outside_heads(&mut self, out: &mut Vec<RuntimeEvent>) {
        for state in self.repos.values_mut() {
            if let Some(slot) = &state.outside_head.finding {
                let landed = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
                let Some(landed) = landed else {
                    continue;
                };
                state.outside_head.finding = None;
                if let Some(found) = landed {
                    state.outside_head.found = Some(found);
                    out.push(RuntimeEvent::HeadInfoChanged {
                        repo: state.key.clone(),
                    });
                }
            }
            let Some(graph) = state.graph.as_ref() else {
                continue;
            };
            if graph.scope() != HistoryScope::AllBranches {
                state.outside_head.found = None;
                state.outside_head.read = None;
                continue;
            }
            let head = state.status.as_ref().and_then(|s| s.oid.as_deref());
            let (Some(head), Some(refs)) = (head, state.refs.as_ref()) else {
                continue;
            };
            let reader = graph.reader();
            let version = state.outside_head.refs_version;
            let known = state.outside_head.read.as_ref().is_some_and(|read| {
                read.refs_version == version && read.head == head && read.graph.same_load(&reader)
            });
            if known || !reader.is_done() {
                continue;
            }
            let slot = Found::default();
            state.outside_head.finding = Some(Arc::clone(&slot));
            state.outside_head.read = Some(Inputs {
                graph: reader.clone(),
                head: head.to_owned(),
                refs_version: version,
            });
            let (head, refs) = (head.to_owned(), refs.clone());
            self.scheduler.submit(JobSpec::read(
                state.key.clone(),
                OUTSIDE_HEAD_JOB_LABEL,
                move |_| {
                    let found = OutsideHead::find(&reader.index(), &head, &refs);
                    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
                    Ok(JobOutput::Done)
                },
            ));
        }
    }
}
