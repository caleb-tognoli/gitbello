class_name WorktreeStrip
extends PanelContainer
## The row of worktree chips at the top of a repository tab (UX.md): a
## button that opens the worktree list (a filter, every worktree and the
## worktree actions) and counts the worktrees without a chip, then a chip per
## pinned worktree: the main one first (a home icon and its branch; always
## pinned), then the linked ones in the repository's saved order. Showing a worktree that isn't pinned adds one
## temporary chip last, its name in italics, until another such one is shown;
## a double click on it, Pin in its menu or dragging it among the others pins
## it. Dragging a pinned chip, or Alt+Left/Right on a focused one, moves it.
## The chips wrap onto as many lines as they need, the button at the start of
## the first. Its count's colour says when one of the worktrees without a chip
## has a conflict, else unsaved edits, else changed files.

## A chip was activated: show worktree `path`.
signal worktree_chosen(path: String)
## A chip's context menu was requested; `at_position` is on the screen.
signal worktree_menu_requested(worktree: Dictionary, at_position: Vector2)
## A row's context menu was requested in the worktree list (`all_list()`).
signal list_menu_requested(worktree: Dictionary, at_position: Vector2)
## Delete on a row of the worktree list.
signal list_delete_requested(worktree: Dictionary)
## Enter on the worktree list's filter with no match: New worktree `branch`.
signal new_worktree_requested(branch: String)
## A chip was middle-clicked: show its folder.
signal worktree_reveal_requested(worktree: Dictionary)

## Drag data's kind for a dragged chip.
const DRAG_KIND: String = "worktree_chip"
## The count's look by the marker of the worktrees without a chip.
const COUNT_LOOKS: Dictionary[StringName, StringName] = {&"": &"CountBadge",
	StatusMarker.CHANGES: &"CountBadgeChanges", StatusMarker.UNSAVED: &"CountBadgeAccent",
	StatusMarker.CONFLICT: &"CountBadgeConflict"}
## Names per line of the button's tooltip.
const MAX_NAMES: int = 6

var _row: HBoxContainer = HBoxContainer.new()
## The repository's key (its main worktree), under which the worktrees' order
## and pins are saved; "" keeps the default order, only the main one pinned.
var order_key: String = ""

var _flow: ChipFlow = ChipFlow.new()
## The worktrees' chips, which wrap.
var _chips: HFlowContainer = _flow.content()
## The button starting the row: lists every worktree.
var _list_button: Button = Button.new()
## How many worktrees have no chip, after the button's icon.
var _list_count: CountBadge = CountBadge.new()
## The ▾ at the button's end.
var _list_arrow: TextureRect = TextureRect.new()
var _all_list: WorktreeListPopover = WorktreeListPopover.new()
## Every worktree, the pinned ones (`_pinned` of them, the main one among
## them) first.
var _all: Array[Dictionary] = []
var _pinned: int = 0
## The path of the worktree with the temporary chip, or "".
var _temporary: String = ""
## The worktrees with a chip, in the row's order.
var _worktrees: Array[Dictionary] = []
## The rows as `show_worktrees` got them, to show again after a move.
var _given: Array[Dictionary] = []
var _selected: String = ""
## Where a dragged chip would drop, in `_chips`' coordinates (a thin
## upright bar between two chips); empty when nothing drops.
var _drop_bar: Rect2 = Rect2()
## The pinned chip the shown drop bar stands before (`_drop_spot`), or -1.
var _drop_before: int = -1
## The linked worktrees of the last list read, the first `_listed_pins` pinned
## (`_all` has only the shown worktree while a list is read).
var _listed: PackedStringArray = PackedStringArray()
var _listed_pins: int = 0
## The linked worktrees that left the list: path -> `[place among the linked
## ones, pinned]`, for one that moved (`_settle_moves`).
var _gone: Dictionary[String, Array] = {}
## Moves (from -> to) the list doesn't show yet.
var _moving: Dictionary[String, String] = {}


func _ready() -> void:
	theme_type_variation = &"WorktreeStrip"
	add_child(_row)
	_flow.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_chips.draw.connect(_draw_drop_bar)
	_chips.set_drag_forwarding(Callable(), _can_drop_on_flow, _drop_on_flow)
	_list_button.icon = AppTheme.icon(&"GitWorktree")
	_list_button.theme_type_variation = &"WorktreeListButton"
	_list_button.focus_mode = Control.FOCUS_ALL
	_list_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	# On the first line when the chips wrap.
	_list_button.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	_list_button.pressed.connect(_open_all_menu)
	_list_arrow.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_list_arrow.texture = AppTheme.ARROW_DOWN
	_list_arrow.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_list_button.add_child(_list_arrow)
	_list_button.add_child(_list_count)
	_row.add_child(_list_button)
	_row.add_child(_flow)
	_update_list_button()
	add_child(_all_list)
	_all_list.chosen.connect(func(path: String) -> void: worktree_chosen.emit(path))
	_all_list.menu_requested.connect(func(wt: Dictionary, at: Vector2) -> void: list_menu_requested.emit(wt, at))
	_all_list.delete_requested.connect(func(wt: Dictionary) -> void: list_delete_requested.emit(wt))
	_all_list.new_requested.connect(func(branch: String) -> void: new_worktree_requested.emit(branch))
	_all_list.place_requested.connect(_place)
	_all_list.pin_requested.connect(func(path: String, on: bool) -> void: set_pinned(path, on))


func _notification(what: int) -> void:
	if what == NOTIFICATION_DRAG_END:
		_set_drop_bar(Rect2())
	elif what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_update_list_button()
		if _all_list.visible:
			_open_all_menu()


## The button's count, its colour and its tooltip: how many worktrees have no
## chip, and which of them have conflicts, unsaved edits or changed
## files.
func _update_list_button() -> void:
	var others: Array[Dictionary] = []
	for wt: Dictionary in _all.slice(_pinned):
		if not Paths.same(String(wt["path"]), _temporary):
			others.append(wt)
	var marker: StringName = StatusMarker.of_worktrees(others)
	_list_button.set_meta(&"marker", String(marker))
	_list_count.theme_type_variation = COUNT_LOOKS[marker]
	# As tall as a chip, so both sit on the first line's middle.
	var shown: Array[WorktreeChip] = chips()
	_list_button.custom_minimum_size.y = 0.0 if shown.is_empty() else shown[0].get_combined_minimum_size().y
	var arrow: float = float(_list_arrow.texture.get_width())
	var margin: float = _list_button.get_theme_stylebox(&"normal").get_margin(SIDE_RIGHT)
	_list_arrow.set_anchors_and_offsets_preset(Control.PRESET_RIGHT_WIDE)
	_list_arrow.offset_left = -margin - arrow
	_list_arrow.offset_right = -margin
	_list_count.trailing = arrow + float(get_theme_constant(&"arrow_gap", &"WorktreeListButton"))
	_list_count.count = others.size()
	var conflicts: PackedStringArray = PackedStringArray()
	var unsaved: PackedStringArray = PackedStringArray()
	var changes: PackedStringArray = PackedStringArray()
	for wt: Dictionary in others:
		match StatusMarker.of_worktrees([wt] as Array[Dictionary]):
			StatusMarker.CONFLICT:
				conflicts.append(WorktreeChip.text_of(wt))
			StatusMarker.UNSAVED:
				unsaved.append(WorktreeChip.text_of(wt))
			StatusMarker.CHANGES:
				changes.append(WorktreeChip.text_of(wt))
	var title: String = tr("Worktrees")
	if others.size() == 1:
		title = tr("1 more worktree")
	elif not others.is_empty():
		title = tr("%d more worktrees") % others.size()
	var lines: PackedStringArray = PackedStringArray([title])
	for entry: Array in [["Conflicts", conflicts], ["Unsaved", unsaved], ["Changes", changes]]:
		var names: PackedStringArray = entry[1]
		if not names.is_empty():
			lines.append("%s: %s" % [tr(String(entry[0])), ", ".join(names.slice(0, MAX_NAMES))
					+ (" +%d" % (names.size() - MAX_NAMES) if names.size() > MAX_NAMES else "")])
	_list_button.tooltip_text = "\n".join(lines)


## Shows the chips of `worktrees` (rows of `RepoSession.worktrees()`) with
## `selected_path`'s selected: a temporary one when it isn't pinned.
func show_worktrees(worktrees: Array[Dictionary], selected_path: String) -> void:
	var focused: WorktreeChip = get_viewport().gui_get_focus_owner() as WorktreeChip
	var focused_path: String = focused.path() if focused != null and focused.get_parent() == _chips else ""
	_given = worktrees
	_selected = selected_path
	_all = _default_order(worktrees)
	_pinned = _arrange(_all, order_key)
	if not order_key.is_empty() and not _all.is_empty():
		_note_gone()
		if _settle_moves():
			return
	_worktrees = _all.slice(0, _pinned)
	var shown: int = _index_of(selected_path)
	if shown >= _pinned:
		_temporary = String(_all[shown]["path"])
	var temporary: int = _index_of(_temporary)
	if temporary >= _pinned:
		_worktrees.append(_all[temporary])
	else:
		_temporary = ""
	var existing: Array[WorktreeChip] = chips()
	var restore: WorktreeChip = null
	var selected_chip: WorktreeChip = null
	for i: int in _worktrees.size():
		var chip: WorktreeChip = existing[i] if i < existing.size() else null
		if chip == null:
			chip = WorktreeChip.new()
			chip.chosen.connect(func() -> void: worktree_chosen.emit(chip.path()))
			chip.menu_requested.connect(func(at: Vector2) -> void:
				worktree_menu_requested.emit(chip.worktree, at))
			chip.reveal_requested.connect(func() -> void: worktree_reveal_requested.emit(chip.worktree))
			chip.move_requested.connect(func(step: int) -> void: _step_chip(chip, step))
			chip.pin_requested.connect(func() -> void: set_pinned(chip.path(), true))
			chip.set_drag_forwarding(_drag_chip.bind(chip), _can_drop_on_chip.bind(chip), _drop_on_chip.bind(chip))
		if chip.get_parent() == null:
			_chips.add_child(chip)
		_chips.move_child(chip, i)
		chip.temporary = i >= _pinned
		chip.set_worktree(_worktrees[i])
		chip.selected = Paths.same(chip.path(), selected_path)
		if chip.selected:
			selected_chip = chip
		if Paths.same(chip.path(), focused_path):
			restore = chip
	for i: int in range(_worktrees.size(), existing.size()):
		existing[i].hide()
		existing[i].queue_free()
	if not focused_path.is_empty():
		if restore != null:
			restore.grab_focus()
		elif selected_chip != null:
			selected_chip.grab_focus()
		else:
			_list_button.grab_focus()
	_update_list_button()


## The index in `_all` of the worktree at `path`, or -1.
func _index_of(path: String) -> int:
	if path.is_empty():
		return -1
	for i: int in _all.size():
		if Paths.same(String(_all[i]["path"]), path):
			return i
	return -1


func chips() -> Array[WorktreeChip]:
	var out: Array[WorktreeChip] = []
	for node: Node in _chips.get_children():
		if node is WorktreeChip and not node.is_queued_for_deletion():
			out.append(node as WorktreeChip)
	return out


## The path of chip `index` (0-based, in strip order), or "".
func path_at(index: int) -> String:
	return String(_worktrees[index]["path"]) if index >= 0 and index < _worktrees.size() else ""


func list_button() -> Button:
	return _list_button


## How many worktrees have no chip, as the button counts them (for tests).
func list_count() -> CountBadge:
	return _list_count


## The worktrees' wrapping chips (for tests).
func flow() -> ChipFlow:
	return _flow


## Whether a repository tab shows the strip for `worktrees` (rows of
## `RepoSession.worktrees()`): with more than one chip, or a worktree whose
## folder is missing. The main worktree alone hides it.
static func needed(worktrees: Array[Dictionary]) -> bool:
	var shown: Array[Dictionary] = _ordered(worktrees)
	if shown.size() > 1:
		return true
	for wt: Dictionary in shown:
		if bool(wt["prunable"]):
			return true
	return false


## Every worktree of `worktrees` in the list's order, for the repository
## saved under `key`: the main one, the pinned ones, then the others.
static func _ordered(worktrees: Array[Dictionary], key: String = "") -> Array[Dictionary]:
	var out: Array[Dictionary] = _default_order(worktrees)
	_arrange(out, key)
	return out


## Sorts `rows` (in the default order) by the order and pins saved under
## `key` (`AppCore.worktree_layout`, which keeps a worktree seen once in its
## place and puts new ones last, not pinned) and returns how many are pinned:
## the main worktree always is, and alone without a key.
static func _arrange(rows: Array[Dictionary], key: String) -> int:
	var linked: PackedStringArray = _linked_paths(rows)
	var mains: int = rows.size() - linked.size()
	# No rows: not read yet, not a repository that lost its worktrees.
	if key.is_empty() or rows.is_empty():
		return mains
	var layout: Dictionary = Core.worktree_layout(key, linked)
	var order: PackedStringArray = layout["order"]
	if order.size() != linked.size():
		return mains
	var by_path: Dictionary[String, Dictionary] = {}
	for wt: Dictionary in rows:
		by_path[String(wt["path"])] = wt
	for i: int in order.size():
		rows[mains + i] = by_path[order[i]]
	return mains + int(layout["pinned"])


## The main worktree first, then the linked ones by folder name, finished
## ones last (the order a repository's worktrees are first seen in).
static func _default_order(worktrees: Array[Dictionary]) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for wt: Dictionary in worktrees:
		if not bool(wt["bare"]):
			out.append(wt)
	out.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		if bool(a["is_main"]) != bool(b["is_main"]):
			return bool(a["is_main"])
		# Finished work goes last, so live worktrees come first.
		if StatusMarker.is_finished(a) != StatusMarker.is_finished(b):
			return StatusMarker.is_finished(b)
		return String(a["name"]).naturalnocasecmp_to(String(b["name"])) < 0)
	return out


static func _linked_paths(worktrees: Array[Dictionary]) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for wt: Dictionary in worktrees:
		if not bool(wt["is_main"]):
			out.append(String(wt["path"]))
	return out


# --- Pinning and moving -----------------------------------------------------------

## Whether the worktree at `path` is pinned (the main one always is).
func is_pinned(path: String) -> bool:
	var at: int = _index_of(path)
	return at >= 0 and at < _pinned


## Pins linked worktree `path` after the other pinned ones, or unpins it (it
## goes first among the others, its chip temporary while it is shown).
## Returns whether anything changed.
func set_pinned(path: String, on: bool) -> bool:
	var at: int = _index_of(path)
	if at < 0 or bool(_all[at]["is_main"]) or order_key.is_empty() or is_pinned(path) == on:
		return false
	_place(path, _all.size() if on else 0, on)
	return true


## The worktree at `from` moved to `to`: it keeps its place, its pin and its
## chip, whether the list shows it at `to` already or later.
func worktree_moved(from: String, to: String) -> void:
	if Paths.same(_temporary, from):
		_temporary = to
	_moving[from] = to
	if not order_key.is_empty():
		_settle_moves()


## Gives a worktree that moved the place and pin it had at its old folder,
## once the list has it at the new one alone, and shows the row again.
## Returns whether it did.
func _settle_moves() -> bool:
	for from: String in _moving.keys():
		var to: String = _moving[from]
		if _index_of(from) >= 0 or _index_of(to) < 0:
			continue
		_moving.erase(from)
		for path: String in _gone.keys():
			if Paths.same(path, from):
				var stood: Array = _gone[path]
				_gone.erase(path)
				_place(to, int(stood[0]), bool(stood[1]))
				return true
	return false


## Keeps the places of the linked worktrees the new list no longer has.
func _note_gone() -> void:
	for i: int in _listed.size():
		if _index_of(_listed[i]) < 0:
			_gone[_listed[i]] = [i, i < _listed_pins]
	_listed = _linked_paths(_all)
	_listed_pins = _pinned - (_all.size() - _listed.size())


## Moves linked worktree `path` to place `index` (counted without it) among
## the linked ones, pinned or not, and shows the row and the open list again.
func _place(path: String, index: int, pinned: bool) -> void:
	if order_key.is_empty():
		return
	Core.place_worktree(order_key, _linked_paths(_default_order(_given)), path, index, pinned)
	show_worktrees(_given, _selected)
	if _all_list.visible:
		_all_list.refill(_all, _selected, _pinned)


## Moves pinned linked worktree `path` to place `index` among them. Returns
## whether it moved.
func move_chip(path: String, index: int) -> bool:
	var linked: Array[WorktreeChip] = _pinned_chips()
	var from: int = _find_chip(linked, path)
	if from < 0 or order_key.is_empty():
		return false
	var to: int = clampi(index, 0, linked.size() - 1)
	if to == from:
		return false
	_place(path, to, true)
	return true


## Alt+Left/Right on `chip`: one place back or on among the pinned chips;
## Alt+Left on the temporary one pins it.
func _step_chip(chip: WorktreeChip, step: int) -> void:
	if chip.temporary:
		if step < 0:
			set_pinned(chip.path(), true)
		return
	var at: int = _pinned_chips().find(chip)
	if at >= 0:
		move_chip(chip.path(), at + step)


## The chips of the pinned linked worktrees, in the row's order (the main
## worktree's chip never moves).
func _pinned_chips() -> Array[WorktreeChip]:
	var out: Array[WorktreeChip] = []
	for chip: WorktreeChip in chips():
		if not chip.temporary and not bool(chip.worktree.get("is_main", false)):
			out.append(chip)
	return out


static func _find_chip(among: Array[WorktreeChip], path: String) -> int:
	for i: int in among.size():
		if Paths.same(among[i].path(), path):
			return i
	return -1


## Drag data for moving `chip` (a linked worktree's): `{kind, path,
## strip}`; a copy of the chip follows the pointer. The main worktree's
## chip doesn't move.
func _drag_chip(_at: Vector2, chip: WorktreeChip) -> Variant:
	if bool(chip.worktree.get("is_main", true)) or order_key.is_empty():
		return null
	chip.set_drag_preview(chip.drag_preview())
	return {"kind": DRAG_KIND, "path": chip.path(), "strip": self}


func _dragged_path(data: Variant) -> String:
	var drag: Dictionary = data as Dictionary if data is Dictionary else {}
	if String(drag.get("kind", "")) != DRAG_KIND or drag.get("strip") != self:
		return ""
	return String(drag.get("path", ""))


func _can_drop_on_chip(at: Vector2, data: Variant, chip: WorktreeChip) -> bool:
	# The temporary chip let go on itself stays temporary.
	if chip.temporary and Paths.same(chip.path(), _dragged_path(data)):
		_set_drop_bar(Rect2())
		return false
	return _can_drop_on_flow(chip.position + at, data)


func _drop_on_chip(at: Vector2, data: Variant, chip: WorktreeChip) -> void:
	_drop_on_flow(chip.position + at, data)


func _can_drop_on_flow(at: Vector2, data: Variant) -> bool:
	if _dragged_path(data).is_empty():
		return false
	var spot: Array = _drop_spot(at)
	_drop_before = int(spot[0])
	_set_drop_bar(spot[1] as Rect2)
	return true


func _drop_on_flow(at: Vector2, data: Variant) -> void:
	var path: String = _dragged_path(data)
	# The chip lands where the bar showed it would.
	var before: int = _drop_before if _drop_bar.has_area() else int(_drop_spot(at)[0])
	_set_drop_bar(Rect2())
	if path.is_empty():
		return
	var from: int = _find_chip(_pinned_chips(), path)
	if from < 0:
		# The temporary chip: dropping it among the pinned ones pins it.
		_place(path, before, true)
		return
	# Dropping before a chip after it lands one place earlier, once the
	# dragged chip has left its place.
	move_chip(path, before - 1 if before > from else before)


## Where a drop at `at` (in `_chips`) goes: `[index, bar]`, `index` being the
## pinned linked chip it goes before (their count for the end) and `bar` the
## rect of the bar drawn there. The line of chips under the pointer (else the
## nearest) is used; nothing goes before the main worktree or after the
## temporary chip.
func _drop_spot(at: Vector2) -> Array:
	var linked: Array[WorktreeChip] = _pinned_chips()
	var gap: float = float(_chips.get_theme_constant(&"h_separation"))
	var all: Array[WorktreeChip] = chips()
	if all.is_empty():
		return [0, Rect2()]
	if linked.is_empty():
		# After the main worktree, or first where there is none.
		var first: Rect2 = all[0].get_rect()
		var x: float = first.position.x if all[0].temporary else first.end.x + gap * 0.5 - 1.0
		return [0, Rect2(x, first.position.y, 2.0, first.size.y)]
	var end: Rect2 = linked[linked.size() - 1].get_rect()
	var at_end: Array = [linked.size(), Rect2(end.end.x + gap * 0.5 - 1.0, end.position.y, 2.0, end.size.y)]
	var last: WorktreeChip = all[all.size() - 1]
	if last.temporary and at.x >= last.position.x and at.y >= last.position.y:
		return at_end
	var line_top: float = INF
	var best: float = INF
	for chip: WorktreeChip in linked:
		var r: Rect2 = chip.get_rect()
		var distance: float = 0.0 if at.y >= r.position.y and at.y <= r.end.y \
				else minf(absf(at.y - r.position.y), absf(at.y - r.end.y))
		if distance < best:
			best = distance
			line_top = r.position.y
	var last_on_line: int = -1
	for i: int in linked.size():
		var r: Rect2 = linked[i].get_rect()
		if not is_equal_approx(r.position.y, line_top):
			continue
		last_on_line = i
		if at.x < r.get_center().x:
			return [i, Rect2(r.position.x - gap * 0.5 - 1.0, r.position.y, 2.0, r.size.y)]
	var line_end: Rect2 = linked[last_on_line].get_rect()
	return [last_on_line + 1, Rect2(line_end.end.x + gap * 0.5 - 1.0, line_end.position.y, 2.0, line_end.size.y)]


func _set_drop_bar(bar: Rect2) -> void:
	if not bar.has_area():
		_drop_before = -1
	if bar == _drop_bar:
		return
	_drop_bar = bar
	_chips.queue_redraw()


func _draw_drop_bar() -> void:
	if _drop_bar.has_area():
		_chips.draw_rect(_drop_bar, get_theme_color(&"drop_color", &"WorktreeStrip"))


## The drop bar being drawn (for tests): empty when nothing drops.
func drop_bar() -> Rect2:
	return _drop_bar


func _open_all_menu() -> void:
	_all_list.open_below(_list_button, _all, _selected, _pinned)


## Opens the worktree list with the focus in its filter (Worktree list).
func open_list() -> void:
	_open_all_menu()


## The list of every worktree (for tests).
func all_list() -> WorktreeListPopover:
	return _all_list

