class_name FoldedFilesDialog
extends AcceptDialog
## Repository → Folded files… (docs/FOLDED_FILES.md): the groups whose files
## the file lists fold under a header. First this repository's own groups
## (titled with its name, shared by its worktrees), then every repository's.
## Each section's New adds an empty group with its name ready to type over,
## and New's ▾ adds a template; each group row (`FoldedGroupRow`) turns it on
## or off, renames, edits patterns and deletes. A global group's check box
## folds it in this repository or not. Every edit saves at once. Last in the
## repository's section, a fixed Generated row lists the patterns its
## `.gitattributes` mark `linguist-generated`, switched like the others.

const THEME_TYPE: StringName = &"FoldedFilesDialog"
const SECTIONS: PackedStringArray = ["repo", "global"]

var _session: RepoSession = null
## `RepoSession.folded_settings()` as last read.
var _settings: Dictionary = {}
var _scroll: ScrollContainer = ScrollContainer.new()
var _box: VBoxContainer = VBoxContainer.new()
var _error: Label = Label.new()
var _rows: Dictionary[String, Array] = {}
## The Generated row (null when nothing is marked).
var _generated_row: FoldedGroupRow = null
var _adds: Dictionary[String, SplitButton] = {}
## New's ▾ menu (its templates).
var _templates: ActionMenu = ActionMenu.new()
## What to type in after the next rebuild: `{section, index, what}` (`what`
## is `name` or `pattern`).
var _focus_after: Dictionary = {}
## A rebuild waits while a field is typed in.
var _stale: bool = false
## Rows being taken down: their fields' focus loss edits nothing.
var _busy: bool = false


func _ready() -> void:
	title = tr("Folded files")
	ok_button_text = tr("Close")
	var root: VBoxContainer = VBoxContainer.new()
	add_child(root)
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	root.add_child(_scroll)
	_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_box.add_theme_constant_override(&"separation", get_theme_constant(&"separation", THEME_TYPE))
	_scroll.add_child(_box)
	_error.theme_type_variation = &"FoldedFilesError"
	_error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_error.visible = false
	root.add_child(_error)
	add_child(_templates)
	visibility_changed.connect(func() -> void:
		if not visible:
			_watch(false))


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		title = tr("Folded files")
		ok_button_text = tr("Close")
		if _session != null:
			_rebuild()


## Shows the groups of `session`'s repository.
func open(session: RepoSession) -> void:
	_watch(false)
	_session = session
	_watch(true)
	_error.visible = false
	_rebuild()
	popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE), get_theme_constant(&"height", THEME_TYPE)))


## Each section's title, then a line per group (for tests):
## `[on|off] Name 3 · *.lock Cargo.lock`.
func lines() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for section: String in SECTIONS:
		out.append("# " + _section_title(section))
		for row: FoldedGroupRow in group_rows(section):
			var patterns: PackedStringArray = PackedStringArray(row.group.get("patterns", PackedStringArray()))
			out.append("[%s] %s %d · %s" % ["on" if row.switch().button_pressed else "off", row.group_name(),
					int(row.group.get("count", 0)), " ".join(patterns)])
		if section == "repo" and _generated_row != null:
			var row: FoldedGroupRow = _generated_row
			var fixed: PackedStringArray = PackedStringArray(row.group.get("patterns", PackedStringArray()))
			out.append("[%s] %s %d · %s (fixed)" % ["on" if row.switch().button_pressed else "off",
					row.group_name(), int(row.group.get("count", 0)), " ".join(fixed)])
	return out


## The rows of `section` (`repo` or `global`).
func group_rows(section: String) -> Array[FoldedGroupRow]:
	var out: Array[FoldedGroupRow] = []
	for row: Variant in _rows.get(section, []):
		out.append(row as FoldedGroupRow)
	return out


## The Generated row, or null when the attributes mark nothing.
func generated_row() -> FoldedGroupRow:
	return _generated_row


## The templates New's ▾ offers in `section` that can be picked (for tests).
func add_labels(section: String) -> PackedStringArray:
	_fill_templates(section)
	var out: PackedStringArray = PackedStringArray()
	for i: int in _templates.item_count:
		if not _templates.is_item_separator(i) and not _templates.is_item_disabled(i):
			out.append(_templates.get_item_text(i))
	return out


## The New button of `section`.
func add_button_of(section: String) -> SplitButton:
	return _adds.get(section)


## Opens New's ▾ menu of `section` under its button.
func show_templates(section: String) -> void:
	var under: SplitButton = _adds.get(section)
	if under == null:
		return
	_fill_templates(section)
	_templates.open_at(under.get_screen_position() + Vector2(0.0, under.size.y))


## New's ▾ menu (for tests).
func templates_menu() -> ActionMenu:
	return _templates


## Adds an empty group (`template` "") or a template to `section`.
func add_group(section: String, template: String = "") -> void:
	var groups: Array[Dictionary] = _groups(section)
	if template.is_empty():
		var base: String = tr("New group")
		var group_name: String = base
		var n: int = 2
		while _has_name(groups, group_name):
			group_name = "%s %d" % [base, n]
			n += 1
		groups.append({"name": group_name, "patterns": PackedStringArray(), "on": true})
		_focus_after = {"section": section, "index": groups.size() - 1, "what": "name"}
	else:
		for found: Dictionary in _session.folded_templates():
			if String(found["name"]) == template and not _has_name(groups, template):
				groups.append(found)
	_save(section, groups)


func _watch(on: bool) -> void:
	if _session == null:
		return
	for entry: Array in [[_session.folded_changed, _on_changed], [_session.status_changed, _on_changed]]:
		var sig: Signal = entry[0]
		var callable: Callable = entry[1]
		if on and not sig.is_connected(callable):
			sig.connect(callable)
		elif not on and sig.is_connected(callable):
			sig.disconnect(callable)


func _on_changed() -> void:
	if not visible:
		return
	if _typing():
		_stale = true
		return
	_rebuild()


func _typing() -> bool:
	for section: String in SECTIONS:
		for row: FoldedGroupRow in group_rows(section):
			if row.is_typing():
				return true
	return false


func _rebuild() -> void:
	_stale = false
	_settings = _session.folded_settings()
	_busy = true
	for child: Node in _box.get_children():
		_box.remove_child(child)
		child.queue_free()
	_busy = false
	_rows.clear()
	_adds.clear()
	_generated_row = null
	for section: String in SECTIONS:
		_build_section(section)
	if not _focus_after.is_empty():
		var rows: Array[FoldedGroupRow] = group_rows(String(_focus_after["section"]))
		var index: int = int(_focus_after["index"])
		var what: String = String(_focus_after["what"])
		_focus_after = {}
		if index < rows.size():
			if what == "name":
				rows[index].start_rename()
			else:
				rows[index].start_pattern()


func _section_title(section: String) -> String:
	return String(_settings.get("repo_name", "")) if section == "repo" else tr("Every repository")


func _build_section(section: String) -> void:
	var header: HBoxContainer = HBoxContainer.new()
	_box.add_child(header)
	var label: Label = Label.new()
	label.text = _section_title(section)
	label.theme_type_variation = &"FoldedFilesSection"
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	header.add_child(label)
	var add: SplitButton = SplitButton.new()
	# Not "New": Italian needs the masculine for a group.
	add.text = tr("New (group)")
	add.icon = AppTheme.icon(&"Add")
	add.tooltip_text = tr("New group")
	add.menu_tooltip = "Groups from a template"
	add.pressed.connect(add_group.bind(section, ""))
	add.menu_requested.connect(show_templates.bind(section))
	header.add_child(add)
	_adds[section] = add
	var rows: Array = []
	var groups: Array = _settings.get(section, [])
	var off: PackedStringArray = PackedStringArray(_settings.get("global_off", PackedStringArray()))
	for i: int in groups.size():
		var group: Dictionary = groups[i]
		var row: FoldedGroupRow = FoldedGroupRow.new()
		var on: bool = bool(group.get("on", true))
		if section == "global":
			on = on and not off.has(String(group["name"]))
		_box.add_child(row)
		row.setup(group, section == "global", on)
		row.switched.connect(_on_switched.bind(section, i))
		row.name_changed.connect(_on_renamed.bind(section, i))
		row.pattern_added.connect(_on_pattern_added.bind(section, i))
		row.pattern_removed.connect(_on_pattern_removed.bind(section, i))
		row.menu_chosen.connect(_on_menu.bind(section, i))
		rows.append(row)
	_rows[section] = rows
	var generated: Dictionary = _settings.get("generated", {})
	if section == "repo" and not generated.is_empty():
		_generated_row = FoldedGroupRow.new()
		_box.add_child(_generated_row)
		_generated_row.setup(generated, false, bool(generated.get("on", true)), true)
		_generated_row.switched.connect(_on_generated_switched)
		_generated_row.menu_chosen.connect(_on_generated_menu)
	elif groups.is_empty():
		var empty: Label = Label.new()
		empty.text = tr("No groups")
		empty.theme_type_variation = &"FoldedFilesCount"
		_box.add_child(empty)
	if section == "repo":
		_box.add_child(HSeparator.new())


func _fill_templates(section: String) -> void:
	var entries: Array = [ActionMenu.title(tr("Templates"))]
	var groups: Array[Dictionary] = _groups(section)
	for template: Dictionary in _session.folded_templates():
		var template_name: String = String(template["name"])
		var there: bool = _has_name(groups, template_name)
		entries.append(ActionMenu.item(tr(template_name), add_group.bind(section, template_name), &"FileList", there,
				tr("A group has that name") if there else ", ".join(PackedStringArray(template["patterns"]))))
	_templates.fill(entries)


func _on_switched(on: bool, section: String, index: int) -> void:
	if _busy:
		return
	if section == "global":
		var groups_now: Array[Dictionary] = _groups(section)
		var name_here: String = String(groups_now[index]["name"])
		var off: PackedStringArray = _global_off()
		if on:
			off.erase(name_here)
		elif not off.has(name_here):
			off.append(name_here)
		_save_repo(_groups("repo"), off)
		if on and not bool(groups_now[index]["on"]):
			# Stored as off in every repository: the window no longer offers
			# that, so checking it turns it on.
			groups_now[index]["on"] = true
			_save(section, groups_now)
		return
	var groups: Array[Dictionary] = _groups(section)
	groups[index]["on"] = on
	_save(section, groups)


func _on_generated_switched(on: bool) -> void:
	if _busy:
		return
	_show_error(_session.set_generated_folded(on))
	_rebuild()


## ⋯'s `open:<n>`: opens the Generated group's source file n.
func _on_generated_menu(id: String) -> void:
	var generated: Dictionary = _settings.get("generated", {})
	var sources: Array = generated.get("sources", [])
	var index: int = int(id.trim_prefix("open:"))
	if id.begins_with("open:") and index < sources.size():
		RepoOps.opener.call(String((sources[index] as Dictionary).get("file", "")))


func _on_renamed(new_name: String, section: String, index: int) -> void:
	if _busy:
		return
	var groups: Array[Dictionary] = _groups(section)
	var old: String = String(groups[index]["name"])
	if _has_name(groups, new_name):
		_rebuild()
		return
	groups[index]["name"] = new_name
	if section == "global" and _global_off().has(old):
		# This repository keeps it off under its new name.
		var off: PackedStringArray = _global_off()
		off[off.find(old)] = new_name
		_save_repo(_groups("repo"), off)
	_save(section, groups)


func _on_pattern_added(pattern: String, section: String, index: int) -> void:
	if _busy:
		return
	var groups: Array[Dictionary] = _groups(section)
	var patterns: PackedStringArray = PackedStringArray(groups[index]["patterns"])
	if not patterns.has(pattern):
		patterns.append(pattern)
		groups[index]["patterns"] = patterns
	_focus_after = {"section": section, "index": index, "what": "pattern"}
	_save(section, groups)


func _on_pattern_removed(pattern_index: int, section: String, index: int) -> void:
	if _busy:
		return
	var groups: Array[Dictionary] = _groups(section)
	var patterns: PackedStringArray = PackedStringArray(groups[index]["patterns"])
	patterns.remove_at(pattern_index)
	groups[index]["patterns"] = patterns
	_save(section, groups)


func _on_menu(id: String, section: String, index: int) -> void:
	if _busy:
		return
	var groups: Array[Dictionary] = _groups(section)
	match id:
		"rename":
			group_rows(section)[index].start_rename()
		"delete":
			var gone: String = String(groups[index]["name"])
			groups.remove_at(index)
			if section == "global" and _global_off().has(gone):
				var off: PackedStringArray = _global_off()
				off.erase(gone)
				_save_repo(_groups("repo"), off)
			_save(section, groups)


## `section`'s groups as `set_*_folded` takes them (counts left out).
func _groups(section: String) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for group: Dictionary in _settings.get(section, []):
		out.append({"name": String(group["name"]), "patterns": PackedStringArray(group["patterns"]),
			"on": bool(group.get("on", true))})
	return out


func _global_off() -> PackedStringArray:
	return PackedStringArray(_settings.get("global_off", PackedStringArray())).duplicate()


static func _has_name(groups: Array[Dictionary], group_name: String) -> bool:
	for group: Dictionary in groups:
		if String(group["name"]) == group_name:
			return true
	return false


func _save(section: String, groups: Array[Dictionary]) -> void:
	if section == "repo":
		_save_repo(groups, _global_off())
	else:
		_show_error(_session.set_global_folded(groups))
	_rebuild()


func _save_repo(groups: Array[Dictionary], off: PackedStringArray) -> void:
	_show_error(_session.set_repo_folded(groups, off))
	_settings = _session.folded_settings()


func _show_error(text: String) -> void:
	_error.text = tr("Couldn't save: %s") % text if not text.is_empty() else ""
	_error.visible = not text.is_empty()


func _input(event: InputEvent) -> void:
	# A field left: show what changed meanwhile.
	if _stale and event is InputEventMouseButton and not _typing():
		_rebuild.call_deferred()
