class_name ThemeManager
extends RefCounted
## Picks light or dark (following the OS unless the user chose one), the
## accent colour, the colours of added and removed lines, the code size and
## the UI scale for HiDPI screens times the chosen interface size (ARCHITECTURE
## §3.7), and applies the theme `AppTheme` builds from them.

const BASE_DPI: float = 96.0
## Read by Godot at launch (`project.godot`'s
## `application/config/project_settings_override`): the splash's colour.
const SPLASH_FILE: String = "user://startup.cfg"

## Whether the theme applied last is the light one.
static var light: bool = false
## The accent colour of the theme applied last.
static var accent: Color = AppTheme.DEFAULT_ACCENT
## The added and removed line colours of the theme applied last.
static var _added: Color = Color.TRANSPARENT
static var _removed: Color = Color.TRANSPARENT
## The views that show code (and the Settings window, whose Code size row
## follows): `set_code_size` notifies only them.
const CODE_GROUP: StringName = &"code_views"
## The window's minimum size at scale 1 (`Main.MIN_WINDOW_SIZE`); `fit_min_size`
## scales it.
static var min_window: Vector2i = Vector2i.ZERO
## The code size of the theme applied last (pixels at 100%).
static var code_size: int = AppTheme.DEFAULT_CODE_SIZE


## Whether `choice` (`system`, `light` or `dark`) means the light theme.
static func is_light(choice: String) -> bool:
	match choice:
		"light":
			return true
		"dark":
			return false
		_:
			return not DisplayServer.is_dark_mode()


## The configured colour at settings key `key` (`added_color`,
## `removed_color`), or transparent for the theme's own.
static func configured_color(key: StringName) -> Color:
	var text: String = String(Core.settings().get(key, ""))
	return Color.from_string(text, Color.TRANSPARENT) if not text.is_empty() else Color.TRANSPARENT


## The configured accent colour, or the default one.
static func configured_accent() -> Color:
	var text: String = String(Core.settings().get("accent", ""))
	return Color.from_string(text, AppTheme.DEFAULT_ACCENT) if not text.is_empty() else AppTheme.DEFAULT_ACCENT


## The configured code size, within `Core.size_limits()`'s range.
static func configured_code_size() -> int:
	var limits: Dictionary = Core.size_limits()
	return clampi(int(Core.settings().get("code_size", limits["code_default"])),
			int(limits["code_min"]), int(limits["code_max"]))


## Saves code size `size` (clamped to the range) and applies it to the project
## theme in place, cheaper than a rebuild: Ctrl+wheel steps it notch by notch.
## Returns the size applied.
static func set_code_size(root: Node, size: int) -> int:
	var limits: Dictionary = Core.size_limits()
	size = clampi(size, int(limits["code_min"]), int(limits["code_max"]))
	if size != int(Core.settings().get("code_size", -1)):
		Core.set_settings({"code_size": size})
	if size == code_size:
		return size
	code_size = size
	var project_theme: Theme = ThemeDB.get_project_theme()
	if project_theme == null:
		return size
	# No theme-wide notification: only the views that show code read the
	# size, and telling every control costs ~0.15 s a notch.
	project_theme.set_block_signals(true)
	AppTheme.set_code_size(project_theme, size)
	project_theme.set_block_signals(false)
	root.get_tree().notify_group(CODE_GROUP, Control.NOTIFICATION_THEME_CHANGED)
	return size


## Steps the code size by `steps` (positive is larger) and saves it.
static func step_code_size(root: Node, steps: int) -> int:
	return set_code_size(root, code_size + steps)


## Handles Ctrl+wheel (Cmd+wheel on macOS) over code: one size per notch,
## up is larger. Returns whether `event` was one.
static func code_wheel(root: Node, event: InputEvent) -> bool:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse == null or not mouse.is_command_or_control_pressed() \
			or mouse.button_index not in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
		return false
	if mouse.pressed:
		step_code_size(root, 1 if mouse.button_index == MOUSE_BUTTON_WHEEL_UP else -1)
	return true


## Applies the configured theme only when it differs from the one applied
## last (the OS switched light/dark). Called when the app gets focus: a rebuild
## there would race the menu a right-click on the unfocused window opens, which
## then shows empty.
static func refresh(root: Node) -> bool:
	if (is_light(Core.theme_choice()) == light and configured_accent() == accent
			and configured_color(&"added_color") == _added
			and configured_color(&"removed_color") == _removed
			and configured_code_size() == code_size):
		return false
	apply(root)
	return true


## Builds the configured theme into the project theme (an empty resource in
## project.godot), so every control and window uses it whatever its parents
## are (themes do not pass through plain Node parents), then tells them.
static func apply(root: Node) -> void:
	light = is_light(Core.theme_choice())
	accent = configured_accent()
	_added = configured_color(&"added_color")
	_removed = configured_color(&"removed_color")
	code_size = configured_code_size()
	var project_theme: Theme = ThemeDB.get_project_theme()
	if project_theme == null:
		push_error("gui/theme/custom is not set: the theme cannot be applied")
		return
	# Keep fonts alive until controls have reshaped their cached text against
	# the replacement theme (including shelf headings during a live switch).
	var previous: Theme = project_theme.duplicate() as Theme
	project_theme.clear()
	project_theme.merge_with(AppTheme.build(light, accent, _added, _removed, code_size))
	# What Windows fills newly exposed window area with until the next frame
	# (while the border is dragged), instead of Godot's default grey.
	RenderingServer.set_default_clear_color(AppTheme.palette(light, accent).background)
	if OS.get_environment("GITBELLO_CONFIG").is_empty():
		save_splash(SPLASH_FILE, AppTheme.palette(light, accent).background)
	root.get_tree().root.propagate_notification(Control.NOTIFICATION_THEME_CHANGED)
	previous.clear()


## Makes the next launch's window open in `background` (the theme's), before
## any script runs: `path` overrides the boot splash's colour
## (`application/config/project_settings_override`). Written only when the
## colour changed, and only for the real settings (not a `GITBELLO_CONFIG`
## scratch file: tests and scripts share Godot's user folder with the app).
## Returns an error, or an empty string.
static func save_splash(path: String, background: Color) -> String:
	var file: ConfigFile = ConfigFile.new()
	if file.load(path) == OK and file.get_value("application", "boot_splash/bg_color", Color.TRANSPARENT) == background:
		return ""
	file.clear()
	file.set_value("application", "boot_splash/bg_color", background)
	var error: Error = file.save(path)
	return "" if error == OK else error_string(error)


## Keeps rounded corners round on the nodes the theme alone cannot fix, now
## and as they are added. Every popup window (menus, popovers, tooltips) is
## made see-through: its rounded panel draws over a transparent background,
## and on an opaque OS window those corners show black (needs
## `display/window/per_pixel_transparency/allowed`; where the OS cannot blend,
## Linux without a compositor, they stay dark). Every progress bar gets a
## `ProgressSweep`, which draws its indeterminate sweep with rounded ends.
static func install_rounded_corners(tree: SceneTree) -> void:
	if tree.node_added.is_connected(_round_corners):
		return
	tree.node_added.connect(_round_corners)
	_round_corners_below(tree.root)


static func _round_corners_below(node: Node) -> void:
	for child: Node in node.get_children(true):
		_round_corners(child)
		_round_corners_below(child)


static func _round_corners(node: Node) -> void:
	if node is Popup:
		(node as Popup).transparent = true
	elif node is ProgressBar:
		ProgressSweep.attach(node as ProgressBar)


## UI scale for the screen `window` is on: the OS scale on macOS, otherwise
## derived from the DPI, rounded to quarters and clamped to 1..3, times the
## configured interface size.
static func ui_scale(window: Window) -> float:
	return screen_scale(window) * float(configured_interface_size()) / 100.0


## The screen's own scale for `window` (see `ui_scale`), without the
## interface size.
static func screen_scale(window: Window) -> float:
	var screen: int = window.current_screen
	var scale: float = DisplayServer.screen_get_scale(screen)
	if scale <= 1.0:
		var dpi: int = DisplayServer.screen_get_dpi(screen)
		scale = float(dpi) / BASE_DPI if dpi > 0 else 1.0
	return clampf(roundf(scale * 4.0) / 4.0, 1.0, 3.0)


## The configured interface size in percent (one of `Core.size_limits()`'s
## `interface_sizes`).
static func configured_interface_size() -> int:
	var limits: Dictionary = Core.size_limits()
	var size: int = int(Core.settings().get("interface_size", limits["interface_default"]))
	return size if size in (limits["interface_sizes"] as PackedInt32Array) else int(limits["interface_default"])


## Sets `window`'s minimum size to `min_window` at its scale (the minimum is
## in screen pixels), but never past the screen's usable area.
static func fit_min_size(window: Window) -> void:
	if min_window == Vector2i.ZERO:
		return
	var usable: Vector2i = DisplayServer.screen_get_usable_rect(window.current_screen).size
	var least: Vector2i = Vector2i((Vector2(min_window) * window.content_scale_factor).ceil())
	window.min_size = least.min(usable) if usable.x > 0 and usable.y > 0 else least


## Sets `window`'s scale to `ui_scale` when it changed (the interface size
## was chosen, or the window moved to a screen of another DPI): closes the
## popups open (they were placed and sized at the old scale), scales the
## minimum size (`fit_min_size`), growing a smaller window, and redraws
## everything at it.
## Returns whether the scale changed.
static func apply_scale(window: Window) -> bool:
	var scale: float = ui_scale(window)
	if is_equal_approx(scale, window.content_scale_factor):
		return false
	for node: Node in window.find_children("*", "Popup", true, false):
		var popup: Popup = node as Popup
		if popup.visible:
			popup.hide()
	window.content_scale_factor = scale
	var size: Vector2i = window.size
	fit_min_size(window)
	# Setting the minimum grows a smaller window; keep a maximized one so.
	if window.mode == Window.MODE_WINDOWED and window.size != size.max(window.min_size):
		window.size = size.max(window.min_size)
	# Controls that rasterise at the scale (the minimap's tiles) read it on a
	# theme change.
	window.propagate_notification(Control.NOTIFICATION_THEME_CHANGED)
	return true
