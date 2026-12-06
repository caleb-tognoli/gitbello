//! `gitbello-cli stack` and `stack-push`: the stacks of a repository with
//! each branch's state, and what Push stack would do (or does).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend, ProgressSink};
use gitbello_core::git::CancelToken;
use gitbello_core::repo::RefKind;
use gitbello_core::runtime::{
    check_stacks_merged, plan_stack_push, push_stack_job, read_stacks_from, record_stack_links,
};
use gitbello_core::stack::{
    LinkEdit, LinkSource, MergeKind, Parent, PushAction, PushSkipReason, Stack, StackMember,
};

use crate::repo_cmds::{print_command_log, runner};

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

fn short(oid: &str) -> &str {
    &oid[..oid.len().min(7)]
}

/// `gitbello-cli stack <root> [--squash] [--record] [--time]`.
pub fn run(args: &[String]) -> Result<()> {
    let mut root = None;
    let (mut squash, mut record, mut time) = (false, false, false);
    for arg in args {
        match arg.as_str() {
            "--squash" => squash = true,
            "--record" => record = true,
            "--time" => time = true,
            other if other.starts_with("--") => bail!("unknown option {other}"),
            other => root = Some(PathBuf::from(other)),
        }
    }
    let root = root.context("stack needs a worktree root")?;
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    let log = backend.runner().log();
    let started = Instant::now();
    // The app reads the stacks from the refs it already has: timed apart.
    let refs = backend.refs(&root, &cancel)?;
    let paths = backend.repo_paths(&root, &cancel)?;
    let refs_time = started.elapsed();
    let before = log.latest_seq();
    let at = Instant::now();
    let mut stacks = read_stacks_from(&backend, &root, &refs, &paths.common_dir, &cancel)?;
    let read = at.elapsed();
    let read_processes = log.latest_seq() - before;
    let mut squash_time = None;
    if squash {
        let at = Instant::now();
        let seq = log.latest_seq();
        check_stacks_merged(&backend, &root, &mut stacks, &cancel)?;
        squash_time = Some((at.elapsed(), log.latest_seq() - seq));
    }
    if stacks.stacks.is_empty() {
        println!("no stacks");
    }
    for stack in &stacks.stacks {
        print_stack(stack);
    }
    for edit in &stacks.pending {
        println!("{}", describe(edit));
    }
    if record && !stacks.pending.is_empty() {
        record_stack_links(&backend, &root, &stacks.pending, &cancel)?;
        println!("recorded {} link change(s)", stacks.pending.len());
    }
    if time {
        println!(
            "time: refs {}, stacks {} ({read_processes} git processes, {} branches)",
            ms(refs_time),
            ms(read),
            refs.iter().filter(|r| r.kind == RefKind::Branch).count()
        );
        if let Some((d, n)) = squash_time {
            println!("time: squash check {} ({n} git processes)", ms(d));
        }
    }
    print_command_log(&backend);
    Ok(())
}

fn print_stack(stack: &Stack) {
    let onto = if stack.onto == stack.base {
        String::new()
    } else {
        format!(", onto {}", stack.onto)
    };
    println!("{} ({}{onto})", stack.base, short(&stack.onto_oid));
    let roots = stack
        .members
        .iter()
        .filter(|m| !matches!(m.parent, Parent::Branch(_)));
    for root in roots {
        print_member(stack, root, 1);
    }
}

fn print_member(stack: &Stack, member: &StackMember, depth: usize) {
    let mut notes = Vec::new();
    if let Some(source) = member.source {
        notes.push(
            match source {
                LinkSource::Recorded => "recorded",
                LinkSource::Inferred => "inferred",
                LinkSource::Renamed => "renamed",
            }
            .to_owned(),
        );
    }
    let state = member.state;
    if let Some(kind) = state.merged {
        notes.push(format!("merged ({})", merge_name(kind)));
    }
    if let Parent::Gone(name) = &member.parent {
        notes.push(format!("parent {name} gone"));
    }
    if let Some(kind) = state.parent_merged {
        notes.push(format!("parent merged ({})", merge_name(kind)));
    }
    if state.parent_missing {
        notes.push("parent merged? (squash check pending)".to_owned());
    }
    if state.out_of_date {
        let parent = member.parent.name().unwrap_or("");
        notes.push(format!("out of date with {parent}"));
    }
    if state.base_moved {
        notes.push("base moved".to_owned());
    }
    if state.up_to_date() && state.merged.is_none() {
        notes.push("up to date".to_owned());
    }
    if let Some(wt) = &member.worktree {
        notes.push(format!("in {}", wt.display()));
    }
    let tip = member
        .parent_tip
        .as_deref()
        .map_or(String::new(), |t| format!(" on {}", short(t)));
    println!(
        "{}{} +{}{tip}  {}",
        "  ".repeat(depth),
        member.branch,
        member.ahead_of_parent,
        notes.join(", ")
    );
    for child in &member.children {
        if let Some(child) = stack.member(child) {
            print_member(stack, child, depth + 1);
        }
    }
}

fn merge_name(kind: MergeKind) -> &'static str {
    match kind {
        MergeKind::Plain => "plain",
        MergeKind::Squash => "squash",
    }
}

fn describe(edit: &LinkEdit) -> String {
    match edit {
        LinkEdit::Set {
            branch,
            parent,
            tip,
        } => format!("to record: {branch} on {parent} at {}", short(tip)),
        LinkEdit::Tip { branch, tip } => format!("to record: {branch}'s parent tip {}", short(tip)),
        LinkEdit::Remove { branch } => format!("to record: {branch} removed"),
        LinkEdit::Forget { branch } => format!("to record: {branch} forgotten (parent gone)"),
    }
}

/// `gitbello-cli stack-push <root> <branch> [--dry-run] [--time]`.
pub fn push(args: &[String]) -> Result<()> {
    let mut rest = Vec::new();
    let (mut dry_run, mut time) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "--time" => time = true,
            other if other.starts_with("--") => bail!("unknown option {other}"),
            other => rest.push(other.to_owned()),
        }
    }
    let [root, branch] = rest.as_slice() else {
        bail!("stack-push needs a worktree root and a branch");
    };
    let root = PathBuf::from(root);
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    let started = Instant::now();
    let plan = plan_stack_push(&backend, &root, branch, &cancel)?;
    let planned = started.elapsed();
    for item in &plan.items {
        let action = match &item.action {
            PushAction::Push => "push".to_owned(),
            PushAction::Publish => "publish".to_owned(),
            PushAction::Force { expected } => format!("force (lease {})", short(expected)),
        };
        println!(
            "{action} {} → {}/{} ({} commits)",
            item.branch, item.remote, item.remote_branch, item.commits
        );
    }
    for skip in &plan.skipped {
        let why = match &skip.reason {
            PushSkipReason::UpToDate => "up to date".to_owned(),
            PushSkipReason::Merged(kind) => format!("merged ({})", merge_name(*kind)),
            PushSkipReason::Behind => "behind: pull".to_owned(),
            PushSkipReason::Diverged => "diverged: pull first".to_owned(),
            PushSkipReason::Operation(op) => format!("{op:?} in progress"),
            PushSkipReason::NoRemote => "no remote".to_owned(),
        };
        println!("skip {}: {why}", skip.branch);
    }
    let forced: Vec<&str> = plan
        .force_list()
        .iter()
        .map(|i| i.branch.as_str())
        .collect();
    if !forced.is_empty() {
        println!("asks first: force pushes {}", forced.join(", "));
    }
    if !dry_run && !plan.items.is_empty() {
        let progress = || -> ProgressSink { Box::new(|_| {}) };
        let result = push_stack_job(&backend, &root, &plan, &progress, &cancel)?;
        let names: Vec<&str> = result.pushed.iter().map(|i| i.branch.as_str()).collect();
        println!("pushed {}", names.join(", "));
    }
    if time {
        println!(
            "time: plan {}, total {}",
            ms(planned),
            ms(started.elapsed())
        );
    }
    print_command_log(&backend);
    Ok(())
}
