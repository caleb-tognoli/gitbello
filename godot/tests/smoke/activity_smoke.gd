extends SmokeTest
## Activity (docs/ACTIVITY.md): Home's Views tile; the grid (counts, shade
## step, hover card, the Left column), the panel for nothing, a cell, a
## repository, a day and a Left cell; Escape and the arrow keys; the filter;
## Copy; paging weeks; a panel row opening History; Activity alone staying a
## tab. Builds its own repository under the fixtures folder (a commit made now
## by the smoke identity and pushed, a branch never pushed, an uncommitted
## file). Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const SUBJECT: String = "Activity smoke commit"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("activity_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("activity repo")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, PackedStringArray(["init", "-q", "-b", "main"]))
	write_file(repo.path_join("notes.txt"), "one\n")
	_git(repo, PackedStringArray(["add", "notes.txt"]))
	_git(repo, PackedStringArray(["commit", "-q", "-m", SUBJECT]))
	var remote: String = fixtures.path_join("activity remote.git")
	_git(fixtures, PackedStringArray(["init", "-q", "--bare", remote]))
	_git(repo, PackedStringArray(["remote", "add", "origin", remote]))
	_git(repo, PackedStringArray(["push", "-q", "-u", "origin", "main"]))
	# A branch with a commit no remote has: never pushed.
	_git(repo, PackedStringArray(["switch", "-q", "-c", "spike"]))
	write_file(repo.path_join("spike.txt"), "spike
")
	_git(repo, PackedStringArray(["add", "spike.txt"]))
	_git(repo, PackedStringArray(["commit", "-q", "-m", "Spike"]))
	_git(repo, PackedStringArray(["switch", "-q", "main"]))
	var head: String = _git(repo, PackedStringArray(["rev-parse", "HEAD"]))
	expect_eq(head.length(), 40, "the activity repository has a commit")
	write_file(repo.path_join("notes.txt"), "one\ntwo\n")
	Core.library_add(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	while main.tab_bar().tab_count > 0:
		main.close_tab(0)
	await get_tree().process_frame
	expect(main.home_shown(), "no tabs: Home fills the window")

	var copied: Array[String] = []
	var saved_clipboard: Callable = ActivityPage.clipboard
	ActivityPage.clipboard = func(value: String) -> void: copied.append(value)

	# Home's Views tile opens Activity.
	var home: Home = main.home()
	expect(await wait_until(func() -> bool: return home.view_tile(&"activity") != null), "Home has an Activity tile")
	home.filter_field().set_text("activity repo")
	await get_tree().process_frame
	await get_tree().process_frame
	expect(home.view_tile(&"activity") != null and home.view_tile(&"activity").is_visible_in_tree(),
			"Views stay while Home filters repositories")
	home.filter_field().set_text("")
	home.view_tile(&"activity").pressed.emit()
	await get_tree().process_frame
	var activity: ActivityPage = main.activity()
	expect(main.has_page_tab(&"activity"), "Activity opens as a tab")
	expect(main.shown_node() == activity.get_parent() and activity.is_visible_in_tree(), "the Activity tab is shown")
	expect_eq(main.tab_bar().tab_count, 1, "Activity alone is one tab")
	expect(not main.home_shown(), "Home is not shown under Activity")
	expect(await wait_until(func() -> bool: return _grid_row(activity, repo) != {}),
			"the grid has a row for the repository")
	expect(await wait_until(func() -> bool: return activity.read_count() == Core.library_rows().size()),
			"every library repository is read")
	activity.rebuild()
	var grid: ActivityGrid = activity.grid()
	var mine: Dictionary = _grid_row(activity, repo)
	var today: int = -1
	for day: int in 7:
		if int(mine["days"][day]) > 0:
			today = day
	expect(today >= 0, "today's cell counts the events")
	# Two commits and the spike branch created.
	expect_eq(int(mine["total"]), 3, "the week counts every event: %s" % [mine["days"]])
	expect_eq(int(mine["left"]), 2, "the Left column counts the uncommitted file and the never-pushed branch")
	expect_eq(ActivityGrid.step(int(mine["days"][today])), 2, "three events shade the second step")
	expect(String(mine["tooltips"][today]).contains("2 commits") and String(mine["tooltips"][today]).contains("1 branch created"),
			"the cell's hover card names its counts: %s" % mine["tooltips"][today])
	expect(activity.title_text().contains("–"), "the title names the week: %s" % activity.title_text())

	# Nothing picked: the week's summary and everything left behind.
	expect_eq(int(grid.pick()["kind"]), ActivityGrid.Pick.NONE, "nothing is picked at first")
	expect_eq(activity.panel_title(), "This week", "the panel sums up the week")
	var left: Array[String] = []
	for row: Dictionary in activity.shown_rows():
		if Paths.same(String(row["repo"]), repo):
			left.append(String(row["kind"]))
	expect("uncommitted" in left and "never_pushed" in left, "the panel lists the work left behind: %s" % [left])

	# A cell: that repository's day.
	grid.set_pick(ActivityGrid.Pick.CELL, repo, today)
	expect(activity.panel_title().begins_with("activity repo · "), "a cell's panel names the repository and day")
	var commit_row: Dictionary = _row(activity, repo, SUBJECT)
	expect_eq(String(commit_row.get("branch", "")), "main", "the commit is on main")
	expect_eq(String(commit_row.get("kind", "")), "commit", "the row is a commit")
	var tip: String = (commit_row["button"] as Button).tooltip_text
	expect(tip.begins_with(SUBJECT + "\n") and tip.contains("Committed · main · activity repo"),
			"the row's card names the subject, what, the branch and the repository: %s" % tip)
	expect(activity.panel_summary().contains("2 commits"), "the cell's summary counts: %s" % activity.panel_summary())
	# The repository's week ends with its loose ends; a day lists every repository.
	grid.set_pick(ActivityGrid.Pick.REPO, repo)
	expect(_row(activity, repo, SUBJECT) != {} and activity.shown_rows().back()["section"] == "left",
			"a repository's week ends with what it left behind")
	grid.set_pick(ActivityGrid.Pick.DAY, "", today)
	expect(_row(activity, repo, SUBJECT) != {}, "a day lists the repository's commit")
	grid.set_pick(ActivityGrid.Pick.LEFT, repo)
	expect_eq(activity.shown_rows().size(), 2, "a Left cell lists that repository's loose ends")
	# Keys: Escape picks nothing; an arrow picks a cell again.
	grid.grab_focus()
	press("Escape", grid.get_viewport())
	expect_eq(int(grid.pick()["kind"]), ActivityGrid.Pick.NONE, "Escape goes back to the summary")
	press("Right", grid.get_viewport())
	expect(int(grid.pick()["kind"]) != ActivityGrid.Pick.NONE, "an arrow key picks in the grid")

	# The filter keeps matching events and recounts the cells; no match empties the grid.
	grid.set_pick(ActivityGrid.Pick.CELL, repo, today)
	activity.filter_field().set_text("smoke commit")
	await get_tree().process_frame
	await get_tree().process_frame
	expect_eq(int(_grid_row(activity, repo).get("total", 0)), 1, "the filter recounts the week")
	expect(_row(activity, repo, SUBJECT) != {} and activity.shown_rows().size() == 1,
			"the picked cell keeps only the match")
	activity.filter_field().set_text("no such activity xyz")
	await get_tree().process_frame
	await get_tree().process_frame
	expect(grid.rows().is_empty() and activity.empty_state().visible, "no match empties the grid")
	activity.filter_field().clear_filters()
	await get_tree().process_frame
	await get_tree().process_frame
	expect(_grid_row(activity, repo) != {}, "clearing the filter brings the rows back")

	# Copy copies what the panel shows.
	grid.set_pick(ActivityGrid.Pick.CELL, repo, today)
	var text: String = activity.copy_panel()
	expect_eq(copied.size(), 1, "Copy puts the panel on the clipboard")
	expect(text.begins_with("activity repo · ") and text.contains("- %s (main)" % SUBJECT),
			"the copied text has the title and the commit: %s" % text)
	ActivityPage.clipboard = saved_clipboard

	# Paging: last week has nothing of ours (no event, and the loose ends
	# were last touched this week); this week stays, faded, until it is read.
	var this_week: int = activity.week()
	activity.next_week()
	expect_eq(activity.week(), this_week, "there is no week after this one")
	activity.previous_week()
	expect_eq(activity.week(), this_week - 7 * 86400, "Previous week goes back a week")
	expect(activity.held() and _grid_row(activity, repo) != {}, "this week stays shown while last week is read")
	expect(Core.activity_busy(), "last week's events are being read")
	var kept: Dictionary = Core.activity(repo)
	expect(bool(kept.get("left_read", false)) and not bool(kept.get("events_read", true)),
			"the loose ends are kept; only the events are read again: %s" % [kept.keys()])
	expect(await wait_until(func() -> bool: return not activity.held() and activity.read_count() == Core.library_rows().size()),
			"last week is read")
	activity.rebuild()
	expect_eq(_grid_row(activity, repo), {}, "last week has nothing of ours")
	expect_eq(int(grid.pick()["kind"]), ActivityGrid.Pick.NONE, "another week starts on its summary")
	activity.next_week()
	expect_eq(activity.week(), this_week, "Next week comes back")
	expect(await wait_until(func() -> bool: return int(_grid_row(activity, repo).get("total", 0)) == 3), "this week again")
	activity.rebuild()

	# A panel row opens the commit on History.
	grid.set_pick(ActivityGrid.Pick.CELL, repo, today)
	var button: Button = _row(activity, repo, SUBJECT)["button"]
	button.pressed.emit()
	expect(await wait_until(func() -> bool: return main.tab_count() == 1), "the row opens the repository")
	var page: RepoTab = main.page_at(0)
	expect(main.shown_node() == page, "the repository tab is shown")
	expect(main.has_page_tab(&"activity"), "Activity stays open")
	expect(await wait_until(func() -> bool:
		return page.view == WorktreeView.View.HISTORY \
				and String(page.history().selected_commit().get("hash", "")) == head),
			"History selects the commit")

	# Activity alone stays a tab; reopening it focuses that tab.
	main.close_tab(main.tab_bar().current_tab)
	await get_tree().process_frame
	expect_eq(main.tab_count(), 0, "the repository tab closed")
	expect(main.has_page_tab(&"activity") and main.shown_node() == activity.get_parent(), "Activity alone stays a tab")
	expect(Actions.run_action(&"view.activity"), "View → Activity runs again")
	expect_eq(main.tab_bar().tab_count, 1, "Activity is never opened twice")
	main.close_tab(main.tab_bar().current_tab)
	await get_tree().process_frame
	expect(not main.has_page_tab(&"activity") and main.home_shown(), "closing Activity leaves Home")
	Core.library_remove(repo)
	main.queue_free()
	await get_tree().process_frame


## The shown row of `repo` whose text is `text`, or empty.
func _row(activity: ActivityPage, repo: String, text: String) -> Dictionary:
	for row: Dictionary in activity.shown_rows():
		if Paths.same(String(row["repo"]), repo) and String(row["text"]) == text:
			return row
	return {}


## The grid's row of `repo`, or empty.
func _grid_row(activity: ActivityPage, repo: String) -> Dictionary:
	for row: Dictionary in activity.grid().rows():
		if Paths.same(String(row["repo"]), repo):
			return row
	return {}


## Runs git in `dir` and returns its output, trimmed.
static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
