extends SmokeTest
## New ways into Search (docs/SEARCH.md): Search in ▸ on the file menus
## (Changes, a commit's files, Compare, folder rows, Search's own; not a
## shelf's) and Leave out ▸ in Search's match menu list the file then its
## folders; Search in from Changes searches the working copy with that
## path's chip alone and the text kept, from History that commit, from Search
## its own scope; Leave out adds a `-path:` chip once; Search in files…
## takes the word at the diff's caret when nothing is selected. Builds its
## own repository in the fixtures folder. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("search_in_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("search-in")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.change_index("src/app/main.gd") >= 0),
			"the repository loads")
	var view: WorktreeView = page.active_view()
	var search: SearchView = view.search()

	# Which menus have the submenus.
	expect(_has_submenu(Menus.changed_file(&""), "Search in"), "a changed file's menu has Search in")
	expect(_has_submenu(Menus.file_at_commit(), "Search in"), "a commit's file has it")
	expect(not _has_submenu(Menus.file_at_commit([], false), "Search in"), "a shelf's file has not")
	expect(_has_submenu(Menus.folder("src/"), "Search in"), "a folder row has it")
	expect(not _has_submenu(Menus.folder("src/", [], false, false), "Search in"), "a shelf's folder has not")
	expect(_has_submenu(Menus.search_match(), "Search in") and _has_submenu(Menus.search_match(), "Leave out"),
			"Search's match menu has Search in and Leave out")

	# Their rows: the file, then its folders innermost first.
	var source: Callable = SearchIn.file_source
	SearchIn.file_source = func() -> String: return "src/app/main.gd"
	var submenu: Dictionary = SearchIn.submenu()
	expect_eq(submenu["icon"], &"Search", "Search in has Search's icon")
	expect_eq(_labels(submenu), PackedStringArray(["main.gd", "src/app/", "src/"]), "the file, then its folders")
	expect_eq(_labels(SearchIn.leave_out_submenu()), PackedStringArray(["main.gd", "src/app/", "src/"]),
			"Leave out lists the same")
	expect_eq(_labels(SearchIn.folder_submenu("src/app")), PackedStringArray(["src/app/", "src/"]),
			"a folder row's: the folder, then its parents")
	SearchIn.file_source = func() -> String: return ""
	expect(_labels(SearchIn.submenu()).is_empty(), "nothing without a file")
	SearchIn.file_source = source

	# From Changes: the working copy, that path's chip alone, the text kept.
	view.open_search("main")
	expect(search.add_filter("-path:README.md"), "a chip from before")
	view.show_view(WorktreeView.View.CHANGES)
	SearchIn.request("src/app/")
	expect_eq(view.view, WorktreeView.View.SEARCH, "Search in shows Search")
	expect_eq(search.filters(), PackedStringArray(["path:src/app/"]), "its chip in place of the others")
	expect_eq(search.field().text(), "main", "the text kept")
	expect_eq(search.searched_rev(), "", "the working copy")

	# From History: the commit shown.
	view.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = view.history().details()
	expect(await wait_until(func() -> bool: return not details.commit_oid().is_empty()), "History shows a commit")
	var oid: String = details.commit_oid()
	SearchIn.request("docs/")
	expect_eq(search.searched_rev(), oid, "a commit's file searches that commit")
	expect(search.filter_chips().scope_chip() != null, "with its chip")
	expect_eq(search.filters(), PackedStringArray(["path:docs/"]), "and the folder's")

	# From Search: its own scope kept.
	SearchIn.request("src/")
	expect_eq(search.searched_rev(), oid, "Search's own menu keeps its scope")
	search.open("", {})
	expect_eq(search.searched_rev(), "", "back to the working copy")

	# Leave out: a `-path:` chip, once.
	SearchIn.leave_out("src/app/main.gd")
	expect_eq(search.filters(), PackedStringArray(["path:src/", "-path:src/app/main.gd"]), "Leave out adds a not chip")
	SearchIn.leave_out("src/app/main.gd")
	expect_eq(search.filters().size(), 2, "not twice")

	# Search in files… takes the word at the caret.
	view.show_view(WorktreeView.View.CHANGES)
	expect(view.changes().reveal_path("src/app/main.gd"), "main.gd is selected")
	var diff: DiffView = view.changes().diff_panel().view()
	expect(await wait_until(func() -> bool: return _row_of(diff, "changed main text") >= 0),
			"its diff shows the changed line")
	var row: int = _row_of(diff, "changed main text")
	diff.grab_focus()
	diff.set_text_selection(Vector2i(row, 9), Vector2i(row, 9), false)
	expect_eq(view.selected_line_text(), "main", "the word the caret is in")
	diff.set_text_selection(Vector2i(row, 7), Vector2i(row, 7), false)
	expect_eq(view.selected_line_text(), "changed", "or just after")
	diff.set_text_selection(Vector2i(row, 0), Vector2i(row, 12), false)
	expect_eq(view.selected_line_text(), "changed main", "a selection still wins")
	diff.set_text_selection(Vector2i(row, 10), Vector2i(row, 10), false)
	expect(Actions.run_action(&"search.open"), "Search in files… runs")
	expect_eq(search.field().text(), "main", "with the caret's word")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## The row of `diff` showing `text`, or -1.
func _row_of(diff: DiffView, text: String) -> int:
	for i: int in diff.row_count():
		if diff.line_text(i) == text:
			return i
	return -1


## Whether `ids` (a menu's entries) hold a submenu titled `title`.
func _has_submenu(ids: Array, title: String) -> bool:
	for entry: Variant in ids:
		if entry is Dictionary and String((entry as Dictionary).get("text", "")) == title:
			return true
	return false


## The labels a dynamic submenu fills with.
func _labels(submenu: Dictionary) -> PackedStringArray:
	var labels: PackedStringArray = PackedStringArray()
	for entry: Dictionary in (submenu["fill"] as Callable).call():
		labels.append(String(entry["label"]))
	return labels


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("docs"))
	DirAccess.make_dir_recursive_absolute(repo.path_join("src/app"))
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("README.md"), "readme main\n")
	write_file(repo.path_join("docs/guide.md"), "guide main\n")
	write_file(repo.path_join("src/app/main.gd"), "main text\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "first"])
	write_file(repo.path_join("src/app/main.gd"), "changed main text\n")


## Runs git in `repo`.
static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
