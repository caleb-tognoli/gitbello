class_name PathLabel
extends Control
## One path on one line, as the file lists write it: the folder muted, the
## file name in the text colour. When it is too narrow the folder is cut
## first (`src/compo…/file.rs`), then the name. Colours come from the
## `ChangeList` theme type. With `path_links`, a click on a folder emits
## `path_clicked` with that folder (`src/app/`; one cut short with the whole
## folder), and a click on the file name with the whole path. A `mark` (the
## unsaved dot) follows the path, the path cut to leave it room.

## The file name or a folder (ending in `/`) of the path was clicked (with
## `path_links`).
signal path_clicked(path: String)

const THEME_TYPE: StringName = &"ChangeList"

## The file name and the folders drawn are clickable (`path_clicked`).
var path_links: bool = false

## The link under the mouse, and the tooltip it replaced.
var _hovered: String = ""
var _saved_tip: String = ""

## Drawn right after the path at `mark_size` (null: none).
var mark: Texture2D = null:
	set(value):
		mark = value
		queue_redraw()
var mark_size: Vector2 = Vector2.ZERO:
	set(value):
		mark_size = value
		queue_redraw()

## The path, `/`-separated.
var path: String = "":
	set(value):
		if path == value:
			return
		path = value
		update_minimum_size()
		queue_redraw()


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_PASS
	size_flags_vertical = Control.SIZE_SHRINK_CENTER


func _gui_input(event: InputEvent) -> void:
	if not path_links:
		return
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		var link: String = link_at(motion.position.x)
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if not link.is_empty() else Control.CURSOR_ARROW
		if not link.is_empty() and _hovered.is_empty():
			_saved_tip = tooltip_text
		if link != _hovered:
			tooltip_text = tr("History of %s") % link if not link.is_empty() else _saved_tip
			_hovered = link
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
		var link: String = link_at(click.position.x)
		if not link.is_empty():
			accept_event()
			path_clicked.emit(link)


## What is drawn at `x`: a folder (ending in `/`), or the whole path over the
## file name; "" past the path.
func link_at(x: float) -> String:
	if path.is_empty() or x < 0.0 or x >= minf(full_width(), _room()):
		return ""
	var font: Font = get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"font_size", &"Label")
	var folder: String = path.get_base_dir()
	if folder.is_empty() or (not fits() and _folder_room() <= 0.0):
		return path
	if not fits() and x >= _folder_room():
		# The separator before the name belongs to the folder.
		return path if x >= _folder_room() + _width("/") else folder + "/"
	var at: String = ""
	for segment: String in folder.split("/", false):
		at += segment + "/"
		if x < font.get_string_size(at, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x:
			return at
	return path if fits() else at


## The width left for the folder when the path is cut; 0 when only the file
## name is drawn.
func _folder_room() -> float:
	var room: float = _room() - _width(path.get_file()) - _width("/")
	return room if room >= _width("…") * 3.0 else 0.0


func _width(text: String) -> float:
	return get_theme_font(&"font", &"Label").get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1,
			get_theme_font_size(&"font_size", &"Label")).x


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		update_minimum_size()
		queue_redraw()
	elif what == NOTIFICATION_MOUSE_EXIT and not _hovered.is_empty():
		tooltip_text = _saved_tip
		_hovered = ""


func _get_minimum_size() -> Vector2:
	var font: Font = get_theme_font(&"font", &"Label")
	return Vector2(0.0, font.get_height(get_theme_font_size(&"font_size", &"Label")))


## The width the whole path takes, measured as `_draw` lays it out: the
## folder, the separator and the name each on its own.
func full_width() -> float:
	var font: Font = get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"font_size", &"Label")
	var name_width: float = font.get_string_size(path.get_file(), HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var folder: String = path.get_base_dir()
	if folder.is_empty():
		return name_width
	return ceilf(font.get_string_size(folder, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x) \
			+ font.get_string_size("/", HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x + name_width


## Whether the path is drawn in full (not cut).
func fits() -> bool:
	return full_width() <= _room()


## The width the path may take: the mark and its gap left out.
func _room() -> float:
	return size.x - (_mark_width() if mark != null else 0.0)


func _mark_width() -> float:
	return mark_size.x + mark_size.y * 0.5


func _draw() -> void:
	if path.is_empty():
		return
	var font: Font = get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"font_size", &"Label")
	var name_color: Color = get_theme_color(&"path_color", THEME_TYPE)
	var dir_color: Color = get_theme_color(&"dir_color", THEME_TYPE)
	var file: String = path.get_file()
	var folder: String = path.get_base_dir()
	var top: float = (size.y - font.get_height(font_size)) * 0.5
	var name_width: float = font.get_string_size(file, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var separator: float = font.get_string_size("/", HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var ellipsis: float = font.get_string_size("…", HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var room: float = _room()
	var folder_room: float = room - name_width - separator
	var end: float = 0.0
	if folder.is_empty() or folder_room < ellipsis * 3.0:
		var whole: TextLine = _line(file, font, font_size, room)
		whole.draw(get_canvas_item(), Vector2(0.0, top), name_color)
		end = minf(whole.get_line_width(), room)
	else:
		var lead: TextLine = _line(folder, font, font_size, folder_room)
		lead.draw(get_canvas_item(), Vector2(0.0, top), dir_color)
		var x: float = minf(lead.get_line_width(), folder_room)
		_line("/", font, font_size, separator).draw(get_canvas_item(), Vector2(x, top), dir_color)
		_line(file, font, font_size, name_width).draw(get_canvas_item(), Vector2(x + separator, top), name_color)
		end = x + separator + name_width
	if mark != null:
		draw_texture_rect(mark, Rect2(Vector2(end + mark_size.y * 0.5, (size.y - mark_size.y) * 0.5), mark_size), false)


func _line(text: String, font: Font, font_size: int, width: float) -> TextLine:
	var line: TextLine = TextLine.new()
	line.add_string(text, font, font_size)
	line.width = maxf(1.0, ceilf(width))
	line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	return line
