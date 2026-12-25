class_name DiffCaret
extends Control
## The caret of a `DiffView`, over its rows: a blink changes this control
## alone, so the rows and the minimap are not drawn again. The view says
## where it is each time it draws (`show_at`); it hides while its window is
## not the active one, as the text fields' carets do.

var _box: Rect2 = Rect2()
var _color: Color = Color.WHITE
var _timer: Timer = Timer.new()
var _window_active: bool = true


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	visible = false
	_timer.wait_time = CaretBlink.INTERVAL
	_timer.timeout.connect(_blink)
	add_child(_timer)


func _notification(what: int) -> void:
	if what == NOTIFICATION_WM_WINDOW_FOCUS_IN or what == NOTIFICATION_WM_WINDOW_FOCUS_OUT:
		_window_active = what == NOTIFICATION_WM_WINDOW_FOCUS_IN
		_update()


func _draw() -> void:
	draw_rect(Rect2(Vector2.ZERO, _box.size), _color)


## Shows the caret as `box` in the view; an empty one hides it.
func show_at(box: Rect2, color: Color) -> void:
	if box == _box and color == _color:
		return
	_box = box
	_color = color
	position = box.position
	size = box.size
	queue_redraw()
	_update()


func clear() -> void:
	show_at(Rect2(), _color)


## The caret moved or text was typed: it shows for a whole interval again.
func restart() -> void:
	self_modulate.a = 1.0
	if not _timer.is_stopped():
		_timer.start()


## Whether it blinks now: a timer runs only then.
func is_blinking() -> bool:
	return not _timer.is_stopped()


func _update() -> void:
	var shown: bool = _box.has_area() and _window_active
	visible = shown
	self_modulate.a = 1.0
	if shown and CaretBlink.on and is_inside_tree():
		_timer.start()
	else:
		_timer.stop()


func _blink() -> void:
	self_modulate.a = 1.0 - self_modulate.a
