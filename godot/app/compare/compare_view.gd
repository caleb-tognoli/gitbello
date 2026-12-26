class_name CompareView
extends VBoxContainer
## Compare (laid out like History): two states of a
## worktree's repository. A bar on top with the left side (the base) ⇄ the
## right side, the commits only on each side and, at the right, the recent
## comparisons. Below, like History: the comparison's commits on the left
## (All changes, then each side's own commits) and, on the right, the
## selected commit's details over its files beside the diff of the selected
## file. Diffs read left → right and are read-only. The files are what the
## right side changed since the fork; when the left side has commits of its
## own, the Include pill on their section switches All changes to the full
## difference. Several commits
## can be cherry-picked; a file's menu restores it from either side (with
## Undo). All changes, the selected commits or a file save as a patch.
## Each side is a chip that opens a `ComparePicker`. A working-copy
## side follows the files; ref sides follow the refs. With the current
## branch on the left, Merge… in the bar merges the right side into it.
## The bar's Changes | Versions switch compares two versions of a branch
## instead (Versions mode, docs/COMPARE.md): the commits paired one by one,
## an edited commit's files showing how its patch changed.
## In All files mode (the files header's menu or the palette, saved) a
## `DiffStream` shows every file of what is selected (All changes, a commit,
## a Versions pair) in one scroll instead of the selected file's diff; the
## list and the scroll follow each other as in History.

## Every Compare view, so switching All files mode reaches them all.
const GROUP: StringName = &"compare_view"

## The user closed the comparison.
signal closed()
## A ref chip was clicked: show the menu of `label` (`RefChip.ref_target`)
## at `at_position` (screen), over the popup `over` (or null).
signal label_menu_requested(label: Dictionary, at_position: Vector2, over: Window)

const FILTER_FIELD: PackedScene = preload("res://ui/filter_field/filter_field.tscn")
const LIST_HEADER: PackedScene = preload("res://ui/list_header/list_header.tscn")
const DIFF_PANEL: PackedScene = preload("res://ui/diff_view/diff_panel.tscn")
const COMMIT_HEADER: PackedScene = preload("res://app/history/commit_header.tscn")
## The commit list's context menu.
const COMMIT_MENU_ACTIONS: Array[StringName] = [&"compare.cherry_pick", &"compare.revert", &"",
	&"compare.save_patch", &"compare.copy_hash"]
## All changes' context menu.
const ALL_MENU_ACTIONS: Array[StringName] = [&"compare.save_patch"]
## Icons of the sides, by `compare_info` side kind.
const SIDE_ICONS: Dictionary[String, StringName] = {
	"branch": &"GitBranch", "remote": &"GitRemote", "tag": &"GitTag", "commit": &"GitCommit", "working": &"FileList",
}
## Characters of a side's name on its chip (the tooltip has all of it).
const MAX_CHIP_CHARS: int = 40

var session: RepoSession = null:
	set = set_session
## Shows Restore's progress and its Undo; set by the worktree view.
var feedback: Feedback = null
## Runs cherry-picks (confirmation, progress, the operation banner); set by
## the worktree view.
var ops: RepoOps = null
## Formats unix times (the history's format), for the details' date.
var date_format: Callable = Callable():
	set(value):
		date_format = value
		_details_header.date_format = value

## The request shown (`{left, right, working, mode}`), or empty.
var _request: Dictionary = {}
var _info: Dictionary = {}
## A comparison brought back at launch (`restore_state`) until it shows:
## what was selected in it, the commit the files narrowed to and the file.
var _restoring: bool = false
var _restored: Dictionary = {}
var _restore_focus: String = ""
var _restore_file: String = ""
## The request last saved among the recent comparisons.
var _recorded: Dictionary = {}

var _bar: PanelContainer = PanelContainer.new()
var _left_button: Button = Button.new()
var _swap_button: Button = Button.new()
var _right_button: Button = Button.new()
var _counts: SyncCounts = SyncCounts.new()
var _merge_button: Button = Button.new()
## Create pull request: the right side into the left one, on the host.
var _pr_button: Button = Button.new()
## Changes | Versions.
var _mode_switch: SegmentedControl = SegmentedControl.new()
var _recent_button: Button = Button.new()
var _recent: CompareRecentPopover = CompareRecentPopover.new()
## The commits | the details (the shared left-pane width).
var _split: HSplitContainer = HSplitContainer.new()
var _left: VBoxContainer = VBoxContainer.new()
var _commits: CompareCommitList = CompareCommitList.new()
var _refs_popover: RefsPopover = RefsPopover.new()
## The selected commit's details over the files and diff (as History's).
var _details: VSplitContainer = VSplitContainer.new()
var _details_header: CommitHeader = COMMIT_HEADER.instantiate() as CommitHeader
var _files_split: HSplitContainer = HSplitContainer.new()
var _files_box: VBoxContainer = VBoxContainer.new()
var _filter: FilterField = FILTER_FIELD.instantiate() as FilterField
var _header: ListHeader = LIST_HEADER.instantiate() as ListHeader
var _files: CompareFileList = CompareFileList.new()
var _message: Label = Label.new()
## Instead of files: no differences, or the filter hides them all.
var _empty: EmptyState = EmptyState.create_compact()
var _diff_panel: DiffPanel = DIFF_PANEL.instantiate() as DiffPanel
## Holds the diff panel or, in All files mode, the stream of cards.
var _diff_area: Control = Control.new()
## The diff over the view's panel (Line history).
var _panel_split: BottomSplit = BottomSplit.new()
var _stream: DiffStream = DiffStream.new()
var _header_menu: ActionMenu = ActionMenu.new()
## What the path over the diff and the cards does.
var _paths: HeaderPaths = HeaderPaths.new()
var _all_files: bool = false
## The list's selection follows the scroll (or a card's menu): it opens and
## scrolls nothing.
var _syncing: bool = false
## The stream scrolls to the list's selection: the selection stays.
var _from_list: bool = false
var _picker: ComparePicker = ComparePicker.new()
## Which side the picker is choosing: `left` or `right`.
var _picking: String = ""
var _loading: LoadingIndicator = LoadingIndicator.new()
var _menu: ActionMenu = ActionMenu.new()
var _file_menu: ActionMenu = ActionMenu.new()
var _commit_menu: ActionMenu = ActionMenu.new()
## Shown with nothing compared (Compare pinned, or opened from the ⋯
## popover): Compare with… picks the other side of the current branch.
var _blank: EmptyState = EmptyState.create_compact()


func _ready() -> void:
	theme_type_variation = &"PaneColumn"
	_build_bar()
	_split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_child(_split)
	_left.theme_type_variation = &"PaneColumn"
	_split.add_child(_left)
	_commits.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_left.add_child(_commits)
	_commits.focus_changed.connect(focus_commit)
	_commits.include_toggled.connect(func() -> void: Actions.run_action(&"compare.full_difference"))
	_commits.context_menu_requested.connect(_on_commit_context)
	_commits.refs_requested.connect(func(_row: int, at: Vector2, labels: Array) -> void:
		_refs_popover.open_at(labels, _commits.get_screen_transform() * at, _commits.search_query()))
	add_child(_refs_popover)
	_refs_popover.menu_requested.connect(label_menu_requested.emit)
	_details.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_details.dragger_visibility = SplitContainer.DRAGGER_HIDDEN_COLLAPSED
	_split.add_child(_details)
	_details_header.copy_action = &"compare.copy_hash"
	_details_header.links_parents = false
	_details_header.hide()
	_details.add_child(_details_header)
	_details_header.body_shown.connect(func(_shown: bool) -> void: _update_details_split())
	_details_header.label_menu_requested.connect(label_menu_requested.emit)
	_files_split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_details.add_child(_files_split)
	_build_files()
	_files_split.add_child(_panel_split)
	_panel_split.set_area(_diff_area)
	_diff_panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_diff_area.add_child(_diff_panel)
	_diff_area.custom_minimum_size.x = _diff_panel.get_combined_minimum_size().x
	_wire_diff()
	_build_stream()
	add_child(_picker)
	_picker.side_chosen.connect(_on_side_chosen)
	add_child(_recent)
	_recent.chosen.connect(func(recent: Dictionary) -> void:
		open(String(recent["left"]), String(recent["right"]), bool(recent["working"]), String(recent["mode"])))
	for menu: ActionMenu in [_menu, _file_menu, _commit_menu, _header_menu]:
		add_child(menu)
	_blank.size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_child(_blank)
	_apply_theme()
	_update_bar()


func _build_bar() -> void:
	_bar.theme_type_variation = &"CompareBar"
	add_child(_bar)
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"HeaderRow"
	_bar.add_child(row)
	for button: Button in [_swap_button, _recent_button]:
		button.theme_type_variation = &"ToolbarButton"
		button.focus_mode = Control.FOCUS_NONE
	_swap_button.pressed.connect(func() -> void: Actions.run_action(&"compare.swap", _swap_button))
	_recent_button.pressed.connect(func() -> void: Actions.run_action(&"compare.recent", _recent_button))
	_merge_button.theme_type_variation = &"CompareBarButton"
	_merge_button.focus_mode = Control.FOCUS_NONE
	_merge_button.pressed.connect(func() -> void: Actions.run_action(&"compare.merge", _merge_button))
	_pr_button.theme_type_variation = &"CompareBarButton"
	_pr_button.focus_mode = Control.FOCUS_NONE
	_pr_button.pressed.connect(func() -> void: Actions.run_action(&"compare.create_pr", _pr_button))
	for entry: Array in [[_left_button, "left"], [_right_button, "right"]]:
		var button: Button = entry[0]
		var which: String = entry[1]
		button.theme_type_variation = &"CompareSide"
		button.focus_mode = Control.FOCUS_NONE
		button.pressed.connect(func() -> void: pick_side(which))
		button.draw.connect(_draw_side_arrow.bind(button))
	row.add_child(_left_button)
	row.add_child(_swap_button)
	row.add_child(_right_button)
	row.add_child(_counts)
	_counts.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_counts.mouse_filter = Control.MOUSE_FILTER_PASS
	# The mode and the actions at the right.
	var spacer: Control = Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(spacer)
	_mode_switch.style = &"QuietSegmented"
	_mode_switch.add_choice("changes", null, tr("Changes"))
	_mode_switch.add_choice("versions", null, tr("Versions"))
	_mode_switch.set_value("changes")
	_mode_switch.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	for id: String in _mode_switch.ids():
		_mode_switch.choice_button(id).focus_mode = Control.FOCUS_NONE
	_mode_switch.selected.connect(func(_id: String) -> void: Actions.run_action(&"compare.versions", _mode_switch))
	row.add_child(_mode_switch)
	var divider: VSeparator = VSeparator.new()
	divider.theme_type_variation = &"HeaderDivider"
	row.add_child(divider)
	row.add_child(_merge_button)
	row.add_child(_pr_button)
	row.add_child(_recent_button)


## A side chip's ▾ at its right: it opens the picker.
func _draw_side_arrow(button: Button) -> void:
	var arrow: Texture2D = AppTheme.ARROW_DOWN
	var width: float = float(button.get_theme_constant(&"arrow_width", &"CompareSide"))
	var at: Vector2 = Vector2(button.size.x - width + (width - arrow.get_width()) * 0.5 - 2.0,
			(button.size.y - arrow.get_height()) * 0.5)
	button.draw_texture(arrow, at, Color(1, 1, 1, 0.6))


## The files' column: the filter, the count and the list.
func _build_files() -> void:
	_files_box.theme_type_variation = &"PaneColumn"
	_files_split.add_child(_files_box)
	var filter_bar: PanelContainer = PanelContainer.new()
	filter_bar.theme_type_variation = &"FilterBar"
	_filter.placeholder = tr("Filter changed files")
	filter_bar.add_child(_filter)
	_files_box.add_child(filter_bar)
	_filter.changed.connect(_on_filter)
	_filter.done.connect(func() -> void: _files.grab_focus())
	ViewOptions.add(_filter.add_options(), &"compare.tree", &"compare.all_files")
	_files_box.add_child(_header)
	_files.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_files_box.add_child(_files)
	_files.current_changed.connect(_on_file_changed)
	_files.gui_input.connect(_on_files_key)
	_files.context_menu_requested.connect(_show_file_menu)
	_files.add_child(_loading)
	_message.theme_type_variation = &"DimLabel"
	_message.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_message.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_message.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_message.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_message.hide()
	_files.add_child(_message)
	_files.add_child(_empty)


func _wire_diff() -> void:
	_diff_panel.set_source(func(start: int, count: int, columns: Vector2i) -> Array:
		return session.compare_diff_lines(start, count, columns) if session != null else [])
	_diff_panel.set_image_source(func(side: String) -> Dictionary:
		return session.image_side("compare", side) if session != null else {})
	_diff_panel.set_markdown_source(func(start: int, count: int) -> Array:
		return session.markdown_blocks("compare", start, count) if session != null else [],
		func(index: int) -> Dictionary:
			return session.markdown_image("compare", index) if session != null else {},
		func(gap: int, how: String) -> void:
			if session != null:
				session.expand_markdown("compare", gap, how))
	_diff_panel.file_link_requested.connect(func(path: String) -> void:
		if session != null and not DiffPanel.show_linked_file(_files, session.toplevel(), path):
			if feedback != null and feedback.toasts != null:
				feedback.toasts.show_toast("Cannot open the file", path))
	_diff_panel.set_split_source(func(start: int, count: int, columns: Vector2i) -> Array:
		return session.diff_split_rows("compare", start, count, columns) if session != null else [])
	_diff_panel.set_minimap_sources(
		func(split: bool, first: int, rows: int, columns: int, row_px: int, char_px: int,
				palette: PackedColorArray) -> PackedByteArray:
			if session == null:
				return PackedByteArray()
			return session.diff_minimap_tile("compare", split, first, rows, columns, row_px, char_px, palette),
		func(split: bool, buckets: int) -> PackedByteArray:
			return session.diff_overview("compare", split, buckets, true) if session != null else PackedByteArray(),
		func(split: bool, row: float) -> float:
			return session.diff_strip_position("compare", split, row, true) if session != null else 0.0,
		func(split: bool, fraction: float) -> Dictionary:
			return session.diff_strip_target("compare", split, fraction, true) if session != null else {})
	_diff_panel.set_change_source(func(split: bool, from_row: int, forward: bool) -> int:
		return session.diff_change_row("compare", split, from_row, forward) if session != null else -1)
	_diff_panel.set_moved_source(func(split: bool, row: int, side: int) -> Dictionary:
		return session.diff_moved_target("compare", split, row, side) if session != null else {})
	_diff_panel.view().enable_find(func() -> RepoSession: return session, "compare")
	_diff_panel.load_full_requested.connect(func() -> void:
		session.select_compare_file(String(session.compare_diff_info().get("path", "")), true))
	_diff_panel.expand_requested.connect(func(gap: int, how: String) -> void:
		session.expand_diff("compare", gap, how))
	_diff_panel.whole_file_requested.connect(func(whole: bool) -> void:
		session.show_whole_diff("compare", whole))
	_diff_panel.whitespace_shown_requested.connect(func() -> void: session.show_whitespace("compare"))
	_diff_panel.view().gui_input.connect(_on_diff_key)
	_diff_panel.view().context_menu_requested.connect(_show_diff_menu)
	_diff_panel.open_side_requested.connect(func(side: String) -> void:
		if session != null:
			OpenWith.open_side(self, "compare", side))
	_diff_panel.clear("No file selected")


## All files mode's stream, in the diff's place, and the files header's menu.
func _build_stream() -> void:
	add_to_group(GROUP)
	_stream.name = "DiffStream"
	_stream.host = "compare"
	_stream.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_stream.hide()
	_diff_area.add_child(_stream)
	_stream.top_changed.connect(_on_stream_top)
	_stream.entries_read.connect(func(fresh: bool) -> void:
		if fresh:
			_show_selection_in_stream()
		elif session != null and session.compare_row_count() != _files.row_count():
			# Find or F7 opened a Folded files group: the list opens it too.
			_syncing = true
			_files.reload()
			_syncing = false)
	_stream.group_toggle_requested.connect(_on_stream_group)
	_stream.header_menu_requested.connect(_on_card_menu)
	_stream.diff_menu_requested.connect(func(_panel: DiffPanel, at: Vector2) -> void: _menu.open(Menus.diff(), at))
	_stream.left_requested.connect(func() -> void: _files.grab_focus())
	_stream.file_link_requested.connect(func(path: String) -> void:
		if session != null and not DiffPanel.show_linked_file(_files, session.toplevel(), path):
			if feedback != null and feedback.toasts != null:
				feedback.toasts.show_toast("Cannot open the file", path))
	_header.context_menu_requested.connect(func(at: Vector2) -> void:
		_header_menu.open(Menus.compare_files_header(), at))
	add_child(_paths)
	_paths.list = file_list
	_paths.select_card = _select_card_file
	_paths.open_file_menu = _open_file_menu
	_paths.open_folder_menu = func(folder: String, at: Vector2) -> void:
		_open_folder_menu(folder, session.files_page_paths(_files.tree_list(), {"under": folder}), at)
	_paths.add_panel(_diff_panel)
	_paths.add_stream(_stream)
	set_all_files(Core.compare_all_files())


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _loading.get_parent() == null:
		_loading.free()
		_empty.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_filter.placeholder = tr("Filter changed files")
		_update_bar()
		if session != null:
			_on_compare_changed()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.compare_changed.disconnect(_on_compare_changed)
		session.compare_diff_changed.disconnect(_on_diff_changed)
		session.folded_changed.disconnect(_on_folded_changed)
		session.file_tree_changed.disconnect(_on_tree_changed)
	session = value
	_files.session = session
	_commits.session = session
	_details_header.session = session
	_picker.session = session
	_stream.session = session
	_request = {}
	if session != null:
		session.compare_changed.connect(_on_compare_changed)
		session.compare_diff_changed.connect(_on_diff_changed)
		session.folded_changed.connect(_on_folded_changed)
		session.file_tree_changed.connect(_on_tree_changed)
		if _all_files:
			session.set_stream("compare", true)
			_stream.reload()


# --- All files mode -------------------------------------------------------------

## Shows every file of the selection in one scroll (`on`), or the selected
## file's diff. Saving is the action's.
func set_all_files(on: bool) -> void:
	_all_files = on
	_diff_panel.visible = not on
	_stream.visible = on
	if session == null:
		return
	session.set_stream("compare", on)
	if on:
		_stream.reload()
		return
	var path: String = current_file()
	if not path.is_empty() and has_comparison():
		session.select_compare_file(path, false)
		_on_diff_changed()
	elif _files.is_header_row(_files.cursor):
		_diff_panel.show_files_of(_files)


func all_files() -> bool:
	return _all_files


## The stream of cards (All files mode).
func stream() -> DiffStream:
	return _stream


## The diff the diff actions act on: in All files mode the focused card
## (null on a group row), else the panel.
func shown_diff_panel() -> DiffPanel:
	return _stream.focused_panel() if _all_files else _diff_panel


## The session slot of `shown_diff_panel()`: a card's, or `compare`.
func shown_slot() -> String:
	if not _all_files:
		return "compare"
	var panel: DiffPanel = _stream.focused_panel()
	return _stream.slot_of(panel) if panel != null else ""


## The view of `shown_diff_panel()`, or null.
func shown_view() -> DiffView:
	var panel: DiffPanel = shown_diff_panel()
	return panel.view() if panel != null else null


## The file the diff actions act on: the focused card's in All files mode,
## else the list's selected file.
func shown_file() -> String:
	if not _all_files:
		return current_file()
	var panel: DiffPanel = _stream.focused_panel()
	return panel.shown_path() if panel != null else ""


## The files header's menu.
func files_header_menu() -> ActionMenu:
	return _header_menu


## The list's selection in the stream: its card (opened) or group row at
## the top.
func _show_selection_in_stream() -> void:
	var cursor: int = _files.cursor
	if cursor < 0 or session == null:
		return
	_from_list = true
	if _files.is_group_row(cursor):
		_stream.selected_file = -1
		_stream.scroll_to_entry(_stream.group_entry(_files.group_name(cursor)))
	elif _files.is_folder_row(cursor):
		# A folder: its first file's card, as the tree orders the cards.
		var first: int = _stream.file_of_path(_files.first_path_of(cursor))
		_stream.selected_file = first
		_stream.scroll_to_entry(_stream.entry_of_file(first))
	else:
		var file: int = _stream.file_of_path(_files.path_at(cursor))
		_stream.selected_file = file
		var index: int = _stream.entry_of_file(file)
		if index >= 0 and bool(_stream.entry(index).get("collapsed", false)):
			session.set_stream_collapsed("compare", session.stream_generation("compare"), file, false)
		_stream.scroll_to_entry(index)
	_from_list = false


## Scrolling moved another card (or group row) under the sticky header:
## the list selects it.
func _on_stream_top(index: int) -> void:
	if not _all_files or _from_list or session == null:
		return
	var data: Dictionary = _stream.entry(index)
	var row: int = -1
	_stream.selected_file = int(data.get("file", -1))
	if String(data.get("kind", "")) == "file":
		row = _files.shown_row_of(String(data["path"]))
	elif not data.is_empty():
		row = _files.group_row(String(data["name"]))
	if row < 0 or row == _files.cursor:
		return
	_syncing = true
	_files.select_only(row)
	_files.scroll_to_row(row)
	_syncing = false


## A group row in the stream was clicked: the list opens or closes it.
func _on_stream_group(group: String, opened: bool) -> void:
	var row: int = _files.group_row(group)
	if row < 0:
		return
	_syncing = true
	_files.set_group_open(row, opened)
	_syncing = false


## A card's header menu: the file's menu, its row selected in the list.
func _on_card_menu(_file: int, path: String, at: Vector2) -> void:
	_select_card_file(path)
	if not bool(_files.row(_files.cursor).get("message", false)):
		_open_file_menu(at)


## Selects a card's file in the list (without moving the stream), the closed
## folders over it opened.
func _select_card_file(path: String) -> void:
	_stream.selected_file = _stream.file_of_path(path)
	var row: int = _files.shown_row_of(path)
	if row < 0 or (row == _files.cursor and not _files.is_folder_row(row)):
		return
	_syncing = true
	if _files.is_folder_row(row):
		_files.reveal_file(path)
	else:
		_files.select_only(row)
	_syncing = false


# --- Opening and closing --------------------------------------------------------

## Opens a comparison of `left` with `right` (or the working copy when
## `working`); `mode` is `fork`, `exact` or "" for the default (since the
## fork); `filter` starts the file filter with a path.
func open(left: String, right: String, working: bool, mode: String = "", filter: String = "") -> void:
	if session == null:
		return
	var request: Dictionary = {"left": left, "right": "" if working else right, "working": working, "mode": mode}
	# Clearing the field must not filter (and select in) the comparison
	# being replaced.
	_request = {}
	_filter.set_text("")
	_request = request
	_info = {}
	_files.show_files(0)
	_commits.show_commits({}, "", "", "")
	_details_header.hide()
	_diff_panel.clear("No file selected")
	session.open_compare(left, right, working, mode)
	_update_blank()
	if not filter.is_empty():
		_filter.set_text(filter)
	_on_compare_changed()


func has_comparison() -> bool:
	return not _request.is_empty()


## The comparison shown: `{left, right, working, mode}`, or empty.
func shown_request() -> Dictionary:
	return _request.duplicate()


func close() -> void:
	reset()
	closed.emit()


## Ends the comparison and shows the empty state; the view stays open.
func reset() -> void:
	if session != null:
		session.close_compare()
	_request = {}
	_info = {}
	_restoring = false
	_files.show_files(0)
	_commits.show_commits({}, "", "", "")
	_update_blank()


## What a restart brings back (text values): the comparison, its file filter,
## the commit the files are narrowed to and the file selected; empty without
## a comparison.
func saved_state() -> Dictionary:
	if _request.is_empty():
		return {}
	if _restoring:
		# Not shown yet: what it was asked to bring back.
		return _restored.duplicate()
	return {"left": String(_request["left"]), "right": String(_request["right"]),
		"working": str(bool(_request["working"])), "mode": String(_request["mode"]), "filter": _filter.text(),
		"focus": focused_commit(), "file": current_file()}


## Opens the comparison `state` describes (`saved_state`) and, once it
## loads, selects its commit and file (else the first file). A side git no
## longer knows leaves the empty state.
func restore_state(state: Dictionary) -> void:
	var left: String = String(state.get("left", ""))
	var working: bool = String(state.get("working", "")) == "true"
	if session == null or left.is_empty():
		return
	_restored = state.duplicate()
	_restoring = true
	_restore_focus = String(state.get("focus", ""))
	_restore_file = String(state.get("file", ""))
	open(left, String(state.get("right", "")), working, String(state.get("mode", "")),
			String(state.get("filter", "")))


## What tells the comparison, commit and file on screen from others (Back).
func place_key() -> String:
	var saved: Dictionary = saved_state()
	if saved.is_empty():
		return ""
	# One a restart brought back lacks what was empty.
	var parts: PackedStringArray = PackedStringArray()
	for id: String in ["left", "right", "working", "mode", "filter", "focus", "file"]:
		parts.append(String(saved.get(id, "")))
	return "|".join(parts)


## Whether what `show_place` or a restart brings back is still loading.
func is_restoring() -> bool:
	return _restoring


## Shows `state` (`saved_state`) again; a comparison still open keeps what
## it read.
func show_place(state: Dictionary) -> void:
	if session == null or state.is_empty():
		return
	var now: Dictionary = saved_state()
	for id: String in ["left", "right", "working", "mode", "filter"]:
		if String(now.get(id, "")) != String(state.get(id, "")):
			restore_state(state)
			return
	var file: String = String(state.get("file", ""))
	if String(state.get("focus", "")) != focused_commit():
		_restored = state.duplicate()
		_restoring = true
		_restore_focus = ""
		_restore_file = file
		focus_commit(String(state.get("focus", "")))
		return
	var row: int = _files.shown_row_of(file)
	if row >= 0 and row != _files.cursor:
		_files.select_only(row)
		_files.scroll_to_row(row)


## Whether the sides can swap: not while the working copy is a side (it is
## always on the right).
func can_swap() -> bool:
	return has_comparison() and not bool(_request.get("working", false))


func swap() -> void:
	if not can_swap():
		return
	open(String(_request["right"]), String(_request["left"]), false, String(_request["mode"]))


## `fork` or `exact`; since the fork only when the sides share history.
func set_mode(mode: String) -> void:
	if not has_comparison() or session == null:
		return
	if mode == "fork" and not bool(_info.get("can_fork", true)):
		return
	_request["mode"] = mode
	session.set_compare_mode(mode)
	_on_compare_changed()


func shown_mode() -> String:
	return String(_info.get("mode", _request.get("mode", "")))


## Whether the files are the full difference (asked for, or the sides share
## no history) rather than what the right side changed since the fork.
func shows_full_difference() -> bool:
	return shown_mode() == "exact"


## Switches All changes between the changes since the fork and the full
## difference (the Include pill), and selects All changes to show it.
func toggle_full_difference() -> void:
	if not can_toggle_full_difference():
		return
	var mode: String = "fork" if shows_full_difference() else "exact"
	if not focused_commit().is_empty():
		session.focus_compare_commit("")
		_files.show_files(0)
	set_mode(mode)


## Whether the full difference can be toggled: the sides share history and
## the left side has commits of its own (otherwise both give the same files).
func can_toggle_full_difference() -> bool:
	return has_comparison() and not shows_versions() and bool(_info.get("can_fork", false)) \
			and (int(_info.get("only_left", 0)) > 0 or shows_full_difference())


## Whether the comparison shows two versions of a branch, commit by commit.
func shows_versions() -> bool:
	return shown_mode() == "versions"


## Whether Changes | Versions can switch: both sides are revisions.
func can_toggle_versions() -> bool:
	return versions_reason().is_empty()


func versions_reason() -> String:
	if not has_comparison():
		return tr("No comparison open")
	if bool(_request.get("working", false)):
		return tr("The working copy is not a version")
	return ""


## Switches between the changes and the two versions' pairs (All changes
## selected).
func toggle_versions() -> void:
	if not can_toggle_versions():
		_update_bar()
		return
	var versions: bool = shows_versions()
	if not focused_commit().is_empty():
		session.focus_compare_commit("")
		_files.show_files(0)
	set_mode("" if versions else "versions")


## Whether the shown files are an edited commit's interdiff (how its patch
## changed between the versions).
func shows_interdiff() -> bool:
	return bool(_info.get("interdiff", false))


## Opens the picker of `which` side (`left` or `right`) under its chip.
func pick_side(which: String) -> void:
	if not has_comparison() or not is_visible_in_tree():
		return
	_picking = which
	var right: bool = which == "right"
	var current: String = String(_request["right"] if right else _request["left"])
	_picker.open_below(_right_button if right else _left_button, right, current, _side_name(which))


func picker() -> ComparePicker:
	return _picker


func _on_side_chosen(spec: String, working: bool) -> void:
	var versions: bool = shows_versions()
	if _picking == "left":
		var right_working: bool = bool(_request["working"])
		open(spec, String(_request["right"]), right_working, "versions" if versions and not right_working else "")
	else:
		open(String(_request["left"]), spec, working, "versions" if versions and not working else "")


## The repository's recent comparisons, newest first, without the open one.
func recent_comparisons() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	if session == null:
		return out
	for entry: Dictionary in Core.compare_recent(_repo_key()):
		if String(entry["left"]) != String(_request.get("left", "")) \
				or bool(entry["working"]) != bool(_request.get("working", false)) \
				or (not bool(entry["working"]) and String(entry["right"]) != String(_request.get("right", ""))):
			out.append(entry)
	return out


## Opens the recent comparisons under the bar's Recent button.
func show_recent() -> void:
	if not has_comparison() or not is_visible_in_tree():
		return
	_recent.open_below(_recent_button, recent_comparisons())


func recent_popover() -> CompareRecentPopover:
	return _recent


## Recent comparisons are kept per repository, under its main worktree.
func _repo_key() -> String:
	var main: String = session.main_worktree()
	return main if not main.is_empty() else session.toplevel()


# --- State ----------------------------------------------------------------------

func _on_compare_changed() -> void:
	if session == null or _request.is_empty():
		return
	_info = session.compare_info()
	_update_bar()
	var state: String = String(_info.get("state", "none"))
	_message.hide()
	_empty.hide()
	match state:
		"loading":
			_loading.show_loading(true, tr("Comparing…"))
			_header.set_text("")
			_header.show_counts(0, 0)
		"error":
			if _restoring:
				# Restored at launch, but a side is gone: the empty state.
				reset()
				return
			_loading.hide_loading()
			_files.show_files(0)
			_commits.show_commits({}, "", "", "")
			_details_header.hide()
			_header.set_text("")
			_header.show_counts(0, 0)
			_message.text = _error_text(_info.get("error", {}))
			_message.show()
			_diff_panel.clear("")
		"ready":
			if _restoring and not _restore_focus.is_empty():
				var focus: String = _restore_focus
				_restore_focus = ""
				if focus != focused_commit() and session.compare_commit_index(focus) >= 0:
					focus_commit(focus)
					return
			_remember()
			_commits.show_commits(_info, _side_name("left"), _side_name("right"), focused_commit())
			_show_details()
			match String(_info.get("focus_state", "none")):
				"loading":
					_loading.show_loading(true, tr("Loading commit…"))
					_files.show_files(0)
					_header.set_text("")
					_header.show_counts(0, 0)
					return
				"error":
					if _restoring:
						# The restored commit no longer reads: All changes.
						_restoring = false
						focus_commit("")
						return
					_loading.hide_loading()
					_files.show_files(0)
					_message.text = tr("Could not compare: %s") % String(
							(_info.get("focus_error", {}) as Dictionary).get("stderr", ""))
					_message.show()
					return
			if bool(_info.get("reloading", false)):
				_loading.show_loading(false, tr("Updating…"))
			else:
				_loading.hide_loading()
			_show_files()


## Saves the comparison among the repository's recent ones once it loaded.
func _remember() -> void:
	if _recorded == _request:
		return
	_recorded = _request.duplicate()
	# Commit sides keep their subjects, to list them by name.
	var names: PackedStringArray = PackedStringArray()
	for which: String in ["left", "right"]:
		var side_name: String = _side_name(which)
		names.append("" if side_name == String(_request[which]) else side_name)
	var error: String = Core.add_compare_recent(_repo_key(), String(_request["left"]), String(_request["right"]),
			bool(_request["working"]), String(_request["mode"]), names[0], names[1])
	if not error.is_empty():
		push_warning(error)


## Folded files changed: the files fold another way.
func _on_folded_changed() -> void:
	if not _info.is_empty() and int(_info.get("shown_count", 0)) > 0:
		_show_files()


## The files turned into a tree or a list.
func _on_tree_changed(list: String) -> void:
	if list == "compare" and not _info.is_empty():
		_files.reload()


func _show_files() -> void:
	var total: int = int(_info.get("file_count", 0))
	var shown: int = int(_info.get("shown_count", 0))
	var text: String = ListHeader.count_text(total, "changed file")
	if shown != total:
		text = tr("%d of %s") % [shown, text]
	_header.set_text(text)
	_header.show_counts(int(_info.get("additions", 0)), int(_info.get("deletions", 0)))
	var keep: String = _files.path_at(_files.cursor)
	if _restoring:
		keep = _restore_file
		_restore_file = ""
		_restoring = false
	if keep.is_empty():
		keep = String(session.compare_diff_info().get("path", ""))
	_files.show_files(shown, keep)
	if _files.cursor < 0 and shown > 0:
		_files.select_only(maxi(_files.first_file_row(), 0))
	if total == 0:
		if focused_commit().is_empty():
			_empty.show_compact(&"GitCompare", "No differences")
		else:
			_empty.show_compact(&"FileList", "No changed files")
		_empty.show()
		_diff_panel.blank()
	elif shown == 0:
		_empty.show_no_match(func() -> void: _filter.clear_filters())
		_empty.show()
		_diff_panel.blank()
	else:
		_empty.hide()


## The focused commit's details over the files (as History shows them);
## nothing for All changes.
func _show_details() -> void:
	var details: Dictionary = session.compare_focus_details() if not focused_commit().is_empty() else {}
	if details.is_empty() or not String(details.get("oid", "")).begins_with(focused_commit()):
		_details_header.hide()
	else:
		_details_header.show_info(details)
		_details_header.show()
	_update_details_split()


## The details can only be resized while they have a message body.
func _update_details_split() -> void:
	_details.collapsed = not _details_header.visible or not _details_header.has_body()


## What a failed comparison says.
func _error_text(error: Dictionary) -> String:
	if String(error.get("kind", "")) == "unknown_revision":
		return tr("Unknown revision: %s") % _unknown_side()
	return tr("Could not compare: %s") % String(error.get("stderr", error.get("message", "")))


## The side git did not know, as asked.
func _unknown_side() -> String:
	var stderr: String = String((_info.get("error", {}) as Dictionary).get("stderr", ""))
	for side: String in [String(_request.get("left", "")), String(_request.get("right", ""))]:
		if not side.is_empty() and stderr.contains("`%s`" % side.strip_edges()):
			return side
	return String(_request.get("left", ""))


func _on_filter() -> void:
	if session == null or not has_comparison():
		return
	session.set_compare_filter(_filter.text())
	_info = session.compare_info()
	if String(_info.get("state", "")) == "ready" and String(_info.get("focus_state", "none")) in ["none", "ready"]:
		_message.hide()
		_empty.hide()
		_show_files()


func _on_file_changed(path: String) -> void:
	if session == null:
		return
	if _all_files:
		if not _syncing:
			_show_selection_in_stream()
		return
	if path.is_empty():
		session.clear_compare_diff()
		if _files.is_header_row(_files.cursor):
			_diff_panel.show_files_of(_files)
		return
	session.select_compare_file(path, false)
	_on_diff_changed()


func _on_diff_changed() -> void:
	if session == null:
		return
	var info: Dictionary = session.compare_diff_info()
	if String(info.get("state", "none")) == "none":
		return
	_diff_panel.show_info(info)


func retry() -> void:
	if session == null or not has_comparison():
		return
	if String(_info.get("state", "")) == "error":
		session.reload_compare()
		_on_compare_changed()
	elif _all_files:
		var card: DiffPanel = _stream.focused_panel()
		if card != null and card.can_retry():
			session.stream_load_full("compare", session.stream_generation("compare"), _stream.file_of(card))
	elif _diff_panel.can_retry():
		session.select_compare_file(String(session.compare_diff_info().get("path", "")), false)
		_on_diff_changed()


# --- Commits --------------------------------------------------------------------

## The commit the files are narrowed to, or "".
func focused_commit() -> String:
	return String(_info.get("focus", ""))


## Narrows the files to commit `oid`'s own ("" for all of them), and
## selects it in the list.
func focus_commit(oid: String) -> void:
	if session == null or not has_comparison() or oid == focused_commit():
		return
	session.focus_compare_commit(oid)
	_files.show_files(0)
	_on_compare_changed()


## The selected commits, oldest first.
func selected_commits() -> Array[Dictionary]:
	return _commits.selected_commits()


## Whether the selected commits can be cherry-picked onto HEAD: none of
## them already there, a merge commit only alone, nothing in progress.
func can_cherry_pick() -> bool:
	var commits: Array[Dictionary] = selected_commits()
	if commits.is_empty() or session == null or not session.operation().is_empty():
		return false
	for commit: Dictionary in commits:
		if bool(commit["in_head"]) or (commits.size() > 1 and int(commit["parents"]) > 1):
			return false
	return true


func cherry_pick_reason() -> String:
	var commits: Array[Dictionary] = selected_commits()
	if commits.is_empty():
		return tr("Select commits")
	if session != null and not session.operation().is_empty():
		return tr("Finish the operation in progress first")
	for commit: Dictionary in commits:
		if bool(commit["in_head"]):
			return tr("%s is already in the current branch") % ("“%s”" % String(commit["subject"]))
		if commits.size() > 1 and int(commit["parents"]) > 1:
			return tr("Cherry-pick a merge commit alone")
	return ""


func cherry_pick() -> void:
	if not can_cherry_pick() or ops == null:
		return
	var commits: Array[Dictionary] = selected_commits()
	if commits.size() == 1:
		ops.cherry_pick(String(commits[0]["oid"]), String(commits[0]["subject"]))
		return
	var oids: PackedStringArray = PackedStringArray()
	for commit: Dictionary in commits:
		oids.append(String(commit["oid"]))
	ops.cherry_pick_commits(oids)


## Whether the selected commits can be reverted on HEAD: all of them in
## it, a merge commit only alone, nothing in progress.
func can_revert() -> bool:
	return session != null and revert_reason().is_empty()


func revert_reason() -> String:
	var commits: Array[Dictionary] = selected_commits()
	if commits.is_empty():
		return tr("Select commits")
	if session != null and not session.operation().is_empty():
		return tr("Finish the operation in progress first")
	for commit: Dictionary in commits:
		if not bool(commit["in_head"]):
			var here: String = session.current_branch() if session != null else ""
			return tr("%s is not in %s") % [ShortHash.subject(String(commit["subject"]), String(commit["oid"])),
					here if not here.is_empty() else "HEAD"]
		if commits.size() > 1 and int(commit["parents"]) > 1:
			return tr("Revert a merge commit alone")
	return ""


## Reverts the selected commits on HEAD after asking, newest first.
func revert() -> void:
	if not can_revert() or ops == null:
		return
	var commits: Array[Dictionary] = selected_commits()
	if commits.size() == 1:
		ops.revert(String(commits[0]["oid"]), String(commits[0]["subject"]))
		return
	var oids: PackedStringArray = PackedStringArray()
	for commit: Dictionary in commits:
		oids.append(String(commit["oid"]))
	ops.revert_commits(oids)


## A right-click on a ref chip is that ref's menu; elsewhere the commits'.
func _on_commit_context(row: int, at_position: Vector2) -> void:
	var label: Dictionary = _commits.label_at(row, at_position)
	if not label.is_empty():
		label_menu_requested.emit(label, _commits.get_screen_position() + at_position, null)
		return
	if _commits.kind_at(row) == "all":
		_show_actions(_commit_menu, ALL_MENU_ACTIONS, _commits.get_screen_position() + at_position, {})
		return
	if _commits.kind_at(row) != "commit":
		return
	var onto: String = session.current_branch() if session != null else ""
	_show_actions(_commit_menu, COMMIT_MENU_ACTIONS, _commits.get_screen_position() + at_position, {
		&"compare.cherry_pick": tr("Cherry-pick onto %s") % (onto if not onto.is_empty() else "HEAD"),
		&"compare.revert": tr("Revert on %s") % (onto if not onto.is_empty() else "HEAD"),
	})


# --- Files ----------------------------------------------------------------------

## The file under the cursor in the list, or "".
func current_file() -> String:
	return _files.path_at(_files.cursor)


## What the file actions act on: the file under the cursor, or a folder's
## files.
func current_files() -> PackedStringArray:
	if FolderTarget.is_set():
		return FolderTarget.files
	if _files.is_folder_row(_files.cursor):
		return _files.folder_paths(_files.cursor)
	var path: String = current_file()
	return PackedStringArray([path]) if not path.is_empty() else PackedStringArray()


## The version of the files on the right, for Search in ▸: `{oid, subject}` as
## Search keeps it (a branch or tag by its full name, so it is followed), `{}`
## for the working copy.
func search_scope() -> Dictionary:
	var from: Dictionary = file_history_start()
	if String(from["start"]).is_empty():
		return {}
	var asked: String = String(_request.get("right", ""))
	if focused_commit().is_empty() and session != null:
		for ref: Dictionary in session.branch_refs():
			if asked in [String(ref["short_name"]), String(ref["name"])]:
				return {"oid": String(ref["name"]), "subject": String(ref["short_name"])}
		for tag: Dictionary in session.tags():
			var full: String = VersionButton.TAGS + String(tag["name"])
			if asked in [String(tag["name"]), full]:
				return {"oid": full, "subject": String(tag["name"])}
	return {"oid": String(from["start"]), "subject": String(from["start_name"])}


## Where the current file's history is read from: `{start, start_name}`,
## the commit the files are narrowed to, else the right side ("" for the
## working copy: HEAD).
func file_history_start() -> Dictionary:
	if not focused_commit().is_empty():
		return {"start": focused_commit(), "start_name": _details_header.summary_text()}
	if bool(_request.get("working", false)):
		return {"start": "", "start_name": ""}
	var side: Dictionary = _info.get("right", {})
	return {"start": String(side.get("oid", _request.get("right", ""))), "start_name": _side_name("right")}


## The commit of the left side, or "".
func left_oid() -> String:
	var side: Dictionary = _info.get("left", {})
	return String(side.get("oid", ""))


## Whether the current file can be restored from `which` side (`left` or
## `right`): not from the working copy.
func can_restore(which: String) -> bool:
	if session == null or not has_comparison() or current_files().is_empty():
		return false
	if String(_info.get("state", "")) != "ready" or shows_interdiff():
		return false
	return which == "left" or focused_commit() != "" or not bool(_request.get("working", false))


## Writes the current file as `which` side has it into the working copy,
## with Undo in the toast.
func restore(which: String) -> void:
	if can_restore(which):
		ops.when_clear("files", current_files(), _restore.bind(which, current_files()))


func _restore(which: String, paths: PackedStringArray) -> void:
	var job: int = session.restore_compare_files(paths, which)
	var done: String = tr("Restored %s from %s") % [paths[0].get_file(), restore_side_name(which)] if paths.size() == 1 \
			else tr("Restored %d files from %s") % [paths.size(), restore_side_name(which)]
	if feedback != null:
		feedback.track(session, job, "Restoring", done,
				null, Callable(), func() -> void:
					if session.can_undo_discard():
						ops.when_clear("undo_discard", PackedStringArray(), session.undo_discard))


## What Restore names a side: a narrowed commit's sides are its parent and
## itself.
func restore_side_name(which: String) -> String:
	if focused_commit().is_empty():
		return _side_name(which)
	return tr("the parent commit") if which == "left" else tr("this commit")


func _show_file_menu(row: int, at_position: Vector2) -> void:
	var data: Dictionary = _files.row(row)
	if bool(data.get("message", false)):
		return
	if FoldingFileList.is_group(data):
		_show_actions(_file_menu, Menus.folded_group(), _files.get_screen_position() + at_position, {})
		return
	if FoldingFileList.is_folder(data):
		_open_folder_menu(String(data["path"]), _files.folder_paths(row), _files.get_screen_position() + at_position)
		return
	_open_file_menu(_files.get_screen_position() + at_position)


## The current file's menu at `at` (screen).
func _open_file_menu(at: Vector2) -> void:
	_show_actions(_file_menu, Menus.file_at_commit([&"folded.fold_file", &"", &"compare.save_file_patch", &"",
			&"compare.restore_left", &"compare.restore_right"]), at, _file_labels())


## The menu of `folder`, holding the files `files` of the comparison, at `at`
## (screen).
func _open_folder_menu(folder: String, files: PackedStringArray, at: Vector2) -> void:
	var ids: Array = Menus.folder([&"compare.save_file_patch", &"", &"compare.restore_left", &"compare.restore_right"])
	ids.push_front(Menus.files_title(files.size()))
	_file_menu.label_overrides.assign(_file_labels())
	_file_menu.open_in_scope(ids, at, FolderTarget.scope(folder, files))


## What the path over a diff does (tests and screenshots).
func header_paths() -> HeaderPaths:
	return _paths


## The file menu's labels of the Compare actions.
func _file_labels() -> Dictionary:
	return {
		&"compare.save_file_patch": tr("Save as patch…"),
		&"compare.restore_left": tr("Restore from %s") % restore_side_name("left"),
		&"compare.restore_right": tr("Restore from %s") % restore_side_name("right"),
	}


# --- Save as patch --------------------------------------------------------------

## Why Save as patch… cannot save the selected commits (or, with none
## selected, All changes) now, or "".
func patch_reason() -> String:
	if session == null or String(_info.get("state", "")) != "ready":
		return tr("No comparison open")
	var commits: Array[Dictionary] = selected_commits()
	if commits.is_empty():
		return tr("No differences") if int(_info.get("all_file_count", 0)) == 0 else ""
	for commit: Dictionary in commits:
		if int(commit.get("parents", 1)) > 1:
			return tr("Merge commits can't be saved as a patch")
	return ""


## Saves the selected commits as mails, oldest first, or with none
## selected All changes as a diff (`RepoOps.save_patch`).
func save_patch() -> void:
	if not patch_reason().is_empty() or ops == null:
		return
	var commits: Array[Dictionary] = selected_commits()
	var file_name: String = Core.patch_file_name("comparison", _side_name("left"), _side_name("right"))
	if commits.is_empty():
		ops.save_patch(file_name, func(out: String) -> int: return session.save_compare_patch("all", PackedStringArray(), out))
		return
	if commits.size() == 1:
		file_name = Core.patch_file_name("commit", String(commits[0]["subject"]), "")
	var oids: PackedStringArray = PackedStringArray()
	for commit: Dictionary in commits:
		oids.append(String(commit["oid"]))
	ops.save_patch(file_name, func(out: String) -> int: return session.save_commits_patch(oids, out))


## Why the current file cannot be saved as a patch, or "".
func file_patch_reason() -> String:
	if session == null or String(_info.get("state", "")) != "ready":
		return tr("No comparison open")
	if shows_interdiff():
		return tr("Shows how a patch changed")
	return tr("Select a file") if current_files().is_empty() else ""


## Saves the current file's diff (a folder's files' diffs), as the list
## shows it, as a patch.
func save_file_patch() -> void:
	if not file_patch_reason().is_empty() or ops == null:
		return
	var paths: PackedStringArray = current_files()
	var named: String = current_file() if not current_file().is_empty() else String(_files.row(_files.cursor).get("path", ""))
	if FolderTarget.is_set():
		named = FolderTarget.path.trim_suffix("/")
	ops.save_patch(Core.patch_file_name("file", named, ""),
			func(out: String) -> int: return session.save_compare_patch("file", paths, out))


## Fills `menu` with `ids` (labels from `labels` where given) and opens it.
func _show_actions(menu: ActionMenu, ids: Array, at: Vector2, labels: Dictionary) -> void:
	menu.label_overrides.assign(labels)
	menu.open(ids, at)


# --- The bar --------------------------------------------------------------------

## The empty state instead of the bar and panes while nothing is compared.
func _update_blank() -> void:
	if not is_node_ready():
		return
	var none: bool = _request.is_empty()
	_bar.visible = not none
	_split.visible = not none
	if none:
		_blank.show_compact(&"GitCompare", "Compare", "Compare with…",
				func() -> void: Actions.run_action(&"branch.compare", _blank), &"GitCompare")
	_blank.visible = none


## The empty state's button (for tests), or null while it is hidden.
func blank_state() -> EmptyState:
	return _blank


func _update_bar() -> void:
	if not is_node_ready():
		return
	_update_blank()
	_swap_button.icon = Actions.icon(&"compare.swap")
	_swap_button.disabled = not can_swap()
	_swap_button.tooltip_text = Actions.tooltip(&"compare.swap") if can_swap() \
			else tr("Working copy stays on the right")
	_recent_button.icon = Actions.icon(&"compare.recent")
	_recent_button.tooltip_text = Actions.tooltip(&"compare.recent")
	_show_side(_left_button, "left")
	_show_side(_right_button, "right")
	var loaded: bool = _info.has("left")
	var ahead: int = int(_info.get("only_right", 0))
	var behind: int = int(_info.get("only_left", 0))
	_counts.set_counts(ahead, behind)
	if shows_versions():
		_counts.tooltip_text = "\n".join([tr("%d commits in the new version") % ahead,
				tr("%d commits in the old version") % behind]) if loaded else ""
	else:
		_counts.tooltip_text = "\n".join([tr("%d commits only on %s") % [ahead, _side_name("right")],
				tr("%d commits only on %s") % [behind, _side_name("left")]]) if loaded else ""
	_update_mode_switch()
	_merge_button.visible = not shows_versions() and not merge_target().is_empty()
	_merge_button.text = tr("Merge…")
	_merge_button.icon = Actions.icon(&"compare.merge")
	_merge_button.disabled = not can_merge()
	_merge_button.tooltip_text = tr("Merge %s into %s") % [_side_name("right"), _side_name("left")] \
			if can_merge() else merge_reason()
	# Short in the bar; the tooltip says what it pushes first, or why not.
	_pr_button.visible = not shows_versions() and Actions.is_visible(&"compare.create_pr")
	if _pr_button.visible:
		var pr: Dictionary = session.pull_request(String(pull_request_sides()["branch"]),
				String(pull_request_sides()["base"]))
		_pr_button.text = tr("Merge request") if String(pr.get("host", "")) == "GitLab" else tr("Pull request")
		_pr_button.icon = Actions.icon(&"compare.create_pr")
		_pr_button.disabled = not Actions.is_enabled(&"compare.create_pr")
		_pr_button.tooltip_text = Actions.tooltip(&"compare.create_pr")


## Changes | Versions: the shown mode, Versions greyed for the working copy.
func _update_mode_switch() -> void:
	if _mode_switch.ids().is_empty():
		return
	_mode_switch.choice_button("changes").text = tr("Changes")
	_mode_switch.choice_button("versions").text = tr("Versions")
	_mode_switch.set_value("versions" if shows_versions() else "changes")
	var can_versions: bool = can_toggle_versions()
	_mode_switch.choice_button("versions").disabled = not can_versions and not shows_versions()
	_mode_switch.choice_button("changes").tooltip_text = tr("What the right side changed")
	_mode_switch.choice_button("versions").tooltip_text = Actions.tooltip(&"compare.versions") \
			if can_versions else versions_reason()


## What Merge… merges into the current branch: `{target, shown}` (a full
## ref name or a commit, and its name) when the left side is the checked-out
## branch and the right side a branch, tag or commit; else empty.
func merge_target() -> Dictionary:
	if session == null or String(_info.get("state", "")) != "ready" or bool(_request.get("working", false)):
		return {}
	var branch: String = session.current_branch()
	var left: Dictionary = _info.get("left", {})
	if branch.is_empty() or String(left.get("kind", "")) != "branch" \
			or String(left.get("full_name", "")) != "refs/heads/" + branch:
		return {}
	var right: Dictionary = _info.get("right", {})
	var target: String = String(right.get("full_name", ""))
	if target.is_empty():
		target = String(right.get("oid", ""))
	if target.is_empty():
		return {}
	return {"target": target, "shown": _side_name("right")}


## Create pull request's sides: `{branch, base}`, the right side's branch
## (local, or remote-tracking `origin/x`) into the left side's; empty unless
## both sides are branches.
func pull_request_sides() -> Dictionary:
	if session == null or String(_info.get("state", "")) != "ready" or bool(_request.get("working", false)):
		return {}
	var names: Array[String] = []
	for which: String in ["right", "left"]:
		var full: String = String((_info.get(which, {}) as Dictionary).get("full_name", ""))
		if full.begins_with("refs/heads/"):
			names.append(full.trim_prefix("refs/heads/"))
		elif full.begins_with("refs/remotes/"):
			names.append(full.trim_prefix("refs/remotes/"))
		else:
			return {}
	return {"branch": names[0], "base": names[1]}


## Whether Merge… can open the merge dialog now: something to merge and
## nothing in progress.
func can_merge() -> bool:
	return merge_reason().is_empty()


func merge_reason() -> String:
	if merge_target().is_empty():
		return tr("Compare the current branch with another")
	if not session.operation().is_empty():
		return tr("Finish the operation in progress first")
	if int(_info.get("only_right", 0)) == 0:
		return tr("%s already has everything in %s") % [_side_name("left"), _side_name("right")]
	return ""


## The chip of `which` side: its icon and name (a commit's subject), the
## full name and commit in the tooltip.
func _show_side(button: Button, which: String) -> void:
	var side: Dictionary = _info.get(which, {})
	var kind: String = String(side.get("kind", ""))
	if kind.is_empty():
		kind = "working" if which == "right" and bool(_request.get("working", false)) else "commit"
	button.icon = AppTheme.icon(SIDE_ICONS.get(kind, &"GitCommit"))
	var label: String = _side_name(which)
	button.text = label if label.length() <= MAX_CHIP_CHARS else label.left(MAX_CHIP_CHARS - 1) + "…"
	var role: String = tr("Base (left side)") if which == "left" else tr("Compared (right side)")
	if shows_versions():
		role = tr("Old version") if which == "left" else tr("New version")
	var tip: PackedStringArray = PackedStringArray([role])
	if not String(side.get("full_name", "")).is_empty():
		tip.append(String(side["full_name"]))
	if not String(side.get("oid", "")).is_empty():
		tip.append(String(side["oid"]))
	tip.append(tr("Click to pick another side"))
	button.tooltip_text = "\n".join(tip)


## What a side is called: its short name, a commit's subject, "Working
## copy", or as asked.
func _side_name(which: String) -> String:
	var side: Dictionary = _info.get(which, {})
	if String(side.get("kind", "")) == "working" or (which == "right" and bool(_request.get("working", false))):
		return tr("Working copy")
	var label: String = String(side.get("subject", ""))
	if label.is_empty():
		label = String(side.get("name", ""))
	if label.is_empty():
		label = String(_request.get(which, ""))
	return label


func _apply_theme() -> void:
	_left.custom_minimum_size.x = float(get_theme_constant(&"min_left_width", &"Panes"))
	_files_box.custom_minimum_size.x = float(get_theme_constant(&"min_files_width", CommitDetails.THEME_TYPE))
	_update_bar()


# --- Keys and menus -------------------------------------------------------------

## Right in the file list moves into the diff (in All files mode, the
## selected file's card).
func _on_files_key(event: InputEvent) -> void:
	if _all_files:
		if event.is_action_pressed("ui_right", false, true) and not FoldingFileList.is_header(_files.row(_files.cursor)) \
				and _stream.focus_file(_stream.file_of_path(_files.path_at(_files.cursor))):
			_files.accept_event()
		return
	var view: DiffView = _diff_panel.view()
	if FoldingFileList.is_header(_files.row(_files.cursor)):
		return
	if event.is_action_pressed("ui_right", false, true) and view.row_count() > 0:
		view.grab_focus()
		if view.cursor < 0:
			view.select_only(0)
		_files.accept_event()


func _on_diff_key(event: InputEvent) -> void:
	var view: DiffView = _diff_panel.view()
	if event.is_action_pressed("ui_left", false, true) and view.h_scroll() <= 0.0:
		_files.grab_focus()
		view.accept_event()


func _show_diff_menu(_row: int, at_position: Vector2) -> void:
	_menu.open(Menus.diff(), _diff_panel.view().get_screen_position() + at_position)


## Focuses the commit list.
func focus_files() -> void:
	_commits.grab_focus()


# --- For the shell and tests ----------------------------------------------------

## The split between the commits and the details (its offset is the shared
## left-pane width).
func files_split() -> HSplitContainer:
	return _split


## The details over the files (its offset is the details' height, shared
## with History).
func details_split() -> VSplitContainer:
	return _details


## The files beside the diff (its offset is the files' width, shared with
## History).
func files_diff_split() -> HSplitContainer:
	return _files_split


func left_pane() -> Control:
	return _left


## The diff over the view's panel.
func panel_split() -> BottomSplit:
	return _panel_split


func file_list() -> CompareFileList:
	return _files


func commit_list() -> CompareCommitList:
	return _commits


## The selected commit's details (hidden for All changes).
func details_header() -> CommitHeader:
	return _details_header


func diff_panel() -> DiffPanel:
	return _diff_panel


func filter_field() -> FilterField:
	return _filter


func list_header() -> ListHeader:
	return _header


## The bar's buttons, by name: left, swap, right, merge, pull_request, recent.
func bar_button(which: String) -> BaseButton:
	return {"left": _left_button, "swap": _swap_button, "right": _right_button, "merge": _merge_button,
			"pull_request": _pr_button, "recent": _recent_button}[which]


## The bar's Changes | Versions switch.
func mode_switch() -> SegmentedControl:
	return _mode_switch


func counts() -> SyncCounts:
	return _counts


## The message or empty state shown instead of files (an error, no
## differences), or "".
func message_text() -> String:
	if _empty.visible:
		return _empty.title()
	return _message.text if _message.visible else ""


func loading_indicator() -> LoadingIndicator:
	return _loading


func file_menu() -> ActionMenu:
	return _file_menu


func commit_menu() -> ActionMenu:
	return _commit_menu
