class_name SearchView
extends VBoxContainer
## Search in repo (SEARCH.md): the text of every file of the working copy,
## or of a branch, a tag or a commit, searched with `git grep` as you type
## (the working copy's untracked files included). On the left a field (at its
## left end the version searched, `VersionButton`; Match case, Regex, Whole
## word and Include ignored in its options) over its chips, as History's: the
## paths searched (`path:`) or left out (`-path:`), typed in the field with
## History's completions or added from the + (without text, the files they
## pick are listed); then the results, grouped by file, with Settings'
## context lines around the matches. On the right the selected match's file, as the version searched
## has it, every match tinted, that version in a chip after its path off the
## working copy. A search of the working copy runs again when the files
## change, keeping the selected match, a branch's or tag's when it moves (one
## that is gone gives way to the working copy, with a toast); a commit's never
## does. Its options and each repository's last search (text, paths, version)
## outlive a restart.
##
## In the working copy, Ctrl+H opens a replace row under the field
## (`open_replace`): every match then shows struck through with what it
## becomes, in the results and the preview. Enter there or on a match
## replaces the selected match and moves to the next, a hovered row's button
## its line or its file's matches, Replace all (Ctrl+Alt+Enter) every listed
## match. A file or all says what it did in a toast with Undo (Edit → Undo
## too); a file with unsaved typing asks to save its edits first. The row
## starts closed after a restart.
##
## In the working copy the preview takes typing as the Changes diff does
## (DIFF_VIEW.md "Typing in the diff", through the worktree's one draft):
## its matches and its file's results follow the typing, a dot after its
## path marks unsaved edits, Ctrl+S saves. While they are unsaved the
## preview stays on its file; picking a match of another file, another version
## to search or closing the view asks Save / Discard / Cancel first.

## The user closed the view.
signal closed()

## Every open Search view (Settings' context lines reruns them).
const GROUP: StringName = &"search_views"
## How long typing pauses before the search runs (ms).
const DEBOUNCE_MSEC: int = 250
## The options' chips: id, icon, label.
const OPTION_CHIPS: Array[Dictionary] = [
	{"id": "match_case", "icon": "TextFile", "label": "Match case"},
	{"id": "regex", "icon": "Regex", "label": "Regex", "tooltip": "Regular expression"},
	{"id": "whole_word", "icon": "SelectAll", "label": "Whole word"},
	{"id": "ignored", "icon": "GitIgnore", "label": "Include ignored",
		"tooltip": "Also search the files .gitignore hides (build output, dependencies); can be slow"},
	{"id": "names", "icon": "TextFile", "label": "File names", "default": true, "value": true,
		"tooltip": "Also list the files whose name matches, first"},
]
## The options kept across restarts (`Core.search_options`).
const SAVED_OPTIONS: Array[String] = ["match_case", "regex", "whole_word", "ignored", "names"]
## The options that only apply to the working copy (greyed off it).
const WORKING_COPY_OPTIONS: Array[String] = ["ignored"]
## The kinds of filter, in the kinds menu's order (as History's paths).
const KINDS: Array[Dictionary] = [
	{"key": "path", "label": "File or folder"},
	{"key": "-path", "label": "Leave out file or folder"},
]

var session: RepoSession = null:
	set = set_session
## Shows toasts; set by the worktree view.
var feedback: Feedback = null
## The worktree's unsaved typing (Changes' or the preview's), asked about
## before a replace writes its file or the preview leaves it; set by the
## worktree view.
var unsaved: UnsavedEdits = null

## Whether the view is open (its button shows).
var _open: bool = false
## A search brought back at launch (`restore_state`) until it is read: as
## saved, so it saves the same until then.
var _restoring: bool = false
var _restored: Dictionary = {}
## The version searched came back with the last search (`open`) until its
## search ends: a commit that is gone gives way to the working copy.
var _scope_restored: bool = false
## The version searched (`{oid, subject}`: a commit with its subject, or a
## branch's or tag's full name with its short one), or empty for the working
## copy.
var _scope: Dictionary = {}
## The version the results and the preview shown are of, for the preview's
## chip: `_scope`, but for a moment after a ref that is gone gave way to the
## working copy.
var _shown_scope: Dictionary = {}
## Whether what is shown may be written (`info`'s `working`).
var _working: bool = true
## The lookup of a restored commit that could not be searched: is it gone?
var _gone_job: int = -1
## Which gone versions were said, shared with Files (the worktree view hands
## it on).
var lost_versions: LostVersions = LostVersions.new()
## The versions lost while the view was not on screen, to say when it is.
## (`[spec, name]` each).
var _lost: Array[PackedStringArray] = []
## `RepoSession.repo_search_info()` as last shown.
var _info: Dictionary = {}
## The preview's file (`path|rev`) and the line it was last scrolled to.
var _preview_key: String = ""
var _preview_line: int = 0
var _preview_lines: int = 0
var _debounce: Timer = Timer.new()
## The repository whose last query the field holds (`RepoSession.repo_path`),
## once the view opened on it; "" before. Its query is saved when the view
## closes, leaves the repository or the app quits.
var _query_repo: String = ""
## The saved options as this view last read or wrote them: a change made
## here is saved; another view's is not undone by this one.
var _saved_options: Dictionary = {}
## The header the user put the cursor on (`{file, path}`), kept there
## through folds and reruns until the cursor moves to a line; empty for none.
var _header: Dictionary = {}
## The line (1-based) a double-click or Enter in the results activated,
## while its action runs; 0 otherwise.
var _activated_number: int = 0
## Whether the replace row is open.
var _replacing: bool = false
## Replace and undo jobs running, to what each replaced ("all", "file",
## "line" or "undo").
var _replace_jobs: Dictionary[int, String] = {}
## The question about the preview's unsaved edits is open.
var _asking: bool = false

var _split: HSplitContainer = HSplitContainer.new()
var _left: VBoxContainer = VBoxContainer.new()
## The version searched, at the field's left end.
var _version: VersionButton = VersionButton.new()
## The path filters, under the field (made in `_build_field`).
var _filters: FilterChips = null
## What completes the word typed: `path:` and `-path:` with the tracked paths.
var _completion: FilterCompletionList = null
## The kinds of filter, from the + and `search.add_filter`.
var _kinds_menu: PopupMenu = null
## The field's text when it last changed, to tell a paste.
var _last_text: String = ""
## The completion list found nothing: asks again when the tracked paths
## arrive (they are listed when the field takes the focus).
var _completion_waiting: bool = false
## The text before what the completion list completes: the words before the
## last, or "" when it completes the whole text (a path with spaces).
var _completed_after: String = ""
var _field: FilterField = FileView.FILTER_FIELD.instantiate() as FilterField
var _options: OptionsPopover = null
var _replace_field: FilterField = FileView.FILTER_FIELD.instantiate() as FilterField
## Replace (the selected match) and Replace all, in the replace field.
var _replace_buttons: Array[Button] = []
var _list_area: Control = Control.new()
var _list: SearchResultsList = SearchResultsList.new()
var _loading: LoadingIndicator = LoadingIndicator.new()
var _message: Label = Label.new()
var _empty: EmptyState = EmptyState.create_compact()
## Under the results: the search stopped at the cap.
var _capped: Label = Label.new()
var _right: VBoxContainer = VBoxContainer.new()
var _bar: PanelContainer = PanelContainer.new()
## The preview's path and, off the working copy, its version.
var _versioned_path: VersionedPath = VersionedPath.new()
var _path: PathLabel = _versioned_path.path
## The unsaved dot drawn after the path (`PathLabel.mark`), and whether it shows.
var _dot: Texture2D = null
var _dot_shown: bool = false
## Under the path: the file changed on disk under the unsaved edits.
var _disk_bar: PanelContainer = PanelContainer.new()
var _disk_icon: TextureRect = TextureRect.new()
var _disk_buttons: Array[Button] = []
var _preview_area: Control = Control.new()
## The preview over the view's panel (Line history).
var _preview_split: BottomSplit = BottomSplit.new()
var _preview: SearchPreview = SearchPreview.new()
var _preview_loading: LoadingIndicator = LoadingIndicator.new()
var _preview_message: Label = Label.new()
var _preview_empty: EmptyState = EmptyState.create_compact()
var _menu: ActionMenu = ActionMenu.new()


func _ready() -> void:
	add_to_group(GROUP)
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
	_list.line_selected.connect(func(line: int) -> void:
		_header = {}
		if session != null:
			session.repo_search_select(line)
			_check_edits_left())
	_list.header_selected.connect(func(file: int, path: String) -> void: _header = {"file": file, "path": path})
	_list.name_selected.connect(func(file: int) -> void:
		_header = {}
		if session != null:
			session.repo_search_select_name(file)
			_check_edits_left())
	_list.name_activated.connect(func(_file: int) -> void: Actions.run_action(&"files.open", _list))
	_list.fold_requested.connect(func(path: String, folded: bool) -> void:
		if session != null:
			session.repo_search_fold(PackedStringArray([path]), folded))
	_list.line_activated.connect(func(_line: int, number: int) -> void:
		# Files opens on the line activated, a context line's too.
		_activated_number = number
		Actions.run_action(&"files.open", _list)
		_activated_number = 0)
	_list.context_menu_requested.connect(_show_menu)
	_list.replace_requested.connect(func(scope: String, index: int, path: String) -> void:
		if scope == "file":
			replace_file(index, path)
		else:
			replace_line(index, path))
	_list_area.add_child(_loading)
	for label: Label in [_message, _preview_message]:
		label.theme_type_variation = &"DimLabel"
		label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		label.mouse_filter = Control.MOUSE_FILTER_IGNORE
		label.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		label.hide()
	_list_area.add_child(_message)
	_list_area.add_child(_empty)
	_capped.theme_type_variation = &"SearchCapped"
	_capped.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_capped.hide()
	_left.add_child(_capped)
	_right.theme_type_variation = &"PaneColumn"
	_right.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_split.add_child(_right)
	_build_bar()
	_preview_area.clip_contents = true
	_right.add_child(_preview_split)
	_preview_split.set_area(_preview_area)
	_preview.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_preview.source = func(start: int, count: int) -> Array:
		return session.repo_search_preview_lines(start, count) if session != null else []
	_preview.context_menu_requested.connect(func(_row: int, at_position: Vector2) -> void:
		_popup_menu(Menus.search_preview(), _preview.get_screen_position() + at_position))
	_preview.editor = DiffEditing.new(_preview)
	_preview.editor.slot = "search"
	_preview.editor.session = session
	_preview.editor.ask_leave = func(proceed: Callable, cancelled: Callable) -> void:
		if unsaved != null:
			unsaved.leave(proceed, cancelled)
	_preview.hide()
	_preview_area.add_child(_preview)
	_preview_area.add_child(_preview_loading)
	_preview_area.add_child(_preview_message)
	_preview_area.add_child(_preview_empty)
	add_child(_menu)
	_debounce.one_shot = true
	_debounce.wait_time = DEBOUNCE_MSEC / 1000.0
	_debounce.timeout.connect(_run)
	add_child(_debounce)
	var saved: Dictionary = Core.search_options()
	for id: String in SAVED_OPTIONS:
		_saved_options[id] = bool(saved.get(id, id == "names"))
		_field.set_option(id, bool(_saved_options[id]))
	_update_names_chip()
	_update_scope()
	_show_results()
	_show_preview()


func _build_field() -> void:
	var filter_bar: PanelContainer = PanelContainer.new()
	filter_bar.theme_type_variation = &"FilterBar"
	_left.add_child(filter_bar)
	var column: VBoxContainer = VBoxContainer.new()
	column.add_theme_constant_override(&"separation", 2)
	filter_bar.add_child(column)
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"SearchFieldRow"
	column.add_child(row)
	_field.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_field.placeholder = tr("Search files")
	row.add_child(_field)
	_field.set_lead_button(_version)
	_version.version_chosen.connect(func(spec: String, version_name: String) -> void:
		set_scope({"oid": spec, "subject": version_name} if not spec.is_empty() else {}))
	_field.changed.connect(_on_field_changed)
	_field.submitted.connect(func(backwards: bool) -> void: step(not backwards))
	_field.done.connect(func() -> void: _list.grab_focus())
	_field.key_handler = _on_field_key
	_field.text_box().focus_entered.connect(func() -> void:
		if session != null:
			session.load_history_paths())
	_field.text_box().focus_exited.connect(func() -> void:
		# A click on a row lands before the focus leaves.
		(func() -> void: _completion.hide()).call_deferred())
	_options = _field.add_options()
	_options.add_section("Search", &"search.clear_options", &"Search")
	var chips: Array[Dictionary] = []
	chips.assign(OPTION_CHIPS)
	_options.add_chips("", chips)
	_filters = FilterChips.new()
	_filters.add_tooltip = func() -> String:
		return TooltipCard.text_for(tr("Add filter"), Actions.shortcut_text(&"search.add_filter"))
	_filters.filters_changed.connect(func(_now: PackedStringArray) -> void: _on_filters_changed())
	_filters.edit_requested.connect(_edit_filter)
	_filters.add_requested.connect(open_filter_menu)
	_completion = FilterCompletionList.new()
	add_child(_completion)
	_completion.picked.connect(_pick)
	_kinds_menu = PopupMenu.new()
	add_child(_kinds_menu)
	_kinds_menu.id_pressed.connect(func(id: int) -> void: start_filter(String(KINDS[id]["key"])))
	# The replace row, as Find in file's.
	_replace_field.show_icon = false
	_replace_field.escape_cancels = true
	_replace_field.placeholder = "Replace"
	_replace_field.visible = false
	column.add_child(_replace_field)
	for entry: Array in [[&"Replace", false], [&"ReplaceAll", true]]:
		var button: Button = _replace_field.add_button(entry[0], "")
		button.pressed.connect(replace_all if bool(entry[1]) else replace_selected)
		_replace_buttons.append(button)
	_replace_field.changed.connect(_apply_replace)
	_replace_field.submitted.connect(func(_backwards: bool) -> void: replace_selected())
	_replace_field.cancelled.connect(close_replace)
	_replace_field.done.connect(func() -> void: _list.grab_focus())
	# The chips go last, under the replace row (which belongs to the text).
	column.add_child(_filters)
	_update_replace_tooltips()


func _build_bar() -> void:
	_bar.theme_type_variation = &"FileBar"
	_right.add_child(_bar)
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"HeaderRow"
	_bar.add_child(row)
	_versioned_path.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(_versioned_path)
	_path.path_links = true
	_path.folder_tip = "Search in %s"
	_path.file_tip = "Open %s in Files"
	_path.path_clicked.connect(func(path: String) -> void:
		if path.ends_with("/"):
			SearchIn.request(path)
		else:
			Actions.run_by_pointer(&"files.open", _path))
	_path.menu_requested.connect(func(path: String, at: Vector2) -> void:
		if path.ends_with("/"):
			_menu.open_in_scope(Menus.folder([], false), at, FolderTarget.scope(path))
		else:
			_menu.open(Menus.search_file(), at))
	_versioned_path.chip.pressed.connect(func() -> void: _version.open_picker(_versioned_path.chip))
	# The changed-on-disk strip, as the Changes diff's.
	_disk_bar.theme_type_variation = &"DiskChangedBar"
	_right.add_child(_disk_bar)
	var disk_row: HBoxContainer = HBoxContainer.new()
	disk_row.theme_type_variation = &"DiffHeaderRow"
	_disk_bar.add_child(disk_row)
	_disk_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_disk_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_disk_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	disk_row.add_child(_disk_icon)
	var disk_text: Label = Label.new()
	disk_text.text = "Changed on disk since you started editing"
	disk_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	disk_text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	disk_text.clip_text = true
	disk_text.mouse_filter = Control.MOUSE_FILTER_PASS
	disk_text.tooltip_text = "Reload drops your edits (Ctrl+Z brings them back); Overwrite saves them over the file"
	disk_row.add_child(disk_text)
	for entry: Array in [["reload", "Reload"], ["overwrite", "Overwrite"]]:
		var button: Button = Button.new()
		button.text = String(entry[1])
		button.focus_mode = Control.FOCUS_NONE
		var id: String = String(entry[0])
		button.pressed.connect(func() -> void:
			if session == null:
				return
			if id == "reload":
				session.reload_draft()
			else:
				session.save_draft(true))
		disk_row.add_child(button)
		_disk_buttons.append(button)
	_disk_bar.hide()


func _notification(what: int) -> void:
	if what == NOTIFICATION_EXIT_TREE or what == NOTIFICATION_WM_CLOSE_REQUEST:
		save_query()
	if what == NOTIFICATION_PREDELETE:
		for node: Node in [_loading, _empty, _preview_loading, _preview_empty]:
			if is_instance_valid(node) and node.get_parent() == null:
				node.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	if what == NOTIFICATION_VISIBILITY_CHANGED:
		_say_lost()
	if what == NOTIFICATION_TRANSLATION_CHANGED:
		_field.placeholder = tr("Search files")
		_update_replace_tooltips()
		_update_scope()
		_show_results()
		_show_preview()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.search_changed.disconnect(_on_paths_maybe_listed)
		session.repo_search_changed.disconnect(_on_search_changed)
		session.repo_search_preview_changed.disconnect(_show_preview)
		session.repo_search_version_lost.disconnect(_on_version_lost)
		session.revision_found.disconnect(_on_revision_found)
		session.job_finished.disconnect(_on_job_finished)
	save_query()
	_query_repo = ""
	_replace_jobs.clear()
	_gone_job = -1
	_lost.clear()
	session = value
	_list.session = session
	_version.session = session
	_versioned_path.chip.session = session
	if _preview.editor != null:
		_preview.editor.session = session
	if session != null:
		session.search_changed.connect(_on_paths_maybe_listed)
		session.repo_search_changed.connect(_on_search_changed)
		session.repo_search_preview_changed.connect(_show_preview)
		session.repo_search_version_lost.connect(_on_version_lost)
		session.revision_found.connect(_on_revision_found)
		session.job_finished.connect(_on_job_finished)


# --- Opening and closing --------------------------------------------------------

## Opens the search (the worktree shows its tab), searching `text` when it
## is not empty, else the last search's text. `scope` (`{oid, subject}`)
## searches that version (`_scope`), an empty one the working copy; null
## keeps the version.
## `paths` (files and folders ending in `/`) replace the path chips; null
## keeps them.
func open(text: String = "", scope: Variant = null, paths: Variant = null) -> void:
	# Another version's search shows no file typed in: its edits are saved first.
	if scope is Dictionary and not (scope as Dictionary).is_empty() and has_unsaved_edits():
		unsaved.leave(open.bind(text, scope, paths))
		return
	_open = true
	if session != null and _query_repo != session.repo_path():
		_query_repo = session.repo_path()
		if text.is_empty() and _field.text().is_empty() and _filters.filters().is_empty():
			var saved: Dictionary = Core.search_state(_query_repo)
			text = String(saved["text"])
			_filters.set_filters(saved["filters"] as PackedStringArray)
			if scope == null and _scope.is_empty():
				scope = saved["scope"]
				_scope_restored = not (scope as Dictionary).is_empty()
	if scope is Dictionary:
		_gone_job = -1
		_scope = (scope as Dictionary).duplicate()
		lost_versions.found(searched_rev())
		_update_scope()
	if paths is PackedStringArray:
		set_path_filters(paths as PackedStringArray)
	if not text.is_empty():
		_field.text_box().text = text
	_run()


## Searches for every use of `name` (the whole word, in its case, in every
## file) in the commit `scope` names or, with an empty one, the working copy;
## null keeps what it searched.
func open_uses(name_text: String, scope: Variant) -> void:
	_options.set_value("match_case", true)
	_options.set_value("whole_word", true)
	_options.set_value("regex", false)
	_update_names_chip()
	open(name_text, scope, PackedStringArray())


func is_open() -> bool:
	return _open


## Ends the search and closes the view (asking about the preview's unsaved
## edits first).
func close() -> void:
	if has_unsaved_edits():
		unsaved.leave(close)
		return
	save_query()
	close_replace()
	_end()
	closed.emit()


## Ends the search and shows the empty state; the view stays open.
func reset() -> void:
	if has_unsaved_edits():
		unsaved.leave(reset)
		return
	_scope = {}
	_update_scope()
	_filters.set_filters(PackedStringArray())
	_set_field("")
	_end()


func _end() -> void:
	_open = false
	_restoring = false
	_scope_restored = false
	_debounce.stop()
	if session != null:
		session.close_repo_search()
	_info = {}
	_preview_key = ""
	_list.reload(0)
	_show_results()
	_show_preview()


## What a restart brings back (text values): the text, the version searched
## and the match selected; empty without a search.
func saved_state() -> Dictionary:
	if not _open or not _has_query():
		return {}
	if _restoring:
		return _restored.duplicate()
	var found: Dictionary = selected_match()
	return {"text": _searched_text(), "rev": searched_rev(), "subject": searched_subject(),
		"paths": "\n".join(_filters.filters()),
		"path": String(found.get("path", "")), "line": str(int(found.get("number", 0)))}


## Searches what `state` describes (`saved_state`), with today's options,
## and selects its match once listed (else the first one). A version that is
## gone gives way to the working copy, with a toast.
func restore_state(state: Dictionary) -> void:
	var text: String = String(state.get("text", ""))
	var paths: PackedStringArray = String(state.get("paths", "")).split("\n", false)
	if session == null or (text.is_empty() and paths.is_empty()):
		return
	_restored = state.duplicate()
	_restoring = true
	_filters.set_filters(paths)
	var rev: String = String(state.get("rev", ""))
	open(text, {"oid": rev, "subject": String(state.get("subject", ""))} if not rev.is_empty() else {})
	var path: String = String(state.get("path", ""))
	var line: int = String(state.get("line", "0")).to_int()
	if not path.is_empty() and line > 0:
		session.repo_search_select_match(path, line)


# --- Back and forward (`ViewPlaces`) --------------------------------------------

## What tells the search and the match on screen from others.
func place_key() -> String:
	var saved: Dictionary = saved_state()
	if saved.is_empty():
		return ""
	# One a restart brought back lacks what was empty.
	var parts: PackedStringArray = PackedStringArray()
	for id: String in ["text", "rev", "paths", "path", "line"]:
		parts.append(String(saved.get(id, "")))
	return "%s|%s" % ["|".join(parts), JSON.stringify(_option_values())]


## What `show_place` shows again.
func place() -> Dictionary:
	return {"search": saved_state(), "options": _option_values()}


## Searches what `state` (`place()`) describes again and selects its match;
## a search still open only goes to the match.
func show_place(state: Dictionary) -> void:
	var saved: Dictionary = state["search"]
	if session == null or saved.is_empty():
		return
	var now: Dictionary = saved_state()
	var same: bool = _option_values() == state["options"]
	for id: String in ["text", "rev", "paths"]:
		same = same and String(now.get(id, "")) == String(saved.get(id, ""))
	if same:
		var line: int = int(String(saved.get("line", "0")))
		if line > 0:
			session.repo_search_select_match(String(saved.get("path", "")), line)
		return
	var options: Dictionary = state["options"]
	for id: String in options:
		_options.set_value(id, options[id])
	_update_names_chip()
	restore_state(saved)


func _option_values() -> Dictionary:
	var out: Dictionary = {}
	for chip: Dictionary in OPTION_CHIPS:
		out[String(chip["id"])] = bool(_options.value(String(chip["id"])))
	return out


## Focuses the field, its text selected.
func focus_field() -> void:
	_field.focus_text()


## The list when there are results, else the field.
func focus_files() -> void:
	if _list.row_count() > 0:
		_list.grab_focus()
	else:
		_field.focus_text()


## Searches the version `scope` names (`{oid, subject}`, as `_scope`), or the
## working copy when it is empty.
func set_scope(scope: Dictionary) -> void:
	# Another version's search shows no file typed in: its edits are saved first.
	if not scope.is_empty() and has_unsaved_edits():
		unsaved.leave(set_scope.bind(scope))
		return
	_gone_job = -1
	_scope = scope.duplicate()
	lost_versions.found(searched_rev())
	_update_scope()
	_run()


## Opens the kinds of filter at `at_position` (on the screen), or under the
## field's end.
func open_filter_menu(at_position: Vector2 = Vector2.INF) -> void:
	_kinds_menu.clear()
	for i: int in KINDS.size():
		var kind: Dictionary = KINDS[i]
		_kinds_menu.add_icon_item(AppTheme.icon(FilterChips.icon_for(String(kind["key"]), "")),
				tr(String(kind["label"])), i)
	var at: Vector2 = at_position
	if at == Vector2.INF:
		at = _field.get_screen_transform() * Vector2(0.0, _field.size.y)
	_kinds_menu.reset_size()
	_kinds_menu.popup(Rect2i(Vector2i(at), Vector2i.ZERO))


## Starts typing a filter of `key` in the field (`path:`) after its text
## (`replace_word`: in place of the word being typed, a key picked from the
## completions) and lists its values.
func start_filter(key: String, replace_word: bool = false) -> void:
	var text: String = _text_before_word() if replace_word else _field.text()
	if not text.is_empty() and not text.ends_with(" "):
		text += " "
	_set_field(text + key + ":")
	_field.focus_text()
	_field.text_box().deselect()
	_field.text_box().caret_column = _field.text().length()
	_on_text_changed()


## Adds the path filter `token` (`path:src/`, `-path:tests/`) to the chips
## and searches; false when it is no path filter.
func add_filter(token: String) -> bool:
	var filter: Dictionary = Core.history_filter(token)
	if filter.is_empty() or not String(filter["key"]) in ["path", "-path"]:
		return false
	_filters.add(String(filter["token"]))
	_on_filters_changed()
	return true


## Makes `paths` (files and folders ending in `/`) the path chips, in place
## of every path chip there (no search: the caller runs it).
func set_path_filters(paths: PackedStringArray) -> void:
	var tokens: PackedStringArray = PackedStringArray()
	for path: String in paths:
		var filter: Dictionary = Core.history_filter(SearchIn.token(path))
		if not filter.is_empty():
			tokens.append(String(filter["token"]))
	_filters.set_filters(tokens)


## Leaves `path` (a file, or a folder ending in `/`) out of the results: a
## `-path:` chip, then a search.
func leave_out(path: String) -> void:
	add_filter(SearchIn.token(path, true))


## The path filters searched, as tokens (`path:src/`, `-path:tests/`).
func filters() -> PackedStringArray:
	return _filters.filters()


## Keys in the field before its own: the completion list's, Tab (typed
## path filters), Enter on typed path filters, Backspace in an empty field
## (the last chip) and Escape in an empty field (the chips), as History's.
func _on_field_key(key: InputEventKey) -> bool:
	if _completion.handle_key(key):
		return true
	var empty: bool = _field.text().is_empty()
	match key.keycode:
		KEY_TAB:
			return not empty and not key.shift_pressed and _convert_typed()
		KEY_ENTER, KEY_KP_ENTER:
			return not key.shift_pressed and _convert_typed()
		KEY_BACKSPACE:
			if empty and _filters.remove_last():
				_on_filters_changed()
				return true
		KEY_ESCAPE:
			if empty and not _filters.filters().is_empty():
				_filters.set_filters(PackedStringArray())
				_on_filters_changed()
				return true
	return false


## Turns the typed `path:` and `-path:` words into chips, keeping the rest
## as text; false when there are none.
func _convert_typed() -> bool:
	var split: Dictionary = Core.search_split_text(_field.text())
	var tokens: PackedStringArray = split["filters"]
	if tokens.is_empty():
		return false
	for token: String in tokens:
		_filters.add(token)
	_completion.hide()
	_set_field(String(split["text"]))
	_on_filters_changed()
	return true


## Sets the field's text, as no paste (no search: the caller runs it).
func _set_field(text: String) -> void:
	_last_text = text
	_field.set_text(text)


func _on_field_changed() -> void:
	var text: String = _field.text()
	var pasted: bool = text.length() - _last_text.length() > 1 and text.contains("path:")
	_last_text = text
	if pasted and _convert_typed():
		return
	_on_text_changed()


func _on_text_changed() -> void:
	_last_text = _field.text()
	_update_names_chip()
	_update_completion()
	_debounce.start()


## A chip came or went: search again at once.
func _on_filters_changed() -> void:
	_run()


## A completion was picked: a key waits for its value in the field, a
## path becomes a chip in place of the word typed.
func _pick(entry: Dictionary) -> void:
	if entry.is_empty():
		return
	if String(entry["value"]).is_empty():
		start_filter(String(entry["key"]), true)
		return
	_completion.hide()
	_set_field(_completed_after.strip_edges())
	_filters.add(String(entry["token"]))
	_on_filters_changed()


## A chip's body was clicked: its token goes back into the field.
func _edit_filter(token: String) -> void:
	var text: String = _field.text().strip_edges()
	_set_field((text + " " if not text.is_empty() else "") + token)
	_field.focus_text()
	_field.text_box().deselect()
	_field.text_box().caret_column = _field.text().length()
	_on_filters_changed()
	_update_completion()


## The word being typed: the text after its last space.
func _typed_word() -> String:
	var text: String = _field.text()
	return text.substr(text.rfind(" ") + 1)


## The text before the word being typed.
func _text_before_word() -> String:
	var text: String = _field.text()
	return text.left(text.rfind(" ") + 1)


## Whether `word` is a path filter being typed (`path:`, `-path:src`).
static func _is_filter_word(word: String) -> bool:
	var colon: int = word.find(":")
	return colon > 0 and word.left(colon).to_lower() in ["path", "-path"]


## The text searched: the field's, less a path filter being typed.
func _searched_text() -> String:
	var text: String = _field.text()
	if _is_filter_word(_typed_word()):
		text = _text_before_word().trim_suffix(" ")
	return text


## Whether there is something to search: text, or a chip that picks files
## (without text they are listed).
func _has_query() -> bool:
	if not _searched_text().is_empty():
		return true
	for token: String in _filters.filters():
		if not token.begins_with("-"):
			return true
	return false


## Offers what completes the word typed: `path:`, `-path:` and tracked
## paths, as History's field does.
func _update_completion() -> void:
	var typed: String = _typed_word().strip_edges()
	_completion_waiting = false
	_completed_after = _text_before_word()
	if session == null or typed.is_empty() or not _field.text_box().has_focus():
		_completion.hide()
		return
	var found: Array[Dictionary] = session.search_filter_completions(typed, 8)
	var whole: String = _field.text().strip_edges()
	if found.is_empty() and whole != typed and not _is_filter_word(typed):
		found = session.search_filter_completions(whole, 8)
		typed = whole
		_completed_after = ""
	var keep: Array[Dictionary] = []
	for entry: Dictionary in found:
		if String(entry["key"]) == "path" and not typed.contains(":"):
			var path: String = String(entry["value"])
			if not path.to_lower().begins_with(typed.to_lower()) and not typed.contains("/"):
				continue
		keep.append(entry)
	_completion_waiting = keep.is_empty()
	_completion.show_for(_field, keep, typed, _is_filter_word(typed))


## History's search changed, which says when the tracked paths arrive.
func _on_paths_maybe_listed() -> void:
	if _completion.visible or _completion_waiting:
		_update_completion()


func _update_scope() -> void:
	if _filters == null:
		return  # Not built yet: `_ready` shows it.
	_version.show_version(searched_rev(), searched_subject())
	for id: String in WORKING_COPY_OPTIONS:
		(_options.control(id) as ToggleChip).disabled = not searched_rev().is_empty()
	_update_shown_version()
	_apply_replace()


## The chip after the preview's path, and what the version shown allows.
func _update_shown_version() -> void:
	var working: bool = session == null or bool(session.repo_search_info().get("working", true))
	if working or not searched_rev().is_empty():
		_shown_scope = _scope
	_versioned_path.chip.show_version(String(_shown_scope.get("oid", "")), String(_shown_scope.get("subject", "")))
	if working != _working:
		_working = working
		_apply_replace()


## The branch or tag searched is gone: the core searches the working copy.
func _on_version_lost(version_name: String) -> void:
	# Another version was picked meanwhile.
	if version_name not in [searched_rev(), VersionButton.label_of(searched_rev(), "")]:
		return
	_lose_version()
	# Its options count again: Include ignored was off for the ref.
	if _options.value("ignored"):
		_run()


## Goes back to the working copy, and says that the version is gone once the
## view is on screen.
func _lose_version() -> void:
	_lost.append(PackedStringArray([searched_rev(), VersionButton.label_of(searched_rev(), searched_subject())]))
	_scope = {}
	_update_scope()
	_say_lost()


func _say_lost() -> void:
	if not is_visible_in_tree() or feedback == null:
		return
	for lost: PackedStringArray in _lost:
		lost_versions.say(feedback, lost[0], lost[1])
	_lost.clear()


## Whether the restored commit that could not be searched is gone: the
## working copy instead. When git failed to tell, its error stays.
func _on_revision_found(job: int, commit: Dictionary, error: Dictionary) -> void:
	if job != _gone_job:
		return
	_gone_job = -1
	if commit.is_empty() and error.is_empty() and not _scope.is_empty():
		_lose_version()
		_run()


## File names is greyed while Regex is on: a pattern never matches names.
func _update_names_chip() -> void:
	if _options != null:
		_options.set_disabled("names", "Not with Regex" if bool(_options.value("regex")) else "")


## Whether an option differs from its default (Clear options has work).
func has_options() -> bool:
	return _options != null and _options.count() > 0


## The search the field and options ask for: `[text, options]`.
func query() -> Array:
	var options: Dictionary = {"rev": String(_scope.get("oid", "")), "paths": _filters.filters()}
	for chip: Dictionary in OPTION_CHIPS:
		var id: String = String(chip["id"])
		options[id] = bool(_options.value(id))
	options["context"] = int(Core.settings().get("search_context", 0))
	if not String(options["rev"]).is_empty():
		for id: String in WORKING_COPY_OPTIONS:
			options[id] = false
	return [_searched_text(), options]


## Saves the search (text, paths, version) as the repository's last one
## (none forgets it), once the view opened on it.
func save_query() -> void:
	if _query_repo.is_empty() or not is_node_ready():
		return
	var error: String = Core.set_search_state(_query_repo, _searched_text(), _filters.filters(), _scope)
	if not error.is_empty():
		push_warning("Could not save the last search: %s" % error)


func _run() -> void:
	_debounce.stop()
	var options: Dictionary = {}
	for id: String in SAVED_OPTIONS:
		options[id] = _options.value(id)
	if options != _saved_options:
		_saved_options = options
		Core.set_search_options(options)
	# Shown with nothing open (a pinned Search after Close), typing opens it.
	if session == null or not (_open or is_visible_in_tree() and _has_query()):
		return
	_open = true
	var asked: Array = query()
	_header = {}
	session.search_repo(String(asked[0]), asked[1] as Dictionary)
	# A search closed and opened again starts without the replacement.
	if _replacing:
		session.repo_search_set_replace(_replace_field.text(), replace_reason().is_empty())
	_on_search_changed()


# --- Results --------------------------------------------------------------------

func _on_search_changed() -> void:
	if session == null:
		return
	var previous_line: int = int(_info.get("selected", -1))
	var previous_name: int = int(_info.get("selected_name", -1))
	_info = session.repo_search_info()
	if _restoring or _scope_restored:
		match String(_info.get("state", "")):
			"error":
				_restoring = false
				_scope_restored = false
				if not _scope.is_empty():
					# Brought back: the commit searched may be gone.
					_gone_job = session.find_revision(searched_rev())
			"done":
				_restoring = false
				_scope_restored = false
	_list.files_only = bool(_info.get("files_only", false))
	_list.reload(int(_info.get("rows", 0)))
	var header_row: int = session.repo_search_row_of_file(int(_header["file"])) if not _header.is_empty() else -1
	if header_row >= 0 and _list.path_at(header_row) == String(_header["path"]):
		_list.put_cursor(header_row)
	else:
		_header = {}
		_list.put_cursor(int(_info.get("selected_row", -1)))
	_show_results()
	_update_shown_version()
	OpenWith.prefetch(target_absolute())
	# The preview goes without matches, and comes back with them (the file
	# previewed may be the same, which sends no preview change).
	if has_matches() != _bar.visible and String(_info.get("state", "")) != "loading":
		_show_preview()
	# Another match of the file shown: its marks and the line it scrolls to.
	if int(_info.get("selected", -1)) != previous_line or int(_info.get("selected_name", -1)) != previous_name:
		_preview.invalidate()
		_scroll_preview(false)


## Steps to the next match (or the previous one), wrapping, and shows it.
func step(forward: bool) -> void:
	if session == null:
		return
	var row: int = session.repo_search_step(forward)
	if row >= 0:
		_header = {}
		_on_search_changed()
		_list.scroll_to_row(row)
		_check_edits_left()


## Whether the search has matches to step through: lines, or files
## matching by name.
func has_matches() -> bool:
	return int(_info.get("lines", 0)) > 0 or int(_info.get("names", 0)) > 0


## What a search that stopped at its cap says.
func _capped_text() -> String:
	var shown: String = thousands(int(_info.get("matches", 0)))
	if bool(_info.get("files_only", false)):
		return tr("Showing %s of %s files") % [shown, thousands(int(_info.get("files_total", 0)))]
	return tr("Stopped at %s matches. Narrow the search.") % shown


func fold_all(folded: bool) -> void:
	if session != null:
		session.repo_search_fold_all(folded)


## Whether any file is folded (`folded`) or open.
func has_fold(folded: bool) -> bool:
	if session == null or int(_info.get("files", 0)) == 0:
		return false
	if not folded:
		return int(_info.get("rows", 0)) > int(_info.get("files", 0))
	return int(_info.get("rows", 0)) < int(_info.get("files", 0)) + int(_info.get("lines", 0)) \
			+ int(_info.get("context_lines", 0))


func _show_results() -> void:
	var state: String = String(_info.get("state", "idle"))
	var rows: int = int(_info.get("rows", 0))
	var matches: int = int(_info.get("matches", 0))
	var capped: bool = bool(_info.get("capped", false))
	var error: Dictionary = _info.get("error", {})
	_message.hide()
	_empty.hide()
	if state == "loading" and rows == 0:
		_loading.show_loading(true)
	elif state == "loading" or bool(_info.get("reloading", false)):
		_loading.show_loading(false)
	else:
		_loading.hide_loading()
	if state == "error":
		_message.text = _error_text(error)
		_message.show()
	elif state == "idle" or not _has_query():
		_empty.show_compact(&"Search", "Search the files")
		_empty.show()
	elif state == "done" and rows == 0:
		var heading: String = "No matches"
		if not searched_rev().is_empty():
			heading = tr("No matches in %s") % VersionButton.label_of(searched_rev(), searched_subject())
		if not has_options():
			_empty.show_compact(&"Search", heading)
		else:
			_empty.show_compact(&"Search", heading, "Clear options",
					func() -> void: Actions.run_action(&"search.clear_options"), &"Clear")
		_empty.show()
	if state in ["idle", "error"] or not _has_query():
		_field.set_count("")
	elif capped:
		_field.set_count("%s+" % thousands(matches), true)
	else:
		_field.set_count(thousands(matches) if state == "done" or matches > 0 else "")
	_capped.text = _capped_text()
	_capped.visible = capped and state == "done"
	_update_replace_buttons()


func _error_text(error: Dictionary) -> String:
	var message: String = String(error.get("message", ""))
	return tr("Search failed") + ("\n" + message if not message.is_empty() else "")


## `value` with thousands separated ("10,000").
static func thousands(value: int) -> String:
	var digits: String = str(absi(value))
	var out: String = ""
	while digits.length() > 3:
		out = "," + digits.right(3) + out
		digits = digits.left(digits.length() - 3)
	return ("-" if value < 0 else "") + digits + out


# --- Replace --------------------------------------------------------------------

## Opens the replace row (Ctrl+H), its field focused; a working copy's
## search only.
func open_replace() -> void:
	if not can_replace():
		return
	_replacing = true
	_replace_field.show()
	_apply_replace()
	_replace_field.focus_text()


## Closes the replace row; the matches show as found again.
func close_replace() -> void:
	if not _replacing:
		return
	var focused: bool = _replace_field.text_box().has_focus()
	_replacing = false
	_replace_field.hide()
	_apply_replace()
	if focused:
		_field.focus_text()


## Whether the replace row is open.
func is_replacing() -> bool:
	return _replacing


## Whether the search can replace: open, of the working copy (and what is
## shown is its own).
func can_replace() -> bool:
	return session != null and _open and replace_reason().is_empty()


## Why Replace is greyed (a key), or "" when it is not.
func replace_reason() -> String:
	return "Not the working copy" if not searched_rev().is_empty() or not _working else ""


## Whether there are matching lines to replace (not only names).
func has_lines() -> bool:
	return int(_info.get("lines", 0)) > 0


## What the replacement is (the replace field's text).
func replacement() -> String:
	return _replace_field.text()


## Shows the replacement in the results and the preview while the row is
## open on a working copy's search, and stops otherwise.
func _apply_replace() -> void:
	var on: bool = _replacing and replace_reason().is_empty()
	_list.replacing = on
	_preview.replacing = on
	if session != null:
		session.repo_search_set_replace(_replace_field.text(), on)
	_preview.invalidate()
	_update_replace_buttons()


func _update_replace_buttons() -> void:
	var reason: String = replace_reason()
	for i: int in _replace_buttons.size():
		var button: Button = _replace_buttons[i]
		button.disabled = not reason.is_empty() or not has_lines()
	_replace_field.text_box().editable = reason.is_empty()
	_replace_field.tooltip_text = tr(reason) if not reason.is_empty() else ""


func _update_replace_tooltips() -> void:
	if _replace_buttons.size() < 2:
		return
	_replace_buttons[0].tooltip_text = TooltipCard.text_for(tr("Replace"), "Enter")
	# The key is the action's (registered after the view is made: read on open).
	_replace_buttons[1].tooltip_text = TooltipCard.text_for(tr("Replace all"),
			Actions.shortcut_text(&"search.replace_all"))


## Replaces the selected match's line and moves to the next match (Enter
## in the replace field); without one, selects the first.
func replace_selected() -> void:
	var line: int = int(_info.get("selected", -1))
	if line < 0:
		step(true)
		return
	replace_line(line, String(selected_match().get("path", "")))


## Replaces the matches of listed line `line` (in `path`) and moves to the
## next match. Quiet unless the line was left.
func replace_line(line: int, path: String) -> void:
	if line < 0 or not _replacing or not can_replace():
		return
	_saved_first(PackedStringArray([path]), func() -> void:
		_start_replace("line", line)
		step(true))


## Replaces every listed match of file `file` (at `path`).
func replace_file(file: int, path: String) -> void:
	if file < 0 or not _replacing or not can_replace():
		return
	_saved_first(PackedStringArray([path]), func() -> void: _start_replace("file", file))


## Replaces every listed match (Ctrl+Alt+Enter); a capped search's rerun
## lists the rest.
func replace_all() -> void:
	if not _replacing or not can_replace() or not has_lines():
		return
	var paths: PackedStringArray = PackedStringArray()
	if unsaved != null and unsaved.is_dirty():
		paths = String(session.repo_search_text("paths").get("text", "")).split("\n", false)
	_saved_first(paths, func() -> void: _start_replace("all", 0))


## Takes back the newest replace (Edit → Undo, the toast's Undo).
func undo_replace() -> void:
	if session == null:
		return
	var job: int = session.undo_search_replace()
	if job >= 0:
		_replace_jobs[job] = "undo"


## Runs `run`, after Changes' Save / Discard / Cancel question when its
## unsaved edits are to one of `paths`.
func _saved_first(paths: PackedStringArray, run: Callable) -> void:
	if unsaved != null and unsaved.is_dirty() and paths.has(unsaved.path()):
		unsaved.leave(run)
	else:
		run.call()


func _start_replace(scope: String, index: int) -> void:
	if session == null:
		return
	var job: int = session.repo_search_replace(scope, index, _replace_field.text())
	if job >= 0:
		_replace_jobs[job] = scope


func _on_job_finished(job: int, _label: String, ok: bool, error: Dictionary) -> void:
	if not _replace_jobs.has(job):
		return
	var scope: String = _replace_jobs[job]
	_replace_jobs.erase(job)
	if feedback == null or feedback.toasts == null:
		return
	if not ok:
		feedback.toasts.show_toast(tr("Replace failed") if scope != "undo" else tr("Undo failed"),
				String(error.get("message", "")))
		return
	var done: Dictionary = session.search_replaced(job)
	if String(done.get("kind", "")) == "undone":
		var left: PackedStringArray = done.get("left", PackedStringArray())
		if not left.is_empty():
			feedback.toasts.show_toast(tr("Undid replace"), tr("Edited since, left: %s") % _names(left))
		return
	var replaced: int = int(done.get("replaced", 0))
	var files: int = int(done.get("files", 0))
	var notes: PackedStringArray = []
	var changed: PackedStringArray = done.get("changed", PackedStringArray())
	var not_text: PackedStringArray = done.get("not_text", PackedStringArray())
	if not changed.is_empty():
		notes.append(tr("Edited since, left: %s") % _names(changed))
	if not not_text.is_empty():
		notes.append(tr("Not UTF-8, left: %s") % _names(not_text))
	var stopped: String = stopped_note(done, session)
	if not stopped.is_empty():
		notes.append(stopped)
	var note: String = "  ·  ".join(notes)
	if replaced == 0 and not stopped.is_empty():
		feedback.toasts.show_toast(tr("Replace failed"), note)
		return
	if replaced == 0:
		if not note.is_empty():
			feedback.toasts.show_toast(tr("Nothing replaced"), note)
		return
	# A single line is quiet: its Undo is Edit → Undo.
	if scope == "line" and note.is_empty():
		return
	var title: String = tr("Replaced %s in 1 file") % thousands(replaced) if files == 1 \
			else tr("Replaced %s in %s files") % [thousands(replaced), thousands(files)]
	var panel: PanelContainer = feedback.toasts.show_success(title, undo_replace, "Undo", [], note)
	feedback.tie_undo(session, job, panel)


## Why a replace stopped before its last file, for its toast, or "".
static func stopped_note(done: Dictionary, on: RepoSession) -> String:
	if String(done.get("stopped", "")).is_empty():
		return ""
	var why: String = String(done["stopped"])
	if bool(done.get("disconnected", false)):
		why = TranslationServer.translate("Disconnected from %s") \
				% String(Core.ssh_location(on.repo_path()).get("name", ""))
	return TranslationServer.translate("Stopped before the last file: %s") % why


## File names for a toast: the first three, then how many more.
static func _names(paths: PackedStringArray) -> String:
	var shown: PackedStringArray = []
	for i: int in mini(3, paths.size()):
		shown.append(paths[i].get_file())
	var out: String = ", ".join(shown)
	if paths.size() > 3:
		out += " " + TranslationServer.translate("+%d more") % (paths.size() - 3)
	return out


# --- Preview --------------------------------------------------------------------

func _show_preview() -> void:
	var shown: Dictionary = session.repo_search_preview_info() if session != null else {}
	# A file stays previewed while a new search runs; without matches it goes.
	var has_preview: bool = bool(shown.get("open", false)) 			and (has_matches() or String(_info.get("state", "")) == "loading")
	var state: String = String(shown.get("state", ""))
	_preview_message.hide()
	_preview_empty.hide()
	_bar.visible = has_preview
	_show_draft_state(shown if has_preview and state == "text" else {})
	if not has_preview:
		_preview_key = ""
		_preview.hide()
		_preview_loading.hide_loading()
		_preview_empty.show_compact(&"TextFile", "No match selected")
		_preview_empty.show()
		return
	var path: String = String(shown.get("path", ""))
	var rev: String = String(shown.get("rev", ""))
	_versioned_path.show_path(path)
	_update_shown_version()
	var key: String = path + "|" + rev
	if state == "loading":
		if key != _preview_key:
			_preview.hide()
		_preview_loading.show_loading(key != _preview_key)
		return
	_preview_loading.hide_loading()
	if state != "text":
		_preview.hide()
		_preview_key = ""
		var error: Dictionary = shown.get("error", {})
		_preview_message.text = {
			"binary": tr("Binary file"),
			"too_large": tr("Too large to show (%s)") % String.humanize_size(int(shown.get("bytes", 0))),
			"missing": tr("The file is gone"),
		}.get(state, _error_text(error))
		_preview_message.show()
		return
	var same: bool = key == _preview_key
	_preview_key = key
	_preview_lines = int(shown.get("lines", 0))
	_preview.show()
	_preview.show_lines(_preview_lines, _preview_lines, same)
	_scroll_preview(not same)
	_show_draft_state(shown)


## Brings the selected match's line into view: always when `force` (another
## file), else when the selected line changed or is off screen.
func _scroll_preview(force: bool) -> void:
	if session == null or not _preview.visible or _preview_key.is_empty():
		return
	# Typing keeps the caret's line in view, not the selected match's.
	if not force and _preview.is_editing():
		return
	var line: int = int(session.repo_search_preview_info().get("line", 0))
	# A file selected by its name shows from the top.
	if line <= 0 and int(_info.get("selected_name", -1)) >= 0:
		line = 1
	if line <= 0:
		return
	if force or line != _preview_line or not _preview.shows_line(line - 1):
		_preview_line = line
		if _preview.is_inside_tree() and _preview.size.y > 0.0:
			_preview.go_to_line(line - 1)
		else:
			_preview.go_to_line.call_deferred(line - 1)


## The dot after the path and the changed-on-disk strip, from the preview's
## `preview_info` (`repo_search_preview_info`; empty: no file shown).
func _show_draft_state(preview_info: Dictionary) -> void:
	var dirty: bool = bool(preview_info.get("dirty", false))
	_dot_shown = dirty
	_path.mark = _dot if dirty else null
	_path.tooltip_text = tr("Unsaved edits") if dirty else ""
	var status: Dictionary = session.draft_status() if session != null and dirty else {}
	_disk_bar.visible = dirty and String(status.get("slot", "")) == "search" and bool(status.get("conflict", false))


func _apply_theme() -> void:
	var font_size: int = get_theme_font_size(&"font_size", &"Label")
	var dot: float = FileRowPainter.unsaved_dot_size(font_size)
	_dot = AppTheme.dot(get_theme_color(&"unsaved_color", FileRowPainter.THEME_TYPE))
	_path.mark_size = Vector2(dot * 1.5, dot * 2.0)
	if _dot_shown:
		_path.mark = _dot
	var side: float = float(font_size) + 2.0
	_disk_icon.custom_minimum_size = Vector2(side, side)
	_disk_icon.texture = AppTheme.icon(&"StatusWarning")
	_disk_icon.self_modulate = get_theme_color(&"warning_color", &"DiskChangedBar")
	for i: int in _disk_buttons.size():
		_disk_buttons[i].icon = AppTheme.icon(&"Reload" if i == 0 else &"Save")


# --- Typing in the preview -----------------------------------------------------

## Whether the preview's file has unsaved typing.
func has_unsaved_edits() -> bool:
	return session != null and unsaved != null and unsaved.is_dirty() \
			and String(session.draft_status().get("slot", "")) == "search"


## After the selection moved: when it left the file with unsaved typing,
## asks Save / Discard / Cancel. Save or Discard previews the selected
## match's file; Cancel selects the edited file again, at the caret.
func _check_edits_left() -> void:
	if _asking or not has_unsaved_edits():
		return
	var edited: String = unsaved.path()
	var target: String = _selected_path()
	if target.is_empty() or target == edited:
		return
	_asking = true
	unsaved.leave(func() -> void:
		_asking = false
		_reselect(), func() -> void:
		_asking = false
		if session == null:
			return
		var caret: Vector2i = session.draft_status().get("caret", Vector2i(-1, -1))
		session.repo_search_select(-1)
		session.repo_search_select_match(edited, maxi(caret.x, 0) + 1))


## The path of the selected match or name, as the core has it now.
func _selected_path() -> String:
	if session == null:
		return ""
	var row: int = int(session.repo_search_info().get("selected_row", -1))
	if row < 0:
		return ""
	var rows: Array = session.repo_search_rows(row, 1)
	return String((rows[0] as Dictionary).get("path", "")) if not rows.is_empty() else ""


## Selects the selection again, so the preview shows its file (once the
## unsaved edits it stayed on are saved or dropped).
func _reselect() -> void:
	if session == null:
		return
	var shown: Dictionary = session.repo_search_info()
	if int(shown.get("selected_name", -1)) >= 0:
		session.repo_search_select_name(int(shown["selected_name"]))
	elif int(shown.get("selected", -1)) >= 0:
		session.repo_search_select(int(shown["selected"]))


## Whether the dot after the preview's path shows (for tests).
func unsaved_dot_shown() -> bool:
	return _dot_shown


## The changed-on-disk strip shows, for tests.
func disk_bar_shown() -> bool:
	return _disk_bar.visible


# --- Menus and the selected match -------------------------------------------------

## The selected match: `{path, number}` (`number` 1-based), or empty.
func selected_match() -> Dictionary:
	if session == null or int(_info.get("selected_row", -1)) < 0:
		return {}
	var data: Dictionary = _list.row_data(int(_info["selected_row"]))
	if String(data.get("kind", "")) != "line":
		return {}
	return {"path": String(data["path"]), "number": int(data["number"])}


## The file the menus act on: the cursor's (a header's file too), else the
## selected match's; "" for none.
func target_path() -> String:
	if _list.cursor >= 0 and _list.cursor < _list.row_count():
		return _list.path_at(_list.cursor)
	return String(selected_match().get("path", ""))


## The version searched (a commit's hash, a branch's or tag's full name), or
## "" for the working copy.
func searched_rev() -> String:
	return String(_scope.get("oid", ""))


## Where File history reads from: the version searched.
func history_start() -> String:
	return VersionButton.history_start(session, searched_rev())


## What the version searched is called: a commit's subject, a ref's short name.
func searched_subject() -> String:
	return String(_scope.get("subject", ""))


## The line File history and Files open on (0-based): the line just
## activated in the results, else the selected match's when it is in the target file, else -1.
func target_line() -> int:
	if _activated_number > 0:
		return _activated_number - 1
	var found: Dictionary = selected_match()
	if found.is_empty() or String(found["path"]) != target_path():
		return -1
	return int(found["number"]) - 1


## Whether a result was just activated (Enter, a double-click) and its
## action runs: then `target_line` is its line, wherever the focus is.
func is_activating() -> bool:
	return _activated_number > 0


## Why File history cannot open the target file (a key), or "" when it can.
func file_history_reason() -> String:
	var path: String = target_path()
	if path.is_empty():
		return "Select a match"
	if searched_rev().is_empty() and is_untracked(path):
		return "Not committed yet"
	return ""


## The absolute path of the target file in the working copy, or "".
func target_absolute() -> String:
	var path: String = target_path()
	return session.toplevel().path_join(path) if session != null and not path.is_empty() else ""


## Whether `path` is a new file git does not track.
func is_untracked(path: String) -> bool:
	if session == null:
		return false
	for change: Dictionary in session.status().get("changes", []):
		var changed: String = String(change.get("path", ""))
		if String(change.get("worktree", "")) == "untracked" \
				and (changed == path or (changed.ends_with("/") and path.begins_with(changed))):
			return true
	return false


func _show_menu(row: int, at_position: Vector2) -> void:
	var line: int = _list.line_at(row)
	if line >= 0 and session != null:
		session.repo_search_select(line)
	_popup_menu(Menus.search_match(), _list.get_screen_position() + at_position)


## Copies the results to the clipboard through `copy` (`kind` "lines":
## `path:line: text` each, "paths": each file once) and says how many.
func copy_results(kind: String, copy: Callable) -> void:
	if session == null:
		return
	var out: Dictionary = session.repo_search_text(kind)
	var count: int = int(out.get("count", 0))
	if count == 0:
		return
	copy.call(String(out.get("text", "")))
	var text: String
	if kind == "paths":
		text = tr("Copied 1 file path") if count == 1 else tr("Copied %s file paths") % thousands(count)
	else:
		text = tr("Copied 1 line") if count == 1 else tr("Copied %s lines") % thousands(count)
	if bool(out.get("capped", false)):
		text += "\n" + _capped_text()
	if feedback != null:
		feedback.toasts.show_success(text)


func _popup_menu(entries: Array, at: Vector2) -> void:
	_menu.open(entries, at)


# --- For the shell and tests ----------------------------------------------------

## The split between the results and the preview (its offset is the shared
## left-pane width).
func files_split() -> HSplitContainer:
	return _split


func field() -> FilterField:
	return _field


func replace_field() -> FilterField:
	return _replace_field


## Replace and Replace all in the replace field.
func replace_buttons() -> Array[Button]:
	return _replace_buttons


func results() -> SearchResultsList:
	return _list


## The preview over the view's panel.
func panel_split() -> BottomSplit:
	return _preview_split


func preview() -> SearchPreview:
	return _preview


func info() -> Dictionary:
	return _info.duplicate()


func empty_state() -> EmptyState:
	return _empty


func preview_empty_state() -> EmptyState:
	return _preview_empty


func message_text() -> String:
	return _message.text if _message.visible else ""


## The preview's bar (its file and source), for tests.
func preview_bar() -> Control:
	return _bar


## The version's button at the field's left end.
func version_button() -> VersionButton:
	return _version


## The version's chip after the preview's path.
func version_chip() -> VersionChip:
	return _versioned_path.chip


## The paths' chips under the field.
func filter_chips() -> FilterChips:
	return _filters


## The completion list under the field.
func filter_completion() -> FilterCompletionList:
	return _completion


## The kinds of filter (the +'s menu).
func filter_menu() -> PopupMenu:
	return _kinds_menu


func capped_label() -> Label:
	return _capped


## The results' and preview's context menu.
func menu() -> ActionMenu:
	return _menu


## Runs the search typed now, without waiting for the pause.
## Settings' context lines changed: search again with them.
func context_lines_changed() -> void:
	_debounce.start()


func run_now() -> void:
	_run()
