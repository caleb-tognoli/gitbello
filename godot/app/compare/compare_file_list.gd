class_name CompareFileList
extends FoldingFileList
## The files that differ in a comparison (`RepoSession.compare_files()`,
## the ones its filter shows), fetched for a window around the visible rows;
## Folded files groups (docs/FOLDED_FILES.md) come after the other files.
## Each row is drawn like the other file lists (the line counts are in the
## list's header and the diff's). An edited commit of Versions mode lists
## its message first, as "Message", when it changed.

## The row under the cursor changed (empty `path` when none).
signal current_changed(path: String)

func _ready() -> void:
	super()
	fold_list = "compare"
	multi_select = false
	_update_theme()
	selection_changed.connect(func() -> void: current_changed.emit(path_at(cursor)))


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_update_theme()
		queue_redraw()


## Shows the `count` files the filter keeps, with their folded groups (none
## when `count` is 0): the cursor stays on `keep_path` when it is among them
## (no selection otherwise). Emits `current_changed` either way.
func show_files(count: int, keep_path: String = "") -> void:
	_count = _read_row_count() if count > 0 else 0
	_cache.clear()
	refresh()
	var kept: int = shown_row_of(keep_path)
	if kept < 0:
		set_scroll_offset(0.0)
	select_only(kept)
	if kept >= 0:
		scroll_to_row(kept)


## Reads the rows again (a group opened or closed elsewhere, the tree
## changed), the cursor kept on its file, group or folder.
func reload() -> void:
	var key: Dictionary = row_key(cursor)
	_count = _read_row_count()
	_cache.clear()
	refresh()
	var kept: int = row_of_key(key)
	select_only(kept)
	if kept >= 0:
		scroll_to_row(kept)


func _read_row_count() -> int:
	return session.compare_row_count() if session != null else 0


func _fetch_rows(start: int, count: int) -> Array[Dictionary]:
	var rows: Array[Dictionary] = session.compare_files(start, count)
	for data: Dictionary in rows:
		if bool(data.get("message", false)):
			data["label"] = tr("Message")
	return rows


func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
	var data: Dictionary = _cache.get(index, {})
	if data.is_empty():
		return
	_painter.draw(self, rect, data)
	_draw_group_line(index, rect, data)


func _get_tooltip(at_position: Vector2) -> String:
	var data: Dictionary = row(row_at(at_position))
	if data.is_empty():
		return ""
	if is_group(data):
		return tr("Folded files: %s") % String(data["name"])
	if is_folder(data):
		return FileRowPainter.folder_tip(data)
	if bool(data.get("message", false)):
		return tr("The commit message changed")
	var status: String = tr("Untracked") if bool(data.get("untracked", false)) \
			else FileRowPainter.code_name(String(data.get("code", "")))
	var lines: PackedStringArray = PackedStringArray([String(data["path"])])
	var rename: String = FileRowPainter.rename_tip(data)
	if not rename.is_empty():
		lines.append(rename)
	if not status.is_empty() and rename.is_empty():
		lines.append(status)
	if int(data.get("additions", -1)) < 0:
		lines.append(tr("Binary file"))
	return "\n".join(lines)


func _update_theme() -> void:
	_painter.update_theme(self)
