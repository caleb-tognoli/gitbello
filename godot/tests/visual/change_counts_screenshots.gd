extends Node
## The diff header's counts in numbered shots, dark then light, each with a
## 2x crop of the header: a code file (lines alone), a re-wrapped Markdown
## paragraph (lines and words), a file on all three lists, a file counting
## words only, an estimate (`~`), the file on all three lists at the
## minimum window width and History's first file there (the words giving
## way); then Settings → Diff. Each shot prints the counts
## and their tooltip (headless shots show no tooltips). Pass --repo=<repo
## built by tests/visual/change_counts_prep.sh <new dir>> --out=<directory>,
## with GITBELLO_CONFIG set to a scratch config, and launch windowed.
## Read-only on the repository; it saves the count lists and the text mode.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
## The files in shot order with each shot's name.
const FILES: Array[Array] = [
	["src/main.rs", "code"],
	["docs/guide.md", "rewrapped"],
	["notes/todo.txt", "all-three"],
	["book/ch1.tex", "words-only"],
	["big.md", "estimate"],
]

var _out: String = ""
var _step: int = 1


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	var args: Dictionary[String, String] = {}
	for arg: String in OS.get_cmdline_user_args():
		var parts: PackedStringArray = arg.trim_prefix("--").split("=", true, 1)
		if parts.size() == 2:
			args[parts[0]] = parts[1]
	if not args.has("repo") or not args.has("out"):
		printerr("change_counts_screenshots: pass --repo --out")
		get_tree().quit(2)
		return
	_out = args["out"]
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	Core.set_diff_mode("text", "unified")
	var error: String = Core.set_settings({
		"count_lines": PackedStringArray(["*", "!*.tex"]),
		"count_chars": PackedStringArray(["notes/"]),
	})
	if not error.is_empty():
		printerr("change_counts_screenshots: ", error)
		get_tree().quit(1)
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(args["repo"])
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() >= FILES.size()):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var panel: DiffPanel = changes.diff_panel()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		var suffix: String = "" if theme == "dark" else "-light"
		for entry: Array in FILES:
			if not await _select(changes, panel, String(entry[0])):
				return
			await _shot(String(entry[1]) + suffix, panel)
		# The narrowest window, on the file with every count.
		var size: Vector2i = get_window().size
		get_window().size = get_window().min_size
		if not await _select(changes, panel, "notes/todo.txt"):
			return
		await _shot("narrow" + suffix, panel)
		# History's narrower diff: the groups after the lines give way.
		page.show_view(WorktreeView.View.HISTORY)
		var history_panel: DiffPanel = page.history().details().diff_panel()
		if not await _wait(func() -> bool:
				return String(history_panel._info.get("state", "")) == "ready" and history_panel.counts_text() != ""):
			return
		await _shot("history-narrow" + suffix, history_panel)
		page.show_view(WorktreeView.View.CHANGES)
		get_window().size = size
		# Settings → Diff with the lists the script set.
		var settings: SettingsWindow = main.settings_window()
		Actions.run_action(&"app.settings")
		settings.show_category("Diff")
		await _window_shot("settings" + suffix, settings)
		settings.hide()
	Actions.run_action(&"view.theme_dark")
	Core.set_settings({
		"count_lines": PackedStringArray(["*"]),
		"count_chars": PackedStringArray(),
	})
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Selects `path` in Changes and waits for its diff's counts.
func _select(changes: ChangesView, panel: DiffPanel, path: String) -> bool:
	var list: ChangeList = changes.list()
	if not await _wait(func() -> bool: return _row(list, path) >= 0):
		return false
	list.grab_focus()
	list.select_only(_row(list, path))
	return await _wait(func() -> bool:
		return String(panel._info.get("path", "")) == path and String(panel._info.get("state", "")) == "ready")


func _row(list: ChangeList, path: String) -> int:
	for i: int in list.row_count():
		if list.path_at(i) == path:
			return i
	return -1


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("change_counts_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, then a 2x crop of the diff header; prints the counts and
## their tooltip.
func _shot(file_name: String, panel: DiffPanel) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	image.save_png(path)
	print("SHOT ", path)
	var header: Control = panel.find_child("DiffHeaderPanel", true, false) as Control
	var ui_scale: float = get_window().content_scale_factor
	var rect: Rect2 = header.get_global_rect()
	var pixels: Rect2i = Rect2i(Vector2i((rect.position * ui_scale).round()), Vector2i((rect.size * ui_scale).round()))
	var crop: Image = image.get_region(pixels.intersection(Rect2i(Vector2i.ZERO, image.get_size())))
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	var crop_path: String = _out.path_join("%02d-%s-header.png" % [_step, file_name])
	crop.save_png(crop_path)
	print("SHOT ", crop_path)
	var counts: Control = panel.find_child("Counts", true, false) as Control
	print("%s counts: %s" % [file_name, panel.counts_text()])
	print("%s tooltip: %s" % [file_name, counts.tooltip_text.replace("\n", " / ")])
	_step += 1


func _window_shot(file_name: String, window: SettingsWindow) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	window.get_texture().get_image().save_png(path)
	print("SHOT ", path)
	for key: StringName in [&"count_lines", &"count_words", &"count_chars"]:
		var chips: PatternChips = window.get_control(key) as PatternChips
		print("%s %s: %s" % [file_name, key, ", ".join(chips.pattern_texts())])
	_step += 1
