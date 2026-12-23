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


## The first pane leaves the second at least half of a narrow panel.
func _fit_list() -> void:
	var offset: int = _list_width if size.x <= 0.0 else mini(_list_width, int(size.x / 2.0))
	if split_offset != offset:
		split_offset = offset
