//! The log's file: one block of tab-separated lines per action or failure,
//! appended as it ends. A block starts with `A` and ends with `.`; one cut
//! short is skipped, and so is a line of another version's.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{now_ms, Object, ObjectKind, Run, RunCommand, RunState};
use crate::git::{CommandOutcome, GitErrorKind};
use crate::oplog::{escape, unescape};

/// The file's name in gitbello's data folder.
pub const FILE_NAME: &str = "git-log";
/// A file past this is cut to its newest half when it is read.
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Names this process's blocks: what it wrote itself is already in memory
/// when it reads the file.
fn session() -> &'static str {
    static SESSION: OnceLock<String> = OnceLock::new();
    SESSION.get_or_init(|| format!("{:x}-{:x}", std::process::id(), now_ms()))
}

fn outcome_id(outcome: CommandOutcome) -> &'static str {
    match outcome {
        CommandOutcome::Succeeded => "ok",
        CommandOutcome::Cancelled => "cancelled",
        CommandOutcome::Failed(kind) => kind.id(),
    }
}

fn parse_outcome(id: &str) -> CommandOutcome {
    match id {
        "ok" => CommandOutcome::Succeeded,
        "cancelled" => CommandOutcome::Cancelled,
        other => CommandOutcome::Failed(GitErrorKind::from_id(other)),
    }
}

/// `A session started duration action label repo repository`, `O kind count
/// name`, `F kind message` or `X` (cancelled), then per command `C writes
/// duration exit outcome command` and `T output`, and `.`.
pub(super) fn encode(run: &Run) -> String {
    let mut out = format!(
        "A\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        session(),
        run.started_ms,
        run.duration_ms,
        u8::from(run.action),
        escape(&run.label),
        escape(&run.repo.to_string_lossy()),
        escape(&run.repository.to_string_lossy()),
    );
    if let Some(object) = &run.object {
        out.push_str(&format!(
            "O\t{}\t{}\t{}\n",
            object.kind.id(),
            object.count,
            escape(&object.name)
        ));
    }
    match &run.state {
        RunState::Failed { kind, message } => {
            out.push_str(&format!("F\t{}\t{}\n", kind.id(), escape(message)));
        }
        RunState::Cancelled => out.push_str("X\n"),
        RunState::Running | RunState::Succeeded => {}
    }
    for command in &run.commands {
        out.push_str(&format!(
            "C\t{}\t{}\t{}\t{}\t{}\n",
            u8::from(command.writes),
            command.duration_ms,
            command.exit_code.map_or("-".to_owned(), |c| c.to_string()),
            outcome_id(command.outcome),
            escape(&command.command)
        ));
        if !command.output.is_empty() {
            out.push_str(&format!("T\t{}\n", escape(&command.output)));
        }
    }
    out.push_str(".\n");
    out
}

/// The runs in a log file's text, oldest first, each with its session.
fn parse(text: &str) -> Vec<(String, Run)> {
    let mut runs = Vec::new();
    let mut current: Option<(String, Run)> = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if let ["A", session, started, duration, action, label, repo, repository] =
            fields.as_slice()
        {
            current = match (started.parse(), duration.parse()) {
                (Ok(started_ms), Ok(duration_ms)) => Some((
                    (*session).to_owned(),
                    Run {
                        id: 0,
                        label: unescape(label),
                        object: None,
                        repo: PathBuf::from(unescape(repo)),
                        repository: PathBuf::from(unescape(repository)),
                        action: *action == "1",
                        started_ms,
                        duration_ms,
                        state: RunState::Succeeded,
                        commands: Vec::new(),
                        current: Vec::new(),
                        job: None,
                    },
                )),
                _ => None,
            };
            continue;
        }
        if fields == ["."] {
            runs.extend(current.take());
            continue;
        }
        let Some((_, run)) = current.as_mut() else {
            continue;
        };
        match fields.as_slice() {
            ["O", kind, count, name] => {
                run.object = ObjectKind::from_id(kind).map(|kind| Object {
                    kind,
                    name: unescape(name),
                    count: count.parse().unwrap_or(1),
                });
            }
            ["F", kind, message] => {
                run.state = RunState::Failed {
                    kind: GitErrorKind::from_id(kind),
                    message: unescape(message),
                };
            }
            ["X"] => run.state = RunState::Cancelled,
            ["C", writes, duration, exit, outcome, command] => run.commands.push(RunCommand {
                command: unescape(command),
                writes: *writes == "1",
                duration_ms: duration.parse().unwrap_or(0),
                exit_code: exit.parse().ok(),
                outcome: parse_outcome(outcome),
                output: String::new(),
            }),
            ["T", output] => {
                if let Some(command) = run.commands.last_mut() {
                    command.output = unescape(output);
                }
            }
            _ => {}
        }
    }
    runs
}

/// Adds `entry` in one write, so another gitbello's never lands inside it.
pub(super) fn append(path: &Path, entry: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(entry.as_bytes())
}

pub(super) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The runs of earlier sessions since `oldest_ms`, oldest first. The file is
/// written again without what is too old or too much.
pub(super) fn load(path: &Path, oldest_ms: i64) -> Vec<Run> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut runs = parse(&text);
    let all = runs.len();
    runs.retain(|(_, run)| run.started_ms >= oldest_ms);
    if bytes.len() > MAX_BYTES {
        runs.drain(..runs.len() / 2);
    }
    if runs.len() < all {
        let _ = rewrite(path, &runs);
    }
    runs.sort_by_key(|(_, run)| run.started_ms);
    runs.into_iter()
        .filter(|(of, _)| of != session())
        .map(|(_, run)| run)
        .collect()
}

fn rewrite(path: &Path, runs: &[(String, Run)]) -> io::Result<()> {
    let mut text = String::new();
    for (of, run) in runs {
        text.push_str(&encode(run).replacen(session(), of, 1));
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}
