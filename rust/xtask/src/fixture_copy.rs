//! Copies of the smoke fixtures: built once, copied into every shard.
//!
//! Building them runs hundreds of git processes (12-45 s on Windows);
//! copying is file work. git writes absolute paths into its metadata (a
//! remote's URL in `.git/config`, a worktree's `.git` file and its `gitdir`
//! back-link), so in the copy those point at the copy instead.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

/// Larger files in git's metadata (packs, indexes) never hold a path.
const REWRITE_MAX_BYTES: u64 = 64 * 1024;

/// Copies the fixture folder `from` into `to`, rewriting the absolute paths
/// git wrote into its metadata. Working files are copied as they are, with
/// their modification times, so the copied indexes still match them. git's
/// objects are hard links (git never changes one in place; it writes new
/// files and renames), and its sample hooks are left out: on Windows each new
/// file costs a scan, and those two are 60% of the files.
pub fn copy_fixtures(from: &Path, to: &Path) -> Result<()> {
    let replacements = [
        (slash(from), slash(to)),
        (from.display().to_string(), to.display().to_string()),
    ];
    copy_dir(from, to, Place::Work, &replacements)
        .with_context(|| format!("failed to copy {} to {}", from.display(), to.display()))
}

/// Where in a fixture a folder is.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Working files and folders that hold repositories.
    Work,
    /// A `.git` folder or a bare remote (`*.git`).
    Git,
    /// `objects` inside one: content-addressed, never rewritten.
    Objects,
    /// `hooks` inside one.
    Hooks,
}

fn copy_dir(from: &Path, to: &Path, place: Place, replacements: &[(String, String)]) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        let source = entry.path();
        let dest = to.join(&name);
        if entry.file_type()?.is_dir() {
            let inner = match place {
                Place::Work if name_text.ends_with(".git") => Place::Git,
                Place::Git if name_text == "objects" => Place::Objects,
                Place::Git if name_text == "hooks" => Place::Hooks,
                other => other,
            };
            copy_dir(&source, &dest, inner, replacements)?;
            continue;
        }
        match place {
            Place::Hooks if name_text.ends_with(".sample") => {}
            Place::Objects => {
                if fs::hard_link(&source, &dest).is_err() {
                    fs::copy(&source, &dest)?;
                }
            }
            // A worktree's `.git` file, or anything in git's metadata.
            _ if (place != Place::Work || name_text == ".git")
                && entry.metadata()?.len() <= REWRITE_MAX_BYTES =>
            {
                let bytes = fs::read(&source)?;
                match rewrite(&bytes, replacements) {
                    Some(text) => fs::write(&dest, text)?,
                    None => {
                        fs::copy(&source, &dest)?;
                    }
                }
            }
            _ => {
                fs::copy(&source, &dest)?;
            }
        }
    }
    Ok(())
}

/// The text with every `from` replaced by its `to`, or None when it holds
/// none of them (or is not text).
fn rewrite(bytes: &[u8], replacements: &[(String, String)]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !replacements
        .iter()
        .any(|(from, _)| text.contains(from.as_str()))
    {
        return None;
    }
    let mut text = text.to_owned();
    for (from, to) in replacements {
        text = text.replace(from.as_str(), to);
    }
    Some(text)
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_and_points_git_metadata_at_the_copy() {
        let root =
            std::env::temp_dir().join(format!("gitbello-fixture-copy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let from = root.join("fixtures");
        let to = root.join("s1");
        let from_s = slash(&from);
        fs::create_dir_all(from.join("repo-1/.git/worktrees/repo-1-feature")).unwrap();
        fs::create_dir_all(from.join("repo-1-feature")).unwrap();
        fs::create_dir_all(from.join("repo-1-origin.git")).unwrap();
        let config = format!("[remote \"origin\"]\n\turl = {from_s}/repo-1-origin.git\n");
        fs::write(from.join("repo-1/.git/config"), &config).unwrap();
        fs::write(
            from.join("repo-1/.git/worktrees/repo-1-feature/gitdir"),
            format!("{from_s}/repo-1-feature/.git\n"),
        )
        .unwrap();
        fs::write(
            from.join("repo-1-feature/.git"),
            format!("gitdir: {from_s}/repo-1/.git/worktrees/repo-1-feature\n"),
        )
        .unwrap();
        fs::write(
            from.join("repo-1-origin.git/HEAD"),
            "ref: refs/heads/main\n",
        )
        .unwrap();
        fs::create_dir_all(from.join("repo-1/.git/objects/ab")).unwrap();
        fs::write(from.join("repo-1/.git/objects/ab/cdef"), "object").unwrap();
        fs::create_dir_all(from.join("repo-1/.git/hooks")).unwrap();
        fs::write(
            from.join("repo-1/.git/hooks/pre-commit.sample"),
            "#!/bin/sh\n",
        )
        .unwrap();
        // A tracked file naming the path stays as it is.
        fs::write(from.join("repo-1/notes.txt"), format!("{from_s}\n")).unwrap();

        copy_fixtures(&from, &to).unwrap();

        let to_s = slash(&to);
        let read = |p: &str| fs::read_to_string(to.join(p)).unwrap();
        assert_eq!(
            read("repo-1/.git/config"),
            format!("[remote \"origin\"]\n\turl = {to_s}/repo-1-origin.git\n")
        );
        assert_eq!(
            read("repo-1/.git/worktrees/repo-1-feature/gitdir"),
            format!("{to_s}/repo-1-feature/.git\n")
        );
        assert_eq!(
            read("repo-1-feature/.git"),
            format!("gitdir: {to_s}/repo-1/.git/worktrees/repo-1-feature\n")
        );
        assert_eq!(read("repo-1-origin.git/HEAD"), "ref: refs/heads/main\n");
        assert_eq!(read("repo-1/notes.txt"), format!("{from_s}\n"));
        assert_eq!(read("repo-1/.git/objects/ab/cdef"), "object");
        // The hooks folder is there for tests to add hooks; the samples are not.
        assert!(to.join("repo-1/.git/hooks").is_dir());
        assert!(!to.join("repo-1/.git/hooks/pre-commit.sample").exists());
        // The template is untouched.
        assert_eq!(
            fs::read_to_string(from.join("repo-1/.git/config")).unwrap(),
            config
        );
        let _ = fs::remove_dir_all(&root);
    }
}
