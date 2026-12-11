class_name PickPainter
extends RefCounted
## Draws the commit-selection checkbox (UX.md Changes view) the same way in
## file rows, the diff gutter and the check-all box: `all` (filled, a tick),
## `partial` (the empty box with a filled square inside) or `none` (an empty
## box), dimmed when it cannot be changed. Colors and the size come from the
## `PickBox` theme type.

const THEME_TYPE: StringName = &"PickBox"

var size: float = 14.0
var _border: Color = Color.WHITE
var _fill: Color = Color.WHITE
var _mark: Color = Color.BLACK
var _dim_alpha: float = 0.4


## Reads the theme values from `control` (call again on theme changes).
func update_theme(control: Control) -> void:
	size = float(control.get_theme_constant(&"size", THEME_TYPE))
	_border = control.get_theme_color(&"border_color", THEME_TYPE)
	_fill = control.get_theme_color(&"fill_color", THEME_TYPE)
	_mark = control.get_theme_color(&"mark_color", THEME_TYPE)
	_dim_alpha = float(control.get_theme_constant(&"dim_percent", THEME_TYPE)) / 100.0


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
