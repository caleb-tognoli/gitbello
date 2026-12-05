extends Node
## Apply patch (docs/APPLY_PATCH.md) in numbered shots, dark then light;
## each form with a 2x copy and its rows, notes and button printed. Dark:
## the Repository menu with Apply patch… (drawn in), the form while the
## check runs, a plain diff (modified, added, deleted and renamed files),
## the toast with Undo after applying it, a mailbox As commits and Changes
## only, As commits blocked by an edit to one of its files, the undo strip
## after applying three commits, a patch that needs a 3-way merge, one that
## does not fit, and the banner of a `git am` stopped on its second commit
## (step, subject, Skip). Light: the plain diff, the mailbox, the 3-way
## form, the toast, the strip and the banner.
## Builds its own repository in `--work` and applies, commits and undoes
## there: an empty throwaway folder only, with `GITBELLO_CONFIG` and
## `GIT_CONFIG_GLOBAL` set to scratch files (it quits without the latter).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const ADA: PackedStringArray = ["-c", "user.name=Ada Lovelace", "-c", "user.email=ada@example.com"]
const GRACE: PackedStringArray = ["-c", "user.name=Grace Hopper", "-c", "user.email=grace@example.com"]
const MAIN_GD: String = "extends Node\n\n\nfunc _ready() -> void:\n\tprint(\"hello\")\n\n\nfunc _process(_delta: float) -> void:\n\tpass\n"
const README: String = "# app\n\nA small app.\n\nRun it with Godot.\n"

var _main: Main
var _page: RepoTab
var _flow: ApplyPatchFlow
var _repo: String = ""
var _patches: String = ""
var _out: String = ""
var _step: int = 0
## Where the next menu opens, in window coordinates (an off-screen window's
## popups are moved onto the screen, so they are drawn in here).
var _anchor: Vector2 = Vector2.ZERO
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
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
		printerr("apply_patch_screenshots: pass --work=<empty dir> --out=<dir>, with GIT_CONFIG_GLOBAL set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_repo = work.path_join("app")
	_patches = work.path_join("patches")
	_build_repo()
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	Actions.run_action(&"view.theme_dark")
	_page = _main.open_repo(_repo)
	var session: RepoSession = _page.session
	_flow = _page.ops().apply_patch_flow()
	await _until(func() -> bool: return session.is_ready() and Actions.is_enabled(&"repo.apply_patch"))
	_page.show_view(WorktreeView.View.CHANGES)
	var base: String = _git_out(["rev-parse", "HEAD"])

	# The entry point.
	var bar: AppMenuBar = _main.menu_bar()
	var index: int = 0
	for i: int in bar.get_menu_count():
		if String(AppMenuBar.MENUS[i][0]) == "Repository":
			index = i
	var popup: ActionMenu = bar.menu("Repository")
	bar.labels("Repository")
	_anchor = Vector2(8 + 60 * index, bar.size.y)
	popup.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(_anchor), Vector2i.ZERO))
	await _shot("repository-menu", popup)
	popup.hide()

	# The form while the check runs (a check this fast opens on the result).
	_flow._show_checking(PackedStringArray([_patches.path_join("feature.diff")]))
	await _shot_form("checking")
	_flow.form().hide()

	await _dark_and_light(base, "")
	Actions.run_action(&"view.theme_light")
	await _frames(10)
	await _dark_and_light(base, "-light")
	_quit()


## The shots taken in both themes (`suffix` names the light ones); the
## dark run adds the rest.
func _dark_and_light(base: String, suffix: String) -> void:
	var session: RepoSession = _page.session
	var light: bool = not suffix.is_empty()
	var form: FormDialog = _flow.form()

	# A plain diff, applied to the working copy, then the toast and Undo.
	await _pick("feature.diff")
	await _shot_form("diff" + suffix)
	form.submit()
	var config: String = _repo.path_join("src/config.gd")
	await _until(func() -> bool: return FileAccess.file_exists(config) and session.change_count() == 4)
	await _until(func() -> bool: return _main.toasts().toast_texts().has(tr("Applied patch")))
	await _shot("after-apply-toast" + suffix, null)
	_main.toasts().close_all()
	Actions.run_action(&"edit.undo")
	await _until(func() -> bool: return session.change_count() == 0)

	# A mailbox: its commits, then only its changes.
	await _pick("series.mbox")
	await _shot_form("mailbox-commits" + suffix)
	if not light:
		(form.field("how") as SegmentedControl).choice_button("changes").pressed.emit()
		await _shot_form("mailbox-changes-only")
		form.hide()
		# An edit to one of its files: commits wait for it.
		_write("src/main.gd", MAIN_GD + "# local edit\n")
		session.refresh()
		await _until(func() -> bool: return session.change_count() == 1)
		await _pick("series.mbox")
		await _shot_form("mailbox-commits-blocked")
		form.hide()
		_git(["checkout", "--", "src/main.gd"])
		session.refresh()
		await _until(func() -> bool: return session.change_count() == 0)
		await _pick("series.mbox")
	# As commits: the undo strip, then Undo.
	await _until(func() -> bool: return not form.get_ok_button().disabled)
	form.submit()
	await _until(func() -> bool: return _git_out(["log", "-1", "--format=%s"]) == "Explain the config")
	var box: CommitBox = _page.changes().commit_box()
	# HEAD's info (and the run's undo with it) reloads a moment later.
	await _until(func() -> bool: return box.undo_text() == tr("Applied %d patches") % 3)
	_main.toasts().close_all()
	await _shot("after-commits-strip" + suffix, null)
	session.undo_rebase()
	await _until(func() -> bool: return _git_out(["rev-parse", "HEAD"]) == base and session.change_count() == 0)

	# A patch made before README.md changed: a 3-way merge.
	await _pick("readme.diff")
	await _shot_form("three-way" + suffix)
	form.hide()
	if not light:
		# A patch from somewhere else: nothing to merge with.
		await _pick("foreign.diff")
		await _shot_form("does-not-apply")
		form.hide()

	# `git am` stopping on the second commit: the banner.
	await _pick("stop.mbox")
	await _until(func() -> bool: return not form.get_ok_button().disabled)
	form.submit()
	await _until(func() -> bool: return session.operation() == "am")
	await _until(func() -> bool: return not _page.active_view().banner_text().is_empty())
	_main.toasts().close_all()
	await _shot("am-stopped-banner" + suffix, null)
	print("  banner: ", _page.active_view().banner_text(), " · skip: ", Actions.is_enabled(&"operation.skip"))
	session.abort_operation()
	await _until(func() -> bool: return session.operation().is_empty() and session.change_count() == 0)
	await _until(func() -> bool: return Actions.is_enabled(&"repo.apply_patch"))
	await _frames(10)


## Picks `patch` from the patches folder and waits for its form.
func _pick(patch: String) -> void:
	var file: String = _patches.path_join(patch)
	ApplyPatchFlow.picker = func(_folder: String, picked: Callable) -> void:
		picked.call(PackedStringArray([file]))
	await _until(func() -> bool: return Actions.is_enabled(&"repo.apply_patch"))
	Actions.run_action(&"repo.apply_patch")
	await _until(func() -> bool: return not _flow.checking() and _flow.form().visible)


func _quit() -> void:
	ApplyPatchFlow.picker = Callable()
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


## main: "Add app" (README.md, src/main.gd, docs/notes.md, docs/setup.md),
## then "Reword the README" (its last line). Patches from "Add app":
## `feature.diff` (src/main.gd edited, src/config.gd added, docs/notes.md
## deleted, docs/setup.md renamed to docs/guide.md); `series.mbox` (three
## commits by two authors); `readme.diff` (README.md's last line, which main
## changed too); `foreign.diff` (a file that never had these lines);
## `stop.mbox` (two commits, the second on README.md's last line).
func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	DirAccess.make_dir_recursive_absolute(_patches)
	_git(["init", "-q", "-b", "main"])
	_git(["config", "user.name", "Ada Lovelace"])
	_git(["config", "user.email", "ada@example.com"])
	_git(["config", "core.autocrlf", "false"])
	_write("README.md", README)
	_write("src/main.gd", MAIN_GD)
	_write("docs/notes.md", "Notes\n")
	_write("docs/setup.md", "# Setup\n\nInstall Godot.\nOpen the project.\nPress F5.\n")
	_commit(ADA, "Add app")
	var start: String = _git_out(["rev-parse", "HEAD"])

	_git(["checkout", "-q", "-b", "feature"])
	_write("src/main.gd", MAIN_GD.replace("print(\"hello\")", "var config := Config.new()\n\tprint(config.greeting)\n\tconfig.save()"))
	_write("src/config.gd", "class_name Config\n\nvar greeting: String = \"hello\"\n")
	DirAccess.remove_absolute(_repo.path_join("docs/notes.md"))
	DirAccess.rename_absolute(_repo.path_join("docs/setup.md"), _repo.path_join("docs/guide.md"))
	_commit(ADA, "Add a config")
	_save("feature.diff", _git_out(["diff", "-M", start, "feature"], false))

	_git(["checkout", "-q", "-b", "series", start])
	_write("src/config.gd", "class_name Config\n\nvar greeting: String = \"hello\"\n")
	_commit(ADA, "Add a config")
	_write("src/main.gd", MAIN_GD.replace("print(\"hello\")", "print(Config.new().greeting)"))
	_commit(GRACE, "Greet from the config")
	_write("src/config.gd", "class_name Config\n## What the app says first.\nvar greeting: String = \"hello\"\n")
	_commit(GRACE, "Explain the config")
	_save("series.mbox", _git_out(["format-patch", "--stdout", "%s..series" % start], false))

	_git(["checkout", "-q", "-b", "stop", start])
	_write("src/notes.gd", "extends Node\n")
	_commit(GRACE, "Add notes")
	_write("README.md", README.replace("Run it with Godot.", "Run it with Godot 4."))
	_commit(GRACE, "Name the Godot version")
	_save("stop.mbox", _git_out(["format-patch", "--stdout", "%s..stop" % start], false))
	_save("readme.diff", _git_out(["diff", "stop~1", "stop"], false))

	_git(["checkout", "-q", "main"])
	_git(["branch", "-q", "-D", "feature", "series", "stop"])
	_write("README.md", README.replace("Run it with Godot.", "Open it in the Godot editor."))
	_commit(ADA, "Reword the README")
	_save("foreign.diff", "diff --git a/src/main.gd b/src/main.gd\n--- a/src/main.gd\n+++ b/src/main.gd\n"
			+ "@@ -1,3 +1,3 @@\n-extends Control\n+extends Node2D\n \n \n")


func _commit(who: PackedStringArray, subject: String) -> void:
	_git(["add", "-A"])
	_git(who + PackedStringArray(["commit", "-q", "-m", subject]))


func _write(file: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(_repo.path_join(file).get_base_dir())
	var handle: FileAccess = FileAccess.open(_repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


func _save(patch: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(_patches.path_join(patch), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


func _git(args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["--no-optional-locks", "-C", _repo]) + args, output, true)


## git's output (trimmed unless not `trim`); stderr left out.
func _git_out(args: PackedStringArray, trim: bool = true) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["--no-optional-locks", "-C", _repo]) + args, output)
	var text: String = String(output[0]) if not output.is_empty() else ""
	return text.strip_edges() if trim else text


## The window, with `popup` drawn in where it opened and its items printed.
func _shot(step: String, popup: ActionMenu) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	var image: Image = root.get_texture().get_image()
	if popup != null and popup.visible:
		var menu: Image = popup.get_texture().get_image()
		menu.convert(image.get_format())
		var where: Vector2i = Vector2i(_anchor)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - menu.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - menu.get_height()))
		image.blit_rect(menu, Rect2i(Vector2i.ZERO, menu.get_size()), where)
		for i: int in popup.item_count:
			if not popup.is_item_separator(i):
				print("  %s: %s" % [step, popup.get_item_text(i)])
	elif popup != null:
		printerr("apply_patch_screenshots: %s: the menu did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path, " · strip: ", _page.changes().commit_box().undo_text(),
			" · toasts: ", _main.toasts().toast_texts(),
			" · changes: ", " | ".join(_page.session.change_paths(0, _page.session.change_count())))


## The form alone, and a 2x copy; prints its rows, notes and button.
func _shot_form(step: String) -> void:
	var form: FormDialog = _flow.form()
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var image: Image = form.get_texture().get_image()
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	var big: Image = image.duplicate() as Image
	big.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	big.save_png(path.trim_suffix(".png") + "-2x.png")
	print("SHOT ", path, " · ", form.title)
	print("  rows: ", form.item_texts())
	for row: String in form.item_texts():
		if not _flow.file_facts(row).is_empty():
			print("    %s: %s" % [row, _flow.file_facts(row)])
	print("  notes: ", _flow.notes())
	print("  button: ", form.get_ok_button().text, " disabled: ", form.get_ok_button().disabled,
			" · error: ", form.error_text())


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("apply_patch_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
