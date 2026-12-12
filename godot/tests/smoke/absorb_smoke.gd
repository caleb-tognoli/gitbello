extends SmokeTest
## Absorb and Fold in changes (UX.md History editing): Absorb changes… from
## Changes opens the preview, which says where each change goes and why the
## rest stays, with a hover card per file; the pushed owner starts unticked
## and ticking it shows the force-push warning; Absorb folds the change in,
## keeps every file and offers Undo on the strip. A commit's preview says
## what it keeps. Then Fold in changes puts one ticked file into HEAD from
## History's Rewrite ▸, and a fold-in a later commit conflicts with asks
## first. Uses fixture `repo-23`: "Initial commit"
## and "Add app" pushed, HEAD "Improve app" (app.txt "v2") not; app.txt is
## edited and notes.txt untracked. The test also edits README.md, which
## only the pushed root commit wrote. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("absorb_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-23")
	_write(repo.path_join("README.md"), "# repo 22, absorbed\n")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var ops: RepoOps = page.ops()
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opened")
	expect(await wait_until(func() -> bool: return session.picked_count() >= 2), "the changes are ticked")
	var head: String = String(session.status().get("oid", ""))
	expect(await wait_until(func() -> bool: return not session.rewrite_messages(head).is_empty()), "HEAD can be edited")
	page.show_view(WorktreeView.View.CHANGES)
	for id: StringName in [&"changes.absorb", &"commit.absorb", &"commit.fold_in"]:
		expect(not Actions.get_action(id).label.is_empty(), "%s is registered" % id)
	expect(Array(Menus.rewrite_commit()["entries"]).has(&"commit.fold_in"), "Rewrite ▸ has Fold in changes")

	# Nothing ticked: greyed with the reason.
	var paths: PackedStringArray = session.shown_picked_paths()
	session.pick_files(paths, false)
	expect(await wait_until(func() -> bool: return not Actions.is_enabled(&"changes.absorb")), "nothing ticked greys Absorb")
	expect_eq(Actions.get_action(&"changes.absorb").reason.call(), "Nothing included", "Absorb says why")
	session.pick_files(paths, true)
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"changes.absorb")), "Absorb is available")

	# The preview: app.txt goes to "Improve app"; README.md to the pushed
	# root commit, which starts unticked.
	expect(Actions.run_action(&"changes.absorb"), "Absorb changes… runs")
	var dialog: AbsorbDialog = ops.absorb_dialog()
	expect(dialog.is_opening() and not dialog.visible, "it waits for the check before opening")
	expect(await wait_until(func() -> bool: return dialog.visible and not dialog.is_checking()), "the preview filled in")
	var root: String = String(session.rewrite_messages(String(session.rewrite_messages(head)["parent"]))["parent"])
	expect_eq(dialog.target_texts().size(), 2, "Improve app and the root take changes: %s" % [dialog.target_texts()])
	expect_eq(dialog.target_texts()[0], "Improve app · 1 change", "app.txt goes to Improve app")
	var root_box: CheckBox = dialog.commit_box(root)
	expect(root_box != null and not root_box.button_pressed, "the pushed root commit starts unticked")
	expect(not dialog.file_box(root, "README.md").button_pressed, "and its file")
	expect_eq(dialog.skipped(), PackedStringArray(["%s:README.md" % root]), "README.md is left out")
	expect(dialog.warning_text().is_empty(), "no force-push warning while it is unticked")
	expect_eq(dialog.get_ok_button().text, "Absorb 1 change", "the button counts the changes")
	# The file's hover card: its path and lines.
	var card: TooltipCard = dialog.card(head, "app.txt")
	var card_texts: PackedStringArray = card.texts() if card != null else PackedStringArray()
	expect(not card_texts.is_empty() and card_texts[0] == "app.txt", "the card names the file: %s" % [card_texts])
	var code: String = _card_code(card)
	expect(code.contains("-v2") and code.contains("+local edit"), "the card shows the lines: %s" % code)
	card.free()
	# Ticking the root commit: two changes, and the force push.
	root_box.button_pressed = true
	expect(dialog.file_box(root, "README.md").button_pressed, "its file is ticked with it")
	expect_eq(dialog.warning_text(), "2 pushed commits · needs a force push", "it warns of the force push")
	expect_eq(dialog.get_ok_button().text, "Absorb 2 changes", "two changes move")
	root_box.button_pressed = false
	expect_eq(dialog.get_ok_button().text, "Absorb 1 change", "one change moves")
	expect(dialog.warning_text().is_empty(), "no force push without the root commit")
	# Leaving every file out: nothing to absorb.
	dialog.file_box(head, "app.txt").button_pressed = false
	expect(dialog.get_ok_button().disabled, "nothing selected greys Absorb")
	expect(not dialog.commit_box(head).button_pressed, "the commit is unticked with its last file")
	dialog.commit_box(head).button_pressed = true
	expect_eq(dialog.skipped(), PackedStringArray(["%s:README.md" % root]), "only README.md is left out")
	dialog.get_ok_button().pressed.emit()
	expect(await wait_until(func() -> bool: return String(session.undoable_commit().get("rewrite", "")) == "absorb"),
			"the undo strip offers the absorb")
	expect_eq(int(session.undoable_commit().get("rewrite_changes", 0)), 1, "one change was absorbed")
	expect(await wait_until(func() -> bool:
		return page.changes().commit_box().undo_text() == "Absorbed 1 change into 1 commit"),
			"the strip says what moved: %s" % page.changes().commit_box().undo_text())
	expect_eq(_read(repo.path_join("app.txt")), "local edit\n", "app.txt keeps its text")
	expect(await wait_until(func() -> bool: return _sorted_keys(session) == PackedStringArray(["README.md", "notes.txt"])),
			"only README.md and notes.txt are left: %s" % _codes(session))
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.undo")) and Actions.run_action(&"commit.undo"), "Undo runs")
	expect(await wait_until(func() -> bool: return String(session.status().get("oid", "")) == head), "Undo restored HEAD")
	expect(await wait_until(func() -> bool: return _codes(session).has("app.txt")), "app.txt is changed again")
	expect_eq(_read(repo.path_join("app.txt")), "local edit\n", "with its text")

	# Absorbing HEAD: its change belongs to the pushed "Add app", unticked,
	# so HEAD keeps it; ticked, HEAD is removed.
	expect(await wait_until(func() -> bool: return not session.rewrite_messages(head).is_empty()), "HEAD can be edited again")
	ops.absorb({"hash": head, "subject": "Improve app"})
	expect(await wait_until(func() -> bool: return dialog.visible and not dialog.is_checking()), "the commit's preview filled in")
	expect_eq(dialog.stays_title(), "“Improve app” keeps 1 change", "HEAD keeps its change")
	expect_eq(dialog.stays_count(), "", "no file stays: no count")
	var add_app: String = String(session.rewrite_messages(head)["parent"])
	dialog.commit_box(add_app).button_pressed = true
	expect_eq(dialog.stays_title(), "“Improve app” is removed", "HEAD is removed once its change moves")
	dialog.hide()

	# Fold in: only README.md ticked, into HEAD; it runs at once.
	expect(await wait_until(func() -> bool: return session.picked_count() >= 2), "the changes are ticked again")
	session.pick_files(session.shown_picked_paths(), false)
	session.pick_files(PackedStringArray(["README.md"]), true)
	page.active_view().show_in_history(head, true)
	expect(await wait_until(func() -> bool: return String(page.commit_target().get("hash", "")) == head),
			"HEAD is selected in History")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.fold_in")), "Fold in changes is available")
	expect(Actions.run_action(&"commit.fold_in"), "Fold in changes runs")
	expect(not ops.confirm_dialog().visible, "an unpushed commit does not ask")
	expect(await wait_until(func() -> bool: return String(session.undoable_commit().get("rewrite", "")) == "fold_in"),
			"the undo strip offers the fold-in")
	expect_eq(page.changes().commit_box().undo_text(), "Folded changes into “Improve app”", "the strip names the commit")
	expect(await wait_until(func() -> bool: return not _codes(session).has("README.md") and _codes(session).has("app.txt")),
			"README.md went into HEAD, app.txt stayed: %s" % _codes(session))
	expect_eq(_read(repo.path_join("README.md")), "# repo 22, absorbed\n", "README.md keeps its text")

	# Fold in app.txt into "Add app": "Improve app" changed the same line
	# later, so it asks first, naming it.
	var folded_head: String = String(session.status().get("oid", ""))
	expect(await wait_until(func() -> bool: return not session.rewrite_messages(folded_head).is_empty()),
			"the new HEAD can be edited")
	var add_app_now: String = String(session.rewrite_messages(folded_head)["parent"])
	session.pick_files(session.shown_picked_paths(), false)
	session.pick_files(PackedStringArray(["app.txt"]), true)
	page.active_view().show_in_history(add_app_now, true)
	expect(await wait_until(func() -> bool: return String(page.commit_target().get("hash", "")) == add_app_now),
			"Add app is selected in History")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.fold_in")), "Fold in changes is available")
	expect(Actions.run_action(&"commit.fold_in"), "Fold in changes runs")
	expect(await wait_until(func() -> bool: return ops.confirm_dialog().visible), "a conflicting fold-in asks first")
	expect(ops.confirm_dialog().question_text().contains("Conflicts with “Improve app”"),
			"it names the commit: %s" % ops.confirm_dialog().question_text())
	expect_eq(ops.confirm_dialog().get_ok_button().text, "Fold in anyway", "and offers to fold in anyway")
	ops.confirm_dialog().hide()
	expect_eq(String(session.status().get("oid", "")), folded_head, "nothing was rewritten")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## The text of a hover card's lines.
func _card_code(card: TooltipCard) -> String:
	for child: Node in card.get_children():
		if child is RichTextLabel:
			return (child as RichTextLabel).get_parsed_text()
	return ""


func _write(path: String, text: String) -> void:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()


func _read(path: String) -> String:
	return FileAccess.get_file_as_string(path)


## Path → status code of the local changes.
func _codes(session: RepoSession) -> Dictionary:
	var out: Dictionary = {}
	for change: Dictionary in session.change_rows(0, session.change_count()):
		out[String(change["path"])] = String(change["code"])
	return out


func _sorted_keys(session: RepoSession) -> PackedStringArray:
	var keys: Array = _codes(session).keys()
	keys.sort()
	return PackedStringArray(keys)
