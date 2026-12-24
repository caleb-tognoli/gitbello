extends SmokeTest
## A repository tab on an SSH host (docs/SSH.md), through the stand-in:
## it opens with the host's worktrees, polls ("SSH host" on the tab card),
## greys what needs the folder here ("On an SSH host"), runs a worktree's
## setup on the host (a failed one's toast), takes typing in its
## diffs and saves it on the host, names the ignore files after the host, and
## with the host down shows the disconnected strip and greys the host's
## actions (typing goes on) until Retry brings it back.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("ssh_tab_smoke: no --fixtures, skipped")
		return
	Core.enable_ssh_stand_in()
	var url: String = "ssh://box.standin" + _host_path(fixtures.path_join("repo-1"))
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(url)
	expect(await wait_until(func() -> bool: return page.worktrees().size() >= 2), "the host's worktrees are listed")
	for wt: Dictionary in page.worktrees():
		expect(String(wt["path"]).begins_with("ssh://box.standin/"), "a worktree is a URL on the host: %s" % wt["path"])
	expect_eq(page.session.watch_mode(), "ssh", "the tab polls the host")
	var index: int = main.tab_bar().current_tab
	expect_eq(main.tab_bar().host_at(index), "box.standin", "the tab shows its host chip")
	var card: RepoTabCard = main.tab_bar().card_for.call(index) as RepoTabCard
	expect("SSH host" in card.texts(), "the tab card says SSH host")
	card.free()

	for id: StringName in [&"repo.show_in_file_manager", &"diff.show_file"]:
		expect_eq(Actions.disabled_reason(id), "On an SSH host", "%s is greyed on an SSH host" % id)

	for id: StringName in [&"search.replace_all", &"changes.save_file", &"changes.ignore", &"worktree.setup"]:
		expect(Actions.disabled_reason(id) != "On an SSH host", "%s works on an SSH host" % id)

	# A worktree's setup runs there.
	expect(page.session.set_worktree_setup(PackedStringArray(), "echo no tools && exit 3"), "a setup is saved")
	page.ops().run_setup(String(page.worktrees()[1]["path"]))
	expect(await wait_until(func() -> bool: return "Run again" in main.toasts().fix_labels()),
			"a failed setup offers Run again: %s" % [main.toasts().toast_texts()])
	expect("The command exited with code 3." in main.toasts().toast_messages(),
			"it says the command's exit code: %s" % [main.toasts().toast_messages()])
	page.session.set_worktree_setup(PackedStringArray(), "")
	main.toasts().close_all()

	# Typing in a diff there.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return page.session.change_index("app.txt") >= 0), "Changes lists app.txt")
	changes.list().select_only(page.session.change_index("app.txt"))
	expect(await wait_until(func() -> bool: return changes.diff_view().row_count() > 0), "its diff shows")
	expect(await wait_until(func() -> bool: return bool(page.session.draft_status().get("ready", false))),
			"its draft is read on the host")
	expect(changes.diff_view().editor.editable(), "typing is on in the diff")
	var file: String = fixtures.path_join("repo-1/app.txt")
	var before: String = FileAccess.get_file_as_string(file)
	page.session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "typed ", "type")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"changes.save_file")), "Save lights up")

	# Ignore rules: the host's own files.
	page.session.load_ignore_rules()
	expect(await wait_until(func() -> bool: return page.session.ignore_sources().size() >= 3), "the rules load")
	var names: PackedStringArray = []
	for row: Dictionary in page.session.ignore_sources():
		names.append(IgnoreSourceChip.label(row))
		expect(String(row["path"]).begins_with("ssh://box.standin/"), "a source is on the host: %s" % row["path"])
	expect(names[0] == "Global setting" and names[1] == "box.standin", "info/exclude has the host's name: %s" % [names])

	# The host goes down, then comes back.
	Core.set_ssh_stand_in_down("box.standin", true)
	page.session.refresh()
	var bar: DisconnectedBar = page.disconnected_bar()
	expect(await wait_until(func() -> bool: return bar.text().begins_with("Disconnected from box.standin")),
			"the disconnected strip shows")
	expect_eq(Actions.disabled_reason(&"changes.commit"), "Disconnected from box.standin",
			"the host's actions are greyed")
	expect_eq(Actions.disabled_reason(&"changes.save_file"), "Disconnected from box.standin", "Save waits for the host")
	expect(changes.diff_view().editor.editable() and changes.unsaved().is_dirty(), "the typing stays, and goes on")
	expect(Actions.is_enabled(&"repo.open_terminal") or Actions.disabled_reason(&"repo.open_terminal") != "Disconnected from box.standin",
			"Open terminal is not greyed for it")
	Core.set_ssh_stand_in_down("box.standin", false)
	bar.retry()
	expect(await wait_until(func() -> bool: return not bar.visible), "Retry brings the host back and the strip goes")
	expect(Actions.disabled_reason(&"changes.commit") != "Disconnected from box.standin", "the actions are back")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"changes.save_file")), "Save is back")
	Actions.run_action(&"changes.save_file")
	expect(await wait_until(func() -> bool: return not changes.unsaved().is_dirty()), "the save lands")
	expect_eq(FileAccess.get_file_as_string(file), "typed " + before, "Save writes the host's file")

	main.queue_free()
	await get_tree().process_frame


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func _host_path(path: String) -> String:
	var slashed: String = path.replace("\\", "/")
	if slashed.length() > 1 and slashed[1] == ":":
		return "/" + slashed[0].to_lower() + slashed.substr(2)
	return slashed
