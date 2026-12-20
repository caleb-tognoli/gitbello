class_name TitleRow
extends HBoxContainer
## The menu strip's row (main.tscn, and `Boot`'s shell). On Windows, unless
## Settings → Interface → Use the system title bar is on, it is the window's
## title row: the menus, a drag area and the minimize, maximize and close
## buttons. The window keeps its Windows frame (snapping, Win+arrows, the
## outline, rounded corners and shadow); gdext's frame hook gives the title
## bar's rows to the client and makes the drag area the caption, so dragging,
## double-clicking and right-clicking it act as on a title bar (docs/UX.md,
## Title row). `tab_caption`, the empty space after the tabs, is a second
## caption: dragged and double-clicked the same, but right-clicked it opens
## gitbello's own menu (the hook hands that click to the window). Elsewhere
## it holds the menus alone under the system's title bar. Loads fast: `Boot` builds one before the app's scripts load.

## Asked to close the window (the Close button): `Main` asks about unsaved
## edits first.
signal close_requested

## Every title row, for `refresh` after the setting changes.
const GROUP: StringName = &"title_rows"

## Whether the scene showing the row placed the app's window (`Boot`, or
## `Main` launched alone): only then does the row hook the window's frame.
## Tests and screenshot scripts that put `Main` in their own scene keep their
## window as they set it.
static var owns_window: bool = false
## Tests: the platform the row behaves as ("" for the one it runs on).
static var platform_override: String = ""

var _drag: Control = Control.new()
var _buttons: HBoxContainer = HBoxContainer.new()
var _minimize: Button = Button.new()
var _maximize: Button = Button.new()
var _close: Button = Button.new()
var _dimmed: bool = false
var _caption_queued: bool = false

## The empty space after the tabs (`Main`'s spacer): a caption too on the
## title row, while it shows.
var tab_caption: Control = null:
	set(value):
		tab_caption = value
		if value != null:
			value.item_rect_changed.connect(_queue_caption)
			value.visibility_changed.connect(_queue_caption)
		_queue_caption()


## Whether the window shows gitbello's title row instead of the system's
## title bar: on Windows, unless the setting asks for the system's.
static func is_custom() -> bool:
	var platform: String = platform_override if not platform_override.is_empty() else OS.get_name()
	return platform == "Windows" and not bool(Core.settings().get("system_title_bar", false))


## Hooks `window`'s frame for the title row, or gives it back the system's
## title bar. Only for the window the app was launched in (`owns_window`).
static func apply_border(window: Window) -> void:
	var hwnd: int = window_handle(window)
	if hwnd != 0:
		Core.set_title_frame(hwnd, is_custom() and OS.get_name() == "Windows")


## The OS handle of `window` (0 where there is none, headless).
static func window_handle(window: Window) -> int:
	if DisplayServer.get_name() == "headless":
		return 0
	return DisplayServer.window_get_native_handle(DisplayServer.WINDOW_HANDLE, window.get_window_id())


func _init() -> void:
	theme_type_variation = &"TitleRow"
	_drag.name = "DragArea"
	_drag.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_drag.gui_input.connect(_on_drag_input)
	_drag.item_rect_changed.connect(_queue_caption)
	_buttons.name = "WindowButtons"
	_buttons.theme_type_variation = &"TitleRow"
	for entry: Array in [[_minimize, "Minimize", &"CaptionButton"], [_maximize, "Maximize", &"CaptionButton"],
			[_close, "Close", &"CaptionCloseButton"]]:
		var button: Button = entry[0]
		button.name = String(entry[1])
		button.tooltip_text = String(entry[1])
		button.theme_type_variation = entry[2]
		button.focus_mode = Control.FOCUS_NONE
		button.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER
		_buttons.add_child(button)
	_minimize.pressed.connect(minimize)
	_maximize.pressed.connect(toggle_maximized)
	_close.pressed.connect(close_requested.emit)


func _ready() -> void:
	add_to_group(GROUP)
	# After the menus the scene put in the row.
	add_child(_drag)
	add_child(_buttons)
	for child: Node in get_children():
		if child is MenuBar:
			(child as Control).size_flags_vertical = Control.SIZE_SHRINK_CENTER
	get_window().size_changed.connect(_update_maximize)
	get_window().size_changed.connect(_queue_caption)
	# Once the scene around it has said whether it owns the window.
	refresh.call_deferred()


func _notification(what: int) -> void:
	match what:
		NOTIFICATION_THEME_CHANGED:
			_apply_theme()
			_queue_caption()
		NOTIFICATION_APPLICATION_FOCUS_OUT:
			set_dimmed(true)
		NOTIFICATION_APPLICATION_FOCUS_IN:
			set_dimmed(false)


## Shows the title row or the plain menu row as the setting says, and (for
## the app's own window) hooks or releases its frame to match.
func refresh() -> void:
	var custom: bool = is_custom()
	_buttons.visible = custom
	_drag.mouse_filter = Control.MOUSE_FILTER_STOP if custom else Control.MOUSE_FILTER_IGNORE
	var strip: PanelContainer = get_parent() as PanelContainer
	if strip != null:
		strip.theme_type_variation = &"TitleStrip" if custom else &"MenuStrip"
	if owns_window:
		apply_border(get_window())
	_update_maximize()
	_apply_dim()
	_queue_caption()


## Whether the row shows its window buttons (gitbello's title row).
func is_title_row() -> bool:
	return _buttons.visible


func window_button(button_name: String) -> Button:
	return _buttons.get_node_or_null(button_name) as Button


func drag_area() -> Control:
	return _drag


## The drag area in the window's client pixels (what the frame hook treats
## as the caption).
func caption_rect() -> Rect2i:
	return _client_rect(_drag)


## The empty space after the tabs in the window's client pixels (the
## second caption), or an empty rect while it is hidden.
func tab_caption_rect() -> Rect2i:
	if tab_caption == null or not tab_caption.is_visible_in_tree():
		return Rect2i()
	return _client_rect(tab_caption)


func _client_rect(control: Control) -> Rect2i:
	var transform: Transform2D = get_viewport().get_final_transform() * control.get_global_transform_with_canvas()
	var rect: Rect2 = transform * Rect2(Vector2.ZERO, control.size)
	return Rect2i(Vector2i(rect.position.round()), Vector2i(rect.size.round()))


## Dims the menus and window buttons, as Windows does while another app has
## the focus (visual scripts set it: their windows never get the focus).
func set_dimmed(dimmed: bool) -> void:
	_dimmed = dimmed
	_apply_dim()


func minimize() -> void:
	get_window().mode = Window.MODE_MINIMIZED


func toggle_maximized() -> void:
	var window: Window = get_window()
	window.mode = Window.MODE_WINDOWED if window.mode == Window.MODE_MAXIMIZED else Window.MODE_MAXIMIZED


func _apply_theme() -> void:
	var width: float = float(get_theme_constant(&"width", &"CaptionButton"))
	var height: float = float(get_theme_constant(&"height", &"CaptionButton"))
	for button: Button in [_minimize, _maximize, _close]:
		button.custom_minimum_size = Vector2(width, height)
	_minimize.icon = AppTheme.icon(&"WindowMinimize")
	_close.icon = AppTheme.tintable_icon(&"WindowClose")
	_update_maximize()


func _update_maximize() -> void:
	if not is_inside_tree():
		return
	var maximized: bool = get_window().mode == Window.MODE_MAXIMIZED
	_maximize.icon = AppTheme.icon(&"WindowRestore" if maximized else &"WindowMaximize")
	_maximize.tooltip_text = "Restore down" if maximized else "Maximize"


func _apply_dim() -> void:
	var shown: float = 1.0
	if _dimmed and is_title_row():
		shown = float(get_theme_constant(&"unfocused_percent", &"TitleStrip")) / 100.0
	for child: Node in get_children():
		if child is CanvasItem and child != _drag:
			(child as CanvasItem).modulate = Color(1.0, 1.0, 1.0, shown)


func _queue_caption() -> void:
	if _caption_queued or not is_inside_tree():
		return
	_caption_queued = true
	_send_caption.call_deferred()


## Tells the frame hook where the drag area is (nothing while it is hidden,
## so the row's menus and buttons stay clickable).
func _send_caption() -> void:
	_caption_queued = false
	if not owns_window or not is_inside_tree():
		return
	var hwnd: int = window_handle(get_window())
	if hwnd == 0 or not Core.title_frame_active(hwnd):
		return
	if is_title_row():
		Core.set_title_caption(hwnd, caption_rect(), tab_caption_rect())
	else:
		Core.set_title_caption(hwnd, Rect2i(), Rect2i())


## Without the frame hook (a test's window), the drag area moves the window
## itself; with it, Windows does (the area is the caption).
func _on_drag_input(event: InputEvent) -> void:
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button != null and caption_input(button):
		accept_event()


## Acts on a left press in a caption (the drag area or `tab_caption`) on the
## title row as a title bar does: drags the window, or maximizes it on a
## double-click. Whether it acted (nothing off the title row).
func caption_input(button: InputEventMouseButton) -> bool:
	if not button.pressed or button.button_index != MOUSE_BUTTON_LEFT or not is_title_row():
		return false
	if button.double_click:
		if DisplayServer.window_maximize_on_title_dbl_click():
			toggle_maximized()
		elif DisplayServer.window_minimize_on_title_dbl_click():
			minimize()
		return true
	DisplayServer.window_start_drag(get_window().get_window_id())
	return true
