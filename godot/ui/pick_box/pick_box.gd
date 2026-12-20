class_name PickBox
extends Control
## A checkbox with a partial state (`all`, `partial`, `none`), drawn like the
## file rows' boxes. Clicking it asks to include everything unless
## everything already is; a `dim` box shows a state that cannot be changed.
## With a `group_label` (commit groups) it draws a number button instead
## (`PickPainter.draw_group`); a click still emits `toggled_to`.

## The user clicked: `include` is true unless the box showed `all`.
signal toggled_to(include: bool)

var state: String = "none":
	set(value):
		state = value
		queue_redraw()
## The commit group's number, `PickPainter.UNGROUPED` or "" for the box.
var group_label: String = "":
	set(value):
		group_label = value
		queue_redraw()
var dim: bool = false:
	set(value):
		dim = value
		mouse_default_cursor_shape = Control.CURSOR_ARROW if dim else Control.CURSOR_POINTING_HAND
		queue_redraw()

var _painter: PickPainter = PickPainter.new()


func _ready() -> void:
	focus_mode = Control.FOCUS_NONE
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_painter.update_theme(self)
	custom_minimum_size = Vector2(_painter.size, _painter.size)


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_painter.update_theme(self)
		custom_minimum_size = Vector2(_painter.size, _painter.size)
		queue_redraw()


func _draw() -> void:
	var box: Rect2 = _painter.box_rect(Rect2(Vector2.ZERO, size), 0.0)
	if not group_label.is_empty():
		_painter.draw_group(self, box, group_label, false, dim)
	else:
		_painter.draw(self, box, state, dim)


func _gui_input(event: InputEvent) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_LEFT and not dim:
		toggled_to.emit(state != "all")
		accept_event()
