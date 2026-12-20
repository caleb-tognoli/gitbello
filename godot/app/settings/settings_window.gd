class_name SettingsWindow
extends AcceptDialog
## Edits the app settings like Godot's Editor Settings: categories on the left,
## their settings on the right, and a search over all of them. Changes apply
## immediately; a setting that differs from its default has a button to revert it.
## The Keyboard category holds the shortcut editor (`ShortcutsPage`); the
## search also counts the shortcuts it matches, with a button to show them.

const THEME_TYPE: StringName = &"SettingsDialog"
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
const KEYBOARD: String = "Keyboard"
const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
const CATEGORIES: Array = [
	[
		"General",
		[
			[&"pull_mode", "Pull", &"option", ["Fast-forward only", "Merge", "Rebase"],
				["ff-only", "merge", "rebase"]],
			[&"auto_fetch_minutes", "Auto-fetch", &"spin", [0, 99999, 1, " min"]],
			[&"auto_fetch_on_metered", "Auto-fetch on metered connections", &"check"],
			[&"terminal_command", "Terminal", &"line", "Platform default"],
			[&"clone_folder", "Clone folder", &"line", "Folder of the last clone"],
			[&"ignore_hint", "Suggest folders to ignore", &"check"],
			[&"save_without_asking", "Save edits without asking", &"check"],
			[&"cherry_pick_record_origin", "Note the original commit in cherry-picks", &"check"],
		],
	],
	[
		"Worktrees",
		[
			[&"worktree_template", "New worktree folders", &"line", ".worktrees/{branch_slug}"],
			[&"branch_prefix", "Branch prefix", &"line", "None"],
		],
	],
	[
		"Interface",
		[
			[&"theme", "Theme", &"option", ["System", "Dark", "Light"], ["system", "dark", "light"]],
			[&"language", "Language", &"option", ["System", "English", "Italian"],
				["system", "en", "it"]],
			[&"accent", "Accent colour", &"color"],
			[&"interface_size", "Interface size", &"option", ["90%", "100%", "110%", "125%", "150%"],
				[90, 100, 110, 125, 150]],
			[&"system_title_bar", "Use the system title bar", &"check"],
			[&"search_context", "Search context lines", &"spin", [0, 10, 1, ""]],
			[&"graph_lanes", "Graph lanes", &"spin", [2, 64, 1, ""]],
			[&"avatars", "Show profile pictures", &"check"],
			[&"avatar_providers", "Picture sources", &"providers"],
		],
	],
	[
		"Diff",
		[
			[&"code_size", "Code size", &"spin", [9, 24, 1, " px"]],
			[&"diff_minimap", "Show minimap", &"check"],
			[&"added_color", "Added colour", &"change_color"],
			[&"removed_color", "Removed colour", &"change_color"],
			[&"count_lines", "Count lines in", &"patterns", "*"],
			[&"count_words", "Count words in", &"patterns", "*.md"],
			[&"count_chars", "Count characters in", &"patterns", "*.txt"],
		],
	],
]
## Settings shown only on one platform: key -> `OS.get_name()`.
const PLATFORM_ONLY: Dictionary[StringName, String] = {&"system_title_bar": "Windows"}
const DETAILS: Dictionary = {
	&"pull_mode": "How Pull integrates the remote branch into the current branch",
	&"auto_fetch_minutes": "Minutes between automatic fetches; 0 turns auto-fetch off",
	&"auto_fetch_on_metered": "Off, auto-fetch waits while the connection is metered (a phone hotspot, a capped plan)",
	&"terminal_command": "The command for Open terminal here; {path} is replaced by the folder. On an SSH host, {command} is replaced by the ssh command (without it the platform's terminal opens). Leave empty for the platform's terminal.",
	&"clone_folder": "Where Clone puts repositories. Empty uses the folder of the last clone.",
	&"worktree_template": "Relative paths start at the repository root. {repo_parent}, {repo_name}, {repo}, {branch_slug} and {branch} are filled in.",
	&"branch_prefix": "Starts the name of new worktrees' branches, for example caleb/",
	&"theme": "System follows the operating system's dark or light mode",
	&"language": "System follows the operating system's language",
	&"accent": "Used for selections, focused fields and active controls",
	&"added_color": "Added lines in diffs, the minimap and change counts, in both themes",
	&"removed_color": "Removed lines in diffs, the minimap and change counts, in both themes",
	&"interface_size": "The size of everything, on top of the screen's own scale",
	&"code_size": "Text in diffs and code in the Markdown preview. Ctrl+wheel over a diff changes it too.",
	&"ignore_hint": "Offers to ignore a folder such as node_modules/ when it fills Changes",
	&"save_without_asking": "Ticking lines, Commit, Stage, Shelve or Discard on a file you are editing saves it first instead of asking",
	&"cherry_pick_record_origin": "Every cherry-pick made here adds a line naming the commit it came from: (cherry picked from commit …)",
	&"system_title_bar": "The window's own title bar, with the menus in a row under it. Off, the menus share gitbello's title row with the window buttons.",
	&"diff_minimap": "A small picture of the whole diff beside it. Off, only the strip of change marks shows.",
	&"search_context": "Lines Search shows above and below each match",
	&"count_lines": "Files whose diff header counts the lines added and removed. Patterns as in .gitignore.",
	&"count_words": "Files whose diff header counts the words added and removed: runs of letters and digits, whatever the line breaks",
	&"count_chars": "Files whose diff header counts every character added and removed, spaces and line breaks included",
	&"graph_lanes": "Lanes History's graph draws; lanes past them share one grey lane",
	&"avatars": "Looks up authors' pictures by email on GitHub, GitLab, Gravatar and Libravatar. Off, avatars show initials.",
	&"avatar_providers": "Which services are asked for profile pictures. GitHub and GitLab get the email; Gravatar and Libravatar a hash of it.",
}
## The settings that hold lists of patterns (Array in DEFAULTS and
## `_current_value`, so they compare).
const PATTERN_KEYS: Array[StringName] = [&"count_lines", &"count_words", &"count_chars"]
const DEFAULTS: Dictionary = {
	&"pull_mode": "ff-only",
	&"auto_fetch_minutes": 10,
	&"auto_fetch_on_metered": false,
	&"terminal_command": "",
	&"clone_folder": "",
	&"worktree_template": ".worktrees/{branch_slug}",
	&"branch_prefix": "",
	&"theme": "system",
	&"language": "system",
	&"accent": "",
	&"added_color": "",
	&"removed_color": "",
	&"interface_size": 100,
	&"code_size": 13,
	&"diff_minimap": true,
	&"system_title_bar": false,
	&"ignore_hint": true,
	&"save_without_asking": false,
	&"cherry_pick_record_origin": false,
	&"search_context": 0,
	&"count_lines": ["*"],
	&"count_words": ["*.md", "*.markdown", "*.txt", "*.rst", "*.adoc", "*.tex"],
	&"count_chars": [],
	&"graph_lanes": 12,
	&"avatars": true,
	&"avatar_providers": AvatarPictures.PROVIDERS,
}

var categories: ItemList = ItemList.new()
var search: FilterField = FILTER_FIELD.instantiate() as FilterField
var shortcuts: ShortcutsPage = ShortcutsPage.new()

var _list: VBoxContainer = VBoxContainer.new()
var _error: Label = Label.new()
var _rows: Array[Dictionary] = []
var _headers: Array[Label] = []
var _refreshers: Dictionary[StringName, Callable] = {}
var _category: String = "General"
var _refreshing: bool = false
var _reset: FormDialog = FORM.instantiate() as FormDialog
var _reset_all: Button
var _scroll: ScrollContainer = ScrollContainer.new()
var _shortcut_header: Label = Label.new()
var _shortcut_hits: Button = Button.new()


func _init() -> void:
	add_to_group(ThemeManager.CODE_GROUP)
	title = "Settings"
	ok_button_text = "Close"
	min_size = Vector2i(820, 520)
	_reset_all = add_button("Reset All…", false, &"reset")
	_reset_all.icon = AppTheme.icon(&"Reload")
	_reset_all.tooltip_text = "Every setting back to its default"
	custom_action.connect(_on_custom_action)

	var content: VBoxContainer = VBoxContainer.new()
	content.add_theme_constant_override(&"separation", 8)
	add_child(content)
	var layout: HBoxContainer = HBoxContainer.new()
	layout.add_theme_constant_override(&"separation", 12)
	layout.size_flags_vertical = Control.SIZE_EXPAND_FILL
	content.add_child(layout)

	var left: VBoxContainer = VBoxContainer.new()
	left.custom_minimum_size.x = 190.0
	layout.add_child(left)
	search.placeholder = "Filter settings"
	left.add_child(search)
	categories.size_flags_vertical = Control.SIZE_EXPAND_FILL
	left.add_child(categories)

	_scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	layout.add_child(_scroll)
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_list.add_theme_constant_override(&"separation", 4)
	_scroll.add_child(_list)
	shortcuts.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	shortcuts.hide()
	shortcuts.capturing_changed.connect(func(on: bool) -> void: dialog_close_on_escape = not on)
	layout.add_child(shortcuts)
	_error.theme_type_variation = &"ErrorLabel"
	_error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_error.hide()
	content.add_child(_error)
	_build()

	categories.item_selected.connect(_on_category_selected)
	search.changed.connect(_filter)

	add_child(_reset)


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		_translate()
		_filter()
	elif what in [NOTIFICATION_THEME_CHANGED, Control.NOTIFICATION_THEME_CHANGED] and is_node_ready() and visible:
		# Ctrl+wheel over a diff may have changed the code size.
		_refresh(&"code_size")


func _ready() -> void:
	_translate()
	get_ok_button().theme_type_variation = &"PrimaryButton"
	for row: Dictionary in _rows:
		(row.label as Label).custom_minimum_size.x = get_theme_constant(&"label_width", THEME_TYPE)
	_refresh(&"")


func open() -> void:
	search.set_text("")
	_refresh(&"")
	_filter()
	reset_size()
	popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE),
			get_theme_constant(&"height", THEME_TYPE)))
	search.focus_text()


func show_category(category: String) -> void:
	_category = category
	search.set_text("")
	if category == KEYBOARD:
		shortcuts.reset_view()
	_filter()


## Opens Settings on the Keyboard page with its filter focused.
func open_shortcuts() -> void:
	open()
	show_category(KEYBOARD)
	shortcuts.focus_search()


func get_control(key: StringName) -> Control:
	for row: Dictionary in _rows:
		if row.key == key:
			return row.control as Control
	return null


func get_revert_button(key: StringName) -> Button:
	for row: Dictionary in _rows:
		if row.key == key:
			return row.revert as Button
	return null


func reset_to_defaults() -> void:
	var values: Dictionary = DEFAULTS.duplicate()
	values.erase(&"theme")
	var error: String = Core.set_settings(values)
	if not error.is_empty():
		_show_error(&"", error)
		return
	get_tree().call_group(DiffPanel.GROUP, &"set_minimap_enabled", bool(DEFAULTS[&"diff_minimap"]))
	get_tree().call_group(TitleRow.GROUP, &"refresh")
	get_tree().call_group(CommitList.GROUP, &"graph_lanes_changed")
	AvatarPictures.shared().set_enabled(bool(DEFAULTS[&"avatars"]))
	AvatarPictures.shared().reset()
	Core.set_theme_choice(String(DEFAULTS[&"theme"]))
	ThemeManager.apply(self)
	L10n.apply(String(DEFAULTS[&"language"]))
	_refresh(&"")
	_show_error(&"", "")


func _build() -> void:
	for category: Array in CATEGORIES:
		var category_name: String = category[0]
		categories.add_item(category_name)
		categories.set_item_metadata(categories.item_count - 1, category_name)
		var header: Label = Label.new()
		header.text = category_name
		header.set_meta(&"category", category_name)
		header.theme_type_variation = &"HeaderSmall"
		_list.add_child(header)
		_headers.append(header)
		for row: Array in category[1]:
			var platform: String = PLATFORM_ONLY.get(row[0], "")
			if platform.is_empty() or platform == OS.get_name() or platform == TitleRow.platform_override:
				_add_row(category_name, row)
	categories.add_item(KEYBOARD)
	categories.set_item_metadata(categories.item_count - 1, KEYBOARD)
	# While searching: how many shortcuts match, opening them on Keyboard.
	_shortcut_header.theme_type_variation = &"HeaderSmall"
	_list.add_child(_shortcut_header)
	_shortcut_hits.theme_type_variation = &"ToolbarButton"
	_shortcut_hits.icon = AppTheme.icon(&"Keyboard")
	_shortcut_hits.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_shortcut_hits.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	_shortcut_hits.pressed.connect(func() -> void:
		var query: String = search.text()
		show_category(KEYBOARD)
		shortcuts.search.set_text(query)
		shortcuts.focus_search())
	_list.add_child(_shortcut_hits)


func _add_row(category: String, definition: Array) -> void:
	var key: StringName = definition[0]
	var box: HBoxContainer = HBoxContainer.new()
	box.custom_minimum_size.y = 34.0
	box.add_theme_constant_override(&"separation", 8)
	var label: Label = Label.new()
	label.text = definition[1]
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	label.clip_text = true
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	label.tooltip_text = DETAILS.get(key, definition[1])
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	box.add_child(label)

	var control: Control = _create_control(key, definition[2], definition.slice(3))
	var editor: Control = control.get_meta(&"editor", control) as Control
	control.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	control.tooltip_text = label.tooltip_text
	box.add_child(control)
	var revert: Button = Button.new()
	revert.icon = AppTheme.icon(&"Reload")
	revert.theme_type_variation = &"ToolbarButton"
	revert.tooltip_text = "Back to the default"
	revert.pressed.connect(func() -> void: _set_value(key, DEFAULTS[key]))
	var revert_slot: CenterContainer = CenterContainer.new()
	revert_slot.custom_minimum_size = Vector2(32, 34)
	revert_slot.add_child(revert)
	box.add_child(revert_slot)
	_list.add_child(box)
	_rows.append({
		"key": key,
		"category": category,
		"text": definition[1],
		"details": DETAILS.get(key, ""),
		"row": box,
		"label": label,
		"control": editor,
		"revert": revert,
	})


func _create_control(key: StringName, kind: StringName, options: Array) -> Control:
	match kind:
		&"line":
			var line: LineEdit = LineEdit.new()
			line.placeholder_text = options[0]
			line.set_meta(&"placeholder", options[0])
			line.text_submitted.connect(func(_text: String) -> void: _commit_line(key, line))
			line.focus_exited.connect(func() -> void: _commit_line(key, line))
			_refreshers[key] = func() -> void: line.text = String(_current_value(key))
			return line
		&"spin":
			var spin: SpinBox = SpinBox.new()
			spin.min_value = options[0][0]
			spin.max_value = options[0][1]
			spin.step = options[0][2]
			spin.suffix = options[0][3]
			spin.set_meta(&"suffix", options[0][3])
			spin.alignment = HORIZONTAL_ALIGNMENT_RIGHT
			spin.value_changed.connect(func(value: float) -> void: _set_value(key, int(value)))
			_refreshers[key] = func() -> void: spin.set_value_no_signal(int(_current_value(key)))
			return spin
		&"color":
			return _create_color_control(key)
		&"change_color":
			return _create_change_color_control(key)
		&"providers":
			return _create_providers_control(key)
		&"patterns":
			return _create_patterns_control(key, String(options[0]))
		&"check":
			var check: CheckBox = CheckBox.new()
			check.toggled.connect(func(on: bool) -> void: _set_value(key, on))
			_refreshers[key] = func() -> void: check.set_pressed_no_signal(bool(_current_value(key)))
			return check
		_:
			var option: OptionButton = OptionButton.new()
			var labels: Array = options[0]
			var values: Array = options[1]
			for label: String in labels:
				option.add_item(label)
				option.set_item_metadata(option.item_count - 1, label)
			option.item_selected.connect(func(index: int) -> void: _set_value(key, values[index]))
			_refreshers[key] = func() -> void:
				option.select(maxi(0, values.find(_current_value(key))))
			return option


func _create_color_control(key: StringName) -> Control:
	var row: HBoxContainer = HBoxContainer.new()
	row.add_theme_constant_override(&"separation", 2)
	var picker: ColorPickerButton = ColorPickerButton.new()
	picker.edit_alpha = false
	picker.custom_minimum_size.x = 64.0
	var swatches: Array[Button] = []
	var group: ButtonGroup = ButtonGroup.new()
	group.allow_unpress = true
	picker.color_changed.connect(func(color: Color) -> void: _set_value(key, _stored_accent(color)))
	for preset: Color in AppTheme.ACCENT_PRESETS:
		var swatch: Button = Button.new()
		swatch.icon = AppTheme.swatch(preset)
		swatch.theme_type_variation = &"ToolbarButton"
		swatch.toggle_mode = true
		swatch.button_group = group
		swatch.tooltip_text = "#" + preset.to_html(false)
		swatch.pressed.connect(func() -> void: _set_value(key, _stored_accent(preset)))
		swatches.append(swatch)
		row.add_child(swatch)
	row.add_child(picker)
	row.set_meta(&"editor", picker)
	_refreshers[key] = func() -> void:
		var color: Color = ThemeManager.configured_accent()
		picker.color = color
		for i: int in swatches.size():
			swatches[i].set_pressed_no_signal(AppTheme.ACCENT_PRESETS[i].is_equal_approx(color))
	return row


## A toggle per profile picture provider (`AvatarPictures.PROVIDERS`),
## usable while "Show profile pictures" is on.
func _create_providers_control(key: StringName) -> Control:
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"ChipRow"
	var toggles: Array[Button] = []
	for i: int in AvatarPictures.PROVIDERS.size():
		var toggle: Button = Button.new()
		toggle.text = AvatarPictures.PROVIDER_NAMES[i]
		toggle.auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
		toggle.theme_type_variation = &"ToolbarButton"
		toggle.toggle_mode = true
		toggle.toggled.connect(func(_on: bool) -> void:
			var chosen: Array = []
			for j: int in toggles.size():
				if toggles[j].button_pressed:
					chosen.append(AvatarPictures.PROVIDERS[j])
			_set_value(key, chosen))
		toggles.append(toggle)
		row.add_child(toggle)
	row.set_meta(&"editor", toggles[0])
	_refreshers[key] = func() -> void:
		var chosen: Array = _current_value(key)
		var shown: bool = bool(_current_value(&"avatars"))
		for i: int in toggles.size():
			toggles[i].set_pressed_no_signal(AvatarPictures.PROVIDERS[i] in chosen)
			toggles[i].disabled = not shown
	return row


## A count list's patterns as chips with × and a + for the next one; every
## edit saves at once.
func _create_patterns_control(key: StringName, placeholder: String) -> Control:
	var chips: PatternChips = PatternChips.new()
	chips.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	chips.set_field(placeholder, 120.0)
	chips.pattern_added.connect(func(pattern: String) -> void:
		var patterns: Array = _current_value(key)
		if pattern not in patterns:
			patterns.append(pattern)
			_set_value(key, patterns))
	chips.pattern_removed.connect(func(index: int) -> void:
		var patterns: Array = _current_value(key)
		patterns.remove_at(index)
		_set_value(key, patterns))
	chips.set_meta(&"editor", chips)
	_refreshers[key] = func() -> void: chips.show_patterns(PackedStringArray(_current_value(key) as Array))
	return chips


## A picker for the colour of added or removed lines; it shows the theme's
## own colour until one is chosen.
func _create_change_color_control(key: StringName) -> Control:
	# In a row, so the picker keeps the accent picker's width.
	var row: HBoxContainer = HBoxContainer.new()
	var picker: ColorPickerButton = ColorPickerButton.new()
	picker.edit_alpha = false
	picker.custom_minimum_size.x = 64.0
	row.add_child(picker)
	row.set_meta(&"editor", picker)
	picker.color_changed.connect(func(color: Color) -> void:
		var own: Color = _theme_change_color(key)
		_set_value(key, "" if color.is_equal_approx(own) else "#" + color.to_html(false)))
	_refreshers[key] = func() -> void:
		var color: Color = ThemeManager.configured_color(key)
		picker.color = color if color.a > 0.0 else _theme_change_color(key)
	return row


## The theme's own colour for `key` (`added_color` or `removed_color`).
func _theme_change_color(key: StringName) -> Color:
	var p: AppTheme.Palette = AppTheme.palette(ThemeManager.light)
	return p.added if key == &"added_color" else p.removed


func _commit_line(key: StringName, line: LineEdit) -> void:
	if not _refreshing:
		_set_value(key, line.text.strip_edges())


func _set_value(key: StringName, value: Variant) -> bool:
	if _refreshing:
		return true
	var error: String = _validation_error(key, value)
	if error.is_empty() and _current_value(key) != value:
		if key == &"theme":
			Core.set_theme_choice(String(value))
			ThemeManager.apply(self)
		elif key == &"language":
			error = L10n.set_choice(String(value))
		else:
			error = Core.set_settings({key: value})
			if error.is_empty() and key in [&"accent", &"added_color", &"removed_color"]:
				ThemeManager.apply(self)
			elif error.is_empty() and key == &"code_size":
				ThemeManager.set_code_size(self, int(value))
			elif error.is_empty() and key == &"interface_size":
				ThemeManager.apply_scale(get_tree().root)
			elif error.is_empty() and key == &"diff_minimap":
				get_tree().call_group(DiffPanel.GROUP, &"set_minimap_enabled", bool(value))
			elif error.is_empty() and key == &"system_title_bar":
				get_tree().call_group(TitleRow.GROUP, &"refresh")
			elif error.is_empty() and key == &"search_context":
				get_tree().call_group(SearchView.GROUP, &"context_lines_changed")
			elif error.is_empty() and key == &"graph_lanes":
				get_tree().call_group(CommitList.GROUP, &"graph_lanes_changed")
			elif error.is_empty() and key == &"avatars":
				AvatarPictures.shared().set_enabled(bool(value))
				_refresh(&"avatar_providers")
			elif error.is_empty() and key == &"avatar_providers":
				AvatarPictures.shared().reset()
	_show_error(key, error)
	if error.is_empty():
		_refresh(key)
	return error.is_empty()


func _validation_error(key: StringName, value: Variant) -> String:
	var text: String = str(value).strip_edges()
	match key:
		&"worktree_template":
			return "Enter a worktree folder template." if text.is_empty() else ""
		&"branch_prefix":
			return Core.branch_prefix_error(text)
	return ""


func _current_value(key: StringName) -> Variant:
	if key == &"theme":
		return Core.theme_choice()
	if key == &"avatar_providers" or key in PATTERN_KEYS:
		return Array(Core.settings().get(key, PackedStringArray()) as PackedStringArray)
	return Core.settings().get(key, DEFAULTS[key])


func _refresh(key: StringName) -> void:
	_refreshing = true
	for k: StringName in _refreshers:
		if key.is_empty() or k == key:
			_refreshers[k].call()
	for row: Dictionary in _rows:
		if key.is_empty() or row.key == key:
			var is_default: bool = _current_value(row.key) == DEFAULTS[row.key]
			(row.revert as Button).visible = not is_default
	_refreshing = false


func _filter() -> void:
	var query: String = search.text().strip_edges().to_lower()
	categories.deselect_all()
	for i: int in categories.item_count:
		if query.is_empty() and String(categories.get_item_metadata(i)) == _category:
			categories.select(i)
	var shown_categories: Dictionary = {}
	for row: Dictionary in _rows:
		var described: String = "%s %s %s %s" % [row.text, row.details, tr(row.text), tr(row.details)]
		var shown: bool = query in described.to_lower() if not query.is_empty() else row.category == _category
		(row.row as Control).visible = shown
		if shown:
			shown_categories[row.category] = true
	for header: Label in _headers:
		header.visible = not query.is_empty() and shown_categories.has(String(header.get_meta(&"category")))
	var keyboard: bool = query.is_empty() and _category == KEYBOARD
	_scroll.visible = not keyboard
	shortcuts.visible = keyboard
	_reset_all.visible = not keyboard
	var hits: int = shortcuts.count_matches(query) if not query.is_empty() else 0
	_shortcut_header.visible = hits > 0
	_shortcut_hits.visible = hits > 0
	_shortcut_hits.text = tr("Matching shortcuts: %d") % hits


func _show_error(key: StringName, text: String) -> void:
	var message: String = tr(L10n.config_error(text))
	_error.text = message
	_error.visible = not text.is_empty()
	_error.tooltip_text = _error.text
	if key != &"":
		var control: Control = get_control(key)
		if control != null:
			control.tooltip_text = message if not text.is_empty() else tr(String(DETAILS.get(key, "")))


func _stored_accent(color: Color) -> String:
	return "" if color.is_equal_approx(AppTheme.DEFAULT_ACCENT) else "#" + color.to_html(false)


func _on_category_selected(index: int) -> void:
	show_category(String(categories.get_item_metadata(index)))


func _translate() -> void:
	title = tr("Settings")
	ok_button_text = tr("Close")
	search.placeholder = tr("Filter settings")
	_reset_all.text = tr("Reset All…")
	_reset_all.tooltip_text = tr("Every setting back to its default")
	for i: int in categories.item_count:
		categories.set_item_text(i, tr(String(categories.get_item_metadata(i))))
	for header: Label in _headers:
		header.text = tr(String(header.get_meta(&"category")))
	_shortcut_header.text = tr(KEYBOARD)
	for row: Dictionary in _rows:
		var label: Label = row.label
		label.text = tr(row.text)
		label.tooltip_text = tr(row.details)
		(row.revert as Button).tooltip_text = tr("Back to the default")
		var control: Control = row.control
		control.tooltip_text = label.tooltip_text
		if control is OptionButton:
			var option: OptionButton = control
			for i: int in option.item_count:
				option.set_item_text(i, tr(String(option.get_item_metadata(i))))
		elif control is LineEdit:
			(control as LineEdit).placeholder_text = tr(String(control.get_meta(&"placeholder", "")))
		elif control is SpinBox:
			(control as SpinBox).suffix = tr(String(control.get_meta(&"suffix", "")))


func _on_custom_action(action: StringName) -> void:
	if action == &"reset":
		ask_reset()


## Asks before every setting goes back to its default.
func ask_reset() -> void:
	_reset.begin("Reset settings", "Reset", func(_values: Dictionary) -> void: reset_to_defaults())
	_reset.narrow()
	_reset.set_ok_icon(AppTheme.icon(&"Undo"))
	_reset.make_destructive()
	_reset.add_note("Every setting goes back to its default.")
	_reset.open()
