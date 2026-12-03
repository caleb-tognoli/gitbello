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
## Subclasses override `_read_row_count()` and `_fetch_rows()`.

## Rows fetched beyond each edge of the visible range.
const FETCH_MARGIN: int = 64

var session: RepoSession = null
## Whose groups these are: `changes`, `commit` or `compare`.
var fold_list: String = ""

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


## The file of a row ("" for a group's header).
func path_at(index: int) -> String:
	return String(row(index).get("path", ""))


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


## Opens or closes the group whose header is row `index`; the cursor goes
## to the header.
func set_group_open(index: int, open: bool) -> void:
	var data: Dictionary = row(index)
	if not is_group(data) or bool(data.get("open", false)) == open or session == null:
		return
	if not session.set_folded_open(fold_list, String(data["name"]), open):
		return
	_count = _read_row_count()
	_cache.clear()
	refresh()
	select_only(index)
	scroll_to_row(index)
	queue_redraw()


## Whether `at` is on a group header's arrow (any row's arrow column).
func is_on_arrow(at: Vector2) -> bool:
	return _painter.is_on_arrow(Rect2(0.0, 0.0, content_width(), row_height()), at)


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
		if is_group_row(index) and (mouse.double_click or is_on_arrow(mouse.position)):
			grab_focus()
			toggle_group(index)
			accept_event()
			return
	var key: InputEventKey = event as InputEventKey
	if key != null and key.is_pressed() and cursor >= 0 and _fold_key(key):
		accept_event()
		return
	super(event)


func _fold_key(key: InputEventKey) -> bool:
	if key.shift_pressed or key.alt_pressed or key.is_command_or_control_pressed():
		return false
	var data: Dictionary = row(cursor)
	var open: bool = bool(data.get("open", false))
	# Enter only: Space keeps checking a header's files in Changes.
	if is_group(data) and (key.keycode == KEY_ENTER or key.keycode == KEY_KP_ENTER):
		toggle_group(cursor)
		return true
	if key.is_action("ui_right"):
		if not is_group(data):
			return false
		if not open:
			set_group_open(cursor, true)
		elif cursor + 1 < _count:
			select_only(cursor + 1)
			scroll_to_row(cursor)
		return true
	if key.is_action("ui_left"):
		if is_group(data) and open:
			set_group_open(cursor, false)
			return true
		var header: int = header_of(cursor)
		if header >= 0 and header != cursor:
			select_only(header)
			scroll_to_row(header)
			return true
	return false
