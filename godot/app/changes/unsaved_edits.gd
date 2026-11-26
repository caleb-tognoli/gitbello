class_name UnsavedEdits
extends Node
## The unsaved edits of the file typed in the Changes diff (docs/DIFF_VIEW.md
## Typing in the diff): saving them, and the questions asked before they could
## be lost or left behind.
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

var session: RepoSession = null

var _action: ConfirmationDialog = ConfirmationDialog.new()
var _leave: ConfirmationDialog = ConfirmationDialog.new()
var _overwrite: ConfirmationDialog = ConfirmationDialog.new()
var _proceed: Callable = Callable()
var _cancelled: Callable = Callable()
## Save jobs running, to what follows each.
var _saves: Dictionary[int, Callable] = {}


func _ready() -> void:
	for dialog: ConfirmationDialog in [_action, _leave, _overwrite]:
		dialog.dialog_autowrap = true
		dialog.title = "Unsaved edits"
		dialog.get_ok_button().theme_type_variation = &"PrimaryButton"
		dialog.canceled.connect(_on_cancelled)
		add_child(dialog)
	_action.ok_button_text = "Save and proceed"
	_action.confirmed.connect(func() -> void: save(_take()))
	_leave.ok_button_text = "Save"
	_leave.add_button("Discard", false, &"discard")
	_leave.confirmed.connect(func() -> void: save(_take()))
	_leave.custom_action.connect(func(action: StringName) -> void:
		if action == &"discard":
			_leave.hide()
			discard()
			var proceed: Callable = _take()
			if proceed.is_valid():
				proceed.call())
	_overwrite.title = "Changed on disk"
	_overwrite.ok_button_text = "Overwrite"
	_overwrite.get_ok_button().theme_type_variation = &"DangerButton"
	_overwrite.confirmed.connect(func() -> void: _start_save(true, _take()))


func set_session(value: RepoSession) -> void:
	if session != null and session.job_finished.is_connected(_on_job_finished):
		session.job_finished.disconnect(_on_job_finished)
	session = value
	_saves.clear()
	if session != null:
		session.job_finished.connect(_on_job_finished)


## Whether the Changes diff's file has edits not saved yet.
func is_dirty() -> bool:
	return session != null and bool(session.draft_status().get("dirty", false))


## Whether the file changed on disk under the unsaved edits.
func has_conflict() -> bool:
	return session != null and bool(session.draft_status().get("conflict", false))


## The edited file (worktree-relative), or "" without unsaved edits.
func path() -> String:
	return String(session.diff_info().get("path", "")) if is_dirty() else ""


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
	_ask(_action, tr("%s has unsaved edits. Save them first?") % path().get_file(), proceed)


## Runs `proceed` now without unsaved edits, else after Save or Discard;
## Cancel runs `cancelled`.
func leave(proceed: Callable, cancelled: Callable = Callable()) -> void:
	if not is_dirty():
		proceed.call()
		return
	_ask(_leave, tr("Save your edits to %s?") % path().get_file(), proceed, cancelled)


## Saves the edits, then runs `then` (also when there was nothing to save).
## A file changed on disk since asks before it is overwritten.
func save(then: Callable = Callable()) -> void:
	if has_conflict():
		_ask(_overwrite, tr("%s changed on disk since you started editing it. Overwrite it with your edits?")
				% String(session.diff_info().get("path", "")).get_file(), then)
		return
	_start_save(false, then)


## Drops the unsaved edits: the diff shows the file on disk again.
func discard() -> void:
	if session != null:
		session.discard_draft()


## The open question, for tests: `_action`, `_leave`, `_overwrite` or null.
func open_dialog() -> ConfirmationDialog:
	for dialog: ConfirmationDialog in [_action, _leave, _overwrite]:
		if dialog.visible:
			return dialog
	return null


## Answers the open question as its button `answer` would (`ok`,
## `discard` or `cancel`), for tests.
func answer(answer_id: String) -> void:
	var dialog: ConfirmationDialog = open_dialog()
	if dialog == null:
		return
	match answer_id:
		"ok":
			dialog.hide()
			dialog.confirmed.emit()
		"discard":
			dialog.custom_action.emit(&"discard")
		_:
			dialog.hide()
			dialog.canceled.emit()


func _ask(dialog: ConfirmationDialog, text: String, proceed: Callable, cancelled: Callable = Callable()) -> void:
	_proceed = proceed
	_cancelled = cancelled
	dialog.dialog_text = text
	dialog.min_size = Vector2i(420, 0)
	dialog.reset_size()
	dialog.popup_centered()
	dialog.get_ok_button().grab_focus()
	# As tall as its text: a wrapped label is measured at its last width (none
	# the first time, which leaves blank lines), so fit again once laid out.
	_fit.call_deferred(dialog)


func _fit(dialog: ConfirmationDialog) -> void:
	if dialog.visible:
		dialog.reset_size()
		dialog.move_to_center()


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
