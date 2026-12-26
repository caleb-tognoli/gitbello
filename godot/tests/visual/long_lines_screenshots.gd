extends Node
## Lines of 9,000 columns and more in numbered shots, dark then light, each
## with a 2x crop around the long line: its start in Changes, its end (the
## changed word tinted), typing at the end, Find in file there, side by side,
## a card of All files, Line history's panel, the resolver, the Files view, a
## History commit, the blame and Search's preview at its match. Each shot
## prints the line's width, the columns its row holds and the text at its
## end. Pass --work=<empty dir> --out=<directory> [--ends-only: the first two
## shots, for a build that cuts long lines] and set GITBELLO_CONFIG to a
## scratch config before launching windowed. It builds a repository in
## <work> and types there (nothing is saved); it saves the text mode, All
## files mode and the last search.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const FILE: String = "words.js"
const LINE: int = 2

var _out: String = ""
var _repo: String = ""
var _step: int = 1
var _view: WorktreeView = null
var _session: RepoSession = null
var _failed: bool = false


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	var ends_only: bool = false
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg == "--ends-only":
			ends_only = true
	if work.is_empty() or _out.is_empty():
		printerr("long_lines_screenshots: pass --work=<empty dir> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	get_window().size = Vector2i(1400, 860)
	Core.set_diff_mode("text", "unified")
	_repo = work.path_join("shop")
	_build_repo()
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	_view = main.open_repo(_repo).active_view()
	_session = _view.session
	await _wait("the repository", func() -> bool: return _session.is_ready() and _session.change_count() == 2)
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _changes(theme, ends_only)
		if not ends_only:
			await _elsewhere(theme)
		if _failed:
			break
	get_tree().quit(1 if _failed else 0)


func _changes(theme: String, ends_only: bool) -> void:
	_view.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = _view.changes()
	var panel: DiffPanel = changes.diff_panel()
	var diff: DiffView = panel.view()
	await _wait("the change", func() -> bool: return changes.reveal_path(FILE))
	await _wait("the diff", func() -> bool: return diff.is_visible_in_tree() and _row(diff) >= 0 and not diff.side_by_side)
	diff.set_h_scroll(0.0)
	await _shot("changes-start-" + theme, diff)
	diff.set_h_scroll(1.0e9)
	await _shot("changes-end-" + theme, diff)
	if ends_only or _failed:
		return
	await _wait("the draft", func() -> bool:
		diff.grab_focus()
		diff.set_text_selection(Vector2i(_row(diff), 5), Vector2i(_row(diff), 5), false)
		diff.editor.pointer_selected()
		return diff.is_editing())
	_press(KEY_END)
	for c: String in " // typed":
		_press(KEY_NONE, c.unicode_at(0))
		await get_tree().process_frame
	await _wait("the typed text", func() -> bool: return _end(diff, 0).ends_with("typed"))
	await _shot("typed-at-end-" + theme, diff)
	_session.discard_draft()
	await _wait("the discard", func() -> bool: return _row(diff) >= 0 and not _end(diff, 0).ends_with("typed"))

	diff.set_h_scroll(0.0)
	diff.find.open()
	diff.find.field().set_text("zebra")
	await _wait("Find", func() -> bool: return diff.find.match_count() == 2)
	diff.find.step(true)
	await _shot("find-" + theme, diff)
	diff.find.close()

	panel.choose_mode("split")
	await _wait("side by side", func() -> bool: return diff.side_by_side and _row(diff) >= 0)
	diff.set_h_scroll(1.0e9)
	await _shot("side-by-side-" + theme, diff)
	panel.choose_mode("unified")
	await _wait("unified", func() -> bool: return not diff.side_by_side and _row(diff) >= 0)

	_view.open_line_history({"path": FILE, "lines_path": FILE, "old_side": false, "from": LINE + 1, "to": LINE + 1, "source": ""})
	await _wait("Line history", func() -> bool:
		var tab: LineHistoryTab = _view.line_history_tab()
		return tab != null and tab._code.is_visible_in_tree() and _row(tab._code) >= 0)
	if not _failed:
		var code: DiffView = _view.line_history_tab()._code
		code.set_h_scroll(1.0e9)
		await _shot("line-history-" + theme, code)
	_view.panel_of(WorktreeView.View.CHANGES).hide()

	Actions.run_action(&"changes.all_files")
	await _wait("All files", func() -> bool: return changes.shown_stream() != null and _card(changes.shown_stream()) != null)
	if not _failed:
		var card: DiffView = _card(changes.shown_stream())
		card.set_h_scroll(1.0e9)
		await _shot("all-files-" + theme, card)
	Actions.run_action(&"changes.all_files")

	await _wait("the conflict", func() -> bool: return changes.reveal_path("both.txt"))
	await _wait("the resolver", func() -> bool: return changes.has_conflict_blocks() and _row(diff) >= 0)
	diff.set_h_scroll(1.0e9)
	await _shot("resolver-" + theme, diff)


func _elsewhere(theme: String) -> void:
	if _failed:
		return
	_view.open_in_files(FILE)
	var files: DiffView = _view.files_view().panel().view()
	await _wait("Files", func() -> bool: return files.is_visible_in_tree() and _row(files) >= 0)
	files.set_h_scroll(1.0e9)
	await _shot("files-" + theme, files)

	_view.show_in_history(_git(["rev-parse", "main~1"]).strip_edges(), true, FILE)
	var commit: DiffView = _view.history().details().diff_panel().view()
	await _wait("History", func() -> bool: return commit.is_visible_in_tree() and _row(commit) >= 0 \
			and _end(commit, 0).ends_with("\"zebra\"];"))
	commit.set_h_scroll(1.0e9)
	await _shot("history-" + theme, commit)

	_view.open_file_history(FILE)
	var blame: DiffView = _view.file_view().blame_view()
	await _wait("the blame", func() -> bool: return blame.is_visible_in_tree() and _row(blame) >= 0 \
			and not String(blame.row_data(_row(blame)).get("commit", "")).is_empty())
	blame.set_h_scroll(1.0e9)
	await _shot("blame-" + theme, blame)

	_view.show_view(WorktreeView.View.SEARCH)
	var search: SearchView = _view.search()
	search.field().set_text("zebra")
	search.run_now()
	await _wait("Search", func() -> bool: return search.preview().is_visible_in_tree() and _row(search.preview()) >= 0)
	await _shot("search-" + theme, search.preview())


## The card of `stream` that shows the long line, or null.
func _card(stream: DiffStream) -> DiffView:
	for panel: Node in stream.find_children("*", "DiffView", true, false):
		var view: DiffView = panel as DiffView
		if view != null and view.is_visible_in_tree() and _row(view) >= 0 and view.block_count <= 0:
			return view
	return null


## The last row of `diff` with a line past 1,900 columns, or -1.
func _row(diff: DiffView) -> int:
	var found: int = -1
	for row: int in diff.row_count():
		if maxi(diff._line_length(row, 0), diff._line_length(row, 1)) > 1900:
			found = row
	return found


func _end(diff: DiffView, side: int) -> String:
	var text: String = diff.line_text(_row(diff)) if side == 0 else ""
	return text.right(24)


func _press(code: Key, unicode: int = 0) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventKey = InputEventKey.new()
		event.keycode = code
		event.unicode = unicode if pressed else 0
		event.pressed = pressed
		get_viewport().push_input(event)


func _wait(what: String, condition: Callable) -> void:
	if _failed:
		return
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not condition.call():
		if Time.get_ticks_msec() > deadline:
			printerr("long_lines_screenshots: timed out waiting for %s" % what)
			_failed = true
			return
		await get_tree().process_frame


func _shot(file_name: String, diff: DiffView) -> void:
	if _failed:
		return
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	var row: int = _row(diff)
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var view: Rect2 = diff.get_global_rect()
	var top: float = view.position.y + diff.row_top(row) - diff.scroll_offset()
	var area: Rect2 = Rect2(view.end.x - 560.0, top - diff.row_height() * 3.0, 560.0, diff.row_height() * 7.0)
	if file_name.contains("start"):
		area.position.x = view.position.x
	area = area.intersection(view)
	var part: Image = image.get_region(Rect2i(Rect2(area.position * scale, area.size * scale))
			.intersection(Rect2i(Vector2i.ZERO, image.get_size())))
	part.resize(part.get_width() * 2, part.get_height() * 2, Image.INTERPOLATE_NEAREST)
	part.save_png(_out.path_join(stem + "-crop.png"))
	var data: Dictionary = diff.line(row)
	print("SHOT %s | width %d | holds %d from column %d | ends '%s'" % [stem, diff._line_length(row, diff.edit_side()),
			String(data.get("text", "")).length(), int(data.get("at", 0)), _end(diff, 0)])


## main: "Start", "Add words" (the long line) and "Our colours", in a merge
## stopped on both.txt; words.js then changed at its long line's end.
func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_git(["config", "user.name", "Ada Park"])
	_git(["config", "user.email", "ada@example.com"])
	_git(["config", "core.autocrlf", "false"])
	_write("both.txt", "Colours\nred\nEnd\n")
	_git(["add", "-A"])
	_git(["commit", "-qm", "Start"])
	_write(FILE, _words("zebra"))
	_git(["add", "-A"])
	_git(["commit", "-qm", "Add words"])
	_git(["checkout", "-qb", "topic"])
	_write("both.txt", "Colours\n%slast of theirs\nEnd\n" % "green, blue, ".repeat(800))
	_git(["commit", "-qam", "Their colours"])
	_git(["checkout", "-q", "main"])
	_write("both.txt", "Colours\n%slast of ours\nEnd\n" % "amber, violet, ".repeat(700))
	_git(["commit", "-qam", "Our colours"])
	_git(["merge", "-q", "topic"])
	_write(FILE, _words("zebra-crossing"))


static func _words(last: String) -> String:
	var words: PackedStringArray = PackedStringArray()
	for n: int in 900:
		words.append("\"word%d\"" % n)
	return "// Every word the shop knows.\nexport const count = 901;\n\tconst words = [%s, \"%s\"];\nexport default words;\n" % [
		", ".join(words), last]


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(_repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(args: Array) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", _repo])
	all.append_array(PackedStringArray(args))
	OS.execute("git", all, output, true)
	return String(output[0]) if not output.is_empty() else ""
