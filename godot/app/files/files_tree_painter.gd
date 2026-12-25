class_name FilesTreePainter
extends FileRowPainter
## Draws a row of the Files view's tree (`FilesTreeList`,
## docs/FILES_VIEW.md): a folder with its arrow, icon and name, and the
## number of changed files under it in a chip in the changed files' colour; a
## file's name in the folder icons' column, with its status icon before it only
## when it changed, and a dot at the row's end while it has unsaved edits
## (`unsaved`). Submodules, repositories inside the folder and links
## have an icon of their own, ignored files are muted, and the row of the
## file shown on the right has a faint background.

const FILES_TYPE: StringName = &"FilesTree"
## The icon before the name of a row that is not a plain file.
const KIND_ICONS: Dictionary[String, StringName] = {
	"submodule": &"GitRemote",
	"repo": &"GitBranch",
	"link": &"Link",
}

var _current_color: Color = Color.WHITE
var _changed_box: StyleBoxFlat = StyleBoxFlat.new()
var _changed_color: Color = Color.WHITE


func update_theme(control: Control) -> void:
	super(control)
	_current_color = control.get_theme_color(&"current_color", FILES_TYPE)
	_changed_color = control.get_theme_color(&"modified_color", THEME_TYPE)
	_changed_box.bg_color = control.get_theme_color(&"changed_bg", FILES_TYPE)
	_changed_box.set_corner_radius_all(control.get_theme_constant(&"chip_radius", THEME_TYPE))


## The file on the right's row, while another row is selected.
func draw_current(canvas: CanvasItem, rect: Rect2) -> void:
	canvas.draw_rect(rect, _current_color)


func draw(canvas: CanvasItem, rect: Rect2, data: Dictionary) -> void:
	if data.is_empty() or _font == null:
		return
	var depth: int = int(data.get("depth", 0))
	var x: float = rect.position.x + _padding
	_draw_guides(canvas, rect, x, depth)
	x += float(depth) * _indent
	var kind: String = String(data["kind"])
	var ignored: bool = bool(data.get("ignored", false))
	var dim: Color = _ignored_color if ignored else _dir_color
	if kind == "folder":
		var arrow: StringName = &"GuiTreeArrowDown" if bool(data.get("open", false)) else &"GuiTreeArrowRight"
		_draw_icon(canvas, rect, x, AppTheme.tintable_icon(arrow), dim)
	x += _indent
	if kind == "folder":
		_draw_icon(canvas, rect, x, AppTheme.tintable_icon(&"Folder"), dim)
		x += _code_width
	else:
		x += _draw_file_icons(canvas, rect, x, data, dim)
	var right: float = rect.end.x - _padding
	if bool(data.get("unsaved", false)):
		var dot: float = unsaved_dot_size(_font_size)
		canvas.draw_circle(Vector2(right - dot / 2.0, rect.get_center().y), dot / 2.0, _unsaved_color, true, -1.0, true)
		right -= dot + _padding
	var gap: float = roundf(_padding / 2.0)
	var changed: int = int(data.get("changed", 0)) if kind == "folder" else 0
	var chip: String = str(changed) if changed > 0 else ""
	var note: String = _note(data)
	var chip_width: float = _chip_width(chip) + gap if not chip.is_empty() else 0.0
	var note_width: float = _text_width(note) + _padding if not note.is_empty() else 0.0
	var room: float = right - x - chip_width - note_width
	var top: float = rect.position.y + (rect.size.y - _font.get_height(_font_size)) / 2.0
	var width: float = 0.0
	if room > 0.0:
		var name: String = String(data.get("name", ""))
		# A joined folder's last name says the most; a file's first letters do.
		if kind == "folder":
			name = left_trimmed(name, room, 0, _text_width)
		if not name.is_empty():
			_trimmed(name, room).draw(canvas.get_canvas_item(), Vector2(x, top), _ignored_color if ignored else _path_color)
			width = minf(_text_width(name), room)
	if not chip.is_empty():
		_draw_changed(canvas, rect, x + width + gap, chip)
	if not note.is_empty():
		var color: Color = _code_colors["D"] if not String(data.get("error", "")).is_empty() else _dir_color
		canvas.draw_string(_font, Vector2(x + width + chip_width + _padding, top + _font.get_ascent(_font_size)), note,
				HORIZONTAL_ALIGNMENT_LEFT, maxf(right - x - width - chip_width - _padding, 1.0), _font_size, color)


## The status icon of a changed file, else the icon of what the row is (none
## for a plain file); returns the width taken.
func _draw_file_icons(canvas: CanvasItem, rect: Rect2, x: float, data: Dictionary, dim: Color) -> float:
	var code: String = String(data.get("code", ""))
	var width: float = 0.0
	if CODE_ICONS.has(code):
		_draw_icon(canvas, rect, x, AppTheme.tintable_icon(CODE_ICONS[code]), _code_colors.get(code, _dir_color))
		width += _code_width
	var kind: String = String(data["kind"])
	if KIND_ICONS.has(kind):
		_draw_icon(canvas, rect, x + width, AppTheme.tintable_icon(KIND_ICONS[kind]), dim)
		width += _code_width
	return width


func _draw_icon(canvas: CanvasItem, rect: Rect2, x: float, icon: Texture2D, color: Color) -> void:
	if icon != null:
		canvas.draw_texture_rect(icon, Rect2(x, rect.position.y + (rect.size.y - _icon_size) / 2.0, _icon_size,
				_icon_size), false, color)


func _draw_changed(canvas: CanvasItem, rect: Rect2, left: float, text: String) -> void:
	var text_size: Vector2 = _font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, _chip_font_size)
	var inset: float = roundf(_padding / 2.0)
	var chip: Rect2 = Rect2(left, roundf(rect.get_center().y - text_size.y / 2.0), text_size.x + inset * 2.0, text_size.y)
	canvas.draw_style_box(_changed_box, chip)
	canvas.draw_string(_font, chip.position + Vector2(inset, _font.get_ascent(_chip_font_size)), text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, _chip_font_size, _changed_color)


## After the name of an ignored folder: it is being read, or why it wasn't.
static func _note(data: Dictionary) -> String:
	var error: String = String(data.get("error", ""))
	if not error.is_empty():
		return error.get_slice("\n", 0)
	return "…" if bool(data.get("loading", false)) else ""
