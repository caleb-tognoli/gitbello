class_name ChipFlow
extends ScrollContainer
## Chips (or any controls) that wrap onto as many lines as they need: add
## them to `content()`. With `max_lines` set it shows that many lines at
## most and scrolls vertically past them, with a thin scroll bar only while
## there is more; at 0 it shows every line and never scrolls, so a wheel
## turn over it reaches the container around it. A focused chip and
## `reveal` scroll a chip into view; a scroll closes the tooltip under the
## mouse, since the chips move under it (docs/MENUS_AND_TOOLTIPS.md).

## The flow started or stopped having more lines than it shows.
signal overflow_changed(overflowing: bool)

## Lines shown at most; 0 shows every line.
var max_lines: int = 0:
	set(value):
		max_lines = maxi(0, value)
		vertical_scroll_mode = SCROLL_MODE_AUTO if max_lines > 0 else SCROLL_MODE_DISABLED
		_update_height()

var _content: HFlowContainer = HFlowContainer.new()
var _overflowing: bool = false
var _lines: int = 0


func _init() -> void:
	horizontal_scroll_mode = SCROLL_MODE_DISABLED
	vertical_scroll_mode = SCROLL_MODE_DISABLED
	follow_focus = true
	_content.theme_type_variation = &"ChipFlow"
	_content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	add_child(_content)
	get_v_scroll_bar().theme_type_variation = &"ThinVScrollBar"


func _ready() -> void:
	_content.sort_children.connect(_update_height)
	get_v_scroll_bar().value_changed.connect(func(_value: float) -> void:
		TooltipCard.dismiss_under(self))
	_update_height()


## Holds the chips.
func content() -> HFlowContainer:
	return _content


## Whether the chips take more lines than `max_lines` (it then scrolls).
func overflows() -> bool:
	return _overflowing


## The lines the chips take.
func line_count() -> int:
	return _lines


## Scrolls `control` (in `content()`, or inside one of its chips) into view.
func reveal(control: Control) -> void:
	if _overflowing and is_ancestor_of(control):
		ensure_control_visible(control)


## The top of each line, in `content()`'s coordinates, first line first.
func line_tops() -> Array[float]:
	var tops: Array[float] = []
	for child: Node in _content.get_children():
		var control: Control = child as Control
		if control == null or not control.visible or control.is_queued_for_deletion():
			continue
		var top: float = roundf(control.position.y)
		if not tops.has(top):
			tops.append(top)
	tops.sort()
	return tops


## Fits the height to the first `max_lines` lines, or to every line.
func _update_height() -> void:
	if not is_node_ready():
		return
	var tops: Array[float] = line_tops()
	_lines = tops.size()
	var overflowing: bool = max_lines > 0 and _lines > max_lines
	var height: float = _content.get_combined_minimum_size().y
	if overflowing:
		height = tops[max_lines] - float(_content.get_theme_constant(&"v_separation"))
	if custom_minimum_size.y != height:
		custom_minimum_size.y = height
	if overflowing != _overflowing:
		_overflowing = overflowing
		overflow_changed.emit(overflowing)
