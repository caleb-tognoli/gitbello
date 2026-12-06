//! `stream <root> <rev> [--rows a..b] [--find <text>] [--case] [--word] [--steps N] [--time]`:
//! History's All files mode over one commit, as the app drives it. It loads
//! the cards of `--rows` (default 0..50), prints a line per row with what
//! each card's per-slot calls give (rows unified and side by side, Whole
//! file, pictures, the Markdown preview), then F7's first stops and, with
//! `--find`, the count over every file (processes, the files read alone and
//! why) and its first steps. Read-only.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::config::Config;
use gitbello_core::diff::find::FindQuery;
use gitbello_core::git::CancelToken;
use gitbello_core::highlight::states::StatesStatus;
use gitbello_core::runtime::{
    ChangeStop, DiffSlot, FindSlot, RepoState, Runtime, StreamEntry, StreamFrom,
};

const POLL: Duration = Duration::from_millis(5);
const TIMEOUT: Duration = Duration::from_secs(600);

struct Args {
    root: PathBuf,
    rev: String,
    rows: std::ops::Range<usize>,
    find: Option<String>,
    case: bool,
    word: bool,
    steps: usize,
    time: bool,
}

fn parse(args: &[String]) -> Result<Args> {
    let mut positional = Vec::new();
    let mut parsed = Args {
        root: PathBuf::new(),
        rev: String::new(),
        rows: 0..50,
        find: None,
        case: false,
        word: false,
        steps: 8,
        time: false,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--rows" => {
                let range = args.next().context("--rows needs a..b")?;
                let (a, b) = range.split_once("..").context("--rows needs a..b")?;
                parsed.rows = a.parse()?..b.parse()?;
            }
            "--find" => parsed.find = Some(args.next().context("--find needs a text")?.clone()),
            "--case" => parsed.case = true,
            "--word" => parsed.word = true,
            "--steps" => parsed.steps = args.next().context("--steps needs N")?.parse()?,
            "--time" => parsed.time = true,
            other => positional.push(other),
        }
    }
    let [root, rev] = positional[..] else {
        bail!("stream needs a worktree root and a commit");
    };
    parsed.root = PathBuf::from(root);
    parsed.rev = rev.to_owned();
    Ok(parsed)
}

/// Polls until `done` holds; returns how long that took.
fn until(rt: &mut Runtime, what: &str, mut done: impl FnMut(&Runtime) -> bool) -> Result<Duration> {
    let started = Instant::now();
    loop {
        rt.poll();
        if done(rt) {
            return Ok(started.elapsed());
        }
        if started.elapsed() > TIMEOUT {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
}

fn state<'a>(rt: &'a Runtime, key: &Path) -> Result<&'a RepoState> {
    rt.repo(key).context("the repository closed")
}

fn slot(file: usize) -> DiffSlot {
    DiffSlot::Stream(u32::try_from(file).unwrap_or(u32::MAX))
}

/// Whether file `file`'s card is done loading (loaded or failed), its
/// line states included: they read the old side, which sets the rows
/// after its last hunk.
fn settled(s: &RepoState, file: usize) -> bool {
    s.diff_in(slot(file)).is_some_and(|d| {
        !d.is_loading()
            && (d.diff().is_some() || d.error().is_some())
            && d.states_status() != StatesStatus::Loading
    })
}

fn path_of(s: &RepoState, file: usize) -> String {
    s.commit()
        .and_then(|c| c.files.get(file))
        .map_or_else(|| format!("#{file}"), |f| f.path.display().to_string())
}

pub fn run(args: &[String]) -> Result<()> {
    let args = parse(args)?;
    let runner = crate::repo_cmds::runner()?;
    let cancel = CancelToken::new();
    let oid = CliBackend::new(runner.clone())
        .resolve(&args.root, &args.rev, &cancel)?
        .with_context(|| format!("no commit {}", args.rev))?;
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, runner);
    let key = rt.open(&args.root);
    until(&mut rt, "the repository", |rt| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some())
    })?;

    rt.set_stream(&key, true);
    rt.load_commit(&key, &oid);
    let opened = until(&mut rt, "the commit", |rt| {
        rt.repo(&key)
            .is_some_and(|s| s.commit().is_some_and(|c| c.oid == oid))
    })?;
    let count = state(&rt, &key)?.stream_entry_count();
    let rows = args.rows.start.min(count)..args.rows.end.min(count);
    rt.set_stream_window(&key, rows.clone());
    let open: Vec<usize> = {
        let s = state(&rt, &key)?;
        rows.clone()
            .filter_map(|row| match s.stream_entry(row) {
                Some(StreamEntry::File {
                    file,
                    collapsed: false,
                    ..
                }) => Some(file),
                _ => None,
            })
            .collect()
    };
    let loaded = until(&mut rt, "the window's cards", |rt| {
        rt.repo(&key)
            .is_some_and(|s| s.stream_loading() == 0 && open.iter().all(|&f| settled(s, f)))
    })?;
    println!(
        "{} rows, generation {}",
        count,
        state(&rt, &key)?.stream_generation()
    );

    // Each row, and what the per-slot calls give on each loaded card.
    for row in rows.clone() {
        let s = state(&rt, &key)?;
        match s.stream_entry(row) {
            Some(StreamEntry::Group(g)) => {
                let name = s
                    .commit_rows()
                    .group(g)
                    .map_or_else(String::new, |g| g.name.clone());
                println!("{row:>4}  [{name}]");
            }
            Some(StreamEntry::File {
                file,
                collapsed,
                folded,
            }) => {
                let stat = s
                    .commit()
                    .and_then(|c| c.files.get(file))
                    .and_then(|f| f.stat)
                    .map_or_else(|| "binary".to_owned(), |(a, d)| format!("+{a} -{d}"));
                let mut line = format!("{row:>4}  {}  {stat}", path_of(s, file));
                if folded {
                    line.push_str("  folded");
                }
                if collapsed {
                    line.push_str("  collapsed");
                }
                match s.diff_in(slot(file)) {
                    None => line.push_str("  not loaded"),
                    Some(d) if d.error().is_some() => line.push_str("  failed"),
                    Some(d) => {
                        let layout = d.layout();
                        line.push_str(&format!(
                            "  {} rows, {} side by side, {} gaps",
                            layout.row_count(false),
                            layout.row_count(true),
                            layout.gap_count()
                        ));
                        if d.images().is_some() {
                            line.push_str(", pictures");
                        }
                        if d.markdown().is_some() {
                            line.push_str(&format!(
                                ", preview {} rows",
                                d.preview_layout().rows().len()
                            ));
                        }
                    }
                }
                println!("{line}");
            }
            None => {}
        }
    }

    // Whole file on the first loaded card with a gap: a per-slot call.
    let gapped = open.iter().copied().find(|&f| {
        rt.repo(&key)
            .and_then(|s| s.diff_in(slot(f)))
            .is_some_and(|d| d.layout().gap_count() > 0)
    });
    if let Some(file) = gapped {
        let before = state(&rt, &key)?
            .diff_in(slot(file))
            .map_or(0, |d| d.layout().row_count(false));
        rt.show_whole_diff(&key, slot(file), true);
        // Whole file is on at once; its rows come with the old side, which
        // the card may still be reading (with its line states). Done when
        // that side is in, or when its read failed (Whole file goes off).
        until(&mut rt, "the whole file", |rt| {
            rt.repo(&key)
                .and_then(|s| s.diff_in(slot(file)))
                .is_some_and(|d| {
                    d.error().is_some()
                        || !d.expansion().is_whole()
                        || (d.old_file().is_some() && !d.is_loading())
                })
        })?;
        let after = state(&rt, &key)?
            .diff_in(slot(file))
            .map_or(0, |d| d.layout().row_count(false));
        println!(
            "whole file on {}: {before} -> {after} rows",
            path_of(state(&rt, &key)?, file)
        );
    }

    // F7 from the top of the first file.
    if let Some(&first) = state(&rt, &key)?.stream_order().first() {
        let (mut file, mut from) = (first, StreamFrom::Top);
        let mut stops = Vec::new();
        for _ in 0..args.steps {
            let Some(step) = state(&rt, &key)?.stream_change_step(file, from, false, true) else {
                break;
            };
            let to = match step.to {
                ChangeStop::Row(row) => {
                    from = StreamFrom::Row(row);
                    format!("row {row}")
                }
                ChangeStop::Top => {
                    from = StreamFrom::Top;
                    "top".to_owned()
                }
                ChangeStop::Load => {
                    rt.stream_reveal(&key, step.file);
                    load(&mut rt, &key, step.file)?;
                    from = StreamFrom::Arrive;
                    file = step.file;
                    continue;
                }
            };
            file = step.file;
            stops.push(format!("{} {to}", path_of(state(&rt, &key)?, step.file)));
        }
        println!("F7: {}", stops.join(", "));
    }

    if let Some(text) = &args.find {
        let Some(query) = FindQuery::new(text, args.case, args.word) else {
            bail!("nothing to find");
        };
        rt.set_stream_find(&key, Some(query));
        let counted = until(&mut rt, "the Find count", |rt| {
            rt.repo(&key)
                .and_then(RepoState::stream_find_info)
                .is_some_and(|i| i.done)
        })?;
        let info = state(&rt, &key)?
            .stream_find_info()
            .context("the Find count stopped")?;
        println!(
            "find: {} matches{} in {} files, {} over the size limit, {} git processes, took {:?} ({counted:?} polled)",
            info.total,
            if info.capped { " (capped)" } else { "" },
            info.files,
            info.too_large,
            info.processes,
            info.took.unwrap_or_default(),
        );
        for (file, why) in &info.fallbacks {
            let file = usize::try_from(*file).unwrap_or(usize::MAX);
            println!("  read alone: {} ({why})", path_of(state(&rt, &key)?, file));
        }
        if let Some(&first) = state(&rt, &key)?.stream_order().first() {
            let (mut file, mut from) = (first, StreamFrom::Top);
            // The current match's side and the column just past its start,
            // as the app steps from it.
            let (mut side, mut column) = (0, None);
            let mut steps = Vec::new();
            for _ in 0..args.steps {
                let Some(step) =
                    state(&rt, &key)?.stream_find_step(file, from, side, column, false, true)
                else {
                    break;
                };
                file = step.file;
                let index = match step.index {
                    Some(index) => index,
                    None => {
                        rt.stream_reveal(&key, step.file);
                        load(&mut rt, &key, step.file)?;
                        from = StreamFrom::Arrive;
                        (side, column) = (0, None);
                        continue;
                    }
                };
                let s = state(&rt, &key)?;
                let ordinal = s
                    .stream_find_ordinal(file, index, false)
                    .map_or_else(|| "?".to_owned(), |o| (o + 1).to_string());
                let (row, at) = s
                    .with_found(FindSlot::Diff(slot(file)), false, |found, rows| {
                        let m = found.get(index)?;
                        let placed = found.locate(rows, index)?;
                        Some((placed.row, (m.side, m.start + 1)))
                    })
                    .flatten()
                    .unwrap_or((0, (0, 0)));
                from = StreamFrom::Row(row);
                (side, column) = (at.0, Some(at.1));
                steps.push(format!(
                    "{ordinal}/{} {} row {row}",
                    info.total,
                    path_of(s, file)
                ));
            }
            println!("find steps: {}", steps.join(", "));
        }
    }

    let s = state(&rt, &key)?;
    let (files, bytes) = s.stream_kept();
    println!("kept: {files} cards, {} KB", bytes / 1024);
    if args.time {
        println!("# commit {opened:?}, window loaded {loaded:?}");
    }
    Ok(())
}

/// Waits for file `file`'s card after a reveal (the window moved to it).
fn load(rt: &mut Runtime, key: &Path, file: usize) -> Result<()> {
    let row = state(rt, key)?.stream_entry_of_file(file).unwrap_or(0);
    rt.set_stream_window(key, row..row + 1);
    until(rt, "a revealed card", |rt| {
        rt.repo(key).is_some_and(|s| settled(s, file))
    })?;
    Ok(())
}
