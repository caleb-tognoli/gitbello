extends SmokeTest
## Line history. Opens it from the blame's menu on selected lines (the
## popover lists the commits with their changes), checks a row's menu,
## picks a row (that version blamed, the caret on its lines), opens it on
## uncommitted lines (their row first, no hash to copy), then from the
## Changes diff (first in its menu's History of ▸; File history opens with
## the popover). On fixture
## `history`: `src/login/auth.rs` was `src/auth.rs` and is edited locally
## (lines 21–22 are new). Read-only. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "src/login/auth.rs"
## The commits that changed lines 3–10, newest first.
const SUBJECTS: Array[String] = ["Handle empty passwords", "Move auth into login", "Check tokens", "Add auth"]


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
	var blame: BlameView = view.blame_view()
	var popover: LineHistoryPopover = view.line_popover()
	expect_eq(ActionRegistry.context_for(&"line_history.open"), ActionRegistry.GLOBAL, "Line history works anywhere")
	for text: String in Actions.get_action(&"line_history.open").default_shortcuts:
		expect(Actions.conflicts(&"line_history.open", text).is_empty(), "its default %s clashes" % text)

	# The working copy's blame, from Changes.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "two changed files")
	expect(await _select_change(changes, session, FILE), "the edited file's diff loads")
	expect(Actions.run_action(&"file_history.open"), "File history runs")
	expect(await _blamed(session, view), "the blame loads")

	# Lines 3–10 from the blame's menu.
	blame.select_lines(2, 9)
	blame.context_menu_requested.emit(9, Vector2(40.0, 190.0))
	expect(&"line_history.open" in view.blame_menu().action_ids(), "the blame's menu has Line history")
	view.blame_menu().hide()
	expect(Actions.is_enabled(&"line_history.open"), "it is on with lines selected")
	expect(Actions.run_action(&"line_history.open"), "Line history runs")
	expect(await wait_until(func() -> bool: return popover.visible), "the popover opens")
	expect(await wait_until(func() -> bool: return Array(popover.subjects()) == SUBJECTS),
			"it lists the commits that changed the lines: %s" % popover.subjects())
	expect_eq(popover.header(), "%s · %s" % [tr("Lines %d–%d") % [3, 10], ListHeader.count_text(4, "commit")],
			"its header names the lines and counts the commits")
	var first: Dictionary = (popover.shown_info()["rows"] as Array)[0]
	expect(not (first["change"] as Array).is_empty(), "a row has its change to the lines")

	# A row's menu.
	popover.menu_requested.emit(first, Vector2(60.0, 120.0))
	expect_eq(popover.menu().action_ids(), [&"line_history.show_changes", &"line_history.show_in_history",
		&"line_history.copy_hash"], "a row's menu")
	expect_eq(view.line_menu_commit(), String(first["oid"]), "for that row's commit")
	expect(Actions.is_enabled(&"line_history.copy_hash"), "with a hash to copy")
	popover.menu().hide()

	# A pick blames that version, the caret on the lines there.
	var moved: Dictionary = (popover.shown_info()["rows"] as Array)[1]
	popover.choose(1)
	expect(not popover.visible, "a pick closes the popover")
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == String(moved["oid"]))
			and await _blamed(session, view), "Move auth into login's version is blamed")
	expect(await wait_until(func() -> bool: return blame.cursor == int(moved["from"]) - 1),
			"the caret is on the lines: %d" % blame.cursor)
	expect(not bool(session.line_history_info().get("open", true)), "closing the popover lets go of the history")

	# Uncommitted lines: their row first, nothing to copy.
	page.show_view(WorktreeView.View.CHANGES)
	expect(await _select_change(changes, session, FILE), "the edited file's diff loads again")
	var diff: DiffView = changes.shown_diff_panel().view()
	var added: int = -1
	for row: int in diff.row_count():
		if int(diff.line(row).get("new", 0)) == 21:
			added = row
	expect(added >= 0, "the diff shows line 21")
	diff.select_only(added)
	var target: Dictionary = worktree.line_history_target()
	expect_eq([String(target.get("source", "x")), int(target.get("from", 0)), int(target.get("to", 0))], ["", 21, 21],
			"the diff's line in the working copy")
	# The diff's menu offers it first in History of ▸, named after the lines.
	diff.context_menu_requested.emit(added, Vector2(40.0, 40.0))
	var history_of: ActionMenu = changes.context_menu().submenu("History of")
	expect(&"line_history.open" in (history_of.action_ids() if history_of != null else []), "Line history is in it")
	var top: PackedStringArray = PackedStringArray()
	for i: int in changes.context_menu().item_count:
		top.append(changes.context_menu().get_item_text(i))
	expect(not tr("Line history") in top, "not at the menu's top level: %s" % top)
	var labels: PackedStringArray = history_of.labels() if history_of != null else PackedStringArray()
	expect(labels.size() > 1 and labels[0] == tr("Line %d") % 21 and labels[1] == "auth.rs",
			"History of ▸ starts with the line, then the file: %s" % labels)
	changes.context_menu().hide()
	expect(Actions.run_action(&"line_history.open"), "Line history runs from the diff")
	expect_eq(page.view, WorktreeView.View.FILE, "File history shows")
	expect(await wait_until(func() -> bool: return popover.visible and not popover.subjects().is_empty()),
			"with the popover")
	expect_eq(Array(popover.subjects()), [tr("Uncommitted changes")], "the uncommitted row alone")
	popover.menu_requested.emit((popover.shown_info()["rows"] as Array)[0], Vector2(60.0, 120.0))
	expect(not Actions.is_enabled(&"line_history.copy_hash"), "no hash for uncommitted lines")
	expect_eq(Actions.get_action(&"line_history.copy_hash").reason.call(), tr("Not committed yet"), "it says why")
	popover.menu().hide()
	popover.hide()

	for index: int in main.tab_bar().tab_count:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## The blame ended and the view shows all of its lines.
func _blamed(session: RepoSession, view: FileView) -> bool:
	await get_tree().process_frame
	return await wait_until(func() -> bool:
		var info: Dictionary = session.blame_info()
		return bool(info.get("open", false)) and String(info.get("state", "")) == "done" \
				and view.blame_view().visible and view.blame_view().row_count() == int(info["lines"]))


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
