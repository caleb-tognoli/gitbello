extends SmokeTest
## Reset to here and Revert (UX.md Reset to here, Revert) from History's
## commit menu: the greyed reasons, the reset dialog's check (what moves and
## the pushed warning), Keep changes and Discard everything with the undo
## strip's text and Undo, a revert committing at once, and two commits
## reverted in one run, undone whole. The app runs git.
## Uses fixture `repo-18`: on `main`, "Initial commit" and "Add app" are
## pushed, HEAD "Improve app" is not; `app.txt` is edited and `notes.txt`
## untracked. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("reset_revert_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-18")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var ops: RepoOps = page.ops()
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opened")
	expect(await wait_until(func() -> bool:
		var oid: String = String(session.status().get("oid", ""))
		return not oid.is_empty() and not session.rewrite_messages(oid).is_empty()), "HEAD's history is read")
	var head: String = String(session.status().get("oid", ""))
	var add_app: String = String(session.rewrite_messages(head)["parent"])
	var root: String = String(session.rewrite_messages(add_app)["parent"])
	var dirty: Dictionary = _codes(session)
	var menu: Array = Menus.commit()
	expect(menu.has(&"commit.revert") and menu.has(&"commit.reset"), "the commit menu has Revert and Reset to here")

	# On HEAD: Revert runs, Reset to here is greyed.
	expect(await _select(page, head), "HEAD is selected")
	expect(Actions.is_enabled(&"commit.revert"), "Revert is available on HEAD")
	expect(not Actions.is_enabled(&"commit.reset"), "Reset to here is greyed on HEAD")
	expect_eq(Actions.get_action(&"commit.reset").reason.call(), "Already here", "Reset to here says why")

	# The dialog has no button row; Escape or the title bar's × cancels it.
	expect(await _select(page, add_app), "Add app is selected")
	expect(Actions.run_action(&"commit.reset"), "Reset to here runs")
	var dialog: ConfirmationDialog = ops.reset_dialog()
	expect(await wait_until(func() -> bool: return dialog.visible), "the reset dialog opens")
	expect(not dialog.get_ok_button().get_parent().visible, "no Cancel row")
	expect(dialog.dialog_close_on_escape, "Escape closes it")
	dialog.notification(NOTIFICATION_WM_CLOSE_REQUEST)
	expect(await wait_until(func() -> bool: return not dialog.visible), "× closes it")
	expect_eq(String(session.status().get("oid", "")), head, "nothing was reset")

	# Keep changes to "Add app": one unpushed commit left, no warning.
	expect(Actions.run_action(&"commit.reset"), "Reset to here runs again")
	expect(await wait_until(func() -> bool: return dialog.visible), "the reset dialog opens again")
	expect(await wait_until(func() -> bool: return not ops.reset_row("keep_changes").disabled),
			"its rows wait for the check")
	expect_eq(ops.reset_facts().text, "main leaves 1 commit", "it says what moves")
	expect(not ops.reset_warning().visible, "no pushed warning for an unpushed commit")
	expect(ops.reset_row("discard").tooltip_text.contains("--hard"), "the rows' tooltips name git's flag")
	ops.reset_row("keep_changes").pressed.emit()
	expect(await wait_until(func() -> bool: return String(session.status().get("oid", "")) == add_app),
			"main was reset to Add app")
	var box: CommitBox = page.changes().commit_box()
	expect(await wait_until(func() -> bool: return String(session.undoable_commit().get("reset", "")) == "keep_changes"),
			"the undo strip offers the reset")
	expect(await wait_until(func() -> bool: return box.undo_text() == "Reset main to “Add app”"),
			"the strip says it: %s" % box.undo_text())
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.undo")) and Actions.run_action(&"commit.undo"),
			"Undo runs")
	expect(await wait_until(func() -> bool: return String(session.status().get("oid", "")) == head),
			"Undo put main back")
	expect(await wait_until(func() -> bool: return _codes(session) == dirty), "local changes are as before")

	# Discard everything to the root: "Add app" is pushed, local changes
	# go on a shelf and come back with Undo.
	expect(await _select(page, root), "the root commit is selected")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.reset")) and Actions.run_action(&"commit.reset"),
			"Reset to here runs on the root")
	expect(await wait_until(func() -> bool: return not ops.reset_row("discard").disabled), "the check arrived")
	expect_eq(ops.reset_facts().text, "main leaves 2 commits", "two commits are left")
	expect(ops.reset_warning().visible and ops.reset_warning().text.contains("force push"),
			"it warns of the pushed one: %s" % ops.reset_warning().text)
	ops.reset_row("discard").pressed.emit()
	expect(await wait_until(func() -> bool: return String(session.status().get("oid", "")) == root),
			"main was reset to the root")
	expect(await wait_until(func() -> bool: return session.change_count() == 0), "the working copy is clean")
	expect(not FileAccess.file_exists(repo.path_join("notes.txt")), "the untracked file is on the shelf")
	expect(await wait_until(func() -> bool: return String(session.undoable_commit().get("reset", "")) == "discard"),
			"the undo strip offers the discard")
	var shelf_names: PackedStringArray = PackedStringArray()
	for shelf: Dictionary in session.shelves():
		shelf_names.append(String(shelf.get("name", "")))
	expect(shelf_names.has("Before reset to “Initial commit”"), "the shelf names the commit by subject: %s" % ", ".join(shelf_names))
	expect_eq(box.undo_text(), "Reset main to “Initial commit”", "the strip names the root by subject")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.undo")) and Actions.run_action(&"commit.undo"),
			"Undo runs again")
	expect(await wait_until(func() -> bool:
		return String(session.status().get("oid", "")) == head and _codes(session) == dirty),
			"Undo put main and the local changes back")
	expect_eq(FileAccess.get_file_as_string(repo.path_join("notes.txt")), "untracked\n", "the untracked file is back")

	# Revert the root commit: asks, then commits at once.
	expect(await _select(page, root), "the root commit is selected again")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.revert")) and Actions.run_action(&"commit.revert"),
			"Revert runs")
	var confirm: FormDialog = ops.confirm_dialog()
	expect(await wait_until(func() -> bool: return confirm.visible), "Revert asks first")
	expect(confirm.question_text().contains("Initial commit"), "it names the commit: %s" % confirm.question_text())
	confirm.get_ok_button().pressed.emit()
	expect(await wait_until(func() -> bool:
		var now: String = String(session.status().get("oid", ""))
		return now != head and not now.is_empty() and session.operation().is_empty()), "a revert commit was made")
	expect(await wait_until(func() -> bool: return box.undo_text() == "Revert \"Initial commit\""),
			"the undo strip offers the revert commit: %s" % box.undo_text())
	expect(not FileAccess.file_exists(repo.path_join("README.md")), "the reverted commit's file is gone")

	# Revert the root and its revert in one run: newest first, one undo.
	var reverted: String = String(session.status().get("oid", ""))
	ops.revert_commits(PackedStringArray([root, reverted]))
	expect(await wait_until(func() -> bool: return confirm.visible), "the run asks first")
	expect_eq(confirm.question_text(), "2 commits on main\nNew commits undo them, newest first.", "it counts them")
	confirm.get_ok_button().pressed.emit()
	expect(await wait_until(func() -> bool: return box.undo_text() == "Reverted 2 commits"),
			"the undo strip offers the run: %s" % box.undo_text())
	expect(not FileAccess.file_exists(repo.path_join("README.md")), "the file came back, then went again")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.undo")) and Actions.run_action(&"commit.undo"),
			"Undo runs on the run")
	expect(await wait_until(func() -> bool: return String(session.status().get("oid", "")) == reverted),
			"Undo took both reverts back")
	expect(await wait_until(func() -> bool: return _codes(session) == dirty), "local changes are still there")
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


## Selects commit `oid` in History.
func _select(page: RepoTab, oid: String) -> bool:
	page.active_view().show_in_history(oid, true)
	return await wait_until(func() -> bool: return String(page.commit_target().get("hash", "")) == oid)


## Path → status code of the local changes.
func _codes(session: RepoSession) -> Dictionary:
	var out: Dictionary = {}
	for change: Dictionary in session.change_rows(0, session.change_count()):
		out[String(change["path"])] = String(change["code"])
	return out
