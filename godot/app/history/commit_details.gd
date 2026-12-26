class_name CommitDetails
extends VSplitContainer
## The selected commit: its `CommitHeader`
## (summary, people, date, hash, refs and message) on top, then its files
## beside the diff of the selected file. The top part's height (this split)
## and the files' width (`files_split()`) are dragged by the user.
## In All files mode (the files header's toggle, saved) a `DiffStream`
## shows every file of the commit in one scroll instead: selecting a file
## (or a group row) scrolls its card to the top, opening it, and scrolling
## moves the selection to the card under the sticky header.

const THEME_TYPE: StringName = &"CommitDetails"
## Every commit details panel, so switching All files mode reaches them all.
const GROUP: StringName = &"commit_details"
var session: RepoSession = null:
	set = set_session
## Formats unix times (the commit list's local-time format).
var date_format: Callable = Callable():
	set(value):
		date_format = value
		if is_node_ready():
			_header.date_format = value

signal parent_requested(source: String, oid: String, origin: LinkButton)
## A ref chip was clicked: show the menu of `label` (`RefChip.ref_target`)
## at `at_position` (screen), over the popup `over` (or null).
signal label_menu_requested(label: Dictionary, at_position: Vector2, over: Window)

var _menu: ActionMenu = ActionMenu.new()
var _file_menu: ActionMenu = ActionMenu.new()
var _shown_oid: String = ""
var _requested_oid: String = ""
## The file to select instead of the first when commit `_preferred_oid`
## loads (`prefer_file`).
var _preferred_oid: String = ""
var _preferred_file: String = ""
## The row picked in commit `_kept_oid`'s files (`FoldingFileList.row_key`),
## picked again when that commit shows again (History refreshing, the
## commit clicked again); a placeholder in between keeps it.
var _kept_oid: String = ""
var _kept_key: Dictionary = {}


@onready var _files_box: VBoxContainer = %FilesBox
@onready var _split: HSplitContainer = %Split
@onready var _header: CommitHeader = %Header
@onready var _files_header: ListHeader = %FilesHeader
@onready var _files: CommitFileList = %Files
@onready var _diff_panel: DiffPanel = %CommitDiffPanel
@onready var _diff_area: Control = %DiffArea
## All files mode: the stream of cards, the files header's toggle and its
## menu.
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
## Over the file list while the selected commit loads.
var _loading: LoadingIndicator = LoadingIndicator.new()
## Over the file list of a commit without changed files (a merge, an empty
## commit).
var _files_empty: EmptyState = EmptyState.create_compact()


func _ready() -> void:
	_files.add_child(_files_empty)
	_files_empty.show_compact(&"FileList", "No changed files")
	_files.add_child(_loading)
	_header.date_format = date_format
	_header.body_shown.connect(func(shown: bool) -> void: collapsed = not shown)
	_header.label_menu_requested.connect(label_menu_requested.emit)
	_header.parent_requested.connect(func(source: String, oid: String, origin: LinkButton) -> void:
		if _shown_oid == source and _requested_oid == source:
			parent_requested.emit(source, oid, origin))
	dragger_visibility = SplitContainer.DRAGGER_HIDDEN_COLLAPSED
	_apply_theme()
	_files.current_changed.connect(_on_file_changed)
	_diff_panel.set_source(func(start: int, count: int, columns: Vector2i) -> Array:
		return session.commit_diff_lines(start, count, columns) if session != null else [])
	_diff_panel.set_image_source(func(side: String) -> Dictionary:
		return session.image_side("commit", side) if session != null else {})
	_diff_panel.set_markdown_source(func(start: int, count: int) -> Array:
		return session.markdown_blocks("commit", start, count) if session != null else [],
		func(index: int) -> Dictionary:
			return session.markdown_image("commit", index) if session != null else {},
		func(gap: int, how: String) -> void:
			if session != null:
				session.expand_markdown("commit", gap, how))
	_diff_panel.file_link_requested.connect(func(path: String) -> void:
		if session != null:
			DiffPanel.show_linked_file(_files, session.toplevel(), path))
	_diff_panel.set_split_source(func(start: int, count: int, columns: Vector2i) -> Array:
		return session.diff_split_rows("commit", start, count, columns) if session != null else [])
	_diff_panel.set_minimap_sources(
		func(split: bool, first: int, rows: int, columns: int, row_px: int, char_px: int,
				palette: PackedColorArray) -> PackedByteArray:
			if session == null:
				return PackedByteArray()
			return session.diff_minimap_tile("commit", split, first, rows, columns, row_px, char_px, palette),
		func(split: bool, buckets: int) -> PackedByteArray:
			return session.diff_overview("commit", split, buckets, true) if session != null else PackedByteArray(),
		func(split: bool, row: float) -> float:
			return session.diff_strip_position("commit", split, row, true) if session != null else 0.0,
		func(split: bool, fraction: float) -> Dictionary:
			return session.diff_strip_target("commit", split, fraction, true) if session != null else {})
	_diff_panel.set_change_source(func(split: bool, from_row: int, forward: bool) -> int:
		return session.diff_change_row("commit", split, from_row, forward) if session != null else -1)
	_diff_panel.set_moved_source(func(split: bool, row: int, side: int) -> Dictionary:
		return session.diff_moved_target("commit", split, row, side) if session != null else {})
	_diff_panel.load_full_requested.connect(func() -> void:
		session.select_commit_file(String(session.commit_diff_info().get("path", "")), true))
	_diff_panel.expand_requested.connect(func(gap: int, how: String) -> void:
		session.expand_diff("commit", gap, how))
	_diff_panel.whole_file_requested.connect(func(whole: bool) -> void:
		session.show_whole_diff("commit", whole))
	_diff_panel.whitespace_shown_requested.connect(func() -> void: session.show_whitespace("commit"))
	_files.gui_input.connect(_on_files_key)
	_diff_panel.view().gui_input.connect(_on_diff_key)
	_diff_panel.view().enable_find(func() -> RepoSession: return session, "commit")
	_diff_panel.view().context_menu_requested.connect(_show_diff_menu)
	_diff_panel.open_side_requested.connect(func(side: String) -> void:
		if session != null:
			OpenWith.open_side(self, "commit", side))
	add_child(_menu)
	_files.context_menu_requested.connect(_show_file_menu)
	add_child(_file_menu)
	_build_stream()
	add_child(_paths)
	_paths.list = file_list
	_paths.select_card = _select_card_file
	_paths.open_file_menu = _open_file_menu
	_paths.open_folder_menu = func(folder: String, at: Vector2) -> void:
		_open_folder_menu(folder, session.files_page_paths(_files.tree_list(), {"under": folder}), at)
	_paths.add_panel(_diff_panel)
	_paths.add_stream(_stream)
	show_placeholder()


func _build_stream() -> void:
	add_to_group(GROUP)
	_stream.name = "DiffStream"
	_stream.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_stream.hide()
	_diff_area.add_child(_stream)
	_diff_area.custom_minimum_size.x = _diff_panel.get_combined_minimum_size().x
	_stream.top_changed.connect(_on_stream_top)
	_stream.entries_read.connect(func(fresh: bool) -> void:
		if fresh:
			_show_selection_in_stream()
		elif session != null and session.commit_row_count() != _files.row_count():
			# Find or F7 opened a Folded files group: the list opens it too.
			_syncing = true
			_files.reload()
			_syncing = false)
	_stream.group_toggle_requested.connect(_on_stream_group)
	_stream.header_menu_requested.connect(_on_card_menu)
	_stream.diff_menu_requested.connect(func(_panel: DiffPanel, at: Vector2) -> void: _menu.open(Menus.diff(), at))
	_stream.left_requested.connect(func() -> void: _files.grab_focus())
	_stream.file_link_requested.connect(func(path: String) -> void:
		if session != null:
			DiffPanel.show_linked_file(_files, session.toplevel(), path))
	ViewOptions.add(_files_header.add_options(), &"history.files_tree", &"history.all_files")
	_files_header.context_menu_requested.connect(func(at: Vector2) -> void:
		_header_menu.open(Menus.commit_files_header(), at))
	add_child(_header_menu)
	set_all_files(Core.history_all_files())


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _loading.get_parent() == null:
		_loading.free()  # Never added: freed without ever being ready.
		_files_empty.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		if session != null:
			_on_commit_loaded()
			_on_diff_changed()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.commit_loaded.disconnect(_on_commit_loaded)
		session.commit_diff_changed.disconnect(_on_diff_changed)
		session.folded_changed.disconnect(_on_folded_changed)
		session.file_tree_changed.disconnect(_on_tree_changed)
	session = value
	_header.session = session
	show_placeholder()
	_files.session = session
	_stream.session = session
	if session != null:
		session.commit_loaded.connect(_on_commit_loaded)
		session.commit_diff_changed.connect(_on_diff_changed)
		session.folded_changed.connect(_on_folded_changed)
		session.file_tree_changed.connect(_on_tree_changed)
		if _all_files:
			session.set_stream("commit", true)
			_stream.reload()


## Shows every file of the commit in one scroll (`on`), or the selected
## file's diff. Saving is the action's.
func set_all_files(on: bool) -> void:
	_all_files = on
	_diff_panel.visible = not on
	_stream.visible = on
	if session == null:
		return
	session.set_stream("commit", on)
	if on:
		_stream.reload()
		return
	var path: String = _files.path_at(_files.cursor)
	if not path.is_empty() and not _shown_oid.is_empty():
		session.select_commit_file(path, false)
		_on_diff_changed()
	elif _files.is_header_row(_files.cursor):
		_diff_panel.show_files_of(_files)


func all_files() -> bool:
	return _all_files


## The stream of cards (All files mode).
func stream() -> DiffStream:
	return _stream


## The diff the diff actions act on: in All files mode the focused card
## (`DiffStream.focused_panel`, null on a group row), else the panel.
func shown_diff_panel() -> DiffPanel:
	return _stream.focused_panel() if _all_files else _diff_panel


## The session slot of `shown_diff_panel()`: a card's, or `commit`.
func shown_slot() -> String:
	if not _all_files:
		return "commit"
	var panel: DiffPanel = _stream.focused_panel()
	return _stream.slot_of(panel) if panel != null else ""


## The view of `shown_diff_panel()`, or null.
func shown_view() -> DiffView:
	var panel: DiffPanel = shown_diff_panel()
	return panel.view() if panel != null else null


## The file the diff actions act on: the focused card's in All files mode,
## else the list's selected file.
func shown_file() -> String:
	return shown_path() if _all_files else _files.path_at(_files.cursor)


## The path `shown_diff_panel()` shows, or "".
func shown_path() -> String:
	var panel: DiffPanel = shown_diff_panel()
	return panel.shown_path() if panel != null else ""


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
			session.set_stream_collapsed("commit", session.stream_generation("commit"), file, false)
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
func _on_stream_group(group: String, open: bool) -> void:
	var row: int = _files.group_row(group)
	if row < 0:
		return
	_syncing = true
	_files.set_group_open(row, open)
	_syncing = false


## A card's header menu: the file's menu, its row selected in the list.
func _on_card_menu(_file: int, path: String, at: Vector2) -> void:
	_select_card_file(path)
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


func _open_file_menu(at: Vector2) -> void:
	_file_menu.open(Menus.file_at_commit([&"folded.fold_file"]), at)


## The menu of `folder`, holding the commit's files `held`, at `at` (screen).
func _open_folder_menu(folder: String, held: PackedStringArray, at: Vector2) -> void:
	var ids: Array = Menus.folder()
	ids.push_front(Menus.files_title(held.size()))
	_file_menu.open_in_scope(ids, at, FolderTarget.scope(folder, held))


## What the path over a diff does (tests and screenshots).
func header_paths() -> HeaderPaths:
	return _paths


## The diff over the view's panel (Line history).
func panel_split() -> BottomSplit:
	return %DiffSplit


func file_list() -> CommitFileList:
	return _files


func diff_panel() -> DiffPanel:
	return _diff_panel


## The files beside the diff (its offset is the files' width).
func files_split() -> HSplitContainer:
	return _split


func summary_text() -> String:
	return _header.summary_text()


func body_text() -> String:
	return _header.body_text()


## The summary, people, ids, refs and message above the files.
func header() -> CommitHeader:
	return _header


## The commit's line totals as shown, `+12 −3`, or "" when hidden.
func totals_text() -> String:
	return _files_header.counts_text()


## The line above the files: their count and the commit's totals.
func files_header() -> ListHeader:
	return _files_header


## Asks for commit `oid`; the panel fills in when it arrives.
func show_commit(oid: String) -> void:
	if session == null or oid.is_empty():
		show_placeholder()
		return
	_requested_oid = oid
	if _shown_oid != oid:
		_shown_oid = ""
	session.load_commit(oid)
	if String(session.commit_info().get("oid", "")) == oid:
		_on_commit_loaded()
	elif _shown_oid != oid:
		# The files of the previous commit would mislead: show the load.
		_files.show_files(0)
		_files_empty.hide()
		_files_header.set_text("")
		_files_header.show_counts(0, 0)
		_loading.show_loading(true, tr("Loading commit…"))


## Shows no commit (while the history loads): "No file selected" in the
## diff, or nothing at all when `blank` (a history without commits, whose
## list says so).
func show_placeholder(blank: bool = false) -> void:
	_loading.hide_loading()
	_requested_oid = ""
	_shown_oid = ""
	_header.show_text("")
	_files_header.set_text("")
	_files_header.show_counts(0, 0)
	_files.show_files(0)
	_files_empty.hide()
	if blank:
		_diff_panel.blank()
	else:
		_diff_panel.clear("No file selected")


## Shows "Compare commits" while two commits are selected.
func show_pair_action(shown: bool) -> void:
	_header.show_pair_action(shown)


func pair_button() -> Button:
	return _header.pair_button()


## The file list's loading indicator (smoke tests and screenshots).
func loading_indicator() -> LoadingIndicator:
	return _loading


## Focuses the file list (cursor on the first file).
func focus_files() -> void:
	_files.grab_focus()
	if _files.cursor < 0 and _files.row_count() > 0:
		_files.select_only(0)


## Folded files changed: the shown commit's files fold another way.
func _on_folded_changed() -> void:
	if not _shown_oid.is_empty():
		_files.reload()


## The commit's files turned into a tree or a list.
func _on_tree_changed(list: String) -> void:
	if list == "commit" and not _shown_oid.is_empty():
		_files.reload()


func _on_commit_loaded() -> void:
	var info: Dictionary = session.commit_info()
	if info.is_empty() or _requested_oid.is_empty() or not String(info["oid"]).begins_with(_requested_oid):
		return
	_loading.hide_loading()
	var oid: String = String(info["oid"])
	var kept: Dictionary = _kept_key if _kept_oid == oid else {}
	_requested_oid = oid
	_shown_oid = oid
	_header.show_info(info)
	var count: int = int(info["file_count"])
	_files_header.set_text(ListHeader.count_text(count, "changed file"))
	_files_header.show_counts(int(info.get("additions", 0)), int(info.get("deletions", 0)))
	_files.show_files(count)
	_files_empty.visible = count == 0
	if count > 0:
		var row: int = _preferred_row(oid)
		if row < 0 and not kept.is_empty():
			row = _files.row_of_key(kept)
		if row < 0:
			row = maxi(_files.first_file_row(), 0)
		_files.select_only(row)
		_files.scroll_to_row(row)
	else:
		_diff_panel.blank()


## Selects `file` (a path in commit `oid`) instead of the first file when
## the commit shows, now if it shows already; "" for the first.
func prefer_file(oid: String, file: String) -> void:
	_preferred_oid = oid if not file.is_empty() else ""
	_preferred_file = file
	if not _preferred_oid.is_empty() and not _shown_oid.is_empty() and _shown_oid.begins_with(oid):
		var row: int = _preferred_row(_shown_oid)
		if row >= 0:
			_files.select_only(row)
			_files.scroll_to_row(row)


## The row of the preferred file in commit `oid` (used up), or -1.
func _preferred_row(oid: String) -> int:
	if _preferred_oid.is_empty() or not oid.begins_with(_preferred_oid):
		return -1
	var row: int = _files.shown_row_of(_preferred_file)
	_preferred_oid = ""
	_preferred_file = ""
	return row


## The people's cards (`CommitHeader.people`), for tests.
func people() -> Array[Dictionary]:
	return _header.people()


## The ref chips shown, for tests.
func ref_chips() -> Array[RefChip]:
	return _header.ref_chips()


func parent_links() -> Array[LinkButton]:
	return _header.parent_links()


func commit_oid() -> String:
	return _shown_oid


func _on_file_changed(path: String) -> void:
	if not _shown_oid.is_empty() and _files.cursor >= 0:
		var key: Dictionary = _files.row_key(_files.cursor)
		if not key.is_empty():
			_kept_oid = _shown_oid
			_kept_key = key
	if _all_files:
		if not _syncing:
			_show_selection_in_stream()
		return
	if path.is_empty():
		if _files.is_header_row(_files.cursor):
			# Drops a file's diff still loading, so it can't land over them.
			session.clear_commit_diff()
			_diff_panel.show_files_of(_files)
		return
	session.select_commit_file(path, false)
	_on_diff_changed()


func retry_diff() -> void:
	if session != null and _all_files:
		var card: DiffPanel = _stream.focused_panel()
		if card != null and card.can_retry():
			session.stream_load_full("commit", session.stream_generation("commit"), _stream.file_of(card))
		return
	if session == null or not _diff_panel.can_retry():
		return
	var info: Dictionary = session.commit_diff_info()
	if String(info.get("state", "")) != "error":
		return
	session.select_commit_file(String(info.get("path", "")), false)
	_on_diff_changed()


func _on_diff_changed() -> void:
	# A group's header or a folder keeps its files.
	if not _all_files and _files.is_header_row(_files.cursor):
		return
	_diff_panel.show_info(session.commit_diff_info())


## The diff's context menu: Copy (when text is selected), Select all and
## the minimap toggle.
func _show_diff_menu(_row: int, at_position: Vector2) -> void:
	_menu.open(Menus.diff(), _diff_panel.view().get_screen_position() + at_position)


## The diff's context menu, for tests.
func diff_menu() -> ActionMenu:
	return _menu


## The file list's context menu (the right-clicked file is selected): Open.
func _show_file_menu(row: int, at_position: Vector2) -> void:
	var data: Dictionary = _files.row(row)
	var at: Vector2 = _files.get_screen_position() + at_position
	if FoldingFileList.is_group(data):
		_file_menu.open(Menus.folded_group(), at)
	elif FoldingFileList.is_folder(data):
		_open_folder_menu(String(data["path"]), _files.folder_paths(row), at)
	else:
		_open_file_menu(at)


## The file list's context menu, for tests.
func file_menu() -> ActionMenu:
	return _file_menu


## The files header's menu (All files mode).
func files_header_menu() -> ActionMenu:
	return _header_menu


## The file list (for tests).
func files() -> CommitFileList:
	return _files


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


func _apply_theme() -> void:
	_files_box.custom_minimum_size.x = float(get_theme_constant(&"min_files_width", THEME_TYPE))
