extends Node
## Clone and Scan with their location chip (docs/SSH.md), through the
## stand-in hosts (`*.standin`), in numbered screenshots, dark then light,
## each window with a 2x copy: Clone on this computer, the chip's list (drawn
## in), a host with its free folder and git, the host's folders completing,
## a taken folder, Other host… with its Host row, an unknown key with Trust,
## the running clone's row and a failed one's with Open terminal; Scan before
## a scan, a missing folder, this computer's repositories, then the same
## folder on the host, one of them already in the list. Each shot prints
## where the field points, the check row and the button's reason.
## Builds its repositories in `--work`: an empty throwaway folder only, with
## `GITBELLO_CONFIG` set to a scratch file (it clones there, adds the clones
## to the library, trusts the stand-in's key and saves the theme).
## `-- --work=<empty dir> --out=<dir>`

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]
const BOX: String = "box.standin"

var _main: Main
var _ops: LibraryOps
var _work: String = ""
var _out: String = ""
var _step: int = 0
@onready var root: Window = get_tree().root


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	# Every frame draws, so a shot's `frame_post_draw` comes when nothing moves.
	OS.low_processor_usage_mode = false
	_run.call_deferred()


func _run() -> void:
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
		elif arg.begins_with("--work="):
			_work = arg.trim_prefix("--work=")
	if _out.is_empty() or _work.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("host_clone_screenshots: needs --work, --out and GITBELLO_CONFIG")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	Core.enable_ssh_stand_in()
	_build()
	Core.library_add("ssh://%s%s" % [BOX, _host_path(_work.path_join("code/shop"))])
	Core.library_add("ssh://build.standin" + _host_path(_work.path_join("code/shop")))
	_main = MAIN.instantiate() as Main
	root.add_child(_main)
	root.content_scale_factor = 1.0
	root.size = Vector2i(1280, 800)
	_ops = _main.library_ops()
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		_main.open_home()
		await _frames(10)
		await _clone(theme)
		await _scan(theme)
	get_tree().quit(0)


func _clone(theme: String) -> void:
	var source: String = _work.path_join("remote/shop.git")
	_ops.clone(source)
	var to: LocationField = _ops.clone_destination()
	await _shot_clone(theme + "-clone-this-computer")
	await _shot_chip(theme + "-clone-chip", _ops.form(), to)
	to.pick_host(BOX)
	to.set_folder("~/shop-%s-%d" % [theme, _step])
	to.check_now()
	await _until(func() -> bool: return to.check_row.text().contains(" · git "))
	await _shot_clone(theme + "-clone-host")
	to.type_folder(_host_path(_work) + "/code/")
	to.list_now()
	await _until(func() -> bool: return not to.completion().rows().is_empty())
	await _shot_clone(theme + "-clone-host-folders")
	to.type_folder(_host_path(_work.path_join("code/shop")))
	to.completion().hide()
	to.check_now()
	await _until(func() -> bool: return _ops.form().error_text() == to.check_row.text())
	await _shot_clone(theme + "-clone-taken-folder")
	to.pick_host("offline.standin")
	to.check_now()
	await _until(func() -> bool: return to.check_row.text().begins_with("Can't reach"))
	await _shot_clone(theme + "-clone-other-host-unreachable")
	to.pick_host("newkey.standin")
	to.check_now()
	await _until(func() -> bool: return to.check_row.trust_button().visible or to.check_row.text().contains(" · git "))
	await _shot_clone(theme + "-clone-unknown-key")
	# A clone that ends, then one that can't.
	to.pick_host(BOX)
	to.type_folder(_host_path(_work.path_join("clones/shop-" + theme)))
	to.completion().hide()
	to.check_now()
	await _until(func() -> bool: return _ops.form().error_text().is_empty())
	_ops.form().submit()
	await _until(func() -> bool: return _ops.clones().is_empty())
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_main.open_home()
	_ops.clone(_work.path_join("remote/gone.git"))
	to = _ops.clone_destination()
	to.pick_host(BOX)
	print("  the next clone there: ", to.folder())
	to.check_now()
	await _until(func() -> bool: return _ops.form().error_text().is_empty())
	_ops.form().submit()
	await _until(func() -> bool:
		return _ops.clones().size() == 1 and not String(_ops.clones()[0]["error"]).is_empty())
	await _frames(20)
	var button: Button = _button("Open terminal")
	var row: Rect2 = (button.get_parent().get_parent() as Control).get_global_rect() if button != null else Rect2()
	await _shot(theme + "-clone-failed-row", row.grow(6))
	print("  failed: ", _ops.clones()[0]["error"])
	_ops.dismiss_clone(int(_ops.clones()[0]["job"]))


func _scan(theme: String) -> void:
	var scan: ScanDialog = _ops.scan_dialog()
	var code: String = _work.path_join("code")
	_ops.scan()
	scan.where().pick_host("")
	scan.where().pick_folder(code)
	await _shot_scan(theme + "-scan-before")
	scan.where().type_folder(code + "-gone")
	await _shot_scan(theme + "-scan-missing-folder")
	scan.where().pick_folder(code)
	scan.start()
	await _until(func() -> bool: return not scan.running())
	await _shot_scan(theme + "-scan-this-computer")
	scan.where().pick_host(BOX)
	scan.where().type_folder(_host_path(code))
	scan.where().completion().hide()
	scan.where().check_now()
	await _until(func() -> bool: return scan.where().check_row.text().contains(" · git "))
	scan.start()
	await _until(func() -> bool: return not scan.running())
	await _shot_scan(theme + "-scan-host")
	scan.where().type_folder(_host_path(code) + "/gone")
	scan.where().completion().hide()
	scan.where().check_now()
	await _until(func() -> bool: return scan.where().check_row.text() == "Folder not found")
	await _shot_scan(theme + "-scan-host-missing-folder")
	scan.hide()


## A bare remote, and `code` with a repository and its linked worktree,
## another one and a bare one in a folder.
func _build() -> void:
	var code: String = _work.path_join("code")
	for folder: String in ["remote", "code/shop", "code/tools/build scripts", "clones"]:
		DirAccess.make_dir_recursive_absolute(_work.path_join(folder))
	for repo: String in ["shop", "tools/build scripts"]:
		var dir: String = code.path_join(repo)
		_git(dir, ["init", "-q", "-b", "main"])
		_git(dir, AUTHOR + PackedStringArray(["commit", "-q", "--allow-empty", "-m", "Start"]))
	_git(code.path_join("shop"), ["worktree", "add", "-q", "-b", "login", "../shop-login"])
	_git(code, ["init", "-q", "--bare", "-b", "main", "store.git"])
	_git(_work, ["clone", "-q", "--bare", "code/shop", "remote/shop.git"])
	print("work: ", _work)


func _button(text: String) -> Button:
	for button: Node in _main.home().find_children("*", "Button", true, false):
		if (button as Button).text == text or (button as Button).tooltip_text == text:
			return button as Button
	printerr("host_clone_screenshots: no button ", text)
	return null


## `path` as the stand-in's host sees it: Git Bash's `/c/…` on Windows.
static func _host_path(path: String) -> String:
	var slashed: String = path.replace("\\", "/")
	if slashed.length() > 1 and slashed[1] == ":":
		return "/" + slashed[0].to_lower() + slashed.substr(2)
	return slashed


static func _git(dir: String, args: PackedStringArray) -> void:
	var output: Array = []
	if OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true) != 0:
		printerr("git %s: %s" % [" ".join(args), str(output)])


func _shot_clone(step: String) -> void:
	await _shot_window(_ops.form(), step)
	_print_field(_ops.clone_destination(), _ops.form().error_text())


func _shot_scan(step: String) -> void:
	var scan: ScanDialog = _ops.scan_dialog()
	await _shot_window(scan, step)
	_print_field(scan.where(), scan.scan_button().tooltip_text)
	print("  status: %s · checked: %s · window: %s" % [scan.status_text(), str(scan.checked()), scan.size])


func _print_field(field: LocationField, error: String) -> void:
	print("  %s · folder: %s · location: %s · check: %s · error: %s" % [
			field.chip().get_item_text(field.chip().selected), field.folder(), field.location(),
			field.check_row.text().replace("\n", " "), error])


## `window` with the chip's list drawn in under it.
func _shot_chip(step: String, window: Window, field: LocationField) -> void:
	field.chip().show_popup()
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = window.get_texture().get_image()
	var popup: PopupMenu = field.chip().get_popup()
	var list: Image = popup.get_texture().get_image()
	list.convert(image.get_format())
	var chip: Rect2 = field.chip().get_global_rect()
	var at: Vector2i = Vector2i(Vector2(chip.position.x, chip.end.y))
	var whole: Image = Image.create_empty(image.get_width(), maxi(image.get_height(), at.y + list.get_height()),
			false, image.get_format())
	whole.fill(image.get_pixel(0, 0))
	whole.blit_rect(image, Rect2i(Vector2i.ZERO, image.get_size()), Vector2i.ZERO)
	whole.blend_rect(list, Rect2i(Vector2i.ZERO, list.get_size()), at)
	_save(whole, step, Rect2(Vector2.ZERO, whole.get_size()))
	var names: PackedStringArray = PackedStringArray()
	for i: int in popup.item_count:
		names.append("──" if popup.is_item_separator(i) else popup.get_item_text(i))
	print("  chip: ", " | ".join(names))
	popup.hide()


## The main window as `NN-step.png`, and `crop` of it at 2x.
func _shot(step: String, crop: Rect2) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	_save(root.get_texture().get_image(), step, crop)


## A dialog (a window of its own) and a 2x copy of it.
func _shot_window(window: Window, step: String) -> void:
	await _frames(12)
	await RenderingServer.frame_post_draw
	var image: Image = window.get_texture().get_image()
	_save(image, step, Rect2(Vector2.ZERO, image.get_size()))


func _save(image: Image, step: String, crop: Rect2) -> void:
	_step += 1
	var path: String = _out.path_join("%02d-%s.png" % [_step, step])
	image.save_png(path)
	print("SHOT ", path)
	var area: Rect2i = Rect2i(crop).intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	if area.has_area():
		var part: Image = image.get_region(area)
		part.resize(area.size.x * 2, area.size.y * 2, Image.INTERPOLATE_NEAREST)
		part.save_png(_out.path_join("%02d-%s-2x.png" % [_step, step]))


func _until(condition: Callable, seconds: float = 20.0) -> void:
	var deadline: int = Time.get_ticks_msec() + int(seconds * 1000.0)
	while not bool(condition.call()) and Time.get_ticks_msec() < deadline:
		await get_tree().process_frame
	if not bool(condition.call()):
		printerr("host_clone_screenshots: timed out")


func _frames(count: int) -> void:
	for frame: int in count:
		await get_tree().process_frame
