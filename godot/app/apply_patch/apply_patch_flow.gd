class_name ApplyPatchFlow
extends Node
## Apply patch (docs/APPLY_PATCH.md): picks patch files (or takes dropped
## ones), has core read and check them, and shows what they hold in a form:
## a plain diff's files, a mailbox's commits (As commits) or its files
## (Changes only), with what does not fit. Applying runs as a job; a
## working-copy apply offers Undo, commits undo from the undo strip.

## The Changes view should show (`conflicts`: at the first conflicted file).
signal changes_requested(conflicts: bool)

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
## How long the check may take before the form opens with a spinner.
const OPEN_DELAY: float = 0.2
## A file's fact for why `git apply --check` refused it (core's ids).
const FAILURES: Dictionary[String, String] = {
	"does_not_apply": "doesn't fit", "exists": "already exists", "missing": "missing",
	"index": "differs from staged",
}
const FAILURE_TIPS: Dictionary[String, String] = {
	"does_not_apply": "Its lines changed since the patch was made",
	"exists": "The patch adds it, but it is already there",
	"missing": "The patch changes it, but it is not there",
	"index": "Its staged and working versions differ",
}
## Rows a list shows before it scrolls.
const MAX_ROWS: int = 12

## Asks for the patch files: `func(folder: String, picked: Callable)`,
## calling `picked` with a `PackedStringArray`. Empty uses the native open
## dialog; tests replace it.
static var picker: Callable = Callable()

var session: RepoSession = null:
	set = set_session
var feedback: Feedback = null
## `RepoOps.when_clear`: asks about unsaved edits a patch would write over.
var when_clear: Callable = Callable()

var _form: FormDialog = null
## The check waited for, or -1.
var _job: int = -1
## `mailbox` patches: `commits` or `changes`.
var _how: String = "commits"
var _check: Dictionary = {}
var _origin: Control = null
## The form's notes and each file row's fact texts, for tests and screenshots.
var _notes: PackedStringArray = PackedStringArray()
var _facts: Dictionary[String, PackedStringArray] = {}


func _ready() -> void:
	_form = FORM.instantiate() as FormDialog
	_form.field_changed.connect(_on_field_changed)
	add_child(_form)


func set_session(value: RepoSession) -> void:
	if session != null and session.patch_check_ready.is_connected(_on_check_ready):
		session.patch_check_ready.disconnect(_on_check_ready)
		session.status_changed.disconnect(_on_status_changed)
	session = value
	if session != null:
		session.patch_check_ready.connect(_on_check_ready)
		session.status_changed.connect(_on_status_changed)


func form() -> FormDialog:
	return _form


## The notes under the form's rows (tests and screenshots).
func notes() -> PackedStringArray:
	return _notes


## The fact texts of file `path`'s row (tests and screenshots).
func file_facts(path: String) -> PackedStringArray:
	return _facts.get(path, PackedStringArray())


## Whether a check runs (the form waits for it).
func checking() -> bool:
	return _job >= 0


## Applies `files` (several: one series, in file-name order), or asks for
## them first when empty.
func start(files: PackedStringArray = PackedStringArray()) -> void:
	var block: String = String(session.apply_patch_block())
	if not block.is_empty():
		_toast(tr("Cannot apply a patch"), tr(block))
		return
	_origin = Actions.origin()
	if not files.is_empty():
		_start_check(files)
		return
	var folder: String = Core.last_patch_folder()
	if folder.is_empty() or not DirAccess.dir_exists_absolute(folder):
		folder = session.toplevel().get_base_dir()
	if picker.is_valid():
		picker.call(folder, _start_check)
		return
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_FILES
	dialog.title = tr("Apply patch")
	dialog.filters = PackedStringArray(["*.patch, *.diff, *.mbox, *.eml ; " + tr("Patches"),
			"* ; " + tr("All files")])
	dialog.current_dir = folder
	dialog.files_selected.connect(_start_check)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered_ratio(0.6)


func _start_check(files: PackedStringArray) -> void:
	if files.is_empty():
		return
	Core.set_last_patch_folder(files[0].get_base_dir())
	_job = session.load_patch_check(files)
	if _job < 0:
		return
	var job: int = _job
	get_tree().create_timer(OPEN_DELAY).timeout.connect(func() -> void:
		if _job == job:
			_show_checking(files))


## The form while the check runs: the files with a spinner.
func _show_checking(files: PackedStringArray) -> void:
	_form.begin("Apply patch", "Apply", Callable())
	_form.narrow()
	_form.add_note(_names(files))
	_form.add_item("checking", &"Load", tr("Patch"), true, true,
			[{"text": tr("Checking…"), "busy": true}])
	_form.validator = func(_values: Dictionary) -> String: return "Checking…"
	_form.open()


func _on_check_ready() -> void:
	if _job < 0:
		return
	_job = -1
	_check = session.patch_check()
	if _check.is_empty():
		_form.hide()
		var error: String = String(session.patch_check_error())
		_toast(tr("Cannot apply the patch"), tr(error) if error == "Not a patch" else error)
		return
	_how = "commits" if _check["format"] == "mailbox" else "changes"
	_build()


## A status read after the check (an Undo finishing, an edit) can lift or
## add the block on commits: the open form follows it.
func _on_status_changed() -> void:
	if _check.is_empty() or not _form.visible:
		return
	var now: Dictionary = session.patch_check()
	if now.is_empty():
		return
	if now["commits_block"] != _check["commits_block"] or now["edited"] != _check["edited"]:
		_check = now
		_build()


func _on_field_changed(key: String) -> void:
	if key != "how" or _check.is_empty():
		return
	var how: String = String(_form.values().get("how", _how))
	if how != _how:
		_how = how
		_build()


## The form for `_check` and `_how`.
func _build() -> void:
	var mailbox: bool = _check["format"] == "mailbox"
	var commits: Array = _check["commits"]
	var as_commits: bool = mailbox and _how == "commits"
	var three_way: bool = bool(_check["three_way"])
	var ok_text: String = tr("Apply")
	if as_commits:
		ok_text = tr("Apply 1 commit") if commits.size() == 1 else tr("Apply %d commits") % commits.size()
	elif three_way:
		ok_text = tr("Apply with conflicts")
	_form.begin("Apply patch", ok_text, func(_values: Dictionary) -> void: _apply())
	_form.narrow()
	_form.add_note(_names(_check["sources"]))
	_notes = PackedStringArray()
	_facts = {}
	if mailbox:
		var how: SegmentedControl = SegmentedControl.new()
		how.add_choice("commits", null, tr("As commits"))
		how.add_choice("changes", null, tr("Changes only"))
		how.set_value(_how)
		how.selected.connect(func(_id: String) -> void: _on_field_changed("how"))
		_form.add_control("how", tr("Apply"), how)
		how.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	if as_commits:
		var rows: Array[Dictionary] = []
		for commit: Dictionary in commits:
			rows.append({"icon": &"GitCommit", "text": String(commit["subject"]),
					"facts": [_fact(String(commit["author"]))]})
		_form.add_items(rows, MAX_ROWS)
	var edited: PackedStringArray = _check["edited"] if as_commits else PackedStringArray()
	var files: Array[Dictionary] = []
	for file: Dictionary in _check["files"]:
		var facts: Array[Dictionary] = _file_facts(file, edited)
		var texts: PackedStringArray = PackedStringArray()
		for fact: Dictionary in facts:
			texts.append(String(fact["text"]))
		_facts[String(file["path"])] = texts
		files.append({"icon": FileRowPainter.CODE_ICONS.get(String(file["code"]), &"FileModified"),
				"text": String(file["path"]), "facts": facts,
				"tooltip": tr("From %s") % String(file["old_path"]) if not String(file["old_path"]).is_empty() else "",
				"code": String(file["code"])})
	if files.size() == 1 and not as_commits:
		_form.add_item("file", files[0]["icon"], files[0]["text"], true, true, files[0]["facts"], false,
				files[0]["tooltip"], "", "", files[0]["code"])
	else:
		_form.add_items(files, MAX_ROWS)
	var block: String = _commits_block() if as_commits else ""
	if three_way:
		var conflicted: int = 0
		for file: Dictionary in _check["files"]:
			if bool(file["conflict"]):
				conflicted += 1
		_note(tr("Doesn't apply cleanly: 1 file to resolve") if conflicted == 1
				else tr("Doesn't apply cleanly: %d files to resolve") % conflicted)
	elif not bool(_check["applies"]):
		var error: String = String(_check["error"])
		_note(error if not error.is_empty() else tr("It doesn't fit this working copy"))
	elif not block.is_empty():
		_note(tr(block))
	var applies: bool = bool(_check["applies"])
	_form.validator = func(_values: Dictionary) -> String:
		return block if applies else "Doesn't apply"
	if _form.visible:
		_form.revalidate()
		_form.fit()
	else:
		_form.open()


func _note(text: String) -> void:
	_notes.append(text)
	_form.add_note(text)


## The badges of a file row: its line counts, why it does not fit, that it
## will be conflicted, or (commits) that it has uncommitted edits.
func _file_facts(file: Dictionary, edited: PackedStringArray) -> Array[Dictionary]:
	var facts: Array[Dictionary] = []
	var failure: String = String(file["failure"])
	if String(file["path"]) in edited:
		facts.append(_fact(tr("edited"), &"warning", tr("Uncommitted edits: commit or shelve them first")))
	if bool(file["conflict"]):
		facts.append(_fact(tr("conflict"), &"warning", tr("It applies with conflicts to resolve")))
	elif not failure.is_empty() and bool(_check["three_way"]):
		facts.append(_fact(tr(FAILURES.get(failure, "doesn't fit")), &"",
				tr(FAILURE_TIPS.get(failure, failure))))
	elif not failure.is_empty():
		facts.append(_fact(tr(FAILURES.get(failure, "doesn't fit")), &"warning",
				tr(FAILURE_TIPS.get(failure, failure))))
	var added: int = int(file["added"])
	var removed: int = int(file["removed"])
	if bool(file["binary"]):
		facts.append(_fact(tr("binary")))
	elif added > 0 or removed > 0:
		# A rename or mode change alone says so with its icon.
		facts.append(_fact("+%d −%d" % [added, removed]))
	return facts


## Why the mailbox cannot become commits now, or "".
func _commits_block() -> String:
	match String(_check["commits_block"]):
		"staged":
			return "Commit or shelve your staged changes first"
		"edited":
			return "Commit or shelve your edits to its files first"
	return ""


func _apply() -> void:
	if _check.is_empty():
		return
	var how: String = _how if _check["format"] == "mailbox" else "changes"
	when_clear.call("patch" if how == "changes" else "worktree", PackedStringArray(), _start.bind(how))


func _start(how: String) -> void:
	if _check.is_empty():
		return
	var job: int = session.apply_patch(how)
	var count: int = (_check["commits"] as Array).size()
	var doing: String = "Applying patch" if how == "changes" else ("Applying 1 commit" if count == 1
			else tr("Applying %d commits") % count)
	var done: String = "Applied patch" if how == "changes" else ""
	var undo: Callable = Callable()
	if how == "changes":
		undo = func() -> void: when_clear.call("undo_discard", PackedStringArray(), session.undo_discard)
	# A 3-way apply leaves conflicts (so may `git am`, which stops on them).
	var conflicts: bool = bool(_check["three_way"])
	_check = {}
	if feedback == null:
		changes_requested.emit(conflicts)
		return
	feedback.track(session, job, doing, done, _origin, func(ok: bool) -> void:
		if ok:
			changes_requested.emit(conflicts), undo)


## The patch's files by name: one, or the first and how many more.
func _names(files: PackedStringArray) -> String:
	if files.is_empty():
		return ""
	var first: String = files[0].get_file()
	return first if files.size() == 1 else tr("%s and %d more") % [first, files.size() - 1]


func _toast(title: String, message: String) -> void:
	if feedback != null and feedback.toasts != null:
		feedback.toasts.show_toast(title, message)


static func _fact(text: String, tone: StringName = &"", tip: String = "") -> Dictionary:
	return {"text": text, "tone": tone, "tip": tip}
