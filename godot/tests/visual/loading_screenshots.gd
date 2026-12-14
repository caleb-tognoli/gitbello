extends Node
## Captures the loading indicators (see `LoadingIndicator`) in each state:
## Changes (the file list and the diff) and History (the commit list and the
## commit's files), each while nothing is shown yet (the spinner and its
## caption) and while shown content loads again (the line along the top), in
## the dark and light themes. The indicators are forced on; the loads
## themselves are real and fast.
##
## With --held=<a tracked file of the repository>, each theme also gets
## Changes while that file keeps being written (rewritten every 50 ms until the
## held status's line under the list header shows, then put back), with a 2x
## crop of the list's top.
##
## Read-only without --held: pass --repo=<repository with uncommitted changes
## and some history, e.g. CLI fixture repo-1> --out=<directory>, with
## GITBELLO_CONFIG set to a scratch config, and launch windowed.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000


func _ready() -> void:
	var repo: String = ""
	var out: String = ""
	var held: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			out = arg.trim_prefix("--out=")
		elif arg.begins_with("--held="):
			held = arg.trim_prefix("--held=")
	if repo.is_empty() or out.is_empty():
		printerr("loading_screenshots: pass --repo=<repository> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(out)
	get_window().size = Vector2i(1400, 820)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.has_status() \
			and session.change_count() > 0):
		return
	var changes: ChangesView = page.changes()
	changes.list().select_only(0)
	if not await _wait(func() -> bool: return String(session.diff_info().get("state", "")) == "ready"):
		return
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	if not await _wait(func() -> bool: return session.graph_row_count() > 1 \
			and not history.loading_indicator().is_loading()):
		return
	# Let the opening's refreshes settle: the views would hide forced indicators.
	if not await _wait(func() -> bool: return not session.status_refreshing() and not session.graph_reloading()):
		return
	await get_tree().create_timer(1.5).timeout

	var states: Array[Array] = [
		["changes", true, WorktreeView.View.CHANGES],
		["changes", false, WorktreeView.View.CHANGES],
		["history", true, WorktreeView.View.HISTORY],
		["history", false, WorktreeView.View.HISTORY],
	]
	var step: int = 1
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		for state: Array in states:
			var view: String = state[0]
			var blocking: bool = state[1]
			page.show_view(state[2])
			var indicators: Array[LoadingIndicator] = []
			var captions: PackedStringArray = PackedStringArray()
			if view == "changes":
				indicators = [changes.loading_indicator(), changes.diff_panel().loading_indicator()]
				captions = [tr("Reading changes…"), tr("Loading diff…")]
			else:
				indicators = [history.loading_indicator(), history.details().loading_indicator()]
				captions = [tr("Loading history…"), tr("Loading commit…")]
			if not blocking:
				captions = [tr("Updating…"), tr("Updating…")]
			for i: int in indicators.size():
				indicators[i].show_loading(blocking, captions[i])
			await _frames(4)
			# Past the show delay.
			await get_tree().create_timer(LoadingIndicator.SHOW_DELAY + 0.1).timeout
			for i: int in indicators.size():
				# A late refresh may have hidden it: show it again.
				if not indicators[i].is_loading():
					indicators[i].show_loading(blocking, captions[i])
					await get_tree().create_timer(LoadingIndicator.SHOW_DELAY + 0.1).timeout
			await _shot(out, "%02d-%s-%s-%s" % [step, view, "empty" if blocking else "reloading", mode])
			step += 1
			for indicator: LoadingIndicator in indicators:
				indicator.hide_loading()
		if not held.is_empty():
			page.show_view(WorktreeView.View.CHANGES)
			if not await _shoot_held(changes, repo.path_join(held), out, "%02d-changes-held-%s" % [step, mode]):
				return
			step += 1
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Rewrites `file` every 50 ms until Changes' held line shows, shoots it (and
## a 2x crop of the list's top), then puts the file back and waits for the
## line to go.
func _shoot_held(changes: ChangesView, file: String, out: String, file_name: String) -> bool:
	var original: String = FileAccess.get_file_as_string(file)
	var writes: Array[int] = [0]
	var timer: Timer = Timer.new()
	timer.wait_time = 0.05
	timer.timeout.connect(func() -> void:
		var writer: FileAccess = FileAccess.open(file, FileAccess.WRITE)
		writer.store_string("%swrite %d\n" % [original, writes[0]])
		writer.close()
		writes[0] += 1)
	add_child(timer)
	timer.start()
	var shown: bool = await _wait(func() -> bool: return changes.held_bar().visible)
	if shown:
		await _shot(out, file_name)
		var bar: Rect2 = changes.held_bar().get_global_rect()
		var top: Rect2 = changes.list_header().get_global_rect().merge(bar).grow_side(SIDE_BOTTOM, 90.0)
		var image: Image = get_viewport().get_texture().get_image()
		var crop: Image = image.get_region(Rect2i(top.position, top.size))
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		var path: String = out.path_join(file_name + "-2x.png")
		crop.save_png(path)
		print("SHOT ", path)
		print("HELD ", changes.held_text())
	timer.stop()
	timer.queue_free()
	var handle: FileAccess = FileAccess.open(file, FileAccess.WRITE)
	handle.store_string(original)
	handle.close()
	if not shown:
		return false
	return await _wait(func() -> bool: return not changes.held_bar().visible)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("loading_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _shot(out: String, file_name: String) -> void:
	await _frames(6)
	var path: String = out.path_join(file_name + ".png")
	get_viewport().get_texture().get_image().save_png(path)
	print("SHOT ", path)
