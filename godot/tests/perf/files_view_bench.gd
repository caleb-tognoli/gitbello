extends Node
## Files view benchmark (windowed, read-only): opens the app on `--repo` (built
## by `tests/perf/files_bench_prep.sh <new dir>`: 20,000 files, 50,000 ignored
## ones) and times the Files view on screen: opening it (to the rows and, with
## the ignored files, to the end), opening every folder, scrolling the tree a
## row and a page a frame, holding Down (a file read into the preview tab per
## row, frames until the last one shows), the filter (each letter to its rows
## on screen), opening a file, going between two open tabs, Enter on a match
## in Search to its file on screen (the first with Files closed), opening the
## worktree with and without ten saved file tabs (History shown, then Files);
## with `--diff=<file>` (a file with local changes, in `--diff-repo`) also
## loading an ordinary diff in Changes. Prints `BENCH <key> <value>` lines. Set
## `GITBELLO_CONFIG` to a scratch file.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FRAMES: int = 240
const RUNS: int = 10

@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var repo: String = ""
	var diff_repo: String = ""
	var diff_file: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--diff-repo="):
			diff_repo = arg.trim_prefix("--diff-repo=")
		elif arg.begins_with("--diff="):
			diff_file = arg.trim_prefix("--diff=")
	if OS.get_environment("GITBELLO_CONFIG").is_empty() or (repo.is_empty() and diff_repo.is_empty()):
		printerr("files_view_bench: pass --repo=<path>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	root.size = Vector2i(1280, 800)
	var main: Main = MAIN.instantiate() as Main
	root.add_child(main)
	if not diff_repo.is_empty():
		await _diffs(main, diff_repo, diff_file)
	# By name: a build from before the view has the diffs' part alone.
	if not repo.is_empty():
		await _files(main, repo)
	print("BENCH memory_static_mb %.1f" % (OS.get_static_memory_usage() / 1048576.0))
	get_tree().quit(0)


func _files(main: Main, repo: String) -> void:
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	await _wait(func() -> bool: return session.is_ready())
	await _frames(60)
	var view: Node = page.active_view().call(&"files_view") as Node
	var list: FoldingFileList = view.call(&"list") as FoldingFileList
	var begin: int = Time.get_ticks_usec()
	Actions.run_action(&"view.files")
	await _wait(func() -> bool: return list.row_count() > 0)
	await RenderingServer.frame_post_draw
	print("BENCH open_view_ms %.1f" % _since(begin))
	await _wait(func() -> bool: return session.call(&"files_tree_row_of", "node_modules") as int >= 0)
	print("BENCH open_view_ignored_ms %.1f" % _since(begin))
	await _frames(120)

	begin = Time.get_ticks_usec()
	for top: int in range(1, 21):
		for sub: int in range(1, 11):
			session.call(&"files_tree_set_open", "module-%02d" % top, true)
			session.call(&"files_tree_set_open", "module-%02d/part-%02d" % [top, sub], true)
	list.call(&"reload")
	await RenderingServer.frame_post_draw
	print("BENCH open_folders_ms %.1f" % _since(begin))
	print("BENCH rows %d" % list.row_count())
	await _frames(30)
	for step: String in ["row", "page"]:
		list.set_scroll_offset(0.0)
		await _frames(10)
		var by: float = list.row_height() if step == "row" else list.size.y
		print("BENCH scroll_%s_frame_ms %s" % [step, _summary(await _timed(func() -> void:
			list.set_scroll_offset(list.scroll_offset() + by)))])

	# Down held: one row a frame, each file shown in the preview tab.
	list.grab_focus()
	list.select_only(int(session.call(&"files_tree_row_of", "module-01/part-01/file-001.txt")))
	await _frames(30)
	var from: int = list.cursor
	print("BENCH hold_down_frame_ms %s" % _summary(await _timed(func() -> void: _press_down())))
	print("BENCH hold_down_rows %d" % (list.cursor - from))
	begin = Time.get_ticks_usec()
	await _wait(func() -> bool:
		var info: Dictionary = session.call(&"files_info")
		return String(info["path"]) == list.path_at(list.cursor) and not String(info["kind"]).is_empty())
	print("BENCH hold_down_last_file_ms %.1f" % _since(begin))

	var typed: PackedFloat64Array = PackedFloat64Array()
	var field: FilterField = view.call(&"field") as FilterField
	for text: String in ["f", "fi", "file-04", "file-042", "module-07/part-03/file-0"]:
		begin = Time.get_ticks_usec()
		field.set_text(text)
		await _wait(func() -> bool:
			var tree: Dictionary = session.call(&"files_tree_info")
			return String(tree["filter"]) == text and list.row_count() == int(tree["rows"]))
		await RenderingServer.frame_post_draw
		typed.append(_since(begin))
	print("BENCH filter_ms %s" % _summary(typed))
	begin = Time.get_ticks_usec()
	field.set_text("")
	await _wait(func() -> bool: return String((session.call(&"files_tree_info") as Dictionary)["filter"]).is_empty())
	await RenderingServer.frame_post_draw
	print("BENCH filter_clear_ms %.1f" % _since(begin))

	var opened: PackedFloat64Array = PackedFloat64Array()
	for index: int in RUNS:
		var path: String = "module-05/part-02/file-%03d.txt" % (index + 1)
		begin = Time.get_ticks_usec()
		view.call(&"open_file", path, true)
		await _wait(func() -> bool:
			var info: Dictionary = session.call(&"files_info")
			return String(info["path"]) == path and not String(info["kind"]).is_empty())
		await RenderingServer.frame_post_draw
		opened.append(_since(begin))
	print("BENCH open_file_ms %s" % _summary(opened))
	var tabs: Array[Dictionary] = session.call(&"files_tabs")
	var switched: PackedFloat64Array = PackedFloat64Array()
	for index: int in RUNS * 2:
		var tab: Dictionary = tabs[index % tabs.size()]
		begin = Time.get_ticks_usec()
		view.call(&"select_tab", int(tab["id"]))
		await _wait(func() -> bool:
			var info: Dictionary = session.call(&"files_info")
			return String(info["path"]) == String(tab["path"]) and not String(info["kind"]).is_empty())
		await RenderingServer.frame_post_draw
		switched.append(_since(begin))
	print("BENCH switch_tab_ms %s" % _summary(switched))
	await _routes(main, repo, page.active_view())


## Enter on a match in Search, then what ten restored tabs add to opening
## the worktree.
func _routes(main: Main, repo: String, view: WorktreeView) -> void:
	view.close_files()
	view.open_search("05 02 0", {}, PackedStringArray(["module-05/"]))
	var search: SearchView = view.search()
	await _wait(func() -> bool: return int(search.info().get("matches", 0)) >= RUNS and String(search.info()["state"]) == "done")
	var shown: PackedFloat64Array = PackedFloat64Array()
	for index: int in RUNS + 1:
		view.show_view(WorktreeView.View.SEARCH)
		search.results().line_selected.emit(index)
		await _frames(20)
		var path: String = search.target_path()
		var begin: int = Time.get_ticks_usec()
		search.results().line_activated.emit(index, 1)
		await _wait(func() -> bool: return view.files_view().panel().shown_path() == path \
				and view.files_view().panel().view().row_count() > 0 \
				and String(view.session.files_info()["kind"]) == "text" and view.files_view().current_path() == path)
		await RenderingServer.frame_post_draw
		if index == 0:
			print("BENCH search_enter_first_ms %.1f (%s)" % [_since(begin), path])
		else:
			shown.append(_since(begin))
		view.files_view().keep_tab(int(view.files_view().current_tab()["id"]))
	print("BENCH search_enter_ms %s" % _summary(shown))
	view.close_search()
	while view.files_view().tabs().shown_tabs().size() > 10:
		view.files_view().close_tab(int(view.files_view().tabs().shown_tabs()[0]["id"]))
	main.save_open_views()
	var saved: Dictionary = Core.saved_views(view.session.repo_path())
	for shown_view: WorktreeView.View in [WorktreeView.View.HISTORY, WorktreeView.View.FILES] as Array[WorktreeView.View]:
		var times: Dictionary[bool, PackedFloat64Array] = {false: PackedFloat64Array(), true: PackedFloat64Array()}
		for run: int in RUNS * 2:
			var with_tabs: bool = run % 2 == 1
			main.close_tab(0)
			await _frames(30)
			# Without tabs: Files open in the switch, with nothing in it.
			Core.set_saved_views(repo, saved if with_tabs else {"open": PackedStringArray(["files"]), "views": {}})
			WorktreeView.shared_view = shown_view
			var begin: int = Time.get_ticks_usec()
			view = main.open_repo(repo).active_view()
			await _wait(func() -> bool:
				if not view.session.is_ready() or view.view != shown_view:
					return false
				if shown_view == WorktreeView.View.HISTORY:
					return view.history().commit_list().row_count() > 0
				return view.files_view().list().row_count() > 0 and (not with_tabs \
						or view.files_view().panel().view().row_count() > 0))
			await RenderingServer.frame_post_draw
			times[with_tabs].append(_since(begin))
			await _frames(30)
		var name_text: String = WorktreeView.VIEW_IDS[shown_view]
		print("BENCH open_worktree_%s_ms %s" % [name_text, _summary(times[false])])
		print("BENCH open_worktree_%s_10_tabs_ms %s" % [name_text, _summary(times[true])])


## An ordinary diff in Changes: from its row picked to its lines on screen.
func _diffs(main: Main, repo: String, file: String) -> void:
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	await _wait(func() -> bool: return session.is_ready() and session.change_count() > 1)
	page.show_view(WorktreeView.View.CHANGES)
	await _frames(60)
	var changes: ChangesView = page.changes()
	var loads: PackedFloat64Array = PackedFloat64Array()
	for run: int in RUNS * 2:
		changes.reveal_path("other.txt")
		await _wait(func() -> bool: return changes.diff_panel().shown_path() == "other.txt" \
				and changes.diff_panel().view().row_count() > 0)
		await _frames(10)
		var begin: int = Time.get_ticks_usec()
		changes.reveal_path(file)
		await _wait(func() -> bool: return changes.diff_panel().shown_path() == file \
				and String(changes.diff_panel().diff_info().get("state", "")) == "ready" \
				and changes.diff_panel().view().row_count() > 0)
		await RenderingServer.frame_post_draw
		loads.append(_since(begin))
		await _frames(5)
	print("BENCH diff_load_ms %s" % _summary(loads))


func _press_down() -> void:
	var key: InputEventKey = InputEventKey.new()
	key.keycode = KEY_DOWN
	key.physical_keycode = KEY_DOWN
	key.pressed = true
	key.echo = true
	root.push_input(key)


## The time of each of `FRAMES` frames, `step` run before each.
func _timed(step: Callable) -> PackedFloat64Array:
	var out: PackedFloat64Array = PackedFloat64Array()
	var last: int = Time.get_ticks_usec()
	for frame: int in FRAMES:
		step.call()
		await RenderingServer.frame_post_draw
		out.append(_since(last))
		last = Time.get_ticks_usec()
	return out


func _since(begin: int) -> float:
	return (Time.get_ticks_usec() - begin) / 1000.0


static func _summary(values: PackedFloat64Array) -> String:
	var sorted: PackedFloat64Array = values.duplicate()
	sorted.sort()
	return "median %.1f p95 %.1f max %.1f" % [sorted[floori(sorted.size() / 2.0)],
			sorted[mini(int(sorted.size() * 0.95), sorted.size() - 1)], sorted[-1]]


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _wait(predicate: Callable, timeout_ms: int = 60_000) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("files_view_bench: timed out")
			return false
		await get_tree().process_frame
	return true
