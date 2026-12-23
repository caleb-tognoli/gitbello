class_name VirtualList
extends Control
## Draws only the visible rows of a list of any length (ARCHITECTURE §3.7).
##
## Subclasses override `_get_row_count()`, `_draw_row()` and optionally
## `_prepare_rows()`, then call `refresh()` when the row count changes.
## Handles scrolling (middle-click autoscroll drives it through `scroll_axes()`
## and `scroll_by()`, see `AutoScroll`), keyboard navigation, multi-select
## (Ctrl/Shift, unless `multi_select` is off) and context-menu requests (a
## right-click, or the Menu key and Shift+F10 on the selected row).
##
## Rows are `row_height()` tall. A subclass with a few rows of other heights
## overrides `row_top()`, `row_extent()`, `row_at_offset()` and
## `visible_row_count()` together.

signal selection_changed()
signal row_activated(row: int)
signal context_menu_requested(row: int, at_position: Vector2)

const THEME_TYPE: StringName = &"VirtualList"
const WHEEL_ROWS: float = 3.0

## Row with keyboard focus, or -1.
var cursor: int = -1
## Draw the selected rows' background and the cursor's outline (off for a
## subclass that shows its own selection).
var draws_selection: bool = true
## Keep the cursor's outline when the list does not have keyboard focus.
var draws_unfocused_cursor: bool = false
## Ctrl/Shift clicks, Shift+arrows and Ctrl+A highlight several rows (off for a
## list that keeps one highlighted row).
var multi_select: bool = true
## `list.reveal_selection` (K) scrolls it back to its selected row (off for a
## list whose selection is not rows to go back to, such as a diff's lines).
var reveals_selection: bool = true
## The selected rows can be dragged: a plain press on one of several selected
## rows keeps them all until the button is released there.
var drags_selection: bool = false
## Show the scroll bar when the rows overflow (off for a subclass that draws
## its own scroll column; the bar still holds the offset).
var shows_scroll_bar: bool = true:
	set(value):
		shows_scroll_bar = value
		if is_node_ready():
			_update_scroll_range()

## Set by an outer scroll that drives this list (`DiffStream`'s cards):
## the list then never scrolls itself. It asks `reveal_host.call(top,
## bottom)` to bring its pixels `top..bottom` (from its first row) into
## view and `scroll_by_host.call(dy)` to scroll by the wheel; the outer
## scroll sets the offset with `drive_scroll_offset`.
var reveal_host: Callable = Callable()
var scroll_by_host: Callable = Callable()
## Room after the last row (an outer-driven list's sideways bar).
var bottom_padding: float = 0.0:
	set(value):
		if not is_equal_approx(value, bottom_padding):
			bottom_padding = value
			if is_node_ready():
				_update_scroll_range()

var _row_count: int = 0
var _driving: bool = false
var _selected: Dictionary[int, bool] = {}
var _anchor: int = -1
## The selected row a plain press landed on, selected alone when the button
## is released on it (see `drags_selection`); -1 for none.
var _pressed_row: int = -1
var _scroll_bar: VScrollBar = VScrollBar.new()


func _init() -> void:
	focus_mode = Control.FOCUS_ALL
	clip_contents = true


func _ready() -> void:
	add_child(_scroll_bar, false, Node.INTERNAL_MODE_FRONT)
	_scroll_bar.set_anchors_and_offsets_preset(Control.PRESET_RIGHT_WIDE)
	_scroll_bar.value_changed.connect(_on_scroll_changed)
	resized.connect(_update_scroll_range)
	refresh()


## Number of rows. Override.
func _get_row_count() -> int:
	return 0


## Called once per redraw before rows `first..first + count` are drawn. Override
## to fetch data for the visible range in one batch.
func _prepare_rows(_first: int, _count: int) -> void:
	pass


## Draws one row inside `rect`. Override.
func _draw_row(_row: int, _rect: Rect2, _selected_row: bool) -> void:
	pass


## Re-reads the row count and redraws.
func refresh() -> void:
	_row_count = maxi(0, _get_row_count())
	if cursor >= _row_count:
		cursor = _row_count - 1
	_update_scroll_range()
	queue_redraw()


func row_count() -> int:
	return _row_count


func row_height() -> float:
	return float(maxi(1, get_theme_constant(&"row_height", THEME_TYPE)))


## Where `row` starts, from the top of the first row (`row_count()` gives
## the rows' total height).
func row_top(row: int) -> float:
	return row * row_height()


## Height of `row`.
func row_extent(_row: int) -> float:
	return row_height()


## The row at `offset` pixels from the top of the first row (`row_count()`
## past the last one).
func row_at_offset(offset: float) -> int:
	return int(offset / row_height())


func scroll_offset() -> float:
	return _scroll_bar.value


## Scrolls to `offset`; ignored while an outer scroll drives the list
## (`reveal_host`), which sets it with `drive_scroll_offset`.
func set_scroll_offset(offset: float) -> void:
	if reveal_host.is_valid() and not _driving:
		return
	_scroll_bar.value = clampf(offset, 0.0, maxf(0.0, _scroll_bar.max_value - _scroll_bar.page))


## The outer scroll's offset for this list (see `reveal_host`).
func drive_scroll_offset(offset: float) -> void:
	_driving = true
	set_scroll_offset(offset)
	_driving = false


## Whether an outer scroll drives this list.
func is_driven() -> bool:
	return reveal_host.is_valid()


## Axes the list can scroll now (0 or 1 each); a subclass that scrolls
## sideways adds x.
func scroll_axes() -> Vector2i:
	return Vector2i(0, 1 if row_top(_row_count) > size.y else 0)


## Scrolls by `delta` pixels; a subclass that scrolls sideways uses x.
func scroll_by(delta: Vector2) -> void:
	if scroll_by_host.is_valid():
		scroll_by_host.call(delta.y)
		return
	set_scroll_offset(scroll_offset() + delta.y)


func first_visible_row() -> int:
	return row_at_offset(scroll_offset())


func visible_row_count() -> int:
	return int(ceil(size.y / row_height())) + 1


## Width available to rows (excludes the scroll column).
func content_width() -> float:
	return size.x - _scroll_column_width()


## Width of the scroll column on the right: the scroll bar when it is shown.
## Override for a column of its own.
func _scroll_column_width() -> float:
	return _scroll_bar.size.x if _scroll_bar.visible else 0.0


## Furthest the rows scroll down, in pixels.
func max_scroll_offset() -> float:
	return maxf(0.0, _scroll_bar.max_value - _scroll_bar.page)


func row_at(at_position: Vector2) -> int:
	var row: int = row_at_offset(at_position.y + scroll_offset())
	return row if at_position.y >= 0.0 and row < _row_count else -1


func scroll_to_row(row: int) -> void:
	var top: float = row_top(row)
	var bottom: float = top + row_extent(row)
	if reveal_host.is_valid():
		reveal_host.call(top, bottom)
		return
	if top < scroll_offset():
		set_scroll_offset(top)
	elif bottom > scroll_offset() + size.y:
		set_scroll_offset(bottom - size.y)


## The row `reveal_selection` scrolls to: the cursor when it is selected, else
## the first selected row; -1 when nothing is selected.
func selection_row() -> int:
	if _selected.is_empty():
		return -1
	if _selected.has(cursor):
		return cursor
	return selected_rows()[0]


## Scrolls the selected row (`selection_row`) to the middle of the list;
## false when nothing is selected.
func reveal_selection() -> bool:
	var row: int = selection_row()
	if row < 0:
		return false
	if reveal_host.is_valid():
		reveal_host.call(row_top(row), row_top(row) + row_extent(row))
		return true
	set_scroll_offset(row_top(row) + row_extent(row) / 2.0 - size.y / 2.0)
	return true


## The list `list.reveal_selection` (K) scrolls when `focus` has the
## keyboard focus: `focus` itself when it is a `VirtualList` that
## `reveals_selection` or an `ItemList`, with a selected row; else null (a text
## field keeps K for typing).
static func revealable(focus: Control) -> Control:
	var list: VirtualList = focus as VirtualList
	if list != null:
		return list if list.reveals_selection and list.selection_row() >= 0 else null
	var items: ItemList = focus as ItemList
	return items if items != null and items.is_anything_selected() else null


## Scrolls `list` (from `revealable`) back to its selected row.
static func reveal_in(list: Control) -> void:
	if list is VirtualList:
		(list as VirtualList).reveal_selection()
	elif list is ItemList:
		(list as ItemList).ensure_current_is_visible()


func is_selected(row: int) -> bool:
	return _selected.has(row)


func selected_rows() -> PackedInt32Array:
	var rows: PackedInt32Array = PackedInt32Array(_selected.keys())
	rows.sort()
	return rows


## Selects `row` alone and puts the cursor on it; a row outside the list
## clears the selection and the cursor.
func select_only(row: int) -> void:
	# A data source's change signal can reach the caller before this list's own
	# refresh: re-read the count so a new row gets the fill, not only the outline.
	if row >= _row_count:
		refresh()
	_selected.clear()
	if row < 0 or row >= _row_count:
		row = -1
	else:
		_selected[row] = true
	_anchor = row
	cursor = row
	queue_redraw()
	selection_changed.emit()


## Forgets the press that would select one row when it is released: a drag of
## the selected rows started.
func keep_selection() -> void:
	_pressed_row = -1


func clear_selection() -> void:
	_selected.clear()
	queue_redraw()
	selection_changed.emit()


func _draw() -> void:
	if _row_count == 0:
		return
	var first: int = first_visible_row()
	var count: int = mini(visible_row_count(), _row_count - first)
	_prepare_rows(first, count)
	var width: float = content_width()
	var y: float = row_top(first) - scroll_offset()
	var selection_color: Color = get_theme_color(&"selection_color", THEME_TYPE)
	var cursor_color: Color = get_theme_color(&"cursor_color", THEME_TYPE)
	for row: int in range(first, first + count):
		var height: float = row_extent(row)
		var rect: Rect2 = Rect2(0.0, y, width, height)
		var selected: bool = draws_selection and _selected.has(row)
		if selected:
			draw_rect(rect, selection_color)
		_draw_row(row, rect, selected)
		if draws_selection and row == cursor and (has_focus() or draws_unfocused_cursor):
			draw_rect(rect.grow(-0.5), cursor_color, false, 1.0)
		y += height


func _gui_input(event: InputEvent) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed:
		_handle_mouse(mouse)
		return
	if mouse != null and mouse.button_index == MOUSE_BUTTON_LEFT and _pressed_row >= 0:
		var pressed_row: int = _pressed_row
		_pressed_row = -1
		if row_at(mouse.position) == pressed_row:
			select_only(pressed_row)
	if event is InputEventKey and event.is_pressed():
		_handle_key(event as InputEventKey)


func _handle_mouse(mouse: InputEventMouseButton) -> void:
	match mouse.button_index:
		MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN:
			var direction: float = -1.0 if mouse.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0
			var factor: float = mouse.factor if mouse.factor > 0.0 else 1.0
			if scroll_by_host.is_valid():
				scroll_by_host.call(direction * factor * WHEEL_ROWS * row_height())
			else:
				set_scroll_offset(scroll_offset() + direction * factor * WHEEL_ROWS * row_height())
			accept_event()
		MOUSE_BUTTON_LEFT:
			var row: int = row_at(mouse.position)
			grab_focus()
			_pressed_row = -1
			if row < 0:
				return
			if mouse.double_click:
				row_activated.emit(row)
			elif not multi_select:
				select_only(row)
			elif mouse.shift_pressed and _anchor >= 0:
				_select_range(_anchor, row, mouse.is_command_or_control_pressed())
				cursor = row
			elif mouse.is_command_or_control_pressed():
				_toggle(row)
			elif drags_selection and _selected.size() > 1 and _selected.has(row):
				_pressed_row = row
			else:
				select_only(row)
			accept_event()
		MOUSE_BUTTON_RIGHT:
			var row: int = row_at(mouse.position)
			grab_focus()
			if row < 0:
				return
			if not is_selected(row):
				select_only(row)
			context_menu_requested.emit(row, mouse.position)
			accept_event()


func _handle_key(key: InputEventKey) -> void:
	if ListKeys.is_menu(key):
		request_menu()
		return
	var page: int = maxi(1, int(size.y / row_height()) - 1)
	var target: int = -2
	if key.is_action("ui_up"):
		target = cursor - 1
	elif key.is_action("ui_down"):
		target = cursor + 1
	# With Alt (or Ctrl), Page Up/Down switch views (see `view.next`).
	elif key.is_action("ui_page_up") and not key.is_command_or_control_pressed() and not key.alt_pressed:
		target = cursor - page
	elif key.is_action("ui_page_down") and not key.is_command_or_control_pressed() and not key.alt_pressed:
		target = cursor + page
	elif key.is_action("ui_home"):
		target = 0
	elif key.is_action("ui_end"):
		target = _row_count - 1
	elif key.is_action("ui_accept", true) and cursor >= 0:
		row_activated.emit(cursor)
		accept_event()
		return
	elif multi_select and key.keycode == KEY_A and key.is_command_or_control_pressed() and not key.shift_pressed and not key.alt_pressed:
		_select_range(0, _row_count - 1, false)
		accept_event()
		return
	if target == -2 or _row_count == 0:
		return
	_move_cursor(clampi(target, 0, _row_count - 1), key.shift_pressed)
	accept_event()


## Asks for the cursor row's menu from the keyboard, as a right-click on it
## does: scrolled into view, the menu under it. Nothing without a row, or
## when the list has no menu.
func request_menu() -> void:
	if cursor < 0 or cursor >= _row_count or context_menu_requested.get_connections().is_empty():
		return
	_select_for_menu(cursor)
	scroll_to_row(cursor)
	context_menu_requested.emit(cursor, _menu_anchor(cursor))
	accept_event()


## Selects `row` for its menu when it is not selected yet.
func _select_for_menu(row: int) -> void:
	if not is_selected(row):
		select_only(row)


## Where the keyboard opens `row`'s menu (local coordinates): under the row.
func _menu_anchor(row: int) -> Vector2:
	return Vector2(0.0, row_top(row) + row_extent(row) - scroll_offset())


func _move_cursor(row: int, extend: bool) -> void:
	if extend and multi_select and _anchor >= 0:
		_select_range(_anchor, row, false)
		cursor = row
	else:
		select_only(row)
	scroll_to_row(row)


func _select_range(from: int, to: int, keep: bool) -> void:
	if not keep:
		_selected.clear()
	for row: int in range(mini(from, to), maxi(from, to) + 1):
		_selected[row] = true
	queue_redraw()
	selection_changed.emit()


func _toggle(row: int) -> void:
	if _selected.has(row):
		_selected.erase(row)
	else:
		_selected[row] = true
	_anchor = row
	cursor = row
	queue_redraw()
	selection_changed.emit()


func _update_scroll_range() -> void:
	var content: float = row_top(_row_count) + bottom_padding
	_scroll_bar.max_value = content
	_scroll_bar.page = size.y
	_scroll_bar.visible = shows_scroll_bar and content > size.y
	set_scroll_offset(scroll_offset())


func _on_scroll_changed(_value: float) -> void:
	# Rows move under the mouse: a tooltip would describe another one.
	TooltipCard.dismiss_under(self)
	queue_redraw()
