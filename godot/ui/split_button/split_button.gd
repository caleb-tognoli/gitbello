class_name SplitButton
extends Button
## A toolbar button with a ▾ part, drawn as one button with a divider before
## the ▾ (like Branch's, `BigButton`): a click on the caption presses it, a
## click on the ▾ (or Alt+Down while focused) asks for its menu. Used by the
## Ignore rules and Folded files windows' Add and New.

## The ▾ part was clicked.
signal menu_requested()

const THEME_TYPE: StringName = &"SplitButton"

## The ▾ part's tooltip ("" for the button's).
var menu_tooltip: String = ""


func _init() -> void:
	theme_type_variation = THEME_TYPE


func _gui_input(event: InputEvent) -> void:
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT and is_on_arrow(click.position):
		accept_event()
		if not disabled:
			menu_requested.emit()
		return
	var key: InputEventKey = event as InputEventKey
	if key != null and key.pressed and key.keycode == KEY_DOWN and key.alt_pressed and not disabled:
		accept_event()
		menu_requested.emit()


## Whether `at` (local) is on the ▾ part.
func is_on_arrow(at: Vector2) -> bool:
	return at.x >= size.x - _arrow_width()


func _get_tooltip(at_position: Vector2) -> String:
	if is_on_arrow(at_position) and not menu_tooltip.is_empty():
		return tr(menu_tooltip)
	return tooltip_text


func _draw() -> void:
	var arrow: Texture2D = AppTheme.ARROW_DOWN
	var width: float = _arrow_width()
	var x: float = size.x - width
	draw_line(Vector2(x, 0.0), Vector2(x, size.y), get_theme_color(&"separator_color", THEME_TYPE), 1.0)
	var at: Vector2 = Vector2(x + (width - arrow.get_width()) * 0.5, (size.y - arrow.get_height()) * 0.5)
	draw_texture(arrow, at, Color(1, 1, 1, 0.5 if disabled else 1.0))


func _arrow_width() -> float:
	return float(get_theme_constant(&"arrow_width", THEME_TYPE))
