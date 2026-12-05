//! `gitbello-cli oplog`: a repository's operation log, and restoring to
//! before one of its entries as the app does.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::oplog::{
    block_message, Head, OpEntry, OpLog, RefAction, RestorePlan, RESTORE_JOB_LABEL,
};

use crate::repo_cmds::{print_command_log, runner};

fn short(oid: Option<&str>) -> &str {
    oid.map_or("-", |o| &o[..7.min(o.len())])
}

fn name(full: &str) -> &str {
    full.strip_prefix("refs/heads/")
        .or_else(|| full.strip_prefix("refs/"))
        .unwrap_or(full)
}

fn head(head: Option<&Head>) -> String {
    match head {
        Some(Head::Branch(b)) => name(b).to_owned(),
        Some(Head::Detached(oid)) => format!("detached {}", short(Some(oid))),
        None => "-".into(),
    }
}

fn print_entry(entry: &OpEntry) {
    println!(
        "#{} {} {} {}",
        entry.id,
        entry.time,
        entry.label,
        entry.worktree.display()
    );
    for change in &entry.refs {
        let subject = change
            .after
            .as_ref()
            .or(change.before.as_ref())
            .and_then(|o| entry.subjects.get(o))
            .map_or(String::new(), |s| format!("  “{s}”"));
        println!(
            "    {} {} → {}{subject}",
            name(&change.name),
            short(change.before.as_deref()),
            short(change.after.as_deref())
        );
    }
    for change in &entry.heads {
        println!(
            "    HEAD {}: {} → {}",
            change.worktree.display(),
            head(change.before.as_ref()),
            head(change.after.as_ref())
        );
    }
}

fn print_plan(plan: &RestorePlan) {
    println!("restore to before #{}:", plan.entry);
    for r in &plan.refs {
        let verb = match r.action {
            RefAction::Move => "moves",
            RefAction::Recreate => "recreates",
            RefAction::Delete => "deletes",
            RefAction::Keep => "keeps",
        };
        let at = r
            .worktree
            .as_ref()
            .map_or(String::new(), |w| format!(" (in {})", w.display()));
        let pushed = if r.pushed {
            " ⚠ next push needs force"
        } else if r.fetched {
            " (fetched)"
        } else {
            ""
        };
        println!(
            "    {verb} {} {} → {}{at}{pushed}",
            name(&r.name),
            short(r.from.as_deref()),
            short(r.to.as_deref())
        );
    }
    for h in &plan.heads {
        println!(
            "    checks out {} in {} (was {})",
            head(Some(&h.to)),
            h.worktree.display(),
            head(Some(&h.from))
        );
    }
    if let Some(block) = &plan.block {
        println!("    blocked: {}", block_message(block));
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let mut root = None;
    let mut restore: Option<u64> = None;
    let (mut dry_run, mut time) = (false, false);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--restore" => {
                let id = iter.next().context("--restore needs an entry number")?;
                restore = Some(id.trim_start_matches('#').parse().context("entry number")?);
            }
            "--dry-run" => dry_run = true,
            "--time" => time = true,
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("oplog needs a worktree root")?;
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    let oplog = OpLog::new();
    let started = Instant::now();
    let snapshot = backend.ref_snapshot(&root, &cancel)?;
    let snapshot_time = started.elapsed();
    let started = Instant::now();
    let entries = oplog.entries(&backend, &root, &cancel)?;
    let read_time = started.elapsed();
    match restore {
        None => {
            for entry in entries.iter().rev() {
                print_entry(entry);
            }
            if entries.is_empty() {
                println!("no entries");
            }
        }
        Some(id) => {
            let started = Instant::now();
            let plan = oplog.plan(&backend, &root, id, &cancel)?;
            let plan_time = started.elapsed();
            print_plan(&plan);
            if time {
                println!("plan: {plan_time:?}");
            }
            if !dry_run {
                if plan.block.is_some() {
                    bail!("the restore is blocked");
                }
                // Logged like the app's restore job.
                let started = Instant::now();
                let capture = oplog.begin(&backend, &root, RESTORE_JOB_LABEL);
                oplog.restore(&backend, &root, &plan, &cancel)?;
                if let Some(capture) = capture {
                    oplog.finish(&backend, capture);
                }
                println!("restored");
                if time {
                    println!("restore: {:?}", started.elapsed());
                }
            }
        }
    }
    if time {
        println!(
            "snapshot: {snapshot_time:?} ({} refs, {} worktrees); read log: {read_time:?} ({} entries)",
            snapshot.refs.len(),
            snapshot.heads.len(),
            entries.len()
        );
    }
    print_command_log(&backend);
    Ok(())
}
