extends Node
## The view switch and its ⋯ popover (UX.md Main panes) in numbered shots,
## dark then light, each with a 2x crop of the header row: the default switch
## on Changes, History and Shelves (opened by the repository's shelves), the
## popover (drawn in) with Compare dragged over the line, Compare and File
## history pinned and empty, Search opened on demand with its ×, Shelves at
## zero in --clean; a restart (Compare, File history and Search open with a
## selection, Shelves closed, left on File history; the tab closed and its
## saved views put back as a quit keeps them, then reopened: File history,
## Compare and Search as they were); then the minimum window width (icons
## only). Each shot prints the tabs as the switch shows them, the popover's
## rows and, after the restart, what each view shows.
## Pass --repo=<fixture with changes and a stash, e.g. CLI fixture repo-11>
## --clean=<a repository without stashes> --out=<directory>. Read-only on the
## repositories; it saves the view layout: set GITBELLO_CONFIG to a scratch
## config before launching windowed.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const CHANGES: WorktreeView.View = WorktreeView.View.CHANGES
const HISTORY: WorktreeView.View = WorktreeView.View.HISTORY
const SHELVES: WorktreeView.View = WorktreeView.View.SHELVES
const COMPARE: WorktreeView.View = WorktreeView.View.COMPARE
const FILE: WorktreeView.View = WorktreeView.View.FILE
const SEARCH: WorktreeView.View = WorktreeView.View.SEARCH
const ALL: Array[WorktreeView.View] = [CHANGES, HISTORY, SHELVES, COMPARE, FILE, SEARCH]
## By View (its enum starts with History).
const NAMES: Array[String] = ["History", "Changes", "Shelves", "Compare", "File history", "Search"]

var _main: Main = null
var _out: String = ""
var _step: int = 0
var _mode: String = "dark"


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	var clean: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--clean="):
			clean = arg.trim_prefix("--clean=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or clean.is_empty() or _out.is_empty():
		printerr("view_switch_screenshots: pass --repo=<fixture> --clean=<repository> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	for mode: String in ["dark", "light"]:
		_mode = mode
		Actions.run_action(StringName("view.theme_" + mode))
		WorktreeView.set_layout(ALL, [CHANGES, HISTORY] as Array[WorktreeView.View])
		if not await _walk(repo, clean):
			return
		if not await _restart(repo):
			return
	Actions.run_action(&"view.theme_dark")
	WorktreeView.set_layout(ALL, [CHANGES, HISTORY] as Array[WorktreeView.View])
	if not await _narrow(repo):
		return
	get_tree().quit(0)


func _walk(repo: String, clean: String) -> bool:
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and not session.shelves().is_empty() \
			and session.change_count() > 0):
		return false
	var view: WorktreeView = page.active_view()
	if not await _wait(func() -> bool: return view.shelves_button().visible):
		return false
	for each: WorktreeView.View in [CHANGES, HISTORY, SHELVES]:
		view.show_view(each)
		await _shot(view, NAMES[each].to_lower())

	# ⋯: every view, pinned first; then Compare dragged up over the line.
	view.show_view(CHANGES)
	view.open_views_popover()
	await _shot(view, "views-popover")
	var list: Control = view.views_popover().list()
	var row_height: float = float(list.get_theme_constant(&"row_height", &"ViewsPopover"))
	var line_gap: float = float(list.get_theme_constant(&"line_gap", &"ViewsPopover"))
	var from: Vector2 = Vector2(12.0, row_height * 3.0 + line_gap + row_height / 2.0)
	var to: Vector2 = Vector2(12.0, row_height * 2.0 + 1.0)
	_mouse(list, from, true)
	_motion(list, from + Vector2(0.0, -8.0))
	_motion(list, to)
	await _shot(view, "popover-drag-compare-over-the-line")
	_mouse(list, to, false)
	await _shot(view, "popover-compare-pinned")
	view.views_popover().hide()

	# Compare and File history pinned, empty.
	view.show_view(COMPARE)
	await _shot(view, "compare-pinned-empty")
	WorktreeView.set_layout(ALL, [CHANGES, HISTORY, COMPARE, FILE] as Array[WorktreeView.View])
	view.show_view(FILE)
	await _shot(view, "file-history-pinned-empty")

	# Search on demand, with its ×.
	WorktreeView.set_layout(ALL, [CHANGES, HISTORY] as Array[WorktreeView.View])
	view.open_search("Improve")
	await _shot(view, "search-on-demand")
	view.open_views_popover()
	await _shot(view, "views-popover-search-open")
	view.views_popover().hide()
	_main.close_tab(_main.tab_count() - 1)

	# A repository without shelves: Shelves opened from the View menu, then pinned.
	page = _main.open_repo(clean)
	session = page.session
	if not await _wait(func() -> bool: return session.is_ready()):
		return false
	view = page.active_view()
	Actions.run_action(&"view.shelves")
	await _shot(view, "shelves-none-on-demand")
	WorktreeView.set_layout(ALL, [CHANGES, HISTORY, SHELVES] as Array[WorktreeView.View])
	await _shot(view, "shelves-none-pinned")
	WorktreeView.set_layout(ALL, [CHANGES, HISTORY] as Array[WorktreeView.View])
	_main.close_tab(_main.tab_count() - 1)
	return true


## Views left open with a selection come back after a restart.
func _restart(repo: String) -> bool:
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and not session.shelves().is_empty()):
		return false
	var view: WorktreeView = page.active_view()
	view.open_compare("HEAD~2", "HEAD", false)
	if not await _wait(func() -> bool: return view.compare().current_file() == "app.txt"):
		return false
	view.open_search("repo")
	if not await _wait(func() -> bool: return view.search().has_matches()):
		return false
	view.open_file_history("app.txt")
	var versions: FileHistoryList = view.file_view().version_list()
	if not await _wait(func() -> bool: return versions.row_count() >= 3):
		return false
	versions.select_only(versions.row_count() - 1)
	view.close_view(SHELVES)
	view.show_view(FILE)
	await _shot(view, "before-restart")
	_main.save_open_views()
	var saved: Dictionary = Core.saved_views(session.repo_path())
	print("  saved: %s" % [saved])
	_main.close_tab(_main.tab_count() - 1)
	# What a quit keeps (closing the tab forgot it).
	Core.set_saved_views(repo, saved)
	WorktreeView.shared_view = WorktreeView.start_view()
	page = _main.open_repo(repo)
	session = page.session
	view = page.active_view()
	if not await _wait(func() -> bool:
		return session.is_ready() and view.file_view().version_list().cursor == view.file_view().version_list().row_count() - 1 \
				and view.file_view().version_list().row_count() >= 3):
		return false
	await _shot(view, "after-restart-file-history")
	view.show_view(COMPARE)
	if not await _wait(func() -> bool: return view.compare().current_file() == "app.txt"):
		return false
	await _shot(view, "after-restart-compare")
	view.show_view(SEARCH)
	if not await _wait(func() -> bool: return view.search().has_matches()):
		return false
	await _shot(view, "after-restart-search")
	_main.close_tab(_main.tab_count() - 1)
	return true


## The minimum window width: every tab shown, icons only but the current one.
func _narrow(repo: String) -> bool:
	_mode = "dark"
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and not session.shelves().is_empty()):
		return false
	var view: WorktreeView = page.active_view()
	view.open_search("Improve")
	view.open_compare(view.current_side(), "HEAD~1", false)
	view.show_view(CHANGES)
	get_window().size = Vector2i(960, 640)
	await _shot(view, "narrow-changes")
	view.show_view(SEARCH)
	await _shot(view, "narrow-search")
	get_window().size = Vector2i(1280, 800)
	await _shot(view, "wide-again")
	_main.close_tab(_main.tab_count() - 1)
	return true


func _mouse(target: Control, at: Vector2, pressed: bool) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = pressed
	event.position = at
	target.call(&"_gui_input", event)


func _motion(target: Control, at: Vector2) -> void:
	var event: InputEventMouseMotion = InputEventMouseMotion.new()
	event.position = at
	event.button_mask = MOUSE_BUTTON_MASK_LEFT
	target.call(&"_gui_input", event)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("view_switch_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window with an open views popover drawn in, a 2x crop of the header
## row (and the popover), and the tabs and rows printed.
func _shot(view: WorktreeView, what: String) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	# Low processor mode draws only what changed: force a frame.
	RenderingServer.force_draw(false)
	var image: Image = get_viewport().get_texture().get_image()
	var full: Rect2i = Rect2i(Vector2i.ZERO, image.get_size())
	var tabs_row: Control = view.manage_button().get_parent() as Control
	var area: Rect2i = Rect2i(tabs_row.get_parent().get_global_rect()) if tabs_row.get_parent() is Control \
			else Rect2i(tabs_row.get_global_rect())
	area = area.grow(6)
	var popover: ViewsPopover = view.views_popover()
	if popover != null and popover.visible:
		var picture: Image = popover.get_texture().get_image()
		picture.convert(image.get_format())
		# The OS moves the off-screen window's popups back on screen: draw it
		# in under ⋯, where it opens.
		var anchor: Rect2 = view.manage_button().get_global_rect()
		var where: Vector2i = Vector2i(Vector2(anchor.position.x, anchor.end.y))
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - picture.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - picture.get_height()))
		image.blit_rect(picture, Rect2i(Vector2i.ZERO, picture.get_size()), where)
		area = area.merge(Rect2i(where, picture.get_size()).grow(6))
	_step += 1
	var file_name: String = "%02d-%s-%s" % [_step, what, _mode]
	var path: String = _out.path_join(file_name + ".png")
	image.save_png(path)
	area = area.intersection(full)
	if area.has_area():
		var crop: Image = image.get_region(area)
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join(file_name + "-2x.png"))
	print("SHOT ", path)
	var tabs: PackedStringArray = PackedStringArray()
	for each: WorktreeView.View in view.shown_views():
		var tab: String = NAMES[each] if view.shows_view_name(each) else "(%s icon)" % NAMES[each]
		if each == view.view:
			tab = "[%s]" % tab
		if view.view_tab(each).close.visible:
			tab += " ×"
		tabs.append(tab)
	print("  switch: %s | ⋯" % "  ".join(tabs))
	if view.view == COMPARE:
		print("  compare empty state: %s" % view.compare().blank_state().visible)
	elif view.view == FILE:
		print("  file history empty state: %s" % view.file_view().blank_state().visible)
	if view.view == COMPARE and view.compare().has_comparison():
		print("  compare: %s, focus %s, file %s" % [view.compare().shown_request(),
				view.compare().focused_commit().left(7), view.compare().current_file()])
	elif view.view == FILE and view.file_view().has_history():
		print("  file history: %s, version %s" % [view.file_view().shown_path(),
				String(view.file_view().current_version().get("subject", "uncommitted"))])
	elif view.view == SEARCH and view.search().is_open():
		print("  search: %s, match %s" % [view.search().field().text(), view.search().selected_match()])
	if popover != null and popover.visible:
		var rows: Array[Dictionary] = popover.shown_rows()
		for i: int in rows.size():
			if i == popover.pinned_rows():
				print("  popover: ────")
			var row: Dictionary = rows[i]
			var eye: String = "" if i < popover.pinned_rows() else ("  eye on" if bool(row["open"]) else "  eye off")
			var count: int = int(row.get("count", 0))
			print("  popover: %s%s%s" % [row["label"], " (%d)" % count if count > 0 else "", eye])
