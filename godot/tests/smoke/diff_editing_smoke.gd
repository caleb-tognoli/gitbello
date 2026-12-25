extends SmokeTest
## Typing in the Changes diff: a click puts a text caret on the file's
## lines, and the keys type, break and join lines (keeping the indent),
## delete words, indent and outdent, move, duplicate and delete lines, copy
## and paste whole lines, undo and redo, walk into a gap (which opens), jump
## to the next change and save; the caret blinks without the rows being drawn
## again, and Ctrl+K and Ctrl+/ toggle a comment; Escape gives the diff its own keys back (Enter picks lines); side
## by side, the right side is edited and the left is not.
## Uses fixture `repo-19`; GDScript only writes edit.txt and code.py, the app
## runs git.
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _clipboard: String = ""
var _diff: DiffView = null
var _session: RepoSession = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("diff_editing_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-19")
	var file: String = repo.path_join("edit.txt")
	write_file(file, _text({}))
	var clipboard_set: Callable = DiffEditing.clipboard_set
	var clipboard_get: Callable = DiffEditing.clipboard_get
	DiffEditing.clipboard_set = func(text: String) -> void: _clipboard = text
	DiffEditing.clipboard_get = func() -> String: return _clipboard

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	# app.txt and notes.txt come with the fixture.
	expect(await wait_until(func() -> bool: return _session.change_count() == 3), "edit.txt is a new change")
	_session.pick_all(false)
	_session.pick_files(PackedStringArray(["edit.txt"]), true)
	_session.commit("Add edit.txt", "", false)
	expect(await wait_until(func() -> bool: return _session.change_count() == 2), "edit.txt is committed")
	write_file(file, _text({4: "    line five", 29: "line thirty"}))
	expect(await wait_until(func() -> bool: return _session.change_count() == 3), "edit.txt changed")

	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()
	for i: int in list.row_count():
		if list.path_at(i) == "edit.txt":
			list.grab_focus()
			list.select_only(i)
	_diff = view.diff_view()
	expect(await wait_until(func() -> bool:
		return _diff.row_count() > 10 and bool(_session.draft_status().get("ready", false))),
			"the diff and its draft load")
	var editor: DiffEditing = _diff.editor
	expect(editor != null, "the Changes diff can be edited")

	# A click after the indent puts the caret there; typing goes in.
	_click(_row_of(4), 4)
	expect(_diff.is_editing(), "a click on the file's line edits it")
	expect_eq(editor.caret(), Vector2i(4, 4), "the caret is where the click was")
	expect(_diff.caret_shown(), "the caret is drawn")
	expect(await wait_until(_diff.caret_blinks, 2000), "and blinks")
	var drawn: Array[int] = [0]
	var count_draw: Callable = func() -> void: drawn[0] += 1
	_diff.draw.connect(count_draw)
	_diff._caret._blink()
	await get_tree().process_frame
	await get_tree().process_frame
	expect_eq(drawn[0], 0, "a blink draws no row again")
	_diff.draw.disconnect(count_draw)
	press("Ctrl+K")
	expect(not main.palette().visible and _line(4) == "    line five", "Ctrl+K changes nothing in plain text")
	type_text("my ")
	expect(await _shows(4, "    my line five"), "typing goes in at the caret: %s" % _line(4))
	expect(_diff.is_editing(), "still editing after the rows reload")
	expect_eq(editor.caret(), Vector2i(4, 7), "the caret follows the typing")
	expect(bool(_session.draft_status().get("dirty", false)), "the file has unsaved edits")

	press("Shift+F10")
	expect(view.context_menu().visible, "Shift+F10 opens the menu while typing")
	view.context_menu().hide()
	await get_tree().process_frame
	_diff.grab_focus()
	expect(_diff.is_editing() and editor.caret() == Vector2i(4, 7), "the caret stays: %s" % editor.caret())

	# End, Enter: a new line keeps the indent.
	press("End")
	press("Enter")
	type_text("added")
	expect(await _shows(5, "    added"), "Enter keeps the indent: %s" % _line(5))
	expect_eq(_lines(), 41, "a line was added")
	# Home goes to the indent, then to the start; Backspace joins the lines.
	press("Home")
	expect_eq(editor.caret(), Vector2i(5, 4), "Home goes to the indent")
	press("Home")
	expect_eq(editor.caret(), Vector2i(5, 0), "Home again goes to the start")
	press("Backspace")
	expect(await _shows(4, "    my line five    added"), "Backspace at the start joins: %s" % _line(4))
	expect_eq(_lines(), 40, "the lines were joined")
	# Ctrl+Z takes the join back, Ctrl+Y makes it again.
	press("Ctrl+Z")
	expect(await _shows(5, "    added"), "Ctrl+Z splits them again: %s" % _line(5))
	press("Ctrl+Y")
	expect(await _shows(4, "    my line five    added"), "Ctrl+Y joins them again")
	press("Ctrl+Z")
	expect(await _shows(5, "    added"), "and Ctrl+Z splits them")
	# Ctrl+Backspace deletes a word.
	_click(_row_of(5), 9)
	press("Ctrl+Backspace")
	expect(await _shows(5, "    "), "Ctrl+Backspace deletes the word: '%s'" % _line(5))
	press("Ctrl+Z")
	expect(await _shows(5, "    added"), "Ctrl+Z brings it back")

	# Tab indents the selected lines, Shift+Tab outdents them.
	_click(_row_of(5), 6)
	press("Shift+Up")
	expect(editor.has_range(), "Shift+Up selects")
	press("Tab")
	expect(await _shows(4, "        my line five") and await _shows(5, "        added"),
			"Tab indents both lines: '%s' '%s'" % [_line(4), _line(5)])
	expect(editor.has_range(), "the lines stay selected")
	press("Shift+Tab")
	expect(await _shows(4, "    my line five") and await _shows(5, "    added"), "Shift+Tab outdents them")
	press("Escape")
	expect(_diff.is_editing() and not editor.has_range(), "Escape drops the selection first")

	# Alt+Down moves the caret's line down, Alt+Up back.
	expect_eq(editor.caret().x, 4, "the caret is on the first line")
	press("Alt+Down")
	expect(await _shows(4, "    added") and await _shows(5, "    my line five"), "Alt+Down moves the line down")
	expect_eq(editor.caret().x, 5, "the caret moves with it")
	press("Alt+Up")
	expect(await _shows(4, "    my line five") and await _shows(5, "    added"), "Alt+Up moves it back")
	# Shift+Alt+Down copies the line below and goes onto the copy;
	# Ctrl+Shift+K deletes the caret's line and leaves the clipboard.
	press("Shift+Alt+Down")
	expect(await _shows(5, "    my line five") and await _shows(6, "    added"), "Shift+Alt+Down duplicates the line")
	expect_eq(editor.caret().x, 5, "the caret goes onto the copy")
	_clipboard = "kept"
	press("Ctrl+Shift+K")
	expect(await _shows(5, "    added"), "Ctrl+Shift+K deletes the line: %s" % _line(5))
	expect_eq(_clipboard, "kept", "and leaves the clipboard")
	press("Ctrl+Z")
	press("Ctrl+Z")
	expect(await _shows(4, "    my line five") and await _shows(5, "    added"), "two Ctrl+Z take both back")

	# Ctrl+C without a selection copies the line; Ctrl+V pastes it below.
	press("Ctrl+C")
	expect_eq(_clipboard, "    my line five\n", "Ctrl+C copies the whole line")
	press("Ctrl+V")
	expect(await _shows(5, "    my line five") and await _shows(6, "    added"), "Ctrl+V pastes it below the line")
	expect_eq(editor.caret().x, 5, "the caret goes onto the pasted line")
	press("Ctrl+Z")
	expect(await _shows(5, "    added"), "Ctrl+Z takes the paste back")
	# Ctrl+X without a selection cuts the line; Ctrl+Z brings it back.
	press("Ctrl+X")
	expect(await _shows(4, "    added"), "Ctrl+X cuts the line: %s" % _line(4))
	press("Ctrl+Z")
	expect(await _shows(4, "    my line five"), "Ctrl+Z brings the cut line back")
	# A double click selects a word; typing replaces it.
	_click(_row_of(5), 6)
	_click(_row_of(5), 6, -1, false)
	expect_eq(_session.draft_range_text(editor.anchor(), editor.caret()), "added", "a double click selects the word")
	type_text("more")
	expect(await _shows(5, "    more"), "typing replaces the word: %s" % _line(5))
	press("Ctrl+Z")
	expect(await _shows(5, "    added"), "one Ctrl+Z brings the word back")

	# Down from the hunk's last line opens the gap below it.
	var rows: int = _diff.row_count()
	var last: int = _last_line_before_gap()
	_click(_row_of(last), 0)
	press("Down")
	expect(await wait_until(func() -> bool: return _diff.row_count() > rows and _row_of(last + 1) >= 0, 5000),
			"walking down opens the gap: %d rows" % _diff.row_count())
	expect_eq(editor.caret(), Vector2i(last + 1, 0), "the caret is on the opened line")
	expect_eq(_diff.cursor, _row_of(last + 1), "the caret's row is the opened line's")
	# Ctrl+Down jumps to the next change (line 30 is 31 now: "added" stays).
	press("Ctrl+Down")
	expect_eq(editor.caret(), Vector2i(30, 0), "Ctrl+Down goes to the next change's line")
	expect_eq(_line(30), "line thirty", "the change's new line")

	# Ctrl+S saves the file.
	press("Ctrl+S")
	expect(await wait_until(func() -> bool:
		return read_file(file).contains("    my line five\n    added\n") \
				and not bool(_session.draft_status().get("dirty", true)), 10_000), "Ctrl+S saves the file")

	# Escape leaves the text: Enter picks the caret's line again.
	press("Escape")
	expect(not _diff.is_editing(), "Escape leaves the text")
	var row: int = _diff.cursor
	var pick: String = _diff.row_pick(row)
	press("Enter")
	expect(await wait_until(func() -> bool: return _diff.row_pick(row) != pick, 5000),
			"Enter picks lines again (%s → %s)" % [pick, _diff.row_pick(row)])
	expect_eq(_line(30), "line thirty", "Enter did not type")

	# Side by side: the right side is edited, the left is not.
	var panel: DiffPanel = view.diff_panel()
	panel.choose_mode("split")
	expect(await wait_until(func() -> bool: return _diff.side_by_side and _diff.row_count() > 0, 5000), "side by side")
	var split_row: int = _row_of(4)
	_click(split_row, 2, 0)
	expect(not _diff.is_editing(), "a click on the left side does not edit")
	_click(split_row, 4, 1)
	expect(_diff.is_editing(), "a click on the right side edits")
	type_text("Z")
	expect(await _shows(4, "    Zmy line five"), "typing on the right side: %s" % _line(4))
	press("Ctrl+Z")
	expect(await _shows(4, "    my line five"), "and Ctrl+Z")
	panel.choose_mode("unified")

	# Toggle comment, in a file whose language has them.
	_session.discard_draft()
	write_file(repo.path_join("code.py"), "def a():\n    b()\n")
	expect(await wait_until(func() -> bool: return _session.change_index("code.py") >= 0), "code.py is a new change")
	list.grab_focus()
	list.select_only(_session.change_index("code.py"))
	expect(not _diff.caret_blinks(), "no caret blinks without the focus")
	expect(await wait_until(func() -> bool:
		return String(_session.draft_status().get("path", "")) == "code.py" \
				and bool(_session.draft_status().get("ready", false)) and _row_of(1) >= 0), "code.py and its draft load")
	_click(_row_of(1), 5)
	press("Ctrl+K")
	expect(await _shows(1, "    # b()"), "Ctrl+K comments the line: %s" % _line(1))
	expect(not main.palette().visible, "the palette stays closed")
	expect_eq(editor.caret(), Vector2i(1, 7), "the caret stays on its text")
	press("Shift+Up")
	press("Ctrl+Slash")
	expect(await _shows(0, "# def a():") and await _shows(1, "#     # b()"),
			"Ctrl+/ comments the selected lines: '%s' '%s'" % [_line(0), _line(1)])
	expect(editor.has_range(), "they stay selected")
	Actions.run_action(&"diff.toggle_comment")
	expect(await _shows(0, "def a():") and await _shows(1, "    # b()"), "the action takes the comments off")

	DiffEditing.clipboard_set = clipboard_set
	DiffEditing.clipboard_get = clipboard_get
	_session.discard_draft()
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## edit.txt: "line 1" to "line 40", lines 4 to 6 indented, with `changed`
## lines (by 0-based index) replaced.
func _text(changed: Dictionary) -> String:
	var text: String = ""
	for i: int in 40:
		var line: String = ("    line %d" if i >= 3 and i <= 5 else "line %d") % (i + 1)
		text += String(changed.get(i, line)) + "\n"
	return text


func _line(line: int) -> String:
	return _session.draft_line_text(line)


func _lines() -> int:
	return int(_session.draft_status().get("lines", 0))


## The row showing line `line` of the file, or -1.
func _row_of(line: int) -> int:
	for row: int in _diff.row_count():
		if _diff.editable_line(row) == line:
			return row
	return -1


## Waits until line `line` of the file is `text` and its row shows it.
func _shows(line: int, text: String) -> bool:
	return await wait_until(func() -> bool:
		var row: int = _row_of(line)
		return _line(line) == text and row >= 0 and _diff.line_text(row) == text, 5000)


## The last line the first hunk shows (a gap follows it).
func _last_line_before_gap() -> int:
	var last: int = -1
	for row: int in range(1, _diff.row_count()):
		if not _diff.row_expanders(row).is_empty():
			return last
		if _diff.editable_line(row) >= 0:
			last = _diff.editable_line(row)
	return last


## A left click on column `column` of `row` (on `side`, the edited one by
## default); `fresh` keeps it from counting with the click before.
func _click(row: int, column: int, side: int = -1, fresh: bool = true) -> void:
	if side < 0:
		side = _diff.edit_side()
	_diff.scroll_to_row(row)
	if fresh:
		_diff._last_click_msec = 0
	var at: Vector2 = Vector2(_diff._text_left(side) + column * _diff._char_width + 1.0,
			(row + 0.5) * _diff.row_height() - _diff.scroll_offset())
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		_diff._gui_input(event)
