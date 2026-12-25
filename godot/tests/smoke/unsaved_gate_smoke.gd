extends SmokeTest
## The question before something would lose unsaved edits (docs/DIFF_VIEW.md
## Unsaved edits), once per kind, Cancel leaving everything as it was: a git
## operation without a dialog (a switch, also with Save edits without asking
## on), one whose own dialog comes after it (a merge, moving and deleting a
## worktree), one that writes known files (an ignore rule, a shelf) and asks
## only about those, closing a worktree's tabs and quitting (one question,
## the files under their worktrees, a launch's request waiting for the
## answer); what a save leaves asked about again; files saved from a delete's
## question counted by its form, and the worktree shown before back with its
## typing; an operation core refuses leaving no trace; and the order of the worktrees'
## markers. Builds its own repository. Skipped without `--fixtures`.

const MAIN: PackedScene = preload("res://app/main/main.tscn")

var _main: Main = null
var _page: RepoTab = null
var _session: RepoSession = null
var _repo: String = ""


func run() -> void:
	_check_marker_order()
	var fixtures: String = fixtures_dir()
	if fixtures.is_empty():
		print("unsaved_gate_smoke: no --fixtures, skipped")
		return
	_repo = fixtures.path_join("gate/shop")
	_build_repo()
	_main = MAIN.instantiate() as Main
	add_child(_main)
	await get_tree().process_frame
	_page = _main.open_repo(_repo)
	_session = _page.session
	expect(await wait_until(func() -> bool: return _session.change_count() == 3 and _session.worktrees().size() == 2),
			"the repository loads")
	_page.show_view(WorktreeView.View.CHANGES)
	await _type("a.txt")
	Core.set_settings({"save_without_asking": true})
	await _check_operations()
	Core.set_settings({"save_without_asking": false})
	await _check_known_files()
	await _check_worktrees()
	await _check_left()
	await _check_deletes()
	await _check_closing()
	_main.queue_free()
	await get_tree().process_frame


## Missing, conflict, unsaved, locked, changed files, finished.
func _check_marker_order() -> void:
	var wt: Dictionary = {"prunable": true, "conflicts": 1, "unsaved": 2, "locked": true, "changed": 3, "finished": "merged"}
	var all: Array[Dictionary] = [wt]
	expect_eq(StatusMarker.of_worktrees(all), StatusMarker.CONFLICT, "a tab: a conflict first")
	for step: Array in [["prunable", false, StatusMarker.MISSING], ["conflicts", 0, StatusMarker.CONFLICT],
			["unsaved", 0, StatusMarker.UNSAVED], ["locked", false, StatusMarker.LOCKED],
			["changed", 0, StatusMarker.CHANGES], ["finished", "", StatusMarker.FINISHED]]:
		expect_eq(StatusMarker.of_worktree(wt), step[2], "before %s goes" % step[0])
		if step[0] == "unsaved":
			expect_eq(StatusMarker.of_worktrees(all), StatusMarker.UNSAVED, "a tab: unsaved over changed files")
		wt[step[0]] = step[1]
	expect_eq(StatusMarker.of_worktree(wt), &"", "nothing to mark")


## A switch asks and Cancel stops it; a merge asks before its own dialog;
## core refuses what was not asked about, without a trace.
func _check_operations() -> void:
	var ops: RepoOps = _page.ops()
	ops.checkout_branch("topic")
	expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: a.txt", "a switch asks, whatever the setting")
	_answer("cancel")
	await get_tree().process_frame
	expect(_session.current_branch() == "main" and _unsaved().is_unsaved("a.txt"), "Cancel leaves both")
	expect_eq(_main.toasts().toast_texts(), PackedStringArray(), "without a toast")
	ops.merge_into_current("refs/heads/topic", "topic")
	expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: a.txt", "a merge asks first")
	_answer("cancel")
	await get_tree().process_frame
	expect(not ops.merge_dialog().visible, "its dialog stays closed")

	expect_eq(_session.checkout_branch("topic", "keep"), -1, "core refuses a switch nobody asked about")
	expect(await wait_until(func() -> bool: return _main.toasts().toast_texts().has("Save your edits first")),
			"a toast says why: %s" % [_main.toasts().toast_texts()])
	expect(not _main.feedback().is_busy(_session), "nothing looks busy")
	_main.toasts().close_all()


## Operations on known files ask only about those.
func _check_known_files() -> void:
	var changes: ChangesView = _page.changes()
	var ignore: IgnoreOps = changes.ignore_ops()
	ignore.ignore_quick(PackedStringArray(["new.log"]), "file")
	expect_eq(_asked(), "", "a rule for .gitignore asks nothing about a.txt")
	expect(await wait_until(func() -> bool: return read_file(_repo.path_join(".gitignore")).contains("new.log")), "it is written")
	expect(await wait_until(func() -> bool: return _session.change_index("new.log") < 0 and _session.can_undo_ignore()), "and hides it")
	await _type(".gitignore")
	ignore.undo()
	expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: .gitignore", "with typing in it, Undo asks about it alone")
	_answer("cancel")
	await get_tree().process_frame
	expect(_session.can_undo_ignore(), "Cancel leaves the undo")
	_session.discard_drafts(PackedStringArray([".gitignore"]))

	var shelf: Dictionary = _session.shelves()[0]
	_page.ops().restore_shelf(shelf)
	expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: a.txt", "a shelf with a.txt in it asks")
	_answer("cancel")
	await get_tree().process_frame
	expect(read_file(_repo.path_join("a.txt")) == "a edited\n" and _unsaved().is_unsaved("a.txt"), "Cancel restores nothing")


## Moving and deleting a worktree ask about its own files, before their
## dialogs.
func _check_worktrees() -> void:
	var side: Dictionary = _worktree("side")
	_page.ops().move_worktree(RepoTab.worktree_ref(side))
	expect_eq(_asked(), "", "nothing typed in side: Move… asks nothing")
	expect(_page.ops().form().visible, "its form opens")
	_page.ops().form().hide()
	expect(_page.show_worktree(String(side["path"])), "side shows")
	expect_eq(_asked(), "", "another worktree asks nothing")
	_session = _page.active_view().session
	expect(await wait_until(func() -> bool: return _session.change_count() == 1), "its change loads")
	_page.show_view(WorktreeView.View.CHANGES)
	await _type("a.txt")
	expect(await wait_until(func() -> bool: return int(_worktree("side").get("unsaved", 0)) == 1), "its row counts it")
	for start: Callable in [_page.ops().move_worktree, _page.ops().remove_worktree]:
		start.call(RepoTab.worktree_ref(_worktree("side")))
		expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: a.txt", "%s asks" % start.get_method())
		_answer("cancel")
		await get_tree().process_frame
		expect(not _page.ops().form().visible, "its form stays closed")
	# Typed after a delete that stopped: Try again asks, then the form opens.
	_page.ops().retry_worktree_delete({"command": "worktree remove " + String(side["path"])})
	expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: a.txt", "Try again asks")
	_answer("cancel")
	await get_tree().process_frame
	expect(_unsaved().is_unsaved("a.txt"), "the typing stays")


## Files a save leaves are asked about again, before the switch goes on.
func _check_left() -> void:
	write_file(_session.repo_path().path_join("a.txt"), "outside\n")
	expect(await wait_until(func() -> bool:
		return bool(_session.unsaved_files()[0].get("changed_on_disk", false))), "changed on disk")
	_page.ops().checkout_branch("other")
	_answer("ok")
	expect(await wait_until(func() -> bool: return _asked().begins_with("Changed on disk")), "the save leaves it: asked again")
	expect_eq(_asked(), "Changed on disk|Discard|Cancel|Overwrite: a.txt · Changed on disk\nYour edits replace what changed on disk.",
			"Overwrite, Discard or Cancel")
	_answer("cancel")
	await get_tree().process_frame
	expect(_session.current_branch() == "side" and _unsaved().is_unsaved("a.txt"), "Cancel leaves both")
	expect_eq(read_file(_session.repo_path().path_join("a.txt")), "outside\n", "and the file")


## Deleting a worktree whose only changes are the ones its question saved: the
## form counts them and offers to shelve them. The shown one goes with its
## branch, and side comes back with its typing.
func _check_deletes() -> void:
	var side: RepoSession = _session
	_git(["worktree", "add", "-q", "-b", "spare", "../spare"])
	side.refresh()
	expect(await wait_until(func() -> bool: return not _worktree("spare").is_empty()), "spare is listed")
	expect(_page.show_worktree(String(_worktree("spare").get("path", ""))), "spare shows")
	_session = _page.active_view().session
	expect(await wait_until(func() -> bool:
		return _session.is_ready() and int(_worktree("spare").get("changed", -1)) == 0), "without changes")
	var form: FormDialog = _page.ops().form()

	await _type_in_search("a.txt", "a")
	_page.ops().remove_worktree(RepoTab.worktree_ref(_worktree("spare")))
	expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: a.txt", "deleting it asks")
	_answer("ok")
	expect(await wait_until(func() -> bool: return form.visible), "saved, the form opens")
	expect("1 changed file" in form.item_facts("folder"), "and names the saved file: %s" % [form.item_facts("folder")])
	expect_eq(form.get_ok_button().text, "Shelve and delete", "to be shelved")
	form.hide()

	await _type_in_search(".gitignore", "tmp")
	_page.ops().delete_branch("spare")
	expect_eq(_asked(), "Unsaved edits|Discard|Cancel|Save: .gitignore", "deleting its branch asks")
	_answer("ok")
	expect(await wait_until(func() -> bool: return form.visible), "saved, the form opens")
	expect("2 changed files" in form.item_facts("folder"), "with both files: %s" % [form.item_facts("folder")])
	expect(form.submit(), "delete submitted")
	expect(await wait_until(func() -> bool: return "\n".join(_main.toasts().toast_names()).contains("2 files shelved")),
			"the toast says they are shelved: %s" % [_main.toasts().toast_names()])
	expect(_page.active_view().session == side, "side shows again")
	_session = side
	expect(_unsaved().is_unsaved("a.txt"), "with its typing")
	_main.toasts().close_all()


## Closing the tab and quitting: one question for both worktrees.
func _check_closing() -> void:
	var gate: UnsavedEdits = _main.unsaved()
	for start: Callable in [_main.close_tab.bind(0), _main.request_quit]:
		start.call()
		var form: FormDialog = gate.open_dialog()
		expect(form != null, "%s asks" % start.get_method())
		if form == null:
			return
		expect_eq(form.button_texts(), PackedStringArray(["Discard all", "Cancel", "Save all"]), "its buttons")
		expect_eq(form.item_headings(), PackedStringArray(["shop side", "shop main"]), "a heading per worktree, the shown one first")
		expect_eq(form.item_texts(), PackedStringArray(["a.txt", "a.txt"]), "their files")
		gate.answer("cancel")
		await get_tree().process_frame
		expect(_main.tab_count() == 1 and gate.open_dialog() == null, "Cancel keeps the tab")
	expect_eq(_page.sessions().map(func(s: RepoSession) -> int: return s.unsaved_files().size()), [1, 1], "and the typing")
	await _check_launch(gate)
	_main.close_tab(0)
	gate.answer("discard")
	expect(await wait_until(func() -> bool: return _main.tab_count() == 0), "Discard all closes it")
	expect_eq(read_file(_repo.path_join("a.txt")), "a edited\n", "nothing saved")


## A launch that asks for a file while quitting asks: it waits, and opens
## after Cancel, and also after an answer that would have quit.
func _check_launch(gate: UnsavedEdits) -> void:
	var requests: OpenRequests = _main.open_requests()
	requests.come_forward = func() -> void: pass
	for answer: String in ["cancel", "discard"]:
		_page.show_view(WorktreeView.View.CHANGES)
		_main.request_quit()
		requests.add([{"kind": "file", "repo": _repo, "file": "a.txt", "line": 1}] as Array[Dictionary])
		for i: int in 5:
			await get_tree().process_frame
		expect(gate.open_dialog() != null and _page.active_view().view == WorktreeView.View.CHANGES, "the file waits for the answer")
		gate.answer(answer)
		expect(await wait_until(func() -> bool:
			return _page.active_view().view == WorktreeView.View.FILES \
					and _page.active_view().files_view().current_path() == "a.txt"), "%s: it opens" % answer)
		var left: Array = _page.sessions().map(func(s: RepoSession) -> int: return s.unsaved_files().size())
		expect_eq(left, [1, 1] if answer == "cancel" else [0, 0], "%s: the typing" % answer)
	# Typed again for the tab's own question.
	_session = _page.active_view().session
	_page.show_view(WorktreeView.View.CHANGES)
	await _type("a.txt")


func _unsaved() -> UnsavedEdits:
	return _page.changes().unsaved()


## The open question as `title|buttons: files`, or "".
func _asked() -> String:
	var form: FormDialog = _unsaved().open_dialog()
	return "%s|%s: %s" % [form.title, "|".join(form.button_texts()), form.question_text()] if form != null else ""


func _answer(id: String) -> void:
	_unsaved().answer(id)


func _worktree(suffix: String) -> Dictionary:
	for wt: Dictionary in _page.worktrees():
		if String(wt["path"]).ends_with(suffix):
			return wt
	return {}


## Types at the start of `path` in Changes, unsaved.
func _type(path: String) -> void:
	_page.changes().reveal_path(path)
	expect(await wait_until(func() -> bool:
		var status: Dictionary = _session.draft_status_in("changes")
		return String(_session.diff_info().get("path", "")) == path and _session.draft_begin("changes") \
				and bool(status.get("ready", false)) and String(status.get("path", "")) == path), "%s is read" % path)
	_session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "x", "type")
	expect(await wait_until(func() -> bool: return _unsaved().is_unsaved(path)), "%s is unsaved" % path)


## Types at the start of `path`, found by `text`, in Search's preview: a
## file without changes is not in Changes.
func _type_in_search(path: String, text: String) -> void:
	_page.active_view().open_search(text)
	var search: SearchView = _page.active_view().search()
	var list: SearchResultsList = search.results()
	var line: Callable = func() -> int:
		for row: int in list.row_count():
			var data: Dictionary = list.row_data(row)
			if String(data.get("path", "")) == path and String(data.get("kind", "")) == "line":
				return int(data["line"])
		return -1
	expect(await wait_until(func() -> bool:
		return String(search.info().get("state", "")) == "done" and int(line.call()) >= 0), "%s is found" % path)
	_session.repo_search_select(int(line.call()))
	expect(await wait_until(func() -> bool:
		return String(_session.repo_search_preview_info().get("path", "")) == path and _session.draft_begin("search") \
				and bool(_session.draft_status_in("search").get("ready", false))), "%s is read" % path)
	_session.draft_replace(Vector2i(0, 0), Vector2i(0, 0), "x", "type")
	expect(await wait_until(func() -> bool: return _unsaved().is_unsaved(path)), "%s is unsaved" % path)


func _build_repo() -> void:
	DirAccess.make_dir_recursive_absolute(_repo)
	_git(["init", "-q", "-b", "main"])
	_git(["config", "user.name", "Smoke"])
	_git(["config", "user.email", "smoke@example.com"])
	write_file(_repo.path_join("a.txt"), "a\n")
	write_file(_repo.path_join(".gitignore"), "*.tmp\n")
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Start"])
	_git(["branch", "other"])
	_git(["checkout", "-q", "-b", "topic"])
	write_file(_repo.path_join("topic.txt"), "topic\n")
	_git(["add", "-A"])
	_git(["commit", "-q", "-m", "Topic"])
	_git(["checkout", "-q", "main"])
	_git(["worktree", "add", "-q", "-b", "side", "../side"])
	write_file(_repo.get_base_dir().path_join("side/a.txt"), "a in side\n")
	write_file(_repo.path_join("a.txt"), "a shelved\n")
	_git(["stash", "push", "-q", "-m", "work"])
	write_file(_repo.path_join("a.txt"), "a edited\n")
	write_file(_repo.path_join(".gitignore"), "*.tmp\n*.bak\n")
	write_file(_repo.path_join("new.log"), "log\n")


func _git(args: Array) -> void:
	var output: Array = []
	var all: PackedStringArray = PackedStringArray(["-C", _repo])
	all.append_array(PackedStringArray(args))
	expect(OS.execute("git", all, output, true) == 0, "git %s: %s" % [" ".join(PackedStringArray(args)), output])
