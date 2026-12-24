extends Node
## Files of a repository on an SSH host opened in apps (docs/SSH.md, Opening
## files in apps) through the stand-in host, one numbered screenshot per
## step, dark then light, each with a 2x crop of the toasts or the menu: the
## Changes list's menu with Open in ▸ (drawn in), a file that is slow to
## come, a save that landed (no toast, the new text in the diff), a file that
## changed on the host and one gone from it, Overwrite's and Recreate's Undo
## toasts, the Edit menu naming them (drawn in), a save that failed, two
## saves waiting for the host with the menu greyed "Disconnected from
## <host>", both sent, and Discard's Undo; each prints the toasts with their
## buttons. It leaves two saves unsent: run it a second time with `--reopen`
## (the same `--work`, `--out` and `GITBELLO_CONFIG`) for a new launch's
## toast, dark and light, and what Send does. The default app is replaced by
## a recorder: the script saves the copies itself.
## Builds its own repository in `--work`: an empty throwaway folder only,
## with `GITBELLO_CONFIG` set to a scratch file (the copies go beside it).
## `-- --work=<empty dir> --out=<dir> [--reopen --first-step=<n>]`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]
const HOST: String = "box.standin"
const FILES: PackedStringArray = ["README.md", "deploy.sh", "notes.txt", "server.conf"]

var _main: Main
var _page: RepoTab
var _work: String = ""
var _out: String = ""
var _step: int = 0
## The path the last Open handed to an app.
var _opened: String = ""
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	# Every frame draws, so a shot's `frame_post_draw` comes when nothing moves.
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var reopen: bool = false
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
		elif arg.begins_with("--first-step="):
			_step = int(arg.trim_prefix("--first-step=")) - 1
		elif arg == "--reopen":
			reopen = true
	if _out.is_empty() or _work.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("ssh_open_screenshots: needs --work, --out and GITBELLO_CONFIG")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	Core.enable_ssh_stand_in()
	var opener: Callable = RepoOps.opener
	RepoOps.opener = func(path: String) -> Error:
		_opened = path
		return OK
	var repo: String = _work.path_join("app")
	if not reopen:
		_build_repo(repo)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 800)
	if reopen:
		await _relaunched()
		RepoOps.opener = opener
		get_tree().quit(0)
		return
	for theme: String in ["dark", "light"]:
		_git(repo, ["checkout", "-q", "--", "."])
		await _walk(theme, repo)
	# Left unsent for `--reopen`.
	var copy: String = await _open_file("README.md")
	Core.set_ssh_stand_in_down(HOST, true)
	_save_copy(copy, "never sent\n")
	RepoOps.opener = opener
	get_tree().quit(0)


func _walk(theme: String, repo: String) -> void:
	Actions.run_action(StringName("view.theme_" + theme))
	for file: String in FILES:
		_write(repo, file, "%s, edited for %s\nsecond line\n" % [file, theme])
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_page = _main.open_repo("ssh://" + HOST + _host_path(repo))
	_page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _page.changes()
	await _until(func() -> bool: return _page.session.change_index("server.conf") >= 0, 20.0)
	_main.toasts().close_all()

	# The menu, and a file slow to come.
	await _select(changes, "README.md")
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	var sub: ActionMenu = changes.context_menu().submenu("Open in")
	await _until(func() -> bool: return bool(Core.apps("README.md").get("loaded", false)), 15.0)
	await _shot_menu(theme + "-open-menu", changes.context_menu(), changes.list().get_global_rect().position + Vector2(40, 60))
	print("  Open in: ", sub != null)
	changes.context_menu().hide()
	_page.ops()._opens[-2] = {"how": {}, "toast": null}
	_page.ops()._show_opening(-2, "README.md")
	await _shot_toasts(theme + "-opening")
	_page.ops()._end_open(-2)

	# A save lands without a word.
	var readme: String = await _open_file("README.md")
	print("  copy: ", readme)
	_save_copy(readme, "Saved in the app, sent by itself.\n")
	await _until(func() -> bool: return Core.host_copies().is_empty() \
			and FileAccess.get_file_as_string(repo.path_join("README.md")).begins_with("Saved in the app"), 20.0)
	await get_tree().create_timer(3.0).timeout
	await _shot(theme + "-sent", changes.diff_panel().get_global_rect())
	print("  toasts: %d · host has: %s" % [_main.toasts().toast_count(),
			FileAccess.get_file_as_string(repo.path_join("README.md")).c_escape()])

	# Changed there, and gone.
	var conf: String = await _open_file("server.conf")
	var script: String = await _open_file("deploy.sh")
	_write(repo, "server.conf", "changed on the host\n")
	DirAccess.remove_absolute(repo.path_join("deploy.sh"))
	_save_copy(conf, "changed in the app\n")
	_save_copy(script, "still wanted\n")
	await _until(func() -> bool: return _main.toasts().toast_count() == 2, 20.0)
	await _shot_toasts(theme + "-changed-and-gone")
	_main.toasts().press_fix("Overwrite")
	_main.toasts().press_fix("Recreate")
	await _until(func() -> bool: return _main.toasts().fix_labels() == PackedStringArray(["Undo", "Undo"]), 20.0)
	await _shot_toasts(theme + "-overwrote-and-recreated")
	await _bar_menu(theme + "-edit-menu", "Edit")
	_main.toasts().close_all()

	# A folder in the file's place: the send fails.
	var notes: String = await _open_file("notes.txt")
	DirAccess.remove_absolute(repo.path_join("notes.txt"))
	DirAccess.make_dir_recursive_absolute(repo.path_join("notes.txt/sub"))
	_save_copy(notes, "no room\n")
	await _until(func() -> bool: return _main.toasts().toast_count() == 1, 20.0)
	await _shot_toasts(theme + "-failed")
	_main.toasts().press_fix("Discard")
	await _until(func() -> bool: return _main.toasts().fix_labels() == PackedStringArray(["Undo"]), 10.0)
	await _shot_toasts(theme + "-discarded")
	_main.toasts().close_all()
	DirAccess.remove_absolute(repo.path_join("notes.txt/sub"))
	DirAccess.remove_absolute(repo.path_join("notes.txt"))

	# The host is away: two saves wait.
	Core.set_ssh_stand_in_down(HOST, true)
	_page.session.refresh()
	await _until(func() -> bool: return not _page.disconnected_host().is_empty(), 20.0)
	_save_copy(readme, "saved while the host was away\n")
	_save_copy(conf, "so was this\n")
	await _until(func() -> bool: return Core.host_copies().size() == 2 \
			and "2 files waiting for " + HOST in _main.toasts().toast_texts(), 30.0)
	await _shot_toasts(theme + "-waiting")
	changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(10, 10))
	await _shot_menu(theme + "-disconnected-menu", changes.context_menu(), changes.list().get_global_rect().position + Vector2(40, 60))
	changes.context_menu().hide()
	Core.set_ssh_stand_in_down(HOST, false)
	_main.toasts().press_fix("Retry")
	await _until(func() -> bool: return "Sent 2 files to " + HOST in _main.toasts().toast_texts(), 30.0)
	await _shot_toasts(theme + "-sent-late")
	_page.disconnected_bar().retry()
	await _until(func() -> bool: return _page.disconnected_host().is_empty(), 20.0)


## A new launch with a save the last one never sent.
func _relaunched() -> void:
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _until(func() -> bool: return _main.toasts().toast_count() > 0, 20.0)
		await _shot_toasts(theme + "-launch")
	_main.toasts().press_fix("Send")
	await _until(func() -> bool: return "Sent README.md to " + HOST in _main.toasts().toast_texts(), 30.0)
	await _shot_toasts("light-launch-sent")


## Opens `file` from Changes; returns the copy an app would get.
func _open_file(file: String) -> String:
	_opened = ""
	OpenWith.open_path(_page.session.toplevel().path_join(file))
	await _until(func() -> bool: return not _opened.is_empty(), 20.0)
	return _opened


func _save_copy(path: String, text: String) -> void:
	_write(path.get_base_dir(), path.get_file(), text)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "core.autocrlf", "false"])
	for file: String in FILES:
		_write(repo, file, file + "\nsecond line\n")
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "Start"]))
	print("work: ", repo)


## The toasts on screen, printed, with a 2x crop of them.
func _shot_toasts(step: String) -> void:
	await _frames(40)
	var toasts: Toasts = _main.toasts()
	print("  toasts: %s · %s · fixes %s" % [toasts.toast_texts(), toasts.toast_messages(), toasts.fix_labels()])
	var crop: Rect2 = Rect2()
	for child: Node in toasts.find_children("*", "PanelContainer", true, false):
		var rect: Rect2 = (child as Control).get_global_rect()
		crop = crop.merge(rect) if crop.has_area() else rect
	await _shot(step, crop.grow(8))


## A menu bar menu, drawn into the shot, its items printed.
func _bar_menu(step: String, title: String) -> void:
	var bar: AppMenuBar = _main.menu_bar()
	var popup: ActionMenu = bar.menu(title)
	bar.labels(title)
	var index: int = 0
	for i: int in bar.get_menu_count():
		if String(AppMenuBar.MENUS[i][0]) == title:
			index = i
	var at: Vector2 = Vector2(8 + 60 * index, bar.size.y)
	popup.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(at), Vector2i.ZERO))
	await _shot_menu(step, popup, at)
	popup.hide()


## Selects `path` in the Changes list and waits for its diff to load.
func _select(changes: ChangesView, path: String) -> bool:
	# A lambda captures locals by value: the row comes back in an array.
	var found: Array[int] = [-1]
	await _until(func() -> bool:
		for row: int in changes.list().row_count():
			if changes.list().path_at(row) == path:
				found[0] = row
		return found[0] >= 0, 15.0)
	var index: int = found[0]
	if index < 0:
		printerr("ssh_open_screenshots: %s is not in Changes" % path)
		return false
	changes.list().select_only(index)
	await _until(func() -> bool:
		var info: Dictionary = _page.session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready", 20.0)
	return true


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func _host_path(path: String) -> String:
	var slashed: String = path.replace("\\", "/")
	if slashed.length() > 1 and slashed[1] == ":":
		return "/" + slashed[0].to_lower() + slashed.substr(2)
	return slashed


func _write(dir: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(dir.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## The window as `NN-step.png`, and `crop` of it at 2x as `NN-step-2x.png`
## (none for an empty rect).
func _shot(step: String, crop: Rect2) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_save(root.get_texture().get_image(), step, crop)


func _save(image: Image, step: String, crop: Rect2) -> void:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path)
	var area: Rect2i = Rect2i(crop).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if area.has_area():
		var part: Image = image.get_region(area)
		part.resize(area.size.x * 2, area.size.y * 2, Image.INTERPOLATE_NEAREST)
		part.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step]))


## The window with `popup` drawn in at `anchor`, its items printed, and a
## 2x crop of the menu.
func _shot_menu(step: String, popup: ActionMenu, anchor: Vector2) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var crop: Rect2 = Rect2()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		crop = Rect2(where, menu.get_size())
	else:
		printerr("ssh_open_screenshots: %s: the menu did not open" % step)
	_save(image, step, crop)
	if popup != null:
		_print_items(popup, "  ")


## A menu's items with why greyed ones are, submenus indented under theirs.
func _print_items(popup: PopupMenu, indent: String) -> void:
	for i: int in popup.item_count:
		var line: String = "──" if popup.is_item_separator(i) else popup.get_item_text(i)
		if popup.is_item_disabled(i):
			line += "  (disabled: %s)" % popup.get_item_tooltip(i)
		print(indent, line)
		var sub: PopupMenu = popup.get_item_submenu_node(i)
		if sub != null:
			_print_items(sub, indent + "    ")


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
