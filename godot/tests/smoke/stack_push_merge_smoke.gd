extends SmokeTest
## Push stack's confirmation and the merge dialog's Move branches above
## (docs/STACKS.md), on a repository built here in the fixtures folder with
## its own identity: main › feat-a (pushed, the main worktree) › feat-b ›
## feat-c (wt-c), and `other` (wt-other).
## - Push stack with nothing to force pushes at once ("Pushed feat-b,
##   feat-c"); with feat-a rewritten the confirmation lists the force push
##   and the plain one, its ▾ pushes without the force push ("feat-a not
##   force-pushed"), then OK force-pushes; a branch whose remote branch is
##   gone is published, never force-pushed, without asking.
## - Rebasing feat-a onto main: Move branches above (2) with the rows of
##   feat-b and feat-c, "Restack 3 branches"; off, a plain rebase; local
##   changes in wt-c named and greying it; no box for feat-c (not on the
##   base) or onto another branch; on, OK restacks (the undo strip).
## - The time to the merge dialog's rows with the box and to a plain rebase's
##   check without it (printed).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("stack_push_merge_smoke: no --fixtures, skipped")
		return
	var root: String = fixtures.path_join("stack push merge")
	var repo: String = root.path_join("repo")
	var wt_c: String = root.path_join("wt-c")
	var wt_other: String = root.path_join("wt-other")
	_build(root)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var flows: StackFlows = page.ops().stack_flows()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"stack.push")), "Push stack is enabled")

	# Nothing to force: pushes at once.
	Actions.run_action(&"stack.push")
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts().has("Pushed feat-b, feat-c")),
			"one toast names what was pushed: %s" % [main.toasts().toast_texts()])
	expect(not flows.push_form.visible, "without asking")

	# feat-a rewritten, feat-c moves on: the confirmation.
	_git(repo, ["commit", "-q", "--amend", "-m", "a rewritten"])
	_commit(wt_c, "c2.txt", "c2\n", "c2")
	var remote_a: String = _git(repo, ["rev-parse", "refs/remotes/origin/feat-a"])
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"stack.push")), "something to push")
	main.toasts().close_all()
	Actions.run_action(&"stack.push")
	expect(await wait_until(func() -> bool: return flows.push_form.visible), "the confirmation opens")
	var lines: PackedStringArray = flows.push_lines()
	expect(lines.size() == 3 and lines[0].begins_with("feat-a: Force push · 1 (Replaces origin/feat-a as last fetched")
			and lines[1] == "feat-c: Push · 1 (Adds to origin/feat-c)"
			and lines[2].begins_with("Force pushes replace the remote branches as last fetched"), "its lines: %s" % [lines])
	expect_eq(flows.push_form.get_ok_button().text, "Push 2 branches", "OK counts them")
	expect(flows.push_form.press_menu("Push without force pushes"), "the ▾ pushes without the force push")
	expect(await wait_until(func() -> bool:
		return main.toasts().toast_texts().has("Pushed feat-c  ·  feat-a not force-pushed")),
			"the toast says what was left out: %s" % [main.toasts().toast_texts()])
	expect_eq(_git(repo, ["ls-remote", "origin", "refs/heads/feat-a"]).get_slice("\t", 0), remote_a, "feat-a stays")
	expect_eq(_git(repo, ["ls-remote", "origin", "refs/heads/feat-c"]).get_slice("\t", 0),
			_git(repo, ["rev-parse", "feat-c"]), "feat-c is pushed")
	main.toasts().close_all()
	# The checked-out feat-a's ahead count comes with the status the push
	# refreshes: until it lands, Push stack reads "Nothing to push".
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"stack.push")), "feat-a still to push")
	Actions.run_action(&"stack.push")
	expect(await wait_until(func() -> bool: return flows.push_form.visible), "again: the confirmation")
	expect_eq(flows.push_form.get_ok_button().text, "Push 1 branch", "the force push alone")
	expect(flows.push_form.menu_labels().has("Push without force pushes"), "the ▾ is there")
	expect(flows.push_form.submit(), "OK force-pushes")
	expect(await wait_until(func() -> bool:
		return _git(repo, ["ls-remote", "origin", "refs/heads/feat-a"]).get_slice("\t", 0) == _git(repo, ["rev-parse", "feat-a"])),
			"feat-a is force-pushed")

	# A remote branch gone: published, never force-pushed.
	_git(repo, ["checkout", "-q", "feat-b"])
	_git(repo, ["commit", "-q", "--amend", "-m", "b rewritten"])
	_git(repo, ["checkout", "-q", "feat-a"])
	_git(repo, ["push", "-q", "origin", "--delete", "feat-b"])
	session.refresh()
	session.load_stack_push_plan("feat-a")
	expect(await wait_until(func() -> bool:
		var items: Array = session.stack_push_plan().get("items", [])
		return items.size() == 1 and String(items[0]["branch"]) == "feat-b"), "feat-b is planned")
	expect_eq(String((session.stack_push_plan()["items"] as Array)[0]["action"]), "publish", "as a publish")
	main.toasts().close_all()
	Actions.run_action(&"stack.push")
	expect(await wait_until(func() -> bool: return main.toasts().toast_texts().has("Pushed feat-b")), "published")
	expect(not flows.push_form.visible, "without asking")

	# Move branches above.
	var a_tip: String = _git(repo, ["rev-parse", "feat-a"])
	var moved: String = _git(repo, ["commit-tree", "-p", "main", "-m", "main moves on", "main^{tree}"])
	_git(repo, ["update-ref", "refs/heads/main", moved])
	var ops: RepoOps = page.ops()
	var dialog: MergeDialog = ops.merge_dialog()
	var ok: Button = dialog.get_ok_button()
	ops.merge_into_current("refs/heads/main", "main")
	expect(await wait_until(func() -> bool: return dialog.visible and dialog.strategy_enabled("rebase")), "Rebase can be picked")
	expect(not dialog.stack_box().visible, "no box while merging")
	var started: int = Time.get_ticks_msec()
	expect(dialog.set_strategy("rebase"), "Rebase")
	expect(dialog.stack_box().visible and dialog.stack_box().button_pressed, "the box shows, on")
	expect(await wait_until(func() -> bool: return dialog.stack_lines().size() == 2 and ok.text == "Restack 3 branches"),
			"the branches it moves too: %s / %s" % [dialog.stack_lines(), ok.text])
	print("stack_push_merge_smoke: rebase with the box: rows in %d ms" % (Time.get_ticks_msec() - started))
	expect_eq(dialog.stack_box().text, "Move branches above (2)", "the box counts them")
	lines = dialog.stack_lines()
	expect(lines[0].begins_with("feat-b: 1 commit") and lines[1].begins_with("feat-c: 2 commits")
			and lines[1].ends_with("wt-c"), "feat-b and feat-c: %s" % [lines])
	expect(not ok.disabled, "Restack can run")
	dialog.stack_box().button_pressed = false
	expect(dialog.stack_lines().is_empty() and not ok.text.begins_with("Restack"), "off: a plain rebase (%s)" % ok.text)
	dialog.stack_box().button_pressed = true
	dialog.hide()

	# Local changes in a stack worktree.
	write_file(wt_c.path_join("c.txt"), "edited\n")
	session.refresh()
	ops.merge_into_current("refs/heads/main", "main")
	expect(await wait_until(func() -> bool: return dialog.visible and dialog.strategy_enabled("rebase")), "again")
	dialog.set_strategy("rebase")
	expect(await wait_until(func() -> bool: return dialog.stack_lines().has("wt-c has local changes")),
			"wt-c's changes are named: %s" % [dialog.stack_lines()])
	expect(ok.disabled and ok.tooltip_text == "wt-c has local changes", "and grey Restack")
	dialog.hide()
	_git(wt_c, ["checkout", "--", "c.txt"])
	session.refresh()

	# Onto another branch: no box.
	ops.merge_into_current("refs/heads/other", "other")
	expect(await wait_until(func() -> bool: return dialog.visible and dialog.strategy_enabled("rebase")), "onto other")
	dialog.set_strategy("rebase")
	await get_tree().process_frame
	expect(not dialog.stack_box().visible, "no box onto another branch")
	dialog.hide()

	# feat-c is not on the base: no box.
	page.show_worktree(wt_c)
	expect(await wait_until(func() -> bool: return page.active_view().session.is_ready()), "wt-c shows")
	var ops_c: RepoOps = page.ops()
	var dialog_c: MergeDialog = ops_c.merge_dialog()
	ops_c.merge_into_current("refs/heads/main", "main")
	expect(await wait_until(func() -> bool: return dialog_c.visible and dialog_c.strategy_enabled("rebase")), "from feat-c")
	dialog_c.set_strategy("rebase")
	await get_tree().process_frame
	expect(not dialog_c.stack_box().visible, "no box for a branch above the bottom one")
	dialog_c.hide()

	# A plain branch's rebase, for the time without the box.
	page.show_worktree(wt_other)
	expect(await wait_until(func() -> bool: return page.active_view().session.is_ready()), "wt-other shows")
	var dialog_o: MergeDialog = page.ops().merge_dialog()
	page.ops().merge_into_current("refs/heads/main", "main")
	expect(await wait_until(func() -> bool: return dialog_o.visible and dialog_o.strategy_enabled("rebase")), "from other")
	started = Time.get_ticks_msec()
	dialog_o.set_strategy("rebase")
	expect(await wait_until(func() -> bool: return dialog_o.summary_texts().has("No conflicts")), "a plain rebase's check")
	print("stack_push_merge_smoke: rebase without the box: check in %d ms" % (Time.get_ticks_msec() - started))
	expect(not dialog_o.stack_box().visible, "no box")
	dialog_o.hide()

	# On: OK restacks.
	page.show_worktree(repo)
	expect(await wait_until(func() -> bool: return page.active_view().session.is_ready()), "the main worktree shows")
	ops.merge_into_current("refs/heads/main", "main")
	expect(await wait_until(func() -> bool: return dialog.visible and dialog.strategy_enabled("rebase")), "once more")
	dialog.set_strategy("rebase")
	expect(await wait_until(func() -> bool: return ok.text == "Restack 3 branches" and not ok.disabled), "ready")
	ok.pressed.emit()
	var bar: StackBar = page.active_view().stack_bar()
	expect(await wait_until(func() -> bool: return bar.undo_text() == "Restacked 3 branches onto main"),
			"Restack runs and the undo strip shows: %s" % bar.undo_text())
	expect(_git(repo, ["rev-parse", "feat-a"]) != a_tip and _is_ancestor(repo, "main", "feat-a")
			and _is_ancestor(repo, "feat-b", "feat-c"), "the stack is on main")

	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## `root`/repo on feat-a with a remote: main and feat-a pushed, feat-b on
## feat-a, feat-c on feat-b in wt-c, `other` from main in wt-other.
func _build(root: String) -> void:
	var repo: String = root.path_join("repo")
	var remote: String = root.path_join("remote.git")
	DirAccess.make_dir_recursive_absolute(repo)
	DirAccess.make_dir_recursive_absolute(remote)
	_git(remote, ["init", "-q", "--bare", "-b", "main"])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	_commit(repo, "README.md", "readme\n", "base")
	_git(repo, ["remote", "add", "origin", remote])
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["checkout", "-q", "-b", "feat-a"])
	_commit(repo, "a.txt", "a\n", "a")
	_git(repo, ["push", "-q", "-u", "origin", "feat-a"])
	_git(repo, ["checkout", "-q", "-b", "feat-b"])
	_commit(repo, "b.txt", "b\n", "b")
	_git(repo, ["checkout", "-q", "-b", "feat-c"])
	_commit(repo, "c.txt", "c\n", "c")
	for link: Array in [["feat-b", "feat-a"], ["feat-c", "feat-b"]]:
		_git(repo, ["config", "branch.%s.gitbelloParent" % link[0], link[1]])
		_git(repo, ["config", "branch.%s.gitbelloParentTip" % link[0], _git(repo, ["rev-parse", link[1]])])
	_git(repo, ["checkout", "-q", "feat-a"])
	_git(repo, ["branch", "other", "main"])
	_git(repo, ["worktree", "add", "-q", root.path_join("wt-c"), "feat-c"])
	_git(repo, ["worktree", "add", "-q", root.path_join("wt-other"), "other"])
	_commit(root.path_join("wt-other"), "o.txt", "o
", "o")


func _commit(repo: String, file: String, text: String, message: String) -> void:
	write_file(repo.path_join(file), text)
	_git(repo, ["add", file])
	_git(repo, ["commit", "-q", "-m", message])


static func _is_ancestor(repo: String, ancestor: String, of: String) -> bool:
	var output: Array = []
	return OS.execute("git", PackedStringArray(["-C", repo, "merge-base", "--is-ancestor", ancestor, of]), output) == 0


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
