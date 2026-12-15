//! `stream <root> (<rev> [--compare <left> | --shelf] | --changes) [--rows a..b] [--find <text>]
//! [--case] [--word] [--steps N] [--time]`: All files mode as the app drives it, over
//! one commit (History), Compare's `<left>` against `<rev>` (`working` for
//! the working copy), the shelf `<rev>` names (`stash@{0}`, an oid) or, with
//! `--changes`, Changes' local changes (each card's kind, its commit pick,
//! conflicted files and the line counts' read with its time). It loads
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
use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::config::Config;
use gitbello_core::diff::find::FindQuery;
use gitbello_core::git::CancelToken;
use gitbello_core::highlight::states::StatesStatus;
use gitbello_core::runtime::{
    ChangeStop, DiffSlot, FindSlot, RepoState, Runtime, StreamEntry, StreamFrom, StreamHost,
};

const POLL: Duration = Duration::from_millis(5);
const TIMEOUT: Duration = Duration::from_secs(600);

struct Args {
    root: PathBuf,
    rev: String,
    host: StreamHost,
    /// Compare's left side.
    left: Option<String>,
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
        host: StreamHost::Commit,
        left: None,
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
            "--compare" => {
                parsed.host = StreamHost::Compare;
                parsed.left = Some(args.next().context("--compare needs a left side")?.clone());
            }
            "--shelf" => parsed.host = StreamHost::Shelf,
            "--changes" => parsed.host = StreamHost::Changes,
            other => positional.push(other),
        }
    }
    match (parsed.host, &positional[..]) {
        (StreamHost::Changes, [root]) => parsed.root = PathBuf::from(root),
        (StreamHost::Changes, _) => bail!("stream --changes needs a worktree root"),
        (_, [root, rev]) => {
            parsed.root = PathBuf::from(root);
            parsed.rev = (*rev).to_owned();
        }
        _ => bail!("stream needs a worktree root and a commit"),
    }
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

fn slot(host: StreamHost, file: usize) -> DiffSlot {
    DiffSlot::Stream(host, u32::try_from(file).unwrap_or(u32::MAX))
}

/// Whether file `file`'s card is done loading (loaded or failed), its
/// line states included: they read the old side, which sets the rows
/// after its last hunk.
fn settled(s: &RepoState, host: StreamHost, file: usize) -> bool {
    if let Some(conflict) = s.resolver_in(slot(host, file)) {
        return !conflict.is_loading()
            && (conflict.file().is_some() || conflict.error().is_some())
            && conflict.states_status() != StatesStatus::Loading;
    }
    s.diff_in(slot(host, file)).is_some_and(|d| {
        !d.is_loading()
            && (d.diff().is_some() || d.error().is_some())
            && d.states_status() != StatesStatus::Loading
    })
}

fn path_of(s: &RepoState, host: StreamHost, file: usize) -> String {
    s.stream_list(host)
        .and_then(|l| l.file(file))
        .map_or_else(|| format!("#{file}"), |f| f.path.display().to_string())
}

pub fn run(args: &[String]) -> Result<()> {
    let args = parse(args)?;
    let runner = crate::repo_cmds::runner()?;
    let cancel = CancelToken::new();
    let host = args.host;
    let oid =
        if host == StreamHost::Changes || (host == StreamHost::Compare && args.rev == "working") {
            String::new()
        } else {
            CliBackend::new(runner.clone())
                .resolve(&args.root, &args.rev, &cancel)?
                .with_context(|| format!("no commit {}", args.rev))?
        };
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, runner);
    let key = rt.open(&args.root);
    until(&mut rt, "the repository", |rt| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some())
    })?;

    rt.set_stream(&key, host, true);
    let opened = match host {
        StreamHost::Commit => {
            rt.load_commit(&key, &oid);
            until(&mut rt, "the commit", |rt| {
                rt.repo(&key)
                    .is_some_and(|s| s.commit().is_some_and(|c| c.oid == oid))
            })?
        }
        StreamHost::Compare => {
            let right = if oid.is_empty() {
                CompareSide::WorkingCopy
            } else {
                CompareSide::Rev(oid.clone())
            };
            let left = args.left.clone().unwrap_or_default();
            rt.open_compare(
                &key,
                CompareRequest {
                    left,
                    right,
                    mode: None,
                },
            );
            until(&mut rt, "the comparison", |rt| {
                rt.repo(&key).is_some_and(|s| {
                    s.compare()
                        .is_some_and(|c| !c.is_loading() && c.comparison().is_some())
                })
            })?
        }
        StreamHost::Shelf => {
            rt.set_stream_shelf(&key, Some(&oid));
            rt.load_shelf_files(&key, &oid)
                .context("the repository closed")?;
            until(&mut rt, "the shelf's files", |rt| {
                rt.repo(&key).is_some_and(|s| s.shelf_files(&oid).is_some())
            })?
        }
        StreamHost::Changes => until(&mut rt, "the local changes", |rt| {
            rt.repo(&key).is_some_and(|s| s.stream_list(host).is_some())
        })?,
    };
    // The line counts that size the cards not loaded yet.
    let counted = if host == StreamHost::Changes {
        Some(until(&mut rt, "the line counts", |rt| {
            rt.repo(&key)
                .is_some_and(|s| s.stream_stats_took().is_some())
        })?)
    } else {
        None
    };
    let count = state(&rt, &key)?.stream_entry_count(host);
    let rows = args.rows.start.min(count)..args.rows.end.min(count);
    rt.set_stream_window(&key, host, rows.clone());
    let open: Vec<usize> = {
        let s = state(&rt, &key)?;
        rows.clone()
            .filter_map(|row| match s.stream_entry(host, row) {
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
        rt.repo(&key).is_some_and(|s| {
            s.stream_loading(host) == 0 && open.iter().all(|&f| settled(s, host, f))
        })
    })?;
    println!(
        "{} rows, generation {}",
        count,
        state(&rt, &key)?.stream_generation(host)
    );

    // Each row, and what the per-slot calls give on each loaded card.
    for row in rows.clone() {
        let s = state(&rt, &key)?;
        match s.stream_entry(host, row) {
            Some(StreamEntry::Group(g)) => {
                let name = s
                    .stream_groups(host)
                    .and_then(|r| r.group(g))
                    .map_or_else(String::new, |g| g.name.clone());
                println!("{row:>4}  [{name}]");
            }
            Some(StreamEntry::File {
                file,
                collapsed,
                folded,
            }) => {
                let stat = s
                    .stream_list(host)
                    .and_then(|l| l.file(file))
                    .and_then(|f| f.stat)
                    .map_or_else(
                        || {
                            if host == StreamHost::Commit {
                                "binary"
                            } else {
                                "no counts"
                            }
                            .to_owned()
                        },
                        |(a, d)| format!("+{a} -{d}"),
                    );
                let mut line = format!("{row:>4}  {}  {stat}", path_of(s, host, file));
                if host == StreamHost::Changes {
                    line.push_str(&changes_facts(s, file));
                }
                if folded {
                    line.push_str("  folded");
                }
                if collapsed {
                    line.push_str("  collapsed");
                }
                if let Some(conflict) = s.resolver_in(slot(host, file)) {
                    // A conflicted card: its resolver.
                    match conflict.file() {
                        None if conflict.error().is_some() => line.push_str("  resolver failed"),
                        None => line.push_str("  resolver not read"),
                        Some(f) => line.push_str(&format!(
                            "  resolver {}: {} blocks, {} rows, {} side by side",
                            conflict.kind().id(),
                            f.blocks.len(),
                            conflict.layout().unified.len(),
                            conflict.layout().split.len()
                        )),
                    }
                    println!("{line}");
                    continue;
                }
                match s.diff_in(slot(host, file)) {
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
            .and_then(|s| s.diff_in(slot(host, f)))
            .is_some_and(|d| d.layout().gap_count() > 0)
    });
    if let Some(file) = gapped {
        let before = state(&rt, &key)?
            .diff_in(slot(host, file))
            .map_or(0, |d| d.layout().row_count(false));
        rt.show_whole_diff(&key, slot(host, file), true);
        // Whole file is on at once; its rows come with the old side, which
        // the card may still be reading (with its line states). Done when
        // that side is in, or when its read failed (Whole file goes off).
        until(&mut rt, "the whole file", |rt| {
            rt.repo(&key)
                .and_then(|s| s.diff_in(slot(host, file)))
                .is_some_and(|d| {
                    // An added file has no old side to wait for.
                    let no_old = d.diff().is_some_and(|f| {
                        f.header
                            .old_oid
                            .as_deref()
                            .is_none_or(|o| o.chars().all(|c| c == '0'))
                    });
                    d.error().is_some()
                        || !d.expansion().is_whole()
                        || (!d.is_loading() && (no_old || d.old_file().is_some()))
                })
        })?;
        let after = state(&rt, &key)?
            .diff_in(slot(host, file))
            .map_or(0, |d| d.layout().row_count(false));
        println!(
            "whole file on {}: {before} -> {after} rows",
            path_of(state(&rt, &key)?, host, file)
        );
    }

    // F7 from the top of the first file.
    if let Some(&first) = state(&rt, &key)?.stream_order(host).first() {
        let (mut file, mut from) = (first, StreamFrom::Top);
        let mut stops = Vec::new();
        for _ in 0..args.steps {
            let Some(step) = state(&rt, &key)?.stream_change_step(host, file, from, false, true)
            else {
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
                    rt.stream_reveal(&key, host, step.file);
                    load(&mut rt, &key, host, step.file)?;
                    from = StreamFrom::Arrive;
                    file = step.file;
                    continue;
                }
            };
            file = step.file;
            stops.push(format!(
                "{} {to}",
                path_of(state(&rt, &key)?, host, step.file)
            ));
        }
        println!("F7: {}", stops.join(", "));
    }

    if let Some(text) = &args.find {
        let Some(query) = FindQuery::new(text, args.case, args.word) else {
            bail!("nothing to find");
        };
        rt.set_stream_find(&key, host, Some(query));
        let counted = until(&mut rt, "the Find count", |rt| {
            rt.repo(&key)
                .and_then(|s| s.stream_find_info(host))
                .is_some_and(|i| i.done)
        })?;
        let info = state(&rt, &key)?
            .stream_find_info(host)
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
            println!(
                "  read alone: {} ({why})",
                path_of(state(&rt, &key)?, host, file)
            );
        }
        if let Some(&first) = state(&rt, &key)?.stream_order(host).first() {
            let (mut file, mut from) = (first, StreamFrom::Top);
            // The current match's side and the column just past its start,
            // as the app steps from it.
            let (mut side, mut column) = (0, None);
            let mut steps = Vec::new();
            for _ in 0..args.steps {
                let Some(step) =
                    state(&rt, &key)?.stream_find_step(host, file, from, side, column, false, true)
                else {
                    break;
                };
                file = step.file;
                let index = match step.index {
                    Some(index) => index,
                    None => {
                        rt.stream_reveal(&key, host, step.file);
                        load(&mut rt, &key, host, step.file)?;
                        from = StreamFrom::Arrive;
                        (side, column) = (0, None);
                        continue;
                    }
                };
                let s = state(&rt, &key)?;
                let ordinal = s
                    .stream_find_ordinal(host, file, index, false)
                    .map_or_else(|| "?".to_owned(), |o| (o + 1).to_string());
                let (row, at) = s
                    .with_found(FindSlot::Diff(slot(host, file)), false, |found, rows| {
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
                    path_of(s, host, file)
                ));
            }
            println!("find steps: {}", steps.join(", "));
        }
    }

    let s = state(&rt, &key)?;
    let (files, bytes) = s.stream_kept(host);
    println!("kept: {files} cards, {} KB", bytes / 1024);
    if args.time {
        println!("# list {opened:?}, window loaded {loaded:?}");
        if let (Some(counted), Some(took)) = (counted, s.stream_stats_took()) {
            println!("# line counts read in {took:?} ({counted:?} polled)");
        }
        let resolvers = open
            .iter()
            .filter(|&&f| s.resolver_in(slot(host, f)).is_some())
            .count();
        if host == StreamHost::Changes {
            // What a status refresh costs with the window's cards (and their
            // resolvers) read again, against one with All files off; each
            // the median of five.
            let with = median_refresh(&mut rt, &key)?;
            rt.set_stream(&key, host, false);
            let without = median_refresh(&mut rt, &key)?;
            println!(
                "# status refresh: {with:?} with {resolvers} resolvers loaded, {without:?} with All files off"
            );
        }
    }
    Ok(())
}

/// The median of five status refreshes' times.
fn median_refresh(rt: &mut Runtime, key: &Path) -> Result<Duration> {
    let mut times = (0..5)
        .map(|_| refresh_time(rt, key))
        .collect::<Result<Vec<_>>>()?;
    times.sort();
    Ok(times[2])
}

/// How long a status refresh takes until every job it started is done.
fn refresh_time(rt: &mut Runtime, key: &Path) -> Result<Duration> {
    use gitbello_core::jobs::{RefreshKind, RefreshSet};
    until(rt, "a quiet moment", |rt| rt.pending_jobs() == 0)?;
    let start = Instant::now();
    rt.refresh(key, RefreshSet::EMPTY.with(RefreshKind::Status));
    until(rt, "the refresh", |rt| rt.pending_jobs() == 0)?;
    Ok(start.elapsed())
}

/// A Changes card's kind, its row guess, its commit pick and whether it is
/// conflicted.
fn changes_facts(s: &RepoState, file: usize) -> String {
    let Some(info) = s
        .stream_list(StreamHost::Changes)
        .and_then(|l| l.file(file))
    else {
        return String::new();
    };
    let mut out = format!("  {:?}", info.target.kind);
    if let (None, Some(rows)) = (info.stat, info.rows) {
        out.push_str(&format!(" ~{rows} rows"));
    }
    if info.conflicted {
        out.push_str("  conflicted");
    } else {
        out.push_str(&format!("  pick {}", s.selection().state(&info.path).id()));
    }
    let picks = s.line_picks(slot(StreamHost::Changes, file));
    if !picks.is_empty() {
        out.push_str(&format!(" ({} pickable lines)", picks.len()));
    }
    out
}

/// Waits for file `file`'s card after a reveal (the window moved to it).
fn load(rt: &mut Runtime, key: &Path, host: StreamHost, file: usize) -> Result<()> {
    let row = state(rt, key)?
        .stream_entry_of_file(host, file)
        .unwrap_or(0);
    rt.set_stream_window(key, host, row..row + 1);
    until(rt, "a revealed card", |rt| {
        rt.repo(key).is_some_and(|s| settled(s, host, file))
    })?;
    Ok(())
}
