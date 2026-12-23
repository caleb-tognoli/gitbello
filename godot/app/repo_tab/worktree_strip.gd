class_name WorktreeStrip
extends PanelContainer
## The row of worktree chips at the top of a repository tab (UX.md): a
## worktree icon that opens the worktree list (a filter, every worktree and
## the worktree actions), then the chips: the main worktree first (a home
## icon and its branch), then the linked ones in the repository's saved order
## (a new worktree goes last; see `_ordered`). Dragging a linked chip, or
## Alt+Left/Right on a focused one, moves it. The icon stays at the start of
## the first line; the chips wrap beside it, and past two lines they scroll
## vertically (`ChipFlow`).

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

var _row: HBoxContainer = HBoxContainer.new()
## Lines of chips shown before the strip scrolls.
const MAX_LINES: int = 2

## The repository's key (its main worktree), under which the chips' order is
## saved; "" keeps the default order.
var order_key: String = ""

var _flow: ChipFlow = ChipFlow.new()
## The worktrees' chips, which wrap.
var _chips: HFlowContainer = _flow.content()
## The worktree icon starting the row: lists every worktree.
var _list_button: Button = Button.new()
var _all_list: WorktreeListPopover = WorktreeListPopover.new()
var _worktrees: Array[Dictionary] = []
## The rows as `show_worktrees` got them, to show again after a move.
var _given: Array[Dictionary] = []
var _selected: String = ""
## Where a dragged chip would drop, in `_chips`' coordinates (a thin
## upright bar between two chips); empty when nothing drops.
var _drop_bar: Rect2 = Rect2()
## The linked chip the shown drop bar stands before (`_drop_spot`), or -1.
var _drop_before: int = -1
var _reveal_pending: bool = false
var _revealed_path: String = ""
var _revealed_layout: Array[Rect2] = []


func _ready() -> void:
	theme_type_variation = &"WorktreeStrip"
	add_child(_row)
	_flow.max_lines = MAX_LINES
	_flow.resized.connect(_queue_reveal)
	_flow.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_chips.sort_children.connect(_queue_reveal)
	_chips.draw.connect(_draw_drop_bar)
	_chips.set_drag_forwarding(Callable(), _can_drop_on_flow, _drop_on_flow)
	_list_button.icon = AppTheme.icon(&"GitWorktree")
	_list_button.theme_type_variation = &"WorktreeRowIcon"
	_list_button.focus_mode = Control.FOCUS_ALL
	_list_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	# On the first line when the chips wrap.
	_list_button.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	_list_button.pressed.connect(_open_all_menu)
	_row.add_child(_list_button)
	_row.add_child(_flow)
	_update_tooltips()
	add_child(_all_list)
	_all_list.chosen.connect(func(path: String) -> void: worktree_chosen.emit(path))
	_all_list.menu_requested.connect(func(wt: Dictionary, at: Vector2) -> void: list_menu_requested.emit(wt, at))
	_all_list.delete_requested.connect(func(wt: Dictionary) -> void: list_delete_requested.emit(wt))
	_all_list.new_requested.connect(func(branch: String) -> void: new_worktree_requested.emit(branch))


func _notification(what: int) -> void:
	if what == NOTIFICATION_DRAG_END:
		_set_drop_bar(Rect2())
	elif what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_update_tooltips()
		if _all_list.visible:
			_open_all_menu()


func _update_tooltips() -> void:
	_list_button.tooltip_text = tr("Worktrees")


## Shows `worktrees` (rows of `RepoSession.worktrees()`) with `selected_path`'s
## chip selected.
func show_worktrees(worktrees: Array[Dictionary], selected_path: String) -> void:
	var focused: WorktreeChip = get_viewport().gui_get_focus_owner() as WorktreeChip
	var focused_path: String = focused.path() if focused != null and focused.get_parent() == _chips else ""
	_given = worktrees
	_worktrees = _ordered(worktrees, order_key)
	_selected = selected_path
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
			chip.set_drag_forwarding(_drag_chip.bind(chip), _can_drop_on_chip.bind(chip), _drop_on_chip.bind(chip))
		if chip.get_parent() == null:
			_chips.add_child(chip)
		_chips.move_child(chip, i)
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
	_queue_reveal()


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


## Whether the chips take more than `MAX_LINES` lines (the strip then
## scrolls).
func overflows() -> bool:
	return _flow.overflows()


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


## The main worktree first, then the linked ones: in the order saved under
## `key` (a repository's main worktree; `AppCore.worktree_order`, which
## keeps a worktree seen once in its place and puts new ones last), else by
## folder name, finished ones last.
static func _ordered(worktrees: Array[Dictionary], key: String = "") -> Array[Dictionary]:
	var out: Array[Dictionary] = _default_order(worktrees)
	if key.is_empty() or out.size() < 2:
		return out
	var linked: PackedStringArray = _linked_paths(out)
	var by_path: Dictionary[String, Dictionary] = {}
	for wt: Dictionary in out:
		by_path[String(wt["path"])] = wt
	var ordered: Array[Dictionary] = []
	for wt: Dictionary in out:
		if bool(wt["is_main"]):
			ordered.append(wt)
	for path: String in Core.worktree_order(key, linked):
		if by_path.has(path):
			ordered.append(by_path[path])
	return ordered if ordered.size() == out.size() else out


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


# --- Moving chips ---------------------------------------------------------------

## Moves linked worktree `path` to place `index` among the linked chips and
## shows the strip again in the new order. Returns whether it moved.
func move_chip(path: String, index: int) -> bool:
	var linked: Array[WorktreeChip] = _linked_chips()
	var from: int = -1
	for i: int in linked.size():
		if Paths.same(linked[i].path(), path):
			from = i
	if from < 0 or order_key.is_empty():
		return false
	var to: int = clampi(index, 0, linked.size() - 1)
	if to == from:
		return false
	Core.move_in_worktree_order(order_key, _linked_paths(_default_order(_given)), path, to)
	show_worktrees(_given, _selected)
	return true


## Alt+Left/Right on `chip`: one place back or on among the linked chips.
func _step_chip(chip: WorktreeChip, step: int) -> void:
	var linked: Array[WorktreeChip] = _linked_chips()
	var at: int = linked.find(chip)
	if at >= 0:
		move_chip(chip.path(), at + step)


## The chips of the linked worktrees, in strip order (the main worktree's
## chip never moves).
func _linked_chips() -> Array[WorktreeChip]:
	var out: Array[WorktreeChip] = []
	for chip: WorktreeChip in chips():
		if not bool(chip.worktree.get("is_main", false)):
			out.append(chip)
	return out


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
	var linked: Array[WorktreeChip] = _linked_chips()
	var from: int = -1
	for i: int in linked.size():
		if Paths.same(linked[i].path(), path):
			from = i
	if from < 0:
		return
	# Dropping before a chip after it lands one place earlier, once the
	# dragged chip has left its place.
	move_chip(path, before - 1 if before > from else before)


## Where a drop at `at` (in `_chips`) goes: `[index, bar]`, `index` being the
## linked chip it goes before (the count of linked chips for the end) and
## `bar` the rect of the bar drawn there. The line of chips under the pointer
## (else the nearest) is used; nothing goes before the main worktree.
func _drop_spot(at: Vector2) -> Array:
	var linked: Array[WorktreeChip] = _linked_chips()
	if linked.is_empty():
		return [0, Rect2()]
	var gap: float = float(_chips.get_theme_constant(&"h_separation"))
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
	var end: Rect2 = linked[last_on_line].get_rect()
	return [last_on_line + 1, Rect2(end.end.x + gap * 0.5 - 1.0, end.position.y, 2.0, end.size.y)]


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


func _queue_reveal() -> void:
	if _reveal_pending or not is_inside_tree():
		return
	_reveal_pending = true
	await get_tree().process_frame
	await get_tree().process_frame
	_reveal_pending = false
	var layout: Array[Rect2] = [Rect2(Vector2.ZERO, _flow.size)]
	var selected_chip: WorktreeChip = null
	for chip: WorktreeChip in chips():
		layout.append(chip.get_rect())
		if Paths.same(chip.path(), _selected):
			selected_chip = chip
	if selected_chip != null:
		layout.append(selected_chip.get_rect())
	if Paths.same(_revealed_path, _selected) and layout == _revealed_layout:
		return
	_revealed_path = _selected
	_revealed_layout = layout
	if selected_chip == null:
		return
	_flow.reveal(selected_chip)


func _open_all_menu() -> void:
	_all_list.open_below(_list_button, _worktrees, _selected)


## Opens the worktree list with the focus in its filter (Worktree list).
func open_list() -> void:
	_open_all_menu()


## The list of every worktree (for tests).
func all_list() -> WorktreeListPopover:
	return _all_list

