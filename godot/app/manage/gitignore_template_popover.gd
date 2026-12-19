class_name GitignoreTemplatePopover
extends PopupPanel
## The bundled `.gitignore` templates to pick from (docs/IGNORE_RULES.md §2,
## UX.md Home): a filter over them, in sections: Suggested (the templates the
## folder's files point to, then this system's), Languages and tools, and
## Editors and systems. A template the target file already has whole is
## greyed. With `none`, a "No .gitignore" row comes first (Create). Enter or a
## click chooses.

signal chosen(template: String)

const THEME_TYPE: StringName = &"BranchPopover"
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
const NONE_ROW: String = "No .gitignore"

var _filter: FilterField = FILTER_FIELD.instantiate() as FilterField
var _tree: Tree = Tree.new()
var _empty: Label = Label.new()
## `Core.gitignore_templates()`, read once.
var _templates: Array[Dictionary] = []
var _suggested: PackedStringArray = PackedStringArray()
## `name -> bool`: the target already has every rule of the template.
var _complete: Callable = Callable()
var _none: bool = false
var _current: String = ""
var _scale: float = 1.0
var _width: float = 0.0


func _ready() -> void:
	var box: VBoxContainer = VBoxContainer.new()
	add_child(box)
	_filter.placeholder = tr("Language, tool or editor")
	_filter.changed.connect(_rebuild)
	_filter.submitted.connect(func(_backwards: bool) -> void: _choose(_tree.get_selected()))
	_filter.done.connect(func() -> void:
		_tree.grab_focus()
		_select_first())
	box.add_child(_filter)
	_tree.hide_root = true
	_tree.hide_folding = true
	_tree.select_mode = Tree.SELECT_ROW
	_tree.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_tree.item_activated.connect(func() -> void: _choose(_tree.get_selected()))
	_tree.gui_input.connect(_on_tree_input)
	box.add_child(_tree)
	_empty.theme_type_variation = &"DimLabel"
	_empty.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_empty.hide()
	box.add_child(_empty)


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_filter.placeholder = tr("Language, tool or editor")
		if visible:
			_rebuild()


## Opens under `anchor` with an empty filter, on `current` (a template's
## name, "" for none). `suggested` comes first; `complete(name)` greys the
## templates the target has whole; `none` adds "No .gitignore".
func open_below(anchor: Control, suggested: PackedStringArray, current: String = "", none: bool = false,
		complete: Callable = Callable()) -> void:
	if _templates.is_empty():
		_templates.assign(Core.gitignore_templates())
	_suggested = suggested
	_current = current
	_none = none
	_complete = complete
	_filter.set_text("")
	_rebuild()
	_scale = anchor.get_window().content_scale_factor
	var at: Vector2 = anchor.get_screen_transform() * Vector2(0.0, anchor.size.y)
	_width = maxf(anchor.size.x, float(get_theme_constant(&"width", THEME_TYPE)))
	popup(Rect2i(Vector2i(at), Vector2i(Vector2(_width, 0.0) * _scale)))
	_fit()
	_show_selection()
	_filter.focus_text()


func set_filter(text: String) -> void:
	_filter.set_text(text)


## The rows' texts in order, sections included; a greyed row ends with " ·"
## (for tests).
func row_labels() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var root: TreeItem = _tree.get_root()
	if root != null:
		for item: TreeItem in root.get_children():
			var greyed: bool = item.has_meta(&"complete")
			out.append(item.get_text(0) + (" ·" if greyed else ""))
	return out


## Chooses the row reading `text`, as a click would (for tests).
func choose(text: String) -> bool:
	for item: TreeItem in _tree.get_root().get_children():
		if item.get_text(0) == text and item.get_metadata(0) is String:
			_choose(item)
			return true
	return false


## The sections, as `[title, [{name, global}]]`, filtered by `query` (any
## part of the name, case ignored): Suggested in `suggested`'s order, then
## the rest by kind, each as listed.
static func sections(templates: Array[Dictionary], suggested: PackedStringArray, query: String) -> Array:
	var needle: String = query.strip_edges().to_lower()
	var by_name: Dictionary[String, Dictionary] = {}
	for template: Dictionary in templates:
		by_name[String(template["name"])] = template
	var picks: Array[Dictionary] = []
	for template_name: String in suggested:
		if by_name.has(template_name) and (needle.is_empty() or template_name.to_lower().contains(needle)):
			picks.append(by_name[template_name])
	var projects: Array[Dictionary] = []
	var tools: Array[Dictionary] = []
	for template: Dictionary in templates:
		var template_name: String = String(template["name"])
		if template_name in suggested or not (needle.is_empty() or template_name.to_lower().contains(needle)):
			continue
		(tools if bool(template["global"]) else projects).append(template)
	var out: Array = []
	for section: Array in [["Suggested", picks], ["Languages and tools", projects], ["Editors and systems", tools]]:
		if not (section[1] as Array).is_empty():
			out.append(section)
	return out


func _rebuild() -> void:
	_tree.clear()
	var root: TreeItem = _tree.create_item()
	var query: String = _filter.text()
	if _none and query.strip_edges().is_empty():
		var none_item: TreeItem = _tree.create_item(root)
		none_item.set_text(0, tr(NONE_ROW))
		none_item.set_metadata(0, "")
	var dim: Color = get_theme_color(&"section_color", THEME_TYPE)
	for section: Array in sections(_templates, _suggested, query):
		var header: TreeItem = _tree.create_item(root)
		header.set_text(0, tr(String(section[0])))
		header.set_selectable(0, false)
		header.set_custom_color(0, dim)
		for template: Dictionary in section[1]:
			var item: TreeItem = _tree.create_item(root)
			var template_name: String = String(template["name"])
			item.set_text(0, template_name)
			item.set_icon(0, AppTheme.icon(&"Tools" if bool(template["global"]) else &"FileList"))
			if _complete.is_valid() and bool(_complete.call(template_name)):
				item.set_selectable(0, false)
				item.set_custom_color(0, dim)
				item.set_icon_modulate(0, dim)
				item.set_tooltip_text(0, tr("The file has every rule of this template."))
				item.set_meta(&"complete", true)
			else:
				item.set_metadata(0, template_name)
	var any: bool = root.get_child_count() > 0
	_tree.visible = any
	_empty.visible = not any
	_empty.text = tr("No template matches")
	if query.strip_edges().is_empty():
		_select_named(_current)
	else:
		_select_first()
	_fit()
	_show_selection()


## Sizes the list to its rows, up to the theme's `height`.
func _fit() -> void:
	if not visible:
		return
	var root: TreeItem = _tree.get_root()
	var last: TreeItem = root.get_child(root.get_child_count() - 1) if root != null and root.get_child_count() > 0 else null
	_tree.custom_minimum_size.y = 0.0
	var rows: float = 0.0
	if last != null:
		var panel: StyleBox = _tree.get_theme_stylebox(&"panel")
		# Item rects are relative to the scroll.
		rows = _tree.get_item_area_rect(last).end.y + _tree.get_scroll().y \
				+ panel.get_margin(SIDE_TOP) + panel.get_margin(SIDE_BOTTOM)
	var chrome: float = get_contents_minimum_size().y - _tree.get_combined_minimum_size().y * float(_tree.visible)
	var tree_height: float = minf(rows, get_theme_constant(&"height", THEME_TYPE) - chrome)
	_tree.custom_minimum_size.y = tree_height
	size = Vector2i(Vector2(_width, chrome + tree_height) * _scale)


func _select_named(template_name: String) -> void:
	for item: TreeItem in _tree.get_root().get_children():
		if item.get_metadata(0) is String and String(item.get_metadata(0)) == template_name:
			item.select(0)
			return
	_select_first()


func _select_first() -> void:
	for item: TreeItem in _tree.get_root().get_children():
		if item.get_metadata(0) is String:
			item.select(0)
			return
	_tree.deselect_all()


# Scrolls to the selected row; the first one scrolls to the top, so its
# section's header shows too.
func _show_selection() -> void:
	var root: TreeItem = _tree.get_root()
	var selected: TreeItem = _tree.get_selected()
	if root == null or root.get_first_child() == null:
		return
	for item: TreeItem in root.get_children():
		if item.get_metadata(0) is String:
			if item == selected or selected == null:
				_tree.scroll_to_item(root.get_first_child())
			else:
				_tree.scroll_to_item(selected)
			return


func _choose(item: TreeItem) -> void:
	if item == null or not item.get_metadata(0) is String:
		return
	hide()
	chosen.emit(String(item.get_metadata(0)))


## A click chooses its row once released over it; Up on the first row goes
## back to the filter.
func _on_tree_input(event: InputEvent) -> void:
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button != null and button.button_index == MOUSE_BUTTON_LEFT:
		var at: TreeItem = _tree.get_item_at_position(button.position)
		if at != null and not at.get_metadata(0) is String:
			_tree.accept_event()
		elif at != null and not button.pressed and at == _tree.get_selected():
			_choose(at)
		return
	if event.is_action_pressed("ui_up", false, true):
		var first: TreeItem = null
		for item: TreeItem in _tree.get_root().get_children():
			if item.get_metadata(0) is String:
				first = item
				break
		if first != null and first == _tree.get_selected():
			_filter.focus_text()
			_tree.accept_event()
