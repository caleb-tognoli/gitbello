extends Node
## Find in file and the match strip in Search's preview, in numbered shots,
## dark then light, each with a 2x crop of the preview's top (the find bar)
## and a 3x crop of its right edge (the strip): a search's matches on the
## strip, a click on the strip (the selected match stays), Ctrl+F with the
## caret in a word (Find's matches tinted, the selected match's line quiet),
## F3, another result with the bar open (none current, "–/N") and F3 there,
## a file listed by its name with no match to mark (no strip), a line typed
## with the bar open, the replace row with Find over its strikes, the search's
## tints back once the bar closes, a commit's preview and the minimum window
## width. Each shot prints the search's count and selected match, Find's text
## and count, whether the strip shows, its marks and where its current one is.
## Builds its repository in `<work>` (throwaway); it types there and saves
## nothing to the files, but saves Search's options and last search: launch
## with `GITBELLO_CONFIG` set to a scratch file.
##
##   --work=<empty dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const LONG_FILE: String = "src/session.gd"
const OTHER_FILE: String = "src/network.gd"
const NAMED_FILE: String = "src/timeout_names.gd"

var _out: String = ""
var _step: int = 0
var _search: SearchView = null
var _list: SearchResultsList = null
var _preview: SearchPreview = null
var _session: RepoSession = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("search_find_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("find")
	_build_repo(repo)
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
	_list = _search.results()
	_preview = _search.preview()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		if not await _walk(worktree, theme):
			return
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


func _walk(worktree: WorktreeView, theme: String) -> bool:
	var find: DiffFind = _preview.find
	get_window().size = Vector2i(1400, 860)
	Actions.run_action(&"search.open")
	_search.field().set_text("timeout")
	if not await _settled() or not await _select(LONG_FILE):
		return false
	await _shot("strip-search-matches", theme)

	# A click low on the strip: the text scrolls, the selected match stays.
	var strip: MarkStrip = _preview.match_strip()
	_click(strip.get_global_rect().position + Vector2(strip.size.x / 2.0, strip.size.y * 0.8))
	await _shot("strip-clicked", theme)
	_list.line_selected.emit(int(_search.info().get("selected", 0)))
	_preview.go_to_line(_line_shown() - 1)

	# The caret in "retry", then Ctrl+F.
	var row: int = _row_with("retry")
	var column: int = _preview.line_text(row).find("retry") + 2
	_preview.grab_focus()
	_preview.set_text_selection(Vector2i(row, column), Vector2i(row, column), true)
	_press("Ctrl+F")
	if not await _wait(func() -> bool: return find.is_open() and find.match_count() > 0):
		return false
	await _shot("find-word-at-caret", theme)
	_press("F3")
	_press("F3")
	await _shot("find-stepped", theme)

	# Another result with the bar open.
	if not await _select(OTHER_FILE) or not await _wait(func() -> bool: return find.match_count() > 0):
		return false
	await _shot("find-another-result", theme)
	_press("F3")
	await _shot("find-another-result-f3", theme)
	find.close()

	# Listed by its name, nothing to mark.
	for index: int in _list.row_count():
		var data: Dictionary = _list.row_data(index)
		if String(data.get("path", "")) == NAMED_FILE:
			_session.repo_search_select_name(int(data.get("file", 0)))
			break
	if not await _wait(func() -> bool: return _shown_path() == NAMED_FILE):
		return false
	await _shot("name-only-no-strip", theme)

	# Typing with the bar open: counted, on the strip.
	if not await _select(OTHER_FILE):
		return false
	_preview.grab_focus()
	_press("Ctrl+F")
	find.field().set_text("retry")
	if not await _wait(func() -> bool: return find.match_count() > 0):
		return false
	var count: int = find.match_count()
	if not _session.draft_begin("search") \
			or not await _wait(func() -> bool: return bool(_session.draft_status().get("ready", false))):
		return false
	_preview.grab_focus()
	_preview.editor.place(Vector2i(1, 0))
	_type("# retry ")
	if not await _wait(func() -> bool: return find.match_count() == count + 1):
		return false
	await _shot("find-follows-typing", theme)
	_session.discard_drafts(PackedStringArray([OTHER_FILE]))
	find.close()

	# The replace row's strikes with Find over them.
	if not await _select(LONG_FILE):
		return false
	Actions.run_action(&"search.replace")
	_search.replace_field().set_text("deadline")
	if not await _wait(func() -> bool: return _search.is_replacing()):
		return false
	_preview.go_to_line(_line_shown() - 1)
	_preview.grab_focus()
	_press("Ctrl+F")
	find.field().set_text("seconds")
	if not await _wait(func() -> bool: return find.match_count() > 0):
		return false
	await _shot("find-over-replace-row", theme)
	find.close()
	_search.replace_field().cancelled.emit()
	await _shot("closed-search-tints-back", theme)

	# A commit's preview.
	worktree.open_search("timeout", {"oid": String(_session.status().get("oid", "")), "subject": "Add sessions"})
	if not await _settled() or not await _select(LONG_FILE):
		return false
	_preview.grab_focus()
	_press("Ctrl+F")
	find.field().set_text("retry")
	if not await _wait(func() -> bool: return find.match_count() > 0):
		return false
	await _shot("find-in-a-commit", theme)
	get_window().size = get_window().min_size
	await _shot("find-minimum-width", theme)
	find.close()
	_search.filter_chips().set_filters(PackedStringArray())
	_search.set_scope({})
	return await _settled()


## Selects `path`'s first match and waits for its preview.
func _select(path: String) -> bool:
	for row: int in _list.row_count():
		var data: Dictionary = _list.row_data(row)
		if String(data.get("path", "")) == path and String(data.get("kind", "")) == "line":
			_list.line_selected.emit(int(data.get("line", -1)))
			break
	return await _wait(func() -> bool: return _shown_path() == path)


func _shown_path() -> String:
	var shown: Dictionary = _session.repo_search_preview_info()
	return String(shown.get("path", "")) if String(shown.get("state", "")) == "text" and _preview.visible else ""


func _line_shown() -> int:
	return maxi(1, int(_session.repo_search_preview_info().get("line", 1)))


func _row_with(text: String) -> int:
	for row: int in range(_preview.first_visible_row(), _preview.row_count()):
		if _preview.line_text(row).contains(text):
			return row
	return 0


func _settled() -> bool:
	_search.run_now()
	if not await _wait(func() -> bool: return String(_search.info().get("state", "")) in ["done", "error"]):
		return false
	return await _wait(func() -> bool:
		return String(_session.repo_search_preview_info().get("state", "")) not in ["", "loading"])


func _press(shortcut: String) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	event.physical_keycode = event.keycode
	event.pressed = true
	get_viewport().push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	get_viewport().push_input(release)


func _type(text: String) -> void:
	for ch: String in text:
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.unicode = ch.unicode_at(0)
		event.keycode = OS.find_keycode_from_string(ch.to_upper()) if ch != " " else KEY_SPACE
		get_viewport().push_input(event)


func _click(at: Vector2) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.global_position = at
		get_viewport().push_input(event)


func _shot(shot_name: String, theme: String) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	_step += 1
	var stem: String = "%02d-%s-%s" % [_step, theme, shot_name]
	image.save_png(_out.path_join(stem + ".png"))
	var area: Rect2 = _preview.get_global_rect()
	_crop(image, Rect2(area.position, Vector2(area.size.x, minf(area.size.y, 260.0))), 2, stem + "-top.png")
	_crop(image, Rect2(area.end.x - 60.0, area.position.y, 60.0, area.size.y), 3, stem + "-strip.png")
	var info: Dictionary = _search.info()
	var find: DiffFind = _preview.find
	var strip: MarkStrip = _preview.match_strip()
	print("SHOT %s | search '%s' %s selected %s | preview %s:%d first row %d | find %s | strip %s" % [
			stem, _search.field().text(), _search.field().count_text(), info.get("selected", -1), _shown_path(),
			_line_shown(), _preview.first_visible_row(),
			"'%s' %s" % [find.field().text(), find.count_text()] if find.is_open() else "closed",
			"%d marks, current %.3f" % [strip.overview().count(1), strip.current] if strip.visible else "hidden"])


func _crop(image: Image, area: Rect2, zoom: int, file_name: String) -> void:
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(rect.size.x * zoom, rect.size.y * zoom, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(file_name))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() > deadline:
			printerr("search_find_screenshots: timed out after shot %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## A long file with "timeout" and "retry" on lines spread through it, a
## shorter one with both, and one whose name alone has "timeout".
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	var lines: PackedStringArray = ["extends Node", ""]
	for part: int in 40:
		lines.append("func step_%d(delta: float) -> void:" % part)
		if part % 6 == 1:
			lines.append("\tvar timeout: float = %d.0 # seconds" % (part + 5))
			lines.append("\tretry(timeout, delta)")
		elif part % 5 == 0:
			lines.append("\tretry(%d.0, delta)" % part)
		else:
			lines.append("\tadvance(%d, delta)" % part)
		lines.append_array(["", ""])
	_write(repo.path_join(LONG_FILE), "\n".join(lines))
	_write(repo.path_join(OTHER_FILE), "extends Node\n\n\nfunc connect_to(host: String) -> void:\n"
			+ "\tretry(host, 3)\n\n\nfunc wait(timeout: float) -> void:\n\tretry(\"wait\", timeout)\n\n\n"
			+ "func close() -> void:\n\tretry(\"close\", 1)\n")
	_write(repo.path_join(NAMED_FILE), "extends Node\n\n\nfunc label() -> String:\n\treturn \"Waiting\"\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com", "-c", "commit.gpgsign=false",
			"commit", "-q", "-m", "Add sessions"])


func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)
