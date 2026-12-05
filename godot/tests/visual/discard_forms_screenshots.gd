extends Node
## The discard forms in numbered shots, dark then light, each window with a
## 2x copy: a shelf (file count, branch, age), a shelved file (its shelf),
## Discard on one new file from the list (Delete), the header's menu with
## three files checked, the palette's counted Discard and Discard… on them (a
## new and a deleted file marked), every file (the list scrolls past ten),
## lines of the diff, Discard while amending (its title and note), and a
## staged rename with a new file in a closed Folded files group (the list,
## then the form on both and on each). Each shot prints the form's
## title, rows, facts and button. Nothing is discarded: every form is
## cancelled. Builds its own repository in `--work`: an empty throwaway
## folder only, with `GITBELLO_CONFIG` set to a scratch file.
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const LOGIN: String = "extends Node\n\nfunc login() -> void:\n\tpass\n"
const LOGIN_EDITED: String = "extends Node\n\nfunc login(user: String) -> void:\n\tprint(user)\n\tpass\n"
## Files besides the three the header's discard takes.
const MORE: int = 14

var _main: Main
var _page: RepoTab
var _out: String = ""
var _step: int = 0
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
	if _out.is_empty() or work.is_empty():
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var repo: String = work.path_join("app")
	_build_repo(repo)
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 760)
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	await _until(func() -> bool: return session.is_ready() and session.change_count() == 3 + MORE \
			and session.shelves().size() == 1)
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _walk(theme)
	_quit()


func _walk(theme: String) -> void:
	var session: RepoSession = _page.session
	var view: ChangesView = _page.changes()
	var form: FormDialog = _page.ops().form()
	var suffix: String = "" if theme == "dark" else "-light"

	# A shelf, then one of its files.
	_page.show_view(WorktreeView.View.SHELVES)
	var oid: String = String(session.shelves()[0]["oid"])
	view.shelf_band().select_shelf(oid)
	await _until(func() -> bool: return view.shelf_files().row_count() == 2)
	Actions.run_action(&"shelf.discard")
	await _form_shot(form, "shelf" + suffix)
	view.shelf_files().choose_path("src/extra.gd")
	await _frames(5)
	Actions.run_action(&"shelf.discard_file")
	await _form_shot(form, "shelved-file" + suffix)

	# Changes: Delete on the highlighted new file.
	_page.show_view(WorktreeView.View.CHANGES)
	var list: ChangeList = view.list()
	await _until(func() -> bool: return list.row_count() >= 3 + MORE)
	list.select_only(session.change_index("src/token.gd"))
	list.grab_focus()
	await _frames(5)
	_press_delete()
	await _form_shot(form, "one-new-file" + suffix)

	# The header with three files checked, then Discard… (the palette's way).
	session.pick_all(false)
	await _until(func() -> bool: return session.picked_count() == 0)
	session.pick_files(PackedStringArray(["src/login.gd", "src/token.gd", "old/auth.gd"]), true)
	await _until(func() -> bool: return session.picked_count() == 3)
	_anchor = view.list_header().get_global_rect().position + Vector2(160, 24)
	view.list_header().context_menu_requested.emit(_anchor - view.list_header().get_global_rect().position)
	await _shot("header-menu-three-checked" + suffix, view.context_menu())
	view.context_menu().hide()
	var palette: CommandPalette = _main.palette()
	palette.open()
	palette.set_query("discard")
	print("PALETTE %s · %s" % [palette.visible_labels(), palette.visible_details()])
	await _shot("palette-three-checked" + suffix, null)
	palette.close()
	Actions.run_action(&"changes.discard")
	await _form_shot(form, "three-checked" + suffix)

	# Everything checked: the list scrolls.
	session.pick_all(true)
	await _until(func() -> bool: return session.picked_count() == 3 + MORE)
	Actions.run_action(&"changes.discard")
	await _form_shot(form, "all-files" + suffix)

	# Lines of the diff: Delete with lines selected.
	list.select_only(session.change_index("src/login.gd"))
	session.select_change("src/login.gd", false)
	var diff: DiffView = view.diff_view()
	# The diff shows tabs as spaces.
	await _until(func() -> bool: return _row(diff, "    print(user)") >= 0)
	diff.select_lines(_row(diff, "func login(user: String) -> void:"), _row(diff, "    print(user)"))
	diff.grab_focus()
	await _frames(5)
	_press_delete()
	await _form_shot(form, "lines" + suffix)

	# While amending.
	var box: CommitBox = view.commit_box()
	box.begin_amend({"hash": String(session.status().get("oid", "")), "subject": "base"})
	await _until(func() -> bool: return box.is_amend() and box.can_commit())
	session.pick_all(false)
	await _until(func() -> bool: return session.picked_count() == 0)
	session.pick_files(PackedStringArray(["src/login.gd", "old/auth.gd"]), true)
	await _until(func() -> bool: return session.picked_count() == 2)
	Actions.run_action(&"changes.discard")
	await _form_shot(form, "amending" + suffix)
	box.cancel_amend()
	await _until(func() -> bool: return not box.is_amend())
	session.pick_all(true)
	await _until(func() -> bool: return session.picked_count() == 3 + MORE)

	# A rename and a new file in a closed Folded files group: the form marks
	# both (the list shows the group closed).
	var repo: String = session.repo_path()
	_git(repo, ["mv", "src/extra.gd", "src/helpers.gd"])
	_write(repo, "deps.lock", "lock\n")
	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	session.set_global_folded(groups)
	session.refresh()
	await _until(func() -> bool: return session.change_index("src/helpers.gd") >= 0 \
			and session.change_index("deps.lock") == -1 and session.change_count() == 5 + MORE)
	session.pick_all(false)
	await _until(func() -> bool: return session.picked_count() == 0)
	session.pick_files(PackedStringArray(["src/helpers.gd", "deps.lock"]), true)
	await _until(func() -> bool: return session.picked_count() == 2)
	# The closed group's header is the last row: bring it into view.
	list.scroll_to_row(list.row_count() - 1)
	await _shot("folded-and-renamed-list" + suffix, null)
	Actions.run_action(&"changes.discard")
	print("CODES %s" % [session.change_codes(PackedStringArray(["src/helpers.gd", "deps.lock"]))])
	await _form_shot(form, "folded-and-renamed" + suffix)
	session.pick_files(PackedStringArray(["deps.lock"]), false)
	await _until(func() -> bool: return session.picked_count() == 1)
	Actions.run_action(&"changes.discard")
	await _form_shot(form, "renamed" + suffix)
	session.pick_files(PackedStringArray(["src/helpers.gd"]), false)
	session.pick_files(PackedStringArray(["deps.lock"]), true)
	await _until(func() -> bool: return session.picked_count() == 1)
	Actions.run_action(&"changes.discard")
	await _form_shot(form, "folded-new-file" + suffix)
	_git(repo, ["mv", "src/helpers.gd", "src/extra.gd"])
	DirAccess.remove_absolute(repo.path_join("deps.lock"))
	session.set_global_folded([] as Array[Dictionary])
	session.refresh()
	await _until(func() -> bool: return session.change_count() == 3 + MORE)
	session.pick_all(true)
	await _until(func() -> bool: return session.picked_count() == 3 + MORE)


## Runs Discard… as its Delete shortcut does.
func _press_delete() -> void:
	var key: InputEventKey = InputEventKey.new()
	key.keycode = KEY_DELETE
	key.physical_keycode = KEY_DELETE
	key.pressed = true
	root.push_input(key)
	var up: InputEventKey = key.duplicate() as InputEventKey
	up.pressed = false
	root.push_input(up)


func _quit() -> void:
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


func _build_repo(repo: String) -> void:
	for folder: String in ["src", "old", "lots"]:
		DirAccess.make_dir_recursive_absolute(repo.path_join(folder))
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada"])
	_git(repo, ["config", "user.email", "ada@example.com"])
	_write(repo, "src/login.gd", LOGIN)
	_write(repo, "old/auth.gd", "extends Node\n")
	_write(repo, "src/extra.gd", "extends Node\n")
	for i: int in MORE:
		_write(repo, "lots/file-%02d.txt" % i, "one\n")
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	# A shelf of two files: one edited, one new.
	_write(repo, "src/extra.gd", "extends Node2D\n")
	_write(repo, "src/shelved.gd", "extends Node\n")
	_git(repo, ["add", "src/shelved.gd"])
	_git(repo, ["stash", "push", "-q", "-m", "WIP login form", "--", "src/extra.gd", "src/shelved.gd"])
	_write(repo, "src/login.gd", LOGIN_EDITED)
	DirAccess.remove_absolute(repo.path_join("old/auth.gd"))
	_write(repo, "src/token.gd", "extends RefCounted\n\nvar token: String = \"\"\n")
	for i: int in MORE:
		_write(repo, "lots/file-%02d.txt" % i, "two\n")


func _write(repo: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)


## The first row whose changed line reads `text`, or -1.
static func _row(diff: DiffView, text: String) -> int:
	for row: int in diff.row_count():
		var data: Dictionary = diff.row_data(row)
		for side: Dictionary in [data, data.get("left", {}), data.get("right", {})]:
			if int(side.get("kind", -1)) in [DiffView.KIND_ADDED, DiffView.KIND_REMOVED] \
					and String(side.get("text", "")) == text:
				return row
	return -1


## The form once open: its window and a 2x copy, with what it says printed;
## then cancelled.
func _form_shot(form: FormDialog, step: String) -> void:
	await _until(func() -> bool: return form.visible)
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = form.get_texture().get_image()
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	var big: Image = image.duplicate() as Image
	big.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	big.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step]))
	var facts: Array[String] = []
	for key: String in ["shelf", "file"]:
		if not form.item_facts(key).is_empty():
			facts.append("%s: %s" % [key, ", ".join(form.item_facts(key))])
	print("SHOT %s · %s · rows %s · facts %s · button %s" % [path, form.title, ", ".join(form.item_texts()),
			"; ".join(facts), form.get_ok_button().text])
	form.hide()
	await _frames(3)


## The window, with `popup` drawn in where it opened and its items printed.
func _shot(step: String, popup: PopupMenu) -> void:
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
		printerr("discard_forms_screenshots: %s: the menu did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path)


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("discard_forms_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
