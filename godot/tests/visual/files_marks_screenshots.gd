extends Node
## The change marks of the Files view (docs/FILES_VIEW.md, Change marks) in
## numbered shots, dark then light, most with a 2x crop: the marks of a file
## with a renamed word, an added block, removed lines and a re-indented block
## (3x crops of the gutter and of the strip), a mark under the mouse, each of
## those changes open, old lines selected, the menus on a change and on its
## old lines (drawn in, items printed), the text after Discard, lines removed
## at the file's top and end and around one line (3x crop), the change at the
## top open, Find's matches over the marks, another version (no marks, the same
## lane), the smallest and the largest code size, chosen added and removed
## colours, the minimum window width and Show changes' line in Changes. Each
## shot prints the changes, the open one, the caret and the first row. It
## builds a repository in `<work>` (an empty folder) and types there: launch
## with `GITBELLO_CONFIG` set to a scratch file.
## Run: godot --path godot res://tests/visual/files_marks_screenshots.tscn -- --work=<dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 20_000
const SIZE: Vector2i = Vector2i(1280, 760)
const PLAYER: String = "src/player.gd"
const EDGES: String = "src/items.gd"
const ADDED: String = "#2f81f7"
const REMOVED: String = "#d29922"

var _out: String = ""
var _step: int = 0
var _theme: String = "dark"
var _repo: String = ""
var _failed: bool = false
var _main: Main = null
var _view: WorktreeView = null
var _files: FilesView = null
var _text: DiffView = null
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("files_marks_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_repo = work.path_join("shop")
	_build_repo()
	root.gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = SIZE
	_view = _main.open_repo(_repo).active_view()
	_files = _view.files_view()
	_text = _files.panel().view()
	await _wait(func() -> bool: return _view.session.is_ready() and _view.session.change_count() == 2)
	for theme_name: String in ["dark", "light"]:
		_theme = theme_name
		_step = 0
		Actions.run_action(StringName("view.theme_" + theme_name))
		_view.show_view(WorktreeView.View.FILES)
		await _marks_shots()
		await _open_shots()
		await _edge_shots()
		await _look_shots()
		await _changes_shot()
	get_tree().quit(1 if _failed else 0)


# --- The walk ------------------------------------------------------------------

func _marks_shots() -> void:
	await _open(PLAYER)
	_text.set_scroll_offset(0.0)
	await _shot("marks")
	_crop("marks-gutter-3x", _gutter_rect(), 3)
	_crop("marks-strip-3x", _strip_rect(), 3)
	var row: int = _row_of("@export var speed")
	_hover(Vector2(3.0, _text.row_top(row) - _text.scroll_offset() + 5.0))
	await _shot("mark-under-the-mouse")
	_crop("mark-under-the-mouse-3x", _gutter_rect(), 3)
	_hover(Vector2(-1.0, -1.0))


func _open_shots() -> void:
	for entry: Array in [["@export var speed", "renamed-word-open"], ["func heal", "added-lines-open"],
			["func jump", "removed-lines-open"], ["velocity.x = move_toward", "reindented-block-open"]]:
		await _place(_line_of(entry[0]))
		_text.changes.close()
		Actions.run_action(&"files.toggle_change")
		await _shot(entry[1])
		_crop(String(entry[1]) + "-2x", _open_rect(), 2)
	_crop("reindented-block-open-strip-3x", _strip_rect(), 3)
	var bar: int = _text.changes.bar_row()
	_text.set_text_selection(Vector2i(bar + 1, 2), Vector2i(bar + 2, 12), false)
	await _shot("old-lines-selected")
	_crop("old-lines-selected-2x", _open_rect(), 2)
	await _menu("menu-on-old-lines", bar + 1)
	await _place(_line_of("velocity.x = move_toward"))
	await _menu("menu-on-a-change", _text.changes.row_of_line(_line_of("velocity.x = move_toward")))
	Actions.run_action(&"files.discard_change")
	await _wait(func() -> bool: return _text.changes.count() == 3)
	await _shot("after-discard")
	_crop("after-discard-2x", _rect_around(_text.cursor), 2)
	_press("Ctrl+Z")
	await _wait(func() -> bool: return _text.changes.count() == 4)


func _edge_shots() -> void:
	await _open(EDGES)
	await _shot("removed-at-both-ends")
	_crop("removed-at-both-ends-3x", _gutter_rect(), 3)
	await _place(0)
	Actions.run_action(&"files.toggle_change")
	await _shot("first-lines-removed-open")
	_crop("first-lines-removed-open-2x", _open_rect(), 2)
	_text.changes.close()


func _look_shots() -> void:
	await _open(PLAYER)
	_text.set_scroll_offset(0.0)
	Actions.run_action(&"diff.find")
	_text.find.field().set_text("velocity")
	await _wait(func() -> bool: return not _text.find.count_text().is_empty())
	await _shot("find-over-the-marks")
	_crop("find-over-the-marks-strip-3x", _strip_rect(), 3)
	_text.find.close()
	_files.set_version("refs/heads/release")
	await _wait(func() -> bool: return _files.version() == "refs/heads/release" and _text.changes.count() == 0)
	_text.set_scroll_offset(0.0)
	await _shot("another-version")
	_crop("another-version-gutter-3x", _gutter_rect(), 3)
	_files.set_version("")
	await _wait(func() -> bool: return _files.is_working() and _text.changes.count() == 4)
	for size: int in [9, 24]:
		ThemeManager.set_code_size(_main, size)
		await _frames(4)
		await _place(_line_of("@export var speed"))
		_text.changes.close()
		Actions.run_action(&"files.toggle_change")
		await _shot("code-size-%d" % size)
		_crop("code-size-%d-3x" % size, _gutter_rect(), 3)
	ThemeManager.set_code_size(_main, int(Core.size_limits()["code_default"]))
	_set_colors(ADDED, REMOVED)
	await _shot("chosen-colours")
	_crop("chosen-colours-3x", _gutter_rect(), 3)
	_set_colors("", "")
	root.size = root.min_size
	await _shot("minimum-width")
	root.size = SIZE
	_text.changes.close()


func _changes_shot() -> void:
	await _place(_line_of("velocity.x = move_toward"))
	Actions.run_action(&"files.show_change")
	var diff: DiffView = _view.changes().diff_view()
	await _wait(func() -> bool:
		return _view.view == WorktreeView.View.CHANGES and diff.cursor > 0 \
				and diff.line_text(diff.cursor).contains("velocity.x = move_toward"))
	await _shot("show-changes-on-the-line")


# --- Helpers -----------------------------------------------------------------------

func _open(path: String) -> void:
	_files.open_file(path, true)
	await _wait(func() -> bool:
		return _files.current_path() == path and _files.panel().shown_path() == path and _text.changes.count() > 0)


func _place(line: int) -> void:
	_text.grab_focus()
	_text.editor.claim(func() -> void: _text.editor.place(Vector2i(line, 0)))
	await _wait(func() -> bool: return _text.is_editing() and _text.editor.caret().x == line)


## The row of the first line with `text`, old lines left out.
func _row_of(text: String) -> int:
	for row: int in _text.row_count():
		if not _text.changes.is_extra(row) and _text.line_text(row).contains(text):
			return row
	printerr("files_marks_screenshots: no line with ", text)
	_failed = true
	return 0


func _line_of(text: String) -> int:
	return _text.changes.line_of_row(_row_of(text))


func _hover(at: Vector2) -> void:
	var event: InputEventMouseMotion = InputEventMouseMotion.new()
	event.position = at
	_text._gui_input(event)


## The menu a right-click on `row`'s text opens.
func _menu(name_text: String, row: int) -> void:
	var press: InputEventMouseButton = InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_RIGHT
	press.pressed = true
	press.position = _text.text_position(row, 6)
	_text._gui_input(press)
	await _shot(name_text)
	var menu: ActionMenu = _find(root, func(node: Node) -> bool:
		return node is ActionMenu and (node as ActionMenu).visible) as ActionMenu
	if menu == null:
		printerr("files_marks_screenshots: no menu open for ", name_text)
		_failed = true
		return
	_crop(name_text + "-2x", Rect2i(menu.position, menu.size).grow(4), 2)
	print("  items: ", menu.labels(true))
	menu.hide()
	await _frames(3)


func _set_colors(added: String, removed: String) -> void:
	var settings: SettingsWindow = _main.settings_window()
	for entry: Array in [[&"added_color", added], [&"removed_color", removed]]:
		var key: StringName = entry[0]
		if String(entry[1]).is_empty():
			settings.get_revert_button(key).pressed.emit()
		else:
			var picker: ColorPickerButton = settings.get_control(key) as ColorPickerButton
			picker.color = Color(String(entry[1]))
			picker.color_changed.emit(picker.color)


func _gutter_rect() -> Rect2i:
	var rect: Rect2 = _text.get_global_rect()
	return Rect2i(Rect2(rect.position, Vector2(260.0, minf(rect.size.y, 420.0))))


func _strip_rect() -> Rect2i:
	var rect: Rect2 = _text.get_global_rect()
	return Rect2i(Rect2(rect.end.x - 130.0, rect.position.y, 130.0, minf(rect.size.y, 420.0)))


func _open_rect() -> Rect2i:
	return _rect_around(_text.changes.bar_row() + 3)


func _rect_around(row: int) -> Rect2i:
	var rect: Rect2 = _text.get_global_rect()
	var top: float = rect.position.y + _text.row_top(row) - _text.scroll_offset() - 110.0
	return Rect2i(Rect2(rect.position.x, maxf(top, rect.position.y), rect.size.x, 240.0))


func _press(shortcut: String) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	event.physical_keycode = event.keycode
	root.push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	root.push_input(release)


func _shot(name_text: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	root.get_texture().get_image().save_png(_out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text]))
	print("%02d %s %s: %d changes, open %d, caret %s, first row %d" % [_step, _theme, name_text, _text.changes.count(),
			_text.changes.open_index(), str(_text.editor.caret()) if _text.is_editing() else "-", _text.first_visible_row()])


## Part of the last shot, `times` as large.
func _crop(name_text: String, rect: Rect2i, times: int) -> void:
	var image: Image = root.get_texture().get_image()
	var clip: Rect2i = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if clip.size.x <= 0 or clip.size.y <= 0:
		return
	var crop: Image = image.get_region(clip)
	crop.resize(clip.size.x * times, clip.size.y * times, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text]))


func _find(from: Node, matches: Callable) -> Node:
	if bool(matches.call(from)):
		return from
	for child: Node in from.get_children(true):
		var found: Node = _find(child, matches)
		if found != null:
			return found
	return null


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _wait(predicate: Callable) -> bool:
	# After a failure the rest is only worth a quick look.
	var deadline: int = Time.get_ticks_msec() + (2_000 if _failed else WAIT_MS)
	while not bool(predicate.call()):
		if Time.get_ticks_msec() > deadline:
			printerr("files_marks_screenshots: timed out after shot %d (%s)" % [_step, _theme])
			print_stack()
			_failed = true
			return false
		await get_tree().process_frame
	return true


func _player(changed: bool) -> String:
	var speed: String = "speed" if changed else "velocity_max"
	var out: String = "extends CharacterBody2D\n## The player: moves, jumps and collects coins.\n\n"
	out += "@export var %s: float = 220.0\nconst JUMP: float = -420.0\n\nvar coins: int = 0\nvar health: int = 3\n\n\n" % speed
	if changed:
		out += "## Restores some health, never above the most.\nfunc heal(amount: int) -> void:\n\thealth = mini(health + amount, 5)\n\n\n"
	out += "func collect(value: int) -> void:\n\tcoins += value\n\n\n"
	if not changed:
		out += "## Not used since the shop.\nfunc drop(value: int) -> void:\n\tcoins -= value\n\n\n"
	out += "func jump() -> void:\n\tif is_on_floor():\n\t\tvelocity.y = JUMP\n\n\n"
	out += "func _physics_process(delta: float) -> void:\n\tvelocity += get_gravity() * delta\n"
	if changed:
		out += "\tif health > 0:\n\t\tvar axis: float = Input.get_axis(\"left\", \"right\")\n\t\tvelocity.x = move_toward(velocity.x, axis * 220.0, 40.0)\n"
	else:
		out += "\tvar axis: float = Input.get_axis(\"left\", \"right\")\n\tvelocity.x = move_toward(velocity.x, axis * 220.0, 40.0)\n"
	out += "\tmove_and_slide()\n"
	for index: int in 14:
		out += "\n\nfunc step_%d() -> void:\n\tcoins += %d\n" % [index, index]
	return out


func _items(from: int, to: int, without: Array[int]) -> String:
	var out: String = ""
	for index: int in range(from, to + 1):
		if index not in without:
			out += "const ITEM_%d: String = \"item %d\"\n" % [index, index]
	return out


func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_write(PLAYER, _player(false))
	_write(EDGES, _items(1, 12, []))
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Add the player"])
	_git(["branch", "release"])
	_write(PLAYER, _player(true))
	# The first two and the last one gone, and those around ITEM_6.
	_write(EDGES, _items(1, 12, [1, 2, 5, 7, 12]))


func _write(path: String, text: String) -> void:
	var full: String = _repo.path_join(path)
	DirAccess.make_dir_recursive_absolute(full.get_base_dir())
	var file: FileAccess = FileAccess.open(full, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(args: Array) -> String:
	var full: PackedStringArray = PackedStringArray(["-C", _repo, "-c", "user.name=Ada Rossi", "-c",
			"user.email=ada@example.com", "-c", "core.autocrlf=false"])
	full.append_array(PackedStringArray(args))
	var output: Array = []
	if OS.execute("git", full, output, true) != 0:
		printerr("files_marks_screenshots: git %s failed: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
