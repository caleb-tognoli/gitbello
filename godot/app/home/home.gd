class_name Home
extends PanelContainer
## The Home page (UX.md Home): find, open and add repositories. Shown when
## no tab is open and in the Home tab. A filter (focused when Home shows),
## the Add menu, running clones, the Recent cards and every repository of the
## library, sorted, optionally grouped by folder, pinned ones first. Status
## (branch, changes, commits to push and pull) is read only for rows on screen.

## The user chose repository `path` (a click, Enter, or a card).
signal chosen(path: String)
## The user middle-clicked repository `path`: open it in a tab of its own and
## stay on Home.
signal chosen_in_background(path: String)
## A tile of the Views section was chosen: open page `kind`.
signal view_chosen(kind: StringName)

## The Add menu, in order (&"" is a separator).
const ADD_ACTIONS: Array[StringName] = [&"repo.clone", &"repo.add_existing", &"repo.open_ssh", &"repo.scan", &"",
	&"repo.create", &"repo.init"]
## Sort and group choices, as saved.
enum Sort { NAME, OPENED, PATH }
enum Group { NONE, FOLDER }
## Home's own choices are saved as UI state under this key.
const STATE_KEY: String = "gitbello:home"
const THEME_TYPE: StringName = &"Home"

## Library operations (set by the shell).
var ops: LibraryOps = null:
	set(value):
		ops = value
		ops.clones_changed.connect(_rebuild_clones)
		queue_rebuild()
## `func(path: String) -> bool`: whether a tab shows repository `path`.
var is_open: Callable = Callable()

var _sort: Sort = Sort.NAME
var _group: Group = Group.NONE
## Collapsed folder groups, by folder.
var _collapsed: Dictionary[String, bool] = {}
## Paths whose summary was asked for since Home last showed.
var _requested: Dictionary[String, bool] = {}
## Row and card controls by path, to update when a summary arrives.
var _shown: Dictionary[String, Array] = {}
## Rows in list order (what ↑↓ and Enter move over), by path.
var _order: PackedStringArray = PackedStringArray()
var _rebuild_queued: bool = false
var _summaries_queued: bool = false

var _filter: FilterField = preload("res://ui/filter_field/filter_field.tscn").instantiate() as FilterField
var _add: Button = Button.new()
## The app's own pages with a tile (`TabPage.tile`), in registration order.
var _views: Array[TabPage] = []
var _views_title: Label = Label.new()
## View tiles, as many columns as the Recent cards.
var _view_tiles: GridContainer = GridContainer.new()
var _add_menu: ActionMenu = ActionMenu.new()
var _scroll: ScrollContainer = ScrollContainer.new()
## The scrolled content, kept clear of the scroll bar by `_fit_cards`.
var _scroll_box: MarginContainer = MarginContainer.new()
var _content: VBoxContainer = VBoxContainer.new()
var _clones: VBoxContainer = VBoxContainer.new()
var _recent_title: Label = Label.new()
## Recent cards in as many equal columns as fit, stretched to the full width.
var _recent: GridContainer = GridContainer.new()
var _all_title: Label = Label.new()
var _sort_choice: OptionButton = OptionButton.new()
var _group_choice: OptionButton = OptionButton.new()
var _list: VBoxContainer = VBoxContainer.new()
## Instead of the list when the filter matches no repository.
var _no_match: EmptyState = EmptyState.create_compact()
## The context menu of rows and cards (right-click or ⋯), for `_menu_row`.
var _menu: ActionMenu = ActionMenu.new()
var _menu_row: Dictionary = {}
var _empty: EmptyState = preload("res://ui/empty_state/empty_state.tscn").instantiate() as EmptyState
var _body: MarginContainer = MarginContainer.new()


func _ready() -> void:
	theme_type_variation = &"HomePage"
	_body.theme_type_variation = &"HomeMargins"
	var column: VBoxContainer = VBoxContainer.new()
	column.theme_type_variation = &"HomeColumn"
	# Views first: the filter below finds repositories only.
	_views_title.theme_type_variation = &"HomeSection"
	column.add_child(_views_title)
	_view_tiles.theme_type_variation = &"HomeCards"
	column.add_child(_view_tiles)
	column.resized.connect(_fit_cards)
	var top: HBoxContainer = HBoxContainer.new()
	_filter.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_filter.changed.connect(queue_rebuild)
	_filter.submitted.connect(func(_backwards: bool) -> void: _choose_first())
	_filter.done.connect(func() -> void: _focus_row(0))
	top.add_child(_filter)
	_add.theme_type_variation = &"PrimaryButton"
	_add.icon = AppTheme.icon(&"Add")
	_add.flat = false
	_add.pressed.connect(open_add_menu)
	_add_menu.origin = _add
	_add_menu.tooltip_for = func(id: StringName) -> String: return Actions.shortcut_label(id)
	top.add_child(_add)
	add_child(_add_menu)
	column.add_child(top)

	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	# Rows reached with ↑↓ scroll into view.
	_scroll.follow_focus = true
	_scroll.get_v_scroll_bar().value_changed.connect(func(_value: float) -> void: _queue_summaries())
	_scroll.resized.connect(_queue_summaries)
	_content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_content.theme_type_variation = &"HomeColumn"
	_content.add_child(_clones)
	_recent_title.theme_type_variation = &"HomeSection"
	_content.add_child(_recent_title)
	_recent.theme_type_variation = &"HomeCards"
	_content.add_child(_recent)
	_scroll.resized.connect(_fit_cards)
	_scroll.get_v_scroll_bar().visibility_changed.connect(_fit_cards)
	var all_row: HBoxContainer = HBoxContainer.new()
	_all_title.theme_type_variation = &"HomeSection"
	_all_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	all_row.add_child(_all_title)
	_sort_choice.flat = true
	_sort_choice.item_selected.connect(func(index: int) -> void:
		_sort = index as Sort
		Core.set_repo_ui_state(STATE_KEY, "sort", index)
		queue_rebuild())
	all_row.add_child(_sort_choice)
	_group_choice.flat = true
	_group_choice.item_selected.connect(func(index: int) -> void:
		_group = index as Group
		Core.set_repo_ui_state(STATE_KEY, "group", index)
		queue_rebuild())
	all_row.add_child(_group_choice)
	_content.add_child(all_row)
	_list.theme_type_variation = &"HomeList"
	_content.add_child(_list)
	_no_match.custom_minimum_size.y = float(get_theme_constant(&"no_match_height", THEME_TYPE))
	_content.add_child(_no_match)
	_no_match.show_no_match(func() -> void: _filter.clear_filters())
	_scroll_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll_box.add_child(_content)
	_scroll.add_child(_scroll_box)
	column.add_child(_scroll)
	column.add_child(_empty)
	_empty.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_body.add_child(column)
	add_child(_body)
	add_child(_menu)

	var saved: Dictionary = Core.repo_ui_state(STATE_KEY)
	_sort = clampi(int(saved.get("sort", Sort.NAME)), 0, Sort.size() - 1) as Sort
	_group = clampi(int(saved.get("group", Group.NONE)), 0, Group.size() - 1) as Group
	Core.library_changed.connect(func(_error: String) -> void: queue_rebuild())
	Core.repo_summary_ready.connect(_on_summary)
	resized.connect(_fit_width)
	visibility_changed.connect(func() -> void:
		if is_visible_in_tree():
			on_shown())
	refresh_texts()
	rebuild()


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSLATION_CHANGED and is_node_ready():
		refresh_texts()
		rebuild()


## Called each time Home appears: the filter starts empty and takes the
## keys, summaries are read again.
func on_shown() -> void:
	_requested.clear()
	_filter.set_text("")
	rebuild()
	focus_filter()


func focus_filter() -> void:
	if is_visible_in_tree():
		_filter.focus_text.call_deferred()


func filter_field() -> FilterField:
	return _filter


func add_menu() -> ActionMenu:
	return _add_menu


## Adds `page`'s tile to the Views section (Main, as it registers kinds).
func add_view(page: TabPage) -> void:
	_views.append(page)
	_build_views()


## One tile per view, above the filter; the section hides without views.
func _build_views() -> void:
	for child: Node in _view_tiles.get_children():
		_view_tiles.remove_child(child)
		child.queue_free()
	for page: TabPage in _views:
		_view_tiles.add_child(_view_tile(page))
	_views_title.visible = not _views.is_empty()
	_view_tiles.visible = _views_title.visible


## The tile of page `kind`, or null (tests).
func view_tile(kind: StringName) -> Button:
	for tile: Node in _view_tiles.get_children():
		if StringName(tile.get_meta(&"kind")) == kind:
			return tile as Button
	return null


func add_button() -> Button:
	return _add


## Opens the Add menu under its button.
func open_add_menu() -> void:
	_add_menu.fill(ADD_ACTIONS)
	_add_menu.open_at(_add.get_screen_position() + Vector2(0.0, _add.size.y))


## Paths of the rows listed now, in order (tests).
func listed() -> PackedStringArray:
	return _order


## Scrolls `path`'s row into view (its summary is read then).
func show_row(path: String) -> void:
	var row: Control = row_for(path)
	if row != null:
		_scroll.ensure_control_visible(row)
		_queue_summaries()


## Paths of the Recent cards (tests).
func recent_paths() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for card: Node in _recent.get_children():
		out.append(String(card.get_meta(&"path")))
	return out


## The row control of `path`, or null (tests).
func row_for(path: String) -> Control:
	for control: Control in _shown.get(Paths.normalized(path), []):
		if control.get_parent() == _list:
			return control
	return null


## The list's scroll container (tests).
func scroll_container() -> ScrollContainer:
	return _scroll


## The Recent card of `path`, or null (tests).
func card_for(path: String) -> Control:
	for card: Node in _recent.get_children():
		if Paths.same(String(card.get_meta(&"path")), path):
			return card as Control
	return null


func empty_state() -> EmptyState:
	return _empty


func set_sort(sort: Sort) -> void:
	_sort_choice.select(sort)
	_sort_choice.item_selected.emit(sort)


func set_group(group: Group) -> void:
	_group_choice.select(group)
	_group_choice.item_selected.emit(group)


## Rebuilds every row from the library (cheap: the library is small).
func rebuild() -> void:
	_rebuild_queued = false
	if not is_node_ready():
		return
	var focused: Control = get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	if focused == null or not focused.has_meta(&"path") or not focused.get_parent() in [_recent, _list]:
		_rebuild_rows()
		return
	# The focused row or card keeps the focus; when it is gone, the row that
	# took its place gets it.
	var path: String = String(focused.get_meta(&"path"))
	var on_card: bool = focused.get_parent() == _recent
	var quiet: bool = not focused.has_focus(true)
	var index: int = 0
	for i: int in _order.size():
		if Paths.same(_order[i], path):
			index = i
	_rebuild_rows()
	var target: Control = card_for(path) if on_card else row_for(path)
	if target == null and not _order.is_empty():
		target = row_for(_order[mini(index, _order.size() - 1)])
	if target != null and target.is_visible_in_tree():
		target.grab_focus(quiet)


func _rebuild_rows() -> void:
	for parent: Node in [_recent, _list]:
		for child: Node in parent.get_children():
			parent.remove_child(child)
			child.queue_free()
	_shown.clear()
	_order.clear()
	var rows: Array[Dictionary] = Core.library_rows()
	var empty: bool = rows.is_empty()
	_empty.visible = empty and ops != null and ops.clones().is_empty()
	_scroll.visible = not _empty.visible
	_rebuild_clones()
	if _empty.visible:
		return
	var query: String = _filter.text().strip_edges().to_lower()
	var matches: Array[Dictionary] = rows.filter(func(row: Dictionary) -> bool:
		return query.is_empty() or String(row["name"]).to_lower().contains(query) \
				or String(row["path"]).to_lower().replace("\\", "/").contains(query.replace("\\", "/")))
	_sort_rows(matches)
	# Recent: hidden while filtering, so the first row is the best match.
	var recent: PackedStringArray = Core.recent_repos(get_theme_constant(&"recent_count", THEME_TYPE)) \
			if query.is_empty() else PackedStringArray()
	var by_path: Dictionary[String, Dictionary] = {}
	for row: Dictionary in rows:
		by_path[Paths.normalized(String(row["path"]))] = row
	# Folder names shared by two cards get parent folders to tell them apart.
	var labels: PackedStringArray = Paths.short_labels(recent)
	for i: int in recent.size():
		var row: Dictionary = by_path.get(Paths.normalized(recent[i]), {})
		if not row.is_empty():
			var shown: String = String(row["display_name"]) if not String(row["display_name"]).is_empty() else labels[i]
			_recent.add_child(_card(row, shown))
	_recent_title.visible = _recent.get_child_count() > 0
	_recent.visible = _recent_title.visible
	_all_title.text = tr("All repositories (%d)") % rows.size() if query.is_empty() \
			else tr("%d of %d repositories") % [matches.size(), rows.size()]
	_no_match.visible = matches.is_empty()
	var pinned: Array[Dictionary] = matches.filter(func(r: Dictionary) -> bool: return bool(r["pinned"]))
	var others: Array[Dictionary] = matches.filter(func(r: Dictionary) -> bool: return not bool(r["pinned"]))
	for row: Dictionary in pinned:
		_add_row(row)
	if _group == Group.FOLDER and query.is_empty():
		var folders: Dictionary[String, Array] = {}
		for row: Dictionary in others:
			var folder: String = String(row["path"]).replace("\\", "/").get_base_dir()
			if not folders.has(folder):
				folders[folder] = []
			folders[folder].append(row)
		var names: Array[String] = []
		names.assign(folders.keys())
		names.sort_custom(func(a: String, b: String) -> bool: return a.naturalnocasecmp_to(b) < 0)
		for folder: String in names:
			_add_group_header(folder, folders[folder].size())
			if not _collapsed.get(folder, false):
				for row: Dictionary in folders[folder]:
					_add_row(row)
	else:
		for row: Dictionary in others:
			_add_row(row)
	_queue_summaries()


func _sort_rows(rows: Array[Dictionary]) -> void:
	match _sort:
		Sort.NAME:
			rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
				return String(a["name"]).naturalnocasecmp_to(String(b["name"])) < 0)
		Sort.OPENED:
			rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
				return int(a["last_opened_at"]) > int(b["last_opened_at"]))
		Sort.PATH:
			rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
				return String(a["path"]).naturalnocasecmp_to(String(b["path"])) < 0)


## Rebuilds once, at the end of the frame (after the library or the tabs changed).
func queue_rebuild() -> void:
	if not _rebuild_queued:
		_rebuild_queued = true
		rebuild.call_deferred()


# --- Rows and cards ---------------------------------------------------------

## A list row: pin, name, path, then the summary and the ⋯ menu.
func _add_row(row: Dictionary) -> void:
	var path: String = String(row["path"])
	var button: Button = Button.new()
	button.theme_type_variation = &"HomeRow"
	button.set_meta(&"path", path)
	button.add_to_group(AutoScroll.OWN_MIDDLE_CLICK)
	button.tooltip_text = _shown_path(path)
	button.pressed.connect(func() -> void: chosen.emit(path))
	button.gui_input.connect(_on_row_input.bind(button, row))
	var box: MarginContainer = MarginContainer.new()
	box.theme_type_variation = &"HomeRowBox"
	box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var line: HBoxContainer = HBoxContainer.new()
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var pin: TextureRect = _icon(&"Pin" if bool(row["pinned"]) else &"")
	pin.name = "Pin"
	line.add_child(pin)
	var name_label: Label = _label(String(row["name"]), &"HomeRowName")
	name_label.name = "Name"
	line.add_child(name_label)
	var chip: HostChip = HostChip.for_path(path)
	if chip != null:
		line.add_child(chip)
	var path_label: Label = _label(_shown_path(path).replace("\\", "/"), &"DimLabel")
	path_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	path_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	path_label.custom_minimum_size.x = 40
	line.add_child(path_label)
	var status: HBoxContainer = HBoxContainer.new()
	status.name = "Status"
	status.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_child(status)
	if is_open.is_valid() and bool(is_open.call(path)):
		var open_label: Label = _label(tr("open"), &"HomeOpenChip")
		open_label.name = "Open"
		line.add_child(open_label)
	var more: Button = Button.new()
	more.name = "More"
	more.icon = AppTheme.icon(&"More")
	more.tooltip_text = tr("More")
	more.theme_type_variation = &"ToolbarButton"
	more.focus_mode = Control.FOCUS_NONE
	more.pressed.connect(func() -> void:
		show_menu(row, more.get_screen_position() + more.size, true))
	line.add_child(more)
	box.add_child(line)
	button.add_child(box)
	box.minimum_size_changed.connect(func() -> void:
		button.custom_minimum_size.y = box.get_combined_minimum_size().y)
	button.custom_minimum_size.y = box.get_combined_minimum_size().y
	_list.add_child(button)
	_remember(path, button)
	_order.append(path)
	_apply_summary(button, Core.repo_summary(path))


## A view's tile: its icon and title.
func _view_tile(page: TabPage) -> Button:
	var button: Button = Button.new()
	button.theme_type_variation = &"HomeCard"
	button.set_meta(&"kind", page.kind)
	button.custom_minimum_size.x = float(get_theme_constant(&"card_width", THEME_TYPE))
	button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	button.pressed.connect(func() -> void: view_chosen.emit(page.kind))
	var box: MarginContainer = MarginContainer.new()
	box.theme_type_variation = &"HomeCardBox"
	box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var title: HBoxContainer = HBoxContainer.new()
	title.theme_type_variation = &"HomeViewTitle"
	title.mouse_filter = Control.MOUSE_FILTER_IGNORE
	title.add_child(_icon(page.icon))
	title.add_child(_label(tr(page.title), &"HomeRowName"))
	box.add_child(title)
	button.add_child(box)
	box.minimum_size_changed.connect(func() -> void:
		button.custom_minimum_size.y = box.get_combined_minimum_size().y)
	return button


## A Recent card: `title` (the name, told apart from other cards'), branch
## and status, and when it was last opened.
func _card(row: Dictionary, title: String) -> Button:
	var path: String = String(row["path"])
	var button: Button = Button.new()
	button.theme_type_variation = &"HomeCard"
	button.set_meta(&"path", path)
	button.add_to_group(AutoScroll.OWN_MIDDLE_CLICK)
	button.tooltip_text = _shown_path(path)
	button.custom_minimum_size.x = float(get_theme_constant(&"card_width", THEME_TYPE))
	button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	button.pressed.connect(func() -> void: chosen.emit(path))
	button.gui_input.connect(_on_row_input.bind(button, row))
	var box: MarginContainer = MarginContainer.new()
	box.theme_type_variation = &"HomeCardBox"
	box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var lines: VBoxContainer = VBoxContainer.new()
	lines.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lines.theme_type_variation = &"ChoiceRowLines"
	var name_label: Label = _label(title, &"HomeRowName")
	name_label.name = "Name"
	name_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	var chip: HostChip = HostChip.for_path(path)
	if chip == null:
		lines.add_child(name_label)
	else:
		var title_line: HBoxContainer = HBoxContainer.new()
		title_line.mouse_filter = Control.MOUSE_FILTER_IGNORE
		name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		name_label.custom_minimum_size.x = 20
		title_line.add_child(name_label)
		title_line.add_child(chip)
		lines.add_child(title_line)
	var status: HBoxContainer = HBoxContainer.new()
	status.name = "Status"
	status.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lines.add_child(status)
	lines.add_child(_label(_ago(int(row["last_opened_at"])), &"DimLabel"))
	box.add_child(lines)
	button.add_child(box)
	box.minimum_size_changed.connect(func() -> void:
		button.custom_minimum_size.y = box.get_combined_minimum_size().y)
	_remember(path, button)
	_apply_summary(button, Core.repo_summary(path))
	return button


func _add_group_header(folder: String, count: int) -> void:
	var header: Button = Button.new()
	header.theme_type_variation = &"DisclosureButton"
	header.icon = AppTheme.icon(&"GuiTreeArrowRight" if _collapsed.get(folder, false) else &"GuiTreeArrowDown")
	header.text = "%s (%d)" % [folder, count]
	header.alignment = HORIZONTAL_ALIGNMENT_LEFT
	header.focus_mode = Control.FOCUS_NONE
	header.pressed.connect(func() -> void:
		_collapsed[folder] = not _collapsed.get(folder, false)
		queue_rebuild())
	_list.add_child(header)


func _remember(path: String, control: Control) -> void:
	var key: String = Paths.normalized(path)
	if not _shown.has(key):
		_shown[key] = []
	_shown[key].append(control)


## Fills a row's or card's Status box from `summary` (see `Core.repo_summary`).
func _apply_summary(control: Control, summary: Dictionary) -> void:
	var status: HBoxContainer = control.find_child("Status", true, false) as HBoxContainer
	if status == null:
		return
	for child: Node in status.get_children():
		status.remove_child(child)
		child.queue_free()
	var chip: HostChip = control.find_child("HostChip", true, false) as HostChip
	if summary.is_empty():
		return
	var row: bool = control.theme_type_variation == &"HomeRow"
	var failure: Dictionary = summary.get("connect", {})
	if chip != null:
		chip.dimmed = not failure.is_empty()
	if not failure.is_empty():
		_show_connect_error(status, failure, row)
		control.tooltip_text = _shown_path(String(control.get_meta(&"path")))
		return
	if bool(summary["missing"]):
		status.add_child(_icon(&"StatusWarning"))
		status.add_child(_label(tr("Folder missing"), &"ErrorLabel"))
		if row:
			var path: String = String(control.get_meta(&"path"))
			status.add_child(_small_button("Locate…", func() -> void: ops.relocate(path)))
			status.add_child(_small_button("Remove", func() -> void: ops.remove(path)))
		return
	var error: Dictionary = summary["error"]
	if String(error.get("kind", "")) == "unsafe_repository":
		status.add_child(_icon(&"StatusWarning"))
		var untrusted: Label = _label(tr("Not trusted"), &"ErrorLabel")
		untrusted.tooltip_text = tr(WorktreeView.UNTRUSTED_TEXT)
		untrusted.mouse_filter = Control.MOUSE_FILTER_PASS
		status.add_child(untrusted)
		if row:
			var path: String = String(control.get_meta(&"path"))
			status.add_child(_small_button("Trust", func() -> void: ops.trust(path)))
		return
	if not error.is_empty():
		status.add_child(_label(tr("Not a repository"), &"ErrorLabel"))
		return
	var branch: String = String(summary["branch"])
	var branch_label: Label = _label(branch if not branch.is_empty() else tr("detached"), &"HomeBranch")
	branch_label.name = "Branch"
	status.add_child(branch_label)
	var marker: StringName = StatusMarker.of_summary(bool(summary["conflicts"]), int(summary["changes"]))
	if marker != &"":
		StatusMarker.make(marker, status).name = "Marker"
	if int(summary["ahead"]) > 0 or int(summary["behind"]) > 0:
		var counts: SyncCounts = SyncCounts.new()
		counts.name = "Counts"
		counts.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		counts.set_counts(int(summary["ahead"]), int(summary["behind"]))
		status.add_child(counts)
	var tip: PackedStringArray = PackedStringArray([_shown_path(String(control.get_meta(&"path")))])
	if int(summary["changes"]) > 0:
		tip.append(tr("%d changed files") % int(summary["changes"]) if int(summary["changes"]) != 1
				else tr("1 changed file"))
	control.tooltip_text = "\n".join(tip)


## A repository on an SSH host that couldn't be read: the error's short
## label (ssh's message as its tooltip), with Retry when the host can't be
## reached and Trust for an unknown host key on a row.
func _show_connect_error(status: HBoxContainer, error: Dictionary, row: bool) -> void:
	var label: Label = _label(HostChip.error_text(error), &"ErrorLabel")
	label.name = "Connect"
	label.tooltip_text = HostChip.error_tooltip(error)
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	status.add_child(label)
	if not row:
		return
	var host: String = String(error.get("host", ""))
	match String(error.get("class", "")):
		"unreachable":
			status.add_child(_small_button("Retry", func() -> void: Core.retry_ssh_host(host)))
		"unknown_host_key":
			var fingerprint: String = String(error.get("fingerprint", ""))
			status.add_child(_small_button("Trust", func() -> void: Core.trust_ssh_host(host, fingerprint)))


## How Home shows `path`: `user@host:/path` on an SSH host, else as is.
static func _shown_path(path: String) -> String:
	return String(Core.ssh_location(path).get("display", path))


func _on_summary(path: String) -> void:
	for control: Control in _shown.get(Paths.normalized(path), []):
		if is_instance_valid(control):
			_apply_summary(control, Core.repo_summary(path))


func _queue_summaries() -> void:
	if not _summaries_queued:
		_summaries_queued = true
		_request_summaries.call_deferred()


## Asks for the summaries of rows and cards on screen not asked for yet.
func _request_summaries() -> void:
	_summaries_queued = false
	if not is_visible_in_tree():
		return
	var view: Rect2 = _scroll.get_global_rect()
	var wanted: PackedStringArray = PackedStringArray()
	for key: String in _shown:
		if _requested.has(key):
			continue
		for control: Control in _shown[key]:
			if is_instance_valid(control) and control.is_visible_in_tree() \
					and view.intersects(control.get_global_rect()):
				_requested[key] = true
				wanted.append(String(control.get_meta(&"path")))
				break
	if not wanted.is_empty():
		Core.load_repo_summaries(wanted)


# --- Clones -----------------------------------------------------------------

func _rebuild_clones() -> void:
	for child: Node in _clones.get_children():
		_clones.remove_child(child)
		child.queue_free()
	if ops == null:
		return
	for clone: Dictionary in ops.clones():
		_clones.add_child(_clone_row(clone))
	_clones.visible = _clones.get_child_count() > 0
	var empty: bool = Core.library_rows().is_empty() and ops.clones().is_empty()
	if empty != _empty.visible:
		queue_rebuild()


func _clone_row(clone: Dictionary) -> PanelContainer:
	var job: int = int(clone["job"])
	var panel: PanelContainer = PanelContainer.new()
	panel.theme_type_variation = &"HomeCloneRow"
	var line: HBoxContainer = HBoxContainer.new()
	line.add_child(_icon(&"GitFetch"))
	var error: String = String(clone["error"])
	var title: Label = _label((tr("Cloning %s") if error.is_empty() else tr("Could not clone %s")) % String(clone["name"]), &"")
	title.tooltip_text = "%s\n%s" % [String(clone["url"]), _shown_path(String(clone["path"]))]
	title.mouse_filter = Control.MOUSE_FILTER_PASS
	line.add_child(title)
	if error.is_empty():
		var bar: ProgressBar = ProgressBar.new()
		bar.show_percentage = false
		bar.indeterminate = int(clone["percent"]) < 0
		bar.value = maxf(0.0, float(clone["percent"]))
		bar.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		bar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		line.add_child(bar)
		var text: Label = _label(String(clone["text"]), &"DimLabel")
		text.custom_minimum_size.x = float(get_theme_constant(&"clone_text_width", THEME_TYPE))
		text.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		line.add_child(text)
		line.add_child(_small_button("Cancel", func() -> void: ops.cancel_clone(job)))
	else:
		var message: Label = _label(error, &"ErrorLabel")
		message.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		message.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		message.tooltip_text = error
		message.mouse_filter = Control.MOUSE_FILTER_PASS
		line.add_child(message)
		line.add_child(_small_button("Retry", func() -> void: ops.retry_clone(job)))
		if not Core.ssh_location(String(clone["path"])).is_empty():
			line.add_child(_small_button("Open terminal", func() -> void: ops.open_clone_terminal(job)))
		line.add_child(_small_button("Dismiss", func() -> void: ops.dismiss_clone(job)))
	panel.add_child(line)
	return panel


# --- Menus and keys ---------------------------------------------------------

enum RowItem { OPEN, PIN, RENAME, RELOCATE, SHOW, TERMINAL, COPY, REMOVE, FORWARD_AGENT }


## Opens the menu of library entry `row` at screen position `at` (its top
## right corner with `from_right`, under the ⋯ button).
func show_menu(row: Dictionary, at: Vector2, from_right: bool = false) -> void:
	_menu_row = row
	_menu.fill(Menus.home_row())
	_menu.reset_size()
	_menu.position = Vector2i(at) - Vector2i(_menu.size.x if from_right else 0, 0)
	_menu.popup()


func row_menu() -> ActionMenu:
	return _menu


## The library entry the row menu was opened on.
func menu_row() -> Dictionary:
	return _menu_row


## Runs a row menu entry on the menu's row (for the `home.row_*` actions).
func run_menu_item(item: RowItem) -> void:
	if not _menu_row.is_empty():
		_on_row_menu(item, _menu_row)


func _on_row_menu(id: int, row: Dictionary) -> void:
	var path: String = String(row["path"])
	match id as RowItem:
		RowItem.OPEN:
			chosen.emit(path)
		RowItem.PIN:
			ops.set_pinned(path, not bool(row["pinned"]))
		RowItem.RENAME:
			ops.rename(path, String(row["name"]))
		RowItem.RELOCATE:
			ops.relocate(path)
		RowItem.SHOW:
			ops.show_in_file_manager(path)
		RowItem.TERMINAL:
			ops.open_terminal(path)
		RowItem.COPY:
			ops.copy_path(path)
		RowItem.REMOVE:
			ops.remove(path)
		RowItem.FORWARD_AGENT:
			var host: String = String(Core.ssh_location(path).get("host", ""))
			if not host.is_empty():
				Core.set_forward_agent(host, not Core.forward_agent(host))


## Runs entry `item` of `path`'s row menu (tests).
func run_row_item(path: String, item: RowItem) -> void:
	for row: Dictionary in Core.library_rows():
		if Paths.same(String(row["path"]), path):
			_on_row_menu(item, row)


## A right-click on a row or card opens its menu where it was clicked, a
## middle click opens it in a new tab behind Home; from the keyboard the
## Menu key or Shift+F10 and Ctrl+Enter do the same, Delete removes it from
## the list and Up on the first row goes back to the filter.
func _on_row_input(event: InputEvent, control: Control, row: Dictionary) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_RIGHT:
		show_menu(row, control.get_screen_position() + mouse.position)
		control.accept_event()
	elif mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_MIDDLE:
		chosen_in_background.emit(String(row["path"]))
		control.accept_event()
	elif ListKeys.is_menu(event):
		show_menu(row, control.get_screen_position() + Vector2(0.0, control.size.y))
		control.accept_event()
	elif ListKeys.is_delete(event):
		control.accept_event()
		_on_row_menu(RowItem.REMOVE, row)
	elif _is_ctrl_enter(event):
		chosen_in_background.emit(String(row["path"]))
		control.accept_event()
	elif event.is_action_pressed("ui_up", false, true) and control.get_parent() == _list \
			and not _order.is_empty() and Paths.same(String(row["path"]), _order[0]):
		_filter.focus_text()
		control.accept_event()


static func _is_ctrl_enter(event: InputEvent) -> bool:
	var key: InputEventKey = event as InputEventKey
	return key != null and key.pressed and not key.echo and key.keycode in [KEY_ENTER, KEY_KP_ENTER] \
			and key.is_command_or_control_pressed() and not key.shift_pressed and not key.alt_pressed


func _choose_first() -> void:
	if not _order.is_empty():
		chosen.emit(_order[0])


func _focus_row(index: int) -> void:
	if index < _order.size():
		var row: Control = row_for(_order[index])
		if row != null:
			row.grab_focus()


# --- Helpers ----------------------------------------------------------------

func _label(text: String, variation: StringName) -> Label:
	var label: Label = Label.new()
	label.text = text
	label.theme_type_variation = variation
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	return label


func _icon(icon_name: StringName) -> TextureRect:
	var picture: TextureRect = TextureRect.new()
	var side: float = float(get_theme_constant(&"icon_size", THEME_TYPE))
	picture.custom_minimum_size = Vector2(side, side)
	picture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	picture.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	picture.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if icon_name != &"":
		picture.texture = AppTheme.icon(icon_name)
	return picture


func _small_button(text: String, pressed: Callable) -> Button:
	var button: Button = Button.new()
	button.text = tr(text)
	button.theme_type_variation = &"ToolbarButton"
	button.focus_mode = Control.FOCUS_NONE
	button.pressed.connect(pressed)
	return button


## "2 min ago", "yesterday"… for a unix time (-1: never).
static func _ago(when: int) -> String:
	if when < 0:
		return TranslationServer.translate("Never opened")
	var seconds: int = maxi(0, int(Time.get_unix_time_from_system()) - when)
	if seconds < 60:
		return TranslationServer.translate("Just now")
	if seconds < 3600:
		return TranslationServer.translate("%d min ago") % floori(seconds / 60.0)
	if seconds < 86400:
		return TranslationServer.translate("%d h ago") % floori(seconds / 3600.0)
	var days: int = floori(seconds / 86400.0)
	if days == 1:
		return TranslationServer.translate("Yesterday")
	if days < 30:
		return TranslationServer.translate("%d days ago") % days
	return Time.get_date_string_from_unix_time(when)


## As many card columns as fit `card_width` wide cards; the cards stretch to
## share the rest, so a full Recent covers the width.
## The width comes from the scroll container, less the scroll bar and a gap
## when it shows: the content's own width cannot shrink below the cards.
func _fit_cards() -> void:
	var bar: VScrollBar = _scroll.get_v_scroll_bar()
	# The scroll container already keeps its bar's width free; add a gap.
	var clear: int = get_theme_constant(&"scrollbar_gap", THEME_TYPE) if bar.visible else 0
	_scroll_box.add_theme_constant_override(&"margin_right", clear)
	var gap: float = float(_recent.get_theme_constant(&"h_separation"))
	var card: float = float(get_theme_constant(&"card_width", THEME_TYPE))
	var room: float = _scroll.size.x - (bar.size.x if bar.visible else 0.0) - float(clear)
	var fit: int = maxi(1, floori((room + gap) / (card + gap)))
	if _recent.columns != fit:
		_recent.columns = fit
	# The Views sit above the list, as wide as the page's column (the list
	# may be hidden: an empty library).
	var column: Control = _view_tiles.get_parent_control()
	var views_fit: int = maxi(1, floori((column.size.x + gap) / (card + gap))) if column != null else fit
	if _view_tiles.columns != views_fit:
		_view_tiles.columns = views_fit


## Keeps the content at a readable width in wide windows.
func _fit_width() -> void:
	var room: float = size.x
	var widest: float = float(get_theme_constant(&"max_width", THEME_TYPE))
	var side: int = maxi(get_theme_constant(&"margin", THEME_TYPE), int((room - widest) / 2.0))
	_body.add_theme_constant_override(&"margin_left", side)
	_body.add_theme_constant_override(&"margin_right", side)


## Labels, choices and the empty state's buttons (call again once the
## actions are registered).
func refresh_texts() -> void:
	_filter.placeholder = tr("Filter repositories")
	_add.text = tr("Add")
	_views_title.text = tr("Views")
	_build_views()
	_recent_title.text = tr("Recent")
	var sort_labels: PackedStringArray = PackedStringArray([tr("Sort: Name"), tr("Sort: Last opened"), tr("Sort: Path")])
	var group_labels: PackedStringArray = PackedStringArray([tr("No groups"), tr("Group by folder")])
	for pair: Array in [[_sort_choice, sort_labels, int(_sort)], [_group_choice, group_labels, int(_group)]]:
		var choice: OptionButton = pair[0]
		choice.clear()
		for text: String in pair[1]:
			choice.add_item(text)
		choice.select(int(pair[2]))
	_empty.set_logo(AppTheme.logo())
	_empty.show_state("No repositories yet",
			"Clone one, add a folder you already have, or create a new one. You can also drop a folder here.", [
		{"id": &"repo.clone"},
		{"id": &"repo.add_existing"},
		{"id": &"repo.create"},
		{"id": &"repo.scan"},
	])
	var first: Button = _empty.first_button()
	if first != null:
		first.theme_type_variation = &"PrimarySuggestionButton"
