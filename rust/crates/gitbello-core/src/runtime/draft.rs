//! Editing working-copy files in place (see [`crate::draft`]). Each file has
//! one text whatever views show it ([`held`]): typed in one, it shows in all.
//! A view of the Changes diff (the Changes slot, a card in All files mode)
//! shows the text diffed against its own base in place of git's diff; the
//! text loads in the background once an editable diff lands, and edits made
//! before it arrives wait for it. Saving is a write job ([`saving`]), so a
//! commit or discard asked for after it runs after it; Edit → Undo takes a
//! save back.
//!
//! A conflicted text file in the resolver is parsed from the draft's text
//! after each edit, and edits made there that would touch a conflict block
//! (its markers, ours, the base or theirs) are refused, so only lines outside
//! the blocks (those a block choice wrote included) change.
//!
//! Search's preview of a working-copy file ([`DiffSlot::Search`]) takes the
//! text alone, never diffed; the file's results read it too
//! ([`super::repo_search`]). So does the Files view's file
//! ([`DiffSlot::Files`], [`files_slot`]), markers of a conflicted one
//! included.

mod aside;
mod disk;
mod files_slot;
mod held;
mod rows;
mod saving;
mod typed;

use super::*;
use crate::diff::find::FindQuery;
use crate::diff::DiffHeader;
use crate::draft::{
    Caret, DiskChange, Draft, DraftBase, DraftError, EditKind, PutBack, MAX_DRAFT_BYTES,
};
use crate::files;
use crate::jobs::JobContext;

pub(super) use aside::{Asides, Texts};
pub(super) use disk::check_drafts;
pub use disk::{CheckedDraft, DRAFT_CHECK_JOB_LABEL};
pub(super) use files_slot::sync_files_draft;
use held::{DraftFile, Queued, ViewKind};
pub(super) use held::{DraftLimits, Drafts};
pub(super) use rows::{unsaved_rows, with_unsaved};
pub use rows::{IndexedDrafts, DRAFT_ROWS_JOB_LABEL};
pub(super) use saving::SaveUndos;
pub use saving::{LeftFile, SaveOutcome, SAVE_DRAFT_JOB_LABEL, UNDO_SAVE_JOB_LABEL};
pub use typed::TypedSteps;
pub(super) use typed::{reconcile_typed, TypedRun};

pub const DRAFT_JOB_LABEL: &str = "read file to edit";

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
    /// Lines commented or uncommented (see [`Draft::toggle_comment`]).
    ToggleComment {
        first: usize,
        last: usize,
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
    /// A change of the text taken back (see [`Draft::put_back`]).
    PutBack(Box<PutBack>),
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
            | Self::ToggleComment { first, last, .. }
            | Self::Indent { first, last, .. } => Some((*first.min(last), *first.max(last))),
            Self::PasteLines { caret, .. } => Some((caret.0, caret.0)),
            Self::ReplaceFound { at: Some(at), .. } => Some((at.0, at.0)),
            Self::PutBack(change) => {
                let last = change.first + change.found.len().max(1) - 1;
                Some((change.first, last))
            }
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
            Self::ToggleComment { first, last, caret } => {
                draft.toggle_comment(first, last, caret, now)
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
            Self::PutBack(change) => draft.put_back(&change, now),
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

/// The bytes of a file being edited, or why they are not editable (`None`:
/// it is gone).
type Working = Option<Result<Vec<u8>, DraftError>>;

/// What a [`DRAFT_JOB_LABEL`] job read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftOutput {
    path: PathBuf,
    /// The file's [`DraftFile::epoch`] when the read was asked for.
    epoch: u64,
    working: Working,
    /// The text, on a first load.
    text: Option<Result<Box<Draft>, DraftError>>,
    /// What the view's diff compares with, when it changed.
    base: Option<Result<BaseRead, DraftError>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BaseRead {
    New(Box<DraftBase>),
    /// Another blob for the base the view has.
    Set(DiffHeader, Vec<u8>),
    /// The view's base already compares with it.
    Same,
}

/// What a view's diff should compare with.
struct BaseRequest {
    header: DiffHeader,
    old: OldSide,
    /// git's diff of the file, for a new base to match.
    git: FileDiff,
    /// The view has a base, comparing with this blob.
    has: Option<Option<String>>,
}

enum OldSide {
    /// Nothing: a new file.
    Empty,
    Bytes(Vec<u8>),
    /// The file on disk: only unsaved edits show.
    Disk(PathBuf),
    Blob(String),
    /// The file as `rev` has it (`None`: the index), for a file git's diff
    /// says nothing of (it is not a change, or only its mode or name is).
    At {
        rev: Option<String>,
        path: PathBuf,
    },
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

/// A file with edits not on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsavedFile {
    pub path: PathBuf,
    /// It changed on disk under them: saving needs Overwrite.
    pub changed_on_disk: bool,
}

/// What a view shows of [`DraftStatus`].
type Visible = (bool, bool, bool, Option<DraftError>, Option<Caret>);

impl DraftStatus {
    /// What the diff view shows of it: a change of anything else (the
    /// draft becoming ready, its undo stack) sends no event.
    fn visible(&self) -> Visible {
        (
            self.dirty,
            self.conflict,
            self.saving,
            self.error,
            self.caret,
        )
    }
}

/// What a change of a draft reaches beside the repository's state.
pub(super) struct Ui<'a> {
    pub(super) scheduler: &'a JobScheduler,
    pub(super) generation: &'a mut u64,
    pub(super) repo: &'a Path,
    pub(super) out: &'a mut Vec<RuntimeEvent>,
}

impl Ui<'_> {
    fn changed(&mut self, slot: DiffSlot) {
        self.out.push(RuntimeEvent::DiffChanged {
            repo: self.repo.to_path_buf(),
            slot,
        });
    }

    /// Loads git's diff in `slot` again.
    fn reload_git(&mut self, state: &mut RepoState, slot: DiffSlot) {
        *self.generation += 1;
        submit_diff(self.scheduler, state, slot, *self.generation);
    }
}

/// Diff kinds of the Changes view whose new side is the working file (or,
/// of an ignored file shown as plain text, the only one).
fn editable_kind(kind: DiffKind) -> bool {
    matches!(
        kind,
        DiffKind::Head
            | DiffKind::Unstaged
            | DiffKind::Untracked
            | DiffKind::Amend
            | DiffKind::File
    )
}

/// The file's bytes for a draft: `None` when it is gone, an error when its
/// SSH host could not be reached (nothing is known of the file then).
fn read_working(file: &Path) -> Result<Working, GitError> {
    match files::read_limited(file, MAX_DRAFT_BYTES as u64) {
        Err(err) if err.kind() == std::io::ErrorKind::NotConnected => {
            Err(GitError::file("read file", &err))
        }
        Err(_) => Ok(None),
        Ok((_, true)) => Ok(Some(Err(DraftError::TooLarge))),
        Ok((bytes, false)) => Ok(Some(Ok(bytes))),
    }
}

impl RepoState {
    /// The text the draft calls without a slot act on (see
    /// [`Runtime::begin_draft`]), once loaded.
    pub fn draft(&self) -> Option<&Draft> {
        self.drafts.text_in(self.drafts.focus()?)
    }

    /// The text `slot`'s file is edited in, once loaded.
    pub fn draft_in(&self, slot: DiffSlot) -> Option<&Draft> {
        self.drafts.text_in(slot)
    }

    /// The text the file at `path` is edited in, whatever shows it.
    pub fn draft_of(&self, path: &Path) -> Option<&Draft> {
        self.drafts.text_of(path)
    }

    /// Whether the file at `path` has unsaved edits.
    pub fn is_unsaved(&self, path: &Path) -> bool {
        self.drafts.is_dirty(path)
    }

    pub fn draft_status(&self) -> DraftStatus {
        self.drafts
            .focus()
            .map(|slot| self.drafts.status(slot))
            .unwrap_or_default()
    }

    /// The files with edits not on disk, by path (see
    /// [`RuntimeEvent::UnsavedFilesChanged`]).
    pub fn unsaved_files(&self) -> Vec<UnsavedFile> {
        self.drafts.unsaved()
    }

    /// The state of the draft of the file `slot` shows (none: the default).
    pub fn draft_status_in(&self, slot: DiffSlot) -> DraftStatus {
        self.drafts.status(slot)
    }

    /// Whether the file shown in `slot` (the Changes slot or a loaded
    /// Changes card) can take a draft: a working-copy text diff of a file
    /// still there, not decoded from another encoding.
    pub fn draft_editable_in(&self, slot: DiffSlot) -> bool {
        match slot {
            DiffSlot::Search => return self.search_editable(),
            DiffSlot::Files => return self.files_editable(),
            _ => {}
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
        match self.drafts.focus()? {
            DiffSlot::Stream(StreamHost::Changes, file) => Some(file),
            _ => None,
        }
    }

    /// Whether Changes card `file` shows a draft's text.
    pub(super) fn is_draft_card(&self, file: u32) -> bool {
        self.drafts
            .view(DiffSlot::Stream(StreamHost::Changes, file))
            .is_some()
    }

    /// Whether the draft has edits not on disk (for Save and proceed).
    pub fn has_unsaved_draft(&self) -> bool {
        self.draft_status().dirty
    }

    /// Whether `slot` shows a diff of unsaved text.
    pub(super) fn shows_unsaved(&self, slot: DiffSlot) -> bool {
        let view = self.drafts.view(slot).filter(|v| v.showing);
        view.is_some_and(|v| self.drafts.is_dirty(&v.path))
    }

    /// Shows the draft's diff in `slot` while it has unsaved edits or a
    /// save git's diff has not shown yet; git's own diff stays otherwise. A
    /// draft back to the file's text after its diff was shown keeps showing
    /// it when it diffs as git does (the same diff), else asks for git's
    /// again.
    pub(super) fn show_draft_in(&mut self, scheduler: &JobScheduler, slot: DiffSlot) -> Shown {
        let mut shown = Shown::default();
        let Some(view) = self.drafts.view(slot) else {
            return shown;
        };
        match view.kind {
            ViewKind::Text if slot == DiffSlot::Files => return self.show_files_draft(scheduler),
            // Search's preview reads the draft itself.
            ViewKind::Text => return shown,
            ViewKind::Resolver => return self.show_conflict_draft(scheduler, slot),
            ViewKind::Diff => {}
        }
        let Some((view, file)) = self.drafts.both_mut(slot) else {
            return shown;
        };
        let Some(diff) = target_diff(&mut self.diff, &mut self.streams, slot) else {
            return shown;
        };
        let (Some(draft), Some(base)) = (file.text.as_ref(), view.base.as_ref()) else {
            return shown;
        };
        if diff.target.path != view.path || diff.loading && diff.diff.is_none() {
            return shown;
        }
        let unsaved = draft.is_dirty() || view.saved_unseen;
        // A file without text has no line for the caret: one under the
        // removed lines, or in place of an empty file's card once asked for.
        let empty = draft.line_count() == 0;
        let emptied = diff.diff.as_ref().is_some_and(|d| d.line_count() > 0);
        let blank = empty && (view.opened_empty || draft.is_dirty() || emptied);
        if !unsaved && !(view.showing && base.matches_git()) {
            shown.reload_git = std::mem::take(&mut view.showing);
            shown.changed = diff.set_blank(blank);
            return shown;
        }
        let start = Instant::now();
        let mut new = draft.diff(base);
        new.counts = self.counts.counts(&view.path, &new);
        view.diff_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        view.showing = true;
        if diff.diff.as_ref() == Some(&new) && diff.error.is_none() {
            shown.changed = diff.set_blank(blank);
            return shown;
        }
        diff.blank = blank;
        diff.diff = Some(new);
        // A view's rows are now the draft's: they map back once saved.
        diff.view_live = false;
        diff.error = None;
        diff.relayout();
        shown.changed = true;
        submit_draft_states(scheduler, &self.key, slot, diff, draft, base);
        shown
    }

    /// The resolver in `slot` shows the draft's text: its file is parsed
    /// again when the draft no longer holds what it shows (the marks of
    /// earlier block choices go, as on any other change of the file).
    fn show_conflict_draft(&mut self, scheduler: &JobScheduler, slot: DiffSlot) -> Shown {
        let mut shown = Shown::default();
        let show_base = self.conflict_show_base;
        let Some(conflict) = (match slot {
            DiffSlot::Changes => self.conflict.as_mut(),
            DiffSlot::Stream(host, file) => self.streams.conflict_mut(host, file),
            _ => None,
        }) else {
            return shown;
        };
        let Some((view, held)) = self.drafts.both_mut(slot) else {
            return shown;
        };
        let Some(draft) = held.text.as_ref() else {
            return shown;
        };
        if conflict.path != view.path || conflict.changes {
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
        let mut next = ConflictFile::new(view.path.clone(), file.kind, Some(bytes));
        (next.ours_size, next.theirs_size) = (file.ours_size, file.theirs_size);
        conflict.file = Some(next);
        conflict.relayout(show_base);
        view.diff_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        shown.changed = true;
        submit_conflict_states(scheduler, self, slot);
        shown
    }

    /// The first and last line of each conflict block of the resolver in
    /// `slot`, when it edits its file there: lines its edits may not touch.
    fn draft_blocks(&self, slot: DiffSlot) -> Vec<(usize, usize)> {
        let Some(view) = self
            .drafts
            .view(slot)
            .filter(|v| v.kind == ViewKind::Resolver)
        else {
            return Vec::new();
        };
        self.conflict_in(slot)
            .filter(|c| c.path == view.path)
            .and_then(|c| c.file.as_ref())
            .map(|f| f.blocks.iter().map(|b| (b.start, b.end)).collect())
            .unwrap_or_default()
    }

    /// Whether the draft in `slot` waits for git's diff of what was saved: a
    /// load that found the diff of before (a save taken back at once) still
    /// has to reach it.
    pub(super) fn draft_awaits_git(&self, slot: DiffSlot) -> bool {
        self.drafts.view(slot).is_some_and(|v| v.saved_unseen)
    }

    /// The resolver the conflicted file at `path` is typed in, if any (the
    /// one typed in last when several show it).
    pub(super) fn resolver_typed_in(&self, path: &Path) -> Option<DiffSlot> {
        self.drafts.slots_of(path).into_iter().find(|&slot| {
            self.drafts
                .view(slot)
                .is_some_and(|v| v.kind == ViewKind::Resolver)
        })
    }

    /// Has the draft of the conflicted file at `path` follow `bytes`, which
    /// a block choice writes (an undo step of the draft). A draft still
    /// loading goes (it holds the text before the choice; the resolver's
    /// next read starts another). False when the draft has unsaved edits:
    /// the choice would drop them.
    pub(super) fn follow_conflict_choice(
        &mut self,
        scheduler: &JobScheduler,
        path: &Path,
        bytes: &[u8],
    ) -> bool {
        if self.drafts.is_dirty(path) {
            return false;
        }
        let Some(file) = self.drafts.file_mut(path) else {
            return true;
        };
        match file.text.as_mut() {
            Some(text) => {
                text.disk_read(bytes, Instant::now());
                self.drafts.forget_carets(path, None);
            }
            // Its read lands for no slot and is dropped.
            None => {
                self.drafts.drop_file(scheduler, path);
            }
        }
        true
    }
}

/// What [`RepoState::show_draft_in`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Shown {
    /// The slot's diff changed.
    pub(super) changed: bool,
    /// The slot showed the draft's diff and should show git's again.
    pub(super) reload_git: bool,
}

/// git's diff landed in `slot`: a draft there shows it now.
pub(super) fn git_diff_shown(state: &mut RepoState, slot: DiffSlot) {
    if let Some(view) = state.drafts.view_mut(slot) {
        view.showing = false;
    }
}

/// `slot` no longer shows its file for typing in: its view of the draft
/// goes (see [`Drafts::leave`]).
pub(super) fn leave_draft(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let _ = leave_slot(scheduler, state, slot);
}

/// [`leave_draft`]; what follows if the slot stays: it showed the draft's
/// diff, so git's has to load again, or an empty file's line 1.
pub(super) fn leave_slot(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) -> Shown {
    let Some(left) = state.drafts.leave(scheduler, slot) else {
        return Shown::default();
    };
    settle_draft(scheduler, state, &left.path);
    Shown {
        changed: target_diff(&mut state.diff, &mut state.streams, slot)
            .is_some_and(|diff| diff.set_blank(false)),
        reload_git: left.showing,
    }
}

/// Lets go of the file at `path` when nothing needs its draft any more.
fn settle_draft(scheduler: &JobScheduler, state: &mut RepoState, path: &Path) {
    let was_dirty = state.drafts.is_dirty(path);
    if !state.drafts.settle(path) {
        return;
    }
    if was_dirty {
        search_edits_dropped(scheduler, state, path);
        unsaved_changed(state, path, was_dirty);
    }
}

/// [`leave_draft`] when `slot` is about to show another file than `path`.
pub(super) fn leave_draft_for(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    slot: DiffSlot,
    path: &Path,
) {
    if state.drafts.view(slot).is_some_and(|v| v.path != path) {
        leave_draft(scheduler, state, slot);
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
        DiffSlot::Search | DiffSlot::Files => {}
        _ => refresh_diff_picks(state),
    }
}

/// The text of the file at `path` changed (an edit, a read, a save): every
/// view of it shows it. With `before`, what the views showed, only those
/// that show something else now are reported.
fn views_changed(
    state: &mut RepoState,
    ui: &mut Ui,
    path: &Path,
    was_dirty: bool,
    before: Option<&[(DiffSlot, Visible)]>,
) {
    state.drafts.weigh(path);
    let slots = state.drafts.slots_of(path);
    for &slot in &slots {
        if slot == DiffSlot::Search {
            search_draft_changed(ui.scheduler, state);
            ui.changed(slot);
            continue;
        }
        let shown = state.show_draft_in(ui.scheduler, slot);
        if shown.reload_git {
            ui.reload_git(state, slot);
        }
        let now = state.drafts.status(slot).visible();
        let same = before.is_some_and(|before| before.contains(&(slot, now)));
        if same && shown == Shown::default() {
            continue;
        }
        refresh_target_picks(state, slot);
        draft_card_changed(state, slot, ui.repo, ui.out);
        ui.changed(slot);
    }
    if !slots.contains(&DiffSlot::Search) {
        put_search_edits(state, path);
    }
    unsaved_changed(state, path, was_dirty);
}

/// What follows the file at `path` gaining or losing unsaved edits: the
/// Changes stream's list is built again (a card kept only for them comes or
/// goes).
fn unsaved_changed(state: &mut RepoState, path: &Path, was_dirty: bool) {
    if state.drafts.is_dirty(path) != was_dirty {
        state.streams.changes_dirty = true;
    }
}

/// What follows a change of the draft of a Changes card: its Find count
/// takes the draft's text.
///
/// Pushes `StreamFindChanged` when the card's Find count changed.
pub(super) fn draft_card_changed(
    state: &mut RepoState,
    slot: DiffSlot,
    repo: &Path,
    out: &mut Vec<RuntimeEvent>,
) {
    let DiffSlot::Stream(StreamHost::Changes, file) = slot else {
        return;
    };
    if state.resolver_in(slot).is_some() {
        conflict_card_changed(state, slot, repo, out);
    } else if recount_draft_card(state, file) {
        out.push(RuntimeEvent::StreamFindChanged {
            repo: repo.to_path_buf(),
            host: StreamHost::Changes,
        });
    }
}

/// Finds the line states of the draft's text (and of the base, when not
/// known yet) and a Markdown file's preview, keeping the current ones until
/// they land.
fn submit_draft_states(
    scheduler: &JobScheduler,
    key: &Path,
    target: DiffSlot,
    diff: &mut DiffState,
    draft: &Draft,
    base: &DraftBase,
) {
    let path = diff.target.path.clone();
    let previews = markdown::is_markdown_path(&path);
    if diff.syntax.language.is_none() && !previews {
        return;
    }
    if let Some((job, _)) = diff.states_job.take() {
        scheduler.cancel(job);
    }
    let generation = diff.generation;
    let syntax = diff.syntax;
    let compared = (previews && !base.header().new_file).then(|| base.bytes().to_vec());
    let old = diff.states.old.clone();
    let base = (old.is_none() && !base.header().new_file).then(|| base.bytes().to_vec());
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
        let markdown = markdown::text_document(&path, compared.as_deref(), &text);
        Ok(JobOutput::LineStates(Box::new(StatesOutput {
            target: StatesTarget::Diff(target, generation),
            old,
            new: Some(Arc::new(new)),
            skipped: false,
            old_file: None,
            markdown: markdown.map(Arc::new),
        })))
    }));
    diff.states_job = Some((job, generation));
}

/// Whether `slot` takes up a draft of the file it shows by itself: the
/// Changes slot does (not while the Changes stream is on: a card's draft
/// starts with [`Runtime::begin_draft`]), unless another view has the
/// draft, and any slot that shows a file with unsaved edits.
fn takes_draft(state: &RepoState, slot: DiffSlot, path: &Path) -> bool {
    if state.drafts.view(slot).is_some() {
        return true;
    }
    let hidden = slot == DiffSlot::Changes && state.stream_on(StreamHost::Changes);
    let free = slot == DiffSlot::Changes && state.drafts.focus().is_none();
    !hidden && (free || state.drafts.holds(path))
}

/// Shows the file at `path` for typing in `slot`; the Changes slot also
/// takes the calls without a slot, unless another view has them.
fn attach_draft(state: &mut RepoState, slot: DiffSlot, path: &Path, kind: ViewKind) {
    state.drafts.attach(slot, path, kind);
    if slot == DiffSlot::Changes && state.drafts.focus().is_none() {
        state.drafts.set_focus(slot);
    }
}

/// After the diff in `slot` landed: its view of the draft reads the file
/// again (and the base, when it changed), a view of another file going
/// first; a slot without one takes the draft up when [`takes_draft`] says.
pub(super) fn sync_draft(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let Some(diff) = target_diff_ref(&state.diff, &state.streams, slot) else {
        if slot == DiffSlot::Changes {
            leave_draft(scheduler, state, slot);
        }
        return;
    };
    let path = diff.target.path.clone();
    if slot == DiffSlot::Changes {
        leave_draft_for(scheduler, state, slot, &path);
    } else if state.drafts.view(slot).is_some_and(|v| v.path != path) {
        // A card whose index another path took: the draft waits for its own
        // file's card.
        return;
    }
    if !takes_draft(state, slot, &path) {
        return;
    }
    // A draft of the file from while it was conflicted: unsaved edits stay
    // (the diff shows them), a clean one starts again against the base.
    let resolved = state
        .drafts
        .view(slot)
        .is_some_and(|v| v.kind == ViewKind::Resolver);
    if resolved && !state.drafts.is_dirty(&path) {
        state.drafts.restart(scheduler, &path);
    }
    let Some(diff) = target_diff_ref(&state.diff, &state.streams, slot) else {
        return;
    };
    if !editable_kind(diff.target.kind) {
        leave_draft(scheduler, state, slot);
        return;
    }
    if diff.loading || state.conflict_in(slot).is_some() {
        if resolved {
            state.drafts.attach(slot, &path, ViewKind::Diff);
        }
        return;
    }
    let Some(git) = diff.diff.clone() else {
        return;
    };
    let kind = diff.target.kind;
    let original = diff.target.original_path.clone();
    let old_oid = diff.old_oid().map(str::to_owned);
    let known = diff
        .old
        .as_ref()
        .filter(|old| Some(old.oid()) == old_oid.as_deref())
        .map(|old| old.bytes().to_vec());
    attach_draft(state, slot, &path, ViewKind::Diff);
    let amend_base = state.amend_base().map(str::to_owned);
    let unborn = state.status.as_ref().is_some_and(|s| s.oid.is_none());
    let Some((view, file)) = state.drafts.both_mut(slot) else {
        return;
    };
    view.saved_unseen = false;
    // A decoded UTF-16 diff is read-only: its lines are not the file's bytes.
    let text =
        git.content == DiffContent::Text && !git.header.deleted_file && git.decoded.is_none();
    if !text && file.text.is_none() {
        view.error = Some(DraftError::NotText);
        return;
    }
    view.error = None;
    let has = view.base.as_ref().map(|b| b.header().old_oid.clone());
    // git says nothing of a file that is not a change (or whose lines are
    // the same, moved or with another mode): it compares with the file as
    // git has it.
    let silent = old_oid.is_none()
        && !git.header.new_file
        && git.line_count() == 0
        && kind != DiffKind::Untracked
        && !unborn;
    let old = if kind == DiffKind::File {
        OldSide::Disk(path.clone())
    } else if silent {
        OldSide::At {
            rev: match kind {
                DiffKind::Amend => amend_base,
                DiffKind::Unstaged => None,
                _ => Some("HEAD".to_owned()),
            },
            path: original.unwrap_or_else(|| path.clone()),
        }
    } else {
        match (&old_oid, known) {
            (None, _) => OldSide::Empty,
            (Some(_), Some(bytes)) => OldSide::Bytes(bytes),
            (Some(oid), None) => OldSide::Blob(oid.clone()),
        }
    };
    let changed = has
        .as_ref()
        .is_none_or(|has| silent || has.as_deref() != git.header.old_oid.as_deref());
    let base = changed.then(|| BaseRequest {
        header: git.header.clone(),
        old,
        git,
        has,
    });
    submit_read(scheduler, state, &path, Some(slot), base, None);
}

/// Reads the file at `path` for its draft: the text itself on the first
/// read, else what the file holds now (unsaved edits stay, as a conflict
/// when it changed under them); with `base`, also what `slot`'s diff
/// compares with. A host out of reach gives `shown`, the file as a view
/// shows it, on the first read.
fn submit_read(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    path: &Path,
    slot: Option<DiffSlot>,
    base: Option<BaseRequest>,
    shown: Option<Arc<OldFile>>,
) {
    let Some(toplevel) = state.toplevel.clone() else {
        return;
    };
    let Some(file) = state.drafts.file(path) else {
        return;
    };
    let (first, epoch) = (file.text.is_none(), file.epoch);
    let at = toplevel.join(path);
    let owned = path.to_path_buf();
    let job = scheduler.submit(JobSpec::read(&state.key, DRAFT_JOB_LABEL, move |ctx| {
        let base = base
            .map(|base| read_old_side(ctx, &toplevel, base))
            .transpose()?;
        let working = match (read_working(&at), shown) {
            (Err(_), Some(shown)) if first => Some(Ok(shown.bytes().to_vec())),
            (read, _) => read?,
        };
        let mut text = None;
        let mut read_text = || match &working {
            Some(Ok(bytes)) => Draft::new(&owned, bytes),
            Some(Err(err)) => Err(*err),
            None => Err(DraftError::NotText),
        };
        let base = match base {
            Some(OldRead::New(header, bytes, git)) => {
                let read = read_text();
                let algorithm = ctx
                    .backend()
                    .diff_algorithm(ctx.repo(), ctx.cancel_token())
                    .draft();
                // Without the file git read, nothing to match it with.
                let new = match &read {
                    Ok(file) => DraftBase::new(header, &bytes, file, Some(&git), algorithm),
                    Err(_) => Draft::new(&owned, &[])
                        .and_then(|file| DraftBase::new(header, &bytes, &file, None, algorithm)),
                };
                text = Some(read);
                Some(new.map(|base| BaseRead::New(Box::new(base))))
            }
            Some(OldRead::Set(header, bytes)) => Some(Ok(BaseRead::Set(header, bytes))),
            Some(OldRead::Same) => Some(Ok(BaseRead::Same)),
            Some(OldRead::TooLarge) => Some(Err(DraftError::TooLarge)),
            None => None,
        };
        let text = first.then(|| text.unwrap_or_else(&mut read_text).map(Box::new));
        Ok(JobOutput::Draft(Box::new(DraftOutput {
            path: owned.clone(),
            epoch,
            text,
            base,
            working,
        })))
    }));
    let old = match slot.and_then(|slot| state.drafts.view_mut(slot)) {
        Some(view) => view.read.replace(job),
        None => match state.drafts.file_mut(path) {
            Some(file) => file.read.replace(job),
            None => None,
        },
    };
    if let Some(old) = old {
        scheduler.cancel(old);
    }
}

enum OldRead {
    New(DiffHeader, Vec<u8>, Box<FileDiff>),
    Set(DiffHeader, Vec<u8>),
    Same,
    TooLarge,
}

fn read_old_side(
    ctx: &JobContext,
    toplevel: &Path,
    base: BaseRequest,
) -> Result<OldRead, GitError> {
    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
    let BaseRequest {
        mut header,
        old,
        mut git,
        has,
    } = base;
    let oid = match old {
        OldSide::Empty => None,
        OldSide::Bytes(bytes) => {
            return Ok(match has {
                Some(_) => OldRead::Set(header, bytes),
                None => OldRead::New(header, bytes, Box::new(git)),
            })
        }
        OldSide::Disk(path) => match read_working(&toplevel.join(path))? {
            Some(Ok(bytes)) => {
                return Ok(match has {
                    Some(_) => OldRead::Set(header, bytes),
                    None => OldRead::New(header, bytes, Box::new(git)),
                })
            }
            Some(Err(_)) => return Ok(OldRead::TooLarge),
            // Gone: its unsaved edits are all there is.
            None => {
                header.new_file = true;
                None
            }
        },
        OldSide::Blob(oid) => Some(oid),
        OldSide::At { rev, path } => {
            let slashed = path.to_string_lossy().replace('\\', "/");
            let entry = backend.entry_at(toplevel, rev.as_deref(), &slashed, cancel)?;
            let oid = entry.map(|(_, oid)| oid);
            header.old_oid.clone_from(&oid);
            header.new_file = oid.is_none();
            // The draft's diff of the unedited file is git's: no lines.
            git.header = header.clone();
            if has.as_ref().is_some_and(|has| *has == oid) {
                return Ok(OldRead::Same);
            }
            oid
        }
    };
    let bytes = match oid {
        None => Vec::new(),
        Some(oid) => match backend.blob(ctx.repo(), &oid, MAX_DRAFT_BYTES, cancel)? {
            Some(bytes) => bytes,
            None => return Ok(OldRead::TooLarge),
        },
    };
    Ok(match has {
        Some(_) => OldRead::Set(header, bytes),
        None => OldRead::New(header, bytes, Box::new(git)),
    })
}

/// Search's preview shows the file at `path`, which can be typed in: takes
/// its draft up when it has unsaved edits.
pub(super) fn attach_search_draft(scheduler: &JobScheduler, state: &mut RepoState, path: &Path) {
    if !takes_draft(state, DiffSlot::Search, path) || !state.search_editable() {
        return;
    }
    if state.drafts.view(DiffSlot::Search).is_none() {
        attach_draft(state, DiffSlot::Search, path, ViewKind::Text);
        search_draft_changed(scheduler, state);
        sync_search_draft(scheduler, state);
    }
}

/// Reads the file of Search's draft again.
pub(super) fn sync_search_draft(scheduler: &JobScheduler, state: &mut RepoState) {
    let Some(view) = state.drafts.view_mut(DiffSlot::Search) else {
        return;
    };
    view.error = None;
    let path = view.path.clone();
    submit_read(scheduler, state, &path, Some(DiffSlot::Search), None, None);
}

/// After the resolver's file in `slot` was read: its view of the draft
/// follows what the file holds now (after Reload, takes it whatever its
/// edits), one of another file going first, and a clean one of a file the
/// resolver cannot edit; a slot without one takes the draft up when
/// [`takes_draft`] says.
pub(super) fn sync_conflict_draft(scheduler: &JobScheduler, state: &mut RepoState, slot: DiffSlot) {
    let now = Instant::now();
    let Some(conflict) = state.conflict_in(slot) else {
        return;
    };
    let path = conflict.path.clone();
    let text: Option<Vec<u8>> = conflict
        .file
        .as_ref()
        .filter(|f| f.kind.is_text() && !conflict.changes)
        .map(|f| f.content.clone());
    if !takes_draft(state, slot, &path) {
        return;
    }
    if let Some(view) = state.drafts.view(slot) {
        let other = view.path != path;
        let stale = text.is_none() || view.kind != ViewKind::Resolver;
        if other || stale && !state.drafts.is_dirty(&path) {
            if other {
                leave_draft(scheduler, state, slot);
            } else {
                state.drafts.drop_file(scheduler, &path);
            }
            if slot != DiffSlot::Changes {
                return;
            }
        }
    }
    let Some(content) = text else {
        return;
    };
    attach_draft(state, slot, &path, ViewKind::Resolver);
    let Some((view, file)) = state.drafts.both_mut(slot) else {
        return;
    };
    if let Some(text) = file.text.as_mut() {
        let took = if std::mem::take(&mut file.reload) {
            if let Err(err) = text.reload(&content, now) {
                view.error = Some(err);
            }
            true
        } else {
            text.disk_read(&content, now) == DiskChange::Followed
        };
        if took {
            state.drafts.forget_carets(&path, None);
        }
        return;
    }
    view.error = None;
    let epoch = file.epoch;
    if let Some(job) = view.read.take() {
        scheduler.cancel(job);
    }
    let owned = path;
    view.read = Some(
        scheduler.submit(JobSpec::read(&state.key, DRAFT_JOB_LABEL, move |_ctx| {
            let text = Draft::new(&owned, &content).map(Box::new);
            Ok(JobOutput::Draft(Box::new(DraftOutput {
                path: owned,
                epoch,
                working: Some(Ok(content)),
                text: Some(text),
                base: None,
            })))
        })),
    );
}

/// The resolver's file in `slot` was read: its draft follows it (or keeps its
/// edits), and every view of the file shows the draft's text. The slot's own
/// change is the caller's to report.
pub(super) fn conflict_landed(state: &mut RepoState, ui: &mut Ui, slot: DiffSlot) {
    sync_conflict_draft(ui.scheduler, state, slot);
    state.show_draft_in(ui.scheduler, slot);
    let Some(path) = state.drafts.view(slot).map(|v| v.path.clone()) else {
        return;
    };
    for other in state.drafts.slots_of(&path) {
        if other != slot && state.show_draft_in(ui.scheduler, other).changed {
            draft_card_changed(state, other, ui.repo, ui.out);
            ui.changed(other);
        }
    }
}

/// Applies a finished draft read, save or undone save; true when `label`
/// was a read's (a save's job event still goes out: the toast and the
/// status refresh).
pub(super) fn apply_draft(
    state: &mut RepoState,
    ui: &mut Ui,
    label: &str,
    job: JobId,
    kind: &EventKind,
) -> bool {
    match label {
        DRAFT_JOB_LABEL => {
            if matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
                apply_read(state, ui, job, kind);
            }
            true
        }
        DRAFT_CHECK_JOB_LABEL => {
            if matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
                disk::apply_check(state, ui, job, kind);
            }
            true
        }
        DRAFT_ROWS_JOB_LABEL => {
            if matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
                rows::apply_lookup(state, job, kind);
            }
            true
        }
        SAVE_DRAFT_JOB_LABEL | UNDO_SAVE_JOB_LABEL => {
            if !matches!(kind, EventKind::Finished(_) | EventKind::Cancelled) {
                return true;
            }
            saving::apply_save(state, ui, job, kind);
            false
        }
        _ => false,
    }
}

fn apply_read(state: &mut RepoState, ui: &mut Ui, job: JobId, kind: &EventKind) {
    let now = Instant::now();
    let Some((path, slot)) = state.drafts.reading(job) else {
        return;
    };
    let before = state.drafts.visible(&path);
    let was_dirty = state.drafts.is_dirty(&path);
    if let Some(view) = slot.and_then(|slot| state.drafts.view_mut(slot)) {
        view.read = None;
    }
    let Some(file) = state.drafts.file_mut(&path) else {
        return;
    };
    if file.read == Some(job) {
        file.read = None;
    }
    let EventKind::Finished(Ok(JobOutput::Draft(output))) = kind else {
        let failed = matches!(kind, EventKind::Finished(Err(_))) && file.text.is_none();
        file.reload = false;
        if failed {
            file.queued.clear();
            state.drafts.set_error(&path, DraftError::Unreadable);
            for (slot, _) in before {
                ui.changed(slot);
            }
        } else if file.text.is_some() {
            apply_queued(state, &path);
            views_changed(state, ui, &path, was_dirty, Some(&before));
        }
        settle_draft(ui.scheduler, state, &path);
        return;
    };
    take_text(state, &path, output, now);
    if let Some(view) = slot.and_then(|slot| state.drafts.view_mut(slot)) {
        match &output.base {
            Some(Ok(BaseRead::New(base))) => view.base = Some((**base).clone()),
            Some(Ok(BaseRead::Set(header, bytes))) => {
                if let Some(Err(err)) = view.base.as_mut().map(|b| b.set(header.clone(), bytes)) {
                    view.error = Some(err);
                }
            }
            Some(Err(err)) => view.error = Some(*err),
            Some(Ok(BaseRead::Same)) | None => {}
        }
    }
    let again = state
        .drafts
        .file(&path)
        .is_some_and(|f| f.reload && f.saves.is_empty());
    if again {
        // Read before a save landed: the text to reload is newer.
        submit_read(ui.scheduler, state, &path, slot, None, None);
    }
    views_changed(state, ui, &path, was_dirty, Some(&before));
    settle_draft(ui.scheduler, state, &path);
}

/// The file at `path` takes what `output` read of it, then the edits that
/// waited for it.
fn take_text(state: &mut RepoState, path: &Path, output: &DraftOutput, now: Instant) {
    let Some(file) = state.drafts.file_mut(path) else {
        return;
    };
    if file.text.is_some() {
        take_disk(state, path, output.epoch, &output.working, now);
    } else {
        file.reload = false;
        file.unseen = false;
        match &output.text {
            Some(Ok(text)) => file.text = Some((**text).clone()),
            Some(Err(err)) => {
                let err = *err;
                state.drafts.set_error(path, err);
            }
            None => {}
        }
    }
    apply_queued(state, path);
}

/// The text of the file at `path` follows what the file holds, `working`:
/// one without unsaved edits takes it (an undo step; its history goes when
/// no view showed the file), one with them keeps them, as a conflict.
fn take_disk(state: &mut RepoState, path: &Path, epoch: u64, working: &Working, now: Instant) {
    let viewed = state.drafts.is_viewed(path);
    let Some(file) = state.drafts.file_mut(path) else {
        return;
    };
    let unseen = file.unseen;
    file.unseen &= !viewed;
    // A save landed since, or is running: these may be older bytes.
    if epoch != file.epoch || !file.saves.is_empty() {
        return;
    }
    let Some(text) = file.text.as_mut() else {
        return;
    };
    let reload = std::mem::take(&mut file.reload);
    let mut error = None;
    let mut took = false;
    match working {
        Some(Ok(bytes)) if reload => {
            error = text.reload(bytes, now).err();
            took = true;
        }
        Some(Ok(bytes)) if unseen && !text.is_dirty() => {
            if bytes != text.disk_bytes() {
                match Draft::new(path, bytes) {
                    Ok(new) => *text = new,
                    Err(err) => {
                        file.text = None;
                        error = Some(err);
                    }
                }
                took = true;
            }
        }
        Some(Ok(bytes)) => took = text.disk_read(bytes, now) == DiskChange::Followed,
        // Gone or not text any more: unsaved edits stay, as a conflict;
        // a clean draft has nothing to keep.
        _ if text.is_dirty() => {
            text.disk_read(&[], now);
        }
        _ => {
            file.text = None;
            error = Some(DraftError::NotText);
        }
    }
    if took {
        state.drafts.forget_carets(path, None);
    }
    if let Some(error) = error {
        state.drafts.set_error(path, error);
    }
}

/// Makes the edits of the file at `path` that waited for its text (dropped
/// when it has none).
fn apply_queued(state: &mut RepoState, path: &Path) {
    let queued = state
        .drafts
        .file_mut(path)
        .map(|f| std::mem::take(&mut f.queued))
        .unwrap_or_default();
    if queued.is_empty() {
        return;
    }
    // The resolver's file holds the draft's first text yet.
    let blocks: HashMap<DiffSlot, Vec<(usize, usize)>> = queued
        .iter()
        .map(|q| (q.slot, state.draft_blocks(q.slot)))
        .collect();
    let groups = state.selection.has_groups();
    let mut carets = Vec::new();
    for Queued { op, at, slot } in queued {
        let blocks = blocks.get(&slot).map_or(&[][..], Vec::as_slice);
        let origin = state.typing_origin(slot);
        state.drafts.typed(path, origin, groups);
        let Some(text) = state.drafts.file_mut(path).and_then(|f| f.text.as_mut()) else {
            return;
        };
        if op.touches(text, blocks) {
            continue;
        }
        if let Some(caret) = op.apply(text, at, blocks) {
            carets.push((slot, caret));
        }
    }
    for (slot, caret) in carets {
        if let Some(view) = state.drafts.view_mut(slot) {
            view.caret = Some(caret);
        }
    }
}

impl Runtime {
    /// Aims the draft at `slot`: the Changes slot, a loaded Changes card
    /// whose file can be typed in (All files mode) or Search's preview.
    /// True when the draft edits it now (reading the file in the
    /// background, edits waiting for it); false when the slot's file cannot
    /// be edited. The calls without a slot act on it from now on.
    /// The view that had them goes when its file has nothing unsaved (its
    /// slot shows git's diff again).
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
        let path = match slot {
            DiffSlot::Search => state
                .repo_search()
                .and_then(RepoSearch::preview)
                .map(|p| p.path().to_path_buf()),
            DiffSlot::Files => state.files_path(),
            _ if conflict => state.conflict_in(slot).map(|c| c.path.clone()),
            _ => state.diff_in(slot).map(|d| d.target.path.clone()),
        };
        let Some(path) = path else {
            return false;
        };
        let shows = state.drafts.view(slot).is_some_and(|v| v.path == path);
        // One the Files view could not read is read again.
        let failed =
            slot == DiffSlot::Files && state.drafts.view(slot).is_some_and(|v| v.error.is_some());
        if state.drafts.focus() == Some(slot) && shows && !failed {
            return true;
        }
        let mut ui = Ui {
            scheduler: &self.scheduler,
            generation: &mut self.diff_generation,
            repo: key,
            out: &mut self.pending,
        };
        if let Some(old) = state.drafts.focus().filter(|&s| s != slot) {
            let idle = state
                .drafts
                .view(old)
                .is_some_and(|v| v.path != path && !state.drafts.holds(&v.path));
            if idle {
                let left = leave_slot(ui.scheduler, state, old);
                if left.reload_git {
                    ui.reload_git(state, old);
                }
                if left.changed {
                    ui.changed(old);
                }
            }
        }
        state.drafts.set_focus(slot);
        state.drafts.touch(&path);
        if !shows || failed {
            let kind = match slot {
                DiffSlot::Search | DiffSlot::Files => ViewKind::Text,
                _ if conflict => ViewKind::Resolver,
                _ => ViewKind::Diff,
            };
            leave_draft(ui.scheduler, state, slot);
            attach_draft(state, slot, &path, kind);
            state.drafts.set_focus(slot);
            match kind {
                ViewKind::Text if slot == DiffSlot::Files => {
                    files_slot::read_files_draft(ui.scheduler, state);
                }
                ViewKind::Text => sync_search_draft(ui.scheduler, state),
                ViewKind::Resolver => sync_conflict_draft(ui.scheduler, state, slot),
                ViewKind::Diff => sync_draft(ui.scheduler, state, slot),
            }
        }
        ui.changed(slot);
        true
    }

    /// Shows line 1 of the empty file in `slot` (the Changes slot or a
    /// Changes card) to type in, in place of its card; false when it cannot
    /// be typed in.
    pub fn edit_empty_file(&mut self, key: &Path, slot: DiffSlot) -> bool {
        if !self.begin_draft(key, slot) {
            return false;
        }
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        if let Some(view) = state.drafts.view_mut(slot) {
            view.opened_empty = true;
        }
        // Once its text is read, if it is not yet.
        if state.show_draft_in(&self.scheduler, slot).changed {
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot,
            });
        }
        true
    }

    /// How many bytes each worktree's drafts may hold: those of the files
    /// kept only for their undo history, and unsaved text (for tests; see
    /// [`DraftError::NoRoom`]).
    pub fn set_draft_limits(&mut self, histories: usize, unsaved: usize) {
        self.draft_limits = DraftLimits { histories, unsaved };
        for state in self.repos.values_mut() {
            state.drafts.limits = self.draft_limits;
        }
    }

    /// [`Self::edit_draft_in`] of the slot the draft was aimed at last.
    pub fn edit_draft(&mut self, key: &Path, op: DraftOp) -> Option<Caret> {
        let slot = self.repos.get(key)?.drafts.focus()?;
        self.edit_draft_in(key, slot, op)
    }

    /// Edits the draft of the file `slot` shows; every view of the file
    /// shows its new text. Returns the caret after the edit, or `None` when
    /// nothing changed or the draft is still loading (the edit then waits
    /// for it; the caret comes with the next [`RuntimeEvent::DiffChanged`],
    /// in [`DraftStatus::caret`]).
    pub fn edit_draft_in(&mut self, key: &Path, slot: DiffSlot, op: DraftOp) -> Option<Caret> {
        let now = Instant::now();
        let state = self.repos.get_mut(key)?;
        let blocks = state.draft_blocks(slot);
        let origin = state.typing_origin(slot);
        let groups = state.selection.has_groups();
        let view = state.drafts.view(slot)?;
        if view.error.is_some() {
            return None;
        }
        let path = view.path.clone();
        let was_dirty = state.drafts.is_dirty(&path);
        let reading = view.read.is_some();
        let unsure = state.drafts.is_unsure(slot);
        let full = state.drafts.is_full_for(&path);
        let file = state.drafts.file_mut(&path)?;
        if full {
            return None;
        }
        if unsure {
            file.queued.push(Queued { op, at: now, slot });
            self.typed_in_files(key, slot);
            return None;
        }
        let Some(text) = file.text.as_mut() else {
            let waits = reading || file.read.is_some();
            if waits && !matches!(op, DraftOp::Undo | DraftOp::Redo) {
                file.queued.push(Queued { op, at: now, slot });
                self.typed_in_files(key, slot);
            }
            return None;
        };
        // The resolver's blocks stay as git wrote them: a choice resolves them.
        if op.touches(text, &blocks) {
            return None;
        }
        state.drafts.typed(&path, origin, groups);
        let text = state.drafts.file_mut(&path)?.text.as_mut()?;
        let caret = op.apply(text, now, &blocks);
        if caret.is_some() {
            state.drafts.forget_carets(&path, Some(slot));
            if let Some(view) = state.drafts.view_mut(slot) {
                view.caret = caret;
            }
        }
        state.drafts.touch(&path);
        let mut ui = Ui {
            scheduler: &self.scheduler,
            generation: &mut self.diff_generation,
            repo: key,
            out: &mut self.pending,
        };
        views_changed(state, &mut ui, &path, was_dirty, None);
        if caret.is_some() {
            self.typed_in_files(key, slot);
        }
        caret
    }

    /// [`Self::replace_found_in`] of the slot the draft was aimed at last.
    pub fn replace_found(
        &mut self,
        key: &Path,
        template: &str,
        at: Option<(usize, u32, u32)>,
        caret: Caret,
    ) -> Option<ReplaceOutcome> {
        let slot = self.repos.get(key)?.drafts.focus()?;
        self.replace_found_in(key, slot, template, at, caret)
    }

    /// Replaces the find matches of the draft in `slot` (the query on that
    /// slot) with `template`: the match on `at`'s line between its display
    /// columns, or every one in the file's lines (one undo step). Matches
    /// on removed lines are not the file's: Replace all counts them as
    /// `skipped`. `None` without a draft or a query.
    pub fn replace_found_in(
        &mut self,
        key: &Path,
        slot: DiffSlot,
        template: &str,
        at: Option<(usize, u32, u32)>,
        caret: Caret,
    ) -> Option<ReplaceOutcome> {
        let state = self.repos.get(key)?;
        let resolves = state.drafts.view(slot)?.kind == ViewKind::Resolver;
        let query = state.find_query(FindSlot::Diff(slot))?.clone();
        let resolver = state.resolver_in(slot).filter(|_| resolves);
        let skipped = match (at, resolver) {
            (Some(_), _) => 0,
            (None, Some(conflict)) => block_matches(conflict, &query),
            (None, None) => state
                .diff_in(slot)
                .and_then(DiffState::diff)
                .map_or(0, |diff| removed_matches(diff, &query)),
        };
        let op = DraftOp::ReplaceFound {
            query,
            template: template.to_owned(),
            at,
            caret,
        };
        let caret = self.edit_draft_in(key, slot, op);
        let replaced = caret
            .and_then(|_| self.repos.get(key)?.drafts.text_in(slot))
            .map_or(0, Draft::last_replaced);
        Some(ReplaceOutcome {
            replaced,
            skipped,
            caret,
        })
    }

    /// [`Self::reload_draft_of`] the file the draft was aimed at last.
    pub fn reload_draft(&mut self, key: &Path) -> bool {
        let path = self.repos.get(key).and_then(|state| {
            let drafts = &state.drafts;
            Some(drafts.view(drafts.focus()?)?.path.clone())
        });
        path.is_some_and(|path| self.reload_draft_of(key, &path))
    }

    /// Reloads the draft of the file at `path` from the file, dropping
    /// unsaved edits (an undo step: Ctrl+Z brings them back). The file is
    /// read in the background.
    pub fn reload_draft_of(&mut self, key: &Path, path: &Path) -> bool {
        let Some(state) = self.repos.get_mut(key) else {
            return false;
        };
        let Some(file) = state.drafts.file_mut(path).filter(|f| f.text.is_some()) else {
            return false;
        };
        file.reload = true;
        if let Some(slot) = state.resolver_typed_in(path) {
            // The resolver reads its file again; the draft takes it then.
            self.diff_generation += 1;
            submit_conflict(&self.scheduler, state, slot, self.diff_generation);
            return true;
        }
        match state.drafts.slots_of(path).first() {
            Some(DiffSlot::Search) => sync_search_draft(&self.scheduler, state),
            slot => {
                let slot = slot.copied();
                submit_read(&self.scheduler, state, path, slot, None, None);
            }
        }
        true
    }

    /// [`Self::discard_drafts`] of the file the draft was aimed at last
    /// (Discard on leaving it).
    pub fn discard_draft(&mut self, key: &Path) {
        let path = self.repos.get(key).and_then(|state| {
            let drafts = &state.drafts;
            Some(drafts.view(drafts.focus()?)?.path.clone())
        });
        if let Some(path) = path {
            self.discard_drafts(key, &[path]);
        }
    }

    /// Drops the unsaved edits and the undo history of the files at
    /// `paths`: the views of them show the files on disk again.
    pub fn discard_drafts(&mut self, key: &Path, paths: &[PathBuf]) {
        for path in paths {
            self.discard_one(key, path);
        }
    }

    /// Drops what is held of the file at `path`, and returns it.
    fn discard_one(&mut self, key: &Path, path: &Path) -> Option<DraftFile> {
        let state = self.repos.get_mut(key)?;
        let disk = state
            .drafts
            .file(path)
            .map(|f| f.text.as_ref().map(|t| t.disk_bytes().to_vec()))?;
        let was_dirty = state.drafts.is_dirty(path);
        let (file, views) = state.drafts.drop_file(&self.scheduler, path);
        search_edits_dropped(&self.scheduler, state, path);
        for view in views {
            let slot = view.slot;
            match view.kind {
                ViewKind::Text => {
                    if slot == DiffSlot::Files {
                        files_slot::show_files_disk(&self.scheduler, state, disk.as_deref());
                    }
                    self.pending.push(RuntimeEvent::DiffChanged {
                        repo: key.to_path_buf(),
                        slot,
                    });
                }
                ViewKind::Diff => {
                    if let Some(diff) = target_diff(&mut state.diff, &mut state.streams, slot) {
                        diff.set_blank(false);
                    }
                    if let DiffSlot::Stream(StreamHost::Changes, file) = slot {
                        // The card shows git's diff again (or closes, when
                        // it was kept only for the edits), and Find counts
                        // the file on disk.
                        state.streams.changes_dirty = true;
                        recount_file(
                            &self.scheduler,
                            &self.config,
                            state,
                            StreamHost::Changes,
                            file,
                        );
                    }
                    self.diff_generation += 1;
                    submit_diff(&self.scheduler, state, slot, self.diff_generation);
                }
                ViewKind::Resolver => {
                    // The resolver shows the file as last read at once, then
                    // reads it again (a new draft comes with it).
                    if let Some(disk) = &disk {
                        show_resolver_text(&self.scheduler, state, slot, path, disk);
                    }
                    self.pending.push(RuntimeEvent::DiffChanged {
                        repo: key.to_path_buf(),
                        slot,
                    });
                    self.diff_generation += 1;
                    submit_conflict(&self.scheduler, state, slot, self.diff_generation);
                }
            }
        }
        unsaved_changed(state, path, was_dirty);
        file
    }
}

/// The resolver in `slot` shows the conflicted file at `path` as `bytes`.
fn show_resolver_text(
    scheduler: &JobScheduler,
    state: &mut RepoState,
    slot: DiffSlot,
    path: &Path,
    bytes: &[u8],
) {
    let show_base = state.conflict_show_base;
    let Some(conflict) = state.conflict_in_mut(slot).filter(|c| c.path == path) else {
        return;
    };
    let Some(file) = conflict.file.as_ref() else {
        return;
    };
    let mut next = ConflictFile::new(path.to_path_buf(), file.kind, Some(bytes.to_vec()));
    (next.ours_size, next.theirs_size) = (file.ours_size, file.theirs_size);
    conflict.file = Some(next);
    conflict.relayout(show_base);
    submit_conflict_states(scheduler, state, slot);
}
