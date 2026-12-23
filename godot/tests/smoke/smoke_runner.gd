extends Node
## Headless smoke-test runner, launched by `cargo xtask smoke`.
## Checks that every script compiles, runs each `*_smoke.gd` in this folder,
## prints SMOKE PASSED or SMOKE FAILED, and quits with exit code 0 or 1.
## User arguments (after `--`):
## - `--only=<text>`: only the tests whose file name contains <text>
## - `--tests=<a_smoke.gd,b_smoke.gd>`: exactly these tests, in this order
##   (one shard of a sharded run, replayed)
## - `--compile-only`: check that every script compiles, run no test
## - `--no-compile`: skip that check (another process of the run does it)

const SMOKE_DIR: String = "res://tests/smoke"
const SKIP_DIRS: PackedStringArray = [".godot", "bin"]


func _ready() -> void:
	# As in the app (main.gd): every window autoscrolls.
	AutoScroll.install(get_tree())
	var only: String = ""
	var listed: PackedStringArray = PackedStringArray()
	var compile: bool = true
	var run_tests: bool = true
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--only="):
			only = arg.trim_prefix("--only=")
		elif arg.begins_with("--tests="):
			listed = arg.trim_prefix("--tests=").split(",", false)
		elif arg == "--compile-only":
			run_tests = false
		elif arg == "--no-compile":
			compile = false

	var failures: PackedStringArray = PackedStringArray()
	if compile:
		var started: int = Time.get_ticks_msec()
		var count: int = 0
		for path: String in _find_files("res://", ".gd"):
			count += 1
			var script: GDScript = load(path) as GDScript
			if script == null or not script.can_instantiate():
				failures.append("%s: script does not compile" % path)
		print("compiled %d scripts (%d ms)" % [count, Time.get_ticks_msec() - started])
	if run_tests:
		await _run_tests(_test_paths(only, listed, failures), failures)

	if failures.is_empty():
		print("SMOKE PASSED")
		get_tree().quit(0)
	else:
		for failure: String in failures:
			printerr("  - %s" % failure)
		printerr("SMOKE FAILED: %d failure(s)" % failures.size())
		get_tree().quit(1)


## The tests to run: the `--tests` list in its order, else every test (whose
## name contains `only`).
func _test_paths(only: String, listed: PackedStringArray,
		failures: PackedStringArray) -> PackedStringArray:
	var all: PackedStringArray = _find_files(SMOKE_DIR, "_smoke.gd")
	var paths: PackedStringArray = PackedStringArray()
	if not listed.is_empty():
		for file: String in listed:
			var path: String = SMOKE_DIR.path_join(file.strip_edges())
			if all.has(path):
				paths.append(path)
			else:
				failures.append("%s: no such smoke test" % file)
	else:
		for path: String in all:
			if only.is_empty() or path.get_file().contains(only):
				paths.append(path)
	if paths.is_empty() and failures.is_empty():
		failures.append("no smoke test ran (filter: %s)" % only)
	return paths


func _run_tests(paths: PackedStringArray, failures: PackedStringArray) -> void:
	# The settings as the run starts (the scratch config): each test starts
	# from them, whatever the tests before it changed or left on when they
	# failed halfway.
	Core.snapshot_settings()
	for path: String in paths:
		var script: GDScript = load(path) as GDScript
		if script == null or not script.can_instantiate():
			var message: String = "%s: script does not compile" % path
			if not failures.has(message):  # else the compile check reported it
				failures.append(message)
			continue
		var test: SmokeTest = script.new() as SmokeTest
		if test == null:
			failures.append("%s: not a SmokeTest" % path)
			continue
		add_child(test)
		# The window at least the app's minimum size, as Main leaves it: a
		# dialog a test opens without Main fits whether or not one ran before.
		get_tree().root.min_size = Main.MIN_WINDOW_SIZE
		if Core.restore_settings():
			L10n.apply(L10n.choice())
			ThemeManager.refresh(get_tree().root)
			Actions.reload_shortcuts()
		# Every test starts like a fresh launch, with an empty library (Home
		# would load a summary of every repository the tests before added)
		# and no tabs to restore (they would come before the test's own).
		# The default view layout, starting on History.
		Core.set_view_layout(PackedStringArray(), PackedStringArray())
		Core.set_last_view("history")
		WorktreeView.reload_layout()
		WorktreeView.shared_view = WorktreeView.View.HISTORY
		# No worktree left with views open by the tests before.
		Core.forget_all_saved_views()
		Engine.time_scale = 1.0
		for row: Dictionary in Core.library_rows():
			Core.library_remove(str(row.path))
		var no_tabs: Array[Dictionary] = []
		Core.save_tabs(no_tabs, -1)
		# Never the OS's apps (Open in ▸): every type's default is "Default app".
		Core.use_fake_apps(SmokeTest.FAKE_APPS)
		# Errors go to stderr: this tells xtask which test they came in.
		printerr("> %s" % path.get_file())
		var started: int = Time.get_ticks_msec()
		await test.run()
		for failure: String in test.failures:
			failures.append("%s: %s" % [path.get_file(), failure])
		print("%s %s (%d ms)" % ["ok  " if test.failures.is_empty() else "FAIL", path.get_file(),
				Time.get_ticks_msec() - started])
		test.queue_free()
		# Freed before the next test's reset: a Main still in the tree would
		# save its tabs (or settings) over it.
		await get_tree().process_frame


func _find_files(dir_path: String, suffix: String) -> PackedStringArray:
	var found: PackedStringArray = PackedStringArray()
	for file: String in DirAccess.get_files_at(dir_path):
		if file.ends_with(suffix):
			found.append(dir_path.path_join(file))
	for sub: String in DirAccess.get_directories_at(dir_path):
		if not SKIP_DIRS.has(sub):
			found.append_array(_find_files(dir_path.path_join(sub), suffix))
	found.sort()
	return found
