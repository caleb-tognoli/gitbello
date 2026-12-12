extends Node
## Captures File history in numbered shots, dark then light: the
## uncommitted changes' blame, a commit with its details, the rename (its
## chip), a version's menu, the filter (its matches, a tag's name with its
## chip marked, then no match), two versions selected, those versions in Compare (filtered to the
## file), the bar's options popover (rows and the blame's options), compact
## rows, a history read from another branch ("as of …", with 2x crops of the
## path and its start chip while following the current branch and then), the start chip's picker,
## a deleted file's history, the files' menu in Changes; then, dark only, the blame's menu, Open in History
## with that file's menu, Restore version with its toast and what it
## changed, and the minimum window width. Pass --repo=<the CLI's history
## fixture> --out=<directory> and launch windowed with GITBELLO_CONFIG set
## to a scratch file (it restores the file, then undoes it, and saves the
## row setting: throwaway fixtures only).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "src/login/auth.rs"

var _out: String = ""
var _step: int = 1
## Where the next popup opens, in window coordinates: the window sits off
## screen, so the OS moves popups back on screen, away from it.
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
		printerr("file_history_screenshots: pass --repo=<history fixture> --out=<directory>")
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
	for mode: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + mode))
		# From Changes: the files' menu, then the history.
		worktree.show_view(WorktreeView.View.CHANGES)
		var changes: ChangesView = page.changes()
		if not await _wait(func() -> bool: return session.change_count() == 2):
			return
		for row: int in changes.list().row_count():
			if changes.list().path_at(row) == FILE:
				changes.list().select_only(row)
		_anchor = changes.list().get_global_rect().position + Vector2(140, 12)
		changes.list().context_menu_requested.emit(changes.list().cursor, Vector2(140, 12))
		await _shot("changes-menu-" + mode, changes.context_menu())
		changes.context_menu().hide()
		Actions.run_action(&"file_history.open")
		if not await _loaded(session, view) or not await _blame_shown(view):
			return
		# The row's line counts come after the status.
		if not await _wait(func() -> bool:
			return int((session.file_history_info()["working"] as Dictionary).get("additions", -1)) >= 0):
			return
		await _shot("uncommitted-" + mode, null)
		_crop("bar-current-" + mode, view)
		# A commit with a message body and a co-author.
		list.select_only(1)
		if not await _wait(func() -> bool: return view.details_header().has_body()) or not await _blame_shown(view):
			return
		await _shot("commit-" + mode, null)
		# The rename.
		list.select_only(4)
		if not await _blame_shown(view):
			return
		await _shot("rename-" + mode, null)
		_anchor = list.get_global_rect().position + Vector2(160, list.row_top(4) + list.row_extent(4) * 0.5)
		list.context_menu_requested.emit(4, Vector2(160, list.row_top(4) + list.row_extent(4) * 0.5))
		await _shot("version-menu-" + mode, view.version_menu())
		view.version_menu().hide()
		# The filter: only the commits it matches, then none.
		view.filter_field().set_text("login")
		if not await _wait(func() -> bool:
			return int(session.file_history_info()["count"]) == 2 and list.row_count() == 2) \
				or not await _blame_shown(view):
			return
		view.filter_field().focus_text()
		view.filter_field().text_box().deselect()
		view.filter_field().text_box().caret_column = 5
		await _shot("filter-" + mode, null)
		# A tag's name: the version at it, its chip marked in the details.
		view.filter_field().set_text("")
		if not await _wait(func() -> bool: return list.row_count() == 7):
			return
		var tagged: String = ""
		for row: int in list.row_count():
			if String(list.version_at(row).get("subject", "")) == "Check tokens":
				tagged = String(list.version_at(row)["oid"])
		OS.execute("git", PackedStringArray(["-C", repo, "tag", "-f", "release-1.0", tagged]))
		view.filter_field().set_text("Release")
		if not await _wait(func() -> bool: return list.row_count() == 1 and view.details_header().ref_chips().any(
				func(chip: RefChip) -> bool: return chip.highlight == "Release")) or not await _blame_shown(view):
			return
		print("TAG FILTER rows=%d subject='%s'" % [list.row_count(), String(list.version_at(0).get("subject", ""))])
		await _shot("filter-tag-" + mode, null)
		OS.execute("git", PackedStringArray(["-C", repo, "tag", "-d", "release-1.0"]))
		view.filter_field().set_text("no such words")
		if not await _wait(func() -> bool: return not view.message_text().is_empty()):
			return
		await _shot("filter-no-match-" + mode, null)
		view.filter_field().set_text("")
		list.grab_focus()
		if not await _wait(func() -> bool: return list.row_count() == 7) or not await _blame_shown(view):
			return
		# Two versions selected, then compared.
		list.select_only(1)
		list._toggle(5)
		_anchor = list.get_global_rect().position + Vector2(160, list.row_top(5) + list.row_extent(5) * 0.5)
		list.context_menu_requested.emit(5, Vector2(160, list.row_top(5) + list.row_extent(5) * 0.5))
		await _shot("two-versions-" + mode, view.version_menu())
		view.version_menu().hide()
		Actions.run_action(&"file_history.compare_versions")
		if not await _wait(func() -> bool:
			var info: Dictionary = session.compare_info()
			return String(info.get("state", "")) == "ready" and not worktree.compare().current_file().is_empty() \
					and worktree.compare().diff_panel().view().row_count() > 0):
			return
		await _shot("compared-" + mode, null)
		Actions.run_action(&"compare.close")
		# The bar's options, then compact rows.
		_anchor = view.options_button().get_global_rect().position + Vector2(0, view.options_button().size.y)
		view.options_button().pressed.emit()
		await _shot("options-menu-" + mode, view.options_popover())
		view.options_popover().hide()
		Actions.run_action(&"history.toggle_compact")
		list.select_only(2)
		if not await _blame_shown(view):
			return
		await _shot("compact-" + mode, null)
		Actions.run_action(&"history.toggle_compact")
		# Read from another branch.
		worktree.open_file_history(FILE, "topic", "topic")
		if not await _loaded(session, view) or not await _blame_shown(view):
			return
		await _shot("as-of-topic-" + mode, null)
		_crop("bar-as-of-" + mode, view)
		# The chip's picker.
		_anchor = view.start_chip().get_global_rect().position + Vector2(0, view.start_chip().size.y)
		view.start_chip().pressed.emit()
		print("PICKER rows=", view.start_picker().row_labels())
		await _shot("start-picker-" + mode, view.start_picker())
		view.start_picker().hide()
		# A deleted file.
		worktree.open_file_history("gone.txt")
		if not await _loaded(session, view) or not await _blame_shown(view):
			return
		await _shot("deleted-file-" + mode, null)
		Actions.run_action(&"file_history.close")
	Actions.run_action(&"view.theme_dark")
	worktree.open_file_history(FILE)
	if not await _loaded(session, view):
		return
	# The blame's menu.
	list.select_only(4)
	if not await _blame_shown(view):
		return
	_anchor = view.blame_view().get_global_rect().position + Vector2(420, 70)
	view.blame_view().context_menu_requested.emit(0, Vector2(420, 70))
	await _shot("blame-menu", view.blame_menu())
	view.blame_menu().hide()
	view.version_list().grab_focus()
	# Open in History, and the menu of a commit's file there.
	var renamed_oid: String = String(list.version_at(4).get("oid", ""))
	Actions.run_action(&"file_history.show_in_history")
	var history: HistoryView = page.history()
	if not await _wait(func() -> bool:
		return String(history.selected_commit().get("hash", "")) == renamed_oid and history.details().file_list().row_count() > 0):
		return
	await _shot("shown-in-history", null)
	_anchor = history.details().file_list().get_global_rect().position + Vector2(120, 12)
	history.details().file_list().context_menu_requested.emit(0, Vector2(120, 12))
	await _shot("history-file-menu", history.details().file_menu())
	history.details().file_menu().hide()
	# Restore a version from before the rename (the toast with Undo), then Undo.
	Actions.run_action(&"view.file_history")
	var path: String = repo.path_join(FILE)
	var edited: String = FileAccess.get_file_as_string(path)
	list.select_only(5)
	if not await _blame_shown(view):
		return
	Actions.run_action(&"file_history.restore")
	if not await _wait(func() -> bool:
		return FileAccess.get_file_as_string(path) != edited and session.can_undo_discard()):
		return
	await _shot("restored", null)
	# What the restore changed, as the uncommitted changes.
	list.select_only(0)
	if not await _wait(func() -> bool: return view.on_working_row()) or not await _blame_shown(view):
		return
	await _shot("restored-changes", null)
	# The toast's Undo.
	if not main.toasts().press_fix(tr("Undo")):
		printerr("file_history_screenshots: the restore's toast has no Undo")
		session.undo_discard()
	if not await _wait(func() -> bool: return FileAccess.get_file_as_string(path) == edited):
		return
	# The minimum window width.
	list.select_only(4)
	get_window().size = Vector2i(get_window().min_size.x, 860)
	if not await _blame_shown(view):
		return
	await _shot("narrow", null)
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


func _loaded(session: RepoSession, view: FileView) -> bool:
	await get_tree().process_frame
	return await _wait(func() -> bool:
		var info: Dictionary = session.file_history_info()
		return bool(info.get("open", false)) and not bool(info.get("loading", true)) \
				and not view.is_loading())


## The selected version's blame shows all its lines, or what it says
## instead (a deleting commit).
func _blame_shown(view: FileView) -> bool:
	for frame: int in 3:
		await get_tree().process_frame
	return await _wait(func() -> bool:
		if not view.blame_message_text().is_empty():
			return true
		var info: Dictionary = view.session.blame_info()
		return String(info.get("state", "")) == "done" and int(info.get("lines", 0)) > 0 \
				and view.blame_view().row_count() == int(info["lines"]))


## A 2x crop of the bar's path and the start chip after it from
## the last frame drawn.
func _crop(file_name: String, view: FileView) -> void:
	var image: Image = get_viewport().get_texture().get_image()
	var row: Rect2 = (view.start_chip().get_parent() as Control).get_global_rect()
	# The path and the chip after it, with some of the room past the chip.
	var left: float = view.path_label().get_global_rect().position.x - 12.0
	var right: float = minf(view.start_chip().get_global_rect().end.x + 48.0, row.end.x)
	var rect: Rect2i = Rect2i(Rect2(left, row.position.y, right - left, row.size.y)).intersection(
			Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * 2, rect.size.y * 2, Image.INTERPOLATE_NEAREST)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	crop.save_png(path)
	print("SHOT ", path, " chip='", view.start_text(), "' (", view.start_chip().theme_type_variation, ")")


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("file_history_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, with `popup` (a separate window) drawn in at `_anchor`,
## kept inside the image.
func _shot(file_name: String, popup: Window) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var at: Vector2i = Vector2i(_anchor)
		at.x = clampi(at.x, 0, maxi(0, image.get_width() - menu.get_width()))
		at.y = clampi(at.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), at)
	elif popup != null:
		printerr("file_history_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
