class_name RefsPopover
extends PopupPanel
## Every ref of a commit, opened from a counted ref chip: a plain list, one
## row each with the ref's icon and its name (the folder or remote before the
## last "/" muted, the whole name up to half the window) and, for a branch
## whose remote branch is at the same commit under another name, that remote
## branch muted after it (the cloud icon says one of the same name is there);
## a line between the branches and the tags. A search's text is marked
## in the names. A hovered row gets the hover background, the row the keys
## are on a bar down its left edge. A click, Enter, the menu key or a
## right-click on a row emits `menu_requested` for the ref's menu, which
## opens over the popover (`over`): it stays open until one of the menu's
## entries runs. More rows than half the window holds scroll.

## Show the menu of `ref` (`RefChip.ref_target`) at `at_position` (screen),
## over `over` (this popover).
signal menu_requested(ref: Dictionary, at_position: Vector2, over: Window)

## Share of the window's width a row's name may take before it is cut.
const MAX_WIDTH_SHARE: float = 0.5
## Share of the window's height the rows may take before they scroll.
const MAX_HEIGHT_SHARE: float = 0.5
const THEME_TYPE: StringName = &"RefList"

var _scroll: ScrollContainer = ScrollContainer.new()
var _rows: VBoxContainer = VBoxContainer.new()
var _buttons: Array[Button] = []


## A row's icon and text, drawn: the icon, the muted prefix, the name (cut
## with an ellipsis at `max_width`) and the muted remote branches after it.
class Line:
	extends Control

	var label: Dictionary = {}
	## The search's text marked in the name, or "".
	var marked: String = ""
	var max_width: float = 0.0
	var prefix_string: String = ""
	var name_string: String = ""
	var also_string: String = ""
	var _prefix: TextLine = null
	var _name: TextLine = null
	var _also: TextLine = null

	func _init(ref_label: Dictionary, width: float, search: String) -> void:
		label = ref_label
		max_width = width
		marked = search
		mouse_filter = Control.MOUSE_FILTER_IGNORE
		var full: String = String(label.get("name", ""))
		var cut: int = full.rfind("/")
		prefix_string = full.substr(0, cut + 1) if cut >= 0 else ""
		name_string = full.substr(cut + 1) if cut >= 0 else full
		also_string = ", ".join(RefsPopover.other_remotes(label))

	func _notification(what: int) -> void:
		if what == NOTIFICATION_THEME_CHANGED:
			_shape()

	func _shape() -> void:
		var font: Font = get_theme_font(&"font", &"Label")
		var font_size: int = get_theme_font_size(&"font_size", &"Label")
		var gap: float = float(get_theme_constant(&"icon_gap", THEME_TYPE))
		var icon_size: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
		_prefix = null
		if not prefix_string.is_empty():
			_prefix = TextLine.new()
			_prefix.add_string(prefix_string, font, font_size)
		_name = TextLine.new()
		_name.add_string(name_string, font, font_size)
		_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		var prefix_width: float = _prefix.get_size().x if _prefix != null else 0.0
		var room: float = max_width - icon_size - gap - prefix_width
		if _name.get_size().x > room:
			_name.width = maxf(0.0, room)
		_also = null
		if not also_string.is_empty():
			_also = TextLine.new()
			_also.add_string(also_string, font, font_size)
		update_minimum_size()
		queue_redraw()

	func _get_minimum_size() -> Vector2:
		if _name == null:
			return Vector2.ZERO
		var gap: float = float(get_theme_constant(&"icon_gap", THEME_TYPE))
		var icon_size: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
		var width: float = icon_size + gap + _name.get_size().x
		if _prefix != null:
			width += _prefix.get_size().x
		if _also != null:
			width += float(get_theme_constant(&"also_gap", THEME_TYPE)) + _also.get_size().x
		return Vector2(width, maxf(icon_size, _name.get_size().y))

	func _draw() -> void:
		if _name == null:
			return
		var gap: float = float(get_theme_constant(&"icon_gap", THEME_TYPE))
		var icon_size: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
		var muted: Color = get_theme_color(&"prefix_color", THEME_TYPE)
		var text: Color = get_theme_color(&"text_color", THEME_TYPE)
		var mark: Color = get_theme_color(&"match_color", THEME_TYPE)
		var middle: float = size.y * 0.5
		var head: bool = bool(label.get("is_head", false))
		var icon_color: Color = get_theme_color(&"head_icon_color" if head else &"icon_color", THEME_TYPE)
		draw_texture_rect(AppTheme.tintable_icon(RefChip.icon_name(label)),
				Rect2(0.0, middle - icon_size * 0.5, icon_size, icon_size), false, icon_color)
		var x: float = icon_size + gap
		var rid: RID = get_canvas_item()
		var at_match: int = (prefix_string + name_string).findn(marked) if not marked.is_empty() else -1
		var match_end: int = at_match + marked.length()
		var prefix_length: int = prefix_string.length()
		if _prefix != null:
			var origin: Vector2 = Vector2(x, middle - _prefix.get_size().y * 0.5)
			if at_match >= 0 and at_match < prefix_length:
				_mark(_prefix, origin, at_match, mini(match_end, prefix_length), mark)
			_prefix.draw(rid, origin, muted)
			x += _prefix.get_size().x
		var name_origin: Vector2 = Vector2(x, middle - _name.get_size().y * 0.5)
		if at_match >= 0 and match_end > prefix_length:
			_mark(_name, name_origin, maxi(0, at_match - prefix_length), match_end - prefix_length, mark)
		_name.draw(rid, name_origin, text)
		x += _name.get_size().x
		if _also != null:
			x += float(get_theme_constant(&"also_gap", THEME_TYPE))
			_also.draw(rid, Vector2(x, middle - _also.get_size().y * 0.5), muted)

	func _mark(line: TextLine, origin: Vector2, from: int, to: int, color: Color) -> void:
		var server: TextServer = TextServerManager.get_primary_interface()
		var width: float = line.get_size().x
		for span: Vector2 in server.shaped_text_get_selection(line.get_rid(), from, to):
			var left: float = clampf(span.x, 0.0, width)
			var right: float = clampf(span.y, 0.0, width)
			if right > left:
				draw_rect(Rect2(origin.x + left, origin.y, right - left, line.get_size().y), color)


## The remote branches of `ref_label` at its commit whose name (without the
## remote) differs from the branch's: the others go without saying.
static func other_remotes(ref_label: Dictionary) -> PackedStringArray:
	var own: String = String(ref_label.get("name", ""))
	var out: PackedStringArray = PackedStringArray()
	for remote: Variant in ref_label.get("remotes", []):
		var full: String = String(remote)
		if full.substr(full.find("/") + 1) != own:
			out.append(full)
	return out


func _ready() -> void:
	theme_type_variation = &"WorktreeListPanel"
	_rows.theme_type_variation = &"WorktreeListRows"
	_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_scroll.follow_focus = true
	_scroll.add_child(_rows)
	add_child(_scroll)


## Opens at `at_position` (screen) with a row per label of `refs`, `search`
## (a search's text) marked in their names.
func open_at(refs: Array, at_position: Vector2, search: String = "") -> void:
	fill(refs, search)
	popup(Rect2i(Vector2i(at_position), Vector2i.ZERO))
	reset_size()
	size = Vector2i(Vector2(size) * get_parent().get_window().content_scale_factor)
	if not _buttons.is_empty():
		# Focused for the keys, without the bar until a key moves it.
		LateFocus.grab(_buttons[0], true)


## Builds a row per label of `refs`, `search` marked in their names.
func fill(refs: Array, search: String = "") -> void:
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	_buttons.clear()
	var window: Vector2 = get_parent().get_viewport().get_visible_rect().size
	var name_width: float = window.x * MAX_WIDTH_SHARE
	var tags: bool = false
	for ref_label: Dictionary in refs:
		var tag: bool = String(ref_label.get("kind", "")) == "tag"
		if tag and not tags and not _buttons.is_empty():
			_rows.add_child(HSeparator.new())
		tags = tags or tag
		var row: Button = _row(ref_label, name_width, search)
		_rows.add_child(row)
		_buttons.append(row)
		_fit(row)
	_scroll.scroll_vertical = 0
	_scroll.custom_minimum_size.y = minf(_rows.get_combined_minimum_size().y, window.y * MAX_HEIGHT_SHARE)


## The rows' ref names, for tests.
func names() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Button in _buttons:
		out.append(String((row.get_meta(&"label") as Dictionary)["name"]))
	return out


## The drawn line of row `index`, for tests.
func line(index: int) -> Line:
	return _buttons[index].get_child(0) as Line


## Row `index`, for tests.
func row_button(index: int) -> Button:
	return _buttons[index]


## Opens the menu of row `index` as a click would (for tests).
func choose(index: int) -> void:
	_buttons[index].pressed.emit()


func _row(ref_label: Dictionary, name_width: float, search: String) -> Button:
	var button: Button = Button.new()
	button.theme_type_variation = &"RefListRow"
	button.focus_mode = Control.FOCUS_ALL
	button.set_meta(&"label", ref_label)
	button.tooltip_text = RefChip.tooltip(ref_label)
	button.pressed.connect(_choose.bind(button))
	button.gui_input.connect(func(event: InputEvent) -> void:
		var mouse: InputEventMouseButton = event as InputEventMouseButton
		if (mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_RIGHT) \
				or ListKeys.is_menu(event):
			button.accept_event()
			_choose(button))
	button.add_child(Line.new(ref_label, name_width, search))
	return button


## A button's children don't size it: makes room for the row's line (once
## the row is in the tree, so the theme applies).
func _fit(button: Button) -> void:
	var drawn: Line = button.get_child(0) as Line
	var style: StyleBox = button.get_theme_stylebox(&"normal")
	drawn.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	drawn.offset_left = style.get_margin(SIDE_LEFT)
	drawn.offset_top = style.get_margin(SIDE_TOP)
	drawn.offset_right = -style.get_margin(SIDE_RIGHT)
	drawn.offset_bottom = -style.get_margin(SIDE_BOTTOM)
	button.custom_minimum_size = drawn.get_combined_minimum_size() + style.get_minimum_size()


## The menu opens beside the row, as a submenu would, so it leaves the
## other rows in sight.
func _choose(button: Button) -> void:
	var at: Vector2 = button.get_screen_transform() * Vector2(button.size.x, 0.0)
	menu_requested.emit(RefChip.ref_target(button.get_meta(&"label")), at, self)
