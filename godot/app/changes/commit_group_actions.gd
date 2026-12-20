class_name CommitGroupActions
extends RefCounted
## The commit group actions (ARCHITECTURE §3.10), run in the current
## repository's Changes view (`CommitGroupOps`): New commit group (palette,
## Commit menu, the list header's menu), Move to new group and Move to group
## (diff lines and files), and a chip's Commit this group only, Move left,
## Move right and Delete group, and Edit → Undo's Undo delete group.


static func register(main: Main) -> void:
	var ops: Callable = func() -> CommitGroupOps:
		var page: RepoTab = main.current_page()
		return page.changes().groups() if page != null and page.session != null else null
	var in_changes: Callable = func() -> bool:
		var page: RepoTab = main.current_page()
		return page != null and page.session != null and page.session.is_ready() \
				and page.view == WorktreeView.View.CHANGES
	var view_block: Callable = func() -> String:
		var page: RepoTab = main.current_page()
		if page == null:
			return "No repository"
		if page.session == null or not page.session.is_ready():
			return "Loading the repository"
		return "" if page.view == WorktreeView.View.CHANGES else "Switch to Changes"
	var changing: Callable = func() -> bool:
		return in_changes.call() and (ops.call() as CommitGroupOps).can_change()
	var not_changing: Callable = func() -> String:
		var why: String = view_block.call()
		return why if not why.is_empty() else "Not while amending or finishing an operation"
	var grouped: Callable = func() -> bool:
		return in_changes.call() and (ops.call() as CommitGroupOps).has_groups()
	var not_grouped: Callable = func() -> String:
		var why: String = not_changing.call() if not changing.call() else ""
		return why if not why.is_empty() else "No commit groups"

	Actions.register(&"changes.new_group", "New commit group", "Changes",
			func() -> void: (ops.call() as CommitGroupOps).new_group(), PackedStringArray(["Ctrl+G"]),
			changing, not_changing)
	var can_move: Callable = func() -> bool:
		return in_changes.call() and (ops.call() as CommitGroupOps).can_move_to_group()
	var nothing_to_move: Callable = func() -> String:
		var why: String = not_changing.call() if not changing.call() else ""
		return why if not why.is_empty() else "Select changed lines or files"
	Actions.register(&"changes.move_to_new_group", "Move to new group", "Changes",
			func() -> void: (ops.call() as CommitGroupOps).move_to_group(-1), PackedStringArray(["Ctrl+Shift+G"]),
			can_move, nothing_to_move)
	# With groups, Move to group ▸ holds New group: menus show it instead.
	Actions.set_visible(&"changes.move_to_new_group", func() -> bool: return not grouped.call())
	Actions.register(&"changes.move_to_group", "Move to group…", "Changes",
			func() -> void: (ops.call() as CommitGroupOps).open_move_menu(), PackedStringArray(),
			func() -> bool: return grouped.call() and can_move.call(),
			func() -> String: return not_grouped.call() if not grouped.call() else nothing_to_move.call())
	Actions.register(&"changes.commit_group_only", "Commit this group only", "Changes",
			func() -> void: (ops.call() as CommitGroupOps).commit_only(), PackedStringArray(),
			func() -> bool: return grouped.call() and (ops.call() as CommitGroupOps).can_commit_only(),
			func() -> String:
				return not_grouped.call() if not grouped.call() else (ops.call() as CommitGroupOps).commit_only_reason())
	Actions.register(&"changes.delete_group", "Delete group", "Changes",
			func() -> void: (ops.call() as CommitGroupOps).delete_group(), PackedStringArray(),
			grouped, not_grouped)
	# Edit → Undo's for a deleted group, from any view.
	Actions.register(&"changes.undo_delete_group", "Undo delete group", "Changes",
			func() -> void: (ops.call() as CommitGroupOps).undo_delete(), PackedStringArray(),
			func() -> bool:
				var page: RepoTab = main.current_page()
				return page != null and page.session != null and page.session.is_ready() \
						and (ops.call() as CommitGroupOps).can_undo_delete(),
			func() -> String: return "No deleted group")
	for entry: Array in [[&"changes.group_left", "Move group left", "Move left", -1, "First group"],
			[&"changes.group_right", "Move group right", "Move right", 1, "Last group"]]:
		var step: int = int(entry[3])
		var edge: String = String(entry[4])
		var action: ActionRegistry.Action = Actions.register(StringName(entry[0]), String(entry[1]), "Changes",
				func() -> void: (ops.call() as CommitGroupOps).move(step), PackedStringArray(),
				func() -> bool: return grouped.call() and (ops.call() as CommitGroupOps).can_move(step),
				func() -> String: return not_grouped.call() if not grouped.call() else edge)
		action.menu_label = String(entry[2])
