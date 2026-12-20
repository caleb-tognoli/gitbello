extends Node
## Shoots the title row (Windows) in numbered shots, dark then light, each
## with a 2x crop of the row: the row over History, Maximize and Close with
## their hover style drawn in (pushed moves hover nothing in a window the OS
## mouse is not over), the row of an app without the focus, and
## Settings → Interface → Use the system title bar on (the menus in a row of
## their own). Each shot prints the row's buttons with their tooltips, the
## strip's style and the two captions (the drag area and the empty space after
## the tabs) the frame hook gets. The window stays windowed: maximized states need a real
## window (the manual test script).
## Usage: godot --path godot res://tests/visual/title_row_screenshots.tscn --
##        --repo=<CLI fixture repo> --out=<dir>
## Read-only on the repository; it saves the setting: scratch GITBELLO_CONFIG only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
## The crop's height under the window's top edge (scaled pixels).
const CROP_HEIGHT: int = 72

var _main: Main = null
var _out: String = ""
var _step: int = 1


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty() or OS.get_environment("GITBELLO_CONFIG").is_empty():
		printerr("title_row_screenshots: pass -- --repo=<repo> --out=<dir>, with GITBELLO_CONFIG set")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	TitleRow.platform_override = "Windows"
	Core.set_settings({"system_title_bar": false})
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	var page: RepoTab = _main.open_repo(repo)
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while Time.get_ticks_msec() < deadline and (page.session == null or not page.session.is_ready()
			or page.history().commit_list().row_count() == 0):
		await get_tree().process_frame
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		await _walk(theme)
	Core.set_settings({"system_title_bar": false})
	get_tree().quit()


func _walk(theme: String) -> void:
	var row: TitleRow = _main.title_row()
	await _shot("row-" + theme)
	for button_name: String in ["Maximize", "Close"]:
		var button: Button = row.window_button(button_name)
		# Drawn in: pushed moves hover nothing in a window the OS mouse is not over.
		button.add_theme_stylebox_override(&"normal", button.get_theme_stylebox(&"hover"))
		button.add_theme_color_override(&"icon_normal_color", button.get_theme_color(&"icon_hover_color"))
		await _shot("%s-hover-drawn-%s" % [button_name.to_lower(), theme])
		button.remove_theme_stylebox_override(&"normal")
		button.remove_theme_color_override(&"icon_normal_color")
	row.set_dimmed(true)
	await _shot("unfocused-" + theme)
	row.set_dimmed(false)
	Core.set_settings({"system_title_bar": true})
	get_tree().call_group(TitleRow.GROUP, &"refresh")
	await _shot("system-title-bar-" + theme)
	Core.set_settings({"system_title_bar": false})
	get_tree().call_group(TitleRow.GROUP, &"refresh")


## Saves the window and a 2x crop of its top rows, and prints the row.
func _shot(file_name: String) -> void:
	await _settle(20)
	var image: Image = get_viewport().get_texture().get_image()
	var path: String = _out.path_join("%02d-%s.png" % [_step, file_name])
	_step += 1
	image.save_png(path)
	print("SHOT ", path)
	var scale: float = get_window().content_scale_factor
	var height: int = mini(image.get_height(), int(CROP_HEIGHT * scale))
	var crop: Image = image.get_region(Rect2i(0, 0, image.get_width(), height))
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	var crop_path: String = path.trim_suffix(".png") + "-2x.png"
	crop.save_png(crop_path)
	print("SHOT ", crop_path)
	var row: TitleRow = _main.title_row()
	print("  strip: %s, title row: %s" % [(row.get_parent() as Control).theme_type_variation, row.is_title_row()])
	print("  captions (client px): drag %s, tab row %s" % [row.caption_rect(), row.tab_caption_rect()])
	for button_name: String in ["Minimize", "Maximize", "Close"]:
		var button: Button = row.window_button(button_name)
		print("  %s: shown %s, tooltip %s, rect %s, alpha %.2f" % [button_name, button.is_visible_in_tree(),
				button.tooltip_text, button.get_global_rect(), (button.get_parent() as CanvasItem).modulate.a])


func _settle(frames: int) -> void:
	for i: int in frames:
		await get_tree().process_frame
