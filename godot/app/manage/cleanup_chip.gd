class_name CleanupChip
extends PanelContainer
## A part of a Clean up row (`CleanupLine`): a branch, a worktree's folder, a
## remote branch or a shelf, named in full with what is worth knowing beside
## it (its size, its files, `3 changed`). A click turns it on (it will be
## deleted: filled) or off (it stays: muted in a dashed outline).

signal pressed

const THEME_TYPE: StringName = &"CleanupChip"
const ICONS: Dictionary[String, StringName] = {
	"branch": &"GitBranch",
	"folder": &"GitWorktree",
	"remote": &"GitRemote",
	"shelf": &"GitShelf",
}

## Whether the part goes.
var on: bool = false:
	set(value):
		on = value
		_update()
## The keyboard is on this chip.
var marked: bool = false:
	set(value):
		marked = value
		queue_redraw()

var _hovered: bool = false
var _row: HBoxContainer = HBoxContainer.new()
var _icon: TextureRect = TextureRect.new()
var _name: Label = Label.new()
## The size of a folder or the files of a shelf, muted.
var _note: Label = Label.new()
## What makes the part worth a look, amber.
var _warning: Label = Label.new()


func _init() -> void:
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_row.theme_type_variation = &"CleanupChipRow"
	_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_row)
	_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_name.theme_type_variation = &"CleanupChipName"
	_note.theme_type_variation = &"CleanupChipNote"
	_warning.theme_type_variation = &"CleanupChipWarning"
	var parts: Array[Control] = [_icon, _name, _note, _warning]
	for part: Control in parts:
		part.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_row.add_child(part)
	mouse_entered.connect(func() -> void:
		_hovered = true
		_update())
	mouse_exited.connect(func() -> void:
		_hovered = false
		_update())


func _ready() -> void:
	var side: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	_icon.custom_minimum_size = Vector2(side, side)
	_update()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_update()


## Shows a part of kind `kind` (see `ICONS`).
func setup(kind: String, shown_name: String, note: String, warning: String, tooltip: String) -> void:
	_icon.texture = AppTheme.icon(ICONS[kind])
	_name.text = shown_name
	_warning.text = warning
	_warning.visible = not warning.is_empty()
	tooltip_text = tooltip
	set_note(note)


## The muted text after the name ("" for none).
func set_note(note: String) -> void:
	_note.text = note
	_note.visible = not note.is_empty()


## Cuts the name with "…" when the chip is wider than `width` (a line of its
## own is not enough); the tooltip has all of it.
func fit(width: float) -> void:
	_name.text_overrun_behavior = TextServer.OVERRUN_NO_TRIMMING
	_name.custom_minimum_size.x = 0.0
	var over: float = get_combined_minimum_size().x - width
	if width > 0.0 and over > 0.0:
		var full: float = _name.get_combined_minimum_size().x
		_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		_name.custom_minimum_size.x = maxf(0.0, floorf(full - over))


## `[x] name · note · warning`, for tests and the visual script.
func text() -> String:
	var out: PackedStringArray = PackedStringArray([_name.text])
	for label: Label in [_note, _warning]:
		if label.visible:
			out.append(label.text)
	return ("[x] " if on else "[ ] ") + " · ".join(out)


func _update() -> void:
	if not is_inside_tree():
		return
	if on:
		theme_type_variation = &"CleanupChipOnHover" if _hovered else &"CleanupChipOn"
	else:
		theme_type_variation = &"CleanupChipOffHover" if _hovered else &"CleanupChipOff"
	_row.modulate.a = 1.0 if on else float(get_theme_constant(&"off_percent", THEME_TYPE)) / 100.0
	queue_redraw()


func _draw() -> void:
	var box: Rect2 = Rect2(Vector2.ZERO, size).grow(-0.5)
	if not on:
		var color: Color = get_theme_color(&"outline_color", THEME_TYPE)
		var dash: float = float(get_theme_constant(&"dash", THEME_TYPE))
		var corners: PackedVector2Array = PackedVector2Array([box.position, Vector2(box.end.x, box.position.y),
			box.end, Vector2(box.position.x, box.end.y), box.position])
		for i: int in 4:
			draw_dashed_line(corners[i], corners[i + 1], color, 1.0, dash, true, true)
	if marked:
		draw_style_box(get_theme_stylebox(&"focus", THEME_TYPE), Rect2(Vector2.ZERO, size))


func _gui_input(event: InputEvent) -> void:
	# Space, where the chips take the focus themselves (Land).
	if has_focus() and event.is_action_pressed(&"ui_select"):
		accept_event()
		pressed.emit()
		return
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
		accept_event()
		pressed.emit()
