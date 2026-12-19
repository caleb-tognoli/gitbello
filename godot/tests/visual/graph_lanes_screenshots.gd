extends Node
## History's graph lanes in numbered shots, dark then light, each with a 3x
## crop of the graph, scrolled to its widest stretch: a history ten topics wide at the default Graph lanes
## (12, nothing folded), Settings → Interface with Graph lanes set to 4, the
## same history at 4 (lanes past them folded into one grey dashed lane, the
## commits in them hollow dots on it), and at the minimum, 2. Each shot prints
## the cap, the graph's width and, for each row, how many lanes it folds and
## the overflow lane's tooltip. Builds its repository in `<work>`
## (throwaway); it saves Graph lanes, so launch with `GITBELLO_CONFIG` set to
## a scratch file. `--topics=N` builds N topic branches instead of ten (more
## than 11 fold at the default).
##
##   --work=<empty dir> --out=<dir> [--topics=N]

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
## Topic branches, each forked from its own commit and merged at the top.
var _topics: int = 10

var _out: String = ""
var _step: int = 0
var _day: int = 0


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--topics="):
			_topics = maxi(1, arg.trim_prefix("--topics=").to_int())
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("graph_lanes_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("lanes")
	_build_repo(repo)
	Core.set_settings({"graph_lanes": 12})
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	if Core.history_compact():
		Actions.run_action(&"history.toggle_compact")
	if not Core.history_graph():
		Actions.run_action(&"history.toggle_graph")
	var page: RepoTab = main.open_repo(repo)
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var session: RepoSession = page.session
	var list: CommitList = history.commit_list()
	if not await _wait(func() -> bool: return session.is_ready() and list.row_count() > 3 * _topics):
		return
	list.select_only(0)
	# The widest stretch: every topic open between the last merge and the forks.
	list.set_scroll_offset(list.row_top(3 * _topics - 8))
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		_set_lanes(12)
		await _shot(list, "%s-default-12" % mode)
		await _settings_shot(main, "%s-settings-graph-lanes" % mode)
		await _shot(list, "%s-folded-4" % mode)
		_set_lanes(2)
		await _shot(list, "%s-folded-2" % mode)
	_set_lanes(12)
	get_tree().quit(0)


## Saves Graph lanes and tells the lists, as Settings does.
func _set_lanes(lanes: int) -> void:
	Core.set_settings({"graph_lanes": lanes})
	get_tree().call_group(CommitList.GROUP, &"graph_lanes_changed")


## Settings → Interface with Graph lanes typed to 4 (the window drawn alone).
func _settings_shot(main: Main, shot_name: String) -> void:
	Actions.run_action(&"app.settings")
	var settings: SettingsWindow = main.settings_window()
	if not await _wait(func() -> bool: return settings.visible):
		return
	settings.show_category("Interface")
	(settings.get_control(&"graph_lanes") as SpinBox).value = 4
	await _settle()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	settings.get_texture().get_image().save_png(path)
	print("SHOT %s graph_lanes=%d" % [path, int(Core.settings()["graph_lanes"])])
	settings.hide()


func _shot(list: CommitList, shot_name: String) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, shot_name])
	image.save_png(path)
	var area: Rect2 = list.get_global_rect()
	area.size = Vector2(list.text_left() + 60.0, minf(area.size.y, list.row_height() * 12.0))
	_crop(image, area, 3, "%02d-%s-graph.png" % [_step, shot_name])
	print("SHOT %s cap=%d graph_width=%d" % [path, list._graph.max_lanes, int(list.text_left())])
	var span: Vector2 = list._graph.overflow_span()
	var first: int = list.first_visible_row()
	for row: int in range(first, mini(list.row_count(), first + 16)):
		var geometry: GraphView.RowGeometry = list._geometry.get(row)
		var data: Dictionary = list.row_data(row)
		var folded: String = ""
		if geometry != null and geometry.folded > 0:
			var at: Vector2 = Vector2((span.x + span.y) / 2.0,
					list.row_top(row) - list.scroll_offset() + list.row_height() / 2.0)
			folded = "  folded %d%s tooltip='%s'" % [geometry.folded, " hollow" if geometry.hollow else "",
					list._get_tooltip(at)]
		print("  %s (width %d)%s" % [String(data.get("subject", "")), int(data.get("width", 0)), folded])


func _crop(image: Image, area: Rect2, scale: int, file_name: String) -> void:
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * scale, rect.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(file_name))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("graph_lanes_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _settle() -> void:
	for frame: int in 30:
		await get_tree().process_frame


## `main` gets a commit a day, topic-0 … topic-9 each fork from the next one
## and get two commits a day later, interleaved; then main merges them all,
## so every topic's lane runs from its merge down to its fork.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	for topic: int in _topics + 1:
		_commit(repo, "main.txt", "base %d\n" % topic, "Base %d" % topic)
		if topic < _topics:
			_git(repo, ["branch", "topic-%d" % topic])
	for part: int in 2:
		for topic: int in _topics:
			_git(repo, ["checkout", "-q", "topic-%d" % topic])
			_commit(repo, "topic-%d.txt" % topic, "part %d\n" % part, "Topic %d, part %d" % [topic, part + 1])
	_git(repo, ["checkout", "-q", "main"])
	for topic: int in _topics:
		_day += 1
		_dated()
		_git(repo, ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com", "merge", "-q", "--no-ff",
				"-m", "Merge topic-%d" % topic, "topic-%d" % topic])


func _commit(repo: String, file: String, text: String, message: String) -> void:
	_write(repo.path_join(file), text)
	_git(repo, ["add", "."])
	_day += 1
	_dated()
	_git(repo, ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com", "commit", "-q", "-m", message])


## Dates the next commit `_day` hours after a fixed start.
func _dated() -> void:
	var date: String = "2026-03-%02dT%02d:00:00+00:00" % [1 + floori(_day / 24.0), _day % 24]
	OS.set_environment("GIT_AUTHOR_DATE", date)
	OS.set_environment("GIT_COMMITTER_DATE", date)


func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
