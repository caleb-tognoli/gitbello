extends SmokeTest
## Blame. Blames a file from Changes (the working copy: every line's
## commit, the uncommitted lines as its own, drawn as added and stepped
## through by the next change, the bar's counts), focuses a commit by
## its gutter (details, tinted lines, the marked version, next change), lets
## go of it, blames before a commit (the version under the old name) until
## the commit that added the file, shows a line's changes in History (the
## commit with the file selected), the Blame and File history actions, a
## deleting commit's message, the options (Follow lines included), Skip
## this commit (the blame's and a version's menus, the faded row, the
## options' count and Clear), and the menus that offer Blame.
## On fixture `history` (see `file_history_smoke`).
## Read-only on the files; the options go to the scratch config, skips to
## the fixture's git dir (cleared at the end).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "src/login/auth.rs"
const OLD: String = "src/auth.rs"
## The subject of the commit each line of the working copy is blamed on
## ("" for the lines not committed yet).
const LINES: Array[String] = ["Add auth", "Add auth", "Move auth into login", "Add auth", "Add auth",
	"Handle empty passwords", "Handle empty passwords", "Handle empty passwords", "Add auth", "Check tokens",
	"Add auth", "Add auth", "Add auth", "Add auth", "Add auth", "Add auth", "Improve login", "Improve login",
	"Improve login", "Improve login", "", ""]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("blame_smoke: no --fixtures, skipped")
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
	var blame: BlameView = view.blame_view()
	expect_eq(ActionRegistry.context_for(&"file_history.blame"), ActionRegistry.GLOBAL, "Blame works anywhere")
	expect_eq(ActionRegistry.context_for(&"blame.before"), &"File history", "its actions work in the view")
	for text: String in Actions.get_action(&"file_history.blame").default_shortcuts:
		expect(Actions.conflicts(&"file_history.blame", text).is_empty(), "default %s of Blame clashes" % text)
	expect(not Actions.is_enabled(&"blame.before"), "nothing to blame before without a blame")
	expect_eq(Actions.get_action(&"blame.before").reason.call(), tr("No blame open"), "and it says why")
	Core.set_blame_ignore_whitespace(false)
	Core.set_blame_follow("off")

	# From Changes: the working copy, the caret's line kept.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "two changed files")
	expect(await _select_change(changes, session, FILE), "the edited file's diff loads")
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	expect(tr("File history") in changes.menu_labels() and not tr("Blame") in changes.menu_labels(),
			"the files' menu offers File history, not Blame: %s" % changes.menu_labels())
	changes.context_menu().hide()
	expect(Actions.run_action(&"file_history.blame"), "Blame runs")
	expect_eq(page.view, WorktreeView.View.FILE, "the File history view shows")
	expect(await _blamed(session, view), "the blame loads")
	expect(await wait_until(func() -> bool:
		var history: Dictionary = session.file_history_info()
		return not bool(history.get("loading", true)) and list.row_count() == int(history["count"]) + 1),
			"and the versions")
	expect(list.is_working_row(list.cursor), "the uncommitted changes are selected")
	var info: Dictionary = session.blame_info()
	expect_eq(String(info["oid"]), "", "the working copy is blamed")
	expect_eq(String(info["path"]), FILE, "under its name")
	expect_eq(int(info["lines"]), LINES.size(), "every line of the file")
	expect_eq(int(info["blamed"]), LINES.size(), "each blamed")
	expect_eq(blame.row_count(), LINES.size(), "the view shows them")
	expect(blame.is_visible_in_tree(), "the blame shows")
	expect_eq(view.blame_status_text(), "22 lines · 6 commits", "and counts lines and commits")
	expect(view.blame_message_text().is_empty(), "no message over the lines")
	expect(not view.details_header().visible, "no details without a focused commit")
	var rows: Array = session.blame_lines(0, LINES.size())
	for i: int in LINES.size():
		var row: Dictionary = rows[i]
		expect_eq(String(row.get("summary", "")) if not bool(row["working"]) else "", LINES[i], "line %d" % (i + 1))
		expect_eq(int(row["new"]), i + 1, "line %d's number" % (i + 1))
		expect_eq(bool(row["first"]), i == 0 or LINES[i] != LINES[i - 1], "line %d starts a run" % (i + 1))
	expect(bool(rows[20]["working"]) and is_equal_approx(float(rows[20]["age"]), 1.0), "the uncommitted lines are the newest")
	expect(is_zero_approx(float(rows[0]["age"])), "the first commit's are the oldest")
	expect_eq(String(rows[0]["text"]), "use std::time::Duration;", "the lines have their text")
	expect(not (rows[0]["syntax"] as PackedInt32Array).is_empty(), "and syntax colours")
	expect_eq(blame.gutter_texts(20)[0], tr("Not committed yet"), "the gutter says so")
	expect_eq(blame.gutter_texts(0)[0], "Fixture", "and names the author")
	expect(not blame.gutter_texts(0)[1].is_empty(), "with a date")
	expect(blame.get_tooltip(Vector2(20.0, 5.0)).begins_with("Add auth\nFixture · "),
			"the gutter's tooltip has the subject: %s" % blame.get_tooltip(Vector2(20.0, 5.0)))
	expect(view.left_pane().visible, "the versions stay beside the blame")
	# The working copy's own lines: those not committed yet, drawn as added.
	for i: int in LINES.size():
		expect_eq(bool(rows[i]["own"]), LINES[i].is_empty(), "line %d is the version's own" % (i + 1))
	expect_eq(int(blame.row_data(20)["kind"]), DiffView.KIND_ADDED, "an uncommitted line is drawn as added")
	expect_eq(int(blame.row_data(0)["kind"]), DiffView.KIND_CONTEXT, "a committed one is not")
	expect_eq(session.diff_change_row("blame", false, 0, true), 20, "without a focus, the next change is the version's own")
	expect(not bool(session.blame_info()["focus_lines"]), "nothing focused")

	# A click in the gutter focuses the line's commit.
	var tokens: String = _oid(list, "Check tokens")
	_click_gutter(blame, 9)
	expect(await wait_until(func() -> bool: return view.blame_focus() == tokens), "the clicked line's commit has the focus")
	expect(await wait_until(func() -> bool:
		return view.details_header().visible and view.details_header().commit_oid() == tokens),
			"its details show over the blame")
	expect_eq(list.marked, tokens, "its version is marked in the list")
	expect(list.is_working_row(list.cursor), "the selection stays on the blamed version")
	rows = session.blame_lines(0, LINES.size())
	for i: int in LINES.size():
		expect_eq(bool(rows[i]["focus"]), i == 9, "line %d's focus" % (i + 1))
	expect_eq(session.diff_change_row("blame", false, 0, true), 9, "the next change is the commit's line")
	expect(bool(session.blame_info()["focus_lines"]), "the version has the focused commit's lines")
	expect_eq(view.target_commit(), tokens, "Copy commit hash would copy it")
	expect(Actions.is_enabled(&"file_history.copy_hash") and Actions.is_enabled(&"file_history.show_in_history"),
			"the commit's actions are on")
	blame.context_menu_requested.emit(9, Vector2(40.0, 190.0))
	for id: StringName in [&"blame.before", &"blame.show_changes", &"file_history.show_in_history",
			&"file_history.copy_hash"]:
		expect(id in view.blame_menu().action_ids(), "the blame's menu has %s" % id)
	view.blame_menu().hide()
	_click_gutter(blame, 9)
	expect(await wait_until(func() -> bool: return view.blame_focus().is_empty()), "a second click lets go of it")
	expect(not view.details_header().visible and list.marked.is_empty(), "the details and the mark go")

	# Uncommitted lines have no commit to show; before them is the last commit.
	blame.go_to_line(21)
	expect(not Actions.is_enabled(&"blame.show_changes"), "no changes to show for a line that is not committed")
	expect_eq(Actions.get_action(&"blame.show_changes").reason.call(), tr("Line not committed yet"),
			"it says why")
	expect(view.target_commit().is_empty(), "nor a hash to copy")
	expect(Actions.run_action(&"blame.before"), "Blame before runs on an uncommitted line")
	var newest: String = _oid(list, "Improve login")
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == newest)
			and await _blamed(session, view), "the last commit's version is blamed")
	expect_eq(list.cursor, 1, "and selected")
	expect_eq(int(session.blame_info()["lines"]), 20, "without the uncommitted lines")
	expect_eq(blame.cursor, 19, "the caret stays as near the line as it can")
	# A commit's own lines: those it changed.
	rows = session.blame_lines(0, 20)
	for i: int in 20:
		expect_eq(bool(rows[i]["own"]), LINES[i] == "Improve login", "line %d is the commit's own" % (i + 1))
	expect_eq(session.diff_change_row("blame", false, 0, true), 16, "the next change is the commit's first line")

	# Blame before "Check tokens": the version before it, under the old name.
	# The focused commit has no line there, so the focus goes.
	_click_gutter(blame, 9)
	expect(await wait_until(func() -> bool: return view.blame_focus() == tokens), "the commit is focused again")
	expect(Actions.run_action(&"blame.before"), "Blame before this commit runs")
	var first: String = _oid(list, "Add auth")
	expect(await wait_until(func() -> bool:
		return String(list.version_at(list.cursor).get("oid", "")) == first), "the version before it is selected")
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == first)
			and await _blamed(session, view), "and blamed")
	info = session.blame_info()
	expect_eq(String(info["path"]), OLD, "under the name it had")
	expect_eq(int(info["lines"]), 12, "with the lines it had")
	expect_eq(view.blame_status_text(), "12 lines · 1 commit", "all by one commit")
	expect_eq(blame.cursor, 9, "the caret stays on the line")
	expect(await wait_until(func() -> bool:
		return view.blame_focus().is_empty() and view.details_header().visible and view.details_header().commit_oid() == first),
			"a version without the focused commit's lines lets go of it: the version's details show")
	expect(list.marked.is_empty(), "and of its mark")
	expect(not Actions.is_enabled(&"blame.before"), "the commit that added the file has nothing before it")
	expect_eq(Actions.get_action(&"blame.before").reason.call(), tr("Added in this commit"), "it says why")

	# Show changes: History on the line's commit, with the file (under the
	# name it had there) selected.
	expect(Actions.run_action(&"blame.show_changes"), "Show changes runs")
	expect_eq(page.view, WorktreeView.View.HISTORY, "History shows")
	var history_view: HistoryView = page.history()
	expect(await wait_until(func() -> bool: return history_view.selected_commit().get("hash", "") == first),
			"on the line's commit")
	var details: CommitDetails = history_view.details()
	expect(await wait_until(func() -> bool: return details.file_list().path_at(details.file_list().cursor) == OLD),
			"with the file selected: %s" % details.file_list().path_at(details.file_list().cursor))
	expect(Actions.run_action(&"view.file_history"), "back to the file's history")
	expect(blame.is_visible_in_tree() and String(session.blame_info()["oid"]) == first, "still blaming that version")
	list.select_only(1)
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == newest)
			and await _blamed(session, view), "selecting a version blames it")

	# The options run the blame again and are saved.
	var options: OptionsPopover = view.blame_options_popover()
	view.blame_options_button().pressed.emit()
	expect(options.visible, "the options open")
	expect_eq(options.ids(), PackedStringArray(["ignore_whitespace", DiffPanel.OPTION_MINIMAP, "follow"]),
			"Ignore whitespace, Show minimap and Follow lines")
	expect_eq(String(options.value("follow")), "off", "following nothing")
	expect_eq(view.skipped_text(), tr("None"), "no commits skipped")
	expect_eq((options.control("ignore_whitespace") as ToggleChip).text, tr("Ignore whitespace"), "named")
	expect_eq(view.blame_options_badge().count, 0, "no count while both are off")
	(options.control("ignore_whitespace") as ToggleChip).button_pressed = true
	expect(options.visible, "a chip keeps the popover open")
	options.hide()
	expect(Core.blame_ignore_whitespace(), "Ignore whitespace is saved")
	expect_eq(view.blame_options_badge().count, 1, "the button counts it")
	expect(await _blamed(session, view), "the blame runs again")
	# Show minimap: the diffs' setting, not counted.
	var minimap: ToggleChip = options.control(DiffPanel.OPTION_MINIMAP) as ToggleChip
	expect_eq(minimap.button_pressed, Core.diff_minimap(), "Show minimap as saved")
	var minimap_on: bool = Core.diff_minimap()
	minimap.button_pressed = not minimap_on
	expect_eq(Core.diff_minimap(), not minimap_on, "the chip turns the minimap over")
	expect_eq(view.blame_options_badge().count, 1, "not counted")
	Actions.run_action(&"diff.toggle_minimap")
	expect(Core.diff_minimap() == minimap_on and minimap.button_pressed == minimap_on,
			"the action turns it back, the chip follows")
	Actions.run_action(&"blame.toggle_ignore_whitespace")
	expect(not bool(options.value("ignore_whitespace")) and view.blame_options_badge().count == 0,
			"the action turns it off, the chip and the count follow")
	expect(await _blamed(session, view), "and blames again")
	expect(Actions.run_action(&"blame.toggle_ignore_whitespace"), "Ignore whitespace runs")
	expect(await _blamed(session, view), "the blame runs again")
	Actions.run_action(&"blame.follow_file")
	expect(Core.blame_follow() == "file" and await _blamed(session, view), "Follow lines in the file")
	expect_eq(String(session.blame_info().get("state", "")), "done", "blames")
	(options.control("follow") as SegmentedControl).choice_button("files").pressed.emit()
	expect_eq(Core.blame_follow(), "files", "the segment saves Across files")
	expect(Actions.get_action(&"blame.follow_files").is_checked(), "its action is checked")
	expect_eq(view.blame_options_badge().count, 2, "the button counts both options")
	expect(await _blamed(session, view), "the blame runs again")
	Actions.run_action(&"blame.toggle_ignore_whitespace")
	Actions.run_action(&"blame.follow_off")
	expect(not Core.blame_ignore_whitespace() and Core.blame_follow() == "off", "both off again")
	expect_eq(String(options.value("follow")), "off", "the segment follows")
	expect(await _blamed(session, view), "and blamed again")

	# Skip this commit: the caret's line's commit, in every blame.
	blame.grab_focus()
	blame.go_to_line(9)
	blame.context_menu_requested.emit(9, Vector2(40.0, 190.0))
	expect(_menu_has(view.blame_menu(), tr("Skip this commit")), "the blame's menu offers Skip this commit")
	view.blame_menu().hide()
	expect_eq(view.skip_target(), tokens, "it acts on the caret's line")
	expect(Actions.run_action(&"blame.toggle_skip"), "Skip this commit runs")
	expect(await wait_until(func() -> bool:
		return PackedStringArray(session.blame_info().get("skipped", [])).has(tokens)) and await _blamed(session, view),
			"the commit is skipped and the blame runs again")
	rows = session.blame_lines(0, 20)
	expect(String(rows[9].get("summary", "")) != "Check tokens" or bool(rows[9]["skipped"]),
			"its line goes to an earlier commit, or is marked")
	expect(list.is_skipped(tokens), "its version is faded in the list")
	expect_eq(view.skipped_text(), "1", "the options count it")
	expect_eq(view.blame_options_badge().count, 1, "and the button")
	expect(Actions.is_enabled(&"blame.clear_skips"), "Clear is on")
	# Its version, blamed: still skipped; its menu takes it back.
	var tokens_row: int = list.row_of(tokens)
	list.select_only(tokens_row)
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == tokens)
			and await _blamed(session, view), "a skipped version is blamed")
	expect(PackedStringArray(session.blame_info()["skipped"]).has(tokens), "with its commit still skipped")
	list.grab_focus()
	list.context_menu_requested.emit(tokens_row, Vector2(10, 10))
	expect(_menu_has(view.version_menu(), tr("Don't skip this commit")),
			"the version's menu takes it back: %s" % str(view.version_menu().action_ids()))
	view.version_menu().hide()
	expect(Actions.run_action(&"blame.toggle_skip"), "Don't skip this commit runs")
	expect(await wait_until(func() -> bool:
		var info_now: Dictionary = session.blame_info()
		return PackedStringArray(info_now.get("skipped", [])).is_empty() and String(info_now.get("state", "")) == "done"),
			"nothing is skipped")
	expect(await wait_until(func() -> bool: return not list.is_skipped(tokens)), "the row is not faded")
	# Clear drops the user's skips.
	expect(Actions.run_action(&"blame.toggle_skip"), "skipped again")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"blame.clear_skips")), "Clear is on again")
	expect(Actions.run_action(&"blame.clear_skips"), "Clear runs")
	expect(await wait_until(func() -> bool:
		return PackedStringArray(session.blame_info().get("skipped", [])).is_empty() and view.skipped_text() == tr("None")),
			"nothing is skipped after Clear")
	list.select_only(1)
	expect(await wait_until(func() -> bool: return String(session.blame_info().get("oid", "")) == newest)
			and await _blamed(session, view), "back on the newest version")

	expect(view.left_pane().visible, "the versions stay beside the blame")
	expect(blame.gutter_width() > 0.0 and blame.gutter_width() < blame.size.x * 0.5,
			"the gutter leaves room for the lines")

	# File history on the same file leaves the blame as it is; Blame has
	# nothing to do in the view.
	expect(Actions.run_action(&"file_history.open"), "File history runs while blaming")
	expect(view.shown_path() == FILE and String(session.blame_info()["oid"]) == newest, "the same history and blame")
	expect(not Actions.is_enabled(&"file_history.blame"), "Blame is off in the view")
	expect_eq(Actions.get_action(&"file_history.blame").reason.call(), tr("Already blaming"), "it says why")
	view.version_list().context_menu_requested.emit(view.version_list().cursor, Vector2(10, 10))
	expect(not _menu_has(view.version_menu(), tr("Blame")), "a version's menu has no Blame")
	view.version_menu().hide()

	# A commit that deleted the file has nothing to blame.
	worktree.open_file_history("gone.txt")
	expect(await wait_until(func() -> bool:
		return view.shown_path() == "gone.txt" and list.row_count() == 2 and list.cursor == 0), "a deleted file's history")
	expect(await wait_until(func() -> bool: return view.blame_message_text() == tr("This commit deleted the file.")),
			"the deleting commit says so: %s" % view.blame_message_text())
	expect(not blame.visible, "without lines")
	list.select_only(1)
	expect(await wait_until(func() -> bool: return int(session.blame_info().get("lines", 0)) == 1)
			and await _blamed(session, view), "the commit that added it is blamed")
	expect(view.blame_message_text().is_empty() and blame.visible, "with its line")

	# Closing ends the blame.
	Actions.run_action(&"file_history.close")
	expect(not bool(session.blame_info().get("open", true)), "closing the history closes the blame")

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
				and view.blame_view().visible and view.blame_view().row_count() == int(info["lines"]) \
				and not view.blame_status_text().is_empty() and not view.blame_status_text().begins_with(tr("Blaming")))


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


func _oid(list: FileHistoryList, subject: String) -> String:
	for row: int in list.row_count():
		if String(list.version_at(row).get("subject", "")) == subject:
			return String(list.version_at(row)["oid"])
	return ""


func _click_gutter(blame: BlameView, row: int) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = Vector2(20.0, blame.row_top(row) + blame.row_height() * 0.5 - blame.scroll_offset())
	blame._gui_input(click)


func _menu_has(menu: PopupMenu, label: String) -> bool:
	for i: int in menu.item_count:
		if menu.get_item_text(i) == label:
			return true
	return false
