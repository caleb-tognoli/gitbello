extends SmokeTest
## The lists' view options (docs/UX.md, "File lists as a tree"): Show
## (List / Tree) on top of Changes' filter popover and not counted in its
## badge (filters are), Compare's filter field and the commit and shelf
## files headers with Show and Diff (One file / All files), each choice
## running its action (saved, in step with the palette's), and the header
## menus without the view toggles: the cards' Collapse / Expand all in All
## files mode, the folders' while a list is a tree, none in one-file mode as
## a list, never a separator at either end. Builds its own repository: `topic` changes src/a.txt over
## `main`, a shelf holds src/b.txt, and top.txt is changed. Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("view_options_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("view-options")
	_build_repo(repo)
	var head: String = _git(repo, ["rev-parse", "HEAD"])

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var loaded: Callable = func() -> bool:
		return session.is_ready() and session.change_index("top.txt") >= 0 and session.shelves().size() == 1
	expect(await wait_until(loaded), "the repository loads")

	# Changes: Show on top of the filters, never counted.
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var filter: FilterField = view.filter_field()
	filter.open_options()
	var popover: OptionsPopover = filter.options_popover()
	expect_eq(popover.ids()[0], "show", "Show comes first")
	expect_eq(popover.value("show"), "list", "List by default")
	(popover.control("show") as SegmentedControl).selected.emit("tree")
	expect(Core.list_tree("changes"), "Tree runs the action, saved")
	expect(Actions.get_action(&"changes.tree").is_checked(), "the action reads checked")
	expect_eq(filter.options_badge().count, 0, "Show puts no badge on the button")
	filter.set_option("new", false)
	expect_eq(filter.options_badge().count, 1, "a filter does: %d" % filter.options_badge().count)
	filter.set_option("new", true)
	popover.hide()
	expect(Actions.run_action(&"changes.tree"), "the palette's toggle runs")
	filter.open_options()
	expect_eq(popover.value("show"), "list", "the popover follows it when it opens")
	popover.hide()

	# The Changes list header's menu: no toggle, the folders' actions while it is a tree.
	view.list_header().context_menu_requested.emit(Vector2(10, 10))
	var ids: Array[StringName] = view.context_menu().action_ids()
	expect_eq(ids, [&"changes.new_group", &"changes.absorb", &"changes.shelve", &"changes.discard"] as Array[StringName], "List")
	_expect_edges(view.context_menu(), "Changes as a list")
	view.context_menu().hide()
	expect(Core.set_list_tree("changes", true), "Tree again")
	view.list_header().context_menu_requested.emit(Vector2(10, 10))
	ids = view.context_menu().action_ids()
	expect_eq(ids, [&"changes.new_group", &"changes.absorb", &"changes.shelve", &"changes.discard", &"tree.collapse_folders",
			&"tree.expand_folders"] as Array[StringName], "Tree: the folders' actions")
	_expect_edges(view.context_menu(), "Changes as a tree")
	view.context_menu().hide()
	expect(Core.set_list_tree("changes", false), "List again")

	# The files headers' items in each mode (one file or All files, list or tree).
	for list: String in ["commit", "compare", "shelf"]:
		for all_files: bool in [false, true]:
			for tree: bool in [false, true]:
				_set_all_files(list, all_files)
				Core.set_list_tree(list, tree)
				var items: Array = _header_items(list)
				var want: Array = []
				if all_files:
					want.append_array([StringName(_prefix(list) + ".collapse_all"), StringName(_prefix(list) + ".expand_all")])
				if all_files and tree:
					want.append(&"")
				if tree:
					want.append_array([&"tree.collapse_folders", &"tree.expand_folders"])
				expect_eq(items, want, "%s, all files %s, tree %s" % [list, all_files, tree])
				print("HEADER MENU %s · %s · %s: %s" % [list, "All files" if all_files else "One file",
						"Tree" if tree else "List", items])
			_set_all_files(list, false)
			Core.set_list_tree(list, false)

	# History's commit files header: Show and Diff.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	details.show_commit(head)
	expect(await wait_until(func() -> bool: return details.file_list().row_count() == 1), "the commit's file lists")
	var header: ListHeader = details.files_header()
	expect(header.options_button().is_visible_in_tree(), "the options button ends the files header")
	header.open_options()
	var commit_popover: OptionsPopover = header.options_popover()
	expect_eq(commit_popover.ids(), PackedStringArray(["show", "diff"]), "Show and Diff")
	(commit_popover.control("show") as SegmentedControl).selected.emit("tree")
	expect(Core.list_tree("commit"), "the commit's tree saves")
	expect(await wait_until(func() -> bool: return details.file_list().row_count() == 2), "src/ and its file")
	(commit_popover.control("show") as SegmentedControl).selected.emit("list")
	expect(not Core.list_tree("commit"), "and back")
	commit_popover.hide()
	header.context_menu_requested.emit(Vector2(10, 10))
	expect(not details.files_header_menu().visible, "one file as a list: no header menu")
	expect(Core.set_list_tree("commit", true), "the commit's tree on")
	header.context_menu_requested.emit(Vector2(10, 10))
	expect(details.files_header_menu().visible, "one file as a tree: a menu")
	expect_eq(details.files_header_menu().action_ids(), [&"tree.collapse_folders", &"tree.expand_folders"] as Array[StringName],
			"only the folders' items")
	_expect_edges(details.files_header_menu(), "the commit's header menu")
	details.files_header_menu().hide()
	expect(Core.set_list_tree("commit", false), "and off")

	# Compare's filter field: Show and Diff.
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()
	worktree.open_compare("main", "topic", false)
	expect(await wait_until(func() -> bool: return compare.file_list().row_count() == 1), "main ⇄ topic lists src/a.txt")
	compare.filter_field().open_options()
	var compare_popover: OptionsPopover = compare.filter_field().options_popover()
	expect_eq(compare_popover.ids(), PackedStringArray(["show", "diff"]), "Compare's Show and Diff")
	(compare_popover.control("diff") as SegmentedControl).selected.emit("all")
	expect(Core.compare_all_files() and compare.all_files(), "Diff: All files turns Compare's on")
	(compare_popover.control("diff") as SegmentedControl).selected.emit("one")
	expect(not Core.compare_all_files(), "and off")
	expect_eq(compare.filter_field().options_badge().count, 0, "no badge")
	compare_popover.hide()

	# The shelf files header: Show and Diff.
	expect(Actions.run_action(&"view.shelves"), "Shelves opens")
	view.shelf_band().select_shelf(String(session.shelves()[0]["oid"]))
	expect(await wait_until(func() -> bool: return view.shelf_files().row_count() == 1), "the shelf's file lists")
	var shelf_header: ListHeader = view.shelf_files_header()
	shelf_header.open_options()
	var shelf_popover: OptionsPopover = shelf_header.options_popover()
	expect_eq(shelf_popover.ids(), PackedStringArray(["show", "diff"]), "the shelf's Show and Diff")
	(shelf_popover.control("show") as SegmentedControl).selected.emit("tree")
	expect(Core.list_tree("shelf"), "the shelf's tree saves")
	expect(await wait_until(func() -> bool: return view.shelf_files().row_count() == 2), "src/ and its file")
	(shelf_popover.control("show") as SegmentedControl).selected.emit("list")
	shelf_popover.hide()
	main.queue_free()


func _header_items(list: String) -> Array:
	match list:
		"commit":
			return Menus.commit_files_header()
		"compare":
			return Menus.compare_files_header()
	return Menus.shelf_files_header()


func _prefix(list: String) -> String:
	return "history" if list == "commit" else list


func _set_all_files(list: String, on: bool) -> void:
	match list:
		"commit":
			Core.set_history_all_files(on)
		"compare":
			Core.set_compare_all_files(on)
		_:
			Core.set_shelf_all_files(on)


## No separator first or last in `menu`.
func _expect_edges(menu: ActionMenu, what: String) -> void:
	expect(menu.item_count > 0 and not menu.is_item_separator(0) and not menu.is_item_separator(menu.item_count - 1),
			"%s starts and ends with an item" % what)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("src"))
	_git(repo, ["init", "-q", "-b", "main"])
	for path: String in ["src/a.txt", "src/b.txt", "top.txt"]:
		write_file(repo.path_join(path), "base\n")
	_commit(repo, "base")
	_git(repo, ["checkout", "-q", "-b", "topic"])
	write_file(repo.path_join("src/a.txt"), "topic\n")
	_commit(repo, "topic")
	write_file(repo.path_join("src/b.txt"), "shelved\n")
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "stash", "push", "-q", "-m", "work"])
	write_file(repo.path_join("top.txt"), "changed\n")


func _commit(repo: String, message: String) -> void:
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", message])


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
