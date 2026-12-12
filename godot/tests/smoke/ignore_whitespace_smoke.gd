extends SmokeTest
## Hiding whitespace changes in read-only diffs, from the diff options
## popover. History's file diff offers Show whitespace changes (greyed with
## its reason on an added file and in Changes); turned off, a re-indent
## leaves only its real change and the options button's badge shows, a file
## whose only changes are whitespace (also a renamed one) shows "Only
## whitespace changed" with Show changes, which shows that file's
## whitespace for the session (the chip keeps the setting); the setting is
## saved and View → Diff's Show whitespace changes is checked while they
## show. Uses the `whitespace` fixture (read-only). Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
## Added lines of src/app.rs's re-indent with histogram, which pairs the
## blank line before `impl fmt::Display` (18 with Myers).
const REINDENTED_ADDITIONS: int = 19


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

	# Shown: the re-indent shows every line, the header has the options.
	expect(await _select(details, session, "src/app.rs"), "src/app.rs loads")
	expect_eq(int(session.commit_diff_info().get("additions", 0)), REINDENTED_ADDITIONS, "every line re-indented")
	expect(panel.options_button().visible, "the header has the diff options")
	var popover: OptionsPopover = panel.options_popover()
	var chip: ToggleChip = popover.control(DiffPanel.OPTION_WHITESPACE) as ToggleChip
	expect(chip.button_pressed and not chip.disabled, "Show whitespace changes is on")
	expect_eq(panel.options_badge().count, 0, "no badge")
	var action: ActionRegistry.Action = Actions.get_action(&"diff.ignore_whitespace")
	expect(action != null and action.is_checkable() and action.is_checked(), "the action is checked")
	expect_eq(action.label, "Show whitespace changes", "and named for what it shows")
	expect(_menu_has(&"diff.ignore_whitespace"), "View → Diff lists it")
	panel.options_button().pressed.emit()
	await get_tree().process_frame
	expect(popover.visible, "the button opens the popover")
	popover.hide()

	# An added file has nothing to hide: greyed, with the reason.
	expect(await _select(details, session, "added.txt"), "added.txt loads")
	expect(panel.options_button().visible, "the options stay")
	expect(chip.disabled and chip.button_pressed, "greyed, on")
	expect_eq(chip.tooltip_text, tr(DiffPanel.WHITESPACE_MODIFIED), "the reason")

	# Off, from the popover: only the real change is left.
	expect(await _select(details, session, "src/app.rs"), "src/app.rs again")
	expect(not chip.disabled and chip.tooltip_text != tr(DiffPanel.WHITESPACE_MODIFIED), "enabled again, its own tooltip")
	chip.button_pressed = false
	expect(await wait_until(func() -> bool:
		var info: Dictionary = session.commit_diff_info()
		return bool(info.get("whitespace_hidden", false)) and String(info.get("state", "")) == "ready"),
			"the diff reloads without whitespace")
	expect(Core.diff_ignore_whitespace(), "the setting is saved")
	expect(not action.is_checked(), "the action is unchecked")
	expect_eq(int(session.commit_diff_info().get("additions", 0)), 3, "the module lines and the real change")
	expect(not chip.button_pressed, "the chip is off")
	expect_eq(panel.options_badge().count, 1, "the badge shows")
	expect(panel.message_text().is_empty() and panel.view().row_count() > 0, "a diff, no card")

	# Only whitespace: the card, then Show changes for this file.
	expect(await _select(details, session, "style.css"), "style.css loads")
	expect_eq(panel.message_text(), "Only whitespace changed", "the card says so")
	expect_eq(panel.card_buttons(), PackedStringArray(["Show changes"]), "with Show changes")
	expect_eq(panel.view().row_count(), 0, "no diff behind it")
	expect(panel.options_button().visible and not chip.disabled, "the options stay")
	panel.card_action.emit("show_whitespace")
	expect(await wait_until(func() -> bool:
		var info: Dictionary = session.commit_diff_info()
		return not bool(info.get("whitespace_hidden", true)) and String(info.get("state", "")) == "ready"),
			"Show changes reloads with whitespace")
	expect(panel.view().row_count() > 0 and panel.message_text().is_empty(), "the whitespace diff shows")
	expect(Core.diff_ignore_whitespace(), "the setting stays on")
	expect(not chip.button_pressed and panel.options_badge().count == 1, "the chip and badge keep the setting")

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
		return not bool(info.get("whitespace_hidden", true)) and int(info.get("additions", 0)) == REINDENTED_ADDITIONS),
			"every change is back")
	expect(chip.button_pressed and panel.options_badge().count == 0, "the chip is on, no badge")

	# Why the other diffs cannot hide whitespace (the Changes diff's chip is
	# driven in diff_view_smoke; this fixture has no local changes).
	var reasons: Dictionary[String, Dictionary] = {
		DiffPanel.WHITESPACE_CHANGES: {"kind": "unstaged", "code": "M", "content": "text"},
		DiffPanel.WHITESPACE_RESOLVER: {"kind": "unstaged", "code": "U", "content": "conflict"},
		DiffPanel.WHITESPACE_VERSIONS: {"kind": "commit", "code": "M", "content": "text", "interdiff": true},
		DiffPanel.WHITESPACE_MODIFIED: {"kind": "commit", "code": "D", "content": "text", "whitespace_toggle": true},
		DiffPanel.WHITESPACE_TEXT: {"kind": "commit", "code": "M", "content": "binary", "whitespace_toggle": true},
		"": {"kind": "working", "code": "M", "content": "text", "whitespace_toggle": true},
	}
	for reason: String in reasons:
		expect_eq(DiffPanel.whitespace_reason(reasons[reason]), reason, "the reason for %s" % reasons[reason])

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
