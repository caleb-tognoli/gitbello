extends Node
## Typing in Search's preview, in numbered shots, dark then light: a line
## typed in src/session.rs with the new match listed (3x crops of the
## preview's bar and the file's results row with their dots), a match in
## another file asking Save / Discard / Cancel (2x crop), the saved file (no
## dot), notes.md's only match typed away (listed with 0), a new search
## keeping the edited file listed at the end and previewed, the
## changed-on-disk strip (2x crop), the replace row with the replacements as
## ghost text, the caret at a match's end shown after its replacement, and
## the replacement following the typing (2x crops of the preview), and a
## commit's search, read-only. Each shot prints the count, the preview's
## file with editable and dirty, the dots, the file rows with their counts,
## and the caret.
## Pass --repo=<repository built by tests/visual/search_editing_prep.sh>
## --out=<directory>, with GITBELLO_CONFIG set to a scratch file (it saves
## Search's options and last query). It saves src/session.rs and writes it
## on disk, then puts every file back after each theme: throwaway repos only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILES: Array[String] = ["src/session.rs", "src/login.rs", "notes.md"]

var _out: String = ""
var _repo: String = ""
var _step: int = 1
var _main: Main = null
var _worktree: WorktreeView = null
var _search: SearchView = null
var _list: SearchResultsList = null
var _preview: SearchPreview = null
var _session: RepoSession = null
var _unsaved: UnsavedEdits = null


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			_repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if _repo.is_empty() or _out.is_empty():
		printerr("search_editing_screenshots: pass --repo=<search_editing_prep.sh repository> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	# Dialogs drawn inside the off-screen window, not as windows of their own.
	get_viewport().gui_embed_subwindows = true
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	var page: RepoTab = _main.open_repo(_repo)
	_session = page.session
	if not await _wait(func() -> bool: return _session.is_ready()):
		return
	_worktree = page.active_view()
	_search = _worktree.search()
	_list = _search.results()
	_preview = _search.preview()
	_unsaved = _worktree.changes().unsaved()
	var originals: Dictionary = {}
	for path: String in FILES:
		originals[path] = FileAccess.get_file_as_string(_repo.path_join(path))
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		if not await _walk(theme):
			return
		_session.discard_draft()
		for path: String in FILES:
			_write(path, String(originals[path]))
		Actions.run_action(&"repo.refresh")
		if not await _wait(func() -> bool: return not _unsaved.is_dirty()):
			return
	while _main.tab_count() > 0:
		_session.discard_draft()
		_main.close_tab(0)
	get_tree().quit(0)


func _walk(theme: String) -> bool:
	Actions.run_action(&"search.open")
	if not await _query("token"):
		return false
	# A line typed in session.rs: its new match is listed, the dots show.
	if not await _edit("src/session.rs", -1, Vector2i(2, 31)):
		return false
	_type(" Holds its token.")
	if not await _wait(func() -> bool: return int(_search.info().get("matches", 0)) == 8 and _search.unsaved_dot_shown()):
		return false
	await _shot("typed-match-listed", theme, "src/session.rs")
	# A match in another file asks first; Cancel stays.
	_list.line_selected.emit(_line_of("src/login.rs"))
	if not await _wait(func() -> bool: return _unsaved.open_dialog() != null):
		return false
	await _shot_question("another-file-asks", theme)
	_unsaved.answer("cancel")
	if not await _wait(func() -> bool: return _preview_path() == "src/session.rs"):
		return false
	# Ctrl+S: saved, no dot.
	_preview.grab_focus()
	_press("Ctrl+S")
	if not await _wait(func() -> bool: return not _unsaved.is_dirty() and not _search.unsaved_dot_shown()):
		return false
	await _shot("saved-no-dot", theme, "src/session.rs")
	# notes.md's only match typed away: listed with 0.
	if not await _edit("notes.md", -1, Vector2i(2, 16)):
		return false
	_backspace(6)
	if not await _wait(func() -> bool: return _count_of("notes.md") == 0 and _search.unsaved_dot_shown()):
		return false
	await _shot("last-match-typed-away", theme, "notes.md")
	# A new search keeps the edited file, listed at the end, previewed.
	if not await _query("session"):
		return false
	if not await _wait(func() -> bool: return _row_of("notes.md", "file") >= 0 and _preview_path() == "notes.md"):
		return false
	await _shot("new-search-keeps-the-edited-file", theme, "notes.md")
	_session.discard_draft()
	if not await _wait(func() -> bool: return not _unsaved.is_dirty()):
		return false
	# Changed on disk under the edits: the strip.
	if not await _query("token"):
		return false
	if not await _edit("src/session.rs", 6, Vector2i(5, 22)):
		return false
	_type(" // kept")
	if not await _wait(func() -> bool: return _unsaved.is_dirty()):
		return false
	var disk: String = FileAccess.get_file_as_string(_repo.path_join("src/session.rs"))
	_write("src/session.rs", disk.replace("from_secs(7200)", "from_secs(5400)"))
	if not await _wait(func() -> bool: return _search.disk_bar_shown()):
		return false
	await _shot("changed-on-disk-strip", theme, "src/session.rs", true)
	_session.discard_draft()
	if not await _wait(func() -> bool: return not _unsaved.is_dirty()):
		return false
	# The replace row: the replacements as ghost text, the caret stepped over one.
	Actions.run_action(&"search.replace")
	_search.replace_field().set_text("session_key")
	if not await _wait(func() -> bool: return _search.is_replacing()):
		return false
	if not await _edit("src/session.rs", 6, Vector2i(5, 13)):
		return false
	await _shot("ghost-replacements-caret-after-the-replacement", theme, "src/session.rs", false, true)
	_preview.editor.place(Vector2i(5, 8))
	_type("my_")
	if not await _wait(func() -> bool: return _unsaved.is_dirty()):
		return false
	await _shot("ghost-replacements-follow-the-typing", theme, "src/session.rs", false, true)
	_session.discard_draft()
	if not await _wait(func() -> bool: return not _unsaved.is_dirty()):
		return false
	_search.replace_field().cancelled.emit()
	# A commit's search: the preview stays read-only.
	var head: String = String(_session.status().get("oid", ""))
	_worktree.open_search("token", {"oid": head, "subject": "Keep sessions for two hours"})
	if not await _settled():
		return false
	_preview.grab_focus()
	await _shot("commit-preview-read-only", theme, "")
	_search.filter_chips().set_filters(PackedStringArray())
	_search.set_scope({})
	if not await _settled():
		return false
	return true


## Selects `path`'s match on line `number` (1-based; -1: its first), waits for its preview
## and takes the draft with the caret at `at`.
func _edit(path: String, number: int, at: Vector2i) -> bool:
	_list.line_selected.emit(_line_of(path, number))
	if not await _wait(func() -> bool:
		var shown: Dictionary = _session.repo_search_preview_info()
		return _preview_path() == path and String(shown.get("state", "")) == "text"):
		return false
	if not _session.draft_begin("search"):
		printerr("search_editing_screenshots: %s takes no draft" % path)
		return false
	if not await _wait(func() -> bool: return bool(_session.draft_status().get("ready", false))):
		return false
	_preview.grab_focus()
	_preview.editor.place(at)
	return true


## The line index of `path`'s match (on line `number`, else its first).
func _line_of(path: String, number: int = -1) -> int:
	for row: int in _list.row_count():
		var data: Dictionary = _list.row_data(row)
		if String(data.get("path", "")) == path and String(data.get("kind", "")) == "line" \
				and (number < 0 or int(data.get("number", 0)) == number):
			return int(data.get("line", -1))
	printerr("search_editing_screenshots: no match of %s at %d" % [path, number])
	return -1


func _row_of(path: String, kind: String) -> int:
	for row: int in _list.row_count():
		var data: Dictionary = _list.row_data(row)
		if String(data.get("path", "")) == path and String(data.get("kind", "")) == kind:
			return row
	return -1


func _count_of(path: String) -> int:
	var row: int = _row_of(path, "file")
	return int(_list.row_data(row).get("matches", -1)) if row >= 0 else -1


func _preview_path() -> String:
	return String(_session.repo_search_preview_info().get("path", ""))


func _query(text: String) -> bool:
	_search.field().set_text(text)
	return await _settled()


func _settled() -> bool:
	_search.run_now()
	if not await _wait(func() -> bool: return String(_search.info().get("state", "")) in ["done", "error"]):
		return false
	return await _wait(func() -> bool:
		return String(_session.repo_search_preview_info().get("state", "")) not in ["", "loading"])


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _press(shortcut: String) -> void:
	var event: InputEventKey = Shortcuts.parse(shortcut)
	event.physical_keycode = event.keycode
	get_viewport().push_input(event)
	var release: InputEventKey = event.duplicate() as InputEventKey
	release.pressed = false
	get_viewport().push_input(release)


func _backspace(times: int) -> void:
	for i: int in times:
		_press("Backspace")


func _type(text: String) -> void:
	for ch: String in text:
		var event: InputEventKey = InputEventKey.new()
		event.pressed = true
		event.unicode = ch.unicode_at(0)
		event.keycode = OS.find_keycode_from_string(ch.to_upper()) if ch != " " else KEY_SPACE
		get_viewport().push_input(event)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() > deadline:
			printerr("search_editing_screenshots: timed out at step %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _next_stem(file_name: String, theme: String) -> String:
	var stem: String = "%02d-%s-%s" % [_step, file_name, theme]
	_step += 1
	return stem


func _save_crop(image: Image, area: Rect2, zoom: int, path: String) -> void:
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.size.x <= 0 or rect.size.y <= 0:
		return
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * zoom, crop.get_height() * zoom, Image.INTERPOLATE_NEAREST)
	crop.save_png(path)


## The window, with 3x crops of the preview's bar and `path`'s results row
## (the dots); `strip` adds a 2x crop of the preview's top, `caret` a 2x crop
## of the preview around the caret's line.
func _shot(file_name: String, theme: String, path: String, strip: bool = false, caret: bool = false) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var bar: Rect2 = _search.preview_bar().get_global_rect()
	if not path.is_empty():
		_save_crop(image, Rect2(bar.position, Vector2(minf(bar.size.x, 420.0), bar.size.y)), 3,
				_out.path_join(stem + "-bar.png"))
		var row: int = _row_of(path, "file")
		if row >= 0:
			var list_rect: Rect2 = _list.get_global_rect()
			var top: float = list_rect.position.y + _list.row_top(row) - _list.scroll_offset()
			_save_crop(image, Rect2(list_rect.position.x, top, list_rect.size.x, _list.row_height()), 3,
					_out.path_join(stem + "-row.png"))
	var preview_rect: Rect2 = _preview.get_global_rect()
	if strip:
		_save_crop(image, Rect2(bar.position, Vector2(bar.size.x, bar.size.y + 60.0)), 2,
				_out.path_join(stem + "-strip.png"))
	if caret and _preview.editor.is_active():
		var line: int = _preview.editor.caret().x
		var row_y: float = preview_rect.position.y + _preview.editor.row_of(line) * _preview.row_height() - _preview.scroll_offset()
		_save_crop(image, Rect2(preview_rect.position.x, row_y - _preview.row_height() * 2.0,
				minf(preview_rect.size.x, 560.0), _preview.row_height() * 5.0), 2, _out.path_join(stem + "-caret.png"))
	var info: Dictionary = _session.repo_search_preview_info()
	print("SHOT %s | count %s | preview %s editable=%s dirty=%s | bar dot %s | strip %s | caret %s" % [
			_out.path_join(stem + ".png"), _search.field().count_text(), info.get("path", "-"),
			info.get("editable", false), info.get("dirty", false), _search.unsaved_dot_shown(),
			_search.disk_bar_shown(), str(_preview.editor.caret()) if _preview.editor.is_active() else "-"])
	var rows: PackedStringArray = PackedStringArray()
	for row: int in mini(_list.row_count(), 40):
		var data: Dictionary = _list.row_data(row)
		if String(data.get("kind", "")) == "file":
			rows.append("%s %s%s" % [data.get("path", ""), data.get("matches", ""), " •" if bool(data.get("dirty", false)) else ""])
	print("  FILES " + " | ".join(rows))
	if _search.is_replacing() and _preview.editor.is_active():
		var line: int = _preview.editor.caret().x
		print("  LINE %d %s inserted %s" % [line + 1, _session.draft_line_text(line),
				Array(_preview.row_data(_preview.editor.row_of(line)).get("inserted", PackedInt32Array()))])


## The open question over the window, with a 2x crop of it.
func _shot_question(file_name: String, theme: String) -> void:
	var dialog: FormDialog = _unsaved.open_dialog()
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = _next_stem(file_name, theme)
	image.save_png(_out.path_join(stem + ".png"))
	var area: Rect2 = Rect2(Vector2(dialog.position), Vector2(dialog.size)).grow(8).grow_side(SIDE_TOP, 32)
	_save_crop(image, area, 2, _out.path_join(stem + "-dialog.png"))
	print("SHOT %s · %s · %s · [%s]" % [_out.path_join(stem + ".png"), dialog.title, dialog.question_text(),
			", ".join(dialog.button_texts())])
