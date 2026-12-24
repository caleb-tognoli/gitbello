extends SmokeTest
## A repository with only its main checkout hides the worktree strip, also
## while its worktrees are still being read; the header's New worktree icon
## before the branch button stands in for it and opens New worktree, and
## Ctrl+1 still shows the main worktree. The first linked worktree brings the
## strip back (and takes the icon away), a linked worktree whose folder is
## gone keeps it, and pruning the last one hides it again. On a repository
## built for it under `--fixtures`; skipped without.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"]


func run() -> void:
	_test_needed()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("worktree_strip_hidden_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("strip-hidden")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), "a\n")
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "first"]))
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var strip: WorktreeStrip = page.strip()
	var view: WorktreeView = page.active_view()
	var icon: Button = view.new_worktree_button()
	expect(not strip.visible and not icon.visible, "nothing shows while the worktrees are unread")
	expect(await wait_until(func() -> bool: return session.is_ready() and session.worktrees().size() == 1),
			"the main checkout is listed")
	await get_tree().process_frame
	expect(not strip.visible, "the main checkout alone hides the strip")
	expect(icon.visible, "the New worktree icon shows instead")
	expect_eq(icon.get_index(), view.branch_button().get_index() - 1, "right before the branch button")
	expect_eq(icon.icon, Actions.icon(&"task.new"), "with New worktree's icon")
	expect(icon.tooltip_text.begins_with("New worktree…"), "and its tooltip: %s" % icon.tooltip_text)
	expect(icon.text.is_empty(), "an icon alone")
	expect_eq(view.header_bar().theme_type_variation, &"ViewBarAlone", "the row has even room above and below")
	var branch_height: float = view.branch_button().size.y
	expect(absf(icon.size.y - branch_height) < 1.0, "as tall as the branch button: %s vs %s" % [icon.size.y, branch_height])
	expect(Actions.run_action(&"worktree.select_1"), "Ctrl+1 still shows the main worktree")
	expect(not Actions.is_enabled(&"worktree.select_2"), "and there is no second one")

	icon.pressed.emit()
	var form: FormDialog = page.ops().form()
	expect(await wait_until(func() -> bool: return form.visible), "the icon opens New worktree")
	form.hide()
	await get_tree().process_frame

	var linked: String = repo.path_join("../strip-hidden-topic").simplify_path()
	session.add_worktree(linked, "topic", "main")
	expect(await wait_until(func() -> bool: return session.worktrees().size() == 2 and strip.visible),
			"the first linked worktree shows the strip")
	expect_eq(strip.chips().size(), 1, "with the main worktree's chip: the new one isn't pinned")
	expect(not icon.visible, "and takes the icon away")
	expect_eq(view.header_bar().theme_type_variation, &"ViewBar", "and the row sits close under it")

	_remove_dir(linked)
	session.refresh()
	expect(await wait_until(func() -> bool:
		return session.worktrees().any(func(wt: Dictionary) -> bool: return bool(wt["prunable"]))),
			"the linked worktree's folder is missing")
	await get_tree().process_frame
	expect(strip.visible and not icon.visible, "a missing worktree keeps the strip")

	_git(repo, ["worktree", "prune"])
	session.refresh()
	expect(await wait_until(func() -> bool: return session.worktrees().size() == 1 and not strip.visible),
			"pruning the last linked worktree hides the strip")
	expect(icon.visible, "and the icon is back")
	expect_eq(view.header_bar().theme_type_variation, &"ViewBarAlone", "with the even room")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _test_needed() -> void:
	var main_wt: Dictionary = {"path": "/r", "name": "r", "is_main": true, "bare": false, "prunable": false}
	var linked: Dictionary = {"path": "/r-x", "name": "r-x", "is_main": false, "bare": false, "prunable": false}
	var gone: Dictionary = linked.duplicate()
	gone["prunable"] = true
	var bare: Dictionary = main_wt.duplicate()
	bare["bare"] = true
	expect(not WorktreeStrip.needed([] as Array[Dictionary]), "no worktrees: no strip")
	expect(not WorktreeStrip.needed([main_wt] as Array[Dictionary]), "the main checkout alone: no strip")
	expect(WorktreeStrip.needed([main_wt, linked] as Array[Dictionary]), "a linked worktree: the strip")
	expect(not WorktreeStrip.needed([bare, linked] as Array[Dictionary]), "a bare repository's one worktree: no strip")
	expect(WorktreeStrip.needed([bare, gone] as Array[Dictionary]), "a missing worktree: the strip")


func _remove_dir(path: String) -> void:
	var dir: DirAccess = DirAccess.open(path)
	if dir == null:
		return
	dir.include_hidden = true
	for file: String in dir.get_files():
		dir.remove(file)
	for sub: String in dir.get_directories():
		_remove_dir(path.path_join(sub))
	DirAccess.remove_absolute(path)


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
