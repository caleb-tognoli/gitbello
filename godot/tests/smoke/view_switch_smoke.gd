extends SmokeTest
## The view switch's layout (UX.md View switch): pinned views and views
## opened on demand, the ⋯ popover's rows, eyes, keys and moves, Pin view
## and Close view, empty Compare and File history, dragging tabs, Alt+number
## over the shown tabs and the start view (read-only on repo-2).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const CHANGES: WorktreeView.View = WorktreeView.View.CHANGES
const HISTORY: WorktreeView.View = WorktreeView.View.HISTORY
const SHELVES: WorktreeView.View = WorktreeView.View.SHELVES
const COMPARE: WorktreeView.View = WorktreeView.View.COMPARE
const FILE: WorktreeView.View = WorktreeView.View.FILE
const SEARCH: WorktreeView.View = WorktreeView.View.SEARCH


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var tab: RepoTab = main.open_repo(fixtures.path_join("repo-2"))
	expect(await wait_until(func() -> bool: return tab.session.is_ready() and not tab.session.shelves().is_empty()),
			"the repository loads")
	var view: WorktreeView = tab.active_view()
	expect_eq(WorktreeView.pinned_views(), [CHANGES, HISTORY] as Array[WorktreeView.View],
			"Changes and History are pinned by default")
	expect(await wait_until(func() -> bool: return view.shelves_button().visible),
			"Shelves opens on its own with the repository's shelves")
	expect_eq(view.shown_views(), [CHANGES, HISTORY, SHELVES] as Array[WorktreeView.View],
			"the switch shows the pinned views, then the open ones")
	expect(not view.view_tab(HISTORY).close.visible, "a pinned view has no ×")
	expect(view.view_tab(SHELVES).close.visible, "a view opened on demand has its ×")
	expect(view.manage_button().visible and view.manage_button().get_index() == view.manage_button().get_parent()
			.get_child_count() - 1, "⋯ ends the switch")

	# The popover lists every view, pinned first, with the counts.
	expect(Actions.run_action(&"view.manage"), "Manage views… runs")
	var popover: ViewsPopover = view.views_popover()
	expect(popover != null and popover.visible, "⋯ opens the views popover")
	expect_eq(_labels(popover), PackedStringArray(["Changes", "History", "Shelves", "Compare", "File history",
			"Search"]), "the popover lists every view in the switch's order")
	expect_eq(popover.pinned_rows(), 2, "two of them pinned")
	expect(int(popover.shown_rows()[2]["count"]) > 0, "Shelves' row counts the shelves")
	expect(bool(popover.shown_rows()[2]["open"]) and not bool(popover.shown_rows()[3]["open"]),
			"the eyes say which on-demand views are in the switch")

	# Space turns Compare's eye on: its tab shows, empty, without switching.
	var list: Control = popover.list()
	for step: int in 2:
		_key(list, KEY_DOWN)
	_key(list, KEY_SPACE)
	expect(view.compare_button().visible, "the eye puts Compare in the switch")
	expect_eq(view.view, HISTORY, "without showing it")
	_key(list, KEY_ENTER)
	expect(not popover.visible, "Enter closes the popover")
	expect_eq(view.view, COMPARE, "and shows the selected view")
	expect(view.compare().blank_state().visible, "an empty Compare shows its empty state")
	expect(Actions.is_enabled(&"branch.compare"), "whose Compare with… can run")

	# Close view takes an on-demand view out of the switch.
	expect(Actions.is_enabled(&"view.close"), "Close view runs on an on-demand view")
	Actions.run_action(&"view.close")
	expect(not view.compare_button().visible, "Close view takes Compare out")
	expect_eq(view.view, HISTORY, "and returns to the view it was opened from")

	# Alt+Up twice: Compare above Shelves, then across the line (pinned).
	Actions.run_action(&"view.manage")
	list = popover.list()
	for step: int in 2:
		_key(list, KEY_DOWN)
	_key(list, KEY_UP, true)
	expect_eq(_labels(popover)[2], "Compare", "Alt+Up moves a row up")
	_key(list, KEY_UP, true)
	expect_eq(popover.pinned_rows(), 3, "and across the line it pins the view")
	expect_eq(WorktreeView.pinned_views(), [CHANGES, HISTORY, COMPARE] as Array[WorktreeView.View],
			"the layout is saved")
	expect_eq(Core.view_layout()["pinned"], PackedStringArray(["changes", "history", "compare"]),
			"in the config")
	popover.hide()
	expect(view.compare_button().visible and not view.view_tab(COMPARE).close.visible,
			"pinned, Compare is always shown, without ×")
	press("Alt+3")
	expect_eq(view.view, COMPARE, "Alt+3 shows the third tab shown")

	# A pinned Compare's Close ends the comparison and keeps the tab.
	view.open_compare(view.current_side(), "HEAD", false)
	expect(view.compare().has_comparison() and not view.compare().blank_state().visible, "a comparison opens")
	expect(Actions.run_action(&"compare.close"), "Close comparison runs")
	expect(view.compare_button().visible and view.view == COMPARE, "pinned, Compare stays")
	expect(view.compare().blank_state().visible, "with its empty state")
	expect(not Actions.is_enabled(&"view.close"), "Close view has nothing to close on an empty pinned view")

	# Pin view / Unpin view on the current view.
	expect(Actions.run_action(&"view.toggle_pin"), "Unpin view runs")
	expect(not WorktreeView.is_pinned(COMPARE), "Compare is unpinned")
	expect(view.compare_button().visible and view.view_tab(COMPARE).close.visible,
			"shown, it stays open with its ×")
	expect_eq(view.shown_views(), [CHANGES, HISTORY, COMPARE, SHELVES] as Array[WorktreeView.View],
			"after the pinned views, in the switch's order (Compare moved above Shelves)")

	# Dragging a tab moves it among its group only.
	expect(not view._can_drop_on_tab(Vector2.ZERO, {"view_tab": COMPARE}, HISTORY),
			"an open tab does not drop among the pinned ones")
	expect(view._can_drop_on_tab(Vector2.ZERO, {"view_tab": HISTORY}, CHANGES), "a pinned tab drops on another")
	view._drop_on_tab(Vector2.ZERO, {"view_tab": HISTORY}, CHANGES)
	expect_eq(view.shown_views().slice(0, 2), [HISTORY, CHANGES] as Array[WorktreeView.View],
			"dropped before Changes, History comes first")
	press("Alt+1")
	expect_eq(view.view, HISTORY, "Alt+1 follows the new order")

	# The last pinned view stays pinned.
	view.show_view(HISTORY)
	Actions.run_action(&"view.toggle_pin")
	expect_eq(WorktreeView.pinned_views(), [CHANGES] as Array[WorktreeView.View], "History unpinned")
	expect(view.history_button().visible and view.view_tab(HISTORY).close.visible,
			"shown, History stays open with its ×")
	view.show_view(CHANGES)
	expect(not Actions.is_enabled(&"view.toggle_pin"), "the last pinned view cannot be unpinned")
	Actions.run_action(&"view.manage")
	popover.list().call(&"move_row", 0, 3, false)
	expect_eq(WorktreeView.pinned_views(), [CHANGES] as Array[WorktreeView.View],
			"dragging the last pinned row below the line is refused")
	popover.hide()
	view.close_view(HISTORY)
	expect(not view.history_button().visible, "History's × takes it out")
	expect(Actions.is_enabled(&"view.history"), "View → History opens it again")
	Actions.run_action(&"view.history")
	expect(view.history_button().visible and view.view == HISTORY, "History is back, shown")

	# An empty File history: Choose file… lists files only, a pick opens one.
	view.show_view(FILE)
	expect(view.file_view().blank_state().visible, "an empty File history shows its empty state")
	expect(Actions.run_action(&"file_history.choose"), "Choose file… runs")
	var palette: CommandPalette = main.palette()
	expect(palette != null and palette.visible and palette.is_picking_file(), "the palette lists files only")
	if palette != null:
		palette.set_query("README")
		expect(await wait_until(func() -> bool:
			palette.refresh()
			return palette.visible_labels().has("README.md")), "a file matches: %s" % [palette.visible_labels()])
		palette.run_selected()
		expect(await wait_until(func() -> bool: return view.file_view().has_history()), "the pick opens its history")
		expect_eq(view.view, FILE, "in File history")
		expect(not view.file_view().blank_state().visible, "without the empty state")

	# The start view: the one saved last, pinned or not (a worktree that does
	# not show it shows its first pinned view: view_restore_smoke).
	Core.set_last_view("search")
	expect_eq(WorktreeView.start_view(), SEARCH, "an unpinned last view is where the app starts")
	Core.set_last_view("nothing")
	expect_eq(WorktreeView.start_view(), CHANGES, "an unknown one starts on the first pinned view")
	Core.set_last_view("search")
	WorktreeView.set_layout(WorktreeView.view_order(), [CHANGES, SEARCH] as Array[WorktreeView.View])
	expect_eq(WorktreeView.start_view(), SEARCH, "a pinned last view is where the app starts")
	expect(view.search_button().visible and not view.view_tab(SEARCH).close.visible, "pinned Search shows, without ×")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


func _labels(popover: ViewsPopover) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Dictionary in popover.shown_rows():
		out.append(String(row["label"]))
	return out


## Sends key `code` (with Alt) to the popover's list.
func _key(list: Control, code: Key, alt: bool = false) -> void:
	var event: InputEventKey = InputEventKey.new()
	event.keycode = code
	event.alt_pressed = alt
	event.pressed = true
	list.call(&"_gui_input", event)
