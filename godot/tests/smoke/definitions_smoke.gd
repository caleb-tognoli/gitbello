extends SmokeTest
## Find definition and Find uses: Ctrl marks the name under the mouse (not a
## keyword nor a comment), Ctrl+click looks its definition up in the version
## clicked (the working copy, HEAD for a removed line, History's commit)
## and leaves the focus in the diff, F12 looks up the caret's name and moves
## it to the Definitions tab under the diff: the matches, the selected one's
## code, a name followed there and Back, Find uses when nothing was found,
## its menu and closing it; both
## actions are in the diff's menu and greyed without a name; Find uses opens
## Search on the whole name, in its case, over every file, in the version on
## screen. Builds its own repository in the fixtures folder. Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const CALLER: String = "func run() -> void:\n\t# opened here\n\tvar path := 1\n\topen_it(path)\n"
const OPENER: String = "class_name Opener\n\n## Opens it.\nfunc open_it(path: int) -> void:\n\tprint(path)\n"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("definitions_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("definitions")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.change_index("src/run.gd") >= 0),
			"the repository loads")
	var view: WorktreeView = page.active_view()
	page.show_view(WorktreeView.View.CHANGES)
	expect(view.changes().reveal_path("src/run.gd"), "run.gd is selected")
	var diff: DiffView = view.changes().diff_panel().view()
	expect(await wait_until(func() -> bool: return _row_of(diff, "open_it(path)") >= 0), "its diff loads")

	# Ctrl marks names alone.
	var call_row: int = _row_of(diff, "open_it(path)")
	_point(diff, call_row, "open_it", true)
	expect_eq(String(diff.marked_name().get("name", "")), "open_it", "Ctrl marks the name under the mouse")
	_point(diff, call_row, "open_it", false)
	expect(diff.marked_name().is_empty(), "not without Ctrl")
	_point(diff, _row_of(diff, "func run"), "func", true)
	expect(diff.marked_name().is_empty(), "nor a keyword")
	_point(diff, _row_of(diff, "opened here"), "opened", true)
	expect(diff.marked_name().is_empty(), "nor a comment")

	# Ctrl+click: the definition, the focus still in the diff.
	_ctrl_click(diff, call_row, "open_it")
	expect(await _found(session, "changes"), "Ctrl+click looks the name up")
	var info: Dictionary = session.definitions_info("changes")
	var rows: Array = info["rows"]
	expect_eq([info["name"], info["source"], rows.size()], ["open_it", "", 1], "in the working copy")
	if rows.size() == 1:
		expect_eq([rows[0]["path"], rows[0]["line"], rows[0]["kind"], rows[0]["scope"]],
				["src/open.gd", 4, "function", "Opener"], "its definition")
		var lines: Array = session.definition_lines("changes", 0, 10)
		expect_eq(lines.size(), 3, "its code, comment included")
		expect_eq(String((lines[1] as Dictionary).get("text", "")), "func open_it(path: int) -> void:", "as written")
	expect(diff.has_focus(), "the focus stays")
	var panel: BottomPanel = view.panel_of(WorktreeView.View.CHANGES)
	var tab: DefinitionsTab = view.definitions_tab()
	expect(panel.visible and tab != null and panel.current() == DefinitionsTab.ID, "the tab opens under the diff")
	if tab == null:
		main.queue_free()
		return
	expect(await wait_until(func() -> bool: return tab.code().row_count() == 3), "the definition's code shows")
	expect_eq([tab.header_text(), tab.list().row_count()], ["open_it · 1 definition", 1], "with its match")
	expect(not Actions.is_enabled(&"definition.back"), "nothing to go back to")
	for id: StringName in [&"definition.file_history", &"definition.open_file", &"definition.show_file", &"definition.copy_path"]:
		expect(Actions.is_enabled(id), "%s runs on the match" % id)

	# A name in its code goes on top, Back returns.
	tab.code().grab_focus()
	_ctrl_click(tab.code(), 2, "path")
	expect(await _found(session, "changes") and tab.can_go_back(), "a name in the code is followed")
	expect_eq([String(tab.info()["name"]), String(tab.info()["path"])], ["path", "src/open.gd"], "read where it is")
	expect(tab.code().has_focus(), "the focus stays in the code")
	expect(Actions.run_action(&"definition.back"), "Back runs")
	expect_eq([String(tab.info()["name"]), tab.can_go_back()], ["open_it", false], "the name before shows")
	diff.grab_focus()

	# F12 on a local, at the caret; a removed line reads the version it is in.
	var at: int = diff.line_text(call_row).find("path")
	diff.set_text_selection(Vector2i(call_row, at), Vector2i(call_row, at), false)
	expect(Actions.run_action(&"definition.open"), "F12 runs at the caret")
	expect(await _found(session, "changes"), "it looks up")
	rows = session.definitions_info("changes")["rows"]
	expect(not rows.is_empty() and String(rows[0]["kind"]) == "local", "the local declaration first: %s" % [rows])
	expect(await wait_until(func() -> bool: return tab.list().has_focus()), "F12 moves the focus to the matches")
	var removed: int = _row_of(diff, "old_call(")
	_ctrl_click(diff, removed, "old_call")
	expect(await _found(session, "changes"), "a removed name is looked up")
	expect_eq(String(session.definitions_info("changes")["source"]), "HEAD", "in the version it was in")
	expect(tab.empty_state().visible and not tab.code().visible, "nothing defines it")
	expect(not Actions.is_enabled(&"definition.copy_path"), "so its menu has no file")
	tab.uses_requested.emit("old_call")
	expect_eq([view.view, view.search().field().text()], [WorktreeView.View.SEARCH, "old_call"], "Find uses searches it")
	page.show_view(WorktreeView.View.CHANGES)
	expect(panel.visible, "the panel stays with its view")
	panel.close_content(DefinitionsTab.ID)
	expect(not panel.visible and not bool(session.definitions_info("changes")["open"]), "closing the tab ends the lookup")

	# The menu, and no name.
	for ids: Array in [Menus.diff(), Menus.search_preview(), FileView.BLAME_MENU_ACTIONS]:
		expect(ids.has(&"definition.open") and ids.has(&"definition.uses"), "a menu has both actions")
	diff.set_text_selection(Vector2i(call_row, 0), Vector2i(call_row, 0), false)
	expect(not Actions.is_enabled(&"definition.open"), "greyed without a name")

	# Find uses: Search on the whole name.
	var search: SearchView = view.search()
	at = diff.line_text(call_row).find("open_it") + 1
	diff.set_text_selection(Vector2i(call_row, at), Vector2i(call_row, at), false)
	expect(Actions.run_action(&"definition.uses"), "Find uses runs")
	expect_eq([view.view, search.field().text(), search.searched_rev()], [WorktreeView.View.SEARCH, "open_it", ""],
			"Search opens on the name in the working copy")
	var options: Dictionary = search.query()[1]
	expect_eq([options["match_case"], options["whole_word"], options["regex"]], [true, true, false],
			"the whole name, in its case")
	expect(await wait_until(func() -> bool: return int(session.repo_search_info().get("lines", 0)) == 2),
			"its definition and its call: %s" % session.repo_search_info())

	# From History: the commit shown.
	page.show_view(WorktreeView.View.HISTORY)
	view.history().reveal_commit(String(session.status().get("oid", "")), true, "src/run.gd")
	var details: CommitDetails = view.history().details()
	if not await wait_until(func() -> bool:
			return details.shown_view() != null and _row_of(details.shown_view(), "old_call()") >= 0):
		expect(false, "the commit's diff loads")
		main.queue_free()
		return
	var shown: DiffView = details.shown_view()
	_ctrl_click(shown, _row_of(shown, "old_call()"), "old_call")
	expect(await _found(session, "history"), "a commit's name is looked up")
	expect_eq(String(session.definitions_info("history")["source"]), details.commit_oid(), "in that commit")
	expect(Actions.run_action(&"definition.uses"), "Find uses runs there")
	expect_eq(search.searched_rev(), details.commit_oid(), "and searches that commit")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


func _found(session: RepoSession, view: String) -> bool:
	return await wait_until(func() -> bool:
		var info: Dictionary = session.definitions_info(view)
		return bool(info["open"]) and not bool(info.get("loading", true)))


## The row of `diff` whose text has `text`, or -1.
func _row_of(diff: DiffView, text: String) -> int:
	for i: int in diff.row_count():
		if diff.line_text(i).contains(text):
			return i
	return -1


## Moves the mouse onto `word` of `row`.
func _point(diff: DiffView, row: int, word: String, ctrl: bool) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.ctrl_pressed = ctrl
	motion.position = diff.text_position(row, diff.line_text(row).find(word) + 1)
	diff._gui_input(motion)


func _ctrl_click(diff: DiffView, row: int, word: String) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.ctrl_pressed = true
	click.position = diff.text_position(row, diff.line_text(row).find(word) + 1)
	diff._gui_input(click)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("src"))
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("src/open.gd"), OPENER)
	write_file(repo.path_join("src/run.gd"), "func run() -> void:\n\told_call()\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "first"])
	write_file(repo.path_join("src/run.gd"), CALLER)


## Runs git in `repo`.
static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
