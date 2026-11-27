extends SmokeTest
## Ignore whitespace in read-only diffs. History's file diff shows the
## header toggle (not on an added file, not in Changes); turned on, a
## re-indent leaves only its real change, a file whose only changes are
## whitespace (also a renamed one) shows "Only whitespace changed" with Show
## changes, which shows that file's whitespace for the session; the setting
## is saved and View → Diff has it checked. Uses the `whitespace` fixture
## (read-only). Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("ignore_whitespace_smoke: no --fixtures, skipped")
		return
	Core.set_diff_ignore_whitespace(false)
	Core.set_diff_mode("text", "unified")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(fixtures.path_join("whitespace"))
	var session: RepoSession = page.session
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	var panel: DiffPanel = details.diff_panel()
	var commits: CommitList = page.history().commit_list()
	expect(await wait_until(func() -> bool: return commits.row_count() == 2), "two commits")
	commits.select_only(0)
	expect(await wait_until(func() -> bool: return details.file_list().row_count() == 4), "four files")

	# Off: the re-indent shows every line, the toggle is in the header.
	expect(await _select(details, session, "src/app.rs"), "src/app.rs loads")
	expect_eq(int(session.commit_diff_info().get("additions", 0)), 18, "every line re-indented")
	expect(panel.whitespace_button().visible, "the header has Ignore whitespace")
	expect(not panel.whitespace_button().button_pressed, "off")
	var action: ActionRegistry.Action = Actions.get_action(&"diff.ignore_whitespace")
	expect(action != null and action.is_checkable() and not action.is_checked(), "the action is unchecked")
	expect(_menu_has(&"diff.ignore_whitespace"), "View → Diff lists it")

	# An added file has nothing to hide.
	expect(await _select(details, session, "added.txt"), "added.txt loads")
	expect(not panel.whitespace_button().visible, "no toggle on an added file")

	# On, from the header: only the real change is left.
	expect(await _select(details, session, "src/app.rs"), "src/app.rs again")
	panel.whitespace_button().button_pressed = true
	expect(await wait_until(func() -> bool:
		var info: Dictionary = session.commit_diff_info()
		return bool(info.get("whitespace_hidden", false)) and String(info.get("state", "")) == "ready"),
			"the diff reloads without whitespace")
	expect(Core.diff_ignore_whitespace(), "the setting is saved")
	expect(action.is_checked(), "the action is checked")
	expect_eq(int(session.commit_diff_info().get("additions", 0)), 3, "the module lines and the real change")
	expect(panel.whitespace_button().button_pressed, "the toggle is pressed")
	expect(panel.message_text().is_empty() and panel.view().row_count() > 0, "a diff, no card")

	# Only whitespace: the card, then Show changes for this file.
	expect(await _select(details, session, "style.css"), "style.css loads")
	expect_eq(panel.message_text(), "Only whitespace changed", "the card says so")
	expect_eq(panel.card_buttons(), PackedStringArray(["Show changes"]), "with Show changes")
	expect_eq(panel.view().row_count(), 0, "no diff behind it")
	expect(panel.whitespace_button().visible, "the toggle stays")
	panel.card_action.emit("show_whitespace")
	expect(await wait_until(func() -> bool:
		var info: Dictionary = session.commit_diff_info()
		return not bool(info.get("whitespace_hidden", true)) and String(info.get("state", "")) == "ready"),
			"Show changes reloads with whitespace")
	expect(panel.view().row_count() > 0 and panel.message_text().is_empty(), "the whitespace diff shows")
	expect(Core.diff_ignore_whitespace(), "the setting stays on")

	# A rename whose edit is whitespace: the card too.
	expect(await _select(details, session, "notes.txt"), "notes.txt loads")
	expect_eq(panel.message_text(), "Only whitespace changed", "the renamed file's card")
	expect(await _select(details, session, "style.css"), "style.css again")
	expect(panel.view().row_count() > 0, "Show changes holds for style.css")

	# Off from the action (menu, palette).
	expect(await _select(details, session, "src/app.rs"), "src/app.rs once more")
	expect(Actions.run_action(&"diff.ignore_whitespace"), "the action runs")
	expect(await wait_until(func() -> bool:
		var info: Dictionary = session.commit_diff_info()
		return not bool(info.get("whitespace_hidden", true)) and int(info.get("additions", 0)) == 18),
			"every change is back")
	expect(not panel.whitespace_button().button_pressed, "the toggle is released")

	# Changes never ignores whitespace.
	Core.set_diff_ignore_whitespace(true)
	page.show_view(WorktreeView.View.CHANGES)
	expect(not page.changes().diff_panel().whitespace_button().visible, "Changes has no toggle")
	Core.set_diff_ignore_whitespace(false)

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## Selects `path` in the commit's files and waits for its diff.
func _select(details: CommitDetails, session: RepoSession, path: String) -> bool:
	var list: CommitFileList = details.file_list()
	for i: int in list.row_count():
		if list.path_at(i) == path:
			list.select_only(i)
			return await wait_until(func() -> bool:
				var info: Dictionary = session.commit_diff_info()
				return String(info.get("state", "")) == "ready" and String(info.get("path", "")) == path)
	return false


## Whether View → Diff lists `id`.
func _menu_has(id: StringName) -> bool:
	for menu: Array in AppMenuBar.MENUS:
		if String(menu[0]) != "View":
			continue
		for entry: Variant in menu[1]:
			if entry is Array and String((entry as Array)[0]) == "Diff":
				return ((entry as Array)[1] as Array).has(id)
	return false
