//! `gitbello-cli apply-patch`: what a patch file holds and what git's checks
//! say about applying it, as Apply patch's form shows them; with
//! `--changes` or `--commits` it applies it.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use gitbello_core::apply_patch::{
    parse_patch, read_patch_files, PatchFailure, PatchFileChange, PatchFormat,
};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;

use crate::repo_cmds::{print_command_log, runner};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Apply {
    No,
    Changes,
    Commits,
}

pub fn run(args: &[String]) -> Result<()> {
    let mut root = None;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut apply = Apply::No;
    let mut time = false;
    for arg in args {
        match arg.as_str() {
            "--changes" => apply = Apply::Changes,
            "--commits" => apply = Apply::Commits,
            "--time" => time = true,
            other if root.is_none() => root = Some(PathBuf::from(other)),
            other => files.push(PathBuf::from(other)),
        }
    }
    let root = root.context("apply-patch needs a worktree root")?;
    if files.is_empty() {
        bail!("apply-patch needs a patch file");
    }
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    let started = Instant::now();
    let (sources, bytes) = read_patch_files(&files).map_err(anyhow::Error::msg)?;
    let patch = parse_patch(&bytes).context("not a patch")?;
    let parsed = started.elapsed();
    for source in &sources {
        println!("file {}", source.display());
    }
    let format = match patch.format {
        PatchFormat::Diff => "diff",
        PatchFormat::Mailbox => "mailbox",
    };
    println!("{format}: {} bytes", bytes.len());
    for commit in &patch.commits {
        println!("commit {} ({})", commit.subject, commit.author);
    }
    for file in &patch.files {
        let change = match file.change {
            PatchFileChange::Added => "A",
            PatchFileChange::Deleted => "D",
            PatchFileChange::Modified => "M",
            PatchFileChange::Renamed => "R",
            PatchFileChange::Copied => "C",
        };
        let from = file
            .old_path
            .as_ref()
            .map_or(String::new(), |p| format!("{} → ", p.display()));
        let counts = if file.binary {
            "binary".to_owned()
        } else {
            format!("+{} -{}", file.added, file.removed)
        };
        println!("{change} {from}{} {counts}", file.path.display());
    }
    let check = backend.check_patch(&root, &bytes, &cancel)?;
    let checked = started.elapsed();
    if check.is_clean() {
        println!("check: applies cleanly");
    } else {
        for (path, failure) in &check.failing {
            let why = match failure {
                PatchFailure::DoesNotApply => "does not apply".to_owned(),
                PatchFailure::AlreadyExists => "already exists".to_owned(),
                PatchFailure::Missing => "missing".to_owned(),
                PatchFailure::DiffersFromIndex => "differs from the index".to_owned(),
                PatchFailure::Other(text) => text.clone(),
            };
            println!("check: {} {why}", path.display());
        }
        if let Some(error) = &check.error {
            println!("check: {error}");
        }
        match &check.three_way {
            Some(conflicts) => {
                println!("3-way: applies with {} conflicted file(s)", conflicts.len());
                for path in conflicts {
                    println!("  conflict {}", path.display());
                }
            }
            None => println!("3-way: does not apply"),
        }
    }
    match apply {
        Apply::No => {}
        _ if !check.applies() => bail!("the patch does not apply"),
        Apply::Changes => {
            backend.apply_patch_file(&root, &bytes, !check.is_clean(), &cancel)?;
            println!("applied to the working copy");
        }
        Apply::Commits => {
            if patch.format != PatchFormat::Mailbox {
                bail!("a plain diff has no commits");
            }
            let stopped = backend.apply_mailbox(&root, &bytes, &cancel)?;
            println!(
                "{}",
                if stopped {
                    "git am stopped at a patch"
                } else {
                    "committed"
                }
            );
        }
    }
    if time {
        println!(
            "time: read {:.1} ms, check {:.1} ms, total {:.1} ms",
            parsed.as_secs_f64() * 1000.0,
            (checked - parsed).as_secs_f64() * 1000.0,
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    print_command_log(&backend);
    Ok(())
}
