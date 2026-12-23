class_name DefinitionsList
extends VirtualList
## Where a name is defined, best first (`RepoSession.definitions_info`'s
## rows): the file and line with the definition's kind at the right, and
## under them what encloses it and its folder, muted. Sizes come from the
## `DefinitionsList` theme type, colours from the file rows.

const ROW_THEME: StringName = &"DefinitionsList"

var _rows: Array[Dictionary] = []
var _font: Font = null
var _font_size: int = 0
var _small_size: int = 0
var _padding: float = 0.0
var _gap: float = 0.0
var _name_color: Color = Color.WHITE
var _muted: Color = Color.WHITE


func _init() -> void:
	super()
	multi_select = false


func _ready() -> void:
	super()
	_update_theme()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_update_theme()
		queue_redraw()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		queue_redraw()


## Shows `rows` with row `picked` selected. Emits nothing.
func show_rows(rows: Array[Dictionary], picked: int) -> void:
	_rows = rows
	refresh()
	set_block_signals(true)
	select_only(picked if picked < _rows.size() else -1)
	set_block_signals(false)
	queue_redraw()


## A row as `definitions_info` gives it, or empty.
func row(index: int) -> Dictionary:
	return _rows[index] if index >= 0 and index < _rows.size() else {}


func row_height() -> float:
	return float(maxi(1, get_theme_constant(&"row_height", ROW_THEME)))


func _get_row_count() -> int:
	return _rows.size()


func _draw_row(index: int, rect: Rect2, _selected_row: bool) -> void:
	var data: Dictionary = row(index)
	if data.is_empty() or _font == null:
		return
	var left: float = rect.position.x + _padding
	var right: float = rect.end.x - _padding
	var line: float = _font.get_height(_font_size)
	var small: float = _font.get_height(_small_size)
	var top: float = rect.position.y + (rect.size.y - line - small - _gap) / 2.0
	var baseline: float = top + _font.get_ascent(_font_size)
	var kind: String = tr(String(data["kind"]))
	var kind_width: float = _width(kind, _small_size)
	draw_string(_font, Vector2(right - kind_width, baseline), kind, HORIZONTAL_ALIGNMENT_LEFT, -1, _small_size, _muted)
	var path: String = String(data["path"])
	var room: float = maxf(1.0, right - kind_width - _padding - left)
	var number: String = ":%d" % int(data["line"])
	var number_width: float = _width(number, _font_size)
	var file: String = FileRowPainter.left_trimmed(path.get_file(), room - number_width, 1, _width.bind(_font_size))
	draw_string(_font, Vector2(left, baseline), file, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size, _name_color)
	draw_string(_font, Vector2(left + _width(file, _font_size), baseline), number, HORIZONTAL_ALIGNMENT_LEFT, -1,
			_font_size, _muted)
	draw_string(_font, Vector2(left, top + line + _gap + _font.get_ascent(_small_size)), place(data),
			HORIZONTAL_ALIGNMENT_LEFT, maxf(1.0, right - left), _small_size, _muted)


## What encloses a row's definition, then its folder: "Player · src/game".
static func place(data: Dictionary) -> String:
	var parts: PackedStringArray = PackedStringArray()
	for part: String in [String(data["scope"]), String(data["path"]).get_base_dir()]:
		if not part.is_empty():
			parts.append(part)
	return " · ".join(parts)


func _get_tooltip(at_position: Vector2) -> String:
	var data: Dictionary = row(row_at(at_position))
	return "" if data.is_empty() else "%s:%d" % [data["path"], data["line"]]


func _width(text: String, font_size: int) -> float:
	return _font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x


func _update_theme() -> void:
	_font = get_theme_font(&"font", &"Label")
	_font_size = get_theme_font_size(&"font_size", &"Label")
	_small_size = get_theme_font_size(&"font_size", ROW_THEME)
	_gap = float(get_theme_constant(&"line_gap", ROW_THEME))
	_padding = float(get_theme_constant(&"padding", FileRowPainter.THEME_TYPE))
	_name_color = get_theme_color(&"path_color", FileRowPainter.THEME_TYPE)
	_muted = get_theme_color(&"dir_color", FileRowPainter.THEME_TYPE)
