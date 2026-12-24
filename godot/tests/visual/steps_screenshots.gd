extends Node
## Back and Forward (docs/UX.md) in numbered shots, dark then light: a walk
## over a diff in Changes, a file in Files, a commit in History, a blame, a
## comparison, a search, a shelf and another worktree's file, then the same
## places on the way Back; each prints how much of the picture differs from
## the one before leaving. Then the View menu (drawn in) in the
## middle of the list and with nowhere to go, its items printed. It builds its
## repository in `<work>` (an empty folder): launch windowed with
## `GITBELLO_CONFIG` set to a scratch file.
## Run: godot --path godot res://tests/visual/steps_screenshots.tscn -- --work=<dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const SIZE: Vector2i = Vector2i(1280, 760)

var _out: String = ""
var _step: int = 0
var _theme: String = "dark"
var _repo: String = ""
var _linked: String = ""
var _first: String = ""
var _head: String = ""
var _main: Main = null
var _page: RepoTab = null
## The walk's places: `[name, picture, spot]`.
var _places: Array[Array] = []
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
		printerr("steps_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_repo = work.path_join("dungeon")
	_linked = work.path_join("dungeon-keys")
	_build_repo()
	root.gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = SIZE
	for theme_name: String in ["dark", "light"]:
		_theme = theme_name
		Actions.run_action(StringName("view.theme_" + theme_name))
		if _main.tab_count() > 0:
			_main.close_tab(0)
		await _frames(3)
		_page = _main.open_repo(_repo)
		await _wait(func() -> bool:
			return _page.session.is_ready() and _page.session.change_count() > 0 and not _page.session.shelves().is_empty())
		await _walk()
		await _back()
	get_tree().quit(0)


func _walk() -> void:
	_places.clear()
	var view: WorktreeView = _page.active_view()
	view.show_view(WorktreeView.View.CHANGES)
	view.changes().reveal_path("src/player.gd")
	var diff: DiffView = view.changes().diff_view()
	await _wait(func() -> bool: return _row_of(diff, "door.open(key)") >= 0)
	diff.grab_focus()
	diff.select_only(_row_of(diff, "door.open(key)"))
	await _place("changes")
	view.open_in_files("src/door.gd", "", 60)
	await _wait(func() -> bool: return view.files_view().panel().view().cursor == 59)
	await _place("files")
	view.show_in_history(_head, true, "src/player.gd")
	var details: CommitDetails = view.history().details()
	await _wait(func() -> bool:
		return details.commit_oid() == _head and details.shown_file() == "src/player.gd" and details.shown_view().row_count() > 0)
	details.shown_view().select_only(4)
	await _place("history")
	view.open_file_history("src/door.gd", "", "", 30)
	await _wait(func() -> bool: return view.file_view().blame_view().is_visible_in_tree() \
			and view.file_view().blame_view().cursor == 30)
	await _place("blame")
	view.open_compare(_first, "main", false)
	await _wait(func() -> bool: return view.compare().shown_view().row_count() > 0)
	await _place("compare")
	view.open_search("open", {}, PackedStringArray(["src/"]))
	await _wait(func() -> bool: return view.search().has_matches() and view.search().preview().row_count() > 0)
	await _place("search")
	view.show_view(WorktreeView.View.SHELVES)
	await _wait(func() -> bool: return view.focused_diff() != null and view.focused_diff().row_count() > 0)
	await _place("shelves")
	_page.show_worktree(_linked)
	var other: WorktreeView = _page.active_view()
	await _wait(func() -> bool: return other.session.is_ready() and other.focused_diff() != null \
			and other.focused_diff().row_count() > 0)
	other.open_in_files("src/key.gd")
	await _wait(func() -> bool: return other.files_view().panel().view().row_count() > 0)
	await _place("other-worktree")
	view.close_compare()
	view.close_search()


func _back() -> void:
	# The view the other worktree opened with comes first.
	Actions.run_action(&"nav.back")
	await _settled()
	for i: int in range(_places.size() - 2, -1, -1):
		Actions.run_action(&"nav.back")
		await _settled()
		var spot: Dictionary = _page.active_view().places.spot()
		var image: Image = await _shot("back-to-" + String(_places[i][0]))
		print("  %s, %.2f%% of the picture differs" % ["the same place" if spot == _places[i][2] else "ANOTHER PLACE",
				_difference(image, _places[i][1])])
		if i == 3:
			await _menu_shot("view-menu")
	print("  back enabled: ", Actions.is_enabled(&"nav.back"))
	await _menu_shot("view-menu-at-the-start")


func _place(place: String) -> void:
	await _frames(40)
	_places.append([place, await _shot(place), _page.active_view().places.spot()])


func _settled() -> void:
	await _wait(func() -> bool: return _page.active_view().places.has_settled())
	await _frames(40)


## How much of `now` differs visibly from `before`, in percent.
func _difference(now: Image, before: Image) -> float:
	var different: int = 0
	var all: int = 0
	for y: int in range(0, now.get_height(), 2):
		for x: int in range(0, now.get_width(), 2):
			all += 1
			var a: Color = now.get_pixel(x, y)
			var b: Color = before.get_pixel(x, y)
			if absf(a.r - b.r) + absf(a.g - b.g) + absf(a.b - b.b) > 0.1:
				different += 1
	return 100.0 * different / all


func _menu_shot(shot_name: String) -> void:
	var bar: AppMenuBar = _main.menu_bar()
	print("  MENU ", bar.labels("View"))
	var menu: ActionMenu = bar.menu("View")
	menu.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(88, int(bar.size.y)), Vector2i.ZERO))
	await _shot(shot_name)
	menu.hide()


func _shot(shot_name: String) -> Image:
	await _frames(12)
	_step += 1
	var image: Image = root.get_texture().get_image()
	var path: String = _out.path_join("%02d-%s-%s.png" % [_step, shot_name, _theme])
	image.save_png(path)
	print("SHOT ", path)
	var spot: Dictionary = _page.active_view().places.spot()
	print("  ", String(spot.get("worktree", "")).get_file(), " ", spot.get("view", ""), " ", spot.get("key", ""))
	return image


func _row_of(diff: DiffView, text: String) -> int:
	for row: int in diff.row_count():
		if diff.line_text(row).contains(text):
			return row
	return -1


func _frames(count: int) -> void:
	for i: int in count:
		await get_tree().process_frame


func _wait(condition: Callable) -> void:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not condition.call():
		if Time.get_ticks_msec() > deadline:
			printerr("steps_screenshots: timed out after shot %d" % _step)
			get_tree().quit(1)
			return
		await get_tree().process_frame


func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo.path_join("src"))
	_git(["init", "-q", "-b", "main"])
	_git(["config", "user.name", "Ada Rossi"])
	_git(["config", "user.email", "ada@example.com"])
	var door: String = "class_name Door\nextends Node2D\n\n\nfunc open(key: Key) -> bool:\n\treturn key.fits(self)\n"
	for i: int in 30:
		door += "\n\nfunc hinge_%d() -> void:\n\tturn(%d)\n" % [i, i * 3]
	var player: String = "class_name Player\nextends Node2D\n\nvar door: Door = null\n\n\nfunc move(key: Key) -> void:\n\tpass\n"
	_write("src/door.gd", door)
	_write("src/player.gd", player)
	_write("src/key.gd", "class_name Key\nextends Resource\n\n\nfunc fits(_door: Door) -> bool:\n\treturn true\n")
	_git(["add", "."])
	_git(["commit", "-q", "-m", "Add the player, doors and keys"])
	_first = _git(["rev-parse", "HEAD"])
	_write("src/door.gd", door.replace("turn(9)", "turn(90)").replace("turn(15)", "turn(150)"))
	_write("src/player.gd", player.replace("\tpass", "\tif door != null:\n\t\tpass"))
	_git(["commit", "-q", "-a", "-m", "Look for a door before moving"])
	_head = _git(["rev-parse", "HEAD"])
	_write("src/key.gd", "class_name Key\nextends Resource\n\n\nfunc fits(_door: Door) -> bool:\n\treturn false\n")
	_git(["stash", "push", "-q", "-m", "Keys that never fit"])
	_write("src/player.gd", player.replace("\tpass", "\tif door != null:\n\t\tdoor.open(key)"))
	_git(["worktree", "add", "-q", "-b", "keys", _linked])


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", _repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
