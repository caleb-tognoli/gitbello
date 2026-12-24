class_name Home
extends PanelContainer
## The Home page (UX.md Home): find, open and add repositories. Shown when
## no tab is open and in the Home tab. A filter (focused when Home shows),
## the Add menu and one grid of cards (`HomeCard`): running and failed clones,
## then the library's repositories, pinned ones first, sorted and optionally
## grouped by folder. Status (branch, changes, commits to push and pull, then
## the linked worktrees) is read only for cards on screen.

## The user chose repository `path` (a click or Enter).
signal chosen(path: String)
## The user middle-clicked repository `path`: open it in a tab of its own and
## stay on Home.
signal chosen_in_background(path: String)
## A linked worktree of repository `path` was chosen (a
## `Core.home_worktrees` entry): open the repository on it.
signal worktree_chosen(path: String, worktree: Dictionary)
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
		ops.clones_changed.connect(_update_clones)
		queue_rebuild()
## `func(path: String) -> bool`: whether a tab shows repository `path`.
var is_open: Callable = Callable()

var _sort: Sort = Sort.OPENED
var _group: Group = Group.NONE
## Collapsed folder groups, by folder.
var _collapsed: Dictionary[String, bool] = {}
## Paths whose summary was asked for since Home last showed.
var _requested: Dictionary[String, bool] = {}
## The repositories' cards by path, to update when a summary arrives.
var _shown: Dictionary[String, HomeCard] = {}
## The clones' cards by job.
var _clone_cards: Dictionary[int, HomeCard] = {}
## Repositories in the order of their cards (what the arrows and Enter move
## over), by path.
var _order: PackedStringArray = PackedStringArray()
var _rebuild_queued: bool = false
var _summaries_queued: bool = false

var _filter: FilterField = preload("res://ui/filter_field/filter_field.tscn").instantiate() as FilterField
var _add: Button = Button.new()
## The app's own pages with a tile (`TabPage.tile`), in registration order.
var _views: Array[TabPage] = []
var _views_title: Label = Label.new()
## View tiles, as many columns as the cards below.
var _view_tiles: GridContainer = GridContainer.new()
var _add_menu: ActionMenu = ActionMenu.new()
var _scroll: ScrollContainer = ScrollContainer.new()
## The scrolled content, kept clear of the scroll bar by `_fit_cards`.
var _scroll_box: MarginContainer = MarginContainer.new()
var _content: VBoxContainer = VBoxContainer.new()
var _title: Label = Label.new()
var _sort_choice: OptionButton = OptionButton.new()
var _group_choice: OptionButton = OptionButton.new()
## The header's ⋯: what acts on the whole list.
var _list_more: Button = Button.new()
var _list_menu: ActionMenu = ActionMenu.new()
## The first grid, then each folder's header and grid.
var _list: VBoxContainer = VBoxContainer.new()
## Columns of cards that fit, stretched to the full width.
var _columns: int = 1
## Instead of the list when the filter matches no repository.
var _no_match: EmptyState = EmptyState.create_compact()
## A card's linked worktrees.
var _worktrees: HomeWorktreesPopover = HomeWorktreesPopover.new()
## The context menu of cards (right-click or ⋯), for `_menu_row`.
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
	# Cards reached with the arrows scroll into view.
	_scroll.follow_focus = true
	_scroll.get_v_scroll_bar().value_changed.connect(func(_value: float) -> void: _queue_summaries())
	_scroll.resized.connect(_queue_summaries)
	_content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_content.theme_type_variation = &"HomeColumn"
	_scroll.resized.connect(_fit_cards)
	_scroll.get_v_scroll_bar().visibility_changed.connect(_fit_cards)
	var all_row: HBoxContainer = HBoxContainer.new()
	_title.theme_type_variation = &"HomeSection"
	_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	all_row.add_child(_title)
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
	_list_more.icon = AppTheme.icon(&"More")
	_list_more.theme_type_variation = &"ToolbarButton"
	_list_more.pressed.connect(open_list_menu)
	_list_menu.origin = _list_more
	all_row.add_child(_list_more)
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
	add_child(_list_menu)
	add_child(_worktrees)
	_worktrees.chosen.connect(func(path: String, worktree: Dictionary) -> void: worktree_chosen.emit(path, worktree))

	var saved: Dictionary = Core.repo_ui_state(STATE_KEY)
	_sort = clampi(int(saved.get("sort", Sort.OPENED)), 0, Sort.size() - 1) as Sort
	_group = clampi(int(saved.get("group", Group.NONE)), 0, Group.size() - 1) as Group
	Core.library_changed.connect(func(_error: String) -> void: queue_rebuild())
	Core.repo_summary_ready.connect(_on_summary)
	Core.home_worktrees_changed.connect(_on_worktrees)
	resized.connect(_fit_width)
	Core.set_home_shown(is_visible_in_tree())
	visibility_changed.connect(func() -> void:
		Core.set_home_shown(is_visible_in_tree())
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


## Paths of the repositories listed now, in order (tests).
func listed() -> PackedStringArray:
	return _order


## Scrolls `path`'s card into view (its summary is read then).
func show_row(path: String) -> void:
	var row: Control = row_for(path)
	if row != null:
		_scroll.ensure_control_visible(row)
		_queue_summaries()


## The card of `path`, or null.
func row_for(path: String) -> HomeCard:
	return _shown.get(Paths.normalized(path), null)


## The card of clone `job`, or null (tests).
func clone_card(job: int) -> HomeCard:
	return _clone_cards.get(job, null)


## Opens the list's ⋯ menu under its button.
func open_list_menu() -> void:
	_list_menu.fill([&"repo.cleanup_library"])
	_list_menu.reset_size()
	_list_menu.open_at(_list_more.get_screen_position()
			+ Vector2(_list_more.size.x - float(_list_menu.size.x), _list_more.size.y))


## The list's ⋯ menu (tests and visual scripts).
func list_menu() -> ActionMenu:
	return _list_menu


## Lists `path`'s linked worktrees under its card's third line.
func open_worktrees(path: String) -> void:
	var card: HomeCard = row_for(path)
	if card != null and card.worktrees_button() != null:
		_worktrees.open_below(card.worktrees_button(), card.path)


func worktrees_popover() -> HomeWorktreesPopover:
	return _worktrees


## The list's scroll container (tests).
func scroll_container() -> ScrollContainer:
	return _scroll


func empty_state() -> EmptyState:
	return _empty


func set_sort(sort: Sort) -> void:
	_sort_choice.select(sort)
	_sort_choice.item_selected.emit(sort)


func set_group(group: Group) -> void:
	_group_choice.select(group)
	_group_choice.item_selected.emit(group)


## Rebuilds every card from the library (cheap: the library is small).
func rebuild() -> void:
	_rebuild_queued = false
	if not is_node_ready():
		return
	var focused: HomeCard = (get_viewport().gui_get_focus_owner() if is_inside_tree() else null) as HomeCard
	if focused == null or not is_ancestor_of(focused):
		_rebuild_cards()
		return
	# The focused card keeps the focus; when it is gone, the one that took its
	# place gets it.
	var path: String = focused.path
	var quiet: bool = not focused.has_focus(true)
	var index: int = maxi(_index_of(path), 0)
	_rebuild_cards()
	var target: HomeCard = row_for(path)
	if target == null and not _order.is_empty():
		target = row_for(_order[mini(index, _order.size() - 1)])
	if target != null and target.is_visible_in_tree():
		target.grab_focus(quiet)


func _rebuild_cards() -> void:
	for child: Node in _list.get_children():
		_list.remove_child(child)
		child.queue_free()
	_shown.clear()
	_clone_cards.clear()
	_order.clear()
	var rows: Array[Dictionary] = Core.library_rows()
	var clones: Array[Dictionary] = []
	if ops != null:
		clones = ops.clones()
	_empty.visible = rows.is_empty() and ops != null and clones.is_empty()
	_scroll.visible = not _empty.visible
	if _empty.visible:
		return
	var query: String = _filter.text().strip_edges().to_lower()
	var matches: Array[Dictionary] = rows.filter(func(row: Dictionary) -> bool:
		return query.is_empty() or String(row["name"]).to_lower().contains(query) \
				or String(row["path"]).to_lower().replace("\\", "/").contains(query.replace("\\", "/")))
	_sort_rows(matches)
	_title.text = tr("Repositories (%d)") % rows.size() if query.is_empty() \
			else tr("%d of %d repositories") % [matches.size(), rows.size()]
	_no_match.visible = matches.is_empty() and not rows.is_empty()
	var titles: Dictionary[String, String] = _titles(rows)
	var pinned: Array[Dictionary] = matches.filter(func(r: Dictionary) -> bool: return bool(r["pinned"]))
	var others: Array[Dictionary] = matches.filter(func(r: Dictionary) -> bool: return not bool(r["pinned"]))
	var grouped: bool = _group == Group.FOLDER and query.is_empty()
	var first: Array[Dictionary] = pinned if grouped else pinned + others
	if not clones.is_empty() or not first.is_empty():
		var grid: GridContainer = _add_grid()
		for clone: Dictionary in clones:
			_add_clone(grid, clone)
		for row: Dictionary in first:
			_add_card(grid, row, titles)
	if grouped:
		_add_folders(others, titles)
	_queue_summaries()


## A header and a grid per folder, by folder name.
func _add_folders(rows: Array[Dictionary], titles: Dictionary[String, String]) -> void:
	var folders: Dictionary[String, Array] = {}
	for row: Dictionary in rows:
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
			var grid: GridContainer = _add_grid()
			for row: Dictionary in folders[folder]:
				_add_card(grid, row, titles)


## What each repository is called, by path: the name given to it, else its
## folder's, with parent folders when another one here (or on the same SSH
## host: the chip tells hosts apart) has the same.
static func _titles(rows: Array[Dictionary]) -> Dictionary[String, String]:
	var out: Dictionary[String, String] = {}
	var by_host: Dictionary[String, PackedStringArray] = {}
	for row: Dictionary in rows:
		var path: String = String(row["path"])
		if not String(row["display_name"]).is_empty():
			out[path] = String(row["display_name"])
			continue
		var host: String = String(Core.ssh_location(path).get("host", ""))
		if not by_host.has(host):
			by_host[host] = PackedStringArray()
		by_host[host].append(path)
	for host: String in by_host:
		var labels: PackedStringArray = Paths.short_labels(by_host[host])
		for i: int in labels.size():
			out[by_host[host][i]] = labels[i]
	return out


func _sort_rows(rows: Array[Dictionary]) -> void:
	match _sort:
		Sort.NAME:
			rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
				return String(a["name"]).naturalnocasecmp_to(String(b["name"])) < 0)
		Sort.OPENED:
			rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
				if int(a["last_opened_at"]) != int(b["last_opened_at"]):
					return int(a["last_opened_at"]) > int(b["last_opened_at"])
				return String(a["name"]).naturalnocasecmp_to(String(b["name"])) < 0)
		Sort.PATH:
			rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
				return String(a["path"]).naturalnocasecmp_to(String(b["path"])) < 0)


## Rebuilds once, at the end of the frame (after the library or the tabs changed).
func queue_rebuild() -> void:
	if not _rebuild_queued:
		_rebuild_queued = true
		rebuild.call_deferred()


# --- Cards ------------------------------------------------------------------

func _add_grid() -> GridContainer:
	var grid: GridContainer = GridContainer.new()
	grid.theme_type_variation = &"HomeCards"
	grid.columns = _columns
	_list.add_child(grid)
	return grid


func _add_card(grid: GridContainer, row: Dictionary, titles: Dictionary[String, String]) -> void:
	var path: String = String(row["path"])
	var card: HomeCard = HomeCard.new()
	card.ops = ops
	# In the tree first: what it shows is sized with the theme.
	grid.add_child(card)
	card.show_repo(row, titles[path], is_open.is_valid() and bool(is_open.call(path)))
	card.pressed.connect(func() -> void: chosen.emit(path))
	card.gui_input.connect(_on_card_input.bind(card, row))
	card.menu_requested.connect(func(at: Vector2) -> void: show_menu(row, at, true))
	card.worktrees_requested.connect(func() -> void: open_worktrees(path))
	_shown[Paths.normalized(path)] = card
	_order.append(path)
	card.show_summary(Core.repo_summary(path), Core.home_worktrees(path))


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


func _on_summary(path: String) -> void:
	var card: HomeCard = row_for(path)
	if card != null:
		card.show_summary(Core.repo_summary(path), Core.home_worktrees(path))


## A repository's linked worktrees were listed, or one of them was read.
func _on_worktrees(path: String) -> void:
	_on_summary(path)
	if Paths.same(_worktrees.repo, path):
		_worktrees.refresh()


func _queue_summaries() -> void:
	if not _summaries_queued:
		_summaries_queued = true
		_request_summaries.call_deferred()


## Asks for the summaries of cards on screen not asked for yet.
func _request_summaries() -> void:
	_summaries_queued = false
	if not is_visible_in_tree():
		return
	var view: Rect2 = _scroll.get_global_rect()
	var wanted: PackedStringArray = PackedStringArray()
	for key: String in _shown:
		var card: HomeCard = _shown[key]
		if not _requested.has(key) and view.intersects(card.get_global_rect()):
			_requested[key] = true
			wanted.append(card.path)
	if not wanted.is_empty():
		Core.load_repo_summaries(wanted)


# --- Clones -----------------------------------------------------------------

func _add_clone(grid: GridContainer, clone: Dictionary) -> void:
	var card: HomeCard = HomeCard.new()
	card.ops = ops
	grid.add_child(card)
	card.show_clone(clone)
	_clone_cards[card.job] = card


## Moves the clones' progress on; one that started, failed or ended rebuilds
## the cards.
func _update_clones() -> void:
	var clones: Array[Dictionary] = ops.clones()
	var same: bool = clones.size() == _clone_cards.size()
	for clone: Dictionary in clones:
		var card: HomeCard = clone_card(int(clone["job"]))
		if card == null or card.is_cloning() != String(clone["error"]).is_empty():
			same = false
	if not same:
		rebuild()
		return
	for clone: Dictionary in clones:
		clone_card(int(clone["job"])).show_clone_progress(clone)


# --- Menus and keys ---------------------------------------------------------

enum RowItem { OPEN, PIN, RENAME, RELOCATE, SHOW, TERMINAL, COPY, REMOVE, FORWARD_AGENT, WORKTREES }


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
		RowItem.WORKTREES:
			open_worktrees(path)


## Runs entry `item` of `path`'s row menu (tests).
func run_row_item(path: String, item: RowItem) -> void:
	for row: Dictionary in Core.library_rows():
		if Paths.same(String(row["path"]), path):
			_on_row_menu(item, row)


## A right-click on a card opens its menu where it was clicked, a middle
## click opens it in a new tab behind Home; from the keyboard the Menu key or
## Shift+F10 and Ctrl+Enter do the same, Delete removes it from the list, and
## the arrows move over the cards: ←→ in their order, ↑↓ to the nearest card
## above or below, ↑ in the top row back to the filter.
func _on_card_input(event: InputEvent, card: HomeCard, row: Dictionary) -> void:
	var mouse: InputEventMouseButton = event as InputEventMouseButton
	if mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_RIGHT:
		show_menu(row, card.get_screen_position() + mouse.position)
	elif mouse != null and mouse.pressed and mouse.button_index == MOUSE_BUTTON_MIDDLE:
		chosen_in_background.emit(card.path)
	elif ListKeys.is_menu(event):
		show_menu(row, card.get_screen_position() + Vector2(0.0, card.size.y))
	elif ListKeys.is_delete(event):
		_on_row_menu(RowItem.REMOVE, row)
	elif _is_ctrl_enter(event):
		chosen_in_background.emit(card.path)
	elif event.is_action_pressed("ui_left", true, true):
		_focus_row(_index_of(card.path) - 1)
	elif event.is_action_pressed("ui_right", true, true):
		_focus_row(_index_of(card.path) + 1)
	elif event.is_action_pressed("ui_up", true, true):
		var above: HomeCard = _card_beside(card, -1.0)
		if above != null:
			above.grab_focus()
		else:
			_filter.focus_text()
	elif event.is_action_pressed("ui_down", true, true):
		var below: HomeCard = _card_beside(card, 1.0)
		if below != null:
			below.grab_focus()
	else:
		return
	card.accept_event()


## The card in the next row of cards below (`way` 1) or above (-1) `card`,
## the nearest to its column; null past the last row.
func _card_beside(card: HomeCard, way: float) -> HomeCard:
	var from: Vector2 = card.global_position
	var best: HomeCard = null
	var best_offset: Vector2 = Vector2.INF
	for key: String in _shown:
		var offset: Vector2 = _shown[key].global_position - from
		offset = Vector2(absf(offset.x), offset.y * way)
		if offset.y < 1.0:
			continue
		if offset.y < best_offset.y - 1.0 or (offset.y < best_offset.y + 1.0 and offset.x < best_offset.x):
			best = _shown[key]
			best_offset = offset
	return best


func _index_of(path: String) -> int:
	for i: int in _order.size():
		if Paths.same(_order[i], path):
			return i
	return -1


static func _is_ctrl_enter(event: InputEvent) -> bool:
	var key: InputEventKey = event as InputEventKey
	return key != null and key.pressed and not key.echo and key.keycode in [KEY_ENTER, KEY_KP_ENTER] \
			and key.is_command_or_control_pressed() and not key.shift_pressed and not key.alt_pressed


func _choose_first() -> void:
	if not _order.is_empty():
		chosen.emit(_order[0])


func _focus_row(index: int) -> void:
	if index < 0 or index >= _order.size():
		return
	var card: HomeCard = row_for(_order[index])
	if card != null:
		card.grab_focus()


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


## As many card columns as fit `card_width` wide cards; the cards stretch to
## share the rest, so a full row covers the width.
## The width comes from the scroll container, less the scroll bar and a gap
## when it shows: the content's own width cannot shrink below the cards.
func _fit_cards() -> void:
	var bar: VScrollBar = _scroll.get_v_scroll_bar()
	# The scroll container already keeps its bar's width free; add a gap.
	var clear: int = get_theme_constant(&"scrollbar_gap", THEME_TYPE) if bar.visible else 0
	_scroll_box.add_theme_constant_override(&"margin_right", clear)
	var gap: float = float(_view_tiles.get_theme_constant(&"h_separation"))
	var card: float = float(get_theme_constant(&"card_width", THEME_TYPE))
	var room: float = _scroll.size.x - (bar.size.x if bar.visible else 0.0) - float(clear)
	_columns = maxi(1, floori((room + gap) / (card + gap)))
	for child: Node in _list.get_children():
		if child is GridContainer:
			(child as GridContainer).columns = _columns
	# The Views sit above the list, as wide as the page's column (the list
	# may be hidden: an empty library).
	var column: Control = _view_tiles.get_parent_control()
	if column != null:
		_view_tiles.columns = maxi(1, floori((column.size.x + gap) / (card + gap)))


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
	_list_more.tooltip_text = tr("More")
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
