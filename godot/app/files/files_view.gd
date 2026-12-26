class_name FilesView
extends VBoxContainer
## The Files view (docs/FILES_VIEW.md): the files of the working copy, or of
## a branch, a tag or a commit, as a tree on the left under a filter field (at
## its left end the version, `VersionButton`); on the right the open files, a
## tab each (`FileTabs`), over the current one's path, version chip and text,
## picture or Markdown document (`DiffPanel.make_file`, slot `files`).
## Text of the working copy is typed in (docs/DIFF_VIEW.md "Typing in the
## diff"): the worktree's one unsaved text of that file, which Changes and
## Search show too. A dot marks the files with unsaved edits, a lock those
## that can't be typed in; closing a tab or the view asks about its files'.
## Marks beside its lines show what the text changed since the last commit;
## one opens into its old lines, with Discard (`DiffChanges`).
## Core keeps the version, the open folders and the tabs; this view
## shows them and passes on what is asked.
##
## A row reached in the tree shows its file in the preview tab; Enter or a
## double-click keeps it. The tree follows the file shown. Each tab keeps its
## scroll and caret until the view closes. A branch or tag that is deleted
## gives way to the working copy, with a toast.

## The view was closed: its tabs and version are forgotten.
signal closed()

## Why a file of the working copy can't be typed in: `read_only` in
## `files_info`.
const READ_ONLY_TIPS: Dictionary[String, String] = {
	"too_large": "Read-only: over 4 MB",
	"utf16": "Read-only: UTF-16",
	"not_utf8": "Read-only: not UTF-8",
	"link": "Read-only: a link",
}
## Why the file shown has no change marks: `no_marks` in `files_changes`.
const NO_MARKS: Dictionary[String, String] = {
	"new": "New file",
	"conflicted": "Resolve conflicts first",
	"read_only": "Read-only",
}
## What a file that shows no text or picture says: `kind` in `files_info`.
const CARD_KINDS: PackedStringArray = ["binary", "too_large", "missing", "submodule", "repo"]
const SLOT: String = "files"
const OPTION_IGNORED: String = "ignored"

## Runs what Back returns from (the worktree view's).
var steps: Steps = Steps.new()
var session: RepoSession = null:
	set = set_session
## Shows toasts; set by the worktree view.
var feedback: Feedback = null
## Which gone versions were said, shared with Search; set by the worktree view.
var lost_versions: LostVersions = LostVersions.new()
## The worktree's unsaved typing, asked about before tabs close; set by the
## worktree view.
var unsaved: UnsavedEdits = null

## `RepoSession.files_info()` as last shown.
var _info: Dictionary = {}
## The version and path the tree, the chips and the tabs were last updated
## for. Not `_info`: the file's own signal can bring a new one there first.
var _followed: Dictionary = {"version": "", "path": ""}
## The current file's status code.
var _code: String = ""
## The version and file `_code` is of; "" for it to be looked up again.
var _code_of: String = ""
## The tab whose file the panel shows, read (`id`, `path`, `version`); empty while it
## shows a card or nothing.
var _shown: Dictionary = {}
## The line (from 1) to go to once the file of `_go_path` shows, or 0.
var _go_line: int = 0
var _go_path: String = ""
## The name on `_go_line` that takes the caret, or "" for the whole line.
var _go_word: String = ""
## Where the file of `_go_path` was left, put back once it shows (Back), or "".
var _go_view: String = ""
## Opened on a line: the keys go to the text once it shows, not to the tree.
var _focus_text: bool = false
## Where the caret was in the tab shown when it was left: the row and the
## display column the keys go back to, or (-1, -1).
var _left_at: Vector2i = Vector2i(-1, -1)
## The file whose Markdown shows as text this once: it was opened at a line.
var _text_path: String = ""
## Versions lost while the view was not on screen: `[spec, name]` each.
var _lost: Array[PackedStringArray] = []

var _split: HSplitContainer = HSplitContainer.new()
var _left: VBoxContainer = VBoxContainer.new()
var _version: VersionButton = VersionButton.new()
var _field: FilterField = FileView.FILTER_FIELD.instantiate() as FilterField
var _options: OptionsPopover = null
var _list_area: Control = Control.new()
var _list: FilesTreeList = FilesTreeList.new()
var _loading: LoadingIndicator = LoadingIndicator.new()
var _message: Label = Label.new()
var _empty: EmptyState = EmptyState.create_compact()
var _right: VBoxContainer = VBoxContainer.new()
var _tabs: FileTabs = FileTabs.new()
var _panel_split: BottomSplit = BottomSplit.new()
var _panel: DiffPanel = (load("res://ui/diff_view/diff_panel.tscn") as PackedScene).instantiate() as DiffPanel
var _menu: ActionMenu = ActionMenu.new()


func _ready() -> void:
	theme_type_variation = &"PaneColumn"
	_split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_child(_split)
	_left.theme_type_variation = &"PaneColumn"
	_split.add_child(_left)
	_build_field()
	_list_area.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_list_area.clip_contents = true
	_left.add_child(_list_area)
	_list.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_list_area.add_child(_list)
	_list.file_chosen.connect(_on_file_chosen)
	_list.gui_input.connect(_on_list_key)
	_list.context_menu_requested.connect(_show_tree_menu)
	_list_area.add_child(_loading)
	_message.theme_type_variation = &"DimLabel"
	_message.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_message.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_message.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_message.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_message.hide()
	_list_area.add_child(_message)
	_list_area.add_child(_empty)
	_right.theme_type_variation = &"PaneColumn"
	_right.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_split.add_child(_right)
	_right.add_child(_tabs)
	_tabs.tab_chosen.connect(select_tab)
	_tabs.tab_kept.connect(keep_tab)
	_tabs.tab_closed.connect(close_tab)
	_tabs.tab_moved.connect(func(id: int, to: int) -> void:
		if session != null:
			session.files_move_tab(id, to)
			_on_view_changed())
	_tabs.menu_requested.connect(_show_tab_menu)
	_right.add_child(_panel_split)
	_panel_split.set_area(_panel)
	_panel.make_file()
	_wire_panel()
	add_child(_menu)
	_show_all()


func _build_field() -> void:
	var bar: PanelContainer = PanelContainer.new()
	bar.theme_type_variation = &"FilterBar"
	_left.add_child(bar)
	bar.add_child(_field)
	_field.placeholder = tr("Filter files")
	_field.set_lead_button(_version)
	_version.version_chosen.connect(func(spec: String, _name: String) -> void: set_version(spec))
	_field.changed.connect(func() -> void:
		if session != null:
			session.files_set_filter(_field.text())
			_on_tree_changed())
	_field.submitted.connect(func(_backwards: bool) -> void: _open_first_match())
	_field.done.connect(func() -> void:
		_list.grab_focus()
		if _list.cursor < 0 and _list.row_count() > 0:
			_list.select_only(0))
	_options = _field.add_options()
	_options.add_section("Files")
	_options.add_chips("", [{"id": OPTION_IGNORED, "icon": "GitIgnore", "label": "Show ignored files",
			"action": "files.show_ignored", "value": Core.files_show_ignored(), "default": true, "counted": false}])
	_options.changed.connect(func(id: String, value: Variant) -> void:
		if id == OPTION_IGNORED and bool(value) != Core.files_show_ignored():
			Actions.run_action(&"files.show_ignored", _field.options_button()))
	_options.about_to_popup.connect(_update_options)


func _wire_panel() -> void:
	_panel.set_source(func(start: int, count: int, columns: Vector2i) -> Array:
		return session.slot_diff_lines(SLOT, start, count, columns) if session != null else [])
	_panel.set_image_source(func(side: String) -> Dictionary:
		return session.image_side(SLOT, side) if session != null else {})
	_panel.set_markdown_source(func(start: int, count: int) -> Array:
		return session.markdown_blocks(SLOT, start, count) if session != null else [],
		func(index: int) -> Dictionary:
			return session.markdown_image(SLOT, index) if session != null else {})
	_panel.set_minimap_sources(
		func(split: bool, first: int, rows: int, columns: int, row_px: int, char_px: int,
				palette: PackedColorArray) -> PackedByteArray:
			if session == null:
				return PackedByteArray()
			return session.diff_minimap_tile(SLOT, split, first, rows, columns, row_px, char_px, palette),
		func(split: bool, buckets: int) -> PackedByteArray:
			return session.diff_overview(SLOT, split, buckets, true) if session != null else PackedByteArray(),
		func(split: bool, row: float) -> float:
			return session.diff_strip_position(SLOT, split, row, true) if session != null else 0.0,
		func(split: bool, fraction: float) -> Dictionary:
			return session.diff_strip_target(SLOT, split, fraction, true) if session != null else {})
	var find: DiffFind = _panel.view().enable_find(func() -> RepoSession: return session, SLOT)
	find.replace_toast = func(text: String, note: String) -> void:
		if feedback != null:
			feedback.toasts.show_success(text, Callable(), "Undo", [], note)
	_panel.view().editor = DiffEditing.new(_panel.view())
	_panel.view().editor.slot = SLOT
	_panel.view().editor.session = session
	_panel.view().changes = DiffChanges.new(_panel.view())
	_panel.view().changes.session = session
	_panel.view().changes.refresh = _show_file
	_panel.disk_action.connect(_on_disk_action)
	_panel.view().gui_input.connect(_on_file_key)
	_panel.view().context_menu_requested.connect(func(row: int, at: Vector2) -> void:
		var items: Array = Menus.files_old_lines() if _panel.view().changes.is_extra(row) else Menus.files_text()
		_menu.open(items, _panel.view().get_screen_position() + at))
	_panel.versioned_path().path.path_clicked.connect(show_in_tree)
	_panel.versioned_path().path.menu_requested.connect(func(path: String, at: Vector2) -> void:
		if path.ends_with("/"):
			_open_folder_menu(path, at)
		else:
			_menu.open(Menus.files_file(), at))
	_panel.version_requested.connect(func() -> void: open_version_picker(_panel.versioned_path().chip))
	_panel.file_link_requested.connect(func(path: String) -> void: steps.run(open_file.bind(path, false)))
	_panel.open_side_requested.connect(func(_side: String) -> void: _open_externally())
	_panel.clear("No file open", &"Files")


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for node: Node in [_loading, _empty, _panel]:
			if is_instance_valid(node) and node.get_parent() == null:
				node.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_VISIBILITY_CHANGED:
		_update_visible()
	elif what == NOTIFICATION_EXIT_TREE:
		if session != null:
			session.files_set_visible(false)
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_field.placeholder = tr("Filter files")
		_show_tree_state()
		# The panel, told after this, would clear a card.
		_show_file.call_deferred()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.files_tree_changed.disconnect(_on_tree_changed)
		session.files_view_changed.disconnect(_on_view_changed)
		session.files_file_changed.disconnect(_show_file)
		session.unsaved_files_changed.disconnect(_show_unsaved)
		session.files_version_lost.disconnect(_on_version_lost)
		session.files_version_failed.disconnect(_on_version_failed)
	session = value
	_code_of = ""
	_lost.clear()
	_shown = {}
	_list.session = session
	_version.session = session
	if _panel.versioned_path() != null:
		_panel.versioned_path().chip.session = session
		_panel.view().editor.session = session
		_panel.view().changes.session = session
	if session != null:
		session.files_tree_changed.connect(_on_tree_changed)
		session.files_view_changed.connect(_on_view_changed)
		session.files_file_changed.connect(_show_file)
		session.unsaved_files_changed.connect(_show_unsaved)
		session.files_version_lost.connect(_on_version_lost)
		session.files_version_failed.connect(_on_version_failed)
	if is_node_ready():
		_show_all()
		_update_visible()


## The session lists and reads files only while the view is on screen.
func _update_visible() -> void:
	if session == null:
		return
	session.files_set_visible(is_visible_in_tree())
	if is_visible_in_tree():
		_show_all()
		_say_lost()


func _show_all() -> void:
	_on_view_changed()
	_on_tree_changed()


# --- Opening and closing --------------------------------------------------------

## Whether the view shows anything of its own: a file open, or another version
## than the working copy.
func has_content() -> bool:
	return not _info.is_empty() and (int(_info["tab"]) >= 0 or not String(_info["version"]).is_empty())


## Closes the view, after asking about the unsaved edits in its tabs: its
## tabs, version, filter and open folders are forgotten.
func close() -> void:
	_leave(func(_tab: Dictionary) -> bool: return true, steps.run.bind(_close_now))


func _close_now() -> void:
	_shown = {}
	_go_line = 0
	_go_view = ""
	_focus_text = false
	_text_path = ""
	_lost.clear()
	if session != null:
		session.files_close()
		session.files_set_visible(is_visible_in_tree())
	_field.set_text("")
	_list.forget()
	_show_all()
	closed.emit()


## Shows the file at `path`, in the preview tab or kept in its own.
func open_file(path: String, keep: bool) -> void:
	if session == null or path.is_empty():
		return
	_remember()
	_go_line = 0
	_go_view = ""
	_focus_text = false
	session.files_open(path, keep)
	_on_view_changed()


## Shows the file at `path` of version `spec` ("" for the working copy), on
## `line` (from 1; 0 keeps the tab's place), the caret on the name `word`
## there ("" for the whole line).
func open_at(spec: String, path: String, line: int = 0, word: String = "") -> void:
	if session == null or path.is_empty():
		return
	_remember()
	_go_line = line
	_go_word = word
	_go_path = path
	_go_view = ""
	_focus_text = line > 0
	_open_in(spec, path)


func _open_in(spec: String, path: String) -> void:
	if session.files_shows(spec):
		session.files_open(path, false)
	else:
		session.files_open_at(spec, path, false)
	_on_view_changed()
	_show_file()


# --- Back and forward (`ViewPlaces`) --------------------------------------------

## A file chosen in the tree: a click is a step, moving through the rows is not.
func _on_file_chosen(path: String, keep: bool) -> void:
	if _list.is_clicked():
		steps.run(open_file.bind(path, keep))
	else:
		open_file(path, keep)


## Whether the file `show_place` went to is still loading.
func is_returning() -> bool:
	return not _go_view.is_empty() and _go_path == current_path()


## What tells the version, file and line on screen from others.
func place_key() -> String:
	var line: int = caret_line() if not _shown.is_empty() else -1
	return "|".join([version(), current_path(), str(line)])


## What `show_place` shows again.
func place() -> Dictionary:
	_remember()
	return {"spec": version(), "path": current_path(), "focus": _panel.view().has_focus(),
		"view": _tab_view(int(_shown["id"])) if not _shown.is_empty() else ""}


## Shows `state` (`place()`): its version and file, where the file was left.
func show_place(state: Dictionary) -> void:
	if session == null:
		return
	var path: String = String(state["path"])
	if path.is_empty():
		if not session.files_shows(String(state["spec"])):
			set_version(String(state["spec"]))
		return
	_remember()
	_go_line = 0
	_go_path = path
	_go_view = String(state["view"])
	_focus_text = bool(state["focus"])
	_open_in(String(state["spec"]), path)


## Whether the version shown is `state`'s and has its file no more.
func lacks_place(state: Dictionary) -> bool:
	var path: String = String(state["path"])
	return session != null and not path.is_empty() and session.files_shows(String(state["spec"])) \
			and session.files_lacks(path)


## The text saved with tab `id`: where its file was left.
func _tab_view(id: int) -> String:
	for tab: Dictionary in session.files_tabs():
		if int(tab["id"]) == id:
			return String(tab["view"])
	return ""


## Shows the folder `folder` (`src/app/`) of version `spec` in the tree.
func open_folder_at(spec: String, folder: String) -> void:
	if session == null:
		return
	if not session.files_shows(spec):
		# What the filter hides there isn't known yet.
		_field.set_text("")
		set_version(spec)
	show_in_tree(folder)


## Shows the file or folder (ending in `/`) at `path` in the tree, the
## folders over it opened, clearing a filter that hides it. Opens no file.
func show_in_tree(path: String) -> void:
	if session == null or path.is_empty():
		return
	if not _field.text().strip_edges().is_empty():
		session.files_tree_reveal(path)
		var at: String = path.trim_suffix("/")
		var there: String = String(_list.row(session.files_tree_row_showing(at)).get("path", ""))
		if there != at and not there.begins_with(at + "/"):
			_field.set_text("")
	_list.show_path(path)
	_list.grab_focus()


## What a restart brings back (`WorktreeView.save_views`): the version, the
## tabs with their places and the open folders; {} with nothing to keep.
func saved_state() -> Dictionary:
	_remember()
	var state: String = session.files_state() if session != null else ""
	return {"state": state} if not state.is_empty() else {}


## Shows what `state` (`saved_state`) kept. A version that is gone gives way
## to the working copy, with a toast.
func restore_state(state: Dictionary) -> void:
	if session != null:
		session.files_restore(String(state.get("state", "")))
		_show_all()


func set_version(spec: String) -> void:
	if session != null:
		session.files_set_version(spec)
		_on_view_changed()


## Opens the version picker under `anchor` (the field's button without one).
func open_version_picker(anchor: Control = null) -> void:
	_version.open_picker(anchor)


func focus_filter() -> void:
	_field.focus_text()


## The text of a file just opened on a line, else the tree when it has rows,
## else the filter.
func focus_files() -> void:
	if _go_line == 0 and _go_view.is_empty() and _take_text_focus():
		return
	if _list.row_count() > 0 or _field.text().is_empty():
		_list.grab_focus()
	else:
		_field.focus_text()


## Moves the keys to the text when the file was opened on a line.
func _take_text_focus() -> bool:
	if not _focus_text:
		return false
	_focus_text = false
	if _panel.view().is_visible_in_tree() and _panel.view().row_count() > 0:
		_panel.view().grab_focus()
		_enter_text()
		return true
	return false


# --- Tabs ----------------------------------------------------------------------

func select_tab(id: int) -> void:
	_go_to_tab(func() -> void: session.files_select_tab(id))


## Shows the next tab (`forward`) or the previous one, wrapping.
func step_tab(forward: bool) -> void:
	_go_to_tab(func() -> void: session.files_step_tab(forward))


func _go_to_tab(choose: Callable) -> void:
	if session == null:
		return
	steps.run(func() -> void:
		_remember()
		_go_line = 0
		_go_view = ""
		_focus_text = false
		choose.call()
		_on_view_changed())


## A preview tab stays open.
func keep_tab(id: int) -> void:
	if session != null:
		session.files_keep_tab(id)
		_on_view_changed()


func close_tab(id: int) -> void:
	_leave(func(tab: Dictionary) -> bool: return int(tab["id"]) == id, func() -> void:
		_remember()
		session.files_close_tab(id)
		_on_view_changed())


## Runs `proceed` once no tab that `closes` picks has unsaved edits: one
## question about them all, and Cancel closes none. Another version's tabs
## ask nothing: the text stays, listed in Changes.
func _leave(closes: Callable, proceed: Callable) -> void:
	if session == null or unsaved == null or not is_working():
		proceed.call()
		return
	var files: PackedStringArray = PackedStringArray()
	for tab: Dictionary in _tabs.shown_tabs():
		if bool(closes.call(tab)):
			files.append(String(tab["path"]))
	unsaved.leave_files(files, proceed)


## The other tabs `which` stands for: `others`, `right` or `all`.
func tabs_to_close(which: String) -> PackedInt64Array:
	var out: PackedInt64Array = PackedInt64Array()
	var past: bool = false
	var current: int = -1
	for tab: Dictionary in _tabs.shown_tabs():
		if bool(tab["current"]):
			past = true
			current = int(tab["id"])
		elif which != "right" or past:
			out.append(int(tab["id"]))
	# The current one last: no other file is read for a moment.
	if which == "all" and current >= 0:
		out.append(current)
	return out


func close_tabs(which: String) -> void:
	var ids: PackedInt64Array = tabs_to_close(which)
	_leave(func(tab: Dictionary) -> bool: return ids.has(int(tab["id"])), func() -> void:
		_remember()
		for id: int in ids:
			session.files_close_tab(id)
		_on_view_changed())


## The current tab (`RepoSession.files_tabs()`'s), or empty.
func current_tab() -> Dictionary:
	for tab: Dictionary in _tabs.shown_tabs():
		if bool(tab["current"]):
			return tab
	return {}


func _show_tab_menu(id: int, at_position: Vector2) -> void:
	select_tab(id)
	_menu.open(Menus.files_tab(), _tabs.get_screen_position() + at_position)


# --- The tree --------------------------------------------------------------------

func _on_tree_changed() -> void:
	_list.reload()
	if _list.cursor < 0 and not _list.is_waiting():
		_list.follow(current_path())
	_show_tree_state()
	var code: String = _code
	_code_of = ""
	_read_status()
	if code != _code:
		_show_file()


func _show_tree_state() -> void:
	var tree: Dictionary = session.files_tree_info() if session != null else {}
	var rows: int = int(tree.get("rows", 0))
	var error: Dictionary = tree.get("error", {})
	_empty.hide()
	_message.hide()
	if bool(tree.get("loading", false)):
		_loading.show_loading(rows == 0, tr("Loading files…"))
	else:
		_loading.hide_loading()
	if not error.is_empty():
		_message.text = tr("Cannot list the files.\n%s") % tr(String(error.get("message", error.get("title", ""))))
		_message.visible = rows == 0
	elif session != null and rows == 0 and not bool(tree.get("loading", false)):
		if _field.text().strip_edges().is_empty():
			_empty.show_compact(&"Files", "No files")
		else:
			_empty.show_no_match(func() -> void: _field.set_text(""))
		_empty.show()


## Opens the first file the filter lists.
func _open_first_match() -> void:
	var row: int = _list.first_file_row()
	if row < 0:
		return
	_list.grab_focus()
	steps.run(func() -> void:
		if _list.cursor == row:
			open_file(_list.path_at(row), false)
		else:
			_list.select_only(row))
	_list.scroll_to_row(row)


func _show_tree_menu(index: int, at_position: Vector2) -> void:
	var at: Vector2 = _list.get_screen_position() + at_position
	if _list.is_folder_row(index):
		_open_folder_menu(String(_list.row(index)["path"]), at)
	else:
		_menu.open(Menus.files_file(), at)


func _open_folder_menu(folder: String, at: Vector2) -> void:
	_menu.open_in_scope(Menus.files_folder(), at, FolderTarget.scope(folder))


# --- Version ----------------------------------------------------------------------

func _on_view_changed() -> void:
	var was: Dictionary = _followed
	_info = session.files_info() if session != null else {}
	_followed = {"version": version(), "path": current_path()}
	var spec: String = version()
	var version_name: String = version_subject()
	if spec != String(was["version"]):
		lost_versions.found(spec)
	_version.show_version(spec, version_name)
	_panel.versioned_path().chip.show_version(spec, version_name)
	_update_options()
	var open_tabs: Array[Dictionary] = []
	if session != null:
		open_tabs = session.files_tabs()
	var typed: PackedStringArray = _unsaved_paths()
	_list.unsaved = typed
	for tab: Dictionary in open_tabs:
		tab["unsaved"] = typed.has(String(tab["path"]))
	_tabs.show_tabs(open_tabs)
	_tabs.visible = not _tabs.shown_tabs().is_empty()
	if current_path() != String(was["path"]):
		_list.current_file_changed()
		_list.follow(current_path())
	_show_file()


func _update_options() -> void:
	_options.set_value(OPTION_IGNORED, Core.files_show_ignored())
	_options.set_disabled(OPTION_IGNORED, "" if is_working() else "Only in the working copy")


## The files with unsaved edits, as the working copy shown has them (another
## version has none).
func _unsaved_paths() -> PackedStringArray:
	return unsaved.paths() if unsaved != null and is_working() else PackedStringArray()


## The dots of the tabs and the tree, whatever view the files were typed in.
func _show_unsaved() -> void:
	var typed: PackedStringArray = _unsaved_paths()
	_list.unsaved = typed
	var open_tabs: Array[Dictionary] = _tabs.shown_tabs()
	for tab: Dictionary in open_tabs:
		tab["unsaved"] = typed.has(String(tab["path"]))
	_tabs.show_tabs(open_tabs)


## The version shown: "" for the working copy, a branch's or tag's full name,
## or a commit's hash.
func version() -> String:
	return String(_info.get("version", ""))


## Whether the version is a shelf.
func is_shelf() -> bool:
	return bool(_info.get("shelf", false))


## What the version is called: a commit's subject, a ref's short name, a
## shelf's name.
func version_subject() -> String:
	return "" if version().is_empty() else String(_info.get("name", ""))


## Where File history reads from: the version shown (HEAD for a shelf).
func history_start() -> String:
	return VersionButton.history_start(session, version())


func is_working() -> bool:
	return bool(_info.get("working", true))


## The commit shown ("" for the working copy).
func version_oid() -> String:
	return "" if is_working() else String(_info.get("oid", ""))


func _on_version_lost(version_name: String) -> void:
	_lost.append(PackedStringArray([version(), version_name]))
	_on_view_changed()
	_say_lost()


func _say_lost() -> void:
	if not is_visible_in_tree() or feedback == null:
		return
	for lost: PackedStringArray in _lost:
		lost_versions.say(feedback, lost[0], lost[1])
	_lost.clear()


func _on_version_failed(spec: String, error: Dictionary) -> void:
	_go_line = 0
	_on_view_changed()
	if feedback != null and feedback.toasts != null:
		feedback.toasts.show_toast(tr("Cannot show %s") % ShortHash.cut(VersionButton.label_of(spec, "")),
				String(error.get("message", error.get("title", ""))))


# --- The file ----------------------------------------------------------------------

## Reads the view's state again, with the current file's status code: from its
## row in the tree, else (a filter or a closed folder hides it) from the status.
func _read_status() -> void:
	_info = session.files_info() if session != null else {}
	var path: String = current_path()
	# Every key typed comes by here: the status is looked through only for
	# another file and once the tree changed.
	var of: String = "%s|%s" % [version(), path]
	if of == _code_of and is_working():
		return
	_code_of = of
	_code = ""
	if is_working() and not path.is_empty():
		var index: int = _list.shown_row_of(path)
		if index >= 0:
			_code = String(_list.row(index).get("code", ""))
		else:
			_code = _status_code(path)
	elif not path.is_empty():
		# A shelf's files have the codes they had when it was made.
		_code = String(_info["code"])


func _status_code(path: String) -> String:
	for change: Dictionary in session.status().get("changes", []):
		if String(change["path"]) != path:
			continue
		if not String(change["conflict"]).is_empty():
			return "U"
		var state: String = String(change["worktree"])
		if state.is_empty() or state == "unmodified":
			state = String(change["index"])
		return {"untracked": "?", "added": "A", "deleted": "D", "renamed": "R", "copied": "C"}.get(state, "M")
	return ""


## Shows the current tab's file: its text, picture or document, a card for one
## that has none, or "No file open".
func _show_file() -> void:
	if session == null or not is_node_ready():
		return
	_read_status()
	var tab: int = int(_info["tab"])
	var path: String = current_path()
	if not _shown.is_empty() and (int(_shown["id"]) != tab or String(_shown["path"]) != path \
			or String(_shown["version"]) != version()):
		_remember()
		_shown = {}
	if tab < 0:
		_panel.clear("No file open", &"Files")
		return
	var kind: String = String(_info["kind"])
	if kind in CARD_KINDS:
		_remember()
		_shown = {}
		if _go_path == path:
			_go_line = 0
		_show_card(kind, path)
		return
	var shown: Dictionary = session.slot_diff_info(SLOT)
	shown["code"] = _code
	if not shown.has("path"):
		shown.merge({"path": path, "kind": "file", "state": "loading"}, true)
	if bool(_info["link"]):
		shown["notes"] = PackedStringArray(["Link"])
	if _go_line > 0 and _go_path == path:
		_text_path = path
		_panel.mode_once = "unified"
	elif _text_path != path:
		_text_path = ""
		_panel.mode_once = ""
	_panel.show_info(shown)
	if _panel.showing_preview():
		# The preview has no lines to open it over.
		session.files_open_change(-1)
	_show_draft_state()
	if String(shown["state"]) != "ready" or kind.is_empty():
		return
	if _shown.is_empty():
		_shown = {"id": tab, "path": path, "version": version()}
		_bring_back(String(current_tab().get("view", "")))
		if _panel.view().has_focus() and _go_line == 0 and _go_view.is_empty():
			_enter_text()
	if not _go_view.is_empty() and _go_path == path:
		_bring_back(_go_view)
		_go_view = ""
		if _panel.view().has_focus():
			_enter_text()
		if _list.has_focus():
			_take_text_focus()
	if _go_line > 0 and _go_path == path and _panel.view().row_count() > 0:
		go_to_line(_go_line)
		if _panel.view().put_caret_on(_panel.view().cursor, _go_word):
			_panel.view().editor.pointer_selected()
		elif _can_type():
			_type_at(Vector2i(caret_line(), 0))
		_go_line = 0
		if _list.has_focus():
			_take_text_focus()


func _show_card(kind: String, path: String) -> void:
	var size_text: String = String.humanize_size(maxi(int(_info["bytes"]), 0))
	match kind:
		"binary":
			_panel.show_file_card(path, _code, &"TextFile", "%s · %s" % [tr("Binary"), size_text], "Open",
					_open_externally, &"ExternalLink")
		"too_large":
			_panel.show_file_card(path, _code, &"TextFile", "%s · %s" % [tr("Large file"), size_text], "Load anyway",
					func() -> void:
						session.files_load_anyway()
						_show_file(), &"Load")
		"submodule":
			_panel.show_file_card(path, _code, &"GitRemote", "%s · %s" % [tr("Submodule"),
					ShortHash.of(String(_info["submodule"]))])
		"repo":
			_panel.show_file_card(path, _code, &"GitBranch", "Repository")
		_:
			_panel.show_file_card(path, _code, &"TextFile", _missing_text(path))


## Why the current file is not in the version shown.
func _missing_text(path: String) -> String:
	if not is_working():
		return tr("Not in %s") % ShortHash.cut(VersionButton.label_of(version(), version_subject()))
	return tr("Deleted") if _status_code(path) == "D" else tr("Not in the working copy")


## Opens the current file, as the version shown has it, in its default app.
func _open_externally() -> void:
	if session == null:
		return
	if is_working():
		OpenWith.open_path(session.toplevel().path_join(current_path()))
	else:
		OpenWith.open_side(self, SLOT, "shown")


## Reads the current file again after an error.
func retry() -> void:
	if session != null:
		session.refresh()


## Puts the caret on `line` (from 1) of the text shown, in the middle.
func go_to_line(line: int) -> void:
	var view: DiffView = _panel.view()
	view.select_only(clampi(view.changes.row_of_line(line - 1), 0, view.row_count() - 1))
	view.set_scroll_offset(view.cursor * view.row_height() - (view.size.y - view.row_height()) / 2.0)


# --- Changes since the last commit ---------------------------------------------------

## The line of the text (from 0) the caret or the selected line is on, or -1.
func caret_line() -> int:
	var view: DiffView = _panel.view()
	return view.changes.line_of_row(view.cursor) if view.cursor >= 0 else -1


## Opens the change the caret is on, or closes it, or the open one when the
## caret is on none.
func toggle_change() -> void:
	var changes: DiffChanges = _panel.view().changes
	var index: int = changes.at_caret()
	changes.toggle(index if index >= 0 else changes.open_index())


## Whether `toggle_change` closes a change.
func closes_change() -> bool:
	var changes: DiffChanges = _panel.view().changes
	return changes.open_index() >= 0 and changes.at_caret() in [-1, changes.open_index()]


func can_toggle_change() -> bool:
	return is_on_change() or (changes_reason().is_empty() and closes_change())


## Whether the caret is on a change of the text shown.
func is_on_change() -> bool:
	return changes_reason().is_empty() and _panel.view().changes.at_caret() >= 0


## Why the text shown has no changes to step through (a key), or "".
func changes_reason() -> String:
	if session == null or current_path().is_empty():
		return "No file open"
	if not is_working():
		return "Only in the working copy"
	if _panel.showing_preview():
		return "Switch to Text"
	var changes: Dictionary = session.files_changes()
	if int(changes["count"]) > 0 and _panel.view().row_count() > 0:
		return ""
	var why: String = NO_MARKS.get(String(changes["no_marks"]), "")
	if not why.is_empty():
		return why
	return "Reading the last commit" if bool(changes["reading"]) else "No changes in this file"


## Why the caret has no change to open (a key), or "".
func change_reason() -> String:
	var why: String = changes_reason()
	return why if not why.is_empty() or can_toggle_change() else "Put the caret on a change"


## Why the caret's change can't be put back (a key), or "".
func discard_reason() -> String:
	var why: String = changes_reason()
	if not why.is_empty():
		return why
	if not is_on_change():
		return "Put the caret on a change"
	if bool(session.files_changes()["reading"]):
		return "Reading the last commit"
	return "" if _can_type() else "Read-only"


## Puts the caret's change back to the last commit's lines.
func discard_change() -> void:
	_panel.view().changes.discard(_panel.view().changes.at_caret())


# --- Typing ------------------------------------------------------------------------

## The file typing goes to: the working copy's shown, or "".
func typed_path() -> String:
	return current_path() if is_working() else ""


func _can_type() -> bool:
	var editor: DiffEditing = _panel.view().editor
	return editor.editable() or editor.can_take()


## The keys went to the text: a typing caret where the tab was left, or on
## the first line; the selected line where the file can't be typed in.
func _enter_text() -> void:
	var view: DiffView = _panel.view()
	if view.editor.is_active():
		return
	var line: int = maxi(caret_line(), 0)
	if _can_type():
		_type_at(Vector2i(line, _left_at.y if _left_at.x == line else 0))
	elif view.cursor < 0:
		view.select_only(0)


## Puts a typing caret at `at` (a line from 0 and its display column).
func _type_at(at: Vector2i) -> void:
	var editor: DiffEditing = _panel.view().editor
	editor.claim(func() -> void: editor.place(at))


## The strip of a file changed on disk under its unsaved edits: Reload (the
## edits dropped, one Ctrl+Z away) or Overwrite (the edits saved over it).
func _on_disk_action(id: String) -> void:
	if session == null or typed_path().is_empty():
		return
	if id == "reload":
		session.reload_draft_of(typed_path())
	elif id == "overwrite":
		session.save_drafts(PackedStringArray([typed_path()]), true)


## The dot or the lock after the path, and the strip.
func _show_draft_state() -> void:
	var status: Dictionary = session.draft_status_in(SLOT)
	var dirty: bool = bool(status.get("dirty", false))
	_panel.set_unsaved(dirty)
	_panel.show_disk_changed(dirty and bool(status.get("conflict", false)))
	var tip: String = READ_ONLY_TIPS.get(String(_info.get("read_only", "")), "")
	_panel.set_read_only(tr(tip) if not tip.is_empty() and not dirty else "")
	if unsaved != null and _panel.view().editor.editable():
		unsaved.note_refused(status)


## Keeps where the file on screen is scrolled and its caret with its tab.
func _remember() -> void:
	if _shown.is_empty() or session == null:
		return
	var view: DiffView = _panel.view()
	var state: Dictionary = _parse(_tab_view(int(_shown["id"])))
	# Also while the view is off screen (a restart saves it from any view).
	if _panel.showing_preview():
		state["document"] = _panel.markdown_view().scroll_vertical
	elif view.row_count() > 0:
		# Lines of the file: an open change's rows are gone when it is back.
		state["top"] = view.changes.top_line()
		state["caret"] = caret_line()
		state["column"] = view.editor.caret().y if view.editor.is_active() else 0
	session.files_set_tab_view(int(_shown["id"]), JSON.stringify(state))


func _bring_back(saved: String) -> void:
	var state: Dictionary = _parse(saved)
	var view: DiffView = _panel.view()
	_left_at = Vector2i(int(state.get("caret", -1)), int(state.get("column", 0)))
	if state.has("top") and view.row_count() > 0:
		var row: int = view.changes.row_of_line(int(state["caret"]))
		if row >= 0 and row < view.row_count():
			view.select_only(row)
		view.changes.scroll_to_line(float(state["top"]))
	if state.has("document") and _panel.showing_preview():
		_panel.markdown_view().scroll_back_to(int(state["document"]))


static func _parse(saved: String) -> Dictionary:
	var parsed: Variant = JSON.parse_string(saved) if not saved.is_empty() else null
	return parsed as Dictionary if parsed is Dictionary else {}


## The current file ("" without one).
func current_path() -> String:
	return String(_info.get("path", ""))


## The absolute path of the current file in the working copy, or "".
func target_absolute() -> String:
	return session.toplevel().path_join(current_path()) if session != null and not current_path().is_empty() else ""


## Whether the current file has changes, new files included (a version's
## files have none).
func is_changed() -> bool:
	return not _code.is_empty()


## Whether the current file was added since the last commit.
func is_new() -> bool:
	return _code in ["?", "A"]


## Why File history cannot open the current file (a key), or "" when it can.
func file_history_reason() -> String:
	if bool(_info.get("ignored", false)):
		return "Ignored by git"
	return "Not committed yet" if _code == "?" else ""


# --- Keys ---------------------------------------------------------------------------

func _on_list_key(event: InputEvent) -> void:
	var view: DiffView = _panel.view()
	if event.is_action_pressed("ui_right", false, true) and not _list.is_folder_row(_list.cursor) \
			and view.is_visible_in_tree() and view.row_count() > 0:
		view.grab_focus()
		_enter_text()
		_list.accept_event()


func _on_file_key(event: InputEvent) -> void:
	var view: DiffView = _panel.view()
	# While typing, Left moves the caret; Escape leaves the text first.
	if event.is_action_pressed("ui_left", false, true) and view.h_scroll() <= 0.0 and not view.is_editing():
		_list.grab_focus()
		view.accept_event()


## Whether the keyboard is in the file rather than the tree or the filter.
func file_has_focus() -> bool:
	var focus: Control = get_viewport().gui_get_focus_owner()
	return focus != null and _right.is_ancestor_of(focus)


# --- For the shell and tests ----------------------------------------------------

## The split between the tree and the file (its offset is the shared
## left-pane width).
func files_split() -> HSplitContainer:
	return _split


func panel_split() -> BottomSplit:
	return _panel_split


func panel() -> DiffPanel:
	return _panel


func list() -> FilesTreeList:
	return _list


func tabs() -> FileTabs:
	return _tabs


func field() -> FilterField:
	return _field


func options_popover() -> OptionsPopover:
	return _options


func version_button() -> VersionButton:
	return _version


func empty_state() -> EmptyState:
	return _empty


func loading_indicator() -> LoadingIndicator:
	return _loading


func menu() -> ActionMenu:
	return _menu


## `RepoSession.files_info()` as last shown.
func info() -> Dictionary:
	return _info
