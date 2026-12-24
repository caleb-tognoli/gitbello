class_name FolderPopover
extends PopupPanel
## The changed files under a folder of a diff header's path, opened under it
## by a click (`HeaderPaths`): a row each with its status icon, its path from
## the folder and the lines added and removed. The files of closed folders
## and of Folded files groups are there too, whether the list shows as a tree
## or not. Rows are read in slices (`FilesPageList`). Up, Down and Enter or a
## click choose one; a right click asks for its menu; Escape closes.

## The file at `path` was chosen.
signal file_chosen(path: String)
## The file at `path` was right-clicked at `at` (screen).
signal menu_requested(path: String, at: Vector2)

const THEME_TYPE: StringName = &"FolderPopover"

var _rows: FilesPageList = FilesPageList.new()
## The rows shown without scrolling, and the window it opened in.
var _shown: int = 0
var _host: Window = null


func _init() -> void:
	theme_type_variation = THEME_TYPE


func _ready() -> void:
	add_child(_rows)
	_rows.file_chosen.connect(func(path: String) -> void:
		hide()
		file_chosen.emit(path))
	_rows.context_menu_requested.connect(func(index: int, at_position: Vector2) -> void:
		var path: String = String(_rows.row(index).get("path", ""))
		var at: Vector2 = _rows.get_screen_position() + at_position
		hide()
		if not path.is_empty():
			menu_requested.emit(path, at))


func _notification(what: int) -> void:
	if what == NOTIFICATION_VISIBILITY_CHANGED and not visible and _rows.session != null:
		if _rows.session.page_counted.is_connected(_on_counted):
			_rows.session.page_counted.disconnect(_on_counted)


## Opens under `rect` of `anchor`, listing the files of `list` under
## `folder` (`src/app/`). False when it has none.
func open_below(anchor: Control, rect: Rect2, list: FoldingFileList, folder: String) -> bool:
	if list == null or list.session == null:
		return false
	hide()
	_rows.session = list.session
	_rows.list_id = list.tree_list()
	_rows.of = {"under": folder}
	_rows.base = folder
	_rows.reset()
	_reload()
	if _rows.row_count() == 0:
		return false
	var embedded: bool = anchor.get_window().gui_embed_subwindows
	var space: Transform2D = anchor.get_global_transform_with_canvas() if embedded else anchor.get_screen_transform()
	_open_at(anchor.get_window(), embedded, Rect2(space * rect.position, space.basis_xform(rect.size)))
	list.session.page_counted.connect(_on_counted)
	list.session.load_page_counts(_rows.list_id, _rows.of)
	_rows.select_only(0)
	_rows.grab_focus()
	return true


## The rows (for tests: keys go to them).
func rows() -> FilesPageList:
	return _rows


func _reload() -> void:
	var info: Dictionary = _rows.session.files_page(_rows.list_id, _rows.of)
	_rows.reload(int(info.get("count", 0)), int(info.get("additions", -1)), int(info.get("deletions", -1)))


func _on_counted(list_name: String) -> void:
	if visible and _rows.list_id.get_slice(":", 0) == list_name:
		_reload()
		_widen()


## Makes room for the counts, read after the popover opened.
func _widen() -> void:
	var width: float = _rows_width()
	if width <= _rows.custom_minimum_size.x:
		return
	_rows.custom_minimum_size.x = width
	var embedded: bool = is_embedded()
	size.x = int(get_contents_minimum_size().x * (1.0 if embedded else _host.content_scale_factor))
	position.x = _inside(position.x, embedded)


## The width the rows shown take in full, within the theme's limits.
func _rows_width() -> float:
	return ceilf(clampf(_rows.wanted_width(_shown), float(get_theme_constant(&"min_width", THEME_TYPE)),
			float(get_theme_constant(&"max_width", THEME_TYPE))))


## `x` moved so that the popover stays inside its host window sideways.
func _inside(x: float, embedded: bool) -> int:
	var left: float = 0.0 if embedded else float(_host.position.x)
	var right: float = left + (_host.get_visible_rect().size.x if embedded else float(_host.size.x))
	return int(clampf(x, left, maxf(right - float(size.x), left)))


## Under the link `below`, inside `host` sideways, as tall as its rows, up to
## `max_rows` and the screen's end.
func _open_at(host: Window, embedded: bool, below: Rect2) -> void:
	var factor: float = 1.0 if embedded else host.content_scale_factor
	var row_height: float = _rows.row_height()
	var room: float = (host.get_visible_rect().size.y if embedded
			else float(DisplayServer.screen_get_usable_rect(host.current_screen).end.y)) - below.end.y
	var fitting: int = maxi(int(room / factor / row_height) - 1, 4)
	_host = host
	_shown = mini(_rows.row_count(), mini(get_theme_constant(&"max_rows", THEME_TYPE), fitting))
	_rows.custom_minimum_size = Vector2(_rows_width(), float(_shown) * row_height)
	popup(Rect2i(Vector2i(below.position), Vector2i.ZERO))
	reset_size()
	if not embedded:
		size = Vector2i(Vector2(size) * factor)
	position = Vector2i(_inside(below.position.x, embedded), int(below.end.y))
