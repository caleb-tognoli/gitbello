extends Node
## Absorb and Fold in changes (UX.md History editing) in numbered shots,
## dark then light; menus drawn in with their items printed, each preview
## printed section by section. Dark: the Changes list header's menu and the
## menu bar's Commit menu with Absorb changes…, the preview while it reads
## and filled in (two commits take changes, the pushed one unticked, Stays),
## a file's hover card (drawn in where it shows) and a staying file's, the
## pushed commit ticked with its warning, nothing selected (only a pushed
## commit's change ticked), the undo strip after Absorb; History's commit
## menu with Rewrite ▸, a commit's preview (Absorb…, what it keeps) and the
## strip after it; the strip after Fold in changes and the question of a
## fold-in a later commit conflicts with. Light: the preview, a hover card,
## the pushed commit ticked and the strip after Absorb.
## Builds its own repository with a remote in `--work` and rewrites its
## history: an empty throwaway folder only, with `GITBELLO_CONFIG` and
## `GIT_CONFIG_GLOBAL` set to scratch files (it quits without the latter).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const IDENTITY: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]

var _main: Main
var _page: RepoTab
var _out: String = ""
var _step: int = 0
## Where the next menu opens, in window coordinates (an off-screen window's
## popups are moved onto the screen, so they are drawn in here).
var _anchor: Vector2 = Vector2.ZERO
## A submenu drawn to the right of the next shot's menu (its title), or "".
var _beside: String = ""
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
		printerr("absorb_screenshots: pass --work=<empty dir> --out=<dir>, with GIT_CONFIG_GLOBAL set")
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
	_page = _main.open_repo(repo)
	var session: RepoSession = _page.session
	var ops: RepoOps = _page.ops()
	var dialog: AbsorbDialog = ops.absorb_dialog()
	await _until(func() -> bool: return session.is_ready() and session.change_count() == 4)
	_page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = _page.changes()
	session.pick_files(PackedStringArray(["todo.txt"]), true)
	await _until(func() -> bool: return session.picked_count() == 4)
	var head: String = String(session.status().get("oid", ""))
	await _editable()

	# The entry points.
	_anchor = view.list_header().get_global_rect().position + Vector2(160, 24)
	view.list_header().context_menu_requested.emit(_anchor - view.list_header().get_global_rect().position)
	await _shot("changes-header-menu", view.context_menu())
	view.context_menu().hide()
	var bar: AppMenuBar = _main.menu_bar()
	var commit_menu: int = 0
	for i: int in bar.get_menu_count():
		if String(AppMenuBar.MENUS[i][0]) == "Commit":
			commit_menu = i
	var popup: ActionMenu = bar.menu("Commit")
	bar.labels("Commit")
	_anchor = Vector2(8 + 60 * commit_menu, bar.size.y)
	popup.popup(Rect2i(Vector2i(bar.get_screen_position()) + Vector2i(_anchor), Vector2i.ZERO))
	await _shot("menu-bar-commit", popup)
	popup.hide()

	# The preview of the ticked changes: opened at once to show the spinner
	# (a check this fast opens the dialog on the filled preview).
	var tune: String = _git_out(repo, ["rev-parse", "HEAD~1"])
	var add_config: String = _git_out(repo, ["rev-parse", "HEAD~4"])
	Actions.run_action(&"changes.absorb")
	print("opening: ", dialog.is_opening(), " visible: ", dialog.visible)
	dialog._show()
	await _frames(2)
	await _shot_window(dialog, "preview-checking")
	await _until(func() -> bool: return not dialog.is_checking())
	await _shot_window(dialog, "preview")
	await _shot_card(dialog, tune, "parser.txt", "preview-card")
	await _shot_card(dialog, "", "todo.txt", "preview-card-stays")
	# The pushed "Add config" ticked: the force push.
	dialog.commit_box(add_config).button_pressed = true
	await _shot_window(dialog, "preview-pushed-ticked")
	dialog.hide()

	# Nothing to move: only config.txt, which a pushed commit owns.
	session.pick_files(session.shown_picked_paths(), false)
	session.pick_files(PackedStringArray(["config.txt"]), true)
	await _until(func() -> bool: return session.picked_count() == 1)
	Actions.run_action(&"changes.absorb")
	await _until(func() -> bool: return dialog.visible and not dialog.is_checking())
	await _shot_window(dialog, "preview-nothing-selected")
	dialog.hide()

	# Absorb: the strip, then Undo.
	session.pick_files(PackedStringArray(["parser.txt", "login.txt", "todo.txt"]), true)
	await _until(func() -> bool: return session.picked_count() == 4)
	await _absorb(dialog, "after-absorb")
	await _undo(head)

	# History: Rewrite ▸, then Absorb… on HEAD ("Polish").
	_page.active_view().show_in_history(head, true)
	await _until(func() -> bool: return String(_page.commit_target().get("hash", "")) == head)
	var commits: CommitList = _page.history().commit_list()
	var at: Vector2 = commits.get_screen_position() + Vector2(260, commits.row_height() * 0.5)
	_anchor = commits.get_global_rect().position + Vector2(260, commits.row_height() * 0.5)
	_beside = "Rewrite"
	_page.active_view()._on_commit_menu(at)
	await _shot("history-rewrite-menu", _page.active_view().context_menu())
	_page.active_view().close_menu()
	Actions.run_action(&"commit.absorb")
	await _until(func() -> bool: return dialog.visible and not dialog.is_checking())
	await _shot_window(dialog, "commit-preview")
	await _absorb(dialog, "after-commit-absorb")
	await _undo(head)

	# Fold in changes: login.txt into "Tune parser", at once.
	session.pick_files(session.shown_picked_paths(), false)
	session.pick_files(PackedStringArray(["login.txt"]), true)
	_page.active_view().show_in_history(tune, true)
	await _until(func() -> bool:
		return String(_page.commit_target().get("hash", "")) == tune and Actions.is_enabled(&"commit.fold_in"))
	Actions.run_action(&"commit.fold_in")
	await _until(func() -> bool: return String(session.undoable_commit().get("rewrite", "")) == "fold_in")
	_page.show_view(WorktreeView.View.CHANGES)
	await _shot("after-fold-in", null)
	await _undo(head)

	# A fold-in that conflicts: parser.txt into "Add parser", whose line 5
	# "Tune parser" changed later. It asks first.
	session.pick_files(session.shown_picked_paths(), false)
	session.pick_files(PackedStringArray(["parser.txt"]), true)
	var add_parser: String = _git_out(repo, ["rev-parse", "HEAD~3"])
	_page.active_view().show_in_history(add_parser, true)
	await _until(func() -> bool:
		return String(_page.commit_target().get("hash", "")) == add_parser and Actions.is_enabled(&"commit.fold_in"))
	Actions.run_action(&"commit.fold_in")
	await _until(func() -> bool: return ops.confirm_dialog().visible)
	await _shot_dialog(ops.confirm_dialog(), "fold-in-conflict")
	ops.confirm_dialog().hide()
	_page.show_view(WorktreeView.View.CHANGES)

	# Light.
	Actions.run_action(&"view.theme_light")
	session.pick_files(PackedStringArray(["config.txt", "parser.txt", "login.txt", "todo.txt"]), true)
	await _until(func() -> bool: return session.picked_count() == 4)
	Actions.run_action(&"changes.absorb")
	await _until(func() -> bool: return dialog.visible and not dialog.is_checking())
	await _shot_window(dialog, "preview-light")
	await _shot_card(dialog, tune, "parser.txt", "preview-card-light")
	dialog.commit_box(add_config).button_pressed = true
	await _shot_window(dialog, "preview-pushed-ticked-light")
	dialog.commit_box(add_config).button_pressed = false
	await _absorb(dialog, "after-absorb-light")
	_quit()


## Presses Absorb in the open preview and shoots Changes with the strip.
func _absorb(dialog: AbsorbDialog, step: String) -> void:
	var session: RepoSession = _page.session
	dialog.get_ok_button().pressed.emit()
	await _until(func() -> bool: return String(session.undoable_commit().get("rewrite", "")) == "absorb")
	_page.show_view(WorktreeView.View.CHANGES)
	await _until(func() -> bool: return not _page.changes().commit_box().undo_text().is_empty())
	await _shot(step, null)


func _undo(head: String) -> void:
	var session: RepoSession = _page.session
	await _until(func() -> bool: return Actions.is_enabled(&"commit.undo"))
	Actions.run_action(&"commit.undo")
	await _until(func() -> bool:
		return String(session.status().get("oid", "")) == head and session.change_count() == 4)
	await _editable()
	await _frames(10)


## Waits until HEAD's history can be edited again (read with HEAD's info).
func _editable() -> void:
	var session: RepoSession = _page.session
	var editable: Callable = func() -> bool:
		var oid: String = String(session.status().get("oid", ""))
		return not session.rewrite_messages(oid).is_empty() and Actions.is_enabled(&"changes.absorb")
	await _until(editable)


func _quit() -> void:
	while _main.tab_count() > 0:
		_main.close_tab(0)
	get_tree().quit(0)


## "Add config" and "Add parser" pushed; "Fix login", "Tune parser" and
## "Polish" not. Local changes: parser.txt line 5 ("Tune parser" owns it),
## login.txt line 2 ("Fix login"), config.txt line 9 (pushed "Add config")
## and todo.txt, new.
func _build_repo(work: String, repo: String) -> void:
	var origin: String = work.path_join("origin.git")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(work, ["init", "-q", "--bare", "-b", "main", origin])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada"])
	_git(repo, ["config", "user.email", "ada@example.com"])
	_git(repo, ["remote", "add", "origin", origin])
	_write(repo, "config.txt", _numbered("c", 10, {}))
	_commit(repo, "Add config")
	_write(repo, "parser.txt", _numbered("p", 10, {}))
	_commit(repo, "Add parser")
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_write(repo, "config.txt", _numbered("c", 10, {3: "c3 fixed"}))
	_write(repo, "login.txt", _numbered("l", 4, {}))
	_commit(repo, "Fix login")
	_write(repo, "parser.txt", _numbered("p", 10, {5: "p5 tuned"}))
	_commit(repo, "Tune parser")
	_write(repo, "config.txt", _numbered("c", 10, {3: "c3 polished"}))
	_write(repo, "new.txt", "new\n")
	_commit(repo, "Polish")
	_write(repo, "parser.txt", _numbered("p", 10, {5: "p5 tuned again"}))
	_write(repo, "login.txt", _numbered("l", 4, {2: "l2 checked"}))
	_write(repo, "config.txt", _numbered("c", 10, {3: "c3 polished", 9: "c9 longer"}))
	_write(repo, "todo.txt", "todo\n")


static func _numbered(prefix: String, count: int, changed: Dictionary) -> String:
	var text: String = ""
	for i: int in range(1, count + 1):
		text += String(changed.get(i, "%s%d" % [prefix, i])) + "\n"
	return text


func _commit(repo: String, subject: String) -> void:
	_git(repo, ["add", "-A"])
	_git(repo, IDENTITY + PackedStringArray(["commit", "-q", "-m", subject]))


func _write(repo: String, file: String, text: String) -> void:
	var handle: FileAccess = FileAccess.open(repo.path_join(file), FileAccess.WRITE)
	handle.store_string(text)
	handle.close()


static func _git(repo: String, args: PackedStringArray) -> void:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)


static func _git_out(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""


## The window, with `popup` drawn in where it opened (and `_beside`'s
## submenu to its right) and its items printed.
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
		_print_items(step, popup, "")
		var child: ActionMenu = popup.submenu(_beside) if not _beside.is_empty() else null
		if child != null:
			child.popup(Rect2i(Vector2i(-10000, -10000), Vector2i.ZERO))
			await _frames(5)
			var sub_image: Image = child.get_texture().get_image()
			child.hide()
			sub_image.convert(image.get_format())
			var side: Vector2i = where + Vector2i(menu.get_width() - 4, 0)
			side.x = clampi(side.x, 0, maxi(0, image.get_width() - sub_image.get_width()))
			side.y = clampi(side.y, 0, maxi(0, image.get_height() - sub_image.get_height()))
			image.blit_rect(sub_image, Rect2i(Vector2i.ZERO, sub_image.get_size()), side)
		_beside = ""
	elif popup != null:
		printerr("absorb_screenshots: %s: the menu did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path, " · strip: ", _page.changes().commit_box().undo_text(),
			" · changes: ", " | ".join(_page.session.change_paths(0, _page.session.change_count())))


func _print_items(step: String, popup: PopupMenu, indent: String) -> void:
	for i: int in popup.item_count:
		if popup.is_item_separator(i):
			continue
		var line: String = popup.get_item_text(i)
		if popup.is_item_disabled(i):
			line += "  (disabled: %s)" % popup.get_item_tooltip(i)
		print("  %s: %s%s" % [step, indent, line])
		var child: PopupMenu = popup.get_item_submenu_node(i)
		if child != null:
			_print_items(step, child, indent + "  ")


## The dialog alone, and a 2x copy; prints what it shows.
func _shot_window(dialog: AbsorbDialog, step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var image: Image = dialog.get_texture().get_image()
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	var big: Image = image.duplicate() as Image
	big.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	big.save_png(path.trim_suffix(".png") + "-2x.png")
	print("SHOT ", path, " · ", dialog.title, " · checking: ", dialog.is_checking())
	print("  targets: ", dialog.target_texts())
	print("  stays: ", dialog.stays_title(), " ", dialog.stay_texts())
	print("  warning: ", dialog.warning_text())
	print("  button: ", dialog.get_ok_button().text, " disabled: ", dialog.get_ok_button().disabled)
	print("  left out: ", dialog.skipped())


## The dialog with the hover card of `path` in commit `oid`'s section
## (Stays' for an empty `oid`) drawn in under the row, as the tooltip shows
## it, and a 2x copy; prints the card.
func _shot_card(dialog: AbsorbDialog, oid: String, path: String, step: String) -> void:
	var row: Control = dialog.file_row(oid, path)
	var card: TooltipCard = dialog.card(oid, path)
	if row == null or card == null:
		printerr("absorb_screenshots: %s: no row %s:%s" % [step, oid, path])
		return
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"TooltipPanel"
	# Out of the row's layout, over the dialog, where the tooltip shows.
	panel.top_level = true
	panel.add_child(card)
	row.add_child(panel)
	await _frames(2)
	panel.global_position = row.get_global_rect().position + Vector2(120, row.size.y + 6)
	panel.size = panel.get_combined_minimum_size()
	print("  card %s: %s" % [step, card.texts()])
	for child: Node in card.get_children():
		if child is RichTextLabel:
			print("    | ", (child as RichTextLabel).get_parsed_text().replace("\n", "\n    | "))
	await _shot_window(dialog, step)
	panel.queue_free()


## A plain dialog (a question), and a 2x copy; prints its text and buttons.
func _shot_dialog(dialog: AcceptDialog, step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_step += 1
	var image: Image = dialog.get_texture().get_image()
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	var big: Image = image.duplicate() as Image
	big.resize(image.get_width() * 2, image.get_height() * 2, Image.INTERPOLATE_NEAREST)
	big.save_png(path.trim_suffix(".png") + "-2x.png")
	var form: FormDialog = dialog as FormDialog
	print("SHOT ", path, " · ", dialog.title, " · ", form.question_text() if form != null else dialog.dialog_text,
			" · ", form.button_texts() if form != null else PackedStringArray([dialog.get_ok_button().text]))


func _until(condition: Callable, seconds: float = 30.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("absorb_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
