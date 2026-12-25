class_name UnsavedEdits
extends Node
## Unsaved typing of a worktree's files (docs/DIFF_VIEW.md Unsaved edits):
## saving it, and the one question asked before something would lose it.
## Moving between files, views, worktrees and tabs asks nothing.
## - `clear`: before an operation that can rewrite files, asks about the
##   unsaved ones it reaches (`RepoSession.unsaved_in_reach`): Save, Discard
##   or Cancel, or for several Save all, Discard all or Cancel. Settings →
##   General → Save edits without asking doesn't skip it.
## - `leave`: the same question before worktrees close (a repository tab, a
##   worktree moved or deleted, quitting), with every unsaved file in them.
## - `leave_files`: the same question before file tabs or the Files view
##   close, about the unsaved files among theirs.
## - `before_action`: before lines are ticked, committed, shelved or
##   discarded, or a conflict choice, asks Save and proceed or Cancel about
##   the files it takes; with that setting on it saves first without a word.
## - `save`, `save_all`: Ctrl+S and Ctrl+Shift+S.
## Files a save leaves (changed on disk, or not writable) are asked about in
## a second question: Overwrite (Try again), Discard or Cancel. `proceed`
## runs only once nothing it asked about is unsaved; Cancel runs `cancelled`,
## if any, and leaves everything as it is.

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
## Sessions that can hold unsaved edits, to find the one a row names.
const GROUP: StringName = &"unsaved_edits_sessions"
## Every node of this kind (`any_asking`).
const ASKERS: StringName = &"unsaved_edits"
## The key in a save's errors of a job that wrote nothing: its error has a
## toast of its own (`Core.git_error`).
const FAILED: String = ""
## File names a toast's second line lists.
const MAX_NAMES: int = 3

## Shows what a save left and what a refused operation waits for; may be null.
var feedback: Feedback = null
var session: RepoSession = null

var _dialog: FormDialog = null
## What the question open, or the save its answer runs, is about: `{query,
## proceed, cancelled, origin, before, settle}`, `query` giving the unsaved
## files it still waits for (`[{repo, path, changed_on_disk}]`); {} when none.
## `settle`: `proceed` reads the status, so it waits for the saved files'.
var _asked: Dictionary = {}
## Files whose typing was refused for lack of room, said once each.
var _refused: Dictionary[String, bool] = {}
## Restore anyway's running jobs: `[undo job, files]`.
var _restoring: Dictionary[int, Array] = {}


func _ready() -> void:
	add_to_group(ASKERS)
	_dialog = FORM.instantiate() as FormDialog
	_dialog.canceled.connect(_cancel)
	add_child(_dialog)


func set_session(value: RepoSession) -> void:
	if session != null and session.files_left.is_connected(_on_files_left):
		session.files_left.disconnect(_on_files_left)
		session.discard_left.disconnect(_on_discard_left)
		session.job_finished.disconnect(_on_job_finished)
		session.unsaved_in_the_way.disconnect(_on_refused)
	session = value
	_asked = {}
	_refused.clear()
	_restoring.clear()
	if session != null:
		session.add_to_group(GROUP)
		session.files_left.connect(_on_files_left)
		session.discard_left.connect(_on_discard_left)
		session.job_finished.connect(_on_job_finished)
		session.unsaved_in_the_way.connect(_on_refused)


# --- What is unsaved ------------------------------------------------------------

## Whether `file` (worktree-relative) has edits not saved yet.
func is_unsaved(file: String) -> bool:
	return not file.is_empty() and paths().has(file)


## The worktree's files with unsaved edits.
func paths() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if session != null:
		for file: Dictionary in session.unsaved_files():
			out.append(String(file["path"]))
	return out


func has_any() -> bool:
	return session != null and not session.unsaved_files().is_empty()


## Whether an action on `files` has to wait for unsaved edits to be saved.
func blocks(files: PackedStringArray) -> bool:
	return not _own_rows(files).is_empty()


# --- Asking ---------------------------------------------------------------------

## Runs `proceed` now when no unsaved file is in the way of an operation
## reaching `reach` (`RepoSession.unsaved_in_reach`, with its `names`), else
## once the question is answered.
func clear(reach: String, names: PackedStringArray, proceed: Callable, cancelled: Callable = Callable()) -> void:
	_ask_about(func() -> Array[Dictionary]:
		return session.unsaved_in_reach(reach, names) if session != null else _none(), proceed, cancelled, false, true)


## Runs `proceed` now when none of `sessions` has unsaved files, else once
## the question about all of them is answered.
func leave(sessions: Array[RepoSession], proceed: Callable, cancelled: Callable = Callable()) -> void:
	_ask_about(func() -> Array[Dictionary]:
		var rows: Array[Dictionary] = []
		for one: Variant in sessions:
			if is_instance_valid(one):
				rows.append_array(_rows_of(one as RepoSession))
		return rows, proceed, cancelled)


## Runs `proceed` now when none of `files` has unsaved edits, else once the
## question about those that do is answered.
func leave_files(files: PackedStringArray, proceed: Callable, cancelled: Callable = Callable()) -> void:
	_ask_about(func() -> Array[Dictionary]: return _own_rows(files), proceed, cancelled)


## Runs `proceed` now, or once the unsaved files among `files` are saved:
## after Save and proceed, or straight away with Save edits without asking on.
func before_action(proceed: Callable, files: PackedStringArray) -> void:
	_ask_about(func() -> Array[Dictionary]: return _own_rows(files), proceed, Callable(), true, true)


## Whether a question is open or its answer's save is running.
func is_asking() -> bool:
	return not _asked.is_empty()


## Whether any worktree's question is open or its answer's save is running:
## what a launch asks for waits.
static func any_asking(tree: SceneTree) -> bool:
	for node: Node in tree.get_nodes_in_group(ASKERS):
		if (node as UnsavedEdits).is_asking():
			return true
	return false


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


func _ask_about(query: Callable, proceed: Callable, cancelled: Callable, before: bool = false,
		settle: bool = false) -> void:
	var rows: Array[Dictionary] = query.call()
	if rows.is_empty():
		proceed.call()
		return
	if is_asking():
		# One question at a time: the first one stays.
		if cancelled.is_valid():
			cancelled.call()
		return
	_asked = {"query": query, "proceed": proceed, "cancelled": cancelled, "origin": Actions.origin(),
		"before": before, "settle": settle}
	if before and bool(Core.settings().get("save_without_asking", false)):
		_save_asked(rows, false)
	else:
		_ask(rows)


func _ask(rows: Array[Dictionary]) -> void:
	var several: bool = rows.size() > 1
	var before: bool = bool(_asked["before"])
	_dialog.begin("Unsaved edits", "Save and proceed" if before else "Save all" if several else "Save",
			func(_values: Dictionary) -> void: _save_asked(rows, false))
	_dialog.narrow()
	_dialog.set_ok_icon(AppTheme.icon(&"Save"))
	_list(rows, {})
	if not before:
		_dialog.set_alternative("Discard all" if several else "Discard", _discard_asked.bind(rows), true)
	_dialog.open()


## The question about files a save left: `errors` says why for those that
## can't be written; the others changed on disk.
func _ask_left(rows: Array[Dictionary], errors: Dictionary[String, String]) -> void:
	var on_disk: bool = false
	var first_error: String = ""
	for row: Dictionary in rows:
		var error: String = errors.get(_key(row), "")
		on_disk = on_disk or error.is_empty()
		if first_error.is_empty():
			first_error = error
	_dialog.begin("Changed on disk" if on_disk else "Not saved", "Overwrite" if on_disk else "Try again",
			func(_values: Dictionary) -> void: _save_asked(rows, on_disk))
	_dialog.narrow()
	_dialog.set_ok_icon(AppTheme.icon(&"Save" if on_disk else &"Reload"))
	_list(rows, errors)
	if on_disk:
		_dialog.make_destructive()
		_dialog.add_note("Your edits replace what changed on disk.")
	if not first_error.is_empty():
		_dialog.add_note(first_error)
	if not bool(_asked["before"]):
		_dialog.set_alternative("Discard all" if rows.size() > 1 else "Discard", _discard_asked.bind(rows), true)
	_dialog.open()


## The question's files: one as its subject; several as a list, under a
## heading per worktree when they are in more than one.
func _list(rows: Array[Dictionary], errors: Dictionary[String, String]) -> void:
	var facts_of: Callable = func(row: Dictionary) -> Array:
		var error: String = errors.get(_key(row), "")
		if not error.is_empty():
			return [{"text": tr("Not saved"), "tone": &"error", "tip": error}]
		if bool(row["changed_on_disk"]):
			return [{"text": tr("Changed on disk"), "tone": &"warning"}]
		return []
	if rows.size() == 1:
		var file: String = String(rows[0]["path"])
		var code: String = _code(rows[0])
		_dialog.add_subject(_icon(code), file.get_file(), facts_of.call(rows[0]), "", "", file, code)
		return
	var repos: Dictionary[String, bool] = {}
	for row: Dictionary in rows:
		repos[String(row["repo"])] = true
	var items: Array[Dictionary] = []
	var shown: String = ""
	for row: Dictionary in rows:
		var repo: String = String(row["repo"])
		if repos.size() > 1 and repo != shown:
			shown = repo
			items.append(_heading(_session_of(repo)))
		var code: String = _code(row)
		items.append({"icon": _icon(code), "text": String(row["path"]), "facts": facts_of.call(row),
			"code": code, "plain": true})
	_dialog.add_items(items)


## A worktree's heading: its repository, then its chip's name.
static func _heading(of: RepoSession) -> Dictionary:
	if of == null:
		return {"heading": ""}
	var main: String = of.main_worktree()
	var repo: String = main if not main.is_empty() else of.repo_path()
	var shown: String = of.current_branch()
	for wt: Dictionary in of.worktrees():
		if bool(wt["is_current"]):
			shown = WorktreeChip.text_of(wt)
	return {"heading": repo.replace("\\", "/").trim_suffix("/").get_file(), "detail": shown}


## The change code of a row's file, for its icon: a file only typed in counts
## as modified.
func _code(row: Dictionary) -> String:
	var of: RepoSession = _session_of(String(row["repo"]))
	if of != null:
		for file: Dictionary in of.change_codes(PackedStringArray([String(row["path"])])):
			if FileRowPainter.CODE_ICONS.has(String(file["code"])):
				return String(file["code"])
	return "M"


static func _icon(code: String) -> StringName:
	return FileRowPainter.CODE_ICONS.get(code, &"FileModified")


func _save_asked(rows: Array[Dictionary], force: bool) -> void:
	var asked: Dictionary = _asked
	var errors: Dictionary[String, String] = await _write(rows, force)
	if bool(asked["settle"]):
		for of: RepoSession in _by_session(rows):
			while is_instance_valid(of) and is_inside_tree() and of.status_refreshing():
				await get_tree().process_frame
	# The session changed meanwhile.
	if _asked.is_empty() or not is_same(asked, _asked):
		return
	_go_on(errors)


func _discard_asked(rows: Array[Dictionary]) -> void:
	if _asked.is_empty():
		return
	for of: RepoSession in _by_session(rows):
		of.discard_drafts(_by_session(rows)[of])
	_go_on({})


## After an answer: on with what waited, or a question about what is left.
func _go_on(errors: Dictionary[String, String]) -> void:
	var rows: Array[Dictionary] = (_asked["query"] as Callable).call()
	if rows.is_empty():
		var asked: Dictionary = _asked
		_asked = {}
		Actions.run_from(asked["origin"], asked["proceed"])
		return
	var left: Array[Dictionary] = []
	for row: Dictionary in rows:
		if errors.has(_key(row)) or bool(row["changed_on_disk"]):
			left.append(row)
	if left.is_empty():
		# Typed in since.
		_ask(rows)
	else:
		_ask_left(left, errors)


func _cancel() -> void:
	var cancelled: Callable = _asked.get("cancelled", Callable())
	_asked = {}
	if cancelled.is_valid():
		cancelled.call()


# --- Saving ---------------------------------------------------------------------

## Saves `file` (Ctrl+S). One changed on disk since asks before it is
## overwritten.
func save(file: String) -> void:
	if is_asking():
		return
	var rows: Array[Dictionary] = _own_rows(PackedStringArray([file]))
	if rows.is_empty():
		return
	if bool(rows[0]["changed_on_disk"]):
		_overwrite(PackedStringArray([file]))
		return
	_show_left(rows, await _write(rows, false))


## Saves every unsaved file of the worktree, as one step of Edit → Undo
## (Ctrl+Shift+S): quiet unless some are left.
func save_all() -> void:
	if is_asking():
		return
	var rows: Array[Dictionary] = _own_rows(paths())
	_show_left(rows, await _write(rows, false))


## Asks before saving `files` over what changed on disk.
func _overwrite(files: PackedStringArray) -> void:
	var rows: Array[Dictionary] = _own_rows(files)
	if rows.is_empty() or is_asking():
		return
	_asked = {"query": func() -> Array[Dictionary]: return _own_rows(files), "proceed": func() -> void: pass,
		"cancelled": Callable(), "origin": null, "before": true, "settle": false}
	_ask_left(rows, {})


## The toast about what a save of `rows` left, with Overwrite… or Try again.
func _show_left(rows: Array[Dictionary], errors: Dictionary[String, String]) -> void:
	var left: PackedStringArray = PackedStringArray()
	var on_disk: PackedStringArray = PackedStringArray()
	var notes: PackedStringArray = PackedStringArray()
	for row: Dictionary in rows:
		var file: String = String(row["path"])
		var now: Array[Dictionary] = _own_rows(PackedStringArray([file]))
		var error: String = errors.get(_key(row), "")
		if now.is_empty() or (error.is_empty() and not bool(now[0]["changed_on_disk"])):
			continue
		left.append(file)
		if error.is_empty():
			on_disk.append(file)
		notes.append("%s: %s" % [file.get_file(), tr("changed on disk") if error.is_empty() else error])
	if left.is_empty() or errors.has(FAILED) or feedback == null or feedback.toasts == null:
		return
	var saved: int = rows.size() - left.size()
	var title: String = tr("Not saved") if saved == 0 \
			else (tr("Saved 1 file, %d left") % left.size() if saved == 1 \
			else tr("Saved %d files, %d left") % [saved, left.size()])
	var fix: Dictionary = {"label": "Overwrite…", "run": _overwrite.bind(on_disk)} if not on_disk.is_empty() \
			else {"label": "Try again", "run": save_all}
	feedback.toasts.show_toast(title, _joined(notes), "", [fix] as Array[Dictionary])


## Writes `rows`' files, those of one worktree together, and waits for it.
## Returns why each that couldn't be written wasn't (by `_key`; `FAILED` too
## when nothing was).
func _write(rows: Array[Dictionary], force: bool) -> Dictionary[String, String]:
	var errors: Dictionary[String, String] = {}
	var running: Dictionary[int, RepoSession] = {}
	var ends: Array[Callable] = []
	var by_session: Dictionary[RepoSession, PackedStringArray] = _by_session(rows)
	for of: RepoSession in by_session:
		var files: PackedStringArray = by_session[of]
		var on_left: Callable = func(undone: bool, _written: int, left: Array[Dictionary]) -> void:
			for file: Dictionary in left:
				var error: Dictionary = file["error"]
				if not undone and not error.is_empty():
					errors[_key({"repo": of.repo_path(), "path": file["path"]})] = tr(String(error.get("message", "")))
		var on_finished: Callable = func(ended: int, _label: String, ok: bool, error: Dictionary) -> void:
			if running.erase(ended) and not ok:
				errors[FAILED] = String(error.get("message", ""))
				for file: String in files:
					errors[_key({"repo": of.repo_path(), "path": file})] = tr(String(error.get("message", "")))
		var on_cancelled: Callable = func(ended: int, _label: String) -> void: running.erase(ended)
		of.files_left.connect(on_left)
		of.job_finished.connect(on_finished)
		of.job_cancelled.connect(on_cancelled)
		ends.append(func() -> void:
			if is_instance_valid(of):
				of.files_left.disconnect(on_left)
				of.job_finished.disconnect(on_finished)
				of.job_cancelled.disconnect(on_cancelled))
		var job: int = of.save_drafts(files, force)
		if job >= 0:
			running[job] = of
	while not running.is_empty() and is_inside_tree():
		await get_tree().process_frame
		for waited: int in running.keys():
			if not is_instance_valid(running[waited]):
				running.erase(waited)
	# What was left without a job comes with the next events.
	if is_inside_tree():
		await get_tree().process_frame
		await get_tree().process_frame
	for end: Callable in ends:
		end.call()
	return errors


# --- What the core says ---------------------------------------------------------

## Undoing a save left files that changed since, or all of them. (What a save
## itself leaves is said by who asked for it.)
func _on_files_left(undone: bool, written: int, files: Array[Dictionary]) -> void:
	if not undone or files.is_empty() or feedback == null or feedback.toasts == null:
		return
	var notes: PackedStringArray = PackedStringArray()
	for file: Dictionary in files:
		var error: Dictionary = file["error"]
		notes.append("%s: %s" % [String(file["path"]).get_file(),
			tr("changed since") if error.is_empty() else tr(String(error.get("message", "")))])
	feedback.toasts.show_toast(tr("Save not undone") if written == 0 \
			else tr("Undid the save, 1 file left") if files.size() == 1 \
			else tr("Undid the save, %d files left") % files.size(), _joined(notes))


## Undo `job` of a discard (a patch, a restored version) left files whose
## later edits clash with their old lines. Restore anyway writes them; Edit →
## Undo then brings the later edits back.
func _on_discard_left(job: int, _written: int, files: PackedStringArray) -> void:
	if files.is_empty() or feedback == null or feedback.toasts == null:
		return
	var notes: PackedStringArray = PackedStringArray()
	for file: String in files:
		notes.append("%s: %s" % [file.get_file(), tr("changed since")])
	feedback.toasts.show_toast(tr("Not undone in 1 file") if files.size() == 1 \
			else tr("Not undone in %d files") % files.size(), _joined(notes), "",
			[{"label": "Restore anyway", "run": _restore_left.bind(session, job, files)}] as Array[Dictionary])


## Writes the files undo `job` left, after the question about their unsaved
## edits. Cancelled or failed, the toast comes back with its button.
func _restore_left(of: RepoSession, job: int, files: PackedStringArray) -> void:
	if of == null or of != session:
		return
	clear("files", files, func() -> void:
		var restore: int = of.restore_left(job)
		if restore >= 0:
			_restoring[restore] = [job, files], _on_discard_left.bind(job, 0, files))


func _on_job_finished(job: int, _label: String, ok: bool, _error: Dictionary) -> void:
	if not _restoring.has(job):
		return
	var asked: Array = _restoring[job]
	_restoring.erase(job)
	if not ok:
		_on_discard_left(int(asked[0]), 0, asked[1] as PackedStringArray)


## An operation was refused: something was typed in its files after it
## asked, or it had not asked. Nothing started.
func _on_refused(files: Array[Dictionary]) -> void:
	if feedback == null or feedback.toasts == null:
		return
	var names: PackedStringArray = PackedStringArray()
	for file: Dictionary in files:
		names.append(String(file["path"]).get_file())
	feedback.toasts.show_toast(tr("Save your edits first"), _joined(names, ", "))


## Says once per file that it takes no typing while unsaved edits fill the
## room there is (`status`: the shown file's `draft_status`).
func note_refused(status: Dictionary) -> void:
	var file: String = String(status.get("path", ""))
	if String(status.get("error", "")) != "Save some files first: unsaved edits fill 256 MB":
		_refused.erase(file)
		return
	if _refused.has(file) or feedback == null or feedback.toasts == null:
		return
	_refused[file] = true
	feedback.toasts.show_toast(tr("Unsaved edits fill 256 MB"), "", "",
			[{"label": "Save all", "run": save_all}] as Array[Dictionary])


# --- Internals ------------------------------------------------------------------

## The first `MAX_NAMES` of `parts`, then how many more.
static func _joined(parts: PackedStringArray, by: String = "\n") -> String:
	var out: String = by.join(parts.slice(0, MAX_NAMES))
	if parts.size() > MAX_NAMES:
		out += by + String(TranslationServer.translate("+%d more")) % (parts.size() - MAX_NAMES)
	return out


static func _none() -> Array[Dictionary]:
	return [] as Array[Dictionary]


static func _key(row: Dictionary) -> String:
	return "%s\n%s" % [String(row["repo"]), String(row["path"])]


static func _rows_of(of: RepoSession) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for file: Dictionary in of.unsaved_files():
		out.append({"repo": of.repo_path(), "path": String(file["path"]),
			"changed_on_disk": bool(file["changed_on_disk"])})
	return out


## This worktree's unsaved files among `files`.
func _own_rows(files: PackedStringArray) -> Array[Dictionary]:
	if session == null:
		return _none()
	return _rows_of(session).filter(func(row: Dictionary) -> bool: return files.has(String(row["path"])))


func _session_of(repo: String) -> RepoSession:
	if session != null and session.repo_path() == repo:
		return session
	for node: Node in get_tree().get_nodes_in_group(GROUP):
		if (node as RepoSession).repo_path() == repo:
			return node as RepoSession
	return null


func _by_session(rows: Array[Dictionary]) -> Dictionary[RepoSession, PackedStringArray]:
	var out: Dictionary[RepoSession, PackedStringArray] = {}
	for row: Dictionary in rows:
		var of: RepoSession = _session_of(String(row["repo"]))
		if of != null:
			var files: PackedStringArray = out.get(of, PackedStringArray())
			files.append(String(row["path"]))
			out[of] = files
	return out
