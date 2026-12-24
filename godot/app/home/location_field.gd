class_name LocationField
extends HBoxContainer
## A folder on this computer or on an SSH host (docs/SSH.md), for Clone and
## Scan: a location chip (This computer, the hosts gitbello and ssh know,
## Other host…), the folder's path and, on this computer, a button that
## picks it in the system's dialog. On a host the path completes from the
## host's folders and a check says what is there. Pasting `user@host:/path`
## or an `ssh://` URL into the path sets the chip too.
## The owner places `host_line` (for Other host…) and `check_row` in its own
## layout and shows them as `layout_changed` tells.

## The location or its check changed: validate again.
signal changed()
## Another computer was chosen (`is_remote`, `host`): the owner sets the folder.
signal host_picked()
## Enter in the path.
signal submitted()
## `host_line` or `check_row` should show or hide, or needs more room.
signal layout_changed()

## What the folder is for: `NEW` must be missing or empty, `EXISTING` there.
enum Need { NEW, EXISTING }

## The completion list's rows at most.
const MAX_ROWS: int = 8
const THIS_COMPUTER: int = 0
const DEBOUNCE_SEC: float = 0.35

var need: Need = Need.NEW
## The folder's name is not known yet: the check only tells about the host.
var partial: bool = false:
	set(value):
		if partial != value:
			partial = value
			_show_check()
## Other host…'s field, and what the check found.
var host_line: LineEdit = LineEdit.new()
var check_row: SshCheckRow = SshCheckRow.new()

var _chip: OptionButton = OptionButton.new()
var _folder: LineEdit = LineEdit.new()
var _browse: Button = Button.new()
var _completion: FilterCompletionList = FilterCompletionList.new()
var _folders: HostFolders = HostFolders.new()
var _timer: Timer = Timer.new()
var _hosts: PackedStringArray = PackedStringArray()
var _check_job: int = -1
## The last check's result (`Core.ssh_result`) and the host and folder it was for.
var _check: Dictionary = {}
var _checked: Array[String] = ["", ""]
## The user wrote or picked the folder on this computer or host: it stays.
var _edited: bool = false
## What the owner last laid out: `layout_changed` comes only when it differs,
## so typing never moves a dialog.
var _layout: Array = []


func _init() -> void:
	_chip.fit_to_longest_item = false
	_chip.item_selected.connect(_on_chip)
	add_child(_chip)
	_folder.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_folder.text_changed.connect(_on_folder_changed)
	_folder.text_submitted.connect(func(_text: String) -> void:
		close_list()
		submitted.emit())
	_folder.gui_input.connect(_on_line_input.bind(_folder))
	_folder.focus_entered.connect(_on_folder_focus)
	_folder.focus_exited.connect(_completion.hide)
	add_child(_folder)
	_browse.focus_mode = Control.FOCUS_NONE
	_browse.pressed.connect(browse)
	add_child(_browse)
	host_line.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	host_line.text_changed.connect(_on_host_changed)
	host_line.text_submitted.connect(func(_text: String) -> void: _folder.grab_focus())
	add_child(_completion)
	add_child(_folders)
	_completion.picked.connect(_on_picked)
	_folders.listed.connect(_complete_folder)
	_timer.one_shot = true
	_timer.wait_time = DEBOUNCE_SEC
	_timer.timeout.connect(check_now)
	add_child(_timer)
	check_row.trusted.connect(check_now.bind(true))


func _ready() -> void:
	Core.repository_job_finished.connect(_on_job_finished)
	_browse.icon = AppTheme.icon(&"Folder")
	_browse.tooltip_text = tr("Choose a folder")
	host_line.placeholder_text = tr("user@host")


## Fills the field from `where` (a folder here or an `ssh://` URL), the
## user's own when `edited`, and reads the hosts to offer.
func begin(where: String, edited: bool = false) -> void:
	_edited = edited
	_layout = []
	_timer.stop()
	_folders.clear()
	_check = {}
	_checked = ["", ""]
	_check_job = -1
	_hosts = Core.ssh_suggestions()
	_chip.clear()
	_chip.add_icon_item(AppTheme.icon(&"Computer"), tr("This computer"))
	if not _hosts.is_empty():
		_chip.add_separator()
	for host_name: String in _hosts:
		_chip.add_icon_item(AppTheme.icon(&"Server"), host_name)
	_chip.add_separator()
	_chip.add_icon_item(AppTheme.icon(&"Server"), tr("Other host…"))
	host_line.text = ""
	set_location(where)


## Shows `where` (a folder here or an `ssh://` URL) and checks it.
func set_location(where: String) -> void:
	var on_host: Dictionary = Core.ssh_location(where)
	if on_host.is_empty():
		_choose_host("")
		set_folder(where)
	else:
		_choose_host(String(on_host["host"]))
		set_folder(String(on_host["path"]))


## Sets the folder on the chosen computer.
func set_folder(path: String) -> void:
	_folder.text = path
	_folder.caret_column = path.length()
	_on_location()


## Chooses `host_name` ("" for this computer) as the user would in the chip.
func pick_host(host_name: String) -> void:
	_choose_host(host_name)
	_on_host_chosen()


## Whether the user wrote or picked the folder since the host was chosen.
func is_edited() -> bool:
	return _edited


func is_remote() -> bool:
	return _chip.selected > THIS_COMPUTER


## The chosen host, "" for this computer (or while Other host… is empty).
func host() -> String:
	if not is_remote():
		return ""
	return host_line.text.strip_edges() if _is_other() else _chip.get_item_text(_chip.selected)


## The folder as typed, without its host.
func folder() -> String:
	return _folder.text.strip_edges()


## The folder's location: a path here, or an `ssh://` URL, absolute once the
## host answered.
func location() -> String:
	if not is_remote():
		return folder()
	if _is_checked() and String(_check.get("kind", "")) == "folder":
		return String(_check["location"])
	return Core.ssh_url(host(), folder())


## Why a host's location can't be used, or "" (a folder here is the owner's
## to check).
func host_error() -> String:
	if not is_remote():
		return ""
	if host().is_empty():
		return tr("Enter a host")
	if folder().is_empty():
		return tr("Enter a folder.")
	if not _is_checked() or _check.is_empty():
		return tr("Checking %s…") % host()
	var error: Dictionary = _check.get("connect", {})
	return HostChip.error_text(error) if not error.is_empty() else _state_error()


func shows_host_line() -> bool:
	return is_remote() and _is_other()


func shows_check() -> bool:
	return not check_row.is_empty()


## Whether the folder is known not to be there; a host's once checked.
func missing() -> bool:
	if folder().is_empty():
		return false
	if not is_remote():
		return not DirAccess.dir_exists_absolute(folder())
	return _is_checked() and String(_check.get("state", "")) in ["missing", "not_a_folder"]


func folder_line() -> LineEdit:
	return _folder


func browse_button() -> Button:
	return _browse


func chip() -> OptionButton:
	return _chip


## The completion list under the path or Other host… (tests and visual scripts).
func completion() -> FilterCompletionList:
	return _completion


## Types `text` into the path (or Other host…'s field) as the user would.
func type_folder(text: String, line: LineEdit = _folder) -> void:
	line.grab_focus()
	line.text = text
	line.caret_column = text.length()
	line.text_changed.emit(text)


## Lists the host's folders now instead of after the pause.
func list_now() -> void:
	_folders.ask_now()


## Closes the completion list until the next typing.
func close_list() -> void:
	_folders.stop()
	_completion.hide()


## Checks the location now, again when `force`.
func check_now(force: bool = false) -> void:
	_timer.stop()
	if not is_remote() or host().is_empty() or folder().is_empty():
		return
	if _is_checked() and not force and (_check_job >= 0 or not _check.is_empty()):
		return
	_check = {}
	_checked = [host(), folder()]
	_check_job = Core.check_ssh_folder(host(), folder())
	_show_check()


## Opens the system's folder dialog at the nearest folder that exists.
func browse() -> void:
	var dialog: FileDialog = FileDialog.new()
	dialog.use_native_dialog = true
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
	dialog.title = tr("Choose a folder")
	var dir: String = folder()
	while not dir.is_empty() and not DirAccess.dir_exists_absolute(dir) and dir.get_base_dir() != dir:
		dir = dir.get_base_dir()
	if not dir.is_empty() and DirAccess.dir_exists_absolute(dir):
		dialog.current_dir = dir
	dialog.dir_selected.connect(pick_folder)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered_ratio(0.6)


## Takes `dir` as if picked in the dialog.
func pick_folder(dir: String) -> void:
	_edited = true
	set_folder(dir)


## Selects `host_name`'s chip: Other host… for one not listed.
func _choose_host(host_name: String) -> void:
	var index: int = THIS_COMPUTER
	if not host_name.is_empty():
		index = _chip.item_count - 1
		var listed: int = _hosts.find(host_name)
		if listed >= 0:
			index = THIS_COMPUTER + 2 + listed
		else:
			host_line.text = host_name
	_chip.select(index)


func _is_other() -> bool:
	return _chip.selected == _chip.item_count - 1


func _is_checked() -> bool:
	return _checked == [host(), folder()]


func _on_chip(_index: int) -> void:
	if _is_other():
		host_line.text = ""
	_on_host_chosen()
	if _is_other():
		host_line.grab_focus.call_deferred()
	else:
		_folder.grab_focus.call_deferred()


func _on_host_chosen() -> void:
	_edited = false
	# Choosing the same host again tries it again.
	_checked = ["", ""]
	host_picked.emit()
	_on_location()


## The location is another one: checks it once the typing pauses.
func _on_location() -> void:
	_browse.visible = not is_remote()
	if is_remote() and not host().is_empty() and not folder().is_empty():
		_timer.start()
	else:
		_timer.stop()
	_show_check()


func _on_folder_changed(text: String) -> void:
	_edited = true
	var split: PackedStringArray = Core.ssh_split_paste(text)
	if split.size() == 2:
		_choose_host(split[0])
		set_folder(split[1])
	else:
		_on_location()
	_complete_folder()
	if is_remote():
		_folders.ask(host(), folder())


func _on_host_changed(text: String) -> void:
	var split: PackedStringArray = Core.ssh_split_paste(text)
	if split.size() == 2:
		_edited = true
		_choose_host(split[0])
		set_folder(split[1])
		_folder.grab_focus()
		return
	if not _edited:
		host_picked.emit()
	_on_location()


func _on_folder_focus() -> void:
	if is_remote():
		_complete_folder()
		_folders.ask(host(), folder())


func _on_line_input(event: InputEvent, line: LineEdit) -> void:
	var press: InputEventKey = event as InputEventKey
	if press != null and press.pressed and _completion.visible and _completion.handle_key(press):
		line.accept_event()


## Lists the host's folders under the path while it has the focus.
func _complete_folder() -> void:
	var found: Array[Dictionary] = []
	if is_remote() and _folder.has_focus():
		found = _folders.rows(host(), folder())
	_completion.show_for(_folder, found.slice(0, MAX_ROWS), folder())
	fit_list()


## Grows the window to hold the completion list, which draws inside it.
func fit_list() -> void:
	var window: Window = get_window()
	if window == null or not _completion.visible or not window.visible:
		return
	var bottom: int = ceili(_completion.get_global_rect().end.y) + get_theme_constant(&"separation", FormDialog.THEME_TYPE)
	if bottom > window.size.y:
		window.size.y = bottom


func _on_picked(entry: Dictionary) -> void:
	if not entry.is_empty():
		type_folder(String(entry["token"]))


func _on_job_finished(job: int, _path: String, _label: String, _ok: bool, error: Dictionary) -> void:
	if job != _check_job:
		return
	_check_job = -1
	_check = Core.ssh_result(job)
	if _check.is_empty():
		# The connection dropped while it looked.
		_check = {"connect": {"class": "", "host": _checked[0], "message": String(error.get("message", ""))}}
	_show_check()


## What is wrong with the folder the check found, or "".
func _state_error() -> String:
	var state: String = String(_check.get("state", ""))
	if need == Need.EXISTING:
		return tr("Folder not found") if missing() else ""
	if partial:
		return ""
	match state:
		"taken":
			return tr("That folder already exists and is not empty.")
		"not_a_folder":
			return tr("Something that is not an empty folder is there.")
		"denied":
			return tr("That folder cannot be used.")
	return ""


func _show_check() -> void:
	var error: Dictionary = _check.get("connect", {})
	if not is_remote() and need == Need.EXISTING and missing():
		check_row.show_bad(tr("Folder not found"))
	elif not is_remote() or host().is_empty() or folder().is_empty():
		check_row.show_nothing()
	elif not _is_checked() or _check.is_empty():
		check_row.show_busy(host())
	elif not error.is_empty():
		check_row.show_error(error)
	elif not _state_error().is_empty():
		check_row.show_bad(_state_error())
	else:
		check_row.show_good("%s · git %s" % [host(), String(_check.get("git", ""))])
	var layout: Array = [is_remote(), host(), shows_host_line(), check_row.text()]
	if layout != _layout:
		_layout = layout
		layout_changed.emit()
	changed.emit()
