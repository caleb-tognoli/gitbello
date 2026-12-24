extends SmokeTest
## Changes as a folder tree (docs/UX.md, "File lists as a tree") on a
## repository built here in the fixtures folder: folder rows with their
## counts, a compacted chain, the tri-state check box and Space on a folder,
## Right / Left / Enter, a click on a folder, a closed folder keeping the cursor,
## the folder empty state, a folder's menu (its files' Shelve…, Discard…, an
## icon on every item) and Discard… on a folder's files, Collapse / Expand all
## folders in the header's menu, the Changes tab's icon following the mode,
## then List again. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("file_tree_changes_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("file-tree-changes")
	_build_repo(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_index("top.txt") >= 0), "the repository loads")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()
	expect_eq(list.row_count(), 6, "six files as a list")
	expect(not list.is_tree(), "List by default")
	var tab: Button = page.active_view().view_tab(WorktreeView.View.CHANGES).button
	expect_eq(tab.icon, AppTheme.icon(&"FileList"), "the Changes tab shows the list icon")
	# A second open tab, to see its icon follow too.
	var other: Button = main.open_repo(fixtures.path_join("repo-2")).active_view().view_tab(WorktreeView.View.CHANGES).button
	main.open_repo(repo)

	expect(Core.set_list_tree("changes", true), "Tree mode saves")
	expect(await wait_until(func() -> bool: return list.row_count() == 11), "the tree's rows: %s" % [describe(list)])
	expect_eq(tab.icon, AppTheme.icon(&"FileTree"), "the Changes tab shows the tree icon")
	expect_eq(other.icon, AppTheme.icon(&"FileTree"), "in every open tab")
	expect_eq(Actions.icon(&"view.changes"), AppTheme.icon(&"FileTree"), "and in the menus and the palette")
	expect_eq(describe(list), [
		"deep/one/two/ (1)", "  x.txt",
		"docs/ (1)", "  readme.md",
		"src/ (3)", "  core/ (1)", "    a.rs", "  ui/ (2)", "    b.gd", "    c.gd",
		"top.txt",
	], "folders first, a compacted chain, names only")
	expect_eq(String(list.row(1).get("name", "")), "x.txt", "a file row carries its name")
	expect_eq(list.path_at(1), "deep/one/two/x.txt", "and its path")
	expect_eq(list.path_at(0), "", "a folder has no path of its own")
	expect(list.is_folder_row(4), "src is a folder row")

	# The check box: all, some or none of the files under a folder.
	session.pick_all(true)
	expect(await wait_until(func() -> bool: return _pick_of(list, 4) == "all"), "every file checked: src is all")
	session.pick_files(PackedStringArray(["src/ui/b.gd"]), false)
	expect(await wait_until(func() -> bool: return _pick_of(list, 4) == "partial"), "one off: src is partial")
	expect_eq(_pick_of(list, 7), "partial", "and so is ui")
	expect_eq(_pick_of(list, 5), "all", "core keeps all")
	list.select_only(7)
	list.toggle_selection()
	expect(await wait_until(func() -> bool: return _pick_of(list, 7) == "all"), "Space on a partial folder checks its files")
	list.toggle_selection()
	expect(await wait_until(func() -> bool: return _pick_of(list, 7) == "none"), "again clears them")
	expect_eq(_pick_of(list, 4), "partial", "its parent shows some")
	expect_eq(int(session.pick_summary()["picked"]), 4, "only ui's two files went")
	session.pick_all(true)

	# Keys: Left closes, Right opens then goes in, Left on a file goes up.
	list.grab_focus()
	list.select_only(7)
	press("Left")
	expect_eq(describe(list)[7], "  ui/ (2) +", "Left closes the folder")
	expect_eq(list.row_count(), 9, "its files are not rows")
	expect_eq(list.cursor, 7, "the cursor stays on it")
	expect_eq(session.change_index("src/ui/b.gd"), -1, "a file in a closed folder has no row")
	expect_eq(list.shown_row_of("src/ui/b.gd"), 7, "the folder row stands for it")
	expect(await wait_until(func() -> bool: return view.diff_panel().files_text().begins_with("src/ui 2 +")),
			"the folder's files show, their lines counted: %s" % view.diff_panel().files_text())
	expect(not view.diff_panel().files_page().manage_button().visible, "without Folded files…")
	press("Right")
	expect_eq(list.row_count(), 11, "Right opens it")
	press("Right")
	expect_eq(list.path_at(list.cursor), "src/ui/b.gd", "Right again goes to its first file")
	press("Left")
	expect_eq(list.cursor, 7, "Left on a file goes to its folder")
	press("Left")
	press("Left")
	expect_eq(list.cursor, 4, "Left on a closed folder goes to its parent")
	press("Enter")
	expect_eq(describe(list), ["deep/one/two/ (1)", "  x.txt", "docs/ (1)", "  readme.md", "src/ (3) +", "top.txt"],
			"Enter closes src, ui stays closed inside")
	press("Enter")
	expect_eq(list.row_count(), 9, "Enter opens src again, ui still closed")
	list.set_group_open(7, true)

	# A click anywhere on a folder selects it and opens or closes it; with
	# Ctrl it only selects.
	var row_rect: Rect2 = Rect2(0.0, list.row_top(5) - list.scroll_offset(), list.content_width(), list.row_height())
	var on_name: Vector2 = Vector2(row_rect.size.x - 20.0, row_rect.get_center().y)
	_click(list, on_name)
	expect_eq(list.row_count(), 10, "a click on the name closes the folder")
	expect_eq(list.cursor, 5, "and selects it")
	_click(list, on_name)
	_click(list, on_name, true)
	expect_eq(list.row_count(), 11, "a double-click opens it once")
	_click(list, on_name, false, true)
	expect_eq(list.row_count(), 11, "Ctrl+click leaves it open")
	list.select_only(5)
	var arrow_x: float = 0.0
	while arrow_x < row_rect.size.x and not list.is_on_arrow(Vector2(arrow_x, list.row_top(5) - list.scroll_offset() + 1.0)):
		arrow_x += 1.0
	expect(arrow_x > 20.0, "the arrow is indented under src: %d" % arrow_x)
	_click(list, Vector2(arrow_x + 2.0, row_rect.get_center().y))
	expect_eq(list.row_count(), 10, "a click on the arrow closes it")
	_click(list, Vector2(arrow_x + 2.0, row_rect.get_center().y))
	expect_eq(list.row_count(), 11, "and opens it")

	# A status change keeps the cursor on its folder.
	list.select_only(7)
	write_file(repo.path_join("src/ui/d.gd"), "d\n")
	session.refresh()
	expect(await wait_until(func() -> bool: return list.row_count() == 12), "a new file joins ui")
	expect_eq(String(list.row(list.cursor).get("path", "")), "src/ui", "the cursor stays on the folder")
	expect(list.is_selected(list.cursor), "still selected")
	expect_eq(int(list.row(list.cursor).get("count", 0)), 3, "which counts it")
	# With nothing selected a refresh selects nothing: on a file, then a folder.
	for index: int in [list.row_count() - 1, 7]:
		list.select_only(index)
		list.clear_selection()
		list.reload()
		expect(list.selected_rows().is_empty(), "a refresh leaves row %d deselected" % index)
		expect_eq(list.cursor, index, "with the cursor on it")

	# A folder's menu: its files' actions, nothing that acts on the whole list.
	list.select_only(4)
	list.context_menu_requested.emit(4, Vector2(4.0, 4.0))
	var labels: PackedStringArray = view.context_menu().labels()
	expect_eq(view.context_menu().get_item_text(0), "4 files", "titled with its count")
	for wanted: String in ["Copy path", "Shelve…", "Discard…", "Fold folder…"]:
		expect(labels.has(wanted), "the folder's menu has %s: %s" % [wanted, labels])
	expect(not labels.has("Collapse all folders") and not labels.has("Expand all folders"),
			"Collapse and Expand all folders are not in it: %s" % labels)
	_expect_icons(view.context_menu())
	expect(view.context_menu().submenu("Open in") != null, "Open in ▸ the folder")
	var history_of: ActionMenu = view.context_menu().submenu("History of")
	expect(history_of != null and history_of.labels() == PackedStringArray(["src/"]),
			"History of ▸ the folder: %s" % (history_of.labels() if history_of != null else PackedStringArray()))
	expect(view.context_menu().submenu("Ignore") != null, "Ignore ▸ the folder's files")

	# Discard… on the folder lists its files.
	var form: FormDialog = view.discard_form()
	expect(view.context_menu().press("Discard…"), "Discard… runs on the folder")
	expect(await wait_until(func() -> bool: return form.visible), "the form opens")
	var texts: PackedStringArray = form.item_texts()
	for path: String in ["src/core/a.rs", "src/ui/b.gd", "src/ui/c.gd", "src/ui/d.gd"]:
		expect(texts.has(path), "the form lists %s: %s" % [path, texts])
	expect(not texts.has("top.txt"), "and nothing outside the folder: %s" % texts)
	form.hide()

	# Collapse all folders / Expand all folders, in the header's menu.
	view.list_header().context_menu_requested.emit(Vector2.ZERO)
	labels = view.context_menu().labels()
	expect(labels.has("Collapse all folders") and labels.has("Expand all folders"), "the header's menu has them: %s" % labels)
	_expect_icons(view.context_menu())
	view.context_menu().hide()
	expect(Actions.run_action(&"tree.collapse_folders"), "Collapse all folders runs")
	expect_eq(describe(list), ["deep/one/two/ (1) +", "docs/ (1) +", "src/ (4) +", "top.txt"], "every folder closes")
	expect_eq(list.cursor, 2, "the cursor goes to the closed folder that holds its folder")
	expect(Actions.run_action(&"tree.expand_folders"), "Expand all folders runs")
	expect_eq(list.row_count(), 12, "every folder opens")

	# Back to a list.
	expect(Core.set_list_tree("changes", false), "List mode saves")
	expect(await wait_until(func() -> bool: return list.row_count() == 7), "a flat list again")
	expect_eq(tab.icon, AppTheme.icon(&"FileList"), "the Changes tab's icon goes back too")
	expect(not list.is_folder_row(0), "no folder rows")
	expect(not Actions.get_action(&"tree.collapse_folders").is_enabled(), "Collapse all folders is greyed in a list")
	main.queue_free()


## Every item of `menu` and its submenus has an icon (the paths of History of
## ▸ and Search in ▸ aside: their submenu's icon says what they do).
func _expect_icons(menu: ActionMenu) -> void:
	for i: int in menu.item_count:
		if not menu.is_item_separator(i):
			expect(menu.get_item_icon(i) != null, "%s has an icon" % menu.get_item_text(i))


## Each row as text: a folder `name/ (count)` (`+` when closed), a file by
## its name (by its path outside a tree), indented two spaces a level.
static func describe(list: FoldingFileList) -> Array[String]:
	var out: Array[String] = []
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		var indent: String = "  ".repeat(int(data.get("depth", 0)))
		if FoldingFileList.is_folder(data):
			out.append("%s%s/ (%d)%s" % [indent, String(data["name"]), int(data["count"]),
					"" if bool(data["open"]) else " +"])
		elif FoldingFileList.is_group(data):
			out.append("[%s %d %s]" % [String(data["name"]), int(data["count"]),
					"open" if bool(data["open"]) else "closed"])
		else:
			out.append(indent + String(data.get("name", data.get("path", ""))))
	return out


## The checkbox state of `row`, read again.
static func _pick_of(list: ChangeList, row: int) -> String:
	list.reload_picks()
	return String(list.row(row).get("pick", ""))


func _click(control: Control, at: Vector2, double: bool = false, ctrl: bool = false) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.double_click = double
	event.ctrl_pressed = ctrl
	event.meta_pressed = ctrl
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = true
	event.position = at
	control._gui_input(event)


func _build_repo(repo: String) -> void:
	for dir: String in ["deep/one/two", "docs", "src/core", "src/ui"]:
		DirAccess.make_dir_recursive_absolute(repo.path_join(dir))
	_git(repo, ["init", "-q", "-b", "main"])
	for path: String in ["deep/one/two/x.txt", "docs/readme.md", "src/core/a.rs", "src/ui/b.gd", "top.txt"]:
		write_file(repo.path_join(path), "base\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	for path: String in ["deep/one/two/x.txt", "docs/readme.md", "src/core/a.rs", "src/ui/b.gd", "top.txt"]:
		write_file(repo.path_join(path), "changed\n")
	write_file(repo.path_join("src/ui/c.gd"), "new\n")


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
