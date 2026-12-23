class_name PanelContent
extends HSplitContainer
## One tab of a `BottomPanel`: the body is the control itself, two panes
## side by side whose split every content shares (`set_list_width`). Its own
## details go above its first pane: the panel's strip holds tabs only. A
## content that follows the repository reads again only while it is on
## screen (`is_visible_in_tree()`).

## The content is done (nothing left to show): the panel closes its tab.
signal close_requested()

## Names the content in its panel (`BottomPanel.show_content`).
var id: StringName = &""
## The tab's name, a translation key.
var title: String = ""
## The tab's icon (`AppTheme.icon`).
var icon: StringName = &""
## The control under the strip.
var body: Control:
	get:
		return self

## The first pane's width wanted, before the room limits it.
var _list_width: int = 0


func _init() -> void:
	size_flags_vertical = Control.SIZE_EXPAND_FILL
	dragger_visibility = SplitContainer.DRAGGER_HIDDEN_COLLAPSED
	resized.connect(_fit_list)


## Asks the panel to close the tab.
func close() -> void:
	close_requested.emit()


## Moves the keyboard focus into the content.
func focus_body() -> void:
	pass


## The first pane's width, shared by every content and saved with the panes.
func set_list_width(width: int) -> void:
	_list_width = width
	_fit_list()


## Fits a details line above the first pane in `room` pixels: the text of
## `trimmed` (a Label or LinkButton cut with "…") is cut only once `count`,
## at the end, is gone. `has_count`: there is something to count.
static func fit_details(line: HBoxContainer, trimmed: Control, count: Control, has_count: bool, room: float) -> void:
	var gap: float = float(line.get_theme_constant(&"separation"))
	for control: Control in line.get_children():
		if control.visible and control != trimmed and control != count:
			room -= control.get_combined_minimum_size().x + gap
	var text_width: float = ceilf(trimmed.get_theme_font(&"font").get_string_size(String(trimmed.get(&"text")),
			HORIZONTAL_ALIGNMENT_LEFT, -1, trimmed.get_theme_font_size(&"font_size")).x) + 1.0
	count.visible = has_count and room >= text_width + gap + count.get_combined_minimum_size().x
	trimmed.custom_minimum_size.x = clampf(room, 0.0, text_width)


## The first pane leaves the second at least half of a narrow panel.
func _fit_list() -> void:
	var offset: int = _list_width if size.x <= 0.0 else mini(_list_width, int(size.x / 2.0))
	if split_offset != offset:
		split_offset = offset
