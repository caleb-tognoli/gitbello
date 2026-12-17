extends SceneTree
## What loading one script or scene costs on its own, from a fresh process
## (`cargo xtask bench-startup --chains` runs it once per script):
## `res://tests/perf/load_chain.gd -- --load=<res path>` loads it and prints
## `CHAIN <ms> <scripts loaded with it> <path>`, then each script it pulled in
## (`PULLED <path>`). With `--after=<res path>`, that one loads first (not
## counted): what the target adds once, say, a repository tab's view is
## loaded. Headless; read-only.

const ROOTS: Array[String] = ["res://app", "res://ui"]


func _initialize() -> void:
	var target: String = ""
	var after: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--load="):
			target = arg.trim_prefix("--load=")
		elif arg.begins_with("--after="):
			after = arg.trim_prefix("--after=")
	if not after.is_empty() and load(after) == null:
		print("CHAIN_AFTER_FAILED %s" % after)
	if target.is_empty():
		push_error("load_chain needs --load=<res path>")
		quit(1)
		return
	var scripts: Array[String] = _scripts()
	var before: Dictionary[String, bool] = {}
	for path: String in scripts:
		if ResourceLoader.has_cached(path):
			before[path] = true
	var started: int = Time.get_ticks_usec()
	var loaded: Resource = load(target)
	var ms: float = (Time.get_ticks_usec() - started) / 1000.0
	var pulled: Array[String] = []
	for path: String in scripts:
		if path != target and not before.has(path) and ResourceLoader.has_cached(path):
			pulled.append(path)
	print("CHAIN %.1f %d %s%s" % [ms, pulled.size(), target, "" if loaded != null else " (failed)"])
	for path: String in pulled:
		print("PULLED %s" % path)
	quit()


static func _scripts() -> Array[String]:
	var found: Array[String] = []
	var stack: Array[String] = ROOTS.duplicate()
	while not stack.is_empty():
		var dir_path: String = stack.pop_back()
		var dir: DirAccess = DirAccess.open(dir_path)
		if dir == null:
			continue
		for sub: String in dir.get_directories():
			stack.append(dir_path.path_join(sub))
		for file: String in dir.get_files():
			if file.ends_with(".gd"):
				found.append(dir_path.path_join(file))
	return found
