class_name ViewsPopover
extends PopupPanel
## The ⋯ popover at the end of a repository tab's view switch (UX.md View
## switch): every view in the switch's order, the pinned ones (always in the
## switch) above a line, those opened on demand below it with an eye that
## puts their tab in the switch or takes it out. A row's grip drags it to
## another place; across the line it pins or unpins the view (one view stays
## pinned). A click on a row opens its view.
##
## Keys: Up and Down move the selection, Enter opens its view, Space turns
## its eye, Alt+Up and Alt+Down move it (across the line, pinning or
## unpinning it). Styles are the `ViewsPopover` theme type.

## Open view `view` (a `WorktreeView.View`) and close the popover.
signal open_requested(view: int)
## Put on-demand view `view`'s tab in the switch (`on`) or take it out.
signal eye_toggled(view: int, on: bool)
## The views' new order (pinned first) and how many of them are pinned.
signal layout_changed(order: Array[int], pinned_count: int)

const THEME_TYPE: StringName = &"ViewsPopover"
## How far the mouse moves on a pressed row before it drags.
const DRAG_THRESHOLD: float = 4.0

var _rows: ViewsRows = ViewsRows.new()


func _init() -> void:
	theme_type_variation = THEME_TYPE
	add_child(_rows)
	_rows.popover = self


## Shows `rows` (`{view, label, icon, count, open}`, pinned first) with the
## first `pinned_count` pinned.
func set_rows(entries: Array[Dictionary], pinned: int) -> void:
	_rows.rows = entries
	_rows.pinned_count = pinned
	_rows.refresh()
	if visible:
		reset_size()


## The rows shown, in order (for tests).
func shown_rows() -> Array[Dictionary]:
	return _rows.rows


## How many of the rows are pinned (for tests).
func pinned_rows() -> int:
	return _rows.pinned_count


func request_open(view: int) -> void:
	open_requested.emit(view)


func request_eye(view: int, on: bool) -> void:
	eye_toggled.emit(view, on)


func request_layout(order: Array[int], pinned: int) -> void:
	layout_changed.emit(order, pinned)


## The list control (for tests: keys and drags go to it).
func list() -> Control:
	return _rows


## Selects view `view`'s row (the one shown, when the popover opens).
func select(view: int) -> void:
	_rows.selected_view = view
	_rows.queue_redraw()


## Opens under `anchor`, its left edge on the anchor's (moved to stay in the
## window), with the list focused.
func popup_under(anchor: Control) -> void:
	var host: Window = anchor.get_window()
	# An embedded popover (headless, or a window that embeds its popups) is
	# placed in the host's canvas; a window of its own on the screen.
	var embedded: bool = host.gui_embed_subwindows
	var space: Transform2D = anchor.get_global_transform_with_canvas() if embedded else anchor.get_screen_transform()
	var bottom_left: Vector2 = space * Vector2(0.0, anchor.size.y)
	popup(Rect2i(Vector2i(bottom_left), Vector2i.ZERO))
	reset_size()
	var bounds: Rect2i = Rect2i(Vector2i.ZERO, Vector2i(host.get_visible_rect().size))
	if not embedded:
		size = Vector2i(Vector2(size) * host.content_scale_factor)
		bounds = Rect2i(host.position, host.size)
	position = Vector2i(clampi(int(bottom_left.x), bounds.position.x, maxi(bounds.position.x, bounds.end.x - size.x)),
			int(bottom_left.y))
	_rows.grab_focus()


## The list of rows, drawn by hand so a row can be dragged over the others.
class ViewsRows:
	extends Control

	var popover: ViewsPopover = null
	var rows: Array[Dictionary] = []
	var pinned_count: int = 0
	## The selected row's view (follows it when it moves), or -1.
	var selected_view: int = -1
	var _hovered: int = -1
	var _pressed: int = -1
	var _press_at: Vector2 = Vector2.ZERO
	var _dragging: bool = false
	## Where a drag would drop: before row `_drop_at` (`rows.size()` for the
	## end), pinned or not (the line's two sides).
	var _drop_at: int = -1
	var _drop_pinned: bool = false

	func _init() -> void:
		focus_mode = Control.FOCUS_ALL
		mouse_filter = Control.MOUSE_FILTER_STOP

	func _notification(what: int) -> void:
		if what == NOTIFICATION_THEME_CHANGED or what == NOTIFICATION_TRANSLATION_CHANGED:
			refresh()
		elif what == NOTIFICATION_MOUSE_EXIT:
			_hovered = -1
			queue_redraw()

	func refresh() -> void:
		if selected_view >= 0 and _index_of(selected_view) < 0:
			selected_view = -1
		update_minimum_size()
		queue_redraw()

	func _const(key: StringName) -> int:
		return get_theme_constant(key, ViewsPopover.THEME_TYPE)

	func _color(key: StringName) -> Color:
		return get_theme_color(key, ViewsPopover.THEME_TYPE)

	func _get_minimum_size() -> Vector2:
		return Vector2(float(_const(&"width")), _row_top(rows.size()))

	## The top of row `index` (`rows.size()`: the list's bottom); the line
	## sits between the pinned rows and the others.
	func _row_top(index: int) -> float:
		var top: float = float(index * _const(&"row_height"))
		if index >= pinned_count and pinned_count < rows.size():
			top += float(_const(&"line_gap"))
		return top

	func _row_at(y: float) -> int:
		for i: int in rows.size():
			if y >= _row_top(i) and y < _row_top(i) + float(_const(&"row_height")):
				return i
		return -1

	func _index_of(view: int) -> int:
		for i: int in rows.size():
			if int(rows[i]["view"]) == view:
				return i
		return -1

	## The eye's square in row `index` (empty on a pinned row).
	func _eye_rect(index: int) -> Rect2:
		if index < pinned_count:
			return Rect2()
		var side: float = float(_const(&"icon_size"))
		var h: float = float(_const(&"row_height"))
		var pad: float = float(_const(&"padding"))
		return Rect2(size.x - pad - side - 4.0, _row_top(index), side + 8.0, h)

	func _draw() -> void:
		var h: float = float(_const(&"row_height"))
		var pad: float = float(_const(&"padding"))
		var gap: float = float(_const(&"h_separation"))
		var side: float = float(_const(&"icon_size"))
		var font: Font = get_theme_font(&"font", &"Label")
		var font_size: int = get_theme_font_size(&"font_size", &"Label")
		var grip: Texture2D = AppTheme.icon(&"Grip")
		for i: int in rows.size():
			var row: Dictionary = rows[i]
			var top: float = _row_top(i)
			var rect: Rect2 = Rect2(0.0, top, size.x, h)
			var dragged: bool = _dragging and i == _pressed
			if int(row["view"]) == selected_view and has_focus():
				draw_style_box(get_theme_stylebox(&"selected", ViewsPopover.THEME_TYPE), rect)
			elif i == _hovered and not _dragging:
				draw_style_box(get_theme_stylebox(&"hover", ViewsPopover.THEME_TYPE), rect)
			var fade: Color = Color(1, 1, 1, 0.4 if dragged else 1.0)
			var y: float = top + (h - side) / 2.0
			var x: float = pad
			draw_texture_rect(grip, Rect2(x, y, side, side), false, _color(&"grip_color") * fade)
			x += side + gap
			var icon: Texture2D = row["icon"] as Texture2D
			if icon != null:
				draw_texture_rect(icon, Rect2(x, y, side, side), false, fade)
			x += side + gap
			var right: float = size.x - pad
			if i >= pinned_count:
				var open: bool = bool(row["open"])
				var eye: Texture2D = AppTheme.icon(&"GuiVisibilityVisible" if open else &"GuiVisibilityHidden")
				var tint: Color = Color.WHITE if open else _color(&"eye_off_color")
				draw_texture_rect(eye, Rect2(right - side, y, side, side), false, tint * fade)
				right -= side + gap
			# The count follows the name, as on the switch's tabs.
			var count: String = str(int(row.get("count", 0))) if int(row.get("count", 0)) > 0 else ""
			var badge_gap: float = float(get_theme_constant(&"gap", CountBadge.THEME_TYPE))
			var badge: float = _badge_size(count).x + badge_gap if not count.is_empty() else 0.0
			var label: String = String(row["label"])
			var width: float = minf(font.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x,
					maxf(right - x - badge, 0.0))
			var baseline: float = top + (h - font.get_height(font_size)) / 2.0 + font.get_ascent(font_size)
			draw_string(font, Vector2(x, baseline), label, HORIZONTAL_ALIGNMENT_LEFT, width,
					font_size, _color(&"font_color") * fade)
			if not count.is_empty():
				_draw_badge(count, x + width + badge_gap, top)
		if pinned_count < rows.size():
			var line_y: float = _row_top(pinned_count) - float(_const(&"line_gap")) / 2.0
			draw_line(Vector2(pad, line_y), Vector2(size.x - pad, line_y), _color(&"line_color"), 1.0)
		if _dragging and _drop_at >= 0:
			var drop_y: float = _drop_y(_drop_at, _drop_pinned)
			draw_rect(Rect2(pad, drop_y - 1.0, size.x - 2.0 * pad, 2.0), _color(&"drop_color"))

	## The size of a count pill showing `text`.
	func _badge_size(text: String) -> Vector2:
		var box: StyleBox = get_theme_stylebox(&"normal", CountBadge.THEME_TYPE)
		var font: Font = get_theme_font(&"font", CountBadge.THEME_TYPE)
		var font_size: int = get_theme_font_size(&"font_size", CountBadge.THEME_TYPE)
		return font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size) + box.get_minimum_size()

	## Draws a count pill from `left` in the row at `top`.
	func _draw_badge(text: String, left: float, top: float) -> void:
		var box: StyleBox = get_theme_stylebox(&"normal", CountBadge.THEME_TYPE)
		var font: Font = get_theme_font(&"font", CountBadge.THEME_TYPE)
		var font_size: int = get_theme_font_size(&"font_size", CountBadge.THEME_TYPE)
		var pill: Vector2 = _badge_size(text)
		var rect: Rect2 = Rect2(left, top + (float(_const(&"row_height")) - pill.y) / 2.0, pill.x, pill.y)
		draw_style_box(box, rect)
		var baseline: float = rect.position.y + box.get_margin(SIDE_TOP) + font.get_ascent(font_size)
		draw_string(font, Vector2(rect.position.x + box.get_margin(SIDE_LEFT), baseline), text,
				HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, get_theme_color(&"font_color", CountBadge.THEME_TYPE))

	## The y of a drop before row `index`, on the pinned side of the line or not.
	func _drop_y(index: int, pinned: bool) -> float:
		var line_gap: float = float(_const(&"line_gap"))
		if index == pinned_count and pinned_count < rows.size():
			return _row_top(index) - line_gap if pinned else _row_top(index)
		return _row_top(index)

	func _gui_input(event: InputEvent) -> void:
		var motion: InputEventMouseMotion = event as InputEventMouseMotion
		if motion != null:
			_on_motion(motion.position)
			return
		var button: InputEventMouseButton = event as InputEventMouseButton
		if button != null and button.button_index == MOUSE_BUTTON_LEFT:
			if button.pressed:
				_on_press(button.position)
			else:
				_on_release(button.position)
			accept_event()
			return
		var key: InputEventKey = event as InputEventKey
		if key != null and key.pressed and _on_key(key):
			accept_event()

	func _on_motion(at: Vector2) -> void:
		var row: int = _row_at(at.y)
		if row != _hovered:
			_hovered = row
			queue_redraw()
		if _pressed >= 0 and not _dragging and at.distance_to(_press_at) > ViewsPopover.DRAG_THRESHOLD:
			_dragging = true
		if _dragging:
			_find_drop(at.y)
			queue_redraw()

	func _on_press(at: Vector2) -> void:
		grab_focus()
		var row: int = _row_at(at.y)
		if row < 0:
			return
		selected_view = int(rows[row]["view"])
		if _eye_rect(row).has_point(at):
			popover.request_eye(selected_view, not bool(rows[row]["open"]))
			queue_redraw()
			return
		_pressed = row
		_press_at = at
		queue_redraw()

	func _on_release(at: Vector2) -> void:
		var pressed: int = _pressed
		var dragged: bool = _dragging
		_pressed = -1
		_dragging = false
		if pressed < 0:
			return
		if dragged:
			_find_drop(at.y)
			var drop_at: int = _drop_at
			_drop_at = -1
			queue_redraw()
			move_row(pressed, drop_at, _drop_pinned)
		elif _row_at(at.y) == pressed:
			popover.request_open(int(rows[pressed]["view"]))

	## Sets the drop place nearest `y`: before a row of the pinned rows or the
	## others, both sides of the line counting as places.
	func _find_drop(y: float) -> void:
		var best: float = INF
		for index: int in rows.size() + 1:
			for pinned: bool in [true, false]:
				if pinned and index > pinned_count or not pinned and index < pinned_count:
					continue
				var distance: float = absf(_drop_y(index, pinned) - y)
				if distance < best:
					best = distance
					_drop_at = index
					_drop_pinned = pinned

	## Moves row `from` before row `to` (`rows.size()`: the end), pinned or
	## not, and sends the new layout; refused when no view would stay pinned.
	func move_row(from: int, to: int, pinned: bool) -> void:
		if from < 0 or from >= rows.size() or to < 0 or to > rows.size():
			return
		var was_pinned: bool = from < pinned_count
		var count: int = pinned_count - (1 if was_pinned else 0) + (1 if pinned else 0)
		if count < 1:
			return
		var order: Array[int] = []
		for row: Dictionary in rows:
			order.append(int(row["view"]))
		var view: int = order[from]
		order.remove_at(from)
		var at: int = to - (1 if to > from else 0)
		order.insert(at, view)
		if count == pinned_count and at == from:
			return
		selected_view = view
		popover.request_layout(order, count)

	func _on_key(key: InputEventKey) -> bool:
		var index: int = _index_of(selected_view)
		match key.keycode:
			KEY_UP, KEY_DOWN:
				var step: int = -1 if key.keycode == KEY_UP else 1
				if key.alt_pressed:
					if index >= 0:
						_move_by_key(index, step)
					return true
				index = clampi(index + step if index >= 0 else 0, 0, rows.size() - 1)
				selected_view = int(rows[index]["view"])
				queue_redraw()
				return true
			KEY_ENTER, KEY_KP_ENTER:
				if index >= 0:
					popover.request_open(selected_view)
				return true
			KEY_SPACE:
				if index >= pinned_count:
					popover.request_eye(selected_view, not bool(rows[index]["open"]))
				return true
		return false

	## Alt+Up/Down: one step, crossing the line first (pin or unpin) when the
	## row is next to it.
	func _move_by_key(index: int, step: int) -> void:
		if step > 0 and index == pinned_count - 1:
			move_row(index, index, false)
		elif step < 0 and index == pinned_count:
			move_row(index, index, true)
		elif step > 0 and index < rows.size() - 1:
			move_row(index, index + 2, index < pinned_count)
		elif step < 0 and index > 0:
			move_row(index, index - 1, index < pinned_count)

	func _get_tooltip(at: Vector2) -> String:
		var row: int = _row_at(at.y)
		if row < 0:
			return ""
		if _eye_rect(row).has_point(at):
			return tr("Hide tab") if bool(rows[row]["open"]) else tr("Show tab")
		if at.x < float(_const(&"padding") + _const(&"icon_size") + _const(&"h_separation")):
			return tr("Drag to reorder; above the line to pin")
		return ""
