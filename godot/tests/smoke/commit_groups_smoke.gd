extends SmokeTest
## Commit groups' wiring (ARCHITECTURE §3.10) on a repository built here in
## the fixtures folder: New commit group shows the chips with the box's
## message kept as group 1 and the new group's empty view, picking a chip
## shows its view (the list's number buttons) and swaps the box's message,
## Move to group's menu from a number button, Move to new group and Move
## right call core, the card's counts, the groups come back after the tab
## reopens, Delete group's Undo and Edit → Undo, Ungrouped's view greying
## the box (Commit then takes the stored messages), a run's strip and its
## Undo, and a run of three stopped on the second by a rejecting hook with
## Commit anyway. How git ends up is core's (`commit_groups`). Skipped
## without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("commit_groups_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("commit-groups")
	_build_repo(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "the repository loads")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var box: CommitBox = view.commit_box()
	var chips: CommitGroupChips = view.group_chips()
	var key: String = session.repo_path()
	expect(not chips.visible, "no chips with one commit")

	# New commit group: the ticked files and typed message become group 1.
	box.set_message("First", "")
	expect(Actions.run_action(&"changes.new_group"), "New commit group runs")
	expect(await wait_until(func() -> bool: return chips.visible and chips.chips().size() == 2), "two chips show")
	expect_eq(chips.chips()[0].texts()["name"], "First", "group 1 keeps the typed message")
	expect_eq(chips.chips()[1].texts()["name"], "Untitled", "group 2 starts untitled")
	expect_eq(box.summary(), "", "the box holds the new group's message")
	box.focus_summary()
	type_text("Second")
	await get_tree().process_frame
	expect_eq(chips.chips()[1].texts()["name"], "Second", "typing names the selected chip")
	expect(await wait_until(func() -> bool: return view.no_match_state().visible),
			"group 2's view is empty")
	expect_eq(view.no_match_state().title_key(), "No changes in this group", "and says so")

	# Group 1's view: its files with number buttons.
	chips.pick(int(chips.groups()[0]["id"]))
	expect(await wait_until(func() -> bool: return session.shown_change_count() == 3 \
			and view.list().group_label == "1"), "group 1 lists its files with its number buttons")
	expect(view.filter_field().options_popover().disabled_reason("included") == "Not with commit groups",
			"the pick filters are greyed")

	# A number button's menu: each group (this one checked), New group, Ungrouped.
	await _highlight(view, session, "c.txt")
	view.list().toggle_selection()
	var menu: ActionMenu = view.groups().chip_menu()
	expect(await wait_until(func() -> bool: return menu.visible), "the button opens Move to group")
	var labels: PackedStringArray = PackedStringArray()
	for i: int in menu.item_count:
		labels.append(menu.get_item_text(i))
	expect(labels.has("New group") and labels.has("Ungrouped"), "with New group and Ungrouped: %s" % ", ".join(labels))
	expect(menu.is_item_checked(1), "group 1 is checked")
	menu.hide()

	# Move to new group: group 3, not selected; c.txt leaves group 1's view.
	view.groups().move_to_group(CommitGroupOps.NEW_GROUP)
	expect(await wait_until(func() -> bool: return chips.chips().size() == 3 \
			and session.shown_change_count() == 2), "Move to new group adds group 3 and the view loses c.txt")
	expect(bool(chips.groups()[0]["selected"]), "group 1 stays selected")
	await _highlight(view, session, "b.txt")
	view.groups().move_to_group(int(chips.groups()[1]["id"]))
	expect(await wait_until(func() -> bool: return int(chips.groups()[1]["files"]) == 1 \
			and int(chips.groups()[0]["files"]) == 1), "b.txt moved to group 2, a.txt left in group 1")
	expect(await wait_until(func() -> bool: return chips.chips()[0].tooltip_lines()[1] == "1 file · 2 lines"),
			"the card counts lines: %s" % chips.chips()[0].tooltip_lines()[1])
	chips.pick(int(chips.groups()[2]["id"]))
	await get_tree().process_frame
	box.focus_summary()
	type_text("Third")
	await get_tree().process_frame

	# Picking a chip swaps the box's message.
	chips.pick(int(chips.groups()[0]["id"]))
	await get_tree().process_frame
	expect_eq(box.summary(), "First", "group 1's message is in the box")
	expect(Actions.run_action(&"changes.group_right"), "Move right runs")
	expect(await wait_until(func() -> bool: return chips.chips()[1].texts()["name"] == "First"),
			"group 1 moved right")
	expect(Actions.run_action(&"changes.group_left"), "Move left runs")
	expect(await wait_until(func() -> bool: return chips.chips()[0].texts()["name"] == "First"),
			"and back")
	expect(box.button_text().begins_with("Commit 3 groups"), "the button counts the groups: %s" % box.button_text())

	# Saved per worktree, back after the tab reopens.
	chips.save_now()
	expect(Core.has_saved_commit_groups(key), "the groups are saved")
	main.close_tab(0)
	await get_tree().process_frame
	page = main.open_repo(repo)
	session = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "the repository reopens")
	page.show_view(WorktreeView.View.CHANGES)
	view = page.changes()
	box = view.commit_box()
	chips = view.group_chips()
	expect(await wait_until(func() -> bool: return chips.chips().size() == 3), "the groups are restored")
	expect_eq(chips.chips()[2].texts()["name"], "Third", "with their messages")

	# Delete group 3: c.txt is ungrouped; the toast's Undo puts it back.
	chips.pick(int(chips.groups()[2]["id"]))
	expect(Actions.run_action(&"changes.delete_group"), "Delete group runs")
	expect(await wait_until(func() -> bool: return chips.groups().size() == 2 and chips.chips().size() == 3),
			"two groups and the Ungrouped chip")
	expect_eq(chips.chips()[2].texts()["name"], "Ungrouped · 1 file", "Ungrouped counts c.txt")
	expect_eq(session.newest_undo(), "delete_group", "Edit → Undo can take the delete back")
	expect(Actions.run_action(&"edit.undo"), "Edit → Undo runs")
	expect(await wait_until(func() -> bool: return chips.groups().size() == 3), "Undo puts group 3 back")
	expect_eq(chips.chips()[2].texts()["name"], "Third", "with its message")
	chips.pick(int(chips.groups()[2]["id"]))
	expect(Actions.run_action(&"changes.delete_group"), "Delete group again")
	expect(await wait_until(func() -> bool: return chips.chips().size() == 3 and chips.groups().size() == 2),
			"c.txt is ungrouped again")

	# Ungrouped picked: the box is greyed and empty; Commit sends the stored
	# messages.
	chips.pick(-1)
	await get_tree().process_frame
	expect(chips.is_ungrouped_picked(), "the Ungrouped chip is picked")
	expect_eq(box.summary(), "", "the box is empty")
	expect(await wait_until(func() -> bool: return session.shown_change_count() == 1 \
			and view.list().group_label == PickPainter.UNGROUPED), "its view lists c.txt with dashes")
	expect(await wait_until(func() -> bool: return box.can_commit()), "Commit can run: %s" % box.block_reason())
	expect(box.commit(), "the run starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() \
			and _git(repo, ["log", "-2", "--format=%s"]) == "Second\nFirst"),
			"it commits group 1 then 2 with their stored messages: %s" % _git(repo, ["log", "-3", "--format=%s"]))
	expect(await wait_until(func() -> bool: return box.undo_text() == "Committed 2 groups"),
			"the strip says so: %s" % box.undo_text())
	expect(Actions.run_action(&"commit.undo"), "Undo runs")
	expect(await wait_until(func() -> bool: return _git(repo, ["log", "-1", "--format=%s"]) == "base" \
			and chips.groups().size() == 2), "the run is undone with its groups back")
	# The next run reads the changes from a status of the HEAD the undo left.
	expect(await wait_until(func() -> bool:
		return String(session.status().get("oid", "")) == _git(repo, ["rev-parse", "HEAD"])),
			"the status follows the undo")

	# A hook rejecting the second of three commits stops the run there.
	chips.pick(-1)
	expect(await wait_until(func() -> bool: return session.shown_change_count() == 1), "Ungrouped lists c.txt")
	await _highlight(view, session, "c.txt")
	view.groups().move_to_group(CommitGroupOps.NEW_GROUP)
	expect(await wait_until(func() -> bool: return chips.groups().size() == 3), "c.txt goes to a new group")
	chips.pick(int(chips.groups()[2]["id"]))
	await get_tree().process_frame
	box.focus_summary()
	type_text("Third")
	await get_tree().process_frame
	var hook_path: String = repo.path_join(".git/hooks/commit-msg")
	write_file(hook_path, "#!/bin/sh\nif grep -q Second \"$1\"; then echo 'second rejected' >&2; exit 1; fi\n")
	FileAccess.set_unix_permissions(hook_path, FileAccess.UNIX_EXECUTE_OWNER | FileAccess.UNIX_READ_OWNER \
			| FileAccess.UNIX_WRITE_OWNER)
	chips.pick(int(chips.groups()[0]["id"]))
	expect(await wait_until(func() -> bool: return box.can_commit()), "Commit can run again")
	expect(box.commit(), "the run starts")
	expect(await wait_until(func() -> bool: return not box.is_busy() and box.can_commit_anyway()),
			"the hook stops it with Commit anyway: %s" % box.output_text())
	expect(box.output_text().contains("second rejected"), "its output shows")
	expect(await wait_until(func() -> bool: return chips.chips().size() >= 1 \
			and bool(chips.chips()[0].texts()["warning"])), "the waiting group's chip leads with a warning")
	expect(await wait_until(func() -> bool: return box.undo_text() == "Committed 1 of 3 groups"),
			"the strip counts what landed: %s" % box.undo_text())
	expect_eq(box.summary(), "Second", "the stopped group is selected")
	expect(await wait_until(func() -> bool: return box.commit_anyway()), "Commit anyway starts once the status is read")
	expect(await wait_until(func() -> bool: return not box.is_busy() \
			and _git(repo, ["log", "-3", "--format=%s"]) == "Third\nSecond\nFirst"),
			"the run goes on past the hook: %s" % _git(repo, ["log", "-4", "--format=%s"]).replace("\n", " | "))
	expect(await wait_until(func() -> bool: return box.undo_text() == "Committed 3 groups"),
			"one strip for the run: %s" % box.undo_text())
	DirAccess.remove_absolute(hook_path)

	Core.forget_commit_groups(key)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## Highlights `path` in the Changes list (a menu or shortcut then acts on
## it), once the list shows what core lists now.
func _highlight(view: ChangesView, session: RepoSession, path: String) -> void:
	var current: Callable = func() -> bool:
		var listed: PackedStringArray = session.change_paths(0, session.shown_change_count())
		if view.list().row_count() != listed.size():
			return false
		for row: int in listed.size():
			if view.list().path_at(row) != listed[row]:
				return false
		return true
	expect(await wait_until(current), "the list shows %s" % path)
	view.list().select_only(session.change_index(path))


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	for file: String in ["a.txt", "b.txt", "c.txt"]:
		write_file(repo.path_join(file), "%s\n" % file)
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	for file: String in ["a.txt", "b.txt", "c.txt"]:
		write_file(repo.path_join(file), "%s changed\n" % file)


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
