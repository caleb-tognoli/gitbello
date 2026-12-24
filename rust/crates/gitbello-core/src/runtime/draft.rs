//! Editing the Changes diff's file in place (see [`crate::draft`]): the
//! draft loads in the background once an editable diff lands, edits made
//! before it arrives wait for it, and its diff replaces git's in the
//! Changes slot. Saving is a write job, so a commit or discard asked for
//! after it runs after it; Edit → Undo takes a save back.
//!
//! A conflicted text file in the resolver has a draft too: the resolver's
//! file is parsed from the draft's text after each edit, and edits that
//! would touch a conflict block (its markers, ours, the base or theirs) are
//! refused, so only lines outside the blocks (those a block choice wrote
//! included) change.
//!
//! Search's preview of a working-copy file has one too
//! ([`DiffSlot::Search`]): a draft of the file alone, never diffed, whose
//! text the preview and the file's results read
//! ([`super::repo_search`]).

use super::*;
use crate::diff::find::FindQuery;
use crate::diff::DiffHeader;
use crate::draft::{Caret, DiskChange, Draft, DraftError, EditKind, MAX_DRAFT_BYTES};
use crate::files;

pub const DRAFT_JOB_LABEL: &str = "read file to edit";
pub const SAVE_DRAFT_JOB_LABEL: &str = "save file";
pub const UNDO_SAVE_JOB_LABEL: &str = "undo save";

/// Saves kept for Edit → Undo.
const MAX_SAVE_UNDO: usize = 20;

/// An edit of the draft, as the diff view sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftOp {
    Replace {
        from: Caret,
        to: Caret,
        text: String,
        kind: EditKind,
    },
    Delete {
        caret: Caret,
        forward: bool,
        word: bool,
    },
    MoveLines {
        first: usize,
        last: usize,
        up: bool,
        caret: Caret,
    },
    /// Lines copied below themselves; `up` keeps the caret on the upper
    /// copy (see [`Draft::duplicate_lines`]).
    DuplicateLines {
        first: usize,
        last: usize,
        up: bool,
        caret: Caret,
    },
    /// Lines deleted whole (see [`Draft::delete_lines`]).
    DeleteLines {
        first: usize,
        last: usize,
        caret: Caret,
    },
    Indent {
        first: usize,
        last: usize,
        outdent: bool,
        caret: Caret,
    },
    PasteLines {
        caret: Caret,
        text: String,
    },
    /// Find's matches replaced (see [`Draft::replace_found`]): the one on
    /// `at`'s line between its display columns, or every one.
    ReplaceFound {
        query: FindQuery,
        template: String,
        at: Option<(usize, u32, u32)>,
        caret: Caret,
    },
    Undo,
    Redo,
}

impl DraftOp {
    /// The lines the edit changes, first and last (`None` for undo and
    /// redo, which only take back the draft's own edits). A join at a
    /// line's start or end touches the line it joins.
    fn touched(&self, draft: &Draft) -> Option<(usize, usize)> {
        match self {
            Self::Replace { from, to, .. } => Some((from.0.min(to.0), from.0.max(to.0))),
            Self::Delete { caret, forward, .. } => {
                let line = caret.0;
                Some(if *forward {
                    let at_end = caret.1 >= draft.line_width(line);
                    (line, if at_end { line + 1 } else { line })
                } else if caret.1 == 0 {
                    (line.saturating_sub(1), line)
                } else {
                    (line, line)
                })
            }
            Self::MoveLines {
                first, last, up, ..
            } => {
                let (first, last) = (*first.min(last), *first.max(last));
                Some(if *up {
                    (first.saturating_sub(1), last)
                } else {
                    (first, last + 1)
                })
            }
            Self::DuplicateLines { first, last, .. }
            | Self::DeleteLines { first, last, .. }
            | Self::Indent { first, last, .. } => Some((*first.min(last), *first.max(last))),
            Self::PasteLines { caret, .. } => Some((caret.0, caret.0)),
            Self::ReplaceFound { at: Some(at), .. } => Some((at.0, at.0)),
            // Replacing every match leaves the blocks' lines (see `apply`).
            Self::ReplaceFound { at: None, .. } => None,
            Self::Undo | Self::Redo => None,
        }
    }

    /// Whether the edit would change a line of `blocks` (the first and
    /// last line of each conflict block, markers included).
    fn touches(&self, draft: &Draft, blocks: &[(usize, usize)]) -> bool {
        self.touched(draft).is_some_and(|(first, last)| {
            blocks
                .iter()
                .any(|&(start, end)| first <= end && start <= last)
        })
    }

    /// Applies the edit; the caret it leaves (`None` when nothing changed).
    /// Replacing every match leaves `blocks`' lines as they are.
    fn apply(self, draft: &mut Draft, now: Instant, blocks: &[(usize, usize)]) -> Option<Caret> {
        match self {
            Self::Replace {
                from,
                to,
                text,
                kind,
            } => Some(draft.replace(from, to, &text, kind, now)),
            Self::Delete {
                caret,
                forward,
                word,
            } => Some(draft.delete(caret, forward, word, now)),
            Self::MoveLines {
                first,
                last,
                up,
                caret,
            } => draft.move_lines(first, last, up, caret, now).map(|_| {
                (
                    if up {
                        caret.0.saturating_sub(1)
                    } else {
                        caret.0 + 1
                    },
                    caret.1,
                )
            }),
            Self::DuplicateLines {
                first,
                last,
                up,
                caret,
            } => draft.duplicate_lines(first, last, up, caret, now),
            Self::DeleteLines { first, last, caret } => draft.delete_lines(first, last, caret, now),
            Self::Indent {
                first,
                last,
                outdent,
                caret,
            } => {
                let deltas = draft.indent_lines(first, last, outdent, caret, now);
                let shift = deltas
                    .get(caret.0.saturating_sub(first))
                    .copied()
                    .unwrap_or(0);
                Some((caret.0, (caret.1 as isize + shift).max(0) as usize))
            }
            Self::PasteLines { caret, text } => Some(draft.paste_lines(caret, &text, now)),
            Self::ReplaceFound {
                query,
                template,
                at,
                caret,
            } => {
                let (count, after) =
                    draft.replace_found_outside(&query, &template, at, caret, now, blocks);
                (count > 0).then_some(after)
            }
            Self::Undo => draft.undo(),
            Self::Redo => draft.redo(),
        }
    }
}

/// What [`Runtime::replace_found`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplaceOutcome {
    pub replaced: usize,
    /// Matches left (Replace all only): on removed lines, or in the
    /// conflict resolver on the open blocks' sides.
    pub skipped: usize,
    /// The caret after the last replacement (`None` when nothing changed,
    /// or the edit waits for the draft to load).
    pub caret: Option<Caret>,
}

/// How many of `query`'s matches the resolver shows in its open blocks
/// (ours, theirs, and the base when shown).
fn block_matches(conflict: &ConflictState, query: &FindQuery) -> usize {
    let Some(file) = conflict.file() else {
        return 0;
    };
    conflict
        .layout()
        .unified
        .iter()
        .filter(|row| row.block.is_some())
        .filter_map(|row| file.line(row.line?))
        .map(|text| query.line_ranges(text).len())
        .sum()
}

/// How many of `query`'s matches sit on `diff`'s removed lines.
fn removed_matches(diff: &FileDiff, query: &FindQuery) -> usize {
    diff.lines(0, diff.line_count())
        .filter(|line| line.kind == LineKind::Removed)
        .map(|line| query.line_ranges(line.text).len())
        .sum()
}

/// The draft of the Changes diff's file, while that file is shown, or of
/// a Changes card's file in All files mode (one card at a time).
#[derive(Debug)]
pub(super) struct DraftSlot {
    pub(super) path: PathBuf,
    /// The slot its diff shows in: [`DiffSlot::Changes`] or a Changes card
    /// ([`DiffSlot::Stream`] of [`StreamHost::Changes`]).
    pub(super) target: DiffSlot,
    /// `None` until the first read lands.
    pub(super) draft: Option<Draft>,
    /// Why the file cannot be edited.
    error: Option<DraftError>,
    /// The read (first load, or a re-read after the diff reloaded).
    pub(super) job: Option<JobId>,
    /// Edits made before the draft arrived, applied once it does.
    queued: Vec<(DraftOp, Instant)>,
    /// Where the caret ended after the last edit.
    caret: Option<Caret>,
    /// Saves running: the bytes each writes.
    pub(super) saves: Vec<(JobId, Vec<u8>)>,
    /// A save landed whose result git's diff has not shown yet.
    saved_unseen: bool,
    /// Microseconds the last re-diff took.
    diff_us: u64,
    /// Reload asked for: the next read replaces the text.
    reload: bool,
    /// The Changes slot shows the draft's diff, not git's.
    showing: bool,
    /// A draft of the conflicted file the resolver shows (its file is
    /// parsed from the draft's text), not of the Changes diff's file.
    pub(super) conflict: bool,
}

impl DraftSlot {
    fn new(path: PathBuf, target: DiffSlot, conflict: bool) -> Self {
        Self {
            path,
            target,
            draft: None,
            error: None,
            job: None,
            queued: Vec::new(),
            caret: None,
            saves: Vec::new(),
            saved_unseen: false,
            diff_us: 0,
            reload: false,
            showing: false,
            conflict,
        }
    }

    /// Whether it holds edits not on disk.
    pub(super) fn is_dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::is_dirty) || !self.queued.is_empty()
    }
}

/// A save Edit → Undo can take back: the file before and after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SaveUndo {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
}

/// What a [`DRAFT_JOB_LABEL`] job read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftOutput {
    path: PathBuf,
    /// The file's bytes, or why they are not editable (`None`: gone).
    working: Option<Result<Vec<u8>, DraftError>>,
    /// The new base, when it changed: the header and the blob's bytes.
    base: Option<(DiffHeader, Vec<u8>)>,
    /// The draft, on a first load.
    draft: Option<Result<Box<Draft>, DraftError>>,
}

/// What a [`SAVE_DRAFT_JOB_LABEL`] or [`UNDO_SAVE_JOB_LABEL`] job did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Wrote `after` over `before` (`before` empty for a missing file).
    Saved {
        path: PathBuf,
        before: Vec<u8>,
        after: Vec<u8>,
    },
    /// The file changed on disk since the draft read it: nothing written.
    Changed { path: PathBuf, current: Vec<u8> },
    /// An undone save: the file holds `restored` again.
    Restored { path: PathBuf, restored: Vec<u8> },
}

/// The draft's state for the diff view.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DraftStatus {
    /// The draft is ready to edit.
    pub ready: bool,
    pub loading: bool,
    pub dirty: bool,
    /// The file changed on disk under unsaved edits.
    pub conflict: bool,
    pub saving: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub error: Option<DraftError>,
    pub caret: Option<Caret>,
    pub diff_us: u64,
    pub matches_git: bool,
    /// The slot it edits (none without a draft).
    pub target: Option<DiffSlot>,
    /// The file it edits (empty without a draft).
    pub path: PathBuf,
}

impl DraftStatus {
    /// What the diff view shows of it: a change of anything else (the
    /// draft becoming ready, its undo stack) sends no event.
    fn visible(&self) -> (bool, bool, bool, Option<DraftError>, Option<Caret>) {
        (
            self.dirty,
            self.conflict,
            self.saving,
            self.error,
            self.caret,
        )
    }
}

/// Diff kinds of the Changes view whose new side is the working file.
fn editable_kind(kind: DiffKind) -> bool {
    matches!(
        kind,
        DiffKind::Head | DiffKind::Unstaged | DiffKind::Untracked | DiffKind::Amend
    )
}

/// What an undone save says when the file was edited since.
const CHANGED_SINCE_SAVE: &str = "The file changed after it was saved";

/// The file's bytes for a draft: `None` when it is gone, an error when its
/// SSH host could not be reached (nothing is known of the file then).
fn read_working(file: &Path) -> Result<Option<Result<Vec<u8>, DraftError>>, GitError> {
    match files::read_limited(file, MAX_DRAFT_BYTES as u64) {
        Err(err) if err.kind() == std::io::ErrorKind::NotConnected => {
            Err(GitError::file("read file", &err))
        }
        Err(_) => Ok(None),
        Ok((_, true)) => Ok(Some(Err(DraftError::TooLarge))),
        Ok((bytes, false)) => Ok(Some(Ok(bytes))),
    }
}

/// The file's bytes before a write (empty for a missing file). A file that
/// can't be read is an error: taken for empty, it would look changed on
/// disk, and an undo would empty it.
fn read_before(file: &Path, what: &str) -> Result<Vec<u8>, GitError> {
    files::absent_as_none(files::read(file))
        .map(Option::unwrap_or_default)
        .map_err(|err| GitError::file(what, &err))
}

impl RepoState {
    /// The draft of the Changes diff's file, once loaded.
    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref().and_then(|d| d.draft.as_ref())
    }

    pub fn draft_status(&self) -> DraftStatus {
        let Some(slot) = &self.draft else {
            return DraftStatus::default();
        };
        let draft = slot.draft.as_ref();
        DraftStatus {
            ready: draft.is_some(),
            loading: slot.job.is_some() && draft.is_none(),
            dirty: slot.is_dirty(),
            conflict: draft.is_some_and(Draft::has_conflict),
            saving: !slot.saves.is_empty(),
            can_undo: draft.is_some_and(Draft::can_undo),
            can_redo: draft.is_some_and(Draft::can_redo),
            error: slot.error,
            caret: slot.caret,
            diff_us: slot.diff_us,
            matches_git: draft.is_some_and(Draft::matches_git),
            target: Some(slot.target),
            path: slot.path.clone(),
        }
    }

    /// Whether the file shown in `slot` (the Changes slot or a loaded
    /// Changes card) can take a draft: a working-copy text diff of a file
    /// still there, not decoded from another encoding.
    pub fn draft_editable_in(&self, slot: DiffSlot) -> bool {
        if slot == DiffSlot::Search {
            return self.search_editable();
        }
        if self.conflict_editable_in(slot) {
            return true;
        }
        changes_slot(slot)
            && self.resolver_in(slot).is_none()
            && self.diff_in(slot).is_some_and(|d| {
                editable_kind(d.target.kind)
                    && d.diff.as_ref().is_some_and(|file| {
                        file.content == DiffContent::Text
                            && !file.header.deleted_file
                            && file.decoded.is_none()
                    })
            })
    }

    /// Whether `slot` is a Changes card whose resolver shows a text
    /// conflict's file, read: its lines outside the blocks take typing.
    fn conflict_editable_in(&self, slot: DiffSlot) -> bool {
        matches!(slot, DiffSlot::Stream(StreamHost::Changes, _))
            && self
                .resolver_in(slot)
                .is_some_and(|c| c.file.as_ref().is_some_and(|f| f.kind.is_text()))
    }

    /// The Changes card file the draft edits, when it edits one.
    pub fn draft_card(&self) -> Option<u32> {
        match self.draft.as_ref()?.target {
            DiffSlot::Stream(StreamHost::Changes, file) => Some(file),
            _ => None,
        }
    }

    /// The Changes card file whose draft has unsaved edits, if any.
    pub(super) fn dirty_draft_card(&self) -> Option<(u32, &Path)> {
        let slot = self.draft.as_ref().filter(|d| d.is_dirty())?;
        match slot.target {
            DiffSlot::Stream(StreamHost::Changes, file) => Some((file, &slot.path)),
            _ => None,
        }
    }

    /// Whether the draft has edits not on disk (for Save and proceed).
    pub fn has_unsaved_draft(&self) -> bool {
        self.draft_status().dirty
    }

    /// Shows the draft's diff in the Changes slot while it has unsaved
    /// edits or a save git's diff has not shown yet; git's own diff stays
    /// otherwise. A draft back to the file's text after its diff was shown
    /// keeps showing it when it diffs as git does (the same diff), else asks
    /// for git's again.
    pub(super) fn show_draft(&mut self, scheduler: &JobScheduler) -> Shown {
        // Search's preview reads the draft itself.
        if self
            .draft
            .as_ref()
            .is_some_and(|d| d.target == DiffSlot::Search)
        {
            return Shown::default();
        }
        if self.draft.as_ref().is_some_and(|d| d.conflict) {
            return self.show_conflict_draft(scheduler);
        }
        let mut shown = Shown::default();
        let Some(slot) = self.draft.as_mut() else {
            return shown;
        };
        let Some(diff) = target_diff(&mut self.diff, &mut self.streams, slot.target) else {
            return shown;
        };
        let Some(draft) = slot.draft.as_ref() else {
            return shown;
        };
        if diff.target.path != slot.path || diff.loading && diff.diff.is_none() {
            return shown;
        }
        let unsaved = draft.is_dirty() || slot.saved_unseen;
        if !unsaved && !(slot.showing && draft.matches_git()) {
            shown.reload_git = std::mem::take(&mut slot.showing);
            return shown;
        }
        let start = Instant::now();
        let mut new = draft.diff();
        new.counts = self.counts.counts(&slot.path, &new);
        slot.diff_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        slot.showing = true;
        if diff.diff.as_ref() == Some(&new) && diff.error.is_none() {
            return shown;
        }
        diff.diff = Some(new);
        // A view's rows are now the draft's: they map back once saved.
        diff.view_live = false;
        diff.error = None;
        diff.relayout();
        shown.changed = true;
        submit_draft_states(scheduler, &self.key, slot.target, diff, draft);
        shown
    }

    /// The resolver shows the draft's text: its file is parsed again when
    /// the draft no longer holds what it shows (the marks of earlier block
    /// choices go, as on any other change of the file).
    fn show_conflict_draft(&mut self, scheduler: &JobScheduler) -> Shown {
        let mut shown = Shown::default();
        let show_base = self.conflict_show_base;
        let Some(target) = self.draft.as_ref().map(|d| d.target) else {
            return shown;
        };
        let Some(conflict) = (match target {
            DiffSlot::Changes => self.conflict.as_mut(),
            DiffSlot::Stream(host, file) => self.streams.conflict_mut(host, file),
            _ => None,
        }) else {
            return shown;
        };
        let Some(slot) = self.draft.as_mut() else {
            return shown;
        };
        let Some(draft) = slot.draft.as_ref() else {
            return shown;
        };
        if conflict.path != slot.path || conflict.changes {
            return shown;
        }
        let Some(file) = conflict.file.as_ref().filter(|f| f.kind.is_text()) else {
            return shown;
        };
        let start = Instant::now();
        let bytes = draft.file_bytes();
        if bytes == file.content {
            return shown;
        }
        let mut next = ConflictFile::new(slot.path.clone(), file.kind, Some(bytes));
        (next.ours_size, next.theirs_size) = (file.ours_size, file.theirs_size);
        conflict.file = Some(next);
        conflict.relayout(show_base);
        slot.diff_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        shown.changed = true;
        submit_conflict_states(scheduler, self, target);
        shown
    }

    /// The first and last line of each conflict block of the resolver's
    /// file, when the draft is of it: lines its edits may not touch.
    fn draft_blocks(&self) -> Vec<(usize, usize)> {
        let Some(slot) = self.draft.as_ref().filter(|d| d.conflict) else {
            return Vec::new();
        };
        self.conflict_in(slot.target)
            .filter(|c| c.path == slot.path)
            .and_then(|c| c.file.as_ref())
            .map(|f| f.blocks.iter().map(|b| (b.start, b.end)).collect())
            .unwrap_or_default()
    }

    /// Whether the draft in `slot` waits for git's diff of what was saved: a
    /// load that found the diff of before (a save taken back at once) still
    /// has to reach it.
    pub(super) fn draft_awaits_git(&self, slot: DiffSlot) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|d| d.target == slot && d.saved_unseen)
    }

    /// Has the draft of the resolver's file `path` follow `bytes`, which a
    /// block choice writes (an undo step of the draft). A draft still
    /// loading goes (it holds the text before the choice; the resolver's
    /// next read starts another). False when the draft has unsaved edits:
    /// the choice would drop them.
    pub(super) fn follow_conflict_choice(&mut self, path: &Path, bytes: &[u8]) -> bool {
        let Some(slot) = self.draft.as_mut().filter(|d| d.conflict && d.path == path) else {
            return true;
        };
        if slot.is_dirty() {
            return false;
        }
        match slot.draft.as_mut() {
            Some(draft) => {
                draft.disk_read(bytes, Instant::now());
                slot.caret = None;
            }
            // Its read lands for no slot and is dropped.
            None => self.draft = None,
        }
        true
    }
}

/// What [`RepoState::show_draft`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Shown {
    /// The slot's diff changed.
    pub(super) changed: bool,
    /// The slot showed the draft's diff and should show git's again.
    pub(super) reload_git: bool,
}

/// git's diff landed in `target`: the draft's slot shows it now.
pub(super) fn git_diff_shown(state: &mut RepoState, target: DiffSlot) {
    if let Some(slot) = state.draft.as_mut().filter(|d| d.target == target) {
        slot.showing = false;
    }
}

/// The diff in `target` (the Changes slot's or a stream card's), from the
/// fields that keep them, so the draft can be held beside it.
fn target_diff<'a>(
    diff: &'a mut Option<DiffState>,
    streams: &'a mut Streams,
    target: DiffSlot,
) -> Option<&'a mut DiffState> {
    match target {
        DiffSlot::Stream(host, file) => streams.file_slot(host, file)?.as_mut(),
        DiffSlot::Changes => diff.as_mut(),
        // No draft of these shows as a diff.
        DiffSlot::Commit | DiffSlot::Compare | DiffSlot::Search | DiffSlot::Files => None,
    }
}

/// [`target_diff`], to read.
pub(super) fn target_diff_ref<'a>(
    diff: &'a Option<DiffState>,
    streams: &'a Streams,
    target: DiffSlot,
) -> Option<&'a DiffState> {
    match target {
        DiffSlot::Stream(host, file) => streams.file(host, file),
        DiffSlot::Changes => diff.as_ref(),
        DiffSlot::Commit | DiffSlot::Compare | DiffSlot::Search | DiffSlot::Files => None,
    }
}

/// Recomputes the line picks of the draft's slot.
fn refresh_target_picks(state: &mut RepoState, target: DiffSlot) {
    match target {
        DiffSlot::Stream(StreamHost::Changes, file) => refresh_card_picks(state, file),
        DiffSlot::Search => {}
        _ => refresh_diff_picks(state),
    }
}

/// What follows a change of the draft of a Changes card: its Find count
/// takes the draft's text, and the stream's list is built again when it
/// gained or lost unsaved edits (a card kept only for them comes or goes).
///
/// Pushes `StreamFindChanged` when the card's Find count changed.
pub(super) fn draft_card_changed(
    state: &mut RepoState,
    was_dirty: bool,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let Some(file) = state.draft_card() else {
        return;
    };
    let slot = DiffSlot::Stream(StreamHost::Changes, file);
    if state.resolver_in(slot).is_some() {
        conflict_card_changed(state, slot, repo, out);
    } else if recount_draft_card(state, file) {
        out.push(RuntimeEvent::StreamFindChanged {
            repo: repo.to_path_buf(),
            host: StreamHost::Changes,
        });
    }
    if state.has_unsaved_draft() != was_dirty {
        state.streams.changes_dirty = true;
    }
}

/// Finds the line states of the draft's text (and of the base, when not
/// known yet), keeping the current ones until they land.
fn submit_draft_states(
    scheduler: &JobScheduler,
    key: &Path,
    target: DiffSlot,
    diff: &mut DiffState,
    draft: &Draft,
) {
    if diff.syntax.language.is_none() {
        return;
    }
    if let Some((job, _)) = diff.states_job.take() {
        scheduler.cancel(job);
    }
    let generation = diff.generation;
    let syntax = diff.syntax;
    let old = diff.states.old.clone();
    let base = (old.is_none() && !draft.header().new_file).then(|| draft.base_bytes().to_vec());
    let text = draft.file_bytes();
    diff.states_read_old = false;
    let job = scheduler.submit(JobSpec::read(key, LINE_STATES_JOB_LABEL, move |ctx| {
        let cancel = ctx.cancel_token();
        let stop = || cancel.is_cancelled();
        let old = match (old, base) {
            (Some(old), _) => Some(old),
            (None, Some(base)) => Some(Arc::new(
                LineStates::of_text(&syntax, &base, stop).ok_or_else(cancelled_states)?,
            )),
            (None, None) => None,
        };
        let new = LineStates::of_text(&syntax, &text, stop).ok_or_else(cancelled_states)?;
        Ok(JobOutput::LineStates(Box::new(StatesOutput {
            target: StatesTarget::Diff(target, generation),
            old,
            new: Some(Arc::new(new)),
            skipped: false,
            old_file: None,
        })))
    }));
    diff.states_job = Some((job, generation));
}

/// After the diff in `slot` landed: for the Changes slot, starts a draft of
/// its file (not while the Changes stream is on: a card's draft starts
/// with [`Runtime::begin_draft`]), or re-reads the file (and the base, when
/// it changed) for the draft it has, dropping a draft of another file; for
/// a card, re-reads the file of the draft that edits it. A draft of
/// another slot is left alone.
pub(super) fn sync_draft(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    match state.draft.as_ref().map(|d| d.target) {
        Some(target) if target != slot => return,
        None if slot != DiffSlot::Changes || state.stream_on(StreamHost::Changes) => return,
        _ => {}
    }
    // A card kept for its unsaved edits after its file stopped being a
    // change: git's diff of it is empty, so the draft keeps its base.
    let kept = match slot {
        DiffSlot::Stream(StreamHost::Changes, file) => {
            usize::try_from(file).is_ok_and(|f| state.stream_orphan(f))
        }
        _ => false,
    };
    let Some(diff) = target_diff_ref(&state.diff, &state.streams, slot) else {
        if slot == DiffSlot::Changes {
            state.draft = None;
        }
        return;
    };
    let path = diff.target.path.clone();
    if state.draft.as_ref().is_some_and(|d| d.path != path) {
        if slot != DiffSlot::Changes {
            // A card whose index another path took: the draft waits for
            // its own file's card.
            return;
        }
        state.draft = None;
    }
    // A draft of the file from while it was conflicted: unsaved edits stay
    // (the diff shows them), a clean one starts again against the base.
    if let Some(slot) = state.draft.as_mut().filter(|d| d.conflict) {
        if slot.is_dirty() {
            slot.conflict = false;
        } else {
            state.draft = None;
        }
    }
    let resolving = state.conflict_in(slot).is_some();
    if diff.loading || !editable_kind(diff.target.kind) || resolving {
        if !editable_kind(diff.target.kind) {
            state.draft = None;
        }
        return;
    }
    let Some(file) = diff.diff.as_ref() else {
        return;
    };
    let target = slot;
    let slot = state
        .draft
        .get_or_insert_with(|| DraftSlot::new(path.clone(), target, false));
    slot.saved_unseen = false;
    // A decoded UTF-16 diff is read-only: its lines are not the file's bytes.
    let text =
        file.content == DiffContent::Text && !file.header.deleted_file && file.decoded.is_none();
    if !text && slot.draft.is_none() {
        slot.error = Some(DraftError::NotText);
        return;
    }
    slot.error = None;
    let header = file.header.clone();
    let old_oid = diff.old_oid().map(str::to_owned);
    let base_changed = slot
        .draft
        .as_ref()
        .is_none_or(|d| !kept && d.header().old_oid.as_deref() != header.old_oid.as_deref());
    let known_base = diff
        .old
        .as_ref()
        .filter(|old| Some(old.oid()) == old_oid.as_deref())
        .map(|old| old.bytes().to_vec());
    let git = slot.draft.is_none().then(|| file.clone());
    if let Some(job) = slot.job.take() {
        scheduler.cancel(job);
    }
    let file_path = toplevel.join(&path);
    let draft_path = path.clone();
    slot.job = Some(
        scheduler.submit(JobSpec::read(&state.key, DRAFT_JOB_LABEL, move |ctx| {
            let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
            let base = if !base_changed {
                None
            } else {
                let bytes = match (&old_oid, known_base) {
                    (None, _) => Vec::new(),
                    (Some(_), Some(bytes)) => bytes,
                    (Some(oid), None) => {
                        match backend.blob(ctx.repo(), oid, MAX_DRAFT_BYTES, cancel)? {
                            Some(bytes) => bytes,
                            None => {
                                return Ok(JobOutput::Draft(Box::new(DraftOutput {
                                    path: draft_path,
                                    working: Some(Err(DraftError::TooLarge)),
                                    base: None,
                                    draft: Some(Err(DraftError::TooLarge)),
                                })));
                            }
                        }
                    }
                };
                Some((header, bytes))
            };
            let working = read_working(&file_path)?;
            let algorithm = backend.diff_algorithm(ctx.repo(), cancel).draft();
            let draft = match (&git, &base, &working) {
                (Some(git), Some((header, base)), Some(Ok(bytes))) => Some(
                    Draft::new(
                        &draft_path,
                        header.clone(),
                        base,
                        bytes,
                        Some(git),
                        algorithm,
                    )
                    .map(Box::new),
                ),
                (Some(_), _, Some(Err(err))) => Some(Err(*err)),
                (Some(_), _, None) => Some(Err(DraftError::NotText)),
                _ => None,
            };
            Ok(JobOutput::Draft(Box::new(DraftOutput {
                path: draft_path,
                working,
                base,
                draft,
            })))
        })),
    );
}

/// Reads the file of Search's draft: the draft itself on its first read,
/// else what the file holds now (unsaved edits stay, as a conflict when it
/// changed under them).
pub(super) fn sync_search_draft(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let Some(slot) = state
        .draft
        .as_mut()
        .filter(|d| d.target == DiffSlot::Search)
    else {
        return;
    };
    if let Some(job) = slot.job.take() {
        scheduler.cancel(job);
    }
    let first = slot.draft.is_none();
    slot.error = None;
    let file = toplevel.join(&slot.path);
    let draft_path = slot.path.clone();
    slot.job = Some(
        scheduler.submit(JobSpec::read(&state.key, DRAFT_JOB_LABEL, move |_ctx| {
            let working = read_working(&file)?;
            // The preview's draft is never diffed.
            let draft = first.then(|| match &working {
                Some(Ok(bytes)) => {
                    Draft::new(&draft_path, DiffHeader::default(), &[], bytes, None, None)
                        .map(Box::new)
                }
                Some(Err(err)) => Err(*err),
                None => Err(DraftError::NotText),
            });
            Ok(JobOutput::Draft(Box::new(DraftOutput {
                path: draft_path,
                working,
                base: None,
                draft,
            })))
        })),
    );
}

/// After the resolver's file in `target` was read: One file's starts a
/// draft of it (not while the Changes stream is on: a card's draft starts
/// with [`Runtime::begin_draft`]), and a draft of the file in `target`
/// follows what the file holds now (after Reload, take it whatever its
/// edits); drops a draft of another file there, and a clean one of a file
/// the resolver cannot edit (a card). A draft of another slot is left alone.
pub(super) fn sync_conflict_draft(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    target: DiffSlot,
) {
    let now = Instant::now();
    let Some(conflict) = state.conflict_in(target) else {
        return;
    };
    match state.draft.as_ref().map(|d| d.target) {
        Some(slot) if slot != target => return,
        None if target != DiffSlot::Changes || state.stream_on(StreamHost::Changes) => return,
        _ => {}
    }
    let path = conflict.path.clone();
    let text: Option<Vec<u8>> = conflict
        .file
        .as_ref()
        .filter(|f| f.kind.is_text() && !conflict.changes)
        .map(|f| f.content.clone());
    if state
        .draft
        .as_ref()
        .is_some_and(|d| d.path != path || (text.is_none() || !d.conflict) && !d.is_dirty())
    {
        state.draft = None;
        if target != DiffSlot::Changes {
            return;
        }
    }
    let Some(content) = text else {
        return;
    };
    let slot = state
        .draft
        .get_or_insert_with(|| DraftSlot::new(path.clone(), target, true));
    slot.conflict = true;
    if let Some(draft) = slot.draft.as_mut() {
        if std::mem::take(&mut slot.reload) {
            if let Err(err) = draft.reload(&content, now) {
                slot.error = Some(err);
            }
            slot.caret = None;
        } else if draft.disk_read(&content, now) == DiskChange::Followed {
            slot.caret = None;
        }
        return;
    }
    if let Some(job) = slot.job.take() {
        scheduler.cancel(job);
    }
    slot.error = None;
    let bytes = content;
    let draft_path = path;
    slot.job = Some(
        scheduler.submit(JobSpec::read(&state.key, DRAFT_JOB_LABEL, move |_ctx| {
            // The resolver's draft is never diffed against git.
            let draft = Draft::new(&draft_path, DiffHeader::default(), &[], &bytes, None, None);
            Ok(JobOutput::Draft(Box::new(DraftOutput {
                path: draft_path,
                working: None,
                base: None,
                draft: Some(draft.map(Box::new)),
            })))
        })),
    );
}

/// Applies a finished draft read, save or undone save; true when `label`
/// was one of them.
pub(super) fn apply_draft(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    label: &str,
    job: JobId,
    kind: &EventKind,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) -> bool {
    let now = Instant::now();
    match label {
        DRAFT_JOB_LABEL => {
            let before = state.draft_status().visible();
            let was_dirty = before.0;
            // The resolver's file holds the draft's first text yet.
            let blocks = state.draft_blocks();
            let Some(slot) = state.draft.as_mut().filter(|s| s.job == Some(job)) else {
                return true;
            };
            if !matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
                return true;
            }
            slot.job = None;
            let target = slot.target;
            let reload = std::mem::take(&mut slot.reload);
            let EventKind::Finished(Ok(JobOutput::Draft(output))) = kind else {
                if matches!(kind, EventKind::Finished(Err(_))) && slot.draft.is_none() {
                    slot.error = Some(DraftError::Unreadable);
                    slot.queued.clear();
                    out.push(RuntimeEvent::DiffChanged {
                        repo: repo.to_path_buf(),
                        slot: target,
                    });
                }
                return true;
            };
            if output.path != slot.path {
                return true;
            }
            if let Some(result) = &output.draft {
                match result {
                    Ok(draft) => {
                        let mut draft = (**draft).clone();
                        for (op, at) in std::mem::take(&mut slot.queued) {
                            if op.touches(&draft, &blocks) {
                                continue;
                            }
                            if let Some(caret) = op.apply(&mut draft, at, &blocks) {
                                slot.caret = Some(caret);
                            }
                        }
                        slot.draft = Some(draft);
                    }
                    Err(err) => {
                        slot.error = Some(*err);
                        slot.queued.clear();
                    }
                }
            } else if let Some(draft) = slot.draft.as_mut() {
                if let Some((header, base)) = &output.base {
                    if let Err(err) = draft.set_base(header.clone(), base) {
                        slot.error = Some(err);
                    }
                }
                match &output.working {
                    Some(Ok(bytes)) if reload => {
                        if let Err(err) = draft.reload(bytes, now) {
                            slot.error = Some(err);
                        }
                        slot.caret = None;
                    }
                    Some(Ok(bytes)) => {
                        if draft.disk_read(bytes, now) == DiskChange::Followed {
                            slot.caret = None;
                        }
                    }
                    // Gone or not text any more: unsaved edits stay, as a
                    // conflict; a clean draft has nothing to keep.
                    _ if draft.is_dirty() => {
                        draft.disk_read(&[], now);
                    }
                    _ => {
                        slot.draft = None;
                        slot.error = Some(DraftError::NotText);
                    }
                }
            }
            if target == DiffSlot::Search {
                search_draft_changed(scheduler, state);
                out.push(RuntimeEvent::DiffChanged {
                    repo: repo.to_path_buf(),
                    slot: target,
                });
                return true;
            }
            let shown = state.show_draft(scheduler);
            if shown.changed || shown.reload_git || state.draft_status().visible() != before {
                refresh_target_picks(state, target);
                draft_card_changed(state, was_dirty, repo, out);
                out.push(RuntimeEvent::DiffChanged {
                    repo: repo.to_path_buf(),
                    slot: target,
                });
            }
            true
        }
        SAVE_DRAFT_JOB_LABEL | UNDO_SAVE_JOB_LABEL => {
            let EventKind::Finished(result) = kind else {
                return true;
            };
            let was_dirty = state.has_unsaved_draft();
            let target = state.draft.as_ref().map_or(DiffSlot::Changes, |d| d.target);
            if let Some(slot) = state.draft.as_mut() {
                slot.saves.retain(|(j, _)| *j != job);
            }
            if let Some(at) = state.save_undoing.iter().position(|(j, ..)| *j == job) {
                let (_, saved_by, undo) = state.save_undoing.remove(at);
                // An undo that could not read or write the file (its host
                // dropped) stays to try again.
                if let (Err(err), Some(saved_by)) = (result, saved_by) {
                    if err.stderr != CHANGED_SINCE_SAVE {
                        state.save_undo.push(undo);
                        state.undo_pushed(UndoKind::Save, saved_by);
                    }
                }
            }
            let Ok(JobOutput::Saved(outcome)) = result else {
                out.push(RuntimeEvent::DiffChanged {
                    repo: repo.to_path_buf(),
                    slot: target,
                });
                return false;
            };
            let slot = state.draft.as_mut();
            match &**outcome {
                SaveOutcome::Saved {
                    path,
                    before,
                    after,
                } => {
                    if let Some(slot) = slot.filter(|s| s.path == *path) {
                        if let Some(draft) = slot.draft.as_mut() {
                            draft.saved(after);
                        }
                        slot.saved_unseen = true;
                    }
                    if before != after {
                        state.save_undo.push(SaveUndo {
                            path: path.clone(),
                            before: before.clone(),
                            after: after.clone(),
                        });
                        let excess = state.save_undo.len().saturating_sub(MAX_SAVE_UNDO);
                        state.save_undo.drain(..excess);
                        state.undo_pushed(UndoKind::Save, job);
                    }
                }
                SaveOutcome::Changed { path, current } => {
                    if let Some(draft) = slot
                        .filter(|s| s.path == *path)
                        .and_then(|s| s.draft.as_mut())
                    {
                        draft.disk_read(current, now);
                    }
                }
                SaveOutcome::Restored { path, restored } => {
                    if let Some(slot) = slot.filter(|s| s.path == *path) {
                        if let Some(draft) = slot.draft.as_mut() {
                            draft.saved(restored);
                        }
                        slot.saved_unseen = true;
                    }
                }
            }
            state.show_draft(scheduler);
            draft_card_changed(state, was_dirty, repo, out);
            out.push(RuntimeEvent::DiffChanged {
                repo: repo.to_path_buf(),
                slot: target,
            });
            // The job event still goes out (the toast and the status refresh).
            false
        }
        _ => false,
    }
}

impl Runtime {
    /// Aims the draft at `slot`: the Changes slot, or a loaded Changes card
    /// whose file can be typed in (All files mode). True when the draft
    /// edits it now (reading the file in the background, edits waiting for
    /// it); false when the slot's file cannot be edited, or another slot's
    /// draft has unsaved edits (or a save running): those are saved or
    /// discarded first. A draft of another slot without unsaved edits goes
    /// (its slot shows git's diff again).
    pub fn begin_draft(&mut self, key: &Path, slot: DiffSlot) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        if !state.draft_editable_in(slot) {
            return false;
        }
        if slot == DiffSlot::Search {
            if let Some(search) = state.repo_search.as_mut() {
                search.keep_selection();
            }
        }
        // A card's resolver: the draft is of its conflicted file.
        let conflict = state.conflict_editable_in(slot);
        let path = if slot == DiffSlot::Search {
            state
                .repo_search()
                .and_then(RepoSearch::preview)
                .map(|p| p.path().to_path_buf())
        } else if conflict {
            state.conflict_in(slot).map(|c| c.path.clone())
        } else {
            state.diff_in(slot).map(|d| d.target.path.clone())
        };
        let Some(path) = path else {
            return false;
        };
        if let Some(current) = state.draft.as_ref() {
            if current.target == slot && current.path == path {
                return true;
            }
            if current.is_dirty() || !current.saves.is_empty() {
                return false;
            }
        }
        if let Some(old) = state.draft.take() {
            if let Some(job) = old.job {
                self.scheduler.cancel(job);
            }
            if old.showing {
                self.diff_generation += 1;
                submit_diff(&self.scheduler, state, old.target, self.diff_generation);
            }
        }
        state.draft = Some(DraftSlot::new(path, slot, conflict));
        if slot == DiffSlot::Search {
            sync_search_draft(&self.scheduler, state);
        } else if conflict {
            sync_conflict_draft(&self.scheduler, state, slot);
        } else {
            sync_draft(&self.scheduler, state, slot);
        }
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot,
        });
        true
    }

    /// Edits the draft of the Changes diff's file and shows its new diff.
    /// Returns the caret after the edit, or `None` when nothing changed or
    /// the draft is still loading (the edit then waits for it; the caret
    /// comes with the next [`RuntimeEvent::DiffChanged`], in
    /// [`DraftStatus::caret`]).
    pub fn edit_draft(&mut self, key: &Path, op: DraftOp) -> Option<Caret> {
        let now = Instant::now();
        let state = self.repos.get_mut(key)?;
        let blocks = state.draft_blocks();
        let was_dirty = state.has_unsaved_draft();
        let slot = state.draft.as_mut()?;
        if slot.error.is_some() {
            return None;
        }
        let target = slot.target;
        let Some(draft) = slot.draft.as_mut() else {
            if slot.job.is_some() && !matches!(op, DraftOp::Undo | DraftOp::Redo) {
                slot.queued.push((op, now));
            }
            return None;
        };
        // The resolver's blocks stay as git wrote them: a choice resolves them.
        if op.touches(draft, &blocks) {
            return None;
        }
        let caret = op.apply(draft, now, &blocks);
        if caret.is_some() {
            slot.caret = caret;
        }
        if target == DiffSlot::Search {
            search_draft_changed(&self.scheduler, state);
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot: target,
            });
            return caret;
        }
        if state.show_draft(&self.scheduler).reload_git {
            self.diff_generation += 1;
            submit_diff(&self.scheduler, state, target, self.diff_generation);
        }
        refresh_target_picks(state, target);
        draft_card_changed(state, was_dirty, key, &mut self.pending);
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot: target,
        });
        caret
    }

    /// Replaces the draft's find matches (the query on the slot the draft
    /// shows in) with `template`: the match on `at`'s line between its
    /// display columns, or every one in the file's lines (one undo step).
    /// Matches on removed lines are not the file's: Replace all counts them
    /// as `skipped`. `None` without a draft or a query.
    pub fn replace_found(
        &mut self,
        key: &Path,
        template: &str,
        at: Option<(usize, u32, u32)>,
        caret: Caret,
    ) -> Option<ReplaceOutcome> {
        let state = self.repos.get(key)?;
        let slot = state.draft.as_ref()?;
        let target = slot.target;
        let query = state.find_query(FindSlot::Diff(target))?.clone();
        let resolver = state.resolver_in(target).filter(|_| slot.conflict);
        let skipped = match (at, resolver) {
            (Some(_), _) => 0,
            (None, Some(conflict)) => block_matches(conflict, &query),
            (None, None) => state
                .diff_in(target)
                .and_then(DiffState::diff)
                .map_or(0, |diff| removed_matches(diff, &query)),
        };
        let op = DraftOp::ReplaceFound {
            query,
            template: template.to_owned(),
            at,
            caret,
        };
        let caret = self.edit_draft(key, op);
        let replaced = caret
            .and_then(|_| self.repos.get(key)?.draft.as_ref()?.draft.as_ref())
            .map_or(0, Draft::last_replaced);
        Some(ReplaceOutcome {
            replaced,
            skipped,
            caret,
        })
    }

    /// Writes the draft to its file (a write job, so it runs before any
    /// git work asked for after it). Refuses, reporting a conflict, when the
    /// file changed on disk since the draft read it, unless `force`
    /// (Overwrite). `None` when there is nothing to save.
    pub fn save_draft(&mut self, key: &Path, force: bool) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let viewing = state.group_view();
        let slot = state.draft.as_mut()?;
        let draft = slot.draft.as_ref()?;
        if !draft.is_dirty() && !force {
            return None;
        }
        let path = slot.path.clone();
        let path_hint = path.clone();
        let bytes = draft.file_bytes();
        let expected = draft.disk_bytes().to_vec();
        let file = toplevel.join(&path);
        let written = bytes.clone();
        let job = self.scheduler.submit(JobSpec::write(
            key,
            SAVE_DRAFT_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |ctx| {
                ctx.about(Object::files(&[&path]));
                let current = read_before(&file, "save file")?;
                if current != expected && !force {
                    return Ok(JobOutput::Saved(Box::new(SaveOutcome::Changed {
                        path,
                        current,
                    })));
                }
                files::write(&file, &written).map_err(|e| GitError::file("save file", &e))?;
                Ok(JobOutput::Saved(Box::new(SaveOutcome::Saved {
                    path,
                    before: current,
                    after: written,
                })))
            },
        ));
        slot.saves.push((job, bytes));
        // Lines typed in a group's view join it by the view's rule when the
        // saved file is checked.
        if let Some(crate::commit_groups::GroupView::Group(id)) = viewing {
            state.selection.typed_in(&path_hint, id);
        }
        Some(job)
    }

    /// Reloads the draft from its file, dropping unsaved edits (an undo
    /// step: Ctrl+Z brings them back). The file is read in the background.
    pub fn reload_draft(&mut self, key: &Path) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        let Some(slot) = state.draft.as_mut().filter(|s| s.draft.is_some()) else {
            return false;
        };
        slot.reload = true;
        if slot.target == DiffSlot::Search {
            sync_search_draft(&self.scheduler, state);
        } else if slot.conflict {
            // The resolver reads its file again; the draft takes it then.
            let target = slot.target;
            self.diff_generation += 1;
            submit_conflict(&self.scheduler, state, target, self.diff_generation);
        } else {
            let target = slot.target;
            sync_draft(&self.scheduler, state, target);
        }
        true
    }

    /// Drops the draft's unsaved edits (Discard on leaving the file): the
    /// diff shows the file on disk again.
    pub fn discard_draft(&mut self, key: &Path) {
        let Some(state) = self.repos.get_mut(key) else {
            return;
        };
        let Some(slot) = state.draft.take() else {
            return;
        };
        if let Some(job) = slot.job {
            self.scheduler.cancel(job);
        }
        if slot.target == DiffSlot::Search {
            search_draft_dropped(&self.scheduler, state);
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot: DiffSlot::Search,
            });
            return;
        }
        self.diff_generation += 1;
        if !slot.conflict {
            if let DiffSlot::Stream(StreamHost::Changes, file) = slot.target {
                // The card shows git's diff again (or closes, when it was
                // kept only for the edits), and Find counts the file on disk.
                state.streams.changes_dirty = true;
                recount_file(
                    &self.scheduler,
                    &self.config,
                    state,
                    StreamHost::Changes,
                    file,
                );
            }
            submit_diff(&self.scheduler, state, slot.target, self.diff_generation);
            return;
        }
        // The resolver shows the file as last read at once, then reads it
        // again (a new draft comes with it).
        let show_base = state.conflict_show_base;
        let target = slot.target;
        if let (Some(conflict), Some(draft)) = (state.conflict_in_mut(target), slot.draft) {
            if let Some(file) = conflict
                .file
                .as_ref()
                .filter(|_| conflict.path == slot.path)
            {
                let mut next = ConflictFile::new(
                    slot.path.clone(),
                    file.kind,
                    Some(draft.disk_bytes().to_vec()),
                );
                (next.ours_size, next.theirs_size) = (file.ours_size, file.theirs_size);
                conflict.file = Some(next);
                conflict.relayout(show_base);
                submit_conflict_states(&self.scheduler, state, target);
            }
        }
        self.pending.push(RuntimeEvent::DiffChanged {
            repo: key.to_path_buf(),
            slot: target,
        });
        submit_conflict(&self.scheduler, state, target, self.diff_generation);
    }

    /// Takes back the newest save (Edit → Undo): the file gets its bytes
    /// from before it, unless it changed since. The draft keeps its text,
    /// now unsaved again.
    pub fn undo_save(&mut self, key: &Path) -> Option<JobId> {
        let toplevel = self.toplevel_of(key)?;
        let state = self.repos.get_mut(key)?;
        let undo = state.save_undo.pop()?;
        let saved_by = state.undo_popped(UndoKind::Save);
        let file = toplevel.join(&undo.path);
        let kept = undo.clone();
        let job = self.scheduler.submit(JobSpec::write(
            key,
            UNDO_SAVE_JOB_LABEL,
            RefreshSet::EMPTY.with(RefreshKind::Status),
            move |_ctx| {
                let current = read_before(&file, "undo save")?;
                if current != undo.after {
                    return Err(GitError::new(
                        "undo save",
                        GitErrorKind::Io,
                        CHANGED_SINCE_SAVE,
                    ));
                }
                files::write(&file, &undo.before).map_err(|e| GitError::file("undo save", &e))?;
                Ok(JobOutput::Saved(Box::new(SaveOutcome::Restored {
                    path: undo.path,
                    restored: undo.before,
                })))
            },
        ));
        state.save_undoing.push((job, saved_by, kept));
        Some(job)
    }
}
