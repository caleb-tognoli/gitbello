extends Node
## The ways into the Files view (docs/FILES_VIEW.md, Open in Files) in
## numbered shots, dark then light: the menus with Open in Files (drawn in,
## each with a 2x crop, its items printed): a file and a diff of Changes, a
## deleted file, a commit's file, Compare's, a shelf's, a
## version and the blame of File history, a match and the preview of Search, a
## definition; Files opened on the caret's line, a Markdown file's text at a
## line; the question before the version switches (from the working copy, from
## a long branch), then the one about unsaved typing (2x crops); the view as
## it was left and as a restart brings it back; and Settings → Keyboard with
## the shared keys. Each shot prints the view, the version and the tabs. It
## builds its repository in `<work>` (an empty folder) and saves the Markdown
## mode and the open views: launch with `GITBELLO_CONFIG` set to a scratch
## file.
## Run: godot --path godot res://tests/visual/files_routes_screenshots.tscn -- --work=<dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const SIZE: Vector2i = Vector2i(1280, 760)
const LONG: String = "feature/checkout-redesign-with-saved-payment-methods-and-address-book"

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
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("files_routes_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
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
	for theme_name: String in ["dark", "light"]:
		_theme = theme_name
		Actions.run_action(StringName("view.theme_" + theme_name))
		await _open_repo()
		await _menu_shots()
		await _open_shots()
		await _question_shots()
		await _restart_shots()
		await _keyboard_shot()
	Core.set_diff_mode("markdown", "unified")
	get_tree().quit(0)


func _open_repo() -> void:
	if _main.tab_count() > 0:
		_main.close_tab(0)
	# The closed tab's view is gone before the same repository opens again.
	await _frames(3)
	_view = _main.open_repo(_repo).active_view()
	_files = _view.files_view()
	await _wait(func() -> bool: return _view.session.is_ready() and _view.session.change_count() > 0 \
			and not _view.session.shelves().is_empty())


# --- The walk ------------------------------------------------------------------

func _menu_shots() -> void:
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	changes.reveal_path("src/payment.gd")
	await _wait(func() -> bool: return _row_of(changes.diff_view(), "TIMEOUT") >= 0)
	await _row_menu("changes-file-menu", changes.list())
	await _text_menu("changes-diff-menu", changes.diff_view(), "TIMEOUT")
	changes.reveal_path("src/removed.gd")
	await _frames(20)
	await _row_menu("changes-deleted-file-menu", changes.list())

	_view.show_in_history(_head, true, "src/payment.gd")
	var details: CommitDetails = _view.history().details()
	await _wait(func() -> bool: return details.shown_file() == "src/payment.gd" and details.diff_panel().view().row_count() > 0)
	await _row_menu("history-file-menu", details.files())

	_view.open_compare("v2.3", "main", false)
	await _wait(func() -> bool: return _view.compare().shown_file() != "" and _view.compare().shown_view().row_count() > 0)
	await _row_menu("compare-file-menu", _view.compare().file_list())
	_view.close_compare()

	_view.show_view(WorktreeView.View.SHELVES)
	await _wait(func() -> bool: return not changes.selected_shelf_file().is_empty() and changes.diff_view().row_count() > 0)
	await _row_menu("shelf-file-menu", changes.shelf_files())

	_view.open_file_history("src/payment.gd")
	var history: FileView = _view.file_view()
	await _wait(func() -> bool:
		var row: int = history.version_list().row_of(_head)
		return row >= 0 and history.version_list().row_count() > row)
	history.version_list().select_only(history.version_list().row_of(_head))
	await _wait(func() -> bool: return history.shown_version() == _head and history.blame_view().row_count() > 8)
	await _row_menu("version-menu", history.version_list())
	await _text_menu("blame-menu", history.blame_view(), "round_total")
	_view.close_file_history()

	_view.open_search("round_total", {}, PackedStringArray())
	var search: SearchView = _view.search()
	await _wait(func() -> bool: return search.has_matches() and search.preview().row_count() > 0)
	await _row_menu("search-match-menu", search.results())
	await _text_menu("search-preview-menu", search.preview(), "round_total")

	_view.find_definition({"name": "round_total", "path": "src/payment.gd", "source": "", "line": 9, "column": 1})
	await _wait(func() -> bool: return not _view.definition_row().is_empty())
	await _row_menu("definition-menu", _view.definitions_tab().list())
	_view.panel_of(WorktreeView.View.SEARCH).close_content(DefinitionsTab.ID)


func _open_shots() -> void:
	var changes: ChangesView = _view.changes()
	_view.show_view(WorktreeView.View.CHANGES)
	changes.reveal_path("src/payment.gd")
	await _wait(func() -> bool: return _row_of(changes.diff_view(), "TIMEOUT: int = 30") >= 0)
	changes.diff_view().grab_focus()
	changes.diff_view().select_only(_row_of(changes.diff_view(), "TIMEOUT: int = 30"))
	Actions.run_action(&"files.open")
	await _shows("src/payment.gd")
	await _shot("opened-at-the-line")
	Core.set_diff_mode("markdown", "preview")
	_view.open_search("Retries", {}, PackedStringArray())
	await _wait(func() -> bool: return String(_view.search().selected_match().get("path", "")) == "README.md")
	_view.search().results().line_activated.emit(int(_view.session.repo_search_info()["selected"]),
			int(_view.search().selected_match()["number"]))
	await _shows("README.md")
	await _shot("markdown-text-at-the-line")


func _question_shots() -> void:
	_files.keep_tab(int(_files.current_tab()["id"]))
	_files.open_file("src/totals.gd", true)
	_files.open_file("src/main.gd", true)
	await _shows("src/main.gd")
	_view.show_in_history(_head, true, "src/payment.gd")
	await _wait(func() -> bool: return _view.history().details().shown_file() == "src/payment.gd")
	Actions.run_action(&"files.open")
	await _question_shot("switch-version", await _asked())
	_answer(_view.version_question(), false)
	_files.set_version("refs/heads/" + LONG)
	await _wait(func() -> bool: return _files.version().ends_with(LONG))
	Actions.run_action(&"files.open")
	await _question_shot("switch-version-long-branch", await _asked())
	_answer(_view.version_question(), false)
	# Unsaved typing: asked once the version is settled.
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	changes.reveal_path("notes.txt")
	var diff: DiffView = changes.diff_view()
	await _wait(func() -> bool: return _row_of(diff, "Ask") >= 0)
	_view.session.draft_begin("changes")
	await _wait(func() -> bool: return bool(_view.session.draft_status().get("ready", false)))
	diff.editor.place(Vector2i.ZERO)
	diff.grab_focus()
	var typed: InputEventKey = InputEventKey.new()
	typed.pressed = true
	typed.keycode = KEY_X
	typed.unicode = 120
	root.push_input(typed)
	await _wait(func() -> bool: return changes.unsaved().is_dirty())
	Actions.run_action(&"files.open")
	_answer(await _asked(), true)
	await _frames(3)
	await _question_shot("then-unsaved-typing", changes.unsaved().open_dialog())
	changes.unsaved().answer("cancel")
	await _shot("cancelled")
	changes.unsaved().discard()


func _restart_shots() -> void:
	_view.show_view(WorktreeView.View.FILES)
	_files.set_version("refs/heads/release/2.4")
	await _wait(func() -> bool: return _files.version() == "refs/heads/release/2.4")
	_files.open_file("src/payment.gd", false)
	await _shows("src/payment.gd")
	await _wait(func() -> bool: return _files.panel().view().row_count() > 8)
	_files.go_to_line(9)
	await _shot("before-the-restart")
	_main.save_open_views()
	var saved: Dictionary = Core.saved_views(_view.session.repo_path())
	_main.close_tab(0)
	Core.set_saved_views(_repo, saved)
	WorktreeView.shared_view = WorktreeView.start_view()
	await _open_repo()
	await _shows("src/payment.gd")
	await _wait(func() -> bool: return _files.panel().view().row_count() > 8 and _files.list().row_count() > 1)
	await _shot("after-the-restart")
	_files.close()


func _keyboard_shot() -> void:
	Actions.run_action(&"app.keyboard_shortcuts")
	var settings: SettingsWindow = _find(root, func(node: Node) -> bool:
		return node is SettingsWindow and (node as SettingsWindow).visible) as SettingsWindow
	var page: ShortcutsPage = _find(settings, func(node: Node) -> bool: return node is ShortcutsPage) as ShortcutsPage
	page.search.set_text("tab")
	await _shot("shared-keys")
	page.search.set_text("open in files")
	await _shot("open-in-files-key")
	page.search.set_text("")
	settings.hide()


# --- Shots -----------------------------------------------------------------------

func _shot(name_text: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	root.get_texture().get_image().save_png(_out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text]))
	var names: PackedStringArray = PackedStringArray()
	for tab: Dictionary in _view.session.files_tabs():
		names.append(("*" if bool(tab["current"]) else "") + String(tab["path"]))
	print("%02d %s %s: view %s, version '%s', tabs %s, line %d" % [_step, _theme, name_text,
			WorktreeView.VIEW_IDS[_view.view], _files.version(), " ".join(names), _files.panel().view().cursor + 1])


## Part of the last shot, twice as large.
func _crop(name_text: String, rect: Rect2i) -> void:
	var image: Image = root.get_texture().get_image()
	var clip: Rect2i = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if clip.size.x <= 0 or clip.size.y <= 0:
		return
	var crop: Image = image.get_region(clip)
	crop.resize(clip.size.x * 2, clip.size.y * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s-2x.png" % [_step, _theme, name_text]))


## The menu of `list`'s row under its cursor.
func _row_menu(name_text: String, list: VirtualList) -> void:
	list.grab_focus()
	list.context_menu_requested.emit(list.cursor,
			Vector2(90.0, list.row_top(list.cursor) - list.scroll_offset() + 14.0))
	await _menu_shot(name_text)


## The menu of `text`, right-clicked on `word`.
func _text_menu(name_text: String, text: DiffView, word: String) -> void:
	var row: int = _row_of(text, word)
	text.grab_focus()
	var press: InputEventMouseButton = InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_RIGHT
	press.pressed = true
	press.position = text.text_position(row, text.line_text(row).find(word) + 1)
	text._gui_input(press)
	await _menu_shot(name_text)


func _menu_shot(name_text: String) -> void:
	await _shot(name_text)
	var menu: ActionMenu = _find(root, func(node: Node) -> bool:
		return node is ActionMenu and (node as ActionMenu).visible) as ActionMenu
	if menu == null:
		printerr("files_routes_screenshots: no menu open for ", name_text)
		return
	_crop(name_text, Rect2i(menu.position, menu.size).grow(4))
	print("  items: ", menu.labels(true))
	for index: int in menu.item_count:
		if menu.is_item_disabled(index) and not menu.is_item_separator(index):
			print("    greyed %s: %s" % [menu.get_item_text(index), menu.get_item_tooltip(index)])
	menu.hide()
	await _frames(3)


func _question_shot(name_text: String, question: FormDialog) -> void:
	await _shot(name_text)
	if question == null:
		printerr("files_routes_screenshots: no question for ", name_text)
		return
	_crop(name_text, Rect2i(question.position - Vector2i(0, 36), question.size + Vector2i(0, 36)).grow(8))
	print("  %s | %s | %s" % [question.title, question.question_text(), question.button_texts()])


## The question about the version, once the look for the file is over.
func _asked() -> FormDialog:
	await _wait(func() -> bool: return _view.version_question() != null)
	return _view.version_question()


func _answer(question: FormDialog, yes: bool) -> void:
	if question == null:
		return
	if yes:
		question.submit()
	else:
		question.hide()
		question.canceled.emit()


func _find(from: Node, matches: Callable) -> Node:
	if matches.call(from):
		return from
	for child: Node in from.get_children(true):
		var found: Node = _find(child, matches)
		if found != null:
			return found
	return null


func _row_of(diff: DiffView, text: String) -> int:
	for row: int in diff.row_count():
		if diff.line_text(row).contains(text):
			return row
	return -1


## Waits until the file at `path` is read and shown.
func _shows(path: String) -> bool:
	return await _wait(func() -> bool:
		return _files.current_path() == path and not String(_files.info()["kind"]).is_empty())


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("files_routes_screenshots: timed out after shot %d (%s)" % [_step, _theme])
			return false
		await get_tree().process_frame
	return true


# --- The repository -----------------------------------------------------------------

func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_write("README.md", "# Shop\n\nA small shop.\n\n## Settings\n\n| Name | Default |\n| --- | --- |\n| Timeout | 20 |\n| Retries | 2 |\n")
	_write("src/payment.gd", _payment(10))
	_write("src/totals.gd", "class_name Totals\n\n\n## Rounds a total to whole cents.\nstatic func round_total(value: float) -> float:\n\treturn roundf(value * 100.0) / 100.0\n")
	_write("src/main.gd", "extends Node\n\n\nfunc _ready() -> void:\n\tprint(\"Shop\")\n")
	_write("src/removed.gd", "extends Node\n")
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Add the shop"])
	_git(["tag", "v2.3"])
	_git(["branch", "release/2.4"])
	_git(["branch", LONG])
	_write("src/payment.gd", _payment(20))
	_git(["commit", "-q", "-a", "-m", "Fix the login loop"])
	_head = _git(["rev-parse", "HEAD"])
	_write("src/main.gd", "extends Node\n\n\nfunc _ready() -> void:\n\tprint(\"The shop\")\n")
	_git(["stash", "push", "-q", "-m", "Greeting"])
	_write("src/payment.gd", _payment(30))
	_write("notes.txt", "Ask the bank about its limits.\n")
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
		printerr("files_routes_screenshots: git %s failed: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
