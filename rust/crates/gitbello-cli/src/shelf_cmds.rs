//! Shelf operations as the app runs them (docs/SHELF_OPERATIONS.md):
//! `shelf-move`, `shelf-drop` and `rename-branch`, which rewrite the stash
//! list: throwaway repos only.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Result};
use gitbello_core::backend::{CliBackend, GitBackend};
use gitbello_core::git::CancelToken;
use gitbello_core::ops::RefOp;
use gitbello_core::repo::{shelves, Shelf};
use gitbello_core::runtime::{drop_shelves, move_branch_shelves, move_one_shelf};

use crate::repo_cmds::{print_command_log, runner};

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

fn short(oid: &str) -> &str {
    &oid[..7.min(oid.len())]
}

fn describe(shelf: &Shelf) -> String {
    let auto = if shelf.auto { " (auto)" } else { "" };
    format!(
        "{} {}: {}{auto}",
        short(&shelf.oid),
        shelf.branch.as_deref().unwrap_or("-"),
        shelf.name
    )
}

/// The shelf whose commit starts with `prefix`.
fn find(backend: &CliBackend, repo: &Path, prefix: &str) -> Result<Shelf> {
    let list = shelves(&backend.stashes(repo, &CancelToken::new())?);
    let mut found = list.into_iter().filter(|s| s.oid.starts_with(prefix));
    match (found.next(), found.next()) {
        (Some(shelf), None) => Ok(shelf),
        (None, _) => bail!("no shelf starts with {prefix}"),
        (Some(_), Some(_)) => bail!("{prefix} names more than one shelf"),
    }
}

fn print_shelves(backend: &CliBackend, repo: &Path) -> Result<()> {
    for shelf in shelves(&backend.stashes(repo, &CancelToken::new())?) {
        println!("  {}", describe(&shelf));
    }
    Ok(())
}

/// `shelf-move <root> <oid> <branch>`.
pub fn move_shelf(args: &[String]) -> Result<()> {
    let [repo, oid, branch] = args else {
        bail!("shelf-move needs a repository path, a shelf commit and a branch");
    };
    let repo = PathBuf::from(repo);
    let backend = CliBackend::new(runner()?);
    let shelf = find(&backend, &repo, oid)?;
    let started = Instant::now();
    let moved = move_one_shelf(&backend, &repo, &shelf.oid, branch, &CancelToken::new())?;
    println!(
        "moved {} from {} to {} in {:.0} ms",
        short(&moved.oid),
        moved.from.as_deref().unwrap_or("-"),
        moved.to,
        ms(started)
    );
    print_shelves(&backend, &repo)?;
    print_command_log(&backend);
    Ok(())
}

/// `shelf-drop <root> <oid>...`.
pub fn drop(args: &[String]) -> Result<()> {
    let Some((repo, oids)) = args.split_first().filter(|(_, o)| !o.is_empty()) else {
        bail!("shelf-drop needs a repository path and shelf commits");
    };
    let repo = PathBuf::from(repo);
    let backend = CliBackend::new(runner()?);
    let oids = oids
        .iter()
        .map(|o| find(&backend, &repo, o).map(|s| s.oid))
        .collect::<Result<Vec<_>>>()?;
    let started = Instant::now();
    let dropped = drop_shelves(&backend, &repo, &oids, &CancelToken::new())?;
    for shelf in &dropped {
        println!("dropped {}  ({})", short(&shelf.oid), shelf.subject);
    }
    println!("{} dropped in {:.0} ms; left:", dropped.len(), ms(started));
    print_shelves(&backend, &repo)?;
    print_command_log(&backend);
    Ok(())
}

/// `rename-branch <root> <old> <new>`: the rename, then its shelves follow.
pub fn rename_branch(args: &[String]) -> Result<()> {
    let [repo, old, new] = args else {
        bail!("rename-branch needs a repository path, the branch and its new name");
    };
    let repo = PathBuf::from(repo);
    let backend = CliBackend::new(runner()?);
    let cancel = CancelToken::new();
    let started = Instant::now();
    let op = RefOp::RenameBranch {
        old: old.clone(),
        new: new.clone(),
    };
    backend.ref_op(&repo, &op, &cancel)?;
    println!("renamed {old} to {new} in {:.0} ms", ms(started));
    let started = Instant::now();
    move_branch_shelves(&backend, &repo, old, new, &cancel)?;
    println!("shelves followed in {:.0} ms:", ms(started));
    print_shelves(&backend, &repo)?;
    print_command_log(&backend);
    Ok(())
}
