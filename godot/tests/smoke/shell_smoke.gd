extends SmokeTest
## The shell: two repositories open in tabs with
## live attention dots and worktree chips that update after changes made
## outside the app; worktrees of an open repository open as its chips; the
## menu bar, the palette, the theme, and tabs restored on launch. Uses the
## fixture repositories that `cargo xtask smoke` creates (`-- --fixtures=<dir>`);
## skipped without them.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000

var _fixtures: String = ""


func run() -> void:
	_check_recent_labels()
	_fixtures = fixtures_dir()
	if _fixtures.is_empty():
		print("shell_smoke: no --fixtures, skipped")
		return

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	expect_eq(main.tab_count(), 0, "starts with no tabs (empty test config)")

	var repos: PackedStringArray = PackedStringArray()
	for n: int in range(1, 3):
		repos.append(_fixtures.path_join("repo-%d" % n))
		main.open_repo(repos[n - 1])
	expect_eq(main.tab_count(), 2, "two tabs open")
	main.open_repo(repos[0])
	expect_eq(main.tab_count(), 2, "opening an open repo focuses its tab")

	var opened: bool = await _wait(func() -> bool:
		for i: int in main.tab_count():
			if main.page_at(i).worktrees().size() != 2 or int(main.page_at(i).session.badge().get("changed", 0)) != 2:
				return false
		return true)
	expect(opened, "every tab knows its two worktrees and 2 changed files")
	expect_eq(main.tab_bar().get_tab_title(0), "repo-1", "a tab is titled by its repository")
	expect(await _wait(func() -> bool: return main.tab_bar().marker_at(0) == StatusMarker.CHANGES),
			"a tab with changes leads with the changes dot once its jobs are done (the spinner's place)")
	expect(main.tab_bar().get_tab_icon(0) != null, "drawn in the tab's leading icon")
	expect(main.tab_bar().get_tab_button_icon(0) == null, "nothing in the trailing slot, beside the ×")
	expect_eq(main.page_at(0).marker(), StatusMarker.CHANGES, "changed files, no conflict")
	expect(main.tab_bar().get_tab_tooltip(0).contains("repo-1-feature"), "the tab's tooltip lists its worktrees")
	var card: RepoTabCard = main._tab_card(0) as RepoTabCard
	expect(card != null, "a repository tab's tooltip is its card")
	if card != null:
		var lines: PackedStringArray = card.texts()
		expect_eq(lines[0], "repo-1", "the card's title is the repository")
		expect_eq(lines.size(), 4, "title, path and a row per worktree: %s" % [lines])
		if lines.size() == 4:
			expect_eq(lines[2], "main [dot] ·  · ↑1", "the main worktree's row: branch, marker, the push pill")
			expect(lines[3].begins_with("feature"), "the linked worktree's row: %s" % lines[3])
		card.free()
	# A polled worktree (a network folder) says so under the path.
	expect_eq(main.page_at(0).session.watch_mode(), "watched", "a local fixture is watched")
	Core.force_watch_mode("remote")
	card = main._tab_card(0) as RepoTabCard
	if card != null:
		expect_eq(card.texts()[2], "Network folder", "a network folder's card says so under its path")
		var icon: TextureRect = card.get_node_or_null(^"Watch/Icon") as TextureRect
		expect(icon != null and icon.texture == AppTheme.icon(&"Globe"), "after a globe")
		card.free()
	# Back as it was, for the tests after this one.
	Core.force_watch_mode("watched")
	Core.force_watch_mode("")

	var strip: WorktreeStrip = main.page_at(0).strip()
	var chips: Array[WorktreeChip] = strip.chips()
	expect_eq(chips.size(), 2, "two worktree chips")
	if chips.size() == 2:
		expect_eq(chips[0].texts(), {"name": "main", "home": false, "marker": "dot"},
				"the main worktree's chip: its branch after a changes dot, which takes the home icon's place")
		expect_eq(chips[1].texts()["name"], "feature", "the linked chip leaves out the repository's name")
		expect(chips[0].tooltip_text.contains("2 changed files"), "the chip explains its live changed count")
		expect(chips[0].tooltip_text.contains("1 commit ahead"), "the tooltip has the live ahead count")
		var chip_tooltip: Control = chips[0]._make_custom_tooltip(chips[0].tooltip_text)
		var push_icon: bool = chip_tooltip.find_children("*", "TextureRect", true, false).any(func(node: Node) -> bool:
			return (node as TextureRect).texture == AppTheme.tintable_icon(&"GitAhead"))
		expect(push_icon, "the live ahead count has its tinted arrow")
		chip_tooltip.free()
		expect(chips[0].selected and not chips[1].selected, "the opened worktree's chip is selected")

	await get_tree().process_frame
	await get_tree().process_frame
	if chips.size() == 2:
		# A real right-click on a chip opens its menu.
		var click: InputEventMouseButton = InputEventMouseButton.new()
		click.button_index = MOUSE_BUTTON_RIGHT
		click.pressed = true
		click.position = chips[1].get_global_rect().get_center()
		click.global_position = click.position
		get_viewport().push_input(click)
		var release: InputEventMouseButton = click.duplicate() as InputEventMouseButton
		release.pressed = false
		get_viewport().push_input(release)
		var menu: PopupMenu = main.page_at(0).active_view().context_menu()
		expect(await _wait(func() -> bool: return menu.visible), "right-clicking a chip opens its menu: %s"
				% [main.page_at(0).active_view().menu_labels()])
		menu.hide()

	# A change made outside the app arrives through the watcher.
	var file: FileAccess = FileAccess.open(repos[0].path_join("from outside.txt"), FileAccess.WRITE)
	file.store_string("x")
	file.close()
	var updated: bool = await _wait(func() -> bool:
		var now: Array[WorktreeChip] = main.page_at(0).strip().chips()
		return not now.is_empty() and now[0].tooltip_text.contains("3 changed files"))
	expect(updated, "the chip updates after an outside change")

	# Worktrees: Ctrl+2 shows the second chip in the same tab; opening a
	# worktree's path shows its chip instead of a new tab.
	main.tab_bar().current_tab = 0
	expect(Actions.run_action(&"worktree.select_2"), "Ctrl+2 shows the second worktree")
	var page: RepoTab = main.page_at(0)
	expect(page.active_view().worktree_path().ends_with("repo-1-feature"), "the feature worktree shows")
	expect_eq(page.views().size(), 2, "its view was made on demand")
	expect(Actions.run_action(&"worktree.select_1"), "Ctrl+1 goes back")
	expect(page.active_view().worktree_path().ends_with("repo-1"), "the main worktree shows again")

	# A job that changes a worktree's files dims only that worktree.
	var feature: WorktreeView = page.view_for(_fixtures.path_join("repo-1-feature"))
	page.active_view()._on_job_started(-7, "checkout")
	expect(await wait_until(func() -> bool: return page.active_view().overlay().visible), "the overlay dims the panes")
	expect(not feature.overlay().visible, "the other worktree is not dimmed")
	expect(Actions.run_action(&"worktree.select_2"), "another worktree can be shown meanwhile")
	expect(Actions.run_action(&"worktree.select_1"), "and back")
	page.active_view()._on_job_ended(-7)
	expect(not page.active_view().overlay().visible, "the overlay goes when the job ends")

	# The left column's width is saved once for the app.
	var history: HistoryView = page.history()
	history.split_offset = 520
	history.drag_ended.emit()
	expect_eq(int(Core.repo_ui_state(WorktreeView.PANES_KEY).get("sidebar_width", 0)), 520, "the shared sidebar width is saved")
	for which: WorktreeView.View in [WorktreeView.View.CHANGES, WorktreeView.View.SHELVES, WorktreeView.View.HISTORY]:
		page.show_view(which)
		for frame: int in 3:
			await get_tree().process_frame
		if which == WorktreeView.View.SHELVES:
			expect(not page.changes().left_pane().is_visible_in_tree(), "Shelves has no sidebar")
			continue
		var left: Control = page.history().left_pane() if which == WorktreeView.View.HISTORY else page.changes().left_pane()
		expect_eq(roundi(left.size.x), 520, "switching views keeps the sidebar width")
	page.show_view(WorktreeView.View.CHANGES)
	page.changes().split_offset = 400
	page.changes().drag_ended.emit()
	page.show_view(WorktreeView.View.HISTORY)
	for frame: int in 3:
		await get_tree().process_frame
	expect_eq(roundi(page.history().left_pane().size.x), 400, "resizing Changes also resizes History")
	page.active_view()._restore_widths()
	expect_eq(page.history().split_offset, 400, "the common width is restored")
	await _check_shared_widths(main, page)
	main.open_repo(_fixtures.path_join("repo-2-feature"))
	expect_eq(main.tab_count(), 2, "a worktree of an open repository opens no tab")
	expect_eq(main.tab_bar().current_tab, 1, "it focuses its repository's tab")
	expect(main.current_view().worktree_path().ends_with("repo-2-feature"), "and shows that worktree")

	await _check_graph(main.page_at(0))
	main.tab_bar().current_tab = 0
	expect(await wait_until(func() -> bool: return main.current_page().session.can_push()), "repo-1 can push")
	await _check_menus(main)
	await _check_window_titles(main)

	# Reorder: move the first tab to the end.
	main.tab_bar().current_tab = 0
	main.tab_bar().move_tab(0, 1)
	main.tab_bar().current_tab = 1
	main._on_tab_rearranged(1)
	expect(main.page_at(1).repo_path().ends_with("repo-1"), "page order follows the tab bar: %s" % main.page_at(1).repo_path())
	expect(String(Core.saved_tabs()[1].get("path", "")).ends_with("repo-1"), "reordered tabs are saved: %s" % [Core.saved_tabs()])
	expect(String(Core.saved_tabs()[0].get("path", "")).ends_with("repo-2-feature"), "a tab saves its selected worktree")

	expect(Actions.run_action(&"tab.next"), "Ctrl+Tab goes to the next repository")
	main.tab_bar().current_tab = 1
	expect(Actions.run_action(&"tab.close"), "close tab action runs")
	expect_eq(main.tab_count(), 1, "one tab after closing one")
	expect_eq(Core.saved_tabs().size(), 1, "closed tab removed from saved tabs")

	expect(main.git_log().row_count() > 0, "git log panel lists commands")

	main.palette().open()
	main.palette().set_query("close tab")
	var labels: PackedStringArray = main.palette().visible_labels()
	expect(not labels.is_empty() and labels[0] == "Tabs: Close tab", "palette ranks Close tab first: %s" % [labels])
	main.palette().set_query("go to repo-2 repo-2-feature")
	labels = main.palette().visible_labels()
	expect(not labels.is_empty() and labels[0] == "Go to: repo-2 · repo-2-feature",
			"palette lists worktrees: %s" % [labels])
	main.palette().close()
	await _check_palette(main)

	# A folder that is not a repository opens a tab with an error and a toast.
	var plain: String = _fixtures.path_join("not a repo")
	DirAccess.make_dir_recursive_absolute(plain)
	var broken: RepoTab = main.open_repo(plain)
	var errored: bool = await _wait(func() -> bool: return broken.has_error() and main.toasts().toast_count() > 0)
	expect(errored, "non-repository shows an error and a toast")
	main.close_tab(main.tab_count() - 1)

	expect(Actions.run_action(&"view.theme_light"), "light theme action runs")
	expect(ThemeManager.light, "light theme applied")
	var tree_bg: StyleBoxFlat = main.git_log().get_theme_stylebox(&"panel", &"Tree") as StyleBoxFlat
	expect(tree_bg != null and tree_bg.bg_color.get_luminance() > 0.5, "the light theme reaches the panels")
	Actions.run_action(&"view.theme_dark")
	expect(not ThemeManager.light, "dark theme applied")
	Actions.run_action(&"view.theme_system")
	# Focus in with the OS theme unchanged leaves the theme alone: a rebuild
	# there blanked the menu a right-click on the unfocused window opened.
	var styles: StyleBox = ThemeDB.get_project_theme().get_stylebox(&"panel", &"PopupMenu")
	expect(not ThemeManager.refresh(main), "an unchanged theme is not rebuilt")
	main.notification(Node.NOTIFICATION_APPLICATION_FOCUS_IN)
	expect(ThemeDB.get_project_theme().get_stylebox(&"panel", &"PopupMenu") == styles,
			"focus in keeps the menus' theme")

	# Restore on launch: a fresh shell reopens the saved tabs.
	main.queue_free()
	await get_tree().process_frame
	var restored: Main = MAIN.instantiate() as Main
	add_child(restored)
	await get_tree().process_frame
	expect_eq(restored.tab_bar().tab_count, 1, "saved tabs are back in the bar at once")
	expect(await _wait(func() -> bool: return restored.tab_count() == 1), "saved tabs are restored")
	while restored.tab_count() > 0:
		restored.close_tab(0)
	restored.queue_free()
	await get_tree().process_frame
	await _check_home_recent()


func _check_window_titles(main: Main) -> void:
	var suffix: String = " - gitbello %s" % Core.core_version()
	main.tab_bar().current_tab = 0
	expect_eq(get_window().title, "repo-1" + suffix, "window title names the active repository")
	main.tab_bar().current_tab = 1
	expect_eq(get_window().title, "repo-2" + suffix, "window title follows repository tab switching")
	main.tab_bar().current_tab = 0
	main.page_at(0).select_chip(1)
	expect_eq(get_window().title, "repo-1" + suffix, "linked worktree keeps the repository title without a suffix")
	main.page_at(0).select_chip(0)
	main.open_home()
	expect_eq(get_window().title, tr("Home") + suffix, "Home tab has its own window title")
	main.page_at(0).state_changed.emit()
	expect_eq(get_window().title, tr("Home") + suffix, "background repository updates preserve the Home title")
	var locale: String = TranslationServer.get_locale()
	TranslationServer.set_locale("it")
	await get_tree().process_frame
	expect_eq(get_window().title, tr("Home") + suffix, "Home window title follows the selected language")
	TranslationServer.set_locale(locale)
	await get_tree().process_frame
	main.close_tab(main.tab_count())
	expect_eq(get_window().title, main.current_page().title() + suffix, "closing Home restores the repository title")
	main.tab_bar().current_tab = 0


## Home's Recent cards: ordered as the
## library's recent list, names told apart, full path as tooltip, long names
## cut with an ellipsis instead of widening the card.
func _check_home_recent() -> void:
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	for frame: int in 3:
		await get_tree().process_frame
	var home: Home = main.home()
	var chosen: Array[String] = [""]
	home.chosen.connect(func(path: String) -> void: chosen[0] = path)
	var recent: PackedStringArray = Core.recent_repos(home.get_theme_constant(&"recent_count", &"Home"))
	var labels: PackedStringArray = Paths.short_labels(recent)
	expect_eq(home.recent_paths().size(), recent.size(), "Home shows the library's recent repositories")
	for i: int in recent.size():
		var card: Button = home.card_for(recent[i]) as Button
		expect(card != null and Paths.same(home.recent_paths()[i], recent[i]), "Home keeps recent ordering")
		if card == null:
			continue
		var title: Label = card.find_child("Name", true, false) as Label
		expect_eq(title.text, labels[i], "a card's name is told apart from the others'")
		expect(card.tooltip_text.begins_with(recent[i]), "a card's tooltip starts with its full path")
		expect_eq(title.text_overrun_behavior, TextServer.OVERRUN_TRIM_ELLIPSIS, "long names use an ellipsis")
	if not recent.is_empty():
		var card: Control = home.card_for(recent[0])
		var width: float = card.size.x
		(card.find_child("Name", true, false) as Label).text = "工程 café ".repeat(100) + " · parent"
		for frame: int in 3:
			await get_tree().process_frame
		expect(card.size.x <= width, "long Unicode names stay within the card")
	# Choosing opens the repository, which rebuilds Home: one card at a time
	# (two cards show the wiring).
	for path: String in recent.slice(0, 2):
		Actions.run_action(&"home.open")
		await get_tree().process_frame
		var card: Button = home.card_for(path) as Button
		if card != null:
			card.pressed.emit()
			expect_eq(chosen[0], path, "each card chooses its own path")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## Other worktrees and tabs follow a resize at once, and the first app-wide
## sizes start from the ones a repository saved before.
func _check_shared_widths(main: Main, page: RepoTab) -> void:
	var other: WorktreeView = page.views()[1] if page.views()[0] == page.active_view() else page.views()[0]
	expect_eq(other.history().split_offset, 400, "the other worktree follows the resize")
	expect_eq(main.page_at(1).history().split_offset, 400, "another tab follows the resize")
	page.active_view().history().details().split_offset = 230
	page.active_view().history().details().drag_ended.emit()
	expect_eq(main.page_at(1).history().details().split_offset, 230, "another tab's details follow too")
	expect(Actions.run_action(&"worktree.select_2"), "the other worktree shows")
	for frame: int in 3:
		await get_tree().process_frame
	expect_eq(roundi(page.history().left_pane().size.x), 400, "switching worktrees keeps the sidebar width")
	expect(Actions.run_action(&"worktree.select_1"), "and back")
	main.tab_bar().current_tab = 1
	for frame: int in 3:
		await get_tree().process_frame
	expect_eq(roundi(main.current_page().history().left_pane().size.x), 400, "switching tabs keeps the sidebar width")
	main.tab_bar().current_tab = 0

	var key: String = "gitbello:panes-smoke"
	var repo: String = page.key()
	Core.set_repo_ui_state(repo, "changes_width", 333)
	Core.set_repo_ui_state(repo, "details_height", 210)
	var migrated: Dictionary = WorktreeView.pane_sizes(repo, key)
	expect_eq(int(migrated.get("sidebar_width", 0)), 333, "an old per-view width starts the app-wide one")
	expect_eq(int(migrated.get("details_height", 0)), 210, "so does an old details height")
	expect_eq(int(Core.repo_ui_state(key).get("sidebar_width", 0)), 333, "and it is saved")
	Core.set_repo_ui_state(repo, "changes_width", 350)
	expect_eq(int(WorktreeView.pane_sizes(repo, key).get("sidebar_width", 0)), 333, "it is read only once")


func _check_recent_labels() -> void:
	var paths: PackedStringArray = [
		"C:\\Work\\clients\\gitbello\\", "D:/Personal/clients/gitbello",
		"C:/Projects/unique", "//server/team/gitbello",
		"C:/very long parent with spaces/工程/café", "D:/Archive/café",
	]
	expect_eq(Paths.short_labels(paths), PackedStringArray([
		"gitbello · Work/clients", "gitbello · Personal/clients", "unique",
		"gitbello · team", "café · 工程", "café · Archive",
	]), "only duplicate names receive distinguishing parent suffixes")
	expect_eq(Paths.short_labels(PackedStringArray([
		"C:/team/repo", "D:/team/repo", "//alpha/team/repo", "//beta/team/repo",
	])), PackedStringArray([
		"repo · C:/team", "repo · D:/team", "repo · //alpha/team", "repo · //beta/team",
	]), "drive and server names distinguish otherwise identical parent suffixes")
	var case_labels: PackedStringArray = Paths.short_labels(PackedStringArray([
		"C:/Work/Repo", "D:/Personal/repo",
	]))
	expect_eq(case_labels, PackedStringArray(["Repo · Work", "repo · Personal"]) \
			if OS.has_feature("windows") else PackedStringArray(["Repo", "repo"]),
			"basename comparison respects platform case rules while preserving display case")
	expect_eq(Paths.short_labels(PackedStringArray(["/repo", "/work/repo", "C:/", "/"])),
			PackedStringArray(["repo · /", "repo · work", "C:", "/"]), "root parents and root names stay meaningful")


func _check_palette(main: Main) -> void:
	var ran: Array[int] = [0]
	var available: Array[bool] = [true]
	Actions.register(&"test.palette_probe_a", "Paletteprobe a", "Tests",
			func() -> void: ran[0] += 1, PackedStringArray(["Ctrl+Alt+F12"]),
			func() -> bool: return available[0])
	Actions.register(&"test.palette_probe_b", "Paletteprobe b", "Tests",
			func() -> void: ran[0] += 1, PackedStringArray(), func() -> bool: return false,
			func() -> String: return "No repository")
	Actions.register(&"test.palette_probe_c", "Paletteprobe c", "Tests", func() -> void: ran[0] += 1)
	Actions.register(&"test.palette_probe_d", "Paletteprobe d", "Tests",
			func() -> void: ran[0] += 1, PackedStringArray(), func() -> bool: return false)
	var hidden: ActionRegistry.Action = Actions.register(&"test.palette_probe_e", "Paletteprobe e", "Tests",
			func() -> void: ran[0] += 1)
	hidden.hidden = true
	var palette: CommandPalette = main.palette()
	var results: Tree = palette.get_node("%Results") as Tree
	# The commands alone, without the Search files row (palette_smoke).
	var search_entry: Callable = palette.search_entry
	palette.search_entry = Callable()
	palette.open()
	expect("Tests: Paletteprobe a" in palette.visible_labels(), "available actions are listed without a query")
	expect(not "Tests: Paletteprobe b" in palette.visible_labels(), "unavailable actions stay hidden without a query")
	palette.set_query("   ")
	expect(not "Tests: Paletteprobe b" in palette.visible_labels(), "whitespace does not reveal unavailable actions")
	palette.set_query("paletteprobe")
	await get_tree().process_frame
	await get_tree().process_frame
	expect_eq(palette.visible_labels().size(), 4, "search finds enabled and unavailable actions, but not hidden actions")
	var enabled_items: Array[TreeItem] = []
	var item: TreeItem = results.get_root().get_first_child()
	var disabled: TreeItem = null
	while item != null:
		if item.get_text(0) == "Tests: Paletteprobe b":
			disabled = item
			expect_eq(item.get_text(1), "Open a repository", "an unavailable match shows a compact hint")
			expect(not item.is_selectable(0) and not item.is_selectable(1), "neither column of an unavailable match is selectable")
			expect_eq(item.get_custom_color(0), palette.get_theme_color(&"font_color", &"DimLabel"), "unavailable commands use muted theme text")
			expect(item.get_tooltip_text(1).contains("No repository"), "the full reason remains in the tooltip")
			expect_eq(item.get_text_overrun_behavior(1), TextServer.OVERRUN_NO_TRIMMING, "hints are never ellipsized")
			expect_eq(item.get_autowrap_mode(1), TextServer.AUTOWRAP_WORD_SMART, "long hints can wrap")
		elif item.get_text(0) == "Tests: Paletteprobe d":
			expect_eq(item.get_text(1), "Unavailable here", "actions without a reason have a compact fallback")
		if item.is_selectable(0):
			enabled_items.append(item)
		item = item.get_next()
	expect_eq(enabled_items.size(), 2, "two probe commands can run")
	if enabled_items.size() == 2:
		expect(results.get_selected() == enabled_items[0], "initial selection skips unavailable matches")
		press("Down")
		expect(results.get_selected() == enabled_items[1], "Down skips unavailable matches")
		press("Up")
		expect(results.get_selected() == enabled_items[0], "Up skips unavailable matches")
	if disabled != null:
		var at: Vector2 = results.get_global_rect().position + results.get_item_area_rect(disabled, 0).get_center()
		var motion: InputEventMouseMotion = InputEventMouseMotion.new()
		motion.position = at
		get_viewport().push_input(motion)
		var click: InputEventMouseButton = InputEventMouseButton.new()
		click.position = at
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = true
		click.double_click = true
		get_viewport().push_input(click)
		click = click.duplicate() as InputEventMouseButton
		click.pressed = false
		get_viewport().push_input(click)
		expect_eq(ran[0], 0, "double-clicking an unavailable match does not execute a selected enabled command")
		expect(palette.visible, "double-clicking an unavailable match keeps the palette open")
	palette.set_query("paletteprobe b")
	expect_eq(palette.visible_labels(), PackedStringArray(["Tests: Paletteprobe b"]), "an unavailable command can be found on its own")
	expect(results.get_selected() == null, "all-unavailable results have no selection")
	press("Down")
	press("Enter")
	expect_eq(ran[0], 0, "Enter cannot execute an unavailable match")
	expect(palette.visible, "Enter on unavailable-only results keeps the explanation visible")
	palette.set_query("paletteprobe a")
	var focus: Control = get_viewport().gui_get_focus_owner()
	expect((palette.get_node("%Query") as LineEdit).has_focus(), "the query keeps keyboard focus after an unavailable click (focus: %s)" % str(focus))
	available[0] = false
	press("Enter")
	expect_eq(ran[0], 0, "availability is checked again before execution")
	expect(palette.visible and results.get_selected() == null, "a newly unavailable command is refreshed without dismissing the palette")
	available[0] = true
	palette.set_query("paletteprobe a")
	press("Enter")
	expect_eq(ran[0], 1, "an available match still executes")
	expect(not palette.visible, "executing an available match closes the palette")
	var long_reason: String = "This unfamiliar explanation must stay completely visible even when it needs several lines. ".repeat(3).strip_edges()
	Actions.get_action(&"test.palette_probe_b").reason = func() -> String: return long_reason
	palette.open()
	palette.set_query("paletteprobe b")
	await get_tree().process_frame
	await get_tree().process_frame
	var wrapped: TreeItem = results.get_root().get_first_child()
	expect_eq(wrapped.get_text(1), long_reason.trim_suffix("."), "unknown reasons keep their full wording")
	var font: Font = results.get_theme_font(&"font")
	var font_size: int = results.get_theme_font_size(&"font_size")
	expect(results.get_item_area_rect(wrapped, 1).size.y > font.get_height(font_size) * 2.0,
			"a long reason grows the row instead of clipping")
	palette.close()
	palette.search_entry = search_entry
	for id: StringName in [&"test.palette_probe_a", &"test.palette_probe_b", &"test.palette_probe_c",
			&"test.palette_probe_d", &"test.palette_probe_e"]:
		Actions.unregister(id)
	var previous_view: WorktreeView.View = main.current_page().view
	main.current_page().show_view(WorktreeView.View.CHANGES)
	palette.open()
	palette.set_query("amend")
	await get_tree().process_frame
	await get_tree().process_frame
	var amend: TreeItem = results.get_root().get_first_child()
	expect_eq(amend.get_text(1), "Select HEAD in History", "Amend has a short, specific hint")
	var room: float = results.get_item_area_rect(amend, 1).size.x \
			- float(results.get_theme_constant(&"inner_item_margin_left") + results.get_theme_constant(&"inner_item_margin_right"))
	for hint: String in CommandPalette.DISABLED_HINTS.values():
		expect(font.get_string_size(hint, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x <= room,
				"the compact hint fits its column: %s" % hint)
	palette.close()
	main.current_page().show_view(previous_view)


func _check_menus(main: Main) -> void:
	var bar: AppMenuBar = main.menu_bar()
	for title: String in ["File", "Edit", "View", "Repository", "Worktree", "Branch", "Commit", "Help"]:
		expect(bar.menu(title) != null, "menu %s exists" % title)
	expect_eq(bar.get_theme_font_size(&"font_size"), 13, "compact top-level menu font")
	expect_eq(bar.menu("File").get_theme_font_size(&"font_size"), 14, "readable dropdown menu font")
	var normal: StyleBox = bar.get_theme_stylebox(&"normal")
	expect_eq(normal.get_minimum_size().y, 6.0, "compact top-level vertical padding")
	var file: PackedStringArray = bar.labels("File")
	expect(file.find(Actions.get_action(&"repo.add_existing").menu_label) < file.find("Open recent") \
			and file.find("Open recent") < file.find(Actions.get_action(&"repo.clone").menu_label),
			"Open recent follows Open: %s" % [file])
	var file_ids: Array[StringName] = bar.menu("File").action_ids()
	expect(&"repo.create" in file_ids and &"repo.init" in file_ids, "File creates repositories: %s" % [file_ids])
	expect(not "Add existing folder…" in file, "Open uses the repository-oriented label")
	main.tab_bar().current_tab = 1
	for entry: Dictionary in main._recent_entries():
		if Paths.same(String(entry["tooltip"]), _fixtures.path_join("repo-1")):
			(entry["run"] as Callable).call()
			break
	expect_eq(main.tab_bar().current_tab, 0, "Recent focuses an already-open repository")
	expect_eq(main.tab_count(), 2, "Recent does not duplicate an open repository")

	var repository: PackedStringArray = bar.labels("Repository")
	var repository_ids: Array[StringName] = bar.menu("Repository").action_ids()
	for id: StringName in [&"repo.remotes", &"repo.tags", &"repo.ignore_rules", &"changes.shelve",
			&"repo.open_terminal", &"repo.show_in_file_manager"]:
		expect(id in repository_ids, "Repository has %s: %s" % [id, repository_ids])
	expect("Shelve… (disabled)" in repository, "Shelve is greyed without changes: %s" % [repository])
	bar.labels("Worktree")
	var worktree_ids: Array[StringName] = bar.menu("Worktree").action_ids()
	expect(&"task.new" in worktree_ids and &"worktree.setup" in worktree_ids and &"worktree.cleanup" in worktree_ids,
			"Worktree has the worktree management: %s" % [worktree_ids])
	for id: StringName in [&"sync.pull", &"sync.push", &"sync.force_push"]:
		expect(id in worktree_ids and not id in repository_ids,
				"%s is in Worktree (it acts on this worktree's branch), not Repository" % id)
	expect(&"sync.fetch" in repository_ids and bar.menu("Repository").submenu(tr("Fast-forward")) != null,
			"Fetch and Fast-forward ▸ (the whole repository) stay in Repository: %s" % [repository])
	var sync: ActionMenu = bar.menu("Worktree").submenu(tr("Sync"))
	var sync_ids: Array[StringName] = [&"sync.pull", &"sync.pull_merge", &"sync.pull_rebase", &"sync.pull_ff_only",
			&"sync.push", &"sync.force_push"]
	expect(sync != null and sync.action_ids() == sync_ids,
			"Worktree → Sync ▸ holds pull and push, flat: %s" % [sync.action_ids() if sync != null else []])
	expect(Actions.get_action(&"worktree.add_existing") == null, "New worktree covers existing branches: no separate entry")
	bar.labels("Branch")
	expect(not &"changes.shelve" in bar.menu("Branch").action_ids(), "Branch keeps only branch operations")
	expect(not &"operation.continue" in repository_ids and not &"operation.abort" in repository_ids,
			"operation-only commands are hidden while idle")
	var worktree: PackedStringArray = bar.labels("Worktree")
	expect("Push" in worktree, "Push is enabled with commits to push: %s" % [worktree])
	var edit_labels: PackedStringArray = bar.labels("Edit")
	expect(bar.menu("Edit").action_ids()[0] == &"edit.undo" and (tr("Undo") + " (disabled)") in edit_labels,
			"Edit starts with one Undo: %s" % [edit_labels])
	expect_eq(Actions.disabled_reason(&"edit.undo"), tr("Nothing to undo"), "a disabled action says why")
	var view_labels: PackedStringArray = bar.labels("View")
	expect(not "Theme: System" in view_labels and not "Theme: Dark" in view_labels and not "Theme: Light" in view_labels,
			"theme choices live outside View")
	expect("Command palette" in view_labels, "Command palette moved to View")
	expect_eq(Actions.shortcuts(&"app.command_palette")[0], "Ctrl+Shift+P", "the primary palette shortcut is displayed")
	expect_eq(Actions.shortcuts(&"app.settings"), PackedStringArray(["Ctrl+Comma"]), "Settings has the conventional shortcut")
	expect_eq(Actions.shortcuts(&"app.keyboard_shortcuts"), PackedStringArray(["Ctrl+Slash"]),
			"Keyboard shortcuts opens with Ctrl+/")
	expect(Actions.conflicts(&"app.keyboard_shortcuts", "Ctrl+Slash").is_empty(), "Ctrl+/ is free")

	expect(bar.press("View", "Changes"), "a menu entry runs its action")
	expect_eq(main.current_page().view, WorktreeView.View.CHANGES, "View → Changes shows the changes")
	var view: PopupMenu = bar.menu("View")
	bar.labels("View")
	var changes_index: int = _menu_item(view, "Changes")
	expect(changes_index >= 0 and view.is_item_radio_checkable(changes_index) and view.is_item_checked(changes_index),
			"the current view has a selected radio mark")
	var diff_menu: ActionMenu = bar.menu("View").submenu(tr("Diff"))
	var minimap_index: int = _menu_item(diff_menu, "Minimap") if diff_menu != null else -1
	expect(minimap_index >= 0 and diff_menu.is_item_checkable(minimap_index) \
			and diff_menu.is_item_checked(minimap_index) == Core.diff_minimap(), "the minimap toggle reflects its state")
	var log_index: int = _menu_item(view, "Git log")
	var log_shown: bool = main.git_log().visible
	expect(log_index >= 0 and view.is_item_checkable(log_index) and view.is_item_checked(log_index) == log_shown,
			"Git log toggle reflects its state")
	Actions.run_action(&"view.toggle_git_log")
	bar.labels("View")
	log_index = _menu_item(view, "Git log")
	expect(view.is_item_checked(log_index) == (not log_shown), "Git log checkmark updates")
	Actions.run_action(&"view.toggle_git_log")
	expect(bar.press("View", "History"), "View → History")
	bar.labels("View")
	var history_index: int = _menu_item(view, "History")
	changes_index = _menu_item(view, "Changes")
	expect(view.is_item_checked(history_index) and not view.is_item_checked(changes_index), "view radio marks follow the selection")

	press("Ctrl+Comma")
	expect(main.settings_window().visible, "Ctrl+, opens Settings")
	main.settings_window().hide()
	main.open_home()
	expect(Actions.is_enabled(&"tab.close"), "Close tab remains available on the Home tab")
	expect(not Actions.is_enabled(&"repo.refresh") and not Actions.is_enabled(&"view.history") \
			and not Actions.is_enabled(&"view.changes"), "repository-only commands are disabled on Home")
	press("Ctrl+W")
	expect(not main.has_home_tab(), "Ctrl+W closes the active Home tab")
	expect(main.current_page() != null, "closing Home returns to a repository")
	await _check_menu_keyboard(bar)


func _menu_item(popup: PopupMenu, label: String) -> int:
	for i: int in popup.item_count:
		if popup.get_item_text(i) == label:
			return i
	return -1


func _check_menu_keyboard(bar: AppMenuBar) -> void:
	if bar.is_native_menu() or OS.has_feature("macos"):
		return
	press("F10")
	expect(await wait_until(func() -> bool: return bar.menu("File").visible), "F10 opens File")
	press("Alt+E", bar.menu("File"))
	expect(await wait_until(func() -> bool: return bar.menu("Edit").visible), "Alt+E switches from File to Edit")
	press("F10", bar.menu("Edit"))
	await get_tree().process_frame
	expect(not bar.menu("Edit").visible, "F10 closes the menu")
	press("Alt+R")
	expect(await wait_until(func() -> bool: return bar.menu("Repository").visible), "Alt+R opens Repository")
	press("F10", bar.menu("Repository"))
	var locale: String = TranslationServer.get_locale()
	TranslationServer.set_locale("it")
	await get_tree().process_frame
	press("Alt+M")
	expect(await wait_until(func() -> bool: return bar.menu("Edit").visible), "the localized Edit mnemonic opens Modifica")
	press("F10", bar.menu("Edit"))
	TranslationServer.set_locale(locale)
	await get_tree().process_frame


func _check_graph(page: RepoTab) -> void:
	var list: CommitList = page.history().commit_list()
	var loaded: bool = await _wait(func() -> bool: return list.row_count() == 3)
	expect(loaded, "graph has the three commits (got %d)" % list.row_count())
	var rows: Array[Dictionary] = page.session.graph_rows(0, 1)
	var names: PackedStringArray = PackedStringArray()
	if not rows.is_empty():
		for label: Dictionary in rows[0]["refs"]:
			names.append(String(label["name"]))
	expect("main" in names, "newest commit is labelled main: %s" % [names])
	expect(not ("stash" in names), "stash commits stay out of the graph")


## Waits up to WAIT_MS frames for `condition`; returns whether it became true.
func _wait(condition: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while Time.get_ticks_msec() < deadline:
		if condition.call():
			return true
		await get_tree().process_frame
	return bool(condition.call())
