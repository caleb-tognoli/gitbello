extends Node
## The rounded corners survey: an autoload for visual runs, never registered
## in project.godot. Enable it in a sandbox copy's `override.cfg`:
##
##     [autoload]
##     CornerSurvey="*res://tests/visual/corner_survey.gd"
##
## and set `GITBELLO_CORNER_SURVEY=<dir>`. It moves the window off screen
## first thing, then watches the folder the visual script writes its shots to
## (its `--out=`, and its subfolders). Each time a new PNG appears there it
## checks the main window and every open window: popups on the shot's frame
## (they often close right after it), the main window and dialogs on the next
## frame drawn (the script may change their layout right after the shot, and
## the image must match where their controls are). For every visible control
## drawn with a rounded `StyleBoxFlat` (radius 3 or more on a corner), it
## compares each rounded corner's outermost pixel with the pixels just outside
## the box: a mismatch is a bad corner (a child's square fill over the
## rounding, or a rounded box on a square parent of another colour). A corner
## that differs only by antialiasing, the box's own drop shadow or a focus
## ring over it passes; one with busy pixels around it (text, another
## control) or at the window's edge is left out. A popup window whose panel
## is rounded is bad when its corner pixels are opaque (the window's clear
## colour shows) or when the OS window is not see-through (per-pixel
## transparency off: the transparent corners show black on screen, which the
## window's own image cannot show). Each distinct box gets a row in
## `<dir>/<script>/corners.csv` and its four corners, side by side, in
## `<dir>/<script>/boxes/<n>.png` at 3x (flagged boxes up to three looks,
## others once).

const MIN_RADIUS: int = 3
## Channel difference (0-255) past which two pixels differ.
const TOLERANCE: int = 14
## Pixels of context around each corner's crop.
const CONTEXT: int = 3
const MAX_FLAGGED_LOOKS: int = 3
## How far out from a corner the outside is sampled.
const RING: int = 3

var _out: String = ""
var _dir: String = ""
var _seen_files: Dictionary[String, bool] = {}
var _saved: Dictionary[String, int] = {}
var _box_count: int = 0
var _csv: FileAccess = null
var _script_name: String = ""


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var root_dir: String = OS.get_environment("GITBELLO_CORNER_SURVEY")
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if root_dir.is_empty() or _out.is_empty():
		return
	_dir = root_dir
	for file: String in _shots():
		_seen_files[file] = true
	get_tree().process_frame.connect(_on_process_frame)


func _on_process_frame() -> void:
	var fresh: Array[String] = []
	for file: String in _shots():
		if not _seen_files.has(file):
			_seen_files[file] = true
			fresh.append(file)
	if fresh.is_empty():
		return
	fresh.sort()
	_survey(fresh[fresh.size() - 1])


## The PNGs in the shots folder and its subfolders (a level deep), relative.
func _shots() -> Array[String]:
	var found: Array[String] = []
	if not DirAccess.dir_exists_absolute(_out):
		return found
	for file: String in DirAccess.get_files_at(_out):
		if file.ends_with(".png"):
			found.append(file)
	for folder: String in DirAccess.get_directories_at(_out):
		for file: String in DirAccess.get_files_at(_out.path_join(folder)):
			if file.ends_with(".png"):
				found.append(folder.path_join(file))
	return found


func _open_csv() -> bool:
	if _csv != null:
		return true
	var scene: Node = get_tree().current_scene
	_script_name = scene.scene_file_path.get_file().get_basename() if scene != null else "unknown"
	var folder: String = _dir.path_join(_script_name)
	DirAccess.make_dir_recursive_absolute(folder.path_join("boxes"))
	var path: String = folder.path_join("corners.csv")
	var existed: bool = FileAccess.file_exists(path)
	_csv = FileAccess.open(path, FileAccess.READ_WRITE if existed else FileAccess.WRITE)
	if _csv == null:
		printerr("corner_survey: cannot write ", path)
		return false
	if existed:
		_csv.seek_end()
		var counted: PackedStringArray = DirAccess.get_files_at(folder.path_join("boxes"))
		_box_count = counted.size()
	else:
		_csv.store_csv_line(PackedStringArray(["box", "shot", "theme", "window", "status", "path",
				"class", "theme_type", "stylebox", "radii", "rect", "corners", "corner_colors",
				"outside_colors"]))
	return true


func _survey(shot: String) -> void:
	if not _open_csv():
		return
	var theme_name: String = "light" if ThemeManager.light else "dark"
	var windows: Array[Window] = [get_tree().root]
	_collect_windows(get_tree().root, windows)
	# Popups now: they often close right after their shot. Their image is the
	# shot's frame and their content does not move meanwhile.
	for window: Window in windows:
		if window is Popup:
			_survey_window(window, shot, theme_name)
	# The rest once the next frame is drawn: the script may have changed the
	# layout right after the shot, and the image must match the controls' rects.
	await RenderingServer.frame_post_draw
	for window: Window in windows:
		if is_instance_valid(window) and window.visible and not window is Popup:
			_survey_window(window, shot, theme_name)
	_csv.flush()


func _survey_window(window: Window, shot: String, theme_name: String) -> void:
	var image: Image = window.get_texture().get_image()
	if image == null or image.is_empty():
		return
	image.convert(Image.FORMAT_RGBA8)
	var label: String = "root" if window == get_tree().root else _normal_path(window)
	if window != get_tree().root:
		_check_window(window, image, shot, theme_name, label)
	_check_controls(window, window, image, shot, theme_name, label)


func _collect_windows(node: Node, into: Array[Window]) -> void:
	for child: Node in node.get_children(true):
		if child is Window:
			var window: Window = child as Window
			if window.visible:
				into.append(window)
		_collect_windows(child, into)


## The panel of a popup window, drawn over the whole window.
func _check_window(window: Window, image: Image, shot: String, theme_name: String, label: String) -> void:
	var box: StyleBoxFlat = window.get_theme_stylebox(&"panel") as StyleBoxFlat
	if box == null or _max_radius(box) < MIN_RADIUS:
		return
	var area: Rect2i = Rect2i(Vector2i.ZERO, image.get_size())
	var statuses: PackedStringArray = PackedStringArray()
	var corner_colors: PackedStringArray = PackedStringArray()
	var flagged: bool = false
	var see_through: bool = window.transparent \
			and bool(ProjectSettings.get_setting("display/window/per_pixel_transparency/allowed", false))
	for corner: int in 4:
		if _corner_radius(box, corner) < MIN_RADIUS:
			statuses.append("-")
			corner_colors.append("")
			continue
		var at: Vector2i = _corner_pixel(area, corner)
		var color: Color = image.get_pixelv(at)
		corner_colors.append(color.to_html())
		if color.a > 0.5:
			statuses.append("opaque")
			flagged = true
		elif not see_through:
			# Transparent in the viewport, but the OS window is opaque: the
			# corner shows black on screen.
			statuses.append("os-opaque")
			flagged = true
		else:
			statuses.append("ok")
	_record(window, label, "Window", box, &"panel", area, statuses, corner_colors,
			PackedStringArray(), flagged, image, shot, theme_name)


func _check_controls(node: Node, window: Window, image: Image, shot: String, theme_name: String,
		label: String) -> void:
	for child: Node in node.get_children(true):
		if child is Window:
			continue
		if child is CanvasItem and not (child as CanvasItem).visible:
			continue
		if child is Control:
			_check_control(child as Control, window, image, shot, theme_name, label)
		_check_controls(child, window, image, shot, theme_name, label)


## The stylebox a control of this class draws as its background now.
func _drawn_box_name(control: Control) -> StringName:
	if control is BaseButton:
		var button: BaseButton = control as BaseButton
		match button.get_draw_mode():
			BaseButton.DRAW_PRESSED:
				return &"pressed"
			BaseButton.DRAW_HOVER:
				return &"hover"
			BaseButton.DRAW_DISABLED:
				return &"disabled"
			BaseButton.DRAW_HOVER_PRESSED:
				return &"hover_pressed"
			_:
				return &"normal"
	if control is LineEdit:
		return &"normal" if (control as LineEdit).editable else &"read_only"
	if control is TextEdit:
		return &"normal" if (control as TextEdit).editable else &"read_only"
	if control is Label or control is RichTextLabel:
		return &"normal"
	if control is ProgressBar:
		return &"background"
	if control is PanelContainer or control is Panel or control is ScrollContainer \
			or control is Tree or control is ItemList or control is TabContainer:
		return &"panel"
	return &""


func _check_control(control: Control, window: Window, image: Image, shot: String, theme_name: String,
		label: String) -> void:
	var box_name: StringName = _drawn_box_name(control)
	if box_name.is_empty() or not control.has_theme_stylebox(box_name):
		return
	var box: StyleBoxFlat = control.get_theme_stylebox(box_name) as StyleBoxFlat
	if box == null or _max_radius(box) < MIN_RADIUS or not _visible_box(box):
		return
	var to_pixels: Transform2D = window.get_final_transform() * control.get_global_transform_with_canvas()
	var scale_x: float = to_pixels.get_scale().x
	var drawn: Rect2 = Rect2(Vector2(-box.expand_margin_left, -box.expand_margin_top),
			control.size + Vector2(box.expand_margin_left + box.expand_margin_right,
					box.expand_margin_top + box.expand_margin_bottom))
	var top_left: Vector2 = to_pixels * drawn.position
	var bottom_right: Vector2 = to_pixels * drawn.end
	var area: Rect2i = Rect2i(Vector2i(roundi(top_left.x), roundi(top_left.y)),
			Vector2i(roundi(bottom_right.x - top_left.x), roundi(bottom_right.y - top_left.y)))
	if area.size.x < 4 or area.size.y < 4:
		return
	var bounds: Rect2i = Rect2i(Vector2i.ZERO, image.get_size())
	if not bounds.intersects(area):
		return
	var clip: Rect2i = _clip_rect(control, window, bounds)
	# The focus ring is checked even when `has_focus()` says no by the time the
	# frame is read (focus moved to a dialog that frame).
	var focus: StyleBoxFlat = null
	if control.has_theme_stylebox(&"focus"):
		focus = control.get_theme_stylebox(&"focus") as StyleBoxFlat
	var statuses: PackedStringArray = PackedStringArray()
	var corner_colors: PackedStringArray = PackedStringArray()
	var outside_colors: PackedStringArray = PackedStringArray()
	var flagged: bool = false
	var any_checked: bool = false
	for corner: int in 4:
		var radius: float = _corner_radius(box, corner) * scale_x
		if radius < MIN_RADIUS:
			statuses.append("-")
			corner_colors.append("")
			outside_colors.append("")
			continue
		var at: Vector2i = _corner_pixel(area, corner)
		if not clip.has_point(at):
			statuses.append("clipped")
			corner_colors.append("")
			outside_colors.append("")
			continue
		var color: Color = image.get_pixelv(at)
		corner_colors.append(color.to_html(false))
		var outside: Array[Vector2i] = _outside_pixels(at, corner)
		var colors: Array[Color] = []
		var across: bool = false
		var down: bool = false
		for point: Vector2i in outside:
			if bounds.has_point(point):
				colors.append(image.get_pixelv(point))
				across = across or point.y == at.y
				down = down or point.x == at.x
		if not across or not down:
			# At the window's edge: one side alone can belong to a neighbour.
			statuses.append("edge")
			outside_colors.append("")
			continue
		outside_colors.append(colors[0].to_html(false))
		var agree: bool = true
		for other: Color in colors:
			if _differs(other, colors[0]):
				agree = false
		if not agree:
			statuses.append("busy")
			continue
		any_checked = true
		if not _differs(color, colors[0]):
			statuses.append("ok")
		elif _partly_covered(color, colors[0], box):
			# Antialiasing: a little of the box's fill or border over the
			# outside, as a corner pixel half inside the rounding draws.
			statuses.append("aa")
		elif _in_shadow(color, colors[0], box):
			statuses.append("shadow")
		elif focus != null and (_partly_covered(color, colors[0], focus)
				or not _differs(color, focus.border_color)):
			# The focus ring, drawn over the box and past it.
			statuses.append("focus")
		else:
			statuses.append("BAD")
			flagged = true
	if not any_checked and not flagged:
		return
	_record(control, label, _theme_type(control), box, box_name, area, statuses, corner_colors,
			outside_colors, flagged, image, shot, theme_name)


func _record(node: Node, window_label: String, theme_type: String, box: StyleBoxFlat,
		box_name: StringName, area: Rect2i, statuses: PackedStringArray,
		corner_colors: PackedStringArray, outside_colors: PackedStringArray, flagged: bool,
		image: Image, shot: String, theme_name: String) -> void:
	var path: String = _normal_path(node)
	var key: String = "%s|%s|%s|%s|%s" % [theme_name, path, box_name, flagged, theme_type]
	var looks: int = _saved.get(key, 0)
	if looks >= (MAX_FLAGGED_LOOKS if flagged else 1):
		return
	if flagged and looks > 0:
		var look_key: String = key + "|" + ",".join(corner_colors) + "|" + ",".join(outside_colors)
		if _saved.has(look_key):
			return
		_saved[look_key] = 1
	_saved[key] = looks + 1
	_box_count += 1
	var radii: String = "%d,%d,%d,%d" % [box.corner_radius_top_left, box.corner_radius_top_right,
			box.corner_radius_bottom_right, box.corner_radius_bottom_left]
	var script_class: String = ""
	var node_script: Script = node.get_script() as Script
	if node_script != null:
		script_class = node_script.get_global_name()
	var class_text: String = node.get_class() + ("/" + script_class if not script_class.is_empty() else "")
	_csv.store_csv_line(PackedStringArray([str(_box_count), shot, theme_name, window_label,
			"flagged" if flagged else "ok", path, class_text, theme_type, String(box_name), radii,
			"%d,%d,%d,%d" % [area.position.x, area.position.y, area.size.x, area.size.y],
			" ".join(statuses), " ".join(corner_colors), " ".join(outside_colors)]))
	_save_corners(image, area, box, _box_count)


## The four corners of `area` side by side, each with `CONTEXT` pixels around.
func _save_corners(image: Image, area: Rect2i, box: StyleBoxFlat, number: int) -> void:
	var side: int = mini(_max_radius(box) + 4 + CONTEXT * 2, mini(area.size.x, area.size.y) + CONTEXT * 2)
	side = maxi(side, 8)
	var sheet: Image = Image.create_empty(side * 4 + 6, side, false, Image.FORMAT_RGBA8)
	sheet.fill(Color(1, 0, 1))
	var bounds: Rect2i = Rect2i(Vector2i.ZERO, image.get_size())
	for corner: int in 4:
		var at: Vector2i = _corner_pixel(area, corner)
		var origin: Vector2i = Vector2i(
				at.x - CONTEXT if corner == 0 or corner == 3 else at.x + CONTEXT + 1 - side,
				at.y - CONTEXT if corner == 0 or corner == 1 else at.y + CONTEXT + 1 - side)
		var source: Rect2i = Rect2i(origin, Vector2i(side, side)).intersection(bounds)
		if source.size.x <= 0 or source.size.y <= 0:
			continue
		sheet.blit_rect(image, source, Vector2i(corner * (side + 2), 0) + source.position - origin)
	sheet.resize(sheet.get_width() * 3, sheet.get_height() * 3, Image.INTERPOLATE_NEAREST)
	sheet.save_png(_dir.path_join(_script_name).path_join("boxes").path_join("%04d.png" % number))


## The control's visible part: its window's area cut by every ancestor that
## clips its children.
func _clip_rect(control: Control, window: Window, bounds: Rect2i) -> Rect2i:
	var clip: Rect2i = bounds
	var parent: Node = control.get_parent()
	while parent != null and not (parent is Window):
		if parent is Control and (parent as Control).clip_contents:
			var ancestor: Control = parent as Control
			var to_pixels: Transform2D = window.get_final_transform() * ancestor.get_global_transform_with_canvas()
			var top_left: Vector2 = to_pixels * Vector2.ZERO
			var bottom_right: Vector2 = to_pixels * ancestor.size
			clip = clip.intersection(Rect2i(Vector2i(roundi(top_left.x), roundi(top_left.y)),
					Vector2i(roundi(bottom_right.x - top_left.x), roundi(bottom_right.y - top_left.y))))
		parent = parent.get_parent()
	return clip


## Corners: 0 top left, 1 top right, 2 bottom right, 3 bottom left.
func _corner_pixel(area: Rect2i, corner: int) -> Vector2i:
	var right: int = area.position.x + area.size.x - 1
	var bottom: int = area.position.y + area.size.y - 1
	match corner:
		0:
			return area.position
		1:
			return Vector2i(right, area.position.y)
		2:
			return Vector2i(right, bottom)
		_:
			return Vector2i(area.position.x, bottom)


## The pixels outside the box around a corner pixel, up to `RING` away: along
## its two edges first (one of each, the nearest, leads), then the block
## diagonally out. Text or another control behind them makes them disagree.
func _outside_pixels(at: Vector2i, corner: int) -> Array[Vector2i]:
	var step: Vector2i = Vector2i(-1 if corner == 0 or corner == 3 else 1, -1 if corner == 0 or corner == 1 else 1)
	var points: Array[Vector2i] = []
	for i: int in range(1, RING + 1):
		points.append(at + Vector2i(step.x * i, 0))
		points.append(at + Vector2i(0, step.y * i))
	for i: int in range(1, RING + 1):
		for j: int in range(1, RING + 1):
			points.append(at + Vector2i(step.x * i, step.y * j))
	return points


## Whether `color` is `outside` with at most three quarters of the box's fill
## or border drawn over it.
func _partly_covered(color: Color, outside: Color, box: StyleBoxFlat) -> bool:
	if box.draw_center and _on_the_way(color, outside, outside.blend(box.bg_color), 0.75):
		return true
	return _on_the_way(color, outside, outside.blend(box.border_color), 0.75)


## Whether the corner shows the box's own drop shadow over the outside: the
## shadow spreads past the rounding, so a corner pixel darker by up to the
## shadow's strength is drawn as meant.
func _in_shadow(color: Color, outside: Color, box: StyleBoxFlat) -> bool:
	return box.shadow_size > 0 and _on_the_way(color, outside, outside.blend(box.shadow_color), 1.0)


## Whether `color` lies on the line from `outside` toward `layer`, at most
## `max_share` of the way, within `TOLERANCE`.
func _on_the_way(color: Color, outside: Color, layer: Color, max_share: float) -> bool:
	var toward: Vector3 = Vector3(layer.r - outside.r, layer.g - outside.g, layer.b - outside.b)
	var length: float = toward.length_squared()
	if length < 0.0001:
		return false
	var offset: Vector3 = Vector3(color.r - outside.r, color.g - outside.g, color.b - outside.b)
	var share: float = clampf(offset.dot(toward) / length, 0.0, 1.0)
	var rest: Vector3 = offset - toward * share
	var limit: float = TOLERANCE / 255.0
	return share <= max_share and absf(rest.x) <= limit and absf(rest.y) <= limit and absf(rest.z) <= limit


func _corner_radius(box: StyleBoxFlat, corner: int) -> int:
	match corner:
		0:
			return box.corner_radius_top_left
		1:
			return box.corner_radius_top_right
		2:
			return box.corner_radius_bottom_right
		_:
			return box.corner_radius_bottom_left


func _max_radius(box: StyleBoxFlat) -> int:
	return maxi(maxi(box.corner_radius_top_left, box.corner_radius_top_right),
			maxi(box.corner_radius_bottom_right, box.corner_radius_bottom_left))


func _visible_box(box: StyleBoxFlat) -> bool:
	var fill: bool = box.draw_center and box.bg_color.a > 0.05
	var border: bool = box.border_color.a > 0.05 and (box.border_width_left > 0 or box.border_width_top > 0
			or box.border_width_right > 0 or box.border_width_bottom > 0)
	return fill or border


func _differs(a: Color, b: Color) -> bool:
	var limit: float = TOLERANCE / 255.0
	return absf(a.r - b.r) > limit or absf(a.g - b.g) > limit or absf(a.b - b.b) > limit \
			or absf(a.a - b.a) > limit


func _theme_type(control: Control) -> String:
	return String(control.theme_type_variation) if not control.theme_type_variation.is_empty() \
			else control.get_class()


## The node's path with Godot's generated names (`@PanelContainer@123`)
## reduced to their class, so the same box in another row reads the same.
func _normal_path(node: Node) -> String:
	var parts: PackedStringArray = PackedStringArray()
	for part: String in str(node.get_path()).split("/"):
		if part.begins_with("@") and part.count("@") >= 2:
			parts.append("@" + part.get_slice("@", 1) + "@")
		else:
			parts.append(part)
	return "/".join(parts)
