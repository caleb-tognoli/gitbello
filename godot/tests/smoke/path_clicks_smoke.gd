extends SmokeTest
## What the path over a diff does in each view (docs/DIFF_VIEW.md, "The
## path"), clicked and right-clicked for real: Changes, History, Compare and
## Shelves list a folder's changed files in a popover (as a plain list, in one
## file and in All files mode) and open the file in Files, a shelf's new file
## at that shelf; File history goes to a folder's history, Search searches in
## it, Files shows it in the tree; the folder's menu takes its files alone.
## Builds its own repository. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const CHANGES: WorktreeView.View = WorktreeView.View.CHANGES
const HISTORY: WorktreeView.View = WorktreeView.View.HISTORY
const SEARCH: WorktreeView.View = WorktreeView.View.SEARCH
const SHELVES: WorktreeView.View = WorktreeView.View.SHELVES
const FILES: WorktreeView.View = WorktreeView.View.FILES

var _view: WorktreeView = null
var _files: FilesView = null
var _session: RepoSession = null
var _head: String = ""


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("path_clicks_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("path-clicks")
	_build_repo(repo)
	Core.set_list_tree("changes", false)
	# Room for the whole paths.
	get_window().size = Vector2i(1700, 900)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	_view = main.open_repo(repo).active_view()
	_session = _view.session
	_files = _view.files_view()
	expect(await wait_until(func() -> bool:
		return _session.is_ready() and _session.change_index("src/app/a.gd") >= 0), "the repository loads")

	await _check_changes(main)
	await _check_cards()
	await _check_history()
	await _check_compare()
	await _check_file_history()
	await _check_search()
	await _check_files()
	await _check_shelves()
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## The popover of a folder, its keys, a pick and a row's menu; the folder's
## menu on its own files, in a plain list; the file in Files.
func _check_changes(main: Main) -> void:
	_view.show_view(CHANGES)
	var changes: ChangesView = _view.changes()
	changes.reveal_path("src/app/a.gd")
	var panel: DiffPanel = changes.diff_panel()
	expect(await wait_until(func() -> bool: return panel.shown_path() == "src/app/a.gd"), "a.gd's diff shows")
	await _click_link(panel, "src/")
	var popover: FolderPopover = changes.header_paths().popover()
	expect(popover != null and popover.visible, "a click on src/ opens its files")
	if popover == null:
		return
	expect_eq(_listed(popover), PackedStringArray(["src/app/a.gd", "src/app/b.gd", "src/c.gd"]), "all of them")
	expect_eq(panel.shown_path(), "src/app/a.gd", "the diff stays")
	popover.hide()
	await _click_link(panel, "src/app/")
	expect_eq(_listed(popover), PackedStringArray(["src/app/a.gd", "src/app/b.gd"]), "src/app/ has two")
	press("Down", popover)
	press("Enter", popover)
	expect(not popover.visible, "Enter closes it")
	expect(await wait_until(func() -> bool: return panel.shown_path() == "src/app/b.gd"), "and shows the file picked")
	await _click_link(panel, "src/")
	popover.rows().context_menu_requested.emit(2, Vector2(4.0, 4.0))
	await get_tree().process_frame
	expect(not popover.visible and changes.context_menu().visible, "a right click on a row opens a menu")
	expect_eq(changes.current_path(), "src/c.gd", "that file's")
	expect(&"changes.shelve" in changes.context_menu().action_ids(), "the one its row has")
	changes.context_menu().hide()

	expect(await wait_until(func() -> bool: return panel.shown_path() == "src/c.gd"), "c.gd's diff shows")
	changes.reveal_path("src/app/a.gd")
	expect(await wait_until(func() -> bool: return panel.shown_path() == "src/app/a.gd"), "a.gd's diff again")
	await _click_link(panel, "src/app/", MOUSE_BUTTON_RIGHT)
	var menu: ActionMenu = changes.context_menu()
	expect_eq(menu.get_item_text(0), tr("%d files") % 2, "a right click on a folder opens its menu")
	menu.scope.call(func() -> void:
		expect_eq(main.fold_paths(), PackedStringArray(["src/app/a.gd", "src/app/b.gd"]), "on its files alone")
		expect(Actions.is_enabled(&"history.of_path") and Actions.is_enabled(&"search.in_folder"), "and on the folder"))
	expect(menu.press("Relative"), "Copy path ▸ Relative")
	expect(menu.press("Discard…"), "Discard… on a folder without a row")
	var form: FormDialog = changes.discard_form()
	expect(await wait_until(func() -> bool: return form.visible), "asks")
	expect_eq(form.item_texts(), PackedStringArray(["src/app/a.gd", "src/app/b.gd"]), "about its files")
	form.hide()
	await _click_link(panel, "src/app/a.gd", MOUSE_BUTTON_RIGHT)
	expect(&"changes.move_to_new_group" in menu.action_ids(), "a right click on the name opens the file's menu")
	menu.hide()
	await _click_link(panel, "src/app/a.gd")
	expect_eq(_view.view, FILES, "a click on the name opens Files")
	expect(await _shows("src/app/a.gd"), "on the file")
	_files.close()


## A card's links: the same popover, the card left open, a pick scrolls.
func _check_cards() -> void:
	Core.set_changes_all_files(true)
	_view.show_view(CHANGES)
	var changes: ChangesView = _view.changes()
	changes.set_changes_all_files(true)
	changes.reveal_path("src/app/a.gd")
	var stream: DiffStream = changes.changes_stream()
	var file: int = -1
	expect(await wait_until(func() -> bool:
		return stream.panel_of_file(stream.file_of_path("src/app/a.gd")) != null), "a.gd's card shows")
	file = stream.file_of_path("src/app/a.gd")
	await get_tree().process_frame
	await _click_link(stream.panel_of_file(file), "src/app/")
	var popover: FolderPopover = changes.header_paths().popover()
	expect(popover.visible, "a click on a card's folder opens its files")
	expect(not bool(stream.entry(stream.entry_of_file(file)).get("collapsed", false)), "and leaves the card open")
	popover.rows().file_chosen.emit("src/app/b.gd")
	expect_eq(changes.current_path(), "src/app/b.gd", "a pick selects the file")
	expect_eq(stream.selected_file, stream.file_of_path("src/app/b.gd"), "and its card")
	changes.set_changes_all_files(false)
	Core.set_changes_all_files(false)


## A commit's files, and the file in Files as the commit has it.
func _check_history() -> void:
	_view.show_in_history(_head, true, "src/app/a.gd")
	var details: CommitDetails = _view.history().details()
	expect(await wait_until(func() -> bool:
		return details.commit_oid() == _head and details.diff_panel().shown_path() == "src/app/a.gd"), "HEAD's a.gd")
	await _click_link(details.diff_panel(), "src/")
	expect_eq(_listed(details.header_paths().popover()), PackedStringArray(["src/app/a.gd", "src/c.gd"]), "the commit's files")
	details.header_paths().popover().hide()
	await _click_link(details.diff_panel(), "src/", MOUSE_BUTTON_RIGHT)
	expect(details.file_menu().visible and &"search.in_folder" in details.file_menu().action_ids(), "the folder's menu")
	details.file_menu().hide()
	await _click_link(details.diff_panel(), "src/app/a.gd")
	expect(await _shows("src/app/a.gd"), "the name opens the file")
	expect_eq(_files.version(), _head, "at that commit")
	_files.close()


func _check_compare() -> void:
	_view.open_compare("HEAD~1", "main", false)
	var compare: CompareView = _view.compare()
	expect(await wait_until(func() -> bool: return compare.shown_diff_panel().shown_path() == "src/app/a.gd"), "a.gd is compared")
	await _click_link(compare.shown_diff_panel(), "src/")
	expect_eq(_listed(compare.header_paths().popover()), PackedStringArray(["src/app/a.gd", "src/c.gd"]), "Compare's files")
	compare.header_paths().popover().hide()


## A folder's history; the file at the version shown.
func _check_file_history() -> void:
	_view.open_file_history("src/app/a.gd")
	var history: FileView = _view.file_view()
	expect(await wait_until(func() -> bool: return history.version_list().row_count() > 1), "a.gd's history")
	var path: PathLabel = history._path
	expect_eq(path.link_tip("src/app/"), tr("Commit history of %s") % "src/app/", "a folder's tooltip")
	path.path_clicked.emit("src/app/a.gd")
	expect(await _shows("src/app/a.gd"), "the name opens Files")
	_files.close()
	_view.show_view(WorktreeView.View.FILE)
	path.menu_requested.emit("src/app/", Vector2(20.0, 20.0))
	expect(history._version_menu.visible and &"history.of_path" in history._version_menu.action_ids(), "the folder's menu")
	history._version_menu.hide()
	path.path_clicked.emit("src/app/")
	expect_eq(_view.view, HISTORY, "a folder shows its history")


## A folder searched in; the file on the match's line.
func _check_search() -> void:
	_view.open_search("needle", {}, PackedStringArray())
	var search: SearchView = _view.search()
	expect(await wait_until(func() -> bool:
		return String(search.selected_match().get("path", "")) == "src/app/b.gd" \
				and search._path.path == "src/app/b.gd"), "the match is selected")
	expect_eq(search._path.link_tip("src/app/"), tr("Search in %s") % "src/app/", "a folder's tooltip")
	search._path.path_clicked.emit("src/app/")
	expect_eq(search.filters(), PackedStringArray(["path:src/app/"]), "a folder is searched in")
	expect_eq(_view.view, SEARCH, "in Search")
	expect(await wait_until(func() -> bool:
		return String(search.selected_match().get("path", "")) == "src/app/b.gd"), "the match again")
	search._path.path_clicked.emit("src/app/b.gd")
	expect(await _shows("src/app/b.gd"), "the name opens Files")
	expect(await wait_until(func() -> bool: return _files.panel().view().cursor == 1), "on the match's line")


## The tree shows a folder and the file, a filter that hides it cleared; a
## folder opened from another view.
func _check_files() -> void:
	var path: PathLabel = _files.panel().versioned_path().path
	var list: FilesTreeList = _files.list()
	path.path_clicked.emit("src/")
	expect(await wait_until(func() -> bool: return String(list.row(list.cursor).get("path", "")) == "src"),
			"a folder is shown in the tree, once its rows are read")
	expect_eq(_files.current_path(), "src/app/b.gd", "the file stays")
	_files.field().set_text("notes")
	path.path_clicked.emit("src/app/b.gd")
	expect(await wait_until(func() -> bool: return list.path_at(list.cursor) == "src/app/b.gd"), "the file too")
	expect_eq(_files.field().text(), "", "the filter that hid it cleared")
	path.menu_requested.emit("src/", Vector2(20.0, 20.0))
	expect(_files.menu().visible and &"tree.collapse_folders" in _files.menu().action_ids(), "the folder's menu")
	_files.menu().hide()
	_files.close()
	_view.show_view(CHANGES)
	_view.open_in_files("src/app/", _head, 0, "Second")
	expect(await wait_until(func() -> bool:
		return _files.version() == _head and String(list.row(list.cursor).get("path", "")) == "src/app"),
			"a folder opens in the version asked for")
	_files.close()


## A shelf's new file opens in Files as the shelf has it; it leaves the
## version picker alone.
func _check_shelves() -> void:
	expect(_session.shelve(_session.change_paths(0, _session.shown_change_count()), "Parser work") >= 0, "shelve all")
	expect(await wait_until(func() -> bool: return _session.shelves().size() == 1), "the shelf is there")
	_view.show_view(SHELVES)
	var changes: ChangesView = _view.changes()
	var files: ShelfFileList = changes.shelf_files()
	expect(await wait_until(func() -> bool: return files.row_count() == 3), "with three files")
	files.choose_path("src/app/b.gd", true)
	expect(await wait_until(func() -> bool: return changes.diff_panel().shown_path() == "src/app/b.gd"), "b.gd, new there")
	await _click_link(changes.diff_panel(), "src/app/")
	expect_eq(_listed(changes.header_paths().popover()), PackedStringArray(["src/app/a.gd", "src/app/b.gd"]), "the shelf's files")
	changes.header_paths().popover().hide()
	await _click_link(changes.diff_panel(), "src/app/", MOUSE_BUTTON_RIGHT)
	expect(changes.context_menu().visible and not &"search.in_folder" in changes.context_menu().action_ids(),
			"a folder's menu without Search")
	changes.context_menu().hide()
	await _click_link(changes.diff_panel(), "src/app/b.gd")
	expect(await _shows("src/app/b.gd"), "the name opens Files")
	expect(_files.version().begins_with(VersionButton.SHELF), "at the shelf")
	expect_eq(_files.version_subject(), "Parser work", "by its name")
	expect_eq(String(_files.info()["kind"]), "text", "with the new file's text")
	# The file's status can come after its text.
	expect(await wait_until(func() -> bool:
		return Actions.disabled_reason(&"file_history.open") == "Not committed yet"), "which has no history")
	expect_eq(_files.version_button().icon, AppTheme.icon(&"GitShelf"), "under a shelf's icon")


## Clicks `link` of the path over `panel`'s diff.
func _click_link(panel: DiffPanel, link: String, button_index: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	await get_tree().process_frame
	await get_tree().process_frame
	var rect: Rect2 = panel.link_rect(link)
	expect(rect.size.x > 0.0, "%s is a link of %s" % [link, panel.shown_path()])
	var at: Vector2 = panel.path_control().global_position + rect.get_center()
	for pressed: bool in [true, false]:
		var button: InputEventMouseButton = InputEventMouseButton.new()
		button.button_index = button_index
		button.pressed = pressed
		button.position = at
		button.global_position = at
		get_viewport().push_input(button)
	await get_tree().process_frame


## The files a popover lists.
func _listed(popover: FolderPopover) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	if popover != null and popover.visible:
		for index: int in popover.rows().row_count():
			out.append(String(popover.rows().row(index).get("path", "")))
	return out


## Waits until Files has read and shows the file at `path`.
func _shows(path: String) -> bool:
	return await wait_until(func() -> bool:
		return _view.view == FILES and _files.current_path() == path and not String(_files.info()["kind"]).is_empty() \
				and _files.panel().shown_path() == path)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("src/app"))
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	write_file(repo.path_join("src/app/a.gd"), "extends Node\n")
	write_file(repo.path_join("src/c.gd"), "extends Node\n")
	write_file(repo.path_join("notes.md"), "# Notes\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "First"])
	write_file(repo.path_join("src/app/a.gd"), "extends Node\n\nvar one: int = 1\n")
	write_file(repo.path_join("src/c.gd"), "extends Node\n\nvar two: int = 2\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "Second"])
	_head = _git(repo, ["rev-parse", "HEAD"])
	write_file(repo.path_join("src/app/a.gd"), "extends Node\n\nvar one: int = 11\n")
	write_file(repo.path_join("src/c.gd"), "extends Node\n\nvar two: int = 22\n")
	write_file(repo.path_join("src/app/b.gd"), "extends Node\n# needle\n")


func _git(repo: String, args: Array) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", repo])
	all.append_array(PackedStringArray(args))
	expect(OS.execute("git", all, output, true) == 0, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
