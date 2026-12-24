extends Node
## Move… and Locate… on worktree chips in the real app, one numbered
## screenshot per step, dark then light: a chip's menu with Move…, Move's
## form named after the branch, with the branch's folder taken (`-2`) and on
## a detached worktree (the field on its folder, "Already here"), a locked
## worktree's menu (Move… greyed), the toast with Undo after a move; a folder
## moved by hand: the missing panel, its menu with Locate…, a wrong folder
## refused, the worktree located; Delete… on a missing worktree and the
## Repository menu with Prune. Menus are drawn in and their items printed.
## Builds its own repository in `--work` and moves worktrees there: an empty
## throwaway folder only, with `GITBELLO_CONFIG` set to a scratch file.
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]

var _main: Main
var _page: RepoTab
var _work: String = ""
var _out: String = ""
var _step: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	# Every frame draws, so a shot's `frame_post_draw` comes when nothing moves.
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
	if _out.is_empty() or _work.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	for theme: String in ["dark", "light"]:
		await _walk(theme)
	get_tree().quit(0)


## Every step in theme `theme`, on a repository of its own.
func _walk(theme: String) -> void:
	var work: String = _work.path_join(theme)
	var repo: String = work.path_join("app")
	_build_repo(work, repo)
	if _main == null:
		_main = MAIN.instantiate() as Main
		root.add_child(_main)
		root.content_scale_factor = 1.0
		root.size = Vector2i(1280, 800)
	Actions.run_action(StringName("view.theme_" + theme))
	_page = _main.open_repo(repo)
	await _until(func() -> bool: return _session().is_ready() and _session().worktrees().size() == 6)
	for wt: Dictionary in _page.worktrees():
		_page.strip().set_pinned(String(wt["path"]), true)
	# Something else already lives where `search` would go.
	var search_folder: String = _session().worktree_path_for("search")
	DirAccess.make_dir_recursive_absolute(search_folder)
	_write(search_folder, "notes.txt", "notes\n")
	await _frames(30)
	var form: FormDialog = _page.ops().form()

	# Move… on a chip's menu, and its form named after the branch.
	await _chip_menu("wt-login", theme + "-chip-menu")
	_page.close_menu()
	await _open_move("wt-login")
	await _shot_window(form, theme + "-move-form")
	form.hide()
	# The branch's folder taken: `-2`.
	await _open_move("wt-search")
	await _shot_window(form, theme + "-move-taken")
	form.hide()
	# A detached worktree: the field on its own folder.
	await _open_move("wt-spike")
	await _shot_window(form, theme + "-move-detached")
	form.hide()
	# Locked: Move… greyed, saying why.
	await _chip_menu("wt-locked", theme + "-locked-menu")
	_page.close_menu()

	# A move, and its toast with Undo.
	await _open_move("wt-login")
	form.submit()
	await _until(func() -> bool: return not _worktree("login").is_empty(), 20.0)
	await _frames(10)
	await _shot(theme + "-moved-toast", "Edit → Undo: %s (%s)" % [Actions.get_action(&"edit.undo").menu_label,
			"enabled" if Actions.is_enabled(&"edit.undo") else "disabled"])

	# A folder moved by hand: the missing panel, its menu, Locate….
	var gone: String = String(_worktree("wt-gone").get("path", ""))
	var moved: String = work.path_join("moved by hand")
	DirAccess.rename_absolute(gone, moved)
	_session().refresh()
	await _until(func() -> bool: return bool(_worktree("wt-gone").get("prunable", false)), 20.0)
	_page.show_worktree(gone)
	await _frames(10)
	await _shot(theme + "-missing-panel", _page.missing_text().replace("\n", " "))
	await _chip_menu("wt-gone", theme + "-missing-menu")
	_page.close_menu()
	var plain: String = work.path_join("plain")
	DirAccess.make_dir_recursive_absolute(plain)
	_page.ops().locate_worktree_at(gone, plain)
	await _frames(60)
	await _shot(theme + "-locate-refused", "a plain folder picked")
	_page.ops().locate_worktree_at(gone, moved)
	await _until(func() -> bool: return _page.missing_worktree().is_empty() and _page.session.is_ready(), 20.0)
	await _until(func() -> bool: return _page.history().commit_list().row_count() > 0, 20.0)
	await _frames(20)
	await _shot(theme + "-located", "shown: %s" % _page.active_view().worktree_path())

	# Delete… on a missing worktree, then Prune in the Repository menu.
	_page.show_worktree(_page.main_worktree())
	await _until(func() -> bool: return _page.session.is_ready(), 20.0)
	var doomed: String = String(_worktree("wt-doomed").get("path", ""))
	_remove_tree(doomed)
	_session().refresh()
	await _until(func() -> bool: return bool(_worktree("wt-doomed").get("prunable", false)), 20.0)
	_page.show_worktree(doomed)
	await _frames(10)
	_page.missing_buttons()[1].pressed.emit()
	await _until(func() -> bool: return form.visible, 10.0)
	await _shot_window(form, theme + "-delete-missing")
	form.hide()
	var bar: AppMenuBar = _main.menu_bar()
	var popup: ActionMenu = bar.menu("Repository")
	bar.labels("Repository")
	# Under its title (File, Edit, View, then Repository at 1280 px in English).
	var anchor: Vector2 = Vector2(140, bar.size.y)
	popup.popup(Rect2i(Vector2i(bar.get_screen_position() + anchor), Vector2i.ZERO))
	await _shot_menu(theme + "-repository-menu", popup, bar.get_global_rect().position + anchor)
	popup.hide()
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_main.toasts().close_all()
	await _frames(10)


## Opens Move… on the worktree in folder `folder`, the way its chip's menu does.
func _open_move(folder: String) -> void:
	_page.strip().worktree_menu_requested.emit(_worktree(folder), Vector2(400, 60))
	await _frames(2)
	_page.press_menu("Move…")
	await _until(func() -> bool: return _page.ops().form().visible, 10.0)


## The chip menu of the worktree in folder `folder`, drawn into the shot.
func _chip_menu(folder: String, step: String) -> void:
	var wt: Dictionary = _worktree(folder)
	var chip_at: Vector2 = Vector2(400, 60)
	for chip: WorktreeChip in _page.strip().chips():
		if String(chip.worktree.get("path", "")) == String(wt.get("path", "")):
			chip_at = chip.get_global_rect().position + Vector2(0, chip.size.y)
	_page.strip().worktree_menu_requested.emit(wt, chip_at)
	await _shot_menu(step, _page.context_menu() as ActionMenu, chip_at)


func _session() -> RepoSession:
	return _page.session


func _worktree(folder: String) -> Dictionary:
	for wt: Dictionary in _session().worktrees():
		if String(wt["path"]).replace("\\", "/").ends_with("/" + folder):
			return wt
	return {}


## `repo` with worktrees: `wt-login` on `login`, `wt-search` on `search`
## (`_walk` takes the folder its branch would get), `wt-spike` detached,
## `wt-locked` locked, `wt-gone` and `wt-doomed` (their folders go later).
func _build_repo(work: String, repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "README.md", "# App\n")
	_commit(repo, "Initial commit")
	for pair: Array in [["login", "wt-login"], ["search", "wt-search"], ["locked", "wt-locked"],
			["gone", "wt-gone"], ["doomed", "wt-doomed"]]:
		_git(repo, ["worktree", "add", "-q", "-b", pair[0], "../" + String(pair[1])])
	_git(repo, ["worktree", "add", "-q", "--detach", "../wt-spike", "main"])
	_git(repo, ["worktree", "lock", "../wt-locked"])
	print("work: ", work)


func _write(dir: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(dir.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


func _commit(dir: String, message: String) -> void:
	_git(dir, ["add", "-A"])
	_git(dir, AUTHOR + PackedStringArray(["commit", "-q", "-m", message]))


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


static func _remove_tree(path: String) -> void:
	var dir: DirAccess = DirAccess.open(path)
	if dir == null:
		return
	dir.include_hidden = true
	for file: String in dir.get_files():
		dir.remove(file)
	for sub: String in dir.get_directories():
		_remove_tree(path.path_join(sub))
	DirAccess.remove_absolute(path)


func _shot(step: String, note: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	root.get_texture().get_image().save_png(path)
	print("SHOT ", path, " · ", note)


## The window with `popup` (a window of its own) drawn in at `anchor`, the
## window-local point it opened at (the OS keeps the popup itself on screen),
## and its items printed.
func _shot_menu(step: String, popup: ActionMenu, anchor: Vector2) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
	else:
		printerr("worktree_move_screenshots: %s: the menu did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path)
	if popup != null:
		for i: int in popup.item_count:
			var line: String = "──" if popup.is_item_separator(i) else popup.get_item_text(i)
			if popup.is_item_disabled(i):
				line += "  (disabled: %s)" % popup.get_item_tooltip(i)
			print("  ", line)


func _shot_window(window: FormDialog, step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	window.get_texture().get_image().save_png(path)
	print("SHOT ", path, " · folder: ", _page.ops().folder_preview_text(), " · error: ", window.error_text(),
			" · facts: ", window.item_facts("folder"))


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
