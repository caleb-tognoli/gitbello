//! Shelving lines (docs/UX.md, Shelves): "Shelve selected…" takes what is
//! ticked, partly ticked files only their ticked lines, and "Shelve
//! lines…" takes the lines selected in the Changes diff.

use super::*;
use crate::backend::{ShelfPart, ShelfSelection};
use crate::changes::LineKey;
use crate::commit_groups::GroupView;

/// A file a shelf takes lines of.
struct LinePart {
    target: DiffTarget,
    keys: Vec<LineKey>,
    /// Its pick once the lines are gone.
    after: FilePick,
}

/// Whether lines of `path` can go on a shelf: a modified file HEAD has
/// and the working copy still has (a new file's lines would make a shelf
/// that cannot come back while the rest of the file is there).
fn can_shelve_part(status: &RepoStatus, path: &Path) -> bool {
    status.changes.iter().any(|c| {
        c.path == path
            && c.original_path.is_none()
            && matches!(
                c.state,
                FileState::Tracked { index, worktree }
                    if !matches!(index, Change::Added | Change::Deleted | Change::Renamed | Change::Copied)
                        && !matches!(worktree, Change::Deleted | Change::Renamed)
            )
    })
}

impl RepoState {
    /// Whether "Shelve lines…" can take lines of the Changes diff: lines
    /// that can be picked, of a file HEAD has, outside an amend.
    pub fn can_shelve_lines(&self) -> bool {
        self.can_shelve_lines_in(DiffSlot::Changes)
    }

    /// [`Self::can_shelve_lines`] for a Changes diff: the Changes slot's or
    /// a Changes card's.
    pub fn can_shelve_lines_in(&self, slot: DiffSlot) -> bool {
        let (Some(state), Some(status)) = (self.diff_in(slot), self.status()) else {
            return false;
        };
        self.can_pick_lines_in(slot)
            && !self.is_amending()
            && state.target.kind == DiffKind::Head
            && can_shelve_part(status, &state.target.path)
    }
}

impl Runtime {
    /// Shelves the ticked part of `paths` on the current branch as `name`:
    /// files ticked whole go whole, partly ticked ones only their ticked
    /// lines (new files and files committed as staged go whole). While
    /// amending, or when nothing is ticked in part, this is
    /// [`Runtime::shelve`]. Label [`SHELVE_JOB_LABEL`].
    pub fn shelve_picked(&self, key: &Path, paths: Vec<PathBuf>, name: &str) -> Option<JobId> {
        let state = self.repos.get(key)?;
        if paths.is_empty() {
            return None;
        }
        if state.is_amending() || state.commit_mode().locks_picks() {
            return self.shelve(key, paths, name);
        }
        let status = state.status()?;
        let mut whole = Vec::new();
        let mut parts = Vec::new();
        // Ungrouped's view shelves the lines no group holds; the selected
        // group's pick stays. A group's view is the selected group's.
        let ungrouped = state.group_view() == Some(GroupView::Ungrouped);
        for path in paths {
            if ungrouped {
                match state.selection.view_keys(GroupView::Ungrouped, &path) {
                    Some(keys) if can_shelve_part(status, &path) => parts.push(LinePart {
                        target: changes::diff_target(status, &path),
                        keys,
                        after: state
                            .selection
                            .pick(&path)
                            .cloned()
                            .unwrap_or(FilePick::Excluded),
                    }),
                    Some(_) => {}
                    None if state.selection.view_holds(GroupView::Ungrouped, &path) => {
                        whole.push(path);
                    }
                    None => {}
                }
                continue;
            }
            match state.selection.pick(&path) {
                Some(FilePick::Lines(keys)) if can_shelve_part(status, &path) => {
                    parts.push(LinePart {
                        target: changes::diff_target(status, &path),
                        keys: keys.clone(),
                        // What is left was not ticked.
                        after: FilePick::Excluded,
                    });
                }
                Some(FilePick::Excluded) => {}
                _ => whole.push(path),
            }
        }
        if parts.is_empty() {
            return (!whole.is_empty()).then(|| self.shelve(key, whole, name))?;
        }
        self.shelve_parts(key, whole, parts, name)
    }

    /// Shelves `lines` of the Changes diff (indices into it; a hunk header
    /// takes its hunk) as `name`. The file's other lines keep their ticks.
    /// `None` unless [`RepoState::can_shelve_lines`]. Label [`SHELVE_JOB_LABEL`].
    pub fn shelve_lines(&self, key: &Path, lines: &[usize], name: &str) -> Option<JobId> {
        self.shelve_lines_in(key, DiffSlot::Changes, lines, name)
    }

    /// [`Self::shelve_lines`] of a Changes diff: the Changes slot's or a
    /// Changes card's.
    pub fn shelve_lines_in(
        &self,
        key: &Path,
        slot: DiffSlot,
        lines: &[usize],
        name: &str,
    ) -> Option<JobId> {
        let state = self
            .repos
            .get(key)
            .filter(|s| s.can_shelve_lines_in(slot))?;
        // A view's rows shelve as the full diff's.
        let (diff_state, diff, lines) = state.full_lines(slot, lines)?;
        let keys = changes::keys_of(diff, &lines);
        if keys.is_empty() {
            return None;
        }
        let path = diff_state.target.path.clone();
        if keys.len() == changes::line_keys(diff).iter().flatten().count() {
            // Every line: the file goes whole, staged parts and all.
            return self.shelve(key, vec![path], name);
        }
        let pick = state
            .selection
            .pick(&path)
            .cloned()
            .unwrap_or(FilePick::Excluded);
        let after = changes::pick_after_shelving(&pick, diff, &keys);
        let part = LinePart {
            target: diff_state.target.clone(),
            keys,
            after,
        };
        self.shelve_parts(key, Vec::new(), vec![part], name)
    }

    fn shelve_parts(
        &self,
        key: &Path,
        whole: Vec<PathBuf>,
        parts: Vec<LinePart>,
        name: &str,
    ) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get(key)?;
        let status = state.status()?;
        let branch = state.current_branch().unwrap_or("HEAD");
        // As `git stash push -m` stores it.
        let on = state.current_branch().unwrap_or("(no branch)");
        let subject = format!("On {on}: {}", shelf_message(branch, name, false));
        // A rename takes its source along.
        let whole = changes::with_rename_sources(status, &whole);
        let mut written = whole.clone();
        written.extend(parts.iter().map(|p| p.target.path.clone()));
        self.clear_of_unsaved(key, &WriteReach::Files(written))?;
        let (untracked, tracked): (Vec<PathBuf>, Vec<PathBuf>) = whole
            .into_iter()
            .partition(|path| changes::is_new_on_disk(status, path));
        let picks: Vec<(PathBuf, FilePick)> = parts
            .iter()
            .map(|p| (p.target.path.clone(), p.after.clone()))
            .collect();
        let parts: Vec<(DiffTarget, Vec<LineKey>)> =
            parts.into_iter().map(|p| (p.target, p.keys)).collect();
        Some(self.scheduler.submit(JobSpec::write(
            key,
            SHELVE_JOB_LABEL,
            shelf_refresh(),
            move |ctx| {
                let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
                let mut selection = ShelfSelection {
                    tracked,
                    untracked,
                    parts: Vec::with_capacity(parts.len()),
                };
                for (target, keys) in &parts {
                    let diff = backend.diff(&toplevel, target, None, cancel)?;
                    let git_path = target.path.to_string_lossy().replace('\\', "/");
                    let (add, remove) = changes::shelf_patches(&diff, &git_path, keys)
                        .ok_or_else(|| lines_stale(&target.path))?;
                    selection.parts.push(ShelfPart {
                        path: target.path.clone(),
                        add,
                        remove,
                    });
                }
                backend.shelve_selection(&toplevel, &selection, &subject, cancel)?;
                Ok(JobOutput::ShelvedLines(picks))
            },
        )))
    }
}

fn lines_stale(path: &Path) -> GitError {
    GitError::new(
        format!("shelve {}", path.display()),
        GitErrorKind::Stale,
        format!(
            "{} changed since its lines were picked; check them and shelve again",
            path.display()
        ),
    )
}
