class_name UnsavedEdits
extends Node
## The unsaved edits of the file typed in the Changes diff, or in one of its
## All files cards (docs/DIFF_VIEW.md Typing in the diff): saving them, and
## the questions asked before they could be lost or left behind. They name
## the draft's own file (`RepoSession.draft_status().path`), wherever it
## shows.
## - `before_action`: ticking lines, Commit, Stage, Shelve or Discard on the
##   edited file asks "Save and proceed / Cancel" every time, unless Settings →
##   General → Save edits without asking (`save_without_asking`) saves first
##   without a word.
## - `leave`: showing another file, view, worktree or tab, or quitting, asks
##   "Save / Discard / Cancel".
## - `save`: when the file changed on disk under the edits, asks before
##   overwriting it.
## Each question's answer runs `proceed` once the file is saved (or the edits
## dropped); Cancel runs `cancelled`, if any.

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")

var session: RepoSession = null

## The question asked (`before_action`, `leave` or `save`'s overwrite).
var _dialog: FormDialog = null
var _proceed: Callable = Callable()
var _cancelled: Callable = Callable()
## Save jobs running, to what follows each.
var _saves: Dictionary[int, Callable] = {}


func _ready() -> void:
	_dialog = FORM.instantiate() as FormDialog
	_dialog.canceled.connect(_on_cancelled)
	add_child(_dialog)


func set_session(value: RepoSession) -> void:
	if session != null and session.job_finished.is_connected(_on_job_finished):
		session.job_finished.disconnect(_on_job_finished)
	session = value
	_saves.clear()
	if session != null:
		session.job_finished.connect(_on_job_finished)


## Whether the file typed in has edits not saved yet.
func is_dirty() -> bool:
	return session != null and bool(session.draft_status().get("dirty", false))


## Whether the file changed on disk under the unsaved edits.
func has_conflict() -> bool:
	return session != null and bool(session.draft_status().get("conflict", false))


## The edited file (worktree-relative), or "" without unsaved edits.
func path() -> String:
	return String(session.draft_status().get("path", "")) if is_dirty() else ""


## Whether an action on `paths` (the edited file itself when empty) has to
## wait for the edits to be saved.
func blocks(paths: PackedStringArray = PackedStringArray()) -> bool:
	var edited: String = path()
	return not edited.is_empty() and (paths.is_empty() or paths.has(edited))


## Runs `proceed` now, or once the edits are saved when the action on
## `paths` (the edited file when empty) touches them: after "Save and
## proceed", or straight away with Save edits without asking on.
func before_action(proceed: Callable, paths: PackedStringArray = PackedStringArray()) -> void:
	if not blocks(paths):
		proceed.call()
		return
	if bool(Core.settings().get("save_without_asking", false)):
		save(proceed)
		return
	_ask("Unsaved edits", "Save and proceed", path(), [{"text": tr("Unsaved")}], proceed)
	_dialog.open()


## Runs `proceed` now without unsaved edits, else after Save or Discard;
## Cancel runs `cancelled`.
func leave(proceed: Callable, cancelled: Callable = Callable()) -> void:
	if not is_dirty():
		proceed.call()
		return
	_ask("Unsaved edits", "Save", path(), [{"text": tr("Unsaved")}], proceed, cancelled)
	_dialog.set_alternative("Discard", func() -> void:
		discard()
		var then: Callable = _take()
		if then.is_valid():
			then.call(), true)
	_dialog.open()


## Saves the edits, then runs `then` (also when there was nothing to save).
## A file changed on disk since asks before it is overwritten.
func save(then: Callable = Callable()) -> void:
	if has_conflict():
		_ask("Changed on disk", "Overwrite", String(session.draft_status().get("path", "")),
				[{"text": tr("Changed on disk"), "tone": &"warning"}], then)
		_dialog.make_destructive()
		_dialog.add_note("Your edits replace what changed on disk.")
		_dialog.open()
		return
	_start_save(false, then)


## Drops the unsaved edits: the diff shows the file on disk again.
func discard() -> void:
	if session != null:
		session.discard_draft()


## The open question, for tests, or null.
func open_dialog() -> FormDialog:
	return _dialog if _dialog != null and _dialog.visible else null


## Answers the open question as its button `answer` would (`ok`,
## `discard` or `cancel`), for tests.
func answer(answer_id: String) -> void:
	if open_dialog() == null:
		return
	match answer_id:
		"ok":
			_dialog.submit()
		"discard":
			_dialog.alternative_button().pressed.emit()
		_:
			_dialog.hide()
			_dialog.canceled.emit()


## Asks `title_text` about the edited file at `file` (with `facts`): OK
## (`ok_text`) saves, then runs `proceed`; Cancel runs `cancelled`. Callers
## add to it, then open it.
func _ask(title_text: String, ok_text: String, file: String, facts: Array, proceed: Callable,
		cancelled: Callable = Callable()) -> void:
	_proceed = proceed
	_cancelled = cancelled
	var overwrite: bool = title_text == "Changed on disk"
	_dialog.begin(title_text, ok_text, func(_values: Dictionary) -> void:
		if overwrite:
			_start_save(true, _take())
		else:
			save(_take()))
	_dialog.narrow()
	_dialog.set_ok_icon(AppTheme.icon(&"Save"))
	_dialog.add_subject(&"FileModified", file.get_file(), facts, "", "", file, "M")


func _take() -> Callable:
	var proceed: Callable = _proceed
	_proceed = Callable()
	_cancelled = Callable()
	return proceed


func _on_cancelled() -> void:
	var cancelled: Callable = _cancelled
	_proceed = Callable()
	_cancelled = Callable()
	if cancelled.is_valid():
		cancelled.call()


func _start_save(force: bool, then: Callable) -> void:
	if session == null:
		return
	var job: int = session.save_draft(force)
	if job < 0:
		if then.is_valid() and not is_dirty():
			then.call()
		return
	_saves[job] = then


## A save finished: what follows runs once the file holds the edits; a file
## changed on disk meanwhile asks first.
func _on_job_finished(job: int, _label: String, ok: bool, _error: Dictionary) -> void:
	if not _saves.has(job):
		return
	var then: Callable = _saves[job]
	_saves.erase(job)
	if not ok:
		return
	if has_conflict():
		save(then)
	elif then.is_valid():
		then.call()
