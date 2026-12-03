class_name CommitFileList
extends FoldingFileList
## Files changed by the loaded commit, from `RepoSession.commit_files()`,
## fetched for a window around the visible rows; Folded files groups
## (docs/FOLDED_FILES.md) come after the other files.

## The row under the cursor changed (empty `path` when none).
signal current_changed(path: String)

func _ready() -> void:
	super()
	fold_list = "commit"
	_painter.update_theme(self)
	selection_changed.connect(func() -> void: current_changed.emit(path_at(cursor)))


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_painter.update_theme(self)
		queue_redraw()


## Shows the newly loaded commit's `count` files, with its folded groups
## (none when `count` is 0; no selection).
func show_files(count: int) -> void:
	_count = _read_row_count() if count > 0 else 0
	_cache.clear()
	clear_selection()
	cursor = -1
	set_scroll_offset(0.0)
	refresh()


## Reads the rows again after Folded files changed, keeping the cursor's
## file (or group).
func reload() -> void:
	var path: String = path_at(cursor)
	var group: String = group_name(cursor)
	_count = _read_row_count()
	_cache.clear()
	refresh()
	var kept: int = group_row(group) if not group.is_empty() else (
			session.commit_file_index(path) if session != null and not path.is_empty() else -1)
	select_only(kept)
	if kept >= 0:
		scroll_to_row(kept)


func _read_row_count() -> int:
	return session.commit_row_count() if session != null else 0


func _fetch_rows(start: int, count: int) -> Array[Dictionary]:
	return session.commit_files(start, count)


func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
	var data: Dictionary = _cache.get(index, {})
	_painter.draw(self, rect, data)
	_draw_group_line(index, rect, data)


func _get_tooltip(at_position: Vector2) -> String:
	var data: Dictionary = row(row_at(at_position))
	if data.is_empty():
		return ""
	if is_group(data):
		return tr("Folded files: %s") % String(data["name"])
	var lines: PackedStringArray = PackedStringArray([String(data["path"])])
	var rename: String = FileRowPainter.rename_tip(data)
	if not rename.is_empty():
		lines.append(rename)
	var status: String = FileRowPainter.code_name(String(data.get("code", "")))
	if not status.is_empty() and rename.is_empty():
		lines.append(status)
	return "\n".join(lines)
