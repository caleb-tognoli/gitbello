//! `file-tree <root> (--changes [--ignored] | --commit <rev> | --compare
//! <left> <right|--working> | --shelf <n>) [--filter <text>] [--fold
//! <pattern>]... [--close <folder>]... [--list] [--time]`: a file list's
//! rows as the app shows them with the list's tree mode on (`--list`: off),
//! one per line, indented by depth. `--fold` adds a Folded files group
//! "Folded" with those patterns; `--close` closes a folder among the files
//! (block `files`); `--time` prints how long the tree took to build.
//! Read-only; the config stays in memory.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::changes::ChangeFilter;
use gitbello_core::compare::{CompareRequest, CompareSide};
use gitbello_core::config::Config;
use gitbello_core::file_tree::{ClosedFolders, FileTree, TreeBlock, TreeList, TreeRow};
use gitbello_core::folded::{FoldGroup, FoldedRows};
use gitbello_core::git::CancelToken;
use gitbello_core::runtime::{RepoState, Runtime, RuntimeEvent};

const POLL: Duration = Duration::from_millis(5);
const TIMEOUT: Duration = Duration::from_secs(120);

enum Source {
    Changes,
    Commit(String),
    Compare(String, CompareSide),
    Shelf(usize),
}

struct Args {
    root: PathBuf,
    source: Source,
    ignored: bool,
    filter: String,
    fold: Vec<String>,
    close: Vec<String>,
    tree: bool,
    time: bool,
}

fn parse(args: &[String]) -> Result<Args> {
    let mut root = None;
    let mut source = None;
    let mut parsed = Args {
        root: PathBuf::new(),
        source: Source::Changes,
        ignored: false,
        filter: String::new(),
        fold: Vec::new(),
        close: Vec::new(),
        tree: true,
        time: false,
    };
    let mut args = args.iter();
    let next = |what: &str, args: &mut std::slice::Iter<String>| {
        args.next()
            .cloned()
            .with_context(|| format!("{what} needs a value"))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--changes" => source = Some(Source::Changes),
            "--commit" => source = Some(Source::Commit(next("--commit", &mut args)?)),
            "--compare" => {
                let left = next("--compare", &mut args)?;
                let right = next("--compare", &mut args)?;
                let right = if right == "--working" {
                    CompareSide::WorkingCopy
                } else {
                    CompareSide::Rev(right)
                };
                source = Some(Source::Compare(left, right));
            }
            "--shelf" => source = Some(Source::Shelf(next("--shelf", &mut args)?.parse()?)),
            "--ignored" => parsed.ignored = true,
            "--filter" => parsed.filter = next("--filter", &mut args)?,
            "--fold" => parsed.fold.push(next("--fold", &mut args)?),
            "--close" => parsed.close.push(next("--close", &mut args)?),
            "--list" => parsed.tree = false,
            "--time" => parsed.time = true,
            other if root.is_none() && !other.starts_with("--") => {
                root = Some(PathBuf::from(other));
            }
            other => bail!("file-tree: unknown argument {other}"),
        }
    }
    parsed.root = root.context("file-tree needs a worktree root")?;
    parsed.source = source.unwrap_or(Source::Changes);
    Ok(parsed)
}

fn until(rt: &mut Runtime, what: &str, mut done: impl FnMut(&Runtime) -> bool) -> Result<()> {
    let started = Instant::now();
    loop {
        rt.poll();
        if done(rt) {
            return Ok(());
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

pub fn run(args: &[String]) -> Result<()> {
    let args = parse(args)?;
    let runner = crate::repo_cmds::runner()?;
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    if !args.fold.is_empty() {
        let patterns: Vec<&str> = args.fold.iter().map(String::as_str).collect();
        config.folded_files = vec![FoldGroup::new("Folded", &patterns)];
    }
    let list = match args.source {
        Source::Changes => TreeList::Changes,
        Source::Commit(_) => TreeList::Commit,
        Source::Compare(..) => TreeList::Compare,
        Source::Shelf(_) => TreeList::Shelf,
    };
    config.file_tree.set(list, args.tree);
    let mut rt = Runtime::with_runner(config, None, runner);
    let key = rt.open(&args.root);
    until(&mut rt, "the repository", |rt| {
        rt.repo(&key)
            .is_some_and(|s| s.status().is_some() && s.refs().is_some() && s.stashes().is_some())
    })?;

    let mut shelf = None;
    match &args.source {
        Source::Changes => {
            rt.set_change_filter(
                &key,
                ChangeFilter {
                    text: args.filter.clone(),
                    ignored: args.ignored,
                    ..ChangeFilter::default()
                },
            );
            if args.ignored {
                until(&mut rt, "the ignore rules", |rt| {
                    rt.ignore_rules(&key).is_some()
                })?;
            }
        }
        Source::Commit(rev) => {
            let oid = CliBackend::new(crate::repo_cmds::runner()?)
                .resolve(&args.root, rev, &CancelToken::new())?
                .with_context(|| format!("no commit {rev}"))?;
            rt.load_commit(&key, &oid);
            until(&mut rt, "the commit", |rt| {
                rt.repo(&key)
                    .is_some_and(|s| s.commit().is_some_and(|c| c.oid == oid))
            })?;
        }
        Source::Compare(left, right) => {
            rt.open_compare(
                &key,
                CompareRequest {
                    left: left.clone(),
                    right: right.clone(),
                    mode: None,
                },
            );
            until(&mut rt, "the comparison", |rt| {
                rt.repo(&key)
                    .and_then(RepoState::compare)
                    .is_some_and(|c| !c.is_loading() && c.comparison().is_some())
            })?;
            if let Some(error) = state(&rt, &key)?.compare().and_then(|c| c.error()) {
                bail!("compare failed: {error}");
            }
            rt.set_compare_filter(&key, &args.filter);
        }
        Source::Shelf(n) => {
            let oid = state(&rt, &key)?
                .shelves()
                .get(*n)
                .with_context(|| format!("no shelf {n}"))?
                .oid
                .clone();
            rt.load_shelf_files(&key, &oid).context("load the shelf")?;
            let wanted = oid.clone();
            until(&mut rt, "the shelf's files", |rt| {
                rt.repo(&key)
                    .is_some_and(|s| s.shelf_files(&wanted).is_some())
            })?;
            shelf = Some(oid);
        }
    }
    for folder in &args.close {
        rt.set_tree_folder_open(
            &key,
            list,
            shelf.as_deref(),
            &TreeBlock::Files,
            folder,
            false,
        );
    }
    // Drain what the calls above queued.
    let _: Vec<RuntimeEvent> = rt.poll();

    let s = state(&rt, &key)?;
    let none = FoldedRows::default();
    let folded = s.folded_rows(list).unwrap_or(&none);
    let tree = s
        .file_tree(list, shelf.as_deref())
        .context("the list has no rows")?;
    let path_of = |item: usize| -> Option<&Path> { s.tree_item_path(list, shelf.as_deref(), item) };
    let folders = tree.folders().len();
    println!(
        "{} {} rows, {} folders{}",
        list.id(),
        tree.len(),
        folders,
        if tree.is_tree() { "" } else { " (list mode)" }
    );
    for (row, entry) in tree.rows().iter().enumerate() {
        let indent = "  ".repeat(tree.depth(row));
        let text = match *entry {
            TreeRow::Item(i) => path_of(i).map_or_else(
                || format!("#{i}"),
                |p| {
                    let path = p.display().to_string();
                    match (tree.is_tree(), p.file_name()) {
                        (true, Some(name)) => format!("{}  ({path})", name.to_string_lossy()),
                        _ => path,
                    }
                },
            ),
            TreeRow::Group(g) => folded.group(g).map_or_else(String::new, |g| {
                let state = if g.open { "open" } else { "closed" };
                format!("[{} {} {state}]", g.name, g.items.len())
            }),
            TreeRow::Folder(f) => {
                let f = &tree.folders()[f];
                let mark = if f.open { "▾" } else { "▸" };
                format!(
                    "{mark} {}/  {} files  [{}]",
                    f.name,
                    f.items.len(),
                    f.block.id()
                )
            }
        };
        println!("{row:>5}  {indent}{text}");
    }
    if args.time {
        // A shelf's tree is built on its files in order (no groups).
        let shelf_rows = shelf
            .as_deref()
            .and_then(|oid| s.shelf_files(oid))
            .map(|files| FoldedRows::plain(0..files.len()));
        let base = shelf_rows.as_ref().unwrap_or(folded);
        let started = Instant::now();
        let built = FileTree::build(base, path_of, &ClosedFolders::default(), true);
        eprintln!(
            "tree build: {} rows, {} folders in {:.2} ms",
            built.len(),
            built.folders().len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok(())
}
