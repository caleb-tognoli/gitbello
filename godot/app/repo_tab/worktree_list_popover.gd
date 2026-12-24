class_name WorktreeListPopover
extends PopupPanel
## The strip's list of every worktree (its worktree icon), like the branch
## list: a filter, then one row each with its `StatusMarker` and what its
## chip says (the main worktree's after its home icon), its branch when that
## differs, the changed files and the commits to push and pull in pills
## (`SyncCounts`), the shown worktree's row highlighted, the pinned worktrees
## (always in the strip, the main one first) above a line and the others
## below it. A row drags to another place, across the line to pin or unpin
## its worktree, as do Alt+Up and Alt+Down on a focused row and the pin a
## hovered row shows at its end (not while a filter hides rows). Then the
## worktree actions: New worktree and Clean up, which counts the finished
## worktrees ("2 merged · Clean up…") when there are any (a missing folder's
## row offers Locate… and Delete… in its menu; Prune is in the Repository menu).
## Typing filters by folder or branch; Enter chooses the first match (the
## shown worktree when there is no filter; with no match, New worktree with
## the text as the branch name), Down moves into the rows and Up on
## the first row back to the filter. Click or Enter on a row emits `chosen`,
## right-click or the menu key `menu_requested`, Delete `delete_requested`;
## Escape returns focus to where it was. Each row's tooltip says its path and state.

## A row was chosen: show worktree `path`.
signal chosen(path: String)
## Right-click or the menu key on a row; `at_position` is on the screen.
signal menu_requested(worktree: Dictionary, at_position: Vector2)
## Delete on a row.
signal delete_requested(worktree: Dictionary)
## Enter on a filter that matches nothing: a new worktree named `branch`.
signal new_requested(branch: String)
## A row was moved: worktree `path` to place `index` (counted without it)
## among the linked ones, pinned or not.
signal place_requested(path: String, index: int, pinned: bool)
## A row's pin was clicked.
signal pin_requested(path: String, on: bool)

const THEME_TYPE: StringName = &"WorktreeList"
## How far the mouse moves on a pressed row before it drags.
const DRAG_THRESHOLD: float = 4.0
## How far a drag past the list's edge scrolls it per mouse move.
const DRAG_SCROLL: int = 12
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
## The footer's actions: `[id, icon, label]` (the label's translation key, ""
## for an icon alone).
const FOOTER: Array[Array] = [[&"task.new", &"Add", "New (worktree list)"], [&"", &"", ""],
[&"worktree.cleanup", &"Clear", ""]]

var _box: VBoxContainer = VBoxContainer.new()
var _filter: FilterField = FILTER_FIELD.instantiate() as FilterField
var _scroll: ScrollContainer = ScrollContainer.new()
var _rows: VBoxContainer = VBoxContainer.new()
## The rows of `_rows`, whose line between the pinned ones (`_pinned` of
## them) and the others is `_line`.
var _row_buttons: Array[Button] = []
var _line: HSeparator = null
var _pinned: int = 0
## The row the left button went down on, and where (in `_rows`).
var _pressed: Button = null
var _press_at: Vector2 = Vector2.ZERO
var _dragging: bool = false
## Where a drag would drop: before linked row `_drop_at` (their count for the
## end), pinned or not (the line's two sides); -1 when nothing is dragged.
var _drop_at: int = -1
var _drop_pinned: bool = false
var _empty: Label = Label.new()
var _footer: HBoxContainer = HBoxContainer.new()
var _footer_buttons: Dictionary[StringName, Button] = {}
## The row Enter in the filter chooses.
var _target: Button = null
## The row of the shown worktree.
var _selected_row: Button = null
## Takes the focus back when the list closes without a choice.
var _return_focus: Control = null
## The control the footer's actions start from.
var _anchor: Control = null
var _chose: bool = false
## The anchor window's UI scale, for the popup's size.
var _scale: float = 1.0
## How many of the listed worktrees are finished (Clean up's label).
var _finished: int = 0


func _ready() -> void:
	theme_type_variation = &"WorktreeListPanel"
	_box.theme_type_variation = &"WorktreeListBox"
	add_child(_box)
	_filter.changed.connect(_apply_filter)
	_filter.submitted.connect(func(_backwards: bool) -> void:
		if _target != null:
			_target.pressed.emit()
		elif not _filter.text().strip_edges().is_empty():
			var branch: String = _new_branch()
			_chose = true
			hide()
			new_requested.emit(branch))
	_filter.done.connect(func() -> void:
		if _target != null:
			_target.grab_focus())
	_box.add_child(_filter)
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_box.add_child(_scroll)
	_rows.theme_type_variation = &"WorktreeListRows"
	_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_rows)
	_empty.theme_type_variation = &"DimLabel"
	_empty.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_empty.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_empty.custom_minimum_size.y = float(get_theme_constant(&"empty_height", THEME_TYPE))
	_empty.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_empty.hide()
	_box.add_child(_empty)
	_box.add_child(HSeparator.new())
	_footer.theme_type_variation = &"WorktreeListFooter"
	_box.add_child(_footer)
	for entry: Array in FOOTER:
		var id: StringName = entry[0]
		if id == &"":
			var spacer: Control = Control.new()
			spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
			spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
			_footer.add_child(spacer)
			continue
		var button: Button = Button.new()
		button.icon = AppTheme.icon(entry[1])
		button.theme_type_variation = &"ToolbarButton"
		button.focus_mode = Control.FOCUS_ALL
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		button.set_meta(&"label", entry[2])
		button.pressed.connect(func() -> void: _run(id))
		_footer.add_child(button)
		_footer_buttons[id] = button
	# The footer reads its actions when the list opens.
	_filter.placeholder = tr("Filter worktrees")
	popup_hide.connect(func() -> void:
		if not _chose and is_instance_valid(_return_focus) and _return_focus.is_inside_tree():
			_return_focus.grab_focus())


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		if visible:
			_update_texts()
		else:
			_filter.placeholder = tr("Filter worktrees")
		for row: Button in _row_buttons:
			row.tooltip_text = _tooltip(row.get_meta(&"worktree") as Dictionary)
			_update_pin(row)


## Opens under `anchor` with a row per `worktrees` (rows of
## `RepoSession.worktrees()`, the first `pinned` pinned), `selected_path`'s
## highlighted, and the focus in an empty filter.
func open_below(anchor: Control, worktrees: Array[Dictionary], selected_path: String, pinned: int) -> void:
	_return_focus = anchor if anchor.has_focus() else null
	_anchor = anchor
	_chose = false
	fill(worktrees, selected_path, pinned)
	_update_texts()
	_scale = anchor.get_window().content_scale_factor
	var at: Vector2 = anchor.get_screen_transform() * Vector2(0.0, anchor.size.y)
	# As wide as the widest row (the theme's `width` is the floor the filter
	# and the footer need), so filtering does not change it.
	_box.custom_minimum_size.x = maxf(float(get_theme_constant(&"width", THEME_TYPE)),
			_rows.get_combined_minimum_size().x)
	popup(Rect2i(Vector2i(at), Vector2i.ZERO))
	_fit()
	_filter.focus_text()


## Builds the rows with an empty filter; returns the selected worktree's
## (else the first) row.
func fill(worktrees: Array[Dictionary], selected_path: String, pinned: int) -> Button:
	_build(worktrees, selected_path, pinned)
	_filter.set_text("")
	return _selected_row


## Shows `worktrees` in place of the rows (one was pinned or moved), keeping
## the filter, the scroll and the focused row.
func refill(worktrees: Array[Dictionary], selected_path: String, pinned: int) -> void:
	var focused: Button = _rows.get_viewport().gui_get_focus_owner() as Button
	var path: String = _path_of(focused) if focused in _row_buttons else ""
	var scrolled: int = _scroll.scroll_vertical
	_build(worktrees, selected_path, pinned)
	_apply_filter(false)
	_scroll.set_deferred(&"scroll_vertical", scrolled)
	for row: Button in _row_buttons:
		if not path.is_empty() and Paths.same(_path_of(row), path):
			row.grab_focus()
			_reveal.call_deferred(row)


func _build(worktrees: Array[Dictionary], selected_path: String, pinned: int) -> void:
	for child: Node in _rows.get_children():
		_rows.remove_child(child)
		child.queue_free()
	_row_buttons.clear()
	_pinned = pinned
	_line = null
	_stop_drag()
	_selected_row = null
	_finished = 0
	var first: Button = null
	for wt: Dictionary in worktrees:
		if StatusMarker.is_finished(wt):
			_finished += 1
		if _row_buttons.size() == pinned:
			_line = HSeparator.new()
			_rows.add_child(_line)
		var row: Button = _row(wt, Paths.same(String(wt["path"]), selected_path), _row_buttons.size() < pinned)
		_rows.add_child(row)
		_row_buttons.append(row)
		_fit_row(row)
		# Tinted like the name, now that the row has the theme.
		var home: TextureRect = row.find_child("Home", true, false) as TextureRect
		if home != null:
			home.modulate = (row.find_child("Name", true, false) as Label).get_theme_color(&"font_color")
		if first == null:
			first = row
		if row.button_pressed:
			_selected_row = row
	if _selected_row == null:
		_selected_row = first
	_update_line()


## Filters the rows by folder or branch name (as typing would).
func set_filter(text: String) -> void:
	_filter.set_text(text)


func filter_field() -> FilterField:
	return _filter


## The footer button of action `id` (for tests).
func footer_button(id: StringName) -> Button:
	return _footer_buttons.get(id) as Button


## The row Enter in the filter would choose, as its index among the shown
## rows, or -1 (for tests).
func target_index() -> int:
	return _shown_rows().find(_target)


## The text shown when no row matches, or "" (for tests).
func empty_text() -> String:
	return _empty.text if _empty.visible else ""


## The shown row with the focus, or -1.
func focused_index() -> int:
	var focused: Control = _rows.get_viewport().gui_get_focus_owner()
	return _shown_rows().find(focused) if focused is Button else -1


## Chooses shown row `index` as a click would.
func choose(index: int) -> void:
	_shown_rows()[index].pressed.emit()


## The shown rows, for tests: `name`, `branch`, `changes`, `ahead`, `behind`,
## the `marker` icon, the `tooltip`, whether it is `pinned` and whether it is
## the `selected` one.
func rows() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for row: Button in _shown_rows():
		var counts: SyncCounts = row.find_child("Counts", true, false) as SyncCounts
		out.append({
			"name": (row.find_child("Name", true, false) as Label).text,
			"branch": (row.find_child("Branch", true, false) as Label).text,
			"changes": (row.find_child("Changes", true, false) as Label).text,
			"ahead": counts.ahead, "behind": counts.behind,
			"marker": String(row.get_meta(&"marker")), "tooltip": row.tooltip_text,
			"selected": row.button_pressed, "pinned": bool(row.get_meta(&"pinned")),
		})
	return out


func _shown_rows() -> Array[Button]:
	var out: Array[Button] = []
	for row: Button in _row_buttons:
		if row.visible:
			out.append(row)
	return out


## Shows the rows whose folder or branch contains the filter; the first match
## (or, with no filter, the shown worktree) is what Enter chooses.
func _apply_filter(reveal: bool = true) -> void:
	var query: String = _filter.text().strip_edges().to_lower()
	_target = null
	for row: Button in _row_buttons:
		var wt: Dictionary = row.get_meta(&"worktree") as Dictionary
		row.visible = query.is_empty() or String(wt["name"]).to_lower().contains(query) \
				or WorktreeChip.text_of(wt).to_lower().contains(query) or _branch_text(wt).to_lower().contains(query)
		if row.visible and _target == null and not query.is_empty():
			_target = row
	if query.is_empty():
		_target = _selected_row
	# A match Enter would choose looks hovered.
	for row: Button in _row_buttons:
		row.theme_type_variation = &"WorktreeListRowTarget" if row == _target and not query.is_empty() \
				else &"WorktreeListRow"
		# Rows move only while the filter hides none.
		var grip: TextureRect = row.find_child("Grip", true, false) as TextureRect
		if grip != null:
			grip.modulate = get_theme_color(&"grip_color", THEME_TYPE) if query.is_empty() else Color.TRANSPARENT
	_update_line()
	_empty.text = tr("No matching worktrees") if query.is_empty() \
			else tr("No match\nCreate “%s”") % _new_branch()
	_empty.visible = _target == null
	_scroll.visible = not _empty.visible
	if _target != null and reveal:
		_reveal.call_deferred(_target)
	_fit()


## The branch Enter on a filter matching nothing makes a worktree for: the
## typed text, spaces as dashes.
func _new_branch() -> String:
	return _filter.text().strip_edges().replace(" ", "-")


## Scrolls `row` into view unless a refill has dropped it meanwhile.
func _reveal(row: Button) -> void:
	if is_instance_valid(row) and row.get_parent() == _rows and row.visible:
		_scroll.ensure_control_visible(row)


## Sizes the list to its shown rows, up to the theme's `max_height`.
func _fit() -> void:
	if not visible:
		return
	var content: float = 0.0
	var shown: Array[Button] = _shown_rows()
	for row: Button in shown:
		content += row.get_combined_minimum_size().y
	if _line != null and _line.visible:
		content += _line.get_combined_minimum_size().y
	content += float(_rows.get_theme_constant(&"separation")) * maxf(0.0, float(shown.size() - 1))
	_scroll.custom_minimum_size.y = minf(content, float(get_theme_constant(&"max_height", THEME_TYPE)))
	reset_size()
	size = Vector2i(Vector2(get_contents_minimum_size()) * _scale)


func _update_texts() -> void:
	_filter.placeholder = tr("Filter worktrees")
	for id: StringName in _footer_buttons:
		var button: Button = _footer_buttons[id]
		var action: ActionRegistry.Action = Actions.get_action(id)
		# Clean up counts the finished worktrees, when there are any.
		var counted: bool = id == &"worktree.cleanup" and _finished > 0
		button.text = tr("%d merged · Clean up…") % _finished if counted else ""
		if action == null:
			button.hide()
			continue
		var enabled: bool = action.is_enabled()
		if not counted:
			button.text = tr(String(button.get_meta(&"label")))
		button.tooltip_text = Actions.tooltip(id)
		button.disabled = not enabled


## Closes the list and runs action `id` from the strip's icon.
func _run(id: StringName) -> void:
	_chose = true
	hide()
	Actions.run_action(id, _anchor if is_instance_valid(_anchor) else null)


func _row(wt: Dictionary, selected: bool, pinned: bool) -> Button:
	var row: Button = Button.new()
	row.theme_type_variation = &"WorktreeListRow"
	row.toggle_mode = true
	row.set_pressed_no_signal(selected)
	row.focus_mode = Control.FOCUS_ALL
	row.tooltip_text = _tooltip(wt)
	row.set_meta(&"worktree", wt)
	row.set_meta(&"pinned", pinned)
	var path: String = String(wt["path"])
	row.pressed.connect(func() -> void:
		_chose = true
		hide()
		chosen.emit(path))
	row.gui_input.connect(func(event: InputEvent) -> void: _on_row_input(row, event))
	row.draw.connect(_draw_drop_line.bind(row))
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"WorktreeListLine"
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(line)
	# The grip, on the main worktree its home icon (it doesn't move); then
	# the marker, which leads the name as on the chip.
	line.add_child(_home_icon() if _is_main(wt) else _grip_icon())
	var marker: StringName = StatusMarker.of_worktree(wt)
	row.set_meta(&"marker", String(marker))
	var name_label: Label = _label("Name", WorktreeChip.text_of(wt), &"")
	if marker != &"":
		StatusMarker.make(marker, line)
	line.add_child(name_label)
	# The branch when the name doesn't already say it; nothing expands, so the
	# changed files and the pills follow right after the text.
	var branch: Label = _label("Branch", _branch_text(wt), &"DimLabel")
	branch.visible = not branch.text.is_empty() and branch.text != name_label.text
	line.add_child(branch)
	var changed: int = int(wt["changed"])
	line.add_child(_label("Changes", str(changed) if changed > 0 else "", &"WorktreeListChanges"))
	var counts: SyncCounts = SyncCounts.new()
	counts.name = "Counts"
	counts.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	counts.set_counts(int(wt.get("ahead", 0)), int(wt.get("behind", 0)))
	line.add_child(counts)
	if not _is_main(wt):
		var spacer: Control = Control.new()
		spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
		spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		line.add_child(spacer)
		line.add_child(_pin_icon(row))
		row.mouse_entered.connect(func() -> void: _update_pin(row, true))
		row.mouse_exited.connect(func() -> void: _update_pin(row, false))
	return row


## Sizes `row` with the theme it has in the list: a long branch name cut
## short (the tooltip has the folder's path), and room for its line (a
## button's children don't size it).
func _fit_row(row: Button) -> void:
	var branch: Label = row.find_child("Branch", true, false) as Label
	var widest: float = float(get_theme_constant(&"branch_width", THEME_TYPE))
	if branch.get_minimum_size().x > widest:
		branch.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		branch.custom_minimum_size.x = widest
	var line: HBoxContainer = row.get_child(0) as HBoxContainer
	var style: StyleBox = row.get_theme_stylebox(&"normal")
	line.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	line.offset_left = style.get_margin(SIDE_LEFT)
	line.offset_top = style.get_margin(SIDE_TOP)
	line.offset_right = -style.get_margin(SIDE_RIGHT)
	line.offset_bottom = -style.get_margin(SIDE_BOTTOM)
	row.custom_minimum_size = line.get_combined_minimum_size() + style.get_minimum_size()


## Up on the first row goes back to the filter; right-click or the menu key
## asks for the worktree's menu, Delete to delete it.
func _on_row_input(row: Button, event: InputEvent) -> void:
	var wt: Dictionary = row.get_meta(&"worktree") as Dictionary
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_RIGHT:
		menu_requested.emit(wt, row.get_screen_transform() * mouse.position)
		row.accept_event()
		return
	if _drag_input(row, event):
		row.accept_event()
		return
	var key: InputEventKey = event as InputEventKey
	if key != null and key.pressed and key.alt_pressed and key.keycode in [KEY_UP, KEY_DOWN]:
		row.accept_event()
		_move_by_key(row, -1 if key.keycode == KEY_UP else 1)
		return
	if ListKeys.is_menu(event):
		menu_requested.emit(wt, row.get_screen_transform() * Vector2(0.0, row.size.y))
		row.accept_event()
		return
	if ListKeys.is_delete(event):
		row.accept_event()
		delete_requested.emit(wt)
		return
	if event.is_action_pressed("ui_up", false, true):
		var shown: Array[Button] = _shown_rows()
		if not shown.is_empty() and shown[0] == row:
			_filter.focus_text()
			row.accept_event()


## The main worktree's home icon (tinted like the name once in the list).
func _home_icon() -> TextureRect:
	var home: TextureRect = TextureRect.new()
	home.name = "Home"
	home.texture = AppTheme.tintable_icon(&"Home")
	home.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	home.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	home.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	home.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var side: float = float(get_theme_constant(&"icon_size", WorktreeChip.THEME_TYPE))
	home.custom_minimum_size = Vector2(side, side)
	return home


## An icon of `side` pixels that lets the mouse through to the row.
func _row_icon(node_name: String, icon_name: StringName) -> TextureRect:
	var icon: TextureRect = TextureRect.new()
	icon.name = node_name
	icon.texture = AppTheme.icon(icon_name)
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	icon.custom_minimum_size = Vector2.ONE * float(get_theme_constant(&"icon_size", THEME_TYPE))
	return icon


func _grip_icon() -> TextureRect:
	var grip: TextureRect = _row_icon("Grip", &"Grip")
	grip.modulate = get_theme_color(&"grip_color", THEME_TYPE)
	return grip


## The pin at a row's end, shown while the row is hovered: a click pins its
## worktree or unpins it, the list staying open.
func _pin_icon(row: Button) -> TextureRect:
	var pin: TextureRect = _row_icon("Pin", &"Pin")
	pin.self_modulate = Color.TRANSPARENT
	# The row stays hovered under it.
	pin.mouse_filter = Control.MOUSE_FILTER_PASS
	pin.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	pin.tooltip_text = _pin_text(row)
	pin.mouse_entered.connect(func() -> void: pin.self_modulate = Color.WHITE)
	pin.mouse_exited.connect(func() -> void: pin.self_modulate = get_theme_color(&"pin_color", THEME_TYPE))
	pin.gui_input.connect(func(event: InputEvent) -> void:
		var click: InputEventMouseButton = event as InputEventMouseButton
		if click == null or click.button_index != MOUSE_BUTTON_LEFT:
			return
		pin.accept_event()
		if not click.pressed and Rect2(Vector2.ZERO, pin.size).has_point(click.position):
			# After the event: the rows are made again.
			pin_requested.emit.call_deferred(_path_of(row), not bool(row.get_meta(&"pinned"))))
	return pin


func _pin_text(row: Button) -> String:
	return tr("Unpin") if bool(row.get_meta(&"pinned")) else tr("Pin")


## Shows `row`'s pin while it is hovered, in the language's words.
func _update_pin(row: Button, hovered: bool = false) -> void:
	var pin: TextureRect = row.find_child("Pin", true, false) as TextureRect
	if pin == null:
		return
	pin.tooltip_text = _pin_text(row)
	pin.self_modulate = get_theme_color(&"pin_color", THEME_TYPE) if hovered and not _dragging else Color.TRANSPARENT


## The line shows between shown pinned rows and shown others.
func _update_line() -> void:
	if _line == null:
		return
	var above: bool = false
	var below: bool = false
	for row: Button in _shown_rows():
		if bool(row.get_meta(&"pinned")):
			above = true
		else:
			below = true
	_line.visible = above and below


# --- Moving rows -------------------------------------------------------------------

static func _path_of(row: Button) -> String:
	return String((row.get_meta(&"worktree") as Dictionary)["path"])


static func _is_main(wt: Dictionary) -> bool:
	return bool(wt.get("is_main", false))


## The rows that move: the linked worktrees'.
func _linked_rows() -> Array[Button]:
	var out: Array[Button] = []
	for row: Button in _row_buttons:
		if not _is_main(row.get_meta(&"worktree") as Dictionary):
			out.append(row)
	return out


## How many of the linked rows are pinned.
func _pinned_linked() -> int:
	return _pinned - (_row_buttons.size() - _linked_rows().size())


func _can_move() -> bool:
	return _filter.text().strip_edges().is_empty()


## A left press, move or release on `row`: past `DRAG_THRESHOLD` it drags the
## row. Returns whether the event was the drag's (a plain click is the row's).
func _drag_input(row: Button, event: InputEvent) -> bool:
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click != null and click.button_index == MOUSE_BUTTON_LEFT:
		if click.pressed:
			_pressed = row if row in _linked_rows() and _can_move() else null
			_press_at = row.position + click.position
			return false
		var dragged: bool = _dragging
		if dragged:
			_find_drop((row.position + click.position).y)
			# After the event: the rows are made again.
			_drop.call_deferred(row, _drop_at, _drop_pinned)
		_stop_drag()
		return dragged
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion == null or _pressed != row:
		return false
	var at: Vector2 = row.position + motion.position
	if not _dragging:
		if at.distance_to(_press_at) <= DRAG_THRESHOLD:
			return false
		_dragging = true
		row.modulate.a = 0.4
		_update_pin(row)
	var shown: float = at.y - float(_scroll.scroll_vertical)
	if shown < 0.0:
		_scroll.scroll_vertical -= DRAG_SCROLL
	elif shown > _scroll.size.y:
		_scroll.scroll_vertical += DRAG_SCROLL
	_find_drop(at.y)
	for each: Button in _row_buttons:
		each.queue_redraw()
	return true


func _stop_drag() -> void:
	if is_instance_valid(_pressed):
		_pressed.modulate.a = 1.0
	_pressed = null
	_dragging = false
	_drop_at = -1
	for row: Button in _row_buttons:
		row.queue_redraw()


## Drops `row` before linked row `to`, pinned or not.
func _drop(row: Button, to: int, pinned: bool) -> void:
	if not is_instance_valid(row):
		return
	# The release never reached the button, which must not stay down.
	row.set_pressed_no_signal(row == _selected_row)
	_move_row(_linked_rows().find(row), to, pinned)


## The y of a drop before linked row `index`, on the pinned side of the line
## or not.
func _drop_y(index: int, pinned: bool) -> float:
	var linked: Array[Button] = _linked_rows()
	if not pinned and index < linked.size():
		return linked[index].position.y
	var above: int = _row_buttons.size() - linked.size() + index - 1
	return _row_buttons[above].get_rect().end.y if above >= 0 else 0.0


## Sets the drop place nearest `y`: before a linked row of the pinned ones or
## the others, both sides of the line counting as places.
func _find_drop(y: float) -> void:
	var best: float = INF
	var line: int = _pinned_linked()
	for index: int in _linked_rows().size() + 1:
		for pinned: bool in [true, false]:
			if pinned and index > line or not pinned and index < line:
				continue
			var distance: float = absf(_drop_y(index, pinned) - y)
			if distance < best:
				best = distance
				_drop_at = index
				_drop_pinned = pinned


## The bar where a dragged row would drop, drawn on the row beside it.
func _draw_drop_line(row: Button) -> void:
	if _drop_at < 0:
		return
	var linked: Array[Button] = _linked_rows()
	var below: bool = not _drop_pinned and _drop_at < linked.size()
	var beside: Button = linked[_drop_at] if below \
			else _row_buttons[maxi(0, _row_buttons.size() - linked.size() + _drop_at - 1)]
	if row == beside:
		row.draw_rect(Rect2(0.0, 0.0 if below else row.size.y - 2.0, row.size.x, 2.0),
				get_theme_color(&"drop_color", THEME_TYPE))


## Moves linked row `from` before linked row `to` (their count: the end),
## pinned or not.
func _move_row(from: int, to: int, pinned: bool) -> void:
	var linked: Array[Button] = _linked_rows()
	if from < 0 or to < 0 or to > linked.size():
		return
	var at: int = to - (1 if to > from else 0)
	if at != from or pinned != (from < _pinned_linked()):
		place_requested.emit(_path_of(linked[from]), at, pinned)


## Alt+Up/Down: one step, crossing the line first (pin or unpin) when the row
## is next to it.
func _move_by_key(row: Button, step: int) -> void:
	var from: int = _linked_rows().find(row)
	if from < 0 or not _can_move():
		return
	var line: int = _pinned_linked()
	if step > 0 and from == line - 1:
		_move_row(from, from, false)
	elif step < 0 and from == line:
		_move_row(from, from, true)
	elif step > 0:
		_move_row(from, from + 2, from < line)
	else:
		_move_row(from, from - 1, from < line)


func _label(node_name: String, text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.name = node_name
	label.text = text
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	label.visible = not text.is_empty()
	return label



func _branch_text(wt: Dictionary) -> String:
	if bool(wt["detached"]):
		return tr("detached %s") % ShortHash.of(String(wt["head"]))
	return String(wt["branch"])


func _tooltip(wt: Dictionary) -> String:
	var lines: PackedStringArray = PackedStringArray([String(wt["path"])])
	var changed: int = int(wt["changed"])
	if changed > 0:
		lines.append(tr("1 changed file") if changed == 1 else tr("%d changed files") % changed)
	var conflicts: int = int(wt.get("conflicts", 0))
	if conflicts > 0:
		lines.append(tr("1 conflicted file") if conflicts == 1 else tr("%d conflicted files") % conflicts)
	var ahead: int = int(wt.get("ahead", 0))
	if ahead > 0:
		lines.append(tr("1 commit ahead") if ahead == 1 else tr("%d commits ahead") % ahead)
	var behind: int = int(wt.get("behind", 0))
	if behind > 0:
		lines.append(tr("1 commit behind") if behind == 1 else tr("%d commits behind") % behind)
	var operation: String = String(wt.get("operation", ""))
	if not operation.is_empty():
		lines.append(tr("%s in progress") % tr(operation.capitalize()))
	if bool(wt["locked"]):
		var reason: String = String(wt["lock_reason"])
		lines.append(tr("Locked") + (": " + reason if not reason.is_empty() else ""))
	if bool(wt["prunable"]):
		lines.append(tr("Folder missing"))
	if StatusMarker.is_finished(wt):
		lines.append(StatusMarker.finished_text(wt))
	return "\n".join(lines)
