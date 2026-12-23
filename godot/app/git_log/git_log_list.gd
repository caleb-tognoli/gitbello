class_name GitLogList
extends VirtualList
## The Git log's rows (docs/GIT_LOG.md), newest first: running actions with
## their elapsed time and Stop, then a header per day over its actions and
## failures, with the background work between them folded into one dim row
## ("42 in background") that opens in place. A row is the state's icon, the
## verb, what it acted on (or its git command), the error of a failed one,
## the repository and the time.
##
## The selection stays on its run, and new rows never move what is read: a
## list scrolled down, or under the mouse, keeps its rows where they are;
## one left at the top shows the newest. Rows come from
## `Core.git_log_rows()`, a window at a time.

## Another run was selected (0 for none).
signal run_selected(id: int)
## Stop was pressed on the running action `id`.
signal stop_requested(id: int)
## A fold was opened or closed.
signal folds_changed()

const LOG_THEME: StringName = &"GitLog"
## Rows fetched above and below the visible ones.
const MARGIN: int = 40
## The icon of each kind of object.
const OBJECT_ICONS: Dictionary[String, StringName] = {
	"branch": &"GitBranch", "tag": &"GitTag", "remote": &"GitRemote", "commit": &"GitCommit",
	"file": &"TextFile", "shelf": &"GitShelf", "worktree": &"GitWorktree",
}
## How several of each kind read.
const OBJECT_COUNTS: Dictionary[String, String] = {
	"branch": "%d branches", "tag": "%d tags", "remote": "%d remotes", "commit": "%d commits",
	"file": "%d files", "shelf": "%d shelves", "worktree": "%d worktrees",
}
const STATE_ICONS: Dictionary[String, StringName] = {
	"ok": &"StatusSuccess", "failed": &"StatusError", "cancelled": &"Skip",
}

## The folds that are open, by id.
var open_folds: Dictionary[int, bool] = {}
## The filter's text, marked in the rows.
var needle: String = "":
	set(value):
		needle = value.strip_edges().to_lower()
		queue_redraw()
## Every repository is listed: the rows name theirs (one repository's only
## name a linked worktree).
var names_repository: bool = true

var _rows: Dictionary[int, Dictionary] = {}
## The selected run, 0 for none, or the selected fold, 0 for none.
var _run: int = 0
var _fold: int = 0
## The list was left at its top: it shows the newest rows.
var _follows: bool = true
var _syncing: bool = false
var _hovered: int = -1
var _stop_hovered: bool = false
## Turns the running rows' spinner.
var _spin: Timer = Timer.new()


func _init() -> void:
	super()
	multi_select = false


func _ready() -> void:
	super()
	_spin.wait_time = 1.0 / 15.0
	_spin.timeout.connect(queue_redraw)
	add_child(_spin, false, Node.INTERNAL_MODE_FRONT)
	selection_changed.connect(_on_selection)
	row_activated.connect(func(row: int) -> void: toggle_fold(row))
	mouse_exited.connect(_on_mouse_exited)
	visibility_changed.connect(_update_spin)


func row_height() -> float:
	return float(maxi(1, get_theme_constant(&"row_height", LOG_THEME)))


func _get_row_count() -> int:
	return int(Core.git_log_counts().get("rows", 0))


func _prepare_rows(first: int, count: int) -> void:
	if _rows.has(first) and _rows.has(first + count - 1):
		return
	_rows.clear()
	var start: int = maxi(0, first - MARGIN)
	var data: Array[Dictionary] = Core.git_log_rows(start, count + 2 * MARGIN)
	for i: int in data.size():
		_rows[start + i] = data[i]


## Row `row`'s data (`Core.git_log_rows`), or {}.
func row_data(row: int) -> Dictionary:
	if row < 0 or row >= row_count():
		return {}
	if not _rows.has(row):
		_prepare_rows(row, 1)
	return _rows.get(row, {})


## The selected run, 0 for none.
func selected_run() -> int:
	return _run


## Selects run `id` and shows it; false when no row does.
func select_run(id: int) -> bool:
	var row: int = Core.git_log_row_of(id)
	if row < 0:
		return false
	select_only(row)
	scroll_to_row(row)
	_follows = scroll_offset() <= 0.0
	return true


## The first run in the rows, 0 for none.
func first_run() -> int:
	for row: int in mini(row_count(), 200):
		if _is_run(row_data(row)):
			return int(row_data(row)["id"])
	return 0


## The log or the filter changed: reads the rows again, keeping the
## selection on its run and, unless the list shows its newest rows, the rows
## on screen where they are. `rebuilt` (another filter) starts at the top.
func reload(rebuilt: bool = false) -> void:
	var anchor: Dictionary = {}
	var at: float = 0.0
	if not rebuilt and row_count() > 0 and (not _follows or _under_mouse()):
		var top: int = first_visible_row()
		# A day's header can move apart from its rows: hold on to a run.
		while top < row_count() - 1 and String(row_data(top).get("kind", "")) == "day":
			top += 1
		anchor = row_data(top)
		at = row_top(top) - scroll_offset()
	_rows.clear()
	_syncing = true
	refresh()
	if _fold != 0:
		select_only(Core.git_log_find_row("fold", _fold))
	else:
		select_only(Core.git_log_row_of(_run) if _run != 0 else -1)
	if not anchor.is_empty():
		var now: int = _row_like(anchor)
		if now >= 0:
			set_scroll_offset(row_top(now) - at)
	elif rebuilt:
		set_scroll_offset(0.0)
		_follows = true
	else:
		set_scroll_offset(0.0)
	_syncing = false
	_update_spin()


## Opens or closes the fold at `row`; false when it is none.
func toggle_fold(row: int) -> bool:
	var data: Dictionary = row_data(row)
	if String(data.get("kind", "")) != "fold":
		return false
	set_fold(row, not open_folds.has(int(data["id"])))
	return true


func set_fold(row: int, open: bool) -> void:
	var id: int = int(row_data(row)["id"])
	if open == open_folds.has(id):
		return
	if open:
		open_folds[id] = true
	else:
		open_folds.erase(id)
	_follows = false
	folds_changed.emit()
	select_only(Core.git_log_find_row("fold", id))


## The shown rows as text (for tests and the visual script).
func texts() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: int in row_count():
		out.append(row_text(row_data(row)))
	return out


## A row as text: "verb · object · error · repository · time".
func row_text(data: Dictionary) -> String:
	match String(data.get("kind", "")):
		"day":
			return day_text(int(data["id"]))
		"fold":
			return fold_text(data)
	var parts: PackedStringArray = PackedStringArray()
	for part: String in [JobVerbs.of(String(data["label"])), object_text(data), repeats_text(data), error_text(data),
			_place(data), _time(data)]:
		if not part.is_empty():
			parts.append(part)
	return " · ".join(parts)


## What a run acted on: "main", "3 files", a commit's subject, else its git
## command.
static func object_text(data: Dictionary) -> String:
	var count: int = int(data.get("objects", 0))
	if count > 1:
		return _t(OBJECT_COUNTS[String(data["object_kind"])]) % count
	if count == 1:
		return String(data["object"])
	var command: String = String(data.get("command", ""))
	return "git " + command if not command.is_empty() else ""


static func error_text(data: Dictionary) -> String:
	return String(data.get("error", "")) if String(data.get("state", "")) == "failed" else ""


## "×12" for a background failure that repeated, else "".
static func repeats_text(data: Dictionary) -> String:
	var count: int = int(data.get("count", 1))
	return "×%d" % count if count > 1 else ""


static func fold_text(data: Dictionary) -> String:
	return _t("%d in background") % int(data["count"])


## Day `day` (days since 1970, local time): "Today", "Yesterday",
## "Mon, Dec 21".
static func day_text(day: int) -> String:
	var today: int = floori((Time.get_unix_time_from_system() + RelativeDate.local_offset()) / 86400.0)
	if day == today:
		return _t("Today")
	if day == today - 1:
		return _t("Yesterday")
	var date: Dictionary = Time.get_date_dict_from_unix_time(day * 86400)
	var weekday: String = _t(ActivityPage.WEEKDAYS_SHORT[(int(date["weekday"]) + 6) % 7])
	var month: String = _t(RelativeDate.MONTHS[int(date["month"]) - 1])
	return "%s, %s" % [weekday, _t("{month} {day}").format({"month": month, "day": int(date["day"])})]


## `when` (unix seconds) as "14:32", local time.
static func clock_text(when: float, seconds: bool = false) -> String:
	var text: String = Time.get_time_string_from_unix_time(int(when) + RelativeDate.local_offset())
	return text if seconds else text.left(5)


## A duration: "340 ms", "1.2 s", "42 s", "3 m 05 s".
static func duration_text(msec: int) -> String:
	if msec < 1000:
		return "%d ms" % msec
	if msec < 10_000:
		return "%.1f s" % (msec / 1000.0)
	return elapsed_text(roundi(msec / 1000.0))


## Whole seconds: "42 s", "3 m 05 s".
static func elapsed_text(seconds: int) -> String:
	return "%d s" % maxi(0, seconds) if seconds < 60 else "%d m %02d s" % [floori(seconds / 60.0), seconds % 60]


func _is_run(data: Dictionary) -> bool:
	return data.has("label")


func _under_mouse() -> bool:
	return is_visible_in_tree() and _hovered >= 0


## The row that shows what `data` showed before the rows changed, or -1.
func _row_like(data: Dictionary) -> int:
	if _is_run(data):
		return Core.git_log_row_of(int(data["id"]))
	return Core.git_log_find_row(String(data["kind"]), int(data["id"]))


func _on_selection() -> void:
	if _syncing:
		return
	var data: Dictionary = row_data(cursor) if selection_row() >= 0 else {}
	_fold = int(data["id"]) if String(data.get("kind", "")) == "fold" else 0
	if _fold != 0:
		# Its background work is not read here: the details stay.
		return
	var id: int = int(data["id"]) if _is_run(data) else 0
	if id != _run:
		_run = id
		run_selected.emit(id)


func _on_scroll_changed(value: float) -> void:
	super(value)
	if not _syncing:
		_follows = value <= 0.0


func _on_mouse_exited() -> void:
	_hovered = -1
	_stop_hovered = false
	if _follows and scroll_offset() > 0.0:
		_syncing = true
		set_scroll_offset(0.0)
		_syncing = false
	queue_redraw()


## Days are passed over: a header has nothing to show.
func _move_cursor(row: int, extend: bool) -> void:
	var step: int = -1 if row < cursor else 1
	var to: int = row
	while to >= 0 and to < row_count() and String(row_data(to).get("kind", "")) == "day":
		to += step
	if to < 0 or to >= row_count():
		scroll_to_row(row)
		return
	super(to, extend)


func _handle_key(key: InputEventKey) -> void:
	var data: Dictionary = row_data(cursor)
	if String(data.get("kind", "")) == "fold" and (key.is_action("ui_right") or key.is_action("ui_left")):
		set_fold(cursor, key.is_action("ui_right"))
		accept_event()
		return
	super(key)


func _handle_mouse(mouse: InputEventMouseButton) -> void:
	var row: int = row_at(mouse.position)
	var data: Dictionary = row_data(row)
	var kind: String = String(data.get("kind", ""))
	if mouse.button_index == MOUSE_BUTTON_LEFT and kind in ["day", "fold"]:
		grab_focus()
		# The second press of a double-click would close it again.
		if kind == "fold" and not mouse.double_click:
			toggle_fold(row)
		accept_event()
		return
	if mouse.button_index == MOUSE_BUTTON_RIGHT and not _is_run(data):
		grab_focus()
		accept_event()
		return
	if mouse.button_index == MOUSE_BUTTON_LEFT and _on_stop(row, mouse.position):
		stop_requested.emit(int(data["id"]))
		accept_event()
		return
	super(mouse)


func _gui_input(event: InputEvent) -> void:
	var motion: InputEventMouseMotion = event as InputEventMouseMotion
	if motion != null:
		var row: int = row_at(motion.position)
		var on_stop: bool = _on_stop(row, motion.position)
		if row != _hovered or on_stop != _stop_hovered:
			_hovered = row
			_stop_hovered = on_stop
			queue_redraw()
	super(event)


func _get_tooltip(at_position: Vector2) -> String:
	var row: int = row_at(at_position)
	var data: Dictionary = row_data(row)
	if _on_stop(row, at_position):
		return TooltipCard.text_for(tr("Stop"))
	if String(data.get("kind", "")) == "fold":
		return TooltipCard.text_for(fold_text(data), "", PackedStringArray([span_text(data)]))
	if not _is_run(data):
		return ""
	var facts: PackedStringArray = PackedStringArray()
	var error: String = error_text(data)
	if not error.is_empty():
		facts.append(error)
	if int(data["count"]) > 1:
		facts.append("%s, %s" % [repeats_text(data), span_text(data)])
	if int(data["objects"]) > 1:
		facts.append(tr("%s and others") % String(data["object"]))
	facts.append(String(data["repo"]))
	return TooltipCard.text_for((JobVerbs.of(String(data["label"])) + " " + object_text(data)).strip_edges(), "", facts)


## The times of the first and last run in a row: "14:02–14:32".
static func span_text(data: Dictionary) -> String:
	var first: String = clock_text(float(data["first"]))
	var last: String = clock_text(float(data["last"]))
	return first if first == last else "%s–%s" % [first, last]


## Where a run ran, for its chip: the repository, or (listing one alone)
## the linked worktree; "" for nothing to tell apart.
func _place(data: Dictionary) -> String:
	if names_repository:
		return String(data["repository"]).get_file()
	return String(data["repo"]).get_file() if String(data["repo"]) != String(data["repository"]) else ""


func _time(data: Dictionary) -> String:
	if String(data["kind"]) == "running":
		return elapsed_text(int(Time.get_unix_time_from_system() - float(data["started"])))
	return clock_text(float(data["last"]))


func _update_spin() -> void:
	var running: bool = is_visible_in_tree() and String(row_data(0).get("kind", "")) == "running"
	if running and _spin.is_stopped():
		_spin.start()
	elif not running:
		_spin.stop()


# --- Drawing ----------------------------------------------------------------


func _stop_rect(rect: Rect2) -> Rect2:
	var side: float = rect.size.y - 6.0
	return Rect2(rect.end.x - side - float(get_theme_constant(&"padding", LOG_THEME)) + 4.0, rect.position.y + 3.0, side, side)


func _on_stop(row: int, at: Vector2) -> bool:
	var data: Dictionary = row_data(row)
	if not bool(data.get("can_stop", false)):
		return false
	return _stop_rect(Rect2(0.0, row_top(row) - scroll_offset(), content_width(), row_extent(row))).has_point(at)


func _draw_row(row: int, rect: Rect2, selected_row: bool) -> void:
	var data: Dictionary = _rows.get(row, {})
	if data.is_empty():
		return
	var kind: String = String(data["kind"])
	var padding: float = float(get_theme_constant(&"padding", LOG_THEME))
	var gap: float = float(get_theme_constant(&"gap", LOG_THEME))
	var side: float = float(get_theme_constant(&"icon_size", LOG_THEME))
	var muted: Color = get_theme_color(&"muted_color", LOG_THEME)
	var text_color: Color = get_theme_color(&"font_color", LOG_THEME)
	var x: float = rect.position.x + padding
	if row == _hovered and not selected_row and kind != "day":
		draw_rect(rect, get_theme_color(&"hover_color", LOG_THEME))
	if kind == "day":
		_text(day_text(int(data["id"])), x, rect, rect.size.x - 2.0 * padding, muted, true)
		return
	if kind == "fold":
		var arrow: StringName = &"ChevronDown" if open_folds.has(int(data["id"])) else &"ChevronRight"
		_icon(arrow, Vector2(x, rect.position.y), rect.size.y, side, get_theme_color(&"dim_color", LOG_THEME))
		_text(fold_text(data), x + side + gap, rect, rect.size.x, get_theme_color(&"dim_color", LOG_THEME))
		return
	var quiet: bool = kind == "background"
	if quiet:
		x += side + gap
		text_color = muted
	var state: String = String(data["state"])
	if kind == "running":
		LoadingIndicator.draw_spinner(self, Vector2(x + side * 0.5, rect.get_center().y), side, Time.get_ticks_msec() / 1000.0)
	elif STATE_ICONS.has(state):
		_icon(STATE_ICONS[state], Vector2(x, rect.position.y), rect.size.y, side,
				get_theme_color(StringName(state + "_color"), LOG_THEME) if not quiet else get_theme_color(&"dim_color", LOG_THEME))
	x += side + gap

	# From the right: the time (or Stop beside the elapsed time), the place.
	var right: float = rect.end.x - padding
	if bool(data["can_stop"]):
		var stop: Rect2 = _stop_rect(rect)
		if _stop_hovered and row == _hovered:
			draw_style_box(get_theme_stylebox(&"stop_hover", LOG_THEME), stop)
		_icon(&"Close", stop.position, stop.size.y, stop.size.x, text_color, side)
		right = stop.position.x - 4.0
	var time: TextLine = _shape(_time(data))
	time.draw(get_canvas_item(), Vector2(right - time.get_size().x, _baseline(rect, time)), muted)
	right -= maxf(time.get_size().x, float(get_theme_constant(&"time_width", LOG_THEME))) + gap
	var place: String = _place(data)
	if not place.is_empty():
		var chip: TextLine = _shape(place, float(get_theme_constant(&"chip_width", LOG_THEME)), true)
		var box: StyleBox = get_theme_stylebox(&"chip", LOG_THEME)
		var chip_size: Vector2 = chip.get_size() + box.get_minimum_size()
		var chip_rect: Rect2 = Rect2(right - chip_size.x, roundf(rect.position.y + (rect.size.y - chip_size.y) * 0.5), chip_size.x, chip_size.y)
		draw_style_box(box, chip_rect)
		chip.draw(get_canvas_item(), chip_rect.position + Vector2(box.get_margin(SIDE_LEFT), box.get_margin(SIDE_TOP)), muted)
		right = chip_rect.position.x - gap

	var verb: String = JobVerbs.of(String(data["label"]))
	if not verb.is_empty():
		var verb_width: float = float(get_theme_constant(&"verb_width", LOG_THEME))
		_text(verb, x, rect, verb_width - gap, muted)
		x += verb_width
	if int(data["objects"]) > 0:
		_icon(OBJECT_ICONS[String(data["object_kind"])], Vector2(x, rect.position.y), rect.size.y, side, muted, 14.0)
		x += side + 4.0
	x = _text(object_text(data), x, rect, right - x, text_color)
	if int(data["count"]) > 1:
		x = _text(repeats_text(data), x + gap, rect, right - x - gap, muted)
	var error: String = error_text(data)
	if not error.is_empty():
		_text(error, x + gap * 1.5, rect, right - x - gap * 1.5, get_theme_color(&"failed_color", LOG_THEME))


func _shape(text: String, width: float = -1.0, small: bool = false) -> TextLine:
	var line: TextLine = TextLine.new()
	line.add_string(text, get_theme_font(&"font", &"Label"),
			get_theme_font_size(&"chip_size" if small else &"font_size", LOG_THEME))
	if width >= 0.0 and line.get_size().x > width:
		line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		line.width = width
	return line


func _baseline(rect: Rect2, line: TextLine) -> float:
	return roundf(rect.position.y + (rect.size.y - line.get_size().y) * 0.5)


## Draws `text` at `x`, cut to `width`, the filter's text marked in it;
## returns where it ends.
func _text(text: String, x: float, rect: Rect2, width: float, color: Color, strong: bool = false) -> float:
	if width < 12.0 or text.is_empty():
		return x
	var line: TextLine = TextLine.new()
	var font: Font = get_theme_font(&"day_font", LOG_THEME) if strong else get_theme_font(&"font", &"Label")
	var font_size: int = get_theme_font_size(&"font_size", LOG_THEME)
	line.add_string(text, font, font_size)
	if line.get_size().x > width:
		line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		line.width = width
	var y: float = _baseline(rect, line)
	if not needle.is_empty() and not strong:
		var from: int = text.to_lower().find(needle)
		while from >= 0:
			var left: float = font.get_string_size(text.left(from), HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
			var span: float = font.get_string_size(text.substr(from, needle.length()), HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
			if left < width:
				draw_rect(Rect2(x + left, y, minf(span, width - left), line.get_size().y), get_theme_color(&"match_color", LOG_THEME))
			from = text.to_lower().find(needle, from + needle.length())
	line.draw(get_canvas_item(), Vector2(x, y), color)
	return x + minf(line.get_size().x, width)


## Draws icon `icon_name` centred in a `cell` by `height` box at `at`.
func _icon(icon_name: StringName, at: Vector2, height: float, cell: float, color: Color, side: float = 16.0) -> void:
	var texture: Texture2D = AppTheme.tintable_icon(icon_name)
	var corner: Vector2 = Vector2(at.x + (cell - side) * 0.5, at.y + (height - side) * 0.5)
	draw_texture_rect(texture, Rect2(corner.round(), Vector2(side, side)), false, color)


static func _t(text: String) -> String:
	return TranslationServer.translate(text)
