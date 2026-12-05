//! `gitbello-cli fast-forward`: the local branches only behind their
//! upstream, and fast-forwarding them as Repository → Fast-forward ▸ All
//! does.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::runtime::{fast_forward_candidates, fast_forward_job, SkipReason};

use crate::repo_cmds::{print_command_log, runner};

pub fn run(args: &[String]) -> Result<()> {
    let mut root = None;
    let (mut dry_run, mut time) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "--time" => time = true,
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("fast-forward needs a worktree root")?;
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    let started = Instant::now();
    let candidates = fast_forward_candidates(&backend.refs(&root, &cancel)?);
    let read = started.elapsed();
    if candidates.is_empty() {
        println!("no branch is only behind its upstream");
    }
    for c in &candidates {
        println!("{} ↓{} → {}", c.branch, c.behind, c.upstream);
    }
    if !dry_run && !candidates.is_empty() {
        let result = fast_forward_job(&backend, &root, &candidates, &cancel)?;
        for m in &result.moved {
            let at = m
                .worktree
                .as_ref()
                .map_or(String::new(), |w| format!(" (in {})", w.display()));
            println!("moved {} {} → {}{at}", m.branch, &m.from[..7], &m.to[..7]);
        }
        for s in &result.skipped {
            let why = match &s.reason {
                SkipReason::NotBehind => "no longer only behind".to_owned(),
                SkipReason::Operation(op) => format!("{op:?} in progress"),
                SkipReason::LocalChanges => "local changes would be overwritten".to_owned(),
                SkipReason::Failed(text) => text.clone(),
            };
            println!("skipped {}: {why}", s.branch);
        }
    }
    if time {
        println!(
            "time: refs {:.1} ms, total {:.1} ms",
            read.as_secs_f64() * 1000.0,
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    print_command_log(&backend);
    Ok(())
}
