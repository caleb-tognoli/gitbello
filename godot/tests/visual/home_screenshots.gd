extends Node
## Walks Home (UX.md Home) in numbered shots, dark then light, with 2x crops
## where a card or a window is what matters: an empty library; the cards
## (branches, changes, commits to push and pull, linked worktrees, two
## repositories with the same name, long names, SSH hosts, one that can't be
## reached, missing folders); a hovered card's ⋯ and a focused one; a card's
## linked worktrees and its menu (drawn in); folder groups; the filter; the
## list's ⋯ menu and Clean up repositories… while it checks, with its list,
## the toast with Undo and with nothing missing; a clone running, clones that
## failed (no such repository, a host that can't be reached) and Edit…'s
## form; then, dark only, the Add menu, the forms (the .gitignore template
## popover on Create, and on Initialize with the folder's files suggesting
## templates, filtered and picked), a scan and narrower windows, printing
## whether a card reaches under the scroll bar. Each shot prints the cards'
## texts, and the popover's rows, the menu's items or the form's.
## Builds its repositories in `--work` (kept when they are there already) and
## clones there: an empty throwaway folder only, with `GITBELLO_CONFIG` set to
## a scratch file (the library goes next to it).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const AUTHOR: PackedStringArray = ["-c", "user.name=Ada Example", "-c", "user.email=ada@example.com"]

var _main: Main
var _home: Home
var _ops: LibraryOps
var _work: String = ""
var _out: String = ""
var _step: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=").replace("\\", "/")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if _work.is_empty() or _out.is_empty():
		printerr("home_screenshots: pass -- --work=<empty dir> --out=<dir>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	_build()
	Core.enable_ssh_stand_in()
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	await get_tree().process_frame
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 800)
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_home = _main.home()
	_ops = _main.library_ops()

	Actions.run_action(&"view.theme_dark")
	await _shot("dark-empty")
	Actions.run_action(&"view.theme_light")
	await _shot("light-empty")
	Actions.run_action(&"view.theme_dark")
	await _fill_library()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _walk(theme)
	Actions.run_action(&"view.theme_dark")
	await _forms()
	await _narrow()
	get_tree().quit(0)


## The repositories opened, oldest first, then the ones only added.
func _fill_library() -> void:
	for path: String in ["clients/shop", "tools/notes",
			"tools/a-very-long-repository-name-that-cannot-fit", "games/pixel-garden", "tools/shop",
			"clients/meridian-app", "clients/harbor-web"]:
		Core.library_add(_repo(path))
		_main.open_repo(_repo(path))
		await _wait(func() -> bool: return _main.current_page().session.is_ready())
	while _main.tab_count() > 1:
		_main.close_tab(0)
	Core.library_pin(_repo("games/pixel-garden"), true)
	Core.library_add("ssh://build.standin" + _host_path(_repo("clients/meridian-app")))
	Core.library_add("ssh://offline.standin/srv/git/reports")
	for path: String in _missing():
		Core.library_add(path)


func _missing() -> PackedStringArray:
	return PackedStringArray([_work.path_join("moved/old-site"), _work.path_join("moved/shop"),
		"Q:/backup/archive" if OS.has_feature("windows") else "/media/backup/archive"])


func _walk(theme: String) -> void:
	_main.open_home()
	_home.on_shown()
	await _read()
	await _shot(theme + "-cards", _cards_rect())

	# ⋯ under the mouse, then on the focused card.
	var harbor: String = _repo("clients/harbor-web")
	_move_mouse(_home.row_for(_repo("clients/meridian-app")).get_global_rect().get_center())
	await _shot(theme + "-card-hovered", _home.row_for(_repo("clients/meridian-app")).get_global_rect().grow(8))
	_move_mouse(Vector2(4, 4))
	_home.filter_field().focus_text()
	await _frames(3)
	_key(KEY_DOWN)
	_key(KEY_RIGHT)
	await _shot(theme + "-card-focused", _cards_rect())

	# A card's linked worktrees and its menu.
	_home.open_worktrees(harbor)
	var card: HomeCard = _home.row_for(harbor)
	var button: Button = card.worktrees_button()
	await _shot(theme + "-worktrees", card.get_global_rect().grow(8), _home.worktrees_popover(),
			button.get_global_rect().position + Vector2(0.0, button.size.y))
	print("    worktrees: ", " | ".join(_home.worktrees_popover().texts()))
	_home.worktrees_popover().hide()
	for row: Dictionary in Core.library_rows():
		if Paths.same(String(row["path"]), harbor):
			_home.show_menu(row, Vector2(40, 40))
	await _shot(theme + "-card-menu", card.get_global_rect().grow(8), _home.row_menu(),
			card.get_global_rect().position + Vector2(60, 40))
	_home.row_menu().hide()

	_home.set_group(Home.Group.FOLDER)
	await _read()
	await _shot(theme + "-grouped")
	_home.set_group(Home.Group.NONE)
	_home.filter_field().set_text("shop")
	await _shot(theme + "-filtered")
	_home.filter_field().set_text("")
	await _read()

	# Clean up repositories….
	_home.open_list_menu()
	var more: Rect2 = _home.list_menu().origin.get_global_rect()
	await _shot(theme + "-list-menu", Rect2(), _home.list_menu(),
			Vector2(more.end.x - float(_home.list_menu().size.x), more.end.y))
	_home.list_menu().hide()
	Actions.run_action(&"repo.cleanup_library")
	var form: FormDialog = _ops.cleanup_form()
	await _wait(func() -> bool: return not form.item_texts().is_empty())
	await _shot(theme + "-clean-up", Rect2(), form)
	_print_form(form)
	form.submit()
	await _shot(theme + "-clean-up-toast")
	Actions.run_action(&"repo.cleanup_library")
	await _frames(20)
	Core.library_remove_all(_missing())
	Actions.run_action(&"repo.cleanup_library")
	await _wait(func() -> bool: return form.item_texts().is_empty() and form.get_ok_button().tooltip_text == tr("No missing folders"))
	await _shot(theme + "-clean-up-nothing", Rect2(), form)
	form.hide()
	for path: String in _missing():
		Core.library_add(path)
	_main.toasts().press_fix("Undo")
	await _read()

	# Clones: running (its progress as git would report it), then failed.
	_ops.clone(_repo("tools/notes"), _work.path_join("clones/%s" % theme))
	_ops.form().submit()
	var job: int = int(_ops.clones()[0]["job"])
	_ops._on_job_progress(job, "", "", 45, "Receiving objects:  45% (5121/11380), 12.10 MiB | 6.02 MiB/s")
	await get_tree().process_frame
	await get_tree().process_frame
	_save(theme + "-clone-running", Rect2())
	await _wait(func() -> bool: return _ops.clones().is_empty())
	await _frames(10)
	_main.open_home()
	for url: String in [_work.path_join("no such source"), "https://git.example.invalid/team/planner.git"]:
		_ops.clone(url, _work.path_join("clones/" + LibraryOps.clone_name(url)))
		_ops.form().submit()
	await _wait(func() -> bool:
		return _ops.clones().all(func(c: Dictionary) -> bool: return not String(c["error"]).is_empty()))
	await _read()
	for clone: Dictionary in _ops.clones():
		print("    clone %s: %s · %s" % [clone["name"], clone["error"], String(clone["details"]).replace("\n", " / ")])
	await _shot(theme + "-clones-failed", _home.clone_card(int(_ops.clones()[0]["job"])).get_global_rect().merge(
			_home.clone_card(int(_ops.clones()[1]["job"])).get_global_rect()).grow(8))
	_ops.edit_clone(int(_ops.clones()[0]["job"]))
	await _shot(theme + "-clone-edit", Rect2(), _ops.form())
	_ops.form().hide()
	for clone: Dictionary in _ops.clones():
		_ops.dismiss_clone(int(clone["job"]))
	Core.library_remove(_work.path_join("clones/%s" % theme))
	while _main.tab_count() > 1:
		_main.close_tab(_main.tab_count() - 1)


func _forms() -> void:
	_home.open_add_menu()
	await _shot("add-menu", Rect2(), _home.add_menu(),
			_home.add_button().get_global_rect().position + Vector2(0.0, _home.add_button().size.y))
	_home.add_menu().hide()
	_ops.clone(_repo("clients/shop"), _work.path_join("clones/form"))
	await _shot("clone-form", Rect2(), _ops.form())
	_ops.form().hide()
	_ops.create()
	await _shot("create-form", Rect2(), _ops.form())
	_ops.template_button().pressed.emit()
	print("CREATE TEMPLATES ", _ops.template_popover().row_labels().slice(0, 6))
	await _shot("create-templates", Rect2(), _ops.template_popover())
	_ops.template_popover().hide()
	_ops.form().hide()
	# A folder whose Cargo.toml and package.json suggest templates.
	var starter: String = _work.path_join("starter")
	DirAccess.make_dir_recursive_absolute(starter)
	for file: String in ["Cargo.toml", "package.json"]:
		FileAccess.open(starter.path_join(file), FileAccess.WRITE).close()
	_ops.init_folder(starter)
	await _shot("initialize-form", Rect2(), _ops.form())
	_ops.template_button().pressed.emit()
	print("SUGGESTED TEMPLATES ", _ops.template_popover().row_labels().slice(0, 8))
	await _shot("initialize-templates-suggested", Rect2(), _ops.template_popover())
	_ops.template_popover().set_filter("py")
	print("FILTERED TEMPLATES ", _ops.template_popover().row_labels())
	await _shot("initialize-templates-filtered", Rect2(), _ops.template_popover())
	_ops.template_popover().set_filter("")
	_ops.template_popover().choose("Rust")
	await _shot("initialize-form-rust", Rect2(), _ops.form())
	_ops.form().hide()
	_ops.scan(_work)
	await _wait(func() -> bool:
		return not _ops.scan_dialog().running() and not _ops.scan_dialog().rows().is_empty())
	await _shot("scan", Rect2(), _ops.scan_dialog())
	_ops.scan_dialog().hide()


## Narrower layouts (a UI scale shrinks the logical width below the window's
## minimum): the scroll bar shows and no card may reach under it.
func _narrow() -> void:
	root.size = Vector2i(1000, 600)
	for width: int in [1131, 1000, 940, 900]:
		root.content_scale_factor = 1000.0 / float(width)
		await _frames(20)
		var bar: VScrollBar = _home.scroll_container().get_v_scroll_bar()
		var end: float = _cards_rect().end.x
		print("CHECK width %d: bar %s at %.0f, cards end at %.0f -> %s" % [width, bar.visible,
				bar.get_global_rect().position.x, end,
				"ok" if not bar.visible or end < bar.get_global_rect().position.x else "OVERLAP"])
		await _shot("width-%d" % width)


# --- Repositories -----------------------------------------------------------

func _repo(path: String) -> String:
	return _work.path_join("code").path_join(path)


func _build() -> void:
	if DirAccess.dir_exists_absolute(_work.path_join("code")):
		return
	for path: String in ["clients/harbor-web", "clients/meridian-app", "clients/shop", "tools/notes",
			"tools/a-very-long-repository-name-that-cannot-fit", "games/pixel-garden", "tools/shop"]:
		DirAccess.make_dir_recursive_absolute(_repo(path))
		_git(_repo(path), ["init", "-q", "-b", "main"])
		_write(_repo(path).path_join("app.txt"), "one\ntwo\nthree\n")
		_commit(_repo(path), "Start")
	var harbor: String = _repo("clients/harbor-web")
	var remote: String = _work.path_join("remote.git")
	_git(harbor, ["clone", "-q", "--bare", ".", remote])
	_git(harbor, ["remote", "add", "origin", remote])
	_git(harbor, ["checkout", "-q", "-b", "feat/checkout"])
	_write(harbor.path_join("remote.txt"), "from the remote\n")
	_commit(harbor, "Add the remote's file")
	_git(harbor, ["push", "-q", "-u", "origin", "feat/checkout"])
	_git(harbor, ["reset", "-q", "--hard", "HEAD~1"])
	for i: int in 2:
		_write(harbor.path_join("local%d.txt" % i), "local\n")
		_commit(harbor, "Add local file %d" % i)
	_git(harbor, ["fetch", "-q"])
	for i: int in 3:
		_write(harbor.path_join("draft%d.txt" % i), "draft\n")
	# Its worktrees: changes, a conflict, clean, a folder that is gone.
	for branch: String in ["checkout-v2", "fix-login", "docs-update", "old-experiment"]:
		_git(harbor, ["worktree", "add", "-q", "-b", branch, _repo("clients/harbor-web-" + branch), "main"])
	_write(_repo("clients/harbor-web-checkout-v2").path_join("app.txt"), "one\n2\nthree\n")
	_write(_repo("clients/harbor-web-checkout-v2").path_join("cart.txt"), "cart\n")
	var login: String = _repo("clients/harbor-web-fix-login")
	_write(login.path_join("app.txt"), "one\nlogin\nthree\n")
	_commit(login, "Fix the login")
	_git(login, ["checkout", "-q", "-b", "other", "main"])
	_write(login.path_join("app.txt"), "one\nother\nthree\n")
	_commit(login, "Change the same line")
	_git(login, ["checkout", "-q", "fix-login"])
	_git(login, AUTHOR + PackedStringArray(["merge", "-q", "other"]), true)
	DirAccess.rename_absolute(_repo("clients/harbor-web-old-experiment"), _work.path_join("moved away"))
	_git(_repo("clients/meridian-app"), ["worktree", "add", "-q", "-b", "release", _repo("clients/meridian-release")])
	_write(_repo("tools/notes").path_join("todo.txt"), "todo\n")
	_git(_repo("tools/a-very-long-repository-name-that-cannot-fit"),
			["checkout", "-q", "-b", "feature/a-rather-long-branch-name-that-does-not-fit"])
	_write(_repo("tools/a-very-long-repository-name-that-cannot-fit").path_join("app.txt"), "changed\n")
	for i: int in 12:
		_git(_repo("games/pixel-garden"),
				["worktree", "add", "-q", "-b", "idea-%d" % i, _repo("games/pixel-garden-idea-%d" % i)])
		if i % 4 == 0:
			_write(_repo("games/pixel-garden-idea-%d" % i).path_join("new.txt"), "new\n")


func _commit(dir: String, message: String) -> void:
	_git(dir, ["add", "-A"])
	_git(dir, AUTHOR + PackedStringArray(["commit", "-q", "-m", message]))


func _git(dir: String, args: PackedStringArray, may_fail: bool = false) -> void:
	var output: Array = []
	if OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true) != 0 and not may_fail:
		printerr("home_screenshots: git %s: %s" % [" ".join(args), str(output)])


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func _host_path(path: String) -> String:
	if path.length() > 1 and path[1] == ":":
		return "/" + path[0].to_lower() + path.substr(2)
	return path


# --- Shots ------------------------------------------------------------------

## Waits until every card on screen shows what was read, worktrees included.
func _read() -> void:
	await _frames(10)
	await _wait(func() -> bool:
		for path: String in _home.listed():
			if Core.repo_summary(path).is_empty() \
					and _home.scroll_container().get_global_rect().intersects(_home.row_for(path).get_global_rect()):
				return false
		var harbor: Array[Dictionary] = Core.home_worktrees(_repo("clients/harbor-web"))
		return harbor.any(func(w: Dictionary) -> bool: return bool(w["conflict"])) \
				and harbor.any(func(w: Dictionary) -> bool: return int(w["changed"]) == 2) \
				and Core.home_worktrees(_repo("games/pixel-garden")).filter(func(w: Dictionary) -> bool:
					return int(w["changed"]) > 0).size() == 3)
	await _frames(10)


func _cards_rect() -> Rect2:
	var out: Rect2 = Rect2()
	for path: String in _home.listed():
		var rect: Rect2 = _home.row_for(path).get_global_rect()
		out = out.merge(rect) if out.has_area() else rect
	return out


## Saves the window, with `popup` drawn in at `at` (centred without one), and
## a 2x crop of `area` and the popup.
func _shot(step: String, area: Rect2 = Rect2(), popup: Window = null, at: Vector2 = Vector2.INF) -> void:
	await _frames(20)
	await RenderingServer.frame_post_draw
	_save(step, area, popup, at)


func _save(step: String, area: Rect2, popup: Window = null, at: Vector2 = Vector2.INF) -> void:
	var image: Image = root.get_texture().get_image()
	var crop_area: Rect2i = Rect2i(area)
	if popup != null and popup.visible:
		var picture: Image = popup.get_texture().get_image()
		picture.convert(image.get_format())
		var where: Vector2i = Vector2i(at) if at.is_finite() \
				else Vector2i(Vector2(image.get_size() - picture.get_size()) / 2.0)
		where = where.clamp(Vector2i.ZERO, (image.get_size() - picture.get_size()).max(Vector2i.ZERO))
		image.blit_rect(picture, Rect2i(Vector2i.ZERO, picture.get_size()), where)
		var drawn: Rect2i = Rect2i(where, picture.get_size())
		crop_area = crop_area.merge(drawn) if crop_area.has_area() else drawn
		if popup is ActionMenu:
			print("    menu: ", " | ".join((popup as ActionMenu).labels(true)))
	elif popup != null:
		printerr("home_screenshots: %s: the window did not open" % step)
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path)
	crop_area = crop_area.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if crop_area.has_area():
		var crop: Image = image.get_region(crop_area)
		crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
		crop.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step]))
	if area.has_area():
		for repo: String in _home.listed():
			_print_card(_home.row_for(repo))


func _print_card(card: HomeCard) -> void:
	var texts: PackedStringArray = PackedStringArray()
	for label: Node in card.find_children("*", "Label", true, false):
		if (label as Label).is_visible_in_tree():
			texts.append((label as Label).text)
	print("    card ", " · ".join(texts))


func _print_form(form: FormDialog) -> void:
	var texts: PackedStringArray = form.item_texts()
	for i: int in texts.size():
		print("    [%s] %s  %s" % ["x" if bool(form.values().get("repo%d" % i, true)) else " ", texts[i],
				" · ".join(form.item_facts("repo%d" % i))])
	print("    button: ", form.get_ok_button().text)


func _move_mouse(at: Vector2) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	root.push_input(motion, true)


func _key(code: Key) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventKey = InputEventKey.new()
		event.keycode = code
		event.physical_keycode = code
		event.pressed = pressed
		root.push_input(event)


func _wait(condition: Callable) -> void:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while Time.get_ticks_msec() < deadline:
		if condition.call():
			return
		await get_tree().process_frame
	printerr("home_screenshots: timed out at shot %d" % _step)


func _frames(count: int) -> void:
	for i: int in count:
		await get_tree().process_frame
