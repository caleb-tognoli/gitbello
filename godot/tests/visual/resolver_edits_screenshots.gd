extends Node
## Typing in the conflict resolver, in numbered shots, dark then light: a
## line between two conflict blocks typed (with 3x crops of the header's and
## the row's dot), the caret after Down from the line above a block (it steps
## over the block; 2x crop around the caret), "Save and proceed / Cancel"
## before a block choice (2x crop), the line the choice wrote typed, the same
## side by side (the right side), and the file saved with one block left.
## Each shot prints the caret's line, the blocks left and the unsaved state.
## Then Find in the resolver, in a repository of its own (diff3 markers, two
## blocks): the bar over both blocks' sides and the lines between, Show base
## counting the bases, a choice, a typed line counted, Ctrl+H's replace row,
## Replace all's toast with the matches left in the open block, and side by
## side; each with a 2x crop of the bar, printing its count.
## Pass --work=<empty directory> --out=<directory>, with GITBELLO_CONFIG set
## to a scratch file (it saves the diff's text mode and Show base). It
## builds two repositories per theme in <work> (merges stopped on
## conflicts) and edits there.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILE: String = "player.gd"
const WAIT_MS: int = 30_000
const BASE: String = """extends CharacterBody2D

const SPEED: float = 260.0
const JUMP: float = -420.0
const GRAVITY: float = 980.0

var health: int = 3
var coins: int = 0


func _physics_process(delta: float) -> void:
	if not is_on_floor():
		velocity.y += GRAVITY * delta
	if Input.is_action_just_pressed("jump") and is_on_floor():
		velocity.y = JUMP
	var direction: float = Input.get_axis("left", "right")
	velocity.x = direction * SPEED
	move_and_slide()


func take_damage(amount: int) -> void:
	health -= amount
	if health <= 0:
		die()


func die() -> void:
	queue_free()
"""

var _out: String = ""
var _work: String = ""
var _step: int = 1
var _main: Main = null
var _changes: ChangesView = null
var _diff: DiffView = null
var _session: RepoSession = null
var _panel: DiffPanel = null
var _list: ChangeList = null
var _unsaved: UnsavedEdits = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if _work.is_empty() or _out.is_empty():
		printerr("resolver_edits_screenshots: pass --work=<empty directory> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	# Dialogs drawn inside the off-screen window, not as windows of their own.
	get_viewport().gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	for theme: String in ["dark", "light"]:
		var repo: String = _work.path_join(theme)
		_build_repo(repo)
		Actions.run_action(StringName("view.theme_" + theme))
		var page: RepoTab = _main.open_repo(repo)
		_session = page.session
		if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() >= 1):
			return
		page.show_view(WorktreeView.View.CHANGES)
		_changes = page.changes()
		_unsaved = _changes.unsaved()
		_diff = _changes.diff_view()
		_panel = _changes.diff_panel()
		_panel.choose_mode("unified")
		_list = _changes.list()
		_list.grab_focus()
		_list.select_only(_session.change_index(FILE))
		if not await _walk(theme):
			return
		_session.discard_draft()
		_main.close_tab(0)
		await get_tree().process_frame
		if not await _walk_find(theme):
			return
	get_tree().quit(0)


## Find and Replace in the resolver of a merge stopped on two blocks whose
## sides and bases name `health`.
func _walk_find(theme: String) -> bool:
	var repo: String = _work.path_join(theme + "-find")
	_build_find_repo(repo)
	var page: RepoTab = _main.open_repo(repo)
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() >= 1):
		return false
	page.show_view(WorktreeView.View.CHANGES)
	_changes = page.changes()
	_unsaved = _changes.unsaved()
	_diff = _changes.diff_view()
	_panel = _changes.diff_panel()
	_panel.choose_mode("unified")
	_list = _changes.list()
	_list.grab_focus()
	_list.select_only(_session.change_index(FILE))
	if not await _wait(func() -> bool:
		return _changes.has_conflict_blocks() and bool(_session.draft_status().get("ready", false))):
		return false
	var find: DiffFind = _diff.find
	_diff.grab_focus()
	find.open()
	find.field().set_text("health")
	# Both blocks' sides and the line between them: 2 + 3 + 1.
	if not await _wait(func() -> bool: return find.match_count() == 6):
		return false
	await _shot_find("find-in-the-resolver", theme, find)
	_session.show_conflict_base(true)
	if not await _wait(func() -> bool: return find.match_count() == 8):
		return false
	await _shot_find("find-with-show-base", theme, find)
	_session.show_conflict_base(false)
	if not await _wait(func() -> bool: return find.match_count() == 6):
		return false
	_changes.resolve_block(0, "ours")
	if not await _wait(func() -> bool: return _diff.block_count == 1 and find.match_count() == 5):
		return false
	await _shot_find("find-after-a-choice", theme, find)
	_type_at_end("	if health", "  # no health left")
	if not await _wait(func() -> bool: return _unsaved.has_any() and find.match_count() == 6):
		return false
	await _shot_find("find-counts-a-typed-line", theme, find)
	_diff.grab_focus()
	find.open_replace()
	find.replace_field().set_text("hp")
	if not await _wait(func() -> bool: return find.is_replacing()):
		return false
	await _shot_find("replace-row-in-the-resolver", theme, find)
	find.replace_all()
	if not await _wait(func() -> bool: return find.match_count() == 3):
		return false
	await _shot_find("replace-all-leaves-the-open-block", theme, find)
	_panel.choose_mode("split")
	if not await _wait(func() -> bool: return _diff.side_by_side and find.match_count() == 3):
		return false
	await _shot_find("find-side-by-side", theme, find)
	_panel.choose_mode("unified")
	find.close()
	var text: String = ""
	for row: int in _diff.row_count():
		text += String(_diff.row_data(row).get("text", "")) + "\n"
	print("REPLACED rows: hp=%d health=%d blocks=%d" % [text.count("hp"), text.count("health"), _diff.block_count])
	_main.toasts().close_all()
	_session.discard_draft()
	_main.close_tab(0)
	await get_tree().process_frame
	return true


func _build_find_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, BASE)
	_git(repo, ["add", "."])
	_commit(repo, "Add the player")
	_git(repo, ["branch", "topic"])
	_write(repo, BASE.replace("health: int = 3", "health: int = 5") \
			.replace("	health -= amount\n", "	health = maxi(health - amount, 0)\n"))
	_commit(repo, "More health")
	_git(repo, ["checkout", "-q", "topic"])
	_write(repo, BASE.replace("health: int = 3", "health: int = 4") \
			.replace("	health -= amount\n", "	health -= amount * 2\n"))
	_commit(repo, "Harder game")
	_git(repo, ["checkout", "-q", "main"])
	_git(repo, ["-c", "user.name=Shots", "-c", "user.email=shots@example.com", "-c", "merge.conflictStyle=diff3",
			"merge", "-q", "--no-edit", "topic"])


## The window with a 2x crop of the find bar; prints the count.
func _shot_find(file_name: String, theme: String, find: DiffFind) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	_save_crop(image, find.get_global_rect().grow(8), 2, _out.path_join(stem + "-bar.png"))
	print("SHOT %s  count=%s matches=%d blocks=%d dirty=%s replacing=%s" % [_out.path_join(stem + ".png"),
			find.count_text(), find.match_count(), _diff.block_count, _unsaved.has_any(), find.is_replacing()])


func _walk(theme: String) -> bool:
	if not await _wait(func() -> bool:
		return _changes.has_conflict_blocks() and bool(_session.draft_status().get("ready", false))):
		return false
	# Between the blocks: var coins: int = 0 + 10.
	_type_at_end("var coins", " + 10")
	if not await _wait(func() -> bool: return _panel.is_unsaved_shown() and _list.unsaved_paths() == PackedStringArray([FILE])):
		return false
	await _shot("typing-between-the-blocks", theme, true)
	# Down from the line above the second block lands below it.
	var header: int = _diff.find_block_header(-1, true, 1)
	_click_line(_diff.editable_line(header - 1))
	_press("End")
	_press("Down")
	await _shot("down-steps-over-the-block", theme, false, true)
	# A choice asks to save first.
	_changes.resolve_block(0, "theirs")
	await _shot_question("a-choice-asks-to-save-first", theme)
	_unsaved.answer("ok")
	if not await _wait(func() -> bool: return _diff.block_count == 1 and not _unsaved.has_any()):
		return false
	# The line the choice wrote takes typing.
	if not await _wait(func() -> bool: return _line_of("const SPEED") >= 0):
		return false
	_type_at_end("const SPEED", "  # tuned")
	if not await _wait(func() -> bool: return _unsaved.has_any()):
		return false
	await _shot("the-chosen-line-typed", theme, true)
	# Side by side: the right side.
	_panel.choose_mode("split")
	if not await _wait(func() -> bool: return _diff.side_by_side and _line_of("const JUMP") >= 0):
		return false
	_type_at_end("const JUMP", "  # higher")
	await _shot("side-by-side-the-right-side-typed", theme)
	_panel.choose_mode("unified")
	_press("Ctrl+S")
	if not await _wait(func() -> bool: return not _unsaved.has_any() and _session.newest_undo() == "save"):
		return false
	await _shot("saved-one-block-left", theme, true)
	var saved: String = FileAccess.get_file_as_string(_work.path_join(theme).path_join(FILE))
	print("SAVED markers=%s tuned=%s higher=%s coins=%s" % [saved.contains("<<<<<<<"), saved.contains("# tuned"),
			saved.contains("# higher"), saved.contains("coins: int = 0 + 10")])
	return true


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, BASE)
	_git(repo, ["add", "."])
	_commit(repo, "Add the player")
	_git(repo, ["branch", "topic"])
	_write(repo, BASE.replace("SPEED: float = 260.0", "SPEED: float = 300.0") \
			.replace("	health -= amount\n", "	health = maxi(health - amount, 0)\n"))
	_commit(repo, "Faster player")
	_git(repo, ["checkout", "-q", "topic"])
	_write(repo, BASE.replace("SPEED: float = 260.0", "SPEED: float = 240.0") \
			.replace("JUMP: float = -420.0", "JUMP: float = -450.0") \
			.replace("	health -= amount\n", "	health -= amount * 2\n"))
	_commit(repo, "Harder game")
	_git(repo, ["checkout", "-q", "main"])
	_git(repo, ["-c", "user.name=Shots", "-c", "user.email=shots@example.com", "merge", "-q", "--no-edit", "topic"])


func _commit(repo: String, message: String) -> void:
	_git(repo, ["-c", "user.name=Shots", "-c", "user.email=shots@example.com", "commit", "-q", "-am", message])


func _write(repo: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(repo.path_join(FILE), FileAccess.WRITE)
	file.store_string(text)
	file.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args, [], true)


## The file's first line that starts with `prefix` and a row shows, or -1.
func _line_of(prefix: String) -> int:
	for row: int in _diff.row_count():
		var line: int = _diff.editable_line(row)
		if line >= 0 and _session.draft_line_text(line).begins_with(prefix):
			return line
	return -1


func _row_of(line: int) -> int:
	for row: int in _diff.row_count():
		if _diff.editable_line(row) == line:
			return row
	return -1


func _click_line(line: int) -> void:
	var row: int = _row_of(line)
	if row < 0:
		printerr("resolver_edits_screenshots: line %d is not shown" % line)
		return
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


func _type_at_end(prefix: String, text: String) -> void:
	_click_line(_line_of(prefix))
	_press("End")
	_type(text)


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
		event.keycode = KEY_SPACE if ch == " " else OS.find_keycode_from_string(ch.to_upper())
		get_viewport().push_input(event)


func _wait(predicate: Callable, timeout_ms: int = WAIT_MS) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("resolver_edits_screenshots: timed out")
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
## `caret` a 2x crop of the rows around the caret.
func _shot(file_name: String, theme: String, dots: bool = false, caret: bool = false) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var panel_rect: Rect2 = _panel.get_global_rect()
	if dots:
		_save_crop(image, Rect2(panel_rect.position, Vector2(minf(panel_rect.size.x, 520.0), 40.0)), 3,
				_out.path_join(stem + "-header.png"))
		var index: int = _session.change_index(FILE)
		var list_rect: Rect2 = _list.get_global_rect()
		var top: float = list_rect.position.y + index * _list.row_height() - _list.scroll_offset()
		_save_crop(image, Rect2(list_rect.position.x, top, list_rect.size.x, _list.row_height()), 3,
				_out.path_join(stem + "-row.png"))
	if caret:
		var row: int = _row_of(_diff.editor.caret().x)
		var diff_rect: Rect2 = _diff.get_global_rect()
		var top: float = diff_rect.position.y + (row - 8) * _diff.row_height() - _diff.scroll_offset()
		_save_crop(image, Rect2(diff_rect.position.x, top, minf(diff_rect.size.x, 640.0), _diff.row_height() * 11.0), 2,
				_out.path_join(stem + "-caret.png"))
	var caret_line: int = _diff.editor.caret().x
	print("SHOT %s  caret=%d '%s' blocks=%d dirty=%s dot=%s row_dot=%s" % [_out.path_join(stem + ".png"),
			caret_line, _session.draft_line_text(caret_line) if caret_line >= 0 else "", _diff.block_count,
			_unsaved.has_any(), _panel.is_unsaved_shown(), _list.unsaved_paths()])


## The open question over the window, with a 2x crop of it.
func _shot_question(file_name: String, theme: String) -> void:
	var dialog: FormDialog = _unsaved.open_dialog()
	if dialog == null:
		printerr("resolver_edits_screenshots: no question for %s" % file_name)
		return
	var buttons: PackedStringArray = dialog.button_texts()
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var area: Rect2 = Rect2(Vector2(dialog.position), Vector2(dialog.size)).grow(8).grow_side(SIDE_TOP, 32)
	_save_crop(image, area, 2, _out.path_join(stem + "-dialog.png"))
	print("SHOT %s · %s · %s · [%s]" % [_out.path_join(stem + ".png"), dialog.title, dialog.question_text(), ", ".join(buttons)])
