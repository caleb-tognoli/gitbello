class_name FilesTreeList
extends FoldingFileList
## The Files view's tree (docs/FILES_VIEW.md): every file of the version
## shown, from `RepoSession.files_tree_rows()`, fetched around the visible
## rows. Folders open and close as in the other file trees; core keeps
## which are open. Moving to a file's row asks to show it (`file_chosen`), a
## double-click or Enter to keep it, and the row of the file shown on the
## right stays marked while a folder is selected.

## The file at `path` should show on the right: in the preview tab, or kept.
signal file_chosen(path: String, keep: bool)

## The files with unsaved edits, whose rows end with a dot.
var unsaved: PackedStringArray = PackedStringArray():
	set(value):
		if value != unsaved:
			unsaved = value
			_cache.clear()
			queue_redraw()

## A selection made here, not by the user: nothing opens.
var _syncing: bool = false
## Inside a click on the rows.
var _clicked: bool = false
## A file to select once its row is there (`follow`); "" for none.
var _wanted: String = ""
## A file or folder (ending in `/`) to show once the version's rows are there
## (`show_path`); "" for none.
var _to_show: String = ""


func _init() -> void:
	super()
	fold_list = "files"
	multi_select = false
	_painter = FilesTreePainter.new()


func _ready() -> void:
	super()
	_painter.update_theme(self)
	selection_changed.connect(_on_selection_changed)
	row_activated.connect(func(index: int) -> void:
		if not path_at(index).is_empty():
			file_chosen.emit(path_at(index), true))


func _gui_input(event: InputEvent) -> void:
	_clicked = event is InputEventMouseButton
	super(event)
	_clicked = false


## Whether what is being chosen was clicked, not reached with the keys.
func is_clicked() -> bool:
	return _clicked


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_painter.update_theme(self)
		queue_redraw()


## Reads the rows again, the cursor staying on its file or folder.
func reload() -> void:
	var key: Dictionary = row_key(cursor)
	_count = _read_row_count()
	_cache.clear()
	refresh()
	if not _to_show.is_empty():
		_show_wanted_path()
	elif not _wanted.is_empty() and shown_row_of(_wanted) >= 0:
		_select(shown_row_of(_wanted), true)
		_wanted = ""
	elif not key.is_empty() and row_of_key(key) != cursor:
		_select(row_of_key(key), false)


## Selects the row of file `path`, its folders opened, in view; now, or
## when the tree has it. "" selects nothing.
func follow(path: String) -> void:
	_wanted = ""
	_to_show = ""
	if path.is_empty() or session == null:
		_select(-1, false)
		return
	if path_at(cursor) != path:
		if shown_row_of(path) < 0:
			session.files_tree_reveal(path)
			_reread()
		var index: int = shown_row_of(path)
		if index < 0:
			_wanted = path
		_select(index, true)
	queue_redraw()


## Selects the row of the file or folder (ending in `/`) `path` in view, the
## folders over it and the folder itself opened, and opens no file; the
## nearest folder over it when the version has none. While the version is
## still being read, once it is.
func show_path(path: String) -> void:
	_wanted = ""
	_to_show = path
	if session != null and not path.is_empty():
		_show_wanted_path()


## Whether `show_path` waits for the version's rows.
func is_waiting() -> bool:
	return not _to_show.is_empty()


func _show_wanted_path() -> void:
	var path: String = _to_show.trim_suffix("/")
	if bool(session.files_info()["pending"]):
		return
	session.files_tree_reveal(path)
	_count = _read_row_count()
	_cache.clear()
	refresh()
	var index: int = session.files_tree_row_showing(path)
	var there: String = String(row(index).get("path", "")) if index >= 0 else ""
	var found: bool = there == path or there.begins_with(path + "/")
	if not found and bool(session.files_tree_info()["loading"]):
		return
	var opens: bool = found and _to_show.ends_with("/") and not bool(row(index).get("open", true))
	_to_show = ""
	if opens:
		session.files_tree_set_open(there, true)
		_reread()
	_select(session.files_tree_row_showing(path), true)


## The rows are of another version or worktree: starts at the top again.
func forget() -> void:
	_wanted = ""
	_to_show = ""
	_count = 0
	_cache.clear()
	_select(-1, false)
	set_scroll_offset(0.0)
	refresh()


## Another file shows on the right: the rows' marks are read again.
func current_file_changed() -> void:
	_cache.clear()
	queue_redraw()


func _select(index: int, reveal: bool) -> void:
	_syncing = true
	select_only(index)
	_syncing = false
	if reveal and index >= 0:
		scroll_to_row(index)


func _on_selection_changed() -> void:
	if not _syncing:
		_to_show = ""
	if not _syncing and not path_at(cursor).is_empty():
		_wanted = ""
		file_chosen.emit(path_at(cursor), false)


func is_tree() -> bool:
	return true


func _read_row_count() -> int:
	return int(session.files_tree_info()["rows"]) if session != null else 0


## The session's rows, folders with a `block` as in the other lists' trees.
func _fetch_rows(start: int, count: int) -> Array[Dictionary]:
	var rows: Array[Dictionary] = session.files_tree_rows(start, count)
	for data: Dictionary in rows:
		if is_folder(data):
			data["block"] = fold_list
		elif unsaved.has(String(data["path"])):
			data["unsaved"] = true
	return rows


func folder_row(_block: String, path: String) -> int:
	return shown_row_of(path)


## The row of the file or folder at `path`, or -1 (a closed folder hides it).
func shown_row_of(path: String) -> int:
	return session.files_tree_row_of(path) if session != null and not path.is_empty() else -1


func parent_of(index: int) -> int:
	return session.files_tree_parent(index) if session != null else -1


## The tree never lists a folder's files (an ignored one's are not read).
func folder_paths(_index: int) -> PackedStringArray:
	return PackedStringArray()


func row_paths(rows: PackedInt32Array) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in rows:
		if not path_at(index).is_empty():
			out.append(path_at(index))
	return out


func set_group_open(index: int, open: bool) -> void:
	var data: Dictionary = row(index)
	if not is_folder(data) or bool(data["open"]) == open or session == null:
		return
	var path: String = String(data["path"])
	session.files_tree_set_open(path, open)
	_reread()
	_select(maxi(shown_row_of(path), 0), true)


## Collapse all folders; there is no Expand all (it would read every ignored
## folder).
func set_folders_open(open: bool) -> void:
	if session == null or open:
		return
	var path: String = String(row(cursor).get("path", ""))
	session.files_tree_collapse_all()
	_reread()
	# The top folder that held the row.
	while not path.is_empty() and shown_row_of(path) < 0:
		path = path.get_base_dir()
	_select(shown_row_of(path), true)


func _draw_row(index: int, rect: Rect2, selected: bool) -> void:
	var data: Dictionary = _cache.get(index, {})
	if not selected and bool(data.get("current", false)):
		(_painter as FilesTreePainter).draw_current(self, rect)
	_painter.draw(self, rect, data)


func _get_tooltip(at_position: Vector2) -> String:
	var data: Dictionary = row(row_at(at_position))
	if data.is_empty():
		return ""
	var lines: PackedStringArray = PackedStringArray([String(data["path"])])
	match String(data["kind"]):
		"folder":
			lines[0] += "/"
			var changed: int = int(data["changed"])
			if changed > 0:
				lines.append(tr("1 changed file") if changed == 1 else tr("%d changed files") % changed)
			if not String(data["error"]).is_empty():
				lines.append(String(data["error"]))
		"submodule":
			lines.append(tr("Submodule"))
		"repo":
			lines.append(tr("Repository"))
		"link":
			lines.append(tr("Link"))
	var rename: String = FileRowPainter.rename_tip(data)
	var status: String = FileRowPainter.code_name(String(data["code"]))
	if not rename.is_empty():
		lines.append(rename)
	elif not status.is_empty():
		lines.append(status)
	if bool(data["ignored"]):
		lines.append(tr("Ignored"))
	if bool(data.get("unsaved", false)):
		lines.append(tr("Unsaved edits"))
	return "\n".join(lines)
