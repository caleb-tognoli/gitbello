class_name BottomPanel
extends VBoxContainer
## A panel under a view's diff with a tab per open content
## (`PanelContent`): a strip with the open tabs, then the current one's
## body, which shows its own details. Tabs open with `show_content` and close with
## their ×, a middle click, or Escape while the focus is in the panel, which
## gives it back (`return_focus`). The panel hides with its last tab; its
## `BottomSplit` holds its height.

const THEME_TYPE: StringName = &"BottomPanel"

## The tab of content `id` closed.
signal closed(id: StringName)
## The panel opened its first tab or closed its last.
signal open_changed()

## Gives the keyboard focus back to what the content was opened from.
var return_focus: Callable = Callable()
## Whether the view it belongs to is the one on screen: two views that share
## a diff (Changes and Shelves) have a panel each.
var active: bool = true:
	set(value):
		if value != active:
			active = value
			_update_visible()

var _strip: PanelContainer = PanelContainer.new()
var _tabs: TabBar = TabBar.new()
var _contents: Dictionary[StringName, PanelContent] = {}
## The open tabs' contents, left to right.
var _open: Array[StringName] = []
var _filling: bool = false


func _init() -> void:
	theme_type_variation = &"BottomPanel"
	hide()


func _ready() -> void:
	_strip.theme_type_variation = &"BottomPanelStrip"
	add_child(_strip)
	move_child(_strip, 0)
	_tabs.theme_type_variation = &"BottomPanelTabs"
	_tabs.focus_mode = Control.FOCUS_NONE
	_tabs.tab_close_display_policy = TabBar.CLOSE_BUTTON_SHOW_ALWAYS
	_tabs.size_flags_vertical = Control.SIZE_SHRINK_END
	_tabs.tab_selected.connect(func(index: int) -> void:
		if not _filling:
			_show_body(_open[index]))
	_tabs.tab_close_pressed.connect(func(index: int) -> void: close_content(_open[index]))
	_tabs.gui_input.connect(_on_tabs_input)
	_tabs.add_to_group(AutoScroll.OWN_MIDDLE_CLICK)
	_strip.add_child(_tabs)


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_fill_tabs(current())


## Adds `content`, without a tab until `show_content` opens one.
func add_content(content: PanelContent) -> void:
	_contents[content.id] = content
	content.hide()
	add_child(content)
	content.close_requested.connect(close_content.bind(content.id))


## The content added as `id`, or null.
func content_of(id: StringName) -> PanelContent:
	return _contents.get(id)


## Opens the tab of content `id` (or goes to it) and shows the panel; with
## `move_focus`, the keyboard goes into it.
func show_content(id: StringName, move_focus: bool) -> void:
	if not _contents.has(id):
		return
	if not _open.has(id):
		_open.append(id)
	_fill_tabs(id)
	_update_visible()
	if move_focus:
		_contents[id].focus_body()


## Closes the tab of content `id`; the panel goes with its last tab. A focus
## that was in it goes back where it came from.
func close_content(id: StringName) -> void:
	var at: int = _open.find(id)
	if at < 0:
		return
	var had_focus: bool = holds_focus()
	var shown: StringName = current()
	_open.remove_at(at)
	if shown == id:
		shown = _open[mini(at, _open.size() - 1)] if not _open.is_empty() else &""
	_fill_tabs(shown)
	_update_visible()
	closed.emit(id)
	if had_focus and return_focus.is_valid():
		return_focus.call()


## The content of the current tab, or "".
func current() -> StringName:
	return _open[_tabs.current_tab] if _tabs.current_tab >= 0 and _tabs.current_tab < _open.size() else &""


## The open tabs' contents, left to right.
func open_contents() -> Array[StringName]:
	return _open.duplicate()


func is_open() -> bool:
	return not _open.is_empty()


## Whether the keyboard focus is on something in the panel.
func holds_focus() -> bool:
	var focus: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	return focus != null and is_ancestor_of(focus)


## The tab strip, for tests.
func tab_bar() -> TabBar:
	return _tabs


## Escape in the panel closes the current tab. The focused control and any
## popup over it come first.
func _shortcut_input(event: InputEvent) -> void:
	if is_visible_in_tree() and event.is_action_pressed(&"ui_cancel", false, true) and holds_focus():
		get_viewport().set_input_as_handled()
		close_content(current())


func _on_tabs_input(event: InputEvent) -> void:
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button == null or button.button_index != MOUSE_BUTTON_MIDDLE:
		return
	var index: int = _tabs.get_tab_idx_at_point(button.position)
	if index < 0:
		return
	_tabs.accept_event()
	# On release, as the repository tabs do.
	if not button.pressed:
		close_content(_open[index])


func _fill_tabs(shown: StringName) -> void:
	_filling = true
	_tabs.clear_tabs()
	for id: StringName in _open:
		_tabs.add_tab(tr(_contents[id].title), AppTheme.icon(_contents[id].icon))
	_tabs.current_tab = _open.find(shown)
	_filling = false
	_show_body(shown)


func _show_body(shown: StringName) -> void:
	for id: StringName in _contents:
		_contents[id].visible = id == shown


func _update_visible() -> void:
	var on: bool = active and is_open()
	if on != visible:
		visible = on
		open_changed.emit()
