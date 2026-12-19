class_name FoldedGroupRow
extends HBoxContainer
## One group in Folded files (docs/FOLDED_FILES.md): a check box (folds here
## or not), its name (click to type over it) with how many changed files it
## folds here in a badge under it, its patterns as chips with ×, a + that
## opens a field for the next pattern, and a ⋯ menu (Rename, Delete).
## A fixed row (the Generated group, read from `.gitattributes`) can only
## be switched: its name and chips can't be edited, a line under the chips
## says where they come from, and ⋯ opens each file they come from.

signal switched(on: bool)
signal name_changed(new_name: String)
signal pattern_added(pattern: String)
signal pattern_removed(index: int)
## The ⋯ menu's `id`: `rename` or `delete`, or on a fixed row `open:<n>`
## (its `sources[n]`).
signal menu_chosen(id: String)

const THEME_TYPE: StringName = &"FoldedFilesDialog"
const MENU: Array[Array] = [["rename", "Rename", &"Rename"], ["delete", "Delete", &"Remove"]]

var group: Dictionary = {}
## Whether it is one of every repository's groups.
var is_global: bool = false
## Whether it is read from the repository's files (no editing).
var is_fixed: bool = false

var _switch: CheckBox = CheckBox.new()
var _name: LineEdit = LineEdit.new()
var _badges: HBoxContainer = HBoxContainer.new()
var _chips: PatternChips = PatternChips.new()
## Holds the chips, moved down so their first line centres on the name.
var _chips_box: MarginContainer = MarginContainer.new()
var _more: MenuButton = MenuButton.new()


## Shows `data` (`{name, patterns, on, count}`, and `sources` `{name,
## file}` on a fixed row); `on_here` is the check box.
func setup(data: Dictionary, global: bool, on_here: bool, fixed: bool = false) -> void:
	group = data
	is_global = global
	is_fixed = fixed
	add_theme_constant_override(&"separation", get_theme_constant(&"row_separation", THEME_TYPE))
	_switch.button_pressed = on_here
	_switch.tooltip_text = tr("Fold these files here")
	_switch.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	_switch.toggled.connect(func(on: bool) -> void: switched.emit(on))
	add_child(_switch)
	var title: VBoxContainer = VBoxContainer.new()
	title.custom_minimum_size.x = float(get_theme_constant(&"name_width", THEME_TYPE))
	title.add_theme_constant_override(&"separation", 2)
	add_child(title)
	_name.text = String(data.get("name", ""))
	_name.theme_type_variation = &"FoldedGroupName"
	_name.select_all_on_focus = true
	if fixed:
		_name.editable = false
		_name.focus_mode = Control.FOCUS_NONE
		_name.mouse_filter = Control.MOUSE_FILTER_PASS
		_name.mouse_default_cursor_shape = Control.CURSOR_ARROW
		_name.tooltip_text = tr("Files marked linguist-generated in .gitattributes")
	else:
		_name.tooltip_text = tr("Rename")
		_name.text_submitted.connect(func(_text: String) -> void: _commit_name())
		_name.focus_exited.connect(_commit_name)
		_name.gui_input.connect(_on_name_input)
	title.add_child(_name)
	if fixed:
		# Read-only, but not greyed: it folds like any other group.
		_name.add_theme_color_override(&"font_uneditable_color", _name.get_theme_color(&"font_color"))
	# The badges start under the name's first letter.
	var badges_box: MarginContainer = MarginContainer.new()
	badges_box.add_theme_constant_override(&"margin_left",
			int(_name.get_theme_stylebox(&"normal").get_content_margin(SIDE_LEFT)))
	badges_box.add_child(_badges)
	title.add_child(badges_box)
	var count: int = int(data.get("count", 0))
	_badge(tr("%d changed files") % count if count != 1 else tr("1 changed file"), tr("Changed files it folds here"))
	_chips_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	add_child(_chips_box)
	_chips.show_patterns(PackedStringArray(data.get("patterns", PackedStringArray())), not fixed)
	_chips.set_field("*.lock", float(get_theme_constant(&"field_width", THEME_TYPE)))
	_chips.pattern_added.connect(func(pattern: String) -> void: pattern_added.emit(pattern))
	_chips.pattern_removed.connect(func(index: int) -> void: pattern_removed.emit(index))
	if fixed:
		var column: VBoxContainer = VBoxContainer.new()
		column.add_theme_constant_override(&"separation", 4)
		_chips_box.add_child(column)
		column.add_child(_chips)
		var note: Label = Label.new()
		note.name = "Source"
		note.text = tr("From .gitattributes (linguist-generated)")
		note.theme_type_variation = &"FoldedFilesCount"
		column.add_child(note)
	else:
		_chips_box.add_child(_chips)
	# A fixed row keeps the +, hidden, so the row is laid out the same.
	_chips.add_pattern_button().visible = not fixed
	_more.icon = AppTheme.icon(&"More")
	_more.flat = true
	_more.tooltip_text = tr("More")
	_more.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	_more.about_to_popup.connect(_fill_menu)
	_more.get_popup().id_pressed.connect(_on_menu)
	add_child(_more)
	_align()


## Puts the check box, the name, the first line of chips and ⋯ on one line:
## the name is as tall as the tallest of them, the chips centred on it.
func _align() -> void:
	var line: float = maxf(_name.get_combined_minimum_size().y,
			maxf(_switch.get_combined_minimum_size().y, _more.get_combined_minimum_size().y))
	_name.custom_minimum_size.y = line
	_switch.custom_minimum_size.y = line
	_more.custom_minimum_size.y = line
	var chip: float = _chips.pattern_field().get_combined_minimum_size().y
	if _chips.chip_count() > 0:
		chip = maxf(chip, (_chips.get_child(0) as Control).get_combined_minimum_size().y)
	_chips_box.add_theme_constant_override(&"margin_top", maxi(0, roundi((line - chip) / 2.0)))


func group_name() -> String:
	return String(group.get("name", ""))


## Starts typing a new pattern.
func start_pattern() -> void:
	_chips.start_pattern()


## Starts typing over the name.
func start_rename() -> void:
	_name.grab_focus()
	_name.select_all()


## Whether one of the row's fields is being typed in.
func is_typing() -> bool:
	return _name.has_focus() or _chips.is_typing()


## The ⋯ menu's items (for tests).
func menu_labels() -> PackedStringArray:
	_fill_menu()
	var out: PackedStringArray = PackedStringArray()
	var popup: PopupMenu = _more.get_popup()
	for i: int in popup.item_count:
		if not popup.is_item_separator(i):
			out.append(popup.get_item_text(i))
	return out


## The badges' texts (for tests).
func badge_texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for badge: Node in _badges.get_children():
		out.append((badge as Label).text)
	return out


## Runs the ⋯ menu's item `id` (for tests).
func choose(id: String) -> void:
	menu_chosen.emit(id)


func more_button() -> MenuButton:
	return _more


func switch() -> CheckBox:
	return _switch


func name_field() -> LineEdit:
	return _name


func pattern_field() -> LineEdit:
	return _chips.pattern_field()


func add_pattern_button() -> Button:
	return _chips.add_pattern_button()


## The × of pattern `index` (for tests).
func remove_button(index: int) -> Button:
	return _chips.remove_button(index)


func _badge(text: String, tip: String) -> void:
	var badge: Label = Label.new()
	badge.text = text
	badge.tooltip_text = tip
	badge.mouse_filter = Control.MOUSE_FILTER_PASS
	badge.theme_type_variation = &"FoldedGroupBadge"
	_badges.add_child(badge)


func _commit_name() -> void:
	var text: String = _name.text.strip_edges()
	if text.is_empty() or text == group_name():
		_name.text = group_name()
		return
	name_changed.emit(text)


func _on_name_input(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_cancel"):
		_name.text = group_name()
		_name.release_focus()
		_name.accept_event()


func _fill_menu() -> void:
	var popup: PopupMenu = _more.get_popup()
	popup.clear()
	if is_fixed:
		var sources: Array = group.get("sources", [])
		for i: int in sources.size():
			var source: Dictionary = sources[i]
			popup.add_icon_item(AppTheme.icon(&"ExternalLink"), tr("Open %s") % String(source.get("name", "")), i)
		return
	for i: int in MENU.size():
		if MENU[i][0] == "delete":
			popup.add_separator()
		popup.add_icon_item(AppTheme.icon(MENU[i][2]), tr(String(MENU[i][1])), i)


func _on_menu(id: int) -> void:
	if is_fixed:
		menu_chosen.emit("open:%d" % id)
		return
	menu_chosen.emit(String(MENU[id][0]))
