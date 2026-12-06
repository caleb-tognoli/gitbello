class_name StackChip
extends PanelContainer
## One chip of the stack bar (`StackBar`, docs/STACKS.md):
## a branch with the commits it adds over its parent in a pill, a merged
## badge, and an amber mark while its parent moved on without it ("Out of
## date with feat-a · Restack"); the current branch is outlined. The base
## (`main`) is a plain chip; a fork's `+N` chip names the other branches in
## its card. A click or the context-menu key asks for the menu
## (`menu_requested`): the branch's, or the fork's list.

## `at_position` is on the screen.
signal menu_requested(at_position: Vector2)

const THEME_TYPE: StringName = &"StackChip"

enum Kind { BRANCH, BASE, FORK }

var kind: Kind = Kind.BRANCH
## A member of `RepoSession.stack_info()`'s `chain` (a branch), or
## `{branch}` (the base).
var member: Dictionary = {}
## The fork chip's branches.
var others: PackedStringArray = PackedStringArray()

var _hovered: bool = false
var _row: HBoxContainer = HBoxContainer.new()
var _name: Label = Label.new()
var _counts: SyncCounts = SyncCounts.new()
var _merged: Label = Label.new()
var _mark: TextureRect = TextureRect.new()


func _ready() -> void:
	focus_mode = Control.FOCUS_ALL
	focus_entered.connect(queue_redraw)
	focus_exited.connect(queue_redraw)
	mouse_filter = Control.MOUSE_FILTER_STOP
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_row)
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_counts.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_merged.theme_type_variation = &"StackMergedBadge"
	_merged.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_mark.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_mark.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	for node: Control in [_name, _counts, _merged, _mark]:
		node.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_row.add_child(node)
	mouse_entered.connect(func() -> void:
		_hovered = true
		_update_style())
	mouse_exited.connect(func() -> void:
		_hovered = false
		_update_style())
	_show()


## Shows member `value` of a stack's chain.
func set_member(value: Dictionary) -> void:
	kind = Kind.BRANCH
	member = value
	if is_node_ready():
		_show()


## Shows the stack's base, `branch`.
func set_base(branch: String) -> void:
	kind = Kind.BASE
	member = {"branch": branch}
	if is_node_ready():
		_show()


## Shows the other branches sitting where a fork is.
func set_fork(branches: PackedStringArray) -> void:
	kind = Kind.FORK
	others = branches
	member = {}
	if is_node_ready():
		_show()


func branch_name() -> String:
	return String(member.get("branch", ""))


func is_current() -> bool:
	return kind == Kind.BRANCH and bool(member.get("current", false))


func is_out_of_date() -> bool:
	return kind == Kind.BRANCH and bool(member.get("out_of_date", false)) and not is_merged()


func is_merged() -> bool:
	return kind == Kind.BRANCH and not String(member.get("merged", "")).is_empty()


## What the chip shows, for tests: `{name, ahead, merged, out_of_date,
## current}`.
func texts() -> Dictionary:
	return {"name": _name.text, "ahead": _counts.ahead, "merged": _merged.visible,
		"out_of_date": _mark.visible, "current": is_current()}


## The tooltip card's lines (for tests).
func tooltip_lines() -> PackedStringArray:
	var card: TooltipCard = _card()
	var lines: PackedStringArray = card.texts()
	card.free()
	return lines


func _notification(what: int) -> void:
	if what in [NOTIFICATION_TRANSLATION_CHANGED, NOTIFICATION_THEME_CHANGED] and is_node_ready():
		_show()


func _show() -> void:
	match kind:
		Kind.FORK:
			_name.text = "+%d" % others.size()
		_:
			_name.text = branch_name()
	var ahead: int = int(member.get("ahead", 0)) if kind == Kind.BRANCH else 0
	_counts.set_counts(ahead, 0)
	_merged.text = tr("merged")
	_merged.visible = is_merged()
	var side: float = float(get_theme_constant(&"mark_size", THEME_TYPE))
	_mark.texture = AppTheme.dot(get_theme_color(&"out_of_date_color", THEME_TYPE))
	_mark.custom_minimum_size = Vector2(side, side)
	_mark.visible = is_out_of_date()
	# A card, built by `_make_custom_tooltip`; the text only has to be set.
	tooltip_text = "\n".join(_card_lines())
	_update_style()


## The card's title then its facts.
func _card_lines() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	match kind:
		Kind.BASE:
			out.append(branch_name())
			out.append(tr("Base of the stack"))
		Kind.FORK:
			out.append(tr("Also on this branch") if others.size() == 1 else tr("%d more on this branch") % others.size())
			out.append_array(others)
		Kind.BRANCH:
			out.append(branch_name())
			var parent: String = String(member.get("parent", ""))
			var ahead: int = int(member.get("ahead", 0))
			if ahead > 0:
				out.append(tr("1 commit on %s") % parent if ahead == 1 else tr("%d commits on %s") % [ahead, parent])
			if is_merged():
				out.append(tr("Merged"))
			elif is_out_of_date():
				out.append(tr("Out of date with %s · Restack") % parent)
			elif not String(member.get("parent_merged", "")).is_empty():
				out.append(tr("%s was merged · Restack") % parent)
	return out


func _card() -> TooltipCard:
	var lines: PackedStringArray = _card_lines()
	var card: TooltipCard = TooltipCard.new()
	if lines.is_empty():
		return card
	card.title(lines[0])
	for line_text: String in lines.slice(1):
		card.fact(line_text)
	return card


func _make_custom_tooltip(_for_text: String) -> Object:
	return _card()


func _update_style() -> void:
	var current: bool = is_current()
	if current:
		theme_type_variation = &"StackChipCurrentHover" if _hovered else &"StackChipCurrent"
	else:
		theme_type_variation = &"StackChipHover" if _hovered else THEME_TYPE
	_row.add_theme_constant_override(&"separation", get_theme_constant(&"separation", THEME_TYPE))
	if current or _hovered:
		_name.theme_type_variation = &"StackChipNameCurrent"
	elif is_merged():
		_name.theme_type_variation = &"StackChipNameMerged"
	else:
		_name.theme_type_variation = &"StackChipName"
	var widest: float = float(get_theme_constant(&"max_width", THEME_TYPE))
	var natural: float = _name.get_theme_font(&"font").get_string_size(_name.text, HORIZONTAL_ALIGNMENT_LEFT, -1.0,
			_name.get_theme_font_size(&"font_size")).x
	_name.custom_minimum_size.x = ceilf(minf(natural, widest))


func _draw() -> void:
	if has_focus():
		draw_style_box(get_theme_stylebox(&"focus"), Rect2(Vector2.ZERO, size))


func _gui_input(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key != null:
		if not key.pressed or key.echo:
			return
		if key.is_action_pressed("ui_accept", false, true) or key.keycode == KEY_MENU \
				or (key.keycode == KEY_F10 and key.shift_pressed):
			accept_event()
			menu_requested.emit(get_screen_position() + Vector2(0.0, size.y))
		return
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click == null or not click.pressed:
		return
	if click.button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_RIGHT]:
		accept_event()
		menu_requested.emit(get_screen_position() + Vector2(0.0, size.y)
				if click.button_index == MOUSE_BUTTON_LEFT else get_screen_position() + click.position)
