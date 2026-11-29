extends SmokeTest
## History of these lines. From a line of the Changes diff: File history in
## range mode (the lines chip, the commit count, no blame or its options),
## the commit that changed the line and its change to it in the read-only
## diff, the menus that offer it; lines only the working copy has ("Not
## committed yet"); the chip back to the whole file's blame, then a blamed
## line's history across the file's rename, and a line of that history's
## diff; why it is off without a diff; closing clears the diff. On fixture
## `history` (see `file_history_smoke.gd`): HEAD's `src/login/auth.rs` has
## 20 lines (`fn hash` at 18-20, added by Improve login; line 3, the
## timeout, changed by the move); the working copy adds lines 21-22.
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "src/login/auth.rs"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("line_history_smoke: no --fixtures, skipped")
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(fixtures.path_join("history"))
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opens")
	var worktree: WorktreeView = page.active_view()
	var view: FileView = worktree.file_view()
	var list: FileHistoryList = view.version_list()
	expect_eq(ActionRegistry.context_for(&"file_history.lines"), ActionRegistry.GLOBAL, "it works anywhere")
	expect_eq(Actions.shortcut_label(&"file_history.lines"), Shortcuts.display("Ctrl+Alt+H"), "its shortcut")
	expect(Actions.conflicts(&"file_history.lines", "Ctrl+Alt+H").is_empty(), "the shortcut is free")
	expect(&"file_history.lines" in Menus.diff(), "the diffs' menus offer it")

	# Shelves have no diff lines to read.
	page.show_view(WorktreeView.View.SHELVES)
	expect(not Actions.is_enabled(&"file_history.lines"), "off without a diff")
	expect_eq(Actions.get_action(&"file_history.lines").reason.call(), tr("Select lines in a diff"), "and why")

	# A line of the Changes diff: HEAD's line 19, in fn hash.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "two changed files")
	expect(await _select_change(changes, session, FILE), "the edited file's diff loads")
	var diff: DiffView = changes.diff_panel().view()
	expect(await wait_until(func() -> bool: return _row_of(diff, "new", 19) >= 0), "line 19 shows")
	diff.select_only(_row_of(diff, "new", 19))
	var target: Dictionary = worktree.line_history_target()
	expect_eq([int(target.get("from", 0)), int(target.get("to", 0)), bool(target.get("working", false))],
			[19, 19, true], "the working copy's line 19: %s" % target)
	press("Ctrl+Alt+H")
	expect_eq(page.view, WorktreeView.View.FILE, "File history shows")
	expect(view.is_line_history(), "a history of the lines")
	expect(await _loaded(session, view), "the history loads")
	expect_eq(_subjects(list), ["Improve login"], "the commit that added the line, no uncommitted row")
	expect_eq(view.lines_chip().text, tr("Line %d") % 19, "the chip names the line")
	expect(view.lines_chip().visible and not view.blame_options_button().visible, "the chip, no blame options")
	expect_eq(view.blame_status_text(), ListHeader.count_text(1, "commit"), "the bar counts the commits")
	expect(not view.blame_view().is_visible_in_tree(), "no blame")
	expect(await wait_until(func() -> bool: return view.lines_panel().is_visible_in_tree() \
			and _texts(view.lines_panel().view(), 2).size() > 0), "the commit's change to the line shows")
	expect(_texts(view.lines_panel().view(), 2).has("    password.bytes().fold(7, |h, b| h * 31 + u64::from(b))"),
			"its added line: %s" % [_texts(view.lines_panel().view(), 2)])
	expect(not _texts(view.lines_panel().view(), 2).has("const TIMEOUT: Duration = Duration::from_secs(60);"),
			"and none of the commit's other lines")
	expect(view.details_header().visible, "the commit's details over it")
	# The diff's menu, and History of these lines from it.
	var lines_view: DiffView = view.lines_panel().view()
	lines_view.context_menu_requested.emit(0, Vector2(10, 10))
	expect(&"file_history.lines" in view.lines_menu().action_ids(), "the diff's menu offers it")
	view.lines_menu().hide()

	# Lines only the working copy has.
	page.show_view(WorktreeView.View.CHANGES)
	expect(await wait_until(func() -> bool: return _row_of(diff, "new", 22) >= 0), "line 22 shows")
	diff.select_lines(_row_of(diff, "new", 21), _row_of(diff, "new", 22))
	expect(Actions.run_action(&"file_history.lines"), "it runs on the added lines")
	expect(await _loaded(session, view), "it loads")
	expect_eq(view.message_text(), "Not committed yet", "they have no history")
	expect_eq(view.lines_chip().text, tr("New lines"), "the chip says so")
	expect(await wait_until(func() -> bool: return view.lines_panel().message_text().is_empty()),
			"nothing on the right: %s" % view.lines_panel().message_text())

	# The chip: back to the whole file's history and its blame.
	view.lines_chip().pressed.emit()
	expect(not view.is_line_history(), "the whole file's history")
	expect(await _loaded(session, view), "it loads")
	expect(not view.lines_chip().visible and view.blame_options_button().visible, "the blame's bar again")
	expect(await wait_until(func() -> bool: return view.blame_view().is_visible_in_tree() \
			and view.blame_view().row_count() > 0), "the blame shows")
	expect(await wait_until(func() -> bool: return view.blame_view().cursor == 20), "on the first of the lines")

	# A blamed line of HEAD's version: line 3, across the rename.
	list.select_only(1)
	expect(await wait_until(func() -> bool: return session.blame_info().get("oid", "") != "" \
			and view.blame_view().row_count() == 20), "HEAD's version is blamed")
	view.blame_view().select_only(2)
	view.blame_view().context_menu_requested.emit(2, Vector2(10, 10))
	expect(&"file_history.lines" in view.blame_menu().action_ids(), "the blame's menu offers it")
	view.blame_menu().hide()
	expect(Actions.run_action(&"file_history.lines"), "it runs on the blamed line")
	expect(await _loaded(session, view), "it loads")
	expect_eq(_subjects(list), ["Move auth into login", "Add auth"], "the line's commits under both names")
	expect_eq(view.lines_chip().text, tr("Line %d") % 3, "line 3")
	expect(view.start_text().is_empty(), "read from HEAD")
	# A line of that history's diff: the move's new timeout.
	expect(await wait_until(func() -> bool: return _row_of(view.lines_panel().view(), "new", 3) >= 0),
			"the move's change shows")
	expect(_texts(view.lines_panel().view(), 3).has("const TIMEOUT: Duration = Duration::from_secs(30);"),
			"the old timeout went")
	lines_view.select_only(_row_of(lines_view, "new", 3))
	expect(Actions.run_action(&"file_history.lines"), "it runs on the diff")
	expect(await _loaded(session, view), "it loads")
	expect_eq(_subjects(list), ["Move auth into login", "Add auth"], "the same line")

	expect(Actions.run_action(&"file_history.close"), "Close file history")
	expect_eq(String(session.slot_diff_info("lines").get("state", "none")), "none", "the diff is closed")
	main.queue_free()
	await get_tree().process_frame


## The first row of `diff` whose line has number `number` on side `key`
## (`new` or `old`), or -1.
func _row_of(diff: DiffView, key: String, number: int) -> int:
	for row: int in diff.row_count():
		var line: Dictionary = diff.row_data(row)
		if int(line.get(key, 0)) == number and int(line.get("kind", 0)) != 0:
			return row
	return -1


## The texts of `diff`'s lines of kind `kind` (2 added, 3 removed).
func _texts(diff: DiffView, kind: int) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: int in diff.row_count():
		var line: Dictionary = diff.row_data(row)
		if int(line.get("kind", 0)) == kind:
			out.append(String(line.get("text", "")))
	return out


func _subjects(list: FileHistoryList) -> Array[String]:
	var out: Array[String] = []
	for row: int in list.row_count():
		if not list.is_working_row(row):
			out.append(String(list.version_at(row).get("subject", "")))
	return out


func _loaded(session: RepoSession, view: FileView) -> bool:
	await get_tree().process_frame
	return await wait_until(func() -> bool:
		var info: Dictionary = session.file_history_info()
		return bool(info.get("open", false)) and not bool(info.get("loading", true)) \
				and not view.is_loading() \
				and view.version_list().row_count() == int(info["count"]) + (1 if bool(info["has_working"]) else 0))


func _select_change(changes: ChangesView, session: RepoSession, path: String) -> bool:
	var index: int = -1
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			index = row
	if index < 0:
		return false
	changes.list().select_only(index)
	return await wait_until(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready")
