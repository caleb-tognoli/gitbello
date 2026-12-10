//! `open-with <file> [--icons <dir>] [--open <n> | --other]`: the apps Open
//! in ▸ lists for a file, as the OS answers (no session cache), with their
//! ids and icon files, and the time of a first and a second lookup (icons
//! written, then reused). `--open <n>` opens the file with app n (0 is the
//! default), `--other` shows Other app… (Windows' dialog).

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use gitbello_core::open_with::{self, App, OtherApp};

pub fn run(args: &[String]) -> Result<()> {
    let Some((file, mut rest)) = args.split_first() else {
        bail!("open-with needs a file");
    };
    let file = PathBuf::from(file);
    let mut icons = None;
    let mut open = None;
    let mut other = false;
    while let Some((flag, tail)) = rest.split_first() {
        rest = tail;
        match flag.as_str() {
            "--other" => other = true,
            "--icons" | "--open" => {
                let Some((value, tail)) = rest.split_first() else {
                    bail!("`{flag}` needs a value");
                };
                rest = tail;
                if flag == "--icons" {
                    icons = Some(PathBuf::from(value));
                } else {
                    open = Some(value.parse::<usize>().context("--open takes a number")?);
                }
            }
            other => bail!("unknown option `{other}`"),
        }
    }
    let icons = icons.or_else(open_with::icon_dir);
    println!(
        "icons: {}",
        icons
            .as_deref()
            .map_or("none".into(), |d| d.display().to_string())
    );

    let started = Instant::now();
    let apps = open_with::apps_for(&file, icons.as_deref());
    let first = started.elapsed();
    let started = Instant::now();
    let _ = open_with::apps_for(&file, icons.as_deref());
    let second = started.elapsed();

    let mut listed: Vec<&App> = Vec::new();
    match &apps.default {
        Some(app) => {
            println!("default:");
            print_app(0, app);
            listed.push(app);
        }
        None => println!("default: none"),
    }
    println!("others: {}", apps.others.len());
    for app in &apps.others {
        print_app(listed.len(), app);
        listed.push(app);
    }
    match open_with::other_app() {
        OtherApp::SystemDialog => println!("other app: the system's dialog"),
        OtherApp::PickApp { start_dir } => {
            println!("other app: pick an app in {}", start_dir.display())
        }
    }
    println!(
        "lookup: {:.1} ms, again: {:.1} ms",
        first.as_secs_f64() * 1e3,
        second.as_secs_f64() * 1e3
    );

    if let Some(n) = open {
        let Some(app) = listed.get(n) else {
            bail!("no app {n}: {} listed", listed.len());
        };
        open_with::open_with(&file, &app.id)?;
        println!("opened with {}", app.name);
    }
    if other {
        open_with::open_with_other(&file, 0)?;
        println!("other app: done");
    }
    Ok(())
}

fn print_app(n: usize, app: &App) {
    println!("  {n}. {}", app.name);
    println!("     id: {}", app.id);
    match &app.icon {
        Some(icon) => {
            println!("     icon 16: {}", describe(&icon.px16));
            println!("     icon 32: {}", describe(&icon.px32));
        }
        None => println!("     icon: none"),
    }
}

fn describe(file: &Path) -> String {
    match std::fs::metadata(file) {
        Ok(meta) => format!("{} ({} bytes)", file.display(), meta.len()),
        Err(_) => format!("{} (missing)", file.display()),
    }
}
