class_name FilterCompletionList
extends PanelContainer
## What completes the word typed in History's or Search's field, in a list
## under it: qualifier keys (`author:`), their values (people, branches and
## tags, dates) and tracked paths, each with its icon
## (`RepoSession.history_filter_completions`, `search_filter_completions`). It never takes the focus:
## the field passes it Up, Down, Tab and Escape (`handle_key`), and a click
## on a row picks it. One row is current (the first when it opens). Enter
## is left to the field.

## The row of `completion` (`{token, key, value, detail}`, and optionally
## `text` and `icon` shown in place of the key's) was picked (Tab or a
## click).
signal picked(completion: Dictionary)

var _rows_data: Array[Dictionary] = []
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
func show_for(field: Control, found: Array[Dictionary]) -> void:
	_rows_data = found
	_current = 0
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	if found.is_empty():
		hide()
		return
	for entry: Dictionary in found:
		var row: Button = Button.new()
		row.theme_type_variation = &"WorktreeListRow"
		row.toggle_mode = true
		row.focus_mode = Control.FOCUS_NONE
		row.alignment = HORIZONTAL_ALIGNMENT_LEFT
		row.text = String(entry["text"]) if entry.has("text") else row_text(entry)
		var detail: String = String(entry.get("detail", ""))
		row.tooltip_text = detail
		row.icon = AppTheme.icon(StringName(entry["icon"])) if entry.has("icon") \
				else AppTheme.icon(FilterChips.icon_for(String(entry["key"]), String(entry["value"]),
						String(entry.get("kind", ""))))
		row.pressed.connect(func() -> void: picked.emit(entry))
		_rows.add_child(row)
	_highlight()
	global_position = field.get_global_rect().position + Vector2(0.0, field.size.y)
	reset_size()
	size.x = maxf(size.x, field.size.x)
	show()


## A row's text: a key as `author:`, a path as itself (a left-out one after
## "not"), a value with its key muted before it is left to the chip; here
## `Max Rossi`, `This week`.
static func row_text(entry: Dictionary) -> String:
	var key: String = String(entry["key"])
	var value: String = String(entry["value"])
	if value.is_empty():
		return String(entry["token"])
	if key == "-path":
		return "%s %s" % [FilterChips.key_text(key), value]
	return FilterChips.value_text(key, value)


## The rows listed.
func rows() -> Array[Dictionary]:
	return _rows_data


## The tokens listed (`author:`, `author:Max`, `path:src/`), for tests.
func tokens() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for entry: Dictionary in _rows_data:
		out.append(String(entry["token"]))
	return out


## The current row, or `{}`.
func current() -> Dictionary:
	return _rows_data[_current] if visible and _current < _rows_data.size() else {}


## Handles a key pressed in the field: Up and Down move the current row, Tab
## picks it, Escape closes the list. Returns true when handled.
func handle_key(key: InputEventKey) -> bool:
	if not visible or _rows_data.is_empty():
		return false
	match key.keycode:
		KEY_DOWN:
			_current = (_current + 1) % _rows_data.size()
			_highlight()
		KEY_UP:
			_current = (_current + _rows_data.size() - 1) % _rows_data.size()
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
