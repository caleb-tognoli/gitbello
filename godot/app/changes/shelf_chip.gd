class_name ShelfChip
extends PanelContainer
## One shelf in the Shelves band (UX.md Shelves view): its name (cut at the
## theme's `max_width`), an icon when it was made automatically and its
## short age. The name, branch, date, hash and file count are in its
## tooltip card. The band owns the keyboard focus and the selection; the
## chip reports clicks, edits its name in place (`edit_name`) and can be
## dragged onto another branch's row.

## `at` is on the screen.
signal clicked(button: MouseButton, at: Vector2, double: bool)
## Enter or leaving the field (`save` true), or Escape; `text` is stripped.
signal name_edited(text: String, save: bool)

const THEME_TYPE: StringName = &"ShelfChip"
const AUTO_ICON: StringName = &"Sparkle"

## A row of `RepoSession.shelves()`.
var shelf: Dictionary = {}
var selected: bool = false:
	set(value):
		selected = value
		_update_style()
## Drawn with the focus ring: selected while the band has the focus.
var focused: bool = false:
	set(value):
		focused = value
		queue_redraw()
## Unix seconds the age is counted to (tests set it).
var now: int = 0

var _hovered: bool = false
var _row: HBoxContainer = HBoxContainer.new()
var _name: Label = Label.new()
var _auto: TextureRect = TextureRect.new()
var _age: Label = Label.new()
var _edit: LineEdit = null
var _tooltip_content: VBoxContainer = null


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_row)
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_auto.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_auto.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_auto.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	for node: Control in [_name, _auto, _age]:
		node.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_row.add_child(node)
	mouse_entered.connect(func() -> void:
		_hovered = true
		_update_style())
	mouse_exited.connect(func() -> void:
		_hovered = false
		_update_style())
	_show()


func set_shelf(value: Dictionary) -> void:
	shelf = value
	if is_node_ready():
		_show()


func oid() -> String:
	return String(shelf.get("oid", ""))


## What the chip shows, for tests: `name`, `age` and `auto`.
func texts() -> Dictionary:
	return {"name": _name.text, "age": _age.text, "auto": _auto.visible}


## The tooltip card's lines, for tests.
func tooltip_lines() -> PackedStringArray:
	var lines: PackedStringArray = PackedStringArray()
	for entry: Array in _details():
		lines.append(String(entry[1]))
	return lines


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_TRANSLATION_CHANGED or what == NOTIFICATION_THEME_CHANGED:
		_show()


func _show() -> void:
	if shelf.is_empty():
		return
	_name.text = String(shelf["name"])
	var at: int = now if now > 0 else int(Time.get_unix_time_from_system())
	_age.text = RelativeDate.short(int(shelf["time"]), at)
	_age.theme_type_variation = &"ShelfChipAge"
	var side: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	_auto.texture = AppTheme.icon(AUTO_ICON)
	_auto.custom_minimum_size = Vector2(side, side)
	_auto.visible = bool(shelf.get("auto", false))
	_auto.self_modulate = get_theme_color(&"auto_color", THEME_TYPE)
	tooltip_text = "\n".join(tooltip_lines())
	_update_style()
	if is_instance_valid(_tooltip_content):
		_fill_tooltip(_tooltip_content)


## The tooltip's `[icon, text]` lines: name, branch, date, hash, files.
func _details() -> Array[Array]:
	var branch: String = String(shelf.get("branch", ""))
	var out: Array[Array] = [[&"", String(shelf.get("name", ""))],
		[&"GitBranch", branch if not branch.is_empty() else tr("No branch")],
		[&"Clock", RelativeDate.exact(int(shelf.get("time", 0)), RelativeDate.local_offset())],
		[&"GitCommit", ShortHash.of(oid())]]
	var files: int = int(shelf.get("files", -1))
	if files >= 0:
		out.append([&"FileList", tr("1 file") if files == 1 else tr("%d files") % files])
	if bool(shelf.get("auto", false)):
		out.append([AUTO_ICON, tr("Shelved automatically")])
	return out


func _make_custom_tooltip(_for_text: String) -> Control:
	if is_editing():
		return null
	_tooltip_content = VBoxContainer.new()
	_tooltip_content.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_tooltip_content.theme_type_variation = &"WorktreeTooltip"
	_fill_tooltip(_tooltip_content)
	return _tooltip_content


## The card: the name in bold, then a line with an icon per detail.
func _fill_tooltip(content: VBoxContainer) -> void:
	for child: Node in content.get_children():
		content.remove_child(child)
		child.queue_free()
	var details: Array[Array] = _details()
	var title: Label = _tooltip_label(String(details[0][1]), &"WorktreeTooltipTitle")
	content.add_child(title)
	for entry: Array in details.slice(1):
		var line: HBoxContainer = HBoxContainer.new()
		line.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var icon: TextureRect = TextureRect.new()
		icon.texture = AppTheme.icon(entry[0])
		icon.custom_minimum_size = Vector2.ONE * float(get_theme_constant(&"icon_size", &"WorktreeTooltip"))
		icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
		icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
		line.add_child(icon)
		line.add_child(_tooltip_label(String(entry[1]),
				&"WorktreeTooltipDim" if entry[0] == &"GitCommit" else &"TooltipLabel"))
		content.add_child(line)


func _tooltip_label(text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.text = text
	return label


# --- Renaming in place ----------------------------------------------------------

func is_editing() -> bool:
	return _edit != null


## The field while renaming, else null (tests).
func name_field() -> LineEdit:
	return _edit


## Swaps the name for a field holding it, all selected.
func edit_name() -> void:
	if _edit != null:
		return
	_edit = LineEdit.new()
	_edit.theme_type_variation = &"ShelfChipNameEdit"
	_edit.text = _name.text
	_edit.expand_to_text_length = true
	_edit.custom_minimum_size.x = _name.size.x
	_edit.select_all_on_focus = true
	_name.hide()
	_row.add_child(_edit)
	_row.move_child(_edit, 0)
	_edit.text_submitted.connect(func(_text: String) -> void: _finish(true))
	_edit.focus_exited.connect(func() -> void: _finish(true))
	_edit.gui_input.connect(func(event: InputEvent) -> void:
		if event.is_action_pressed("ui_cancel"):
			_edit.accept_event()
			_finish(false))
	_edit.grab_focus()
	_edit.select_all()


## Ends renaming: `save` reports the text to keep (the band ignores an empty
## or unchanged one).
func _finish(save: bool) -> void:
	if _edit == null:
		return
	var text: String = _edit.text.strip_edges()
	var field: LineEdit = _edit
	_edit = null
	_row.remove_child(field)
	field.queue_free()
	_name.show()
	name_edited.emit(text, save)


# --- Dragging -------------------------------------------------------------------

## Drag data for moving the shelf to another branch's row (see
## `ShelfBand.can_drop_on`): `{kind: "shelf", shelf}`. A copy of the chip
## follows the pointer.
func _get_drag_data(_at: Vector2) -> Variant:
	if is_editing() or shelf.is_empty():
		return null
	var preview: PanelContainer = PanelContainer.new()
	preview.mouse_filter = Control.MOUSE_FILTER_IGNORE
	preview.theme_type_variation = &"ShelfChipSelected"
	var label: Label = Label.new()
	label.theme_type_variation = &"ShelfChipNameSelected"
	label.text = _name.text
	preview.add_child(label)
	set_drag_preview(preview)
	return {"kind": "shelf", "shelf": shelf}


# --- Look and input -------------------------------------------------------------

func _update_style() -> void:
	if selected:
		theme_type_variation = &"ShelfChipSelected"
	elif _hovered:
		theme_type_variation = &"ShelfChipHover"
	else:
		theme_type_variation = THEME_TYPE
	_row.add_theme_constant_override(&"separation", get_theme_constant(&"separation", THEME_TYPE))
	_name.theme_type_variation = &"ShelfChipNameSelected" if selected or _hovered else &"ShelfChipName"
	var widest: float = float(get_theme_constant(&"max_width", THEME_TYPE))
	var natural: float = _name.get_theme_font(&"font").get_string_size(_name.text, HORIZONTAL_ALIGNMENT_LEFT, -1.0,
			_name.get_theme_font_size(&"font_size")).x
	_name.custom_minimum_size.x = ceilf(minf(natural, widest))


func _draw() -> void:
	if focused and selected:
		draw_style_box(get_theme_stylebox(&"focus", THEME_TYPE), Rect2(Vector2.ZERO, size))


func _gui_input(event: InputEvent) -> void:
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click == null or not click.pressed or is_editing():
		return
	if click.button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_RIGHT]:
		accept_event()
		clicked.emit(click.button_index, get_screen_position() + click.position, click.double_click)

