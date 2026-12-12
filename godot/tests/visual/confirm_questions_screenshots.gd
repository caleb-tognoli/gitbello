extends Node
## The small yes/no questions in numbered shots, dark then light, each with a
## 2x crop: Force push, Check out commit, Remove remote, Reopen conflicts, Show
## the base, Drop (pushed) and Reword, Fold in anyway, Bring into Changes (one
## file, three files), Revert and Revert commits, Switch with local changes,
## Amend pushed commit, Stop tracking, Home's Not a git repository and
## Remove from list, Settings' and Shortcuts' Reset. Each shot prints the
## title, the subject rows with their facts, the dim line and the buttons
## left to right. Abort, Unsaved edits and History's reword question have
## their own scripts (conflict_states, unsaved_edits, commit_message).
## Pass --repo=<CLI fixture repo-1> --out=<directory> and set GITBELLO_CONFIG
## to a scratch config before launching windowed. Every question is
## cancelled; it creates an empty folder `plain` beside the fixture.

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
		printerr("confirm_questions_screenshots: pass --repo=<fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var plain: String = repo.get_base_dir().path_join("plain")
	DirAccess.make_dir_recursive_absolute(plain)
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
		return session.is_ready() and not oid.is_empty() and not session.rewrite_messages(oid).is_empty() \
				and session.change_count() > 0):
		return
	var head: String = String(session.status().get("oid", ""))
	var head_subject: String = String(session.rewrite_messages(head).get("summary", ""))
	var parent: String = String(session.rewrite_messages(head)["parent"])
	var shown: String = RepoOps.commit_name(head, head_subject)
	var confirm: FormDialog = ops.confirm_dialog()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		page.show_view(WorktreeView.View.CHANGES)
		await _frames(10)
		ops.force_push()
		await _shot(confirm, "force-push-" + theme)
		ops.checkout_commit(head, head_subject)
		await _shot(confirm, "check-out-commit-" + theme)
		ops.remove_remote("origin")
		await _shot(confirm, "remove-remote-" + theme)
		ops.reopen_conflicts("app.txt")
		await _shot(confirm, "reopen-conflicts-" + theme)
		ops.recreate_with_base("app.txt")
		await _shot(confirm, "show-the-base-" + theme)
		ops.ask_rewrite({"commits": 3, "pushed": 1}, "drop", shown, Callable())
		await _shot(confirm, "drop-pushed-" + theme)
		ops.ask_rewrite({"commits": 2, "pushed": 0}, "reword", shown, Callable())
		await _shot(confirm, "reword-" + theme)
		ops.ask_fold_in_anyway(shown, {"commits": 2, "pushed": 1}, [{"oid": parent, "subject": "Improve app"}],
				Callable())
		await _shot(confirm, "fold-in-anyway-" + theme)
		ops.ask_shelve_first(PackedStringArray(["app.txt"]), Callable())
		await _shot(confirm, "shelve-first-one-" + theme)
		ops.ask_shelve_first(PackedStringArray(["a.txt", "b.txt", "c.txt"]), Callable())
		await _shot(confirm, "shelve-first-three-" + theme)
		ops.revert(head, head_subject)
		await _shot(confirm, "revert-" + theme)
		ops.revert_commits(PackedStringArray([parent, head]))
		await _shot(confirm, "revert-commits-" + theme)
		ops.ask_switch("topic", Callable(), null)
		await _shot(ops.switch_dialog(), "switch-" + theme)
		var box: CommitBox = page.changes().commit_box()
		box._amend_head = head
		box._amend_subject = head_subject
		box.ask_amend_pushed(null)
		await _shot(box._amend_confirm, "amend-pushed-" + theme)
		var ignore: IgnoreOps = page.changes().ignore_ops()
		ignore.confirm_untrack(0, 1, 2, "build/")
		await _shot(ignore.untrack_confirmation(), "stop-tracking-" + theme)
		var library: LibraryOps = main.library_ops()
		library.remove(repo)
		await _shot(library.confirm_dialog(), "remove-from-list-" + theme)
		library.add_folder(plain)
		if not await _wait(func() -> bool: return library.confirm_dialog().visible):
			return
		await _shot(library.confirm_dialog(), "not-a-repository-" + theme)
		var settings: SettingsWindow = main.settings_window()
		settings.open()
		await _frames(10)
		settings.ask_reset()
		await _shot(settings._reset, "reset-settings-" + theme)
		settings.show_category("Keyboard")
		await _frames(10)
		settings.shortcuts.ask_reset()
		await _shot(settings.shortcuts._confirm, "reset-shortcuts-" + theme)
		settings.hide()
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("confirm_questions_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame


## The window with the question over it, then a 2x crop of the question;
## prints what it shows, then cancels it.
func _shot(dialog: FormDialog, step: String) -> void:
	await _frames(30)
	_step += 1
	var stem: String = "%02d-%s" % [_step, step]
	var path: String = _out.path_join(stem + ".png")
	if not dialog.visible:
		printerr("confirm_questions_screenshots: no question for %s" % step)
		return
	var image: Image = get_viewport().get_texture().get_image()
	image.save_png(path)
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var area: Rect2 = Rect2(Vector2(dialog.position), Vector2(dialog.size)).grow(8)
	# The title bar sits above the content rect.
	area = area.grow_side(SIDE_TOP, 32)
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(stem + "-2x.png"))
	print("SHOT %s · %s · %s · [%s]" % [path, dialog.title, dialog.question_text().replace("\n", " / "),
			", ".join(dialog.button_texts())])
	dialog.hide()
	dialog.canceled.emit()
	await _frames(2)
