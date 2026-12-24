extends SmokeTest

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var path: String = fixtures.path_join("repo-4")
	var page: RepoTab = main.open_repo(path)
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	var session: RepoSession = page.session
	var list: CommitList = history.commit_list()
	expect(await wait_until(func() -> bool: return list.row_count() == 3 and bool(session.history_info().get("ready", false))), "current history and tracking load")
	expect(not bool(session.history_info().get("all_branches", true)), "current branch is the default")
	var head: String = String(session.status()["oid"])
	expect(await wait_until(func() -> bool: return history.details().commit_oid() == head), "HEAD is selected initially")
	expect(list.draws_unfocused_cursor, "initial and user selections use the same cursor styling")
	expect(list.is_selected(list.cursor), "the initial commit gets the full selection, not only the outline")
	list.reload_matches()
	expect_eq(String(history.selected_commit().get("subject", "")), "Improve app", "commit actions keep metadata before the next draw")
	expect(history.find_child("ListHeader", true, false) == null, "there is no header row above the list")
	expect(history.status_text().is_empty(), "the search field counts nothing without a search")
	expect(bool(session.graph_rows(0, 1)[0]["outgoing"]), "HEAD has an outgoing marker")
	expect(not bool(session.graph_rows(1, 1)[0]["outgoing"]), "the published ancestor has no outgoing marker")
	expect(history.details().find_child("Outgoing", true, false) == null, "the details have no outgoing line")
	expect(history.find_child("GoToHead", true, false) == null, "there is no current-commit button")
	expect(history.find_child("Tracking", true, false) == null, "there is no tracking row")
	var options: OptionsPopover = history.options_popover()
	expect_eq(options.ids(), PackedStringArray(["show", "scope", "rows", "graph"]),
			"the options are Show, branches, rows and the graph")
	var show: SegmentedControl = options.control("show") as SegmentedControl
	expect_eq(show.ids(), PackedStringArray(["all", "matches"]), "Show: All | Matches")
	var scope: SegmentedControl = options.control("scope") as SegmentedControl
	expect_eq(scope.ids(), PackedStringArray(["current", "all"]), "branches: Current | All")
	expect_eq(scope.choice_button("current").text, "Current", "the first choice is current")
	expect(scope.choice_button("all").tooltip_text.begins_with("Every branch"), "its tooltip says what it shows")
	expect(options.control("rows") is SegmentedControl, "rows: Compact | Detailed")
	expect(options.control("graph") is ToggleChip, "the graph is a chip")
	expect_eq(options.value("scope"), "current", "only current branch is selected")
	expect(history.scope_button().get_parent() == history.search_field().get_node("%Buttons"), "scope is inside the filter field")
	expect_eq(history.scope_button().theme_type_variation, &"FilterFieldOptions", "scope uses the Changes filter options button style")
	expect(history.scope_button().tooltip_text.contains("main"), "the scope tooltip names the branch")
	var jump: ActionRegistry.Action = Actions.get_action(&"history.go_to_current_commit")
	expect_eq(jump.label, "Go to current commit", "the action uses the new name")
	expect(jump.hidden, "the action is keyboard-only, not listed in the palette")
	expect_eq(Actions.shortcut_label(jump.id), "F", "F is the default current-commit shortcut")

	session.fetch()
	expect(await wait_until(func() -> bool: return int(session.badge().get("behind", 0)) == 1), "fixture fetch sees incoming history")
	expect(await wait_until(func() -> bool: return list.row_count() == 3 and not history.details().commit_oid().is_empty()), "incoming commits stay outside current history")
	list.select_only(2)
	var selected: String = list.hash_at(2)
	_pick_scope(history, 1)
	expect(await wait_until(func() -> bool: return list.row_count() == 4 and list.hash_at(list.cursor) == selected), "the popover loads all refs and preserves selection by hash")
	expect_eq(options.value("scope"), "all", "the popover shows all branches")
	expect(not history.scope_button().button_pressed, "the branch scope is not counted as a filter")
	expect_eq(history.search_field().options_badge().count, 0, "no count for the scope")
	expect(history.scope_button().tooltip_text.begins_with("All branches"), "the tooltip names the scope")
	expect_eq(String(session.status()["oid"]), head, "changing history does not check out anything")
	expect_eq(int(Core.repo_ui_state(session.repo_path()).get("history_all_branches", 0)), 1, "scope is persisted for this worktree")
	history.search_field().set_text("Remote change")
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1"), "all-ref search finds the remote-only commit")
	var remote: String = list.hash_at(list.cursor)
	expect(remote != head, "the remote commit is selected")
	expect(not bool(session.graph_rows(list.cursor, 1)[0]["outgoing"]), "remote-only commits are not outgoing")
	await _check_other_branches(history, page, remote)
	list.grab_focus()
	press("F")
	expect(await wait_until(func() -> bool: return list.hash_at(list.cursor) == head), "F selects the current commit")
	expect_eq(history.search_field().text(), "Remote change", "F preserves search")
	var jumps: Array[int] = [0]
	var count_jump: Callable = func(id: StringName) -> void:
		if id == jump.id:
			jumps[0] += 1
	Actions.action_ran.connect(count_jump)
	history.search_field().focus_text()
	expect(not Actions.is_enabled(jump.id), "the shortcut is disabled in text fields")
	type_text("f")
	await get_tree().process_frame
	expect_eq(history.search_field().text(), "f", "f still types normally in search")
	expect_eq(jumps[0], 0, "typing f does not run navigation")
	Actions.action_ran.disconnect(count_jump)
	history.search_field().set_text("Remote change")
	expect(await wait_until(func() -> bool: return history.status_text() == "1/1"), "search can be restored")
	list.grab_focus()
	press("F")
	expect(await wait_until(func() -> bool: return list.hash_at(list.cursor) == head), "F works again after leaving search")

	_pick_scope(history, 0)
	expect(await wait_until(func() -> bool: return list.row_count() == 3 and history.status_text() == "No matches"), "search reruns within the current branch")
	expect_eq(list.hash_at(list.cursor), head, "HEAD remains selected after scope change")
	history.search_field().set_text("")
	Actions.run_action(&"history.all_branches")
	expect(await wait_until(func() -> bool: return list.row_count() == 4), "the palette action also changes scope")
	var remote_row: int = session.graph_find_commit(remote)
	list.select_only(remote_row)
	Actions.run_action(&"history.current_branch")
	expect(await wait_until(func() -> bool: return list.row_count() == 3 and list.hash_at(list.cursor) == head), "a commit outside the new scope falls back to HEAD")
	Actions.run_action(&"history.all_branches")
	expect(await wait_until(func() -> bool: return list.row_count() == 4), "all scope is ready for reopen")
	main.close_tab(0)
	await get_tree().process_frame
	page = main.open_repo(path)
	page.show_view(WorktreeView.View.HISTORY)
	history = page.history()
	expect(await wait_until(func() -> bool: return history.commit_list().row_count() == 4), "reopening restores the saved scope")
	expect(bool(page.session.history_info().get("all_branches", false)), "restored scope is all branches")
	# Push is refused until the reopened tab has read its refs.
	expect(await wait_until(func() -> bool: return page.session.can_push()), "the reopened tab can push")
	expect(page.session.push(true) >= 0, "the push starts")
	var pushed: bool = await wait_until(func() -> bool: return bool(page.session.history_info().get("ready", false)) and int(page.session.history_info().get("outgoing", -1)) == 0)
	expect(pushed, "nothing is outgoing after the push (history_info=%s)" % [page.session.history_info()])
	expect(not bool(page.session.graph_rows(0, 1)[0]["outgoing"]), "HEAD loses its outgoing marker")

	var linked: RepoTab = main.open_repo(fixtures.path_join("repo-4-feature"))
	linked.show_view(WorktreeView.View.HISTORY)
	var local: HistoryView = linked.history()
	expect(await wait_until(func() -> bool: return bool(linked.session.history_info().get("ready", false)) and local.commit_list().row_count() == 2), "the linked worktree has its own current-branch scope")
	expect(not bool(linked.session.history_info().get("all_branches", true)), "scope is independent between worktrees")
	expect_eq(int(linked.session.history_info().get("outgoing", -1)), 0, "an unpublished branch whose commits are all on a remote has nothing outgoing")
	for row: Dictionary in linked.session.graph_rows(0, 2):
		expect(not bool(row["outgoing"]), "commits already on a remote are not outgoing")
	linked.show_view(WorktreeView.View.CHANGES)
	expect(not Actions.is_enabled(jump.id), "F does not navigate outside History")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## The icon of a commit the current branch lacks: its branches in the
## tooltip, the popover on a click, the branch's menu on a right-click.
func _check_other_branches(history: HistoryView, page: RepoTab, remote: String) -> void:
	var list: CommitList = history.commit_list()
	var row: int = page.session.graph_find_commit(remote)
	expect(await wait_until(func() -> bool: return int(list.row_data(row).get("other_refs", 0)) == 1), "the remote-only commit is on one other branch")
	for other: int in list.row_count():
		if other != row:
			expect_eq(int(list.row_data(other)["other_refs"]), 0, "the current branch's commits have no icon")
	expect(await wait_until(func() -> bool: return list.others_rect(row).has_area()), "its row draws the icon")
	var at: Vector2 = list.others_rect(row).get_center()
	expect_eq(list.get_tooltip(at), "origin/main", "hovering it names the branch")
	expect(not list.more_at(row, at) and list.label_at(row, at).is_empty(), "it is no label: dragging it drags the commit")
	var asked: Array[Dictionary] = []
	var on_menu: Callable = func(label: Dictionary, _at: Vector2, _over: Window) -> void: asked.append(label)
	history.label_menu_requested.connect(on_menu)
	_click(list, at, MOUSE_BUTTON_LEFT)
	expect(history.refs_popover().visible, "a click lists its branches")
	expect_eq(history.refs_popover().names(), PackedStringArray(["origin/main"]), "the one it is on")
	history.refs_popover().hide()
	expect(asked.is_empty(), "without its menu")
	_click(list, at, MOUSE_BUTTON_RIGHT)
	expect(asked.size() == 1 and String(asked[0]["name"]) == "refs/remotes/origin/main", "a right-click opens its menu: %s" % [asked])
	page.close_menu()
	history.label_menu_requested.disconnect(on_menu)
	list.set_compact(true)
	expect(await wait_until(func() -> bool: return list.others_rect(row).has_area() and list.others_rect(row).end.x < list.size.x * 0.5),
			"a compact row has it before the subject")
	list.set_compact(false)
	Actions.run_action(&"history.show_matches")
	expect(await wait_until(func() -> bool: return list.row_count() == 1 and int(list.row_data(0).get("other_refs", 0)) == 1),
			"the list of matches alone has it too")
	Actions.run_action(&"history.show_all")
	expect(await wait_until(func() -> bool: return list.row_count() == 4 and history.status_text() == "1/1"), "every commit is back")


func _click(list: CommitList, at: Vector2, button: MouseButton) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = button
		event.position = at
		event.global_position = list.get_global_transform() * at
		event.pressed = pressed
		list._gui_input(event)


func _pick_scope(history: HistoryView, id: int) -> void:
	history.scope_button().pressed.emit()
	var options: OptionsPopover = history.options_popover()
	expect(options.visible, "the options button opens the popover")
	var scope: SegmentedControl = options.control("scope") as SegmentedControl
	scope.choice_button("all" if id == 1 else "current").pressed.emit()
	options.hide()
