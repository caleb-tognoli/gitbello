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
## meanwhile (a reload keeps the old counts until then, and opening the window
## again starts from the last ones). A reload changes only the chips and lines
## whose data changed, so the focus, the selected line and the scroll stay.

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
## `_shown_source` while the lines have to be filled from scratch.
const NOTHING_SHOWN: int = -3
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
var _edits_divider: VSeparator = null
## The sources' chips, in `_source_rows`' order.
var _source_chips: Array[IgnoreSourceChip] = []
## The source whose lines the tree holds (`NOTHING_SHOWN` before any).
var _shown_source: int = NOTHING_SHOWN
## The files it holds while that is `EDITS`.
var _shown_edits: PackedStringArray = PackedStringArray()
## `RepoSession.ignore_rules_revision()` of what is shown.
var _revision: int = -1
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
			_shown_source = NOTHING_SHOWN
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
		_shown_source = NOTHING_SHOWN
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
	_shown_source = NOTHING_SHOWN
	_session.watch_ignore_rules(true)
	_rebuild()
	# No wider than the window, less a margin on each side.
	var room: Vector2i = Vector2i(get_tree().root.get_visible_rect().size) - Vector2i(48, 48)
	popup_centered(Vector2i(mini(get_theme_constant(&"width", THEME_TYPE), room.x),
			mini(get_theme_constant(&"height", THEME_TYPE), room.y)))
	OwnedWindow.keep_above(self)


# A load that found nothing new leaves everything as it is.
func _on_rules_ready(_job: int) -> void:
	if not visible:
		return
	if _session.ignore_rules_revision() == _revision and _session.edits_hidden() == _edits:
		_update_loading()
	else:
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


## The lines' rows (for tests).
func line_tree() -> Tree:
	return _lines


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
	if not _host_block(index).is_empty():
		return
	OpenWith.open_path(String(_source_rows[index]["path"]))


## Why source `index`'s file can't be opened from its host now, or "".
func _host_block(index: int) -> String:
	var on_host: bool = not IgnoreSourceChip.host_of(_source_rows[index]).is_empty()
	return ActionRegistry.gated(&"diff.open_file") if on_host else ""


func _chip_nodes() -> Array[IgnoreSourceChip]:
	var out: Array[IgnoreSourceChip] = _source_chips.duplicate()
	if _edits_chip != null:
		out.append(_edits_chip)
	return out


func _rebuild() -> void:
	if _session == null:
		return
	var chosen: String = String(_source_rows[_source]["name"]) if _source >= 0 and _source < _source_rows.size() else ""
	_revision = _session.ignore_rules_revision()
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
	var moved: bool = _sync_chips()
	var before: int = _source
	if _source != EDITS or _edits_chip == null:
		_source = selected if not _source_rows.is_empty() else -1
		var now: String = String(_source_rows[_source]["name"]) if _source >= 0 else ""
		if chosen != now or chosen.is_empty():
			_shown_source = NOTHING_SHOWN
		elif _shown_source == before:
			# The same file, perhaps at another index.
			_shown_source = _source
	_update_chips(moved or _source != before)
	_fill_lines()
	_update_loading()


## Makes the chips match the sources, keeping the chip of each file still
## listed; whether chips came, went or moved.
func _sync_chips() -> bool:
	var old: Dictionary[String, IgnoreSourceChip] = {}
	for each: IgnoreSourceChip in _source_chips:
		old[_source_key(each.source)] = each
	var before: Array[IgnoreSourceChip] = _source_chips
	_source_chips = []
	for i: int in _source_rows.size():
		var key: String = _source_key(_source_rows[i])
		var source_chip: IgnoreSourceChip = old.get(key, null)
		if source_chip == null:
			source_chip = IgnoreSourceChip.new()
			source_chip.set_source(_source_rows[i])
			source_chip.chosen.connect(func() -> void: _choose_source(_source_chips.find(source_chip)))
			source_chip.open_requested.connect(func() -> void: open_source(_source_chips.find(source_chip)))
			source_chip.menu_requested.connect(func(at: Vector2) -> void:
				_open_chip_menu(at, _source_chips.find(source_chip)))
			_chips.add_child(source_chip)
		else:
			old.erase(key)
			if source_chip.source != _source_rows[i]:
				source_chip.set_source(_source_rows[i])
		if source_chip.get_index() != i:
			_chips.move_child(source_chip, i)
		_source_chips.append(source_chip)
	for gone: IgnoreSourceChip in old.values():
		_chips.remove_child(gone)
		gone.queue_free()
	return _sync_edits_chip() or before != _source_chips


func _sync_edits_chip() -> bool:
	if _edits.is_empty():
		if _edits_chip == null:
			return false
		for node: Control in [_edits_divider, _edits_chip]:
			_chips.remove_child(node)
			node.queue_free()
		_edits_divider = null
		_edits_chip = null
		return true
	var row: Dictionary = {"kind": "edits", "name": "", "path": "", "exists": true,
		"hidden_count": _edits.size(), "tracked_count": 0}
	if _edits_chip != null:
		if _edits_chip.source != row:
			_edits_chip.set_source(row)
		return false
	_edits_divider = VSeparator.new()
	_chips.add_child(_edits_divider)
	_edits_chip = IgnoreSourceChip.new()
	_edits_chip.set_source(row)
	_edits_chip.chosen.connect(_choose_source.bind(EDITS))
	_edits_chip.menu_requested.connect(_open_edits_menu)
	_chips.add_child(_edits_chip)
	return true


static func _source_key(row: Dictionary) -> String:
	return "%s:%s" % [row["kind"], row["path"]]


func _choose_source(index: int) -> void:
	if index == _source or index == -1:
		return
	_source = index
	_line = -1
	_update_chips(true)
	_fill_lines()


## Marks the chosen chip; `reveal` scrolls it into view (not on a reload that
## leaves the chips as they were: the user may have scrolled them).
func _update_chips(reveal: bool) -> void:
	for i: int in _source_chips.size():
		if _source_chips[i].selected != (i == _source):
			_source_chips[i].selected = i == _source
	if _edits_chip != null and _edits_chip.selected != (_source == EDITS):
		_edits_chip.selected = _source == EDITS
	if reveal:
		# Once the row is laid out.
		_reveal_selected.call_deferred()


func _reveal_selected() -> void:
	if _source == EDITS and _edits_chip != null:
		_chip_row.reveal(_edits_chip)
	elif _source >= 0 and _source < _source_chips.size():
		_chip_row.reveal(_source_chips[_source])


func _open_chip_menu(at_position: Vector2, index: int) -> void:
	var missing: bool = not bool(_source_rows[index]["exists"])
	var path: String = String(_source_rows[index]["path"])
	var on_host: bool = not IgnoreSourceChip.host_of(_source_rows[index]).is_empty()
	var why: String = tr("On an SSH host") if on_host else ""
	_chip_menu.open([ActionMenu.item(tr("Open file"), open_source.bind(index), &"ExternalLink",
			missing or not _host_block(index).is_empty(), _host_block(index)),
		ActionMenu.item(tr("Show in file manager"), OS.shell_show_in_file_manager.bind(path), &"Folder",
			missing or on_host, why)],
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


# Changes only the rows that differ while the same file is shown.
func _fill_lines() -> void:
	var old: Array[Dictionary] = _line_rows
	var kept: int = _line
	_line_rows = []
	if _source == EDITS:
		_fill_edits(kept)
		return
	if _source >= 0:
		_line_rows = _session.ignore_lines(_source)
	_filling = true
	if _shown_source != _source or _lines.get_root() == null:
		_lines.clear()
		_lines.create_item()
		old = []
	_shown_source = _source
	var root: TreeItem = _lines.get_root()
	for i: int in _line_rows.size():
		if i >= old.size():
			_fill_line(_lines.create_item(root), _line_rows[i])
		elif old[i] != _line_rows[i]:
			_fill_line(root.get_child(i), _line_rows[i])
	for i: int in range(old.size() - 1, _line_rows.size() - 1, -1):
		root.get_child(i).free()
	_line = _kept_line(kept, old)
	var picked: TreeItem = _lines.get_selected()
	if _line >= 0 and (picked == null or picked.get_index() != _line):
		root.get_child(_line).select(0)
	elif _line < 0:
		_lines.deselect_all()
	_filling = false
	_show_hidden()


## Where the selected line `kept` of the rows `old` is now: the same index,
## or the line with its text when lines were added or removed above it. -1
## when there is no such row.
func _kept_line(kept: int, old: Array[Dictionary]) -> int:
	if kept >= 0 and kept < old.size() and (kept >= _line_rows.size() or _line_rows[kept]["text"] != old[kept]["text"]):
		for i: int in _line_rows.size():
			if _line_rows[i]["text"] == old[kept]["text"]:
				return i
	return kept if kept >= 0 and kept < _line_rows.size() else -1


func _fill_line(item: TreeItem, line: Dictionary) -> void:
	for column: int in 2:
		item.set_custom_font(column, _mono)
		item.set_custom_font_size(column, _mono_size)
	item.set_text(0, str(int(line["number"])))
	item.set_text_alignment(0, HORIZONTAL_ALIGNMENT_RIGHT)
	item.set_custom_color(0, get_theme_color(&"comment_color", THEME_TYPE))
	item.set_text(1, String(line["text"]))
	var effect: String = _effect(line)
	item.set_tooltip_text(1, String(line["text"]) + ("\n" + effect if not effect.is_empty() else ""))
	item.clear_custom_color(1)
	item.set_icon(1, null)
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


## The "Edits hidden" chip's list: one row per file, Show edits again above.
func _fill_edits(kept: int) -> void:
	if _shown_source == EDITS and _shown_edits == _edits:
		_show_hidden()
		return
	_filling = true
	_shown_source = EDITS
	_shown_edits = _edits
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
