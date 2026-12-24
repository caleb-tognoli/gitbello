//! `cargo xtask bench-startup`: times app launches (docs/perf.md).
//!
//! Builds the release library and CLI, copies the Godot project into
//! `target/bench-startup` (with an `override.cfg` that opens the window off
//! screen without focus), imports it, optionally exports it, builds throwaway
//! fixture repositories and launches the app several times with them saved as
//! tabs and with none. The app writes its marks (`StartupTrace`) to a file
//! named by `GITBELLO_STARTUP_TRACE` and quits once its tabs are shown.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};

use crate::{
    append_perf, build_with, find_godot, godot_project_dir, godot_version, import_at, remove_tree,
    run_captured, target_dir, Profile, SMOKE_TIMEOUT,
};

/// How long one launch may take before it is killed.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(90);

/// Keeps the measured window off the screen and out of the focus.
/// Godot's user folder is a scratch one too (the app keeps its splash colour
/// there).
const OVERRIDE_CFG: &str = "[application]\n\
config/use_custom_user_dir=true\n\
config/custom_user_dir_name=\"gitbello-bench-startup\"\n\
\n\
[display]\n\
window/size/no_focus=true\n\
window/size/initial_position_type=0\n\
window/size/initial_position=Vector2i(-10000, -10000)\n";

/// The marks in launch order; the report lists them so.
const MARKS: &[(&str, &str)] = &[
    ("autoloads", "autoloads ready"),
    ("boot", "loading shell starts"),
    ("shell_frame", "loading shell drawn"),
    ("main_loaded", "main.tscn loaded"),
    ("main_start", "Main._ready starts"),
    ("main_ready", "Main._ready ends"),
    ("window_frame", "window drawn"),
    ("tab_status", "active tab's status drawn"),
    ("tab_history", "active tab's history drawn"),
    ("tab_ready", "active tab ready"),
    ("tabs_loaded", "every tab loaded"),
    ("close", "window closed"),
    ("close_saved", "state saved"),
    ("hidden", "windows hidden"),
    ("timeout", "timed out"),
];

struct Options {
    export: bool,
    chains: bool,
    /// For `--chains`: a script loaded first in each process, not counted.
    after: Option<String>,
    /// The Godot project to time (default: this checkout's).
    project: Option<PathBuf>,
    runs: usize,
    tabs: usize,
    record: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut options = Options {
            export: false,
            chains: false,
            after: None,
            project: None,
            runs: 5,
            tabs: 3,
            record: false,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--export" => options.export = true,
                "--chains" => options.chains = true,
                "--after" => {
                    options.after =
                        Some(args.next().context("--after needs a res:// path")?.clone());
                }
                "--project" => {
                    options.project = Some(PathBuf::from(
                        args.next().context("--project needs a folder")?,
                    ));
                }
                "--record" => options.record = true,
                "--runs" => options.runs = number(args.next(), "--runs")?.max(1),
                "--tabs" => options.tabs = number(args.next(), "--tabs")?.max(1),
                other => bail!("unexpected argument `{other}`"),
            }
        }
        Ok(options)
    }
}

fn number(value: Option<&String>, flag: &str) -> Result<usize> {
    value
        .with_context(|| format!("{flag} needs a number"))?
        .parse()
        .with_context(|| format!("{flag} needs a number"))
}

pub fn bench_startup(args: &[String]) -> Result<()> {
    let options = Options::parse(args)?;
    build_with(Profile::Release, &["gitbello-cli"])?;
    let godot = find_godot()?;
    let work = target_dir().join("bench-startup");
    remove_tree(&work);
    let project = work.join("godot");
    let source = options.project.clone().unwrap_or_else(godot_project_dir);
    copy_project(&source, &project)?;
    fs::write(project.join("override.cfg"), OVERRIDE_CFG)?;
    import_at(&godot, &project)?;
    if options.chains {
        let report = chains(&godot, &project, options.after.as_deref())?;
        println!("{report}");
        if options.record {
            append_perf(&report)?;
        }
        return Ok(());
    }

    let app = if options.export {
        let exe = work
            .join("export")
            .join(format!("gitbello{}", env::consts::EXE_SUFFIX));
        export(&godot, &project, &exe)?;
        fs::write(work.join("export").join("override.cfg"), OVERRIDE_CFG)?;
        Launch::Export(exe)
    } else {
        Launch::Editor(godot.clone(), project.clone())
    };

    let fixtures = work.join("fixtures");
    let cli = target_dir()
        .join("release")
        .join(format!("gitbello-cli{}", env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(cli);
    cmd.arg("fixture")
        .arg(&fixtures)
        .args(["--repos", &options.tabs.to_string()]);
    if !run_captured(cmd, SMOKE_TIMEOUT)?.success {
        bail!("gitbello-cli fixture failed");
    }
    let repos: Vec<PathBuf> = (1..=options.tabs)
        .map(|i| fixtures.join(format!("repo-{i}")))
        .collect();

    let mut report = format!(
        "startup ({}, Godot {}, release library, median of {} launches after a warm-up)\n",
        if options.export {
            "exported build"
        } else {
            "editor binary"
        },
        godot_version(&godot),
        options.runs,
    );
    for (name, tabs) in [
        (format!("{} tabs", options.tabs), &repos[..]),
        ("no tabs".to_owned(), &[][..]),
    ] {
        let mut runs = Vec::new();
        for i in 0..=options.runs {
            let dir = work.join(format!("run-{}-{i}", tabs.len()));
            let run = launch(&app, &dir, &fixtures, tabs)?;
            eprintln!("{name}, run {i}: {}", run.summary());
            if i > 0 {
                runs.push(run);
            }
        }
        report.push_str(&table(&name, &runs));
    }
    println!("{report}");
    if options.record {
        append_perf(&report)?;
    }
    Ok(())
}

/// How long loading each script alone takes (a fresh headless process per
/// script, `tests/perf/load_chain.gd`), slowest first: the load chains that
/// make `main.tscn` slow to load.
fn chains(godot: &Path, project: &Path, after: Option<&str>) -> Result<String> {
    let mut scripts = Vec::new();
    for dir in ["app", "ui"] {
        collect_scripts(&project.join(dir), project, &mut scripts)?;
    }
    scripts.push("res://app/main/main.tscn".to_owned());
    let mut rows: Vec<(f64, usize, String)> = Vec::new();
    for script in &scripts {
        let mut cmd = Command::new(godot);
        cmd.arg("--headless")
            .arg("--path")
            .arg(project)
            .arg("-s")
            .arg("res://tests/perf/load_chain.gd")
            .arg("--")
            .arg(format!("--load={script}"));
        if let Some(after) = after {
            cmd.arg(format!("--after={after}"));
        }
        let output = cmd
            .output()
            .with_context(|| format!("failed to run {cmd:?}"))?;
        let text = String::from_utf8_lossy(&output.stdout);
        let Some(line) = text.lines().find_map(|line| line.strip_prefix("CHAIN ")) else {
            eprintln!("no CHAIN line for {script}");
            continue;
        };
        let mut fields = line.splitn(3, ' ');
        let (Some(ms), Some(pulled)) = (fields.next(), fields.next()) else {
            continue;
        };
        rows.push((
            ms.parse().unwrap_or(0.0),
            pulled.parse().unwrap_or(0),
            script.clone(),
        ));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = format!(
        "load chains (editor binary, each script loaded alone after the autoloads{}; slowest 30 of {})\n{:>8} {:>7}  script\n",
        after.map_or(String::new(), |after| format!(" and {after}")),
        rows.len(),
        "ms",
        "pulled"
    );
    for (ms, pulled, script) in rows.iter().take(30) {
        out.push_str(&format!("{ms:>8.0} {pulled:>7}  {script}\n"));
    }
    Ok(out)
}

fn collect_scripts(dir: &Path, project: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect_scripts(&path, project, out)?;
        } else if path.extension().is_some_and(|ext| ext == "gd") {
            if let Ok(relative) = path.strip_prefix(project) {
                out.push(format!(
                    "res://{}",
                    relative.to_string_lossy().replace('\\', "/")
                ));
            }
        }
    }
    Ok(())
}

enum Launch {
    /// The Godot binary and the project folder.
    Editor(PathBuf, PathBuf),
    /// An exported executable.
    Export(PathBuf),
}

/// Copies the project without its import cache; the release library also
/// goes where the editor binary loads the debug one.
fn copy_project(from: &Path, to: &Path) -> Result<()> {
    copy_tree(from, to, &|path: &Path| {
        path.file_name().is_some_and(|name| name == ".godot")
    })?;
    let bin = to.join("bin").join(env::consts::OS);
    let lib = format!(
        "{}gitbello_gdext{}",
        env::consts::DLL_PREFIX,
        env::consts::DLL_SUFFIX
    );
    fs::create_dir_all(bin.join("debug"))?;
    fs::copy(bin.join("release").join(&lib), bin.join("debug").join(&lib))
        .context("the release library is missing: run `cargo xtask build --release`")?;
    Ok(())
}

fn copy_tree(from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<()> {
    fs::create_dir_all(to).with_context(|| format!("failed to create {}", to.display()))?;
    for entry in fs::read_dir(from).with_context(|| format!("failed to read {}", from.display()))? {
        let entry = entry?;
        let path = entry.path();
        if skip(&path) {
            continue;
        }
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&path, &dest, skip)?;
        } else {
            fs::copy(&path, &dest).with_context(|| format!("failed to copy {}", path.display()))?;
        }
    }
    Ok(())
}

fn export(godot: &Path, project: &Path, exe: &Path) -> Result<()> {
    let preset = match env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        _ => "Linux",
    };
    fs::create_dir_all(exe.parent().unwrap_or(project))?;
    let mut cmd = Command::new(godot);
    cmd.arg("--headless")
        .arg("--path")
        .arg(project)
        .arg("--export-release")
        .arg(preset)
        .arg(exe);
    let output = run_captured(cmd, SMOKE_TIMEOUT)?;
    if !output.success || !exe.exists() {
        bail!("export failed (is the {preset} export template for this Godot installed?)");
    }
    Ok(())
}

struct Run {
    /// Each mark's ms since engine start.
    marks: BTreeMap<String, f64>,
    /// Launch to the first drawn frame, measured outside the process.
    first_frame_wall: Option<f64>,
    /// Closing the window to the process gone.
    close_wall: Option<f64>,
}

impl Run {
    fn summary(&self) -> String {
        let first = self
            .first_frame_wall
            .map_or("?".to_owned(), |ms| format!("{ms:.0}"));
        let usable = self
            .marks
            .get("tab_ready")
            .or_else(|| self.marks.get("window_frame"))
            .map_or("?".to_owned(), |ms| format!("{ms:.0}"));
        let close = self
            .close_wall
            .map_or("?".to_owned(), |ms| format!("{ms:.0}"));
        format!("first frame {first} ms (wall), ready {usable} ms, close {close} ms")
    }
}

fn launch(app: &Launch, dir: &Path, fixtures: &Path, tabs: &[PathBuf]) -> Result<Run> {
    fs::create_dir_all(dir)?;
    let config = dir.join("config.toml");
    let open: Vec<String> = tabs
        .iter()
        .map(|path| format!("\"{}\"", path.display().to_string().replace('\\', "/")))
        .collect();
    fs::write(
        &config,
        format!(
            "open_tabs = [{}]\nactive_tab = 0\nauto_fetch_minutes = 0\n",
            open.join(", ")
        ),
    )?;
    let trace = dir.join("trace.txt");
    let mut cmd = match app {
        Launch::Editor(godot, project) => {
            let mut cmd = Command::new(godot);
            cmd.arg("--path").arg(project);
            cmd
        }
        Launch::Export(exe) => Command::new(exe),
    };
    cmd.arg("--log-file")
        .arg(dir.join("godot.log"))
        .env("GITBELLO_CONFIG", &config)
        .env("GITBELLO_CACHE_DIR", dir.join("cache"))
        .env("GITBELLO_STARTUP_TRACE", &trace)
        // No avatar lookups over the network: nothing listens there.
        .env("GITBELLO_AVATAR_ENDPOINT", "http://127.0.0.1:9")
        .env("GIT_CONFIG_GLOBAL", fixtures.join("global.gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let started = unix_ms();
    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to start {cmd:?}"))?;
    let deadline = std::time::Instant::now() + LAUNCH_TIMEOUT;
    loop {
        if child.try_wait()?.is_some() {
            break;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "a launch did not quit within {LAUNCH_TIMEOUT:?}; see {}",
                dir.display()
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
    let ended = unix_ms();
    let text = fs::read_to_string(&trace)
        .with_context(|| format!("no marks written; see {}", dir.join("godot.log").display()))?;
    let mut marks = BTreeMap::new();
    let mut first_drawn: Option<f64> = None;
    let mut close_wall = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [label, ms, unix] = fields[..] else {
            continue;
        };
        let (Ok(ms), Ok(unix)) = (ms.parse::<f64>(), unix.parse::<f64>()) else {
            continue;
        };
        if matches!(label, "shell_frame" | "window_frame") {
            let wall = unix - started;
            first_drawn = Some(first_drawn.map_or(wall, |seen| seen.min(wall)));
        }
        if label == "close" {
            close_wall = Some(ended - unix);
        }
        marks.insert(label.to_owned(), ms);
    }
    Ok(Run {
        marks,
        first_frame_wall: first_drawn,
        close_wall,
    })
}

fn unix_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    })
}

/// One table: each mark's median, min and max in ms since engine start.
fn table(name: &str, runs: &[Run]) -> String {
    let mut out = format!(
        "\n{name}\n{:<28} {:>8} {:>8} {:>8}\n",
        "mark (ms)", "median", "min", "max"
    );
    let mut row = |label: &str, values: Vec<f64>| {
        let Some(mid) = median(values.clone()) else {
            return;
        };
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        out.push_str(&format!("{label:<28} {mid:>8.0} {min:>8.0} {max:>8.0}\n"));
    };
    for (mark, label) in MARKS {
        row(
            label,
            runs.iter()
                .filter_map(|run| run.marks.get(*mark).copied())
                .collect(),
        );
    }
    row(
        "first frame, wall clock",
        runs.iter().filter_map(|run| run.first_frame_wall).collect(),
    );
    row(
        "close to process end, wall",
        runs.iter().filter_map(|run| run.close_wall).collect(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_of_odd_and_even_counts() {
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![4.0, 1.0, 3.0, 2.0]), Some(2.5));
    }

    #[test]
    fn options_parse_their_values() {
        let args: Vec<String> = ["--export", "--runs", "3", "--tabs", "2"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let options = Options::parse(&args).unwrap();
        assert!(options.export && !options.record);
        assert_eq!((options.runs, options.tabs), (3, 2));
        assert!(Options::parse(&["--runs".to_owned()]).is_err());
    }
}
