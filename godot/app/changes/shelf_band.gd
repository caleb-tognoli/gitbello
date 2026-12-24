class_name ShelfBand
extends VBoxContainer
## The Shelves view's band (UX.md Shelves view): a filter bar with Restore,
## Discard and ⋯ for the selected shelf at its right end, over one row per
## branch that has shelves (the current branch first, then by newest shelf,
## "No branch" last), each a branch name in an aligned column and the
## branch's shelves as chips, newest first, wrapping onto as many lines as
## they need under its name (`ChipFlow`). The band shows `MAX_LINES` lines
## of chips at most and scrolls past them. A branch with no local branch of
## its name is struck through. The band holds the keyboard focus and the
## selection: Left and Right move along a row, Up and Down to the nearest
## chip on the line above or below, Enter or Down from the last line hand
## over to the files, F2 renames in place. A chip dragged
## onto the row of another branch that exists asks to move there; the band
## scrolls while the drag is near its top or bottom edge.

signal shelf_selected(shelf: Dictionary)
## A chip's menu; `at` is on the screen.
signal menu_requested(shelf: Dictionary, at: Vector2)
## Right-click on a row's branch name; `branch` is "" for "No branch".
signal row_menu_requested(branch: String, at: Vector2)
## The ⋯ button, to open `more_items` below `at` (on the screen).
signal more_requested(at: Vector2)
## Restore's ▾, to open `restore_items` below `at` (on the screen).
signal restore_menu_requested(at: Vector2)
## A name typed in place: not empty, and not the shelf's name.
signal rename_requested(shelf: Dictionary, name: String)
## Enter on a chip, or Down from the last row: focus the shelf's files.
signal files_requested()
## A chip was dropped on another branch's row (see `can_drop_on`).
signal move_requested(shelf: Dictionary, branch: String)

const THEME_TYPE: StringName = &"ShelfBand"
## Lines of chips shown before the band scrolls.
const MAX_LINES: int = 4
## Pixels per second the band scrolls at its edge while a chip is dragged.
const AUTOSCROLL_SPEED: float = 600.0

## The ⋯ menu's actions, in order (`&""` is a separator).
var more_items: Array[StringName] = [&"shelf.rename", &"", &"shelf.cleanup", &"shelf.undo_discard"]
## Restore's ▾ menu's actions.
var restore_items: Array[StringName] = [&"shelf.restore_new_worktree"]
## Unix seconds the chips count their age to; 0 for now (tests).
var now: int = 0


## A branch name drawn struck through when `struck` (a branch that is gone).
class StruckLabel:
	extends Label
	var struck: bool = false:
		set(value):
			struck = value
			queue_redraw()

	func _draw() -> void:
		if not struck or text.is_empty():
			return
		var font: Font = get_theme_font(&"font")
		var font_size: int = get_theme_font_size(&"font_size")
		var width: float = minf(font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1.0, font_size).x, size.x)
		var y: float = roundf(size.y / 2.0) + 0.5
		draw_line(Vector2(0.0, y), Vector2(width, y), get_theme_color(&"font_color"), 1.0)


var _shelves: Array[Dictionary] = []
var _branch: String = ""
var _remote_branches: PackedStringArray = PackedStringArray()
var _selected_oid: String = ""
var _replacement_oid: String = ""
## The shelf to select once the stash list has it (`show_shelf`).
var _wanted_oid: String = ""
## The rows shown: `{branch, shelves, gone}`, in order.
var _shown_rows: Array[Dictionary] = []
var _row_nodes: Array[HBoxContainer] = []
## Each row's chips, as `_row_nodes`.
var _row_flows: Array[ChipFlow] = []
## A height fit waits for the rows' layout.
var _fit_pending: bool = false
var _chips: Dictionary[String, ShelfChip] = {}
## What the shown rows were built from, to skip rebuilding the same.
var _built: String = ""
## A rebuild waits while a chip's name is edited.
var _rebuild_after_edit: bool = false
var _empty: EmptyState = null
## Holds `_empty` with room above it.
var _empty_margin: MarginContainer = null
## The row a dragged chip is over and would move to, or null.
var _drop_row: HBoxContainer = null
## Where the pointer is during a chip's drag (viewport coordinates), from
## its motion events.
var _drag_pointer: Vector2 = Vector2(-1.0, -1.0)

@onready var _filter: FilterField = %ShelfFilter
@onready var _restore: SplitButton = %RestoreShelf
@onready var _discard: Button = %DiscardShelf
@onready var _more: Button = %ShelfMore
@onready var _band: PanelContainer = %Band
@onready var _scroll: ScrollContainer = %ShelfRows
@onready var _rows: VBoxContainer = %Rows


func _ready() -> void:
	focus_mode = Control.FOCUS_ALL
	focus_entered.connect(_update_focus)
	focus_exited.connect(_update_focus)
	_empty = EmptyState.create_compact()
	# Room above the icon, to match the room under the title.
	_empty_margin = MarginContainer.new()
	_empty_margin.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_empty_margin.add_theme_constant_override(&"margin_top",
			_band.get_theme_constant(&"empty_margin_top", &"ShelfBand"))
	_empty_margin.add_child(_empty)
	_empty_margin.hide()
	(_band.get_child(0) as Control).add_child(_empty_margin)
	_filter.changed.connect(_rebuild)
	_filter.done.connect(focus_band)
	_filter.submitted.connect(func(_backwards: bool) -> void: focus_band())
	_restore.pressed.connect(func() -> void: Actions.run_action(&"shelf.restore", _restore))
	_restore.menu_requested.connect(func() -> void:
		restore_menu_requested.emit(_restore.get_screen_position() + Vector2(0.0, _restore.size.y)))
	_discard.pressed.connect(func() -> void: Actions.run_action(&"shelf.discard", _discard))
	_more.pressed.connect(func() -> void:
		more_requested.emit(_more.get_screen_position() + Vector2(0.0, _more.size.y)))
	_scroll.gui_input.connect(_on_band_click)
	set_process(false)
	set_process_input(false)
	_apply_theme()
	_rebuild()


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_DRAG_BEGIN:
		var dragging: bool = _dragged_shelf(get_viewport().gui_get_drag_data()) != null
		_drag_pointer = get_viewport().get_mouse_position()
		set_process(dragging)
		set_process_input(dragging)
	elif what == NOTIFICATION_DRAG_END:
		set_process(false)
		set_process_input(false)
		_set_drop_row(null)
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
		_built = ""
		_rebuild.call_deferred()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_built = ""
		_rebuild()


func _apply_theme() -> void:
	_restore.icon = Actions.icon(&"shelf.restore")
	_discard.icon = Actions.icon(&"shelf.discard")
	_more.icon = AppTheme.icon(&"More")
	_rows.add_theme_constant_override(&"separation", get_theme_constant(&"row_separation", THEME_TYPE))


# --- Data -----------------------------------------------------------------------

## Shows `shelves` (newest first, `RepoSession.shelves()`) with `branch`
## checked out; `remote_branches` (`origin/x`) say where a gone branch
## still is.
func show_shelves(shelves: Array[Dictionary], branch: String,
		remote_branches: PackedStringArray = PackedStringArray()) -> void:
	_shelves = shelves
	_branch = branch
	_remote_branches = remote_branches
	_rebuild()


func shelf_count() -> int:
	return _shelves.size()


## The shelves of the branch checked out.
func own_shelves() -> Array[Dictionary]:
	var own: Array[Dictionary] = []
	for shelf: Dictionary in _shelves:
		if not _branch.is_empty() and String(shelf["branch"]) == _branch:
			own.append(shelf)
	return own


## The selected shelf, or {} (none, or the filter hides it).
func selected_shelf() -> Dictionary:
	var selected: ShelfChip = _chips.get(_selected_oid) as ShelfChip
	return selected.shelf if selected != null else {}


func has_selection() -> bool:
	return not selected_shelf().is_empty()


## A rename's new commit arrives before the stash list that holds it.
func replace_shelf(old_oid: String, new_oid: String) -> void:
	if _selected_oid == old_oid:
		_replacement_oid = new_oid


## Selects the chip of `oid` and scrolls it into view; false when no chip
## shows it.
func select_shelf(oid: String) -> bool:
	if not _chips.has(oid):
		return false
	_select(oid)
	reveal_selection()
	return true


## Selects shelf `oid` and scrolls it into view, as soon as the list has it
## (a shelf just made arrives with the next stash list), without the filter
## when that hides it.
func show_shelf(oid: String) -> void:
	_wanted_oid = oid
	if _filter.text().is_empty():
		_rebuild()
	else:
		_filter.set_text("")


# --- What shows (tests, and the later Move to branch drag) ---------------------

## The branches of the rows shown, in order ("" for "No branch").
func row_branches() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Dictionary in _shown_rows:
		out.append(String(row["branch"]))
	return out


## Whether `branch`'s row shows a branch that is gone (no local branch).
func row_gone(branch: String) -> bool:
	var index: int = row_branches().find(branch)
	return index >= 0 and bool(_shown_rows[index]["gone"])


## The row of `branch` (its name, then its `ChipFlow` of chips), or null.
func row_control(branch: String) -> HBoxContainer:
	var index: int = row_branches().find(branch)
	return _row_nodes[index] if index >= 0 else null


## The branch-name label of `branch`'s row, or null.
func row_label(branch: String) -> StruckLabel:
	var row: HBoxContainer = row_control(branch)
	return row.get_child(0).get_child(1) as StruckLabel if row != null else null


## The chips of `branch`'s row, in order.
func chips(branch: String) -> Array[ShelfChip]:
	var out: Array[ShelfChip] = []
	var index: int = row_branches().find(branch)
	if index < 0:
		return out
	for child: Node in _row_flows[index].content().get_children():
		out.append(child as ShelfChip)
	return out


func chip(oid: String) -> ShelfChip:
	return _chips.get(oid) as ShelfChip


## The shown shelves' names, row by row.
func row_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Dictionary in _shown_rows:
		for shelf: Dictionary in row["shelves"]:
			out.append(String(shelf["name"]))
	return out


## The band's vertical scroller (it autoscrolls a drag near its edges).
func rows_scroll() -> ScrollContainer:
	return _scroll


func filter_field() -> FilterField:
	return _filter


func restore_button() -> SplitButton:
	return _restore


func discard_button() -> Button:
	return _discard


func more_button() -> Button:
	return _more


func empty_state() -> EmptyState:
	return _empty


func focus_filter() -> void:
	_filter.focus_text()


func focus_band() -> void:
	grab_focus()


## Scrolls the selected chip into view: its row in the band, then the chip
## when the row is taller than the band (`list.reveal_selection`, K).
func reveal_selection() -> bool:
	var selected: ShelfChip = chip(_selected_oid)
	if selected == null:
		return false
	var row: int = _row_of(_selected_oid)
	_scroll.ensure_control_visible(_row_nodes[row])
	_scroll.ensure_control_visible(selected)
	return true


# --- Building -------------------------------------------------------------------

## The rows to show for the filter: `{branch, shelves, gone}`; the branch's
## shelves newest first by their time (a re-stored shelf keeps its place).
func _rows_for(query: String) -> Array[Dictionary]:
	var by_branch: Dictionary[String, Array] = {}
	var order: Dictionary[String, int] = {}
	for index: int in _shelves.size():
		var shelf: Dictionary = _shelves[index]
		var branch: String = String(shelf["branch"])
		if not query.is_empty() and not String(shelf["name"]).to_lower().contains(query) \
				and not branch.to_lower().contains(query):
			continue
		if not by_branch.has(branch):
			by_branch[branch] = []
		by_branch[branch].append(shelf)
		order[String(shelf["oid"])] = index
	var rows: Array[Dictionary] = []
	for branch: String in by_branch:
		var list: Array[Dictionary] = []
		list.assign(by_branch[branch])
		list.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
			if int(a["time"]) != int(b["time"]):
				return int(a["time"]) > int(b["time"])
			return order[String(a["oid"])] < order[String(b["oid"])])
		rows.append({"branch": branch, "shelves": list,
				"gone": not branch.is_empty() and not bool(list[0].get("branch_exists", true))})
	rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var rank_a: int = _rank(String(a["branch"]))
		var rank_b: int = _rank(String(b["branch"]))
		if rank_a != rank_b:
			return rank_a < rank_b
		var newest_a: int = int((a["shelves"] as Array)[0]["time"])
		var newest_b: int = int((b["shelves"] as Array)[0]["time"])
		if newest_a != newest_b:
			return newest_a > newest_b
		return String(a["branch"]) < String(b["branch"]))
	return rows


## Current branch first, "No branch" last, the rest between.
func _rank(branch: String) -> int:
	if branch.is_empty():
		return 2
	return 0 if branch == _branch else 1


func _rebuild() -> void:
	if not is_node_ready():
		return
	if _editing() != null:
		_rebuild_after_edit = true
		return
	if not _replacement_oid.is_empty():
		for shelf: Dictionary in _shelves:
			if String(shelf["oid"]) == _replacement_oid:
				_selected_oid = _replacement_oid
				_replacement_oid = ""
				break
	var arrived: bool = not _wanted_oid.is_empty() and _shelves.any(func(shelf: Dictionary) -> bool:
		return String(shelf["oid"]) == _wanted_oid)
	if arrived:
		_selected_oid = _wanted_oid
		_wanted_oid = ""
	var query: String = _filter.text().strip_edges().to_lower()
	var rows: Array[Dictionary] = _rows_for(query)
	var key: String = var_to_str([rows, _branch, _remote_branches, now])
	if key != _built:
		_built = key
		_build(rows)
	_update_empty(query)
	if not _chips.has(_selected_oid):
		_selected_oid = String((rows[0]["shelves"] as Array)[0]["oid"]) if not rows.is_empty() else ""
	_select(_selected_oid)
	# New rows are laid out by the next frame.
	if arrived and not get_tree().process_frame.is_connected(reveal_selection):
		get_tree().process_frame.connect(reveal_selection, CONNECT_ONE_SHOT)


func _build(rows: Array[Dictionary]) -> void:
	var scroll: int = _scroll.scroll_vertical
	for node: HBoxContainer in _row_nodes:
		_rows.remove_child(node)
		node.queue_free()
	_row_nodes.clear()
	_row_flows.clear()
	_chips.clear()
	_shown_rows = rows
	var label_width: float = 0.0
	for row: Dictionary in rows:
		var node: HBoxContainer = _make_row(row)
		_rows.add_child(node)
		_row_nodes.append(node)
		_forward_drops(node, String(row["branch"]))
		label_width = maxf(label_width, _natural_width(node.get_child(0) as HBoxContainer))
	label_width = minf(label_width, float(get_theme_constant(&"label_width", THEME_TYPE)))
	for node: HBoxContainer in _row_nodes:
		var label: HBoxContainer = node.get_child(0) as HBoxContainer
		label.custom_minimum_size.x = label_width
		# As tall as a line of chips, so the name lines up with the first.
		var first: Control = (node.get_child(1) as ChipFlow).content().get_child(0) as Control
		label.custom_minimum_size.y = first.get_combined_minimum_size().y
		var text: StruckLabel = label.get_child(1) as StruckLabel
		text.clip_text = true
		text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_fit_height()
	_scroll.scroll_vertical = scroll


## A row label's width with its whole name: icon, gap and text (a label
## that ellipsizes reports almost no minimum width).
func _natural_width(label: HBoxContainer) -> float:
	var icon: Control = label.get_child(0) as Control
	var text: Label = label.get_child(1) as Label
	var font: Font = text.get_theme_font(&"font")
	var width: float = font.get_string_size(text.text, HORIZONTAL_ALIGNMENT_LEFT, -1.0,
			text.get_theme_font_size(&"font_size")).x
	return ceilf(icon.get_combined_minimum_size().x + float(label.get_theme_constant(&"separation")) + width + 1.0)


func _make_row(row: Dictionary) -> HBoxContainer:
	var branch: String = String(row["branch"])
	var gone: bool = bool(row["gone"])
	var node: HBoxContainer = HBoxContainer.new()
	node.theme_type_variation = &"ShelfBandRow"
	node.draw.connect(func() -> void:
		if node == _drop_row:
			node.draw_style_box(get_theme_stylebox(&"drop", THEME_TYPE), Rect2(Vector2.ZERO, node.size)))
	var label: HBoxContainer = HBoxContainer.new()
	label.theme_type_variation = &"ShelfRowLabel"
	# Beside the first line of chips when they wrap.
	label.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	label.mouse_filter = Control.MOUSE_FILTER_STOP
	label.tooltip_text = _row_tooltip(branch, gone, (row["shelves"] as Array).size())
	label.gui_input.connect(_on_label_input.bind(branch, label))
	var icon: TextureRect = TextureRect.new()
	icon.texture = AppTheme.icon(&"GitBranch")
	icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var text: StruckLabel = StruckLabel.new()
	text.text = branch if not branch.is_empty() else tr("No branch")
	text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	text.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	text.mouse_filter = Control.MOUSE_FILTER_IGNORE
	text.struck = gone
	var style: StringName = &"ShelfRowName"
	if branch.is_empty() or gone:
		style = &"ShelfRowNameMuted"
	elif branch == _branch:
		style = &"ShelfRowNameCurrent"
	text.theme_type_variation = style
	icon.self_modulate = Color(1, 1, 1, 0.5) if style == &"ShelfRowNameMuted" else Color.WHITE
	label.add_child(icon)
	label.add_child(text)
	node.add_child(label)
	var chips_row: ChipFlow = ChipFlow.new()
	chips_row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var gap: int = get_theme_constant(&"chip_separation", THEME_TYPE)
	chips_row.content().add_theme_constant_override(&"h_separation", gap)
	chips_row.content().add_theme_constant_override(&"v_separation", gap)
	chips_row.content().sort_children.connect(_queue_fit)
	for shelf: Dictionary in row["shelves"]:
		var item: ShelfChip = ShelfChip.new()
		item.now = now
		item.set_shelf(shelf)
		item.clicked.connect(_on_chip_clicked.bind(item))
		item.name_edited.connect(_on_name_edited.bind(item))
		chips_row.content().add_child(item)
		_chips[String(shelf["oid"])] = item
	node.add_child(chips_row)
	_row_flows.append(chips_row)
	return node


func _row_tooltip(branch: String, gone: bool, count: int) -> String:
	var lines: PackedStringArray = PackedStringArray([branch if not branch.is_empty() else tr("No branch")])
	if branch.is_empty():
		lines.append(tr("Stashes made without a branch"))
	elif branch == _branch:
		lines.append(tr("Current branch"))
	elif gone:
		var remote: String = ""
		for remote_branch: String in _remote_branches:
			var slash: int = remote_branch.find("/")
			if slash > 0 and remote_branch.substr(slash + 1) == branch:
				remote = remote_branch.left(slash)
				break
		lines.append(tr("Branch deleted") if remote.is_empty() else tr("Only on %s") % remote)
	lines.append(tr("1 shelf") if count == 1 else tr("%d shelves") % count)
	return "\n".join(lines)


## Fits the band's height once the rows have wrapped.
func _queue_fit() -> void:
	if _fit_pending:
		return
	_fit_pending = true
	_fit_height.call_deferred()


## Shows `MAX_LINES` lines of chips at most, counted down the rows (the last
## one cut after its lines that fit); the band scrolls past them.
func _fit_height() -> void:
	_fit_pending = false
	var lines: int = 0
	var height: float = 0.0
	var separation: float = float(_rows.get_theme_constant(&"separation"))
	for index: int in _row_nodes.size():
		if index > 0:
			height += separation
		var flow: ChipFlow = _row_flows[index]
		var tops: Array[float] = flow.line_tops()
		var count: int = maxi(1, tops.size())
		if lines + count <= MAX_LINES:
			height += _row_nodes[index].get_combined_minimum_size().y
			lines += count
		else:
			var take: int = MAX_LINES - lines
			height += tops[take] - float(flow.content().get_theme_constant(&"v_separation"))
			lines = MAX_LINES
		if lines >= MAX_LINES:
			break
	if _scroll.custom_minimum_size.y != ceilf(height):
		_scroll.custom_minimum_size.y = ceilf(height)


func _update_empty(query: String) -> void:
	var nothing: bool = _shown_rows.is_empty()
	_scroll.visible = not nothing
	_empty.visible = nothing
	_empty_margin.visible = nothing
	if not nothing:
		return
	if not query.is_empty():
		_empty.show_no_match(func() -> void: _filter.clear_filters())
	else:
		_empty.show_compact(&"GitShelf", "No shelves")


# --- Selection and input --------------------------------------------------------

## Selects `oid` ("" for none) and reports the selection (the view only
## reloads the files when the shelf changed).
func _select(oid: String) -> void:
	_selected_oid = oid
	for key: String in _chips:
		_chips[key].selected = key == oid
	_update_focus()
	_restore.disabled = oid.is_empty()
	_discard.disabled = oid.is_empty()
	_restore.tooltip_text = tr("Restore into %s, then remove the shelf") % _branch if not _branch.is_empty() \
			else Actions.tooltip(&"shelf.restore", false)
	_discard.tooltip_text = Actions.tooltip(&"shelf.discard", false)
	_restore.menu_tooltip = "Restore in new worktree…"
	_more.tooltip_text = tr("More")
	shelf_selected.emit(selected_shelf())


func _update_focus() -> void:
	var focused: bool = has_focus()
	for key: String in _chips:
		_chips[key].focused = focused and key == _selected_oid


func _row_of(oid: String) -> int:
	for index: int in _shown_rows.size():
		for shelf: Dictionary in _shown_rows[index]["shelves"]:
			if String(shelf["oid"]) == oid:
				return index
	return -1


## Moves the selection: `step.x` along the row, `step.y` to the line of
## chips above or below (in the same row or the next), to the chip nearest
## the selected one's middle. Down from the last line asks for the files.
func step(direction: Vector2i) -> void:
	var row: int = _row_of(_selected_oid)
	if row < 0:
		return
	var row_chips: Array[ShelfChip] = chips(String(_shown_rows[row]["branch"]))
	var current: ShelfChip = chip(_selected_oid)
	if direction.x != 0:
		var index: int = clampi(row_chips.find(current) + direction.x, 0, row_chips.size() - 1)
		_select(row_chips[index].oid())
		reveal_selection()
		return
	var lines: Array[Array] = _chip_lines()
	var at: int = -1
	for index: int in lines.size():
		if (lines[index] as Array).has(current):
			at = index
			break
	var target: int = at + direction.y
	if at < 0 or target < 0:
		return
	if target >= lines.size():
		files_requested.emit()
		return
	var middle: float = current.get_global_rect().get_center().x
	var best: ShelfChip = null
	for other: ShelfChip in lines[target]:
		if best == null or absf(other.get_global_rect().get_center().x - middle) \
				< absf(best.get_global_rect().get_center().x - middle):
			best = other
	_select(best.oid())
	reveal_selection()


## The chips line by line down the band: each row's wrapped lines in order.
func _chip_lines() -> Array[Array]:
	var lines: Array[Array] = []
	for row: Dictionary in _shown_rows:
		var by_top: Dictionary[float, Array] = {}
		var tops: Array[float] = []
		for item: ShelfChip in chips(String(row["branch"])):
			var top: float = roundf(item.position.y)
			if not by_top.has(top):
				by_top[top] = []
				tops.append(top)
			by_top[top].append(item)
		tops.sort()
		for top: float in tops:
			lines.append(by_top[top])
	return lines


func _gui_input(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key == null or not key.pressed:
		return
	var moves: Dictionary[String, Vector2i] = {"ui_left": Vector2i.LEFT, "ui_right": Vector2i.RIGHT,
			"ui_up": Vector2i.UP, "ui_down": Vector2i.DOWN}
	for action: String in moves:
		if key.is_action_pressed(action, true, true):
			accept_event()
			step(moves[action])
			return
	if key.echo:
		return
	if key.is_action_pressed("ui_accept", false, true):
		accept_event()
		files_requested.emit()
	elif key.keycode == KEY_F2 and not key.ctrl_pressed and not key.alt_pressed and not key.shift_pressed:
		accept_event()
		Actions.run_action(&"shelf.rename", self)
	elif ListKeys.is_delete(key):
		accept_event()
		Actions.run_action(&"shelf.discard", self)
	elif ListKeys.is_menu(key):
		var selected: ShelfChip = chip(_selected_oid)
		if selected != null:
			accept_event()
			menu_requested.emit(selected.shelf, selected.get_screen_position() + Vector2(0.0, selected.size.y))


func _on_chip_clicked(button: MouseButton, at: Vector2, double: bool, item: ShelfChip) -> void:
	_select(item.oid())
	grab_focus()
	if button == MOUSE_BUTTON_RIGHT:
		menu_requested.emit(item.shelf, at)
	elif double:
		Actions.run_action(&"shelf.rename", item)


## A click on a row's name selects its newest shelf; right-click asks for
## the row's menu.
func _on_label_input(event: InputEvent, branch: String, label: Control) -> void:
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click == null or not click.pressed:
		return
	if click.button_index == MOUSE_BUTTON_LEFT:
		var row_chips: Array[ShelfChip] = chips(branch)
		if not row_chips.is_empty():
			_select(row_chips[0].oid())
			grab_focus()
	elif click.button_index == MOUSE_BUTTON_RIGHT:
		row_menu_requested.emit(branch, label.get_screen_position() + click.position)


func _on_band_click(event: InputEvent) -> void:
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
		grab_focus()


# --- Dragging a chip to another branch ------------------------------------------

## The shelf of drag `data` from a chip, or null.
static func _dragged_shelf(data: Variant) -> Variant:
	if data is Dictionary and String((data as Dictionary).get("kind", "")) == "shelf":
		return (data as Dictionary)["shelf"]
	return null


## Whether drag `data` can drop on `branch`'s row: a chip of another row, onto
## a branch that exists (not "No branch", not a gone branch).
func can_drop_on(branch: String, data: Variant) -> bool:
	var shelf: Variant = _dragged_shelf(data)
	if shelf == null or branch.is_empty() or row_gone(branch) or row_control(branch) == null:
		return false
	return String((shelf as Dictionary).get("branch", "")) != branch


## Drops `data` on `branch`'s row: asks to move its shelf there.
func drop_on(branch: String, data: Variant) -> void:
	_set_drop_row(null)
	if can_drop_on(branch, data):
		move_requested.emit(_dragged_shelf(data) as Dictionary, branch)


## The row a dragged chip would move to now, or null (tests).
func drop_row() -> HBoxContainer:
	return _drop_row


## Makes every control of `node` (the row of `branch`) a drop target for it.
func _forward_drops(node: Control, branch: String) -> void:
	node.set_drag_forwarding(Callable(), func(_at: Vector2, data: Variant) -> bool:
		var ok: bool = can_drop_on(branch, data)
		_set_drop_row(row_control(branch) if ok else null)
		return ok, func(_at: Vector2, data: Variant) -> void: drop_on(branch, data))
	for child: Node in node.get_children(true):
		if child is Control:
			_forward_drops(child as Control, branch)


func _set_drop_row(row: HBoxContainer) -> void:
	if row == _drop_row:
		return
	var old: HBoxContainer = _drop_row
	_drop_row = row
	if is_instance_valid(old):
		old.queue_redraw()
	if row != null:
		row.queue_redraw()


## While a chip is dragged: scrolls the band when the pointer is near its top
## or bottom edge, and drops the row highlight once it leaves the row.
func _process(delta: float) -> void:
	if not get_viewport().gui_is_dragging():
		set_process(false)
		_set_drop_row(null)
		return
	if _drop_row != null and not _drop_row.get_global_rect().has_point(_drag_pointer):
		_set_drop_row(null)
	var y: float = (_scroll.get_global_transform().affine_inverse() * _drag_pointer).y
	_scroll.scroll_vertical += roundi(autoscroll_step(y, _scroll.size.y, delta))


func _input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_drag_pointer = motion.position


## How far the band scrolls this frame for a drag at `y` (in the band's rows,
## `height` tall): up or down within the theme's `autoscroll_edge` of an
## edge, faster nearer it, else 0.
func autoscroll_step(y: float, height: float, delta: float) -> float:
	var edge: float = float(get_theme_constant(&"autoscroll_edge", THEME_TYPE))
	if y < 0.0 or y > height or edge <= 0.0:
		return 0.0
	if y < edge:
		return -AUTOSCROLL_SPEED * delta * (1.0 - y / edge)
	if y > height - edge:
		return AUTOSCROLL_SPEED * delta * (1.0 - (height - y) / edge)
	return 0.0


# --- Renaming in place ----------------------------------------------------------

## Renames the selected shelf in its chip (`shelf.rename`).
func edit_selected() -> void:
	var selected: ShelfChip = chip(_selected_oid)
	if selected == null:
		return
	reveal_selection()
	selected.edit_name()


func _editing() -> ShelfChip:
	for key: String in _chips:
		if _chips[key].is_editing():
			return _chips[key]
	return null


## The chip being renamed, or null (tests).
func editing_chip() -> ShelfChip:
	return _editing()


func _on_name_edited(text: String, save: bool, item: ShelfChip) -> void:
	var shelf: Dictionary = item.shelf
	if save and not text.is_empty() and text != String(shelf["name"]):
		rename_requested.emit(shelf, text)
	if get_viewport() != null and get_viewport().gui_get_focus_owner() == null:
		grab_focus()
	if _rebuild_after_edit:
		_rebuild_after_edit = false
		_rebuild.call_deferred()
