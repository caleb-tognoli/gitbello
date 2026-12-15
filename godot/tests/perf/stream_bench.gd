extends Node
## All files mode benchmark (windowed, read-only on the repository): opens
## the app on `--repo`, turns All files on and selects `--rev` (default
## HEAD~1, the 1,000-file commit of `stream_bench_prep.sh`) in History, or
## with `--compare=<left>` compares `<left>` with `--rev` in Compare (`HEAD~2`
## gives the same 1,000 files), then times the first card, scrolls the stream a wheel step and then a
## page a frame to the end, and finds `--find` (default "tuned") across the
## commit. Prints `BENCH <key> <value>` lines and quits: time to the first
## card, frame times (median, p99, worst) per scroll phase, the strip's mark
## refetches and redraws (median, worst), what the stream keeps
## (`stream_kept`), the card pool, process memory, and the Find count's
## time and git processes.
## With `--typing=<file>` (a file with uncommitted changes, among others)
## it times typing instead: a key's time to the frame that shows it, typed
## in the file's Changes card and in One file (median, p99, worst), and
## nothing else (nothing is saved).
## Usage: GITBELLO_CONFIG=<scratch file> godot --path <sandbox copy>
##        res://tests/perf/stream_bench.tscn -- --repo=<dir>/repo [--rev=<rev>]
##        [--compare=<left>] [--find=<text>] [--typing=<file>]
## It saves All files mode and the text mode: scratch `GITBELLO_CONFIG` only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 120_000
const WHEEL_FRAMES: int = 300
const WHEEL_STEP: float = 60.0
const MAX_PAGE_FRAMES: int = 2000
const SETTLE_FRAMES: int = 30
const KEYS: int = 200


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = _arg("--repo=")
	if repo.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("stream_bench: pass -- --repo=<path> with GITBELLO_CONFIG set to a scratch file")
		get_tree().quit(2)
		return
	var rev: String = _arg("--rev=")
	var text: String = _arg("--find=")
	var oid: String = _git(repo, ["rev-parse", rev if not rev.is_empty() else "HEAD~1"])
	var left: String = _arg("--compare=")
	var host: String = "commit" if left.is_empty() else "compare"
	Core.set_history_all_files(left.is_empty())
	Core.set_compare_all_files(not left.is_empty())
	Core.set_diff_mode("text", "unified")
	get_window().size = Vector2i(1500, 900)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready(), "the repository to open"):
		return
	if not _arg("--typing=").is_empty():
		await _typing(page, session, _arg("--typing="))
		Core.set_history_all_files(false)
		Core.set_compare_all_files(false)
		Core.set_changes_all_files(false)
		get_tree().quit(0)
		return
	var details: CommitDetails = page.history().details()
	var compare: CompareView = page.active_view().compare()
	var stream: DiffStream = details.stream() if left.is_empty() else compare.stream()
	var files: int = 0
	if left.is_empty():
		page.show_view(WorktreeView.View.HISTORY)
		if not await _wait(func() -> bool: return details.file_list().row_count() > 0 and stream.entry_count() > 0, "HEAD's files"):
			return
		files = _git(repo, ["diff-tree", "--no-commit-id", "-r", "--name-only", "--root", oid]).split("\n", false).size()
	else:
		files = _git(repo, ["diff", "--name-only", left, oid]).split("\n", false).size()
	await _frames(SETTLE_FRAMES)
	var strip: StreamStrip = stream.strip()
	strip.take_timings()
	print("BENCH rss_before_mb %.0f" % _rss_mb())

	# The first card.
	var started: int = Time.get_ticks_usec()
	if left.is_empty():
		details.show_commit(oid)
	else:
		page.active_view().open_compare(left, oid, false, "exact")
	if not await _wait(func() -> bool: return stream.entry_count() >= files, "the entries"):
		return
	var entries_ms: float = (Time.get_ticks_usec() - started) / 1000.0
	if not await _wait(func() -> bool: return _is_ready(stream, stream.top_entry()), "the first card"):
		return
	print("BENCH host %s" % host)
	print("BENCH files %d" % (details.file_list().row_count() if left.is_empty() else compare.file_list().row_count()))
	print("BENCH entries %d" % stream.entry_count())
	print("BENCH entries_ms %.1f" % entries_ms)
	print("BENCH first_card_ms %.1f" % ((Time.get_ticks_usec() - started) / 1000.0))
	await _frames(SETTLE_FRAMES)
	_print_timings("load", strip.take_timings())

	# Scrolling: a wheel step a frame, then a page a frame to the end.
	var wheel: PackedFloat64Array = PackedFloat64Array()
	var pages: PackedFloat64Array = PackedFloat64Array()
	var unready: Dictionary = {"wheel": 0, "page": 0}
	var last: int = Time.get_ticks_usec()
	for i: int in WHEEL_FRAMES + MAX_PAGE_FRAMES:
		var phase: String = "wheel" if i < WHEEL_FRAMES else "page"
		if phase == "page" and stream.scroll_offset() >= stream.max_scroll_offset() - 1.0:
			break
		stream.set_scroll_offset(stream.scroll_offset() + (WHEEL_STEP if phase == "wheel" else stream.size.y))
		await get_tree().process_frame
		var now: int = Time.get_ticks_usec()
		if phase == "wheel":
			wheel.append((now - last) / 1000.0)
		else:
			pages.append((now - last) / 1000.0)
		if not _is_ready(stream, stream.top_entry()):
			unready[phase] = int(unready[phase]) + 1
		last = now
	print("BENCH content_height %.0f" % stream.content_height())
	for phase: String in ["wheel", "page"]:
		var times: PackedFloat64Array = wheel if phase == "wheel" else pages
		print("BENCH %s_frames %d" % [phase, times.size()])
		print("BENCH %s_frame_ms_p50 %.2f" % [phase, _percentile(times, 0.5)])
		print("BENCH %s_frame_ms_p99 %.2f" % [phase, _percentile(times, 0.99)])
		print("BENCH %s_frame_ms_max %.2f" % [phase, _percentile(times, 1.0)])
		print("BENCH %s_top_not_ready %d" % [phase, int(unready[phase])])
	_print_timings("scroll", strip.take_timings())
	await _frames(SETTLE_FRAMES)
	var kept: Dictionary = session.stream_kept(host)
	print("BENCH kept_files %d" % int(kept.get("files", 0)))
	print("BENCH kept_mb %.1f" % (int(kept.get("bytes", 0)) / 1048576.0))
	print("BENCH pool %s" % stream.panel_stats())
	print("BENCH rss_after_scroll_mb %.0f" % _rss_mb())

	# Find across the commit, from the top.
	stream.set_scroll_offset(0.0)
	await _frames(SETTLE_FRAMES)
	strip.take_timings()
	var bar: StreamFind = stream.find_bar()
	bar.open()
	started = Time.get_ticks_usec()
	bar.field().set_text(text if not text.is_empty() else "tuned")
	if not await _wait(func() -> bool:
			var now: Dictionary = session.stream_find_info(host)
			return not now.is_empty() and bool(now.get("done", false)), "the Find count"):
		return
	var info: Dictionary = session.stream_find_info(host)
	print("BENCH find_wall_ms %.1f" % ((Time.get_ticks_usec() - started) / 1000.0))
	print("BENCH find_took_ms %d" % int(info.get("took_ms", 0)))
	print("BENCH find_total %d" % int(info.get("total", 0)))
	print("BENCH find_files %d" % int(info.get("files", 0)))
	print("BENCH find_processes %d" % int(info.get("processes", 0)))
	print("BENCH find_too_large %d" % int(info.get("too_large", 0)))
	print("BENCH find_count %s" % bar.count_text())
	await _frames(SETTLE_FRAMES)
	_print_timings("find", strip.take_timings())
	print("BENCH rss_after_find_mb %.0f" % _rss_mb())
	bar.close()
	Core.set_history_all_files(false)
	Core.set_compare_all_files(false)
	get_tree().quit(0)


## Typing in `path`'s Changes card, then in One file: each key's time from
## the key event to the end of the frame drawing it.
func _typing(page: RepoTab, session: RepoSession, path: String) -> void:
	# Every frame drawn, so a key's frame is the one after it.
	OS.low_processor_usage_mode = false
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	if not await _wait(func() -> bool: return session.change_index(path) >= 0, "the edited file"):
		return
	print("BENCH changes %d" % session.change_count())
	for mode: String in ["card", "one_file"]:
		if view.changes_all_files() != (mode == "card"):
			Actions.run_action(&"changes.all_files")
		var diff: DiffView = null
		if mode == "card":
			var stream: DiffStream = view.changes_stream()
			if not await _wait(func() -> bool: return stream.file_of_path(path) >= 0, "the file's card"):
				return
			var file: int = stream.file_of_path(path)
			stream.scroll_to_file(file)
			if not await _wait(func() -> bool:
				return stream.panel_of_file(file) != null and _is_ready(stream, stream.entry_of_file(file)), "the card to load"):
				return
			diff = stream.panel_of_file(file).view()
		else:
			# Another file first: the diff and its draft load afresh.
			var other: int = 0 if session.change_index(path) != 0 else 1
			view.list().select_only(other)
			await _frames(SETTLE_FRAMES)
			view.list().select_only(session.change_index(path))
			diff = view.diff_view()
			if not await _wait(func() -> bool:
				return diff.row_count() > 0 and String(session.draft_status().get("slot", "")) == "changes", "the diff to load"):
				return
		var row: int = -1
		for r: int in diff.row_count():
			if diff.editable_line(r) >= 0 and int(diff.line(r).get("kind", 0)) == 2:
				row = r
				break
		if row < 0:
			printerr("stream_bench: no added line to type on in %s" % path)
			get_tree().quit(1)
			return
		diff.grab_focus()
		diff.set_text_selection(Vector2i(row, 0), Vector2i(row, 0), false)
		diff.editor.pointer_selected()
		if not await _wait(func() -> bool:
			return diff.editor.is_active() and diff.editor.editable() and bool(session.draft_status().get("ready", false)),
				"the caret in the %s" % mode):
			return
		await _frames(SETTLE_FRAMES)
		print("BENCH typing_%s_file_lines %d" % [mode, int(session.draft_status().get("lines", 0))])
		var line: int = diff.editor.caret().x
		var times: PackedFloat64Array = PackedFloat64Array()
		for key: int in KEYS:
			var before: String = session.draft_line_text(line)
			var event: InputEventKey = InputEventKey.new()
			event.pressed = true
			event.unicode = 120
			event.keycode = KEY_X
			var started: int = Time.get_ticks_usec()
			get_viewport().push_input(event)
			while session.draft_line_text(line) == before \
					or diff.line_text(_row_of(diff, line)) != session.draft_line_text(line):
				await get_tree().process_frame
				if Time.get_ticks_usec() - started > 5_000_000:
					printerr("stream_bench: key %d never showed" % key)
					get_tree().quit(1)
					return
			await RenderingServer.frame_post_draw
			times.append((Time.get_ticks_usec() - started) / 1000.0)
			await get_tree().process_frame
		print("BENCH typing_%s_keys %d" % [mode, times.size()])
		print("BENCH typing_%s_ms_p50 %.2f" % [mode, _percentile(times, 0.5)])
		print("BENCH typing_%s_ms_p99 %.2f" % [mode, _percentile(times, 0.99)])
		print("BENCH typing_%s_ms_max %.2f" % [mode, _percentile(times, 1.0)])
		session.discard_draft()
		await _frames(SETTLE_FRAMES)


static func _row_of(diff: DiffView, line: int) -> int:
	for row: int in diff.row_count():
		if diff.editable_line(row) == line:
			return row
	return -1


## Median and worst of the strip's mark refetches and redraws (µs).
func _print_timings(phase: String, timings: Dictionary) -> void:
	for kind: String in ["refetch", "draw"]:
		var values: PackedFloat64Array = PackedFloat64Array()
		for usec: int in timings[kind] as PackedInt64Array:
			values.append(float(usec))
		print("BENCH strip_%s_%s_count %d" % [phase, kind, values.size()])
		print("BENCH strip_%s_%s_us_p50 %.0f" % [phase, kind, _percentile(values, 0.5)])
		print("BENCH strip_%s_%s_us_max %.0f" % [phase, kind, _percentile(values, 1.0)])


static func _is_ready(stream: DiffStream, index: int) -> bool:
	return index >= 0 and String(stream.entry(index).get("state", "")) == "ready"


func _wait(predicate: Callable, what: String) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("stream_bench: timed out waiting for %s" % what)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _frames(count: int) -> void:
	for i: int in count:
		await get_tree().process_frame


## This process's resident memory in MB (Windows: the working set).
static func _rss_mb() -> float:
	var output: Array = []
	var pid: int = OS.get_process_id()
	if OS.get_name() == "Windows":
		OS.execute("tasklist", PackedStringArray(["/FI", "PID eq %d" % pid, "/FO", "CSV", "/NH"]), output)
		var fields: PackedStringArray = String(output[0]).strip_edges().split("\",\"") if not output.is_empty() else PackedStringArray()
		if fields.size() < 5:
			return -1.0
		return float(fields[4].replace("\"", "").replace(",", "").replace(".", "").replace(" K", "").strip_edges()) / 1024.0
	OS.execute("ps", PackedStringArray(["-o", "rss=", "-p", str(pid)]), output)
	return float(String(output[0]).strip_edges()) / 1024.0 if not output.is_empty() else -1.0


static func _percentile(values: PackedFloat64Array, fraction: float) -> float:
	if values.is_empty():
		return 0.0
	var sorted: PackedFloat64Array = values.duplicate()
	sorted.sort()
	return sorted[clampi(int(ceil(fraction * sorted.size())) - 1, 0, sorted.size() - 1)]


static func _arg(prefix: String) -> String:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with(prefix):
			return arg.trim_prefix(prefix)
	return ""


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
