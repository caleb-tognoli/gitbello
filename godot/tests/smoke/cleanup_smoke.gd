extends SmokeTest
## Repository → Clean up… (docs/CLEANUP.md) on a repository it builds: the
## sections with what starts on, chips and boxes (a folder kept keeps its
## branch), the filter and Delete's count; the question about unsaved edits
## (cancelled, saved), then the one about local changes (cancelled, Shelve
## and delete, Discard and delete); the toast, the closed views and Edit → Undo; nothing left. What is offered and what git ends up
## with are core's (`cleanup`). Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")


func run() -> void:
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("cleanup_smoke: no --fixtures, skipped")
		return
	L10n.apply("en")
	var work: String = fixtures.path_join("clean")
	var repo: String = work.path_join("repo")
	_build_repo(work, repo)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	expect(await wait_until(func() -> bool: return session.is_ready() and session.worktrees().size() == 6),
			"the five linked worktrees are listed")
	expect(page.show_worktree(work.path_join("topic")), "a finished worktree has a view")
	expect(await wait_until(func() -> bool: return page.active_view().session.is_ready()), "it loads")
	await _type_in_search(page)
	expect(page.show_worktree(repo), "back to the main one")
	expect(await wait_until(func() -> bool: return page.session.is_ready() and page.views().size() == 2), "two views")
	session = page.session
	var window: CleanupDialog = main.cleanup_dialog() as CleanupDialog
	var toasts: Toasts = main.toasts()

	expect(await wait_until(func() -> bool: return Actions.is_enabled(&"repo.clean_up")), "Clean up… waits for the branches")
	expect(Actions.run_action(&"repo.clean_up"), "Clean up… runs")
	expect(window.visible and window.is_loading(), "the window opens, looking")
	expect(await _loaded(window), "it lists what is left")
	_states(window)
	_filter(window)
	await _shelve(page, window, toasts)
	await _undo(page.session, repo)
	await _discard(page, window, toasts)
	await _nothing_left(page, window, work)
	while main.tab_count() > 0:
		main.close_tab(0)
	main.queue_free()
	await get_tree().process_frame


## What starts on, and how chips, boxes and Delete follow each other.
func _states(window: CleanupDialog) -> void:
	var texts: PackedStringArray = window.texts()
	expect_eq(Array(texts).filter(func(line: String) -> bool: return line.begins_with("# ")),
			["# Finished (partial)", "# Idle worktrees (none)", "# Missing worktrees (all)", "# Shelves (all)"],
			"four sections: %s" % ["\n".join(texts)])
	var topic: CleanupLine = window.line_with(" topic")
	expect_eq(topic.box.state, "all", "a merged branch with a clean worktree starts on")
	expect_eq(topic.chips().size(), 3, "its branch, folder and remote branch: %s" % topic.text())
	expect(topic.text().contains("[x] origin/topic") and topic.text().ends_with("— merged"), topic.text())
	var edited: CleanupLine = window.line_with(" edited")
	expect_eq(edited.box.state, "none", "one with local changes starts off")
	expect(edited.text().contains("1 changed"), "and says so: %s" % edited.text())
	expect_eq(window.tool_button("delete").text.get_slice(" · ", 0), "Delete 3", "the topic, the missing one and the shelf")
	topic.chips()[1].pressed.emit()
	expect(not topic.chips()[0].on and not topic.chips()[1].on and topic.chips()[2].on,
			"keeping the folder keeps its branch")
	expect_eq(topic.box.state, "partial", "the box shows some")
	topic.chips()[0].pressed.emit()
	expect(topic.chips()[1].on and topic.box.state == "all", "deleting the branch takes the folder")
	topic.box.toggled_to.emit(false)
	expect_eq(topic.box.state, "none", "the box turns everything off")
	expect_eq(window.tool_button("delete").text, "Delete 2", "Delete counts rows")
	topic.box.toggled_to.emit(true)


func _filter(window: CleanupDialog) -> void:
	window.filter_field().set_text("topic")
	window.filter_field().changed.emit()
	expect_eq(window.texts().size(), 2, "the filter keeps the matching row and its section: %s" % [window.texts()])
	expect(window.tool_button("delete").text.begins_with("Delete 1"), "Delete acts on the rows shown")
	window.filter_field().set_text("nothing like it")
	window.filter_field().changed.emit()
	expect(window.empty_state().visible and window.tool_button("delete").disabled, "no match")
	window.filter_field().set_text("")
	window.filter_field().changed.emit()


## Delete asks about unsaved edits, then about local changes, the file just
## saved among them; Shelve and delete does both.
func _shelve(page: RepoTab, window: CleanupDialog, toasts: Toasts) -> void:
	var session: RepoSession = page.session
	var question: FormDialog = page.ops().confirm_dialog()
	var unsaved: UnsavedEdits = page.changes().unsaved()
	window.line_with(" edited").box.toggled_to.emit(true)
	window.tool_button("delete").pressed.emit()
	expect(unsaved.open_dialog() != null and unsaved.open_dialog().question_text().begins_with("a.txt"),
			"Delete asks about the unsaved file first")
	unsaved.answer("cancel")
	await get_tree().process_frame
	expect(window.visible and not question.visible and session.worktrees().size() == 6, "Cancel goes back to the window")
	expect_eq(window.tool_button("delete").text.get_slice(" · ", 0), "Delete 4", "with what was on")
	window.tool_button("delete").pressed.emit()
	unsaved.answer("ok")
	expect(await wait_until(func() -> bool: return question.visible), "Save goes on")
	expect_eq(question.title, "Local changes", "asking about the changes")
	var named: Array = Array(question.item_texts())
	named.sort()
	expect_eq(named, ["edited", "topic"], "the worktree just saved in too")
	expect_eq(question.button_texts(), PackedStringArray(["Discard and delete", "Cancel", "Shelve and delete"]), "its answers")
	question.hide()
	expect(window.visible and session.worktrees().size() == 6, "Cancel goes back to the window")
	window.tool_button("delete").pressed.emit()
	expect(question.visible and question.item_texts().size() == 2, "it asks about both again")
	expect(question.submit(), "Shelve and delete")
	expect(not window.visible, "the window closes")
	expect(await wait_until(func() -> bool: return session.worktrees().size() == 3), "three worktrees went")
	expect(await wait_until(func() -> bool: return page.views().size() == 1), "the open one's view closed")
	expect(await wait_until(func() -> bool: return toasts.toast_texts().has("Cleaned up")),
			"a toast says so: %s" % [toasts.toast_texts()])
	expect(", ".join(toasts.toast_names()).contains("2 files shelved"), "with what was shelved: %s" % [toasts.toast_names()])
	expect(toasts.fix_labels().has("Undo") and toasts.fix_labels().has("Show shelves"), "Undo and Show shelves: %s" % [toasts.fix_labels()])
	expect(await wait_until(func() -> bool: return not _has(session, "topic") and not _has(session, "origin/topic")),
			"the branches went")


func _undo(session: RepoSession, repo: String) -> void:
	expect(await wait_until(func() -> bool: return Actions.get_action(&"edit.undo").is_enabled()), "Edit → Undo is on")
	expect_eq(String(Actions.get_action(&"edit.undo").dynamic_label.call()), "Undo clean up", "and names it")
	expect(Actions.run_action(&"edit.undo"), "Undo")
	expect(await wait_until(func() -> bool: return _has(session, "topic") and _has(session, "origin/topic") \
			and _shelf_names(session).has("Dead work")), "the branches and the shelf are back")
	expect(not _git(repo, ["ls-remote", "origin", "refs/heads/topic"]).is_empty(), "on the remote too")


## Discard and delete, on a second worktree with changes.
func _discard(page: RepoTab, window: CleanupDialog, toasts: Toasts) -> void:
	var session: RepoSession = page.session
	var shelves: int = session.shelves().size()
	Actions.run_action(&"repo.clean_up")
	expect(await _loaded(window), "the window lists again")
	window.filter_field().set_text("second")
	window.filter_field().changed.emit()
	window.line_with(" second").box.toggled_to.emit(true)
	window.tool_button("delete").pressed.emit()
	page.ops().confirm_dialog().alternative_button().pressed.emit()
	expect(await wait_until(func() -> bool: return session.worktrees().size() == 2 and not _has(session, "second")),
			"the worktree and its branch went")
	expect(await wait_until(func() -> bool: return ", ".join(toasts.toast_names()).contains("second")), "the toast names them")
	expect_eq(session.shelves().size(), shelves, "nothing was shelved")


func _nothing_left(page: RepoTab, window: CleanupDialog, work: String) -> void:
	Actions.run_action(&"repo.clean_up")
	expect(await _loaded(window), "the window lists again")
	for line: String in window.texts():
		if line.begins_with("# "):
			window.line_with(line).box.toggled_to.emit(true)
	window.tool_button("delete").pressed.emit()
	expect(await wait_until(func() -> bool: return page.session.worktrees().size() == 1), "every row on: all of it goes")
	expect(not DirAccess.dir_exists_absolute(work.path_join("look")), "the idle worktree's folder too")
	await wait_until(func() -> bool: return page.session.shelves().is_empty() and not _has(page.session, "topic"))
	Actions.run_action(&"repo.clean_up")
	expect(await _loaded(window), "looked again")
	expect(window.empty_state().visible and window.texts().is_empty(), "nothing to clean up: %s" % [window.texts()])
	window.hide()


## Types at the start of a.txt in the Search preview of the worktree shown.
func _type_in_search(page: RepoTab) -> void:
	var session: RepoSession = page.active_view().session
	page.active_view().open_search("a")
	var list: SearchResultsList = page.active_view().search().results()
	var line: Callable = func() -> int:
		for row: int in list.row_count():
			if String(list.row_data(row).get("kind", "")) == "line":
				return int(list.row_data(row)["line"])
		return -1
	expect(await wait_until(func() -> bool: return int(line.call()) >= 0), "a.txt is found")
	session.repo_search_select(int(line.call()))
	expect(await wait_until(func() -> bool:
		return String(session.repo_search_preview_info().get("path", "")) == "a.txt" and session.draft_begin("search") \
				and bool(session.draft_status_in("search").get("ready", false))), "it is read")
	session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "x", "type")
	expect(await wait_until(func() -> bool: return page.changes().unsaved().is_unsaved("a.txt")), "a.txt is unsaved")


func _loaded(window: CleanupDialog) -> bool:
	return await wait_until(func() -> bool: return not window.is_loading())


static func _has(session: RepoSession, branch: String) -> bool:
	for ref: Dictionary in session.branch_refs():
		if String(ref["short_name"]) == branch:
			return true
	return false


static func _shelf_names(session: RepoSession) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for shelf: Dictionary in session.shelves():
		out.append(String(shelf["name"]))
	return out


## `topic` (pushed), `edited` and `second` merged, each in a worktree, the
## last two with a change; `look`, a detached worktree; `lost`, whose folder
## is gone; a shelf of the deleted branch `dead`.
func _build_repo(work: String, repo: String) -> void:
	DirAccess.make_dir_recursive_absolute(repo)
	_git(work, ["init", "-q", "--bare", "origin.git"])
	_git(repo, ["init", "-q", "-b", "main"])
	_git(repo, ["config", "user.name", "Smoke"])
	_git(repo, ["config", "user.email", "smoke@example.com"])
	write_file(repo.path_join("a.txt"), "a\n")
	_git(repo, ["add", "-A"])
	_git(repo, ["commit", "-q", "-m", "first"])
	write_file(repo.path_join("a.txt"), "dead\n")
	_git(repo, ["stash", "push", "-q", "-m", "gitbello-shelf: dead: Dead work"])
	for branch: String in ["topic", "edited", "second"]:
		_git(repo, ["checkout", "-q", "-b", branch])
		_git(repo, ["commit", "-q", "--allow-empty", "-m", branch])
		_git(repo, ["checkout", "-q", "main"])
		_git(repo, ["merge", "-q", "--no-ff", "-m", "Merge " + branch, branch])
		_git(repo, ["worktree", "add", "-q", "../" + branch, branch])
	_git(repo, ["remote", "add", "origin", work.path_join("origin.git")])
	_git(repo, ["push", "-q", "origin", "main", "topic"])
	_git(repo, ["branch", "-q", "--set-upstream-to=origin/topic", "topic"])
	for branch: String in ["edited", "second"]:
		write_file(work.path_join(branch).path_join("a.txt"), "edited\n")
	for folder: String in ["look", "lost"]:
		_git(repo, ["worktree", "add", "-q", "--detach", "../" + folder])
	DirAccess.remove_absolute(work.path_join("lost/a.txt"))
	DirAccess.remove_absolute(work.path_join("lost/.git"))
	DirAccess.remove_absolute(work.path_join("lost"))


static func _git(dir: String, args: PackedStringArray) -> String:
	var output: Array = []
	OS.execute("git", PackedStringArray(["-C", dir]) + args, output, true)
	return String(output[0]).strip_edges() if not output.is_empty() else ""
