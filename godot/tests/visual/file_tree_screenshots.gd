extends Node
## File lists as a folder tree (docs/UX.md, "File lists as a tree") in
## numbered shots, dark then light, each with a 2x crop of the list (or of
## the popover or menu with the list): Changes as a tree with a folder
## partly checked and a compacted chain, a folder selected (its files'
## page), a closed folder, the folder's menu (drawn in), Changes' options
## with Show on top; a commit's files as a tree with the files header's
## options, a folder's menu and All files with its cards in the tree's
## order; Compare's with its options and a folder's
## menu (Save as patch…, Restore); a shelf's with its options and a
## folder's menu (Restore files, Discard files); then Changes at the minimum
## window width. Each shot prints the list's rows. Pass --work=<empty dir>
## --out=<dir> and launch windowed with GITBELLO_CONFIG set to a scratch
## file (it saves the lists' tree settings): it builds a repository in
## <work>.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENTITY: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]

var _out: String = ""
var _step: int = 0
var _theme: String = "dark"
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("file_tree_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("game")
	_build_repo(repo)
	root.gui_embed_subwindows = true
	var main: Main = MAIN.instantiate() as Main
	root.add_child(main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var loaded: Callable = func() -> bool:
		return session.is_ready() and session.change_index("src/ui/hud.gd") >= 0 and session.shelves().size() == 1
	if not await _wait(loaded):
		get_tree().quit(3)
		return
	for list: String in ["changes", "commit", "compare", "shelf"]:
		Core.set_list_tree(list, true)
	for theme: String in ["dark", "light"]:
		_theme = theme
		Actions.run_action(StringName("view.theme_" + theme))
		await _walk(page)
	for list: String in ["changes", "commit", "compare", "shelf"]:
		Core.set_list_tree(list, false)
	get_tree().quit(0)


func _walk(page: RepoTab) -> void:
	var session: RepoSession = page.session
	root.size = Vector2i(1280, 760)
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var list: ChangeList = changes.list()
	await _wait(func() -> bool: return list.row_count() > 0 and list.is_folder_row(0))
	list.set_folders_open(true)
	session.pick_all(true)
	session.pick_files(PackedStringArray(["src/ui/menu.gd"]), false)
	await _frames(4)
	list.reload_picks()
	list.select_only(_row_of(list, "src/ui/hud.gd"))
	await _wait_diff(session, "src/ui/hud.gd")
	await _shot_list("changes-tree", list)

	var ui: int = _folder(list, "src/ui")
	list.select_only(ui)
	# The line counts follow the files.
	await _wait(func() -> bool: return changes.diff_panel().files_text().begins_with("src/ui 3 +"))
	await _shot_list("changes-folder", list)
	print("  diff: ", changes.diff_panel().files_text())

	list.set_group_open(_folder(list, "assets/sprites/enemies"), false)
	list.select_only(_folder(list, "assets/sprites/enemies"))
	await _shot_list("changes-closed-folder", list)

	ui = _folder(list, "src/ui")
	list.select_only(ui)
	list.context_menu_requested.emit(ui, Vector2(60, list.row_top(ui) - list.scroll_offset() + 10))
	await _shot_menu("changes-folder-menu", list, changes.context_menu())
	changes.context_menu().hide()

	changes.filter_field().open_options()
	await _shot_popover("changes-options", list, changes.filter_field().options_popover())
	changes.filter_field().options_popover().hide()
	session.pick_all(true)

	# A commit's files.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	details.show_commit(_git_out(session.repo_path(), ["rev-parse", "HEAD"]))
	var files: CommitFileList = details.file_list()
	await _wait(func() -> bool: return files.row_count() > 0 and files.is_folder_row(0))
	files.set_folders_open(true)
	files.select_only(_row_of(files, "src/player.gd"))
	await _shot_list("commit-tree", files)
	details.files_header().open_options()
	await _shot_popover("commit-options", files, details.files_header().options_popover())
	details.files_header().options_popover().hide()
	var src: int = _folder(files, "src")
	files.select_only(src)
	files.context_menu_requested.emit(src, Vector2(60, files.row_top(src) - files.scroll_offset() + 10))
	await _shot_menu("commit-folder-menu", files, details.file_menu())
	details.file_menu().hide()
	# All files: the cards in the tree's order, the folder on its first card.
	Actions.run_action(&"history.all_files")
	await _wait(func() -> bool: return details.all_files() and details.stream().entry_count() > 0)
	await _frames(30)
	files.select_only(_row_of(files, "src/player.gd"))
	await _frames(10)
	files.select_only(_folder(files, "src"))
	await _frames(30)
	await _shot_list("commit-all-files-tree", files)
	var cards: PackedStringArray = []
	for index: int in details.stream().entry_count():
		cards.append(String(details.stream().entry(index).get("path", "")))
	print("  cards: ", cards, " top: ", details.stream().entry(details.stream().top_entry()).get("path", ""))
	Actions.run_action(&"history.all_files")

	# Compare.
	var worktree: WorktreeView = page.active_view()
	var compare: CompareView = worktree.compare()
	worktree.open_compare("main", "topic", false)
	var compare_files: CompareFileList = compare.file_list()
	await _wait(func() -> bool: return compare_files.row_count() > 0 and compare_files.is_folder_row(0))
	compare_files.set_folders_open(true)
	compare_files.select_only(_row_of(compare_files, "src/player.gd"))
	await _shot_list("compare-tree", compare_files)
	compare.filter_field().open_options()
	await _shot_popover("compare-options", compare_files, compare.filter_field().options_popover())
	compare.filter_field().options_popover().hide()
	var compare_ui: int = _folder(compare_files, "src/ui")
	compare_files.select_only(compare_ui)
	compare_files.context_menu_requested.emit(compare_ui,
			Vector2(60, compare_files.row_top(compare_ui) - compare_files.scroll_offset() + 10))
	await _shot_menu("compare-folder-menu", compare_files, compare.file_menu())
	compare.file_menu().hide()
	Actions.run_action(&"compare.close")

	# A shelf's files.
	Actions.run_action(&"view.shelves")
	changes.shelf_band().select_shelf(String(session.shelves()[0]["oid"]))
	var shelf_files: ShelfFileList = changes.shelf_files()
	await _wait(func() -> bool: return shelf_files.row_count() > 0 and shelf_files.is_folder_row(0))
	shelf_files.set_folders_open(true)
	shelf_files.select_only(_row_of(shelf_files, "docs/guide.md"))
	await _wait(func() -> bool: return changes.diff_panel().shown_path() == "docs/guide.md")
	await _shot_list("shelf-tree", shelf_files)
	changes.shelf_files_header().open_options()
	await _shot_popover("shelf-options", shelf_files, changes.shelf_files_header().options_popover())
	changes.shelf_files_header().options_popover().hide()
	var shelved: int = _folder(shelf_files, "src")
	shelf_files.select_only(shelved)
	shelf_files.context_menu_requested.emit(shelved,
			Vector2(60, shelf_files.row_top(shelved) - shelf_files.scroll_offset() + 10))
	await _shot_menu("shelf-folder-menu", shelf_files, changes.context_menu())
	changes.context_menu().hide()

	# The minimum window width.
	page.show_view(WorktreeView.View.CHANGES)
	root.size = Vector2i(root.min_size.x, 760)
	await _wait(func() -> bool: return list.row_count() > 0)
	list.select_only(_row_of(list, "src/ui/hud.gd"))
	await _wait_diff(session, "src/ui/hud.gd")
	await _shot_list("minimum-width", list)
	root.size = Vector2i(1280, 760)


## The repository: `main` with a game's files, `topic` changing some of
## them, a shelf on topic, and changes across nested folders.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	for file: String in ["src/main.gd", "src/player.gd", "src/ui/hud.gd", "src/ui/menu.gd", "docs/guide.md",
			"assets/sprites/enemies/bat.png.import", "assets/sprites/enemies/slime.png.import", "README.md"]:
		_write(repo, file, "base\n")
	_git(repo, ["add", "-A"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", "Start the game"]))
	_git(repo, ["checkout", "-q", "-b", "topic"])
	for file: String in ["src/player.gd", "src/ui/hud.gd", "src/ui/inventory.gd", "docs/guide.md",
			"tools/build/export/presets.cfg", "README.md"]:
		_write(repo, file, "topic\n")
	_git(repo, ["add", "-A"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", "Add the inventory"]))
	for file: String in ["src/main.gd", "src/ui/menu.gd", "docs/guide.md"]:
		_write(repo, file, "shelved\n")
	_git(repo, IDENTITY + PackedStringArray(["stash", "push", "-q", "-m", "Menu tweaks"]))
	for file: String in ["src/main.gd", "src/player.gd", "src/ui/hud.gd", "src/ui/menu.gd", "src/ui/pause.gd",
			"assets/sprites/enemies/bat.png.import", "assets/sprites/enemies/slime.png.import",
			"tools/build/export/presets.cfg", "README.md"]:
		_write(repo, file, "changed\n")


## The row of file `path`, or 0.
static func _row_of(list: FoldingFileList, path: String) -> int:
	for index: int in list.row_count():
		if list.path_at(index) == path:
			return index
	return 0


## The row of folder `path`, or 0.
static func _folder(list: FoldingFileList, path: String) -> int:
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		if FoldingFileList.is_folder(data) and String(data["path"]) == path:
			return index
	return 0


func _write(repo: String, file: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join(file).get_base_dir())
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)


static func _git_out(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


func _wait(condition: Callable, timeout_ms: int = 30_000) -> bool:
	var deadline: int = Time.get_ticks_msec() + timeout_ms
	while Time.get_ticks_msec() < deadline:
		if condition.call():
			return true
		await get_tree().process_frame
	print("TIMEOUT at step ", _step + 1)
	return bool(condition.call())


## Waits until Changes' diff of `path` is loaded, printing its state before.
func _wait_diff(session: RepoSession, path: String) -> void:
	var info: Dictionary = session.diff_info()
	print("  diff before the wait: ", info.get("path", ""), " ", info.get("state", ""))
	var loaded: Callable = func() -> bool:
		var now: Dictionary = session.diff_info()
		return String(now.get("path", "")) == path and String(now.get("state", "")) in ["ready", "error"]
	await _wait(loaded)
	await _frames(4)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


## Saves `NN-<theme>-<name>.png` after the frame settles.
func _shot(name_text: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var image: Image = root.get_texture().get_image()
	var path: String = _out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text])
	print("SHOT ", path, " ", image.save_png(path))


## A shot with a 2x crop of `list`, printing its rows.
func _shot_list(name_text: String, list: FoldingFileList) -> void:
	await _shot(name_text)
	_save_crop(name_text, _rows_rect(list), 2)
	_print_rows(list)


## A shot of an open popover with a 2x crop of it and the list.
func _shot_popover(name_text: String, list: FoldingFileList, popover: OptionsPopover) -> void:
	await _shot(name_text)
	_save_crop(name_text, _rows_rect(list).merge(Rect2i(popover.position, popover.size)), 2)
	print("  options: ", popover.ids(), " show=", popover.value("show"),
			" diff=", popover.value("diff") if popover.ids().has("diff") else "-")


## A shot of an open menu with a 2x crop of it and the list, printing its items.
func _shot_menu(name_text: String, list: FoldingFileList, menu: ActionMenu) -> void:
	await _shot(name_text)
	_save_crop(name_text, _rows_rect(list).merge(Rect2i(menu.position, menu.size)), 2)
	print("  title: ", menu.get_item_text(0))
	print("  items: ", menu.labels(true))


## The list's rows in the root window's picture.
func _rows_rect(list: FoldingFileList) -> Rect2i:
	var rect: Rect2i = Rect2i(list.get_global_rect())
	rect.size.y = mini(rect.size.y, int(list.row_height() * float(list.row_count() + 1)))
	return rect


func _print_rows(list: FoldingFileList) -> void:
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		var mark: String = ">" if index == list.cursor else " "
		var indent: String = "  ".repeat(int(data.get("depth", 0)))
		if FoldingFileList.is_folder(data):
			print("  %s %s%s/ (%d)%s %s" % [mark, indent, data["name"], data["count"],
					"" if data["open"] else " +", data.get("pick", "")])
		elif FoldingFileList.is_group(data):
			print("  %s [%s %d]" % [mark, data["name"], data["count"]])
		else:
			print("  %s %s%s %s" % [mark, indent, data.get("name", data.get("path", "")), data.get("pick", "")])


## Saves `rect` of the last shot `scale` times larger as `NN-<theme>-<name>-<scale>x.png`.
func _save_crop(name_text: String, rect: Rect2i, scale: int) -> void:
	var image: Image = root.get_texture().get_image()
	var clip: Rect2i = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if clip.size.x <= 0 or clip.size.y <= 0:
		return
	var crop: Image = image.get_region(clip)
	crop.resize(clip.size.x * scale, clip.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s-%dx.png" % [_step, _theme, name_text, scale]))
