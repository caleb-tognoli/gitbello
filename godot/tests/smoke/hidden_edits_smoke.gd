extends SmokeTest
## "Hide my edits" (git skip-worktree, docs/IGNORE_RULES.md) on a repository
## built here in the fixtures folder: the Ignore ▸ submenu's entry for a
## modified tracked file, Edit → Undo's label, the viewer's "Edits hidden"
## chip with Show edits again, the muted row under "Show ignored files" with
## its menu, and the toast text and fix when hidden edits stop a switch.
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("hidden_edits_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("hidden-edits")
	_build_repo(repo)

	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.change_index("config.json") >= 0), "the repository loads")
	page.show_view(WorktreeView.View.CHANGES)
	var view: ChangesView = page.changes()
	var list: ChangeList = view.list()

	# Only a modified file the last commit has can hide its edits.
	list.select_only(session.change_index("new.txt"))
	expect(not Actions.is_enabled(&"changes.hide_edits"), "not for an untracked file")
	list.select_only(session.change_index("config.json"))
	expect(Actions.is_enabled(&"changes.hide_edits"), "for a modified tracked file")
	list.context_menu_requested.emit(list.cursor, Vector2(8, 8))
	var ignore: ActionMenu = view.context_menu().submenu("Ignore")
	expect(ignore != null and "Hide my edits" in ignore.labels(), "Ignore ▸ offers Hide my edits: %s"
			% (ignore.labels() if ignore != null else PackedStringArray()))
	view.context_menu().hide()
	Actions.run_action(&"changes.hide_edits")
	expect(await wait_until(func() -> bool: return session.change_index("config.json") < 0),
			"config.json leaves Changes")
	expect(_git(repo, ["ls-files", "-v", "config.json"]).begins_with("S "), "flagged skip-worktree")
	expect_eq(session.edits_hidden(), PackedStringArray(["config.json"]), "the session lists it")
	expect_eq(Actions.get_action(&"edit.undo").menu_label, "Undo hide edits", "Edit → Undo names it")
	expect_eq(Actions.get_action(&"changes.undo_ignore").menu_label, "Undo hide edits", "and so do the menus")

	# The viewer's chip, Show edits again, and Undo.
	Actions.run_action(&"repo.ignore_rules")
	var dialog: IgnoreRulesDialog = main.ignore_rules_dialog()
	expect(await wait_until(func() -> bool: return dialog.edits_chip() != null), "the Edits hidden chip shows")
	expect_eq(dialog.edits_chip().text(), "Edits hidden  1", "with its count")
	dialog.select_edits()
	expect_eq(dialog.edits(), PackedStringArray(["config.json"]), "it lists the file")
	expect(dialog.button("show_edits").visible and dialog.button("show_edits").disabled,
			"Show edits again waits for a file")
	expect(not dialog.button("add").visible and not dialog.button("remove").visible, "no rule buttons")
	expect(dialog.select_line_text("config.json"), "the file can be selected")
	expect(not dialog.button("show_edits").disabled, "Show edits again is enabled")
	dialog.press("show_edits")
	expect(await wait_until(func() -> bool: return session.change_index("config.json") >= 0),
			"config.json is a change again")
	expect(await wait_until(func() -> bool: return dialog.edits_chip() == null), "the chip goes")
	expect_eq(Actions.get_action(&"edit.undo").menu_label, "Undo show edits", "Edit → Undo names it")
	Actions.run_action(&"edit.undo")
	expect(await wait_until(func() -> bool: return session.change_index("config.json") < 0), "Undo hides them again")
	expect(await wait_until(func() -> bool: return dialog.edits_chip() != null), "and the chip comes back")
	dialog.hide()

	# Show ignored files: a muted row with Show edits again.
	view.filter_field().set_option("ignored", true)
	expect(await wait_until(func() -> bool: return session.change_index("config.json") >= 0), "it is listed")
	var row: Dictionary = list.row(session.change_index("config.json"))
	expect(bool(row.get("ignored", false)) and bool(row.get("edits_hidden", false)), "as a file whose edits are hidden")
	list.select_only(session.change_index("config.json"))
	list.context_menu_requested.emit(list.cursor, Vector2(8, 8))
	expect("Show edits again" in view.menu_labels(), "its menu: %s" % view.menu_labels())
	expect(not ("Stop ignoring" in view.menu_labels()), "not Stop ignoring")
	view.context_menu().hide()
	view.filter_field().set_option("ignored", false)
	expect(await wait_until(func() -> bool: return session.change_index("config.json") < 0), "the row goes")

	# A switch that would overwrite them: the toast names them and offers the fix.
	var error: Dictionary = {"kind": "local_changes", "command": "switch other",
		"stderr": "error: Your local changes to the following files would be overwritten by checkout:\n\tconfig.json\nAborting\n"}
	expect_eq(main._error_message(repo, error, "git's"), "Your hidden edits to config.json are in the way",
			"the toast's text")
	var fixes: Array[Dictionary] = main._error_fixes(repo, error)
	expect(fixes.size() == 1 and String(fixes[0]["label"]) == "Show edits again", "its fix: %s" % [fixes])
	expect(page.ops().handles_error(error) == false, "no stash-and-switch question for it")
	(fixes[0]["run"] as Callable).call()
	expect(await wait_until(func() -> bool: return session.change_index("config.json") >= 0), "the fix shows them")
	expect_eq(main._error_message(repo, error, "git's"), "git's", "other local changes keep git's text")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("config.json"), "{}\n")
	write_file(repo.path_join("readme.txt"), "r\n")
	_git(repo, ["add", "."])
	_git(repo, ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com", "commit", "-q", "-m", "base"])
	write_file(repo.path_join("config.json"), "{\"mine\": 1}\n")
	write_file(repo.path_join("new.txt"), "n\n")


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
