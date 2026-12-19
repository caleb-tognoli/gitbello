class_name FileView
extends VBoxContainer
## One file over time: the commits that changed it, under every
## name it had, and who last changed each line. A bar on top names the
## file, then where its history is read from (a chip: the current branch,
## muted, or "as of" a revision, which a click on it picks), how far the
## blame is and, at its end, one options button (the rows and the blame's
## options). Below, like History: the
## versions on the left (the uncommitted changes first, while there are
## any) under a field that filters them by message, author or hash, and,
## on the right, the blame of the
## selected version: the file as that version has it (the working copy on
## the uncommitted changes) in a `BlameView`. Two selected versions open in
## Compare; a version can be restored into the working copy (with Undo),
## opened, or shown in History. The view is named for the file, not for its
## history. The selected version's commit shows over the file until a
## click on a line's gutter focuses that line's commit: its details show
## instead, its lines are tinted and its row in the versions is marked. **Blame before this commit** moves the selection to the version
## the line came from; **Show changes** opens the line's commit in History
## with the file selected.


## The user closed the view.
signal closed()
## A ref chip of the details was clicked: show the menu of `label`
## (`RefChip.ref_target`) at `at_position` (screen), over the popup `over`
## (or null).
signal label_menu_requested(label: Dictionary, at_position: Vector2, over: Window)
## Compare `left` with `right` (commits, the older first), filtered to `path`.
signal compare_requested(left: String, right: String, path: String)
## Show commit `oid` in History; `in_head` when the current branch has it.
## `file` is the file its details select ("" for the first).
signal history_requested(oid: String, in_head: bool, file: String)

## Every file view, so a blame option changed in one reaches all
## (`refresh_blame_options`).
const GROUP: StringName = &"file_views"
const COMMIT_HEADER: PackedScene = preload("res://app/history/commit_header.tscn")
const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
## `RepoSession.open_version`'s id for the selected version (no diff is
## loaded: File history shows the blame).
const SLOT: String = "file"
## A version's context menu.
const VERSION_MENU_ACTIONS: Array[StringName] = [&"file_history.compare_versions", &"",
	&"file_history.open_version", &"file_history.show_in_history", &"file_history.copy_hash", &"",
	&"blame.toggle_skip", &"", &"file_history.restore"]
## The blame's slot for the minimap and the next and previous change.
const BLAME_SLOT: String = "blame"
## A blamed line's context menu.
const BLAME_MENU_ACTIONS: Array[StringName] = [&"blame.before", &"blame.show_changes", &"line_history.open",
	&"blame.toggle_skip", &"",
	&"file_history.show_in_history", &"file_history.copy_hash", &"", &"diff.copy", &"diff.select_all", &"",
	&"file_history.open_version"]
## A Line history row's menu.
const LINE_MENU_ACTIONS: Array[StringName] = [&"line_history.show_changes", &"line_history.show_in_history",
	&"line_history.copy_hash"]
## The blame options' chips: id, icon, label and action.
const BLAME_OPTIONS: Array[Dictionary] = [
	{"id": "ignore_whitespace", "icon": "TextFile", "label": "Ignore whitespace",
		"action": "blame.toggle_ignore_whitespace"},
]
## The Follow lines choice of the blame's options: `Core.blame_follow` ids.
const FOLLOW_CHOICES: Array[Dictionary] = [
	{"id": "off", "label": "Off", "tooltip": "Don't follow moved lines", "action": "blame.follow_off"},
	{"id": "file", "label": "In file", "tooltip": "Follow lines moved within the file", "action": "blame.follow_file"},
	{"id": "files", "label": "Across files", "tooltip": "Follow lines moved or copied from other files",
		"action": "blame.follow_files"},
]
## The action of each Follow lines choice.
const FOLLOW_ACTIONS: Dictionary[String, StringName] = {
	"off": &"blame.follow_off", "file": &"blame.follow_file", "files": &"blame.follow_files",
}
## Characters of the start's name on its chip (the tooltip has all of it).
const MAX_START_CHARS: int = 40

var session: RepoSession = null:
	set = set_session
## Shows Restore's progress and its Undo; set by the worktree view.
var feedback: Feedback = null
## Copies hashes; set by the worktree view.
var ops: RepoOps = null
## Formats unix times (the history's format), for the details' date.
var date_format: Callable = Callable():
	set(value):
		date_format = value
		_details_header.date_format = value

## `RepoSession.blame_info()` as last shown.
var _blame_info: Dictionary = {}
## The blame whose rows show (its version and path) and how many they are.
var _blame_key: String = ""
var _blame_lines: int = 0
## The line to put the caret on once the blame has its text; -1 for none.
var _pending_line: int = -1
## The version to select once the versions list it (Blame before).
var _pending_version: String = ""
## A history brought back at launch (`restore_state`) until it reads: as
## saved, so it saves the same until then.
var _restoring: bool = false
## The blame's caret line a restart brings back (0-based), put there once
## the restored version is selected; -1 for none.
var _restore_line: int = -1
var _restored: Dictionary = {}
## The line Blame before was asked on, kept until its version is found (the
## blame still showing must not use it up); -1 for none.
var _before_line: int = -1
## What blame said of the line whose commit was focused (`blame_line`).
var _focus_line: Dictionary = {}
## The bar's note in place of the blame's counts ("" for none).
var _blame_note: String = ""
## The history shown (`{path, start, start_name}`), or empty.
var _request: Dictionary = {}
var _info: Dictionary = {}
## The version shown: a commit's oid, `working`, or "".
var _selected: String = ""
## The filter's text changed: bring the cursor into view when its rows come.
var _filter_pending: bool = false

var _bar: PanelContainer = PanelContainer.new()
var _icon: TextureRect = TextureRect.new()
var _path: PathLabel = PathLabel.new()
## Where the history is read from; a click picks another start (`_picker`).
var _start: Button = Button.new()
var _picker: ComparePicker = ComparePicker.new()
## The bar's row, and the room after the chip while the path fits
## (`_fit_path`).
var _bar_row: HBoxContainer = null
var _bar_spacer: Control = Control.new()
var _fit_queued: bool = false
## The versions | the details (the shared left-pane width).
var _split: HSplitContainer = HSplitContainer.new()
var _left: VBoxContainer = VBoxContainer.new()
var _filter: FilterField = FILTER_FIELD.instantiate() as FilterField
var _list: FileHistoryList = FileHistoryList.new()
var _loading: LoadingIndicator = LoadingIndicator.new()
var _message: Label = Label.new()
## Instead of versions: no commit changed the file, or the filter hides them.
var _empty: EmptyState = EmptyState.create_compact()
## The focused (or selected) commit over the blame.
var _details: VSplitContainer = VSplitContainer.new()
var _details_header: CommitHeader = COMMIT_HEADER.instantiate() as CommitHeader
var _version_menu: ActionMenu = ActionMenu.new()
## The blame; its counts and options sit at the bar's end.
var _blame_box: VBoxContainer = VBoxContainer.new()
var _blame_status: Label = Label.new()
## The bar's options button: the rows, then the blame's options (counted).
var _options: Button = Button.new()
var _popover: OptionsPopover = OptionsPopover.new()
var _badge: CountBadge = CountBadge.new()
## The options' Skipped commits row: how many, and Clear.
var _skipped_text: Label = Label.new()
var _skipped_clear: Button = Button.new()
## The commits blame skips, kept while a blame runs again (its list is
## read before its lines).
var _skipped: PackedStringArray = PackedStringArray()
var _skipped_listed: int = 0
var _skips_own: bool = false
var _blame_area: Control = Control.new()
var _blame_view: BlameView = BlameView.new()
var _blame_loading: LoadingIndicator = LoadingIndicator.new()
var _blame_message: Label = Label.new()
## Instead of the blame: no version selected, or an empty file.
var _blame_empty: EmptyState = EmptyState.create_compact()
var _blame_menu: ActionMenu = ActionMenu.new()
## Shown with no history open (File history pinned, or opened from the ⋯
## popover): Choose file… picks one in the palette.
var _blank: EmptyState = EmptyState.create_compact()
var _line_popover: LineHistoryPopover = LineHistoryPopover.new()
## The Line history row whose menu is open (a `line_history_info` row).
var _line_row: Dictionary = {}
## Line history asked for before the blame showed its lines: `{path,
## source, from, to}`; the popover opens under them once it does.
var _pending_lines: Dictionary = {}


func _ready() -> void:
	theme_type_variation = &"PaneColumn"
	_build_bar()
	_split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_child(_split)
	_left.theme_type_variation = &"PaneColumn"
	_split.add_child(_left)
	_build_filter()
	_list.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_left.add_child(_list)
	_list.version_changed.connect(_on_version_changed)
	_list.context_menu_requested.connect(_show_version_menu)
	_list.gui_input.connect(_on_list_key)
	_list.add_child(_loading)
	_message.theme_type_variation = &"DimLabel"
	_message.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_message.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_message.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_message.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_message.hide()
	_list.add_child(_message)
	_list.add_child(_empty)
	_details.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_details.dragger_visibility = SplitContainer.DRAGGER_HIDDEN_COLLAPSED
	_split.add_child(_details)
	_details_header.copy_action = &"file_history.copy_hash"
	_details_header.links_parents = false
	_details_header.hide()
	_details.add_child(_details_header)
	_details_header.body_shown.connect(func(_shown: bool) -> void: _update_details_split())
	_details_header.label_menu_requested.connect(label_menu_requested.emit)
	_build_blame()
	for menu: ActionMenu in [_version_menu, _blame_menu]:
		add_child(menu)
	add_child(_line_popover)
	_line_popover.chosen.connect(_on_line_chosen)
	_line_popover.menu_requested.connect(func(row: Dictionary, at: Vector2) -> void:
		_line_row = row
		_line_popover.menu().open(LINE_MENU_ACTIONS, at))
	# What a row's menu runs leaves the popover.
	_line_popover.menu().chosen.connect(func(_id: StringName) -> void: _line_popover.hide.call_deferred())
	_line_popover.popup_hide.connect(func() -> void:
		_pending_lines = {}
		if session != null:
			session.close_line_history())
	# Compact rows follow History's setting.
	add_to_group(HistoryView.GROUP)
	add_to_group(GROUP)
	# The blame's minimap follows the diffs' setting.
	add_to_group(DiffPanel.GROUP)
	set_compact(Core.history_compact())
	set_minimap_enabled(Core.diff_minimap())
	_update_blame_options()
	_blank.size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_child(_blank)
	_apply_theme()
	_update_bar()


## One-line rows, as History's Compact rows.
func set_compact(value: bool) -> void:
	_list.compact = value
	_popover.set_value("rows", "compact" if value else "detailed")


## History's graph setting does not apply: the versions have no graph.
func set_show_graph(_value: bool) -> void:
	pass


func _build_bar() -> void:
	_bar.theme_type_variation = &"FileBar"
	add_child(_bar)
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"HeaderRow"
	_bar.add_child(row)
	_bar_row = row
	row.resized.connect(_queue_fit_path)
	_icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	_icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(_icon)
	_path.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_path.path_links = true
	_path.path_clicked.connect(FolderHistory.request)
	row.add_child(_path)
	_start.theme_type_variation = &"FileHistoryStart"
	_start.icon = AppTheme.icon(&"Clock")
	_start.focus_mode = Control.FOCUS_NONE
	_start.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_start.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_start.pressed.connect(func() -> void: Actions.run_action(&"file_history.start", _start))
	row.add_child(_start)
	_bar_spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_bar_spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(_bar_spacer)
	add_child(_picker)
	_picker.working_label = "Current branch"
	_picker.working_icon = &"GitBranch"
	_picker.working_tooltip = "Follow the branch checked out here"
	_picker.side_chosen.connect(_on_start_chosen)
	_blame_status.theme_type_variation = &"DimLabel"
	_blame_status.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(_blame_status)
	_options.icon = AppTheme.icon(&"Sliders")
	_options.focus_mode = Control.FOCUS_NONE
	_options.theme_type_variation = &"DetailsIconButton"
	_options.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_options.tooltip_text = tr("Options")
	_options.pressed.connect(func() -> void:
		_update_blame_options()
		_popover.open_below(_options))
	row.add_child(_options)
	_options.add_child(_badge)


## The field over the versions: the filter.
func _build_filter() -> void:
	var filter_bar: PanelContainer = PanelContainer.new()
	filter_bar.theme_type_variation = &"FilterBar"
	_filter.placeholder = tr("Filter commits")
	filter_bar.add_child(_filter)
	_left.add_child(filter_bar)
	_filter.changed.connect(_on_filter)
	_filter.done.connect(func() -> void: _list.grab_focus())
	_filter.submitted.connect(func(_backwards: bool) -> void: _list.grab_focus())


## The blame's lines (its counts and options are on the bar). The bar's
## popover holds the versions' rows first, then the blame's options.
func _build_blame() -> void:
	_blame_box.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_blame_box.theme_type_variation = &"PaneColumn"
	_details.add_child(_blame_box)
	_popover.add_section("View", &"", &"RowsTwoLine")
	_popover.add_segmented("rows", "Rows", HistoryView.ROWS_CHOICES, "compact" if _list.compact else "detailed")
	_popover.add_section("Blame", &"", &"User")
	var chips: Array[Dictionary] = []
	chips.assign(BLAME_OPTIONS)
	# The diffs' minimap setting, beside the blame's options (not counted).
	chips.append({"id": DiffPanel.OPTION_MINIMAP, "icon": "Minimap", "label": "Show minimap",
		"action": "diff.toggle_minimap", "value": Core.diff_minimap(), "default": true, "counted": false})
	_popover.add_chips("", chips)
	_popover.add_segmented("follow", "Follow lines", FOLLOW_CHOICES, Core.blame_follow(), "off", true)
	var skipped_row: HBoxContainer = HBoxContainer.new()
	_skipped_text.theme_type_variation = &"OptionsRowLabel"
	_skipped_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_skipped_text.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	skipped_row.add_child(_skipped_text)
	_skipped_clear.theme_type_variation = &"OptionsClear"
	_skipped_clear.icon = AppTheme.tintable_icon(&"Close")
	_skipped_clear.focus_mode = Control.FOCUS_ALL
	_skipped_clear.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_skipped_clear.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_skipped_clear.pressed.connect(func() -> void: Actions.run_action(&"blame.clear_skips", _skipped_clear))
	skipped_row.add_child(_skipped_clear)
	_popover.add_control("Skipped commits", skipped_row)
	_popover.changed.connect(func(id: String, value: Variant) -> void:
		if id == "rows":
			Actions.run_action(&"history.compact_rows" if value == "compact" else &"history.detailed_rows", _options)
			return
		if id == "follow":
			if String(value) != Core.blame_follow():
				Actions.run_action(FOLLOW_ACTIONS.get(String(value), &"blame.follow_off"), _options)
			return
		if id == DiffPanel.OPTION_MINIMAP:
			if bool(value) != Core.diff_minimap():
				Actions.run_action(&"diff.toggle_minimap", _options)
			return
		for option: Dictionary in BLAME_OPTIONS:
			if option["id"] == id and bool(value) != _blame_option(id):
				Actions.run_action(StringName(option["action"]), _options))
	add_child(_popover)
	_blame_area.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_blame_area.clip_contents = true
	_blame_box.add_child(_blame_area)
	_blame_view.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_blame_area.add_child(_blame_view)
	_blame_view.source = func(start: int, count: int) -> Array:
		return session.blame_lines(start, count) if session != null else []
	_blame_view.set_minimap_sources(
		func(_side_by_side: bool, first: int, rows: int, columns: int, row_px: int, char_px: int,
				palette: PackedColorArray) -> PackedByteArray:
			if session == null:
				return PackedByteArray()
			return session.diff_minimap_tile(BLAME_SLOT, false, first, rows, columns, row_px, char_px, palette),
		func(_side_by_side: bool, buckets: int) -> PackedByteArray:
			return session.diff_overview(BLAME_SLOT, false, buckets, true) if session != null else PackedByteArray(),
		func(_side_by_side: bool, at_row: float) -> float:
			return session.diff_strip_position(BLAME_SLOT, false, at_row, true) if session != null else 0.0,
		func(_side_by_side: bool, fraction: float) -> Dictionary:
			return session.diff_strip_target(BLAME_SLOT, false, fraction, true) if session != null else {})
	# The next and previous change step through the focused commit's lines.
	_blame_view.change_source = func(_side_by_side: bool, from_row: int, forward: bool) -> int:
		return session.diff_change_row(BLAME_SLOT, false, from_row, forward) if session != null else -1
	_blame_view.commit_clicked.connect(_on_commit_clicked)
	_blame_view.gui_input.connect(_on_blame_key)
	_blame_view.enable_find(func() -> RepoSession: return session, BLAME_SLOT)
	_blame_view.context_menu_requested.connect(func(_row: int, at_position: Vector2) -> void:
		_show_actions(_blame_menu, BLAME_MENU_ACTIONS, _blame_view.get_screen_position() + at_position))
	_blame_area.add_child(_blame_loading)
	_blame_message.theme_type_variation = &"DimLabel"
	_blame_message.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_blame_message.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_blame_message.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_blame_message.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_blame_message.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_blame_message.hide()
	_blame_area.add_child(_blame_message)
	_blame_area.add_child(_blame_empty)


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _loading.get_parent() == null:
		_loading.free()
		_empty.free()
	if what == NOTIFICATION_PREDELETE and _blame_empty.get_parent() == null:
		_blame_empty.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
		_queue_fit_path()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_filter.placeholder = tr("Filter commits")
		_update_bar()
		_options.tooltip_text = tr("Options")
		if session != null:
			_on_history_changed()
			_on_blame_changed()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.file_history_changed.disconnect(_on_history_changed)
		session.blame_changed.disconnect(_on_blame_changed)
		session.refs_changed.disconnect(_on_refs_changed)
		session.blame_version_found.disconnect(_on_blame_version)
		session.status_changed.disconnect(_update_start)
		session.line_history_changed.disconnect(_on_line_history_changed)
	session = value
	_line_popover.session = session
	_picker.session = session
	_list.session = session
	_details_header.session = session
	_blame_view.session = session
	_request = {}
	# Another repository skips other commits.
	_skipped = PackedStringArray()
	_skipped_listed = 0
	_skips_own = false
	_list.skipped = _skipped
	if session != null:
		session.file_history_changed.connect(_on_history_changed)
		session.blame_changed.connect(_on_blame_changed)
		session.refs_changed.connect(_on_refs_changed)
		session.blame_version_found.connect(_on_blame_version)
		session.line_history_changed.connect(_on_line_history_changed)
		# The chip names the current branch, which a switch changes.
		session.status_changed.connect(_update_start)


# --- Opening and closing --------------------------------------------------------

## Opens the history of `path` (repository-relative), read from `start` (a
## revision; "" for HEAD, which the history then follows). `start_name` is
## what the bar calls a fixed start. The blame's caret goes on line `line`
## (0-based; -1 for the top). A history that is already open stays as it
## is, its caret moved to `line` when it is >= 0.
func open(path: String, start: String = "", start_name: String = "", line: int = -1) -> void:
	if session == null or path.is_empty():
		return
	if has_history() and path == shown_path() and start == String(_request["start"]) \
			and bool(_info.get("open", false)) and (_info.get("error", {}) as Dictionary).is_empty():
		go_to_line(line)
		return
	_reset_blame()
	_pending_line = line
	# A new history starts without a filter; clearing the field must not
	# filter the one being left.
	_request = {}
	_filter.set_text("")
	_filter_pending = false
	_start_history({"path": path, "start": start, "start_name": start_name})
	session.open_file_history(path, start, start_name)
	_on_history_changed()


## Shows `request`'s history from its first rows, no version selected yet.
func _start_history(request: Dictionary) -> void:
	_request = request
	_update_blank()
	_update_start()
	_info = {}
	_selected = ""
	_list.show_history({}, "")
	_list.set_scroll_offset(0.0)
	_details_header.hide()
	_update_details_split()
	_list.marked = ""


func has_history() -> bool:
	return not _request.is_empty()


## The history shown: `{path, start, start_name}`, or empty.
func shown_request() -> Dictionary:
	return _request.duplicate()


## The file whose history shows (as it is named where the history starts).
func shown_path() -> String:
	return String(_request.get("path", ""))


func close() -> void:
	reset()
	closed.emit()


## Ends the history and shows the empty state; the view stays open.
func reset() -> void:
	if session != null:
		session.close_file_history()
	_request = {}
	_info = {}
	_selected = ""
	_restoring = false
	_restore_line = -1
	_reset_blame()
	_list.show_history({}, "")
	_list.marked = ""
	_update_blank()


## What a restart brings back (text values): the file, where its history is
## read from, the version selected and the blame's caret line (0-based;
## absent without one); empty without a history.
func saved_state() -> Dictionary:
	if _request.is_empty():
		return {}
	if _restoring:
		return _restored.duplicate()
	var state: Dictionary = {"path": String(_request["path"]), "start": String(_request["start"]),
		"start_name": String(_request["start_name"]), "version": _selected}
	if _blame_view.visible and _blame_view.cursor >= 0:
		state["line"] = str(_blame_view.cursor)
	return state


## Opens the history `state` describes (`saved_state`) and, once listed,
## selects its version (else the newest). A history that no longer reads (its
## start gone) leaves the empty state.
func restore_state(state: Dictionary) -> void:
	var path: String = String(state.get("path", ""))
	if session == null or path.is_empty():
		return
	var start: String = String(state.get("start", ""))
	# A line history saved by an older version opens the whole file's.
	open(path, start, String(state.get("start_name", "")))
	if _request.is_empty():
		return
	_restored = state.duplicate()
	_restoring = true
	_pending_version = String(state.get("version", ""))
	_restore_line = int(String(state.get("line", "-1")))
	_on_history_changed()


# --- State ----------------------------------------------------------------------

func _on_history_changed() -> void:
	if session == null or _request.is_empty():
		return
	_info = session.file_history_info()
	if not bool(_info.get("open", false)):
		return
	_update_bar()
	_list.show_history(_info, _selected)
	var error: Dictionary = _info.get("error", {})
	var loading: bool = bool(_info.get("loading", false))
	var rows: int = _list.row_count()
	_message.hide()
	_empty.hide()
	if _restoring and (not error.is_empty() or not loading and rows == 0 and not String(_request["start"]).is_empty()):
		# Restored at launch, but it no longer reads (a start git no longer
		# knows lists nothing): the empty state.
		reset()
		return
	if not loading:
		_restoring = false
	if not error.is_empty():
		_loading.hide_loading()
		_message.text = tr("Could not read the history: %s") % String(error.get("stderr", error.get("message", "")))
		_message.show()
	elif loading and rows == 0:
		_loading.show_loading(true, tr("Loading history…"))
	elif loading:
		_loading.show_loading(false, tr("Loading…"))
	else:
		_loading.hide_loading()
		if rows == 0 and is_filtered():
			_empty.show_no_match(func() -> void: _filter.clear_filters())
			_empty.show()
		elif rows == 0:
			_empty.show_compact(&"FileHistory", "No commits for this file")
			_empty.show()
	var reveal: bool = _filter_pending
	_filter_pending = false
	if not _pending_version.is_empty():
		# The version Blame before found is listed now, or never will be.
		var found: int = _list.row_of(_pending_version)
		if found >= 0 or not loading:
			_pending_version = ""
			# A restored caret goes on the restored version's blame (or the
			# one shown, when the version is gone).
			if _restore_line >= 0:
				if found < 0 or found == _list.cursor:
					go_to_line(_restore_line)
				else:
					_pending_line = _restore_line
				_restore_line = -1
		if found >= 0:
			_list.select_only(found)
			_list.scroll_to_row(found)
			return
	if _list.cursor < 0:
		if rows > 0:
			# The first rows of a new history, or the shown version left it.
			_list.select_only(0)
			if reveal:
				_list.scroll_to_row(0)
			return
		if not _selected.is_empty():
			# The shown version left the list.
			_selected = ""
			_blame_selected()
	elif reveal:
		_list.scroll_to_row(_list.cursor)
	_show_blame_details()


## Lists only the commits the field's text matches.
func _on_filter() -> void:
	if session == null or _request.is_empty():
		return
	_filter_pending = true
	_list.set_search(_filter.text())
	# The details mark it too: in the message and in the refs' names (a
	# version the text names as a tag or a branch).
	_details_header.highlight = _filter.text().strip_edges()
	session.set_file_history_filter(_filter.text())


## Whether a filter narrows the versions.
func is_filtered() -> bool:
	return not String(_info.get("filter", "")).is_empty()


## Focuses the filter (Find).
func focus_filter() -> void:
	_filter.focus_text()


func _on_version_changed(oid: String, working: bool) -> void:
	_select("working" if working else oid)


## Blames version `which` (a commit's oid, or `working`).
func _select(which: String) -> void:
	if session == null or which.is_empty():
		return
	_selected = which
	# The selection is what Open version opens and the details show.
	session.select_file_version("" if which == "working" else which)
	_blame_selected()


## The details can only be resized while they have a message body.
func _update_details_split() -> void:
	_details.collapsed = not _details_header.visible or not _details_header.has_body()


func retry() -> void:
	if session == null or not has_history():
		return
	if not (_info.get("error", {}) as Dictionary).is_empty():
		open(String(_request["path"]), String(_request["start"]), String(_request["start_name"]))
	else:
		_blame_selected()


# --- Versions -------------------------------------------------------------------

## The commit under the cursor (`file_history_rows` row), or empty (also for
## the uncommitted changes).
func current_version() -> Dictionary:
	return _list.version_at(_list.cursor)


## Whether the cursor is on the uncommitted changes.
func on_working_row() -> bool:
	return _list.cursor >= 0 and _list.is_working_row(_list.cursor)


## The selected commits, oldest first.
func selected_versions() -> Array[Dictionary]:
	return _list.selected_versions()


## Whether exactly two versions are selected.
func can_compare_versions() -> bool:
	return has_history() and selected_versions().size() == 2 and _list.selected_rows().size() == 2


## Opens Compare on the two selected versions, the older on the left,
## filtered to the file as the newer one names it.
func compare_versions() -> void:
	if not can_compare_versions():
		return
	var pair: Array[Dictionary] = selected_versions()
	compare_requested.emit(String(pair[0]["oid"]), String(pair[1]["oid"]), String(pair[1]["path"]))


## Whether the version under the cursor can be written into the working
## copy: one commit, in which the file exists.
func can_restore() -> bool:
	if session == null or not has_history() or _list.selected_rows().size() != 1:
		return false
	var commit: Dictionary = current_version()
	return not commit.is_empty() and bool(commit.get("exists", false))


## Why Restore is off.
func restore_reason() -> String:
	if on_working_row():
		return tr("Already your files")
	var commit: Dictionary = current_version()
	if not commit.is_empty() and not bool(commit.get("exists", false)):
		return tr("Deleted in this commit")
	return tr("Select one version")


## Writes the file as the version under the cursor has it into the working
## copy, under the name the history was opened with, with Undo in the toast.
func restore() -> void:
	if not can_restore():
		return
	var commit: Dictionary = current_version()
	var path: String = shown_path()
	var job: int = session.restore_file_version(String(commit["oid"]))
	if feedback != null:
		feedback.track(session, job, "Restoring",
				tr("Restored %s from “%s”") % [path.get_file(), String(commit["subject"])],
				null, Callable(), func() -> void:
					if session.can_undo_discard():
						session.undo_discard())


## Whether a version's file can be opened: a row is shown.
func can_open_version() -> bool:
	return not version_path().is_empty()


## The file as the selected version names it (worktree-relative); "".
func version_path() -> String:
	if session == null or not has_history() or _selected.is_empty():
		return ""
	return session.file_version_path()


## Opens the file as the shown version has it in the default app (the
## working copy itself for the uncommitted changes).
func open_version() -> void:
	if session != null and can_open_version():
		session.open_version(SLOT, "shown")


## The commit that Open in History and Copy commit hash act on: the blamed
## line's (`blame_target`) unless the versions have the focus (their menu),
## else the version under the cursor; "" for none.
func target_commit() -> String:
	if not has_history():
		return ""
	var line: Dictionary = {} if _list.has_focus() else blame_target()
	if not line.is_empty():
		return "" if bool(line.get("working", true)) else String(line.get("commit", ""))
	return String(current_version().get("oid", "")) if _list.selected_rows().size() == 1 else ""


## Whether History can show the commit Open in History acts on.
func can_show_in_history() -> bool:
	return not target_commit().is_empty()


func show_in_history() -> void:
	if can_show_in_history():
		# A history read from HEAD lists only what the current branch has.
		history_requested.emit(target_commit(), String(_request.get("start", "")).is_empty(), "")


func _show_version_menu(row: int, at_position: Vector2) -> void:
	if _list.is_working_row(row) and _list.selected_rows().size() <= 1:
		return
	_show_actions(_version_menu, VERSION_MENU_ACTIONS, _list.get_screen_position() + at_position)


## Fills `menu` with `ids` and opens it.
func _show_actions(menu: ActionMenu, ids: Array, at: Vector2) -> void:
	menu.open(ids, at)


# --- Blame ----------------------------------------------------------------------

## Puts the blame's caret on line `line` (0-based) once it has its text;
## nothing for -1.
func go_to_line(line: int) -> void:
	if line < 0:
		return
	if _blame_view.visible and _blame_view.row_count() > 0:
		_blame_view.go_to_line(line)
	else:
		_pending_line = line


## Forgets the blame shown (another file, or the history closed).
func _reset_blame() -> void:
	_blame_info = {}
	_blame_key = ""
	_blame_lines = 0
	_blame_note = ""
	_focus_line = {}
	_pending_version = ""
	_pending_line = -1
	_before_line = -1
	_pending_lines = {}
	if _line_popover.visible:
		_line_popover.hide()
	_blame_view.hide()
	_blame_message.hide()
	_blame_empty.hide()
	_blame_loading.hide_loading()


## Blames the version under the cursor, with the options set.
func _blame_selected() -> void:
	if session == null or not has_history():
		return
	_blame_note = ""
	if _selected.is_empty():
		session.close_blame()
	else:
		session.blame_file_version("" if _selected == "working" else _selected,
				Core.blame_ignore_whitespace(), Core.blame_follow())
	_on_blame_changed()


## A blame option changed: blame again with it.
func refresh_blame_options() -> void:
	_update_blame_options()
	_blame_selected()


func _on_blame_changed() -> void:
	if session == null or not has_history():
		return
	var info: Dictionary = session.blame_info()
	_blame_info = info
	var is_open: bool = bool(info.get("open", false))
	var state: String = String(info.get("state", "")) if is_open else "closed"
	var lines: int = int(info.get("lines", 0))
	var key: String = "%s\n%s" % [String(info.get("oid", "")), String(info.get("path", ""))] if is_open else ""
	var message: String = ""
	# An empty state instead of the message: `[icon, title key]`.
	var empty: Array = []
	match state:
		"closed":
			var commit: Dictionary = current_version()
			if _selected.is_empty():
				# Without versions, their list says why there is nothing to pick.
				if _list.row_count() > 0 or is_loading():
					empty = [&"FileHistory", "No version selected"]
			elif not commit.is_empty() and not bool(commit.get("exists", true)):
				message = tr("This commit deleted the file.")
			else:
				message = tr("This version has no file to blame.")
		"binary":
			message = tr("Binary files have no lines to blame.")
		"too_large":
			message = tr("This file is too large to blame.")
		"missing":
			message = tr("The file is not in the working copy.")
		"error":
			var error: Dictionary = info.get("error", {})
			message = tr("Could not blame the file: %s") % String(error.get("stderr", error.get("message", "")))
		"done":
			if lines == 0:
				empty = [&"TextFile", "Empty file"]
	_blame_message.visible = not message.is_empty()
	_blame_message.text = message
	_blame_empty.visible = not empty.is_empty()
	if not empty.is_empty():
		_blame_empty.show_compact(empty[0], empty[1])
	if not message.is_empty() or not empty.is_empty() or state == "closed":
		# A closed blame with nothing to say: the versions say why.
		_blame_loading.hide_loading()
		_blame_view.hide()
		_blame_key = ""
		if state != "closed" or not _selected.is_empty():
			_pending_line = -1
	elif lines == 0:
		# The text is being read; a blame that runs again keeps its rows.
		if key != _blame_key:
			_blame_view.hide()
		_blame_loading.show_loading(not _blame_view.visible, tr("Loading file…"))
	else:
		_blame_loading.hide_loading()
		var shown: bool = _blame_view.visible
		_blame_view.show()
		if shown and key == _blame_key and lines == _blame_lines:
			_blame_view.invalidate()
		else:
			_blame_view.show_lines(lines, lines, key == _blame_key)
		_blame_key = key
		_blame_lines = lines
		if _pending_line >= 0:
			_blame_view.go_to_line(_pending_line)
			_pending_line = -1
		_open_line_popover.call_deferred()
	if state == "done" and lines > 0 and not String(info.get("focus", "")).is_empty() \
			and not bool(info.get("focus_lines", false)):
		# This version has no line of the focused commit: let go of it.
		_blame_info["focus"] = ""
		session.focus_blame_commit("")
	_list.marked = String(_blame_info.get("focus", "")) if is_open else ""
	# A blame that runs again reads its skipped commits first: keep the last
	# ones meanwhile.
	if is_open and (state != "loading" or not PackedStringArray(info.get("skipped", [])).is_empty()):
		_skipped = PackedStringArray(info.get("skipped", []))
		_skipped_listed = int(info.get("skipped_listed", 0))
		_skips_own = bool(info.get("skips_own", false))
		_list.skipped = _skipped
		_update_blame_options()
	_update_blame_status()
	_show_blame_details()


## The bar's end: how far git is, or what it found.
func _update_blame_status() -> void:
	var lines: int = int(_blame_info.get("lines", 0))
	if not _blame_note.is_empty():
		_blame_status.text = _blame_note
	elif not bool(_blame_info.get("open", false)) or lines == 0 or _blame_message.visible or _blame_empty.visible:
		_blame_status.text = ""
	elif bool(_blame_info.get("loading", false)):
		_blame_status.text = tr("Blaming… %d%%") % int(100.0 * int(_blame_info.get("blamed", 0)) / lines)
	else:
		_blame_status.text = "%s · %s" % [DiffView.lines_text(lines),
				ListHeader.count_text(int(_blame_info.get("commits", 0)), "commit")]
	_queue_fit_path()


## A tag or a branch made or moved: the details' chips follow.
func _on_refs_changed() -> void:
	if has_history() and _details_header.visible:
		_show_blame_details()


## The focused commit over the blame: what its line says until the commit
## is read; nothing for lines not committed yet. Without a focus, the
## selected version's commit (nothing for the uncommitted changes).
func _show_blame_details() -> void:
	var focus: String = String(_blame_info.get("focus", ""))
	if focus.is_empty():
		_show_version_details()
		return
	var details: Dictionary = session.blame_details() if session != null else {}
	if String(details.get("oid", "")) != focus:
		if _details_header.visible and _details_header.commit_oid() == focus:
			return
		if String(_focus_line.get("commit", "")) != focus or bool(_focus_line.get("working", true)):
			_details_header.hide()
			_update_details_split()
			return
		details = {
			"oid": focus, "parents": PackedStringArray(), "author": _focus_line["author"],
			"email": _focus_line["email"], "time": _focus_line["time"], "committer": _focus_line["author"],
			"committer_email": _focus_line["email"], "commit_time": _focus_line["time"],
			"summary": _focus_line["summary"], "body": "", "coauthors": [], "refs": [],
		}
	_details_header.show_info(details)
	_details_header.show()
	_update_details_split()


## The selected version's commit, as History shows it: what its row says
## until the commit is read; nothing for the uncommitted changes.
func _show_version_details() -> void:
	var commit: Dictionary = current_version()
	if commit.is_empty() or session == null:
		_details_header.hide()
		_update_details_split()
		return
	var details: Dictionary = session.file_version_details()
	if String(details.get("oid", "")) != String(commit["oid"]):
		if _details_header.visible and _details_header.commit_oid() == String(commit["oid"]):
			return
		details = {
			"oid": commit["oid"], "parents": PackedStringArray(), "author": commit["author"],
			"email": commit["email"], "time": commit["time"], "committer": commit["author"],
			"committer_email": commit["email"], "commit_time": commit["time"], "summary": commit["subject"],
			"body": "", "coauthors": commit.get("coauthors", []), "refs": [],
		}
	_details_header.show_info(details)
	_details_header.show()
	_update_details_split()


## A line's gutter was clicked: focuses its commit, or lets go of it when it
## has the focus already.
func _on_commit_clicked(oid: String, row: int) -> void:
	if session == null:
		return
	_focus_line = session.blame_line(row)
	session.focus_blame_commit("" if oid == String(_blame_info.get("focus", "")) else oid)


## The commit the blame has the focus on ("" for none).
func blame_focus() -> String:
	return String(_blame_info.get("focus", "")) if has_history() else ""


## The line the blame's actions act on: the caret's, else the first of the
## focused commit's; -1 without one.
func blame_target_row() -> int:
	if session == null or not has_history() or not _blame_view.visible:
		return -1
	if _blame_view.cursor >= 0 or blame_focus().is_empty():
		return _blame_view.cursor
	return session.diff_change_row(BLAME_SLOT, false, _blame_view.row_count() - 1, true)


## What blame says of that line (`RepoSession.blame_line`), or empty.
func blame_target() -> Dictionary:
	var row: int = blame_target_row()
	return session.blame_line(row) if row >= 0 else {}


## Whether the blamed line has an earlier version to blame.
func can_blame_before() -> bool:
	return not String(blame_target().get("previous", "")).is_empty()


func blame_before_reason() -> String:
	var line: Dictionary = blame_target()
	if line.is_empty():
		return tr("Select a blame line")
	if bool(line.get("working", false)):
		return tr("Line not committed yet")
	return tr("Added in this commit")


## Blames the file as it was before the blamed line's commit: selects the
## version the line came from.
func blame_before() -> void:
	if not can_blame_before():
		return
	var row: int = blame_target_row()
	_blame_note = ""
	session.blame_before(row)
	_before_line = row


func _on_blame_version(oid: String) -> void:
	if not has_history():
		return
	var line: int = _before_line
	_before_line = -1
	if oid.is_empty():
		_blame_note = tr("No earlier version in this file's history.")
		_update_blame_status()
		return
	# The version's blame puts the caret back on the line.
	_pending_line = line
	var row: int = _list.row_of(oid)
	if row >= 0:
		_list.select_only(row)
		_list.scroll_to_row(row)
		return
	# Hidden by the filter, or not listed yet.
	_pending_version = oid
	if is_filtered():
		_filter.set_text("")
		_on_filter()


# --- Line history -----------------------------------------------------------------

## The lines Line history reads from the blame: the selection's, else the
## caret's line, in the blamed version: `{path, source ("" the working copy,
## else the version's commit), from, to (numbered from 1)}`; empty without a
## line.
func line_history_lines() -> Dictionary:
	if session == null or not has_history() or not _blame_view.visible or _selected.is_empty():
		return {}
	var rows: PackedInt32Array = _blame_view.selected_rows()
	if rows.is_empty():
		var row: int = blame_target_row()
		if row < 0:
			return {}
		rows.append(row)
	return {"path": String(_blame_info.get("path", "")), "source": "" if _selected == "working" else _selected,
		"from": rows[0] + 1, "to": rows[rows.size() - 1] + 1}


func can_open_line_history() -> bool:
	return not line_history_lines().is_empty()


## Opens Line history on the blame's selected lines (or the caret's).
func open_line_history() -> void:
	show_line_history(line_history_lines())


## Reads Line history of `lines` (`line_history_lines`' shape) and opens its
## popover under them once the blame shows them.
func show_line_history(lines: Dictionary) -> void:
	if session == null or lines.is_empty():
		return
	session.open_line_history(String(lines["path"]), String(lines["source"]), int(lines["from"]), int(lines["to"]))
	_pending_lines = lines.duplicate()
	_open_line_popover()


## The popover, under the last of the pending lines, once the blame has rows.
func _open_line_popover() -> void:
	if _pending_lines.is_empty() or session == null or not _blame_view.is_visible_in_tree() \
			or _blame_view.row_count() == 0:
		return
	var last: int = clampi(int(_pending_lines["to"]), 1, _blame_view.row_count())
	_pending_lines = {}
	var height: float = _blame_view.row_height()
	var y: float = clampf(last * height - _blame_view.scroll_offset(), height, _blame_view.size.y)
	var at: Vector2 = _blame_view.get_screen_transform() * Vector2(_blame_view.gutter_width(), y)
	_line_popover.open_at(session.line_history_info(), at)


func _on_line_history_changed() -> void:
	if session != null and _line_popover.visible:
		_line_popover.show_info(session.line_history_info())


## A row was picked: blames its version (the working copy for the
## uncommitted changes), the caret on the lines as git carried them there.
func _on_line_chosen(row: Dictionary) -> void:
	_line_popover.hide()
	var line: int = int(row["from"]) - 1
	var oid: String = String(row["oid"])
	var which: String = "working" if oid.is_empty() else oid
	if which == _selected:
		go_to_line(line)
		return
	if which == "working":
		var working: int = _list.row_of("working")
		if working >= 0:
			_pending_line = line
			_list.select_only(working)
			_list.scroll_to_row(working)
		return
	_before_line = line
	_on_blame_version(oid)


## The popover (for tests).
func line_popover() -> LineHistoryPopover:
	return _line_popover


## The Line history row whose menu opened last; empty before one did.
func line_menu_row() -> Dictionary:
	return _line_row


## The commit of the row whose menu is open ("" for the uncommitted changes).
func line_menu_commit() -> String:
	return String(line_menu_row().get("oid", ""))


## History on the row's commit, its file selected (as that commit names it).
func show_line_changes() -> void:
	var oid: String = line_menu_commit()
	if not oid.is_empty():
		history_requested.emit(oid, String(_request.get("start", "")).is_empty(), String(_line_row.get("path", "")))


## History on the row's commit.
func show_line_in_history() -> void:
	var oid: String = line_menu_commit()
	if not oid.is_empty():
		history_requested.emit(oid, String(_request.get("start", "")).is_empty(), "")


## Whether the blamed line has a commit to show the changes of.
func can_show_blame_changes() -> bool:
	var line: Dictionary = blame_target()
	return not line.is_empty() and not bool(line.get("working", true))


func show_blame_changes_reason() -> String:
	return tr("Select a blame line") if blame_target().is_empty() else tr("Line not committed yet")


## The blamed line's commit in History with the file (as that commit names
## it) selected: what the commit changed in it.
func show_blame_changes() -> void:
	if not can_show_blame_changes():
		return
	var line: Dictionary = blame_target()
	history_requested.emit(String(line["commit"]), String(_request.get("start", "")).is_empty(),
			String(line.get("path", "")))


## Shows the saved blame options and the skipped commits in the popover,
## and counts those on (skipped commits count as one).
func _update_blame_options() -> void:
	for option: Dictionary in BLAME_OPTIONS:
		_popover.set_value(String(option["id"]), _blame_option(String(option["id"])))
	_popover.set_value("follow", Core.blame_follow())
	_popover.set_value(DiffPanel.OPTION_MINIMAP, Core.diff_minimap())
	_skipped_text.text = skipped_text()
	_skipped_clear.visible = _skips_own
	_skipped_clear.text = tr("Clear")
	_skipped_clear.tooltip_text = Actions.tooltip(&"blame.clear_skips", false)
	_popover.set_value("rows", "compact" if _list.compact else "detailed")
	_badge.count = _popover.count() + (1 if not _skipped.is_empty() else 0)


## Whether blame option `id` is on (saved in the config).
static func _blame_option(id: String) -> bool:
	return Core.blame_ignore_whitespace() if id == "ignore_whitespace" else false


## The options' count of skipped commits: "None", "3", or "3 (2 from
## .git-blame-ignore-revs)".
func skipped_text() -> String:
	if _skipped.is_empty():
		return tr("None")
	if _skipped_listed == 0:
		return str(_skipped.size())
	return tr("%d (%d from %s)") % [_skipped.size(), _skipped_listed, ".git-blame-ignore-revs"]


## The commit Skip this commit acts on: the blamed line's, else (in the
## versions' menu) the version under the cursor (`target_commit`).
func skip_target() -> String:
	return target_commit()


## Whether blame skips commit `oid`.
func is_skipped(oid: String) -> bool:
	return not oid.is_empty() and _skipped.has(oid)


func can_toggle_skip() -> bool:
	return session != null and not skip_target().is_empty()


func toggle_skip_reason() -> String:
	var line: Dictionary = {} if _list.has_focus() else blame_target()
	if not line.is_empty() and bool(line.get("working", false)):
		return tr("Line not committed yet")
	return tr("Select a commit")


## Skip this commit, or Don't skip this commit when it is skipped.
func toggle_skip_label() -> String:
	return "Don't skip this commit" if is_skipped(skip_target()) else ""


## Skips the target commit in every blame of the repository, or takes it
## back; the blame runs again.
func toggle_skip() -> void:
	if not can_toggle_skip():
		return
	var oid: String = skip_target()
	session.skip_blame_commit(oid, not is_skipped(oid))


## Whether Clear has the user's own skips (or kept commits) to drop.
func can_clear_skips() -> bool:
	return session != null and has_history() and _skips_own


## Drops the user's own skips and keeps: back to the ignore files'.
func clear_skips() -> void:
	if can_clear_skips():
		session.clear_blame_skips()


## The blame's minimap follows the diffs' (`DiffPanel.GROUP`).
func set_minimap_enabled(value: bool) -> void:
	_blame_view.set_minimap_enabled(value)
	_popover.set_value(DiffPanel.OPTION_MINIMAP, value)


func _on_blame_key(event: InputEvent) -> void:
	if event.is_action_pressed("ui_left", false, true) and _blame_view.h_scroll() <= 0.0 and _left.visible:
		_list.grab_focus()
		_blame_view.accept_event()


# --- The bar --------------------------------------------------------------------

## The empty state instead of the bar and panes while no history is open.
func _update_blank() -> void:
	if not is_node_ready():
		return
	var none: bool = _request.is_empty()
	_bar.visible = not none
	_split.visible = not none
	if none:
		_blank.show_compact(&"FileHistory", "File history", "Choose file…",
				func() -> void: Actions.run_action(&"file_history.choose", _blank), &"TextFile")
	_blank.visible = none


## The empty state (for tests).
func blank_state() -> EmptyState:
	return _blank


func _update_bar() -> void:
	if not is_node_ready():
		return
	_update_blank()
	_icon.texture = AppTheme.icon(&"TextFile")
	_path.path = shown_path()
	var names: PackedStringArray = _info.get("names", PackedStringArray())
	var tip: PackedStringArray = PackedStringArray([shown_path()])
	for i: int in range(1, names.size()):
		tip.append(tr("Also: %s") % names[i])
	_path.tooltip_text = "\n".join(tip)
	_update_start()
	_update_blame_status()
	# The field counts the filter's matches, as History's search does.
	if not _filter.is_node_ready():
		return
	var matches: int = int(_info.get("count", 0))
	if not has_history() or not is_filtered():
		_filter.set_count("")
	elif matches == 0 and not bool(_info.get("loading", true)):
		_filter.set_count(tr("No matches"), true)
	else:
		_filter.set_count(ListHeader.number_text(matches))


## The chip of where the history is read from: the current branch's name,
## muted, while it follows HEAD; "as of" the start, in the accent, when it
## is read from elsewhere.
func _update_start() -> void:
	if not is_node_ready():
		return
	var start: String = String(_request.get("start", ""))
	var start_name: String = String(_request.get("start_name", ""))
	var fixed: bool = not start.is_empty()
	_start.visible = has_history()
	_start.theme_type_variation = &"FileHistoryStartFixed" if fixed else &"FileHistoryStart"
	var tip: PackedStringArray = PackedStringArray()
	if fixed:
		if start_name.is_empty():
			start_name = ShortHash.of(start)
		_start.text = tr("as of %s") % _cut(start_name)
		tip.append(tr("The history is read from here, not from the current branch."))
		tip.append(start_name)
		if start != start_name:
			tip.append(start)
	else:
		var branch: String = session.current_branch() if session != null and session.is_ready() else ""
		if branch.is_empty():
			var head: String = String(session.status().get("oid", "")) if session != null and session.is_ready() else ""
			branch = tr("Detached at %s") % ShortHash.of(head) if not head.is_empty() else tr("Current branch")
		_start.text = _cut(branch)
		tip.append(tr("The history is read from the current branch."))
	tip.append(Actions.tooltip(&"file_history.start"))
	_start.tooltip_text = "\n".join(tip)
	_queue_fit_path()


func _queue_fit_path() -> void:
	if not _fit_queued:
		_fit_queued = true
		_fit_path.call_deferred()


## Keeps the start chip right after the path: the path gets its own width
## and the spacer after the chip the rest, until the path no longer fits and
## is cut.
func _fit_path() -> void:
	_fit_queued = false
	if _bar_row == null:
		return
	var natural: float = _path.full_width() + 1.0
	var others: float = 0.0
	var shown: int = 1 if not _bar_spacer.visible else 0
	for child: Node in _bar_row.get_children():
		var control: Control = child as Control
		if control == null or not control.visible:
			continue
		shown += 1
		if control != _path and control != _bar_spacer:
			others += control.get_combined_minimum_size().x
	var room: float = _bar_row.size.x - others \
			- float(maxi(shown - 1, 0) * _bar_row.get_theme_constant(&"separation"))
	var fits: bool = natural <= room
	_bar_spacer.visible = fits
	_path.size_flags_stretch_ratio = natural
	_bar_spacer.size_flags_stretch_ratio = maxf(room - natural, 1.0)


static func _cut(text: String) -> String:
	return text if text.length() <= MAX_START_CHARS else text.left(MAX_START_CHARS - 1) + "…"


## Opens the picker of where the history is read from under the chip: a
## branch, tag, recent commit or typed revision, or Current branch to follow
## HEAD again.
func choose_start() -> void:
	if session == null or not has_history():
		return
	_picker.open_below(_start, true, String(_request["start"]))


## Reads the history from the start picked (`spec`; Current branch when
## `working`), the blame's caret kept on its line.
func _on_start_chosen(spec: String, working: bool) -> void:
	if not has_history():
		return
	var start: String = "" if working else spec
	if start == String(_request["start"]):
		return
	var line: int = -1
	if _blame_view.cursor >= 0:
		var shown: Dictionary = _blame_view.line(_blame_view.cursor)
		line = maxi(int(shown.get("new", 0)), int(shown.get("old", 0))) - 1
	open(shown_path(), start, "" if working else _picker.chosen_name(), line)


func start_picker() -> ComparePicker:
	return _picker


func start_chip() -> Button:
	return _start


func _apply_theme() -> void:
	_left.custom_minimum_size.x = float(get_theme_constant(&"min_left_width", &"Panes"))
	_update_bar()


# --- Keys and menus -------------------------------------------------------------

## Right in the versions moves into the blame.
func _on_list_key(event: InputEvent) -> void:
	if event.is_action_pressed("ui_right", false, true) and _blame_view.row_count() > 0:
		_blame_view.grab_focus()
		if _blame_view.cursor < 0:
			_blame_view.select_only(0)
		_list.accept_event()


## Focuses the versions (the blame when they are hidden).
func focus_files() -> void:
	if _left.visible:
		_list.grab_focus()
	else:
		_blame_view.grab_focus()


# --- For the shell and tests ----------------------------------------------------

## The split between the versions and the details (its offset is the
## shared left-pane width).
func files_split() -> HSplitContainer:
	return _split


## The details over the diff (its offset is the details' height, shared
## with History).
func details_split() -> VSplitContainer:
	return _details


func left_pane() -> Control:
	return _left


func version_list() -> FileHistoryList:
	return _list


## The focused commit's details, else the selected version's (hidden for
## the uncommitted changes).
func details_header() -> CommitHeader:
	return _details_header


## The bar's path, its "as of …" chip and its commit count.
func path_label() -> PathLabel:
	return _path


func start_text() -> String:
	return _start.text if _start.visible else ""


## Whether the versions are still being read.
func is_loading() -> bool:
	return has_history() and bool(_info.get("loading", true))


## What the filter's field says of its matches, or "".
func filter_count_text() -> String:
	return _filter.count_text()


## The message or empty state shown instead of versions (an error, no
## commits), or "".
func message_text() -> String:
	if _empty.visible:
		return _empty.title()
	return _message.text if _message.visible else ""


func loading_indicator() -> LoadingIndicator:
	return _loading


func version_menu() -> ActionMenu:
	return _version_menu


## The field that filters the versions.
func filter_field() -> FilterField:
	return _filter


## The bar's options button (rows and the blame's options), its popover and
## its badge (the blame options on).
func options_button() -> Button:
	return _options


func options_popover() -> OptionsPopover:
	return _popover


func options_badge() -> CountBadge:
	return _badge


## The blame: its lines, its counts on the bar, the message
## shown instead of lines (or ""), the menus.
func blame_view() -> BlameView:
	return _blame_view


func blame_status_text() -> String:
	return _blame_status.text


func blame_message_text() -> String:
	if _blame_empty.visible:
		return _blame_empty.title()
	return _blame_message.text if _blame_message.visible else ""


func blame_menu() -> ActionMenu:
	return _blame_menu
