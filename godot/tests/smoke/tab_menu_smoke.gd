extends SmokeTest
## The tabs' menus and closing several tabs at once: a repository tab's menu
## (Open in ▸, Copy path, the close items, acting on that tab), a page tab's,
## the empty space's after the tabs, Close others, Close tabs to the right,
## Close all tabs, a middle click, and Reopen closed tab bringing each close
## back where it was with its worktree, skipping a tab opened again. The tab
## row's caption is the spacer while it shows. Uses fixtures `repo-1` (its
## feature worktree), `repo-2` and `repo-3`; skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("tab_menu_smoke: no --fixtures, skipped")
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var feature: String = fixtures.path_join("repo-1-feature")
	main.open_repo(feature)
	main.open_repo(fixtures.path_join("repo-2"))
	main.open_repo(fixtures.path_join("repo-3"))
	expect(await wait_until(func() -> bool: return _titles(main) == ["repo-1", "repo-2", "repo-3"]),
			"three repository tabs: %s" % [_titles(main)])
	expect(not Actions.is_enabled(&"tab.reopen_closed"), "nothing to reopen yet")

	# A repository tab's menu acts on that tab, not the shown one.
	var menu: ActionMenu = main.tab_menu()
	main.open_tab_menu(1, Vector2(40.0, 40.0))
	expect_eq(menu.action_ids(), [&"tab.open_terminal", &"tab.show_in_file_manager", &"tab.copy_path",
			&"tab.close", &"tab.close_others", &"tab.close_right"], "a repository tab's menu")
	expect(menu.labels().has("Close"), "Close tab reads Close there: %s" % [menu.labels()])
	expect(menu.press_id(&"tab.close_right"), "Close tabs to the right runs from repo-2's menu")
	expect_eq(_titles(main), ["repo-1", "repo-2"], "the tab right of repo-2 closed, the shown repo-3 with it")
	expect(Actions.is_enabled(&"tab.reopen_closed"), "a closed tab can be reopened")

	# Close others from repo-1's menu, then Reopen brings both back in place.
	main.tab_bar().current_tab = 1
	main.open_tab_menu(0, Vector2(40.0, 40.0))
	expect(menu.press_id(&"tab.close_others"), "Close others runs from repo-1's menu")
	expect_eq(_titles(main), ["repo-1"], "only repo-1 is left")
	expect(Actions.run_action(&"tab.reopen_closed"), "Reopen closed tab runs")
	expect_eq(_titles(main), ["repo-1", "repo-2"], "the batch is back: repo-2 after repo-1")
	expect_eq(main.tab_bar().current_tab, 1, "the tab that was shown (repo-2) is shown again")
	expect(Actions.run_action(&"tab.reopen_closed"), "Reopen again")
	expect_eq(_titles(main), ["repo-1", "repo-2", "repo-3"], "the earlier close: repo-3 back last")

	# A middle click closes a tab; a tab opened again is skipped by Reopen.
	var middle: InputEventMouseButton = InputEventMouseButton.new()
	middle.button_index = MOUSE_BUTTON_MIDDLE
	middle.position = main.tab_bar().get_tab_rect(2).get_center()
	middle.pressed = true
	main.tab_bar()._gui_input(middle)
	expect_eq(main.tab_count(), 3, "a middle press closes nothing")
	middle.pressed = false
	main.tab_bar()._gui_input(middle)
	expect_eq(_titles(main), ["repo-1", "repo-2"], "a middle click closes the tab")
	main.close_tab(0)
	main.open_repo(fixtures.path_join("repo-3"))
	expect(Actions.run_action(&"tab.reopen_closed"), "Reopen with repo-3 open again")
	expect(await wait_until(func() -> bool: return _titles(main) == ["repo-1", "repo-2", "repo-3"]),
			"repo-1 comes back first, at its place: %s" % [_titles(main)])
	expect(Paths.same(main.page_at(0).repo_path(), feature), "showing the feature worktree it showed")
	expect(not Actions.is_enabled(&"tab.reopen_closed"), "repo-3's entry was skipped: nothing left")

	# A page tab's menu holds the close items alone; the empty space's menu.
	main.open_page(&"activity")
	main.open_tab_menu(main.tab_bar().tab_count - 1, Vector2(40.0, 40.0))
	expect_eq(menu.action_ids(), [&"tab.close", &"tab.close_others", &"tab.close_right"],
			"a page tab's menu: the close items alone")
	expect(menu.labels(true).has("Close tabs to the right (disabled)"), "greyed on the last tab")
	menu.hide()
	main.open_tab_row_menu(Vector2(40.0, 40.0))
	expect_eq(menu.action_ids(), [&"home.open", &"tab.reopen_closed", &"tab.close_all"], "the empty space's menu")
	expect(menu.labels(true).has("Reopen closed tab (disabled)"), "Reopen greyed with nothing closed")
	expect(menu.press_id(&"tab.close_all"), "Close all tabs runs")
	expect_eq(main.tab_bar().tab_count, 0, "every tab closed")
	expect(main.home_shown(), "Home fills the window")
	expect(Actions.run_action(&"tab.reopen_closed"), "Reopen after Close all tabs")
	expect_eq(main.tab_bar().tab_count, 4, "all four tabs back")
	expect(main.current_page() == null, "Activity, the shown one, is shown again")

	# The empty space after the tabs is the title row's second caption.
	await get_tree().process_frame
	var title_row: TitleRow = main.title_row()
	expect(title_row.tab_caption != null, "the title row knows the tab row's space")
	var spacer: Control = title_row.tab_caption
	expect_eq(title_row.tab_caption_rect().size.x > 0, spacer.is_visible_in_tree(), "its caption while it shows")

	while main.tab_bar().tab_count > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _titles(main: Main) -> Array[String]:
	var out: Array[String] = []
	for i: int in main.tab_count():
		out.append(main.page_at(i).title())
	return out
