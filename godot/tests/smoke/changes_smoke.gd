extends SmokeTest
## The Changes view: checkboxes, commit and amend
## through History and keyboard shortcuts, on fixture `repo-6` (app.txt modified, notes.txt
## untracked). Also checks the diff of the highlighted file, the commit
## button's text and reason, hook output on a failed commit and the empty
## state. What an amend with new or left-out files commits, and the linked
## worktree's badge, are core's (`selection`, `changes`). Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _main: Main = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("changes_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-6")

	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	var page: RepoTab = _main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_count() == 2),
			"repo-6 has one modified and one untracked file")

	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()
	press("Alt+1")
	expect_eq(page.view, WorktreeView.View.CHANGES, "Alt+1 shows the changes view")
	expect(list.has_focus(), "the list has focus")
	expect_eq(list.cursor, 0, "cursor on the first file")
	expect_eq(session.picked_count(), 2, "nothing staged: every file is included")
	expect_eq(view.check_all().state, "all", "the check-all box is checked")
	expect_eq(view.list_header().text(), "2 changed files", "the list header counts the files")
	var badge: CountBadge = page.active_view().changes_badge()
	expect(await wait_until(func() -> bool: return badge.visible and badge.count == 2),
			"the Changes button shows the count in a badge: %d" % badge.count)
	await get_tree().process_frame
	var button: Button = badge.get_parent() as Button
	expect_eq(button.text, "Changes", "the count is not in the button's text")
	expect(badge.position.x + badge.size.x <= button.size.x and badge.position.x > 0.0,
			"the button makes room for its badge: %s in %s" % [badge.get_rect(), button.size])

	# The filter narrows the list; the check-all box then covers the files shown.
	var filter: FilterField = view.filter_field()
	press("Ctrl+F")
	expect(filter.text_box().has_focus(), "Ctrl+F focuses the filter")
	type_text("NOTES")
	await get_tree().process_frame  # LineEdit reports text changes deferred
	expect_eq(list.row_count(), 1, "the filter ignores case")
	expect_eq(list.path_at(0), "notes.txt", "only notes.txt matches")
	expect_eq(view.list_header().text(), "1 of 2 changed files", "the header says how many are shown")
	var box: CommitBox = view.commit_box()
	expect_eq(box.button_text(), "Commit 2 files (1 hidden) to main", "the button counts picked files the filter hides")
	view.pick_all(false)
	expect(await wait_until(func() -> bool: return box.button_text() == "Commit 1 of 2 files (1 hidden) to main"),
			"a hidden picked file still counts: %s" % box.button_text())
	expect(await wait_until(func() -> bool: return session.picked_count() == 1),
			"check-all leaves out the shown file only: %d" % session.picked_count())
	expect(await wait_until(func() -> bool: return view.check_all().state == "none"),
			"check-all shows the shown files' state: %s" % view.check_all().state)
	view.pick_all(true)
	expect(await wait_until(func() -> bool: return session.picked_count() == 2), "check-all includes it again")
	filter.set_text(".TXT")
	await get_tree().process_frame
	expect_eq(view.list_header().text(), "2 changed files", "a filter matching every file leaves the plain count")
	expect_eq(box.button_text(), "Commit to main", "nothing hidden, nothing left out: no count")
	filter.set_text("NOTES")
	await get_tree().process_frame
	type_text("zzz")
	await get_tree().process_frame
	expect_eq(view.list_header().text(), "0 of 2 changed files", "nothing matches")
	press("Escape")
	expect_eq(filter.text(), "", "Escape clears the filter")
	expect_eq(list.row_count(), 2, "every file is back")
	# The kind and pick chips start lit (shown); one turned off hides its files.
	expect_eq(filter.options(), PackedStringArray(["new", "modified", "deleted", "included", "excluded", "endings"]),
			"the kind and pick chips start lit, Ignored files off")
	expect(not filter.is_active(), "lit chips filter nothing")
	expect(not filter.options_button().button_pressed, "the options button is off with every chip lit")
	filter.set_option("modified", false)
	expect(filter.options_button().button_pressed, "the options button shows options are on")
	expect_eq(list.row_count(), 1, "Modified files off: only the untracked file")
	expect_eq(list.path_at(0), "notes.txt", "the new file is notes.txt")
	expect_eq(view.list_header().text(), "1 of 2 changed files", "a chip off counts as filtering")
	filter.set_option("modified", true)
	filter.set_option("excluded", false)
	expect_eq(list.row_count(), 2, "both files are included")
	session.pick_files(PackedStringArray(["notes.txt"]), false)
	expect(await wait_until(func() -> bool: return list.row_count() == 1),
			"a file left out leaves the list at once with Excluded off")
	session.pick_files(PackedStringArray(["notes.txt"]), true)
	expect(await wait_until(func() -> bool: return list.row_count() == 2), "and comes back when included")
	filter.set_option("excluded", true)
	expect(not filter.is_active(), "no filter left")
	expect_eq(view.list_header().text(), "2 changed files", "the header counts every file again")
	# Every chip of a set off: nothing shows, the no-match state offers Clear filter.
	filter.set_option("new", false)
	filter.set_option("modified", false)
	filter.set_option("deleted", false)
	expect_eq(list.row_count(), 0, "every kind off hides every file")
	expect(view.no_match_state().visible, "the no-match state shows")
	view.no_match_state().first_button().pressed.emit()
	expect_eq(list.row_count(), 2, "Clear filter lights the chips again")
	expect_eq(filter.options(), PackedStringArray(["new", "modified", "deleted", "included", "excluded", "endings"]),
			"every kind chip is lit again")
	# The options popover: filter chips, the count on the button, Clear.
	var options: OptionsPopover = filter.options_popover()
	expect_eq(filter.options_button().icon, AppTheme.icon(&"Sliders"), "the options button has the sliders icon")
	expect_eq(options.ids(), PackedStringArray(["show", "diff", "new", "modified", "deleted", "included", "excluded", "endings",
			"ignored"]), "the filters are chips in the popover")
	expect((options.control("endings") as ToggleChip).button_pressed, "Line endings starts lit")
	expect(not (options.control("ignored") as ToggleChip).button_pressed, "Ignored files starts off")
	expect(options.control("new") is ToggleChip, "New files is a chip")
	var options_button: Button = filter.options_button()
	var field_row: Control = filter.text_box().get_parent() as Control
	await get_tree().process_frame  # the badge just hid: the button shrinks back
	expect_eq(options_button.theme_type_variation, &"FilterFieldOptions", "the options button's style")
	expect(options_button.size.x == options_button.size.y and options_button.size.y == field_row.size.y,
			"the options button is a square as tall as the field's row: %s in %s" % [options_button.size, field_row.size])
	expect_eq(filter.options_badge().theme_type_variation, &"CountBadge", "the badge is plain while off")
	filter.open_options()
	await get_tree().process_frame
	expect(options.visible, "the button opens the popover")
	expect(not options.clear_button(1).visible, "Clear is absent without active filters")
	expect(not Actions.is_enabled(&"changes.clear_filter_options"), "clearing options is disabled without options on")
	(options.control("modified") as ToggleChip).button_pressed = false
	expect(options.visible, "a chip changes the filter with the popover open")
	expect_eq(list.row_count(), 1, "the chip filters the list")
	expect(options.clear_button(1).visible, "Clear appears when a chip is off")
	expect_eq(filter.options_badge().count, 1, "the button counts the chip turned off")
	expect(filter.options_button().button_pressed, "the button looks pressed meanwhile")
	expect_eq(filter.options_badge().theme_type_variation, &"CountBadgeAccent", "the badge fills in the accent")
	(options.control("ignored") as ToggleChip).button_pressed = true
	expect_eq(filter.options_badge().count, 2, "Ignored files lit counts too")
	(options.control("ignored") as ToggleChip).button_pressed = false
	(options.control("modified") as ToggleChip).button_pressed = true
	expect(not options.clear_button(1).visible, "Clear disappears when the last chip is lit again")
	expect_eq(filter.options_badge().count, 0, "no count without filters")
	expect_eq(filter.options_badge().theme_type_variation, &"CountBadge", "the badge is plain again")
	filter.set_text("notes")
	filter.set_option("new", false)
	filter.set_option("endings", false)
	filter.set_option("ignored", true)
	expect_eq(filter.options_badge().count, 3, "the badge counts Line endings off and Ignored files lit")
	options.clear_button(1).pressed.emit()
	expect_eq(filter.options(), PackedStringArray(["new", "modified", "deleted", "included", "excluded", "endings"]),
			"Clear lights the chips and turns Ignored files off")
	expect(filter.changed_options().is_empty(), "nothing differs from the defaults")
	expect_eq(filter.text(), "notes", "Clear leaves the text")
	expect(not filter.options_button().button_pressed, "Clear resets the options button")
	options.hide()
	await get_tree().process_frame
	filter.set_text("")
	for mode: String in ["text", "option", "both"]:
		if mode != "option":
			filter.set_text("notes")
		if mode != "text":
			filter.set_option("new", false)
		expect(Actions.is_enabled(&"changes.clear_filters"), "Clear all filters is enabled for %s filtering" % mode)
		Actions.run_action(&"changes.clear_filters")
		expect_eq(filter.text(), "", "Clear all filters removes the search text")
		expect(filter.changed_options().is_empty(), "Clear all filters lights every chip")
		expect_eq(list.row_count(), 2, "clear restores every changed file")
		expect_eq(session.picked_count(), 2, "clear does not change the commit selection")
	filter.set_option("new", false)
	filter.set_text("notes")
	filter.focus_text()
	press("Escape")
	expect_eq(filter.text(), "", "Escape still clears just the text")
	expect_eq(filter.changed_options(), PackedStringArray(["new"]), "Escape leaves the chips as they are")
	filter.focus_text()
	expect(Actions.is_enabled(&"view.options"), "Alt+Down is available in the field")
	press("Alt+Down")
	await get_tree().process_frame
	expect(options.visible, "Alt+Down opens the options")
	press("Escape", options)
	await get_tree().process_frame
	expect(not options.visible and filter.text_box().has_focus(), "Escape closes them back into the field")
	filter.set_option("new", true)
	filter.set_text("   ")
	expect(not filter.is_active(), "whitespace alone is not an active filter")
	filter.set_text("")
	list.grab_focus()
	list.select_only(0)

	# The highlighted file's diff loads.
	var diff: DiffView = view.diff_view()
	expect(await wait_until(func() -> bool: return _diff_has(diff, "local edit")), "diff of app.txt shows the local edit")

	# Space leaves out the highlighted file; the button follows.
	press("Down")
	expect_eq(list.path_at(list.cursor), "notes.txt", "cursor on notes.txt")
	press("Space")
	expect(await wait_until(func() -> bool: return session.picked_count() == 1), "Space left out notes.txt")
	expect(await wait_until(func() -> bool: return view.check_all().state == "partial"), "check-all shows partial")
	expect_eq(box.button_text(), "Commit 1 of 2 files to main", "the button counts a partial commit")
	expect_eq(box.button_text(false), "Commit 1 of 2 files", "without the branch when it does not fit")
	press("Ctrl+Shift+U")
	expect(await wait_until(func() -> bool: return session.picked_count() == 0), "Ctrl+Shift+U leaves out everything")
	expect_eq(box.block_reason(), "Nothing included", "the button says why it is disabled")
	press("Ctrl+Shift+S")
	expect(await wait_until(func() -> bool: return session.picked_count() == 2), "Ctrl+Shift+S includes everything")
	expect_eq(box.block_reason(), "Write a summary", "a summary is still needed")
	expect_eq(box.button_text(), "Commit to main", "every file whole: no count")

	# Past 50 characters the summary shows its length, warning past 72, and
	# never blocks the commit.
	var count: Label = box.summary_count()
	box.set_message("a".repeat(50), "")
	expect(not count.visible, "50 characters show no count")
	box.set_message("a".repeat(51), "")
	expect(count.visible and count.text == "51", "51 characters show the count")
	expect_eq(count.theme_type_variation, &"CommitSummaryCount", "51 characters: muted count")
	box.set_message("a".repeat(72), "")
	expect_eq(count.theme_type_variation, &"CommitSummaryCount", "72 characters: still muted")
	box.set_message("é".repeat(73), "")
	expect(count.text == "73", "the count is in characters, not bytes")
	expect_eq(count.theme_type_variation, &"CommitSummaryCountLong", "73 characters: warning count")
	expect(count.get_theme_color(&"font_color") != box.get_theme_color(&"font_color", &"DimLabel"),
			"the warning count has its own colour")
	expect(box.can_commit(), "a long summary can still be committed")
	box.set_message("", "")
	expect(not count.visible, "an empty summary hides the count")

	# The checkboxes are the only multi-file selection: Ctrl/Shift clicks and
	# Shift+arrows keep one row highlighted, a checkbox click highlights its row.
	_click(list, 0, false, true)
	expect_eq(list.selected_rows(), PackedInt32Array([0]), "Ctrl+click highlights one row")
	_click(list, 1, false, false, true)
	expect_eq(list.selected_rows(), PackedInt32Array([1]), "Shift+click highlights one row")
	press("Shift+Up")
	expect_eq(list.selected_rows(), PackedInt32Array([0]), "Shift+Up highlights one row")
	expect(await wait_until(func() -> bool: return String(list.row(1).get("pick", "")) == "all"),
			"the list shows notes.txt included")
	_click(list, 1, true)
	expect_eq(list.cursor, 1, "a checkbox click moves the cursor to its row")
	expect_eq(list.selected_rows(), PackedInt32Array([1]), "a checkbox click highlights its row")
	expect(await wait_until(func() -> bool: return session.picked_count() == 1), "and toggles its file")
	expect(await wait_until(func() -> bool: return String(list.row(1).get("pick", "")) == "none"),
			"the list shows notes.txt left out")
	_click(list, 1, true)
	expect(await wait_until(func() -> bool: return session.picked_count() == 2), "a second click includes it again")
	_click(list, 0, false, false, false, MOUSE_BUTTON_RIGHT)
	var labels: PackedStringArray = view.menu_labels()
	expect(not "Include or leave out the selection" in labels, "the files' menu has no selection toggle: %s" % labels)
	var open_in: ActionMenu = view.context_menu().submenu("Open in")
	expect(open_in != null and open_in.labels() == PackedStringArray(["Default app", "Other app…"]),
			"Open in ▸ has the default app and Other app…: %s" % view.context_menu().labels())
	expect(labels.find("Open in") == 0 and labels.find("Show in file manager") < labels.find("Copy path")
			and labels.find("Copy path") < labels.find("Open in Files")
			and labels.find("Open in Files") < labels.find("Commit history")
			and labels.find("Commit history") < labels.find("Ignore") and labels.find("Ignore") < labels.find("Shelve…")
			and labels.find("Shelve…") < labels.find("Discard…"),
			"the files' menu goes open, places, ignore, then shelve and discard: %s" % labels)
	expect(not "Shelve all…" in labels and not "Discard all…" in labels, "and acts on its file only")
	view.context_menu().hide()

	# Off a file's menu, Shelve… and Discard… take the checked files, not the
	# highlight; Delete (a shortcut) takes the highlighted file.
	var discard_form: FormDialog = page.ops().form()
	session.pick_files(PackedStringArray(["app.txt"]), false)
	expect(await wait_until(func() -> bool: return session.picked_count() == 1), "only notes.txt is checked")
	expect_eq(list.selected_rows(), PackedInt32Array([0]), "while app.txt is highlighted")
	view.list_header().context_menu_requested.emit(Vector2.ZERO)
	expect_eq(view.menu_labels(), PackedStringArray(["New commit group", "Absorb changes…", "Shelve 1 file…", "Discard 1 file…"]),
			"the header's menu counts the checked files")
	view.context_menu().hide()
	var palette: CommandPalette = _main.palette()
	palette.open()
	palette.set_query("changes: discard 1")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["Changes: Discard 1 file…"]),
			"the palette counts the checked files: %s" % palette.visible_labels())
	expect_eq(palette.visible_details().slice(0, 1), PackedStringArray([""]),
			"without Delete, which takes the highlighted file")
	palette.set_query("shelves: shelve 1")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["Shelves: Shelve 1 file…"]),
			"Shelve… counts too: %s" % palette.visible_labels())
	# A counted entry ranks as its plain label, so its length does not push
	# it below shorter labels with the same word.
	for typed: String in ["discard", "disc"]:
		palette.set_query(typed)
		expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["Changes: Discard 1 file…"]),
				"\"%s\" lists the counted Discard first: %s" % [typed, palette.visible_labels()])
	palette.set_query("shelve")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["Shelves: Shelve 1 file…"]),
			"\"shelve\" lists the counted Shelve first: %s" % palette.visible_labels())
	palette.close()
	expect("Shelve 1 file…" in _main.menu_bar().labels("Repository"),
			"so does Repository → Shelve…: %s" % _main.menu_bar().labels("Repository"))
	expect(Actions.run_action(&"changes.discard"), "Discard… runs from the palette")
	expect(discard_form.visible and discard_form.title == "Discard changes", "it asks with the discard form")
	expect_eq(discard_form.item_texts(), PackedStringArray(["notes.txt"]), "the checked file, not the highlighted one")
	expect_eq(discard_form.item_facts("file"), PackedStringArray(["new file"]), "an untracked file is marked new")
	discard_form.hide()
	list.grab_focus()
	press("Delete")
	expect(discard_form.visible, "Delete asks too")
	expect_eq(discard_form.item_texts(), PackedStringArray(["app.txt"]), "Delete takes the highlighted file")
	discard_form.hide()
	list.context_menu_requested.emit(list.cursor, Vector2.ZERO)
	expect(view.context_menu().press_id(&"changes.discard"), "the file's Discard… runs")
	expect_eq(discard_form.item_texts(), PackedStringArray(["app.txt"]), "a file's menu takes its file")
	discard_form.hide()
	session.pick_all(false)
	expect(await wait_until(func() -> bool: return session.picked_count() == 0), "nothing is checked")
	view.list_header().context_menu_requested.emit(Vector2.ZERO)
	expect_eq(view.menu_labels(), PackedStringArray(["New commit group", "Absorb changes…", "Shelve all…", "Discard all…"]),
			"with nothing checked they take every listed file")
	view.context_menu().hide()
	palette.open()
	palette.set_query("changes: discard all")
	expect_eq(palette.visible_labels().slice(0, 1), PackedStringArray(["Changes: Discard all…"]),
			"the palette says all with nothing checked: %s" % palette.visible_labels())
	palette.close()
	expect(Actions.run_action(&"changes.discard"), "Discard… with nothing checked runs")
	expect_eq(discard_form.item_texts(), PackedStringArray(["app.txt", "notes.txt"]), "and lists every file")
	expect_eq(discard_form.get_ok_button().text, "Discard 2 files", "its button counts them")
	discard_form.hide()
	session.pick_all(true)
	expect(await wait_until(func() -> bool: return session.picked_count() == 2), "both are checked again")
	view.diff_view().context_menu_requested.emit(0, Vector2.ZERO)
	expect(not view.menu_labels().is_empty() and not "Include or leave out the selection" in view.menu_labels(),
			"the diff's menu has no selection toggle: %s" % view.menu_labels())
	view.context_menu().hide()

	# Write the message and commit.
	press("Ctrl+Shift+M")
	type_text("Add notes")
	press("Enter")
	type_text("Body line")
	expect_eq(box.summary(), "Add notes", "summary typed")
	expect_eq(box.body(), "Body line", "body typed")
	press("Ctrl+Enter")
	var committed: bool = await wait_until(func() -> bool:
		return not box.is_busy() and box.summary().is_empty() and session.change_count() == 0)
	expect(committed, "Ctrl+Enter commits and clears the message (output: %s)" % box.output_text())
	# A hidden history waits to reload until it is shown.
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return _head_subject(session) == "Add notes"), "graph shows the new commit")
	var commits: int = session.graph_row_count()
	page.show_view(WorktreeView.View.CHANGES)

	# Nothing left: suggested actions replace the diff.
	var empty: EmptyState = view.empty_state()
	expect(await wait_until(func() -> bool: return empty.visible), "the empty state shows")
	expect_eq(empty.title(), "No local changes", "it says there is nothing to commit")
	expect("New worktree" in empty.button_labels(), "it suggests a new worktree: %s" % [empty.button_labels()])
	expect(await wait_until(func() -> bool: return not badge.visible), "no badge without changes")

	var amend_header: HBoxContainer = view.get_node("%AmendHeader") as HBoxContainer
	var amend_title: Label = view.get_node("%AmendTitle") as Label
	var cancel: Button = view.get_node("%CancelAmend") as Button
	expect(not amend_header.visible, "normal commits have no amend header")
	expect(view.find_child("Amend", true, false) == null, "there is no permanent amend checkbox")
	box.set_message("Next task", "Keep this draft")
	# Amend from Changes takes the last commit, also while typing.
	box.focus_summary()
	press("Ctrl+Shift+A")
	expect(await wait_until(func() -> bool: return box.is_amend() and box.can_commit()), "Ctrl+Shift+A amends from Changes")
	expect(not "Amend…" in _more_labels(box), "the ▾ has no Amend while amending")
	expect(not "Commit empty" in _more_labels(box), "nor Commit empty")
	box.cancel_amend()
	expect_eq([box.summary(), box.body()], ["Next task", "Keep this draft"], "Cancel brings the draft back")
	await _check_empty_and_sign_off(session, box, repo)
	box.set_message("Next task", "Keep this draft")
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	history.commit_list().select_only(1)
	history.commit_menu_requested.emit(Vector2(100.0, 100.0))
	expect(not "Amend…" in page.menu_labels(), "older commits do not offer Amend")
	page.close_menu()
	history.commit_list().select_only(0)
	history.commit_menu_requested.emit(Vector2(100.0, 100.0))
	expect("Amend…" in page.menu_labels(), "HEAD offers Amend")
	expect(page.press_menu("Amend…"), "the History context menu starts amend")
	expect_eq(page.view, WorktreeView.View.CHANGES, "amend opens Changes")
	expect(box.is_amend(), "amend mode is active")
	expect(not box.can_commit(), "commit waits for HEAD's message")
	expect(await wait_until(func() -> bool: return box.summary() == "Add notes"), "amend replaces a nonempty draft with HEAD's summary")
	expect_eq(box.body(), "Body line", "amend loads HEAD's body")
	expect(amend_header.visible, "the temporary amend header shows")
	expect_eq(amend_title.text, "Amending “Add notes”", "the indicator names the commit, not its hash")
	expect_eq(cancel.text, "Cancel", "the exit is labelled Cancel")
	expect_eq(box.button_text(), "Save amended commit", "the primary button is explicit")
	expect_eq(session.change_count(), 2, "amend reopens both original committed files")
	expect_eq(session.picked_count(), 2, "original committed changes start included")
	expect(session.is_amending(), "the core amend session is active")
	expect(box._amend_hint.visible, "amend explains that unchecked changes stay uncommitted")
	expect(not empty.visible, "the empty state yields to the original commit's changes")
	var original_row: Dictionary = session.change_rows(session.change_index("notes.txt"), 1)[0]
	expect(bool(original_row.get("in_original_commit", false)), "original files are identified")
	expect(await wait_until(func() -> bool: return session.diff_info().get("kind", "") == "amend"), "the Changes diff uses the amend baseline")
	expect(not session.can_apply_lines("discard"), "parent-relative lines cannot accidentally be discarded")
	box.set_message("An edited amend", "Not the ordinary draft")
	cancel.pressed.emit()
	expect(not box.is_amend() and not amend_header.visible, "Cancel returns to normal mode")
	expect_eq(box.summary(), "Next task", "Cancel restores the ordinary summary even after edits")
	expect_eq(box.body(), "Keep this draft", "Cancel restores the ordinary body")

	page.show_view(WorktreeView.View.HISTORY)
	press("Ctrl+Shift+A")
	expect(box.is_amend(), "the shortcut starts amend from selected HEAD")
	Actions.run_action(&"changes.cancel_amend")
	expect_eq(box.summary(), "Next task", "cancelling while loading restores the draft")
	expect(await wait_until(func() -> bool: return box.can_amend()), "the cancelled message read finishes")
	expect_eq(box.summary(), "Next task", "a late message cannot overwrite the restored draft")
	page.show_view(WorktreeView.View.HISTORY)
	press("Ctrl+Shift+A")
	expect(await wait_until(func() -> bool: return box.summary() == "Add notes"), "HEAD message loads again")
	box.set_message("Add notes (amended)", "Body line")
	# The amend's files load after its message (late watcher events re-read
	# them on slow runners); a press before that does nothing.
	expect(await wait_until(func() -> bool: return box.can_commit()), "the amend is ready: %s" % box.block_reason())
	press("Ctrl+Enter")
	expect(not Actions.is_enabled(&"changes.cancel_amend"), "Cancel is unavailable during submission")
	committed = await wait_until(func() -> bool: return not box.is_busy() and not box.is_amend())
	expect(committed, "message-only amend finished (output: %s)" % box.output_text())
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return _head_subject(session) == "Add notes (amended)"),
			"graph shows the amended commit: %s" % _head_subject(session))
	expect_eq(session.graph_row_count(), commits, "amending does not add a commit")
	expect_eq(box.summary(), "Next task", "successful amend restores the ordinary draft")
	expect_eq(box.body(), "Keep this draft", "successful amend restores the draft body")

	# A rejecting pre-commit hook keeps amend mode, its message and output.
	var hook_path: String = repo.path_join(".git/hooks/pre-commit")
	var hook: FileAccess = FileAccess.open(hook_path, FileAccess.WRITE)
	hook.store_string("#!/bin/sh\necho 'hook says no' >&2\nexit 1\n")
	hook.close()
	FileAccess.set_unix_permissions(hook_path, FileAccess.UNIX_EXECUTE_OWNER | FileAccess.UNIX_READ_OWNER | FileAccess.UNIX_WRITE_OWNER)
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool:
		var head: String = String(session.status().get("oid", ""))
		for row: int in history.commit_list().row_count():
			if history.commit_list().hash_at(row) == head:
				history.commit_list().select_only(row)
				return Actions.is_enabled(&"commit.amend")
		return false), "the amended HEAD is refreshed and available before another amend")
	press("Ctrl+Shift+A")
	# Commit is disabled until the amend has loaded its files, and a press
	# before that does nothing.
	expect(await wait_until(func() -> bool: return box.summary() == "Add notes (amended)" and box.can_commit()),
			"HEAD message loads before hook rejection")
	press("Ctrl+Enter")
	var rejected: bool = await wait_until(func() -> bool: return not box.is_busy() and box.output_text().contains("hook says no"))
	expect(rejected, "hook output is shown: %s" % box.output_text())
	expect(box.is_amend(), "a rejected amend stays in amend mode")
	expect(box.can_commit_anyway(), "a hook's rejection offers Commit anyway")
	expect_eq(box.summary(), "Add notes (amended)", "message kept after a failed commit")
	DirAccess.remove_absolute(hook_path)
	cancel.pressed.emit()
	expect_eq(box.summary(), "Next task", "cancelling a failed amend restores the draft")
	expect(not box.can_commit_anyway(), "Commit anyway goes with the amend")

	var prepare_finished: Array[bool] = [false]
	session.job_finished.connect(func(_job: int, label: String, _ok: bool, _error: Dictionary) -> void:
		if label == "prepare amend":
			prepare_finished[0] = true)
	box.begin_amend({"hash": String(session.status().get("oid", "")), "subject": "Add notes (amended)"})
	var message_job: int = box._message_job
	expect(message_job >= 0, "amend preparation started")
	box._on_job_finished(message_job, "prepare amend", false, {"title": "Message read failed"})
	expect(not box.is_amend(), "a failed preparation exits amend mode")
	expect_eq(box.summary(), "Next task", "a failed preparation preserves the draft")
	expect_eq(box.output_text(), "Message read failed", "a failed preparation is explained")
	expect(await wait_until(func() -> bool: return prepare_finished[0]), "the cancelled preparation finishes")
	expect(not session.is_amending(), "an obsolete preparation cannot reopen amend")
	expect_eq(box.summary(), "Next task", "the obsolete result does not overwrite the draft")

	var fetched: Array[bool] = [false]
	var pushed: Array[bool] = [false]
	session.job_finished.connect(func(_job: int, label: String, ok: bool, _error: Dictionary) -> void:
		if label == "fetch":
			fetched[0] = ok
		elif label == "push":
			pushed[0] = ok)
	expect(session.fetch() >= 0, "fetch starts against the fixture's local-only remote")
	# The lease is where the refs last saw the remote branch: wait for the
	# refs the fetch brought too (an older origin/main is refused as stale).
	var lease_before: String = session.push_lease()
	expect(await wait_until(func() -> bool: return fetched[0] and session.push_lease() != lease_before),
			"the local remote is fetched before the lease-protected fixture push")
	expect(session.push(true) >= 0, "push starts against the throwaway local remote")
	expect(await wait_until(func() -> bool: return pushed[0] and session.amend_requires_force_push()), "the fixture HEAD is known to be pushed")
	session.pick_all(false)
	box.begin_amend({"hash": String(session.status().get("oid", "")), "subject": "Add notes (amended)"})
	expect(await wait_until(func() -> bool: return box.can_commit()), "pushed commit loads for amend")
	expect(box._amend_warning.visible, "a pushed commit has a persistent warning")
	# Nothing is picked: with the same message, an amend in the same second
	# as the commit it replaces would recreate it exactly and leave HEAD.
	box.set_message(box.summary(), "Amended after the push.")
	var pushed_head: String = String(session.status().get("oid", ""))
	expect(not box.commit(), "saving a pushed commit first asks for confirmation")
	expect(box._amend_confirm.visible, "the pushed-commit confirmation is visible")
	expect(not box.is_busy(), "no write starts before confirmation")
	expect_eq(String(session.status().get("oid", "")), pushed_head, "asking for confirmation leaves HEAD untouched")
	box._amend_confirm.hide()
	box._amend_confirm.confirmed.emit()
	var amended: bool = await wait_until(func() -> bool: return not box.is_busy() and not box.is_amend() \
			and String(session.status().get("oid", "")) != pushed_head and session.graph_row_count() > 0 \
			and box.can_amend())
	expect(amended, "confirming saves and refreshes the amended pushed commit locally" + ("" if amended else \
			" (busy=%s amend=%s head_moved=%s graph_rows=%d can_amend=%s output=%s)" % [box.is_busy(),
			box.is_amend(), String(session.status().get("oid", "")) != pushed_head, session.graph_row_count(),
			box.can_amend(), box.output_text().replace("\n", " ")]))

	var old_head: String = String(session.status().get("oid", ""))
	box.begin_amend({"hash": old_head, "subject": "Add notes (amended)"})
	expect(await wait_until(func() -> bool: return box.summary() == "Add notes (amended)" \
			and _head_subject(session) == "Add notes (amended)"), "amend and the graph load before HEAD changes")
	var oldest: Dictionary = session.graph_rows(session.graph_row_count() - 1, 1)[0]
	expect(session.checkout_commit(String(oldest["hash"]), "keep") >= 0, "another checkout starts on the fixture")
	expect(await wait_until(func() -> bool:
		return String(session.status().get("oid", "")) != old_head and not box.is_amend()),
			"a changed HEAD exits stale amend mode")
	expect_eq(box.summary(), "Next task", "a changed HEAD preserves the ordinary draft")

	press("Alt+2")
	expect_eq(page.view, WorktreeView.View.HISTORY, "Alt+2 shows history")
	while _main.tab_count() > 0:
		_main.close_tab(0)
	_main.queue_free()
	await get_tree().process_frame


## Sends a press to `row` of `list`: on its checkbox or in the middle of the row.
func _click(list: ChangeList, row: int, on_pick: bool, ctrl: bool = false, shift: bool = false,
		button: MouseButton = MOUSE_BUTTON_LEFT) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = button
	event.pressed = true
	event.ctrl_pressed = ctrl
	event.shift_pressed = shift
	var x: float = 2.0 if on_pick else list.content_width() * 0.5
	event.position = Vector2(x, (row + 0.5) * list.row_height() - list.scroll_offset())
	list._gui_input(event)


func _diff_has(diff: DiffView, needle: String) -> bool:
	for i: int in diff.row_count():
		if diff.line_text(i).contains(needle):
			return true
	return false


func _head_subject(session: RepoSession) -> String:
	var rows: Array[Dictionary] = session.graph_rows(0, 1)
	return String(rows[0]["subject"]) if not rows.is_empty() else ""


func _more_labels(box: CommitBox) -> PackedStringArray:
	box.open_more_menu()
	var labels: PackedStringArray = box.more_menu().labels()
	box.more_menu().hide()
	return labels


## The ▾ with nothing to commit: clickable beside the greyed button, with
## Commit empty waiting for a summary and Sign off kept per repository.
func _check_empty_and_sign_off(session: RepoSession, box: CommitBox, repo: String) -> void:
	var labels: PackedStringArray = _more_labels(box)
	for label: String in ["Commit and push", "Commit empty", "Amend…", "Sign off"]:
		expect(label in labels, "the ▾ offers %s: %s" % [label, labels])
	expect(not box.can_commit() and not box.more_button().disabled, "the ▾ opens while the button is greyed")
	box.set_message("", "")
	expect(not Actions.is_enabled(&"changes.commit_empty"), "Commit empty waits for a summary")
	expect_eq(box.empty_block_reason(), "Write a summary", "and says so")

	expect(Actions.run_action(&"changes.sign_off"), "Sign off turns on")
	expect(session.sign_off() and Actions.get_action(&"changes.sign_off").is_checked(), "it is on for the repository")
	expect(await wait_until(func() -> bool:
		return (box.get_node("%CommitButton") as Button).tooltip_text.contains("Signed off")), "the button's tooltip says so")
	box.set_message("Run CI again", "")
	var head: String = String(session.status().get("oid", ""))
	expect(Actions.run_action(&"changes.commit_empty"), "Commit empty starts")
	expect(await wait_until(func() -> bool:
		return not box.is_busy() and String(session.status().get("oid", "")) != head), "an empty commit is made")
	var output: Array = []
	OS.execute("git", ["-C", repo, "log", "-1", "--format=%s|%(trailers:key=Signed-off-by,valueonly)"], output)
	expect(String(output[0]).begins_with("Run CI again|") and String(output[0]).contains("@"), "signed off: %s" % output[0])
	Actions.run_action(&"changes.sign_off")
	expect(not session.sign_off(), "Sign off turns off again")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.undo")), "the empty commit can be undone")
	Actions.run_action(&"commit.undo")
	expect(await wait_until(func() -> bool: return String(session.status().get("oid", "")) == head), "Undo takes it back")
