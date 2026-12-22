class_name IgnoreRulesDialog
extends AcceptDialog
## Repository → Ignore rules… (docs/IGNORE_RULES.md §2): a chip per
## file git reads ignore rules from, the widest first (the global file as
## "Global setting", `info/exclude` as "My computer", then the root and nested
## `.gitignore` files; it opens on the root one) with how many paths each
## hides; under it, the chosen file's lines (comments
## dimmed, `!` lines marked, unused rules muted, rules matching tracked files
## with a warning) and, beside them, what the selected line hides: a short
## recap and the paths. Add (one rule, or what a template lacks), Remove
## and Stop tracking… sit above the lines and run through `IgnoreOps`, with
## Undo; a chip opens its file on middle-click and has a menu on right-click.
## After the sources, an "Edits hidden" chip lists the tracked files whose
## local edits are hidden (skip-worktree), with Show edits again; it only
## shows while there are some. While it is open the rules reload with every
## status change. A load draws the files and their lines first; the counts
## follow once git has checked them, with the loading line along the top
## meanwhile (a reload keeps the old counts until then).

const THEME_TYPE: StringName = &"IgnoreRulesDialog"
## The toolbar's buttons: id, label, icon, tooltip. Add is a `SplitButton`
## whose ▾ ("add_more") lists templates; Stop tracking… only shows for a rule
## matching tracked files.
const BUTTONS: Array[Array] = [
	["add", "Add", &"Add", "New rule in this file"],
	["remove", "Remove", &"Remove", "The selected rule"],
	["untrack", "Stop tracking…", &"GitIgnore", "Files this rule matches; they stay on disk"],
	["show_edits", "Show edits again", &"Restore", "The selected file's edits show in Changes again"],
]
## `_source` while the "Edits hidden" chip is chosen.
const EDITS: int = -2
## Lines of source chips shown before they scroll.
const CHIP_LINES: int = 3

var _ops: IgnoreOps = null
var _session: RepoSession = null
## The source chips, wrapping onto `CHIP_LINES` lines and scrolling past them.
var _chip_row: ChipFlow = ChipFlow.new()
var _chips: HFlowContainer = _chip_row.content()
var _chip_menu: ActionMenu = ActionMenu.new()
var _lines: Tree = Tree.new()
var _recap: HBoxContainer = HBoxContainer.new()
var _hidden: IgnoreHiddenList = IgnoreHiddenList.new()
var _buttons: Dictionary[String, Button] = {}
## Add's ▾: the templates.
var _add_popover: GitignoreTemplatePopover = GitignoreTemplatePopover.new()
var _source_rows: Array[Dictionary] = []
var _line_rows: Array[Dictionary] = []
var _source: int = -1
var _line: int = -1
## Tree rows are being filled by code: their selection is not the user's.
var _filling: bool = false
var _mono: Font = null
var _mono_size: int = 0
## The files whose local edits are hidden, and their chip (null without any).
var _edits: PackedStringArray = PackedStringArray()
var _edits_chip: IgnoreSourceChip = null
## The loading line while git works out what the lines decide.
var _loading: LoadingIndicator = LoadingIndicator.new()


func _ready() -> void:
	# Not exclusive: the Ignore dialog and the confirmations open over it, and
	# the main window stays usable (`OwnedWindow` keeps this one above it).
	exclusive = false
	title = tr("Ignore rules")
	ok_button_text = tr("Close")
	# The loading line draws over the whole content.
	var stack: MarginContainer = MarginContainer.new()
	add_child(stack)
	var box: VBoxContainer = VBoxContainer.new()
	stack.add_child(box)
	stack.add_child(_loading)
	_chip_row.max_lines = CHIP_LINES
	box.add_child(_chip_row)
	box.add_child(HSeparator.new())
	var split: HSplitContainer = HSplitContainer.new()
	split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	box.add_child(split)
	var left: VBoxContainer = VBoxContainer.new()
	split.add_child(left)
	var toolbar: HBoxContainer = HBoxContainer.new()
	left.add_child(toolbar)
	for entry: Array in BUTTONS:
		var action_button: Button = (SplitButton.new() as Button) if entry[0] == "add" else Button.new()
		action_button.set_meta(&"label", entry[1])
		action_button.set_meta(&"tooltip", entry[3])
		action_button.icon = AppTheme.icon(entry[2])
		action_button.pressed.connect(press.bind(String(entry[0])))
		toolbar.add_child(action_button)
		_buttons[String(entry[0])] = action_button
	var add: SplitButton = _buttons["add"] as SplitButton
	add.menu_tooltip = "Rules from a template"
	add.menu_requested.connect(press.bind("add_more"))
	_add_popover.chosen.connect(_on_add)
	add_child(_add_popover)
	_lines.hide_root = true
	_lines.columns = 2
	_lines.set_column_expand(0, false)
	_lines.select_mode = Tree.SELECT_ROW
	_lines.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_lines.item_selected.connect(_on_line_selected)
	left.add_child(_lines)
	var right: VBoxContainer = VBoxContainer.new()
	split.add_child(right)
	_recap.custom_minimum_size.y = _buttons["add"].get_combined_minimum_size().y
	right.add_child(_recap)
	_hidden.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_hidden.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	right.add_child(_hidden)
	add_child(_chip_menu)
	visibility_changed.connect(func() -> void:
		if not visible and _session != null:
			_session.watch_ignore_rules(false))
	_apply_texts()
	_apply_theme()


func _notification(what: int) -> void:
	if not is_node_ready():
		return
	if what == NOTIFICATION_TRANSLATION_CHANGED:
		title = tr("Ignore rules")
		ok_button_text = tr("Close")
		_apply_texts()
		if _session != null:
			_rebuild()
	elif what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()


func _apply_texts() -> void:
	for each: Button in _buttons.values():
		var label: String = String(each.get_meta(&"label"))
		each.text = tr(label) if not label.is_empty() else ""
		each.tooltip_text = tr(String(each.get_meta(&"tooltip")))


func _apply_theme() -> void:
	_lines.custom_minimum_size.x = get_theme_constant(&"lines_width", THEME_TYPE)
	# Line numbers and lines in the diff font. A column that does not expand
	# needs a width for its numbers.
	_mono = get_theme_font(&"font", &"DiffView")
	# The diffs' font at its default size: the code size is for diffs only.
	_mono_size = AppTheme.DEFAULT_CODE_SIZE
	var digits: float = _mono.get_string_size("0000", HORIZONTAL_ALIGNMENT_LEFT, -1, _mono_size).x
	_lines.set_column_custom_minimum_width(0, ceili(digits) + get_theme_constant(&"inner_item_margin_left", &"Tree")
			+ get_theme_constant(&"inner_item_margin_right", &"Tree") + get_theme_constant(&"h_separation", &"Tree"))
	_recap.add_theme_constant_override(&"separation", get_theme_constant(&"recap_separation", THEME_TYPE))
	if _session != null:
		_rebuild()


## Shows the ignore rules of `ops`' worktree, kept up to date while open.
func open(ops: IgnoreOps) -> void:
	if _session != null and _session.ignore_rules_ready.is_connected(_on_rules_ready):
		_session.ignore_rules_ready.disconnect(_on_rules_ready)
		_session.ignore_lines_ready.disconnect(_on_rules_ready)
		_session.job_finished.disconnect(_on_job_finished)
		_session.job_cancelled.disconnect(_on_job_cancelled)
		_session.watch_ignore_rules(false)
	_ops = ops
	_session = ops.session
	_hidden.session = _session
	_session.ignore_rules_ready.connect(_on_rules_ready)
	_session.ignore_lines_ready.connect(_on_rules_ready)
	_session.job_finished.connect(_on_job_finished)
	_session.job_cancelled.connect(_on_job_cancelled)
	_source = -1
	_line = -1
	_session.watch_ignore_rules(true)
	_rebuild()
	# No wider than the window, less a margin on each side.
	var room: Vector2i = Vector2i(get_tree().root.get_visible_rect().size) - Vector2i(48, 48)
	popup_centered(Vector2i(mini(get_theme_constant(&"width", THEME_TYPE), room.x),
			mini(get_theme_constant(&"height", THEME_TYPE), room.y)))
	OwnedWindow.keep_above(self)


func _on_rules_ready(_job: int) -> void:
	if visible:
		_rebuild()


# A load that failed or was dropped sends no rules: the loading line stops.
func _on_job_finished(_job: int, _label: String, _ok: bool, _error: Dictionary) -> void:
	_update_loading()


func _on_job_cancelled(_job: int, _label: String) -> void:
	_update_loading()


func _update_loading() -> void:
	if visible and _session != null and _session.ignore_rules_loading():
		_loading.show_loading(false)
	else:
		_loading.hide_loading()


## Whether the loading line runs (for tests; it shows after a short delay).
func loading() -> bool:
	return _session != null and _session.ignore_rules_loading()


## `name  hides` per source chip (for tests).
func sources() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for each: IgnoreSourceChip in _chip_nodes():
		out.append(each.text())
	return out


## The "Edits hidden" chip, or null when no file's edits are hidden.
func edits_chip() -> IgnoreSourceChip:
	return _edits_chip


## Chooses the "Edits hidden" chip.
func select_edits() -> void:
	if _edits_chip != null:
		_choose_source(EDITS)


## `number  text  effect` per line of the chosen source (for tests; the
## effect is the line's tooltip).
func lines() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for line: Dictionary in _line_rows:
		out.append("%d  %s  %s" % [int(line["number"]), String(line["text"]), _effect(line)])
	return out


## The recap above the hidden paths, its parts joined by ", " (for tests).
func recap() -> String:
	var parts: PackedStringArray = PackedStringArray()
	for child: Node in _recap.get_children():
		var label: Label = child as Label
		if label != null:
			parts.append(label.text)
	return ", ".join(parts)


func hidden_list() -> IgnoreHiddenList:
	return _hidden


func button(id: String) -> Button:
	return _buttons.get(id, null)


## Add's ▾ templates (for tests).
func add_popover() -> GitignoreTemplatePopover:
	return _add_popover


func chip(index: int) -> IgnoreSourceChip:
	var chips: Array[IgnoreSourceChip] = _chip_nodes()
	return chips[index] if index >= 0 and index < chips.size() else null


## The row of source chips (for tests).
func chip_row() -> ChipFlow:
	return _chip_row


func chip_menu() -> ActionMenu:
	return _chip_menu


func select_source(index: int) -> void:
	if index >= 0 and index < _source_rows.size():
		_choose_source(index)


## Selects the line whose text is `text` in the chosen source.
func select_line_text(text: String) -> bool:
	var root: TreeItem = _lines.get_root()
	if root == null:
		return false
	if _source == EDITS:
		var at: int = _edits.find(text)
		if at >= 0:
			root.get_child(at).select(0)
		return at >= 0
	for i: int in _line_rows.size():
		if String(_line_rows[i]["text"]) == text:
			root.get_child(i).select(0)
			return true
	return false


func press(id: String) -> void:
	var line: Dictionary = _line_rows[_line] if _line >= 0 and _line < _line_rows.size() else {}
	if _source == EDITS:
		if id == "show_edits" and _ops != null and _line >= 0 and _line < _edits.size():
			_ops.show_edits(PackedStringArray([_edits[_line]]))
		return
	match id:
		"add":
			if _ops != null:
				_ops.open_pattern("")
		"add_more":
			if _session != null:
				_add_popover.open_below(_buttons["add"], Core.gitignore_suggestions(_session.repo_path()), "",
						false, _template_complete)
		"remove":
			if _is_rule(line):
				_ops.remove_rule(_source, _line, String(line["text"]))
		"untrack":
			if int(line.get("tracked_count", 0)) > 0:
				_ops.confirm_untrack(_source, _line, int(line["tracked_count"]), String(line["text"]))


## Opens source `index`'s file in its default app (like Open).
func open_source(index: int) -> void:
	if index < 0 or index >= _source_rows.size() or not bool(_source_rows[index]["exists"]):
		return
	RepoOps.opener.call(String(_source_rows[index]["path"]))


func _chip_nodes() -> Array[IgnoreSourceChip]:
	var out: Array[IgnoreSourceChip] = []
	for child: Node in _chips.get_children():
		if child is IgnoreSourceChip and not child.is_queued_for_deletion():
			out.append(child as IgnoreSourceChip)
	return out


func _rebuild() -> void:
	if _session == null:
		return
	var chosen: String = String(_source_rows[_source]["name"]) if _source >= 0 and _source < _source_rows.size() else ""
	_source_rows = _session.ignore_sources()
	_edits = _session.edits_hidden() if not _source_rows.is_empty() else PackedStringArray()
	# The chosen source again, else the root `.gitignore` (the sources list
	# the global file and My computer before it).
	var selected: int = -1
	for i: int in _source_rows.size():
		if String(_source_rows[i]["name"]) == chosen:
			selected = i
	for i: int in _source_rows.size():
		if selected < 0 and String(_source_rows[i]["kind"]) == "root":
			selected = i
	selected = maxi(selected, 0)
	for child: Node in _chips.get_children():
		_chips.remove_child(child)
		child.queue_free()
	for i: int in _source_rows.size():
		var source_chip: IgnoreSourceChip = IgnoreSourceChip.new()
		source_chip.set_source(_source_rows[i])
		source_chip.chosen.connect(_choose_source.bind(i))
		source_chip.open_requested.connect(open_source.bind(i))
		source_chip.menu_requested.connect(_open_chip_menu.bind(i))
		_chips.add_child(source_chip)
	_edits_chip = null
	if not _edits.is_empty():
		_chips.add_child(VSeparator.new())
		_edits_chip = IgnoreSourceChip.new()
		_edits_chip.set_source({"kind": "edits", "name": "", "path": "", "exists": true,
			"hidden_count": _edits.size(), "tracked_count": 0})
		_edits_chip.chosen.connect(_choose_source.bind(EDITS))
		_edits_chip.menu_requested.connect(_open_edits_menu)
		_chips.add_child(_edits_chip)
	if _source == EDITS and _edits_chip != null:
		_update_chips()
		_fill_lines()
		_update_loading()
		return
	_source = selected if not _source_rows.is_empty() else -1
	_update_chips()
	_fill_lines()
	_update_loading()


func _choose_source(index: int) -> void:
	if index == _source:
		return
	_source = index
	_line = -1
	_update_chips()
	_fill_lines()


func _update_chips() -> void:
	var chips: Array[IgnoreSourceChip] = _chip_nodes()
	for i: int in chips.size():
		chips[i].selected = i == _source or (chips[i] == _edits_chip and _source == EDITS)
	# Once the row is laid out.
	_reveal_selected.call_deferred()


# Looks the chip up when it runs: the lines' chips go when the checked
# rules replace them.
func _reveal_selected() -> void:
	var chips: Array[IgnoreSourceChip] = _chip_nodes()
	if _source == EDITS and _edits_chip != null:
		_chip_row.reveal(_edits_chip)
	elif _source >= 0 and _source < chips.size():
		_chip_row.reveal(chips[_source])


func _open_chip_menu(at_position: Vector2, index: int) -> void:
	var missing: bool = not bool(_source_rows[index]["exists"])
	var path: String = String(_source_rows[index]["path"])
	_chip_menu.open([ActionMenu.item(tr("Open file"), open_source.bind(index), &"ExternalLink", missing),
		ActionMenu.item(tr("Show in file manager"), OS.shell_show_in_file_manager.bind(path), &"Folder", missing)],
		at_position)


## The "Edits hidden" chip's menu: show every file's edits again.
func _open_edits_menu(at_position: Vector2) -> void:
	_chip_menu.open([ActionMenu.item(tr("Show all edits again"), func() -> void:
		if _ops != null and not _edits.is_empty():
			_ops.show_edits(_edits), &"Restore")], at_position)


## "Hides 3 paths" and "1 tracked file matches", for a source's tooltip.
static func hides_text(hidden: int, tracked: int) -> String:
	var text: String = _t("Hides 1 path") if hidden == 1 else _t("Hides %d paths") % hidden
	if tracked > 0:
		text += "\n" + (_t("1 tracked file matches") if tracked == 1 else _t("%d tracked files match") % tracked)
	return text


func _fill_lines() -> void:
	var kept: int = _line
	_line_rows.clear()
	if _source == EDITS:
		_fill_edits(kept)
		return
	if _source >= 0:
		_line_rows = _session.ignore_lines(_source)
	_filling = true
	_lines.clear()
	var root: TreeItem = _lines.create_item()
	for i: int in _line_rows.size():
		var line: Dictionary = _line_rows[i]
		var item: TreeItem = _lines.create_item(root)
		for column: int in 2:
			item.set_custom_font(column, _mono)
			item.set_custom_font_size(column, _mono_size)
		item.set_text(0, str(int(line["number"])))
		item.set_text_alignment(0, HORIZONTAL_ALIGNMENT_RIGHT)
		item.set_custom_color(0, get_theme_color(&"comment_color", THEME_TYPE))
		item.set_text(1, String(line["text"]))
		var effect: String = _effect(line)
		item.set_tooltip_text(1, String(line["text"]) + ("\n" + effect if not effect.is_empty() else ""))
		match String(line["kind"]):
			"comment", "blank":
				item.set_custom_color(1, get_theme_color(&"comment_color", THEME_TYPE))
			"negation":
				item.set_custom_color(1, get_theme_color(&"negation_color", THEME_TYPE))
		if bool(line["unused"]):
			item.set_custom_color(1, get_theme_color(&"unused_color", THEME_TYPE))
		elif int(line["tracked_count"]) > 0:
			item.set_icon(1, AppTheme.icon(&"StatusWarning"))
			item.set_icon_modulate(1, get_theme_color(&"tracked_color", THEME_TYPE))
	_line = kept if kept >= 0 and kept < _line_rows.size() else -1
	if _line >= 0:
		root.get_child(_line).select(0)
	_filling = false
	_show_hidden()


## The "Edits hidden" chip's list: one row per file, Show edits again above.
func _fill_edits(kept: int) -> void:
	_filling = true
	_lines.clear()
	var root: TreeItem = _lines.create_item()
	for path: String in _edits:
		var item: TreeItem = _lines.create_item(root)
		item.set_custom_font(1, _mono)
		item.set_custom_font_size(1, _mono_size)
		item.set_icon(0, AppTheme.icon(&"EditsHidden"))
		item.set_icon_modulate(0, get_theme_color(&"comment_color", THEME_TYPE))
		item.set_text(1, path)
		item.set_tooltip_text(1, path + "\n" + tr("Tracked; your local edits are not shown in Changes"))
	_line = kept if kept >= 0 and kept < _edits.size() else -1
	if _line >= 0:
		root.get_child(_line).select(0)
	_filling = false
	_show_hidden()


## The files of the "Edits hidden" chip (for tests).
func edits() -> PackedStringArray:
	return _edits


## What a line does, for its tooltip: "Hides 3 files, 1 folder; 2 tracked
## files match", "Brings back 1 file", "Matches nothing".
static func _effect(line: Dictionary) -> String:
	var parts: PackedStringArray = PackedStringArray()
	var counted: PackedStringArray = _counts(line)
	if not counted.is_empty():
		parts.append(_t("Hides %s") % ", ".join(counted))
	var tracked: int = int(line["tracked_count"])
	if tracked > 0:
		parts.append(_t("1 tracked file matches") if tracked == 1 else _t("%d tracked files match") % tracked)
	var back: int = int(line["reincluded"])
	if back > 0:
		parts.append(_t("Brings back 1 file") if back == 1 else _t("Brings back %d files") % back)
	if bool(line["unused"]):
		parts.append(_t("Matches nothing"))
	return "; ".join(parts)


## "2 files", "1 folder": what a line hides.
static func _counts(line: Dictionary) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var files: int = int(line["hidden_files"])
	var folders: int = int(line["hidden_folders"])
	if files > 0:
		out.append(_t("1 file") if files == 1 else _t("%d files") % files)
	if folders > 0:
		out.append(_t("1 folder") if folders == 1 else _t("%d folders") % folders)
	return out


## `key` translated, as a String (`translate` returns a StringName).
static func _t(key: String) -> String:
	return String(TranslationServer.translate(key))


static func _is_rule(line: Dictionary) -> bool:
	return String(line.get("kind", "")) in ["rule", "negation"]


func _on_line_selected() -> void:
	if _filling:
		return
	var item: TreeItem = _lines.get_selected()
	_line = item.get_index() if item != null else -1
	_show_hidden()


func _show_hidden() -> void:
	var on_edits: bool = _source == EDITS
	for id: String in ["add", "remove"]:
		_buttons[id].visible = not on_edits
	_buttons["show_edits"].visible = on_edits
	if on_edits:
		_hidden.show_line(-1, -1)
		_fill_recap({})
		_buttons["untrack"].visible = false
		_buttons["show_edits"].disabled = _line < 0
		return
	var line: Dictionary = _line_rows[_line] if _line >= 0 and _line < _line_rows.size() else {}
	_hidden.show_line(_source, _line if _is_rule(line) else -1)
	_fill_recap(line if _is_rule(line) else {})
	_buttons["remove"].disabled = not _is_rule(line)
	_buttons["untrack"].visible = int(line.get("tracked_count", 0)) > 0
	# Ignore files on an SSH host are read-only (docs/SSH.md).
	if _session != null and _session.is_ssh():
		for id: String in ["add", "remove"]:
			_buttons[id].disabled = true
			_buttons[id].tooltip_text = tr("On an SSH host")


## The selected rule's recap, icon and count per part: files and folders it
## hides, tracked files it matches, files it brings back, or that it matches
## nothing. Empty without a rule.
func _fill_recap(line: Dictionary) -> void:
	for child: Node in _recap.get_children():
		_recap.remove_child(child)
		child.queue_free()
	if line.is_empty():
		return
	var parts: Array[Array] = []
	var files: int = int(line["hidden_files"])
	var folders: int = int(line["hidden_folders"])
	if files > 0:
		parts.append([&"TextFile", tr("1 file") if files == 1 else tr("%d files") % files, &""])
	if folders > 0:
		parts.append([&"Folder", tr("1 folder") if folders == 1 else tr("%d folders") % folders, &""])
	var tracked: int = int(line["tracked_count"])
	if tracked > 0:
		parts.append([&"StatusWarning", tr("1 tracked") if tracked == 1 else tr("%d tracked") % tracked, &"tracked_color"])
	var back: int = int(line["reincluded"])
	if back > 0:
		parts.append([&"Undo", tr("Brings back 1 file") if back == 1 else tr("Brings back %d files") % back, &"negation_color"])
	if bool(line["unused"]):
		parts.append([&"", tr("Matches nothing"), &"unused_color"])
	var side: float = float(get_theme_constant(&"marker_size", &"WorktreeChip"))
	for part: Array in parts:
		var color: Color = get_theme_color(StringName(part[2]), THEME_TYPE) if part[2] != &"" else Color.WHITE
		if part[0] != &"":
			var icon: TextureRect = TextureRect.new()
			icon.texture = AppTheme.icon(part[0])
			icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
			icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
			icon.custom_minimum_size = Vector2(side, side)
			icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
			icon.modulate = color
			_recap.add_child(icon)
		var label: Label = Label.new()
		label.text = String(part[1])
		if part[2] != &"":
			label.add_theme_color_override(&"font_color", color)
		_recap.add_child(label)


## Whether the file a template goes to by default (the global file for an
## editor's or a system's, else the root `.gitignore`) has all its rules.
func _template_complete(template: String) -> bool:
	if _session == null or _source_rows.is_empty():
		return false
	var rule: Dictionary = {"target": "global" if IgnoreOps.is_global_template(template) else "shared", "dir": ""}
	return _session.ignore_template_lines(template, rule).is_empty()


func _on_add(template: String) -> void:
	if _ops != null:
		_ops.open_template(template)
