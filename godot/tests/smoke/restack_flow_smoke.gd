extends SmokeTest
## Restack's check dialog and what follows it (docs/STACKS.md), on
## repositories built here in the fixtures folder, each with its own identity
## in its local config:
## - an up-to-date stack ("Stack is up to date"); a worktree not open in the
##   app with local changes named and greying Restack; the rows (commits,
##   pushed, worktrees); a worktree dirtied after the check opened stops the
##   apply before anything moves, names it in a toast and the dialog checks
##   again; the apply and the undo strip ("Restacked 3 branches onto main"),
##   Undo; a merged bottom branch (the merged strip, "merged · leaves the
##   stack", "onto main"), the undo strip in its place with Delete feat-a, and
##   × leaving neither;
## - Delete feat-a on the undo strip in feat-a's own worktree (the view moves
##   to the main worktree, the folder goes) and in the main worktree (the
##   branch delete switches to main first);
## - a conflict: "Runs here" while feat-b is checked out nowhere, then with
##   feat-b in wt-b the rows (Stops at, after the conflict), "Restack and
##   resolve…", wt-b selected on Changes with the banner naming the Restack
##   and what follows, Continue carrying on (the undo strip there), Undo; then
##   Abort ("Restack stopped: 1 branch moved");
## - the time to the dialog's rows on stacks of 3 and 6 branches, each in its
##   own worktree (printed).
## Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("restack_flow_smoke: no --fixtures, skipped")
		return
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	await _flow(main, fixtures.path_join("restack flow"))
	await _close_tabs(main)
	await _delete_here(main, fixtures.path_join("restack delete wt"), true)
	await _close_tabs(main)
	await _delete_here(main, fixtures.path_join("restack delete main"), false)
	await _close_tabs(main)
	await _conflict(main, fixtures.path_join("restack conflict"))
	await _close_tabs(main)
	await _timing(main, fixtures.path_join("restack timing 6"), 6)
	await _close_tabs(main)
	main.queue_free()
	await get_tree().process_frame


func _close_tabs(main: Main) -> void:
	while main.tab_count() > 0:
		main.close_tab(0)
	await get_tree().process_frame


## main › feat-a (pushed, wt-a) › feat-b (pushed) › feat-c (wt-c, open).
func _flow(main: Main, root: String) -> void:
	var repo: String = root.path_join("repo")
	var wt_a: String = root.path_join("wt-a")
	var wt_c: String = root.path_join("wt-c")
	_build_chain(root, 3, true)
	_git(repo, ["worktree", "add", "-q", wt_a, "feat-a"])
	_git(repo, ["worktree", "add", "-q", wt_c, "feat-c"])
	var page: RepoTab = main.open_repo(wt_c)
	var view: WorktreeView = page.active_view()
	var session: RepoSession = view.session
	var bar: StackBar = view.stack_bar()
	var flows: StackFlows = page.ops().stack_flows()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return bar.bar_shown()), "the stack bar shows")

	page.ops().restack("feat-c")
	expect(await wait_until(func() -> bool: return flows.check_form.visible and not flows.check().is_empty()),
			"the check dialog opens")
	expect_eq(flows.dialog_lines(), PackedStringArray(["Stack is up to date"]), "an up-to-date stack says so")
	flows.check_form.hide()

	_commit(repo, "m.txt", "m\n", "main moves on")
	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"stack.restack")), "Restack is enabled")

	# A worktree not open in the app with local changes.
	write_file(wt_a.path_join("f1.txt"), "edited\n")
	session.refresh()
	page.ops().restack("feat-c")
	expect(await wait_until(func() -> bool: return not flows.check().is_empty() and flows.check_form.visible),
			"the check arrives")
	expect(flows.dialog_lines().has("wt-a has local changes"), "it names the dirty worktree: %s" % [flows.dialog_lines()])
	expect(not flows.check_form.submit(), "and Restack is greyed")
	flows.check_form.hide()
	_git(wt_a, ["checkout", "--", "f1.txt"])
	session.refresh()

	# The rows.
	page.ops().restack("feat-c")
	expect(await wait_until(func() -> bool:
		return not flows.check().is_empty() and (flows.check()["blockers"] as Array).is_empty()), "a clean check")
	print("restack_flow_smoke: 3 branches across worktrees: rows in %d ms" % flows.rows_msec)
	var lines: PackedStringArray = flows.dialog_lines()
	expect(lines.size() == 3 and lines[0] == "feat-a: 1 commit, 1 pushed, wt-a" and lines[1] == "feat-b: 1 commit, 1 pushed"
			and lines[2] == "feat-c: 1 commit, wt-c", "a row per branch with its facts: %s" % [lines])
	expect_eq(flows.check_form.get_ok_button().text, "Restack 3 branches", "OK counts them")

	# Dirtied after the check opened: nothing moves, a toast names it, the
	# dialog checks again.
	var a_before: String = _git(repo, ["rev-parse", "feat-a"])
	write_file(wt_a.path_join("f1.txt"), "edited\n")
	main.toasts().close_all()
	expect(flows.check_form.submit(), "Restack runs")
	expect(await wait_until(func() -> bool:
		return main.toasts().toast_messages().has("Nothing moved: wt-a has local changes")),
			"a toast names the worktree: %s" % [main.toasts().toast_messages()])
	expect_eq(_git(repo, ["rev-parse", "feat-a"]), a_before, "nothing moved")
	expect(await wait_until(func() -> bool:
		return flows.check_form.visible and flows.dialog_lines().has("wt-a has local changes")),
			"the dialog checks again and names it")
	flows.check_form.hide()
	_git(wt_a, ["checkout", "--", "f1.txt"])
	session.refresh()

	# Apply, the undo strip, Undo.
	page.ops().restack("feat-c")
	expect(await wait_until(func() -> bool:
		return flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])),
			"the check is clean again")
	expect(flows.check_form.submit(), "Restack runs")
	expect(await wait_until(func() -> bool: return bar.undo_text() == "Restacked 3 branches onto main"), "the undo strip")
	expect(_is_ancestor(repo, "main", "feat-a") and _is_ancestor(repo, "feat-b", "feat-c"), "the stack is on main")
	expect(not bar.delete_button().visible, "nothing merged: no Delete")
	bar.undo_button().pressed.emit()
	expect(await wait_until(func() -> bool: return _git(repo, ["rev-parse", "feat-a"]) == a_before), "Undo puts it back")
	expect(await wait_until(func() -> bool: return bar.undo_text().is_empty()), "and the strip goes")

	# feat-a merged: the merged strip, then the undo strip in its place.
	_git(repo, ["merge", "-q", "--no-ff", "-m", "Merge feat-a", "feat-a"])
	expect(await wait_until(func() -> bool: return bar.strip_text() == "feat-a was merged"), "the merged strip")
	page.ops().restack("feat-c")
	expect(await wait_until(func() -> bool:
		return flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])),
			"the check")
	lines = flows.dialog_lines()
	expect(lines.size() == 3 and lines[0] == "feat-a: merged · leaves the stack"
			and lines[1].begins_with("feat-b: 1 commit, 1 pushed, onto main"), "feat-a leaves the stack: %s" % [lines])
	expect(flows.check_form.submit(), "Restack runs")
	expect(await wait_until(func() -> bool: return bar.undo_text() == "Restacked 2 branches onto main"),
			"the undo strip: %s" % bar.undo_text())
	expect(bar.strip_text().is_empty(), "it takes the merged strip's place")
	expect(bar.delete_button().visible and bar.delete_button().text == "Delete feat-a", "with Delete feat-a")
	bar.undo_close_button().pressed.emit()
	expect(bar.undo_text().is_empty(), "× closes it")
	expect(bar.strip_text().is_empty(), "and the merged strip does not come back")
	bar.refresh()
	expect(bar.undo_text().is_empty() and bar.strip_text().is_empty(), "not even on a refresh")


## feat-a merged into main, feat-b on it; the Restack runs in feat-a's own
## worktree (`linked`: wt-a, else the main worktree), then Delete feat-a on
## its undo strip.
func _delete_here(main: Main, root: String, linked: bool) -> void:
	var repo: String = root.path_join("repo")
	var wt_a: String = root.path_join("wt-a")
	_build_chain(root, 2, false)
	if linked:
		_git(repo, ["worktree", "add", "-q", wt_a, "feat-a"])
		_git(repo, ["merge", "-q", "--no-ff", "-m", "Merge feat-a", "feat-a"])
	else:
		# main is checked out nowhere when it moves.
		_git(repo, ["checkout", "-q", "feat-a"])
		var merge: String = _git(repo, ["commit-tree", "-p", "main", "-p", "feat-a", "-m", "Merge feat-a", "feat-a^{tree}"])
		_git(repo, ["update-ref", "refs/heads/main", merge])
	var here: String = wt_a if linked else repo
	var page: RepoTab = main.open_repo(here)
	var view: WorktreeView = page.active_view()
	var bar: StackBar = view.stack_bar()
	var flows: StackFlows = page.ops().stack_flows()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return view.session.is_ready() and not view.session.stack().is_empty()),
			"feat-a's stack is read")
	page.ops().restack("feat-a")
	expect(await wait_until(func() -> bool:
		return flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])),
			"the check: %s" % [flows.dialog_lines()])
	expect(flows.check_form.submit(), "Restack runs")
	expect(await wait_until(func() -> bool: return not bar.undo_text().is_empty()), "the undo strip")
	expect(bar.delete_button().visible and bar.delete_button().text == "Delete feat-a", "it offers Delete feat-a")
	bar.delete_button().pressed.emit()
	var form: FormDialog = page.ops().form()
	expect(await wait_until(func() -> bool: return form.visible), "the delete form opens")
	if linked:
		expect(form.item_texts().has("wt-a"), "it deletes feat-a's worktree: %s" % [form.item_texts()])
		expect(await wait_until(func() -> bool: return bool(form.values().get("delete_branch", false))),
				"and the merged branch with it")
	expect(form.submit(), "Delete runs")
	var gone: bool = await wait_until(func() -> bool: return _git(repo, ["branch", "--list", "feat-a"]).is_empty())
	expect(gone, "feat-a is deleted: %s %s" % [main.toasts().toast_texts(), main.toasts().toast_messages()])
	if linked:
		expect(await wait_until(func() -> bool: return not DirAccess.dir_exists_absolute(wt_a)), "with its worktree")
		expect(page.active_view() != null and Paths.same(page.active_view().session.toplevel(), repo),
				"the main worktree shows instead")
	else:
		expect_eq(_git(repo, ["branch", "--show-current"]), "main", "the main worktree switched to main first")
		expect(DirAccess.dir_exists_absolute(repo), "and stays")


## main moves b.txt so feat-b's replay conflicts.
func _conflict(main: Main, root: String) -> void:
	var repo: String = root.path_join("repo")
	var wt_b: String = root.path_join("wt-b")
	_build_chain(root, 3, false)
	_commit(repo, "f2.txt", "main's two\n", "main moves f2")
	var page: RepoTab = main.open_repo(repo)
	var flows: StackFlows = page.ops().stack_flows()
	page.show_view(WorktreeView.View.HISTORY)
	expect(await wait_until(func() -> bool: return page.session.is_ready()), "the repository opens")
	page.ops().restack("feat-a")
	expect(await wait_until(func() -> bool: return flows.check_form.visible and not flows.check().is_empty()),
			"the check")
	expect(flows.dialog_lines().has("Runs here: switches this worktree to feat-b"),
			"feat-b checked out nowhere: it runs here: %s" % [flows.dialog_lines()])
	flows.check_form.hide()
	_git(repo, ["worktree", "add", "-q", wt_b, "feat-b"])
	page.session.refresh()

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

	# Abort keeps what moved, undoable.
	page.show_worktree(repo)
	flows = page.ops().stack_flows()
	await _start_conflict(page, flows)
	expect(flows.check_form.submit(), "Restack runs again")
	expect(await wait_until(func() -> bool: return Paths.same(page.active_view().session.toplevel(), wt_b)),
			"feat-b's worktree again")
	view_b = page.active_view()
	expect(await wait_until(func() -> bool: return view_b.session.operation() == "rebase"), "rebasing")
	view_b.session.abort_operation()
	expect(await wait_until(func() -> bool: return view_b.stack_bar().undo_text() == "Restack stopped: 1 branch moved"),
			"Abort: the undo strip says it stopped: %s" % view_b.stack_bar().undo_text())
	expect(view_b.banner_text().is_empty(), "no banner")
	view_b.stack_bar().undo_button().pressed.emit()
	expect(await wait_until(func() -> bool: return _git(repo, ["rev-parse", "feat-a"]) == a_before), "Undo after Abort")


func _start_conflict(page: RepoTab, flows: StackFlows) -> void:
	page.ops().restack("feat-a")
	expect(await wait_until(func() -> bool:
		return (flows.check_form.visible and not flows.check().is_empty() and bool(flows.check()["can_apply"])
				and not (flows.check()["conflict"] as Dictionary).is_empty()
				and not bool(flows.check()["conflict"]["switches"]))), "the check finds the conflict in wt-b")


## A stack of `n` branches, each in its own worktree; main moves on.
func _timing(main: Main, root: String, n: int) -> void:
	var repo: String = root.path_join("repo")
	_build_chain(root, n, false)
	for i: int in range(1, n + 1):
		_git(repo, ["worktree", "add", "-q", root.path_join("wt-%d" % i), _branch(i)])
	_commit(repo, "m.txt", "m\n", "main moves on")
	var page: RepoTab = main.open_repo(root.path_join("wt-%d" % n))
	var flows: StackFlows = page.ops().stack_flows()
	expect(await wait_until(func() -> bool: return page.session.is_ready() and not page.session.stack().is_empty()),
			"the stack is read")
	page.ops().restack(_branch(n))
	expect(await wait_until(func() -> bool:
		return flows.check_form.visible and flows.rows_msec >= 0 and flows.dialog_lines().size() == n), "%d rows" % n)
	print("restack_flow_smoke: %d branches across worktrees: rows in %d ms" % [n, flows.rows_msec])
	flows.check_form.hide()


## feat-a, feat-b, … (feat-f for 6).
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
