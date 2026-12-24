//! Worktree helpers for the new-task and cleanup flows (UX.md): where a
//! new task's worktree goes, which branch tasks start from, and which
//! worktrees cleanup offers to remove.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::config::DEFAULT_WORKTREE_TEMPLATE;
use crate::library::has_drive_letter;
use crate::profiles::same_path;
use crate::repo::{Ref, RefKind, Worktree};
use crate::sidebar::Badge;
use crate::ssh::Location;

/// `feature/Login page` → `feature-Login-page`: one folder name, keeping
/// letters, digits, `.`, `_` and `-`; anything else becomes a single `-`.
pub fn branch_slug(branch: &str) -> String {
    let mut out = String::new();
    for c in branch.chars() {
        if c.is_alphanumeric() || c == '.' || c == '_' || c == '-' {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let slug = out.trim_matches(|c| c == '-' || c == '.');
    if slug.is_empty() {
        "worktree".to_owned()
    } else {
        slug.to_owned()
    }
}

/// Expands the `worktree_template` setting for a task on `branch`. `main`
/// is the main worktree (or the bare repository). Keys: `{repo_parent}`,
/// `{repo_name}` (without a `.git` suffix), `{repo}`, `{branch_slug}` and
/// `{branch}`. A relative result is taken relative to `main`.
pub fn worktree_path(template: &str, main: &Path, branch: &str) -> PathBuf {
    if let Some(main) = Location::parse(main) {
        // An absolute template for this computer names nothing on a host.
        let template = if has_drive_letter(Path::new(template)) {
            DEFAULT_WORKTREE_TEMPLATE
        } else {
            template
        };
        let parent = main.parent().unwrap_or_else(|| main.clone());
        let name = main.path.rsplit('/').next().unwrap_or_default();
        let text = expand(template, &main.path, &parent.path, name, branch);
        return if text.starts_with(['/', '~']) {
            main.with_path(text)
        } else {
            main.join(&text)
        }
        .to_path_buf();
    }
    let name = main
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = main.parent().unwrap_or(main);
    let text = expand(
        template,
        &main.to_string_lossy(),
        &parent.to_string_lossy(),
        &name,
        branch,
    );
    // Templates use `/`; show native separators.
    let text = if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text
    };
    let path = PathBuf::from(text);
    if path.is_relative() {
        main.join(path)
    } else {
        path
    }
}

fn expand(template: &str, main: &str, parent: &str, name: &str, branch: &str) -> String {
    template
        .replace("{repo_parent}", parent)
        .replace("{repo_name}", name.strip_suffix(".git").unwrap_or(name))
        .replace("{repo}", main)
        .replace("{branch_slug}", &branch_slug(branch))
        .replace("{branch}", branch)
}

/// Why a new worktree cannot be created at `path` (it must be missing or an
/// empty folder), or `None`.
pub fn new_worktree_path_error(path: &Path) -> Option<&'static str> {
    if path.as_os_str().is_empty() {
        return Some("Enter a folder.");
    }
    match crate::files::read_dir(path) {
        Ok(entries) => {
            (!entries.is_empty()).then_some("That folder already exists and is not empty.")
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(_) if crate::files::try_exists(path).unwrap_or(false) => {
            Some("Something that is not an empty folder is there.")
        }
        Err(_) => Some("That folder cannot be used."),
    }
}

/// `path` when a new worktree can go there, else the first free one of
/// `path-2`, `path-3`… (up to `-99`, then `path` itself, which the add refuses).
pub fn free_worktree_path(path: &Path) -> PathBuf {
    if new_worktree_path_error(path).is_none() || path.file_name().is_none() {
        return path.to_path_buf();
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    (2..=99)
        .map(|n| {
            let numbered = path.with_file_name(format!("{name}-{n}"));
            // `with_file_name` puts Windows' separator into a host's URL.
            Location::parse(&numbered).map_or(numbered, |l| l.to_path_buf())
        })
        .find(|candidate| new_worktree_path_error(candidate).is_none())
        .unwrap_or_else(|| path.to_path_buf())
}

/// What the worktree strip calls the worktree at `path`: its folder name,
/// without `main`'s name (less a `.git` suffix) and one `-`, `_` or `.` in
/// front, ignoring ASCII case (`shop-login` next to `shop` → `login`). The
/// main worktree, and a name that would end up empty, keep the folder name.
pub fn short_name(path: &Path, main: Option<&Path>) -> String {
    let folder = folder_name(path);
    let Some(main) = main.filter(|m| !m.components().eq(path.components())) else {
        return folder;
    };
    let repo = folder_name(main);
    let repo = repo.strip_suffix(".git").unwrap_or(&repo);
    let rest = folder
        .get(..repo.len())
        .filter(|head| !repo.is_empty() && head.eq_ignore_ascii_case(repo))
        .and_then(|_| folder[repo.len()..].strip_prefix(['-', '_', '.']))
        .filter(|rest| !rest.is_empty());
    rest.map_or_else(|| folder.clone(), str::to_owned)
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

/// Where new tasks start and what cleanup compares against, as a short ref
/// name: `remote`'s default branch (its `HEAD`, else `main` or `master`),
/// else a local `main` or `master`.
pub fn default_base(refs: &[Ref], remote: Option<&str>) -> Option<String> {
    let find = |name: &str| refs.iter().find(|r| r.name == name);
    if let Some(remote) = remote {
        let head = format!("refs/remotes/{remote}/HEAD");
        if let Some(target) = find(&head).and_then(|r| r.symref_target.as_deref()) {
            if let Some(short) = target.strip_prefix("refs/remotes/") {
                return Some(short.to_owned());
            }
        }
        for branch in ["main", "master"] {
            if find(&format!("refs/remotes/{remote}/{branch}")).is_some() {
                return Some(format!("{remote}/{branch}"));
            }
        }
    }
    ["main", "master"]
        .into_iter()
        .find(|b| find(&format!("refs/heads/{b}")).is_some())
        .map(str::to_owned)
}

/// Why cleanup offers a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupReason {
    /// Its branch is merged into the base.
    Merged,
    /// The base has its branch's changes, squashed or rebased.
    Squashed,
    /// Its branch's upstream was deleted (often after a squash merge).
    UpstreamGone,
}

/// A worktree the cleanup flow offers to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupCandidate {
    pub path: PathBuf,
    /// Short branch name.
    pub branch: String,
    pub reason: CleanupReason,
    /// Changed files, when known (removing it shelves or discards them).
    pub changed: Option<usize>,
    /// Of them, the conflicted ones: git can't shelve while there are any.
    pub conflicts: usize,
    /// Commits not on the upstream (when it still has one).
    pub ahead: u32,
    pub locked: bool,
}

/// What tells finished work: the base (`origin/main`), the full names of the
/// local branches merged into it (`merged`) and of those whose changes it has
/// squashed or rebased (`squashed`), and the commits on its first-parent line
/// (`line`, see [`MergedInto::on_line`]).
#[derive(Debug, Clone, Copy)]
pub struct MergedInto<'a> {
    pub base: &'a str,
    pub merged: &'a [String],
    pub squashed: &'a [String],
    pub line: &'a [String],
}

impl MergedInto<'_> {
    /// A branch whose tip is on the base's own line has no commits of its
    /// own there: made from it and not worked on yet, or fast-forwarded into
    /// it. git counts it as merged; it is not finished.
    fn on_line(&self, tip: &str) -> bool {
        !tip.is_empty() && self.line.iter().any(|c| c == tip)
    }
}

/// Why a linked worktree's work is finished: its branch, with commits of its
/// own, is merged into the base (by a merge, or squashed or rebased), or its
/// upstream is gone. `None` for the main worktree, bare, detached or missing
/// worktrees and the base's own branch.
fn finish_reason(wt: &Worktree, refs: &[Ref], into: &MergedInto) -> Option<CleanupReason> {
    let (merged, squashed, base) = (into.merged, into.squashed, into.base);
    if wt.is_main || wt.bare || wt.prunable.is_some() {
        return None;
    }
    let full = wt.branch.as_deref()?;
    let branch = wt.branch_name()?;
    let base_branch = base.rsplit('/').next().unwrap_or(base);
    if branch == base || branch == base_branch {
        return None;
    }
    let r = branch_ref(refs, full);
    let tip = r.map_or_else(
        || wt.head.as_deref().unwrap_or_default(),
        |r| r.target.as_str(),
    );
    let own = !into.on_line(tip);
    if own && merged.iter().any(|m| m == full) {
        Some(CleanupReason::Merged)
    } else if own && squashed.iter().any(|m| m == full) {
        Some(CleanupReason::Squashed)
    } else if r.is_some_and(|r| r.tracking.gone) {
        Some(CleanupReason::UpstreamGone)
    } else {
        None
    }
}

fn branch_ref<'a>(refs: &'a [Ref], full: &str) -> Option<&'a Ref> {
    refs.iter()
        .find(|r| r.kind == RefKind::Branch && r.name == full)
}

/// A linked worktree whose work is finished (its chip's quiet marker).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedWorktree {
    pub path: PathBuf,
    pub reason: CleanupReason,
    /// What it is finished against: the base (`origin/main`) when merged
    /// or squashed, the upstream's remote (`origin`) when gone.
    pub into: String,
}

/// The linked worktrees whose work is finished (see [`finish_reason`]),
/// the current one included.
pub fn finished_worktrees(
    worktrees: &[Worktree],
    refs: &[Ref],
    into: &MergedInto,
) -> Vec<FinishedWorktree> {
    worktrees
        .iter()
        .filter_map(|wt| {
            let reason = finish_reason(wt, refs, into)?;
            let into = match reason {
                CleanupReason::UpstreamGone => wt
                    .branch
                    .as_deref()
                    .and_then(|full| branch_ref(refs, full))
                    .and_then(|r| r.upstream.as_deref())
                    .and_then(|u| u.strip_prefix("refs/remotes/"))
                    .and_then(|u| u.split('/').next())
                    .unwrap_or_default()
                    .to_owned(),
                _ => into.base.to_owned(),
            };
            Some(FinishedWorktree {
                path: wt.path.clone(),
                reason,
                into,
            })
        })
        .collect()
}

/// Linked worktrees whose work is finished (see [`finish_reason`]), except
/// `current`, with what removing them would discard.
pub fn cleanup_candidates(
    worktrees: &[Worktree],
    refs: &[Ref],
    into: &MergedInto,
    badges: &HashMap<PathBuf, Badge>,
    current: &Path,
) -> Vec<CleanupCandidate> {
    let same = |a: &Path, b: &Path| a.components().eq(b.components());
    worktrees
        .iter()
        .filter(|wt| !same(&wt.path, current))
        .filter_map(|wt| {
            let reason = finish_reason(wt, refs, into)?;
            let full = wt.branch.as_deref()?;
            let r = branch_ref(refs, full);
            Some(CleanupCandidate {
                path: wt.path.clone(),
                branch: wt.branch_name()?.to_owned(),
                reason,
                changed: badges.get(&wt.path).map(|b| b.changed),
                conflicts: badges.get(&wt.path).map_or(0, |b| b.conflicts),
                ahead: r.map_or(0, |r| r.tracking.ahead),
                locked: wt.locked.is_some(),
            })
        })
        .collect()
}

/// The linked worktrees in the strip's order (UX.md): the paths of `saved`
/// (the order last kept) that are still among `current`, in their saved
/// place, then the rest of `current` (the linked worktrees in the default
/// order: by folder name, finished ones last) as they come, so a new
/// worktree lands at the end. Paths are written as `current` has them; one
/// that is gone drops out.
pub fn arrange_order(saved: &[String], current: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(current.len());
    for path in saved {
        if let Some(found) = current.iter().find(|c| same_path(c, path)) {
            if !out.iter().any(|o| same_path(o, found)) {
                out.push(found.clone());
            }
        }
    }
    for path in current {
        if !out.iter().any(|o| same_path(o, path)) {
            out.push(path.clone());
        }
    }
    out
}

/// A repository's linked worktrees as the strip and the worktree list have
/// them (UX.md): the pinned ones first, always in the strip, then the
/// others. The main worktree is always pinned and first, so it is not here.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorktreeLayout {
    pub order: Vec<String>,
    /// How many of `order` are pinned.
    pub pinned: usize,
}

impl WorktreeLayout {
    /// The layout of the linked worktrees `current` from the saved order
    /// (see [`arrange_order`]) and the saved pins; one never pinned is not.
    pub fn arrange(saved: &[String], pins: &[String], current: &[String]) -> Self {
        let (mut order, others): (Vec<_>, Vec<_>) = arrange_order(saved, current)
            .into_iter()
            .partition(|path| pins.iter().any(|pin| same_path(pin, path)));
        let pinned = order.len();
        order.extend(others);
        Self { order, pinned }
    }

    /// The pinned worktrees, in order.
    pub fn pins(&self) -> &[String] {
        &self.order[..self.pinned]
    }

    /// Moves `path` before what is then at `index` (counted without it),
    /// among the pinned worktrees or the others: an index past its side of
    /// the line goes to that side's nearest end. The layout as it is when
    /// `path` is not in it.
    pub fn place(&self, path: &str, index: usize, pinned: bool) -> Self {
        let Some(from) = self.order.iter().position(|o| same_path(o, path)) else {
            return self.clone();
        };
        let mut order = self.order.clone();
        let moved = order.remove(from);
        let line = self.pinned - usize::from(from < self.pinned);
        let index = if pinned {
            index.min(line)
        } else {
            index.clamp(line, order.len())
        };
        order.insert(index, moved);
        Self {
            order,
            pinned: line + usize::from(pinned),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Tracking;
    use std::fs;

    fn paths(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_strip_order_keeps_places_and_appends_new_worktrees() {
        // First sight: the default order is kept.
        let current = paths(&["/r/a", "/r/b", "/r/c"]);
        assert_eq!(arrange_order(&[], &current), current);
        // A saved order wins; a new worktree goes last, even if its name
        // sorts first.
        let saved = paths(&["/r/c", "/r/a", "/r/b"]);
        let current = paths(&["/r/0-new", "/r/a", "/r/b", "/r/c"]);
        assert_eq!(
            arrange_order(&saved, &current),
            paths(&["/r/c", "/r/a", "/r/b", "/r/0-new"])
        );
        // A deleted worktree drops out; the others keep their order.
        let current = paths(&["/r/a", "/r/c"]);
        assert_eq!(arrange_order(&saved, &current), paths(&["/r/c", "/r/a"]));
        // Written as git lists them; repeats in the saved list count once.
        let saved = paths(&["\\r\\b\\", "/r/b", "/r/a"]);
        let current = paths(&["/r/a", "/r/b"]);
        assert_eq!(arrange_order(&saved, &current), paths(&["/r/b", "/r/a"]));
    }

    #[test]
    fn pins_come_first_and_new_worktrees_start_unpinned() {
        let layout = |order: &[&str], pinned| WorktreeLayout {
            order: paths(order),
            pinned,
        };
        // First sight: nothing is pinned.
        let current = paths(&["/r/a", "/r/b", "/r/c", "/r/d"]);
        let start = WorktreeLayout::arrange(&[], &[], &current);
        assert_eq!(start, layout(&["/r/a", "/r/b", "/r/c", "/r/d"], 0));
        // Pinned ones go first in the saved order, however they are written;
        // a new worktree goes last, unpinned.
        let saved = paths(&["/r/c", "/r/b", "/r/a"]);
        let read = WorktreeLayout::arrange(&saved, &paths(&["\\r\\a\\", "/r/c"]), &current);
        assert_eq!(read, layout(&["/r/c", "/r/a", "/r/b", "/r/d"], 2));
        assert_eq!(read.pins(), paths(&["/r/c", "/r/a"]));
        // A deleted one drops its pin.
        let read = WorktreeLayout::arrange(&saved, read.pins(), &paths(&["/r/a", "/r/b"]));
        assert_eq!(read, layout(&["/r/a", "/r/b"], 1));

        // Pinning goes before the line, unpinning past it.
        let one = start.place("/r/c", 0, true);
        assert_eq!(one, layout(&["/r/c", "/r/a", "/r/b", "/r/d"], 1));
        let two = one.place("/r/b", usize::MAX, true);
        assert_eq!(two, layout(&["/r/c", "/r/b", "/r/a", "/r/d"], 2));
        assert_eq!(
            two.place("/r/c", 0, false),
            layout(&["/r/b", "/r/c", "/r/a", "/r/d"], 1)
        );
        // Within a side the line stays; an index past it stops there.
        assert_eq!(
            two.place("/r/c", 3, true),
            layout(&["/r/b", "/r/c", "/r/a", "/r/d"], 2)
        );
        assert_eq!(
            two.place("/r/d", 2, false),
            layout(&["/r/c", "/r/b", "/r/d", "/r/a"], 2)
        );
        assert_eq!(two.place("/r/x", 0, true), two);
    }

    #[test]
    fn slugs_keep_one_folder_name() {
        assert_eq!(branch_slug("feature/login"), "feature-login");
        assert_eq!(branch_slug("fix  spaces//x"), "fix-spaces-x");
        assert_eq!(branch_slug("wörk_1.2"), "wörk_1.2");
        assert_eq!(branch_slug("/.-x-./"), "x");
        assert_eq!(branch_slug("///"), "worktree");
    }

    #[test]
    fn short_names_drop_the_repo_prefix() {
        let main = Path::new("/dev/shop");
        let short = |path: &str| short_name(Path::new(path), Some(main));
        assert_eq!(short("/dev/shop"), "shop");
        assert_eq!(short("/dev/shop-feature-login"), "feature-login");
        assert_eq!(short("/dev/Shop_fix"), "fix");
        assert_eq!(short("/dev/shop.wörk"), "wörk");
        assert_eq!(short("/dev/.worktrees/docs"), "docs");
        assert_eq!(short("/dev/shopping"), "shopping");
        assert_eq!(short("/dev/shop-"), "shop-");
        assert_eq!(short("/dev/sh"), "sh");
        let bare = Path::new("/srv/proj.git");
        assert_eq!(short_name(Path::new("/w/proj-b"), Some(bare)), "b");
        assert_eq!(short_name(Path::new("/w/my repo x"), None), "my repo x");
    }

    #[test]
    fn expands_the_template() {
        let main = Path::new("/home/ädä/dev/my repo");
        let path = worktree_path(crate::config::DEFAULT_WORKTREE_TEMPLATE, main, "feature/x");
        assert_eq!(path, main.join(".worktrees").join("feature-x"));
        let bare = worktree_path(
            "{repo_parent}/{repo_name}-{branch}",
            Path::new("/srv/proj.git"),
            "b",
        );
        assert!(bare.ends_with("proj-b"), "{}", bare.display());
        let relative = worktree_path("wt/{branch_slug}", main, "a/b");
        assert!(relative.starts_with(main) && relative.ends_with("a-b"));

        // On an SSH host: always a URL of that host.
        let host = Path::new("ssh://me@box:2222/srv/my repo.git");
        for (template, path) in [
            (DEFAULT_WORKTREE_TEMPLATE, "/srv/my repo.git/.worktrees/a-b"),
            (
                "{repo_parent}/{repo_name}-{branch_slug}",
                "/srv/my repo-a-b",
            ),
            ("{repo}.wt/{branch_slug}", "/srv/my repo.git.wt/a-b"),
            ("/tmp/{branch_slug}", "/tmp/a-b"),
            (r"D:\wt\{branch_slug}", "/srv/my repo.git/.worktrees/a-b"),
        ] {
            let expected = format!("ssh://me@box:2222{path}");
            assert_eq!(
                worktree_path(template, host, "a/b").to_string_lossy(),
                expected
            );
        }
    }

    #[test]
    fn new_worktree_paths_must_be_missing_or_empty() {
        let dir = std::env::temp_dir().join(format!("gitbello wörktrees {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(new_worktree_path_error(&dir), None);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(new_worktree_path_error(&dir), None);
        fs::write(dir.join("f"), "x").unwrap();
        assert!(new_worktree_path_error(&dir).is_some());
        assert!(new_worktree_path_error(&dir.join("f")).is_some());
        assert!(new_worktree_path_error(Path::new("")).is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn taken_folders_get_a_number() {
        let dir = std::env::temp_dir().join(format!("gitbello frée {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let wanted = dir.join("feature-x");
        assert_eq!(free_worktree_path(&wanted), wanted, "missing: as is");
        fs::create_dir_all(&wanted).unwrap();
        assert_eq!(free_worktree_path(&wanted), wanted, "empty: as is");
        fs::write(wanted.join("f"), "x").unwrap();
        assert_eq!(free_worktree_path(&wanted), dir.join("feature-x-2"));
        fs::create_dir_all(dir.join("feature-x-2")).unwrap();
        fs::write(dir.join("feature-x-2").join("f"), "x").unwrap();
        assert_eq!(free_worktree_path(&wanted), dir.join("feature-x-3"));
        fs::remove_dir_all(&dir).unwrap();
    }

    fn reference(name: &str, kind: RefKind, symref: Option<&str>, gone: bool, ahead: u32) -> Ref {
        Ref {
            name: name.to_owned(),
            kind,
            short_name: name
                .trim_start_matches("refs/heads/")
                .trim_start_matches("refs/remotes/")
                .to_owned(),
            target: "a".into(),
            peeled: None,
            upstream: None,
            tracking: Tracking {
                ahead,
                behind: 0,
                gone,
            },
            is_head: false,
            symref_target: symref.map(str::to_owned),
            worktree: None,
            committed_at: None,
            checked_out_at: None,
        }
    }

    #[test]
    fn default_base_prefers_the_remote_head() {
        let origin = || RefKind::RemoteBranch {
            remote: "origin".into(),
        };
        let mut refs = vec![
            reference("refs/heads/master", RefKind::Branch, None, false, 0),
            reference("refs/remotes/origin/main", origin(), None, false, 0),
        ];
        assert_eq!(
            default_base(&refs, Some("origin")).as_deref(),
            Some("origin/main")
        );
        refs.push(reference(
            "refs/remotes/origin/develop",
            origin(),
            None,
            false,
            0,
        ));
        refs.push(reference(
            "refs/remotes/origin/HEAD",
            origin(),
            Some("refs/remotes/origin/develop"),
            false,
            0,
        ));
        assert_eq!(
            default_base(&refs, Some("origin")).as_deref(),
            Some("origin/develop")
        );
        assert_eq!(default_base(&refs, None).as_deref(), Some("master"));
        assert_eq!(default_base(&[], None), None);
    }

    #[test]
    fn cleanup_offers_merged_and_gone_linked_worktrees() {
        let wt = |path: &str, branch: Option<&str>| Worktree {
            path: PathBuf::from(path),
            head: Some("a".into()),
            branch: branch.map(|b| format!("refs/heads/{b}")),
            ..Worktree::default()
        };
        let mut main = wt("/r", Some("main"));
        main.is_main = true;
        let mut locked = wt("/w/locked", Some("done-too"));
        locked.locked = Some(String::new());
        let mut missing = wt("/w/missing", Some("merged-missing"));
        missing.prunable = Some("gone".into());
        let worktrees = vec![
            main,
            wt("/w/done", Some("done")),
            wt("/w/squashed", Some("squashed")),
            wt("/w/active", Some("active")),
            wt("/w/squash-merged", Some("squash-merged")),
            wt("/w/detached", None),
            wt("/w/main-copy", Some("main")),
            locked,
            missing,
            wt("/w/current", Some("current-merged")),
            wt("/w/fresh", Some("fresh")),
        ];
        let mut refs = vec![
            reference("refs/heads/done", RefKind::Branch, None, false, 0),
            reference("refs/heads/squashed", RefKind::Branch, None, true, 2),
            reference("refs/heads/active", RefKind::Branch, None, false, 1),
        ];
        refs[1].upstream = Some("refs/remotes/origin/squashed".into());
        let mut fresh = reference("refs/heads/fresh", RefKind::Branch, None, false, 0);
        fresh.target = "fresh-tip".into();
        refs.push(fresh);
        let merged: Vec<String> = [
            "done",
            "done-too",
            "main",
            "merged-missing",
            "current-merged",
            "fresh",
        ]
        .iter()
        .map(|b| format!("refs/heads/{b}"))
        .collect();
        let badges: HashMap<PathBuf, Badge> = [(
            PathBuf::from("/w/done"),
            Badge {
                changed: 3,
                ..Badge::default()
            },
        )]
        .into();
        let squashed = ["refs/heads/squash-merged".to_owned()];
        // `fresh` was made from the base and has no commit yet.
        let line = ["fresh-tip".to_owned()];
        let into = MergedInto {
            base: "origin/main",
            merged: &merged,
            squashed: &squashed,
            line: &line,
        };
        let found = cleanup_candidates(&worktrees, &refs, &into, &badges, Path::new("/w/current"));
        let summary: Vec<(&str, CleanupReason, Option<usize>, u32, bool)> = found
            .iter()
            .map(|c| (c.branch.as_str(), c.reason, c.changed, c.ahead, c.locked))
            .collect();
        assert_eq!(
            summary,
            [
                ("done", CleanupReason::Merged, Some(3), 0, false),
                ("squashed", CleanupReason::UpstreamGone, None, 2, false),
                ("squash-merged", CleanupReason::Squashed, None, 0, false),
                ("done-too", CleanupReason::Merged, None, 0, true),
            ]
        );
        // The marker's list: the same worktrees, the current one too.
        let finished: Vec<(String, CleanupReason, String)> =
            finished_worktrees(&worktrees, &refs, &into)
                .into_iter()
                .map(|f| (f.path.to_string_lossy().into_owned(), f.reason, f.into))
                .collect();
        let row = |path: &str, reason: CleanupReason, into: &str| {
            (path.to_owned(), reason, into.to_owned())
        };
        assert_eq!(
            finished,
            [
                row("/w/done", CleanupReason::Merged, "origin/main"),
                row("/w/squashed", CleanupReason::UpstreamGone, "origin"),
                row("/w/squash-merged", CleanupReason::Squashed, "origin/main"),
                row("/w/locked", CleanupReason::Merged, "origin/main"),
                row("/w/current", CleanupReason::Merged, "origin/main"),
            ]
        );
    }
}
