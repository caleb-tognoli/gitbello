class_name ActivityPage
extends PanelContainer
## The Activity tab (docs/ACTIVITY.md): a week of your work across every
## library repository at a glance, a grid of repositories by day
## (`ActivityGrid`), and the detail of what is picked in a panel beside it
## (below it in a narrow window). The core reads each repository in the
## background (`Core.load_activity`); the grid fills in as reads arrive.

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
## The repositories asked for, in library order, and their names.
var _repos: PackedStringArray = PackedStringArray()
var _names: Dictionary[String, String] = {}
var _loaded_at: int = -STALE_MSEC
var _rebuild_queued: bool = false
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
var _overview: VBoxContainer = VBoxContainer.new()
var _grid_scroll: ScrollContainer = ScrollContainer.new()
var _grid: ActivityGrid = ActivityGrid.new()
var _idle: Label = Label.new()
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
	_split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_overview.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_overview.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_grid_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_grid_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_AUTO
	var grid_box: VBoxContainer = VBoxContainer.new()
	grid_box.theme_type_variation = &"HomeColumn"
	grid_box.add_child(_grid)
	_grid.picked.connect(_fill_panel)
	_idle.theme_type_variation = &"DimLabel"
	grid_box.add_child(_idle)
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
	column.add_child(_split)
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


## Reads the shown week of every library repository again.
func refresh() -> void:
	_loaded_at = Time.get_ticks_msec()
	_names.clear()
	for row: Dictionary in Core.library_rows():
		_names[String(row["path"])] = String(row["name"])
	_repos = Core.load_activity(_week, int(Time.get_unix_time_from_system()))
	rebuild()


## Shows the week from `start` (not past this week); the pick goes back to
## the summary.
func show_week(start: int) -> void:
	_week = mini(start, _current_week())
	_grid.set_pick(ActivityGrid.Pick.NONE)
	refresh()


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


func idle_text() -> String:
	return _idle.text if _idle.visible else ""


## How many repositories have been read of those asked for.
func read_count() -> int:
	var read: int = 0
	for path: String in _repos:
		if not Core.activity(path).is_empty():
			read += 1
	return read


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
## the pick (kept when its repository or day is still there).
func rebuild() -> void:
	_rebuild_queued = false
	_title.text = _week_label()
	_next.disabled = _week >= _current_week()
	_this_week.disabled = _week >= _current_week()
	var needle: String = _filter.text().strip_edges().to_lower()
	var read_count_now: int = 0
	var missing: int = 0
	var failed: PackedStringArray = PackedStringArray()
	var idle: int = 0
	_model.clear()
	var grid_rows: Array[Dictionary] = []
	for path: String in _repos:
		var read: Dictionary = Core.activity(path)
		if read.is_empty():
			continue
		read_count_now += 1
		if bool(read.get("missing", false)):
			missing += 1
			continue
		if not (read.get("error", {}) as Dictionary).is_empty():
			failed.append(_name(path))
		var whole: bool = not needle.is_empty() and _name(path).to_lower().contains(needle)
		var events: Array[Dictionary] = []
		for event: Dictionary in read.get("events", []):
			if whole or _matches(needle, event):
				events.append(event)
		var left: Array[Dictionary] = []
		for item: Dictionary in read.get("left", []):
			if whole or _matches(needle, item):
				left.append(item)
		if events.is_empty() and left.is_empty():
			if needle.is_empty():
				idle += 1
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
		grid_rows.append({"repo": path, "name": _name(path), "days": days, "total": events.size(),
				"left": left.size(), "tooltips": tips})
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
	_status.text = _status_line(read_count_now, missing, failed)
	_status.tooltip_text = "\n".join(failed)
	_status.visible = not _status.text.is_empty()
	_idle.text = _count(idle, "1 idle repository", "%d idle repositories")
	_idle.visible = idle > 0 and not grid_rows.is_empty()

	var nothing: bool = grid_rows.is_empty()
	_empty.visible = nothing and (not needle.is_empty() or read_count_now == _repos.size())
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
			_add_events(day, repo, events, false)
		ActivityGrid.Pick.REPO:
			var all: Array[Dictionary] = _events_of(repo, -1)
			_set_panel_head(_name(repo), _counts(all))
			for d: int in range(6, -1, -1):
				var events: Array[Dictionary] = _events_of(repo, d)
				if not events.is_empty():
					_add_heading(_day_label(d))
					_add_events(d, repo, events, false)
			_add_left_section(repo)
		ActivityGrid.Pick.DAY:
			var total: Array[Dictionary] = []
			for path: String in _ordered_repos():
				total.append_array(_events_of(path, day))
			_set_panel_head(_day_label(day), _counts(total))
			for path: String in _ordered_repos():
				var events: Array[Dictionary] = _events_of(path, day)
				if not events.is_empty():
					_add_heading(_name(path))
					_add_events(day, path, events, false)
		ActivityGrid.Pick.LEFT:
			_set_panel_head("%s · %s" % [_name(repo), tr("Left behind")], [])
			_add_left_rows(repo, false)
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
			_set_panel_head(tr("This week") if _week == _current_week() else _week_label(), summary,
					active == 0)
			_add_left_section("")
	_panel.visible = not _empty.visible or _grid.pick()["kind"] != ActivityGrid.Pick.NONE


## The panel's title and its counts, one chip each (`chips`: [icon, text]
## pairs); `idle` shows "No activity" instead.
func _set_panel_head(title: String, chips: Array[Array], idle: bool = false) -> void:
	_panel_title.text = title
	for child: Node in _panel_chips.get_children():
		_panel_chips.remove_child(child)
		child.queue_free()
	var texts: PackedStringArray = PackedStringArray()
	for chip: Array in chips:
		_panel_chips.add_child(_chip(chip[0], String(chip[1])))
		texts.append(String(chip[1]))
	if idle:
		_panel_chips.add_child(_label(tr("No activity"), &"DimLabel"))
		texts.append(tr("No activity"))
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
	_panel_content.add_child(label)
	_copy_lines.append("")
	_copy_lines.append(text)


## The left-behind rows of `repo` ("" every repository's) under a heading.
func _add_left_section(repo: String) -> void:
	var count: int = 0
	for path: String in _model:
		if repo.is_empty() or path == repo:
			count += (_model[path]["left"] as Array).size()
	if count == 0:
		return
	_add_heading("%s (%d)" % [tr("Left behind"), count])
	_add_left_rows(repo, repo.is_empty())


func _add_left_rows(repo: String, with_repo: bool) -> void:
	var items: Array[Dictionary] = []
	for path: String in _model:
		if repo.is_empty() or path == repo:
			for item: Dictionary in _model[path]["left"]:
				items.append({"repo": path, "item": item})
	items.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return int(a["item"]["since"]) > int(b["item"]["since"]))
	for entry: Dictionary in items:
		_add_left_row(String(entry["repo"]), entry["item"], with_repo)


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


func _add_left_row(repo: String, item: Dictionary, with_repo: bool) -> void:
	var kind: String = String(item["kind"])
	var count: int = int(item["count"])
	var branch: String = String(item["branch"])
	var place: String = "%s · %s" % [_name(repo), branch] if with_repo else branch
	if branch.is_empty():
		place = _name(repo) if with_repo else ""
	var text: String = ""
	var verb: String = ""
	var target_name: String = place
	var amount: String = ""
	match kind:
		"uncommitted":
			text = _count(count, "1 file changed", "%d files changed")
			verb = tr("Uncommitted")
			amount = _count(count, "1 file", "%d files")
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
			target_name = text
			amount = place
	var since: int = int(item["since"])
	var age: String = RepoOps.ago(int(Time.get_unix_time_from_system()) - since) if since >= 0 else ""
	var target: Dictionary = {
		"repo": repo,
		"worktree": String(item["worktree"]),
		"kind": "shelf" if kind == "shelf" else ("changes" if kind == "uncommitted" else "commit"),
		"oid": String(item["oid"]),
		"branch": branch,
	}
	_add_row({"section": "left", "repo": repo, "kind": kind, "text": text, "branch": branch},
			LEFT_ICONS.get(kind, &""), verb, target_name, amount, "", age,
			String(item["worktree"]).replace("\\", "/"), target)
	_copy_lines.append("- %s%s%s" % ["%s: " % _name(repo) if with_repo else "", text,
			"" if branch.is_empty() else " (%s)" % branch])


## `events` of one repository and day, grouped by branch (the branch with the
## latest event first, named on its first row), at most PANEL_ROWS.
func _add_events(day: int, repo: String, events: Array[Dictionary], _with_repo: bool) -> void:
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
	for i: int in sorted.size():
		if i == PANEL_ROWS:
			_panel_content.add_child(_label(tr("%d more") % (sorted.size() - i), &"DimLabel"))
			break
		var event: Dictionary = sorted[i]
		var branch: String = String(event["branch"])
		var kind: String = String(event["kind"])
		var text: String = _event_text(event)
		var time: String = Time.get_time_string_from_unix_time(int(event["time"]) + RelativeDate.local_offset()).left(5)
		var target: Dictionary = {"repo": repo, "worktree": "", "kind": "shelf" if kind == "shelf" else "commit",
			"oid": String(event["oid"]), "branch": branch}
		var short: String = ShortHash.of(String(event["oid"]))
		var parts: Array[String] = _event_parts(event)
		_add_row({"section": day, "repo": repo, "kind": kind, "text": text, "branch": branch},
				EVENT_ICONS.get(kind, &""), parts[0], parts[1], parts[2], parts[3], time,
				"%s · %s" % [short, branch] if not branch.is_empty() else short, target)
		_copy_lines.append("- %s%s" % [text, "" if branch.is_empty() else " (%s)" % branch])


## An event as its panel row says it: [verb, object, what follows it muted,
## a branch chip].
func _event_parts(event: Dictionary) -> Array[String]:
	var text: String = String(event["text"])
	var branch: String = String(event["branch"])
	match String(event["kind"]):
		"merge":
			return [tr("Merged"), text, "", branch]
		"branch_created":
			return [tr("Created branch"), branch, "" if text.is_empty() else tr("from %s") % text, ""]
		"rebase":
			return [tr("Rebased"), branch, tr("onto %s") % ShortHash.of(text), ""]
		"fast_forward":
			return [tr("Fast-forwarded"), branch, tr("to %s") % text, ""]
		"shelf":
			return [tr("Shelved"), text, "", branch]
	return [tr("Committed"), text, "", branch]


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


## A panel row: icon, `verb` muted in a column, `object` clear, `suffix`
## muted after it, a `chip` (a branch), then `trailing` (an age or a time) at
## the right. A click asks to open `target`.
func _add_row(record: Dictionary, icon_name: StringName, verb: String, object: String, suffix: String,
		chip: String, trailing: String, tooltip: String, target: Dictionary) -> void:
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
	var verb_label: Label = _label(verb, &"DimLabel")
	verb_label.custom_minimum_size.x = float(get_theme_constant(&"verb_width", THEME_TYPE))
	line.add_child(verb_label)
	var words: HBoxContainer = HBoxContainer.new()
	words.theme_type_variation = &"ActivityRowWords"
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.mouse_filter = Control.MOUSE_FILTER_IGNORE
	words.clip_contents = true
	var object_label: Label = _label(object, &"Label")
	object_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	object_label.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	object_label.custom_minimum_size.x = 40
	words.add_child(object_label)
	if not suffix.is_empty():
		words.add_child(_label(suffix, &"DimLabel"))
	if not chip.is_empty():
		var branch_chip: PanelContainer = PanelContainer.new()
		branch_chip.theme_type_variation = &"ActivityBranchChip"
		branch_chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
		branch_chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		branch_chip.add_child(_label(chip, &"ActivityBranchLabel"))
		words.add_child(branch_chip)
	line.add_child(words)
	line.add_child(_label(trailing, &"DimLabel"))
	box.add_child(line)
	button.add_child(box)
	box.minimum_size_changed.connect(func() -> void:
		button.custom_minimum_size.y = box.get_combined_minimum_size().y)
	button.custom_minimum_size.y = box.get_combined_minimum_size().y
	# The object takes what the row leaves it and trims past that.
	button.resized.connect(func() -> void: _fit_object(button, box, object_label))
	_panel_content.add_child(button)
	record["button"] = button
	_rows.append(record)


## Gives a row's object the width the rest of the row leaves, up to its
## text's, so it trims instead of pushing the row wider than the panel.
func _fit_object(button: Button, box: MarginContainer, object_label: Label) -> void:
	var rest: float = box.get_combined_minimum_size().x - object_label.get_combined_minimum_size().x
	var natural: float = object_label.get_theme_font(&"font").get_string_size(object_label.text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, object_label.get_theme_font_size(&"font_size")).x
	object_label.custom_minimum_size.x = clampf(button.size.x - rest, 40.0, maxf(40.0, natural))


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


func _status_line(read: int, missing: int, failed: PackedStringArray) -> String:
	var parts: PackedStringArray = PackedStringArray()
	if read < _repos.size():
		parts.append(tr("Reading %d of %d repositories…") % [read + 1, _repos.size()])
	if missing > 0:
		parts.append(_count(missing, "1 folder missing", "%d folders missing"))
	if not failed.is_empty():
		parts.append(_count(failed.size(), "1 could not be read", "%d could not be read"))
	return " · ".join(parts)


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


## A readable width in wide windows; the panel goes below the grid when the
## two do not fit side by side.
func _fit_width() -> void:
	var widest: float = float(get_theme_constant(&"max_width", THEME_TYPE))
	var side: int = maxi(get_theme_constant(&"margin", &"Home"), int((size.x - widest) / 2.0))
	_body.add_theme_constant_override(&"margin_left", side)
	_body.add_theme_constant_override(&"margin_right", side)
	var stacked: bool = size.x < float(get_theme_constant(&"stack_width", THEME_TYPE))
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
