class_name RepoTabBar
extends TabBar
## The repo tabs (UX.md Repo tabs). A repository tab's leading icon is its
## `StatusMarker`, drawn at the marker's small size, or the job spinner while
## its repository runs a job; an app page's tab shows the page's icon. A
## repository tab's tooltip is a `RepoTabCard` from `card_for`. A middle
## click on a tab asks to close it (`tab_middle_clicked`).

## Tab `index` was middle-clicked.
signal tab_middle_clicked(index: int)

## `func(index: int) -> Control`: the tooltip card of tab `index`, or null for
## the tab's plain tooltip.
var card_for: Callable = Callable()

## Each tab's marker and spinner frame by its metadata (the tab's node), which
## moves with it.
var _markers: Dictionary = {}
var _spinners: Dictionary = {}


## Shows `marker` before tab `index`'s title ("" for none).
func set_marker(index: int, marker: StringName) -> void:
	if index < 0 or index >= tab_count:
		return
	_markers[get_tab_metadata(index)] = marker
	_show(index)


## Shows `frame` (a spinner frame) in tab `index`'s marker's place, or the
## marker again for null.
func set_spinner(index: int, frame: Texture2D) -> void:
	if index < 0 or index >= tab_count:
		return
	if frame == null:
		_spinners.erase(get_tab_metadata(index))
	else:
		_spinners[get_tab_metadata(index)] = frame
	_show(index)


## Tab `index`'s marker, for tests: "" while the spinner shows.
func marker_at(index: int) -> StringName:
	var key: Variant = get_tab_metadata(index)
	if _spinners.has(key) or get_tab_icon(index) == null:
		return &""
	return StringName(_markers.get(key, &""))


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		for index: int in tab_count:
			if _markers.has(get_tab_metadata(index)):
				_show(index)


func _gui_input(event: InputEvent) -> void:
	var button: InputEventMouseButton = event as InputEventMouseButton
	if button == null or button.button_index != MOUSE_BUTTON_MIDDLE:
		return
	var index: int = get_tab_idx_at_point(button.position)
	if index < 0:
		return
	accept_event()
	# On release, as browsers do: a press alone closes nothing.
	if not button.pressed:
		tab_middle_clicked.emit(index)


func _make_custom_tooltip(_for_text: String) -> Object:
	if not card_for.is_valid():
		return null
	var index: int = get_tab_idx_at_point(get_local_mouse_position())
	return card_for.call(index) as Control if index >= 0 else null


func _show(index: int) -> void:
	var key: Variant = get_tab_metadata(index)
	if _spinners.has(key):
		set_tab_icon(index, _spinners[key])
		return
	var marker: StringName = StringName(_markers.get(key, &""))
	var texture: Texture2D = null
	if marker == StatusMarker.CHANGES:
		texture = StatusMarker.texture(marker, self)
	elif marker != &"":
		var side: int = get_theme_constant(&"size", StatusMarker.THEME_TYPE)
		var tint: Color = StatusMarker.color(marker, self)
		texture = AppTheme.large_icon(marker, side) if tint == Color.WHITE \
				else AppTheme.tinted_icon(marker, tint, side)
	set_tab_icon(index, texture)
