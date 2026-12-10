class_name ClosableViewTab
extends RefCounted
## A button of a repository tab's view switch (UX.md View switch). A pinned
## view's button is always shown; a view opened on demand shows while it is
## open, with a × inside it (after its count badge, if any) that closes it.
## It remembers the view shown before its own opened, to return there on
## close.

var button: Button = null
## The × inside the button, shown while the view is on demand.
var close: Button = Button.new()
## The view shown before this one opened (`WorktreeView.View`).
var opened_from: int = 0
## Whether the button has its × (the view is on demand).
var closable: bool = true
## Whether the × hides although the view is on demand (a narrow switch
## shows it only on the current tab).
var compact: bool = false

## The action the × runs and names in its tooltip, or none: then `_on_close`.
var _close_action: StringName = &""
var _on_close: Callable = Callable()
## The button's count badge, or null.
var _badge: CountBadge = null


## `close_action` is what the × runs; without one it calls `on_close`.
func _init(tab_button: Button, close_action: StringName = &"", on_close: Callable = Callable(),
		badge: CountBadge = null) -> void:
	button = tab_button
	_close_action = close_action
	_on_close = on_close
	_badge = badge
	button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	close.theme_type_variation = &"FilterFieldButton"
	close.icon = AppTheme.icon(&"Close")
	close.focus_mode = Control.FOCUS_NONE
	close.pressed.connect(func() -> void:
		if _close_action != &"":
			Actions.run_action(_close_action, close)
		elif _on_close.is_valid():
			_on_close.call())
	button.add_child(close)
	button.resized.connect(place)
	# Its text changing (a name hidden for its icon) moves the ×.
	button.minimum_size_changed.connect(place, CONNECT_DEFERRED)
	close.minimum_size_changed.connect(place)
	if _badge != null:
		_badge.visibility_changed.connect(_place_later)
		_badge.minimum_size_changed.connect(_place_later)
		_badge.resized.connect(_place_later)


## Shows or hides the × (the view is on demand, or pinned).
func set_closable(value: bool) -> void:
	if closable == value:
		return
	closable = value
	place()


## Hides the × of an on-demand view (`value`), or shows it again.
func set_compact(value: bool) -> void:
	if compact == value:
		return
	compact = value
	place()


## The width the × adds to the button when it shows (0 on a pinned view).
func close_room() -> float:
	if not closable:
		return 0.0
	var right: float = button.get_theme_stylebox(&"normal").get_margin(SIDE_RIGHT)
	return close.get_combined_minimum_size().x - right / 2.0


func _place_later() -> void:
	place.call_deferred()


## Widens the button by its × and sets the × after the text and the badge
## (whose `trailing` keeps the room when there is one).
func place() -> void:
	var shown: bool = closable and not compact
	close.visible = shown
	var close_size: Vector2 = close.get_combined_minimum_size() if shown else Vector2.ZERO
	var right: float = button.get_theme_stylebox(&"normal").get_margin(SIDE_RIGHT)
	var room: float = close_size.x - right / 2.0 if shown else 0.0
	var natural: float = button.get_minimum_size().x
	if _badge != null:
		if _badge.trailing != room:
			_badge.trailing = room
		if _badge.visible:
			natural += float(_badge.get_theme_constant(&"gap", CountBadge.THEME_TYPE)) \
					+ _badge.get_combined_minimum_size().x
	elif not shown:
		button.custom_minimum_size.x = 0.0
	else:
		button.custom_minimum_size.x = natural + room
	if not shown:
		return
	close.icon = AppTheme.icon(&"Close")
	close.tooltip_text = Actions.tooltip(_close_action) if _close_action != &"" else tr("Close")
	close.size = close_size
	close.position = Vector2(natural - right, roundf((button.size.y - close_size.y) / 2.0))
