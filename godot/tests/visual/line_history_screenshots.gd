extends Node
## Captures History of these lines in numbered shots, dark then light: the
## Changes diff's menu on a selected line, that line's history (the lines
## chip, the commit count and the commit's change to the line), the blame's
## menu on HEAD's line 3, that line's history across the file's rename (the
## move, then the commit that added it), and lines only the working copy
## has; then, dark only, the minimum window width. Each shot prints the
## chip, the bar's count and the versions. Pass --repo=<the CLI's history
## fixture> --out=<directory> and launch windowed with GITBELLO_CONFIG set
## to a scratch file (read-only on the repository).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "src/login/auth.rs"

var _out: String = ""
var _step: int = 1
var _view: FileView = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("line_history_screenshots: pass --repo=<history fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready()):
		return
	var worktree: WorktreeView = page.active_view()
	_view = worktree.file_view()
	var list: FileHistoryList = _view.version_list()
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		# A line of the Changes diff and its menu.
		worktree.show_view(WorktreeView.View.CHANGES)
		var changes: ChangesView = page.changes()
		if not await _wait(func() -> bool: return session.change_count() == 2):
			return
		for row: int in changes.list().row_count():
			if changes.list().path_at(row) == FILE:
				changes.list().select_only(row)
		var diff: DiffView = changes.diff_panel().view()
		if not await _wait(func() -> bool: return _row_of(diff, 19) >= 0):
			return
		var at: int = _row_of(diff, 19)
		diff.select_only(at)
		diff.context_menu_requested.emit(at, Vector2(220, diff.row_top(at) + diff.row_height() * 0.5))
		await _shot("changes-diff-menu-" + mode, changes.context_menu(),
				diff.get_global_rect().position + Vector2(220, diff.row_top(at) + diff.row_height()))
		changes.context_menu().hide()
		# Its history: the commit that added it.
		Actions.run_action(&"file_history.lines")
		if not await _loaded(session) or not await _diff_shown():
			return
		await _shot("line-19-" + mode, null)
		# The blame's menu on HEAD's line 3.
		Actions.run_action(&"file_history.open")
		if not await _loaded(session):
			return
		list.select_only(1)
		if not await _wait(func() -> bool:
			return String(session.blame_info().get("state", "")) == "done" and _view.blame_view().row_count() == 20):
			return
		var blame: BlameView = _view.blame_view()
		blame.select_only(2)
		blame.context_menu_requested.emit(2, Vector2(420, blame.row_top(2) + blame.row_height() * 0.5))
		await _shot("blame-menu-" + mode, _view.blame_menu(),
				blame.get_global_rect().position + Vector2(420, blame.row_top(2) + blame.row_height()))
		_view.blame_menu().hide()
		# Line 3 across the rename: the move, then the commit that added it.
		Actions.run_action(&"file_history.lines")
		if not await _loaded(session) or not await _diff_shown():
			return
		await _shot("line-3-moved-" + mode, null)
		list.select_only(list.row_count() - 1)
		if not await _wait(func() -> bool:
			return String(session.slot_diff_info("lines").get("path", "")) == "src/auth.rs") or not await _diff_shown():
			return
		await _shot("line-3-added-" + mode, null)
		# Lines only the working copy has.
		worktree.show_view(WorktreeView.View.CHANGES)
		if not await _wait(func() -> bool: return _row_of(diff, 22) >= 0):
			return
		diff.select_lines(_row_of(diff, 21), _row_of(diff, 22))
		Actions.run_action(&"file_history.lines")
		if not await _loaded(session):
			return
		await _shot("new-lines-" + mode, null)
		Actions.run_action(&"file_history.close")
	# The minimum window width.
	Actions.run_action(&"view.theme_dark")
	worktree.open_file_history(FILE)
	_view.open_lines(FILE, "", "", 5, 12)
	get_window().size = Vector2i(get_window().min_size.x, 860)
	if not await _loaded(session) or not await _diff_shown():
		return
	await _shot("narrow", null)
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## The first row of `diff` with new line `number`, or -1.
func _row_of(diff: DiffView, number: int) -> int:
	for row: int in diff.row_count():
		var line: Dictionary = diff.row_data(row)
		if int(line.get("new", 0)) == number and int(line.get("kind", 0)) != 0:
			return row
	return -1


func _loaded(session: RepoSession) -> bool:
	await get_tree().process_frame
	return await _wait(func() -> bool:
		var info: Dictionary = session.file_history_info()
		return bool(info.get("open", false)) and not bool(info.get("loading", true)) \
				and not _view.is_loading())


## The selected version's change to the lines shows.
func _diff_shown() -> bool:
	for frame: int in 3:
		await get_tree().process_frame
	return await _wait(func() -> bool:
		var info: Dictionary = _view.session.slot_diff_info("lines")
		return String(info.get("state", "")) == "ready" and _view.lines_panel().view().row_count() > 0)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("line_history_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, with `popup` (a separate window) drawn in at `at` (in the
## window: the off-screen window's popups are kept on a screen).
func _shot(file_name: String, popup: Window, at: Vector2 = Vector2.ZERO) -> void:
	if popup != null and popup.visible:
		popup.position = get_window().position + Vector2i(at)
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var offset: Vector2i = popup.position - get_window().position
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), offset)
	elif popup != null:
		printerr("line_history_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	var versions: PackedStringArray = PackedStringArray()
	var list: FileHistoryList = _view.version_list()
	for row: int in list.row_count():
		versions.append("Uncommitted" if list.is_working_row(row) else String(list.version_at(row).get("subject", "")))
	print("SHOT %s | chip %s | %s | %s" % [path, _view.lines_chip().text if _view.lines_chip().visible else "-",
		_view.blame_status_text(), ", ".join(versions)])
