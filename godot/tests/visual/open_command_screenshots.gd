extends Node
## Runs the real `gitbello` command (docs/COMMAND.md) against this window in
## numbered shots, dark then light: a repository opened, a file on a line in
## Files, a blame on a line, a deleted file's history, two branches compared
## and a branch with the working copy; then (dark) a comparison asked for
## while a dialog is open, before and after it closes. Prints each command
## with its exit code, output and time, what the window shows, and what the
## command says of mistakes. Builds a repository in --work. Pass
## --command=<godot/bin/<os>/debug/gitbello> --work=<empty dir> --out=<dir>
## and launch windowed with GITBELLO_SINGLE_INSTANCE=1 and GITBELLO_CONFIG
## set to a scratch file.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const SIZE: Vector2i = Vector2i(1400, 860)

var _command: String = ""
var _repo: String = ""
var _out: String = ""
var _step: int = 1
var _main: Main = null
var _view: WorktreeView = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--command="):
			_command = arg.trim_prefix("--command=")
		elif arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if _command.is_empty() or work.is_empty() or _out.is_empty():
		printerr("open_command_screenshots: pass --command=<gitbello> --work=<empty dir> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_repo = work.path_join("notes app")
	_build()
	get_window().size = SIZE
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	for theme: StringName in [&"dark", &"light"]:
		Actions.run_action(StringName("view.theme_%s" % theme))
		if not await _walk(String(theme)):
			return
	if not await _behind_a_dialog():
		return
	for wrong: PackedStringArray in [PackedStringArray([_repo.path_join("nope.gd")]), PackedStringArray([work]),
			PackedStringArray(["--blam", "x"]), PackedStringArray(["--compare", "a..b..c", _repo])]:
		_run(wrong)
	get_tree().quit()


func _walk(theme: String) -> bool:
	var file: String = _repo.path_join("src/notes.gd")
	_run([_repo])
	if not await _wait(func() -> bool:
			return _main.current_page() != null and _main.current_page().session.is_ready()):
		return false
	_view = _main.current_page().active_view()
	await _shot("%s-repository" % theme)
	_run([file + ":211"])
	if not await _wait(func() -> bool:
			return _view.view == WorktreeView.View.FILES and _view.files_view().current_path() == "src/notes.gd" \
					and _view.files_view().panel().view().cursor == 210):
		return false
	await _shot("%s-file-line-211" % theme)
	_run(["--blame", file + ":122"])
	if not await _wait(func() -> bool: return _view.view == WorktreeView.View.FILE \
			and _view.file_view().blame_target_row() == 121):
		return false
	await _shot("%s-blame-line-122" % theme)
	_run(["--history", _repo.path_join("src/old.gd")])
	if not await _wait(func() -> bool: return _view.file_view().shown_path() == "src/old.gd"):
		return false
	await _shot("%s-deleted-file-history" % theme)
	_run(["--compare", "main...topic", _repo])
	if not await _wait(func() -> bool: return _shows_compared(false)):
		return false
	await _shot("%s-compare" % theme)
	_run(["--compare", "topic", _repo])
	if not await _wait(func() -> bool: return _shows_compared(true)):
		return false
	await _shot("%s-compare-working-copy" % theme)
	return true


## Whether Compare shows its files, against the working copy or not.
func _shows_compared(working: bool) -> bool:
	var info: Dictionary = _view.session.compare_info()
	return _view.view == WorktreeView.View.COMPARE and bool(_view.compare().shown_request()["working"]) == working \
			and String(info.get("state", "")) == "ready" and not bool(info.get("reloading", false))


func _behind_a_dialog() -> bool:
	Actions.run_action(&"view.theme_dark")
	_view.show_view(WorktreeView.View.CHANGES)
	Actions.run_action(&"app.about")
	_run(["--compare", "main..topic", _repo])
	await _shot("dialog-open-nothing-changed", _main.about_dialog() as Window)
	_main.about_dialog().hide()
	if not await _wait(func() -> bool: return _shows_compared(false)):
		return false
	await _shot("dialog-closed-comparison-opens")
	return true


## Runs the command as a terminal would and prints what came of it.
func _run(args: PackedStringArray) -> void:
	var output: Array = []
	var started: int = Time.get_ticks_msec()
	var code: int = OS.execute(_command, args, output, true)
	print("$ gitbello %s -> %d in %d ms%s" % [" ".join(args).replace(_repo, "<repo>"), code,
			Time.get_ticks_msec() - started, "" if String(output[0]).is_empty() else "\n  " + String(output[0]).strip_edges()])


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("open_command_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## Saves the window, with `dialog` (a window of its own) drawn in.
func _shot(file_name: String, dialog: Window = null) -> void:
	for frame: int in 40:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if dialog != null:
		var own: Image = dialog.get_texture().get_image()
		own.convert(image.get_format())
		image.blit_rect(own, Rect2i(Vector2i.ZERO, own.get_size()), Vector2i(Vector2(image.get_size() - own.get_size()) * 0.5))
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	image.save_png(path)
	_step += 1
	print("%s: view %s, tabs %d, title %s" % [path.get_file(), WorktreeView.VIEW_IDS[_view.view], _main.tab_count(),
			get_window().title])


## A file of functions changed on `topic`, one deleted, and an edit not
## committed.
func _build() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	# The commit box shows who commits: nobody real.
	_git(["config", "user.name", "Ada"])
	_git(["config", "user.email", "ada@example.com"])
	_write("src/notes.gd", _notes(40, ""))
	_write("src/old.gd", "extends Node\n\nvar gone: bool = true\n")
	_commit("Add the notes")
	_git(["rm", "-q", "src/old.gd"])
	_commit("Drop the old script")
	_git(["checkout", "-q", "-b", "topic"])
	_write("src/notes.gd", _notes(40, "  # counted"))
	_write("src/search.gd", "extends Node\n\n\nfunc find(text: String) -> int:\n\treturn text.length()\n")
	_commit("Search the notes")
	_git(["checkout", "-q", "main"])
	_write("src/notes.gd", _notes(41, ""))
	_commit("Add another note")
	_write("src/notes.gd", _notes(41, "").replace("return 3\n", "return 33\n"))


static func _notes(count: int, end: String) -> String:
	var text: String = "class_name Notes\nextends Node\n"
	for n: int in range(1, count + 1):
		text += "\n\n## What note %d says.\nfunc note_%d() -> int:\n\tprint(\"note %d\")%s\n\treturn %d\n" % [n, n, n, end, n]
	return text


func _write(path: String, text: String) -> void:
	var full: String = _repo.path_join(path)
	DirAccess.make_dir_recursive_absolute(full.get_base_dir())
	var file: FileAccess = FileAccess.open(full, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _commit(subject: String) -> void:
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", subject])


func _git(args: PackedStringArray) -> void:
	var output: Array = []
	if OS.execute("git", PackedStringArray(["-C", _repo]) + args, output, true) != 0:
		printerr("open_command_screenshots: git %s: %s" % [" ".join(args), output])
