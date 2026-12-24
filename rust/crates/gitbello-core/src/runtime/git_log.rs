//! The Git log tab (docs/GIT_LOG.md): which jobs are actions, the saved
//! log's file, and the rows shown under the tab's filter.

use super::amend::AMEND_JOB_LABEL;
use super::*;
use crate::action_log::{ActionLog, Filter, Row, RowKind, Run, Timeline};
use crate::jobs::JobAccess;

/// Reads the actions and failures earlier runs of the app saved.
pub const GIT_LOG_JOB_LABEL: &str = "read git log";

/// Write jobs gitbello starts by itself.
const AUTOMATIC_WRITES: &[&str] = &[
    AMEND_JOB_LABEL,
    MOVE_SHELVES_JOB_LABEL,
    RECORD_STACK_LINKS_JOB_LABEL,
    REPAIR_WORKTREES_JOB_LABEL,
    MARK_RESOLVED_JOB_LABEL,
    FORGET_SHELF_UNDO_JOB_LABEL,
    SEND_COPY_JOB_LABEL,
];

/// Read jobs the user asked for by name: they change the refs a fetch
/// updates or write files outside the repository.
const ACTION_READS: &[&str] = &[
    FETCH_JOB_LABEL,
    crate::ops::WORKTREE_SETUP_JOB_LABEL,
    crate::patch::SAVE_PATCH_JOB_LABEL,
];

/// Whether a job is something the user did, rather than background work.
pub(super) fn is_action(label: &str, access: JobAccess) -> bool {
    match access {
        JobAccess::Write => !AUTOMATIC_WRITES.contains(&label),
        JobAccess::Read => ACTION_READS.contains(&label),
    }
}

/// The tab's rows as last built.
#[derive(Default)]
pub(super) struct GitLogView {
    filter: Filter,
    timeline: Timeline,
    /// The log's version the rows show; `None` to build them again.
    built: Option<u64>,
}

impl RepoState {
    /// `oids` as the log names them: by subject while the history shows the
    /// first one, else by short hash.
    pub(super) fn logged_commits(&self, oids: &[String]) -> Option<Object> {
        let first = oids.first()?;
        let subject = self.graph.as_ref().and_then(|graph| {
            let index = graph.index();
            index
                .row_for_oid(first)
                .map(|row| index.subject(row).to_owned())
        });
        let name = subject.unwrap_or_else(|| first.chars().take(7).collect());
        Some(Object {
            kind: ObjectKind::Commit,
            name,
            count: oids.len(),
        })
    }

    /// The shelves `oids` as the log names them.
    pub(super) fn logged_shelves(&self, oids: &[String]) -> Option<Object> {
        let first = oids.first()?;
        let name = self.shelves.iter().find(|s| s.oid == *first)?.name.clone();
        Some(Object {
            kind: ObjectKind::Shelf,
            name,
            count: oids.len(),
        })
    }
}

impl Runtime {
    pub fn action_log(&self) -> &ActionLog {
        self.runner.log().actions()
    }

    /// Keeps actions and failures in `path` between runs of the app.
    pub fn set_git_log_file(&self, path: PathBuf) {
        self.action_log().set_file(path);
    }

    /// Reads the saved log in the background, once; the rows show it when
    /// [`RuntimeEvent::CommandsLogged`] comes. `None` when it was read.
    pub fn load_git_log(&self) -> Option<JobId> {
        let log = self.action_log().clone();
        if log.is_loaded() {
            return None;
        }
        Some(self.scheduler.submit(JobSpec::read(
            std::env::temp_dir(),
            GIT_LOG_JOB_LABEL,
            move |_| {
                log.load();
                Ok(JobOutput::Done)
            },
        )))
    }

    /// What the tab shows from now on (the text is matched in lower case).
    pub fn set_git_log_filter(&mut self, mut filter: Filter) {
        filter.text = filter.text.trim().to_lowercase();
        if filter != self.git_log.filter {
            self.git_log.filter = filter;
            self.git_log.built = None;
        }
    }

    pub fn git_log_filter(&self) -> &Filter {
        &self.git_log.filter
    }

    /// The rows under the filter, built again when the log changed.
    pub fn git_log(&mut self) -> &Timeline {
        let log = self.runner.log().actions();
        let version = log.version();
        if self.git_log.built != Some(version) {
            self.git_log.timeline = log.timeline(&self.git_log.filter);
            self.git_log.built = Some(version);
        }
        &self.git_log.timeline
    }

    /// Rows `start..start + count` with their runs (`None` for a day or a
    /// fold).
    pub fn git_log_rows(&mut self, start: usize, count: usize) -> Vec<(Row, Option<Run>)> {
        let rows: Vec<Row> = self
            .git_log()
            .rows
            .iter()
            .skip(start)
            .take(count)
            .cloned()
            .collect();
        let log = self.action_log();
        rows.into_iter()
            .map(|row| {
                let run = match row.kind {
                    RowKind::Day | RowKind::Fold => None,
                    _ => log.run(row.id),
                };
                (row, run)
            })
            .collect()
    }

    /// Whether `run` can be stopped now: it still runs and may wait long,
    /// for the network, a hook or a signing tool (the jobs whose toast has
    /// Cancel as well).
    pub fn can_stop_run(&self, run: &Run) -> bool {
        run.running()
            && run.action
            && (PROMPTING_LABELS.contains(&run.label.as_str())
                || run.label == crate::ops::WORKTREE_SETUP_JOB_LABEL)
    }

    /// Stops running action `id`; it ends as cancelled.
    pub fn stop_run(&self, id: u64) -> bool {
        let run = self.action_log().run(id);
        run.filter(|run| self.can_stop_run(run))
            .and_then(|run| run.job)
            .is_some_and(|job| self.cancel_job(job))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_are_what_the_user_asked_for() {
        use JobAccess::{Read, Write};
        for (label, access, action) in [
            (PUSH_JOB_LABEL, Write, true),
            (STAGE_JOB_LABEL, Write, true),
            (FETCH_JOB_LABEL, Read, true),
            (AUTO_FETCH_JOB_LABEL, Read, false),
            (DIFF_JOB_LABEL, Read, false),
            (AMEND_JOB_LABEL, Write, false),
            ("status", Read, false),
        ] {
            assert_eq!(is_action(label, access), action, "{label}");
        }
    }
}
