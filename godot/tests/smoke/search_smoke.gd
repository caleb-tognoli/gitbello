extends SmokeTest
## Search in repo. Ctrl+Shift+F opens the Search tab (Fetch moved to
## Ctrl+Shift+R) with the selected text, the field focused; a search's results
## (a file header, its matching lines, the count in the field), the preview
## of the selected match with its marks, no match and its empty state,
## untracked files searched always (their header's status icon, Blame greyed
## on one; a changed file's `M`), Include ignored, Regex and Match case, path
## chips (pasted `path:` and `-path:`, the + menu, ×), folding (a header click, Left, Collapse all / Expand all),
## Copy results and Copy file paths, F3 / Shift+F3, the menu, Blame at this
## line opening File history, a commit's search from History's menu with
## its subject's chip in the preview's bar (no status icons), the quiet rerun after an edit, Context lines
## (muted rows around the matches, a gap between groups, Up/Down skipping
## them, a click selecting the match, Copy results), files matching by name
## (a name-only row with its marks, selected first and previewed from the
## top, Enter opening Blame, Whole word, File names off and Clear options,
## greyed under Regex, F3 from a name to a line), the tab's ×, and the
## options and last search (text, path chips, version) a new view starts with, Replace (Ctrl+H, the
## struck matches and their replacements, Enter, Undo, Replace all's toast,
## greyed in a commit), typing in the preview (the draft, the dots, a match
## in another file asking, Save file, the replacements' columns, a commit's
## preview read-only), Find in file over the preview and the strip of matches
## (`_check_preview_find`). On CLI fixture `repo-21`
## (README.md `# repo 21`, app.txt `local edit` over `v2`, untracked
## notes.txt); it edits app.txt, adds an ignored hidden.log and untracked
## rep.txt, typed.txt, other.txt and ctx.txt (deleted again) and saves Search's options (put back at the end).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("search_smoke: no --fixtures, skipped")
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var repo: String = fixtures.path_join("repo-21")
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opens")
	var worktree: WorktreeView = page.active_view()
	var search: SearchView = worktree.search()
	var list: SearchResultsList = search.results()

	# Where its actions work, and the keys.
	expect_eq(ActionRegistry.context_for(&"search.open"), ActionRegistry.GLOBAL, "Search opens anywhere")
	expect_eq(ActionRegistry.context_for(&"search.next_match"), &"Search", "its steps work in the view")
	expect(ActionRegistry.contexts_overlap(&"Diff", &"Search"), "the preview is a diff inside Search")
	expect_eq(Actions.shortcuts(&"search.open"), PackedStringArray(["Ctrl+Shift+F"]), "Ctrl+Shift+F searches")
	expect_eq(Actions.shortcuts(&"sync.fetch"), PackedStringArray(["Ctrl+Shift+R"]), "Fetch moved to Ctrl+Shift+R")
	for action: ActionRegistry.Action in Actions.with_shortcuts():
		if String(action.id).begins_with("search.") or action.id in [&"view.search", &"sync.fetch"]:
			for text: String in action.default_shortcuts:
				expect(Actions.conflicts(action.id, text).is_empty(), "default %s of %s clashes" % [text, action.id])
	expect(not worktree.search_button().visible, "no Search tab before a search")
	expect(Actions.is_enabled(&"view.search"), "View → Search opens it without a search")

	# Ctrl+Shift+F: the tab, the field focused, nothing searched yet.
	page.show_view(WorktreeView.View.CHANGES)
	press("Ctrl+Shift+F")
	expect_eq(page.view, WorktreeView.View.SEARCH, "Ctrl+Shift+F shows Search")
	expect(worktree.search_button().visible and worktree.search_button().button_pressed, "its tab shows, pressed")
	await get_tree().process_frame
	expect(search.field().text_box().has_focus(), "the field has the focus")
	expect(search.empty_state().visible, "an empty field says what to do")
	expect_eq(search.empty_state().title_key(), "Search the files", "it asks for text")

	# A word in README.md: its header and line, the count, the preview.
	await _search(search, "repo")
	var info: Dictionary = search.info()
	expect_eq([int(info["files"]), int(info["lines"]), int(info["matches"])], [1, 1, 1], "one match: %s" % info)
	expect_eq(list.row_count(), 2, "a header and a line")
	expect(list.is_file_row(0), "the file's header first")
	expect_eq(list.path_at(0), "README.md", "names the file")
	var line: Dictionary = list.row_data(1)
	expect_eq(int(line["number"]), 1, "the match is on line 1")
	expect_eq(Array(line["ranges"] as PackedInt32Array), [2, 6], "and the match sits after `# `")
	expect_eq(SearchResultsList.shown_text({"text": "    a b", "ranges": PackedInt32Array([4, 5])}),
			{"text": "a b", "ranges": PackedInt32Array([0, 1]), "new_ranges": PackedInt32Array()},
			"leading blanks are dropped from the rows")
	expect_eq(search.field().count_text(), "1", "the field counts the matches")
	expect(await wait_until(func() -> bool: return int(search.info()["selected"]) == 0), "the first match is selected")
	expect(await wait_until(func() -> bool:
		return String(session.repo_search_preview_info().get("state", "")) == "text"), "its file is previewed")
	expect(await wait_until(func() -> bool: return search.preview().visible and search.preview().row_count() == 1),
			"the preview shows the file")
	var shown: Dictionary = search.preview().row_data(0)
	expect_eq(Array(shown.get("marks", PackedInt32Array()) as PackedInt32Array), [2, 6], "its match is marked")
	expect(bool(shown.get("current", false)), "on the selected match's line")

	# No match; Match case; Regex.
	await _search(search, "nothing like this")
	expect(search.empty_state().visible and search.empty_state().title_key() == "No matches", "no match says so")
	expect_eq(search.field().count_text(), "0", "and counts none")
	expect(not Actions.is_enabled(&"search.copy_results"), "nothing to copy")
	expect_eq(Actions.disabled_reason(&"search.copy_paths"), tr("No matches"), "and it says why")
	await _search(search, "REPO")
	expect_eq(int(search.info()["matches"]), 1, "case is ignored by default")
	search.field().set_option("match_case", true)
	await _settle(search)
	expect_eq(int(search.info()["matches"]), 0, "Match case: REPO is not repo")
	expect(bool(Core.search_options()["match_case"]), "Match case is saved")
	expect(search.empty_state().button_labels().has(tr("Clear options")), "the empty state clears the options")
	expect(Actions.run_action(&"search.clear_options"), "Clear search options runs")
	await _settle(search)
	expect_eq(int(search.info()["matches"]), 1, "back to one match")
	expect(not bool(Core.search_options()["match_case"]), "and saved off")
	await _search(search, "re.o")
	expect_eq(int(search.info()["matches"]), 0, "a dot is a dot without Regex")
	search.field().set_option("regex", true)
	await _settle(search)
	expect_eq(int(search.info()["matches"]), 1, "and any character with it")
	search.field().set_option("regex", false)

	# Files matching by name: README.md for "rdm", no line says it.
	await _search(search, "rdm")
	info = search.info()
	expect_eq([int(info["names"]), int(info["lines"]), int(info["matches"])], [1, 0, 1], "one name: %s" % info)
	expect_eq(list.row_count(), 1, "its header alone")
	expect(bool(list.row_data(0).get("name_only", false)), "a name-only row")
	expect_eq(Array(list.row_data(0).get("name_ranges", PackedInt32Array()) as PackedInt32Array), [0, 1, 3, 5],
			"R and DM marked")
	expect_eq(search.field().count_text(), "1", "the name counts as a match")
	expect(await wait_until(func() -> bool: return int(search.info()["selected_name"]) == 0), "the name is selected")
	expect_eq(int(search.info()["selected"]), -1, "no line is")
	expect(await wait_until(func() -> bool: return search.preview().visible and search.preview().row_count() > 0),
			"the file is previewed")
	expect(Actions.is_enabled(&"search.next_match"), "F3 steps over names too")
	list.grab_focus()
	list.put_cursor(0)
	press("Enter")
	expect_eq(page.view, WorktreeView.View.FILES, "Enter on the name opens Files")
	expect_eq(worktree.files_view().current_path(), "README.md", "on README.md")
	page.show_view(WorktreeView.View.SEARCH)
	search.field().set_option("whole_word", true)
	await _search(search, "readme")
	expect_eq(int(search.info()["names"]), 1, "Whole word takes the name without its extension")
	await _search(search, "read")
	expect_eq(int(search.info()["names"]), 0, "but not part of it")
	search.field().set_option("whole_word", false)
	await _settle(search)
	search.field().set_option("names", false)
	await _search(search, "rdm")
	expect_eq(int(search.info()["matches"]), 0, "File names off: contents only")
	expect(not bool(Core.search_options()["names"]), "File names is saved off")
	expect_eq(search.field().options_badge().count, 1, "the badge counts it off")
	expect(search.empty_state().button_labels().has(tr("Clear options")), "the empty state clears it")
	expect(Actions.run_action(&"search.clear_options"), "Clear search options turns it back on")
	await _settle(search)
	expect_eq(int(search.info()["names"]), 1, "README.md again")
	search.field().set_option("regex", true)
	expect_eq(search.field().options_popover().disabled_reason("names"), "Not with Regex", "File names greys under Regex")
	await _settle(search)
	expect_eq(int(search.info()["names"]), 0, "and matches no name")
	search.field().set_option("regex", false)
	expect_eq(search.field().options_popover().disabled_reason("names"), "", "back without Regex")

	# Untracked files are always searched: notes.txt, marked new, which
	# Blame cannot open. No Include untracked option any more.
	expect(search.field().options_popover().control("untracked") == null, "no Include untracked option")
	await _search(search, "untracked")
	expect_eq(int(search.info()["matches"]), 1, "notes.txt is searched though git does not track it")
	expect_eq(list.path_at(0), "notes.txt", "in notes.txt")
	expect_eq(String(list.row_data(0).get("code", "")), "?", "its header marks it untracked")
	expect(await wait_until(func() -> bool: return int(search.info()["selected"]) == 0), "its line is selected")
	expect(not Actions.is_enabled(&"file_history.open"), "no File history for an untracked file")
	expect_eq(Actions.disabled_reason(&"file_history.open"), tr("Not committed yet"), "and it says why")
	await _search(search, "local")
	expect_eq(String(list.row_data(0).get("code", "")), "M", "app.txt's header marks it modified")
	await _search(search, "repo")
	expect_eq(String(list.row_data(0).get("code", "")), "", "README.md has no local changes: no icon")

	# Include ignored: a file the excludes hide too.
	write_file(repo.path_join(".git/info/exclude"), "hidden.log\n")
	write_file(repo.path_join("hidden.log"), "untracked and ignored\n")
	await _search(search, "untracked")
	expect_eq(int(search.info()["matches"]), 1, "ignored files are left out by default")
	search.field().set_option("ignored", true)
	await _settle(search)
	expect_eq(int(search.info()["matches"]), 2, "Include ignored finds hidden.log and notes.txt: %s" % search.info())
	expect(bool(Core.search_options()["ignored"]), "Include ignored is saved")
	search.field().set_option("ignored", false)

	# Three files: folding by a click, Left, and Collapse all / Expand all.
	await _search(search, "e")
	info = search.info()
	expect_eq(int(info["files"]), 3, "README.md, app.txt and notes.txt: %s" % info)
	var files: int = int(info["files"])
	var all_rows: int = list.row_count()
	expect(Actions.is_enabled(&"search.collapse_all") and not Actions.is_enabled(&"search.expand_all"),
			"Collapse all, not Expand all, while every file is open")
	expect(Actions.run_action(&"search.collapse_all"), "Collapse all runs")
	expect(await wait_until(func() -> bool: return list.row_count() == files), "only the headers are left")
	expect(Actions.run_action(&"search.expand_all"), "Expand all runs")
	expect(await wait_until(func() -> bool: return list.row_count() == all_rows), "every line is back")

	# Copy results and Copy file paths: repo-relative, every file.
	var copied: Array[String] = []
	var clipboard: Callable = Main.clipboard
	Main.clipboard = func(text: String) -> void: copied.append(text)
	expect(Actions.run_action(&"search.copy_paths"), "Copy file paths runs")
	var headers: String = ""
	for row: int in list.row_count():
		if list.is_file_row(row):
			headers += list.path_at(row) + "\n"
	expect_eq(copied.back(), headers, "each file once, in the list's order")
	expect(Actions.run_action(&"search.copy_results"), "Copy results runs")
	var copied_lines: PackedStringArray = String(copied.back()).split("\n", false)
	expect_eq(copied_lines.size(), int(info["lines"]), "a line per matching line")
	expect_eq(copied_lines[0], "%s:%d: %s" % [list.path_at(0), int(list.row_data(1)["number"]),
			String(list.row_data(1)["text"])], "as path:line: text")
	Main.clipboard = clipboard
	var first_lines: int = 0
	while first_lines + 1 < list.row_count() and not list.is_file_row(first_lines + 1):
		first_lines += 1
	list.grab_focus()
	list.put_cursor(1)
	press("Left")
	expect(await wait_until(func() -> bool: return list.row_count() == all_rows - first_lines),
			"Left folds the cursor's file")
	expect_eq(list.cursor, 0, "the cursor goes to its header")
	press("Right")
	expect(await wait_until(func() -> bool: return list.row_count() == all_rows), "Right opens it again")

	# F3 and Shift+F3 step through the matches, wrapping: README.md's name
	# (its name has an e) comes first, then its line.
	search.step(true)
	search.step(false)
	expect(await wait_until(func() -> bool: return int(search.info()["selected_name"]) == 0), "on README.md's name")
	press("F3")
	expect(await wait_until(func() -> bool: return int(search.info()["selected"]) == 0), "F3 steps on to its line")
	expect_eq(int(search.info()["selected_name"]), -1, "off the name")
	press("Shift+F3")
	expect(await wait_until(func() -> bool: return int(search.info()["selected_name"]) == 0), "Shift+F3 steps back")
	press("Shift+F3")
	var last_line: int = list.line_at(list.row_count() - 1)
	expect(await wait_until(func() -> bool: return int(search.info()["selected"]) == last_line),
			"and wraps to the last line listed")

	# The menu on a match, and File history at the match's line.
	await _search(search, "local")
	expect(await wait_until(func() -> bool: return int(search.info()["selected"]) == 0), "app.txt's line is selected")
	list.context_menu_requested.emit(1, Vector2(10, 10))
	var labels: PackedStringArray = search.menu().labels()
	expect(not labels.has("Blame at this line"), "no Blame entry beside File history: %s" % labels)
	for wanted: String in ["File history", "Open in", "Default app", "Show in file manager", "Copy path",
			"Copy results", "Copy file paths"]:
		expect(labels.has(tr(wanted)), "the menu has %s: %s" % [wanted, labels])
	search.menu().hide()
	expect(Actions.run_action(&"file_history.open"), "File history runs")
	expect_eq(page.view, WorktreeView.View.FILE, "it opens File history")
	expect(await wait_until(func() -> bool: return worktree.file_view().blame_view().row_count() > 0), "blaming the file")
	expect_eq(worktree.file_view().shown_path(), "app.txt", "on the match's file")
	page.show_view(WorktreeView.View.SEARCH)

	# A commit's tree: from History's menu, with the version's chip.
	var head: String = String(session.status().get("oid", ""))
	worktree.open_search("v2", {"oid": head, "subject": "Improve app"})
	await _settle(search)
	var chip: VersionChip = search.version_chip()
	expect(chip.visible and chip.text == "Improve app", "the preview's bar names the commit by its subject")
	expect_eq(int(search.info()["matches"]), 1, "HEAD's app.txt says v2")
	expect_eq(String(search.info()["rev"]), head, "searched in HEAD")
	expect_eq(String(list.row_data(0).get("code", "")), "", "a commit's files have no status icon")
	expect(await wait_until(func() -> bool:
		return String(session.repo_search_preview_info().get("rev", "")) == head),
			"the preview reads the commit's file")
	expect(not Actions.is_enabled(&"search.open_file"), "a commit's file is not on disk to open")
	var greyed: Dictionary = Menus.open_file(&"search.open_file", &"")
	expect_eq(greyed["entries"], [&"search.open_file"],
			"Open in ▸ lists no apps and no Other app… where Open is greyed")
	expect(not Actions.is_enabled(OpenWith.OTHER_APP), "Open with other app… is greyed too")
	expect_eq(Actions.get_action(OpenWith.OTHER_APP).disabled_reason(),
			Actions.get_action(&"search.open_file").disabled_reason(), "saying why Open is")
	search.set_scope({})
	await _settle(search)
	expect(not chip.visible, "the working copy has no chip")
	expect_eq(int(search.info()["matches"]), 0, "where app.txt says local edit")
	page.show_view(WorktreeView.View.HISTORY)
	var history: HistoryView = page.history()
	expect(await wait_until(func() -> bool: return history.commit_list().row_count() > 0), "History lists commits")
	# The first commit (the uncommitted changes' row comes before it).
	for row: int in 3:
		history.commit_list().select_only(row)
		if not history.selected_commit().is_empty():
			break
	expect(Actions.is_enabled(&"commit.search"), "Search in this commit… is offered on a commit")
	expect(Menus.commit().has(&"commit.search"), "in the commit's menu")
	expect(Actions.run_action(&"commit.search"), "it runs")
	expect_eq(page.view, WorktreeView.View.SEARCH, "and shows Search")
	expect(not search.searched_rev().is_empty(), "on that commit")
	search.set_scope({})

	# Path chips: pasted, read back by the field, removed by their ×.
	await _search(search, "edit")
	expect_eq(int(search.info()["matches"]), 1, "app.txt's edit line")
	search.field().set_text("edit -path:app.txt")
	expect_eq(search.filters(), PackedStringArray(["-path:app.txt"]), "a pasted path filter becomes a chip")
	expect_eq(search.field().text(), "edit", "the rest stays the text searched")
	expect_eq(FilterChips.chip_text(search.filter_chips().chips()[0]), "not app.txt", "a left-out path reads not")
	await _settle(search)
	expect_eq(int(search.info()["matches"]), 0, "app.txt is left out")
	search.filter_chips().add_button().pressed.emit()
	expect(search.filter_menu().visible and search.filter_menu().item_count == 2,
			"the + offers File or folder and Leave out file or folder")
	search.filter_menu().hide()
	expect(Actions.run_action(&"search.add_filter"), "Add file filter… runs")
	expect(search.filter_menu().visible, "and opens the kinds menu")
	search.filter_menu().id_pressed.emit(0)
	search.filter_menu().hide()
	expect_eq(search.field().text(), "edit path:", "a kind types its key")
	expect_eq(String(search.query()[0]), "edit", "a filter being typed is not searched")
	search.field().set_text("edit")
	var remove: Button = _chip_remove(search.filter_chips().chips()[0])
	remove.pressed.emit()
	expect(search.filters().is_empty(), "the chip's × removes it")
	await _settle(search)
	expect_eq(int(search.info()["matches"]), 1, "app.txt is searched again")
	search.start_filter("path")
	await _type_keys("ap")
	expect(await wait_until(func() -> bool: return search.filter_completion().tokens().has("path:app.txt")),
			"the paths complete the filter typed: %s" % search.filter_completion().tokens())
	press("Enter")
	expect_eq(search.filters(), PackedStringArray(["path:app.txt"]), "Enter picks the current path")
	expect_eq(search.field().text(), "edit", "the text searched stays")
	_chip_remove(search.filter_chips().chips()[0]).pressed.emit()
	await _settle(search)

	# Without text a path chip lists its files; only left-out paths, nothing.
	await _search(search, "path:app.txt ")
	expect_eq(search.filters(), PackedStringArray(["path:app.txt"]), "a path chip alone")
	info = search.info()
	expect(bool(info["files_only"]) and int(info["matches"]) == 1, "lists its file: %s" % info)
	expect(list.row_count() == 1 and list.is_name_row(0) and list.files_only, "as a name row, without the arrow's column")
	expect_eq(list.path_at(0), "app.txt", "app.txt")
	expect_eq(int(info["selected_row"]), 0, "selected")
	expect(await wait_until(func() -> bool:
			return String(session.repo_search_preview_info().get("path", "")) == "app.txt"), "and previewed")
	var listed: Dictionary = search.saved_state()
	expect_eq(String(listed.get("paths", "")), "path:app.txt", "a restart brings the chip back")
	_chip_remove(search.filter_chips().chips()[0]).pressed.emit()
	await _search(search, "-path:app.txt ")
	expect_eq(search.filters(), PackedStringArray(["-path:app.txt"]), "only a left-out path")
	expect(list.row_count() == 0 and search.saved_state().is_empty(), "searches nothing")
	_chip_remove(search.filter_chips().chips()[0]).pressed.emit()
	search.restore_state(listed)
	await _settle(search)
	expect(list.row_count() == 1 and search.field().text().is_empty(), "a saved listing comes back")
	_chip_remove(search.filter_chips().chips()[0]).pressed.emit()

	# The working copy's search runs again after an edit, quietly.
	await _search(search, "edit")
	expect_eq(int(search.info()["matches"]), 1, "one edit line")
	write_file(repo.path_join("app.txt"), "local edit\nanother edit\n")
	Actions.run_action(&"repo.refresh")
	expect(await wait_until(func() -> bool: return int(search.info()["matches"]) == 2), "the new line is found")
	expect(int(search.info()["selected"]) >= 0, "a match stays selected")
	search.field().set_option("whole_word", true)
	await _settle(search)

	# Replace (Ctrl+H): the row, each match struck with its replacement in
	# the list and the preview, Enter on a match, Edit → Undo, Replace all's
	# toast and its Undo, greyed on a commit's search.
	var rep: String = repo.path_join("rep.txt")
	write_file(rep, "foo one\nfoo two\n")
	await _search(search, "foo")
	expect_eq(int(search.info()["matches"]), 2, "two foos")
	expect_eq(ActionRegistry.context_for(&"diff.replace"), &"Changes", "Find's Ctrl+H types in Changes only")
	expect(Actions.is_enabled(&"search.replace"), "Replace in files is offered on the working copy")
	expect(not Actions.is_enabled(&"search.replace_all"), "Replace all waits for the row")
	press("Ctrl+H")
	expect(search.is_replacing() and search.replace_field().visible, "Ctrl+H opens the replace row")
	await get_tree().process_frame
	expect(search.replace_field().text_box().has_focus(), "with its field focused")
	search.replace_field().set_text("bar")
	expect(await wait_until(func() -> bool:
		return Array(list.row_data(1).get("new_ranges", PackedInt32Array()) as PackedInt32Array) == [3, 6]),
			"bar shows after foo: %s" % list.row_data(1))
	expect_eq(String(list.row_data(1)["text"]), "foobar one", "in the line's text")
	expect(list.replacing, "the list strikes the matches")
	expect(await wait_until(func() -> bool:
		search.preview().invalidate()
		return Array(search.preview().row_data(0).get("inserted", PackedInt32Array()) as PackedInt32Array) == [3, 6]),
			"and the preview: %s" % search.preview().row_data(0))
	expect(Actions.is_enabled(&"search.replace_all"), "Replace all is offered")
	list.grab_focus()
	list.put_cursor(1)
	press("Enter")
	expect(await wait_until(func() -> bool: return read_file(rep) == "bar one\nfoo two\n"),
			"Enter replaced that line only")
	expect(await wait_until(func() -> bool: return session.newest_undo() == "search_replace"), "Edit → Undo can take it back")
	expect(not Array(main.toasts().toast_texts()).any(func(text: String) -> bool: return text.begins_with("Replaced")),
			"one line replaced quietly: %s" % [main.toasts().toast_texts()])
	expect(Actions.run_action(&"edit.undo"), "Undo runs")
	expect(await wait_until(func() -> bool: return read_file(rep) == "foo one\nfoo two\n"),
			"the line is back")
	Actions.run_action(&"repo.refresh")
	expect(await wait_until(func() -> bool: return int(search.info()["matches"]) == 2), "both foos listed again")
	expect(Actions.run_action(&"search.replace_all"), "Replace all runs")
	expect(await wait_until(func() -> bool: return read_file(rep) == "bar one\nbar two\n"),
			"every foo replaced")
	var title: String = tr("Replaced %s in 1 file") % "2"
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts().has(title)),
			"a toast says so: %s" % [main.toasts().toast_texts()])
	search.undo_replace()
	expect(await wait_until(func() -> bool: return read_file(rep) == "foo one\nfoo two\n"),
			"its Undo puts the file back")
	expect(await wait_until(func() -> bool: return not main.toasts().toast_texts().has(title)),
			"and the toast goes with the undo")
	worktree.open_search("foo", {"oid": head, "subject": "Improve app"})
	await _settle(search)
	expect(not Actions.is_enabled(&"search.replace"), "no replace in a commit")
	expect_eq(Actions.disabled_reason(&"search.replace"), tr("Not the working copy"), "and it says why")
	expect(search.replace_buttons()[1].disabled, "the row's buttons grey")
	search.set_scope({})
	await _settle(search)
	search.replace_field().cancelled.emit()
	expect(not search.is_replacing() and not search.replace_field().visible, "Escape closes the row")
	expect(not list.replacing, "the matches show as found again")
	DirAccess.remove_absolute(rep)
	Actions.run_action(&"repo.refresh")

	# Typing in the preview: the draft takes the working copy's file, the
	# typed match is listed, the dots; another file's match leaves the
	# typing as it is; Save file saves; the replacements are not the file's columns;
	# a commit's preview takes no typing.
	var typed: String = repo.path_join("typed.txt")
	var other: String = repo.path_join("other.txt")
	write_file(typed, "alpha one\n")
	write_file(other, "alpha two\n")
	await _search(search, "alpha")
	var unsaved: UnsavedEdits = worktree.changes().unsaved()
	var typed_row: int = _row_of_path(list, "typed.txt", "line")
	session.repo_search_select(int(list.row_data(typed_row)["line"]))
	expect(await wait_until(func() -> bool:
		var previewed: Dictionary = session.repo_search_preview_info()
		return String(previewed.get("path", "")) == "typed.txt" and String(previewed.get("state", "")) == "text"),
			"typed.txt is previewed")
	expect(bool(session.repo_search_preview_info().get("editable", false)), "the working copy's file can be typed in")
	var preview: SearchPreview = search.preview()
	expect(preview.editor != null and preview.editor.slot == "search", "the preview has an editor")
	expect(session.draft_begin("search"), "the preview takes the draft")
	expect(await wait_until(func() -> bool: return bool(session.draft_status().get("ready", false))), "its file is read")
	preview.editor.place(Vector2i(0, 0))
	preview.grab_focus()
	type_text("alpha ")
	expect(await wait_until(func() -> bool: return int(search.info()["matches"]) == 3),
			"the typed match is listed: %s" % search.info())
	expect(await wait_until(func() -> bool: return search.unsaved_dot_shown()), "a dot after the preview's path")
	expect(bool(list.row_data(_row_of_path(list, "typed.txt", "file")).get("dirty", false)), "and on its header")
	expect(Actions.is_enabled(&"changes.save_file"), "Save file is offered in Search")
	list.line_selected.emit(int(list.row_data(_row_of_path(list, "other.txt", "line"))["line"]))
	expect(await wait_until(func() -> bool: return _selected_path(session) == "other.txt"), "a match in other.txt shows")
	expect(unsaved.open_dialog() == null and unsaved.is_unsaved("typed.txt"), "typed.txt stays unsaved, without a question")
	list.reload(list.row_count())
	expect(bool(list.row_data(_row_of_path(list, "typed.txt", "file")).get("dirty", false)), "its dot stays")
	expect(not bool(list.row_data(_row_of_path(list, "other.txt", "file")).get("dirty", false)), "other.txt has none")
	list.line_selected.emit(int(list.row_data(_row_of_path(list, "typed.txt", "line"))["line"]))
	expect(await wait_until(func() -> bool:
		return String(session.repo_search_preview_info().get("path", "")) == "typed.txt" \
				and Actions.is_enabled(&"changes.save_file")), "back on typed.txt")
	expect(Actions.run_action(&"changes.save_file"), "Save file runs")
	expect(await wait_until(func() -> bool: return read_file(typed) == "alpha alpha one\n"), "Ctrl+S saved typed.txt")
	expect(await wait_until(func() -> bool: return not search.unsaved_dot_shown()), "the dot goes")
	# (A search that read the file while it was written finds nothing in it
	# and moves on to other.txt.)
	await _settle(search)
	expect(await wait_until(func() -> bool: return _row_of_path(list, "typed.txt", "line") >= 0), "typed.txt is listed")
	session.repo_search_select(int(list.row_data(_row_of_path(list, "typed.txt", "line"))["line"]))
	expect(await wait_until(func() -> bool: return _previewed(search, "typed.txt")), "and shown")
	await _check_preview_find(search)
	press("Ctrl+H")
	search.replace_field().set_text("beta")
	expect(await wait_until(func() -> bool:
		preview.invalidate()
		return (preview.row_data(0).get("inserted", PackedInt32Array()) as PackedInt32Array).size() == 4),
			"the preview shows both replacements: %s" % preview.row_data(0))
	var ghost: PackedInt32Array = preview.row_data(0)["inserted"]
	expect_eq(preview.text_column(0, 5), ghost[1], "a caret at a match's end shows after its replacement")
	expect_eq(preview.file_column(0, ghost[0] + 2), 5, "a click in a replacement lands at the match's end")
	expect_eq(preview.text_column(0, 6), ghost[1] + 1, "the text after it moves past it")
	# Find looks in the file's text, its match drawn past the replacements.
	preview.grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	preview.find.field().set_text("one")
	expect(await wait_until(func() -> bool: return preview.find.count_text() == "1/1"), "Find finds in a line with replacements")
	var with_ghosts: Dictionary = preview.row_data(0)
	var piece: PackedInt32Array = with_ghosts.get("found", PackedInt32Array())
	expect(piece.size() == 2 and String(with_ghosts["text"]).substr(piece[0], piece[1] - piece[0]) == "one",
			"and tints it where it is drawn: %s" % with_ghosts)
	expect(preview.find_current.z == 12 and Array(with_ghosts["found_in"] as PackedInt32Array) == [12, 15],
			"the current match by its place in the file")
	preview.find.field().set_text("beta")
	expect(await wait_until(func() -> bool: return preview.find.count_text() == "0/0"), "never in a replacement")
	preview.find.close()
	search.replace_field().cancelled.emit()
	worktree.open_search("v2", {"oid": head, "subject": "Improve app"})
	await _settle(search)
	expect(await wait_until(func() -> bool:
		return String(session.repo_search_preview_info().get("state", "")) == "text"), "a commit's file is previewed")
	expect(not bool(session.repo_search_preview_info().get("editable", true)), "a commit's preview takes no typing")
	expect(not session.draft_editable("search"), "nor the draft")
	search.set_scope({})
	await _settle(search)
	DirAccess.remove_absolute(typed)
	DirAccess.remove_absolute(other)
	Actions.run_action(&"repo.refresh")

	# Context lines: muted rows around the matches, a gap between groups.
	write_file(repo.path_join("ctx.txt"), "alpha\nneedle one\ngamma\ndelta\nepsilon\nzeta\nneedle two\neta\n")
	await _search(search, "needle")
	expect_eq(list.row_count(), 3, "without context: a header and two matches")
	expect(search.field().options_popover().control("context") == null, "Context lines is not in the options")
	var context_spin: SpinBox = main.settings_window().get_control(&"search_context") as SpinBox
	expect(context_spin != null, "Context lines is in Settings")
	context_spin.value = 1
	await get_tree().create_timer(0.4).timeout
	expect(await wait_until(func() -> bool: return list.row_count() == 7), "a line around each match: %d rows" % list.row_count())
	var kinds: Array[String] = []
	var numbers: Array[int] = []
	for row: int in list.row_count():
		kinds.append(String(list.row_data(row).get("kind", "")))
		numbers.append(int(list.row_data(row).get("number", 0)))
	expect_eq(kinds, ["file", "context", "line", "context", "context", "line", "context"], "matches with context")
	expect_eq(numbers, [0, 1, 2, 3, 6, 7, 8], "in line order")
	expect(bool(list.row_data(4).get("gap", false)), "a gap before line 6")
	expect(not bool(list.row_data(3).get("gap", false)), "none before line 3")
	expect_eq(int(search.info()["matches"]), 2, "the count stays on the matches")
	expect_eq(search.field().options_badge().count, 1, "the badge counts Whole word only")
	expect_eq(int(Core.settings().get("search_context", -1)), 1, "Context lines is saved")
	list.grab_focus()
	list.put_cursor(2)
	press("Down")
	expect_eq(list.cursor, 5, "Down steps over the context lines")
	expect(await wait_until(func() -> bool: return int(search.info()["selected"]) == 1), "onto the second match")
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = Vector2(40.0, list.row_top(1) + list.row_height() * 0.5 - list.scroll_offset())
	list._gui_input(click)
	expect(await wait_until(func() -> bool: return int(search.info()["selected"]) == 0),
			"a click on a context line selects its match")
	expect(await wait_until(func() -> bool: return list.cursor == 2), "the cursor goes to the match")
	var copied_context: Array[String] = []
	var saved_clipboard: Callable = Main.clipboard
	Main.clipboard = func(text: String) -> void: copied_context.append(text)
	expect(Actions.run_action(&"search.copy_results"), "Copy results runs with context lines")
	Main.clipboard = saved_clipboard
	expect_eq(String(copied_context.back()).split("\n", false).slice(0, 3),
			PackedStringArray(["ctx.txt-1- alpha", "ctx.txt:2: needle one", "ctx.txt-3- gamma"]), "context lines marked as grep marks them")
	context_spin.value = 2
	await get_tree().create_timer(0.4).timeout
	expect(await wait_until(func() -> bool: return list.row_count() == 9), "two lines around each match: %d rows" % list.row_count())
	DirAccess.remove_absolute(repo.path_join("ctx.txt"))

	# The tab's × closes it, back to the view it came from.
	expect(Actions.run_action(&"search.close"), "Close search runs")
	expect(not worktree.search_button().visible, "the tab goes")
	expect(page.view != WorktreeView.View.SEARCH, "another view shows")
	expect(not session.repo_search_info()["open"], "the core's search is gone")

	# A new view (after a restart) starts with the saved options and, on
	# opening, the repository's last query; a prefill wins over it.
	expect_eq(String(Core.search_state(session.repo_path())["text"]), "needle", "closing saved the last query")
	Core.set_search_state(session.repo_path(), "needle", PackedStringArray(["-path:app.txt"]),
			{"oid": head, "subject": "Improve app"})
	var again: SearchView = SearchView.new()
	add_child(again)
	again.session = session
	expect(bool(again.field().options_popover().value("whole_word")), "the new view has Whole word on")
	expect(not bool(again.field().options_popover().value("match_case")), "and Match case off")
	expect_eq(again.field().options_badge().count, 1, "the badge counts it")
	expect_eq(int((again.query()[1] as Dictionary).get("context", -1)), 2, "and searches with 2 context lines")
	again.open()
	expect_eq(again.field().text(), "needle", "opening fills the last query")
	expect_eq(again.filters(), PackedStringArray(["-path:app.txt"]), "its path chips")
	expect_eq(again.searched_subject(), "Improve app", "and the commit it searched")
	again.close()
	again.queue_free()
	await get_tree().process_frame
	var prefilled: SearchView = SearchView.new()
	add_child(prefilled)
	prefilled.session = session
	prefilled.open("local")
	expect_eq(prefilled.field().text(), "local", "a prefill wins")
	prefilled.close()
	prefilled.queue_free()
	await get_tree().process_frame
	Core.set_search_state(session.repo_path(), "", PackedStringArray(), {})
	Core.set_search_options({})
	Core.set_settings({"search_context": 0})
	main.queue_free()
	await get_tree().process_frame


## The first row of `path` of `kind` (`file` or `line`), or -1.
func _row_of_path(list: SearchResultsList, path: String, kind: String) -> int:
	for row: int in list.row_count():
		var data: Dictionary = list.row_data(row)
		if String(data.get("path", "")) == path and String(data.get("kind", "")) == kind:
			return row
	return -1


## Ctrl+F in the preview of typed.txt ("alpha alpha one"; other.txt, "alpha
## two", is the search's other file).
func _check_preview_find(search: SearchView) -> void:
	var session: RepoSession = search.session
	var list: SearchResultsList = search.results()
	var preview: SearchPreview = search.preview()
	var find: DiffFind = preview.find
	var strip: MarkStrip = preview.match_strip()
	expect(strip.visible and strip.overview().has(1), "the strip marks the search's matches")
	expect(strip.current >= 0.0, "and the selected one")
	list.grab_focus()
	press("Ctrl+F")
	await get_tree().process_frame
	expect(not find.is_open() and search.field().text_box().has_focus(), "Ctrl+F in the results is the search field")
	var before: Dictionary = search.info()
	preview.grab_focus()
	preview.set_text_selection(Vector2i(0, 13), Vector2i(0, 13), false)
	press("Ctrl+F")
	await get_tree().process_frame
	expect(find.is_open() and find.field().text_box().has_focus(), "Ctrl+F in the preview opens the find bar")
	expect_eq(find.field().text(), "one", "with the word at the caret")
	expect(await wait_until(func() -> bool: return find.count_text() == "1/1"), "its match")
	expect_eq(search.field().text(), "alpha", "the search's text stays")
	expect_eq([search.info()["matches"], search.info()["selected"]], [before["matches"], before["selected"]],
			"and its results")
	expect(Actions.is_visible(&"diff.find_next") and not find.can_replace(), "F3 is Find's; Ctrl+H stays Search's")
	# No match: F3 stays Find's, the results don't move.
	find.field().set_text("nowhere")
	expect(await wait_until(func() -> bool: return find.count_text() == "0/0"), "no match")
	press("F3")
	await get_tree().process_frame
	expect_eq(int(search.info()["selected"]), int(before["selected"]), "F3 without a match leaves the results alone")
	# Another result, the bar open: its matches, none current until F3.
	for option: String in ["match_case", "whole_word", "regex"]:
		find.field().set_option(option, false)
	find.field().set_text("al")
	expect(await wait_until(func() -> bool: return find.match_count() == 2), "two in typed.txt")
	list.line_selected.emit(int(list.row_data(_row_of_path(list, "other.txt", "line"))["line"]))
	expect(await wait_until(func() -> bool:
		return _selected_path(session) == "other.txt" and find.is_open() and find.count_text() == "–/1"),
			"other.txt is counted, none is current")
	var selected: int = int(search.info()["selected"])
	press("F3")
	expect(await wait_until(func() -> bool: return find.count_text() == "1/1"), "F3 goes to the first from the result's line")
	expect_eq(int(search.info()["selected"]), selected, "the selected result stays")
	expect(strip.visible and strip.current >= 0.0, "the strip follows Find")
	find.field().set_text("two")
	expect(await wait_until(func() -> bool: return find.count_text() == "1/1"), "a word the search did not look for")
	find.close()
	expect(not (preview.row_data(0) as Dictionary).has("found"), "closed, its tints go")
	list.line_selected.emit(int(list.row_data(_row_of_path(list, "typed.txt", "line"))["line"]))
	expect(await wait_until(func() -> bool: return _previewed(search, "typed.txt")), "back on typed.txt")


## Whether the preview shows the file at `path`, read.
func _previewed(search: SearchView, path: String) -> bool:
	var shown: Dictionary = search.session.repo_search_preview_info()
	return String(shown.get("path", "")) == path and String(shown.get("state", "")) == "text" \
			and search.preview().visible


## The path of the match or name the core has selected.
func _selected_path(session: RepoSession) -> String:
	var row: int = int(session.repo_search_info().get("selected_row", -1))
	if row < 0:
		return ""
	var rows: Array = session.repo_search_rows(row, 1)
	return String((rows[0] as Dictionary).get("path", "")) if not rows.is_empty() else ""


## A chip's × button.
func _chip_remove(chip: PanelContainer) -> Button:
	var row: Node = chip.get_child(0)
	return row.get_child(row.get_child_count() - 1) as Button


## Types `text` into the field and waits for its search to end.
func _search(search: SearchView, text: String) -> void:
	search.field().set_text(text)
	await _settle(search)


func _settle(search: SearchView) -> void:
	search.run_now()
	var done: bool = await wait_until(func() -> bool:
		var info: Dictionary = search.info()
		return String(info.get("state", "")) in ["done", "error", "idle"])
	expect(done, "the search of %s ends" % search.field().text())
	await get_tree().process_frame


## Types `text` a key per frame: a field that gains it all in one takes it for
## a paste.
func _type_keys(text: String) -> void:
	for key: String in text:
		type_text(key)
		await get_tree().process_frame
