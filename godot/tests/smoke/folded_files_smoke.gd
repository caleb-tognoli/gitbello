extends SmokeTest
## Folded files (docs/FOLDED_FILES.md) on a repository built here in the
## fixtures folder: a global group folds lockfiles under a closed header in
## Changes, a commit's files and Compare; Right, Left, Enter and a click on
## the arrow open and close it, Down steps over a closed group, the header's
## checkbox checks its files, a filter opens it, and switching the group off
## unfolds every list. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("folded_files_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("folded-files")
	_build_repo(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_index("a.rs") >= 0), "the repository loads")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()
	expect_eq(list.row_count(), 4, "four files before any group")

	var groups: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["*.lock"]), "on": true}]
	expect_eq(session.set_global_folded(groups), "", "the group saves")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "the lockfiles fold: %d rows" % list.row_count())
	expect_eq(_describe(list), ["a.rs", "z.rs", "[Lockfiles 2 closed]"], "a closed header after the files")
	expect_eq(session.change_index("Cargo.lock"), -1, "a folded file has no row while closed")
	var first_pick: String = String(list.row(2).get("pick", ""))
	expect(first_pick in ["all", "none"], "the header's checkbox shows its files' state: %s" % first_pick)

	# The discard form knows a folded file's change: an untracked lockfile in
	# the closed group is marked new (it leaves the disk).
	var form: FormDialog = view.discard_form()
	session.pick_all(false)
	expect(await wait_until(func() -> bool: return session.picked_count() == 0), "nothing is checked")
	session.pick_files(PackedStringArray(["web/yarn.lock"]), true)
	expect(await wait_until(func() -> bool: return session.picked_count() == 1), "the folded lockfile is checked")
	expect(Actions.run_action(&"changes.discard"), "Discard… runs on it")
	expect_eq(form.item_texts(), PackedStringArray(["web/yarn.lock"]), "the form lists the folded file")
	expect_eq(form.item_facts("file"), PackedStringArray(["new file"]), "and marks it new while its group is closed")
	form.hide()
	session.pick_all(true)
	expect(await wait_until(func() -> bool: return session.picked_count() == 4), "every file is checked again")

	# Down steps over the closed group; Right opens it, Right again goes in.
	list.grab_focus()
	list.select_only(1)
	press("Down")
	expect_eq(list.cursor, 2, "Down reaches the header")
	press("Down")
	expect_eq(list.cursor, 2, "and stops there: its files are not rows")

	# The header shows its files with their lines instead of a diff; a click
	# on one opens the group on it.
	var panel: DiffPanel = view.diff_panel()
	expect(await wait_until(func() -> bool: return panel.files_text() == "Lockfiles 2 +2 −1"),
			"the group's files show, their lines counted: %s" % panel.files_text())
	var page_list: FilesPageList = panel.files_page().list()
	expect_eq([page_list.row_text(0), page_list.row_text(1)], ["Cargo.lock +1 −1", "web/yarn.lock +1"], "a row each")
	expect(panel.files_page().manage_button().visible, "with Folded files…")
	page_list.file_chosen.emit("web/yarn.lock")
	expect_eq(list.path_at(list.cursor), "web/yarn.lock", "a click on a file opens the group on it")
	expect(await wait_until(func() -> bool: return panel.shown_path() == "web/yarn.lock"), "with its diff")
	expect(not panel.shows_files(), "in place of the files")
	list.select_only(2)
	expect(panel.shows_files(), "the header shows them again")
	list.set_group_open(2, false)
	press("Right")
	expect_eq(_describe(list), ["a.rs", "z.rs", "[Lockfiles 2 open]", "Cargo.lock", "web/yarn.lock"], "Right opens it")
	expect_eq(list.cursor, 2, "the cursor stays on the header")
	press("Right")
	expect_eq(list.path_at(list.cursor), "Cargo.lock", "Right again goes to its first file")
	expect(bool(list.row(list.cursor).get("folded", false)), "a folded row")
	press("Left")
	expect_eq(list.cursor, 2, "Left goes back to the header")
	press("Left")
	expect_eq(list.row_count(), 3, "Left again closes it")
	press("Enter")
	expect_eq(list.row_count(), 5, "Enter opens it")
	press("Enter")
	expect_eq(list.row_count(), 3, "and closes it")

	# A click on the arrow opens it; elsewhere on the header only selects it.
	var header: Rect2 = Rect2(0.0, list.row_top(2) - list.scroll_offset(), list.content_width(), list.row_height())
	_click(list, Vector2(header.size.x / 2.0, header.get_center().y))
	expect_eq(list.row_count(), 3, "a click on the name only selects the header")
	expect_eq(list.cursor, 2, "it is selected")
	var arrow_x: float = 0.0
	while arrow_x < header.size.x and not list.is_on_arrow(Vector2(arrow_x, 1.0)):
		arrow_x += 1.0
	_click(list, Vector2(arrow_x + 2.0, header.get_center().y))
	expect_eq(list.row_count(), 5, "a click on the arrow opens it")
	_click(list, Vector2(arrow_x + 2.0, header.get_center().y))
	expect_eq(list.row_count(), 3, "and closes it")

	# The header's checkbox (Space) checks or clears every file it holds.
	list.select_only(2)
	var picked: int = int(session.pick_summary()["picked"])
	var flipped: String = "none" if first_pick == "all" else "all"
	list.toggle_selection()
	expect(await wait_until(func() -> bool: return _pick_of(list, 2) == flipped), "Space on the header flips its files")
	expect_eq(int(session.pick_summary()["picked"]), picked + (2 if flipped == "all" else -2),
			"both its files, and only them")
	list.toggle_selection()
	expect(await wait_until(func() -> bool: return _pick_of(list, 2) == first_pick), "and back")

	# A filter opens the groups holding matches.
	view.filter_field().set_text("yarn")
	expect(await wait_until(func() -> bool: return _describe(list) == ["[Lockfiles 1 open]", "web/yarn.lock"]),
			"a filter opens the group: %s" % [_describe(list)])
	view.filter_field().set_text("")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "closed again without it")

	# A commit's files fold too, each list keeping its own groups.
	page.show_view(WorktreeView.View.HISTORY)
	var details: CommitDetails = page.history().details()
	details.show_commit(_git(repo, ["rev-parse", "HEAD"]))
	var files: CommitFileList = details.file_list()
	expect(await wait_until(func() -> bool: return files.row_count() == 2), "the commit's files load")
	expect_eq(_describe(files), ["b.rs", "[Lockfiles 1 closed]"], "its lockfile folds")
	files.grab_focus()
	files.select_only(1)
	expect_eq(details.diff_panel().files_text(), "Lockfiles 1 +1", "a commit's group shows its files at once")
	press("Right")
	expect_eq(_describe(files), ["b.rs", "[Lockfiles 1 open]", "Cargo.lock"], "Right opens it")
	page.show_view(WorktreeView.View.CHANGES)
	expect_eq(list.row_count(), 3, "Changes' group stays closed")

	# Compare.
	var worktree: WorktreeView = page.active_view()
	worktree.open_compare("HEAD~1", "HEAD", false)
	var compare_files: CompareFileList = worktree.compare().file_list()
	expect(await wait_until(func() -> bool: return compare_files.row_count() == 2), "Compare's files load")
	expect_eq(_describe(compare_files), ["b.rs", "[Lockfiles 1 closed]"], "Compare folds it too")
	compare_files.select_only(1)
	expect_eq(worktree.compare().diff_panel().files_text(), "Lockfiles 1 +1", "and shows its files")

	# Switching the group off unfolds every list.
	expect_eq(session.set_global_folded([] as Array[Dictionary]), "", "the group goes")
	expect(await wait_until(func() -> bool: return list.row_count() == 4), "Changes unfolds")
	expect(await wait_until(func() -> bool: return _describe(compare_files) == ["Cargo.lock", "b.rs"]),
			"Compare unfolds: %s" % [_describe(compare_files)])
	expect(await wait_until(func() -> bool: return _describe(files) == ["Cargo.lock", "b.rs"]),
			"the commit's files unfold: %s" % [_describe(files)])
	Actions.run_action(&"compare.close")
	page.show_view(WorktreeView.View.CHANGES)

	# A staged rename is marked renamed, from its old path.
	_git(repo, ["mv", "b.rs", "c.rs"])
	session.refresh()
	expect(await wait_until(func() -> bool:
		var codes: Array = session.change_codes(PackedStringArray(["c.rs"]))
		return String(codes[0]["code"]) == "R"), "the move reads as a rename")
	expect_eq(String(session.change_codes(PackedStringArray(["c.rs"]))[0]["original_path"]), "b.rs", "from b.rs")
	session.pick_all(false)
	expect(await wait_until(func() -> bool: return session.picked_count() == 0), "nothing is checked")
	session.pick_files(PackedStringArray(["c.rs"]), true)
	expect(await wait_until(func() -> bool: return session.picked_count() == 1), "the renamed file is checked")
	expect(Actions.run_action(&"changes.discard"), "Discard… runs on it")
	expect_eq(form.item_facts("file"), PackedStringArray(["renamed"]), "the form marks it renamed")
	form.hide()
	_git(repo, ["mv", "c.rs", "b.rs"])
	session.refresh()
	session.pick_all(true)
	expect(await wait_until(func() -> bool: return session.change_index("c.rs") == -1 and list.row_count() == 4),
			"the rename is taken back")
	await _window(main, page, list)

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## Folded files…: templates, the switch here, patterns, rename, delete, and
## a header's Stop folding here.
func _window(main: Main, page: RepoTab, list: ChangeList) -> void:
	var session: RepoSession = page.session
	Actions.run_action(&"repo.folded_files")
	var dialog: FoldedFilesDialog = main.folded_files_dialog()
	expect(dialog.visible, "Repository → Folded files… opens it")
	expect_eq(dialog.lines(), PackedStringArray(["# folded-files", "# Every repository"]), "no groups yet")
	expect_eq(dialog.add_button_of("repo").text, "New", "New, from its own key")
	expect_eq(String(TranslationServer.get_translation_object("it").get_message("New (group)")), "Nuovo",
			"masculine in Italian, unlike the image diff's New")
	expect_eq(dialog.add_labels("repo"), PackedStringArray(["Lockfiles", "Godot metadata",
			"Generated and minified", "Unity meta files"]), "New's ▾ offers the templates")

	dialog.add_group("global", "Lockfiles")
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "the Lockfiles template folds them")
	var global: Array[FoldedGroupRow] = dialog.group_rows("global")
	expect(global.size() == 1 and dialog.lines()[2].begins_with("[on] Lockfiles 2 · Cargo.lock "),
			"a row with its switch, count and patterns: %s" % dialog.lines())
	expect(not ("Lockfiles" in dialog.add_labels("global")), "a template already there is greyed")
	expect_eq(global[0].menu_labels(), PackedStringArray(["Rename", "Delete"]), "its menu")
	expect_eq(global[0].badge_texts(), PackedStringArray(["2 changed files"]), "its count in a badge")

	# A global group's switch is this repository's only.
	global[0].switch().button_pressed = false
	expect(await wait_until(func() -> bool: return list.row_count() == 4), "off here, Changes unfolds")
	expect_eq(PackedStringArray(session.folded_settings()["global_off"]), PackedStringArray(["Lockfiles"]),
			"saved as off in this repository")
	expect(dialog.lines()[2].begins_with("[off] Lockfiles"), "the switch shows it: %s" % dialog.lines())
	expect(bool(session.folded_settings()["global"][0]["on"]), "still on for every other repository")
	dialog.group_rows("global")[0].switch().button_pressed = true
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "on again")

	# A stored "off in every repository" group: checking it turns it on.
	var stored: Array[Dictionary] = [{"name": "Lockfiles", "patterns": PackedStringArray(["Cargo.lock", "yarn.lock"]),
			"on": false}]
	session.set_global_folded(stored)
	expect(await wait_until(func() -> bool: return list.row_count() == 4), "off everywhere, Changes unfolds")
	expect(dialog.lines()[2].begins_with("[off] Lockfiles"), "unchecked: %s" % dialog.lines())
	dialog.group_rows("global")[0].switch().button_pressed = true
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "checked, it folds again")
	expect(bool(session.folded_settings()["global"][0]["on"]), "and is on")

	# A repository's own group: New, typed name and patterns, tried first.
	dialog.add_button_of("repo").pressed.emit()
	var mine: FoldedGroupRow = dialog.group_rows("repo")[0]
	expect_eq(mine.group_name(), "New group", "an empty group")
	expect(mine.name_field().has_focus(), "its name is ready to type over")
	mine.name_field().text = "Sources"
	mine.name_field().text_submitted.emit("Sources")
	mine = dialog.group_rows("repo")[0]
	expect_eq(mine.group_name(), "Sources", "renamed")
	mine.start_pattern()
	mine.pattern_field().text = "*.rs"
	mine.pattern_field().text_submitted.emit("*.rs")
	expect(await wait_until(func() -> bool: return _describe(list) == ["[Sources 2 closed]", "[Lockfiles 2 closed]"]),
			"the repository's group folds first: %s" % [_describe(list)])
	mine = dialog.group_rows("repo")[0]
	expect(mine.pattern_field().has_focus(), "the next pattern can be typed at once")
	expect(dialog.lines()[1].begins_with("[on] Sources 2 · *.rs"), "its row: %s" % dialog.lines())
	mine.remove_button(0).pressed.emit()
	expect(await wait_until(func() -> bool: return list.row_count() == 3), "a group without patterns folds nothing")
	dialog.group_rows("repo")[0].choose("delete")
	expect_eq(dialog.group_rows("repo").size(), 0, "deleted")
	dialog.hide()

	# A header's menu: Stop folding here.
	list.grab_focus()
	list.select_only(list.group_row("Lockfiles"))
	list.context_menu_requested.emit(list.cursor, Vector2(8, 8))
	var labels: PackedStringArray = page.changes().menu_labels()
	expect("Stop folding here" in labels and "Folded files…" in labels, "the header's menu: %s" % labels)
	page.changes().context_menu().hide()
	Actions.run_action(&"folded.off_here")
	expect(await wait_until(func() -> bool: return list.row_count() == 4), "Stop folding here unfolds it")
	expect_eq(PackedStringArray(session.folded_settings()["global_off"]), PackedStringArray(["Lockfiles"]),
			"off in this repository")
	expect(not Actions.is_enabled(&"folded.off_here"), "no header, nothing to stop folding")


	# Fold file…: from a file's menu, its extension into a new group here.
	list.select_only(session.change_index("z.rs"))
	list.context_menu_requested.emit(list.cursor, Vector2(8, 8))
	expect("Fold file…" in page.changes().menu_labels(), "the file's menu: %s" % page.changes().menu_labels())
	page.changes().context_menu().hide()
	Actions.run_action(&"folded.fold_file")
	var fold: FoldFileForm = main.fold_file_form()
	expect(fold.form().visible, "Fold file… opens its form")
	var picked: Dictionary = fold.choice()
	expect_eq([picked["pattern"], picked["where"], picked["group"], picked["new"]], ["/z.rs", "repo", "Folded", true],
			"this file, this repository, a new group")
	expect_eq(fold.count_text(), "Folds 1 changed file", "with the live count")
	var rule: OptionButton = fold.form().field("rule") as OptionButton
	var rules: PackedStringArray = PackedStringArray()
	for i: int in rule.item_count:
		rules.append(rule.get_item_text(i))
	expect_eq(rules, PackedStringArray(["This file (z.rs)", "All *.rs files", "Custom pattern"]),
			"the patterns offered")
	rule.selected = rules.find("All *.rs files")
	fold.form().field_changed.emit("rule")
	expect_eq(fold.choice()["pattern"], "*.rs", "All *.rs files")
	expect_eq(fold.count_text(), "Folds 2 changed files", "the count follows")
	expect(fold.form().submit(), "it folds")
	expect(await wait_until(func() -> bool: return _describe(list) == ["Cargo.lock", "web/yarn.lock", "[Folded 2 closed]"]),
			"into a new group: %s" % [_describe(list)])

	# Into an existing global group switched off here: it folds here again.
	list.select_only(session.change_index("Cargo.lock"))
	Actions.run_action(&"folded.fold_file")
	var where: OptionButton = fold.form().field("where") as OptionButton
	where.selected = 1
	fold.form().field_changed.emit("where")
	expect_eq(fold.choice()["new"], true, "a new group first")
	var group_choice: OptionButton = fold.form().field("group") as OptionButton
	group_choice.selected = 0
	fold.form().field_changed.emit("group")
	picked = fold.choice()
	expect_eq([picked["pattern"], picked["group"], picked["new"]], ["/Cargo.lock", "Lockfiles", false],
			"every repository's Lockfiles")
	expect(fold.form().submit(), "it folds")
	expect(await wait_until(func() -> bool: return _describe(list) == ["[Folded 2 closed]", "[Lockfiles 2 closed]"]),
			"Lockfiles folds here again: %s" % [_describe(list)])
	expect_eq(PackedStringArray(session.folded_settings()["global_off"]), PackedStringArray(), "no longer off here")

	# A commit's file menu has it too (its files are folded now).
	page.show_view(WorktreeView.View.HISTORY)
	var files: CommitFileList = page.history().details().files()
	expect(await wait_until(func() -> bool: return _describe(files) == ["[Folded 1 closed]", "[Lockfiles 1 open]", "Cargo.lock"]),
			"the commit's files fold under both (Lockfiles still open from before): %s" % [_describe(files)])
	files.set_group_open(0, true)
	files.select_only(1)
	files.context_menu_requested.emit(1, Vector2(8, 8))
	var commit_menu: ActionMenu = page.history().details().file_menu()
	expect("Fold file…" in commit_menu.labels(), "a commit file's menu: %s" % commit_menu.labels())
	commit_menu.hide()
	page.show_view(WorktreeView.View.CHANGES)


## Each row as text: a file's path, or `[name count open|closed]`.
static func _describe(list: FoldingFileList) -> Array[String]:
	var out: Array[String] = []
	for index: int in list.row_count():
		var data: Dictionary = list.row(index)
		if FoldingFileList.is_group(data):
			out.append("[%s %d %s]" % [String(data["name"]), int(data["count"]),
					"open" if bool(data["open"]) else "closed"])
		else:
			out.append(String(data.get("path", "")))
	return out


## The checkbox state of `row`, read again.
static func _pick_of(list: ChangeList, row: int) -> String:
	list.reload_picks()
	return String(list.row(row).get("pick", ""))


func _click(control: Control, at: Vector2) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = true
	event.position = at
	control._gui_input(event)


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo.path_join("web"))
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.rs"), "a\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	write_file(repo.path_join("Cargo.lock"), "lock\n")
	write_file(repo.path_join("b.rs"), "b\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "second"])
	write_file(repo.path_join("a.rs"), "changed\n")
	write_file(repo.path_join("Cargo.lock"), "lock 2\n")
	write_file(repo.path_join("web/yarn.lock"), "lock\n")
	write_file(repo.path_join("z.rs"), "z\n")


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
