//! `gitbello-cli restack`: what Restack would do for a branch's stack, then
//! does it; `--continue` / `--abort` finish the rebase a paused Restack
//! waits for and carry it on (or end it).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::ops::RefOp;
use gitbello_core::repo::Operation;
use gitbello_core::restack::{RestackCheck, RestackScope, Restacked, RowState};
use gitbello_core::runtime::{check_restack, continue_restack, read_restack_state, restack_job};

use crate::repo_cmds::{print_command_log, runner};

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

fn short(oid: &str) -> &str {
    &oid[..oid.len().min(7)]
}

/// `gitbello-cli restack <root> <branch> [--only] [--dry-run] [--time]`,
/// or `gitbello-cli restack <root> --continue|--abort [--time]` (run in the
/// worktree the paused rebase is in).
pub fn run(args: &[String]) -> Result<()> {
    let mut positional: Vec<String> = Vec::new();
    let (mut only, mut dry_run, mut time, mut cont, mut abort) =
        (false, false, false, false, false);
    for arg in args {
        match arg.as_str() {
            "--only" => only = true,
            "--dry-run" => dry_run = true,
            "--time" => time = true,
            "--continue" => cont = true,
            "--abort" => abort = true,
            other if other.starts_with("--") => bail!("unknown option {other}"),
            other => positional.push(other.to_owned()),
        }
    }
    let root = PathBuf::from(
        positional
            .first()
            .context("restack needs a worktree root")?,
    );
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    if cont || abort {
        return finish(&backend, &root, abort, time, &cancel);
    }
    let branch = positional
        .get(1)
        .context("restack needs a branch (or --continue / --abort)")?;
    let scope = if only {
        RestackScope::Branch
    } else {
        RestackScope::Stack
    };
    let started = Instant::now();
    let check = check_restack(&backend, &root, branch, scope, &cancel)?;
    let checked = started.elapsed();
    print_check(&check);
    if time {
        println!("time: check {}", ms(checked));
    }
    if dry_run || check.up_to_date() {
        print_command_log(&backend);
        return Ok(());
    }
    if !check.blockers.is_empty() {
        bail!("blocked: nothing moved");
    }
    let started = Instant::now();
    let done = restack_job(&backend, &root, &check, &cancel)?;
    let applied = started.elapsed();
    print_done(&done);
    if time {
        println!("time: restack {}", ms(applied));
    }
    print_command_log(&backend);
    Ok(())
}

/// Finishes the paused rebase in `root` (git's continue, or abort) and
/// carries the Restack on.
fn finish(
    backend: &CliBackend,
    root: &std::path::Path,
    abort: bool,
    time: bool,
    cancel: &CancelToken,
) -> Result<()> {
    let state = read_restack_state(backend, root, cancel)?.context("no Restack is paused")?;
    let rebase = Operation::Rebase { interactive: false };
    let started = Instant::now();
    if abort {
        backend.ref_op(root, &RefOp::Abort(rebase), cancel)?;
    } else {
        backend.continue_operation(root, rebase, None, false, cancel)?;
    }
    match continue_restack(backend, root, abort, cancel)? {
        Some(done) => print_done(&done),
        None => println!(
            "still rebasing {} in {} (or run this there)",
            state.rebasing,
            state.worktree.display()
        ),
    }
    if time {
        println!("time: {}", ms(started.elapsed()));
    }
    print_command_log(backend);
    Ok(())
}

fn print_check(check: &RestackCheck) {
    let scope = match check.scope {
        RestackScope::Stack => "",
        RestackScope::Branch => ", this branch only",
    };
    println!("restack {} onto {}{scope}", check.base, check.onto);
    if check.up_to_date() {
        println!("Stack is up to date");
    }
    for row in &check.rows {
        let state = match &row.state {
            RowState::UpToDate => "up to date".to_owned(),
            RowState::Moves => format!("moves {} commit(s)", row.commits),
            RowState::Conflict(stop) => format!(
                "conflicts at {} \"{}\" ({} file(s))",
                short(&stop.oid),
                stop.subject,
                stop.conflicts.len()
            ),
            RowState::Waits(below) => format!("waits for {below}"),
        };
        let mut notes = Vec::new();
        if row.dropped > 0 {
            notes.push(format!("{} already there", row.dropped));
        }
        if row.pushed > 0 && row.moves() {
            notes.push(format!("rewrites {} pushed", row.pushed));
        }
        if let Some(parent) = &row.leaves_parent {
            notes.push(format!("leaves merged {parent}"));
        }
        if let Some(wt) = &row.worktree {
            notes.push(format!("worktree {}", wt.display()));
        }
        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!(" [{}]", notes.join(", "))
        };
        println!("  {} onto {}: {state}{notes}", row.branch, row.onto);
    }
    for merged in &check.merged {
        println!("  {merged}: merged, leaves the stack");
    }
    if let Some(c) = &check.conflict {
        if c.switches {
            println!(
                "runs here: switches {} to {}",
                c.worktree.display(),
                c.branch
            );
        } else {
            println!(
                "conflicts resolved in {} ({})",
                c.worktree.display(),
                c.branch
            );
        }
    }
    let moving = check.worktrees_moving();
    if !moving.is_empty() {
        println!("{} worktree(s) move", moving.len());
    }
    if check.pushed_total() > 0 {
        println!("rewrites {} pushed commit(s)", check.pushed_total());
    }
    for b in &check.blockers {
        println!(
            "blocked by {} ({}): {}",
            b.worktree.display(),
            if b.branch.is_empty() {
                "detached"
            } else {
                &b.branch
            },
            b.reason.id()
        );
    }
}

fn print_done(done: &Restacked) {
    for m in &done.moves {
        let wt = m
            .worktree
            .as_ref()
            .map(|w| format!(" (in {})", w.display()))
            .unwrap_or_default();
        println!(
            "moved {} {} -> {}{wt}",
            m.branch,
            short(&m.from),
            short(&m.to)
        );
    }
    for l in &done.links_before {
        println!("relinked {}", l.branch);
    }
    if let Some(p) = &done.paused {
        println!(
            "paused: {} stops at {} \"{}\" in {}; resolve, then restack {} --continue",
            p.branch,
            short(&p.oid),
            p.subject,
            p.worktree.display(),
            p.worktree.display()
        );
    }
    if done.aborted {
        println!("aborted: the branches above did not move");
    }
    for b in &done.blocked {
        println!(
            "stopped, blocked by {} ({})",
            b.worktree.display(),
            b.reason.id()
        );
    }
    for (wt, branch) in &done.stayed {
        println!("{} stays on {branch} (changes left there)", wt.display());
    }
}
