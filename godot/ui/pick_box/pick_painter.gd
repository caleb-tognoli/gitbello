class_name PickPainter
extends RefCounted
## Draws the commit-selection checkbox (UX.md Changes view) the same way in
## file rows, the diff gutter and the check-all box: `all` (filled, a tick),
## `partial` (the empty box with a filled square inside) or `none` (an empty
## box), dimmed when it cannot be changed. Colors and the size come from the
## `PickBox` theme type.
## With commit groups (ARCHITECTURE §3.10) a box becomes a number button
## (`draw_group`): the group's number on a round badge, or a muted dash for
## lines no group holds; clicking it opens Move to group.

const THEME_TYPE: StringName = &"PickBox"
## `draw_group`'s label for lines no group holds.
const UNGROUPED: String = "-"

var size: float = 14.0
var _border: Color = Color.WHITE
var _fill: Color = Color.WHITE
var _mark: Color = Color.BLACK
var _dim_alpha: float = 0.4
var _group_fill: Color = Color.WHITE
var _group_hover: Color = Color.WHITE
var _group_text: Color = Color.BLACK
var _group_dash: Color = Color.WHITE
var _group_font: Font = null
var _group_font_size: int = 11


## Reads the theme values from `control` (call again on theme changes).
func update_theme(control: Control) -> void:
	size = float(control.get_theme_constant(&"size", THEME_TYPE))
	_border = control.get_theme_color(&"border_color", THEME_TYPE)
	_fill = control.get_theme_color(&"fill_color", THEME_TYPE)
	_mark = control.get_theme_color(&"mark_color", THEME_TYPE)
	_dim_alpha = float(control.get_theme_constant(&"dim_percent", THEME_TYPE)) / 100.0
	_group_fill = control.get_theme_color(&"group_fill_color", THEME_TYPE)
	_group_hover = control.get_theme_color(&"group_hover_color", THEME_TYPE)
	_group_text = control.get_theme_color(&"group_text_color", THEME_TYPE)
	_group_dash = control.get_theme_color(&"group_dash_color", THEME_TYPE)
	_group_font = control.get_theme_font(&"group_font", THEME_TYPE)
	_group_font_size = control.get_theme_font_size(&"group_font_size", THEME_TYPE)


## The box's square, centred vertically in `rect` at `x`.
func box_rect(rect: Rect2, x: float) -> Rect2:
	return Rect2(x, rect.position.y + floorf((rect.size.y - size) / 2.0), size, size)


func draw(canvas: CanvasItem, box: Rect2, state: String, dim: bool = false) -> void:
	var alpha: float = _dim_alpha if dim else 1.0
	if state == "all":
		canvas.draw_rect(box, Color(_fill, _fill.a * alpha))
		var c: Vector2 = box.get_center()
		var s: float = box.size.x
		var tick: PackedVector2Array = PackedVector2Array([
			c + Vector2(-0.28, 0.0) * s, c + Vector2(-0.08, 0.2) * s, c + Vector2(0.28, -0.2) * s])
		canvas.draw_polyline(tick, Color(_mark, _mark.a * alpha), maxf(1.5, s / 7.0), true)
		return
	canvas.draw_rect(box.grow(-0.5), Color(_border, _border.a * alpha), false, 1.0)
	if state == "partial":
		_draw_square(canvas, box, box.size.x * 0.25, Color(_fill, _fill.a * alpha))


## The number button in `box`: `label` is the group's number, or
## `UNGROUPED` for a muted dash; "" draws nothing. A number wider than the
## box widens its badge to the right.
func draw_group(canvas: CanvasItem, box: Rect2, label: String, hovered: bool = false, dim: bool = false) -> void:
	if label.is_empty():
		return
	var alpha: float = _dim_alpha if dim else 1.0
	if label == UNGROUPED:
		var y: float = roundf(box.get_center().y) - 0.5
		var color: Color = Color(_group_dash, _group_dash.a * alpha)
		if hovered:
			canvas.draw_rect(box, Color(_group_fill, _group_fill.a * alpha * 0.6))
		canvas.draw_line(Vector2(box.position.x + box.size.x * 0.3, y), Vector2(box.end.x - box.size.x * 0.3, y),
				color, 1.0)
		return
	if _group_font == null:
		return
	var text_width: float = _group_font.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1.0, _group_font_size).x
	var badge: Rect2 = Rect2(box.position, Vector2(maxf(box.size.x, ceilf(text_width) + 6.0), box.size.y))
	var fill: Color = _group_hover if hovered else _group_fill
	var badge_box: StyleBoxFlat = StyleBoxFlat.new()
	badge_box.bg_color = Color(fill, fill.a * alpha)
	badge_box.set_corner_radius_all(int(box.size.y / 2.0))
	badge_box.anti_aliasing = true
	canvas.draw_style_box(badge_box, badge)
	var baseline: float = badge.position.y + (badge.size.y + _group_font.get_ascent(_group_font_size)
			- _group_font.get_descent(_group_font_size)) / 2.0
	canvas.draw_string(_group_font, Vector2(badge.get_center().x - text_width / 2.0, baseline), label,
			HORIZONTAL_ALIGNMENT_LEFT, -1.0, _group_font_size, Color(_group_text, _group_text.a * alpha))


## A filled square `inset` inside `box`, its edge pixels covered by the
## fraction the square takes of them (as the theme's SVG icon is drawn), so a
## half-pixel inset stays centred instead of shifting a pixel to one side.
func _draw_square(canvas: CanvasItem, box: Rect2, inset: float, color: Color) -> void:
	var inner: float = ceilf(inset)
	var edge_alpha: float = color.a * (inner - inset)
	if edge_alpha > 0.0:
		canvas.draw_rect(box.grow(-floorf(inset)), Color(color, edge_alpha))
	# Drawn over the edge's rect: this alpha brings the middle back to `color.a`.
	canvas.draw_rect(box.grow(-inner), Color(color, (color.a - edge_alpha) / (1.0 - edge_alpha)))
