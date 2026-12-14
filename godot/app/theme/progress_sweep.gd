class_name ProgressSweep
extends Control
## A `ProgressBar`'s indeterminate sweep, drawn with the track's rounded ends.
## Godot cuts its own chunk to the bar's rectangle, so where the chunk enters
## and leaves the bar it is a sliver with a square end over the track's
## rounded one. `ThemeManager.install_rounded_corners` adds one to every
## progress bar: while the bar is indeterminate it hides the bar's own fill
## and draws the chunk here, never narrower than the fill's rounding, against
## the bar's ends. It follows the bar's redraws (Godot redraws an
## indeterminate bar every frame), so an idle bar costs nothing.

const NODE_NAME: StringName = &"ProgressSweep"
## Slowest sweep, in pixels a second (Godot's pace is half the bar a second).
const MIN_SPEED: float = 80.0

var _no_fill: StyleBoxEmpty = StyleBoxEmpty.new()

var _bar: ProgressBar = null
## The bar's own fill, kept while it is hidden.
var _fill: StyleBox = null
var _sweeping: bool = false
var _reading: bool = false
var _started_msec: int = 0


## Adds the sweep to `bar` once (deferred: the bar may be entering the tree).
static func attach(bar: ProgressBar) -> void:
	if bar.has_meta(NODE_NAME):
		return
	bar.set_meta(NODE_NAME, true)
	var sweep: ProgressSweep = ProgressSweep.new()
	sweep.name = NODE_NAME
	sweep._bar = bar
	sweep.mouse_filter = Control.MOUSE_FILTER_IGNORE
	sweep.set_anchors_preset(Control.PRESET_FULL_RECT)
	_join.call_deferred(sweep)


## Puts `sweep` on its bar, or frees it when the bar went first (static: an
## object can't free itself in its own deferred call).
static func _join(sweep: ProgressSweep) -> void:
	var bar: ProgressBar = sweep._bar
	if not is_instance_valid(bar) or bar.is_queued_for_deletion():
		sweep.free()
		return
	bar.add_child(sweep, false, Node.INTERNAL_MODE_BACK)
	bar.draw.connect(sweep._follow)
	bar.queue_redraw()


## The chunk's span along the bar at `seconds` into the sweep, for a bar of
## `length` by `thickness` whose fill is at least `least` wide.
static func span(seconds: float, length: float, thickness: float, least: float) -> Vector2:
	var chunk: float = minf(length, thickness) * 2.0
	var travel: float = length + chunk
	var front: float = fmod(seconds * maxf(MIN_SPEED, length / 2.0), travel)
	var start: float = maxf(front - chunk, 0.0)
	var end: float = minf(front, length)
	least = minf(least, length)
	if end - start < least:
		if start <= 0.0:
			end = least
		else:
			start = length - least
	return Vector2(start, end)


func _follow() -> void:
	var sweeping: bool = _bar.indeterminate
	if sweeping != _sweeping:
		_sweeping = sweeping
		_started_msec = Time.get_ticks_msec()
		_set_fill_hidden.call_deferred(sweeping)
	queue_redraw()


func _set_fill_hidden(hide_fill: bool) -> void:
	if hide_fill:
		_fill = _bar.get_theme_stylebox(&"fill")
		_bar.add_theme_stylebox_override(&"fill", _no_fill)
	else:
		_bar.remove_theme_stylebox_override(&"fill")
		_fill = null
	queue_redraw()


func _notification(what: int) -> void:
	# A theme switch while sweeping: read the bar's new fill.
	if what == NOTIFICATION_THEME_CHANGED and _fill != null and not _reading:
		_reading = true
		_bar.remove_theme_stylebox_override(&"fill")
		_fill = _bar.get_theme_stylebox(&"fill")
		_bar.add_theme_stylebox_override(&"fill", _no_fill)
		_reading = false


func _draw() -> void:
	if not _sweeping or _fill == null:
		return
	var seconds: float = float(Time.get_ticks_msec() - _started_msec) / 1000.0
	var along: Vector2 = span(seconds, size.x, size.y, _fill.get_minimum_size().x)
	if along.y > along.x:
		draw_style_box(_fill, Rect2(along.x, 0.0, along.y - along.x, size.y))
