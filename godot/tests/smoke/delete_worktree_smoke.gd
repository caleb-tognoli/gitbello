extends SmokeTest
## The delete dialogs' item rows and the worktree delete's checks. A click
## right on a row's check box toggles it once (the row and the box used to
## toggle it twice), as does a click on its name, and Space. With
## `--fixtures`, on a repository built for it: a squash-merged branch's row
## fills in as "squash-merged" and ticks itself, and its toast says
## "Deleted worktree and branch" with both names; a detached worktree offers
## to keep its commits on no branch as a branch (renamed here); a rebasing
## worktree offers its branch, unticked, and says the rebase goes (those two
## forms are cancelled: what a delete keeps is core's). A worktree with
## changes, deleted while it shows, offers Shelve changes, ticked; the one
## shown before it comes back, and its toast's Show shelf opens the shelf.

const FORM: PackedScene = preload("res://ui/form_dialog/form_dialog.tscn")
const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"]


func run() -> void:
	await _test_item_clicks()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("delete_worktree_smoke: no --fixtures, skipped the worktree checks")
		return
	var repo: String = fixtures.path_join("delete-dialog")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.worktrees().size() == 4 and session.is_ready()),
			"the three linked worktrees are listed")
	var form: FormDialog = page.ops().form()
	await _squashed(page, session, form, main.toasts())
	await _detached(page, session, form)
	await _rebasing(page, session, form)
	await _shelved(page, repo, main.toasts())
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _test_item_clicks() -> void:
	var form: FormDialog = FORM.instantiate() as FormDialog
	add_child(form)
	form.begin("Delete worktree", "Delete", func(_values: Dictionary) -> void: pass)
	var check: CheckBox = form.add_item("item", &"GitBranch", "topic", false, false, [{"text": "merged", "tone": &"success"}])
	form.open()
	await get_tree().process_frame
	await get_tree().process_frame
	_click(form, check.get_global_rect().get_center())
	expect(check.button_pressed, "a click on the box ticks it once")
	_click(form, check.get_global_rect().get_center())
	expect(not check.button_pressed, "another click unticks it")
	var chip: Control = check.get_parent().get_child(check.get_index() + 2) as Control
	_click(form, chip.get_global_rect().get_center())
	expect(check.button_pressed, "a click on the name ticks it")
	check.grab_focus()
	press("Space", form)
	await get_tree().process_frame
	expect(not check.button_pressed, "Space unticks it")
	form.set_item_facts("item", [{"text": "Checking…", "busy": true}])
	await get_tree().process_frame
	expect_eq(form.item_facts("item"), PackedStringArray(["Checking…"]), "facts can change while open")
	form.suggest_item("item", true)
	expect(not check.button_pressed, "a suggestion leaves a box the user changed")
	form.hide()
	form.queue_free()


## A left click (press and release) at `at` in `window`.
func _click(window: Window, at: Vector2) -> void:
	for pressed: bool in [true, false]:
		var event: InputEventMouseButton = InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = at
		event.global_position = at
		window.push_input(event)


func _squashed(page: RepoTab, session: RepoSession, form: FormDialog, toasts: Toasts) -> void:
	# The dialog offers the branch the listed worktree has; wait for it to be
	# read (slow runners list the worktree first).
	expect(await wait_until(func() -> bool: return String(_worktree(session, "wt-squashed").get("branch", "")) == "squashed"),
			"the worktree's branch is read: %s" % _worktree(session, "wt-squashed"))
	expect(await _menu_for(page, session, "wt-squashed"), "the menu offers delete")
	expect(await wait_until(func() -> bool: return form.visible and form.field("delete_branch") != null),
			"the dialog opens with the branch: %s, fields %s" % [form.title, form._fields.keys()])
	if form.field("delete_branch") == null:
		form.hide()
		return
	var branch: CheckBox = form.field("delete_branch") as CheckBox
	expect(await wait_until(func() -> bool: return branch.button_pressed), "a squash-merged branch ticks itself")
	expect_eq(form.item_facts("delete_branch"), PackedStringArray(["squash-merged"]),
			"its row says it is squash-merged")
	# The toast names what kind of thing went, then each name on its row.
	expect(form.submit(), "delete submitted")
	expect(await wait_until(func() -> bool: return session.worktrees().size() == 3), "the worktree was deleted")
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Deleted worktree and branch")),
			"the toast says a worktree and a branch went: %s" % [toasts.toast_texts()])
	expect(toasts.toast_names().has("wt-squashed, squashed"),
			"and names the folder, then the branch: %s" % [toasts.toast_names()])


func _detached(page: RepoTab, session: RepoSession, form: FormDialog) -> void:
	expect(await _menu_for(page, session, "wt-detached"), "a detached worktree can be deleted")
	expect(await wait_until(func() -> bool: return form.visible and form.field("keep") != null),
			"keeping its commits is offered")
	var keep: CheckBox = form.field("keep") as CheckBox
	expect(keep.button_pressed, "and ticked")
	expect(form.field("delete_branch") == null, "no branch is offered")
	await get_tree().process_frame
	_click(form, keep.get_global_rect().get_center())
	expect(not keep.button_pressed, "a click unticks keeping")
	expect("1 commit on no branch" in form.item_facts("folder"), "unticked, the folder says what goes")
	await get_tree().process_frame
	await get_tree().process_frame
	_click(form, keep.get_global_rect().get_center())
	expect(keep.button_pressed, "another click ticks it again")
	expect(not "1 commit on no branch" in form.item_facts("folder"), "ticked, nothing is lost")
	var rename: LineEdit = form.field("keep_name") as LineEdit
	await get_tree().process_frame
	var chip: Control = rename.get_parent().get_child(rename.get_index() - 1) as Control
	_click(form, chip.get_global_rect().get_center())
	expect(rename.visible and not chip.visible, "a click on the name edits it")
	expect_eq(rename.text, "wt-detached", "the new branch is named after the folder")
	rename.text = "main"
	rename.text_changed.emit(rename.text)
	expect(form.get_ok_button().disabled, "a name in use is refused")
	rename.text = "kept"
	rename.text_changed.emit(rename.text)
	expect(not form.get_ok_button().disabled, "a free name is fine")
	# What the delete keeps is core's (worktrees and delete tests).
	form.hide()


func _rebasing(page: RepoTab, session: RepoSession, form: FormDialog) -> void:
	expect(await _menu_for(page, session, "wt-rebasing"), "a rebasing worktree can be deleted")
	expect(await wait_until(func() -> bool: return form.visible and form.field("delete_branch") != null),
			"its branch is offered")
	var branch: CheckBox = form.field("delete_branch") as CheckBox
	var checked: Callable = func() -> bool:
		var facts: PackedStringArray = form.item_facts("delete_branch")
		return not facts.is_empty() and not "Checking…" in facts
	expect(await wait_until(checked), "the branch's check arrives")
	expect(not branch.button_pressed, "a rebasing branch is not ticked")
	expect_eq(form.item_facts("delete_branch"), PackedStringArray(["1 not in main"]), "and says what is not in main")
	expect("rebasing" in form.item_facts("folder"), "the folder says the rebase goes")
	form.hide()


func _shelved(page: RepoTab, repo: String, toasts: Toasts) -> void:
	var rebasing: String = repo.path_join("../wt-rebasing").simplify_path()
	var detached: String = repo.path_join("../wt-detached").simplify_path()
	for path: String in [rebasing, detached]:
		expect(page.show_worktree(path), "%s shows" % path.get_file())
		expect(await wait_until(func() -> bool: return page.active_view().session.is_ready()), "and loads")
	write_file(detached.path_join("draft.txt"), "draft\n")
	var session: RepoSession = page.active_view().session
	session.refresh()
	expect(await wait_until(func() -> bool: return int(_worktree(session, "wt-detached").get("changed", 0)) == 1),
			"the new file counts as a change")
	expect(await _menu_for(page, session, "wt-detached"), "the shown worktree can be deleted")
	var form: FormDialog = page.ops().form()
	expect(await wait_until(func() -> bool: return form.visible and form.field("keep") != null), "the dialog opens")
	var shelve: CheckBox = form.field("shelve") as CheckBox
	expect(shelve != null and shelve.button_pressed, "shelving its changes is offered, ticked")
	if shelve == null:
		form.hide()
		return
	expect_eq(form.item_facts("shelve"), PackedStringArray(["1 file"]), "with the files it keeps")
	expect(not "1 changed file" in form.item_facts("folder"), "the folder says nothing is lost")
	shelve.button_pressed = false
	expect_eq(form.item_facts("shelve"), PackedStringArray(["1 file lost"]), "unticked, it says what is lost")
	shelve.button_pressed = true
	expect(form.submit(), "delete submitted")
	expect(await wait_until(func() -> bool: return toasts.toast_names().has("wt-detached, 1 file shelved")),
			"the toast says the file is shelved: %s" % [toasts.toast_names()])
	expect(Paths.same(page.active_view().worktree_path(), rebasing),
			"the worktree shown before comes back: %s" % page.active_view().worktree_path())
	expect(toasts.press_fix("Show shelf"), "it offers Show shelf: %s" % [toasts.fix_labels()])
	expect(page.active_view().view == WorktreeView.View.SHELVES, "which opens Shelves")
	expect(await wait_until(func() -> bool:
		return String(page.active_view().changes().selected_shelf().get("name", "")) == "Left when deleting wt-detached"),
			"on that shelf, once the list has it")


## `repo`: `main`; `squashed`, squash-merged into main, in worktree
## `wt-squashed`; `wt-detached` with a commit on no branch; `wt-rebasing` on
## `rebasing`, stopped in a rebase onto main.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), "a\n")
	_commit(repo, "first")
	_git(repo, ["switch", "-q", "-c", "squashed"])
	write_file(repo.path_join("s.txt"), "1\n")
	_commit(repo, "squashed 1")
	write_file(repo.path_join("t.txt"), "2\n")
	_commit(repo, "squashed 2")
	_git(repo, ["switch", "-q", "-c", "rebasing", "main"])
	write_file(repo.path_join("a.txt"), "rebasing\n")
	_commit(repo, "rebasing a")
	_git(repo, ["switch", "-q", "main"])
	_git(repo, ["merge", "--squash", "-q", "squashed"])
	_commit(repo, "Squashed (#1)")
	write_file(repo.path_join("a.txt"), "main\n")
	_commit(repo, "main a")
	_git(repo, ["worktree", "add", "-q", "../wt-squashed", "squashed"])
	_git(repo, ["worktree", "add", "-q", "--detach", "../wt-detached", "main"])
	_commit(repo.path_join("../wt-detached").simplify_path(), "on no branch", true)
	var rebasing: String = repo.path_join("../wt-rebasing").simplify_path()
	_git(repo, ["worktree", "add", "-q", "../wt-rebasing", "rebasing"])
	_git(rebasing, AUTHOR + PackedStringArray(["rebase", "main"]))


func _commit(dir: String, message: String, empty: bool = false) -> void:
	_git(dir, ["add", "-A"])
	var args: PackedStringArray = AUTHOR + PackedStringArray(["commit", "-q", "-m", message])
	if empty:
		args.append("--allow-empty")
	_git(dir, args)


## Opens `folder`'s worktree menu and runs Delete… there (by id: its Branch
## submenu has a Delete… of its own, listed first).
func _menu_for(page: RepoTab, session: RepoSession, folder: String) -> bool:
	if not await wait_until(func() -> bool: return not _worktree(session, folder).is_empty()):
		return false
	page.strip().worktree_menu_requested.emit(_worktree(session, folder), Vector2.ZERO)
	return page.press_menu_id(&"worktree.remove")


static func _worktree(session: RepoSession, folder: String) -> Dictionary:
	for wt: Dictionary in session.worktrees():
		if String(wt["path"]).ends_with(folder):
			return wt
	return {}


## Runs git in `dir` and returns its output, trimmed.
static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
