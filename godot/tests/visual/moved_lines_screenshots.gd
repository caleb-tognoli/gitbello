extends Node
## Moved code in numbered shots, dark then light: the Changes diff of a
## function moved into a class (re-indented, its first line edited) beside
## a one-line edit, with a 2x crop of the arrow's gutter and a 3x crop of
## the minimap column; the diff's menu on a moved line (drawn in) with Go
## to moved lines; the jump the arrow makes (the other end selected); side
## by side; and History's commit that moves two methods (one line edited on
## the way). Each shot prints the moved rows with their arrows and
## tooltips. Pass --repo=<repo built by tests/visual/moved_lines_prep.sh
## <new dir>> --out=<directory>, with GITBELLO_CONFIG set to a scratch
## config, and launch windowed. Read-only on the repository; it saves the
## text mode.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "src/parser.py"

var _out: String = ""
var _step: int = 1
var _menu: ActionMenu = null
var _anchor: Vector2 = Vector2.ZERO


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var args: Dictionary[String, String] = {}
	for arg: String in OS.get_cmdline_user_args():
		var parts: PackedStringArray = arg.trim_prefix("--").split("=", true, 1)
		if parts.size() == 2:
			args[parts[0]] = parts[1]
	if not args.has("repo") or not args.has("out"):
		printerr("moved_lines_screenshots: pass --repo --out")
		get_tree().quit(2)
		return
	_out = args["out"]
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	if not Core.diff_minimap():
		Actions.run_action(&"diff.toggle_minimap")
	Core.set_diff_mode("text", "unified")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(args["repo"])
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() > 0):
		return
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		var suffix: String = "" if theme == "dark" else "-light"
		Core.set_diff_mode("text", "unified")
		page.show_view(WorktreeView.View.CHANGES)
		var changes: ChangesView = page.changes()
		var diff: DiffView = changes.diff_view()
		if not await _select(changes):
			return
		if not await _wait(func() -> bool: return _moved(diff, 0).size() >= 6):
			return
		diff.select_only(0)
		diff.scroll_to_row(0)
		var first: int = _moved(diff, 0)[0]
		diff._moved_hover = Vector2i(first, 0)
		diff.queue_redraw()
		await _shot("changes" + suffix, diff, true)
		diff._moved_hover = Vector2i(-1, 0)
		if theme == "dark":
			# The diff's menu on the moved line.
			_menu = changes.context_menu()
			diff.select_only(first + 1)
			var at: Vector2 = Vector2(diff.text_left(0) + 80.0, (first + 1.5) * diff.row_height() - diff.scroll_offset())
			_anchor = diff.get_global_rect().position + at
			diff.context_menu_requested.emit(first + 1, at)
			await _shot("menu", diff, false)
			_menu.hide()
			_menu = null
		# The arrow's jump.
		diff.jump_to_moved(first, 0)
		diff.finish_ease()
		await _shot("jumped" + suffix, diff, false)
		# Side by side.
		changes.diff_panel().choose_mode("split")
		if not await _wait(func() -> bool: return diff.side_by_side and not _moved(diff, 0).is_empty()):
			return
		diff.scroll_to_row(0)
		await _shot("split" + suffix, diff, true)
		Core.set_diff_mode("text", "unified")
		# History: the commit that moved two methods.
		page.show_view(WorktreeView.View.HISTORY)
		var details: CommitDetails = page.history().details()
		var commits: CommitList = page.history().commit_list()
		if not await _wait(func() -> bool: return commits.row_count() >= 2):
			return
		commits.select_only(1 if commits.row_count() > 2 else 0)
		if not await _wait(func() -> bool: return details.file_list().row_count() > 0):
			return
		details.file_list().select_only(0)
		var history_diff: DiffView = details.diff_panel().view()
		if not await _wait(func() -> bool: return not _moved(history_diff, 0).is_empty()):
			return
		history_diff.scroll_to_row(0)
		await _shot("history" + suffix, history_diff, true)
	Actions.run_action(&"view.theme_dark")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


func _select(changes: ChangesView) -> bool:
	var list: ChangeList = changes.list()
	if not await _wait(func() -> bool:
		for i: int in list.row_count():
			if list.path_at(i) == FILE:
				return true
		return false):
		return false
	for i: int in list.row_count():
		if list.path_at(i) == FILE:
			list.grab_focus()
			list.select_only(i)
	return true


## Rows whose line on `side` was moved.
func _moved(diff: DiffView, side: int) -> PackedInt32Array:
	var rows: PackedInt32Array = PackedInt32Array()
	for row: int in diff.row_count():
		if not diff.moved_line(row, side).is_empty():
			rows.append(row)
	return rows


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("moved_lines_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window (with the open menu drawn in), then with `crops` a 2x crop
## of the first moved run's gutter and a 3x crop of the minimap column.
func _shot(file_name: String, diff: DiffView, crops: bool) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if _menu != null and _menu.visible:
		var menu: Image = _menu.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(_anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		for i: int in _menu.item_count:
			var line: String = "────" if _menu.is_item_separator(i) else _menu.get_item_text(i)
			if _menu.is_item_disabled(i):
				line += "  (disabled)"
			print("%s menu: %s" % [file_name, line])
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	image.save_png(path)
	print("SHOT ", path)
	_print_rows(file_name, diff)
	if crops:
		var ui_scale: float = get_window().content_scale_factor
		var rows: PackedInt32Array = _moved(diff, 0)
		var top: float = diff.get_global_rect().position.y + rows[0] * diff.row_height() - diff.scroll_offset()
		var left: Rect2 = Rect2(diff.get_global_rect().position.x, top - diff.row_height(),
				diff.text_left(0) + 260.0, diff.row_height() * 5.0)
		_crop(image, left, ui_scale, 2, file_name + "-gutter")
		_crop(image, diff.minimap().get_global_rect(), ui_scale, 3, file_name + "-minimap")
	_step += 1


func _crop(image: Image, rect: Rect2, ui_scale: float, zoom: int, file_name: String) -> void:
	var pixels: Rect2i = Rect2i(Vector2i((rect.position * ui_scale).round()), Vector2i((rect.size * ui_scale).round()))
	var crop: Image = image.get_region(pixels.intersection(Rect2i(Vector2i.ZERO, image.get_size())))
	crop.resize(crop.get_width() * zoom, crop.get_height() * zoom, Image.INTERPOLATE_NEAREST)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	crop.save_png(path)
	print("SHOT ", path)


## Each moved row: its side, arrow and tooltip, and what is selected.
func _print_rows(file_name: String, diff: DiffView) -> void:
	for side: int in ([0, 1] if diff.side_by_side else [0]):
		for row: int in _moved(diff, side):
			var data: Dictionary = diff.moved_line(row, side)
			var arrow: String = ("↓" if int(data["moved"]) > 0 else "↑") if bool(data["moved_first"]) else " "
			print("%s row %d side %d %s %s | %s" % [file_name, row, side, arrow,
					String(data.get("text", "")), diff.moved_tip(row, side) if bool(data["moved_first"]) else ""])
	print("%s selected rows %s side %d" % [file_name, str(diff.selected_rows()), diff.selection_side()])
