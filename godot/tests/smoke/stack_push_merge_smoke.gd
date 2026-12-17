extends SmokeTest
## Push stack's confirmation and the merge dialog's Move branches above
## (docs/STACKS.md), wiring only (what is pushed, planned and moved is tested
## in core `stack_push::` and `restack::`), on a repository built here in the
## fixtures folder with its own identity: main › feat-a (pushed, the main
## worktree) › feat-b › feat-c (wt-c).
## - When the box shows, from hand-built stacks (no repository): the bottom
##   branch onto the base, not onto another branch, not for a branch above.
## - Push stack with nothing to force pushes at once ("Pushed feat-b,
##   feat-c"); with feat-a rewritten the confirmation lists the force push
##   and the plain one, and its ▾ pushes without the force push ("feat-a not
##   force-pushed").
## - Rebasing feat-a onto main: Move branches above (2) with the rows of
##   feat-b and feat-c, "Restack 3 branches"; off, a plain rebase; on, OK
##   restacks (the undo strip).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	_box_rules()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("stack_push_merge_smoke: no --fixtures, skipped")
		return
	var root: String = fixtures.path_join("stack push merge")
	var repo: String = root.path_join("repo")
	var wt_c: String = root.path_join("wt-c")
	_build(root)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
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

	# Move branches above.
	var a_tip: String = _git(repo, ["rev-parse", "feat-a"])
	var moved: String = _git(repo, ["commit-tree", "-p", "main", "-m", "main moves on", "main^{tree}"])
	_git(repo, ["update-ref", "refs/heads/main", moved])
	var ops: RepoOps = page.ops()
	var dialog: MergeDialog = ops.merge_dialog()
	# How many restack checks arrived: a "Checking…" that never ends says
	# whether the check never came back or came back and was not taken.
	var arrived: Array[int] = [0]
	page.session.restack_check_ready.connect(func() -> void: arrived[0] += 1)
	var ok: Button = dialog.get_ok_button()
	ops.merge_into_current("refs/heads/main", "main")
	expect(await wait_until(func() -> bool: return dialog.visible and dialog.strategy_enabled("rebase")), "Rebase can be picked")
	expect(not dialog.stack_box().visible, "no box while merging")
	expect(dialog.set_strategy("rebase"), "Rebase")
	expect(dialog.stack_box().visible and dialog.stack_box().button_pressed, "the box shows, on")
	expect(await wait_until(func() -> bool: return dialog.stack_lines().size() == 2 and ok.text == "Restack 3 branches"),
			"the branches it moves too: %s / %s (%s)" % [dialog.stack_lines(), ok.text, _check_state(dialog, page.session, arrived[0])])
	expect_eq(dialog.stack_box().text, "Move branches above (2)", "the box counts them")
	lines = dialog.stack_lines()
	expect(lines[0].begins_with("feat-b: 1 commit") and lines[1].begins_with("feat-c: 2 commits")
			and lines[1].ends_with("wt-c"), "feat-b and feat-c: %s" % [lines])
	expect(not ok.disabled, "Restack can run")
	dialog.stack_box().button_pressed = false
	expect(dialog.stack_lines().is_empty() and not ok.text.begins_with("Restack"), "off: a plain rebase (%s)" % ok.text)
	dialog.stack_box().button_pressed = true
	dialog.hide()

	# On: OK restacks.
	ops.merge_into_current("refs/heads/main", "main")
	expect(await wait_until(func() -> bool: return dialog.visible and dialog.strategy_enabled("rebase")), "once more")
	dialog.set_strategy("rebase")
	expect(await wait_until(func() -> bool: return ok.text == "Restack 3 branches" and not ok.disabled),
			"ready (%s)" % _check_state(dialog, page.session, arrived[0]))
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


## When Move branches above shows, from hand-built stacks
## (`MergeDialog.stack_above_of`).
func _box_rules() -> void:
	var chain: Array = [
		{"name": "feat-a", "parent": "main", "parent_gone": false, "merged": "", "current": true},
		{"name": "feat-b", "parent": "feat-a", "parent_gone": false, "merged": "", "current": false},
		{"name": "feat-c", "parent": "feat-b", "parent_gone": false, "merged": "", "current": false},
	]
	var stack: Dictionary = {"base": "main", "onto": "main", "chain": chain,
			"members": PackedStringArray(["feat-a", "feat-b", "feat-c"])}
	expect_eq(MergeDialog.stack_above_of(stack, "refs/heads/main", {}), 2, "the bottom branch onto the base: the box")
	expect_eq(MergeDialog.stack_above_of(stack, "refs/remotes/origin/main", {}), 0,
			"onto another branch: no box")
	expect_eq(MergeDialog.stack_above_of(stack, "refs/heads/main",
			{"rows": [{"state": "rebase"}, {"state": "rebase"}, {"state": "up_to_date"}]}), 1,
			"once checked, what moves")
	(chain[0] as Dictionary)["current"] = false
	(chain[2] as Dictionary)["current"] = true
	expect_eq(MergeDialog.stack_above_of(stack, "refs/heads/main", {}), 0, "a branch above the bottom one: no box")
	expect_eq(MergeDialog.stack_above_of({}, "refs/heads/main", {}), 0, "no stack: no box")


## The merge dialog's restack check: its job, the checks that arrived and
## the last one the session holds.
static func _check_state(dialog: MergeDialog, session: RepoSession, arrived: int) -> String:
	var found: Dictionary = session.restack_check()
	return "check job %d, %d arrived, last: %s" % [dialog.stack_check_job(), arrived,
			"none" if found.is_empty() else "%s/%s" % [found.get("branch", ""), found.get("scope", "")]]


## `root`/repo on feat-a with a remote: main and feat-a pushed, feat-b on
## feat-a, feat-c on feat-b in wt-c.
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
	_git(repo, ["worktree", "add", "-q", root.path_join("wt-c"), "feat-c"])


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
