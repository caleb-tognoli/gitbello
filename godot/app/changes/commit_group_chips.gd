class_name CommitGroupChips
extends PanelContainer
## The commit groups over the Changes list (ARCHITECTURE §3.10): a chip per
## group in commit order, then the muted Ungrouped chip while some lines
## belong to no group. No chips under two groups, and none (the groups are
## kept) while amending or finishing a merge, cherry-pick or rebase. A click
## picks a group's view (the list and diff show its lines, the commit box
## its message) or Ungrouped's (the box greyed); right-click or the menu
## key opens its menu; dragging a chip reorders the groups. It also keeps
## the groups saved per worktree: put back once the session's first status
## is read, saved a moment after they change.

## A chip's menu was asked for; `group` is a row of
## `RepoSession.commit_groups()`, `at` on the screen.
signal menu_requested(group: Dictionary, at: Vector2)
## The Ungrouped chip was picked or left.
signal ungrouped_changed(picked: bool)
## A group was picked (the commit box takes its message now, before
## `selection_changed` arrives).
signal group_picked()

const THEME_TYPE: StringName = &"CommitGroupChips"
## Seconds after a change before the groups are saved.
const SAVE_DELAY: float = 1.0

var session: RepoSession = null:
	set = set_session

var _flow: ChipFlow = ChipFlow.new()
var _groups: Array[Dictionary] = []
## What no group holds (`RepoSession.ungrouped_counts()`).
var _ungrouped: Dictionary = {}
var _ungrouped_picked: bool = false
var _save_timer: Timer = Timer.new()
var _drop_bar: Rect2 = Rect2()
var _drop_before: int = -1


func _ready() -> void:
	theme_type_variation = THEME_TYPE
	focus_mode = Control.FOCUS_ALL
	add_child(_flow)
	_flow.max_lines = get_theme_constant(&"max_lines", THEME_TYPE)
	_flow.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_flow.content().set_drag_forwarding(Callable(), _can_drop_on_flow, _drop_on_flow)
	_save_timer.one_shot = true
	_save_timer.wait_time = SAVE_DELAY
	_save_timer.timeout.connect(save_now)
	add_child(_save_timer)
	focus_entered.connect(_update_focus)
	focus_exited.connect(_update_focus)
	hide()
	refresh()


func _exit_tree() -> void:
	if not _save_timer.is_stopped():
		save_now()


func _notification(what: int) -> void:
	if what == NOTIFICATION_DRAG_END:
		_set_drop_bar(Rect2())


func set_session(value: RepoSession) -> void:
	if value == session:
		return
	if session != null:
		if not _save_timer.is_stopped():
			save_now()
		session.status_changed.disconnect(_on_status_changed)
		session.selection_changed.disconnect(_on_selection_changed)
		session.operation_changed.disconnect(refresh)
		session.job_finished.disconnect(_on_job_finished)
	session = value
	_ungrouped_picked = false
	_ungrouped = {}
	if session != null:
		session.status_changed.connect(_on_status_changed)
		session.selection_changed.connect(_on_selection_changed)
		session.operation_changed.connect(refresh)
		session.job_finished.connect(_on_job_finished)
		_restore()
	refresh()


## The chips, in order (the Ungrouped chip last when it shows).
func chips() -> Array[CommitGroupChip]:
	var out: Array[CommitGroupChip] = []
	if not is_node_ready():
		return out
	for child: Node in _flow.content().get_children():
		var chip: CommitGroupChip = child as CommitGroupChip
		if chip != null and not chip.is_queued_for_deletion():
			out.append(chip)
	return out


## The groups shown (rows of `RepoSession.commit_groups()`).
func groups() -> Array[Dictionary]:
	return _groups


## Whether the Ungrouped chip is picked (the commit box is greyed).
func is_ungrouped_picked() -> bool:
	return _ungrouped_picked and visible


func flow() -> ChipFlow:
	return _flow


## Picks group `id`'s view, or Ungrouped's when `id` is -1.
func pick(id: int) -> void:
	if session == null:
		return
	if id < 0:
		if _ungrouped_count() > 0 and not _ungrouped_picked and session.show_commit_group_view(-1):
			_set_ungrouped_picked(true)
			_update_selection()
		return
	session.show_commit_group_view(id)
	_set_ungrouped_picked(false)
	group_picked.emit()
	_update_selection()


func _ungrouped_count() -> int:
	return int(_ungrouped.get("files", 0))


func _set_ungrouped_picked(picked: bool) -> void:
	if picked != _ungrouped_picked:
		_ungrouped_picked = picked
		ungrouped_changed.emit(picked)


## Puts the saved groups back once the session's first status is read.
func _restore() -> void:
	if session != null and session.has_status():
		Core.restore_commit_groups(session)


## Saves the groups now (with one group, removes the saved ones).
func save_now() -> void:
	_save_timer.stop()
	if session == null:
		return
	var error: String = Core.save_commit_groups(session)
	if not error.is_empty():
		push_warning("Could not save the commit groups: %s" % error)


## Saves the groups a moment from now.
func save_soon() -> void:
	if session != null:
		_save_timer.start()


func _on_status_changed() -> void:
	_restore()
	refresh()


## A run that lands, stops or is undone is saved at once.
func _on_job_finished(_job: int, label: String, _ok: bool, _error: Dictionary) -> void:
	if label in ["commit", "undo commit groups"]:
		save_now()


func _on_selection_changed() -> void:
	save_soon()
	refresh()


## Rebuilds the chips from the session.
func refresh() -> void:
	if not is_node_ready():
		return
	var shown: bool = session != null and session.is_ready() and not session.commit_groups_hidden()
	_groups = session.commit_groups() if shown else ([] as Array[Dictionary])
	_ungrouped = session.ungrouped_counts() if shown and not _groups.is_empty() else {}
	shown = shown and not _groups.is_empty()
	# Core falls back to the selected group's view when Ungrouped empties.
	_set_ungrouped_picked(shown and bool(session.commit_group_view().get("ungrouped", false)))
	visible = shown
	var existing: Array[CommitGroupChip] = chips()
	var count: int = _groups.size() + (1 if _ungrouped_count() > 0 else 0)
	for i: int in count:
		var chip: CommitGroupChip = existing[i] if i < existing.size() else null
		if chip == null:
			chip = CommitGroupChip.new()
			chip.row = self
			chip.clicked.connect(_on_chip_clicked.bind(chip))
			chip.set_drag_forwarding(chip.drag_data, _can_drop_on_chip.bind(chip), _drop_on_chip.bind(chip))
			_flow.content().add_child(chip)
		if i < _groups.size():
			chip.set_group(_groups[i])
		else:
			chip.set_group({}, _ungrouped)
	for i: int in range(count, existing.size()):
		existing[i].queue_free()
	_update_selection()


func _update_selection() -> void:
	for chip: CommitGroupChip in chips():
		chip.selected = chip.is_ungrouped() == _ungrouped_picked \
				and (chip.is_ungrouped() or bool(chip.group.get("selected", false)))
	_update_focus()


func _update_focus() -> void:
	for chip: CommitGroupChip in chips():
		chip.focused = has_focus()


func _selected_chip() -> CommitGroupChip:
	for chip: CommitGroupChip in chips():
		if chip.selected:
			return chip
	return null


func _on_chip_clicked(button: MouseButton, at: Vector2, chip: CommitGroupChip) -> void:
	grab_focus()
	pick(chip.id())
	if button == MOUSE_BUTTON_RIGHT and not chip.is_ungrouped():
		menu_requested.emit(chip.group, at)


## Left and Right pick the next chip; the menu key and Shift+F10 open the
## picked group's menu.
func _gui_input(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key == null or not key.pressed:
		return
	var all: Array[CommitGroupChip] = chips()
	var current: CommitGroupChip = _selected_chip()
	var at: int = all.find(current)
	if event.is_action_pressed("ui_left", true) or event.is_action_pressed("ui_right", true):
		var step: int = -1 if event.is_action_pressed("ui_left", true) else 1
		var next: int = clampi(at + step, 0, all.size() - 1)
		if next != at and next >= 0:
			pick(all[next].id())
			_flow.reveal(all[next])
		accept_event()
	elif key.keycode == KEY_MENU or (key.keycode == KEY_F10 and key.shift_pressed):
		if current != null and not current.is_ungrouped():
			menu_requested.emit(current.group, current.get_screen_position() + Vector2(0.0, current.size.y))
		accept_event()


# --- Reordering by drag ---------------------------------------------------------

func _dragged_id(data: Variant) -> int:
	var drag: Dictionary = data as Dictionary if data is Dictionary else {}
	if String(drag.get("kind", "")) != CommitGroupChip.DRAG_KIND or drag.get("row") != self:
		return -1
	return int(drag.get("id", -1))


func _can_drop_on_chip(at: Vector2, data: Variant, chip: CommitGroupChip) -> bool:
	return _can_drop_on_flow(chip.position + at, data)


func _drop_on_chip(at: Vector2, data: Variant, chip: CommitGroupChip) -> void:
	_drop_on_flow(chip.position + at, data)


func _can_drop_on_flow(at: Vector2, data: Variant) -> bool:
	if _dragged_id(data) < 0:
		return false
	var spot: Array = _drop_spot(at)
	_drop_before = int(spot[0])
	_set_drop_bar(spot[1] as Rect2)
	return true


func _drop_on_flow(at: Vector2, data: Variant) -> void:
	var id: int = _dragged_id(data)
	var before: int = _drop_before if _drop_bar.has_area() else int(_drop_spot(at)[0])
	_set_drop_bar(Rect2())
	if id < 0:
		return
	var from: int = -1
	for i: int in _groups.size():
		if int(_groups[i]["id"]) == id:
			from = i
	if from < 0:
		return
	# Dropping before a chip after it lands one place earlier, once the
	# dragged chip has left its place.
	move_group(id, before - 1 if before > from else before)


## Moves group `id` to position `to`.
func move_group(id: int, to: int) -> void:
	if session != null and session.move_commit_group(id, to):
		save_now()


## Where a drop at `at` (in the flow's content) goes: `[index, bar]`, `index`
## being the group chip it goes before (the group count for the end) and
## `bar` the rect of the bar drawn there, on the line under the pointer
## (else the nearest).
func _drop_spot(at: Vector2) -> Array:
	var group_chips: Array[CommitGroupChip] = []
	for chip: CommitGroupChip in chips():
		if not chip.is_ungrouped():
			group_chips.append(chip)
	if group_chips.is_empty():
		return [0, Rect2()]
	var gap: float = float(_flow.content().get_theme_constant(&"h_separation"))
	var line_top: float = INF
	var best: float = INF
	for chip: CommitGroupChip in group_chips:
		var r: Rect2 = chip.get_rect()
		var distance: float = 0.0 if at.y >= r.position.y and at.y <= r.end.y \
				else minf(absf(at.y - r.position.y), absf(at.y - r.end.y))
		if distance < best:
			best = distance
			line_top = r.position.y
	var last_on_line: int = -1
	for i: int in group_chips.size():
		var r: Rect2 = group_chips[i].get_rect()
		if not is_equal_approx(r.position.y, line_top):
			continue
		last_on_line = i
		if at.x < r.get_center().x:
			return [i, _bar_at(r.position.x - gap * 0.5, r)]
	var end: Rect2 = group_chips[last_on_line].get_rect()
	return [last_on_line + 1, _bar_at(end.end.x + gap * 0.5, end)]


## The drop bar centred on `x` beside `chip`, in the chips' coordinates.
## It is drawn on the row's panel, so before the first chip it shows in the
## row's margin.
func _bar_at(x: float, chip: Rect2) -> Rect2:
	return Rect2(x - 1.0, chip.position.y, 2.0, chip.size.y)


func _set_drop_bar(bar: Rect2) -> void:
	if not bar.has_area():
		_drop_before = -1
	if bar == _drop_bar:
		return
	_drop_bar = bar
	queue_redraw()


func _draw() -> void:
	if _drop_bar.has_area():
		var shift: Vector2 = _flow.content().get_global_rect().position - get_global_rect().position
		draw_rect(Rect2(_drop_bar.position + shift, _drop_bar.size), get_theme_color(&"drop_color", THEME_TYPE))


## The drop bar being drawn (for tests): empty when nothing drops.
func drop_bar() -> Rect2:
	return _drop_bar
