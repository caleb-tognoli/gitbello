extends Node
## File tree benchmark (windowed, read-only apart from one scratch file):
## opens the app on `--repo` (a repository with many changed files, e.g.
## 20,000 untracked files in nested folders), shows Changes as a tree,
## then as a list again, and in each mode times the flip, a status refresh
## that adds one file (refresh to the row shown) and scrolling the list a row
## a frame and a page a frame, printing `BENCH <key> <value>` lines. Then
## All files mode over the list: turning it on (to the top card loaded), the
## line counts' read, a refresh that adds a file (to its card in the
## entries), scrolling the cards a row and a page a frame, and how the
## content height (the strip's thumb) moves as cards load. It writes and deletes
## `bench-probe-<n>.txt` in the repository and saves Changes' tree and All
## files settings: throwaway repositories and a scratch `GITBELLO_CONFIG` only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FRAMES: int = 240
const REFRESHES: int = 5

@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
	if repo.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("tree_bench: pass --repo=<path>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	root.size = Vector2i(1280, 800)
	var main: Main = MAIN.instantiate() as Main
	root.add_child(main)
	var started: int = Time.get_ticks_msec()
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var loaded: Callable = func() -> bool: return session.is_ready() and session.change_count() > 0
	if not await _wait(loaded, 120_000):
		get_tree().quit(3)
		return
	print("BENCH open_ms %d" % (Time.get_ticks_msec() - started))
	print("BENCH changed_files %d" % session.change_count())
	page.show_view(WorktreeView.View.CHANGES)
	var list: ChangeList = page.changes().list()
	await _frames(60)
	# Opened as a list: the tree first, then back to the list.
	for tree: bool in [true, false]:
		var mode: String = "tree" if tree else "list"
		var before: int = list.row_count()
		var flip: int = Time.get_ticks_usec()
		Core.set_list_tree("changes", tree)
		# The tree adds folder rows (the list drops them): the flip ends when
		# the rows change.
		var flipped: Callable = func() -> bool: return list.row_count() != before
		await _wait(flipped, 30_000)
		await get_tree().process_frame
		print("BENCH %s_flip_ms %.1f" % [mode, (Time.get_ticks_usec() - flip) / 1000.0])
		print("BENCH %s_rows %d" % [mode, list.row_count()])
		await _frames(30)
		var refresh_ms: PackedFloat64Array = PackedFloat64Array()
		for n: int in REFRESHES:
			var probe: String = "bench-probe-%d.txt" % n
			var path: String = repo.path_join(probe)
			var handle: FileAccess = FileAccess.open(path, FileAccess.WRITE)
			handle.store_string("probe\n")
			handle.close()
			var begin: int = Time.get_ticks_usec()
			session.refresh()
			var shown: Callable = func() -> bool: return session.change_index(probe) >= 0
			await _wait(shown, 60_000)
			refresh_ms.append((Time.get_ticks_usec() - begin) / 1000.0)
			DirAccess.remove_absolute(path)
		session.refresh()
		await _frames(30)
		print("BENCH %s_refresh_ms %s" % [mode, _summary(refresh_ms)])
		for step: String in ["row", "page"]:
			list.set_scroll_offset(0.0)
			await _frames(10)
			var delta: float = list.row_height() if step == "row" else list.size.y
			var frame_ms: PackedFloat64Array = PackedFloat64Array()
			var last: int = Time.get_ticks_usec()
			for frame: int in FRAMES:
				list.set_scroll_offset(list.scroll_offset() + delta)
				await RenderingServer.frame_post_draw
				var now: int = Time.get_ticks_usec()
				frame_ms.append((now - last) / 1000.0)
				last = now
			print("BENCH %s_scroll_%s_frame_ms %s" % [mode, step, _summary(frame_ms)])
	await _all_files(repo, session, page.changes())
	print("BENCH memory_static_mb %.1f" % (OS.get_static_memory_usage() / 1048576.0))
	Core.set_list_tree("changes", false)
	get_tree().quit(0)


## Changes' All files mode over the list.
func _all_files(repo: String, session: RepoSession, view: ChangesView) -> void:
	var stream: DiffStream = view.changes_stream()
	var count: int = session.change_count()
	var on: int = Time.get_ticks_usec()
	Actions.run_action(&"changes.all_files")
	var shown: Callable = func() -> bool:
		return stream.entry_count() >= count and String(stream.entry(stream.top_entry()).get("state", "")) == "ready"
	await _wait(shown, 60_000)
	print("BENCH all_files_on_ms %.1f" % ((Time.get_ticks_usec() - on) / 1000.0))
	print("BENCH all_files_cards %d" % stream.entry_count())
	await _wait(func() -> bool: return session.stream_stats_ms() >= 0.0, 60_000)
	print("BENCH all_files_line_counts_ms %.1f" % session.stream_stats_ms())
	await _frames(30)
	var refresh_ms: PackedFloat64Array = PackedFloat64Array()
	for n: int in REFRESHES:
		var probe: String = "bench-probe-%d.txt" % n
		var path: String = repo.path_join(probe)
		var handle: FileAccess = FileAccess.open(path, FileAccess.WRITE)
		handle.store_string("probe\n")
		handle.close()
		var begin: int = Time.get_ticks_usec()
		session.refresh()
		var carded: Callable = func() -> bool: return stream.file_of_path(probe) >= 0
		await _wait(carded, 60_000)
		refresh_ms.append((Time.get_ticks_usec() - begin) / 1000.0)
		DirAccess.remove_absolute(path)
	session.refresh()
	await _frames(30)
	print("BENCH all_files_refresh_ms %s" % _summary(refresh_ms))
	for step: String in ["row", "page"]:
		stream.set_scroll_offset(0.0)
		await _frames(10)
		var delta: float = stream.row_height() if step == "row" else stream.size.y
		var frame_ms: PackedFloat64Array = PackedFloat64Array()
		var height_moves: int = 0
		var largest_move: float = 0.0
		var height: float = stream.content_height()
		var last: int = Time.get_ticks_usec()
		for frame: int in FRAMES:
			stream.set_scroll_offset(stream.scroll_offset() + delta)
			await RenderingServer.frame_post_draw
			var now: int = Time.get_ticks_usec()
			frame_ms.append((now - last) / 1000.0)
			last = now
			var moved: float = absf(stream.content_height() - height)
			if moved > 0.5:
				height_moves += 1
				largest_move = maxf(largest_move, moved)
			height = stream.content_height()
		print("BENCH all_files_scroll_%s_frame_ms %s" % [step, _summary(frame_ms)])
		print("BENCH all_files_scroll_%s_height_changes %d of %d frames, largest %.0f px of %.0f px" % [
			step, height_moves, FRAMES, largest_move, stream.content_height()])
	print("BENCH all_files_panels %s" % stream.panel_stats())
	Actions.run_action(&"changes.all_files")


static func _summary(values: PackedFloat64Array) -> String:
	var sorted: Array = Array(values)
	sorted.sort()
	if sorted.is_empty():
		return "-"
	var total: float = 0.0
	for value: float in sorted:
		total += value
	return "avg %.2f p50 %.2f p95 %.2f max %.2f" % [total / sorted.size(), float(sorted[sorted.size() >> 1]),
			float(sorted[mini(sorted.size() - 1, int(sorted.size() * 0.95))]), float(sorted[-1])]


func _wait(condition: Callable, timeout_ms: int) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while Time.get_ticks_msec() < deadline:
		if condition.call():
			return true
		await get_tree().process_frame
	return bool(condition.call())


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
