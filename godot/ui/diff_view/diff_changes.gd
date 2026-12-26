class_name DiffChanges
extends RefCounted
## The change marks of a `DiffView` that shows a whole file (the Files view):
## what its text changed since the last commit (`RepoSession.files_changes`).
##
## A lane at the gutter's left edge has a bar beside lines that were added or
## changed and a triangle between lines where some were removed; the rows say
## which (`mark`, `change`, `above`, `below`). A click on a mark opens its
## change: a row with Discard and × (`DiffView.KIND_BAR`), then the old lines,
## above the new ones, which are tinted. One change is open at a time and it
## follows the typing. The open change's rows are not the file's: `row_of_line`
## and `line_of_row` go between the two, and the caret, a selection begun in
## the text and Ctrl+A leave them out.
##
## The view reads the open change when its rows are read again
## (`rows_replaced`) and keeps the place on screen of the line clicked, or of
## the caret's (`hold_place`).

## `_held` when nothing keeps its place: the rows after it move up instead.
const HOLD_NONE: int = -2
## How far a triangle reaches from its line, over the row's height, and its
## least and most.
const TRIANGLE_SHARE: float = 0.28
const TRIANGLE_LEAST: float = 3.0
const TRIANGLE_MOST: float = 6.0
const COLORS: Dictionary[String, StringName] = {
	"added": &"added_mark", "changed": &"changed_mark", "removed": &"removed_mark",
}

var session: RepoSession = null
## Shows the file's rows again, now (set by the Files view).
var refresh: Callable = Callable()

var _view: DiffView = null
## `RepoSession.files_changes()` when the rows were read, and before.
var _info: Dictionary = {}
var _was: Dictionary = {}
## The line (from 0) that keeps its place when the rows change next, -1 for
## the caret's or the first one on screen.
var _held: int = -1
var _anchor: int = 0
var _offset: float = 0.0
## The rows change because a change opens: its row comes into view.
var _opening: bool = false
## Where the view was after the last step without a caret; other scrolling
## makes the next one start from the middle of the view.
var _stepped_to: float = -1.0
## The change whose mark is under the mouse, or -1, and the open one's button
## (`discard`, `close` or "").
var _hot: int = -1
var _button: String = ""
## The open change while one of its buttons is asked about or runs: what
## `at_caret` says then, wherever the caret is. -1 otherwise.
var _aimed: int = -1


func _init(view: DiffView) -> void:
	_view = view


## How many changes the text shown has.
func count() -> int:
	return int(_info.get("count", 0))


## The open change, or -1.
func open_index() -> int:
	return int(_info.get("open", -1))


## The change last gone to or opened, or -1.
func current() -> int:
	return int(session.files_changes()["current"]) if session != null else -1


# --- Rows and lines -------------------------------------------------------------


## The open change's first row, -1 without one.
func bar_row() -> int:
	return _bar_of(_info)


static func _bar_of(info: Dictionary) -> int:
	return int(info["after"]) if int(info.get("open", -1)) >= 0 else -1


## The rows an open change adds.
static func _rows_of(info: Dictionary) -> int:
	return int(info["old_count"]) + 1 if int(info.get("open", -1)) >= 0 else 0


## Whether `row` is the open change's (its buttons or an old line).
func is_extra(row: int) -> bool:
	return _is_extra(_info, row)


static func _is_extra(info: Dictionary, row: int) -> bool:
	var bar: int = _bar_of(info)
	return bar >= 0 and row >= bar and row < bar + _rows_of(info)


## Whether `row` is an old line.
func is_old(row: int) -> bool:
	return is_extra(row) and row > bar_row()


## The row of the text's line `line` (from 0).
func row_of_line(line: int) -> int:
	return line + _above(_info, line)


static func _above(info: Dictionary, line: int) -> int:
	var bar: int = _bar_of(info)
	return _rows_of(info) if bar >= 0 and line >= bar else 0


## The line (from 0) that `row` shows; for an open change's rows, the one they
## stand above (the last line at the text's end).
func line_of_row(row: int) -> int:
	return _line_of(_info, row, _view.row_count())


static func _line_of(info: Dictionary, row: int, rows: int) -> int:
	var bar: int = _bar_of(info)
	if bar < 0 or row < bar:
		return row
	var line: int = bar if _is_extra(info, row) else row - _rows_of(info)
	return mini(line, maxi(0, rows - _rows_of(info) - 1))


## The first row at `row` or after it (before it going up) that is not an open
## change's.
func past_open(row: int, down: bool) -> int:
	if not is_extra(row):
		return row
	return bar_row() + _rows_of(_info) if down else bar_row() - 1


## The line at the top of the view, with the part of it scrolled past.
func top_line() -> float:
	var rows: float = _view.scroll_offset() / _view.row_height()
	var bar: int = bar_row()
	if bar < 0 or rows <= bar:
		return rows
	return maxf(bar, rows - _rows_of(_info))


## Scrolls so that `line` (`top_line`) is at the top.
func scroll_to_line(line: float) -> void:
	_view.set_scroll_offset((line + _above(_info, floori(line))) * _view.row_height())


## Where a selection from `from` ends when it is taken to `to`: one begun in
## the old lines stays in them, any other one ends before or after them.
func clamped(from: Vector2i, to: Vector2i) -> Vector2i:
	if is_old(from.x):
		var first: int = bar_row() + 1
		var last: int = bar_row() + _rows_of(_info) - 1
		if to.x < first:
			return Vector2i(first, 0)
		return Vector2i(last, _view.row_length(last)) if to.x > last else to
	if not is_extra(to.x):
		return to
	if to.x > from.x:
		var above: int = bar_row() - 1
		return Vector2i(above, _view.row_length(above)) if above >= 0 else from
	var below: int = past_open(to.x, true)
	return Vector2i(below, 0) if below < _view.row_count() else from


## Whether `row` is left out of a selection between rows `from` and `to`.
func leaves_out(row: int, from: int, to: int) -> bool:
	return is_extra(row) and not (is_old(from) and is_old(to))


## Where the arrow keys take the selected line from `from` instead of `to`:
## past the open change's rows, or inside its old lines.
func stepped_over(from: int, to: int) -> int:
	if not is_extra(to) or (is_old(from) and is_old(to)):
		return to
	var past: int = past_open(to, to > from)
	return past if past >= 0 and past < _view.row_count() else from


# --- The rows change --------------------------------------------------------------


## The view is about to read its rows again: takes the open change they have.
## Whether other rows show the same lines now.
func rows_replaced(keep: bool) -> bool:
	_was = _info
	_info = session.files_changes() if session != null else {}
	_offset = _view.target_scroll_offset()
	_anchor = _held if _held != -1 else _line_on_screen()
	var moved: bool = _bar_of(_was) != _bar_of(_info) or _rows_of(_was) != _rows_of(_info)
	if not keep:
		_held = -1
		_hot = -1
		_button = ""
		_stepped_to = -1.0
	return moved


## The caret's line while it is on screen, else the first one there.
func _line_on_screen() -> int:
	var height: float = _view.row_height()
	var rows: int = _view.row_count()
	if _view.is_editing():
		var line: int = _view.editor.caret().x
		var top: float = (line + _above(_was, line)) * height - _offset
		if top >= 0.0 and top + height <= _view.size.y:
			return line
	return _line_of(_was, ceili(_offset / height), rows)


## The row that shows what row `row` showed before the rows changed.
func moved_row(row: int, rows_before: int) -> int:
	if row < 0 or (is_old(row) and _is_extra(_was, row) and int(_was["open"]) == open_index()):
		return row
	return row_of_line(_line_of(_was, row, rows_before))


## The rows changed: the line that keeps its place is scrolled back to it.
func hold_place() -> void:
	var line: int = _anchor
	_held = -1
	var height: float = _view.row_height()
	var offset: float = _offset
	if line >= 0:
		offset += (_above(_info, line) - _above(_was, line)) * height
	if _opening and bar_row() >= 0:
		offset = minf(offset, bar_row() * height)
	_opening = false
	_view.set_scroll_offset(offset)


func _refresh() -> void:
	if refresh.is_valid():
		refresh.call()


# --- Opening, stepping, putting back ----------------------------------------------


## Opens change `index`, or closes it when it is the open one; `line` (from
## 0) keeps its place on screen, the caret's without one.
func toggle(index: int, line: int = -1) -> void:
	if index == open_index():
		close(line)
		return
	_held = line
	_opening = true
	if session != null and session.files_open_change(index):
		_refresh()
	_opening = false
	_held = -1


## Closes the open change; whether there was one. The keys go back to the
## text when they were in its old lines.
func close(line: int = -1) -> bool:
	if session == null or open_index() < 0:
		return false
	var inside: bool = is_extra(_view.cursor)
	_held = line
	session.files_open_change(-1)
	_refresh()
	_held = -1
	if inside and _view.editor != null:
		var at: Vector2i = Vector2i(line_of_row(_view.cursor), 0)
		_view.editor.claim(func() -> void: _view.editor.place(at, false))
	return true


## Goes to the next change, or the previous one, wrapping: the caret onto its
## first line (the line after removed ones), an open change moving along.
## Without a caret it only scrolls. False without changes.
func step(forward: bool) -> bool:
	if session == null:
		return false
	var typing: bool = _view.is_editing()
	var from: int = -1
	if typing:
		from = _view.editor.caret().x
	elif _view.cursor >= 0:
		from = line_of_row(_view.cursor) if not is_extra(_view.cursor) else -1
	elif not is_equal_approx(_view.target_scroll_offset(), _stepped_to):
		from = line_of_row(int((_view.target_scroll_offset() + _view.size.y / 2.0) / _view.row_height()))
	var index: int = session.files_step_change(from, forward)
	if index < 0:
		return false
	_refresh()
	var line: int = session.files_change_line(index)
	var row: int = row_of_line(line)
	if typing:
		_view.editor.place(Vector2i(line, 0), false)
	elif _view.cursor >= 0:
		_view.select_lines(row, row)
	var height: float = _view.row_height()
	var offset: float = row * height - (_view.size.y - height) / 2.0
	if open_index() == index:
		offset = minf(offset, bar_row() * height)
	_view.ease_to_offset(offset)
	_stepped_to = _view.target_scroll_offset()
	return true


## Puts change `index` back to the last commit's lines: one undo step, the
## caret on the first of them.
func discard(index: int) -> void:
	if session == null or index < 0 or _view.editor == null:
		return
	var caret: Vector2i = _view.editor.caret()
	if caret.x < 0:
		caret = Vector2i(session.files_change_line(index), 0)
	if index == open_index():
		# The lines put back take the place of the old ones shown.
		_held = HOLD_NONE
	_view.grab_focus()
	_view.editor.take(session.files_discard_change(index, caret))


## The change the caret is on, a selected line's, or without either the one
## last gone to; -1 for none.
func at_caret() -> int:
	if session == null or count() == 0:
		return -1
	if _aimed >= 0:
		return _aimed
	if _view.is_editing():
		return session.files_change_at(_view.editor.caret().x)
	if _view.cursor < 0:
		return current()
	return open_index() if is_extra(_view.cursor) else session.files_change_at(line_of_row(_view.cursor))


## Whether the selection or the caret is on the open change's own rows.
func on_old_lines() -> bool:
	return is_extra(_view.cursor)


## The open change's old lines, as copied.
func old_text() -> String:
	return session.files_old_text() if session != null else ""


# --- The lane -----------------------------------------------------------------------


func lane_width() -> float:
	return float(_view.get_theme_constant(&"change_lane", DiffView.DIFF_THEME_TYPE))


## What the lane adds before the gutter, whose own left padding is part of it.
func lead_width() -> float:
	return maxf(0.0, lane_width() - _view.get_theme_constant(&"padding", DiffView.DIFF_THEME_TYPE))


## The change whose mark is at `at`, -1 for none.
func mark_at(at: Vector2) -> int:
	if at.x < 0.0 or at.x >= lane_width():
		return -1
	var row: int = _view.row_at(at)
	if row < 0:
		return -1
	var data: Dictionary = _view.row_data(row)
	if data.has("change"):
		return int(data["change"])
	var upper: bool = at.y + _view.scroll_offset() < _view.row_top(row) + _view.row_height() / 2.0
	if upper or data.has("below"):
		return int(data.get("above" if upper else "below", -1))
	return int(_view.row_data(row + 1).get("above", -1))


## Handles a press on a mark or on the open change's row; false elsewhere.
func press(at: Vector2) -> bool:
	var row: int = _view.row_at(at)
	var mark: int = mark_at(at)
	if mark >= 0:
		toggle(mark, line_of_row(row))
		return true
	if row < 0 or row != bar_row():
		return false
	match _button_at(at):
		"discard":
			_on_open(func() -> void: Actions.run_by_pointer(&"files.discard_change", _view))
		"close":
			close()
	return true


func _button_at(at: Vector2) -> String:
	var row: int = _view.row_at(at)
	if row < 0 or row != bar_row():
		return ""
	for entry: Array in _view.change_bar_rects(row):
		if (entry[1] as Rect2).has_point(at):
			return String(entry[0])
	return ""


## What `run` returns with the actions on the open change, not the caret's.
func _on_open(run: Callable) -> Variant:
	_aimed = open_index()
	var result: Variant = run.call()
	_aimed = -1
	return result


## Whether the open change's Discard runs.
func can_discard_open() -> bool:
	return bool(_on_open(Actions.is_enabled.bind(&"files.discard_change")))


## The open change's button under the mouse (`discard`, `close` or "").
func hovered_button() -> String:
	return _button


## The mouse is at `at` ((-1, -1): it left); whether it is on a mark or a
## button.
func hover(at: Vector2) -> bool:
	var mark: int = mark_at(at)
	var button: String = _button_at(at) if mark < 0 and at.x >= 0.0 else ""
	if mark != _hot or button != _button:
		_hot = mark
		_button = button
		_view.tooltip_text = _tip()
		_view.queue_redraw()
	return mark >= 0 or not button.is_empty()


func _tip() -> String:
	if _button == "discard":
		return String(_on_open(Actions.tooltip.bind(&"files.discard_change")))
	if _button.is_empty() and _hot < 0:
		return ""
	var closes: bool = _button == "close" or _hot == open_index()
	return TooltipCard.text_for(_view.tr("Close change" if closes else "Open change"),
			Actions.shortcut_text(&"files.toggle_change"))


## Draws the marks of the rows on screen over them.
func draw_lane() -> void:
	if count() == 0:
		return
	var height: float = _view.row_height()
	var first: int = _view.first_visible_row()
	# One more: its triangle reaches up into the last row.
	var last: int = mini(first + _view.visible_row_count(), _view.row_count() - 1)
	for row: int in range(first, last + 1):
		var data: Dictionary = _view.row_data(row)
		var top: float = _view.row_top(row) - _view.scroll_offset()
		if data.has("change"):
			var name: StringName = &"change_mark_hot" if int(data["change"]) == _hot else &"change_mark"
			var width: float = float(_view.get_theme_constant(name, DiffView.DIFF_THEME_TYPE))
			_view.draw_rect(Rect2(0.0, top, width, height), _color(String(data["mark"])))
		var reach: float = clampf(height * TRIANGLE_SHARE, TRIANGLE_LEAST, TRIANGLE_MOST)
		if data.has("above"):
			# Whole at the file's top, else over the line between the rows.
			_draw_triangle(int(data["above"]), top + (reach if row == 0 else 0.0), reach)
		if data.has("below"):
			_draw_triangle(int(data["below"]), top + height - reach, reach)


func _draw_triangle(index: int, y: float, reach: float) -> void:
	var width: float = reach * 1.4
	if index == _hot:
		width = minf(width * 1.4, lane_width())
	_view.draw_colored_polygon(PackedVector2Array([Vector2(0.0, y - reach), Vector2(width, y), Vector2(0.0, y + reach)]),
			_color("removed"))


func _color(mark: String) -> Color:
	return _view.get_theme_color(COLORS.get(mark, &"changed_mark"), DiffView.DIFF_THEME_TYPE)
