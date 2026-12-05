extends Node
## Encodings in diffs, in numbered shots, dark then light: the "Byte order
## mark added" card with Restore BOM and Show diff, its diff with the row
## first (unified and side by side), a BOM removed beside an edit, a UTF-16
## file diffed as read-only text (its header path's tooltip printed), a file
## saved as UTF-16 with the "Encoding: UTF-8 → UTF-16 LE" row, the list menu
## with Restore BOM, the toast after restoring from the card (then undone)
## and History's encoding-only card; each diff shot with a 2x crop of its
## first rows. Pass --repo=<the CLI's `encoding` fixture> --out=<directory>
## and set GITBELLO_CONFIG to a scratch config (it saves the text mode)
## before launching windowed. It restores a file and undoes it: throwaway
## fixtures only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 60_000

var _out: String = ""
var _step: int = 1
var _main: Main = null
var _anchor: Vector2 = Vector2.ZERO


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("encoding_screenshots: pass --repo=<encoding fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() == 4):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var panel: DiffPanel = changes.diff_panel()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		# Each theme starts with the cards (Show diff is kept per file).
		DiffPanel._eol_full.clear()
		panel.choose_mode("unified")
		if not await _select(changes, session, "Program.cs"):
			return
		await _shot("%s-card-bom-added" % theme, panel)
		panel.card_action.emit("eol_show_diff")
		await _shot("%s-bom-row-unified" % theme, panel)
		panel.choose_mode("split")
		await _shot("%s-bom-row-split" % theme, panel)
		panel.choose_mode("unified")
		if not await _select(changes, session, "notes.md"):
			return
		await _shot("%s-bom-removed-with-edit" % theme, panel)
		if not await _select(changes, session, "app.rc"):
			return
		print("app.rc path tooltip: ", panel.path_tooltip().replace("\n", " | "))
		await _shot("%s-utf16-read-only" % theme, panel)
		if not await _select(changes, session, "setup.ps1"):
			return
		await _shot("%s-encoding-row-unified" % theme, panel)
		panel.choose_mode("split")
		await _shot("%s-encoding-row-split" % theme, panel)
		panel.choose_mode("unified")
		# The list menu, then Restore BOM from the card and its toast.
		if not await _select(changes, session, "Program.cs"):
			return
		var row: int = changes.list().cursor
		var click: Vector2 = Vector2(120.0, changes.list().row_height() * (row + 0.5))
		_anchor = changes.list().get_global_rect().position + click
		changes.list().context_menu_requested.emit(row, click)
		await _shot("%s-list-menu" % theme, null, changes.context_menu())
		changes.context_menu().hide()
		DiffPanel._eol_full.clear()
		if not await _select(changes, session, "notes.md") or not await _select(changes, session, "Program.cs"):
			return
		panel.card_action.emit("bom_restore")
		if not await _wait(func() -> bool: return session.change_count() == 3):
			return
		await _shot("%s-restored-toast" % theme, null)
		changes.undo_discard()
		if not await _wait(func() -> bool: return session.change_count() == 4):
			return
		page.show_view(WorktreeView.View.HISTORY)
		var commits: CommitList = page.history().commit_list()
		if not await _wait(func() -> bool: return commits.row_count() == 2):
			return
		commits.select_only(0)
		if not await _wait(func() -> bool:
			var info: Dictionary = session.commit_diff_info()
			return String(info.get("state", "")) == "ready" and String(info.get("path", "")) == "strings.reg"):
			return
		await _shot("%s-history-encoding-card" % theme, null)
		page.show_view(WorktreeView.View.CHANGES)
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


## Highlights `path` in Changes and waits for its diff.
func _select(changes: ChangesView, session: RepoSession, path: String) -> bool:
	var index: int = -1
	for row: int in changes.list().row_count():
		if changes.list().path_at(row) == path:
			index = row
	if index < 0:
		printerr("encoding_screenshots: %s is not in Changes" % path)
		get_tree().quit(1)
		return false
	changes.list().select_only(index)
	return await _wait(func() -> bool:
		var info: Dictionary = session.diff_info()
		return String(info.get("path", "")) == path and String(info.get("state", "")) == "ready")


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("encoding_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, with `popup` (a separate window) drawn in where it shows,
## then with `panel` a 2x crop of the diff's first rows (where the encoding
## rows are) when it shows lines.
func _shot(file_name: String, panel: DiffPanel, popup: Window = null) -> void:
	for frame: int in 20:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		# The OS keeps the popup on screen, away from the off-screen window:
		# draw it in at the point it was opened from.
		var where: Vector2i = Vector2i(_anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
	elif popup != null:
		printerr("encoding_screenshots: %s: the menu did not open" % file_name)
	_save(image, file_name)
	if panel == null or panel.view().row_count() == 0:
		return
	var view: DiffView = panel.view()
	var rows: int = mini(view.row_count(), 5)
	var crop: Rect2i = Rect2i(Vector2i(view.get_global_rect().position),
			Vector2i(int(view.size.x * 0.6), int(view.row_height() * rows)))
	var part: Image = image.get_region(crop)
	part.resize(part.get_width() * 2, part.get_height() * 2, Image.INTERPOLATE_NEAREST)
	_save(part, file_name + "-rows-2x", false)


func _save(image: Image, file_name: String, numbered: bool = true) -> void:
	var path: String = _out.path_join("%02d-%s.png" % [_step - (0 if numbered else 1), file_name])
	if numbered:
		_step += 1
	image.save_png(path)
	print("SHOT ", path)
