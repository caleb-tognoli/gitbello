extends SmokeTest
## Views come back after a restart, per worktree: the views open on demand
## (Shelves closed by hand stays closed), what Compare, File history and
## Search showed with the selection in them, and the view shown last; a
## request gone stale comes back empty; closing the tab forgets them
## (read-only on repo-2).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const COMPARE: WorktreeView.View = WorktreeView.View.COMPARE
const FILE: WorktreeView.View = WorktreeView.View.FILE
const SEARCH: WorktreeView.View = WorktreeView.View.SEARCH
const SHELVES: WorktreeView.View = WorktreeView.View.SHELVES


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		return
	var repo: String = fixtures.path_join("repo-2")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame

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
	# Search: the untracked file's match selected.
	view.open_search("e")
	var search: SearchView = view.search()
	expect(await wait_until(func() -> bool: return search.has_matches() and _row_of(search, "notes.txt") >= 0),
			"the search lists notes.txt")
	# What a click on the row does.
	search.results().line_selected.emit(search.results().line_at(_row_of(search, "notes.txt")))
	expect(await wait_until(func() -> bool: return String(search.selected_match().get("path", "")) == "notes.txt"),
			"notes.txt's match is selected")
	view.close_view(SHELVES)
	expect(not view.is_shown(SHELVES), "Shelves closed by hand")
	view.show_view(FILE)

	# The app quits: every worktree's views are saved.
	main.save_open_views()
	var saved: Dictionary = Core.saved_views(view.session.repo_path())
	expect_eq(Array(saved.get("open", PackedStringArray())).size(), 3, "three views open on demand: %s" % [saved])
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
	expect(view.is_shown(COMPARE) and view.is_shown(FILE) and view.is_shown(SEARCH),
			"Compare, File history and Search are back in the switch")
	expect(not view.is_shown(SHELVES), "Shelves stays closed though the worktree has a shelf")
	expect_eq(view.view, FILE, "the app starts on the view shown last")
	file_view = view.file_view()
	expect(await wait_until(func() -> bool:
		return String(file_view.current_version().get("oid", "")) == _oid(view, "HEAD~1")),
			"File history shows app.txt with Add app selected")
	expect_eq(file_view.shown_path(), "app.txt", "the same file")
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

	# Stale requests come back empty, their tabs still open; the last view
	# not shown in the worktree: its first pinned view.
	main.close_tab(0)
	Core.set_saved_views(repo, {"open": PackedStringArray(["compare", "file_history", "search"]), "views": {
		"compare": {"left": "no-such-branch", "right": "HEAD", "working": "false", "mode": "", "filter": "",
			"focus": "", "file": ""},
		"file_history": {"path": "app.txt", "start": "0123456789abcdef0123456789abcdef01234567",
			"start_name": "gone", "version": ""},
		"search": {"text": "e", "rev": "0123456789abcdef0123456789abcdef01234567", "subject": "gone",
			"path": "", "line": "0"},
	}})
	Core.set_last_view("shelves")
	WorktreeView.shared_view = WorktreeView.start_view()
	tab = main.open_repo(repo)
	view = tab.active_view()
	expect(await wait_until(func() -> bool: return view.session.is_ready()), "repo-2 loads a third time")
	await get_tree().process_frame
	expect_eq(view.view, WorktreeView.pinned_views()[0], "Shelves closed here: the first pinned view")
	for which: WorktreeView.View in [COMPARE, FILE, SEARCH]:
		view.show_view(which)
		expect(view.is_shown(which), "%s is back" % WorktreeView.VIEW_IDS[which])
	compare = view.compare()
	file_view = view.file_view()
	search = view.search()
	expect(await wait_until(func() -> bool:
		return compare.blank_state().visible and not compare.has_comparison()), "a gone side: Compare is empty")
	expect(await wait_until(func() -> bool:
		return file_view.blank_state().visible and not file_view.has_history()), "a gone start: File history is empty")
	expect(await wait_until(func() -> bool: return not search.is_open() and search.field().text().is_empty()),
			"a gone commit: Search is empty")
	view.save_views()
	saved = Core.saved_views(view.session.repo_path())
	expect((saved.get("views", {}) as Dictionary).is_empty(), "nothing stale is saved again: %s" % [saved])

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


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
