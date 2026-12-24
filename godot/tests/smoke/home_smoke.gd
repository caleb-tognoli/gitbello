extends SmokeTest
## Home (UX.md Home): the no-tab state and the Home tab (where it sits, saved
## and restored, alone), opening from
## the filter with the keyboard, the arrows over the cards, a card's linked
## worktrees, remove with Undo, a missing folder relocated, Clean up
## repositories…, scan, clone cards (Retry, Edit…) and Create with a template.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("home_smoke: no --fixtures, skipped")
		return
	var repo_1: String = fixtures.path_join("repo-1")
	var repo_2: String = fixtures.path_join("repo-2")
	var repo_3: String = fixtures.path_join("repo-3")
	for path: String in [repo_1, repo_2, repo_3]:
		# Closed in the core first: one an earlier test left open is not marked
		# opened again, and its card keeps its place.
		var left: RepoSession = Core.open_session(path)
		Core.close_session(left)
		left.free()
		Core.library_add(path)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame
	var home: Home = main.home()
	var ops: LibraryOps = main.library_ops()
	expect(main.home_shown() and home.is_visible_in_tree(), "Home fills the window without tabs")
	expect(not main.has_home_tab(), "no Home tab without repository tabs")
	expect(await wait_until(func() -> bool: return _has(home.listed(), repo_2)), "library repositories are listed")

	# Filter and open with the keyboard only.
	home.filter_field().focus_text()
	await get_tree().process_frame
	type_text("repo-2")
	await get_tree().process_frame
	await get_tree().process_frame
	expect(home.listed().size() >= 1 and Paths.same(home.listed()[0], repo_2), "the filter puts the match first")
	press("Enter", home.get_viewport())
	expect(await wait_until(func() -> bool: return main.tab_count() == 1), "Enter opens the first match")
	expect(Paths.same(main.current_page().repo_path(), repo_2), "the filtered repository opens")
	expect(not main.home_shown(), "Home hides once a repository is open")
	Actions.run_action(&"home.open")
	await get_tree().process_frame
	expect(home.filter_field().text().is_empty(), "Home starts with an empty filter each time")
	main.close_tab(main.tab_count())

	# + opens one Home tab, which becomes the chosen repository's tab.
	(main.get_node("%AddButton") as Button).pressed.emit()
	await get_tree().process_frame
	expect(main.has_home_tab() and main.home_shown(), "+ opens the Home tab")
	expect_eq(main.tab_bar().tab_count, 2, "the Home tab is a tab of its own")
	Actions.run_action(&"home.open")
	expect_eq(main.tab_bar().tab_count, 2, "Home opens at most once")
	expect(home.row_for(repo_2) != null and home.row_for(repo_2).find_child("Open", true, false) != null,
			"an open repository is marked on Home")
	home.chosen.emit(repo_3)
	expect(await wait_until(func() -> bool: return main.tab_count() == 2), "choosing a repository opens it")
	expect(not main.has_home_tab(), "the chosen repository replaces the Home tab")
	expect_eq(main.tab_bar().tab_count, 2, "no tab is left behind")
	Actions.run_action(&"home.open")
	home.chosen.emit(repo_2)
	await get_tree().process_frame
	expect_eq(main.tab_count(), 2, "choosing an open repository opens no tab")
	expect(Paths.same(main.current_page().repo_path(), repo_2), "choosing an open repository focuses its tab")
	expect(not main.has_home_tab(), "and closes the Home tab")

	await _check_middle_click(main, home, repo_1, repo_2)
	await _check_tab_rules(main, home, repo_1, repo_2, repo_3)

	# Summaries arrive for the rows on screen.
	Actions.run_action(&"home.open")
	expect(await wait_until(func() -> bool: return not Core.repo_summary(repo_1).is_empty()),
			"Home reads the summaries of visible rows")

	# Last opened first, in equal columns over the full width.
	var click: Vector2 = Vector2(40, 6)
	await get_tree().process_frame
	var opened: Dictionary[String, int] = {}
	for row: Dictionary in Core.library_rows():
		opened[String(row["path"])] = int(row["last_opened_at"])
	var newest_first: bool = true
	for i: int in range(1, home.listed().size()):
		newest_first = newest_first and opened[home.listed()[i - 1]] >= opened[home.listed()[i]]
	expect(newest_first, "the repository opened last comes first")
	var card: HomeCard = home.row_for(home.listed()[0])
	var grid: GridContainer = card.get_parent() as GridContainer
	var gap: int = grid.get_theme_constant(&"h_separation")
	expect(grid.size.x > 0.0 and card.size.x * grid.columns + gap * (grid.columns - 1) >= grid.size.x - 2.0,
			"the cards stretch to share the full width")

	# Right-click on a card opens the menu where clicked.
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_RIGHT
	event.pressed = true
	event.position = click
	card.gui_input.emit(event)
	var menu: PopupMenu = home.row_menu()
	expect(menu.visible, "right-click opens the menu")
	# Where clicked, or moved up just enough to stay on screen.
	var at: Vector2i = Vector2i(card.get_screen_position() + click)
	expect(menu.position.x == at.x and menu.position.y <= at.y and menu.position.y + menu.size.y >= at.y,
			"the menu opens where clicked: %s at %s" % [menu.position, at])
	expect_eq(menu.get_item_text(0), tr("Open"), "the menu is the repository menu")
	menu.hide()
	# ⋯ takes the time's place while the card has the focus.
	home.filter_field().focus_text()
	await get_tree().process_frame
	press("Down", home.get_viewport())
	await get_tree().process_frame
	await get_tree().process_frame
	expect(card.has_focus(), "Down goes from the filter to the first card")
	var more: Button = home.row_for(home.listed()[0]).find_child("More", true, false) as Button
	expect(more.visible, "the focused card shows ⋯")
	more.pressed.emit()
	var menu_rect: Rect2i = Rect2i(home.row_menu().position, home.row_menu().size)
	var below: int = int(more.get_screen_position().y + more.size.y)
	expect(home.row_menu().visible and menu_rect.end.x == int(more.get_screen_position().x + more.size.x)
			and menu_rect.position.y <= below and menu_rect.end.y >= int(more.get_screen_position().y),
			"⋯ opens the menu under it (or just above, to stay on screen), right edges lined up")
	home.row_menu().hide()
	await _check_arrows(home)
	await _check_worktrees(main, home, repo_1)

	# Remove with Undo.
	ops.remove(repo_1)
	await get_tree().process_frame
	expect(not _in_library(repo_1), "Remove takes the repository off the list")
	expect(main.toasts().press_fix("Undo"), "the removal offers Undo")
	expect(_in_library(repo_1), "Undo brings it back")

	# A missing folder is marked, then relocated.
	var moved: String = fixtures.path_join("moved away")
	Core.library_add(moved)
	await get_tree().process_frame
	await get_tree().process_frame
	home.show_row(moved)
	expect(await wait_until(func() -> bool:
		var row: Control = home.row_for(moved)
		return row != null and _texts(row).has(tr("Folder missing"))), "a missing folder is marked on its card")
	expect(home.row_for(moved).find_child("Locate", true, false) != null
			and home.row_for(moved).find_child("Remove", true, false) != null, "with Locate… and Remove")
	var copy: String = fixtures.path_join("home relocated")
	DirAccess.make_dir_recursive_absolute(copy)
	ops.relocate_to(copy, moved)
	expect(await wait_until(func() -> bool:
		return "".join(main.toasts().toast_texts()).contains(tr("Not a git repository"))),
			"a folder outside any repository is refused")
	expect(_in_library(moved), "a refused location changes nothing")
	ops.relocate_to(fixtures.path_join("repo-4"), moved)
	expect(await wait_until(func() -> bool: return _in_library(fixtures.path_join("repo-4")) and not _in_library(moved)),
			"Change location points the entry at the repository")

	await _check_cleanup(main, home, fixtures)
	await _check_default_branch(ops)

	# Create with a template opens the new repository.
	ops.create()
	var form: FormDialog = ops.form()
	_set_line(form, "name", "home created")
	_set_line(form, "location", fixtures)
	ops.template_button().pressed.emit()
	var templates: GitignoreTemplatePopover = ops.template_popover()
	expect(templates.visible and templates.row_labels()[0] == "No .gitignore",
			"the .gitignore button lists the templates after None: %s" % [templates.row_labels().slice(0, 3)])
	templates.set_filter("rust")
	expect(templates.choose("Rust"), "a template is picked")
	expect_eq(ops.template_button().text, "Rust", "and named on the button")
	expect(form.submit(), "create starts")
	var created: String = fixtures.path_join("home created")
	expect(await wait_until(func() -> bool:
		return main.current_page() != null and Paths.same(main.current_page().repo_path(), created)),
			"the created repository opens")
	expect(FileAccess.file_exists(created.path_join(".gitignore")), "Create writes the template")
	expect(_in_library(created), "the created repository joins the library")

	# Without starter files there is no first commit: nothing to amend.
	ops.create()
	_set_line(form, "name", "home unborn")
	_set_line(form, "location", fixtures)
	expect(form.submit(), "create without starter files starts")
	var unborn: String = fixtures.path_join("home unborn")
	expect(await wait_until(func() -> bool:
		return (main.current_page() != null and Paths.same(main.current_page().repo_path(), unborn)
				and main.current_page().session.is_ready())), "the empty repository opens")
	expect(not main.current_page().changes().commit_box().can_amend(), "an unborn repository cannot enter amend mode")
	expect(not Actions.is_enabled(&"commit.amend"), "Amend is unavailable without HEAD")

	_check_progress(main, ops)

	# Scan: one of two found repositories is added.
	var scan_root: String = fixtures.path_join("scän root")
	for repo_name: String in ["one", "three"]:
		var job: int = Core.create_repository(scan_root.path_join(repo_name), {"initial_branch": "main"})
		expect(job >= 0, "scan fixture job starts")
		# A created repository joins the library when its job ends.
		expect(await wait_until(func() -> bool: return _in_library(scan_root.path_join(repo_name))),
				"scan fixture %s" % repo_name)
	for repo_name: String in ["one", "three"]:
		Core.library_remove(scan_root.path_join(repo_name))
	ops.scan(scan_root)
	var scan: ScanDialog = ops.scan_dialog()
	expect(scan.running(), "a folder handed to it is scanned at once")
	expect(await wait_until(func() -> bool: return not scan.running() and scan.rows().size() == 2),
			"the scan finds two repositories")
	expect_eq(scan.checked().size(), 2, "new repositories start checked")
	scan.set_checked(scan_root.path_join("three"), false)
	expect_eq(scan.checked().size(), 1, "one is unchecked")
	scan.get_ok_button().pressed.emit()
	expect(_in_library(scan_root.path_join("one")) and not _in_library(scan_root.path_join("three")),
			"Add selected adds the checked repositories")
	scan.hide()
	Actions.run_action(&"repo.scan")
	expect(scan.visible and not scan.running() and Paths.same(scan.where().folder(), scan_root),
			"Scan opens on the folder scanned last and waits")
	scan.where().type_folder(scan_root.path_join("missing"))
	expect(scan.scan_button().disabled, "Scan is greyed on a missing folder")
	scan.where().pick_folder(scan_root)
	scan.where().submitted.emit()
	expect(scan.running(), "Enter in the folder scans it")
	scan.hide()

	# Clone: a card while it runs, then the clone opens from Home.
	Actions.run_action(&"home.open")
	ops.clone(repo_3, fixtures.path_join("home clone"))
	expect(ops.form().submit(), "clone starts")
	expect_eq(ops.clones().size(), 1, "a running clone has a card")
	var cloned: String = fixtures.path_join("home clone")
	expect(await wait_until(func() -> bool:
		return main.current_page() != null and Paths.same(main.current_page().repo_path(), cloned)),
			"a clone started from Home opens there")
	expect(ops.clones().is_empty(), "the clone's card goes when it ends")
	ops.clone(fixtures.path_join("no such source"), fixtures.path_join("home failed clone"))
	expect(ops.form().submit(), "a clone of a missing source starts")
	expect(await wait_until(func() -> bool:
		return ops.clones().size() == 1 and not String(ops.clones()[0]["error"]).is_empty()),
			"a failed clone keeps its card with the error")
	await _check_failed_clone(home, ops)

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## The arrows move over the cards: ←→ in order, ↓↑ between rows of cards, ↑
## in the top row back to the filter.
func _check_arrows(home: Home) -> void:
	home.row_for(home.listed()[0]).grab_focus()
	press("Right", home.get_viewport())
	expect(home.row_for(home.listed()[1]).has_focus(), "Right goes to the next card")
	press("Left", home.get_viewport())
	expect(home.row_for(home.listed()[0]).has_focus(), "Left goes back")
	press("Up", home.get_viewport())
	await get_tree().process_frame
	await get_tree().process_frame
	expect(home.get_viewport().gui_get_focus_owner() is LineEdit, "Up in the top row goes to the filter")


## A repository's third line counts its linked worktrees; its list opens the
## repository on one of them. Leaves Home shown, with the tabs it found.
func _check_worktrees(main: Main, home: Home, repo: String) -> void:
	home.show_row(repo)
	expect(await wait_until(func() -> bool:
		return home.row_for(repo) != null and home.row_for(repo).worktrees_button() != null),
			"a card counts its linked worktrees")
	var listed: Array[Dictionary] = Core.home_worktrees(repo)
	expect_eq((home.row_for(repo).find_child("Total", true, false) as Label).text, str(listed.size()), "all of them")
	home.show_menu(_row(repo), Vector2(40, 40))
	expect(&"home.row_worktrees" in home.row_menu().action_ids(), "its menu has Worktrees…")
	home.row_menu().hide()
	home.run_row_item(repo, Home.RowItem.WORKTREES)
	var popover: HomeWorktreesPopover = home.worktrees_popover()
	expect(popover.visible and popover.texts().size() == listed.size(), "which lists them: %s" % [popover.texts()])
	var tabs: int = main.tab_count()
	var was_open: bool = main.page_for(repo) != null
	popover.choose(0)
	expect(await wait_until(func() -> bool:
		return (main.current_page() != null and main.current_page().active_view() != null
				and Paths.same(main.current_page().active_view().worktree_path(), String(listed[0]["path"])))),
			"choosing one opens the repository on it")
	expect_eq(main.tab_count(), tabs if was_open else tabs + 1, "in the repository's tab")
	if not was_open:
		main.close_tab(main.tab_bar().current_tab)
	Actions.run_action(&"home.open")
	await get_tree().process_frame


## Clean up repositories…: lists the missing folders, removes the ticked ones
## in one step and one Undo brings them back.
func _check_cleanup(main: Main, home: Home, fixtures: String) -> void:
	var gone: PackedStringArray = PackedStringArray([fixtures.path_join("gone one"), fixtures.path_join("gone two")])
	for path: String in gone:
		Core.library_add(path)
	home.open_list_menu()
	expect(home.list_menu().action_ids() == [&"repo.cleanup_library"], "the list's ⋯ menu has Clean up repositories…")
	home.list_menu().hide()
	Actions.run_action(&"repo.cleanup_library")
	var form: FormDialog = main.library_ops().cleanup_form()
	expect(form.visible and form.get_ok_button().disabled, "the form opens and checks the folders")
	expect(await wait_until(func() -> bool: return form.item_texts().size() == 2), "it lists the two missing folders")
	expect_eq(form.get_ok_button().text, tr("Remove %d from list") % 2, "both are ticked")
	expect(form.submit(), "it removes them")
	expect(not _in_library(gone[0]) and not _in_library(gone[1]), "both leave the list")
	expect(main.toasts().press_fix("Undo"), "with one Undo")
	expect(_in_library(gone[0]) and _in_library(gone[1]), "which brings both back")
	Core.library_remove_all(gone)
	Actions.run_action(&"repo.cleanup_library")
	expect(await wait_until(func() -> bool: return _texts(form).has(tr("No missing folders"))), "then nothing is missing")
	form.hide()


## A failed clone of an address that isn't there: Edit… alone, which keeps the
## card until the changed clone starts; Retry runs it again as it was.
func _check_failed_clone(home: Home, ops: LibraryOps) -> void:
	var job: int = int(ops.clones()[0]["job"])
	var card: HomeCard = home.clone_card(job)
	expect_eq(String(ops.clones()[0]["error"]), tr("Check the URL or access"),
			"the card says what is wrong")
	expect(card.find_child("Edit", true, false) != null and card.find_child("Retry", true, false) == null,
			"a wrong address has Edit… and no Retry")
	ops.edit_clone(job)
	expect(ops.form().visible and String(ops.form().values()["url"]) == String(ops.clones()[0]["url"]),
			"Edit… opens the form filled in")
	expect_eq(ops.clones().size(), 1, "and the card stays")
	ops.form().hide()
	ops.retry_clone(job)
	expect(ops.clones().size() == 1 and int(ops.clones()[0]["job"]) != job
			and String(ops.clones()[0]["error"]).is_empty(), "Retry clones again in its place")
	expect(await wait_until(func() -> bool: return not String(ops.clones()[0]["error"]).is_empty()), "and fails again")
	(home.clone_card(int(ops.clones()[0]["job"])).find_child("Dismiss", true, false) as Button).pressed.emit()
	expect(ops.clones().is_empty(), "× dismisses the failed clone")


## Create and Initialize prefill Initial branch from git's global
## `init.defaultBranch` (the smoke run's scratch `GIT_CONFIG_GLOBAL`), else main.
func _check_default_branch(ops: LibraryOps) -> void:
	var global: String = OS.get_environment("GIT_CONFIG_GLOBAL")
	expect(not global.is_empty(), "the smoke run sets GIT_CONFIG_GLOBAL")
	var before: String = read_file(global)
	ops.create()
	var branch: LineEdit = ops.form().field("branch") as LineEdit
	expect(await wait_until(func() -> bool: return ops._default_branch_job == -1), "the default branch is read")
	expect_eq(branch.text, "main", "without init.defaultBranch Create suggests main")
	write_file(global, before + "
[init]
	defaultBranch = trunk
")
	ops.init_folder()
	branch = ops.form().field("branch") as LineEdit
	expect(await wait_until(func() -> bool: return branch.text == "trunk"),
			"Initialize picks up init.defaultBranch while the form is open")
	ops.create()
	branch = ops.form().field("branch") as LineEdit
	expect_eq(branch.text, "trunk", "the next form starts from the value read last")
	branch.text = "edited"
	write_file(global, before)
	ops.create()
	branch = ops.form().field("branch") as LineEdit
	branch.text = "typed"
	expect(await wait_until(func() -> bool: return ops._default_branch_job == -1), "the default branch is read again")
	expect_eq(branch.text, "typed", "a fresh read never replaces a typed branch")
	ops.form().hide()


## Job progress in the form and in clone cards: indeterminate until git gives
## a percentage, other jobs ignored, reset when the job ends or is cancelled.
func _check_progress(main: Main, ops: LibraryOps) -> void:
	ops.create()
	var bar: ProgressBar = ops._progress
	ops._form_job = 190019
	ops._set_form_busy(true)
	expect(bar.visible and bar.indeterminate, "a job starts indeterminate before any progress")
	ops._on_job_progress(190018, "", "", 50, "Unrelated job")
	expect(bar.indeterminate, "another job cannot change the progress")
	ops._on_job_progress(190019, "", "", -1, "Enumerating objects: 5, done.")
	expect(bar.indeterminate, "an unknown percentage stays indeterminate")
	ops._on_job_progress(190019, "", "", 0, "Receiving objects: 0% (0/10)")
	expect(not bar.indeterminate and bar.value == 0.0, "zero is a known percentage")
	ops._on_job_progress(190019, "", "", 45, "Receiving objects: 45%")
	expect_eq(bar.value, 45.0, "a known percentage is shown")
	ops._on_job_cancelled(190018, "", "")
	expect(ops.running(), "another job cannot cancel this one")
	ops._on_job_cancelled(190019, "", "")
	expect(not ops.running() and not bar.visible, "cancelling hides the progress")
	expect(not bar.indeterminate and bar.value == 0.0, "cancelling resets the progress")
	ops._on_job_progress(190019, "", "", 99, "Late progress")
	expect(not bar.visible and bar.value == 0.0, "late progress of a cancelled job is ignored")
	ops.form().hide()

	Actions.run_action(&"home.open")
	ops._clones[190030] = {"job": 190030, "url": "u", "path": "p/fake", "name": "fake", "percent": -1,
		"text": "", "error": ""}
	ops.clones_changed.emit()
	var row_bar: Callable = func() -> ProgressBar:
		var bars: Array[Node] = main.home().find_children("*", "ProgressBar", true, false)
		return bars[0] as ProgressBar if not bars.is_empty() else null
	expect(row_bar.call() != null and (row_bar.call() as ProgressBar).indeterminate,
			"a clone card starts indeterminate")
	ops._on_job_progress(190030, "", "", 45, "Receiving objects: 45%")
	expect(row_bar.call() != null and not (row_bar.call() as ProgressBar).indeterminate
			and (row_bar.call() as ProgressBar).value == 45.0, "a clone card shows a known percentage")
	ops._on_job_cancelled(190030, "", "")
	await get_tree().process_frame
	expect(ops.clones().is_empty() and row_bar.call() == null, "a cancelled clone's card goes")


## A middle click on a card opens the repository in a new tab and
## Home stays on screen: Home filling the window becomes the Home tab.
## Leaves `repo_2`'s tab and the Home tab open.
func _check_middle_click(main: Main, home: Home, repo_1: String, repo_2: String) -> void:
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame
	expect(main.home_shown() and not main.has_home_tab(), "Home fills the window before the middle click")
	home.filter_field().focus_text()
	await get_tree().process_frame
	var focus: Control = home.get_viewport().gui_get_focus_owner()
	await _middle_click(home, repo_1)
	expect(await wait_until(func() -> bool: return main.tab_count() == 1), "a middle click opens a new tab")
	expect(main.page_for(repo_1) != null, "the middle-clicked repository opens")
	expect(main.home_shown() and main.has_home_tab() and main.current_page() == null,
			"Home stays on screen, as the Home tab")
	expect_eq(main.tab_bar().current_tab, 1, "the Home tab stays last and selected")
	expect(home.get_viewport().gui_get_focus_owner() == focus, "the focus stays where it was")
	expect(await wait_until(func() -> bool:
		var row: Control = home.row_for(repo_1)
		return row != null and row.find_child("Open", true, false) != null), "the card is marked open")
	await _middle_click(home, repo_2)
	expect(await wait_until(func() -> bool: return main.tab_count() == 2), "another opens a tab too")
	expect(main.page_at(1) == main.page_for(repo_2) and main.tab_bar().current_tab == 2 and main.home_shown(),
			"the new tab goes before the Home tab, which stays selected")
	await _middle_click(home, repo_1)
	await get_tree().process_frame
	expect(main.tab_count() == 2 and main.home_shown(), "an open repository opens no tab and Home stays")
	home.chosen.emit(repo_1)
	await get_tree().process_frame
	expect(main.page_at(0).visible and main.current_page() == main.page_at(0) and not home.visible,
			"the background tab shows once chosen")
	main.close_tab(0)
	Actions.run_action(&"home.open")
	await get_tree().process_frame


## Home sits anywhere in the tab bar and is saved with the tabs; it goes back
## to filling the window when it is the only tab, and a lone page of another
## kind stays a tab. Starts with `repo_2`'s tab and the Home tab open and ends
## the same way.
func _check_tab_rules(main: Main, home: Home, repo_1: String, repo_2: String, repo_3: String) -> void:
	var bar: TabBar = main.tab_bar()
	expect_eq(bar.tab_count, 2, "a repository tab and the Home tab")
	bar.move_tab(1, 0)
	main._on_tab_rearranged(0)
	expect(main.has_home_tab() and bar.get_tab_metadata(0) == home, "the Home tab stays where it is dragged")
	var saved: Array[Dictionary] = Core.saved_tabs()
	expect(saved.size() == 2 and String(saved[0].get("page", "")) == "home"
			and Paths.same(String(saved[1].get("path", "")), repo_2), "the Home tab is saved in its place: %s" % [saved])
	main.open_repo(repo_1, true)
	expect(await wait_until(func() -> bool: return main.tab_count() == 2), "a repository opens behind")
	expect(bar.get_tab_metadata(2) == main.page_for(repo_1), "a new tab goes last when Home is not")
	bar.current_tab = 0
	home.chosen.emit(repo_3)
	expect(await wait_until(func() -> bool: return main.tab_count() == 3), "choosing a repository opens it")
	expect(not main.has_home_tab() and bar.get_tab_metadata(0) == main.page_for(repo_3),
			"the chosen repository takes the Home tab's place")

	# Saved tabs come back in their order, Home included.
	_close_repositories(main)
	var home_and_repo: Array[Dictionary] = [{"page": "home"}, {"path": repo_2}]
	Core.save_tabs(home_and_repo, 0)
	main._restore_tabs()
	expect(await wait_until(func() -> bool: return main.tab_count() == 1), "saved tabs are restored")
	expect(bar.tab_count == 2 and bar.get_tab_metadata(0) == home and main.home_shown(),
			"the Home tab is restored first and selected")
	var home_alone: Array[Dictionary] = [{"page": "home"}]
	Core.save_tabs(home_alone, 0)
	_close_repositories(main)
	main._restore_tabs()
	expect(bar.tab_count == 0 and main.home_shown(), "a saved Home tab alone fills the window")

	# A lone page of another kind stays a tab; Home alone goes back to the window.
	var other: Control = Control.new()
	main.get_node("%Content").add_child(other)
	main.add_page_kind(TabPage.new(&"smoke", "Smoke", &"Home", other))
	main.open_page(&"smoke")
	expect(bar.tab_count == 1 and main.shown_node() == other and other.visible and not home.visible,
			"another page opens as a tab of its own")
	main.open_home()
	expect(bar.tab_count == 2 and main.home_shown(), "Home opens beside it")
	main.close_tab(0)
	expect(bar.tab_count == 0 and main.home_shown() and not other.visible,
			"Home, the only tab left, fills the window again")
	main.open_page(&"smoke")
	main.open_repo(repo_2)
	expect(await wait_until(func() -> bool: return main.tab_count() == 1), "a repository opens beside it")
	_close_repositories(main)
	expect(bar.tab_count == 1 and main.shown_node() == other and not main.home_shown(),
			"the page stays once the last repository closes")
	main.close_tab(0)
	expect(bar.tab_count == 0 and main.home_shown(), "Home fills the window when no tab is left")
	main.open_repo(repo_2)
	expect(await wait_until(func() -> bool: return main.tab_count() == 1), "repo-2 opens again")
	main.open_home()
	await get_tree().process_frame


## Closes every repository tab, leaving the app's own pages.
func _close_repositories(main: Main) -> void:
	while main.tab_count() > 0:
		for i: int in main.tab_bar().tab_count:
			if main.tab_bar().get_tab_metadata(i) == main.page_at(0):
				main.close_tab(i)
				break


## Presses and releases the middle button over `path`'s card, through the
## viewport (so autoscroll sees it too).
func _middle_click(home: Home, path: String) -> void:
	home.show_row(path)
	await get_tree().process_frame
	var control: Control = home.row_for(path)
	expect(control != null, "a card to middle-click")
	if control == null:
		return
	var at: Vector2 = control.get_global_rect().get_center()
	var viewport: Viewport = control.get_viewport()
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	viewport.push_input(motion, true)
	for pressed: bool in [true, false]:
		var click: InputEventMouseButton = InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_MIDDLE
		click.button_mask = MOUSE_BUTTON_MASK_MIDDLE if pressed else 0
		click.pressed = pressed
		click.position = at
		click.global_position = at
		viewport.push_input(click, true)
	await get_tree().process_frame


static func _has(paths: PackedStringArray, path: String) -> bool:
	for p: String in paths:
		if Paths.same(p, path):
			return true
	return false


static func _in_library(path: String) -> bool:
	for row: Dictionary in Core.library_rows():
		if Paths.same(String(row["path"]), path):
			return true
	return false


## The library entry of `path`.
static func _row(path: String) -> Dictionary:
	for row: Dictionary in Core.library_rows():
		if Paths.same(String(row["path"]), path):
			return row
	return {}


## Texts of the labels under `node`.
static func _texts(node: Node) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for label: Node in node.find_children("*", "Label", true, false):
		out.append((label as Label).text)
	return out


func _set_line(form: FormDialog, key: String, text: String) -> void:
	var line: LineEdit = form.field(key) as LineEdit
	line.text = text
	line.text_changed.emit(text)
