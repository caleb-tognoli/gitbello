class_name CompareCommitList
extends CommitList
## The commits of a comparison, drawn as History's rows
## without the graph: an **All changes** row, then "Only on <right> (N)" and
## "Only on <left> (N)", each newest first (`RepoSession.compare_commits()`,
## fetched for a window around the visible rows). The cursor's commit
## narrows the files to its own; All changes shows the whole comparison.
## Ctrl/Shift select several commits to cherry-pick. The section headers are
## one-line rows that the cursor skips; clicking one folds its commits. The
## left side's header has an **Include** pill: on, All changes is the full
## difference (from the left side's tip, so its commits show undone); off,
## only what the right side changed since the fork, and the left side's
## commits are dimmed. Without shared history it stays on.
## In Versions mode (two versions of a branch) one section lists the pairs,
## newest first, under their counts ("1 kept · 1 edited · 1 dropped");
## an edited, dropped or added commit has a chip in the change's colour, and
## a dropped one is dimmed.

## The cursor moved to a commit (its `oid`) or to All changes ("").
signal focus_changed(oid: String)
## The Include pill was clicked.
signal include_toggled()

## One-line rows the cursor skips.
const HEADER_KINDS: Array[String] = ["right", "left", "more", "versions", "capped"]
## Headers a click folds.
const FOLDING_KINDS: Array[String] = ["right", "left", "versions"]
## Commits a side may have for Versions mode (`range_diff::VERSIONS_LIMIT`).
const VERSIONS_LIMIT: int = 200
## Versions mode: the chip of each pair that has one, and its colour.
const PAIR_CHIPS: Dictionary[String, String] = {"edited": "Edited", "dropped": "Dropped", "added": "Added"}
const PAIR_COLORS: Dictionary[String, StringName] = {
	"edited": &"edited_color", "dropped": &"dropped_color", "added": &"added_color",
}
const PAIR_TIPS: Dictionary[String, String] = {
	"same": "Kept: the same change and message",
	"edited": "Edited: the change or message differs",
	"dropped": "Dropped: only the old version has it",
	"added": "Added: only the new version has it",
}
## Theme type of the pairs' chips.
const VERSIONS_THEME_TYPE: StringName = &"CompareVersions"

## The side names for the section headers.
var _left_name: String = ""
var _right_name: String = ""
var _listed_right: int = 0
var _total: int = 0
var _file_count: int = 0
var _truncated: bool = false
## Folded sections ("right", "left"), kept while the sides keep their names.
var _collapsed: Dictionary[String, bool] = {}
## Versions mode: the pairs' counts by kind, and whether a side had too
## many commits to pair (with each side's count).
var _versions: bool = false
var _pairs: Dictionary = {}
var _capped: bool = false
var _old_count: int = 0
var _new_count: int = 0
var _chip_box: StyleBoxFlat = StyleBoxFlat.new()
## The rows, in runs: {kind, start (row), count, index (of the first
## commit, for `commit` runs)}.
var _runs: Array[Dictionary] = []
## The cursor before the last move, to skip headers in its direction.
var _last_cursor: int = -1
var _line: TextLine = TextLine.new()
## Whether All changes includes the left side's commits (the full
## difference), and whether that cannot change (no shared history).
var _included: bool = false
var _include_locked: bool = false
## Where the Include pill was drawn last frame (empty when not shown).
var _pill_rect: Rect2 = Rect2()
var _pill_hovered: bool = false


func _init() -> void:
	super()
	show_graph = false
	follows_graph = false


func _ready() -> void:
	super()
	selection_changed.connect(_on_selection)


## Shows the comparison's commits (`RepoSession.compare_info()`), the
## cursor on `focus` (a commit's oid, or All changes for ""). Emits nothing.
func show_commits(info: Dictionary, left_name: String, right_name: String, focus: String) -> void:
	if left_name != _left_name or right_name != _right_name:
		_collapsed.clear()
	_left_name = left_name
	_right_name = right_name
	_total = int(info.get("commit_count", 0))
	_listed_right = int(info.get("listed_right", 0))
	_truncated = bool(info.get("commits_truncated", false))
	_file_count = int(info.get("all_file_count", 0))
	_include_locked = not bool(info.get("can_fork", true))
	_included = _include_locked or String(info.get("mode", "")) == "exact"
	_versions = String(info.get("mode", "")) == "versions"
	_pairs = info.get("pairs", {})
	_capped = bool(info.get("versions_capped", false))
	_old_count = int(info.get("only_left", 0))
	_new_count = int(info.get("only_right", 0))
	_layout()
	reload()
	var row: int = row_of(focus)
	set_block_signals(true)
	select_only(row if row >= 0 else 0)
	set_block_signals(false)
	_last_cursor = cursor
	if row >= 0:
		scroll_to_row(row)


## What row `row` is: `all`, `right` or `left` (a section header),
## `versions` (Versions mode's header), `commit`, `more` (commits left out),
## `capped` (too many commits to pair) or "".
func kind_at(row: int) -> String:
	var run: Dictionary = _run_of(row)
	return String(run.get("kind", ""))


## Whether section `kind` ("right", "left" or "versions") is folded.
func is_collapsed(kind: String) -> bool:
	return bool(_collapsed.get(kind, false))


## Folds or unfolds section `kind` ("right", "left" or "versions"). The cursor stays on
## its commit, or moves to All changes when that commit is folded away.
func toggle_section(kind: String) -> void:
	var focused: String = String(commit_at(cursor).get("oid", "")) if kind_at(cursor) == "commit" else ""
	_collapsed[kind] = not is_collapsed(kind)
	_layout()
	reload()
	var row: int = row_of(focused)
	if row < 0:
		select_only(0)
	else:
		set_block_signals(true)
		select_only(row)
		set_block_signals(false)
	_last_cursor = cursor


## Whether All changes includes the left side's commits (the pill is on).
func includes_left() -> bool:
	return _included


## Whether the pill cannot be turned off (the sides share no history).
func include_locked() -> bool:
	return _include_locked


## Whether `row` is drawn faded (a left-side commit left out of All changes).
func is_row_dimmed(row: int) -> bool:
	return kind_at(row) == "commit" and _is_dimmed(row, commit_at(row))


## Where the Include pill was drawn (local), or an empty rect.
func include_pill_rect() -> Rect2:
	return _pill_rect


## The commit at `row` (`RepoSession.compare_commits` row), or empty.
func commit_at(row: int) -> Dictionary:
	return row_data(row) if kind_at(row) == "commit" else {}


## The row of commit `oid` (or of All changes for ""), or -1 (also when its
## section is folded).
func row_of(oid: String) -> int:
	if oid.is_empty():
		return 0
	if session == null:
		return -1
	var index: int = session.compare_commit_index(oid)
	for run: Dictionary in _runs:
		var first: int = int(run.get("index", -1))
		if run["kind"] == "commit" and index >= first and index < first + int(run["count"]):
			return int(run["start"]) + index - first
	return -1


## The selected commits, oldest first (as cherry-pick applies them).
func selected_commits() -> Array[Dictionary]:
	var commits: Array[Dictionary] = []
	for row: int in selected_rows():
		if kind_at(row) == "commit":
			var commit: Dictionary = commit_at(row).duplicate()
			commit["row"] = row
			commits.append(commit)
	commits.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		if int(a["time"]) != int(b["time"]):
			return int(a["time"]) < int(b["time"])
		return int(a["row"]) > int(b["row"]))
	return commits


func _commit_index(row: int) -> int:
	var run: Dictionary = _run_of(row)
	if run.get("kind", "") != "commit":
		return -1
	return int(run["index"]) + row - int(run["start"])


## All changes, then each side's header and (unless folded) its commits,
## then "more" when the list was cut short.
func _layout() -> void:
	_runs.clear()
	_add_run("all", 1)
	if _versions:
		if _capped:
			_add_run("capped", 1)
		elif _total > 0:
			_add_run("versions", 1)
			if not is_collapsed("versions"):
				_add_run("commit", _total, 0)
		return
	var listed_left: int = _total - _listed_right
	for side: Array in [["right", _listed_right, 0], ["left", listed_left, _listed_right]]:
		var kind: String = side[0]
		var count: int = side[1]
		if count > 0:
			_add_run(kind, 1)
			if not is_collapsed(kind):
				_add_run("commit", count, int(side[2]))
	if _truncated:
		_add_run("more", 1)


func _add_run(kind: String, count: int, index: int = -1) -> void:
	var start: int = 0
	if not _runs.is_empty():
		start = int(_runs[-1]["start"]) + int(_runs[-1]["count"])
	_runs.append({"kind": kind, "start": start, "count": count, "index": index})


func _run_of(row: int) -> Dictionary:
	if row < 0:
		return {}
	for run: Dictionary in _runs:
		if row < int(run["start"]) + int(run["count"]):
			return run
	return {}


func _get_row_count() -> int:
	if _runs.is_empty():
		return 0
	return int(_runs[-1]["start"]) + int(_runs[-1]["count"])


## Section headers and "more" are one-line rows; All changes and the
## commits have History's height.
func _run_height(kind: String) -> float:
	if kind in HEADER_KINDS:
		return float(maxi(1, get_theme_constant(&"row_height", THEME_TYPE)))
	return row_height()


func row_top(row: int) -> float:
	var top: float = 0.0
	for run: Dictionary in _runs:
		var start: int = int(run["start"])
		var count: int = int(run["count"])
		var height: float = _run_height(String(run["kind"]))
		if row < start + count:
			return top + (row - start) * height
		top += count * height
	return top


func row_extent(row: int) -> float:
	return _run_height(kind_at(row))


func row_at_offset(offset: float) -> int:
	var top: float = 0.0
	for run: Dictionary in _runs:
		var count: int = int(run["count"])
		var height: float = _run_height(String(run["kind"]))
		if offset < top + count * height:
			return int(run["start"]) + int(maxf(0.0, offset - top) / height)
		top += count * height
	return _get_row_count()


## The short rows let a few more rows show.
func visible_row_count() -> int:
	return super() + 3


func _fetch_rows(start: int, count: int) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	if session == null:
		return out
	var end: int = mini(start + count, row_count())
	# One fetch for the commits among the rows.
	var first: int = -1
	var last: int = -1
	for row: int in range(start, end):
		var index: int = _commit_index(row)
		if index >= 0:
			first = index if first < 0 else first
			last = index
	var commits: Array[Dictionary] = []
	if first >= 0:
		commits = session.compare_commits(first, last - first + 1)
	for row: int in range(start, end):
		var kind: String = kind_at(row)
		var data: Dictionary = {"row": row, "kind": kind}
		if kind == "commit":
			var at: int = _commit_index(row) - first
			if at < 0 or at >= commits.size():
				continue
			data = commits[at].duplicate()
			data["row"] = row
			data["kind"] = kind
		out.append(data)
	return out


## A click on the Include pill toggles it; one elsewhere on a section header
## folds it; one on "more" does nothing.
func _gui_input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		_set_pill_hovered(_on_pill(motion.position))
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_RIGHT]:
		if _on_pill(mouse.position):
			if mouse.button_index == MOUSE_BUTTON_LEFT and not _include_locked:
				include_toggled.emit()
			accept_event()
			return
		var kind: String = kind_at(row_at(mouse.position))
		if kind in HEADER_KINDS:
			grab_focus()
			if kind in FOLDING_KINDS and mouse.button_index == MOUSE_BUTTON_LEFT and not mouse.double_click:
				toggle_section(kind)
			accept_event()
			return
	super(event)


func _notification(what: int) -> void:
	super(what)
	if what == NOTIFICATION_MOUSE_EXIT:
		_set_pill_hovered(false)


func _on_pill(at: Vector2) -> bool:
	return _pill_rect.has_area() and _pill_rect.has_point(at)


func _set_pill_hovered(value: bool) -> void:
	if value == _pill_hovered:
		return
	_pill_hovered = value
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if value and not _include_locked 			else Control.CURSOR_ARROW
	queue_redraw()


## The left side's commits fade while All changes leaves them out; in
## Versions mode, the dropped commits.
func _is_dimmed(row: int, data: Dictionary) -> bool:
	if _versions:
		return super(row, data) or String(data.get("pair", "")) == "dropped"
	return super(row, data) or (not _included and _side_of(row) == "left")


## The section (`right` or `left`) commit row `row` belongs to, or "".
func _side_of(row: int) -> String:
	var index: int = _commit_index(row)
	if index < 0:
		return ""
	return "right" if index < _listed_right else "left"


## Moves off a section header in the direction the cursor went.
func _on_selection() -> void:
	var kind: String = kind_at(cursor)
	if kind in HEADER_KINDS:
		var step: int = -1 if cursor < _last_cursor else 1
		var row: int = cursor + step
		while row >= 0 and row < row_count() and kind_at(row) not in ["all", "commit"]:
			row += step
		if row < 0 or row >= row_count():
			row = _last_cursor
		select_only(row)
		return
	_last_cursor = cursor
	match kind:
		"all":
			focus_changed.emit("")
		"commit":
			focus_changed.emit(String(commit_at(cursor).get("oid", "")))


func _draw() -> void:
	_pill_rect = Rect2()
	super()


func _draw_row(row: int, rect: Rect2, selected_row: bool) -> void:
	var kind: String = kind_at(row)
	if kind == "commit":
		super(row, rect, selected_row)
		return
	var padding: float = float(get_theme_constant(&"padding", LIST_THEME_TYPE))
	var inner: Rect2 = rect.grow_individual(-padding, 0.0, -padding, 0.0)
	match kind:
		"all":
			var font_size: int = get_theme_font_size(&"font_size", &"Label")
			var meta_size: int = get_theme_font_size(&"meta_font_size", LIST_THEME_TYPE)
			var title: TextLine = _text_line(tr("All changes"), inner.size.x, font_size)
			var meta: TextLine = _text_line(ListHeader.count_text(_file_count, "changed file"), inner.size.x, meta_size)
			var gap: float = float(get_theme_constant(&"line_gap", LIST_THEME_TYPE))
			var top: float = rect.position.y + (rect.size.y - title.get_size().y - gap - meta.get_size().y) * 0.5
			title.draw(get_canvas_item(), Vector2(inner.position.x, top), get_theme_color(&"subject_color", LIST_THEME_TYPE))
			meta.draw(get_canvas_item(), Vector2(inner.position.x, top + title.get_size().y + gap),
					get_theme_color(&"meta_color", LIST_THEME_TYPE))
		"right":
			_draw_section(tr("Only on %s (%d)") % [_right_name, _listed_right], inner, is_collapsed(kind))
		"left":
			var pill_left: float = _draw_include_pill(inner)
			var name_rect: Rect2 = inner
			name_rect.end.x = pill_left - float(get_theme_constant(&"label_gap", LIST_THEME_TYPE))
			_draw_section(tr("Only on %s (%d)") % [_left_name, _total - _listed_right], name_rect, is_collapsed(kind))
		"more":
			_draw_section(tr("More commits are not listed"), inner, false, false)
		"versions":
			_draw_section(versions_text(), inner, is_collapsed(kind))
		"capped":
			_draw_section(tr("Too many commits to pair (%d and %d)") % [_old_count, _new_count], inner, false, false)


## A section's name, after its fold arrow, centred in its row.
func _draw_section(text: String, rect: Rect2, collapsed: bool, arrow: bool = true) -> void:
	var color: Color = get_theme_color(&"section_color", ComparePicker.THEME_TYPE)
	var x: float = rect.position.x
	if arrow:
		var icon: Texture2D = AppTheme.icon(&"GuiTreeArrowRight" if collapsed else &"GuiTreeArrowDown")
		var icon_size: Vector2 = icon.get_size()
		draw_texture(icon, Vector2(x, roundf(rect.position.y + (rect.size.y - icon_size.y) * 0.5)), color)
		x += icon_size.x + float(get_theme_constant(&"label_gap", LIST_THEME_TYPE))
	var line: TextLine = _text_line(text, rect.end.x - x, get_theme_font_size(&"meta_font_size", LIST_THEME_TYPE))
	line.draw(get_canvas_item(), Vector2(x, roundf(rect.position.y + (rect.size.y - line.get_size().y) * 0.5)), color)


## The Include pill at the right of `rect` (the left side's header), filled
## while on; returns its left edge.
func _draw_include_pill(rect: Rect2) -> float:
	var on: bool = _included
	var style_name: String = "include_on" if on else "include_off"
	if _pill_hovered and not _include_locked:
		style_name += "_hover"
	var box: StyleBox = get_theme_stylebox(StringName(style_name), LIST_THEME_TYPE)
	var line: TextLine = TextLine.new()
	line.add_string(tr("Include"), get_theme_font(&"font", &"Label"), get_theme_font_size(&"include_font_size", LIST_THEME_TYPE))
	var text_size: Vector2 = line.get_size()
	var pill_size: Vector2 = (text_size + box.get_minimum_size()).round()
	var top: float = roundf(rect.position.y + (rect.size.y - pill_size.y) * 0.5)
	var pill: Rect2 = Rect2(Vector2(rect.end.x - pill_size.x, top), pill_size)
	draw_style_box(box, pill)
	var color: Color = get_theme_color(&"include_on_color" if on else &"include_color", LIST_THEME_TYPE)
	if _include_locked:
		color.a *= 0.6
	line.draw(get_canvas_item(), pill.position + Vector2(box.get_margin(SIDE_LEFT), box.get_margin(SIDE_TOP)), color)
	_pill_rect = pill
	return pill.position.x


## No line under the last commit of a section.
func _draw_divider(row: int, rect: Rect2, subject_x: float) -> void:
	if kind_at(row + 1) == "commit":
		super(row, rect, subject_x)


func _text_line(text: String, width: float, font_size: int) -> TextLine:
	_line = TextLine.new()
	_line.width = maxf(0.0, width)
	_line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_line.add_string(text, get_theme_font(&"font", &"Label"), font_size)
	return _line


func _get_tooltip(at_position: Vector2) -> String:
	var row: int = row_at(at_position)
	match kind_at(row):
		"left":
			if _on_pill(at_position):
				if _include_locked:
					return tr("No shared history: every difference is shown.")
				return tr("Compare with %s's tip: these commits show as undone.") % _left_name
		"all":
			if _versions:
				return tr("Every file that differs between the two versions")
			return tr("Every file the comparison changes")
		"capped":
			return tr("Pairing compares every commit with every other: up to %d on each side.") % VERSIONS_LIMIT
		"commit":
			var shown: String = super(at_position)
			if not shown.is_empty():
				return shown
			var data: Dictionary = commit_at(row)
			var lines: PackedStringArray = PackedStringArray()
			var pair: String = String(data.get("pair", ""))
			if PAIR_TIPS.has(pair):
				lines.append(tr(PAIR_TIPS[pair]))
			if int(data.get("parents", 0)) > 1:
				lines.append(tr("Merge commit"))
			if bool(data.get("in_head", false)):
				lines.append(tr("Already in the current branch"))
			return "\n".join(lines)
	return ""


## Versions mode's header: the pairs' counts ("1 kept · 2 edited").
func versions_text() -> String:
	var parts: PackedStringArray = PackedStringArray()
	for entry: Array in [["same", "%d kept"], ["edited", "%d edited"], ["dropped", "%d dropped"], ["added", "%d added"]]:
		var count: int = int(_pairs.get(entry[0], 0))
		if count > 0:
			parts.append(tr(String(entry[1])) % count)
	return " · ".join(parts)


## Whether the list shows two versions' pairs.
func shows_versions() -> bool:
	return _versions


func _trailing_width(data: Dictionary) -> float:
	var pair: String = String(data.get("pair", ""))
	if not _versions or not PAIR_CHIPS.has(pair):
		return 0.0
	return _pair_chip_size(tr(PAIR_CHIPS[pair])).x


func _draw_trailing(_row: int, data: Dictionary, rect: Rect2, alpha: float) -> void:
	var pair: String = String(data.get("pair", ""))
	if not PAIR_CHIPS.has(pair):
		return
	var text: String = tr(PAIR_CHIPS[pair])
	var color: Color = get_theme_color(PAIR_COLORS[pair], VERSIONS_THEME_TYPE)
	# A dropped commit's chip keeps its colour: it says why the row is faded.
	if pair != "dropped":
		color.a *= alpha
	var chip_size: Vector2 = _pair_chip_size(text)
	var chip: Rect2 = Rect2(rect.position.x, roundf(rect.get_center().y - chip_size.y * 0.5), chip_size.x, chip_size.y)
	_chip_box.bg_color = Color(color, color.a * 0.16)
	_chip_box.set_corner_radius_all(get_theme_constant(&"chip_radius", VERSIONS_THEME_TYPE))
	draw_style_box(_chip_box, chip)
	var font: Font = get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"chip_font_size", VERSIONS_THEME_TYPE)
	var baseline: float = chip.position.y + (chip.size.y + font.get_ascent(font_size) - font.get_descent(font_size)) * 0.5
	draw_string(font, Vector2(chip.position.x + float(get_theme_constant(&"chip_padding", VERSIONS_THEME_TYPE)), baseline),
			text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)


func _pair_chip_size(text: String) -> Vector2:
	var font: Font = get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"chip_font_size", VERSIONS_THEME_TYPE)
	var text_size: Vector2 = font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size)
	return Vector2(text_size.x + float(get_theme_constant(&"chip_padding", VERSIONS_THEME_TYPE)) * 2.0, text_size.y)
