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
## Folders listed for `_folders_dir` on `_folders_host`: `[{name, repo}…]`.
var _folders: Array = []
var _folders_host: String = ""
var _folders_dir: String = ""
var _folders_job: int = -1
## The host and folder `_folders_job` lists, as the fields said.
var _folders_asked: Array = ["", ""]
var _check_job: int = -1
var _trust_job: int = -1
## The last check's result (`Core.ssh_result`) and the host and path it was for.
var _check: Dictionary = {}
var _checked: Array = ["", ""]
## Whether Forward my ssh agent was changed by hand (else it follows the host).
var _forward_touched: bool = false
## Fields being filled from code: no new check or completion for them.
var _filling: bool = false
var _list_timer: Timer = Timer.new()
var _check_timer: Timer = Timer.new()
## The check row's parts, made with each form (`begin` frees the last).
var _status_icon: TextureRect = null
var _status_spinner: LoadingSpinner = null
var _status_text: Label = null
var _trust: Button = null


func _ready() -> void:
	add_child(_form)
	_form.add_child(_completion)
	_completion.picked.connect(_on_picked)
	_form.field_changed.connect(_on_field_changed)
	_form.visibility_changed.connect(func() -> void:
		if not _form.visible:
			_completion.hide())
	for timer: Timer in [_list_timer, _check_timer]:
		timer.one_shot = true
		timer.wait_time = DEBOUNCE_SEC
		add_child(timer)
	_list_timer.timeout.connect(_list_folders)
	_check_timer.timeout.connect(_run_check)
	Core.repository_job_finished.connect(_on_job_finished)


func form() -> FormDialog:
	return _form


## The completion list under the Host or Path field (tests).
func completion() -> FilterCompletionList:
	return _completion


## The check row's text and whether Trust shows (tests and visual scripts).
func status_text() -> String:
	return _status_text.text if _status_text != null else ""


func trust_button() -> Button:
	return _trust


## Opens the form with `host` and `path` filled in (both may be empty).
func open(host: String = "", path: String = "") -> void:
	_check = {}
	_checked = ["", ""]
	_forward_touched = false
	_suggestions = Core.ssh_suggestions()
	_folders = []
	_folders_host = ""
	_folders_dir = ""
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
		_list_timer.start())
	path_line.focus_exited.connect(_completion.hide)
	_form.add_check("forward", "Forward my ssh agent", Core.forward_agent(host) if not host.is_empty() else false)
	(_form.field("forward") as CheckBox).toggled.connect(func(_on: bool) -> void: _forward_touched = true)
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"WarningRow"
	_status_icon = TextureRect.new()
	_status_spinner = LoadingSpinner.new()
	_status_text = Label.new()
	_trust = Button.new()
	_trust.theme_type_variation = &"ToolbarButton"
	_trust.focus_mode = Control.FOCUS_NONE
	_trust.pressed.connect(_on_trust)
	for control: Control in [_status_icon, _status_spinner, _status_text, _trust]:
		row.add_child(control)
	_status_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_status_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_status_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var side: float = float(_form.get_theme_constant(&"icon_size", &"Home"))
	_status_icon.custom_minimum_size = Vector2(side, side)
	_status_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_status_text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_status_text.mouse_filter = Control.MOUSE_FILTER_PASS
	_form.add_control("status", "", row)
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
	_list_timer.stop()
	_list_folders()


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
		_list_timer.start()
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
		var host: String = String(_form.values()["host"])
		var split: Array = _split_dir(typed)
		if host == _folders_host and String(split[0]) == _folders_dir:
			for folder: Dictionary in _folders:
				var folder_name: String = String(folder["name"])
				if folder_name.begins_with(".") and not String(split[1]).begins_with("."):
					continue
				if not String(split[1]).is_empty() and not folder_name.containsn(String(split[1])):
					continue
				found.append({"token": _join(String(split[0]), folder_name) + "/", "key": "", "value": "",
					"text": folder_name, "icon": &"GitBranch" if bool(folder["repo"]) else &"Folder",
					"detail": tr("Repository") if bool(folder["repo"]) else ""})
	_completion.show_for(line, found.slice(0, MAX_ROWS))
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


## `typed` as the folder to list and the name being typed in it:
## `/srv/gi` → `["/srv", "gi"]`, `~/` → `["~", ""]`, `` → `["~", ""]`.
static func _split_dir(typed: String) -> Array:
	if typed.is_empty():
		return ["~", ""]
	var slash: int = typed.rfind("/")
	if slash < 0:
		return ["~", typed] if typed != "~" else ["~", ""]
	var dir: String = typed.substr(0, slash)
	if dir.is_empty():
		dir = "/"
	return [dir, typed.substr(slash + 1)]


static func _join(dir: String, folder_name: String) -> String:
	return dir + folder_name if dir.ends_with("/") else dir + "/" + folder_name


func _list_folders() -> void:
	var host: String = String(_form.values().get("host", ""))
	if host.is_empty() or not _form.visible:
		return
	var dir: String = String(_split_dir(String(_form.values()["path"]))[0])
	if host == _folders_host and dir == _folders_dir:
		_complete(_completing)
		return
	_folders_asked = [host, dir]
	_folders_job = Core.ssh_folders(host, dir)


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


func _on_trust() -> void:
	var error: Dictionary = _check.get("connect", {})
	_trust_job = Core.trust_ssh_host(String(error.get("host", _checked[0])), String(error.get("fingerprint", "")))
	_trust.disabled = true


func _on_job_finished(job: int, _path: String, _label: String, _ok: bool, _error: Dictionary) -> void:
	if job == _folders_job:
		_folders_job = -1
		var result: Dictionary = Core.ssh_result(job)
		if String(result.get("kind", "")) == "folders":
			_folders = result["folders"]
			_folders_host = String(_folders_asked[0])
			_folders_dir = String(_folders_asked[1])
			_complete(_completing)
	elif job == _check_job:
		_check_job = -1
		var result: Dictionary = Core.ssh_result(job)
		# A check for what the fields said before is stale.
		var values: Dictionary = _form.values()
		if _checked == [String(values.get("host", "")), String(values.get("path", ""))]:
			_check = result
		_show_status()
		_form.revalidate()
	elif job == _trust_job:
		_trust_job = -1
		if is_instance_valid(_trust):
			_trust.disabled = false
		_checked = ["", ""]
		_run_check()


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
	if _status_text == null:
		return
	var values: Dictionary = _form.values()
	var host: String = String(values.get("host", ""))
	var path: String = String(values.get("path", ""))
	var busy: bool = _check_job >= 0
	var icon: StringName = &""
	var text: String = ""
	var tone: StringName = &"DimLabel"
	var tip: String = ""
	var error: Dictionary = _check.get("connect", {})
	_trust.visible = false
	if busy:
		text = tr("Checking %s…") % host
	elif host.is_empty() or path.is_empty() or _check.is_empty():
		text = ""
	elif not error.is_empty():
		icon = &"StatusWarning"
		tone = &"ErrorLabel"
		text = HostChip.error_text(error)
		tip = HostChip.error_tooltip(error)
		if String(error.get("class", "")) == "unknown_host_key":
			text = "%s · %s\n%s" % [text, String(error.get("key_type", "")), String(error.get("fingerprint", ""))]
			_trust.visible = true
			_trust.text = tr("Trust")
	elif bool(_check.get("not_found", false)):
		icon = &"StatusWarning"
		tone = &"ErrorLabel"
		text = tr("Folder not found")
	elif String(_check.get("root", "")).is_empty():
		icon = &"StatusWarning"
		tone = &"ErrorLabel"
		text = tr("Not a repository")
		tip = String((_check.get("error", {}) as Dictionary).get("message", ""))
	else:
		icon = &"StatusSuccess"
		tone = &"AccentLabel"
		var branch: String = String(_check.get("branch", ""))
		text = tr("Repository") + " · " + (branch if not branch.is_empty() else tr("detached"))
		var root: Dictionary = Core.ssh_location(String(_check["root"]))
		if not root.is_empty() and String(root["path"]) != String(Core.ssh_location(String(_check["location"])).get("path", "")):
			text += " · " + String(root["path"])
	_status_spinner.visible = busy
	_status_icon.visible = icon != &""
	_status_icon.texture = AppTheme.icon(icon) if icon != &"" else null
	_status_text.text = text
	_status_text.theme_type_variation = tone
	_status_text.tooltip_text = tip
	_form.set_field_visible("status", busy or not text.is_empty())
	if _form.visible:
		_form.fit()
		_fit_list()


func _submit(values: Dictionary) -> void:
	var host: String = String(values["host"])
	if bool(values["forward"]) != Core.forward_agent(host):
		Core.set_forward_agent(host, bool(values["forward"]))
	open_requested.emit(String(_check["root"]))
