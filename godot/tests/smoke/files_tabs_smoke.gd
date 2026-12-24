extends SmokeTest
## The Files view in the window (docs/FILES_VIEW.md): opened from the View
## menu's action, a row reached in the tree shown in the preview tab and kept
## with Enter, the filter, a folder's row, the tabs' menu and ▾ list, the
## cards, the text's menu with Find definition, Find uses and Line history,
## an ignored file's reasons whatever the tree shows, a file opened at a commit,
## the version from the picker and lost with its branch (one toast for Files
## and Search), and Close. Builds its own repository. Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const FILES: WorktreeView.View = WorktreeView.View.FILES

var _view: WorktreeView = null
var _files: FilesView = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("files_tabs_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("files-tabs")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	_view = page.active_view()
	_files = _view.files_view()
	expect(await wait_until(func() -> bool: return _view.session.is_ready()), "the repository loads")
	expect(not bool(_view.session.files_info().get("visible", false)), "nothing is listed before the view shows")
	expect(Actions.run_action(&"view.files"), "Files opens")
	expect_eq(_view.view, FILES, "and shows")
	expect(_view.files_button().visible and _view.files_close_button().visible, "with its × in the switch")
	var list: FilesTreeList = _files.list()
	expect(await wait_until(func() -> bool: return list.shown_row_of("notes.txt") >= 0), "the tree lists the files")
	expect_eq(_files.panel().message_text(), "No file open", "nothing is open")
	expect(not _files.tabs().visible, "no tabs either")

	await _check_tree(list)
	await _check_text()
	await _check_tabs()
	await _check_ignored(list)
	await _check_commit(list, repo)
	await _check_version(main, repo)

	expect(Actions.run_action(&"files.close"), "Close files runs")
	expect(not _view.files_button().visible and _view.view != FILES, "Files leaves the switch")
	expect(_view.session.files_tabs().is_empty() and _files.is_working(), "its tabs and version are forgotten")
	expect(not bool(_view.session.files_info()["visible"]), "nothing is read off screen")
	main.queue_free()
	await get_tree().process_frame


## Folders, the preview tab, a kept tab, the filter and the menus of rows.
func _check_tree(list: FilesTreeList) -> void:
	list.grab_focus()
	list.select_only(list.shown_row_of("src"))
	expect(_files.current_path().is_empty(), "a folder opens nothing")
	press("Right")
	expect(await wait_until(func() -> bool: return list.shown_row_of("src/main.gd") >= 0), "Right opens src")
	list.context_menu_requested.emit(list.shown_row_of("src"), Vector2(4.0, 4.0))
	expect_eq(_items(), PackedStringArray(["Open in", "Copy path", "Commit history", "Search in files",
			"Collapse all folders"]), "a folder's menu")
	_files.menu().hide()
	list.select_only(list.shown_row_of("src/main.gd"))
	expect(await _shows("src/main.gd"), "a row reached shows its file")
	expect(bool(_files.current_tab()["preview"]), "in the preview tab")
	list.select_only(list.shown_row_of("notes.txt"))
	expect(await _shows("notes.txt"), "the next one")
	expect_eq(_files.tabs().shown_tabs().size(), 1, "in the same tab")
	list.context_menu_requested.emit(list.cursor, Vector2(4.0, 4.0))
	expect(_items().has("Show changes"), "a changed file offers its changes: %s" % [_items()])
	expect_eq(Actions.disabled_reason(&"file_history.open"), "Not committed yet", "a new file has no history")
	_files.menu().hide()
	press("Enter")
	expect(not bool(_files.current_tab()["preview"]), "Enter keeps it")
	_files.field().set_text("util")
	expect(await wait_until(func() -> bool: return list.row_count() == 2), "the filter lists util.gd in its folder")
	_files.field().submitted.emit(false)
	expect(await _shows("src/util.gd"), "Enter in the filter opens the first match")
	_files.field().set_text("nothing-here")
	expect(await wait_until(func() -> bool: return _files.empty_state().visible), "no match says so")
	_files.field().set_text("")
	expect(await wait_until(func() -> bool: return list.path_at(list.cursor) == "src/util.gd"),
			"cleared, the tree is back on the file shown")
	_files.open_file("src/main.gd", true)
	expect(await _shows("src/main.gd"), "a file kept at once")


## The text's menu, a definition, its uses and Line history, and the
## Markdown preview.
func _check_text() -> void:
	var text: DiffView = _files.panel().view()
	expect_eq(text.line(0).get("text", ""), "extends Node", "the text shows")
	text.grab_focus()
	text.select_only(3)
	text.context_menu_requested.emit(3, Vector2(4.0, 4.0))
	expect_eq(_items(), PackedStringArray(["Copy", "Select all", "Find definition", "Find uses",
			"File history", "Line history", "History of", "Open in", "Show in file manager"]), "the text's menu")
	_files.menu().hide()
	expect(Actions.run_action(&"diff.find"), "Find in file opens")
	expect(text.find.is_open(), "over the text")
	text.find.close()
	expect(Actions.run_action(&"line_history.open"), "Line history opens")
	var lines: LineHistoryTab = _view.line_history_tab(FILES)
	expect(lines != null, "in the panel under the file")
	expect(await wait_until(func() -> bool: return (lines.info().get("count", 0) as int) > 0),
			"with the line's commits: %s" % [lines.info()])
	_view.find_definition({"name": "helper", "path": "src/main.gd", "source": "", "line": 4, "column": 1})
	expect(await wait_until(func() -> bool: return not _view.definition_row().is_empty()), "Find definition finds one")
	expect_eq(String(_view.definition_row().get("path", "")), "src/util.gd", "where it is")
	_files.open_file("README.md", false)
	expect(await _shows("README.md"), "a Markdown file opens")
	expect(_files.panel().can_cycle_mode(), "it has Text and Preview")


## Two files of one name, the tabs' menu, the ▾ list and the cards.
func _check_tabs() -> void:
	_files.open_file("src/ui/main.gd", true)
	expect(await _shows("src/ui/main.gd"), "another main.gd opens")
	var tabs: FileTabs = _files.tabs()
	for tab: Dictionary in tabs.shown_tabs():
		if String(tab["path"]) == "src/ui/main.gd":
			expect_eq(String(tab["folder"]), "ui", "its tab names its folder")
	tabs.menu_requested.emit(int(_files.current_tab()["id"]), Vector2(4.0, 4.0))
	expect_eq(_items(), PackedStringArray(["Open in", "Show in file manager", "Copy path",
			"File history", "Commit history", "Close", "Close others", "Close tabs to the right", "Close all"]), "a kept tab's menu")
	_files.menu().hide()
	for index: int in 12:
		_files.open_file("many/file_with_a_long_name_%02d.txt" % index, true)
	expect(await _shows("many/file_with_a_long_name_11.txt"), "twelve more files open")
	expect(tabs.overflows() and tabs.list_button().visible, "the tabs overflow into the ▾")
	tabs.open_list()
	expect_eq(tabs.popover().rows().row_count(), tabs.shown_tabs().size(), "which lists every open file")
	tabs.popover().hide()
	expect(Actions.run_action(&"files.close_others"), "Close others runs")
	expect_eq(tabs.shown_tabs().size(), 1, "one tab stays")
	expect(not tabs.list_button().visible, "without the ▾")
	_files.open_file("data.bin", false)
	expect(await wait_until(func() -> bool: return _files.panel().message_text().begins_with("Binary")),
			"a binary file shows its card: %s" % _files.panel().message_text())
	_files.open_file("empty.txt", false)
	expect(await wait_until(func() -> bool: return _files.panel().message_text() == "Empty file"), "an empty one too")


## An ignored file has no history, also while a filter or its closed folder
## hides its row.
func _check_ignored(list: FilesTreeList) -> void:
	_files.open_file("logs/x.log", false)
	expect(await _shows("logs/x.log"), "an ignored file opens")
	expect(await wait_until(func() -> bool: return list.shown_row_of("logs/x.log") >= 0), "its row shows")
	expect_eq(Actions.disabled_reason(&"file_history.open"), "Ignored by git", "it has no history")
	_files.field().set_text("util")
	expect(await wait_until(func() -> bool: return list.shown_row_of("logs/x.log") < 0), "the filter hides it")
	expect_eq(Actions.disabled_reason(&"file_history.open"), "Ignored by git", "it still has none")
	_files.field().set_text("")
	expect(await wait_until(func() -> bool: return list.shown_row_of("logs/x.log") >= 0), "it is back")
	list.set_group_open(list.shown_row_of("logs"), false)
	expect(list.shown_row_of("logs/x.log") < 0, "its folder closes over it")
	expect_eq(Actions.disabled_reason(&"file_history.open"), "Ignored by git", "and still none")
	_files.panel().view().select_only(0)
	expect_eq(Actions.disabled_reason(&"line_history.open"), "Ignored by git", "nor do its lines")


## A file at a commit's hash, which git resolves in a job: the tree goes to it.
func _check_commit(list: FilesTreeList, repo: String) -> void:
	_files.open_file("README.md", false)
	expect(await _shows("README.md"), "a file at the top")
	list.set_folders_open(false)
	expect(list.shown_row_of("src/ui/main.gd") < 0, "every folder is closed")
	var oid: String = _git(repo, ["rev-parse", "HEAD"])
	_view.open_in_files("src/ui/main.gd", oid)
	expect(await wait_until(func() -> bool: return _view.version_question() != null), "the question opens")
	expect(_view.version_question() != null, "asking first, with files open")
	_view.version_question().submit()
	expect(await _shows("src/ui/main.gd"), "a file opens at a commit")
	expect_eq(_files.version(), oid, "in that commit")
	expect(await wait_until(func() -> bool: return list.path_at(list.cursor) == "src/ui/main.gd"),
			"the tree opens its folders and goes to it: %s" % list.path_at(list.cursor))
	_files.set_version("")
	expect(await wait_until(func() -> bool: return _files.is_working()), "back on the working copy")


## A branch from the picker, then deleted while Files and Search read it.
func _check_version(main: Main, repo: String) -> void:
	_files.open_file("notes.txt", false)
	expect(await _shows("notes.txt"), "the new file again")
	expect(Actions.is_enabled(&"view.version"), "Alt+Up works anywhere in Files")
	_files.version_button().version_chosen.emit("refs/heads/topic", "topic")
	expect(await wait_until(func() -> bool: return _files.version() == "refs/heads/topic"), "topic shows")
	expect(await wait_until(func() -> bool: return _files.panel().message_text() == "Not in topic"),
			"a file it lacks says so: %s" % _files.panel().message_text())
	expect(not Actions.is_enabled(&"files.show_ignored"), "Show ignored files is greyed")
	expect_eq(Actions.disabled_reason(&"diff.show_file"), "Not the working copy", "so is the file manager")
	_files.open_file("src/main.gd", false)
	expect(await _shows("src/main.gd"), "a file of topic")
	expect_eq(String(_view.file_history_target()["start"]), "topic", "its history starts there")
	expect_eq(String((_view.search_in_scope() as Dictionary)["oid"]), "refs/heads/topic", "Search in ▸ follows it")
	_files.panel().view().select_only(0)
	expect_eq(String(_view.line_history_target()["source"]), _files.version_oid(), "Line history reads its commit")
	_view.open_search("helper", _view.search_in_scope())
	expect(await wait_until(func() -> bool: return _view.search().has_matches()), "Search reads topic too")
	var before: int = _toasts(main, "topic is gone")
	_git(repo, ["branch", "-D", "topic"])
	_view.session.refresh()
	expect(await wait_until(func() -> bool: return _view.search().searched_rev().is_empty()), "Search loses it")
	_view.show_view(FILES)
	expect(await wait_until(func() -> bool: return _files.is_working()), "Files is back on the working copy")
	expect_eq(_toasts(main, "topic is gone") - before, 1, "said once")


## The open menu's items, its submenus' left out.
func _items() -> PackedStringArray:
	var menu: ActionMenu = _files.menu()
	var out: PackedStringArray = PackedStringArray()
	for index: int in menu.item_count:
		if not menu.is_item_separator(index):
			out.append(menu.get_item_text(index))
	return out


func _toasts(main: Main, title: String) -> int:
	return "|".join(main.toasts().toast_texts()).count(title)


## Waits until the file at `path` is read and shown.
func _shows(path: String) -> bool:
	return await wait_until(func() -> bool:
		return _files.current_path() == path and not String(_files.info()["kind"]).is_empty() \
				and _files.panel().shown_path() == path)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("src/ui"))
	DirAccess.make_dir_recursive_absolute(repo.path_join("many"))
	_git(repo, ["init", "-q", "-b", "main"])
	_write(repo, "src/main.gd", "extends Node\n\nfunc _ready() -> void:\n\thelper()\n")
	_write(repo, "src/util.gd", "func helper() -> void:\n\tpass\n")
	_write(repo, "src/ui/main.gd", "extends Control\n")
	_write(repo, "README.md", "# Title\n\nSome text.\n")
	for index: int in 12:
		_write(repo, "many/file_with_a_long_name_%02d.txt" % index, "%d\n" % index)
	var file: FileAccess = FileAccess.open(repo.path_join("data.bin"), FileAccess.WRITE)
	file.store_buffer(PackedByteArray([0, 1, 2, 3, 0, 255]))
	file.close()
	_write(repo, "empty.txt", "")
	_write(repo, ".gitignore", "logs/\n")
	DirAccess.make_dir_recursive_absolute(repo.path_join("logs"))
	_write(repo, "logs/x.log", "log\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "Files"])
	_git(repo, ["branch", "topic"])
	_write(repo, "notes.txt", "new\n")


func _write(repo: String, path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _git(repo: String, args: Array) -> String:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", repo, "-c", "user.name=Smoke", "-c", "user.email=s@example.com"])
	all.append_array(PackedStringArray(args))
	expect(OS.execute("git", all, output, true) == 0, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
	return String(output[0]).strip_edges() if not output.is_empty() else ""
