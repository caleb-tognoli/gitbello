extends SmokeTest
## Line history, in the panel under the diff. Opens it on uncommitted lines
## from the Changes diff (first in its menu's History of ▸; the view stays),
## checks the strip, the rows, the change beside them, two rows compared, a
## row's menu and Escape giving the focus back; that the file's name goes
## back to the lines and each view keeps its own panel; Blame this version;
## then from the blame's menu in File history, where the panel stays open
## and lines it would cover scroll into sight; then in Compare and Shelves.
## On fixture `history`: `src/login/auth.rs` was `src/auth.rs` and is edited
## locally (lines 21–22 are new); `repo-1` has a shelf. Read-only. Skipped without `--fixtures`.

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
	expect_eq(ActionRegistry.context_for(&"line_history.open"), ActionRegistry.GLOBAL, "Line history works anywhere")
	for text: String in Actions.get_action(&"line_history.open").default_shortcuts:
		expect(Actions.conflicts(&"line_history.open", text).is_empty(), "its default %s clashes" % text)

	# Lines 18–22 of the Changes diff, two of them not committed yet.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "two changed files")
	expect(await _select_change(changes, session, FILE), "the edited file's diff loads")
	var diff: DiffView = changes.shown_diff_panel().view()
	diff.select_lines(_row_of(diff, 18), _row_of(diff, 22))
	diff.grab_focus()
	var target: Dictionary = worktree.line_history_target()
	expect_eq([String(target.get("source", "x")), int(target.get("from", 0)), int(target.get("to", 0))], ["", 18, 22],
			"the diff's lines in the working copy")
	# The diff's menu offers it first in History of ▸, named after the lines.
	diff.context_menu_requested.emit(_row_of(diff, 22), Vector2(40.0, 40.0))
	var history_of: ActionMenu = changes.context_menu().submenu("History of")
	var labels: PackedStringArray = history_of.labels() if history_of != null else PackedStringArray()
	expect(labels.size() > 1 and labels[0] == tr("Lines %d–%d") % [18, 22] and labels[1] == "auth.rs",
			"History of ▸ starts with the lines, then the file: %s" % labels)
	changes.context_menu().hide()
	expect(Actions.run_action(&"line_history.open"), "Line history runs from the diff")
	expect_eq(page.view, WorktreeView.View.CHANGES, "the view stays")
	var panel: BottomPanel = worktree.panel_of(WorktreeView.View.CHANGES)
	var tab: LineHistoryTab = worktree.line_history_tab()
	expect(tab != null and panel.is_visible_in_tree(), "the panel opens under the diff")
	if tab == null:
		return
	expect(await _read(tab), "the lines' history is read")
	var list: LineHistoryList = tab.list()
	expect(list.is_working_row(0) and list.row_count() > 1, "the uncommitted changes, then the commits")
	expect(tab.header_text().begins_with("%s · auth.rs · " % (tr("Lines %d–%d") % [18, 22])),
			"the details name the lines and the file: %s" % tab.header_text())
	var width: int = tab.split_offset
	tab.set_list_width(190)
	expect(await wait_until(func() -> bool: return tab.header_text() == "%s · auth.rs" % (tr("Lines %d–%d") % [18, 22])),
			"a narrow list drops the count, not the file: %s" % tab.header_text())
	tab.set_list_width(width)
	expect(await wait_until(func() -> bool: return tab.header_text().contains("commit")), "the count comes back")
	expect(tab.code().row_count() > 0, "the first row's change shows")
	expect(await wait_until(func() -> bool: return list.has_focus()), "a shortcut moves the focus into the rows")
	expect(changes.panel_split().max_panel_height() >= panel.size.y - 1.0, "the diff keeps its share")

	# A row's menu, then another row and the two compared.
	expect(not Actions.is_enabled(&"line_history.copy_hash"), "no hash for uncommitted lines")
	expect_eq(Actions.get_action(&"line_history.copy_hash").reason.call(), tr("Not committed yet"), "it says why")
	list.select_only(1)
	expect(Actions.is_enabled(&"line_history.copy_hash") and Actions.is_enabled(&"line_history.copy_message"),
			"a commit's row has them")
	expect_eq(String(worktree.line_history_row().get("oid", "")), list.hash_at(1), "the menu acts on the row")
	var shown: int = tab.code().row_count()
	expect(shown > 0, "its change shows")
	list._toggle(0)
	expect_eq(tab.list().picked_ids().size(), 2, "two rows are selected")
	expect(tab.code().visible and tab.code().row_count() > 0, "and compared")

	# Each view has its own; the file's name goes back to the lines.
	page.show_view(WorktreeView.View.SHELVES)
	expect(not panel.is_visible_in_tree(), "Shelves does not show Changes' panel")
	page.show_view(WorktreeView.View.CHANGES)
	expect(panel.is_visible_in_tree(), "Changes still has it")
	diff.select_only(0)
	tab.lines_requested.emit()
	expect(await wait_until(func() -> bool:
			return diff.has_focus() and int(diff.line(diff.cursor).get("new", 0)) == 18), "the file's name shows the lines")

	# Escape in the panel closes it and gives the focus back.
	list.grab_focus()
	var escape: InputEventKey = InputEventKey.new()
	escape.keycode = KEY_ESCAPE
	escape.pressed = true
	get_viewport().push_input(escape)
	expect(not panel.visible and worktree.line_history_tab() == null, "Escape closes the panel")
	expect(diff.has_focus(), "the diff has the focus back")
	expect(not bool(session.line_history_info("changes").get("open", true)), "the history is let go of")

	# Blame this version goes to File history, the caret on the lines there.
	expect(Actions.run_action(&"line_history.open"), "it opens again")
	expect(await _read(tab), "and reads")
	expect(not list.is_working_row(0), "line 18 alone has no uncommitted changes")
	var version: Dictionary = worktree.line_history_row()
	expect(Actions.run_action(&"line_history.blame"), "Blame this version runs")
	expect_eq(page.view, WorktreeView.View.FILE, "File history shows")
	var view: FileView = worktree.file_view()
	var blame: BlameView = view.blame_view()
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == String(version["oid"]))
			and await _blamed(session, view), "that version is blamed")
	expect(await wait_until(func() -> bool: return blame.cursor == int(version["from"]) - 1),
			"the caret is on the lines: %d" % blame.cursor)

	# Lines 3–10 from the blame's menu.
	blame.select_lines(2, 9)
	blame.context_menu_requested.emit(9, Vector2(40.0, 190.0))
	expect(&"line_history.open" in view.blame_menu().action_ids(), "the blame's menu has Line history")
	view.blame_menu().hide()
	expect(Actions.run_action(&"line_history.open"), "Line history runs from the blame")
	var under: LineHistoryTab = worktree.line_history_tab()
	expect(under != null and under != tab and await _read(under), "in a panel of its own")
	if under == null:
		return
	var subjects: Array[String] = []
	for row: int in under.list().row_count():
		subjects.append(String(under.list().row_data(row).get("subject", "")))
	expect(subjects == SUBJECTS or SUBJECTS.slice(1) == subjects, "it lists the commits that changed them: %s" % [subjects])
	under.list().select_only(under.list().row_count() - 1)
	var oldest: String = String(worktree.line_history_row()["oid"])
	expect(Actions.run_action(&"line_history.blame"), "an older version is blamed")
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == oldest)
			and worktree.line_history_tab() == under, "and the panel stays")
	worktree.panel_of(WorktreeView.View.FILE).close_content(LineHistoryTab.ID)
	expect(worktree.line_history_tab() == null, "its × closes it")

	# Lines the panel would cover scroll back into sight.
	view.version_list().select_only(0)
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "x")).is_empty())
			and await _blamed(session, view), "the working copy is blamed")
	blame.select_lines(20, 21)
	var bottom: Callable = func() -> float: return blame.row_top(21) + blame.row_height() - blame.scroll_offset()
	var room: float = blame.size.y
	var before: float = bottom.call()
	expect(before <= room + 1.0, "the last lines are on screen")
	expect(Actions.run_action(&"line_history.open"), "Line history runs on them")
	expect(await wait_until(func() -> bool: return blame.size.y < room and bottom.call() <= blame.size.y + 1.0),
			"they stay on screen: %s, %s of %s" % [before, bottom.call(), blame.size.y])
	expect(before > blame.size.y, "though the panel would cover them")

	# Compare's diff has a panel too.
	worktree.open_compare("HEAD~1", "HEAD", false)
	expect(await _open_in(worktree, func() -> DiffView: return worktree.compare().shown_diff_panel().view()),
			"Line history opens in Compare")

	# And a shelf's file, in another repository.
	var shelved: RepoTab = main.open_repo(fixtures.path_join("repo-1"))
	expect(await wait_until(func() -> bool: return shelved.session.is_ready() and not shelved.session.shelves().is_empty()),
			"a repository with a shelf opens")
	shelved.show_view(WorktreeView.View.SHELVES)
	expect(await _open_in(shelved.active_view(), func() -> DiffView:
		return shelved.changes().shown_diff_panel().view() if shelved.changes().shown_diff_panel() != null else null),
			"Line history opens in Shelves")

	for index: int in main.tab_bar().tab_count:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## Opens Line history on the first line of the current view's diff that has
## a history; whether its panel shows there and reads.
func _open_in(worktree: WorktreeView, diff_of: Callable) -> bool:
	var row: Array[int] = [-1]
	if not await wait_until(func() -> bool:
			var diff: DiffView = diff_of.call()
			if diff == null or not diff.is_visible_in_tree():
				return false
			for index: int in diff.row_count():
				if int(diff.line(index).get("new", 0)) > 0:
					row[0] = index
					return true
			return false):
		return false
	var shown: DiffView = diff_of.call()
	shown.select_only(row[0])
	shown.grab_focus()
	var which: WorktreeView.View = worktree.view
	if not Actions.run_action(&"line_history.open"):
		return false
	return worktree.view == which and worktree.panel_of(which).is_visible_in_tree() \
			and await wait_until(func() -> bool: return not bool(worktree.line_history_tab().info().get("loading", true)))


## Line history is read and its rows show.
func _read(tab: LineHistoryTab) -> bool:
	return await wait_until(func() -> bool:
		return bool(tab.info().get("open", false)) and not bool(tab.info().get("loading", true)) \
				and tab.list().row_count() > 0)


## The row of `diff` showing line `number` of the new side.
func _row_of(diff: DiffView, number: int) -> int:
	for row: int in diff.row_count():
		if int(diff.line(row).get("new", 0)) == number:
			return row
	return -1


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
