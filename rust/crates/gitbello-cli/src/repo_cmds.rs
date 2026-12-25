//! Repository read commands: status, refs, worktrees, stashes, diff,
//! compare, op-state, watch and config.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::compare::{CompareMode, CompareRequest, CompareSide};
use gitbello_core::config::Config;
use gitbello_core::diff::{
    display_text, DiffContent, DiffKind, DiffTarget, LineKind, LARGE_DIFF_BYTES,
};
use gitbello_core::git::{CancelToken, CommandOutcome, GitRunner};
use gitbello_core::paths;
use gitbello_core::repo::{Change, FileChange, FileState, Head, RefKind};
use gitbello_core::watch::{RepoWatcher, WatchTarget, DEFAULT_DEBOUNCE};

/// A titled group of items selected by a predicate.
type Section<T> = (&'static str, fn(&T) -> bool);

/// The configured git (settings override) or the one on `PATH`.
pub fn runner() -> Result<GitRunner> {
    let config = match paths::config_file() {
        Some(file) => Config::load(&file).with_context(|| format!("loading {}", file.display()))?,
        None => Config::default(),
    };
    Ok(GitRunner::from_override(config.git_path.as_deref())?)
}

fn repo_arg(args: &[String], command: &str) -> Result<PathBuf> {
    match args {
        [path] => Ok(PathBuf::from(path)),
        _ => bail!("{command} needs exactly one repository path"),
    }
}

pub fn backend() -> Result<CliBackend> {
    Ok(CliBackend::new(runner()?))
}

/// Prints the git commands a CLI command ran, when `GITBELLO_LOG` is set.
pub fn print_command_log(backend: &CliBackend) {
    if std::env::var_os("GITBELLO_LOG").is_none() {
        return;
    }
    for record in backend.runner().log().records_since(0) {
        let outcome = match record.outcome {
            CommandOutcome::Succeeded => "ok".to_owned(),
            CommandOutcome::Failed(kind) => format!("failed: {kind}"),
            CommandOutcome::Cancelled => "cancelled".to_owned(),
        };
        eprintln!(
            "git {}  ({:.1} ms, {outcome})",
            record.command,
            record.duration.as_secs_f64() * 1e3
        );
    }
}

pub fn status(args: &[String]) -> Result<()> {
    let time = args.iter().any(|a| a == "--time");
    let rest: Vec<String> = args.iter().filter(|a| *a != "--time").cloned().collect();
    let repo = repo_arg(&rest, "status")?;
    let backend = backend()?;
    let cancel = CancelToken::new();
    let started = std::time::Instant::now();
    let mut status = backend.status(&repo, &cancel)?;
    let read = started.elapsed();
    // Files moved without `git mv` pair as in Changes.
    backend.pair_moves(&repo, &mut status, &cancel)?;
    if time {
        eprintln!(
            "status {} ms · move pairing {} ms",
            read.as_millis(),
            (started.elapsed() - read).as_millis()
        );
    }
    let head = match &status.head {
        Head::Branch(name) => format!("On branch {name}"),
        Head::Detached => "HEAD detached".to_owned(),
        Head::Unknown => "HEAD unknown".to_owned(),
    };
    let commit = status
        .oid
        .as_deref()
        .map_or("no commits yet".to_owned(), |oid| {
            oid.chars().take(7).collect()
        });
    let upstream = status.upstream.as_ref().map_or(String::new(), |up| {
        format!(" · {up} ↑{} ↓{}", status.ahead, status.behind)
    });
    println!(
        "{head} ({commit}){upstream} · {} stash(es)",
        status.stash_count
    );

    let groups: [Section<FileChange>; 4] = [
        ("Conflicts", |c| matches!(c.state, FileState::Unmerged(_))),
        ("Staged", FileChange::is_staged),
        (
            "Unstaged",
            |c| matches!(c.state, FileState::Tracked { worktree, .. } if worktree != Change::Unmodified),
        ),
        ("Untracked", |c| c.state == FileState::Untracked),
    ];
    for (title, filter) in groups {
        let items: Vec<&FileChange> = status.changes.iter().filter(|c| filter(c)).collect();
        if items.is_empty() {
            continue;
        }
        println!("{title}:");
        for change in items {
            let from = change
                .original_path
                .as_ref()
                .map_or(String::new(), |p| format!(" <- {}", p.display()));
            let sub = if change.submodule { " (submodule)" } else { "" };
            println!(
                "  {:<14} {}{from}{sub}",
                describe(change.state),
                change.path.display()
            );
        }
    }
    if status.is_clean() {
        println!("Nothing to commit, working tree clean");
    }
    print_command_log(&backend);
    Ok(())
}

fn describe(state: FileState) -> String {
    match state {
        FileState::Tracked { index, worktree } => {
            let side = |c: Change| match c {
                Change::Unmodified => "",
                Change::Modified => "modified",
                Change::TypeChanged => "typechange",
                Change::Added => "added",
                Change::Deleted => "deleted",
                Change::Renamed => "renamed",
                Change::Copied => "copied",
            };
            match (side(index), side(worktree)) {
                (i, "") => i.to_owned(),
                ("", w) => w.to_owned(),
                (i, w) => format!("{i}+{w}"),
            }
        }
        FileState::Unmerged(conflict) => format!("{conflict:?}"),
        FileState::Untracked => "untracked".to_owned(),
        FileState::Ignored => "ignored".to_owned(),
    }
}

pub fn refs(args: &[String]) -> Result<()> {
    let repo = repo_arg(args, "refs")?;
    let backend = backend()?;
    let refs = backend.refs(&repo, &CancelToken::new())?;
    let sections: [Section<RefKind>; 4] = [
        ("Branches", |k| *k == RefKind::Branch),
        ("Remote branches", |k| {
            matches!(k, RefKind::RemoteBranch { .. })
        }),
        ("Tags", |k| *k == RefKind::Tag),
        ("Other", |k| matches!(k, RefKind::Stash | RefKind::Other)),
    ];
    for (title, filter) in sections {
        let items: Vec<_> = refs.iter().filter(|r| filter(&r.kind)).collect();
        if items.is_empty() {
            continue;
        }
        println!("{title}:");
        for r in items {
            let mut notes = Vec::new();
            if let Some(up) = &r.upstream {
                let up = up.strip_prefix("refs/remotes/").unwrap_or(up);
                if r.tracking.gone {
                    notes.push(format!("{up}: gone"));
                } else {
                    notes.push(format!("{up} ↑{} ↓{}", r.tracking.ahead, r.tracking.behind));
                }
            }
            if let Some(target) = &r.symref_target {
                notes.push(format!("-> {target}"));
            }
            if let Some(wt) = &r.worktree {
                notes.push(format!("worktree {}", wt.display()));
            }
            if r.peeled.is_some() {
                notes.push("annotated".to_owned());
            }
            let head = if r.is_head { "*" } else { " " };
            let notes = if notes.is_empty() {
                String::new()
            } else {
                format!("  [{}]", notes.join(", "))
            };
            println!(
                "{head} {:<40} {}{notes}",
                r.short_name,
                &r.commit()[..7.min(r.commit().len())]
            );
        }
    }
    print_command_log(&backend);
    Ok(())
}

pub fn worktrees(args: &[String]) -> Result<()> {
    let repo = repo_arg(args, "worktrees")?;
    let backend = backend()?;
    for wt in backend.worktrees(&repo, &CancelToken::new())? {
        let what = if wt.bare {
            "(bare)".to_owned()
        } else if wt.detached {
            format!(
                "(detached at {})",
                wt.head
                    .as_deref()
                    .unwrap_or("?")
                    .chars()
                    .take(7)
                    .collect::<String>()
            )
        } else {
            wt.branch_name().unwrap_or("(no branch)").to_owned()
        };
        let mut flags = Vec::new();
        if wt.is_main {
            flags.push("main".to_owned());
        }
        if let Some(reason) = &wt.locked {
            flags.push(if reason.is_empty() {
                "locked".into()
            } else {
                format!("locked: {reason}")
            });
        }
        if let Some(reason) = &wt.prunable {
            flags.push(format!("prunable: {reason}"));
        }
        let flags = if flags.is_empty() {
            String::new()
        } else {
            format!("  [{}]", flags.join(", "))
        };
        println!("{}  {what}{flags}", wt.path.display());
    }
    print_command_log(&backend);
    Ok(())
}

pub fn diff(args: &[String]) -> Result<()> {
    let mut positional = Vec::new();
    let mut kind = DiffKind::Unstaged;
    let mut full = false;
    let mut counts = false;
    for arg in args {
        match arg.as_str() {
            "--staged" => kind = DiffKind::Staged,
            "--untracked" => kind = DiffKind::Untracked,
            "--full" => full = true,
            "--counts" => counts = true,
            other => positional.push(other),
        }
    }
    let [root, file] = positional[..] else {
        bail!("diff needs a worktree root and a file path");
    };
    let backend = backend()?;
    let target = DiffTarget {
        kind,
        path: PathBuf::from(file),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    };
    let limit = (!full).then_some(LARGE_DIFF_BYTES);
    let started = std::time::Instant::now();
    let diff = backend.diff(Path::new(root), &target, limit, &CancelToken::new())?;
    let elapsed = started.elapsed();
    println!("# {:?}", diff.header.change());
    if let Some(from) = diff.header.original_path() {
        let similarity = diff.header.similarity.map(|s| format!(" ({s}% similar)"));
        println!("# from {from}{}", similarity.unwrap_or_default());
    }
    for note in diff.header.notes() {
        println!("# {note}");
    }
    match diff.content {
        DiffContent::Binary { old_size, new_size } => {
            println!("# binary: {old_size:?} -> {new_size:?} bytes");
        }
        DiffContent::TooLarge { bytes } => println!("# too large: over {bytes} bytes (--full)"),
        DiffContent::Text | DiffContent::Combined => {}
    }
    if counts {
        // Every count, whatever the lists say: words and characters of any
        // text diff, timed.
        let rules = gitbello_core::diff::counts::CountRules::new(&["*"], &["*"], &["*"]);
        let started = std::time::Instant::now();
        let shown = rules.counts(&target.path, &diff);
        let counted = started.elapsed();
        println!("lines +{} -{}", diff.additions, diff.deletions);
        for (unit, count) in [("words", shown.words), ("chars", shown.chars)] {
            match count {
                Some(c) => println!(
                    "{unit} {}+{} -{}",
                    if c.estimate { "~" } else { "" },
                    c.added,
                    c.removed
                ),
                None => println!("{unit} not counted (not a text diff)"),
            }
        }
        eprintln!(
            "{} lines, loaded and parsed in {:.1} ms, counted in {:.1} ms",
            diff.line_count(),
            elapsed.as_secs_f64() * 1e3,
            counted.as_secs_f64() * 1e3
        );
        print_command_log(&backend);
        return Ok(());
    }
    let number = |n: Option<u32>| n.map_or_else(String::new, |n| n.to_string());
    for line in diff.lines(0, usize::MAX) {
        let mark = match line.kind {
            LineKind::Hunk => "",
            LineKind::Context => " ",
            LineKind::Added => "+",
            LineKind::Removed => "-",
        };
        println!(
            "{:>6} {:>6} {mark}{}{}",
            number(line.old_line),
            number(line.new_line),
            display_text(line.text),
            if line.no_newline {
                "  (no newline)"
            } else {
                ""
            }
        );
    }
    eprintln!(
        "{} lines, +{} -{}, loaded and parsed in {:.1} ms",
        diff.line_count(),
        diff.additions,
        diff.deletions,
        elapsed.as_secs_f64() * 1e3
    );
    print_command_log(&backend);
    Ok(())
}

/// `patch <root> --out <file> (--commits <oid>... | <base> <right|--working>
/// [--file <path>]...)`: writes a patch as Save as patch does, and prints its
/// size and time.
pub fn patch(args: &[String]) -> Result<()> {
    use gitbello_core::patch::PatchSource;
    let mut positional = Vec::new();
    let mut out = None;
    let mut commits = None;
    let mut working = false;
    let mut paths = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(iter.next().context("--out needs a file")?)),
            "--commits" => commits = Some(Vec::new()),
            "--working" => working = true,
            "--file" => paths.push(PathBuf::from(iter.next().context("--file needs a path")?)),
            other => match commits.as_mut() {
                Some(list) => list.push(other.to_owned()),
                None => positional.push(other.to_owned()),
            },
        }
    }
    let out = out.context("patch needs --out <file>")?;
    let root = positional
        .first()
        .context("patch needs a worktree root")?
        .clone();
    let source = match commits {
        Some(oids) if oids.is_empty() => bail!("--commits needs at least one commit"),
        Some(oids) => PatchSource::Commits(oids),
        None => match (&positional[1..], working) {
            ([base], true) => PatchSource::Diff {
                base: base.clone(),
                right: None,
                paths,
            },
            ([base, right], false) => PatchSource::Diff {
                base: base.clone(),
                right: Some(right.clone()),
                paths,
            },
            _ => bail!("patch needs a base and a right side (or --working), or --commits"),
        },
    };
    let backend = backend()?;
    let started = std::time::Instant::now();
    let size = backend.write_patch(Path::new(&root), &source, &out, &CancelToken::new())?;
    println!(
        "wrote {} ({size} bytes) in {:.1} ms",
        out.display(),
        started.elapsed().as_secs_f64() * 1e3
    );
    print_command_log(&backend);
    Ok(())
}

/// `compare <root> <left> <right|--working> [--fork|--exact] [--file <path>]`:
/// the sides, mode, counts and files of a comparison, or one file's diff.
pub fn compare(args: &[String]) -> Result<()> {
    let mut positional = Vec::new();
    let mut mode = None;
    let mut working = false;
    let mut file = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--fork" => mode = Some(CompareMode::SinceFork),
            "--exact" => mode = Some(CompareMode::Exact),
            "--working" => working = true,
            "--file" => file = Some(iter.next().context("--file needs a path")?.clone()),
            other => positional.push(other),
        }
    }
    let (root, left, right) = match (&positional[..], working) {
        ([root, left], true) => (*root, *left, CompareSide::WorkingCopy),
        ([root, left, right], false) => (*root, *left, CompareSide::Rev((*right).to_owned())),
        _ => bail!("compare needs a worktree root, a left side and a right side (or --working)"),
    };
    let backend = backend()?;
    let request = CompareRequest {
        left: left.to_owned(),
        right,
        mode,
    };
    let started = std::time::Instant::now();
    let cmp = backend.compare(Path::new(root), &request, &CancelToken::new())?;
    let elapsed = started.elapsed();
    let side = |s: &gitbello_core::compare::ResolvedSide| {
        let oid = s.oid.as_deref().map_or("unborn", |o| &o[..7.min(o.len())]);
        let name = if s.name().is_empty() {
            "working copy".to_owned()
        } else {
            s.name()
        };
        format!("{name} [{}] {oid}", s.kind.id())
    };
    println!("left:  {}", side(&cmp.left));
    println!("right: {}", side(&cmp.right));
    println!(
        "mode:  {} (default {}){}",
        cmp.mode.id(),
        cmp.default_mode.id(),
        if cmp.can_fork() {
            ""
        } else {
            ", no merge base"
        }
    );
    println!(
        "base:  {}  · only on right {} · only on left {}",
        &cmp.base[..7.min(cmp.base.len())],
        cmp.only_right,
        cmp.only_left
    );
    if let Some(path) = file {
        let found = cmp
            .file(Path::new(&path))
            .with_context(|| format!("{path} does not differ"))?;
        let diff = backend.diff(
            Path::new(root),
            &cmp.target(found),
            None,
            &CancelToken::new(),
        )?;
        for line in diff.lines(0, usize::MAX) {
            let mark = match line.kind {
                LineKind::Hunk => "",
                LineKind::Context => " ",
                LineKind::Added => "+",
                LineKind::Removed => "-",
            };
            println!("{mark}{}", display_text(line.text));
        }
    } else {
        for f in &cmp.files {
            let stats = f
                .stats
                .map_or_else(|| "binary".to_owned(), |(a, r)| format!("+{a} -{r}"));
            let from = f
                .original_path
                .as_ref()
                .map(|p| format!("{} -> ", p.display()))
                .unwrap_or_default();
            let untracked = if f.untracked { "  (untracked)" } else { "" };
            println!(
                "  {:?}  {from}{}  {stats}{untracked}",
                f.change,
                f.path.display()
            );
        }
    }
    eprintln!(
        "{} file(s), +{} -{}, compared in {:.1} ms",
        cmp.files.len(),
        cmp.additions,
        cmp.deletions,
        elapsed.as_secs_f64() * 1e3
    );
    print_command_log(&backend);
    Ok(())
}

pub fn stashes(args: &[String]) -> Result<()> {
    let repo = repo_arg(args, "stashes")?;
    let backend = backend()?;
    let started = std::time::Instant::now();
    let stashes = backend.counted_stashes(&repo, &CancelToken::new())?;
    let elapsed = started.elapsed();
    if stashes.is_empty() {
        println!("No stashes");
    }
    for s in &stashes {
        let branch = s
            .branch
            .as_deref()
            .map_or(String::new(), |b| format!("{b}: "));
        let files = s.files.map_or(String::new(), |n| format!("  ({n} files)"));
        println!("stash@{{{}}}  {branch}{}{files}", s.index, s.message);
    }
    eprintln!(
        "{} stash(es) read and counted in {:.1} ms",
        stashes.len(),
        elapsed.as_secs_f64() * 1e3
    );
    print_command_log(&backend);
    Ok(())
}

pub fn op_state(args: &[String]) -> Result<()> {
    let repo = repo_arg(args, "op-state")?;
    let backend = backend()?;
    let paths = backend.repo_paths(&repo, &CancelToken::new())?;
    println!("git dir     {}", paths.git_dir.display());
    println!("common dir  {}", paths.common_dir.display());
    println!("bare        {}", paths.bare);
    match backend.operation(&repo, &CancelToken::new())? {
        Some(op) => println!("operation   {op:?} in progress"),
        None => println!("operation   none"),
    }
    print_command_log(&backend);
    Ok(())
}

/// Watches `path` and prints the refreshes changes would trigger, until killed.
pub fn watch(args: &[String]) -> Result<()> {
    let repo = repo_arg(args, "watch")?;
    let backend = Arc::new(backend()?);
    let paths = backend.repo_paths(&repo, &CancelToken::new())?;
    let watcher = RepoWatcher::new(backend, DEFAULT_DEBOUNCE, |repo: &Path, set| {
        println!("{}  {set:?}", repo.display());
    })?;
    watcher.watch(&WatchTarget::new(&repo, &repo, &paths))?;
    eprintln!("watching {} (Ctrl+C to stop)", repo.display());
    loop {
        std::thread::park();
    }
}

pub fn config(args: &[String]) -> Result<()> {
    if !args.is_empty() {
        bail!("config takes no arguments");
    }
    let file = paths::config_file().context("no config directory on this system")?;
    println!("# {}", file.display());
    print!("{}", Config::load(&file)?.to_toml());
    Ok(())
}

/// `home-bench <folder> [--depth N] [--max N]`: what Home does with the
/// repositories under a folder, read-only: a scan, then the summaries of at
/// most `--max` of them (default 50) and their linked worktrees through the
/// runtime, a few at a time.
pub fn home_bench(args: &[String]) -> Result<()> {
    use gitbello_core::runtime::{Runtime, RuntimeEvent, SUMMARY_JOBS};
    use gitbello_core::scan;
    use std::time::{Duration, Instant};

    let mut root: Option<PathBuf> = None;
    let mut depth = scan::DEFAULT_DEPTH;
    let mut max = 50usize;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--depth" => depth = iter.next().context("--depth needs a number")?.parse()?,
            "--max" => max = iter.next().context("--max needs a number")?.parse()?,
            "--ssh-config" => {
                let file = iter.next().context("--ssh-config needs a file")?;
                gitbello_core::ssh::configure(gitbello_core::ssh::Settings {
                    ssh: None,
                    args: vec!["-F".into(), file.into()],
                    env: Vec::new(),
                });
            }
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("home-bench needs a folder")?;

    let started = Instant::now();
    let hits = scan::scan(&root, depth, &CancelToken::new(), |_, _| {})?;
    let scanned = started.elapsed();
    let paths: Vec<PathBuf> = hits
        .iter()
        .filter(|h| !h.bare)
        .take(max)
        .map(|h| h.path.clone())
        .collect();
    println!(
        "scan     {} repositories ({} not bare) under {} at depth {depth} in {:.1} ms",
        hits.len(),
        hits.iter().filter(|h| !h.bare).count(),
        root.display(),
        scanned.as_secs_f64() * 1e3
    );

    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, runner()?);
    for path in &paths {
        rt.library_add(path);
    }
    let started = Instant::now();
    rt.load_summaries(&paths);
    let (mut first, mut loaded) = (None, 0usize);
    let mut listed: HashSet<PathBuf> = HashSet::new();
    let deadline = started + Duration::from_secs(300);
    while loaded < paths.len() && Instant::now() < deadline {
        for event in rt.poll() {
            if matches!(event, RuntimeEvent::SummaryLoaded { .. }) {
                loaded += 1;
                first.get_or_insert_with(|| started.elapsed());
            } else if let RuntimeEvent::HomeWorktreesChanged { repo } = event {
                listed.insert(repo);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let all = started.elapsed();
    let first = first.unwrap_or(all);
    println!(
        "summary  {loaded} of {} in {:.0} ms ({SUMMARY_JOBS} at a time), first after {:.0} ms, {:.0} ms each on average",
        paths.len(),
        all.as_secs_f64() * 1e3,
        first.as_secs_f64() * 1e3,
        all.as_secs_f64() * 1e3 / loaded.max(1) as f64 * SUMMARY_JOBS as f64
    );

    // The linked worktrees: listed per readable repository, then read.
    let readable: Vec<&PathBuf> = paths
        .iter()
        .filter(|p| {
            rt.summary(p)
                .is_some_and(|s| !s.missing && s.error.is_none() && s.connect_error.is_none())
        })
        .collect();
    let read = |rt: &Runtime, listed: &HashSet<PathBuf>| {
        readable.iter().all(|p| listed.contains(*p))
            && readable.iter().all(|p| {
                rt.home_worktrees(p)
                    .iter()
                    .all(|w| w.missing || w.badge.is_some())
            })
    };
    while !read(&rt, &listed) && Instant::now() < deadline {
        for event in rt.poll() {
            if let RuntimeEvent::HomeWorktreesChanged { repo } = event {
                listed.insert(repo);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let worktrees: usize = readable.iter().map(|p| rt.home_worktrees(p).len()).sum();
    println!(
        "linked   {worktrees} worktrees of {} repositories in {:.0} ms more",
        readable.len(),
        (started.elapsed() - all).as_secs_f64() * 1e3
    );
    Ok(())
}

fn change_letter(change: Change) -> &'static str {
    match change {
        Change::Added => "A",
        Change::Deleted => "D",
        Change::Renamed => "R",
        Change::Copied => "C",
        Change::TypeChanged => "T",
        Change::Modified | Change::Unmodified => "M",
    }
}

/// `file-history <root> <file> [--from <rev>] [--rows a..b] [--time]`: the
/// commits that changed a file under every name it had, newest first, and
/// with `--time` how long the list took.
pub fn file_history(args: &[String]) -> Result<()> {
    use gitbello_core::file_history::{FileHistoryLoader, HistoryLoad};

    let mut positional = Vec::new();
    let mut from = "HEAD".to_owned();
    let mut rows = 0..50;
    let mut time = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--from" => from = iter.next().context("--from needs a revision")?.clone(),
            "--rows" => {
                let spec = iter.next().context("--rows needs a range like 0..50")?;
                rows = crate::parse_range(spec)?;
            }
            "--time" => time = true,
            other => positional.push(other),
        }
    }
    let [root, file] = positional[..] else {
        bail!("file-history needs a worktree root and a file (relative to it)");
    };
    let backend = backend()?;
    let loader = FileHistoryLoader::load(&backend, Path::new(root), &from, Path::new(file));
    let progress = loader.progress();
    match progress.state {
        HistoryLoad::Done => {}
        HistoryLoad::Failed(err) => return Err(err).context("file history failed"),
        HistoryLoad::Loading | HistoryLoad::Cancelled => bail!("the load did not finish"),
    }
    let slashed = |path: &Path| path.to_string_lossy().replace('\\', "/");
    for version in loader.rows().iter().skip(rows.start).take(rows.len()) {
        let letter = change_letter(version.change);
        let stats = match version.stats {
            Some((added, removed)) => format!("+{added} -{removed}"),
            None => "binary".to_owned(),
        };
        let name = match &version.original_path {
            Some(old) => format!("{} <- {}", slashed(&version.path), slashed(old)),
            None => slashed(&version.path),
        };
        println!(
            "{} {letter} {stats:>10}  {}  [{name}]",
            &version.oid[..7.min(version.oid.len())],
            version.subject
        );
    }
    let names: Vec<String> = loader.names().iter().map(|p| slashed(p)).collect();
    eprintln!("{} commits · names: {}", progress.rows, names.join(", "));
    if time {
        let ms = |d: Option<std::time::Duration>| d.map_or(0.0, |d| d.as_secs_f64() * 1e3);
        eprintln!(
            "first row {:.0} ms · full list {:.0} ms · {} passes",
            ms(progress.first_row),
            ms(progress.total),
            progress.passes
        );
    }
    Ok(())
}

/// `line-history <root> <file> --lines a..b [--rev <rev> | --index] [--time]`:
/// the commits that changed lines a to b (numbered from 1) as Line history
/// lists them; the working copy's lines without `--rev`, the index's with
/// `--index` (read-only).
pub fn line_history(args: &[String]) -> Result<()> {
    use gitbello_core::diff::{display_text, LineKind};
    use gitbello_core::line_log::{read_line_history, LineHistoryRequest, LineRange, LineSource};

    let mut positional = Vec::new();
    let mut source = LineSource::Working;
    let mut lines = None;
    let mut time = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--rev" => {
                source = LineSource::Commit(iter.next().context("--rev needs a revision")?.clone())
            }
            "--index" => source = LineSource::Index,
            "--lines" => {
                let spec = iter.next().context("--lines needs a range like 10..12")?;
                let range = crate::parse_range(spec)?;
                let line = |n: usize| u32::try_from(n).unwrap_or(0);
                lines = LineRange::new(line(range.start), line(range.end));
            }
            "--time" => time = true,
            other => positional.push(other),
        }
    }
    let [root, file] = positional[..] else {
        bail!("line-history needs a worktree root and a file (relative to it)");
    };
    let range = lines.context("--lines a..b (from 1, both included) is required")?;
    let backend = backend()?;
    let paths = backend
        .repo_paths(Path::new(root), &CancelToken::new())
        .context("not a repository")?;
    let request = LineHistoryRequest {
        path: PathBuf::from(file),
        source,
        range,
        skips_from: Some(Path::new(root).join(paths.common_dir)),
    };
    let started = std::time::Instant::now();
    let history = read_line_history(&backend, Path::new(root), &request, &CancelToken::new())
        .context("line history failed")?;
    let elapsed = started.elapsed();
    for entry in &history.entries {
        let lines = entry.lines.map_or_else(
            || "deleted".to_owned(),
            |r| format!("{}-{}", r.start, r.end),
        );
        if entry.is_uncommitted() {
            println!(
                "{:7} (uncommitted)  {}  [{lines}]",
                "",
                entry.path.display()
            );
        } else {
            println!(
                "{:.7} {} · {}  {}  [{lines}]",
                entry.oid,
                entry.subject,
                entry.author,
                entry.path.display()
            );
        }
        for row in 0..entry.diff.row_count() {
            let Some(line) = entry.diff.diff.line(entry.diff.line_of_row(row)) else {
                continue;
            };
            let sign = match line.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                _ => ' ',
            };
            println!("        {sign}{}", display_text(line.text));
        }
    }
    eprintln!(
        "{} rows · {} skipped",
        history.entries.len(),
        history.skipped
    );
    if time {
        eprintln!("read in {:.1} ms", elapsed.as_secs_f64() * 1000.0);
    }
    Ok(())
}

/// `blame <root> <file> [--rev <rev>] [-w] [-M|-C] [--ignore-rev <oid>]…
/// [--lines a..b] [--time]`: the commit each line was last changed by,
/// skipping what the app skips (the repository's ignore files and saved
/// skips) and each `--ignore-rev` (a full hash); `*` marks a line still on
/// a skipped commit. With `--time`, how long the text, the skips, the first
/// block and the whole blame took.
pub fn blame(args: &[String]) -> Result<()> {
    use gitbello_core::backend::GitBackend;
    use gitbello_core::blame::{BlameFollow, BlameLoad, BlameLoader, BlameOptions, BlameRequest};
    use gitbello_core::diff::display_text;
    use gitbello_core::git::CancelToken;

    let mut positional = Vec::new();
    let mut rev = None;
    let mut options = BlameOptions::default();
    let mut lines = 0..50;
    let mut time = false;
    let mut skip = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--rev" => rev = Some(iter.next().context("--rev needs a revision")?.clone()),
            "-w" => options.ignore_whitespace = true,
            "-M" => options.follow = BlameFollow::InFile,
            "-C" => options.follow = BlameFollow::AcrossFiles,
            "--ignore-rev" => skip.push(
                iter.next()
                    .context("--ignore-rev needs a commit hash")?
                    .clone(),
            ),
            "--lines" => {
                let spec = iter.next().context("--lines needs a range like 0..50")?;
                lines = crate::parse_range(spec)?;
            }
            "--time" => time = true,
            other => positional.push(other),
        }
    }
    let [root, file] = positional[..] else {
        bail!("blame needs a worktree root and a file (relative to it)");
    };
    let backend = backend()?;
    let paths = backend
        .repo_paths(Path::new(root), &CancelToken::new())
        .context("not a repository")?;
    let request = BlameRequest {
        rev,
        path: PathBuf::from(file),
        options,
        skips_from: Some(Path::new(root).join(paths.common_dir)),
        skip,
    };
    let loader = BlameLoader::load(&backend, Path::new(root), &request);
    let progress = loader.progress();
    match progress.state.clone() {
        BlameLoad::Done => {}
        BlameLoad::Failed(err) => return Err(err).context("blame failed"),
        BlameLoad::Binary => bail!("a binary file has no lines to blame"),
        BlameLoad::TooLarge(bytes) => bail!("the file is too large to blame ({bytes} bytes)"),
        BlameLoad::Missing => bail!("the working copy has no such file"),
        BlameLoad::Loading | BlameLoad::Cancelled => bail!("the blame did not finish"),
    }
    let table = loader.table();
    for line in lines.start..lines.end.min(table.line_count()) {
        let who = match table.commit_of(line) {
            Some(commit) if commit.is_working() => format!("{:7} {:<16.16}", "", "(uncommitted)"),
            Some(commit) => format!("{:.7} {:<16.16}", commit.oid, commit.author),
            None => format!("{:7} {:<16}", "", ""),
        };
        let mark = match (table.is_skipped(line), table.starts_run(line)) {
            (true, _) => "*",
            (false, true) => "+",
            (false, false) => " ",
        };
        println!(
            "{who} {mark}{:>5}  {}",
            line + 1,
            display_text(table.line_text(line))
        );
    }
    let skips = table.skips().clone();
    drop(table);
    eprintln!(
        "{} lines · {} commits · {} skipped ({} from ignore files)",
        progress.lines,
        progress.commits,
        skips.oids.len(),
        skips.listed.len()
    );
    if time {
        let ms = |d: Option<std::time::Duration>| d.map_or(0.0, |d| d.as_secs_f64() * 1e3);
        eprintln!(
            "text {:.0} ms · skips {:.0} ms · first block {:.0} ms · blame {:.0} ms",
            ms(progress.text),
            ms(progress.skips),
            ms(progress.first_block),
            ms(progress.total)
        );
    }
    Ok(())
}

/// `search <root> <text> …`: Search in repo, as the app runs it: first a
/// line per file whose name matches, `name: path` with the matched letters
/// as `[…]` (not with `--no-names`), then a line per match
/// `path:line: text`, matches as `[…]`, and with `--context N` the lines
/// around them, `path-line- text`.
pub fn search(args: &[String]) -> Result<()> {
    use gitbello_core::search::{ResultLine, SearchLoad, SearchLoader, SearchQuery};

    let mut positional = Vec::new();
    let mut query = SearchQuery {
        names: true,
        ..SearchQuery::default()
    };
    let mut lines = 0..50;
    let mut time = false;
    let mut replace: Option<String> = None;
    let mut dry_run = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--rev" => query.rev = Some(iter.next().context("--rev needs a revision")?.clone()),
            "--case" => query.match_case = true,
            "--regex" => query.regex = true,
            "--word" => query.whole_word = true,
            "--ignored" => query.ignored = true,
            "--no-names" => query.names = false,
            "--context" => {
                let n = iter.next().context("--context needs a number of lines")?;
                query.context = n.parse().context("--context needs a number of lines")?;
            }
            "--paths" => {
                query.paths = gitbello_core::search::PathFilter::parse_list(
                    iter.next().context("--paths needs a filter")?,
                );
            }
            "--lines" => {
                let spec = iter.next().context("--lines needs a range like 0..50")?;
                lines = crate::parse_range(spec)?;
            }
            "--time" => time = true,
            "--replace" => {
                replace = Some(
                    iter.next()
                        .context("--replace needs the replacement")?
                        .clone(),
                );
            }
            "--dry-run" => dry_run = true,
            "--ssh-config" => {
                crate::ssh_bench::use_ssh_config(iter.next().context("--ssh-config needs a file")?)
            }
            other => positional.push(other),
        }
    }
    let [root, text] = positional[..] else {
        bail!("search needs a worktree root and the text to look for");
    };
    query.text = text.to_owned();
    let backend = backend()?;
    let loader = SearchLoader::load(&backend, Path::new(root), &query);
    let progress = loader.progress();
    match progress.state.clone() {
        SearchLoad::Done => {}
        SearchLoad::Failed(err) => return Err(err).context("search failed"),
        SearchLoad::Loading | SearchLoad::Cancelled => bail!("the search did not finish"),
    }
    let results = loader.results();
    for (_, file) in results.listed().filter(|(_, f)| f.named) {
        let chars: Vec<char> = file
            .path
            .to_string_lossy()
            .replace('\\', "/")
            .chars()
            .collect();
        let mut shown = String::new();
        let mut at = 0usize;
        for &(from, to) in &file.name_ranges {
            let (from, to) = (
                (from as usize).min(chars.len()),
                (to as usize).min(chars.len()),
            );
            shown.extend(&chars[at..from]);
            shown.push('[');
            shown.extend(&chars[from..to]);
            shown.push(']');
            at = to;
        }
        shown.extend(&chars[at..]);
        println!("name: {shown}");
    }
    let entries = results.order().iter().flat_map(|&file| {
        results
            .file_lines(file)
            .into_iter()
            .map(move |line| (file, line))
    });
    for (file, entry) in entries.skip(lines.start).take(lines.len()) {
        let path = results
            .file(file)
            .map(|f| f.path.display().to_string())
            .unwrap_or_default();
        let line = match entry {
            ResultLine::Context(at) => {
                if let Some(line) = results.context_line(at) {
                    println!("{path}-{}- {}", line.number, line.text);
                }
                continue;
            }
            ResultLine::Match(at) => match results.line(at) {
                Some(line) => line,
                None => continue,
            },
        };
        let mut shown = String::new();
        let mut at = 0usize;
        let chars: Vec<char> = line.text.chars().collect();
        for (from, to) in line.shown_ranges() {
            let (from, to) = (from as usize, to as usize);
            shown.extend(&chars[at..from]);
            shown.push('[');
            shown.extend(&chars[from..to]);
            shown.push(']');
            at = to;
        }
        shown.extend(&chars[at..]);
        println!("{path}:{}: {shown}", line.number);
    }
    drop(results);
    eprintln!(
        "{} files · {} names (of {} listed) · {} lines · {} matches{}",
        progress.files,
        progress.names,
        progress.names_listed,
        progress.lines,
        progress.matches,
        if progress.capped { " (capped)" } else { "" }
    );
    if time {
        let ms = |d: Option<std::time::Duration>| d.map_or(0.0, |d| d.as_secs_f64() * 1e3);
        eprintln!(
            "names {:.0} ms · first line {:.0} ms · search {:.0} ms",
            ms(progress.names_time),
            ms(progress.first_line),
            ms(progress.total)
        );
    }
    if let Some(template) = replace {
        replace_results(&loader, Path::new(root), &template, dry_run)?;
    }
    Ok(())
}

/// `search … --replace <text> [--dry-run]`: each listed match with what it
/// becomes (`[old→new]`), then, unless a dry run, Replace all as Search
/// does it, with what it wrote, what it left and its time.
fn replace_results(
    loader: &gitbello_core::search::SearchLoader,
    root: &Path,
    template: &str,
    dry_run: bool,
) -> Result<()> {
    use gitbello_core::git::CancelToken;
    use gitbello_core::search_files::{
        edits_of, preview_replace, replace_files, ReplaceScope, Replacer,
    };
    let query = loader.query();
    if query.rev.is_some() {
        bail!("--replace works on the working copy only");
    }
    let replacer = Replacer::new(query, template).context("bad pattern")?;
    let began = std::time::Instant::now();
    let edits = {
        let results = loader.results();
        for line in results.lines() {
            let path = results
                .file(line.file)
                .map(|f| f.path.display().to_string())
                .unwrap_or_default();
            let preview = preview_replace(&line.text, &line.shown_ranges(), &replacer);
            let chars: Vec<char> = preview.text.chars().collect();
            let mut shown = String::new();
            let mut at = 0usize;
            // A replacement shows right after its match (none for "").
            for &(from, to) in &preview.old {
                let end = preview.new.iter().find(|n| n.0 == to).map_or(to, |n| n.1);
                let (from, to, end) = (from as usize, to as usize, end as usize);
                shown.extend(&chars[at..from]);
                shown.push('[');
                shown.extend(&chars[from..to]);
                shown.push('→');
                shown.extend(&chars[to..end]);
                shown.push(']');
                at = end;
            }
            shown.extend(&chars[at..]);
            println!("{path}:{}: {shown}", line.number);
        }
        edits_of(&results, ReplaceScope::All)
    };
    let planned = began.elapsed();
    let matches: usize = edits
        .iter()
        .flat_map(|f| &f.lines)
        .map(|l| l.ranges.len())
        .sum();
    eprintln!(
        "replace: {matches} matches in {} files (listed in {:.1} ms)",
        edits.len(),
        planned.as_secs_f64() * 1e3
    );
    if dry_run {
        return Ok(());
    }
    let began = std::time::Instant::now();
    let outcome = replace_files(root, &edits, &replacer, &CancelToken::new())?;
    let took = began.elapsed();
    let bytes: usize = outcome.written.iter().map(|f| f.before.len()).sum();
    eprintln!(
        "replaced {} in {} files in {:.1} ms · undo holds {} bytes",
        outcome.replaced,
        outcome.written.len(),
        took.as_secs_f64() * 1e3,
        bytes
    );
    for path in &outcome.changed {
        eprintln!("left (changed since): {}", path.display());
    }
    for path in &outcome.not_text {
        eprintln!("left (not UTF-8): {}", path.display());
    }
    Ok(())
}

/// `find <root> <file> <text> [--staged] [--case] [--word] [--regex]
/// [--split] [--replace <text>] [--time]`: Find in file over one file's
/// working-copy diff, the old file read for its collapsed gaps: the count,
/// the first 20 matches and, with `--time`, the time of each step. With
/// `--replace`, Replace all on a draft of the working file (not saved): how
/// many it replaced, and its time and the re-diff's.
pub fn find(args: &[String]) -> Result<()> {
    use gitbello_core::diff::find::{FindAnchor, FindQuery, FindResults};
    use gitbello_core::diff::OldFile;
    let mut positional = Vec::new();
    let (mut kind, mut case, mut word, mut split, mut time, mut regex) =
        (DiffKind::Head, false, false, false, false, false);
    let mut replace: Option<String> = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--staged" => kind = DiffKind::Staged,
            "--case" => case = true,
            "--word" => word = true,
            "--regex" => regex = true,
            "--split" => split = true,
            "--time" => time = true,
            "--replace" => replace = args.next().cloned(),
            other => positional.push(other),
        }
    }
    let [root, file, text] = positional[..] else {
        bail!("find needs a worktree root, a file path and the text");
    };
    let query = if regex {
        FindQuery::regex(text, case, word).map_err(|e| anyhow::anyhow!("invalid regex: {e}"))?
    } else {
        FindQuery::new(text, case, word)
    };
    let Some(query) = query else {
        bail!("nothing to find");
    };
    let backend = backend()?;
    let target = DiffTarget {
        kind,
        path: PathBuf::from(file),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    };
    let cancel = CancelToken::new();
    let started = std::time::Instant::now();
    let diff = backend.diff(Path::new(root), &target, Some(LARGE_DIFF_BYTES), &cancel)?;
    let diffed = started.elapsed();
    let old = match diff.header.old_oid.as_deref() {
        Some(oid) if !oid.bytes().all(|b| b == b'0') => backend
            .blob(
                Path::new(root),
                oid,
                gitbello_core::runtime::OLD_FILE_LIMIT,
                &cancel,
            )?
            .map(|bytes| OldFile::new(oid, bytes)),
        _ => None,
    };
    let read = started.elapsed() - diffed;
    let searched = std::time::Instant::now();
    let found = FindResults::in_diff(&diff, old.as_ref(), split, &query);
    let finding = searched.elapsed();
    println!(
        "{} matches{}{}",
        found.len(),
        if found.is_partial() { " (partial)" } else { "" },
        if found.is_capped() { " (capped)" } else { "" }
    );
    for i in 0..found.len().min(20) {
        let Some(m) = found.get(i) else { break };
        let at = match m.anchor {
            FindAnchor::Line(n) => format!("line {n}"),
            FindAnchor::Split(n) => format!("row {n}"),
            FindAnchor::Old(n) => format!("old {n}"),
        };
        println!("{at} side {} cols {}..{}", m.side, m.start, m.end);
    }
    if time {
        println!(
            "# diff {diffed:?}, old file {read:?} ({} lines), find {finding:?}",
            old.as_ref().map_or(0, OldFile::line_count)
        );
    }
    if let Some(template) = replace {
        let working = std::fs::read(Path::new(root).join(file))?;
        let base = old.as_ref().map_or(&[][..], OldFile::bytes);
        let unreadable = |e: gitbello_core::draft::DraftError| anyhow::anyhow!("{}", e.message());
        let mut draft =
            gitbello_core::draft::Draft::new(Path::new(file), &working).map_err(unreadable)?;
        let base =
            gitbello_core::draft::DraftBase::new(diff.header.clone(), base, &draft, None, None)
                .map_err(unreadable)?;
        let started = std::time::Instant::now();
        let (count, caret) =
            draft.replace_found(&query, &template, None, (0, 0), std::time::Instant::now());
        let replaced = started.elapsed();
        let started = std::time::Instant::now();
        let rediff = draft.diff(&base);
        let diffed = started.elapsed();
        println!(
            "replaced {count} · caret {}:{} · {} lines after · +{} -{}",
            caret.0,
            caret.1,
            draft.line_count(),
            rediff.additions,
            rediff.deletions
        );
        if time {
            println!("# replace all {replaced:?}, re-diff {diffed:?}");
        }
    }
    Ok(())
}

/// `preview <root> <file> [--staged|--untracked] [--time]`: the Markdown
/// preview of one file's diff, a line per block (`+` added, `-` removed,
/// `~` changed), changed words as `[-old-]` and `{+new+}`.
pub fn preview(args: &[String]) -> Result<()> {
    use gitbello_core::diff::markdown::{self, Change, Content, ListMarker, Span};
    let mut positional = Vec::new();
    let mut kind = DiffKind::Head;
    let mut time = false;
    for arg in args {
        match arg.as_str() {
            "--staged" => kind = DiffKind::Staged,
            "--untracked" => kind = DiffKind::Untracked,
            "--time" => time = true,
            other => positional.push(other),
        }
    }
    let [root, file] = positional[..] else {
        bail!("preview needs a worktree root and a file path");
    };
    let backend = backend()?;
    let target = DiffTarget {
        kind,
        path: PathBuf::from(file),
        original_path: None,
        commit: None,
        ignore_whitespace: false,
    };
    let cancel = CancelToken::new();
    let started = std::time::Instant::now();
    let diff = backend.diff(Path::new(root), &target, Some(LARGE_DIFF_BYTES), &cancel)?;
    let diffed = started.elapsed();
    let Some(preview) = markdown::read_sides(&backend, Path::new(root), &target, &diff, &cancel)?
    else {
        bail!("{file} has no preview (not a Markdown text diff)");
    };
    let total = started.elapsed();
    if preview.too_large {
        println!("# too large to preview");
    }
    let spans = |spans: &[Span]| -> String {
        spans
            .iter()
            .map(|s| match s.change {
                Change::Removed => format!("[-{}-]", s.text),
                Change::Added => format!("{{+{}+}}", s.text),
                _ => s.text.clone(),
            })
            .collect::<String>()
            .replace('\n', "⏎")
    };
    for shown in &preview.blocks {
        let block = &shown.block;
        let mark = match shown.change {
            Change::Same => ' ',
            Change::Added => '+',
            Change::Removed => '-',
            Change::Changed => '~',
        };
        let marker = match block.marker {
            None => String::new(),
            Some(ListMarker::Bullet) => "• ".into(),
            Some(ListMarker::Ordered(n)) => format!("{n}. "),
            Some(ListMarker::Task(done)) => if done { "[x] " } else { "[ ] " }.into(),
        };
        let prefix = format!(
            "{mark} {}{}{marker}",
            "> ".repeat(usize::from(block.quote)),
            "  ".repeat(usize::from(block.indent.saturating_sub(1)))
        );
        match &block.content {
            Content::Text(text) => println!("{prefix}{} {}", block.kind.id(), spans(text)),
            Content::Code { info, lines } => {
                println!("{prefix}code {info}");
                for line in lines {
                    println!("{prefix}  {} {}", &line.change.id()[..1], line.text);
                }
            }
            Content::Table { rows, .. } => {
                for row in rows {
                    let cells: Vec<String> = row.cells.iter().map(|c| spans(c)).collect();
                    println!("{prefix}| {} {}", &row.change.id()[..1], cells.join(" | "));
                }
            }
            Content::None => println!("{prefix}{}", block.kind.id()),
        }
    }
    let read = std::time::Instant::now();
    let pictures =
        markdown::read_images(&backend, Path::new(root), &target, &preview.images, &cancel)?;
    let pictured = read.elapsed();
    for (image, picture) in preview.images.iter().zip(&pictures) {
        let side = if image.old { "old" } else { "new" };
        match picture {
            Some(p) => println!(
                "# picture {} ({side}): {} {} bytes",
                image.path.display(),
                p.format.id(),
                p.bytes.len()
            ),
            None => println!("# picture {} ({side}): not read", image.path.display()),
        }
    }
    if time {
        println!(
            "# {} blocks, {} changed; diff {:.1} ms, total {:.1} ms; {} pictures {:.1} ms",
            preview.blocks.len(),
            preview.changes().len(),
            diffed.as_secs_f64() * 1000.0,
            total.as_secs_f64() * 1000.0,
            pictures.len(),
            pictured.as_secs_f64() * 1000.0
        );
    }
    Ok(())
}

/// `absorb <root> [--commit <oid>] [--pushed] [--dry-run] [--time]`: where
/// Absorb puts the tracked changes (or a commit's), then folds them in
/// unless `--dry-run`. State-changing: throwaway repos only.
pub fn absorb(args: &[String]) -> Result<()> {
    use gitbello_core::backend::{AbsorbInput, IndexWrite};
    let mut root = None;
    let mut commit = None;
    let (mut pushed, mut dry_run, mut time) = (false, false, false);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--commit" => commit = Some(iter.next().context("--commit needs a commit")?.clone()),
            "--pushed" => pushed = true,
            "--dry-run" => dry_run = true,
            "--time" => time = true,
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("absorb needs a worktree root")?;
    let backend = backend()?;
    let cancel = CancelToken::new();
    let started = std::time::Instant::now();
    let list = backend.head_info(&root, &cancel)?.rewritable;
    if list.commits.is_empty() {
        bail!("no commits of the current branch can be edited");
    }
    let input = match commit {
        Some(rev) => {
            let oid = backend
                .resolve(&root, &rev, &cancel)?
                .with_context(|| format!("no commit {rev}"))?;
            AbsorbInput::Commit(oid)
        }
        None => {
            let status = backend.status(&root, &cancel)?;
            let whole: Vec<PathBuf> = status
                .changes
                .iter()
                .filter(|c| matches!(c.state, FileState::Tracked { .. }))
                .map(|c| c.path.clone())
                .collect();
            let write = IndexWrite {
                paths: whole.clone(),
                whole,
                ..IndexWrite::default()
            };
            AbsorbInput::Working(write)
        }
    };
    let check = backend.absorb_check(&root, &input, &list, &cancel)?;
    let checked = started.elapsed();
    for target in &check.targets {
        let flag = if target.pushed { " (pushed)" } else { "" };
        println!(
            "{} {}{flag}",
            &target.oid[..7.min(target.oid.len())],
            target.subject
        );
        for (path, n) in target.files() {
            println!("    {path} · {n}");
        }
    }
    for stay in check.stays(pushed) {
        println!(
            "stays {} · {} · {}",
            stay.path,
            stay.reason.id(),
            stay.hunks
        );
    }
    let (commits, rewritten_pushed) = check.reach(&list, pushed);
    println!(
        "{} changes into {} commits; rewrites {commits} ({rewritten_pushed} pushed)",
        check.changes(pushed),
        check.taken(pushed).count()
    );
    if time {
        println!("check {:.1} ms", checked.as_secs_f64() * 1e3);
    }
    if !dry_run {
        let shelf =
            gitbello_core::repo::shelf_message("HEAD", "Kept while absorbing changes", true);
        let started = std::time::Instant::now();
        backend.absorb(&root, &input, &list, pushed, &[], &shelf, &cancel)?;
        if time {
            println!("absorb {:.1} ms", started.elapsed().as_secs_f64() * 1e3);
        }
        println!(
            "absorbed; HEAD {}",
            backend.resolve(&root, "HEAD", &cancel)?.unwrap_or_default()
        );
    }
    print_command_log(&backend);
    Ok(())
}

/// `activity [--week YYYY-MM-DD] [--utc-offset <minutes>] <repo>…`: the week
/// holding that date (default: now) of each repository as Activity reads it,
/// with the work left behind (the week's, as Activity shows it) and how long
/// each of the two reads took (read-only).
pub fn activity(args: &[String]) -> Result<()> {
    use gitbello_core::activity::{
        combine, date_start, read_events, read_left, week_start, DAY, WEEK,
    };
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let (mut date, mut offset, mut repos) = (None, 0i64, Vec::new());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--week" => {
                date = Some(
                    iter.next()
                        .context("--week needs a date (YYYY-MM-DD)")?
                        .clone(),
                )
            }
            "--utc-offset" => {
                offset = 60
                    * iter
                        .next()
                        .context("--utc-offset needs minutes")?
                        .parse::<i64>()?;
            }
            other => repos.push(PathBuf::from(other)),
        }
    }
    if repos.is_empty() {
        bail!("activity needs at least one repository");
    }
    let day = match date {
        None => now,
        Some(text) => {
            let parts: Vec<&str> = text.split('-').collect();
            let [y, m, d] = parts.as_slice() else {
                bail!("--week needs a date (YYYY-MM-DD), not `{text}`");
            };
            date_start(y.parse()?, m.parse()?, d.parse()?, offset)
                .with_context(|| format!("no such date `{text}`"))?
        }
    };
    let start = week_start(day, offset);
    println!(
        "week of {} (Unix {start}..{}), UTC offset {} min",
        civil(start + offset),
        start + WEEK,
        offset / 60
    );
    let backend = CliBackend::new(runner()?);
    let total = Instant::now();
    for repo in &repos {
        let started = Instant::now();
        let events = read_events(&backend, repo, start, &CancelToken::new());
        let events_took = started.elapsed();
        let started = Instant::now();
        let left = read_left(&backend, repo, &CancelToken::new());
        let left_took = started.elapsed();
        let read = combine(Some(&events), Some(&left), start, now);
        println!(
            "\n{}  ({} events in {:.0} ms, {} of {} left behind in {:.0} ms){}",
            repo.display(),
            read.events.len(),
            events_took.as_secs_f64() * 1e3,
            read.left.len(),
            left.left.len(),
            left_took.as_secs_f64() * 1e3,
            if read.missing { "  MISSING" } else { "" }
        );
        if let Some(email) = &read.email {
            println!("  you: {email}");
        }
        if let Some(error) = &read.error {
            println!("  error: {error}");
        }
        for e in read.events.iter().rev() {
            println!(
                "  {} {:<14} {:<24} {:.7} {}",
                civil(start + offset + i64::from(e.day) * DAY),
                e.kind.as_str(),
                e.branch.as_deref().unwrap_or("-"),
                e.oid,
                e.text
            );
        }
        for l in &read.left {
            let age = l
                .since
                .map_or_else(|| "?".to_owned(), |t| format!("{}d", (now - t) / DAY));
            println!(
                "  left  {:<14} {:<24} count {:<4} age {:<5} {}{}",
                l.kind.as_str(),
                l.branch.as_deref().unwrap_or("-"),
                l.count,
                age,
                l.name,
                l.worktree
                    .as_ref()
                    .map(|w| format!(" {}", w.display()))
                    .unwrap_or_default()
            );
        }
    }
    println!(
        "\n{} repositories in {:.0} ms",
        repos.len(),
        total.elapsed().as_secs_f64() * 1e3
    );
    Ok(())
}

/// `YYYY-MM-DD` of a local day's start (Unix seconds shifted to local).
fn civil(local: i64) -> String {
    // Civil from days (H. Hinnant).
    let z = local.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `palette-files <root> <query> [--limit N] [--time]`: the files the command
/// palette lists for `query` (tracked and changed, best first) with their
/// scores, and with `--time` how long the tracked list and the ranking took.
pub fn palette_files(args: &[String]) -> Result<()> {
    use gitbello_core::runtime::Runtime;
    use std::time::{Duration, Instant};
    let mut positional = Vec::new();
    let (mut limit, mut time) = (8usize, false);
    let mut rest = args;
    while let [arg, tail @ ..] = rest {
        match arg.as_str() {
            "--time" => time = true,
            "--limit" => {
                let [value, tail @ ..] = tail else {
                    bail!("--limit needs a number");
                };
                limit = value.parse().context("--limit")?;
                rest = tail;
                continue;
            }
            other => positional.push(other),
        }
        rest = tail;
    }
    let [root, query] = positional[..] else {
        bail!("palette-files needs a worktree root and a query");
    };
    let mut config = Config::default();
    config.auto_fetch_minutes = 0;
    let mut rt = Runtime::with_runner(config, None, runner()?);
    let started = Instant::now();
    let key = rt.open(Path::new(root));
    let deadline = started + Duration::from_secs(120);
    let ready = |rt: &Runtime| rt.repo(&key).is_some_and(|s| s.status().is_some());
    while !ready(&rt) && Instant::now() < deadline {
        rt.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    let opened = started.elapsed();
    let listing = Instant::now();
    rt.load_history_paths(&key);
    while rt.pending_jobs() > 0 && Instant::now() < deadline {
        rt.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    rt.poll();
    let listed = listing.elapsed();
    let state = rt.repo(&key).context("the repository did not open")?;
    let ranking = Instant::now();
    let files = state.palette_files(query, limit);
    let ranked = ranking.elapsed();
    for file in &files {
        println!("{:>4}  {}", file.score, file.path);
    }
    if time {
        println!(
            "open {:.0} ms · list tracked files {:.0} ms · rank {:.2} ms",
            opened.as_secs_f64() * 1e3,
            listed.as_secs_f64() * 1e3,
            ranked.as_secs_f64() * 1e3
        );
    }
    Ok(())
}
