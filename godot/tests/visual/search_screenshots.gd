extends Node
## Search in numbered shots, dark then light: the empty tab after
## Ctrl+Shift+F, a search's results with the selected match's file (the file
## rows' status icons: modified, renamed in its folder, untracked notes), the
## results narrow, files matching by name (`session`'s name on top of its
## lines, `user` found in lines only, `lgn` matching login.rs by name only with its file previewed from
## the top, Whole word `auth` taking a folder, each with a 2x crop of the
## list), the options popover with File names, Include ignored finding the
## build log, path chips (a folder's files and a bare name's listed without
## text, then a folder searched and a file left out, with 2x
## crops of the field and chips), the completion list after `src`, the chips'
## + menu, Settings → Interface
## with Search context lines at 2 and the results with them (with a 2x crop
## of the list), a folded file, F3 into another
## file, a long minified line, a match's menu, its Leave out submenu and the
## results with that file left out (then back), Copy results' toast, a regex,
## a failed regex, no match with an option on, the 10,000-match cap,
## Replace (Ctrl+H): the row open with the matches struck and their
## replacements (2x crops of the list and of the preview), a hovered line's
## and a hovered file's Replace button (2x crops), Replace in file's toast
## (then undone), a regex replacement with `$1`, the capped search and Replace
## all's toast with the rest listed (then undone); History's commit menu with
## Search in this commit… and that commit's search with its version's button
## and chip and the greyed replace row, then with a path chip (2x crops of the
## field and chips and of the preview's bar with the commit); then the results, the
## match menu with Leave out, a
## name-only match (2x crop), Context lines, the options, the path chips, the
## cap, the replace shots (but the regex and the cap) and the commit's search
## (with its crops) in the light theme. Chip shots print the chips. Each shot prints what the field
## counts and the selected match, and the file rows with their status codes;
## with the replace row open, its text and the first lines with their struck
## and inserted columns.
## Pass --repo=<repository built by tests/visual/search_prep.sh>
## --out=<directory> and set GITBELLO_CONFIG to a scratch config before
## launching windowed (it replaces in the repository's files and undoes each
## replace; it saves Search's options, the context lines setting and the last
## query, and copies nothing to the clipboard).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 1
var _search: SearchView = null
var _session: RepoSession = null
var _main: Main = null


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
	_main = main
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
	# The results narrow: the folders give way before the names.
	var split: HSplitContainer = _search.files_split()
	var wide: int = split.split_offset
	split.split_offset = wide - 200
	await _shot("results-narrow")
	split.split_offset = wide
	await _name_shots("", list)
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
	if not await _path_chip_shots(""):
		return
	_search.field().focus_text()
	_search.field().set_text("token src")
	await _wait(func() -> bool: return _search.filter_completion().visible)
	print("  COMPLETION %s" % _search.filter_completion().tokens())
	await _shot("path-completion")
	_search.filter_completion().hide()
	var add: Control = _search.filter_chips().add_button()
	add.pressed.emit()
	await _shot("chips-kinds-menu", _search.filter_menu(), add.get_global_rect().position + Vector2(0.0, add.size.y))
	_search.filter_menu().hide()
	_search.filter_chips().set_filters(PackedStringArray())
	if not await _query("token"):
		return
	await _context_shots("", list)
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
	await _apps(_search.target_path())
	var menu_at: Vector2 = Vector2(160.0, list.row_top(menu_row) - list.scroll_offset() + 10.0)
	list.context_menu_requested.emit(menu_row, menu_at)
	await _shot("menu", _search.menu(), list.get_global_rect().position + menu_at)
	await _shot("menu-leave-out", _search.menu(), list.get_global_rect().position + menu_at, tr("Leave out"))
	_search.menu().hide()
	var chips_before: PackedStringArray = _search.filters()
	_search.leave_out(_search.target_path())
	await _settled()
	await _shot("left-out")
	_print_chips()
	_search.filter_chips().set_filters(chips_before)
	await _settled()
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
	await _replace_shots("", list)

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
	print("  REPLACE greyed: %s" % Actions.disabled_reason(&"search.replace"))
	if not await _commit_chip_shots(""):
		return

	Actions.run_action(&"view.theme_light")
	_search.set_scope({})
	if not await _query("token"):
		return
	await _shot("results-light")
	var light_row: int = list.cursor
	var light_at: Vector2 = Vector2(160.0, list.row_top(light_row) - list.scroll_offset() + 10.0)
	list.context_menu_requested.emit(light_row, light_at)
	await _shot("menu-leave-out-light", _search.menu(), list.get_global_rect().position + light_at, tr("Leave out"))
	_search.menu().hide()
	if not await _query("user"):
		return
	await _shot("whole-words-light")
	await _crop("whole-words-crop-light", Rect2(list.get_global_rect().position,
			Vector2(list.size.x, minf(list.size.y, 200.0))), 2)
	if not await _query("lgn"):
		return
	await _shot("name-only-light")
	await _crop("name-only-crop-light", Rect2(list.get_global_rect().position,
			Vector2(list.size.x, minf(list.size.y, 160.0))), 2)
	if not await _query("token"):
		return
	await _context_shots("-light", list)
	_search.field().open_options()
	await _shot("options-light", _search.field().options_popover())
	_search.field().options_popover().hide()
	if not await _path_chip_shots("-light"):
		return
	_search.filter_chips().set_filters(PackedStringArray())
	if not await _query("item"):
		return
	await _shot("capped-light")
	await _replace_shots("-light", list)
	page.show_view(WorktreeView.View.HISTORY)
	await get_tree().process_frame
	if not Actions.run_action(&"commit.search"):
		printerr("search_screenshots: Search in this commit did not run")
	if not await _query("seen"):
		return
	await _shot("commit-search-light")
	if not await _commit_chip_shots("-light"):
		return
	Actions.run_action(&"view.theme_dark")
	Actions.run_action(&"search.close")
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


## Searches `text` and waits for the results and the preview.
func _query(text: String) -> bool:
	_search.field().set_text(text)
	return await _settled()


## Chips without text (a folder's files, a bare name's), then a folder
## searched and a file left out as chips, pasted with the text, and 2x crops
## of the field with its chips.
func _path_chip_shots(suffix: String) -> bool:
	for listed: Array in [["path-chip-files", "path:src/"], ["path-chip-bare-name", "path:login.rs"]]:
		_search.field().set_text("")
		_search.filter_chips().set_filters(PackedStringArray([listed[1]]))
		if not await _settled():
			return false
		_print_chips()
		await _shot(String(listed[0]) + suffix)
	await _chips_crop("path-chip-files-crop" + suffix)
	_search.filter_chips().set_filters(PackedStringArray())
	_search.field().set_text("token path:src/ -path:src/auth/login.rs")
	if not await _settled():
		return false
	_print_chips()
	await _shot("path-chips" + suffix)
	await _chips_crop("path-chips-crop" + suffix)
	return true


## The commit's search with a path chip, and 2x crops of the field with its
## chip and of the preview's bar (the file, then the commit); the path chip
## goes again.
func _commit_chip_shots(suffix: String) -> bool:
	_search.add_filter("path:src/")
	if not await _settled():
		return false
	_print_chips()
	await _shot("commit-search-path-chip" + suffix)
	await _chips_crop("commit-search-chips-crop" + suffix)
	var bar: Control = _search.preview_bar()
	await _crop("commit-search-header-crop" + suffix, bar.get_global_rect(), 2)
	_search.filter_chips().set_filters(PackedStringArray())
	return await _settled()


## The field with the chips under it, at 2x.
func _chips_crop(file_name: String) -> void:
	var top: Rect2 = _search.field().get_global_rect()
	var chips: Rect2 = _search.filter_chips().get_global_rect()
	await _crop(file_name, Rect2(top.position - Vector2(4, 4),
			Vector2(maxf(top.size.x, chips.size.x) + 8, chips.end.y - top.position.y + 8)), 2)


func _print_chips() -> void:
	var shown: PackedStringArray = PackedStringArray()
	for chip: PanelContainer in _search.filter_chips().chips():
		shown.append(FilterChips.chip_text(chip))
	print("  CHIPS %s" % shown)


func _settled() -> bool:
	_search.run_now()
	if not await _wait(func() -> bool: return String(_search.info().get("state", "")) in ["done", "error"]):
		return false
	if int(_search.info().get("lines", 0)) > 0 or int(_search.info().get("names", 0)) > 0:
		return await _wait(func() -> bool:
			return String(_session.repo_search_preview_info().get("state", "")) not in ["", "loading"])
	return true


func _press(keycode: Key, target: Control) -> void:
	var key: InputEventKey = InputEventKey.new()
	key.keycode = keycode
	key.pressed = true
	target._gui_input(key)


## Waits for the apps of `path`'s type (Open in ▸) to be looked up.
func _apps(path: String) -> bool:
	Core.request_apps(path)
	return await _wait(func() -> bool: return bool(Core.apps(path).get("loaded", false)))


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
## With `beside`, that submenu of `popup` (an `ActionMenu`) is drawn to its
## right.
func _shot(file_name: String, popup: Window = null, anchor: Vector2 = Vector2(-1, -1), beside: String = "") -> void:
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
		var child: ActionMenu = (popup as ActionMenu).submenu(beside) if popup is ActionMenu and not beside.is_empty() else null
		if child != null:
			child.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
			for frame: int in 5:
				await get_tree().process_frame
			var sub_image: Image = child.get_texture().get_image()
			print("  %s: %s" % [beside, ", ".join(child.labels())])
			child.hide()
			sub_image.convert(image.get_format())
			var at_side: Vector2i = at + Vector2i(shown.get_width() - 4, 0)
			at_side.x = clampi(at_side.x, 0, maxi(0, image.get_width() - sub_image.get_width()))
			image.blit_rect(sub_image, Rect2i(Vector2i.ZERO, sub_image.get_size()), at_side)
		elif not beside.is_empty():
			printerr("search_screenshots: %s: no %s submenu" % [file_name, beside])
	elif popup != null:
		printerr("search_screenshots: %s: the popup did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	var found: Dictionary = _search.selected_match()
	var info: Dictionary = _search.info()
	print("SHOT %s | count %s | selected %s:%s | name %d of %d" % [path, _search.field().count_text(),
			found.get("path", "-"), found.get("number", "-"), int(info.get("selected_name", -1)), int(info.get("names", 0))])
	var rows: PackedStringArray = PackedStringArray()
	var list: SearchResultsList = _search.results()
	for row: int in mini(list.row_count(), 40):
		var data: Dictionary = list.row_data(row)
		if String(data.get("kind", "")) == "file":
			var moved_from: String = String(data.get("original_path", ""))
			var marks: PackedInt32Array = data.get("name_ranges", PackedInt32Array())
			rows.append("[%s] %s%s%s%s" % [data.get("code", ""), (moved_from + " -> ") if not moved_from.is_empty() else "",
					data.get("path", ""), (" *" + str(Array(marks))) if not marks.is_empty() else "",
					" (name only)" if bool(data.get("name_only", false)) else ""])
	if not rows.is_empty():
		print("  FILES " + " | ".join(rows))
	if _search.is_replacing():
		var lines: PackedStringArray = PackedStringArray()
		for row: int in mini(list.row_count(), 40):
			var data: Dictionary = list.row_data(row)
			if String(data.get("kind", "")) == "line" and lines.size() < 3:
				lines.append("%s:%s %s old%s new%s" % [data.get("path", ""), data.get("number", 0),
						String(data.get("text", "")).strip_edges().left(70), Array(data.get("ranges", [])),
						Array(data.get("new_ranges", []))])
		print("  REPLACE '%s' buttons %s | %s" % [_search.replacement(),
				"off" if _search.replace_buttons()[1].disabled else "on", " | ".join(lines)])


## Files matching by name: `session` (its name above its lines), `user` (in
## no name: the letters scattered in session.rs's path don't list it), `lgn`
## (login.rs by name only, previewed from the top), Whole word `auth` (a
## folder), each with a 2x crop of the list's top; then `token` again.
func _name_shots(suffix: String, list: SearchResultsList) -> void:
	for entry: Array in [["session", "names"], ["user", "whole-words"], ["lgn", "name-only"]]:
		if not await _query(String(entry[0])):
			return
		await _wait(func() -> bool: return String(_session.repo_search_preview_info().get("state", "")) == "text")
		await _shot(String(entry[1]) + suffix)
		await _crop(String(entry[1]) + "-crop" + suffix, Rect2(list.get_global_rect().position,
				Vector2(list.size.x, minf(list.size.y, 200.0))), 2)
	_search.field().set_option("whole_word", true)
	if not await _query("auth"):
		return
	await _shot("names-whole-word" + suffix)
	await _crop("names-whole-word-crop" + suffix, Rect2(list.get_global_rect().position,
			Vector2(list.size.x, minf(list.size.y, 200.0))), 2)
	_search.field().set_option("whole_word", false)
	await _query("token")


## Search context lines at 2 (Settings → Interface, shot the first time),
## the results with their muted context rows and gaps, a 2x crop of the
## list's top; back to 0.
func _context_shots(suffix: String, list: SearchResultsList) -> void:
	var settings: SettingsWindow = _main.settings_window()
	Actions.run_action(&"app.settings")
	settings.show_category("Interface")
	(settings.get_control(&"search_context") as SpinBox).value = 2
	if suffix.is_empty():
		await _shot("settings-context", settings)
	settings.hide()
	if not await _settled():
		return
	await _wait(func() -> bool: return int(_search.info().get("context_lines", 0)) > 0)
	await _shot("context" + suffix)
	await _crop("context-crop" + suffix, Rect2(list.get_global_rect().position,
			Vector2(list.size.x, minf(list.size.y, 320.0))), 2)
	var kinds: PackedStringArray = PackedStringArray()
	for row: int in mini(list.row_count(), 14):
		var data: Dictionary = list.row_data(row)
		kinds.append("%s%s:%s" % ["~" if bool(data.get("gap", false)) else "", data.get("kind", ""),
				data.get("number", data.get("path", ""))])
	print("  ROWS " + " ".join(kinds))
	(settings.get_control(&"search_context") as SpinBox).value = 0
	await _settled()


## `rect` of the window, scaled `scale` times, saved as the next shot.
func _crop(file_name: String, rect: Rect2, scale: int) -> void:
	await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var area: Rect2i = Rect2i(rect).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var cropped: Image = image.get_region(area)
	cropped.resize(area.size.x * scale, area.size.y * scale, Image.INTERPOLATE_NEAREST)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	cropped.save_png(path)
	print("SHOT %s" % path)


## Replace: the row open on `token` → `credential` (2x crops of the list and
## of the preview's selected line), a hovered line's and file's button (2x
## crops), Replace in file's toast, undone; in the dark theme also a regex
## replacement and Replace all on the capped search, undone.
func _replace_shots(suffix: String, list: SearchResultsList) -> void:
	_main.toasts().close_all()
	if not await _query("token"):
		return
	Actions.run_action(&"search.replace")
	_search.replace_field().set_text("credential")
	if not await _wait(func() -> bool: return _first_inserted(list)):
		return
	_search.preview().invalidate()
	await _shot("replace-row" + suffix)
	await _crop("replace-row-crop" + suffix, Rect2(_search.field().get_global_rect().position,
			Vector2(list.size.x, 300.0)), 2)
	# Around the selected match's line.
	var preview: Rect2 = _search.preview().get_global_rect()
	var line: int = maxi(1, int(_session.repo_search_preview_info().get("line", 1)))
	var top: float = (line - 1) * _search.preview().row_height() - _search.preview().scroll_offset()
	await _crop("replace-preview-crop" + suffix, Rect2(preview.position + Vector2(0.0, maxf(0.0, top - 50.0)),
			Vector2(minf(preview.size.x, 700.0), 120.0)), 2)
	var line_row: int = 1
	while line_row < list.row_count() and String(list.row_data(line_row).get("kind", "")) != "line":
		line_row += 1
	for entry: Array in [[line_row, "replace-hover-line"], [0, "replace-hover-file"]]:
		var row: int = int(entry[0])
		var motion: InputEventMouseMotion = InputEventMouseMotion.new()
		motion.position = list.replace_button_rect(row).get_center()
		list._gui_input(motion)
		await _shot(String(entry[1]) + suffix)
		await _crop(String(entry[1]) + "-crop" + suffix, Rect2(list.get_global_rect().position
				+ Vector2(0.0, maxf(0.0, list.row_top(row) - list.scroll_offset() - 40.0)), Vector2(list.size.x, 120.0)), 2)
	var leave: InputEventMouseMotion = InputEventMouseMotion.new()
	leave.position = Vector2(-10.0, -10.0)
	list._gui_input(leave)
	_search.replace_file(int(list.row_data(0).get("file", 0)), list.path_at(0))
	if await _wait(func() -> bool: return _toast_shown()):
		await _shot("replace-file-toast" + suffix)
	await _undo()
	if not suffix.is_empty():
		return
	_search.field().set_option("regex", true)
	_search.replace_field().set_text("pub $1: Box<str>")
	if not await _query("pub (\\w+): String"):
		return
	await _wait(func() -> bool: return _first_inserted(list))
	_search.preview().invalidate()
	await _shot("replace-regex")
	await _crop("replace-regex-crop", Rect2(_search.field().get_global_rect().position, Vector2(list.size.x, 200.0)), 2)
	_search.field().set_option("regex", false)
	_search.replace_field().set_text("entry")
	if not await _query("item"):
		return
	await _wait(func() -> bool: return _first_inserted(list))
	await _shot("replace-capped")
	_main.toasts().close_all()
	Actions.run_action(&"search.replace_all")
	if await _wait(func() -> bool: return _toast_shown()):
		Actions.run_action(&"repo.refresh")
		await _wait(func() -> bool:
			return String(_search.info().get("state", "")) == "done" and not bool(_search.info().get("capped", true)))
		# The preview reads the file again: its second line replaced.
		await _wait(func() -> bool:
			_search.preview().invalidate()
			return String(_search.preview().row_data(1).get("text", "")).begins_with("entry"))
		await _shot("replace-all-capped-toast")
	await _undo()
	_search.replace_field().set_text("credential")


func _first_inserted(list: SearchResultsList) -> bool:
	for row: int in mini(list.row_count(), 20):
		if not (list.row_data(row).get("new_ranges", PackedInt32Array()) as PackedInt32Array).is_empty():
			return true
	return false


func _toast_shown() -> bool:
	return Array(_main.toasts().toast_texts()).any(func(text: String) -> bool: return text.begins_with("Replaced"))


## Takes the newest replace back and waits for the search to list the
## files as they were.
func _undo() -> void:
	_search.undo_replace()
	await _wait(func() -> bool: return _session.newest_undo() != "search_replace")
	_main.toasts().close_all()
	Actions.run_action(&"repo.refresh")
	await _settled()
