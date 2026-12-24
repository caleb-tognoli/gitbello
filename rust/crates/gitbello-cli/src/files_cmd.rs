//! `files <root> [--rev <rev>] [--filter <text>] [--open <folder>]...
//! [--no-ignored] [--show <file>] [--rows a..b] [--time]`: the rows of the Files view's
//! tree (docs/FILES_VIEW.md), one per line, indented by depth, with each
//! file's status code and each folder's changed files. `--rev` lists a
//! branch's, tag's or commit's files instead of the working copy's;
//! `--open` opens a folder (all of them: `--open "*"`); `--rows` prints some
//! of the rows. `--show` prints a file as the view opens it instead: what it
//! is, then its lines (`--rows` counts those from 0). `--time` prints the time
//! to the rows, to the ignored files beside them, of opening a folder (with
//! the read of an ignored one), of a filter and of a refresh (the working
//! copy's alone: a commit is never listed again).
//! Read-only; the config stays in memory.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::config::Config;
use gitbello_core::diff::display_text;
use gitbello_core::files_view::listing::EntryKind;
use gitbello_core::files_view::open_file::OpenKind;
use gitbello_core::files_view::tree::Row;
use gitbello_core::jobs::{RefreshKind, RefreshSet};
use gitbello_core::runtime::{FilesView, Runtime, RuntimeEvent};

const POLL: Duration = Duration::from_millis(1);
const TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Args {
    root: PathBuf,
    rev: String,
    filter: String,
    open: Vec<String>,
    no_ignored: bool,
    show: Option<String>,
    rows: Option<Range<usize>>,
    time: bool,
}

fn parse(args: &[String]) -> Result<Args> {
    let mut parsed = Args::default();
    let mut root = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .cloned()
                .with_context(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--rev" => parsed.rev = value()?,
            "--filter" => parsed.filter = value()?,
            "--open" => parsed.open.push(value()?),
            "--rows" => parsed.rows = Some(crate::parse_range(&value()?)?),
            "--show" => parsed.show = Some(value()?),
            "--no-ignored" => parsed.no_ignored = true,
            "--time" => parsed.time = true,
            other if root.is_none() && !other.starts_with("--") => {
                root = Some(PathBuf::from(other));
            }
            other => bail!("files: unknown argument {other}"),
        }
    }
    parsed.root = root.context("files needs a worktree root")?;
    Ok(parsed)
}

fn until(
    rt: &mut Runtime,
    what: &str,
    mut done: impl FnMut(&Runtime, &[RuntimeEvent]) -> bool,
) -> Result<Duration> {
    let started = Instant::now();
    loop {
        let events = rt.poll();
        if done(rt, &events) {
            return Ok(started.elapsed());
        }
        if started.elapsed() > TIMEOUT {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
}

fn view<'a>(rt: &'a Runtime, key: &Path) -> Option<&'a FilesView> {
    rt.repo(key)?.files_view()
}

fn ms(time: Duration) -> String {
    format!("{:.1} ms", time.as_secs_f64() * 1000.0)
}

/// Runs `edit` and prints how long it kept the calling thread.
fn timed(print: bool, what: &str, edit: impl FnOnce()) {
    let started = Instant::now();
    edit();
    if print {
        eprintln!("{what}: {}", ms(started.elapsed()));
    }
}

fn print_row(files: &FilesView, at: usize, row: &Row) {
    let mark = match row.kind {
        EntryKind::Folder if row.open => "▾ ",
        EntryKind::Folder => "▸ ",
        _ => "",
    };
    let mut facts = Vec::new();
    if !matches!(row.kind, EntryKind::File | EntryKind::Folder) {
        facts.push(row.kind.id().to_owned());
    }
    if row.ignored {
        facts.push("ignored".to_owned());
    }
    if let Some(found) = files.mark(row) {
        facts.push(match &found.original_path {
            Some(from) => format!("{} from {from}", found.code),
            None => found.code.to_owned(),
        });
    }
    if files.changed_in(row) > 0 {
        facts.push(format!("{} changed", files.changed_in(row)));
    }
    facts.extend(row.error.clone());
    let facts = if facts.is_empty() {
        String::new()
    } else {
        format!("  [{}]", facts.join(", "))
    };
    println!(
        "{at:>6}  {}{mark}{}{facts}",
        "  ".repeat(row.depth),
        row.name
    );
}

pub fn run(args: &[String]) -> Result<()> {
    let args = parse(args)?;
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    config.files_show_ignored = !args.no_ignored;
    let mut rt = Runtime::with_runner(config, None, crate::repo_cmds::runner()?);
    rt.set_remote_tags_dir(None);
    let key = rt.open(&args.root);
    until(&mut rt, "the repository", |rt, _| {
        rt.repo(&key).is_some_and(|s| {
            s.open_error().is_some() || (s.status().is_some() && s.refs().is_some())
        })
    })?;
    if let Some(error) = rt.repo(&key).and_then(|s| s.open_error()) {
        bail!("{error}");
    }

    if !args.rev.is_empty() {
        rt.set_files_version(&key, &args.rev);
        let mut failed = false;
        until(&mut rt, "the version", |rt, events| {
            failed |= events
                .iter()
                .any(|e| matches!(e, RuntimeEvent::FilesVersionFailed { .. }));
            failed || view(rt, &key).is_some_and(|f| f.pending_version().is_none())
        })?;
        if failed {
            bail!("no commit {}", args.rev);
        }
    }
    let started = Instant::now();
    rt.set_files_visible(&key, true);
    until(&mut rt, "the files", |rt, _| {
        view(rt, &key).is_some_and(|f| !f.is_tree_loading())
    })?;
    let listed = started.elapsed();
    let settled =
        |rt: &Runtime, _: &[RuntimeEvent]| view(rt, &key).is_some_and(FilesView::is_settled);
    until(&mut rt, "the ignored files", settled)?;
    let all = started.elapsed();
    if let Some(error) = view(&rt, &key).and_then(FilesView::tree_error) {
        bail!("{error}");
    }
    if args.time {
        let files = view(&rt, &key).context("the view closed")?;
        eprintln!(
            "list {} files: {}, with the ignored ones {}",
            files.file_count(),
            ms(listed),
            ms(all)
        );
    }

    for folder in &args.open {
        if folder == "*" {
            timed(args.time, "open every folder", || {
                rt.open_every_files_folder(&key);
            });
        } else {
            let started = Instant::now();
            rt.open_files_folder(&key, folder, true);
            until(&mut rt, "the folder", settled)?;
            if args.time {
                eprintln!("open {folder}: {}", ms(started.elapsed()));
            }
        }
        until(&mut rt, "the folders", settled)?;
    }
    if !args.filter.is_empty() {
        timed(args.time, "filter", || {
            rt.set_files_filter(&key, &args.filter);
        });
    }

    if let Some(path) = &args.show {
        return show(&mut rt, &key, path, &args);
    }

    let files = view(&rt, &key).context("the view closed")?;
    let version = files.version();
    let of = match version.oid() {
        Some(oid) => format!("{} ({oid})", version.display_name()),
        None => "the working copy".to_owned(),
    };
    let total = files.rows().len();
    print!("{of}: {} files, {total} rows", files.file_count());
    if args.filter.is_empty() {
        println!();
    } else {
        println!(", {} files match", files.match_count());
    }
    let rows = args.rows.clone().unwrap_or(0..total);
    let end = rows.end.min(total);
    for (at, row) in files.rows()[rows.start.min(end)..end].iter().enumerate() {
        print_row(files, rows.start + at, row);
    }

    if args.time && files.version().oid().is_none() {
        // With nothing changed: what each refresh costs while Files shows.
        let started = Instant::now();
        rt.refresh(&key, RefreshSet::EMPTY.with(RefreshKind::Status));
        until(&mut rt, "the status", |rt, _| {
            view(rt, &key).is_some_and(|f| !f.is_settled())
        })?;
        let status = started.elapsed();
        until(&mut rt, "the files", |rt, _| {
            view(rt, &key).is_some_and(|f| !f.is_listing())
        })?;
        let listed = started.elapsed();
        until(&mut rt, "the ignored files", settled)?;
        eprintln!(
            "refresh: status {}, files {} after it, ignored files {} after it",
            ms(status),
            ms(listed - status),
            ms(started.elapsed() - status)
        );
    }
    Ok(())
}

/// Opens the file at `path` and prints it, with the time it took.
fn show(rt: &mut Runtime, key: &Path, path: &str, args: &Args) -> Result<()> {
    let started = Instant::now();
    rt.open_in_files(key, path, false);
    until(rt, "the file", |rt, _| {
        view(rt, key).is_some_and(FilesView::is_settled)
    })?;
    if args.time {
        eprintln!("open {path}: {}", ms(started.elapsed()));
    }
    let files = view(rt, key).context("the view closed")?;
    let file = files.file().context("not a path in the repository")?;
    if let Some(error) = file.error() {
        bail!("{error}");
    }
    let kind = files.file_kind().context("nothing was read")?;
    let link = if files.file_is_link() {
        ", a link to"
    } else {
        ""
    };
    match kind {
        OpenKind::Binary { bytes } | OpenKind::TooLarge { bytes } => {
            println!("{path}: {}, {bytes} bytes", kind.id());
        }
        OpenKind::Submodule { oid } => println!("{path}: submodule at {oid}"),
        _ => println!("{path}: {}{link}", kind.id()),
    }
    let Some(text) = file.old_file() else {
        return Ok(());
    };
    let total = usize::try_from(text.line_count())?;
    let rows = args.rows.clone().unwrap_or(0..total);
    for at in rows.start..rows.end.min(total) {
        let line = text.line(u32::try_from(at + 1)?).unwrap_or_default();
        println!("{:>6}  {}", at + 1, display_text(line));
    }
    Ok(())
}
