extends SmokeTest
## Move… and Locate… on worktree chips (UX.md Worktrees), on a repository
## built in `--fixtures`: Move… prefilled with the branch's folder ("Already
## here" under its own folder), moved and
## taken back with Edit → Undo; the shown worktree moved and reopened at its
## new folder; Move… greyed on a locked worktree; a folder moved by hand
## chosen (the missing panel), a wrong folder refused and the right one
## located; a missing worktree deleted with Delete…; Prune in the Repository
## menu only.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("worktree_move_smoke: no --fixtures, skipped")
		return
	var work: String = fixtures.path_join("move-wt")
	var repo: String = work.path_join("repo")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.worktrees().size() == 5),
			"the four linked worktrees are listed")
	await _move_and_undo(page, session)
	await _move_shown(page, session, work)
	_locked(page, session)
	await _locate(page, work)
	await _delete_missing(page)
	_prune_in_repository_menu(main)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _move_and_undo(page: RepoTab, session: RepoSession) -> void:
	var old: String = String(_worktree(session, "/topic").get("path", ""))
	expect(_open_menu(page, session, "/topic"), "topic's menu opens")
	expect(&"worktree.move" in page.menu_ids() and not &"worktree.locate" in page.menu_ids(),
			"Move… shows, Locate… does not: %s" % [page.menu_ids()])
	expect(page.press_menu_id(&"worktree.move"), "Move… runs")
	var form: FormDialog = page.ops().form()
	expect(await wait_until(func() -> bool: return form.visible), "the form opens")
	var named: String = session.worktree_path_for("topic-branch")
	expect(not Paths.same(named, old), "the branch's folder differs from the worktree's")
	expect(page.ops().folder_preview_text().ends_with(named.get_file()),
			"the folder is named after the branch: %s" % page.ops().folder_preview_text())
	expect_eq(form.error_text(), "", "Move is ready")
	# The worktree's own folder typed: Move waits, and the line under the field says why.
	var line: LineEdit = form.field("folder") as LineEdit
	line.text = old
	line.text_changed.emit(old)
	expect_eq(form.error_text(), "Already here", "Move waits on its own folder")
	expect_eq(page.ops().folder_preview_text(), "Already here", "and the line under the field says so")
	line.text = named
	line.text_changed.emit(named)
	expect_eq(form.error_text(), "", "another folder: Move is ready again")
	expect(page.ops().folder_preview_text() != "Already here", "and the line no longer says it")
	expect(form.submit(), "Move submits")
	expect(await wait_until(func() -> bool: return _listed(session, named) and not _listed(session, old)),
			"the worktree moved to %s" % named)
	expect(not DirAccess.dir_exists_absolute(old) and FileAccess.file_exists(named.path_join("a.txt")),
			"its folder moved on disk")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"edit.undo")), "Edit → Undo is offered")
	expect_eq(Actions.get_action(&"edit.undo").menu_label, "Undo move worktree", "and says what it takes back")
	Actions.run_action(&"edit.undo")
	expect(await wait_until(func() -> bool: return _listed(session, old) and not _listed(session, named)),
			"Undo moved it back")
	expect(await wait_until(func() -> bool: return not Actions.is_enabled(&"edit.undo")), "nothing left to undo")


func _move_shown(page: RepoTab, session: RepoSession, work: String) -> void:
	var old: String = String(_worktree(session, "/topic").get("path", ""))
	expect(page.show_worktree(old), "topic is shown")
	expect(await wait_until(func() -> bool: return page.session.is_ready() and Paths.same(page.repo_path(), old)),
			"its view loaded")
	var to: String = work.path_join("elsewhere/topic-moved")
	page.ops().move_requested.emit(old, to, false)
	expect(await wait_until(func() -> bool:
		return page.session != null and Paths.same(page.active_view().worktree_path(), to)),
			"the moved worktree shows again at its new folder: %s" % page.active_view().worktree_path())
	expect(await wait_until(func() -> bool: return page.session.is_ready()), "and loads there")
	expect(page.view_for(old) == null, "its old view closed")
	expect(_listed(session, to) or _listed(page.session, to), "git lists it at the new folder")


func _locked(page: RepoTab, session: RepoSession) -> void:
	expect(_open_menu(page, session, "/locked"), "the locked worktree's menu opens")
	var menu: ActionMenu = page.context_menu()
	var move: int = _item(menu, "Move…")
	expect(move >= 0 and menu.is_item_disabled(move), "Move… is greyed on a locked worktree")
	expect(move >= 0 and menu.get_item_tooltip(move).contains("unlock"),
			"and says to unlock it: %s" % (menu.get_item_tooltip(move) if move >= 0 else ""))
	page.close_menu()


func _locate(page: RepoTab, work: String) -> void:
	var main_path: String = page.main_worktree()
	expect(page.show_worktree(main_path), "the main worktree is shown")
	var wt: Dictionary = _worktree(page.session, "/gone")
	var old: String = String(wt.get("path", ""))
	var moved: String = work.path_join("moved by hand")
	# Windows refuses while a read's git still runs in it.
	expect(await wait_until(func() -> bool: return DirAccess.rename_absolute(old, moved) == OK),
			"the folder is moved by hand")
	page.session.refresh()
	expect(await wait_until(func() -> bool: return bool(_worktree(page.session, "/gone").get("prunable", false))),
			"git sees the folder missing")
	expect(page.show_worktree(old), "its chip is chosen")
	expect(not page.missing_worktree().is_empty(), "the missing panel shows")
	expect(page.missing_text().contains("no longer exists"), "it says the folder is gone: %s" % page.missing_text())
	var buttons: Array[Button] = page.missing_buttons()
	expect_eq([buttons[0].text, buttons[1].text], ["Locate…", "Delete…"], "with Locate… and Delete…")
	expect_eq(page.current_worktree_ref().get("path", ""), old, "the menu bar acts on the missing worktree")
	expect(_open_menu(page, page.session, "/gone"), "its menu opens")
	var menu: ActionMenu = page.context_menu()
	var locate: int = _item(menu, "Locate…")
	var move: int = _item(menu, "Move…")
	var remove: int = _item(menu, "Delete…")
	expect(locate >= 0 and not menu.is_item_disabled(locate), "Locate… is offered")
	expect(move < 0, "Locate… takes Move…'s place")
	expect(remove >= 0 and not menu.is_item_disabled(remove), "Delete… works on a missing worktree")
	page.close_menu()
	# A folder that is not that worktree is refused.
	var plain: String = work.path_join("plain")
	DirAccess.make_dir_recursive_absolute(plain)
	# [ended, its error's kind]
	var outcome: Array = [false, ""]
	page.session.job_finished.connect(func(id: int, _label: String, _ok: bool, error: Dictionary) -> void:
		if id == int(outcome[2] if outcome.size() > 2 else -1):
			outcome[0] = true
			outcome[1] = String(error.get("kind", "")))
	outcome.append(page.ops().locate_worktree_at(old, plain))
	expect(int(outcome[2]) >= 0, "a locate starts")
	expect(await wait_until(func() -> bool: return bool(outcome[0])), "and ends")
	expect_eq(outcome[1], "wrong_worktree", "a plain folder is refused")
	expect(not page.missing_worktree().is_empty(), "the panel stays")
	page.ops().locate_worktree_at(old, moved)
	# A stalled frame: the locate and the list's refresh land together, and the
	# list closes the missing panel before the locate's result comes.
	OS.delay_msec(1500)
	expect(await wait_until(func() -> bool:
		return page.missing_worktree().is_empty() and Paths.same(page.active_view().worktree_path(), moved)),
			"once located, the worktree shows at its new folder")
	expect(await wait_until(func() -> bool:
		return page.session.is_ready() and not bool(_worktree(page.session, "moved by hand").get("prunable", true))),
			"and git lists it there")


func _delete_missing(page: RepoTab) -> void:
	expect(page.show_worktree(page.main_worktree()), "the main worktree is shown")
	var old: String = String(_worktree(page.session, "/doomed").get("path", ""))
	_remove_tree(old)
	page.session.refresh()
	expect(await wait_until(func() -> bool: return bool(_worktree(page.session, "/doomed").get("prunable", false))),
			"a deleted folder is missing")
	expect(page.show_worktree(old), "its chip is chosen")
	page.missing_buttons()[1].pressed.emit()
	var form: FormDialog = page.ops().form()
	expect(await wait_until(func() -> bool: return form.visible), "Delete…'s form opens")
	expect_eq(form.item_facts("folder"), PackedStringArray(["Folder already gone"]), "it says the folder is gone")
	expect(form.submit(), "Delete submits")
	expect(await wait_until(func() -> bool: return _worktree(page.session, "/doomed").is_empty()),
			"git forgets the worktree")
	expect(await wait_until(func() -> bool: return page.missing_worktree().is_empty()), "the panel goes away")


func _prune_in_repository_menu(main: Main) -> void:
	expect(main.menu_bar() != null, "the menu bar is there")
	var menus: Dictionary = {}
	for entry: Array in AppMenuBar.MENUS:
		menus[String(entry[0])] = entry[1]
	expect(&"worktree.prune" in (menus.get("Repository", []) as Array), "Prune is in the Repository menu")
	expect(not &"worktree.prune" in (menus.get("Worktree", []) as Array), "and not in the Worktree menu")
	expect(&"worktree.move" in (menus.get("Worktree", []) as Array), "the Worktree menu has Move…")


## Opens the menu of the worktree whose path ends with `suffix`.
func _open_menu(page: RepoTab, session: RepoSession, suffix: String) -> bool:
	var wt: Dictionary = _worktree(session, suffix)
	if wt.is_empty():
		return false
	page.strip().worktree_menu_requested.emit(wt, Vector2.ZERO)
	return true


## The index of `menu`'s item labelled `text`, -1 when it has none.
static func _item(menu: ActionMenu, text: String) -> int:
	for i: int in menu.item_count:
		if menu.get_item_text(i) == text:
			return i
	return -1


static func _worktree(session: RepoSession, suffix: String) -> Dictionary:
	for wt: Dictionary in session.worktrees():
		if String(wt["path"]).replace("\\", "/").ends_with(suffix):
			return wt
	return {}


static func _listed(session: RepoSession, path: String) -> bool:
	for wt: Dictionary in session.worktrees():
		if Paths.same(String(wt["path"]), path) and not bool(wt["prunable"]):
			return true
	return false


func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), "a\n")
	_git(repo, ["add", "-A"])
	_git(repo, AUTHOR + PackedStringArray(["commit", "-q", "-m", "first"]))
	for entry: Array in [["topic-branch", "topic"], ["locked-branch", "locked"], ["gone-branch", "gone"],
			["doomed-branch", "doomed"]]:
		_git(repo, ["worktree", "add", "-q", "-b", entry[0], "../" + String(entry[1])])
	_git(repo, ["worktree", "lock", "../locked"])


static func _remove_tree(path: String) -> void:
	var dir: DirAccess = DirAccess.open(path)
	if dir == null:
		return
	dir.include_hidden = true
	for file: String in dir.get_files():
		dir.remove(file)
	for sub: String in dir.get_directories():
		_remove_tree(path.path_join(sub))
	DirAccess.remove_absolute(path)


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
