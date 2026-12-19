extends SmokeTest
## The merge dialog's cherry-pick mode: one commit checked and brought into
## Changes (its message offered in the commit box), two commits stopping on
## a conflict (Leave in Changes greyed with its reason), a commit the branch
## already has (dimmed, nothing left to pick) and Leave in Changes over
## local edits asking before it shelves them. GDScript only writes files;
## the app runs git. Uses fixture `repo-26`. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("cherry_pick_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("repo-26")
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var ops: RepoOps = page.ops()
	var view: WorktreeView = page.active_view()
	expect(await wait_until(func() -> bool: return session.is_ready() and session.change_count() > 0),
			"the fixture's local changes show")
	session.discard_paths(PackedStringArray(["app.txt", "notes.txt"]))
	expect(await wait_until(func() -> bool: return session.change_count() == 0), "started clean")

	# main and topic change the same line of conflict.txt; topic adds a file.
	var conflict_path: String = repo.path_join("conflict.txt")
	write_file(conflict_path, "one\nbase\nthree\n")
	var base: String = await _commit(session, "main", "conflict.txt", "Add conflict.txt")
	expect(not base.is_empty(), "committed the base")
	session.create_branch("topic", "main", false)
	expect(await wait_until(func() -> bool: return _tip(session, "topic") == base), "created topic")
	write_file(conflict_path, "one\nours\nthree\n")
	expect(not (await _commit(session, "main", "conflict.txt", "Ours")).is_empty(), "changed the line on main")
	expect(await _switch(ops, session, "topic"), "on topic")
	expect(await wait_until(func() -> bool: return read_file(conflict_path) == "one\nbase\nthree\n"), "topic has the base")
	write_file(conflict_path, "one\ntheirs\nthree\n")
	var theirs: String = await _commit(session, "topic", "conflict.txt", "Theirs")
	expect(not theirs.is_empty(), "changed the line on topic")
	write_file(repo.path_join("topic.txt"), "topic\n")
	var adds: String = await _commit(session, "topic", "topic.txt", "Add topic.txt")
	expect(not adds.is_empty(), "added a file on topic")
	expect(await _switch(ops, session, "main"), "back on main")
	var dialog: MergeDialog = ops.merge_dialog()
	var ok: Button = dialog.get_ok_button()

	# One clean commit: the check, then Leave in Changes.
	ops.cherry_pick(adds, "Add topic.txt")
	expect(await wait_until(func() -> bool: return dialog.visible and not ok.disabled), "the check arrives")
	expect(dialog.is_picking() and dialog.title == "Cherry-pick onto main", "the dialog cherry-picks: %s" % dialog.title)
	expect(not dialog.source_button().visible and dialog.pick_chip().visible, "the commit is a plain chip")
	expect_eq(dialog.summary_texts(), PackedStringArray(["No conflicts", "1 file"]), "the badges say what it found")
	expect_eq(ok.text, "Cherry-pick", "the button picks the commit")
	expect(not dialog.compare_button().visible and not dialog.message_edit().visible, "no Compare, no message")
	expect(dialog.set_strategy("changes"), "Leave in Changes can be picked")
	expect_eq(ok.text, "Bring into Changes", "the button says where it goes")
	var card: TooltipCard = dialog.strategy_card("changes")
	expect(card != null and card.texts() == PackedStringArray(["Bring into Changes", "The changes are left uncommitted on main", ""]),
			"Leave in Changes' hover card: %s" % (card.texts() if card != null else PackedStringArray()))
	if card != null:
		card.free()
	var head: String = _tip(session, "main")
	ok.pressed.emit()
	expect(await wait_until(func() -> bool: return session.change_index("topic.txt") >= 0), "topic.txt arrives in Changes")
	expect_eq(_tip(session, "main"), head, "nothing was committed")
	expect_eq(session.operation(), "", "nothing is in progress")
	var box: CommitBox = view.changes().commit_box()
	expect(await wait_until(func() -> bool: return box.summary() == "Add topic.txt"),
			"the commit's message is offered: %s" % box.summary())
	box.set_message("", "")
	session.discard_paths(PackedStringArray(["topic.txt"]))
	expect(await wait_until(func() -> bool: return session.change_count() == 0), "clean again")

	# Two commits, the first conflicting: Leave in Changes is greyed.
	ops.cherry_pick_commits(PackedStringArray([theirs, adds]))
	expect(await wait_until(func() -> bool: return dialog.visible and not ok.disabled), "the check arrives")
	expect_eq(dialog.summary_texts(), PackedStringArray(["Conflicts", "2 files"]), "it stops on a conflict")
	expect_eq(dialog.conflict_paths(), PackedStringArray(["conflict.txt"]), "the conflicted file is listed")
	expect(not dialog.strategy_enabled("changes"), "Leave in Changes is greyed")
	expect_eq(dialog.strategy_reason("changes"), "Stops at “Theirs”: pick as commits", "with its reason")
	expect_eq(ok.text, "Cherry-pick and resolve…", "the button says it stops")
	expect_eq(dialog.commit_rows().size(), 2, "both commits are listed")
	dialog.hide()

	# A commit main has already: dimmed, and nothing left to pick.
	ops.cherry_pick(adds, "Add topic.txt")
	expect(await wait_until(func() -> bool: return dialog.visible and not ok.disabled), "the check arrives")
	ok.pressed.emit()
	expect(await wait_until(func() -> bool: return _tip(session, "main") != head and session.change_count() == 0),
			"the commit is picked")
	ops.cherry_pick(adds, "Add topic.txt")
	expect(await wait_until(func() -> bool: return dialog.visible and not dialog.summary_texts().has("Checking…")),
			"the check arrives")
	expect_eq(dialog.summary_texts(), PackedStringArray(["main already has these changes"]), "nothing is left")
	expect_eq(dialog.applied_rows().size(), 1, "the commit is dimmed")
	expect(not ok.visible, "only Close is offered")
	dialog.hide()

	# Leave in Changes over local edits to the same file asks first.
	write_file(conflict_path, "one\nours\nthree\nmine\n")
	expect(await wait_until(func() -> bool: return session.change_index("conflict.txt") >= 0), "conflict.txt is edited")
	ops.cherry_pick(theirs, "Theirs")
	expect(await wait_until(func() -> bool: return dialog.visible and not ok.disabled), "the check arrives")
	expect(dialog.summary_texts().has("1 shelved"), "Commit says it shelves: %s" % dialog.summary_texts())
	expect_eq(ok.text, "Shelve changes and cherry-pick", "and its button")
	expect(dialog.set_strategy("changes"), "Leave in Changes over one commit, even conflicting")
	expect(not dialog.summary_texts().has("1 shelved"), "Leave in Changes doesn't say it")
	expect_eq(ok.text, "Bring into Changes and resolve…", "its button doesn't either")
	ok.pressed.emit()
	var confirm: FormDialog = ops.confirm_dialog()
	expect(await wait_until(func() -> bool: return confirm.visible), "pressing it asks first")
	expect(confirm.question_text().contains("conflict.txt"), "naming the file: %s" % confirm.question_text())
	confirm.hide()
	expect_eq(read_file(conflict_path), "one\nours\nthree\nmine\n", "cancelled, nothing changed")
	main.queue_free()


## The commit `branch` points at, or "".
func _tip(session: RepoSession, branch: String) -> String:
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch" and String(ref["short_name"]) == branch:
			return String(ref["commit"])
	return ""


## Commits `path` on `branch` (checked out) and returns the new commit
## once the branch shows it, or "".
func _commit(session: RepoSession, branch: String, path: String, message: String) -> String:
	var before: String = _tip(session, branch)
	if not await wait_until(func() -> bool: return session.change_index(path) >= 0):
		return ""
	session.pick_all(false)
	if not session.pick_files(PackedStringArray([path]), true) or not session.can_commit(false):
		return ""
	session.commit(message, "", false)
	if not await wait_until(func() -> bool: return _tip(session, branch) != before and session.change_count() == 0):
		return ""
	return _tip(session, branch)


## Switches to `branch`, bringing the local changes along when asked.
func _switch(ops: RepoOps, session: RepoSession, branch: String) -> bool:
	ops.checkout_branch(branch)
	await wait_until(func() -> bool: return ops.switch_dialog().visible or session.current_branch() == branch, 5000)
	if ops.switch_dialog().visible:
		ops.switch_dialog().get_ok_button().pressed.emit()
	return await wait_until(func() -> bool: return session.current_branch() == branch)
