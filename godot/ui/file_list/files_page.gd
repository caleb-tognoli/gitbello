class_name FilesPage
extends VBoxContainer
## What a diff shows for a Folded files group's header or a folder of a file
## list (docs/UX.md, "File lists as a tree"): a header with its name, how many files it
## holds, their lines added and removed and, for a group, Folded files…;
## then the files (`FilesPageList`). A click on one opens it in its list
## (`FoldingFileList.reveal_file`). Changes' and a shelf's lines are counted
## in the background: their files show first, the counts follow.

var _files: FoldingFileList = null
## The session whose counts it waits for while it shows.
var _followed: RepoSession = null
var _header: PanelContainer = PanelContainer.new()
var _row: HBoxContainer = HBoxContainer.new()
var _icon: TextureRect = TextureRect.new()
var _name: Label = Label.new()
var _count: Label = Label.new()
var _added: Label = Label.new()
var _removed: Label = Label.new()
var _manage: Button = Button.new()
var _list: FilesPageList = FilesPageList.new()


func _init() -> void:
	theme_type_variation = &"ShellLayout"
	size_flags_vertical = Control.SIZE_EXPAND_FILL
	hide()


func _ready() -> void:
	_header.theme_type_variation = &"DiffHeader"
	add_child(_header)
	_row.theme_type_variation = &"DiffHeaderRow"
	_row.resized.connect(_fit_name)
	_header.add_child(_row)
	_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_row.add_child(_icon)
	_name.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_name.mouse_filter = Control.MOUSE_FILTER_PASS
	_row.add_child(_name)
	_count.theme_type_variation = &"CountBadge"
	_count.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_count.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	_row.add_child(_count)
	var gap: Control = Control.new()
	gap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	gap.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_row.add_child(gap)
	var stats: HBoxContainer = HBoxContainer.new()
	stats.theme_type_variation = &"StatRow"
	_row.add_child(stats)
	_added.theme_type_variation = &"StatAdded"
	stats.add_child(_added)
	_removed.theme_type_variation = &"StatRemoved"
	stats.add_child(_removed)
	_manage.text = "Folded files…"
	_manage.icon = Actions.icon(&"repo.folded_files")
	_manage.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_manage.pressed.connect(func() -> void: Actions.run_action(&"repo.folded_files", _manage))
	_row.add_child(_manage)
	_list.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_list.file_chosen.connect(_on_file_chosen)
	add_child(_list)
	_apply_theme()


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_VISIBILITY_CHANGED and not visible:
		_follow(null)


## Shows the files of the header or folder at `files`' cursor. The page
## already showing them keeps its place and reads them again.
func show_of(files: FoldingFileList) -> void:
	var key: Dictionary = files.row_key(files.cursor)
	var id: String = files.tree_list()
	var same: bool = visible and _list.session == files.session and _list.list_id == id and _list.of == key
	_files = files
	_list.session = files.session
	_list.list_id = id
	_list.of = key
	var group: bool = key.has("group")
	_icon.texture = AppTheme.icon(&"FileList" if group else &"Folder")
	_name.text = String(key["group"] if group else key["folder"])
	_name.tooltip_text = _name.text
	_manage.visible = group
	if not same:
		_list.reset()
	show()
	_follow(files.session)
	_reload()
	files.session.load_page_counts(id, key)


## The files (for tests and screenshots).
func list() -> FilesPageList:
	return _list


## The group's Folded files… button.
func manage_button() -> Button:
	return _manage


## The header as text: `src/ui 5 +12 −3`, "" while hidden, for tests.
func header_text() -> String:
	if not visible:
		return ""
	return " ".join(PackedStringArray([_name.text, _count.text, DiffPanel.shown_counts(_added, _removed)])).strip_edges()


func _reload() -> void:
	var info: Dictionary = _list.session.files_page(_list.list_id, _list.of)
	var additions: int = int(info.get("additions", -1))
	var deletions: int = int(info.get("deletions", -1))
	_count.text = ListHeader.number_text(int(info.get("count", 0)))
	DiffPanel.show_counts(_added, _removed, additions, deletions)
	_fit_name()
	_list.reload(int(info.get("count", 0)), additions, deletions)


## Listens to `session`'s line counts while the page shows (null: to none).
func _follow(session: RepoSession) -> void:
	var before: RepoSession = _followed
	if before == session:
		return
	if before != null and is_instance_valid(before) and before.page_counted.is_connected(_on_counted):
		before.page_counted.disconnect(_on_counted)
	_followed = session
	if session != null:
		session.page_counted.connect(_on_counted)


func _on_counted(list_name: String) -> void:
	if visible and _list.list_id.get_slice(":", 0) == list_name:
		_reload()


func _on_file_chosen(path: String) -> void:
	var files: FoldingFileList = _files
	if files != null and files.reveal_file(path, String(_list.of.get("group", ""))):
		files.grab_focus()


## The whole name when it fits beside the rest of the header, else cut.
func _fit_name() -> void:
	_name.custom_minimum_size.x = 0.0
	var room: float = _row.size.x - _row.get_combined_minimum_size().x
	var natural: float = _name.get_theme_font(&"font").get_string_size(_name.text, HORIZONTAL_ALIGNMENT_LEFT, -1.0,
			_name.get_theme_font_size(&"font_size")).x
	_name.custom_minimum_size.x = ceilf(clampf(natural, 0.0, maxf(room, 0.0)))


func _apply_theme() -> void:
	var side: float = float(get_theme_constant(&"icon_size", FileRowPainter.THEME_TYPE))
	_icon.custom_minimum_size = Vector2(side, side)
	# A folder's header, without the button, is as tall as a group's.
	_row.custom_minimum_size.y = _manage.get_combined_minimum_size().y
	_fit_name()
