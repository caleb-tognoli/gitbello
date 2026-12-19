class_name LineHistoryPopover
extends PopupPanel
## Line history: the commits that changed some lines of the blamed file,
## opened under them (`FileView.open_line_history`). A header ("Line 42 · 4
## commits", "Lines 40–44 · …"), then a row per commit, newest first, the
## uncommitted changes first when the lines have some: its avatar, subject,
## author and date, then its removed and added lines among them in the
## diff's font and colours (six at most, "+N more"). A click or Enter on a
## row emits `chosen`; a right-click or the menu key `menu_requested`, whose
## menu (`menu()`) opens over the popover. Arrows move between rows, Esc
## closes it.

## Row `row` (a `line_history_info` row) was picked.
signal chosen(row: Dictionary)
## The menu of row `row` was asked for at `at_position` (screen).
signal menu_requested(row: Dictionary, at_position: Vector2)

## Share of the window's width and height the popover may take.
const MAX_SHARE: Vector2 = Vector2(0.6, 0.6)
const AVATAR_SIZE: float = 16.0

## The session for the authors' profile pictures, or null.
var session: RepoSession = null

var _box: VBoxContainer = VBoxContainer.new()
var _header: Label = Label.new()
var _scroll: ScrollContainer = ScrollContainer.new()
var _rows: VBoxContainer = VBoxContainer.new()
var _buttons: Array[Button] = []
var _menu: ActionMenu = ActionMenu.new()
## The info shown (`RepoSession.line_history_info`).
var _info: Dictionary = {}


func _ready() -> void:
	theme_type_variation = &"WorktreeListPanel"
	_box.add_theme_constant_override(&"separation", 4)
	add_child(_box)
	_header.theme_type_variation = &"DimLabel"
	_box.add_child(_header)
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_box.add_child(_scroll)
	_rows.theme_type_variation = &"WorktreeListRows"
	_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_rows)
	add_child(_menu)


## Opens at `at_position` (screen) showing `info`.
func open_at(info: Dictionary, at_position: Vector2) -> void:
	show_info(info)
	popup(Rect2i(Vector2i(at_position), Vector2i.ZERO))
	_fit_size()
	_keep_on_screen(at_position)
	_focus_first()


## Shows `info` (`RepoSession.line_history_info`): the header and a row per
## commit; resizes the open popover.
func show_info(info: Dictionary) -> void:
	var had_rows: bool = not _buttons.is_empty()
	_info = info
	_header.text = header_text(info)
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	_buttons.clear()
	for row: Dictionary in info.get("rows", []):
		var button: Button = _row(row)
		_rows.add_child(button)
		_buttons.append(button)
	if visible:
		_fit_size()
		if not had_rows:
			_focus_first()


## The header: which lines, then how many commits (or what is happening).
static func header_text(info: Dictionary) -> String:
	var from: int = int(info.get("from", 0))
	var to: int = int(info.get("to", 0))
	var lines: String = TranslationServer.translate("Line %d") % from if from == to \
			else TranslationServer.translate("Lines %d–%d") % [from, to]
	var error: Dictionary = info.get("error", {})
	if not error.is_empty():
		return "%s · %s" % [lines, String(error.get("stderr", error.get("message", "")))]
	if bool(info.get("loading", false)):
		return "%s · %s" % [lines, TranslationServer.translate("Reading history…")]
	var commits: int = 0
	for row: Dictionary in info.get("rows", []):
		if not String(row["oid"]).is_empty():
			commits += 1
	if (info.get("rows", []) as Array).is_empty():
		return "%s · %s" % [lines, TranslationServer.translate("No commits changed them")]
	return "%s · %s" % [lines, ListHeader.count_text(commits, "commit")]


## The info shown.
func shown_info() -> Dictionary:
	return _info


## The rows' subjects ("Uncommitted changes" for the uncommitted row), for
## tests.
func subjects() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for button: Button in _buttons:
		out.append(_subject(button.get_meta(&"row") as Dictionary))
	return out


## Row `index`'s button, for tests.
func row_button(index: int) -> Button:
	return _buttons[index]


## The header's text, for tests.
func header() -> String:
	return _header.text


## Picks row `index` as a click would (for tests).
func choose(index: int) -> void:
	_buttons[index].pressed.emit()


## The menu that opens over the popover.
func menu() -> ActionMenu:
	return _menu


static func _subject(row: Dictionary) -> String:
	if String(row["oid"]).is_empty():
		return TranslationServer.translate("Uncommitted changes")
	return String(row["subject"])


func _row(row: Dictionary) -> Button:
	var button: Button = Button.new()
	button.theme_type_variation = &"LineHistoryRow"
	button.focus_mode = Control.FOCUS_ALL
	button.set_meta(&"row", row)
	var working: bool = String(row["oid"]).is_empty()
	button.tooltip_text = tr("Blame the working copy") if working else tr("Blame this version")
	button.pressed.connect(func() -> void: chosen.emit(row))
	button.gui_input.connect(func(event: InputEvent) -> void:
		var mouse: InputEventMouseButton = event as InputEventMouseButton
		var key: InputEventKey = event as InputEventKey
		if (mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_RIGHT) \
				or (key != null and key.pressed and key.keycode == KEY_MENU):
			button.accept_event()
			var at: Vector2 = button.get_screen_transform() * Vector2(button.size.x, 0.0)
			if mouse != null:
				at = button.get_screen_transform() * mouse.position
			menu_requested.emit(row, at))
	var box: VBoxContainer = VBoxContainer.new()
	box.theme_type_variation = &"LineHistoryRowBox"
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"WorktreeListLine"
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if working:
		var icon: TextureRect = TextureRect.new()
		icon.texture = AppTheme.icon(&"FileModified")
		icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		icon.custom_minimum_size = Vector2(AVATAR_SIZE, AVATAR_SIZE)
		icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
		line.add_child(icon)
	else:
		var avatar: AvatarView = AvatarView.new(String(row["author"]), String(row["email"]), AVATAR_SIZE)
		avatar.session = session
		avatar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		line.add_child(avatar)
	var subject: Label = Label.new()
	subject.text = _subject(row)
	subject.mouse_filter = Control.MOUSE_FILTER_IGNORE
	subject.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(subject)
	if not working:
		var meta: Label = Label.new()
		meta.theme_type_variation = &"DimLabel"
		meta.mouse_filter = Control.MOUSE_FILTER_IGNORE
		meta.text = "%s · %s" % [String(row["author"]),
				RelativeDate.short(int(row["time"]), int(Time.get_unix_time_from_system()))]
		line.add_child(meta)
	box.add_child(line)
	var changes: VBoxContainer = VBoxContainer.new()
	changes.theme_type_variation = &"LineHistoryLines"
	changes.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for change: Dictionary in row.get("change", []):
		var added: bool = bool(change["added"])
		var text: Label = Label.new()
		text.theme_type_variation = &"LineHistoryAdded" if added else &"LineHistoryRemoved"
		text.mouse_filter = Control.MOUSE_FILTER_IGNORE
		text.text = ("+ " if added else "- ") + String(change["text"])
		changes.add_child(text)
	var more: int = int(row.get("more", 0))
	if more > 0:
		var rest: Label = Label.new()
		rest.theme_type_variation = &"LineHistoryMore"
		rest.mouse_filter = Control.MOUSE_FILTER_IGNORE
		rest.text = tr("+%d more") % more
		changes.add_child(rest)
	box.add_child(changes)
	button.add_child(box)
	return button


## Sizes the rows to their content, the popover to at most `MAX_SHARE` of
## the window (long lines cut, a scroll bar past the height).
func _fit_size() -> void:
	var window: Window = get_parent().get_window() if get_parent() != null else null
	var scale: float = window.content_scale_factor if window != null else 1.0
	var visible_size: Vector2 = window.get_visible_rect().size if window != null else Vector2(1200, 800)
	var room: Vector2 = visible_size * MAX_SHARE
	var width: float = 0.0
	for button: Button in _buttons:
		var box: Control = button.get_child(0) as Control
		_set_cut(box, false)
		width = maxf(width, box.get_combined_minimum_size().x + _style(button).get_minimum_size().x)
	width = maxf(width, _header.get_combined_minimum_size().x)
	var cut: bool = width > room.x
	width = minf(width, room.x)
	var height: float = 0.0
	for button: Button in _buttons:
		var box: Control = button.get_child(0) as Control
		_set_cut(box, cut)
		var style: StyleBox = _style(button)
		box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		box.offset_left = style.get_margin(SIDE_LEFT)
		box.offset_top = style.get_margin(SIDE_TOP)
		box.offset_right = -style.get_margin(SIDE_RIGHT)
		box.offset_bottom = -style.get_margin(SIDE_BOTTOM)
		button.custom_minimum_size = Vector2(width, box.get_combined_minimum_size().y + style.get_minimum_size().y)
		height += button.custom_minimum_size.y
	_scroll.custom_minimum_size = Vector2(width, minf(height, room.y - _header.get_combined_minimum_size().y))
	reset_size()
	size = Vector2i(Vector2(size) * scale)


func _style(button: Button) -> StyleBox:
	return button.get_theme_stylebox(&"normal")


## Labels in `node` cut with an ellipsis (`on`) or at their full width.
func _set_cut(node: Node, on: bool) -> void:
	for child: Node in node.get_children():
		if child is Label:
			(child as Label).text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS if on \
					else TextServer.OVERRUN_NO_TRIMMING
			(child as Label).clip_text = on
		_set_cut(child, on)


## Moves the popover up over its lines when it would leave the window at the
## bottom.
func _keep_on_screen(at_position: Vector2) -> void:
	var window: Window = get_parent().get_window() if get_parent() != null else null
	if window == null:
		return
	var bottom: float = float(window.position.y + window.size.y)
	if float(position.y + size.y) > bottom:
		position.y = maxi(window.position.y, int(at_position.y) - size.y)


func _focus_first() -> void:
	if not _buttons.is_empty():
		# Focused for the keys, without the bar until a key moves it.
		_buttons[0].grab_focus.call_deferred(true)
