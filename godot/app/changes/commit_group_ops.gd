class_name CommitGroupOps
extends Node
## What the commit group actions do in a Changes view (ARCHITECTURE §3.10):
## New commit group, Move to new group and Move to group ▸ (diff lines from
## the diff's menu or with the diff focused, else the highlighted files; a
## number button's menu takes its row's), and the chip menu's Commit this
## group only, Move left / right and Delete group, with its Undo toast
## (Edit → Undo takes it back too). A chip's menu acts on its group,
## everything else on the selected one.

## `RepoSession.move_*_to_group`'s ids for a new group and for none.
const NEW_GROUP: int = -1
const UNGROUPED: int = -2

## Ids of a chip's menu.
const CHIP_MENU: Array = [&"changes.commit_group_only", &"", &"changes.group_left", &"changes.group_right", &"",
	&"changes.delete_group"]

var session: RepoSession = null
var chips: CommitGroupChips = null
var box: CommitBox = null
## Shows the Undo toast; may be null.
var feedback: Feedback = null
## `func() -> Dictionary`: what a move takes, `{slot, lines}` for diff lines
## or `{paths}` for files, empty when nothing (`ChangesView.group_move_targets`).
var move_targets: Callable = Callable()
## `func(proceed: Callable, paths: PackedStringArray)`: runs `proceed` once
## unsaved typing in `paths` is saved (`UnsavedEdits.before_action`); may
## be invalid.
var before_action: Callable = Callable()

var _menu: ActionMenu = ActionMenu.new()
## The group a chip's menu acts on while it runs, else -1.
var _menu_group: int = -1
## What a number button's Move to menu moves while it is open (as
## `move_targets` gives), else empty.
var _row_targets: Dictionary = {}


func _ready() -> void:
	add_child(_menu)


## Whether groups can change now: the repository is open, and nothing is
## being amended or finished (the chips would be hidden).
func can_change() -> bool:
	return session != null and session.is_ready() and not session.commit_groups_hidden()


## Whether the chips show (two groups or more).
func has_groups() -> bool:
	return can_change() and not session.commit_groups().is_empty()


## The group an action acts on: the chip menu's, else the selected one;
## a row of `RepoSession.commit_groups()`, empty without groups.
func target() -> Dictionary:
	if not has_groups():
		return {}
	for group: Dictionary in session.commit_groups():
		if (_menu_group >= 0 and int(group["id"]) == _menu_group) \
				or (_menu_group < 0 and bool(group["selected"])):
			return group
	return {}


## Opens `group`'s menu at `at` (on the screen).
func open_menu(group: Dictionary, at: Vector2) -> void:
	var id: int = int(group.get("id", -1))
	_menu.scope = func(body: Callable) -> Variant:
		_menu_group = id
		var result: Variant = body.call()
		_menu_group = -1
		return result
	_menu_group = id
	_menu.open(CHIP_MENU, at)
	_menu_group = -1


func chip_menu() -> ActionMenu:
	return _menu


## Adds a group after the others and selects it; going from one commit to
## groups, the box's message stays with what is ticked as group 1.
func new_group() -> void:
	if not can_change():
		return
	box.store_group_message()
	if session.new_commit_group() >= 0:
		box.update_state()
		chips.save_now()
		box.focus_summary()


## Deletes the target group (its lines become ungrouped) with an Undo toast.
func delete_group() -> void:
	var group: Dictionary = target()
	if group.is_empty() or not session.delete_commit_group(int(group["id"])):
		return
	chips.save_now()
	if feedback != null and feedback.toasts != null:
		var summary: String = String(group["summary"])
		var text: String = tr("Deleted “%s”") % summary if not summary.is_empty() \
				else tr("Deleted group %d") % int(group["number"])
		feedback.toasts.show_success(text, undo_delete)


## Puts the newest deleted group back with its lines and message (the
## toast's Undo, Edit → Undo).
func undo_delete() -> void:
	if session != null and session.undo_delete_commit_group():
		chips.save_now()


func can_undo_delete() -> bool:
	return can_change() and session.can_undo_delete_commit_group()


## Whether the target group can move `step` places (-1 left, 1 right).
func can_move(step: int) -> bool:
	var group: Dictionary = target()
	if group.is_empty():
		return false
	var to: int = int(group["number"]) - 1 + step
	return to >= 0 and to < session.commit_groups().size()


func move(step: int) -> void:
	if can_move(step):
		var group: Dictionary = target()
		chips.move_group(int(group["id"]), int(group["number"]) - 1 + step)


## Commits the target group alone (Commit this group only).
func commit_only() -> void:
	var group: Dictionary = target()
	if not group.is_empty():
		box.commit_group_only(int(group["id"]))


func can_commit_only() -> bool:
	var group: Dictionary = target()
	return not group.is_empty() and int(group["files"]) > 0 and box.can_commit_group_only(group)


## Why Commit this group only cannot run, or "".
func commit_only_reason() -> String:
	if not has_groups():
		return "No commit groups"
	if int(target().get("files", 0)) == 0:
		return "Nothing in this group"
	return box.group_only_block_reason(target())


## Whether there is something to move into a group.
func can_move_to_group() -> bool:
	return can_change() and not _targets().is_empty()


## What a move takes now: the number button's row while its menu is open,
## else `move_targets`'.
func _targets() -> Dictionary:
	if not _row_targets.is_empty():
		return _row_targets
	return move_targets.call() as Dictionary if move_targets.is_valid() else {}


## Moves the diff lines or files a move takes to group `id`, to a new group
## when `id` is `NEW_GROUP` (not selected: the view stays) or out of every
## group when `UNGROUPED`.
func move_to_group(id: int) -> void:
	if not can_move_to_group():
		return
	var targets: Dictionary = _targets()
	if _row_targets.is_empty():
		ask_for_lines(targets, _move.bind(id, targets))
	else:
		# A number button's menu asked before it opened.
		_move(id, targets)


## Runs `proceed` now, or for lines of a file with unsaved typing once it is
## saved (`targets` as `move_targets` gives). Whole files move with it.
func ask_for_lines(targets: Dictionary, proceed: Callable) -> void:
	if before_action.is_valid() and targets.has("lines"):
		before_action.call(proceed,
				PackedStringArray([String(session.slot_diff_info(String(targets["slot"])).get("path", ""))]))
	else:
		proceed.call()


func _move(id: int, targets: Dictionary) -> void:
	if not can_change():
		return
	if id == NEW_GROUP and not has_groups():
		# From one commit, the box's message stays with group 1.
		box.store_group_message()
	var moved: bool = false
	if targets.has("lines"):
		moved = session.move_lines_to_group(String(targets["slot"]), id, targets["lines"] as PackedInt32Array)
	else:
		moved = session.move_files_to_group(targets["paths"] as PackedStringArray, id)
	if moved:
		box.update_state()
		chips.save_now()


## Move to group ▸: each group, then New group and Ungrouped.
func move_menu() -> Dictionary:
	return ActionMenu.dynamic(tr("Move to group"), _move_items, &"GitCommit")


## Move to group… from the palette: the same items in a menu over the list.
func open_move_menu() -> void:
	var at: Control = box
	if chips.visible:
		at = chips
	_open_move_items(at.get_screen_position() + Vector2(0.0, at.size.y))


## A number button's menu at `at` (on the screen): moves `targets` (`{slot,
## lines}` or `{paths}`).
func open_row_move_menu(targets: Dictionary, at: Vector2) -> void:
	_row_targets = targets
	_open_move_items(at)
	_row_targets = {}


func _open_move_items(at: Vector2) -> void:
	var rows: Array = _move_items()
	if rows.is_empty():
		return
	var items: Array = [ActionMenu.title(tr("Move to group"))]
	for row: Dictionary in rows:
		if row.is_empty():
			items.append({})
			continue
		var item: Dictionary = ActionMenu.item(String(row["label"]), row["run"] as Callable, row.get("icon", &""))
		if row.has("checked"):
			item["checked"] = row["checked"]
		items.append(item)
	var targets: Dictionary = _targets()
	# The row's targets stay bound to the items: the menu runs them later.
	_menu.scope = func(body: Callable) -> Variant:
		_row_targets = targets
		var result: Variant = body.call()
		_row_targets = {}
		return result
	_menu.open(items, at)


## Move to group ▸'s rows (`ActionMenu.dynamic`'s): each group (the view's
## checked), then New group and, with groups, Ungrouped.
func _move_items() -> Array:
	var rows: Array = []
	if not can_move_to_group():
		return rows
	var view: Dictionary = session.commit_group_view()
	for group: Dictionary in session.commit_groups():
		var summary: String = String(group["summary"])
		rows.append({"label": "%d  %s" % [int(group["number"]), summary if not summary.is_empty() else tr("Untitled")],
				"run": move_to_group.bind(int(group["id"])),
				"checked": not view.is_empty() and int(view["id"]) == int(group["id"])})
	rows.append({})
	rows.append({"label": tr("New group"), "run": move_to_group.bind(NEW_GROUP), "icon": &"Add"})
	if has_groups():
		rows.append({"label": tr("Ungrouped"), "run": move_to_group.bind(UNGROUPED),
				"checked": bool(view.get("ungrouped", false))})
	return rows
