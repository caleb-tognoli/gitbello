extends SmokeTest
## Restack's check dialog and what follows it (docs/STACKS.md), wiring only,
## on repositories built here in the fixtures folder, each with its own
## identity in its local config (what moves, blocks and undoes is tested in
## core `restack::`):
## - the dialog's and the undo strip's texts from hand-built checks (no
##   repository): up to date, a blocker, merged and leaving rows, a stop,
##   after the conflict, restacked and stopped;
## - a stack across worktrees: the rows, the apply and the undo strip, ×
##   keeping it closed; a merged bottom branch (the merged strip), the undo
##   strip in its place with Delete feat-a deleting the branch and its
##   worktree;
## - a conflict: the rows, "Restack and resolve…", wt-b selected on Changes
##   with the banner naming the Restack, Continue carrying on (the undo strip
##   there), Undo.
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	_texts()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("restack_flow_smoke: no --fixtures, skipped")
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	await _flow(main, fixtures.path_join("restack flow"))
	await _close_tabs(main)
	await _conflict(main, fixtures.path_join("restack conflict"))
	await _close_tabs(main)
	main.queue_free()
	await get_tree().process_frame


func _close_tabs(main: Main) -> void:
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame


## The dialog's and the strip's texts from hand-built checks.
func _texts() -> void:
	expect_eq(StackFlows.moving_count({"rows": [{"state": "up_to_date"}]}), 0,
			"nothing moves: \"Stack is up to date\"")
	expect_eq(StackFlows.blocker_text({"worktree": "C:/work/wt-a/", "reason": "local_changes"}),
			"wt-a has local changes", "a blocker names the worktree")
	var row: Dictionary = {"branch": "feat-b", "state": "rebase", "commits": 1, "pushed": 1, "dropped": 0,
			"leaves_parent": "feat-a", "onto": "main", "worktree": "C:/work/wt-b/"}
	var check: Dictionary = {"merged": PackedStringArray(["feat-a"]), "base": "main", "onto": "main",
			"rows": [row, {"branch": "feat-c", "state": "up_to_date"}]}
	expect_eq(StackFlows.moving_count(check), 1, "the up-to-date row does not move")
	var rows: Array[StackRow] = StackFlows.rows_of(check)
	var lines: PackedStringArray = PackedStringArray()
	for r: StackRow in rows:
		lines.append("%s: %s" % [r.branch_name(), ", ".join(r.fact_texts())])
		r.free()
	expect_eq(lines, PackedStringArray(["feat-a: merged · leaves the stack",
			"feat-b: 1 commit, 1 pushed, onto main, wt-b"]), "merged, then the rows that move")
	var stop: Array[Dictionary] = StackFlows.row_facts({"state": "conflict", "commits": 2, "pushed": 0,
			"dropped": 0, "leaves_parent": "", "worktree": "",
			"stop": {"oid": "0123456789abcdef0123456789abcdef01234567", "subject": "f2 b"}})
	var at: String = String(stop[0]["text"])
	expect(at.begins_with("Stops at 0123456") and at.ends_with("“f2 b”"), "where it stops: %s" % at)
	var waits: Array[Dictionary] = StackFlows.row_facts({"state": "waits", "waits_for": "feat-b", "commits": 1,
			"pushed": 0, "dropped": 2, "leaves_parent": "", "worktree": ""})
	expect_eq([waits[0]["text"], waits[1]["text"]], ["after the conflict", "2 dropped"], "after the conflict")
	expect_eq(StackBar.undo_text_of(3, "main", false), "Restacked 3 branches onto main", "restacked")
	expect_eq(StackBar.undo_text_of(1, "main", false), "Restacked 1 branch onto main", "restacked one")
	expect_eq(StackBar.undo_text_of(1, "main", true), "Restack stopped: 1 branch moved", "stopped")


## main › feat-a (pushed, wt-a) › feat-b (pushed) › feat-c (wt-c, open).
func _flow(main: Main, root: String) -> void:
	var repo: String = root.path_join("repo")
	var wt_a: String = root.path_join("wt-a")
	var wt_c: String = root.path_join("wt-c")
	_build_chain(root, 3, true)
	_git(repo, ["worktree", "add", "-q", wt_a, "feat-a"])
	_git(repo, ["worktree", "add", "-q", wt_c, "feat-c"])
	_commit(repo, "m.txt", "m\n", "main moves on")
	var page: RepoTab = main.open_repo(wt_c)
	var view: WorktreeView = page.active_view()
	var bar: StackBar = view.stack_bar()
	var flows: StackFlows = page.ops().stack_flows()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return bar.bar_shown()), "the stack bar shows")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"stack.restack")), "Restack is enabled")

	# The rows, the apply, the undo strip and ×.
	page.ops().restack("feat-c")
	expect(await wait_until(func() -> bool:
		return flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])),
			"a clean check")
	var lines: PackedStringArray = flows.dialog_lines()
	expect(lines.size() == 3 and lines[0] == "feat-a: 1 commit, 1 pushed, wt-a" and lines[1] == "feat-b: 1 commit, 1 pushed"
			and lines[2] == "feat-c: 1 commit, wt-c", "a row per branch with its facts: %s" % [lines])
	expect_eq(flows.check_form.get_ok_button().text, "Restack 3 branches", "OK counts them")
	expect(flows.check_form.submit(), "Restack runs")
	expect(await wait_until(func() -> bool: return bar.undo_text() == "Restacked 3 branches onto main"), "the undo strip")
	expect(_is_ancestor(repo, "main", "feat-a") and _is_ancestor(repo, "feat-b", "feat-c"), "the stack is on main")
	expect(not bar.delete_button().visible, "nothing merged: no Delete")
	bar.undo_close_button().pressed.emit()
	expect(bar.undo_text().is_empty(), "× closes it")
	bar.refresh()
	expect(bar.undo_text().is_empty(), "not even on a refresh")

	# feat-a merged: the merged strip, then the undo strip in its place with
	# Delete feat-a, which deletes its worktree too.
	_git(repo, ["merge", "-q", "--no-ff", "-m", "Merge feat-a", "feat-a"])
	expect(await wait_until(func() -> bool: return bar.strip_text() == "feat-a was merged"), "the merged strip")
	page.ops().restack("feat-c")
	expect(await wait_until(func() -> bool:
		return flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])),
			"the check")
	expect(flows.dialog_lines()[0] == "feat-a: merged · leaves the stack", "feat-a leaves: %s" % [flows.dialog_lines()])
	expect(flows.check_form.submit(), "Restack runs")
	expect(await wait_until(func() -> bool: return bar.undo_text() == "Restacked 2 branches onto main"),
			"the undo strip: %s" % bar.undo_text())
	expect(bar.strip_text().is_empty(), "it takes the merged strip's place")
	expect(bar.delete_button().visible and bar.delete_button().text == "Delete feat-a", "with Delete feat-a")
	bar.delete_button().pressed.emit()
	var form: FormDialog = page.ops().form()
	expect(await wait_until(func() -> bool: return form.visible), "the delete form opens")
	expect(form.item_texts().has("wt-a"), "it deletes feat-a's worktree: %s" % [form.item_texts()])
	expect(await wait_until(func() -> bool: return bool(form.values().get("delete_branch", false))),
			"and the merged branch with it")
	expect(form.submit(), "Delete runs")
	var gone: bool = await wait_until(func() -> bool: return _git(repo, ["branch", "--list", "feat-a"]).is_empty())
	expect(gone, "feat-a is deleted: %s %s" % [main.toasts().toast_texts(), main.toasts().toast_messages()])
	expect(await wait_until(func() -> bool: return not DirAccess.dir_exists_absolute(wt_a)), "with its worktree")


## main moves f2.txt so feat-b's replay conflicts; feat-b is in wt-b.
func _conflict(main: Main, root: String) -> void:
	var repo: String = root.path_join("repo")
	var wt_b: String = root.path_join("wt-b")
	_build_chain(root, 3, false)
	_commit(repo, "f2.txt", "main's two\n", "main moves f2")
	_git(repo, ["worktree", "add", "-q", wt_b, "feat-b"])
	var page: RepoTab = main.open_repo(repo)
	var flows: StackFlows = page.ops().stack_flows()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return page.session.is_ready()), "the repository opens")

	var a_before: String = _git(repo, ["rev-parse", "feat-a"])
	await _start_conflict(page, flows)
	var lines: PackedStringArray = flows.dialog_lines()
	expect(lines.size() == 3 and lines[0] == "feat-a: 1 commit" and lines[1].begins_with("feat-b: Stops at ")
			and lines[1].ends_with("“f2 b”, wt-b") and lines[2] == "feat-c: after the conflict",
			"the rows: %s" % [lines])
	expect_eq(flows.check_form.get_ok_button().text, "Restack and resolve…", "OK says it stops")
	expect(flows.check_form.submit(), "Restack runs")
	expect(await wait_until(func() -> bool: return Paths.same(page.active_view().session.toplevel(), wt_b)),
			"feat-b's worktree is selected")
	var view_b: WorktreeView = page.active_view()
	expect(await wait_until(func() -> bool: return view_b.view == WorktreeView.View.CHANGES), "on Changes")
	expect(await wait_until(func() -> bool:
		return (view_b.banner_text().begins_with("Restacking: rebasing feat-b onto feat-a")
				and view_b.banner_text().contains("feat-c follows after Continue"))), "the banner: %s" % view_b.banner_text())

	write_file(wt_b.path_join("f2.txt"), "both\n")
	_git(wt_b, ["add", "f2.txt"])
	view_b.session.refresh()
	expect(await wait_until(func() -> bool:
		return view_b.continue_button().visible and not view_b.continue_button().disabled), "resolved: Continue")
	view_b.continue_operation()
	expect(await wait_until(func() -> bool: return view_b.stack_bar().undo_text() == "Restacked 3 branches onto main"),
			"Continue carries on and the undo strip shows there: %s" % view_b.stack_bar().undo_text())
	expect(_is_ancestor(repo, "main", "feat-a") and _is_ancestor(repo, "feat-b", "feat-c"), "the stack is on main")
	view_b.stack_bar().undo_button().pressed.emit()
	expect(await wait_until(func() -> bool: return _git(repo, ["rev-parse", "feat-a"]) == a_before), "Undo")


func _start_conflict(page: RepoTab, flows: StackFlows) -> void:
	page.ops().restack("feat-a")
	expect(await wait_until(func() -> bool:
		return (flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])
				and not (flows.check()["conflict"] as Dictionary).is_empty()
				and not bool(flows.check()["conflict"]["switches"]))), "the check finds the conflict in wt-b")


## feat-a, feat-b, …
static func _branch(i: int) -> String:
	return "feat-" + "abcdefghij"[i - 1]


## `root`/repo on main with `n` stacked branches feat-a › feat-b › …, each
## adding f<i>.txt ("f<i> <letter>"), linked by their parent config. With
## `remote`, a bare remote with main, feat-a and feat-b pushed.
func _build_chain(root: String, n: int, remote: bool) -> void:
	var repo: String = root.path_join("repo")
	DirAccess.make_dir_recursive_absolute(repo)
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	_commit(repo, "README.md", "readme\n", "base")
	if remote:
		var bare: String = root.path_join("remote.git")
		DirAccess.make_dir_recursive_absolute(bare)
		_git(bare, ["init", "-q", "--bare", "-b", "main"])
		_git(repo, ["remote", "add", "origin", bare])
		_git(repo, ["push", "-q", "-u", "origin", "main"])
	var parent: String = "main"
	for i: int in range(1, n + 1):
		var branch: String = _branch(i)
		_git(repo, ["checkout", "-q", "-b", branch])
		_commit(repo, "f%d.txt" % i, "%s\n" % branch, "f%d %s" % [i, branch.trim_prefix("feat-")])
		if parent != "main":
			_git(repo, ["config", "branch.%s.gitbelloParent" % branch, parent])
			_git(repo, ["config", "branch.%s.gitbelloParentTip" % branch, _git(repo, ["rev-parse", parent])])
		if remote and i <= 2:
			_git(repo, ["push", "-q", "-u", "origin", branch])
		parent = branch
	_git(repo, ["checkout", "-q", "main"])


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
