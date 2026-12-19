class_name SearchView
extends VBoxContainer
## Search in repo (SEARCH.md): the text of every file of the working copy,
## or of one commit's tree, searched with `git grep` as you type (the
## working copy's untracked files included). On the left a field (with Match
## case, Regex, Whole word, Include ignored and a Files filter in its
## options; a commit's chip before it while it searches that commit) over
## the results, grouped by file, with Settings' context lines around the
## matches; on the right the
## selected match's file, as the searched source has it, every match tinted.
## A search of the working copy runs again when the files change, keeping
## the selected match; a commit's never does. Its options (not the Files
## filter) and each repository's last query outlive a restart.
##
## In the working copy, Ctrl+H opens a replace row under the field
## (`open_replace`): every match then shows struck through with what it
## becomes, in the results and the preview. Enter there or on a match
## replaces the selected match and moves to the next, a hovered row's button
## its line or its file's matches, Replace all (Ctrl+Alt+Enter) every listed
## match. A file or all says what it did in a toast with Undo (Edit → Undo
## too); a file typed in Changes asks to save its edits first. The row
## starts closed after a restart.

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
## The options kept across restarts (`Core.search_options`): the chips, not
## the Files filter.
const SAVED_OPTIONS: Array[String] = ["match_case", "regex", "whole_word", "ignored", "names"]
## The options that only apply to the working copy (greyed for a commit).
const WORKING_COPY_OPTIONS: Array[String] = ["ignored"]

var session: RepoSession = null:
	set = set_session
## Shows toasts; set by the worktree view.
var feedback: Feedback = null
## The unsaved edits typed in Changes, asked about before a replace writes
## their file; set by the worktree view.
var unsaved: UnsavedEdits = null

## Whether the view is open (its button shows).
var _open: bool = false
## A search brought back at launch (`restore_state`) until it is read: as
## saved, so it saves the same until then.
var _restoring: bool = false
var _restored: Dictionary = {}
## The commit searched (`{oid, subject}`), or empty for the working copy.
var _scope: Dictionary = {}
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

var _split: HSplitContainer = HSplitContainer.new()
var _left: VBoxContainer = VBoxContainer.new()
var _scope_chip: Button = Button.new()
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
var _path: PathLabel = PathLabel.new()
var _where: Label = Label.new()
var _preview_area: Control = Control.new()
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
			session.repo_search_select(line))
	_list.header_selected.connect(func(file: int, path: String) -> void: _header = {"file": file, "path": path})
	_list.name_selected.connect(func(file: int) -> void:
		_header = {}
		if session != null:
			session.repo_search_select_name(file))
	_list.name_activated.connect(func(_file: int) -> void:
		# A file matching only by name: File history opens on its first line.
		_activated_number = 1
		Actions.run_action(&"file_history.open", _list)
		_activated_number = 0)
	_list.fold_requested.connect(func(path: String, folded: bool) -> void:
		if session != null:
			session.repo_search_fold(PackedStringArray([path]), folded))
	_list.line_activated.connect(func(_line: int, number: int) -> void:
		# File history opens on the line activated, a context line's too.
		_activated_number = number
		Actions.run_action(&"file_history.open", _list)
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
	_preview_area.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_preview_area.clip_contents = true
	_right.add_child(_preview_area)
	_preview.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_preview.source = func(start: int, count: int) -> Array:
		return session.repo_search_preview_lines(start, count) if session != null else []
	_preview.context_menu_requested.connect(func(_row: int, at_position: Vector2) -> void:
		_popup_menu(Menus.search_preview(), _preview.get_screen_position() + at_position))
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
	_scope_chip.theme_type_variation = &"ToggleChip"
	_scope_chip.focus_mode = Control.FOCUS_NONE
	_scope_chip.icon = AppTheme.tintable_icon(&"GitCommit")
	_scope_chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_scope_chip.pressed.connect(func() -> void: set_scope({}))
	_scope_chip.hide()
	row.add_child(_scope_chip)
	_field.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_field.placeholder = tr("Search files")
	row.add_child(_field)
	_field.changed.connect(func() -> void:
		_update_names_chip()
		_debounce.start())
	_field.submitted.connect(func(backwards: bool) -> void: step(not backwards))
	_field.done.connect(func() -> void: _list.grab_focus())
	_options = _field.add_options()
	_options.add_section("Search", &"search.clear_options", &"Search")
	var chips: Array[Dictionary] = []
	chips.assign(OPTION_CHIPS)
	_options.add_chips("", chips)
	_options.add_text("paths", "Files", "e.g. *.rs, src/, !tests/",
			"Globs or folders, separated by commas; ! leaves out")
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
	_update_replace_tooltips()


func _build_bar() -> void:
	_bar.theme_type_variation = &"FileBar"
	_right.add_child(_bar)
	var row: HBoxContainer = HBoxContainer.new()
	row.theme_type_variation = &"HeaderRow"
	_bar.add_child(row)
	_path.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(_path)
	_where.theme_type_variation = &"DimLabel"
	_where.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(_where)


func _notification(what: int) -> void:
	if what == NOTIFICATION_EXIT_TREE or what == NOTIFICATION_WM_CLOSE_REQUEST:
		save_query()
	if what == NOTIFICATION_PREDELETE:
		for node: Node in [_loading, _empty, _preview_loading, _preview_empty]:
			if is_instance_valid(node) and node.get_parent() == null:
				node.free()
	if not is_node_ready():
		return
	if what == NOTIFICATION_TRANSLATION_CHANGED:
		_field.placeholder = tr("Search files")
		_update_replace_tooltips()
		_update_scope()
		_show_results()
		_show_preview()


func set_session(value: RepoSession) -> void:
	if session != null:
		session.repo_search_changed.disconnect(_on_search_changed)
		session.repo_search_preview_changed.disconnect(_show_preview)
		session.job_finished.disconnect(_on_job_finished)
	save_query()
	_query_repo = ""
	_replace_jobs.clear()
	session = value
	_list.session = session
	if session != null:
		session.repo_search_changed.connect(_on_search_changed)
		session.repo_search_preview_changed.connect(_show_preview)
		session.job_finished.connect(_on_job_finished)


# --- Opening and closing --------------------------------------------------------

## Opens the search (the worktree shows its tab), searching `text` when it
## is not empty, else the last search's text. `scope` (`{oid, subject}`)
## searches that commit, an empty one the working copy; null keeps the scope.
func open(text: String = "", scope: Variant = null) -> void:
	_open = true
	if session != null and _query_repo != session.repo_path():
		_query_repo = session.repo_path()
		if text.is_empty() and _field.text().is_empty():
			text = Core.search_query(_query_repo)
	if scope is Dictionary:
		_scope = (scope as Dictionary).duplicate()
		_update_scope()
	if not text.is_empty():
		_field.text_box().text = text
	_run()


func is_open() -> bool:
	return _open


## Ends the search and closes the view.
func close() -> void:
	save_query()
	close_replace()
	_end()
	closed.emit()


## Ends the search and shows the empty state; the view stays open.
func reset() -> void:
	_scope = {}
	_update_scope()
	_field.text_box().text = ""
	_end()


func _end() -> void:
	_open = false
	_restoring = false
	_debounce.stop()
	if session != null:
		session.close_repo_search()
	_info = {}
	_preview_key = ""
	_list.reload(0)
	_show_results()
	_show_preview()


## What a restart brings back (text values): the text, the commit searched
## and the match selected; empty without a search.
func saved_state() -> Dictionary:
	if not _open or _field.text().is_empty():
		return {}
	if _restoring:
		return _restored.duplicate()
	var found: Dictionary = selected_match()
	return {"text": _field.text(), "rev": searched_rev(), "subject": searched_subject(),
		"path": String(found.get("path", "")), "line": str(int(found.get("number", 0)))}


## Searches what `state` describes (`saved_state`), with today's options,
## and selects its match once listed (else the first one). A commit that is
## gone leaves the empty state.
func restore_state(state: Dictionary) -> void:
	var text: String = String(state.get("text", ""))
	if session == null or text.is_empty():
		return
	_restored = state.duplicate()
	_restoring = true
	var rev: String = String(state.get("rev", ""))
	open(text, {"oid": rev, "subject": String(state.get("subject", ""))} if not rev.is_empty() else {})
	var path: String = String(state.get("path", ""))
	var line: int = String(state.get("line", "0")).to_int()
	if not path.is_empty() and line > 0:
		session.repo_search_select_match(path, line)


## Focuses the field, its text selected.
func focus_field() -> void:
	_field.focus_text()


## The list when there are results, else the field.
func focus_files() -> void:
	if _list.row_count() > 0:
		_list.grab_focus()
	else:
		_field.focus_text()


## Searches the commit `scope` names (`{oid, subject}`), or the working copy
## when it is empty.
func set_scope(scope: Dictionary) -> void:
	_scope = scope.duplicate()
	_update_scope()
	_run()


func _update_scope() -> void:
	var oid: String = String(_scope.get("oid", ""))
	_scope_chip.visible = not oid.is_empty()
	_scope_chip.text = ShortHash.of(oid)
	_scope_chip.tooltip_text = "%s\n%s" % [String(_scope.get("subject", "")), tr("Search the working copy instead")] \
			if not oid.is_empty() else ""
	for id: String in WORKING_COPY_OPTIONS:
		(_options.control(id) as ToggleChip).disabled = not oid.is_empty()
	_apply_replace()


## File names is greyed while Regex is on: a pattern never matches names.
func _update_names_chip() -> void:
	if _options != null:
		_options.set_disabled("names", "Not with Regex" if bool(_options.value("regex")) else "")


## Whether an option differs from its default (Clear options has work).
func has_options() -> bool:
	return _options != null and _options.count() > 0


## The search the field and options ask for: `[text, options]`.
func query() -> Array:
	var options: Dictionary = {"rev": String(_scope.get("oid", "")), "paths": String(_options.value("paths"))}
	for chip: Dictionary in OPTION_CHIPS:
		var id: String = String(chip["id"])
		options[id] = bool(_options.value(id))
	options["context"] = int(Core.settings().get("search_context", 0))
	if not String(options["rev"]).is_empty():
		for id: String in WORKING_COPY_OPTIONS:
			options[id] = false
	return [_field.text(), options]


## Saves the field's text as the repository's last query ("" forgets it),
## once the view opened on it.
func save_query() -> void:
	if _query_repo.is_empty() or not is_node_ready():
		return
	var error: String = Core.set_search_query(_query_repo, _field.text())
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
	if session == null or not (_open or is_visible_in_tree() and not _field.text().is_empty()):
		return
	_open = true
	var asked: Array = query()
	_header = {}
	session.search_repo(String(asked[0]), asked[1] as Dictionary)
	# A search closed and opened again starts without the replacement.
	if _replacing:
		session.repo_search_set_replace(_replace_field.text(), searched_rev().is_empty())
	_on_search_changed()


# --- Results --------------------------------------------------------------------

func _on_search_changed() -> void:
	if session == null:
		return
	var previous_line: int = int(_info.get("selected", -1))
	var previous_name: int = int(_info.get("selected_name", -1))
	_info = session.repo_search_info()
	if _restoring:
		match String(_info.get("state", "")):
			"error":
				# Restored at launch, but the commit searched is gone.
				reset()
				return
			"done":
				_restoring = false
	_list.reload(int(_info.get("rows", 0)))
	var header_row: int = session.repo_search_row_of_file(int(_header["file"])) if not _header.is_empty() else -1
	if header_row >= 0 and _list.path_at(header_row) == String(_header["path"]):
		_list.put_cursor(header_row)
	else:
		_header = {}
		_list.put_cursor(int(_info.get("selected_row", -1)))
	_show_results()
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


## Whether the search has matches to step through: lines, or files
## matching by name.
func has_matches() -> bool:
	return int(_info.get("lines", 0)) > 0 or int(_info.get("names", 0)) > 0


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
	elif state == "idle" or _field.text().is_empty():
		_empty.show_compact(&"Search", "Search the files")
		_empty.show()
	elif state == "done" and rows == 0:
		if not has_options():
			_empty.show_compact(&"Search", "No matches")
		else:
			_empty.show_compact(&"Search", "No matches", "Clear options",
					func() -> void: Actions.run_action(&"search.clear_options"), &"Clear")
		_empty.show()
	if state in ["idle", "error"] or _field.text().is_empty():
		_field.set_count("")
	elif capped:
		_field.set_count("%s+" % thousands(matches), true)
	else:
		_field.set_count(thousands(matches) if state == "done" or matches > 0 else "")
	_capped.text = tr("Stopped at %s matches. Narrow the search.") % thousands(matches)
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


## Whether the search can replace: open, of the working copy.
func can_replace() -> bool:
	return session != null and _open and searched_rev().is_empty()


## Why Replace is greyed (a key), or "" when it is not.
func replace_reason() -> String:
	return "Searched a commit" if not searched_rev().is_empty() else ""


## Whether there are matching lines to replace (not only names).
func has_lines() -> bool:
	return int(_info.get("lines", 0)) > 0


## What the replacement is (the replace field's text).
func replacement() -> String:
	return _replace_field.text()


## Shows the replacement in the results and the preview while the row is
## open on a working copy's search, and stops otherwise.
func _apply_replace() -> void:
	var on: bool = _replacing and searched_rev().is_empty()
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
	var note: String = "  ·  ".join(notes)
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
	if not has_preview:
		_preview_key = ""
		_preview.hide()
		_preview_loading.hide_loading()
		_preview_empty.show_compact(&"TextFile", "No match selected")
		_preview_empty.show()
		return
	var path: String = String(shown.get("path", ""))
	var rev: String = String(shown.get("rev", ""))
	_path.path = path
	_where.text = ShortHash.of(rev) if not rev.is_empty() else tr("Working copy")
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


## Brings the selected match's line into view: always when `force` (another
## file), else when the selected line changed or is off screen.
func _scroll_preview(force: bool) -> void:
	if session == null or not _preview.visible or _preview_key.is_empty():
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


## The commit searched, or "" for the working copy.
func searched_rev() -> String:
	return String(_scope.get("oid", ""))


func searched_subject() -> String:
	return String(_scope.get("subject", ""))


## The line Blame opens on (0-based): the line just activated in the
## results, else the selected match's when it is in the target file, else -1.
func target_line() -> int:
	if _activated_number > 0:
		return _activated_number - 1
	var found: Dictionary = selected_match()
	if found.is_empty() or String(found["path"]) != target_path():
		return -1
	return int(found["number"]) - 1


## Why File history cannot open the target file (a key), or "" when it can.
func file_history_reason() -> String:
	var path: String = target_path()
	if path.is_empty():
		return "Select a match"
	if searched_rev().is_empty() and _is_untracked(path):
		return "Not committed yet"
	return ""


## The absolute path of the target file in the working copy, or "".
func target_absolute() -> String:
	var path: String = target_path()
	return session.toplevel().path_join(path) if session != null and not path.is_empty() else ""


func _is_untracked(path: String) -> bool:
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
		text += "\n" + tr("Stopped at %s matches. Narrow the search.") % thousands(int(_info.get("matches", 0)))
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


func scope_chip() -> Button:
	return _scope_chip


func capped_label() -> Label:
	return _capped


## The results' and preview's context menu.
func menu() -> ActionMenu:
	return _menu


## What the preview's bar says after the path (the commit, or Working copy).
func where_text() -> String:
	return _where.text


## Runs the search typed now, without waiting for the pause.
## Settings' context lines changed: search again with them.
func context_lines_changed() -> void:
	_debounce.start()


func run_now() -> void:
	_run()
