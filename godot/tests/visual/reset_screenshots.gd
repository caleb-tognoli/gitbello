extends Node
## Reset to here and Revert in numbered shots, dark then light: the reset
## dialog on "Add app" (one unpushed commit left), on the root (a pushed one
## left, with the warning), the undo strip after Keep changes (with a 2x
## crop of the commit box), Revert's question, and two commits reverted in
## one run: its question and the strip's "Reverted 2 commits" (dialogs with
## a 2x crop).
## Each shot prints what it shows. Pass --repo=<CLI fixture repo-1> --out=<directory> and set
## GITBELLO_CONFIG to a scratch config before launching windowed. It resets
## the fixture's main and undoes it: throwaway fixtures only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 0


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("reset_screenshots: pass --repo=<fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	# Dialogs drawn inside the off-screen window, not as windows of their own.
	get_viewport().gui_embed_subwindows = true
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var ops: RepoOps = page.ops()
	if not await _wait(func() -> bool:
		var oid: String = String(session.status().get("oid", ""))
		return session.is_ready() and not oid.is_empty() and not session.rewrite_messages(oid).is_empty()):
		return
	var head: String = String(session.status().get("oid", ""))
	var add_app: String = String(session.rewrite_messages(head)["parent"])
	var root: String = String(session.rewrite_messages(add_app)["parent"])
	session.job_finished.connect(func(_job: int, label: String, ok: bool, error: Dictionary) -> void:
		if not ok:
			printerr("reset_screenshots: %s failed: %s" % [label, error]))
	var dialog: ConfirmationDialog = ops.reset_dialog()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		page.show_view(WorktreeView.View.HISTORY)
		# One unpushed commit left.
		await _select(page, add_app)
		Actions.run_action(&"commit.reset")
		if not await _wait(func() -> bool: return dialog.visible and not ops.reset_row("keep_changes").disabled):
			return
		await _shot_window(dialog, "reset-unpushed-" + theme, "%s · %s · warning shown: %s" % [
				ops.reset_facts().text, _focused(ops), ops.reset_warning().visible])
		dialog.hide()
		# Back to the root: a pushed commit left.
		await _select(page, root)
		Actions.run_action(&"commit.reset")
		if not await _wait(func() -> bool: return dialog.visible and not ops.reset_row("discard").disabled):
			return
		await _shot_window(dialog, "reset-pushed-" + theme, "%s · %s" % [ops.reset_facts().text,
				ops.reset_warning().text])
		dialog.hide()
		# Keep changes to Add app, then the undo strip in Changes.
		await _select(page, add_app)
		Actions.run_action(&"commit.reset")
		if not await _wait(func() -> bool: return dialog.visible and not ops.reset_row("keep_changes").disabled):
			return
		ops.reset_row("keep_changes").pressed.emit()
		page.show_view(WorktreeView.View.CHANGES)
		var box: CommitBox = page.changes().commit_box()
		if not await _wait(func() -> bool: return box.undo_text().begins_with("Reset")):
			return
		await _shot("undo-strip-" + theme, box, box.undo_text())
		Actions.run_action(&"commit.undo")
		if not await _wait(func() -> bool: return String(session.status().get("oid", "")) == head):
			return
		# Revert asks first.
		page.show_view(WorktreeView.View.HISTORY)
		await _select(page, add_app)
		Actions.run_action(&"commit.revert")
		var confirm: ConfirmationDialog = ops.confirm_dialog()
		if not await _wait(func() -> bool: return confirm.visible):
			return
		await _shot_window(confirm, "revert-ask-" + theme, confirm.dialog_text)
		confirm.hide()
		# Two commits reverted in one run (as Compare does), then the
		# strip's whole-run undo. The fixture's edit of app.txt goes on a
		# shelf meanwhile (the revert touches it).
		var shelf_count: int = session.shelves().size()
		session.shelve(PackedStringArray(["app.txt"]), "Around the revert run")
		if not await _wait(func() -> bool: return session.shelves().size() > shelf_count):
			return
		var shelf: String = String(session.shelves()[0]["oid"])
		ops.revert_commits(PackedStringArray([add_app, head]))
		if not await _wait(func() -> bool: return confirm.visible):
			return
		await _shot_window(confirm, "revert-run-ask-" + theme, confirm.dialog_text)
		confirm.get_ok_button().pressed.emit()
		page.show_view(WorktreeView.View.CHANGES)
		if not await _wait(func() -> bool: return box.undo_text().begins_with("Reverted")):
			return
		await _shot("revert-run-strip-" + theme, box, box.undo_text())
		Actions.run_action(&"commit.undo")
		if not await _wait(func() -> bool: return String(session.status().get("oid", "")) == head):
			return
		session.restore_shelf(shelf)
		if not await _wait(func() -> bool: return session.shelves().size() == shelf_count):
			return
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


func _select(page: RepoTab, oid: String) -> void:
	page.active_view().show_in_history(oid, true)
	await _wait(func() -> bool: return String(page.commit_target().get("hash", "")) == oid)


func _focused(ops: RepoOps) -> String:
	for mode: String in ["keep_staged", "keep_changes", "discard"]:
		if ops.reset_row(mode).has_focus():
			return "focus on " + mode
	return "no row focused"


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("reset_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


## The window, then a 2x crop of the commit box.
func _shot(step: String, box: CommitBox, note: String) -> void:
	await _frames(30)
	_step += 1
	var stem: String = "%02d-%s" % [_step, step]
	var image: Image = get_viewport().get_texture().get_image()
	image.save_png(_out.path_join(stem + ".png"))
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var area: Rect2 = box.get_global_rect().grow(6)
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(stem + "-box.png"))
	print("SHOT ", _out.path_join(stem + ".png"), " · ", note)


## The window with `window` (an embedded dialog) over it, then a 2x crop
## of the dialog.
func _shot_window(window: Window, step: String, note: String) -> void:
	await _frames(30)
	_step += 1
	var stem: String = "%02d-%s" % [_step, step]
	var image: Image = get_viewport().get_texture().get_image()
	image.save_png(_out.path_join(stem + ".png"))
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var area: Rect2 = Rect2(Vector2(window.position), Vector2(window.size)).grow(8)
	# The title bar sits above the content rect.
	area = area.grow_side(SIDE_TOP, 32)
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(stem + "-dialog.png"))
	print("SHOT ", _out.path_join(stem + ".png"), " · ", note)
