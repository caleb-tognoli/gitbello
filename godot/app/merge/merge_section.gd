class_name MergeSection
extends VBoxContainer
## A folding list of the merge dialog ("Conflicts · 2", "Commits · 3"): a
## header with a chevron and the count, then its rows in a frame that is as
## tall as they are up to `max_height`, then scrolls. With
## `chevron_after_title` the chevron follows the title instead, and
## `set_tree` indents the frame under a control of the header row (a check
## box) with a line from it to the frame, as a tree.

## The header was clicked.
signal folded_changed()

## The most the rows take before they scroll, and one row's height.
var max_height: float = 144.0:
	set(value):
		max_height = value
		_fit()
var row_height: float = 24.0
## The user folded or unfolded it (code doesn't override that choice).
var touched: bool = false
## The chevron after the title rather than before it; the title then takes
## only its width.
var chevron_after_title: bool = false:
	set(value):
		chevron_after_title = value
		_header.icon_alignment = HORIZONTAL_ALIGNMENT_RIGHT if value else HORIZONTAL_ALIGNMENT_LEFT
		_header.size_flags_horizontal = Control.SIZE_FILL if value else Control.SIZE_EXPAND_FILL

var _header_row: HBoxContainer = HBoxContainer.new()
var _header: Button = Button.new()
var _scroll: ScrollContainer = ScrollContainer.new()
## Holds the frame, indented under `_tree_from` for a tree.
var _frame: MarginContainer = MarginContainer.new()
var _tree_from: Control = null
var _rows: VBoxContainer = VBoxContainer.new()
var _keys: PackedStringArray = PackedStringArray()
var _folded: bool = false

## How far the frame starts right of the tree line.
const TREE_ELBOW: float = 10.0


func _init() -> void:
	add_theme_constant_override(&"separation", 4)
	_header.theme_type_variation = &"DisclosureButton"
	_header.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_header.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_header.focus_mode = Control.FOCUS_NONE
	_header.pressed.connect(_toggle)
	_header_row.add_child(_header)
	add_child(_header_row)
	_scroll.theme_type_variation = &"FormList"
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_rows.add_theme_constant_override(&"separation", 0)
	_rows.minimum_size_changed.connect(_fit)
	_scroll.add_child(_rows)
	_frame.add_theme_constant_override(&"margin_left", 0)
	_frame.add_child(_scroll)
	_frame.item_rect_changed.connect(queue_redraw)
	_scroll.item_rect_changed.connect(queue_redraw)
	add_child(_frame)
	_set_arrow()


## "Conflicts · 2"; `title` alone for a negative `count`.
func set_title(title: String, count: int) -> void:
	_header.text = title if count < 0 else "%s · %d" % [title, count]


func header_text() -> String:
	return _header.text


func is_folded() -> bool:
	return _folded


func set_folded(folded: bool) -> void:
	_folded = folded
	_set_arrow()


func header() -> Button:
	return _header


## The row the header sits in, for controls beside it (a check box, an icon).
func header_row() -> HBoxContainer:
	return _header_row


## Indents the frame under `from`, a control of the header row, with a line
## from it down and across to the frame's first row.
func set_tree(from: Control) -> void:
	_tree_from = from
	from.item_rect_changed.connect(_place_tree)


## The frame's indent once `_tree_from` has its place.
func _place_tree() -> void:
	var center: float = _tree_from.position.x + _tree_from.size.x / 2.0
	_frame.add_theme_constant_override(&"margin_left", roundi(center + TREE_ELBOW))
	queue_redraw()


func _draw() -> void:
	if _tree_from == null or not _frame.visible:
		return
	var from: Rect2 = Rect2(_tree_from.global_position - global_position, _tree_from.size)
	var frame: Rect2 = Rect2(_scroll.global_position - global_position, _scroll.size)
	var panel: StyleBox = _scroll.get_theme_stylebox(&"panel")
	var color: Color = (panel as StyleBoxFlat).border_color if panel is StyleBoxFlat \
			else get_theme_color(&"font_color", &"DimLabel")
	var x: float = floorf(from.get_center().x) + 0.5
	var y: float = floorf(frame.position.y + panel.get_margin(SIDE_TOP) + row_height / 2.0) + 0.5
	draw_polyline(PackedVector2Array([Vector2(x, floorf(from.end.y) + 2.0), Vector2(x, y), Vector2(frame.position.x, y)]), color, 1.0)


func clear_rows() -> void:
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	_keys.clear()
	_set_arrow()


## Adds `row`, at least a row tall; `key` names it for tests ("" for none).
func add_row(row: Control, key: String) -> void:
	row.custom_minimum_size.y = maxf(row.custom_minimum_size.y, row_height)
	_rows.add_child(row)
	if not key.is_empty():
		_keys.append(key)
	_set_arrow()


func row_keys() -> PackedStringArray:
	return _keys.duplicate()


## The scrolling frame (for tests: whether it is capped).
func scroll() -> ScrollContainer:
	return _scroll


func _fit() -> void:
	var frame: float = _scroll.get_theme_stylebox(&"panel").get_minimum_size().y
	_scroll.custom_minimum_size.y = minf(_rows.get_combined_minimum_size().y, max_height) + frame


func _toggle() -> void:
	touched = true
	set_folded(not _folded)
	folded_changed.emit()


## The chevron and the frame; a section without rows is its header alone.
func _set_arrow() -> void:
	var empty: bool = _rows.get_child_count() == 0
	_frame.visible = not _folded and not empty
	_header.icon = null if empty else AppTheme.icon(&"GuiTreeArrowRight" if _folded else &"GuiTreeArrowDown")
	queue_redraw()
