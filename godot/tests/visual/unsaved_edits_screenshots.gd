extends Node
## Unsaved edits typed in the Changes diff, in numbered shots, dark then
## light: the dot on the diff's header and the file's row (with a 3x crop of
## each), "Save and proceed / Cancel" after ticking the file, "Save / Discard
## / Cancel" after picking another file and before History, the strip of a
## file changed on disk (with a 2x crop), Save asking before it overwrites,
## the diff after Reload, the diff after Ctrl+S (no dot; prints Edit → Undo's
## label), and Settings → General with Save edits without asking. Each
## question gets a 2x crop and prints its text and buttons.
## Pass --repo=<repo built by tests/visual/unsaved_edits_prep.sh <new dir>>
## --out=<directory>, with GITBELLO_CONFIG set to a scratch file (it saves
## the diff's text mode). It writes src/player.gd there (the change on disk
## and a save) and puts it back after each theme: throwaway repos only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "src/player.gd"
const WAIT_MS: int = 30_000

var _out: String = ""
var _repo: String = ""
var _step: int = 1
var _main: Main = null
var _page: RepoTab = null
var _changes: ChangesView = null
var _diff: DiffView = null
var _session: RepoSession = null
var _panel: DiffPanel = null
var _list: ChangeList = null
var _unsaved: UnsavedEdits = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			_repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if _repo.is_empty() or _out.is_empty():
		printerr("unsaved_edits_screenshots: pass --repo=<prepared repo> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	# Dialogs drawn inside the off-screen window, not as windows of their own.
	get_viewport().gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	_page = _main.open_repo(_repo)
	_session = _page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() >= 2):
		return
	_page.show_view(WorktreeView.View.CHANGES)
	_changes = _page.changes()
	_unsaved = _changes.unsaved()
	_diff = _changes.diff_view()
	_panel = _changes.diff_panel()
	_panel.choose_mode("unified")
	_list = _changes.list()
	var original: String = FileAccess.get_file_as_string(_repo.path_join(FILE))
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		_select(FILE)
		if not await _walk(theme):
			return
		_session.discard_draft()
		_write(original)
		if not await _wait(func() -> bool: return not _unsaved.is_dirty()):
			return
	while _main.tab_count() > 0:
		_session.discard_draft()
		_main.close_tab(0)
	get_tree().quit(0)


func _walk(theme: String) -> bool:
	if not await _wait(func() -> bool:
		return _diff.row_count() > 10 and bool(_session.draft_status().get("ready", false)) \
				and String(_session.diff_info().get("path", "")) == FILE):
		return false
	# 3: const SPEED: float = 260.0
	_click(3, 26)
	_type(" * 1.5")
	if not await _wait(func() -> bool: return _panel.is_unsaved_shown() and _list.unsaved_path == FILE):
		return false
	await _shot("unsaved-dot-on-the-header-and-the-row", theme, true)
	# Ticking the file asks first.
	_list.toggle_rows(PackedInt32Array([_session.change_index(FILE)]))
	await _shot_question("ticking-asks-to-save-first", theme)
	_unsaved.answer("cancel")
	# Another file asks Save / Discard / Cancel.
	_select("notes.txt")
	await _shot_question("another-file-asks-save-discard-cancel", theme)
	_unsaved.answer("cancel")
	# So does another view.
	_page.show_view(WorktreeView.View.HISTORY)
	await _shot_question("history-asks-too", theme)
	_unsaved.answer("cancel")
	# Changed on disk under the edits: the strip, and Save asks first.
	var text: String = FileAccess.get_file_as_string(_repo.path_join(FILE))
	_write(text.replace("const JUMP: float = -420.0", "const JUMP: float = -400.0"))
	if not await _wait(func() -> bool: return not _panel.disk_bar_text().is_empty()):
		return false
	await _shot("changed-on-disk-strip", theme, false, true)
	Actions.run_action(&"changes.save_file")
	await _shot_question("save-asks-before-overwriting", theme)
	_unsaved.answer("cancel")
	_panel.disk_action.emit("reload")
	if not await _wait(func() -> bool: return not _unsaved.is_dirty() and _panel.disk_bar_text().is_empty()):
		return false
	await _shot("reload-shows-the-file-on-disk", theme)
	# Typing again, then Ctrl+S: the dots go; Edit → Undo offers the save.
	_click(3, 26)
	_type(" * 2.0")
	if not await _wait(func() -> bool: return _unsaved.is_dirty()):
		return false
	_press("Ctrl+S")
	if not await _wait(func() -> bool: return not _unsaved.is_dirty() and _session.newest_undo() == "save"):
		return false
	await _shot("saved-no-dot", theme, true)
	print("EDIT UNDO: %s (enabled %s)" % [Actions.get_action(&"edit.undo").menu_label, Actions.is_enabled(&"edit.undo")])
	# Settings → General.
	var settings: SettingsWindow = _main.settings_window()
	Actions.run_action(&"app.settings")
	settings.show_category("General")
	await _shot_window(settings, "settings-general-save-edits-without-asking", theme,
			"Save edits without asking: %s" % str(Core.settings().get("save_without_asking", null)))
	settings.hide()
	return true


func _select(path: String) -> void:
	_list.grab_focus()
	_list.select_only(_session.change_index(path))


func _write(text: String) -> void:
	var file: FileAccess = FileAccess.open(_repo.path_join(FILE), FileAccess.WRITE)
	file.store_string(text)
	file.close()


## The row showing line `line` of the file, or -1.
func _row_of(line: int) -> int:
	for row: int in _diff.row_count():
		if _diff.editable_line(row) == line:
			return row
	return -1


func _click(line: int, column: int) -> void:
	var row: int = _row_of(line)
	if row < 0:
		printerr("unsaved_edits_screenshots: line %d is not shown" % line)
		return
	var side: int = _diff.edit_side()
	_diff.scroll_to_row(row)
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


func _wait(predicate: Callable, timeout_ms: int = WAIT_MS) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("unsaved_edits_screenshots: timed out")
			return false
		await get_tree().process_frame
	return true


func _next_stem(file_name: String, theme: String) -> String:
	var stem: String = "%02d-%s-%s" % [_step, file_name, theme]
	_step += 1
	return stem


func _save_crop(image: Image, area: Rect2, zoom: int, path: String) -> void:
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * zoom, crop.get_height() * zoom, Image.INTERPOLATE_NEAREST)
	crop.save_png(path)


## The window; `dots` adds 3x crops of the diff's header and the file's row,
## `strip` a 2x crop of the top of the diff.
func _shot(file_name: String, theme: String, dots: bool = false, strip: bool = false) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var panel_rect: Rect2 = _panel.get_global_rect()
	if dots:
		_save_crop(image, Rect2(panel_rect.position, Vector2(minf(panel_rect.size.x, 520.0), 40.0)), 3,
				_out.path_join(stem + "-header.png"))
		var row: int = _session.change_index(FILE)
		var list_rect: Rect2 = _list.get_global_rect()
		var top: float = list_rect.position.y + row * _list.row_height() - _list.scroll_offset()
		_save_crop(image, Rect2(list_rect.position.x, top, list_rect.size.x, _list.row_height()), 3,
				_out.path_join(stem + "-row.png"))
	if strip:
		_save_crop(image, Rect2(panel_rect.position, Vector2(panel_rect.size.x, 120.0)), 2,
				_out.path_join(stem + "-strip.png"))
	print("SHOT %s  dirty=%s dot=%s row_dot=%s strip='%s' line4='%s'" % [_out.path_join(stem + ".png"),
			_unsaved.is_dirty(), _panel.is_unsaved_shown(), _list.unsaved_path, _panel.disk_bar_text(),
			_session.draft_line_text(3)])


## The open question over the window, with a 2x crop of it.
func _shot_question(file_name: String, theme: String) -> void:
	var dialog: ConfirmationDialog = _unsaved.open_dialog()
	if dialog == null:
		printerr("unsaved_edits_screenshots: no question for %s" % file_name)
		return
	var buttons: PackedStringArray = PackedStringArray()
	for button: Button in dialog.get_ok_button().get_parent().find_children("*", "Button", false, false):
		if button.visible:
			buttons.append(button.text)
	await _shot_window(dialog, file_name, theme, "%s · %s · [%s]" % [dialog.title, dialog.dialog_text, ", ".join(buttons)])


func _shot_window(window: Window, file_name: String, theme: String, note: String) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var area: Rect2 = Rect2(Vector2(window.position), Vector2(window.size)).grow(8).grow_side(SIDE_TOP, 32)
	_save_crop(image, area, 2, _out.path_join(stem + "-dialog.png"))
	print("SHOT %s · %s" % [_out.path_join(stem + ".png"), note])
