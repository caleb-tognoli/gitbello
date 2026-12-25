extends Node
## Land in the real app (docs/UX.md, Land), one numbered screenshot per
## step, dark then light: a worktree chip's menu with Land… (drawn in), the
## dialog on a branch that merges at once (2x copies of each dialog), its
## folder kept, its pushed copy going too, the target chip's list (drawn in),
## Squash, a worktree with files not committed (kept, then shelved and
## deleted), a branch with one stacked on it, one that conflicts, a target no
## worktree has, a target whose worktree is in a merge, the toast after Land and delete (2x crop) and the
## target's Changes after a squash. Each shot's line in the log says what the
## dialog shows.
## Builds a repository with a bare remote per theme in `--work` and lands
## worktrees there: an empty throwaway folder only, with `GITBELLO_CONFIG`
## and `GIT_CONFIG_GLOBAL` set to scratch files.
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]

var _main: Main
var _page: RepoTab
var _out: String = ""
var _step: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	# Every frame draws, so a shot's `frame_post_draw` comes when nothing moves.
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
	if _out.is_empty() or work.is_empty() or OS.get_environment("GIT_CONFIG_GLOBAL").is_empty():
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 800)
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		var folder: String = work.path_join(theme)
		_build_repo(folder)
		_page = _main.open_repo(folder.path_join("app"))
		await _until(func() -> bool:
			return _session().is_ready() and _session().worktrees().size() == 8 and _changed("wt-notes") == 3 \
					and String(_worktree("wt-release").get("operation", "")) == "merge" \
					and int(_session().land_info(_path("wt-login")).get("stacked", 0)) == 1)
		await _frames(30)
		await _walk("" if theme == "dark" else "light-")
	Actions.run_action(&"view.theme_dark")
	get_tree().quit(0)


func _walk(prefix: String) -> void:
	var dialog: MergeDialog = _page.ops().merge_dialog()
	await _until(func() -> bool: return not _worktree("wt-search").is_empty())
	_page.strip().worktree_menu_requested.emit(_worktree("wt-search"), Vector2(400, 60))
	await _shot_popup(prefix + "chip-menu", _page.context_menu(), Vector2(400, 60))
	_page.close_menu()

	await _open("wt-search")
	await _shot_dialog(prefix + "clean")
	dialog.set_part("folder", false)
	await _shot_dialog(prefix + "clean-kept")
	dialog.set_part("branch", true)
	dialog.set_part("remote", true)
	await _shot_dialog(prefix + "clean-with-pushed-copy")
	dialog.target_button().pressed.emit()
	await _shot_popup(prefix + "target-list", dialog.branch_popover(), Vector2(500, 330))
	dialog.branch_popover().hide()
	dialog.set_strategy("squash")
	await _shot_dialog(prefix + "squash")
	dialog.hide()

	await _open("wt-notes")
	await _shot_dialog(prefix + "not-committed")
	dialog.set_part("branch", true)
	await _shot_dialog(prefix + "not-committed-shelved")
	dialog.hide()
	await _open("wt-login")
	await _shot_dialog(prefix + "stacked")
	dialog.hide()
	await _open("wt-readme")
	await _shot_dialog(prefix + "conflicts")
	dialog.hide()
	await _open("wt-search")
	await _target("next")
	dialog.set_part("folder", false)
	await _shot_dialog(prefix + "target-in-no-worktree")
	await _target("release")
	await _shot_dialog(prefix + "target-busy")
	dialog.hide()

	# The landed one shows first: its target's worktree takes its place.
	_page.show_worktree(_path("wt-search"))
	dialog = _page.ops().merge_dialog()
	await _open("wt-search")
	dialog.get_ok_button().pressed.emit()
	await _until(func() -> bool: return "Landed and deleted" in _main.toasts().toast_texts())
	await _frames(30)
	await _shot(prefix + "landed", "%s · %s · shows %s" % [_main.toasts().toast_names(), _main.toasts().fix_labels(),
			_page.active_view().worktree_path().get_file()])
	_toast_crop(prefix + "landed-crop")
	_main.toasts().close_all()

	_page.show_worktree(_path("wt-themes"))
	dialog = _page.ops().merge_dialog()
	await _open("wt-themes")
	dialog.set_strategy("squash")
	dialog.get_ok_button().pressed.emit()
	await _until(func() -> bool: return _page.changes().commit_box().summary() == "Squash themes into main")
	await _until(func() -> bool: return _session().change_count() == 2)
	await _shot(prefix + "squash-in-changes", "%s in %s" % [_page.changes().commit_box().summary(),
			_page.active_view().worktree_path().get_file()])


## Opens Land… on the worktree in folder `folder` the way its chip's menu
## does, and waits for the check.
func _open(folder: String) -> void:
	await _until(func() -> bool:
		return String(_session().land_info(_path(folder)).get("block", "none")).is_empty())
	_page.strip().worktree_menu_requested.emit(_worktree(folder), Vector2(400, 60))
	await _frames(2)
	_page.press_menu_id(&"worktree.land")
	await _checked()


func _target(branch: String) -> void:
	_page.ops().merge_dialog().set_land_target(branch)
	await _checked()


func _checked() -> void:
	var dialog: MergeDialog = _page.ops().merge_dialog()
	await _until(func() -> bool: return dialog.visible and not tr("Checking…") in dialog.summary_texts(), 15.0)


## A bare remote and `app` on `main` (one behind its remote): `search`
## (pushed), `notes` with three files not committed, `login` with `login-tests`
## stacked on it, `readme`, which conflicts with main, `themes` with two
## commits, `release` stopped in a merge, each in a worktree; `next` in none.
func _build_repo(folder: String) -> void:
	var repo: String = folder.path_join("app")
	var remote: String = folder.path_join("origin.git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(folder, ["init", "-q", "--bare", "-b", "main", remote])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["remote", "add", "origin", remote])
	_write(repo, "README.md", "# App\n")
	_commit(repo, "Initial commit")
	_git(repo, ["branch", "next"])
	for branch: String in ["search", "notes", "login", "readme", "themes", "release"]:
		_git(repo, ["worktree", "add", "-q", "-b", branch, "../wt-" + branch])
	_write(folder.path_join("wt-search"), "search.txt", "search\n")
	_commit(folder.path_join("wt-search"), "Search the history")
	_write(folder.path_join("wt-search"), "filter.txt", "filter\n")
	_commit(folder.path_join("wt-search"), "Filter the search")
	_git(repo, ["push", "-q", "-u", "origin", "search"])
	_write(folder.path_join("wt-notes"), "notes.txt", "notes\n")
	_commit(folder.path_join("wt-notes"), "Take notes")
	for file: String in ["notes.txt", "draft.txt", "todo.txt"]:
		_write(folder.path_join("wt-notes"), file, "edited\n")
	_write(folder.path_join("wt-login"), "login.txt", "login\n")
	_commit(folder.path_join("wt-login"), "Add the login form")
	_git(repo, ["worktree", "add", "-q", "-b", "login-tests", "../wt-login-tests", "login"])
	_write(folder.path_join("wt-login-tests"), "login_test.txt", "tests\n")
	_commit(folder.path_join("wt-login-tests"), "Test the login form")
	_write(folder.path_join("wt-readme"), "README.md", "# App, for teams\n")
	_commit(folder.path_join("wt-readme"), "Say who it is for")
	for color: String in ["dark", "light"]:
		_write(folder.path_join("wt-themes"), color + ".txt", color + "\n")
		_commit(folder.path_join("wt-themes"), "Add the %s theme" % color)
	_write(folder.path_join("wt-release"), "README.md", "# App 1.0\n")
	_commit(folder.path_join("wt-release"), "Release 1.0")
	_write(repo, "README.md", "# App\n\nA git client.\n")
	_commit(repo, "Describe the app")
	_write(repo, "LICENSE", "MIT\n")
	_commit(repo, "Add a license")
	_git(folder.path_join("wt-release"), AUTHOR + PackedStringArray(["merge", "-q", "main"]))
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["reset", "-q", "--hard", "HEAD~1"])


func _write(dir: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(dir.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


func _commit(dir: String, message: String) -> void:
	_git(dir, ["add", "-A"])
	_git(dir, AUTHOR + PackedStringArray(["commit", "-q", "-m", message]))


static func _git(dir: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", dir]) + args)


func _session() -> RepoSession:
	return _page.session


func _worktree(folder: String) -> Dictionary:
	for wt: Dictionary in _session().worktrees():
		if String(wt["path"]).replace("\\", "/").ends_with("/" + folder):
			return wt
	return {}


func _path(folder: String) -> String:
	return String(_worktree(folder).get("path", ""))


func _changed(folder: String) -> int:
	return int(_worktree(folder).get("changed", -1))


func _shot(step: String, note: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_save(root.get_texture().get_image(), step, note)


## The dialog at 2x, with what it shows.
func _shot_dialog(step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	var dialog: MergeDialog = _page.ops().merge_dialog()
	var image: Image = dialog.get_texture().get_image()
	image.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	var ok: Button = dialog.get_ok_button()
	_save(image, step, "%s → %s · %s · %s · %s%s" % [dialog.title, dialog.land_target(), dialog.summary_texts(),
			dialog.part_texts(), ok.text, " (greyed: %s)" % ok.tooltip_text if ok.disabled else ""])


## The window with `popup` drawn in at `at`, and a menu's items.
func _shot_popup(step: String, popup: Window, at: Vector2) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	var part: Image = popup.get_texture().get_image()
	part.convert(image.get_format())
	image.blit_rect(part, Rect2i(Vector2i.ZERO, part.get_size()), Vector2i(at))
	_save(image, step, str(popup.visible))
	var menu: ActionMenu = popup as ActionMenu
	for i: int in (menu.item_count if menu != null else 0):
		print("  ", "──" if menu.is_item_separator(i) else menu.get_item_text(i),
				"  (disabled: %s)" % menu.get_item_tooltip(i) if menu.is_item_disabled(i) and not menu.is_item_separator(i) else "")


## The window's corner with the toast, 2x.
func _toast_crop(step: String) -> void:
	var image: Image = root.get_texture().get_image()
	var size: Vector2i = image.get_size()
	var part: Image = image.get_region(Rect2i(size.x - 520, size.y - 220, 520, 220))
	part.resize(1040, 440, Image.INTERPOLATE_NEAREST)
	_save(part, step, "2x")


func _save(image: Image, step: String, note: String) -> void:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path.get_file(), " · ", note)


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
