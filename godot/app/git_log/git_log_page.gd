class_name GitLogPage
extends PanelContainer
## The Git log tab (docs/GIT_LOG.md): what gitbello did, a row per action
## (`GitLogList`) with the background work folded between them, and beside
## it the selected action's git commands and what they printed
## (`GitLogDetails`). The bar over them picks a repository, lists only the
## failures, and filters by text over the rows, their commands and output;
## its options fold the background work or hide it.

## Open repository: the worktree at `path`.
signal open_requested(path: String)

const LOG_THEME: StringName = &"GitLog"
## UI state key of the tab's own choices.
const STATE_KEY: String = "gitbello:git_log"
## Changes arriving within this long are shown together.
const REFRESH_SEC: float = 0.15
const ROW_MENU: Array[StringName] = [&"git_log.stop", &"", &"git_log.copy_commands", &"git_log.copy_output", &"",
	&"git_log.open_repository"]

## Puts text on the clipboard; tests replace it to record what was copied.
static var clipboard: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)

## The repositories the picker lists, after All repositories.
var _repositories: PackedStringArray = PackedStringArray()
var _repository: String = ""
var _loading_saved: bool = false
## Something changed while the tab was hidden.
var _stale: bool = true
var _failures: int = 0

var _picker: OptionButton = OptionButton.new()
var _failed: ToggleChip = ToggleChip.new()
var _filter: FilterField = preload("res://ui/filter_field/filter_field.tscn").instantiate() as FilterField
var _list: GitLogList = GitLogList.new()
var _details: GitLogDetails = GitLogDetails.new()
var _empty: EmptyState = EmptyState.create_compact()
var _loading: LoadingIndicator = LoadingIndicator.new()
var _menu: ActionMenu = ActionMenu.new()
var _refresh: Timer = Timer.new()


func _ready() -> void:
	theme_type_variation = &"HomePage"
	var column: VBoxContainer = VBoxContainer.new()
	column.theme_type_variation = &"GitLogColumn"
	var margin: MarginContainer = MarginContainer.new()
	margin.theme_type_variation = &"GitLogBarMargins"
	var bar: HBoxContainer = HBoxContainer.new()
	bar.theme_type_variation = &"GitLogBar"
	margin.add_child(bar)
	column.add_child(margin)
	# In the tree first: the filter field is set up as it enters.
	add_child(column)
	_picker.fit_to_longest_item = false
	_picker.get_popup().about_to_popup.connect(_fill_picker)
	_picker.item_selected.connect(func(index: int) -> void:
		_repository = _repositories[index - 2] if index >= 2 else ""
		_refilter())
	bar.add_child(_picker)
	_failed.icon = AppTheme.tintable_icon(&"StatusError")
	_failed.toggled.connect(func(_on: bool) -> void: _refilter())
	bar.add_child(_failed)
	_filter.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_filter.changed.connect(_refilter)
	_filter.done.connect(func() -> void: _list.grab_focus())
	bar.add_child(_filter)
	var options: OptionsPopover = _filter.add_options()
	var folded: bool = int(Core.repo_ui_state(STATE_KEY).get("hide_background", 0)) == 0
	options.add_section("View")
	options.add_segmented("background", "Background", [
		{"id": "folded", "label": "Folded", "tooltip": "Fold gitbello's own work into a row between actions"},
		{"id": "hidden", "label": "Hidden", "tooltip": "List actions and failures only"},
	], "folded" if folded else "hidden")
	_filter.option_changed.connect(func(id: String, value: Variant) -> void:
		if id == "background":
			Core.set_repo_ui_state(STATE_KEY, "hide_background", 1 if String(value) == "hidden" else 0)
			_refilter())

	var split: HSplitContainer = HSplitContainer.new()
	split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var stage: Control = Control.new()
	stage.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	stage.size_flags_stretch_ratio = 1.4
	for part: Control in [_list, _empty, _loading]:
		part.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		stage.add_child(part)
	split.add_child(stage)
	_details.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	split.add_child(_details)
	column.add_child(split)
	add_child(_menu)

	_list.run_selected.connect(_details.show_run)
	_list.stop_requested.connect(Core.stop_git_log_run)
	_list.folds_changed.connect(func() -> void: _apply_filter(false))
	_list.row_activated.connect(func(_row: int) -> void:
		if _list.selected_run() != 0:
			_details.toggle_checks())
	# A fold leaves the details on the action before it: no menu there.
	_list.context_menu_requested.connect(func(row: int, at: Vector2) -> void:
		if _list.row_data(row).has("label"):
			_menu.open(ROW_MENU, _list.get_screen_position() + at))
	_refresh.one_shot = true
	_refresh.wait_time = REFRESH_SEC
	_refresh.timeout.connect(_reload)
	add_child(_refresh)
	Core.git_log_changed.connect(_on_changed)
	theme_changed.connect(_apply_theme)
	_apply_theme()
	refresh_texts()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		refresh_texts()
		_refilter()


func _apply_theme() -> void:
	_details.custom_minimum_size.x = float(get_theme_constant(&"details_width", LOG_THEME))
	_picker.custom_minimum_size.x = float(get_theme_constant(&"picker_width", LOG_THEME))


func refresh_texts() -> void:
	_filter.placeholder = tr("Filter actions, commands and output")
	_failed.tooltip_text = tr("Only what failed")
	_fill_picker()
	_show_failures()


## Called each time the tab shows: the saved log is read the first time.
func on_shown() -> void:
	if not Core.git_log_loaded() and Core.load_git_log():
		_loading_saved = true
	_apply_filter(false)
	if is_visible_in_tree():
		LateFocus.grab(_list)


## Shows run `id` (Show in Git log), clearing the filters that hide it.
## False when it is gone.
func show_run(id: int) -> bool:
	if Core.git_log_run(id).is_empty():
		return false
	_apply_filter(false)
	if Core.git_log_row_of(id) < 0:
		clear_filters()
	if not _list.select_run(id):
		return false
	_list.reveal_selection()
	return true


func clear_filters() -> void:
	_repository = ""
	_failed.set_pressed_no_signal(false)
	_fill_picker()
	_filter.set_text("")
	_refilter()


## Lists only repository `path`'s runs ("" for all).
func show_repository(path: String) -> void:
	_repository = path
	_fill_picker()
	_refilter()


## Forgets the whole log.
func clear_log() -> void:
	var error: String = Core.clear_git_log()
	if not error.is_empty():
		push_warning("git log: %s" % error)
	_list.open_folds.clear()
	_details.show_run(0)
	_refilter()


func list() -> GitLogList:
	return _list


func details() -> GitLogDetails:
	return _details


func filter_field() -> FilterField:
	return _filter


func failed_chip() -> ToggleChip:
	return _failed


func picker() -> OptionButton:
	return _picker


func empty_state() -> EmptyState:
	return _empty


func row_menu() -> ActionMenu:
	return _menu


## The selected run (`Core.git_log_run`), or {}.
func selected() -> Dictionary:
	return _details.run()


func copy_text(what: String) -> void:
	clipboard.call(Core.git_log_text(int(selected()["id"]), what))
	_details.show_copied()


func open_repository() -> void:
	open_requested.emit(String(selected()["repo"]))


func stop_selected() -> void:
	Core.stop_git_log_run(int(selected()["id"]))


func _on_changed() -> void:
	_stale = true
	if is_visible_in_tree() and _refresh.is_stopped():
		_refresh.start()


## The filter changed: its rows start at the newest.
func _refilter() -> void:
	_apply_filter(true)


func _apply_filter(rebuilt: bool) -> void:
	if not is_visible_in_tree() and not rebuilt:
		return
	var text: String = _filter.text()
	Core.set_git_log_filter({
		"text": text,
		"labels": JobVerbs.matching(text),
		"repository": _repository,
		"failed": _failed.button_pressed,
		"hide_background": _filter.options_popover().value("background") == "hidden",
		"open": PackedInt64Array(_list.open_folds.keys()),
		"utc_offset_minutes": floori(RelativeDate.local_offset() / 60.0),
	})
	_list.needle = text
	_details.needle = text
	_list.names_repository = _repository.is_empty()
	_reload(rebuilt)


func _reload(rebuilt: bool = false) -> void:
	_stale = false
	if _loading_saved and Core.git_log_loaded():
		_loading_saved = false
	_list.reload(rebuilt)
	_failures = int(Core.git_log_counts().get("failed", 0))
	_show_failures()
	_details.refresh()
	_select_listed(rebuilt)
	var none: bool = _list.row_count() == 0
	_list.visible = not none
	_empty.visible = none and not _loading_saved
	if _loading_saved:
		_loading.show_loading(none)
	else:
		_loading.hide_loading()
	if _empty.visible:
		if _filter.text().is_empty() and _repository.is_empty() and not _failed.button_pressed:
			_empty.show_compact(&"Terminal", "Nothing logged yet")
		else:
			_empty.show_no_match(clear_filters)


## Keeps the details on an action the list has: the first one, when nothing
## is selected yet or another filter (`refiltered`) left the shown one out.
func _select_listed(refiltered: bool) -> void:
	if _loading_saved:
		return
	var shown: int = int(_details.run().get("id", 0))
	if shown != 0 and (not refiltered or Core.git_log_row_of(shown) >= 0):
		return
	# The one the list still remembers comes back once a filter lists it.
	var next: int = _list.selected_run()
	if next == 0 or Core.git_log_row_of(next) < 0:
		next = _list.first_run()
	if next != 0:
		_list.select_run(next)
	if next != shown:
		_details.show_run(next)


func _show_failures() -> void:
	_failed.text = tr("Failed") if _failures == 0 else "%s  %d" % [tr("Failed"), _failures]


## All repositories, then each repository in the log by name (its folder in
## the tooltip; two with one name are told apart by their folders).
func _fill_picker() -> void:
	_repositories = Core.git_log_repositories()
	if not _repository.is_empty() and not _repositories.has(_repository):
		_repositories.append(_repository)
	var names: PackedStringArray = Paths.short_labels(_repositories)
	_picker.clear()
	_picker.add_item(tr("All repositories"))
	_picker.add_separator()
	var chosen: int = 0
	for i: int in _repositories.size():
		_picker.add_item(names[i])
		_picker.set_item_tooltip(i + 2, _repositories[i])
		if _repositories[i] == _repository:
			chosen = i + 2
	_picker.select(chosen)
