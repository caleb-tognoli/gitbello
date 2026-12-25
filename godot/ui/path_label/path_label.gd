class_name PathLabel
extends Control
## One path on one line, as the file lists write it: the folder muted, the
## file name in the text colour. When it is too narrow the folder is cut
## first (`src/compo…/file.rs`), then the name. Colours come from the
## `ChangeList` theme type. With `path_links`, a click on a folder emits
## `path_clicked` with that folder (`src/app/`; one cut short with the whole
## folder), and a click on the file name with the whole path; a right click
## emits `menu_requested` alike. What a click does is the view's to decide,
## and to say in `folder_tip` and `file_tip`. A `mark` (the unsaved dot, a lock)
## follows the path, the path cut to leave it room.

## The file name or a folder (ending in `/`) of the path was clicked (with
## `path_links`).
signal path_clicked(path: String)
## The file name or a folder was right-clicked at `at` (screen), with
## `path_links`; past the path it is the file.
signal menu_requested(path: String, at: Vector2)

const THEME_TYPE: StringName = &"ChangeList"

## The file name and the folders drawn are clickable (`path_clicked`).
var path_links: bool = false
## The tooltips (keys) of a folder and of the file name, saying what a click
## does: "%s" is the folder or the path.
var folder_tip: String = ""
var file_tip: String = ""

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
			tooltip_text = link_tip(link) if not link.is_empty() else _saved_tip
			_hovered = link
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
		var link: String = link_at(click.position.x)
		if not link.is_empty():
			accept_event()
			path_clicked.emit(link)
	elif click != null and click.pressed and click.button_index == MOUSE_BUTTON_RIGHT and not path.is_empty():
		var link: String = link_at(click.position.x)
		accept_event()
		menu_requested.emit(link if not link.is_empty() else path, get_screen_position() + click.position)


## What a click on `link` (a folder ending in `/`, or the path) does.
func link_tip(link: String) -> String:
	var tip: String = tr(folder_tip if link.ends_with("/") else file_tip)
	return tip % link if tip.contains("%s") else tip


## What is drawn at `x`: a folder (ending in `/`), or the whole path over the
## file name; "" past the path.
func link_at(x: float) -> String:
	if path.is_empty() or x < 0.0 or x >= drawn_width():
		return ""
	var folder_end: float = folder_width()
	# The separator before the name belongs to the folder.
	if folder_end <= 0.0 or x >= folder_end + _width("/"):
		return path
	var folder: String = path.get_base_dir()
	var at: String = ""
	for segment: String in folder.split("/", false):
		at += segment + "/"
		if x < _width(at):
			return at
	return at


## The width the folder is drawn in, its separator left out: its own when the
## whole path fits, cut to what the name leaves when it does not; 0 when only
## the file name is drawn.
func folder_width() -> float:
	var lead: TextLine = _folder_line()
	return minf(lead.get_line_width(), lead.width) if lead != null else 0.0


## The width the path is drawn in; the mark follows it.
func drawn_width() -> float:
	var folder_end: float = folder_width()
	var name_width: float = _width(path.get_file())
	return folder_end + _width("/") + name_width if folder_end > 0.0 else minf(name_width, _room())


## The folder as it is drawn; null when the path has none or is too narrow
## for it.
func _folder_line() -> TextLine:
	var folder: String = path.get_base_dir()
	if folder.is_empty():
		return null
	if fits():
		return _line(folder, _width(folder))
	var room: float = _room() - _width(path.get_file()) - _width("/")
	return _line(folder, room) if room >= _width("…") * 3.0 else null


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
	return size.x - mark_room()


## The room the mark and its gap take after the path (0 without one).
func mark_room() -> float:
	return mark_size.x + mark_size.y * 0.5 if mark != null else 0.0


func _draw() -> void:
	if path.is_empty():
		return
	var name_color: Color = get_theme_color(&"path_color", THEME_TYPE)
	var dir_color: Color = get_theme_color(&"dir_color", THEME_TYPE)
	var file: String = path.get_file()
	var top: float = (size.y - get_minimum_size().y) * 0.5
	var lead: TextLine = _folder_line()
	if lead == null:
		_line(file, _room()).draw(get_canvas_item(), Vector2(0.0, top), name_color)
	else:
		var folder_end: float = folder_width()
		lead.draw(get_canvas_item(), Vector2(0.0, top), dir_color)
		_line("/", _width("/")).draw(get_canvas_item(), Vector2(folder_end, top), dir_color)
		_line(file, _width(file)).draw(get_canvas_item(), Vector2(folder_end + _width("/"), top), name_color)
	if mark != null:
		draw_texture_rect(mark, Rect2(Vector2(drawn_width() + mark_size.y * 0.5, (size.y - mark_size.y) * 0.5), mark_size), false)


func _line(text: String, width: float) -> TextLine:
	var line: TextLine = TextLine.new()
	line.add_string(text, get_theme_font(&"font", &"Label"), get_theme_font_size(&"font_size", &"Label"))
	line.width = maxf(1.0, ceilf(width))
	line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	return line
