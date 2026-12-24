class_name StartupTrace
extends RefCounted
## Launch timings for `cargo xtask bench-startup` (docs/perf.md). With
## `GITBELLO_STARTUP_TRACE` set to a file, each label's first `mark` appends
## `<label> <ms since engine start> <unix ms>` to it, the window stays off
## screen, and the app quits once every expected mark is in (or after
## `TIMEOUT_MS`). Without it, every call returns at once.

const TIMEOUT_MS: int = 60_000

static var _path: String = OS.get_environment("GITBELLO_STARTUP_TRACE")
static var _marked: Dictionary[String, bool] = {}
## Labels still to come before the app quits.
static var _expected: Dictionary[String, bool] = {}
static var _quitting: bool = false


static func enabled() -> bool:
	return not _path.is_empty()


## Writes `label`'s time, the first time only.
static func mark(label: String) -> void:
	if _path.is_empty() or _marked.has(label):
		return
	_marked[label] = true
	var mode: FileAccess.ModeFlags = FileAccess.READ_WRITE if FileAccess.file_exists(_path) else FileAccess.WRITE
	var file: FileAccess = FileAccess.open(_path, mode)
	if file != null:
		file.seek_end()
		file.store_line("%s %.1f %d" % [label, Time.get_ticks_usec() / 1000.0,
				int(Time.get_unix_time_from_system() * 1000.0)])
		file.close()
	_expected.erase(label)
	_quit_when_done()


## Marks `label` once the frame being built now has been drawn.
static func mark_drawn(label: String) -> void:
	if _path.is_empty() or _marked.has(label):
		return
	# A lambda each: binds of one method to one signal count as one connection.
	RenderingServer.frame_post_draw.connect(func() -> void: mark(label), CONNECT_ONE_SHOT)


## Waits for `labels` too before quitting.
static func expect(labels: Array[String]) -> void:
	if _path.is_empty():
		return
	for label: String in labels:
		if not _marked.has(label):
			_expected[label] = true
	var tree: SceneTree = Engine.get_main_loop() as SceneTree
	if tree != null and not tree.has_meta(&"startup_trace_timeout"):
		tree.set_meta(&"startup_trace_timeout", true)
		tree.create_timer(TIMEOUT_MS / 1000.0).timeout.connect(func() -> void:
			mark("timeout")
			_quit(tree))


## Keeps the measured window off the screen (the bench runs it windowed).
static func hide_window(window: Window) -> void:
	if not _path.is_empty():
		window.position = Vector2i(-10000, -10000)


static func _quit_when_done() -> void:
	if _expected.is_empty() and _marked.has("tabs_loaded"):
		_quit(Engine.get_main_loop() as SceneTree)


static func _quit(tree: SceneTree) -> void:
	if _quitting or tree == null:
		return
	_quitting = true
	var settle: float = OS.get_environment("GITBELLO_STARTUP_SETTLE").to_float()
	if settle > 0.0:
		await tree.create_timer(settle / 1000.0).timeout
	_close.call_deferred(tree)


## Closes the window as the user does, so the bench times the real way out.
static func _close(tree: SceneTree) -> void:
	mark("close")
	tree.root.propagate_notification(Node.NOTIFICATION_WM_CLOSE_REQUEST)
