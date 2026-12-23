class_name ScanDialog
extends ConfirmationDialog
## Scan for repositories… (UX.md Home): finds the repositories under a
## folder, here or on an SSH host, in the background and lists them with check
## boxes; Add selected puts the checked ones in the library. Repositories
## already there are listed greyed out. It opens on the folder scanned last;
## Enter or Scan starts, and changing the depth scans again.

## The repositories added, by path.
signal added(paths: PackedStringArray)

const DEFAULT_DEPTH: int = 3
const MAX_DEPTH: int = 8

## The folder the list is of, or being scanned ("" before the first scan).
var _root: String = ""
var _job: int = -1
var _rows: Array[Dictionary] = []
var _where: LocationField = LocationField.new()
var _host_row: HBoxContainer = HBoxContainer.new()
var _host_label: Label = Label.new()
var _depth_label: Label = Label.new()
var _depth: SpinBox = SpinBox.new()
var _scan: Button = Button.new()
var _status: Label = Label.new()
var _scroll: ScrollContainer = ScrollContainer.new()
## One check box per repository found; its path is the `path` meta.
var _list: VBoxContainer = VBoxContainer.new()


func _ready() -> void:
	var box: VBoxContainer = VBoxContainer.new()
	var top: HBoxContainer = HBoxContainer.new()
	_where.need = LocationField.Need.EXISTING
	_where.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_where.host_picked.connect(_on_host_picked)
	_where.submitted.connect(start)
	_where.changed.connect(_update_scan)
	_where.layout_changed.connect(_show_where_rows)
	top.add_child(_where)
	top.add_child(_depth_label)
	_depth.min_value = 1
	_depth.max_value = MAX_DEPTH
	_depth.value = DEFAULT_DEPTH
	_depth.value_changed.connect(func(_value: float) -> void:
		if not _root.is_empty():
			_start())
	top.add_child(_depth)
	_scan.icon = AppTheme.icon(&"Search")
	_scan.pressed.connect(start)
	top.add_child(_scan)
	box.add_child(top)
	_host_row.add_child(_host_label)
	_host_row.add_child(_where.host_line)
	box.add_child(_host_row)
	box.add_child(_where.check_row)
	_status.theme_type_variation = &"DimLabel"
	box.add_child(_status)
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_scroll.custom_minimum_size = Vector2(0, 280)
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_list)
	box.add_child(_scroll)
	add_child(box)
	FormDialog.align_right(self, get_ok_button())
	confirmed.connect(_add_checked)
	canceled.connect(func() -> void:
		if _job != -1:
			Core.cancel_repository_job(_job))
	Core.repository_job_progress.connect(_on_progress)
	Core.repository_job_finished.connect(_on_finished)
	Core.repository_job_cancelled.connect(func(job: int, _path: String, _label: String) -> void:
		if job == _job:
			_job = -1)
	_translate()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_translate()


## Shows the dialog on the folder scanned last, or on `root` and scans it at
## once.
func open(root: String = "") -> void:
	_root = ""
	_clear()
	_status.text = tr("Enter or Scan starts it")
	var last: String = root if not root.is_empty() else Core.scan_folder()
	_where.begin(last if not last.is_empty() else LibraryOps.default_clone_folder(), true)
	min_size = Vector2i(get_theme_constant(&"width", &"ScanDialog"), 0)
	popup_centered()
	if not root.is_empty():
		start()
		return
	_where.folder_line().grab_focus()
	_where.folder_line().select_all()


## Scans the folder in the field (Enter and Scan).
func start() -> void:
	_where.close_list()
	if not _scan.disabled:
		_root = _where.location()
		_start()
	elif _where.is_remote():
		_where.check_now(true)


func where() -> LocationField:
	return _where


func scan_button() -> Button:
	return _scan


## The line above the list (tests and visual scripts).
func status_text() -> String:
	return _status.text


func running() -> bool:
	return _job != -1


## Rows found: `{path, worktrees, bare, known}` (see `Core.scan_results`).
func rows() -> Array[Dictionary]:
	return _rows


## Paths whose box is checked.
func checked() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for box: CheckBox in _boxes():
		if box.button_pressed and not box.disabled:
			out.append(String(box.get_meta(&"path")))
	return out


## Checks or unchecks `path`'s box (tests).
func set_checked(path: String, on: bool) -> void:
	for box: CheckBox in _boxes():
		if Paths.same(String(box.get_meta(&"path")), path) and not box.disabled:
			box.button_pressed = on
	_update_ok()


func set_depth(depth: int) -> void:
	_depth.value = depth


func _start() -> void:
	_clear()
	_status.show()
	_job = Core.scan_repositories(_root, int(_depth.value))
	_status.text = tr("Scanning…")
	_update_ok()


## Empties the list and stops a scan that still runs.
func _clear() -> void:
	if _job != -1:
		Core.cancel_repository_job(_job)
		_job = -1
	_rows.clear()
	for child: Node in _list.get_children():
		_list.remove_child(child)
		child.queue_free()
	_update_ok()


## Another computer: its login's home, or the folder clones go in here.
func _on_host_picked() -> void:
	_where.set_folder("~" if _where.is_remote() else LibraryOps.default_clone_folder())


## Scan needs a folder that is there. A host's is only known to be missing
## once checked: until then a scan may start, and says so itself.
func _update_scan() -> void:
	var host_blank: bool = _where.is_remote() and _where.host().is_empty()
	var error: String = ""
	if host_blank:
		error = tr("Enter a host")
	elif _where.folder().is_empty():
		error = tr("Enter a folder.")
	elif _where.missing():
		error = tr("Folder not found")
	_scan.disabled = not error.is_empty()
	_scan.tooltip_text = error
	# The hint waits for a folder that can be scanned.
	_status.visible = not _root.is_empty() or error.is_empty()


func _show_where_rows() -> void:
	_host_row.visible = _where.shows_host_line()
	_where.check_row.visible = _where.shows_check()
	_where.fit_list()


func _on_progress(job: int, _path: String, _label: String, _percent: int, text: String) -> void:
	if job == _job:
		_status.text = tr("Scanning… %s") % text


func _on_finished(job: int, _path: String, _label: String, ok: bool, error: Dictionary) -> void:
	if job != _job:
		return
	_job = -1
	if not ok:
		_status.text = String(error.get("message", ""))
		if String(error.get("kind", "")) == "ssh_connect":
			# The check row says why, with Trust for an unknown key.
			_status.text = ""
			_where.check_now(true)
		return
	_rows = Core.scan_results(job)
	var fresh: int = 0
	for row: Dictionary in _rows:
		var path: String = String(row["path"])
		var known: bool = bool(row["known"])
		var box: CheckBox = CheckBox.new()
		box.set_meta(&"path", path)
		box.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		box.toggled.connect(func(_on: bool) -> void: _update_ok())
		var worktrees: int = (row["worktrees"] as PackedStringArray).size()
		var text: String = String(Core.ssh_location(path).get("display", path.replace("\\", "/")))
		if worktrees > 0:
			text += "  " + (tr("(%d worktrees)") % worktrees if worktrees != 1 else tr("(1 worktree)"))
		if known:
			text += "  " + tr("(already in the list)")
		box.text = text
		box.tooltip_text = text
		# Already listed: shown checked and disabled. Bare repositories
		# (remotes, mostly) are rarely wanted in a GUI: unchecked.
		box.button_pressed = known or not bool(row["bare"])
		box.disabled = known
		if not known:
			fresh += 1
		_list.add_child(box)
	if _rows.is_empty():
		_status.text = tr("No repositories found. Try a deeper scan.")
	elif fresh == 0:
		_status.text = tr("Every repository found is in the list already.")
	else:
		_status.text = tr("Found %d repositories.") % _rows.size() if _rows.size() != 1 else tr("Found 1 repository.")
	_update_ok()


func _boxes() -> Array[CheckBox]:
	var out: Array[CheckBox] = []
	for child: Node in _list.get_children():
		if child is CheckBox and not child.is_queued_for_deletion():
			out.append(child as CheckBox)
	return out


func _add_checked() -> void:
	var paths: PackedStringArray = checked()
	var done: PackedStringArray = PackedStringArray()
	for path: String in paths:
		if Core.library_add(path):
			done.append(path)
	added.emit(done)


func _update_ok() -> void:
	var count: int = checked().size()
	get_ok_button().disabled = running() or count == 0
	ok_button_text = tr("Add %d") % count if count > 0 else tr("Add selected")


func _translate() -> void:
	title = tr("Scan for repositories")
	cancel_button_text = tr("Cancel")
	get_ok_button().theme_type_variation = &"PrimaryButton"
	_depth_label.text = tr("Depth")
	_host_label.text = tr("Host")
	_scan.text = tr("Scan")
	_update_scan()
	_update_ok()
