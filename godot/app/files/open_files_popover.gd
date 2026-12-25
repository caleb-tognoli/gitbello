class_name OpenFilesPopover
extends PopupPanel
## The list under the ▾ of the Files view's tabs: every open file in the
## tabs' order with its folder, a preview tab's name in italics, a dot before
## one with unsaved edits, the current one selected. Up, Down and Enter or a
## click choose one; Escape closes.

## The tab `id` was chosen.
signal file_chosen(id: int)

const THEME_TYPE: StringName = &"OpenFilesPopover"

var _rows: Rows = Rows.new()


func _init() -> void:
	theme_type_variation = THEME_TYPE


func _ready() -> void:
	add_child(_rows)
	_rows.chosen.connect(func(index: int) -> void:
		var id: int = int(_rows.tabs[index]["id"])
		hide()
		file_chosen.emit(id))


## Opens under `anchor`, their right edges in line, listing `tabs`
## (`RepoSession.files_tabs()`).
func open_below(anchor: Control, tabs: Array[Dictionary]) -> void:
	_rows.show_tabs(tabs)
	var width: float = float(get_theme_constant(&"width", THEME_TYPE))
	var shown: int = mini(tabs.size(), get_theme_constant(&"max_rows", THEME_TYPE))
	_rows.custom_minimum_size = Vector2(width, float(shown) * _rows.row_height())
	var host: Window = anchor.get_window()
	var embedded: bool = host.gui_embed_subwindows
	var space: Transform2D = anchor.get_global_transform_with_canvas() if embedded else anchor.get_screen_transform()
	var corner: Vector2 = space * anchor.size
	popup(Rect2i(Vector2i(corner), Vector2i.ZERO))
	reset_size()
	if not embedded:
		size = Vector2i(Vector2(size) * host.content_scale_factor)
	position = Vector2i(maxi(int(corner.x) - size.x, 0 if embedded else host.position.x), int(corner.y))
	_rows.grab_focus()
	_rows.reveal_selection()


## The rows (for tests: keys go to them).
func rows() -> VirtualList:
	return _rows


class Rows:
	extends VirtualList

	signal chosen(index: int)

	var tabs: Array[Dictionary] = []

	func _init() -> void:
		super()
		multi_select = false

	func _ready() -> void:
		super()
		row_activated.connect(chosen.emit)

	func show_tabs(value: Array[Dictionary]) -> void:
		tabs = value
		refresh()
		select_only(-1)
		for i: int in tabs.size():
			if bool(tabs[i]["current"]):
				select_only(i)

	func _get_row_count() -> int:
		return tabs.size()

	## A click chooses at once.
	func _gui_input(event: InputEvent) -> void:
		var mouse: InputEventMouseButton = event as InputEventMouseButton
		if mouse != null and mouse.button_index == MOUSE_BUTTON_LEFT:
			if not mouse.pressed and row_at(mouse.position) >= 0:
				chosen.emit(row_at(mouse.position))
			accept_event()
			return
		if event is InputEventMouseMotion:
			var over: int = row_at((event as InputEventMouseMotion).position)
			if over >= 0 and over != cursor:
				select_only(over)
		super(event)

	func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
		var tab: Dictionary = tabs[index]
		var font: Font = get_theme_font(&"font", &"Label")
		var name_font: Font = get_theme_font(&"preview_font", FileTabs.THEME_TYPE) if bool(tab["preview"]) else font
		var font_size: int = get_theme_font_size(&"font_size", &"Label")
		var pad: float = float(get_theme_constant(&"padding", OpenFilesPopover.THEME_TYPE))
		var path: String = String(tab["path"])
		var baseline: float = rect.position.y + (rect.size.y + font.get_ascent(font_size) - font.get_descent(font_size)) / 2.0
		var left: float = rect.position.x + pad
		if bool(tab.get("unsaved", false)):
			var dot: float = FileRowPainter.unsaved_dot_size(font_size)
			draw_circle(Vector2(left + dot / 2.0, rect.get_center().y), dot / 2.0,
					get_theme_color(&"unsaved_color", FileRowPainter.THEME_TYPE), true, -1.0, true)
			left += dot + float(get_theme_constant(&"gap", FileTabs.THEME_TYPE))
		var room: float = rect.end.x - pad - left
		var width: float = minf(name_font.get_string_size(path.get_file(), HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x, room)
		draw_string(name_font, Vector2(left, baseline), path.get_file(), HORIZONTAL_ALIGNMENT_LEFT,
				ceilf(width) + 2.0, font_size, get_theme_color(&"font_color", &"Label"))
		var folder_room: float = room - width - pad
		if folder_room > pad * 2.0:
			var measure: Callable = func(text: String) -> float:
				return font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
			var folder: String = FileRowPainter.left_trimmed(path.get_base_dir(), folder_room, 0, measure)
			draw_string(font, Vector2(left + width + pad, baseline), folder, HORIZONTAL_ALIGNMENT_LEFT, -1,
					font_size, FileRowPainter.dir_color(self))

	func _get_tooltip(at_position: Vector2) -> String:
		var index: int = row_at(at_position)
		return FileTabs.tooltip_of(tabs[index]) if index >= 0 else ""
