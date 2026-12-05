extends Node
## Captures Blame in numbered shots: a focused commit in the
## middle of the file, dark then light; then, dark: the working copy
## without a focus, a focused commit's details, the blame's menu, the
## options; Skip this commit on the re-indenting commit and on one that
## added lines (their lines back on who wrote them, the added ones muted,
## the faded versions; dark and light, with 2x crops of the gutter), the
## options with the count, a faded version's menu; Follow lines across
## files on the file a function moved into; Blame before this commit (the
## version under the old name),
## Show changes (History on the commit, the file selected), the files' menu in Changes and the
## minimum window width. Pass --repo=<a repository built by
## tests/visual/blame_prep.sh> --out=<directory> and launch windowed with
## GITBELLO_CONFIG set to a scratch file (read-only on the files; the skips
## go to the repository's git dir and are cleared). Each skip and Follow
## lines shot prints the rows' authors and the gutter's tooltips.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "src/server/session.rs"
## The line whose commit the shots focus (0-based): "Refresh a session…".
const FOCUS_LINE: int = 32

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
		printerr("blame_screenshots: pass --repo=<blame_prep.sh repository> --out=<directory>")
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
	var list: FileHistoryList = view.version_list()
	var blame: BlameView = view.blame_view()
	worktree.open_file_history(FILE)
	if not await _blamed(session, view) or not await _wait(func() -> bool:
			return not bool(session.file_history_info().get("loading", true))):
		return
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		if view.blame_focus().is_empty():
			_click_gutter(blame, FOCUS_LINE)
			if not await _wait(func() -> bool: return view.details_header().visible):
				return
		# The focused lines in the middle, a run cut by the top row.
		blame.set_scroll_offset((FOCUS_LINE - 14) * blame.row_height())
		await _shot("focused-%s" % mode)
	Actions.run_action(&"view.theme_dark")
	# The working copy, nothing focused.
	blame.set_scroll_offset(0.0)
	_click_gutter(blame, FOCUS_LINE)
	if not await _wait(func() -> bool: return view.blame_focus().is_empty()):
		return
	await _shot("working-copy")
	# A commit with a message body, focused from its line.
	_click_gutter(blame, 20)
	if not await _wait(func() -> bool: return view.details_header().visible and view.details_header().has_body()):
		return
	await _shot("focused-commit")
	var at: Vector2 = Vector2(420.0, blame.row_top(6) + 10.0)
	blame.context_menu_requested.emit(20, at)
	await _shot("menu", view.blame_menu(), Rect2(), null, blame.get_global_rect().position + at)
	view.blame_menu().hide()
	view.blame_options_button().pressed.emit()
	await _shot("options", view.blame_options_popover(), Rect2(), null,
			_below(view.blame_options_button(), view.blame_options_popover()))
	view.blame_options_popover().hide()
	if not await _skips(session, view):
		return
	if not await _across_files(session, worktree, view):
		return
	worktree.open_file_history(FILE)
	if not await _blamed(session, view):
		return
	# Before the commit that moved the file: the version under its old name.
	blame.go_to_line(0)
	Actions.run_action(&"blame.before")
	if not await _wait(func() -> bool: return String(session.blame_info().get("path", "")) != FILE) \
			or not await _blamed(session, view):
		return
	await _shot("before-the-rename")
	# History on the line's commit, with the file selected.
	Actions.run_action(&"blame.show_changes")
	var details: CommitDetails = page.history().details()
	if not await _wait(func() -> bool:
			return details.file_list().cursor >= 0 and details.diff_panel().view().row_count() > 0):
		return
	await _shot("show-changes")
	# The ways in.
	worktree.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	if not await _wait(func() -> bool: return session.change_count() >= 1):
		return
	changes.list().select_only(0)
	changes.list().context_menu_requested.emit(0, Vector2(140, 12))
	await _shot("changes-menu", changes.context_menu(), Rect2(), null,
			changes.list().get_global_rect().position + Vector2(140, 12))
	changes.context_menu().hide()
	Actions.run_action(&"file_history.blame")
	list.select_only(0)
	if not await _blamed(session, view):
		return
	get_window().size = get_window().min_size
	await _shot("minimum-width")
	get_tree().quit()


## Skips the re-indenting commit and the one that added `refresh`, shoots
## the blame (dark, light), the options and a faded version's menu, then
## clears them.
func _skips(session: RepoSession, view: FileView) -> bool:
	var blame: BlameView = view.blame_view()
	var list: FileHistoryList = view.version_list()
	var aligned: int = _row_with(session, "user:  user.to_string()")
	blame.grab_focus()
	for row: int in [aligned, FOCUS_LINE]:
		blame.go_to_line(row)
		var oid: String = view.skip_target()
		print("skip line %d: %s" % [row + 1, oid])
		Actions.run_action(&"blame.toggle_skip")
		if not await _wait(func() -> bool: return PackedStringArray(session.blame_info().get("skipped", [])).has(oid)) \
				or not await _blamed(session, view):
			return false
	blame.set_scroll_offset((aligned - 4) * blame.row_height())
	blame.cursor = -1
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		await _shot("skipped-%s" % mode, null, Rect2(Vector2.ZERO, Vector2(blame.gutter_width() + 260.0, 0.0)), blame)
	Actions.run_action(&"view.theme_dark")
	_print_rows(session, blame, aligned - 2, FOCUS_LINE + 4)
	print("options: Skipped commits ", view.skipped_text(), ", badge ", view.blame_options_badge().count)
	view.blame_options_button().pressed.emit()
	await _shot("skipped-options", view.blame_options_popover(), Rect2(), null,
			_below(view.blame_options_button(), view.blame_options_popover()))
	view.blame_options_popover().hide()
	var faded: int = list.row_of(String(PackedStringArray(session.blame_info()["skipped"])[0]))
	list.grab_focus()
	list.cursor = faded
	var at: Vector2 = Vector2(120.0, list.row_top(faded) + 12.0)
	list.context_menu_requested.emit(faded, at)
	print("version menu: ", view.version_menu().action_ids())
	await _shot("skipped-version-menu", view.version_menu(), Rect2(), null, list.get_global_rect().position + at)
	view.version_menu().hide()
	Actions.run_action(&"blame.clear_skips")
	return await _wait(func() -> bool: return PackedStringArray(session.blame_info().get("skipped", [])).is_empty()) \
			and await _blamed(session, view)


## The file the token check moved into, with Follow lines across files.
func _across_files(session: RepoSession, worktree: WorktreeView, view: FileView) -> bool:
	worktree.open_file_history("src/server/crypto.rs")
	if not await _wait(func() -> bool: return String(session.blame_info().get("path", "")) == "src/server/crypto.rs") \
			or not await _blamed(session, view):
		return false
	Actions.run_action(&"blame.follow_files")
	await get_tree().process_frame
	if not await _blamed(session, view):
		return false
	await _shot("across-files", null, Rect2(Vector2.ZERO, Vector2(view.blame_view().gutter_width() + 360.0, 0.0)),
			view.blame_view())
	_print_rows(session, view.blame_view(), 0, 6)
	Actions.run_action(&"blame.follow_off")
	return await _blamed(session, view)


## Where `popup` opens under `button`, right edges lined up.
func _below(button: Control, popup: Window) -> Vector2:
	var rect: Rect2 = button.get_global_rect()
	return Vector2(rect.end.x - float(popup.size.x), rect.end.y)


## The first line (0-based) whose text has `text`.
func _row_with(session: RepoSession, text: String) -> int:
	var lines: int = int(session.blame_info().get("lines", 0))
	var rows: Array = session.blame_lines(0, lines)
	for i: int in rows.size():
		if String((rows[i] as Dictionary).get("text", "")).contains(text):
			return i
	return 0


## Prints rows `from..to` (0-based): author, skipped, from, and the
## gutter's tooltip on each run's first line.
func _print_rows(session: RepoSession, blame: BlameView, from: int, to: int) -> void:
	var rows: Array = session.blame_lines(maxi(0, from), to - maxi(0, from))
	for i: int in rows.size():
		var row: Dictionary = rows[i]
		var line: int = maxi(0, from) + i
		print("%4d %-14s skipped=%s from=%s | %s" % [line + 1, String(row.get("author", "")),
				str(row.get("skipped", false)), String(row.get("from", "")), String(row.get("text", ""))])
		if bool(row.get("first", false)):
			var y: float = blame.row_top(line) + blame.row_height() * 0.5 - blame.scroll_offset()
			print("     tooltip: ", blame.get_tooltip(Vector2(20.0, y)).replace("\n", " / "))


## The blame ended and the view shows all of its lines.
func _blamed(session: RepoSession, view: FileView) -> bool:
	await get_tree().process_frame
	return await _wait(func() -> bool:
		var info: Dictionary = session.blame_info()
		return bool(info.get("open", false)) and String(info.get("state", "")) == "done" \
				and view.blame_view().visible and view.blame_view().row_count() == int(info["lines"]))


func _click_gutter(blame: BlameView, row: int) -> void:
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = Vector2(20.0, blame.row_top(row) + blame.row_height() * 0.5 - blame.scroll_offset())
	blame._gui_input(click)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("blame_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## Saves the window (with `popup` drawn in at `anchor`, window-local and
## kept inside the image: the OS moves popups of the off-screen window);
## with a `crop` of `control` (its local rect; a zero height takes the
## control's), also a 2x copy of that part as `-2x`.
func _shot(file_name: String, popup: Window = null, crop: Rect2 = Rect2(), control: Control = null,
		anchor: Vector2 = Vector2.ZERO) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if control != null and crop.size.x > 0.0:
		var rect: Rect2 = Rect2(control.get_global_rect().position + crop.position,
				Vector2(crop.size.x, crop.size.y if crop.size.y > 0.0 else control.size.y))
		var part: Image = image.get_region(Rect2i(rect))
		part.resize(part.get_width() * 2, part.get_height() * 2, Image.INTERPOLATE_NEAREST)
		part.save_png(_out.path_join("%02d-%s-2x.png" % [_step, file_name]))
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var at: Vector2i = Vector2i(anchor)
		at.x = clampi(at.x, 0, maxi(0, image.get_width() - menu.get_width()))
		at.y = clampi(at.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), at)
	elif popup != null:
		printerr("blame_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
