extends SmokeTest
## History's All files mode wired to the commit's file list (docs/HISTORY.md):
## the files header's toggle (saved, back on a new window), the list moving
## the stream (a click, Down, `prefer_file`, opening a collapsed card) and
## the stream moving the list (opening nothing), Right into a card and Left
## back, Down from a card's last line into the next card, the card menus and
## the files header's menu, Whole file and the mode on the focused card,
## the image zoom on a card, find and the change
## jumps enabled, and Ctrl+F in the file list going to the history search
## as in one-file mode. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("history_stream_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("stream-sync")
	_build_repo(repo)
	var head: String = _git(repo, ["rev-parse", "HEAD"])

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository loads")
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var files: CommitFileList = details.file_list()
	details.show_commit(head)
	expect(await wait_until(func() -> bool: return files.row_count() == 9), "the commit's files load")
	expect(not details.all_files(), "one file is the default")
	expect(await wait_until(func() -> bool: return details.diff_panel().view().row_count() > 0), "the diff shows")
	expect(Actions.is_enabled(&"diff.find"), "Find in file runs in one-file mode")
	details.files_header().context_menu_requested.emit(Vector2(10, 10))
	expect(not details.files_header_menu().visible, "one file as a list: no header menu")

	# Diff in the files header's options popover.
	var header: ListHeader = details.files_header()
	expect(header.options_button().is_visible_in_tree(), "the options button shows")
	header.open_options()
	var popover: OptionsPopover = header.options_popover()
	expect_eq(popover.value("diff"), "one", "Diff: One file")
	expect_eq(popover.value("show"), "list", "Show: List")
	(popover.control("diff") as SegmentedControl).selected.emit("all")
	expect(Core.history_all_files(), "All files turns it on, saved")
	expect(details.all_files(), "the details in All files mode")
	expect_eq(popover.value("diff"), "all", "the popover shows it")
	expect_eq(header.options_popover().count(), 0, "a view setting is not counted")
	popover.hide()
	var stream: DiffStream = details.stream()
	expect(await wait_until(func() -> bool: return stream.entry_count() == 9), "the stream reads the commit")
	expect(await wait_until(func() -> bool: return _top_ready(stream)), "the top card loads")
	expect_eq(files.cursor, 0, "the first file stays selected")
	expect_eq(stream.top_entry(), 0, "its card is at the top")
	details.files_header().context_menu_requested.emit(Vector2(10, 10))
	expect(details.files_header_menu().visible, "All files: a right-click on the files header opens its menu")
	expect_eq(details.files_header_menu().action_ids(),
			[&"history.collapse_all", &"history.expand_all"] as Array[StringName],
			"the cards' Collapse all and Expand all, no view toggles")
	details.files_header_menu().hide()

	# Find and the change jumps go across the stream's files.
	expect(Actions.is_enabled(&"diff.find"), "Find in file works in All files mode")
	expect(Actions.is_enabled(&"diff.next_change"), "so does F7")
	expect(Actions.is_enabled(&"diff.previous_change"), "and Shift+F7")

	# List → stream: a click puts the card at the top, opening it.
	var c_file: int = stream.file_of_path("c.txt")
	session.set_stream_collapsed("commit", session.stream_generation("commit"), c_file, true)
	expect(await wait_until(func() -> bool: return bool(stream.entry(stream.entry_of_file(c_file)).get("collapsed", false))),
			"c.txt's card collapses")
	var c_row: int = session.commit_file_index("c.txt")
	files.select_only(c_row)
	expect(await wait_until(func() -> bool: return not bool(stream.entry(stream.entry_of_file(c_file)).get("collapsed", true))),
			"selecting it opens its card")
	expect(await wait_until(func() -> bool: return stream.top_entry() == stream.entry_of_file(c_file)),
			"and puts it at the top: %d" % stream.top_entry())
	expect_eq(files.cursor, c_row, "the selection stays")

	# Down in the list: the next file's card.
	files.grab_focus()
	press("Down")
	var d_entry: int = stream.entry_of_file(stream.file_of_path(files.path_at(files.cursor)))
	expect_eq(files.path_at(files.cursor), "d.txt", "Down selects the next file")
	expect(await wait_until(func() -> bool: return stream.top_entry() == d_entry), "its card comes to the top")

	# Ctrl+F in the file list: the history search, as in one-file mode.
	files.grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	expect(not stream.find_bar().is_open(), "Ctrl+F in the file list leaves the stream's Find bar closed")
	var search_box: LineEdit = page.history().search_field().text_box()
	expect(search_box.has_focus(), "and focuses the history search")
	files.grab_focus()

	# Stream → list: scrolling selects the card under the header, opening nothing.
	var e_file: int = stream.file_of_path("e.txt")
	session.set_stream_collapsed("commit", session.stream_generation("commit"), e_file, true)
	expect(await wait_until(func() -> bool: return bool(stream.entry(stream.entry_of_file(e_file)).get("collapsed", false))),
			"e.txt's card collapses")
	stream.set_scroll_offset(stream.entry_top(stream.entry_of_file(e_file)))
	expect(await wait_until(func() -> bool: return files.path_at(files.cursor) == "e.txt"),
			"scrolling to a card selects its file: %s" % files.path_at(files.cursor))
	await get_tree().process_frame
	expect(bool(stream.entry(stream.entry_of_file(e_file)).get("collapsed", false)), "and leaves it collapsed")
	var f_entry: int = stream.entry_of_file(stream.file_of_path("f.txt"))
	stream.set_scroll_offset(stream.entry_top(f_entry) + 10.0)
	expect(await wait_until(func() -> bool: return files.path_at(files.cursor) == "f.txt"), "mid-card too")
	expect(is_equal_approx(stream.scroll_offset(), stream.entry_top(f_entry) + 10.0),
			"the selection following the scroll moves nothing")
	session.set_stream_collapsed("commit", session.stream_generation("commit"), e_file, false)

	# prefer_file: its card at the top.
	details.prefer_file(head, "b.txt")
	expect(await wait_until(func() -> bool: return stream.top_entry() == stream.entry_of_file(stream.file_of_path("b.txt"))),
			"prefer_file puts b.txt's card at the top")

	# Right into the selected card's lines, Left back to the list.
	files.grab_focus()
	files.select_only(session.commit_file_index("a.txt"))
	var a_entry: int = stream.entry_of_file(stream.file_of_path("a.txt"))
	expect(await wait_until(func() -> bool: return stream.top_entry() == a_entry and _top_ready(stream)), "a.txt at the top")
	press("Right")
	var a_view: DiffView = stream.panel_of_entry(a_entry).view()
	expect(a_view.has_focus(), "Right goes into the card's lines")
	expect_eq(a_view.cursor, 0, "on its first line")
	expect(details.shown_diff_panel() == stream.panel_of_entry(a_entry), "the focused card is the one the actions act on")
	press("Left")
	expect(files.has_focus(), "Left goes back to the list")

	# Down from a card's last line goes on into the next card's first.
	expect(stream.focus_file(stream.file_of_path("a.txt"), true), "the caret on a.txt's last line")
	expect_eq(a_view.cursor, a_view.row_count() - 1, "the last row")
	var b_entry: int = stream.entry_of_file(stream.file_of_path("b.txt"))
	expect(await wait_until(func() -> bool: return _ready_entry(stream, b_entry)), "b.txt loads")
	press("Down")
	var b_panel: DiffPanel = stream.panel_of_entry(b_entry)
	expect(b_panel != null and b_panel.view().has_focus(), "Down goes on into the next card")
	expect(b_panel != null and b_panel.view().cursor == 0, "on its first line")

	# Actions on the focused card: Whole file and the mode.
	# The card's height still settles a little after it loads: compare
	# settled heights, and wait for the rows Whole file adds.
	var b_height: float = await _settled_height(stream, b_entry)
	var b_rows: int = b_panel.view().row_count()
	expect(Actions.is_enabled(&"diff.toggle_whole_file"), "Whole file runs on the card")
	Actions.run_action(&"diff.toggle_whole_file")
	expect(await wait_until(func() -> bool:
		return b_panel.view().row_count() > b_rows and _ready_entry(stream, b_entry)), "the whole file is read")
	var grown: float = await _settled_height(stream, b_entry)
	expect(grown > b_height, "the focused card grows: %s → %s" % [b_height, grown])
	expect(b_panel.whole_file_button().button_pressed, "its Whole file button is on")
	Actions.run_action(&"diff.toggle_whole_file")
	expect(await wait_until(func() -> bool:
		return stream.entry_height(b_entry) < grown and not b_panel.whole_file_button().button_pressed), "and back")
	var mode: String = Core.diff_mode("text")
	expect(Actions.is_enabled(&"diff.cycle_mode"), "the mode cycles on a card")
	Actions.run_action(&"diff.cycle_mode")
	expect(Core.diff_mode("text") != mode, "the text mode changes: %s" % Core.diff_mode("text"))
	Actions.run_action(&"diff.cycle_mode")
	expect_eq(Core.diff_mode("text"), mode, "and back")

	# The card menus: the header's is the file's, the lines' the diff's.
	b_panel.header_menu_requested.emit(Vector2(20, 20))
	expect(details.file_menu().visible, "a card header's right-click opens the file menu")
	expect(&"diff.open_file" in details.file_menu().action_ids(), "with the file's actions")
	expect_eq(files.path_at(files.cursor), "b.txt", "its file selected")
	details.file_menu().hide()
	b_panel.view().context_menu_requested.emit(0, Vector2(20, 40))
	expect(details.diff_menu().visible, "the lines' right-click opens the diff menu")
	expect(&"diff.copy" in details.diff_menu().action_ids(), "with the diff's actions")
	details.diff_menu().hide()

	# Collapsed, the header shows the file without the diff controls, at the
	# same height with its path where it was; its menu still works.
	var header_height: float = b_panel.header_panel().size.y
	var path_label: Control = b_panel.header_panel().find_child("DiffPath", true, false) as Control
	var path_center: float = path_label.get_global_rect().get_center().y - b_panel.header_panel().global_position.y
	expect(b_panel.card_tools().visible, "an open card shows its diff controls")
	var b_file: int = int(stream.entry(stream.entry_of_file(stream.file_of_path("b.txt")))["file"])
	session.set_stream_collapsed("commit", session.stream_generation("commit"), b_file, true)
	expect(await wait_until(func() -> bool:
		var panel: DiffPanel = stream.panel_of_entry(stream.entry_of_file(b_file))
		return panel != null and not panel.card_tools().visible), "a collapsed card hides its diff controls")
	await get_tree().process_frame
	var collapsed_panel: DiffPanel = stream.panel_of_entry(stream.entry_of_file(b_file))
	var collapsed_path: Control = collapsed_panel.header_panel().find_child("DiffPath", true, false) as Control
	expect(is_equal_approx(collapsed_panel.header_panel().size.y, header_height),
			"its header keeps its height: %.1f" % collapsed_panel.header_panel().size.y)
	expect(absf(collapsed_path.get_global_rect().get_center().y - collapsed_panel.header_panel().global_position.y - path_center) <= 1.0,
			"and its path where it was")
	collapsed_panel.header_menu_requested.emit(Vector2(20, 20))
	expect(details.file_menu().visible, "a collapsed card's header opens the file menu")
	expect_eq(files.path_at(files.cursor), "b.txt", "its file selected")
	expect(Actions.is_enabled(&"diff.copy_path") and Actions.is_enabled(&"file_history.open"),
			"its actions run on the file")
	details.file_menu().hide()
	session.set_stream_collapsed("commit", session.stream_generation("commit"), b_file, false)
	expect(await wait_until(func() -> bool:
		var panel: DiffPanel = stream.panel_of_entry(stream.entry_of_file(b_file))
		return panel != null and panel.card_tools().visible), "opened again, the controls come back")

	# The last card, an image, never reaches the top: selected in the list,
	# the zoom actions act on it.
	b_panel.view().release_focus()
	var image_entry: int = stream.entry_of_file(stream.file_of_path("pic.png"))
	files.select_only(session.commit_file_index("pic.png"))
	expect(await wait_until(func() -> bool: return _ready_entry(stream, image_entry)), "the image loads")
	await get_tree().process_frame
	expect(stream.top_entry() != image_entry, "the image card is below the top")
	expect(Actions.is_enabled(&"view.zoom_in"), "Zoom in runs on the selected image card")

	# Collapse all and Expand all.
	Actions.run_action(&"history.collapse_all")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, true)), "Collapse all")
	Actions.run_action(&"history.expand_all")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, false)), "Expand all")

	# A new window restores the mode.
	main.queue_free()
	await get_tree().process_frame
	var again: Main = MAIN.instantiate() as Main
	add_child(again)
	await get_tree().process_frame
	var page2: RepoTab = again.open_repo(repo)
	expect(await wait_until(func() -> bool: return page2.session.is_ready()), "the repository loads again")
	page2.show_view(WorktreeView.View.HISTORY)
	var details2: CommitDetails = page2.history().details()
	expect(details2.all_files(), "All files mode is back")
	details2.files_header().open_options()
	var popover2: OptionsPopover = details2.files_header().options_popover()
	expect_eq(popover2.value("diff"), "all", "the popover shows it")

	# Off: one-file mode as before.
	(popover2.control("diff") as SegmentedControl).selected.emit("one")
	popover2.hide()
	expect(not Core.history_all_files(), "unpressed, saved off")
	expect(details2.diff_panel().is_visible_in_tree() and not details2.stream().is_visible_in_tree(), "the panel is back")
	details2.show_commit(head)
	expect(await wait_until(func() -> bool:
		return details2.file_list().row_count() == 9 and details2.diff_panel().view().row_count() > 0), "the diff shows")
	expect(Actions.is_enabled(&"diff.find"), "Find in file runs again")

	# A file selected in the same frame All files turns on keeps its
	# selection, its card scrolled to the top (either order).
	var files2: CommitFileList = details2.file_list()
	var stream2: DiffStream = details2.stream()
	for selects_first: bool in [false, true]:
		var same_frame: String = "f.txt" if selects_first else "g.txt"
		if selects_first:
			files2.select_only(page2.session.commit_file_index(same_frame))
			Actions.run_action(&"history.all_files")
		else:
			Actions.run_action(&"history.all_files")
			files2.select_only(page2.session.commit_file_index(same_frame))
		expect(await wait_until(func() -> bool:
			return stream2.entry_count() == 9 and _top_ready(stream2)), "the stream loads (%s)" % same_frame)
		for frame: int in 10:
			await get_tree().process_frame
		expect_eq(files2.path_at(files2.cursor), same_frame, "the selection made with the toggle stays")
		expect_eq(stream2.top_entry(), stream2.entry_of_file(stream2.file_of_path(same_frame)),
				"its card is at the top (%s)" % same_frame)
		Actions.run_action(&"history.all_files")
		expect(not details2.all_files(), "off again")
	again.queue_free()
	await get_tree().process_frame


static func _top_ready(stream: DiffStream) -> bool:
	return _ready_entry(stream, stream.top_entry())


## Entry `index`'s height once it has stayed the same for five frames.
func _settled_height(stream: DiffStream, index: int) -> float:
	var height: float = stream.entry_height(index)
	var same: int = 0
	for frame: int in 300:
		await get_tree().process_frame
		var now: float = stream.entry_height(index)
		same = same + 1 if is_equal_approx(now, height) else 0
		height = now
		if same >= 5:
			break
	return height


static func _ready_entry(stream: DiffStream, index: int) -> bool:
	return String(stream.entry(index).get("state", "")) == "ready"


static func _all_collapsed(stream: DiffStream, collapsed: bool) -> bool:
	for index: int in stream.entry_count():
		var data: Dictionary = stream.entry(index)
		if String(data.get("kind", "")) == "file" and bool(data.get("collapsed", false)) != collapsed:
			return false
	return true


## Eight text files changed (a.txt to h.txt) and an image.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	var names: PackedStringArray = PackedStringArray(["a", "b", "c", "d", "e", "f", "g", "h"])
	for name_index: int in names.size():
		write_file(repo.path_join(names[name_index] + ".txt"), _lines(name_index, 80, -1))
	_png(repo.path_join("pic.png"), 40, 30, Color.RED)
	_git(repo, ["add", "."])
	_commit(repo, "base")
	for name_index: int in names.size():
		write_file(repo.path_join(names[name_index] + ".txt"), _lines(name_index, 80, 40))
	_png(repo.path_join("pic.png"), 40, 30, Color.GREEN)
	_git(repo, ["add", "-A"])
	_commit(repo, "change them all")


static func _lines(number: int, count: int, changed: int) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in count:
		var edited: bool = changed >= 0 and line >= changed and line < changed + 3
		out.append("file %d line %d%s" % [number, line, " edited" if edited else ""])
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
