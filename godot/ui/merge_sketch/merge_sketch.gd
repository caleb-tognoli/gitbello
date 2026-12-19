class_name MergeSketch
extends Control
## A small schematic of what a merge dialog strategy makes of the history
## (UX.md Merge with preview), drawn in the hover card of its segment: the
## current branch's lane below, the source's above, forking from their merge
## base, and the result's new commits as outlined rings. One dot per commit
## up to `MAX_DOTS` a lane; past that, a dot, a dashed gap with the count and
## the last two. Colours and sizes come from the History graph's theme
## (`GraphView`) and `MergeSketch`'s.
##
## Strategies: `merge` (a merge commit with two parents), `squash` (one new
## commit on the current branch, the source's commits dimmed), `ff` (the
## current branch's label moves to the source's tip), `rebase` (the current
## branch's commits replayed after the source's tip, the old ones dimmed),
## `pick` (the picked commits copied onto the current branch; the source lane
## has no name) and `changes` (their changes left uncommitted on it).

const THEME_TYPE: StringName = &"MergeSketch"
## Commits drawn one dot each on a lane; more are elided.
const MAX_DOTS: int = 4
## Branch names longer than this are cut with an ellipsis.
const MAX_NAME: int = 24

var _strategy: String = "merge"
var _here: String = ""
var _source: String = ""
var _own: int = 0
var _incoming: int = 0

## Drawing state, worked out by `_layout` from the theme.
var _step: float = 1.0
var _radius: float = 1.0
var _line: float = 1.0
var _dash: float = 1.0
var _top: float = 0.0
var _bottom: float = 0.0
var _font: Font = null
var _font_size: int = 12


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE


## Draws `strategy` for the current branch `here` with `own` commits of its
## own since the base and the source `source` with `incoming` new ones.
func show_strategy(strategy: String, here: String, source: String, own: int, incoming: int) -> MergeSketch:
	_strategy = strategy
	_here = short_name(here)
	_source = short_name(source)
	_own = maxi(0, own)
	_incoming = maxi(1, incoming)
	_fit()
	queue_redraw()
	return self


## What is drawn, for tests and visual scripts: each lane's commits and the
## result, `"main: 2 · topic: 3 · merge commit"`.
func summary() -> String:
	var source: String = _source if not _source.is_empty() else "?"
	match _strategy:
		"merge":
			return "%s: %d · %s: %d · merge commit" % [_here, _own, source, _incoming]
		"squash":
			return "%s: %d · %s: %d dimmed · 1 new on %s" % [_here, _own, source, _incoming, _here]
		"ff":
			return "%s: 0 · %s: %d · %s moves to the tip" % [_here, source, _incoming, _here]
		"rebase":
			return "%s: %d dimmed · %s: %d · %d replayed" % [_here, _own, source, _incoming, _own]
		"pick":
			return "%s · %d picked · %d copied" % [_here, _incoming, _incoming]
		"changes":
			return "%s · %d picked · Changes" % [_here, _incoming]
	return ""


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED or what == NOTIFICATION_ENTER_TREE:
		_fit()
		queue_redraw()


## Reads the theme and sizes the control to its drawing.
func _layout() -> void:
	_step = float(get_theme_constant(&"step", THEME_TYPE))
	_radius = float(get_theme_constant(&"node_radius", GraphView.THEME_TYPE))
	_line = float(get_theme_constant(&"line_width", GraphView.THEME_TYPE))
	_dash = float(get_theme_constant(&"gap_dash", GraphView.THEME_TYPE))
	_font = get_theme_font(&"font", THEME_TYPE)
	_font_size = get_theme_font_size(&"font_size", THEME_TYPE)
	var text_height: float = _font.get_height(_font_size) if _font != null else 0.0
	_top = text_height + _radius
	_bottom = _top + float(get_theme_constant(&"lane_gap", THEME_TYPE))


func _fit() -> void:
	_layout()
	var label_gap: float = float(get_theme_constant(&"label_gap", THEME_TYPE))
	var end: Vector2 = _end()
	var label_width: float = _text_width(_end_label()) if not _end_label().is_empty() else 0.0
	var width: float = end.x + _radius * 2.0 + label_gap + label_width
	var source_label: String = _source_label()
	if not source_label.is_empty():
		width = maxf(width, _source_label_at().x + _text_width(source_label) + _radius)
	var text_height: float = _font.get_height(_font_size) if _font != null else 0.0
	custom_minimum_size = Vector2(ceilf(width), ceilf(_bottom + _radius + text_height))


func _draw() -> void:
	_layout()
	var here_color: Color = _lane(0)
	var source_color: Color = _lane(1)
	var result: Color = get_theme_color(&"result_color", THEME_TYPE)
	var dim: float = float(get_theme_constant(&"dim_percent", THEME_TYPE)) / 100.0
	var base: Vector2 = Vector2(_radius, _bottom)
	var own_end: float = _lane_end(_own)
	var in_end: float = _lane_end(_incoming)
	var fork: Vector2 = Vector2(base.x + _step, _top)
	var source_dim: bool = _strategy == "squash"
	var here_dim: bool = _strategy == "rebase"
	# The source lane: forking from the base, its commits, its name.
	var source_alpha: float = dim if source_dim else 1.0
	_curve(base, fork, Color(source_color, source_alpha), source_dim)
	_lane_line(fork.x, in_end, _top, Color(source_color, source_alpha), source_dim)
	_dots(_incoming, _top, Color(source_color, source_alpha), false)
	# The current branch's lane: the base, its own commits.
	var here_line_end: float = maxf(own_end, base.x)
	_lane_line(base.x, here_line_end, _bottom, Color(here_color, dim if here_dim else 1.0), here_dim)
	_node(base, here_color, false)
	if _own > 0:
		_dots(_own, _bottom, Color(here_color, dim if here_dim else 1.0), false, base.x)
	var end: Vector2 = _end()
	match _strategy:
		"merge":
			_lane_line(here_line_end, end.x, _bottom, here_color, false)
			_curve(Vector2(in_end, _top), end, source_color, false)
			_node(end, result, true)
		"squash", "pick":
			_lane_line(here_line_end, end.x, _bottom, here_color, false)
			if _strategy == "pick":
				_dots(_incoming, _bottom, result, true, here_line_end)
			else:
				_node(end, result, true)
		"ff":
			_node(end, result, true)
		"rebase":
			_lane_line(in_end, end.x, _top, here_color, false)
			_dots(maxi(_own, 1), _top, result, true, in_end)
		"changes":
			_lane_line(here_line_end, end.x - _radius, _bottom, result, true)
			var box: Rect2 = Rect2(end - Vector2(_radius, _radius) * 1.5, Vector2(_radius, _radius) * 3.0)
			draw_rect(box, get_theme_color(&"background_color", THEME_TYPE))
			draw_rect(box, result, false, _line, true)
	# Names: the source's at its tip (when it moved nowhere), the current
	# branch's where its tip ends up.
	var label_gap: float = float(get_theme_constant(&"label_gap", THEME_TYPE))
	var text_color: Color = get_theme_color(&"label_color", THEME_TYPE)
	var source_label: String = _source_label()
	if not source_label.is_empty():
		_text(_source_label_at(), source_label, text_color)
	_text(Vector2(end.x + _radius * 1.5 + label_gap, end.y), _end_label(), text_color)


## Where the current branch's tip ends up.
func _end() -> Vector2:
	var own_end: float = maxf(_lane_end(_own), _radius)
	var in_end: float = _lane_end(_incoming)
	match _strategy:
		"merge":
			return Vector2(maxf(own_end, in_end) + _step, _bottom)
		"squash", "changes":
			return Vector2(own_end + _step, _bottom)
		"pick":
			return Vector2(own_end + _step * float(mini(_incoming, MAX_DOTS)), _bottom)
		"ff":
			return Vector2(in_end, _top)
		"rebase":
			return Vector2(in_end + _step * float(mini(maxi(_own, 1), MAX_DOTS)), _top)
	return Vector2(own_end, _bottom)


## The source's tip, where its name goes.
func _source_tip() -> Vector2:
	return Vector2(_lane_end(_incoming), _top)


## Where the source's name starts: above its lane, past its tip, clear of
## the edge that leaves the tip for the merge commit.
func _source_label_at() -> Vector2:
	var text_height: float = _font.get_height(_font_size) if _font != null else 0.0
	return Vector2(_source_tip().x + _radius, _top - _radius - text_height / 2.0)


## The source's name, or "" where it has none or the current branch's name
## takes its place.
func _source_label() -> String:
	if _strategy in ["pick", "changes", "ff"]:
		return ""
	return _source


## The name at the current branch's tip.
func _end_label() -> String:
	return tr("Changes") if _strategy == "changes" else _here


## The x of the last of `count` commits drawn after the base.
func _lane_end(count: int) -> float:
	if count <= 0:
		return _radius
	return _radius + _step * float(mini(count, MAX_DOTS))


## `count` commits on the lane at `y`, after `start_x` (the base's x): one dot
## each up to `MAX_DOTS`, else a dot, a dashed gap with the count, two dots.
func _dots(count: int, y: float, color: Color, outlined: bool, start_x: float = -1.0) -> void:
	var start: float = start_x if start_x >= 0.0 else _radius
	if count <= MAX_DOTS:
		for i: int in count:
			_node(Vector2(start + _step * float(i + 1), y), color, outlined)
		return
	var first: float = start + _step
	var gap_end: float = start + _step * 3.0
	# The gap: the lane drawn dashed between the first dot and the last two.
	draw_line(Vector2(first, y), Vector2(gap_end, y), get_theme_color(&"background_color", THEME_TYPE), _line + 2.0)
	draw_dashed_line(Vector2(first, y), Vector2(gap_end, y), color, _line, _dash, true, true)
	_node(Vector2(first, y), color, outlined)
	_node(Vector2(gap_end, y), color, outlined)
	_node(Vector2(start + _step * 4.0, y), color, outlined)
	var count_text: String = str(count)
	var above: bool = y <= _top
	var at: Vector2 = Vector2((first + gap_end - _text_width(count_text)) / 2.0, y)
	var text_height: float = _font.get_height(_font_size) if _font != null else 0.0
	at.y = y - _radius - 2.0 - text_height / 2.0 if above else y + _radius + 2.0 + text_height / 2.0
	_text(at, count_text, get_theme_color(&"label_color", THEME_TYPE))


func _node(at: Vector2, color: Color, outlined: bool) -> void:
	if outlined:
		draw_circle(at, _radius + _line / 2.0, get_theme_color(&"background_color", THEME_TYPE), true, -1.0, true)
		draw_circle(at, _radius + _line / 2.0, color, false, _line, true)
	else:
		draw_circle(at, _radius, color, true, -1.0, true)


func _lane_line(from_x: float, to_x: float, y: float, color: Color, dashed: bool) -> void:
	if to_x <= from_x:
		return
	if dashed:
		draw_dashed_line(Vector2(from_x, y), Vector2(to_x, y), color, _line, _dash, true, true)
	else:
		draw_line(Vector2(from_x, y), Vector2(to_x, y), color, _line, true)


## A lane changing rows between `from` and `to`, as History's edges bend.
func _curve(from: Vector2, to: Vector2, color: Color, dashed: bool) -> void:
	var points: PackedVector2Array = PackedVector2Array()
	var segments: int = 12
	for i: int in segments + 1:
		var t: float = float(i) / float(segments)
		var eased: float = t * t * (3.0 - 2.0 * t)
		points.append(Vector2(lerpf(from.x, to.x, t), lerpf(from.y, to.y, eased)))
	if dashed:
		for i: int in range(0, segments, 2):
			draw_line(points[i], points[i + 1], color, _line, true)
	else:
		draw_polyline(points, color, _line, true)


## `text` with its left edge at `at.x`, centred on `at.y`.
func _text(at: Vector2, text: String, color: Color) -> void:
	if _font == null or text.is_empty():
		return
	var baseline: float = at.y - _font.get_height(_font_size) / 2.0 + _font.get_ascent(_font_size)
	draw_string(_font, Vector2(at.x, baseline), text, HORIZONTAL_ALIGNMENT_LEFT, -1.0, _font_size, color)


func _text_width(text: String) -> float:
	return _font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1.0, _font_size).x if _font != null else 0.0


## `branch` cut to `MAX_NAME` characters, as the sketch and its card show it.
static func short_name(branch: String) -> String:
	return branch if branch.length() <= MAX_NAME else branch.left(MAX_NAME - 1) + "…"


func _lane(index: int) -> Color:
	return get_theme_color(StringName("lane_%d" % index), GraphView.THEME_TYPE)
