class_name ManageWindow
extends AcceptDialog
## The shell of a manage window (Repository → Tags…, Remotes…), in the
## Operation log's frame (`ManageDialog`): a filter field (with an options
## popover a window may add), a dim hint line with a button, the rows
## (`ManageList`) and a compact empty state in their place when there are none.
## A window's buttons (New, Push ②, …) sit after the filter on its row; there
## is no button row at the bottom: Escape or the title bar's × closes it.
##
## Down in the filter moves into the rows; Enter in the filter or on a row,
## or a double-click, activates the selected row (`_activate`); Delete on a
## row asks to delete it (`_delete`); right-click, the menu key or the row's
## ⋯ opens its menu (`_menu`). The window keeps the filter and the selection
## while its rows are rebuilt.

const THEME_TYPE: StringName = &"ManageDialog"
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
const EMPTY_STATE: PackedScene = preload("res://ui/empty_state/empty_state.tscn")

var _filter: FilterField = FILTER_FIELD.instantiate() as FilterField
## The filter and the window's buttons.
var _toolbar: HBoxContainer = HBoxContainer.new()
var _hint_row: HBoxContainer = HBoxContainer.new()
var _hint: Label = Label.new()
var _hint_button: Button = Button.new()
var _list: ManageList = ManageList.new()
var _empty: EmptyState = null
## Toolbar buttons by id.
var _tools: Dictionary[String, Button] = {}


func _ready() -> void:
	# No button row: Escape or the title bar's × closes the window (a hidden
	# row alone still keeps its height, so its button hides too).
	get_ok_button().hide()
	get_ok_button().get_parent().hide()
	# Not exclusive: RepoOps' forms and questions open over it, and the main
	# window stays usable (`OwnedWindow` keeps this one above it).
	exclusive = false
	var box: VBoxContainer = VBoxContainer.new()
	add_child(box)
	_filter.placeholder = "Filter"
	_filter.changed.connect(_rebuild)
	_filter.submitted.connect(func(_backwards: bool) -> void: _activate_selected())
	_filter.done.connect(func() -> void:
		if _list.row_count() > 0:
			if _list.selected_rows().is_empty():
				_list.select_only(0)
			_list.grab_focus())
	_filter.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_toolbar.add_child(_filter)
	box.add_child(_toolbar)
	_hint.theme_type_variation = &"DimLabel"
	_hint.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_hint_row.add_child(_hint)
	_hint_button.flat = true
	_hint_row.add_child(_hint_button)
	_hint_row.hide()
	box.add_child(_hint_row)
	_list.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_list.row_activated.connect(func(_row: int) -> void: _activate_selected())
	_list.context_menu_requested.connect(func(row: int, at: Vector2) -> void:
		_menu(row, _list.get_screen_position() + at))
	_list.more_requested.connect(_menu)
	_list.delete_requested.connect(_delete)
	_list.tooltip_for = _tooltip
	box.add_child(_list)
	_empty = EMPTY_STATE.instantiate() as EmptyState
	_empty.compact = true
	_empty.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_empty.hide()
	box.add_child(_empty)


## Adds toolbar button `id` after the filter (and the buttons added before
## it), labelled `text` (a key) with `icon` and the tooltip `tooltip` (a key).
func add_tool(id: String, text: String, icon: Texture2D, tooltip: String = "") -> Button:
	var button: Button = Button.new()
	button.text = tr(text)
	button.icon = icon
	button.tooltip_text = tr(tooltip)
	button.set_meta(&"text_key", text)
	button.set_meta(&"tooltip_key", tooltip)
	button.pressed.connect(func() -> void: _tool_pressed(id))
	_toolbar.add_child(button)
	_tools[id] = button
	return button


## Toolbar button `id` (for tests and the visual script).
func tool_button(id: String) -> Button:
	return _tools.get(id, null)


## The filter field (for tests and the visual script).
func filter_field() -> FilterField:
	return _filter


## The rows (for tests and the visual script).
func list() -> ManageList:
	return _list


## The rows as text (`ManageList.texts`), for tests.
func rows() -> PackedStringArray:
	return _list.texts()


## The hint line's text, "" while hidden (for tests).
func hint_text() -> String:
	return _hint.text if _hint_row.visible else ""


## The hint line's button (for tests and the visual script).
func hint_button() -> Button:
	return _hint_button


## The empty state (for tests and the visual script).
func empty_state() -> EmptyState:
	return _empty


## Shows the dim hint `text` with a button `button_text` running `pressed`;
## "" hides it.
func set_hint(text: String, button_text: String = "", pressed: Callable = Callable(),
		icon: Texture2D = null) -> void:
	_hint_row.visible = not text.is_empty()
	_hint.text = text
	for connection: Dictionary in _hint_button.pressed.get_connections():
		_hint_button.pressed.disconnect(connection["callable"])
	_hint_button.visible = not button_text.is_empty() and pressed.is_valid()
	_hint_button.text = button_text
	_hint_button.icon = icon
	if pressed.is_valid():
		_hint_button.pressed.connect(pressed)


## Shows `items` (`ManageList` rows), keeping the selection; with none, the
## empty state (`_show_empty`, or "No matches" when the filter hides them).
func show_rows(items: Array[Dictionary], filtered_out: bool) -> void:
	var keep: String = _list.selected_key()
	_list.set_rows(items, keep)
	var none: bool = items.is_empty()
	_list.visible = not none
	_empty.visible = none
	if none:
		if filtered_out:
			_empty.show_no_match(func() -> void:
				_filter.clear_filters()
				_filter.set_text("")
				_rebuild())
		else:
			_show_empty(_empty)


## Sizes and shows the window, the filter focused.
func popup_window() -> void:
	var type: StringName = _size_type()
	popup_centered(Vector2i(get_theme_constant(&"width", type), get_theme_constant(&"height", type)))
	OwnedWindow.keep_above(self)
	_filter.focus_text()


func _activate_selected() -> void:
	var picked: PackedInt32Array = _list.selected_rows()
	if picked.is_empty() and _list.row_count() > 0:
		_list.select_only(0)
		picked = _list.selected_rows()
	if not picked.is_empty():
		_activate(picked[0])


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		for id: String in _tools:
			_tools[id].text = tr(String(_tools[id].get_meta(&"text_key")))
			_tools[id].tooltip_text = tr(String(_tools[id].get_meta(&"tooltip_key")))
		_rebuild()


# --- What a window fills in ---------------------------------------------------

## The theme type whose `width` and `height` the window opens at.
func _size_type() -> StringName:
	return THEME_TYPE


## Builds the rows from the window's data and calls `show_rows`.
func _rebuild() -> void:
	pass


## Fills the empty state when there are no rows at all.
func _show_empty(_state: EmptyState) -> void:
	pass


## Row `row`'s tooltip (lines: the first is its title).
func _tooltip(_row: int) -> String:
	return ""


## Enter or a double-click on row `row`.
func _activate(_row: int) -> void:
	pass


## Delete on row `row`.
func _delete(_row: int) -> void:
	pass


## Row `row`'s menu at screen position `at`.
func _menu(_row: int, _at: Vector2) -> void:
	pass


## Toolbar button `id` was pressed.
func _tool_pressed(_id: String) -> void:
	pass
