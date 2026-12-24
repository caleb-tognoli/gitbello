extends SmokeTest
## History's filter: the text matches whole messages (the details mark a
## match in the body), the options' Show Matches (`history.show_matches`)
## lists only the matches linked by dotted edges with the options badge on
## while searching, paths are chips under the field added with Tab (from
## the completion list, as Enter does while a filter is typed or after Down)
## or pasted (Tab leaves plain text alone), a `-path:`
## chip leaves a folder out, qualifiers (`author:`, `merges:`,
## `since:`) are completed, picked, typed with Enter or pasted, a chip's body
## goes back into the field, the + and Add search filter… open the kinds menu,
## Backspace and Escape remove chips, History of ▸ lists the
## file then its folders and searches either without changing Show, and
## History of… shows the path placeholder until a path is added or the field
## is left. While a search runs the list shows its loading line, the field no
## count. Builds its own repository in the fixtures folder. Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("history_filter_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("history-filter")
	_build_repo(repo)
	Core.set_history_only_matches(false)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var session: RepoSession = page.session
	var list: CommitList = history.commit_list()
	var field: FilterField = history.search_field()
	expect(await wait_until(func() -> bool: return list.row_count() == 5), "the five commits load")
	var options: OptionsPopover = history.options_popover()
	expect_eq(options.value("show"), "all", "Show starts on All")
	expect_eq(options.ids()[0], "show", "Show is the options' first row")
	expect(not options.is_counted("show"), "Show is no filter the field clears")
	expect(Actions.get_action(&"history.show_all") != null and Actions.get_action(&"history.show_matches") != null,
			"Show all commits and Show only matching commits are actions")
	expect(Actions.get_action(&"history.only_matches") == null, "the old toggle is gone")
	expect_eq(field.options_badge().count, 0, "no badge without a search")

	# Show All: a body-only match is highlighted among the rest.
	field.set_text("widget")
	# While the search runs the list's loading line shows, not a count.
	expect(not bool(session.search_info().get("done", true)), "the search runs in the background")
	expect(history.loading_indicator().is_loading(), "the loading line shows while it searches")
	expect_eq(history.status_text(), "", "the field counts nothing while it searches")
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1"), "the body's word matches: %s" % history.status_text())
	expect(await wait_until(func() -> bool: return not history.loading_indicator().is_loading()),
			"the loading line goes once it is done: %s reloading=%s" % [session.search_info(), session.graph_reloading()])
	expect_eq(list.row_count(), 5, "every commit stays listed")
	expect(await wait_until(func() -> bool: return history.details().summary_text() == "Fix the parser"), "the match is selected")
	expect_eq(history.details().header().body_marks().size(), 1, "the details mark the match in the message")
	expect_eq(field.options_badge().count, 0, "no badge while All highlights the matches")

	# Show Matches: only the matches.
	expect(Actions.run_action(&"history.show_matches"), "Show only matching commits runs")
	expect(Core.history_only_matches(), "the setting is saved")
	expect_eq(options.value("show"), "matches", "the options show Matches")
	expect(Actions.get_action(&"history.show_matches").is_checked() and not Actions.get_action(&"history.show_all").is_checked(),
			"the menu checks Only matches")
	expect_eq(field.options_badge().count, 1, "the badge counts Show while searching")
	expect(field.options_button().button_pressed, "the options button looks pressed")
	expect(await wait_until(func() -> bool: return list.row_count() == 1), "only the match is listed: %d rows" % list.row_count())
	expect(await wait_until(func() -> bool: return history.status_text() == "1"), "the field counts the matches: %s" % history.status_text())
	expect_eq(list.hash_at(0), _git(repo, ["rev-parse", "HEAD~2"]), "the listed row is the match")

	# A path from the completion list, with Tab.
	field.focus_text()
	field.set_text("src/a")
	var completion: FilterCompletionList = history.filter_completion()
	var chips: FilterChips = history.filter_chips()
	expect(not chips.visible, "no chip row without filters")
	expect(await wait_until(func() -> bool: return completion.visible and completion.tokens().has("path:src/app/")),
			"the list offers the tracked folder: %s" % completion.tokens())
	expect_eq(String(completion.current().get("token", "")), "path:src/app/", "the closest path is current")
	field.set_text("")
	field.set_text("src/a")
	expect(await wait_until(func() -> bool: return String(completion.current().get("token", "")) == "path:src/app/"),
			"offered again")
	press("Tab")
	expect_eq(history.paths(), PackedStringArray(["src/app/"]), "Tab adds the path")
	expect_eq(field.text(), "", "and clears the text")
	expect(not completion.visible, "the list closes")
	expect(chips.visible, "the chip row shows")
	expect_eq(chips.chips().size(), 1, "one chip")
	expect_eq(FilterChips.chip_text(chips.chips()[0]), "src/app/", "a path shows alone on its chip")
	expect(await wait_until(func() -> bool: return list.row_count() == 2), "the two commits in src/app/ are listed: %d" % list.row_count())
	expect(_has_gap(session, 0, 2), "the edge over the hidden commits is dotted")

	# Tab leaves plain text alone; a pasted path filter becomes a chip; then
	# Backspace and Escape.
	field.set_text("zz")
	press("Tab")
	expect_eq(history.paths().size(), 1, "Tab leaves plain text alone")
	expect_eq(field.text(), "zz", "the text is kept")
	field.focus_text()
	field.set_text("")
	field.set_text("path:README.md")
	expect_eq(history.paths().size(), 2, "the pasted path is added")
	expect_eq(chips.chips().size(), 2, "each path has its chip")
	expect_eq(FilterChips.chip_text(chips.chips()[1]), "README.md", "the typed path")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "either path's commits are listed: %d" % list.row_count())
	press("Backspace")
	expect_eq(history.paths(), PackedStringArray(["src/app/"]), "Backspace in the empty field removes the last path")
	press("Escape")
	expect(history.paths().is_empty(), "Escape in the empty field clears the paths")
	expect(not chips.visible, "the chip row hides")
	# A path left out: the commits that touched anything else.
	field.set_text("-path:src/")
	expect_eq(history.filters(), PackedStringArray(["-path:src/"]), "a left-out path becomes a chip")
	expect_eq(FilterChips.chip_text(chips.chips()[0]), "not src/", "it reads not before the path")
	expect(await wait_until(func() -> bool: return list.row_count() == 2), "Readme and the guide are listed: %d" % list.row_count())
	press("Escape")
	expect(history.filters().is_empty(), "Escape clears it")

	# Qualifiers: a key from the list, then its value (people by commits).
	field.focus_text()
	field.set_text("au")
	var offers_key: Callable = func() -> bool:
		return completion.visible and completion.tokens().size() > 0 and completion.tokens()[0] == "author:"
	expect(await wait_until(offers_key), "the list offers the author key: %s" % completion.tokens())
	press("Tab")
	expect_eq(field.text(), "author:", "Tab on a key types it")
	expect(not field.text_box().has_selection(), "with the caret after it, nothing selected")
	expect(await wait_until(func() -> bool: return completion.tokens() == PackedStringArray(["author:Smoke", "author:Ada"])),
			"then the people, most commits first: %s" % completion.tokens())
	expect_eq(FilterCompletionList.row_text(completion.rows()[1]), "Ada", "a person's row shows the name")
	press("Down")
	press("Tab")
	expect_eq(history.filters(), PackedStringArray(["author:Ada"]), "Tab picks the person")
	expect_eq(field.text(), "", "the word typed goes")
	expect_eq(FilterChips.chip_text(chips.chips()[0]), "author Ada", "the chip shows the key and the value")
	expect(await wait_until(func() -> bool: return list.row_count() == 1), "only Ada's commit: %d" % list.row_count())
	expect_eq(list.hash_at(0), _git(repo, ["rev-parse", "HEAD~3"]), "Write the guide")
	# Pasted alone; a known key at a word start only.
	field.set_text("merges:none")
	expect_eq(history.filters(), PackedStringArray(["author:Ada", "merges:none"]), "a pasted filter becomes a chip")
	expect_eq(FilterChips.chip_text(chips.chips()[1]), "No merges", "merges show as words")
	field.set_text("fix: x")
	press("Enter")
	expect_eq(history.filters().size(), 2, "an unknown key stays text")
	expect_eq(field.text(), "fix: x", "the text is kept")
	field.set_text("")
	# Pasted: the filters become chips, the rest stays text.
	field.set_text("since:2000-01-01 guide")
	expect_eq(history.filters(), PackedStringArray(["author:Ada", "merges:none", "since:2000-01-01"]),
			"a paste's filters become chips")
	expect_eq(field.text(), "guide", "the rest stays text")
	expect(await wait_until(func() -> bool: return list.row_count() == 1 and history.status_text() == "1"),
			"the text and the filters narrow together: %s" % history.status_text())
	field.set_text("")
	# A chip's body goes back into the field to be edited.
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	chips.chips()[0].gui_input.emit(click)
	expect_eq(field.text(), "author:Ada", "the chip's token is in the field")
	expect(not field.text_box().has_selection(), "ready to edit, nothing selected")
	expect_eq(history.filters(), PackedStringArray(["merges:none", "since:2000-01-01"]), "and out of the chips")
	press("Enter")
	expect_eq(history.filters().size(), 3, "Enter on a typed filter puts it back as a chip")
	expect_eq(field.text(), "", "and empties the field")
	# The + and Add search filter… open the kinds menu; a kind types its key.
	chips.add_button().pressed.emit()
	expect(history.filter_menu().visible, "the + opens the kinds menu")
	expect_eq(history.filter_menu().item_count, 7, "seven kinds, Leave out file or folder last")
	history.filter_menu().hide()
	expect(Actions.get_action(&"history.add_filter") != null, "Add search filter… is an action")
	expect(Actions.run_action(&"history.add_filter"), "it runs")
	expect(history.filter_menu().visible, "and opens the kinds menu")
	history.filter_menu().id_pressed.emit(3)
	history.filter_menu().hide()
	expect_eq(field.text(), "on:", "a kind types its key")
	expect(await wait_until(func() -> bool: return completion.tokens().has("on:main")), "the branches are offered: %s" % completion.tokens())
	expect_eq(FilterChips.icon_for("on", "v1", "tag"), &"GitTag", "a tag shows a tag icon")
	expect(chips.ref_kind.is_valid(), "and the chips ask History what a ref is")
	expect_eq(String(chips.ref_kind.call("main")), "", "a branch is no tag")
	field.set_text("")
	press("Escape")
	expect(history.filters().is_empty(), "Escape clears every chip")
	# Enter picks the current row while a filter is typed; on plain text only
	# after Down moved it.
	history.start_filter("path")
	await _type_keys("src/a")
	expect(await wait_until(func() -> bool: return completion.tokens().has("path:src/app/")), "the folder is offered: %s" % completion.tokens())
	press("Enter")
	expect_eq(history.paths(), PackedStringArray(["src/app/"]), "Enter picks the offered folder, not the word typed")
	press("Backspace")
	await _type_keys("src/a")
	expect(await wait_until(func() -> bool: return completion.tokens().size() > 1), "a plain word is completed too: %s" % completion.tokens())
	press("Enter")
	expect(history.filters().is_empty(), "Enter on a plain word is the field's")
	expect_eq(field.text(), "src/a", "the word stays")
	press("Down")
	var second: String = String(completion.current()["token"])
	press("Enter")
	expect_eq(history.filters(), PackedStringArray([second]), "after Down it picks the row")
	press("Backspace")
	expect(await wait_until(func() -> bool: return list.row_count() == 5), "without a search every commit is listed")
	expect_eq(field.options_badge().count, 0, "no badge without a search")
	expect(not field.options_button().button_pressed, "nor a pressed options button")
	field.clear_filters()
	expect(Core.history_only_matches(), "clearing the field keeps Show on Matches")
	expect_eq(options.value("show"), "matches", "and the options say so")

	# Nothing matches: the empty list says why and offers Show all.
	var selected: String = String(history.selected_commit()["hash"])
	field.set_text("no-such-words")
	expect(await wait_until(func() -> bool: return list.row_count() == 0 and history.empty_text() == "No matches"),
			"an empty list says No matches: %s" % history.empty_text())
	var pane_width: float = history.left_pane().size.x
	field.set_text("on:no-such-branch-with-a-long-name")
	var unknown: String = "No branch or tag no-such-branch-with-a-long-name"
	expect(await wait_until(func() -> bool: return history.empty_text() == unknown), "or the name on: doesn't know: %s" % history.empty_text())
	expect_eq(history.status_text(), unknown, "and so does the field")
	await get_tree().process_frame
	await get_tree().process_frame
	expect_eq(history.left_pane().size.x, pane_width, "cut there, so the list's pane keeps its width")
	expect_eq(field.count_label().tooltip_text, unknown, "with all of it in the tooltip")
	expect(history.empty_state().press("Show all"), "Show all is there")
	expect(not Core.history_only_matches(), "it shows every commit again")
	expect(await wait_until(func() -> bool: return list.row_count() == 5 and history.empty_text().is_empty()), "which are listed: %d" % list.row_count())
	expect(await wait_until(func() -> bool: return history.status_text() == unknown), "the field still says it")
	field.set_text("on:main")
	expect(await wait_until(func() -> bool: return history.status_text().ends_with("/5")), "another on: finds commits: %s" % history.status_text())
	press("Escape")
	press("Escape")
	expect(history.filters().is_empty(), "the chips are cleared")
	list.select_only(session.graph_find_commit(selected))
	Actions.run_action(&"history.show_matches")

	# History of a file or folder.
	expect_eq(FolderHistory.parents("src/app/main.gd"), PackedStringArray(["src/app/", "src/"]), "a file's folders, innermost first")
	var source: Callable = FolderHistory.file_source
	FolderHistory.file_source = func() -> String: return "src/app/main.gd"
	var submenu: Dictionary = FolderHistory.submenu()
	expect_eq(String(submenu["text"]), "History of", "the submenu is History of")
	expect_eq(submenu["icon"], &"History", "with History's icon")
	var entries: Array = (submenu["fill"] as Callable).call()
	var labels: PackedStringArray = PackedStringArray()
	for entry: Dictionary in entries:
		labels.append(String(entry["label"]))
	expect_eq(labels, PackedStringArray(["main.gd", "src/app/", "src/"]), "the file first, then its folders")
	expect_eq(entries[0]["icon"], &"TextFile", "the file has a file icon")
	FolderHistory.file_source = func() -> String: return ""
	expect((FolderHistory.submenu()["fill"] as Callable).call().is_empty(), "nothing without a file")
	FolderHistory.file_source = source
	FolderHistory.request("src/app/main.gd")
	expect_eq(history.paths(), PackedStringArray(["src/app/main.gd"]), "History of a file searches the file")
	expect(await wait_until(func() -> bool: return list.row_count() == 2), "the file's two commits are listed: %d" % list.row_count())
	FolderHistory.request("src/")
	expect_eq(history.paths(), PackedStringArray(["src/"]), "History of a folder searches the folder")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "the commits that touched src/ are listed: %d" % list.row_count())
	var label: PathLabel = PathLabel.new()
	label.path_links = true
	add_child(label)
	label.path = "src/app/main.gd"
	label.size = Vector2(600.0, 24.0)
	await get_tree().process_frame
	expect_eq(label.link_at(1.0), "src/", "the path's first folder is a link")
	expect_eq(label.link_at(label.full_width() - 1.0), "src/app/main.gd", "the file name links to the file")
	expect_eq(label.link_at(label.full_width() + 1.0), "", "nothing past the path")
	label.size.x = label.full_width() - 4.0
	expect_eq(label.link_at(1.0), "src/", "a path cut short keeps its folders' links")
	expect_eq(label.link_at(label.drawn_width() - 2.0), "src/app/main.gd", "and the file's")
	_check_path_widths(label)
	label.queue_free()
	await _check_header_links(history)

	# History of… asks for a path: the placeholder says so until one is added.
	expect(Actions.run_action(&"history.folder_history"), "History of… runs")
	expect_eq(Actions.get_action(&"history.folder_history").label, "History of…", "it is called History of…")
	expect(history.path_entry(), "the field waits for a path")
	expect_eq(field.text_box().placeholder_text, "File or folder…", "the placeholder asks for a file or folder")
	field.set_text("docs/guide.md")
	press("Tab")
	expect(not history.path_entry(), "adding a path ends it")
	expect_eq(field.text_box().placeholder_text, "Search commits", "the placeholder is back")
	expect(Actions.run_action(&"history.folder_history"), "History of… runs again")
	expect(history.path_entry(), "the field waits again")
	list.grab_focus()
	expect(await wait_until(func() -> bool: return not history.path_entry()), "leaving the field ends it")
	expect_eq(field.text_box().placeholder_text, "Search commits", "and the placeholder is back")
	FolderHistory.request("src/")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "src/ again: %d" % list.row_count())

	# Show All from the options: the whole graph, the folder's commits highlighted.
	(options.control("show") as SegmentedControl).choice_button("all").pressed.emit()
	expect(not Core.history_only_matches(), "the options' All is saved")
	expect_eq(field.options_badge().count, 0, "the badge goes")
	expect(await wait_until(func() -> bool: return list.row_count() == 5), "every commit is listed again")
	expect(await wait_until(func() -> bool: return history.status_text().ends_with("/3")), "the three matches are counted: %s" % history.status_text())

	# Folder history leaves Show alone: it highlights a folder's commits.
	FolderHistory.request("src/app/")
	expect_eq(history.paths(), PackedStringArray(["src/app/"]), "Folder history searches the folder")
	expect(not Core.history_only_matches(), "Show stays on All")
	expect(await wait_until(func() -> bool: return history.status_text().ends_with("/2")), "the folder's two commits are highlighted: %s" % history.status_text())
	expect_eq(list.row_count(), 5, "among every commit")
	main.queue_free()


## What a path label draws: all of a path that just fits, however short its
## folder; a narrower one cuts the folder first, then drops it.
func _check_path_widths(label: PathLabel) -> void:
	label.path = "src/payment.gd"
	label.size.x = 600.0
	var folder: float = label.folder_width()
	var whole: float = label.drawn_width()
	label.size.x = label.full_width()
	expect(label.fits() and folder > 0.0, "the label is exactly as wide as the path")
	expect_eq(label.folder_width(), folder, "a short folder is drawn when the path just fits")
	expect_eq([label.link_at(1.0), label.link_at(folder + 1.0), label.link_at(whole - 1.0)],
			["src/", "src/", "src/payment.gd"], "its links are where it is drawn")
	label.mark_size = Vector2(8.0, 8.0)
	label.mark = AppTheme.icon(&"Files")
	label.size.x = label.full_width() + 12.0
	expect_eq(label.drawn_width(), whole, "the mark follows the whole path")
	label.mark = null
	label.path = "src/interface/components/payment.gd"
	label.size.x = 600.0
	folder = label.folder_width()
	var name_width: float = label.drawn_width() - folder
	label.size.x = name_width + folder * 0.5
	expect(label.folder_width() > 0.0 and label.folder_width() <= folder * 0.5 + 1.0,
			"a narrow label cuts the folder: %.0f of %.0f" % [label.folder_width(), folder])
	expect_eq(label.link_at(label.folder_width() + name_width - 1.0), label.path, "the whole name after it")
	label.size.x = name_width + 4.0
	expect_eq(label.folder_width(), 0.0, "a really narrow one draws the name alone")
	expect_eq(label.link_at(1.0), label.path, "which is the link")


## The links of a diff header's path: a folder's tooltip and click, the mouse
## coming from the file name, on a path shown whole, cut short and renamed
## (what the clicks do in each view is path_clicks_smoke's).
func _check_header_links(history: HistoryView) -> void:
	expect_eq(FileRowPainter.lead_folders("src/app/", "src/app/main.gd"),
			[PackedStringArray(["src/", "src/"]), PackedStringArray(["app/", "src/app/"])], "each folder is a link")
	expect_eq(FileRowPainter.lead_folders("…c/app/", "src/app/main.gd"),
			[PackedStringArray(["…c/", "src/"]), PackedStringArray(["app/", "src/app/"])], "a cut one stands for all of it")
	expect_eq(FileRowPainter.lead_folders("old/a.gd → src/", "src/b.gd"), [PackedStringArray(["src/", "src/"])],
			"a rename links its new folders alone")
	expect(FileRowPainter.lead_folders("… → ", "src/b.gd").is_empty(), "nothing where no folder shows")
	var panel: DiffPanel = history.details().diff_panel()
	expect(await wait_until(func() -> bool: return panel.shown_path().begins_with("src/")), "a file under src/ is shown")
	var text: RichTextLabel = panel._path
	await get_tree().process_frame
	await get_tree().process_frame
	var clicked: Array[String] = []
	var links: DiffPanel = DiffPanel.of(panel.view())
	for connection: Dictionary in links.path_clicked.get_connections():
		links.path_clicked.disconnect(connection["callable"] as Callable)
	links.path_clicked.connect(func(path: String, _label: Control, _rect: Rect2) -> void: clicked.append(path))
	var origin: Vector2 = text.global_position + Vector2(0.0, text.size.y * 0.5)
	var end: float = float(text.get_content_width()) - 6.0
	# The label finds its hovered link from the OS cursor, so its signals
	# stand in for one.
	text.meta_hover_started.emit("src/")
	expect_eq(text.tooltip_text, tr("Changed files in %s") % "src/", "a hovered folder says what a click opens")
	text.meta_hover_ended.emit("src/")
	expect_eq(text.tooltip_text, panel.shown_path(), "and the path's tooltip comes back")
	_click(origin + Vector2(7.0, 0.0))
	expect_eq(clicked, ["src/"] as Array[String], "a click on it is the folder's")
	expect_eq([panel.link_at(7.0), panel.link_at(end)], ["src/", panel.shown_path()], "as a right click finds them")
	_click(origin + Vector2(end, 0.0))
	expect_eq(clicked.back(), panel.shown_path(), "a click on the file name the file's")


func _click(at: Vector2) -> void:
	for pressed: bool in [true, false]:
		var button: InputEventMouseButton = InputEventMouseButton.new()
		button.button_index = MOUSE_BUTTON_LEFT
		button.pressed = pressed
		button.position = at
		button.global_position = at
		get_viewport().push_input(button)


## Whether a dotted (gap) edge is drawn in the first `rows` rows.
func _has_gap(session: RepoSession, start: int, rows: int) -> bool:
	for row: Dictionary in session.graph_rows(start, rows):
		var segments: PackedInt32Array = row["segments"]
		for i: int in range(0, segments.size(), 4):
			if segments[i] & 4:
				return true
	return false


## Rows newest first: 0 "Polish the app" (src/app/), 1 "Readme",
## 2 "Fix the parser" (src/lib.rs, "widget" in its body), 3 "Write the
## guide" (docs/, by Ada), 4 "Start the app" (src/app/); the rest by Smoke.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_commit(repo, "src/app/main.gd", "1\n", "Start the app")
	_commit(repo, "docs/guide.md", "1\n", "Write the guide", "Ada")
	_commit(repo, "src/lib.rs", "1\n", "Fix the parser\n\nThe widget no longer trips it.")
	_commit(repo, "README.md", "1\n", "Readme")
	_commit(repo, "src/app/main.gd", "2\n", "Polish the app")


func _commit(repo: String, file: String, text: String, message: String, author: String = "Smoke") -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join(file).get_base_dir())
	write_file(repo.path_join(file), text)
	_git(repo, ["add", "."])
	# --author: the smoke run's environment names its own author.
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q",
			"--author=%s <%s@example.com>" % [author, author.to_lower()], "-m", message])


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## Types `text` a key per frame: a field that gains it all in one takes it for
## a paste.
func _type_keys(text: String) -> void:
	for key: String in text:
		type_text(key)
		await get_tree().process_frame
