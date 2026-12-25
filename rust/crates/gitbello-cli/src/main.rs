//! Dev-only headless harness for `gitbello-core`.

mod apply_patch_cmd;
mod askpass_cmd;
mod busy_bench;
mod cleanup_cmd;
mod definitions_cmd;
mod draft_cmd;
mod encoding_fixture;
mod eol_fixture;
mod fast_forward_cmd;
mod files_cmd;
mod fixture;
mod group_view_cmd;
mod highlight_cmds;
mod history_fixture;
mod ignore_rules_cmd;
mod image_fixture;
mod markdown_fixture;
mod open_with_cmd;
mod oplog_cmd;
mod profiles_cmd;
mod range_diff_cmd;
mod remotes_cmd;
mod repo_cmds;
mod restack_cmd;
mod shelf_cmds;
mod ssh_bench;
mod ssh_check;
mod stack_cmd;
mod stream_cmd;
mod syntax_fixture;
mod tags_cmd;
mod tree_cmd;
mod whitespace_fixture;
mod worktree_bench;
mod write_race;

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::git::GitRunner;
use gitbello_core::graph::{
    CommitMatcher, CommitSearch, FilteredGraph, GraphIndex, GraphLoader, HistoryFilter, LoadState,
    OutsideHead, RowLayout, SegmentKind, SEARCH_CHUNK_ROWS,
};

const USAGE: &str = "usage: gitbello-cli <command>

commands:
  version                          print the core version
  graph <path> [--rows a..b]       print graph rows (default 0..50)
  graph-bench <path>               time a full graph load, searches and filtered
                                   histories, and print metrics
  status <path> [--time]           working tree status (moves paired as in Changes)
  refs <path>                      branches, remote branches, tags
  worktrees <path>                 worktrees of the repository
  stashes <path>                   stash list
  cleanup <root> [--time]          what Clean up offers: finished branches with
                                   their folder, remote branch and shelves, idle
                                   and missing worktrees, shelves; * marks what
                                   starts selected (read-only)
  shelf-move <root> <oid> <branch> moves a shelf to another branch
  shelf-drop <root> <oid>...       drops several shelves in one step
  rename-branch <root> <old> <new> renames a branch; its shelves follow
                                   (these three write: throwaway repos only)
  diff <root> <file> [--staged|--untracked] [--full] [--counts]
                                   one file's diff (root = worktree root); --counts: its
                                   line, word and character counts and their time
  preview <root> <file> [--staged|--untracked] [--time]
                                   a Markdown file's preview: its blocks, changes marked
  compare <root> <left> <right|--working> [--fork|--exact] [--file <path>]
                                   sides, counts and files of a comparison,
                                   or one file's diff in it
  patch <root> --out <file> (--commits <oid>... | <base> <right|--working> [--file <path>]...)
                                   save a diff or commits as a patch (Save as patch)
  apply-patch <root> <file>... [--changes|--commits] [--time]
                                   what a patch holds and whether it applies
                                   (Apply patch's check); --changes applies it
                                   to the working copy, --commits as commits
                                   (these write: throwaway repos only)
  absorb <root> [--commit <rev>] [--pushed] [--dry-run] [--time]
                                   where Absorb puts the tracked changes (or a
                                   commit's) and folds them in (rewrites
                                   history: throwaway repos only)
  range-diff <root> <old> <new> [--base <ref>] [--pair N]
                                   two versions of a branch paired as Compare's
                                   Versions mode does, or pair N's interdiff
  ignore-rules <root> [--time] [--runs N]
  tags <root> [--fetch] [--time]
                                   the rows of Repository → Tags…, newest first,
                                   with each tag's state on the default remote
                                   (--fetch fetches first)
  remotes <root> [--fetch <name>] [--time]
                                   the rows of Repository → Remotes…: host,
                                   fetch URL, push URLs when they differ and the
                                   default remote (--fetch fetches one first)
  askpass <root> [--remember] -- <git args>
                                   runs a git command whose sign-in and
                                   passphrase prompts are answered here (prints
                                   each prompt's kind; never the answer)
  oplog <root> [--restore N [--dry-run]] [--time]
                                   the operation log, newest first; --restore
                                   restores to before entry N (moves refs:
                                   throwaway repos only)
  fast-forward <root> [--dry-run] [--time]
                                   the local branches only behind their
                                   upstream, fast-forwarded as Repository
                                   → Fast-forward ▸ All does (moves refs and pulls
                                   worktrees: throwaway repos only)
  stack <root> [--squash] [--record] [--time]
                                   the stacked branches with each one's state
                                   (--squash: also look for squash merges);
                                   --record writes the links it inferred
  stack-push <root> <branch> [--dry-run] [--time]
                                   what Push stack does for the stack the
                                   branch is in, then pushes it (all or none
                                   per remote: throwaway repos only)
  restack <root> <branch> [--only] [--dry-run] [--time]
                                   what Restack does for the branch's stack
                                   (--only: that branch alone), then does it
                                   (moves refs, resets worktrees, may stop on a
                                   conflict: throwaway repos only)
  restack <root> --continue|--abort [--time]
                                   finishes the rebase a paused Restack waits
                                   for in that worktree and carries it on
  file-history <root> <file> [--from <rev>] [--rows a..b] [--time]
                                   the commits that changed a file, under
                                   every name it had (default rows 0..50)
  blame <root> <file> [--rev <rev>] [-w] [-M|-C] [--ignore-rev <oid>]... [--lines a..b] [--time]
  definitions <root> <name> [--rev <rev> | --index] [--at <file>:<line>[:<column>]] [--body] [--time]
  definitions <root> --outline <file> [--time]
  line-history <root> <file> --lines a..b [--rev <rev> | --index] [--time]
                                   the commits that changed lines a to b
                                   (from 1) with their changes, as Line
                                   history lists them (working copy's lines
                                   without --rev)
  find <root> <file> <text> [--staged] [--case] [--word] [--regex] [--split] [--replace <text>] [--time]
                                   Find in file over a file's diff, its
                                   collapsed gaps included: the count and
                                   the first matches; --replace runs Replace
                                   all on a draft of the file (not saved)
  stream <root> (<rev> [--compare <left> | --shelf] | --changes) [--rows a..b] [--find <text>] [--case]
         [--word] [--steps N] [--time]
                                   All files mode over a commit, a comparison,
                                   a shelf or the local changes:
                                   each card's rows, F7's stops and, with
                                   --find, the count over every file (git
                                   processes, files read alone and why)
  file-tree <root> (--changes [--ignored] | --commit <rev> | --compare <left> <right|--working> | --shelf <n>) [--filter <text>] [--fold <pattern>]... [--close <folder>]... [--list] [--time]
                                   a file list's rows as a folder tree
                                   (--list: flat), indented by depth;
                                   --fold adds a Folded files group,
                                   --close closes a folder, --time times
                                   the tree's build
  files <root> [--rev <rev>] [--filter <text>] [--open <folder>]... [--no-ignored] [--show <file>] [--rows a..b] [--time]
                                   the Files view's tree, of the working
                                   copy or of --rev, with --open's folders
                                   open (*: all); --show prints a file as
                                   the view opens it; --time times the list,
                                   the ignored files, the filter and a
                                   refresh (read-only)
  search <root> <text> [--rev <rev>] [--case] [--regex] [--word] [--ignored] [--no-names] [--context N] [--paths <filter>] [--lines a..b] [--time] [--replace <text> [--dry-run]] [--ssh-config <file>]
                                   Search's matches (the working copy
                                   without --rev; default lines 0..50);
                                   --replace previews and runs Replace all
                                   (--dry-run: only the preview)
  palette-files <root> <query> [--limit N] [--time]
                                   the files the command palette lists for
                                   a query, with their scores (read-only)
  op-state <path>                  git dirs and in-progress operation
  watch <path>                     print refreshes file changes would trigger
  config                           print the config file path and contents
  fixture <dir> [--repos N] [--images] [--eol] [--encoding] [--whitespace] [--syntax] [--history] [--markdown]
                                   create throwaway repos for UI smoke tests
  home-bench <dir|ssh-url> [--depth N] [--max N] [--ssh-config <file>]
                                   time Home's scan and summaries (read-only)
  activity [--week YYYY-MM-DD] [--utc-offset <minutes>] <repo>...
                                   a week of your work in each repository and
                                   what is left behind, timed (read-only)
  busy-bench <source> --work <empty dir> [--worktrees N] [--rounds N]
                                   time changes, diffs and history while files
                                   keep changing (clones <source> into <work>)
  worktree-bench <source> --work <empty dir> [--worktrees N] [--open N] [--rounds N]
                                   count the git processes a commit, a staged
                                   file, an edit and a focus start with many
                                   worktrees (clones <source> into <work>)
  write-race --work <empty dir> [--files N] [--size KiB] [--rounds N] [--pause ms] [--reader none|status|runtime]
                                   rewrite many tracked files in turn while
                                   git reads them and count the writes that
                                   fail on a mapped file (Windows error 1224)
  highlight <file> [--language <id>]
                                   a file's syntax tokens, under each line
  highlight-bench [<dir>] [--rounds N]
                                   lexing speed per language over the syntax
                                   samples (default: core's tests/highlight)
  profiles [--config <file>]       commit profiles saved in the config (the
                                   first line names the file read: --config,
                                   GITBELLO_CONFIG, else the real one), the
                                   identities in use not saved and who each
                                   Home repository commits as (read-only)
  in-use <dir>                     programs running files from a folder
                                   (Windows; what blocks deleting it)
  open-with <file> [--icons <dir>] [--open <n> | --other]
                                   the apps Open in > lists for a file, with
                                   ids and icon files, and two lookups' times
                                   (icons written, then reused); --open opens
                                   with app n (0 is the default), --other
                                   shows Other app...
  draft-bench --work <empty dir> [--files N] [--size KiB]
                                   builds a repository and times typing: a
                                   key in a ~4 MB file shown in Changes, then
                                   in Search too; memory with N files unsaved
                                   (20 of 1024 KiB), Save all and its undo
  group-view --work <empty dir> [--whole N]
                                   builds a repository with a ~4 MB file
                                   split over three commit groups and N
                                   whole files (20), and times through the
                                   runtime: the diff's load with one group
                                   and in a view, a view switch, a key typed
                                   in each, and the line counts' refresh
                                   (nothing changed, then N files edited)
                                   with the git calls each made
  avatar <email> [--repo <path>] [--github <owner/repo> --commit <oid>] [--gitlab <url>] [--out <file>]
                                   looks up a profile picture (network; no
                                   cache) and prints where it came from;
                                   --repo takes the hosts from its remotes
                                   and the commit from its GitHub remote

  ssh-bench <repo>... [--file <path>] [--search <text>] [--runs N]
            [--standin] [--ssh-config <file>]
                                   times a status refresh, history's first rows,
                                   a file's diff and a Search on each repository
                                   (folders or ssh:// URLs), then an open tab's
                                   refresh and quiet poll: median and max

  ssh-check <host|ssh-url> [--trust <fp>] [--timeout <s>] [--standin]
            [--ssh-config <file>]
                                   connects as gitbello does: the failure's class
                                   (an unknown key's fingerprint) or the host's git,
                                   with connect, first-command and round-trip times;
                                   --trust adds that key to known_hosts first

Set GITBELLO_LOG=1 to print the git commands a command ran.";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("version" | "--version" | "-V") => {
            println!("gitbello-core {}", gitbello_core::VERSION);
            Ok(())
        }
        Some("graph") => graph(rest),
        Some("graph-bench") => graph_bench(rest),
        Some("status") => repo_cmds::status(rest),
        Some("refs") => repo_cmds::refs(rest),
        Some("worktrees") => repo_cmds::worktrees(rest),
        Some("stashes") => repo_cmds::stashes(rest),
        Some("cleanup") => cleanup_cmd::run(rest),
        Some("shelf-move") => shelf_cmds::move_shelf(rest),
        Some("shelf-drop") => shelf_cmds::drop(rest),
        Some("rename-branch") => shelf_cmds::rename_branch(rest),
        Some("diff") => repo_cmds::diff(rest),
        Some("preview") => repo_cmds::preview(rest),
        Some("find") => repo_cmds::find(rest),
        Some("stream") => stream_cmd::run(rest),
        Some("file-tree") => tree_cmd::run(rest),
        Some("files") => files_cmd::run(rest),
        Some("compare") => repo_cmds::compare(rest),
        Some("patch") => repo_cmds::patch(rest),
        Some("apply-patch") => apply_patch_cmd::run(rest),
        Some("absorb") => repo_cmds::absorb(rest),
        Some("oplog") => oplog_cmd::run(rest),
        Some("askpass") => askpass_cmd::run(rest),
        Some("ignore-rules") => ignore_rules_cmd::run(rest),
        Some("tags") => tags_cmd::run(rest),
        Some("remotes") => remotes_cmd::run(rest),
        Some("range-diff") => range_diff_cmd::run(rest),
        Some("fast-forward") => fast_forward_cmd::run(rest),
        Some("stack") => stack_cmd::run(rest),
        Some("stack-push") => stack_cmd::push(rest),
        Some("restack") => restack_cmd::run(rest),
        Some("file-history") => repo_cmds::file_history(rest),
        Some("blame") => repo_cmds::blame(rest),
        Some("definitions") => definitions_cmd::definitions(rest),
        Some("line-history") => repo_cmds::line_history(rest),
        Some("search") => repo_cmds::search(rest),
        Some("palette-files") => repo_cmds::palette_files(rest),
        Some("op-state") => repo_cmds::op_state(rest),
        Some("watch") => repo_cmds::watch(rest),
        Some("config") => repo_cmds::config(rest),
        Some("fixture") => fixture::run(rest),
        Some("home-bench") => repo_cmds::home_bench(rest),
        Some("activity") => repo_cmds::activity(rest),
        Some("busy-bench") => busy_bench::run(rest),
        Some("group-view") => group_view_cmd::run(rest),
        Some("draft-bench") => draft_cmd::run(rest),
        Some("worktree-bench") => worktree_bench::run(rest),
        Some("write-race") => write_race::run(rest),
        Some("in-use") => in_use(rest),
        Some("open-with") => open_with_cmd::run(rest),
        Some("highlight") => highlight_cmds::highlight(rest),
        Some("highlight-bench") => highlight_cmds::bench(rest),
        Some("avatar") => avatar(rest),
        Some("profiles") => profiles_cmd::run(rest),
        Some("ssh-bench") => ssh_bench::run(rest),
        Some("ssh-check") => ssh_check::run(rest),
        Some("help" | "--help" | "-h") | None => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}

fn avatar(args: &[String]) -> Result<()> {
    use gitbello_core::avatars::{
        AvatarRequest, AvatarSources, CurlRunner, Endpoints, GithubRemote, Lookup, RemoteHosts,
    };
    use gitbello_core::backend::{CliBackend, GitBackend};
    use gitbello_core::git::CancelToken;
    let Some((email, mut rest)) = args.split_first() else {
        bail!("avatar needs an email");
    };
    let mut request = AvatarRequest {
        email: email.clone(),
        ..AvatarRequest::default()
    };
    let mut out = None;
    let mut repo = None;
    while let [flag, value, tail @ ..] = rest {
        match flag.as_str() {
            "--repo" => repo = Some(PathBuf::from(value)),
            "--github" => {
                request.hosts.github = Some(GithubRemote {
                    remote: "origin".into(),
                    repo: value.clone(),
                })
            }
            "--commit" => request.commit = Some(value.clone()),
            "--gitlab" => request
                .hosts
                .gitlab
                .push(value.trim_end_matches('/').to_string()),
            "--out" => out = Some(PathBuf::from(value)),
            other => bail!("unknown option `{other}`"),
        }
        rest = tail;
    }
    if !rest.is_empty() {
        bail!("`{}` needs a value", rest[0]);
    }
    let Some(curl) = CurlRunner::discover() else {
        bail!("curl was not found");
    };
    println!("curl: {}", curl.executable().display());
    let cancel = CancelToken::new();
    let started = Instant::now();
    if let Some(repo) = repo {
        let backend = CliBackend::new(repo_cmds::runner()?);
        let remotes = backend.remotes(&repo, &cancel)?;
        let hosts = RemoteHosts::from_remotes(&remotes);
        request.hosts.github = request.hosts.github.or(hosts.github);
        request.hosts.gitlab.extend(hosts.gitlab);
        request.repo = Some(repo);
        request.find_commit(&backend, &cancel);
        println!(
            "github: {}, commit: {} ({:.0} ms)",
            request
                .hosts
                .github
                .as_ref()
                .map_or("none", |g| g.repo.as_str()),
            request.commit.as_deref().unwrap_or("none"),
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    let sources = AvatarSources::new(Some(curl), Endpoints::default());
    let lookup = sources.lookup(&request, &cancel);
    let elapsed = started.elapsed();
    match lookup {
        Lookup::Found {
            bytes,
            format,
            source,
        } => {
            println!(
                "found: {source:?}, {} bytes of {}",
                bytes.len(),
                format.extension()
            );
            if let Some(out) = out {
                std::fs::write(&out, &bytes)?;
                println!("wrote {}", out.display());
            }
        }
        Lookup::Missing => println!("no picture"),
        Lookup::Unavailable => println!("unavailable (offline, rate limit or a server error)"),
    }
    println!("time: {:.0} ms", elapsed.as_secs_f64() * 1000.0);
    Ok(())
}

fn in_use(args: &[String]) -> Result<()> {
    let [dir] = args else {
        bail!("in-use needs exactly one folder");
    };
    let started = Instant::now();
    let found = gitbello_core::in_use::processes_using(PathBuf::from(dir).as_path());
    for process in &found {
        println!("{process}  {}", process.file.display());
    }
    eprintln!(
        "{} process(es) in {:.0} ms",
        found.len(),
        started.elapsed().as_secs_f64() * 1e3
    );
    Ok(())
}

fn load(path: PathBuf) -> Result<(GraphLoader, Duration)> {
    let runner = repo_cmds::runner()?;
    let started = Instant::now();
    let loader = GraphLoader::start(runner, path);
    loop {
        let progress = loader.progress();
        match progress.state {
            LoadState::Loading => std::thread::sleep(Duration::from_millis(1)),
            LoadState::Done => return Ok((loader, started.elapsed())),
            LoadState::Cancelled => bail!("graph load was cancelled"),
            LoadState::Failed(err) => return Err(err).context("graph load failed"),
        }
    }
}

fn graph(args: &[String]) -> Result<()> {
    let mut path = None;
    let mut rows: Range<usize> = 0..50;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--rows" => {
                let spec = iter.next().context("--rows needs a range like 0..50")?;
                rows = parse_range(spec)?;
            }
            other if path.is_none() => path = Some(PathBuf::from(other)),
            other => bail!("unexpected argument `{other}`"),
        }
    }
    let path = path.context("graph needs a repository path")?;
    let (loader, _) = load(path)?;
    let index = loader.index();
    let count = rows.end.saturating_sub(rows.start);
    let layouts = index.layouts(rows.start, count);
    let width = layouts.iter().map(RowLayout::width).max().unwrap_or(0);
    for (offset, layout) in layouts.iter().enumerate() {
        let row = rows.start + offset;
        let Some(commit) = index.commit(row) else {
            break;
        };
        println!(
            "{row:>7}  {:<width$}  {}  {}  ({})",
            ascii_row(layout),
            commit.short_hash(),
            commit.subject,
            commit.author_name,
            width = usize::from(width) * 2,
        );
    }
    eprintln!(
        "{} rows loaded, showing {}..{}",
        index.row_count(),
        rows.start,
        rows.start + layouts.len()
    );
    Ok(())
}

fn parse_range(spec: &str) -> Result<Range<usize>> {
    let (a, b) = spec
        .split_once("..")
        .with_context(|| format!("invalid range `{spec}`, expected a..b"))?;
    let start: usize = a.parse().with_context(|| format!("invalid start `{a}`"))?;
    let end: usize = b.parse().with_context(|| format!("invalid end `{b}`"))?;
    if end < start {
        bail!("range end {end} is before start {start}");
    }
    Ok(start..end)
}

/// Rough one-line picture of a row: `*` commit, `|` lane, `/` `\` joins and forks.
fn ascii_row(layout: &RowLayout) -> String {
    let width = usize::from(layout.width());
    let mut cells = vec![' '; width * 2];
    for segment in &layout.segments {
        let from = usize::from(segment.from) * 2;
        let to = usize::from(segment.to) * 2;
        let mark = match segment.kind {
            SegmentKind::Pass => '|',
            _ if from == to => '|',
            SegmentKind::In if from > to => '/',
            SegmentKind::In => '\\',
            SegmentKind::Out if to > from => '\\',
            SegmentKind::Out => '/',
        };
        let cell = if from == to { from } else { from.max(to) - 1 };
        if cells[cell] == ' ' {
            cells[cell] = mark;
        }
    }
    cells[usize::from(layout.column) * 2] = '*';
    cells.into_iter().collect::<String>().trim_end().to_owned()
}

fn graph_bench(args: &[String]) -> Result<()> {
    let [path] = args else {
        bail!("graph-bench needs exactly one repository path");
    };
    let path = PathBuf::from(path);
    let git = repo_cmds::runner()?.version();
    let (loader, wall) = load(path.clone())?;
    let progress = loader.progress();
    let index = loader.index();
    let memory = index.memory();
    let rows = index.row_count();
    let slice = time_slices(&index);

    println!("repo            {}", path.display());
    println!("git             {git}");
    println!("commits         {rows}");
    println!(
        "first page      {:.1} ms ({} rows)",
        ms(progress.first_page),
        gitbello_core::graph::FIRST_PAGE_ROWS
    );
    println!("full index      {:.1} ms", ms(progress.total));
    println!("wall            {:.1} ms", wall.as_secs_f64() * 1e3);
    println!("max lanes       {}", index.max_width());
    println!(
        "index memory    {:.2} MiB ({:.1} bytes/commit, target < 150)",
        memory.index_bytes as f64 / MIB,
        memory.index_bytes as f64 / rows.max(1) as f64
    );
    println!(
        "string memory   {:.2} MiB",
        memory.string_bytes as f64 / MIB
    );
    println!(
        "50-row slice    avg {:.1} us, max {:.1} us ({} samples)",
        slice.avg_us, slice.max_us, slice.samples
    );
    let hash = index
        .commit(rows / 2)
        .map(|c| c.hash_hex())
        .unwrap_or_default();
    let max_chunk = max_chunk_us(&index, "fix");
    let started = Instant::now();
    let mut copy = GraphIndex::new();
    copy.extend_from(&index)?;
    println!(
        "reload copy     {:.1} ms (an incremental reload re-adds the old rows)",
        started.elapsed().as_secs_f64() * 1e3
    );
    drop(copy);
    drop(index);
    for query in [
        "fix",
        "Junio",
        "zzzqqqxx",
        &hash[..hash.len().min(8)],
        &hash[..3],
    ] {
        let (matches, took) = time_search(&loader, query);
        println!(
            "search {query:<9} {matches} matches in {:.1} ms",
            took.as_secs_f64() * 1e3
        );
    }
    time_outside_head(&loader, &path)?;
    println!(
        "search chunk    max {:.1} us per {SEARCH_CHUNK_ROWS} rows (read lock held)",
        max_chunk
    );
    let runner = repo_cmds::runner()?;
    let author = loader
        .index()
        .commit(0)
        .map(|c| format!("author:{}", c.author_email))
        .unwrap_or_default();
    for (text, filters) in [
        ("fix", &[][..]),
        ("", &["path:builtin/"][..]),
        ("fix", &["path:builtin/"][..]),
        ("", &["path:Documentation/RelNotes/"][..]),
        // Revisions and ref names (the named pass).
        ("v2.4", &[][..]),
        ("HEAD~1000", &[][..]),
        // Qualifiers: the index's (author, dates, merges) and `on:` refs.
        ("", &[author.as_str()][..]),
        ("", &["since:1y"][..]),
        ("", &["merges:only"][..]),
        ("", &["on:HEAD~1000"][..]),
        ("fix", &[author.as_str(), "since:5y", "merges:none"][..]),
    ] {
        time_filter(&loader, &runner, &path, text, filters);
    }
    Ok(())
}

/// Finding which branches have the commits HEAD lacks: for HEAD, then as if a
/// commit halfway down were checked out.
fn time_outside_head(loader: &GraphLoader, path: &Path) -> Result<()> {
    use gitbello_core::backend::{CliBackend, GitBackend};

    let backend = CliBackend::new(repo_cmds::runner()?);
    let cancel = gitbello_core::git::CancelToken::new();
    let refs = backend.refs(path, &cancel)?;
    let head = backend.status(path, &cancel)?.oid.unwrap_or_default();
    let index = loader.index();
    let halfway = index
        .commit(index.row_count() / 2)
        .map(|c| c.hash_hex())
        .unwrap_or_default();
    for (name, head) in [("HEAD", head), ("halfway", halfway)] {
        let started = Instant::now();
        let Some(found) = OutsideHead::find(&index, &head, &refs) else {
            continue;
        };
        println!(
            "outside {name:<8}{} commits in {} sets of {} refs in {:.1} ms",
            found.commit_count(),
            found.set_count(),
            refs.len(),
            started.elapsed().as_secs_f64() * 1e3
        );
    }
    Ok(())
}

/// A search with its git passes (message, paths, refs), then the filtered
/// history of its matches ("only matches"). `filters` are qualifier tokens.
fn time_filter(
    loader: &GraphLoader,
    runner: &GitRunner,
    repo: &Path,
    text: &str,
    filters: &[&str],
) {
    let parsed: Vec<HistoryFilter> = filters
        .iter()
        .filter_map(|t| HistoryFilter::parse(t))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let query = gitbello_core::graph::HistoryQuery::with_filters(text, &parsed, now, 0);
    let paths = filters;
    let Some(search) = CommitSearch::new(&query, loader.reader()) else {
        return;
    };
    let began = Instant::now();
    search.run_now(Some((runner, repo)));
    let searched = began.elapsed();
    let rows = search.match_rows();
    let began = Instant::now();
    let filtered = FilteredGraph::build(&loader.index(), &rows);
    let built = began.elapsed();
    let began = Instant::now();
    let slice = filtered.index().layouts(0, 50.min(filtered.row_count()));
    let first = began.elapsed();
    std::hint::black_box(slice);
    let label = match (text.is_empty(), paths.is_empty()) {
        (false, true) => format!("text {text:?}"),
        (true, false) => format!("{paths:?}"),
        _ => format!("text {text:?} {paths:?}"),
    };
    println!(
        "filter {label}: {} matches, search with passes {:.1} ms, filtered build {:.1} ms, first 50 rows {:.2} ms",
        rows.len(),
        searched.as_secs_f64() * 1e3,
        built.as_secs_f64() * 1e3,
        first.as_secs_f64() * 1e3
    );
}

/// A whole search of the loaded graph, as one job runs it.
fn time_search(loader: &GraphLoader, query: &str) -> (usize, Duration) {
    let Some(search) = CommitSearch::new(
        &gitbello_core::graph::HistoryQuery::text(query),
        loader.reader(),
    ) else {
        return (0, Duration::ZERO);
    };
    let began = Instant::now();
    search.run_now(None);
    (search.match_count(), began.elapsed())
}

/// The longest single chunk of a search for `query`: how long the read lock
/// is held at most.
fn max_chunk_us(index: &GraphIndex, query: &str) -> f64 {
    let Some(mut matcher) = CommitMatcher::new(query) else {
        return 0.0;
    };
    let mut max = Duration::ZERO;
    let mut found = Vec::new();
    for start in (0..index.row_count()).step_by(SEARCH_CHUNK_ROWS) {
        found.clear();
        let began = Instant::now();
        matcher.scan(index, start..start + SEARCH_CHUNK_ROWS, &mut found);
        max = max.max(began.elapsed());
    }
    std::hint::black_box(found);
    max.as_secs_f64() * 1e6
}

const MIB: f64 = 1024.0 * 1024.0;

fn ms(duration: Option<Duration>) -> f64 {
    duration.map_or(f64::NAN, |d| d.as_secs_f64() * 1e3)
}

struct SliceTiming {
    avg_us: f64,
    max_us: f64,
    samples: usize,
}

/// Times `layouts` + `commit` for 50-row windows spread over the history, as
/// the UI does when scrolling.
fn time_slices(index: &GraphIndex) -> SliceTiming {
    const WINDOW: usize = 50;
    let rows = index.row_count();
    let samples = 400.min(rows.max(1));
    let step = (rows / samples).max(1);
    let mut total = Duration::ZERO;
    let mut max = Duration::ZERO;
    let mut sink = 0usize;
    for i in 0..samples {
        let start = (i * step + i % 7 * 31) % rows.max(1);
        let began = Instant::now();
        let layouts = index.layouts(start, WINDOW);
        for row in start..start + layouts.len() {
            if let Some(commit) = index.commit(row) {
                sink = sink.wrapping_add(commit.subject.len());
            }
        }
        sink = sink.wrapping_add(layouts.iter().map(|l| l.segments.len()).sum::<usize>());
        let took = began.elapsed();
        total += took;
        max = max.max(took);
    }
    std::hint::black_box(sink);
    SliceTiming {
        avg_us: total.as_secs_f64() * 1e6 / samples as f64,
        max_us: max.as_secs_f64() * 1e6,
        samples,
    }
}
