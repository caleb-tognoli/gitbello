class_name GraphView
extends RefCounted
## Draws history-graph lanes and nodes for one row from core's lane data
## (ARCHITECTURE §3.7, §3.9). Used by the commit list, which owns the scroll container.
##
## Geometry is built once per row and cached by the caller; drawing a row is
## one `draw_multiline_colors` call plus a circle. An edge that skips commits
## hidden by History's only-matches (segment kind + `GAP`) is drawn dashed.
## Lanes from `max_lanes` on (Settings → Interface → Graph lanes) fold into
## one overflow lane after them, drawn dashed in the theme's faded grey, with
## a small hollow dot for a commit in a folded lane.

const THEME_TYPE: StringName = &"GraphView"
const PALETTE_SIZE: int = 8

enum SegmentKind { PASS = 0, IN = 1, OUT = 2 }

## Added to a segment's kind when its edge skips hidden commits.
const GAP: int = 4


## Cached drawing data for one row, in row-local coordinates.
class RowGeometry:
	extends RefCounted
	var points: PackedVector2Array = PackedVector2Array()
	var colors: PackedColorArray = PackedColorArray()
	## Dashed segments (edges over hidden commits), as pairs like `points`.
	var gap_points: PackedVector2Array = PackedVector2Array()
	var gap_colors: PackedColorArray = PackedColorArray()
	var node: Vector2 = Vector2.ZERO
	var node_color: Color = Color.WHITE
	## How many lanes from `max_lanes` on this row folds into the overflow lane.
	var folded: int = 0
	## The commit sits in a folded lane: a small hollow dot on the overflow lane.
	var hollow: bool = false


var lane_width: float = 1.0
var line_width: float = 1.0
var node_radius: float = 1.0
var gap_dash: float = 1.0
## Lanes drawn before the overflow lane; set from the Graph lanes setting.
var max_lanes: int = 12
var _palette: PackedColorArray = PackedColorArray()
var _node_outline: Color = Color.BLACK
var _overflow: Color = Color.GRAY


## Reads sizes and colors from `control`'s theme. Call again on theme changes.
func update_theme(control: Control) -> void:
	lane_width = float(control.get_theme_constant(&"lane_width", THEME_TYPE))
	line_width = float(control.get_theme_constant(&"line_width", THEME_TYPE))
	node_radius = float(control.get_theme_constant(&"node_radius", THEME_TYPE))
	gap_dash = float(control.get_theme_constant(&"gap_dash", THEME_TYPE))
	_overflow = control.get_theme_color(&"overflow", THEME_TYPE)
	_node_outline = control.get_theme_color(&"node_outline", THEME_TYPE)
	_palette.clear()
	for i: int in PALETTE_SIZE:
		_palette.append(control.get_theme_color(StringName("lane_%d" % i), THEME_TYPE))


## Pixel width of the graph area for rows using `lanes` columns: at most
## `max_lanes`, plus the overflow lane when more are needed.
func width_for(lanes: int) -> float:
	return (clampi(lanes, 1, max_lanes) + (1 if lanes > max_lanes else 0)) * lane_width


## The overflow lane's span along x, in row-local coordinates.
func overflow_span() -> Vector2:
	return Vector2(max_lanes * lane_width, (max_lanes + 1) * lane_width)


func color(index: int) -> Color:
	return _palette[index % _palette.size()] if not _palette.is_empty() else Color.WHITE


## Builds the geometry for a row Dictionary from `RepoSession.graph_rows()`.
func build(row: Dictionary, height: float) -> RowGeometry:
	var geometry: RowGeometry = RowGeometry.new()
	var segments: PackedInt32Array = row.get("segments", PackedInt32Array())
	var center: float = height * 0.5
	var folded: Dictionary[int, bool] = {}
	# Folded lanes share a column: their segments often coincide, and
	# overlapping faded dashes would darken, so each is drawn once.
	var overflow_drawn: Dictionary[Vector4, bool] = {}
	for i: int in range(0, segments.size() - 3, 4):
		var from: int = segments[i + 1]
		var to: int = segments[i + 2]
		var kind: int = segments[i] & ~GAP
		var start: Vector2 = Vector2(_x(mini(from, max_lanes)), center if kind == SegmentKind.OUT else 0.0)
		var end: Vector2 = Vector2(_x(mini(to, max_lanes)), center if kind == SegmentKind.IN else height)
		if from >= max_lanes or to >= max_lanes:
			if from >= max_lanes:
				folded[from] = true
			if to >= max_lanes:
				folded[to] = true
			var key: Vector4 = Vector4(start.x, start.y, end.x, end.y)
			if not overflow_drawn.has(key):
				overflow_drawn[key] = true
				geometry.gap_points.append(start)
				geometry.gap_points.append(end)
				geometry.gap_colors.append(_overflow)
			continue
		var gap: bool = segments[i] & GAP != 0
		if gap:
			geometry.gap_points.append(start)
			geometry.gap_points.append(end)
			geometry.gap_colors.append(color(segments[i + 3]))
		else:
			geometry.points.append(start)
			geometry.points.append(end)
			geometry.colors.append(color(segments[i + 3]))
	var column: int = int(row.get("column", 0))
	if column >= max_lanes:
		folded[column] = true
		geometry.hollow = true
	geometry.folded = folded.size()
	geometry.node = Vector2(_x(mini(column, max_lanes)), center)
	geometry.node_color = _overflow if geometry.hollow else color(int(row.get("color", 0)))
	return geometry


## Draws a row; `node_alpha` fades its dot (a row a search does not match).
func draw(canvas: CanvasItem, geometry: RowGeometry, origin: Vector2, node_alpha: float = 1.0) -> void:
	canvas.draw_set_transform(origin)
	if not geometry.points.is_empty():
		canvas.draw_multiline_colors(geometry.points, geometry.colors, line_width, true)
	for i: int in geometry.gap_colors.size():
		canvas.draw_dashed_line(geometry.gap_points[i * 2], geometry.gap_points[i * 2 + 1], geometry.gap_colors[i],
				line_width, gap_dash, false, true)
	var node_color: Color = Color(geometry.node_color, geometry.node_color.a * node_alpha)
	if geometry.hollow:
		var radius: float = node_radius * 0.75
		canvas.draw_circle(geometry.node, radius + line_width * 0.5, _node_outline, true, -1.0, true)
		canvas.draw_circle(geometry.node, radius, node_color, false, line_width * 0.75, true)
	else:
		canvas.draw_circle(geometry.node, node_radius + 1.0, _node_outline, true, -1.0, true)
		canvas.draw_circle(geometry.node, node_radius, node_color, true, -1.0, true)
	canvas.draw_set_transform(Vector2.ZERO)


func _x(column: int) -> float:
	return (column + 0.5) * lane_width
