extends SmokeTest
## Typing in the conflict resolver: lines outside the blocks take the caret
## and keys, a block's own lines (ours, theirs, its header) do not and the
## arrows step over them, a block choice asks to save unsaved edits first,
## and the lines a choice wrote are ordinary lines afterwards; the find bar
## opens in the resolver, its count follows a choice, and it can replace.
## Builds its own repository (a merge stopped on two conflict blocks) in the
## fixtures folder. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _diff: DiffView = null
var _session: RepoSession = null
var _unsaved: UnsavedEdits = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("resolver_edits_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("resolver-edits")
	_build_repo(repo)
	var file: String = repo.path_join("f.txt")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	expect(await wait_until(func() -> bool: return _session.change_count() == 1), "the conflicted file is listed")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	_unsaved = view.unsaved()
	_diff = view.diff_view()
	var panel: DiffPanel = view.diff_panel()
	var list: ChangeList = view.list()
	_session.select_change("f.txt", false)
	expect(await wait_until(func() -> bool:
		return view.has_conflict_blocks() and bool(_session.draft_status().get("ready", false))),
			"the resolver shows f.txt and its draft loads")
	expect_eq(_diff.block_count, 2, "two blocks")
	# Rows read one line each (another test may leave Side by side on).
	panel.choose_mode("unified")
	expect(await wait_until(func() -> bool: return not _diff.side_by_side, 5000), "unified")
	expect(await wait_until(func() -> bool: return _row_of("l9") >= 0 and _row_of("theirs 15") >= 0, 5000), "the rows show")

	# Only the lines outside blocks are editable.
	expect(_diff.editable_line(_row_of("ours 2")) < 0, "ours stays read-only")
	expect(_diff.editable_line(_row_of("theirs 2")) < 0, "theirs stays read-only")
	expect(_diff.editable_line(_diff.find_block_header(-1, true, 0)) < 0, "a block's header stays read-only")
	expect_eq(_session.draft_line_text(_diff.editable_line(_row_of("l9"))), "l9", "a line between the blocks is the file's line")

	# Typing between the blocks: the dot shows, the blocks stay.
	await _type_at_end("l9", "X")
	expect(await wait_until(func() -> bool: return panel.is_unsaved_shown(), 5000), "the header shows the dot")
	expect(await wait_until(func() -> bool: return list.unsaved_paths() == PackedStringArray(["f.txt"]), 5000), "the row shows the dot")
	expect_eq(_diff.block_count, 2, "both blocks are still there")
	expect(await wait_until(func() -> bool: return _row_of("l9X") >= 0, 5000), "the resolver shows the edit")
	expect(read_file(file).contains("\nl9\n"), "nothing is saved yet")

	# Down from the line above a block steps over it.
	var above: int = _diff.editable_line(_diff.find_block_header(-1, true, 1) - 1)
	await _click_line(above)
	press("Down")
	var below: int = _diff.editable_line(_next_line_row(_diff.find_block_header(-1, true, 1)))
	expect(below > above + 1, "a line follows the block")
	expect_eq(_diff.editor.caret().x, below, "Down skips the block's lines")
	press("Up")
	expect_eq(_diff.editor.caret().x, above, "Up skips them too")
	# Backspace at the start of the line after a block would join it to the
	# block's marker: nothing happens.
	await _click_line(below)
	press("Home")
	press("Home")
	var text: String = _session.draft_line_text(below)
	press("BackSpace")
	await get_tree().process_frame
	expect_eq(_session.draft_line_text(below), text, "Backspace does not join a line to a block")
	expect_eq(_diff.block_count, 2, "the block keeps its markers")

	# The find bar opens in the resolver over both blocks' sides.
	var find: DiffFind = _diff.find
	find.open()
	expect(find.is_open(), "the find bar opens in the resolver")
	expect(find.can_replace(), "and can replace through the draft")
	find.field().set_text("ours")
	expect(await wait_until(func() -> bool: return find.match_count() == 2), "ours of both blocks: %d" % find.match_count())

	# A choice asks to save first; Save and proceed saves, then resolves.
	view.resolve_block(0, "theirs")
	expect(_unsaved.open_dialog() != null and _unsaved.open_dialog().get_ok_button().text == "Save and proceed",
			"the choice asks to save first")
	_unsaved.answer("ok")
	expect(await wait_until(func() -> bool:
		var saved: String = read_file(file)
		return saved.contains("\nl9X\n") and saved.contains("\ntheirs 2\n") and not saved.contains("ours 2"), 10_000),
			"saved, then theirs taken: %s" % read_file(file).c_escape())
	expect(await wait_until(func() -> bool: return _diff.block_count == 1, 10_000), "one block is left")
	expect(not _unsaved.has_any() and not panel.is_unsaved_shown(), "no unsaved edits")
	expect(await wait_until(func() -> bool: return find.match_count() == 1), "the count follows the choice: %d" % find.match_count())
	find.close()

	# The chosen line is an ordinary line now.
	expect(await wait_until(func() -> bool: return _diff.editable_line(_row_of("theirs 2")) == 2, 5000),
			"the chosen line is editable")
	await _type_at_end("theirs 2", "!")
	Actions.run_action(&"changes.save_file")
	expect(await wait_until(func() -> bool:
		return read_file(file).contains("\ntheirs 2!\n") and not _unsaved.has_any(), 10_000), "Save file saves it")
	expect(read_file(file).contains("<<<<<<<"), "the other block stays")
	expect_eq(_diff.block_count, 1, "the resolver reads it again: one block")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	var id: PackedStringArray = PackedStringArray(["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"])
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("f.txt"), _numbered({}))
	_git(repo, ["add", "."])
	_git(repo, id + PackedStringArray(["commit", "-q", "-m", "base"]))
	_git(repo, ["branch", "other"])
	write_file(repo.path_join("f.txt"), _numbered({2: "ours 2", 15: "ours 15"}))
	_git(repo, id + PackedStringArray(["commit", "-q", "-am", "ours"]))
	_git(repo, ["checkout", "-q", "other"])
	write_file(repo.path_join("f.txt"), _numbered({2: "theirs 2", 15: "theirs 15"}))
	_git(repo, id + PackedStringArray(["commit", "-q", "-am", "theirs"]))
	_git(repo, ["checkout", "-q", "main"])
	_git(repo, id + PackedStringArray(["merge", "-q", "--no-edit", "other"]))


## Lines `l0`..`l19`, with those in `changes` replaced.
static func _numbered(changes: Dictionary) -> String:
	var text: String = ""
	for i: int in 20:
		text += String(changes.get(i, "l%d" % i)) + "\n"
	return text


## The first row whose line reads `text`, or -1.
func _row_of(text: String) -> int:
	for row: int in _diff.row_count():
		if String(_diff.row_data(row).get("text", "")) == text:
			return row
	return -1


## The first row after `row` that shows a line of the file, or -1.
func _next_line_row(row: int) -> int:
	for r: int in range(row + 1, _diff.row_count()):
		if _diff.editable_line(r) >= 0:
			return r
	return -1


## Puts the text caret on the file's line `line` with a click.
func _click_line(line: int) -> void:
	var row: int = -1
	for r: int in _diff.row_count():
		if _diff.editable_line(r) == line:
			row = r
	expect(row >= 0, "line %d shows" % line)
	_diff.scroll_to_row(row)
	_diff._last_click_msec = 0
	var at: Vector2 = Vector2(_diff._text_left(_diff.edit_side()) + 1.0,
			(row + 0.5) * _diff.row_height() - _diff.scroll_offset())
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		_diff._gui_input(event)
	await get_tree().process_frame
	expect(_diff.editor.is_active(), "the click puts a text caret on line %d" % line)


## Types `text` at the end of the line reading `line_text`.
func _type_at_end(line_text: String, text: String) -> void:
	expect(await wait_until(func() -> bool: return _row_of(line_text) >= 0, 5000), "%s shows" % line_text)
	var line: int = _diff.editable_line(_row_of(line_text))
	expect(line >= 0, "%s is editable" % line_text)
	await _click_line(line)
	press("End")
	type_text(text)
	expect(await wait_until(func() -> bool:
		return _session.draft_line_text(line) == line_text + text and _unsaved.has_any(), 5000),
			"typed %s: %s" % [text, _session.draft_line_text(line)])


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
