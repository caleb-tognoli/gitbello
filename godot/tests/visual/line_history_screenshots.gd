extends Node
## Captures Line history in numbered shots, dark then light, each popover
## also as a 2x copy: the popover over the working copy's blame on lines
## 3–10 (four commits, one under the file's old name), a row's menu over it,
## a pick (that version blamed, the caret on its lines), lines with
## uncommitted edits (their row first), the Changes diff's menu with History
## of ▸ open (the line first) and the popover it opens in File history.
## Each shot prints the popover's header and rows. Pass --repo=<the history repo of
## `gitbello-cli fixture <dir> --repos 0 --history`> --out=<directory> and
## launch windowed with GITBELLO_CONFIG set to a scratch file (read-only).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "src/login/auth.rs"

var _out: String = ""
var _step: int = 1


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
	var view: FileView = worktree.file_view()
	var blame: BlameView = view.blame_view()
	var popover: LineHistoryPopover = view.line_popover()
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		worktree.open_file_history(FILE)
		if not await _blamed(session, view) or not await _wait(func() -> bool:
				return not bool(session.file_history_info().get("loading", true))):
			return
		view.version_list().select_only(0)
		if not await _blamed(session, view) or String(session.blame_info().get("oid", "x")) != "":
			if not await _wait(func() -> bool: return String(session.blame_info().get("oid", "x")) == ""):
				return
		# Lines 3–10: four commits.
		blame.select_lines(2, 9)
		Actions.run_action(&"line_history.open")
		if not await _popover(popover, 4):
			return
		await _shot("lines-%s" % mode, view, [popover])
		var row: Dictionary = (popover.shown_info()["rows"] as Array)[1]
		# The menu's spot, relative to the popover.
		var at: Vector2 = popover.row_button(1).get_global_rect().position + Vector2(120.0, 16.0)
		popover.menu_requested.emit(row, popover.row_button(1).get_screen_position() + Vector2(120.0, 16.0))
		await _shot("row-menu-%s" % mode, view, [popover, popover.menu()], [Vector2.ZERO, at])
		popover.menu().hide()
		if mode == "dark":
			popover.choose(1)
			if not await _wait(func() -> bool: return String(session.blame_info().get("oid", "")) == String(row["oid"])) \
					or not await _blamed(session, view):
				return
			await _shot("picked", view)
			print("  blamed %s, caret on line %d" % [String(row["subject"]), blame.cursor + 1])
			view.version_list().select_only(0)
			if not await _wait(func() -> bool: return String(session.blame_info().get("oid", "x")) == "") \
					or not await _blamed(session, view):
				return
		else:
			popover.hide()
		# Lines 17–22: two of them not committed yet.
		blame.select_lines(16, 21)
		Actions.run_action(&"line_history.open")
		if not await _popover(popover, 2):
			return
		await _shot("uncommitted-%s" % mode, view, [popover])
		popover.hide()
		# From the Changes diff's menu.
		worktree.show_view(WorktreeView.View.CHANGES)
		var changes: ChangesView = page.changes()
		if not await _wait(func() -> bool: return session.change_count() == 2):
			return
		for index: int in changes.list().row_count():
			if changes.list().path_at(index) == FILE:
				changes.list().select_only(index)
		if not await _wait(func() -> bool:
				var info: Dictionary = session.diff_info()
				return String(info.get("path", "")) == FILE and String(info.get("state", "")) == "ready" \
						and changes.shown_diff_panel() != null and changes.shown_diff_panel().view().row_count() > 0):
			return
		var diff: DiffView = changes.shown_diff_panel().view()
		var line: int = -1
		for index: int in diff.row_count():
			if int(diff.line(index).get("new", 0)) == 18:
				line = index
		diff.select_only(line)
		var menu_at: Vector2 = Vector2(300.0, diff.row_top(line) + diff.row_height() - diff.scroll_offset())
		diff.context_menu_requested.emit(line, menu_at)
		# History of ▸ open beside its item, the line first.
		var menu: ActionMenu = changes.context_menu()
		var history_of: ActionMenu = menu.submenu("History of")
		history_of.popup(Rect2i(menu.position + Vector2i(menu.size.x, 0), Vector2i.ZERO))
		print("  History of: ", history_of.labels(true))
		var spot: Vector2 = _local(diff) + menu_at
		await _shot("diff-menu-%s" % mode, null, [menu, history_of],
				[spot, spot + Vector2(menu.size.x - 4.0, _item_top(menu, "History of") - 4.0)])
		history_of.hide()
		menu.hide()
		Actions.run_action(&"line_history.open")
		if not await _wait(func() -> bool: return page.view == WorktreeView.View.FILE) \
				or not await _popover(popover, 1):
			return
		await _shot("from-diff-%s" % mode, view, [popover])
		popover.hide()
	get_tree().quit(0)


## The popover shows `rows` rows, read.
func _popover(popover: LineHistoryPopover, rows: int) -> bool:
	return await _wait(func() -> bool:
		return popover.visible and not bool(popover.shown_info().get("loading", true)) and popover.subjects().size() == rows)


## The blame ended and the view shows all of its lines.
func _blamed(session: RepoSession, view: FileView) -> bool:
	await get_tree().process_frame
	return await _wait(func() -> bool:
		var info: Dictionary = session.blame_info()
		return bool(info.get("open", false)) and String(info.get("state", "")) == "done" \
				and view.blame_view().visible and view.blame_view().row_count() == int(info["lines"]))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("line_history_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## Roughly where item `text` of `menu` starts, from the menu's top: rows
## and separators summed with the theme's sizes.
func _item_top(menu: PopupMenu, text: String) -> float:
	var style: StyleBox = menu.get_theme_stylebox(&"panel")
	var y: float = style.get_margin(SIDE_TOP) if style != null else 0.0
	var font: Font = menu.get_theme_font(&"font")
	var row: float = font.get_height(menu.get_theme_font_size(&"font_size")) + menu.get_theme_constant(&"v_separation")
	for i: int in menu.item_count:
		if menu.get_item_text(i) == text:
			return y
		if menu.is_item_separator(i):
			var line: StyleBox = menu.get_theme_stylebox(&"separator")
			y += maxf(line.get_minimum_size().y if line != null else 0.0, menu.get_theme_constant(&"v_separation"))
		else:
			y += maxf(row, float(menu.get_item_icon(i).get_height()) if menu.get_item_icon(i) != null else 0.0)
	return y


## `control`'s top left in the main window.
func _local(control: Control) -> Vector2:
	return control.get_screen_position() - Vector2(get_window().position)


## Where the popover opens: under the blame's last pending line, as
## FileView places it, in the main window.
func _popover_anchor(view: FileView) -> Vector2:
	var blame: BlameView = view.blame_view()
	var info: Dictionary = view.line_popover().shown_info()
	var height: float = blame.row_height()
	var y: float = clampf(int(info.get("to", 1)) * height - blame.scroll_offset(), height, blame.size.y)
	return blame.get_global_rect().position + Vector2(blame.gutter_width(), y)


## Saves the window with `popups` drawn in (the first at the popover's
## anchor under `view`'s lines unless `anchors` says otherwise, window-local
## and kept inside the image: the OS moves popups of the off-screen window;
## a popup after a popover is placed relative to the popover);
## a popover (the first popup) is also saved alone at 2x as `-2x`. Prints
## the popover's header and rows.
func _shot(file_name: String, view: FileView = null, popups: Array = [], anchors: Array = []) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var first: Vector2i = Vector2i.ZERO
	for index: int in popups.size():
		var popup: Window = popups[index]
		if not popup.visible:
			printerr("line_history_screenshots: %s: a popup did not open" % file_name)
			continue
		var part: Image = popup.get_texture().get_image()
		part.convert(image.get_format())
		var at: Vector2 = anchors[index] if index < anchors.size() and anchors[index] != Vector2.ZERO \
				else (_popover_anchor(view) if index == 0 and view != null else Vector2.ZERO)
		if index > 0 and index < anchors.size() and popups[0] is LineHistoryPopover:
			# A menu over the popover: its anchor is relative to the popover.
			at = Vector2(first) + (anchors[index] as Vector2)
		var spot: Vector2i = Vector2i(at)
		spot.x = clampi(spot.x, 0, maxi(0, image.get_width() - part.get_width()))
		spot.y = clampi(spot.y, 0, maxi(0, image.get_height() - part.get_height()))
		if index == 0:
			first = spot
		image.blit_rect(part, Rect2i(Vector2i.ZERO, part.get_size()), spot)
		if index == 0 and popup is LineHistoryPopover:
			var big: Image = part.duplicate() as Image
			big.resize(big.get_width() * 2, big.get_height() * 2, Image.INTERPOLATE_NEAREST)
			big.save_png(_out.path_join("%02d-%s-2x.png" % [_step, file_name]))
			var popover: LineHistoryPopover = popup as LineHistoryPopover
			print("  header: ", popover.header())
			for row: Dictionary in popover.shown_info().get("rows", []):
				print("  %s %s [%d-%d] %d change lines, +%d more" % [String(row["oid"]).left(7),
						String(row.get("subject", "(uncommitted)")), int(row["from"]), int(row["to"]),
						(row["change"] as Array).size(), int(row["more"])])
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
