class_name FoldingFileList
extends VirtualList
## A file list read from a `RepoSession` in slices around the visible rows,
## with Folded files groups (docs/FOLDED_FILES.md): a group's header row
## (`{kind: "group", name, count, open}`) has the files it folds under it
## while it is open (`folded` rows, drawn indented). Closed groups' files are
## not rows, so Up and Down step over them.
## A click on a header's arrow, a double-click on it, Enter, Right and Left
## open and close its group; Right on an open header goes to its first file,
## Left on a folded file to its header. Each list keeps its groups open for
## the session (`fold_list`).
## Shown as a folder tree (docs/UX.md, "File lists as a tree"), the list
## also has folder rows (`{kind: "folder", block, path, name, depth, open,
## count}`): they open and close the same way and with a plain click anywhere
## on the row (a double-click counts as one), Left on a row goes to the
## folder (or group) above it, and a folder stands for its files
## (`row_paths`). Folders stay closed per list for the session.
## Subclasses override `_read_row_count()` and `_fetch_rows()`.

## Rows fetched beyond each edge of the visible range.
const FETCH_MARGIN: int = 64

var session: RepoSession = null
## Whose groups these are: `changes`, `commit` or `compare`.
var fold_list: String = ""
## Asked before a group or folder closes: called with `(index, close)`
## (index -1: Collapse all folders), it runs `close` to go on (Changes asks
## first about a card's unsaved typing the close would hide). Unset: it
## closes at once.
var before_close: Callable = Callable()

## The rows were read again after a folder or group opened or closed here.
signal rows_reread()

var _count: int = 0
var _cache: Dictionary[int, Dictionary] = {}
var _painter: FileRowPainter = FileRowPainter.new()


## How many rows the session has now.
func _read_row_count() -> int:
	return 0


## Rows `start..start + count` from the session.
func _fetch_rows(_start: int, _count_wanted: int) -> Array[Dictionary]:
	return []


## A row (see the session's rows), or {}.
func row(index: int) -> Dictionary:
	if index < 0 or index >= _count or session == null:
		return {}
	if not _cache.has(index):
		_fetch(index, 1)
	return _cache.get(index, {})


## The file of a row ("" for a group's header or a folder).
func path_at(index: int) -> String:
	var data: Dictionary = row(index)
	return "" if is_folder(data) else String(data.get("path", ""))


## The session's id of this list's tree (`RepoSession.tree_row_paths`):
## `fold_list` unless a subclass names another (a shelf's).
func tree_list() -> String:
	return fold_list


## Whether row `index` is a folder.
func is_folder_row(index: int) -> bool:
	return is_folder(row(index))


## Whether row `index` is a group's header or a folder.
func is_header_row(index: int) -> bool:
	return is_header(row(index))


static func is_folder(data: Dictionary) -> bool:
	return String(data.get("kind", "")) == "folder"


## Whether `data` opens and closes (a group's header or a folder).
static func is_header(data: Dictionary) -> bool:
	return is_group(data) or is_folder(data)


## The files of `rows` in row order, each once: a folder's and a group's
## files (open or not) for theirs.
func row_paths(rows: PackedInt32Array) -> PackedStringArray:
	if rows.is_empty() or session == null:
		return PackedStringArray()
	return session.tree_row_paths(tree_list(), rows)


## The files under the folder at `index` (open or not), in the tree's order.
func folder_paths(index: int) -> PackedStringArray:
	var data: Dictionary = row(index)
	if not is_folder(data) or session == null:
		return PackedStringArray()
	return session.tree_folder_paths(tree_list(), String(data["block"]), String(data["path"]))


## The row of the folder `path` of `block`, or -1.
func folder_row(block: String, path: String) -> int:
	if path.is_empty() or session == null:
		return -1
	return session.tree_folder_row(tree_list(), block, path)


## The row standing for file `path`: its own, or the closed folder's that
## holds it; -1 when it is not listed or a closed group hides it.
func shown_row_of(path: String) -> int:
	if path.is_empty() or session == null:
		return -1
	return session.tree_row_of_path(tree_list(), path)


## What row `index` is, to find it again after the rows change:
## `{group}`, `{block, folder}` or `{path}` ({} for none).
func row_key(index: int) -> Dictionary:
	var data: Dictionary = row(index)
	if is_group(data):
		return {"group": String(data["name"])}
	if is_folder(data):
		return {"block": String(data["block"]), "folder": String(data["path"])}
	var path: String = String(data.get("path", ""))
	return {"path": path} if not path.is_empty() else {}


## The row of `key` (`row_key`) now, or -1; a file in a closed folder finds
## the folder.
func row_of_key(key: Dictionary) -> int:
	if key.has("group"):
		return group_row(String(key["group"]))
	if key.has("folder"):
		return folder_row(String(key["block"]), String(key["folder"]))
	return shown_row_of(String(key.get("path", "")))


## The first file's row (past folders and group headers), or -1.
func first_file_row() -> int:
	for index: int in _count:
		if not is_header(row(index)):
			return index
	return -1


## Whether this list shows as a tree now.
func is_tree() -> bool:
	return Core.list_tree(fold_list)


## The first file under folder row `index` in the tree's order (its card
## comes first in All files), or "".
func first_path_of(index: int) -> String:
	var paths: PackedStringArray = folder_paths(index)
	return paths[0] if not paths.is_empty() else ""


## Opens (Expand all folders) or closes (Collapse all folders) every folder
## the list shows; the cursor stays on its file or folder when still shown.
func set_folders_open(open: bool) -> void:
	if session == null:
		return
	if not open and before_close.is_valid():
		before_close.call(-1, func() -> void: _set_folders_open_now(open))
		return
	_set_folders_open_now(open)


func _set_folders_open_now(open: bool) -> void:
	if session == null:
		return
	var path: String = path_at(cursor)
	var data: Dictionary = row(cursor)
	if not session.set_tree_folders_open(tree_list(), open):
		return
	_reread()
	var kept: int = -1
	if is_folder(data):
		kept = folder_row(String(data["block"]), String(data["path"]))
	elif not path.is_empty():
		kept = shown_row_of(path)
	select_only(kept)
	if kept >= 0:
		scroll_to_row(kept)


## Whether row `index` is a group's header.
func is_group_row(index: int) -> bool:
	return is_group(row(index))


static func is_group(data: Dictionary) -> bool:
	return String(data.get("kind", "")) == "group"


## The group of the header at `index` ("" for a file).
func group_name(index: int) -> String:
	var data: Dictionary = row(index)
	return String(data.get("name", "")) if is_group(data) else ""


## The header row of `group`, or -1.
func group_row(group: String) -> int:
	if group.is_empty() or session == null:
		return -1
	return session.folded_group_row(fold_list, group)


## The files `group` holds, open or not.
func group_paths(group: String) -> PackedStringArray:
	if session == null:
		return PackedStringArray()
	return session.folded_group_paths(fold_list, group)


## Draws the line above a group's header that follows other rows.
func _draw_group_line(index: int, rect: Rect2, data: Dictionary) -> void:
	if index > 0 and is_group(data):
		_painter.draw_group_line(self, rect)


## The header above the folded file at `index` (the row itself for a
## header), or -1.
func header_of(index: int) -> int:
	var data: Dictionary = row(index)
	if is_group(data):
		return index
	if not bool(data.get("folded", false)):
		return -1
	for above: int in range(index - 1, -1, -1):
		if is_group_row(above):
			return above
	return -1


## The folder or group header holding row `index` in a tree (the row above
## it one level up), else the group header of a folded file; -1 at the top.
func parent_of(index: int) -> int:
	var depth: int = int(row(index).get("depth", 0))
	if depth <= 0:
		var header: int = header_of(index)
		return header if header != index else -1
	for above: int in range(index - 1, -1, -1):
		var data: Dictionary = row(above)
		if is_header(data) and int(data.get("depth", 0)) < depth:
			return above
	return -1


## Selects file `path` and scrolls to it, opening `group` (the Folded files
## group holding it, if any) and the closed folders over it. False when no
## row shows it.
func reveal_file(path: String, group: String = "") -> bool:
	if session == null or path.is_empty():
		return false
	var opened: bool = not group.is_empty() and session.set_folded_open(fold_list, group, true)
	if session.reveal_tree_path(tree_list(), path) or opened:
		_reread()
	var index: int = shown_row_of(path)
	if index < 0:
		return false
	select_only(index)
	scroll_to_row(index)
	return true


## Opens or closes the group or folder of row `index`; the cursor goes to
## it. Closing asks `before_close` first, when set.
func set_group_open(index: int, open: bool) -> void:
	var data: Dictionary = row(index)
	if not is_header(data) or bool(data.get("open", false)) == open or session == null:
		return
	if not open and before_close.is_valid():
		before_close.call(index, func() -> void: _set_group_open_now(index, open))
		return
	_set_group_open_now(index, open)


func _set_group_open_now(index: int, open: bool) -> void:
	var data: Dictionary = row(index)
	if not is_header(data) or bool(data.get("open", false)) == open or session == null:
		return
	var changed: bool = session.set_tree_folder_open(tree_list(), String(data["block"]), String(data["path"]), open) \
			if is_folder(data) else session.set_folded_open(fold_list, String(data["name"]), open)
	if not changed:
		return
	_reread()
	select_only(index)
	scroll_to_row(index)
	queue_redraw()


## Reads the rows again after a folder or group changed here.
func _reread() -> void:
	_count = _read_row_count()
	_cache.clear()
	refresh()
	rows_reread.emit()


## Whether `at` is on the arrow of the header (group or folder) under it.
func is_on_arrow(at: Vector2) -> bool:
	return _painter.is_on_arrow(Rect2(0.0, 0.0, content_width(), row_height()), at,
			int(row(row_at(at)).get("depth", 0)))


func toggle_group(index: int) -> void:
	set_group_open(index, not bool(row(index).get("open", false)))


func _get_row_count() -> int:
	return _count


func _prepare_rows(first: int, count: int) -> void:
	for index: int in range(first, first + count):
		if not _cache.has(index):
			var start: int = maxi(0, first - FETCH_MARGIN)
			_cache.clear()
			_fetch(start, first + count + FETCH_MARGIN - start)
			return


func _fetch(start: int, count: int) -> void:
	if session == null:
		return
	var rows: Array[Dictionary] = _fetch_rows(start, count)
	for i: int in rows.size():
		_cache[start + i] = rows[i]


func _gui_input(event: InputEvent) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_LEFT:
		var index: int = row_at(mouse.position)
		if is_header(row(index)) and (mouse.double_click or is_on_arrow(mouse.position) or _opens_on(index, mouse)):
			grab_focus()
			# A folder's first click toggled it: the second leaves it so.
			if not (mouse.double_click and is_folder_row(index)):
				toggle_group(index)
			accept_event()
			return
	var key: InputEventKey = event as InputEventKey
	if key != null and key.is_pressed() and cursor >= 0 and _fold_key(key):
		accept_event()
		return
	super(event)


## Whether a click anywhere on row `index` opens or closes it: a folder's,
## unless Ctrl or Shift extends the selection.
func _opens_on(index: int, mouse: InputEventMouseButton) -> bool:
	return is_folder_row(index) and not mouse.shift_pressed and not mouse.is_command_or_control_pressed()


func _fold_key(key: InputEventKey) -> bool:
	if key.shift_pressed or key.alt_pressed or key.is_command_or_control_pressed():
		return false
	var data: Dictionary = row(cursor)
	var open: bool = bool(data.get("open", false))
	var header: bool = is_header(data)
	# Enter only: Space keeps checking a header's files in Changes.
	if header and (key.keycode == KEY_ENTER or key.keycode == KEY_KP_ENTER):
		toggle_group(cursor)
		return true
	if key.is_action("ui_right"):
		if not header:
			return false
		if not open:
			set_group_open(cursor, true)
		elif cursor + 1 < _count:
			select_only(cursor + 1)
			scroll_to_row(cursor)
		return true
	if key.is_action("ui_left"):
		if header and open:
			set_group_open(cursor, false)
			return true
		var parent: int = parent_of(cursor)
		if parent >= 0:
			select_only(parent)
			scroll_to_row(parent)
			return true
	return false
