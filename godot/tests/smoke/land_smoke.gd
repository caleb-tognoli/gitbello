extends SmokeTest
## Land… on a worktree's chip (docs/UX.md, Land): the merge dialog opens on
## the worktree's branch and the default branch without Rebase, its target
## chip picks another branch, Then delete's chips follow each other, and Land
## and delete closes the shown worktree, shows the one it landed in and says
## so in a toast that Edit → Undo takes back. A squash of a worktree with a
## change not committed deletes nothing and shows the target's Changes with a
## message. What git ends up with is core's (`land::`). Skipped without
## `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const AUTHOR: PackedStringArray = ["-c", "user.name=Smoke", "-c", "user.email=smoke@example.com"]


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("land_smoke: no --fixtures, skipped")
		return
	var repo: String = fixtures.path_join("land")
	_build_repo(repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	expect(await wait_until(func() -> bool:
		return page.session.is_ready() and page.session.worktrees().size() == 3), "the linked worktrees are listed")
	await _land(page, repo, main.toasts())
	await _squash(page, repo)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


func _land(page: RepoTab, repo: String, toasts: Toasts) -> void:
	var path: String = repo.path_join("../wt-topic").simplify_path()
	expect(page.show_worktree(path), "wt-topic shows")
	expect(await wait_until(func() -> bool: return page.active_view().session.is_ready()), "and loads")
	expect(await _menu_for(page, "wt-topic"), "its chip's menu has Land…")
	var dialog: MergeDialog = page.ops().merge_dialog()
	var ok: Button = dialog.get_ok_button()
	expect(await wait_until(func() -> bool: return dialog.visible and ok.text == "Land and delete"),
			"the dialog opens and checks: %s / %s" % [ok.text, dialog.summary_texts()])
	expect_eq(dialog.title, "Land topic", "its title")
	expect_eq(dialog.land_target(), "main", "it lands on the default branch")
	expect(not dialog.strategy_button("rebase").visible, "there is no Rebase")
	expect_eq(dialog.part_texts(), PackedStringArray(["[x] wt-topic", "[x] topic"]), "the folder and the branch go")
	dialog.set_part("folder", false)
	expect_eq(dialog.part_texts(), PackedStringArray(["[ ] wt-topic", "[ ] topic"]), "a kept folder keeps the branch")
	expect_eq(ok.text, "Land", "the button follows")
	dialog.part_chip("branch").pressed.emit()
	expect_eq(dialog.part_texts(), PackedStringArray(["[x] wt-topic", "[x] topic"]), "the branch takes the folder along")
	# Another target, from the chip's list, and back.
	dialog.target_button().pressed.emit()
	var popover: BranchPopover = dialog.branch_popover()
	expect_eq(popover.header_text(), "Land topic on", "the target chip lists branches")
	expect(not "topic" in popover.row_names(), "without the one that lands: %s" % popover.row_names())
	popover.set_filter("draft")
	press("Enter", popover)
	expect(await wait_until(func() -> bool: return dialog.land_target() == "draft" and not ok.disabled),
			"it checks the picked branch")
	dialog.set_land_target("main")
	expect(await wait_until(func() -> bool: return not ok.disabled), "and main again")
	ok.pressed.emit()
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Landed and deleted")),
			"the toast says it landed: %s" % [toasts.toast_texts()])
	expect(toasts.toast_names().has("topic → main, wt-topic"), "what and where: %s" % [toasts.toast_names()])
	expect(Paths.same(page.active_view().worktree_path(), repo), "the target's worktree shows")
	var session: RepoSession = page.active_view().session
	expect(await wait_until(func() -> bool: return session.worktrees().size() == 2 and not _has_branch(session, "topic")),
			"the worktree and its branch are gone")
	expect(await wait_until(func() -> bool: return Actions.get_action(&"edit.undo").dynamic_label.call() == "Undo land"),
			"Edit → Undo takes the land back")
	expect(Actions.run_action(&"edit.undo"), "Undo runs")
	expect(await wait_until(func() -> bool: return _has_branch(session, "topic")), "the branch is back")


func _squash(page: RepoTab, repo: String) -> void:
	expect(await wait_until(func() -> bool: return int(_worktree(page.session, "wt-draft").get("changed", 0)) == 1),
			"wt-draft has a change")
	expect(await _menu_for(page, "wt-draft"), "Land… runs on it")
	var dialog: MergeDialog = page.ops().merge_dialog()
	var ok: Button = dialog.get_ok_button()
	expect(await wait_until(func() -> bool: return dialog.visible and not ok.disabled and ok.text == "Land"),
			"nothing goes unless asked for: %s" % ok.text)
	expect(dialog.summary_texts().has("1 not committed"), "the change is named: %s" % dialog.summary_texts())
	expect_eq(dialog.part_texts(), PackedStringArray(["[ ] wt-draft · 1 changed", "[ ] draft"]), "both parts are off")
	expect(dialog.set_strategy("squash"), "Squash can be picked")
	expect(dialog.part_texts().is_empty() and dialog.land_parts().is_empty(), "a squash deletes nothing yet")
	expect_eq(ok.text, "Squash 1 commit", "the button says so")
	ok.pressed.emit()
	var box: CommitBox = page.active_view().changes().commit_box()
	expect(await wait_until(func() -> bool: return box.summary() == "draft work"),
			"the commit box has the squash's message: %s" % box.summary())
	expect(Paths.same(page.active_view().worktree_path(), repo) and page.active_view().view == WorktreeView.View.CHANGES,
			"in the target's Changes")
	expect(await wait_until(func() -> bool: return page.active_view().session.change_count() == 1), "where it is staged")


## `repo` on `main`; `topic` in worktree `wt-topic` and `draft` in `wt-draft`,
## a commit each, `wt-draft` with a new file.
func _build_repo(repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	write_file(repo.path_join("a.txt"), "a\n")
	_commit(repo, "first")
	for branch: String in ["topic", "draft"]:
		var path: String = repo.path_join("../wt-" + branch).simplify_path()
		_git(repo, ["worktree", "add", "-q", "-b", branch, "../wt-" + branch])
		write_file(path.path_join(branch + ".txt"), "1\n")
		_commit(path, branch + " work")
	write_file(repo.path_join("a.txt"), "main\n")
	_commit(repo, "main a")
	write_file(repo.path_join("../wt-draft/new.txt").simplify_path(), "new\n")


func _commit(dir: String, message: String) -> void:
	_git(dir, ["add", "-A"])
	_git(dir, AUTHOR + PackedStringArray(["commit", "-q", "-m", message]))


## Opens `folder`'s worktree menu and runs Land… there.
func _menu_for(page: RepoTab, folder: String) -> bool:
	if not await wait_until(func() -> bool: return not _worktree(page.active_view().session, folder).is_empty()):
		return false
	page.strip().worktree_menu_requested.emit(_worktree(page.active_view().session, folder), Vector2.ZERO)
	return page.press_menu_id(&"worktree.land")


static func _worktree(session: RepoSession, folder: String) -> Dictionary:
	for wt: Dictionary in session.worktrees():
		if String(wt["path"]).ends_with(folder):
			return wt
	return {}


static func _has_branch(session: RepoSession, branch: String) -> bool:
	return session.branch_refs().any(func(ref: Dictionary) -> bool: return String(ref["short_name"]) == branch)


static func _git(dir: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", dir]) + args)
