extends Node
## Numbered shots of a launch (docs/STARTUP.md), each with a 2x crop of the top
## rows: the loading shell `Boot` draws with three saved tabs (the second
## shown), the real window just after the swap (the tabs pending with their
## spinners) and every tab open, dark then light; then the shell with no saved
## tabs. Each launch runs in a process of its own, as a real one does (this
## script starts them: `--pass=`); each shot prints the tabs (title, shown,
## pending or open) and their rects, so the shell's and the window's can be
## compared. It saves the tabs and the theme: launch with `GITBELLO_CONFIG` set
## to a scratch file. Read-only on the repositories.
##
##   --repos=<a>;<b>;<c> (CLI fixture repos) --out=<dir>
##
## A repository can be an `ssh://<name>.standin/…` URL with
## `GITBELLO_SSH_STANDIN=1` set (docs/SSH.md): `offline.standin` as the second
## one shoots a launch whose shown tab's host can't be reached.
##
## Nothing here names `Main`: loading main.gd on this thread while `Boot` loads
## main.tscn on another stalls the launch.

const WAIT_MS: int = 30_000
const SCENE: String = "res://tests/visual/startup_screenshots.tscn"
## Each launch: its theme, whether it has the saved tabs, its first shot's number.
const PASSES: Array[Array] = [["dark", true, 1], ["light", true, 4], ["dark", false, 7]]

var _out: String = ""
var _step: int = 0


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repos: PackedStringArray = PackedStringArray()
	var pass_index: int = -1
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repos="):
			repos = arg.trim_prefix("--repos=").split(";", false)
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--pass="):
			pass_index = int(arg.trim_prefix("--pass="))
	if repos.size() != 3 or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("startup_screenshots: pass --repos=<a>;<b>;<c> --out=<dir> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	if pass_index < 0:
		get_tree().quit(_run_passes())
		return
	var setup: Array = PASSES[pass_index]
	_step = int(setup[2]) - 1
	await _launch(String(setup[0]), repos if bool(setup[1]) else PackedStringArray())


## Runs each launch in a process of its own; the exit code of the first that
## fails, else 0.
func _run_passes() -> int:
	DirAccess.make_dir_recursive_absolute(_out)
	var args: PackedStringArray = OS.get_cmdline_user_args()
	for i: int in PASSES.size():
		var output: Array = []
		var code: int = OS.execute(OS.get_executable_path(), PackedStringArray([
				"--path", ProjectSettings.globalize_path("res://"), SCENE, "--"]) + args
				+ PackedStringArray(["--pass=%d" % i]), output, true)
		for text: Variant in output:
			for line: String in String(text).split("\n"):
				if line.begins_with("SHOT") or line.begins_with("  ") or line.contains("ERROR") \
						or line.contains("startup_screenshots"):
					print(line)
		if code != 0:
			printerr("startup_screenshots: pass %d exited with %d" % [i, code])
			return code
	return 0


func _launch(theme: String, repos: PackedStringArray) -> void:
	var tabs: Array[Dictionary] = []
	for repo: String in repos:
		tabs.append({"path": repo})
	Core.set_theme_choice(theme)
	Core.save_tabs(tabs, 1 if not tabs.is_empty() else -1)
	var boot: Boot = (load("res://app/main/boot.tscn") as PackedScene).instantiate() as Boot
	add_child(boot)
	# This script swaps to main.tscn itself, so it can shoot in between (ready
	# turns processing on).
	boot.set_process(false)
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	await _shot("shell-%s%s" % ["no-tabs-" if tabs.is_empty() else "", theme], boot)
	# Quitting while the load runs crashes.
	while ResourceLoader.load_threaded_get_status(Boot.MAIN_SCENE) == ResourceLoader.THREAD_LOAD_IN_PROGRESS:
		await get_tree().process_frame
	var scene: PackedScene = ResourceLoader.load_threaded_get(Boot.MAIN_SCENE) as PackedScene
	if tabs.is_empty():
		get_tree().quit()
		return
	boot.queue_free()
	var main: Node = scene.instantiate()
	add_child(main)
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	await RenderingServer.frame_post_draw
	await _shot("window-%s" % theme, main, true)
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while true:
		var page: Node = main.call(&"current_page") as Node
		if (main.get(&"_pending") as Array).is_empty() and page != null \
				and ((page.get(&"session") as RepoSession).is_ready() or not String(page.call(&"disconnected_host")).is_empty()):
			break
		if Time.get_ticks_msec() > deadline:
			printerr("startup_screenshots: timed out waiting for the tabs")
			get_tree().quit(1)
			return
		await get_tree().process_frame
	await _shot("tabs-open-%s" % theme, main)
	Core.set_theme_choice("dark")
	get_tree().quit()


func _shot(shot_name: String, root: Node, now: bool = false) -> void:
	if not now:
		for i: int in 20:
			await get_tree().process_frame
		await RenderingServer.frame_post_draw
	_step += 1
	var image: Image = get_viewport().get_texture().get_image()
	image.save_png(_out.path_join("%02d-%s.png" % [_step, shot_name]))
	var rect: Rect2i = Rect2i(0, 0, mini(image.get_width(), 900), mini(image.get_height(), 110))
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * 2, rect.size.y * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-crop.png" % [_step, shot_name]))
	print("SHOT %02d %s  window: %s" % [_step, shot_name, get_window().title])
	var bars: Array[Node] = root.find_children("*", "RepoTabBar", true, false)
	if bars.is_empty() or not (bars[0] as RepoTabBar).is_visible_in_tree():
		print("  no tabs")
		return
	var bar: RepoTabBar = bars[0] as RepoTabBar
	var is_main: bool = root.has_method(&"current_page")
	for i: int in bar.tab_count:
		var state: String = ""
		if is_main:
			state = "pending" if root.call(&"_node_at", i) is PendingTab else "open"
		print("  tab %d %s%s %s %s" % [i, bar.get_tab_title(i), " (shown)" if i == bar.current_tab else "",
				state, bar.get_tab_rect(i)])
