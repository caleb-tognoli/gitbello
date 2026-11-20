extends Node
## Shelving lines in numbered shots, menus drawn in and their items printed
## (greyed ones with why): f.txt with line 9 unticked, the diff's menu with
## Shelve lines…, the list header's menu, Shelve selected…'s form and the
## Changes list after it (only the ticked line left f.txt), the shelf's
## preview, Shelve lines… on the line left (its form, then the list), both
## shelves restored onto each other's lines, a new file's diff menu (Shelve
## lines… greyed), then the diff's menu, the list after Shelve selected… and
## the shelf's preview in the light theme. `--before` (a build without
## Shelve lines…) shoots the first five only, under the same names.
## Builds its own repository in `--work` and shelves and restores there: an
## empty throwaway folder only, with `GITBELLO_CONFIG` set to a scratch file.
## `-- --work=<empty dir> --out=<dir> [--before]`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const BASE: String = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"
const EDITED: String = "1\ntwo\n3\n4\n5\n6\n7\n8\nnine\n10\n"

var _main: Main
var _page: RepoTab
var _out: String = ""
var _step: int = 0
## Where the next menu opens, in window coordinates (an off-screen window's
## popups are moved onto the screen, so they are drawn in here).
var _anchor: Vector2 = Vector2.ZERO
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	var before: bool = false
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg == "--before":
			before = true
	if _out.is_empty() or work.is_empty():
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("app")
	_build_repo(repo)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	Actions.run_action(&"view.theme_dark")
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	await _until(func() -> bool: return session.is_ready() and session.change_count() == 3)
	_page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = _page.changes()
	var diff: DiffView = view.diff_view()
	var form: FormDialog = _page.ops().form()

	# notes.txt and line 9 of f.txt unticked.
	session.pick_files(PackedStringArray(["notes.txt"]), false)
	session.select_change("f.txt", false)
	await _until(func() -> bool: return _row(diff, "nine") >= 0)
	session.pick_lines(_lines(diff, ["9", "nine"]), false)
	await _shot("f-line-9-unticked", null)
	diff.select_lines(_row(diff, "2"), _row(diff, "two"))
	_anchor = diff.get_global_rect().position + Vector2(240, diff.row_height() * (_row(diff, "two") + 1.5))
	diff.context_menu_requested.emit(_row(diff, "two"), _anchor - diff.get_global_rect().position)
	await _shot("diff-menu", view.context_menu())
	view.context_menu().hide()
	_anchor = view.list_header().get_global_rect().position + Vector2(160, 24)
	view.list_header().context_menu_requested.emit(_anchor - view.list_header().get_global_rect().position)
	await _shot("header-menu", view.context_menu())
	view.context_menu().hide()
	Actions.run_action(&"changes.shelve_checked")
	await _until(func() -> bool: return form.visible)
	(form.field("name") as LineEdit).text = "Half of f.txt"
	await _shot_window(form, "shelve-selected-form")
	form.submit()
	await _until(func() -> bool: return session.shelves().size() == 1 and session.change_count() <= 2)
	await _frames(20)
	await _shot("after-shelve-selected", null)
	print("f.txt: ", read(repo, "f.txt").c_escape())
	if before:
		_quit()
		return

	# The shelf holds only the ticked line.
	_page.show_view(WorktreeView.View.SHELVES)
	await _until(func() -> bool: return diff.row_count() > 0 and _row(diff, "two") >= 0)
	await _shot("shelf-preview", null)

	# Shelve lines… on the line left.
	_page.show_view(WorktreeView.View.CHANGES)
	session.select_change("f.txt", false)
	await _until(func() -> bool: return _row(diff, "nine") >= 0 and _row(diff, "two") < 0)
	diff.select_lines(_row(diff, "9"), _row(diff, "nine"))
	Actions.run_action(&"changes.shelve_lines")
	await _until(func() -> bool: return form.visible)
	await _shot_window(form, "shelve-lines-form")
	form.submit()
	await _until(func() -> bool: return session.shelves().size() == 2 and session.change_index("f.txt") < 0)
	await _shot("after-shelve-lines", null)

	# Restore both: the older goes onto the line the newer brought back.
	for shelf: Dictionary in session.shelves():
		var job: int = _page.ops().restore_shelf(shelf)
		await _until(func() -> bool: return job < 0 or not _has_shelf(session, String(shelf["oid"])))
	await _until(func() -> bool: return session.change_index("f.txt") >= 0 and session.change_index("g.txt") >= 0)
	session.select_change("f.txt", false)
	await _until(func() -> bool: return _row(diff, "two") >= 0 and _row(diff, "nine") >= 0)
	await _shot("both-restored", null)
	print("f.txt: ", read(repo, "f.txt").c_escape())

	# A new file: its lines go whole.
	_write(repo, "new.txt", "one\ntwo\n")
	await _until(func() -> bool: return session.change_index("new.txt") >= 0)
	session.select_change("new.txt", false)
	await _until(func() -> bool: return _row(diff, "one") >= 0)
	diff.select_lines(_row(diff, "one"), _row(diff, "one"))
	_anchor = diff.get_global_rect().position + Vector2(240, diff.row_height() * 2.5)
	diff.context_menu_requested.emit(_row(diff, "one"), _anchor - diff.get_global_rect().position)
	await _shot("new-file-diff-menu", view.context_menu())
	view.context_menu().hide()

	# Light: the diff's menu, Shelve selected… again, the shelf's preview.
	Actions.run_action(&"view.theme_light")
	DirAccess.remove_absolute(repo.path_join("new.txt"))
	await _until(func() -> bool: return session.change_index("new.txt") < 0)
	session.select_change("f.txt", false)
	await _until(func() -> bool: return _row(diff, "nine") >= 0)
	session.pick_lines(_lines(diff, ["9", "nine"]), false)
	diff.select_lines(_row(diff, "2"), _row(diff, "two"))
	_anchor = diff.get_global_rect().position + Vector2(240, diff.row_height() * (_row(diff, "two") + 1.5))
	diff.context_menu_requested.emit(_row(diff, "two"), _anchor - diff.get_global_rect().position)
	await _shot("diff-menu-light", view.context_menu())
	view.context_menu().hide()
	Actions.run_action(&"changes.shelve_checked")
	await _until(func() -> bool: return form.visible)
	(form.field("name") as LineEdit).text = "Half of f.txt"
	form.submit()
	await _until(func() -> bool: return session.shelves().size() == 1 and session.change_count() <= 2)
	await _frames(20)
	await _shot("after-shelve-selected-light", null)
	_page.show_view(WorktreeView.View.SHELVES)
	await _until(func() -> bool: return diff.row_count() > 0 and _row(diff, "two") >= 0)
	await _shot("shelf-preview-light", null)
	_quit()


func _quit() -> void:
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "f.txt", BASE)
	_write(repo, "g.txt", "g\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "commit", "-q", "-m", "base"])
	_write(repo, "f.txt", EDITED)
	_write(repo, "g.txt", "g2\n")
	_write(repo, "notes.txt", "not ticked\n")
	_git(repo, ["config", "user.name", "Ada"])
	_git(repo, ["config", "user.email", "ada@example.com"])


func _write(repo: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func read(repo: String, file: String) -> String:
	return FileAccess.get_file_as_string(repo.path_join(file))


static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)


static func _has_shelf(session: RepoSession, oid: String) -> bool:
	for shelf: Dictionary in session.shelves():
		if String(shelf["oid"]) == oid:
			return true
	return false


## The first row whose changed line reads `text`, or -1.
static func _row(diff: DiffView, text: String) -> int:
	return _row_and_line(diff, text).x


## The row and diff line index of the changed line reading `text` (either
## side of a side-by-side row), or -1s.
static func _row_and_line(diff: DiffView, text: String) -> Vector2i:
	for row: int in diff.row_count():
		var data: Dictionary = diff.row_data(row)
		for side: Dictionary in [data, data.get("left", {}), data.get("right", {})]:
			if int(side.get("kind", -1)) in [DiffView.KIND_ADDED, DiffView.KIND_REMOVED] 					and String(side.get("text", "")) == text:
				return Vector2i(row, int(side.get("index", -1)))
	return Vector2i(-1, -1)


static func _lines(diff: DiffView, texts: Array[String]) -> PackedInt32Array:
	var out: PackedInt32Array = PackedInt32Array()
	for text: String in texts:
		var found: Vector2i = _row_and_line(diff, text)
		if found.y >= 0:
			out.append(found.y)
	return out


## The window, with `popup` drawn in where it opened and its items printed.
func _shot(step: String, popup: PopupMenu) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(_anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		for i: int in popup.item_count:
			if popup.is_item_separator(i):
				continue
			var line: String = popup.get_item_text(i)
			if popup.is_item_disabled(i):
				line += "  (disabled: %s)" % popup.get_item_tooltip(i)
			print("  %s: %s" % [step, line])
	elif popup != null:
		printerr("shelve_lines_screenshots: %s: the menu did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path, " · ", " | ".join(_page.session.change_paths(0, _page.session.change_count())))


func _shot_window(window: Window, step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	window.get_texture().get_image().save_png(path)
	print("SHOT ", path)


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("shelve_lines_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
