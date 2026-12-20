extends Node
## Menus on `ActionMenu`, in numbered shots with the menus drawn in:
## each menu bar menu, History's commit menu on HEAD and on an older commit,
## a branch's (with Compare ▸ beside it), the current branch's and a tag's
## menus, a graph label's menu (no title row), a worktree chip's (with Open in ▸, then Branch ▸),
## the Changes list's menu on one file (with Open in ▸, then Search in ▸) and on two (titled "2 files"), the Sync menu,
## Home's row and Add menus, a repository tab's menu (with Open in ▸), Home's tab
## menu, the menu of the empty space after the tabs (Reopen closed tab on, Home's
## tab closed), then the commit menu, the Changes list's menu (with Open in ▸, then
## Search in ▸), the repository tab's and the tab row's menus in the light theme. Every
## menu's items are printed, submenus indented, greyed ones with why.
## With --tree-repo=<dir> (a repository with files in folders, a `topic`
## branch and a shelf, such as the one file_tree_screenshots builds), a
## folder row's menu in each list shown as a tree too: Changes, a commit's
## files, Compare (main ⇄ topic) and the first shelf's files.
## Nothing runs. Pass --repo=<CLI fixture repo-1> --out=<directory> and set
## GITBELLO_CONFIG to a scratch config before launching windowed (read-only
## on the repository).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 60_000

var _out: String = ""
var _tree_repo: String = ""
var _step: int = 1
var _main: Main = null
## Where the next menu was asked to open, in window coordinates: popups of an
## off-screen window are moved onto the screen, so they are drawn in here.
var _anchor: Vector2 = Vector2.ZERO
## A submenu drawn to the right of the next shot's menu (its title), or "".
var _beside: String = ""


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--tree-repo="):
			_tree_repo = arg.trim_prefix("--tree-repo=")
	if repo.is_empty() or _out.is_empty():
		printerr("menus_screenshots: pass --repo=<repo> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	Actions.run_action(&"view.theme_dark")

	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() > 0):
		return
	page.show_view(WorktreeView.View.HISTORY)
	var commits: CommitList = page.history().commit_list()
	if not await _wait(func() -> bool: return commits.row_count() >= 3):
		return

	# The menu bar, menu by menu.
	var bar: AppMenuBar = _main.menu_bar()
	for i: int in bar.get_menu_count():
		var title: String = String(AppMenuBar.MENUS[i][0])
		var popup: ActionMenu = bar.menu(title)
		bar.labels(title)
		_anchor = Vector2(8 + 60 * i, bar.size.y)
		popup.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(_anchor), Vector2i.ZERO))
		await _shot("menu-bar-" + title.to_lower(), popup)
		popup.hide()

	var view: WorktreeView = page.active_view()
	var at: Vector2 = commits.get_screen_position() + Vector2(260, commits.row_height() * 0.5)
	_anchor = commits.get_global_rect().position + Vector2(260, commits.row_height() * 0.5)
	# History: the commit menu on HEAD (Amend shows), then on an older commit.
	commits.select_only(_head_row(commits, session))
	view._on_commit_menu(at)
	await _shot("commit-menu-head", view.context_menu())
	view.close_menu()
	commits.select_only(commits.row_count() - 1)
	view._on_commit_menu(at)
	await _shot("commit-menu-older", view.context_menu())
	view.close_menu()

	# Refs: another branch, the current branch (Delete greyed) and a tag.
	var current: Dictionary = {}
	var other: Dictionary = {}
	for ref: Dictionary in session.branch_refs():
		if String(ref["name"]).begins_with("refs/heads/"):
			var entry: Dictionary = {"type": "branch", "name": String(ref["name"]), "short": String(ref["short_name"]),
				"commit": String(ref["commit"]), "is_head": bool(ref["is_head"]), "upstream": String(ref["upstream"]),
				"worktree": String(ref["worktree"])}
			if bool(ref["is_head"]):
				current = entry
			elif other.is_empty():
				other = entry
	for pair: Array in [["branch-menu", other], ["current-branch-menu", current]]:
		if (pair[1] as Dictionary).is_empty():
			print("menus_screenshots: no %s" % pair[0])
			continue
		_beside = tr("Compare") if pair[0] == "branch-menu" else ""
		view.show_ref_menu(pair[1], at)
		await _shot(String(pair[0]), view.context_menu())
		view.close_menu()
	var tags: Array = session.tags()
	if not tags.is_empty():
		var tag: Dictionary = tags[0]
		view.show_ref_menu({"type": "tag", "name": "refs/tags/" + String(tag["name"]), "short": String(tag["name"]),
			"commit": String(tag["commit"]), "is_head": false, "upstream": ""}, at)
		await _shot("tag-menu", view.context_menu())
		view.close_menu()
	# A graph label: the same menu, without a title row.
	if not other.is_empty():
		view._on_label_menu({"kind": "branch", "name": String(other["name"]), "short": String(other["short"])}, at,
			null)
		await _shot("graph-label-menu", view.context_menu())
		view.close_menu()
	# A worktree chip, with Open in ▸ beside it.
	var worktrees: Array[Dictionary] = page.worktrees()
	if not worktrees.is_empty():
		_beside = tr("Open in")
		page._on_chip_menu(worktrees[0], at)
		await _shot("worktree-menu", view.context_menu())
		view.close_menu()
		# Its Branch ▸: the menu of the branch checked out there.
		_beside = tr("Branch")
		page._on_chip_menu(worktrees[worktrees.size() - 1], at)
		await _shot("worktree-branch-menu", view.context_menu())
		view.close_menu()

	# Changes: the list's menu on the first file.
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	changes.list().select_only(0)
	await get_tree().process_frame
	var list: VirtualList = changes.list()
	await _apps(list.path_at(0))
	_anchor = list.get_global_rect().position + Vector2(120, list.row_height() * 0.5)
	_beside = tr("Open in")
	list.context_menu_requested.emit(0, Vector2(120, list.row_height() * 0.5))
	await _shot("changes-list-menu", changes.context_menu())
	changes.context_menu().hide()
	_beside = tr("Search in")
	list.context_menu_requested.emit(0, Vector2(120, list.row_height() * 0.5))
	await _shot("changes-list-search-in", changes.context_menu())
	changes.context_menu().hide()
	if list.row_count() > 1:
		list._select_range(0, 1, false)
		list.context_menu_requested.emit(0, Vector2(120, list.row_height() * 0.5))
		await _shot("changes-two-files-menu", changes.context_menu())
		changes.context_menu().hide()

	# The Sync ▾ menu.
	var sync_rect: Rect2 = view._sync_button.get_global_rect()
	_anchor = sync_rect.position + Vector2(0.0, sync_rect.size.y)
	view._open_sync_menu()
	await _shot("sync-menu", view._sync_menu)
	view._sync_menu.hide()

	# Home's Add and row menus.
	_main.open_home()
	await get_tree().process_frame
	var home: Home = _main.home()
	if await _wait(func() -> bool: return not home.listed().is_empty()):
		_anchor = home.add_button().get_global_rect().position + Vector2(0.0, home.add_button().size.y)
		home.open_add_menu()
		await _shot("home-add-menu", home.add_menu())
		home.add_menu().hide()
		var row: Control = home.row_for(home.listed()[0])
		var click: InputEventMouseButton = InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_RIGHT
		click.pressed = true
		click.position = Vector2(200, 12)
		_anchor = row.get_global_rect().position + click.position
		row.gui_input.emit(click)
		await _shot("home-row-menu", home.row_menu())
		home.row_menu().hide()

	# The tabs' menus: repo-1's, Home's, and the empty space's after them.
	await _tab_menus(true)

	# A folder row's menu in each list shown as a tree.
	if not _tree_repo.is_empty():
		await _folder_menus(_tree_repo)

	# Light theme: the older commit's menu.
	Actions.run_action(&"view.theme_light")
	_main.open_repo(repo)
	page.show_view(WorktreeView.View.HISTORY)
	await get_tree().process_frame
	commits.select_only(commits.row_count() - 1)
	_anchor = commits.get_global_rect().position + Vector2(260, commits.row_height() * 0.5)
	view._on_commit_menu(at)
	await _shot("commit-menu-light", view.context_menu())
	view.close_menu()
	# And the Changes list's menu with Open in ▸ beside it.
	page.show_view(WorktreeView.View.CHANGES)
	var light_list: VirtualList = page.changes().list()
	light_list.select_only(0)
	await get_tree().process_frame
	await _apps(light_list.path_at(0))
	_anchor = light_list.get_global_rect().position + Vector2(120, light_list.row_height() * 0.5)
	_beside = tr("Open in")
	light_list.context_menu_requested.emit(0, Vector2(120, light_list.row_height() * 0.5))
	await _shot("changes-list-menu-light", page.changes().context_menu())
	page.changes().context_menu().hide()
	_beside = tr("Search in")
	light_list.context_menu_requested.emit(0, Vector2(120, light_list.row_height() * 0.5))
	await _shot("changes-list-search-in-light", page.changes().context_menu())
	page.changes().context_menu().hide()
	await _tab_menus(false)

	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


## A repository tab's menu and the tab row's (with `pages`, Home's tab menu
## first, then Home's tab closed so Reopen closed tab is on), "-light" past
## the dark theme.
func _tab_menus(pages: bool) -> void:
	var suffix: String = "" if pages else "-light"
	var bar: RepoTabBar = _main.tab_bar()
	var menu: ActionMenu = _main.tab_menu()
	await get_tree().process_frame
	var rect: Rect2 = bar.get_tab_rect(0)
	_anchor = bar.get_global_rect().position + rect.position + Vector2(rect.size.x * 0.5, rect.size.y)
	_beside = tr("Open in")
	_main.open_tab_menu(0, _anchor)
	await _shot("repo-tab-menu" + suffix, menu)
	menu.hide()
	if pages:
		var home_tab: int = bar.tab_count - 1
		rect = bar.get_tab_rect(home_tab)
		_anchor = bar.get_global_rect().position + rect.position + Vector2(rect.size.x * 0.5, rect.size.y)
		_main.open_tab_menu(home_tab, _anchor)
		await _shot("home-tab-menu", menu)
		menu.hide()
		_main.close_tab(home_tab)
		await get_tree().process_frame
	var spacer: Control = _main.title_row().tab_caption
	_anchor = spacer.get_global_rect().position + Vector2(40.0, spacer.size.y * 0.5)
	_main.open_tab_row_menu(_anchor)
	await _shot("tab-row-menu" + suffix, menu)
	menu.hide()


## The folder menus of Changes, a commit's files, Compare and a shelf on
## `repo`, with every list shown as a tree for the while.
func _folder_menus(repo: String) -> void:
	for list: String in ["changes", "commit", "compare", "shelf"]:
		Core.set_list_tree(list, true)
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	if await _wait(func() -> bool: return session.is_ready() and session.change_count() > 0 \
			and not session.shelves().is_empty()):
		page.show_view(WorktreeView.View.CHANGES)
		var changes: ChangesView = page.changes()
		await _folder_menu("changes-folder-menu", changes.list(), changes.context_menu())
		page.show_view(WorktreeView.View.HISTORY)
		var details: CommitDetails = page.history().details()
		var output: Array = []
		OS.execute("git", PackedStringArray(["-C", repo, "rev-parse", "HEAD"]), output)
		details.show_commit(String(output[0]).strip_edges() if not output.is_empty() else "")
		await _folder_menu("commit-folder-menu", details.file_list(), details.file_menu())
		var worktree: WorktreeView = page.active_view()
		worktree.open_compare("main", "topic", false)
		var compare: CompareView = worktree.compare()
		await _folder_menu("compare-folder-menu", compare.file_list(), compare.file_menu())
		Actions.run_action(&"compare.close")
		Actions.run_action(&"view.shelves")
		changes.shelf_band().select_shelf(String(session.shelves()[0]["oid"]))
		await _folder_menu("shelf-folder-menu", changes.shelf_files(), changes.context_menu())
		page.show_view(WorktreeView.View.CHANGES)
	for list: String in ["changes", "commit", "compare", "shelf"]:
		Core.set_list_tree(list, false)


## `menu` on `list`'s folder `src` (else its first folder row).
func _folder_menu(file_name: String, list: FoldingFileList, menu: ActionMenu) -> void:
	if not await _wait(func() -> bool: return list.row_count() > 0 and list.is_folder_row(0)):
		return
	var row: int = 0
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		if FoldingFileList.is_folder(data) and String(data["path"]) == "src":
			row = index
	list.select_only(row)
	await get_tree().process_frame
	var at: Vector2 = Vector2(120, list.row_top(row) - list.scroll_offset() + list.row_height() * 0.5)
	_anchor = list.get_global_rect().position + at
	list.context_menu_requested.emit(row, at)
	await _shot(file_name, menu)
	menu.hide()


func _head_row(commits: CommitList, session: RepoSession) -> int:
	var head: String = String(session.status().get("oid", ""))
	for row: int in commits.row_count():
		if commits.hash_at(row) == head:
			return row
	return 0


## Waits for the apps of `path`'s type (Open in ▸) to be looked up.
func _apps(path: String) -> bool:
	Core.request_apps(path)
	return await _wait(func() -> bool: return bool(Core.apps(path).get("loaded", false)))


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("menus_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, with `popup` (a separate window) drawn in where it shows, and
## the menu's items printed.
func _shot(file_name: String, popup: ActionMenu) -> void:
	for frame: int in 20:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(_anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		_print_items(file_name, popup, "")
		var child: ActionMenu = popup.submenu(_beside) if not _beside.is_empty() else null
		if child != null:
			child.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
			for frame: int in 5:
				await get_tree().process_frame
			var sub_image: Image = child.get_texture().get_image()
			child.hide()
			sub_image.convert(image.get_format())
			var at_side: Vector2i = where + Vector2i(menu.get_width() - 4, 0)
			at_side.x = clampi(at_side.x, 0, maxi(0, image.get_width() - sub_image.get_width()))
			image.blit_rect(sub_image, Rect2i(Vector2i.ZERO, sub_image.get_size()), at_side)
		_beside = ""
	elif popup != null:
		printerr("menus_screenshots: %s: the menu did not open" % file_name)
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)


func _print_items(file_name: String, popup: PopupMenu, indent: String) -> void:
	for i: int in popup.item_count:
		if popup.is_item_separator(i):
			print("%s %s──── %s" % [file_name, indent, popup.get_item_text(i)])
			continue
		var line: String = popup.get_item_text(i)
		if popup.is_item_disabled(i):
			line += "  (disabled: %s)" % popup.get_item_tooltip(i)
		print("%s %s%s" % [file_name, indent, line])
		var child: PopupMenu = popup.get_item_submenu_node(i)
		if child != null:
			_print_items(file_name, child, indent + "  ")
