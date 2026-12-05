extends SmokeTest
## The Shelves band's actions on a repository it builds in the fixtures
## folder: Move to branch ▸ in a chip's menu (the current and recently checked
## out branches, then Other branch…), the palette's move pick list, a drop on
## another row, each with Undo; Undo on the rename-branch toast; Clean up
## shelves… (the ticks, the count, one-step discard and Undo, a deleted
## branch's row, nothing to clean); Restore's ▾ and Restore in new worktree
## (the prefilled form, the shelf restored there, Undo putting it back).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const OLD_DATE: String = "2020-01-02T03:04:05 +0000"


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("shelf_actions_smoke: no --fixtures, skipped")
		return
	L10n.apply("en")
	var repo: String = fixtures.path_join("shelf-actions")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var errors: Array[String] = []
	session.job_finished.connect(func(_id: int, label: String, ok: bool, error: Dictionary) -> void:
		if not ok:
			errors.append("%s: %s" % [label, error]))
	expect(await wait_until(func() -> bool: return session.shelves().size() == 4), "the four shelves load")
	expect(Actions.run_action(&"view.shelves"), "Shelves opens")
	var view: ChangesView = page.changes()
	var band: ShelfBand = view.shelf_band()
	var ops: RepoOps = page.ops()
	var form: FormDialog = ops.form()
	var toasts: Toasts = main.toasts()
	await _move(session, view, band, toasts)
	await _rename_branch(session, ops, form, toasts)
	await _cleanup(session, view, band, ops, form, toasts)
	await _restore_in_new_worktree(repo, session, view, band, ops, form, toasts)
	expect(errors.is_empty(), "no operation failed: %s" % [errors])
	main.queue_free()


# --- Move to branch ---------------------------------------------------------------

func _move(session: RepoSession, view: ChangesView, band: ShelfBand, toasts: Toasts) -> void:
	band.select_shelf(_oid(session, "Login form"))
	expect(await wait_until(func() -> bool: return _has_branch(session, "topic")), "the branches load")
	var chip: ShelfChip = band.chip(_oid(session, "Login form"))
	chip.clicked.emit(MOUSE_BUTTON_RIGHT, chip.get_screen_position(), false)
	var menu: ActionMenu = view.context_menu()
	expect(menu.visible, "a chip's menu opens")
	expect_eq(menu.top_labels(), PackedStringArray(["Restore", "Restore in new worktree…", "Rename",
			"Move to branch", "Discard…"]), "Restore, in a new worktree, Rename, Move to branch ▸ and Discard")
	var move: ActionMenu = menu.submenu("Move to branch")
	expect(move != null, "Move to branch is a submenu")
	if move == null:
		return
	expect_eq(move.top_labels(), PackedStringArray(["topic", "Other branch…"]),
			"the recently checked-out branch, then Other branch… (not its own main, nor never checked-out other)")
	expect(move.press("topic"), "choose topic")
	expect(await wait_until(func() -> bool: return _branch(session, "Login form") == "topic"), "the shelf moved to topic")
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Moved “Login form” to topic")),
			"a toast says so: %s" % [toasts.toast_texts()])
	expect(toasts.press_fix("Undo", "Moved “Login form”"), "its Undo is offered")
	expect(await wait_until(func() -> bool: return _branch(session, "Login form") == "main"), "Undo moves it back")

	# The palette: Move shelf to branch… opens the branch list to pick.
	band.select_shelf(_oid(session, "Login form"))
	expect_eq(Actions.get_action(&"shelf.move_other").label, "Move shelf to branch…", "the palette's name")
	expect(Actions.run_action(&"shelf.move_other"), "Move shelf to branch… runs")
	var popover: BranchPopover = view.move_popover()
	expect(popover != null and await wait_until(func() -> bool: return popover.visible), "the branch list opens")
	if popover == null:
		return
	expect_eq(popover.header_text(), "Move “Login form” to", "saying what moves")
	expect(not "main" in popover.row_names(), "not to the shelf's own branch: %s" % [popover.row_names()])
	expect("other" in popover.row_names() and "topic" in popover.row_names(), "every other local branch")
	expect(not "origin/main" in popover.row_names(), "no remote branches")
	popover.set_filter("other")
	press("Enter", popover)
	expect(await wait_until(func() -> bool: return _branch(session, "Login form") == "other"), "the pick moves it")
	expect(not popover.visible, "and closes the list")
	expect(toasts.press_fix("Undo", "Moved “Login form”"), "with Undo")
	expect(await wait_until(func() -> bool: return _branch(session, "Login form") == "main"), "back on main")

	# A chip dropped on another row moves too.
	await wait_until(func() -> bool: return band.row_control("topic") != null)
	var shelf: Dictionary = _shelf(session, "Login form")
	band.drop_on("topic", {"kind": "shelf", "shelf": shelf})
	expect(await wait_until(func() -> bool: return _branch(session, "Login form") == "topic"), "a drop on topic's row")
	expect(toasts.press_fix("Undo", "Moved “Login form”"), "with Undo")
	expect(await wait_until(func() -> bool: return _branch(session, "Login form") == "main"), "back on main")


# --- Rename branch's Undo ---------------------------------------------------------

func _rename_branch(session: RepoSession, ops: RepoOps, form: FormDialog, toasts: Toasts) -> void:
	ops.rename_branch("topic")
	expect(form.visible, "Rename branch asks for the name")
	(form.field("name") as LineEdit).text = "topic-renamed"
	expect(form.submit(), "the form submits")
	expect(await wait_until(func() -> bool: return _branch(session, "Left when switching") == "topic-renamed"),
			"the branch's shelves follow the rename")
	expect(toasts.press_fix("Undo", "Renamed topic"), "the rename's toast offers Undo: %s" % [toasts.toast_texts()])
	expect(await wait_until(func() -> bool: return _has_branch(session, "topic") \
			and _branch(session, "Left when switching") == "topic"), "Undo renames it back, shelves too")


# --- Clean up shelves -------------------------------------------------------------

func _cleanup(session: RepoSession, view: ChangesView, band: ShelfBand, ops: RepoOps, form: FormDialog,
		toasts: Toasts) -> void:
	band.more_button().pressed.emit()
	expect(&"shelf.cleanup" in view.context_menu().action_ids(), "⋯ has Clean up…")
	view.context_menu().hide()
	expect(Actions.run_action(&"shelf.cleanup"), "Clean up shelves… runs")
	expect(await wait_until(func() -> bool: return form.visible), "the cleanup form opens once checked")
	expect_eq(form.title, "Clean up shelves", "titled")
	var texts: PackedStringArray = form.item_texts()
	var ticks: Dictionary = _ticks(form)
	expect(texts.has("Dead work") and texts.has("Left when switching") and texts.has("Old notes"),
			"the deleted branch's, the old automatic and the old hand-made shelves: %s" % [texts])
	expect_eq(ticks.get("Dead work"), true, "a deleted branch's shelf is ticked")
	expect_eq(ticks.get("Left when switching"), true, "an old automatic shelf is ticked")
	expect_eq(ticks.get("Old notes"), false, "an old hand-made one is not")
	expect(not ticks.get("Login form", false), "a recent shelf is never ticked")
	expect_eq(form.get_ok_button().text, "Discard 2", "the button counts the ticked shelves")
	var key: String = _key(form, "Left when switching")
	(form.field(key) as CheckBox).button_pressed = false
	expect_eq(form.get_ok_button().text, "Discard", "and follows the ticks")
	var before: int = session.shelves().size()
	expect(form.submit(), "Discard")
	expect(await wait_until(func() -> bool: return session.shelves().size() == before - 1), "one shelf discarded")
	expect(_shelf(session, "Dead work").is_empty(), "the ticked one")
	expect(toasts.press_fix("Undo", "Discarded 1 shelf"), "the toast offers Undo: %s" % [toasts.toast_texts()])
	expect(await wait_until(func() -> bool: return not _shelf(session, "Dead work").is_empty()), "Undo brings it back")

	# A deleted branch's row: Clean up these shelves…, that branch's only.
	await wait_until(func() -> bool: return band.row_control("dead") != null)
	var click: InputEventMouseButton = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_RIGHT
	click.pressed = true
	band.row_control("dead").get_child(0).gui_input.emit(click)
	expect_eq(view.context_menu().action_ids(), [&"shelf.cleanup_branch"] as Array[StringName],
			"a deleted branch's row has Clean up these shelves…")
	expect(view.context_menu().press_id(&"shelf.cleanup_branch"), "run it")
	expect(await wait_until(func() -> bool: return form.visible), "the form opens")
	expect_eq(form.item_texts(), PackedStringArray(["Dead work"]), "listing that branch's shelves only")
	form.hide()
	view.context_menu().hide()
	band.row_control("main").get_child(0).gui_input.emit(click)
	expect(not view.context_menu().visible, "an existing branch's row has no menu")

	# Nothing to clean: a toast instead of the form.
	ops.cleanup_shelves("main")
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("No shelves to clean up")),
			"a branch with nothing to clean says so: %s" % [toasts.toast_texts()])
	expect(not form.visible, "without the form")


# --- Restore in new worktree ------------------------------------------------------

func _restore_in_new_worktree(repo: String, session: RepoSession, view: ChangesView, band: ShelfBand,
		ops: RepoOps, form: FormDialog, toasts: Toasts) -> void:
	band.select_shelf(_oid(session, "Login form"))
	(band.restore_button() as SplitButton).menu_requested.emit()
	expect_eq(view.context_menu().action_ids(), [&"shelf.restore_new_worktree"] as Array[StringName],
			"Restore's ▾ has Restore in new worktree…")
	view.context_menu().hide()

	var prefix: String = String(Core.settings()["branch_prefix"])
	_git(repo, ["branch", prefix + "taken"])
	expect(await wait_until(func() -> bool: return _has_branch(session, prefix + "taken")), "a taken name shows")
	expect_eq(ops.shelf_branch_name("Taken!"), prefix + "taken-2", "a taken name gets -2")
	expect_eq(ops.shelf_branch_name("  Fix: the API's bug  "), prefix + "fix-the-api-s-bug", "a branch-safe slug")
	expect_eq(ops.shelf_branch_name("???"), prefix + "shelf", "nothing left: shelf")

	var shelf: Dictionary = _shelf(session, "Login form")
	expect(Actions.run_action(&"shelf.restore_new_worktree"), "Restore in new worktree… runs")
	expect(await wait_until(func() -> bool: return form.visible), "New worktree opens")
	expect_eq(form.title, "New worktree", "the New worktree form")
	expect_eq((form.field("name") as LineEdit).text, prefix + "login-form", "the branch named after the shelf")
	expect_eq(ops.new_worktree_base(), String(shelf["base"]), "From the commit the shelf was made on")
	expect_eq(ops.base_text(), "main", "shown as the shelf's branch, whose tip it is")
	# After the one-column cleanup form, the hidden folder field hides its label too.
	var folder: Control = form.field("folder")
	while folder != null and not folder.get_parent() is GridContainer:
		folder = folder.get_parent() as Control
	var folder_label: Control = folder.get_parent().get_child(folder.get_index() - 1) as Control if folder != null else null
	expect(folder_label != null and not folder_label.visible, "the hidden folder field's label is hidden")
	expect(form.submit(), "Create")
	expect(await wait_until(func() -> bool: return _shelf(session, "Login form").is_empty(), 20_000),
			"the shelf was restored there and dropped")
	var path: String = _worktree_of(repo, prefix + "login-form")
	expect(not path.is_empty(), "the worktree exists")
	expect_eq(read_file(path.path_join("a.txt")), "login\n", "with the shelf's edit")
	expect_eq(read_file(path.path_join("form.txt")), "untracked\n", "and its untracked file")
	expect_eq(read_file(repo.path_join("a.txt")), "a\n", "the main worktree is left alone")
	var created: String = "New worktree %s  ·  restored “Login form”" % path.get_file()
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has(created)),
			"the toast says the shelf was restored: %s" % [toasts.toast_texts()])
	expect(toasts.press_fix("Undo", "New worktree"), "with Undo")
	expect(await wait_until(func() -> bool: return not _shelf(session, "Login form").is_empty(), 20_000),
			"Undo puts the shelf back")
	expect(await wait_until(func() -> bool: return not DirAccess.dir_exists_absolute(path)),
			"and removes the worktree")
	expect(await wait_until(func() -> bool: return not _has_branch(session, prefix + "login-form")), "and its branch")

	# A base no branch or tag points at any more: its subject, the hash muted.
	for line: String in _git(repo, ["for-each-ref", "--format=%(refname:short)", "refs/heads"]).split("\n"):
		if line != "main":
			_git(repo, ["branch", "-q", "-D", line])
	_git(repo, ["commit", "-q", "--allow-empty", "-m", "Later work"])
	shelf = _shelf(session, "Login form")
	# Wait for the refs to show main moved off the base too, or From names it.
	expect(await wait_until(func() -> bool:
		return not _has_branch(session, "other") and not _ref_at(session, String(shelf["base"])) \
				and String(_shelf(session, "Login form").get("base_subject", "")) == "base"),
			"the shelf knows its base commit's subject: %s" % [_shelf(session, "Login form")])
	band.select_shelf(_oid(session, "Login form"))
	expect(Actions.run_action(&"shelf.restore_new_worktree"), "Restore in new worktree… runs again")
	expect(await wait_until(func() -> bool: return form.visible), "New worktree opens")
	expect_eq(ops.new_worktree_base(), String(shelf["base"]), "From is still the commit")
	expect_eq(ops.base_text(), "base %s" % ShortHash.of(String(shelf["base"])), "shown by its subject and short hash")
	var parts: Node = ops.base_button().get_node_or_null(^"Commit")
	expect(parts != null and (parts.get_child(1) as Label).theme_type_variation == &"DimLabel", "the hash muted")
	expect_eq(ops.base_button().text, "", "not the button's own text beside it")
	ops.base_popover().base_chosen.emit("main")
	expect_eq(ops.base_text(), "main", "a branch picked from the list replaces it")
	expect(ops.base_button().get_node_or_null(^"Commit") == null, "the commit's parts gone")
	form.hide()


# --- Helpers ----------------------------------------------------------------------

func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	write_file(repo.path_join("a.txt"), "a\n")
	_git(repo, ["add", "."])
	_git(repo, ["commit", "-q", "-m", "base"])
	for branch: String in ["topic", "other", "dead"]:
		_git(repo, ["branch", branch])
	_git(repo, ["checkout", "-q", "topic"])
	_git(repo, ["checkout", "-q", "main"])
	_stash(repo, "gitbello-shelf: dead: Dead work", "dead\n")
	_git(repo, ["branch", "-q", "-D", "dead"])
	OS.set_environment("GIT_AUTHOR_DATE", OLD_DATE)
	OS.set_environment("GIT_COMMITTER_DATE", OLD_DATE)
	_stash(repo, "gitbello-shelf (auto): topic: Left when switching", "left\n")
	_stash(repo, "gitbello-shelf: other: Old notes", "notes\n")
	OS.unset_environment("GIT_AUTHOR_DATE")
	OS.unset_environment("GIT_COMMITTER_DATE")
	write_file(repo.path_join("form.txt"), "untracked\n")
	_stash(repo, "gitbello-shelf: main: Login form", "login\n", true)


func _stash(repo: String, message: String, text: String, untracked: bool = false) -> void:
	write_file(repo.path_join("a.txt"), text)
	var args: Array[String] = ["stash", "push", "-q", "-m", message]
	if untracked:
		args.insert(3, "--include-untracked")
	_git(repo, PackedStringArray(args))


## The cleanup form's rows: name -> ticked.
func _ticks(form: FormDialog) -> Dictionary:
	var out: Dictionary = {}
	var values: Dictionary = form.values()
	var texts: PackedStringArray = form.item_texts()
	for i: int in texts.size():
		out[texts[i]] = bool(values.get("shelf%d" % i, false))
	return out


func _key(form: FormDialog, text: String) -> String:
	return "shelf%d" % form.item_texts().find(text)


func _shelf(session: RepoSession, shelf_name: String) -> Dictionary:
	for shelf: Dictionary in session.shelves():
		if String(shelf.get("name", "")) == shelf_name:
			return shelf
	return {}


func _oid(session: RepoSession, shelf_name: String) -> String:
	return String(_shelf(session, shelf_name).get("oid", ""))


func _branch(session: RepoSession, shelf_name: String) -> String:
	return String(_shelf(session, shelf_name).get("branch", ""))


func _has_branch(session: RepoSession, branch: String) -> bool:
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch" and String(ref["short_name"]) == branch:
			return true
	return false


## Whether the session's refs still have a branch or tag at commit `oid`.
func _ref_at(session: RepoSession, oid: String) -> bool:
	for ref: Dictionary in session.branch_refs():
		if String(ref["commit"]) == oid:
			return true
	return false


## The folder of the worktree that has `branch` checked out, or "".
func _worktree_of(repo: String, branch: String) -> String:
	var path: String = ""
	for line: String in _git(repo, ["worktree", "list", "--porcelain"]).split("\n"):
		if line.begins_with("worktree "):
			path = line.trim_prefix("worktree ")
		elif line == "branch refs/heads/" + branch:
			return path
	return ""


static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
