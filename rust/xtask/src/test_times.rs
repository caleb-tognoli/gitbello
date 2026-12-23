//! `cargo xtask test-times`: each core integration test's wall time and git
//! calls, in `target/core-times.tsv` (CONTRIBUTING, "Tests").
//!
//! libtest has no stable per-test timing, and one process runs tests on many
//! threads (and core's job threads), so a git call cannot be told apart by
//! test inside it. Each test therefore runs alone in its own process
//! (`core --exact <name>`), a few processes at once, with `GITBELLO_GIT_TALLY`
//! naming a file of its own: `GitRunner` adds a line to it for each git
//! process it starts (`<microseconds>\t<command>`).
//!
//! The file (a stable format: B2-B8 of the test-suite work compare runs):
//! a header row, then one row per test sorted by name, tab-separated:
//!
//! ```text
//! test    ms    git_calls    git_ms    result    module
//! ```
//!
//! `ms` is the test process's wall time (process start included, printed
//! with the report), `git_ms` the time spent in git processes, `result` one
//! of `ok`, `FAIL`, `timeout`, and `module` the test's first path segment. A
//! run with `--only` replaces only its tests' rows; a full run rewrites the
//! file.

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::sync::{Arc, Mutex};

use super::quick_run::{test_binary, TestBinary};
use super::*;

const USAGE: &str = "usage: cargo xtask test-times [--only <text>] [--jobs <n>]";

/// A test still running after this is killed and recorded as `timeout`.
const TEST_TIMEOUT: Duration = Duration::from_secs(300);

/// The rule's cap (CONTRIBUTING, "Tests"): tests over it are listed.
const CAP_MS: u64 = 5_000;

/// How many tests each table of the report lists.
const TOP: usize = 15;

const HEADER: &str = "test\tms\tgit_calls\tgit_ms\tresult\tmodule";

/// A test name libtest will never list, to time a process that runs nothing.
const NO_TEST: &str = "xtask_test_times_runs_no_test";

#[derive(Debug, Default, PartialEq)]
struct Args {
    only: Option<String>,
    jobs: usize,
}

impl Args {
    fn parse(args: &[String]) -> Result<Self> {
        let mut parsed = Args {
            only: None,
            jobs: 4,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .with_context(|| format!("`{arg}` needs a value\n\n{USAGE}"))
            };
            match arg.as_str() {
                "--only" => parsed.only = Some(value()?.clone()),
                "--jobs" => {
                    parsed.jobs =
                        value()?.parse().ok().filter(|n| *n > 0).with_context(|| {
                            format!("`--jobs` takes a number over 0\n\n{USAGE}")
                        })?;
                }
                other => bail!("unexpected argument `{other}`\n\n{USAGE}"),
            }
        }
        Ok(parsed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Ok,
    Fail,
    Timeout,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Fail => "FAIL",
            Outcome::Timeout => "timeout",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "ok" => Some(Outcome::Ok),
            "FAIL" => Some(Outcome::Fail),
            "timeout" => Some(Outcome::Timeout),
            _ => None,
        }
    }
}

/// One test's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row {
    ms: u64,
    git_calls: u64,
    git_ms: u64,
    outcome: Outcome,
}

type Record = BTreeMap<String, Row>;

/// The module a test belongs to: its first path segment.
fn module_of(test: &str) -> &str {
    test.split("::").next().unwrap_or(test)
}

pub(crate) fn test_times(args: &[String]) -> Result<()> {
    let args = Args::parse(args)?;
    let core = build_core()?;
    let (all, ignored) = list_tests(&core)?;
    let selected: Vec<String> = all
        .iter()
        .filter(|name| !ignored.contains(name))
        .filter(|name| args.only.as_ref().is_none_or(|only| name.contains(only)))
        .cloned()
        .collect();
    if selected.is_empty() {
        bail!(
            "no core test matches `{}`",
            args.only.as_deref().unwrap_or_default()
        );
    }
    let path = target_dir().join("core-times.tsv");
    let previous = read_record(&path);

    let scratch = target_dir().join("test-times");
    remove_tree(&scratch);
    fs::create_dir_all(&scratch)?;

    let start_ms = process_start_ms(&core, &scratch)?;
    eprintln!(
        "test-times: {} test(s), {} at once (process start ~{start_ms} ms)",
        selected.len(),
        args.jobs
    );
    let started = Instant::now();
    let measured = run_all(
        &core,
        &scratch,
        slowest_first(selected, &previous),
        args.jobs,
    )?;
    let wall = started.elapsed();

    let mut record = if args.only.is_some() {
        previous
    } else {
        Record::new()
    };
    record.extend(measured.iter().map(|(name, row)| (name.clone(), *row)));
    write_record(&path, &record)?;
    remove_tree(&scratch);

    println!("{}", report(&record, start_ms));
    eprintln!(
        "test-times: {} test(s) in {:.1} s, written to {}",
        measured.len(),
        wall.as_secs_f64(),
        path.display()
    );
    let failed: Vec<&String> = measured
        .iter()
        .filter(|(_, row)| row.outcome != Outcome::Ok)
        .map(|(name, _)| name)
        .collect();
    if !failed.is_empty() {
        bail!(
            "{} test(s) failed or timed out: {}",
            failed.len(),
            failed
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(())
}

/// Builds the core test binary (as `check` does).
pub(crate) fn build_core() -> Result<TestBinary> {
    let mut cmd = cargo();
    cmd.args([
        "test",
        "-p",
        "gitbello-core",
        "--test",
        "core",
        "--no-run",
        "--message-format=json-render-diagnostics",
    ])
    .stderr(Stdio::inherit());
    eprintln!("$ {cmd:?}");
    let output = cmd
        .output()
        .context("failed to start cargo test --no-run")?;
    if !output.status.success() {
        bail!("building the core tests failed");
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(test_binary)
        .find(TestBinary::is_core)
        .context("cargo built no `core` test binary")
}

/// Every test of the binary, and the ignored ones among them.
fn list_tests(core: &TestBinary) -> Result<(Vec<String>, Vec<String>)> {
    let list = |ignored: bool| -> Result<Vec<String>> {
        let mut cmd = Command::new(&core.exe);
        cmd.current_dir(&core.dir).arg("--list");
        if ignored {
            cmd.arg("--ignored");
        }
        let output = cmd.output().context("failed to list the core tests")?;
        if !output.status.success() {
            bail!("listing the core tests failed");
        }
        Ok(listed_tests(&String::from_utf8_lossy(&output.stdout)))
    };
    Ok((list(false)?, list(true)?))
}

/// The test names in libtest's `--list` output (`name: test` lines).
fn listed_tests(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.trim_end().strip_suffix(": test"))
        .map(str::to_owned)
        .collect()
}

/// Runs the longest tests (by the last record) first so the tail is short;
/// new tests go first of all.
fn slowest_first(mut tests: Vec<String>, previous: &Record) -> Vec<String> {
    tests.sort_by_key(|name| std::cmp::Reverse(previous.get(name).map_or(u64::MAX, |row| row.ms)));
    tests
}

/// The median wall time of a test process that runs no test.
fn process_start_ms(core: &TestBinary, scratch: &Path) -> Result<u64> {
    let mut times = Vec::new();
    for _ in 0..5 {
        let (ms, _) = run_one(core, scratch, NO_TEST, "start")?;
        times.push(ms);
    }
    times.sort_unstable();
    Ok(times[times.len() / 2])
}

/// Runs `tests` over `jobs` worker threads, one process per test.
fn run_all(
    core: &TestBinary,
    scratch: &Path,
    tests: Vec<String>,
    jobs: usize,
) -> Result<Vec<(String, Row)>> {
    let total = tests.len();
    let queue = Arc::new(Mutex::new(
        tests.into_iter().enumerate().collect::<VecDeque<_>>(),
    ));
    let results: Arc<Mutex<Vec<(String, Row)>>> = Arc::new(Mutex::new(Vec::new()));
    let error: Arc<Mutex<Option<anyhow::Error>>> = Arc::new(Mutex::new(None));
    thread::scope(|scope| {
        for _ in 0..jobs.min(total) {
            let (queue, results, error) = (queue.clone(), results.clone(), error.clone());
            scope.spawn(move || loop {
                let Some((index, name)) = queue.lock().ok().and_then(|mut q| q.pop_front()) else {
                    return;
                };
                match measure(core, scratch, &name, index) {
                    Ok(row) => {
                        let mut results = results.lock().unwrap_or_else(|e| e.into_inner());
                        results.push((name.clone(), row));
                        progress(&name, &row, results.len(), total);
                    }
                    Err(err) => {
                        error
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get_or_insert(err);
                        if let Ok(mut queue) = queue.lock() {
                            queue.clear();
                        }
                        return;
                    }
                }
            });
        }
    });
    if let Some(err) = error.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Err(err);
    }
    let results = std::mem::take(&mut *results.lock().unwrap_or_else(|e| e.into_inner()));
    Ok(results)
}

/// A line per failed test, and one per tenth of the run.
fn progress(name: &str, row: &Row, done: usize, total: usize) {
    if row.outcome != Outcome::Ok {
        eprintln!(
            "  {} {name} ({} ms; output in target/test-times until the run ends)",
            row.outcome.as_str(),
            row.ms
        );
    }
    let step = (total / 10).max(1);
    if done.is_multiple_of(step) || done == total {
        eprintln!("  {done}/{total}");
    }
}

/// Runs one test and reads its tally.
fn measure(core: &TestBinary, scratch: &Path, name: &str, index: usize) -> Result<Row> {
    let id = index.to_string();
    let (ms, outcome) = run_one(core, scratch, name, &id)?;
    let tally = fs::read_to_string(scratch.join(format!("{id}.tally"))).unwrap_or_default();
    let (git_calls, git_ms) = count_tally(&tally);
    if outcome != Outcome::Ok {
        let output = fs::read_to_string(scratch.join(format!("{id}.out"))).unwrap_or_default();
        eprintln!("---- {name} ----\n{}", output.trim_end());
    }
    Ok(Row {
        ms,
        git_calls,
        git_ms,
        outcome,
    })
}

/// Runs `core --exact <name>` with its output and tally in `scratch`, and
/// returns its wall time and outcome.
fn run_one(core: &TestBinary, scratch: &Path, name: &str, id: &str) -> Result<(u64, Outcome)> {
    let out_path = scratch.join(format!("{id}.out"));
    let out = File::create(&out_path)?;
    let mut cmd = Command::new(&core.exe);
    cmd.current_dir(&core.dir)
        .args(["--exact", name, "--test-threads=1"])
        .env("GITBELLO_GIT_TALLY", scratch.join(format!("{id}.tally")))
        // What the tests' runtimes cache stays out of the real cache folder.
        .env("GITBELLO_CACHE_DIR", target_dir().join("test-cache"))
        .stdin(Stdio::null())
        .stdout(Stdio::from(out.try_clone()?))
        .stderr(Stdio::from(out));
    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to start {}", core.exe.display()))?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if started.elapsed() > TEST_TIMEOUT {
            child.kill().ok();
            child.wait()?;
            break None;
        }
        thread::sleep(Duration::from_millis(2));
    };
    let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let outcome = match status {
        None => Outcome::Timeout,
        Some(status) => {
            let text = fs::read_to_string(&out_path).unwrap_or_default();
            let expected = if name == NO_TEST { 0 } else { 1 };
            if status.success() && passed_count(&text) == Some(expected) {
                Outcome::Ok
            } else {
                Outcome::Fail
            }
        }
    };
    Ok((ms, outcome))
}

/// How many tests libtest's summary says passed (`test result: ok. 1 passed;`).
fn passed_count(text: &str) -> Option<u32> {
    let line = text.lines().find(|l| l.starts_with("test result: "))?;
    line.split(". ")
        .nth(1)?
        .split(" passed")
        .next()?
        .trim()
        .parse()
        .ok()
}

/// The git calls in a tally file and the milliseconds they took.
fn count_tally(text: &str) -> (u64, u64) {
    let mut calls = 0;
    let mut micros = 0u64;
    for line in text.lines() {
        let Some((us, _)) = line.split_once('\t') else {
            continue;
        };
        calls += 1;
        micros += us.parse::<u64>().unwrap_or(0);
    }
    (calls, micros / 1_000)
}

fn read_record(path: &Path) -> Record {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| *line != HEADER)
        .filter_map(|line| {
            let fields: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let [test, ms, git_calls, git_ms, outcome, _module] = fields[..] else {
                return None;
            };
            Some((
                test.to_owned(),
                Row {
                    ms: ms.parse().ok()?,
                    git_calls: git_calls.parse().ok()?,
                    git_ms: git_ms.parse().ok()?,
                    outcome: Outcome::parse(outcome)?,
                },
            ))
        })
        .collect()
}

fn write_record(path: &Path, record: &Record) -> Result<()> {
    let mut text = format!("{HEADER}\n");
    for (test, row) in record {
        text.push_str(&format!(
            "{test}\t{}\t{}\t{}\t{}\t{}\n",
            row.ms,
            row.git_calls,
            row.git_ms,
            row.outcome.as_str(),
            module_of(test)
        ));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, text).with_context(|| format!("failed to write {}", path.display()))
}

fn secs(ms: u64) -> String {
    format!("{:.1}", ms as f64 / 1_000.0)
}

/// The Markdown tables printed after a run, from the whole record.
fn report(record: &Record, start_ms: u64) -> String {
    let total_ms: u64 = record.values().map(|r| r.ms).sum();
    let total_calls: u64 = record.values().map(|r| r.git_calls).sum();
    let total_git_ms: u64 = record.values().map(|r| r.git_ms).sum();
    let mut out = format!(
        "{} core tests: {} s of test time, {total_calls} git calls, {} s in git \
         (each time includes a process start of ~{start_ms} ms).\n",
        record.len(),
        secs(total_ms),
        secs(total_git_ms)
    );
    let table = |out: &mut String, title: &str, rows: &[(&String, &Row)]| {
        out.push_str(&format!(
            "\n{title}\n\n| Test | s | git calls | git s |\n|---|---:|---:|---:|\n"
        ));
        for (test, row) in rows {
            out.push_str(&format!(
                "| `{test}` | {} | {} | {} |\n",
                secs(row.ms),
                row.git_calls,
                secs(row.git_ms)
            ));
        }
    };
    let mut rows: Vec<(&String, &Row)> = record.iter().collect();
    rows.sort_by_key(|(test, row)| (std::cmp::Reverse(row.ms), *test));
    table(
        &mut out,
        &format!("Slowest {TOP}:"),
        &rows[..rows.len().min(TOP)],
    );
    rows.sort_by_key(|(test, row)| (std::cmp::Reverse(row.git_calls), *test));
    table(
        &mut out,
        &format!("Most git calls ({TOP}):"),
        &rows[..rows.len().min(TOP)],
    );

    rows.sort_by_key(|(test, row)| (std::cmp::Reverse(row.ms), *test));
    let over: Vec<(&String, &Row)> = rows
        .iter()
        .copied()
        .filter(|(_, r)| r.ms > CAP_MS)
        .collect();
    if over.is_empty() {
        out.push_str(&format!("\nOver {} s: none.\n", CAP_MS / 1_000));
    } else {
        table(
            &mut out,
            &format!("Over {} s ({}):", CAP_MS / 1_000, over.len()),
            &over,
        );
    }

    let mut modules: BTreeMap<&str, (usize, Row)> = BTreeMap::new();
    for (test, row) in record {
        let entry = modules.entry(module_of(test)).or_insert((
            0,
            Row {
                ms: 0,
                git_calls: 0,
                git_ms: 0,
                outcome: Outcome::Ok,
            },
        ));
        entry.0 += 1;
        entry.1.ms += row.ms;
        entry.1.git_calls += row.git_calls;
        entry.1.git_ms += row.git_ms;
    }
    let mut modules: Vec<(&str, (usize, Row))> = modules.into_iter().collect();
    modules.sort_by_key(|(name, (_, row))| (std::cmp::Reverse(row.ms), *name));
    out.push_str(&format!(
        "\nModules ({}):\n\n| Module | tests | s | git calls | git s |\n|---|---:|---:|---:|---:|\n",
        modules.len()
    ));
    for (name, (tests, row)) in &modules {
        out.push_str(&format!(
            "| `{name}` | {tests} | {} | {} | {} |\n",
            secs(row.ms),
            row.git_calls,
            secs(row.git_ms)
        ));
    }

    let failed: Vec<String> = record
        .iter()
        .filter(|(_, row)| row.outcome != Outcome::Ok)
        .map(|(test, row)| format!("`{test}` ({})", row.outcome.as_str()))
        .collect();
    if !failed.is_empty() {
        out.push_str(&format!("\nFailed: {}.\n", failed.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ms: u64, git_calls: u64, git_ms: u64, outcome: Outcome) -> Row {
        Row {
            ms,
            git_calls,
            git_ms,
            outcome,
        }
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn args_default_to_four_jobs_and_take_only() {
        assert_eq!(
            Args::parse(&[]).unwrap(),
            Args {
                only: None,
                jobs: 4
            }
        );
        assert_eq!(
            Args::parse(&strings(&["--only", "merge::", "--jobs", "1"])).unwrap(),
            Args {
                only: Some("merge::".into()),
                jobs: 1
            }
        );
        assert!(Args::parse(&strings(&["--jobs", "0"])).is_err());
        assert!(Args::parse(&strings(&["--jobs"])).is_err());
        assert!(Args::parse(&strings(&["--fast"])).is_err());
    }

    #[test]
    fn list_output_gives_the_test_names() {
        let text = "absorb::absorbs_into_last_touch: test\n\
                    git_runner::cancels: test\r\n\
                    support::helper_bench: bench\n\
                    \n\
                    2 tests, 1 benchmark\n";
        assert_eq!(
            listed_tests(text),
            ["absorb::absorbs_into_last_touch", "git_runner::cancels"]
        );
    }

    #[test]
    fn passed_count_reads_libtest_summary() {
        let ok = "\nrunning 1 test\ntest a::b ... ok\n\n\
                  test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 716 filtered out; finished in 1.20s\n";
        assert_eq!(passed_count(ok), Some(1));
        let none = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 717 filtered out\n";
        assert_eq!(passed_count(none), Some(0));
        let failed = "test result: FAILED. 0 passed; 1 failed; 0 ignored\n";
        assert_eq!(passed_count(failed), Some(0));
        assert_eq!(passed_count("thread panicked\n"), None);
    }

    #[test]
    fn tally_counts_lines_and_their_time() {
        let text =
            "1500\tstatus --porcelain=v2\n2600\tcommit -F -\n\nbroken line\n900\t--version\n";
        assert_eq!(count_tally(text), (3, 5));
        assert_eq!(count_tally(""), (0, 0));
    }

    #[test]
    fn module_is_the_first_path_segment() {
        assert_eq!(module_of("merge::conflicts::stop"), "merge");
        assert_eq!(module_of("top_level"), "top_level");
    }

    #[test]
    fn record_round_trips_with_header_and_module_column() {
        let dir = env::temp_dir().join(format!("xtask-core-times-{}", std::process::id()));
        let path = dir.join("core-times.tsv");
        assert!(read_record(&path).is_empty());
        let record: Record = [
            ("merge::stops".to_owned(), row(2140, 38, 1890, Outcome::Ok)),
            ("absorb::keeps".to_owned(), row(10, 0, 0, Outcome::Fail)),
            (
                "busy::slow".to_owned(),
                row(300_000, 9, 4, Outcome::Timeout),
            ),
        ]
        .into_iter()
        .collect();
        write_record(&path, &record).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "test\tms\tgit_calls\tgit_ms\tresult\tmodule\n\
             absorb::keeps\t10\t0\t0\tFAIL\tabsorb\n\
             busy::slow\t300000\t9\t4\ttimeout\tbusy\n\
             merge::stops\t2140\t38\t1890\tok\tmerge\n"
        );
        assert_eq!(read_record(&path), record);

        // A partial run replaces only its own rows; malformed lines are skipped.
        let mut merged = read_record(&path);
        merged.insert("merge::stops".to_owned(), row(900, 12, 700, Outcome::Ok));
        write_record(&path, &merged).unwrap();
        fs::write(
            &path,
            fs::read_to_string(&path).unwrap() + "half\trow\nx\t1\t2\t3\tmaybe\tx\n",
        )
        .unwrap();
        let read = read_record(&path);
        assert_eq!(read.len(), 3);
        assert_eq!(read["merge::stops"], row(900, 12, 700, Outcome::Ok));
        assert_eq!(read["absorb::keeps"], row(10, 0, 0, Outcome::Fail));
        remove_tree(&dir);
    }

    #[test]
    fn slowest_known_tests_run_first_after_new_ones() {
        let previous: Record = [
            ("a::fast".to_owned(), row(100, 1, 1, Outcome::Ok)),
            ("b::slow".to_owned(), row(9_000, 1, 1, Outcome::Ok)),
        ]
        .into_iter()
        .collect();
        let order = slowest_first(strings(&["a::fast", "b::slow", "c::new"]), &previous);
        assert_eq!(order, ["c::new", "b::slow", "a::fast"]);
    }

    #[test]
    fn report_ranks_tests_and_modules_and_lists_over_cap_and_failures() {
        let record: Record = [
            ("merge::slow".to_owned(), row(6_200, 80, 5_100, Outcome::Ok)),
            ("merge::quick".to_owned(), row(300, 4, 200, Outcome::Ok)),
            (
                "absorb::chatty".to_owned(),
                row(2_000, 120, 1_500, Outcome::Fail),
            ),
        ]
        .into_iter()
        .collect();
        let text = report(&record, 40);
        assert!(text.starts_with(
            "3 core tests: 8.5 s of test time, 204 git calls, 6.8 s in git \
             (each time includes a process start of ~40 ms).\n"
        ));
        let slowest = text.split("Slowest 15:").nth(1).unwrap();
        assert!(
            slowest.find("`merge::slow` | 6.2 | 80 | 5.1").unwrap()
                < slowest.find("`absorb::chatty`").unwrap()
        );
        let calls = text.split("Most git calls (15):").nth(1).unwrap();
        assert!(calls.find("`absorb::chatty`").unwrap() < calls.find("`merge::slow`").unwrap());
        let over = text.split("Over 5 s (1):").nth(1).unwrap();
        assert!(
            over.contains("`merge::slow`")
                && !over.split("Modules").next().unwrap().contains("quick")
        );
        assert!(
            text.contains("| `merge` | 2 | 6.5 | 84 | 5.3 |\n| `absorb` | 1 | 2.0 | 120 | 1.5 |\n")
        );
        assert!(text.ends_with("Failed: `absorb::chatty` (FAIL).\n"));

        let quiet: Record = [("a::b".to_owned(), row(10, 0, 0, Outcome::Ok))]
            .into_iter()
            .collect();
        let text = report(&quiet, 40);
        assert!(text.contains("Over 5 s: none."));
        assert!(!text.contains("Failed"));
    }
}
