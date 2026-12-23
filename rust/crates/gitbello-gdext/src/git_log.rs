//! The Git log tab for GDScript (docs/GIT_LOG.md): its filter, row slices,
//! a run's commands and output, Stop and Clear. Conversion and forwarding
//! only; the log is the core's (`gitbello_core::action_log`).

use std::path::PathBuf;

use gitbello_core::action_log::{Filter, Object, Row, RowKind, Run, RunState};
use gitbello_core::git::CommandOutcome;
use gitbello_core::runtime::Runtime;
use godot::prelude::*;

use crate::app_core::AppCore;
use crate::convert::{error_kind_id, gstr, path_str};
use crate::runtime_cell;

#[godot_api(secondary)]
impl AppCore {
    /// Reads what earlier runs of the app saved, once, in the background;
    /// `git_log_changed` follows. Returns whether it started.
    #[func]
    fn load_git_log(&self) -> bool {
        runtime_cell::with(|rt| rt.load_git_log().is_some()).unwrap_or(false)
    }

    /// Whether the saved log was read.
    #[func]
    fn git_log_loaded(&self) -> bool {
        runtime_cell::with(|rt| rt.action_log().is_loaded()).unwrap_or(true)
    }

    /// What the rows show from now on: `{text, labels: [job labels whose
    /// verb matches the text], repository (its main worktree, "" for all),
    /// failed, hide_background, open: [ids of the open folds],
    /// utc_offset_minutes}`.
    #[func]
    fn set_git_log_filter(&self, filter: VarDictionary) {
        let text = |key: &str| filter.get(key).map(|v| v.to_string()).unwrap_or_default();
        let flag = |key: &str| filter.get(key).is_some_and(|v| v.booleanize());
        let labels: PackedStringArray = filter
            .get("labels")
            .map_or_else(Default::default, |v| v.to());
        let open: PackedInt64Array = filter.get("open").map_or_else(Default::default, |v| v.to());
        let repository = text("repository");
        let filter = Filter {
            text: text("text"),
            labels: labels.as_slice().iter().map(GString::to_string).collect(),
            repository: (!repository.is_empty()).then(|| PathBuf::from(repository)),
            failed: flag("failed"),
            hide_background: flag("hide_background"),
            open: open.as_slice().iter().map(|id| *id as u64).collect(),
            utc_offset_minutes: filter.get("utc_offset_minutes").map_or(0, |v| v.to()),
        };
        runtime_cell::with(|rt| rt.set_git_log_filter(filter));
    }

    /// `{rows, failed}`: how many rows the filter leaves and how many
    /// failures it would list.
    #[func]
    fn git_log_counts(&self) -> VarDictionary {
        runtime_cell::with(|rt| {
            let timeline = rt.git_log();
            vdict! {
                "rows" => int(timeline.rows.len()),
                "failed" => int(timeline.failed),
            }
        })
        .unwrap_or_default()
    }

    /// Rows `start..start + count`: `{kind (running, day, run, fold,
    /// background), id, count, first, last (unix seconds)}`, and for a run
    /// what `git_log_run` returns but its commands.
    #[func]
    fn git_log_rows(&self, start: i64, count: i64) -> Array<VarDictionary> {
        let (start, count) = (index(start), index(count));
        runtime_cell::with(|rt| {
            let rows = rt.git_log_rows(start, count);
            rows.iter()
                .map(|(row, run)| row_dict(rt, row, run.as_ref()))
                .collect()
        })
        .unwrap_or_default()
    }

    /// The row that shows run `id`, -1 for none.
    #[func]
    fn git_log_row_of(&self, id: i64) -> i64 {
        runtime_cell::with(|rt| rt.git_log().row_of(id as u64).map_or(-1, int)).unwrap_or(-1)
    }

    /// The row of kind `kind` with `id` (a fold or a day), -1 for none.
    #[func]
    fn git_log_find_row(&self, kind: GString, id: i64) -> i64 {
        let kind = kind.to_string();
        runtime_cell::with(|rt| {
            let rows = &rt.git_log().rows;
            rows.iter()
                .position(|r| r.id == id as u64 && kind_id(r.kind) == kind)
                .map_or(-1, int)
        })
        .unwrap_or(-1)
    }

    /// Run `id`: `{id, label, object, object_kind, objects (how many),
    /// repo, repository, action, started (unix seconds), duration_ms,
    /// state (running, ok, failed, cancelled), error, error_kind, command
    /// (its main one), can_stop, commands: [{command, writes, stands_out,
    /// duration_ms, exit_code, outcome (ok, cancelled or the error kind
    /// id), output}], current: [the commands running now]}`; empty when it
    /// is gone.
    #[func]
    fn git_log_run(&self, id: i64) -> VarDictionary {
        runtime_cell::with(|rt| {
            let Some(run) = rt.action_log().run(id as u64) else {
                return VarDictionary::new();
            };
            let mut dict = run_dict(rt, &run);
            let commands: Array<VarDictionary> = run
                .commands
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let outcome = match c.outcome {
                        CommandOutcome::Succeeded => "ok",
                        CommandOutcome::Cancelled => "cancelled",
                        CommandOutcome::Failed(kind) => error_kind_id(kind),
                    };
                    vdict! {
                        "command" => &gstr(&c.command),
                        "writes" => c.writes,
                        "stands_out" => run.stands_out(i),
                        "duration_ms" => int(c.duration_ms),
                        "exit_code" => c.exit_code.map_or(-1, i64::from),
                        "outcome" => outcome,
                        "output" => &gstr(&c.output),
                    }
                })
                .collect();
            dict.set("commands", &commands);
            let current: PackedStringArray = run.current.iter().map(|c| gstr(c)).collect();
            dict.set("current", &current);
            dict
        })
        .unwrap_or_default()
    }

    /// Run `id` as text: `commands`, `output` or `all` (both, as a terminal
    /// shows them).
    #[func]
    fn git_log_text(&self, id: i64, what: GString) -> GString {
        runtime_cell::with(|rt| {
            let run = rt.action_log().run(id as u64)?;
            Some(gstr(&match what.to_string().as_str() {
                "commands" => run.commands_text(),
                "output" => run.output_text(),
                _ => run.transcript(),
            }))
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The run of job `job` of this run of the app, 0 for none.
    #[func]
    fn git_log_run_of_job(&self, job: i64) -> i64 {
        u64::try_from(job)
            .ok()
            .and_then(|job| runtime_cell::with(|rt| rt.action_log().run_of_job(job)).flatten())
            .map_or(0, int)
    }

    /// The repositories (main worktrees) with something in the log.
    #[func]
    fn git_log_repositories(&self) -> PackedStringArray {
        runtime_cell::with(|rt| {
            let all = rt.action_log().repositories();
            all.iter().map(|p| path_str(p)).collect()
        })
        .unwrap_or_default()
    }

    /// Stops running action `id` (see `can_stop`); it ends as cancelled.
    #[func]
    fn stop_git_log_run(&self, id: i64) -> bool {
        runtime_cell::with(|rt| rt.stop_run(id as u64)).unwrap_or(false)
    }

    /// Forgets everything that finished, on disk too. Returns why the file
    /// could not be deleted, "" when it was.
    #[func]
    fn clear_git_log(&self) -> GString {
        let cleared = runtime_cell::with(|rt| rt.action_log().clear());
        match cleared {
            Some(Err(err)) => gstr(&err.to_string()),
            _ => GString::new(),
        }
    }
}

fn int<T: TryInto<i64>>(value: T) -> i64 {
    value.try_into().unwrap_or(i64::MAX)
}

fn index(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

fn kind_id(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Running => "running",
        RowKind::Day => "day",
        RowKind::Run => "run",
        RowKind::Fold => "fold",
        RowKind::Background => "background",
    }
}

fn row_dict(rt: &Runtime, row: &Row, run: Option<&Run>) -> VarDictionary {
    let mut dict = run.map_or_else(VarDictionary::new, |run| run_dict(rt, run));
    dict.set("kind", kind_id(row.kind));
    dict.set("id", int(row.id));
    dict.set("count", int(row.count));
    dict.set("first", row.first_ms as f64 / 1e3);
    dict.set("last", row.last_ms as f64 / 1e3);
    dict
}

fn run_dict(rt: &Runtime, run: &Run) -> VarDictionary {
    let object = run.object.as_ref();
    let (state, error, error_kind) = match &run.state {
        RunState::Running => ("running", "", ""),
        RunState::Succeeded => ("ok", "", ""),
        RunState::Cancelled => ("cancelled", "", ""),
        RunState::Failed { kind, message } => ("failed", message.as_str(), error_kind_id(*kind)),
    };
    vdict! {
        "id" => int(run.id),
        "label" => &gstr(&run.label),
        "object" => &gstr(object.map_or("", |o: &Object| o.name.as_str())),
        "object_kind" => object.map_or("", |o| o.kind.id()),
        "objects" => object.map_or(0, |o| int(o.count)),
        "repo" => &path_str(&run.repo),
        "repository" => &path_str(&run.repository),
        "action" => run.action,
        "started" => run.started_ms as f64 / 1e3,
        "duration_ms" => int(run.duration_ms),
        "state" => state,
        "error" => &gstr(error),
        "error_kind" => error_kind,
        "command" => &gstr(run.main_command().map_or("", |c| c.command.as_str())),
        "can_stop" => rt.can_stop_run(run),
    }
}
