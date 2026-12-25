//! Where a draft's lines were typed, for commit groups: lines typed in a
//! group's view join it once they are saved, by the view's rule
//! ([`crate::commit_groups::edited_owners`]); lines typed in Search, in
//! Files or outside a group's view join none. A draft typed in more than one
//! of these keeps its text at each change between them ([`TypedRun`]), so
//! the check of the saved file can go through them in order.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{DiffSlot, Drafts, StreamHost};
use crate::changes::Selection;
use crate::commit_groups::{GroupId, GroupView};
use crate::diff::{DiffContent, FileDiff};
use crate::draft::{Draft, DraftBase, MAX_DRAFT_BYTES};
use crate::git::GitError;
use crate::jobs::JobContext;
use crate::runtime::RepoState;

/// Texts kept per file, and their bytes together. Past either the oldest
/// goes: its lines then count as typed where the next ones were.
const MAX_RUNS: usize = 16;
const MAX_RUN_BYTES: usize = 16 << 20;

/// The group whose view it was; `None` outside one.
type Origin = Option<GroupId>;

/// The file as it was once the typing in one place ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::runtime) struct TypedRun {
    origin: Origin,
    text: Arc<[u8]>,
}

/// Where a file's unsaved edits were typed.
#[derive(Debug, Default)]
pub(super) struct Typing {
    runs: Vec<TypedRun>,
    /// Where the edits since the last run were made; `None`: not known, they
    /// are older than the groups.
    now: Option<Origin>,
}

impl Typing {
    /// An edit of `text` made in `origin` is about to be applied.
    fn edits(&mut self, origin: Origin, text: &Draft) {
        if !text.is_dirty() {
            self.runs.clear();
        } else if self.now != Some(origin) {
            self.end_run(text.file_bytes());
        }
        self.now = Some(origin);
    }

    fn end_run(&mut self, text: Vec<u8>) {
        let run = TypedRun {
            origin: self.now.flatten(),
            text: text.into(),
        };
        match self.runs.last_mut() {
            Some(last) if last.origin == run.origin => *last = run,
            _ => self.runs.push(run),
        }
        let size = |runs: &[TypedRun]| runs.iter().map(|r| r.text.len()).sum::<usize>();
        while self.runs.len() > MAX_RUNS
            || (self.runs.len() > 1 && size(&self.runs) > MAX_RUN_BYTES)
        {
            self.runs.remove(0);
        }
    }

    /// The runs a save of `text` writes; the ones after it start from there.
    pub(super) fn take(&mut self, text: &[u8]) -> Vec<TypedRun> {
        if self.now.is_none() {
            return Vec::new();
        }
        self.end_run(text.to_vec());
        std::mem::take(&mut self.runs)
    }

    /// The runs of a save that wrote nothing come back.
    pub(super) fn put_back(&mut self, mut runs: Vec<TypedRun>) {
        // One the typing since went on from is part of the run after it.
        if let (Some(last), Some(next)) = (runs.last(), self.runs.first()) {
            if last.origin == next.origin {
                runs.pop();
            }
        }
        self.runs.splice(..0, runs);
    }
}

/// What the check of a saved file replays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedSteps {
    pub path: PathBuf,
    /// The runs of the file it read, of those waiting.
    runs: usize,
    /// The diff against HEAD at the end of each run but the last.
    steps: Vec<(Origin, FileDiff)>,
    /// Where the last run was typed.
    last: Origin,
}

impl TypedSteps {
    /// The steps of `runs`, `diff` being git's diff of the saved file at
    /// `path` against HEAD.
    pub(in crate::runtime) fn read(
        ctx: &JobContext,
        path: &Path,
        runs: &[TypedRun],
        diff: &FileDiff,
    ) -> Result<Option<Self>, GitError> {
        let Some((last, before)) = runs.split_last() else {
            return Ok(None);
        };
        let mut steps = Vec::new();
        if !before.is_empty() && diff.content == DiffContent::Text {
            if let Some(base) = base_of(ctx, path, last, diff)? {
                for run in before {
                    if let Ok(text) = Draft::new(path, &run.text) {
                        steps.push((run.origin, text.diff(&base)));
                    }
                }
            }
        }
        Ok(Some(Self {
            path: path.to_path_buf(),
            runs: runs.len(),
            steps,
            last: last.origin,
        }))
    }

    /// Assigns the lines of the runs before the last, and says where the
    /// last was typed; true when picks changed.
    fn replay(&self, selection: &mut Selection) -> bool {
        let mut changed = false;
        for (origin, diff) in &self.steps {
            if let Some(id) = origin {
                selection.typed_in(&self.path, *id);
            }
            changed |= selection.reconcile_file(&self.path, diff, None);
        }
        if let Some(id) = self.last {
            selection.typed_in(&self.path, id);
        }
        changed
    }
}

/// HEAD's side of `diff`, set to diff as git does; `None` when it cannot be
/// (the runs then count as typed where the last was).
fn base_of(
    ctx: &JobContext,
    path: &Path,
    saved: &TypedRun,
    diff: &FileDiff,
) -> Result<Option<DraftBase>, GitError> {
    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
    let old = match &diff.header.old_oid {
        None => Vec::new(),
        Some(oid) => match backend.blob(ctx.repo(), oid, MAX_DRAFT_BYTES, cancel)? {
            Some(bytes) => bytes,
            None => return Ok(None),
        },
    };
    let algorithm = backend.diff_algorithm(ctx.repo(), cancel).draft();
    Ok(Draft::new(path, &saved.text)
        .and_then(|file| DraftBase::new(diff.header.clone(), &old, &file, Some(diff), algorithm))
        .ok())
}

impl Drafts {
    /// An edit of the file at `path`, typed in `origin`, is about to be
    /// applied; `groups`: there are commit groups to tell apart.
    pub(super) fn typed(&mut self, path: &Path, origin: Origin, groups: bool) {
        let Some(file) = self.files.get_mut(path) else {
            return;
        };
        match &file.text {
            Some(text) if groups => file.typing.edits(origin, text),
            _ => file.typing = Typing::default(),
        }
    }

    /// The runs of the file at `path` saved since it was last checked.
    pub(in crate::runtime) fn saved_runs(&self, path: &Path) -> Vec<TypedRun> {
        self.saved_runs.get(path).cloned().unwrap_or_default()
    }

    /// Forgets the saved runs of the files `keep` says no check needs.
    pub(in crate::runtime) fn retain_saved_runs(&mut self, keep: impl Fn(&Path) -> bool) {
        self.saved_runs.retain(|path, _| keep(path));
    }

    /// Whether a check of the file at `path` that read `runs` saved runs is
    /// too old: a save may have written the file under it. The refresh after
    /// the save checks it again.
    pub(in crate::runtime) fn outran(&self, path: &Path, runs: usize) -> bool {
        self.file(path).is_some_and(|f| !f.saves.is_empty())
            || self.saved_runs.get(path).map_or(0, Vec::len) != runs
    }
}

impl RepoState {
    /// The group an edit made in `slot` is typed in.
    pub(super) fn typing_origin(&self, slot: DiffSlot) -> Origin {
        match slot {
            DiffSlot::Changes | DiffSlot::Stream(StreamHost::Changes, _) => {
                self.group_view().and_then(GroupView::id)
            }
            _ => None,
        }
    }
}

/// Brings a saved split file's groups up to date with `diff`, git's diff of
/// it read when it had `stamp`, going through where its lines were typed.
/// Returns whether its picks changed.
pub(in crate::runtime) fn reconcile_typed(
    state: &mut RepoState,
    path: &Path,
    diff: &FileDiff,
    stamp: Option<crate::commit_groups::FileStamp>,
    typed: Option<&TypedSteps>,
) -> bool {
    let runs = typed.map_or(0, |t| t.runs);
    if state.drafts.outran(path, runs) {
        return false;
    }
    state.drafts.saved_runs.remove(path);
    let changed = typed.is_some_and(|t| t.replay(&mut state.selection));
    diff.content == DiffContent::Text && state.selection.reconcile_file(path, diff, stamp)
        || changed
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::draft::EditKind;

    fn draft(text: &str) -> Draft {
        Draft::new(Path::new("a.txt"), text.as_bytes()).unwrap()
    }

    fn put(typing: &mut Typing, text: &mut Draft, origin: Origin, add: &str) {
        typing.edits(origin, text);
        text.replace((0, 0), (0, 0), add, EditKind::Other, Instant::now());
    }

    fn runs(runs: &[TypedRun]) -> Vec<(Origin, String)> {
        let text = |run: &TypedRun| String::from_utf8_lossy(&run.text).into_owned();
        runs.iter().map(|r| (r.origin, text(r))).collect()
    }

    fn run(origin: Origin, text: &str) -> (Origin, String) {
        (origin, text.to_owned())
    }

    #[test]
    fn a_run_ends_where_typing_goes_on_elsewhere() {
        let mut text = draft("x");
        let mut typing = Typing::default();
        put(&mut typing, &mut text, Some(1), "a");
        put(&mut typing, &mut text, Some(1), "b");
        put(&mut typing, &mut text, None, "c");
        let saved = typing.take(&text.file_bytes());
        assert_eq!(runs(&saved), [run(Some(1), "bax"), run(None, "cbax")]);
        assert!(typing.runs.is_empty());

        // The save failed: its runs come before what was typed since.
        put(&mut typing, &mut text, Some(2), "d");
        typing.put_back(saved);
        let saved = typing.take(&text.file_bytes());
        assert_eq!(
            runs(&saved),
            [
                run(Some(1), "bax"),
                run(None, "cbax"),
                run(Some(2), "dcbax")
            ]
        );

        // Nothing unsaved: what was typed before does not count.
        put(&mut typing, &mut text, Some(1), "e");
        text.saved(&text.file_bytes());
        put(&mut typing, &mut text, Some(2), "f");
        assert_eq!(
            runs(&typing.take(&text.file_bytes())),
            [run(Some(2), "fedcbax")]
        );
    }

    #[test]
    fn the_oldest_run_joins_the_next_past_the_limit() {
        let mut text = draft("");
        let mut typing = Typing::default();
        let places = [Some(1), Some(2)];
        for i in 0..=MAX_RUNS {
            put(&mut typing, &mut text, places[i % 2], "x");
        }
        let saved = typing.take(&text.file_bytes());
        assert_eq!(saved.len(), MAX_RUNS);
        assert_eq!(runs(&saved)[0], run(Some(2), "xx"));
    }
}
