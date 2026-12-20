class_name ActivityPage
extends PanelContainer
## The Activity tab (docs/ACTIVITY.md): a week of your work across every
## library repository at a glance, a grid of repositories by day
## (`ActivityGrid`), and the detail of what is picked in a panel beside it
## (below it in a narrow window). The core reads each repository in the
## background (`Core.load_activity`), every week's events before the work
## left behind; placeholder rows stand in for the repositories not read yet.

## The user chose a row: `{repo, worktree, kind ("commit", "changes" or
## "shelf"), oid, branch}`.
signal open_requested(target: Dictionary)
## The panel went on the clipboard.
signal copied()

## A shown week is read again when shown after this long.
const STALE_MSEC: int = 60_000
## Rows of one heading in the panel before "N more".
const PANEL_ROWS: int = 50
const WEEKDAYS: Array[String] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday",
		"Saturday", "Sunday"]
const WEEKDAYS_SHORT: Array[String] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
const EVENT_ICONS: Dictionary[String, StringName] = {
	"commit": &"GitCommit",
	"merge": &"GitMerge",
	"branch_created": &"GitBranchAdd",
	"rebase": &"GitRebase",
	"fast_forward": &"GitFastForward",
	"shelf": &"GitShelf",
}
const LEFT_ICONS: Dictionary[String, StringName] = {
	"uncommitted": &"FileList",
	"unpushed": &"GitPush",
	"never_pushed": &"GitBranch",
	"shelf": &"GitShelf",
}
const THEME_TYPE: StringName = &"Activity"

## Monday 00:00 (local) of the week shown, Unix seconds.
var _week: int = 0
## The repositories asked for, in library order, and their names (told
## apart by their folders when two share one).
var _repos: PackedStringArray = PackedStringArray()
var _names: Dictionary[String, String] = {}
var _loaded_at: int = -STALE_MSEC
var _rebuild_queued: bool = false
## Another week was asked for: the last one stays, faded, until every
## repository's events of the new one are in.
var _held: bool = false
## Some repository's events of the week are still being read.
var _events_pending: bool = false
## The repositories whose loose ends are still being read.
var _left_pending: Dictionary[String, bool] = {}
## The filtered week, by repository: `{events, left}` (`Core.activity`'s,
## filter applied), for the repositories with something to show.
var _model: Dictionary[String, Dictionary] = {}
## What the panel shows, for Copy and tests: rows `{section, repo, kind,
## text, branch, button}` and the copy text's lines.
var _rows: Array[Dictionary] = []
var _copy_lines: PackedStringArray = PackedStringArray()

var _previous: Button = Button.new()
var _this_week: Button = Button.new()
var _next: Button = Button.new()
var _title: Label = Label.new()
var _filter: FilterField = preload("res://ui/filter_field/filter_field.tscn").instantiate() as FilterField
var _refresh: Button = Button.new()
var _status: Label = Label.new()
var _split: BoxContainer = BoxContainer.new()
var _loading: LoadingIndicator = LoadingIndicator.new()
var _overview: VBoxContainer = VBoxContainer.new()
var _grid_scroll: ScrollContainer = ScrollContainer.new()
var _grid: ActivityGrid = ActivityGrid.new()
var _empty: EmptyState = EmptyState.create_compact()
var _panel: PanelContainer = PanelContainer.new()
var _panel_title: Label = Label.new()
## The panel's counts as chips, and as text for Copy and tests.
var _panel_chips: HFlowContainer = HFlowContainer.new()
var _summary_text: String = ""
var _copy: Button = Button.new()
var _panel_scroll: ScrollContainer = ScrollContainer.new()
var _panel_content: VBoxContainer = VBoxContainer.new()
var _body: MarginContainer = MarginContainer.new()


func _ready() -> void:
	theme_type_variation = &"HomePage"
	_body.theme_type_variation = &"HomeMargins"
	var column: VBoxContainer = VBoxContainer.new()
	column.theme_type_variation = &"HomeColumn"
	var top: HBoxContainer = HBoxContainer.new()
	top.theme_type_variation = &"ActivityBar"
	for entry: Array in [[_previous, &"ChevronLeft", previous_week], [_next, &"ChevronRight", next_week]]:
		var button: Button = entry[0]
		button.icon = AppTheme.icon(entry[1])
		button.theme_type_variation = &"ToolbarButton"
		button.pressed.connect(entry[2])
	_this_week.theme_type_variation = &"ToolbarButton"
	_this_week.pressed.connect(func() -> void: show_week(_current_week()))
	_title.theme_type_variation = &"HomeRowName"
	_title.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_filter.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_filter.changed.connect(queue_rebuild)
	_filter.done.connect(func() -> void: _grid.grab_focus())
	_refresh.theme_type_variation = &"ToolbarButton"
	_refresh.icon = AppTheme.icon(&"Reload")
	_refresh.pressed.connect(refresh)
	var divider: VSeparator = VSeparator.new()
	divider.theme_type_variation = &"ActivityBarDivider"
	for control: Control in [_previous, _this_week, _next, _title, divider, _filter, _refresh]:
		top.add_child(control)
	column.add_child(top)
	_status.theme_type_variation = &"DimLabel"
	column.add_child(_status)

	_split.theme_type_variation = &"ActivitySplit"
	_overview.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_overview.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_grid_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_grid_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_AUTO
	var grid_box: VBoxContainer = VBoxContainer.new()
	grid_box.theme_type_variation = &"HomeColumn"
	grid_box.add_child(_grid)
	_grid.picked.connect(_fill_panel)
	_grid_scroll.add_child(grid_box)
	_overview.add_child(_grid_scroll)
	_empty.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_overview.add_child(_empty)
	_split.add_child(_overview)

	_panel.theme_type_variation = &"ActivityPanel"
	_panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_panel.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var panel_column: VBoxContainer = VBoxContainer.new()
	var head: HBoxContainer = HBoxContainer.new()
	_panel_title.theme_type_variation = &"HomeRowName"
	_panel_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_panel_title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	head.add_child(_panel_title)
	_copy.theme_type_variation = &"ToolbarButton"
	_copy.icon = AppTheme.icon(&"ActionCopy")
	_copy.pressed.connect(copy_panel)
	head.add_child(_copy)
	panel_column.add_child(head)
	_panel_chips.theme_type_variation = &"ActivityChips"
	panel_column.add_child(_panel_chips)
	_panel_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_panel_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_panel_content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_panel_content.theme_type_variation = &"ActivityPanelColumn"
	_panel_scroll.add_child(_panel_content)
	panel_column.add_child(_panel_scroll)
	_panel.add_child(panel_column)
	_split.add_child(_panel)
	# The loading line runs along the top of the grid and the panel, in a strip
	# of its own above them (it would square the panel's rounded corners).
	var stage: MarginContainer = MarginContainer.new()
	stage.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var below_line: MarginContainer = MarginContainer.new()
	below_line.theme_type_variation = &"BelowLoadingLine"
	below_line.add_child(_split)
	stage.add_child(below_line)
	stage.add_child(_loading)
	column.add_child(stage)
	_body.add_child(column)
	add_child(_body)

	_week = _current_week()
	Core.activity_ready.connect(func(_path: String) -> void: queue_rebuild())
	Core.library_changed.connect(func(_error: String) -> void: _loaded_at = -STALE_MSEC)
	resized.connect(_fit_width)
	refresh_texts()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		refresh_texts()
		rebuild()


## Called each time the tab shows: the week is read again when it was read
## a while ago, and the grid takes the keys.
func on_shown() -> void:
	if Time.get_ticks_msec() - _loaded_at >= STALE_MSEC:
		refresh()
	if is_visible_in_tree():
		_grid.grab_focus.call_deferred()


## Reads the shown week of every library repository again, and what each
## left behind.
func refresh() -> void:
	_loaded_at = Time.get_ticks_msec()
	_load(true)


## Asks the core for the shown week; `left` reads the loose ends again too.
func _load(left: bool) -> void:
	_names.clear()
	var paths: PackedStringArray = PackedStringArray()
	var names: PackedStringArray = PackedStringArray()
	var hosts: PackedStringArray = PackedStringArray()
	for row: Dictionary in Core.library_rows():
		paths.append(String(row["path"]))
		names.append(String(row["name"]))
		hosts.append(String(Core.ssh_location(String(row["path"])).get("name", "")))
	# Two repositories with one name are told apart by their folders; on
	# different hosts, by their host chips.
	var labels: PackedStringArray = Paths.short_labels(paths)
	for i: int in paths.size():
		var shared: bool = false
		for j: int in names.size():
			if i != j and names[i].to_lower() == names[j].to_lower() and hosts[i] == hosts[j]:
				shared = true
		_names[paths[i]] = labels[i] if shared else names[i]
	_repos = Core.load_activity(_week, int(Time.get_unix_time_from_system()), left)
	rebuild()


## Shows the week from `start` (not past this week); the pick goes back to
## the summary. The week shown stays, faded, until the new one's events are
## read; the loose ends already read are kept.
func show_week(start: int) -> void:
	start = mini(start, _current_week())
	if start != _week and not _grid.rows().is_empty():
		_held = true
		_split.modulate = Color(1.0, 1.0, 1.0, get_theme_constant(&"held_alpha", THEME_TYPE) / 100.0)
	# Back to the summary first, so a held panel still names the week it shows.
	_grid.set_pick(ActivityGrid.Pick.NONE)
	_week = start
	_load(false)


func previous_week() -> void:
	show_week(_week - 7 * 86400)


func next_week() -> void:
	show_week(_week + 7 * 86400)


## Monday 00:00 of the week shown (Unix seconds).
func week() -> int:
	return _week


func filter_field() -> FilterField:
	return _filter


func grid() -> ActivityGrid:
	return _grid


## The panel's rows, in order: `{section ("left" or a day, -1 for a cell),
## repo, kind, text, branch, button}`.
func shown_rows() -> Array[Dictionary]:
	return _rows


func panel_title() -> String:
	return _panel_title.text


## The panel's counts, " · " between them ("" when it has none).
func panel_summary() -> String:
	return _summary_text


## How many repositories have been read (their events and loose ends) of
## those asked for.
func read_count() -> int:
	var read: int = 0
	for path: String in _repos:
		var activity: Dictionary = read_of.call(path)
		if bool(activity.get("events_read", false)) and bool(activity.get("left_read", false)):
			read += 1
	return read


## The last week stays shown, faded, while another week's events are read.
func held() -> bool:
	return _held


func loading() -> LoadingIndicator:
	return _loading


func status_text() -> String:
	return _status.text


func title_text() -> String:
	return _title.text


func empty_state() -> EmptyState:
	return _empty


func queue_rebuild() -> void:
	if not _rebuild_queued:
		_rebuild_queued = true
		rebuild.call_deferred()


## Rebuilds the grid from what was read, filter applied, and the panel for
## the pick (kept when its repository or day is still there). While another
## week's events are read, the last week stays, faded, until they are all in.
func rebuild() -> void:
	_rebuild_queued = false
	_title.text = _week_label()
	_next.disabled = _week >= _current_week()
	_this_week.disabled = _week >= _current_week()
	_show_loading()
	var reads: Dictionary[String, Dictionary] = {}
	var events_in: bool = true
	for path: String in _repos:
		reads[path] = read_of.call(path)
		if not bool(reads[path].get("events_read", false)):
			events_in = false
	if _held:
		if not events_in:
			return
		_held = false
		_split.modulate = Color.WHITE
	_events_pending = not events_in
	var needle: String = _filter.text().strip_edges().to_lower()
	var failed: PackedStringArray = PackedStringArray()
	_left_pending.clear()
	_model.clear()
	var grid_rows: Array[Dictionary] = []
	var pending_rows: int = 0
	for path: String in _repos:
		var read: Dictionary = reads[path]
		if bool(read.get("missing", false)):
			continue
		var host: String = String(Core.ssh_location(path).get("name", ""))
		var unreachable: Dictionary = read.get("connect", {})
		if not unreachable.is_empty():
			# An SSH host that couldn't be read: its row says why (docs/SSH.md).
			if needle.is_empty() or _name(path).to_lower().contains(needle):
				grid_rows.append({"repo": path, "name": _name(path), "host": host, "days": [0, 0, 0, 0, 0, 0, 0],
						"total": 0, "left": 0, "tooltips": [], "unreachable": HostChip.error_text(unreachable),
						"unreachable_tip": HostChip.error_tooltip(unreachable)})
			continue
		if not (read.get("error", {}) as Dictionary).is_empty():
			failed.append(_name(path))
		var events_read: bool = bool(read.get("events_read", false))
		var left_read: bool = bool(read.get("left_read", false))
		if not left_read:
			_left_pending[path] = true
		if not events_read:
			# A placeholder row, as many as the grid shows at once.
			pending_rows += 1
			if pending_rows <= _placeholder_rows():
				grid_rows.append({"repo": path, "name": _name(path), "host": host, "days": [0, 0, 0, 0, 0, 0, 0],
						"total": 0, "left": 0, "tooltips": [], "pending": true, "left_pending": not left_read})
			continue
		var whole: bool = not needle.is_empty() and _name(path).to_lower().contains(needle)
		var events: Array[Dictionary] = []
		for event: Dictionary in read.get("events", []):
			if whole or _matches(needle, event):
				events.append(event)
		var left: Array[Dictionary] = []
		for item: Dictionary in read.get("left", []):
			if whole or _matches(needle, item):
				left.append(item)
		if events.is_empty() and left.is_empty() and (left_read or not needle.is_empty()):
			continue
		_model[path] = {"events": events, "left": left}
		var days: Array[int] = [0, 0, 0, 0, 0, 0, 0]
		var by_day: Array[Array] = [[], [], [], [], [], [], []]
		for event: Dictionary in events:
			var day: int = clampi(int(event["day"]), 0, 6)
			days[day] += 1
			by_day[day].append(event)
		var tips: Array[String] = []
		for day: int in 7:
			tips.append("%s · %s\n%s" % [_name(path), _day_label(day), _counts_text(by_day[day])])
		grid_rows.append({"repo": path, "name": _name(path), "host": host, "days": days, "total": events.size(),
				"left": left.size(), "tooltips": tips, "left_pending": not left_read})
	# Library order while events arrive; then the most events first, so a
	# row with none (its loose ends still read) only ever leaves from the end.
	if events_in:
		grid_rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
			if int(a["total"]) != int(b["total"]):
				return int(a["total"]) > int(b["total"])
			return String(a["name"]).naturalnocasecmp_to(String(b["name"])) < 0)
	var titles: PackedStringArray = PackedStringArray()
	var tooltips: PackedStringArray = PackedStringArray()
	for day: int in 7:
		var date: Dictionary = Time.get_date_dict_from_unix_time(_week + day * 86400 + RelativeDate.local_offset())
		titles.append(tr("{weekday} {day}").format({"weekday": tr(WEEKDAYS_SHORT[day]), "day": int(date["day"])}))
		tooltips.append(_day_label(day))
	_grid.set_rows(grid_rows, titles, tooltips, _future_from())
	_status.text = _count(failed.size(), "1 could not be read", "%d could not be read") if not failed.is_empty() else ""
	_status.tooltip_text = "\n".join(failed)
	_status.visible = not _status.text.is_empty()

	var nothing: bool = grid_rows.is_empty()
	_empty.visible = nothing and (not needle.is_empty() or (events_in and _left_pending.is_empty()))
	_grid_scroll.visible = not _empty.visible
	if _empty.visible:
		if not needle.is_empty():
			_empty.show_no_match(func() -> void: _filter.clear_filters())
		elif _repos.is_empty():
			_empty.show_compact(&"Home", "No repositories yet", "Home", func() -> void: Actions.run_action(&"home.open"), &"Home")
		else:
			_empty.show_compact(&"Clock", "Nothing this week")
	_fill_panel()
	_fit_width()


## The loading line along the top while reads are queued or running.
func _show_loading() -> void:
	if bool(reading.call()):
		_loading.show_loading(false)
	else:
		_loading.hide_loading()


## Placeholder rows for repositories not read yet: as many as the grid shows.
func _placeholder_rows() -> int:
	var row: float = float(_grid.get_theme_constant(&"cell_height", &"ActivityGrid") \
			+ _grid.get_theme_constant(&"gap", &"ActivityGrid"))
	return maxi(3, floori(_grid_scroll.size.y / row))


# --- Panel --------------------------------------------------------------------

## Fills the panel with what the grid has picked: the week's summary and
## everything left behind, a repository's day, its week, a day across the
## repositories or a repository's loose ends.
func _fill_panel() -> void:
	for child: Node in _panel_content.get_children():
		_panel_content.remove_child(child)
		child.queue_free()
	_rows.clear()
	_copy_lines.clear()
	var pick: Dictionary = _grid.pick()
	var repo: String = String(pick["repo"])
	var day: int = int(pick["day"])
	match int(pick["kind"]):
		ActivityGrid.Pick.CELL:
			var events: Array[Dictionary] = _events_of(repo, day)
			_set_panel_head("%s · %s" % [_name(repo), _day_label(day)], _counts(events))
			_add_events(day, repo, events)
		ActivityGrid.Pick.REPO:
			var all: Array[Dictionary] = _events_of(repo, -1)
			_set_panel_head(_name(repo), _counts(all))
			for d: int in range(6, -1, -1):
				var events: Array[Dictionary] = _events_of(repo, d)
				if not events.is_empty():
					_add_heading(_day_label(d))
					_add_events(d, repo, events)
			_add_left_section(repo)
		ActivityGrid.Pick.DAY:
			var total: Array[Dictionary] = []
			for path: String in _ordered_repos():
				total.append_array(_events_of(path, day))
			_set_panel_head(_day_label(day), _counts(total))
			var first: bool = true
			for path: String in _ordered_repos():
				var events: Array[Dictionary] = _events_of(path, day)
				if not events.is_empty():
					_add_repo_heading(path, first, true)
					first = false
					_add_events(day, path, events)
		ActivityGrid.Pick.LEFT:
			_set_panel_head("%s · %s" % [_name(repo), tr("Left behind")], [])
			_add_left_rows(repo)
		_:
			var all: Array[Dictionary] = []
			var branches: int = 0
			var active: int = 0
			for path: String in _model:
				var events: Array[Dictionary] = _events_of(path, -1)
				all.append_array(events)
				if not events.is_empty():
					active += 1
				for event: Dictionary in events:
					if String(event["kind"]) == "branch_created":
						branches += 1
			var commits: int = all.filter(func(e: Dictionary) -> bool:
				return String(e["kind"]) in ["commit", "merge"]).size()
			var summary: Array[Array] = []
			if active > 0:
				summary = [[&"GitCommit", _count(commits, "1 commit", "%d commits")],
					[&"GitBranch", _count(branches, "1 branch", "%d branches")],
					[&"Folder", _count(active, "1 repository", "%d repositories")]]
			var note: String = ""
			if active == 0:
				note = tr("Reading…") if _events_pending else tr("No activity")
			_set_panel_head(tr("This week") if _week == _current_week() else _week_label(), summary, note)
			_add_left_section("")
	_panel.visible = not _empty.visible or _grid.pick()["kind"] != ActivityGrid.Pick.NONE


## The panel's title and its counts, one chip each (`chips`: [icon, text]
## pairs); `note` ("No activity", "Reading…") dim after them.
func _set_panel_head(title: String, chips: Array[Array], note: String = "") -> void:
	_panel_title.text = title
	for child: Node in _panel_chips.get_children():
		_panel_chips.remove_child(child)
		child.queue_free()
	var texts: PackedStringArray = PackedStringArray()
	for chip: Array in chips:
		_panel_chips.add_child(_chip(chip[0], String(chip[1])))
		texts.append(String(chip[1]))
	if not note.is_empty():
		_panel_chips.add_child(_label(note, &"DimLabel"))
		texts.append(note)
	_summary_text = " · ".join(texts)
	_panel_chips.visible = not texts.is_empty()
	_copy_lines.append(title)
	if not _summary_text.is_empty():
		_copy_lines.append(_summary_text)


func _chip(icon_name: StringName, text: String) -> PanelContainer:
	var chip: PanelContainer = PanelContainer.new()
	chip.theme_type_variation = &"ActivityChip"
	chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"ActivityChipLine"
	var picture: TextureRect = _icon(icon_name)
	var side: float = float(get_theme_constant(&"chip_icon", THEME_TYPE))
	picture.custom_minimum_size = Vector2(side, side)
	line.add_child(picture)
	line.add_child(_label(text, &"ActivityChipLabel"))
	chip.add_child(line)
	return chip


func _add_heading(text: String) -> void:
	var label: Label = _label(text, &"HomeSection")
	label.vertical_alignment = VERTICAL_ALIGNMENT_BOTTOM
	label.custom_minimum_size.y = float(get_theme_constant(&"heading_height", THEME_TYPE))
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_panel_content.add_child(label)
	_copy_lines.append("")
	_copy_lines.append(text)


## A repository's heading where several mix, a line above all but the
## `first`; `copy` puts it in the copied text too.
func _add_repo_heading(repo: String, first: bool, copy: bool) -> void:
	if not first:
		var line: HSeparator = HSeparator.new()
		line.theme_type_variation = &"ActivityRepoDivider"
		_panel_content.add_child(line)
	var label: Label = _label(_name(repo), &"ActivityRepo")
	label.vertical_alignment = VERTICAL_ALIGNMENT_BOTTOM
	label.custom_minimum_size.y = float(get_theme_constant(&"branch_heading_height", THEME_TYPE))
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	label.tooltip_text = repo.replace("\\", "/")
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	_panel_content.add_child(label)
	if copy:
		_copy_lines.append("")
		_copy_lines.append(_name(repo))


## A branch's subheading: its icon and name, middle-trimmed when long.
func _add_branch_heading(branch: String) -> void:
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"ActivityBranchHeading"
	line.custom_minimum_size.y = float(get_theme_constant(&"branch_heading_height", THEME_TYPE))
	var picture: TextureRect = _icon(&"GitBranch")
	var side: float = float(get_theme_constant(&"branch_icon", THEME_TYPE))
	picture.custom_minimum_size = Vector2(side, side)
	picture.modulate = get_theme_color(&"font_color", &"ActivityBranchName")
	picture.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	line.add_child(picture)
	var name_label: Label = _label(branch if not branch.is_empty() else tr("No branch"), &"ActivityBranchName")
	name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	name_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	name_label.clip_text = true
	line.add_child(name_label)
	line.tooltip_text = branch
	line.mouse_filter = Control.MOUSE_FILTER_PASS
	_panel_content.add_child(line)
	# Long names keep their start and end: "feature/activity-de…long-names".
	name_label.resized.connect(func() -> void: name_label.text = _middle_trim(branch, name_label))


## `text` cut in the middle with "…" to fit `label`'s width.
func _middle_trim(text: String, label: Label) -> String:
	var font: Font = label.get_theme_font(&"font")
	var size_px: int = label.get_theme_font_size(&"font_size")
	var width: float = label.size.x
	if text.is_empty() or width <= 0.0 or font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, size_px).x <= width:
		return text
	var keep: int = text.length()
	while keep > 2:
		keep -= 1
		var head: int = ceili(keep / 2.0)
		var shown: String = text.left(head) + "…" + text.right(keep - head)
		if font.get_string_size(shown, HORIZONTAL_ALIGNMENT_LEFT, -1, size_px).x <= width:
			return shown
	return "…"


## The left-behind rows of `repo` ("" every repository's, each under its
## heading) under a "Left behind" heading; "Reading…" while they are read.
func _add_left_section(repo: String) -> void:
	var pending: bool = _left_pending.has(repo) if not repo.is_empty() else not _left_pending.is_empty()
	var count: int = 0
	for path: String in _model:
		if repo.is_empty() or path == repo:
			count += (_model[path]["left"] as Array).size()
	if count == 0 and not pending:
		return
	_add_heading("%s (%d)" % [tr("Left behind"), count] if count > 0 else tr("Left behind"))
	if repo.is_empty():
		var first: bool = true
		for path: String in _left_order():
			_add_repo_heading(path, first, false)
			first = false
			_add_left_rows(path, true)
	else:
		_add_left_rows(repo)
	if pending:
		_panel_content.add_child(_label(tr("Reading…"), &"DimLabel"))


## The repositories with loose ends, the one touched last first.
func _left_order() -> PackedStringArray:
	var latest: Dictionary[String, int] = {}
	for path: String in _model:
		for item: Dictionary in _model[path]["left"]:
			latest[path] = maxi(int(latest.get(path, -1)), int(item["since"]))
	var paths: Array[String] = []
	for path: String in latest:
		paths.append(path)
	paths.sort_custom(func(a: String, b: String) -> bool:
		return latest[a] > latest[b] or (latest[a] == latest[b] and _name(a).naturalnocasecmp_to(_name(b)) < 0))
	return PackedStringArray(paths)


## `repo`'s loose ends, the newest first; `with_repo` names the repository
## in the copied lines.
func _add_left_rows(repo: String, with_repo: bool = false) -> void:
	if not _model.has(repo):
		return
	var items: Array[Dictionary] = []
	for item: Dictionary in _model[repo]["left"]:
		items.append(item)
	items.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return int(a["since"]) > int(b["since"]))
	for item: Dictionary in items:
		_add_left_row(repo, item, with_repo)


## `repo`'s events of `day` (-1 the whole week), newest first.
func _events_of(repo: String, day: int) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	if not _model.has(repo):
		return out
	for event: Dictionary in _model[repo]["events"]:
		if day < 0 or int(event["day"]) == day:
			out.append(event)
	return out


## The repositories with events, as the grid orders them.
func _ordered_repos() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Dictionary in _grid.rows():
		if not bool(row.get("pending", false)):
			out.append(String(row["repo"]))
	return out


## Puts what the panel shows on the clipboard as plain text: its title and
## summary, each heading, then `- <text> (<branch>)` lines.
func copy_panel() -> String:
	var text: String = "\n".join(_copy_lines)
	clipboard.call(text)
	copied.emit()
	return text


## Puts text on the clipboard; tests replace it to record what was copied.
static var clipboard: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)
## What has arrived of a repository (`Core.activity`) and whether reads are
## still running (`Core.activity_busy`); the visual script replaces them to
## show a read in progress.
static var read_of: Callable = func(path: String) -> Dictionary: return Core.activity(path)
static var reading: Callable = func() -> bool: return Core.activity_busy()


func _add_left_row(repo: String, item: Dictionary, with_repo: bool) -> void:
	var kind: String = String(item["kind"])
	var count: int = int(item["count"])
	var branch: String = String(item["branch"])
	var worktree: String = String(item["worktree"]).replace("\\", "/")
	var text: String = ""
	var verb: String = ""
	var object: String = branch
	var amount: String = ""
	match kind:
		"uncommitted":
			text = _count(count, "1 file changed", "%d files changed")
			verb = tr("Uncommitted")
			amount = _count(count, "1 file", "%d files")
			if object.is_empty():
				object = worktree.get_file()
		"unpushed":
			text = _count(count, "1 commit to push", "%d commits to push")
			verb = tr("To push")
			amount = _count(count, "1 commit", "%d commits")
		"never_pushed":
			text = _count(count, "1 commit never pushed", "%d commits never pushed")
			verb = tr("Never pushed")
			amount = _count(count, "1 commit", "%d commits")
		"shelf":
			text = String(item["name"])
			verb = tr("Shelved")
			object = text
	var since: int = int(item["since"])
	var age: String = RepoOps.ago(int(Time.get_unix_time_from_system()) - since) if since >= 0 else ""
	var target: Dictionary = {
		"repo": repo,
		"worktree": String(item["worktree"]),
		"kind": "shelf" if kind == "shelf" else ("changes" if kind == "uncommitted" else "commit"),
		"oid": String(item["oid"]),
		"branch": branch,
	}
	var facts: PackedStringArray = PackedStringArray([verb])
	if not amount.is_empty():
		facts.append(amount)
	if kind == "shelf" and not branch.is_empty():
		facts.append(branch)
	facts.append(_name(repo))
	var tooltip: PackedStringArray = PackedStringArray([object, " · ".join(facts)])
	if not worktree.is_empty():
		tooltip.append(worktree)
	_add_row({"section": "left", "repo": repo, "kind": kind, "text": text, "branch": branch},
			LEFT_ICONS.get(kind, &""), object, false, amount, age, "\n".join(tooltip), target)
	_copy_lines.append("- %s%s%s" % ["%s: " % _name(repo) if with_repo else "", text,
			"" if branch.is_empty() else " (%s)" % branch])


## `events` of one repository and day, grouped by branch (the branch with the
## latest event first) under its subheading, at most PANEL_ROWS.
func _add_events(day: int, repo: String, events: Array[Dictionary]) -> void:
	var latest: Dictionary[String, int] = {}
	for event: Dictionary in events:
		var branch: String = String(event["branch"])
		latest[branch] = maxi(int(latest.get(branch, 0)), int(event["time"]))
	var sorted: Array[Dictionary] = events.duplicate()
	sorted.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var ba: String = String(a["branch"])
		var bb: String = String(b["branch"])
		if ba != bb:
			return latest[ba] > latest[bb] or (latest[ba] == latest[bb] and ba < bb)
		return int(a["time"]) > int(b["time"]))
	var heading: String = ""
	for i: int in sorted.size():
		if i == PANEL_ROWS:
			_panel_content.add_child(_label(tr("%d more") % (sorted.size() - i), &"DimLabel"))
			break
		var event: Dictionary = sorted[i]
		var branch: String = String(event["branch"])
		if i == 0 or branch != heading:
			heading = branch
			_add_branch_heading(branch)
		var kind: String = String(event["kind"])
		var text: String = _event_text(event)
		var time: String = Time.get_time_string_from_unix_time(int(event["time"]) + RelativeDate.local_offset()).left(5)
		var target: Dictionary = {"repo": repo, "worktree": "", "kind": "shelf" if kind == "shelf" else "commit",
			"oid": String(event["oid"]), "branch": branch}
		var plain: bool = kind in ["commit", "merge", "shelf"]
		var object: String = String(event["text"]) if plain else _event_line(event)
		var facts: PackedStringArray = PackedStringArray([_event_verb(kind)])
		if not branch.is_empty():
			facts.append(branch)
		facts.append(_name(repo))
		var tooltip: String = "%s\n%s\n%s · %s" % [object, " · ".join(facts), ShortHash.of(String(event["oid"])), time]
		_add_row({"section": day, "repo": repo, "kind": kind, "text": text, "branch": branch},
				EVENT_ICONS.get(kind, &""), object, not plain, "", time, tooltip, target)
		_copy_lines.append("- %s%s" % [text, "" if branch.is_empty() else " (%s)" % branch])


## What an event did, for its tooltip.
func _event_verb(kind: String) -> String:
	match kind:
		"merge":
			return tr("Merged")
		"branch_created":
			return tr("Created branch")
		"rebase":
			return tr("Rebased")
		"fast_forward":
			return tr("Fast-forwarded")
		"shelf":
			return tr("Shelved")
	return tr("Committed")


## A branch move as its row says it under the branch's heading: "Created
## from origin/main", "Rebased onto 511c10f", "Fast-forwarded to feat".
func _event_line(event: Dictionary) -> String:
	var text: String = String(event["text"])
	match String(event["kind"]):
		"branch_created":
			return tr("Created (branch)") if text.is_empty() else tr("Created from %s") % text
		"rebase":
			return tr("Rebased onto %s") % ShortHash.of(text)
		"fast_forward":
			return tr("Fast-forwarded to %s") % text
	return text


## An event as one line of text, for Copy.
func _event_text(event: Dictionary) -> String:
	var text: String = String(event["text"])
	match String(event["kind"]):
		"branch_created":
			return tr("Branch created") if text.is_empty() else tr("Branch created from %s") % text
		"rebase":
			return tr("Rebased onto %s") % ShortHash.of(text)
		"fast_forward":
			return tr("Fast-forwarded to %s") % text
		"shelf":
			return tr("Shelved: %s") % text
	return text


## A panel row: icon, `object` (muted when `muted`) trimmed with an ellipsis
## when narrow, `suffix` muted after it, then `trailing` (an age or a time)
## at the right, always shown. `tooltip`'s lines become a card. A click asks
## to open `target`.
func _add_row(record: Dictionary, icon_name: StringName, object: String, muted: bool, suffix: String,
		trailing: String, tooltip: String, target: Dictionary) -> void:
	var button: Button = Button.new()
	button.theme_type_variation = &"HomeRow"
	button.tooltip_text = tooltip
	button.pressed.connect(func() -> void: open_requested.emit(target))
	var box: MarginContainer = MarginContainer.new()
	box.theme_type_variation = &"HomeRowBox"
	box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var line: HBoxContainer = HBoxContainer.new()
	line.theme_type_variation = &"ActivityRowLine"
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_child(_icon(icon_name))
	var object_label: Label = _label(object, &"DimLabel" if muted else &"Label")
	object_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	object_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(object_label)
	if not suffix.is_empty():
		line.add_child(_label(suffix, &"DimLabel"))
	line.add_child(_label(trailing, &"DimLabel"))
	box.add_child(line)
	button.add_child(box)
	box.minimum_size_changed.connect(func() -> void:
		button.custom_minimum_size.y = box.get_combined_minimum_size().y)
	button.custom_minimum_size.y = box.get_combined_minimum_size().y
	_panel_content.add_child(button)
	record["button"] = button
	_rows.append(record)


# --- Helpers ------------------------------------------------------------------

func _matches(needle: String, item: Dictionary) -> bool:
	if needle.is_empty():
		return true
	for value: String in [String(item.get("branch", "")), String(item.get("text", "")), String(item.get("name", ""))]:
		if value.to_lower().contains(needle):
			return true
	return false


## A list of events' counts: [icon, "3 commits"] pairs, commits first (none
## when empty).
func _counts(events: Array) -> Array[Array]:
	var counts: Dictionary[String, int] = {}
	for event: Dictionary in events:
		var kind: String = String(event["kind"])
		if kind == "merge":
			kind = "commit"
		counts[kind] = int(counts.get(kind, 0)) + 1
	var out: Array[Array] = []
	for entry: Array in [["commit", "1 commit", "%d commits"], ["branch_created", "1 branch created", "%d branches created"],
			["rebase", "1 rebase", "%d rebases"], ["fast_forward", "1 fast-forward", "%d fast-forwards"],
			["shelf", "1 shelf", "%d shelves"]]:
		var n: int = int(counts.get(String(entry[0]), 0))
		if n > 0:
			out.append([EVENT_ICONS[String(entry[0])], _count(n, String(entry[1]), String(entry[2]))])
	return out


## "3 commits, 1 rebase" for a list of events ("No activity" when empty).
func _counts_text(events: Array) -> String:
	var parts: PackedStringArray = PackedStringArray()
	for pair: Array in _counts(events):
		parts.append(String(pair[1]))
	return ", ".join(parts) if not parts.is_empty() else tr("No activity")


func _count(n: int, one: String, many: String) -> String:
	return tr(one) if n == 1 else tr(many) % n


func _name(path: String) -> String:
	return _names.get(path, path.replace("\\", "/").get_file())


func _current_week() -> int:
	return Core.activity_week_start(int(Time.get_unix_time_from_system()), RelativeDate.local_offset())


## The first day of the shown week still to come (7: none).
func _future_from() -> int:
	if _week < _current_week():
		return 7
	var now: int = int(Time.get_unix_time_from_system())
	return clampi(floori(float(now - _week) / 86400.0) + 1, 0, 7)


## "Nov 23 – 29, 2026", "Nov 30 – Dec 6, 2026".
func _week_label() -> String:
	var offset: int = RelativeDate.local_offset()
	var first: Dictionary = Time.get_date_dict_from_unix_time(_week + offset)
	var last: Dictionary = Time.get_date_dict_from_unix_time(_week + 6 * 86400 + offset)
	var start: String = _month_day(first)
	var end: String = str(int(last["day"])) if int(last["month"]) == int(first["month"]) else _month_day(last)
	return tr("{start} – {end}, {year}").format({"start": start, "end": end, "year": int(last["year"])})


## "Monday, Nov 23".
func _day_label(day: int) -> String:
	var date: Dictionary = Time.get_date_dict_from_unix_time(_week + day * 86400 + RelativeDate.local_offset())
	return tr("{weekday}, {date}").format({"weekday": tr(WEEKDAYS[day]), "date": _month_day(date)})


func _month_day(date: Dictionary) -> String:
	var month: String = tr(RelativeDate.MONTHS[int(date["month"]) - 1])
	return tr("{month} {day}").format({"month": month, "day": int(date["day"])})


func _label(text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	return label


func _icon(icon_name: StringName) -> TextureRect:
	var picture: TextureRect = TextureRect.new()
	var side: float = float(get_theme_constant(&"icon_size", &"Home"))
	picture.custom_minimum_size = Vector2(side, side)
	picture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	picture.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	picture.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if icon_name != &"":
		picture.texture = AppTheme.icon(icon_name)
	return picture


## A readable width in wide windows; the panel takes what the grid leaves
## (at least `panel_width`) and goes below the grid when the two do not fit
## side by side.
func _fit_width() -> void:
	var widest: float = float(get_theme_constant(&"max_width", THEME_TYPE))
	var side: int = maxi(get_theme_constant(&"margin", &"Home"), int((size.x - widest) / 2.0))
	_body.add_theme_constant_override(&"margin_left", side)
	_body.add_theme_constant_override(&"margin_right", side)
	# Long repository names widen the grid: the panel goes below it as soon as
	# the two would not fit side by side.
	var side_by_side: float = _grid.get_combined_minimum_size().x + float(_split.get_theme_constant(&"separation")) \
			+ float(get_theme_constant(&"panel_width", THEME_TYPE))
	var stacked: bool = size.x < float(get_theme_constant(&"stack_width", THEME_TYPE)) \
			or size.x - 2.0 * float(side) < side_by_side
	_split.vertical = stacked
	# Side by side the grid keeps its width and the panel takes the rest;
	# stacked the grid keeps its height and the panel takes the rest.
	_overview.size_flags_horizontal = Control.SIZE_EXPAND_FILL if stacked else Control.SIZE_FILL
	_overview.size_flags_vertical = Control.SIZE_FILL if stacked and _panel.visible else Control.SIZE_EXPAND_FILL
	_overview.custom_minimum_size.x = 0.0 if stacked else _grid.get_combined_minimum_size().x
	_grid_scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED if stacked else ScrollContainer.SCROLL_MODE_AUTO
	_panel.custom_minimum_size.x = 0.0 if stacked else float(get_theme_constant(&"panel_width", THEME_TYPE))


func refresh_texts() -> void:
	_filter.placeholder = tr("Filter activity")
	_this_week.text = tr("This week")
	_previous.tooltip_text = tr("Previous week")
	_next.tooltip_text = tr("Next week")
	_copy.tooltip_text = tr("Copy")
	_refresh.tooltip_text = tr("Refresh")
