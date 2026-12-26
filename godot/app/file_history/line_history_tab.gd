class_name LineHistoryTab
extends PanelContent
## Line history: the commits that changed some lines, in a tab of the
## panel under a view's diff. The commits on the left (`LineHistoryList`,
## the uncommitted changes to the lines first), the selected one's whole
## change to them on the right, always unified; two selected rows show how
## the lines changed between them (more, between the newest and the oldest).
## It stays on its lines until it is opened on others, and follows them:
## edits, commits and checkouts read the rows again. The line above the
## commits names the lines, the file (a link back to them), the version they
## were read from when it is not the working copy, and how many commits
## changed them. A
## row's menu (`Menus.line_history_row`) is all that opens other views.

## The file's name was clicked: show the lines in the view's diff.
signal lines_requested()

const ID: StringName = &"line_history"
## Lines shown above the first change of a long range.
const LEAD_ROWS: int = 3

var session: RepoSession = null:
	set = set_session

## The view whose panel this is in: names its history in the session.
var _view_id: String = ""
## What it was opened on (`WorktreeView.line_history_target`).
var _target: Dictionary = {}
var _info: Dictionary = {"open": false}
## The rows picked, newest first (`LineHistoryList.picked_ids`), and those
## whose change shows.
var _picked: PackedStringArray = PackedStringArray()
var _shown: PackedStringArray = PackedStringArray()

## The first pane, as narrow as the split makes it: the details, then the
## commits.
var _list_area: Control = Control.new()
var _details: PanelContainer = PanelContainer.new()
var _lines: Label = Label.new()
var _file: LinkButton = LinkButton.new()
var _version: Label = Label.new()
var _count: Label = Label.new()
var _list: LineHistoryList = LineHistoryList.new()
var _loading: LoadingIndicator = LoadingIndicator.new()
var _empty: EmptyState = EmptyState.create_compact()
var _code_area: Control = Control.new()
var _code: DiffView = DiffView.new()
var _code_empty: EmptyState = EmptyState.create_compact()
var _menu: ActionMenu = ActionMenu.new()


func _init(view_id: String = "") -> void:
	super()
	id = ID
	title = "Line history"
	icon = &"History"
	_view_id = view_id
	_list.view_id = view_id
	_list_area.clip_contents = true
	_list_area.resized.connect(_fit_file)
	var column: VBoxContainer = VBoxContainer.new()
	column.theme_type_variation = &"PaneColumn"
	column.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_list_area.add_child(column)
	_details.theme_type_variation = ListHeader.THEME_TYPE
	column.add_child(_details)
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"ListHeaderRow"
	_details.add_child(line)
	for label: Label in [_lines, _version, _count]:
		label.mouse_filter = Control.MOUSE_FILTER_PASS
		label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_version.theme_type_variation = &"DimLabel"
	_count.theme_type_variation = &"DimLabel"
	_file.underline = LinkButton.UNDERLINE_MODE_ON_HOVER
	_file.focus_mode = Control.FOCUS_NONE
	_file.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_file.pressed.connect(lines_requested.emit)
	_file.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_count.size_flags_horizontal = Control.SIZE_EXPAND | Control.SIZE_SHRINK_END
	for control: Control in [_lines, _file, _version, _count]:
		line.add_child(control)
	_list.size_flags_vertical = Control.SIZE_EXPAND_FILL
	column.add_child(_list)


func _ready() -> void:
	add_child(_list_area)
	_details.custom_minimum_size.y = float(get_theme_constant(&"height", ListHeader.THEME_TYPE))
	_list_area.custom_minimum_size.x = float(get_theme_constant(&"min_list_width", BottomPanel.THEME_TYPE))
	_list.selection_changed.connect(_on_selection)
	_list.context_menu_requested.connect(func(_row: int, at: Vector2) -> void:
		_menu.open(Menus.line_history_row(), _list.get_screen_position() + at))
	_list.gui_input.connect(_on_list_key)
	_list.add_child(_loading)
	_list.add_child(_empty)
	_code_area.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_code_area.clip_contents = true
	add_child(_code_area)
	_code.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_code.source = func(start: int, count: int, columns: Vector2i) -> Array:
		return session.line_change_lines(_view_id, start, count, columns) if session != null else []
	_code.change_source = func(_split: bool, from_row: int, forward: bool) -> int:
		return session.line_change_row(_view_id, from_row, forward) if session != null else -1
	_code.gui_input.connect(_on_code_key)
	_code.context_menu_requested.connect(func(_row: int, at: Vector2) -> void:
		_menu.open([&"diff.copy", &"diff.select_all"], _code.get_screen_position() + at))
	_code_area.add_child(_code)
	_code_area.add_child(_code_empty)
	add_child(_menu, false, Node.INTERNAL_MODE_BACK)
	add_to_group(HistoryView.GROUP)
	set_compact(Core.history_compact())
	_empty.hide()
	_code_empty.hide()
	_refresh()


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for control: Control in [_list_area, _code_area]:
			if is_instance_valid(control) and control.get_parent() == null:
				control.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_VISIBILITY_CHANGED:
		_hold()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_refresh()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.line_history_changed.disconnect(_on_changed)
	session = value
	_list.session = session
	_target = {}
	_picked = PackedStringArray()
	_shown = PackedStringArray()
	if session != null:
		session.line_history_changed.connect(_on_changed)


## One-line rows, as History's Compact rows.
func set_compact(value: bool) -> void:
	_list.compact = value


## History's graph and Show settings do not apply: only its commits' look.
func set_show_graph(_value: bool) -> void:
	pass


func set_only_matches(_value: bool) -> void:
	pass


## Reads the history of `target`'s lines (`WorktreeView.line_history_target`).
## The same lines again keep their rows and selection.
func open_on(target: Dictionary) -> void:
	if session == null:
		return
	_target = target.duplicate()
	if session.open_line_history(_view_id, String(target["lines_path"]), String(target["source"]),
			int(target["from"]), int(target["to"])):
		_picked = PackedStringArray()
	_hold()
	_refresh()


## The tab closed: its history ends.
func end() -> void:
	if session != null:
		session.close_line_history(_view_id)
	_target = {}
	_picked = PackedStringArray()
	_refresh()


func focus_body() -> void:
	LateFocus.grab(_list, true)


## What it was opened on.
func opened_on() -> Dictionary:
	return _target


## `RepoSession.line_history_info` as shown.
func info() -> Dictionary:
	return _info


## The row the menu acts on (`RepoSession.line_history_rows`; the
## uncommitted changes' `oid` is ""), or empty.
func menu_row() -> Dictionary:
	return _list.row_data(_list.cursor) if _list.cursor >= 0 and _list.cursor < _list.row_count() else {}


func list() -> LineHistoryList:
	return _list


## The selected change's lines.
func code() -> DiffView:
	return _code


## The file and version the shown change has on its old or new side:
## `{path, source}` ("" the working copy, or a commit).
func shown_version(old_side: bool) -> Dictionary:
	if _shown.is_empty():
		return {"path": "", "source": ""}
	var picked: String = _shown[_shown.size() - 1] if old_side else _shown[0]
	var row: Dictionary = _list.row_data(_list.row_of(picked))
	var path: String = String(row.get("path", _info.get("path", "")))
	if not old_side or _shown.size() > 1:
		return {"path": path, "source": _oid(picked)}
	var original: String = String(row.get("original_path", ""))
	return {"path": original if not original.is_empty() else path,
		"source": "HEAD" if picked == "working" else picked + "^"}


## The rows' menu, for tests.
func menu() -> ActionMenu:
	return _menu


## The details' text, for tests: "Lines 3–10 · login.rs · 4 commits".
func header_text() -> String:
	var parts: PackedStringArray = PackedStringArray()
	for control: Control in [_lines, _file, _version, _count]:
		if control.visible and not String(control.get(&"text")).is_empty():
			parts.append(String(control.get(&"text")))
	return " · ".join(parts)


## Off screen, nothing is read; what changed meanwhile is once it shows.
func _hold() -> void:
	if session != null and bool(_info.get("open", false)):
		session.hold_line_history(_view_id, not is_visible_in_tree())


func _on_changed(view_id: String) -> void:
	if view_id == _view_id:
		_refresh()


func _refresh() -> void:
	if not is_node_ready():
		return
	_info = session.line_history_info(_view_id) if session != null else {"open": false}
	var loading: bool = bool(_info.get("loading", false))
	var error: Dictionary = _info.get("error", {})
	var rows: int = int(_info.get("count", 0)) + int(bool(_info.get("has_working", false)))
	# Committing the uncommitted changes makes their row that commit's.
	if _picked == PackedStringArray(["working"]) and not bool(_info.get("has_working", false)):
		_picked = PackedStringArray()
	_list.show_rows(_info, _picked)
	if rows > 0:
		_picked = _list.picked_ids()
	if loading:
		_loading.show_loading(true)
	else:
		_loading.hide_loading()
	_empty.visible = not loading and rows == 0 and bool(_info.get("open", false))
	if _empty.visible:
		if error.is_empty():
			_empty.show_compact(&"History", "No commits changed them")
		else:
			_empty.show_compact(&"StatusError", String(error.get("stderr", error.get("message", ""))))
	_update_header()
	_show_change(true)


func _update_header() -> void:
	var gone: bool = bool(_info.get("gone", false))
	_lines.text = tr("Lines deleted") if gone else FolderHistory.lines_label(_info)
	_lines.theme_type_variation = &"WarningLabel" if gone else &""
	var path: String = String(_info.get("path", ""))
	_file.text = path.get_file()
	_file.tooltip_text = path
	var source: String = String(_info.get("source", ""))
	_version.visible = not source.is_empty() and not source.begins_with(":")
	_version.text = tr("at %s") % ShortHash.of(source) if _version.visible else ""
	_version.tooltip_text = String(_target.get("start_name", ""))
	var commits: int = int(_info.get("count", 0))
	_count.text = ListHeader.count_text(commits, "commit")
	var skipped: int = int(_info.get("skipped", 0))
	_count.tooltip_text = tr("%d skipped in blame") % skipped if skipped > 0 else ""
	_fit_file()


## Fits the details in their line: the file's name is cut only once the
## count is gone.
func _fit_file() -> void:
	if not is_node_ready():
		return
	fit_details(_file.get_parent() as HBoxContainer, _file, _count, int(_info.get("count", 0)) > 0,
			_list_area.size.x - _details.get_theme_stylebox(&"panel").get_minimum_size().x)


func _on_selection() -> void:
	var picked: PackedStringArray = _list.picked_ids()
	if picked.is_empty():
		return
	_picked = picked
	_show_change(false)


## Draws the selected row's change, or the newest and oldest selected rows
## compared; `keep` keeps the scroll of a change that already shows.
func _show_change(keep: bool) -> void:
	var change: Dictionary = {}
	var compared: bool = _picked.size() > 1
	if session != null and not _picked.is_empty():
		change = session.show_line_change(_view_id, _oid(_picked[0]), _oid(_picked[_picked.size() - 1]), compared)
	var rows: int = int(change.get("rows", 0))
	var same: bool = compared and int(change.get("additions", 0)) + int(change.get("deletions", 0)) == 0
	_code_empty.visible = rows > 0 and same
	if _code_empty.visible:
		_code_empty.show_compact(&"StatusSuccess", "No differences")
	_code.visible = rows > 0 and not same
	keep = keep and _shown == _picked
	_shown = _picked.duplicate()
	_code.show_lines(rows, int(change.get("last", 0)), keep)
	if not keep and rows > 0:
		var first: int = int(change.get("first", 0))
		_code.set_scroll_offset((first - LEAD_ROWS) * _code.row_height())


static func _oid(row: String) -> String:
	return "" if row == "working" else row


func _on_list_key(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_right", false, true) and _code.is_visible_in_tree():
		_code.grab_focus()
		_list.accept_event()


func _on_code_key(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_left", false, true) and _code.h_scroll() <= 0.0:
		_list.grab_focus()
		_code.accept_event()
