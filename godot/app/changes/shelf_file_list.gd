class_name ShelfFileList
extends FoldingFileList
## The selected shelf's files (`RepoSession.shelf_rows()`), painted like the
## History file list and read in slices around the visible rows. Shown as a
## tree (`Core.list_tree("shelf")`), its folders stay closed across shelves.

## The row under the cursor changed (empty `path` on a folder or none).
signal current_changed(path: String)

## The shelf whose files these are ("" for none).
var oid: String = ""


func _ready() -> void:
	super()
	fold_list = "shelf"
	_painter.update_theme(self)
	selection_changed.connect(func() -> void: current_changed.emit(path_at(cursor)))


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_painter.update_theme(self)
		queue_redraw()


## The session's id of this list's tree: `shelf:<oid>`.
func tree_list() -> String:
	return "shelf:%s" % oid


## Shows shelf `shelf_oid`'s loaded files with the cursor on `selected_path`
## (on the first file when it is not there).
func show_shelf(shelf_oid: String, selected_path: String = "") -> void:
	oid = shelf_oid
	_count = _read_row_count()
	_cache.clear()
	refresh()
	var selected: int = shown_row_of(selected_path)
	select_only(selected if selected >= 0 else first_file_row())


## No files (no shelf selected, or its files are loading).
func clear_files() -> void:
	oid = ""
	_count = 0
	_cache.clear()
	cursor = -1
	clear_selection()
	set_scroll_offset(0.0)
	refresh()


## Reads the rows again (the tree changed), the cursor kept on its file or
## folder.
func reload() -> void:
	var key: Dictionary = row_key(cursor)
	_count = _read_row_count()
	_cache.clear()
	refresh()
	var kept: int = row_of_key(key)
	select_only(kept)
	if kept >= 0:
		scroll_to_row(kept)


## Puts the cursor on `path`'s row, or on the closed folder holding it;
## with `reveal`, opens that folder first. Whether a row stands for it.
func choose_path(path: String, reveal: bool = false) -> bool:
	if reveal and session != null and session.reveal_tree_path(tree_list(), path):
		_reread()
	var index: int = shown_row_of(path)
	if index < 0:
		return false
	select_only(index)
	return true


func _read_row_count() -> int:
	return session.shelf_row_count(oid) if session != null and not oid.is_empty() else 0


func _fetch_rows(start: int, count: int) -> Array[Dictionary]:
	return session.shelf_rows(oid, start, count)


func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
	_painter.draw(self, rect, _cache.get(index, {}))


func _get_tooltip(at: Vector2) -> String:
	var data: Dictionary = row(row_at(at))
	if data.is_empty():
		return ""
	if is_folder(data):
		return FileRowPainter.folder_tip(data)
	var rename: String = FileRowPainter.rename_tip(data)
	var path: String = String(data.get("path", ""))
	return path if rename.is_empty() else "%s\n%s" % [path, rename]
