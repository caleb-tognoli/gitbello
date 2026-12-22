class_name FileRowPainter
extends RefCounted
## Draws one file row (`{path, original_path, code}`) the way every file
## list does, like GitHub Desktop: a colored status icon, then the full path
## with everything but the file name muted. When the row is too narrow the
## folder is cut first, so the file name stays visible as long as it can.
## With `show_picks`, a commit-selection checkbox comes first (from the row's
## `pick`), dimmed where it cannot be changed: a conflicted file (empty) or a
## `locked` row. A `resolved` file shows a tick instead of its status icon.
## During amend, files already in the original commit also have a commit icon.
## A file whose only changes are line endings (`endings_only`) ends with an
## `EOL` chip. The file typed in the diff while it has unsaved edits
## (`unsaved`) ends with a dot. `marks` (`[start, end)` pairs of characters
## in `path`) are tinted behind the text in `mark_color`, as Search marks the
## letters of a file's name that match.
## An `ignored` row ("Ignored files") is drawn muted, with no checkbox.
## A Folded files group's header (`kind: "group"`, docs/FOLDED_FILES.md) has
## an arrow in the status icon's column, its name and its file count at the
## right edge; the files under an open one (`folded`) are indented a column.
## In a list shown as a folder tree (docs/UX.md, "File lists as a tree"),
## rows carry a `depth`: each level indents them `indent` pixels with a thin
## guide line under the arrow of the folder above. A folder row
## (`kind: "folder"`) has an arrow, a folder icon, its name and its file
## count in a chip (a compacted chain's name gives way from the left); a
## file row there shows its `name` only (the path is in the tooltip), a
## rename `old.rs → new.rs` within its folder or `old/path.rs → new.rs`
## across folders.
## Colors and sizes come from the `ChangeList` theme type.

const THEME_TYPE: StringName = &"ChangeList"
const CODE_COLORS: Dictionary[String, StringName] = {
	"M": &"modified_color",
	"T": &"modified_color",
	"A": &"added_color",
	"D": &"deleted_color",
	"R": &"renamed_color",
	"C": &"renamed_color",
	"?": &"untracked_color",
	"U": &"conflict_color",
	"!": &"ignored_color",
}
## Status icon and name of each code.
const CODE_ICONS: Dictionary[String, StringName] = {
	"M": &"FileModified",
	"T": &"FileModified",
	"A": &"FileAdded",
	"D": &"FileDeleted",
	"R": &"FileRenamed",
	"C": &"FileRenamed",
	"?": &"FileAdded",
	"U": &"FileConflict",
	"!": &"GitIgnore",
}
const CODE_NAMES: Dictionary[String, String] = {
	"M": "Modified",
	"T": "Type changed",
	"A": "Added",
	"D": "Deleted",
	"R": "Renamed",
	"C": "Copied",
	"?": "Untracked",
	"U": "Conflicted",
	"!": "Ignored",
}

var _font: Font = null
var _font_size: int = 0
var _padding: float = 0.0
var _code_width: float = 0.0
var _icon_size: float = 0.0
var _path_color: Color = Color.WHITE
var _dir_color: Color = Color.WHITE
var _code_colors: Dictionary[String, Color] = {}
var _resolved_color: Color = Color.WHITE
var _chip_color: Color = Color.WHITE
var _chip_font_size: int = 0
var _chip_box: StyleBoxFlat = StyleBoxFlat.new()
var _ignored_color: Color = Color.WHITE
var _unsaved_color: Color = Color.WHITE
var _divider_color: Color = Color.WHITE
var _guide_color: Color = Color.WHITE
var _indent: float = 0.0
## Draw the commit-selection checkbox before each row.
var show_picks: bool = false
## With commit groups, the boxes are number buttons showing this (the view's
## group number, `PickPainter.UNGROUPED`); "" draws boxes.
var group_label: String = ""
var _picks: PickPainter = PickPainter.new()


## Reads the theme values from `control` (call again on theme changes).
func update_theme(control: Control) -> void:
	_font = control.get_theme_font(&"font", &"Label")
	_font_size = control.get_theme_font_size(&"font_size", &"Label")
	_padding = float(control.get_theme_constant(&"padding", THEME_TYPE))
	_code_width = float(control.get_theme_constant(&"code_width", THEME_TYPE))
	_icon_size = float(control.get_theme_constant(&"icon_size", THEME_TYPE))
	_path_color = control.get_theme_color(&"path_color", THEME_TYPE)
	_dir_color = control.get_theme_color(&"dir_color", THEME_TYPE)
	_picks.update_theme(control)
	_resolved_color = control.get_theme_color(&"resolved_color", THEME_TYPE)
	_chip_color = control.get_theme_color(&"chip_color", THEME_TYPE)
	_chip_font_size = control.get_theme_font_size(&"chip_font_size", THEME_TYPE)
	_chip_box.bg_color = control.get_theme_color(&"chip_bg", THEME_TYPE)
	_chip_box.set_corner_radius_all(control.get_theme_constant(&"chip_radius", THEME_TYPE))
	_ignored_color = control.get_theme_color(&"ignored_color", THEME_TYPE)
	_unsaved_color = control.get_theme_color(&"unsaved_color", THEME_TYPE)
	_divider_color = control.get_theme_color(&"divider_color", THEME_TYPE)
	_guide_color = control.get_theme_color(&"guide_color", THEME_TYPE)
	_indent = float(control.get_theme_constant(&"indent", THEME_TYPE))
	_code_colors.clear()
	for code: String in CODE_COLORS:
		_code_colors[code] = control.get_theme_color(CODE_COLORS[code], THEME_TYPE)


func draw(canvas: CanvasItem, rect: Rect2, data: Dictionary) -> void:
	if data.is_empty() or _font == null:
		return
	var kind: String = String(data.get("kind", ""))
	if kind == "group":
		_draw_group(canvas, rect, data)
		return
	var baseline: float = rect.position.y + (rect.size.y + _font.get_ascent(_font_size) - _font.get_descent(_font_size)) / 2.0
	var x: float = rect.position.x + _padding
	var ignored: bool = bool(data.get("ignored", false))
	if show_picks:
		var conflicted: bool = bool(data.get("conflicted", false))
		if not group_label.is_empty():
			if kind == "folder" or not (ignored or conflicted):
				_picks.draw_group(canvas, _picks.box_rect(rect, x), group_label)
		elif kind == "folder":
			_picks.draw(canvas, _picks.box_rect(rect, x), String(data.get("pick", "none")), false)
		elif not ignored:
			_picks.draw(canvas, _picks.box_rect(rect, x), "none" if conflicted else String(data.get("pick", "none")),
					conflicted or bool(data.get("locked", false)))
		x += pick_width()
	var depth: int = int(data.get("depth", 0))
	_draw_guides(canvas, rect, x, depth)
	x += float(depth) * _indent
	if kind == "folder":
		_draw_folder(canvas, rect, x, data)
		return
	var tree: bool = data.has("name")
	if bool(data.get("folded", false)) and not tree:
		x += _code_width
	var code: String = String(data.get("code", ""))
	var resolved: bool = bool(data.get("resolved", false))
	var icon: Texture2D = AppTheme.icon(&"StatusSuccess") if resolved else code_icon(code)
	if bool(data.get("edits_hidden", false)):
		icon = AppTheme.icon(&"EditsHidden")
	if icon != null:
		var top: float = rect.position.y + (rect.size.y - _icon_size) / 2.0
		canvas.draw_texture_rect(icon, Rect2(x, top, _icon_size, _icon_size), false,
				_resolved_color if resolved else _code_colors.get(code, _dir_color))
	x += _code_width
	# `label` stands in for a row that is not a file (Compare's commit message).
	var path: String = String(data.get("label", data["path"])) + ("/" if bool(data.get("ignored_dir", false)) else "")
	var name: String = path.trim_suffix("/").get_file() + ("/" if path.ends_with("/") else "")
	var lead: PackedStringArray = path_lead(path, String(data.get("original_path", "")))
	if tree and not data.has("label"):
		lead = tree_lead(path, String(data.get("original_path", "")))
	var room: float = rect.end.x - _padding - x
	var right: float = rect.end.x - _padding
	if bool(data.get("amending", false)) and bool(data.get("in_original_commit", false)):
		var commit_icon: Texture2D = AppTheme.icon(&"GitCommit")
		if commit_icon != null:
			room -= _icon_size + _padding
			right -= _icon_size + _padding
			canvas.draw_texture_rect(commit_icon, Rect2(rect.end.x - _padding - _icon_size,
					rect.position.y + (rect.size.y - _icon_size) / 2.0, _icon_size, _icon_size), false, _dir_color)
	if bool(data.get("unsaved", false)):
		var dot: float = unsaved_dot_size(_font_size)
		canvas.draw_circle(Vector2(right - dot / 2.0, rect.get_center().y), dot / 2.0, _unsaved_color, true, -1.0, true)
		room -= dot + _padding
		right -= dot + _padding
	if bool(data.get("endings_only", false)):
		room -= _draw_chip(canvas, "EOL", right, rect) + _padding
	var name_color: Color = _ignored_color if ignored else _path_color
	var name_width: float = _text_width(name)
	var lead_width: float = _text_width(lead[0] + lead[1])
	var text_top: float = rect.position.y + (rect.size.y - _font.get_height(_font_size)) / 2.0
	var canvas_item: RID = canvas.get_canvas_item()
	var marks: PackedInt32Array = data.get("marks", PackedInt32Array())
	# Marks only where the text drawn is the path (not a rename's lead).
	var marked: bool = not marks.is_empty() and lead[0] + lead[1] + name == path
	if lead_width + name_width <= room:
		if marked:
			_draw_marks(canvas, rect, marks, path, 0, x, data.get("mark_color", Color.TRANSPARENT))
		canvas.draw_string(_font, Vector2(x, baseline), lead[0] + lead[1], HORIZONTAL_ALIGNMENT_LEFT, -1,
				_font_size, _dir_color)
		canvas.draw_string(_font, Vector2(x + lead_width, baseline), name, HORIZONTAL_ALIGNMENT_LEFT, -1,
				_font_size, name_color)
		return
	# Too narrow: the folder gives way first (`src/compo…/file.rs`), then the name.
	var separator_width: float = _text_width(lead[1])
	var folder_room: float = room - name_width - separator_width
	if lead[0].is_empty() or folder_room < _text_width("…") * 3.0:
		_trimmed(name, room).draw(canvas_item, Vector2(x, text_top), name_color)
		return
	var folder: TextLine = _trimmed(lead[0], folder_room)
	folder.draw(canvas_item, Vector2(x, text_top), _dir_color)
	x += minf(folder.get_line_width(), folder_room)
	if marked:
		# The folder is cut: only the name's marks.
		_draw_marks(canvas, rect, marks, name, path.length() - name.length(), x + separator_width,
				data.get("mark_color", Color.TRANSPARENT))
	canvas.draw_string(_font, Vector2(x, baseline), lead[1], HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size, _dir_color)
	canvas.draw_string(_font, Vector2(x + separator_width, baseline), name, HORIZONTAL_ALIGNMENT_LEFT, -1,
			_font_size, name_color)


## A folder row from `x` (after its indent): arrow, folder icon, name and
## its count in a chip right after it.
func _draw_folder(canvas: CanvasItem, rect: Rect2, x: float, data: Dictionary) -> void:
	var top: float = rect.position.y + (rect.size.y - _icon_size) / 2.0
	var arrow: Texture2D = AppTheme.icon(&"GuiTreeArrowDown" if bool(data.get("open", false)) else &"GuiTreeArrowRight")
	if arrow != null:
		canvas.draw_texture_rect(arrow, Rect2(x, top, _icon_size, _icon_size), false, _dir_color)
	x += _indent
	var folder: Texture2D = AppTheme.icon(&"Folder")
	if folder != null:
		canvas.draw_texture_rect(folder, Rect2(x, top, _icon_size, _icon_size), false, _dir_color)
	x += _code_width
	_draw_name_chip(canvas, rect, x, String(data.get("name", "")), str(int(data.get("count", 0))), true)


## `text` from `x`, then `count` in a chip right after it; the text gives
## way first (from the left with `cut_left`: `…/core/src`).
func _draw_name_chip(canvas: CanvasItem, rect: Rect2, x: float, text: String, count: String, cut_left: bool) -> void:
	var chip_width: float = _chip_width(count)
	var gap: float = roundf(_padding / 2.0)
	var room: float = rect.end.x - _padding - chip_width - gap - x
	var text_top: float = rect.position.y + (rect.size.y - _font.get_height(_font_size)) / 2.0
	var name_width: float = 0.0
	if room > 0.0:
		var shown: String = text
		if cut_left:
			shown = left_trimmed(text, room, 0, _text_width)
		if not shown.is_empty():
			_trimmed(shown, room).draw(canvas.get_canvas_item(), Vector2(x, text_top), _path_color)
			name_width = minf(_text_width(shown), room)
	_draw_chip(canvas, count, x + name_width + gap + chip_width, rect)


## The guide lines of a row `depth` levels deep, its levels starting at
## `x`: one under the arrow of each folder (or group) above it.
func _draw_guides(canvas: CanvasItem, rect: Rect2, x: float, depth: int) -> void:
	for level: int in depth:
		var gx: float = floorf(x + float(level) * _indent + _icon_size / 2.0) + 0.5
		canvas.draw_line(Vector2(gx, rect.position.y), Vector2(gx, rect.end.y), _guide_color)


func _draw_group(canvas: CanvasItem, rect: Rect2, data: Dictionary) -> void:
	var x: float = rect.position.x + _padding
	if show_picks:
		if group_label.is_empty():
			_picks.draw(canvas, _picks.box_rect(rect, x), String(data.get("pick", "none")), false)
		else:
			_picks.draw_group(canvas, _picks.box_rect(rect, x), group_label)
		x += pick_width()
	var top: float = rect.position.y + (rect.size.y - _icon_size) / 2.0
	var arrow: Texture2D = AppTheme.icon(&"GuiTreeArrowDown" if bool(data.get("open", false)) else &"GuiTreeArrowRight")
	if arrow != null:
		canvas.draw_texture_rect(arrow, Rect2(x, top, _icon_size, _icon_size), false, _dir_color)
	x += _code_width
	# The name, then its count in a chip right after it.
	_draw_name_chip(canvas, rect, x, String(data.get("name", "")), str(int(data.get("count", 0))), false)


## Tints the marks of `text` (which starts at character `offset` of the
## marked path) drawn from `x`, behind it.
func _draw_marks(canvas: CanvasItem, rect: Rect2, marks: PackedInt32Array, text: String, offset: int, x: float,
		color: Color) -> void:
	for i: int in range(0, marks.size() - 1, 2):
		var from: int = clampi(marks[i] - offset, 0, text.length())
		var to: int = clampi(marks[i + 1] - offset, 0, text.length())
		if to <= from:
			continue
		var left: float = x + _text_width(text.substr(0, from))
		var width: float = _text_width(text.substr(from, to - from))
		canvas.draw_rect(Rect2(left, rect.position.y + 2.0, width, rect.size.y - 4.0), color)


## Draws the line above a group's header drawn in `rect` (not on the first
## row), parting it from the rows above.
func draw_group_line(canvas: CanvasItem, rect: Rect2) -> void:
	var y: float = rect.position.y + 0.5
	canvas.draw_line(Vector2(rect.position.x, y), Vector2(rect.end.x, y), _divider_color)


## Whether `at` (in the row's coordinates) is on the arrow of a group's
## header or a folder `depth` levels deep drawn in `rect`.
func is_on_arrow(rect: Rect2, at: Vector2, depth: int = 0) -> bool:
	var left: float = rect.position.x + _padding + pick_width() + float(depth) * _indent
	# Without a checkbox, the padding before a top-level arrow counts too.
	var start: float = rect.position.x if not show_picks and depth == 0 else left
	return at.x >= start and at.x < left + (_indent if depth > 0 else _code_width)


## How wide the unsaved dot is beside text of `font_size`.
static func unsaved_dot_size(font_size: int) -> float:
	return roundf(float(font_size) * 0.5)


## How wide `_draw_chip` draws `text`.
func _chip_width(text: String) -> float:
	return _font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, _chip_font_size).x + roundf(_padding / 2.0) * 2.0


## Draws `text` in a small chip ending at `right`, centred in `rect`;
## returns its width.
func _draw_chip(canvas: CanvasItem, text: String, right: float, rect: Rect2) -> float:
	var text_size: Vector2 = _font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, _chip_font_size)
	var inset: float = roundf(_padding / 2.0)
	var chip: Rect2 = Rect2(right - text_size.x - inset * 2.0, roundf(rect.get_center().y - text_size.y / 2.0),
			text_size.x + inset * 2.0, text_size.y)
	canvas.draw_style_box(_chip_box, chip)
	var baseline: float = chip.position.y + (chip.size.y + _font.get_ascent(_chip_font_size) - _font.get_descent(_chip_font_size)) / 2.0
	canvas.draw_string(_font, Vector2(chip.position.x + inset, baseline), text, HORIZONTAL_ALIGNMENT_LEFT, -1,
			_chip_font_size, _chip_color)
	return chip.size.x


## What goes before a row's file name, muted: `[folder, separator]`, such as
## `["src/ui", "/"]`. A file renamed in its folder reads `docs/old.md → new.md`;
## a moved one shows only its new path (the tooltip and the diff header say
## where it came from).
static func path_lead(path: String, original: String) -> PackedStringArray:
	var dir: String = path.trim_suffix("/").get_base_dir()
	if original.is_empty() or original == path or original.get_base_dir() != dir:
		return PackedStringArray([dir, "/" if not dir.is_empty() else ""])
	return PackedStringArray([original, " → "])


## What goes before a file's name in a tree, muted, like `path_lead`: the
## old name within its folder (`old.md → `), the old path across folders
## (`docs/old.md → `), else nothing.
static func tree_lead(path: String, original: String) -> PackedStringArray:
	if original.is_empty() or original == path:
		return PackedStringArray(["", ""])
	if original.get_base_dir() == path.trim_suffix("/").get_base_dir():
		return PackedStringArray([original.get_file(), " → "])
	return PackedStringArray([original, " → "])


## The tooltip of a folder row: its path and how many files it holds.
static func folder_tip(data: Dictionary) -> String:
	var count: int = int(data.get("count", 0))
	return "%s/\n%s" % [String(data.get("path", "")),
			TranslationServer.translate(&"%d file" if count == 1 else &"%d files") % count]


## The tooltip line of a renamed or copied row (`original_path`, `code` and
## an optional `similarity`): "Renamed from src/util.rs · 92% similar", or "".
static func rename_tip(data: Dictionary) -> String:
	var original: String = String(data.get("original_path", ""))
	if original.is_empty() or original == String(data.get("path", "")):
		return ""
	var tip: String = TranslationServer.translate(&"Copied from %s" if String(data.get("code", "")) == "C"
			else &"Renamed from %s") % original
	var similarity: int = int(data.get("similarity", -1))
	if similarity >= 0:
		tip += TranslationServer.translate(&" · %d%% similar") % similarity
	return tip


## `text` cut from the left to fit `room` (`…ore/util.rs`), keeping at least
## its last `keep` characters (or "" when `keep` is 0 and nothing fits);
## `measure` gives a string's width.
static func left_trimmed(text: String, room: float, keep: int, measure: Callable) -> String:
	if float(measure.call(text)) <= room:
		return text
	for start: int in range(1, text.length() - keep):
		var cut: String = "…" + text.substr(start)
		if float(measure.call(cut)) <= room:
			return cut
	return "…" + text.right(keep) if keep > 0 else ""


## The diff header's path in `room`: `[muted lead, file name]`. A rename or
## copy shows both full paths, `src/util.rs → lib/core/` before `util.rs`.
## When too wide the old path's folders give way first (`…/util.rs → lib/`),
## then the new path's folders (`…/util.rs → util.rs`), then the old name
## (`… → util.rs`); the new name stays whole.
static func header_path(path: String, original: String, room: float, measure: Callable) -> PackedStringArray:
	var name: String = path.get_file()
	var dir: String = path.get_base_dir()
	var new_lead: String = dir + "/" if not dir.is_empty() else ""
	var old: String = "" if original.is_empty() or original == path else original
	var arrow: String = " → " if not old.is_empty() else ""
	var width: Callable = func(lead: String) -> float: return float(measure.call(lead + name))
	if room <= 0.0 or float(width.call(old + arrow + new_lead)) <= room:
		return PackedStringArray([old + arrow + new_lead, name])
	var old_cut: String = old
	if not old.is_empty():
		var keep: int = mini(original.get_file().length() + 1, old.length())
		old_cut = left_trimmed(old, room - float(width.call(arrow + new_lead)), keep, measure)
		if old_cut.length() > old.length():
			old_cut = old
	var new_cut: String = left_trimmed(new_lead, room - float(width.call(old_cut + arrow)), 0, measure)
	if float(width.call(old_cut + arrow + new_cut)) <= room:
		return PackedStringArray([old_cut + arrow + new_cut, name])
	if not old.is_empty() and float(width.call("…" + arrow)) <= room:
		return PackedStringArray(["…" + arrow, name])
	return PackedStringArray(["", name])


## The new path's folders in `lead` (`header_path`'s), as `[text, folder]`
## in order: `src/ui/` -> `["src/", "src/"], ["ui/", "src/ui/"]`. One cut
## short stands for the whole folder: `…ui/` -> `["…ui/", "src/ui/"]`.
static func lead_folders(lead: String, path: String) -> Array[PackedStringArray]:
	var out: Array[PackedStringArray] = []
	var dir: String = path.get_base_dir()
	var whole: String = dir + "/"
	var shown: String = lead
	if lead.ends_with(whole):
		shown = whole
	elif lead.contains(" → "):
		shown = lead.substr(lead.rfind(" → ") + 3)
	if dir.is_empty() or shown.is_empty():
		return out
	var cut: bool = shown != whole
	var first: int = whole.length() - shown.trim_prefix("…").length() if cut else 0
	var start: int = 0
	while start < whole.length():
		var end: int = whole.find("/", start) + 1
		if end > first:
			var text: String = whole.substr(maxi(start, first), end - maxi(start, first))
			out.append(PackedStringArray([("…" if cut and out.is_empty() else "") + text, whole.left(end)]))
		start = end
	return out


func _text_width(text: String) -> float:
	return _font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, _font_size).x


## `text` on one line of `width`, cut with an ellipsis when it doesn't fit.
func _trimmed(text: String, width: float) -> TextLine:
	var line: TextLine = TextLine.new()
	line.add_string(text, _font, _font_size)
	line.width = maxf(1.0, width)
	line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	return line


## The status icon of `code` (white, to tint with `code_color`), or null.
static func code_icon(code: String) -> Texture2D:
	return AppTheme.icon(CODE_ICONS[code]) if CODE_ICONS.has(code) else null


## The colour of `code`'s icon in `control`'s theme.
static func code_color(control: Control, code: String) -> Color:
	return control.get_theme_color(CODE_COLORS.get(code, &"dir_color"), THEME_TYPE)


## The muted colour of a path's folder in `control`'s theme.
static func dir_color(control: Control) -> Color:
	return control.get_theme_color(&"dir_color", THEME_TYPE)


## "Added", "Modified", ... for `code`.
static func code_name(code: String) -> String:
	return TranslationServer.translate(CODE_NAMES.get(code, ""))


## Width the checkbox takes (with its gap), when shown.
func pick_width() -> float:
	return _picks.size + _padding if show_picks else 0.0


## Whether `at` (in the row's coordinates) is on the checkbox of a row drawn in `rect`.
func is_on_pick(rect: Rect2, at: Vector2) -> bool:
	return show_picks and at.x >= rect.position.x and at.x < rect.position.x + _padding + pick_width()
