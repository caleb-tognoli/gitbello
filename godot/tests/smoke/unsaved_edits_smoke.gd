extends SmokeTest
## Unsaved edits typed in the Changes diff: the dot on the diff's header, the
## file's row and the repository tab, Save file (Ctrl+S) and Save all
## (Ctrl+Shift+S), "Save and proceed / Cancel" before ticking lines and Commit,
## Settings' Save edits without asking, Discard taking the typing along and
## Undo bringing it back, no question before another file, group, view or
## tab, Edit → Undo of a save, and a file changed on disk (the strip's Reload
## and Overwrite, Save asking first, Save all's toast about what it left).
## `unsaved_gate_smoke` has the question before closing and git operations.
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
	var notes: String = repo.path_join("notes.txt")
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
	for id: StringName in [&"changes.save_file", &"changes.save_all"]:
		expect(not Actions.is_enabled(id), "%s: nothing to save yet" % id)
		expect_eq(Actions.disabled_reason(id), "No unsaved edits", "and why")

	# Typing: the dot on the header and the row, and Save file turns on.
	await _type_at_end("X")
	expect(_unsaved.has_any(), "the file has unsaved edits")
	expect(await wait_until(func() -> bool: return panel.is_unsaved_shown(), 5000), "the header shows the dot")
	expect(await wait_until(func() -> bool: return list.unsaved_paths() == PackedStringArray(["app.txt"]), 5000), "the row shows the dot")
	expect(Actions.is_enabled(&"changes.save_file") and Actions.is_enabled(&"changes.save_all"), "Save file and Save all are on")
	expect(await wait_until(func() -> bool: return main.tab_bar().marker_at(0) == StatusMarker.UNSAVED, 5000), "the tab's dot")

	# Ticking the file asks nothing; one of its lines asks first, and Cancel
	# leaves it as it was.
	var pick: String = _pick(list)
	list.toggle_rows(PackedInt32Array([_session.change_index("app.txt")]))
	expect(_unsaved.open_dialog() == null, "ticking the file asks nothing")
	expect(await wait_until(func() -> bool: return _pick(list) != pick, 5000), "it is ticked")
	expect(_unsaved.is_unsaved("app.txt"), "and still unsaved")
	list.toggle_rows(PackedInt32Array([_session.change_index("app.txt")]))
	expect(await wait_until(func() -> bool: return _pick(list) == pick, 5000), "ticked back")
	_tick_line()
	expect(_dialog_says("|Save and proceed|"), "ticking a line asks first: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(_pick(list), pick, "Cancel ticks nothing")
	expect_eq(read_file(file), "local edit\n", "Cancel saves nothing")
	_tick_line()
	_unsaved.answer("ok")
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editX\n" and not _unsaved.has_any() and _pick(list) != pick, 10_000),
			"Save and proceed saves and ticks (%s, %s)" % [read_file(file).strip_edges(), _pick(list)])
	expect(not panel.is_unsaved_shown() and list.unsaved_paths().is_empty(), "the dots go once saved")

	# Save edits without asking: ticking a line saves without a question.
	Core.set_settings({"save_without_asking": true})
	await _type_at_end("Y")
	pick = _pick(list)
	_tick_line()
	expect(_unsaved.open_dialog() == null, "no question with Save edits without asking")
	expect(await wait_until(func() -> bool: return read_file(file) == "local editXY\n" and _pick(list) != pick, 10_000),
			"it saves, then ticks: %s" % read_file(file).strip_edges())
	Core.set_settings({"save_without_asking": false})
	_session.pick_files(PackedStringArray(["app.txt"]), true)

	# Discard takes the typing along, says so, and Undo brings both back.
	await _type_at_end("Z")
	list.select_only(_session.change_index("app.txt"))
	list.grab_focus()
	press("Delete")
	expect(_unsaved.open_dialog() == null and _view.discard_form().visible, "Discard asks its own question alone")
	expect(_view.discard_form().item_facts("file").has("Unsaved"), "which says Unsaved: %s"
			% [_view.discard_form().item_facts("file")])
	_view.discard_form().submit()
	expect(await wait_until(func() -> bool:
		return read_file(file) == "v2\n" and not _unsaved.has_any() and _session.can_undo_discard(), 10_000), "both are gone")
	_view.undo_discard()
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editXY\n" and _unsaved.is_unsaved("app.txt"), 10_000), "Undo brings both back")
	# A line edited since stays; Restore anyway writes the old one, and the
	# typing comes with it.
	expect(await wait_until(func() -> bool:
		var at: int = _session.change_index("app.txt")
		return at >= 0 and not bool(_session.change_rows(at, 1)[0].get("unsaved_only", true))), "git lists app.txt again")
	_session.discard_paths(PackedStringArray(["app.txt"]))
	expect(await wait_until(func() -> bool:
		return read_file(file) == "v2\n" and not _unsaved.has_any() and _session.can_undo_discard(), 10_000), "discarded again")
	write_file(file, "mine\n")
	_view.undo_discard()
	var toasts: Toasts = main.toasts()
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Not undone in 1 file"), 10_000),
			"a toast names the file left: %s" % [toasts.toast_texts()])
	expect_eq(read_file(file), "mine\n", "the later edit stays")
	expect(toasts.press_fix("Restore anyway"), "it offers Restore anyway")
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editXY\n" and _unsaved.is_unsaved("app.txt"), 10_000), "which brings both back")
	expect(_session.can_undo_discard(), "and can be undone")

	# Another file, a Folded files group and another view ask nothing.
	expect(await wait_until(func() -> bool: return _session.change_index("app.txt") >= 0), "app.txt is listed again")
	_select(list, "notes.txt")
	expect(await wait_until(func() -> bool: return String(_session.diff_info().get("path", "")) == "notes.txt", 5000),
			"another file shows")
	expect(not panel.is_unsaved_shown(), "without a dot of its own")
	expect(not Actions.is_enabled(&"changes.save_file") and Actions.is_enabled(&"changes.save_all"),
			"Save file waits, Save all does not")
	var groups: Array[Dictionary] = [{"name": "Notes", "patterns": PackedStringArray(["notes.txt"]), "on": true}]
	_session.set_global_folded(groups)
	expect(await wait_until(func() -> bool: return list.group_row("Notes") >= 0), "notes.txt folds")
	list.select_only(list.group_row("Notes"))
	expect(await wait_until(func() -> bool: return panel.shows_files(), 5000), "the group's files show")
	_session.set_global_folded([] as Array[Dictionary])
	expect(await wait_until(func() -> bool: return _session.change_index("notes.txt") >= 0), "notes.txt unfolds")
	page.show_view(WorktreeView.View.HISTORY)
	expect_eq(page.view, WorktreeView.View.HISTORY, "History shows")
	page.show_view(WorktreeView.View.CHANGES)
	var other: RepoTab = main.open_repo(fixtures.path_join("repo-19"))
	expect(main.current_page() == other, "another tab shows")
	expect(_unsaved.open_dialog() == null and _unsaved.is_unsaved("app.txt"), "none of them asked; the typing stays")
	expect_eq(main.tab_bar().marker_at(0), StatusMarker.UNSAVED, "the dot tells from the other tab")
	main.close_tab(_index_of(main, other))
	expect_eq(main.tab_count(), 1, "a tab without edits closes without a question")

	# Two files at once: Save all, one step of Edit → Undo.
	_select(list, "notes.txt")
	expect(await wait_until(func() -> bool:
		return bool(_session.draft_status_in("changes").get("ready", false)) \
				and String(_session.draft_status_in("changes").get("path", "")) == "notes.txt", 5000), "notes.txt's draft loads")
	await _type_at_end("N")
	expect(await wait_until(func() -> bool:
		return list.unsaved_paths() == PackedStringArray(["app.txt", "notes.txt"])), "a dot on both rows: %s" % list.unsaved_paths())
	press("Ctrl+Shift+S")
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editXYZ\n" and read_file(notes) == "untrackedN\n" and not _unsaved.has_any(), 10_000),
			"Save all saves both")
	expect(main.toasts().toast_texts().is_empty(), "without a toast: %s" % [main.toasts().toast_texts()])
	expect(await wait_until(func() -> bool: return _session.newest_undo() == "save", 5000), "the save is on Edit → Undo")
	Actions.run_action(&"edit.undo")
	expect(await wait_until(func() -> bool:
		return read_file(file) == "local editXY\n" and read_file(notes) == "untracked\n" and _unsaved.paths().size() == 2, 10_000),
			"one Undo takes both back, unsaved again")

	# One of them changed on disk: Save all saves the other and says so.
	write_file(notes, "outside\n")
	expect(await wait_until(func() -> bool: return not panel.disk_bar_text().is_empty(), 10_000), "the strip shows")
	Actions.run_action(&"changes.save_all")
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts().has("Saved 1 file, 1 left"), 10_000),
			"a toast: %s" % [main.toasts().toast_texts()])
	expect("|".join(main.toasts().toast_messages()).contains("notes.txt: changed on disk"), "naming it: %s"
			% [main.toasts().toast_messages()])
	expect_eq(read_file(file), "local editXYZ\n", "app.txt is saved")
	expect(main.toasts().press_fix("Overwrite…"), "it offers Overwrite…")
	expect(_dialog_says("Changed on disk|Overwrite|"), "which asks: %s" % _dialog_text())
	_unsaved.answer("ok")
	expect(await wait_until(func() -> bool: return read_file(notes) == "untrackedN\n" and not _unsaved.has_any(), 10_000),
			"and writes it: %s" % read_file(notes).c_escape())
	main.toasts().close_all()
	_select(list, "app.txt")
	expect(await wait_until(func() -> bool:
		return bool(_session.draft_status_in("changes").get("ready", false)) \
				and String(_session.draft_status_in("changes").get("path", "")) == "app.txt", 5000), "back on app.txt")
	await _type_at_end("W")
	Actions.run_action(&"changes.save_file")
	expect(await wait_until(func() -> bool: return read_file(file) == "local editXYZW\n" and not _unsaved.has_any(), 10_000),
			"Save file saves it")

	# Edit → Undo takes the save back; the edits stay, unsaved again.
	expect(await wait_until(func() -> bool: return _session.newest_undo() == "save", 5000), "the save is on Edit → Undo")
	expect_eq(Actions.get_action(&"edit.undo").menu_label, "Undo save", "Edit → Undo names it")
	Actions.run_action(&"edit.undo")
	expect(await wait_until(func() -> bool: return read_file(file) == "local editXYZ\n" and _unsaved.has_any(), 10_000),
			"Undo save restores the file; the edits are unsaved again")
	Actions.run_action(&"changes.save_file")
	expect(await wait_until(func() -> bool: return read_file(file) == "local editXYZW\n" and not _unsaved.has_any(), 10_000),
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
		return _session.draft_line_text(0) == "outside" and not _unsaved.has_any() and panel.disk_bar_text().is_empty(), 10_000),
			"Reload shows the file on disk: %s" % _session.draft_line_text(0))
	# Overwrite writes the edits over the file.
	await _type_at_end("U")
	write_file(file, "outside again\n")
	expect(await wait_until(func() -> bool: return not panel.disk_bar_text().is_empty(), 10_000), "the strip again")
	panel.disk_action.emit("overwrite")
	expect(await wait_until(func() -> bool: return read_file(file) == "outsideU\n" and panel.disk_bar_text().is_empty(), 10_000),
			"Overwrite saves the edits: %s" % read_file(file).strip_edges())

	await _type_at_end("T")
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
	expect(await wait_until(func() -> bool: return _session.change_count() < changes and not _unsaved.has_any(), 15_000),
			"Save and proceed commits the saved file")
	expect_eq(read_file(file), "outsideUT\n", "the commit has the edits")

	_session.discard_drafts(_unsaved.paths())
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _index_of(main: Main, page: RepoTab) -> int:
	for i: int in main.tab_count():
		if main.page_at(i) == page:
			return i
	return -1


## How much of app.txt is ticked (`all`, `some` or `none`).
func _pick(list: ChangeList) -> String:
	return String(list.row(_session.change_index("app.txt")).get("pick", ""))


## Ticks or unticks the diff's first line that can be.
func _tick_line() -> void:
	for row: int in _diff.row_count():
		if _diff.editable_line(row) == 0:
			_diff.select_only(row)
			_view.toggle_diff_lines()
			return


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
	expect(await wait_until(func() -> bool: return _session.draft_line_text(0) == before + text, 5000),
			"typed %s: %s" % [text, _session.draft_line_text(0)])


func _dialog_text() -> String:
	var dialog: FormDialog = _unsaved.open_dialog()
	if dialog == null:
		return "(no question)"
	var alternative: String = dialog.alternative_button().text if dialog.alternative_button().visible else ""
	return "|".join([dialog.title, dialog.get_ok_button().text, alternative, dialog.question_text()])


func _dialog_says(text: String) -> bool:
	return _dialog_text().contains(text)
