//! What the working copy's file in the Files view changed since the last
//! commit ([`TextChanges`]). A file git's status calls unchanged is its own
//! last commit's version: nothing is read for it, and its marks start with
//! the first key typed. A changed one's is read once its tab has shown for a
//! moment ([`SETTLE`]), so walking through the tree reads none; it is
//! compared in the job, and followed in memory from there.

use super::*;
use crate::backend::BlobAt;
use crate::draft::{xdiff, Caret, MAX_DRAFT_BYTES};
use crate::files_view::changes::{changes_of, Base, BaseKey, NoMarks, TextChanges};
use crate::files_view::open_file::OpenKind;
use crate::repo::Change;
use crate::runtime::draft::DraftOp;

/// How long a changed file shows before its last commit's version is read.
const SETTLE: Duration = Duration::from_millis(150);

/// What the last status says a file compares with.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Compared {
    Nothing(NoMarks),
    With { key: BaseKey, changed: bool },
}

/// What a read of the last commit's version found.
#[derive(Debug)]
enum Found {
    Nothing(NoMarks),
    /// The version, and the changes of the text given against it.
    Changes(Box<TextChanges>),
}

#[derive(Debug)]
struct BaseRead {
    key: BaseKey,
    read: Read<Result<Found, GitError>>,
}

/// How the file shown is compared with the last commit.
#[derive(Debug)]
pub(super) struct Comparing {
    /// `None`: the status is to be asked again.
    with: Option<Compared>,
    read: Option<BaseRead>,
    /// The version read last that nothing compares with, or whose read
    /// failed (`None`): tried again after a refresh.
    nothing: Option<(BaseKey, Option<NoMarks>)>,
    /// When a first read may start.
    due: Instant,
}

impl Default for Comparing {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            with: None,
            read: None,
            nothing: None,
            due: now.checked_add(SETTLE).unwrap_or(now),
        }
    }
}

impl Comparing {
    /// The status was read again.
    pub(super) fn refreshed(&mut self) {
        self.with = None;
        if matches!(self.nothing, Some((_, None))) {
            self.nothing = None;
        }
    }

    /// The version `changes` still waits for: a changed file's until it is
    /// read.
    fn wanted(&self, changes: Option<&TextChanges>) -> Option<&BaseKey> {
        let Some(Compared::With { key, changed: true }) = &self.with else {
            return None;
        };
        let has = changes.is_some_and(|c| c.base().read && c.base().key == *key);
        let nothing = self.nothing.as_ref().is_some_and(|(of, _)| of == key);
        (!has && !nothing).then_some(key)
    }

    /// Why the file has no marks, when nothing can be compared.
    fn no_marks(&self) -> Option<NoMarks> {
        match self.with.as_ref()? {
            Compared::Nothing(why) => Some(*why),
            Compared::With { key, .. } => {
                let (of, why) = self.nothing.as_ref()?;
                why.filter(|_| of == key)
            }
        }
    }
}

/// What the status says the file at `path` compares with; `None` without a
/// status yet.
fn compared(state: &RepoState, path: &str) -> Option<Compared> {
    let status = state.status.as_ref()?;
    let file = Path::new(path);
    let nothing = |why| Some(Compared::Nothing(why));
    let Some(head) = &status.oid else {
        return nothing(NoMarks::New);
    };
    if state.edit_hidden(file) {
        return nothing(NoMarks::Incomparable);
    }
    let mut from = None;
    let mut new = false;
    for change in status.changes.iter().filter(|c| c.path == file) {
        match change.state {
            FileState::Unmerged(_) => return nothing(NoMarks::Conflicted),
            FileState::Ignored => return nothing(NoMarks::Incomparable),
            FileState::Untracked => new = true,
            FileState::Tracked { index, worktree } => match (index, worktree) {
                (Change::Added, _) | (_, Change::Added) => new = true,
                (Change::TypeChanged, _) | (_, Change::TypeChanged) => {
                    return nothing(NoMarks::Incomparable)
                }
                _ => {
                    let original = change.original_path.as_deref().unwrap_or(file);
                    from = Some(slashed(original));
                }
            },
        }
    }
    if new && from.is_none() {
        return nothing(NoMarks::New);
    }
    let changed = from.is_some();
    Some(Compared::With {
        key: BaseKey {
            head: head.clone(),
            path: from.unwrap_or_else(|| path.to_owned()),
        },
        changed,
    })
}

/// Reads the file as `key`'s commit has it and compares `text` with it.
fn read_base(
    ctx: &JobContext,
    toplevel: &Path,
    key: BaseKey,
    path: &str,
    text: Arc<OldFile>,
    syntax: &Syntax,
) -> Result<Found, GitError> {
    let (backend, cancel) = (ctx.backend(), ctx.cancel_token());
    // What git converts on its way to a commit is another text there.
    if backend.converts(toplevel, path, cancel)? {
        return Ok(Found::Nothing(NoMarks::Incomparable));
    }
    let spec = format!("{}:{}", key.head, key.path);
    let bytes = match backend.blob_at(toplevel, &spec, MAX_DRAFT_BYTES, cancel)? {
        BlobAt::Read { bytes, .. } => bytes,
        BlobAt::Missing => return Ok(Found::Nothing(NoMarks::New)),
        BlobAt::TooLarge { .. } => return Ok(Found::Nothing(NoMarks::Incomparable)),
    };
    if std::str::from_utf8(&bytes).is_err() || crate::diff::looks_binary(&bytes) {
        return Ok(Found::Nothing(NoMarks::Incomparable));
    }
    let algorithm = backend.diff_algorithm(ctx.repo(), cancel).draft();
    let options = xdiff::Options {
        algorithm: algorithm.unwrap_or_default(),
        ..xdiff::Options::default()
    };
    let states = syntax
        .language
        .is_some()
        .then(|| LineStates::of_text(syntax, &bytes, || cancel.is_cancelled()))
        .flatten()
        .map(Arc::new);
    let file = Arc::new(OldFile::new(key.head.clone(), bytes));
    let changes = changes_of(&file, &text, &options);
    let base = Base {
        key,
        file,
        states,
        options,
        read: true,
    };
    let changes = TextChanges::new(base, text, Some(changes));
    Ok(Found::Changes(Box::new(changes)))
}

/// Starts reading the last commit's version of the file shown, once it has
/// shown for a moment.
pub(super) fn read_changes(
    scheduler: &JobScheduler,
    repo: &Path,
    toplevel: &Path,
    open: &mut OpenFiles,
) {
    let (Some(shown), Some(diff)) = (open.shown.as_mut(), open.diff.as_ref()) else {
        return;
    };
    let comparing = &mut shown.comparing;
    let Some(key) = comparing.wanted(diff.changes.as_ref()).cloned() else {
        comparing.read = None;
        return;
    };
    let reading = comparing.read.as_ref().is_some_and(|read| read.key == key);
    let Some(text) = diff.old.clone().filter(|_| !diff.loading) else {
        return;
    };
    if reading || Instant::now() < comparing.due {
        return;
    }
    let (toplevel, path) = (toplevel.to_path_buf(), shown.key.path.clone());
    let syntax = diff.syntax;
    comparing.read = Some(BaseRead {
        key: key.clone(),
        read: Read::submit(scheduler, repo, JobPriority::Normal, move |ctx| {
            read_base(ctx, &toplevel, key, &path, text, &syntax)
        }),
    });
}

/// Brings the marks of the file shown in line with its text and the last
/// status; whether they are others now. `caret` is the line typed at.
pub(in crate::runtime) fn sync_changes(state: &mut RepoState, caret: Option<usize>) -> bool {
    let Some(path) = state.files_view().and_then(FilesView::working_path) else {
        return false;
    };
    let shown = state.files_view().and_then(|f| f.open.shown.as_ref());
    let with = match shown.is_some_and(|s| s.comparing.with.is_none()) {
        true => compared(state, path),
        false => None,
    };
    let draft = state.drafts.text_of(Path::new(path));
    let Some(files) = state.files_view.as_deref_mut() else {
        return false;
    };
    let ignored = files.file_is_ignored();
    let (Some(shown), Some(diff)) = (files.open.shown.as_mut(), files.open.diff.as_mut()) else {
        return false;
    };
    let comparing = &mut shown.comparing;
    if with.is_some() {
        comparing.with = with;
    }
    let editable = shown.draft.is_some()
        || shown.kind == Some(OpenKind::Text) && shown.read_only.is_none() && !shown.link;
    if shown.kind.is_some() && !editable {
        comparing.with = Some(Compared::Nothing(NoMarks::ReadOnly));
    } else if ignored {
        comparing.with = Some(Compared::Nothing(NoMarks::Incomparable));
    }
    let text = diff.old.as_ref().filter(|_| diff.shown.is_some());
    let (Some(with), Some(text)) = (comparing.with.as_ref(), text) else {
        return false;
    };
    let Compared::With { key, changed } = with else {
        comparing.read = None;
        return diff.set_changes(None);
    };

    let mut marked = false;
    if let Some(changes) = diff.changes.as_mut() {
        marked = changes.update(text, caret);
    }
    let mut next = None;
    if *changed {
        let landed = comparing.read.as_ref().map(|base| base.read.poll());
        let of = |base: &BaseRead| base.key == *key;
        let current = comparing.read.as_ref().is_some_and(of);
        match landed {
            None | Some(Landed::Waiting) => {}
            Some(Landed::Done(Ok(Found::Changes(mut found)))) if current => {
                comparing.read = None;
                found.update(text, None);
                next = Some(Some(*found));
            }
            Some(Landed::Done(found)) if current => {
                comparing.read = None;
                let why = match found {
                    Ok(Found::Nothing(why)) => Some(why),
                    _ => None,
                };
                comparing.nothing = Some((key.clone(), why));
                next = Some(None);
            }
            Some(_) => comparing.read = None,
        }
    } else if diff.changes.as_ref().is_none_or(|c| c.base().key != *key) {
        // What is on disk is the last commit's.
        comparing.read = None;
        let unsaved = draft.filter(|draft| draft.is_dirty());
        next = Some(unsaved.map(|draft| {
            let file = Arc::new(OldFile::new(key.head.clone(), draft.disk_bytes().to_vec()));
            // Those found of the text before the first key.
            let states = diff.states.old.clone();
            let states = states.filter(|s| s.line_count() == file.line_count() as usize);
            let base = Base {
                key: key.clone(),
                file: Arc::clone(&file),
                states,
                options: xdiff::Options::default(),
                read: false,
            };
            let mut changes = TextChanges::new(base, file, Some(Vec::new()));
            changes.update(text, caret);
            changes
        }));
    }
    match next {
        Some(mut next) => {
            if let (Some(next), Some(before)) = (next.as_mut(), diff.changes.as_ref()) {
                next.follow(before);
            }
            diff.set_changes(next)
        }
        None => {
            if marked {
                diff.relayout();
            }
            marked
        }
    }
}

impl DiffState {
    /// The marks of a Files view's text (none of any other diff).
    pub fn changes(&self) -> Option<&TextChanges> {
        self.changes.as_ref()
    }

    /// Whether there were or are marks.
    fn set_changes(&mut self, changes: Option<TextChanges>) -> bool {
        if self.changes.is_none() && changes.is_none() {
            return false;
        }
        self.changes = changes;
        self.relayout();
        true
    }

    /// Opens change `index`, or closes the open one; whether that is new.
    pub(super) fn open_change(&mut self, index: Option<usize>) -> bool {
        let new = self.changes.as_mut().is_some_and(|c| c.open(index));
        if new {
            self.relayout();
        }
        new
    }
}

impl FilesView {
    /// What the current tab's text changed since the last commit; `None`
    /// until that is known, and for a file without marks.
    pub fn changes(&self) -> Option<&TextChanges> {
        self.file()?.changes()
    }

    /// Why the working copy's file has no marks, when nothing can be
    /// compared.
    pub fn no_marks(&self) -> Option<NoMarks> {
        self.open.shown.as_ref()?.comparing.no_marks()
    }

    /// The last commit's version of the file is not read yet: there are no
    /// marks, or still those of the commit before.
    pub fn is_reading_commit(&self) -> bool {
        let Some(shown) = self.open.shown.as_ref() else {
            return false;
        };
        let changes = self.changes();
        match (&shown.comparing.with, changes) {
            (Some(Compared::With { key, .. }), Some(changes)) => changes.base().key != *key,
            _ => shown.comparing.wanted(changes).is_some(),
        }
    }

    /// The last commit's version is being read, or waits to be.
    pub(super) fn is_comparing(&self) -> bool {
        let shown = self.open.shown.as_ref();
        shown.is_some_and(|s| s.comparing.wanted(self.changes()).is_some())
    }
}

impl Runtime {
    /// Opens change `index` of the Files view's text (its old lines show
    /// above the new ones, [`TextChanges::opened`]), or closes the open one;
    /// whether that is new. [`RuntimeEvent::DiffChanged`] follows.
    pub fn open_file_change(&mut self, key: &Path, index: Option<usize>) -> bool {
        self.edit_file_changes(key, |diff| diff.open_change(index))
    }

    /// Goes to the change after line `from` of the Files view's text, or
    /// before it ([`TextChanges::step`]), an open change moving along.
    /// Returns its index.
    pub fn step_file_change(
        &mut self,
        key: &Path,
        from: Option<usize>,
        forward: bool,
    ) -> Option<usize> {
        let mut found = None;
        self.edit_file_changes(key, |diff| {
            let Some(changes) = diff.changes.as_mut() else {
                return false;
            };
            let open = changes.open_index();
            found = changes.step(from, forward);
            let moved = changes.open_index() != open;
            if moved {
                diff.relayout();
            }
            moved
        });
        found
    }

    fn edit_file_changes(&mut self, key: &Path, edit: impl FnOnce(&mut DiffState) -> bool) -> bool {
        let files = self.repos.get_mut(key).and_then(|s| s.files_view.as_mut());
        let changed = files.and_then(|f| f.file_mut()).is_some_and(edit);
        if changed {
            self.pending.push(RuntimeEvent::DiffChanged {
                repo: key.to_path_buf(),
                slot: DiffSlot::Files,
            });
        }
        changed
    }

    /// Puts change `index` of the Files view's text back to what the last
    /// commit has: an edit of the text, one undo step. `caret` is where the
    /// text's caret is. Returns the caret after it; `None` when nothing
    /// changed or, as for any edit, the text is still being read. Refused
    /// while that commit's version is not read.
    pub fn put_back_file_change(
        &mut self,
        key: &Path,
        index: usize,
        caret: Caret,
    ) -> Option<Caret> {
        let files = self.repos.get(key)?.files_view()?;
        if files.is_reading_commit() {
            return None;
        }
        let change = files.changes()?.put_back(index, caret)?;
        if !self.begin_draft(key, DiffSlot::Files) {
            return None;
        }
        self.edit_draft_in(key, DiffSlot::Files, DraftOp::PutBack(Box::new(change)))
    }
}
