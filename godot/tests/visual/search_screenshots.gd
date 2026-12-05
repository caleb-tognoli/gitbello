extends Node
## Search in numbered shots, dark then light: the empty tab after
## Ctrl+Shift+F, a search's results with the selected match's file, the
## options popover with the Files filter, Include ignored finding the build
## log, a filtered search, a folded file, F3 into another file, a long
## minified line, a match's menu, Copy results' toast, a regex, a
## failed regex, no match with an option on, the 10,000-match cap, History's
## commit menu with Search in this commit… and that commit's search with its
## chip; then the results, the options, the cap and the commit's search in
## the light theme. Each shot prints what the field counts and the selected
## match. Pass --repo=<repository built by tests/visual/search_prep.sh>
## --out=<directory> and set GITBELLO_CONFIG to a scratch config before
## launching windowed (read-only on the repository; it saves Search's options
## and last query, and copies nothing to the clipboard).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 1
var _search: SearchView = null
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
		printerr("search_screenshots: pass --repo=<search_prep.sh repository> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready()):
		return
	var worktree: WorktreeView = page.active_view()
	_search = worktree.search()
	var list: SearchResultsList = _search.results()
	Actions.run_action(&"view.theme_dark")
	page.show_view(WorktreeView.View.CHANGES)
	Actions.run_action(&"search.open")
	await _shot("empty")

	if not await _query("token"):
		return
	await _shot("results")
	_search.field().open_options()
	await _shot("options", _search.field().options_popover())
	_search.field().options_popover().hide()
	_search.field().set_option("ignored", true)
	if not await _settled():
		return
	await _shot("include-ignored")
	_search.field().set_option("ignored", false)
	if not await _settled():
		return
	_search.field().options_popover().set_value("paths", "src/, !src/auth/login.rs")
	_search.field().options_popover().changed.emit("paths", "src/, !src/auth/login.rs")
	if not await _settled():
		return
	await _shot("files-filter")
	_search.field().clear_options()
	if not await _settled():
		return
	# The first file folded from the keyboard, the cursor on its header.
	list.grab_focus()
	list.put_cursor(1)
	_press(KEY_LEFT, list)
	await _wait(func() -> bool: return list.cursor == 0)
	await _shot("folded")
	_press(KEY_RIGHT, list)
	# F3 on into the second file: the preview follows.
	var first_file: String = list.path_at(0)
	for i: int in 40:
		_search.step(true)
		if String(_search.selected_match().get("path", "")) != first_file:
			break
	await _wait(func() -> bool:
		return _session.repo_search_preview_info().get("path", "") == _search.selected_match().get("path", ""))
	await _shot("step-next-file")
	# The minified line, clipped around its match.
	for row: int in list.row_count():
		if list.path_at(row) == "web/vendor.min.js" and not list.is_file_row(row):
			list.put_cursor(row)
			list.scroll_to_row(row)
			_session.repo_search_select(list.line_at(row))
			break
	await _wait(func() -> bool:
		return _session.repo_search_preview_info().get("path", "") == "web/vendor.min.js")
	await _shot("long-line")
	var menu_row: int = list.cursor
	var menu_at: Vector2 = Vector2(160.0, list.row_top(menu_row) - list.scroll_offset() + 10.0)
	list.context_menu_requested.emit(menu_row, menu_at)
	await _shot("menu", _search.menu(), list.get_global_rect().position + menu_at)
	_search.menu().hide()
	var clipboard: Callable = Main.clipboard
	var copied: Array[String] = []
	Main.clipboard = func(text: String) -> void: copied.append(text)
	Actions.run_action(&"search.copy_results")
	await _shot("copied-toast")
	Main.clipboard = clipboard
	var copied_text: String = ""
	if not copied.is_empty():
		copied_text = copied.back()
	var copied_lines: PackedStringArray = copied_text.split(char(10), false)
	print("COPIED %d lines, first: %s" % [copied_lines.size(), copied_lines[0].left(120) if not copied_lines.is_empty() else "-"])

	_search.field().set_option("regex", true)
	if not await _query("tok(en|ens)\\b"):
		return
	await _shot("regex")
	if not await _query("tok("):
		return
	await _shot("regex-error")
	_search.field().set_option("regex", false)
	_search.field().set_option("whole_word", true)
	if not await _query("toke"):
		return
	await _shot("no-match-option-on")
	_search.field().clear_options()
	if not await _query("item"):
		return
	await _shot("capped")

	# History's commit menu, then that commit's tree.
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	if not await _wait(func() -> bool: return history.commit_list().row_count() > 1):
		return
	# The first commit: the one before the type was renamed.
	history.commit_list().select_only(history.commit_list().row_count() - 1)
	var history_at: Vector2 = Vector2(200, history.commit_list().row_top(history.commit_list().cursor) + 30)
	history.commit_menu_requested.emit(history.commit_list().get_screen_position() + history_at)
	await _shot("history-menu", worktree.context_menu(), history.commit_list().get_global_rect().position + history_at)
	worktree.context_menu().hide()
	Actions.run_action(&"commit.search")
	if not await _query("seen"):
		return
	await _shot("commit-search")

	Actions.run_action(&"view.theme_light")
	_search.set_scope({})
	if not await _query("token"):
		return
	await _shot("results-light")
	_search.field().open_options()
	await _shot("options-light", _search.field().options_popover())
	_search.field().options_popover().hide()
	if not await _query("item"):
		return
	await _shot("capped-light")
	page.show_view(WorktreeView.View.HISTORY)
	await get_tree().process_frame
	if not Actions.run_action(&"commit.search"):
		printerr("search_screenshots: Search in this commit did not run")
	if not await _query("seen"):
		return
	await _shot("commit-search-light")
	Actions.run_action(&"view.theme_dark")
	Actions.run_action(&"search.close")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Searches `text` and waits for the results and the preview.
func _query(text: String) -> bool:
	_search.field().set_text(text)
	return await _settled()


func _settled() -> bool:
	_search.run_now()
	if not await _wait(func() -> bool: return String(_search.info().get("state", "")) in ["done", "error"]):
		return false
	if int(_search.info().get("lines", 0)) > 0:
		return await _wait(func() -> bool:
			return String(_session.repo_search_preview_info().get("state", "")) not in ["", "loading"])
	return true


func _press(keycode: Key, target: Control) -> void:
	var key: InputEventKey = InputEventKey.new()
	key.keycode = keycode
	key.pressed = true
	target._gui_input(key)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not predicate.call():
		if Time.get_ticks_msec() > deadline:
			printerr("search_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, with `popup` drawn in where it shows, or at `anchor` (in the
## window) for a menu, which the OS keeps on screen away from the window.
func _shot(file_name: String, popup: Window = null, anchor: Vector2 = Vector2(-1, -1)) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var shown: Image = popup.get_texture().get_image()
		shown.convert(image.get_format())
		var at: Vector2i = popup.position - (get_window().position if not get_window().gui_embed_subwindows else Vector2i.ZERO)
		if anchor.x >= 0.0:
			at = Vector2i(anchor)
		at.x = clampi(at.x, 0, maxi(0, image.get_width() - shown.get_width()))
		at.y = clampi(at.y, 0, maxi(0, image.get_height() - shown.get_height()))
		image.blit_rect(shown, Rect2i(Vector2i.ZERO, shown.get_size()), at)
	elif popup != null:
		printerr("search_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	var found: Dictionary = _search.selected_match()
	print("SHOT %s | count %s | selected %s:%s" % [path, _search.field().count_text(),
			found.get("path", "-"), found.get("number", "-")])
