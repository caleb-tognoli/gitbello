extends Node
## Folded files (docs/FOLDED_FILES.md) in numbered shots, dark then light,
## each list shot with a 2x crop of the list: Changes with closed groups, a
## group open with a folded file selected, a header partly checked (its
## files' page in the diff's place, as in the two lists after), the
## header's menu, a filter opening a group, a commit's files and Compare's;
## then Repository → Folded files… (this repository's group, every
## repository's with one off here and one stored off everywhere), New's ▾
## templates, a group New added with its name ready to type over, a pattern
## being typed, a row's ⋯ menu, the Generated row's ⋯ menu (the repository's
## `.gitattributes` marks `src/proto/*.pb.rs` and `bindings/**`
## `linguist-generated`), Fold file…'s form and the Ignore rules window's Add
## with its ▾ menu; window shots get a 2x crop of the window. On a build
## without the Generated group the marked files just stay unfolded.
## Each shot prints the list's rows or the window's lines. Pass --work=<empty directory> --out=<dir> and launch
## windowed with GITBELLO_CONFIG set to a scratch file (it saves groups
## there and in the library): it builds a repository in <work>.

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
		printerr("folded_files_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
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
	if not await _wait(func() -> bool: return session.is_ready() and session.change_index("src/main.rs") >= 0):
		get_tree().quit(3)
		return
	_setup_groups(session)
	for theme: String in ["dark", "light"]:
		_theme = theme
		Actions.run_action(StringName("view.theme_" + theme))
		await _walk(main, page)
	get_tree().quit(0)


func _walk(main: Main, page: RepoTab) -> void:
	var session: RepoSession = page.session
	page.show_view(WorktreeView.View.CHANGES)
	var changes: ChangesView = page.changes()
	var list: ChangeList = changes.list()
	await _wait(func() -> bool: return list.group_row("Lockfiles") >= 0)
	for group: String in ["Godot metadata", "Generated", "Lockfiles", "Generated and minified"]:
		if list.group_row(group) >= 0:
			list.set_group_open(list.group_row(group), false)
	list.select_only(0)
	await _shot_list("changes-folded", list)

	list.set_group_open(list.group_row("Lockfiles"), true)
	list.select_only(list.group_row("Lockfiles") + 1)
	await _shot_list("group-open", list)

	# A header partly checked: one of its files left out.
	session.pick_files(PackedStringArray(["Cargo.lock"]), false)
	await _wait(func() -> bool: return _pick(list, "Lockfiles") == "partial")
	list.select_only(list.group_row("Lockfiles"))
	await _wait(func() -> bool: return changes.diff_panel().files_text().contains("+"))
	await _shot_list("header-partly-checked", list)
	print("  page: ", changes.diff_panel().files_text())
	session.pick_files(PackedStringArray(["Cargo.lock"]), true)
	await _wait(func() -> bool: return _pick(list, "Lockfiles") == "all")

	list.context_menu_requested.emit(list.cursor, Vector2(40, list.row_top(list.cursor) - list.scroll_offset() + 10))
	await _shot_list("header-menu", list)
	changes.context_menu().hide()
	list.set_group_open(list.group_row("Lockfiles"), false)

	changes.filter_field().set_text("min")
	await _wait(func() -> bool: return list.row_count() > 0 and list.is_group_row(0) and bool(list.row(0).get("open", false)))
	await _shot_list("filter-opens-group", list)
	changes.filter_field().set_text("")
	await _wait(func() -> bool: return list.group_row("Lockfiles") >= 0)

	# A commit's files and Compare.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	details.show_commit(_git_out(session.repo_path(), ["rev-parse", "HEAD"]))
	var files: CommitFileList = details.files()
	await _wait(func() -> bool: return files.group_row("Lockfiles") >= 0)
	files.select_only(0)
	await _shot_list("commit-files", files)
	files.select_only(files.group_row("Lockfiles"))
	await _shot_list("commit-group-page", files)
	print("  page: ", details.diff_panel().files_text())
	var worktree: WorktreeView = page.active_view()
	worktree.open_compare("HEAD~1", "", true)
	var compare_files: CompareFileList = worktree.compare().file_list()
	await _wait(func() -> bool: return compare_files.group_row("Lockfiles") >= 0)
	compare_files.select_only(0)
	await _shot_list("compare-files", compare_files)
	compare_files.select_only(compare_files.group_row("Lockfiles"))
	await _shot_list("compare-group-page", compare_files)
	print("  page: ", worktree.compare().diff_panel().files_text())
	Actions.run_action(&"compare.close")
	page.show_view(WorktreeView.View.CHANGES)

	# The window.
	Actions.run_action(&"repo.folded_files")
	var dialog: FoldedFilesDialog = main.folded_files_dialog()
	await _wait(func() -> bool: return dialog.visible)
	await _shot_window("window", dialog)
	dialog.show_templates("global")
	await _shot_window("window-new-menu", dialog)
	_close_popups(dialog)
	dialog.add_button_of("repo").pressed.emit()
	await _shot_window("window-new-group", dialog)
	dialog.group_rows("repo")[1].name_field().release_focus()
	dialog.group_rows("repo")[1].choose("delete")
	var row: FoldedGroupRow = dialog.group_rows("repo")[0]
	row.start_pattern()
	row.pattern_field().text = "*.tres"
	await _shot_window("window-typing-pattern", dialog)
	row.pattern_field().text = ""
	row.pattern_field().release_focus()
	var global_row: FoldedGroupRow = dialog.group_rows("global")[0]
	global_row.more_button().show_popup()
	await _shot_window("window-row-menu", dialog)
	_close_popups(dialog)
	# Called by name: a build without the Generated group has no such method.
	if dialog.has_method(&"generated_row"):
		var generated: FoldedGroupRow = dialog.call(&"generated_row") as FoldedGroupRow
		if generated != null:
			generated.more_button().show_popup()
			await _shot_window("window-generated-menu", dialog)
			print("  menu: ", generated.menu_labels())
			_close_popups(dialog)
	dialog.hide()

	# Fold file….
	list.select_only(session.change_index("README.md"))
	Actions.run_action(&"folded.fold_file")
	var fold: FoldFileForm = main.fold_file_form()
	await _wait(func() -> bool: return fold.form().visible)
	await _shot("fold-file-form")
	print("  ", fold.choice(), " · ", fold.count_text())
	fold.form().hide()

	# Ignore rules' Add, the same split button, and its ▾.
	Actions.run_action(&"repo.ignore_rules")
	var ignore: IgnoreRulesDialog = main.ignore_rules_dialog()
	await _wait(func() -> bool: return ignore.visible and ignore.sources().size() > 0)
	await _shot("ignore-rules-add")
	_save_crop("ignore-rules-add", _screen_rect(ignore.button("add")).grow(24), 3)
	ignore.press("add_more")
	await _shot("ignore-rules-add-menu")
	ignore.add_popover().hide()
	main.ignore_rules_dialog().hide()


func _setup_groups(session: RepoSession) -> void:
	var templates: Dictionary = {}
	for template: Dictionary in session.folded_templates():
		templates[String(template["name"])] = template
	var unity: Dictionary = (templates["Unity meta files"] as Dictionary).duplicate()
	unity["on"] = false
	var off_here: Dictionary = {"name": "Docs", "patterns": PackedStringArray(["docs/"]), "on": true}
	var global: Array[Dictionary] = [templates["Lockfiles"], templates["Generated and minified"], off_here, unity]
	print("global: ", session.set_global_folded(global))
	var repo: Array[Dictionary] = [templates["Godot metadata"]]
	print("repo: ", session.set_repo_folded(repo, PackedStringArray(["Docs"])))


func _close_popups(dialog: FoldedFilesDialog) -> void:
	dialog.templates_menu().hide()
	for node: Node in dialog.find_children("*", "MenuButton", true, false):
		(node as MenuButton).get_popup().hide()


static func _pick(list: ChangeList, group: String) -> String:
	list.reload_picks()
	return String(list.row(list.group_row(group)).get("pick", ""))


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	for file: String in ["src/main.rs", "Cargo.lock", "project.godot", "scenes/level.tscn", "docs/guide.md"]:
		_write(repo, file, "base\n")
	_write(repo, ".gitattributes", "src/proto/*.pb.rs linguist-generated\nbindings/** linguist-generated\n"
			+ "bindings/README.md -linguist-generated\n*.png binary\n")
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "--allow-empty", "-m", "empty"]))
	_git(repo, ["add", "-A"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", "Start the game"]))
	for file: String in ["src/player.rs", "Cargo.lock", "scenes/level.tscn.import", "scenes/player.gd.uid",
			"web/app.min.js", "src/proto/save.pb.rs", "bindings/godot.rs"]:
		_write(repo, file, "second\n")
	_git(repo, ["add", "-A"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", "Add the player"]))
	for file: String in ["src/main.rs", "src/player.rs", "README.md", "Cargo.lock", "web/package-lock.json",
			"web/app.min.js", "web/app.js.map", "scenes/level.tscn", "scenes/level.tscn.import",
			"scenes/enemy.gd.uid", "docs/guide.md", "src/proto/save.pb.rs", "bindings/godot.rs"]:
		_write(repo, file, "changed\n")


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


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


## Saves `NN-<theme>-<name>.png` after the frame settles.
func _shot(name_text: String) -> Image:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var image: Image = root.get_texture().get_image()
	var path: String = _out.path_join("%02d-%s-%s.png" % [_step, _theme, name_text])
	print("SHOT ", path, " ", image.save_png(path))
	return image


## A shot with a 2x crop of `list`, printing its rows.
func _shot_list(name_text: String, list: FoldingFileList) -> void:
	var image: Image = await _shot(name_text)
	var rect: Rect2i = Rect2i(list.get_global_rect()).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	rect.size.y = mini(rect.size.y, int(list.row_height() * float(list.row_count() + 1)))
	if rect.size.x > 0 and rect.size.y > 0:
		var crop: Image = image.get_region(rect)
		crop.resize(rect.size.x * 2, rect.size.y * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join("%02d-%s-%s-2x.png" % [_step, _theme, name_text]))
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		var mark: String = ">" if index == list.cursor else " "
		if FoldingFileList.is_group(data):
			print("  %s [%s %d %s] %s" % [mark, data["name"], data["count"], "open" if data["open"] else "closed",
					data.get("pick", "")])
		else:
			print("  %s %s%s" % [mark, "    " if data.get("folded", false) else "", data.get("path", "")])


## A shot of the Folded files window with a 2x crop of it, printing its
## lines and each row's badges.
func _shot_window(name_text: String, dialog: FoldedFilesDialog) -> void:
	await _shot(name_text)
	_save_crop(name_text, Rect2i(dialog.position, dialog.size), 2)
	for line: String in dialog.lines():
		print("  ", line)
	for section: String in FoldedFilesDialog.SECTIONS:
		for row: FoldedGroupRow in dialog.group_rows(section):
			print("  ", row.group_name(), ": ", ", ".join(row.badge_texts()))
	if dialog.has_method(&"generated_row"):
		var generated: FoldedGroupRow = dialog.call(&"generated_row") as FoldedGroupRow
		if generated != null:
			print("  ", generated.group_name(), " (fixed): ", ", ".join(generated.badge_texts()))


## Where `control` is in the root window's picture.
func _screen_rect(control: Control) -> Rect2i:
	var at: Vector2i = Vector2i(control.get_global_rect().position)
	var window: Window = control.get_window()
	if window != root:
		at += window.position
	return Rect2i(at, Vector2i(control.size))


## Saves `rect` of the last shot `scale` times larger as `NN-<theme>-<name>-<scale>x.png`.
func _save_crop(name_text: String, rect: Rect2i, scale: int) -> void:
	var image: Image = root.get_texture().get_image()
	var clip: Rect2i = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if clip.size.x <= 0 or clip.size.y <= 0:
		return
	var crop: Image = image.get_region(clip)
	crop.resize(clip.size.x * scale, clip.size.y * scale, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join("%02d-%s-%s-%dx.png" % [_step, _theme, name_text, scale]))
