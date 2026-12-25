extends Node
## Typing in the Changes diff, in numbered shots, dark then light, each with
## a 2x crop of the rows around the caret: a click puts the caret on a line,
## typing, Enter keeping the tab indent, Backspace joining lines, a double
## click on a word and typing over it, Tab indenting two selected lines, Alt+Up
## moving a line, Ctrl+C and Ctrl+V duplicating a line, Ctrl+Z, Shift+Alt+Down
## copying two selected lines, Ctrl+K commenting three selected lines and
## Ctrl+/ taking the comments off, Ctrl+Shift+K deleting a line, Down opening
## the gap below the hunk, Ctrl+Down to the next change, the right side typed
## on side by side, and Escape leaving the text for its line. Each shot
## prints the caret and the edited lines.
## Pass --repo=<repo built by tests/visual/diff_editing_prep.sh <new dir>>
## --out=<directory>, with GITBELLO_CONFIG set to a scratch file (it saves
## the diff's text mode). Nothing is saved: the edits are dropped at the end.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "src/player.gd"
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 1
var _diff: DiffView = null
var _session: RepoSession = null
var _panel: DiffPanel = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("diff_editing_screenshots: pass --repo=<prepared repo> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() >= 1):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	_diff = changes.diff_view()
	_panel = changes.diff_panel()
	_panel.choose_mode("unified")
	var list: ChangeList = changes.list()
	for i: int in list.row_count():
		if list.path_at(i) == FILE:
			list.grab_focus()
			list.select_only(i)
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		if not await _walk(theme):
			return
		_session.discard_draft()
		_session.show_whole_diff("changes", false)
		if not await _wait(func() -> bool:
			return not bool(_session.draft_status().get("dirty", true)) and _row_of(3) >= 0):
			return
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


func _walk(theme: String) -> bool:
	if not await _wait(func() -> bool:
		return _diff.row_count() > 10 and bool(_session.draft_status().get("ready", false))):
		return false
	# 3: const SPEED: float = 260.0
	_click(3, 26)
	await _shot("caret-after-click", theme)
	_type(" * 1.5")
	await _until_line(3, "const SPEED: float = 260.0 * 1.5")
	await _shot("typed", theme)
	# 9: \tif not is_on_floor():
	_click(9, 30)
	_press("End")
	_press("Enter")
	_type("pass")
	await _until_line(10, "\tpass")
	await _shot("enter-keeps-the-tab-indent", theme)
	_press("Home")
	_press("Home")
	_press("Backspace")
	await _until_line(9, "\tif not is_on_floor():\tpass")
	await _shot("backspace-joins-lines", theme)
	_press("Ctrl+Z")
	_press("Ctrl+Z")
	await _until_line(10, "\t\tvelocity += get_gravity() * delta * 2.0")
	# A double click on SPEED, then typing over it.
	_click(3, 8)
	_click(3, 8, false)
	await _shot("double-click-selects-a-word", theme)
	_type("RUN_SPEED")
	await _until_line(3, "const RUN_SPEED: float = 260.0 * 1.5")
	await _shot("typed-over-the-word", theme)
	# Tab indents two selected lines.
	_click(10, 6)
	_press("Shift+Down")
	_press("Tab")
	await _until_line(11, "\t\tif Input.is_action_just_pressed(\"jump\") and is_on_floor():")
	await _shot("tab-indents-the-selected-lines", theme)
	_press("Shift+Tab")
	await _until_line(11, "\tif Input.is_action_just_pressed(\"jump\") and is_on_floor():")
	_press("Escape")
	# Alt+Up moves const JUMP above const RUN_SPEED.
	_click(4, 6)
	_press("Alt+Up")
	await _until_line(3, "const JUMP: float = -420.0")
	await _shot("alt-up-moves-the-line", theme)
	# Ctrl+C, Ctrl+V: the line again below it.
	_press("Ctrl+C")
	_press("Ctrl+V")
	await _until_line(4, "const JUMP: float = -420.0")
	await _shot("ctrl-v-pastes-the-copied-line-below", theme)
	_press("Ctrl+Z")
	_press("Ctrl+Z")
	await _until_line(3, "const RUN_SPEED: float = 260.0 * 1.5")
	await _shot("ctrl-z-undoes-the-paste-and-the-move", theme)
	# Shift+Alt+Down copies the two selected lines below them, the
	# selection going onto the copy.
	_click(3, 0)
	_press("Shift+Down")
	_press("Shift+End")
	_press("Shift+Alt+Down")
	await _until_line(6, "const JUMP: float = -420.0")
	await _shot("shift-alt-down-duplicates-the-selected-lines", theme)
	_press("Ctrl+Z")
	await _wait(func() -> bool: return _session.draft_line_text(6) != "const JUMP: float = -420.0", 5000)
	# Ctrl+K comments the selected lines at the indent they share, Ctrl+/
	# takes the comments off.
	_click(9, 1)
	_press("Shift+Down")
	_press("Shift+Down")
	_press("Shift+End")
	_press("Ctrl+K")
	await _until_line(9, "\t# if not is_on_floor():")
	await _shot("ctrl-k-comments-the-selected-lines", theme)
	_press("Ctrl+Slash")
	await _until_line(9, "\tif not is_on_floor():")
	await _shot("ctrl-slash-takes-the-comments-off", theme)
	_press("Escape")
	# Ctrl+Shift+K deletes the caret's line; the caret stays at its column.
	var after_jump: String = _session.draft_line_text(5)
	_click(4, 8)
	_press("Ctrl+Shift+K")
	await _until_line(4, after_jump)
	await _shot("ctrl-shift-k-deletes-the-line", theme)
	_press("Ctrl+Z")
	# The rows, not only the draft, show the line again before the next click.
	await _wait(func() -> bool:
		var row: int = _row_of(4)
		return row >= 0 and _diff.line_text(row) == "const JUMP: float = -420.0", 5000)
	# Down from the hunk's last line opens the gap below it.
	var last: int = _last_line_before_gap()
	var rows: int = _diff.row_count()
	_click(last, 0)
	_press("Down")
	await _wait(func() -> bool: return _diff.row_count() > rows and _row_of(last + 1) >= 0, 5000)
	await _shot("down-opens-the-gap", theme)
	_press("Ctrl+Down")
	await _shot("ctrl-down-goes-to-the-next-change", theme)
	# Side by side: the right side takes the caret.
	_panel.choose_mode("split")
	await _wait(func() -> bool: return _diff.side_by_side and _row_of(3) >= 0, 5000)
	_click(3, 10, true, 1)
	_type("MAX_")
	await _until_line(3, "const RUN_MAX_SPEED: float = 260.0 * 1.5")
	await _shot("side-by-side-the-right-side-is-typed-on", theme)
	_panel.choose_mode("unified")
	await _wait(func() -> bool: return not _diff.side_by_side and _row_of(3) >= 0, 5000)
	_click(3, 4)
	_press("Escape")
	await _shot("escape-leaves-the-text-for-its-line", theme)
	return true


## The row showing line `line` of the file, or -1.
func _row_of(line: int) -> int:
	for row: int in _diff.row_count():
		if _diff.editable_line(row) == line:
			return row
	return -1


func _last_line_before_gap() -> int:
	var last: int = -1
	for row: int in range(1, _diff.row_count()):
		if not _diff.row_expanders(row).is_empty():
			return last
		if _diff.editable_line(row) >= 0:
			last = _diff.editable_line(row)
	return last


## A left click on display column `column` of line `line` (on `side`, the
## edited one by default); `fresh` keeps it from counting with the last one.
func _click(line: int, column: int, fresh: bool = true, side: int = -1) -> void:
	var row: int = _row_of(line)
	if row < 0:
		printerr("diff_editing_screenshots: line %d is not shown" % line)
		return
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


func _press(shortcut: String) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	event.physical_keycode = event.keycode
	get_viewport().push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	get_viewport().push_input(release)


func _type(text: String) -> void:
	for ch: String in text:
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.unicode = ch.unicode_at(0)
		event.keycode = OS.find_keycode_from_string(ch.to_upper()) if ch != " " else KEY_SPACE
		get_viewport().push_input(event)


func _until_line(line: int, text: String) -> void:
	if not await _wait(func() -> bool:
		var row: int = _row_of(line)
		return _session.draft_line_text(line) == text and row >= 0, 5000):
		printerr("diff_editing_screenshots: line %d is '%s', not '%s'" % [line, _session.draft_line_text(line), text])


func _wait(predicate: Callable, timeout_ms: int = WAIT_MS) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("diff_editing_screenshots: timed out")
			return false
		await get_tree().process_frame
	return true


## The window, then a 2x crop of the diff rows around the caret. Prints the
## caret and the lines around it.
func _shot(file_name: String, theme: String) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = "%02d-%s-%s" % [_step, file_name, theme]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var area: Rect2 = _diff.get_global_rect()
	var caret_row: int = _diff.cursor
	if caret_row >= 0:
		var top: float = area.position.y + caret_row * _diff.row_height() - _diff.scroll_offset()
		area = Rect2(area.position.x, top - _diff.row_height() * 4.0, minf(area.size.x, 900.0), _diff.row_height() * 9.0)
		area = area.intersection(_diff.get_global_rect())
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x > 0 and rect.size.y > 0:
		var crop: Image = image.get_region(rect)
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join(stem + "-crop.png"))
	var caret: Vector2i = _diff.editor.caret()
	var lines: PackedStringArray = PackedStringArray()
	var around: int = caret.x if caret.x >= 0 else maxi(0, _diff.editable_line(maxi(_diff.cursor, 0)))
	for line: int in range(maxi(0, around - 1), around + 2):
		lines.append("%d: %s" % [line + 1, _session.draft_line_text(line).replace("\t", "→")])
	print("SHOT %s  editing=%s caret=%s  %s" % [_out.path_join(stem + ".png"), _diff.is_editing(), caret,
			" | ".join(lines)])
