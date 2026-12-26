extends Node
## Very long lines benchmark (windowed): opens the app on `--repo`, shows
## `--file` (a file with an uncommitted change whose first added line is very
## long) in Changes and times, with the view at the line's start and then at
## its end: a frame that draws the rows afresh, a key (the time in the key's
## own handler, and to the end of the frame showing its rows), End and an
## arrow key; between the two, scrolling sideways. Prints `BENCH <key>
## <value>` lines (ms) and quits; nothing is saved.
## Usage: GITBELLO_CONFIG=<scratch file> godot --path <sandbox copy>
##        res://tests/perf/long_line_bench.tscn -- --repo=<root> --file=<path>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 120_000
const SETTLE_FRAMES: int = 30
const REPEATS: int = 40


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = _arg("--repo=")
	var path: String = _arg("--file=")
	if repo.is_empty() or path.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("long_line_bench: pass -- --repo=<root> --file=<path> with GITBELLO_CONFIG set to a scratch file")
		get_tree().quit(2)
		return
	var main: Main = MAIN.instantiate()
	add_child(main)
	get_window().size = Vector2i(1600, 1000)
	OS.low_processor_usage_mode = false
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.change_index(path) >= 0, "the edited file"):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	if view.changes_all_files():
		Actions.run_action(&"changes.all_files")
	await _frames(SETTLE_FRAMES)
	view.reveal_path(path)
	var diff: DiffView = view.diff_view()
	if not await _wait(func() -> bool:
			return diff.row_count() > 0 and String(session.diff_info().get("path", "")) == path \
					and String(session.draft_status().get("slot", "")) == "changes" \
					and bool(session.draft_status().get("ready", false)), "the diff to load"):
		return
	var row: int = 0
	while row < diff.row_count() and int(diff.line(row).get("kind", 0)) != DiffView.KIND_ADDED:
		row += 1
	diff.grab_focus()
	diff.set_text_selection(Vector2i(row, 0), Vector2i(row, 0), false)
	diff.editor.pointer_selected()
	if not await _wait(func() -> bool: return diff.editor.is_active(), "the caret"):
		return
	await _frames(SETTLE_FRAMES)
	print("BENCH line_chars %d" % session.draft_line_text(diff.editor.caret().x).length())
	for place: String in ["start", "end"]:
		if place == "end":
			await _scroll(diff)
			var started: int = Time.get_ticks_usec()
			_press(KEY_END)
			print("BENCH end_key_ms %.2f" % ((Time.get_ticks_usec() - started) / 1000.0))
			await _frames(SETTLE_FRAMES)
			print("BENCH end_column %d shown_columns %d" % [diff.editor.caret().y, diff.selection_caret().y])
		await _measure(diff, place)
	session.discard_draft()
	await _frames(SETTLE_FRAMES)
	get_tree().quit(0)


## Sideways: 40 columns a frame (a held wheel), then 5,000 a frame (a dragged
## bar: every frame reads the rows again).
func _scroll(diff: DiffView) -> void:
	for columns: int in [40, 5000]:
		diff.set_h_scroll(0.0)
		await _frames(SETTLE_FRAMES)
		var frames: PackedFloat64Array = PackedFloat64Array()
		var last: int = Time.get_ticks_usec()
		for i: int in REPEATS * 4:
			diff.set_h_scroll(i * columns * diff._char_width)
			await RenderingServer.frame_post_draw
			var now: int = Time.get_ticks_usec()
			frames.append((now - last) / 1000.0)
			last = now
		_report("scroll_%d_columns" % columns, frames)
	diff.set_h_scroll(0.0)


func _measure(diff: DiffView, place: String) -> void:
	var drawn: PackedFloat64Array = PackedFloat64Array()
	for i: int in REPEATS:
		diff.queue_redraw()
		var started: int = Time.get_ticks_usec()
		await RenderingServer.frame_post_draw
		drawn.append((Time.get_ticks_usec() - started) / 1000.0)
		await get_tree().process_frame
	_report("frame_%s" % place, drawn)
	var handled: PackedFloat64Array = PackedFloat64Array()
	var shown: PackedFloat64Array = PackedFloat64Array()
	for i: int in REPEATS:
		var fresh: Array[bool] = [false]
		var seen: Callable = func(_keep: bool) -> void: fresh[0] = true
		diff.lines_shown.connect(seen, CONNECT_ONE_SHOT)
		var started: int = Time.get_ticks_usec()
		_press(KEY_X, 120)
		handled.append((Time.get_ticks_usec() - started) / 1000.0)
		while not fresh[0]:
			await get_tree().process_frame
			if Time.get_ticks_usec() - started > 10_000_000:
				printerr("long_line_bench: key %d never showed" % i)
				get_tree().quit(1)
				return
		await RenderingServer.frame_post_draw
		shown.append((Time.get_ticks_usec() - started) / 1000.0)
		await get_tree().process_frame
	_report("key_handler_%s" % place, handled)
	_report("key_to_frame_%s" % place, shown)
	var arrows: PackedFloat64Array = PackedFloat64Array()
	for i: int in REPEATS:
		var started: int = Time.get_ticks_usec()
		_press(KEY_LEFT if i % 2 == 0 else KEY_RIGHT)
		arrows.append((Time.get_ticks_usec() - started) / 1000.0)
		await get_tree().process_frame
	_report("arrow_%s" % place, arrows)


func _press(keycode: Key, unicode: int = 0) -> void:
	var event: InputEventKey = InputEventKey.new()
	event.pressed = true
	event.keycode = keycode
	event.unicode = unicode
	get_viewport().push_input(event)


static func _report(key: String, times: PackedFloat64Array) -> void:
	var sorted: PackedFloat64Array = times.duplicate()
	sorted.sort()
	print("BENCH %s_ms p50 %.2f max %.2f" % [key, sorted[sorted.size() >> 1], sorted[sorted.size() - 1]])


func _wait(predicate: Callable, what: String) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("long_line_bench: timed out waiting for %s" % what)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _frames(count: int) -> void:
	for i: int in count:
		await get_tree().process_frame


static func _arg(prefix: String) -> String:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with(prefix):
			return arg.trim_prefix(prefix)
	return ""
