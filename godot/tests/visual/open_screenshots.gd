extends Node
## Open in the default app, in numbered shots with the menus
## drawn in: the Changes list's and a text diff's menus with Open in ▸ beside
## them, an image side's, a History file's, Home's row menu and "No local
## changes" without Open in editor, and Settings without Editor; then, with
## this machine's apps (Open in ▸ names the default app and lists the
## others), the list's menu before the lookup lands ("Default app") and the
## list's and diff's menus in the light theme. Every menu's items are printed.
## Nothing is opened. Pass --fixtures=<CLI fixture dir with repo-1 and the
## images fixtures> --clean=<a repository without changes> --out=<directory>
## and set GITBELLO_CONFIG to a scratch config (with its library) before
## launching windowed (read-only on the repositories).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 60_000

var _out: String = ""
var _step: int = 1
var _main: Main = null
## Where the next menu was asked to open, in window coordinates: popups of an
## off-screen window are moved onto the screen, so they are drawn in here.
var _anchor: Vector2 = Vector2.ZERO
## A submenu drawn to the right of the next shot's menu (its title), or "".
var _beside: String = ""
var _opener: Callable = Callable()


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var fixtures: String = ""
	var clean: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--fixtures="):
			fixtures = arg.trim_prefix("--fixtures=")
		elif arg.begins_with("--clean="):
			clean = arg.trim_prefix("--clean=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if fixtures.is_empty() or clean.is_empty() or _out.is_empty():
		printerr("open_screenshots: pass --fixtures=<dir> --clean=<repo> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_opener = RepoOps.opener
	RepoOps.opener = func(_path: String) -> Error: return OK
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	Actions.run_action(&"view.theme_dark")

	# Changes: the list's menu on an image, then the image's side menu.
	var page: RepoTab = _main.open_repo(fixtures.path_join("images"))
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() >= 6):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	if not await _select(changes, session, "logo.png"):
		return
	var images: ImageDiffView = changes.diff_panel().image_view()
	if not await _wait(func() -> bool: return images.texture(ImageDiffView.OLD) != null and images.texture(ImageDiffView.NEW) != null):
		return
	if not await _apps("logo.png"):
		return
	var list: VirtualList = changes.list()
	_anchor = list.get_global_rect().position + Vector2(120, list.row_height() * (list.cursor + 0.5))
	_beside = tr("Open in")
	list.context_menu_requested.emit(list.cursor, Vector2(120, list.row_height() * (list.cursor + 0.5)))
	await _shot("changes-list-menu", changes.context_menu())
	changes.context_menu().hide()
	_anchor = images.get_global_rect().position + images.side_rect(ImageDiffView.OLD).get_center()
	_right_click(images, images.side_rect(ImageDiffView.OLD).get_center())
	await _shot("image-old-side-menu", changes.diff_panel().image_menu())
	changes.diff_panel().image_menu().hide()

	# History: a commit file's menu.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var commits: CommitList = page.history().commit_list()
	if not await _wait(func() -> bool: return commits.row_count() >= 2):
		return
	commits.select_only(0)
	if not await _wait(func() -> bool: return String(session.commit_diff_info().get("state", "")) == "ready"):
		return
	for frame: int in 10:
		await get_tree().process_frame
	if not await _apps(details.files().path_at(0)):
		return
	_anchor = details.files().get_global_rect().position + Vector2(80, details.files().row_height() * 0.5)
	_beside = tr("Open in")
	details.files().context_menu_requested.emit(0, Vector2(80, details.files().row_height() * 0.5))
	await _shot("history-file-menu", details.file_menu())
	details.file_menu().hide()

	# A text diff's menu, in repo-1's Changes.
	var text_page: RepoTab = _main.open_repo(fixtures.path_join("repo-1"))
	var text_session: RepoSession = text_page.session
	if not await _wait(func() -> bool: return text_session.is_ready() and text_session.change_count() > 0):
		return
	text_page.show_view(WorktreeView.View.CHANGES)
	var text_changes: ChangesView = text_page.changes()
	text_changes.list().select_only(0)
	var diff: DiffView = text_changes.diff_panel().view()
	if not await _wait(func() -> bool: return diff.row_count() > 0):
		return
	if not await _apps(text_changes.list().path_at(0)):
		return
	_anchor = diff.get_global_rect().position + Vector2(300, diff.row_height() * 2.5)
	_beside = tr("Open in")
	diff.context_menu_requested.emit(2, Vector2(300, diff.row_height() * 2.5))
	await _shot("changes-diff-menu", text_changes.context_menu())
	text_changes.context_menu().hide()

	# A repository without changes: "No local changes" has no Open in editor.
	var clean_page: RepoTab = _main.open_repo(clean)
	if not await _wait(func() -> bool: return clean_page.session.is_ready() and clean_page.session.change_count() == 0):
		return
	clean_page.show_view(WorktreeView.View.CHANGES)
	await _shot("no-local-changes", null)

	# Home's row menu.
	_main.open_home()
	await get_tree().process_frame
	var home: Home = _main.home()
	if not await _wait(func() -> bool: return not home.listed().is_empty()):
		return
	var row: Control = home.row_for(home.listed()[0])
	_anchor = row.get_global_rect().position + Vector2(200, 12)
	_beside = tr("Open in")
	_right_click(row, Vector2(200, 12))
	await _shot("home-row-menu", home.row_menu())
	home.row_menu().hide()

	# Settings, General.
	_main.settings_window().open()
	await _shot_window("settings-general", _main.settings_window())
	_main.settings_window().hide()

	# Open in ▸ before its lookup lands: a source with no apps yet.
	_main.open_repo(fixtures.path_join("images"))
	page.show_view(WorktreeView.View.CHANGES)
	await get_tree().process_frame
	Core.use_fake_apps({"apps": {}})
	_anchor = list.get_global_rect().position + Vector2(120, list.row_height() * (list.cursor + 0.5))
	_beside = tr("Open in")
	list.context_menu_requested.emit(list.cursor, Vector2(120, list.row_height() * (list.cursor + 0.5)))
	await _shot("changes-list-menu-looking-up", changes.context_menu())
	changes.context_menu().hide()
	Core.use_fake_apps({})

	# The light theme.
	Actions.run_action(&"view.theme_light")
	if not await _apps("logo.png"):
		return
	_beside = tr("Open in")
	list.context_menu_requested.emit(list.cursor, Vector2(120, list.row_height() * (list.cursor + 0.5)))
	await _shot("changes-list-menu-light", changes.context_menu())
	changes.context_menu().hide()
	_main.open_repo(fixtures.path_join("repo-1"))
	text_page.show_view(WorktreeView.View.CHANGES)
	if not await _apps(text_changes.list().path_at(0)):
		return
	_anchor = diff.get_global_rect().position + Vector2(300, diff.row_height() * 2.5)
	_beside = tr("Open in")
	diff.context_menu_requested.emit(2, Vector2(300, diff.row_height() * 2.5))
	await _shot("changes-diff-menu-light", text_changes.context_menu())
	text_changes.context_menu().hide()

	while _main.tab_count() > 0:
		_main.close_tab(0)
	RepoOps.opener = _opener
	get_tree().quit(0)


func _right_click(control: Control, at: Vector2) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_RIGHT
	event.pressed = true
	event.position = at
	event.global_position = control.get_global_transform_with_canvas() * at
	if control.gui_input.get_connections().is_empty():
		control._gui_input(event)
	else:
		control.gui_input.emit(event)


## Highlights `path` in Changes and waits for its diff.
func _select(changes: ChangesView, session: RepoSession, path: String) -> bool:
	var index: int = -1
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			index = row
	if index < 0:
		printerr("open_screenshots: %s is not in Changes" % path)
		get_tree().quit(1)
		return false
	changes.list().select_only(index)
	return await _wait(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready")


## Waits for the apps of `path`'s type (Open in ▸) to be looked up.
func _apps(path: String) -> bool:
	Core.request_apps(path)
	return await _wait(func() -> bool: return bool(Core.apps(path).get("loaded", false)))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("open_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, with `popup` (a separate window) drawn in where it shows.
func _shot(file_name: String, popup: Window) -> void:
	for frame: int in 20:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(_anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		if popup is PopupMenu:
			_print_items(file_name, popup as PopupMenu, "")
		var child: ActionMenu = null
		if popup is ActionMenu and not _beside.is_empty():
			child = (popup as ActionMenu).submenu(_beside)
		if child != null:
			child.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
			for frame: int in 5:
				await get_tree().process_frame
			var sub_image: Image = child.get_texture().get_image()
			child.hide()
			sub_image.convert(image.get_format())
			var at_side: Vector2i = where + Vector2i(menu.get_width() - 4, 0)
			at_side.x = clampi(at_side.x, 0, maxi(0, image.get_width() - sub_image.get_width()))
			image.blit_rect(sub_image, Rect2i(Vector2i.ZERO, sub_image.get_size()), at_side)
		_beside = ""
	elif popup != null:
		printerr("open_screenshots: %s: the menu did not open" % file_name)
	_save(image, file_name)


func _print_items(file_name: String, popup: PopupMenu, indent: String) -> void:
	for i: int in popup.item_count:
		if popup.is_item_separator(i):
			print("%s %s---- %s" % [file_name, indent, popup.get_item_text(i)])
			continue
		var line: String = popup.get_item_text(i)
		if popup.is_item_disabled(i):
			line += "  (disabled: %s)" % popup.get_item_tooltip(i)
		print("%s %s%s" % [file_name, indent, line])
		var child: PopupMenu = popup.get_item_submenu_node(i)
		if child != null:
			_print_items(file_name, child, indent + "  ")


func _shot_window(file_name: String, window: Window) -> void:
	for frame: int in 20:
		await get_tree().process_frame
	_save(window.get_texture().get_image(), file_name)


func _save(image: Image, file_name: String) -> void:
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
