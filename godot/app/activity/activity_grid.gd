class_name ActivityGrid
extends Control
## Activity's overview (docs/ACTIVITY.md): a row per repository, a column per
## day of the week, each cell shaded by how many events that day had, then the
## work left behind. Drawn in one control. A click or the
## arrow keys pick a cell, a repository name, a day header or a Left cell;
## Escape picks nothing. Each cell's tooltip names its counts. A repository
## still being read is a placeholder row (its days, or only its Left cell),
## not pickable until its read arrives.

## The pick changed (`pick()`).
signal picked()

enum Pick { NONE, CELL, REPO, DAY, LEFT }

## Events per shade step: 1, 2–3, 4–6, 7 and more.
const STEPS: Array[int] = [1, 2, 4, 7]
const THEME_TYPE: StringName = &"ActivityGrid"
## The column after the days: Left.
const LEFT_COLUMN: int = 7
## The repository names' column.
const NAME_COLUMN: int = -1

## `{repo, name, days: Array[int] (7 counts), total, left, tooltips:
## Array[String] (7), pending (its days not read yet), left_pending (its
## Left not read yet)}`, in display order; `pending` and `left_pending` may
## be left out.
var _rows: Array[Dictionary] = []
## Days of the week still to come (drawn dashed): from this day on, or 7.
var _future_from: int = 7
var _day_titles: PackedStringArray = PackedStringArray()
var _day_tooltips: PackedStringArray = PackedStringArray()
var _pick: Pick = Pick.NONE
var _pick_row: int = -1
var _pick_day: int = -1
var _hover: Vector2i = Vector2i(-2, -2)


func _ready() -> void:
	focus_mode = Control.FOCUS_ALL
	mouse_filter = Control.MOUSE_FILTER_STOP
	mouse_exited.connect(func() -> void:
		_hover = Vector2i(-2, -2)
		queue_redraw())


## Sets what to draw. `new_rows` as `_rows`; `day_titles` the seven headers
## ("Mon 23"), `day_tooltips` their long form; days from `future_from` are
## still to come. A pick whose repository or day is gone is dropped.
func set_rows(new_rows: Array[Dictionary], day_titles: PackedStringArray, day_tooltips: PackedStringArray,
		future_from: int) -> void:
	var picked_repo: String = String(_rows[_pick_row]["repo"]) if _pick_row >= 0 and _pick_row < _rows.size() else ""
	_rows = new_rows
	_day_titles = day_titles
	_day_tooltips = day_tooltips
	_future_from = future_from
	if _pick in [Pick.CELL, Pick.REPO, Pick.LEFT]:
		_pick_row = _row_of(picked_repo)
		if _pick_row < 0 or _pending(_pick_row) or (_pick == Pick.LEFT and int(_rows[_pick_row]["left"]) == 0):
			_pick = Pick.NONE
	update_minimum_size()
	queue_redraw()


func rows() -> Array[Dictionary]:
	return _rows


## What is picked: `{kind: Pick, repo ("" for a day or nothing), day (-1
## unless a cell or a day)}`.
func pick() -> Dictionary:
	var repo: String = String(_rows[_pick_row]["repo"]) if _pick in [Pick.CELL, Pick.REPO, Pick.LEFT] else ""
	var day: int = _pick_day if _pick in [Pick.CELL, Pick.DAY] else -1
	return {"kind": _pick, "repo": repo, "day": day}


## Picks `kind` of `repo` (its row) and `day`; NONE clears.
func set_pick(kind: Pick, repo: String = "", day: int = -1) -> void:
	var row: int = _row_of(repo)
	if kind in [Pick.CELL, Pick.REPO, Pick.LEFT] and (row < 0 or _pending(row)):
		kind = Pick.NONE
	_pick = kind
	_pick_row = row
	_pick_day = day
	queue_redraw()
	picked.emit()


## The shade step of `count` events: 0 (none) to 4.
static func step(count: int) -> int:
	var level: int = 0
	for threshold: int in STEPS:
		if count >= threshold:
			level += 1
	return level


# --- Layout -------------------------------------------------------------------

func _cell() -> Vector2:
	return Vector2(float(get_theme_constant(&"cell_width", THEME_TYPE)), float(get_theme_constant(&"cell_height", THEME_TYPE)))


func _gap() -> float:
	return float(get_theme_constant(&"gap", THEME_TYPE))


func _font() -> Font:
	return get_theme_font(&"font", &"Label")


func _font_size() -> int:
	return get_theme_font_size(&"font_size", &"Label")


## `row`'s days are still being read.
func _pending(row: int) -> bool:
	return bool(_rows[row].get("pending", false))


func _left_pending(row: int) -> bool:
	return bool(_rows[row].get("left_pending", false))


func _name_width() -> float:
	var widest: float = 0.0
	for row: Dictionary in _rows:
		var width: float = _font().get_string_size(String(row["name"]), HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size()).x
		if not String(row.get("host", "")).is_empty():
			width += HostChip.size_of(self, String(row["host"])).x + _chip_gap()
		widest = maxf(widest, width)
	return minf(widest + float(get_theme_constant(&"name_padding", THEME_TYPE)),
			float(get_theme_constant(&"name_max_width", THEME_TYPE)))


func _header_height() -> float:
	return float(get_theme_constant(&"header_height", THEME_TYPE))


## The rect of `column` (NAME_COLUMN, 0–6 days, LEFT_COLUMN) in `row` (-1
## the header). Everything starts a band's margin in, so a picked row's or
## day's band fits.
func _rect(row: int, column: int) -> Rect2:
	var cell: Vector2 = _cell()
	var gap: float = _gap()
	var inset: float = _inset()
	var y: float = _header_height() + inset + float(row) * (cell.y + gap) if row >= 0 else 0.0
	var h: float = cell.y if row >= 0 else _header_height()
	if column == NAME_COLUMN:
		return Rect2(inset, y, _name_width(), h)
	var x: float = inset + _name_width() + float(mini(column, 7)) * (cell.x + gap)
	if column == LEFT_COLUMN:
		x += float(get_theme_constant(&"left_gap", THEME_TYPE))
		return Rect2(x, y, float(get_theme_constant(&"left_width", THEME_TYPE)), h)
	return Rect2(x, y, cell.x, h)


## How far a band reaches past its cells.
func _inset() -> float:
	return float(get_theme_constant(&"band_margin", THEME_TYPE))


## A repository's band: its name through its Left cell.
func _row_band(row: int) -> Rect2:
	var first: Rect2 = _rect(row, NAME_COLUMN)
	return Rect2(Vector2(0.0, first.position.y - _inset()),
			Vector2(_rect(row, LEFT_COLUMN).end.x + _inset(), first.size.y + 2.0 * _inset()))


## A day's band: its header through its last cell.
func _day_band(day: int) -> Rect2:
	var top: Rect2 = _rect(-1, day)
	var bottom: Rect2 = _rect(_rows.size() - 1, day)
	return Rect2(top.position - Vector2(_inset(), 0.0),
			Vector2(top.size.x + 2.0 * _inset(), bottom.end.y + _inset() - top.position.y))


func _get_minimum_size() -> Vector2:
	var last: Rect2 = _rect(_rows.size() - 1, LEFT_COLUMN)
	return Vector2(last.end.x + _inset(), maxf(last.end.y + _inset(), _header_height()))


## The (column, row) under `at`, or (-2, -2).
func _hit(at: Vector2) -> Vector2i:
	for row: int in range(-1, _rows.size()):
		for column: int in range(NAME_COLUMN, LEFT_COLUMN + 1):
			if _rect(row, column).has_point(at):
				return Vector2i(column, row)
	return Vector2i(-2, -2)


func _row_of(repo: String) -> int:
	for i: int in _rows.size():
		if Paths.same(String(_rows[i]["repo"]), repo):
			return i
	return -1


# --- Drawing ------------------------------------------------------------------

func _draw() -> void:
	var muted: Color = get_theme_color(&"header_color", THEME_TYPE)
	var text: Color = get_theme_color(&"font_color", THEME_TYPE)
	var radius: int = get_theme_constant(&"radius", THEME_TYPE)
	# A picked or hovered repository or day: a band behind it.
	if _pick == Pick.REPO:
		_band(_row_band(_pick_row), true)
	elif _pick == Pick.DAY:
		_band(_day_band(_pick_day), true)
	if _hover.y >= 0 and _hover.x == NAME_COLUMN and not (_pick == Pick.REPO and _pick_row == _hover.y):
		_band(_row_band(_hover.y), false)
	elif _hover.y == -1 and _hover.x >= 0 and not (_pick == Pick.DAY and _pick_day == _hover.x):
		_band(_day_band(_hover.x), false)
	for day: int in 7:
		var lit: bool = (_pick in [Pick.DAY, Pick.CELL] and _pick_day == day) or _hover == Vector2i(day, -1)
		_text(_day_titles[day] if day < _day_titles.size() else "", _rect(-1, day), HORIZONTAL_ALIGNMENT_CENTER,
				text if lit else muted, lit)
	# The column's title may be wider than its counts ("Indietro"): it takes
	# half the gap on each side.
	var left_gap: float = float(get_theme_constant(&"left_gap", THEME_TYPE)) / 2.0
	_text(tr("Left"), _rect(-1, LEFT_COLUMN).grow_individual(left_gap, 0.0, left_gap, 0.0), HORIZONTAL_ALIGNMENT_CENTER, text if _pick == Pick.LEFT else muted,
			_pick == Pick.LEFT)
	for row: int in _rows.size():
		var data: Dictionary = _rows[row]
		var lit_row: bool = (_pick in [Pick.NONE, Pick.DAY] or _pick_row == row) and not _pending(row)
		_name_cell(row, data, text if lit_row else muted)
		if data.has("unreachable"):
			# An SSH host that couldn't be read: its error over the week.
			var week: Rect2 = _rect(row, 0).merge(_rect(row, 6))
			_text(String(data["unreachable"]), week.grow_side(SIDE_LEFT, -4.0), HORIZONTAL_ALIGNMENT_LEFT,
					get_theme_color(&"font_color", &"ErrorLabel"))
			continue
		var days: Array = data["days"]
		for day: int in 7:
			var rect: Rect2 = _rect(row, day)
			if day >= _future_from:
				_dashed(rect.grow(-0.5), get_theme_color(&"future_border", THEME_TYPE))
				continue
			if _pending(row):
				_placeholder(rect)
				continue
			var box: StyleBoxFlat = StyleBoxFlat.new()
			box.set_corner_radius_all(radius)
			box.bg_color = get_theme_color(&"shade_%d" % step(int(days[day])), THEME_TYPE)
			if Vector2i(day, row) == _hover:
				box.border_color = get_theme_color(&"hover_border", THEME_TYPE)
				box.set_border_width_all(2)
			draw_style_box(box, rect)
			if _pick == Pick.CELL and _pick_row == row and _pick_day == day:
				_ring(rect)
		var left: int = int(data["left"])
		if _left_pending(row):
			_placeholder(_rect(row, LEFT_COLUMN))
		elif left > 0:
			var left_rect: Rect2 = _rect(row, LEFT_COLUMN)
			var chip: StyleBoxFlat = StyleBoxFlat.new()
			chip.set_corner_radius_all(radius)
			chip.bg_color = get_theme_color(&"left_bg", THEME_TYPE)
			if Vector2i(LEFT_COLUMN, row) == _hover:
				chip.border_color = get_theme_color(&"left_color", THEME_TYPE)
				chip.set_border_width_all(1)
			draw_style_box(chip, left_rect)
			_text(str(left), left_rect, HORIZONTAL_ALIGNMENT_CENTER, get_theme_color(&"left_color", THEME_TYPE), true)
			if _pick == Pick.LEFT and _pick_row == row:
				_ring(left_rect)


## A row's name, with its host chip after it on an SSH host (dimmed when the
## host couldn't be reached).
func _name_cell(row: int, data: Dictionary, color: Color) -> void:
	var rect: Rect2 = _rect(row, NAME_COLUMN).grow_side(SIDE_RIGHT, -8.0)
	var host: String = String(data.get("host", ""))
	if host.is_empty():
		_text(String(data["name"]), rect, HORIZONTAL_ALIGNMENT_LEFT, color, true)
		return
	var chip: Vector2 = HostChip.size_of(self, host)
	var font: Font = get_theme_font(&"name_font", THEME_TYPE)
	var name_width: float = minf(font.get_string_size(String(data["name"]), HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size()).x + 1.0,
			maxf(0.0, rect.size.x - chip.x - _chip_gap()))
	_text(String(data["name"]), Rect2(rect.position, Vector2(name_width, rect.size.y)), HORIZONTAL_ALIGNMENT_LEFT, color, true)
	HostChip.draw_on(self, Vector2(rect.position.x + name_width + _chip_gap(), rect.position.y + (rect.size.y - chip.y) / 2.0),
			chip.y, host, data.has("unreachable"))


func _chip_gap() -> float:
	return float(get_theme_constant(&"tab_gap", HostChip.THEME_TYPE))


## A cell still being read: the empty shade, fainter.
func _placeholder(rect: Rect2) -> void:
	var box: StyleBoxFlat = StyleBoxFlat.new()
	box.set_corner_radius_all(get_theme_constant(&"radius", THEME_TYPE))
	box.bg_color = get_theme_color(&"pending_color", THEME_TYPE)
	draw_style_box(box, rect)


## A day still to come: a dashed outline, nothing inside.
func _dashed(rect: Rect2, color: Color) -> void:
	var corners: PackedVector2Array = [rect.position, Vector2(rect.end.x, rect.position.y), rect.end,
			Vector2(rect.position.x, rect.end.y), rect.position]
	for i: int in 4:
		draw_dashed_line(corners[i], corners[i + 1], color, 1.0, 3.0, true, true)


## `value` in `rect`, trimmed with an ellipsis when it does not fit.
func _text(value: String, rect: Rect2, align: HorizontalAlignment, color: Color, bold: bool = false) -> void:
	var font: Font = get_theme_font(&"name_font", THEME_TYPE) if bold else _font()
	var size_px: int = _font_size()
	var line: TextLine = TextLine.new()
	line.add_string(value, font, size_px)
	line.width = rect.size.x
	line.alignment = align
	line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	var y: float = rect.position.y + (rect.size.y - line.get_size().y) / 2.0
	line.draw(get_canvas_item(), Vector2(rect.position.x, y), color)


## The ring around a picked cell or Left cell, a little away from it.
func _ring(rect: Rect2) -> void:
	var ring: StyleBoxFlat = StyleBoxFlat.new()
	ring.draw_center = false
	ring.set_corner_radius_all(get_theme_constant(&"radius", THEME_TYPE) + 3)
	ring.border_color = get_theme_color(&"pick_color", THEME_TYPE)
	ring.set_border_width_all(2)
	draw_style_box(ring, rect.grow(3.0))


## A band behind a picked (or, lighter, hovered) repository or day.
func _band(rect: Rect2, strong: bool) -> void:
	var box: StyleBoxFlat = StyleBoxFlat.new()
	box.set_corner_radius_all(get_theme_constant(&"radius", THEME_TYPE) + 4)
	box.bg_color = get_theme_color(&"band_color" if strong else &"band_hover_color", THEME_TYPE)
	if strong:
		box.border_color = get_theme_color(&"band_border", THEME_TYPE)
		box.set_border_width_all(1)
	draw_style_box(box, rect)


# --- Input --------------------------------------------------------------------

func _gui_input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		var hit: Vector2i = _hit(motion.position)
		if not _pickable(hit):
			hit = Vector2i(-2, -2)
		if hit != _hover:
			_hover = hit
			queue_redraw()
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if _pickable(hit) else Control.CURSOR_ARROW
		return
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button != null and button.pressed and button.button_index == MOUSE_BUTTON_LEFT:
		var hit: Vector2i = _hit(button.position)
		if _pickable(hit):
			grab_focus()
			_pick_at(hit)
			accept_event()
		return
	var key: InputEventKey = event as InputEventKey
	if key == null or not key.pressed:
		return
	match key.keycode:
		KEY_ESCAPE:
			if _pick != Pick.NONE:
				set_pick(Pick.NONE)
				accept_event()
		KEY_LEFT, KEY_RIGHT, KEY_UP, KEY_DOWN:
			_move(key.keycode)
			accept_event()


func _pickable(hit: Vector2i) -> bool:
	var column: int = hit.x
	var row: int = hit.y
	if row == -1:
		return column >= 0 and column < 7
	if row < 0 or row >= _rows.size():
		return false
	if column == LEFT_COLUMN:
		return int(_rows[row]["left"]) > 0 and not _left_pending(row)
	if _pending(row):
		return false
	return column == NAME_COLUMN or (column >= 0 and column < mini(7, _future_from))


func _pick_at(hit: Vector2i) -> void:
	var repo: String = String(_rows[hit.y]["repo"]) if hit.y >= 0 else ""
	if hit.y == -1:
		set_pick(Pick.DAY, "", hit.x)
	elif hit.x == NAME_COLUMN:
		set_pick(Pick.REPO, repo)
	elif hit.x == LEFT_COLUMN:
		set_pick(Pick.LEFT, repo)
	else:
		set_pick(Pick.CELL, repo, hit.x)


## Arrow keys walk the pickable places: the day headers (row -1), the names,
## the days that have come and the Left cells.
func _move(keycode: Key) -> void:
	if _rows.is_empty():
		return
	var at: Vector2i = Vector2i(0, 0)
	match _pick:
		Pick.CELL:
			at = Vector2i(_pick_day, _pick_row)
		Pick.REPO:
			at = Vector2i(NAME_COLUMN, _pick_row)
		Pick.DAY:
			at = Vector2i(_pick_day, -1)
		Pick.LEFT:
			at = Vector2i(LEFT_COLUMN, _pick_row)
		Pick.NONE:
			_pick_at(Vector2i(0, 0) if _pickable(Vector2i(0, 0)) else Vector2i(NAME_COLUMN, 0))
			return
	var step_by: Vector2i = {KEY_LEFT: Vector2i(-1, 0), KEY_RIGHT: Vector2i(1, 0), KEY_UP: Vector2i(0, -1),
			KEY_DOWN: Vector2i(0, 1)}[keycode]
	var next: Vector2i = at
	for attempt: int in 12:
		next += step_by
		if next.x < NAME_COLUMN or next.x > LEFT_COLUMN or next.y < -1 or next.y >= _rows.size():
			return
		if _pickable(next):
			_pick_at(next)
			return


func _get_tooltip(at_position: Vector2) -> String:
	var hit: Vector2i = _hit(at_position)
	if hit.y == -1 and hit.x >= 0 and hit.x < 7:
		return _day_tooltips[hit.x] if hit.x < _day_tooltips.size() else ""
	if hit.y < 0 or hit.y >= _rows.size():
		return ""
	var data: Dictionary = _rows[hit.y]
	if data.has("unreachable") and hit.x != LEFT_COLUMN:
		return String(data["unreachable_tip"])
	if hit.x == NAME_COLUMN:
		var path: String = String(Core.ssh_location(String(data["repo"])).get("display", String(data["repo"]))).replace("\\", "/")
		return path if String(data["name"]) == path.get_file() else "%s\n%s" % [data["name"], path]
	if _pending(hit.y) or (hit.x == LEFT_COLUMN and _left_pending(hit.y)):
		return tr("Reading…")
	if hit.x >= 0 and hit.x < 7:
		return (data["tooltips"] as Array)[hit.x] if hit.x < _future_from else ""
	return ""
