class_name ManageList
extends VirtualList
## The rows of a manage window (Tags…, Remotes…): an icon, the name, a
## state chip right after it (a `SummaryBadge` tone, as a form's facts),
## a dim text cut to fit (a message, a URL), the age at the right, and a ⋯
## on the hovered or selected row that opens its menu. A muted row (a tag
## only the remote has) draws dimmer. One row is selected at a time.
##
## Rows are dictionaries: `{key, icon, name, text, age, muted, chip}`,
## `chip` being `{}` or `{text, tone, icon}` (tone: `success`, `warning`,
## `neutral`, `accent`, `error`). The tooltip is `tooltip_for.call(row)`,
## built when the mouse rests: a card when it has several lines.

## The row's ⋯ was clicked: its menu, at a screen position.
signal more_requested(row: int, at_position: Vector2)
## Delete on a row.
signal delete_requested(row: int)

const ROW_THEME: StringName = &"ManageList"
const BADGE: StringName = &"SummaryBadge"

## `func(row: int) -> String`: the row's tooltip (lines; see the class
## description), or an invalid Callable for none.
var tooltip_for: Callable = Callable()

var _rows: Array[Dictionary] = []
var _hovered: int = -1
var _font: Font = null
var _font_size: int = 0
var _badge_font_size: int = 0


func _ready() -> void:
	super()
	multi_select = false
	focus_mode = Control.FOCUS_ALL
	mouse_exited.connect(func() -> void: _set_hovered(-1))
	_update_theme()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_update_theme()
		queue_redraw()


## Shows `rows`, keeping the row whose `key` is `keep` selected (the first
## row when it is gone and `keep` is not empty).
func set_rows(rows: Array[Dictionary], keep: String) -> void:
	_rows = rows
	refresh()
	var at: int = index_of(keep)
	if at < 0 and not keep.is_empty() and not _rows.is_empty():
		at = 0
	if at >= 0:
		select_only(at)
		scroll_to_row(at)
	else:
		clear_selection()
		cursor = -1
	queue_redraw()


## Row `index`, or {}.
func row(index: int) -> Dictionary:
	return _rows[index] if index >= 0 and index < _rows.size() else {}


## Where the row with `key` is, or -1.
func index_of(key: String) -> int:
	for i: int in _rows.size():
		if String(_rows[i].get("key", "")) == key:
			return i
	return -1


## The selected row's key, or "".
func selected_key() -> String:
	var picked: PackedInt32Array = selected_rows()
	return String(row(picked[0]).get("key", "")) if not picked.is_empty() else ""


## Selects the row with `key` (for tests and the visual script).
func select_key(key: String) -> void:
	var at: int = index_of(key)
	if at >= 0:
		select_only(at)
		scroll_to_row(at)


## The rows as text, `name [chip] · text · age` ("(muted)" first for a
## muted row), for tests.
func texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for data: Dictionary in _rows:
		var chip: Dictionary = data.get("chip", {})
		var parts: PackedStringArray = PackedStringArray()
		parts.append(String(data["name"]) + (" [%s]" % String(chip["text"]) if not chip.is_empty() else ""))
		parts.append(String(data.get("text", "")))
		parts.append(String(data.get("age", "")))
		out.append(("(muted) " if bool(data.get("muted", false)) else "") + " · ".join(parts))
	return out


func row_height() -> float:
	return float(maxi(1, get_theme_constant(&"row_height", ROW_THEME)))


func _get_row_count() -> int:
	return _rows.size()


## The ⋯ of row `index` (in the list's coordinates).
func more_rect(index: int) -> Rect2:
	var side: float = float(get_theme_constant(&"more_size", ROW_THEME))
	var top: float = row_top(index) - scroll_offset()
	var right: float = content_width() - float(get_theme_constant(&"padding", ROW_THEME))
	return Rect2(right - side, top + (row_height() - side) / 2.0, side, side)


func _draw_row(index: int, rect: Rect2, selected_row: bool) -> void:
	var data: Dictionary = row(index)
	if data.is_empty() or _font == null:
		return
	var muted: bool = bool(data.get("muted", false))
	var padding: float = float(get_theme_constant(&"padding", ROW_THEME))
	var gap: float = float(get_theme_constant(&"gap", ROW_THEME))
	var icon_size: float = float(get_theme_constant(&"icon_size", ROW_THEME))
	var name_color: Color = get_theme_color(&"muted_color" if muted else &"name_color", ROW_THEME)
	var dim_color: Color = get_theme_color(&"muted_color" if muted else &"text_color", ROW_THEME)
	var center: float = rect.position.y + rect.size.y / 2.0
	var baseline: float = center + (_font.get_ascent(_font_size) - _font.get_descent(_font_size)) / 2.0
	var x: float = rect.position.x + padding
	var right: float = rect.end.x - padding
	# The ⋯ takes the end of the hovered or selected row.
	if index == _hovered or selected_row:
		var more: Rect2 = more_rect(index)
		draw_texture_rect(AppTheme.tintable_icon(&"More"), more, false, get_theme_color(&"text_color", ROW_THEME))
		right = more.position.x - gap
	var icon_name: StringName = StringName(data.get("icon", ""))
	if not icon_name.is_empty():
		draw_texture_rect(AppTheme.tintable_icon(icon_name),
				Rect2(x, center - icon_size / 2.0, icon_size, icon_size), false, name_color)
		x += icon_size + gap
	var age: String = String(data.get("age", ""))
	if not age.is_empty():
		var age_width: float = _font.get_string_size(age, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size).x
		draw_string(_font, Vector2(right - age_width, baseline), age, HORIZONTAL_ALIGNMENT_LEFT, -1,
				_font_size, dim_color)
		right -= age_width + gap * 2.0
	var title: String = String(data["name"])
	var name_room: float = maxf(1.0, right - x)
	var name_width: float = minf(_font.get_string_size(title, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size).x,
			name_room)
	draw_string(_font, Vector2(x, baseline), title, HORIZONTAL_ALIGNMENT_LEFT, name_room, _font_size, name_color)
	x += name_width + gap
	var chip: Dictionary = data.get("chip", {})
	if not chip.is_empty() and x < right:
		x += _draw_chip(chip, x, center, right - x) + gap
	var text: String = String(data.get("text", ""))
	if not text.is_empty() and right - x > 8.0:
		var line: TextLine = TextLine.new()
		line.add_string(text, _font, _font_size)
		line.width = right - x
		line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		line.draw(get_canvas_item(), Vector2(x, center - line.get_size().y / 2.0), dim_color)


## Draws chip `chip` from `x`, centred on `center`, at most `room` wide;
## returns its width.
func _draw_chip(chip: Dictionary, x: float, center: float, room: float) -> float:
	var tone: StringName = StringName(chip.get("tone", "neutral"))
	var box: StyleBox = get_theme_stylebox(tone, BADGE)
	var color: Color = get_theme_color(StringName(String(tone) + "_color"), BADGE)
	var text: String = String(chip["text"])
	var icon_name: StringName = StringName(chip.get("icon", ""))
	var side: float = float(get_theme_constant(&"icon_size", BADGE))
	var separation: float = float(get_theme_constant(&"separation", BADGE))
	var text_size: Vector2 = _font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, _badge_font_size)
	var inner: float = text_size.x + (side + separation if not icon_name.is_empty() else 0.0)
	var width: float = minf(box.get_minimum_size().x + inner, room)
	var height: float = box.get_minimum_size().y + maxf(text_size.y, side)
	draw_style_box(box, Rect2(x, center - height / 2.0, width, height))
	var cx: float = x + box.get_margin(SIDE_LEFT)
	if not icon_name.is_empty():
		draw_texture_rect(AppTheme.tintable_icon(icon_name), Rect2(cx, center - side / 2.0, side, side), false, color)
		cx += side + separation
	var baseline: float = center + (_font.get_ascent(_badge_font_size) - _font.get_descent(_badge_font_size)) / 2.0
	draw_string(_font, Vector2(cx, baseline), text, HORIZONTAL_ALIGNMENT_LEFT,
			maxf(1.0, x + width - box.get_margin(SIDE_RIGHT) - cx), _badge_font_size, color)
	return width


func _gui_input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_set_hovered(row_at(motion.position))
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
		var at: int = row_at(click.position)
		if at >= 0 and more_rect(at).grow(2.0).has_point(click.position):
			select_only(at)
			var more: Rect2 = more_rect(at)
			more_requested.emit(at, get_screen_position() + Vector2(more.position.x, more.end.y))
			accept_event()
			return
	var key: InputEventKey = event as InputEventKey
	if key != null and key.pressed and not key.echo and key.keycode == KEY_DELETE:
		var picked: PackedInt32Array = selected_rows()
		if not picked.is_empty():
			delete_requested.emit(picked[0])
			accept_event()
			return
	super(event)


func _get_tooltip(at_position: Vector2) -> String:
	var at: int = row_at(at_position)
	if at < 0 or not tooltip_for.is_valid():
		return ""
	return String(tooltip_for.call(at))


func _set_hovered(index: int) -> void:
	if index != _hovered:
		_hovered = index
		queue_redraw()


func _update_theme() -> void:
	_font = get_theme_font(&"font", &"Label")
	_font_size = get_theme_font_size(&"font_size", &"Label")
	_badge_font_size = get_theme_font_size(&"font_size", BADGE)
