extends SmokeTest
## The change marks of the Files view (docs/FILES_VIEW.md, Change marks): the
## marks of the rows, a change opened with Alt+Enter over its old lines, F7
## taking it along, a selection in the old lines, Escape's order, Discard and
## the Ctrl+Z that takes it back, the reasons without a change, and Show
## changes landing on the line in Changes, in its commit group too. Builds its
## own repository. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILES: WorktreeView.View = WorktreeView.View.FILES
const CHANGES: WorktreeView.View = WorktreeView.View.CHANGES

var _main: Main = null
var _view: WorktreeView = null
var _files: FilesView = null
var _session: RepoSession = null
var _text: DiffView = null
var _repo: String = ""


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("files_marks_smoke: no --fixtures, skipped")
		return
	_repo = fixtures.path_join("files-marks")
	_build_repo()
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	_view = _main.open_repo(_repo).active_view()
	_files = _view.files_view()
	_session = _view.session
	_text = _files.panel().view()
	expect(await wait_until(func() -> bool: return _session.is_ready() and _session.change_count() == 2), "the repository loads")
	expect(Actions.run_action(&"view.files"), "Files opens")

	await _check_reasons()
	await _check_marks()
	await _check_open()
	await _check_mouse()
	await _check_discard()
	await _check_show_changes()
	_main.queue_free()
	await get_tree().process_frame


func _check_reasons() -> void:
	await _open("same.txt")
	expect(await wait_until(func() -> bool: return _files.changes_reason() == "No changes in this file", 5000),
			"an unchanged file says so: %s" % _files.changes_reason())
	expect(not Actions.is_enabled(&"diff.next_change"), "F7 has nowhere to go")
	await _open("new.txt")
	expect(await wait_until(func() -> bool: return _files.changes_reason() == "New file", 5000),
			"a new file has no marks: %s" % _files.changes_reason())
	expect_eq(Actions.disabled_reason(&"files.toggle_change"), "New file", "and Open change says why")


## The four changes of code.txt on its rows.
func _check_marks() -> void:
	await _open("code.txt")
	expect(await wait_until(func() -> bool: return _text.changes.count() == 4), "four changes: %d" % _text.changes.count())
	expect_eq(String(_text.row_data(4).get("mark", "")), "changed", "line 5 is changed")
	expect_eq(int(_text.row_data(11).get("above", -1)), 1, "lines were removed over line 12")
	expect_eq(String(_text.row_data(18).get("mark", "")), "added", "line 19 is added")
	expect(_text.changes.lane_width() >= 8.0, "the lane is wide enough to click")


## Alt+Enter, F7 and Escape.
func _check_open() -> void:
	await _place(0)
	expect(not Actions.is_enabled(&"files.toggle_change"), "nothing to open off a change")
	expect_eq(_files.change_reason(), "Put the caret on a change", "with the reason")
	await _place(4)
	press("Alt+Enter")
	expect(await _opened(0), "Alt+Enter opens the caret's change")
	expect_eq(_text.changes.bar_row(), 4, "its buttons stand over the line")
	expect_eq([_text.line_text(5), _text.line_text(6)], ["l5", "L5"], "then the old line, then the new one")
	expect_eq(_text.editor.caret(), Vector2i(4, 0), "the caret stays on its line")
	press("Down")
	press("Up")
	press("Up")
	expect_eq(_text.editor.caret().x, 3, "the arrows skip the old lines")
	press("F7")
	expect_eq(_text.editor.caret().x, 4, "F7 goes to the change")
	press("F7")
	expect(await _opened(1), "and on to the next, opened")
	expect_eq(_text.editor.caret().x, 11, "the caret on the line after the removed ones")
	press("Shift+F7")
	expect(await _opened(0), "Shift+F7 goes back")
	press("F7")
	expect(await _opened(1), "and F7 forward")
	expect_eq(_session.files_old_text(), "l12\nl13\n", "its old lines are copied whole")
	press("Escape")
	expect(await _opened(-1), "Escape closes the change first")
	expect(_text.is_editing(), "the caret stays")
	press("Escape")
	expect(not _text.is_editing(), "then it leaves the text")


## A click on the mark opens it, a click on × closes it.
func _check_mouse() -> void:
	_text.set_scroll_offset(0.0)
	_click(Vector2(2.0, _text.row_top(4) + 4.0))
	expect(await _opened(0), "a click on the mark opens the change")
	var close: Rect2 = Rect2()
	for entry: Array in _text.change_bar_rects(_text.changes.bar_row()):
		if entry[0] == "close":
			close = entry[1]
	_click(close.get_center())
	expect(await _opened(-1), "× closes it")


## Discard puts the old lines back; Ctrl+Z takes back only that.
func _check_discard() -> void:
	await _place(11)
	press("Alt+Enter")
	expect(await _opened(1), "the removed lines open")
	expect(Actions.run_action(&"files.discard_change"), "Discard change runs: %s" % _files.discard_reason())
	expect(await wait_until(func() -> bool: return _text.changes.count() == 3), "the change is gone")
	expect_eq([_text.line_text(11), _text.line_text(12)], ["l12", "l13"], "its lines are back")
	expect(_text.is_editing() and _text.editor.caret().x == 11, "the caret is on the first of them")
	press("Ctrl+Z")
	expect(await wait_until(func() -> bool: return _text.changes.count() == 4), "Ctrl+Z takes it back")
	expect_eq(_text.changes.open_index(), -1, "closed")
	expect_eq(_text.line_text(4), "L5", "and nothing else")


## Show changes on a line of the text goes to it in Changes, Back returns.
func _check_show_changes() -> void:
	await _place(28)
	expect(Actions.is_visible(&"files.show_change"), "Show changes is in the menu")
	expect(Actions.run_action(&"files.show_change"), "it runs")
	expect(await _lands("L30"), "Changes shows the line: %s" % _selected())
	expect(Actions.run_action(&"nav.back"), "Back runs")
	expect(await wait_until(func() -> bool: return _view.view == FILES and _files.caret_line() == 28),
			"and is on the line again: %d" % _files.caret_line())
	# L30 in group 2, the rest of the file in group 1.
	_view.show_view(CHANGES)
	expect(await _lands("L30"), "the line is still selected")
	expect(Actions.run_action(&"changes.move_to_new_group"), "group 2 takes the line")
	expect(await wait_until(func() -> bool: return _session.commit_groups().size() == 2), "two groups")
	expect_eq(int(_session.commit_group_view()["number"]), 1, "group 1's view shows")
	_view.show_view(FILES)
	await _place(28)
	expect(Actions.run_action(&"files.show_change"), "Show changes runs with groups")
	expect(await wait_until(func() -> bool: return int(_session.commit_group_view()["number"]) == 2), "group 2's view opens")
	expect(await _lands("L30"), "on the line: %s" % _selected())


# --- Helpers -----------------------------------------------------------------------

func _open(path: String) -> void:
	_files.open_file(path, false)
	expect(await wait_until(func() -> bool:
		return _files.current_path() == path and _files.panel().shown_path() == path \
				and not bool(_session.files_changes()["reading"])), "%s shows" % path)


## Puts the typing caret at the start of line `line` (from 0).
func _place(line: int) -> void:
	_text.grab_focus()
	_text.editor.claim(func() -> void: _text.editor.place(Vector2i(line, 0)))
	expect(await wait_until(func() -> bool: return _text.is_editing() and _text.editor.caret() == Vector2i(line, 0)),
			"the caret is on line %d" % (line + 1))


func _opened(index: int) -> bool:
	return await wait_until(func() -> bool: return _text.changes.open_index() == index, 5000)


func _selected() -> String:
	var diff: DiffView = _view.changes().diff_view()
	return diff.line_text(diff.cursor) if diff.cursor >= 0 and diff.cursor < diff.row_count() else ""


func _lands(text: String) -> bool:
	return await wait_until(func() -> bool: return _view.view == CHANGES and _selected() == text, 5000)


func _click(at: Vector2) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		_text._gui_input(event)


func _lines(from: int, to: int) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for number: int in range(from, to + 1):
		out.append("l%d" % number)
	return out


func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_git(["config", "user.name", "Smoke"])
	_git(["config", "user.email", "s@example.com"])
	_git(["config", "core.autocrlf", "false"])
	var lines: PackedStringArray = _lines(1, 40)
	write_file(_repo.path_join("code.txt"), "\n".join(lines) + "\n")
	write_file(_repo.path_join("same.txt"), "same\n")
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Files"])
	# Line 5 changed, 12 and 13 removed, one added after 20, line 30 changed.
	lines[4] = "L5"
	lines[29] = "L30"
	lines.insert(20, "new")
	lines.remove_at(12)
	lines.remove_at(11)
	write_file(_repo.path_join("code.txt"), "\n".join(lines) + "\n")
	write_file(_repo.path_join("new.txt"), "new\n")


func _git(args: Array, works: bool = true) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", _repo])
	all.append_array(PackedStringArray(args))
	var code: int = OS.execute("git", all, output, true)
	expect((code == 0) == works, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]) if not output.is_empty() else ""
