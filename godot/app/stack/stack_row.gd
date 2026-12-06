class_name StackRow
extends HBoxContainer
## One branch of a Restack or Push stack: an icon, the branch in a chip and
## facts at the right end as tinted badges (`{text, tone, tip, icon}`; tone
## `&"warning"`, `&"error"`, `&"success"` or `&""` for neutral; `{text,
## busy: true}` is a spinner while a check runs). The Restack check dialog,
## the Push stack confirmation and the merge dialog's Move branches above
## rows draw their branches with it (docs/STACKS.md).

const BADGE: StringName = &"SummaryBadge"

var _icon_name: StringName = &"GitBranch"
var _text: String = ""
var _facts: Array = []
var _dim: bool = false
var _icon: TextureRect = TextureRect.new()
var _chip: PanelContainer = PanelContainer.new()
var _name: Label = Label.new()
var _facts_box: HBoxContainer = HBoxContainer.new()


## `dim` greys the icon (a branch that only leaves the stack).
func _init(icon: StringName = &"GitBranch", text: String = "", facts: Array = [], dim: bool = false) -> void:
	_icon_name = icon
	_text = text
	_facts = facts
	_dim = dim
	mouse_filter = Control.MOUSE_FILTER_PASS
	_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_icon)
	_chip.theme_type_variation = &"RefChip"
	_chip.mouse_filter = Control.MOUSE_FILTER_PASS
	_chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_name.text = text
	_chip.add_child(_name)
	_chip.tooltip_text = text
	add_child(_chip)
	var spacer: Control = Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	spacer.custom_minimum_size.x = 16.0
	spacer.mouse_filter = Control.MOUSE_FILTER_PASS
	add_child(spacer)
	_facts_box.mouse_filter = Control.MOUSE_FILTER_PASS
	add_child(_facts_box)


func _ready() -> void:
	_build()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_build()


## The branch's name.
func branch_name() -> String:
	return _text


## The facts' texts in order (for tests and screenshots).
func fact_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for fact: Dictionary in _facts:
		out.append(String(fact["text"]))
	return out


## The facts' tones in order (for tests).
func fact_tones() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for fact: Dictionary in _facts:
		out.append(String(fact.get("tone", "")))
	return out


func _build() -> void:
	var side: float = float(get_theme_constant(&"icon_size", &"FormDialog"))
	_icon.texture = AppTheme.tintable_icon(_icon_name)
	_icon.custom_minimum_size = Vector2(side, side)
	_icon.modulate = get_theme_color(&"font_color", &"DimLabel" if _dim else &"Label")
	_facts_box.add_theme_constant_override(&"separation", get_theme_constant(&"gap", BADGE))
	for child: Node in _facts_box.get_children():
		_facts_box.remove_child(child)
		child.queue_free()
	for fact: Dictionary in _facts:
		_facts_box.add_child(_badge(fact))


func _badge(fact: Dictionary) -> Control:
	var text: String = String(fact["text"])
	if bool(fact.get("busy", false)):
		var busy: HBoxContainer = HBoxContainer.new()
		busy.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		busy.add_child(LoadingSpinner.new())
		var waiting: Label = Label.new()
		waiting.text = text
		waiting.theme_type_variation = &"DimLabel"
		busy.add_child(waiting)
		return busy
	var tone: StringName = StringName(fact.get("tone", &""))
	var badge_tone: StringName = tone if not tone.is_empty() else &"neutral"
	var badge: PanelContainer = PanelContainer.new()
	badge.add_theme_stylebox_override(&"panel", get_theme_stylebox(badge_tone, BADGE))
	badge.tooltip_text = String(fact.get("tip", ""))
	badge.mouse_filter = Control.MOUSE_FILTER_PASS
	badge.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var color: Color = get_theme_color(StringName(String(badge_tone) + "_color"), BADGE)
	var line: HBoxContainer = HBoxContainer.new()
	line.add_theme_constant_override(&"separation", get_theme_constant(&"separation", BADGE))
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var icon: StringName = StringName(fact.get("icon", &""))
	if icon.is_empty() and tone in [&"warning", &"error"]:
		icon = &"StatusWarning"
	if not icon.is_empty():
		var badge_side: float = float(get_theme_constant(&"icon_size", BADGE))
		var rect: TextureRect = TextureRect.new()
		rect.texture = AppTheme.tintable_icon(icon)
		rect.modulate = color
		rect.custom_minimum_size = Vector2(badge_side, badge_side)
		rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
		line.add_child(rect)
	var label: Label = Label.new()
	label.text = text
	label.add_theme_color_override(&"font_color", color)
	label.add_theme_font_size_override(&"font_size", get_theme_font_size(&"font_size", BADGE))
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_child(label)
	badge.add_child(line)
	return badge
