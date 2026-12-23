class_name OperationLogDialog
extends AcceptDialog
## Edit → Operation log… (UX.md Operation log): what moved the repository's
## branches, tags and checkouts, newest first, with a filter. The selected
## entry lists the refs it moved; Restore (the button, the row's menu, Enter)
## puts every ref back to just before it, after a confirmation listing what
## moves, is recreated, deleted or kept.

const THEME_TYPE: StringName = &"ManageDialog"
const VERB: int = 0
const OBJECT: int = 1
const CHIP: int = 2
const TIME: int = 3
## Each job label's verb (English; translated where shown). Unknown labels
## show as themselves.
const VERBS: Dictionary[String, String] = {
	"commit": "Commit", "amend": "Amend", "undo commit": "Undo commit", "checkout": "Switch",
	"create branch": "Branch", "rename branch": "Rename", "delete branch": "Delete",
	"undo branch delete": "Undo delete", "create tag": "Tag", "delete tag": "Delete",
	"delete ref": "Delete", "merge": "Merge", "rebase": "Rebase", "undo rebase": "Undo rebase",
	"pull": "Pull", "fetch": "Fetch", "auto-fetch": "Fetch", "fetch tag": "Fetch", "reset": "Reset",
	"cherry-pick": "Cherry-pick", "revert": "Revert", "abort": "Abort", "continue": "Continue",
	"skip": "Skip", "absorb": "Absorb", "fold in": "Fold in", "edit history": "Rewrite",
	"reword": "Reword", "squash": "Squash", "fixup": "Fixup", "drop": "Drop",
	"new task": "Worktree", "add worktree": "Worktree", "remove worktree": "Remove",
	"clean up worktrees": "Clean up", "undo new worktree": "Undo worktree",
	"restore operation": "Restore", "undo restore": "Undo restore", "outside": "Outside",
	"restack": "Restack", "continue restack": "Restack", "undo restack": "Undo restack", "push stack": "Push",
}
## The confirmation's sections, in order: plan action → heading.
const SECTIONS: Array[Array] = [["move", "Moves"], ["recreate", "Recreates"], ["delete", "Deletes"],
		["keep", "Kept"]]

var _filter: LineEdit = LineEdit.new()
var _tree: Tree = Tree.new()
var _restore: Button = null
var _empty: Label = Label.new()
var _menu: ActionMenu = ActionMenu.new()
var _confirm: ConfirmationDialog = ConfirmationDialog.new()
var _confirm_body: VBoxContainer = VBoxContainer.new()
var _ops: RepoOps = null
var _session: RepoSession = null
var _entries: Array[Dictionary] = []
## The entry whose plan the confirmation waits for or shows, or -1.
var _asked: int = -1
var _now: int = 0
## The chips the rows noted in the Tree's last finished draw: `[branch, rect]`.
var _chips: Array[Array] = []
## The chips noted by the draw in progress. The Tree can draw more than once
## in a frame (a selected entry opening its refs moves the rows below), so
## each draw starts its own list rather than adding to the frame's.
var _drawing_chips: Array[Array] = []
var _chip_layer: Control = Control.new()


func _ready() -> void:
	title = tr("Operation log")
	ok_button_text = tr("Close")
	var box: VBoxContainer = VBoxContainer.new()
	add_child(box)
	_filter.placeholder_text = tr("Filter")
	_filter.clear_button_enabled = true
	_filter.right_icon = AppTheme.icon(&"Search")
	_filter.text_changed.connect(func(_text: String) -> void: _rebuild())
	_filter.gui_input.connect(_on_filter_input)
	box.add_child(_filter)
	_tree.hide_root = true
	_tree.columns = 4
	_tree.set_column_expand(VERB, false)
	_tree.set_column_expand(CHIP, false)
	_tree.set_column_expand(TIME, false)
	_tree.set_column_custom_minimum_width(VERB, 124)
	_tree.set_column_custom_minimum_width(CHIP, 130)
	_tree.set_column_custom_minimum_width(TIME, 90)
	_tree.select_mode = Tree.SELECT_ROW
	_tree.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_tree.item_selected.connect(_on_selected)
	_tree.item_activated.connect(restore_selected)
	_tree.item_mouse_selected.connect(_on_mouse_selected)
	_tree.gui_input.connect(_on_tree_input)
	_chip_layer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_chip_layer.clip_contents = true
	_chip_layer.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_chip_layer.draw.connect(_paint_chips)
	# Emitted once the Tree's cells are drawn: their notes are complete.
	_tree.draw.connect(_on_tree_drawn)
	_tree.add_child(_chip_layer)
	box.add_child(_tree)
	_empty.theme_type_variation = &"DimLabel"
	_empty.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_empty.hide()
	box.add_child(_empty)
	_restore = add_button(tr("Restore…"), true, "restore")
	_restore.icon = Actions.icon(&"oplog.restore")
	custom_action.connect(func(action: StringName) -> void:
		if action == &"restore":
			restore_selected())
	add_child(_menu)
	_confirm.ok_button_text = tr("Restore")
	_confirm.get_ok_button().theme_type_variation = &"PrimaryButton"
	_confirm.confirmed.connect(_on_confirmed)
	_confirm_body.add_theme_constant_override(&"separation", 6)
	_confirm.add_child(_confirm_body)
	add_child(_confirm)
	_confirm.get_ok_button().icon = Actions.icon(&"oplog.restore")
	FormDialog.align_right(_confirm, _confirm.get_ok_button())


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		title = tr("Operation log")
		_filter.placeholder_text = tr("Filter")
		_restore.text = tr("Restore…")
		_confirm.ok_button_text = tr("Restore")
		if _session != null:
			_rebuild()


## Shows the operation log of `ops`' repository.
func open(ops: RepoOps) -> void:
	if _session != null and _session.oplog_loaded.is_connected(_on_loaded):
		_session.oplog_loaded.disconnect(_on_loaded)
		_session.restore_plan_ready.disconnect(_on_plan)
		_session.refs_changed.disconnect(_reload)
		_session.operation_changed.disconnect(_update_restore)
	_ops = ops
	_session = ops.session
	_session.oplog_loaded.connect(_on_loaded)
	_session.restore_plan_ready.connect(_on_plan)
	# Every logged change moves a ref; reading again also records outside ones.
	_session.refs_changed.connect(_reload)
	# Restore waits for a merge, rebase, … to end.
	_session.operation_changed.connect(_update_restore)
	_filter.text = ""
	_entries = []
	_rebuild()
	popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE) + 140, get_theme_constant(&"height", THEME_TYPE) + 80))
	_reload()
	_filter.grab_focus()


## The selected entry's id, or -1.
func selected_entry() -> int:
	var item: TreeItem = _tree.get_selected()
	while item != null and item.get_parent() != _tree.get_root():
		item = item.get_parent()
	return int(item.get_metadata(VERB)) if item != null else -1


## Selects entry `id` (for tests and the visual script).
func select_entry(id: int) -> void:
	var root: TreeItem = _tree.get_root()
	if root == null:
		return
	for item: TreeItem in root.get_children():
		if int(item.get_metadata(VERB)) == id:
			item.select(0)
			_tree.scroll_to_item(item)
			return


## Each shown entry as "verb · object · chip · time" (for tests).
func rows() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var root: TreeItem = _tree.get_root()
	if root != null:
		for item: TreeItem in root.get_children():
			out.append("%s · %s · %s · %s" % [item.get_text(VERB), item.get_text(OBJECT),
					String(item.get_metadata(CHIP)), item.get_text(TIME)])
	return out


## The selected entry's ref rows ("verb · text") (for tests).
func detail_rows() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	var item: TreeItem = _tree.get_selected()
	if item != null:
		for child: TreeItem in item.get_children():
			out.append("%s · %s" % [child.get_text(VERB), child.get_text(OBJECT)])
	return out


## Why Restore cannot run now, or "" (English).
func restore_block() -> String:
	if _session == null or not visible:
		return "Open the operation log"
	if not String(_session.operation()).is_empty():
		return "Finish the operation in progress first"
	if selected_entry() < 0:
		return "Select an entry"
	return ""


## Asks to restore to before the selected entry.
func restore_selected(_unused: Variant = null) -> void:
	var id: int = selected_entry()
	if id < 0 or not restore_block().is_empty():
		return
	_asked = id
	_fill_confirm({})
	_confirm.popup_centered(Vector2i(get_theme_constant(&"width", THEME_TYPE), 0))
	if _session.load_restore_plan(id) < 0:
		_asked = -1
		_set_body([_text_line(tr("Cannot restore here now"), &"WarningLabel")])


## The list (for the visual script).
func tree() -> Tree:
	return _tree


## The filter field (for tests and the visual script).
func filter_field() -> LineEdit:
	return _filter


## A row's menu (for the visual script).
func row_menu() -> ActionMenu:
	return _menu


## The Restore button (for tests and the visual script).
func restore_button() -> Button:
	return _restore


## The confirmation (for tests and the visual script).
func confirmation() -> ConfirmationDialog:
	return _confirm


## The confirmation's lines (for tests).
func confirmation_lines() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for line: Node in _confirm_body.get_children():
		var texts: PackedStringArray = PackedStringArray()
		for label: Label in line.find_children("*", "Label", true, false):
			texts.append(label.text)
		if line is Label:
			texts.append((line as Label).text)
		out.append(" ".join(texts))
	return out


func _reload() -> void:
	if _session != null and visible:
		_session.load_oplog()


func _on_loaded() -> void:
	_entries = _session.oplog_entries()
	_rebuild()


func _rebuild() -> void:
	var chosen: int = selected_entry()
	_now = int(Time.get_unix_time_from_system())
	_tree.clear()
	_chips.clear()
	_drawing_chips.clear()
	_chip_layer.queue_redraw()
	var root: TreeItem = _tree.create_item()
	var needle: String = _filter.text.strip_edges().to_lower()
	var here: String = String(_session.repo_path()) if _session != null else ""
	var shown: int = 0
	for entry: Dictionary in _entries:
		var row: Dictionary = describe(entry)
		if not needle.is_empty() and not String(row["search"]).to_lower().contains(needle):
			continue
		shown += 1
		var item: TreeItem = _tree.create_item(root)
		item.set_metadata(VERB, int(entry["id"]))
		item.set_text(VERB, String(row["verb"]))
		item.set_custom_color(VERB, get_theme_color(&"font_color", &"DimLabel"))
		item.set_text(OBJECT, String(row["object"]))
		item.set_tooltip_text(OBJECT, String(row["tooltip"]))
		var chip: String = String(row["chip"])
		item.set_metadata(CHIP, chip)
		if not chip.is_empty():
			item.set_cell_mode(CHIP, TreeItem.CELL_MODE_CUSTOM)
			item.set_custom_draw_callback(CHIP, _draw_chip)
			item.set_tooltip_text(CHIP, chip)
		var worktree: String = String(entry["worktree"])
		var when: String = RelativeDate.text(int(entry["time"]), _now, RelativeDate.local_offset())
		item.set_text(TIME, when)
		item.set_text_alignment(TIME, HORIZONTAL_ALIGNMENT_RIGHT)
		item.set_custom_color(TIME, get_theme_color(&"font_color", &"DimLabel"))
		var exact: String = RelativeDate.exact(int(entry["time"]), RelativeDate.local_offset())
		if not worktree.is_empty() and worktree != here:
			exact += "\n" + tr("In %s") % worktree.get_file()
		item.set_tooltip_text(TIME, exact)
		for line: Array in details(entry):
			var child: TreeItem = _tree.create_item(item)
			child.set_text(VERB, String(line[0]))
			child.set_custom_color(VERB, get_theme_color(&"font_color", &"DimLabel"))
			child.set_text(OBJECT, String(line[1]))
			child.set_tooltip_text(OBJECT, String(line[2]))
			child.set_selectable(VERB, false)
			child.set_selectable(OBJECT, false)
			child.set_selectable(CHIP, false)
			child.set_selectable(TIME, false)
		item.collapsed = true
		if int(entry["id"]) == chosen:
			item.select(0)
	_empty.visible = shown == 0
	_empty.text = tr("No operations yet") if _entries.is_empty() else tr("No match")
	_update_restore()


func _on_selected() -> void:
	var item: TreeItem = _tree.get_selected()
	if item == null:
		return
	# Once the selection settled: collapsing while it moves trips the Tree.
	_show_details.call_deferred(item)
	_update_restore()


## Opens `item`'s ref rows and closes the others'.
func _show_details(item: TreeItem) -> void:
	var root: TreeItem = _tree.get_root()
	if root == null or item.get_parent() != root:
		return
	for other: TreeItem in root.get_children():
		if other.collapsed != (other != item):
			other.collapsed = other != item


func _update_restore() -> void:
	var why: String = restore_block()
	_restore.disabled = not why.is_empty()
	_restore.tooltip_text = tr(why) if not why.is_empty() else tr("Put the branches, tags and checkouts back as they were before this")


func _on_mouse_selected(at: Vector2, button: int) -> void:
	if button == MOUSE_BUTTON_RIGHT:
		_menu.open([&"oplog.restore"], _tree.get_screen_position() + at)


func _on_tree_input(event: InputEvent) -> void:
	if ListKeys.is_menu(event) and _tree.get_selected() != null:
		_menu.open([&"oplog.restore"], ListKeys.menu_position(_tree))
		_tree.accept_event()


func _on_filter_input(event: InputEvent) -> void:
	var key: InputEventKey = event as InputEventKey
	if key == null or not key.pressed:
		return
	var root: TreeItem = _tree.get_root()
	if root == null or root.get_child_count() == 0:
		return
	if key.keycode == KEY_DOWN or key.keycode == KEY_UP:
		var item: TreeItem = _tree.get_selected()
		while item != null and item.get_parent() != root:
			item = item.get_parent()
		var next: TreeItem = root.get_first_child()
		if item != null:
			next = item.get_next() if key.keycode == KEY_DOWN else item.get_prev()
		if next != null:
			next.select(0)
			_tree.scroll_to_item(next)
		_filter.accept_event()
	elif key.keycode == KEY_ENTER or key.keycode == KEY_KP_ENTER:
		restore_selected()
		_filter.accept_event()


## Notes where a row's chip goes; the layer over the Tree draws it (the
## selected row's highlight covers what a cell draws itself).
func _draw_chip(item: TreeItem, rect: Rect2) -> void:
	_drawing_chips.append([String(item.get_metadata(CHIP)), rect])


## The Tree finished a draw: its notes replace the last draw's.
func _on_tree_drawn() -> void:
	_chips = _drawing_chips
	_drawing_chips = []
	_chip_layer.queue_redraw()


## Each painted chip as "branch @ y" (for tests).
func painted_chips() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for entry: Array in _chips:
		out.append("%s @ %d" % [String(entry[0]), int((entry[1] as Rect2).position.y)])
	return out


func _paint_chips() -> void:
	for entry: Array in _chips:
		var rect: Rect2 = entry[1]
		var chip: RefChip.Shaped = RefChip.shape(_tree, {"name": String(entry[0]), "kind": "branch"}, rect.size.x - 6.0)
		RefChip.paint(_chip_layer, _tree, chip,
				Vector2(rect.position.x + 2.0, rect.position.y + (rect.size.y - chip.size.y) * 0.5))


func _on_plan(entry: int) -> void:
	if entry != _asked or not _confirm.visible:
		return
	_fill_confirm(_session.restore_plan())


## Fills the confirmation with `plan` (`RepoSession.restore_plan`), or
## "Checking…" while it is empty.
func _fill_confirm(plan: Dictionary) -> void:
	var entry: Dictionary = _entry(_asked)
	var what: String = String(describe(entry)["title"]) if not entry.is_empty() else ""
	_confirm.title = tr("Restore to before %s") % ShortHash.subject(what, "", 40)
	_confirm.get_ok_button().disabled = true
	if plan.is_empty():
		_set_body([_text_line(tr("Checking…"), &"DimLabel")])
		return
	var lines: Array[Control] = []
	var subjects: Dictionary = plan["subjects"]
	var warnings: Array[String] = []
	for section: Array in SECTIONS:
		var refs: Array[Dictionary] = []
		for r: Dictionary in plan["refs"]:
			if String(r["action"]) == String(section[0]):
				refs.append(r)
		if refs.is_empty():
			continue
		lines.append(_text_line(tr(String(section[1])), &"DimLabel"))
		for r: Dictionary in refs:
			lines.append(_ref_line(r, subjects))
			if bool(r["pushed"]):
				warnings.append(tr("%s was pushed since: the next push needs force") % short_ref(String(r["name"])))
	if not (plan["heads"] as Array).is_empty():
		lines.append(_text_line(tr("Checks out"), &"DimLabel"))
		for h: Dictionary in plan["heads"]:
			var text: String = tr("%s in %s") % [head_text(h["to"]), String(h["worktree"]).get_file()]
			var line: Label = _text_line("    " + text, &"")
			line.tooltip_text = tr("Was %s") % head_text(h["from"])
			lines.append(line)
	if bool(plan["empty"]):
		lines.append(_text_line(tr("Nothing to restore: everything is as it was"), &"DimLabel"))
	for warning: String in warnings:
		lines.append(_warning(warning))
	var block: Dictionary = plan["block"]
	if not block.is_empty():
		lines.append(_warning(block_text(block)))
	else:
		lines.append(_text_line(tr("Local changes stay"), &"DimLabel"))
	_set_body(lines)
	_confirm.get_ok_button().disabled = block.size() > 0 or bool(plan["empty"])
	if not _confirm.get_ok_button().disabled:
		_confirm.get_ok_button().grab_focus()


func _set_body(lines: Array) -> void:
	for child: Node in _confirm_body.get_children():
		_confirm_body.remove_child(child)
		child.queue_free()
	for line: Control in lines:
		_confirm_body.add_child(line)
	if _confirm.visible:
		_confirm.reset_size()
		_confirm.move_to_center()


func _text_line(text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = variation
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.custom_minimum_size.x = float(get_theme_constant(&"width", THEME_TYPE)) - 60.0
	return label


func _warning(text: String) -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	var icon: TextureRect = TextureRect.new()
	icon.texture = AppTheme.tintable_icon(&"StatusWarning")
	icon.modulate = get_theme_color(&"font_color", &"WarningLabel")
	icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	row.add_child(icon)
	var label: Label = _text_line(text, &"WarningLabel")
	label.custom_minimum_size.x -= 24.0
	row.add_child(label)
	return row


## "    main  a1b2c3d → e4f5g6h  in wt-1" ("fetched" for a kept fetched tag),
## with the commits' subjects in its tooltip.
func _ref_line(r: Dictionary, subjects: Dictionary) -> HBoxContainer:
	var row: HBoxContainer = HBoxContainer.new()
	var ref_label: Label = _plain("    " + short_ref(String(r["name"])))
	row.add_child(ref_label)
	var from: String = String(r["from"])
	var to: String = String(r["to"])
	var change: String = ""
	match String(r["action"]):
		"move":
			change = "%s → %s" % [ShortHash.of(from), ShortHash.of(to)]
		"recreate":
			change = "→ %s" % ShortHash.of(to)
		"delete", "keep":
			change = ShortHash.of(from)
	var hashes: Label = _plain(change)
	hashes.theme_type_variation = &"DimLabel"
	row.add_child(hashes)
	var worktree: String = String(r["worktree"])
	if not worktree.is_empty():
		var at: Label = _plain(tr("in %s") % worktree.get_file())
		at.theme_type_variation = &"DimLabel"
		at.tooltip_text = worktree
		at.mouse_filter = Control.MOUSE_FILTER_PASS
		row.add_child(at)
	elif bool(r.get("fetched", false)):
		var fetched: Label = _plain(tr("fetched"))
		fetched.theme_type_variation = &"DimLabel"
		row.add_child(fetched)
	var tips: PackedStringArray = PackedStringArray()
	for oid: String in [from, to]:
		if subjects.has(oid):
			tips.append("%s  %s" % [ShortHash.of(oid), String(subjects[oid])])
	if bool(r.get("fetched", false)):
		tips.append(tr("Fetched: the next fetch would bring it back"))
	elif String(r["action"]) == "keep":
		tips.append(tr("A worktree has it checked out"))
	ref_label.tooltip_text = "\n".join(tips)
	ref_label.mouse_filter = Control.MOUSE_FILTER_PASS
	return row


func _plain(text: String) -> Label:
	var label: Label = Label.new()
	label.text = text
	return label


func _on_confirmed() -> void:
	var id: int = _asked
	_asked = -1
	if id < 0 or _ops == null:
		return
	var entry: Dictionary = _entry(id)
	_ops.restore_operation(id, String(describe(entry)["title"]) if not entry.is_empty() else "")


func _entry(id: int) -> Dictionary:
	for entry: Dictionary in _entries:
		if int(entry["id"]) == id:
			return entry
	return {}


## An entry's row: `{verb, object, chip, tooltip, title (the object
## alone, for questions and toasts), search}`. The object is
## the commit the entry's main branch moved to (by subject), the ref it made
## or deleted, or what a checkout switched to; the chip names the moved
## branch.
static func describe(entry: Dictionary) -> Dictionary:
	var label: String = String(entry["label"])
	var verb: String = _t(VERBS[label]) if VERBS.has(label) else label.capitalize()
	var subjects: Dictionary = entry["subjects"]
	var refs: Array = entry["refs"]
	var heads: Array = entry["heads"]
	var object: String = ""
	var chip: String = ""
	var main: Dictionary = _main_ref(entry)
	if not main.is_empty():
		var ref_name: String = String(main["name"])
		var after: String = String(main["after"])
		if String(main["before"]).is_empty() or after.is_empty():
			object = short_ref(ref_name)
		else:
			object = String(subjects.get(after, short_ref(ref_name)))
			chip = short_ref(ref_name) if ref_name.begins_with("refs/heads/") else ""
	elif not heads.is_empty():
		object = head_text((heads[0] as Dictionary)["after"])
	# A switch to the branch the row names is part of it (a new branch checked out).
	var more: int = refs.size() + heads.size() - (1 if not main.is_empty() or not heads.is_empty() else 0)
	for h: Dictionary in heads:
		if not main.is_empty() and String((h["after"] as Dictionary).get("branch", "")) == String(main["name"]):
			more -= 1
	var plain: String = object
	if label == "outside":
		object = _t("Outside gitbello") + (": " + object if not object.is_empty() else "")
	var tooltip: String = object
	if more > 0:
		object += "  " + _t("+%d more") % more
	var search: PackedStringArray = PackedStringArray([verb, label, object])
	for r: Dictionary in refs:
		search.append(String(r["name"]))
	for subject: String in subjects.values():
		search.append(subject)
	return {"verb": verb, "object": object, "chip": chip, "tooltip": tooltip, "title": plain, "search": " ".join(search)}


## The ref an entry is about: the branch its worktree has checked out when
## it moved, else the first local branch, else the first ref; {} for none.
static func _main_ref(entry: Dictionary) -> Dictionary:
	var refs: Array = entry["refs"]
	if refs.is_empty():
		return {}
	for h: Dictionary in entry["heads"]:
		var after: Dictionary = h["after"]
		for r: Dictionary in refs:
			if String(r["name"]) == String(after.get("branch", "")):
				return r
	for r: Dictionary in refs:
		if String(r["name"]).begins_with("refs/heads/"):
			return r
	return refs[0]


## An entry's detail rows: `[verb, text, tooltip]` per ref and checkout.
static func details(entry: Dictionary) -> Array[Array]:
	var out: Array[Array] = []
	var subjects: Dictionary = entry["subjects"]
	for r: Dictionary in entry["refs"]:
		var before: String = String(r["before"])
		var after: String = String(r["after"])
		var verb: String = _t("moved")
		var text: String = "%s  %s → %s" % [short_ref(String(r["name"])), ShortHash.of(before), ShortHash.of(after)]
		if before.is_empty():
			verb = _t("created")
			text = "%s  %s" % [short_ref(String(r["name"])), ShortHash.of(after)]
		elif after.is_empty():
			verb = _t("deleted")
			text = "%s  %s" % [short_ref(String(r["name"])), ShortHash.of(before)]
		var tips: PackedStringArray = PackedStringArray([String(r["name"])])
		for oid: String in [before, after]:
			if subjects.has(oid):
				tips.append("%s  %s" % [ShortHash.of(oid), String(subjects[oid])])
		out.append([verb, text, "\n".join(tips)])
	for h: Dictionary in entry["heads"]:
		var worktree: String = String(h["worktree"])
		out.append([_t("switched"), "%s  %s → %s" % [worktree.get_file(), head_text(h["before"]), head_text(h["after"])],
				worktree])
	return out


## Why a restore is blocked (`restore_plan`'s `block`), translated.
static func block_text(block: Dictionary) -> String:
	var worktree: String = String(block.get("worktree", "")).get_file()
	match String(block.get("kind", "")):
		"operation":
			return _t("Finish the operation in progress in %s first") % worktree
		"changes":
			return _t("Local changes in %s clash: %s") % [worktree, _listed(block)]
		"untracked":
			return _t("Untracked files in %s would be overwritten: %s") % [worktree, _listed(block)]
		"checked_out":
			return _t("%s is checked out in %s") % [short_ref(String(block.get("branch", ""))), worktree]
	return ""


## A block's first three paths, joined.
static func _listed(block: Dictionary) -> String:
	var paths: PackedStringArray = block.get("paths", PackedStringArray())
	return ", ".join(paths.slice(0, 3)) + ("…" if paths.size() > 3 else "")


## `main` for `refs/heads/main`, `v1.0` for a tag.
static func short_ref(full: String) -> String:
	for prefix: String in ["refs/heads/", "refs/tags/", "refs/"]:
		if full.begins_with(prefix):
			return full.trim_prefix(prefix)
	return full


## A checkout (`{branch}` or `{detached}`) as text; "–" for none.
static func head_text(head: Dictionary) -> String:
	if head.has("branch"):
		return short_ref(String(head["branch"]))
	if head.has("detached"):
		return _t("detached %s") % ShortHash.of(String(head["detached"]))
	return "–"


static func _t(text: String) -> String:
	return TranslationServer.translate(text)
