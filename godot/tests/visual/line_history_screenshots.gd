extends Node
## Captures Line history in numbered shots, dark then light, each with a 2x
## crop of the panel: the panel under the Changes diff on lines with
## uncommitted edits (their row first), a commit's row with its menu and
## Copy ▸ (drawn in), two rows compared, the panel under the blame on lines
## 3–10 and after Blame this version, under History's and Search's diffs,
## in Changes' All files mode, then at the minimum window width. Each shot
## prints the strip and the rows, and where the lines acted on are. Pass
## --repo=<the history repo of `gitbello-cli fixture <dir> --repos 0
## --history`> --out=<directory> and launch windowed with GITBELLO_CONFIG set
## to a scratch file (it saves All files mode and the last search; read-only
## on the repository).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "src/login/auth.rs"
const WIDE: Vector2i = Vector2i(1400, 860)

var _out: String = ""
var _step: int = 1
var _page: RepoTab = null
var _worktree: WorktreeView = null
var _session: RepoSession = null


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
	get_window().size = WIDE
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	_page = main.open_repo(repo)
	_session = _page.session
	if not await _wait(func() -> bool: return _session.is_ready() and _session.change_count() == 2):
		return
	_worktree = _page.active_view()
	Core.set_changes_all_files(false)
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		for part: Callable in [_shoot_changes, _shoot_blame, _shoot_history, _shoot_search, _shoot_all_files,
				_shoot_narrow]:
			if not await part.call(mode):
				return
	get_tree().quit(0)


func _shoot_changes(mode: String) -> bool:
	if not await _open_changes():
		return false
	var tab: LineHistoryTab = _worktree.line_history_tab()
	await _shot("changes-%s" % mode)
	tab.list().select_only(1)
	await _shot("commit-%s" % mode)
	# The row's menu, with Copy ▸ open beside its item.
	var at: Vector2 = Vector2(150.0, tab.list().row_height() * 1.6)
	tab.list().context_menu_requested.emit(1, at)
	var menu: ActionMenu = tab.menu()
	var copy: ActionMenu = menu.submenu("Copy")
	copy.popup(Rect2i(menu.position + Vector2i(menu.size.x, 0), Vector2i.ZERO))
	print("  MENU ", menu.labels(true), " COPY ", copy.labels(true))
	var spot: Vector2 = tab.list().get_global_rect().position + at
	await _shot("row-menu-%s" % mode, [menu, copy], [spot, spot + Vector2(menu.size.x - 4.0, 90.0)])
	copy.hide()
	menu.hide()
	tab.list()._toggle(0)
	await _shot("compared-%s" % mode)
	_close()
	return true


func _shoot_blame(mode: String) -> bool:
	_worktree.open_file_history(FILE)
	var view: FileView = _worktree.file_view()
	if not await _wait(func() -> bool: return view.version_list().row_count() > 1):
		return false
	view.version_list().select_only(0)
	if not await _blamed("") :
		return false
	view.blame_view().select_lines(2, 9)
	view.blame_view().grab_focus()
	Actions.run_action(&"line_history.open")
	if not await _read(4):
		return false
	await _shot("blame-%s" % mode)
	_worktree.line_history_tab().list().select_only(1)
	var oid: String = String(_worktree.line_history_row()["oid"])
	Actions.run_action(&"line_history.blame")
	if not await _blamed(oid):
		return false
	await _shot("blame-version-%s" % mode)
	_close()
	return true


func _shoot_history(mode: String) -> bool:
	_page.show_view(WorktreeView.View.HISTORY)
	var row: int = -1
	if not await _wait(func() -> bool: return _session.graph_row_count() > 5):
		return false
	for index: int in _session.graph_row_count():
		var data: Dictionary = _session.graph_rows(index, 1)[0]
		if String(data.get("subject", "")) == "Move auth into login":
			row = index
	var details: CommitDetails = _worktree.history().details()
	_worktree.history().commit_list().select_only(row)
	if not await _wait(func() -> bool:
			return details.shown_file() == FILE and details.shown_diff_panel().view().is_visible_in_tree() \
					and details.shown_diff_panel().view().row_count() > 2):
		return false
	return await _open_on(details.shown_diff_panel().view(), 3, "history-%s" % mode)


func _shoot_search(mode: String) -> bool:
	_page.show_view(WorktreeView.View.SEARCH)
	var search: SearchView = _worktree.search()
	search.open("check_token")
	if not await _wait(func() -> bool:
			return search.target_path() == FILE and search.preview().row_count() > 8):
		return false
	return await _open_on(search.preview(), 7, "search-%s" % mode)


func _shoot_all_files(mode: String) -> bool:
	_page.show_view(WorktreeView.View.CHANGES)
	Actions.run_action(&"changes.all_files")
	var changes: ChangesView = _page.changes()
	if not await _wait(func() -> bool:
			var cards: DiffStream = changes.shown_stream()
			if cards == null or cards.file_of_path(FILE) < 0:
				return false
			var card: DiffPanel = cards.panel_of_file(cards.file_of_path(FILE))
			return card != null and card.view().row_count() > 5):
		return false
	var stream: DiffStream = changes.shown_stream()
	var done: bool = await _open_on(stream.panel_of_file(stream.file_of_path(FILE)).view(), 21, "all-files-%s" % mode)
	Actions.run_action(&"changes.all_files")
	return done


func _shoot_narrow(mode: String) -> bool:
	get_window().size = Vector2i(get_window().min_size)
	if not await _open_changes():
		return false
	await _shot("narrow-%s" % mode)
	_close()
	get_window().size = WIDE
	return true


## Opens it on lines 18–22 of the Changes diff, two of them not committed.
func _open_changes() -> bool:
	_page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _page.changes()
	for index: int in changes.list().row_count():
		if changes.list().path_at(index) == FILE:
			changes.list().select_only(index)
	if not await _wait(func() -> bool:
			var info: Dictionary = _session.diff_info()
			return String(info.get("path", "")) == FILE and String(info.get("state", "")) == "ready" \
					and changes.shown_diff_panel() != null and changes.shown_diff_panel().view().row_count() > 5):
		return false
	var diff: DiffView = changes.shown_diff_panel().view()
	diff.select_lines(_row_of(diff, 18), _row_of(diff, 22))
	diff.grab_focus()
	Actions.run_action(&"line_history.open")
	return await _read(2)


## Opens it on line `line` of `diff`, shoots it and closes it.
func _open_on(diff: DiffView, line: int, file_name: String) -> bool:
	diff.select_only(_row_of(diff, line))
	diff.grab_focus()
	Actions.run_action(&"line_history.open")
	if not await _read(1):
		return false
	await _shot(file_name)
	_close()
	return true


func _close() -> void:
	_worktree.panel_of(_page.view).close_content(LineHistoryTab.ID)


func _row_of(diff: DiffView, number: int) -> int:
	for row: int in diff.row_count():
		if int(diff.line(row).get("new", 0)) == number:
			return row
	return 0


## The current view's Line history is read, with `rows` rows or more.
func _read(rows: int) -> bool:
	return await _wait(func() -> bool:
		var tab: LineHistoryTab = _worktree.line_history_tab()
		return tab != null and bool(tab.info().get("open", false)) and not bool(tab.info().get("loading", true)) \
				and tab.list().row_count() >= rows)


## The blame of version `oid` ended and the view shows all of its lines.
func _blamed(oid: String) -> bool:
	var view: BlameView = _worktree.file_view().blame_view()
	return await _wait(func() -> bool:
		var info: Dictionary = _session.blame_info()
		return bool(info.get("open", false)) and String(info.get("state", "")) == "done" \
				and String(info.get("oid", "x")) == oid and view.visible and view.row_count() == int(info["lines"]))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("line_history_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## Saves the window with `popups` drawn in at `spots` (kept inside the
## image: the OS moves popups of the off-screen window), and the panel alone
## at 2x as `-2x`. Prints the panel's strip, its rows and the selection.
func _shot(file_name: String, popups: Array = [], spots: Array = []) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	for index: int in popups.size():
		var popup: Window = popups[index]
		if not popup.visible:
			printerr("line_history_screenshots: %s: a popup did not open" % file_name)
			continue
		var part: Image = popup.get_texture().get_image()
		part.convert(image.get_format())
		var spot: Vector2i = Vector2i(spots[index] as Vector2)
		spot.x = clampi(spot.x, 0, maxi(0, image.get_width() - part.get_width()))
		spot.y = clampi(spot.y, 0, maxi(0, image.get_height() - part.get_height()))
		image.blend_rect(part, Rect2i(Vector2i.ZERO, part.get_size()), spot)
	var tab: LineHistoryTab = _worktree.line_history_tab()
	if tab != null:
		var panel: BottomPanel = _worktree.panel_of(_page.view)
		var crop: Image = image.get_region(Rect2i(panel.get_global_rect()))
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join("%02d-%s-2x.png" % [_step, file_name]))
		print("  DETAILS %s | panel %s of %s" % [tab.header_text(), panel.size, (panel.get_parent() as Control).size])
		for row: int in tab.list().row_count():
			var data: Dictionary = tab.list().row_data(row)
			print("  %s %s %s [%d-%d]" % ["*" if tab.list().selected_rows().has(row) else " ", String(data["oid"]).left(7),
					String(data.get("subject", "(uncommitted)")), int(data["from"]), int(data["to"])])
		print("  code rows %d, visible %s" % [tab.code().row_count(), tab.code().visible])
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
