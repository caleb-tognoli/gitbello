extends SmokeTest
## Typing in Changes' All files cards (docs/DIFF_VIEW.md): a click takes the
## card's file and its dot shows on the card and the row; another card asks
## Save / Discard / Cancel first (Cancel back to the card typed in); the
## caret crosses into the next card that takes typing (skipping an image)
## both ways at its column; Save's Edit → Undo; Ctrl+S; ticking, leaving
## Changes and turning the mode off ask; F3 into another card asks; Find
## counts the unsaved text; Ctrl+H's replace row over the cards (Replace all
## asks about the unsaved typing, writes the files as one undo step; Replace
## edits the current match's card's draft); keys pressed while a card's draft is read
## land in order; a filter or a closed group that would hide the card asks
## once, as does a click closing its folder in a tree; a file reverted outside keeps its card (no box, a
## file-only menu) with the changed-on-disk strip, Overwrite making it a
## change again and Reload closing it; side by side. Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _session: RepoSession = null
var _view: ChangesView = null
var _stream: DiffStream = null
var _unsaved: UnsavedEdits = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("changes_stream_typing_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("changes-typing")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	expect(await wait_until(func() -> bool: return _session.is_ready() and _session.change_count() == 6), "the changes load")
	expect_eq(_session.set_global_folded([{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]), "",
			"a Lockfiles group")
	page.show_view(WorktreeView.View.CHANGES)
	_view = page.changes()
	_unsaved = _view.unsaved()
	var list: ChangeList = _view.list()
	if not Core.changes_all_files():
		Actions.run_action(&"changes.all_files")
	_stream = _view.changes_stream()
	expect(await wait_until(func() -> bool: return _stream.entry_count() == 6), "a card per file and the group's row")
	expect_eq(_paths(), PackedStringArray(["a.txt", "b.txt", "bb.png", "d.txt", "e.txt", "[Lockfiles]"]), "in the list's order")

	# A click takes the file; typing shows the dot on the card and the row.
	var b: DiffPanel = await _card("b.txt")
	await _click(b, 1, 0)
	expect_eq(String(_session.draft_status().get("slot", "")), _stream.slot_of(b), "the click takes b.txt's draft")
	await _type(b, 1, "X")
	expect(_unsaved.is_dirty(), "unsaved typing")
	expect(await wait_until(func() -> bool: return b.is_unsaved_shown()), "the dot on b.txt's card")
	expect(await wait_until(func() -> bool: return list.unsaved_path == "b.txt"), "and on its row")
	expect(Actions.is_enabled(&"changes.save_file"), "Save file is on")

	# A click in another card asks; Cancel goes back to b.txt.
	var d: DiffPanel = await _card("d.txt")
	await _click(d, 0, 0)
	if not await _asks("|Save|Discard|b.txt", "a click in d.txt asks"):
		return
	_unsaved.answer("cancel")
	expect(await wait_until(func() -> bool: return _stream.typing_in(_panel("b.txt"))), "Cancel: the caret back in b.txt")
	expect_eq(String(_session.draft_status().get("slot", "")), _stream.slot_of(_panel("b.txt")), "b.txt keeps the draft")

	# Down past b.txt's last line asks; Cancel stays; Save crosses into
	# d.txt (over the image) at the caret's column.
	b = await _card("b.txt")
	var last: int = int(_session.draft_status().get("lines", 0)) - 1
	b.view().editor.place(Vector2i(last, 2))
	b.view().grab_focus()
	press("Down")
	# The question comes once the caret's way past the image is known: at
	# once when its card is loaded, else when it is.
	if not await _asks("|Save|Discard|b.txt", "Down past the last line asks"):
		return
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect(_stream.typing_in(_panel("b.txt")) and _panel("b.txt").view().editor.caret().x == last, "Cancel stays on b.txt's last line")
	press("Down")
	if not await _asks("|Save|Discard|b.txt", "Down asks again"):
		return
	_unsaved.answer("ok")
	if not await _until(func() -> bool: return _stream.typing_in(_panel("d.txt")), "Save crosses into d.txt, past the image"):
		return
	expect_eq(read_file(repo.path_join("b.txt")), _small("b", 2, "X"), "b.txt saved")
	expect_eq(_panel("d.txt").view().editor.caret(), Vector2i(0, 2), "on d.txt's first line at the column")
	# Edit → Undo takes the save back.
	expect(await wait_until(func() -> bool: return _session.newest_undo() == "save"), "the save is on Edit → Undo")
	Actions.run_action(&"edit.undo")
	expect(await wait_until(func() -> bool: return read_file(repo.path_join("b.txt")) == _small("b", 2, ""), 10_000),
			"Undo save restores b.txt")
	# Up from d.txt's first line: back into b.txt (nothing unsaved: no question).
	d = await _card("d.txt")
	expect(await wait_until(func() -> bool:
		var status: Dictionary = _session.draft_status()
		return bool(status.get("ready", false)) and int(status.get("lines", 0)) > 0), "d.txt's draft read again")
	d.view().editor.place(Vector2i(0, 2))
	d.view().grab_focus()
	press("Up")
	expect(_unsaved.open_dialog() == null, "nothing to ask")
	if not await _until(func() -> bool: return _stream.typing_in(_panel("b.txt")), "Up crosses back into b.txt"):
		print("  draft: %s" % _session.draft_status())
		return
	expect(await wait_until(func() -> bool: return int(_session.draft_status().get("lines", 0)) > 0), "b.txt's draft read")
	expect_eq(_panel("b.txt").view().editor.caret().x, int(_session.draft_status().get("lines", 0)) - 1, "on its last line")

	# Ctrl+S saves the card's file.
	b = await _card("b.txt")
	await _type(b, 1, "Y")
	press("Ctrl+S")
	expect(await wait_until(func() -> bool:
		return read_file(repo.path_join("b.txt")) == _small("b", 2, "Y") and not _unsaved.is_dirty(), 10_000), "Ctrl+S saves")

	# Ticking, leaving Changes and turning the mode off ask first.
	await _type(b, 1, "Z")
	var pick: String = String(list.row(_session.change_index("b.txt")).get("pick", ""))
	list.toggle_rows(PackedInt32Array([_session.change_index("b.txt")]))
	expect(_dialog_says("|Save and proceed|"), "ticking asks: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(String(list.row(_session.change_index("b.txt")).get("pick", "")), pick, "Cancel ticks nothing")
	page.show_view(WorktreeView.View.HISTORY)
	expect(_dialog_says("|Save|Discard|b.txt"), "leaving Changes asks")
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(page.view, WorktreeView.View.CHANGES, "Cancel stays in Changes")
	Actions.run_action(&"changes.all_files")
	expect(_dialog_says("|Save|Discard|b.txt"), "turning All files off asks")
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect(Core.changes_all_files() and _view.changes_all_files(), "Cancel keeps All files")

	# Find counts the unsaved text; F3 into another card asks.
	b = _panel("b.txt")
	b.view().grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	var bar: StreamFind = _stream.find_bar()
	bar.field().set_text("needle")
	expect(await wait_until(func() -> bool: return bar.count_text().ends_with("/2")), "needles in a.txt and d.txt: %s" % bar.count_text())
	b = await _card("b.txt")
	await _type(b, 1, " needle")
	expect(await wait_until(func() -> bool: return bar.count_text().ends_with("/3")), "and the one typed in b.txt: %s" % bar.count_text())
	# Steps into b.txt itself ask nothing; the first into another card asks.
	var count: String = ""
	var current: int = -1
	for attempt: int in 3:
		await wait_until(func() -> bool: return not _stream.has_pending())
		count = bar.count_text()
		current = bar.current_file()
		Actions.run_action(&"diff.find_next")
		if _unsaved.open_dialog() != null:
			break
	expect(_dialog_says("|Save|Discard|b.txt"), "F3 into another card asks: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect(bar.count_text() == count and bar.current_file() == current, "Cancel leaves Find where it was")
	# Ctrl+H: the replace row; Replace all asks about the typing first.
	Actions.run_action(&"diff.replace")
	expect(bar.is_replacing(), "Ctrl+H shows the replace row over the cards")
	bar.replace_field().set_text("pin")
	bar.replace_all()
	expect(_dialog_says("|Save|Discard|b.txt"), "Replace all asks about b.txt's typing: %s" % _dialog_text())
	_unsaved.answer("discard")
	var read: Callable = func(path: String) -> String: return FileAccess.get_file_as_string(repo.path_join(path))
	expect(await wait_until(func() -> bool: return String(read.call("d.txt")).contains("pin"), 10_000),
			"Replace all writes d.txt")
	expect(String(read.call("a.txt")).contains("a line 10 pin"), "and a.txt")
	expect(await wait_until(func() -> bool: return _session.newest_undo() == "search_replace"),
			"one Edit → Undo step: %s" % _session.newest_undo())
	_session.undo_search_replace()
	expect(await wait_until(func() -> bool: return String(read.call("d.txt")).contains("needle"), 10_000),
			"its Undo puts the needles back")
	# Replace: through the current match's card's draft.
	expect(await wait_until(func() -> bool: return bar.count_text().ends_with("/2") and not _stream.has_pending()),
			"the needles counted again: %s" % bar.count_text())
	Actions.run_action(&"diff.find_next")
	expect(await wait_until(func() -> bool: return bar.current_file() >= 0 and not _stream.has_pending()), "on a match")
	bar.replace_one()
	expect(await wait_until(func() -> bool: return _unsaved.is_dirty()), "Replace edits the card's draft")
	bar.close()
	_session.discard_draft()
	expect(await wait_until(func() -> bool: return not _unsaved.is_dirty()), "the typing dropped")

	# A filter hiding the card asks once; Cancel puts the field back.
	d = await _card("d.txt")
	await _click(d, 0, 0)
	await _type(d, 0, "W")
	var field: FilterField = _view.filter_field()
	field.set_text(".t")
	expect(_unsaved.open_dialog() == null, "a filter keeping d.txt asks nothing")
	field.set_text("a.t")
	var question: FormDialog = _unsaved.open_dialog()
	expect(question != null and _dialog_says("|Save|Discard|d.txt"), "a filter hiding d.txt asks: %s" % _dialog_text())
	field.set_text("a.tx")
	expect(_unsaved.open_dialog() == question, "the next keystroke asks nothing more")
	expect(_session.change_index("d.txt") >= 0, "d.txt still listed meanwhile")
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect_eq(field.text(), ".t", "Cancel puts the filter back")
	expect(field.text_box().has_focus() and field.text_box().caret_column == 2, "focused, the caret at the end")
	expect(_unsaved.is_dirty() and _session.change_index("d.txt") >= 0, "the typing and d.txt stay")
	field.set_text("a.t")
	_unsaved.answer("discard")
	expect(await wait_until(func() -> bool: return _session.change_index("d.txt") < 0 and not _unsaved.is_dirty()),
			"Discard applies the filter")
	field.set_text("")
	expect(await wait_until(func() -> bool: return _session.change_index("d.txt") >= 0), "filter cleared")

	# Closing the Folded files group of the card typed in asks.
	list.set_group_open(list.group_row("Lockfiles"), true)
	expect(await wait_until(func() -> bool: return _paths().has("y.lock")), "the open group's card")
	var lock: DiffPanel = await _card("y.lock")
	await _click(lock, 0, 0)
	await _type(lock, 0, "V")
	list.set_group_open(list.group_row("Lockfiles"), false)
	expect(_dialog_says("|Save|Discard|y.lock"), "closing its group asks: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect(bool(list.row(list.group_row("Lockfiles")).get("open", false)), "Cancel keeps the group open")
	list.set_group_open(list.group_row("Lockfiles"), false)
	_unsaved.answer("discard")
	expect(await wait_until(func() -> bool: return not _paths().has("y.lock")), "Discard closes it")

	# A file reverted outside keeps its card while it has unsaved typing.
	b = await _card("b.txt")
	await _click(b, 0, 0)
	await _type(b, 0, "Q")
	list.select_only(_session.change_index("a.txt"))
	write_file(repo.path_join("b.txt"), _small("b", -1, ""))
	expect(await wait_until(func() -> bool: return _session.change_index("b.txt") < 0, 10_000), "b.txt is no longer a change")
	expect(_paths().has("b.txt"), "its card stays")
	var entry: Dictionary = _stream.entry(_stream.entry_of_file(_stream.file_of_path("b.txt")))
	expect(bool(entry.get("orphan", false)), "as a card without a row")
	b = await _card("b.txt")
	expect(not b.card_check().visible, "without its box")
	expect(await wait_until(func() -> bool: return not b.disk_bar_text().is_empty(), 10_000), "the changed-on-disk strip")
	b.header_menu_requested.emit(Vector2(20, 20))
	var ids: Array = _view.context_menu().action_ids()
	expect(&"diff.copy_path" in ids and not &"changes.discard" in ids, "a file-only menu: %s" % [ids])
	expect_eq(list.path_at(list.cursor), "a.txt", "the list's selection unchanged")
	_view.context_menu().hide()
	_stream.disk_action.emit(b, "overwrite")
	expect(await wait_until(func() -> bool:
		return read_file(repo.path_join("b.txt")).begins_with("b line 0Q\n") and _session.change_index("b.txt") >= 0, 10_000),
			"Overwrite saves: a change again (%s, row %d)" % [read_file(repo.path_join("b.txt")).c_escape(),
					_session.change_index("b.txt")])
	expect(await wait_until(func() -> bool:
		return not bool(_stream.entry(_stream.entry_of_file(_stream.file_of_path("b.txt"))).get("orphan", false))), "a normal card")
	await _type(await _card("b.txt"), 0, "R")
	write_file(repo.path_join("b.txt"), _small("b", -1, ""))
	expect(await wait_until(func() -> bool: return _session.change_index("b.txt") < 0, 10_000), "reverted again")
	b = await _card("b.txt")
	expect(await wait_until(func() -> bool: return not b.disk_bar_text().is_empty(), 10_000), "the strip again")
	_stream.disk_action.emit(b, "reload")
	expect(await wait_until(func() -> bool: return not _paths().has("b.txt") and not _unsaved.is_dirty(), 10_000),
			"Reload drops the typing and the card")

	# Side by side: d.txt typed on its right side, then down into the new
	# e.txt (unified only).
	d = await _card("d.txt")
	d.choose_mode("split")
	expect(await wait_until(func() -> bool: return _panel("d.txt") != null and _panel("d.txt").view().side_by_side), "side by side")
	# Keys pressed at once after the click wait for the draft it starts.
	d = await _card("d.txt")
	var row: int = _row_of(d.view(), 0)
	d.view().grab_focus()
	d.view().set_text_selection(Vector2i(row, 0), Vector2i(row, 0), false)
	d.view().editor.pointer_selected()
	press("End")
	type_text("ST")
	expect(await wait_until(func() -> bool: return _session.draft_line_text(0) == "d line 0ST"),
			"keys typed while the card's draft is read land in order: %s" % _session.draft_line_text(0))
	press("Ctrl+S")
	expect(await wait_until(func() -> bool: return not _unsaved.is_dirty(), 10_000), "saved")
	last = int(_session.draft_status().get("lines", 0)) - 1
	d.view().editor.place(Vector2i(last, 1))
	d.view().grab_focus()
	press("Down")
	expect(await wait_until(func() -> bool: return _stream.typing_in(_panel("e.txt")), 10_000), "Down into e.txt")
	expect(not _panel("e.txt").view().side_by_side, "unified there")
	await _type(_panel("e.txt"), 0, "!")
	_session.discard_draft()
	(await _card("d.txt")).choose_mode("unified")

	# In a tree, a click that closes the folder of the card typed in asks.
	DirAccess.make_dir_recursive_absolute(repo.path_join("sub"))
	write_file(repo.path_join("sub/z.txt"), "z\n")
	Core.set_list_tree("changes", true)
	_session.refresh()
	expect(await wait_until(func() -> bool: return list.folder_row("files", "sub") >= 0 and _paths().has("sub/z.txt")),
			"the new folder's row and card: %s" % _paths())
	await _type(await _card("sub/z.txt"), 0, "Z")
	var folder: int = list.folder_row("files", "sub")
	_click_row(list, folder)
	expect(_dialog_says("|Save|Discard|z.txt"), "a click on its folder asks: %s" % _dialog_text())
	_unsaved.answer("cancel")
	await get_tree().process_frame
	expect(bool(list.row(folder).get("open", false)) and _unsaved.is_dirty(), "Cancel keeps it open")
	_click_row(list, folder)
	_unsaved.answer("discard")
	expect(await wait_until(func() -> bool: return not bool(list.row(folder).get("open", true))), "Discard closes it")
	Core.set_list_tree("changes", false)

	# Off again, and the group gone: the tests after this one start in One
	# file without folded files.
	Actions.run_action(&"changes.all_files")
	expect(not Core.changes_all_files(), "All files off, saved")
	expect_eq(_session.set_global_folded([] as Array[Dictionary]), "", "the Lockfiles group goes")
	main.queue_free()
	await get_tree().process_frame


## A left click on row `index` of `list`, past its name.
static func _click_row(list: ChangeList, index: int) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = true
	event.position = Vector2(list.content_width() - 20.0, list.row_top(index) - list.scroll_offset() + 4.0)
	list._gui_input(event)


## Waits up to 10 s for `condition`, recording `message` when it stays
## false; returns whether it came true (a step the rest builds on stops the
## walk instead of failing on in a state no later check makes sense in).
func _until(condition: Callable, message: String) -> bool:
	var ok: bool = await wait_until(condition, 10_000)
	expect(ok, message)
	return ok


## Waits for the Save / Discard question whose buttons and text hold `text`.
func _asks(text: String, message: String) -> bool:
	var ok: bool = await wait_until(func() -> bool: return _dialog_says(text), 10_000)
	expect(ok, "%s: %s" % [message, _dialog_text()])
	return ok


## File `path`'s card on screen, scrolled to.
func _card(path: String) -> DiffPanel:
	var file: int = _stream.file_of_path(path)
	# Opens a collapsed card (a Folded files group's) and scrolls to it.
	_stream.when_card_ready(file, func() -> void: pass)
	_stream.scroll_to_file(file)
	expect(await wait_until(func() -> bool:
		var panel: DiffPanel = _stream.panel_of_file(file)
		return panel != null and String(_stream.entry(_stream.entry_of_file(file)).get("state", "")) == "ready"),
			"%s's card loads: %s, panel %s" % [path, _stream.entry(_stream.entry_of_file(file)), _stream.panel_of_file(file)])
	return _stream.panel_of_file(file)


func _panel(path: String) -> DiffPanel:
	return _stream.panel_of_file(_stream.file_of_path(path))


## A click on the file's `line` at `column` in `panel`'s card.
func _click(panel: DiffPanel, line: int, column: int) -> void:
	var view: DiffView = panel.view()
	var row: int = _row_of(view, line)
	expect(row >= 0, "line %d shows" % line)
	view.grab_focus()
	view.set_text_selection(Vector2i(row, column), Vector2i(row, column), false)
	view.editor.pointer_selected()
	await get_tree().process_frame


## Types `text` at the end of the file's `line` in `panel`'s card.
func _type(panel: DiffPanel, line: int, text: String) -> void:
	var view: DiffView = panel.view()
	if not _stream.typing_in(panel):
		await _click(panel, line, 0)
	expect(await wait_until(func() -> bool: return bool(_session.draft_status().get("ready", false))), "the draft is read")
	var before: String = _session.draft_line_text(line)
	view.editor.place(Vector2i(line, 0))
	view.grab_focus()
	press("End")
	type_text(text)
	expect(await wait_until(func() -> bool: return _session.draft_line_text(line) == before + text, 5000),
			"typed %s: %s" % [text, _session.draft_line_text(line)])


static func _row_of(view: DiffView, line: int) -> int:
	for row: int in view.row_count():
		if view.editable_line(row) == line:
			return row
	return -1


func _paths() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in _stream.entry_count():
		var data: Dictionary = _stream.entry(index)
		out.append(String(data.get("path", "")) if String(data.get("kind", "")) == "file" else "[%s]" % data.get("name", ""))
	return out


func _dialog_text() -> String:
	var dialog: FormDialog = _unsaved.open_dialog()
	if dialog == null:
		return "(no question)"
	var alternative: String = dialog.alternative_button().text if dialog.alternative_button().visible else ""
	return "|".join([dialog.title, dialog.get_ok_button().text, alternative, dialog.question_text()])


func _dialog_says(text: String) -> bool:
	return _dialog_text().contains(text)


## a.txt long with a needle, b.txt and d.txt short (every line shows; d.txt
## with a needle), bb.png between them, e.txt new, y.lock in Lockfiles.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	var long: PackedStringArray = PackedStringArray()
	for line: int in 60:
		long.append("a line %d" % line)
	write_file(repo.path_join("a.txt"), "\n".join(long) + "\n")
	write_file(repo.path_join("b.txt"), _small("b", -1, ""))
	write_file(repo.path_join("d.txt"), _small("d", -1, ""))
	write_file(repo.path_join("y.lock"), "lock 1\n")
	_png(repo.path_join("bb.png"), Color.RED)
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	long[10] += " needle"
	write_file(repo.path_join("a.txt"), "\n".join(long) + "\n")
	write_file(repo.path_join("b.txt"), _small("b", 2, ""))
	write_file(repo.path_join("d.txt"), _small("d", 2, " needle"))
	write_file(repo.path_join("e.txt"), "e one\ne two\n")
	write_file(repo.path_join("y.lock"), "lock 2\n")
	_png(repo.path_join("bb.png"), Color.GREEN)


## Six lines of `base`, line `edited` (none when -1) edited; `typed` added to
## line 1 (b.txt's typing) or, when -1, to line 0.
static func _small(base: String, edited: int, typed: String) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in 6:
		var text: String = "%s line %d" % [base, line]
		if line == edited:
			text += " edited"
		out.append(text)
	if not typed.is_empty():
		out[1 if edited >= 0 else 0] += typed
	return "\n".join(out) + "\n"


static func _png(path: String, color: Color) -> void:
	var image: Image = Image.create_empty(40, 30, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png(path)


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
