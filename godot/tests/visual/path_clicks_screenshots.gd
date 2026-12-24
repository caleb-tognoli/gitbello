extends Node
## What the path over a diff does in each tab (docs/DIFF_VIEW.md, "The path")
## and the menus of files and folders (docs/MENUS_AND_TOOLTIPS.md, "Files and
## folders") in numbered shots, dark then light, each with a 2x crop: Changes'
## folder's files listed under it (also a folder of 40 with one picked, and
## over a card in All files), the folder's menu with Copy path ▸ beside it and
## the file's; History's, Compare's and a shelf's popover and menus; File
## history's file and folder menus and the history a folder's click shows;
## Search's folder menu and the search a click narrows; Files' folder shown in
## the tree with its menu; then Files at a shelf, the questions Switch version
## in Files (with the second button, from the working copy and from a long
## branch) and Deleted file (with Files empty and with tabs open), and
## the popover at the minimum window width. Links are
## clicked for real (pushed mouse buttons). Each shot prints the view, the
## version Files shows and the popover's rows, the menu's items (with why
## greyed ones are) or the question's lines and buttons. It builds its
## repository in `<work>` (an empty folder) and saves All files mode: launch
## with `GITBELLO_CONFIG` set to a scratch file.
## `--theme=dark` (or `light`) takes one theme's shots, so two runs can go side
## by side.
## Run: godot --path godot res://tests/visual/path_clicks_screenshots.tscn -- --work=<dir> --out=<dir> [--theme=<dark|light>]

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 10_000
const SIZE: Vector2i = Vector2i(1440, 820)
const LONG: String = "feature/checkout-redesign-with-saved-payment-methods-and-address-book"
const FILE: String = "src/checkout/payment.gd"

var _out: String = ""
var _step: int = 0
var _theme: String = "dark"
var _repo: String = ""
var _head: String = ""
var _main: Main = null
var _view: WorktreeView = null
var _files: FilesView = null
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	var themes: PackedStringArray = PackedStringArray(["dark", "light"])
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--theme="):
			themes = PackedStringArray([arg.trim_prefix("--theme=")])
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("path_clicks_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_repo = work.path_join("shop")
	_build_repo()
	root.gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = SIZE
	_view = _main.open_repo(_repo).active_view()
	_files = _view.files_view()
	await _wait(func() -> bool: return _view.session.is_ready() and _view.session.change_count() > 0 \
			and not _view.session.shelves().is_empty())
	for theme_name: String in themes:
		_theme = theme_name
		_step = 0
		Actions.run_action(StringName("view.theme_" + theme_name))
		await _changes_shots()
		await _commit_shots()
		await _shelf_shots()
		await _file_history_shots()
		await _search_shots()
		await _files_shots()
		await _question_shots()
		await _narrow_shots()
	get_tree().quit(0)


# --- The walk ------------------------------------------------------------------

func _changes_shots() -> void:
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	var panel: DiffPanel = changes.diff_panel()
	changes.reveal_path(FILE)
	await _wait(func() -> bool: return panel.shown_path() == FILE and panel.view().row_count() > 0)
	await _click(panel, "src/")
	await _popover_shot("changes-folder-files", changes.header_paths(), panel)
	await _click(panel, "src/checkout/", MOUSE_BUTTON_RIGHT)
	await _menu_shot("changes-folder-menu", "Copy path")
	await _click(panel, FILE, MOUSE_BUTTON_RIGHT)
	await _menu_shot("changes-file-menu", "Copy path")
	changes.reveal_path("assets/icons/icon-01.svg")
	await _wait(func() -> bool: return panel.shown_path() == "assets/icons/icon-01.svg")
	await _click(panel, "assets/icons/")
	await _popover_shot("changes-folder-of-forty", changes.header_paths(), panel)
	await _click(panel, "assets/icons/")
	changes.header_paths().popover().rows().file_chosen.emit("assets/icons/icon-30.svg")
	await _wait(func() -> bool: return panel.shown_path() == "assets/icons/icon-30.svg")
	await _shot("changes-file-picked")
	var list: FoldingFileList = changes.list()
	print("  row %d at %d of %d" % [list.cursor, int(list.row_top(list.cursor) - list.scroll_offset()), int(list.size.y)])

	changes.set_changes_all_files(true)
	changes.reveal_path(FILE)
	var stream: DiffStream = changes.changes_stream()
	await _wait(func() -> bool:
		var card: DiffPanel = stream.panel_of_file(stream.file_of_path(FILE))
		return card != null and card.view().row_count() > 0)
	await _frames(20)
	var card_panel: DiffPanel = stream.panel_of_file(stream.file_of_path(FILE))
	await _click(card_panel, "src/")
	await _popover_shot("all-files-folder-files", changes.header_paths(), card_panel)
	changes.set_changes_all_files(false)


func _commit_shots() -> void:
	_view.show_in_history(_head, true, FILE)
	var details: CommitDetails = _view.history().details()
	await _wait(func() -> bool: return details.diff_panel().shown_path() == FILE and details.diff_panel().view().row_count() > 0)
	await _click(details.diff_panel(), "src/")
	await _popover_shot("history-folder-files", details.header_paths(), details.diff_panel())
	await _click(details.diff_panel(), "src/", MOUSE_BUTTON_RIGHT)
	await _menu_shot("history-folder-menu")
	await _click(details.diff_panel(), FILE, MOUSE_BUTTON_RIGHT)
	await _menu_shot("history-file-menu")

	_view.open_compare("v2.3", "main", false)
	var compare: CompareView = _view.compare()
	await _wait(func() -> bool: return not compare.shown_file().is_empty() and compare.shown_view().row_count() > 0)
	await _click(compare.shown_diff_panel(), "src/")
	await _popover_shot("compare-folder-files", compare.header_paths(), compare.shown_diff_panel())
	await _click(compare.shown_diff_panel(), "src/", MOUSE_BUTTON_RIGHT)
	await _menu_shot("compare-folder-menu")
	_view.close_compare()


func _shelf_shots() -> void:
	_view.show_view(WorktreeView.View.SHELVES)
	var changes: ChangesView = _view.changes()
	var panel: DiffPanel = changes.diff_panel()
	await _wait(func() -> bool: return changes.shelf_files().row_count() > 0)
	changes.shelf_files().choose_path("src/checkout/greeting.gd", true)
	await _wait(func() -> bool: return panel.shown_path() == "src/checkout/greeting.gd" and panel.view().row_count() > 0)
	await _click(panel, "src/checkout/")
	await _popover_shot("shelf-folder-files", changes.header_paths(), panel)
	await _click(panel, "src/checkout/", MOUSE_BUTTON_RIGHT)
	await _menu_shot("shelf-folder-menu")
	await _click(panel, "src/checkout/greeting.gd", MOUSE_BUTTON_RIGHT)
	await _menu_shot("shelf-file-menu")
	await _click(panel, "src/checkout/greeting.gd")
	await _shows("src/checkout/greeting.gd")
	await _shot("shelf-file-in-files")
	_crop("shelf-file-in-files", Rect2i(0, 40, 720, 180))
	_files.close()


func _file_history_shots() -> void:
	_view.open_file_history(FILE)
	var history: FileView = _view.file_view()
	await _wait(func() -> bool: return history.version_list().row_count() > 2 and history.blame_view().row_count() > 0)
	await _click_label(history, FILE, MOUSE_BUTTON_RIGHT)
	await _menu_shot("file-history-file-menu")
	await _click_label(history, "src/checkout/", MOUSE_BUTTON_RIGHT)
	await _menu_shot("file-history-folder-menu")
	await _click_label(history, "src/checkout/")
	await _wait(func() -> bool: return _view.view == WorktreeView.View.HISTORY)
	await _frames(30)
	await _shot("folder-commit-history")
	_view.history().set_paths(PackedStringArray())
	_view.close_file_history()


func _search_shots() -> void:
	_view.open_search("total", {}, PackedStringArray())
	var search: SearchView = _view.search()
	await _wait(func() -> bool: return search.has_matches() and search.preview().row_count() > 0)
	await _frames(20)
	await _click_label(search, "src/checkout/", MOUSE_BUTTON_RIGHT)
	await _menu_shot("search-folder-menu")
	await _click_label(search, String(search.selected_match().get("path", "")), MOUSE_BUTTON_RIGHT)
	await _menu_shot("search-file-menu")
	await _click_label(search, "src/checkout/")
	await _wait(func() -> bool: return search.filters() == PackedStringArray(["path:src/checkout/"]) and search.has_matches())
	await _frames(20)
	await _shot("search-in-the-folder")
	_view.close_search()


func _files_shots() -> void:
	_view.open_in_files(FILE)
	await _shows(FILE)
	await _frames(20)
	await _click_label(_files, "src/")
	await _shot("files-folder-in-the-tree")
	_crop("files-folder-in-the-tree", Rect2i(0, 40, 720, 260))
	await _click_label(_files, "src/", MOUSE_BUTTON_RIGHT)
	await _menu_shot("files-folder-menu")
	await _click_label(_files, FILE, MOUSE_BUTTON_RIGHT)
	await _menu_shot("files-file-menu")


func _question_shots() -> void:
	# Files has a tab of the working copy: a commit's file asks.
	_files.keep_tab(int(_files.current_tab()["id"]))
	_view.show_in_history(_head, true, FILE)
	var details: CommitDetails = _view.history().details()
	await _wait(func() -> bool: return details.shown_file() == FILE and details.diff_panel().shown_path() == FILE)
	await _click(details.diff_panel(), FILE)
	await _question_shot("switch-or-open-here")
	_files.set_version("refs/heads/" + LONG)
	await _wait(func() -> bool: return _files.version().ends_with(LONG))
	await _click(details.diff_panel(), FILE)
	await _question_shot("switch-or-open-in-a-long-branch")
	_files.close()

	# A deleted file, with Files empty, then with a tab open that lacks it.
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	changes.reveal_path("src/removed.gd")
	await _wait(func() -> bool: return changes.diff_panel().shown_path() == "src/removed.gd")
	await _click(changes.diff_panel(), "src/removed.gd")
	await _question_shot("deleted-file")
	_view.open_in_files(FILE)
	await _shows(FILE)
	_view.show_view(WorktreeView.View.CHANGES)
	await _click(changes.diff_panel(), "src/removed.gd")
	await _question_shot("deleted-file-with-a-tab-open")
	_files.close()


func _narrow_shots() -> void:
	root.size = root.min_size if root.min_size.x > 0 else Vector2i(960, 600)
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	changes.reveal_path(FILE)
	var panel: DiffPanel = changes.diff_panel()
	await _wait(func() -> bool: return panel.shown_path() == FILE)
	await _frames(20)
	for link: String in ["src/", "src/checkout/"]:
		if panel.link_rect(link).size.x > 0.0:
			await _click(panel, link)
			await _popover_shot("minimum-width", changes.header_paths(), panel)
			break
	root.size = SIZE
	await _frames(20)


# --- The mouse -------------------------------------------------------------------

## Clicks `link` of the path over `panel`'s diff.
func _click(panel: DiffPanel, link: String, button: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	await _frames(4)
	await _click_at(panel.path_control(), panel.link_rect(link), link, button)


## Clicks `link` of the one path label `view` shows.
func _click_label(view: Control, link: String, button: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	await _frames(4)
	var label: PathLabel = _find(view, func(node: Node) -> bool:
		return node is PathLabel and (node as PathLabel).is_visible_in_tree() \
				and _link_rect(node as PathLabel, link).size.x > 0.0) as PathLabel
	await _click_at(label, _link_rect(label, link), link, button)


## Where `link` is in `label` (empty: nowhere).
func _link_rect(label: PathLabel, link: String) -> Rect2:
	var from: int = -1
	var to: int = -1
	for x: int in int(label.size.x) if label != null else 0:
		if label.link_at(float(x)) == link:
			from = x if from < 0 else from
			to = x
	return Rect2(from, 0.0, to - from, label.size.y) if from >= 0 else Rect2()


func _click_at(label: Control, rect: Rect2, link: String, button: MouseButton) -> void:
	if label == null or rect.size.x <= 0.0:
		printerr("path_clicks_screenshots: no link ", link)
		return
	var at: Vector2 = label.global_position + rect.get_center()
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = button
		event.pressed = pressed
		event.position = at
		event.global_position = at
		root.push_input(event)
	await _frames(3)


# --- Shots -----------------------------------------------------------------------

func _shot(name_text: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	root.get_texture().get_image().save_png(_out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text]))
	print("%02d %s %s: view %s, Files at '%s' on '%s'" % [_step, _theme, name_text,
			WorktreeView.VIEW_IDS[_view.view], _files.version(), _files.current_path()])


## Part of the last shot, twice as large.
func _crop(name_text: String, rect: Rect2i) -> void:
	var image: Image = root.get_texture().get_image()
	var clip: Rect2i = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if clip.size.x <= 0 or clip.size.y <= 0:
		return
	var crop: Image = image.get_region(clip)
	crop.resize(clip.size.x * 2, clip.size.y * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s-2x.png" % [_step, _theme, name_text]))


func _header_of(panel: DiffPanel) -> Rect2i:
	var path: Control = panel.path_control()
	return Rect2i(Rect2(path.global_position, Vector2(560.0, path.size.y)).grow(10.0))


func _popover_shot(name_text: String, paths: HeaderPaths, panel: DiffPanel) -> void:
	await _frames(20)
	await _shot(name_text)
	var popover: FolderPopover = paths.popover()
	if popover == null or not popover.visible:
		printerr("path_clicks_screenshots: no popover for ", name_text)
		return
	_crop(name_text, Rect2i(popover.position, popover.size).merge(_header_of(panel)).grow(6))
	var rows: PackedStringArray = PackedStringArray()
	for index: int in mini(popover.rows().row_count(), 6):
		var row: Dictionary = popover.rows().row(index)
		rows.append("%s +%s −%s" % [row.get("path", ""), row.get("additions", "?"), row.get("deletions", "?")])
	print("  popover %s, %d rows: %s" % [popover.size, popover.rows().row_count(), ", ".join(rows)])
	popover.hide()
	await _frames(3)


## The menu open now, with its submenu `beside` drawn to its right.
func _menu_shot(name_text: String, beside: String = "") -> void:
	var menu: ActionMenu = _find(root, func(node: Node) -> bool:
		return node is ActionMenu and (node as ActionMenu).visible) as ActionMenu
	if menu == null:
		printerr("path_clicks_screenshots: no menu open for ", name_text)
		return
	var area: Rect2i = Rect2i(menu.position, menu.size)
	var child: ActionMenu = menu.submenu(tr(beside)) if not beside.is_empty() else null
	if child != null:
		child.popup(Rect2i(menu.position + Vector2i(menu.size.x - 4, 30), Vector2i.ZERO))
		await _frames(2)
		area = area.merge(Rect2i(child.position, child.size))
	await _shot(name_text)
	_crop(name_text, area.grow(4))
	print("  items: ", menu.labels(true))
	for index: int in menu.item_count:
		if menu.is_item_disabled(index) and not menu.is_item_separator(index):
			print("    greyed %s: %s" % [menu.get_item_text(index), menu.get_item_tooltip(index)])
	if child != null:
		print("  %s: %s" % [beside, child.labels()])
		child.hide()
	menu.hide()
	await _frames(3)


func _question_shot(name_text: String) -> void:
	await _wait(func() -> bool: return _view.version_question() != null)
	await _shot(name_text)
	var question: FormDialog = _view.version_question()
	if question == null:
		return
	_crop(name_text, Rect2i(question.position - Vector2i(0, 36), question.size + Vector2i(0, 36)).grow(8))
	print("  %s | %s | %s" % [question.title, question.question_text(), question.button_texts()])
	question.hide()
	question.canceled.emit()
	await _frames(3)


func _find(from: Node, matches: Callable) -> Node:
	if matches.call(from):
		return from
	for child: Node in from.get_children(true):
		var found: Node = _find(child, matches)
		if found != null:
			return found
	return null


## Waits until the file at `path` is read and shown.
func _shows(path: String) -> bool:
	return await _wait(func() -> bool:
		return _files.current_path() == path and not String(_files.info()["kind"]).is_empty() \
				and _files.panel().shown_path() == path)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("path_clicks_screenshots: timed out after shot %d (%s)" % [_step, _theme])
			return false
		await get_tree().process_frame
	return true


# --- The repository -----------------------------------------------------------------

func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_write("README.md", "# Shop\n\nA small shop.\n")
	_write(FILE, _payment(10))
	_write("src/checkout/totals.gd", "class_name Totals\n\n\n## Rounds a total to whole cents.\nstatic func round_total(value: float) -> float:\n\treturn roundf(value * 100.0) / 100.0\n")
	_write("src/main.gd", "extends Node\n\n\nfunc _ready() -> void:\n\tprint(\"Shop\")\n")
	_write("src/removed.gd", "extends Node\n")
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Add the shop"])
	_git(["tag", "v2.3"])
	_git(["branch", LONG])
	_write(FILE, _payment(15))
	_git(["commit", "-q", "-a", "-m", "Wait longer for the bank"])
	_write(FILE, _payment(20))
	_write("src/main.gd", "extends Node\n\n\nfunc _ready() -> void:\n\tprint(\"The shop\")\n")
	_git(["commit", "-q", "-a", "-m", "Fix the login loop"])
	_head = _git(["rev-parse", "HEAD"])
	_write("src/checkout/greeting.gd", "extends Node\n\n\nfunc greet(name_text: String) -> String:\n\treturn \"Hello, \" + name_text\n")
	_write("src/checkout/totals.gd", "class_name Totals\n\n\nstatic func round_total(value: float) -> float:\n\treturn snappedf(value, 0.01)\n")
	_git(["stash", "push", "-q", "-u", "-m", "Greeting"])
	_write(FILE, _payment(30))
	_write("src/checkout/coupon.gd", "class_name Coupon\n\nvar percent: int = 10\n")
	_write("src/main.gd", "extends Node\n\n\nfunc _ready() -> void:\n\tprint(\"Welcome\")\n")
	for index: int in 40:
		_write("assets/icons/icon-%02d.svg" % (index + 1), "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\n\t<circle cx=\"8\" cy=\"8\" r=\"%d\"/>\n</svg>\n" % (index % 7 + 1))
	DirAccess.remove_absolute(_repo.path_join("src/removed.gd"))


func _payment(timeout: int) -> String:
	return ("class_name Payment\nextends RefCounted\n## Sends orders to the bank.\n\nconst RETRIES: int = 2\nconst TIMEOUT: int = %d\n\n"
			+ "\nfunc pay(order: Dictionary) -> bool:\n\tvar total: float = Totals.round_total(order[\"total\"])\n"
			+ "\tfor attempt: int in RETRIES:\n\t\tif send(order, total):\n\t\t\treturn true\n\treturn false\n\n"
			+ "\nfunc send(order: Dictionary, total: float) -> bool:\n\treturn total > 0.0 and not order.is_empty()\n") % timeout


func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(_repo.path_join(path).get_base_dir())
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(args: Array) -> String:
	var full: PackedStringArray = PackedStringArray(["-C", _repo, "-c", "user.name=Ada Rossi", "-c",
			"user.email=ada@example.com", "-c", "core.autocrlf=false"])
	full.append_array(PackedStringArray(args))
	var output: Array = []
	if OS.execute("git", full, output, true) != 0:
		printerr("path_clicks_screenshots: git %s failed: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
