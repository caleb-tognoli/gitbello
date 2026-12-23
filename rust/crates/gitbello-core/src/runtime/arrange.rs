//! Moving and squashing commits anywhere on the current branch (dropped in
//! History, UX.md History editing): the check before it and the edit, undone
//! through the undo strip like any history edit ([`RepoState::rebase_undo`]).

use super::*;
use crate::graph::to_hex;
use crate::history_edit::{Arrange, ArrangeCheck};

pub const ARRANGE_CHECK_JOB_LABEL: &str = "check moved commits";

/// The check asked for last, per repository.
#[derive(Default)]
pub(super) struct ArrangeState {
    requested: Option<Arrange>,
    check: Option<ArrangeCheck>,
}

impl RepoState {
    /// The last [`Runtime::load_arrange_check`] when it was about `arrange`,
    /// once it arrived and while HEAD is still where it was read.
    pub fn arrange_check(&self, arrange: &Arrange) -> Option<&ArrangeCheck> {
        let check = self.arrange.check.as_ref()?;
        let list = self.rewritable()?;
        (check.arrange == *arrange && list.head == check.head).then_some(check)
    }

    /// What `arrange` would rewrite, `(commits, pushed)`, or why it cannot
    /// run. Its commits must be in HEAD.
    pub fn arrange_reach(&self, arrange: &Arrange) -> Result<(usize, usize), RewriteBlock> {
        self.rewritable_or_block()?.arrange_reach(arrange)
    }

    /// Where commits dropped in the gap above row `row` of the history go
    /// ([`Rewritable::place_in_gap`]).
    pub fn arrange_gap(&self, row: usize) -> Result<ArrangePlace, RewriteBlock> {
        let list = self.rewritable_or_block()?;
        let index = self.history_index().ok_or(RewriteBlock::Loading)?;
        let base = list.commits.last().and_then(|c| c.parent.as_deref());
        let wanted: HashMap<&str, usize> = list
            .commits
            .iter()
            .map(|c| c.oid.as_str())
            .chain(base)
            .enumerate()
            .map(|(i, oid)| (oid, i))
            .collect();
        // One pass, ending at the oldest: the rows are newest first.
        let mut rows = vec![None; wanted.len()];
        let mut left = wanted.len();
        for at in 0..index.row_count() {
            if left == 0 {
                break;
            }
            if let Some(&i) = wanted.get(to_hex(index.hash(at)).as_str()) {
                rows[i] = Some(at);
                left -= 1;
            }
        }
        let base_row = base.and_then(|_| rows.pop()).flatten();
        list.place_in_gap(row, &rows, base_row)
    }
}

impl Runtime {
    /// Works out whether `arrange` would conflict; it arrives as
    /// [`RuntimeEvent::ArrangeCheckLoaded`]. `None` when it cannot run
    /// ([`RepoState::arrange_reach`]). Label [`ARRANGE_CHECK_JOB_LABEL`].
    pub fn load_arrange_check(&mut self, key: &Path, arrange: Arrange) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        state.arrange_reach(&arrange).ok()?;
        let list = state.rewritable()?.clone();
        state.arrange.check = None;
        state.arrange.requested = Some(arrange.clone());
        Some(
            self.scheduler
                .submit(JobSpec::read(key, ARRANGE_CHECK_JOB_LABEL, move |ctx| {
                    let check = ctx.backend().arrange_check(
                        &toplevel,
                        &arrange,
                        &list,
                        ctx.cancel_token(),
                    )?;
                    Ok(JobOutput::ArrangeCheck(Box::new(check)))
                })),
        )
    }

    /// Runs `arrange` as one history edit, a squash's result with
    /// `message`; see [`Self::rewrite_history`]. Label
    /// [`EDIT_HISTORY_JOB_LABEL`].
    pub fn arrange_history(&self, key: &Path, arrange: &Arrange, message: &str) -> Option<JobId> {
        let state = self.repos.get(key)?;
        let list = state.rewritable()?;
        let plan = list.plan_arrange(arrange, message).ok()?;
        let subject = match &arrange.place {
            ArrangePlace::Into(_) => crate::changes::split_message(message).0,
            _ => list.commit(arrange.oids.first()?)?.subject.clone(),
        };
        // The commit squashed into may be among them.
        let into = matches!(arrange.place, ArrangePlace::Into(_));
        let target = arrange.place.target();
        let moved = arrange.oids.iter().filter(|o| !into || *o != target);
        let moved = moved.count();
        let done = RewriteDone {
            kind: arrange.place.kind(),
            subject,
            upstream: state.head_info.upstream_oid.clone(),
            changes: 0,
            commits: u32::try_from(moved).unwrap_or(u32::MAX),
            keep_files: false,
            oid: None,
        };
        self.submit_rewrite(key, plan, done, list.arranged_depth(arrange))
    }

    /// Handles the check's result. Returns whether `label` was it.
    pub(super) fn apply_arrange_event(
        state: &mut RepoState,
        label: &str,
        kind: &EventKind,
        repo: &Path,
        out: &mut Vec<RuntimeEvent>,
    ) -> bool {
        if label != ARRANGE_CHECK_JOB_LABEL {
            return false;
        }
        let Some(requested) = &state.arrange.requested else {
            return true;
        };
        match kind {
            EventKind::Finished(Ok(JobOutput::ArrangeCheck(check))) => {
                if check.arrange != *requested {
                    return true;
                }
                state.arrange.check = Some(check.as_ref().clone());
            }
            EventKind::Finished(Err(_)) => state.arrange.check = None,
            _ => return true,
        }
        state.arrange.requested = None;
        out.push(RuntimeEvent::ArrangeCheckLoaded {
            repo: repo.to_owned(),
        });
        true
    }
}
