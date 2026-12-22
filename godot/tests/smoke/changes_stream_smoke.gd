extends SmokeTest
## Changes' All files mode (docs/DIFF_VIEW.md): off by default, Diff in the
## filter's options popover and View → Changes ▸ (saved), a card per changed
## file in the list's order with a closed Folded files group as its row,
## ticks both ways (the list's box, a card's box and line boxes, a group
## row's box), no boxes on a rename or an image card, the card menus acting
## on their file, Find across cards, refreshes that add and drop cards
## without moving the view (the top card going hands the top to the next),
## a commit of two files, many edits, the Save / Discard / Cancel question
## before turning on, a file chosen in the same frame, and a conflicted
## file's card showing its resolver (more in changes_stream_conflicts_smoke).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _session: RepoSession = null
var _view: ChangesView = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("changes_stream_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("changes-stream")
	_build_repo(repo)
	var conflicted: String = fixtures.path_join("changes-stream-conflict")
	_build_conflict(conflicted)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_session = page.session
	expect(await wait_until(func() -> bool: return _session.is_ready() and _session.change_count() == 8), "the changes load")
	page.show_view(WorktreeView.View.CHANGES)
	_view = page.changes()
	var list: ChangeList = _view.list()
	_session.pick_all(false)
	_session.pick_files(PackedStringArray(["r.txt"]), true)
	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	expect_eq(_session.set_global_folded(groups), "", "a Lockfiles group")
	expect(await wait_until(func() -> bool: return list.row_count() == 7), "the lockfiles fold: %d rows" % list.row_count())
	expect(not _view.changes_all_files(), "one file is the default")
	expect(not Actions.is_enabled(&"changes.collapse_all"), "Collapse all waits for All files")
	expect("Collapse all (disabled)" in main.menu_bar().labels("View"),
			"View → Changes ▸ greys Collapse all: %s" % [main.menu_bar().labels("View")])

	# On from the filter's options popover.
	var field: FilterField = _view.filter_field()
	field.open_options()
	var popover: OptionsPopover = field.options_popover()
	expect_eq(popover.value("diff"), "one", "Diff: One file")
	(popover.control("diff") as SegmentedControl).selected.emit("all")
	popover.hide()
	expect(Core.changes_all_files(), "All files turns on, saved")
	var stream: DiffStream = _view.changes_stream()
	expect(stream.is_visible_in_tree() and not _view.diff_panel().is_visible_in_tree(), "the stream takes the diff's place")
	expect(await wait_until(func() -> bool: return stream.entry_count() == 7), "a card per file and the group's row")
	expect_eq(_paths(stream), PackedStringArray(["a.txt", "b.txt", "c.txt", "d.txt", "pic.png", "r.txt", "[Lockfiles]"]),
			"in the list's order")
	expect(await wait_until(func() -> bool: return _top_ready(stream)), "the top card loads")
	expect(Actions.is_enabled(&"changes.collapse_all") and Actions.is_enabled(&"changes.expand_all"),
			"Collapse all and Expand all run")
	_view.list_header().context_menu_requested.emit(Vector2(10, 10))
	expect(&"changes.collapse_all" in _view.context_menu().action_ids(), "the files header's menu has the cards' Collapse all")
	_view.context_menu().hide()

	# Ticks: the list's box → the card's boxes.
	var a_panel: DiffPanel = await _card(stream, "a.txt")
	expect_eq(a_panel.card_check().state, "none", "a.txt's card box is unchecked")
	expect(a_panel.card_check().visible and a_panel.view().pickable, "its file and line boxes show")
	list.pick_toggled.emit(PackedStringArray(["a.txt"]), true)
	expect(await wait_until(func() -> bool: return a_panel.card_check().state == "all"), "checked in the list, the card follows")
	a_panel.card_check().toggled_to.emit(false)
	expect(await wait_until(func() -> bool: return _pick(list, "a.txt") == "none"), "the card's box unchecks the row")
	a_panel.card_check().toggled_to.emit(true)
	expect(await wait_until(func() -> bool: return _pick(list, "a.txt") == "all"), "and checks it")
	var changed: int = _changed_row(a_panel.view())
	expect(changed >= 0, "a.txt's card has a changed line")
	a_panel.view().pick_clicked.emit(PackedInt32Array([int(a_panel.view().line(changed)["index"])]), false)
	expect(await wait_until(func() -> bool: return _pick(list, "a.txt") == "partial"), "a line box leaves the row partly checked")
	expect(await wait_until(func() -> bool: return a_panel.card_check().state == "partial"), "and the card's box")
	expect(await wait_until(func() -> bool: return String(a_panel.view().line(changed).get("picked", "")) == "none"),
			"the line is unticked in the card")
	a_panel.card_check().toggled_to.emit(true)
	expect(await wait_until(func() -> bool: return _pick(list, "a.txt") == "all"), "the whole file again")
	# A group row's box.
	var group: int = stream.group_entry("Lockfiles")
	expect_eq(String(stream.entry(group).get("pick", "")), "none", "the group row's box is unchecked")
	stream.group_pick_toggled.emit("Lockfiles", true)
	expect(await wait_until(func() -> bool: return String(list.row(list.group_row("Lockfiles")).get("pick", "")) == "all"),
			"its box checks the group's files")
	expect(await wait_until(func() -> bool: return String(stream.entry(group).get("pick", "")) == "all"), "and the row")
	list.pick_toggled.emit(list.group_paths("Lockfiles"), false)
	expect(await wait_until(func() -> bool: return String(stream.entry(group).get("pick", "")) == "none"),
			"unchecked in the list, the row follows")

	# A rename and an image take no line ticks: the file's box, as in the
	# list, and no line boxes.
	for path: String in ["r.txt", "pic.png"]:
		var panel: DiffPanel = await _card(stream, path)
		expect(panel.card_check().visible and not panel.view().pickable, "%s's card has its file's box, no line boxes" % path)
		expect_eq(panel.card_check().state, _pick(list, path), "%s's box as the list's" % path)
		for include: bool in [panel.card_check().state != "all", panel.card_check().state == "all"]:
			panel.card_check().toggled_to.emit(include)
			var want: String = "all" if include else "none"
			expect(await wait_until(func() -> bool: return _pick(list, path) == want), "%s's box ticks the file: %s" % [path, want])
			expect(await wait_until(func() -> bool: return panel.card_check().state == want), "and shows it")

	# The card menus act on their file.
	var b_panel: DiffPanel = await _card(stream, "b.txt")
	list.select_only(_session.change_index("a.txt"))
	b_panel.header_menu_requested.emit(Vector2(20, 20))
	expect(_view.context_menu().visible, "a card header's right-click opens the file menu")
	expect_eq(list.path_at(list.cursor), "b.txt", "its file selected")
	expect(&"changes.discard" in _view.context_menu().action_ids(), "with Discard…")
	_view.context_menu().hide()
	b_panel.view().select_only(_changed_row(b_panel.view()))
	stream.diff_menu_requested.emit(b_panel, b_panel.view().get_screen_position() + Vector2(40, 40))
	expect(_view.context_menu().visible and &"changes.shelve_lines" in _view.context_menu().action_ids(),
			"a card's lines open the diff menu")
	expect(b_panel.view().has_focus(), "on that card's lines")
	expect(Actions.is_enabled(&"changes.shelve_lines"), "Shelve lines… runs on the card")
	expect_eq(String(FolderHistory.file_source.call()), "b.txt", "and File history reads that card's file")
	_view.context_menu().hide()

	# Find across the cards.
	b_panel = await _card(stream, "a.txt")
	b_panel.view().grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	var bar: StreamFind = stream.find_bar()
	expect(bar.is_open(), "Ctrl+F in a card opens the stream's Find bar")
	bar.field().set_text("needle")
	expect(await wait_until(func() -> bool: return bar.count_text() == "1/2"), "two matches over two cards: %s" % bar.count_text())
	Actions.run_action(&"diff.find_next")
	expect(await wait_until(func() -> bool: return bar.count_text() == "2/2" and not stream.has_pending()),
			"F3: %s" % bar.count_text())
	expect_eq(_path(stream, bar.current_file()), "b.txt", "into b.txt's card")
	bar.close()

	# Refreshes add and drop cards without moving the view.
	var generation: int = _session.stream_generation("changes")
	await _top_at(stream, "c.txt", 30.0)
	write_file(repo.path_join("0.txt"), "new above\n")
	write_file(repo.path_join("e.txt"), _lines("e", 5))
	expect(await wait_until(func() -> bool: return stream.entry_count() == 9), "two new cards")
	expect_eq(_paths(stream).slice(0, 2), PackedStringArray(["0.txt", "a.txt"]), "one above")
	expect(await _view_stays(stream, "c.txt", 30.0), "the view stays on c.txt")
	DirAccess.remove_absolute(repo.path_join("0.txt"))
	expect(await wait_until(func() -> bool: return stream.entry_count() == 8), "a card goes")
	expect(await _view_stays(stream, "c.txt", 30.0), "the view still on c.txt")
	_git(repo, ["checkout", "--", "c.txt"])
	expect(await wait_until(func() -> bool: return stream.entry_count() == 7), "the top card goes")
	expect(await wait_until(func() -> bool: return _top_path(stream) == "d.txt"), "the next card comes to the top: %s" % _top_path(stream))
	expect(is_equal_approx(stream.scroll_offset(), stream.entry_top(stream.top_entry())), "at its top, no gap")

	# A commit of the first two files, the view on the second.
	await _top_at(stream, "b.txt", 0.0)
	var loaded: Array[int] = []
	for index: int in stream.entry_count():
		if String(stream.entry(index).get("state", "")) == "ready":
			loaded.append(int(stream.entry(index)["file"]))
	expect(not loaded.is_empty(), "cards loaded before the commit")
	var d_file: int = stream.file_of_path("d.txt")
	var d_panel: DiffPanel = await _card(stream, "d.txt")
	await _top_at(stream, "b.txt", 0.0)
	var d_row: int = _changed_row(d_panel.view())
	d_panel.view().pick_clicked.emit(PackedInt32Array([int(d_panel.view().line(d_row)["index"])]),
			d_panel.card_check().state != "all")
	expect(await wait_until(func() -> bool: return d_panel.card_check().state == "partial"), "d.txt ticked in part")
	var d_picks: String = _row_picks(d_panel.view())
	# d.txt off screen: it comes into view (a new panel) while it reloads.
	await _top_at(stream, "a.txt", 0.0)
	expect(stream.panel_of_file(d_file) == null, "d.txt below the screen")
	var reloads: Dictionary = {"loading": [], "boxes": []}
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "two", "--", "a.txt", "b.txt"])
	# HEAD moved: the loaded cards load again but keep their diff (and
	# height) meanwhile, and their line boxes and ticks.
	var watch: Callable = func() -> void:
		for file: int in loaded:
			var index: int = stream.entry_of_file(file)
			if index >= 0 and String(stream.entry(index).get("state", "")) == "loading":
				(reloads["loading"] as Array).append(_path(stream, file))
		var card: DiffPanel = stream.panel_of_file(d_file)
		if card != null and String(_session.slot_diff_info(stream.slot_of(card)).get("state", "")) == "loading":
			reloads["seen"] = int(reloads.get("seen", 0)) + 1
			# The cards read their boxes again meanwhile (a tick elsewhere).
			stream.refresh_picks()
		if card != null and not (card.view().pickable and card.card_check().state == "partial" and _row_picks(card.view()) == d_picks):
			(reloads["boxes"] as Array).append("%s %s %s" % [card.view().pickable, card.card_check().state,
					_row_picks(card.view())])
	expect(await wait_until(func() -> bool:
		watch.call()
		return stream.entry_count() == 5), "their cards go")
	for frame: int in 30:
		watch.call()
		await get_tree().process_frame
	expect_eq(reloads["loading"], [], "no loaded card goes back to loading")
	expect(int(reloads.get("seen", 0)) > 0, "d.txt's card was seen reloading")
	expect_eq(reloads["boxes"], [], "d.txt keeps its line boxes and ticks through its reload")
	expect(await wait_until(func() -> bool:
		var info: Dictionary = _session.slot_diff_info(stream.slot_of(stream.panel_of_file(d_file))) \
				if stream.panel_of_file(d_file) != null else {}
		return String(info.get("state", "")) == "ready"), "d.txt's reload lands")
	expect_eq(_row_picks(stream.panel_of_file(d_file).view()), d_picks, "with the same ticks")
	expect(await wait_until(func() -> bool: return _top_path(stream) == "d.txt"), "the remaining card comes to the top: %s" % _top_path(stream))
	expect(is_equal_approx(stream.scroll_offset(), stream.entry_top(stream.top_entry())), "no gap")

	# Many edits, adds and removals never move the view.
	await _top_at(stream, "e.txt", 10.0)
	for step: int in 6:
		write_file(repo.path_join("d.txt"), _lines("d", 20 + step))
		write_file(repo.path_join("n%d.txt" % step), "n\n")
		if step > 0:
			DirAccess.remove_absolute(repo.path_join("n%d.txt" % (step - 1)))
		expect(await wait_until(func() -> bool: return _paths(stream).has("n%d.txt" % step)), "round %d lands" % step)
		expect(await _view_stays(stream, "e.txt", 10.0), "round %d leaves the view on e.txt" % step)
	expect_eq(_session.stream_generation("changes"), generation, "every refresh kept the cards' generation")

	# Off; turning on asks about unsaved typing first.
	expect(Actions.run_action(&"changes.all_files"), "All files off")
	expect(not Core.changes_all_files() and _view.diff_panel().is_visible_in_tree(), "saved off, the panel back")
	list.select_only(_session.change_index("e.txt"))
	expect(await wait_until(func() -> bool:
		return _view.diff_view().row_count() > 0 and bool(_session.draft_status().get("ready", false))), "e.txt's draft loads")
	await _type_at_end(_view.diff_view(), "X")
	var unsaved: UnsavedEdits = _view.unsaved()
	expect(unsaved.is_dirty(), "unsaved typing")
	Actions.run_action(&"changes.all_files")
	expect(unsaved.open_dialog() != null, "turning on asks first")
	unsaved.answer("cancel")
	await get_tree().process_frame
	expect(not Core.changes_all_files() and not _view.changes_all_files(), "Cancel keeps One file")
	Actions.run_action(&"changes.all_files")
	unsaved.answer("discard")
	expect(await wait_until(func() -> bool: return Core.changes_all_files() and _view.changes_all_files()),
			"Discard turns it on")
	expect(not unsaved.is_dirty(), "the typing is gone")

	# A file chosen in the same frame the mode turns on keeps its selection.
	Actions.run_action(&"changes.all_files")
	Actions.run_action(&"changes.all_files")
	list.select_only(_session.change_index("e.txt"))
	expect(await wait_until(func() -> bool: return _top_ready(stream)), "the cards load")
	for frame: int in 10:
		await get_tree().process_frame
	expect_eq(list.path_at(list.cursor), "e.txt", "the selection stays")
	expect_eq(_top_path(stream), "e.txt", "its card at the top")

	# View → Changes ▸.
	expect(main.menu_bar().press("View", "Collapse all"), "View → Changes ▸ Collapse all")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, true)), "every card collapses")
	expect(main.menu_bar().press("View", "Expand all"), "Expand all")
	expect(await wait_until(func() -> bool: return _all_collapsed(stream, false)), "every card opens")

	# Shelves show their own diff, not the changes' cards.
	expect(Actions.run_action(&"view.shelves"), "Shelves opens")
	await get_tree().process_frame
	expect(not stream.is_visible_in_tree(), "the changes' stream hides in Shelves")
	expect(Actions.run_action(&"view.changes"), "Changes again")
	await get_tree().process_frame
	expect(stream.is_visible_in_tree(), "the stream is back")

	# A conflicted file: its card is its resolver.
	var page2: RepoTab = main.open_repo(conflicted)
	expect(await wait_until(func() -> bool: return page2.session.is_ready() and page2.session.change_count() == 2),
			"the conflicted repository loads")
	page2.show_view(WorktreeView.View.CHANGES)
	var view2: ChangesView = page2.changes()
	var stream2: DiffStream = view2.changes_stream()
	expect(view2.changes_all_files(), "All files there too")
	expect(await wait_until(func() -> bool: return stream2.entry_count() == 2), "its cards")
	expect(await wait_until(func() -> bool:
		var card: DiffPanel = stream2.panel_of_file(stream2.file_of_path("both.txt"))
		return card != null and (card.conflict_bar_text().ends_with("1 of 1") or card.conflict_bar_text().ends_with("1 conflict")) and card.view().row_count() > 0),
			"the conflicted file's card shows its block")
	var both: DiffPanel = stream2.panel_of_file(stream2.file_of_path("both.txt"))
	expect(not both.view().pickable, "without line boxes")
	expect(both.card_check().visible and both.card_check().dim and both.card_check().state == "none",
			"its file's box dimmed and empty, as the list's")
	expect(Actions.run_action(&"changes.all_files"), "back to One file")
	expect(await wait_until(func() -> bool: return not view2.changes_all_files() and not Core.changes_all_files()),
			"All files off, saved")
	view2.list().select_only(view2.list().shown_row_of("both.txt"))
	expect(await wait_until(func() -> bool: return view2.is_conflict_shown()), "its resolver shows")

	# Unsaved typing in the other tab: turning on from this one shows that
	# tab and asks; Cancel leaves every tab in One file.
	expect(main.current_page() == page2, "the conflicted tab in front")
	expect(await wait_until(func() -> bool:
		return _view.diff_view().row_count() > 0 and bool(_session.draft_status().get("ready", false))),
			"the first tab's draft loads")
	_session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "# typed\n", "type")
	expect(await wait_until(func() -> bool: return _view.unsaved().is_dirty()), "the first tab has unsaved typing")
	Actions.run_action(&"changes.all_files")
	expect(main.current_page() == page, "turning on shows the tab with the typing")
	expect(_view.unsaved().open_dialog() != null, "and asks")
	_view.unsaved().answer("cancel")
	await get_tree().process_frame
	expect(not Core.changes_all_files() and not _view.changes_all_files() and not view2.changes_all_files(),
			"Cancel leaves every tab in One file")
	expect(_view.unsaved().is_dirty(), "the typing kept")
	Actions.run_action(&"changes.all_files")
	_view.unsaved().answer("discard")
	expect(await wait_until(func() -> bool:
		return Core.changes_all_files() and _view.changes_all_files() and view2.changes_all_files()),
			"Discard turns it on in every tab")
	expect(not _view.unsaved().is_dirty(), "the typing is gone")
	# Off again, and the group gone: the tests after this one start in One
	# file without folded files.
	Actions.run_action(&"changes.all_files")
	expect(not Core.changes_all_files(), "All files off, saved")
	expect_eq(_session.set_global_folded([] as Array[Dictionary]), "", "the Lockfiles group goes")
	main.queue_free()
	await get_tree().process_frame


## File `path`'s card on screen, scrolled to.
func _card(stream: DiffStream, path: String) -> DiffPanel:
	var file: int = stream.file_of_path(path)
	stream.scroll_to_file(file)
	expect(await wait_until(func() -> bool:
		var panel: DiffPanel = stream.panel_of_file(file)
		return panel != null and String(stream.entry(stream.entry_of_file(file)).get("state", "")) == "ready"), "%s's card loads" % path)
	return stream.panel_of_file(file)


## Scrolls `into` pixels into `path`'s card.
func _top_at(stream: DiffStream, path: String, into: float) -> void:
	stream.set_scroll_offset(stream.entry_top(stream.entry_of_file(stream.file_of_path(path))) + into)
	await get_tree().process_frame
	expect_eq(_top_path(stream), path, "%s at the top" % path)


## Whether the view sits `into` pixels into `path`'s card after a few frames.
func _view_stays(stream: DiffStream, path: String, into: float) -> bool:
	for frame: int in 5:
		await get_tree().process_frame
	var index: int = stream.entry_of_file(stream.file_of_path(path))
	return index >= 0 and _top_path(stream) == path and absf(stream.scroll_offset() - stream.entry_top(index) - into) < 0.5


## Each row's line ticks, joined: what the card's line boxes draw.
static func _row_picks(view: DiffView) -> String:
	var picks: PackedStringArray = PackedStringArray()
	for row: int in view.row_count():
		picks.append(view.row_pick(row))
	return ",".join(picks)


func _pick(list: ChangeList, path: String) -> String:
	var index: int = _session.change_index(path)
	return String(list.row(index).get("pick", "")) if index >= 0 else ""


static func _changed_row(view: DiffView) -> int:
	for row: int in view.row_count():
		if int(view.line(row).get("kind", 0)) == 2 and int(view.line(row).get("index", -1)) >= 0:
			return row
	return -1


static func _top_ready(stream: DiffStream) -> bool:
	return String(stream.entry(stream.top_entry()).get("state", "")) == "ready"


static func _top_path(stream: DiffStream) -> String:
	return String(stream.entry(stream.top_entry()).get("path", ""))


static func _path(stream: DiffStream, file: int) -> String:
	return String(stream.entry(stream.entry_of_file(file)).get("path", ""))


static func _paths(stream: DiffStream) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for index: int in stream.entry_count():
		var data: Dictionary = stream.entry(index)
		out.append(String(data.get("path", "")) if String(data.get("kind", "")) == "file" else "[%s]" % data.get("name", ""))
	return out


static func _all_collapsed(stream: DiffStream, collapsed: bool) -> bool:
	for index: int in stream.entry_count():
		var data: Dictionary = stream.entry(index)
		if String(data.get("kind", "")) == "file" and bool(data.get("collapsed", false)) != collapsed:
			return false
	return true


## Types `text` at the end of the file's first line in One file's diff.
func _type_at_end(diff: DiffView, text: String) -> void:
	var row: int = -1
	for r: int in diff.row_count():
		if diff.editable_line(r) == 0:
			row = r
	expect(row >= 0, "the first line shows")
	var before: String = _session.draft_line_text(0)
	diff.scroll_to_row(row)
	diff._last_click_msec = 0
	var side: int = diff.edit_side()
	var at: Vector2 = Vector2(diff._text_left(side) + 1.0, (row + 0.5) * diff.row_height() - diff.scroll_offset())
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if pressed else 0
		diff._gui_input(event)
	press("End")
	type_text(text)
	expect(await wait_until(func() -> bool: return _session.draft_line_text(0) == before + text, 5000),
			"typed %s: %s" % [text, _session.draft_line_text(0)])


## a–d edited (a and b with a needle), old.txt renamed to r.txt, pic.png
## changed, a lockfile edited and one new.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	for base: String in ["a", "b", "c", "d"]:
		write_file(repo.path_join(base + ".txt"), _lines(base, -1))
	write_file(repo.path_join("old.txt"), _lines("old", -1))
	write_file(repo.path_join("y.lock"), "lock 1\n")
	_png(repo.path_join("pic.png"), Color.RED)
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	write_file(repo.path_join("a.txt"), _lines("a", 10, true))
	write_file(repo.path_join("b.txt"), _lines("b", 30, true))
	write_file(repo.path_join("c.txt"), _lines("c", 20))
	write_file(repo.path_join("d.txt"), _lines("d", 20))
	_git(repo, ["mv", "old.txt", "r.txt"])
	write_file(repo.path_join("y.lock"), "lock 2\n")
	write_file(repo.path_join("x.lock"), "lock\n")
	_png(repo.path_join("pic.png"), Color.GREEN)


## A merge stopped on both.txt, with ok.txt merged cleanly.
func _build_conflict(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("both.txt"), "base\n")
	write_file(repo.path_join("ok.txt"), "ok\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	_git(repo, ["checkout", "-q", "-b", "other"])
	write_file(repo.path_join("both.txt"), "theirs\n")
	write_file(repo.path_join("ok.txt"), "ok theirs\n")
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-am", "theirs"])
	_git(repo, ["checkout", "-q", "main"])
	write_file(repo.path_join("both.txt"), "ours\n")
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-am", "ours"])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "merge", "-q", "other"])


## 60 lines of `base`; from line `changed`, three lines edited (none when
## -1), the first with a needle when `needle`.
static func _lines(base: String, changed: int, needle: bool = false) -> String:
	var out: PackedStringArray = PackedStringArray()
	for line: int in 60:
		var text: String = "%s line %d" % [base, line]
		if changed >= 0 and line >= changed and line < changed + 3:
			text += " needle" if needle and line == changed else " edited"
		out.append(text)
	return "\n".join(out) + "\n"


static func _png(path: String, color: Color) -> void:
	var image: Image = Image.create_empty(40, 30, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png(path)


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
