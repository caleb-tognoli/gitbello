class_name PathChips
extends HBoxContainer
## History's paths in its search field: one chip naming the path, or with two
## or more one counted chip ("3 paths") whose popover lists them. A click on
## the single chip, or on a path's row in the popover, removes that path.
## Chips are `ToggleChip`s with the close icon on the right.

## The paths changed through a chip.
signal paths_changed(paths: PackedStringArray)

## Paths longer than this show their end only (the tooltip has all of it).
const MAX_CHARS: int = 40

var _paths: PackedStringArray = PackedStringArray()
var _chip: Button = Button.new()
var _popover: PopupPanel = PopupPanel.new()
var _rows: VBoxContainer = VBoxContainer.new()


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_PASS
	_chip.theme_type_variation = &"ToggleChip"
	_chip.focus_mode = Control.FOCUS_NONE
	_chip.icon_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_chip.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_chip.pressed.connect(_on_chip)
	add_child(_chip)
	_popover.theme_type_variation = &"WorktreeListPanel"
	_rows.theme_type_variation = &"WorktreeListRows"
	_popover.add_child(_rows)
	add_child(_popover)
	_update()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_update()


func paths() -> PackedStringArray:
	return _paths.duplicate()


## Shows `value` (no signal).
func set_paths(value: PackedStringArray) -> void:
	_paths = value.duplicate()
	if _paths.size() < 2:
		_popover.hide()
	_update()
	if _popover.visible:
		_fill()


## Removes the last path (Backspace in an empty field); false without one.
func remove_last() -> bool:
	if _paths.is_empty():
		return false
	_remove(_paths[_paths.size() - 1])
	return true


## The chip, for tests.
func chip() -> Button:
	return _chip


## The popover listing the paths, for tests.
func popover() -> PopupPanel:
	return _popover


## The popover's rows, one per path, for tests.
func rows() -> Array[Button]:
	var out: Array[Button] = []
	for child: Node in _rows.get_children():
		out.append(child as Button)
	return out


func _update() -> void:
	visible = not _paths.is_empty()
	if _paths.is_empty():
		return
	var single: bool = _paths.size() == 1
	_chip.icon = AppTheme.tintable_icon(&"Close" if single else &"Folder")
	_chip.icon_alignment = HORIZONTAL_ALIGNMENT_RIGHT if single else HORIZONTAL_ALIGNMENT_LEFT
	_chip.text = PathChips.short(_paths[0]) if single else tr("%d paths") % _paths.size()
	_chip.tooltip_text = tr("Remove %s") % _paths[0] if single else "\n".join(_paths)


## `path` cut to its last `MAX_CHARS` characters.
static func short(path: String) -> String:
	return path if path.length() <= MAX_CHARS else "…" + path.right(MAX_CHARS - 1)


func _on_chip() -> void:
	if _paths.size() == 1:
		_remove(_paths[0])
		return
	_fill()
	var at: Vector2 = _chip.get_screen_transform() * Vector2(0.0, _chip.size.y)
	_popover.popup(Rect2i(Vector2i(at), Vector2i.ZERO))
	_popover.reset_size()
	_popover.size = Vector2i(Vector2(_popover.size) * get_window().content_scale_factor)


func _fill() -> void:
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	for path: String in _paths:
		var row: Button = Button.new()
		row.theme_type_variation = &"WorktreeListRow"
		row.text = path
		row.icon = AppTheme.icon(&"Close")
		row.icon_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		row.alignment = HORIZONTAL_ALIGNMENT_LEFT
		row.tooltip_text = tr("Remove %s") % path
		row.pressed.connect(_remove.bind(path))
		_rows.add_child(row)


func _remove(path: String) -> void:
	var index: int = _paths.find(path)
	if index < 0:
		return
	_paths.remove_at(index)
	if _paths.size() < 2:
		_popover.hide()
	elif _popover.visible:
		_fill()
		_popover.reset_size()
	_update()
	paths_changed.emit(_paths.duplicate())
