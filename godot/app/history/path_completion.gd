class_name PathCompletion
extends PanelContainer
## The tracked paths that complete what is typed in History's field, in a
## list under it (folders and files with their icons). It never takes the focus:
## the field passes it Up, Down, Tab and Escape (`handle_key`), and a click
## on a row picks it. One row is current (the first when it opens). Enter is
## left to the field, where it steps through the matches.

## `path` was picked (Tab or a click).
signal picked(path: String)

var _paths: PackedStringArray = PackedStringArray()
var _current: int = 0
var _rows: VBoxContainer = VBoxContainer.new()


func _ready() -> void:
	top_level = true
	z_index = 10
	theme_type_variation = &"WorktreeListPanel"
	_rows.theme_type_variation = &"WorktreeListRows"
	add_child(_rows)
	hide()


## Lists `found` under `field` (hidden when there are none).
func show_for(field: Control, found: PackedStringArray) -> void:
	_paths = found
	_current = 0
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	if found.is_empty():
		hide()
		return
	for i: int in found.size():
		var row: Button = Button.new()
		row.theme_type_variation = &"WorktreeListRow"
		row.toggle_mode = true
		row.focus_mode = Control.FOCUS_NONE
		row.alignment = HORIZONTAL_ALIGNMENT_LEFT
		row.text = found[i]
		row.icon = AppTheme.icon(&"Folder" if found[i].ends_with("/") else &"TextFile")
		row.pressed.connect(func() -> void: picked.emit(found[i]))
		_rows.add_child(row)
	_highlight()
	global_position = field.get_global_rect().position + Vector2(0.0, field.size.y)
	reset_size()
	size.x = maxf(size.x, field.size.x)
	show()


## The paths listed.
func paths() -> PackedStringArray:
	return _paths


## The current row's path, or "".
func current() -> String:
	return _paths[_current] if visible and _current < _paths.size() else ""


## Handles a key pressed in the field: Up and Down move the current row, Tab
## picks it, Escape closes the list. Returns true when handled.
func handle_key(key: InputEventKey) -> bool:
	if not visible or _paths.is_empty():
		return false
	match key.keycode:
		KEY_DOWN:
			_current = (_current + 1) % _paths.size()
			_highlight()
		KEY_UP:
			_current = (_current + _paths.size() - 1) % _paths.size()
			_highlight()
		KEY_TAB:
			picked.emit(current())
		KEY_ESCAPE:
			hide()
		_:
			return false
	return true


func _highlight() -> void:
	for i: int in _rows.get_child_count():
		(_rows.get_child(i) as Button).set_pressed_no_signal(i == _current)
