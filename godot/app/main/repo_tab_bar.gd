class_name RepoTabBar
extends TabBar
## The repo tabs (UX.md Repo tabs). A repository tab's leading icon is its
## `StatusMarker`, drawn at the marker's small size, or the job spinner while
## its repository runs a job; an app page's tab shows the page's icon. A
## repository tab's tooltip is a `RepoTabCard` from `card_for`. A middle
## click on a tab asks to close it (`tab_middle_clicked`). A repository on an
## SSH host gets a `HostChip` after its title (`set_host`), drawn in the
## space of the tab's right button, which only reserves it: a click on the
## chip selects the tab.

## Tab `index` was middle-clicked.
signal tab_middle_clicked(index: int)

## `func(index: int) -> Control`: the tooltip card of tab `index`, or null for
## the tab's plain tooltip.
var card_for: Callable = Callable()

## Each tab's marker and spinner frame by its metadata (the tab's node), which
## moves with it.
var _markers: Dictionary = {}
var _spinners: Dictionary = {}
## Each tab's host chip text by its metadata (SSH repositories).
var _hosts: Dictionary = {}


func _ready() -> void:
	tab_button_pressed.connect(func(index: int) -> void: current_tab = index)


## Shows a host chip for `host_name` after tab `index`'s title ("" for none).
func set_host(index: int, host_name: String) -> void:
	if index < 0 or index >= tab_count:
		return
	var key: Variant = get_tab_metadata(index)
	if host_name.is_empty():
		_hosts.erase(key)
		set_tab_button_icon(index, null)
	else:
		_hosts[key] = host_name
		set_tab_button_icon(index, _placeholder(host_name))
	queue_redraw()


## Tab `index`'s host chip text, "" for none (tests).
func host_at(index: int) -> String:
	return String(_hosts.get(get_tab_metadata(index), ""))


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
			if _hosts.has(get_tab_metadata(index)):
				set_tab_button_icon(index, _placeholder(String(_hosts[get_tab_metadata(index)])))


func _draw() -> void:
	if _hosts.is_empty():
		return
	var highlight: StyleBox = get_theme_stylebox(&"button_highlight")
	var close: Texture2D = get_theme_icon(&"close")
	var separation: float = float(get_theme_constant(&"h_separation"))
	for index: int in tab_count:
		var key: Variant = get_tab_metadata(index)
		if not _hosts.has(key):
			continue
		var text: String = String(_hosts[key])
		var tab: Rect2 = get_tab_rect(index)
		var style: StyleBox = get_theme_stylebox(&"tab_selected" if index == current_tab else &"tab_unselected")
		# From the right: the tab's margin, the close button, the gap before
		# it, then the right button whose icon is the chip's placeholder.
		var chip: Vector2 = HostChip.size_of(self, text)
		var right: float = tab.end.x - style.get_margin(SIDE_RIGHT)
		right -= highlight.get_minimum_size().x + float(close.get_width()) + separation
		right -= highlight.get_margin(SIDE_RIGHT)
		var at: Vector2 = Vector2(right - chip.x, tab.position.y + (tab.size.y - chip.y) / 2.0)
		HostChip.draw_on(self, at, chip.y, text)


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


## A transparent icon as large as `host_name`'s chip, so the tab makes room.
func _placeholder(host_name: String) -> Texture2D:
	var chip: Vector2i = Vector2i(HostChip.size_of(self, host_name).ceil())
	var image: Image = Image.create_empty(maxi(1, chip.x), maxi(1, chip.y), false, Image.FORMAT_RGBA8)
	return ImageTexture.create_from_image(image)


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
