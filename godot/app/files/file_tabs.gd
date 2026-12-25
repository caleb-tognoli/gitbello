class_name FileTabs
extends Control
## The open files of the Files view (docs/FILES_VIEW.md), one tab each on
## a row over the file: flat like the repository tabs, the current one joined
## to the file under a line in the accent, the preview tab's name in italics.
## A dot leads the name of a file with unsaved edits (a tab's `unsaved`).
## Files of the same name show the folder that tells them apart. A click
## shows a file, a double-click keeps the preview tab, a middle click or the
## × closes, a drag reorders. When the tabs don't fit, the wheel scrolls the
## row, the current tab stays in view, and a ▾ at its end lists every open
## file (`OpenFilesPopover`). The view does what the signals ask.

signal tab_chosen(id: int)
## Double-click: a preview tab stays open.
signal tab_kept(id: int)
signal tab_closed(id: int)
signal tab_moved(id: int, to: int)
signal menu_requested(id: int, at_position: Vector2)

const THEME_TYPE: StringName = &"FileTabs"
## How far the mouse moves on a pressed tab before it drags.
const DRAG_THRESHOLD: float = 6.0
## How far one wheel step scrolls the row.
const WHEEL_STEP: float = 60.0

## `RepoSession.files_tabs()` as last shown, each with the `folder` that tells
## it from another of its name, and `unsaved`.
var _tabs: Array[Dictionary] = []
## Each tab's left edge before scrolling, then the last one's right edge.
var _edges: PackedFloat32Array = PackedFloat32Array([0.0])
var _scroll: float = 0.0
var _hovered: int = -1
var _on_close: bool = false
## The tab a press landed on, and whether that press drags it now.
var _pressed: int = -1
var _press_at: Vector2 = Vector2.ZERO
var _press_close: bool = false
var _dragging: bool = false
## Where the dragged tab drops: before this one.
var _drop: int = -1
var _list_button: Button = Button.new()
var _popover: OpenFilesPopover = null


func _init() -> void:
	clip_contents = true
	focus_mode = Control.FOCUS_NONE
	add_to_group(AutoScroll.OWN_MIDDLE_CLICK)


func _ready() -> void:
	_list_button.theme_type_variation = &"SmallIconButton"
	_list_button.icon = AppTheme.icon(&"ChevronDown")
	_list_button.focus_mode = Control.FOCUS_NONE
	_list_button.tooltip_text = "Open files"
	_list_button.pressed.connect(open_list)
	add_child(_list_button)
	_popover = OpenFilesPopover.new()
	_popover.file_chosen.connect(tab_chosen.emit)
	add_child(_popover)
	resized.connect(_fit)
	_fit()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		update_minimum_size()
		_measure()
	elif what == NOTIFICATION_MOUSE_EXIT and _hovered >= 0:
		_hovered = -1
		queue_redraw()


func _get_minimum_size() -> Vector2:
	return Vector2(0.0, float(_const(&"height")))


func _const(key: StringName) -> int:
	return get_theme_constant(key, THEME_TYPE)


func _color(key: StringName) -> Color:
	return get_theme_color(key, THEME_TYPE)


## Shows `tabs` (`RepoSession.files_tabs()`), the current one in view.
func show_tabs(tabs: Array[Dictionary]) -> void:
	var was: int = current_id()
	var count: int = _tabs.size()
	_tabs = tabs
	name_folders(_tabs)
	if _pressed >= _tabs.size():
		_cancel_drag()
	_measure()
	if current_id() != was or _tabs.size() != count:
		_reveal_current()


## Gives each of `tabs` its `folder`: "" when no other has its file name, else
## the last folders of its path that no other of that name ends in.
static func name_folders(tabs: Array[Dictionary]) -> void:
	var by_name: Dictionary[String, Array] = {}
	for tab: Dictionary in tabs:
		by_name.get_or_add(String(tab["path"]).get_file(), []).append(tab)
	for file_name: String in by_name:
		var same: Array = by_name[file_name]
		for tab: Dictionary in same:
			tab["folder"] = "" if same.size() == 1 else _own_folder(tab, same)


static func _own_folder(tab: Dictionary, same: Array) -> String:
	var parts: PackedStringArray = String(tab["path"]).get_base_dir().split("/", false)
	for count: int in range(1, parts.size() + 1):
		var end: String = "/".join(parts.slice(parts.size() - count))
		var unique: bool = true
		for other: Dictionary in same:
			var folder: String = String(other["path"]).get_base_dir()
			if other != tab and (folder == end or folder.ends_with("/" + end)):
				unique = false
		if unique:
			return end
	return "/".join(parts)


func current_id() -> int:
	return int(_tabs[_current()]["id"]) if _current() >= 0 else -1


func _current() -> int:
	for i: int in _tabs.size():
		if bool(_tabs[i]["current"]):
			return i
	return -1


# --- Layout --------------------------------------------------------------------

func _box(index: int) -> StyleBox:
	if index == _current():
		return get_theme_stylebox(&"tab_selected", THEME_TYPE)
	return get_theme_stylebox(&"tab_hovered" if index == _hovered and not _dragging else &"tab_unselected", THEME_TYPE)


func _name_font(tab: Dictionary) -> Font:
	return get_theme_font(&"preview_font", THEME_TYPE) if bool(tab["preview"]) else get_theme_font(&"font", &"Label")


func _name_width(tab: Dictionary) -> float:
	return ceilf(_name_font(tab).get_string_size(String(tab["path"]).get_file(), HORIZONTAL_ALIGNMENT_LEFT, -1,
			get_theme_font_size(&"font_size", &"Label")).x)


## The unsaved dot's width.
func _dot_size() -> float:
	return FileRowPainter.unsaved_dot_size(get_theme_font_size(&"font_size", &"Label"))


## The room the unsaved dot takes before the name.
func _dot_width(tab: Dictionary) -> float:
	return _dot_size() + float(_const(&"gap")) if bool(tab.get("unsaved", false)) else 0.0


func _folder_width(tab: Dictionary) -> float:
	if String(tab["folder"]).is_empty():
		return 0.0
	return ceilf(get_theme_font(&"font", &"Label").get_string_size(String(tab["folder"]), HORIZONTAL_ALIGNMENT_LEFT, -1,
			get_theme_font_size(&"folder_font_size", THEME_TYPE)).x) + float(_const(&"gap"))


func _measure() -> void:
	_edges = PackedFloat32Array([0.0])
	var box: StyleBox = get_theme_stylebox(&"tab_selected", THEME_TYPE)
	for tab: Dictionary in _tabs:
		# The × keeps its room on every tab: hovering one moves nothing.
		var width: float = box.get_minimum_size().x + _dot_width(tab) + _name_width(tab) + _folder_width(tab) \
				+ float(_const(&"gap")) + float(_const(&"close_size"))
		_edges.append(_edges[-1] + minf(width, float(_const(&"max_tab_width"))))
	_fit()


## Whether the tabs are wider than the row (then the ▾ shows).
func overflows() -> bool:
	return _edges[-1] > size.x


## The width the tabs have beside the ▾.
func _room() -> float:
	return size.x - (_list_button.size.x if overflows() else 0.0)


func _fit() -> void:
	if not is_node_ready():
		return
	_list_button.visible = overflows()
	_list_button.size = Vector2(_list_button.get_combined_minimum_size().x + float(_const(&"gap")), size.y - 1.0)
	_list_button.position = Vector2(size.x - _list_button.size.x, 0.0)
	scroll_to(_scroll)
	queue_redraw()


func scroll_to(offset: float) -> void:
	var to: float = clampf(offset, 0.0, maxf(0.0, _edges[-1] - _room()))
	if not is_equal_approx(to, _scroll):
		_scroll = to
		TooltipCard.dismiss_under(self)
	queue_redraw()


func _reveal_current() -> void:
	var index: int = _current()
	if index < 0:
		return
	if _edges[index] < _scroll:
		scroll_to(_edges[index])
	elif _edges[index + 1] > _scroll + _room():
		scroll_to(_edges[index + 1] - _room())


func tab_rect(index: int) -> Rect2:
	return Rect2(_edges[index] - _scroll, 0.0, _edges[index + 1] - _edges[index], size.y)


func close_rect(index: int) -> Rect2:
	var rect: Rect2 = tab_rect(index)
	var side: float = float(_const(&"close_size"))
	var right: float = rect.end.x - get_theme_stylebox(&"tab_selected", THEME_TYPE).get_margin(SIDE_RIGHT)
	return Rect2(right - side, roundf((rect.size.y - side) / 2.0), side, side)


func tab_at(at: Vector2) -> int:
	if at.x < 0.0 or at.x >= _room():
		return -1
	for i: int in _tabs.size():
		if tab_rect(i).has_point(at):
			return i
	return -1


# --- Drawing -------------------------------------------------------------------

func _draw() -> void:
	draw_rect(Rect2(Vector2.ZERO, size), _color(&"background_color"))
	var line_y: float = size.y - 1.0
	draw_rect(Rect2(0.0, line_y, size.x, 1.0), _color(&"line_color"))
	for i: int in _tabs.size():
		if tab_rect(i).end.x > 0.0 and tab_rect(i).position.x < _room():
			_draw_tab(i)
	if _dragging and _drop >= 0:
		draw_rect(Rect2(clampf(_edges[_drop] - _scroll - 1.0, 0.0, size.x - 2.0), 0.0, 2.0, size.y), _color(&"drop_color"))
	if overflows():
		# Under the ▾: a tab cut by it ends there.
		var left: float = _list_button.position.x
		draw_rect(Rect2(left, 0.0, size.x - left, line_y), _color(&"background_color"))
		draw_rect(Rect2(left, 0.0, 1.0, line_y), _color(&"line_color"))


func _draw_tab(index: int) -> void:
	var tab: Dictionary = _tabs[index]
	var rect: Rect2 = tab_rect(index)
	var current: bool = index == _current()
	var box: StyleBox = _box(index)
	# The current tab covers the row's line: it opens onto the file.
	draw_style_box(box, rect if current else Rect2(rect.position, rect.size - Vector2(0.0, 1.0)))
	draw_rect(Rect2(rect.end.x - 1.0, 0.0, 1.0, size.y), _color(&"line_color"))
	var fade: Color = Color(1.0, 1.0, 1.0, 0.5 if _dragging and index == _pressed else 1.0)
	var font: Font = _name_font(tab)
	var font_size: int = get_theme_font_size(&"font_size", &"Label")
	var baseline: float = roundf((size.y + font.get_ascent(font_size) - font.get_descent(font_size)) / 2.0)
	var x: float = rect.position.x + box.get_margin(SIDE_LEFT)
	var close_at: Rect2 = close_rect(index)
	if _dot_width(tab) > 0.0:
		var radius: float = _dot_size() / 2.0
		draw_circle(Vector2(x + radius, roundf(size.y / 2.0)), radius,
				get_theme_color(&"unsaved_color", FileRowPainter.THEME_TYPE) * fade, true, -1.0, true)
		x += _dot_width(tab)
	var room: float = close_at.position.x - float(_const(&"gap")) - x
	var folder_width: float = _folder_width(tab)
	var name_width: float = minf(_name_width(tab), maxf(room - folder_width, minf(room, 40.0)))
	var name_line: TextLine = TextLine.new()
	name_line.add_string(String(tab["path"]).get_file(), font, font_size)
	# A slanted letter leans past its advance: the whole name needs no cut.
	name_line.width = name_width + (2.0 if name_width >= _name_width(tab) else 0.0)
	name_line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	name_line.draw(get_canvas_item(), Vector2(x, baseline - name_line.get_line_ascent()),
			_color(&"current_font_color" if current else &"font_color") * fade)
	if folder_width > 0.0 and room - name_width > float(_const(&"gap")):
		draw_string(get_theme_font(&"font", &"Label"), Vector2(x + name_width + float(_const(&"gap")), baseline),
				String(tab["folder"]), HORIZONTAL_ALIGNMENT_LEFT, room - name_width - float(_const(&"gap")),
				get_theme_font_size(&"folder_font_size", THEME_TYPE), _color(&"folder_color") * fade)
	if (current or index == _hovered) and not _dragging:
		if index == _hovered and _on_close:
			draw_rect(close_at, _color(&"close_hover_color"))
		var inset: float = 1.0
		draw_texture_rect(AppTheme.icon(&"Close"), close_at.grow(-inset), false)


# --- Mouse ---------------------------------------------------------------------

func _gui_input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_on_motion(motion)
		return
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button == null:
		return
	var index: int = tab_at(button.position)
	match button.button_index:
		MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_LEFT, MOUSE_BUTTON_WHEEL_DOWN, MOUSE_BUTTON_WHEEL_RIGHT:
			if button.pressed:
				var back: bool = button.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_LEFT]
				scroll_to(_scroll + (-WHEEL_STEP if back else WHEEL_STEP) * (button.factor if button.factor > 0.0 else 1.0))
				_hover(button.position)
		MOUSE_BUTTON_LEFT:
			if button.pressed:
				_press(index, button)
			else:
				_release(button.position)
		MOUSE_BUTTON_MIDDLE:
			# On release, as the repository tabs do.
			if not button.pressed and index >= 0:
				tab_closed.emit(int(_tabs[index]["id"]))
		MOUSE_BUTTON_RIGHT:
			if button.pressed and index >= 0:
				menu_requested.emit(int(_tabs[index]["id"]), button.position)
		_:
			return
	accept_event()


func _press(index: int, button: InputEventMouseButton) -> void:
	if index < 0:
		return
	var id: int = int(_tabs[index]["id"])
	if close_rect(index).has_point(button.position):
		_pressed = index
		_press_close = true
		return
	if button.double_click:
		tab_kept.emit(id)
		return
	_pressed = index
	_press_close = false
	_press_at = button.position
	if not bool(_tabs[index]["current"]):
		tab_chosen.emit(id)


func _release(at: Vector2) -> void:
	var pressed: int = _pressed
	var dragged: bool = _dragging
	var drop: int = _drop
	var closes: bool = _press_close
	_cancel_drag()
	if pressed < 0 or pressed >= _tabs.size():
		return
	var id: int = int(_tabs[pressed]["id"])
	if closes:
		if close_rect(pressed).has_point(at):
			tab_closed.emit(id)
	elif dragged and drop >= 0:
		var to: int = drop - (1 if drop > pressed else 0)
		if to != pressed:
			tab_moved.emit(id, to)


func _cancel_drag() -> void:
	_pressed = -1
	_press_close = false
	_dragging = false
	_drop = -1
	queue_redraw()


func _on_motion(motion: InputEventMouseMotion) -> void:
	if _pressed >= 0 and (motion.button_mask & MOUSE_BUTTON_MASK_LEFT) == 0:
		_cancel_drag()
	if _pressed >= 0 and not _press_close and _tabs.size() > 1 \
			and (_dragging or absf(motion.position.x - _press_at.x) > DRAG_THRESHOLD):
		_dragging = true
		# Past an end the row scrolls along.
		if motion.position.x < 0.0:
			scroll_to(_scroll - WHEEL_STEP / 4.0)
		elif motion.position.x > _room():
			scroll_to(_scroll + WHEEL_STEP / 4.0)
		_drop = _drop_at(motion.position.x)
		queue_redraw()
		return
	_hover(motion.position)


func _hover(at: Vector2) -> void:
	var index: int = tab_at(at)
	var on_close: bool = index >= 0 and close_rect(index).has_point(at)
	if index != _hovered or on_close != _on_close:
		_hovered = index
		_on_close = on_close
		queue_redraw()


func _drop_at(x: float) -> int:
	for i: int in _tabs.size():
		if x < tab_rect(i).get_center().x:
			return i
	return _tabs.size()


func _get_tooltip(at_position: Vector2) -> String:
	var index: int = tab_at(at_position)
	if index < 0:
		return ""
	if close_rect(index).has_point(at_position):
		return tr("Close")
	return tooltip_of(_tabs[index])


## A tab's tooltip, and its row's in the ▾'s list.
static func tooltip_of(tab: Dictionary) -> String:
	var path: String = String(tab["path"])
	return path + "\n" + String(TranslationServer.translate("Unsaved edits")) if bool(tab.get("unsaved", false)) else path


## The files whose names a dot leads, for tests.
func unsaved_paths() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for tab: Dictionary in _tabs:
		if bool(tab.get("unsaved", false)):
			out.append(String(tab["path"]))
	return out


# --- The list of open files ----------------------------------------------------

## Opens the ▾'s list under it.
func open_list() -> void:
	_popover.open_below(_list_button, _tabs)


## The tabs as shown, for tests.
func shown_tabs() -> Array[Dictionary]:
	return _tabs


func scroll_offset() -> float:
	return _scroll


func list_button() -> Button:
	return _list_button


func popover() -> OpenFilesPopover:
	return _popover
