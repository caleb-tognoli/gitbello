extends SmokeTest
## The Shelves band, first on made-up shelves: row order (current branch,
## then by newest shelf, "No branch" last), chips newest first by time (a
## re-stored shelf keeps its place), chip and row texts and tooltips, gone
## branches struck through, the four-row cap and the wheel, the keyboard,
## the filter and renaming in place. Then in the app on fixture `repo-11`
## (app.txt edited, notes.txt untracked, a stash "work in progress" on
## main): shelve a file, pointer and keyboard selection, the filter, leave
## changes behind on a switch and restore them from the offer, a deleted
## branch's row, preview and restore, discard with undo, the header's bulk
## actions, renaming in a chip, the menus and the per-file actions; the app
## runs git. The app part is skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const BAND: PackedScene = preload("res://app/changes/shelf_band.tscn")
const NOW: int = 1_800_000_000
var _mouse_entered: bool = false


func run() -> void:
	L10n.apply("en")
	await _check_band()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("shelves_smoke: no --fixtures, the app part skipped")
		return
	await _check_app(fixtures.path_join("repo-11"))


# --- The band on its own -----------------------------------------------------------

func _fake(oid: String, shelf_name: String, branch: String, age: int, extra: Dictionary = {}) -> Dictionary:
	var shelf: Dictionary = {"oid": oid, "name": shelf_name, "branch": branch, "time": NOW - age,
		"auto": false, "made_here": true, "files": -1, "branch_exists": true}
	shelf.merge(extra, true)
	return shelf


func _check_band() -> void:
	var band: ShelfBand = BAND.instantiate() as ShelfBand
	ThemeManager.apply(self)
	add_child(band)
	band.position = Vector2.ZERO
	band.size = Vector2(900.0, 300.0)
	band.now = NOW
	# In stash-list order: the re-stored "older on top" sits at stash@{0}
	# with its old time.
	var shelves: Array[Dictionary] = [
		_fake("a1", "older on top", "main", 7200, {"files": 3}),
		_fake("a2", "newest main", "main", 60, {"files": 1}),
		_fake("a3", "topic work", "topic", 120, {"auto": true}),
		_fake("a4", "old feature", "gone", 30, {"branch_exists": false}),
		_fake("a5", "detached", "", 10),
		_fake("a6", "deleted", "dead", 86400 * 20, {"branch_exists": false}),
	]
	band.show_shelves(shelves, "main", PackedStringArray(["origin/gone", "origin/main"]))
	await _settle()
	expect_eq(band.row_branches(), PackedStringArray(["main", "gone", "topic", "dead", ""]),
			"the current branch first, then by newest shelf, No branch last")
	expect_eq(band.row_texts(), PackedStringArray(["newest main", "older on top", "old feature", "topic work",
			"deleted", "detached"]), "each row's chips newest first by time, a re-stored shelf behind newer ones")
	expect_eq(band.chip("a2").texts(), {"name": "newest main", "age": "1m", "auto": false}, "a chip shows name and age")
	expect_eq(band.chip("a1").texts()["age"], "2h", "hours")
	expect_eq(band.chip("a6").texts()["age"], "2w", "weeks")
	expect_eq(band.chip("a5").texts()["age"], "now", "under a minute is now")
	expect(band.chip("a3").texts()["auto"], "an automatic shelf has its mark")
	var lines: PackedStringArray = band.chip("a1").tooltip_lines()
	expect(lines[0] == "older on top" and lines[1] == "main" and "3 files" in lines,
			"the tooltip has the name, branch and file count: %s" % lines)
	expect(not "Shelved automatically" in lines, "a hand-made shelf says nothing about being automatic")
	expect("Shelved automatically" in band.chip("a3").tooltip_lines(), "an automatic one does")
	expect(band.chip("a2").tooltip_lines().has("1 file"), "one file")
	expect_eq(band.chip("a5").tooltip_lines()[1], "No branch", "a chip without a branch says so")
	expect(band.row_label("gone").struck and band.row_label("dead").struck, "gone branches are struck through")
	expect(not band.row_label("main").struck and not band.row_label("").struck, "the others are not")
	expect_eq(band.row_label("").text, "No branch", "the row of stashes made without a branch")
	expect_eq(_row_tooltip(band, "main"), "main\nCurrent branch\n2 shelves", "the current branch's row")
	expect_eq(_row_tooltip(band, "gone"), "gone\nOnly on origin\n1 shelf", "a branch only on a remote")
	expect_eq(_row_tooltip(band, "dead"), "dead\nBranch deleted\n1 shelf", "a deleted branch")
	expect_eq(_row_tooltip(band, ""), "No branch\nStashes made without a branch\n1 shelf", "No branch")
	var label_x: float = band.chips("main")[0].global_position.x
	expect(absf(band.chips("dead")[0].global_position.x - label_x) < 0.5, "the chips start in one column")
	var name_label: Label = band.row_label("topic")
	var name_width: float = name_label.get_theme_font(&"font").get_string_size("topic", HORIZONTAL_ALIGNMENT_LEFT,
			-1.0, name_label.get_theme_font_size(&"font_size")).x
	expect(name_label.size.x >= name_width, "the column fits a short branch name (%s < %s)" % [name_label.size.x, name_width])

	# Four rows show; the band scrolls past them, and a plain wheel over a row
	# scrolls the band.
	var scroll: ScrollContainer = band.rows_scroll()
	var bar: VScrollBar = scroll.get_v_scroll_bar()
	expect(bar.max_value - bar.page > 0.5, "five rows overflow the band (%s of %s)" % [bar.page, bar.max_value])
	expect(scroll.size.y < band.row_control("").position.y + band.row_control("").size.y,
			"the fifth row is out of view")
	var wheel: InputEventMouseButton = InputEventMouseButton.new()
	wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
	wheel.pressed = true
	wheel.factor = 1.0
	wheel.position = band.chip("a2").get_global_rect().get_center()
	wheel.global_position = wheel.position
	get_viewport().push_input(wheel)
	await _settle()
	expect(scroll.scroll_vertical > 0, "the wheel over a row scrolls the band down")
	scroll.scroll_vertical = 0

	# The keyboard: Left and Right along a row, Up and Down across rows, Down
	# from the last row and Enter to the files.
	var files_asked: Array[int] = [0]
	band.files_requested.connect(func() -> void: files_asked[0] += 1)
	var picked: Array[String] = [""]
	band.shelf_selected.connect(func(shelf: Dictionary) -> void: picked[0] = String(shelf.get("oid", "")))
	expect_eq(String(band.selected_shelf()["oid"]), "a2", "the first row's newest shelf starts selected")
	band.focus_band()
	press("Right")
	expect_eq(String(band.selected_shelf()["oid"]), "a1", "Right moves along the row")
	expect_eq(picked[0], "a1", "and reports the shelf")
	expect(band.chip("a1").focused and not band.chip("a2").focused, "the focus ring follows")
	press("Right")
	expect_eq(String(band.selected_shelf()["oid"]), "a1", "Right stops at the row's end")
	press("Up")
	expect_eq(String(band.selected_shelf()["oid"]), "a1", "Up stops at the first row")
	press("Down")
	expect_eq(String(band.selected_shelf()["oid"]), "a4", "Down goes to the next row")
	for i: int in 3:
		press("Down")
	expect_eq(String(band.selected_shelf()["oid"]), "a5", "down to the last row")
	await _settle()
	expect(scroll.scroll_vertical > 0, "the band scrolls to the selection")
	expect_eq(files_asked[0], 0, "no hand-over yet")
	press("Down")
	expect_eq(files_asked[0], 1, "Down from the last row asks for the files")
	press("Enter")
	expect_eq(files_asked[0], 2, "Enter asks for the files")

	# A click on a row's name selects its newest shelf; right-click asks for
	# the row's menu.
	var row_menus: Array[String] = []
	band.row_menu_requested.connect(func(branch: String, _at: Vector2) -> void: row_menus.append(branch))
	var name_click: InputEventMouseButton = InputEventMouseButton.new()
	name_click.button_index = MOUSE_BUTTON_LEFT
	name_click.pressed = true
	band.row_control("topic").get_child(0).gui_input.emit(name_click)
	expect_eq(String(band.selected_shelf()["oid"]), "a3", "a click on a row's name selects its newest shelf")
	name_click.button_index = MOUSE_BUTTON_RIGHT
	band.row_control("dead").get_child(0).gui_input.emit(name_click)
	expect_eq(row_menus, ["dead"] as Array[String], "right-click on a row's name asks for its menu")
	var more: Array[int] = [0]
	band.more_requested.connect(func(_at: Vector2) -> void: more[0] += 1)
	band.more_button().pressed.emit()
	expect_eq(more[0], 1, "⋯ asks for its menu")

	# The filter matches shelf names and branch names, case aside.
	band.filter_field().set_text("TOPIC")
	expect_eq(band.row_branches(), PackedStringArray(["topic"]), "a branch name matches its row")
	band.filter_field().set_text("old")
	expect_eq(band.row_texts(), PackedStringArray(["older on top", "old feature"]), "shelf names match")
	expect_eq(String(band.selected_shelf()["oid"]), "a1", "a hidden selection moves to the first shown")
	band.filter_field().set_text("nothing like it")
	expect(band.row_branches().is_empty() and band.selected_shelf().is_empty(), "no match, no selection")
	expect(band.empty_state().visible and band.empty_state().title() == "No matches", "No matches shows")
	expect(band.restore_button().disabled and band.discard_button().disabled, "Restore and Discard grey out")
	expect(band.empty_state().press("Clear filter"), "Clear filter is offered")
	expect_eq(band.row_branches().size(), 5, "Clear filter brings every row back")
	expect(not band.empty_state().visible, "and hides No matches")

	# Renaming in place: Enter saves, Escape and a blank name keep the name,
	# leaving the field saves.
	var rename_asks: Array[String] = []
	band.rename_requested.connect(func(shelf: Dictionary, text: String) -> void:
		rename_asks.append("%s=%s" % [shelf["oid"], text]))
	band.select_shelf("a2")
	band.edit_selected()
	var editing: ShelfChip = band.editing_chip()
	expect(editing == band.chip("a2") and editing.name_field().has_focus(), "the chip's name turns into a field")
	expect_eq(editing.name_field().text, "newest main", "holding the name")
	editing.name_field().text = "Cancelled"
	press("Escape")
	expect(band.editing_chip() == null and rename_asks.is_empty(), "Escape keeps the name")
	expect(band.has_focus(), "and gives the band the focus back")
	band.edit_selected()
	band.editing_chip().name_field().text = "   "
	band.editing_chip().name_field().text_submitted.emit("   ")
	expect(rename_asks.is_empty(), "a blank name keeps the name")
	band.edit_selected()
	band.editing_chip().name_field().text = "newest main"
	band.editing_chip().name_field().text_submitted.emit("newest main")
	expect(rename_asks.is_empty(), "the same name asks for nothing")
	band.edit_selected()
	band.editing_chip().name_field().text = "Renamed"
	# A refresh while renaming waits for the field to close.
	band.show_shelves(shelves.slice(0, 5), "main", PackedStringArray(["origin/gone"]))
	expect(band.editing_chip() != null, "a refresh does not close the field")
	band.editing_chip().name_field().text_submitted.emit("Renamed")
	expect_eq(rename_asks, ["a2=Renamed"] as Array[String], "Enter saves")
	await _settle()
	expect_eq(band.row_branches().size(), 4, "the refresh lands after the field closes")
	band.edit_selected()
	band.editing_chip().name_field().text = "Away"
	band.restore_button().grab_focus()
	expect_eq(rename_asks, ["a2=Renamed", "a2=Away"] as Array[String], "leaving the field saves")

	# Dropping a dragged chip: onto another existing branch's row only.
	var moves: Array[String] = []
	band.move_requested.connect(func(shelf: Dictionary, branch: String) -> void:
		moves.append("%s>%s" % [shelf["oid"], branch]))
	var topic_drag: Dictionary = {"kind": "shelf", "shelf": band.chip("a3").shelf}
	expect(band.can_drop_on("main", topic_drag), "a chip drops on another branch's row")
	expect(not band.can_drop_on("topic", topic_drag), "not on its own row")
	expect(not band.can_drop_on("gone", topic_drag), "not on a gone branch's row")
	expect(not band.can_drop_on("", topic_drag), "not on No branch")
	expect(not band.can_drop_on("main", {"kind": "file"}), "only chips drop")
	expect(band.can_drop_on("topic", {"kind": "shelf", "shelf": band.chip("a5").shelf}),
			"a stash without a branch drops on a branch")
	# A real pointer drag onto another row's name marks the row and asks to
	# move; dropping on a row's chips does the same.
	band.rows_scroll().scroll_vertical = 0
	await _settle()
	var main_name: Vector2 = (band.row_control("main").get_child(0) as Control).get_global_rect().get_center()
	await _drag(band.chip("a3").get_global_rect().get_center(), main_name, func() -> void:
		expect(band.drop_row() == band.row_control("main"), "the row under a dragged chip is marked"))
	expect(band.drop_row() == null, "the mark goes on drop")
	expect_eq(moves, ["a3>main"] as Array[String], "dropping on a row's name asks to move the shelf there")
	band.drop_on("main", {"kind": "shelf", "shelf": band.chip("a5").shelf})
	band.drop_on("topic", topic_drag)
	band.drop_on("gone", topic_drag)
	expect_eq(moves, ["a3>main", "a5>main"] as Array[String], "drops on refused rows ask nothing")
	# Autoscroll near the rows' edges, faster nearer them.
	expect(band.autoscroll_step(2.0, 200.0, 0.1) < band.autoscroll_step(12.0, 200.0, 0.1), "near the top: up")
	expect(band.autoscroll_step(12.0, 200.0, 0.1) < 0.0, "within the edge zone")
	expect(band.autoscroll_step(198.0, 200.0, 0.1) > band.autoscroll_step(188.0, 200.0, 0.1), "near the bottom: down")
	expect(band.autoscroll_step(188.0, 200.0, 0.1) > 0.0, "within the edge zone")
	expect_eq(band.autoscroll_step(100.0, 200.0, 0.1), 0.0, "not in the middle")
	expect_eq(band.autoscroll_step(-5.0, 200.0, 0.1), 0.0, "nor outside")
	# Restore is a split button whose ▾ asks for Restore in new worktree.
	var split: SplitButton = band.restore_button() as SplitButton
	expect(split != null, "Restore is a split button")
	var restore_menus: Array[int] = [0]
	band.restore_menu_requested.connect(func(_at: Vector2) -> void: restore_menus[0] += 1)
	split.menu_requested.emit()
	expect_eq(restore_menus[0], 1, "its ▾ asks for the menu")
	expect_eq(band.restore_items, [&"shelf.restore_new_worktree"] as Array[StringName], "holding Restore in new worktree")

	# Many shelves on one branch wrap under its name; the band shows four
	# lines of chips; Up and Down step between lines.
	var many: Array[Dictionary] = []
	for i: int in 24:
		many.append(_fake("m%02d" % i, "work in progress %d" % i, "main", 60 * (i + 1)))
	many.append(_fake("t1", "topic work", "topic", 30))
	band.size.x = 700.0
	band.show_shelves(many, "main", PackedStringArray())
	await _settle()
	await _settle()
	var main_chips: Array[ShelfChip] = band.chips("main")
	var first_top: float = main_chips[0].global_position.y
	var second_line: ShelfChip = null
	for item: ShelfChip in main_chips:
		if item.global_position.y > first_top + 1.0:
			second_line = item
			break
	expect(second_line != null, "main's chips wrap onto more lines")
	expect(second_line != null and absf(second_line.global_position.x - main_chips[0].global_position.x) < 0.5,
			"the next line starts in the chips' column, under the name's")
	var chip_h: float = main_chips[0].size.y
	var shown: float = band.rows_scroll().size.y
	expect(shown > chip_h * 3.5 and shown < chip_h * 4.0 + 40.0,
			"the band shows about four lines of chips (%.0f, a chip %.0f)" % [shown, chip_h])
	var label_y: float = band.row_label("main").get_global_rect().get_center().y
	expect(absf(label_y - main_chips[0].get_global_rect().get_center().y) < 1.5, "the name lines up with the first line")
	band.rows_scroll().scroll_vertical = 0
	band.focus_band()
	press("Down")
	var below: ShelfChip = band.chip(String(band.selected_shelf()["oid"]))
	expect(below != null and below.global_position.y > first_top + 1.0 and band.chips("main").has(below),
			"Down goes to the next line of the same branch")
	press("Up")
	expect_eq(String(band.selected_shelf()["oid"]), "m00", "Up comes back to the first line")
	var downs: int = 0
	while files_asked[0] == 2 and downs < 20:
		press("Down")
		downs += 1
	expect_eq(String(band.selected_shelf()["oid"]), "t1", "Down walks the lines to the topic row")
	expect_eq(files_asked[0], 3, "and past its line hands over to the files")
	band.queue_free()
	await get_tree().process_frame


func _row_tooltip(band: ShelfBand, branch: String) -> String:
	return (band.row_control(branch).get_child(0) as Control).tooltip_text


# --- The app ------------------------------------------------------------------------

func _check_app(repo: String) -> void:
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var operation_errors: Array[String] = []
	session.job_finished.connect(func(_id: int, label: String, ok: bool, error: Dictionary) -> void:
		if not ok:
			operation_errors.append("%s: %s" % [label, error]))
	expect(await wait_until(func() -> bool: return session.change_count() == 2 and session.shelves().size() == 1),
			"repo-11 has two changes and one stash")
	press("Alt+1")
	var view: ChangesView = page.changes()
	var shelves: ShelfBand = view.shelf_band()
	expect(not shelves.is_visible_in_tree(), "Changes does not show the band")
	expect(page.active_view().shelves_button().visible, "a repository with a stash shows Shelves")
	expect(Actions.run_action(&"view.shelves"), "Shelves opens through the registry")
	expect(shelves.is_visible_in_tree() and shelves.shelf_count() == 1, "the band lists the fixture's stash")
	expect_eq(shelves.row_branches(), PackedStringArray(["main"]), "in main's row")
	var wip_oid: String = String(_shelf(session, "work in progress")["oid"])
	expect_eq(shelves.chip(wip_oid).texts()["name"], "work in progress", "the stash is a chip")
	expect(await wait_until(func() -> bool: return shelves.chip(wip_oid) != null \
			and shelves.chip(wip_oid).tooltip_lines().has("1 file")),
			"its tooltip counts its file: %s" % [shelves.chip(wip_oid).tooltip_lines()])
	expect(not view.list().is_visible_in_tree(), "the Changes list column is hidden")
	expect(view.shelf_files().is_visible_in_tree(), "the shelf's files show under the band")
	expect(not view.commit_box().is_visible_in_tree(), "Shelves has no commit form")
	expect(not Actions.is_enabled(&"changes.commit"), "commit is disabled in Shelves")
	press("Alt+1")

	# Shelve app.txt (highlighted first) under a name.
	var list: ChangeList = view.list()
	expect_eq(list.path_at(list.cursor), "app.txt", "app.txt is highlighted")
	view.list().context_menu_requested.emit(list.cursor, Vector2.ZERO)
	expect(view.context_menu().press_id(&"changes.shelve"), "the file's Shelve… runs")
	var ops: RepoOps = page.ops()
	var form: FormDialog = ops.form()
	expect(await wait_until(func() -> bool: return form.visible), "the shelve form asks for a name")
	(form.field("name") as LineEdit).text = "app edit"
	expect(form.submit(), "the shelve form submits")
	expect(await wait_until(func() -> bool: return session.change_count() == 1 and shelves.shelf_count() == 2),
			"app.txt was shelved: %d changes, %d shelves" % [session.change_count(), shelves.shelf_count()])
	expect_eq(read_file(repo.path_join("app.txt")), "v2\n", "app.txt is back to the last commit")
	for frame: int in 3:
		await get_tree().process_frame
	_click_at(page.active_view().shelves_button().get_global_rect().get_center())
	await get_tree().process_frame
	expect_eq(page.view, WorktreeView.View.SHELVES, "clicking the navigation button opens Shelves")
	var edit_oid: String = String(_shelf(session, "app edit")["oid"])
	expect_eq(shelves.row_texts(), PackedStringArray(["app edit", "work in progress"]), "the newer shelf comes first")
	expect(shelves.select_shelf(edit_oid), "select the newer shelf")
	for frame: int in 3:
		await get_tree().process_frame
	# Real pointer input on a chip.
	_click_at(shelves.chip(wip_oid).get_global_rect().get_center())
	expect(await wait_until(func() -> bool: return String(view.selected_shelf().get("name", "")) == "work in progress"),
			"clicking a chip selects it")
	expect(shelves.has_focus(), "and focuses the band")
	expect(await wait_until(func() -> bool: return _diff_has(view.diff_view(), "stashed change")),
			"clicking a shelf opens its saved file preview")
	press("Left")
	expect_eq(String(view.selected_shelf().get("name", "")), "app edit", "Left selects the chip before")
	expect(await wait_until(func() -> bool: return view.shelf_files().row_count() == 1 \
			and _diff_has(view.diff_view(), "local edit")), "its files and diff load")
	press("Enter")
	expect(view.shelf_files().has_focus(), "Enter goes to the shelf's files")
	press("Escape")
	expect(shelves.has_focus(), "Escape goes back to the band")
	press("Down")
	expect(view.shelf_files().has_focus(), "Down from the last row goes to the files")
	press("Up")
	expect(shelves.has_focus(), "Up from the first file goes back")
	expect(Actions.run_action(&"list.reveal_selection"), "K runs on the band")

	# The filter.
	shelves.filter_field().set_text("APP EDIT")
	expect_eq(shelves.row_texts(), PackedStringArray(["app edit"]), "name filtering ignores case")
	shelves.filter_field().set_text("no matching shelf")
	expect(view.selected_shelf().is_empty(), "no match clears the selected shelf")
	expect(not view.shelf_files_split().visible, "no match hides the files and diff")
	expect(not Actions.is_enabled(&"shelf.restore"), "no match disables shelf actions")
	expect(shelves.empty_state().press("Clear filter"), "Clear filter shows")
	expect_eq(shelves.row_texts().size(), 2, "Clear filter brings the shelves back")
	expect(view.shelf_files_split().visible, "and the files and diff")
	press("Ctrl+F")
	expect(shelves.filter_field().text_box().has_focus(), "Ctrl+F focuses the band's filter")
	press("Escape")
	expect(shelves.has_focus(), "Escape in the filter goes to the band")
	press("Alt+1")

	# Switch with notes.txt still changed: leave it on main.
	var created: bool = await _job_ok(session, session.create_branch("topic", "HEAD", false))
	expect(created, "topic created")
	ops.checkout_branch("topic")
	var dialog: ConfirmationDialog = ops.switch_dialog()
	expect(await wait_until(func() -> bool: return dialog.visible), "the switch asks what to do with the changes")
	ops.leave_button().pressed.emit()
	expect(await wait_until(func() -> bool: return session.current_branch() == "topic" and session.change_count() == 0),
			"switched to topic without the changes")
	expect(not view.offer_bar().visible, "no offer on topic")
	expect(page.active_view().shelves_button().visible, "other branches' shelves keep the button visible")
	expect(Actions.run_action(&"view.shelves"), "shelves can be opened on a clean branch")
	expect_eq(shelves.row_branches(), PackedStringArray(["main"]), "main's row stays")
	expect(await wait_until(func() -> bool: return _auto_chips(shelves, "main") == 1),
			"the changes left behind are an automatic chip: %s" % [session.shelves()])
	expect(await wait_until(func() -> bool: return view.diff_panel().visible and view.diff_view().row_count() > 0),
			"a clean working copy still shows the shelf preview")
	expect(not view.empty_state().visible, "No local changes does not cover the shelf preview")
	write_file(repo.path_join("topic.txt"), "topic work\n")
	session.refresh()
	expect(await wait_until(func() -> bool: return session.change_count() == 1), "topic edit is seen")
	expect(await _job_ok(session, session.shelve(PackedStringArray(["topic.txt"]), "topic work")), "shelf on topic created")
	expect(await wait_until(func() -> bool: return session.change_count() == 0), "topic is clean again")
	expect(await wait_until(func() -> bool: return shelves.row_branches() == PackedStringArray(["topic", "main"])),
			"the current branch's row comes first: %s" % [shelves.row_branches()])
	press("Alt+1")

	# Back on main: the changes left there are offered back.
	ops.checkout_branch("main")
	expect(await wait_until(func() -> bool: return session.current_branch() == "main"), "back on main")
	expect(await wait_until(func() -> bool: return view.offer_bar().visible), "the offer shows on main")
	expect(await wait_until(func() -> bool: return view.offer_label_text() == "1 change was left on main"),
			"it counts the changes: %s" % view.offer_label_text())
	expect(Actions.run_action(&"shelf.restore_left"), "Restore runs")
	expect(await wait_until(func() -> bool: return session.change_count() == 1 and not view.offer_bar().visible),
			"notes.txt is back and the offer is gone")
	expect_eq(read_file(repo.path_join("notes.txt")), "untracked\n", "notes.txt has its content")

	# A deleted branch's row is struck through.
	expect(Actions.run_action(&"view.shelves"), "open Shelves again")
	expect(await wait_until(func() -> bool: return shelves.row_branches() == PackedStringArray(["main", "topic"])),
			"main's row first now: %s" % [shelves.row_branches()])
	expect(not shelves.row_label("topic").struck, "topic still exists")
	_git(repo, ["branch", "-D", "topic"])
	session.refresh()
	expect(await wait_until(func() -> bool: return shelves.row_label("topic") != null and shelves.row_label("topic").struck),
			"deleting topic strikes its row through")
	expect("Branch deleted" in (shelves.row_control("topic").get_child(0) as Control).tooltip_text,
			"and its tooltip says so")
	expect(await _job_ok(session, session.discard_shelf(String(_shelf(session, "topic work")["oid"]))),
			"remove the topic shelf")
	expect(await wait_until(func() -> bool: return shelves.row_branches() == PackedStringArray(["main"])),
			"its row goes with it")

	# Preview a shelved file, then restore that shelf.
	var shelf: Dictionary = _shelf(session, "app edit")
	expect(not shelf.is_empty(), "the app edit shelf is listed")
	shelves.select_shelf(String(shelf["oid"]))
	expect(await wait_until(func() -> bool: return view.shelf_files().choose_path("app.txt")),
			"its files load: %s" % [shelves.row_texts()])
	var diff: DiffView = view.diff_view()
	expect(await wait_until(func() -> bool: return _diff_has(diff, "local edit")), "the preview shows the shelved edit")
	expect(not diff.pickable, "a shelved file has no checkboxes")
	for choice: String in ["light", "dark"]:
		Actions.run_action(StringName("view.theme_" + choice))
		await get_tree().process_frame
		expect(shelves.is_visible_in_tree() and view.diff_panel().is_visible_in_tree(), "shelves follow the live theme")
	session.refresh()
	expect(await wait_until(func() -> bool: return _diff_has(diff, "local edit")), "refresh preserves the shelf preview")
	expect(shelves.select_shelf(String(shelf["oid"])), "the shelf can be selected")
	shelves.restore_button().pressed.emit()
	expect(await wait_until(func() -> bool: return read_file(repo.path_join("app.txt")) == "local edit\n"),
			"Restore puts the shelved edit back; errors: %s" % [operation_errors])
	expect(await wait_until(func() -> bool: return _shelf(session, "app edit").is_empty()), "the restored shelf is gone")

	# Discard the fixture's stash, then undo.
	var wip: Dictionary = _shelf(session, "work in progress")
	expect(shelves.select_shelf(String(wip.get("oid", ""))), "the stash can be selected")
	shelves.discard_button().pressed.emit()
	expect(await wait_until(func() -> bool: return form.visible and form.title == "Discard shelf"), "discarding asks first")
	expect_eq(form.item_texts(), PackedStringArray(["work in progress"]), "the form names the shelf")
	expect(form.item_facts("shelf").size() >= 1, "with its facts: %s" % form.item_facts("shelf"))
	expect(form.submit(), "Discard submits")
	expect(await wait_until(func() -> bool: return session.shelves().is_empty()), "the stash is dropped")
	# Shelves opened on demand stays open with no shelves left; Close takes it out.
	expect_eq(page.view, WorktreeView.View.SHELVES, "discarding the last shelf keeps Shelves shown")
	expect(page.active_view().shelves_button().visible, "its tab stays with no shelves left")
	expect(Actions.is_enabled(&"view.shelves"), "View → Shelves still runs without shelves")
	expect(Actions.run_action(&"view.close"), "Close view closes Shelves")
	expect(not page.active_view().shelves_button().visible, "closing takes Shelves out of the switch")
	expect(page.view != WorktreeView.View.SHELVES, "and shows another view")
	page.show_view(WorktreeView.View.CHANGES)
	expect(await wait_until(func() -> bool: return Actions.run_action(&"shelf.undo_discard")), "Undo shelf discard runs")
	expect(await wait_until(func() -> bool: return _shelf(session, "work in progress").get("oid", "") == wip["oid"]),
			"the same stash is back")
	expect(await wait_until(func() -> bool: return page.active_view().shelves_button().visible),
			"a shelf back opens Shelves again")
	expect_eq(page.view, WorktreeView.View.CHANGES, "Undo does not steal the active view")
	expect(await _job_ok(session, session.discard_shelf(String(wip["oid"]))), "remove the remaining fixture shelf")
	expect(await wait_until(func() -> bool: return session.shelves().is_empty()), "empty again")
	page.active_view().close_view(WorktreeView.View.SHELVES)
	expect(not page.active_view().shelves_button().visible, "its × takes Shelves out")
	list.select_only(0)
	for frame: int in 3:
		await get_tree().process_frame
	var header_label: Control = view.list_header().get_node("%Label") as Control
	_click_at(header_label.get_global_rect().get_center(), MOUSE_BUTTON_RIGHT)
	expect(view.context_menu().visible, "right-clicking the changed-file count opens its menu")
	expect_eq(view.menu_labels(), PackedStringArray(["Absorb changes…", "Shelve all…", "Discard all…"]),
			"the header offers Shelve and Discard of the checked files, all of them here")
	view.context_menu().hide()
	expect(Actions.run_action(&"changes.shelve"), "Shelve… runs on the checked files")
	expect(form.visible, "bulk shelving asks for a name")
	(form.field("name") as LineEdit).text = "Final shelf"
	expect(form.submit(), "bulk shelf submits")
	expect(await wait_until(func() -> bool: return session.change_count() == 0), "bulk shelve includes the unhighlighted file")
	expect(await wait_until(func() -> bool: return page.active_view().shelves_button().visible), "first shelf reveals button")
	expect(Actions.run_action(&"view.shelves"), "open the only shelf")
	expect(await wait_until(func() -> bool: return session.change_count() == 0 and _diff_has(diff, "local edit")),
			"preview remains visible with all changes shelved")

	# Renaming in the chip.
	var final_chip: ShelfChip = shelves.chip(String(view.selected_shelf()["oid"]))
	final_chip.clicked.emit(MOUSE_BUTTON_LEFT, Vector2.ZERO, true)
	var field: LineEdit = shelves.editing_chip().name_field() if shelves.editing_chip() != null else null
	expect(field != null and field.has_focus(), "double-clicking a chip renames it in place")
	expect(not form.visible, "renaming has no dialog")
	if field != null:
		field.text = "Cancelled name"
	press("Escape")
	expect(shelves.editing_chip() == null, "Escape ends renaming")
	expect_eq(String(view.selected_shelf().get("name", "")), "Final shelf", "Escape keeps the original name")
	expect(Actions.run_action(&"shelf.rename"), "the registry also starts renaming")
	shelves.editing_chip().name_field().text = "   "
	shelves.editing_chip().name_field().text_submitted.emit("   ")
	expect_eq(String(view.selected_shelf().get("name", "")), "Final shelf", "blank names keep the original")
	press("F2")
	expect(shelves.editing_chip() != null, "F2 on the band renames")
	shelves.editing_chip().name_field().text = "Renamed shelf"
	shelves.editing_chip().name_field().text_submitted.emit("Renamed shelf")
	expect(await wait_until(func() -> bool: return String(view.selected_shelf().get("name", "")) == "Renamed shelf"),
			"rename keeps the selected shelf")
	Actions.run_action(&"shelf.rename")
	shelves.editing_chip().name_field().text = "Click-away name"
	shelves.restore_button().grab_focus()
	expect(await wait_until(func() -> bool: return String(view.selected_shelf().get("name", "")) == "Click-away name"),
			"leaving the field saves the name")

	# The menus: ⋯ and a chip's.
	shelves.more_button().pressed.emit()
	expect(view.context_menu().visible, "⋯ opens its menu")
	expect_eq(view.context_menu().action_ids(), [&"shelf.rename", &"shelf.cleanup", &"shelf.undo_discard"] as Array[StringName],
			"⋯ has Rename, Clean up and Undo shelf discard")
	view.context_menu().hide()
	final_chip = shelves.chip(String(view.selected_shelf()["oid"]))
	final_chip.clicked.emit(MOUSE_BUTTON_RIGHT, final_chip.get_screen_position(), false)
	expect(view.context_menu().visible, "right-clicking a chip opens its menu")
	expect_eq(view.context_menu().action_ids(), [&"shelf.restore", &"shelf.restore_new_worktree", &"shelf.rename",
			&"shelf.move_other", &"shelf.discard"] as Array[StringName],
			"a chip's menu: Restore, in a new worktree, Rename, Move (Other only: no other branch) and Discard")
	view.context_menu().hide()
	expect_eq(shelves.restore_button().get_parent(), shelves.discard_button().get_parent(),
			"Restore and Discard share the filter's row")
	expect(Actions.run_action(&"shelf.restore"), "restore the last shelf")
	expect(await wait_until(func() -> bool: return session.shelves().is_empty()), "the last shelf is restored")
	expect_eq(page.view, WorktreeView.View.SHELVES, "Shelves stays shown with its last shelf restored")
	page.active_view().close_view(WorktreeView.View.SHELVES)
	expect(await wait_until(func() -> bool: return page.view == WorktreeView.View.CHANGES),
			"closing Shelves returns to Changes")
	expect(not page.active_view().shelves_button().visible, "closing hides the Shelves button")
	var pickable: bool = await wait_until(func() -> bool: return view.diff_view().pickable)
	expect(pickable, "Changes restores its selectable diff: cursor %d, files %d, info %s" % [
			view.list().cursor, view.list().row_count(), session.diff_info()])
	# The same header action honors the visible list even when filtered.
	for query: String in ["app.txt", ""]:
		view.filter_field().set_text(query)
		expect(Actions.run_action(&"changes.discard"), "Discard… runs on the checked files")
		expect(form.visible and form.title == "Discard changes", "bulk discard asks for confirmation")
		expect(form.submit(), "Discard submits")
		var remaining: int = 1 if not query.is_empty() else 0
		expect(await wait_until(func() -> bool: return session.change_count() == remaining), "discard covers only listed paths")
		if not query.is_empty():
			expect_eq(read_file(repo.path_join("notes.txt")), "untracked\n", "filter-hidden changes are kept")
		expect(Actions.run_action(&"changes.undo_discard"), "bulk discard can be undone")
		expect(await wait_until(func() -> bool: return session.change_count() == 2), "undo restores both files")

	# Per-file shelf actions target the right-clicked file, retain the rest,
	# follow the replacement shelf and undo without duplicating it.
	expect(await _job_ok(session, session.shelve(session.change_paths(0, session.shown_change_count()), "File actions")), "create a multi-file shelf")
	expect(await wait_until(func() -> bool: return not _shelf(session, "File actions").is_empty()), "file-action shelf appears")
	Actions.run_action(&"view.shelves")
	shelves.select_shelf(String(_shelf(session, "File actions")["oid"]))
	expect(await wait_until(func() -> bool: return view.shelf_files().row_count() == 2), "both saved files load")
	var shelf_files: ShelfFileList = view.shelf_files()
	# Keep the target file row clear of the bounded notification overlay.
	for toast: Node in main.toasts().get_node("Scroll/Stack").get_children():
		toast.queue_free()
	for frame: int in 3:
		await get_tree().process_frame
	_click_at(shelf_files.global_position + Vector2(shelf_files.size.x / 2.0, shelf_files.row_height() * 1.5), MOUSE_BUTTON_RIGHT)
	var hovered: Control = get_viewport().gui_get_hovered_control()
	expect(view.context_menu().visible, "right-clicking a shelved file opens its menu: files %s; mouse %s; hovered %s; overlay %s" % [
			shelf_files.get_global_rect(), get_viewport().get_mouse_position(), str(hovered.get_path()) if hovered != null else "none", page.active_view().overlay().visible])
	expect_eq(view.context_menu().action_ids(), [&"diff.open_file", &"file_history.open", &"diff.copy_path",
			&"shelf.restore_file", &"shelf.discard_file"] as Array[StringName],
			"file menu has Open, the history, Copy path and the per-file actions")
	expect_eq(view.selected_shelf_file(), "notes.txt", "the right-clicked file is the action target")
	view.context_menu().hide()
	var original_oid: String = String(view.selected_shelf()["oid"])
	expect(Actions.run_action(&"shelf.discard_file"), "discard the selected shelved file")
	expect(form.visible and form.title == "Discard shelved file", "file discard asks for confirmation")
	expect_eq(form.item_texts(), PackedStringArray(["notes.txt"]), "the form names the file")
	expect(form.submit(), "Discard submits")
	expect(await wait_until(func() -> bool: return view.shelf_files().row_count() == 1 and String(view.selected_shelf().get("oid", "")) != original_oid), "discard selects the remainder and reloads its files")
	expect_eq(session.change_count(), 0, "discarding a shelved file leaves the working copy alone")
	expect_eq(String(view.selected_shelf().get("name", "")), "File actions", "the shelf keeps its name")
	expect(Actions.run_action(&"shelf.undo_discard"), "undo a partial discard")
	expect(await wait_until(func() -> bool: return view.shelf_files().row_count() == 2 and String(view.selected_shelf().get("oid", "")) == original_oid), "Undo restores the original shelf and selection")
	expect_eq(session.shelves().size(), 1, "Undo does not duplicate the shelf")
	shelf_files.choose_path("notes.txt")
	expect(Actions.run_action(&"shelf.restore_file"), "restore only notes.txt")
	expect(await wait_until(func() -> bool: return session.change_count() == 1 and view.shelf_files().row_count() == 1), "only one file returns to the working copy")
	expect_eq(read_file(repo.path_join("notes.txt")), "untracked\n", "untracked file content restored")
	expect_eq(read_file(repo.path_join("app.txt")), "v2\n", "app.txt stays shelved")
	expect_eq(view.selected_shelf_file(), "app.txt", "next remaining file is selected")
	expect(Actions.run_action(&"shelf.discard_file"), "discard the last shelved file")
	expect(form.submit(), "Discard submits")
	expect(await wait_until(func() -> bool: return session.shelves().is_empty()), "last-file discard empties the shelves")
	expect_eq(page.view, WorktreeView.View.SHELVES, "Shelves stays shown when it empties")
	page.show_view(WorktreeView.View.CHANGES)
	expect(Actions.run_action(&"shelf.undo_discard"), "undo last-file discard")
	expect(await wait_until(func() -> bool: return session.shelves().size() == 1), "the shelf reappears")
	expect_eq(page.view, WorktreeView.View.CHANGES, "Undo keeps the current view")
	Actions.run_action(&"view.shelves")
	expect(await wait_until(func() -> bool: return view.shelf_files().row_count() == 1), "last file loads again")
	expect(Actions.run_action(&"shelf.restore_file"), "restore the last file")
	expect(await wait_until(func() -> bool: return session.shelves().is_empty() and session.change_count() == 2),
			"last-file restore brings both files back")
	expect_eq(page.view, WorktreeView.View.SHELVES, "Shelves stays shown after its last file is restored")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## How many chips of `branch`'s row show the automatic mark.
func _auto_chips(band: ShelfBand, branch: String) -> int:
	var count: int = 0
	for item: ShelfChip in band.chips(branch):
		if bool(item.texts()["auto"]):
			count += 1
	return count


func _settle() -> void:
	for frame: int in 4:
		await get_tree().process_frame


func _git(repo: String, args: Array[String]) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + PackedStringArray(args), output, true)


func _shelf(session: RepoSession, shelf_name: String) -> Dictionary:
	for shelf: Dictionary in session.shelves():
		if String(shelf["name"]) == shelf_name:
			return shelf
	return {}


## Drags with the left button from `from` to `to` (screen points) in steps;
## `over` runs while the pointer rests over `to`, before the release.
func _drag(from: Vector2, to: Vector2, over: Callable = Callable()) -> void:
	if not _mouse_entered:
		get_viewport().notify_mouse_entered()
		_mouse_entered = true
	var press_event: InputEventMouseButton = InputEventMouseButton.new()
	press_event.button_index = MOUSE_BUTTON_LEFT
	press_event.pressed = true
	press_event.position = from
	press_event.global_position = from
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = from
	motion.global_position = from
	get_viewport().push_input(motion, true)
	get_viewport().push_input(press_event, true)
	for i: int in range(1, 9):
		motion = InputEventMouseMotion.new()
		motion.button_mask = MOUSE_BUTTON_MASK_LEFT
		motion.position = from.lerp(to, float(i) / 8.0)
		motion.global_position = motion.position
		motion.relative = (to - from) / 8.0
		get_viewport().push_input(motion, true)
		await get_tree().process_frame
	if over.is_valid():
		over.call()
	var release: InputEventMouseButton = press_event.duplicate() as InputEventMouseButton
	release.pressed = false
	release.position = to
	release.global_position = to
	get_viewport().push_input(release, true)
	await _settle()


func _click_at(at: Vector2, button: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	if not _mouse_entered:
		get_viewport().notify_mouse_entered()
		_mouse_entered = true
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	get_viewport().push_input(motion, true)
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = button
	click.pressed = true
	click.position = at
	click.global_position = at
	get_viewport().push_input(click, true)
	var release: InputEventMouseButton = click.duplicate() as InputEventMouseButton
	release.pressed = false
	get_viewport().push_input(release, true)


func _diff_has(diff: DiffView, needle: String) -> bool:
	for i: int in diff.row_count():
		if diff.line_text(i).contains(needle):
			return true
	return false


## Waits for `job` of `session` to finish; returns whether it succeeded.
func _job_ok(session: RepoSession, job: int) -> bool:
	if job < 0:
		return false
	var done: Array[bool] = [false, false]
	var on_finished: Callable = func(id: int, _label: String, ok: bool, _error: Dictionary) -> void:
		if id == job:
			done[0] = true
			done[1] = ok
	session.job_finished.connect(on_finished)
	var finished: bool = await wait_until(func() -> bool: return done[0])
	session.job_finished.disconnect(on_finished)
	return finished and done[1]
