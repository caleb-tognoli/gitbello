class_name StreamStrip
extends Control
## The scroll column of History's All files mode (`DiffStream`): one strip
## over the whole stream, as wide as a diff's strip without its minimap,
## mapping the stream by its laid-out heights (card headers and bodies,
## collapsed headers, group rows).
##
## A notch on its left edge marks where each file (or group row) starts,
## left out when closer than `file_mark_gap` to the one before. Right of the
## notches: the change marks of the loaded open cards
## (`RepoSession.stream_overview`); an open card not loaded yet gets a dimmed
## estimate, its stretch split removed/added by its line counts, until it
## loads. While the stream's Find bar has a text, its matches
## (`RepoSession.stream_find_overview`: by a loaded card's rows, else by
## their place in the whole file; a collapsed card's on its header) and the
## current one, taller. The thumb shows the part on screen. A click or drag
## scrolls there; the wheel scrolls the stream.

const THEME_TYPE: StringName = &"DiffMinimap"

## The stream this scrolls.
var stream: DiffStream = null
## The Find bar has a text: its marks show.
var finding: bool = false:
	set(value):
		if value != finding:
			finding = value
			invalidate()
## Where the Find bar's current match is, 0..1; -1 for none.
var find_position: float = -1.0:
	set(value):
		if not is_equal_approx(value, find_position):
			find_position = value
			queue_redraw()

var _flags: PackedByteArray = PackedByteArray()
var _found: PackedByteArray = PackedByteArray()
## `(top, bottom, removed share)` in pixels of the strip, per unloaded card.
var _estimates: Array[Vector3] = []
var _notches: PackedFloat32Array = PackedFloat32Array()
var _valid: bool = false
var _hovered: bool = false
var _dragging: bool = false
## Microseconds of each refetch of the marks and of each draw (docs/perf.md).
var _refetch_usec: PackedInt64Array = PackedInt64Array()
var _draw_usec: PackedInt64Array = PackedInt64Array()


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	focus_mode = Control.FOCUS_NONE
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	mouse_exited.connect(func() -> void: _set_hovered(false))


func _notification(what: int) -> void:
	if what == NOTIFICATION_RESIZED or what == NOTIFICATION_THEME_CHANGED:
		invalidate()


func column_width() -> float:
	return float(get_theme_constant(&"strip_only_width", THEME_TYPE))


## The marks are fetched again on the next draw (heights, cards or matches
## changed).
func invalidate() -> void:
	_valid = false
	queue_redraw()


## What the strip shows, for tests: `{flags, found, estimates, notches}`
## (fetched now if needed).
func marks() -> Dictionary:
	_refetch_if_needed()
	return {"flags": _flags, "found": _found, "estimates": _estimates.duplicate(), "notches": _notches}


## Refetch and draw times in microseconds, then cleared (the bench).
func take_timings() -> Dictionary:
	var out: Dictionary = {"refetch": _refetch_usec, "draw": _draw_usec}
	_refetch_usec = PackedInt64Array()
	_draw_usec = PackedInt64Array()
	return out


## The strip's y of stream pixel `y`.
func y_of(stream_y: float) -> float:
	return stream_y / maxf(1.0, stream.content_height()) * size.y


func _refetch_if_needed() -> void:
	if _valid or stream == null or stream.session == null:
		return
	var started: int = Time.get_ticks_usec()
	_valid = true
	var buckets: int = maxi(1, int(size.y))
	var heights: PackedFloat64Array = stream.entry_heights()
	var split: bool = Core.diff_mode("text") == "split"
	_flags = stream.session.stream_overview(heights, split, buckets, false)
	_found = stream.session.stream_find_overview(heights, buckets, stream.header_height(),
			stream.row_height(), split) if finding else PackedByteArray()
	_estimates.clear()
	_notches = PackedFloat32Array()
	var gap: float = float(get_theme_constant(&"file_mark_gap", THEME_TYPE))
	var last: float = -INF
	for index: int in stream.entry_count():
		var top: float = y_of(stream.entry_top(index))
		if index > 0 and top - last >= gap:
			_notches.append(top)
			last = top
		var data: Dictionary = stream.entry(index)
		if String(data.get("kind", "")) != "file" or bool(data.get("collapsed", false)):
			continue
		var state: String = String(data.get("state", "none"))
		var added: int = int(data.get("additions", -1))
		var removed: int = int(data.get("deletions", -1))
		if state == "ready" or state == "error" or added < 0 or removed < 0 or added + removed == 0:
			continue
		var body: float = y_of(stream.entry_top(index) + stream.header_height())
		var bottom: float = y_of(stream.entry_top(index) + stream.entry_height(index))
		if bottom > body:
			_estimates.append(Vector3(body, bottom, float(removed) / float(added + removed)))
	_refetch_usec.append(Time.get_ticks_usec() - started)


func _draw() -> void:
	if stream == null or stream.entry_count() == 0:
		return
	_refetch_if_needed()
	var started: int = Time.get_ticks_usec()
	draw_rect(Rect2(Vector2.ZERO, size), get_theme_color(&"strip_background", THEME_TYPE))
	var room: float = float(get_theme_constant(&"file_mark_room", THEME_TYPE))
	var area: Rect2 = Rect2(room, 0.0, maxf(1.0, size.x - room), size.y)
	var added: Color = get_theme_color(&"added_mark", THEME_TYPE)
	var removed: Color = get_theme_color(&"removed_mark", THEME_TYPE)
	var dim: float = get_theme_constant(&"left_out_percent", THEME_TYPE) / 100.0
	for estimate: Vector3 in _estimates:
		var height: float = maxf(1.0, estimate.y - estimate.x)
		var split: float = area.size.x * estimate.z
		draw_rect(Rect2(area.position.x, estimate.x, split, height), Color(removed, dim))
		draw_rect(Rect2(area.position.x + split, estimate.x, area.size.x - split, height), Color(added, dim))
	var step: float = size.y / maxf(1.0, float(_flags.size()))
	for run: Vector3i in MarkStrip.runs(_flags):
		_draw_marks(area, run.x * step, run.y * step, run.z, added, removed, dim)
	_draw_found(area)
	var thumb: Rect2 = thumb_rect()
	if thumb.size.y > 0.0:
		draw_rect(thumb, get_theme_color(&"thumb_hover_color" if _hovered or _dragging else &"thumb_color", THEME_TYPE))
	draw_line(Vector2(0.5, 0.0), Vector2(0.5, size.y), get_theme_color(&"border_color", THEME_TYPE))
	var mark: Color = get_theme_color(&"file_mark_color", THEME_TYPE)
	var mark_size: Vector2 = Vector2(float(get_theme_constant(&"file_mark_width", THEME_TYPE)),
			float(get_theme_constant(&"file_mark_height", THEME_TYPE)))
	for y: float in _notches:
		draw_rect(Rect2(Vector2(0.0, roundf(y)), mark_size), mark)
	_draw_usec.append(Time.get_ticks_usec() - started)


func _draw_marks(strip: Rect2, top: float, height: float, flags: int, added: Color, removed: Color, dim: float) -> void:
	var alpha: float = dim if flags & DiffMinimap.LEFT_OUT else 1.0
	var height_px: float = maxf(1.0, height)
	if flags & DiffMinimap.ADDED and flags & DiffMinimap.REMOVED:
		var half: float = strip.size.x / 2.0
		draw_rect(Rect2(strip.position.x, top, half, height_px), Color(removed, alpha))
		draw_rect(Rect2(strip.position.x + half, top, strip.size.x - half, height_px), Color(added, alpha))
	elif flags & (DiffMinimap.ADDED | DiffMinimap.REMOVED):
		draw_rect(Rect2(strip.position.x, top, strip.size.x, height_px),
				Color(added if flags & DiffMinimap.ADDED else removed, alpha))


func _draw_found(strip: Rect2) -> void:
	if _found.is_empty():
		return
	var step: float = size.y / maxf(1.0, float(_found.size()))
	var height: float = float(get_theme_constant(&"find_mark", THEME_TYPE))
	var color: Color = get_theme_color(&"find_color", THEME_TYPE)
	for run: Vector3i in MarkStrip.runs(_found):
		draw_rect(Rect2(strip.position.x, run.x * step, strip.size.x, maxf(height, run.y * step)), color)
	if find_position >= 0.0:
		var current: float = float(get_theme_constant(&"find_current_mark", THEME_TYPE))
		var y: float = clampf(find_position * size.y - current / 2.0, 0.0, maxf(0.0, size.y - current))
		draw_rect(Rect2(strip.position.x, y, strip.size.x, current), get_theme_color(&"find_current_color", THEME_TYPE))


## The part of the stream on screen; empty when it all fits.
func thumb_rect() -> Rect2:
	if stream == null or stream.content_height() <= stream.size.y:
		return Rect2()
	var content: float = stream.content_height()
	var least: float = float(get_theme_constant(&"min_thumb", THEME_TYPE))
	var height: float = maxf(least, stream.size.y / content * size.y)
	var top: float = clampf(stream.scroll_offset() / content * size.y, 0.0, maxf(0.0, size.y - height))
	return Rect2(0.0, top, size.x, height)


func _gui_input(event: InputEvent) -> void:
	if stream == null:
		return
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button != null:
		if button.pressed and button.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var direction: float = -1.0 if button.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0
			var factor: float = button.factor if button.factor > 0.0 else 1.0
			stream.set_scroll_offset(stream.scroll_offset() + direction * factor * VirtualList.WHEEL_ROWS * stream.row_height())
			accept_event()
		elif button.button_index == MOUSE_BUTTON_LEFT:
			_dragging = button.pressed
			if button.pressed:
				center_on(button.position.y)
			queue_redraw()
			accept_event()
		return
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion == null:
		return
	if _dragging and (motion.button_mask & MOUSE_BUTTON_MASK_LEFT) != 0:
		center_on(motion.position.y)
		accept_event()
	_set_hovered(true)


## Scrolls the stream so the point at strip `y` is in the middle of the view.
func center_on(y: float) -> void:
	var fraction: float = clampf(y / maxf(1.0, size.y), 0.0, 1.0)
	stream.set_scroll_offset(fraction * stream.content_height() - stream.size.y / 2.0)


func _set_hovered(hovered: bool) -> void:
	if hovered != _hovered:
		_hovered = hovered
		queue_redraw()
