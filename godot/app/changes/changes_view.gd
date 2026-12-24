class_name ChangesView
extends HSplitContainer
## Working-copy changes of one worktree (UX.md Changes view): one list of
## changed files with commit checkboxes, the commit box under it, and the diff
## of the highlighted file with line checkboxes. Above the list, a filter
## (text and options, like GitHub Desktop's) narrows the files shown; the
## check-all box then covers the files shown only. The checkboxes are the commit
## selection kept in core (ARCHITECTURE §3.10). With no changes, suggested actions
## take the diff's place. The Shelves view hides the list column and shows
## the shelf band (`ShelfBand`) over the shelf's files and the diff, without
## commit controls; in All files mode (the shelf files header's menu or
## the palette, saved) a `DiffStream` shows every file of the shelf in one
## scroll in the diff's place, the list and the scroll following each
## other. A conflicted
## file shows the resolver in the diff's place (UX.md Conflict resolver).
## Keyboard: arrows move, Space or Enter toggle the checkbox of the
## highlighted file or diff lines (a hunk header takes its hunk), Right and
## Left move between the list and the diff, Delete discards, Ctrl+Z undoes the
## last discard; see the `changes.*` actions for the rest.

const THEME_TYPE: StringName = &"ChangesView"
## Every Changes view, so switching the shelf's All files mode reaches them
## all.
const GROUP: StringName = &"changes_view"
signal shelf_selection_changed()
## The filter's options (`RepoSession.set_change_filter` gets the ones
## turned away from their default), like GitHub Desktop's: rows of toggle
## chips in the field's options popover. A lit chip's files show: the kinds
## (Line endings: modified files whose only changes are line endings) and
## picks start lit and one turned off hides its files; Ignored files starts
## off, as ignored files are hidden.
const FILTER_OPTIONS: Array[Array] = [
	[{"id": "new", "icon": "FileAdded", "label": "New files", "value": true, "default": true},
		{"id": "modified", "icon": "FileModified", "label": "Modified files", "value": true, "default": true},
		{"id": "deleted", "icon": "FileDeleted", "label": "Deleted files", "value": true, "default": true}],
	[{"id": "included", "icon": "CommitIncluded", "label": "Included in commit", "value": true, "default": true},
		{"id": "excluded", "icon": "CommitExcluded", "label": "Excluded from commit", "value": true,
			"default": true}],
	[{"id": "endings", "icon": "LineEndings", "label": "Line endings", "value": true, "default": true,
			"tooltip": "Files whose only changes are line endings"},
		{"id": "ignored", "icon": "GitIgnore", "label": "Ignored files"}],
]
## Per-repository UI state: the hash of the folder whose ignore hint was
## dismissed (0: none).
## Repo UI state key prefix: `<prefix><folder hash>` = 1 keeps that folder out of
## the folder hint for good.
const HINT_STATE: String = "ignore_hint_kept/"

var session: RepoSession = null:
	set = set_session
## Shows job progress and results (discard with Undo, commit); may be null
## in tests.
var feedback: Feedback = null:
	set(value):
		feedback = value
		_ignore.feedback = value
		_groups.feedback = value
		if is_node_ready():
			_commit_box.feedback = value
## Runs the shelf flows (forms, confirmations); set by the worktree view.
var ops: RepoOps = null

## Commit groups (ARCHITECTURE §3.10): the chips above the filter and what
## their actions do.
var _group_chips: CommitGroupChips = CommitGroupChips.new()
var _groups: CommitGroupOps = CommitGroupOps.new()
## The commit group view's number buttons' label (`PickPainter.draw_group`),
## "" without groups.
var _group_label: String = ""
## The open menu is the diff's: a move to a group takes its lines.
var _menu_on_diff: bool = false

## The diff's unsaved edits and the questions that guard them.
var _unsaved: UnsavedEdits = UnsavedEdits.new()
var _menu: ActionMenu = ActionMenu.new()
## Which menu the running Shelve… or Discard… came from: &"row" (a file's
## or the diff's), &"header" (the list header's), else &"" (the palette, the
## menu bar or a shortcut); set while a menu fills and runs its choice.
var _scope: StringName = &""
## The most files a discard form lists (the rest are counted).
const DISCARD_FORM_ROWS: int = 100
## The quick rules and the Ignore dialog.
var _ignore: IgnoreOps = IgnoreOps.new()
## The quick rules of the Ignore submenu, by item id.
const IGNORE_KINDS: Array[String] = ["file", "extension", "folder"]
## Their icons in the Ignore submenu.
const IGNORE_ICONS: Dictionary[String, StringName] = {"file": &"TextFile", "extension": &"Filter", "folder": &"Folder"}
## Suggests ignoring a folder of build output or downloads.
var _hint_bar: PanelContainer = PanelContainer.new()
var _hint_button: Button = Button.new()
var _hint_close: Button = Button.new()
var _hint_menu: ActionMenu = ActionMenu.new()
## The diff shows a shelved file (not a change): keep it over status reloads.
var _showing_shelf: bool = false
## Opened by `pick_move_branch`.
var _move_popover: BranchPopover = null
## The branch of the shelf row whose menu opened last (`row_menu_branch`).
var _row_menu_branch: String = ""
var _shelves_mode: bool = false
var _shelf_oid: String = ""
var _shelf_path: String = ""
## The file to select once the shelf's files are listed (`show_shelf_file`).
var _wanted_shelf_file: String = ""
## After a block choice, the cursor goes to the next conflict once it reloads.
var _jump_to_block: bool = false
## What the last block choice wrote, shown once the file reloads: `[first
## row, rows, text]`, or [].
var _choice: Array = []
## All files mode: per conflicted file, what its last block choice wrote
## (`[first row, rows, text]`), shown on its card once it reloads.
var _card_choices: Dictionary[String, Array] = {}
## All files mode: per conflicted file, the header rows of its block choices
## in order, for Undo to put the cursor back on.
var _choice_rows: Dictionary[String, PackedInt32Array] = {}
## All files mode: the file whose block choice was undone, to bring into
## view with the cursor on the block that came back (`{path, row, job}`).
var _undone: Dictionary = {}
## Both ▾ of a conflict header: ours then theirs, or theirs then ours.
var _both_menu: ActionMenu = ActionMenu.new()
## `open_first_conflict` waits (until this tick count) for the status that
## lists the conflicts; 0 when not waiting.
var _want_conflict_until: int = 0
## How long `open_first_conflict` waits for the conflicts to show (ms).
const CONFLICT_WAIT_MSEC: int = 5000
## Longest subject that names a cherry-picked commit's side in the resolver
## (a reverted one's is shorter, after "Revert"), so the block buttons fit.
const PICK_SUBJECT_LENGTH: int = 22
const REVERT_SUBJECT_LENGTH: int = 15
## Recently checked-out branches in Move to branch ▸ (after the current one).
const MOVE_RECENT: int = 8

@onready var _files: VBoxContainer = %Files
@onready var _filter_bar: Control = %FilterBar
@onready var _filter: FilterField = %FilterField
@onready var _list_header: ListHeader = %ListHeader
@onready var _list: ChangeList = %List
## Over the list when the filter hides every file.
var _no_match: EmptyState = EmptyState.create_compact()
## Over the list while the status is read: blocking until the first one
## arrives, over the files while a refresh runs.
var _loading: LoadingIndicator = LoadingIndicator.new()
## Under the list header while the status waits for a tracked file another
## program is still writing (`RepoSession.status_held_file`).
var _held_bar: PanelContainer = PanelContainer.new()
var _held_label: Label = Label.new()
@onready var _commit_box: CommitBox = %CommitBox
@onready var _diff_panel: DiffPanel = %DiffPanel
@onready var _diff_view: DiffView = _diff_panel.view()
@onready var _empty: EmptyState = %Empty
@onready var _shelves: ShelfBand = %Shelves
@onready var _offer_bar: Control = %OfferBar
@onready var _offer_label: Label = %OfferLabel
@onready var _offer_button: Button = %OfferButton
@onready var _shelf_files: ShelfFileList = %ShelfFiles
@onready var _shelf_files_box: Control = %ShelfFilesBox
@onready var _shelf_files_header: ListHeader = %ShelfFilesHeader
@onready var _shelf_files_split: HSplitContainer = %ShelfFilesSplit
@onready var _diff_area: Control = %DiffArea
## The shelf's All files mode: the stream of cards and the files header's
## menu.
var _shelf_stream: DiffStream = DiffStream.new()
var _shelf_header_menu: ActionMenu = ActionMenu.new()
var _shelf_all_files: bool = false
## The list's selection follows the scroll (or a card's menu).
var _shelf_syncing: bool = false
## The stream scrolls to the list's selection: the selection stays.
var _shelf_from_list: bool = false
## Whether the diff's place is shown (not the suggested actions).
var _diff_shown: bool = true
## All files mode of the local changes: every changed file a card.
var _changes_stream: DiffStream = DiffStream.new()
## What the path over the diff and the cards does.
var _paths: HeaderPaths = HeaderPaths.new()
var _changes_all_files: bool = false
## The list follows the stream (the stream must not follow it back), and
## the stream follows the list (its top must not select another file).
var _changes_syncing: bool = false
var _changes_from_list: bool = false
## The filter as last applied, and whether its question about a card's
## unsaved typing is open (keystrokes meanwhile don't ask again).
var _filter_text: String = ""
var _filter_options: PackedStringArray = PackedStringArray()
var _filter_changed: PackedStringArray = PackedStringArray()
var _filter_asking: bool = false


func _ready() -> void:
	_list.add_child(_no_match)
	_no_match.show_no_match(func() -> void: _filter.clear_filters())
	_no_match.hide()
	_list.add_child(_loading)
	_list.pick_toggled.connect(func(paths: PackedStringArray, include: bool) -> void:
		if not _group_label.is_empty():
			_open_group_menu({"paths": paths}, _list)
			return
		_unsaved.before_action(func() -> void: session.pick_files(paths, include), paths))
	_list.current_changed.connect(_on_current_changed)
	_list.context_menu_requested.connect(_show_menu.bind(_list))
	_list.gui_input.connect(_on_list_key)
	_list_header.check_toggled.connect(pick_all)
	_list_header.context_menu_requested.connect(_show_header_menu)
	var popover: OptionsPopover = _filter.add_options()
	ViewOptions.add(popover, &"changes.tree", &"changes.all_files")
	popover.add_section("Filter", &"changes.clear_filter_options", &"Filter")
	for row: Array in FILTER_OPTIONS:
		var chips: Array[Dictionary] = []
		chips.assign(row)
		popover.add_chips("", chips)
	_filter.changed.connect(_apply_filter)
	_filter.done.connect(focus_files)
	_commit_box.feedback = feedback
	_diff_panel.load_full_requested.connect(_load_full_diff)
	_diff_panel.expand_requested.connect(func(gap: int, how: String) -> void:
		session.expand_diff("changes", gap, how))
	_diff_panel.whole_file_requested.connect(func(whole: bool) -> void:
		session.show_whole_diff("changes", whole))
	_diff_panel.whitespace_shown_requested.connect(func() -> void: session.show_whitespace("changes"))
	_diff_panel.set_source(func(start: int, count: int) -> Array:
		return session.diff_lines(start, count) if session != null else [])
	_diff_panel.set_image_source(func(side: String) -> Dictionary:
		return session.image_side("changes", side) if session != null else {})
	_diff_panel.set_markdown_source(func(start: int, count: int) -> Array:
		return session.markdown_blocks("changes", start, count) if session != null else [],
		func(index: int) -> Dictionary:
			return session.markdown_image("changes", index) if session != null else {},
		func(gap: int, how: String) -> void:
			if session != null:
				session.expand_markdown("changes", gap, how))
	_diff_panel.file_link_requested.connect(func(path: String) -> void:
		if session != null and not DiffPanel.show_linked_file(_list, session.toplevel(), path):
			if feedback != null and feedback.toasts != null:
				feedback.toasts.show_toast("Cannot open the file", path))
	_diff_panel.set_split_source(func(start: int, count: int) -> Array:
		return session.diff_split_rows("changes", start, count) if session != null else [])
	_diff_panel.set_minimap_sources(
		func(split: bool, first: int, rows: int, columns: int, row_px: int, char_px: int,
				palette: PackedColorArray) -> PackedByteArray:
			if session == null:
				return PackedByteArray()
			return session.diff_minimap_tile("changes", split, first, rows, columns, row_px, char_px, palette),
		func(split: bool, buckets: int) -> PackedByteArray:
			return session.diff_overview("changes", split, buckets, true) if session != null else PackedByteArray(),
		func(split: bool, row: float) -> float:
			return session.diff_strip_position("changes", split, row, true) if session != null else 0.0,
		func(split: bool, fraction: float) -> Dictionary:
			return session.diff_strip_target("changes", split, fraction, true) if session != null else {})
	_diff_panel.set_change_source(func(split: bool, from_row: int, forward: bool) -> int:
		return session.diff_change_row("changes", split, from_row, forward) if session != null else -1)
	_diff_panel.set_moved_source(func(split: bool, row: int, side: int) -> Dictionary:
		return session.diff_moved_target("changes", split, row, side) if session != null else {})
	_diff_view.row_activated.connect(func(_row: int) -> void: toggle_diff_lines())
	_diff_view.pick_clicked.connect(func(lines: PackedInt32Array, include: bool) -> void:
		if not _group_label.is_empty():
			_open_group_menu({"slot": "changes", "lines": lines}, _diff_view)
			return
		_unsaved.before_action(func() -> void: session.pick_lines(lines, include)))
	_diff_view.gui_input.connect(_on_diff_key)
	_diff_view.editor = DiffEditing.new(_diff_view)
	_diff_view.editor.session = session
	var find: DiffFind = _diff_view.enable_find(func() -> RepoSession: return session, "changes",
			func() -> bool: return not session.diff_info().has("conflict_bar"))
	find.replace_toast = func(text: String, note: String) -> void:
		if feedback != null:
			feedback.toasts.show_success(text, Callable(), "Undo", [], note)
	_diff_view.context_menu_requested.connect(_show_menu.bind(_diff_view))
	_diff_view.block_action.connect(_on_block_action)
	_diff_panel.card_action.connect(func(id: String) -> void:
		if id == "eol_restore":
			restore_line_endings(PackedStringArray([String(session.diff_info().get("path", ""))]))
		elif id == "bom_restore":
			restore_bom(PackedStringArray([String(session.diff_info().get("path", ""))]))
		elif _is_conflict_info(session.diff_info()) and ops != null:
			var path: String = String(session.diff_info().get("path", ""))
			_unsaved.before_action(func() -> void: ops.resolve_file(path, id), PackedStringArray([path])))
	_diff_panel.base_requested.connect(_on_base_requested)
	_diff_panel.conflict_step_requested.connect(step_conflict)
	_diff_panel.conflict_changes_requested.connect(func(on: bool) -> void: session.show_conflict_changes("changes", on))
	_diff_view.undo_choice_requested.connect(func() -> void: Actions.run_action(&"conflict.undo"))
	_diff_panel.open_side_requested.connect(func(side: String) -> void: OpenWith.open_side(self, "changes", side))
	add_child(_both_menu)
	_diff_panel.clear("No file selected")
	add_child(_unsaved)
	_commit_box.unsaved = _unsaved
	_commit_box.push_requested.connect(func() -> void:
		if ops != null:
			ops.push())
	_diff_panel.disk_action.connect(_on_disk_action)
	add_child(_menu)
	add_child(_ignore)
	_shelves.menu_requested.connect(_show_shelf_menu)
	_shelves.shelf_selected.connect(_on_shelf_selected)
	_shelves.more_requested.connect(func(at: Vector2) -> void: _open_menu(_shelves.more_items, at))
	_shelves.restore_menu_requested.connect(func(at: Vector2) -> void: _open_menu(_shelves.restore_items, at))
	_shelves.row_menu_requested.connect(_show_shelf_row_menu)
	_shelves.move_requested.connect(func(shelf: Dictionary, branch: String) -> void:
		if ops != null:
			ops.move_shelf(shelf, branch))
	_shelves.rename_requested.connect(func(shelf: Dictionary, new_name: String) -> void:
		if ops != null:
			ops.rename_shelf(shelf, new_name))
	_shelves.files_requested.connect(_focus_shelf_files)
	_shelf_files.current_changed.connect(_on_shelf_file_changed)
	_shelf_files.gui_input.connect(_on_shelf_files_key)
	_shelf_files.context_menu_requested.connect(_show_shelf_file_menu)
	_apply_shelf_theme()
	_offer_button.icon = Actions.icon(&"shelf.restore_left")
	_offer_button.pressed.connect(func() -> void: Actions.run_action(&"shelf.restore_left", _offer_button))
	_build_hint_bar()
	_build_held_bar()
	_build_shelf_stream()
	_build_changes_stream()
	_build_header_paths()
	_build_group_chips()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.refreshing_changed.disconnect(_update_loading)
		session.status_changed.disconnect(reload)
		session.folded_changed.disconnect(reload)
		session.file_tree_changed.disconnect(_on_tree_changed)
		session.operation_changed.disconnect(_on_operation_changed)
		session.diff_changed.disconnect(_on_diff_changed)
		session.stream_changed.disconnect(_on_stream_draft_changed)
		session.selection_changed.disconnect(_on_selection_changed)
		session.stashes_changed.disconnect(reload_shelves)
		session.shelf_files_loaded.disconnect(_on_shelf_files_loaded)
		session.shelf_replaced.disconnect(_on_shelf_replaced)
		session.badge_changed.disconnect(_update_empty)
		session.refs_changed.disconnect(_update_empty)
		session.refs_changed.disconnect(reload_shelves)
		session.ignore_rules_ready.disconnect(_on_ignore_rules_ready)
		session.job_finished.disconnect(_on_undo_choice_finished)
	session = value
	if _diff_view != null and _diff_view.editor != null:
		_diff_view.editor.session = session
	_unsaved.set_session(session)
	if session != null:
		session.refreshing_changed.connect(_update_loading)
		session.status_changed.connect(reload)
		session.folded_changed.connect(reload)
		session.file_tree_changed.connect(_on_tree_changed)
		session.operation_changed.connect(_on_operation_changed)
		session.diff_changed.connect(_on_diff_changed)
		session.stream_changed.connect(_on_stream_draft_changed)
		session.selection_changed.connect(_on_selection_changed)
		session.stashes_changed.connect(reload_shelves)
		session.shelf_files_loaded.connect(_on_shelf_files_loaded)
		session.shelf_replaced.connect(_on_shelf_replaced)
		# The remote and the commits to push or pull can arrive after the status.
		session.badge_changed.connect(_update_empty)
		session.refs_changed.connect(_update_empty)
		# A deleted or new branch strikes its shelves' row or clears it.
		session.refs_changed.connect(reload_shelves)
		session.ignore_rules_ready.connect(_on_ignore_rules_ready)
		session.job_finished.connect(_on_undo_choice_finished)
	_shelf_stream.session = session
	_changes_stream.session = session
	if session != null and _changes_all_files:
		session.set_stream("changes", true)
		_changes_stream.reload()
	if session != null and _shelf_all_files:
		session.set_stream("shelf", true)
		session.set_stream_shelf(_shelf_oid)
	_group_chips.session = session
	_groups.session = session
	_list.session = session
	_list.before_close = _before_list_close
	_shelf_files.session = session
	_commit_box.session = session
	_ignore.session = session
	if session != null and is_node_ready():
		session.set_change_filter(_filter.text(), _filter.changed_options())
		_remember_filter()
	reload()
	reload_shelves()


## The commit group chips over the list.
func group_chips() -> CommitGroupChips:
	return _group_chips


## What the commit group actions do here.
func groups() -> CommitGroupOps:
	return _groups


func _build_group_chips() -> void:
	_files.add_child(_group_chips)
	_files.move_child(_group_chips, _filter_bar.get_index())
	add_child(_groups)
	_groups.chips = _group_chips
	_groups.box = _commit_box
	_groups.feedback = feedback
	_groups.move_targets = group_move_targets
	_groups.before_action = _unsaved.before_action
	_group_chips.menu_requested.connect(_groups.open_menu)
	_group_chips.ungrouped_changed.connect(func(picked: bool) -> void: _commit_box.ungrouped = picked)
	_group_chips.group_picked.connect(_commit_box.update_state)
	_commit_box.group_message_changed.connect(_group_chips.refresh)


## What a move to a commit group takes: the diff's selected lines (from the
## diff's menu, or with the diff or a card focused when run by its
## shortcut) as `{slot, lines}`, else the highlighted files as `{paths}`;
## empty when there is nothing to move.
func group_move_targets() -> Dictionary:
	if session == null:
		return {}
	var on_diff: bool = _menu_on_diff if _scope != &"" else (Actions.by_shortcut() and _diff_has_focus())
	if on_diff:
		var card: DiffPanel = _focused_card()
		if card != null:
			var card_lines: PackedInt32Array = card.view().selected_or_cursor()
			return {} if card_lines.is_empty() else {"slot": _changes_stream.slot_of(card), "lines": card_lines}
		if shows_changes_stream() or not session.can_pick_lines():
			return {}
		var lines: PackedInt32Array = _diff_view.selected_or_cursor()
		return {} if lines.is_empty() else {"slot": "changes", "lines": lines}
	var rows: PackedInt32Array = _list.highlighted_rows()
	for index: int in rows:
		if bool(_list.row(index).get("conflicted", false)):
			return {}
	var paths: PackedStringArray = _list.paths(rows)
	return {} if paths.is_empty() else {"paths": paths}


func _diff_has_focus() -> bool:
	if not is_inside_tree():
		return false
	var focus: Control = get_viewport().gui_get_focus_owner()
	return focus != null and (_diff_panel.is_ancestor_of(focus) or _focused_card() != null)


func list() -> ChangeList:
	return _list


## The left column (its width is saved per repository).
func left_pane() -> Control:
	return _files


func commit_box() -> CommitBox:
	return _commit_box


func diff_view() -> DiffView:
	return _diff_view


func diff_panel() -> DiffPanel:
	return _diff_panel


## What the list shows when the filter hides every file (smoke tests).
func no_match_state() -> EmptyState:
	return _no_match


func empty_state() -> EmptyState:
	return _empty


func check_all() -> PickBox:
	return _list_header.check()


func list_header() -> ListHeader:
	return _list_header


func filter_field() -> FilterField:
	return _filter


## Focuses the filter's text box.
func focus_filter() -> void:
	if _shelves_mode:
		if _shelves.visible:
			_shelves.focus_filter()
		return
	_filter.focus_text()


func shelf_band() -> ShelfBand:
	return _shelves


func shelf_files() -> ShelfFileList:
	return _shelf_files


func shelf_files_split() -> HSplitContainer:
	return _shelf_files_split


## The diff over the panels of Changes and Shelves (Line history).
func panel_split() -> BottomSplit:
	return %DiffSplit


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _loading.get_parent() == null:
		_loading.free()  # Never added: freed without ever being ready.
		_no_match.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_shelf_theme()
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		reload()
		if _shelves_mode:
			_on_shelf_selected(selected_shelf())
		else:
			_on_diff_changed()


func _apply_shelf_theme() -> void:
	_files.custom_minimum_size.x = float(get_theme_constant(&"min_left_width", &"Panes"))
	_shelf_files_box.custom_minimum_size.x = float(get_theme_constant(&"min_files_width", &"CommitDetails"))


func offer_bar() -> Control:
	return _offer_bar


func offer_label_text() -> String:
	return _offer_label.text


# --- Shelves ------------------------------------------------------------------

## Changes and Shelves share the core's changes diff slot. Switching reloads
## the appropriate selection, so a shelf never becomes a commit candidate.
func show_shelves_view(enabled: bool) -> void:
	if _shelves_mode == enabled:
		return
	_shelves_mode = enabled
	_showing_shelf = enabled
	# The band and the shelf's files take the whole width.
	_files.visible = not enabled
	_update_header()
	_update_offer()
	_update_empty()
	_update_loading()
	_clear_diff()
	if enabled:
		_shelf_oid = ""
		_shelf_path = ""
		_on_shelf_selected(selected_shelf())
	else:
		_shelf_oid = ""
		_shelf_path = ""
		if session != null:
			session.set_stream_shelf("")
		_on_current_changed(current_path())


func _on_shelf_selected(shelf: Dictionary) -> void:
	if not _shelves_mode:
		return
	var oid: String = String(shelf.get("oid", ""))
	var changed: bool = oid != _shelf_oid
	_shelf_oid = oid
	if changed and session != null:
		session.set_stream_shelf(oid)
	_update_empty()
	if changed or shelf.is_empty():
		_shelf_path = ""
		_clear_diff()
		_shelf_files.clear_files()
		_shelf_files_header.set_text("")
	shelf_selection_changed.emit()
	if shelf.is_empty():
		return
	if changed:
		_shelf_files_header.set_text(tr("Loading files…"))
		session.load_shelf_files(oid)


## Renames the selected shelf in its chip (`shelf.rename`).
func edit_shelf_name() -> void:
	_shelves.edit_selected()


## Re-reads the shelves (after every stash list or refs change).
func reload_shelves() -> void:
	if not is_node_ready() or session == null:
		return
	var shelves: Array[Dictionary] = session.shelves()
	# Where a deleted branch still is, for its row's tooltip.
	var remote_branches: PackedStringArray = PackedStringArray()
	for shelf: Dictionary in shelves:
		if not bool(shelf.get("branch_exists", true)):
			for ref: Dictionary in session.branch_refs():
				if String(ref.get("kind", "")) == "remote":
					remote_branches.append(String(ref["short_name"]))
			break
	_shelves.show_shelves(shelves, session.current_branch(), remote_branches)
	_update_offer()
	_update_empty()


## The selected shelf in the dedicated browser, or {}.
func selected_shelf() -> Dictionary:
	return _shelves.selected_shelf()


func selected_shelf_file() -> String:
	return _shelf_files.path_at(_shelf_files.cursor) if _shelves_mode else ""


## What a shelf's file actions act on: the selected file, or a folder's
## files.
func selected_shelf_files() -> PackedStringArray:
	if not _shelves_mode:
		return PackedStringArray()
	if FolderTarget.is_set():
		return FolderTarget.files
	if _shelf_files.is_folder_row(_shelf_files.cursor):
		return _shelf_files.folder_paths(_shelf_files.cursor)
	var path: String = selected_shelf_file()
	return PackedStringArray([path]) if not path.is_empty() else PackedStringArray()


func _on_shelf_replaced(old_oid: String, new_oid: String) -> void:
	_shelves.replace_shelf(old_oid, new_oid)


## Shelve…: from a file's menu or a shortcut, the highlighted file; else
## (the list header's menu, the palette, the menu bar) the checked files,
## a partly checked one with its checked lines, or every listed file when
## none is checked. Asks for a name. Paths are taken before any dialog.
func shelve() -> void:
	if ops == null or session == null:
		return
	if _acts_on_file():
		var file: PackedStringArray = _shelvable_highlighted()
		_unsaved.before_action(func() -> void: ops.shelve(file), file)
		return
	var checked: PackedStringArray = session.shown_picked_paths()
	var picked: bool = not checked.is_empty()
	var paths: PackedStringArray = checked if picked else session.shown_change_paths()
	_unsaved.before_action(func() -> void: ops.shelve(paths, picked), paths)


func can_shelve() -> bool:
	if _acts_on_file():
		return not _shelvable_highlighted().is_empty()
	return session != null and session.shown_change_count() > 0


func _shelvable_highlighted() -> PackedStringArray:
	if FolderTarget.is_set():
		return FolderTarget.files
	var paths: PackedStringArray = PackedStringArray()
	for index: int in _list.highlighted_rows():
		var row: Dictionary = _list.row(index)
		if FoldingFileList.is_folder(row):
			if _folder_of_changes(row):
				paths.append_array(_list.folder_paths(index))
		elif row.has("path") and not bool(row.get("conflicted", false)) and not bool(row.get("ignored", false)):
			paths.append(String(row["path"]))
	return paths


## Whether folder row `data` holds changes the file actions take (not the
## conflicted or the ignored files).
static func _folder_of_changes(data: Dictionary) -> bool:
	var block: String = String(data.get("block", ""))
	return block == "files" or block.begins_with("group:")


## Whether Shelve… and Discard… act on the highlighted file (or the diff's
## lines) rather than the checked files: run from a file's or the diff's
## menu, or by a shortcut.
func _acts_on_file() -> bool:
	return _scope == &"row" or (_scope == &"" and Actions.by_shortcut())


## The label of Shelve… or Discard… (`discard_label` picks which) where they
## take the checked files (the list header's menu, the palette, the menu
## bar): "Shelve all…" when every listed file is checked or none is, else
## "Shelve 3 files…"; "" in a file's or the diff's menu (the action's own
## label: it takes that file).
func scope_label(discard_label: bool) -> String:
	if _scope == &"row" or session == null:
		return ""
	var checked: int = session.shown_picked_paths().size()
	if checked == 0 or checked >= session.shown_change_count():
		return tr("Discard all…") if discard_label else tr("Shelve all…")
	if checked == 1:
		return tr("Discard 1 file…") if discard_label else tr("Shelve 1 file…")
	return (tr("Discard %d files…") if discard_label else tr("Shelve %d files…")) % checked


## Shelves the diff lines the selection touches (or the caret's line).
func shelve_lines() -> void:
	if ops == null or not can_shelve_lines():
		return
	var card: DiffPanel = _focused_card()
	var paths: PackedStringArray = PackedStringArray([_changes_stream.path_of(card)]) if card != null \
			else PackedStringArray()
	if _unsaved.blocks(paths):
		_unsaved.before_action(shelve_lines, paths)
		return
	if card != null:
		ops.shelve_lines(_changes_stream.path_of(card), card.view().selected_or_cursor(), _changes_stream.slot_of(card))
		return
	ops.shelve_lines(String(session.diff_info().get("path", "")), _diff_view.selected_or_cursor())


func can_shelve_lines() -> bool:
	if session == null:
		return false
	var card: DiffPanel = _focused_card()
	if card != null:
		return session.can_shelve_slot_lines(_changes_stream.slot_of(card)) \
				and not card.view().selected_or_cursor().is_empty()
	return not shows_changes_stream() and session.can_shelve_lines() and not _diff_view.selected_or_cursor().is_empty()


## The Changes card holding the keyboard focus (All files mode), or null.
func _focused_card() -> DiffPanel:
	if not shows_changes_stream() or not is_inside_tree():
		return null
	var focus: Control = get_viewport().gui_get_focus_owner()
	if focus == null:
		return null
	for panel: DiffPanel in _changes_stream.shown_panels():
		if panel.is_ancestor_of(focus):
			return panel
	return null


func _show_header_menu(at: Vector2) -> void:
	_open_menu(Menus.changes_files_header(), at, &"header")


## Opens the shared menu with `ids` at `at`; Shelve… and Discard… in it act
## on `scope` (see `_scope`), a folder's items on what `target` sets
## (`FolderTarget.scope`).
func _open_menu(ids: Array, at: Vector2, scope: StringName = &"", target: Callable = Callable()) -> void:
	_menu.scope = func(body: Callable) -> Variant:
		_scope = scope
		var result: Variant = target.call(body) if target.is_valid() else body.call()
		_scope = &""
		return result
	# Delete takes the highlighted file, not what the header's Discard… takes.
	var no_keys: Array[StringName] = []
	if scope == &"header":
		no_keys.append(&"changes.discard")
	_menu.hidden_shortcuts = no_keys
	_menu.scope.call(func() -> bool: return _menu.open(ids, at))


func context_menu() -> ActionMenu:
	return _menu


## The newest shelf left on the current branch by a switch, or {}.
func left_shelf() -> Dictionary:
	for shelf: Dictionary in _shelves.own_shelves():
		if bool(shelf["auto"]) and bool(shelf["made_here"]):
			return shelf
	return {}


## "3 changes were left on main · Restore" while such a shelf exists.
func _update_offer() -> void:
	var shelf: Dictionary = left_shelf()
	_offer_bar.visible = not _shelves_mode and not shelf.is_empty()
	if shelf.is_empty():
		return
	var oid: String = String(shelf["oid"])
	var files: Array[Dictionary] = session.shelf_files(oid)
	var branch: String = session.current_branch()
	if files.is_empty():
		session.load_shelf_files(oid)
		_offer_label.text = tr("Changes were left on %s") % branch
	else:
		_offer_label.text = tr("1 change was left on %s") % branch if files.size() == 1 \
				else tr("%d changes were left on %s") % [files.size(), branch]
	_offer_button.tooltip_text = Actions.tooltip(&"shelf.restore_left")


## Selects shelf `oid` and, once its files are listed, `path` (Back).
func show_shelf_file(oid: String, path: String) -> void:
	_wanted_shelf_file = path
	if String(selected_shelf().get("oid", "")) != oid and not _shelves.select_shelf(oid):
		_wanted_shelf_file = ""
	elif _shelf_files.oid == oid:
		_wanted_shelf_file = ""
		_shelf_files.choose_path(path, true)


## Whether no shelf is `oid` any more.
func lacks_shelf(oid: String) -> bool:
	return not oid.is_empty() and session != null \
			and not session.shelves().any(func(shelf: Dictionary) -> bool: return String(shelf["oid"]) == oid)


func _on_shelf_files_loaded(oid: String) -> void:
	if _shelves_mode and oid == _shelf_oid:
		var files: Array[Dictionary] = session.shelf_files(oid)
		_shelf_files_header.set_text(ListHeader.count_text(files.size(), "changed file"))
		_shelf_files.show_shelf(oid, _wanted_shelf_file if not _wanted_shelf_file.is_empty() else _shelf_path)
		_wanted_shelf_file = ""
	if String(left_shelf().get("oid", "")) == oid:
		_update_offer()


## The shelf list's selection changed: its diff, or its card in All files
## mode.
func _on_shelf_file_changed(path: String) -> void:
	if path.is_empty():
		if _shelf_files.is_folder_row(_shelf_files.cursor):
			_shelf_path = ""
			if _shelf_all_files:
				if not _shelf_syncing:
					_show_shelf_selection_in_stream()
			else:
				_show_files_of(_shelf_files)
		return
	if _shelf_all_files:
		_shelf_path = path
		if not _shelf_syncing:
			_show_shelf_selection_in_stream()
		return
	_show_shelf_file(_shelf_oid, path)


func _show_shelf_file(oid: String, path: String) -> void:
	if not _shelves_mode or (_shelf_oid == oid and _shelf_path == path):
		return
	_shelf_oid = oid
	_shelf_path = path
	_showing_shelf = true
	session.select_shelf_file(oid, path, false)


func _show_shelf_menu(shelf: Dictionary, at: Vector2) -> void:
	_open_menu([&"shelf.restore", &"shelf.restore_new_worktree", &"shelf.rename", move_menu(shelf), &"",
			&"shelf.discard"], at)


## A row's menu: a deleted branch's row offers Clean up these shelves….
func _show_shelf_row_menu(branch: String, at: Vector2) -> void:
	if branch.is_empty() or not _shelves.row_gone(branch):
		return
	_row_menu_branch = branch
	_open_menu([&"shelf.cleanup_branch"], at)


## The deleted branch whose row's menu is open (or last was), "" for none.
func row_menu_branch() -> String:
	return _row_menu_branch if _shelves.row_gone(_row_menu_branch) else ""


## Move to branch ▸ for `shelf`: the current branch and the ones last checked
## out (`MOVE_RECENT` at most, the shelf's own left out), then Other branch….
func move_menu(shelf: Dictionary) -> Dictionary:
	var entries: Array = []
	for branch: String in move_targets(String(shelf.get("branch", ""))):
		entries.append(ActionMenu.item(branch, func() -> void:
			if ops != null:
				ops.move_shelf(shelf, branch), &"GitBranch"))
	entries.append(&"")
	entries.append(&"shelf.move_other")
	return ActionMenu.family(tr("Move to branch"), entries, {&"shelf.move_other": tr("Other branch…")}, &"GitBranch")


## The branches Move to branch ▸ lists for a shelf of `own` (see `move_menu`).
func move_targets(own: String) -> PackedStringArray:
	var head: String = ""
	var recent: Array[Dictionary] = []
	for ref: Dictionary in session.branch_refs() if session != null else []:
		if String(ref["kind"]) != "branch" or String(ref["short_name"]) == own:
			continue
		if bool(ref["is_head"]):
			head = String(ref["short_name"])
		elif int(ref.get("checked_out_at", 0)) > 0:
			recent.append(ref)
	recent.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return int(a["checked_out_at"]) > int(b["checked_out_at"]))
	var out: PackedStringArray = PackedStringArray()
	if not head.is_empty():
		out.append(head)
	for ref: Dictionary in recent.slice(0, MOVE_RECENT):
		out.append(String(ref["short_name"]))
	return out


## Opens the branch list to pick where the selected shelf moves
## (`shelf.move_other`), under its chip.
func pick_move_branch() -> void:
	var shelf: Dictionary = selected_shelf()
	if shelf.is_empty() or ops == null:
		return
	if _move_popover == null:
		_move_popover = BranchPopover.new()
		add_child(_move_popover)
		_move_popover.move_chosen.connect(func(ref: Dictionary) -> void:
			var moving: Dictionary = selected_shelf()
			if not moving.is_empty() and ops != null:
				ops.move_shelf(moving, String(ref["short"])))
	_move_popover.session = session
	var anchor: Control = _shelves.chip(String(shelf["oid"]))
	_move_popover.open_to_move(anchor if anchor != null else _shelves.more_button(), String(shelf["name"]),
			String(shelf.get("branch", "")))


## The branch list `pick_move_branch` opens, or null before it opened (tests).
func move_popover() -> BranchPopover:
	return _move_popover


func _show_shelf_file_menu(row: int, at: Vector2) -> void:
	var data: Dictionary = _shelf_files.row(row)
	if FoldingFileList.is_folder(data):
		_open_shelf_folder_menu(String(data["path"]), _shelf_files.folder_paths(row), _shelf_files.get_screen_position() + at)
		return
	var path: String = _shelf_files.path_at(row)
	if path.is_empty():
		return
	_shelf_files.choose_path(path)
	_open_shelf_file_menu(_shelf_files.get_screen_position() + at)


## The selected shelved file's menu at `at` (screen).
func _open_shelf_file_menu(at: Vector2) -> void:
	_open_menu(Menus.file_at_commit([&"shelf.restore_file", &"", &"shelf.discard_file"]), at)


## The menu of `folder`, holding the shelved files `files`, at `at` (screen).
func _open_shelf_folder_menu(folder: String, files: PackedStringArray, at: Vector2) -> void:
	var ids: Array = Menus.folder([&"shelf.restore_file", &"", &"shelf.discard_file"], false)
	ids.push_front(Menus.files_title(files.size()))
	_open_menu(ids, at, &"", FolderTarget.scope(folder, files))


# --- The shelf's All files mode -------------------------------------------------

func _build_shelf_stream() -> void:
	add_to_group(GROUP)
	_shelf_stream.name = "ShelfStream"
	_shelf_stream.host = "shelf"
	_shelf_stream.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_shelf_stream.hide()
	_diff_area.add_child(_shelf_stream)
	_diff_area.custom_minimum_size.x = _diff_panel.get_combined_minimum_size().x
	_shelf_stream.top_changed.connect(_on_shelf_stream_top)
	_shelf_stream.entries_read.connect(func(fresh: bool) -> void:
		if fresh:
			_show_shelf_selection_in_stream())
	_shelf_stream.header_menu_requested.connect(func(_file: int, path: String, at: Vector2) -> void:
		_paths.select_card.call(path)
		_open_shelf_file_menu(at))
	_shelf_stream.diff_menu_requested.connect(func(_panel: DiffPanel, at: Vector2) -> void:
		_open_menu(Menus.diff(), at))
	_shelf_stream.left_requested.connect(func() -> void: _shelf_files.grab_focus())
	_shelf_stream.file_link_requested.connect(func(path: String) -> void:
		_shelf_files.choose_path(path))
	add_child(_shelf_header_menu)
	_shelf_files_header.context_menu_requested.connect(func(at: Vector2) -> void:
		_shelf_header_menu.open(Menus.shelf_files_header(), at))
	ViewOptions.add(_shelf_files_header.add_options(), &"shelf.tree", &"shelf.all_files")
	set_shelf_all_files(Core.shelf_all_files())


## Shows every file of the selected shelf in one scroll (`on`), or the
## selected file's diff. Saving is the action's.
func set_shelf_all_files(on: bool) -> void:
	_shelf_all_files = on
	_update_diff_area(_diff_shown)
	if session == null:
		return
	session.set_stream("shelf", on)
	if on:
		session.set_stream_shelf(_shelf_oid)
		_shelf_stream.reload()
		return
	var path: String = selected_shelf_file()
	if _shelves_mode and not path.is_empty():
		_shelf_path = ""
		_show_shelf_file(_shelf_oid, path)
	elif _shelves_mode and _shelf_files.is_header_row(_shelf_files.cursor):
		_show_files_of(_shelf_files)


func shelf_all_files() -> bool:
	return _shelf_all_files


## The shelf's stream of cards (All files mode).
func shelf_stream() -> DiffStream:
	return _shelf_stream


## Whether the shelf's stream of cards is what the diff area shows.
func shows_shelf_stream() -> bool:
	return _shelves_mode and _shelf_all_files


## The line above the shelf's files.
func shelf_files_header() -> ListHeader:
	return _shelf_files_header


## The shelf files header's menu.
func shelf_files_header_menu() -> ActionMenu:
	return _shelf_header_menu


## The stream of cards shown (the shelf's or the changes'), or null.
func shown_stream() -> DiffStream:
	if shows_shelf_stream():
		return _shelf_stream
	return _changes_stream if shows_changes_stream() else null


## The diff the diff actions act on: the focused card in All files mode
## (null on none), else the panel.
func shown_diff_panel() -> DiffPanel:
	var stream: DiffStream = shown_stream()
	return stream.focused_panel() if stream != null else _diff_panel


## The session slot of `shown_diff_panel()`: a card's, or `changes`.
func shown_slot() -> String:
	var stream: DiffStream = shown_stream()
	if stream == null:
		return "changes"
	var panel: DiffPanel = stream.focused_panel()
	return stream.slot_of(panel) if panel != null else ""


## The diff panel or a stream of cards, as the mode wants; `shown` false
## hides them all.
func _update_diff_area(shown: bool) -> void:
	_diff_shown = shown
	var shelf: bool = shows_shelf_stream()
	var changes: bool = shows_changes_stream()
	_diff_panel.visible = shown and not shelf and not changes
	_shelf_stream.visible = shown and shelf
	_changes_stream.visible = shown and changes


## The list's selection in the stream: its card (opened) at the top.
func _show_shelf_selection_in_stream() -> void:
	var cursor: int = _shelf_files.cursor
	var path: String = _shelf_files.path_at(cursor)
	if _shelf_files.is_folder_row(cursor):
		# A folder: its first file's card, as the tree orders the cards.
		path = _shelf_files.first_path_of(cursor)
	if path.is_empty() or session == null:
		return
	_shelf_from_list = true
	var file: int = _shelf_stream.file_of_path(path)
	_shelf_stream.selected_file = file
	var index: int = _shelf_stream.entry_of_file(file)
	if index >= 0 and bool(_shelf_stream.entry(index).get("collapsed", false)):
		session.set_stream_collapsed("shelf", session.stream_generation("shelf"), file, false)
	_shelf_stream.scroll_to_entry(index)
	_shelf_from_list = false


## Scrolling moved another card under the sticky header: the list selects it.
func _on_shelf_stream_top(index: int) -> void:
	if not shows_shelf_stream() or _shelf_from_list:
		return
	var data: Dictionary = _shelf_stream.entry(index)
	_shelf_stream.selected_file = int(data.get("file", -1))
	var path: String = String(data.get("path", ""))
	# A file under a closed folder selects the folder.
	var row: int = _shelf_files.shown_row_of(path) if not path.is_empty() else -1
	if row < 0 or row == _shelf_files.cursor:
		return
	_shelf_syncing = true
	_shelf_files.select_only(row)
	_shelf_files.scroll_to_row(row)
	_shelf_syncing = false


# --- Changes' All files mode ----------------------------------------------------

## Replace all across the cards finished: how many it replaced in how many
## files, with Undo, and on a muted line the matches it left.
func _on_stream_replaced(job: int, partial: bool) -> void:
	var done: Dictionary = session.search_replaced(job) if session != null else {}
	if feedback == null or done.is_empty():
		return
	var replaced: int = int(done.get("replaced", 0))
	var files: int = int(done.get("files", 0))
	var notes: PackedStringArray = []
	var removed: int = int(done.get("removed", 0))
	if removed > 0:
		notes.append(tr("%d more only in removed lines") % removed)
	var in_blocks: int = int(done.get("in_blocks", 0))
	if in_blocks > 0:
		notes.append(tr("%d more in conflict blocks") % in_blocks)
	var not_text: PackedStringArray = done.get("not_text", PackedStringArray())
	if not not_text.is_empty():
		notes.append(tr("Not UTF-8, left: %s") % SearchView._names(not_text))
	if partial:
		notes.append(tr("Not all counted: Replace all again for the rest"))
	var stopped: String = SearchView.stopped_note(done, session)
	if not stopped.is_empty():
		notes.append(stopped)
	var note: String = "  ·  ".join(notes)
	if replaced <= 0:
		feedback.toasts.show_toast(tr("Replace failed") if not stopped.is_empty() else tr("Nothing replaced"), note)
		return
	var title: String = tr("Replaced %s in 1 file") % SearchView.thousands(replaced) if files == 1 \
			else tr("Replaced %s in %s files") % [SearchView.thousands(replaced), SearchView.thousands(files)]
	var panel: PanelContainer = feedback.toasts.show_success(title, func() -> void:
		if session != null:
			session.undo_search_replace(), "Undo", [], note)
	feedback.tie_undo(session, job, panel)


func _build_changes_stream() -> void:
	_changes_stream.name = "ChangesStream"
	_changes_stream.host = "changes"
	_changes_stream.pickable_cards = true
	_changes_stream.typeable_cards = true
	_changes_stream.ask_leave = func(proceed: Callable, cancelled: Callable) -> void:
		_unsaved.leave(proceed, cancelled)
	# Find across the cards replaces too (Ctrl+H): Replace through a card's
	# draft, Replace all in the files on disk.
	var stream_find: StreamFind = _changes_stream.find_bar()
	stream_find.replace_toast = func(text: String, note: String) -> void:
		if feedback != null:
			feedback.toasts.show_toast(text, note)
	stream_find.replaced_all = _on_stream_replaced
	_changes_stream.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_changes_stream.hide()
	_diff_area.add_child(_changes_stream)
	_changes_stream.top_changed.connect(_on_changes_stream_top)
	_changes_stream.entries_read.connect(func(fresh: bool) -> void:
		if fresh:
			_show_changes_selection_in_stream()
		elif session != null and _list.row_count() != session.change_row_count():
			# Find or F7 opened a Folded files group: the list opens it too.
			_changes_syncing = true
			_reload_list()
			_changes_syncing = false)
	_changes_stream.group_toggle_requested.connect(func(group: String, open: bool) -> void:
		var row: int = _list.group_row(group)
		if row >= 0:
			_changes_syncing = true
			_list.set_group_open(row, open)
			_changes_syncing = false)
	_changes_stream.header_menu_requested.connect(func(file: int, path: String, at: Vector2) -> void:
		if not bool(_changes_stream.entry(_changes_stream.entry_of_file(file)).get("orphan", false)):
			_select_card_file(path)
			# Discard… takes the file, not a card's lines.
			_list.grab_focus()
			_show_menu(-1, at - _list.get_screen_position(), _list)
			return
		# A card kept only for its unsaved typing (no row in the list): what
		# works on the file itself.
		_changes_stream.selected_file = file
		var panel: DiffPanel = _changes_stream.panel_of_file(file)
		if panel != null:
			panel.view().grab_focus()
		_open_menu(Menus.kept_file(), at, &"row"))
	_changes_stream.diff_menu_requested.connect(func(panel: DiffPanel, at: Vector2) -> void:
		_select_card_file(_changes_stream.path_of(panel))
		if not panel.view().has_focus():
			panel.view().grab_focus()
		_show_menu(-1, at - panel.view().get_screen_position(), panel.view()))
	_changes_stream.left_requested.connect(focus_files)
	_changes_stream.file_link_requested.connect(func(path: String) -> void:
		if session != null:
			DiffPanel.show_linked_file(_list, session.toplevel(), path))
	_changes_stream.pick_toggled.connect(func(paths: PackedStringArray, include: bool) -> void:
		if not _group_label.is_empty():
			_open_group_menu({"paths": paths}, _changes_stream)
			return
		_unsaved.before_action(func() -> void: session.pick_files(paths, include), paths))
	_changes_stream.group_pick_toggled.connect(func(group: String, include: bool) -> void:
		var paths: PackedStringArray = _list.group_paths(group)
		if not _group_label.is_empty():
			_open_group_menu({"paths": paths}, _changes_stream)
			return
		_unsaved.before_action(func() -> void: session.pick_files(paths, include), paths))
	_changes_stream.lines_picked.connect(func(slot: String, lines: PackedInt32Array, include: bool) -> void:
		var paths: PackedStringArray = PackedStringArray([_changes_stream.path_of_file(_changes_stream.file_of_slot(slot))])
		if not _group_label.is_empty():
			_open_group_menu({"slot": slot, "lines": lines}, _changes_stream, paths)
			return
		_unsaved.before_action(func() -> void: session.pick_slot_lines(slot, lines, include), paths))
	_changes_stream.lines_activated.connect(func(panel: DiffPanel) -> void: toggle_card_lines(panel))
	_changes_stream.card_action.connect(_on_changes_card_action)
	_changes_stream.info_hook = _conflict_info
	_changes_stream.card_shown.connect(_on_card_shown)
	_changes_stream.block_action.connect(func(panel: DiffPanel, block: int, action: String) -> void:
		_on_block_action(block, action, panel))
	_changes_stream.base_requested.connect(func(panel: DiffPanel, shown: bool) -> void:
		_on_base_requested(shown, panel))
	_changes_stream.conflict_step_requested.connect(func(panel: DiffPanel, forward: bool) -> void:
		_step_card_conflict(panel, forward))
	_changes_stream.conflict_changes_requested.connect(func(panel: DiffPanel, on: bool) -> void:
		if session != null:
			session.show_conflict_changes(_changes_stream.slot_of(panel), on))
	_changes_stream.undo_choice_requested.connect(func(_panel: DiffPanel) -> void:
		Actions.run_action(&"conflict.undo"))
	_changes_stream.disk_action.connect(func(_panel: DiffPanel, id: String) -> void: _on_disk_action(id))
	set_changes_all_files(Core.changes_all_files())


## Shows every changed file in one scroll (`on`), or the selected file's
## diff. Saving (and asking about unsaved typing first) is the action's.
func set_changes_all_files(on: bool) -> void:
	if on == _changes_all_files and is_node_ready() and session != null:
		return
	_changes_all_files = on
	_update_diff_area(_diff_shown)
	if session == null:
		return
	session.set_stream("changes", on)
	if on:
		_changes_stream.reload()
		return
	# Back to One file: the list's selection.
	var path: String = current_path()
	if not _shelves_mode and not path.is_empty():
		_showing_shelf = false
		session.select_change(path, false)
		_on_diff_changed()
	elif not _shelves_mode and _list.is_header_row(_list.cursor):
		_showing_shelf = false
		_show_files_of(_list)


func changes_all_files() -> bool:
	return _changes_all_files


## The changes' stream of cards (All files mode).
func changes_stream() -> DiffStream:
	return _changes_stream


## Whether the changes' stream of cards is what the diff area shows.
func shows_changes_stream() -> bool:
	return _changes_all_files and not _shelves_mode


## Reads the list again. In All files mode a cursor it moves (its file
## gone, a row added above) leaves the stream where it is: the stream keeps
## its top card and the list follows that.
func _reload_list() -> void:
	_changes_syncing = true
	_list.reload()
	_changes_syncing = false


## The list's selection in the stream: its card (opened) or group row at
## the top.
func _show_changes_selection_in_stream() -> void:
	var cursor: int = _list.cursor
	if cursor < 0 or session == null or not shows_changes_stream():
		return
	_changes_from_list = true
	if _list.is_group_row(cursor):
		_changes_stream.selected_file = -1
		_changes_stream.scroll_to_entry(_changes_stream.group_entry(_list.group_name(cursor)))
	else:
		var path: String = _list.first_path_of(cursor) if _list.is_folder_row(cursor) else _list.path_at(cursor)
		var file: int = _changes_stream.file_of_path(path)
		_changes_stream.selected_file = file
		var index: int = _changes_stream.entry_of_file(file)
		if index >= 0 and bool(_changes_stream.entry(index).get("collapsed", false)):
			session.set_stream_collapsed("changes", session.stream_generation("changes"), file, false)
		_changes_stream.scroll_to_entry(index)
	_changes_from_list = false


## Scrolling moved another card (or group row) under the sticky header:
## the list selects it.
func _on_changes_stream_top(index: int) -> void:
	if not shows_changes_stream() or _changes_from_list or session == null:
		return
	var data: Dictionary = _changes_stream.entry(index)
	var row: int = -1
	_changes_stream.selected_file = int(data.get("file", -1))
	if String(data.get("kind", "")) == "file":
		row = _list.shown_row_of(String(data["path"]))
	elif not data.is_empty():
		row = _list.group_row(String(data["name"]))
	if row < 0 or row == _list.cursor:
		return
	_changes_syncing = true
	_list.select_only(row)
	_list.scroll_to_row(row)
	_changes_syncing = false


## A card's menu: its file selected in the list (without moving the stream),
## the closed folders over it opened.
func _select_card_file(path: String) -> void:
	_changes_stream.selected_file = _changes_stream.file_of_path(path)
	var row: int = _list.shown_row_of(path)
	if row < 0 or (row == _list.cursor and not _list.is_folder_row(row)):
		return
	_changes_syncing = true
	if _list.is_folder_row(row):
		_list.reveal_file(path)
	else:
		_list.select_only(row)
	_changes_syncing = false


## The path over the diff and the cards, in Changes and in Shelves.
func _build_header_paths() -> void:
	add_child(_paths)
	_paths.list = func() -> FoldingFileList:
		if _shelves_mode:
			return _shelf_files
		return _list
	_paths.select_card = func(path: String) -> void:
		if not _shelves_mode:
			_select_card_file(path)
			return
		_shelf_stream.selected_file = _shelf_stream.file_of_path(path)
		_shelf_syncing = true
		_shelf_files.choose_path(path, true)
		_shelf_syncing = false
	_paths.open_file_menu = func(at: Vector2) -> void:
		if _shelves_mode:
			_open_shelf_file_menu(at)
		else:
			_show_menu(-1, at - _list.get_screen_position(), _list)
	_paths.open_folder_menu = func(folder: String, at: Vector2) -> void:
		var files: FoldingFileList = _paths.list.call()
		var paths: PackedStringArray = session.files_page_paths(files.tree_list(), {"under": folder})
		if _shelves_mode:
			_open_shelf_folder_menu(folder, paths, at)
			return
		# The conflicted ones can't be shelved, discarded, folded or ignored.
		var taken: PackedStringArray = PackedStringArray()
		for change: Dictionary in session.change_codes(paths):
			if String(change["code"]) != "U":
				taken.append(String(change["path"]))
		_open_folder_menu(folder, paths.size(), taken, at)
	_paths.add_panel(_diff_panel)
	_paths.add_stream(_shelf_stream)
	_paths.add_stream(_changes_stream)


## What the path over a diff does (tests and screenshots).
func header_paths() -> HeaderPaths:
	return _paths


## Ticks the card's highlighted lines, or leaves them out when all are
## ticked (Space, a double-click).
func toggle_card_lines(panel: DiffPanel) -> void:
	var slot: String = _changes_stream.slot_of(panel)
	if session == null or slot.is_empty() or not session.can_pick_slot_lines(slot):
		return
	var lines: PackedInt32Array = panel.view().selected_or_cursor()
	if not lines.is_empty() and not _group_label.is_empty():
		_open_group_menu({"slot": slot, "lines": lines}, panel.view(),
				PackedStringArray([_changes_stream.path_of(panel)]))
	elif not lines.is_empty():
		var include: bool = not panel.view().selection_fully_picked()
		_unsaved.before_action(func() -> void: session.pick_slot_lines(slot, lines, include),
				PackedStringArray([_changes_stream.path_of(panel)]))


## A card's button: Restore line endings or BOM on its file, a conflict
## card's choice for the whole file (its unsaved edits saved first).
func _on_changes_card_action(panel: DiffPanel, id: String) -> void:
	var path: String = _changes_stream.path_of(panel)
	if path.is_empty():
		return
	match id:
		"eol_restore":
			restore_line_endings(PackedStringArray([path]))
		"bom_restore":
			restore_bom(PackedStringArray([path]))
		"resolve":
			resolve_in_one_file(path)
		_:
			if ops != null and _is_conflict_info(session.slot_diff_info(_changes_stream.slot_of(panel))):
				_unsaved.before_action(func() -> void: ops.resolve_file(path, id), PackedStringArray([path]))


## Turns All files off (saved) and opens `path`'s resolver.
func resolve_in_one_file(path: String) -> void:
	var index: int = session.change_index(path) if session != null else -1
	Actions.run_action(&"changes.all_files")
	if index >= 0:
		_list.select_only(index)
		_list.scroll_to_row(index)


## Changes' or the shelves' files turned into a tree or a list.
func _on_tree_changed(tree: String) -> void:
	if tree == "changes":
		reload()
	elif tree == "shelf" and not _shelf_files.oid.is_empty():
		_shelf_files.reload()


## Re-reads the list from the session (after every status change).
func reload() -> void:
	if not is_node_ready():
		return
	var had_focus: bool = _list.has_focus()
	_update_group_mode()
	_reload_list()
	# A last-shelf restore can remove the shelf before the status refresh
	# brings files back. Select the first arriving file without stealing focus.
	if not _shelves_mode:
		_list.ensure_cursor()
	_update_header()
	_update_empty()
	_update_hint()
	if had_focus and _list.row_count() == 0:
		focus_files()
	if _list.cursor < 0 and not _showing_shelf:
		_clear_diff()
	if _want_conflict_until > 0:
		_show_wanted_conflict()
	_update_loading()
	# The branch may have changed, and with it the shelves that are its own.
	reload_shelves()


## The list's loading indicator, from whether a status is known and whether
## one is being read, and the line saying which file a held status waits for.
func _update_loading() -> void:
	_update_held()
	if session == null or _shelves_mode:
		_loading.hide_loading()
	elif not session.has_status():
		_loading.show_loading(true, tr("Reading changes…"))
	elif session.status_refreshing():
		_loading.show_loading(false, tr("Updating…"))
	else:
		_loading.hide_loading()


func _update_held() -> void:
	var file: String = "" if session == null or _shelves_mode else session.status_held_file()
	_held_bar.visible = not file.is_empty()
	if file.is_empty():
		return
	_held_label.text = tr("Waiting for %s to settle") % file.get_file()
	_held_label.tooltip_text = file


func _build_held_bar() -> void:
	_held_bar.theme_type_variation = &"OfferBar"
	_held_bar.visible = false
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"ListHeaderRow"
	_held_bar.add_child(row)
	row.add_child(LoadingSpinner.new())
	_held_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_held_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_held_label.mouse_filter = Control.MOUSE_FILTER_PASS
	row.add_child(_held_label)
	_files.add_child(_held_bar)
	_files.move_child(_held_bar, _list_header.get_index() + 1)


## The line under the list header while a held status waits for a file
## (smoke tests and screenshots).
func held_bar() -> Control:
	return _held_bar


func held_text() -> String:
	return _held_label.text if _held_bar.visible else ""


## The list's loading indicator (smoke tests and screenshots).
func loading_indicator() -> LoadingIndicator:
	return _loading


## Focuses the list (cursor on its first row if none), the filter when it
## hides every file, or the summary when there is nothing to list.
func focus_files() -> void:
	if _has_no_shelves():
		if _empty.first_button() != null:
			_empty.first_button().grab_focus()
		return
	if _shelves_mode:
		_shelves.focus_band()
		return
	if _list.row_count() > 0:
		_list.grab_focus()
		_list.ensure_cursor()
	elif has_changes():
		_filter.focus_text()
	else:
		_commit_box.focus_summary()


func focus_message() -> void:
	_commit_box.focus_summary()


func diff_view_focused() -> bool:
	return _diff_view.has_focus()


## Picks the highlighted diff lines, or leaves them out when all are picked.
## Returns whether anything changed.
func toggle_diff_lines() -> bool:
	var card: DiffPanel = _focused_card()
	if card != null:
		toggle_card_lines(card)
		return true
	if session == null or shows_changes_stream() or not session.can_pick_lines():
		return false
	var lines: PackedInt32Array = _diff_view.selected_or_cursor()
	if lines.is_empty():
		return false
	if not _group_label.is_empty():
		_open_group_menu({"slot": "changes", "lines": lines}, _diff_view)
		return true
	if _unsaved.blocks():
		_unsaved.before_action(toggle_diff_lines)
		return false
	return session.pick_lines(lines, not _diff_view.selection_fully_picked())


func pick_all(include: bool) -> void:
	if session == null:
		return
	if not _group_label.is_empty():
		var paths: PackedStringArray = session.change_paths(0, session.shown_change_count())
		if not paths.is_empty():
			_open_group_menu({"paths": paths}, _list_header.check())
		return
	_unsaved.before_action(func() -> void: session.pick_all(include))


## A number button's Move to group menu for `targets` (`{paths}` or `{slot,
## lines}`), at the pointer for a click, else under `source`'s cursor row
## (Space, Enter). Unsaved typing in the files moved is saved (or not) first.
func _open_group_menu(targets: Dictionary, source: Control, paths: PackedStringArray = PackedStringArray()) -> void:
	var at: Vector2 = _menu_point(source)
	var touched: PackedStringArray = paths if not paths.is_empty() \
			else targets.get("paths", PackedStringArray([current_path()])) as PackedStringArray
	_unsaved.before_action(func() -> void: _groups.open_row_move_menu(targets, at), touched)


func _menu_point(source: Control) -> Vector2:
	var mouse: Vector2 = source.get_local_mouse_position()
	if Input.is_mouse_button_pressed(MOUSE_BUTTON_LEFT) and Rect2(Vector2.ZERO, source.size).has_point(mouse):
		return source.get_screen_transform() * mouse
	var y: float = source.size.y
	var rows: VirtualList = source as VirtualList
	if rows != null and rows.cursor >= 0:
		y = rows.row_top(rows.cursor) - rows.scroll_offset() + rows.row_height()
	return source.get_screen_transform() * Vector2(0.0, clampf(y, 0.0, source.size.y))


## The commit group view's number buttons on the list, its header, the diff
## and the cards: the view's group number, a dash in Ungrouped's, check
## boxes without groups; the pick filters are greyed while groups are.
func _update_group_mode() -> void:
	var view: Dictionary = session.commit_group_view() if session != null else {}
	var label: String = ""
	if not view.is_empty():
		label = PickPainter.UNGROUPED if bool(view["ungrouped"]) else str(int(view["number"]))
	if label == _group_label:
		return
	var grouped: bool = not label.is_empty()
	var was_grouped: bool = not _group_label.is_empty()
	_group_label = label
	_list.group_label = label
	_list_header.check().group_label = label
	_diff_view.group_label = label
	_changes_stream.group_label = label
	if grouped != was_grouped:
		var popover: OptionsPopover = _filter.options_popover()
		for id: String in ["included", "excluded"]:
			popover.set_disabled(id, "Not with commit groups" if grouped else "")


## The group view shows nothing (its lines all moved): say so, with Show
## ungrouped while some lines are.
func _show_empty_group() -> void:
	var ungrouped: bool = session.ungrouped_count() > 0 and not bool(session.commit_group_view().get("ungrouped", false))
	_no_match.show_compact(&"GitCommit", "No changes in this group", "Show ungrouped" if ungrouped else "",
			func() -> void: _group_chips.pick(-1), &"")


## The highlighted file's path (worktree-relative), or "".
func current_path() -> String:
	return _list.path_at(_list.cursor)


## Selects changed file `path` alone and scrolls to it, clearing the filter
## when it hides the file and opening the Folded files group that folds it
## (the palette's file entries). False when `path` is not changed.
func reveal_path(path: String) -> bool:
	if session == null or path.is_empty():
		return false
	var index: int = session.change_index(path)
	if index < 0 and session.change_group_of(path).is_empty():
		_filter.clear_filters()
		index = session.change_index(path)
	if index < 0:
		var group: String = session.change_group_of(path)
		if group.is_empty():
			return false
		if not session.set_folded_open("changes", group, true):
			return false
		_reload_list()
		index = session.change_index(path)
	if index < 0:
		return false
	_list.select_only(index)
	_list.scroll_to_row(index)
	return true


func show_file() -> void:
	var path: String = current_path()
	if not path.is_empty():
		OS.shell_show_in_file_manager(_absolute(path))


## Whether the working copy has the highlighted file (not deleted).
func is_file_on_disk() -> bool:
	var path: String = current_path()
	return not path.is_empty() and is_on_disk(_absolute(path))


## Whether `path` (absolute, or "") is there: a file, or the folder of a
## submodule or a nested repository.
static func is_on_disk(path: String) -> bool:
	return not path.is_empty() and (FileAccess.file_exists(path) or DirAccess.dir_exists_absolute(path))


func _absolute(path: String) -> String:
	return session.toplevel().path_join(path)


## Discard…: from a file's or the diff's menu or a shortcut, the diff's
## selected lines when the diff has focus, else the highlighted file; else
## (the list header's menu, the palette) the checked files, or every listed
## file when none is checked. Asks first (`RepoOps.confirm_discard`); back
## to the last commit, and `undo_discard` brings them back, untracked files
## included.
func discard() -> void:
	if session == null:
		return
	if _acts_on_file():
		if FolderTarget.is_set():
			_discard_paths(FolderTarget.files)
			return
		if _diff_view.has_focus() or _focused_card() != null:
			_discard_lines()
			return
		var rows: PackedInt32Array = PackedInt32Array()
		for index: int in _list.highlighted_rows():
			var data: Dictionary = _list.row(index)
			if not bool(data.get("ignored", false)) and (not FoldingFileList.is_folder(data) or _folder_of_changes(data)):
				rows.append(index)
		_discard_paths(_list.paths(rows))
		return
	var checked: PackedStringArray = session.shown_picked_paths()
	_discard_paths(checked if not checked.is_empty() else session.shown_change_paths())


func can_discard() -> bool:
	return _acts_on_file() or (session != null and session.shown_change_count() > 0)


func _discard_paths(paths: PackedStringArray) -> void:
	if paths.is_empty() or ops == null:
		return
	if _unsaved.blocks(paths):
		_unsaved.before_action(_discard_paths.bind(paths), paths)
		return
	ops.confirm_discard(_files_of(paths), func() -> void:
		var job: int = session.discard_paths(paths)
		if feedback != null:
			feedback.track(session, job, "Discarding", tr("Discarded the changes in %s") % _describe(paths),
					null, Callable(), undo_discard), _commit_box.is_amend(), 0, DISCARD_FORM_ROWS)


## `paths` as `{path, code, original_path}` for the discard form, with each
## file's change code (a file in a closed Folded files group included).
func _files_of(paths: PackedStringArray) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for file: Dictionary in session.change_codes(paths):
		out.append(file)
	return out


## Restore line endings: the files get back the line endings (and final
## newline) they had, keeping their text, with Undo like a discard. `paths`
## defaults to the highlighted files, or the diff's file from the diff.
func restore_line_endings(paths: PackedStringArray = PackedStringArray()) -> void:
	if paths.is_empty():
		paths = _restore_paths()
	if session == null or not session.can_restore_line_endings(paths):
		return
	if _unsaved.blocks(paths):
		_unsaved.before_action(restore_line_endings.bind(paths), paths)
		return
	var job: int = session.restore_line_endings(paths)
	if feedback != null:
		feedback.track(session, job, "Restoring line endings", tr("Restored line endings in %s") % _describe(paths),
				null, Callable(), undo_discard)


func can_restore_line_endings() -> bool:
	return session != null and session.can_restore_line_endings(_restore_paths())


## Restore BOM: the files get back the UTF-8 byte order mark they had (an
## added one goes, a removed one comes back), with Undo like a discard.
## `paths` defaults to the highlighted files, or the diff's file from the
## diff.
func restore_bom(paths: PackedStringArray = PackedStringArray()) -> void:
	if paths.is_empty():
		paths = _restore_paths()
	if session == null or not session.can_restore_bom(paths):
		return
	if _unsaved.blocks(paths):
		_unsaved.before_action(restore_bom.bind(paths), paths)
		return
	var job: int = session.restore_bom(paths)
	if feedback != null:
		feedback.track(session, job, "Restoring BOM", tr("Restored the BOM in %s") % _describe(paths),
				null, Callable(), undo_discard)


func can_restore_bom() -> bool:
	return session != null and session.can_restore_bom(_restore_paths())


func _restore_paths() -> PackedStringArray:
	var focus: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	if focus != null and (focus == _diff_view or _diff_panel.is_ancestor_of(focus)):
		var path: String = String(session.diff_info().get("path", ""))
		return PackedStringArray([path]) if not path.is_empty() else PackedStringArray()
	var card: DiffPanel = _focused_card()
	if card != null:
		return PackedStringArray([_changes_stream.path_of(card)])
	return _list.paths(_list.highlighted_rows())


func can_undo_discard() -> bool:
	return session != null and session.can_undo_discard()


## Whether Undo discard would take back an applied patch.
func undo_discard_is_patch() -> bool:
	return session != null and session.newest_discard_is_patch()


func undo_discard() -> void:
	if can_undo_discard():
		session.undo_discard()


## The diff's unsaved edits (the questions and Save).
func unsaved() -> UnsavedEdits:
	return _unsaved


## Saves the file typed in the diff (Ctrl+S).
func save_file() -> void:
	_unsaved.save()


func can_save_file() -> bool:
	return _unsaved.is_dirty()


## Edit → Undo of a save: the file gets back what it held before the save;
## an edited file keeps its text, unsaved again.
func undo_save() -> void:
	if session == null:
		return
	var job: int = session.undo_save()
	if feedback != null and job >= 0:
		feedback.track(session, job, "Undoing save", "", _diff_panel)


## The discard form (`RepoOps.confirm_discard`), for tests.
func discard_form() -> FormDialog:
	return ops.form() if ops != null else null


## Commits; with `push`, pushes the branch once the commit succeeds.
func commit(push: bool = false) -> bool:
	return _commit_box.commit(null, push)


func begin_amend(target: Dictionary) -> void:
	_commit_box.begin_amend(target)
	focus_message()


# --- Conflicts (UX.md Conflict resolver) ------------------------------------

## Whether `info` is a conflicted file's resolver (or the diff of the side
## that changed a file the other side deleted, under its choices).
static func _is_conflict_info(info: Dictionary) -> bool:
	return String(info.get("kind", "")) == "conflict" or info.has("conflict_bar")


## The panel the resolver actions act on: in All files mode the card the
## diff actions act on, when it is a resolver; else One file's diff.
func _resolver_panel() -> DiffPanel:
	if session == null:
		return null
	if not shows_changes_stream():
		return _diff_panel if _is_conflict_info(session.diff_info()) else null
	var panel: DiffPanel = _changes_stream.focused_panel()
	if panel != null and _is_conflict_info(session.slot_diff_info(_changes_stream.slot_of(panel))):
		return panel
	return null


## The diff slot `panel` shows (`changes` for One file's).
func _slot_of(panel: DiffPanel) -> String:
	return "changes" if panel == _diff_panel else _changes_stream.slot_of(panel)


## Whether the diff pane shows a conflicted file's resolver (in All files
## mode, as the card the diff actions act on).
func is_conflict_shown() -> bool:
	return _resolver_panel() != null


## The conflicted file the resolver shows, or "".
func conflict_path() -> String:
	var panel: DiffPanel = _resolver_panel()
	return String(session.slot_diff_info(_slot_of(panel)).get("path", "")) if panel != null else ""


## Whether the resolver shows conflict blocks (not a card).
func has_conflict_blocks() -> bool:
	return _has_blocks(_resolver_panel())


func _has_blocks(panel: DiffPanel) -> bool:
	return _block_count(panel) > 0


## The conflict blocks left in `panel`'s file.
func _block_count(panel: DiffPanel) -> int:
	if panel == null:
		return 0
	var info: Dictionary = session.slot_diff_info(_slot_of(panel))
	return int((info.get("conflict", {}) as Dictionary).get("blocks", 0))


## Whether F8 has somewhere to go: the resolver's blocks, or in All files
## mode any conflicted card.
func can_step_conflict() -> bool:
	if session == null:
		return false
	if not shows_changes_stream():
		return has_conflict_blocks()
	for index: int in _changes_stream.entry_count():
		if _changes_stream.entry_conflicted(index):
			return true
	return false


## Highlights the first conflicted file (conflicts are listed first) and
## moves into its resolver (in All files mode, its card's first block).
func open_first_conflict() -> void:
	_want_conflict_until = Time.get_ticks_msec() + CONFLICT_WAIT_MSEC
	reload()


## Highlights the first conflicted file once the list has one.
func _show_wanted_conflict() -> void:
	if _list.row_count() == 0 or not bool(_list.row(0).get("conflicted", false)):
		# The status listing the conflicts may not have arrived yet.
		if Time.get_ticks_msec() > _want_conflict_until:
			_want_conflict_until = 0
		return
	_want_conflict_until = 0
	_list.select_only(0)
	_list.scroll_to_row(0)
	if shows_changes_stream():
		_changes_stream.open_conflict(_changes_stream.file_of_path(_list.path_at(0)))
		return
	_diff_view.grab_focus()


## The block the keyboard acts on: the one at the diff's cursor, else the first.
func current_block() -> int:
	var panel: DiffPanel = _resolver_panel()
	var view: DiffView = panel.view() if panel != null else _diff_view
	var block: int = view.row_block(view.cursor) if view.cursor >= 0 else -1
	return block if block >= 0 else 0


## Resolves conflict `block` of the file the resolver shows (or `panel`'s:
## `ours`, `theirs`, `ours_theirs`, `theirs_ours`). Unsaved edits of that
## file are saved first; another card's edits stay as they are.
func resolve_block(block: int, choice: String, panel: DiffPanel = null) -> void:
	if panel == null:
		panel = _resolver_panel()
	if not _has_blocks(panel) or ops == null or block < 0:
		return
	var path: String = String(session.slot_diff_info(_slot_of(panel)).get("path", ""))
	var paths: PackedStringArray = PackedStringArray([path])
	if _unsaved.blocks(paths):
		_unsaved.before_action(resolve_block.bind(block, choice, panel), paths)
		return
	var view: DiffView = panel.view()
	var header: int = view.find_block_header(-1, true, block)
	var lines: Vector2i = view.block_side_lines(block)
	var names: PackedStringArray = view.side_names
	var count: int = {"ours": lines.x, "theirs": lines.y}.get(choice, lines.x + lines.y)
	var text: String = {"ours": tr("Used %s") % names[0], "theirs": tr("Used %s") % names[1]}.get(choice, tr("Used both"))
	if panel == _diff_panel:
		_jump_to_block = true
		_choice = [header, count, text] if header >= 0 else []
	else:
		_card_choices[path] = [header, count, text, _block_count(panel)]
		var rows: PackedInt32Array = _choice_rows.get(path, PackedInt32Array())
		rows.append(header)
		_choice_rows[path] = rows
	if ops.resolve_block(path, block, choice) < 0:
		_choice_refused(path, panel)


## A block choice core refused (the file no longer holds what its resolver
## showed): no strip or cursor move waits for it, and an error says so, as
## when the write finds the file changed.
func _choice_refused(path: String, panel: DiffPanel) -> void:
	if panel == _diff_panel:
		_jump_to_block = false
		_choice = []
	else:
		_card_choices.erase(path)
		var rows: PackedInt32Array = _choice_rows.get(path, PackedInt32Array())
		if not rows.is_empty():
			rows.resize(rows.size() - 1)
			_choice_rows[path] = rows
	if feedback != null and feedback.toasts != null:
		feedback.toasts.show_toast("%s: %s" % [session.repo_path().get_file(), tr("the file changed since it was shown")],
				tr("%s changed since its conflicts were shown; check them and try again") % path)


## Moves the cursor to the next (or previous) conflict block: in All files
## mode across the conflicted cards.
func step_conflict(forward: bool) -> void:
	if shows_changes_stream():
		_changes_stream.step_conflict(forward)
		return
	var row: int = _diff_view.find_block_header(_diff_view.cursor if _diff_view.cursor >= 0 else -1, forward)
	if row >= 0:
		_diff_view.grab_focus()
		_diff_view.select_only(row)


## A card's previous / next buttons: from that card's cursor.
func _step_card_conflict(panel: DiffPanel, forward: bool) -> void:
	panel.view().grab_focus()
	_changes_stream.step_conflict(forward)


## Undoes the last block choice; in All files mode its card comes into view
## with the cursor on the block that came back.
func undo_block_choice() -> void:
	if ops == null or session == null:
		return
	var path: String = session.last_block_choice_path()
	if shows_changes_stream() and not path.is_empty():
		var rows: PackedInt32Array = _choice_rows.get(path, PackedInt32Array())
		var row: int = rows[rows.size() - 1] if not rows.is_empty() else -1
		if not rows.is_empty():
			rows.resize(rows.size() - 1)
			_choice_rows[path] = rows
		_card_choices.erase(path)
		_undone = {"path": path, "row": row}
		var file: int = _changes_stream.file_of_path(path)
		if file >= 0:
			_changes_stream.scroll_to_file(file)
	var job: int = ops.undo_block_choice()
	if not _undone.is_empty():
		_undone["job"] = job


## An undo that failed (another program held the file) can be asked for
## again: its block's row waits for it.
func _on_undo_choice_finished(job: int, _label: String, ok: bool, _error: Dictionary) -> void:
	if ok or int(_undone.get("job", -1)) != job:
		return
	var path: String = String(_undone["path"])
	var row: int = int(_undone["row"])
	_undone = {}
	if row >= 0:
		var rows: PackedInt32Array = _choice_rows.get(path, PackedInt32Array())
		rows.append(row)
		_choice_rows[path] = rows


func _on_block_action(block: int, action: String, panel: DiffPanel = null) -> void:
	if panel == null:
		panel = _diff_panel
	if action != "both":
		resolve_block(block, action, panel)
		return
	var view: DiffView = panel.view()
	var names: PackedStringArray = view.side_names
	_both_menu.fill([
		ActionMenu.item(tr("%s first") % names[0], resolve_block.bind(block, "ours_theirs", panel)),
		ActionMenu.item(tr("%s first") % names[1], resolve_block.bind(block, "theirs_ours", panel))])
	# Under the header's Both ▾ button.
	var button: Rect2 = view.block_button_rect(view.find_block_header(-1, true, block), "both")
	_both_menu.open_at(view.get_screen_position() + button.position + Vector2(0.0, button.size.y))


## Show base: shows the base between the sides (in every resolver), or
## (markers without one) offers to recreate the conflicts with it.
func _on_base_requested(shown: bool, panel: DiffPanel = null) -> void:
	if panel == null:
		panel = _diff_panel
	var info: Dictionary = session.slot_diff_info(_slot_of(panel))
	var conflict: Dictionary = info.get("conflict", {})
	if not shown or bool(conflict.get("has_base", false)):
		session.show_conflict_base(shown)
		return
	panel.base_button().set_pressed_no_signal(false)
	if ops != null:
		var path: String = String(info.get("path", ""))
		_unsaved.before_action(func() -> void: ops.recreate_with_base(path), PackedStringArray([path]))


## A card's info before its panel shows it: a resolver's side names and
## tips (its view takes the names too).
func _conflict_info(panel: DiffPanel, info: Dictionary) -> Dictionary:
	if not _is_conflict_info(info):
		return info
	var names: PackedStringArray = _side_names(info.get("conflict", {}) if String(info.get("kind", "")) == "conflict" else {})
	panel.view().side_names = names
	info["side_names"] = names
	info["code"] = "U"
	if String(info.get("kind", "")) == "conflict":
		info["side_tips"] = _side_tips()
		info["notes"] = PackedStringArray()
	return info


## A card showed its file again: after a block choice, the "Used ours"
## strip and the cursor on the card's next block, or (none left) on the
## next conflicted card's first; after Undo, the block that came back.
func _on_card_shown(panel: DiffPanel) -> void:
	var info: Dictionary = session.slot_diff_info(_changes_stream.slot_of(panel))
	if String(info.get("state", "")) != "ready":
		return
	var path: String = _changes_stream.path_of(panel)
	var view: DiffView = panel.view()
	if not _undone.is_empty() and String(_undone["path"]) == path and _has_blocks(panel):
		var row: int = int(_undone["row"])
		_undone = {}
		if row >= 0:
			_changes_stream.center_card_row(_changes_stream.file_of(panel), row)
			view.grab_focus()
			view.select_only(row)
		return
	if not _card_choices.has(path):
		return
	var choice: Array = _card_choices[path]
	# A showing from before the choice landed (as many blocks as then)
	# leaves it waiting for the one after.
	if _has_blocks(panel) and _block_count(panel) >= int(choice[3]):
		return
	_card_choices.erase(path)
	if not _has_blocks(panel):
		_changes_stream.step_conflict.call_deferred(true, false, _changes_stream.file_of(panel))
		return
	if int(choice[0]) >= 0:
		view.show_choice(int(choice[0]), int(choice[1]), String(choice[2]))
	var next: int = view.find_block_header(maxi(-1, view.cursor - 1), true)
	if next >= 0:
		view.select_only(next)


func has_changes() -> bool:
	return session != null and session.change_count() > 0


func _discard_lines() -> void:
	var card: DiffPanel = _focused_card()
	if card != null:
		_discard_card_lines(card)
		return
	if not session.can_apply_lines("discard"):
		return
	var rows: PackedInt32Array = _diff_view.selected_or_cursor()
	if rows.is_empty():
		return
	if _unsaved.blocks():
		_unsaved.before_action(_discard_lines)
		return
	if ops == null:
		return
	var path: String = String(session.diff_info().get("path", ""))
	ops.confirm_discard(_files_of(PackedStringArray([path])),
			func() -> void: session.apply_lines("discard", rows), false, rows.size())


## Discards the highlighted lines of a Changes card (asks first).
func _discard_card_lines(card: DiffPanel) -> void:
	var slot: String = _changes_stream.slot_of(card)
	if not session.can_apply_slot_lines(slot, "discard") or ops == null:
		return
	var rows: PackedInt32Array = card.view().selected_or_cursor()
	if rows.is_empty():
		return
	var path: String = _changes_stream.path_of(card)
	if _unsaved.blocks(PackedStringArray([path])):
		_unsaved.before_action(_discard_card_lines.bind(card), PackedStringArray([path]))
		return
	ops.confirm_discard(_files_of(PackedStringArray([path])),
			func() -> void: session.apply_slot_lines(slot, "discard", rows), false, rows.size())


static func _describe(paths: PackedStringArray) -> String:
	return paths[0].get_file() if paths.size() == 1 else TranslationServer.translate("%d files") % paths.size()


## "N changed files" ("2 of N" while the filter hides some), the check-all box (dimmed
## while a merge or cherry-pick decides what is committed) and, during an
## operation with conflicts, "1 of 2 resolved"; under the filter, hidden
## without changes (the empty state beside the list says so).
func _update_header() -> void:
	var count: int = session.change_count() if session != null else 0
	var ignored: int = session.shown_ignored_count() if session != null else 0
	var shown: int = _list.row_count() - ignored
	# A commit group view lists its own files: counted as a filter would.
	var filtered: bool = _filter_hides() or not _group_label.is_empty()
	_filter_bar.visible = (count > 0 or _filter.is_active()) and not _shelves_mode
	_list_header.visible = count > 0 and not _shelves_mode
	var text: String = ListHeader.count_text(count, "changed file")
	var header: String = tr("%d of %s") % [shown, text] if filtered and shown != count else text
	if ignored > 0:
		header = tr("%s, %d ignored") % [header, ignored]
	_list_header.set_text(header)
	_no_match.visible = count > 0 and shown + ignored == 0
	if _no_match.visible:
		if not _group_label.is_empty() and not _filter_hides():
			_show_empty_group()
		else:
			_no_match.show_no_match(func() -> void: _filter.clear_filters())
	var state: String = session.selection_state() if session != null else "none"
	var what: String = tr("every shown file") if filtered else tr("every file")
	var locked: bool = session != null and session.commit_mode() in ["merge", "cherry_pick"]
	var tip: String = tr("The commit takes every merged change") if locked \
			else (tr("Leave out ") if state == "all" else tr("Include ")) + what
	if not _group_label.is_empty():
		tip = tr("Move to group")
	_list_header.show_check(state, tip)
	_list_header.check().dim = locked
	_update_conflict_status()


## "1 of 2 resolved" in the list header while an operation has conflicts.
func _update_conflict_status() -> void:
	var info: Dictionary = session.operation_info() if session != null else {}
	var left: int = int(info.get("conflicts", 0))
	var resolved: int = int(info.get("resolved", 0))
	if left + resolved == 0:
		_list_header.hide_status()
		return
	var text: String = tr("%d of %d resolved") % [resolved, left + resolved]
	if left == 0:
		_list_header.show_status(AppTheme.icon(&"StatusSuccess"), text,
				get_theme_color(&"resolved_color", FileRowPainter.THEME_TYPE), tr("Every conflicted file is resolved"))
	else:
		_list_header.show_status(FileRowPainter.code_icon("U"), text, FileRowPainter.code_color(self, "U"),
				tr("Conflicted files resolved: %d of %d") % [resolved, left + resolved])


## The file of the All files card with unsaved typing, or "".
func _card_draft_path() -> String:
	if session == null or not shows_changes_stream():
		return ""
	var status: Dictionary = session.draft_status()
	if not bool(status.get("dirty", false)) or String(status.get("slot", "")) == "changes":
		return ""
	return String(status.get("path", ""))


## Keeps the filter as applied, for a question's Cancel to put back.
func _remember_filter() -> void:
	_filter_text = _filter.text()
	_filter_options = _filter.options()
	_filter_changed = _filter.changed_options()


## Cancel on the question a filter asked: the field as the filter it last
## applied, focused with its caret at the end.
func _restore_filter() -> void:
	var options: PackedStringArray = _filter.options()
	_filter_asking = true
	for id: String in options:
		if not _filter_options.has(id):
			_filter.set_option(id, false)
	for id: String in _filter_options:
		if not options.has(id):
			_filter.set_option(id, true)
	_filter.set_text(_filter_text)
	_filter_asking = false
	var box: LineEdit = _filter.text_box()
	box.grab_focus()
	box.deselect()
	box.caret_column = box.text.length()


## Before a group or folder of the list closes: a card with unsaved typing
## it would hide asks first.
func _before_list_close(index: int, close: Callable) -> void:
	var edited: String = _card_draft_path()
	var data: Dictionary = _list.row(index) if index >= 0 else {}
	var holds: bool = false
	if not edited.is_empty():
		if index < 0:
			holds = edited.contains("/")
		elif FoldingFileList.is_folder(data):
			holds = edited.begins_with(String(data.get("path", "")).trim_suffix("/") + "/")
		else:
			holds = session.change_group_of(edited) == String(data.get("name", ""))
	if holds:
		_unsaved.leave(close)
	else:
		close.call()


## Whether the filter hides changed files: text, or a kind or pick turned
## off (Ignored files alone adds rows).
func _filter_hides() -> bool:
	if not _filter.text().strip_edges().is_empty():
		return true
	var changed: PackedStringArray = _filter.changed_options()
	changed.erase("ignored")
	return not changed.is_empty()


## Whether including or leaving out a file can change what the filter shows.
func _filter_uses_picks() -> bool:
	var ids: PackedStringArray = _filter.options()
	return ("included" in ids) != ("excluded" in ids)


## Whether a file moving between Modified and Line endings can change what
## the filter shows.
func _filter_splits_endings() -> bool:
	var ids: PackedStringArray = _filter.options()
	return ("modified" in ids) != ("endings" in ids)


func _apply_filter() -> void:
	if session == null:
		return
	var edited: String = _card_draft_path()
	var shown: bool = not edited.is_empty() and session.change_index(edited) >= 0
	session.set_change_filter(_filter.text(), _filter.changed_options())
	if _filter_asking:
		# The question is open: its answer applies the field as it is then.
		session.set_change_filter(_filter_text, _filter_changed)
		return
	if shown and session.change_index(edited) < 0:
		# This would hide the card with unsaved typing: asked first (once,
		# at the keystroke that hides it).
		session.set_change_filter(_filter_text, _filter_changed)
		_filter_asking = true
		_unsaved.leave(func() -> void:
			_filter_asking = false
			_apply_filter(),
		func() -> void:
			_filter_asking = false
			_restore_filter())
		return
	_remember_filter()
	_reload_list()
	_update_header()
	# The button counts picked files the filter hides.
	_commit_box.update_state()
	if _list.cursor < 0 and not _showing_shelf:
		_clear_diff()


## With no changes, suggested actions replace the diff (UX.md empty state).
func _update_empty() -> void:
	var no_shelves: bool = _has_no_shelves()
	var focused: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	var lost_focus: bool = no_shelves and _shelves.visible and focused != null \
			and (focused == _shelves or _shelves.is_ancestor_of(focused) or _shelf_files_box.is_ancestor_of(focused))
	_shelves.visible = _shelves_mode and not no_shelves
	_shelf_files_box.visible = _shelves_mode and not no_shelves
	if _shelves_mode:
		var has_shelf: bool = not _shelf_oid.is_empty()
		_empty.visible = no_shelves
		_shelf_files_split.visible = has_shelf or no_shelves
		_update_diff_area(has_shelf and not no_shelves)
		if no_shelves:
			_show_no_shelves()
			if lost_focus:
				focus_files()
		return
	# Until the first status arrives nothing is known: the list shows loading.
	var empty: bool = session != null and session.has_status() and session.change_count() == 0
	_empty.visible = empty
	_update_diff_area(not empty)
	_shelf_files_split.visible = true
	if not empty:
		return
	var badge: Dictionary = session.badge()
	var ahead: int = int(badge.get("ahead", 0))
	var behind: int = int(badge.get("behind", 0))
	var actions: Array[Dictionary] = []
	if ahead > 0 and behind > 0:
		actions.append({"id": &"sync.sync", "label": "Sync", "icon": &"Reload", "ahead": ahead, "behind": behind})
	elif behind > 0:
		actions.append({"id": &"sync.sync", "label": "Pull", "icon": &"GitPull", "behind": behind})
	elif ahead > 0:
		var label: String = "Publish" if bool(badge.get("unpublished", false)) else "Push"
		actions.append({"id": &"sync.sync", "label": label, "icon": &"GitPush", "ahead": ahead})
	actions.append({"id": &"repo.open_terminal", "label": "Open terminal"})
	actions.append({"id": &"task.new", "label": "New worktree"})
	_empty.set_icon(&"StatusSuccess")
	_empty.show_state("No local changes", "", actions)


## Whether Shelves is shown for a repository without shelves (read, and
## none): one empty state takes the whole page.
func _has_no_shelves() -> bool:
	return _shelves_mode and session != null and session.shelves_read() and _shelves.shelf_count() == 0


## "No shelves", with Shelve… while there are local changes. Shelve… is a
## Changes action, so the button calls it here.
func _show_no_shelves() -> void:
	var offers: bool = session.shown_change_count() > 0
	if _empty.title_key() == "No shelves" and (_empty.first_button() != null) == offers:
		return
	_empty.set_icon(&"GitShelf")
	_empty.show_state("No shelves", "", [])
	if offers:
		_empty.add_button("Shelve…", ActionRegistry.ICONS[&"changes.shelve"], shelve)


## A merge or other operation started or ended: the list's order, locked
## checkboxes and header follow it.
func _on_operation_changed() -> void:
	_update_group_mode()
	_reload_list()
	_update_header()


func _on_selection_changed() -> void:
	# With "Included" or "Excluded" off, a toggled file may leave the list; a
	# file found resolved moves among the conflicts, one found changing only
	# its line endings moves from Modified to Line endings; a commit group
	# view lists the files it holds lines of.
	var viewed: bool = not _group_label.is_empty()
	_update_group_mode()
	viewed = viewed or not _group_label.is_empty()
	if viewed or _filter_uses_picks() or not session.operation_info().is_empty() or _filter_splits_endings():
		_reload_list()
	else:
		_list.reload_picks()
	_diff_view.invalidate()
	_changes_stream.refresh_picks()
	_update_header()
	_commit_box.update_state()


## Context menu for the list or the diff: the actions that apply right now.
func _show_menu(_row: int, at_position: Vector2, source: Control) -> void:
	# The files' menu acts on the highlighted file: open it, resolve it, ignore
	# it, then shelve or discard it (the header's Shelve… and Discard… take
	# the checked files).
	_menu_on_diff = source is DiffView
	var ids: Array = Menus.changed_file(_ignore_menu(), [&"changes.move_to_new_group", _groups.move_menu()])
	if source is DiffView:
		ids = Menus.diff([&"changes.move_to_new_group", _groups.move_menu(), &"", &"changes.restore_line_endings",
				&"changes.restore_bom", &"changes.shelve_lines", &"changes.discard", &"changes.undo_discard"])
		if has_conflict_blocks():
			ids = Menus.conflict_block()
	elif _list.is_group_row(_list.cursor):
		ids = Menus.folded_group()
	elif _list.is_folder_row(_list.cursor):
		var folder: Dictionary = _list.row(_list.cursor)
		_open_folder_menu(String(folder["path"]), int(folder.get("count", 0)), _list.folder_paths(_list.cursor)
				if _folder_of_changes(folder) else PackedStringArray(), source.get_screen_position() + at_position)
		return
	elif _highlights_ignored():
		# An ignored file is not a change: it can only be opened or brought back.
		ids = Menus.hidden_edits_file() if can_show_edits() else Menus.ignored_file()
	var count: int = _list.highlighted_rows().size()
	if not source is DiffView and count > 1:
		ids.push_front(ActionMenu.title(tr("%d files") % count))
	_open_menu(ids, source.get_screen_position() + at_position, &"row")


## The menu of `folder` with `count` files listed, at `at` (screen): what
## changes them acts on `files`, and is left out without any.
func _open_folder_menu(folder: String, count: int, files: PackedStringArray, at: Vector2) -> void:
	var target: Callable = FolderTarget.scope(folder, files)
	var ids: Array = target.call(func() -> Array:
		return Menus.folder([], false) if files.is_empty() \
				else Menus.folder([&"changes.shelve", &"changes.discard"], true, _ignore_menu()))
	ids.push_front(Menus.files_title(count))
	_open_menu(ids, at, &"row", target)


## The Ignore ▸ submenu of the files' menu: the quick rules for the
## highlighted files, then the dialog. Left out when the files cannot be
## ignored.
func _ignore_menu() -> Variant:
	if not can_ignore():
		return &""
	return ActionMenu.dynamic(tr("Ignore"), func() -> Array:
		var paths: PackedStringArray = ignore_paths()
		var items: Array = []
		for kind: String in IGNORE_KINDS:
			var label: String = _ignore.quick_label(paths, kind)
			if not label.is_empty():
				items.append({"label": label, "run": ignore_quick.bind(kind), "icon": IGNORE_ICONS[kind]})
		if not items.is_empty():
			items.append({})
		items.append({"label": Actions.get_action(&"changes.ignore").menu_label,
			"run": func() -> void: Actions.run_action(&"changes.ignore"), "icon": &"GitIgnore"})
		# Not a rule: the files stay tracked, only their edits stop showing.
		if can_hide_edits():
			items.append({"label": Actions.get_action(&"changes.hide_edits").menu_label,
				"run": func() -> void: Actions.run_action(&"changes.hide_edits"), "icon": &"EditsHidden",
				"tooltip": tr("Keep tracked, but stop showing your local edits (git skip-worktree)")})
		return items, &"GitIgnore")


## The highlighted files that rules can ignore (none while one is conflicted
## or already ignored).
func ignore_paths() -> PackedStringArray:
	if FolderTarget.is_set():
		return FolderTarget.files
	var rows: PackedInt32Array = _list.highlighted_rows()
	for index: int in rows:
		var row: Dictionary = _list.row(index)
		if bool(row.get("conflicted", false)) or bool(row.get("ignored", false)) \
				or (FoldingFileList.is_folder(row) and not _folder_of_changes(row)):
			return PackedStringArray()
	return _list.paths(rows)


## Whether a highlighted row is an ignored file ("Ignored files").
func _highlights_ignored() -> bool:
	for index: int in _list.highlighted_rows():
		if bool(_list.row(index).get("ignored", false)):
			return true
	return false


## One ignored file is highlighted, with the rule behind it.
func can_stop_ignoring() -> bool:
	var rows: PackedInt32Array = _list.highlighted_rows()
	if session == null or _shelves_mode or rows.size() != 1:
		return false
	var row: Dictionary = _list.row(rows[0])
	return bool(row.get("ignored", false)) and row.has("ignored_source")


func stop_ignoring() -> void:
	if can_stop_ignoring():
		_ignore.stop_ignoring(_list.path_at(_list.highlighted_rows()[0]))


## The highlighted files "Hide my edits" can take: modified files the last
## commit has (none while one is conflicted, new or deleted).
func hide_edits_paths() -> PackedStringArray:
	if session == null or _shelves_mode:
		return PackedStringArray()
	var paths: PackedStringArray = ignore_paths()
	return paths if not paths.is_empty() and session.can_hide_edits(paths) else PackedStringArray()


func can_hide_edits() -> bool:
	return not hide_edits_paths().is_empty()


func hide_edits() -> void:
	var paths: PackedStringArray = hide_edits_paths()
	if not paths.is_empty():
		_ignore.hide_edits(paths)


## The highlighted rows, when every one is a file whose edits are hidden.
func shown_edits_paths() -> PackedStringArray:
	var rows: PackedInt32Array = _list.highlighted_rows()
	if session == null or _shelves_mode or rows.is_empty():
		return PackedStringArray()
	for index: int in rows:
		if not bool(_list.row(index).get("edits_hidden", false)):
			return PackedStringArray()
	return _list.paths(rows)


func can_show_edits() -> bool:
	return not shown_edits_paths().is_empty()


func show_edits() -> void:
	var paths: PackedStringArray = shown_edits_paths()
	if not paths.is_empty():
		_ignore.show_edits(paths)


func _on_ignore_rules_ready(_job: int) -> void:
	if "ignored" in _filter.options():
		_reload_list()
		_update_header()


# --- Folder hint ----------------------------------------------------------------

## The folder of untracked files the hint bar suggests ignoring, `{folder,
## count}`, or {} (none, kept for that folder, or turned off in Settings).
func ignore_hint() -> Dictionary:
	if session == null or not session.is_ready() or _shelves_mode or not bool(Core.settings().get("ignore_hint", true)):
		return {}
	var hint: Dictionary = session.ignore_hint()
	if hint.is_empty():
		return {}
	var kept: bool = int(Core.repo_ui_state(session.repo_path()).get(HINT_STATE + str(String(hint["folder"]).hash()), 0)) != 0
	return {} if kept else hint


func has_ignore_hint() -> bool:
	return not ignore_hint().is_empty()


## Adds the hinted folder to the root `.gitignore` (the quick folder rule).
func ignore_hint_folder() -> void:
	var hint: Dictionary = ignore_hint()
	if hint.is_empty():
		return
	var folder: String = String(hint["folder"])
	_ignore.ignore_folder(folder)


## Keeps the hinted folder: never suggests it again in this repository.
func dismiss_ignore_hint() -> void:
	var hint: Dictionary = ignore_hint()
	if not hint.is_empty():
		Core.set_repo_ui_state(session.repo_path(), HINT_STATE + str(String(hint["folder"]).hash()), 1)
	_update_hint()


## Turns the folder hint off everywhere (Settings → General brings it back).
func disable_ignore_hint() -> void:
	Core.set_settings({"ignore_hint": false})
	_update_hint()


func hint_bar() -> Control:
	return _hint_bar


func hint_menu() -> ActionMenu:
	return _hint_menu


## The close button's menu: keep this folder, or never suggest one.
func open_hint_menu() -> void:
	_hint_menu.popup(Rect2i(Vector2i(_hint_close.get_screen_position() + Vector2(0.0, _hint_close.size.y)), Vector2i.ZERO))


## The hint button's text and tooltip (for tests).
func hint_text() -> String:
	return "%s
%s" % [_hint_button.text, _hint_button.tooltip_text]


func _update_hint() -> void:
	var hint: Dictionary = ignore_hint()
	_hint_bar.visible = not hint.is_empty()
	if hint.is_empty():
		return
	var count: int = int(hint["count"])
	var folder: String = String(hint["folder"]) + "/"
	_hint_button.text = tr("Ignore %s") % folder
	_hint_button.tooltip_text = (tr("1 new file in %s, usually build output or downloads") % folder
			if count == 1 else tr("%d new files in %s, usually build output or downloads") % [count, folder])
	_hint_close.tooltip_text = tr("Keep %s") % folder
	_hint_menu.fill([ActionMenu.item(tr("Don't suggest %s again") % folder, dismiss_ignore_hint, &"Close"),
		ActionMenu.item(tr("Never suggest folders to ignore"), disable_ignore_hint, &"Tools")])
	_hint_menu.set_item_tooltip(1, tr("Back on in Settings → General"))


func _build_hint_bar() -> void:
	# Only the action: what it is about is in its tooltip.
	_hint_bar.theme_type_variation = &"OfferBar"
	_hint_bar.visible = false
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"ListHeaderRow"
	_hint_bar.add_child(row)
	_hint_button.icon = AppTheme.icon(&"GitIgnore")
	_hint_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_hint_button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_hint_button.flat = true
	_hint_button.pressed.connect(ignore_hint_folder)
	row.add_child(_hint_button)
	_hint_close.flat = true
	_hint_close.icon = AppTheme.icon(&"Close")
	_hint_close.pressed.connect(open_hint_menu)
	row.add_child(_hint_close)
	_hint_bar.add_child(_hint_menu)
	_files.add_child(_hint_bar)
	_files.move_child(_hint_bar, _offer_bar.get_index() + 1)


func can_ignore() -> bool:
	return session != null and not _shelves_mode and not ignore_paths().is_empty()


## Whether the quick rule `kind` (`file`, `extension`, `folder`) applies to
## the highlighted files.
func can_ignore_quick(kind: String) -> bool:
	return can_ignore() and not _ignore.quick_rule(ignore_paths(), kind).is_empty()


func ignore_quick(kind: String) -> void:
	if can_ignore():
		_ignore.ignore_quick(ignore_paths(), kind)


func open_ignore() -> void:
	if can_ignore():
		_ignore.open(ignore_paths())


func can_undo_ignore() -> bool:
	return _ignore.can_undo()


func undo_ignore() -> void:
	_ignore.undo()


## The quick rules and the Ignore dialog, for tests.
func ignore_ops() -> IgnoreOps:
	return _ignore


## The Ignore ▸ submenu of the last files' menu, or null (for tests).
func ignore_menu() -> ActionMenu:
	return _menu.submenu(tr("Ignore"))


## The context menu's labels, for tests.
func menu_labels() -> PackedStringArray:
	return _menu.top_labels()


func _on_current_changed(path: String) -> void:
	if _shelves_mode:
		return
	if shows_changes_stream():
		if not _changes_syncing:
			_show_changes_selection_in_stream()
		return
	var header: bool = _list.is_header_row(_list.cursor)
	if path.is_empty() and not header:
		if not _showing_shelf:
			_clear_diff()
		return
	var edited: String = _unsaved.path()
	if not edited.is_empty() and path != edited:
		_unsaved.leave(func() -> void: _on_current_changed(path), func() -> void:
			var index: int = session.change_index(edited)
			if index >= 0:
				_list.select_only(index))
		return
	_showing_shelf = false
	if header:
		_show_files_of(_list)
		return
	session.select_change(path, false)
	_on_diff_changed()


## Right in the list moves into the diff.
func _on_list_key(event: InputEvent) -> void:
	if FoldingFileList.is_header(_list.row(_list.cursor)):
		return
	if event.is_action_pressed("ui_right", false, true) and _diff_view.row_count() > 0:
		_diff_view.grab_focus()
		if _diff_view.cursor < 0:
			_diff_view.select_only(0)
		_list.accept_event()


## Left in the diff (when it is not scrolled sideways, and not typing in
## it) goes back to the list.
func _on_diff_key(event: InputEvent) -> void:
	if event.is_action_pressed("ui_left", false, true) and _diff_view.h_scroll() <= 0.0 \
			and not _diff_view.is_editing():
		if _shelves_mode:
			_shelf_files.grab_focus()
		else:
			focus_files()
		_diff_view.accept_event()


## Enter on a chip, or Down from the band's last row.
func _focus_shelf_files() -> void:
	if _shelf_files.row_count() > 0:
		_shelf_files.grab_focus()


## Right goes on to the diff; Up from the first file or Escape goes back to
## the band.
func _on_shelf_files_key(event: InputEvent) -> void:
	if ListKeys.is_delete(event):
		Actions.run_action(&"shelf.discard_file", _shelf_files)
		_shelf_files.accept_event()
		return
	if event.is_action_pressed("ui_right", false, true) and _shelf_files.is_folder_row(_shelf_files.cursor):
		return
	if shows_shelf_stream():
		if event.is_action_pressed("ui_right", false, true) \
				and _shelf_stream.focus_file(_shelf_stream.file_of_path(selected_shelf_file())):
			_shelf_files.accept_event()
			return
	elif event.is_action_pressed("ui_right", false, true) and _diff_view.row_count() > 0:
		_diff_view.grab_focus()
		_shelf_files.accept_event()
	elif event.is_action_pressed("ui_cancel", false, true) \
			or (event.is_action_pressed("ui_up", false, true) and _shelf_files.cursor <= 0):
		_shelves.focus_band()
		_shelf_files.accept_event()


## The files of the group's header or folder at `files`' cursor, in place
## of the diff.
func _show_files_of(files: FoldingFileList) -> void:
	session.clear_diff()
	_diff_view.pickable = false
	_diff_panel.show_files_of(files)


func _clear_diff() -> void:
	if session != null:
		session.clear_diff()
	_diff_view.pickable = false
	_diff_panel.clear("No shelved file selected" if _shelves_mode else "No file selected", &"GitShelf" if _shelves_mode else &"TextFile")


func retry_diff() -> void:
	if session != null and shows_shelf_stream():
		var card: DiffPanel = _shelf_stream.focused_panel()
		if card != null and card.can_retry():
			session.stream_load_full("shelf", session.stream_generation("shelf"), _shelf_stream.file_of(card))
		return
	if session == null or not _diff_panel.can_retry():
		return
	var info: Dictionary = session.diff_info()
	if String(info.get("state", "")) != "error":
		return
	var path: String = String(info.get("path", ""))
	if _showing_shelf:
		session.select_shelf_file(_shelf_oid, path, false)
	else:
		session.select_change(path, false)
	_on_diff_changed()


func _load_full_diff() -> void:
	if _showing_shelf:
		var shelf: Dictionary = _shelves.selected_shelf()
		session.select_shelf_file(String(shelf.get("oid", "")), String(session.diff_info().get("path", "")), true)
		return
	session.select_change(String(session.diff_info().get("path", "")), true)


func _on_diff_changed() -> void:
	if session == null:
		return
	var info: Dictionary = session.diff_info()
	_diff_view.pickable = bool(info.get("pickable", false))
	if bool(info.get("as_staged", false)):
		var notes: PackedStringArray = info.get("notes", PackedStringArray())
		notes.append("Included as when amend started; check it again for its current contents" if _commit_box.is_amend() else "Staged in part outside gitbello: committed as staged")
		info["notes"] = notes
	if String(info.get("kind", "")) == "conflict":
		_diff_view.side_names = _side_names(info.get("conflict", {}))
		info["side_names"] = _diff_view.side_names
		info["side_tips"] = _side_tips()
		info["code"] = "U"
		info["notes"] = PackedStringArray()
	elif info.has("conflict_bar"):
		_diff_view.side_names = _side_names({})
		info["side_names"] = _diff_view.side_names
		info["code"] = "U"
	_diff_panel.show_info(info)
	_show_draft_state()
	if _jump_to_block and String(info.get("state", "")) == "ready":
		_jump_to_block = false
		if has_conflict_blocks() and not _choice.is_empty():
			_diff_view.show_choice(int(_choice[0]), int(_choice[1]), String(_choice[2]))
		_choice = []
		if has_conflict_blocks():
			var row: int = _diff_view.find_block_header(maxi(-1, _diff_view.cursor - 1), true)
			if row >= 0:
				_diff_view.select_only(row)


## The strip's Reload (the file as on disk, the edits an undo step away)
## or Overwrite (the edits saved over it).
func _on_disk_action(id: String) -> void:
	if id == "reload":
		session.reload_draft()
	elif id == "overwrite":
		session.save_draft(true)


## A card of All files mode changed: its draft's dot on the list row.
func _on_stream_draft_changed(host: String, _file: int) -> void:
	if host == "changes" and session != null:
		_show_draft_state()


## The unsaved dot on the diff's header (a card's draws its own) and the
## file's row, and the strip of a file changed on disk under the edits.
func _show_draft_state() -> void:
	var status: Dictionary = session.draft_status()
	var dirty: bool = bool(status.get("dirty", false)) and not _showing_shelf
	var card: bool = String(status.get("slot", "")) != "changes"
	_diff_panel.set_unsaved(dirty and not card)
	_diff_panel.show_disk_changed(dirty and not card and bool(status.get("conflict", false)))
	var edited: String = String(status.get("path", "")) if dirty else ""
	if _list.unsaved_path != edited:
		_list.unsaved_path = edited
		_list.queue_redraw()


## The names of a conflict's sides, ours then theirs: the markers' labels, or
## the operation's branch names where the markers say HEAD. A cherry-pick or
## revert names the commit by its subject: “Fix the login…”, Revert “Fix…”.
func _side_names(conflict: Dictionary) -> PackedStringArray:
	var info: Dictionary = session.operation_info()
	var ours: String = String(conflict.get("ours_label", ""))
	var theirs: String = String(conflict.get("theirs_label", ""))
	if ours.is_empty() or ours == "HEAD" or ours == "ours":
		ours = String(info.get("head_name", "")) if not String(info.get("head_name", "")).is_empty() else "HEAD"
	var subject: String = String(info.get("other_name", ""))
	match String(info.get("kind", "")) if not subject.is_empty() else "":
		"cherry_pick", "am":
			return PackedStringArray([ours, ShortHash.subject(subject, "", PICK_SUBJECT_LENGTH)])
		"revert":
			return PackedStringArray([ours, tr("Revert %s") % ShortHash.subject(subject, "", REVERT_SUBJECT_LENGTH)])
	if theirs.is_empty() or theirs == "theirs":
		theirs = String(info.get("other_name", "")) if not String(info.get("other_name", "")).is_empty() else "theirs"
	return PackedStringArray([ours, theirs.get_slice(" ", 0)])


## The resolver legend's tooltips, ours then theirs: a picked or reverted
## commit's short hash and whole subject; empty to show the names.
func _side_tips() -> PackedStringArray:
	var info: Dictionary = session.operation_info()
	var kind: String = String(info.get("kind", ""))
	var subject: String = String(info.get("other_name", ""))
	if not kind in ["cherry_pick", "revert"] or subject.is_empty():
		return PackedStringArray()
	var named: String = "%s “%s”" % [ShortHash.of(String(info.get("other_oid", ""))), subject]
	return PackedStringArray(["", named if kind == "cherry_pick" else tr("Revert %s") % named])
