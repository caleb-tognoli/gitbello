class_name PatternChips
extends HFlowContainer
## `.gitignore`-style patterns as chips with ×, then a + the size of a chip
## that opens a field for the next one: Enter adds it and keeps the field
## open for another, Escape or leaving the field closes it. Folded files'
## groups (docs/FOLDED_FILES.md) and Settings → Diff's count lists
## (docs/DIFF_VIEW.md) show their patterns with it.

signal pattern_added(pattern: String)
signal pattern_removed(index: int)

var _add: Button = Button.new()
var _field: LineEdit = LineEdit.new()


func _init() -> void:
	add_theme_constant_override(&"h_separation", 4)
	add_theme_constant_override(&"v_separation", 4)
	_add.icon = AppTheme.icon(&"Add")
	_add.theme_type_variation = &"FoldedPatternAdd"
	_add.pressed.connect(start_pattern)
	add_child(_add)
	_field.theme_type_variation = &"FoldedPatternField"
	_field.visible = false
	_field.text_submitted.connect(func(_text: String) -> void: _commit_pattern(true))
	_field.focus_exited.connect(func() -> void: _commit_pattern(false))
	_field.gui_input.connect(_on_field_input)
	add_child(_field)
	_add.tooltip_text = tr("Add pattern")


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED:
		_add.tooltip_text = tr("Add pattern")


## Shows `patterns` as chips before the +; `removable` gives each a ×.
func show_patterns(patterns: PackedStringArray, removable: bool = true) -> void:
	for chip: Node in get_children():
		if chip != _add and chip != _field:
			remove_child(chip)
			chip.queue_free()
	for i: int in patterns.size():
		var chip: PanelContainer = _chip(patterns[i], i, removable)
		add_child(chip)
		move_child(chip, i)


## The field's example pattern and width.
func set_field(placeholder: String, width: float) -> void:
	_field.placeholder_text = placeholder
	_field.custom_minimum_size.x = width


## Starts typing a new pattern.
func start_pattern() -> void:
	_add.visible = false
	_field.visible = true
	_field.text = ""
	_field.grab_focus()


func is_typing() -> bool:
	return _field.has_focus()


func pattern_field() -> LineEdit:
	return _field


func add_pattern_button() -> Button:
	return _add


## How many patterns show.
func chip_count() -> int:
	return get_child_count() - 2


## The pattern texts shown, in order (for tests).
func pattern_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for i: int in chip_count():
		out.append((get_child(i).find_child("Text", true, false) as Label).text)
	return out


## The × of pattern `index` (for tests).
func remove_button(index: int) -> Button:
	var chip: Control = get_child(index) as Control
	return chip.find_child("Remove", true, false) as Button


func _chip(pattern: String, index: int, removable: bool) -> PanelContainer:
	var chip: PanelContainer = PanelContainer.new()
	chip.theme_type_variation = &"FoldedPatternChip"
	var row: HBoxContainer = HBoxContainer.new()
	row.add_theme_constant_override(&"separation", 2)
	chip.add_child(row)
	var label: Label = Label.new()
	label.name = "Text"
	label.text = pattern
	label.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
	label.theme_type_variation = &"FoldedPatternText"
	row.add_child(label)
	if not removable:
		return chip
	var remove: Button = Button.new()
	remove.name = "Remove"
	remove.icon = AppTheme.icon(&"Close")
	remove.flat = true
	remove.theme_type_variation = &"FoldedPatternRemove"
	remove.tooltip_text = tr("Remove pattern")
	remove.focus_mode = Control.FOCUS_NONE
	remove.pressed.connect(func() -> void: pattern_removed.emit(index))
	row.add_child(remove)
	return chip


func _commit_pattern(keep_typing: bool) -> void:
	if not _field.visible:
		return
	var text: String = _field.text.strip_edges()
	_field.text = ""
	if not keep_typing or text.is_empty():
		_field.visible = false
		_add.visible = true
	if not text.is_empty():
		pattern_added.emit(text)


func _on_field_input(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_cancel"):
		_field.text = ""
		_field.release_focus()
		_field.accept_event()
