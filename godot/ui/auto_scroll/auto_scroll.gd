class_name AutoScroll
extends Node
## Browser-style middle-click autoscroll for every `VirtualList`,
## `ScrollContainer`, `Tree`, `ItemList`, `TextEdit` and `RichTextLabel` in
## every window.
##
## A quick middle click (released within `STICKY_MSEC` without leaving the
## dead zone) keeps scrolling until the next click or key; holding the button
## scrolls only while it is held. The speed grows with the mouse's distance
## from the click past a dead zone, on the axes the target can scroll. The
## cursor itself shows it (`AppTheme.scroll_cursor`): a dot with a triangle on
## the side it scrolls to, or on each side it could inside the dead zone. Any
## mouse button (swallowed), a wheel turn (which then scrolls as usual), Esc
## (swallowed), any other key (passed on), focus loss or the target hiding
## stops it. While it runs, the speed follows the OS cursor, also past the
## window's edge (headless runs use the input events' positions).
##
## One instance per window reads middle presses in `_input`, before the
## controls do, and starts on the innermost scrollable under the mouse (the
## hovered control, or a hit test where hover is not tracked, as in headless
## runs). A `DiffStream` (`is_scroll_host`) around it takes the vertical axis
## from anywhere over it, its cards coming and going meanwhile; the card under
## the click keeps the sideways one while it is on screen.
## Controls with a middle click of their own join `OWN_MIDDLE_CLICK`; line
## edits keep theirs, and so do text edits that paste the primary selection
## on a middle click (Linux) and an image that can pan
## (`keeps_middle_click`). `install(tree)` adds an instance to every window
## of the tree, now and as windows are added: no control has to opt in.

const THEME_TYPE: StringName = &"AutoScroll"
## Controls in this group (and their children) keep their middle click.
const OWN_MIDDLE_CLICK: StringName = &"own_middle_click"
## A middle click released this soon (ms) without leaving the dead zone
## keeps scrolling after the release.
const STICKY_MSEC: int = 250
## The cursor shape whose image is the scrolling cursor while it runs.
const SHAPE: DisplayServer.CursorShape = DisplayServer.CURSOR_MOVE
const META: StringName = &"auto_scroll"

enum Mode { IDLE, HOLD, STICKY }

var _mode: Mode = Mode.IDLE
var _target: Control = null
## What scrolls sideways when that is not the target: a card of a stream.
var _side: Control = null
## Axes the target can scroll, 0 or 1 each.
var _axes: Vector2i = Vector2i.ZERO
var _anchor: Vector2 = Vector2.ZERO
## The mouse in the viewport's coordinates, from its last event.
var _mouse: Vector2 = Vector2.ZERO
var _pressed_msec: int = 0
## Whether the mouse left the dead zone since the press.
var _moved: bool = false
## Fractions of a pixel not scrolled yet.
var _carry: Vector2 = Vector2.ZERO
## Buttons whose press was swallowed, so their release is too.
var _swallow: Dictionary[MouseButton, bool] = {}
## The side the cursor points to (-1, 0 or 1 an axis), and whether it shows.
var _pointing: Vector2i = Vector2i.ZERO
var _cursor_shown: bool = false


## Makes middle-click autoscroll work in every window of `tree`: the root
## and each window in it get an instance, and so does every window added
## later (menus and tooltips excepted: they never scroll this way).
static func install(tree: SceneTree) -> void:
	if tree.node_added.is_connected(_on_node_added):
		return
	tree.node_added.connect(_on_node_added)
	_ensure(tree.root)
	for node: Node in tree.root.find_children("*", "Window", true, false):
		_on_node_added(node)


static func _on_node_added(node: Node) -> void:
	var window: Window = node as Window
	if window == null or window is PopupMenu or window.theme_type_variation == &"TooltipPanel":
		return
	_ensure(window)


## The instance of `viewport`'s window, or null before `install`.
static func of(viewport: Viewport) -> AutoScroll:
	if viewport == null or not viewport.has_meta(META):
		return null
	var node: Object = viewport.get_meta(META)
	return node as AutoScroll if is_instance_valid(node) else null


## The mouse in `viewport`'s coordinates, from the last mouse event its
## window read (the viewport's own idea where there is no instance).
static func mouse_position(viewport: Viewport) -> Vector2:
	var node: AutoScroll = of(viewport)
	return node._mouse if node != null else viewport.get_mouse_position()


static func _ensure(viewport: Viewport) -> void:
	if viewport == null or of(viewport) != null:
		return
	var node: AutoScroll = AutoScroll.new()
	node.name = "AutoScroll"
	viewport.set_meta(META, node)
	node._attach.call_deferred(weakref(viewport))


## Joins the viewport `ref` holds, or frees itself when that window was
## freed first (built and dropped within one frame), so it never leaks.
func _attach(ref: WeakRef) -> void:
	var viewport: Viewport = ref.get_ref() as Viewport
	if viewport == null or viewport.is_queued_for_deletion():
		queue_free()
		return
	viewport.add_child(self, false, Node.INTERNAL_MODE_FRONT)


func _init() -> void:
	set_process(false)


func _ready() -> void:
	var window: Window = get_viewport() as Window
	if window != null:
		window.focus_exited.connect(stop)


## A window closed while it runs leaves the usual cursor.
func _exit_tree() -> void:
	stop()


func is_active() -> bool:
	return _mode != Mode.IDLE


## Whether it keeps scrolling after the middle button's release.
func is_sticky() -> bool:
	return _mode == Mode.STICKY


func target() -> Control:
	return _target


## What it scrolls sideways: the target, or the card of a stream under the
## click (null when neither can).
func side_target() -> Control:
	return _side if _side != null else _target if _axes.x == 1 else null


## Where the cursor points (-1, 0 or 1 an axis; zero inside the dead zone).
func pointing() -> Vector2i:
	return _pointing


func stop() -> void:
	if _mode == Mode.IDLE:
		return
	_mode = Mode.IDLE
	_target = null
	_drop_side()
	_carry = Vector2.ZERO
	_pointing = Vector2i.ZERO
	set_process(false)
	_restore_cursor()


func _input(event: InputEvent) -> void:
	var mouse: InputEventMouse = event as InputEventMouse
	if mouse != null:
		_mouse = mouse.position
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button != null:
		_on_button(button)
		return
	if _mode == Mode.IDLE:
		return
	if event is InputEventMouseMotion:
		# No hover effects while scrolling.
		get_viewport().set_input_as_handled()
		return
	var key: InputEventKey = event as InputEventKey
	if key != null and key.pressed:
		stop()
		if key.keycode == KEY_ESCAPE:
			get_viewport().set_input_as_handled()


func _on_button(button: InputEventMouseButton) -> void:
	if not button.pressed:
		if _swallow.has(button.button_index):
			_swallow.erase(button.button_index)
			get_viewport().set_input_as_handled()
			if button.button_index == MOUSE_BUTTON_MIDDLE and _mode == Mode.HOLD:
				if not _moved and Time.get_ticks_msec() - _pressed_msec <= STICKY_MSEC:
					_mode = Mode.STICKY
				else:
					stop()
		return
	var wheel: bool = button.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN,
			MOUSE_BUTTON_WHEEL_LEFT, MOUSE_BUTTON_WHEEL_RIGHT]
	if _mode != Mode.IDLE:
		stop()
		if not wheel:
			_swallow[button.button_index] = true
			get_viewport().set_input_as_handled()
		return
	if button.button_index == MOUSE_BUTTON_MIDDLE and _start(button.position):
		_swallow[MOUSE_BUTTON_MIDDLE] = true
		get_viewport().set_input_as_handled()


## Starts on the innermost scrollable under the mouse, or on the stream it is
## a card of; false when there is none or a control there keeps its own middle
## click.
func _start(at: Vector2) -> bool:
	var node: Node = get_viewport().gui_get_hovered_control()
	if node == null:
		node = control_at(get_viewport(), at)
	var inner: Control = null
	var inner_axes: Vector2i = Vector2i.ZERO
	while node != null:
		var control: Control = node as Control
		if control != null:
			if inner == null and _keeps(control):
				return false
			var axes: Vector2i = scroll_axes(control)
			if control.has_method(&"is_scroll_host") and axes.y == 1:
				_begin(control, Vector2i(inner_axes.x, 1), inner if inner_axes.x == 1 else null)
				return true
			if inner == null and axes != Vector2i.ZERO:
				inner = control
				inner_axes = axes
		if node is Window:
			break
		node = node.get_parent()
	if inner == null:
		return false
	_begin(inner, inner_axes)
	return true


## Whether `control` does something else with a middle click.
static func _keeps(control: Control) -> bool:
	return control.is_in_group(OWN_MIDDLE_CLICK) or control is LineEdit or _pastes(control) \
			or (control.has_method(&"keeps_middle_click") and bool(control.call(&"keeps_middle_click")))


## The topmost control at `at` that takes the mouse, as the viewport picks
## it (children before parents, later siblings first, clipped by
## `clip_contents`), searching controls and canvas layers from the top.
static func control_at(viewport: Viewport, at: Vector2) -> Control:
	var layers: Array[Node] = [viewport]
	for child: Node in viewport.get_children(true):
		if child is CanvasLayer and (child as CanvasLayer).visible:
			layers.append(child)
	layers.sort_custom(func(a: Node, b: Node) -> bool: return _layer(a) > _layer(b))
	for node: Node in layers:
		var hit: Control = _control_in(node, at)
		if hit != null:
			return hit
	return null


static func _layer(node: Node) -> int:
	return (node as CanvasLayer).layer if node is CanvasLayer else 0


static func _control_in(node: Node, at: Vector2) -> Control:
	for i: int in range(node.get_child_count(true) - 1, -1, -1):
		var child: Node = node.get_child(i, true)
		var control: Control = child as Control
		if control == null:
			# Controls under a plain node are roots of their own; skip other
			# canvas items, layers (searched apart) and windows.
			if not (child is CanvasItem or child is CanvasLayer or child is Window):
				var nested: Control = _control_in(child, at)
				if nested != null:
					return nested
			continue
		if not control.visible:
			continue
		var inside: bool = control.get_global_rect().has_point(at)
		if control.clip_contents and not inside:
			continue
		var hit: Control = _control_in(control, at)
		if hit != null:
			return hit
		if inside and control.mouse_filter != Control.MOUSE_FILTER_IGNORE:
			return control
	return null


func _begin(control: Control, axes: Vector2i, side: Control = null) -> void:
	_target = control
	_side = side
	if side != null:
		side.visibility_changed.connect(_on_side_visibility)
	_axes = axes
	_mode = Mode.HOLD
	_anchor = _mouse
	_pressed_msec = Time.get_ticks_msec()
	_moved = false
	_carry = Vector2.ZERO
	set_process(true)
	# No tooltips while it runs: it swallows the motion that would show one.
	TooltipCard.dismiss(get_viewport())
	_pointing = Vector2i.ZERO
	_show_cursor()


## The card scrolled sideways left the screen (its panel may show another
## file next): only the stream goes on.
func _on_side_visibility() -> void:
	if _side != null and not _side.is_visible_in_tree():
		_drop_side()
		_axes.x = 0


func _drop_side() -> void:
	if is_instance_valid(_side) and _side.visibility_changed.is_connected(_on_side_visibility):
		_side.visibility_changed.disconnect(_on_side_visibility)
	_side = null


## Whether `control` is a text edit whose middle click pastes the primary
## selection.
static func _pastes(control: Control) -> bool:
	var text: TextEdit = control as TextEdit
	return text != null and text.middle_mouse_paste_enabled 			and DisplayServer.has_feature(DisplayServer.FEATURE_CLIPBOARD_PRIMARY)


## Axes `control` can scroll now (0 or 1 each): a `VirtualList` by its rows
## (and a `DiffView` sideways), a `DiffStream` by its cards, the others by
## their scroll bars.
static func scroll_axes(control: Control) -> Vector2i:
	if control.has_method(&"scroll_axes"):
		return control.call(&"scroll_axes") as Vector2i
	var scroll: ScrollContainer = control as ScrollContainer
	if scroll != null:
		return Vector2i(
			1 if scroll.horizontal_scroll_mode != ScrollContainer.SCROLL_MODE_DISABLED
					and _can_scroll(scroll.get_h_scroll_bar()) else 0,
			1 if scroll.vertical_scroll_mode != ScrollContainer.SCROLL_MODE_DISABLED
					and _can_scroll(scroll.get_v_scroll_bar()) else 0)
	# These hide a bar they do not need.
	var bars: Array[ScrollBar] = _bars(control)
	return Vector2i(1 if bars[0] != null and bars[0].visible and _can_scroll(bars[0]) else 0,
			1 if bars[1] != null and bars[1].visible and _can_scroll(bars[1]) else 0)


## The horizontal and vertical scroll bars of a `Tree`, `ItemList`,
## `TextEdit` or `RichTextLabel` (null where it has none).
static func _bars(control: Control) -> Array[ScrollBar]:
	var bars: Array[ScrollBar] = [null, null]
	var text: TextEdit = control as TextEdit
	var items: ItemList = control as ItemList
	var rich: RichTextLabel = control as RichTextLabel
	if text != null:
		bars = [text.get_h_scroll_bar(), text.get_v_scroll_bar()]
	elif items != null:
		bars = [null, items.get_v_scroll_bar()]
	elif rich != null:
		# One that fits its content (`fit_content`, `scroll_active` off) hides
		# its bar and leaves the scrolling to a container around it.
		bars = [null, rich.get_v_scroll_bar() if rich.scroll_active else null]
	elif control is Tree:
		# A tree keeps its bars as internal children.
		for child: Node in control.get_children(true):
			if child is HScrollBar:
				bars[0] = child as ScrollBar
			elif child is VScrollBar:
				bars[1] = child as ScrollBar
	return bars


static func _can_scroll(bar: ScrollBar) -> bool:
	return bar.max_value - bar.page > bar.min_value


## Pixels one step of `scroll_by` scrolls `control` on each axis: a line of a
## `TextEdit` vertically (its offset counts lines), else a pixel.
static func step_size(control: Control) -> Vector2:
	var text: TextEdit = control as TextEdit
	return Vector2(1.0, float(maxi(1, text.get_line_height()))) if text != null else Vector2.ONE


## Scrolls `control` by `delta` whole steps (`step_size`).
static func scroll_by(control: Control, delta: Vector2i) -> void:
	if control.has_method(&"scroll_by"):
		control.call(&"scroll_by", Vector2(delta))
		return
	var scroll: ScrollContainer = control as ScrollContainer
	if scroll != null:
		scroll.scroll_horizontal += delta.x
		scroll.scroll_vertical += delta.y
		return
	var text: TextEdit = control as TextEdit
	if text != null:
		text.scroll_horizontal += delta.x
		text.scroll_vertical += delta.y
		return
	var bars: Array[ScrollBar] = _bars(control)
	for axis: int in 2:
		if bars[axis] != null and delta[axis] != 0:
			bars[axis].value += delta[axis]


## Speed in pixels a second for an offset of `distance` pixels from the
## anchor on one axis.
func speed(distance: float) -> float:
	var dead: float = float(_constant(&"dead_zone"))
	var past: float = absf(distance) - dead
	if past <= 0.0:
		return 0.0
	var rate: float = _constant(&"speed_percent") / 100.0
	var top: float = float(_constant(&"max_speed"))
	return signf(distance) * minf(top, rate * pow(past, 1.5))


func _constant(id: StringName) -> int:
	var window: Window = get_viewport() as Window
	return window.get_theme_constant(id, THEME_TYPE) if window != null else 0


func _process(delta: float) -> void:
	if not is_instance_valid(_target) or not _target.is_visible_in_tree():
		stop()
		return
	if DisplayServer.get_name() != "headless":
		_mouse = os_mouse()
	var from_anchor: Vector2 = _mouse - _anchor
	var dead: float = float(_constant(&"dead_zone"))
	if absf(from_anchor.x) > dead or absf(from_anchor.y) > dead:
		_moved = true
	var pointing_now: Vector2i = Vector2i(int(signf(from_anchor.x)) if absf(from_anchor.x) > dead else 0,
			int(signf(from_anchor.y)) if absf(from_anchor.y) > dead else 0) * _axes
	if pointing_now != _pointing:
		_pointing = pointing_now
		_show_cursor()
	var step: Vector2 = Vector2(speed(from_anchor.x) * _axes.x, speed(from_anchor.y) * _axes.y) * delta 			/ step_size(_target) + _carry
	var whole: Vector2i = Vector2i(int(step.x), int(step.y))
	_carry = step - Vector2(whole)
	if whole == Vector2i.ZERO:
		return
	if _side == null:
		scroll_by(_target, whole)
		return
	# Sideways first: scrolling the stream may take the card off the screen.
	if whole.x != 0:
		scroll_by(_side, Vector2i(whole.x, 0))
	if whole.y != 0:
		scroll_by(_target, Vector2i(0, whole.y))


## The OS cursor in this viewport's coordinates, wherever it is on screen
## (the last event's position when the window is not a native one).
func os_mouse() -> Vector2:
	var viewport: Viewport = get_viewport()
	var host: Window = viewport as Window
	while host != null and host.is_embedded():
		host = host.get_embedder() as Window
	if host == null:
		return _mouse
	var local: Vector2i = DisplayServer.mouse_get_position() - DisplayServer.window_get_position(host.get_window_id())
	return viewport.get_screen_transform().affine_inverse() * Vector2(local)


## Puts the scrolling cursor for where it points in `SHAPE`'s place.
func _show_cursor() -> void:
	if not DisplayServer.has_feature(DisplayServer.FEATURE_CUSTOM_CURSOR_SHAPE):
		return
	var window: Window = get_window()
	var image: Image = AppTheme.scroll_cursor(_pointing, _axes, window.content_scale_factor if window != null else 1.0)
	DisplayServer.cursor_set_custom_image(image, SHAPE, Vector2(image.get_size()) / 2.0)
	DisplayServer.cursor_set_shape(SHAPE)
	_cursor_shown = true


func _restore_cursor() -> void:
	if not _cursor_shown:
		return
	_cursor_shown = false
	DisplayServer.cursor_set_shape(DisplayServer.CURSOR_ARROW)
	DisplayServer.cursor_set_custom_image(null, SHAPE)
