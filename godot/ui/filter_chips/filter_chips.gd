class_name FilterChips
extends MarginContainer
## History's and Search's filters in a row under their field, wrapping onto a
## second line and scrolling past it: one chip per qualifier (`author:`,
## `since:`, `until:`, `on:`, `merges:`) or path (`path:`, or `-path:` with a
## muted "not"), with its icon, its key muted and its value, then a + that
## asks for the kinds menu. Search's commit scope comes first, when set: the
## commit's subject. Hidden without chips. A click on a chip's body asks to
## edit it (it goes back into the field); its × removes it. Filters are
## tokens (`author:Max`, `path:src/`), as `Core.history_filter` reads them.

## The filters changed through a chip's ×.
signal filters_changed(tokens: PackedStringArray)
## A chip's body was clicked: `token` is taken out, to be edited.
signal edit_requested(token: String)
## The + was clicked; `at_position` is on the screen, under it.
signal add_requested(at_position: Vector2)
## The scope chip's × was clicked (the scope is cleared first).
signal scope_removed

## Lines shown before the row scrolls.
const LINES: int = 2
## Values longer than this show their end only (the tooltip has all of it).
const MAX_CHARS: int = 40
## Each key's icon; a path's is a folder or a file.
const ICONS: Dictionary = {
	"author": &"User",
	"since": &"Clock",
	"until": &"Clock",
	"on": &"GitBranch",
	"merges": &"GitMerge",
}

## Answers what an `on:` chip's value names (`tag`, `remote`, "" for a
## branch), for its icon; unset, every one shows as a branch.
var ref_kind: Callable = Callable()
## The tooltip of the + button: its action's label and shortcut.
var add_tooltip: Callable = func() -> String:
	return TooltipCard.text_for(tr("Add filter"), Actions.shortcut_text(&"history.add_filter"))
var _tokens: PackedStringArray = PackedStringArray()
var _scope: Dictionary = {}
var _flow: ChipFlow = ChipFlow.new()
var _add: Button = Button.new()


func _ready() -> void:
	theme_type_variation = &"FilterChipMargins"
	add_child(_flow)
	_flow.max_lines = LINES
	_flow.content().theme_type_variation = &"FilterChipFlow"
	_add.theme_type_variation = &"FilterChipAdd"
	_add.focus_mode = Control.FOCUS_NONE
	_add.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_add.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_add.pressed.connect(func() -> void:
		add_requested.emit(_add.get_screen_transform() * Vector2(0.0, _add.size.y)))
	_flow.content().add_child(_add)
	_update()


func _notification(what: int) -> void:
	if (what == NOTIFICATION_TRANSLATION_CHANGED or what == NOTIFICATION_THEME_CHANGED) and is_node_ready():
		_update()


## The filters, in the order added.
func filters() -> PackedStringArray:
	return _tokens.duplicate()


## Shows the commit `value` (`{oid, subject}`) as the first chip, or none
## when it is empty (no signal).
func set_scope(value: Dictionary) -> void:
	_scope = value.duplicate()
	_update()


## The commit shown first (`{oid, subject}`), or `{}`.
func scope() -> Dictionary:
	return _scope.duplicate()


## The scope's chip, or null, for tests.
func scope_chip() -> PanelContainer:
	for chip: PanelContainer in chips():
		if chip.has_meta(&"scope"):
			return chip
	return null


## The paths among the filters.
func paths() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for token: String in _tokens:
		if token.begins_with("path:"):
			out.append(token.substr(5))
	return out


## Shows `tokens` (no signal); repeats are left out.
func set_filters(tokens: PackedStringArray) -> void:
	_tokens = PackedStringArray()
	for token: String in tokens:
		if not _tokens.has(token):
			_tokens.append(token)
	_update()


## Adds `token` at the end unless it is there (no signal).
func add(token: String) -> void:
	if not _tokens.has(token):
		_tokens.append(token)
		_update()


## Removes the last filter (Backspace in an empty field); false without one.
func remove_last() -> bool:
	if _tokens.is_empty():
		return false
	_remove(_tokens[_tokens.size() - 1])
	return true


## The chips, the scope's first and then one per filter, for tests.
func chips() -> Array[PanelContainer]:
	var out: Array[PanelContainer] = []
	for child: Node in _flow.content().get_children():
		if child is PanelContainer and not child.is_queued_for_deletion():
			out.append(child as PanelContainer)
	return out


## The wrapping row, for tests.
func flow() -> ChipFlow:
	return _flow


## The + button, for tests.
func add_button() -> Button:
	return _add


## A chip's shown key and value (`"author Max"`, `"src/"`, `"not tests/"`),
## for tests.
static func chip_text(chip: PanelContainer) -> String:
	var parts: PackedStringArray = PackedStringArray()
	for child: Node in chip.get_child(0).get_children():
		var label: Label = child as Label
		if label != null and label.visible:
			parts.append(label.text)
	return " ".join(parts)


## The text a filter's value shows: a date preset's name, "Merges only" or
## "No merges", else the value.
static func value_text(key: String, value: String) -> String:
	match key:
		"since", "until":
			var preset: String = String(DATE_NAMES.get(value, ""))
			return String(TranslationServer.translate(preset)) if not preset.is_empty() else value
		"merges":
			return String(TranslationServer.translate("Merges only" if value == "only" else "No merges"))
	return value


## The date presets' names.
const DATE_NAMES: Dictionary = {
	"today": "Today",
	"yesterday": "Yesterday",
	"week": "This week",
	"2w": "Last 2 weeks",
	"month": "This month",
	"year": "This year",
}


## The key a chip shows muted before its value: a left-out path's "not",
## none for a path or `merges:`, else the key.
static func key_text(key: String) -> String:
	match key:
		"-path":
			return String(TranslationServer.translate("not"))
		"path", "merges":
			return ""
	return key


## A key's icon; a path's depends on whether it is a folder, an `on:`
## value's on its `kind` (`tag`, `remote`, else a branch).
static func icon_for(key: String, value: String, kind: String = "") -> StringName:
	if key == "on" and kind == "tag":
		return &"GitTag"
	if key == "on" and kind == "remote":
		return &"GitRemote"
	if key == "path" or key == "-path":
		if value.ends_with("/"):
			return &"Folder"
		return &"TextFile"
	return StringName(ICONS.get(key, &"Filter"))


func _update() -> void:
	if _add.get_parent() == null:
		return  # Not set up yet (a theme change during `_ready`).
	visible = not _tokens.is_empty() or not _scope.is_empty()
	for chip: PanelContainer in chips():
		_flow.content().remove_child(chip)
		chip.queue_free()
	if not _scope.is_empty():
		_flow.content().add_child(_scope_chip())
	for token: String in _tokens:
		_flow.content().add_child(_chip(token))
	_flow.content().move_child(_add, -1)
	_add.icon = AppTheme.tintable_icon(&"Add")
	_add.tooltip_text = String(add_tooltip.call())


func _chip(token: String) -> PanelContainer:
	var colon: int = token.find(":")
	var key: String = token.left(colon)
	var value: String = token.substr(colon + 1)
	var kind: String = String(ref_kind.call(value)) if key == "on" and ref_kind.is_valid() else ""
	var shown: String = value_text(key, value)
	var chip: PanelContainer = _make_chip(icon_for(key, value, kind), key_text(key),
			shown if shown.length() <= MAX_CHARS else "…" + shown.right(MAX_CHARS - 1),
			tr("Remove %s") % token, _remove.bind(token))
	chip.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	chip.tooltip_text = TooltipCard.text_for(tr("Edit %s") % token, "")
	chip.gui_input.connect(func(event: InputEvent) -> void:
		var click: InputEventMouseButton = event as InputEventMouseButton
		if click != null and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
			chip.accept_event()
			_edit(token))
	return chip


## The commit scope's chip: the subject (its end elided), the subject and
## hash in the tooltip, × back to the working copy.
func _scope_chip() -> PanelContainer:
	var subject: String = String(_scope.get("subject", ""))
	var oid: String = String(_scope.get("oid", ""))
	var shown: String = subject if not subject.is_empty() else ShortHash.of(oid)
	if shown.length() > MAX_CHARS:
		shown = shown.left(MAX_CHARS - 1) + "…"
	var chip: PanelContainer = _make_chip(&"GitCommit", "", shown, tr("Search the working copy instead"),
			func() -> void:
				_scope = {}
				_update()
				scope_removed.emit())
	chip.set_meta(&"scope", true)
	chip.tooltip_text = TooltipCard.text_for(subject, ShortHash.of(oid))
	return chip


func _make_chip(icon_name: StringName, key: String, value: String, remove_tip: String,
		on_remove: Callable) -> PanelContainer:
	var chip: PanelContainer = PanelContainer.new()
	chip.theme_type_variation = &"FilterChip"
	chip.mouse_filter = Control.MOUSE_FILTER_STOP
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"FilterChipRow"
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.add_child(row)
	var icon: TextureRect = TextureRect.new()
	icon.texture = AppTheme.icon(icon_name)
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var side: float = float(get_theme_constant(&"icon_size", &"FilterChip"))
	icon.custom_minimum_size = Vector2(side, side)
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(icon)
	var key_label: Label = Label.new()
	key_label.theme_type_variation = &"FilterChipKey"
	key_label.text = key
	key_label.visible = not key.is_empty()
	key_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(key_label)
	var value_label: Label = Label.new()
	value_label.theme_type_variation = &"FilterChipValue"
	value_label.text = value
	value_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(value_label)
	var remove: Button = Button.new()
	remove.theme_type_variation = &"FilterChipRemove"
	remove.icon = AppTheme.tintable_icon(&"Close")
	remove.focus_mode = Control.FOCUS_NONE
	remove.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	remove.tooltip_text = remove_tip
	remove.pressed.connect(on_remove)
	row.add_child(remove)
	return chip


func _edit(token: String) -> void:
	var index: int = _tokens.find(token)
	if index < 0:
		return
	_tokens.remove_at(index)
	_update()
	edit_requested.emit(token)


func _remove(token: String) -> void:
	var index: int = _tokens.find(token)
	if index < 0:
		return
	_tokens.remove_at(index)
	_update()
	filters_changed.emit(_tokens.duplicate())
