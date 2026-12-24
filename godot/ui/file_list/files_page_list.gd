class_name FilesPageList
extends VirtualList
## The files of a `FilesPage`: a row each with its status icon, path and the
## lines added and removed, read in slices (`RepoSession.files_page_rows`)
## so a folder of thousands of files stays fast. A click or Enter on a row
## opens its file (`file_chosen`).

signal file_chosen(path: String)

const TYPE: StringName = &"FilesPage"
## Rows fetched beyond each edge of the visible range.
const FETCH_MARGIN: int = 64

var session: RepoSession = null
## The list whose files these are (`FoldingFileList.tree_list`).
var list_id: String = ""
## Which of its rows they belong to (`FoldingFileList.row_key`).
var of: Dictionary = {}
## A folder (`src/app/`) the rows leave out of their paths; "" for none.
var base: String = ""

var _count: int = 0
var _cache: Dictionary[int, Dictionary] = {}
var _painter: FileRowPainter = FileRowPainter.new()
## Widths of the added and removed columns (0: none in the page).
var _added_width: float = 0.0
var _removed_width: float = 0.0
var _hovered: int = -1
var _pressed: int = -1


func _ready() -> void:
	super()
	multi_select = false
	reveals_selection = false
	_painter.update_theme(self)
	row_activated.connect(func(index: int) -> void: _choose(index))
	mouse_exited.connect(func() -> void: _hover(-1))


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_painter.update_theme(self)
		queue_redraw()


## Reads the rows again: `count` files whose lines add up to `additions`
## and `deletions`, the widest their columns get.
func reload(count: int, additions: int, deletions: int) -> void:
	_count = count
	_cache.clear()
	_added_width = _text_width(_added_text(additions))
	_removed_width = _text_width(_removed_text(deletions))
	refresh()


## Back to the top without a cursor (another page).
func reset() -> void:
	select_only(-1)
	_hovered = -1
	_pressed = -1
	set_scroll_offset(0.0)


## A file (see `RepoSession.files_page_rows`), or {}.
func row(index: int) -> Dictionary:
	if index < 0 or index >= _count or session == null:
		return {}
	if not _cache.has(index):
		_fetch(index, 1)
	return _cache.get(index, {})


## Row `index` as drawn: `src/a.gd +12 −3`, for tests.
func row_text(index: int) -> String:
	var data: Dictionary = row(index)
	var parts: PackedStringArray = PackedStringArray([_shown(data).get("label", data.get("path", ""))])
	for part: String in [_added_text(int(data.get("additions", -1))), _removed_text(int(data.get("deletions", -1)))]:
		if not part.is_empty():
			parts.append(part)
	return " ".join(parts)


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
	var rows: Array[Dictionary] = session.files_page_rows(list_id, of, start, count)
	for i: int in rows.size():
		_cache[start + i] = rows[i]


## `data` as the painter takes it: an edited commit's message (Compare's
## Versions mode) goes by its name, a file under `base` by its path from there.
func _shown(data: Dictionary) -> Dictionary:
	var message: bool = bool(data.get("message", false))
	if not message and base.is_empty():
		return data
	var shown: Dictionary = data.duplicate()
	shown["label"] = tr("Message") if message else String(data["path"]).trim_prefix(base)
	if not message:
		shown["original_path"] = String(data.get("original_path", "")).trim_prefix(base)
	return shown


## The width the first `count` rows take in full.
func wanted_width(count: int) -> float:
	var text: float = 0.0
	for index: int in mini(count, _count):
		var data: Dictionary = _shown(row(index))
		var label: String = String(data.get("label", data.get("path", "")))
		var lead: PackedStringArray = FileRowPainter.path_lead(label, String(data.get("original_path", "")))
		text = maxf(text, _text_width(lead[0] + lead[1] + label.get_file()))
	var gap: float = float(get_theme_constant(&"column_gap", TYPE))
	for column: float in [_added_width, _removed_width]:
		if column > 0.0:
			text += column + gap
	return text + float(get_theme_constant(&"code_width", FileRowPainter.THEME_TYPE)) \
			+ 3.0 * float(get_theme_constant(&"padding", FileRowPainter.THEME_TYPE)) + _scroll_bar.get_combined_minimum_size().x


func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
	var data: Dictionary = _cache.get(index, {})
	if data.is_empty():
		return
	if index == _hovered:
		draw_rect(rect, get_theme_color(&"hover_color", TYPE))
	var gap: float = float(get_theme_constant(&"column_gap", TYPE))
	var right: float = rect.end.x - float(get_theme_constant(&"padding", FileRowPainter.THEME_TYPE))
	var left: float = rect.end.x
	for column: Array in [[_removed_width, _removed_text(int(data["deletions"])), &"removed_color"],
			[_added_width, _added_text(int(data["additions"])), &"added_color"]]:
		var width: float = column[0]
		if width <= 0.0:
			continue
		_draw_right(String(column[1]), right, rect, get_theme_color(column[2], TYPE))
		right -= width + gap
		left = right
	_painter.draw(self, Rect2(rect.position, Vector2(left - rect.position.x, rect.size.y)), _shown(data))


func _draw_right(text: String, right: float, rect: Rect2, color: Color) -> void:
	if text.is_empty():
		return
	var font: Font = get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"font_size", &"Label")
	var baseline: float = rect.position.y + (rect.size.y + font.get_ascent(font_size) - font.get_descent(font_size)) / 2.0
	draw_string(font, Vector2(right - _text_width(text), baseline), text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)


func _text_width(text: String) -> float:
	if text.is_empty():
		return 0.0
	return get_theme_font(&"font", &"Label").get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1,
			get_theme_font_size(&"font_size", &"Label")).x


static func _added_text(additions: int) -> String:
	return "+%d" % additions if additions > 0 else ""


static func _removed_text(deletions: int) -> String:
	return "−%d" % deletions if deletions > 0 else ""


## A click opens on release, so what follows it never lands on the diff
## that takes the page's place.
func _gui_input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_hover(row_at(motion.position))
		return
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.button_index == MOUSE_BUTTON_LEFT:
		var index: int = row_at(mouse.position)
		if mouse.pressed:
			_pressed = index
		elif index >= 0 and index == _pressed:
			_choose(index)
		accept_event()
		return
	super(event)
	if mouse != null:
		_hover(row_at(mouse.position))


func _hover(index: int) -> void:
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if index >= 0 else Control.CURSOR_ARROW
	if index != _hovered:
		_hovered = index
		queue_redraw()


func _choose(index: int) -> void:
	_pressed = -1
	var path: String = String(row(index).get("path", ""))
	if not path.is_empty():
		file_chosen.emit(path)


func _get_tooltip(at_position: Vector2) -> String:
	var data: Dictionary = row(row_at(at_position))
	if data.is_empty():
		return ""
	if bool(data.get("message", false)):
		return tr("The commit message changed")
	var rename: String = FileRowPainter.rename_tip(data)
	var second: String = rename if not rename.is_empty() else FileRowPainter.code_name(String(data.get("code", "")))
	return String(data["path"]) + ("\n" + second if not second.is_empty() else "")
