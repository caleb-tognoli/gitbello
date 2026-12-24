extends Node
## Builds a repository in --work and captures Find definition and Find uses
## in numbered shots, dark then light, each with a 2x crop: the name under
## the mouse marked while Ctrl is held, the Definitions tab a Ctrl+click
## opens under the Changes diff (three definitions, best first), another one
## selected, a row's menu (drawn in), a name followed from the code (Back in
## the line above the matches) and back again, Ctrl over the name shown (not
## marked) and over another in that code, the definition Enter opens in Files
## and Changes again after Alt+Left, a removed line's name looked up in HEAD, a
## name without a definition, a commit's in History, the diff's menu (drawn
## in), the tab beside Line history's, Find uses' results in Search, a local
## variable under the blame, then the tab at the minimum window width. Each
## shot prints the details, the rows and the code's first lines. Pass
## --work=<empty dir> --out=<directory> and launch windowed with
## GITBELLO_CONFIG set to a scratch file.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const WIDE: Vector2i = Vector2i(1400, 860)
const FILE: String = "src/game/player.gd"
const PLAYER: String = """class_name Player
extends Node2D
## The player on the map.

const STEP: float = 16.0

var health: int = 3
var door: Door = null


## Moves one step in `direction` and opens what is there.
func move(direction: Vector2) -> void:
	var target: Vector2 = position + direction * STEP
	if door != null and door.position == target:
		old_open(door)
	position = target
"""
const DOOR: String = """class_name Door
extends Node2D
## A door a key opens.

var is_open: bool = false


## Opens the door when `key` fits its lock,
## and plays the sound of the hinges.
func open(key: Key) -> bool:
	if key == null or not key.fits(self):
		return false
	is_open = true
	play_sound("hinges")
	return true


func play_sound(sound: String) -> void:
	print(sound)
"""
const CHEST: String = """class_name Chest
extends Node2D


func open(_key: Key) -> bool:
	return true
"""
const KEY: String = """class_name Key
extends Resource

@export var teeth: int = 4


## Whether this key turns in `door`.
func fits(door: Door) -> bool:
	return door.get_instance_id() % teeth == 0
"""
const TOOL: String = """import sys


def open(path):
    \"\"\"Reads a level.\"\"\"
    with sys.stdin as level:
        return level.read(), path
"""

var _out: String = ""
var _step: int = 1
var _page: RepoTab = null
var _worktree: WorktreeView = null
var _session: RepoSession = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty():
		printerr("definitions_screenshots: pass --work=<empty dir> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("dungeon")
	_build(repo)
	get_window().size = WIDE
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	_page = main.open_repo(repo)
	_session = _page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() == 1):
		return
	_worktree = _page.active_view()
	Core.set_changes_all_files(false)
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		for part: Callable in [_shoot_changes, _shoot_history, _shoot_uses, _shoot_blame, _shoot_narrow]:
			if not await part.call(mode):
				return
	get_tree().quit(0)


func _shoot_changes(mode: String) -> bool:
	var diff: DiffView = await _changes_diff()
	if diff == null:
		return false
	# Ctrl over the call.
	var row: int = _row_of(diff, "door.open(key)")
	for frame: int in 30:
		await get_tree().process_frame
	_point(diff, row, "open(")
	await _shot("marked-%s" % mode, [], [], diff.get_global_rect())
	_click(diff, row, "open(")
	if not await _found():
		return false
	await _shot("definitions-%s" % mode)
	var tab: DefinitionsTab = _worktree.definitions_tab()
	tab.list().select_only(1)
	await _shot("second-%s" % mode)
	var at: Vector2 = Vector2(150.0, tab.list().row_height() * 0.6)
	tab.list().select_only(0)
	tab.list().context_menu_requested.emit(0, at)
	print("  MENU ", tab.menu().labels(true))
	await _shot("row-menu-%s" % mode, [tab.menu()], [tab.list().get_global_rect().position + at])
	tab.menu().hide()
	# A name in the other one's code, and back.
	tab.list().select_only(1)
	if not await _wait(func() -> bool: return _row_of(tab.code(), "play_sound(") >= 0):
		return false
	tab.code().grab_focus()
	_click(tab.code(), _row_of(tab.code(), "play_sound("), "play_sound")
	if not await _found():
		return false
	await _shot("followed-%s" % mode)
	Actions.run_action(&"definition.back")
	diff.grab_focus()
	await _shot("back-%s" % mode)
	if not await _shoot_open_in_files(tab, mode):
		return false
	_click(diff, _row_of(diff, "old_open(door)"), "door)")
	if not await _found():
		return false
	await _shot("removed-line-%s" % mode)
	_click(diff, _row_of(diff, "old_open(door)"), "old_open")
	if not await _found():
		return false
	await _shot("none-%s" % mode)
	diff.select_only(row)
	_menu_at(diff, row, "open(")
	var menu: ActionMenu = _worktree.changes().context_menu()
	print("  MENU ", menu.labels(true))
	await _shot("diff-menu-%s" % mode, [menu], [diff.get_global_rect().position + diff.text_position(row, 20)])
	menu.hide()
	diff.select_only(row)
	diff.grab_focus()
	Actions.run_action(&"line_history.open")
	await _shot("beside-line-history-%s" % mode)
	_close()
	return true


func _shoot_open_in_files(tab: DefinitionsTab, mode: String) -> bool:
	tab.list().select_only(1)
	var code: DiffView = tab.code()
	if not await _wait(func() -> bool: return _row_of(code, "func open(key") >= 0):
		return false
	_point(code, _row_of(code, "func open(key"), "open(")
	print("  MARKED ", code.marked_name())
	await _shot("shown-name-%s" % mode)
	_point(code, _row_of(code, "key.fits("), "fits(")
	print("  MARKED ", code.marked_name())
	await _shot("other-name-%s" % mode)
	tab.list().grab_focus()
	tab.list().row_activated.emit(1)
	var files: FilesView = _worktree.files_view()
	if not await _wait(func() -> bool:
			return files.current_path().ends_with("door.gd") and files.panel().view().cursor > 0):
		return false
	print("  CARET ", files.panel().view().caret_name())
	await _shot("in-files-%s" % mode, [], [], files.panel().get_global_rect())
	Actions.run_action(&"nav.back")
	if not await _wait(func() -> bool: return _worktree.places.has_settled() and tab.list().has_focus()):
		return false
	print("  VIEW ", WorktreeView.VIEW_IDS[_worktree.view])
	await _shot("back-from-files-%s" % mode)
	_worktree.close_files()
	return true


func _shoot_history(mode: String) -> bool:
	_page.show_view(WorktreeView.View.HISTORY)
	_worktree.history().reveal_commit(String(_session.status().get("oid", "")), true, FILE)
	var details: CommitDetails = _worktree.history().details()
	if not await _wait(func() -> bool:
			return details.shown_view() != null and _row_of(details.shown_view(), "extends Node2D") >= 0):
		return false
	var diff: DiffView = details.shown_view()
	_click(diff, _row_of(diff, "var door: Door"), "Door")
	if not await _found():
		return false
	await _shot("history-%s" % mode)
	_close()
	return true


func _shoot_uses(mode: String) -> bool:
	var diff: DiffView = await _changes_diff()
	if diff == null:
		return false
	var row: int = _row_of(diff, "door.open(key)")
	var column: int = diff.line_text(row).find("open(") + 1
	diff.set_text_selection(Vector2i(row, column), Vector2i(row, column), false)
	diff.grab_focus()
	Actions.run_action(&"definition.uses")
	var search: SearchView = _worktree.search()
	if not await _wait(func() -> bool: return search.has_matches() and search.preview().row_count() > 0):
		return false
	await _shot("uses-%s" % mode)
	_worktree.close_search()
	return true


func _shoot_blame(mode: String) -> bool:
	_worktree.open_file_history(FILE)
	var blame: BlameView = _worktree.file_view().blame_view()
	if not await _wait(func() -> bool:
			return blame.visible and String(_session.blame_info().get("state", "")) == "done" \
					and _row_of(blame, "== target") >= 0):
		return false
	_click(blame, _row_of(blame, "== target"), "target")
	if not await _found():
		return false
	await _shot("blame-local-%s" % mode)
	_close()
	_worktree.close_file_history()
	return true


func _shoot_narrow(mode: String) -> bool:
	get_window().size = Vector2i(get_window().min_size)
	var diff: DiffView = await _changes_diff()
	if diff == null:
		return false
	for frame: int in 30:
		await get_tree().process_frame
	_click(diff, _row_of(diff, "door.open(key)"), "open(")
	if not await _found():
		return false
	await _shot("narrow-%s" % mode)
	_close()
	get_window().size = WIDE
	return true


func _changes_diff() -> DiffView:
	_page.show_view(WorktreeView.View.CHANGES)
	_worktree.changes().reveal_path(FILE)
	var loaded: bool = await _wait(func() -> bool:
		var panel: DiffPanel = _worktree.changes().shown_diff_panel()
		return panel != null and _row_of(panel.view(), "door.open(key)") >= 0)
	return _worktree.changes().shown_diff_panel().view() if loaded else null


func _close() -> void:
	var panel: BottomPanel = _worktree.panel_of(_page.view)
	for id: StringName in panel.open_contents():
		panel.close_content(id)


func _found() -> bool:
	return await _wait(func() -> bool:
		var tab: DefinitionsTab = _worktree.definitions_tab()
		return tab != null and bool(tab.info()["open"]) and not bool(tab.info()["loading"]))


func _row_of(diff: DiffView, text: String) -> int:
	for row: int in diff.row_count():
		if diff.line_text(row).contains(text):
			return row
	return -1


func _at(diff: DiffView, row: int, word: String) -> Vector2:
	return diff.text_position(row, diff.line_text(row).find(word) + 1)


func _point(diff: DiffView, row: int, word: String) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.ctrl_pressed = true
	motion.position = _at(diff, row, word)
	diff._gui_input(motion)


func _click(diff: DiffView, row: int, word: String) -> void:
	diff.scroll_to_row(row)
	_press(diff, MOUSE_BUTTON_LEFT, _at(diff, row, word), true)


func _menu_at(diff: DiffView, row: int, word: String) -> void:
	_press(diff, MOUSE_BUTTON_RIGHT, _at(diff, row, word), false)


func _press(diff: DiffView, button: MouseButton, at: Vector2, ctrl: bool) -> void:
	var press: InputEventMouseButton = InputEventMouseButton.new()
	press.button_index = button
	press.pressed = true
	press.ctrl_pressed = ctrl
	press.position = at
	diff._gui_input(press)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("definitions_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## Saves the window with `popups` drawn in at `spots`, and `area` (the panel
## unless given) alone at 2x as `-2x`. Prints what the tab shows.
func _shot(file_name: String, popups: Array = [], spots: Array = [], area: Rect2 = Rect2()) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	for index: int in popups.size():
		var popup: Window = popups[index]
		if not popup.visible:
			printerr("definitions_screenshots: %s: a popup did not open" % file_name)
			continue
		var part: Image = popup.get_texture().get_image()
		part.convert(image.get_format())
		var spot: Vector2i = Vector2i(spots[index] as Vector2)
		spot.x = clampi(spot.x, 0, maxi(0, image.get_width() - part.get_width()))
		spot.y = clampi(spot.y, 0, maxi(0, image.get_height() - part.get_height()))
		image.blend_rect(part, Rect2i(Vector2i.ZERO, part.get_size()), spot)
	var tab: DefinitionsTab = _worktree.definitions_tab()
	if tab != null:
		if not area.has_area():
			area = _worktree.panel_of(_page.view).get_global_rect()
		print("  DETAILS %s | back %s | empty %s" % [tab.header_text(), tab.can_go_back(),
				tab.empty_state().title() if tab.empty_state().visible else "-"])
		for index: int in tab.list().row_count():
			var data: Dictionary = tab.list().row(index)
			print("  %s %s:%d %s | %s" % ["*" if tab.list().cursor == index else " ", data["path"], data["line"],
					data["kind"], DefinitionsList.place(data)])
		for index: int in mini(3, tab.code().row_count()):
			print("    ", tab.code().line_text(index))
	if area.has_area():
		var crop: Image = image.get_region(Rect2i(area))
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join("%02d-%s-2x.png" % [_step, file_name]))
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)


func _build(repo: String) -> void:
	for file: Array in [[FILE, PLAYER], ["src/game/door.gd", DOOR], ["src/game/chest.gd", CHEST],
			["src/items/key.gd", KEY], ["tools/levels.py", TOOL]]:
		_write(repo.path_join(String(file[0])), String(file[1]))
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Ada Rossi", "-c", "user.email=ada@example.com", "commit", "-q", "-m",
			"Add the player, doors and chests"])
	_write(repo.path_join(FILE), PLAYER.replace("func move(direction: Vector2) -> void:",
			"func move(direction: Vector2, key: Key = null) -> void:").replace("old_open(door)", "door.open(key)"))


static func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
