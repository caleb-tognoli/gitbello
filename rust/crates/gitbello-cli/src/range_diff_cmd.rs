//! `gitbello-cli range-diff`: two versions of a branch as Compare's
//! Versions mode pairs them, or one edited commit's interdiff.

use std::path::Path;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::compare::{CompareMode, CompareRequest, CompareSide};
use gitbello_core::diff::{display_text, LineKind};
use gitbello_core::git::CancelToken;
use gitbello_core::range_diff::PairKind;

use crate::repo_cmds::{print_command_log, runner};

fn short(oid: &str) -> &str {
    &oid[..7.min(oid.len())]
}

/// `range-diff <root> <old> <new> [--base <ref>] [--pair N]`: the pairs
/// (newest first, numbered), or pair N's interdiff file by file. Without
/// `--base`, the default branch is origin's HEAD, else `main` or `master`.
pub fn run(args: &[String]) -> Result<()> {
    let mut positional = Vec::new();
    let mut base = None;
    let mut pair = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--base" => base = Some(iter.next().context("--base needs a ref")?.clone()),
            "--pair" => {
                let n: usize = iter.next().context("--pair needs a number")?.parse()?;
                pair = Some(n);
            }
            other => positional.push(other),
        }
    }
    let [root, old, new] = positional[..] else {
        bail!("range-diff needs a worktree root, the old version and the new one");
    };
    let root = Path::new(root);
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    let base = match base {
        Some(base) => Some(base),
        None => {
            let refs = backend.refs(root, &cancel)?;
            gitbello_core::worktrees::default_base(&refs, Some("origin"))
        }
    };
    let request = CompareRequest {
        left: old.to_owned(),
        right: CompareSide::Rev(new.to_owned()),
        mode: Some(CompareMode::Versions),
    };
    let started = Instant::now();
    let cmp = backend.compare_versions(root, &request, base.as_deref(), &cancel)?;
    let elapsed = started.elapsed();
    println!(
        "{} -> {}  (default branch {})  old {} commit(s), new {}",
        cmp.left.name(),
        cmp.right.name(),
        base.as_deref().unwrap_or("none"),
        cmp.only_left,
        cmp.only_right
    );
    if cmp.versions_capped {
        println!("too many commits to pair");
    }
    match pair {
        None => {
            for (n, (commit, pair)) in cmp.commits.iter().zip(&cmp.pairs).enumerate() {
                let mark = match pair.kind {
                    PairKind::Same => '=',
                    PairKind::Edited => '~',
                    PairKind::Dropped => '-',
                    PairKind::Added => '+',
                };
                let old = pair.old.as_deref().map_or("-------", short);
                let new = pair.new.as_deref().map_or("-------", short);
                println!("{n:>3} {mark} {old} {new}  {}", commit.subject);
            }
            eprintln!(
                "{} pair(s) in {:.1} ms",
                cmp.pairs.len(),
                elapsed.as_secs_f64() * 1e3
            );
        }
        Some(n) => {
            let pair = cmp.pairs.get(n).with_context(|| format!("no pair {n}"))?;
            let (Some(old), Some(new)) = (&pair.old, &pair.new) else {
                bail!("pair {n} has one version only");
            };
            let started = Instant::now();
            let focus = backend.compare_interdiff(root, old, new, &cancel)?;
            for file in &focus.files {
                let name = if gitbello_core::range_diff::is_message(&file.path) {
                    "(message)".to_owned()
                } else {
                    file.path.display().to_string()
                };
                let (added, removed) = file.stats.unwrap_or_default();
                println!("== {name}  +{added} -{removed}");
                let diff = backend.diff(root, &focus.target(file), None, &cancel)?;
                for line in diff.lines(0, usize::MAX) {
                    let mark = match line.kind {
                        LineKind::Hunk => "",
                        LineKind::Context => " ",
                        LineKind::Added => "+",
                        LineKind::Removed => "-",
                    };
                    println!("{mark}{}", display_text(line.text));
                }
            }
            eprintln!(
                "{} file(s) in {:.1} ms",
                focus.files.len(),
                started.elapsed().as_secs_f64() * 1e3
            );
        }
    }
    print_command_log(&backend);
    Ok(())
}
