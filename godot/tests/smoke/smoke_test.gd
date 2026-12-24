class_name SmokeTest
extends Node
## Base class for headless smoke tests run by `smoke_runner.gd`.
## Override `run()` and record problems with the `expect*` helpers.
## A smoke test checks wiring only (CONTRIBUTING, "Tests"): the scene loads,
## an action calls the right core code, the key states show.

## The apps Open in ▸ lists while a test runs (`Core.use_fake_apps`, set by
## the runner before each test): every type's default is "Default app", so
## its row keeps that label and no test reaches the OS's apps.
const FAKE_APPS: Dictionary = {"apps": {"*": {"default": {"id": "default-app", "name": "Default app"}}}}

var failures: PackedStringArray = PackedStringArray()
var _began_at: int = int(Time.get_unix_time_from_system())
## The failed git runs already printed (`Core.git_log_rows` ids).
var _printed_runs: Dictionary[int, bool] = {}


func run() -> void:
	await get_tree().process_frame


func expect(condition: bool, message: String) -> void:
	if not condition:
		_fail(message)


func expect_eq(actual: Variant, expected: Variant, message: String) -> void:
	if typeof(actual) != typeof(expected) or actual != expected:
		_fail("%s: expected %s, got %s" % [message, expected, actual])


## Records a failure and prints it right away (a later hang still shows it).
func _fail(message: String) -> void:
	failures.append(message)
	printerr("  ! %s: %s" % [get_script().resource_path.get_file(), message])
	_print_failed_runs()


## Prints the git runs that failed since the test began, once each: often
## the reason a wait ran out.
func _print_failed_runs() -> void:
	for row: Dictionary in Core.git_log_rows(0, 60):
		var id: int = int(row.get("id", 0))
		if String(row.get("state", "")) != "failed" or int(row.get("started", 0)) < _began_at or _printed_runs.has(id):
			continue
		_printed_runs[id] = true
		printerr("    git log: %s failed: %s" % [row.get("label", ""), String(row.get("error", "")).c_escape().left(400)])


## Waits up to `timeout_ms` (frames keep running) for `condition`; returns
## whether it became true.
func wait_until(condition: Callable, timeout_ms: int = 30_000) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while Time.get_ticks_msec() < deadline:
		if condition.call():
			return true
		await get_tree().process_frame
	return bool(condition.call())


## Sends a key press and release such as `Ctrl+Enter` through the viewport
## (or `into`, such as a popup window).
func press(shortcut: String, into: Viewport = null) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	if event == null:
		failures.append("bad shortcut in test: %s" % shortcut)
		return
	event.physical_keycode = event.keycode
	if event.keycode == KEY_SPACE:
		event.unicode = 32
	var target: Viewport = into if into != null else get_viewport()
	target.push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	target.push_input(release)


## Types `text` into the focused control, one key event per character.
func type_text(text: String) -> void:
	for ch: String in text:
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.unicode = ch.unicode_at(0)
		event.keycode = OS.find_keycode_from_string(ch.to_upper()) if ch != " " else KEY_SPACE
		get_viewport().push_input(event)


## Reads and writes go through the core, never `FileAccess`, whose open files
## can make git's own writes fail on Windows (see `TestFiles`).
static func write_file(path: String, text: String) -> void:
	write_bytes(path, text.to_utf8_buffer())


static func write_bytes(path: String, bytes: PackedByteArray) -> void:
	var error: String = TestFiles.write(path, bytes)
	if not error.is_empty():
		push_error("cannot write %s: %s" % [path, error])


static func read_file(path: String) -> String:
	return TestFiles.read(path)


## The `--fixtures=<dir>` argument from `cargo xtask smoke`, or "".
static func fixtures_dir() -> String:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--fixtures="):
			return arg.trim_prefix("--fixtures=")
	return ""
