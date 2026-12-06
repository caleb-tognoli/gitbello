extends SmokeTest
## Moved code in the Changes diff: a function moved further down (and into
## a class, so re-indented) shows at both ends on the moved tint, its first
## lines with an arrow whose tooltip names the other end; a click on the
## arrow jumps there and selects that end, Ctrl+F7 (Go to moved lines)
## jumps back, F7 stops at each end, and the minimap's strip marks the move.
## Side by side, the jump crosses to the other side. Uses fixture
## `repo-25`; GDScript only writes moved.py, the app runs git. Skipped
## without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const BEFORE: String = "def parse_header(line):\n    parts = line.split(':')\n    return parts[0].strip()\n\nclass Parser:\n    def body(self):\n        return self.text\n\n    def render(self):\n        return draw(self.body())\n"
const AFTER: String = "class Parser:\n    def body(self):\n        return self.text\n\n    def render(self):\n        return draw(self.body())\n\n    def parse_header(line):\n        parts = line.split(':')\n        return parts[0].strip()\n"

var _diff: DiffView = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("moved_lines_smoke: no --fixtures, skipped")
		return
	Core.set_diff_mode("text", "unified")
	var repo: String = fixtures.path_join("repo-25")
	var file: String = repo.path_join("moved.py")
	write_file(file, BEFORE)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	# app.txt and notes.txt come with the fixture.
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "moved.py is a new change")
	session.pick_all(false)
	session.pick_files(PackedStringArray(["moved.py"]), true)
	session.commit("Add moved.py", "", false)
	expect(await wait_until(func() -> bool: return session.change_count() == 2), "moved.py is committed")
	write_file(file, AFTER)
	expect(await wait_until(func() -> bool: return session.change_count() == 3), "moved.py changed")

	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()
	for i: int in list.row_count():
		if list.path_at(i) == "moved.py":
			list.grab_focus()
			list.select_only(i)
	_diff = view.diff_view()
	expect(await wait_until(func() -> bool: return _diff.row_count() > 10 and _moved_rows(0).size() == 6),
			"both ends of the move show: %s" % str(_moved_rows(0)))

	# The removed end comes first, its first line with a down arrow.
	var ends: PackedInt32Array = _moved_rows(0)
	var removed: int = ends[0]
	var added: int = ends[3]
	var first: Dictionary = _diff.moved_line(removed, 0)
	expect_eq(int(first["kind"]), DiffView.KIND_REMOVED, "the removed end first")
	expect(bool(first["moved_first"]) and int(first["moved"]) == 1, "its first line points down")
	expect(not bool(_diff.moved_line(removed + 1, 0)["moved_first"]), "the arrow is on the first line only")
	expect_eq(_diff.moved_tip(removed, 0), "Moved to line 8", "the removed end names where it went")
	expect_eq(_diff.moved_tip(added, 0), "Moved from line 1", "the added end names where it came from")
	expect_eq(int(_diff.moved_line(added, 0)["moved"]), -1, "the added end points up")
	var hl: PackedInt32Array = _diff.moved_line(added, 0).get("hl", PackedInt32Array())
	expect_eq(hl, PackedInt32Array([0, 4]), "the re-indent is tinted")
	expect(_diff.moved_line(removed - 1, 0).is_empty(), "lines around it are not moved")

	# A click on the arrow jumps to the other end and selects it.
	_diff.scroll_to_row(removed)
	_click_arrow(removed, 0)
	expect_eq(_diff.selected_rows(), PackedInt32Array([added, added + 1, added + 2]), "the click selects the added end")
	# Ctrl+F7 on the added end goes back.
	var action: ActionRegistry.Action = Actions.get_action(&"diff.go_to_moved")
	expect(action != null and action.is_enabled() and Actions.is_visible(&"diff.go_to_moved"), "Go to moved lines applies")
	_diff.grab_focus()
	press("Ctrl+F7")
	await get_tree().process_frame
	expect_eq(_diff.selected_rows(), PackedInt32Array([removed, removed + 1, removed + 2]), "Ctrl+F7 goes back")
	# Off the move, the action does not apply.
	_diff.select_only(removed - 1)
	expect(not Actions.is_visible(&"diff.go_to_moved"), "Go to moved lines is hidden off a move")

	# F7 stops at each end.
	var stops: Array[int] = []
	var at: int = -1
	for i: int in 4:
		at = session.diff_change_row("changes", false, at, true)
		if at < 0 or stops.has(at):
			break
		stops.append(at)
	# The added end's block starts on the blank line added with it.
	expect(stops.size() == 2 and stops[0] <= removed and stops[1] > removed + 2 and stops[1] <= added,
			"F7 stops at both ends: %s" % str(stops))

	# The minimap's strip marks the move.
	var flags: PackedByteArray = _diff.minimap().overview()
	var marked: bool = false
	for flag: int in flags:
		marked = marked or (flag & DiffMinimap.MOVED) != 0
	expect(marked, "the strip has a moved mark")

	# Side by side: the jump crosses from the left to the right side.
	view.diff_panel().choose_mode("split")
	expect(await wait_until(func() -> bool: return _diff.side_by_side and not _moved_rows(0).is_empty()),
			"side by side shows the move")
	var left: int = _moved_rows(0)[0]
	expect(not _moved_rows(1).is_empty(), "the added end is on the right")
	_diff.scroll_to_row(left)
	_click_arrow(left, 0)
	expect_eq(_diff.selection_side(), 1, "the jump lands on the right side")
	expect_eq(_diff.selected_rows()[0], _moved_rows(1)[0], "on the added end")
	Core.set_diff_mode("text", "unified")


## Rows whose line on `side` was moved.
func _moved_rows(side: int) -> PackedInt32Array:
	var rows: PackedInt32Array = PackedInt32Array()
	for row: int in _diff.row_count():
		if not _diff.moved_line(row, side).is_empty():
			rows.append(row)
	return rows


func _click_arrow(row: int, side: int) -> void:
	var at: Vector2 = Vector2(_diff._mark_x(side) + _diff._char_width * 0.5,
			(row + 0.5) * _diff.row_height() - _diff.scroll_offset())
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		_diff._gui_input(event)
