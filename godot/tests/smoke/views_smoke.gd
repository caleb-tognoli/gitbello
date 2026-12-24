extends SmokeTest
## The view switch and the view shown: the switch's layout (pinned views and
## views opened on demand, the ⋯ popover, Pin view and Close view, Alt+number);
## the view chosen following the user across worktrees and tabs; views coming
## back after a restart. One window for the three checks, each named after the
## file it was (read-only on repo-2 and repo-3).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const CHANGES: WorktreeView.View = WorktreeView.View.CHANGES
const HISTORY: WorktreeView.View = WorktreeView.View.HISTORY
const SHELVES: WorktreeView.View = WorktreeView.View.SHELVES
const COMPARE: WorktreeView.View = WorktreeView.View.COMPARE
const FILE: WorktreeView.View = WorktreeView.View.FILE
const SEARCH: WorktreeView.View = WorktreeView.View.SEARCH
const FILES: WorktreeView.View = WorktreeView.View.FILES


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	await _check_view_memory(main, fixtures)
	_fresh_launch()
	await _check_view_restore(main, fixtures)
	_fresh_launch()
	await _check_view_switch(main, fixtures)
	main.queue_free()
	await get_tree().process_frame


## As a fresh launch: History is the view shown last.
func _fresh_launch() -> void:
	Core.set_last_view("history")
	WorktreeView.shared_view = WorktreeView.start_view()


## The Changes | History | Shelves choice follows the user across worktrees
## and repository tabs.
func _check_view_memory(main: Main, fixtures: String) -> void:
	var first: RepoTab = main.open_repo(fixtures.path_join("repo-2"))
	var second: RepoTab = main.open_repo(fixtures.path_join("repo-3"))
	expect(await wait_until(func() -> bool:
		return first.session.is_ready() and second.session.is_ready() and not first.session.shelves().is_empty() \
				and not second.session.shelves().is_empty() and second.worktrees().size() == 2), "both repositories load")
	expect_eq(second.view, WorktreeView.View.HISTORY, "a fresh launch starts on History")

	_show_tab(main, first)
	first.show_view(WorktreeView.View.CHANGES)
	_show_tab(main, second)
	expect_eq(second.view, WorktreeView.View.CHANGES, "another tab shows the view chosen in the last one")

	second.show_view(WorktreeView.View.SHELVES)
	expect(second.show_worktree(fixtures.path_join("repo-3-feature")), "the linked worktree shows")
	expect(second.active_view().worktree_path().ends_with("repo-3-feature"), "it is the feature worktree")
	expect(await wait_until(func() -> bool: return second.view == WorktreeView.View.SHELVES),
			"a newly opened worktree shows Shelves once its shelves are read")

	second.show_view(WorktreeView.View.HISTORY)
	expect(second.select_chip(0), "the main worktree shows again")
	expect_eq(second.view, WorktreeView.View.HISTORY, "the main worktree follows the linked one's choice")
	_show_tab(main, first)
	expect_eq(first.view, WorktreeView.View.HISTORY, "and so does the first tab")

	# A view switched in a hidden worktree does not change the choice.
	second.view_for(fixtures.path_join("repo-3-feature")).show_view(WorktreeView.View.CHANGES)
	expect_eq(WorktreeView.shared_view, WorktreeView.View.HISTORY, "a hidden worktree's switch is not the user's choice")

	# Alt+Page Down/Up go round the shown buttons (no comparison: Compare is
	# skipped), even from the commit list, which uses Page Down itself.
	_show_tab(main, second)
	second.history().commit_list().grab_focus()
	var cursor: int = second.history().commit_list().cursor
	var order: Array[WorktreeView.View] = [WorktreeView.View.SHELVES, WorktreeView.View.CHANGES,
			WorktreeView.View.HISTORY]
	for expected: WorktreeView.View in order:
		press("Alt+PageDown")
		expect_eq(second.view, expected, "Alt+PageDown shows the next view")
	expect_eq(second.history().commit_list().cursor, cursor, "the commit list does not page on Alt+PageDown")
	press("Alt+PageUp")
	expect_eq(second.view, WorktreeView.View.CHANGES, "Alt+PageUp goes back")
	press("Alt+PageUp")
	expect_eq(second.view, WorktreeView.View.SHELVES, "and wraps round to the last shown view")
	for entry: Array in [["Alt+1", WorktreeView.View.CHANGES], ["Alt+2", WorktreeView.View.HISTORY],
			["Alt+3", WorktreeView.View.SHELVES]]:
		press(entry[0])
		expect_eq(second.view, entry[1], "%s picks its view" % entry[0])
	press("Alt+4")
	expect_eq(second.view, WorktreeView.View.SHELVES, "Alt+4 does nothing without a fourth view")
	# Alt+number is the button's place in the switch as it shows: with a
	# comparison open Compare is fourth, and the tooltips and menus say so.
	var shown: WorktreeView = second.active_view()
	expect_eq(Actions.shortcut_label(&"view.shelves"), "Alt+3", "Shelves is third")
	expect(Actions.shortcut_label(&"view.compare").is_empty(), "a hidden view has no number")
	shown.open_compare("HEAD~1", "HEAD", false)
	expect_eq(second.view, WorktreeView.View.COMPARE, "a comparison opens")
	expect_eq(Actions.shortcut_label(&"view.compare"), "Alt+4", "Compare is fourth")
	expect(shown.compare_button().tooltip_text.contains("Alt+4"),
			"its tooltip says so: %s" % shown.compare_button().tooltip_text)
	press("Alt+3")
	expect_eq(second.view, WorktreeView.View.SHELVES, "Alt+3 is still Shelves")
	press("Alt+4")
	expect_eq(second.view, WorktreeView.View.COMPARE, "Alt+4 shows the comparison")
	Actions.run_action(&"compare.close")
	expect(Actions.shortcut_label(&"view.compare").is_empty(), "closed, Compare has no number again")
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame


## Views come back after a restart, per worktree: the views open on demand
## (Shelves closed by hand stays closed), what Compare, File history, Search
## and Files showed with the selection in them, and the view shown last; a
## request gone stale comes back empty (Search's gone commit and Files' gone
## branch: the working copy); a view not shown since stays saved; Files
## closed saves nothing; closing the tab forgets them.
func _check_view_restore(main: Main, fixtures: String) -> void:
	var repo: String = fixtures.path_join("repo-2")

	var tab: RepoTab = main.open_repo(repo)
	var view: WorktreeView = tab.active_view()
	expect(await wait_until(func() -> bool:
		return view.session.is_ready() and view.is_shown(SHELVES)), "repo-2 loads, Shelves opening on its shelf")

	# Compare: two commits, the oldest focused and its file selected.
	view.open_compare("HEAD~2", "HEAD", false)
	var compare: CompareView = view.compare()
	expect(await wait_until(func() -> bool: return compare.commit_list().row_of(_oid(view, "HEAD~1")) >= 0),
			"the comparison lists its commits")
	compare.focus_commit(_oid(view, "HEAD~1"))
	expect(await wait_until(func() -> bool: return compare.current_file() == "app.txt"),
			"the focused commit's file is selected")
	# File history: the oldest version selected.
	view.open_file_history("app.txt")
	var file_view: FileView = view.file_view()
	expect(await wait_until(func() -> bool:
		var row: int = file_view.version_list().row_of(_oid(view, "HEAD~1"))
		return row >= 0 and file_view.version_list().row_count() > row), "app.txt's history lists Add app")
	var versions: FileHistoryList = file_view.version_list()
	var add_app: int = versions.row_of(_oid(view, "HEAD~1"))
	versions.select_only(add_app)
	expect_eq(String(file_view.current_version().get("oid", "")), _oid(view, "HEAD~1"),
			"Add app is selected (row %d of %d: %s)" % [add_app, versions.row_count(), versions.row_data(add_app)])
	# Its blame's caret on its last line.
	expect(await wait_until(func() -> bool:
		return file_view.blame_view().visible and file_view.blame_view().row_count() > 0), "Add app's blame shows")
	var caret: int = file_view.blame_view().row_count() - 1
	file_view.go_to_line(caret)
	# Search: the untracked file's match selected.
	view.open_search("e")
	var search: SearchView = view.search()
	expect(await wait_until(func() -> bool: return search.has_matches() and _row_of(search, "notes.txt") >= 0),
			"the search lists notes.txt")
	# What a click on the row does.
	search.results().line_selected.emit(search.results().line_at(_row_of(search, "notes.txt")))
	expect(await wait_until(func() -> bool: return String(search.selected_match().get("path", "")) == "notes.txt"),
			"notes.txt's match is selected")
	# Files: two files of a commit open, the first one on its last line.
	var commit: String = _oid(view, "HEAD")
	view.open_in_files("app.txt", commit)
	var files: FilesView = view.files_view()
	expect(await _files_show(files, "app.txt"), "app.txt opens in Files")
	files.keep_tab(int(files.current_tab()["id"]))
	files.panel().view().select_only(files.panel().view().row_count() - 1)
	var files_caret: int = files.panel().view().cursor
	files.open_file("README.md", false)
	expect(await _files_show(files, "README.md"), "README.md opens beside it")
	files.select_tab(int(files.tabs().shown_tabs()[0]["id"]))
	expect(await _files_show(files, "app.txt"), "app.txt again")
	view.close_view(SHELVES)
	expect(not view.is_shown(SHELVES), "Shelves closed by hand")
	view.show_view(FILE)

	# The app quits: every worktree's views are saved.
	main.save_open_views()
	var saved: Dictionary = Core.saved_views(view.session.repo_path())
	expect_eq(Array(saved.get("open", PackedStringArray())).size(), 4, "four views open on demand: %s" % [saved])
	# Closing the tab forgets them; a quit keeps them (put back as it saved).
	main.close_tab(0)
	expect(Core.saved_views(repo).is_empty(), "closing the tab forgets its views")
	Core.set_saved_views(repo, saved)

	# The next launch.
	WorktreeView.shared_view = WorktreeView.start_view()
	tab = main.open_repo(repo)
	view = tab.active_view()
	expect(await wait_until(func() -> bool: return view.session.is_ready() and view.session.shelves().size() > 0),
			"repo-2 loads again")
	await get_tree().process_frame
	expect(view.is_shown(COMPARE) and view.is_shown(FILE) and view.is_shown(SEARCH) and view.is_shown(FILES),
			"Compare, File history, Search and Files are back in the switch")
	expect(not view.is_shown(SHELVES), "Shelves stays closed though the worktree has a shelf")
	expect_eq(view.view, FILE, "the app starts on the view shown last")
	file_view = view.file_view()
	expect(await wait_until(func() -> bool:
		return String(file_view.current_version().get("oid", "")) == _oid(view, "HEAD~1")),
			"File history shows app.txt with Add app selected (saved %s; shown %s, %d rows, loading %s)" % [
				(saved.get("views", {}) as Dictionary).get("file_history", {}), file_view.current_version().get("oid", ""),
				file_view.version_list().row_count(), file_view.is_loading()])
	expect_eq(file_view.shown_path(), "app.txt", "the same file")
	expect(await wait_until(func() -> bool:
		return file_view.blame_view().visible and file_view.blame_view().cursor == caret),
			"the blame's caret is back on line %d (on %d)" % [caret, file_view.blame_view().cursor])
	compare = view.compare()
	expect(not compare.has_comparison(), "Compare loads only once it shows")
	view.show_view(COMPARE)
	expect(await wait_until(func() -> bool:
		return compare.focused_commit() == _oid(view, "HEAD~1") and compare.current_file() == "app.txt"),
			"Compare shows HEAD~2 ⇄ HEAD, Add app focused, app.txt selected")
	var request: Dictionary = compare.shown_request()
	expect_eq([String(request["left"]), String(request["right"])], ["HEAD~2", "HEAD"], "the same sides")
	view.show_view(SEARCH)
	search = view.search()
	expect(await wait_until(func() -> bool: return String(search.selected_match().get("path", "")) == "notes.txt"),
			"Search shows its results with notes.txt's match selected")
	expect_eq(search.field().text(), "e", "the same text")

	# Files, not shown since the restart: another quit keeps it saved.
	var kept: Variant = (saved.get("views", {}) as Dictionary).get("files", {})
	view.save_views()
	expect_eq((Core.saved_views(repo).get("views", {}) as Dictionary).get("files", {}), kept,
			"Files stays saved until it shows")
	files = view.files_view()
	expect(files.tabs().shown_tabs().is_empty(), "it loads only once it shows")
	view.show_view(FILES)
	expect(await _files_show(files, "app.txt"), "Files shows app.txt")
	expect_eq(files.version(), commit, "of the same commit")
	expect_eq(files.tabs().shown_tabs().size(), 2, "with both tabs")
	expect_eq(files.panel().view().cursor, files_caret, "and the caret where it was")

	# Closed, it saves nothing, on demand or pinned.
	view.close_view(FILES)
	expect(not (Core.saved_views(repo).get("views", {}) as Dictionary).has("files") \
			and not (Core.saved_views(repo).get("open", PackedStringArray()) as PackedStringArray).has("files"),
			"closed, Files is not saved: %s" % [Core.saved_views(repo)])
	WorktreeView.set_layout(WorktreeView.view_order(), [CHANGES, HISTORY, FILES] as Array[WorktreeView.View])
	view.open_in_files("app.txt")
	expect(await _files_show(files, "app.txt"), "pinned, it opens a file")
	view.save_views()
	expect((Core.saved_views(repo).get("views", {}) as Dictionary).has("files"), "which is saved")
	view.close_view(FILES)
	view.save_views()
	expect(not (Core.saved_views(repo).get("views", {}) as Dictionary).has("files"),
			"closed and pinned, nothing is: %s" % [Core.saved_views(repo)])
	WorktreeView.set_layout(WorktreeView.view_order(), [CHANGES, HISTORY] as Array[WorktreeView.View])

	# Stale requests come back empty, their tabs still open; the last view
	# not shown in the worktree: its first pinned view.
	main.close_tab(0)
	var gone_files: String = String((kept as Dictionary).get("state", "")).replace(commit, "refs/heads/no-such-branch")
	Core.set_saved_views(repo, {"open": PackedStringArray(["compare", "file_history", "search", "files"]), "views": {
		"compare": {"left": "no-such-branch", "right": "HEAD", "working": "false", "mode": "", "filter": "",
			"focus": "", "file": ""},
		"file_history": {"path": "app.txt", "start": "0123456789abcdef0123456789abcdef01234567",
			"start_name": "gone", "version": ""},
		"search": {"text": "e", "rev": "0123456789abcdef0123456789abcdef01234567", "subject": "gone",
			"path": "", "line": "0"},
		"files": {"state": gone_files},
	}})
	Core.set_last_view("shelves")
	WorktreeView.shared_view = WorktreeView.start_view()
	tab = main.open_repo(repo)
	view = tab.active_view()
	expect(await wait_until(func() -> bool: return view.session.is_ready()), "repo-2 loads a third time")
	await get_tree().process_frame
	expect_eq(view.view, WorktreeView.pinned_views()[0], "Shelves closed here: the first pinned view")
	for which: WorktreeView.View in [COMPARE, FILE, SEARCH, FILES]:
		view.show_view(which)
		expect(view.is_shown(which), "%s is back" % WorktreeView.VIEW_IDS[which])
	compare = view.compare()
	file_view = view.file_view()
	search = view.search()
	expect(await wait_until(func() -> bool:
		return compare.blank_state().visible and not compare.has_comparison()), "a gone side: Compare is empty")
	expect(await wait_until(func() -> bool:
		return file_view.blank_state().visible and not file_view.has_history()), "a gone start: File history is empty")
	expect(await wait_until(func() -> bool:
		return search.is_open() and search.searched_rev().is_empty() and search.field().text() == "e"),
			"a gone commit: Search falls back to the working copy")
	files = view.files_view()
	expect(await wait_until(func() -> bool: return files.is_working() and files.tabs().shown_tabs().size() == 2),
			"a gone branch: Files keeps its tabs on the working copy")
	expect(await _files_show(files, "app.txt"), "and shows the file there")
	view.save_views()
	saved = Core.saved_views(view.session.repo_path())
	var views: Dictionary = saved.get("views", {})
	expect(not views.has("compare") and not views.has("file_history"), "nothing stale is saved again: %s" % [saved])
	expect_eq(String((views.get("search", {}) as Dictionary).get("rev", "-")), "", "Search saved on the working copy")
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame


## The view switch's layout (UX.md View switch): pinned views and views
## opened on demand, the ⋯ popover's rows, eyes, keys and moves, Pin view
## and Close view, empty Compare and File history, dragging tabs, Alt+number
## over the shown tabs and the start view.
func _check_view_switch(main: Main, fixtures: String) -> void:
	var tab: RepoTab = main.open_repo(fixtures.path_join("repo-2"))
	expect(await wait_until(func() -> bool: return tab.session.is_ready() and not tab.session.shelves().is_empty()),
			"the repository loads")
	var view: WorktreeView = tab.active_view()
	expect_eq(WorktreeView.pinned_views(), [CHANGES, HISTORY] as Array[WorktreeView.View],
			"Changes and History are pinned by default")
	expect(await wait_until(func() -> bool: return view.shelves_button().visible),
			"Shelves opens on its own with the repository's shelves")
	expect_eq(view.shown_views(), [CHANGES, HISTORY, SHELVES] as Array[WorktreeView.View],
			"the switch shows the pinned views, then the open ones")
	expect(not view.view_tab(HISTORY).close.visible, "a pinned view has no ×")
	expect(view.view_tab(SHELVES).close.visible, "a view opened on demand has its ×")
	expect(view.manage_button().visible and view.manage_button().get_index() == view.manage_button().get_parent()
			.get_child_count() - 1, "⋯ ends the switch")

	# The popover lists every view, pinned first, with the counts.
	expect(Actions.run_action(&"view.manage"), "Manage views… runs")
	var popover: ViewsPopover = view.views_popover()
	expect(popover != null and popover.visible, "⋯ opens the views popover")
	expect_eq(_labels(popover), PackedStringArray(["Changes", "History", "Files", "Shelves", "Compare", "File history",
			"Search"]), "the popover lists every view in the switch's order")
	expect_eq(popover.pinned_rows(), 2, "two of them pinned")
	expect(int(popover.shown_rows()[3]["count"]) > 0, "Shelves' row counts the shelves")
	expect(bool(popover.shown_rows()[3]["open"]) and not bool(popover.shown_rows()[4]["open"]),
			"the eyes say which on-demand views are in the switch")

	# Space turns Compare's eye on: its tab shows, empty, without switching.
	var list: Control = popover.list()
	for step: int in 3:
		_key(list, KEY_DOWN)
	_key(list, KEY_SPACE)
	expect(view.compare_button().visible, "the eye puts Compare in the switch")
	expect_eq(view.view, HISTORY, "without showing it")
	_key(list, KEY_ENTER)
	expect(not popover.visible, "Enter closes the popover")
	expect_eq(view.view, COMPARE, "and shows the selected view")
	expect(view.compare().blank_state().visible, "an empty Compare shows its empty state")
	expect(Actions.is_enabled(&"branch.compare"), "whose Compare with… can run")

	# Close view takes an on-demand view out of the switch.
	expect(Actions.is_enabled(&"view.close"), "Close view runs on an on-demand view")
	Actions.run_action(&"view.close")
	expect(not view.compare_button().visible, "Close view takes Compare out")
	expect_eq(view.view, HISTORY, "and returns to the view it was opened from")

	# The × of an empty Compare, File history, Search or Files closes it the same way.
	for which: WorktreeView.View in [COMPARE, FILE, SEARCH, FILES] as Array[WorktreeView.View]:
		view.show_view(which)
		var tab_of: ClosableViewTab = view.view_tab(which)
		expect(tab_of.button.visible and tab_of.close.visible, "an empty view opened on demand has its ×")
		tab_of.close.pressed.emit()
		expect(not tab_of.button.visible, "the × takes the empty view %d out" % which)
		expect_eq(view.view, HISTORY, "and returns to the view it was opened from")
	view.show_view(COMPARE)
	view.close_view(COMPARE)

	# Alt+Up three times: Compare above Shelves and Files, then across the line (pinned).
	Actions.run_action(&"view.manage")
	list = popover.list()
	for step: int in 3:
		_key(list, KEY_DOWN)
	_key(list, KEY_UP, true)
	_key(list, KEY_UP, true)
	expect_eq(_labels(popover)[2], "Compare", "Alt+Up moves a row up")
	_key(list, KEY_UP, true)
	expect_eq(popover.pinned_rows(), 3, "and across the line it pins the view")
	expect_eq(WorktreeView.pinned_views(), [CHANGES, HISTORY, COMPARE] as Array[WorktreeView.View],
			"the layout is saved")
	expect_eq(Core.view_layout()["pinned"], PackedStringArray(["changes", "history", "compare"]),
			"in the config")
	popover.hide()
	expect(view.compare_button().visible and not view.view_tab(COMPARE).close.visible,
			"pinned, Compare is always shown, without ×")
	press("Alt+3")
	expect_eq(view.view, COMPARE, "Alt+3 shows the third tab shown")

	# A pinned Compare's Close ends the comparison and keeps the tab.
	view.open_compare(view.current_side(), "HEAD", false)
	expect(view.compare().has_comparison() and not view.compare().blank_state().visible, "a comparison opens")
	expect(Actions.run_action(&"compare.close"), "Close comparison runs")
	expect(view.compare_button().visible and view.view == COMPARE, "pinned, Compare stays")
	expect(view.compare().blank_state().visible, "with its empty state")
	expect(not Actions.is_enabled(&"view.close"), "Close view has nothing to close on an empty pinned view")

	# Pin view / Unpin view on the current view.
	expect(Actions.run_action(&"view.toggle_pin"), "Unpin view runs")
	expect(not WorktreeView.is_pinned(COMPARE), "Compare is unpinned")
	expect(view.compare_button().visible and view.view_tab(COMPARE).close.visible,
			"shown, it stays open with its ×")
	expect_eq(view.shown_views(), [CHANGES, HISTORY, COMPARE, SHELVES] as Array[WorktreeView.View],
			"after the pinned views, in the switch's order (Compare moved above Shelves)")

	# Dragging a tab moves it among its group only.
	expect(not view._can_drop_on_tab(Vector2.ZERO, {"view_tab": COMPARE}, HISTORY),
			"an open tab does not drop among the pinned ones")
	expect(view._can_drop_on_tab(Vector2.ZERO, {"view_tab": HISTORY}, CHANGES), "a pinned tab drops on another")
	view._drop_on_tab(Vector2.ZERO, {"view_tab": HISTORY}, CHANGES)
	expect_eq(view.shown_views().slice(0, 2), [HISTORY, CHANGES] as Array[WorktreeView.View],
			"dropped before Changes, History comes first")
	press("Alt+1")
	expect_eq(view.view, HISTORY, "Alt+1 follows the new order")

	# The last pinned view stays pinned.
	view.show_view(HISTORY)
	Actions.run_action(&"view.toggle_pin")
	expect_eq(WorktreeView.pinned_views(), [CHANGES] as Array[WorktreeView.View], "History unpinned")
	expect(view.history_button().visible and view.view_tab(HISTORY).close.visible,
			"shown, History stays open with its ×")
	view.show_view(CHANGES)
	expect(not Actions.is_enabled(&"view.toggle_pin"), "the last pinned view cannot be unpinned")
	Actions.run_action(&"view.manage")
	popover.list().call(&"move_row", 0, 3, false)
	expect_eq(WorktreeView.pinned_views(), [CHANGES] as Array[WorktreeView.View],
			"dragging the last pinned row below the line is refused")
	popover.hide()
	view.close_view(HISTORY)
	expect(not view.history_button().visible, "History's × takes it out")
	expect(Actions.is_enabled(&"view.history"), "View → History opens it again")
	Actions.run_action(&"view.history")
	expect(view.history_button().visible and view.view == HISTORY, "History is back, shown")

	# An empty File history: Choose file… lists files only, a pick opens one.
	view.show_view(FILE)
	expect(view.file_view().blank_state().visible, "an empty File history shows its empty state")
	expect(Actions.run_action(&"file_history.choose"), "Choose file… runs")
	var palette: CommandPalette = main.palette()
	expect(palette != null and palette.visible and palette.is_picking_file(), "the palette lists files only")
	if palette != null:
		palette.set_query("README")
		expect(await wait_until(func() -> bool:
			palette.refresh()
			return palette.visible_labels().has("README.md")), "a file matches: %s" % [palette.visible_labels()])
		palette.run_selected()
		expect(await wait_until(func() -> bool: return view.file_view().has_history()), "the pick opens its history")
		expect_eq(view.view, FILE, "in File history")
		expect(not view.file_view().blank_state().visible, "without the empty state")

	# The start view: the one saved last, pinned or not (a worktree that does
	# not show it shows its first pinned view: `_check_view_restore`).
	Core.set_last_view("search")
	expect_eq(WorktreeView.start_view(), SEARCH, "an unpinned last view is where the app starts")
	Core.set_last_view("nothing")
	expect_eq(WorktreeView.start_view(), CHANGES, "an unknown one starts on the first pinned view")
	Core.set_last_view("search")
	WorktreeView.set_layout(WorktreeView.view_order(), [CHANGES, SEARCH] as Array[WorktreeView.View])
	expect_eq(WorktreeView.start_view(), SEARCH, "a pinned last view is where the app starts")
	expect(view.search_button().visible and not view.view_tab(SEARCH).close.visible, "pinned Search shows, without ×")
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame


## Waits until Files has read and shows the file at `path`.
func _files_show(files: FilesView, path: String) -> bool:
	return await wait_until(func() -> bool:
		return files.current_path() == path and files.panel().shown_path() == path \
				and files.panel().view().row_count() > 0 and String(files.info()["kind"]) == "text")


## Selects `page`'s tab, wherever it is.
func _show_tab(main: Main, page: RepoTab) -> void:
	for i: int in main.tab_count():
		if main.page_at(i) == page:
			main.tab_bar().current_tab = i
			return
	expect(false, "%s has a tab" % page.title())


func _oid(view: WorktreeView, rev: String) -> String:
	var out: Array = []
	OS.execute("git", ["-C", view.session.repo_path(), "rev-parse", rev], out)
	return String(out[0]).strip_edges() if not out.is_empty() else ""


## The row of `path`'s first match in Search's results, or -1.
func _row_of(search: SearchView, path: String) -> int:
	var list: SearchResultsList = search.results()
	for row: int in list.row_count():
		var data: Dictionary = list.row_data(row)
		if String(data.get("kind", "")) == "line" and String(data.get("path", "")) == path:
			return row
	return -1


func _labels(popover: ViewsPopover) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Dictionary in popover.shown_rows():
		out.append(String(row["label"]))
	return out


## Sends key `code` (with Alt) to the popover's list.
func _key(list: Control, code: Key, alt: bool = false) -> void:
	var event: InputEventKey = InputEventKey.new()
	event.keycode = code
	event.alt_pressed = alt
	event.pressed = true
	list.call(&"_gui_input", event)
