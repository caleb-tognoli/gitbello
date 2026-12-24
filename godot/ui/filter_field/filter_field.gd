class_name FilterField
extends PanelContainer
## A filter or search box, the same everywhere: one field with a search
## icon, the text and its clear button, then any buttons added with
## `add_button` after a divider (shown while any of them is): the options
## button from `add_options` (an `OptionsPopover` of filters and view
## settings, with a count of the filters on), or steps through matches. A muted count (`set_count`, "3/41") can sit
## between the text and the divider. The whole field is outlined in the accent colour
## while the text has focus. Enter and Shift+Enter submit, Down leaves the
## field, Escape clears the text (then leaves; with `escape_cancels`, it
## emits `cancelled` instead); Alt+Down opens the options
## (the `view.options` action). `set_lead_button` puts a button
## at the left end in place of the search icon (the version the view reads,
## `VersionButton`). Controls added with `add_leading` sit
## before the text (History's path chips), and `key_handler` sees the text's
## keys first (a completion list). Styles are the `FilterField*` theme types.

## The text or the options changed.
signal changed()
## Enter (`backwards` with Shift).
signal submitted(backwards: bool)
## The user left the field with Down or Escape.
signal done()
## Escape, with `escape_cancels` (the text is kept).
signal cancelled()
## Option `id` of the popover changed to `value` (filters and view settings).
signal option_changed(id: String, value: Variant)

const THEME_TYPE: StringName = &"FilterField"
## Share of the field's width the count may take before it is cut.
const COUNT_SHARE: float = 0.5

@export var placeholder: String = "":
	set(value):
		placeholder = value
		if is_node_ready():
			_text.placeholder_text = value

## Escape emits `cancelled` and keeps the text (a find bar closes on it).
var escape_cancels: bool = false
## The search icon before the text (a find bar's replace field has none).
var show_icon: bool = true

## `func(key: InputEventKey) -> bool`: sees each key pressed in the text
## first; true when it handled it (the field then ignores it).
var key_handler: Callable = Callable()

var _lead_button: Button = null
var _options_button: Button = null
var _popover: OptionsPopover = null
## The count on the options button (made by `add_options`).
var _badge: CountBadge = null
## Options on that the badge counts besides the popover's filters
## (`set_extra_count`).
var _extra_count: int = 0

@onready var _search_icon: TextureRect = %SearchIcon
@onready var _text: LineEdit = %Text
@onready var _count: Label = %Count
@onready var _divider: Control = %Divider
@onready var _buttons: HBoxContainer = %Buttons


func _ready() -> void:
	_text.placeholder_text = placeholder
	_text.text_changed.connect(func(_value: String) -> void: changed.emit())
	_text.gui_input.connect(_on_text_key)
	_text.focus_entered.connect(_update_focus)
	_text.focus_exited.connect(_update_focus)
	# A click on the icon or the padding focuses the text too.
	gui_input.connect(func(event: InputEvent) -> void:
		var mouse: InputEventMouseButton = event as InputEventMouseButton
		if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_LEFT:
			_text.grab_focus())
	_search_icon.texture = AppTheme.icon(&"Search")
	_search_icon.visible = show_icon
	_divider.hide()
	resized.connect(_fit_count)
	_apply_theme()


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		if _options_button != null:
			_options_button.tooltip_text = tr("Options")


func text() -> String:
	return _text.text


func set_text(value: String) -> void:
	_text.text = value
	changed.emit()


func focus_text() -> void:
	_text.grab_focus()
	_text.select_all()


func text_box() -> LineEdit:
	return _text


## Shows `value` after the text ("3/41", "No matches"), in the error colour
## when `error`; "" hides it. A text wider than `COUNT_SHARE` of the field
## is cut, with all of it in its tooltip.
func set_count(value: String, error: bool = false) -> void:
	_count.text = value
	_count.tooltip_text = ""
	_count.theme_type_variation = &"FilterFieldCountError" if error else &"FilterFieldCount"
	_count.visible = not value.is_empty()
	_fit_count()


## Gives the count its text's width, or cuts it to what the field can spare:
## a long one never makes the field (and its pane) wider.
func _fit_count() -> void:
	if not _count.visible:
		return
	_count.custom_minimum_size.x = 0.0
	_count.text_overrun_behavior = TextServer.OVERRUN_NO_TRIMMING
	var needed: float = _count.get_combined_minimum_size().x
	_count.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	var spare: float = size.x - (get_combined_minimum_size().x - _count.get_combined_minimum_size().x)
	var room: float = minf(size.x * COUNT_SHARE, spare)
	var cut: bool = size.x > 0.0 and needed > room
	_count.custom_minimum_size.x = maxf(0.0, room) if cut else 0.0
	if not cut:
		_count.text_overrun_behavior = TextServer.OVERRUN_NO_TRIMMING
	if cut and _count.tooltip_text.is_empty():
		_count.tooltip_text = _count.text
	elif not cut and _count.tooltip_text == _count.text:
		_count.tooltip_text = ""


## The count's label (to give it a tooltip after `set_count`).
func count_label() -> Label:
	return _count


## What the count says, or "".
func count_text() -> String:
	return _count.text if _count.visible else ""


## Puts `control` before the text, after the search icon (or after the
## controls added before it).
func add_leading(control: Control) -> void:
	var row: Node = _text.get_parent()
	row.add_child(control)
	row.move_child(control, _text.get_index())


## Adds a flat icon button after the divider, a square as tall as the
## field's row (`FilterFieldButton`); returns it to connect.
func add_button(icon: StringName, tooltip: String) -> Button:
	var button: Button = Button.new()
	button.icon = AppTheme.icon(icon)
	button.tooltip_text = tr(tooltip)
	button.focus_mode = Control.FOCUS_NONE
	button.size_flags_vertical = Control.SIZE_FILL
	button.theme_type_variation = &"FilterFieldButton"
	_buttons.add_child(button)
	button.visibility_changed.connect(_update_divider)
	_update_divider()
	return button


## Adds the options button (the sliders icon) and returns its popover, to
## fill with sections and rows (`OptionsPopover`). The popover's counted
## options are the field's filters: `options()`, the button's badge and
## `changed`; every change is also sent as `option_changed`.
func add_options() -> OptionsPopover:
	if _popover != null:
		return _popover
	_popover = OptionsPopover.new()
	_popover.return_focus = _text
	_popover.changed.connect(_on_option_changed)
	add_child(_popover)
	_options_button = add_button(&"Sliders", "Options")
	_options_button.theme_type_variation = &"FilterFieldOptions"
	_options_button.toggle_mode = true
	_options_button.focus_mode = Control.FOCUS_NONE
	_badge = CountBadge.new()
	_options_button.add_child(_badge)
	_options_button.pressed.connect(open_options)
	return _popover


## Puts `button` at the left end in place of the search icon, a divider
## after it (once).
func set_lead_button(button: Button) -> void:
	_lead_button = button
	show_icon = false
	theme_type_variation = _style()
	if is_node_ready():
		_search_icon.hide()
	var row: Node = get_node(^"Row")
	row.add_child(button)
	row.move_child(button, 0)
	var divider: VSeparator = VSeparator.new()
	divider.theme_type_variation = &"FilterFieldDivider"
	row.add_child(divider)
	row.move_child(divider, 1)


## The button at the left end, or null.
func lead_button() -> Button:
	return _lead_button


## The options popover, or null without options.
func options_popover() -> OptionsPopover:
	return _popover


## Opens the options popover under its button.
func open_options() -> void:
	if _popover == null:
		return
	_update_options_button()
	_popover.open_below(_options_button)


## Ids of the filter options on (counted options set to true).
func options() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if _popover == null:
		return out
	for id: String in _popover.ids():
		if _popover.is_counted(id) and _popover.value(id) is bool and bool(_popover.value(id)):
			out.append(id)
	return out


## Ids of the on/off filter options turned away from their default: on
## ones that start off, off ones that start on (Changes' kind chips).
func changed_options() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if _popover == null:
		return out
	for id: String in _popover.ids():
		if _popover.is_counted(id) and _popover.value(id) is bool and not _popover.is_default(id):
			out.append(id)
	return out


## Turns option `id` on or off.
func set_option(id: String, on: bool) -> void:
	if _popover == null:
		return
	_popover.set_value(id, on)
	_options_changed()


## Updates the options button's badge after options were set on the
## popover directly (`OptionsPopover.set_value`), without sending `changed`.
func refresh_options() -> void:
	_update_options_button()


## Whether there is text or a filter option on.
func is_active() -> bool:
	return not _text.text.strip_edges().is_empty() or (_popover != null and _popover.count() > 0)


## The options button, or null without options.
func options_button() -> Button:
	return _options_button


## The count on the options button, for tests (null without `add_options`).
func options_badge() -> CountBadge:
	return _badge


## Adds `value` to the badge: options on that are not the popover's
## filters, so clearing leaves them alone and they make the field no more
## active (History's Show Matches while searching).
func set_extra_count(value: int) -> void:
	if value == _extra_count:
		return
	_extra_count = value
	_update_options_button()


## Sets the filter options back to their defaults (not the text or view
## settings).
func clear_options() -> void:
	if _popover != null and _popover.reset_counted():
		_options_changed()


## Clears the text and the filter options.
func clear_filters() -> void:
	_text.text = ""
	if _popover != null:
		_popover.reset_counted()
	_options_changed()


func _on_option_changed(id: String, value: Variant) -> void:
	option_changed.emit(id, value)
	if _popover.is_counted(id):
		_options_changed()
	else:
		_update_options_button()


func _options_changed() -> void:
	_update_options_button()
	changed.emit()


## The badge counts the filters on (and `set_extra_count`'s); meanwhile the
## button is on: pressed, its icon and badge in the accent.
func _update_options_button() -> void:
	if _options_button == null:
		return
	var count: int = _popover.count() + _extra_count
	_badge.count = count
	_badge.theme_type_variation = &"CountBadgeAccent" if count > 0 else CountBadge.THEME_TYPE
	_options_button.set_pressed_no_signal(count > 0)


func _on_text_key(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key != null and key.pressed and key_handler.is_valid() and bool(key_handler.call(key)):
		_text.accept_event()
		return
	if key != null and key.pressed and key.keycode in [KEY_ENTER, KEY_KP_ENTER]:
		submitted.emit(key.shift_pressed)
		_text.accept_event()
	elif event.is_action_pressed("ui_down", false, true):
		done.emit()
		_text.accept_event()
	elif event.is_action_pressed("ui_cancel", false, true) and escape_cancels:
		cancelled.emit()
		_text.accept_event()
	elif event.is_action_pressed("ui_cancel", false, true):
		if _text.text.is_empty():
			done.emit()
		else:
			set_text("")
		_text.accept_event()


func _update_divider() -> void:
	_divider.visible = _buttons.get_children().any(func(child: Node) -> bool: return (child as Control).visible)


func _update_focus() -> void:
	theme_type_variation = _style()


## The field's style; with a button at its left end, the padding there is the
## right end's.
func _style() -> StringName:
	var focused: bool = is_node_ready() and _text.has_focus()
	if _lead_button != null:
		return &"FilterFieldLeadFocus" if focused else &"FilterFieldLead"
	return &"FilterFieldFocus" if focused else THEME_TYPE


func _apply_theme() -> void:
	var icon_size: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	_search_icon.custom_minimum_size = Vector2(icon_size, icon_size)
	_search_icon.self_modulate = get_theme_color(&"icon_color", THEME_TYPE)
