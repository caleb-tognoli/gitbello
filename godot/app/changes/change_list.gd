class_name ChangeList
extends FoldingFileList
## The changed files of a worktree, one list with commit checkboxes (UX.md
## Changes view): conflicted files first, then the rest by path, then Folded
## files groups (docs/FOLDED_FILES.md), whose header's checkbox checks their
## files. Shown as a tree, each folder's checkbox is all, some or none of
## the files under it, and checks them all. Rows come from `RepoSession.change_rows()` (the files the filter
## shows) for a window around the visible range only.
## During a merge or other operation, a line under the conflicted and resolved
## files sets them apart from the rest.
## The checkboxes are the only multi-file selection: one row is highlighted at
## a time (it drives the diff and the context menu). Clicking a checkbox
## highlights its row and toggles its file; Space, Enter or a double-click
## toggles the highlighted file.
## With commit groups (`group_label`), the boxes are number buttons: the
## same clicks and keys emit `pick_toggled`, and the view opens Move to
## group for those files instead.

## The user toggled the checkboxes of `paths`.
signal pick_toggled(paths: PackedStringArray, include: bool)
## The row under the cursor changed (an empty path when none).
signal current_changed(path: String)

## Larger selections are not carried over a reload (only the cursor is).
const MAX_KEPT_SELECTION: int = 500
## The number buttons' label (`FileRowPainter.group_label`), "" for boxes.
var group_label: String = "":
	set(value):
		if value != group_label:
			group_label = value
			_painter.group_label = value
			queue_redraw()

## Highlighted paths and cursor path, recorded when the user changes the
## highlight (while rows and status still agree).
var _kept_paths: PackedStringArray = PackedStringArray()
var _kept_cursor: String = ""
## The group whose header had the cursor ("" for a file).
var _kept_group: String = ""
## The folder that had the cursor: `[block, path]`, or empty.
var _kept_folder: PackedStringArray = PackedStringArray()
## Whether the cursor's row was selected (`clear_selection` leaves the cursor).
var _kept_selected: bool = false
var _reloading: bool = false
var _divider_color: Color = Color.WHITE


func _ready() -> void:
	super()
	fold_list = "changes"
	_painter.show_picks = true
	multi_select = false
	_update_theme()
	selection_changed.connect(_on_selection_changed)
	row_activated.connect(func(_row: int) -> void: toggle_selection())


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_update_theme()
		queue_redraw()


## Re-reads the rows after a status change, keeping the highlight on the same
## paths. When the cursor's file left the list, the row that took its place
## gets the cursor.
func reload() -> void:
	var kept: PackedStringArray = _kept_paths
	var cursor_path: String = _kept_cursor
	var cursor_group: String = _kept_group
	var cursor_folder: PackedStringArray = _kept_folder
	var old_cursor: int = cursor
	_reloading = true
	_cache.clear()
	_count = _read_row_count()
	refresh()
	_selected.clear()
	var new_cursor: int = group_row(cursor_group) if not cursor_group.is_empty() else _find(cursor_path)
	if cursor_folder.size() == 2:
		new_cursor = folder_row(cursor_folder[0], cursor_folder[1])
	elif new_cursor < 0 and not cursor_path.is_empty():
		# Its folder was closed: the folder row stands for it.
		new_cursor = shown_row_of(cursor_path)
	for path: String in kept:
		var index: int = _find(path)
		if index >= 0:
			_selected[index] = true
	if new_cursor < 0 and old_cursor >= 0 and row_count() > 0:
		new_cursor = mini(old_cursor, row_count() - 1)
		_selected[new_cursor] = true
	elif _kept_selected and is_header(row(new_cursor)):
		# A folder, a group's header or the folder standing for a file: not in
		# the kept paths.
		_selected[new_cursor] = true
	cursor = new_cursor
	_anchor = new_cursor
	if cursor >= 0:
		scroll_to_row(cursor)
	queue_redraw()
	_reloading = false
	selection_changed.emit()


## Re-reads the checkboxes only (the selection changed, the files did not).
func reload_picks() -> void:
	_cache.clear()
	queue_redraw()


## Paths of `rows`, in row order: a folder's files for a folder (a group's
## header has none).
func paths(rows: PackedInt32Array) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if rows.is_empty() or session == null:
		return out
	var folders: PackedInt32Array = PackedInt32Array()
	for index: int in rows:
		if is_folder_row(index):
			folders.append(index)
	if not folders.is_empty():
		return row_paths(_without_groups(rows))
	return _file_paths(rows)


func _without_groups(rows: PackedInt32Array) -> PackedInt32Array:
	var out: PackedInt32Array = PackedInt32Array()
	for index: int in rows:
		if not is_group_row(index):
			out.append(index)
	return out


## Paths of the file rows of `rows`, in row order.
func _file_paths(rows: PackedInt32Array) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if rows.is_empty() or session == null:
		return out
	var sorted: PackedInt32Array = rows.duplicate()
	sorted.sort()
	# Selections are mostly contiguous: fetch their span in one call.
	var first: int = sorted[0]
	var span: PackedStringArray = session.change_paths(first, sorted[sorted.size() - 1] - first + 1)
	for index: int in sorted:
		if index - first < span.size() and not span[index - first].is_empty():
			out.append(span[index - first])
	return out


## The highlighted rows, or the cursor row when none is.
func highlighted_rows() -> PackedInt32Array:
	var rows: PackedInt32Array = selected_rows()
	if rows.is_empty() and cursor >= 0:
		rows = PackedInt32Array([cursor])
	return rows


## Toggles the checkbox of the highlighted row (a group's header: its
## files). Conflicted files are skipped.
func toggle_selection() -> void:
	toggle_rows(highlighted_rows())


func toggle_rows(rows: PackedInt32Array) -> void:
	var include: bool = false
	var picked: PackedInt32Array = PackedInt32Array()
	var group_files: PackedStringArray = PackedStringArray()
	for index: int in rows:
		var data: Dictionary = row(index)
		if data.is_empty() or bool(data.get("conflicted", false)) or bool(data.get("ignored", false)):
			continue
		if is_group(data):
			group_files.append_array(group_paths(String(data["name"])))
		elif is_folder(data):
			group_files.append_array(folder_paths(index))
		else:
			picked.append(index)
		include = include or String(data.get("pick", "none")) != "all"
	var files: PackedStringArray = _file_paths(picked)
	files.append_array(group_files)
	if not files.is_empty():
		pick_toggled.emit(files, include)


## Clears the highlight and the cursor.
func deselect() -> void:
	cursor = -1
	_anchor = -1
	clear_selection()


## Puts the cursor on the first row when there is none (keyboard entry point).
func ensure_cursor() -> void:
	if cursor < 0 and row_count() > 0:
		select_only(0)


func _read_row_count() -> int:
	return session.change_row_count() if session != null else 0


func _fetch_rows(start: int, count: int) -> Array[Dictionary]:
	return session.change_rows(start, count)


func _find(path: String) -> int:
	if path.is_empty() or session == null:
		return -1
	return session.change_index(path)


## The listed files with unsaved edits, whose rows end with a dot (for tests
## and screenshots).
func unsaved_paths() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for i: int in row_count():
		if bool(row(i).get("unsaved", false)):
			out.append(String(row(i)["path"]))
	return out


## A click on a checkbox highlights its row and toggles that file.
func _gui_input(event: InputEvent) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_LEFT and not mouse.double_click:
		var index: int = row_at(mouse.position)
		if index >= 0 and _painter.is_on_pick(Rect2(0.0, 0.0, content_width(), row_height()), mouse.position):
			grab_focus()
			if cursor != index or not is_selected(index):
				select_only(index)
			toggle_rows(PackedInt32Array([index]))
			accept_event()
			return
	super(event)


func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
	var data: Dictionary = _cache.get(index, {})
	_painter.draw(self, rect, data)
	_draw_group_line(index, rect, data)
	if index + 1 < row_count() and _in_conflict_group(data) and not _in_conflict_group(_cache.get(index + 1, {})):
		draw_line(Vector2(rect.position.x, rect.end.y - 0.5), Vector2(rect.end.x, rect.end.y - 0.5), _divider_color)


static func _in_conflict_group(data: Dictionary) -> bool:
	if is_folder(data):
		return String(data.get("block", "")) == "conflicts"
	return bool(data.get("conflicted", false)) or bool(data.get("resolved", false))


func _get_tooltip(at_position: Vector2) -> String:
	var data: Dictionary = row(row_at(at_position))
	if data.is_empty():
		return ""
	if not group_label.is_empty() and _painter.is_on_pick(Rect2(0.0, 0.0, content_width(), row_height()), at_position) \
			and not bool(data.get("conflicted", false)) and not bool(data.get("ignored", false)):
		return tr("Move to group")
	if is_group(data):
		return tr("Folded files: %s") % String(data["name"])
	if is_folder(data):
		return FileRowPainter.folder_tip(data)
	var tip: String = String(data["path"])
	var rename: String = FileRowPainter.rename_tip(data)
	if not rename.is_empty():
		tip += "\n" + rename
	if bool(data.get("ignored", false)):
		if bool(data.get("edits_hidden", false)):
			return tip + "\n" + tr("Edits hidden: tracked, your local edits are not shown")
		if data.has("ignored_source"):
			return tip + "\n" + tr("Ignored by %s, line %d: %s") % [String(data["ignored_source"]),
					int(data["ignored_line"]), String(data["ignored_pattern"])]
		return tip + "\n" + tr("Ignored")
	if bool(data.get("conflicted", false)):
		tip += "\n" + tr("Conflicted: resolve before committing")
	elif bool(data.get("resolved", false)):
		tip += "\n" + tr("Conflicts resolved")
	elif rename.is_empty() and not FileRowPainter.code_name(String(data.get("code", ""))).is_empty():
		tip += "\n" + FileRowPainter.code_name(String(data["code"]))
	if bool(data.get("endings_only", false)):
		tip += "\n" + tr("Only line endings changed")
	if bool(data.get("unsaved", false)):
		tip += "\n" + tr("Unsaved edits")
	if bool(data.get("amending", false)):
		tip += "\n" + (tr("Already in the original commit") if bool(data.get("in_original_commit", false)) else tr("Additional working changes"))
	if bool(data.get("as_staged", false)):
		tip += "\n" + (tr("Included as when amend started; check it again for its current contents") if bool(data.get("amending", false)) else tr("Staged in part outside gitbello: committed as staged"))
	if bool(data.get("locked", false)) and not bool(data.get("conflicted", false)):
		tip += "\n" + (tr("Part of the commit being finished") if String(data.get("pick", "none")) != "none"
				else tr("Not in the commit being finished: stays a local change"))
	return tip


func _on_selection_changed() -> void:
	if _reloading:
		return
	_kept_cursor = path_at(cursor)
	_kept_selected = is_selected(cursor)
	_kept_group = group_name(cursor)
	var data: Dictionary = row(cursor)
	_kept_folder = PackedStringArray([String(data["block"]), String(data["path"])]) if is_folder(data) \
			else PackedStringArray()
	_kept_paths = PackedStringArray()
	var rows: PackedInt32Array = selected_rows()
	if rows.size() <= MAX_KEPT_SELECTION:
		_kept_paths = _file_paths(rows)
	current_changed.emit(_kept_cursor)


func _update_theme() -> void:
	_painter.update_theme(self)
	_divider_color = get_theme_color(&"divider_color", FileRowPainter.THEME_TYPE)
