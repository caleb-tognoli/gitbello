class_name BottomSplit
extends VSplitContainer
## A view's diff area with a `BottomPanel` under it. The diff is the first
## child; the panels follow, one of them on screen at a time. The panel's
## height (`panel_height`) is dragged on its top edge and leaves the diff at
## least `AREA_SHARE` of the room. As the panel opens or grows, the diff's
## rows stay where they are, unless it would cover the lines acted on
## (`lines_span`): then the diff scrolls just enough (`scroll_lines`).

## The user dragged the panel to another height (`panel_height`).
signal height_changed()

## The least share of the height the diff keeps.
const AREA_SHARE: float = 0.4

## `() -> Vector2`: the top and bottom of the lines acted on, in the diff
## area's pixels; `Vector2.ZERO` without any.
var lines_span: Callable = Callable()
## `() -> float`: how much of the area's bottom something lies over (the
## diff's sideways bar).
var covered_bottom: Callable = Callable()
## `(float)`: scrolls the diff down by so many pixels.
var scroll_lines: Callable = Callable()
## The height wanted for the panel, before the room limits it.
var panel_height: int = 0:
	set(value):
		panel_height = value
		_fit()

var _area: Control = null
## The lines to keep on screen once the area has its new height.
var _keep: Vector2 = Vector2.ZERO
var _area_height: float = 0.0


func _init() -> void:
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	size_flags_vertical = Control.SIZE_EXPAND_FILL
	dragger_visibility = SplitContainer.DRAGGER_HIDDEN_COLLAPSED


func _ready() -> void:
	if get_child_count() > 0:
		set_area(get_child(0) as Control)
	resized.connect(_fit)
	dragged.connect(_on_dragged)
	drag_ended.connect(height_changed.emit)


## The diff area over the panels: `area`, added when it is not a child yet.
func set_area(area: Control) -> void:
	_area = area
	if area.get_parent() != self:
		add_child(area)
		move_child(area, 0)
	area.size_flags_vertical = Control.SIZE_EXPAND_FILL
	if not area.resized.is_connected(_on_area_resized):
		area.resized.connect(_on_area_resized)
	_area_height = area.size.y


func add_panel(panel: BottomPanel) -> void:
	add_child(panel)
	panel.open_changed.connect(_fit)
	panel.minimum_size_changed.connect(_fit)


## The panel on screen, or null.
func shown_panel() -> BottomPanel:
	for child: Node in get_children():
		if child is BottomPanel and (child as BottomPanel).visible:
			return child as BottomPanel
	return null


## The tallest the panel may be.
func max_panel_height() -> float:
	return (size.y - _bar_height()) * (1.0 - AREA_SHARE)


func _bar_height() -> float:
	return float(get_theme_constant(&"separation"))


## Gives the panel its height: the offset counts up from the bottom edge.
func _fit() -> void:
	var panel: BottomPanel = shown_panel()
	if panel == null or size.y <= 0.0:
		return
	var least: float = panel.get_combined_minimum_size().y
	var height: float = clampf(float(panel_height), least, maxf(least, max_panel_height()))
	var offset: int = -int(height)
	if offset != split_offset:
		split_offset = offset


func _on_dragged(offset: int) -> void:
	if shown_panel() != null:
		panel_height = int(minf(-offset, max_panel_height()))


## The area got shorter: lines the panel now covers scroll back into sight.
func _on_area_resized() -> void:
	var before: float = _area_height
	_area_height = _area.size.y
	if _area_height >= before or shown_panel() == null or not lines_span.is_valid():
		return
	var span: Vector2 = lines_span.call()
	# Out of sight already: left alone.
	if span.y <= 0.0 or span.x < 0.0 or span.y > before + 1.0:
		return
	if covered_bottom.is_valid():
		span.y += float(covered_bottom.call())
	if span.y <= _area_height:
		return
	_keep = span
	# After the diff has its new size, which limits how far it scrolls.
	_queue_scroll_kept.call_deferred()


func _queue_scroll_kept() -> void:
	_scroll_kept.call_deferred()


func _scroll_kept() -> void:
	var span: Vector2 = _keep
	_keep = Vector2.ZERO
	if span == Vector2.ZERO or not scroll_lines.is_valid():
		return
	var by: float = minf(span.y - _area.size.y, span.x)
	if by > 0.0:
		scroll_lines.call(by)
