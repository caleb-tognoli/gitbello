extends SmokeTest
## The stack bar and the Stack actions (docs/STACKS.md), on
## repositories built here in the fixtures folder, each with its own
## identity in its local config: `main › feat-a › feat-b › +1 › feat-c` with
## the commits each adds and the fork's card, only in History and Changes;
## Stack ▸ in a member's menu, Stack on… alone in another branch's, none in
## the base's; ⋯; Push stack publishing the stack without asking, then
## asking before a force push (Cancel pushes nothing); the amber mark when feat-a moves on; Restack
## greyed by local changes in a worktree of the stack but not in another;
## Stack on… and Remove from stack; the merged strip with × remembered; and
## "Restack paused at feat-b" with Show in the other worktree while a
## Restack waits on a conflict. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("stack_bar_smoke: no --fixtures, skipped")
		return
	var root: String = fixtures.path_join("stack bar")
	var repo: String = root.path_join("repo")
	var wt_a: String = root.path_join("wt-a")
	var wt_other: String = root.path_join("wt-other")
	_build_stack(root)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var view: WorktreeView = page.active_view()
	var bar: StackBar = view.stack_bar()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return bar.bar_shown()), "the stack bar shows")
	expect_eq(bar.chip_names(), PackedStringArray(["main", "feat-a", "feat-b", "+1", "feat-c"]),
			"the base, the chain and the fork's chip")
	var chips: Array[StackChip] = bar.chips()
	expect_eq([chips[1].texts()["ahead"], chips[2].texts()["ahead"], chips[4].texts()["ahead"]], [1, 2, 1],
			"each chip counts the commits it adds")
	expect(bool(chips[4].texts()["current"]) and not bool(chips[2].texts()["current"]), "the current branch is outlined")
	expect_eq(chips[2].tooltip_lines(), PackedStringArray(["feat-b", "2 commits on feat-a"]), "a chip's card")
	expect_eq(chips[3].tooltip_lines(), PackedStringArray(["Also on this branch", "feat-x"]), "the fork's card")
	expect_eq(chips[0].tooltip_lines(), PackedStringArray(["main", "Base of the stack"]), "the base's card")
	expect(bar.strip_text().is_empty() and bar.note_text().is_empty(), "no strip and no note")
	expect(not Actions.is_enabled(&"stack.restack"), "Restack is greyed on an up-to-date stack")
	expect_eq(Actions.disabled_reason(&"stack.restack"), "Stack is up to date", "and says why")
	view.open_search("readme")
	expect(view.view == WorktreeView.View.SEARCH and not bar.visible, "Search has no stack bar")
	page.show_view(WorktreeView.View.CHANGES)
	expect(bar.bar_shown(), "Changes has it")

	# Menus.
	view.show_ref_menu(view.branch_ref("feat-b"), Vector2(40, 40))
	expect(view.menu_labels().has("Stack"), "a member's menu has Stack ▸")
	view.context_menu().hide()
	view.show_ref_menu(view.branch_ref("other"), Vector2(40, 40))
	expect(view.menu_labels().has("Stack on…") and not view.menu_labels().has("Stack"),
			"another branch's menu has Stack on… alone")
	view.context_menu().hide()
	view.show_ref_menu(view.branch_ref("main"), Vector2(40, 40))
	expect(not view.menu_labels().has("Stack") and not view.menu_labels().has("Stack on…"), "the base's menu has none")
	view.context_menu().hide()
	chips[2].menu_requested.emit(Vector2(40, 40))
	expect(view.menu_labels().has("Stack") and view.menu_labels().has("Check out"), "a chip opens its branch's menu")
	view.context_menu().hide()
	chips[3].menu_requested.emit(Vector2(40, 40))
	expect(view.menu_labels().has("feat-x"), "the fork's chip lists its branch")
	view.context_menu().hide()
	bar.more_button().pressed.emit()
	var ids: Array[StringName] = view.menu_ids()
	expect(ids.has(&"stack.restack") and ids.has(&"stack.push") and ids.has(&"stack.set_parent")
			and ids.has(&"stack.remove"), "⋯ lists the Stack actions")
	view.context_menu().hide()
	await get_tree().process_frame

	# Push stack publishes feat-b, feat-c and feat-x.
	expect(Actions.is_enabled(&"stack.push"), "Push stack is enabled with unpublished branches")
	Actions.run_action(&"stack.push")
	var published: Callable = func() -> bool:
		var heads: String = _git(repo, ["ls-remote", "--heads", "origin"])
		return heads.contains("refs/heads/feat-b") and heads.contains("refs/heads/feat-c") \
				and heads.contains("refs/heads/feat-x")
	expect(await wait_until(published), "Push stack publishes the stack")
	expect(await wait_until(func() -> bool: return not Actions.is_enabled(&"stack.push")), "then has nothing to push")
	expect_eq(Actions.disabled_reason(&"stack.push"), "Nothing to push", "and says so")

	# feat-a moves on: feat-b is out of date.
	write_file(wt_a.path_join("a2.txt"), "a2\n")
	_git(wt_a, ["add", "a2.txt"])
	_git(wt_a, ["commit", "-q", "-m", "a2"])
	expect(await wait_until(func() -> bool:
		var now: Array[StackChip] = bar.chips()
		return now.size() == 5 and bool(now[2].texts()["out_of_date"])), "feat-b gets the amber mark")
	expect_eq(bar.chips()[2].tooltip_lines(), PackedStringArray(["feat-b", "2 commits on feat-a",
		"Out of date with feat-a · Restack"]), "its card says so")
	expect(not bool(bar.chips()[1].texts()["out_of_date"]), "feat-a has no mark")
	expect(Actions.is_enabled(&"stack.restack"), "Restack is enabled")
	# Local changes in an unrelated worktree don't grey Restack; in one of the
	# stack's they do.
	# Worktrees not open here are read again on a refresh (or a fetch).
	write_file(wt_other.path_join("README.md"), "edited\n")
	session.refresh()
	expect(await wait_until(func() -> bool: return _tracked(session, "other") > 0), "the other worktree has changes")
	expect(Actions.is_enabled(&"stack.restack"), "Restack stays enabled")
	write_file(wt_a.path_join("a.txt"), "edited\n")
	session.refresh()
	expect(await wait_until(func() -> bool: return not Actions.is_enabled(&"stack.restack")),
			"changes in feat-a's worktree grey Restack")
	expect(Actions.disabled_reason(&"stack.restack").ends_with("has local changes"), "and it says where")
	_git(wt_a, ["checkout", "--", "a.txt"])
	session.refresh()
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"stack.restack")), "Restack is back")

	# feat-a rewritten: Push stack asks before the force push.
	_git(wt_a, ["reset", "-q", "--hard", "main"])
	write_file(wt_a.path_join("a3.txt"), "a3\n")
	_git(wt_a, ["add", "a3.txt"])
	_git(wt_a, ["commit", "-q", "-m", "a3"])
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"stack.push")), "feat-a has something to push")
	var before: String = _git(repo, ["rev-parse", "refs/remotes/origin/feat-a"])
	Actions.run_action(&"stack.push")
	var flows: StackFlows = page.ops().stack_flows()
	expect(await wait_until(func() -> bool: return flows.push_form.visible), "the push confirmation opens")
	var lines: PackedStringArray = flows.push_lines()
	expect(lines.size() == 2 and lines[0].begins_with("feat-a: Force push · 1 (Replaces origin/feat-a as last fetched"),
			"it marks feat-a's force push against the remote branch as last fetched")
	expect(flows.push_form.menu_labels().has("Push without force pushes"), "the ▾ pushes without it")
	flows.push_form.hide()
	await get_tree().process_frame
	expect_eq(_git(repo, ["ls-remote", "origin", "refs/heads/feat-a"]).get_slice("\t", 0), before,
			"Cancel pushes nothing")

	# Stack on… and Remove from stack.
	view.open_stack_picker("feat-a")
	var popover: BranchPopover = view.branch_popover()
	expect_eq(popover.header_text(), "Stack feat-a on", "the branch list asks where to stack")
	var rows: PackedStringArray = popover.row_names()
	expect(rows.has("main") and rows.has("other") and not rows.has("feat-a") and not rows.has("feat-b")
			and not rows.has("feat-c") and not rows.has("feat-x"), "it leaves out the branch and those above it")
	popover.hide()
	await get_tree().process_frame
	view.open_stack_picker("other")
	popover.set_filter("feat-c")
	press("Enter", popover)
	expect(await wait_until(func() -> bool: return _git(repo, ["config", "branch.other.gitbelloParent"]) == "feat-c"),
			"Stack on… links other to feat-c")
	expect(await wait_until(func() -> bool: return not session.stack_info("other").is_empty()), "other joins the stack")
	expect(await wait_until(func() -> bool: return bar.chip_names().has("+1") and bar.chips().size() == 6),
			"feat-c gets a fork chip")
	view.show_ref_menu(view.branch_ref("other"), Vector2(40, 40))
	expect(view.menu_labels().has("Stack"), "other's menu has Stack ▸ now")
	view.context_menu().hide()
	page.ops().remove_from_stack("other")
	expect(await wait_until(func() -> bool: return session.stack_info("other").is_empty()), "Remove from stack")

	# feat-a merged: the strip, × remembered.
	var wt_main: String = root.path_join("wt-main")
	_git(repo, ["worktree", "add", "-q", wt_main, "main"])
	_git(wt_main, ["merge", "-q", "--no-ff", "-m", "Merge feat-a", "feat-a"])
	expect(await wait_until(func() -> bool: return bar.strip_text() == "feat-a was merged"), "the merged strip")
	expect(bool(bar.chips()[1].texts()["merged"]), "feat-a's chip has the merged badge")
	bar.close_button().pressed.emit()
	expect(bar.strip_text().is_empty(), "× hides it")
	bar.refresh()
	expect(bar.strip_text().is_empty(), "and it stays hidden for that merge")

	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame

	await _paused(main, fixtures.path_join("stack paused"))
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## A Restack stopped on a conflict in feat-b's worktree: the note in the
## other worktree, and Show going there.
func _paused(main: Main, root: String) -> void:
	var repo: String = root.path_join("repo")
	var wt_b: String = root.path_join("wt-b")
	DirAccess.make_dir_recursive_absolute(repo)
	_init_repo(repo)
	_commit(repo, "f.txt", "one\n", "base")
	_git(repo, ["checkout", "-q", "-b", "feat-a"])
	_commit(repo, "a.txt", "a\n", "a")
	var a_tip: String = _git(repo, ["rev-parse", "HEAD"])
	_git(repo, ["branch", "feat-b"])
	_git(repo, ["config", "branch.feat-b.gitbelloParent", "feat-a"])
	_git(repo, ["config", "branch.feat-b.gitbelloParentTip", a_tip])
	_git(repo, ["worktree", "add", "-q", wt_b, "feat-b"])
	_commit(wt_b, "f.txt", "two\n", "b")
	_commit(repo, "f.txt", "three\n", "a moves on")
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	var bar: StackBar = page.active_view().stack_bar()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool:
		var info: Dictionary = session.stack_info("feat-b")
		return not info.is_empty() and not bool(info["up_to_date"])), "feat-b is out of date")
	session.load_restack_check("feat-b", "stack")
	expect(await wait_until(func() -> bool: return not session.restack_check().is_empty()), "the Restack check")
	expect(session.restack() >= 0, "Restack starts")
	expect(await wait_until(func() -> bool: return bar.note_text() == "Restack paused at feat-b"),
			"the note shows in the other worktree")
	bar.show_button().pressed.emit()
	expect(await wait_until(func() -> bool: return Paths.same(page.active_view().session.toplevel(), wt_b)),
			"Show opens feat-b's worktree")
	expect(page.active_view().stack_bar().note_text().is_empty(), "where it waits there is no note")
	_git(wt_b, ["rebase", "--abort"])


## `root`/repo on feat-c with a remote: main (pushed), feat-a (pushed) in
## worktree wt-a, feat-b on feat-a, feat-c on feat-b, feat-x also on feat-b,
## and branch `other` from main in worktree wt-other.
func _build_stack(root: String) -> void:
	var repo: String = root.path_join("repo")
	var remote: String = root.path_join("remote.git")
	DirAccess.make_dir_recursive_absolute(repo)
	DirAccess.make_dir_recursive_absolute(remote)
	_git(remote, ["init", "-q", "--bare", "-b", "main"])
	_init_repo(repo)
	_commit(repo, "README.md", "readme\n", "base")
	_git(repo, ["remote", "add", "origin", remote])
	_git(repo, ["push", "-q", "-u", "origin", "main"])
	_git(repo, ["checkout", "-q", "-b", "feat-a"])
	_commit(repo, "a.txt", "a\n", "a")
	_git(repo, ["push", "-q", "-u", "origin", "feat-a"])
	_git(repo, ["checkout", "-q", "-b", "feat-b"])
	_commit(repo, "b1.txt", "b1\n", "b1")
	_commit(repo, "b2.txt", "b2\n", "b2")
	_git(repo, ["checkout", "-q", "-b", "feat-x"])
	_commit(repo, "x.txt", "x\n", "x")
	_git(repo, ["checkout", "-q", "feat-b"])
	_git(repo, ["checkout", "-q", "-b", "feat-c"])
	_commit(repo, "c.txt", "c\n", "c")
	for link: Array in [["feat-b", "feat-a"], ["feat-c", "feat-b"], ["feat-x", "feat-b"]]:
		_git(repo, ["config", "branch.%s.gitbelloParent" % link[0], link[1]])
		_git(repo, ["config", "branch.%s.gitbelloParentTip" % link[0], _git(repo, ["rev-parse", link[1]])])
	_git(repo, ["branch", "other", "main"])
	_git(repo, ["worktree", "add", "-q", root.path_join("wt-a"), "feat-a"])
	_git(repo, ["worktree", "add", "-q", root.path_join("wt-other"), "other"])


## A repository with its own identity, so nothing reads the user's.
func _init_repo(repo: String) -> void:
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])


func _commit(repo: String, file: String, text: String, message: String) -> void:
	write_file(repo.path_join(file), text)
	_git(repo, ["add", file])
	_git(repo, ["commit", "-q", "-m", message])


## The tracked files changed in the worktree on `branch` (-1 unknown).
static func _tracked(session: RepoSession, branch: String) -> int:
	for worktree: Dictionary in session.worktrees():
		if String(worktree["branch"]) == branch:
			return int(worktree["tracked_changed"])
	return -1


## Runs git in `repo` and returns its output, trimmed.
static func _git(repo: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", repo]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
