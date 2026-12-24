class_name CleanupLine
extends PanelContainer
## A line of the Clean up window: a section's title, or a piece of work with
## its parts as chips (`CleanupChip`) that wrap, and why it is offered at the
## right end. The box at the left sums up what is on below or beside it (all,
## some, none) and turns all of it on or off.
##
## The line takes the keyboard: Up and Down go between lines
## (`move_requested`), Left and Right between the box and the chips, Space
## or Enter turns what is marked on or off.

## The box was clicked: turn everything on (`include`) or off.
signal box_toggled(include: bool)
## Chip `index` was clicked.
signal chip_toggled(index: int)
## Up (-1) or Down (1).
signal move_requested(step: int)

const THEME_TYPE: StringName = &"CleanupLine"

var box: PickBox = PickBox.new()
var _chips: Array[CleanupChip] = []
var _flow: ChipFlow = null
var _reason: Label = null
var _title: Label = null
## The chip the keyboard is on; -1 is the box.
var _at: int = -1


func _init() -> void:
	focus_mode = Control.FOCUS_ALL
	theme_type_variation = &"CleanupLine"
	box.toggled_to.connect(func(include: bool) -> void: box_toggled.emit(include))
	focus_entered.connect(_mark)
	focus_exited.connect(_mark)


## A section's line: `title` and how many rows it has.
func setup_section(title: String, count: int) -> void:
	var row: HBoxContainer = _make_row()
	_title = Label.new()
	_title.text = title
	_title.theme_type_variation = &"CleanupSection"
	row.add_child(_title)
	var number: Label = Label.new()
	number.text = str(count)
	number.theme_type_variation = &"CleanupReason"
	row.add_child(number)


## A piece of work: `parts` in their order, `reason` in tone `tone`
## (`success`, `muted`) with its tooltip.
func setup_row(parts: Array[CleanupChip], reason: String, tone: String, tooltip: String) -> void:
	var row: HBoxContainer = _make_row()
	_flow = ChipFlow.new()
	_flow.content().theme_type_variation = &"CleanupChipFlow"
	_flow.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(_flow)
	_chips = parts
	for i: int in parts.size():
		_flow.content().add_child(parts[i])
		parts[i].pressed.connect(func() -> void:
			_at = i
			grab_focus()
			_mark()
			chip_toggled.emit(i))
	_reason = Label.new()
	_reason.text = reason
	_reason.tooltip_text = tooltip
	_reason.mouse_filter = Control.MOUSE_FILTER_PASS
	_reason.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	_reason.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_reason.custom_minimum_size.y = float(get_theme_constant(&"line_height", THEME_TYPE))
	_reason.theme_type_variation = &"CleanupReasonDone" if tone == "success" else &"CleanupReason"
	row.add_child(_reason)


func chips() -> Array[CleanupChip]:
	return _chips


## The line as text, for tests and the visual script: `# Finished 3 (all)` or
## `(partial) [x] topic | [ ] wt topic — merged`.
func text() -> String:
	if _title != null:
		return "# %s (%s)" % [_title.text, box.state]
	var parts: PackedStringArray = PackedStringArray()
	for chip: CleanupChip in _chips:
		parts.append(chip.text())
	return "(%s) %s — %s" % [box.state, " | ".join(parts), _reason.text]


func _make_row() -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"CleanupLineRow"
	add_child(row)
	var holder: CenterContainer = CenterContainer.new()
	holder.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	holder.custom_minimum_size.y = float(get_theme_constant(&"line_height", THEME_TYPE))
	holder.mouse_filter = Control.MOUSE_FILTER_PASS
	holder.add_child(box)
	row.add_child(holder)
	return row


## Cuts the names of chips too long for a line `width` wide.
func fit(width: float) -> void:
	if _flow == null:
		return
	var row: HBoxContainer = _flow.get_parent() as HBoxContainer
	var beside: float = get_theme_stylebox(&"panel").get_minimum_size().x + 2.0 * row.get_theme_constant(&"separation") \
			+ (box.get_parent() as Control).get_combined_minimum_size().x + _reason.get_combined_minimum_size().x
	for chip: CleanupChip in _chips:
		chip.fit(width - beside)


func _mark() -> void:
	for i: int in _chips.size():
		_chips[i].marked = has_focus() and i == _at
	queue_redraw()


func _draw() -> void:
	if has_focus() and _at < 0:
		var ring: Rect2 = Rect2(box.get_global_rect().position - global_position, box.size).grow(3.0)
		draw_style_box(get_theme_stylebox(&"focus", THEME_TYPE), ring)


func _gui_input(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_up", true) or event.is_action_pressed(&"ui_down", true):
		accept_event()
		move_requested.emit(-1 if event.is_action(&"ui_up") else 1)
	elif event.is_action_pressed(&"ui_left", true) or event.is_action_pressed(&"ui_right", true):
		accept_event()
		_at = clampi(_at + (-1 if event.is_action(&"ui_left") else 1), -1, _chips.size() - 1)
		_mark()
	elif event.is_action_pressed(&"ui_accept") or event.is_action_pressed(&"ui_select"):
		accept_event()
		if _at < 0:
			box_toggled.emit(box.state != "all")
		else:
			chip_toggled.emit(_at)
