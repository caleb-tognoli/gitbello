//! Project tasks: `cargo xtask <command>`. Run `cargo xtask help` for the list.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

mod bench_startup;
mod fixture_copy;
mod flaky;
mod fs_access;
mod quick;
mod quick_run;
mod seed;
mod test_times;

use quick_run::quick;

const USAGE: &str = "usage: cargo xtask <command> [options]

commands:
  build [--release]       build gitbello-gdext and the askpass helper and copy
                          them into godot/bin
  run [--release] [-- <godot args>]
                          build, then launch the Godot project
  test [<cargo args>]     cargo test for the whole workspace
  bless-highlight         rewrite the expected syntax tokens of the samples in
                          gitbello-core/tests/highlight (review the diff)
  check                   fmt --check + fs-access + clippy -D warnings + test
  fs-access               gitbello-core reads and writes repository files only
                          through gitbello_core::files (docs/SSH.md)
  quick [--base <ref>] [--dry-run] [--core <a,b>] [--smoke <a_smoke.gd,...>]
                          while working: fmt, fs-access, clippy, unit tests, the core test
                          modules and smoke tests the changes since <ref>
                          (default main) and the uncommitted ones pick, and
                          the smoke compile pass; prints what it picked and why
  smoke [--only <text>] [--shards <n>]
                          build, import, then run headless Godot smoke tests
                          (only those whose file name contains <text>) split
                          over <n> processes (default min(8, cores / 2)), and
                          check that every script compiles
  smoke --tests <a_smoke.gd,b_smoke.gd,...> [--shards <n>]
                          run exactly these tests in this order in one process
                          (replays a shard: each run prints its shards' lists);
                          with --shards <n>, split them as a full run is
  smoke --compile-only    build, import and check that every script compiles
  test-times [--only <text>] [--jobs <n>]
                          run each core integration test (only those whose
                          name contains <text>) alone in its own process, <n>
                          at once (default 4), and record its wall time and
                          git calls in target/core-times.tsv; prints Markdown
                          tables for docs/perf.md. Run it before and after
                          pruning tests or changing fixtures

  bench-graph <path> [--ui] [--record]
                          time a graph load of <path> (read-only); --ui adds the
                          windowed scroll benchmark; --record appends to docs/perf.md
  bench-startup [--export] [--runs <n>] [--tabs <n>] [--project <dir>] [--record]
                          time app launches (windowed, off screen) with <n> saved
                          fixture tabs (default 3) and none, <n> runs each
                          (default 5); --export times an exported build (needs
                          the export template); --project times another copy
                          of godot/ (a before build); --record appends to docs/perf.md
  bench-startup --chains [--after <res path>] [--project <dir>] [--record]
                          time loading each script alone, slowest first (the
                          load chains behind main.tscn's load); --after loads
                          that script first in each process, uncounted

environment:
  GODOT                   path to the Godot executable (default: `godot` on PATH)
  GITBELLO_SEED_TARGET=0  don't seed a worktree's fresh rust/target from the
                          main checkout's (CONTRIBUTING, Building)

check, quick and a full smoke replay a failed test alone, and log one that
then passes as flaky (CONTRIBUTING, Flaky tests)";

/// Godot minor version the project and the gdext `api-*` feature target.
const GODOT_VERSION: &str = "4.7";

/// Printed by the smoke runner when every test passed.
const SMOKE_PASS_MARKER: &str = "SMOKE PASSED";

/// Output fragments that fail a smoke run even when Godot exits with 0.
const SMOKE_FAIL_MARKERS: &[&str] = &["SCRIPT ERROR", "Parse Error", "ERROR:"];

/// For each smoke process, at least. The whole suite in one process takes
/// about 200 s on a fast Windows machine; a shard of eight, about an eighth.
const SMOKE_TIMEOUT: Duration = Duration::from_secs(300);

/// A shard's limit grows by this per test: CI's runners get two shards (or
/// one) of the whole suite and run its tests at about 7 s each.
const SMOKE_TEST_TIMEOUT: Duration = Duration::from_secs(15);

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        println!("{USAGE}");
        return Ok(());
    };
    add_git_tools_to_path();
    if seed::builds_debug(command, rest) {
        seed::maybe_seed(&repo_dir(), &target_dir());
    }
    match command.as_str() {
        "build" => build(Profile::from_args(rest)?),
        "run" => run(rest),
        "test" => cargo_test(rest),
        "bless-highlight" => bless_highlight(),
        "check" => check(),
        "fs-access" => fs_access::run(&workspace_dir()),
        "quick" => quick(rest),
        "smoke" => smoke(rest),
        "test-times" => test_times::test_times(rest),
        "bench-graph" => bench_graph(rest),
        "bench-startup" => bench_startup::bench_startup(rest),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}

/// On Windows, puts Git's Unix tools first on `PATH` when they aren't on it
/// (PowerShell, cmd), as Git Bash does: the tests' stand-in SSH hosts run
/// `sh` scripts, whose `find` is not Windows' own.
fn add_git_tools_to_path() {
    if !cfg!(windows) {
        return;
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = env::split_paths(&path).collect();
    if dirs.iter().any(|dir| dir.join("sh.exe").is_file()) {
        return;
    }
    // <git>/mingw64/libexec/git-core
    let Ok(output) = Command::new("git").arg("--exec-path").output() else {
        return;
    };
    let exec_path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let Some(tools) = exec_path.ancestors().nth(3).map(|git| git.join("usr/bin")) else {
        return;
    };
    if tools.join("sh.exe").is_file() {
        dirs.insert(0, tools);
        if let Ok(path) = env::join_paths(dirs) {
            env::set_var("PATH", path);
        }
    }
}

#[derive(Clone, Copy)]
enum Profile {
    Debug,
    Release,
}

impl Profile {
    fn from_args(args: &[String]) -> Result<Self> {
        let mut profile = Profile::Debug;
        for arg in args {
            match arg.as_str() {
                "--release" | "-r" => profile = Profile::Release,
                other => bail!("unexpected argument `{other}`"),
            }
        }
        Ok(profile)
    }

    fn dir_name(self) -> &'static str {
        match self {
            Profile::Debug => "debug",
            Profile::Release => "release",
        }
    }
}

/// `rust/` (the Cargo workspace root).
fn workspace_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(".."))
}

/// The repository root.
fn repo_dir() -> PathBuf {
    let workspace = workspace_dir();
    workspace
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or(workspace)
}

fn godot_project_dir() -> PathBuf {
    repo_dir().join("godot")
}

fn target_dir() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_dir().join("target"))
}

fn cargo() -> Command {
    let mut cmd = Command::new(env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")));
    cmd.current_dir(workspace_dir());
    cmd
}

fn run_status(mut cmd: Command) -> Result<()> {
    let display = format!("{cmd:?}");
    eprintln!("$ {display}");
    let status = cmd
        .status()
        .with_context(|| format!("failed to start {display}"))?;
    if !status.success() {
        bail!("command failed ({status}): {display}");
    }
    Ok(())
}

fn build(profile: Profile) -> Result<()> {
    build_with(profile, &[])
}

/// Builds gitbello-gdext, the askpass helper and the `gitbello` command, and
/// `others` in the same cargo run, then copies the first three into godot/bin.
fn build_with(profile: Profile, others: &[&str]) -> Result<()> {
    let mut cmd = cargo();
    cmd.args(["build", "--package", "gitbello-gdext"]);
    // The helper git and ssh run for prompts (docs/ASKPASS.md) and the
    // command (docs/COMMAND.md): bins of gitbello-core, which gdext builds anyway. Libraries and bins only,
    // not the packages' examples or tests.
    cmd.args(["--package", "gitbello-core"]);
    for package in others {
        cmd.args(["--package", package]);
    }
    cmd.args(["--lib", "--bins"]);
    if let Profile::Release = profile {
        cmd.arg("--release");
    }
    run_status(cmd)?;

    let lib_name = format!(
        "{}gitbello_gdext{}",
        env::consts::DLL_PREFIX,
        env::consts::DLL_SUFFIX
    );
    let dest_dir = godot_project_dir()
        .join("bin")
        .join(env::consts::OS)
        .join(profile.dir_name());
    fs::create_dir_all(&dest_dir)
        .with_context(|| format!("failed to create {}", dest_dir.display()))?;
    let helper = format!("gitbello-askpass{}", env::consts::EXE_SUFFIX);
    let command = format!("gitbello{}", env::consts::EXE_SUFFIX);
    for name in [&lib_name, &helper, &command] {
        let source = target_dir().join(profile.dir_name()).join(name);
        let dest = dest_dir.join(name);
        fs::copy(&source, &dest).with_context(|| {
            format!(
                "failed to copy {} to {} (is Godot holding the library open?)",
                source.display(),
                dest.display()
            )
        })?;
        eprintln!("copied {}", dest.display());
    }
    Ok(())
}

fn run(args: &[String]) -> Result<()> {
    let (own, godot_args) = match args.iter().position(|a| a == "--") {
        Some(i) => (&args[..i], &args[i + 1..]),
        None => (args, &[][..]),
    };
    build(Profile::from_args(own)?)?;
    let godot = find_godot()?;
    if !godot_project_dir().join(".godot").exists() {
        import(&godot)?;
    }
    let mut cmd = Command::new(&godot);
    cmd.arg("--path").arg(godot_project_dir()).args(godot_args);
    run_status(cmd)
}

/// Reruns the syntax golden test with `GITBELLO_BLESS` set, which writes
/// each sample's `.tokens` file instead of comparing it.
fn bless_highlight() -> Result<()> {
    let mut cmd = cargo();
    cmd.args([
        "test",
        "-p",
        "gitbello-core",
        "--test",
        "core",
        "highlight::",
    ])
    .env("GITBELLO_BLESS", "1");
    run_status(cmd)
}

fn cargo_test(args: &[String]) -> Result<()> {
    run_cargo_checked(cargo_test_command(args), "cargo test failed")
}

fn cargo_test_command(args: &[String]) -> Command {
    let mut cmd = cargo();
    cmd.args(["test", "--workspace"]).args(args);
    // What the tests' runtimes cache (the remotes' tags) stays out of the
    // real cache folder.
    cmd.env("GITBELLO_CACHE_DIR", target_dir().join("test-cache"));
    cmd
}

/// Output fragments worth repeating in a CI annotation when cargo fails.
const CARGO_FAIL_MARKERS: &[&str] = &["error:", "error[", "panicked", "FAILED", "Diff in"];

const CARGO_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// Runs cargo, echoing output; on failure in CI, annotates the failing lines.
fn run_cargo_checked(cmd: Command, reason: &str) -> Result<()> {
    let output = run_captured(cmd, CARGO_TIMEOUT)?;
    if output.success {
        return Ok(());
    }
    annotate_failure(reason, &output.text, CARGO_FAIL_MARKERS);
    bail!("{reason}")
}

fn check() -> Result<()> {
    let mut fmt = cargo();
    fmt.args(["fmt", "--all", "--", "--check"]);
    run_cargo_checked(fmt, "cargo fmt --check failed")?;
    fs_access::run(&workspace_dir())?;

    let mut clippy = cargo();
    clippy.args([
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ]);
    run_cargo_checked(clippy, "cargo clippy failed")?;

    // Every target runs, so a flaky core test hides no other failure.
    let output = run_captured(
        cargo_test_command(&["--no-fail-fast".to_owned()]),
        CARGO_TIMEOUT,
    )?;
    if output.success {
        return Ok(());
    }
    if flaky::only_core_failed(&output.text) {
        let core = test_times::build_core()?;
        if replay_core(&core, &output, "check")? {
            return Ok(());
        }
    }
    annotate_failure("cargo test failed", &output.text, CARGO_FAIL_MARKERS);
    bail!("cargo test failed")
}

/// Runs the core tests that failed in `output` again, each alone; whether
/// all passed (they are flaky then, and logged).
fn replay_core(core: &quick_run::TestBinary, output: &Captured, suite: &str) -> Result<bool> {
    let Some(failed) = flaky::core_failures(&output.text).filter(|_| !output.timed_out) else {
        return Ok(false);
    };
    if !worth_replaying(failed.len()) {
        return Ok(false);
    }
    for f in &failed {
        eprintln!("replaying {} alone", f.test);
        let mut cmd = Command::new(&core.exe);
        cmd.current_dir(&core.dir)
            .env("GITBELLO_CACHE_DIR", target_dir().join("test-cache"))
            .args(["--exact", &f.test]);
        let output = run_captured_as(cmd, SMOKE_TIMEOUT, Some("replay"))?;
        if !output.success || !output.text.contains("test result: ok. 1 passed") {
            eprintln!("{} failed again alone", f.test);
            return Ok(false);
        }
    }
    report_flaky(suite, &failed);
    Ok(true)
}

fn worth_replaying(failed: usize) -> bool {
    if failed > flaky::MAX_REPLAYS {
        eprintln!(
            "{failed} tests failed: more than {}, so none is replayed",
            flaky::MAX_REPLAYS
        );
    }
    failed <= flaky::MAX_REPLAYS
}

/// Logs flaky tests in the main checkout's target, which its worktrees share.
fn report_flaky(suite: &str, failed: &[flaky::Failed]) {
    let log = seed::main_checkout(&repo_dir())
        .map_or_else(target_dir, |main| main.join("rust").join("target"))
        .join("flaky.tsv");
    let branch = quick_run::git(&repo_dir(), &["branch", "--show-current"]).unwrap_or_default();
    flaky::report(&log, suite, branch.trim(), &today(), failed);
}

/// What `cargo xtask smoke` was asked to do.
#[derive(Debug, Default, PartialEq)]
struct SmokeArgs {
    only: Option<String>,
    tests: Option<Vec<String>>,
    shards: Option<usize>,
    compile_only: bool,
    /// `quick` built gitbello-cli already (cargo's lock is busy meanwhile).
    prebuilt: bool,
    /// Replay failed tests alone: the suite this run is part of. None for
    /// tests picked by hand, whose failures are being looked at.
    replay: Option<&'static str>,
}

impl SmokeArgs {
    fn parse(args: &[String]) -> Result<Self> {
        let mut parsed = SmokeArgs::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .with_context(|| format!("`{arg}` needs a value\n\n{SMOKE_USAGE}"))
            };
            match arg.as_str() {
                "--only" => parsed.only = Some(value()?.clone()),
                "--tests" => {
                    let list: Vec<String> = value()?
                        .split(',')
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .collect();
                    if list.is_empty() {
                        bail!("`--tests` needs at least one test file");
                    }
                    parsed.tests = Some(list);
                }
                "--shards" => {
                    let n: usize = value()?.parse().context("`--shards` takes a number")?;
                    if n == 0 {
                        bail!("`--shards` must be at least 1");
                    }
                    parsed.shards = Some(n);
                }
                "--compile-only" => parsed.compile_only = true,
                other => bail!("unexpected argument `{other}`\n\n{SMOKE_USAGE}"),
            }
        }
        if parsed.only.is_some() && parsed.tests.is_some() {
            bail!("`--only` and `--tests` cannot be combined");
        }
        if parsed.compile_only
            && (parsed.only.is_some() || parsed.tests.is_some() || parsed.shards.is_some())
        {
            bail!("`--compile-only` runs no test: drop `--only`, `--tests` and `--shards`");
        }
        Ok(parsed)
    }
}

const SMOKE_USAGE: &str = "usage: cargo xtask smoke [--only <text> | --tests <a_smoke.gd,...>] \
                           [--shards <n>]\n       cargo xtask smoke --compile-only";

/// Most shards a run starts by default: past 8 a full run gets no faster on
/// 20 threads (docs/perf.md, "Smoke shards: calibration").
const MAX_DEFAULT_SHARDS: usize = 8;

type Times = BTreeMap<String, u64>;

fn smoke(args: &[String]) -> Result<()> {
    let mut args = SmokeArgs::parse(args)?;
    if args.compile_only {
        build(Profile::Debug)?;
        return run_smoke(&args, &find_godot()?);
    }
    build_with(Profile::Debug, &["gitbello-cli"])?;
    args.prebuilt = true;
    if args.only.is_none() && args.tests.is_none() {
        args.replay = Some("smoke");
    }
    let godot = find_godot()?;
    run_smoke(&args, &godot)
}

/// Runs the smoke tests (the library is built) in a throwaway folder.
fn run_smoke(args: &SmokeArgs, godot: &Path) -> Result<()> {
    // Throwaway repositories and config; the tests never touch real ones.
    let root = env::temp_dir().join(format!("gitbello-smoke-{}", std::process::id()));
    remove_tree(&root);
    fs::create_dir_all(&root)?;
    let root = long_path(&root)?;
    let result = smoke_in(args, godot, &root);
    remove_tree(&root);
    result
}

/// Windows runners can use an 8.3 TEMP path (RUNNER~1). Match the long
/// paths returned by git and the core before passing paths to Godot.
fn long_path(path: &Path) -> Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    #[cfg(windows)]
    let path = {
        let text = path.to_string_lossy();
        match text.strip_prefix(r"\\?\") {
            Some(long) if long.as_bytes().get(1) == Some(&b':') => PathBuf::from(long),
            _ => path,
        }
    };
    Ok(path)
}

fn smoke_in(args: &SmokeArgs, godot: &Path, root: &Path) -> Result<()> {
    if args.compile_only {
        import(godot)?;
        let job = SmokeJob::new(root, "compile", Vec::new())?;
        return finish_smoke(&[job.run(godot)?], None);
    }

    let all = smoke_test_files()?;
    let selected: Vec<String> = match (&args.tests, &args.only) {
        (Some(list), _) => {
            if let Some(unknown) = list.iter().find(|name| !all.contains(name)) {
                bail!("no smoke test `{unknown}` in godot/tests/smoke");
            }
            list.clone()
        }
        (None, Some(text)) => all
            .iter()
            .filter(|name| name.contains(text.as_str()))
            .cloned()
            .collect(),
        (None, None) => all.clone(),
    };
    if selected.is_empty() {
        bail!(
            "no smoke test matches `{}`",
            args.only.as_deref().unwrap_or_default()
        );
    }
    let record_path = target_dir().join("smoke-times.tsv");
    let record = read_record(&record_path);
    let shards = shard_lists(args, &selected, &record);
    // A single full process checks every script itself, as it always did;
    // otherwise one more process does it beside the shards.
    let separate_compile = shards.len() > 1 || args.tests.is_some() || args.only.is_some();

    if !args.prebuilt {
        let mut cli_build = cargo();
        cli_build.args(["build", "--package", "gitbello-cli"]);
        run_status(cli_build)?;
    }
    let cli = target_dir()
        .join("debug")
        .join(format!("gitbello-cli{}", env::consts::EXE_SUFFIX));

    let mut jobs = Vec::new();
    for (i, tests) in shards.iter().enumerate() {
        let name = format!("s{}", i + 1);
        eprintln!(
            "[{name}] {} test(s), replay with: cargo xtask smoke --tests {}",
            tests.len(),
            tests.join(",")
        );
        let mut job = SmokeJob::new(root, &name, tests.clone())?;
        job.compile = !separate_compile;
        jobs.push(job);
    }
    // The fixtures are built once and copied into every shard (tests change
    // them, so each shard needs its own), all while Godot imports.
    let shard_dirs: Vec<PathBuf> = jobs.iter().map(|job| job.dir.clone()).collect();
    let template = root.join("fixtures");
    let cli_path = cli.clone();
    let builder = {
        let template = match shard_dirs.as_slice() {
            [only] => only.clone(),
            _ => template.clone(),
        };
        let shard_dirs = shard_dirs.clone();
        thread::spawn(move || prepare_fixtures(&cli, &template, &shard_dirs))
    };
    if separate_compile {
        jobs.insert(0, SmokeJob::new(root, "compile", Vec::new())?);
    }
    let import_started = Instant::now();
    let imported = import(godot);
    let import_time = import_started.elapsed();
    let (built, copied) = builder
        .join()
        .map_err(|_| anyhow::anyhow!("fixture builder panicked"))??;
    imported?;
    eprintln!(
        "smoke: import {:.1} s; beside it, fixtures built in {:.1} s and copied into {} \
         shard(s) in {:.1} s",
        import_time.as_secs_f64(),
        built.as_secs_f64(),
        shard_dirs.len(),
        copied.as_secs_f64()
    );

    let started = Instant::now();
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let godot = godot.to_path_buf();
            thread::spawn(move || job.run(&godot))
        })
        .collect();
    let mut results = Vec::new();
    for handle in handles {
        let result = handle
            .join()
            .map_err(|_| anyhow::anyhow!("smoke process thread panicked"))??;
        results.push(result);
    }
    let elapsed = started.elapsed();

    let mut times = record;
    let mut ran = Times::new();
    for result in &results {
        ran.extend(test_times(&result.output.text));
        times.extend(passed_times(&result.output.text));
    }
    // Tests that were deleted or renamed drop out.
    times.retain(|name, _| all.contains(name));
    if let Err(err) = write_record(&record_path, &times) {
        eprintln!("warning: could not save {}: {err}", record_path.display());
    }
    if let Err(err) = summarize_smoke(&results, Some(elapsed)) {
        let replayed = match args.replay {
            Some(suite) => replay_smoke(&results, suite, godot, root, &cli_path, &template)?,
            None => None,
        };
        let Some(replayed) = replayed else {
            annotate_smoke(&results, &err);
            return Err(err);
        };
        ran.extend(replayed);
    }
    // A test that never reported must not pass silently.
    let missing: Vec<&str> = selected
        .iter()
        .filter(|name| !ran.contains_key(*name))
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        bail!("smoke: these tests never reported: {}", missing.join(", "));
    }
    Ok(())
}

/// Runs the tests that failed again, each alone in a process with fresh
/// fixtures, and those a hang or crash kept from running together in one.
/// When all pass the failed ones are flaky, and logged: returns the results
/// of these runs. None when the failure stands.
fn replay_smoke(
    results: &[SmokeResult],
    suite: &str,
    godot: &Path,
    root: &Path,
    cli: &Path,
    template: &Path,
) -> Result<Option<Times>> {
    let (mut failed, mut unrun) = (Vec::new(), Vec::new());
    for result in results.iter().filter(|r| r.failure().is_some()) {
        let output = &result.output;
        let (stdout, stderr) = output.text.split_at(output.stderr_at);
        let Some(suspects) =
            flaky::smoke_suspects(&result.tests, stdout, stderr, SMOKE_FAIL_MARKERS)
        else {
            return Ok(None);
        };
        failed.extend(suspects.failed);
        unrun.extend(suspects.unrun);
    }
    if !worth_replaying(failed.len()) {
        return Ok(None);
    }
    // One shard alone ran in the folder its fixtures were built in.
    if !template.is_dir() {
        fs::create_dir_all(template)?;
        build_fixtures(cli, template)?;
    }
    let mut lists: Vec<Vec<String>> = failed.iter().map(|f| vec![f.test.clone()]).collect();
    if !unrun.is_empty() {
        lists.push(unrun);
    }
    let mut ran = Times::new();
    for (i, tests) in lists.into_iter().enumerate() {
        eprintln!("replaying {}", tests.join(", "));
        let job = SmokeJob::new(root, &format!("replay{}", i + 1), tests)?;
        fixture_copy::copy_fixtures(template, &job.dir)?;
        let result = job.run(godot)?;
        ran.extend(test_times(&result.output.text));
        if let Some(reason) = result.failure() {
            eprintln!("[{}] {reason} again alone", result.name);
            return Ok(None);
        }
    }
    report_flaky(suite, &failed);
    Ok(Some(ran))
}

/// The test list of each shard. A `--tests` list without `--shards n > 1`
/// runs in its order in one process (a shard's replay line); `quick` and
/// `--tests` with `--shards n` split by time, as a full run does.
fn shard_lists(args: &SmokeArgs, selected: &[String], record: &Times) -> Vec<Vec<String>> {
    if args.tests.is_some() && args.shards.unwrap_or(1) == 1 {
        return vec![selected.to_vec()];
    }
    split_tests(selected, args.shards.unwrap_or_else(default_shards), record)
}

/// min(8, cores / 2), at least 1.
fn default_shards() -> usize {
    let cores = thread::available_parallelism().map_or(1, usize::from);
    (cores / 2).clamp(1, MAX_DEFAULT_SHARDS)
}

/// The `*_smoke.gd` file names in godot/tests/smoke, sorted.
fn smoke_test_files() -> Result<Vec<String>> {
    let dir = godot_project_dir().join("tests").join("smoke");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .with_context(|| format!("failed to read {}", dir.display()))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with("_smoke.gd"))
        .collect();
    names.sort();
    Ok(names)
}

/// Builds the fixtures in `template` and copies them into every shard's
/// folder (none when `template` is the only shard's); returns the time of each.
fn prepare_fixtures(
    cli: &Path,
    template: &Path,
    shard_dirs: &[PathBuf],
) -> Result<(Duration, Duration)> {
    let started = Instant::now();
    build_fixtures(cli, template)?;
    let built = started.elapsed();
    let started = Instant::now();
    thread::scope(|scope| {
        let copies: Vec<_> = shard_dirs
            .iter()
            .filter(|dir| dir.as_path() != template)
            .map(|dir| scope.spawn(move || fixture_copy::copy_fixtures(template, dir)))
            .collect();
        copies.into_iter().try_for_each(|copy| {
            copy.join()
                .map_err(|_| anyhow::anyhow!("fixture copy panicked"))?
        })
    })?;
    Ok((built, started.elapsed()))
}

/// Builds the fixture repositories in `dir`.
fn build_fixtures(cli: &Path, dir: &Path) -> Result<()> {
    let mut fixture = Command::new(cli);
    // repo-1..5 for the shell test, repo-6 for the commit cycle, repo-7 for
    // lines, repo-8 for sync, repo-9 for branches and tags, repo-10 for worktrees,
    // repo-17 for history editing, repo-18 for revert and reset, repo-19 for
    // typing in the diff, repo-20 for its unsaved edits, repo-21 for Search,
    // repo-22 for Find in file, repo-23 for Absorb, repo-24 for
    // fast-forwarding branches, repo-25 for moved lines, repo-26 for
    // cherry-picking, repo-27 for a status held by a file being written,
    // repo-28 for pushing branches and pull requests, repo-29 for the
    // pickers' recent commits (a repository no other test opens).
    fixture.arg("fixture").arg(dir).args([
        "--repos",
        "29",
        "--images",
        "--eol",
        "--encoding",
        "--whitespace",
        "--syntax",
        "--history",
        "--markdown",
    ]);
    let display = format!("{fixture:?}");
    let output = fixture
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("failed to start {display}"))?;
    if !output.status.success() {
        std::io::stderr().write_all(&output.stdout).ok();
        std::io::stderr().write_all(&output.stderr).ok();
        bail!("command failed ({}): {display}", output.status);
    }
    Ok(())
}

/// One Godot smoke process: a shard of the tests, or the compile check.
struct SmokeJob {
    name: String,
    dir: PathBuf,
    /// None: the compile check alone.
    tests: Vec<String>,
    /// Check every script too, before the tests.
    compile: bool,
    timeout: Duration,
}

struct SmokeResult {
    name: String,
    tests: Vec<String>,
    output: Captured,
    elapsed: Duration,
    timeout: Duration,
}

impl SmokeJob {
    /// Creates the job's folder, empty for the fixtures.
    fn new(root: &Path, name: &str, tests: Vec<String>) -> Result<Self> {
        let dir = root.join(name);
        fs::create_dir_all(&dir)?;
        Ok(SmokeJob {
            name: name.to_owned(),
            dir,
            compile: tests.is_empty(),
            timeout: SMOKE_TIMEOUT.max(SMOKE_TEST_TIMEOUT * tests.len() as u32),
            tests,
        })
    }

    fn runner_args(&self) -> Vec<String> {
        if self.tests.is_empty() {
            return vec!["--compile-only".to_owned()];
        }
        let mut args = vec![format!("--tests={}", self.tests.join(","))];
        if !self.compile {
            args.push("--no-compile".to_owned());
        }
        args
    }

    fn run(self, godot: &Path) -> Result<SmokeResult> {
        // No auto-fetch moving badges mid-test, and a terminal command that
        // cannot start anything.
        fs::write(
            self.dir.join("config.toml"),
            "auto_fetch_minutes = 0\n\
             terminal_command = \"gitbello-smoke-missing-terminal\"\n",
        )?;
        // No network: every avatar source at a local server that hangs up at
        // once. (A port nothing listens on fails too, but Windows retries a
        // refused connection for about two seconds, which backs lookups up.)
        let avatars = std::net::TcpListener::bind("127.0.0.1:0")?;
        let avatar_endpoint = format!("http://{}", avatars.local_addr()?);
        thread::spawn(move || {
            for stream in avatars.incoming() {
                drop(stream);
            }
        });

        // Commits made by the app get a fixed identity and none of the user's
        // (or CI's) git config. Godot's own log goes with the job, not to
        // the user data folder every process shares.
        let dir = &self.dir;
        let mut cmd = Command::new(godot);
        cmd.arg("--headless")
            .arg("--log-file")
            .arg(dir.join("godot.log"))
            .arg("--path")
            .arg(godot_project_dir())
            .arg("res://tests/smoke/smoke_runner.tscn")
            .arg("--")
            .arg(format!("--fixtures={}", dir.display()))
            .args(self.runner_args())
            .env("GITBELLO_CONFIG", dir.join("config.toml"))
            // Versions written for Open go with the fixtures.
            .env("GITBELLO_CACHE_DIR", dir.join("cache"))
            .env("GITBELLO_AVATAR_ENDPOINT", &avatar_endpoint)
            .env("GIT_CONFIG_GLOBAL", dir.join("global.gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
            .env("GIT_CONFIG_VALUE_0", "false")
            .env("GIT_AUTHOR_NAME", "Smoke Test")
            .env("GIT_AUTHOR_EMAIL", "smoke@example.com")
            .env("GIT_COMMITTER_NAME", "Smoke Test")
            .env("GIT_COMMITTER_EMAIL", "smoke@example.com");
        let started = Instant::now();
        let output = run_captured_as(cmd, self.timeout, Some(&self.name))?;
        if !output.success && !output.timed_out {
            // A crash may leave its backtrace in the log alone.
            let log = fs::read_to_string(dir.join("godot.log")).unwrap_or_default();
            let lines: Vec<&str> = log.lines().collect();
            eprintln!("[{}] {}; godot.log's last lines:", self.name, output.status);
            for line in &lines[lines.len().saturating_sub(40)..] {
                eprintln!("[{}] | {line}", self.name);
            }
        }
        Ok(SmokeResult {
            name: self.name,
            tests: self.tests,
            output,
            elapsed: started.elapsed(),
            timeout: self.timeout,
        })
    }
}

impl SmokeResult {
    /// Why this process failed, or None.
    fn failure(&self) -> Option<String> {
        let output = &self.output;
        if output.timed_out {
            Some(format!("timed out after {}s", self.timeout.as_secs()))
        } else if let Some(marker) = SMOKE_FAIL_MARKERS
            .iter()
            .find(|marker| output.text.contains(**marker))
        {
            Some(format!("reported `{marker}`"))
        } else if !output.success {
            Some(format!("exited with failure ({})", output.status))
        } else if !output.text.contains(SMOKE_PASS_MARKER) {
            Some(format!("did not print `{SMOKE_PASS_MARKER}`"))
        } else {
            None
        }
    }
}

/// Prints the summary and fails if any process failed.
fn finish_smoke(results: &[SmokeResult], elapsed: Option<Duration>) -> Result<()> {
    summarize_smoke(results, elapsed).inspect_err(|err| annotate_smoke(results, err))
}

/// Repeats the failed processes' lines as a CI annotation.
fn annotate_smoke(results: &[SmokeResult], reason: &anyhow::Error) {
    let prefixed: String = results
        .iter()
        .filter(|result| result.failure().is_some())
        .flat_map(|result| {
            result
                .output
                .text
                .lines()
                .map(move |line| format!("[{}] {line}\n", result.name))
        })
        .collect();
    annotate_failure(&reason.to_string(), &prefixed, SMOKE_FAIL_MARKERS);
}

fn summarize_smoke(results: &[SmokeResult], elapsed: Option<Duration>) -> Result<()> {
    let count = |result: &SmokeResult| test_times(&result.output.text).len();
    eprintln!();
    match elapsed {
        Some(elapsed) => eprintln!(
            "smoke: {} test(s) in {} process(es), {:.1} s",
            results.iter().map(count).sum::<usize>(),
            results.len(),
            elapsed.as_secs_f64()
        ),
        None => eprintln!("smoke: compile check only"),
    }
    let failed: Vec<(&SmokeResult, String)> = results
        .iter()
        .filter_map(|r| r.failure().map(|reason| (r, reason)))
        .collect();
    for result in results {
        let status = result.failure().unwrap_or_else(|| "passed".to_owned());
        eprintln!(
            "  [{}] {} test(s), {:.1} s: {status}",
            result.name,
            count(result),
            result.elapsed.as_secs_f64()
        );
    }
    if failed.is_empty() {
        return Ok(());
    }
    // Every failure again, below the interleaved output.
    eprintln!("failures:");
    for (result, _) in &failed {
        for line in failure_lines(&result.output.text) {
            eprintln!("[{}] {line}", result.name);
        }
    }
    let reason = failed
        .iter()
        .map(|(result, reason)| format!("[{}] {reason}", result.name))
        .collect::<Vec<_>>()
        .join("; ");
    bail!("smoke failed: {reason}")
}

/// The runner's lines worth repeating: failed tests, errors with the line
/// that says where, and the failure list.
fn failure_lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let mut picked = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if SMOKE_FAIL_MARKERS.iter().any(|m| line.contains(m)) {
            // Godot prints where on the next line (`   at: ...`).
            let end = (i + 2).min(lines.len());
            picked.extend(&lines[i..end]);
            i = end;
            continue;
        }
        if line.starts_with("FAIL") || line.starts_with("  - ") {
            picked.push(line);
        }
        i += 1;
    }
    picked
}

/// Splits `tests` into at most `count` shards of about equal time, longest
/// first (by `record`; a test without a time counts as the median one).
/// Without any time this is a round-robin over the sorted names. Each
/// shard runs its tests in name order, as one process always did.
fn split_tests(tests: &[String], count: usize, record: &Times) -> Vec<Vec<String>> {
    let count = count.clamp(1, tests.len().max(1));
    let mut known: Vec<u64> = tests
        .iter()
        .filter_map(|t| record.get(t).copied())
        .collect();
    known.sort_unstable();
    let median = known.get(known.len() / 2).copied().unwrap_or(1);
    let mut weighted: Vec<(u64, &String)> = tests
        .iter()
        .map(|t| (record.get(t).copied().unwrap_or(median), t))
        .collect();
    weighted.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    let mut shards: Vec<(u64, Vec<String>)> = vec![(0, Vec::new()); count];
    for (weight, test) in weighted {
        // The least loaded shard; the first one on a tie.
        let lightest = (0..count).min_by_key(|&i| (shards[i].0, i)).unwrap_or(0);
        shards[lightest].0 += weight;
        shards[lightest].1.push(test.clone());
    }
    shards
        .into_iter()
        .map(|(_, mut list)| {
            list.sort();
            list
        })
        .filter(|list| !list.is_empty())
        .collect()
}

/// Each test's time from the runner's `ok  <file> (<ms> ms)` and
/// `FAIL <file> (<ms> ms)` lines.
fn test_times(text: &str) -> Times {
    result_times(text, true)
}

/// The times of the tests that passed, for the record: a failed test's
/// time (a hang, a timeout) would give it a shard of its own next run.
fn passed_times(text: &str) -> Times {
    result_times(text, false)
}

fn result_times(text: &str, with_failures: bool) -> Times {
    text.lines()
        .filter_map(|line| {
            let rest = line
                .strip_prefix("ok  ")
                .or_else(|| with_failures.then(|| line.strip_prefix("FAIL ")).flatten())?;
            let (file, ms) = rest.trim().split_once(" (")?;
            let ms = ms.trim_end().strip_suffix(" ms)")?.parse().ok()?;
            file.ends_with("_smoke.gd").then(|| (file.to_owned(), ms))
        })
        .collect()
}

/// The last known time of each test: `<file>\t<ms>` lines.
fn read_record(path: &Path) -> Times {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (file, ms) = line.split_once('\t')?;
            Some((file.to_owned(), ms.trim().parse().ok()?))
        })
        .collect()
}

fn write_record(path: &Path, times: &Times) -> Result<()> {
    let text: String = times
        .iter()
        .map(|(file, ms)| format!("{file}\t{ms}\n"))
        .collect();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, text)?;
    Ok(())
}

/// On GitHub Actions, repeats the interesting output lines as an error
/// annotation so failures are readable without opening the job log.
fn annotate_failure(reason: &str, text: &str, markers: &[&str]) {
    if env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return;
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut picked: Vec<&str> = Vec::new();
    let mut next_unpicked = 0;
    for (i, line) in lines.iter().enumerate() {
        // Smoke shards' lines start with `[s1] `.
        let body = match line.split_once("] ") {
            Some((name, body)) if name.starts_with('[') => body,
            _ => line,
        };
        let interesting = markers.iter().any(|m| line.contains(m))
            || body.starts_with("FAIL")
            || body.starts_with("  - ");
        if interesting {
            // Keep a little context (Godot prints the location on the next lines).
            let end = (i + 6).min(lines.len());
            picked.extend(&lines[i.max(next_unpicked)..end]);
            next_unpicked = next_unpicked.max(end);
        }
    }
    if picked.is_empty() {
        picked = lines.iter().rev().take(30).rev().copied().collect();
    }
    picked.truncate(80);
    let body = picked.join("\n");
    let escape = |s: &str| {
        s.replace('%', "%25")
            .replace('\r', "%0D")
            .replace('\n', "%0A")
    };
    println!("::error title={}::{}", escape(reason), escape(&body));
}

fn bench_graph(args: &[String]) -> Result<()> {
    let mut path = None;
    let (mut ui, mut record) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--ui" => ui = true,
            "--record" => record = true,
            other if path.is_none() => path = Some(other.to_owned()),
            other => bail!("unexpected argument `{other}`"),
        }
    }
    let path = path.context("bench-graph needs a repository path")?;

    let mut cli_build = cargo();
    cli_build.args(["build", "--release", "--package", "gitbello-cli"]);
    run_status(cli_build)?;
    let cli = target_dir()
        .join("release")
        .join(format!("gitbello-cli{}", env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(cli);
    cmd.args(["graph-bench", &path]);
    let core = run_captured(cmd, SMOKE_TIMEOUT)?;
    if !core.success {
        bail!("graph-bench failed");
    }
    let mut report = core.text.trim_end().to_owned();

    if ui {
        build(Profile::Debug)?;
        let godot = find_godot()?;
        if !godot_project_dir().join(".godot").exists() {
            import(&godot)?;
        }
        let mut cmd = Command::new(&godot);
        cmd.arg("--path")
            .arg(godot_project_dir())
            .arg("res://tests/perf/scroll_bench.tscn")
            .arg("--")
            .arg(format!("--repo={path}"));
        let output = run_captured(cmd, SMOKE_TIMEOUT)?;
        let lines: Vec<&str> = output
            .text
            .lines()
            .filter_map(|line| line.strip_prefix("BENCH "))
            .collect();
        if !output.success || lines.is_empty() {
            bail!("scroll benchmark failed");
        }
        report.push_str(
            "

scroll benchmark (Godot ",
        );
        report.push_str(&godot_version(&godot));
        report.push_str(
            ", debug library)
",
        );
        report.push_str(&lines.join(
            "
",
        ));
    }

    if record {
        append_perf(&report)?;
    }
    Ok(())
}

/// Appends a benchmark's report to docs/perf.md under today's date and the
/// machine.
fn append_perf(report: &str) -> Result<()> {
    let perf = repo_dir().join("docs").join("perf.md");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&perf)
        .with_context(|| format!("failed to open {}", perf.display()))?;
    let threads = thread::available_parallelism().map_or(0, usize::from);
    let cpu = env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    writeln!(
        file,
        "
### {} · {} {} · {threads} threads {cpu}

```text
{}
```",
        today(),
        env::consts::OS,
        env::consts::ARCH,
        report.trim_end(),
    )?;
    eprintln!("appended to {}", perf.display());
    Ok(())
}

/// Deletes a directory tree, including git's read-only object files on Windows.
fn remove_tree(path: &Path) {
    if !path.exists() || fs::remove_dir_all(path).is_ok() {
        return;
    }
    fn make_writable(path: &Path) {
        if let Ok(meta) = fs::symlink_metadata(path) {
            let mut perms = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
            if meta.is_dir() {
                for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                    make_writable(&entry.path());
                }
            }
        }
    }
    make_writable(path);
    let _ = fs::remove_dir_all(path);
}

fn godot_version(godot: &Path) -> String {
    Command::new(godot)
        .arg("--version")
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// Today's UTC date as `YYYY-MM-DD` (civil-from-days, H. Hinnant).
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Runs a headless editor import so the class cache and extension list exist.
fn import(godot: &Path) -> Result<()> {
    import_at(godot, &godot_project_dir())
}

/// As `import`, for the project in `project`.
fn import_at(godot: &Path, project: &Path) -> Result<()> {
    let import_cmd = || {
        let mut cmd = Command::new(godot);
        cmd.arg("--headless")
            .arg("--path")
            .arg(project)
            .arg("--import");
        cmd
    };
    let first_import = !project.join(".godot").join("extension_list.cfg").exists();
    let mut output = run_captured(import_cmd(), SMOKE_TIMEOUT)?;
    if first_import {
        // A first import is noisy for reasons outside the project: Godot 4.7.1
        // crashes on exit after first discovering the extension, and resources
        // that reference not-yet-imported files (the theme's icons) report
        // errors while loading. The second import is the one that counts.
        eprintln!("note: first-time import; running a second import to check the project");
        output = run_captured(import_cmd(), SMOKE_TIMEOUT)?;
    }
    if !output.success {
        annotate_failure("Godot import failed", &output.text, SMOKE_FAIL_MARKERS);
        bail!("Godot import failed");
    }
    if let Some(marker) = ["SCRIPT ERROR", "Parse Error"]
        .iter()
        .find(|marker| output.text.contains(**marker))
    {
        bail!("Godot import reported `{marker}`");
    }
    Ok(())
}

fn find_godot() -> Result<PathBuf> {
    let godot = match env::var_os("GODOT") {
        Some(path) => PathBuf::from(path),
        None => find_on_path(&["godot", "godot4"])
            .context("Godot not found: set GODOT to the Godot executable or put `godot` on PATH")?,
    };
    let output = Command::new(&godot)
        .arg("--version")
        .output()
        .with_context(|| format!("failed to run {} --version", godot.display()))?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !version.starts_with(&format!("{GODOT_VERSION}.")) {
        eprintln!(
            "warning: Godot {version} found at {}; the project targets {GODOT_VERSION}.x",
            godot.display()
        );
    }
    Ok(godot)
}

fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path).find_map(|dir| {
        names.iter().find_map(|name| {
            let candidate = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
            candidate.is_file().then_some(candidate)
        })
    })
}

struct Captured {
    success: bool,
    timed_out: bool,
    /// How the process ended ("exit code: 1", "signal: 11 (SIGSEGV)").
    status: String,
    /// stdout followed by stderr.
    text: String,
    /// Where stderr starts in `text`.
    stderr_at: usize,
}

/// Runs `cmd`, echoing and capturing its output, and kills it after `timeout`.
fn run_captured(cmd: Command, timeout: Duration) -> Result<Captured> {
    run_captured_as(cmd, timeout, None)
}

/// As `run_captured`; with a `name`, each echoed line starts with `[name] `
/// (processes running side by side), while the captured text stays as is.
fn run_captured_as(mut cmd: Command, timeout: Duration, name: Option<&str>) -> Result<Captured> {
    let display = format!("{cmd:?}");
    let prefix = name.map(|name| format!("[{name}] "));
    eprintln!("{}$ {display}", prefix.as_deref().unwrap_or_default());
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to start {display}"))?;

    let stdout = child.stdout.take().map(|s| {
        let prefix = prefix.clone();
        thread::spawn(move || tee(s, prefix.as_deref()))
    });
    let stderr = child.stderr.take().map(|s| {
        let prefix = prefix.clone();
        thread::spawn(move || tee(s, prefix.as_deref()))
    });

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            child.kill().ok();
            eprintln!(
                "{}timed out after {}s: {display}",
                prefix.as_deref().unwrap_or_default(),
                timeout.as_secs()
            );
            break child.wait()?;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let timed_out = started.elapsed() > timeout;

    let read = |handle: Option<thread::JoinHandle<String>>| {
        handle.and_then(|h| h.join().ok()).unwrap_or_default()
    };
    let mut text = read(stdout);
    let stderr_at = text.len();
    text.push_str(&read(stderr));
    Ok(Captured {
        success: status.success() && !timed_out,
        timed_out,
        status: status.to_string(),
        text,
        stderr_at,
    })
}

/// Copies a child stream to our stderr while collecting it; with a
/// `prefix`, line by line, each line written whole and prefixed.
fn tee(mut stream: impl Read, prefix: Option<&str>) -> String {
    let mut collected = Vec::new();
    let mut buf = [0u8; 8192];
    // Bytes of a line not yet echoed (prefixed mode only).
    let mut pending = Vec::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let chunk = &buf[..n];
                collected.extend_from_slice(chunk);
                let Some(prefix) = prefix else {
                    std::io::stderr().write_all(chunk).ok();
                    continue;
                };
                pending.extend_from_slice(chunk);
                if let Some(end) = pending.iter().rposition(|&b| b == b'\n') {
                    let lines: Vec<u8> = pending.drain(..=end).collect();
                    echo_lines(&lines, prefix);
                }
            }
        }
    }
    if let Some(prefix) = prefix.filter(|_| !pending.is_empty()) {
        pending.push(b'\n');
        echo_lines(&pending, prefix);
    }
    String::from_utf8_lossy(&collected).into_owned()
}

/// Writes complete lines to stderr under one lock, each after `prefix`.
fn echo_lines(lines: &[u8], prefix: &str) {
    let mut out = Vec::with_capacity(lines.len() + prefix.len() * 4);
    for line in lines.split_inclusive(|&b| b == b'\n') {
        out.extend_from_slice(prefix.as_bytes());
        out.extend_from_slice(line);
    }
    std::io::stderr().lock().write_all(&out).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn times(list: &[(&str, u64)]) -> Times {
        list.iter()
            .map(|(name, ms)| ((*name).to_owned(), *ms))
            .collect()
    }

    #[test]
    fn split_without_times_is_a_round_robin() {
        let tests = names(&[
            "a_smoke.gd",
            "b_smoke.gd",
            "c_smoke.gd",
            "d_smoke.gd",
            "e_smoke.gd",
        ]);
        let shards = split_tests(&tests, 2, &Times::new());
        assert_eq!(
            shards,
            vec![
                names(&["a_smoke.gd", "c_smoke.gd", "e_smoke.gd"]),
                names(&["b_smoke.gd", "d_smoke.gd"]),
            ]
        );
    }

    #[test]
    fn split_puts_the_longest_tests_apart() {
        let tests = names(&["a_smoke.gd", "b_smoke.gd", "c_smoke.gd", "d_smoke.gd"]);
        let record = times(&[
            ("a_smoke.gd", 1_000),
            ("b_smoke.gd", 16_000),
            ("c_smoke.gd", 9_000),
            ("d_smoke.gd", 8_000),
        ]);
        // b (16) | c (9), d (8) | a (1) to the lighter first shard: 17 s each.
        let shards = split_tests(&tests, 2, &record);
        assert_eq!(
            shards,
            vec![
                names(&["a_smoke.gd", "b_smoke.gd"]),
                names(&["c_smoke.gd", "d_smoke.gd"]),
            ]
        );
    }

    #[test]
    fn split_gives_new_tests_the_median_time() {
        let tests = names(&["a_smoke.gd", "b_smoke.gd", "c_smoke.gd", "new_smoke.gd"]);
        let record = times(&[("a_smoke.gd", 1), ("b_smoke.gd", 10), ("c_smoke.gd", 100)]);
        let shards = split_tests(&tests, 2, &record);
        // c (100) | b (10), new (10 = median), a (1).
        assert_eq!(
            shards,
            vec![
                names(&["c_smoke.gd"]),
                names(&["a_smoke.gd", "b_smoke.gd", "new_smoke.gd"]),
            ]
        );
    }

    #[test]
    fn split_never_makes_empty_shards() {
        let tests = names(&["a_smoke.gd", "b_smoke.gd"]);
        let shards = split_tests(&tests, 4, &Times::new());
        assert_eq!(shards, vec![names(&["a_smoke.gd"]), names(&["b_smoke.gd"])]);
        assert_eq!(split_tests(&tests, 0, &Times::new()).len(), 1);
    }

    #[test]
    fn test_times_reads_ok_and_fail_lines() {
        let text = "Godot Engine v4.7\n\
                    ok   a_smoke.gd (1234 ms)\n\
                    \x20 ! b_smoke.gd: expected 1, got 2\n\
                    FAIL b_smoke.gd (56 ms)\r\n\
                    ok   not a test (1 ms)\n\
                    SMOKE FAILED: 1 failure(s)\n";
        assert_eq!(
            test_times(text),
            times(&[("a_smoke.gd", 1234), ("b_smoke.gd", 56)])
        );
        // The record keeps only passes: a hang's time skews the next split.
        assert_eq!(passed_times(text), times(&[("a_smoke.gd", 1234)]));
    }

    #[test]
    fn record_round_trips_and_new_runs_replace_old_times() {
        let dir = env::temp_dir().join(format!("xtask-record-{}", std::process::id()));
        let path = dir.join("smoke-times.tsv");
        assert!(read_record(&path).is_empty());
        let old = times(&[("a_smoke.gd", 10), ("b_smoke.gd", 20)]);
        write_record(&path, &old).unwrap();
        assert_eq!(read_record(&path), old);

        // A partial run (--only b) keeps a's time.
        let mut merged = read_record(&path);
        merged.extend(test_times("ok   b_smoke.gd (25 ms)\n"));
        write_record(&path, &merged).unwrap();
        assert_eq!(
            read_record(&path),
            times(&[("a_smoke.gd", 10), ("b_smoke.gd", 25)])
        );
        remove_tree(&dir);
    }

    #[test]
    fn failure_lines_keep_errors_with_their_place() {
        let text = [
            "ok   a_smoke.gd (1 ms)",
            "FAIL b_smoke.gd (2 ms)",
            "  ! b_smoke.gd: it opens",
            "SCRIPT ERROR: Cannot call method 'x' on a null value.",
            "   at: run (res://tests/smoke/b_smoke.gd:80)",
            "   GDScript backtrace (most recent call first):",
            "  - b_smoke.gd: it opens",
            "SMOKE FAILED: 1 failure(s)",
        ]
        .join("\n");
        let text = text.as_str();
        assert_eq!(
            failure_lines(text),
            vec![
                "FAIL b_smoke.gd (2 ms)",
                "SCRIPT ERROR: Cannot call method 'x' on a null value.",
                "   at: run (res://tests/smoke/b_smoke.gd:80)",
                "  - b_smoke.gd: it opens",
            ]
        );
    }

    #[test]
    fn a_tests_list_runs_in_order_in_one_process_unless_sharded() {
        let list = names(&["c_smoke.gd", "a_smoke.gd", "b_smoke.gd"]);
        let tests = |shards: Option<usize>| SmokeArgs {
            tests: Some(list.clone()),
            shards,
            ..SmokeArgs::default()
        };
        let record = Times::new();
        assert_eq!(
            shard_lists(&tests(None), &list, &record),
            vec![list.clone()]
        );
        assert_eq!(
            shard_lists(&tests(Some(1)), &list, &record),
            vec![list.clone()]
        );
        assert_eq!(
            shard_lists(&tests(Some(2)), &list, &record),
            vec![names(&["a_smoke.gd", "c_smoke.gd"]), names(&["b_smoke.gd"])]
        );
    }

    #[test]
    fn smoke_args_refuse_conflicting_options() {
        let args = |list: &[&str]| SmokeArgs::parse(&names(list));
        assert_eq!(args(&[]).unwrap(), SmokeArgs::default());
        assert_eq!(args(&["--shards", "2"]).unwrap().shards, Some(2));
        assert_eq!(
            args(&["--tests", "a_smoke.gd, b_smoke.gd"]).unwrap().tests,
            Some(names(&["a_smoke.gd", "b_smoke.gd"]))
        );
        assert!(args(&["--shards", "0"]).is_err());
        assert!(args(&["--only"]).is_err());
        assert!(args(&["--only", "a", "--tests", "a_smoke.gd"]).is_err());
        // A `--tests` list with `--shards n` is split as a full run is.
        let split = args(&["--tests", "a_smoke.gd,b_smoke.gd", "--shards", "2"]).unwrap();
        assert_eq!(split.shards, Some(2));
        assert_eq!(split.tests, Some(names(&["a_smoke.gd", "b_smoke.gd"])));
        assert!(args(&["--compile-only", "--only", "a"]).is_err());
        assert!(args(&["--bogus"]).is_err());
    }
}
