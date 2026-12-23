extends Node
## Drag and drop in History in numbered shots, dark then light, each with a
## 2x crop around the pointer (or of the undo strip): two selected commits
## dragged to a gap, the undo strip after the move, a commit dragged onto
## another (squash), its message form and the strip, a drop that is refused
## (another branch's commit), the question before a move that conflicts, a
## label over the current branch's, over one not checked out and over one in
## another worktree, a commit over the current branch's label and the dialogs
## the drops open, a compact row, then the menu with several commits
## selected; forms and the menu are drawn in. Each shot prints the card's
## line or the dialog's. Builds a repository per theme in `<work>`
## (throwaway) and edits its history: launch with `GITBELLO_CONFIG` set to a
## scratch file.
##
##   --work=<empty dir> --out=<dir>

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _out: String = ""
var _step: int = 0
var _day: int = 0
var _suffix: String = ""
var _page: RepoTab = null
var _list: CommitList = null
var _pointer: Vector2 = Vector2.ZERO
## The repository's first HEAD, which each Undo goes back to.
var _head: String = ""


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var work: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			work = arg.trim_prefix("--work=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if work.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("history_drag_screenshots: pass --work=<empty dir> --out=<dir> with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	get_viewport().notify_mouse_entered()
	await get_tree().process_frame
	for theme_name: String in ["dark", "light"]:
		_suffix = "" if theme_name == "dark" else "-light"
		Actions.run_action(StringName("view.theme_" + theme_name))
		if Core.history_compact():
			Actions.run_action(&"history.toggle_compact")
		var repo: String = work.path_join(theme_name)
		_day = 0
		_build_repo(repo, work.path_join(theme_name + "-search"))
		_page = main.open_repo(repo)
		if not await _wait(func() -> bool: return _page.session.is_ready()):
			return
		_page.show_view(WorktreeView.View.HISTORY)
		_page.history().set_all_branches(true)
		_list = _page.history().commit_list()
		if not await _walk():
			return
	get_tree().quit(0)


func _walk() -> bool:
	var session: RepoSession = _page.session
	var ops: RepoOps = _page.ops()
	var drag: HistoryDrag = _page.history().drag()
	if not await _wait(func() -> bool: return _list.row_count() == 11 and _editable()):
		return false
	await _settle()
	_head = String(session.status()["oid"])

	# Two commits to a gap, then the result.
	_select(["Validate the form", "Add the login form"])
	await _over(_at("Add the login form", 0.35), _at("Cache the avatars", 0.05))
	await _shot("move-two-commits")
	_drop()
	if not await _wait(func() -> bool: return String(session.undoable_commit().get("rewrite", "")) == "move" and _editable()):
		return false
	await _shot("moved-undo-strip", true)
	if not await _undo():
		return false

	# Onto a commit: its form, then the result.
	await _over(_at("Fix a typo", 0.35), _at("Add the login form", 0.5))
	await _shot("squash-into")
	_drop()
	if not await _wait(func() -> bool: return ops.form().visible):
		return false
	await _dialog_shot(ops.form(), "squash-message")
	ops.form().submit()
	ops.form().hide()
	if not await _wait(func() -> bool:
			return String(session.undoable_commit().get("rewrite", "")) == "squash_into" and _editable()):
		return false
	await _shot("squashed-undo-strip", true)
	if not await _undo():
		return false

	# Refused, and a conflict.
	await _over(_at("Fix a typo", 0.35), _at("Index the files", 0.5))
	await _shot("not-on-main")
	_cancel()
	await _over(_at("Fix a typo", 0.35), _at("Validate the form", 0.95))
	await _shot("move-one-commit")
	_cancel()
	await _over(_at("Tweak the cache size", 0.35), _at("Validate the form", 0.05))
	_drop()
	if not await _wait(func() -> bool: return ops.confirm_dialog().visible):
		return false
	print("  question: ", ops.confirm_dialog().question_text())
	await _dialog_shot(ops.confirm_dialog(), "move-conflicts")
	ops.confirm_dialog().hide()

	# Labels.
	await _over(_label("topic"), _label("main"))
	await _shot("merge-into-main")
	_drop()
	if not await _wait(func() -> bool: return ops.merge_dialog().visible \
			and not ops.merge_dialog().get_ok_button().disabled):
		return false
	await _dialog_shot(ops.merge_dialog(), "merge-dialog")
	ops.merge_dialog().hide()
	await _over(_label("main"), _label("topic"))
	await _shot("switch-and-merge")
	_cancel()
	await _over(_label("topic"), _label("search"))
	await _shot("other-worktree")
	_cancel()
	await _over(_at("Draft the settings page", 0.35), _label("main"))
	await _shot("cherry-pick-onto-main")
	_drop()
	if not await _wait(func() -> bool: return ops.merge_dialog().visible \
			and not ops.merge_dialog().get_ok_button().disabled):
		return false
	await _dialog_shot(ops.merge_dialog(), "cherry-pick-dialog")
	ops.merge_dialog().hide()

	# Compact rows, then the menu.
	Actions.run_action(&"history.toggle_compact")
	await _settle()
	_select(["Validate the form", "Add the login form"])
	await _over(_at("Add the login form", 0.5), _at("Cache the avatars", 0.05))
	await _shot("compact-rows")
	_cancel()
	Actions.run_action(&"history.toggle_compact")
	await _settle()
	_select(["Fix a typo", "Validate the form", "Add the login form"])
	var at: Vector2 = _at("Validate the form", 0.5)
	_pointer = at
	_list.context_menu_requested.emit(_row("Validate the form"), at - _list.global_position)
	await _settle()
	var menu: ActionMenu = _page.active_view().context_menu()
	for i: int in menu.item_count:
		print("  menu: %s%s" % [menu.get_item_text(i), " (greyed)" if menu.is_item_disabled(i) else ""])
	await _dialog_shot(menu, "menu-several-selected")
	menu.hide()
	print("  drag idle: ", drag.hint().is_empty())
	return true


## History lists the branch as it is now and its commits can be edited.
func _editable() -> bool:
	return _list.hash_at(_row("Tweak the cache size")) == String(_page.session.status().get("oid", "")) and _page.session.arrange_gap(1).has("place")


func _undo() -> bool:
	if not await _wait(func() -> bool: return Actions.is_enabled(&"commit.undo")):
		return false
	Actions.run_action(&"commit.undo")
	var done: bool = await _wait(func() -> bool:
		return String(_page.session.status().get("oid", "")) == _head and _list.row_count() == 11 and _editable())
	await _settle()
	return done


# --- The pointer -----------------------------------------------------------------------

func _row(subject: String) -> int:
	for row: int in _list.row_count():
		if String(_list.row_data(row).get("subject", "")) == subject:
			return row
	return -1


func _at(subject: String, part: float) -> Vector2:
	var row: int = _row(subject)
	return _list.global_position + Vector2(_list.text_left() + 60.0,
			_list.row_top(row) + _list.row_extent(row) * part - _list.scroll_offset())


func _label(branch: String) -> Vector2:
	for row: int in _list.row_count():
		for hit: Array in _list.chip_rects(row):
			var at: Vector2 = (hit[0] as Rect2).get_center()
			if String(_list.label_at(row, at).get("short", "")) == branch:
				return _list.global_position + at
	printerr("history_drag_screenshots: no label ", branch)
	return Vector2.ZERO


func _select(subjects: Array[String]) -> void:
	for i: int in subjects.size():
		_button(_at(subjects[i], 0.35), true, i > 0)
		_button(_at(subjects[i], 0.35), false, i > 0)


func _button(at: Vector2, pressed: bool, ctrl: bool = false) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = pressed
	event.ctrl_pressed = ctrl
	event.position = at
	event.global_position = at
	get_viewport().push_input(event, true)


## Drags from `from` and rests over `to`.
func _over(from: Vector2, to: Vector2) -> void:
	_motion(from, Vector2.ZERO, false)
	_button(from, true)
	for i: int in range(1, 13):
		_motion(from.lerp(to, i / 12.0), (to - from) / 12.0, true)
		await get_tree().process_frame
	_pointer = to


func _motion(at: Vector2, relative: Vector2, held: bool) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT if held else 0 as MouseButtonMask
	motion.position = at
	motion.global_position = at
	motion.relative = relative
	get_viewport().push_input(motion, true)


## Drops where the pointer rests. By hand: the off-screen window's hover
## follows the OS cursor, so a pushed release may find no target
## (history_drag_smoke drives the real one).
func _drop() -> void:
	_page.history().drag().drop(get_viewport().gui_get_drag_data())
	_cancel()


func _cancel() -> void:
	get_viewport().gui_cancel_drag()
	_button(Vector2(4, 4), false)


# --- Shots -----------------------------------------------------------------------------

func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("history_drag_screenshots: timed out after shot %d" % _step)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


func _settle() -> void:
	for _i: int in 20:
		await get_tree().process_frame


## The window and a 2x crop: around the pointer, or with `strip` the undo
## strip's part of Changes' commit box.
func _shot(shot_name: String, strip: bool = false) -> void:
	if strip:
		_page.show_view(WorktreeView.View.CHANGES)
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	var area: Rect2 = Rect2(_pointer - Vector2(220, 110), Vector2(560, 220))
	if strip:
		var box: Rect2 = _page.active_view().changes().commit_box().get_global_rect()
		area = Rect2(box.position.x, box.position.y - 10.0, box.size.x, box.size.y + 10.0)
	_save(image, shot_name, area)
	print("SHOT %02d-%s%s: %s" % [_step, shot_name, _suffix, _page.history().drag().hint()])
	if strip:
		_page.show_view(WorktreeView.View.HISTORY)
		await _settle()


## The window with `popup` drawn in at its middle (a menu: at the pointer).
func _dialog_shot(popup: Window, shot_name: String) -> void:
	await _settle()
	var image: Image = get_viewport().get_texture().get_image()
	var top: Image = popup.get_texture().get_image()
	top.convert(image.get_format())
	var at: Vector2i = Vector2i(_pointer) if popup is PopupMenu else Vector2i(Vector2(image.get_size() - top.get_size()) * 0.5)
	at = at.clamp(Vector2i.ZERO, (image.get_size() - top.get_size()).max(Vector2i.ZERO))
	image.blit_rect(top, Rect2i(Vector2i.ZERO, top.get_size()), at)
	_save(image, shot_name, Rect2(at, top.get_size()))
	print("SHOT %02d-%s%s: %s" % [_step, shot_name, _suffix, popup.title])


func _save(image: Image, shot_name: String, area: Rect2) -> void:
	_step += 1
	var path: String = _out.path_join("%02d-%s%s" % [_step, shot_name, _suffix])
	image.save_png(path + ".png")
	var rect: Rect2i = Rect2i(area).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if rect.has_area():
		var crop: Image = image.get_region(rect)
		crop.resize(rect.size.x * 2, rect.size.y * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(path + "-crop.png")


# --- The repository --------------------------------------------------------------------

## `main` has seven commits (the last edits the avatar cache's file), `topic`
## (two commits) and `search` (in the worktree `away`) leave it early.
func _build_repo(repo: String, away: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada Lovelace"])
	_git(repo, ["config", "user.email", "ada@example.com"])
	_commit(repo, "main.gd", "Start the app")
	_commit(repo, "guide.md", "Write the guide")
	_git(repo, ["checkout", "-q", "-b", "topic"])
	_commit(repo, "settings.gd", "Draft the settings page")
	_commit(repo, "settings_theme.gd", "Let settings pick a theme")
	_git(repo, ["checkout", "-q", "-b", "search", "main"])
	_commit(repo, "index.gd", "Index the files")
	_commit(repo, "search.gd", "Search by name")
	_git(repo, ["checkout", "-q", "main"])
	_commit(repo, "login.gd", "Add the login form")
	_commit(repo, "validate.gd", "Validate the form")
	_commit(repo, "typo.gd", "Fix a typo")
	_commit(repo, "avatars.gd", "Cache the avatars")
	_commit(repo, "avatars.gd", "Tweak the cache size")
	_git(repo, ["worktree", "add", "-q", away, "search"])


func _commit(repo: String, file_name: String, subject: String) -> void:
	var file: FileAccess = FileAccess.open(repo.path_join(file_name), FileAccess.WRITE)
	file.store_string(subject + "\n")
	file.close()
	_day += 1
	var date: String = "2026-03-%02dT10:00:00+00:00" % _day
	OS.set_environment("GIT_AUTHOR_DATE", date)
	OS.set_environment("GIT_COMMITTER_DATE", date)
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", subject])


func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)
