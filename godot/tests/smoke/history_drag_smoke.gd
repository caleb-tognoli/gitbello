extends SmokeTest
## Drag and drop in History (UX.md Drag and drop), with real pointer drags:
## two selected commits moved to a gap as one edit with one Undo, a commit
## squashed through its message form, a conflicting move that asks first, a
## label merged and a commit cherry-picked onto the current branch, onto one
## that is switched to and onto one in another worktree, Escape, clicks on a
## selected row, and the menu's actions for several commits. What git ends up
## with is tested in core (`history_edit::arranges_commits_anywhere`).
## Builds its repository under `--fixtures`; skipped without it.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _page: RepoTab = null
var _list: CommitList = null


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("history_drag_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("history-drag")
	_build_repo(repo, fixtures.path_join("history-drag-away"))
	Core.set_history_compact(true)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	get_viewport().notify_mouse_entered()
	await get_tree().process_frame
	_page = main.open_repo(repo)
	var session: RepoSession = _page.session
	expect(await wait_until(func() -> bool: return session.is_ready()), "the repository opened")
	_page.show_view(WorktreeView.View.HISTORY)
	_page.history().set_all_branches(true)
	_list = _page.history().commit_list()
	expect(await wait_until(func() -> bool: return _list.row_count() == 8), "History lists all branches")
	expect(await wait_until(func() -> bool:
		return not session.rewrite_messages(_oid("Six")).is_empty() and session.branch_refs().size() == 3),
			"history can be edited")
	await _moves(session)
	await _squashes(session)
	await _drops_on_labels(session)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()


func _moves(session: RepoSession) -> void:
	var drag: HistoryDrag = _page.history().drag()
	var ops: RepoOps = _page.ops()
	# A press on one of two selected rows keeps both until the release.
	_select(["Three", "Two"])
	var three: Vector2 = _at("Three", 0.5)
	_button(three, true)
	expect_eq(_list.selected_rows().size(), 2, "pressing a selected row keeps the selection")
	_button(three, false)
	expect_eq(_list.selected_rows().size(), 1, "releasing it there selects it alone")

	# Near an edge a drag scrolls the list, faster nearer it.
	expect(drag.scroll_step(2.0, 200.0, 0.1) < drag.scroll_step(12.0, 200.0, 0.1), "near the top: up")
	expect(drag.scroll_step(198.0, 200.0, 0.1) > drag.scroll_step(188.0, 200.0, 0.1), "near the bottom: down")
	expect_eq(drag.scroll_step(100.0, 200.0, 0.1), 0.0, "not in the middle")

	# The menu's actions for several commits.
	expect(not Actions.get_action(&"commit.squash_selected").is_visible(), "no Squash commits… with one selected")
	_select(["Three", "Two"])
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.squash_selected")), "Squash runs on two")
	expect_eq(Actions.get_action(&"commit.squash_selected").menu_label, tr("Squash %d commits…") % 2, "it counts them")
	expect(not Actions.is_enabled(&"commit.cherry_pick_selected"), "commits of the branch are not cherry-picked onto it")
	expect(not Actions.get_action(&"commit.cherry_pick").is_visible(), "one commit's Cherry-pick gives way")

	# Escape cancels; a blocked drop says why and does nothing.
	await _drag(three, _at("Five", 0.05), func() -> void:
		expect_eq(drag.hint(), tr("Move above “%s”") % "Five", "the card says where they go")
		expect(drag.can_drop(), "they can drop there")
		var escape: InputEventKey = InputEventKey.new()
		escape.keycode = KEY_ESCAPE
		escape.pressed = true
		get_viewport().push_input(escape))
	expect(not get_viewport().gui_is_dragging() and drag.hint().is_empty(), "Escape ends the drag")
	await _drag(three, _at("Away work", 0.5), func() -> void:
		expect_eq(drag.hint(), tr("Not on %s") % "main", "another branch's commit takes no squash")
		expect(not drag.can_drop(), "nothing drops there"))

	# Both move as one edit; Undo takes it back.
	var head: String = _oid("Six")
	_select(["Three", "Two"])
	await _drag(three, _at("Five", 0.05))
	expect(await wait_until(func() -> bool:
		return String(session.undoable_commit().get("rewrite", "")) == "move"), "the drop moved them")
	expect_eq(int(session.undoable_commit().get("rewrite_commits", 0)), 2, "both of them")
	expect(not ops.confirm_dialog().visible, "a clean move of unpushed commits does not ask")
	expect(await wait_until(func() -> bool:
		return _subjects() == PackedStringArray(["Six", "Three", "Two", "Five", "Four", "One"])),
			"History shows the new order: %s" % [_subjects()])
	await _undo(session, head)

	# Six edits Five's file: moving it below Five asks first.
	await _drag(_at("Six", 0.5), _at("Four", 0.05))
	expect(await wait_until(func() -> bool: return ops.confirm_dialog().visible), "a conflicting move asks first")
	expect(ops.confirm_dialog().question_text().contains("five.txt"), "it names the file: %s"
			% ops.confirm_dialog().question_text())
	expect_eq(ops.confirm_dialog().get_ok_button().text, "Move anyway", "and offers to go on")
	ops.confirm_dialog().hide()
	expect_eq(String(session.status().get("oid", "")), head, "nothing changed")


func _squashes(session: RepoSession) -> void:
	var drag: HistoryDrag = _page.history().drag()
	var form: FormDialog = _page.ops().form()
	var head: String = _oid("Six")
	await _drag(_at("Four", 0.5), _at("Two", 0.5), func() -> void:
		expect_eq(drag.hint(), tr("Squash into “%s”") % "Two", "the middle of a row squashes"))
	expect(await wait_until(func() -> bool: return form.visible), "a squash asks for the message")
	expect_eq((form.field("summary") as LineEdit).text, "Two", "starting from the target's")
	expect(form.submit(), "the message is accepted")
	expect(await wait_until(func() -> bool:
		return String(session.undoable_commit().get("rewrite", "")) == "squash_into"), "the drop squashed it")
	await _undo(session, head)


func _drops_on_labels(session: RepoSession) -> void:
	var drag: HistoryDrag = _page.history().drag()
	var dialog: MergeDialog = _page.ops().merge_dialog()
	await _drag(_label("topic"), _label("main"), func() -> void:
		expect_eq(drag.hint(), tr("Merge into %s") % "main" + "…", "a label on the current branch merges"))
	expect(await wait_until(func() -> bool: return dialog.visible), "the merge dialog opens")
	dialog.hide()
	await _drag(_at("Topic work", 0.5), _label("main"), func() -> void:
		expect_eq(drag.hint(), tr("Cherry-pick onto %s") % "main" + "…", "a commit on it is cherry-picked"))
	expect(await wait_until(func() -> bool: return dialog.visible), "the cherry-pick dialog opens")
	dialog.hide()

	# Checked out in another worktree: it shows there.
	var home: String = _page.active_view().worktree_path()
	await _drag(_label("topic"), _label("away"), func() -> void:
		expect_eq(drag.hint(), tr("Go to %s's worktree and merge") % "away" + "…", "a branch in a worktree"))
	expect(await wait_until(func() -> bool:
		return _page.session.current_branch() == "away" and _page.ops().merge_dialog().visible),
			"the merge dialog opens in its worktree")
	_page.ops().merge_dialog().hide()
	_page.show_worktree(home)
	expect(await wait_until(func() -> bool: return _page.session == session), "back in the first worktree")
	await _settle()

	# Not checked out: switched to first.
	await _drag(_label("main"), _label("topic"), func() -> void:
		expect_eq(drag.hint(), tr("Switch to %s and merge") % "topic" + "…", "a branch not checked out"))
	expect(await wait_until(func() -> bool: return session.current_branch() == "topic" and dialog.visible),
			"it switches, then opens the merge dialog")
	dialog.hide()


func _undo(session: RepoSession, head: String) -> void:
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"commit.undo")), "Undo is offered")
	Actions.run_action(&"commit.undo")
	expect(await wait_until(func() -> bool:
		return String(session.status().get("oid", "")) == head and _list.row_count() == 8 \
				and _row("Six") >= 0 and _oid("Six") == head \
				and not session.rewrite_messages(head).is_empty()), "Undo put the branch back")
	await _settle()


# --- Rows and the pointer ------------------------------------------------------------

func _row(subject: String) -> int:
	for row: int in _list.row_count():
		if String(_list.row_data(row).get("subject", "")) == subject:
			return row
	return -1


func _oid(subject: String) -> String:
	return _list.hash_at(_row(subject))


## The current branch's subjects, newest first.
func _subjects() -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: int in _list.row_count():
		var data: Dictionary = _list.row_data(row)
		if bool(data.get("in_head", false)):
			out.append(String(data["subject"]))
	return out


func _select(subjects: Array[String]) -> void:
	for i: int in subjects.size():
		_button(_at(subjects[i], 0.5), true, i > 0)
		_button(_at(subjects[i], 0.5), false, i > 0)


## The point `part` down `subject`'s row, on its subject.
func _at(subject: String, part: float) -> Vector2:
	var row: int = _row(subject)
	return _list.global_position + Vector2(_list.text_left() + 12.0,
			_list.row_top(row) + _list.row_extent(row) * part - _list.scroll_offset())


## The middle of `branch`'s label.
func _label(branch: String) -> Vector2:
	for row: int in _list.row_count():
		for hit: Array in _list.chip_rects(row):
			var at: Vector2 = (hit[0] as Rect2).get_center()
			if String(_list.label_at(row, at).get("short", "")) == branch:
				return _list.global_position + at
	expect(false, "%s's label is drawn" % branch)
	return Vector2.ZERO


func _button(at: Vector2, pressed: bool, ctrl: bool = false) -> void:
	var event: InputEventMouseButton = InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = pressed
	event.ctrl_pressed = ctrl
	event.position = at
	event.global_position = at
	get_viewport().push_input(event, true)


## Drags from `from` to `to` in steps; `over` runs before the release.
func _drag(from: Vector2, to: Vector2, over: Callable = Callable()) -> void:
	_motion(from, Vector2.ZERO, false)
	_button(from, true)
	for i: int in range(1, 9):
		_motion(from.lerp(to, i / 8.0), (to - from) / 8.0, true)
		await get_tree().process_frame
	if over.is_valid():
		over.call()
	_button(to, false)
	await _settle()


func _motion(at: Vector2, relative: Vector2, held: bool) -> void:
	var motion: InputEventMouseMotion = InputEventMouseMotion.new()
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT if held else 0 as MouseButtonMask
	motion.position = at
	motion.global_position = at
	motion.relative = relative
	get_viewport().push_input(motion, true)


func _settle() -> void:
	for _i: int in 4:
		await get_tree().process_frame


# --- The repository ------------------------------------------------------------------

## `main`: One … Six, each adding its file but Six, which edits five.txt;
## `topic` (Topic work) and `away` (Away work, in a worktree) from Two.
func _build_repo(repo: String, away: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Ada Lovelace"])
	_git(repo, ["config", "user.email", "ada@example.com"])
	_commit(repo, "one.txt", "One")
	_commit(repo, "two.txt", "Two")
	_git(repo, ["checkout", "-q", "-b", "topic"])
	_commit(repo, "topic.txt", "Topic work")
	_git(repo, ["checkout", "-q", "-b", "away", "main"])
	_commit(repo, "away.txt", "Away work")
	_git(repo, ["checkout", "-q", "main"])
	for entry: Array in [["three.txt", "Three"], ["four.txt", "Four"], ["five.txt", "Five"], ["five.txt", "Six"]]:
		_commit(repo, entry[0], entry[1])
	_git(repo, ["worktree", "add", "-q", away, "away"])


func _commit(repo: String, file_name: String, subject: String) -> void:
	var file: FileAccess = FileAccess.open(repo.path_join(file_name), FileAccess.WRITE)
	file.store_string(subject + "\n")
	file.close()
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", subject])


func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)
