class_name SearchResultsList
extends VirtualList
## Search's results (`RepoSession.repo_search_rows`, fetched for a window
## around the visible rows): a header row per file (a fold arrow, then the
## file drawn as the file lists draw it by `FileRowPainter`: its status icon
## when it has local changes (an unchanged file's folder starts in the icon's
## place), the folder muted, the name, the letters matching by name tinted;
## the number of matches at the right edge; a file that matches only by
## name has neither arrow nor count), then, unless the file is folded, its
## matching lines (the
## line number, the text with its leading blanks dropped and every match
## tinted, "…" where the core clipped the line) and the context lines around
## them, muted, a dashed line between groups that do not follow each other.
##
## Up and Down walk the matching lines and stop on the header of a file
## whose name matches or that is folded; Left folds the file of the line the
## cursor is on, Right opens a folded one. Clicking a header folds or opens
## its file (one matching only by name has nothing to fold); clicking a
## context line selects its match. Enter or a double-click on a line emits
## `line_activated` with that line's number, on a header matching by name
## `name_activated`. Colours and sizes come from the
## `SearchResults` theme type, the file rows' from `ChangeList`.
##
## While `replacing` (Search's replace row is open), each match is struck
## through with its replacement after it (`new_ranges`), the hovered line
## shows a Replace button at its right edge and the hovered file's header one
## in its count's place (`replace_requested`), and Enter on a line replaces
## it instead of opening File history.

## The cursor moved onto matching line `line` (its index among the results).
signal line_selected(line: int)
## Fold (hide the lines of) or open the file at `path`.
signal fold_requested(path: String, folded: bool)
## Enter or a double-click on matching line `line`, or on a context line
## of it; `number` is the clicked line's (1-based).
signal line_activated(line: int, number: int)
## The cursor moved onto the header of file `file` (at `path`).
signal header_selected(file: int, path: String)
## The cursor moved onto the header of file `file`, whose name matches.
signal name_selected(file: int)
## Enter or a double-click on the header of file `file`, whose name matches.
signal name_activated(file: int)
## Replace matching line `index` (`scope` "line": Enter or its button while
## `replacing`) or every listed match of file `index` ("file": its header's
## button), in the file at `path`.
signal replace_requested(scope: String, index: int, path: String)

const RESULTS_THEME_TYPE: StringName = &"SearchResults"
const FETCH_MARGIN: int = 64

var session: RepoSession = null
## The path chips alone list files: no lines under them, so no fold arrows.
var files_only: bool = false
## Matches show their replacement and rows their Replace button.
var replacing: bool = false:
	set(value):
		if value != replacing:
			replacing = value
			queue_redraw()

var _count: int = 0
var _rows: Dictionary[int, Dictionary] = {}
var _font: Font = null
var _font_size: int = 0
var _mono: Font = null
var _mono_size: int = 0
var _padding: float = 0.0
var _indent: float = 0.0
var _gap: float = 0.0
var _icon_size: float = 0.0
var _number_width: float = 0.0
var _colors: Dictionary[StringName, Color] = {}
var _char_width: float = 0.0
var _painter: FileRowPainter = FileRowPainter.new()
## The file rows' padding (`ChangeList`), which the painter adds at both ends.
var _file_padding: float = 0.0
## The width of the file rows' status icon column (`ChangeList`).
var _code_width: float = 0.0
var _button_size: float = 0.0
## The row under the mouse (-1 for none) and the mouse's position.
var _hovered: int = -1
var _mouse: Vector2 = Vector2(-1, -1)


func _init() -> void:
	super()
	multi_select = false
	draws_unfocused_cursor = true


func _ready() -> void:
	super()
	_update_theme()
	mouse_exited.connect(func() -> void: _set_hovered(-1, Vector2(-1, -1)))


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_update_theme()
		queue_redraw()


## Reads the rows again (the results, their folds or the selection changed).
func reload(row_total: int) -> void:
	_count = row_total
	_rows.clear()
	refresh()


func _get_row_count() -> int:
	return _count


## Row `row`'s dictionary (see `RepoSession.repo_search_rows`), or empty.
func row_data(row: int) -> Dictionary:
	if row < 0 or row >= _count:
		return {}
	if not _rows.has(row):
		_fetch(maxi(0, row - FETCH_MARGIN), FETCH_MARGIN * 2)
	return _rows.get(row, {})


## Whether `row` is a file's header.
func is_file_row(row: int) -> bool:
	return String(row_data(row).get("kind", "")) == "file"


## Whether `row` is the header of a file whose name is a result (it matches,
## or the path chips alone list it).
func is_name_row(row: int) -> bool:
	var data: Dictionary = row_data(row)
	return String(data.get("kind", "")) == "file" and bool(data.get("named", false))


## The matching line of `row` (its index among the results; a context
## line's is the match it goes with), -1 for a header.
func line_at(row: int) -> int:
	var data: Dictionary = row_data(row)
	return int(data.get("line", -1)) if String(data.get("kind", "")) in ["line", "context"] else -1


## The line number of `row` (1-based), 0 for a header.
func number_at(row: int) -> int:
	return int(row_data(row).get("number", 0))


## The path of `row`'s file ("" past the rows).
func path_at(row: int) -> String:
	return String(row_data(row).get("path", ""))


## Puts the cursor on `row` without saying so.
func put_cursor(row: int) -> void:
	set_block_signals(true)
	select_only(row)
	set_block_signals(false)


func _prepare_rows(first: int, count: int) -> void:
	for row: int in range(first, first + count):
		if not _rows.has(row):
			var start: int = maxi(0, first - FETCH_MARGIN)
			_fetch(start, first + count + FETCH_MARGIN - start)
			return


func _fetch(start: int, count: int) -> void:
	if session == null:
		return
	if _rows.size() > FETCH_MARGIN * 8:
		_rows.clear()
	var fetched: Array[Dictionary] = session.repo_search_rows(start, count)
	for i: int in fetched.size():
		_rows[start + i] = fetched[i]


# --- Drawing --------------------------------------------------------------------

func _draw_row(row: int, rect: Rect2, _selected_row: bool) -> void:
	var data: Dictionary = _rows.get(row, {})
	if data.is_empty():
		return
	var kind: String = String(data.get("kind", ""))
	if kind == "file":
		_draw_file(data, rect, row)
		return
	if bool(data.get("gap", false)):
		_draw_gap(rect)
	if kind == "context":
		_draw_context(data, rect)
	else:
		_draw_line(data, rect, row)


## Whether `row` shows its Replace button: hovered while replacing, a
## matching line or the header of a file with matching lines.
func shows_replace_button(row: int) -> bool:
	if not replacing or row != _hovered:
		return false
	var data: Dictionary = row_data(row)
	var kind: String = String(data.get("kind", ""))
	return kind == "line" or (kind == "file" and not bool(data.get("name_only", false)))


## Where row `row`'s Replace button is, in the list's coordinates.
func replace_button_rect(row: int) -> Rect2:
	var top: float = row_top(row) - scroll_offset()
	return Rect2(content_width() - _padding - _button_size, top + (row_extent(row) - _button_size) / 2.0,
			_button_size, _button_size)


## Draws the Replace button of `row` (Replace in file on a header) and
## returns its left edge.
func _draw_replace_button(row: int, file: bool) -> float:
	var button: Rect2 = replace_button_rect(row)
	if _on_button(row, _mouse):
		draw_rect(button.grow(2.0), _colors[&"button_hover_bg"])
	draw_texture_rect(AppTheme.tintable_icon(&"ReplaceAll" if file else &"Replace"), button, false,
			_colors[&"button_color"])
	return button.position.x


func _draw_file(data: Dictionary, rect: Rect2, row: int) -> void:
	var x: float = rect.position.x + _padding
	var center: float = rect.get_center().y
	var right: float = rect.end.x - _padding
	# A file matching only by name has no lines to fold or count; it keeps the
	# arrow's column so the names line up, unless every row is a file alone.
	if not bool(data.get("name_only", false)):
		var arrow: Texture2D = AppTheme.icon(&"GuiTreeArrowRight" if bool(data.get("folded", false)) else &"GuiTreeArrowDown")
		draw_texture_rect(arrow, Rect2(x, center - _icon_size / 2.0, _icon_size, _icon_size), false,
				_colors[&"arrow_color"])
	if shows_replace_button(row):
		# Replace in file takes the count's place while hovered.
		right = _draw_replace_button(row, true) - _gap * 2.0
	elif not bool(data.get("name_only", false)):
		var count_text: String = SearchView.thousands(int(data.get("matches", 0)))
		var count_width: float = _font.get_string_size(count_text, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size).x
		var baseline: float = _baseline(rect, _font, _font_size)
		draw_string(_font, Vector2(right - count_width, baseline), count_text, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size,
				_colors[&"count_color"])
		right -= count_width + _gap * 2.0
	if not files_only:
		x += _icon_size + _gap
	if right <= x:
		return
	# The status icon, the muted folder and the name, as the file lists draw them.
	# An unchanged file leaves no empty icon column: its path starts there.
	var code: String = String(data.get("code", ""))
	var start: float = x - _file_padding - (_code_width if code.is_empty() else 0.0)
	var file_rect: Rect2 = Rect2(start, rect.position.y, right - start + _file_padding, rect.size.y)
	_painter.draw(self, file_rect, {"path": data.get("path", ""), "original_path": data.get("original_path", ""),
			"code": data.get("code", ""), "marks": data.get("name_ranges", PackedInt32Array()),
			"mark_color": _colors[&"match_bg"], "unsaved": bool(data.get("dirty", false))})


## The dashed line above a group of lines that does not follow the one
## above it, from the line numbers to the right edge.
func _draw_gap(rect: Rect2) -> void:
	var left: float = rect.position.x + _padding + _indent
	var y: float = rect.position.y + 0.5
	draw_dashed_line(Vector2(left, y), Vector2(rect.end.x - _padding, y), _colors[&"gap_color"], 1.0, 3.0)


func _draw_context(data: Dictionary, rect: Rect2) -> void:
	var left: float = rect.position.x + _padding + _indent
	var baseline: float = _baseline(rect, _mono, _mono_size)
	var number: String = str(int(data.get("number", 0)))
	var number_width: float = _mono.get_string_size(number, HORIZONTAL_ALIGNMENT_LEFT, -1, _mono_size).x
	draw_string(_mono, Vector2(left + _number_width - number_width, baseline), number, HORIZONTAL_ALIGNMENT_LEFT, -1,
			_mono_size, _colors[&"context_number_color"])
	var x: float = left + _number_width + _gap * 1.5
	var right: float = rect.end.x - _padding
	var chars: int = int((right - x) / _char_width) if _char_width > 0.0 else 0
	if chars <= 0:
		return
	# Its leading blanks dropped, as the matches drop theirs.
	var text: String = String(data.get("text", "")).lstrip(" \t")
	if bool(data.get("cut_end", false)):
		text += "…"
	if text.length() > chars:
		text = text.substr(0, maxi(0, chars - 1)) + "…"
	draw_string(_mono, Vector2(x, baseline), text, HORIZONTAL_ALIGNMENT_LEFT, -1, _mono_size, _colors[&"context_color"])


func _draw_line(data: Dictionary, rect: Rect2, row: int) -> void:
	var left: float = rect.position.x + _padding + _indent
	var baseline: float = _baseline(rect, _mono, _mono_size)
	var number: String = str(int(data.get("number", 0)))
	var number_width: float = _mono.get_string_size(number, HORIZONTAL_ALIGNMENT_LEFT, -1, _mono_size).x
	draw_string(_mono, Vector2(left + _number_width - number_width, baseline), number, HORIZONTAL_ALIGNMENT_LEFT, -1,
			_mono_size, _colors[&"number_color"])
	var x: float = left + _number_width + _gap * 1.5
	var right: float = rect.end.x - _padding
	if shows_replace_button(row):
		right = _draw_replace_button(row, false) - _gap
	var chars: int = int((right - x) / _char_width) if _char_width > 0.0 else 0
	var shown: Dictionary = shown_text(data, chars)
	var text: String = String(shown["text"])
	var ranges: PackedInt32Array = shown["ranges"]
	var old_bg: Color = _colors[&"replace_old_bg"] if replacing else _colors[&"match_bg"]
	_tint_ranges(ranges, x, right, rect, old_bg)
	_tint_ranges(shown["new_ranges"], x, right, rect, _colors[&"replace_new_bg"])
	if _char_width <= 0.0:
		chars = text.length()
	if chars <= 0:
		return
	var cut: bool = text.length() > chars
	if cut:
		text = text.substr(0, maxi(0, chars - 1)) + "…"
	draw_string(_mono, Vector2(x, baseline), text, HORIZONTAL_ALIGNMENT_LEFT, -1, _mono_size, _colors[&"text_color"])
	if replacing:
		# Through the old text, over its letters.
		var middle: float = roundf(baseline - _mono.get_ascent(_mono_size) * 0.3) + 0.5
		for i: int in range(0, ranges.size() - 1, 2):
			var from: float = x + ranges[i] * _char_width
			var to: float = minf(x + ranges[i + 1] * _char_width, right)
			if to > from:
				draw_line(Vector2(from, middle), Vector2(to, middle), _colors[&"strike_color"], 1.0)


## Tints the columns `ranges` of a line drawn from `x`.
func _tint_ranges(ranges: PackedInt32Array, x: float, right: float, rect: Rect2, color: Color) -> void:
	for i: int in range(0, ranges.size() - 1, 2):
		var from: float = x + ranges[i] * _char_width
		var to: float = minf(x + ranges[i + 1] * _char_width, right)
		if to > from and from < right:
			draw_rect(Rect2(from, rect.position.y + 2.0, to - from, rect.size.y - 4.0), color)


## What a line row shows: `{text, ranges, new_ranges}`, its leading blanks
## dropped (the ranges moved with it) and "…" before a line the core clipped and after one
## it cut short. Within `width` characters (0: any), text before a first match
## that would end past the edge is dropped behind a "…" too.
static func shown_text(data: Dictionary, width: int = 0) -> Dictionary:
	var text: String = String(data.get("text", ""))
	var ranges: PackedInt32Array = (data.get("ranges", PackedInt32Array()) as PackedInt32Array).duplicate()
	var new_ranges: PackedInt32Array = (data.get("new_ranges", PackedInt32Array()) as PackedInt32Array).duplicate()
	var lead: int = 0
	while lead < text.length() and (text[lead] == " " or text[lead] == "\t"):
		lead += 1
	# Never past the first match.
	if ranges.size() >= 2:
		lead = mini(lead, ranges[0])
	# A match past the edge: keep a third of the row before it.
	var clipped: bool = bool(data.get("clipped", false))
	if width > 0 and ranges.size() >= 2:
		var room: int = width - 1
		# The first match's replacement shows with it.
		var first_end: int = ranges[1]
		if new_ranges.size() >= 2 and new_ranges[0] == ranges[1]:
			first_end = new_ranges[1]
		if first_end - lead + (1 if clipped else 0) > room:
			lead = maxi(lead, ranges[0] - floori(room / 3.0) + 1)
			clipped = true
	var shift: int = -lead
	text = text.substr(lead)
	if clipped:
		text = "…" + text
		shift += 1
	if bool(data.get("cut_end", false)):
		text += "…"
	for i: int in ranges.size():
		ranges[i] = maxi(0, ranges[i] + shift)
	for i: int in new_ranges.size():
		new_ranges[i] = maxi(0, new_ranges[i] + shift)
	return {"text": text, "ranges": ranges, "new_ranges": new_ranges}


func _baseline(rect: Rect2, font: Font, font_size: int) -> float:
	return roundf(rect.position.y + (rect.size.y + font.get_ascent(font_size) - font.get_descent(font_size)) / 2.0)


func _update_theme() -> void:
	_font = get_theme_font(&"font", &"Label")
	_font_size = get_theme_font_size(&"font_size", &"Label")
	_mono = get_theme_font(&"font", &"DiffView")
	_mono_size = get_theme_font_size(&"font_size", RESULTS_THEME_TYPE)
	_char_width = _mono.get_char_size(ord("M"), _mono_size).x
	_padding = float(get_theme_constant(&"padding", RESULTS_THEME_TYPE))
	_indent = float(get_theme_constant(&"indent", RESULTS_THEME_TYPE))
	_gap = float(get_theme_constant(&"gap", RESULTS_THEME_TYPE))
	_icon_size = float(get_theme_constant(&"icon_size", RESULTS_THEME_TYPE))
	_number_width = _char_width * float(get_theme_constant(&"number_chars", RESULTS_THEME_TYPE))
	_button_size = float(get_theme_constant(&"button_size", RESULTS_THEME_TYPE))
	for color_name: StringName in [&"path_color", &"dir_color", &"count_color", &"arrow_color", &"number_color",
			&"text_color", &"match_bg", &"context_color", &"context_number_color", &"gap_color",
			&"replace_old_bg", &"replace_new_bg", &"strike_color", &"button_color", &"button_hover_bg"]:
		_colors[color_name] = get_theme_color(color_name, RESULTS_THEME_TYPE)
	_painter.update_theme(self)
	_file_padding = float(get_theme_constant(&"padding", FileRowPainter.THEME_TYPE))
	_code_width = float(get_theme_constant(&"code_width", FileRowPainter.THEME_TYPE))


# --- Input ----------------------------------------------------------------------

func _gui_input(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key != null and key.pressed and _count > 0 and _on_key(key):
		accept_event()
		return
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_set_hovered(row_at(motion.position), motion.position)
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_LEFT:
		var row: int = row_at(mouse.position)
		grab_focus()
		if row < 0:
			accept_event()
			return
		_set_hovered(row, mouse.position)
		if shows_replace_button(row) and _on_button(row, mouse.position):
			_move_to(row)
			_request_replace(row)
			accept_event()
			return
		if is_file_row(row):
			if mouse.double_click and is_name_row(row):
				name_activated.emit(int(row_data(row).get("file", -1)))
			elif not mouse.double_click:
				_move_to(row)
				if not bool(row_data(row).get("name_only", false)):
					_toggle_fold(row)
		elif mouse.double_click:
			line_activated.emit(line_at(row), number_at(row))
		else:
			_move_to(row)
		accept_event()
		return
	super(event)


## Handles the list's keys; returns whether it used `key`.
func _on_key(key: InputEventKey) -> bool:
	if key.is_action("ui_up") or key.is_action("ui_down"):
		var step: int = -1 if key.is_action("ui_up") else 1
		var row: int = _next_stop(cursor, step)
		if row >= 0:
			_move_to(row)
		return true
	if key.is_action("ui_home") or key.is_action("ui_end"):
		var start: int = -1 if key.is_action("ui_home") else _count
		var row: int = _next_stop(start, 1 if key.is_action("ui_home") else -1)
		if row >= 0:
			_move_to(row)
		return true
	if key.is_action("ui_left") and not key.alt_pressed and cursor >= 0:
		var header: int = _header_of(cursor)
		if header >= 0 and not bool(row_data(header).get("folded", false)):
			_move_to(header)
			fold_requested.emit(path_at(header), true)
		return true
	if key.is_action("ui_right") and not key.alt_pressed and cursor >= 0 and is_file_row(cursor):
		if bool(row_data(cursor).get("folded", false)):
			fold_requested.emit(path_at(cursor), false)
		return true
	if key.is_action("ui_accept", true) and cursor >= 0:
		if replacing and String(row_data(cursor).get("kind", "")) == "line":
			_request_replace(cursor)
		elif is_name_row(cursor):
			name_activated.emit(int(row_data(cursor).get("file", -1)))
		elif is_file_row(cursor):
			_toggle_fold(cursor)
		else:
			line_activated.emit(line_at(cursor), number_at(cursor))
		return true
	return false


## The next row the cursor stops on from `from` going `step` (a line, or
## the header of a file folded or matching by name), -1 at the end.
func _next_stop(from: int, step: int) -> int:
	var row: int = from + step
	while row >= 0 and row < _count:
		var data: Dictionary = row_data(row)
		if String(data.get("kind", "")) == "line" or bool(data.get("folded", false)) or is_name_row(row):
			return row
		row += step
	return -1


## The header row of `row`'s file.
func _header_of(row: int) -> int:
	var at: int = row
	while at >= 0 and not is_file_row(at):
		at -= 1
	return at


## Replace on `row`: its line, or a header's whole file.
func _request_replace(row: int) -> void:
	if is_file_row(row):
		replace_requested.emit("file", int(row_data(row).get("file", -1)), path_at(row))
	else:
		replace_requested.emit("line", line_at(row), path_at(row))


func _set_hovered(row: int, at: Vector2) -> void:
	var changed: bool = row != _hovered or _on_button(row, at) != _on_button(_hovered, _mouse)
	_hovered = row
	_mouse = at
	if changed and replacing:
		queue_redraw()


func _on_button(row: int, at: Vector2) -> bool:
	return row >= 0 and replace_button_rect(row).grow(2.0).has_point(at)


func _get_tooltip(at_position: Vector2) -> String:
	var row: int = row_at(at_position)
	if not shows_replace_button(row) or not _on_button(row, at_position):
		return ""
	return tr("Replace in file") if is_file_row(row) else TooltipCard.text_for(tr("Replace"), "Enter")


func _toggle_fold(row: int) -> void:
	fold_requested.emit(path_at(row), not bool(row_data(row).get("folded", false)))


func _move_to(row: int) -> void:
	put_cursor(row)
	scroll_to_row(row)
	var line: int = line_at(row)
	if line >= 0:
		line_selected.emit(line)
	elif is_name_row(row):
		name_selected.emit(int(row_data(row).get("file", -1)))
	elif is_file_row(row):
		var data: Dictionary = row_data(row)
		header_selected.emit(int(data.get("file", -1)), String(data.get("path", "")))
