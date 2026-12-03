extends SmokeTest
## History's filter: the text matches whole messages (the details mark a
## match in the body), the options' Show Matches (`history.show_matches`)
## lists only the matches linked by dotted edges with the options badge on
## while searching, paths are chips added with Tab (from the completion list
## or as typed), Backspace and Escape remove them, and Folder history
## searches a folder without changing Show. Builds its own repository in the
## fixtures folder. Skipped without `--fixtures`.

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
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1"), "the body's word matches: %s" % history.status_text())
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
	var completion: PathCompletion = history.path_completion()
	expect(await wait_until(func() -> bool: return completion.visible and completion.paths().has("src/app/")),
			"the list offers the tracked folder: %s" % completion.paths())
	expect_eq(completion.current(), "src/app/", "the closest path is current")
	field.set_text("")
	field.set_text("src/a")
	expect(await wait_until(func() -> bool: return completion.current() == "src/app/"), "offered again")
	press("Tab")
	expect_eq(history.paths(), PackedStringArray(["src/app/"]), "Tab adds the path")
	expect_eq(field.text(), "", "and clears the text")
	expect(not completion.visible, "the list closes")
	expect_eq(history.path_chips().chip().text, "src/app/", "one path shows on its chip")
	expect(await wait_until(func() -> bool: return list.row_count() == 2), "the two commits in src/app/ are listed: %d" % list.row_count())
	expect(_has_gap(session, 0, 2), "the edge over the hidden commits is dotted")

	# A path as typed (no completion), then Backspace and Escape.
	field.set_text("README.md")
	press("Tab")
	expect_eq(history.paths().size(), 2, "the typed path is added")
	expect_eq(history.path_chips().chip().text, "2 paths", "two paths share a counted chip")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "either path's commits are listed: %d" % list.row_count())
	press("Backspace")
	expect_eq(history.paths(), PackedStringArray(["src/app/"]), "Backspace in the empty field removes the last path")
	press("Escape")
	expect(history.paths().is_empty(), "Escape in the empty field clears the paths")
	expect(await wait_until(func() -> bool: return list.row_count() == 5), "without a search every commit is listed")
	expect_eq(field.options_badge().count, 0, "no badge without a search")
	expect(not field.options_button().button_pressed, "nor a pressed options button")
	field.clear_filters()
	expect(Core.history_only_matches(), "clearing the field keeps Show on Matches")
	expect_eq(options.value("show"), "matches", "and the options say so")

	# Folder history.
	expect_eq(FolderHistory.parents("src/app/main.gd"), PackedStringArray(["src/app/", "src/"]), "a file's folders, innermost first")
	FolderHistory.request("src/")
	expect_eq(history.paths(), PackedStringArray(["src/"]), "Folder history searches the folder")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "the commits that touched src/ are listed: %d" % list.row_count())
	var label: PathLabel = PathLabel.new()
	label.folder_links = true
	add_child(label)
	label.path = "src/app/main.gd"
	label.size = Vector2(600.0, 24.0)
	await get_tree().process_frame
	expect_eq(label.folder_at(1.0), "src/", "the path's first folder is a link")
	label.queue_free()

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
## guide" (docs/), 4 "Start the app" (src/app/).
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_commit(repo, "src/app/main.gd", "1\n", "Start the app")
	_commit(repo, "docs/guide.md", "1\n", "Write the guide")
	_commit(repo, "src/lib.rs", "1\n", "Fix the parser\n\nThe widget no longer trips it.")
	_commit(repo, "README.md", "1\n", "Readme")
	_commit(repo, "src/app/main.gd", "2\n", "Polish the app")


func _commit(repo: String, file: String, text: String, message: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join(file).get_base_dir())
	write_file(repo.path_join(file), text)
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
