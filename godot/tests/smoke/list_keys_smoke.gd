extends SmokeTest
## The keys every list shares (`ListKeys`), on a repository built here in the
## fixtures folder with a change, a shelf, a branch and a worktree: Shift+F10
## opens the row's menu in the Changes list and the diff (the text caret
## stays), the Menu key in the Shelves view, the branch list, the worktree
## list and Home; Delete asks to discard a shelf or a shelved file, to delete
## a worktree (never the main one) and removes a repository from Home, where
## Ctrl+Enter opens one behind it. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _main: Main = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("list_keys_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("list-keys")
	_build_repo(repo)
	var embedded: bool = get_tree().root.gui_embed_subwindows
	get_tree().root.gui_embed_subwindows = DisplayServer.get_name() == "headless"
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	var page: RepoTab = _main.open_repo(repo)
	expect(await wait_until(func() -> bool:
		return page.session.is_ready() and page.session.change_count() == 1 \
				and page.session.shelves().size() == 1 and page.session.worktrees().size() == 2 and page.strip().visible), "the repository loads")
	await _check_changes(page)
	await _check_shelves(page)
	await _check_branches(page)
	await _check_worktrees(page)
	await _check_home(repo, fixtures.path_join("repo-1"), fixtures.path_join("repo-2"))
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_main.queue_free()
	await get_tree().process_frame
	get_tree().root.gui_embed_subwindows = embedded


func _check_changes(page: RepoTab) -> void:
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()
	list.select_only(0)
	list.grab_focus()
	press("Shift+F10")
	expect(view.context_menu().visible and view.context_menu().action_ids().has(&"changes.discard"),
			"Shift+F10 opens the changed file's menu")
	view.context_menu().hide()
	await get_tree().process_frame

	var diff: DiffView = view.diff_view()
	expect(await wait_until(func() -> bool:
		return diff.row_count() > 1 and bool(page.session.draft_status().get("ready", false))), "the diff loads")
	diff.grab_focus()
	diff.select_only(diff.row_count() - 1)
	press("Menu")
	expect(view.context_menu().visible and view.context_menu().action_ids().has(&"changes.shelve_lines"),
			"the Menu key opens the diff's menu")
	expect(diff.is_selected(diff.row_count() - 1), "its line stays selected")
	view.context_menu().hide()
	await get_tree().process_frame


func _check_shelves(page: RepoTab) -> void:
	expect(Actions.run_action(&"view.shelves"), "Shelves opens")
	var view: ChangesView = page.changes()
	var band: ShelfBand = view.shelf_band()
	var files: ShelfFileList = view.shelf_files()
	expect(await wait_until(func() -> bool: return files.row_count() == 1), "the shelf's file is listed")
	var form: FormDialog = page.ops().form()
	expect_eq(Actions.shortcut_label(&"shelf.discard"), "Delete", "menus show Delete beside Discard…")
	band.grab_focus()
	press("Delete")
	expect(form.visible and form.title == "Discard shelf", "Delete on a chip asks to discard the shelf: %s" % form.title)
	form.hide()
	files.select_only(0)
	files.grab_focus()
	press("Menu")
	expect(view.context_menu().visible and view.context_menu().action_ids().has(&"shelf.discard_file"),
			"the Menu key opens the shelved file's menu")
	view.context_menu().hide()
	await get_tree().process_frame
	files.grab_focus()
	press("Delete")
	expect(form.visible and form.item_texts() == PackedStringArray(["a.txt"]),
			"Delete on a shelved file asks to discard it: %s" % form.item_texts())
	form.hide()
	page.show_view(WorktreeView.View.CHANGES)
	await get_tree().process_frame


func _check_branches(page: RepoTab) -> void:
	var view: WorktreeView = page.active_view()
	view.open_branches()
	await get_tree().process_frame
	var popover: BranchPopover = view.branch_popover()
	var asked: Array[String] = []
	popover.menu_requested.connect(func(ref: Dictionary, _at: Vector2) -> void: asked.append(String(ref["short"])))
	popover.set_filter("topic")
	await _popup_key("Down", popover)
	await _popup_key("Shift+F10", popover)
	expect_eq(asked, ["topic"] as Array[String], "Shift+F10 asks for the branch's menu")
	expect(await wait_until(func() -> bool: return page.context_menu().visible), "it opens")
	page.close_menu()
	popover.hide()
	await get_tree().process_frame


func _check_worktrees(page: RepoTab) -> void:
	var strip: WorktreeStrip = page.strip()
	var list: WorktreeListPopover = strip.all_list()
	var form: FormDialog = page.ops().form()
	for linked: bool in [false, true]:
		strip.list_button().pressed.emit()
		await get_tree().process_frame
		await _popup_key("Down", list)
		if linked:
			await _popup_key("Down", list)
			await _popup_key("Shift+F10", list)
			expect(await wait_until(func() -> bool: return page.context_menu().visible), "Shift+F10 opens the row's menu")
			page.close_menu()
			await get_tree().process_frame
			list.rows()
		await _popup_key("Delete", list)
		if linked:
			expect(await wait_until(func() -> bool: return form.visible), "Delete asks to delete the linked worktree")
			expect(not list.visible, "and closes the list")
			form.hide()
		else:
			expect(list.visible and not form.visible, "Delete does nothing on the main worktree")
			list.hide()
		await get_tree().process_frame


func _check_home(open_repo: String, behind: String, removed: String) -> void:
	for path: String in [behind, removed]:
		Core.library_add(path)
	Actions.run_action(&"home.open")
	var home: Home = _main.home()
	expect(await wait_until(func() -> bool: return home.row_for(removed) != null and home.row_for(behind) != null),
			"Home lists the repositories")
	home.row_for(removed).grab_focus()
	press("Menu")
	expect(home.row_menu().visible and Paths.same(String(home.menu_row()["path"]), removed),
			"the Menu key opens the row's menu")
	home.row_menu().hide()
	await get_tree().process_frame

	var tabs: int = _main.tab_count()
	home.row_for(behind).grab_focus()
	press("Ctrl+Enter")
	expect(await wait_until(func() -> bool: return _main.tab_count() == tabs + 1), "Ctrl+Enter opens the repository")
	expect(_main.home_shown(), "behind Home")

	home.row_for(removed).grab_focus()
	press("Delete")
	expect(await wait_until(func() -> bool: return home.row_for(removed) == null), "Delete removes it from the list")
	await get_tree().process_frame
	var focus: Control = get_viewport().gui_get_focus_owner()
	expect(focus != null and focus.has_meta(&"path"), "the row that takes its place has the focus: %s" % focus)
	expect(home.row_for(open_repo) != null, "the others stay")


func _popup_key(shortcut: String, popup: Window) -> void:
	press(shortcut, popup)
	await get_tree().process_frame


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	for pair: Array in [["user.name", "Smoke"], ["user.email", "smoke@example.com"], ["core.autocrlf", "false"]]:
		_git(repo, ["config", pair[0], pair[1]])
	write_file(repo.path_join("a.txt"), "one\ntwo\n")
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "first"])
	_git(repo, ["branch", "topic"])
	_git(repo, ["worktree", "add", "-q", "-b", "side", repo + "-side"])
	write_file(repo.path_join("a.txt"), "one\nshelved\n")
	_git(repo, ["stash", "push", "-q", "-m", "on the shelf"])
	write_file(repo.path_join("a.txt"), "one\ntwo\nthree\n")


static func _git(repo: String, args: Array) -> void:
	var line: PackedStringArray = PackedStringArray(["-C", repo])
	line.append_array(PackedStringArray(args))
	OS.execute("git", line)
