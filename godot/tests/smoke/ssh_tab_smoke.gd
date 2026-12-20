extends SmokeTest
## A repository tab on an SSH host (docs/SSH.md), through the stand-in:
## it opens with the host's worktrees, polls ("SSH host" on the tab card),
## greys what needs the folder here ("On an SSH host"), keeps diffs
## read-only, and with the host down shows the disconnected strip and greys
## the host's actions until Retry brings it back.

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

	for id: StringName in [&"repo.show_in_file_manager", &"worktree.setup", &"search.replace_all", &"diff.open_file"]:
		expect_eq(Actions.disabled_reason(id), "On an SSH host", "%s is greyed on an SSH host" % id)

	# Diffs are read-only there.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return page.session.change_index("app.txt") >= 0), "Changes lists app.txt")
	changes.list().select_only(page.session.change_index("app.txt"))
	expect(await wait_until(func() -> bool: return changes.diff_view().row_count() > 0), "its diff shows")
	expect(not changes.diff_view().editor.editable() and not changes.diff_view().editor.can_take(),
			"typing is off in the diff")
	expect(changes.diff_panel().path_tooltip().contains("Read-only: on an SSH host"), "the path's tooltip says why")

	# The host goes down, then comes back.
	Core.set_ssh_stand_in_down("box.standin", true)
	page.session.refresh()
	var bar: DisconnectedBar = page.disconnected_bar()
	expect(await wait_until(func() -> bool: return bar.text().begins_with("Disconnected from box.standin")),
			"the disconnected strip shows")
	expect_eq(Actions.disabled_reason(&"changes.commit"), "Disconnected from box.standin",
			"the host's actions are greyed")
	expect(Actions.is_enabled(&"repo.open_terminal") or Actions.disabled_reason(&"repo.open_terminal") != "Disconnected from box.standin",
			"Open terminal is not greyed for it")
	Core.set_ssh_stand_in_down("box.standin", false)
	bar.retry()
	expect(await wait_until(func() -> bool: return not bar.visible), "Retry brings the host back and the strip goes")
	expect(Actions.disabled_reason(&"changes.commit") != "Disconnected from box.standin", "the actions are back")

	main.queue_free()
	await get_tree().process_frame


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func _host_path(path: String) -> String:
	var slashed: String = path.replace("\\", "/")
	if slashed.length() > 1 and slashed[1] == ":":
		return "/" + slashed[0].to_lower() + slashed.substr(2)
	return slashed
