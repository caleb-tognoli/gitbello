class_name SshOpenForm
extends Node
## Home → Add → Open on SSH host… (docs/SSH.md): a Host field with the hosts
## of the library, `~/.ssh/config` and known_hosts; a Path field that lists
## the host's folders as you type (repositories marked); Forward my ssh agent
## for the host; and a check row that says what is there. Open lights up
## once the check finds a repository; a subfolder or a linked worktree opens
## its repository. Pasting `user@host:/path` or an `ssh://` URL into either
## field fills both. An unknown host key shows its fingerprint and Trust.

## Open repository `path` (an `ssh://` URL).
signal open_requested(path: String)

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
## The completion list's rows at most.
const MAX_ROWS: int = 8
## Typing pauses this long before the folders are listed or the check runs.
const DEBOUNCE_SEC: float = 0.35

var _form: FormDialog = FORM.instantiate() as FormDialog
var _completion: FilterCompletionList = FilterCompletionList.new()
## Which field the completion list is for ("host", "path" or "").
var _completing: String = ""
var _suggestions: PackedStringArray = PackedStringArray()
## The host's folders for the Path field.
var _folders: HostFolders = HostFolders.new()
var _check_job: int = -1
## The last check's result (`Core.ssh_result`) and the host and path it was for.
var _check: Dictionary = {}
var _checked: Array = ["", ""]
## Whether Forward my ssh agent was changed by hand (else it follows the host).
var _forward_touched: bool = false
## Fields being filled from code: no new check or completion for them.
var _filling: bool = false
var _check_timer: Timer = Timer.new()
## The check row, made with each form (`begin` frees the last).
var _status: SshCheckRow = null


func _ready() -> void:
	add_child(_form)
	_form.add_child(_completion)
	_completion.picked.connect(_on_picked)
	_form.field_changed.connect(_on_field_changed)
	_form.visibility_changed.connect(func() -> void:
		if not _form.visible:
			_completion.hide())
	add_child(_folders)
	_folders.listed.connect(func() -> void: _complete(_completing))
	_check_timer.one_shot = true
	_check_timer.wait_time = DEBOUNCE_SEC
	add_child(_check_timer)
	_check_timer.timeout.connect(_run_check)
	Core.repository_job_finished.connect(_on_job_finished)


func form() -> FormDialog:
	return _form


## The completion list under the Host or Path field (tests).
func completion() -> FilterCompletionList:
	return _completion


## The check row's text and whether Trust shows (tests and visual scripts).
func status_text() -> String:
	return _status.text() if _status != null else ""


func trust_button() -> Button:
	return _status.trust_button()


## Opens the form with `host` and `path` filled in (both may be empty).
func open(host: String = "", path: String = "") -> void:
	_check = {}
	_checked = ["", ""]
	_forward_touched = false
	_suggestions = Core.ssh_suggestions()
	_folders.clear()
	_form.begin("Open on SSH host", "Open", _submit)
	_form.hide_on_submit = true
	_form.wide()
	var host_line: LineEdit = _form.add_line("host", "Host", host, false, "user@host")
	host_line.gui_input.connect(_on_field_input.bind("host"))
	host_line.focus_entered.connect(func() -> void: _complete("host"))
	host_line.focus_exited.connect(_completion.hide)
	var path_line: LineEdit = _form.add_line("path", "Path", path, false, "/home/user/repository")
	path_line.gui_input.connect(_on_field_input.bind("path"))
	path_line.focus_entered.connect(func() -> void:
		_complete("path")
		_ask_folders())
	path_line.focus_exited.connect(_completion.hide)
	_form.add_check("forward", "Forward my ssh agent", Core.forward_agent(host) if not host.is_empty() else false)
	(_form.field("forward") as CheckBox).toggled.connect(func(_on: bool) -> void: _forward_touched = true)
	_status = SshCheckRow.new()
	_status.trusted.connect(func() -> void:
		_checked = ["", ""]
		_run_check())
	_form.add_control("status", "", _status)
	_form.validator = _validate
	_form.set_ok_icon(Actions.icon(&"repo.open_ssh"))
	_show_status()
	_form.open()
	if not host.is_empty() and not path.is_empty():
		_check_timer.start()


## Types `text` into field `key` as the user would (tests and visual scripts).
func type_into(key: String, text: String) -> void:
	var line: LineEdit = _form.field(key) as LineEdit
	line.grab_focus()
	line.text = text
	line.caret_column = text.length()
	line.text_changed.emit(text)


## Runs the check now instead of after the pause (tests and visual scripts).
func check_now() -> void:
	_check_timer.stop()
	_run_check()


## Lists the folders now instead of after the pause (tests and visual scripts).
func list_now() -> void:
	_folders.ask_now()


func _ask_folders() -> void:
	var values: Dictionary = _form.values()
	_folders.ask(String(values["host"]), String(values["path"]))


func _on_field_changed(key: String) -> void:
	if _filling or key not in ["host", "path"]:
		return
	var values: Dictionary = _form.values()
	var split: PackedStringArray = Core.ssh_split_paste(String(values[key]))
	if split.size() == 2:
		_fill(split[0], split[1])
		values = _form.values()
	if key == "host" and not _forward_touched:
		var host: String = String(values["host"])
		(_form.field("forward") as CheckBox).set_pressed_no_signal(not host.is_empty() and Core.forward_agent(host))
	_complete(key if split.size() != 2 else "")
	if key == "path" or split.size() == 2:
		_ask_folders()
	_check_timer.start()
	_show_status()


## Fills both fields (a pasted location).
func _fill(host: String, path: String) -> void:
	_filling = true
	var host_line: LineEdit = _form.field("host") as LineEdit
	var path_line: LineEdit = _form.field("path") as LineEdit
	host_line.text = host
	path_line.text = path
	path_line.caret_column = path.length()
	path_line.grab_focus()
	_filling = false


func _on_field_input(event: InputEvent, key: String) -> void:
	var press: InputEventKey = event as InputEventKey
	if press != null and press.pressed and _completing == key and _completion.handle_key(press):
		(_form.field(key) as LineEdit).accept_event()


## Shows the completion list for field `key` ("" hides it).
func _complete(key: String) -> void:
	_completing = key
	var line: LineEdit = _form.field(key) as LineEdit if not key.is_empty() else null
	if line == null or not line.has_focus():
		_completion.hide()
		return
	var found: Array[Dictionary] = []
	var typed: String = line.text.strip_edges()
	if key == "host":
		for host: String in _suggestions:
			if host != typed and host.containsn(typed):
				found.append({"token": host, "key": "", "value": "", "text": host, "icon": &"Server"})
	else:
		found = _folders.rows(String(_form.values()["host"]), typed)
	_completion.show_for(line, found.slice(0, MAX_ROWS), typed)
	_fit_list()


## Grows the form to hold the completion list under its field: the list
## draws inside the form's window.
func _fit_list() -> void:
	if not _completion.visible or not _form.visible:
		return
	var bottom: int = ceili(_completion.get_global_rect().end.y) + _form.get_theme_constant(&"separation", FormDialog.THEME_TYPE)
	if bottom > _form.size.y:
		_form.size.y = bottom


func _on_picked(entry: Dictionary) -> void:
	var key: String = _completing
	if entry.is_empty() or key.is_empty():
		return
	var line: LineEdit = _form.field(key) as LineEdit
	line.text = String(entry["token"])
	line.caret_column = line.text.length()
	line.text_changed.emit(line.text)
	if key == "host":
		(_form.field("path") as LineEdit).grab_focus()


func _run_check() -> void:
	var values: Dictionary = _form.values()
	var host: String = String(values.get("host", ""))
	var path: String = String(values.get("path", ""))
	if host.is_empty() or path.is_empty() or not _form.visible:
		return
	if _checked == [host, path] and (_check_job >= 0 or not _check.is_empty()):
		return
	_check = {}
	_checked = [host, path]
	_check_job = Core.check_ssh(host, path)
	_show_status()
	_form.revalidate()


func _on_job_finished(job: int, _path: String, _label: String, _ok: bool, _error: Dictionary) -> void:
	if job == _check_job:
		_check_job = -1
		var result: Dictionary = Core.ssh_result(job)
		# A check for what the fields said before is stale.
		var values: Dictionary = _form.values()
		if _checked == [String(values.get("host", "")), String(values.get("path", ""))]:
			_check = result
		_show_status()
		_form.revalidate()


func _validate(values: Dictionary) -> String:
	if String(values.get("host", "")).is_empty():
		return "Enter a host"
	if String(values.get("path", "")).is_empty():
		return "Enter a path"
	if _check_job >= 0 or _checked != [String(values["host"]), String(values["path"])] or _check.is_empty():
		return "Checking the repository…"
	if not (_check.get("connect", {}) as Dictionary).is_empty():
		return HostChip.error_text(_check["connect"])
	if bool(_check.get("not_found", false)):
		return "Folder not found"
	if String(_check.get("root", "")).is_empty():
		return "Not a repository"
	return ""


## The check row: checking, what was found, or why it can't open.
func _show_status() -> void:
	if _status == null:
		return
	var values: Dictionary = _form.values()
	var host: String = String(values.get("host", ""))
	var error: Dictionary = _check.get("connect", {})
	if _check_job >= 0:
		_status.show_busy(host)
	elif host.is_empty() or String(values.get("path", "")).is_empty() or _check.is_empty():
		_status.show_nothing()
	elif not error.is_empty():
		_status.show_error(error)
	elif bool(_check.get("not_found", false)):
		_status.show_bad(tr("Folder not found"))
	elif String(_check.get("root", "")).is_empty():
		_status.show_bad(tr("Not a repository"), String((_check.get("error", {}) as Dictionary).get("message", "")))
	else:
		var branch: String = String(_check.get("branch", ""))
		var text: String = tr("Repository") + " · " + (branch if not branch.is_empty() else tr("detached"))
		var root: Dictionary = Core.ssh_location(String(_check["root"]))
		if not root.is_empty() and String(root["path"]) != String(Core.ssh_location(String(_check["location"])).get("path", "")):
			text += " · " + String(root["path"])
		_status.show_good(text)
	_form.set_field_visible("status", not _status.is_empty())
	if _form.visible:
		_form.fit()
		_fit_list()


func _submit(values: Dictionary) -> void:
	var host: String = String(values["host"])
	if bool(values["forward"]) != Core.forward_agent(host):
		Core.set_forward_agent(host, bool(values["forward"]))
	open_requested.emit(String(_check["root"]))
