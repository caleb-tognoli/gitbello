class_name HistoryView
extends HSplitContainer
## History of one worktree: the commit list (with a status line) on the left,
## the selected commit's details and diff on the right. Right moves from the
## list into the details' files, and from there into the diff; Left goes back.
## HEAD is selected initially; reloads follow it or preserve a historical selection.
## Above the list, a search finds commits by message, author or hash among
## those that touched the field's paths (`RepoSession.search_history`). The
## options' Show row (All | Matches, `history.show_all` / `show_matches`,
## saved app-wide) lists only the matches, linked over the rest by dotted
## lines, with the options button's badge on while searching; All highlights
## them in place: the graph stays whole, other rows are dimmed. The field counts the
## matches ("3/41"). When a search finishes, the first match from the
## selected commit down is selected; Enter and Shift+Enter (or F3, Shift+F3
## and the field's arrows, shown while highlighting) step through them.
## Filters are chips in a row under the field (`FilterChips`): qualifiers
## (`author:`, `since:`, `until:`, `on:`, `merges:`) and paths. The list under
## the field (`FilterCompletionList`) completes the word typed: keys, their
## values, tracked paths; Tab or a click picks a row, Enter (or a paste)
## turns typed `key:value` words into chips, Tab without the list turns the
## text into a path. Backspace in the empty field removes the last chip,
## Escape clears the text, then the chips. The row's + and the options' Add
## filter (`history.add_filter`) open the kinds menu. The field's options
## (`OptionsPopover`) pick Show, the branches (Current | All), the rows
## (Compact | Detailed) and the graph.

signal repo_loaded(row_count: int, error: String)

## Every History view, for `set_compact` across tabs.
const GROUP: StringName = &"history_views"
## How long a commit to reveal may take to show up in a list that is not
## loading before the newest commit is selected instead.
const REVEAL_WAIT: float = 1.0
## The rows choice of History's and File history's options.
const ROWS_CHOICES: Array[Dictionary] = [
	{"id": "compact", "icon": "RowsOneLine", "label": "Compact", "tooltip": "Compact rows", "action": "history.compact_rows"},
	{"id": "detailed", "icon": "RowsTwoLine", "label": "Detailed", "tooltip": "Detailed rows", "action": "history.detailed_rows"},
]
## The Show choice of History's options: a search highlights the matches in
## every commit, or lists only them.
const SHOW_CHOICES: Array[Dictionary] = [
	{"id": "all", "icon": "GitGraph", "label": "All", "tooltip": "Show all commits", "action": "history.show_all"},
	{"id": "matches", "icon": "Filter", "label": "Matches", "tooltip": "Show only matches", "action": "history.show_matches"},
]
## Right-click or the menu key on a commit; `at_position` is in screen coordinates.
signal commit_menu_requested(at_position: Vector2)
## Right-click on a ref label: `{name, short, kind, is_head}`, screen
## position, and the popup the menu opens over (or null).
signal label_menu_requested(label: Dictionary, at_position: Vector2, over: Window)
signal notice(title: String, message: String)

var _graph_loading: bool = true
var _parent_action_oid: String = ""
var _parent_action_source: String = ""
var _parent_action_session: RepoSession = null
var _pending_parent_oid: String = ""
var _pending_parent_source: String = ""
var _pending_parent_session: RepoSession = null


## Runs what Back returns from (the worktree view's).
var steps: Steps = Steps.new()
var session: RepoSession = null:
	set = set_session

## The error of the last load, shown over an empty list.
var _load_error: String = ""
## A new query's first match is still to be selected.
var _jump_pending: bool = false
## The field's previous and next match buttons.
var _match_buttons: Array[Button] = []
var _selected_oid: String = ""
var _restore_oid: String = ""
var _head_pending: bool = false
var _follow_head: bool = false

## The search field's options: branches, rows and graph.
var _options: OptionsPopover = null
## The filters searched, under the field (made in `_ready`, so a view never
## in the tree leaks nothing).
var _filters: FilterChips = null
## What completes the word typed (made in `_ready`).
var _completion: FilterCompletionList = null
## The kinds of filter, from the + and `history.add_filter`.
var _kinds_menu: PopupMenu = null
## The field's text when it last changed, to tell a paste.
var _last_text: String = ""
## The completion list found nothing for the text: asks again when the
## tracked paths arrive (they are listed when the field takes the focus).
var _completion_waiting: bool = false
## The text before what the completion list completes: the words before the
## last, or "" when it completes the whole text (a path with spaces).
var _completed_after: String = ""
## The field waits for a path (History of…): its placeholder says so until
## it loses the focus or a path is added.
var _path_entry: bool = false
var _refs_popover: RefsPopover = null
## Over the commit list while the history loads or reloads.
var _loading: LoadingIndicator = LoadingIndicator.new()
## Over an empty list when the load failed: its error.
var _empty_label: Label = null
## Over the list of a repository without commits: "No commits yet".
var _empty: EmptyState = null
## What `_empty` was last filled with (`_show_empty`).
var _empty_shown: Array = []
## Asks Reword / Discard / Cancel before an inline reword's edits would be
## left (`leave_reword`); `_reselecting` while the list goes back to the
## edited commit.
var _leave: FormDialog = null
var _leave_proceed: Callable = Callable()
var _leave_cancelled: Callable = Callable()
var _reselecting: bool = false
@onready var _commit_list: CommitList = %CommitList
@onready var _search: FilterField = %SearchField
@onready var _details: CommitDetails = %Details
@onready var _left: VBoxContainer = %Left


func _ready() -> void:
	_details.date_format = _commit_list.date_text
	_empty = EmptyState.create_compact()
	_commit_list.add_child(_empty)
	_commit_list.add_child(_loading)
	_empty_label = Label.new()
	_empty_label.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_empty_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_empty_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_empty_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_empty_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_empty_label.theme_type_variation = &"ErrorLabel"
	_empty_label.hide()
	_commit_list.add_child(_empty_label)
	_commit_list.selection_changed.connect(_on_commit_selected)
	_commit_list.drag = HistoryDrag.new(_commit_list)
	_commit_list.add_child(_commit_list.drag)
	_build_leave()
	_commit_list.gui_input.connect(_on_list_key)
	_commit_list.context_menu_requested.connect(func(row: int, at: Vector2) -> void:
		var label: Dictionary = _commit_list.label_at(row, at)
		if label.is_empty() and _commit_list.others_at(row, at):
			# One branch has the commit (several open the popover).
			label = RefChip.ref_target(_commit_list.other_refs(row)[0])
		if label.is_empty():
			commit_menu_requested.emit(_commit_list.get_screen_position() + at)
		else:
			label_menu_requested.emit(label, _commit_list.get_screen_position() + at, null))
	# Made here, not with the view, so a view freed outside the tree frees it too.
	_refs_popover = RefsPopover.new()
	add_child(_refs_popover)
	_commit_list.refs_requested.connect(func(_row: int, at: Vector2, labels: Array) -> void:
		_refs_popover.open_at(labels, _commit_list.get_screen_transform() * at, _commit_list.search_query()))
	_refs_popover.menu_requested.connect(label_menu_requested.emit)
	_details.file_list().gui_input.connect(_on_files_key)
	_details.parent_requested.connect(_on_parent_requested)
	_details.label_menu_requested.connect(label_menu_requested.emit)
	for entry: Array in [[&"ChevronUp", false], [&"ChevronDown", true]]:
		var button: Button = _search.add_button(entry[0], _match_tip(entry[1]))
		button.theme_type_variation = &"FilterFieldStep"
		button.pressed.connect(step_match.bind(entry[1]))
		button.hide()
		_match_buttons.append(button)
	_filters = FilterChips.new()
	_search.get_parent().add_child(_filters)
	_filters.filters_changed.connect(func(_now: PackedStringArray) -> void: _on_search_text())
	_filters.edit_requested.connect(_edit_filter)
	_filters.add_requested.connect(open_filter_menu)
	_filters.ref_kind = _ref_kind
	_completion = FilterCompletionList.new()
	add_child(_completion)
	_completion.picked.connect(_pick)
	_kinds_menu = PopupMenu.new()
	add_child(_kinds_menu)
	_kinds_menu.id_pressed.connect(func(id: int) -> void: start_filter(KINDS[id]["key"]))
	_search.key_handler = _on_search_key
	_search.text_box().focus_entered.connect(func() -> void:
		if session != null:
			session.load_history_paths())
	_search.text_box().focus_exited.connect(func() -> void:
		# A click on a row lands before the focus leaves.
		_on_search_left.call_deferred())
	_search.changed.connect(_on_field_changed)
	_search.submitted.connect(func(backwards: bool) -> void: step_match(not backwards))
	_search.done.connect(func() -> void: _commit_list.grab_focus())
	_options = _search.add_options()
	_options.add_section("Filter", &"", &"Filter")
	_options.add_segmented("show", "Show", SHOW_CHOICES, "all")
	_options.add_segmented("scope", "Branches", [
		{"id": "current", "icon": "GitBranch", "label": "Current", "tooltip": "Current branch only",
			"action": "history.current_branch"},
		{"id": "all", "icon": "GitBranches", "label": "All", "tooltip": "Every branch",
			"action": "history.all_branches"},
	], "current")
	_options.add_section("View", &"", &"RowsTwoLine")
	_options.add_segmented("rows", "Rows", ROWS_CHOICES, "detailed")
	_options.add_chips("", [{"id": "graph", "icon": "GitGraph", "label": "Show graph", "tooltip": "Branch lines beside the commits",
		"action": "history.toggle_graph", "value": true, "default": true, "counted": false}])
	_options.about_to_popup.connect(_update_scope)
	_search.option_changed.connect(_on_option)
	add_to_group(GROUP)
	set_compact(Core.history_compact())
	set_show_graph(Core.history_graph())
	set_only_matches(Core.history_only_matches())
	_apply_theme()


## Lists only the matches (the setting is saved by the action), or
## highlights them among the rest.
func set_only_matches(value: bool) -> void:
	_options.set_value("show", "matches" if value else "all")
	_update_match_buttons()
	_update_header()
	_update_loading()


## The paths searched (from the top of the worktree; folders end in `/`).
func paths() -> PackedStringArray:
	return _filters.paths() if _filters != null else PackedStringArray()


## The filters searched as tokens (`author:Max`, `path:src/`).
func filters() -> PackedStringArray:
	return _filters.filters() if _filters != null else PackedStringArray()


## Searches `paths` with the field's text and the other filters, as chips.
func set_paths(value: PackedStringArray) -> void:
	var tokens: PackedStringArray = PackedStringArray()
	for token: String in _filters.filters():
		if not token.begins_with("path:"):
			tokens.append(token)
	for path: String in value:
		tokens.append("path:" + path)
	_filters.set_filters(tokens)
	_on_search_text()


## Adds `path` to the paths searched and clears the text.
func add_path(path: String) -> void:
	_completion.hide()
	var value: String = path.strip_edges().replace("\\", "/")
	if value.is_empty():
		return
	_filters.add("path:" + value)
	_set_path_entry(false)
	_search.text_box().text = ""
	_on_search_text()


## Adds the filter `token` (`author:max`; as `Core.history_filter` writes
## it back) to the chips; false when it is no filter.
func add_filter(token: String) -> bool:
	var filter: Dictionary = Core.history_filter(token)
	if filter.is_empty():
		return false
	_filters.add(String(filter["token"]))
	_set_path_entry(false)
	_on_search_text()
	return true


## Searches the filters `tokens` alone, with no text.
func set_filters(tokens: PackedStringArray) -> void:
	_filters.set_filters(tokens)
	_search.text_box().text = ""
	_on_search_text()


## History of a file or folder: searches the commits that touched `path`,
## with no text or other filter (listed alone or highlighted, as Show says).
func show_folder(path: String) -> void:
	_filters.set_filters(PackedStringArray(["path:" + path]))
	_search.text_box().text = ""
	_on_search_text()
	_commit_list.grab_focus()


## The kinds of filter, in the kinds menu's order.
const KINDS: Array[Dictionary] = [
	{"key": "author", "label": "Author"},
	{"key": "since", "label": "Since"},
	{"key": "until", "label": "Until"},
	{"key": "on", "label": "Branch or tag"},
	{"key": "merges", "label": "Merges (filter)"},
	{"key": "path", "label": "File or folder"},
	{"key": "-path", "label": "Leave out file or folder"},
]


## Opens the kinds of filter at `at_position` (on the screen), or under
## the field's end.
func open_filter_menu(at_position: Vector2 = Vector2.INF) -> void:
	_kinds_menu.clear()
	for i: int in KINDS.size():
		var kind: Dictionary = KINDS[i]
		_kinds_menu.add_icon_item(AppTheme.icon(FilterChips.icon_for(String(kind["key"]), "")),
				tr(String(kind["label"])), i)
	var at: Vector2 = at_position
	if at == Vector2.INF:
		at = _search.get_screen_transform() * Vector2(0.0, _search.size.y)
	_kinds_menu.reset_size()
	_kinds_menu.popup(Rect2i(Vector2i(at), Vector2i.ZERO))


## The kinds menu, for tests.
func filter_menu() -> PopupMenu:
	return _kinds_menu


## Starts typing a filter of `key` in the field (`author:`) after its text
## (`replace_word`: in place of the word being typed, a key picked from the
## completions) and lists its values.
func start_filter(key: String, replace_word: bool = false) -> void:
	var text: String = _text_before_word() if replace_word else _search.text()
	if not text.is_empty() and not text.ends_with(" "):
		text += " "
	_set_field(text + key + ":")
	_search.focus_text()
	_search.text_box().deselect()
	_search.text_box().caret_column = _search.text().length()
	_on_search_text()


## Focuses the empty field for a file or folder (History of…).
func focus_path_entry() -> void:
	_search.text_box().text = ""
	_on_search_text()
	_search.focus_text()
	_set_path_entry(true)


## Whether the field waits for a path (History of…).
func path_entry() -> bool:
	return _path_entry


## The field lost the focus, and a click that took it has landed.
func _on_search_left() -> void:
	_completion.hide()
	if not _search.text_box().has_focus():
		_set_path_entry(false)
	_update_header()


func _set_path_entry(on: bool) -> void:
	if _path_entry == on:
		return
	_path_entry = on
	_search.placeholder = "File or folder…" if on else "Search commits"


## The completion list under the field, for tests.
func filter_completion() -> FilterCompletionList:
	return _completion


## The filters' chips, for tests.
func filter_chips() -> FilterChips:
	return _filters


## Keys in the search text before the field's own: the completion list's,
## Tab (the typed filters; History of…'s path), Enter on typed filters,
## Backspace in an empty field (the last chip) and Escape in an empty field
## (the chips).
func _on_search_key(key: InputEventKey) -> bool:
	if _completion.handle_key(key):
		_update_header()  # Escape may have closed the list.
		return true
	var empty: bool = _search.text().is_empty()
	match key.keycode:
		KEY_TAB:
			if empty or key.shift_pressed:
				return false
			if _convert_typed():
				return true
			if _path_entry:
				add_path(_search.text())
				return true
			return false
		KEY_ENTER, KEY_KP_ENTER:
			return not key.shift_pressed and _convert_typed()
		KEY_BACKSPACE:
			return empty and _filters.remove_last()
		KEY_ESCAPE:
			if empty and not _filters.filters().is_empty():
				set_filters(PackedStringArray())
				return true
	return false


## Turns the known `key:value` words of the text into chips, keeping the
## rest as text; false when there are none.
func _convert_typed() -> bool:
	var split: Dictionary = Core.history_split_text(_search.text())
	var tokens: PackedStringArray = split["filters"]
	if tokens.is_empty():
		return false
	for token: String in tokens:
		_filters.add(token)
	_completion.hide()
	_set_path_entry(false)
	_set_field(String(split["text"]))
	_on_search_text()
	return true


## Sets the field's text, as no paste.
func _set_field(text: String) -> void:
	_last_text = text
	_search.set_text(text)


## The field changed: a paste with filters turns them into chips.
func _on_field_changed() -> void:
	var text: String = _search.text()
	var pasted: bool = text.length() - _last_text.length() > 1 and text.contains(":")
	_last_text = text
	if pasted and _convert_typed():
		return
	_on_search_text()


## A completion was picked: a key waits for its value in the field, a
## value or path becomes a chip in place of the word typed.
func _pick(entry: Dictionary) -> void:
	if entry.is_empty():
		return
	if String(entry["value"]).is_empty():
		start_filter(String(entry["key"]), true)
		return
	_completion.hide()
	_set_field(_completed_after.strip_edges())
	_filters.add(String(entry["token"]))
	_set_path_entry(false)
	_on_search_text()


## What ref `ref_name` is for an `on:` chip's icon: `tag`, `remote` or "" (a
## branch, or not a ref).
func _ref_kind(ref_name: String) -> String:
	if session == null:
		return ""
	for tag: Dictionary in session.tags():
		if String(tag["name"]) == ref_name:
			return "tag"
	for branch: Dictionary in session.branch_refs():
		if String(branch["short_name"]) == ref_name and String(branch["kind"]) == "remote":
			return "remote"
	return ""


## A chip's body was clicked: its token goes back into the field.
func _edit_filter(token: String) -> void:
	var text: String = _search.text().strip_edges()
	_set_field((text + " " if not text.is_empty() else "") + token)
	_search.focus_text()
	_search.text_box().deselect()
	_search.text_box().caret_column = _search.text().length()
	_on_search_text()


## The word being typed: the text after its last space.
func _typed_word() -> String:
	var text: String = _search.text()
	return text.substr(text.rfind(" ") + 1)


## The text before the word being typed.
func _text_before_word() -> String:
	var text: String = _search.text()
	return text.left(text.rfind(" ") + 1)


## Whether `word` is a filter being typed (`author:`, `since:2`).
static func _is_filter_word(word: String) -> bool:
	var colon: int = word.find(":")
	if colon <= 0:
		return false
	var key: String = word.left(colon).to_lower()
	for kind: Dictionary in KINDS:
		if String(kind["key"]) == key:
			return true
	return false


## The free text searched: the field's, less a filter being typed.
func _searched_text() -> String:
	var text: String = _search.text()
	if _is_filter_word(_typed_word()):
		text = _text_before_word()
	return text.strip_edges()


## Offers what completes the word typed: keys, values and tracked paths.
## A path is offered once it starts with the word, or its folder or name
## does when the word has a `/`. A text with spaces that is no filter
## completes as one path.
func _update_completion() -> void:
	var typed: String = _typed_word().strip_edges()
	_completion_waiting = false
	_completed_after = _text_before_word()
	if session == null or typed.is_empty() or not _search.text_box().has_focus():
		_completion.hide()
		return
	var found: Array[Dictionary] = session.history_filter_completions(typed, 8)
	var whole: String = _search.text().strip_edges()
	if found.is_empty() and whole != typed and not _is_filter_word(typed):
		found = session.history_filter_completions(whole, 8)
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
	_completion.show_for(_search, keep, typed, _is_filter_word(typed) or _path_entry)
	_update_header()


## Two-line rows (with the author line) or compact one-line rows.
func set_compact(value: bool) -> void:
	_commit_list.compact = value
	_update_compact_item()


## Draws the commit graph beside the rows or leaves it out.
func set_show_graph(value: bool) -> void:
	_commit_list.show_graph = value
	_update_compact_item()


## Shows the rows and graph settings in the options.
func _update_compact_item() -> void:
	if _options == null:
		return
	_options.set_value("rows", "compact" if _commit_list.compact else "detailed")
	_options.set_value("graph", _commit_list.show_graph)


## The user changed an option: each runs its action, which saves it and
## updates every view.
func _on_option(id: String, value: Variant) -> void:
	var source: Button = _search.options_button()
	match id:
		"show":
			Actions.run_action(&"history.show_matches" if value == "matches" else &"history.show_all", source)
		"scope":
			Actions.run_action(&"history.all_branches" if value == "all" else &"history.current_branch", source)
		"rows":
			Actions.run_action(&"history.compact_rows" if value == "compact" else &"history.detailed_rows", source)
		"graph":
			if bool(value) != _commit_list.show_graph:
				Actions.run_action(&"history.toggle_graph", source)
	_update_scope()


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _loading.get_parent() == null:
		_loading.free()  # Never added: freed without ever being ready.
	if what == NOTIFICATION_EXIT_TREE or what == NOTIFICATION_WM_CLOSE_REQUEST:
		save_search()
	if not is_node_ready():
		return
	if what == NOTIFICATION_THEME_CHANGED:
		_apply_theme()
	elif what == NOTIFICATION_VISIBILITY_CHANGED:
		if not is_visible_in_tree():
			_cancel_parent_navigation()
		# A hidden history does not reload; shown again, it catches up.
		if session != null:
			session.set_history_visible(is_visible_in_tree())
	elif what == NOTIFICATION_TRANSLATION_CHANGED:
		_update_header()
		_update_empty()
		for i: int in _match_buttons.size():
			_match_buttons[i].tooltip_text = _match_tip(i == 1)


## The tooltip of the previous (`next` false) or next match button.
func _match_tip(next: bool) -> String:
	return TooltipCard.text_for(tr("Next match"), "Enter") if next \
			else TooltipCard.text_for(tr("Previous match"), "Shift+Enter")


func set_session(value: RepoSession) -> void:
	if session == value:
		return
	_cancel_parent_navigation()
	_graph_loading = true
	_selected_oid = ""
	_restore_oid = ""
	_head_pending = false
	_follow_head = false
	save_search()
	if session != null:
		session.set_history_visible(false)
		session.graph_reloading_changed.disconnect(_update_loading)
		session.graph_changed.disconnect(_on_graph_changed)
		session.graph_loaded.disconnect(_on_graph_loaded)
		session.graph_reset.disconnect(_on_graph_reset)
		session.search_changed.disconnect(_on_search_changed)
		session.head_changed.disconnect(_on_history_state)
		session.status_changed.disconnect(_on_history_state)
		session.refs_changed.disconnect(_on_history_state)
	session = value
	if session != null:
		session.set_history_visible(is_visible_in_tree())
		session.graph_reloading_changed.connect(_update_loading)
		session.graph_changed.connect(_on_graph_changed)
		session.graph_loaded.connect(_on_graph_loaded)
		session.graph_reset.connect(_on_graph_reset)
		session.search_changed.connect(_on_search_changed)
		session.head_changed.connect(_on_history_state)
		session.status_changed.connect(_on_history_state)
		session.refs_changed.connect(_on_history_state)
		var saved: Dictionary = Core.repo_ui_state(session.repo_path())
		session.set_history_all_branches(int(saved.get("history_all_branches", 0)) == 1)
		if is_node_ready():
			_restore_search()
			_search_now()
	_commit_list.session = session
	_details.session = session
	_load_error = ""
	_update_header()
	_update_loading()


## Saves the search's text and chips as the repository's last History
## search (none forgets it).
func save_search() -> void:
	if session == null or _filters == null or not is_instance_valid(session):
		return
	var error: String = Core.set_history_state(session.repo_path(), _searched_text(), _filters.filters())
	if not error.is_empty():
		push_warning("Could not save History's search: %s" % error)


## An empty field and no chips take the repository's last History search.
func _restore_search() -> void:
	if not _search.text().is_empty() or not _filters.filters().is_empty():
		return
	var saved: Dictionary = Core.history_state(session.repo_path())
	_filters.set_filters(saved["filters"] as PackedStringArray)
	_set_field(String(saved["text"]))
	_commit_list.set_search(_searched_text(), _searching())
	_details.header().highlight = _searched_text()
	_update_match_buttons()


func set_all_branches(all: bool) -> void:
	if session == null:
		return
	Core.set_repo_ui_state(session.repo_path(), "history_all_branches", 1 if all else 0)
	session.set_history_all_branches(all)
	_update_scope()


func can_go_to_current_commit() -> bool:
	return session != null and not String(session.status().get("oid", "")).is_empty()


func go_to_current_commit() -> void:
	if not can_go_to_current_commit():
		return
	_cancel_parent_navigation()
	steps.run(func() -> void:
		_restore_oid = ""
		_head_pending = true
		_jump_pending = false
		_select_newest_if_none()
		_commit_list.grab_focus())


## Selects and reveals commit `oid`. A commit the list does not have yet is
## selected once it arrives (a reload behind the rows, a load still running);
## unless the current branch has it (`in_head`), a history of the current
## branch then lists all branches, where the commit may be. `file` (a path in
## the commit) is the file its details select, instead of the first.
func reveal_commit(oid: String, in_head: bool, file: String = "") -> void:
	if session != null and not oid.is_empty():
		steps.run(_reveal.bind(oid, in_head, file))


func _reveal(oid: String, in_head: bool, file: String) -> void:
	_details.prefer_file(oid, file)
	_cancel_parent_navigation()
	_commit_list.grab_focus()
	var row: int = session.graph_find_commit(oid)
	if row >= 0:
		_select(row)
		return
	_commit_list.select_only(-1)
	# What a reset keeps selected, and what is selected once it is listed.
	_selected_oid = oid
	_restore_oid = oid
	_head_pending = false
	_follow_head = false
	if not in_head and not bool(session.history_info().get("all_branches", false)):
		# The reload this starts is announced after the history's state
		# changes: until it is, the commit is still on its way (not HEAD).
		_graph_loading = true
		set_all_branches(true)
		return
	# Nothing may be on its way: fall back to the newest commit then.
	get_tree().create_timer(REVEAL_WAIT).timeout.connect(func() -> void:
		if _restore_oid == oid and _commit_list.cursor < 0 and not _graph_loading \
				and session != null and not session.graph_reloading():
			_select_newest_if_none())


# --- Back and forward (`ViewPlaces`) --------------------------------------------

## What tells the commit, file and search on screen from others.
func place_key() -> String:
	return "|".join([_selected_oid, _place_file(), _searched_text(), " ".join(_filters.filters()),
		str(_lists_all_branches())])


## What `show_place` shows again.
func place() -> Dictionary:
	return {"oid": _selected_oid, "file": _place_file(), "text": _searched_text(), "filters": _filters.filters(),
		"all": _lists_all_branches()}


## Shows `state` (`place()`): its search and branches, then its commit and file.
func show_place(state: Dictionary) -> void:
	if session == null:
		return
	var tokens: PackedStringArray = state["filters"]
	if String(state["text"]) != _searched_text() or tokens != _filters.filters():
		_filters.set_filters(tokens)
		_set_field(String(state["text"]))
		_on_search_text()
		# The commit is the place's, not the search's first match.
		_jump_pending = false
	if bool(state["all"]) != _lists_all_branches():
		_graph_loading = true
		set_all_branches(bool(state["all"]))
	reveal_commit(String(state["oid"]), true, String(state["file"]))


## Whether the history that `state` was seen in no longer has its commit (an
## amend, a rebase); false while that can't be told from what is listed.
func lacks_place(state: Dictionary) -> bool:
	var oid: String = String(state["oid"])
	if session == null or oid.is_empty() or _graph_loading or session.graph_reloading() \
			or (Core.history_only_matches() and _searching()) or bool(state["all"]) != _lists_all_branches():
		return false
	return session.graph_find_commit(oid) < 0


func _lists_all_branches() -> bool:
	return session != null and bool(session.history_info().get("all_branches", false))


## The file selected in the commit on screen, or "" while it loads.
func _place_file() -> String:
	if _selected_oid.is_empty() or _details.commit_oid() != _selected_oid:
		return ""
	return _details.files().path_at(_details.files().cursor)


## The search field's options popover.
func options_popover() -> OptionsPopover:
	return _options


## The button that opens the options.
func scope_button() -> Button:
	return _search.options_button()


func _on_history_state() -> void:
	_commit_list.reload_matches()
	_update_scope()
	_select_newest_if_none()


func _update_scope() -> void:
	var info: Dictionary = session.history_info() if session != null else {}
	var branch: String = session.current_branch() if session != null else ""
	var head: String = String(session.status().get("oid", "")) if session != null else ""
	var current: String = tr("Current branch: %s") % branch
	if branch.is_empty():
		current = tr("Detached at %s") % ShortHash.of(head) if not head.is_empty() else tr("Current branch")
	var all: bool = bool(info.get("all_branches", false))
	if _options == null:
		return
	_options.set_value("scope", "all" if all else "current")
	var button: Button = _search.options_button()
	button.disabled = session == null or not session.is_ready()
	button.tooltip_text = (tr("All branches") if all else current) + "\n" + tr("Options")
	_update_compact_item()


## The popover of a row's refs (its "+N" chip).
func refs_popover() -> RefsPopover:
	return _refs_popover


func commit_list() -> CommitList:
	return _commit_list


## The left column (its width is saved per repository).
func left_pane() -> Control:
	return _left


func details() -> CommitDetails:
	return _details


## What the search field counts: "3/41", "41" (no match selected), "No
## matches", or "" without a search or while it runs (the loading line shows).
func status_text() -> String:
	return _search.count_text()


## What shows over the empty list (`_update_empty`), or "".
func empty_text() -> String:
	if _empty != null and _empty.visible:
		return _empty.title()
	return _empty_label.text if _empty_label != null and _empty_label.visible else ""


func search_field() -> FilterField:
	return _search


## The search field's previous and next match buttons.
func match_buttons() -> Array[Button]:
	return _match_buttons


## Focuses the search box.
func focus_search() -> void:
	_search.focus_text()


## Whether a search has matches to step through, or names a commit on
## another branch (stepping shows it).
func has_matches() -> bool:
	return session != null and (int(session.search_info().get("matches", 0)) > 0 or not elsewhere_commit().is_empty())


## Selects the next match after the selected commit (the previous one when
## not `forward`), wrapping around.
func step_match(forward: bool) -> void:
	if session == null:
		return
	if show_elsewhere():
		return
	var cursor: int = _commit_list.cursor
	var row: int = session.next_match(cursor, forward) if cursor >= 0 or not forward else _first_match_from(0)
	if row >= 0:
		_select(row)


## The commit the search names on another branch when nothing in the list
## matches (a tag, `origin/x` or a hash the current branch doesn't reach), or
## "".
func elsewhere_commit() -> String:
	if session == null:
		return ""
	var info: Dictionary = session.search_info()
	if info.is_empty() or not bool(info["done"]) or int(info["matches"]) > 0:
		return ""
	var elsewhere: PackedStringArray = info.get("elsewhere", PackedStringArray())
	return elsewhere[0] if not elsewhere.is_empty() else ""


## Shows All branches and selects the commit the search names there
## (`elsewhere_commit`); false when there is none.
func show_elsewhere() -> bool:
	var oid: String = elsewhere_commit()
	if oid.is_empty():
		return false
	reveal_commit(oid, false)
	return true


## The commit under the cursor: `{hash, subject, in_head}`, or empty.
func selected_commit() -> Dictionary:
	var row: int = _commit_list.cursor
	var oid: String = _commit_list.hash_at(row)
	if oid.is_empty():
		return {}
	var data: Dictionary = _commit_list.row_data(row)
	return {"hash": oid, "subject": String(data.get("subject", "")), "in_head": bool(data.get("in_head", true)),
			"merge": bool(data.get("merge", false))}


## Dragging the list's commits and labels.
func drag() -> HistoryDrag:
	return _commit_list.drag


## How many commits are selected.
func selected_count() -> int:
	return _commit_list.selected_rows().size()


## The selected commits (`{hash, subject, in_head, merge}`), newest first.
func selected_commits() -> Array[Dictionary]:
	return _commit_list.commits_at(_commit_list.selected_rows())


## The two selected commits, older first (Compare's left side), when exactly
## two rows are selected (Ctrl+click); else empty.
func selected_pair() -> PackedStringArray:
	var rows: PackedInt32Array = _commit_list.selected_rows()
	if rows.size() != 2:
		return PackedStringArray()
	var newer: String = _commit_list.hash_at(mini(rows[0], rows[1]))
	var older: String = _commit_list.hash_at(maxi(rows[0], rows[1]))
	if newer.is_empty() or older.is_empty():
		return PackedStringArray()
	return PackedStringArray([older, newer])


func can_go_to_parent() -> bool:
	return session != null and session == _parent_action_session and is_visible_in_tree() \
			and not _parent_action_oid.is_empty() and _parent_source_valid(_parent_action_source, _parent_action_oid)


func go_to_parent() -> void:
	if not can_go_to_parent():
		return
	_pending_parent_oid = _parent_action_oid
	_pending_parent_source = _parent_action_source
	_pending_parent_session = session
	_jump_pending = false
	_try_parent_navigation()


func _on_parent_requested(source: String, oid: String, origin: LinkButton) -> void:
	_parent_action_source = source
	_parent_action_oid = oid
	_parent_action_session = session
	Actions.run_action(&"history.go_to_parent", origin)
	_clear_parent_action()


func _clear_parent_action() -> void:
	_parent_action_oid = ""
	_parent_action_source = ""
	_parent_action_session = null


func _cancel_parent_navigation() -> void:
	_pending_parent_oid = ""
	_pending_parent_source = ""
	_pending_parent_session = null
	_clear_parent_action()


func _parent_source_valid(source: String, oid: String) -> bool:
	if session == null or source.is_empty() or _details.commit_oid() != source \
			or _commit_list.hash_at(_commit_list.cursor) != source:
		return false
	var info: Dictionary = session.commit_info()
	var parents: PackedStringArray = info.get("parents", PackedStringArray())
	return String(info.get("oid", "")) == source and parents.has(oid)


func _parent_rows() -> Dictionary:
	return session.graph_parent_rows(_commit_list.cursor)


func _try_parent_navigation() -> void:
	if _pending_parent_oid.is_empty():
		return
	if session != _pending_parent_session or not is_visible_in_tree() \
			or not _parent_source_valid(_pending_parent_source, _pending_parent_oid):
		_cancel_parent_navigation()
		return
	var row: int = int(_parent_rows().get(_pending_parent_oid, -1))
	if row >= 0 and _commit_list.hash_at(row) == _pending_parent_oid:
		_commit_list.refresh()
		_cancel_parent_navigation()
		steps.run(_select.bind(row))
		_commit_list.grab_focus()
	elif not _graph_loading:
		var oid: String = _pending_parent_oid
		_cancel_parent_navigation()
		notice.emit(tr("Parent unavailable"), tr("This parent is not available in loaded history.\n%s") % oid)


func _on_commit_selected() -> void:
	var header: CommitHeader = _details.header()
	var picked: String = _commit_list.hash_at(_commit_list.cursor)
	if not _reselecting and header.is_dirty() and picked != header.edit_oid():
		if picked.is_empty():
			return  # A reload clears the list for a moment: the edit stays.
		var back: String = header.edit_oid()
		leave_reword(_on_commit_selected, func() -> void:
			var row: int = session.graph_find_commit(back) if session != null else -1
			if row >= 0:
				_reselecting = true
				_select(row)
				_reselecting = false
			header.begin_edit())
		return
	if _reselecting:
		return
	_cancel_parent_navigation()
	_selected_oid = picked
	if not _selected_oid.is_empty():
		_restore_oid = ""
		_head_pending = false
		_follow_head = session != null and _selected_oid == String(session.status().get("oid", ""))
	_details.show_commit(_selected_oid)
	_details.show_pair_action(selected_pair().size() == 2)
	_update_header()


func _select(row: int) -> void:
	_commit_list.select_only(row)
	_commit_list.scroll_to_row(row)


## The first match at `row` or below it, wrapping around; -1 without matches.
func _first_match_from(row: int) -> int:
	if row <= 0:
		return 0 if session.search_match_index(0) == 0 else session.next_match(0, true)
	return session.next_match(row - 1, true)


func _on_search_text() -> void:
	_last_text = _search.text()
	_cancel_parent_navigation()
	_jump_pending = true
	_update_match_buttons()
	_commit_list.set_search(_searched_text(), _searching())
	_details.header().highlight = _searched_text()
	_update_completion()
	if session != null:
		_search_now()
		_update_loading()


func _search_now() -> void:
	session.search_history_filters(_searched_text(), _filters.filters(), RelativeDate.local_offset())


## Whether there is text or a filter to search.
func _searching() -> bool:
	return not _searched_text().is_empty() or not _filters.filters().is_empty()


## The arrows step through matches while they are highlighted, not while
## only they are listed; then the options button's badge counts Show.
func _update_match_buttons() -> void:
	var only: bool = Core.history_only_matches()
	for button: Button in _match_buttons:
		button.visible = _searching() and not only
	_search.set_extra_count(1 if _searching() and only else 0)


func _on_search_changed() -> void:
	if _completion.visible or _completion_waiting:
		_update_completion()  # The tracked paths may have arrived.
	_commit_list.reload_matches()
	if _jump_pending and bool(session.search_info().get("done", false)):
		_jump_pending = false
		if session.search_match_index(_commit_list.cursor) < 0:
			var row: int = _first_match_from(_commit_list.cursor)
			if row >= 0:
				_select(row)
	_update_header()
	_update_loading()


## The search field's count: nothing until the search finishes (the list's
## loading line shows meanwhile), then "3/41" (the selected commit is the third match), "41" when the selection
## is not a match, "On another branch" (Enter shows All branches with it
## selected), "Not on any branch", "No branch or tag x" (an `on:` naming
## nothing) or "No matches"; nothing without a search.
func _update_header() -> void:
	_update_scope()
	var info: Dictionary = session.search_info() if session != null else {}
	if info.is_empty():
		_search.set_count("")
		return
	var matches: int = int(info["matches"])
	var index: int = session.search_match_index(_commit_list.cursor)
	if not String(info.get("error", "")).is_empty():
		_search.set_count(tr("Search failed"), true)
		_search.count_label().tooltip_text = String(info["error"])
	elif not bool(info["done"]):
		_search.set_count("")
	elif matches == 0 and _completion != null and _completion.visible:
		_search.set_count("")  # A path being typed, not a failed search.
	elif not elsewhere_commit().is_empty():
		_search.set_count(tr("On another branch"))
		_search.count_label().tooltip_text = TooltipCard.text_for(tr("Show all branches"), "Enter")
	elif matches == 0:
		_search.set_count(_no_match_text(info), true)
	elif bool(info.get("filtered", false)):
		_search.set_count(ListHeader.number_text(matches))
	elif index >= 0:
		_search.set_count("%d/%s" % [index + 1, ListHeader.number_text(matches)])
	else:
		_search.set_count(ListHeader.number_text(matches))


## Why a finished search matches nothing: "Not on any branch", "No branch or
## tag x" when an `on:` names nothing, or "No matches".
func _no_match_text(info: Dictionary) -> String:
	if bool(info.get("unreachable", false)):
		return tr("Not on any branch")
	var unknown: PackedStringArray = info.get("unknown_refs", PackedStringArray())
	if not unknown.is_empty():
		return tr("No branch or tag %s") % ", ".join(unknown)
	return tr("No matches")


## The compact empty state over the list, for tests.
func empty_state() -> EmptyState:
	return _empty


## Over the empty list once it has loaded: the load's error, "No commits yet",
## or with Show on Matches why the search lists nothing, with Show all.
## Nothing while the list loads or the search runs.
func _update_empty() -> void:
	if _empty_label == null:
		return
	var nothing: bool = session != null and not _graph_loading and session.graph_row_count() == 0
	_empty_label.visible = nothing and not _load_error.is_empty()
	_empty_label.text = tr(_load_error)
	_empty.visible = nothing and _load_error.is_empty()
	if not _empty.visible:
		return
	var info: Dictionary = session.search_info()
	# An empty history has nothing to search, whatever is typed.
	if not bool(info.get("filtered", false)) or (bool(info["done"]) and int(info["searched"]) == 0):
		_show_empty(&"GitCommit", "No commits yet")
	elif not String(info["error"]).is_empty():
		_show_empty(&"Search", "Search failed", "Show all", _show_all)
	elif bool(info["pending"]) or not bool(info["done"]):
		_empty.hide()
	elif not elsewhere_commit().is_empty():
		_show_empty(&"Search", "On another branch", "Show all branches", show_elsewhere)
	else:
		_show_empty(&"Search", _no_match_text(info), "Show all", _show_all)


## Fills the empty state unless it says so already: the search reports often,
## and a new button would drop a press on the old one.
func _show_empty(icon: StringName, heading: String, button: String = "", pressed: Callable = Callable()) -> void:
	var shown: Array = [icon, heading, button, TranslationServer.get_locale()]
	if shown == _empty_shown:
		return
	_empty_shown = shown
	_empty.show_compact(icon, heading, button, pressed)


func _show_all() -> void:
	Actions.run_action(&"history.show_all")


func _on_list_key(event: InputEvent) -> void:
	if event.is_action_pressed("ui_right", false, true) and _details.file_list().row_count() > 0:
		_details.focus_files()
		_commit_list.accept_event()


## Left in the commit's files goes back to the commits, unless the tree
## takes it: closing an open folder or going up to the row's folder.
func _on_files_key(event: InputEvent) -> void:
	if event.is_action_pressed("ui_left", false, true):
		var files: CommitFileList = _details.file_list()
		var data: Dictionary = files.row(files.cursor)
		if (FoldingFileList.is_header(data) and bool(data.get("open", false))) or files.parent_of(files.cursor) >= 0:
			return
		_commit_list.grab_focus()
		_details.file_list().accept_event()


func _apply_theme() -> void:
	_left.custom_minimum_size.x = float(get_theme_constant(&"min_left_width", &"Panes"))
	_update_scope()


func _on_graph_changed(_start: int, _count: int) -> void:
	_update_header()
	_update_loading()
	_select_newest_if_none()
	_try_parent_navigation()


func _on_graph_reset() -> void:
	_cancel_parent_navigation()
	_head_pending = _head_pending or _follow_head
	_restore_oid = _selected_oid if not _head_pending else ""
	_graph_loading = true
	_commit_list.select_only(-1)
	_update_header()
	_update_loading()


func _on_graph_loaded(row_count: int, error: String) -> void:
	_graph_loading = false
	_load_error = error
	_update_header()
	_update_loading()
	_select_newest_if_none()
	if row_count == 0:
		_details.show_placeholder(true)
	_try_parent_navigation()
	repo_loaded.emit(row_count, error)


## The list's loading indicator: blocking until the first rows arrive, over
## the rows while more stream in, a reload runs behind them or a search runs.
func _update_loading() -> void:
	if session == null:
		_loading.hide_loading()
		_update_empty()
		return
	var rows: int = session.graph_row_count()
	var info: Dictionary = session.search_info()
	var filtering: bool = bool(info.get("pending", false)) or not bool(info.get("done", true))
	if _graph_loading and rows == 0:
		_loading.show_loading(true, tr("Loading history…"))
	elif _graph_loading or session.graph_reloading() or filtering:
		_loading.show_loading(false, tr("Updating…"))
	else:
		_loading.hide_loading()
	_update_empty()


## The commit list's loading indicator (smoke tests and screenshots).
func loading_indicator() -> LoadingIndicator:
	return _loading


func _select_newest_if_none() -> void:
	if session == null or (_commit_list.cursor >= 0 and not _head_pending):
		return
	if not _restore_oid.is_empty():
		var restored: int = session.graph_find_commit(_restore_oid)
		if restored >= 0:
			_restore_oid = ""
			_select(restored)
			return
		if _graph_loading:
			return
		_restore_oid = ""
	var head: String = String(session.status().get("oid", ""))
	var row: int = session.graph_find_commit(head) if not head.is_empty() else -1
	if row < 0 and _graph_loading:
		return
	_head_pending = false
	if row >= 0:
		_select(row)
	elif _commit_list.row_count() > 0:
		_select(0)


# --- Inline reword (UX.md History editing) ---------------------------------------

## Whether the details hold an inline reword's edits.
func reword_dirty() -> bool:
	return is_node_ready() and _details.header().is_dirty()


## Runs `proceed` now without inline reword edits, else after Reword (the
## edits reworded) or Discard; Cancel runs `cancelled` and goes back to the
## edit.
func leave_reword(proceed: Callable, cancelled: Callable = Callable()) -> void:
	if not reword_dirty():
		proceed.call()
		return
	_leave_proceed = proceed
	_leave_cancelled = cancelled
	# Reword runs the edit, then goes on once it is done (a quit waits for it).
	_leave.begin("Unsaved message", "Reword", func(_values: Dictionary) -> void:
		_details.header().submit_edit(func(ok: bool) -> void: _take_leave(ok)))
	_leave.narrow()
	_leave.set_ok_icon(AppTheme.icon(&"Rename"))
	_leave.set_alternative("Discard", func() -> void:
		_details.header().end_edit()
		_take_leave(true), true)
	_leave.add_subject(&"GitCommit", RepoOps.commit_name("", _details.header().summary_text()),
			[{"text": tr("Edited")}])
	_leave.open()


## The open Reword / Discard / Cancel question, or null (tests).
func leave_dialog() -> FormDialog:
	return _leave if _leave != null and _leave.visible else null


## Answers the open question as its button `answer` would (`ok`,
## `discard` or `cancel`), for tests.
func answer_leave(answer: String) -> void:
	if leave_dialog() == null:
		return
	match answer:
		"ok":
			_leave.submit()
		"discard":
			_leave.alternative_button().pressed.emit()
		_:
			_leave.hide()
			_leave.canceled.emit()


func _build_leave() -> void:
	_leave = (load("res://ui/form_dialog/form_dialog.tscn") as PackedScene).instantiate() as FormDialog
	_leave.canceled.connect(func() -> void: _take_leave(false))
	add_child(_leave)


func _take_leave(go: bool) -> void:
	var next: Callable = _leave_proceed if go else _leave_cancelled
	_leave_proceed = Callable()
	_leave_cancelled = Callable()
	if next.is_valid():
		next.call()
