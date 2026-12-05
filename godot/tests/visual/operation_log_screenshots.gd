extends Node
## Edit → Operation log… (UX.md Operation log) in numbered shots, dark then
## light, each dialog with a 2x copy; every shot prints the rows, the chips
## painted over them, the selected entry's refs and the confirmation's lines. Dark: the Edit menu,
## the log (a commit made outside gitbello, a branch, a tag, a worktree
## added outside, a branch switched to), an entry selected with its refs,
## the filter, a row's menu, Restore's confirmation (main moved back with
## the pushed warning, a tag and a branch deleted, a branch a worktree has
## kept, main checked out again), Restore greyed during a merge, the toast
## with Undo after the restore and the log with it. Light: the log with a
## selected entry and the confirmation. Then, dark: a Fetch entry (a tag
## fetched from the remote), the confirmation keeping that tag (its tooltip
## printed) and Restore blocked by an untracked file the checkout would
## overwrite; light: the block and the kept tag again.
## Builds its own repository with a remote and a worktree in `--work` and
## restores there: an empty throwaway folder only, with `GITBELLO_CONFIG`
## set to a scratch file.
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENTITY: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]

var _main: Main
var _out: String = ""
var _step: int = 0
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
	if _out.is_empty() or work.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("operation_log_screenshots: pass --work=<empty dir> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("app")
	_build_repo(work, repo)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	Actions.run_action(&"view.theme_dark")
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	await _until(func() -> bool: return session.is_ready())
	var dialog: OperationLogDialog = _main.operation_log_dialog()

	# The Edit menu, then the log's first read (it records the state).
	var bar: AppMenuBar = _main.menu_bar()
	var edit: ActionMenu = bar.menu("Edit")
	bar.labels("Edit")
	edit.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
	await _frames(10)
	await _shot_menu(edit, "edit-menu")
	edit.hide()
	session.job_finished.connect(func(_job: int, label: String, ok: bool, error: Dictionary) -> void:
		if label.contains("operation") or label.contains("restore"):
			print("  job %s: ok %s %s" % [label, ok, error]))
	var loaded: Array[bool] = [false]
	session.oplog_loaded.connect(func() -> void: loaded[0] = true)
	Actions.run_action(&"edit.operation_log")
	await _until(func() -> bool: return loaded[0])
	dialog.hide()

	# What the log will list.
	_write(repo, "parser.txt", "parse\ntuned\n")
	_commit(repo, "Tune parser")
	_git(repo, ["push", "-q", "origin", "main"])
	session.create_branch("feature", "main", false)
	await _until(func() -> bool: return not _git(repo, ["branch", "--list", "feature"]).is_empty())
	await _frames(10)
	session.create_tag("v1.0", "main", "")
	await _until(func() -> bool: return not _git(repo, ["tag", "--list", "v1.0"]).is_empty())
	await _frames(10)
	_git(repo, ["worktree", "add", "-q", "../app-feature", "feature"])
	session.create_branch("spike", "main", true)
	await _until(func() -> bool: return _head(repo) == "spike")
	await _frames(10)

	Actions.run_action(&"edit.operation_log")
	await _until(func() -> bool: return dialog.rows().size() == 4)
	await _shot_window(dialog, "log", dialog)
	var outside: int = _entry_id(session, "outside", -1)
	dialog.select_entry(outside)
	await _shot_window(dialog, "entry-selected", dialog)
	dialog.filter_field().text = "parser"
	dialog.filter_field().text_changed.emit("parser")
	await _shot_window(dialog, "filtered", dialog)
	dialog.filter_field().text = ""
	dialog.filter_field().text_changed.emit("")
	dialog.select_entry(outside)
	await _frames(5)
	var row: Rect2 = dialog.tree().get_item_area_rect(dialog.tree().get_selected())
	var at: Vector2 = row.position + Vector2(220, row.size.y)
	dialog.tree().item_mouse_selected.emit(at, MOUSE_BUTTON_RIGHT)
	await _frames(10)
	await _shot_window(dialog, "row-menu", dialog, dialog.row_menu(), dialog.tree().get_global_rect().position + at)
	dialog.row_menu().hide()

	# Restore to before the outside commit.
	Actions.run_action(&"oplog.restore")
	var confirm: ConfirmationDialog = dialog.confirmation()
	await _until(func() -> bool: return confirm.visible and not confirm.get_ok_button().disabled)
	await _shot_window(confirm, "confirmation", dialog)
	confirm.hide()

	# Greyed during a merge.
	_git(repo, IDENTITY + PackedStringArray(["merge", "-q", "clash"]))
	session.refresh()
	await _until(func() -> bool: return not String(session.operation()).is_empty())
	dialog.select_entry(outside)
	await _frames(5)
	print("  Restore: disabled ", dialog.restore_button().disabled, " · ", dialog.restore_button().tooltip_text)
	await _shot_window(dialog, "greyed-during-merge", dialog)
	_git(repo, ["merge", "--abort"])
	session.refresh()
	await _until(func() -> bool: return String(session.operation()).is_empty() and _head(repo) == "spike")
	print("  after abort: operation '%s', HEAD %s" % [session.operation(), _head(repo)])
	dialog.hide()
	Actions.run_action(&"edit.operation_log")
	await _until(func() -> bool: return dialog.rows().size() >= 4)
	outside = _entry_id(session, "outside", -1)
	dialog.select_entry(outside)
	await _frames(5)

	# The restore: its toast with Undo, then the log.
	Actions.run_action(&"oplog.restore")
	await _until(func() -> bool: return confirm.visible and not confirm.get_ok_button().disabled)
	print("  confirmation: ", " | ".join(dialog.confirmation_lines()))
	confirm.get_ok_button().pressed.emit()
	await _until(func() -> bool: return dialog.rows().size() > 0 and dialog.rows()[0].begins_with("Restore ·"))
	dialog.hide()
	# History's labels follow the refs once the graph reloaded.
	await _until(func() -> bool: return not session.graph_reloading())
	await _frames(30)
	await _shot_main("toast-after-restore")
	print("  branches: ", _git(repo, ["branch", "--format=%(refname:short) %(objectname:short)"]).replace("\n", ", "))
	Actions.run_action(&"edit.operation_log")
	await _until(func() -> bool: return dialog.rows().size() > 0 and dialog.rows()[0].begins_with("Restore ·"))
	dialog.select_entry(_entry_id(session, "restore operation", 0))
	await _shot_window(dialog, "log-after-restore", dialog)
	dialog.hide()

	# Light: undo the restore first, so the confirmation has the same refs.
	session.undo_restore()
	await _until(func() -> bool: return _head(repo) == "spike")
	await _frames(20)
	Actions.run_action(&"view.theme_light")
	Actions.run_action(&"edit.operation_log")
	await _until(func() -> bool: return dialog.rows().size() > 0 and dialog.rows()[0].begins_with("Undo restore ·"))
	dialog.select_entry(outside)
	await _shot_window(dialog, "light-log", dialog)
	Actions.run_action(&"oplog.restore")
	await _until(func() -> bool: return confirm.visible and not confirm.get_ok_button().disabled)
	await _shot_window(confirm, "light-confirmation", dialog)
	confirm.hide()
	dialog.hide()

	# A tag fetched from the remote: a Fetch entry, kept by Restore.
	Actions.run_action(&"view.theme_dark")
	_git(work, ["-C", "origin.git", "tag", "v1.1", "main"])
	session.fetch()
	await _until(func() -> bool: return not _git(repo, ["tag", "--list", "v1.1"]).is_empty())
	await _frames(20)
	Actions.run_action(&"edit.operation_log")
	await _until(func() -> bool: return dialog.rows().size() > 0 and dialog.rows()[0].begins_with("Fetch ·"))
	dialog.select_entry(_entry_id(session, "fetch", 0))
	await _shot_window(dialog, "fetch-entry", dialog)
	dialog.select_entry(outside)
	await _frames(5)
	Actions.run_action(&"oplog.restore")
	await _until(func() -> bool: return confirm.visible and not confirm.get_ok_button().disabled)
	await _shot_window(confirm, "confirmation-fetched-tag-kept", dialog)
	_print_tooltips(confirm)
	confirm.hide()
	dialog.hide()

	# An untracked file where a restore brings a file back blocks it.
	_git(repo, ["rm", "-q", "README.md"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", "Drop readme"]))
	_write(repo, "README.md", "# Mine\n")
	session.refresh()
	await _frames(20)
	Actions.run_action(&"edit.operation_log")
	await _until(func() -> bool: return dialog.rows().size() > 0 and dialog.rows()[0].begins_with("Outside ·"))
	var dropped: int = _entry_id(session, "outside", 0)
	dialog.select_entry(dropped)
	await _frames(5)
	Actions.run_action(&"oplog.restore")
	await _until(func() -> bool: return confirm.visible and "Untracked" in " ".join(dialog.confirmation_lines()))
	await _shot_window(confirm, "untracked-blocked", dialog)
	confirm.hide()

	# Light: the block, then (the file moved away) the kept tag.
	Actions.run_action(&"view.theme_light")
	Actions.run_action(&"oplog.restore")
	await _until(func() -> bool: return confirm.visible and "Untracked" in " ".join(dialog.confirmation_lines()))
	await _shot_window(confirm, "light-untracked-blocked", dialog)
	confirm.hide()
	DirAccess.remove_absolute(repo.path_join("README.md"))
	session.refresh()
	await _frames(20)
	dialog.select_entry(outside)
	await _frames(5)
	Actions.run_action(&"oplog.restore")
	await _until(func() -> bool: return confirm.visible and not confirm.get_ok_button().disabled)
	await _shot_window(confirm, "light-confirmation-fetched-tag-kept", dialog)
	confirm.hide()
	dialog.hide()
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


## Prints the confirmation's lines that carry a tooltip, with it.
func _print_tooltips(window: Window) -> void:
	for label: Label in window.find_children("*", "Label", true, false):
		if not label.tooltip_text.is_empty():
			print("  tooltip: %s → %s" % [label.text.strip_edges(), label.tooltip_text.replace("\n", " / ")])


## The id of the `index`th entry labelled `label` (newest first; -1 for the
## oldest).
func _entry_id(session: RepoSession, label: String, index: int) -> int:
	var ids: Array[int] = []
	for entry: Dictionary in session.oplog_entries():
		if String(entry["label"]) == label:
			ids.append(int(entry["id"]))
	if ids.is_empty():
		printerr("operation_log_screenshots: no %s entry" % label)
		return -1
	return ids[index] if index >= 0 else ids[ids.size() - 1]


## `main` with "Add readme" and "Add parser" pushed to `origin`; `clash`
## changes parser.txt's second line, as "Tune parser" will.
func _build_repo(work: String, repo: String) -> void:
	var origin: String = work.path_join("origin.git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(work, ["init", "-q", "--bare", "-b", "main", origin])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada"])
	_git(repo, ["config", "user.email", "ada@example.com"])
	_git(repo, ["remote", "add", "origin", origin])
	_write(repo, "README.md", "# App\n")
	_commit(repo, "Add readme")
	_write(repo, "parser.txt", "parse\n")
	_commit(repo, "Add parser")
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["switch", "-q", "-c", "clash"])
	_write(repo, "parser.txt", "parse\nclash\n")
	_commit(repo, "Clash")
	_git(repo, ["switch", "-q", "main"])


func _head(repo: String) -> String:
	return _git(repo, ["symbolic-ref", "-q", "--short", "HEAD"])


func _write(repo: String, path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(repo.path_join(path), FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _commit(repo: String, message: String) -> void:
	_git(repo, ["add", "-A"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", message]))


func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## Saves `window` (a dialog) with a 2x copy, `menu` drawn in at `menu_at`
## when given, and prints `dialog`'s rows, refs and confirmation.
func _shot_window(window: Window, step: String, dialog: OperationLogDialog, menu: ActionMenu = null,
		menu_at: Vector2 = Vector2.ZERO) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = window.get_texture().get_image()
	if menu != null and menu.visible:
		var drawn: Image = menu.get_texture().get_image()
		drawn.convert(image.get_format())
		var where: Vector2i = Vector2i(menu_at)
		where.x = clampi(where.x, 0, maxi(0, image.get_width() - drawn.get_width()))
		where.y = clampi(where.y, 0, maxi(0, image.get_height() - drawn.get_height()))
		image.blit_rect(drawn, Rect2i(Vector2i.ZERO, drawn.get_size()), where)
		print("  menu: ", _items(menu))
	var path: String = _save(image, step)
	var big: Image = image.duplicate() as Image
	big.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	big.save_png(path.trim_suffix(".png") + "-2x.png")
	print("SHOT ", path, " · ", window.title)
	print("  rows: ", " | ".join(dialog.rows()))
	print("  chips: ", " | ".join(dialog.painted_chips()))
	print("  refs: ", " | ".join(dialog.detail_rows()))
	if window == dialog.confirmation():
		print("  lines: ", " | ".join(dialog.confirmation_lines()))
		print("  OK disabled: ", dialog.confirmation().get_ok_button().disabled)


## The main window (toasts included).
func _shot_main(step: String) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	print("SHOT ", _save(root.get_texture().get_image(), step))


func _shot_menu(menu: ActionMenu, step: String) -> void:
	await RenderingServer.frame_post_draw
	print("SHOT ", _save(menu.get_texture().get_image(), step), " · ", _items(menu))


func _items(menu: ActionMenu) -> String:
	var items: PackedStringArray = PackedStringArray()
	for i: int in menu.item_count:
		if not menu.is_item_separator(i):
			items.append(menu.get_item_text(i) + (" (greyed: %s)" % menu.get_item_tooltip(i) if menu.is_item_disabled(i) else ""))
	return ", ".join(items)


func _save(image: Image, step: String) -> String:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	return path


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("operation_log_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
