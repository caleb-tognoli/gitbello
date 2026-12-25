extends Node
## Unsaved edits in numbered shots, dark then light: the dot on the diff's
## header and the file's row (a 3x crop of each) and on the repository tab
## and the worktree's chip (2x crops of the top rows), another file shown with
## both rows' dots, the question before a line is ticked, a second worktree
## typed in, the tab's and a chip's cards (drawn in), the questions before a
## switch (two files), before the tab closes (a heading per worktree) and
## about a file changed on disk, then about what its save left, the Discard
## form with its Unsaved fact, an ignored file's diff before and after typing,
## the File menu (drawn in), Save all's toast with a file left and the toast
## of its undo, a discard's undo that left a file, the toasts of an operation
## core refused and of no room left, the changed-on-disk strip (2x crop),
## Reload, a save (no dot; prints Edit → Undo's label) and Settings → General. Each question, form and toast gets a
## 2x crop and prints its text and buttons.
## Pass --repo=<dir>/shop (built by tests/visual/unsaved_edits_prep.sh <new
## dir>) --out=<directory>, with GITBELLO_CONFIG set to a scratch file (it
## saves the diff's text mode). It writes files there and puts them back after
## each theme: throwaway repos only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "src/player.gd"
const NOTES: String = "notes.txt"
const LOG: String = "build.log"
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
	var originals: Dictionary[String, String] = {}
	for path: String in [FILE, NOTES, LOG]:
		originals[path] = FileAccess.get_file_as_string(_repo.path_join(path))
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		_select(FILE)
		if not await _walk(theme):
			return
		_session.discard_drafts(_unsaved.paths())
		for path: String in originals:
			_write(path, originals[path])
		_session.refresh()
		_select(FILE)
		var line: String = originals[FILE].split("\n")[3]
		if not await _shows(FILE) or not await _wait(func() -> bool:
			return not _unsaved.has_any() and _session.draft_line_text(3) == line):
			return
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


func _walk(theme: String) -> bool:
	if not await _shows(FILE):
		return false
	# 3: const SPEED: float = 260.0
	_click(3, 26)
	_type(" * 1.5")
	if not await _wait(func() -> bool:
		return _panel.is_unsaved_shown() and _list.unsaved_paths() == PackedStringArray([FILE]) \
				and _main.tab_bar().marker_at(0) == StatusMarker.UNSAVED):
		return false
	await _shot("unsaved-dot-on-header-row-tab-and-chip", theme, true, false, true)
	# Another file: no question, both rows with their dot.
	_select(NOTES)
	if not await _shows(NOTES):
		return false
	_click(0, 10)
	_type("two ")
	if not await _wait(func() -> bool: return _list.unsaved_paths().size() == 2):
		return false
	await _shot("another-file-typed-in-both-unsaved", theme)
	# A line's tick asks to save first.
	_select(FILE)
	if not await _shows(FILE):
		return false
	_diff.select_only(_row_of(3))
	_changes.toggle_diff_lines()
	await _shot_question("ticking-a-line-asks-to-save-first", theme)
	_unsaved.answer("cancel")

	# The other worktree typed in too: its chip, and the cards.
	var side: String = ""
	for wt: Dictionary in _page.worktrees():
		if not bool(wt["is_main"]):
			side = String(wt["path"])
	_page.show_worktree(side)
	var other: WorktreeView = _page.active_view()
	if not await _wait(func() -> bool: return other.session.change_count() == 1):
		return false
	_page.show_view(WorktreeView.View.CHANGES)
	other.changes().reveal_path("login.gd")
	if not await _wait(func() -> bool:
		var status: Dictionary = other.session.draft_status_in("changes")
		return bool(status.get("ready", false)) and String(status.get("path", "")) == "login.gd"):
		return false
	other.session.draft_begin("changes")
	other.session.draft_replace(Vector2i(3, 1), Vector2i(3, 5), "print(\"signed in\")", "type")
	if not await _wait(func() -> bool: return int(_worktree(side).get("unsaved", 0)) == 1):
		return false
	await _shot("two-worktrees-with-unsaved-edits", theme, false, false, true)
	await _shot_card("tab-card-counts-them", theme, _main.tab_bar().card_for.call(0) as Control, Vector2(60, 40))
	var chip: WorktreeChip = _page.strip().chips()[0]
	await _shot_card("chip-card-counts-them", theme, chip.call(&"_make_custom_tooltip", "") as Control,
			chip.get_global_rect().position + Vector2(8, chip.size.y + 6))

	# Closing the tab: one question for both worktrees.
	_main.close_tab(0)
	await _shot_question("closing-the-tab-lists-both-worktrees", theme, _main.unsaved())
	_main.unsaved().answer("cancel")
	other.session.discard_drafts(PackedStringArray(["login.gd"]))
	_page.show_worktree(_repo)

	# A switch: this worktree's two files.
	_page.ops().checkout_branch("release")
	await _shot_question("a-switch-asks-about-the-files", theme)
	_unsaved.answer("cancel")

	# Discard takes the typing along: the form says Unsaved.
	_list.select_only(_session.change_index(FILE))
	_list.grab_focus()
	_press("Delete")
	await _shot_window(_changes.discard_form(), "discard-says-unsaved", theme,
			", ".join(_changes.discard_form().item_facts("file")))
	_changes.discard_form().hide()

	# The File menu.
	var file_menu: ActionMenu = _main.menu_bar().menu("File")
	_main.menu_bar().labels("File")
	file_menu.popup(Rect2i(Vector2i(8, 34), Vector2i.ZERO))
	await _shot_window(file_menu, "file-menu", theme, ", ".join(file_menu.labels()))
	file_menu.hide()

	# player.gd changes on disk: the strip; Save all saves notes.txt alone.
	var text: String = FileAccess.get_file_as_string(_repo.path_join(FILE))
	_write(FILE, text.replace("const JUMP: float = -420.0", "const JUMP: float = -400.0"))
	if not await _wait(func() -> bool: return not _panel.disk_bar_text().is_empty()):
		return false
	await _shot("changed-on-disk-strip", theme, false, true)
	_press("Ctrl+Shift+S")
	await _shot_toast("save-all-left-one", theme)
	if not await _wait(func() -> bool: return _session.newest_undo() == "save"):
		return false

	# One file, changed on disk: the question, then the one about what the
	# save left.
	_page.ops().checkout_branch("release")
	await _shot_question("one-file-changed-on-disk", theme)
	_unsaved.answer("ok")
	if not await _wait(func() -> bool:
		return _unsaved.open_dialog() != null and _unsaved.open_dialog().title == "Changed on disk"):
		return false
	await _shot_question("what-the-save-left", theme)
	_unsaved.answer("cancel")

	# Core refuses what nobody asked about; no room left (its toast alone).
	_session.checkout_branch("release", "keep")
	await _shot_toast("core-refuses", theme)
	_unsaved.note_refused({"path": NOTES, "error": "Save some files first: unsaved edits fill 256 MB"})
	await _shot_toast("no-room-left", theme)
	_unsaved.note_refused({"path": NOTES, "error": ""})

	_panel.disk_action.emit("reload")
	if not await _wait(func() -> bool: return not _unsaved.has_any() and _panel.disk_bar_text().is_empty()):
		return false
	await _shot("reload-shows-the-file-on-disk", theme)
	# Save all of two files, and its undo with notes.txt changed since.
	_click(3, 26)
	_type(" * 2.0")
	_select(NOTES)
	if not await _shows(NOTES):
		return false
	_click(0, 10)
	_type("more ")
	if not await _wait(func() -> bool: return _unsaved.paths().size() == 2):
		return false
	_press("Ctrl+Shift+S")
	if not await _wait(func() -> bool: return not _unsaved.has_any() and _session.newest_undo() == "save"):
		return false
	_write(NOTES, "Rewritten elsewhere.\n")
	Actions.run_action(&"edit.undo")
	await _shot_toast("undo-left-one", theme)
	_select(FILE)
	if not await _shows(FILE) or not await _wait(func() -> bool: return _unsaved.is_unsaved(FILE)):
		return false
	_press("Ctrl+S")
	if not await _wait(func() -> bool: return not _unsaved.has_any() and _session.newest_undo() == "save"):
		return false
	await _shot("saved-no-dot", theme, true)
	print("EDIT UNDO: %s (enabled %s)" % [Actions.get_action(&"edit.undo").menu_label, Actions.is_enabled(&"edit.undo")])
	# Its undo, with the file changed since.
	_write(FILE, text)
	Actions.run_action(&"edit.undo")
	await _shot_toast("undo-left-all", theme)
	# A discard's undo, with the discarded line edited since.
	_session.discard_paths(PackedStringArray([FILE]))
	if not await _wait(func() -> bool:
		return _session.can_undo_discard() and FileAccess.get_file_as_string(_repo.path_join(FILE)) != text):
		return false
	_write(FILE, FileAccess.get_file_as_string(_repo.path_join(FILE)).replace("float = 220.0", "float = 300.0"))
	_changes.undo_discard()
	await _shot_toast("discard-undo-left-one", theme)
	_write(FILE, text)
	if not await _wait(func() -> bool: return _session.change_index(FILE) >= 0):
		return false
	_select(FILE)
	if not await _shows(FILE):
		return false

	# An ignored file: plain text, only what is typed marked.
	_changes.filter_field().set_option("ignored", true)
	if not await _wait(func() -> bool: return _session.change_index(LOG) >= 0):
		return false
	_changes.reveal_path(LOG)
	if not await _shows(LOG):
		return false
	await _shot("ignored-file-is-plain-text", theme)
	_click(1, 10)
	_type(" left")
	if not await _wait(func() -> bool: return _unsaved.is_unsaved(LOG)):
		return false
	await _shot("ignored-file-typed-in", theme)
	_session.discard_drafts(PackedStringArray([LOG]))
	_changes.filter_field().set_option("ignored", false)

	# Settings → General.
	var settings: SettingsWindow = _main.settings_window()
	Actions.run_action(&"app.settings")
	settings.show_category("General")
	await _shot_window(settings, "settings-general-save-edits-without-asking", theme,
			"Save edits without asking: %s" % str(Core.settings().get("save_without_asking", null)))
	settings.hide()
	return true


func _worktree(path: String) -> Dictionary:
	for wt: Dictionary in _page.worktrees():
		if Paths.same(String(wt["path"]), path):
			return wt
	return {}


## Whether the diff shows `path`, ready to type in.
func _shows(path: String) -> bool:
	return await _wait(func() -> bool:
		var status: Dictionary = _session.draft_status_in("changes")
		return _diff.row_count() > 0 and bool(status.get("ready", false)) and String(status.get("path", "")) == path \
				and String(_session.diff_info().get("path", "")) == path)


func _select(path: String) -> void:
	_list.grab_focus()
	_list.select_only(_session.change_index(path))


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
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
## `strip` a 2x crop of the top of the diff, `top` one of the tab and chip rows.
func _shot(file_name: String, theme: String, dots: bool = false, strip: bool = false, top: bool = false) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var panel_rect: Rect2 = _panel.get_global_rect()
	if top:
		_save_crop(image, Rect2(0.0, 0.0, 560.0, _page.strip().get_global_rect().end.y + 4.0), 2,
				_out.path_join(stem + "-top.png"))
	if dots:
		_save_crop(image, Rect2(panel_rect.position, Vector2(minf(panel_rect.size.x, 520.0), 40.0)), 3,
				_out.path_join(stem + "-header.png"))
		var row: int = _session.change_index(FILE)
		var list_rect: Rect2 = _list.get_global_rect()
		var row_top: float = list_rect.position.y + row * _list.row_height() - _list.scroll_offset()
		_save_crop(image, Rect2(list_rect.position.x, row_top, list_rect.size.x, _list.row_height()), 3,
				_out.path_join(stem + "-row.png"))
	if strip:
		_save_crop(image, Rect2(panel_rect.position, Vector2(panel_rect.size.x, 120.0)), 2,
				_out.path_join(stem + "-strip.png"))
	print("SHOT %s  dirty=%s dot=%s row_dot=%s strip='%s' line4='%s'" % [_out.path_join(stem + ".png"),
			_unsaved.has_any(), _panel.is_unsaved_shown(), _list.unsaved_paths(), _panel.disk_bar_text(),
			_session.draft_line_text(3)])


## The open question over the window, with a 2x crop of it.
func _shot_question(file_name: String, theme: String, asking: UnsavedEdits = _unsaved) -> void:
	var dialog: FormDialog = asking.open_dialog()
	if dialog == null:
		printerr("unsaved_edits_screenshots: no question for %s" % file_name)
		return
	var buttons: PackedStringArray = dialog.button_texts()
	await _shot_window(dialog, file_name, theme, "%s · %s %s %s · [%s]" % [dialog.title, dialog.question_text(),
			dialog.item_headings(), dialog.item_texts(), ", ".join(buttons)])


## The newest toast, once there is one, with a 2x crop; then closed.
func _shot_toast(file_name: String, theme: String) -> void:
	var toasts: Toasts = _main.toasts()
	if not await _wait(func() -> bool: return not toasts.toast_texts().is_empty()):
		return
	for frame: int in 40:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var window: Vector2 = Vector2(get_window().size)
	_save_crop(image, Rect2(window - Vector2(460.0, 200.0), Vector2(460.0, 200.0)), 2, _out.path_join(stem + "-toast.png"))
	print("SHOT %s · %s · %s · [%s]" % [_out.path_join(stem + ".png"), toasts.toast_texts(), toasts.toast_messages(),
			", ".join(toasts.fix_labels())])
	toasts.close_all()


## `content` drawn in as a tooltip at `at` (an off-screen window shows none),
## with a 2x crop.
func _shot_card(file_name: String, theme: String, content: Control, at: Vector2) -> void:
	var card: PanelContainer = PanelContainer.new()
	card.theme_type_variation = &"TooltipPanel"
	card.add_child(content)
	_main.add_child(card)
	card.top_level = true
	card.position = at
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	_save_crop(image, card.get_global_rect().grow(8), 2, _out.path_join(stem + "-card.png"))
	print("SHOT %s" % _out.path_join(stem + ".png"))
	card.queue_free()


func _shot_window(window: Window, file_name: String, theme: String, note: String) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var area: Rect2 = Rect2(Vector2(window.position), Vector2(window.size)).grow(8).grow_side(SIDE_TOP, 32)
	_save_crop(image, area, 2, _out.path_join(stem + "-dialog.png"))
	print("SHOT %s · %s" % [_out.path_join(stem + ".png"), note])
