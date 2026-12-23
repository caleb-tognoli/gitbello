//! What moving or squashing commits anywhere on the branch would do
//! ([`Arrange`]), worked out before the rebase runs.

use std::path::Path;

use super::CliBackend;
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::history_edit::{Arrange, ArrangeCheck, ArrangePlace, Rewritable, RewriteStep};

impl CliBackend {
    pub(super) fn arrange_check_impl(
        &self,
        toplevel: &Path,
        arrange: &Arrange,
        list: &Rewritable,
        cancel: &CancelToken,
    ) -> Result<ArrangeCheck, GitError> {
        // The message changes nothing here.
        let plan = list
            .plan_arrange(arrange, "-")
            .map_err(|block| GitError::new("rebase", GitErrorKind::Other, block.id().to_owned()))?;
        let picks: Vec<String> = plan.steps.iter().map(|s| s.oid().to_owned()).collect();
        let onto = match &plan.base {
            Some(base) => base.clone(),
            None => self.empty_commit(toplevel, cancel)?,
        };
        // Replayed from the root, the oldest listed commit is it.
        let root = match &plan.base {
            Some(_) => None,
            None => list.commits.last().map(|c| c.oid.as_str()),
        };
        let replay = self.replay(toplevel, &onto, &picks, root, cancel)?;
        let cancels_out = matches!(arrange.place, ArrangePlace::Into(_)) && {
            let target = arrange.place.target();
            let first = picks.iter().position(|p| p == target).unwrap_or(0);
            let squashed = plan
                .steps
                .iter()
                .filter(|s| matches!(s, RewriteStep::Fixup(_) | RewriteStep::Squash { .. }))
                .count();
            let after = replay.trees.get(first + squashed + 1);
            after.is_some() && after == replay.trees.get(first)
        };
        Ok(ArrangeCheck {
            arrange: arrange.clone(),
            head: list.head.clone(),
            stop: replay.stop,
            cancels_out,
        })
    }
}
