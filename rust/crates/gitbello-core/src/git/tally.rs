//! A count of the git processes a run starts, for `cargo xtask test-times`
//! (CONTRIBUTING, "Tests"). When `GITBELLO_GIT_TALLY` names a file, each git
//! process [`GitRunner`](super::GitRunner) starts adds one line to it once the
//! process is done: `<microseconds>\t<command>`. Unset (the app, the CLI and
//! a plain test run), it costs nothing.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The variable naming the tally file.
pub const TALLY_ENV: &str = "GITBELLO_GIT_TALLY";

/// Where a runner (and its commands) tallies its git processes, if anywhere.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tally(Option<Arc<Path>>);

impl Tally {
    /// The file `GITBELLO_GIT_TALLY` names, read when a runner is made.
    pub(crate) fn from_env() -> Self {
        Self::from_value(std::env::var_os(TALLY_ENV))
    }

    fn from_value(value: Option<OsString>) -> Self {
        Self(
            value
                .filter(|value| !value.is_empty())
                .map(|value| Arc::from(PathBuf::from(value).as_path())),
        )
    }

    #[cfg(test)]
    pub(crate) fn to(path: &Path) -> Self {
        Self(Some(Arc::from(path)))
    }

    /// Adds one finished git process. A file that cannot be written loses the
    /// line: the count is a measurement, never a reason for git work to fail.
    pub(crate) fn note(&self, command: &str, duration: Duration) {
        let Some(path) = &self.0 else {
            return;
        };
        // Job threads finish git processes at the same time, so the line goes
        // out in one write on a file opened for appending: each write then
        // lands whole at the end of the file, never interleaved with another.
        let line = tally_line(command, duration);
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// One tally line; tabs and line breaks in the command become spaces so the
/// line stays two fields.
fn tally_line(command: &str, duration: Duration) -> String {
    let command: String = command
        .chars()
        .map(|c| {
            if matches!(c, '\t' | '\r' | '\n') {
                ' '
            } else {
                c
            }
        })
        .collect();
    format!("{}\t{command}\n", duration.as_micros())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::thread;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gitbello-tally-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unset_or_empty_variable_tallies_nothing() {
        assert!(Tally::from_value(None).0.is_none());
        assert!(Tally::from_value(Some(OsString::new())).0.is_none());
        // Noting without a file is a no-op.
        Tally::from_value(None).note("status", Duration::from_millis(1));
    }

    #[test]
    fn each_note_appends_one_line() {
        let dir = scratch("lines");
        let path = dir.join("tally.txt");
        let tally = Tally::from_value(Some(path.clone().into_os_string()));
        tally.note("status --porcelain=v2", Duration::from_micros(1500));
        tally.note("commit -F -\twith\na tab", Duration::from_millis(2));
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            text,
            "1500\tstatus --porcelain=v2\n2000\tcommit -F - with a tab\n"
        );
    }

    #[test]
    fn threads_noting_at_once_keep_whole_lines() {
        let dir = scratch("threads");
        let path = dir.join("tally.txt");
        let tally = Tally::to(&path);
        let workers: Vec<_> = (0..8)
            .map(|n| {
                let tally = tally.clone();
                thread::spawn(move || {
                    for _ in 0..50 {
                        tally.note(&format!("log worker-{n}"), Duration::from_micros(7));
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 400);
        assert!(lines
            .iter()
            .all(|line| line.starts_with("7\tlog worker-") && line.len() <= 18));
    }
}
