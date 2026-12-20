class_name CommitGroupChip
extends PanelContainer
## One commit group over the Changes list (`CommitGroupChips`): its number in
## a round badge and its summary ("Untitled" until typed), cut at the theme's
## `max_width`; a warning icon leads the group a stopped run waits on. Its
## card shows the whole summary and what it holds. The Ungrouped chip
## (`group` empty) is muted: "Ungrouped · 4 files". The row owns the
## selection and the keyboard focus; the chip reports clicks and drags.

## `at` is on the screen.
signal clicked(button: MouseButton, at: Vector2)

const THEME_TYPE: StringName = &"CommitGroupChip"
## Drag data's kind for a dragged chip.
const DRAG_KIND: String = "commit_group"

## A row of `RepoSession.commit_groups()`, or empty for the Ungrouped chip.
var group: Dictionary = {}
## What the Ungrouped chip holds: `RepoSession.ungrouped_counts()`.
var ungrouped: Dictionary = {}
var selected: bool = false:
	set(value):
		selected = value
		_update_style()
## Drawn with the focus ring: selected while the row has the focus.
var focused: bool = false:
	set(value):
		focused = value
		queue_redraw()
## The row that made it (drag data names it).
var row: Node = null

var _hovered: bool = false
var _box: HBoxContainer = HBoxContainer.new()
var _warning: TextureRect = TextureRect.new()
var _badge: PanelContainer = PanelContainer.new()
var _number: Label = Label.new()
var _name: Label = Label.new()


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_box)
	_warning.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_warning.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_warning.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_badge.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_number.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_number.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_badge.add_child(_number)
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	for node: Control in [_warning, _badge, _number, _name]:
		node.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for node: Control in [_warning, _badge, _name]:
		_box.add_child(node)
	mouse_entered.connect(func() -> void:
		_hovered = true
		_update_style())
	mouse_exited.connect(func() -> void:
		_hovered = false
		_update_style())
	_show()


## Shows group `value`, or with `value` empty the Ungrouped chip holding
## `counts` (`{files, lines, estimate}`).
func set_group(value: Dictionary, counts: Dictionary = {}) -> void:
	group = value
	ungrouped = counts
	if is_node_ready():
		_show()


func is_ungrouped() -> bool:
	return group.is_empty()


## The group's id, -1 for the Ungrouped chip.
func id() -> int:
	return int(group.get("id", -1))


## What the chip shows, for tests: `number`, `name`, `warning`.
func texts() -> Dictionary:
	return {"number": _number.text if _badge.visible else "", "name": _name.text, "warning": _warning.visible}


## The card's lines (the summary, then what it holds), for tests.
func tooltip_lines() -> PackedStringArray:
	if is_ungrouped():
		return PackedStringArray([tr("Ungrouped"), _holds_text(ungrouped)])
	var summary: String = String(group.get("summary", ""))
	var out: PackedStringArray = PackedStringArray([summary if not summary.is_empty() else tr("Untitled"),
			_holds_text(group)])
	if bool(group.get("stopped", false)):
		out.append(tr("The run stopped here"))
	return out


func _files_text(count: int) -> String:
	return tr("1 file") if count == 1 else tr("%d files") % count


## "3 files · 12 lines" ("~12 lines" when partly guessed; the lines left out
## while they are counted).
func _holds_text(counts: Dictionary) -> String:
	var holds: String = _files_text(int(counts.get("files", 0)))
	var lines: int = int(counts.get("lines", -1))
	if lines >= 0:
		var text: String = tr("1 line") if lines == 1 else tr("%d lines") % lines
		holds = "%s · %s%s" % [holds, "~" if bool(counts.get("estimate", false)) else "", text]
	return holds


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_TRANSLATION_CHANGED or what == NOTIFICATION_THEME_CHANGED:
		_show()


func _show() -> void:
	var side: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	_warning.texture = AppTheme.icon(&"StatusWarning")
	_warning.custom_minimum_size = Vector2(side, side)
	_warning.self_modulate = get_theme_color(&"warning_color", THEME_TYPE)
	_warning.visible = bool(group.get("stopped", false))
	_badge.visible = not is_ungrouped()
	_number.text = str(int(group.get("number", 0)))
	_badge.custom_minimum_size = Vector2(side + 2.0, side + 2.0)
	if is_ungrouped():
		_name.text = "%s · %s" % [tr("Ungrouped"), _files_text(int(ungrouped.get("files", 0)))]
	else:
		var summary: String = String(group.get("summary", ""))
		_name.text = summary if not summary.is_empty() else tr("Untitled")
	tooltip_text = "\n".join(tooltip_lines())
	_update_style()


## The card: the summary in bold, then a muted line with what it holds.
func _make_custom_tooltip(_for_text: String) -> Control:
	var content: VBoxContainer = VBoxContainer.new()
	content.mouse_filter = Control.MOUSE_FILTER_IGNORE
	content.theme_type_variation = &"WorktreeTooltip"
	var lines: PackedStringArray = tooltip_lines()
	for i: int in lines.size():
		var label: Label = Label.new()
		label.mouse_filter = Control.MOUSE_FILTER_IGNORE
		label.theme_type_variation = &"WorktreeTooltipTitle" if i == 0 else &"WorktreeTooltipDim"
		label.text = lines[i]
		content.add_child(label)
	return content


# --- Dragging -------------------------------------------------------------------

## Drag data for reordering (see `CommitGroupChips`): `{kind, id, row}`. A
## copy of the chip follows the pointer. The Ungrouped chip does not move.
func drag_data(_at: Vector2) -> Variant:
	if is_ungrouped():
		return null
	var preview: PanelContainer = PanelContainer.new()
	preview.mouse_filter = Control.MOUSE_FILTER_IGNORE
	preview.theme_type_variation = &"CommitGroupChipSelected"
	var label: Label = Label.new()
	label.theme_type_variation = &"CommitGroupChipName"
	label.text = "%d  %s" % [int(group.get("number", 0)), _name.text]
	preview.add_child(label)
	set_drag_preview(preview)
	return {"kind": DRAG_KIND, "id": id(), "row": row}


func _get_drag_data(at: Vector2) -> Variant:
	return drag_data(at)


# --- Look and input -------------------------------------------------------------

func _update_style() -> void:
	var base: StringName = &"CommitGroupChipUngrouped" if is_ungrouped() else THEME_TYPE
	if selected:
		theme_type_variation = StringName(base + "Selected")
	elif _hovered:
		theme_type_variation = StringName(base + "Hover")
	else:
		theme_type_variation = base
	_box.add_theme_constant_override(&"separation", get_theme_constant(&"separation", THEME_TYPE))
	_badge.theme_type_variation = &"CommitGroupBadgeSelected" if selected else &"CommitGroupBadge"
	_number.theme_type_variation = &"CommitGroupBadgeLabelSelected" if selected else &"CommitGroupBadgeLabel"
	_name.theme_type_variation = &"CommitGroupChipNameMuted" if is_ungrouped() and not selected \
			else &"CommitGroupChipName"
	var widest: float = float(get_theme_constant(&"max_width", THEME_TYPE))
	var natural: float = _name.get_theme_font(&"font").get_string_size(_name.text, HORIZONTAL_ALIGNMENT_LEFT, -1.0,
			_name.get_theme_font_size(&"font_size")).x
	_name.custom_minimum_size.x = ceilf(minf(natural, widest))


func _draw() -> void:
	if focused and selected:
		draw_style_box(get_theme_stylebox(&"focus", THEME_TYPE), Rect2(Vector2.ZERO, size))


func _gui_input(event: InputEvent) -> void:
	var click: InputEventMouseButton = event as InputEventMouseButton
	if click == null or not click.pressed:
		return
	if click.button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_RIGHT]:
		accept_event()
		clicked.emit(click.button_index, get_screen_position() + click.position)
