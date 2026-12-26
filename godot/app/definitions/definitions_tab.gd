class_name DefinitionsTab
extends PanelContent
## Definitions: where a name is defined, in a tab of the panel under a
## view's diff (docs/DEFINITIONS.md). The matches on the left
## (`DefinitionsList`, best first), the selected one's whole code on the
## right. It stays on its name until another is looked up. A name followed
## from the code here goes on top of the one shown: Back (`definition.back`),
## in the line above the matches, returns to that one's row and scroll. That
## line names what was looked up, the version searched when it is not the
## working copy, and how many definitions there are. Enter, a double-click
## and the row's menu (`Menus.definition_row`) open other views.

## Nothing was found and Find uses was asked for the name.
signal uses_requested(name_text: String)

const ID: StringName = &"definitions"
## Lines kept above a definition below a long comment.
const LEAD_ROWS: int = 3

var session: RepoSession = null:
	set = set_session

## The view whose panel this is in: names its lookups in the session.
var _view_id: String = ""
var _info: Dictionary = {"open": false}
## The definition whose code shows, and the name it was found for.
var _shown: Array = []
## The scrolls of the lookups Back returns to: `[list, code, code
## sideways]`, oldest first.
var _places: Array[PackedFloat32Array] = []
## The scrolls to go back to once the lookup before shows.
var _returning: PackedFloat32Array = PackedFloat32Array()

## The first pane, as narrow as the split makes it: the details, then the
## matches.
var _list_area: Control = Control.new()
var _details: PanelContainer = PanelContainer.new()
var _back: Button = Button.new()
var _name: Label = Label.new()
var _version: Label = Label.new()
var _count: Label = Label.new()
var _list: DefinitionsList = DefinitionsList.new()
var _loading: LoadingIndicator = LoadingIndicator.new()
var _empty: EmptyState = EmptyState.create_compact()
var _code_area: Control = Control.new()
var _code: DiffView = DiffView.new()
var _menu: ActionMenu = ActionMenu.new()


func _init(view_id: String = "") -> void:
	super()
	id = ID
	title = "Definitions"
	icon = &"Definition"
	_view_id = view_id
	_list_area.clip_contents = true
	_list_area.resized.connect(_fit_name)
	var column: VBoxContainer = VBoxContainer.new()
	column.theme_type_variation = &"PaneColumn"
	column.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_list_area.add_child(column)
	_details.theme_type_variation = ListHeader.THEME_TYPE
	column.add_child(_details)
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"ListHeaderRow"
	_details.add_child(line)
	_back.theme_type_variation = &"DetailsIconButton"
	_back.focus_mode = Control.FOCUS_NONE
	_back.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_back.pressed.connect(func() -> void: Actions.run_by_pointer(&"definition.back", _back))
	line.add_child(_back)
	for label: Label in [_name, _version, _count]:
		label.mouse_filter = Control.MOUSE_FILTER_PASS
		label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		line.add_child(label)
	_version.theme_type_variation = &"DimLabel"
	_count.theme_type_variation = &"DimLabel"
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_count.size_flags_horizontal = Control.SIZE_EXPAND | Control.SIZE_SHRINK_END
	_list.size_flags_vertical = Control.SIZE_EXPAND_FILL
	column.add_child(_list)


func _ready() -> void:
	add_child(_list_area)
	_details.custom_minimum_size.y = float(get_theme_constant(&"height", ListHeader.THEME_TYPE))
	_list_area.custom_minimum_size.x = float(get_theme_constant(&"min_list_width", BottomPanel.THEME_TYPE))
	_list.selection_changed.connect(_on_selection)
	_list.context_menu_requested.connect(func(_row: int, at: Vector2) -> void:
		_menu.open(Menus.definition_row(absolute_path()), _list.get_screen_position() + at))
	_list.gui_input.connect(_on_list_key)
	# Enter or a double-click opens it in Files, on the name.
	_list.row_activated.connect(func(_row: int) -> void: Actions.run_action(&"definition.open_in_files", _list))
	_list.add_child(_loading)
	_list.add_child(_empty)
	_code_area.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_code_area.clip_contents = true
	add_child(_code_area)
	_code.number_columns = 1
	_code.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_code.source = func(start: int, count: int, columns: Vector2i) -> Array:
		return session.definition_lines(_view_id, start, count, columns) if session != null else []
	_code.gui_input.connect(_on_code_key)
	_code.context_menu_requested.connect(func(_row: int, at: Vector2) -> void:
		_menu.open(Menus.definition_code(), _code.get_screen_position() + at))
	_code_area.add_child(_code)
	add_child(_menu, false, Node.INTERNAL_MODE_BACK)
	_empty.hide()
	_refresh()


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for control: Control in [_list_area, _code_area]:
			if is_instance_valid(control) and control.get_parent() == null:
				control.free()
	elif what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_refresh()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.definitions_changed.disconnect(_on_changed)
	session = value
	_places.clear()
	if session != null:
		session.definitions_changed.connect(_on_changed)


## The tab `diff` is the code of, or null.
static func of(diff: DiffView) -> DefinitionsTab:
	var at: Node = diff
	while at != null and not at is DefinitionsTab:
		at = at.get_parent()
	return at as DefinitionsTab


## Looks up the name of `target` (`WorktreeView.name_target`); one picked in
## the code here (`follow`) goes on top of the one shown.
func open_on(target: Dictionary) -> void:
	if session == null:
		return
	var follow: bool = bool(target.get("follow", false))
	var shown: bool = bool(_info["open"]) and not bool(_info["loading"])
	var place: PackedFloat32Array = PackedFloat32Array([_list.scroll_offset(), _code.scroll_offset(), _code.h_scroll()])
	_returning = PackedFloat32Array()
	if not session.find_definitions(_view_id, String(target["name"]), String(target["path"]), String(target["source"]),
			int(target["line"]), int(target["column"]), follow):
		return
	if not follow:
		_places.clear()
	elif shown:
		_places.append(place)
		# The oldest lookups are forgotten.
		var behind: int = int(session.definitions_info(_view_id)["behind"])
		_places = _places.slice(maxi(0, _places.size() - behind))
	_refresh()


## Shows the lookup before this one as it was left.
func go_back() -> void:
	if session != null and session.definitions_back(_view_id):
		_returning = _places.pop_back() if not _places.is_empty() else PackedFloat32Array()
		_refresh()


## Whether there is a lookup to go back to.
func can_go_back() -> bool:
	return int(_info.get("behind", 0)) > 0


## The tab closed: its lookups end.
func end() -> void:
	if session != null:
		session.close_definitions(_view_id)
	_places.clear()
	_refresh()


func focus_body() -> void:
	LateFocus.grab(_list, true)


## `RepoSession.definitions_info` as shown.
func info() -> Dictionary:
	return _info


## The selected definition, which the menu acts on, with the `source` it
## was found in; empty without one.
func menu_row() -> Dictionary:
	var row: Dictionary = _list.row(_list.cursor).duplicate()
	if not row.is_empty():
		row["source"] = _info["source"]
	return row


## The selected definition's file in the working copy, or "" without one.
func absolute_path() -> String:
	var row: Dictionary = menu_row()
	return session.toplevel().path_join(String(row["path"])) if session != null and not row.is_empty() else ""


func list() -> DefinitionsList:
	return _list


## The selected definition's code.
func code() -> DiffView:
	return _code


## Shown when nothing was found, for tests.
func empty_state() -> EmptyState:
	return _empty


## The rows' and the code's menu, for tests.
func menu() -> ActionMenu:
	return _menu


## The details' text, for tests: "open_it · at 1a2b3c4 · 2 definitions".
func header_text() -> String:
	var parts: PackedStringArray = PackedStringArray()
	for label: Label in [_name, _version, _count]:
		if label.visible and not label.text.is_empty():
			parts.append(label.text)
	return " · ".join(parts)


func _on_changed(view_id: String) -> void:
	if view_id == _view_id:
		_refresh()


func _refresh() -> void:
	if not is_node_ready():
		return
	_info = session.definitions_info(_view_id) if session != null else {"open": false}
	_code.unmarked_name = String(_info.get("name", ""))
	var open: bool = bool(_info["open"])
	var loading: bool = bool(_info.get("loading", false))
	var error: Dictionary = _info.get("error", {})
	var rows: Array[Dictionary] = []
	rows.assign(_info.get("rows", []))
	_list.show_rows(rows, int(_info.get("selected", 0)) if not rows.is_empty() else -1)
	if loading:
		_loading.show_loading(true)
	else:
		_loading.hide_loading()
	_empty.visible = open and not loading and rows.is_empty()
	if _empty.visible:
		if error.is_empty():
			_empty.show_compact(&"Definition", "No definition found", "Find uses",
					func() -> void: uses_requested.emit(String(_info["name"])), &"Search")
		else:
			_empty.show_compact(&"StatusError", String(error.get("stderr", error.get("message", ""))))
	_update_header()
	_show_code()
	if _returning.size() == 3 and not loading:
		_list.set_scroll_offset(_returning[0])
		_code.set_scroll_offset(_returning[1])
		var sideways: float = _returning[2]
		if sideways > 0.0:
			# Once its lines are drawn, and so measured.
			_code.draw.connect(func() -> void: _code.set_h_scroll.call_deferred(sideways), CONNECT_ONE_SHOT)
		_returning = PackedFloat32Array()


func _update_header() -> void:
	_back.icon = Actions.icon(&"definition.back")
	_back.tooltip_text = Actions.tooltip(&"definition.back")
	_back.visible = can_go_back()
	_name.text = String(_info.get("name", ""))
	_name.tooltip_text = _name.text
	var source: String = String(_info.get("source", ""))
	_version.visible = not source.is_empty()
	_version.text = tr("staged") if source.begins_with(":") else tr("at %s") % ShortHash.of(source)
	var found: int = (_info.get("rows", []) as Array).size()
	_count.text = ListHeader.count_text(found, "definition")
	if bool(_info.get("more", false)):
		_count.text = tr("First %d definitions") % found
	_fit_name()


func _fit_name() -> void:
	if is_node_ready():
		fit_details(_name.get_parent() as HBoxContainer, _name, _count, not (_info.get("rows", []) as Array).is_empty(),
				_list_area.size.x - _details.get_theme_stylebox(&"panel").get_minimum_size().x)


func _on_selection() -> void:
	if session != null and _list.cursor >= 0:
		# `definitions_changed` follows and draws its code.
		session.select_definition(_view_id, _list.cursor)


## Draws the selected definition's code from its first line, or from just
## above the definition when its comment is long.
func _show_code() -> void:
	var row: Dictionary = _list.row(int(_info.get("selected", 0)))
	# Hiding the code loses its focus: it stays while a name followed from it
	# loads, and hands it to the matches when there are none.
	var focused: bool = _code.has_focus()
	_code.visible = not row.is_empty() or bool(_info.get("loading", false))
	if focused and not _code.visible:
		_list.grab_focus(true)
	var shown: Array = [_info.get("name", ""), _info.get("source", ""), row.get("path", ""), row.get("line", 0),
		row.get("count", 0)]
	var keep: bool = shown == _shown
	_shown = shown
	var first: int = int(row.get("first", 1))
	_code.show_lines(int(row.get("count", 0)), first + int(row.get("count", 0)) - 1, keep)
	if not keep and not row.is_empty():
		var above: int = int(row["line"]) - first
		_code.set_scroll_offset((above - LEAD_ROWS) * _code.row_height()
				if (above + LEAD_ROWS) * _code.row_height() > _code.size.y else 0.0)


func _on_list_key(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_right", false, true) and _code.is_visible_in_tree():
		_code.grab_focus()
		_list.accept_event()


func _on_code_key(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_left", false, true) and _code.h_scroll() <= 0.0:
		_list.grab_focus()
		_code.accept_event()
