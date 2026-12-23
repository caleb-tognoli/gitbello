//! Telling a flaky test from a broken one: `check`, `quick` and a full
//! `smoke` run each failed test once more, alone. One that passes then is
//! flaky: it is reported and logged, and does not fail the run
//! (CONTRIBUTING, "Flaky tests").
//!
//! Only failures that name their tests are replayed. A process that failed
//! without saying which test did it (a crash after the last test, an error
//! before the first), the compile pass and unit tests fail the run as before.
//!
//! The log is `rust/target/flaky.tsv` of the main checkout, shared by its
//! worktrees: one row per flake, `date  test  suite  branch  why`,
//! tab-separated.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// With more failed tests than this nothing is replayed: that is a broken
/// change or a starved machine, not a flake.
pub const MAX_REPLAYS: usize = 5;

/// A test with this many rows in the log is to be fixed or deleted.
const FIX_AT: usize = 3;

/// How cargo names the core's integration tests in its list of failed targets.
const CORE_TARGET: &str = "`-p gitbello-core --test core`";

/// A failed test and the first thing it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub test: String,
    pub why: String,
}

/// Whether the core's integration tests are the only target that failed in
/// the output of `cargo test --no-fail-fast`.
pub fn only_core_failed(text: &str) -> bool {
    let mut lines = text
        .lines()
        .skip_while(|line| !(line.starts_with("error: ") && line.ends_with(" failed:")));
    if lines.next().is_none() {
        return false;
    }
    let failed: Vec<&str> = lines
        .map(str::trim)
        .take_while(|line| line.starts_with('`'))
        .collect();
    failed == [CORE_TARGET]
}

/// The failed tests of a libtest run, or None when its output does not name
/// every one of them (it crashed or was killed).
pub fn core_failures(text: &str) -> Option<Vec<Failed>> {
    let lines: Vec<&str> = text.lines().collect();
    let count: usize = lines
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix("test result: FAILED. "))?
        .split("; ")
        .find_map(|part| part.strip_suffix(" failed"))?
        .parse()
        .ok()?;
    // libtest prints "failures:" twice: over the outputs, then over the names.
    let start = lines.iter().rposition(|line| *line == "failures:")? + 1;
    let failed: Vec<Failed> = lines[start..]
        .iter()
        .map_while(|line| line.strip_prefix("    "))
        .map(|name| Failed {
            test: name.to_owned(),
            why: panic_of(&lines, name),
        })
        .collect();
    (count > 0 && failed.len() == count).then_some(failed)
}

/// Where a test panicked and the first line of what it said.
fn panic_of(lines: &[&str], test: &str) -> String {
    let header = format!("---- {test} stdout ----");
    let output = lines
        .iter()
        .position(|line| **line == header)
        .map_or(&[][..], |at| &lines[at + 1..]);
    output
        .iter()
        .take_while(|line| !line.starts_with("---- "))
        .position(|line| line.contains(" panicked at "))
        .map(|at| {
            let place = output[at].split(" panicked at ").nth(1).unwrap_or_default();
            let said = output.get(at + 1).copied().unwrap_or_default();
            short(&format!("{place} {said}"))
        })
        .unwrap_or_default()
}

/// What a failed smoke process leaves to run again.
#[derive(Debug, PartialEq, Eq)]
pub struct Suspects {
    /// The tests that failed, or that ran when the process hung or crashed.
    pub failed: Vec<Failed>,
    /// Those it never came to.
    pub unrun: Vec<String>,
}

/// Which of `tests` made a smoke process fail, or None when something else
/// did. `stderr` has a `> <file>` line where each test starts, so an error
/// there (a line with one of `markers`) belongs to the test above it.
pub fn smoke_suspects(
    tests: &[String],
    stdout: &str,
    stderr: &str,
    markers: &[&str],
) -> Option<Suspects> {
    let mut started: Vec<&str> = Vec::new();
    let mut failed: Vec<Failed> = Vec::new();
    let mut blame = |test: &str, why: &str| {
        if !failed.iter().any(|f| f.test == test) {
            failed.push(Failed {
                test: test.to_owned(),
                why: short(why),
            });
        }
    };
    for line in stderr.lines() {
        if let Some(test) = line.strip_prefix("> ") {
            started.push(test.trim_end());
        } else if let Some(message) = line.strip_prefix("  ! ") {
            // `<file>: <message>`, a failed check.
            let (test, why) = message.split_once(": ")?;
            blame(test, why);
        } else if !line.starts_with("  - ") && markers.iter().any(|m| line.contains(m)) {
            blame(started.last()?, line);
        }
    }
    let result = |test: &str| {
        stdout.lines().find_map(|line| {
            let (ok, rest) = match line.strip_prefix("ok  ") {
                Some(rest) => (true, rest),
                None => (false, line.strip_prefix("FAIL ")?),
            };
            (rest.trim_start().split_once(" (")?.0 == test).then_some(ok)
        })
    };
    let mut unrun = Vec::new();
    for test in tests {
        match result(test) {
            Some(true) => {}
            Some(false) => blame(test, "failed"),
            None if started.contains(&test.as_str()) => blame(test, "hung or crashed"),
            None => unrun.push(test.clone()),
        }
    }
    if failed.is_empty() || !failed.iter().all(|f| tests.contains(&f.test)) {
        return None;
    }
    Some(Suspects { failed, unrun })
}

/// One line of at most 160 characters, without tabs.
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(160).collect()
}

/// Logs tests that failed and then passed alone, and says so.
pub fn report(log: &Path, suite: &str, branch: &str, date: &str, flaky: &[Failed]) {
    let rows: String = flaky
        .iter()
        .map(|f| format!("{date}\t{}\t{suite}\t{branch}\t{}\n", f.test, f.why))
        .collect();
    let written = log
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| OpenOptions::new().create(true).append(true).open(log))
        .and_then(|mut file| file.write_all(rows.as_bytes()));
    if let Err(err) = written {
        eprintln!("warning: could not write {}: {err}", log.display());
    }
    let text = fs::read_to_string(log).unwrap_or_default();
    eprintln!();
    for f in flaky {
        let times = entries(&text, &f.test);
        let line = format!("{} failed, then passed alone: {}", f.test, f.why);
        eprintln!("FLAKY {line}");
        eprintln!(
            "  {times} time(s) in {}",
            log.display().to_string().replace('\\', "/")
        );
        if times >= FIX_AT {
            eprintln!("  fix or delete it (CONTRIBUTING, \"Flaky tests\")");
        }
        if env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
            println!("::warning title=Flaky test::{}", line.replace('%', "%25"));
        }
    }
}

/// The rows of `test` in the log.
fn entries(log: &str, test: &str) -> usize {
    log.lines()
        .filter(|row| row.split('\t').nth(1) == Some(test))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(test: &str, why: &str) -> Failed {
        Failed {
            test: test.to_owned(),
            why: why.to_owned(),
        }
    }

    const CORE: &str = "\
running 3 tests
test merge::a ... ok
test sync::b ... FAILED
test watch::c ... FAILED

failures:

---- sync::b stdout ----

thread 'sync::b' (12) panicked at crates/core/tests/sync.rs:4:5:
timed out;\tevents: [
    Started,
]

---- watch::c stdout ----

thread 'watch::c' (13) panicked at crates/core/tests/watch.rs:9:1:
left: 1

failures:
    sync::b
    watch::c

test result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.00s
";

    #[test]
    fn core_failures_are_named_with_their_panic() {
        assert_eq!(
            core_failures(CORE),
            Some(vec![
                failed(
                    "sync::b",
                    "crates/core/tests/sync.rs:4:5: timed out; events: ["
                ),
                failed("watch::c", "crates/core/tests/watch.rs:9:1: left: 1"),
            ])
        );
        // A crash prints no result, and a cut list is not trusted.
        assert_eq!(
            core_failures("running 3 tests\ntest merge::a ... ok\n"),
            None
        );
        assert_eq!(core_failures(&CORE.replace("    watch::c\n", "")), None);
    }

    #[test]
    fn only_the_core_target_is_replayed() {
        let one = "error: 1 target failed:\n    `-p gitbello-core --test core`\nother\n";
        assert!(only_core_failed(one));
        let two = "error: 2 targets failed:\n    `-p gitbello-core --lib`\n    \
                   `-p gitbello-core --test core`\n";
        assert!(!only_core_failed(two));
        assert!(!only_core_failed(
            "error: could not compile `gitbello-core`\n"
        ));
    }

    const MARKERS: &[&str] = &["SCRIPT ERROR", "ERROR:"];

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_smoke_error_belongs_to_the_test_it_came_in() {
        let tests = names(&["a_smoke.gd", "b_smoke.gd", "c_smoke.gd"]);
        let stdout = "ok   a_smoke.gd (5 ms)\nFAIL b_smoke.gd (6 ms)\nok   c_smoke.gd (7 ms)\n";
        let stderr = "> a_smoke.gd\n> b_smoke.gd\n  ! b_smoke.gd: opens: no\n> c_smoke.gd\n\
                      SCRIPT ERROR: view on Nil\n  - b_smoke.gd: ERROR: opens: no\n\
                      SMOKE FAILED: 1 failure(s)\n";
        assert_eq!(
            smoke_suspects(&tests, stdout, stderr, MARKERS),
            Some(Suspects {
                failed: vec![
                    failed("b_smoke.gd", "opens: no"),
                    failed("c_smoke.gd", "SCRIPT ERROR: view on Nil"),
                ],
                unrun: Vec::new(),
            })
        );
    }

    #[test]
    fn a_hang_blames_the_running_test_and_leaves_the_rest() {
        let tests = names(&["a_smoke.gd", "b_smoke.gd", "c_smoke.gd"]);
        assert_eq!(
            smoke_suspects(
                &tests,
                "ok   a_smoke.gd (5 ms)\n",
                "> a_smoke.gd\n> b_smoke.gd\n",
                MARKERS
            ),
            Some(Suspects {
                failed: vec![failed("b_smoke.gd", "hung or crashed")],
                unrun: names(&["c_smoke.gd"]),
            })
        );
    }

    #[test]
    fn a_failure_no_test_explains_is_not_replayed() {
        let tests = names(&["a_smoke.gd"]);
        let passed = "ok   a_smoke.gd (5 ms)\n";
        // Crashed after the last test; an error before the first.
        assert_eq!(
            smoke_suspects(&tests, passed, "> a_smoke.gd\n", MARKERS),
            None
        );
        let early = "ERROR: no library\n> a_smoke.gd\n";
        assert_eq!(smoke_suspects(&tests, passed, early, MARKERS), None);
    }

    #[test]
    fn the_log_counts_each_tests_rows() {
        let dir = env::temp_dir().join(format!("xtask-flaky-{}", std::process::id()));
        let log = dir.join("target").join("flaky.tsv");
        for _ in 0..2 {
            report(
                &log,
                "check",
                "main",
                "2026-12-23",
                &[failed("sync::b", "x")],
            );
        }
        report(
            &log,
            "smoke",
            "main",
            "2026-12-23",
            &[failed("b_smoke.gd", "y")],
        );
        let text = fs::read_to_string(&log).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(entries(&text, "sync::b"), 2);
        assert_eq!(entries(&text, "b_smoke.gd"), 1);
        assert_eq!(
            text.lines().last(),
            Some("2026-12-23\tb_smoke.gd\tsmoke\tmain\ty")
        );
    }
}
