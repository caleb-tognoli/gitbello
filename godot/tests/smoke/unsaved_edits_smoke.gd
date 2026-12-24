extends SmokeTest
## Unsaved edits typed in the Changes diff: the dot on the diff's header and
## the file's row, Save file (Ctrl+S), "Save and proceed / Cancel" before
## ticking, Discard and Commit, Settings' Save edits without asking, "Save /
## Discard / Cancel" before showing another file, view or tab, closing the
## tab (alone, or with Close all tabs) or quitting, Edit → Undo of a save, and the strip of a file changed on
## disk (Reload, Overwrite, and Save asking first).
## Uses fixture `repo-20` (and opens `repo-19` as a second tab); GDScript
## only writes app.txt, the app runs git. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _diff: DiffView = null
var _session: RepoSession = null
var _view: ChangesView = null
var _unsaved: UnsavedEdits = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("unsaved_edits_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-20")
	var file: String = repo.path_join("app.txt")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	expect(await wait_until(func() -> bool: return _session.change_count() == 2), "the fixture's changes load")
	page.show_view(WorktreeView.View.CHANGES)
	_view = page.changes()
	_unsaved = _view.unsaved()
	var list: ChangeList = _view.list()
	var panel: DiffPanel = _view.diff_panel()
	_diff = _view.diff_view()
	_select(list, "app.txt")
	expect(await wait_until(func() -> bool:
		return _diff.row_count() > 0 and bool(_session.draft_status().get("ready", false))), "app.txt's draft loads")
	expect(not Actions.is_enabled(&"changes.save_file"), "nothing to save yet")

	# Typing: the dot on the header and the row, and Save file turns on.
	await _type_at_end("X")
	expect(_unsaved.is_dirty(), "the file has unsaved edits")
	expect(await wait_until(func() -> bool: return panel.is_unsaved_shown(), 5000), "the header shows the dot")
	expect(await wait_until(func() -> bool: return list.unsaved_path == "app.txt", 5000), "the row shows the dot")
	expect(Actions.is_enabled(&"changes.save_file"), "Save file is on")

	# Ticking the file asks first; Cancel leaves it as it was.
	var index: int = _session.change_index("app.txt")
	var pick: String = String(list.row(index).get("pick", ""))
	list.toggle_rows(PackedInt32Array([index]))
	expect(_dialog_says("|Save and proceed|"), "ticking asks first: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(String(list.row(_session.change_index("app.txt")).get("pick", "")), pick, "Cancel ticks nothing")
	expect_eq(read_file(file), "local edit\n", "Cancel saves nothing")
	# Save and proceed saves, then ticks.
	list.toggle_rows(PackedInt32Array([_session.change_index("app.txt")]))
	_unsaved.answer("ok")
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editX\n" and not _unsaved.is_dirty() \
				and String(list.row(_session.change_index("app.txt")).get("pick", "")) != pick, 10_000),
			"Save and proceed saves and ticks (%s)" % read_file(file).strip_edges())
	expect(not panel.is_unsaved_shown() and list.unsaved_path.is_empty(), "the dots go once saved")

	# Save edits without asking: ticking saves without a question.
	Core.set_settings({"save_without_asking": true})
	await _type_at_end("Y")
	pick = String(list.row(_session.change_index("app.txt")).get("pick", ""))
	list.toggle_rows(PackedInt32Array([_session.change_index("app.txt")]))
	expect(_unsaved.open_dialog() == null, "no question with Save edits without asking")
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editXY\n" \
				and String(list.row(_session.change_index("app.txt")).get("pick", "")) != pick, 10_000),
			"it saves, then ticks")
	Core.set_settings({"save_without_asking": false})
	list.toggle_rows(PackedInt32Array([_session.change_index("app.txt")]))
	expect(await wait_until(func() -> bool:
		return String(list.row(_session.change_index("app.txt")).get("pick", "")) == pick, 5000), "ticked again")

	# Discard asks to save first; Cancel asks nothing more.
	await _type_at_end("Z")
	list.select_only(_session.change_index("app.txt"))
	list.grab_focus()
	press("Delete")
	expect(_dialog_says("|Save and proceed|"), "Discard asks to save first")
	_unsaved.answer("cancel")
	expect(not _view.discard_form().visible, "Cancel does not go on to the discard question")

	# Another file: Save / Discard / Cancel. Cancel keeps the file shown.
	_select(list, "notes.txt")
	expect(_dialog_says("|Save|Discard|app.txt"), "showing another file asks: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(list.path_at(list.cursor), "app.txt", "Cancel goes back to app.txt")
	expect(_unsaved.is_dirty(), "the edits stay")
	# So does a Folded files header, which would show its files.
	var groups: Array[Dictionary] = [{"name": "Notes", "patterns": PackedStringArray(["notes.txt"]), "on": true}]
	_session.set_global_folded(groups)
	expect(await wait_until(func() -> bool: return list.group_row("Notes") >= 0), "notes.txt folds")
	list.select_only(list.group_row("Notes"))
	expect(_dialog_says("|Save|Discard|app.txt"), "a group's header asks: %s" % _dialog_text())
	expect(not panel.shows_files(), "app.txt stays until the answer")
	_unsaved.answer("cancel")
	expect_eq(list.path_at(list.cursor), "app.txt", "Cancel goes back to app.txt")
	_session.set_global_folded([] as Array[Dictionary])
	expect(await wait_until(func() -> bool: return _session.change_index("notes.txt") >= 0), "notes.txt unfolds")
	expect(_unsaved.is_dirty(), "the edits still stay")
	_select(list, "notes.txt")
	_unsaved.answer("discard")
	expect(await wait_until(func() -> bool: return String(_session.diff_info().get("path", "")) == "notes.txt", 5000),
			"Discard shows the other file")
	expect_eq(read_file(file), "local editXY\n", "Discard drops the edits")

	# Another view: Save saves, then History shows.
	_select(list, "app.txt")
	expect(await wait_until(func() -> bool: return bool(_session.draft_status().get("ready", false)), 5000), "back on app.txt")
	await _type_at_end("W")
	page.show_view(WorktreeView.View.HISTORY)
	expect(_dialog_says("|Save|Discard|app.txt"), "leaving Changes asks")
	expect_eq(page.view, WorktreeView.View.CHANGES, "Changes stays while it asks")
	_unsaved.answer("ok")
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editXYW\n" and page.view == WorktreeView.View.HISTORY, 10_000),
			"Save saves, then shows History")
	page.show_view(WorktreeView.View.CHANGES)

	# Edit → Undo takes the save back; the edits stay, unsaved again.
	expect(await wait_until(func() -> bool: return _session.newest_undo() == "save", 5000), "the save is on Edit → Undo")
	expect_eq(Actions.get_action(&"edit.undo").menu_label, "Undo save", "Edit → Undo names it")
	Actions.run_action(&"edit.undo")
	expect(await wait_until(func() -> bool: return read_file(file) == "local editXY\n" and _unsaved.is_dirty(), 10_000),
			"Undo save restores the file; the edits are unsaved again")
	Actions.run_action(&"changes.save_file")
	expect(await wait_until(func() -> bool: return read_file(file) == "local editXYW\n" and not _unsaved.is_dirty(), 10_000),
			"Save file saves them again")

	# Changed on disk under the edits: the strip; Save asks first; Reload.
	await _type_at_end("V")
	write_file(file, "outside\n")
	expect(await wait_until(func() -> bool: return not panel.disk_bar_text().is_empty(), 10_000), "the strip shows")
	expect(panel.disk_bar_text().contains("Reload") and panel.disk_bar_text().contains("Overwrite"),
			"Reload and Overwrite: %s" % panel.disk_bar_text())
	Actions.run_action(&"changes.save_file")
	expect(_dialog_says("Changed on disk|Overwrite|"), "Save asks before overwriting: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(read_file(file), "outside\n", "Cancel writes nothing")
	panel.disk_action.emit("reload")
	expect(await wait_until(func() -> bool:
		return _session.draft_line_text(0) == "outside" and not _unsaved.is_dirty() and panel.disk_bar_text().is_empty(), 10_000),
			"Reload shows the file on disk: %s" % _session.draft_line_text(0))
	# Overwrite writes the edits over the file.
	await _type_at_end("U")
	write_file(file, "outside again\n")
	expect(await wait_until(func() -> bool: return not panel.disk_bar_text().is_empty(), 10_000), "the strip again")
	panel.disk_action.emit("overwrite")
	expect(await wait_until(func() -> bool: return read_file(file) == "outsideU\n" and panel.disk_bar_text().is_empty(), 10_000),
			"Overwrite saves the edits: %s" % read_file(file).strip_edges())

	# Another tab, closing the tab, quitting: each asks; Cancel stays.
	await _type_at_end("T")
	var other: RepoTab = main.open_repo(fixtures.path_join("repo-19"))
	expect(_dialog_says("|Save|Discard|app.txt"), "another tab asks")
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect(main.current_page() == page, "Cancel stays on the tab")
	expect(other != null and main.tab_count() == 2, "the other tab opened behind")
	Actions.run_action(&"tab.close_all")
	expect(_dialog_says("|Save|Discard|app.txt"), "Close all tabs asks for the tab with edits first")
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(main.tab_count(), 2, "Cancel stops the rest: both tabs stay open")
	main.close_tab(_index_of(main, other))
	expect_eq(main.tab_count(), 1, "a tab without edits closes without a question")
	main.close_tab(_index_of(main, page))
	expect(_dialog_says("|Save|Discard|app.txt"), "closing the tab asks")
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(main.tab_count(), 1, "Cancel keeps the tab open")
	main.request_quit()
	expect(_dialog_says("|Save|Discard|app.txt"), "quitting asks")
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(main.tab_count(), 1, "Cancel quits nothing")

	# Commit with the edited file ticked asks; Save and proceed commits it.
	_session.pick_files(PackedStringArray(["app.txt"]), true)
	expect(await wait_until(func() -> bool:
		return String(list.row(_session.change_index("app.txt")).get("pick", "")) == "all", 5000), "app.txt is ticked")
	_view.commit_box().set_message("Edit the app", "")
	expect(await wait_until(func() -> bool: return _view.commit_box().can_commit(), 5000), "Commit is on")
	var changes: int = _session.change_count()
	_view.commit()
	expect(_dialog_says("|Save and proceed|"), "Commit asks first")
	_unsaved.answer("ok")
	expect(await wait_until(func() -> bool: return _session.change_count() < changes and not _unsaved.is_dirty(), 15_000),
			"Save and proceed commits the saved file")
	expect_eq(read_file(file), "outsideUT\n", "the commit has the edits")

	_session.discard_draft()
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _index_of(main: Main, page: RepoTab) -> int:
	for i: int in main.tab_count():
		if main.page_at(i) == page:
			return i
	return -1


func _select(list: ChangeList, path: String) -> void:
	list.grab_focus()
	list.select_only(_session.change_index(path))


## Types `text` at the end of the file's first line.
func _type_at_end(text: String) -> void:
	var row: int = -1
	for r: int in _diff.row_count():
		if _diff.editable_line(r) == 0:
			row = r
	expect(row >= 0, "the first line shows")
	var before: String = _session.draft_line_text(0)
	_diff.scroll_to_row(row)
	_diff._last_click_msec = 0
	var side: int = _diff.edit_side()
	var at: Vector2 = Vector2(_diff._text_left(side) + 1.0, (row + 0.5) * _diff.row_height() - _diff.scroll_offset())
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		_diff._gui_input(event)
	press("End")
	type_text(text)
	expect(await wait_until(func() -> bool: return _session.draft_line_text(0) == before + text and _unsaved.is_dirty(), 5000),
			"typed %s: %s" % [text, _session.draft_line_text(0)])


func _dialog_text() -> String:
	var dialog: FormDialog = _unsaved.open_dialog()
	if dialog == null:
		return "(no question)"
	var alternative: String = dialog.alternative_button().text if dialog.alternative_button().visible else ""
	return "|".join([dialog.title, dialog.get_ok_button().text, alternative, dialog.question_text()])


func _dialog_says(text: String) -> bool:
	return _dialog_text().contains(text)
