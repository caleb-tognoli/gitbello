//! `cargo xtask quick`: finds the touched files (read-only git), lets
//! `quick` pick the tests, and runs them.

use std::collections::BTreeMap;

use super::quick::{self, Change, Project, Script, Selection};
use super::*;

#[derive(Debug, PartialEq)]
struct QuickArgs {
    base: String,
    dry_run: bool,
    core: Vec<String>,
    smoke: Vec<String>,
}

const QUICK_USAGE: &str = "usage: cargo xtask quick [--base <ref>] [--dry-run] [--core <a,b>] \
                           [--smoke <a_smoke.gd,...>]";

impl QuickArgs {
    fn parse(args: &[String]) -> Result<Self> {
        let mut parsed = QuickArgs {
            base: "main".to_owned(),
            dry_run: false,
            core: Vec::new(),
            smoke: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .with_context(|| format!("`{arg}` needs a value\n\n{QUICK_USAGE}"))
            };
            let list = |text: &str| -> Vec<String> {
                text.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            };
            match arg.as_str() {
                "--base" => parsed.base = value()?.clone(),
                "--dry-run" => parsed.dry_run = true,
                "--core" => parsed.core.extend(list(value()?)),
                "--smoke" => parsed.smoke.extend(list(value()?)),
                other => bail!("unexpected argument `{other}`\n\n{QUICK_USAGE}"),
            }
        }
        Ok(parsed)
    }
}

pub fn quick(args: &[String]) -> Result<()> {
    let args = QuickArgs::parse(args)?;
    let repo = repo_dir();
    let (merge_base, changes) = touched(&repo, &args.base)?;
    let project = load_project(&repo, &changes)?;
    let mut selection = quick::select(&project, &changes);
    for module in &args.core {
        if !project.core_tests.contains_key(module) {
            bail!("no core test module `{module}` in rust/crates/gitbello-core/tests");
        }
        selection
            .core
            .names
            .insert(module.clone(), "--core".to_owned());
    }
    for test in &args.smoke {
        if !project.smoke_tests.contains_key(test) {
            bail!("no smoke test `{test}` in godot/tests/smoke");
        }
        selection
            .smoke
            .names
            .insert(test.clone(), "--smoke".to_owned());
    }
    print_selection(&args.base, &merge_base, &selection);
    if args.dry_run {
        return Ok(());
    }

    let started = Instant::now();
    let mut steps: Vec<(&str, Duration)> = Vec::new();
    let at = Instant::now();
    let mut fmt = cargo();
    fmt.args(["fmt", "--all", "--", "--check"]);
    run_cargo_checked(fmt, "cargo fmt --check failed")?;
    steps.push(("fmt", at.elapsed()));
    let at = Instant::now();
    crate::fs_access::run(&crate::workspace_dir())?;
    steps.push(("fs-access", at.elapsed()));
    let at = Instant::now();
    build_with(Profile::Debug, &["gitbello-cli"])?;
    steps.push(("build library and cli", at.elapsed()));
    let godot = find_godot()?;
    let smoke_args = SmokeArgs {
        prebuilt: true,
        replay: Some("quick"),
        ..smoke_args(&selection)
    };

    // Godot needs only the library and the cli, built above. clippy and the
    // tests run beside the compile pass, but not beside smoke tests: that
    // load failed worktrees_smoke's timing-sensitive check in 3 of 4 runs
    // (0 of 4 one after the other; docs/perf.md).
    let (rust, (smoke, smoke_time)) = if !smoke_args.compile_only {
        let rust = Ok(rust_checks(&selection));
        let at = Instant::now();
        let smoke = run_smoke(&smoke_args, &godot);
        (rust, (smoke, at.elapsed()))
    } else {
        thread::scope(|scope| {
            let rust = scope.spawn(|| rust_checks(&selection));
            let at = Instant::now();
            let smoke = run_smoke(&smoke_args, &godot);
            (rust.join(), (smoke, at.elapsed()))
        })
    };
    let (rust_steps, rust) = rust.map_err(|_| anyhow::anyhow!("test thread panicked"))?;
    steps.extend(rust_steps);
    steps.push(("godot import, compile pass, smoke tests", smoke_time));

    eprintln!();
    for (name, time) in &steps {
        eprintln!("quick: {name} {:.1} s", time.as_secs_f64());
    }
    eprintln!("quick: total {:.1} s", started.elapsed().as_secs_f64());
    let reasons: Vec<String> = [rust.err(), smoke.err()]
        .into_iter()
        .flatten()
        .map(|e| format!("{e:#}"))
        .collect();
    if !reasons.is_empty() {
        bail!("quick failed: {}", reasons.join("; "));
    }
    eprintln!("quick: passed");
    Ok(())
}

/// clippy, then every test binary: the unit tests whole, the core's
/// integration tests filtered to the picked modules.
fn rust_checks(selection: &Selection) -> (Vec<(&'static str, Duration)>, Result<()>) {
    let mut steps = Vec::new();
    let mut timed = |name: &'static str, run: &mut dyn FnMut() -> Result<()>| {
        let at = Instant::now();
        let result = run();
        steps.push((name, at.elapsed()));
        result
    };
    let mut binaries = Vec::new();
    let result = timed("clippy", &mut || {
        let mut clippy = cargo();
        clippy.args([
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]);
        run_cargo_checked(clippy, "cargo clippy failed")
    })
    .and_then(|()| {
        timed("build tests", &mut || {
            binaries = build_tests()?;
            Ok(())
        })
    })
    .and_then(|()| {
        timed("unit tests", &mut || {
            for test in binaries.iter().filter(|t| !t.is_core()) {
                let mut cmd = Command::new(&test.exe);
                cmd.current_dir(&test.dir)
                    .arg("-q")
                    .env("GITBELLO_CACHE_DIR", target_dir().join("test-cache"));
                let output = run_captured_as(cmd, CARGO_TIMEOUT, Some("unit"))?;
                if !output.success {
                    annotate_failure("unit tests failed", &output.text, CARGO_FAIL_MARKERS);
                    bail!("{} tests failed", test.name);
                }
            }
            Ok(())
        })
    })
    .and_then(|()| {
        timed("core tests", &mut || {
            let core = binaries
                .iter()
                .find(|t| t.is_core())
                .context("cargo built no `core` test binary")?;
            run_core_tests(core, selection)
        })
    });
    (steps, result)
}

fn print_selection(base: &str, merge_base: &str, selection: &Selection) {
    let short = merge_base.get(..10).unwrap_or(merge_base);
    eprintln!(
        "quick: {} touched file(s) since {base} ({short}) and uncommitted",
        selection.report.len()
    );
    for line in &selection.report {
        eprintln!("  {line}");
    }
    let picks = |picks: &quick::Picks, what: &str, none: &str| match &picks.all {
        Some(why) => format!("every {what} ({why})"),
        None if picks.names.is_empty() => none.to_owned(),
        None => picks.names.keys().cloned().collect::<Vec<_>>().join(", "),
    };
    eprintln!("quick: always fmt, clippy, unit tests, smoke compile pass");
    eprintln!(
        "quick: core test modules: {}",
        picks(&selection.core, "module", "none")
    );
    eprintln!(
        "quick: smoke tests: {}",
        picks(&selection.smoke, "test", "none (compile pass only)")
    );
}

fn smoke_args(selection: &Selection) -> SmokeArgs {
    if selection.smoke.all.is_some() {
        return SmokeArgs::default();
    }
    if selection.smoke.names.is_empty() {
        return SmokeArgs {
            compile_only: true,
            ..SmokeArgs::default()
        };
    }
    SmokeArgs {
        tests: Some(selection.smoke.names.keys().cloned().collect()),
        shards: Some(default_shards()),
        ..SmokeArgs::default()
    }
}

/// A test binary cargo built.
#[derive(Debug, PartialEq)]
pub(crate) struct TestBinary {
    /// The target's name (`core` for the core's integration tests).
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) exe: PathBuf,
    /// The package's folder, where cargo runs its tests.
    pub(crate) dir: PathBuf,
}

impl TestBinary {
    pub(crate) fn is_core(&self) -> bool {
        self.name == "core" && self.kind == "test"
    }
}

/// Builds every test target of the workspace and returns the binaries.
fn build_tests() -> Result<Vec<TestBinary>> {
    let mut cmd = cargo();
    cmd.args([
        "test",
        "--workspace",
        "--no-run",
        "--message-format=json-render-diagnostics",
    ])
    .stderr(Stdio::inherit());
    eprintln!("$ {cmd:?}");
    let output = cmd
        .output()
        .context("failed to start cargo test --no-run")?;
    if !output.status.success() {
        bail!("building the tests failed");
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(test_binary)
        .collect())
}

/// A test binary from one of cargo's JSON messages.
pub(crate) fn test_binary(line: &str) -> Option<TestBinary> {
    // Binaries built for integration tests to run (gitbello-cli) aren't tests.
    let profile = &line[line.find("\"profile\":{")?..];
    if !profile[..profile.find('}')?].contains("\"test\":true") {
        return None;
    }
    let exe = json_str(line, "executable")?;
    let manifest = PathBuf::from(json_str(line, "manifest_path")?);
    let target = &line[line.find("\"target\":{")?..];
    let kind = target.split("\"kind\":[\"").nth(1)?.split('"').next()?;
    Some(TestBinary {
        name: json_str(target, "name")?,
        kind: kind.to_owned(),
        exe: PathBuf::from(exe),
        dir: manifest.parent()?.to_path_buf(),
    })
}

/// The first string value of `key` in a JSON line (only `\\` and `\"`
/// escapes: all cargo's paths and names need).
fn json_str(line: &str, key: &str) -> Option<String> {
    let start = line.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let mut value = String::new();
    let mut chars = line[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => value.push(chars.next()?),
            '"' => return Some(value),
            c => value.push(c),
        }
    }
    None
}

/// Runs the picked core test modules (or all) and fails if a picked module
/// ran no test.
fn run_core_tests(core: &TestBinary, selection: &Selection) -> Result<()> {
    let modules: Vec<&String> = match selection.core.all {
        Some(_) => Vec::new(),
        None => selection.core.names.keys().collect(),
    };
    if modules.is_empty() && selection.core.all.is_none() {
        eprintln!("[core] no core test module picked");
        return Ok(());
    }
    let mut cmd = Command::new(&core.exe);
    cmd.current_dir(&core.dir)
        .env("GITBELLO_CACHE_DIR", target_dir().join("test-cache"))
        .args(modules.iter().map(|m| format!("{m}::")));
    let output = run_captured_as(cmd, CARGO_TIMEOUT, Some("core"))?;
    if !output.success && !replay_core(core, &output, "quick")? {
        annotate_failure("core tests failed", &output.text, CARGO_FAIL_MARKERS);
        bail!("core tests failed");
    }
    let empty = empty_modules(&output.text, &modules);
    if !empty.is_empty() {
        bail!("core tests: no test ran in {}", empty.join(", "));
    }
    if modules.is_empty() && libtest_count(&output.text) == 0 {
        bail!("core tests: no test ran");
    }
    Ok(())
}

/// The picked modules that libtest ran no test of.
fn empty_modules<'a>(text: &str, modules: &[&'a String]) -> Vec<&'a str> {
    let ran: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("test ")?.split_once(" ... "))
        .map(|(name, _)| name)
        .collect();
    modules
        .iter()
        .filter(|m| {
            let prefix = format!("{m}::");
            !ran.iter().any(|name| name.starts_with(&prefix))
        })
        .map(|m| m.as_str())
        .collect()
}

/// The sum of libtest's `running N tests` lines.
fn libtest_count(text: &str) -> usize {
    text.lines()
        .filter_map(|line| {
            let n = line.strip_prefix("running ")?.split(' ').next()?;
            n.parse::<usize>().ok()
        })
        .sum()
}

/// The merge-base with `base`, and the files changed since then, staged,
/// unstaged or untracked.
fn touched(repo: &Path, base: &str) -> Result<(String, Vec<Change>)> {
    let merge_base = git(repo, &["merge-base", "HEAD", base])
        .with_context(|| format!("no merge-base of HEAD and `{base}`: pass --base <ref>"))?
        .trim()
        .to_owned();
    let status = git(
        repo,
        &[
            "diff",
            "--name-status",
            "-z",
            "-M",
            "--no-ext-diff",
            &merge_base,
        ],
    )?;
    let hunks = git(
        repo,
        &[
            "diff",
            "-U0",
            "-M",
            "--no-ext-diff",
            "--no-color",
            &merge_base,
        ],
    )?;
    let untracked = git(repo, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    Ok((merge_base, changes(&status, &hunks, &untracked)))
}

pub(crate) fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("failed to run git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Builds the changes from `git diff --name-status -z`, `git diff -U0` and
/// `git ls-files --others -z`. A rename is its new path plus its old one
/// as deleted.
fn changes(status: &str, hunks: &str, untracked: &str) -> Vec<Change> {
    let lines = changed_lines(hunks);
    let mut changes = Vec::new();
    let mut fields = status.split('\0').filter(|f| !f.is_empty());
    while let Some(code) = fields.next() {
        let kind = code.chars().next().unwrap_or('M');
        let Some(path) = fields.next() else { break };
        let mut push = |path: &str, kind: char| {
            changes.push(Change {
                path: path.to_owned(),
                status: kind,
                lines: if kind == 'D' {
                    Vec::new()
                } else {
                    lines.get(path).cloned().unwrap_or_default()
                },
            });
        };
        if matches!(kind, 'R' | 'C') {
            let Some(new) = fields.next() else { break };
            push(new, kind);
            if kind == 'R' {
                push(path, 'D');
            }
        } else {
            push(path, kind);
        }
    }
    for path in untracked.split('\0').filter(|p| !p.is_empty()) {
        changes.push(Change {
            path: path.to_owned(),
            status: '?',
            lines: Vec::new(),
        });
    }
    changes
}

/// New-side changed lines per file from `git diff -U0`; a pure deletion
/// counts as the line it happened at.
fn changed_lines(hunks: &str) -> BTreeMap<String, Vec<u32>> {
    let mut map: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in hunks.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            let path = path.trim_matches('"');
            current = path.strip_prefix("b/").map(str::to_owned);
        } else if let (Some(path), Some(rest)) = (&current, line.strip_prefix("@@ ")) {
            let Some(new) = rest.split(' ').find_map(|f| f.strip_prefix('+')) else {
                continue;
            };
            let (start, count) = match new.split_once(',') {
                Some((s, c)) => (s.parse().unwrap_or(1), c.parse().unwrap_or(1)),
                None => (new.parse().unwrap_or(1), 1),
            };
            let entry = map.entry(path.clone()).or_default();
            if count == 0 {
                entry.push(start.max(1));
            } else {
                entry.extend(start..start + count);
            }
        }
    }
    map
}

fn load_project(repo: &Path, changes: &[Change]) -> Result<Project> {
    let mut project = Project::default();
    let core_tests = repo.join("rust/crates/gitbello-core/tests");
    for (name, text) in read_dir_texts(&core_tests, ".rs")? {
        if name != "core" {
            project.core_tests.insert(name, quick::rust_words(&text));
        }
    }
    // Read only when a hub changed: the sources that use its items.
    let core = repo.join("rust/crates/gitbello-core");
    let is_hub = |c: &Change| {
        let rest = c.path.strip_prefix("rust/crates/gitbello-core/");
        rest.is_some_and(|rest| quick::CORE_HUBS.contains(&rest))
    };
    let mut stack = Vec::new();
    if changes.iter().any(is_hub) {
        stack.push(core.join("src"));
    }
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).unwrap_or_default();
                let rel = path.strip_prefix(&core).unwrap_or(&path);
                let rel = rel.to_string_lossy().replace('\\', "/");
                project.core_sources.insert(rel, quick::rust_words(&text));
            }
        }
    }
    let smoke_dir = godot_project_dir().join("tests").join("smoke");
    for (name, text) in read_dir_texts(&smoke_dir, "_smoke.gd")? {
        project
            .smoke_tests
            .insert(format!("{name}_smoke.gd"), quick::script_words(&text));
    }
    let mut stack = vec![godot_project_dir()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !matches!(name.as_str(), ".godot" | "tests" | "bin" | "addons") {
                    stack.push(path);
                }
            } else if name.ends_with(".gd") {
                let text = fs::read_to_string(&path).unwrap_or_default();
                let rel = path.strip_prefix(repo).unwrap_or(&path);
                project.scripts.push(Script {
                    path: rel.to_string_lossy().replace('\\', "/"),
                    class_name: text
                        .lines()
                        .find_map(|l| l.strip_prefix("class_name "))
                        .map(|c| c.trim().to_owned()),
                    words: quick::script_words(&text),
                });
            }
        }
    }
    for change in changes {
        let hub = |prefix: &str, hubs: &[&str]| {
            change
                .path
                .strip_prefix(prefix)
                .is_some_and(|rest| hubs.contains(&rest))
        };
        if hub("rust/crates/gitbello-core/", quick::CORE_HUBS)
            || hub("rust/crates/gitbello-gdext/", quick::GDEXT_HUBS)
            || change.path == "rust/crates/gitbello-core/tests/core.rs"
            || (change.path.starts_with("godot/") && change.path.ends_with(".gd"))
        {
            if let Ok(text) = fs::read_to_string(repo.join(&change.path)) {
                project.texts.insert(change.path.clone(), text);
            }
        }
    }
    Ok(project)
}

/// (file name without `suffix`, text) of the files in `dir` ending in it.
fn read_dir_texts(dir: &Path, suffix: &str) -> Result<Vec<(String, String)>> {
    let mut texts = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(suffix) {
            texts.push((stem.to_owned(), fs::read_to_string(entry.path())?));
        }
    }
    Ok(texts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_read_renames_deletes_and_untracked() {
        let status = "M\0rust/a.rs\0R087\0old/b.rs\0new/b.rs\0D\0gone.rs\0";
        let hunks = "\
diff --git a/rust/a.rs b/rust/a.rs
--- a/rust/a.rs
+++ b/rust/a.rs
@@ -3,0 +4,2 @@ fn x() {
+a
+b
@@ -10 +12 @@
-c
+d
@@ -20,2 +21,0 @@
-e
diff --git a/old/b.rs b/new/b.rs
--- a/old/b.rs
+++ b/new/b.rs
@@ -1 +1 @@
diff --git a/gone.rs b/gone.rs
--- a/gone.rs
+++ /dev/null
@@ -1,3 +0,0 @@
";
        let changes = changes(status, hunks, "new.txt\0");
        let got: Vec<(&str, char, &[u32])> = changes
            .iter()
            .map(|c| (c.path.as_str(), c.status, c.lines.as_slice()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("rust/a.rs", 'M', &[4, 5, 12, 21][..]),
                ("new/b.rs", 'R', &[1][..]),
                ("old/b.rs", 'D', &[][..]),
                ("gone.rs", 'D', &[][..]),
                ("new.txt", '?', &[][..]),
            ]
        );
    }

    #[test]
    fn libtest_output_shows_empty_modules() {
        let text = "running 3 tests\ntest merge::a ... ok\ntest content_merge::b ... ok\n\
                    test reset::c ... FAILED\n\ntest result: FAILED.\n";
        let (merge, reset, sync) = ("merge".to_owned(), "reset".to_owned(), "sync".to_owned());
        assert_eq!(empty_modules(text, &[&merge, &reset, &sync]), ["sync"]);
        assert_eq!(libtest_count(text), 3);
        assert_eq!(libtest_count("running 0 tests\n"), 0);
    }

    #[test]
    fn cargo_json_names_the_test_binaries() {
        // Paths with `/`, which every platform splits on (cargo writes `\\` on
        // Windows, which Linux and macOS read as part of a file name).
        let line = r#"{"reason":"compiler-artifact","package_id":"path+file:///r/core#1.2.0","manifest_path":"/r/core/Cargo.toml","target":{"kind":["test"],"crate_types":["bin"],"name":"core","src_path":"x"},"profile":{"opt_level":"0","test":true},"executable":"/t/debug/deps/core-1","fresh":true}"#;
        let binary = test_binary(line).unwrap();
        assert!(binary.is_core());
        assert_eq!(binary.exe, PathBuf::from("/t/debug/deps/core-1"));
        assert_eq!(binary.dir, PathBuf::from("/r/core"));
        let escaped = line.replace("/r/core/Cargo.toml", r"\\r\\core\\Cargo.toml");
        assert_eq!(
            json_str(&escaped, "manifest_path").as_deref(),
            Some(r"\r\core\Cargo.toml")
        );
        let lib = line.replace(r#""kind":["test"]"#, r#""kind":["lib"]"#);
        assert!(!test_binary(&lib).unwrap().is_core());
        // A binary built for the tests to run, not a test.
        let tool = line.replace(r#""test":true"#, r#""test":false"#);
        assert_eq!(test_binary(&tool), None);
        assert_eq!(
            test_binary(r#"{"reason":"build-finished","success":true}"#),
            None
        );
        assert_eq!(json_str(r#"{"a":"x\"y"}"#, "a").as_deref(), Some("x\"y"));
    }

    #[test]
    fn quick_args() {
        let parse = |list: &[&str]| {
            QuickArgs::parse(&list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        let args = parse(&[
            "--base",
            "dev",
            "--core",
            "merge, reset",
            "--smoke",
            "a_smoke.gd",
            "--dry-run",
        ])
        .unwrap();
        assert_eq!(args.base, "dev");
        assert_eq!(args.core, ["merge", "reset"]);
        assert_eq!(args.smoke, ["a_smoke.gd"]);
        assert!(args.dry_run);
        assert_eq!(parse(&[]).unwrap().base, "main");
        assert!(parse(&["--base"]).is_err());
        assert!(parse(&["--all"]).is_err());
    }
}
