extends SmokeTest
## Find, F7 and the strip across the files of History's All files mode
## (docs/DIFF_VIEW.md), on a commit built here in the fixtures folder:
## text files (one with a match in a collapsed gap), a collapsed card, a
## Markdown file shown as Preview, an image, a rename without edits, a file
## over 2 MB and a Folded files group with a match.
##
## The strip: a notch at each file's start (none closer than its gap),
## estimates for cards not loaded yet and gone once they load, Find marks
## (a collapsed card's on its header), a click scrolling there. F7 visits
## every file in order (change blocks within a file, a file without changed
## lines at its top, a preview's blocks), opening the collapsed card and the
## closed group, and wraps; Shift+F7 goes back. Find counts every file (the
## file over 2 MB in the count's tooltip), steps through every match in
## order into the collapsed card, the closed group and the gap, stops once
## on the preview card, and wraps both ways. Ctrl+F in a card opens the
## stream's bar. A step waiting for an unloaded card does nothing once
## another commit shows. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
## Matches of "needle" the count finds (big.txt's, over 2 MB, not counted).
const MATCHES: int = 9
const PLAIN: int = 12


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("stream_find_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("stream-find")
	_build_repo(repo)
	var head: String = _git(repo, ["rev-parse", "HEAD"])
	var base: String = _git(repo, ["rev-parse", "HEAD~1"])
	var markdown_mode: String = Core.diff_mode("markdown")
	var text_mode: String = Core.diff_mode("text")
	Core.set_diff_mode("markdown", "preview")
	Core.set_diff_mode("text", "unified")

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository loads")
	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	expect_eq(session.set_global_folded(groups), "", "the group saves")
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	if not Core.history_all_files():
		Actions.run_action(&"history.all_files")
	var stream: DiffStream = details.stream()
	var files: CommitFileList = details.file_list()
	details.show_commit(head)
	expect(await wait_until(func() -> bool: return stream.file_of_path("big.txt") >= 0), "the stream reads the commit")
	expect(await wait_until(func() -> bool: return _ready_path(stream, "a.txt")), "the top card loads")
	# big.txt's card, near the top, is its Load anyway message once read
	# (until then its line count's estimate fills most of the strip).
	expect(await wait_until(func() -> bool: return _ready_path(stream, "big.txt")), "big.txt's card is read")
	expect_eq(stream.file_of_path("z.lock"), -1, "the closed group's files are not in the scroll")
	session.set_stream_collapsed("commit", session.stream_generation("commit"), stream.file_of_path("c.txt"), true)
	expect(await wait_until(func() -> bool: return _collapsed(stream, "c.txt")), "c.txt's card collapses")

	await _check_strip(stream, session)
	await _check_f7(stream, files)
	# Back to the start: c.txt collapsed, the group closed, at the top.
	session.set_stream_collapsed("commit", session.stream_generation("commit"), stream.file_of_path("c.txt"), true)
	stream.group_toggle_requested.emit("Lockfiles", false)
	expect(await wait_until(func() -> bool: return _collapsed(stream, "c.txt") and stream.file_of_path("z.lock") < 0),
			"c.txt collapsed and the group closed again")
	stream.set_scroll_offset(0.0)
	await _check_find(stream, files)
	await _check_cancel(stream, files, details, base)

	Core.set_diff_mode("markdown", markdown_mode)
	Core.set_diff_mode("text", text_mode)
	Actions.run_action(&"history.all_files")
	expect(not Core.history_all_files(), "All files mode off again")
	expect_eq(session.set_global_folded([] as Array[Dictionary]), "", "the group goes")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _check_strip(stream: DiffStream, session: RepoSession) -> void:
	var strip: StreamStrip = stream.strip()
	expect(strip.visible, "the strip shows")
	expect(is_equal_approx(strip.size.x, strip.column_width()), "as wide as a diff's strip alone: %.0f" % strip.size.x)
	var marks: Dictionary = strip.marks()
	var notches: PackedFloat32Array = marks["notches"]
	expect(notches.size() >= 10, "a notch at the files' starts: %d" % notches.size())
	var gap: float = float(strip.get_theme_constant(&"file_mark_gap", &"DiffMinimap"))
	expect(gap >= 3.0, "a notch gap of at least 3 px: %.0f" % gap)
	for i: int in range(1, notches.size()):
		expect(notches[i] - notches[i - 1] >= gap, "notches at least %.0f px apart: %.1f" % [gap, notches[i] - notches[i - 1]])
	# The second entry's notch is at its top.
	expect(absf(notches[0] - strip.y_of(stream.entry_top(1))) < 0.5, "the first notch is the second entry's top")
	var estimates: Array = marks["estimates"]
	expect(not estimates.is_empty(), "cards not loaded yet show an estimate")
	var flags: PackedByteArray = marks["flags"]
	var a_index: int = stream.entry_of_file(stream.file_of_path("a.txt"))
	var a_from: int = int(strip.y_of(stream.entry_top(a_index)))
	var a_to: int = int(strip.y_of(stream.entry_top(a_index + 1)))
	expect(flags.slice(a_from, maxi(a_to, a_from + 1)).count(0) < maxi(1, a_to - a_from), "a.txt, loaded, has change marks")
	var last: String = "f%02d.txt" % (PLAIN - 1)
	var last_index: int = stream.entry_of_file(stream.file_of_path(last))
	var last_top: float = strip.y_of(stream.entry_top(last_index) + stream.header_height())
	expect(_has_estimate(estimates, last_top), "%s, far down and not loaded, has an estimate" % last)
	# Clicking the strip near its end scrolls there; the card loads and its
	# estimate gives way to its marks.
	_click(strip, strip.size.y - 2.0)
	expect(stream.scroll_offset() > stream.max_scroll_offset() * 0.8, "a click near the strip's end scrolls there")
	expect(await wait_until(func() -> bool: return _ready_path(stream, last)), "%s loads" % last)
	await get_tree().process_frame
	marks = strip.marks()
	last_top = strip.y_of(stream.entry_top(stream.entry_of_file(stream.file_of_path(last))) + stream.header_height())
	expect(not _has_estimate(marks["estimates"], last_top), "its estimate goes once loaded")
	stream.set_scroll_offset(0.0)
	# Collapsed cards: a Find mark on the header (the count runs).
	session.set_stream_find("commit", "needle", {})
	strip.finding = true
	var c_index: int = stream.entry_of_file(stream.file_of_path("c.txt"))
	expect(await wait_until(func() -> bool:
		var found: PackedByteArray = strip.marks()["found"]
		var y: int = int(strip.y_of(stream.entry_top(c_index)))
		return found.size() > y and found[y] == 1), "the collapsed c.txt has a Find mark on its header")
	session.set_stream_find("commit", "", {})
	strip.finding = false
	await get_tree().process_frame


## F7 from the top to the end and around, then back.
func _check_f7(stream: DiffStream, files: CommitFileList) -> void:
	stream.set_scroll_offset(0.0)
	await get_tree().process_frame
	# The caret in the first card: F7 goes on from each stop, not back to it.
	var first: DiffView = stream.shown_panels()[0].view()
	first.grab_focus()
	first.set_text_selection(Vector2i(0, 0), Vector2i(0, 0), false, 0)
	var visited: PackedStringArray = PackedStringArray()
	var stops: Array[Dictionary] = []
	for i: int in 40:
		var before: Dictionary = stream.last_change_stop().duplicate()
		Actions.run_action(&"diff.next_change")
		var moved: bool = await wait_until(func() -> bool:
			var now: Dictionary = stream.last_change_stop()
			return not now.is_empty() and now != before and _settled_stop(stream, now), 10_000)
		expect(moved, "F7 moves on (%d)" % i)
		if not moved:
			return
		var stop: Dictionary = stream.last_change_stop().duplicate()
		var path: String = _path(stream, int(stop["file"]))
		stops.append(stop)
		if visited.is_empty() or visited[visited.size() - 1] != path:
			visited.append(path)
		if visited.size() > 1 and path == visited[0]:
			break
	var order: PackedStringArray = _file_order(stream)
	expect_eq(visited.size(), order.size() + 1, "F7 visits every file once and wraps: %s" % ", ".join(visited))
	for i: int in order.size():
		expect_eq(visited[i] if i < visited.size() else "", order[i], "file %d in order" % i)
	expect(stream.file_of_path("z.lock") >= 0, "F7 opened the closed group")
	expect(files.path_at(files.cursor) != "" and _list_has(files, "z.lock"), "in the list too")
	expect(not _collapsed(stream, "c.txt"), "and the collapsed card")
	var a: Array[int] = _rows_of(stream, stops, "a.txt")
	expect(a.size() == 2 and a[0] < a[1], "a.txt's two change blocks: %s" % str(a))
	var guide: Array[Dictionary] = _stops_of(stream, stops, "guide.md")
	expect(guide.size() == 2 and int(guide[0]["block"]) == 0 and int(guide[1]["block"]) == 1,
			"the preview's two changed blocks: %s" % str(guide))
	for path: String in ["new_name.txt", "pic.png", "big.txt"]:
		var at: Array[int] = _rows_of(stream, stops, path)
		expect(at.size() == 1 and at[0] == -1, "%s is one stop at its top: %s" % [path, str(at)])
	# Shift+F7 back from the wrap: the last file.
	var before_back: Dictionary = stream.last_change_stop().duplicate()
	Actions.run_action(&"diff.previous_change")
	expect(await wait_until(func() -> bool: return stream.last_change_stop() != before_back), "Shift+F7 moves")
	expect_eq(_path(stream, int(stream.last_change_stop()["file"])), order[order.size() - 1], "back around to the last file")


func _check_find(stream: DiffStream, files: CommitFileList) -> void:
	await get_tree().process_frame
	var bar: StreamFind = stream.find_bar()
	# Ctrl+F in a card opens the stream's bar.
	var top: DiffPanel = stream.panel_of_file(stream.file_of_path("a.txt"))
	top.view().grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	expect(bar.is_open(), "Ctrl+F in a card opens the stream's Find bar")
	expect(bar.position.y >= stream.header_height(), "under the sticky header")
	# Left of the strip when it fits (the smoke window is narrow).
	var room: float = stream.size.x - stream.strip().size.x
	expect(bar.position.x + bar.size.x <= room + 0.5 or bar.get_combined_minimum_size().x > room - 16.0,
			"left of the strip: %s %s, stream %s" % [bar.position, bar.size, stream.size])
	bar.field().set_text("needle")
	expect(await wait_until(func() -> bool: return bar.count_text() == "1/%d" % MATCHES, 30_000),
			"the count covers every file: %s" % bar.count_text())
	expect_eq(_path(stream, bar.current_file()), "a.txt", "it lands on the first match")
	expect_eq(bar.count_tooltip(), tr("1 file over 2 MB not searched"), "the file over 2 MB in the count's tooltip")
	expect(_current_tinted(stream, bar), "the current match is tinted in its card")
	expect(not (stream.strip().marks()["found"] as PackedByteArray).is_empty(), "the strip shows the matches")
	expect(stream.strip().find_position >= 0.0, "and the current one")

	var a_rows: int = stream.panel_of_file(stream.file_of_path("a.txt")).view().row_count()
	var gap_rows: int = -1
	var seen: PackedStringArray = PackedStringArray()
	var ordinals: Array[int] = [1]
	for i: int in MATCHES + 2:
		var before: String = bar.count_text()
		Actions.run_action(&"diff.find_next")
		expect(await wait_until(func() -> bool: return bar.count_text() != before and not stream.has_pending(), 10_000),
				"F3 moves on from %s" % before)
		var ordinal: int = int(bar.count_text().get_slice("/", 0))
		ordinals.append(ordinal)
		var path: String = _path(stream, bar.current_file())
		seen.append(path)
		if not bar.at_preview():
			expect(_current_tinted(stream, bar), "the match in %s is tinted and on screen" % path)
		if path == "a.txt" and ordinal == 2:
			gap_rows = stream.panel_of_file(bar.current_file()).view().row_count()
		if ordinal == 1:
			break
	expect_eq(ordinals[ordinals.size() - 1], 1, "F3 wraps to the first: %s" % str(ordinals))
	for i: int in range(1, ordinals.size() - 1):
		expect(ordinals[i] > ordinals[i - 1], "the count goes up: %s" % str(ordinals))
	expect(seen.has("c.txt") and not _collapsed(stream, "c.txt"), "into the collapsed card, which stays open")
	expect(seen.has("z.lock") and stream.file_of_path("z.lock") >= 0 and _list_has(files, "z.lock"),
			"into the closed group, opened in the stream and the list")
	expect(seen.has("guide.md"), "onto the preview card")
	var guide_at: int = seen.find("guide.md")
	expect_eq(ordinals[guide_at + 2] - ordinals[guide_at + 1], 2, "the preview card is one stop for its two matches")
	expect(gap_rows > a_rows, "a.txt's match in a collapsed gap is a stop, its gap opened: %d > %d rows" % [gap_rows, a_rows])
	# Shift+F3 from the first wraps to the last.
	Actions.run_action(&"diff.find_previous")
	expect(await wait_until(func() -> bool: return bar.count_text() == "%d/%d" % [MATCHES, MATCHES]), "Shift+F3 wraps to the last: %s" % bar.count_text())
	Actions.run_action(&"diff.find_previous")
	expect(await wait_until(func() -> bool: return int(bar.count_text().get_slice("/", 0)) < MATCHES), "and goes back: %s" % bar.count_text())
	bar.close()
	expect(not bar.is_open(), "Escape closes it")
	expect((stream.strip().marks()["found"] as PackedByteArray).is_empty(), "the strip's matches go")
	# The word at a card's caret, but not where Find left it.
	stream.set_scroll_offset(0.0)
	expect(await wait_until(func() -> bool: return _ready_path(stream, "a.txt")), "a.txt's card is back")
	var view: DiffView = stream.panel_of_file(stream.file_of_path("a.txt")).view()
	var word_row: int = -1
	for row: int in view.row_count():
		if view.line_text(row).begins_with("needle"):
			continue
		if int(view.line(row).get("kind", 0)) == DiffView.KIND_CONTEXT and not view.line_text(row).is_empty():
			word_row = row
			break
	view.grab_focus()
	view.set_text_selection(Vector2i(word_row, 0), Vector2i(word_row, 0), true)
	var word: String = view.word_at_caret()
	expect(not word.is_empty() and word != "needle", "a word at the caret: %s" % word)
	press("Ctrl+F")
	await get_tree().process_frame
	expect_eq(bar.field().text(), word, "Ctrl+F takes it")
	bar.close()
	view.grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	expect_eq(bar.field().text(), word, "and opens with the last text where Find left the caret")
	bar.close()


## A step waiting for an unloaded card does nothing in another commit.
func _check_cancel(stream: DiffStream, files: CommitFileList, details: CommitDetails, base: String) -> void:
	var session: RepoSession = stream.session
	stream.group_toggle_requested.emit("Lockfiles", false)
	expect(await wait_until(func() -> bool: return stream.file_of_path("z.lock") < 0), "the group closed")
	stream.set_scroll_offset(0.0)
	await get_tree().process_frame
	var bar: StreamFind = stream.find_bar()
	bar.open()
	bar.field().set_text("needle")
	expect(await wait_until(func() -> bool: return bar.count_text() == "1/%d" % MATCHES), "found again")
	# Every card collapsed: back from the first goes around to a card that
	# has to open first.
	session.stream_collapse_all("commit")
	expect(await wait_until(func() -> bool: return _collapsed(stream, "a.txt") and _collapsed(stream, "guide.md")),
			"every card collapses")
	Actions.run_action(&"diff.find_previous")
	expect(stream.has_pending(), "the step waits for a collapsed card")
	details.show_commit(base)
	expect(await wait_until(func() -> bool:
		return stream.entry_count() > 0 and stream.file_of_path("big.txt") < 0 and stream.file_of_path("a.txt") >= 0),
			"the other commit shows")
	for frame: int in 20:
		await get_tree().process_frame
	expect(not stream.has_pending(), "the waiting step is dropped")
	expect(not bar.is_open(), "the bar closed")
	expect_eq(stream.scroll_offset(), 0.0, "nothing scrolled in the new commit")
	expect_eq(files.cursor, 0, "nothing selected in it")
	expect_eq(session.stream_find_info("commit"), {}, "no find runs")
	session.stream_expand_all("commit")


# --- Helpers -----------------------------------------------------------------


func _click(control: Control, y: float) -> void:
	var press_event: InputEventMouseButton = InputEventMouseButton.new()
	press_event.button_index = MOUSE_BUTTON_LEFT
	press_event.pressed = true
	press_event.position = Vector2(control.size.x / 2.0, y)
	control._gui_input(press_event)
	var release: InputEventMouseButton = press_event.duplicate() as InputEventMouseButton
	release.pressed = false
	control._gui_input(release)


static func _has_estimate(estimates: Array, y: float) -> bool:
	for estimate: Vector3 in estimates:
		if absf(estimate.x - y) < 1.0:
			return true
	return false


static func _ready_path(stream: DiffStream, path: String) -> bool:
	return stream.card_ready(stream.file_of_path(path))


static func _collapsed(stream: DiffStream, path: String) -> bool:
	return bool(stream.entry(stream.entry_of_file(stream.file_of_path(path))).get("collapsed", false))


static func _path(stream: DiffStream, file: int) -> String:
	return String(stream.entry(stream.entry_of_file(file)).get("path", ""))


## An F7 stop the stream has finished placing (a preview's block, or a row
## or top in a ready card).
static func _settled_stop(stream: DiffStream, stop: Dictionary) -> bool:
	var file: int = int(stop["file"])
	return stream.card_ready(file) and (not stream.is_preview(file) or int(stop["block"]) >= 0)


static func _file_order(stream: DiffStream) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in stream.entry_count():
		if String(stream.entry(index).get("kind", "")) == "file":
			out.append(String(stream.entry(index)["path"]))
	return out


static func _list_has(files: CommitFileList, path: String) -> bool:
	for row: int in files.row_count():
		if files.path_at(row) == path:
			return true
	return false


static func _rows_of(stream: DiffStream, stops: Array[Dictionary], path: String) -> Array[int]:
	var out: Array[int] = []
	for stop: Dictionary in _stops_of(stream, stops, path):
		out.append(int(stop["row"]))
	return out


static func _stops_of(stream: DiffStream, stops: Array[Dictionary], path: String) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var seen: Dictionary = {}
	for stop: Dictionary in stops:
		if _path(stream, int(stop["file"])) == path:
			var key: String = "%d:%d" % [int(stop["row"]), int(stop["block"])]
			if not seen.has(key):
				seen[key] = true
				out.append(stop)
	return out


## The bar's current match is drawn in its card's view, on screen.
static func _current_tinted(stream: DiffStream, bar: StreamFind) -> bool:
	var panel: DiffPanel = stream.panel_of_file(bar.current_file())
	if panel == null:
		return false
	var current: Vector4i = bar.current_match()
	var y: float = stream.card_row_y(bar.current_file(), current.x) - stream.scroll_offset()
	return panel.view().find_current == current and y >= stream.header_height() and y < stream.size.y


## a.txt (a change near the top, a match in it and one in the collapsed gap
## below, another change at the end), b.txt, c.txt and twelve plain files
## (three with a match), guide.md (two changed paragraphs with a match each),
## pic.png, a rename without edits, big.txt (new, over 2 MB, with a match)
## and z.lock (a match) in the Lockfiles group.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), _lines(200, {100: "line 100 needle"}))
	write_file(repo.path_join("b.txt"), _lines(40, {}))
	write_file(repo.path_join("c.txt"), _lines(40, {}))
	for i: int in PLAIN:
		write_file(repo.path_join("f%02d.txt" % i), _lines(30, {}))
	write_file(repo.path_join("guide.md"), "# Guide\n\nFirst paragraph.\n\n## Setup\n\n" + "Filler.\n\n".repeat(30) + "Last paragraph.\n")
	write_file(repo.path_join("old_name.txt"), _lines(20, {}))
	_png(repo.path_join("pic.png"), 24, 24, Color.RED)
	write_file(repo.path_join("z.lock"), "lock\n")
	_git(repo, ["add", "."])
	_commit(repo, "base")
	write_file(repo.path_join("a.txt"), _lines(200, {5: "line 5 needle", 100: "line 100 needle", 195: "line 195 edited"}))
	write_file(repo.path_join("b.txt"), _lines(40, {20: "line 20 edited"}))
	write_file(repo.path_join("c.txt"), _lines(40, {20: "line 20 needle"}))
	for i: int in PLAIN:
		var word: String = "needle" if i in [3, 7, 11] else "edited"
		write_file(repo.path_join("f%02d.txt" % i), _lines(30, {15: "line 15 " + word}))
	write_file(repo.path_join("guide.md"), "# Guide\n\nFirst paragraph, a needle.\n\n## Setup\n\n" + "Filler.\n\n".repeat(30) + "Last paragraph, another needle.\n")
	_git(repo, ["mv", "old_name.txt", "new_name.txt"])
	_png(repo.path_join("pic.png"), 24, 24, Color.GREEN)
	var big: PackedStringArray = PackedStringArray()
	for line: int in 160_000:
		big.append("big line %d" % line)
	big.append("needle")
	write_file(repo.path_join("big.txt"), "\n".join(big) + "\n")
	write_file(repo.path_join("z.lock"), "lock needle\n")
	_git(repo, ["add", "-A"])
	_commit(repo, "find me")


## `count` lines, `changed` replacing some by line number.
static func _lines(count: int, changed: Dictionary) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in count:
		out.append(String(changed.get(line, "line %d" % line)))
	return "\n".join(out) + "\n"


static func _png(path: String, width: int, height: int, color: Color) -> void:
	var image: Image = Image.create_empty(width, height, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png(path)


static func _commit(repo: String, message: String) -> void:
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
